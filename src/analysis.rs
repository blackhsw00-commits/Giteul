//! 간섭 검토 (화면 코드와 분리).

use crate::model::*;
use glam::DVec2;
use std::collections::{BTreeSet, HashMap};

/// 이보다 얕게 겹치면 맞닿은 것으로 본다 (mm).
const TOUCH: f64 = 1.0;

/// 두 삼각형이 TOUCH보다 깊게 겹치는가 (분리축 검사).
fn overlap(a: &[DVec2; 3], b: &[DVec2; 3]) -> bool {
    [a, b].iter().all(|t| {
        (0..3).all(|i| {
            let Some(axis) = (t[(i + 1) % 3] - t[i]).perp().try_normalize() else { return true };
            let span = |v: &[DVec2; 3]| v.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p.dot(axis)), hi.max(p.dot(axis))));
            let ((a0, a1), (b0, b1)) = (span(a), span(b));
            a1.min(b1) - a0.max(b0) > TOUCH
        })
    })
}

/// 두 분류의 요소 중 부피가 겹치는 쌍. 문·창과 그 호스트 벽은 뺀다.
/// 윗면이 아랫면과 다른 입체는 두 면의 윤곽을 모두 검사하는 근사값이다.
pub fn clashes(p: &Project, first: Category, second: Category) -> Vec<(u64, u64)> {
    let mut shapes: HashMap<u64, Vec<(f64, f64, Vec<[DVec2; 3]>)>> = HashMap::new();
    for s in p.prisms() {
        let mut triangles = triangulate(&s.poly);
        if s.top.is_some() {
            triangles.extend(triangulate(s.top_poly()));
        }
        shapes.entry(s.owner).or_default().push((s.z0, s.z1, triangles));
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
            let hit = x.iter().any(|(z0, z1, s)| {
                y.iter().any(|(w0, w1, t)| z1.min(*w1) - z0.max(*w0) > TOUCH && s.iter().any(|u| t.iter().any(|v| overlap(u, v))))
            });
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
