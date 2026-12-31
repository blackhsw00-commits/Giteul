//! 두 버전의 모델 비교 (IFC, GTL).

use crate::i18n::tr;
use crate::ifc_import::{Object, parse_objects};
use crate::model::{Project, triangulate};
use glam::{DMat2, DVec2, DVec3};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Added,
    Deleted,
    Moved,
    Geometry,
    Type,
    Properties,
    /// 같은 객체인지 확실하지 않아 사람이 확인할 짝
    Review,
}

impl Kind {
    pub const ALL: [Kind; 7] = [Kind::Added, Kind::Deleted, Kind::Moved, Kind::Geometry, Kind::Type, Kind::Properties, Kind::Review];
    pub fn label(self) -> &'static str {
        match self {
            Kind::Added => tr("Added", "추가"),
            Kind::Deleted => tr("Deleted", "삭제"),
            Kind::Moved => tr("Moved", "위치 변경"),
            Kind::Geometry => tr("Geometry", "형상 변경"),
            Kind::Type => tr("Type", "유형 변경"),
            Kind::Properties => tr("Properties", "속성 변경"),
            Kind::Review => tr("Review", "검토 대상"),
        }
    }
    pub fn color(self) -> [f32; 3] {
        match self {
            Kind::Added => [0.19, 0.82, 0.35],
            Kind::Deleted => [1.0, 0.27, 0.23],
            Kind::Moved => [0.04, 0.52, 1.0],
            Kind::Geometry => [1.0, 0.62, 0.04],
            Kind::Type => [0.75, 0.35, 0.95],
            Kind::Properties => [1.0, 0.84, 0.04],
            Kind::Review => [1.0, 0.45, 0.65],
        }
    }
}

/// 같은 객체로 본 근거
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Match {
    Guid,
    Shape,
    Position,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    /// 비어 있지 않다. 첫 번째가 대표(색)
    pub kinds: Vec<Kind>,
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub details: Vec<String>,
    pub by: Match,
    /// 같은 객체로 본 확신 (0~100). 추가·삭제는 100
    pub confidence: u8,
}

/// 이보다 낮으면 자동으로 확정하지 않는다.
pub const REVIEW_BELOW: u8 = 50;

impl Change {
    /// 새 버전의 객체(없으면 이전 버전의 객체)
    pub fn object<'a>(&self, old: &'a [Object], new: &'a [Object]) -> &'a Object {
        match (self.new, self.old) {
            (Some(i), _) => &new[i],
            (None, i) => &old[i.unwrap_or(0)],
        }
    }
}

/// 비교할 모델 하나
pub enum Source {
    Gtl(Box<Project>),
    Ifc(String),
    /// 링크 모델의 객체. ifc면 IFC와, 아니면 GTL과 같은 분류·속성 이름을 쓴다.
    Linked {
        ifc: bool,
        objects: Vec<Object>,
    },
}

/// 두 모델을 같은 형식의 객체 목록으로. 한쪽이 IFC면 다른 쪽도 IFC로 바꿔 속성 이름을 맞춘다.
pub fn objects(old: &Source, new: &Source) -> Result<(Vec<Object>, Vec<Object>), String> {
    let ifc = |s: &Source| matches!(s, Source::Ifc(_) | Source::Linked { ifc: true, .. });
    let gtl_link = |s: &Source| matches!(s, Source::Linked { ifc: false, .. });
    let any_ifc = ifc(old) || ifc(new);
    if any_ifc && (gtl_link(old) || gtl_link(new)) {
        return Err(
            tr("A linked GTL model can only be compared with GTL models.", "GTL 링크 모델은 GTL 모델과만 비교할 수 있습니다.").into()
        );
    }
    let read = |s: &Source| match s {
        Source::Gtl(p) if !any_ifc => Ok(from_project(p)),
        Source::Gtl(p) => parse_objects(&crate::ifc::export(p)),
        Source::Ifc(text) => parse_objects(text),
        Source::Linked { objects, .. } => Ok(objects.clone()),
    };
    Ok((read(old)?, read(new)?))
}

/// 위치를 뺀 값들 (위치는 형상으로 비교한다)
const PLACEMENT: [&str; 8] = ["a", "b", "along", "points", "position", "start", "end", "turns"];

fn value_text(project: &Project, key: &str, v: &serde_json::Value) -> String {
    use serde_json::Value as V;
    match v {
        V::Number(n) if matches!(key, "base" | "level") => {
            project.levels.iter().find(|l| Some(l.id) == n.as_u64()).map_or_else(|| n.to_string(), |l| l.name.clone())
        }
        V::Number(n) => n.as_f64().map_or_else(|| n.to_string(), |f| format!("{}", (f * 1000.0).round() / 1000.0)),
        V::String(s) => s.clone(),
        V::Object(map) => map.iter().map(|(k, v)| format!("{k} {}", value_text(project, k, v))).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

/// GTL 프로젝트의 객체. 형상은 측량 좌표(mm)
pub fn from_project(project: &Project) -> Vec<Object> {
    let at = project.location;
    let turn = DMat2::from_angle(at.angle.to_radians());
    let world = |p: DVec2, z: f64| (turn * p + DVec2::new(at.east, at.north)).extend(z + at.elevation);
    // IFC 내보내기처럼 공유 구성요소의 형상은 따로 모은다.
    let mut meshes: HashMap<(u64, Option<String>), Vec<[DVec3; 3]>> = HashMap::new();
    for prism in project.prisms() {
        let n = prism.poly.len();
        if n < 3 || prism.z1 - prism.z0 < 1e-6 {
            continue;
        }
        let top = prism.top_poly();
        let low: Vec<DVec3> = prism.poly.iter().map(|&p| world(p, prism.z0 + prism.lift(p))).collect();
        let high: Vec<DVec3> = top.iter().map(|&p| world(p, prism.z1 + prism.lift(p))).collect();
        let mesh = meshes.entry((prism.owner, prism.part.clone())).or_default();
        for (cap, ring) in [(&prism.poly[..], &low), (&top[..], &high)] {
            for t in triangulate(cap) {
                // 삼각형의 꼭짓점을 원래 윤곽에서 다시 찾는다.
                let at = |q: DVec2| cap.iter().position(|c| c.distance_squared(q) < 1e-9).map(|i| ring[i]);
                if let (Some(a), Some(b), Some(c)) = (at(t[0]), at(t[1]), at(t[2])) {
                    mesh.push([a, b, c]);
                }
            }
        }
        for i in 0..n {
            let j = (i + 1) % n;
            mesh.push([low[i], low[j], high[j]]);
            mesh.push([low[i], high[j], high[i]]);
        }
    }
    let mut out: Vec<Object> = project
        .elements
        .iter()
        .map(|e| {
            let ty = project.ty(e.type_id);
            let mut properties = BTreeMap::new();
            if let Ok(serde_json::Value::Object(kind)) = serde_json::to_value(&e.kind) {
                if let Some(serde_json::Value::Object(fields)) = kind.values().next() {
                    for (k, v) in fields.iter().filter(|(k, _)| !PLACEMENT.contains(&k.as_str()) && *k != "host") {
                        properties.insert(k.clone(), value_text(project, k, v));
                    }
                }
            }
            if let Some(Ok(serde_json::Value::Object(fields))) = ty.map(serde_json::to_value) {
                for (k, v) in fields.iter().filter(|(k, _)| matches!(k.as_str(), "thickness" | "width" | "height" | "material")) {
                    properties.insert(format!("Type.{k}"), value_text(project, k, v));
                }
            }
            if let Some(remark) = project.remarks.get(&e.id) {
                for (key, value) in [("Mark", &remark.mark), ("Comments", &remark.comments)] {
                    if !value.is_empty() {
                        properties.insert(key.to_string(), value.clone());
                    }
                }
            }
            for (k, v) in project.instance_values.get(&e.id).into_iter().flatten() {
                properties.insert(k.clone(), v.to_string());
            }
            for (k, v) in project.instance_texts.get(&e.id).into_iter().flatten() {
                properties.insert(k.clone(), v.clone());
            }
            // 공유 구성요소의 변경은 그 구성요소 항목에서 보고한다.
            let separate: Vec<String> = project.parts(e.id).iter().filter(|p| p.nested.shared).map(|p| p.path.clone()).collect();
            for (path, v) in project.nested_values.get(&e.id).into_iter().flatten().filter(|(k, _)| !separate.contains(k)) {
                let state = if v.removed {
                    " removed"
                } else if v.mirrored {
                    " mirrored"
                } else {
                    ""
                };
                properties.insert(format!("Part.{path}"), format!("{} {:?} {:?} {}{state}", v.type_name, v.values, v.offset, v.turn));
            }
            if let Some(h) = project.hosting.get(&e.id) {
                properties.insert("Host".into(), h.host.to_string());
            }
            if let Some(f) = ty.and_then(|t| project.families.iter().find(|f| f.id == t.source)) {
                if f.family.revision > 0 {
                    properties.insert("Family.Revision".into(), f.family.revision.to_string());
                }
            }
            let type_name = ty.map_or_else(String::new, |t| format!("{} : {}", t.family, t.name));
            Object {
                id: e.id,
                guid: crate::ifc::element_guid(e.id),
                class: project.category_of(e).label().to_string(),
                name: type_name.clone(),
                type_name,
                properties,
                mesh: meshes.remove(&(e.id, None)).unwrap_or_default(),
            }
        })
        .collect();
    for e in &project.elements {
        for part in project.parts(e.id).iter().filter(|p| p.nested.shared) {
            let type_name = format!("{} : {}", part.family.name, part.type_name);
            let mut properties = BTreeMap::from([("Component".to_string(), part.nested.name.clone())]);
            if let Some(v) = project.nested_values.get(&e.id).and_then(|m| m.get(&part.path)) {
                for (k, value) in &v.values {
                    properties.insert(k.clone(), value.to_string());
                }
                if v.offset != [0.0; 3] || v.turn != 0.0 {
                    properties.insert("Offset".into(), format!("{:?} {}", v.offset, v.turn));
                }
                if v.mirrored {
                    properties.insert("Mirrored".into(), "true".into());
                }
            }
            out.push(Object {
                id: e.id,
                guid: crate::ifc::part_element_guid(e.id, &part.path),
                class: part.family.category.label().to_string(),
                name: type_name.clone(),
                type_name,
                properties,
                mesh: meshes.remove(&(e.id, Some(part.path.clone()))).unwrap_or_default(),
            });
        }
    }
    out
}

/// 객체의 형상 요약
struct Shape {
    lo: DVec3,
    hi: DVec3,
    /// lo를 원점으로 한 서로 다른 꼭짓점 (정렬됨)
    points: Vec<DVec3>,
    /// lo를 원점으로 한 삼각형
    triangles: Vec<[DVec3; 3]>,
    area: f64,
}

impl Shape {
    fn of(o: &Object) -> Option<Shape> {
        let all = o.mesh.iter().flatten().copied();
        let lo = all.clone().reduce(|a, b| a.min(b))?;
        let hi = all.clone().reduce(|a, b| a.max(b))?;
        let key = |p: &DVec3| [p.x.round() as i64, p.y.round() as i64, p.z.round() as i64];
        let triangles: Vec<[DVec3; 3]> = o.mesh.iter().map(|t| t.map(|p| p - lo)).collect();
        let area = triangles.iter().map(|[a, b, c]| (*b - *a).cross(*c - *a).length() / 2.0).sum();
        let mut points: Vec<DVec3> = all.map(|p| p - lo).collect();
        points.sort_by_key(key);
        points.dedup_by_key(|p| key(p));
        Some(Shape { lo, hi, points, triangles, area })
    }

    fn center(&self) -> DVec3 {
        (self.lo + self.hi) / 2.0
    }

    /// 위치와 상관없이 같은 모양인가 (1.5mm 허용)
    fn same(&self, other: &Shape) -> bool {
        const TOL: f64 = 1.5;
        if (self.hi - self.lo - (other.hi - other.lo)).abs().max_element() > TOL {
            return false;
        }
        // 반올림 경계에서 개수가 달라질 수 있어 서로 가까운 꼭짓점이 있는지 본다.
        let covered = |a: &[DVec3], b: &[DVec3]| {
            a.iter().all(|p| {
                let start = b.partition_point(|q| q.x < p.x - TOL);
                b[start..].iter().take_while(|q| q.x <= p.x + TOL).any(|q| q.distance(*p) <= TOL * 2.0)
            })
        };
        if covered(&self.points, &other.points) && covered(&other.points, &self.points) {
            return true;
        }
        // 삼각분할만 다른 경우: 겉넓이가 같고 서로의 꼭짓점이 상대 면 위에 있다.
        let work = self.points.len() * other.triangles.len() + other.points.len() * self.triangles.len();
        let on = |points: &[DVec3], mesh: &[[DVec3; 3]]| points.iter().all(|&p| mesh.iter().any(|t| distance_to(p, t) <= TOL));
        work <= 8_000_000
            && (self.area - other.area).abs() <= self.area.max(other.area) * 1e-3
            && on(&self.points, &other.triangles)
            && on(&other.points, &self.triangles)
    }

    /// 경계 상자가 겹치는 정도 (0~1). 얇은 축은 1mm로 본다.
    fn overlap(&self, other: &Shape) -> f64 {
        let volume = |lo: DVec3, hi: DVec3| (hi - lo).max(DVec3::ONE).element_product();
        let (lo, hi) = (self.lo.max(other.lo), self.hi.min(other.hi));
        if (hi - lo).min_element() < -1.0 {
            return 0.0;
        }
        let shared = volume(lo, hi);
        (shared / (volume(self.lo, self.hi) + volume(other.lo, other.hi) - shared)).clamp(0.0, 1.0)
    }
}

const MOVE_TOLERANCE: f64 = 1.5;

/// 점에서 삼각형까지의 거리
fn distance_to(p: DVec3, &[a, b, c]: &[DVec3; 3]) -> f64 {
    let segment = |x: DVec3, y: DVec3| {
        let d = y - x;
        let t = if d.length_squared() > 0.0 { ((p - x).dot(d) / d.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
        p.distance(x + d * t)
    };
    let n = (b - a).cross(c - a);
    if n.length_squared() > 1e-12 {
        let q = p - n * ((p - a).dot(n) / n.length_squared());
        if [(a, b), (b, c), (c, a)].iter().all(|&(x, y)| (y - x).cross(q - x).dot(n) >= 0.0) {
            return p.distance(q);
        }
    }
    segment(a, b).min(segment(b, c)).min(segment(c, a))
}

/// 짝이 된 두 객체의 차이
fn difference(a: &Object, b: &Object, sa: Option<&Shape>, sb: Option<&Shape>) -> (Vec<Kind>, Vec<String>) {
    let (mut kinds, mut details) = (vec![], vec![]);
    match (sa, sb) {
        (Some(x), Some(y)) => {
            let delta = y.center() - x.center();
            let moved = format!("{} {:.0}, {:.0}, {:.0} mm", tr("Moved by", "이동"), delta.x + 0.0, delta.y + 0.0, delta.z + 0.0);
            if !x.same(y) {
                kinds.push(Kind::Geometry);
                let (old, new) = (x.hi - x.lo, y.hi - y.lo);
                details.push(format!(
                    "{} {:.0}×{:.0}×{:.0} → {:.0}×{:.0}×{:.0} mm",
                    tr("Size", "크기"),
                    old.x,
                    old.y,
                    old.z,
                    new.x,
                    new.y,
                    new.z
                ));
                // 모양이 바뀌었어도 양 끝이 모두 옮겨졌으면 위치도 바뀐 것
                let held = (0..3).all(|i| (x.lo[i] - y.lo[i]).abs() <= MOVE_TOLERANCE || (x.hi[i] - y.hi[i]).abs() <= MOVE_TOLERANCE);
                if !held {
                    kinds.push(Kind::Moved);
                    details.push(moved);
                }
            } else if delta.length() > MOVE_TOLERANCE {
                kinds.push(Kind::Moved);
                details.push(moved);
            }
        }
        (None, None) => {}
        _ => kinds.push(Kind::Geometry),
    }
    if a.type_name != b.type_name {
        kinds.push(Kind::Type);
        details.push(format!("{} {} → {}", tr("Type", "유형"), a.type_name, b.type_name));
    }
    let keys: std::collections::BTreeSet<&String> = a.properties.keys().chain(b.properties.keys()).collect();
    let before = details.len();
    for key in keys {
        let (x, y) = (a.properties.get(key), b.properties.get(key));
        if x != y {
            let text = |v: Option<&String>| v.cloned().unwrap_or_else(|| "-".into());
            details.push(format!("{key}: {} → {}", text(x), text(y)));
        }
    }
    if a.name != b.name && a.name != a.type_name {
        details.push(format!("{}: {} → {}", tr("Name", "이름"), a.name, b.name));
    }
    if details.len() > before {
        kinds.push(Kind::Properties);
    }
    (kinds, details)
}

struct Candidate {
    tier: u8,
    distance: f64,
    old: usize,
    new: usize,
    by: Match,
    overlap: f64,
}

/// 어느 쪽을 골라도 결과가 같은 객체인가
fn interchangeable(a: &Object, b: &Object, sa: Option<&Shape>, sb: Option<&Shape>) -> bool {
    let (Some(x), Some(y)) = (sa, sb) else { return false };
    a.type_name == b.type_name && a.properties == b.properties && x.center().distance(y.center()) <= MOVE_TOLERANCE && x.same(y)
}

/// 같은 객체를 찾아 짝짓고 바뀐 것을 돌려준다.
pub fn compare(old: &[Object], new: &[Object]) -> Vec<Change> {
    let shapes_old: Vec<Option<Shape>> = old.iter().map(Shape::of).collect();
    let shapes_new: Vec<Option<Shape>> = new.iter().map(Shape::of).collect();
    let mut pair: Vec<Option<(usize, Match, u8)>> = vec![None; old.len()];
    let mut taken: HashSet<usize> = HashSet::new();

    // 1. GUID와 분류가 같은 것. 한쪽에 같은 GUID가 여럿이면 GUID로는 정하지 않는다.
    fn unique(list: &[Object]) -> HashMap<(&str, &str), Option<usize>> {
        let mut map = HashMap::new();
        for (i, o) in list.iter().enumerate().filter(|(_, o)| !o.guid.is_empty()) {
            map.entry((o.guid.as_str(), o.class.as_str())).and_modify(|v| *v = None).or_insert(Some(i));
        }
        map
    }
    let (guids_old, guids_new) = (unique(old), unique(new));
    for (key, i) in &guids_old {
        if let (Some(i), Some(&Some(j))) = (i, guids_new.get(key)) {
            taken.insert(j);
            pair[*i] = Some((j, Match::Guid, 100));
        }
    }

    // 2~5. GUID가 달라진 객체: 유형·모양·위치, 모양·위치, 유형·모양, 유형과 겹치는 위치 순
    let mut by_class: HashMap<&str, Vec<usize>> = HashMap::new();
    for (j, o) in new.iter().enumerate().filter(|(j, _)| !taken.contains(j)) {
        by_class.entry(o.class.as_str()).or_default().push(j);
    }
    let mut candidates: Vec<Candidate> = vec![];
    for (i, o) in old.iter().enumerate().filter(|(i, _)| pair[*i].is_none()) {
        let Some(x) = &shapes_old[i] else { continue };
        for &j in by_class.get(o.class.as_str()).into_iter().flatten() {
            let Some(y) = &shapes_new[j] else { continue };
            let distance = x.center().distance(y.center());
            let same_type = o.type_name == new[j].type_name;
            let overlap = x.overlap(y);
            let close = distance <= MOVE_TOLERANCE;
            let touching = x.lo.cmple(y.hi + 1.0).all() && y.lo.cmple(x.hi + 1.0).all();
            let (tier, by) = if close && x.same(y) {
                (u8::from(!same_type), Match::Shape)
            } else if same_type && x.same(y) {
                (2, Match::Shape)
            } else if same_type && touching {
                (3, Match::Position)
            } else {
                continue;
            };
            candidates.push(Candidate { tier, distance, old: i, new: j, by, overlap });
        }
    }
    candidates.sort_by(|a, b| a.tier.cmp(&b.tier).then(a.distance.total_cmp(&b.distance)).then(a.old.cmp(&b.old)).then(a.new.cmp(&b.new)));
    for tier in 0..4 {
        let open: Vec<&Candidate> =
            candidates.iter().filter(|c| c.tier == tier && pair[c.old].is_none() && !taken.contains(&c.new)).collect();
        let (mut of_old, mut of_new): (HashMap<usize, Vec<&Candidate>>, HashMap<usize, Vec<&Candidate>>) = Default::default();
        for &c in &open {
            of_old.entry(c.old).or_default().push(c);
            of_new.entry(c.new).or_default().push(c);
        }
        for &c in &open {
            if pair[c.old].is_some() || taken.contains(&c.new) {
                continue;
            }
            // 비슷한 거리에 구별되는 다른 후보가 있으면 어느 것인지 알 수 없다.
            let near = |d: f64| d <= c.distance * 2.0 + 100.0;
            let ambiguous = of_old[&c.old].iter().any(|r| {
                r.new != c.new
                    && near(r.distance)
                    && !interchangeable(&new[c.new], &new[r.new], shapes_new[c.new].as_ref(), shapes_new[r.new].as_ref())
            }) || of_new[&c.new].iter().any(|r| {
                r.old != c.old
                    && near(r.distance)
                    && !interchangeable(&old[c.old], &old[r.old], shapes_old[c.old].as_ref(), shapes_old[r.old].as_ref())
            });
            let confidence = match c.tier {
                0 if ambiguous => 45,
                1 if ambiguous => 40,
                _ if ambiguous => 30,
                0 => 95,
                1 => 85,
                // 아주 멀리 있는 같은 모양은 다른 객체일 수 있다.
                2 if c.distance > 10_000.0 => 45,
                2 => 75,
                _ => (40.0 + 45.0 * c.overlap.sqrt()) as u8,
            };
            taken.insert(c.new);
            pair[c.old] = Some((c.new, c.by, confidence));
        }
    }

    let mut out = vec![];
    for (i, p) in pair.iter().enumerate() {
        match *p {
            None => out.push(alone(Kind::Deleted, Some(i), None)),
            Some((j, by, confidence)) => {
                let (mut kinds, mut details) = difference(&old[i], &new[j], shapes_old[i].as_ref(), shapes_new[j].as_ref());
                if confidence < REVIEW_BELOW {
                    let found = kinds.iter().map(|k| k.label()).collect::<Vec<_>>().join(", ");
                    if !found.is_empty() {
                        details.insert(0, format!("{}: {found}", tr("If the same object", "같은 객체라면")));
                    }
                    kinds = vec![Kind::Review];
                }
                if !kinds.is_empty() {
                    out.push(Change { kinds, old: Some(i), new: Some(j), details, by, confidence });
                }
            }
        }
    }
    out.extend((0..new.len()).filter(|j| !taken.contains(j)).map(|j| alone(Kind::Added, None, Some(j))));
    out
}

fn alone(kind: Kind, old: Option<usize>, new: Option<usize>) -> Change {
    Change { kinds: vec![kind], old, new, details: vec![], by: Match::Guid, confidence: 100 }
}

/// 검토 대상을 사람이 정한다. 같은 객체면 차이를, 아니면 삭제와 추가로 바꾼다.
pub fn decide(changes: &mut Vec<Change>, i: usize, same: bool, old: &[Object], new: &[Object]) {
    let Some(c) = changes.get(i).filter(|c| c.kinds == [Kind::Review]) else { return };
    let (Some(a), Some(b), by) = (c.old, c.new, c.by) else { return };
    if same {
        let (kinds, details) = difference(&old[a], &new[b], Shape::of(&old[a]).as_ref(), Shape::of(&new[b]).as_ref());
        if kinds.is_empty() {
            changes.remove(i);
        } else {
            changes[i] = Change { kinds, old: Some(a), new: Some(b), details, by, confidence: 100 };
        }
    } else {
        changes[i] = alone(Kind::Deleted, Some(a), None);
        changes.insert(i + 1, alone(Kind::Added, None, Some(b)));
    }
}

/// 변경 목록 CSV (엑셀이 읽도록 BOM을 붙인다)
pub fn csv(changes: &[Change], old: &[Object], new: &[Object]) -> String {
    let field = |s: &str| {
        // 수식으로 해석되지 않게 앞에 따옴표를 붙인다.
        let guard = if s.starts_with(['=', '+', '@']) { "'" } else { "" };
        format!("\"{guard}{}\"", s.replace('"', "\"\""))
    };
    let mut out = String::from("\u{feff}Change,Class,Name,GUID,Matched by,Confidence,Details\r\n");
    for c in changes {
        let o = c.object(old, new);
        let kinds = c.kinds.iter().map(|k| k.label()).collect::<Vec<_>>().join(" + ");
        let row =
            [kinds, o.class.clone(), o.name.clone(), o.guid.clone(), format!("{:?}", c.by), c.confidence.to_string(), c.details.join("; ")];
        out.push_str(&row.iter().map(|s| field(s)).collect::<Vec<_>>().join(","));
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Kind as Element, LocationLine, WallTop};

    fn wall(p: &mut Project, a: (f64, f64), b: (f64, f64)) -> u64 {
        let (base, type_id) = (p.levels[0].id, p.types_of(crate::model::Category::Wall).next().unwrap().id);
        let (a, b, top) = (DVec2::new(a.0, a.1), DVec2::new(b.0, b.1), WallTop::Unconnected(3000.0));
        p.add(type_id, Element::Wall { a, b, location: LocationLine::Center, base, base_offset: 0.0, top, bulge: 0.0 })
    }

    fn base() -> Project {
        let mut p = Project::new();
        for i in 0..6 {
            let y = i as f64 * 3000.0;
            wall(&mut p, (0.0, y), (4000.0, y));
        }
        p
    }

    fn kinds_of(changes: &[Change], old: &[Object], new: &[Object], id: u64) -> Vec<Kind> {
        let guid = crate::ifc::element_guid(id);
        changes.iter().filter(|c| c.object(old, new).guid == guid).flat_map(|c| c.kinds.clone()).collect()
    }

    /// 벽 0 삭제, 1 이동, 2 길이, 3 유형, 4 속성, 5 그대로, 하나 추가
    fn edited(p: &Project) -> (Project, Vec<u64>) {
        let ids: Vec<u64> = p.elements.iter().map(|e| e.id).collect();
        let mut q = p.clone();
        q.elements.retain(|e| e.id != ids[0]);
        for e in &mut q.elements {
            if let Element::Wall { a, b, .. } = &mut e.kind {
                if e.id == ids[1] {
                    (a.x, b.x) = (a.x + 500.0, b.x + 500.0);
                }
                if e.id == ids[2] {
                    b.x += 1000.0;
                }
            }
        }
        let other = q.types_of(crate::model::Category::Wall).nth(1).unwrap().id;
        q.elements.iter_mut().find(|e| e.id == ids[3]).unwrap().type_id = other;
        q.remarks.entry(ids[4]).or_default().comments = "checked".into();
        let added = wall(&mut q, (0.0, 30_000.0), (2000.0, 30_000.0));
        (q, ids.into_iter().chain([added]).collect())
    }

    fn check(old: &Source, new: &Source, ids: &[u64]) {
        let (a, b) = objects(old, new).unwrap();
        let changes = compare(&a, &b);
        assert_eq!(kinds_of(&changes, &a, &b, ids[0]), [Kind::Deleted]);
        assert_eq!(kinds_of(&changes, &a, &b, ids[1]), [Kind::Moved]);
        assert_eq!(kinds_of(&changes, &a, &b, ids[2])[0], Kind::Geometry);
        assert!(kinds_of(&changes, &a, &b, ids[3]).contains(&Kind::Type));
        assert_eq!(kinds_of(&changes, &a, &b, ids[4]), [Kind::Properties]);
        assert!(kinds_of(&changes, &a, &b, ids[5]).is_empty());
        assert_eq!(kinds_of(&changes, &a, &b, ids[6]), [Kind::Added]);
        assert_eq!(changes.len(), 6, "{changes:#?}");
        assert!(csv(&changes, &a, &b).lines().count() == 7);
    }

    #[test]
    fn gtl_versions() {
        let p = base();
        let (q, ids) = edited(&p);
        check(&Source::Gtl(Box::new(p)), &Source::Gtl(Box::new(q)), &ids);
    }

    #[test]
    fn ifc_versions_and_mixed_formats() {
        let p = base();
        let (q, ids) = edited(&p);
        let (a, b) = (crate::ifc::export(&p), crate::ifc::export(&q));
        check(&Source::Ifc(a.clone()), &Source::Ifc(b.clone()), &ids);
        check(&Source::Ifc(a), &Source::Gtl(Box::new(q)), &ids);
        check(&Source::Gtl(Box::new(p)), &Source::Ifc(b), &ids);
    }

    fn renumbered(p: &Project) -> Project {
        let mut q = p.clone();
        for e in &mut q.elements {
            e.id += 1000;
        }
        q
    }

    #[test]
    fn ambiguous_pairs_wait_for_review() {
        // 같은 벽 두 개가 있던 자리 사이에 하나만 남으면 어느 것인지 알 수 없다.
        let mut p = Project::new();
        wall(&mut p, (0.0, 0.0), (4000.0, 0.0));
        wall(&mut p, (0.0, 1000.0), (4000.0, 1000.0));
        let mut q = Project::new();
        wall(&mut q, (0.0, 500.0), (4000.0, 500.0));
        let (a, b) = (from_project(&p), from_project(&renumbered(&q)));
        let mut changes = compare(&a, &b);
        let review: Vec<usize> = (0..changes.len()).filter(|&i| changes[i].kinds == [Kind::Review]).collect();
        assert_eq!((changes.len(), review.len()), (2, 1), "{changes:#?}");
        assert!(changes[review[0]].confidence < REVIEW_BELOW);
        let mut rejected = changes.clone();
        decide(&mut rejected, review[0], false, &a, &b);
        assert_eq!(rejected.len(), 3);
        decide(&mut changes, review[0], true, &a, &b);
        assert!(changes.iter().any(|c| c.kinds == [Kind::Moved] && c.confidence == 100));
    }

    #[test]
    fn retriangulated_faces_are_the_same_shape() {
        let p = base();
        let a = from_project(&p);
        let mut b = a.clone();
        // 모든 삼각형을 무게중심에서 셋으로 나눈다.
        for o in &mut b {
            o.mesh = o
                .mesh
                .iter()
                .flat_map(|&[x, y, z]| {
                    let m = (x + y + z) / 3.0;
                    [[x, y, m], [y, z, m], [z, x, m]]
                })
                .collect();
        }
        assert!(compare(&a, &b).is_empty());
    }

    #[test]
    fn duplicate_guids_fall_back_to_place() {
        let p = base();
        let mut a = from_project(&p);
        let shared = a[0].guid.clone();
        a[1].guid = shared;
        let mut b = a.clone();
        b.swap(0, 1);
        assert!(compare(&a, &b).is_empty());
    }

    #[test]
    fn linked_models_can_be_compared() {
        let source = base();
        let mut host = Project::new();
        let level = host.levels[0].id;
        let link = host.add_link(level, "a.gtl".into(), String::new(), crate::link::from_gtl(&source, host.location, "a").unwrap());
        let (edited, _) = edited(&source);
        let linked = Source::Linked { ifc: false, objects: crate::link::compare_objects(&host, link).unwrap().1 };
        let (a, b) = objects(&linked, &Source::Gtl(Box::new(edited.clone()))).unwrap();
        assert_eq!(compare(&a, &b).len(), 6);
        assert!(objects(&linked, &Source::Ifc(crate::ifc::export(&edited))).is_err());
    }

    #[test]
    fn unchanged_models_and_new_ids() {
        let mut p = base();
        p.location.angle = 30.0;
        p.location.east = 5000.0;
        let ifc = Source::Ifc(crate::ifc::export(&p));
        let (a, b) = objects(&ifc, &Source::Gtl(Box::new(p.clone()))).unwrap();
        assert!(compare(&a, &b).is_empty());
        // 모든 객체를 새 번호로 다시 만들어도 모양과 위치로 같은 객체를 찾는다.
        let mut q = p.clone();
        for e in &mut q.elements {
            e.id += 1000;
        }
        let (a, b) = (from_project(&p), from_project(&q));
        assert!(compare(&a, &b).is_empty());
        if let Element::Wall { a, b, .. } = &mut q.elements[2].kind {
            (a.x, b.x) = (a.x + 700.0, b.x + 700.0);
        }
        let changes = compare(&from_project(&p), &from_project(&q));
        assert_eq!(changes.len(), 1, "{changes:#?}");
        assert_eq!((changes[0].kinds.clone(), changes[0].by), (vec![Kind::Moved], Match::Shape));
    }
}
