//! 링크 모델(IFC·GTL)을 객체 단위의 읽기 전용 참조 모델로 다룬다.
//! 삼각형은 `Underlay::mesh` 하나에 모으고, 객체는 그 안의 구간을 가리킨다.

use crate::compare;
use crate::i18n::tr;
use crate::ifc_import::{self, Object};
use crate::model::{LinkObject, Location, Project, Underlay};
use glam::{DMat2, DVec2, DVec3};
use std::collections::HashMap;
use std::path::Path;

/// 링크 하나에 담는 삼각형 수의 상한
const LIMIT: usize = 200_000;

/// 읽어 온 객체 하나. 좌표는 현재 프로젝트 기준(mm)
pub struct Item {
    pub data: LinkObject,
    pub mesh: Vec<[DVec3; 3]>,
}

pub struct Loaded {
    /// 원본 모델 식별자
    pub model_id: String,
    pub items: Vec<Item>,
    /// 상한을 넘어 형상을 뺀 객체 수
    pub skipped: usize,
}

fn item(o: Object) -> Item {
    let family = o.type_name.split_once(" : ").map_or_else(String::new, |(f, _)| f.to_string());
    Item {
        data: LinkObject {
            source_id: o.id,
            guid: o.guid,
            class: o.class,
            name: o.name,
            family,
            type_name: o.type_name,
            properties: o.properties,
            ..Default::default()
        },
        mesh: o.mesh,
    }
}

fn limit(model_id: String, mut items: Vec<Item>) -> Result<Loaded, String> {
    let (mut total, mut skipped) = (0, 0);
    for i in &mut items {
        if total + i.mesh.len() > LIMIT {
            i.mesh.clear();
            skipped += 1;
        }
        total += i.mesh.len();
    }
    if total == 0 {
        return Err(tr("No supported geometry in the file", "읽을 수 있는 형상이 없습니다").into());
    }
    Ok(Loaded { model_id, items, skipped })
}

pub fn from_ifc(text: &str) -> Result<Loaded, String> {
    let objects = ifc_import::parse_objects(text)?;
    limit(ifc_import::model_id(text), objects.into_iter().map(item).collect())
}

/// 다른 기틀 프로젝트. 측량 좌표를 맞춰 `host` 좌표로 옮긴다.
pub fn from_gtl(source: &Project, host: Location, name: &str) -> Result<Loaded, String> {
    let turn = DMat2::from_angle(-host.angle.to_radians());
    let place = |p: DVec3| (turn * (p.truncate() - DVec2::new(host.east, host.north))).extend(p.z - host.elevation);
    let mut items: Vec<Item> = compare::from_project(source).into_iter().map(item).collect();
    for i in &mut items {
        i.mesh.iter_mut().flatten().for_each(|p| *p = place(*p));
    }
    // 원본이 가진 링크의 객체도 함께 가져온다.
    let (from, angle) = (source.location, source.location.angle.to_radians());
    let world = |p: DVec3| (DMat2::from_angle(angle) * p.truncate() + DVec2::new(from.east, from.north)).extend(p.z + from.elevation);
    for u in &source.underlays {
        let shown = |mesh: &[[DVec3; 3]]| mesh.iter().map(|t| t.map(|p| place(world(p)))).collect::<Vec<_>>();
        if u.objects.is_empty() && !u.mesh.is_empty() {
            let data = LinkObject { name: u.name.clone(), class: "Link".into(), ..Default::default() };
            items.push(Item { data, mesh: shown(&u.mesh) });
        }
        for o in &u.objects {
            items.push(Item { data: LinkObject { id: 0, ..o.clone() }, mesh: shown(u.triangles(o)) });
        }
    }
    limit(format!("gtl:{name}"), items)
}

pub fn read(path: &Path, host: Location) -> Result<Loaded, String> {
    let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gtl")) {
        from_gtl(&Project::load(path)?, host, &name)
    } else {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        from_ifc(&String::from_utf8_lossy(&bytes))
    }
}

/// 비교에 쓸 링크 객체: (IFC 링크인가, 원본 좌표의 객체). 객체 번호는 링크 객체의 번호다.
pub fn compare_objects(host: &Project, id: u64) -> Option<(bool, Vec<ifc_import::Object>)> {
    let u = host.underlays.iter().find(|u| u.id == id && !u.objects.is_empty())?;
    let ifc = !u.model_id.starts_with("gtl:");
    let (at, angle) = (host.location, host.location.angle.to_radians());
    // GTL 링크는 가져올 때 지금 프로젝트 좌표로 옮겼으므로 측량 좌표로 되돌린다.
    let world = |p: DVec3| (DMat2::from_angle(angle) * p.truncate() + DVec2::new(at.east, at.north)).extend(p.z + at.elevation);
    let objects = u
        .objects
        .iter()
        .map(|o| ifc_import::Object {
            id: o.id,
            guid: o.guid.clone(),
            class: o.class.clone(),
            name: o.name.clone(),
            type_name: o.type_name.clone(),
            properties: o.properties.clone(),
            mesh: u.triangles(o).iter().map(|t| t.map(|p| if ifc { u.source_point(p) } else { world(u.source_point(p)) })).collect(),
        })
        .collect();
    Some((ifc, objects))
}

impl Project {
    /// 링크 모델을 추가하고 번호를 돌려준다.
    pub fn add_link(&mut self, level: u64, name: String, path: String, loaded: Loaded) -> u64 {
        // 이슈가 링크를 이름으로 찾으므로 이름이 겹치지 않게 한다.
        let base = name.clone();
        let name = std::iter::once(name)
            .chain((2..).map(|n| format!("{base} ({n})")))
            .find(|n| !self.underlays.iter().any(|u| u.name == *n))
            .unwrap_or(base.clone());
        self.add_underlay(level, name, vec![], vec![]);
        let id = self.underlays.last().map_or(0, |u| u.id);
        if let Some(u) = self.underlays.last_mut() {
            u.path = path;
        }
        self.fill_link(id, loaded);
        id
    }

    /// 다시 읽은 내용으로 바꾼다. GUID가 같은 객체는 번호와 표시 상태가 유지되고, 옮기거나 돌린 위치도 유지된다.
    pub fn reload_link(&mut self, id: u64, path: String, loaded: Loaded) -> bool {
        let Some(u) = self.underlays.iter_mut().find(|u| u.id == id) else { return false };
        u.path = path;
        self.fill_link(id, loaded);
        true
    }

    fn fill_link(&mut self, id: u64, loaded: Loaded) {
        let Some(at) = self.underlays.iter().position(|u| u.id == id) else { return };
        let mut old: HashMap<String, Vec<(u64, bool)>> = HashMap::new();
        for o in std::mem::take(&mut self.underlays[at].objects).into_iter().rev() {
            old.entry(o.guid).or_default().push((o.id, o.hidden));
        }
        let (mut mesh, mut objects) = (vec![], vec![]);
        for item in loaded.items {
            let mut data = item.data;
            let kept = (!data.guid.is_empty()).then(|| old.get_mut(&data.guid)?.pop()).flatten();
            (data.id, data.hidden) = kept.unwrap_or_else(|| (self.take_id(), false));
            (data.start, data.len) = (mesh.len(), item.mesh.len());
            mesh.extend(item.mesh);
            objects.push(data);
        }
        let u = &mut self.underlays[at];
        let turn = DVec2::from_angle(u.angle.to_radians());
        mesh.iter_mut().flatten().for_each(|p| *p = (turn.rotate(p.truncate()) + u.shift).extend(p.z));
        u.lines = ifc_import::plan_lines(&mesh);
        (u.mesh, u.objects, u.model_id) = (mesh, objects, loaded.model_id);
    }

    /// 객체 번호로 링크와 객체를 찾는다.
    pub fn link_object(&self, id: u64) -> Option<(&Underlay, &LinkObject)> {
        self.underlays.iter().find_map(|u| u.objects.iter().find(|o| o.id == id).map(|o| (u, o)))
    }

    /// 평면에서 `p`에 걸리는 링크 객체. 여럿이면 가장 작은 것을 고른다.
    pub fn link_at(&self, level: u64, p: DVec2, tol: f64, skip: impl Fn(u64) -> bool) -> Option<u64> {
        let mut best: Option<(f64, u64)> = None;
        for u in self.underlays.iter().filter(|u| u.level == level) {
            for o in u.objects.iter().filter(|o| !o.hidden && !skip(o.id)) {
                let mesh = u.triangles(o);
                if !mesh.iter().any(|t| near(t.map(|q| q.truncate()), p, tol)) {
                    continue;
                }
                let (lo, hi) =
                    mesh.iter().flatten().fold((DVec2::MAX, DVec2::MIN), |(lo, hi), q| (lo.min(q.truncate()), hi.max(q.truncate())));
                let area = (hi - lo).x * (hi - lo).y;
                if best.is_none_or(|b| area < b.0) {
                    best = Some((area, o.id));
                }
            }
        }
        best.map(|b| b.1)
    }
}

/// 점이 삼각형 안이거나 변에서 `tol` 이내인지
fn near(t: [DVec2; 3], p: DVec2, tol: f64) -> bool {
    let lo = t[0].min(t[1]).min(t[2]) - tol;
    let hi = t[0].max(t[1]).max(t[2]) + tol;
    if p.cmplt(lo).any() || p.cmpgt(hi).any() {
        return false;
    }
    let side = |i: usize| (t[(i + 1) % 3] - t[i]).perp_dot(p - t[i]);
    let s = [side(0), side(1), side(2)];
    let inside = (s.iter().all(|v| *v > 0.0) || s.iter().all(|v| *v < 0.0)) && (t[1] - t[0]).perp_dot(t[2] - t[0]).abs() > 1e-6;
    inside
        || (0..3).any(|i| {
            let (a, b) = (t[i], t[(i + 1) % 3]);
            let k = ((p - a).dot(b - a) / (b - a).length_squared().max(1e-30)).clamp(0.0, 1.0);
            p.distance(a.lerp(b, k)) <= tol
        })
}

impl Underlay {
    /// 평면에 그릴 선. 숨긴 객체가 있으면 보이는 객체만으로 다시 만든다.
    pub fn shown_lines(&self, hidden: &std::collections::HashSet<u64>) -> std::borrow::Cow<'_, [[DVec2; 2]]> {
        let shown = |o: &LinkObject| !o.hidden && !hidden.contains(&o.id);
        if self.objects.iter().all(shown) {
            return std::borrow::Cow::Borrowed(&self.lines);
        }
        let mesh: Vec<[DVec3; 3]> = self.objects.iter().filter(|o| shown(o)).flat_map(|o| self.triangles(o).to_vec()).collect();
        std::borrow::Cow::Owned(ifc_import::plan_lines(&mesh))
    }

    pub fn triangles(&self, o: &LinkObject) -> &[[DVec3; 3]] {
        self.mesh.get(o.start..o.start.saturating_add(o.len)).unwrap_or_default()
    }

    /// 객체의 범위 (현재 프로젝트 좌표)
    pub fn bounds(&self, o: &LinkObject) -> Option<(DVec3, DVec3)> {
        let points = self.triangles(o).iter().flatten().copied();
        Some((points.clone().reduce(|a, b| a.min(b))?, points.reduce(|a, b| a.max(b))?))
    }

    /// 옮기거나 돌리기 전, 불러온 그대로의 좌표
    pub fn source_point(&self, p: DVec3) -> DVec3 {
        DVec2::from_angle(-self.angle.to_radians()).rotate(p.truncate() - self.shift).extend(p.z)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::model::{Kind, LocationLine, WallTop};

    pub(crate) fn walls(count: usize) -> Project {
        let mut p = Project::new();
        let (type_id, level) = (p.types[0].id, p.levels[0].id);
        for i in 0..count {
            let y = i as f64 * 4000.0;
            p.add(
                type_id,
                Kind::Wall {
                    a: DVec2::new(0.0, y),
                    b: DVec2::new(3000.0, y),
                    location: LocationLine::Center,
                    base: level,
                    base_offset: 0.0,
                    top: WallTop::Unconnected(2800.0),
                    bulge: 0.0,
                },
            );
        }
        p
    }

    fn host() -> (Project, u64) {
        let p = walls(1);
        let level = p.levels[0].id;
        (p, level)
    }

    #[test]
    fn ifc_and_gtl_links_keep_objects_apart() {
        let (mut p, level) = host();
        let host_ids: Vec<u64> = p.elements.iter().map(|e| e.id).collect();
        let elements = p.elements.clone();
        let source = walls(2);
        let a = p.add_link(level, "a.ifc".into(), String::new(), from_ifc(&crate::ifc::export(&source)).unwrap());
        let gtl = from_gtl(&source, p.location, "b.gtl").unwrap();
        let b = p.add_link(level, "b.gtl".into(), String::new(), gtl);
        assert_eq!(p.underlays.len(), 2);
        let ids: Vec<u64> = p.underlays.iter().flat_map(|u| u.objects.iter().map(|o| o.id)).chain(host_ids).collect();
        assert_eq!(ids.iter().collect::<std::collections::HashSet<_>>().len(), ids.len());
        for u in &p.underlays {
            assert_eq!(u.objects.len(), 2);
            assert_eq!(u.objects.iter().map(|o| o.len).sum::<usize>(), u.mesh.len());
            assert!(u.objects.iter().all(|o| !o.guid.is_empty() && o.len == 12));
        }
        assert_eq!(p.underlays[0].objects[0].guid, p.underlays[1].objects[0].guid);
        assert_eq!(p.problems(), Vec::<String>::new());
        // 객체를 평면에서 고른다. 위의 벽은 두 번째 링크 객체다.
        let found = p.link_at(level, DVec2::new(1500.0, 4000.0), 10.0, |_| false).unwrap();
        assert_eq!(p.link_object(found).unwrap().1.guid, p.underlays[0].objects[1].guid);
        // 링크를 지워도 원본 객체는 그대로다.
        p.underlays.retain(|u| u.id != a && u.id != b);
        assert_eq!(p.elements, elements);
        assert!(p.link_object(found).is_none());
    }

    #[test]
    fn reload_keeps_ids_position_and_visibility() {
        let (mut p, level) = host();
        let mut source = walls(2);
        let link = p.add_link(level, "a.gtl".into(), String::new(), from_gtl(&source, p.location, "a").unwrap());
        let before: Vec<(u64, String)> = p.underlays[0].objects.iter().map(|o| (o.id, o.guid.clone())).collect();
        p.underlays[0].objects[1].hidden = true;
        let center = p.underlays[0].center() + DVec2::new(10000.0, 0.0);
        p.underlays[0].place(center, 90.0);
        let moved = p.underlays[0].mesh.clone();
        assert!(p.reload_link(link, String::new(), from_gtl(&source, p.location, "a").unwrap()));
        let u = &p.underlays[0];
        assert_eq!(u.objects.iter().map(|o| (o.id, o.guid.clone())).collect::<Vec<_>>(), before);
        assert!(u.objects[1].hidden && !u.objects[0].hidden);
        assert!(u.mesh.iter().flatten().zip(moved.iter().flatten()).all(|(a, b)| a.distance(*b) < 1e-6));
        let original = u.source_point(u.mesh[0][0]);
        assert!(original.y.abs() < 101.0 && original.x.abs() < 3101.0, "{original}");
        // 객체가 없어지면 빠지고, 남은 객체는 번호가 같다.
        source.elements.pop();
        assert!(p.reload_link(link, String::new(), from_gtl(&source, p.location, "a").unwrap()));
        assert_eq!(p.underlays[0].objects.len(), 1);
        assert_eq!(p.underlays[0].objects[0].id, before[0].0);
    }

    #[test]
    fn old_link_files_open_and_broken_ones_are_rejected() {
        let (mut p, level) = host();
        p.add_underlay(level, "old".into(), vec![], vec![]);
        let json = serde_json::to_string(&p).unwrap();
        assert!(!json.contains("\"objects\"") && !json.contains("\"shift\""));
        assert_eq!(serde_json::from_str::<Project>(&json).unwrap(), p);
        assert!(from_ifc("hello").is_err());
        assert!(from_ifc("ISO-10303-21;\nDATA;\n#1=IFCWALL(").is_err());
        assert!(read(Path::new("/nonexistent/a.ifc"), p.location).is_err());
    }

    #[test]
    fn gtl_link_follows_survey_coordinates() {
        let (mut p, level) = host();
        let mut source = walls(1);
        source.location.east = 5000.0;
        source.location.elevation = 100.0;
        p.add_link(level, "s".into(), String::new(), from_gtl(&source, p.location, "s").unwrap());
        let u = &p.underlays[0];
        let (lo, hi) = u.bounds(&u.objects[0]).unwrap();
        assert!((lo.x - 5000.0).abs() < 1.0 && (hi.x - 8000.0).abs() < 1.0 && (lo.z - 100.0).abs() < 1e-6, "{lo} {hi}");
    }

    #[test]
    fn several_links_removal_cleanup_and_damaged_files() {
        use crate::bcf::TopicView;
        use crate::model::ViewSettings;
        let (mut p, level) = host();
        let source = walls(2);
        let ifc = crate::ifc::export(&source);
        for name in ["a.ifc", "b.ifc"] {
            p.add_link(level, name.into(), String::new(), from_ifc(&ifc).unwrap());
        }
        for name in ["a.gtl", "b.gtl"] {
            p.add_link(level, name.into(), String::new(), from_gtl(&source, p.location, name).unwrap());
        }
        assert_eq!((p.underlays.len(), p.problems()), (4, vec![]));
        let ids: Vec<u64> = p.underlays.iter().flat_map(|u| u.objects.iter().map(|o| o.id)).collect();
        assert_eq!(ids.iter().collect::<std::collections::HashSet<_>>().len(), 8);
        // 같은 GUID가 여러 링크에 있어도 이슈는 지정한 링크의 객체만 가리킨다.
        let camera = crate::view::Camera3D::new();
        let view = TopicView::capture(&p, &camera, ViewSettings::default(), &ids[2..3], &[], vec![]);
        assert_eq!(view.selected(&p), vec![ids[2]]);
        // 저장 후 다시 열어도 객체별 데이터와 GUID가 유지된다.
        let file = std::env::temp_dir().join(format!("giteul-links-{}.gtl", std::process::id()));
        p.save(&file).unwrap();
        assert_eq!(Project::load(&file).unwrap(), p);
        // 링크를 지우면 객체가 남지 않고 이슈는 연결 끊김이 된다.
        let removed = p.underlays.remove(1);
        assert!(removed.objects.iter().all(|o| p.link_object(o.id).is_none() && !p.has(o.id)));
        assert_eq!((view.selected(&p), view.broken(&p).len()), (vec![], 1));
        assert_eq!(p.problems(), Vec::<String>::new());
        // 손상된 링크 파일은 거절하고 프로젝트는 그대로다.
        let before = p.clone();
        for (name, data) in [("bad.gtl", &b"{\"levels\":"[..]), ("bad.ifc", b"\xff\xfe garbage")] {
            let path = file.with_file_name(format!("giteul-{}-{name}", std::process::id()));
            std::fs::write(&path, data).unwrap();
            assert!(read(&path, p.location).is_err(), "{name}");
            let _ = std::fs::remove_file(path);
        }
        assert_eq!(p, before);
        let _ = std::fs::remove_file(file);
    }
}
