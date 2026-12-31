//! BIM 모델 품질 검사. 검사는 모델을 바꾸지 않고, 손상된 데이터에서도 끝까지 돈다.

use crate::Curve;
use crate::family::Family;
use crate::model::*;
use crate::{tr, trf};
use glam::{DVec2, DVec3};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// 모델 좌표의 한계 (mm)
const LIMIT: f64 = 1e9;
/// 벽 끝이 이보다 가깝지만 닿지 않으면 결합이 어긋난 것으로 본다.
const NEAR: f64 = 150.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Check {
    DuplicateId,
    Host,
    Level,
    Type,
    Coordinates,
    Size,
    WallJoin,
    Opening,
    FloorBoundary,
    RoofBoundary,
    Constraint,
    Material,
    Ifc,
    Mark,
    Guid,
    Mesh,
    Property,
    Duplicate,
    Solid,
}

impl Check {
    pub const ALL: [Check; 19] = [
        Check::DuplicateId,
        Check::Host,
        Check::Level,
        Check::Type,
        Check::Coordinates,
        Check::Size,
        Check::WallJoin,
        Check::Opening,
        Check::FloorBoundary,
        Check::RoofBoundary,
        Check::Constraint,
        Check::Material,
        Check::Ifc,
        Check::Mark,
        Check::Guid,
        Check::Mesh,
        Check::Property,
        Check::Duplicate,
        Check::Solid,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::DuplicateId => tr("Duplicate ID", "중복 ID"),
            Self::Host => tr("Missing host or reference", "없는 호스트·참조"),
            Self::Level => tr("Missing level", "없는 레벨"),
            Self::Type => tr("Missing family or type", "없는 패밀리·유형"),
            Self::Coordinates => tr("Invalid coordinates", "잘못된 좌표"),
            Self::Size => tr("Zero or negative size", "0·음수 치수"),
            Self::WallJoin => tr("Wall join", "벽 결합"),
            Self::Opening => tr("Door or window placement", "문·창 위치"),
            Self::FloorBoundary => tr("Floor boundary", "바닥 경계"),
            Self::RoofBoundary => tr("Roof boundary", "지붕 경계"),
            Self::Constraint => tr("Reference plane or constraint", "참조 평면·구속조건"),
            Self::Material => tr("Material or layers", "재료·층 구조"),
            Self::Ifc => tr("IFC properties", "IFC 속성"),
            Self::Mark => tr("Mark", "마크"),
            Self::Guid => tr("GUID", "GUID"),
            Self::Mesh => tr("Mesh", "메시·형상"),
            Self::Property => tr("Source properties", "원본 속성"),
            Self::Duplicate => tr("Duplicate object", "중복 객체"),
            Self::Solid => tr("Invalid solid", "잘못된 솔리드"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Self::Error => tr("Error", "오류"),
            Self::Warning => tr("Warning", "경고"),
            Self::Info => tr("Info", "정보"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Fix {
    NextId,
    Delete(u64),
    /// 없는 객체를 가리키는 부속 데이터를 지운다.
    DropReferences,
    FirstLevel(u64),
    FirstType(u64),
    MoveOpening(u64, f64),
    TypeThickness(u64),
    CleanBoundary(u64),
    WallHeight(u64),
    /// 벽 끝(0 시작, 1 끝)을 점으로 옮긴다.
    SnapWallEnd(u64, u8, DVec2),
    SetMark(u64, String),
    /// 대상이 없거나 값이 어긋난 잠금을 푼다.
    RemoveLock(usize),
    ClearAnchors(u64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Issue {
    pub check: Check,
    pub severity: Severity,
    /// 0이면 특정 객체가 아니다.
    pub id: u64,
    pub name: String,
    pub at: Option<DVec3>,
    pub level: Option<u64>,
    pub text: String,
    pub fix: Option<Fix>,
    /// 링크 모델의 문제면 그 이름. 프로젝트 객체면 비어 있다.
    pub model: String,
}

fn number(v: f64) -> bool {
    v.is_finite() && v.abs() <= LIMIT
}

fn points_of(kind: &Kind) -> Vec<DVec2> {
    match kind {
        Kind::Wall { a, b, .. } | Kind::Beam { a, b, .. } => vec![*a, *b],
        Kind::Floor { points, .. } | Kind::Roof { points, .. } | Kind::Pad { points, .. } | Kind::Railing { points, .. } => points.clone(),
        Kind::Component { position, .. } | Kind::Column { position, .. } => vec![*position],
        Kind::Stair { start, end, turns, .. } => [*start, *end].into_iter().chain(turns.iter().copied()).collect(),
        Kind::Opening { .. } => vec![],
    }
}

fn level_of(p: &Project, e: &Element) -> Option<u64> {
    match e.kind {
        Kind::Wall { base, .. } => Some(base),
        Kind::Opening { host, .. } => p.element(host).and_then(|h| match h.kind {
            Kind::Wall { base, .. } => Some(base),
            _ => None,
        }),
        Kind::Floor { level, .. }
        | Kind::Roof { level, .. }
        | Kind::Pad { level, .. }
        | Kind::Component { level, .. }
        | Kind::Column { level, .. }
        | Kind::Beam { level, .. }
        | Kind::Stair { level, .. }
        | Kind::Railing { level, .. } => Some(level),
    }
}

/// 객체의 대표 위치. 좌표를 알 수 없으면 None.
fn position(p: &Project, e: &Element) -> Option<DVec3> {
    let z = level_of(p, e).and_then(|l| p.level(l)).map_or(0.0, |l| l.elevation);
    let xy = match e.kind {
        Kind::Opening { host, along, .. } => {
            let Kind::Wall { a, b, bulge, .. } = p.element(host)?.kind else { return None };
            let curve = Curve { a, b, bulge };
            let t = (along / curve.length().max(1.0)).clamp(0.0, 1.0);
            a.lerp(b, t)
        }
        ref kind => {
            let points = points_of(kind);
            points.iter().copied().sum::<DVec2>() / points.len() as f64
        }
    };
    (xy.is_finite() && z.is_finite()).then(|| xy.extend(z))
}

pub fn element_name(p: &Project, e: &Element) -> String {
    p.ty(e.type_id).map_or_else(|| tr("<no type>", "<유형 없음>").to_string(), |t| format!("{} : {}", t.family, t.name))
}

struct Report<'a> {
    p: &'a Project,
    out: Vec<Issue>,
}

impl Report<'_> {
    fn element(&mut self, check: Check, severity: Severity, e: &Element, text: String, fix: Option<Fix>) {
        self.out.push(Issue {
            check,
            severity,
            id: e.id,
            name: element_name(self.p, e),
            at: position(self.p, e),
            level: level_of(self.p, e),
            text,
            fix,
            model: String::new(),
        });
    }

    fn other(&mut self, check: Check, severity: Severity, id: u64, name: impl Into<String>, text: String, fix: Option<Fix>) {
        self.out.push(Issue { check, severity, id, name: name.into(), at: None, level: None, text, fix, model: String::new() });
    }
}

fn all_ids(p: &Project) -> impl Iterator<Item = u64> + '_ {
    (p.levels.iter().map(|x| x.id))
        .chain(p.types.iter().map(|x| x.id))
        .chain(p.families.iter().map(|x| x.id))
        .chain(p.elements.iter().map(|x| x.id))
        .chain(p.grids.iter().map(|x| x.id))
        .chain(p.sections.iter().map(|x| x.id))
        .chain(p.dimensions.iter().map(|x| x.id))
        .chain(p.rooms.iter().map(|x| x.id))
        .chain(p.notes.iter().map(|x| x.id))
        .chain(p.sheets.iter().map(|x| x.id))
        .chain(p.underlays.iter().map(|x| x.id))
        .chain(p.underlays.iter().flat_map(|u| u.objects.iter().map(|o| o.id)))
        .chain(p.holes.iter().map(|x| x.id))
        .chain(p.lines.iter().map(|x| x.id))
        .chain(p.spots.iter().map(|x| x.id))
        .chain(p.regions.iter().map(|x| x.id))
        .chain(p.plan_views.iter().map(|x| x.id).filter(|id| *id != 0))
}

fn ids(r: &mut Report) {
    let mut seen = HashSet::new();
    let mut highest = 0;
    for id in all_ids(r.p) {
        highest = highest.max(id);
        if !seen.insert(id) {
            let text = trf!("ID {id} is used more than once", "ID {id}를 두 곳 이상에서 씁니다");
            match r.p.element(id) {
                Some(e) => r.element(Check::DuplicateId, Severity::Error, e, text, None),
                None => r.other(Check::DuplicateId, Severity::Error, id, "", text, None),
            }
        }
    }
    if r.p.next_id <= highest {
        let text = trf!("The next ID {} collides with ID {highest}", "다음 ID {}가 ID {highest}와 충돌합니다", r.p.next_id);
        r.other(Check::DuplicateId, Severity::Error, 0, "next_id", text, Some(Fix::NextId));
    }
}

/// 없는 객체를 가리키는 부속 데이터: (설명, 개수)
fn dangling(p: &Project) -> Vec<(&'static str, usize)> {
    let has: HashSet<u64> = p.elements.iter().map(|e| e.id).collect();
    let count = |ids: &mut dyn Iterator<Item = u64>| ids.filter(|id| !has.contains(id)).count();
    [
        (tr("floor openings", "바닥 개구부"), count(&mut p.holes.iter().map(|x| x.floor))),
        (tr("slopes", "경사"), count(&mut p.slopes.iter().map(|x| x.floor))),
        (tr("curtain panels", "커튼월 패널"), count(&mut p.panels.iter().map(|x| x.wall))),
        (tr("curtain grid lines", "커튼월 그리드"), count(&mut p.curtain_grids.iter().map(|x| x.wall))),
        (tr("wall attachments", "벽 부착"), count(&mut p.attached.iter().flat_map(|(a, b)| [*a, *b]))),
        (tr("join settings", "결합 설정"), count(&mut p.unjoined.iter().map(|x| x.0))),
        (tr("pins", "고정"), count(&mut p.pinned.iter().copied().filter(|id| !all_ids(p).any(|x| x == *id)))),
        (tr("group members", "그룹 구성원"), count(&mut p.groups.iter().flatten().copied())),
        (tr("marks and comments", "마크·주석"), count(&mut p.remarks.keys().copied())),
        (tr("instance parameters", "인스턴스 매개변수"), count(&mut p.instance_values.keys().copied())),
    ]
    .into_iter()
    .filter(|x| x.1 > 0)
    .collect()
}

fn drop_references(p: &mut Project) {
    let has: HashSet<u64> = p.elements.iter().map(|e| e.id).collect();
    let all: HashSet<u64> = all_ids(p).collect();
    p.holes.retain(|x| has.contains(&x.floor));
    p.slopes.retain(|x| has.contains(&x.floor));
    p.panels.retain(|x| has.contains(&x.wall));
    p.curtain_grids.retain(|x| has.contains(&x.wall));
    p.attached.retain(|a, b| has.contains(a) && has.contains(b));
    p.unjoined.retain(|x| has.contains(&x.0));
    p.pinned.retain(|id| all.contains(id));
    p.groups.iter_mut().for_each(|g| g.retain(|id| has.contains(id)));
    p.groups.retain(|g| !g.is_empty());
    p.remarks.retain(|id, _| has.contains(id));
    p.instance_values.retain(|id, _| has.contains(id));
    p.nested_values.retain(|id, _| has.contains(id));
    p.instance_texts.retain(|id, _| has.contains(id));
    p.hosting.retain(|id, _| has.contains(id));
}

/// 객체의 형상 조각이 닫혀 있고 면 방향이 바른지 검사한다.
fn solids(r: &mut Report) {
    let p = r.p;
    // 좌표가 잘못된 프로젝트는 형상을 만들 수 없다.
    if r.out.iter().any(|i| i.check == Check::Coordinates) {
        return;
    }
    let mut seen = HashSet::new();
    for prism in p.prisms() {
        // 잘못된 좌표와 치수는 앞의 검사에서 알린다.
        let finite = prism.poly.iter().chain(prism.top_poly()).all(|q| q.is_finite()) && prism.z0.is_finite() && prism.z1.is_finite();
        if !finite || prism.poly.len() < 3 || prism.z1 - prism.z0 < 1e-6 || seen.contains(&prism.owner) {
            continue;
        }
        if let (Err(text), Some(e)) = (crate::solid::check(&prism), p.element(prism.owner)) {
            seen.insert(prism.owner);
            r.element(Check::Solid, Severity::Error, e, text, None);
        }
    }
}

fn references(r: &mut Report) {
    let p = r.p;
    for e in &p.elements {
        if let Kind::Opening { host, .. } = e.kind
            && !matches!(p.element(host).map(|h| &h.kind), Some(Kind::Wall { .. }))
        {
            let text = trf!("Host wall {host} does not exist", "호스트 벽 {host}가 없습니다");
            r.element(Check::Host, Severity::Error, e, text, Some(Fix::Delete(e.id)));
        }
        let mut levels: Vec<u64> = level_of(p, e).into_iter().collect();
        if let Kind::Wall { top: WallTop::Level { level, .. }, .. } = e.kind {
            levels.push(level);
        }
        for l in levels.into_iter().filter(|l| p.level(*l).is_none()) {
            let fix = (!matches!(e.kind, Kind::Opening { .. }) && !p.levels.is_empty()).then_some(Fix::FirstLevel(e.id));
            r.element(Check::Level, Severity::Error, e, trf!("Level {l} does not exist", "레벨 {l}이 없습니다"), fix);
        }
        match p.ty(e.type_id) {
            None => {
                let text = trf!("Type {} does not exist", "유형 {}이 없습니다", e.type_id);
                let fix = p.types_of(category_for(&e.kind)).next().map(|_| Fix::FirstType(e.id));
                r.element(Check::Type, Severity::Error, e, text, fix);
            }
            Some(t) if !fits(&e.kind, t.category) => {
                let text = tr("The type belongs to another category", "유형의 분류가 객체와 다릅니다").to_string();
                let fix = p.types_of(category_for(&e.kind)).next().map(|_| Fix::FirstType(e.id));
                r.element(Check::Type, Severity::Error, e, text, fix);
            }
            Some(_) => {}
        }
    }
    for t in p.types.iter().filter(|t| t.source != 0 && !p.families.iter().any(|f| f.id == t.source)) {
        let text = trf!("Loaded family {} does not exist", "로드한 패밀리 {}가 없습니다", t.source);
        r.other(Check::Type, Severity::Error, t.id, format!("{} : {}", t.family, t.name), text, None);
    }
    let annotations = (p.dimensions.iter().map(|x| (x.id, x.level)))
        .chain(p.rooms.iter().map(|x| (x.id, x.level)))
        .chain(p.notes.iter().map(|x| (x.id, x.level)))
        .chain(p.underlays.iter().map(|x| (x.id, x.level)))
        .chain(p.lines.iter().map(|x| (x.id, x.level)))
        .chain(p.spots.iter().map(|x| (x.id, x.level)))
        .chain(p.regions.iter().map(|x| (x.id, x.level)))
        .chain(p.plan_views.iter().map(|x| (x.id, x.level)));
    for (id, l) in annotations.filter(|a| p.level(a.1).is_none()) {
        let text = trf!("Level {l} does not exist", "레벨 {l}이 없습니다");
        r.other(Check::Level, Severity::Error, id, tr("Annotation or view", "주석·뷰"), text, None);
    }
    if p.levels.is_empty() {
        r.other(Check::Level, Severity::Error, 0, "", tr("The project has no levels", "레벨이 없습니다").into(), None);
    }
    for (what, count) in dangling(p) {
        let text = trf!("{count} {what} point to missing objects", "{what} {count}개가 없는 객체를 가리킵니다");
        r.other(Check::Host, Severity::Warning, 0, what, text, Some(Fix::DropReferences));
    }
}

fn category_for(kind: &Kind) -> Category {
    match kind {
        Kind::Wall { .. } => Category::Wall,
        Kind::Opening { .. } => Category::Door,
        Kind::Floor { .. } => Category::Floor,
        Kind::Roof { .. } => Category::Roof,
        Kind::Pad { .. } => Category::Pad,
        Kind::Component { .. } => Category::Component,
        Kind::Column { .. } => Category::Column,
        Kind::Beam { .. } => Category::Beam,
        Kind::Stair { .. } => Category::Stair,
        Kind::Railing { .. } => Category::Railing,
    }
}

fn fits(kind: &Kind, category: Category) -> bool {
    match kind {
        Kind::Opening { .. } => matches!(category, Category::Door | Category::Window),
        Kind::Floor { .. } => matches!(category, Category::Floor | Category::Ceiling),
        _ => category == category_for(kind),
    }
}

/// 좌표와 값이 모두 유한해 형상 검사를 할 수 있는가
fn sound(p: &Project, e: &Element) -> bool {
    let values = match e.kind {
        Kind::Wall { base_offset, top, bulge, .. } => {
            let h = match top {
                WallTop::Unconnected(h) => h,
                WallTop::Level { offset, .. } => offset,
            };
            vec![base_offset, bulge, h]
        }
        Kind::Opening { along, sill, .. } => vec![along, sill],
        Kind::Floor { offset, .. } | Kind::Pad { offset, .. } | Kind::Railing { offset, .. } => vec![offset],
        Kind::Roof { offset, slope, .. } => vec![offset, slope],
        Kind::Component { offset, angle, .. } | Kind::Column { offset, angle, .. } => vec![offset, angle],
        Kind::Beam { offset, .. } | Kind::Stair { offset, .. } => vec![offset],
    };
    values.into_iter().all(number)
        && points_of(&e.kind).iter().all(|q| number(q.x) && number(q.y))
        && level_of(p, e).and_then(|l| p.level(l)).is_none_or(|l| number(l.elevation))
}

fn geometry(r: &mut Report) {
    let p = r.p;
    for l in p.levels.iter().filter(|l| !number(l.elevation)) {
        let text = tr("Invalid elevation", "높이 값이 잘못되었습니다").to_string();
        r.other(Check::Coordinates, Severity::Error, l.id, l.name.clone(), text, None);
    }
    for t in &p.types {
        let name = format!("{} : {}", t.family, t.name);
        let solid = matches!(t.category, Category::Wall | Category::Floor | Category::Roof | Category::Pad | Category::Ceiling);
        let opening = matches!(t.category, Category::Door | Category::Window);
        let bad = [t.thickness, t.width, t.height].into_iter().any(|v| !number(v) || v < 0.0)
            || !number(t.sill)
            || (solid && t.family != CURTAIN && t.thickness <= 0.0)
            || (opening && (t.width <= 0.0 || t.height <= 0.0));
        if bad {
            let text = tr("The type has a zero, negative or invalid size", "유형의 치수가 0·음수이거나 잘못되었습니다").to_string();
            r.other(Check::Size, Severity::Error, t.id, name, text, None);
        }
    }
    for e in &p.elements {
        if !sound(p, e) {
            let text = tr("A coordinate or value is not a usable number", "좌표나 값이 사용할 수 없는 수입니다").to_string();
            r.element(Check::Coordinates, Severity::Error, e, text, None);
            continue;
        }
        let zero = tr("The object has no length or area", "객체의 길이 또는 면적이 없습니다");
        match &e.kind {
            Kind::Wall { a, b, top, .. } => {
                if a.distance(*b) < 1.0 {
                    r.element(Check::Size, Severity::Error, e, zero.into(), Some(Fix::Delete(e.id)));
                }
                let height = match top {
                    WallTop::Unconnected(h) => *h,
                    WallTop::Level { level, offset } => p.level(*level).map_or(1.0, |l| l.elevation + offset) - base_z(p, e),
                };
                if height <= 1.0 {
                    let text = tr("The wall has no height", "벽의 높이가 없습니다").to_string();
                    r.element(Check::Size, Severity::Error, e, text, Some(Fix::WallHeight(e.id)));
                }
            }
            Kind::Beam { a, b, .. } if a.distance(*b) < 1.0 => {
                r.element(Check::Size, Severity::Error, e, zero.into(), Some(Fix::Delete(e.id)))
            }
            Kind::Stair { start, end, .. } if start.distance(*end) < 1.0 => {
                r.element(Check::Size, Severity::Error, e, zero.into(), Some(Fix::Delete(e.id)));
            }
            Kind::Railing { points, .. } if points.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>() < 1.0 => {
                r.element(Check::Size, Severity::Error, e, zero.into(), Some(Fix::Delete(e.id)));
            }
            _ => {}
        }
    }
    for h in p.holes.iter().filter(|h| (h.max - h.min).min_element() <= 0.0 || !(h.max - h.min).is_finite()) {
        let text = tr("The floor opening has no area", "바닥 개구부의 면적이 없습니다").to_string();
        r.other(Check::Size, Severity::Warning, h.id, tr("Floor opening", "바닥 개구부"), text, None);
    }
}

fn base_z(p: &Project, e: &Element) -> f64 {
    let Kind::Wall { base, base_offset, .. } = e.kind else { return 0.0 };
    p.level(base).map_or(0.0, |l| l.elevation) + base_offset
}

/// 형상 검사를 할 수 있는 직선 벽: (객체, 시작, 끝)
fn straight_walls(p: &Project) -> Vec<(&Element, DVec2, DVec2)> {
    p.elements
        .iter()
        .filter(|e| sound(p, e))
        .filter_map(|e| match e.kind {
            Kind::Wall { a, b, bulge, .. } if bulge == 0.0 && a.distance(b) >= 1.0 => Some((e, a, b)),
            _ => None,
        })
        .collect()
}

fn wall_joins(r: &mut Report) {
    let p = r.p;
    let walls = straight_walls(p);
    let z = |e: &Element| p.wall_z(e.id).unwrap_or((0.0, 0.0));
    let base = |e: &Element| level_of(p, e);
    for (i, &(e, a, b)) in walls.iter().enumerate() {
        let dir = (b - a).normalize();
        // 같은 선 위에 겹친 벽
        for &(o, c, d) in &walls[i + 1..] {
            let on_line = |q: DVec2| (q - a).perp_dot(dir).abs() < 1.0;
            if !on_line(c) || !on_line(d) || z(e).1.min(z(o).1) - z(e).0.max(z(o).0) <= 1.0 {
                continue;
            }
            let (s, t) = ((c - a).dot(dir), (d - a).dot(dir));
            let overlap = s.max(t).min(a.distance(b)) - s.min(t).max(0.0);
            if overlap > 10.0 {
                let same = (a.distance(c) < 1.0 && b.distance(d) < 1.0) || (a.distance(d) < 1.0 && b.distance(c) < 1.0);
                let text = trf!("Overlaps wall {} by {overlap:.0} mm", "벽 {}와 {overlap:.0} mm 겹칩니다", e.id);
                r.element(Check::WallJoin, Severity::Warning, o, text, same.then_some(Fix::Delete(o.id)));
            }
        }
        // 끝점끼리 거의 닿았지만 떨어진 곳
        for (end, q) in [(0u8, a), (1, b)] {
            if p.unjoined.contains(&(e.id, end)) {
                continue;
            }
            let others = walls.iter().filter(|w| w.0.id != e.id && base(w.0) == base(e));
            let touches = others.clone().any(|w| Curve { a: w.1, b: w.2, bulge: 0.0 }.project(q).1 < 1.0);
            if touches {
                continue;
            }
            let near = others.flat_map(|w| [w.1, w.2]).map(|x| (x.distance(q), x)).min_by(|x, y| x.0.total_cmp(&y.0));
            if let Some((gap, to)) = near.filter(|n| n.0 < NEAR) {
                // 같은 틈을 두 번 알리지 않는다.
                if r.out.iter().any(|i| matches!(i.fix, Some(Fix::SnapWallEnd(_, _, x)) if x.distance(q) < 0.5)) {
                    continue;
                }
                let text = trf!("The wall end misses another wall end by {gap:.0} mm", "벽 끝이 다른 벽 끝과 {gap:.0} mm 떨어져 있습니다");
                r.element(Check::WallJoin, Severity::Warning, e, text, Some(Fix::SnapWallEnd(e.id, end, to)));
            }
        }
    }
}

fn openings(r: &mut Report) {
    let p = r.p;
    for wall in &p.elements {
        let Kind::Wall { a, b, .. } = wall.kind else { continue };
        if !sound(p, wall) || p.ty(wall.type_id).is_none() || a.distance(b) < 1.0 {
            continue;
        }
        let (Some(shape), Some((z0, z1))) = (p.wall_shape(wall.id), p.wall_z(wall.id)) else { continue };
        let list: Vec<_> = p
            .elements
            .iter()
            .filter(|e| sound(p, e))
            .filter_map(|e| {
                let Kind::Opening { host, along, sill, .. } = e.kind else { return None };
                let t = p.ty(e.type_id)?;
                (host == wall.id && t.width > 0.0 && t.height > 0.0).then_some((e, along, t.width, sill, t.height))
            })
            .collect();
        for (i, &(e, along, width, sill, height)) in list.iter().enumerate() {
            let length = shape.length;
            if along - width / 2.0 < -1.0 || along + width / 2.0 > length + 1.0 {
                let fix = (width <= length).then(|| Fix::MoveOpening(e.id, along.clamp(width / 2.0, length - width / 2.0)));
                let text = tr("Extends past the end of its wall", "벽의 끝을 벗어납니다").to_string();
                r.element(Check::Opening, Severity::Error, e, text, fix);
            }
            if sill < -1.0 || z0 + sill + height > z1 + 1.0 {
                let text = tr("Extends above or below its wall", "벽의 위나 아래를 벗어납니다").to_string();
                r.element(Check::Opening, Severity::Warning, e, text, None);
            }
            for &(o, other, w, s, h) in &list[i + 1..] {
                let across = (along + width / 2.0).min(other + w / 2.0) - (along - width / 2.0).max(other - w / 2.0);
                let up = (sill + height).min(s + h) - sill.max(s);
                if across > 0.5 && up > 0.5 {
                    let text = trf!("Overlaps door or window {}", "문·창 {}와 겹칩니다", e.id);
                    r.element(Check::Opening, Severity::Error, o, text, None);
                }
            }
        }
    }
}

/// 연달아 같은 점과 닫는 점을 지운 경계
fn cleaned(points: &[DVec2]) -> Vec<DVec2> {
    let mut out: Vec<DVec2> = Vec::new();
    for &q in points {
        if out.last().is_none_or(|l| l.distance(q) >= 1.0) {
            out.push(q);
        }
    }
    while out.len() > 1 && out[0].distance(out[out.len() - 1]) < 1.0 {
        out.pop();
    }
    out
}

/// 경계선 위의 점은 밖으로 본다.
fn strictly_inside(q: DVec2, poly: &[DVec2]) -> bool {
    let on_edge = (0..poly.len()).any(|i| Curve { a: poly[i], b: poly[(i + 1) % poly.len()], bulge: 0.0 }.project(q).1 < 1.0);
    !on_edge && point_in_polygon(q, poly)
}

fn overlap(a: &[DVec2], b: &[DVec2]) -> bool {
    let side = |p: DVec2, q: DVec2, x: DVec2| (q - p).normalize_or_zero().perp_dot(x - p);
    let crossing = (0..a.len()).any(|i| {
        (0..b.len()).any(|j| {
            let (p, q, s, t) = (a[i], a[(i + 1) % a.len()], b[j], b[(j + 1) % b.len()]);
            let (d1, d2, d3, d4) = (side(p, q, s), side(p, q, t), side(s, t, p), side(s, t, q));
            d1 * d2 < -1.0 && d3 * d4 < -1.0
        })
    });
    // 꼭짓점·변의 중점·무게중심 중 하나라도 상대 안에 있으면 겹친다.
    let samples = |poly: &[DVec2]| {
        let mid = (0..poly.len()).map(|i| (poly[i] + poly[(i + 1) % poly.len()]) / 2.0);
        let center = poly.iter().copied().sum::<DVec2>() / poly.len() as f64;
        poly.iter().copied().chain(mid).chain([center]).collect::<Vec<_>>()
    };
    crossing || samples(a).iter().any(|q| strictly_inside(*q, b)) || samples(b).iter().any(|q| strictly_inside(*q, a))
}

fn boundaries(r: &mut Report) {
    let p = r.p;
    let mut floors: Vec<(&Element, u64, f64, Category, &[DVec2])> = Vec::new();
    for e in p.elements.iter().filter(|e| sound(p, e)) {
        let (check, points) = match &e.kind {
            Kind::Floor { points, .. } | Kind::Pad { points, .. } => (Check::FloorBoundary, points),
            Kind::Roof { points, .. } => (Check::RoofBoundary, points),
            _ => continue,
        };
        let tidy = cleaned(points);
        let valid = validate_boundary(&tidy);
        if let Err(text) = &valid {
            let fix = None;
            r.element(check, Severity::Error, e, text.clone(), fix);
            continue;
        }
        if tidy.len() != points.len() {
            let text = tr("The boundary has repeated points", "경계에 겹친 점이 있습니다").to_string();
            r.element(check, Severity::Warning, e, text, Some(Fix::CleanBoundary(e.id)));
        }
        match &e.kind {
            Kind::Floor { level, offset, .. } => {
                floors.push((e, *level, *offset, p.category_of(e), points));
            }
            Kind::Roof { slope, gables, .. } => {
                if !(0.0..90.0).contains(slope) || gables.iter().any(|g| *g >= points.len()) {
                    let text = tr("Invalid roof slope or gable edge", "지붕 경사나 박공 변이 잘못되었습니다").to_string();
                    r.element(check, Severity::Error, e, text, None);
                } else if *slope > 0.0 && crate::roof::build(points, *slope, gables).is_none() {
                    let text = tr("The slope cannot be built on this boundary", "이 경계에는 경사를 만들 수 없습니다").to_string();
                    r.element(check, Severity::Warning, e, text, None);
                }
            }
            _ => {}
        }
    }
    for (i, a) in floors.iter().enumerate() {
        for b in &floors[i + 1..] {
            if a.1 == b.1 && (a.2 - b.2).abs() < 1.0 && a.3 == b.3 && overlap(a.4, b.4) {
                let text = trf!("Overlaps floor or ceiling {} at the same height", "같은 높이의 바닥·천장 {}와 겹칩니다", a.0.id);
                r.element(Check::FloorBoundary, Severity::Warning, b.0, text, None);
            }
        }
    }
}

fn family_problems(family: &Family) -> Vec<(Severity, String)> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for plane in &family.planes {
        if plane.axis > 2 || !seen.insert(plane.id) {
            out.push((Severity::Error, trf!("Invalid reference plane '{}'", "참조 평면 '{}'이 잘못되었습니다", plane.name)));
        }
    }
    if !out.is_empty() {
        return out;
    }
    if let Err(e) = family.validate_nested() {
        out.push((Severity::Error, e));
    }
    out.extend(family.nested.iter().flat_map(|n| family.link_problems(n)).map(|e| (Severity::Warning, e)));
    let types = std::iter::once(None).chain(family.types.iter().map(Some));
    let mut messages = BTreeSet::new();
    for ty in types {
        match family.blocks(ty) {
            Err(e) => {
                messages.insert((Severity::Error, e));
            }
            Ok(_) => messages.extend(family.warnings(ty).into_iter().map(|w| (Severity::Warning, w))),
        }
    }
    messages.into_iter().collect()
}

fn constraints(r: &mut Report) {
    let p = r.p;
    for f in &p.families {
        for (severity, text) in family_problems(&f.family) {
            r.other(Check::Constraint, severity, f.id, f.family.name.clone(), text, None);
        }
    }
    for (&id, h) in &p.hosting {
        if p.element(h.host).is_none() {
            let text = tr("The host of this element is missing", "객체의 호스트가 없습니다").to_string();
            r.other(Check::Constraint, Severity::Error, id, String::new(), text, None);
        }
    }
    for id in p.off_host() {
        let text = tr("The hosted element is outside its host", "객체가 호스트 범위를 벗어났습니다").to_string();
        r.other(Check::Constraint, Severity::Warning, id, String::new(), text, None);
    }
    for (index, lock) in p.locks.iter().enumerate() {
        let targets: Vec<u64> = match *lock {
            Lock::Length { wall, .. } | Lock::Radius { wall, .. } => vec![wall],
            Lock::Spacing { first, second, .. } => vec![first, second],
            Lock::Opening { id, .. } => vec![id],
            Lock::Dimension { .. } => vec![],
        };
        let missing = targets.iter().any(|id| p.element(*id).is_none())
            || matches!(*lock, Lock::Dimension { id, .. } if !p.dimensions.iter().any(|d| d.id == id));
        let broken = !missing
            && targets.iter().all(|id| p.element(*id).is_some_and(|e| sound(p, e)))
            && match *lock {
                Lock::Length { wall, value } => {
                    matches!(p.element(wall).map(|e| &e.kind), Some(Kind::Wall { a, b, bulge, .. }) if (Curve { a: *a, b: *b, bulge: *bulge }.length() - value).abs() > 0.5)
                }
                Lock::Opening { id, value } => {
                    matches!(p.element(id).map(|e| &e.kind), Some(Kind::Opening { along, .. }) if (along - value).abs() > 0.5)
                }
                Lock::Spacing { first, second, value } => p.spacing(first, second).is_some_and(|now| (now.abs() - value).abs() > 0.5),
                _ => false,
            };
        if missing || broken {
            let text = if missing {
                tr("A locked dimension points to a missing object", "잠금 치수가 없는 객체를 가리킵니다")
            } else {
                tr("A locked value no longer matches the model", "잠근 값이 모델과 맞지 않습니다")
            };
            let id = targets.first().copied().unwrap_or(0);
            let severity = if missing { Severity::Warning } else { Severity::Error };
            match p.element(id) {
                Some(e) => r.element(Check::Constraint, severity, e, text.into(), Some(Fix::RemoveLock(index))),
                None => r.other(Check::Constraint, severity, id, "", text.into(), Some(Fix::RemoveLock(index))),
            }
        }
    }
    for d in &p.dimensions {
        if d.anchors.iter().flatten().any(|a| p.element(a.0).is_none() && !p.grids.iter().any(|g| g.id == a.0)) {
            let text = tr("A dimension is attached to a missing object", "치수가 없는 객체에 붙어 있습니다").to_string();
            r.other(Check::Constraint, Severity::Warning, d.id, tr("Dimension", "치수"), text, Some(Fix::ClearAnchors(d.id)));
        }
    }
}

fn materials(r: &mut Report) {
    let p = r.p;
    for t in p.types.iter().filter(|t| !t.layers.is_empty()) {
        let name = format!("{} : {}", t.family, t.name);
        if t.layers.iter().any(|l| !number(l.thickness) || l.thickness <= 0.0) {
            let text = tr("A layer has no thickness", "두께가 없는 층이 있습니다").to_string();
            r.other(Check::Material, Severity::Error, t.id, name.clone(), text, None);
        } else {
            let sum: f64 = t.layers.iter().map(|l| l.thickness).sum();
            if (sum - t.thickness).abs() > 0.5 {
                let text = trf!("Layers add up to {sum:.0} mm, type is {:.0} mm", "층의 합 {sum:.0} mm, 유형 두께 {:.0} mm", t.thickness);
                r.other(Check::Material, Severity::Error, t.id, name.clone(), text, Some(Fix::TypeThickness(t.id)));
            }
        }
        if t.layers.iter().any(|l| l.function > 3) {
            let text = tr("A layer has an unknown function", "알 수 없는 층 기능이 있습니다").to_string();
            r.other(Check::Material, Severity::Warning, t.id, name, text, None);
        }
    }
    let mut names = HashSet::new();
    for m in &p.materials {
        if m.name.trim().is_empty() || !names.insert(m.name.as_str()) {
            let text = tr("Material names must be unique and not empty", "재료 이름은 비어 있거나 겹치면 안 됩니다").to_string();
            r.other(Check::Material, Severity::Warning, 0, m.name.clone(), text, None);
        }
    }
}

fn ifc(r: &mut Report) {
    let p = r.p;
    let control = |s: &str| s.chars().any(|c| c.is_control() && c != '\n' && c != '\t' && c != '\r');
    for (id, m) in &p.remarks {
        if control(&m.mark) || control(&m.comments) {
            let text = tr("The mark or comment has control characters", "마크·주석에 제어 문자가 있습니다").to_string();
            r.other(Check::Ifc, Severity::Warning, *id, m.mark.clone(), text, None);
        }
    }
    if p.ifc_mapping.is_empty() {
        return;
    }
    match crate::ifc::unknown_entries(p, &p.ifc_mapping) {
        Err(text) => r.other(Check::Ifc, Severity::Error, 0, "IFC", text, None),
        Ok(list) => {
            for text in list {
                r.other(Check::Ifc, Severity::Warning, 0, "IFC", text, None);
            }
        }
    }
}

/// 분류마다 쓰지 않은 다음 번호
fn next_mark(p: &Project, category: Category, taken: &mut BTreeSet<String>) -> String {
    if taken.is_empty() {
        taken.extend(
            p.elements
                .iter()
                .filter(|e| p.ty(e.type_id).is_some_and(|t| t.category == category))
                .filter_map(|e| p.remarks.get(&e.id))
                .map(|m| m.mark.clone()),
        );
    }
    let mut n = 1;
    while taken.contains(&n.to_string()) {
        n += 1;
    }
    taken.insert(n.to_string());
    n.to_string()
}

fn marks(r: &mut Report) {
    let p = r.p;
    let mut used: BTreeMap<(usize, &str), u64> = BTreeMap::new();
    let mut taken: BTreeMap<usize, BTreeSet<String>> = BTreeMap::new();
    for e in &p.elements {
        let Some(category) = p.ty(e.type_id).map(|t| t.category) else { continue };
        let mark = p.remarks.get(&e.id).map_or("", |m| m.mark.trim());
        if mark.is_empty() {
            if matches!(category, Category::Door | Category::Window) {
                let next = next_mark(p, category, taken.entry(category as usize).or_default());
                let text = tr("The door or window has no mark", "문·창에 마크가 없습니다").to_string();
                r.element(Check::Mark, Severity::Info, e, text, Some(Fix::SetMark(e.id, next)));
            }
        } else if let Some(first) = used.get(&(category as usize, mark)) {
            let text = trf!("Mark '{mark}' is also used by object {first}", "마크 '{mark}'를 객체 {first}도 씁니다");
            let next = next_mark(p, category, taken.entry(category as usize).or_default());
            r.element(Check::Mark, Severity::Warning, e, text, Some(Fix::SetMark(e.id, next)));
        } else {
            used.insert((category as usize, mark), e.id);
        }
    }
}

/// 프로젝트 전체를 검사한다. 심각한 것부터 늘어놓는다.
pub fn check(p: &Project) -> Vec<Issue> {
    let mut r = Report { p, out: Vec::new() };
    for step in [ids, references, geometry, wall_joins, openings, boundaries, constraints, materials, ifc, marks, links, solids] {
        step(&mut r);
    }
    r.out.sort_by_key(|i| (i.severity, i.check, i.id));
    r.out
}

/// 원본에서 잘못 적혔거나 풀리지 않은 글자
fn garbled(s: &str) -> bool {
    s.contains('\u{fffd}') || s.contains("\\X2\\") || s.contains("\\X4\\") || s.chars().any(|c| c.is_control() && c != '\n' && c != '\t')
}

/// 링크 모델의 객체. 읽기 전용이라 자동 수정은 하지 않는다.
fn links(r: &mut Report) {
    for u in r.p.underlays.iter().filter(|u| !u.objects.is_empty()) {
        let mut guids: BTreeMap<&str, u32> = BTreeMap::new();
        for o in u.objects.iter().filter(|o| !o.guid.is_empty()) {
            *guids.entry(o.guid.as_str()).or_default() += 1;
        }
        let mut shapes: HashSet<(&str, Vec<[i64; 3]>)> = HashSet::new();
        let mut used = 0;
        let mut ordered: Vec<&LinkObject> = u.objects.iter().collect();
        ordered.sort_by_key(|o| (o.start, o.id));
        for o in ordered {
            let at = u.bounds(o).map(|(lo, hi)| (lo + hi) / 2.0).filter(|c| c.is_finite());
            let mut add = |check, severity, text: String| {
                r.out.push(Issue {
                    check,
                    severity,
                    id: o.id,
                    name: format!("{} {}", o.class, o.name),
                    at,
                    level: Some(u.level),
                    text,
                    fix: None,
                    model: u.name.clone(),
                });
            };
            if o.guid.is_empty() {
                add(Check::Guid, Severity::Warning, tr("The object has no GUID", "객체에 GUID가 없습니다").into());
            } else if guids.get(o.guid.as_str()).is_some_and(|n| *n > 1) {
                add(Check::Guid, Severity::Error, trf!("Duplicate GUID {}", "GUID {} 중복", o.guid));
            }
            if o.start.saturating_add(o.len) > u.mesh.len() {
                add(
                    Check::Host,
                    Severity::Error,
                    tr("The object points outside the model mesh", "객체가 없는 형상 구간을 가리킵니다").into(),
                );
                continue;
            }
            if o.len > 0 && o.start < used {
                add(
                    Check::Host,
                    Severity::Error,
                    tr("The object shares geometry with another object", "다른 객체와 형상 구간이 겹칩니다").into(),
                );
            }
            used = used.max(o.start + o.len);
            let mesh = u.triangles(o);
            if mesh.is_empty() {
                add(Check::Mesh, Severity::Warning, tr("The object has no geometry", "형상이 비어 있습니다").into());
            } else if mesh.iter().flatten().any(|p| !(number(p.x) && number(p.y) && number(p.z))) {
                add(
                    Check::Coordinates,
                    Severity::Error,
                    tr("The geometry has invalid coordinates", "형상 좌표가 올바르지 않습니다").into(),
                );
                continue;
            } else {
                let flat = mesh.iter().filter(|t| (t[1] - t[0]).cross(t[2] - t[0]).length() < 1e-6).count();
                if flat > 0 {
                    add(Check::Mesh, Severity::Warning, trf!("{flat} triangle(s) have no area", "넓이가 없는 삼각형 {flat}개"));
                }
                let mut key: Vec<[i64; 3]> =
                    mesh.iter().flatten().map(|p| [p.x.round() as i64, p.y.round() as i64, p.z.round() as i64]).collect();
                key.sort_unstable();
                key.dedup();
                if !shapes.insert((o.class.as_str(), key)) {
                    add(
                        Check::Duplicate,
                        Severity::Warning,
                        tr("Another object has the same class and geometry", "분류와 형상이 같은 객체가 또 있습니다").into(),
                    );
                }
            }
            let bad = o.properties.iter().filter(|(k, v)| k.trim().is_empty() || k.ends_with('.') || garbled(k) || garbled(v)).count();
            if bad > 0 || garbled(&o.name) || garbled(&o.type_name) {
                let count = bad.max(1);
                add(
                    Check::Property,
                    Severity::Warning,
                    trf!("{count} value(s) are unnamed or unreadable", "이름이 없거나 깨진 값 {count}개"),
                );
            }
        }
    }
}

/// 수정 하나를 적용한다.
pub fn apply(p: &mut Project, fix: &Fix) {
    match fix {
        Fix::NextId => p.next_id = all_ids(p).max().unwrap_or(0) + 1,
        Fix::Delete(id) => p.delete(&[*id]),
        Fix::DropReferences => drop_references(p),
        Fix::FirstLevel(id) => {
            let Some(level) = p.levels.iter().min_by(|a, b| a.elevation.total_cmp(&b.elevation)).map(|l| l.id) else { return };
            let known: HashSet<u64> = p.levels.iter().map(|l| l.id).collect();
            let fill = |l: &mut u64| {
                if !known.contains(l) {
                    *l = level;
                }
            };
            match p.element_mut(*id).map(|e| &mut e.kind) {
                Some(Kind::Wall { base, top, .. }) => {
                    fill(base);
                    if let WallTop::Level { level, .. } = top
                        && !known.contains(level)
                    {
                        *top = WallTop::Unconnected(3000.0);
                    }
                }
                Some(
                    Kind::Floor { level, .. }
                    | Kind::Roof { level, .. }
                    | Kind::Pad { level, .. }
                    | Kind::Component { level, .. }
                    | Kind::Column { level, .. }
                    | Kind::Beam { level, .. }
                    | Kind::Stair { level, .. }
                    | Kind::Railing { level, .. },
                ) => fill(level),
                _ => {}
            }
        }
        Fix::FirstType(id) => {
            let Some(category) = p.element(*id).map(|e| category_for(&e.kind)) else { return };
            let Some(type_id) = p.types_of(category).next().map(|t| t.id) else { return };
            if let Some(e) = p.element_mut(*id) {
                e.type_id = type_id;
            }
        }
        Fix::MoveOpening(id, to) => {
            if let Some(Kind::Opening { along, .. }) = p.element_mut(*id).map(|e| &mut e.kind) {
                *along = *to;
            }
        }
        Fix::TypeThickness(id) => {
            if let Some(t) = p.types.iter_mut().find(|t| t.id == *id) {
                t.thickness = t.layers.iter().map(|l| l.thickness).sum();
            }
        }
        Fix::CleanBoundary(id) => {
            if let Some(Kind::Floor { points, .. } | Kind::Roof { points, .. } | Kind::Pad { points, .. }) =
                p.element_mut(*id).map(|e| &mut e.kind)
            {
                *points = cleaned(points);
            }
        }
        Fix::WallHeight(id) => {
            if let Some(Kind::Wall { top, .. }) = p.element_mut(*id).map(|e| &mut e.kind) {
                *top = WallTop::Unconnected(3000.0);
            }
        }
        Fix::SnapWallEnd(id, end, to) => {
            if let Some(Kind::Wall { a, b, .. }) = p.element_mut(*id).map(|e| &mut e.kind) {
                *(if *end == 0 { a } else { b }) = *to;
            }
        }
        Fix::SetMark(id, mark) => p.remarks.entry(*id).or_default().mark.clone_from(mark),
        Fix::RemoveLock(index) => {
            if *index < p.locks.len() {
                p.locks.remove(*index);
            }
        }
        Fix::ClearAnchors(id) => {
            if let Some(d) = p.dimensions.iter_mut().find(|d| d.id == *id) {
                d.anchors = [None, None];
            }
        }
    }
}

/// 여러 수정을 한 번에. 잠금은 번호가 밀리지 않게 뒤에서부터 푼다.
pub fn apply_all(p: &mut Project, fixes: &[Fix]) {
    let mut locks: Vec<usize> = fixes.iter().filter_map(|f| if let Fix::RemoveLock(i) = f { Some(*i) } else { None }).collect();
    locks.sort_unstable();
    locks.dedup();
    locks.into_iter().rev().for_each(|i| apply(p, &Fix::RemoveLock(i)));
    fixes.iter().filter(|f| !matches!(f, Fix::RemoveLock(_))).for_each(|f| apply(p, f));
}

/// 두 프로젝트의 차이를 "경로: 전 → 후" 줄로 만든다. id가 있는 목록은 id로 짝짓는다.
pub fn difference(before: &Project, after: &Project) -> Vec<String> {
    use serde_json::Value;
    fn short(v: &Value) -> String {
        let text = v.to_string();
        match text.char_indices().nth(70) {
            Some((i, _)) => format!("{}…", &text[..i]),
            None => text,
        }
    }
    fn by_id(list: &[Value]) -> Option<BTreeMap<u64, &Value>> {
        let map: BTreeMap<u64, &Value> = list.iter().filter_map(|v| Some((v.get("id")?.as_u64()?, v))).collect();
        (map.len() == list.len()).then_some(map)
    }
    fn walk(path: &str, a: &Value, b: &Value, out: &mut Vec<String>) {
        if a == b {
            return;
        }
        let none = Value::Null;
        match (a, b) {
            (Value::Object(x), Value::Object(y)) => {
                let keys: BTreeSet<&String> = x.keys().chain(y.keys()).collect();
                for k in keys {
                    walk(&format!("{path}.{k}"), x.get(k).unwrap_or(&none), y.get(k).unwrap_or(&none), out);
                }
            }
            (Value::Array(x), Value::Array(y)) => match (by_id(x), by_id(y)) {
                (Some(x), Some(y)) => {
                    let keys: BTreeSet<&u64> = x.keys().chain(y.keys()).collect();
                    for k in keys {
                        let (a, b) = (x.get(k).copied().unwrap_or(&none), y.get(k).copied().unwrap_or(&none));
                        walk(&format!("{path}[{k}]"), a, b, out);
                    }
                }
                _ if x.len() == y.len() => {
                    for (i, (a, b)) in x.iter().zip(y).enumerate() {
                        walk(&format!("{path}[{i}]"), a, b, out);
                    }
                }
                _ => out.push(format!("{path}: {} → {}", short(a), short(b))),
            },
            _ => out.push(format!("{path}: {} → {}", short(a), short(b))),
        }
    }
    let mut out = Vec::new();
    if let (Ok(a), Ok(b)) = (serde_json::to_value(before), serde_json::to_value(after)) {
        walk("project", &a, &b, &mut out);
    }
    out
}

/// 손상된 파일을 읽어 자동 수정한 복사본을 만든다. 원본 파일은 건드리지 않는다.
/// 돌려주는 값: (고친 프로젝트, 바뀐 내용, 남은 문제)
pub fn repair(mut project: Project) -> (Project, Vec<String>, Vec<Issue>) {
    let before = project.clone();
    // 한 수정이 다른 문제를 드러낼 수 있어 몇 번 되풀이한다.
    for _ in 0..3 {
        // 마크는 고르는 일이므로 자동으로 바꾸지 않는다.
        let fixes: Vec<Fix> =
            check(&project).into_iter().filter(|i| i.severity == Severity::Error || i.check == Check::Host).filter_map(|i| i.fix).collect();
        if fixes.is_empty() {
            break;
        }
        apply_all(&mut project, &fixes);
    }
    let changes = difference(&before, &project);
    let left = check(&project);
    (project, changes, left)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64) -> DVec2 {
        DVec2::new(x, y)
    }

    fn found(p: &Project, check_kind: Check) -> Vec<Issue> {
        check(p).into_iter().filter(|i| i.check == check_kind).collect()
    }

    fn wall(p: &mut Project, a: DVec2, b: DVec2) -> u64 {
        let (base, type_id) = (p.levels[0].id, p.types_of(Category::Wall).next().unwrap().id);
        let top = WallTop::Unconnected(3000.0);
        p.add(type_id, Kind::Wall { a, b, location: LocationLine::Center, base, base_offset: 0.0, top, bulge: 0.0 })
    }

    fn door(p: &mut Project, host: u64, along: f64) -> u64 {
        let type_id = p.types_of(Category::Door).next().unwrap().id;
        p.add(type_id, Kind::Opening { host, along, sill: 0.0, flip: false, hand: false })
    }

    /// 수정하면 그 검사의 문제가 사라지고, 검사만으로는 모델이 바뀌지 않는다.
    fn fixed(p: &Project, check_kind: Check) -> Project {
        let copy = p.clone();
        let issues = found(p, check_kind);
        assert_eq!(*p, copy);
        let mut out = p.clone();
        apply(&mut out, issues[0].fix.as_ref().expect("fixable"));
        assert!(found(&out, check_kind).len() < issues.len(), "{:?}", found(&out, check_kind));
        assert!(!difference(p, &out).is_empty());
        out
    }

    #[test]
    fn linked_objects_are_checked_separately() {
        let mut p = Project::new();
        let level = p.levels[0].id;
        let source = crate::link::tests::walls(5);
        let loaded = crate::link::from_ifc(&crate::ifc::export(&source)).unwrap();
        p.add_link(level, "other.ifc".into(), String::new(), loaded);
        assert!(check(&p).iter().all(|i| i.model.is_empty()), "{:?}", check(&p));
        let u = &mut p.underlays[0];
        u.objects[1].guid = u.objects[0].guid.clone();
        u.objects[2].guid.clear();
        u.objects[2].properties.insert("Pset.".into(), "x".into());
        u.mesh[u.objects[3].start][0].x = f64::NAN;
        u.objects[4].len = 0;
        let found = check(&p);
        let of = |c: Check| found.iter().filter(|i| i.check == c && i.model == "other.ifc").count();
        assert_eq!((of(Check::Guid), of(Check::Property), of(Check::Coordinates), of(Check::Mesh)), (3, 1, 1, 1), "{found:#?}");
        assert!(found.iter().all(|i| i.fix.is_none() || i.model.is_empty()));
        // 같은 자리의 같은 객체와, 형상 구간을 벗어난 객체
        let u = &mut p.underlays[0];
        let (start, len) = (u.objects[0].start, u.objects[0].len);
        (u.objects[4].start, u.objects[4].len) = (start, len);
        u.objects[1].start = 10_000;
        let found = check(&p);
        assert!(found.iter().any(|i| i.check == Check::Duplicate));
        assert!(found.iter().any(|i| i.check == Check::Host && !i.model.is_empty()));
    }

    #[test]
    fn clean_projects_have_no_errors() {
        assert!(check(&Project::new()).is_empty());
        let sample = crate::sample_project();
        let bad: Vec<_> = check(&sample).into_iter().filter(|i| i.severity != Severity::Info).collect();
        assert!(bad.is_empty(), "{bad:#?}");
    }

    #[test]
    fn broken_references_are_reported_and_fixed() {
        let mut p = Project::new();
        let w = wall(&mut p, v(0.0, 0.0), v(4000.0, 0.0));
        let d = door(&mut p, w, 2000.0);
        p.elements.retain(|e| e.id != w);
        p.remarks.entry(9999).or_default().mark = "x".into();
        assert_eq!(found(&p, Check::Host)[0].id, d);
        assert!(found(&p, Check::Host).len() == 2);
        let (repaired, changes, left) = repair(p);
        assert!(repaired.elements.is_empty() && repaired.remarks.is_empty());
        assert!(!changes.is_empty() && left.is_empty());

        let mut p = Project::new();
        let w = wall(&mut p, v(0.0, 0.0), v(4000.0, 0.0));
        if let Some(Kind::Wall { base, .. }) = p.element_mut(w).map(|e| &mut e.kind) {
            *base = 777;
        }
        p = fixed(&p, Check::Level);
        p.element_mut(w).unwrap().type_id = 888;
        p = fixed(&p, Check::Type);
        p.next_id = 1;
        fixed(&p, Check::DuplicateId);
        let again = p.elements[0].clone();
        p.elements.push(again);
        assert!(found(&p, Check::DuplicateId).iter().any(|i| i.id == w));
    }

    #[test]
    fn bad_coordinates_and_sizes_do_not_crash() {
        let mut p = Project::new();
        let w = wall(&mut p, v(0.0, 0.0), v(f64::NAN, 0.0));
        door(&mut p, w, 100.0);
        assert_eq!(found(&p, Check::Coordinates)[0].id, w);
        let mut p = Project::new();
        wall(&mut p, v(5.0, 5.0), v(5.0, 5.0));
        fixed(&p, Check::Size);
        p.types[0].thickness = -1.0;
        assert!(found(&p, Check::Size).iter().any(|i| i.id == p.types[0].id));
    }

    #[test]
    fn repaired_copy_is_saved_without_touching_the_original() {
        let mut p = crate::sample_project();
        let host = p.elements.iter().find_map(|e| match e.kind {
            Kind::Opening { host, .. } => Some(host),
            _ => None,
        });
        p.elements.retain(|e| Some(e.id) != host);
        let dir = std::env::temp_dir().join(format!("giteul-quality-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (original, copy) = (dir.join("damaged.gtl"), dir.join("repaired.gtl"));
        p.save(&original).unwrap();
        let bytes = std::fs::read(&original).unwrap();
        assert!(Project::load(&original).is_err());
        let (repaired, changes, _) = repair(Project::read_unchecked(&original).unwrap());
        repaired.save(&copy).unwrap();
        assert_eq!(Project::load(&copy).unwrap(), repaired);
        assert!(!changes.is_empty());
        assert_eq!(std::fs::read(&original).unwrap(), bytes);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn walls_and_openings_are_checked() {
        let mut p = Project::new();
        let a = wall(&mut p, v(0.0, 0.0), v(4000.0, 0.0));
        let b = wall(&mut p, v(4050.0, 0.0), v(4050.0, 3000.0));
        assert_eq!(found(&p, Check::WallJoin).len(), 1);
        fixed(&p, Check::WallJoin);
        p.delete(&[b]);
        wall(&mut p, v(1000.0, 0.0), v(3000.0, 0.0));
        assert!(found(&p, Check::WallJoin)[0].text.contains("2000"));
        let first = door(&mut p, a, 3900.0);
        assert_eq!(found(&p, Check::Opening)[0].id, first);
        let mut q = fixed(&p, Check::Opening);
        door(&mut q, a, 3300.0);
        assert!(!found(&q, Check::Opening).is_empty());
    }

    #[test]
    fn boundaries_are_checked() {
        let mut p = Project::new();
        let level = p.levels[0].id;
        let floor = p.types_of(Category::Floor).next().unwrap().id;
        let square = |x: f64| vec![v(x, 0.0), v(x + 2000.0, 0.0), v(x + 2000.0, 2000.0), v(x, 2000.0)];
        let add = |p: &mut Project, points| p.add(floor, Kind::Floor { level, offset: 0.0, points });
        add(&mut p, square(0.0));
        add(&mut p, square(2000.0));
        assert!(found(&p, Check::FloorBoundary).is_empty(), "touching floors do not overlap");
        let third = add(&mut p, square(1000.0));
        assert!(found(&p, Check::FloorBoundary).iter().any(|i| i.id == third));
        p.delete(&[third]);
        let mut twice = square(6000.0);
        twice.insert(1, twice[0]);
        add(&mut p, twice);
        fixed(&p, Check::FloorBoundary);
        let roof = p.types_of(Category::Roof).next().unwrap().id;
        let bow = vec![v(0.0, 0.0), v(2000.0, 2000.0), v(2000.0, 0.0), v(0.0, 3000.0)];
        p.add(roof, Kind::Roof { level, offset: 3000.0, points: bow, slope: 0.0, gables: vec![] });
        assert_eq!(found(&p, Check::RoofBoundary)[0].severity, Severity::Error);
    }

    #[test]
    fn constraints_materials_ifc_and_marks_are_checked() {
        let mut p = Project::new();
        let w = wall(&mut p, v(0.0, 0.0), v(4000.0, 0.0));
        p.locks.push(Lock::Length { wall: w, value: 5000.0 });
        fixed(&p, Check::Constraint);
        p.locks[0] = Lock::Length { wall: 4321, value: 1.0 };
        fixed(&p, Check::Constraint);

        let t = p.element(w).unwrap().type_id;
        let ty = p.types.iter_mut().find(|x| x.id == t).unwrap();
        ty.layers = vec![Layer { function: 0, thickness: ty.thickness + 10.0 }];
        fixed(&p, Check::Material);

        p.ifc_mapping = "PropertySet:\tMine\tI\tIfcWall\n\tA\tText\tNoSuchParameter".into();
        assert_eq!(found(&p, Check::Ifc).len(), 1);
        p.ifc_mapping = "\tbroken".into();
        assert_eq!(found(&p, Check::Ifc)[0].severity, Severity::Error);

        let a = door(&mut p, w, 1000.0);
        let b = door(&mut p, w, 3000.0);
        assert_eq!(found(&p, Check::Mark).len(), 2);
        let marks: BTreeSet<String> = found(&p, Check::Mark)
            .into_iter()
            .filter_map(|i| match i.fix {
                Some(Fix::SetMark(_, m)) => Some(m),
                _ => None,
            })
            .collect();
        assert_eq!(marks.len(), 2, "suggested marks differ");
        p.remarks.entry(a).or_default().mark = "1".into();
        p.remarks.entry(b).or_default().mark = "1".into();
        let q = fixed(&p, Check::Mark);
        assert_eq!(q.remarks[&b].mark, "2");
    }
}
