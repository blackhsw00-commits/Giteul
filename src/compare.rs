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
}

impl Kind {
    pub const ALL: [Kind; 6] = [Kind::Added, Kind::Deleted, Kind::Moved, Kind::Geometry, Kind::Type, Kind::Properties];
    pub fn label(self) -> &'static str {
        match self {
            Kind::Added => tr("Added", "추가"),
            Kind::Deleted => tr("Deleted", "삭제"),
            Kind::Moved => tr("Moved", "위치 변경"),
            Kind::Geometry => tr("Geometry", "형상 변경"),
            Kind::Type => tr("Type", "유형 변경"),
            Kind::Properties => tr("Properties", "속성 변경"),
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
}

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
}

/// 두 모델을 같은 형식의 객체 목록으로. 한쪽이 IFC면 다른 쪽도 IFC로 바꿔 속성 이름을 맞춘다.
pub fn objects(old: &Source, new: &Source) -> Result<(Vec<Object>, Vec<Object>), String> {
    let both_gtl = matches!((old, new), (Source::Gtl(_), Source::Gtl(_)));
    let read = |s: &Source| match s {
        Source::Gtl(p) if both_gtl => Ok(from_project(p)),
        Source::Gtl(p) => parse_objects(&crate::ifc::export(p)),
        Source::Ifc(text) => parse_objects(text),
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
    let mut meshes: HashMap<u64, Vec<[DVec3; 3]>> = HashMap::new();
    for prism in project.prisms() {
        let n = prism.poly.len();
        if n < 3 || prism.z1 - prism.z0 < 1e-6 {
            continue;
        }
        let top = prism.top_poly();
        let low: Vec<DVec3> = prism.poly.iter().map(|&p| world(p, prism.z0 + prism.lift(p))).collect();
        let high: Vec<DVec3> = top.iter().map(|&p| world(p, prism.z1 + prism.lift(p))).collect();
        let mesh = meshes.entry(prism.owner).or_default();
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
    project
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
            let type_name = ty.map_or_else(String::new, |t| format!("{} : {}", t.family, t.name));
            Object {
                id: e.id,
                guid: crate::ifc::element_guid(e.id),
                class: project.category_of(e).label().to_string(),
                name: type_name.clone(),
                type_name,
                properties,
                mesh: meshes.remove(&e.id).unwrap_or_default(),
            }
        })
        .collect()
}

/// 객체의 형상 요약
struct Shape {
    lo: DVec3,
    hi: DVec3,
    /// lo를 원점으로 한 서로 다른 꼭짓점 (정렬됨)
    points: Vec<DVec3>,
}

impl Shape {
    fn of(o: &Object) -> Option<Shape> {
        let all = o.mesh.iter().flatten().copied();
        let lo = all.clone().reduce(|a, b| a.min(b))?;
        let hi = all.clone().reduce(|a, b| a.max(b))?;
        let key = |p: &DVec3| [p.x.round() as i64, p.y.round() as i64, p.z.round() as i64];
        let mut points: Vec<DVec3> = all.map(|p| p - lo).collect();
        points.sort_by_key(key);
        points.dedup_by_key(|p| key(p));
        Some(Shape { lo, hi, points })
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
        covered(&self.points, &other.points) && covered(&other.points, &self.points)
    }
}

const MOVE_TOLERANCE: f64 = 1.5;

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

/// 같은 객체를 찾아 짝짓고 바뀐 것을 돌려준다.
pub fn compare(old: &[Object], new: &[Object]) -> Vec<Change> {
    let shapes_old: Vec<Option<Shape>> = old.iter().map(Shape::of).collect();
    let shapes_new: Vec<Option<Shape>> = new.iter().map(Shape::of).collect();
    let mut pair: Vec<Option<(usize, Match)>> = vec![None; old.len()];
    let mut taken: HashSet<usize> = HashSet::new();

    // 1. GUID와 분류가 같은 것
    let mut by_guid: HashMap<(&str, &str), usize> = HashMap::new();
    for (j, o) in new.iter().enumerate().filter(|(_, o)| !o.guid.is_empty()) {
        by_guid.entry((o.guid.as_str(), o.class.as_str())).or_insert(j);
    }
    for (i, o) in old.iter().enumerate() {
        if let Some(&j) = by_guid.get(&(o.guid.as_str(), o.class.as_str())) {
            if taken.insert(j) {
                pair[i] = Some((j, Match::Guid));
            }
        }
    }

    // 2~4. GUID가 달라진 객체: 유형·모양·위치, 모양·위치, 유형과 겹치는 위치 순으로 가까운 것부터
    let rest: Vec<usize> = (0..new.len()).filter(|j| !taken.contains(j)).collect();
    let mut by_class: HashMap<&str, Vec<usize>> = HashMap::new();
    for &j in &rest {
        by_class.entry(new[j].class.as_str()).or_default().push(j);
    }
    let mut candidates: Vec<(u8, f64, usize, usize, Match)> = vec![];
    for (i, o) in old.iter().enumerate().filter(|(i, _)| pair[*i].is_none()) {
        let Some(x) = &shapes_old[i] else { continue };
        for &j in by_class.get(o.class.as_str()).into_iter().flatten() {
            let Some(y) = &shapes_new[j] else { continue };
            let distance = x.center().distance(y.center());
            let same_type = o.type_name == new[j].type_name;
            let overlaps = x.lo.cmple(y.hi + 1.0).all() && y.lo.cmple(x.hi + 1.0).all();
            if x.same(y) && distance <= MOVE_TOLERANCE {
                candidates.push((u8::from(!same_type), distance, i, j, Match::Shape));
            } else if same_type && x.same(y) {
                candidates.push((2, distance, i, j, Match::Shape));
            } else if same_type && overlaps {
                candidates.push((3, distance, i, j, Match::Position));
            }
        }
    }
    candidates.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)).then(a.3.cmp(&b.3)));
    for (_, _, i, j, by) in candidates {
        if pair[i].is_none() && taken.insert(j) {
            pair[i] = Some((j, by));
        }
    }

    let mut out = vec![];
    for (i, p) in pair.iter().enumerate() {
        match p {
            None => out.push(Change { kinds: vec![Kind::Deleted], old: Some(i), new: None, details: vec![], by: Match::Guid }),
            Some((j, by)) => {
                let (kinds, details) = difference(&old[i], &new[*j], shapes_old[i].as_ref(), shapes_new[*j].as_ref());
                if !kinds.is_empty() {
                    out.push(Change { kinds, old: Some(i), new: Some(*j), details, by: *by });
                }
            }
        }
    }
    out.extend((0..new.len()).filter(|j| !taken.contains(j)).map(|j| Change {
        kinds: vec![Kind::Added],
        old: None,
        new: Some(j),
        details: vec![],
        by: Match::Guid,
    }));
    out
}

/// 변경 목록 CSV (엑셀이 읽도록 BOM을 붙인다)
pub fn csv(changes: &[Change], old: &[Object], new: &[Object]) -> String {
    let field = |s: &str| {
        // 수식으로 해석되지 않게 앞에 따옴표를 붙인다.
        let guard = if s.starts_with(['=', '+', '@']) { "'" } else { "" };
        format!("\"{guard}{}\"", s.replace('"', "\"\""))
    };
    let mut out = String::from("\u{feff}Change,Class,Name,GUID,Matched by,Details\r\n");
    for c in changes {
        let o = c.object(old, new);
        let kinds = c.kinds.iter().map(|k| k.label()).collect::<Vec<_>>().join(" + ");
        let row = [kinds, o.class.clone(), o.name.clone(), o.guid.clone(), format!("{:?}", c.by), c.details.join("; ")];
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
