//! 간섭 검토 (화면 코드와 분리).

use crate::model::*;
use glam::DVec3;
use std::collections::{BTreeSet, HashMap};

/// 이보다 얕게 겹치면 맞닿은 것으로 본다 (mm).
const TOUCH: f64 = 1.0;

type Tet = [DVec3; 4];

/// 프리즘을 사면체로 나눈다. 경사·박공·기울임처럼 위아래 면이 다른 입체도 그대로 다룬다.
fn tets(s: &Prism) -> Vec<Tet> {
    let top = s.top_poly();
    let low: Vec<DVec3> = s.poly.iter().map(|p| p.extend(s.z0 + s.lift(*p))).collect();
    let high: Vec<DVec3> = top.iter().map(|p| p.extend(s.z1 + s.lift(*p))).collect();
    let mut out = Vec::new();
    for t in triangulate(&s.poly) {
        let mut i = t.map(|corner| s.poly.iter().position(|p| *p == corner).unwrap_or(0));
        // 번호 순으로 나누면 이웃 삼각형과 옆면의 대각선이 같아진다.
        i.sort_unstable();
        let [a, b, c] = i;
        out.push([low[a], low[b], low[c], high[a]]);
        out.push([low[b], low[c], high[a], high[b]]);
        out.push([low[c], high[a], high[b], high[c]]);
    }
    out
}

/// 두 사면체가 TOUCH보다 깊게 겹치는가 (분리축 검사).
fn overlap(a: &Tet, b: &Tet) -> bool {
    const FACES: [[usize; 3]; 4] = [[0, 1, 2], [0, 1, 3], [0, 2, 3], [1, 2, 3]];
    const EDGES: [[usize; 2]; 6] = [[0, 1], [0, 2], [0, 3], [1, 2], [1, 3], [2, 3]];
    let separates = |axis: DVec3| {
        let Some(axis) = axis.try_normalize() else { return false };
        let span = |t: &Tet| t.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p.dot(axis)), hi.max(p.dot(axis))));
        let ((a0, a1), (b0, b1)) = (span(a), span(b));
        a1.min(b1) - a0.max(b0) <= TOUCH
    };
    let faces = |t: &Tet| FACES.map(|[i, j, k]| (t[j] - t[i]).cross(t[k] - t[i]));
    let edges = |t: &Tet| EDGES.map(|[i, j]| t[j] - t[i]);
    if faces(a).into_iter().chain(faces(b)).any(separates) {
        return false;
    }
    let other = edges(b);
    !edges(a).iter().any(|u| other.iter().any(|v| separates(u.cross(*v))))
}

fn bounds(tets: &[Tet]) -> (DVec3, DVec3) {
    tets.iter().flatten().fold((DVec3::MAX, DVec3::MIN), |(lo, hi), p| (lo.min(*p), hi.max(*p)))
}

fn boxes_meet(a: (DVec3, DVec3), b: (DVec3, DVec3)) -> bool {
    (a.1.min(b.1) - a.0.max(b.0)).min_element() > TOUCH
}

/// 두 분류의 요소 중 부피가 겹치는 쌍. 문·창과 그 호스트 벽은 뺀다.
pub fn clashes(p: &Project, first: Category, second: Category) -> Vec<(u64, u64)> {
    let mut shapes: HashMap<u64, Vec<((DVec3, DVec3), Vec<Tet>)>> = HashMap::new();
    for s in p.prisms() {
        let parts = tets(&s);
        shapes.entry(s.owner).or_default().push((bounds(&parts), parts));
    }
    let of = |c: Category| p.elements.iter().filter(move |e| p.category_of(e) == c && !p.hidden_categories.contains(&c)).map(|e| e.id);
    let hosted = |a: u64, b: u64| p.element(a).is_some_and(|e| matches!(e.kind, Kind::Opening { host, .. } if host == b));
    let mut found = BTreeSet::new();
    for a in of(first) {
        for b in of(second) {
            if a == b || hosted(a, b) || hosted(b, a) || found.contains(&(b, a)) {
                continue;
            }
            let (Some(x), Some(y)) = (shapes.get(&a), shapes.get(&b)) else { continue };
            let hit = x.iter().any(|(m, s)| y.iter().any(|(n, t)| boxes_meet(*m, *n) && s.iter().any(|u| t.iter().any(|v| overlap(u, v)))));
            if hit {
                found.insert((a, b));
            }
        }
    }
    found.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec2;

    #[test]
    fn sloped_faces_are_tested_exactly() {
        let square = |x0: f64, x1: f64| vec![DVec2::new(x0, 0.0), DVec2::new(x1, 0.0), DVec2::new(x1, 1000.0), DVec2::new(x0, 1000.0)];
        let mut wedge = Prism::new(1, Category::Roof, square(0.0, 1000.0), 0.0, 1000.0);
        wedge.top = Some(square(0.0, 100.0));
        let hits = |other: Prism| tets(&wedge).iter().any(|a| tets(&other).iter().any(|b| overlap(a, b)));
        // 높이 800에서 빗면은 x=280까지다. 평면과 높이 범위는 겹치지만 부피는 겹치지 않는다.
        assert!(!hits(Prism::new(2, Category::Column, square(600.0, 900.0), 800.0, 900.0)));
        assert!(hits(Prism::new(2, Category::Column, square(100.0, 400.0), 800.0, 900.0)));
        assert!(!hits(Prism::new(2, Category::Column, square(1000.0, 1200.0), 0.0, 900.0)));
    }

    #[test]
    fn columns_clash_only_when_volumes_overlap() {
        let mut p = Project::new();
        p.ensure_types();
        let t = p.types_of(Category::Column).next().unwrap().id;
        let width = p.ty(t).unwrap().width;
        let level = p.levels[0].id;
        let mut column = |x: f64| p.add(t, Kind::Column { level, offset: 0.0, position: DVec2::new(x, 0.0), angle: 0.0 });
        let (a, b, _touching) = (column(0.0), column(width / 2.0), column(width * 1.5));
        assert_eq!(clashes(&p, Category::Column, Category::Column), vec![(a, b)]);
    }
}
