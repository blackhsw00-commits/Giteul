//! BCF(BIM Collaboration Format) 이슈. 2.1과 3.0 파일을 읽고 쓴다.
//! 카메라·숨김·레드라인은 저장 뷰포인트(viewpoint::Viewpoint)를 그대로 쓴다.

use crate::model::{Location, Project, ViewSettings};
use crate::view::Camera3D;
use crate::viewpoint::Viewpoint;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use glam::{DMat2, DVec2, DVec3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Write};

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct Comment {
    pub guid: String,
    pub author: String,
    pub date: String,
    pub text: String,
    /// 이 주석이 가리키는 뷰포인트
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub view: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct TopicView {
    pub guid: String,
    /// 카메라, 화면 설정, 레드라인
    pub view: Viewpoint,
    /// 선택한 객체의 IFC GUID. 이 모델에 없는 것도 그대로 둔다.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub selection: Vec<String>,
    /// default_visible과 다르게 보이는 객체의 IFC GUID
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exceptions: Vec<String>,
    #[serde(default = "yes")]
    pub default_visible: bool,
    /// (색 RRGGBB, 객체 GUID)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub coloring: Vec<(String, Vec<String>)>,
    /// PNG를 base64로
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub snapshot: String,
    /// 선택한 링크 모델 객체
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub linked: Vec<LinkedRef>,
    /// default_visible과 다르게 보이는 링크 모델 객체
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub linked_exceptions: Vec<LinkedRef>,
}

/// 링크 모델의 객체. 다시 불러와도 GUID로 찾는다.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct LinkedRef {
    pub model: String,
    pub guid: String,
}

/// 첨부 문서. 파일이면 data(base64), 밖의 문서면 url
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct Document {
    pub guid: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub data: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
}

/// BIM Snippet: 형식 이름과 스키마가 붙은 조각 파일. 내용은 해석하지 않고 보존한다.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct Snippet {
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub schema: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub data: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
}

impl Topic {
    /// 담고 있는 첨부의 용량 (바이트)
    pub fn attached(&self) -> usize {
        self.documents.iter().map(|d| d.data.len()).chain(self.snippet.iter().map(|s| s.data.len())).sum::<usize>() / 4 * 3
    }
}

fn yes() -> bool {
    true
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct Topic {
    pub guid: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub priority: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub assignee: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub due: String,
    pub author: String,
    pub created: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub modified: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comments: Vec<Comment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub views: Vec<TopicView>,
    /// 연결한 Clash 결과 (검사 이름, 객체 A, 객체 B)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clash: Option<(String, u64, u64)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub documents: Vec<Document>,
    /// 관련 이슈의 GUID
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub related: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snippet: Option<Snippet>,
}

pub const STATUSES: [&str; 4] = ["Open", "In Progress", "Resolved", "Closed"];
pub const TYPES: [&str; 5] = ["Issue", "Clash", "Comment", "Request", "Information"];
pub const PRIORITIES: [&str; 4] = ["", "Low", "Normal", "High"];

/// 앱의 3D 원근 화각 (세로, 도)
const FOV: f64 = 40.0;
/// BCF 2.1 스키마가 허용하는 가장 좁은 화각
const FOV_21: f64 = 45.0;

/// 새 UUID. 겹치지 않으면 되므로 표준 라이브러리의 무작위 해시 키를 쓴다.
pub fn new_guid() -> String {
    use std::hash::{BuildHasher, Hasher, RandomState};
    let word = || {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
        h.finish()
    };
    let (a, b) = (word(), word());
    format!(
        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
        a >> 32,
        (a >> 16) & 0xffff,
        a & 0xfff,
        0x8000 | ((b >> 48) & 0x3fff),
        b & 0xffff_ffff_ffff
    )
}

/// 지금 시각 (UTC, ISO 8601)
pub fn now() -> String {
    iso(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()))
}

fn iso(seconds: u64) -> String {
    let (days, rest) = ((seconds / 86400) as i64, seconds % 86400);
    // 1970-01-01부터의 날수를 연월일로 (Howard Hinnant의 civil_from_days)
    let z = days + 719468;
    let era = z / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest / 60 % 60, rest % 60)
}

pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<String, String> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(rgba).map_err(|e| e.to_string())?;
    }
    Ok(STANDARD.encode(out))
}

/// base64 PNG를 (너비, 높이, RGBA)로
pub fn decode_png(snapshot: &str) -> Option<(usize, usize, Vec<u8>)> {
    let bytes = STANDARD.decode(snapshot).ok()?;
    let mut decoder = png::Decoder::new_with_limits(std::io::Cursor::new(bytes), png::Limits { bytes: 64 << 20 });
    decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buffer).ok()?;
    buffer.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buffer,
        png::ColorType::GrayscaleAlpha => buffer.chunks(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        _ => return None,
    };
    Some((info.width as usize, info.height as usize, rgba))
}

// ------------------------------------------------------------ 좌표

/// 모델 좌표(mm) -> IFC와 같은 세계 좌표(m)
fn world(at: &Location, p: DVec3) -> DVec3 {
    let xy = DMat2::from_angle(at.angle.to_radians()) * p.truncate() + DVec2::new(at.east, at.north);
    DVec3::new(xy.x, xy.y, p.z + at.elevation) / 1000.0
}

fn local(at: &Location, p: DVec3) -> DVec3 {
    let p = p * 1000.0;
    let xy = DMat2::from_angle(-at.angle.to_radians()) * (p.truncate() - DVec2::new(at.east, at.north));
    DVec3::new(xy.x, xy.y, p.z - at.elevation)
}

fn turn(angle: f64, v: DVec3) -> DVec3 {
    let xy = DMat2::from_angle(angle.to_radians()) * v.truncate();
    DVec3::new(xy.x, xy.y, v.z)
}

/// 화면 높이를 1로 했을 때 목표점 면에서의 세로 길이 (mm)
fn visible_height(v: &Viewpoint) -> f64 {
    if v.ortho { v.distance * 0.7 } else { 2.0 * v.distance * (FOV.to_radians() / 2.0).tan() }
}

/// (앞, 오른쪽, 위)
fn axes(v: &Viewpoint) -> (DVec3, DVec3, DVec3) {
    let back = DVec3::new(v.yaw.cos() * v.pitch.cos(), v.yaw.sin() * v.pitch.cos(), v.pitch.sin());
    let right = DVec3::new(-v.yaw.sin(), v.yaw.cos(), 0.0);
    (-back, right, back.cross(right))
}

struct Camera {
    eye: DVec3,
    direction: DVec3,
    up: DVec3,
    /// 원근이면 세로 화각(도), 직교면 화면 세로 길이(m)
    size: f64,
    ortho: bool,
}

/// 저장 뷰포인트 -> BCF 카메라 (세계 좌표, m)
fn camera_of(v: &Viewpoint, at: &Location, version21: bool) -> Camera {
    let (forward, _, up) = axes(v);
    let target = v.target;
    let fov = if version21 { FOV_21 } else { FOV };
    // 화각을 넓히면 그만큼 다가가 같은 구도를 유지한다.
    let distance = if v.ortho { v.distance } else { v.distance * (FOV.to_radians() / 2.0).tan() / (fov.to_radians() / 2.0).tan() };
    Camera {
        eye: world(at, target - forward * distance),
        direction: turn(at.angle, forward),
        up: turn(at.angle, up),
        size: if v.ortho { visible_height(v) / 1000.0 } else { fov },
        ortho: v.ortho,
    }
}

/// BCF 카메라 -> 저장 뷰포인트. focus(모델 좌표)가 있으면 거기까지를 목표 거리로 삼는다.
fn viewpoint_from(camera: &Camera, at: &Location, focus: Option<DVec3>) -> Option<Viewpoint> {
    let forward = turn(-at.angle, camera.direction).normalize_or_zero();
    let up = turn(-at.angle, camera.up);
    let eye = local(at, camera.eye);
    if forward == DVec3::ZERO || !eye.is_finite() || !(camera.size.is_finite() && camera.size > 0.0) {
        return None;
    }
    let right = forward.cross(up).normalize_or_zero();
    let right = if right.z.abs() < 0.99 && right != DVec3::ZERO {
        DVec3::new(right.x, right.y, 0.0).normalize_or_zero()
    } else {
        DVec3::new(forward.y, -forward.x, 0.0).normalize_or(DVec3::X)
    };
    let yaw = (-right.x).atan2(right.y);
    let pitch = (-forward.z).clamp(-1.0, 1.0).asin();
    let along = focus.map(|p| (p - eye).dot(forward)).filter(|d| *d > 500.0).unwrap_or(10_000.0);
    let target = eye + forward * along;
    let distance = if camera.ortho {
        camera.size * 1000.0 / 0.7
    } else {
        along * (camera.size.clamp(1.0, 179.0).to_radians() / 2.0).tan() / (FOV.to_radians() / 2.0).tan()
    };
    Some(Viewpoint {
        name: String::new(),
        comment: String::new(),
        target,
        yaw,
        pitch,
        distance: distance.max(1.0),
        ortho: camera.ortho,
        settings: ViewSettings::default(),
        hidden: vec![],
        redlines: vec![],
    })
}

/// 화면 좌표의 레드라인 -> 목표점 면 위의 선분 (세계 좌표)
fn lines_of(v: &Viewpoint, at: &Location) -> Vec<(DVec3, DVec3)> {
    let (_, right, up) = axes(v);
    let h = visible_height(v);
    let point = |p: [f32; 2]| world(at, v.target + right * (p[0] as f64 * h) - up * (p[1] as f64 * h));
    v.redlines.iter().flat_map(|line| line.windows(2).map(|w| (point(w[0]), point(w[1])))).collect()
}

/// 세계 좌표의 선분을 카메라 화면에 투영해 레드라인으로. 이어지는 선분은 합친다.
fn redlines_from(lines: &[(DVec3, DVec3)], camera: &Camera, v: &Viewpoint, at: &Location) -> Vec<Vec<[f32; 2]>> {
    let (forward, right, up) = axes(v);
    let eye = local(at, camera.eye);
    let screen = |p: DVec3| -> Option<[f32; 2]> {
        let d = local(at, p) - eye;
        let height = if camera.ortho {
            camera.size * 1000.0
        } else {
            let depth = d.dot(forward);
            if depth <= 1.0 {
                return None;
            }
            2.0 * depth * (camera.size.to_radians() / 2.0).tan()
        };
        let p = [(d.dot(right) / height) as f32, (-d.dot(up) / height) as f32];
        p.iter().all(|c| c.is_finite()).then_some(p)
    };
    let mut out: Vec<Vec<[f32; 2]>> = vec![];
    for (a, b) in lines {
        let (Some(a), Some(b)) = (screen(*a), screen(*b)) else { continue };
        match out.last_mut() {
            Some(line) if line.last().is_some_and(|l| (l[0] - a[0]).abs() + (l[1] - a[1]).abs() < 1e-4) => line.push(b),
            _ => out.push(vec![a, b]),
        }
    }
    out
}

// ------------------------------------------------------------ 객체 연결

/// IFC GUID -> 객체 id
pub fn guid_index(project: &Project) -> HashMap<String, u64> {
    let mut index: HashMap<String, u64> = project.elements.iter().map(|e| (crate::ifc::element_guid(e.id), e.id)).collect();
    // 공유 중첩 패밀리의 GUID는 상위 객체로 연결한다.
    for e in &project.elements {
        for part in project.parts(e.id).iter().filter(|p| p.nested.shared) {
            index.insert(crate::ifc::part_element_guid(e.id, &part.path), e.id);
        }
    }
    index
}

impl TopicView {
    /// 지금 모델에서 숨길 객체
    pub fn hidden(&self, project: &Project) -> Vec<u64> {
        let listed: std::collections::HashSet<u64> = find(project, &self.exceptions, &self.linked_exceptions).into_iter().collect();
        if !self.default_visible && listed.is_empty() {
            // 보일 객체를 하나도 찾지 못하면 다 숨기지 않고 그대로 보여 준다.
            return vec![];
        }
        let linked = project.underlays.iter().flat_map(|u| u.objects.iter().map(|o| o.id));
        project.elements.iter().map(|e| e.id).chain(linked).filter(|id| self.default_visible == listed.contains(id)).collect()
    }

    pub fn selected(&self, project: &Project) -> Vec<u64> {
        let mut out = find(project, &self.selection, &self.linked);
        // 한 객체의 공유 구성요소 여러 개는 상위 객체 하나로 고른다.
        let mut seen = std::collections::HashSet::new();
        out.retain(|id| seen.insert(*id));
        out
    }

    /// 뷰포인트가 가리키는 것이 모두 한 객체의 공유 구성요소면 (객체, 경로 목록)
    pub fn selected_parts(&self, project: &Project) -> Option<(u64, Vec<String>)> {
        if self.selection.is_empty() || !self.linked.is_empty() {
            return None;
        }
        project.elements.iter().find_map(|e| {
            let parts = project.parts(e.id);
            let find = |guid: &String| parts.iter().find(|p| p.nested.shared && crate::ifc::part_element_guid(e.id, &p.path) == *guid);
            let paths: Option<Vec<String>> = self.selection.iter().map(|g| find(g).map(|p| p.path.clone())).collect();
            paths.map(|paths| (e.id, paths))
        })
    }

    /// 연결이 끊긴 링크 객체: 그 링크가 없거나 GUID가 사라졌다.
    pub fn broken(&self, project: &Project) -> Vec<&LinkedRef> {
        let mut out: Vec<&LinkedRef> = vec![];
        for r in self.linked.iter().chain(&self.linked_exceptions) {
            if resolve(project, r).is_none() && !out.contains(&r) {
                out.push(r);
            }
        }
        out
    }

    /// 객체별 표시 색
    pub fn colors(&self, project: &Project) -> HashMap<u64, [f32; 3]> {
        let mut out = HashMap::new();
        for (hex, guids) in &self.coloring {
            // RRGGBB 또는 AARRGGBB
            let Some(rgb) = hex.get(hex.len().saturating_sub(6)..).filter(|h| h.len() == 6) else { continue };
            let Ok(value) = u32::from_str_radix(rgb, 16) else { continue };
            let color = [16, 8, 0].map(|shift| ((value >> shift) & 0xff) as f32 / 255.0);
            // 같은 GUID가 링크 객체로 선택되어 있으면 그 링크 객체를 칠한다.
            let linked: Vec<LinkedRef> = self.linked.iter().filter(|r| guids.contains(&r.guid)).cloned().collect();
            let others: Vec<String> = guids.iter().filter(|g| !linked.iter().any(|r| r.guid == **g)).cloned().collect();
            out.extend(find(project, &others, &linked).into_iter().map(|id| (id, color)));
        }
        out
    }

    /// 지금 화면에서 뷰포인트를 만든다.
    pub fn capture(
        project: &Project,
        camera: &Camera3D,
        settings: ViewSettings,
        selection: &[u64],
        hidden: &[u64],
        redlines: Vec<Vec<[f32; 2]>>,
    ) -> Self {
        let split = |ids: &[u64]| {
            let mut ids = ids.to_vec();
            ids.sort_unstable();
            ids.dedup();
            let (mut own, mut linked) = (vec![], vec![]);
            for id in ids {
                match project.link_object(id) {
                    Some((u, o)) if !o.guid.is_empty() => linked.push(LinkedRef { model: u.name.clone(), guid: o.guid.clone() }),
                    Some(_) => {}
                    None => own.push(crate::ifc::element_guid(id)),
                }
            }
            (own, linked)
        };
        let mut unseen = hidden.to_vec();
        unseen.extend(project.underlays.iter().flat_map(|u| u.objects.iter().filter(|o| o.hidden).map(|o| o.id)));
        let ((selection, linked), (exceptions, linked_exceptions)) = (split(selection), split(&unseen));
        let Camera3D { target, yaw, pitch, distance, ortho, .. } = *camera;
        TopicView {
            guid: new_guid(),
            view: Viewpoint {
                name: String::new(),
                comment: String::new(),
                target,
                yaw,
                pitch,
                distance,
                ortho,
                settings,
                hidden: vec![],
                redlines,
            },
            selection,
            exceptions,
            linked,
            linked_exceptions,
            default_visible: true,
            coloring: vec![],
            snapshot: String::new(),
        }
    }
}

fn resolve(project: &Project, r: &LinkedRef) -> Option<u64> {
    project.underlays.iter().filter(|u| u.name == r.model).flat_map(|u| &u.objects).find(|o| o.guid == r.guid).map(|o| o.id)
}

/// GUID를 객체 번호로. 프로젝트에 없는 GUID는 링크 객체에서 찾는다 (다른 프로그램이 만든 파일).
fn find(project: &Project, own: &[String], linked: &[LinkedRef]) -> Vec<u64> {
    let index = guid_index(project);
    let mut out = vec![];
    for g in own {
        match index.get(g) {
            Some(&id) => out.push(id),
            None => out.extend(project.underlays.iter().flat_map(|u| &u.objects).filter(|o| o.guid == *g).map(|o| o.id)),
        }
    }
    out.extend(linked.iter().filter_map(|r| resolve(project, r)));
    out
}

// ------------------------------------------------------------ 쓰기

fn escape(s: &str) -> String {
    s.chars()
        .filter(|c| matches!(c, '\t' | '\n' | '\r' | ' '..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..))
        .map(|c| match c {
            '&' => "&amp;".into(),
            '<' => "&lt;".into(),
            '>' => "&gt;".into(),
            '"' => "&quot;".into(),
            c => c.to_string(),
        })
        .collect()
}

/// 값이 비어 있지 않으면 요소를 쓴다.
fn tag(out: &mut String, name: &str, value: &str) {
    if !value.trim().is_empty() {
        out.push_str(&format!("<{name}>{}</{name}>", escape(value)));
    }
}

fn point(out: &mut String, name: &str, p: DVec3) {
    out.push_str(&format!("<{name}><X>{}</X><Y>{}</Y><Z>{}</Z></{name}>", p.x, p.y, p.z));
}

fn components(out: &mut String, guids: &[String]) {
    for g in guids {
        out.push_str(&format!("<Component IfcGuid=\"{}\"><OriginatingSystem>Giteul</OriginatingSystem></Component>", escape(g)));
    }
}

fn linked_components(out: &mut String, linked: &[LinkedRef]) {
    for r in linked {
        out.push_str(&format!(
            "<Component IfcGuid=\"{}\"><OriginatingSystem>Giteul</OriginatingSystem><AuthoringToolId>link:{}</AuthoringToolId></Component>",
            escape(&r.guid),
            escape(&r.model)
        ));
    }
}

const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";

/// 2.1에서 이슈 폴더 안의 첨부 경로
fn document_file(d: &Document) -> String {
    format!("documents/{}/{}", d.guid, crate::attach::safe_name(&d.name))
}

fn snippet_file(x: &Snippet) -> String {
    format!("snippet-{}", crate::attach::safe_name(&x.name))
}

fn markup(topic: &Topic, project: &Project, version21: bool) -> String {
    let mut o = format!("{HEAD}<Markup>");
    let ifc = crate::ifc::project_guid();
    let file = format!(
        "<File IfcProject=\"{ifc}\" {}=\"true\"><Filename>{}.ifc</Filename></File>",
        if version21 { "isExternal" } else { "IsExternal" },
        escape(&project.name)
    );
    let mut files = file;
    let external = if version21 { "isExternal" } else { "IsExternal" };
    for u in &project.underlays {
        let used = topic.views.iter().any(|v| v.linked.iter().chain(&v.linked_exceptions).any(|r| r.model == u.name));
        if used && u.model_id.len() == 22 && u.model_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$') {
            files.push_str(&format!(
                "<File IfcProject=\"{}\" {external}=\"true\"><Filename>{}</Filename></File>",
                u.model_id,
                escape(&u.name)
            ));
        }
    }
    if version21 {
        o.push_str(&format!("<Header>{files}</Header>"));
    } else {
        o.push_str(&format!("<Header><Files>{files}</Files></Header>"));
    }
    let kind = if topic.kind.is_empty() { "Issue" } else { &topic.kind };
    let status = if topic.status.is_empty() { "Open" } else { &topic.status };
    o.push_str(&format!("<Topic Guid=\"{}\" TopicType=\"{}\" TopicStatus=\"{}\">", escape(&topic.guid), escape(kind), escape(status)));
    if let Some((test, a, b)) = &topic.clash {
        let link = format!("giteul://clash/{a}/{b}/{test}");
        if version21 {
            tag(&mut o, "ReferenceLink", &link);
        } else {
            o.push_str(&format!("<ReferenceLinks><ReferenceLink>{}</ReferenceLink></ReferenceLinks>", escape(&link)));
        }
    }
    o.push_str(&format!("<Title>{}</Title>", escape(if topic.title.trim().is_empty() { "-" } else { &topic.title })));
    tag(&mut o, "Priority", &topic.priority);
    if !topic.labels.is_empty() {
        if version21 {
            topic.labels.iter().for_each(|l| tag(&mut o, "Labels", l));
        } else {
            o.push_str("<Labels>");
            topic.labels.iter().for_each(|l| tag(&mut o, "Label", l));
            o.push_str("</Labels>");
        }
    }
    let created = if topic.created.is_empty() { now() } else { topic.created.clone() };
    tag(&mut o, "CreationDate", &created);
    tag(&mut o, "CreationAuthor", if topic.author.trim().is_empty() { "Giteul" } else { &topic.author });
    tag(&mut o, "ModifiedDate", &topic.modified);
    tag(&mut o, "DueDate", &topic.due);
    tag(&mut o, "AssignedTo", &topic.assignee);
    tag(&mut o, "Description", &topic.description);
    let external = if version21 { "isExternal" } else { "IsExternal" };
    if let Some(x) = &topic.snippet {
        let reference = if x.url.is_empty() { snippet_file(x) } else { x.url.clone() };
        o.push_str(&format!("<BimSnippet SnippetType=\"{}\" {external}=\"{}\">", escape(&x.kind), !x.url.is_empty()));
        o.push_str(&format!("<Reference>{}</Reference>", escape(&reference)));
        let schema = if x.schema.trim().is_empty() { "unknown" } else { &x.schema };
        o.push_str(&format!("<ReferenceSchema>{}</ReferenceSchema></BimSnippet>", escape(schema)));
    }
    let documents: String = topic
        .documents
        .iter()
        .filter(|d| !d.url.is_empty() || !d.data.is_empty())
        .map(|d| {
            let mut s = format!("<DocumentReference Guid=\"{}\"", escape(&d.guid));
            if version21 {
                s.push_str(&format!(" isExternal=\"{}\">", !d.url.is_empty()));
                let path = if d.url.is_empty() { document_file(d) } else { d.url.clone() };
                tag(&mut s, "ReferencedDocument", &path);
                tag(&mut s, "Description", if d.description.is_empty() { &d.name } else { &d.description });
            } else {
                s.push('>');
                if d.url.is_empty() {
                    tag(&mut s, "DocumentGuid", &d.guid);
                } else {
                    tag(&mut s, "Url", &d.url);
                }
                tag(&mut s, "Description", &d.description);
            }
            s + "</DocumentReference>"
        })
        .collect();
    let related: String = topic.related.iter().map(|g| format!("<RelatedTopic Guid=\"{}\"/>", escape(g))).collect();
    if version21 {
        o.push_str(&documents);
        o.push_str(&related);
    } else {
        if !documents.is_empty() {
            o.push_str(&format!("<DocumentReferences>{documents}</DocumentReferences>"));
        }
        if !related.is_empty() {
            o.push_str(&format!("<RelatedTopics>{related}</RelatedTopics>"));
        }
    }

    let mut comments = String::new();
    for c in &topic.comments {
        comments.push_str(&format!("<Comment Guid=\"{}\">", escape(&c.guid)));
        tag(&mut comments, "Date", &c.date);
        tag(&mut comments, "Author", if c.author.trim().is_empty() { "Giteul" } else { &c.author });
        if version21 {
            comments.push_str(&format!("<Comment>{}</Comment>", escape(&c.text)));
        } else {
            tag(&mut comments, "Comment", &c.text);
        }
        if topic.views.iter().any(|v| v.guid == c.view) {
            comments.push_str(&format!("<Viewpoint Guid=\"{}\"/>", escape(&c.view)));
        }
        comments.push_str("</Comment>");
    }
    let views: String = topic
        .views
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let element = if version21 { "Viewpoints" } else { "ViewPoint" };
            let mut s = format!("<{element} Guid=\"{}\"><Viewpoint>{}.bcfv</Viewpoint>", escape(&v.guid), escape(&v.guid));
            if !v.snapshot.is_empty() {
                s.push_str(&format!("<Snapshot>{}.png</Snapshot>", escape(&v.guid)));
            }
            s.push_str(&format!("<Index>{i}</Index></{element}>"));
            s
        })
        .collect();
    if version21 {
        o.push_str("</Topic>");
        o.push_str(&comments);
        o.push_str(&views);
    } else {
        if !comments.is_empty() {
            o.push_str(&format!("<Comments>{comments}</Comments>"));
        }
        if !views.is_empty() {
            o.push_str(&format!("<Viewpoints>{views}</Viewpoints>"));
        }
        o.push_str("</Topic>");
    }
    o.push_str("</Markup>");
    o
}

fn visinfo(v: &TopicView, project: &Project, version21: bool) -> String {
    let at = &project.location;
    let mut o = format!("{HEAD}<VisualizationInfo Guid=\"{}\">", escape(&v.guid));
    let hints = "<ViewSetupHints SpacesVisible=\"false\" SpaceBoundariesVisible=\"false\" OpeningsVisible=\"false\"/>";
    o.push_str("<Components>");
    if version21 {
        o.push_str(hints);
    }
    if !v.selection.is_empty() || !v.linked.is_empty() {
        o.push_str("<Selection>");
        components(&mut o, &v.selection);
        linked_components(&mut o, &v.linked);
        o.push_str("</Selection>");
    }
    o.push_str(&format!("<Visibility DefaultVisibility=\"{}\">", v.default_visible));
    if !version21 {
        o.push_str(hints);
    }
    if !v.exceptions.is_empty() || !v.linked_exceptions.is_empty() {
        o.push_str("<Exceptions>");
        components(&mut o, &v.exceptions);
        linked_components(&mut o, &v.linked_exceptions);
        o.push_str("</Exceptions>");
    }
    o.push_str("</Visibility>");
    let colors: Vec<_> = v.coloring.iter().filter(|(_, g)| !g.is_empty()).collect();
    if !colors.is_empty() {
        o.push_str("<Coloring>");
        for (color, guids) in colors {
            o.push_str(&format!("<Color Color=\"{}\">", escape(color)));
            if !version21 {
                o.push_str("<Components>");
            }
            components(&mut o, guids);
            if !version21 {
                o.push_str("</Components>");
            }
            o.push_str("</Color>");
        }
        o.push_str("</Coloring>");
    }
    o.push_str("</Components>");

    let c = camera_of(&v.view, at, version21);
    let element = if c.ortho { "OrthogonalCamera" } else { "PerspectiveCamera" };
    o.push_str(&format!("<{element}>"));
    point(&mut o, "CameraViewPoint", c.eye);
    point(&mut o, "CameraDirection", c.direction);
    point(&mut o, "CameraUpVector", c.up);
    tag(&mut o, if c.ortho { "ViewToWorldScale" } else { "FieldOfView" }, &c.size.to_string());
    if !version21 {
        let aspect = decode_png(&v.snapshot).map_or(16.0 / 9.0, |(w, h, _)| w as f64 / h.max(1) as f64);
        tag(&mut o, "AspectRatio", &aspect.to_string());
    }
    o.push_str(&format!("</{element}>"));

    let lines = lines_of(&v.view, at);
    if !lines.is_empty() {
        o.push_str("<Lines>");
        for (a, b) in lines {
            o.push_str("<Line>");
            point(&mut o, "StartPoint", a);
            point(&mut o, "EndPoint", b);
            o.push_str("</Line>");
        }
        o.push_str("</Lines>");
    }
    if let Some([lo, hi]) = v.view.settings.section_box {
        // 방향은 잘려 나가는 쪽을 가리킨다.
        o.push_str("<ClippingPlanes>");
        for (axis, sign) in [(0, -1.0), (0, 1.0), (1, -1.0), (1, 1.0), (2, -1.0), (2, 1.0)] {
            let mut location = (lo + hi) / 2.0;
            location[axis] = if sign < 0.0 { lo[axis] } else { hi[axis] };
            let mut direction = DVec3::ZERO;
            direction[axis] = sign;
            o.push_str("<ClippingPlane>");
            point(&mut o, "Location", world(at, location));
            point(&mut o, "Direction", turn(at.angle, direction));
            o.push_str("</ClippingPlane>");
        }
        o.push_str("</ClippingPlanes>");
    }
    o.push_str("</VisualizationInfo>");
    o
}

/// version21이면 BCF 2.1, 아니면 3.0
pub fn write(project: &Project, topics: &[Topic], version21: bool) -> Result<Vec<u8>, String> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut add = |name: String, data: &[u8]| -> Result<(), String> {
        zip.start_file(name, options).map_err(|e| e.to_string())?;
        zip.write_all(data).map_err(|e| e.to_string())
    };
    let version = if version21 { "2.1" } else { "3.0" };
    let detail = if version21 { "<DetailedVersion>2.1</DetailedVersion>" } else { "" };
    add("bcf.version".into(), format!("{HEAD}<Version VersionId=\"{version}\">{detail}</Version>").as_bytes())?;
    if !version21 {
        let list = |group: &str, item: &str, values: Vec<&str>| {
            let mut unique: Vec<&str> = values.into_iter().filter(|v| !v.trim().is_empty()).collect();
            unique.sort_unstable();
            unique.dedup();
            let mut s = format!("<{group}>");
            unique.iter().for_each(|v| tag(&mut s, item, v));
            s + &format!("</{group}>")
        };
        let types = TYPES.into_iter().chain(topics.iter().map(|t| t.kind.as_str())).collect();
        let statuses = STATUSES.into_iter().chain(topics.iter().map(|t| t.status.as_str())).collect();
        let priorities = PRIORITIES.into_iter().chain(topics.iter().map(|t| t.priority.as_str())).collect();
        let xml = format!(
            "{HEAD}<Extensions>{}{}{}</Extensions>",
            list("TopicTypes", "TopicType", types),
            list("TopicStatuses", "TopicStatus", statuses),
            list("Priorities", "Priority", priorities)
        );
        add("extensions.xml".into(), xml.as_bytes())?;
    }
    let decode = |data: &str| STANDARD.decode(data).map_err(|e| e.to_string());
    let attached: Vec<&Document> = topics.iter().flat_map(|t| &t.documents).filter(|d| d.url.is_empty() && !d.data.is_empty()).collect();
    if !version21 && !attached.is_empty() {
        let list: String = attached
            .iter()
            .map(|d| {
                let mut s = format!("<Document Guid=\"{}\">", escape(&d.guid));
                tag(&mut s, "Filename", &crate::attach::safe_name(&d.name));
                tag(&mut s, "Description", &d.description);
                s + "</Document>"
            })
            .collect();
        add("documents.xml".into(), format!("{HEAD}<DocumentInfo><Documents>{list}</Documents></DocumentInfo>").as_bytes())?;
        for d in &attached {
            add(format!("documents/{}", d.guid), &decode(&d.data)?)?;
        }
    }
    for topic in topics {
        if version21 {
            for d in topic.documents.iter().filter(|d| d.url.is_empty() && !d.data.is_empty()) {
                add(format!("{}/{}", topic.guid, document_file(d)), &decode(&d.data)?)?;
            }
        }
        if let Some(x) = topic.snippet.as_ref().filter(|x| x.url.is_empty()) {
            add(format!("{}/{}", topic.guid, snippet_file(x)), &decode(&x.data)?)?;
        }
        add(format!("{}/markup.bcf", topic.guid), markup(topic, project, version21).as_bytes())?;
        for v in &topic.views {
            add(format!("{}/{}.bcfv", topic.guid, v.guid), visinfo(v, project, version21).as_bytes())?;
            if !v.snapshot.is_empty() {
                let png = STANDARD.decode(&v.snapshot).map_err(|e| e.to_string())?;
                add(format!("{}/{}.png", topic.guid, v.guid), &png)?;
            }
        }
    }
    Ok(zip.finish().map_err(|e| e.to_string())?.into_inner())
}

// ------------------------------------------------------------ 읽기

/// 파일 하나와 압축을 푼 전체의 한도 (압축 폭탄 방지)
const FILE_LIMIT: u64 = 32 << 20;
const TOTAL_LIMIT: u64 = 256 << 20;

type Node<'a, 'i> = roxmltree::Node<'a, 'i>;

fn child<'a, 'i>(n: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| c.is_element() && c.tag_name().name() == name)
}

fn text(n: Node, name: &str) -> String {
    child(n, name).and_then(|c| c.text()).unwrap_or_default().trim().to_string()
}

fn number(n: Node, name: &str) -> Option<f64> {
    text(n, name).parse::<f64>().ok().filter(|v| v.is_finite())
}

fn vector(n: Node, name: &str) -> Option<DVec3> {
    let p = child(n, name)?;
    Some(DVec3::new(number(p, "X")?, number(p, "Y")?, number(p, "Z")?))
}

fn named<'a, 'i>(n: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    n.descendants().filter(move |c| c.is_element() && c.tag_name().name() == name)
}

fn guids(n: Option<Node>) -> Vec<String> {
    n.map_or(vec![], |n| named(n, "Component").filter_map(|c| c.attribute("IfcGuid")).map(str::to_string).collect())
}

/// 객체 목록을 프로젝트 객체와 링크 객체로 나눈다.
fn split_components(n: Option<Node>) -> (Vec<String>, Vec<LinkedRef>) {
    let (mut own, mut linked) = (vec![], vec![]);
    for c in n.into_iter().flat_map(|n| named(n, "Component")) {
        let Some(guid) = c.attribute("IfcGuid") else { continue };
        match text(c, "AuthoringToolId").strip_prefix("link:") {
            Some(model) => linked.push(LinkedRef { model: model.to_string(), guid: guid.to_string() }),
            None => own.push(guid.to_string()),
        }
    }
    (own, linked)
}

fn parse(data: &str) -> Result<roxmltree::Document<'_>, String> {
    roxmltree::Document::parse(data.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())
}

fn read_view(xml: &str, guid: String, project: &Project) -> Result<Option<TopicView>, String> {
    let doc = parse(xml)?;
    let root = doc.root_element();
    let at = &project.location;
    let parts = child(root, "Components");
    let (selection, linked) = split_components(parts.and_then(|c| child(c, "Selection")));
    let visibility = parts.and_then(|c| child(c, "Visibility"));
    let (exceptions, linked_exceptions) = split_components(visibility.and_then(|v| child(v, "Exceptions")));
    let default_visible = visibility.is_none_or(|v| v.attribute("DefaultVisibility") == Some("true"));
    let coloring = parts.and_then(|c| child(c, "Coloring")).map_or(vec![], |c| {
        named(c, "Color").filter_map(|color| Some((color.attribute("Color")?.to_string(), guids(Some(color))))).collect()
    });
    let camera = [("PerspectiveCamera", false, "FieldOfView"), ("OrthogonalCamera", true, "ViewToWorldScale")].iter().find_map(
        |(element, ortho, size)| {
            let c = child(root, element)?;
            Some(Camera {
                eye: vector(c, "CameraViewPoint")?,
                direction: vector(c, "CameraDirection")?,
                up: vector(c, "CameraUpVector")?,
                size: number(c, size)?,
                ortho: *ortho,
            })
        },
    );
    let Some(camera) = camera else { return Ok(None) };
    // 목표 거리는 선택한 객체(없으면 모델 전체)의 중심까지로 잡는다.
    let ids = find(project, &selection, &linked);
    let prisms = project.prisms();
    let mut fit = Camera3D::new();
    fit.fit(&prisms.iter().filter(|p| ids.is_empty() || ids.contains(&p.owner)).cloned().collect::<Vec<_>>());
    // 링크 객체만 선택했으면 그 객체의 중심
    let center = ids.iter().find_map(|&id| {
        let (u, o) = project.link_object(id)?;
        u.bounds(o).map(|(lo, hi)| (lo + hi) / 2.0)
    });
    let focus = center.or((!prisms.is_empty()).then_some(fit.target));
    let Some(mut view) = viewpoint_from(&camera, at, focus) else { return Ok(None) };

    let lines: Vec<(DVec3, DVec3)> = child(root, "Lines")
        .map_or(vec![], |l| named(l, "Line").filter_map(|l| Some((vector(l, "StartPoint")?, vector(l, "EndPoint")?))).collect());
    view.redlines = redlines_from(&lines, &camera, &view, at);
    if let Some(planes) = child(root, "ClippingPlanes") {
        // 축에 나란한 여섯 면만 단면 상자로 읽는다.
        let (mut lo, mut hi, mut found) = (DVec3::ZERO, DVec3::ZERO, 0u8);
        for plane in named(planes, "ClippingPlane") {
            let (Some(p), Some(d)) = (vector(plane, "Location"), vector(plane, "Direction")) else { continue };
            let (p, d) = (local(at, p), turn(-at.angle, d).normalize_or_zero());
            if let Some(axis) = (0..3).find(|&i| d[i].abs() > 0.999) {
                if d[axis] < 0.0 {
                    lo[axis] = p[axis];
                    found |= 1 << (axis * 2);
                } else {
                    hi[axis] = p[axis];
                    found |= 1 << (axis * 2 + 1);
                }
            }
        }
        if found == 0b11_1111 {
            view.settings.section_box = Some([lo, hi]);
        }
    }
    let snapshot = String::new();
    Ok(Some(TopicView { guid, view, selection, exceptions, default_visible, coloring, snapshot, linked, linked_exceptions }))
}

/// ZIP 안의 상대 경로를 정리한다. 밖으로 나가면 None
fn joined(folder: &str, path: &str) -> Option<String> {
    let mut parts: Vec<&str> = folder.split('/').filter(|p| !p.is_empty()).collect();
    for p in path.split(['/', '\\']) {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    Some(parts.join("/"))
}

/// 3.0 documents.xml: GUID -> (파일 이름, 설명)
fn document_list(xml: &str) -> HashMap<String, (String, String)> {
    let Ok(doc) = parse(xml) else { return HashMap::new() };
    named(doc.root_element(), "Document")
        .filter_map(|d| Some((d.attribute("Guid")?.to_lowercase(), (text(d, "Filename"), text(d, "Description")))))
        .collect()
}

/// 이슈 하나를 읽는 동안의 환경
struct Source<'a> {
    /// ZIP 전체 경로로 파일을 읽는다.
    file: &'a mut dyn FnMut(&str) -> Option<Vec<u8>>,
    folder: &'a str,
    documents: &'a HashMap<String, (String, String)>,
    problems: &'a mut Vec<String>,
}

impl Source<'_> {
    fn read(&mut self, path: &str) -> Option<Vec<u8>> {
        if path.is_empty() {
            return None;
        }
        (self.file)(&joined(self.folder, path)?)
    }

    fn problem(&mut self, what: String) {
        self.problems.push(format!("{}{what}", self.folder));
    }

    /// 첨부를 검사해 (이름, base64)로
    fn attach(&mut self, name: &str, data: Option<Vec<u8>>, used: usize) -> Option<(String, String)> {
        let Some(data) = data else {
            self.problem(format!("{name}: attached file is missing or too large"));
            return None;
        };
        match crate::attach::check(name, &data, used) {
            Ok(name) => Some((name, STANDARD.encode(data))),
            Err(e) => {
                self.problem(e);
                None
            }
        }
    }
}

fn read_documents(t: Node, topic: &mut Topic, source: &mut Source) {
    for r in named(t, "DocumentReference") {
        let mut d = Document {
            guid: r.attribute("Guid").map_or_else(new_guid, str::to_lowercase),
            description: text(r, "Description"),
            url: text(r, "Url"),
            ..Document::default()
        };
        let referenced = text(r, "ReferencedDocument");
        let id = text(r, "DocumentGuid").to_lowercase();
        if !referenced.is_empty() {
            if r.attribute("isExternal") == Some("true") {
                d.url = referenced;
            } else {
                let data = source.read(&referenced);
                let name = referenced.rsplit(['/', '\\']).next().unwrap_or_default();
                if let Some((name, data)) = source.attach(name, data, topic.attached()) {
                    (d.name, d.data) = (name, data);
                }
            }
        } else if !id.is_empty() {
            let (name, description) = source.documents.get(&id).cloned().unwrap_or_default();
            if d.description.is_empty() {
                d.description = description;
            }
            d.guid = id.clone();
            let data = (source.file)(&format!("documents/{id}")).or_else(|| (source.file)(&format!("Documents/{id}")));
            if let Some((name, data)) = source.attach(&name, data, topic.attached()) {
                (d.name, d.data) = (name, data);
            }
        }
        if !d.url.is_empty() || !d.data.is_empty() {
            topic.documents.push(d);
        }
    }
}

fn read_snippet(t: Node, topic: &mut Topic, source: &mut Source) {
    let Some(x) = child(t, "BimSnippet") else { return };
    let external = x.attribute("isExternal").or(x.attribute("IsExternal")) == Some("true");
    let reference = text(x, "Reference");
    let mut snippet = Snippet {
        kind: x.attribute("SnippetType").unwrap_or("unknown").to_string(),
        schema: text(x, "ReferenceSchema"),
        ..Snippet::default()
    };
    if external {
        snippet.url = reference;
    } else {
        let data = source.read(&reference);
        let name = reference.strip_prefix("snippet-").unwrap_or(&reference);
        let Some((name, data)) = source.attach(name, data, topic.attached()) else { return };
        (snippet.name, snippet.data) = (name, data);
    }
    topic.snippet = Some(snippet);
}

fn read_topic(markup: &str, source: &mut Source, project: &Project) -> Result<Topic, String> {
    let doc = parse(markup)?;
    let root = doc.root_element();
    let t = child(root, "Topic").ok_or("no Topic element")?;
    let guid = t.attribute("Guid").ok_or("Topic without Guid")?.to_lowercase();
    let attribute = |n: &str| t.attribute(n).unwrap_or_default().to_string();
    let mut topic = Topic {
        guid,
        title: text(t, "Title"),
        description: text(t, "Description"),
        status: attribute("TopicStatus"),
        kind: attribute("TopicType"),
        priority: text(t, "Priority"),
        assignee: text(t, "AssignedTo"),
        // 2.1은 Labels가 값을 직접 갖고, 3.0은 Label을 묶는다.
        labels: t
            .children()
            .filter(|c| c.tag_name().name() == "Labels")
            .flat_map(|c| c.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        due: text(t, "DueDate"),
        author: text(t, "CreationAuthor"),
        created: text(t, "CreationDate"),
        modified: text(t, "ModifiedDate"),
        ..Topic::default()
    };
    topic.clash = named(t, "ReferenceLink").filter_map(|l| l.text()).find_map(|l| {
        let mut parts = l.trim().strip_prefix("giteul://clash/")?.splitn(3, '/');
        let (a, b) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
        Some((parts.next()?.to_string(), a, b))
    });
    read_documents(t, &mut topic, source);
    read_snippet(t, &mut topic, source);
    topic.related = named(t, "RelatedTopic").filter_map(|r| r.attribute("Guid")).map(str::to_lowercase).collect();
    // Comment 요소 안에 같은 이름의 본문 요소가 있으므로 Guid가 있는 것만 주석이다.
    for c in named(root, "Comment").filter(|c| c.attribute("Guid").is_some()) {
        topic.comments.push(Comment {
            guid: c.attribute("Guid").unwrap_or_default().to_lowercase(),
            author: text(c, "Author"),
            date: text(c, "Date"),
            text: text(c, "Comment"),
            view: child(c, "Viewpoint").and_then(|v| v.attribute("Guid")).unwrap_or_default().to_lowercase(),
        });
    }
    let references = root
        .descendants()
        .filter(|n| n.is_element() && matches!(n.tag_name().name(), "Viewpoints" | "ViewPoint") && n.attribute("Guid").is_some());
    for r in references {
        let guid = r.attribute("Guid").unwrap_or_default().to_lowercase();
        let name = text(r, "Viewpoint");
        let Some(data) = source.read(&name) else {
            if !name.is_empty() {
                source.problem(format!("{name}: viewpoint file is missing"));
            }
            continue;
        };
        // 뷰포인트 하나가 손상되어도 이슈는 남긴다.
        let mut view = match read_view(&String::from_utf8_lossy(&data), guid, project) {
            Ok(Some(view)) => view,
            Ok(None) => {
                source.problem(format!("{name}: no usable camera"));
                continue;
            }
            Err(e) => {
                source.problem(format!("{name}: {e}"));
                continue;
            }
        };
        let snapshot = text(r, "Snapshot");
        if snapshot.to_lowercase().ends_with(".png") {
            match source.read(&snapshot).map(|d| STANDARD.encode(d)).filter(|d| decode_png(d).is_some()) {
                Some(data) => view.snapshot = data,
                None => source.problem(format!("{snapshot}: snapshot is missing or damaged")),
            }
        }
        topic.views.push(view);
    }
    Ok(topic)
}

/// BCF 파일의 이슈를 읽는다. 두 번째 값은 읽지 못한 항목의 설명.
pub fn read(data: &[u8], project: &Project) -> Result<(Vec<Topic>, Vec<String>), String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(data)).map_err(|e| e.to_string())?;
    let names: Vec<String> = zip.file_names().filter_map(|n| n.ok()).map(|n| n.into_owned()).collect();
    let mut total = 0;
    let mut file = |name: &str| -> Option<Vec<u8>> {
        let entry = zip.by_name(name).ok()?;
        let mut out = Vec::new();
        entry.take(FILE_LIMIT + 1).read_to_end(&mut out).ok()?;
        total += out.len() as u64;
        (out.len() as u64 <= FILE_LIMIT && total <= TOTAL_LIMIT).then_some(out)
    };
    let version = file("bcf.version").ok_or("bcf.version is missing")?;
    let version = String::from_utf8_lossy(&version).into_owned();
    let id = parse(&version)?.root_element().attribute("VersionId").unwrap_or_default().to_string();
    if !(id.starts_with("2.") || id.starts_with("3.")) {
        return Err(format!("unsupported BCF version {id}"));
    }
    let (mut topics, mut problems) = (vec![], vec![]);
    let documents = file("documents.xml").map(|d| document_list(&String::from_utf8_lossy(&d))).unwrap_or_default();
    let mut markups: Vec<&String> = names.iter().filter(|n| n.ends_with("markup.bcf")).collect();
    markups.sort();
    for name in markups {
        let folder = name.trim_end_matches("markup.bcf");
        let Some(markup) = file(name) else {
            problems.push(format!("{name}: cannot read"));
            continue;
        };
        let mut source = Source { file: &mut file, folder, documents: &documents, problems: &mut problems };
        match read_topic(&String::from_utf8_lossy(&markup), &mut source, project) {
            Ok(t) if topics.iter().any(|x: &Topic| x.guid == t.guid) => problems.push(format!("{name}: duplicate topic Guid")),
            Ok(t) => topics.push(t),
            Err(e) => problems.push(format!("{name}: {e}")),
        }
    }
    Ok((topics, problems))
}

/// 가져온 이슈를 합친다. 반환은 (추가, 갱신, 그대로).
pub fn merge(into: &mut Vec<Topic>, incoming: Vec<Topic>) -> (usize, usize, usize) {
    let (mut added, mut updated, mut kept) = (0, 0, 0);
    let stamp = |t: &Topic| if t.modified.is_empty() { t.created.clone() } else { t.modified.clone() };
    for mut new in incoming {
        let Some(old) = into.iter_mut().find(|t| t.guid == new.guid) else {
            into.push(new);
            added += 1;
            continue;
        };
        let before = old.clone();
        // 양쪽의 주석과 뷰포인트는 모두 남기고, 나머지는 나중에 고친 쪽을 따른다.
        let newer = stamp(&new) >= stamp(old);
        if !newer {
            std::mem::swap(old, &mut new);
        }
        let other = std::mem::replace(old, new);
        for c in other.comments {
            if !old.comments.iter().any(|x| x.guid == c.guid) {
                old.comments.push(c);
            }
        }
        for v in other.views {
            if !old.views.iter().any(|x| x.guid == v.guid) {
                old.views.push(v);
            }
        }
        old.comments.sort_by(|a, b| a.date.cmp(&b.date));
        for d in other.documents {
            if !old.documents.iter().any(|x| x.guid == d.guid) {
                old.documents.push(d);
            }
        }
        for g in other.related {
            if !old.related.contains(&g) {
                old.related.push(g);
            }
        }
        if old.snippet.is_none() {
            old.snippet = other.snippet;
        }
        if old.clash.is_none() {
            old.clash = other.clash;
        }
        if *old == before { kept += 1 } else { updated += 1 }
    }
    (added, updated, kept)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn sample() -> (Project, Vec<Topic>) {
        let mut p = crate::sample_project();
        p.name = "Sample".into();
        p.location = Location { east: 12_000.0, north: -3_000.0, elevation: 500.0, angle: 15.0 };
        let ids: Vec<u64> = p.elements.iter().map(|e| e.id).take(3).collect();
        let mut camera = Camera3D::new();
        camera.target = DVec3::new(4000.0, 3000.0, 1500.0);
        let settings = ViewSettings {
            section_box: Some([DVec3::new(-1000.0, -1000.0, -500.0), DVec3::new(9000.0, 7000.0, 2500.0)]),
            ..ViewSettings::default()
        };
        let lines = vec![vec![[-0.1, -0.1], [0.1, -0.1], [0.1, 0.1]], vec![[0.2, 0.0], [0.3, 0.05]]];
        let mut view = TopicView::capture(&p, &camera, settings, &ids[..2], &ids[2..], lines);
        view.snapshot = encode_png(4, 2, &[200; 32]).unwrap();
        view.coloring = vec![("FF453A".into(), vec![crate::ifc::element_guid(ids[0])])];
        let mut plan =
            TopicView::capture(&p, &Camera3D { pitch: std::f64::consts::FRAC_PI_2, ortho: true, ..camera }, settings, &[], &[], vec![]);
        plan.view.settings.section_box = None;
        let comment = Comment {
            guid: new_guid(),
            author: "kim@example.com".into(),
            date: iso(1_800_000_000),
            text: "확인 <필요> & \"검토\"".into(),
            view: view.guid.clone(),
        };
        let topic = Topic {
            guid: new_guid(),
            title: "벽과 문 간섭".into(),
            description: "First line\nSecond line".into(),
            status: "Open".into(),
            kind: "Clash".into(),
            priority: "High".into(),
            assignee: "lee@example.com".into(),
            labels: vec!["구조".into(), "1F".into()],
            due: iso(1_900_000_000),
            author: "kim@example.com".into(),
            created: iso(1_790_000_000),
            modified: iso(1_800_000_000),
            comments: vec![comment],
            views: vec![view, plan],
            clash: Some(("Clash 1".into(), ids[0], ids[1])),
            documents: vec![
                Document { guid: new_guid(), name: "note.txt".into(), data: STANDARD.encode("메모"), ..Document::default() },
                Document { guid: new_guid(), url: "https://example.com/spec".into(), description: "Spec".into(), ..Document::default() },
            ],
            snippet: Some(Snippet {
                kind: "IFC4".into(),
                name: "part.ifc".into(),
                data: STANDARD.encode("ISO-10303-21;"),
                ..Snippet::default()
            }),
            related: vec![new_guid()],
        };
        let bare = Topic { guid: new_guid(), title: "Bare".into(), created: iso(0), author: "a".into(), ..Topic::default() };
        (p, vec![topic, bare])
    }

    fn close(a: &Viewpoint, b: &Viewpoint) {
        let (fa, fb) = (axes(a), axes(b));
        assert!(fa.0.distance(fb.0) < 1e-6 && fa.1.distance(fb.1) < 1e-6, "{a:?} / {b:?}");
    }

    #[test]
    fn linked_objects_stay_connected_across_reload() {
        let mut p = Project::new();
        let level = p.levels[0].id;
        let mut source = crate::link::tests::walls(2);
        let load = |s: &Project, p: &Project| crate::link::from_gtl(s, p.location, "a").unwrap();
        let link = p.add_link(level, "a.gtl".into(), String::new(), load(&source, &p));
        p.add_link(level, "a.gtl".into(), String::new(), load(&source, &p));
        assert_eq!(p.underlays[1].name, "a.gtl (2)");
        let ids: Vec<u64> = p.underlays[0].objects.iter().map(|o| o.id).collect();
        let camera = Camera3D::new();
        let mut view = TopicView::capture(&p, &camera, ViewSettings::default(), &ids[1..], &ids[..1], vec![]);
        view.coloring = vec![("FF00FF00".into(), vec![view.linked[0].guid.clone()])];
        assert!(view.selection.is_empty() && view.linked[0].model == "a.gtl");
        assert_eq!((view.selected(&p), view.hidden(&p)), (vec![ids[1]], vec![ids[0]]));
        assert_eq!(view.colors(&p).get(&ids[1]), Some(&[0.0, 1.0, 0.0]));
        let topic = Topic { guid: new_guid(), title: "L".into(), views: vec![view], ..Topic::default() };
        for version21 in [true, false] {
            let (read, problems) = read(&write(&p, std::slice::from_ref(&topic), version21).unwrap(), &p).unwrap();
            assert!(problems.is_empty(), "{problems:?}");
            let v = &read[0].views[0];
            assert_eq!((&v.linked, &v.linked_exceptions), (&topic.views[0].linked, &topic.views[0].linked_exceptions));
            assert_eq!(v.selected(&p), vec![ids[1]]);
        }
        // 다른 프로그램은 링크 표시 없이 GUID만 적는다. 프로젝트에 없으면 링크에서 찾는다.
        let mut external = topic.views[0].clone();
        external.selection = vec![external.linked.remove(0).guid];
        p.elements.clear();
        assert!(external.selected(&p).contains(&ids[1]));
        // 객체가 사라지면 연결 끊김, 다시 생기면 복구
        let removed = source.elements.pop().unwrap();
        assert!(p.reload_link(link, String::new(), load(&source, &p)));
        assert!(topic.views[0].selected(&p).is_empty());
        assert_eq!(topic.views[0].broken(&p).len(), 1);
        source.elements.push(removed);
        assert!(p.reload_link(link, String::new(), load(&source, &p)));
        assert_eq!(topic.views[0].selected(&p).len(), 1);
        assert!(topic.views[0].broken(&p).is_empty());
    }

    #[test]
    fn documents_snippet_and_related_topics_round_trip() {
        let p = Project::new();
        let other = new_guid();
        let data = STANDARD.encode(b"%PDF-1.4 test");
        let topic = Topic {
            guid: new_guid(),
            title: "D".into(),
            author: "a".into(),
            created: iso(0),
            related: vec![other.clone()],
            documents: vec![
                Document {
                    guid: new_guid(),
                    name: "plan.pdf".into(),
                    description: "Plan".into(),
                    data: data.clone(),
                    ..Document::default()
                },
                Document { guid: new_guid(), url: "https://example.com/a".into(), description: "Web".into(), ..Document::default() },
            ],
            snippet: Some(Snippet {
                kind: "IFC4".into(),
                schema: "https://example.com/ifc.xsd".into(),
                name: "part.ifc".into(),
                data: STANDARD.encode(b"ISO-10303-21;"),
                url: String::new(),
            }),
            ..Topic::default()
        };
        for version21 in [true, false] {
            let file = write(&p, std::slice::from_ref(&topic), version21).unwrap();
            let (read, problems) = read(&file, &p).unwrap();
            assert!(problems.is_empty(), "{problems:?}");
            let t = &read[0];
            assert_eq!(t.related, vec![other.clone()]);
            assert_eq!((t.documents.len(), &t.documents[0].name, &t.documents[0].data), (2, &"plan.pdf".to_string(), &data));
            assert_eq!(t.documents[1].url, "https://example.com/a");
            assert_eq!(t.snippet, topic.snippet);
        }
    }

    #[test]
    fn damaged_parts_are_reported_and_the_topic_is_kept() {
        let p = Project::new();
        let guid = new_guid();
        let markup = format!(
            "<Markup><Topic Guid=\"{guid}\"><Title>x</Title><DocumentReference Guid=\"{g}\"><ReferencedDocument>../../../etc/passwd</ReferencedDocument></DocumentReference><DocumentReference><ReferencedDocument>a.exe</ReferencedDocument></DocumentReference></Topic><Viewpoints Guid=\"{g}\"><Viewpoint>bad.bcfv</Viewpoint></Viewpoints><Viewpoints Guid=\"{h}\"><Viewpoint>none.bcfv</Viewpoint></Viewpoints></Markup>",
            g = new_guid(),
            h = new_guid()
        );
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, data) in [
            ("bcf.version".to_string(), "<Version VersionId=\"2.1\"/>".to_string()),
            (format!("{guid}/markup.bcf"), markup),
            (format!("{guid}/bad.bcfv"), "<VisualizationInfo".into()),
            (format!("{guid}/a.exe"), "MZ".into()),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(data.as_bytes()).unwrap();
        }
        let (read, problems) = read(&zip.finish().unwrap().into_inner(), &p).unwrap();
        assert_eq!((read.len(), read[0].views.len(), read[0].documents.len()), (1, 0, 0));
        assert_eq!(problems.len(), 4, "{problems:?}");
    }

    #[test]
    fn dates_and_guids_have_the_right_form() {
        assert_eq!(iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso(951_782_400), "2000-02-29T00:00:00Z");
        let (a, b) = (new_guid(), new_guid());
        assert!(a.len() == 36 && a != b && a.chars().all(|c| c == '-' || c.is_ascii_hexdigit()));
    }

    #[test]
    fn both_versions_round_trip() {
        let (p, topics) = sample();
        for version21 in [true, false] {
            let data = write(&p, &topics, version21).unwrap();
            let (mut read, problems) = read(&data, &p).unwrap();
            assert!(problems.is_empty(), "{problems:?}");
            read.sort_by_key(|t| topics.iter().position(|x| x.guid == t.guid));
            assert_eq!(read.len(), 2);
            let (a, b) = (&topics[0], &read[0]);
            assert_eq!((&a.title, &a.description, &a.status, &a.assignee), (&b.title, &b.description, &b.status, &b.assignee));
            assert_eq!((&a.priority, &a.kind, &a.labels, &a.due), (&b.priority, &b.kind, &b.labels, &b.due));
            assert_eq!((&a.comments, &a.clash, &a.modified), (&b.comments, &b.clash, &b.modified));
            let (v, w) = (&a.views[0], &b.views[0]);
            assert_eq!((&v.selection, &v.exceptions, &v.coloring, &v.snapshot), (&w.selection, &w.exceptions, &w.coloring, &w.snapshot));
            assert_eq!(w.hidden(&p), v.hidden(&p));
            assert_eq!(w.selected(&p).len(), 2);
            close(&v.view, &w.view);
            close(&a.views[1].view, &b.views[1].view);
            assert!(w.view.ortho == v.view.ortho && b.views[1].view.ortho);
            // 레드라인은 화면에서 같은 자리에 온다.
            assert_eq!(w.view.redlines.len(), 2);
            for (x, y) in v.view.redlines.iter().flatten().zip(w.view.redlines.iter().flatten()) {
                assert!((x[0] - y[0]).abs() < 1e-3 && (x[1] - y[1]).abs() < 1e-3, "{x:?} {y:?}");
            }
            let [lo, hi] = w.view.settings.section_box.unwrap();
            let [a0, b0] = v.view.settings.section_box.unwrap();
            assert!(lo.distance(a0) < 0.01 && hi.distance(b0) < 0.01);
            // 다시 내보내도 읽힌다.
            assert_eq!(super::read(&write(&p, &read, !version21).unwrap(), &p).unwrap().0.len(), 2);
        }
    }

    #[test]
    fn issues_survive_saving_and_reopening() {
        let (mut p, topics) = sample();
        // 이슈가 없는 파일에는 항목을 쓰지 않아 이전 버전과 같다.
        assert!(!serde_json::to_string(&p).unwrap().contains("\"issues\""));
        p.issues = topics;
        let path = std::env::temp_dir().join(format!("giteul-bcf-{}.gtl", std::process::id()));
        p.save(&path).unwrap();
        let back = Project::load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(back.issues, p.issues);
    }

    #[test]
    fn merging_keeps_both_sides_and_follows_the_newer_one() {
        let (_, topics) = sample();
        let mut mine = topics.clone();
        let mut theirs = topics.clone();
        theirs[0].status = "Resolved".into();
        theirs[0].modified = iso(1_810_000_000);
        theirs[0].comments = vec![Comment { guid: new_guid(), date: iso(1_810_000_000), ..Comment::default() }];
        assert_eq!(merge(&mut mine, theirs), (0, 1, 1));
        assert_eq!((mine[0].status.as_str(), mine[0].comments.len()), ("Resolved", 2));
        // 오래된 파일은 상태를 되돌리지 않는다.
        merge(&mut mine, topics.clone());
        assert_eq!((mine[0].status.as_str(), mine[0].comments.len()), ("Resolved", 2));
    }

    #[test]
    fn damaged_files_are_rejected_or_reported() {
        let (p, topics) = sample();
        assert!(read(b"not a zip", &p).is_err());
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("bcf.version", options).unwrap();
        zip.write_all(b"<Version VersionId=\"2.1\"/>").unwrap();
        zip.start_file("x/markup.bcf", options).unwrap();
        zip.write_all(b"<Markup><Topic").unwrap();
        let data = zip.finish().unwrap().into_inner();
        let (read_topics, problems) = read(&data, &p).unwrap();
        assert!(read_topics.is_empty() && problems.len() == 1);
        let data = write(&p, &topics, true).unwrap();
        assert!(read(&data[..data.len() / 2], &p).is_err());
    }

    /// GITEUL_BCF_OUT에 폴더를 주면 검증용 샘플 파일을 쓴다.
    #[test]
    fn write_samples() {
        let Ok(dir) = std::env::var("GITEUL_BCF_OUT") else { return };
        let (p, topics) = sample();
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::path::Path::new(&dir);
        std::fs::write(dir.join("sample-2.1.bcf"), write(&p, &topics, true).unwrap()).unwrap();
        std::fs::write(dir.join("sample-3.0.bcf"), write(&p, &topics, false).unwrap()).unwrap();
        std::fs::write(dir.join("sample.ifc"), crate::ifc::export(&p)).unwrap();
        p.save(&dir.join("sample.gtl")).unwrap();
    }

    /// GITEUL_BCF_IN 폴더의 모든 BCF 파일을 읽어 본다 (다른 프로그램의 파일 확인용).
    #[test]
    fn read_external_files() {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| ["bcf", "bcfzip"].iter().any(|k| x.eq_ignore_ascii_case(k))) {
                    out.push(p);
                }
            }
        }
        let Ok(dir) = std::env::var("GITEUL_BCF_IN") else { return };
        let mut files = vec![];
        walk(std::path::Path::new(&dir), &mut files);
        files.retain(|f| std::fs::read(f).is_ok_and(|d| d.starts_with(b"PK")));
        let p = Project::new();
        let (mut ok, mut topics, mut views, mut failed) = (0, 0, 0, vec![]);
        for f in &files {
            match read(&std::fs::read(f).unwrap(), &p) {
                Ok((t, problems)) if problems.is_empty() => {
                    ok += 1;
                    topics += t.len();
                    views += t.iter().map(|t| t.views.len()).sum::<usize>();
                }
                Ok((_, problems)) => failed.push(format!("{}: {problems:?}", f.display())),
                Err(e) => failed.push(format!("{}: {e}", f.display())),
            }
        }
        println!("BCF files {} read {ok} topics {topics} views {views}\n{}", files.len(), failed.join("\n"));
    }

    /// 외부 프로그램(tools/verify_interop.py)으로 검사할 파일을 GITEUL_INTEROP 폴더에 쓴다.
    #[test]
    #[ignore = "tools/verify_interop.py에서 실행"]
    fn write_interop_samples() {
        use crate::model::{History, Kind};
        let Ok(out) = std::env::var("GITEUL_INTEROP") else { return };
        let out = std::path::PathBuf::from(out);
        std::fs::create_dir_all(&out).unwrap();
        // 공유·비공유 중첩 구성요소, 기운 객체, 벽이 있는 모델
        let mut p: Project = serde_json::from_str(include_str!("testdata/v2.gtl")).unwrap();
        let mut history: History<Project> = Default::default();
        let level = p.levels[0].id;
        let wall = p.types.iter().find(|t| t.category == crate::model::Category::Wall).unwrap().id;
        let wall = history.run(&mut p, |p| {
            p.add(
                wall,
                Kind::Wall {
                    a: DVec2::new(0.0, 3000.0),
                    b: DVec2::new(5000.0, 3000.0),
                    location: crate::model::LocationLine::Center,
                    base: level,
                    base_offset: 0.0,
                    top: crate::model::WallTop::Unconnected(2700.0),
                    bulge: 0.0,
                },
            )
        });
        let ty = p.element(25).unwrap().type_id;
        let tilted = p.add(ty, Kind::Component { level, offset: 200.0, position: DVec2::new(-3000.0, -1000.0), angle: 0.6 });
        p.tilts.insert(tilted, crate::host::Tilt { up: [0.3, 0.4, 0.75f64.sqrt()], pivot: 0.0 });
        let parts: Vec<String> = vec!["11".into(), "12".into()];
        let mut expected = serde_json::Map::new();
        for s in p.prisms() {
            let guid = s.part.as_deref().map_or_else(|| crate::ifc::element_guid(s.owner), |x| crate::ifc::part_element_guid(s.owner, x));
            let top = s.top_poly().to_vec();
            let corners = s.poly.iter().map(|q| q.extend(s.z0 + s.lift(*q))).chain(top.iter().map(|q| q.extend(s.z1 + s.lift(*q))));
            let entry = expected.entry(guid).or_insert_with(|| serde_json::json!([[1e12, 1e12, 1e12], [-1e12, -1e12, -1e12]]));
            for c in corners {
                for (i, v) in c.to_array().into_iter().enumerate() {
                    entry[0][i] = serde_json::json!(entry[0][i].as_f64().unwrap().min(v));
                    entry[1][i] = serde_json::json!(entry[1][i].as_f64().unwrap().max(v));
                }
            }
        }
        std::fs::write(out.join("model.ifc"), crate::ifc::export(&p)).unwrap();
        let camera = Camera3D { target: DVec3::new(2500.0, 3000.0, 1000.0), yaw: 0.7, pitch: 0.4, distance: 8000.0, ..Camera3D::new() };
        let mut view = TopicView::capture(&p, &camera, ViewSettings::default(), &[wall, tilted], &[], vec![]);
        view.selection.extend(parts.iter().map(|x| crate::ifc::part_element_guid(25, x)));
        view.snapshot = encode_png(4, 2, &[200; 32]).unwrap();
        let topic = Topic {
            guid: new_guid(),
            title: "Interop 확인".into(),
            description: "Shared parts".into(),
            status: "Open".into(),
            kind: "Issue".into(),
            author: "a@example.com".into(),
            created: iso(1_790_000_000),
            comments: vec![Comment {
                guid: new_guid(),
                author: "a@example.com".into(),
                date: iso(1_790_000_100),
                text: "마크업 <확인>".into(),
                view: view.guid.clone(),
            }],
            views: vec![view.clone()],
            ..Topic::default()
        };
        for (name, v21) in [("issues21.bcfzip", true), ("issues30.bcfzip", false)] {
            let data = write(&p, std::slice::from_ref(&topic), v21).unwrap();
            let (back, problems) = read(&data, &p).unwrap();
            assert!(problems.is_empty(), "{problems:?}");
            assert_eq!((back[0].comments.len(), back[0].views.len()), (1, 1));
            std::fs::write(out.join(name), data).unwrap();
        }
        let eye = camera.eye();
        let manifest = serde_json::json!({
            "boxes": expected,
            "selection": view.selection,
            "eye": eye.to_array(),
            "target": camera.target.to_array(),
            "location": [p.location.east, p.location.north, p.location.elevation, p.location.angle],
        });
        std::fs::write(out.join("expected.json"), manifest.to_string()).unwrap();
    }
}
