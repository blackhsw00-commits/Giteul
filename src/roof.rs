//! 경사 지붕. 볼록한 경계의 변마다 경사 여부를 정하고, 변이 안쪽으로 이동하며 만드는 면을 입체로 쌓는다.

use crate::model::polygon_area;
use glam::DVec2;

/// 아래 다각형, 위 다각형, 아래 높이, 위 높이 (높이는 처마 기준)
pub type Slab = (Vec<DVec2>, Vec<DVec2>, f64, f64);

#[derive(Clone, Copy)]
struct Edge {
    normal: DVec2,
    offset: f64,
    speed: f64,
}

fn meet(a: &Edge, b: &Edge, t: f64) -> Option<DVec2> {
    let det = a.normal.perp_dot(b.normal);
    if det.abs() < 1e-9 {
        return None;
    }
    let (p, q) = (a.offset + a.speed * t, b.offset + b.speed * t);
    Some(DVec2::new(p * b.normal.y - q * a.normal.y, a.normal.x * q - b.normal.x * p) / det)
}

fn vertices(edges: &[Edge], t: f64) -> Option<Vec<DVec2>> {
    let n = edges.len();
    (0..n).map(|i| meet(&edges[(i + n - 1) % n], &edges[i], t)).collect()
}

/// `gables`는 경사를 두지 않는 변의 번호(points[i]에서 다음 점까지). 볼록하지 않거나 닫히지 않으면 None.
pub fn sloped(points: &[DVec2], degrees: f64, gables: &[usize]) -> Option<Vec<Slab>> {
    let n = points.len();
    if n < 3 || !(1.0..=75.0).contains(&degrees) {
        return None;
    }
    let ccw = polygon_area(points) > 0.0;
    let mut edges = Vec::new();
    for k in 0..n {
        // 반시계 방향으로 돌면서 원래 변 번호를 유지한다.
        let (from, to, original) = if ccw {
            (points[k], points[(k + 1) % n], k)
        } else {
            (points[n - 1 - k], points[(2 * n - 2 - k) % n], (2 * n - 2 - k) % n)
        };
        let next = if ccw { points[(k + 2) % n] } else { points[(2 * n - 3 - k) % n] };
        let dir = (to - from).normalize_or_zero();
        let turn = dir.perp_dot((next - to).normalize_or_zero());
        if turn < -1e-6 {
            return None;
        }
        // 일직선으로 이어진 변은 앞의 것 하나로 합친다.
        let normal = dir.perp();
        if edges.last().is_some_and(|e: &Edge| e.normal.perp_dot(normal).abs() < 1e-6) {
            continue;
        }
        edges.push(Edge { normal, offset: normal.dot(from), speed: if gables.contains(&original) { 0.0 } else { 1.0 } });
    }
    if edges.len() > 1 && edges[0].normal.perp_dot(edges[edges.len() - 1].normal).abs() < 1e-6 {
        edges.pop();
    }

    let rise = degrees.to_radians().tan();
    let mut t = 0.0;
    let mut slabs = Vec::new();
    while edges.len() >= 3 {
        let now = vertices(&edges, t)?;
        let later = vertices(&edges, t + 1.0)?;
        let m = edges.len();
        let lengths: Vec<(f64, f64)> = (0..m).map(|i| {
            let j = (i + 1) % m;
            let along = -edges[i].normal.perp();
            let length = (now[j] - now[i]).dot(along);
            (length, (later[j] - later[i]).dot(along) - length)
        }).collect();
        // 가장 먼저 길이가 0이 되는 변
        let step = lengths.iter().filter(|(_, v)| *v < -1e-9).map(|(l, v)| l / -v).filter(|s| *s > 1e-6).fold(f64::INFINITY, f64::min);
        if !step.is_finite() {
            return None;
        }
        let top = vertices(&edges, t + step)?;
        slabs.push((now, top.clone(), t * rise, (t + step) * rise));
        t += step;
        edges = (0..m).filter(|&i| top[i].distance(top[(i + 1) % m]) > 0.5).map(|i| edges[i]).collect();
        if polygon_area(&top).abs() < 1.0 {
            break;
        }
    }
    (!slabs.is_empty()).then_some(slabs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect() -> Vec<DVec2> {
        vec![DVec2::new(0.0, 0.0), DVec2::new(8000.0, 0.0), DVec2::new(8000.0, 6000.0), DVec2::new(0.0, 6000.0)]
    }

    #[test]
    fn hip_roof_has_a_ridge() {
        let slabs = sloped(&rect(), 45.0, &[]).unwrap();
        let (_, top, _, height) = slabs.last().unwrap();
        assert!((height - 3000.0).abs() < 1e-6);
        assert!(polygon_area(top).abs() < 1.0);
    }

    #[test]
    fn gable_roof_keeps_the_ends_vertical() {
        for points in [rect(), rect().into_iter().rev().collect()] {
            // 짧은 변 두 개를 박공으로 둔다.
            let gables: Vec<usize> = (0..4).filter(|&i| (points[i].x - points[(i + 1) % 4].x).abs() < 1.0).collect();
            let slabs = sloped(&points, 45.0, &gables).unwrap();
            let (_, top, _, height) = &slabs[0];
            assert!((height - 3000.0).abs() < 1e-6);
            assert!(top.iter().any(|p| p.x.abs() < 1e-6) && top.iter().any(|p| (p.x - 8000.0).abs() < 1e-6));
        }
    }

    #[test]
    fn concave_boundary_is_rejected() {
        let l = [(0.0, 0.0), (8000.0, 0.0), (8000.0, 3000.0), (3000.0, 3000.0), (3000.0, 6000.0), (0.0, 6000.0)].map(|(x, y)| DVec2::new(x, y));
        assert!(sloped(&l, 30.0, &[]).is_none());
    }
}
