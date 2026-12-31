//! Clash Detective: Navisworks처럼 검사를 저장하고 결과의 상태를 관리한다 (화면 코드와 분리).

use crate::i18n::tr;
use crate::model::*;
use glam::DVec3;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// 이보다 얕게 겹치면 맞닿은 것으로 본다 (mm).
pub const TOUCH: f64 = 1.0;

/// 검사 대상
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum Selector {
    All,
    Category(Category),
    /// 직접 고른 객체
    Elements(Vec<u64>),
    /// 선택 세트·검색 세트 번호
    Set(u64),
    /// 추가·링크한 모델 하나 (밑그림 번호). 객체 정보가 없으면 모델 전체가 한 객체다.
    Link(u64),
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Default)]
pub enum ClashType {
    /// 부피가 허용치보다 깊게 겹침
    #[default]
    Hard,
    /// 간격이 허용치보다 좁음 (겹침 포함)
    Clearance,
    /// 같은 자리에 같은 크기로 겹쳐 놓임
    Duplicate,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Default)]
pub enum Status {
    #[default]
    New,
    Active,
    Reviewed,
    Approved,
    Resolved,
}

pub const STATUSES: [Status; 5] = [Status::New, Status::Active, Status::Reviewed, Status::Approved, Status::Resolved];

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::New => tr("New", "신규"),
            Status::Active => tr("Active", "진행"),
            Status::Reviewed => tr("Reviewed", "검토됨"),
            Status::Approved => tr("Approved", "승인"),
            Status::Resolved => tr("Resolved", "해결"),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ClashResult {
    pub name: String,
    pub a: u64,
    pub b: u64,
    pub status: Status,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub comment: String,
    /// 결과 그룹 이름. 비어 있으면 그룹 없음.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// 음수면 겹친 깊이, 양수면 간격 (mm)
    pub distance: f64,
    /// 충돌 위치
    pub point: DVec3,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ClashTest {
    pub name: String,
    pub a: Selector,
    pub b: Selector,
    #[serde(default)]
    pub kind: ClashType,
    pub tolerance: f64,
    #[serde(default)]
    pub results: Vec<ClashResult>,
}

impl ClashTest {
    pub fn new(name: String) -> Self {
        let (a, b) = (Selector::Category(Category::Wall), Selector::Category(Category::Column));
        ClashTest { name, a, b, kind: ClashType::Hard, tolerance: TOUCH, results: vec![] }
    }
}

/// 볼록한 조각 하나
struct Solid {
    points: Vec<DVec3>,
    /// 겉면 삼각형 (거리 계산용)
    faces: Vec<[DVec3; 3]>,
    normals: Vec<DVec3>,
    edges: Vec<DVec3>,
    lo: DVec3,
    hi: DVec3,
}

impl Solid {
    fn new(points: Vec<DVec3>, faces: Vec<[DVec3; 3]>) -> Self {
        let mut normals: Vec<DVec3> = Vec::new();
        let mut edges: Vec<DVec3> = Vec::new();
        let keep = |list: &mut Vec<DVec3>, v: DVec3| {
            if let Some(v) = v.try_normalize() {
                if !list.iter().any(|u| u.dot(v).abs() > 1.0 - 1e-9) {
                    list.push(v);
                }
            }
        };
        for t in &faces {
            keep(&mut normals, (t[1] - t[0]).cross(t[2] - t[0]));
            for i in 0..3 {
                keep(&mut edges, t[(i + 1) % 3] - t[i]);
            }
        }
        let (lo, hi) = points.iter().fold((DVec3::MAX, DVec3::MIN), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        Solid { points, faces, normals, edges, lo, hi }
    }
}

/// 프리즘을 볼록 조각으로 바꾼다. 볼록하고 옆면이 평면이면 통째로, 아니면 사면체로 나눈다.
fn solids(s: &Prism) -> Vec<Solid> {
    let n = s.poly.len();
    if n < 3 {
        return vec![];
    }
    let top = s.top_poly();
    let low: Vec<DVec3> = s.poly.iter().map(|p| p.extend(s.z0 + s.lift(*p))).collect();
    let high: Vec<DVec3> = top.iter().map(|p| p.extend(s.z1 + s.lift(*p))).collect();
    let turn = |i: usize| (s.poly[(i + 1) % n] - s.poly[i]).perp_dot(s.poly[(i + 2) % n] - s.poly[(i + 1) % n]);
    let convex = (0..n).all(|i| turn(i) >= -1e-6) || (0..n).all(|i| turn(i) <= 1e-6);
    let flat = (0..n).all(|i| {
        let j = (i + 1) % n;
        let normal = (low[j] - low[i]).cross(high[j] - low[i]).normalize_or_zero();
        normal.dot(high[i] - low[i]).abs() < 0.01
    });
    let mut triangles: Vec<[usize; 3]> =
        triangulate(&s.poly).iter().map(|t| t.map(|corner| s.poly.iter().position(|p| *p == corner).unwrap_or(0))).collect();
    if convex && flat {
        let mut faces = Vec::new();
        for [a, b, c] in &triangles {
            faces.push([low[*a], low[*b], low[*c]]);
            faces.push([high[*a], high[*b], high[*c]]);
        }
        for i in 0..n {
            let j = (i + 1) % n;
            faces.push([low[i], low[j], high[j]]);
            faces.push([low[i], high[j], high[i]]);
        }
        return vec![Solid::new(low.iter().chain(&high).copied().collect(), faces)];
    }
    let tet = |p: [DVec3; 4]| {
        let [a, b, c, d] = p;
        Solid::new(p.to_vec(), vec![[a, b, c], [a, b, d], [a, c, d], [b, c, d]])
    };
    let mut out = Vec::new();
    for i in &mut triangles {
        // 번호 순으로 나누면 이웃 삼각형과 옆면의 대각선이 같아진다.
        i.sort_unstable();
        let [a, b, c] = *i;
        out.push(tet([low[a], low[b], low[c], high[a]]));
        out.push(tet([low[b], low[c], high[a], high[b]]));
        out.push(tet([low[c], high[a], high[b], high[c]]));
    }
    out
}

/// 분리축 검사. 겹치면 밀어내야 하는 가장 짧은 거리, 떨어져 있거나 닿기만 하면 None.
fn depth(a: &Solid, b: &Solid) -> Option<f64> {
    let mut least = f64::MAX;
    let mut test = |axis: DVec3| {
        let Some(axis) = axis.try_normalize() else { return true };
        let span = |s: &Solid| s.points.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p.dot(axis)), hi.max(p.dot(axis))));
        let ((a0, a1), (b0, b1)) = (span(a), span(b));
        let push = (a1 - b0).min(b1 - a0);
        least = least.min(push);
        push > 1e-6
    };
    let apart = !a.normals.iter().chain(&b.normals).all(|n| test(*n)) || !a.edges.iter().all(|u| b.edges.iter().all(|v| test(u.cross(*v))));
    (!apart).then_some(least)
}

fn point_triangle(p: DVec3, [a, b, c]: [DVec3; 3]) -> f64 {
    let n = (b - a).cross(c - a);
    if n.length_squared() > 1e-9 {
        let inside = [(a, b), (b, c), (c, a)].iter().all(|(u, v)| (*v - *u).cross(p - *u).dot(n) >= 0.0);
        if inside {
            return (p - a).dot(n.normalize()).abs();
        }
    }
    [(a, b), (b, c), (c, a)].iter().map(|(u, v)| segments(p, p, *u, *v)).fold(f64::MAX, f64::min)
}

/// 두 선분 사이의 최단 거리
fn segments(p: DVec3, q: DVec3, r: DVec3, s: DVec3) -> f64 {
    let (u, v, w) = (q - p, s - r, p - r);
    let (a, b, c, d, e) = (u.length_squared(), u.dot(v), v.length_squared(), u.dot(w), v.dot(w));
    let den = a * c - b * b;
    let mut x = if den > 1e-9 { ((b * e - c * d) / den).clamp(0.0, 1.0) } else { 0.0 };
    let y = if c > 1e-9 { ((b * x + e) / c).clamp(0.0, 1.0) } else { 0.0 };
    if a > 1e-9 {
        x = ((b * y - d) / a).clamp(0.0, 1.0);
    }
    (w + u * x - v * y).length()
}

/// 겹치지 않는 두 조각의 간격과 가까운 점
fn gap(a: &Solid, b: &Solid) -> (f64, DVec3) {
    let mut best = (f64::MAX, DVec3::ZERO);
    for (from, to) in [(a, b), (b, a)] {
        for p in &from.points {
            for t in &to.faces {
                let d = point_triangle(*p, *t);
                if d < best.0 {
                    best = (d, *p);
                }
            }
        }
    }
    for t in &a.faces {
        for u in &b.faces {
            for i in 0..3 {
                for j in 0..3 {
                    let d = segments(t[i], t[(i + 1) % 3], u[j], u[(j + 1) % 3]);
                    if d < best.0 {
                        best = (d, (t[i] + t[(i + 1) % 3]) / 2.0);
                    }
                }
            }
        }
    }
    best
}

/// 두 객체의 충돌 (거리, 위치)
fn compare(x: &[Solid], y: &[Solid], kind: ClashType, tolerance: f64) -> Option<(f64, DVec3)> {
    let bounds = |s: &[Solid]| s.iter().fold((DVec3::MAX, DVec3::MIN), |(lo, hi), s| (lo.min(s.lo), hi.max(s.hi)));
    let ((a0, a1), (b0, b1)) = (bounds(x), bounds(y));
    let reach = if kind == ClashType::Clearance { tolerance } else { 0.0 };
    if (a0 - b1).max_element() > reach || (b0 - a1).max_element() > reach {
        return None;
    }
    if kind == ClashType::Duplicate {
        let limit = tolerance.max(TOUCH);
        let same = (a0 - b0).abs().max_element() <= limit && (a1 - b1).abs().max_element() <= limit;
        return same.then(|| (0.0, (a0 + a1) / 2.0));
    }
    let mut deepest: Option<(f64, DVec3)> = None;
    let mut nearest: Option<(f64, DVec3)> = None;
    for s in x {
        for t in y {
            let (lo, hi) = (s.lo.max(t.lo), s.hi.min(t.hi));
            if (lo - hi).max_element() > reach {
                continue;
            }
            if let Some(d) = depth(s, t) {
                if deepest.is_none_or(|best| d > best.0) {
                    deepest = Some((d, (lo + hi) / 2.0));
                }
            } else if kind == ClashType::Clearance && deepest.is_none() {
                let (d, at) = gap(s, t);
                if nearest.is_none_or(|best| d < best.0) {
                    nearest = Some((d, at));
                }
            }
        }
    }
    let limit = if kind == ClashType::Hard { tolerance.max(1e-6) } else { 0.0 };
    match deepest {
        Some((d, at)) if d > limit => Some((-d, at)),
        Some((_, at)) if kind == ClashType::Clearance => Some((0.0, at)),
        _ => nearest.filter(|(d, _)| kind == ClashType::Clearance && *d < tolerance),
    }
}

/// 링크 하나에서 검사하는 단위: 객체별, 객체 정보가 없으면 통째로
fn link_parts(u: &Underlay) -> Vec<(u64, &[[DVec3; 3]])> {
    if u.objects.is_empty() {
        vec![(u.id, u.mesh.as_slice())]
    } else {
        u.objects.iter().filter(|o| !o.hidden).map(|o| (o.id, u.triangles(o))).collect()
    }
}

/// 검사 대상의 번호. 객체와, 형상이 있는 추가 모델의 객체.
fn targets(p: &Project, selector: &Selector) -> Vec<u64> {
    let mut out = members(p, selector);
    for u in p.underlays.iter().filter(|u| !u.mesh.is_empty()) {
        let ids = link_parts(u).into_iter().map(|part| part.0);
        match selector {
            Selector::All => out.extend(ids),
            Selector::Link(id) if *id == u.id => out.extend(ids),
            Selector::Elements(chosen) => out.extend(ids.filter(|i| chosen.contains(i))),
            _ => {}
        }
    }
    out
}

pub fn members(p: &Project, selector: &Selector) -> Vec<u64> {
    let visible = |e: &&Element| !p.hidden_categories.contains(&p.category_of(e));
    let set = match selector {
        Selector::Set(id) => p.sets.iter().find(|s| s.id == *id).map_or_else(Vec::new, |s| crate::sets::members(p, s)),
        _ => vec![],
    };
    p.elements
        .iter()
        .filter(visible)
        .filter(|e| match selector {
            Selector::All => true,
            Selector::Category(c) => p.category_of(e) == *c,
            Selector::Elements(ids) => ids.contains(&e.id),
            Selector::Set(_) => set.contains(&e.id),
            Selector::Link(_) => false,
        })
        .map(|e| e.id)
        .collect()
}

/// 검사를 실행해 (a, b, 거리, 위치) 목록을 만든다. 문·창과 그 호스트 벽은 뺀다.
pub fn detect(p: &Project, test: &ClashTest) -> Vec<(u64, u64, f64, DVec3)> {
    let mut shapes: HashMap<u64, Vec<Solid>> = HashMap::new();
    for s in p.prisms() {
        shapes.entry(s.owner).or_default().extend(solids(&s));
    }
    // 추가 모델은 겉면 삼각형 하나하나를 얇은 조각으로 검사한다.
    // 같은 링크 안의 객체끼리는 검사하지 않는다.
    let mut model: HashMap<u64, u64> = HashMap::new();
    for u in p.underlays.iter().filter(|u| !u.mesh.is_empty()) {
        for (id, mesh) in link_parts(u) {
            model.insert(id, u.id);
            shapes.insert(id, mesh.iter().map(|t| Solid::new(t.to_vec(), vec![*t])).collect());
        }
    }
    let hosted = |a: u64, b: u64| p.element(a).is_some_and(|e| matches!(e.kind, Kind::Opening { host, .. } if host == b));
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    let second = targets(p, &test.b);
    for a in targets(p, &test.a) {
        for &b in &second {
            if a == b
                || hosted(a, b)
                || hosted(b, a)
                || model.get(&a).is_some_and(|m| model.get(&b) == Some(m))
                || !seen.insert((a.min(b), a.max(b)))
            {
                continue;
            }
            let (Some(x), Some(y)) = (shapes.get(&a), shapes.get(&b)) else { continue };
            if let Some((distance, at)) = compare(x, y, test.kind, test.tolerance) {
                out.push((a, b, distance, at));
            }
        }
    }
    out
}

/// 검사를 다시 실행하고 Navisworks처럼 상태를 갱신한다.
pub fn run(p: &Project, test: &mut ClashTest) {
    let found = detect(p, test);
    let mut old = std::mem::take(&mut test.results);
    let mut number = old.iter().filter_map(|r| r.name.strip_prefix("Clash")?.parse::<u32>().ok()).max().unwrap_or(0);
    for (a, b, distance, point) in found {
        let previous = old.iter().position(|r| (r.a.min(r.b), r.a.max(r.b)) == (a.min(b), a.max(b)));
        let result = match previous {
            Some(i) => {
                let mut r = old.remove(i);
                r.status = match r.status {
                    Status::New | Status::Active => Status::Active,
                    Status::Resolved => Status::New,
                    kept => kept,
                };
                (r.distance, r.point) = (distance, point);
                r
            }
            None => {
                number += 1;
                ClashResult {
                    name: format!("Clash{number}"),
                    a,
                    b,
                    status: Status::New,
                    comment: String::new(),
                    group: String::new(),
                    distance,
                    point,
                }
            }
        };
        test.results.push(result);
    }
    // 이번에 나오지 않은 결과는 해결로 남긴다.
    test.results.extend(old.into_iter().map(|r| ClashResult { status: Status::Resolved, ..r }));
}

/// 같은 객체가 걸린 결과를 묶는다. 결과가 많이 겹친 객체부터 묶고, 이미 묶인 결과는 그대로 둔다.
pub fn auto_group(results: &mut [ClashResult]) {
    let mut number = results.iter().filter_map(|r| r.group.strip_prefix("Group")?.parse::<u32>().ok()).max().unwrap_or(0);
    loop {
        let mut counts = std::collections::BTreeMap::new();
        for r in results.iter().filter(|r| r.group.is_empty()) {
            for id in [r.a, r.b] {
                *counts.entry(id).or_insert(0) += 1;
            }
        }
        // 개수가 같으면 번호가 작은 객체
        let Some((id, _)) = counts.into_iter().filter(|c| c.1 >= 2).max_by_key(|c| (c.1, std::cmp::Reverse(c.0))) else { return };
        number += 1;
        for r in results.iter_mut().filter(|r| r.group.is_empty() && (r.a == id || r.b == id)) {
            r.group = format!("Group{number}");
        }
    }
}

/// 결과에 표시할 객체 이름
pub fn label(p: &Project, id: u64) -> String {
    if let Some(u) = p.underlays.iter().find(|u| u.id == id) {
        return format!("{} [{id}]", u.name);
    }
    if let Some((u, o)) = p.link_object(id) {
        let name = if o.name.is_empty() { &o.class } else { &o.name };
        return format!("{} : {name} [{id}]", u.name);
    }
    p.element(id).and_then(|e| p.ty(e.type_id)).map_or_else(|| format!("[{id}]"), |t| format!("{} : {} [{id}]", t.category.label(), t.name))
}

fn html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn csv(s: &str) -> String {
    // 스프레드시트가 수식으로 읽지 않게 한다.
    let s = if s.starts_with(['=', '+', '-', '@']) { format!("'{s}") } else { s.to_string() };
    format!("\"{}\"", s.replace('"', "\"\""))
}

fn header() -> [&'static str; 9] {
    [
        tr("Test", "검사"),
        tr("Name", "이름"),
        tr("Status", "상태"),
        tr("Distance (mm)", "거리 (mm)"),
        tr("Item A", "객체 A"),
        tr("Item B", "객체 B"),
        "X",
        "Y / Z",
        tr("Comment", "메모"),
    ]
}

fn rows(p: &Project, tests: &[ClashTest]) -> Vec<[String; 9]> {
    tests
        .iter()
        .flat_map(|t| {
            t.results.iter().map(|r| {
                [
                    t.name.clone(),
                    r.name.clone(),
                    r.status.label().to_string(),
                    format!("{:.1}", r.distance),
                    label(p, r.a),
                    label(p, r.b),
                    format!("{:.0}", r.point.x),
                    format!("{:.0} / {:.0}", r.point.y, r.point.z),
                    r.comment.clone(),
                ]
            })
        })
        .collect()
}

pub fn report_csv(p: &Project, tests: &[ClashTest]) -> String {
    let line = |cells: Vec<String>| cells.join(",") + "\r\n";
    let mut out = String::from("\u{feff}");
    out.push_str(&line(header().iter().map(|h| csv(h)).collect()));
    for row in rows(p, tests) {
        // 숫자 열은 음수 부호를 그대로 둔다.
        out.push_str(&line(row.iter().enumerate().map(|(i, c)| if i == 3 || i == 6 || i == 7 { c.clone() } else { csv(c) }).collect()));
    }
    out
}

pub fn report_html(p: &Project, tests: &[ClashTest]) -> String {
    let cells = |tag: &str, row: &[String]| row.iter().map(|c| format!("<{tag}>{}</{tag}>", html(c))).collect::<String>();
    let head = cells("th", &header().map(String::from));
    let body: String = rows(p, tests).iter().map(|r| format!("<tr>{}</tr>\n", cells("td", r))).collect();
    format!(
        "<!doctype html>\n<meta charset=\"utf-8\">\n<title>Clash Report - {name}</title>\n<style>body{{font-family:sans-serif}}table{{border-collapse:collapse}}td,th{{border:1px solid #ccc;padding:4px 8px}}</style>\n<h1>{name}</h1>\n<table>\n<tr>{head}</tr>\n{body}</table>\n",
        name = html(&p.name)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec2;

    fn columns(at: &[f64]) -> (Project, Vec<u64>, f64) {
        let mut p = Project::new();
        p.ensure_types();
        let t = p.types_of(Category::Column).next().unwrap().id;
        let width = p.ty(t).unwrap().width;
        let level = p.levels[0].id;
        let ids =
            at.iter().map(|x| p.add(t, Kind::Column { level, offset: 0.0, position: DVec2::new(x * width, 0.0), angle: 0.0 })).collect();
        (p, ids, width)
    }

    fn test_of(kind: ClashType, tolerance: f64) -> ClashTest {
        let all = Selector::Category(Category::Column);
        ClashTest { a: all.clone(), b: all, kind, tolerance, ..ClashTest::new("t".into()) }
    }

    #[test]
    fn hard_clearance_and_duplicate() {
        let (p, ids, width) = columns(&[0.0, 0.5, 1.6, 1.6]);
        let found = detect(&p, &test_of(ClashType::Hard, TOUCH));
        assert_eq!(found.iter().map(|f| (f.0, f.1)).collect::<Vec<_>>(), vec![(ids[0], ids[1]), (ids[2], ids[3])]);
        assert!((found[0].2 + width / 2.0).abs() < 1e-6, "{}", found[0].2);
        // 1번과 2번 기둥은 0.1w 떨어져 있다.
        let near = detect(&p, &test_of(ClashType::Clearance, width * 0.2));
        let apart = near.iter().find(|f| (f.0, f.1) == (ids[1], ids[2])).unwrap();
        assert!((apart.2 - width * 0.1).abs() < 1e-6, "{}", apart.2);
        assert_eq!(detect(&p, &test_of(ClashType::Duplicate, 0.0)).len(), 1);
        assert!(detect(&p, &test_of(ClashType::Hard, width * 2.0)).is_empty());
    }

    #[test]
    fn results_sharing_an_object_are_grouped() {
        let result = |a, b| ClashResult {
            name: String::new(),
            a,
            b,
            status: Status::New,
            comment: String::new(),
            group: String::new(),
            distance: -1.0,
            point: DVec3::ZERO,
        };
        let mut results = vec![result(1, 2), result(1, 3), result(4, 5), result(1, 6)];
        auto_group(&mut results);
        assert_eq!(results.iter().map(|r| r.group.as_str()).collect::<Vec<_>>(), vec!["Group1", "Group1", "", "Group1"]);
        results.push(result(5, 7));
        auto_group(&mut results);
        assert_eq!(results.iter().map(|r| r.group.as_str()).collect::<Vec<_>>(), vec!["Group1", "Group1", "Group2", "Group1", "Group2"]);
    }

    #[test]
    fn appended_models_take_part_in_clashes() {
        let (mut p, ids, width) = columns(&[0.0]);
        let (other, _, _) = columns(&[0.5]);
        let mesh: Vec<[DVec3; 3]> =
            crate::link::from_gtl(&other, p.location, "other").unwrap().items.into_iter().flat_map(|i| i.mesh).collect();
        let level = p.levels[0].id;
        p.add_underlay(level, "other".into(), vec![], vec![]);
        let link = p.underlays.last_mut().map(|u| {
            u.mesh = mesh;
            u.id
        });
        let link = link.unwrap();
        let mut test = test_of(ClashType::Hard, TOUCH);
        test.b = Selector::Link(link);
        let found = detect(&p, &test);
        assert_eq!(found.iter().map(|f| (f.0, f.1)).collect::<Vec<_>>(), vec![(ids[0], link)]);
        p.transform(&ids, |q| q + DVec2::new(width * 9.0, 0.0));
        assert!(detect(&p, &test).is_empty());
    }

    #[test]
    fn linked_objects_clash_one_by_one() {
        let (mut p, ids, width) = columns(&[0.0]);
        let (other, _, _) = columns(&[0.5, 6.0]);
        let level = p.levels[0].id;
        let link = p.add_link(level, "o".into(), String::new(), crate::link::from_gtl(&other, p.location, "o").unwrap());
        let parts: Vec<u64> = p.underlays[0].objects.iter().map(|o| o.id).collect();
        let pairs = |p: &Project, t: &ClashTest| detect(p, t).iter().map(|f| (f.0, f.1)).collect::<Vec<_>>();
        let mut test = test_of(ClashType::Hard, TOUCH);
        test.b = Selector::Link(link);
        assert_eq!(pairs(&p, &test), vec![(ids[0], parts[0])]);
        assert!(label(&p, parts[0]).starts_with("o : "));
        // 직접 고른 링크 객체만 검사한다.
        test.b = Selector::Elements(vec![parts[1]]);
        assert!(pairs(&p, &test).is_empty());
        // 같은 링크 안에서는 겹쳐도 검사하지 않는다.
        p.transform(&ids, |q| q + DVec2::new(width * 20.0, 0.0));
        (test.a, test.b) = (Selector::Link(link), Selector::Link(link));
        assert!(pairs(&p, &test).is_empty());
    }

    #[test]
    fn rerun_keeps_review_and_marks_resolved() {
        let (mut p, ids, width) = columns(&[0.0, 0.5, 1.2]);
        let mut test = test_of(ClashType::Hard, TOUCH);
        run(&p, &mut test);
        assert_eq!(test.results.len(), 2);
        test.results[0].status = Status::Approved;
        test.results[0].comment = "ok".into();
        p.transform(&[ids[2]], |q| q + DVec2::new(width * 5.0, 0.0));
        run(&p, &mut test);
        assert_eq!((test.results[0].status, test.results[0].comment.as_str()), (Status::Approved, "ok"));
        assert_eq!(test.results[1].status, Status::Resolved);
        p.transform(&[ids[2]], |q| q - DVec2::new(width * 5.0, 0.0));
        run(&p, &mut test);
        assert_eq!((test.results[1].status, test.results[1].name.as_str()), (Status::New, "Clash2"));
        test.results[0].comment = "=<b>".into();
        assert!(report_csv(&p, std::slice::from_ref(&test)).contains("\"'=<b>\""));
        assert!(report_html(&p, std::slice::from_ref(&test)).contains("=&lt;b&gt;"));
    }

    #[test]
    fn sloped_faces_are_tested_exactly() {
        let square = |x0: f64, x1: f64| vec![DVec2::new(x0, 0.0), DVec2::new(x1, 0.0), DVec2::new(x1, 1000.0), DVec2::new(x0, 1000.0)];
        let mut wedge = Prism::new(1, Category::Roof, square(0.0, 1000.0), 0.0, 1000.0);
        wedge.top = Some(square(0.0, 100.0));
        let hits = |other: Prism| solids(&wedge).iter().any(|a| solids(&other).iter().any(|b| depth(a, b).is_some()));
        // 높이 800에서 빗면은 x=280까지다. 평면과 높이 범위는 겹치지만 부피는 겹치지 않는다.
        assert!(!hits(Prism::new(2, Category::Column, square(600.0, 900.0), 800.0, 900.0)));
        assert!(hits(Prism::new(2, Category::Column, square(100.0, 400.0), 800.0, 900.0)));
        assert!(!hits(Prism::new(2, Category::Column, square(1000.0, 1200.0), 0.0, 900.0)));
    }
}
