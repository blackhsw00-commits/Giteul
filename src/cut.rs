//! 수직 각기둥의 평면 다각형에서 보이드 다각형을 뺀다.

use crate::model::{polygon_area, triangulate};
use glam::DVec2;

/// 남은 볼록 조각 하나
pub struct Piece {
    pub ring: Vec<DVec2>,
    /// 조각끼리 맞닿은 변 (그리지 않는다)
    pub seams: Vec<usize>,
    /// 세로 모서리 선을 그릴 꼭짓점
    pub posts: Vec<bool>,
}

/// a->b의 왼쪽(sign 1) 또는 오른쪽(sign -1)만 남긴다.
fn half_plane(points: &[DVec2], a: DVec2, b: DVec2, sign: f64) -> Vec<DVec2> {
    let side = |p: DVec2| (b - a).normalize_or_zero().perp_dot(p - a) * sign;
    let mut out: Vec<DVec2> = Vec::new();
    for i in 0..points.len() {
        let (p, q) = (points[i], points[(i + 1) % points.len()]);
        let (s, t) = (side(p), side(q));
        if s >= -1e-7 {
            out.push(p);
        }
        if (s > 1e-7 && t < -1e-7) || (s < -1e-7 && t > 1e-7) {
            out.push(p.lerp(q, s / (s - t)));
        }
    }
    out.dedup_by(|a, b| a.distance(*b) < 1e-6);
    if out.len() > 1 && out[0].distance(out[out.len() - 1]) < 1e-6 {
        out.pop();
    }
    out
}

fn solid(points: &[DVec2]) -> bool {
    points.len() >= 3 && polygon_area(points).abs() > 1e-3
}

fn counter_clockwise(mut ring: Vec<DVec2>) -> Vec<DVec2> {
    if polygon_area(&ring) < 0.0 {
        ring.reverse();
    }
    ring
}

pub fn difference(subject: &[DVec2], holes: &[Vec<DVec2>]) -> Vec<Piece> {
    let mut pieces: Vec<Vec<DVec2>> = triangulate(subject).into_iter().map(|t| counter_clockwise(t.to_vec())).collect();
    for hole in holes {
        for t in triangulate(hole) {
            let t = counter_clockwise(t.to_vec());
            let mut next = Vec::new();
            for mut rest in pieces {
                // 겹치지 않는 조각은 더 나누지 않는다.
                let mut overlap = rest.clone();
                for i in 0..3 {
                    overlap = half_plane(&overlap, t[i], t[(i + 1) % 3], 1.0);
                }
                if !solid(&overlap) {
                    next.push(rest);
                    continue;
                }
                for i in 0..3 {
                    let (a, b) = (t[i], t[(i + 1) % 3]);
                    let outside = half_plane(&rest, a, b, -1.0);
                    if solid(&outside) {
                        next.push(outside);
                    }
                    rest = half_plane(&rest, a, b, 1.0);
                }
            }
            pieces = next;
        }
    }
    let rings: Vec<&[DVec2]> = std::iter::once(subject).chain(holes.iter().map(Vec::as_slice)).collect();
    let on_boundary = |p: DVec2| {
        rings.iter().any(|r| {
            (0..r.len()).any(|i| {
                let (a, b) = (r[i], r[(i + 1) % r.len()]);
                let along = ((p - a).dot(b - a) / (b - a).length_squared().max(1e-12)).clamp(0.0, 1.0);
                p.distance(a.lerp(b, along)) < 0.01
            })
        })
    };
    // 원 모양의 촘촘한 꼭짓점에는 세로선을 긋지 않고, 30도 넘게 꺾이는 곳만 긋는다.
    let corner = |p: DVec2| {
        rings.iter().any(|r| {
            (0..r.len()).any(|i| {
                let n = r.len();
                let (before, after) = (r[i] - r[(i + n - 1) % n], r[(i + 1) % n] - r[i]);
                r[i].distance(p) < 0.01 && before.angle_to(after).abs() > 0.5
            })
        })
    };
    pieces
        .into_iter()
        .map(|ring| {
            // 경계선과 이음선이 한 변에 섞이지 않도록 경계의 꼭짓점에서 변을 나눈다.
            let mut split = Vec::new();
            for i in 0..ring.len() {
                let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
                let length = a.distance(b).max(1e-9);
                let mut on: Vec<(f64, DVec2)> = rings
                    .iter()
                    .flat_map(|r| r.iter())
                    .map(|&p| ((p - a).dot(b - a) / (length * length), p))
                    .filter(|&(t, p)| t * length > 0.01 && (1.0 - t) * length > 0.01 && p.distance(a.lerp(b, t)) < 0.01)
                    .collect();
                on.sort_by(|a, b| a.0.total_cmp(&b.0));
                on.dedup_by(|a, b| a.1.distance(b.1) < 0.01);
                split.push(a);
                split.extend(on.into_iter().map(|x| x.1));
            }
            let ring = split;
            let n = ring.len();
            let seams = (0..n).filter(|&i| !on_boundary(ring[i].lerp(ring[(i + 1) % n], 0.5))).collect();
            let posts = ring.iter().map(|p| corner(*p)).collect();
            Piece { ring, seams, posts }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(lo: f64, hi: f64) -> Vec<DVec2> {
        vec![DVec2::new(lo, lo), DVec2::new(hi, lo), DVec2::new(hi, hi), DVec2::new(lo, hi)]
    }

    #[test]
    fn hole_area_is_removed_and_seams_are_hidden() {
        let area = |p: &[Piece]| p.iter().map(|p| polygon_area(&p.ring)).sum::<f64>();
        let pieces = difference(&square(0.0, 100.0), &[square(25.0, 75.0)]);
        assert!((area(&pieces) - 7500.0).abs() < 1e-6);
        assert!(pieces.iter().any(|p| !p.seams.is_empty()));
        let circle: Vec<DVec2> =
            (0..32).map(|i| DVec2::splat(50.0) + DVec2::from_angle(i as f64 / 32.0 * std::f64::consts::TAU) * 20.0).collect();
        let round = difference(&square(0.0, 100.0), std::slice::from_ref(&circle));
        assert!((area(&round) - (10000.0 - polygon_area(&circle))).abs() < 1e-6);
        // 구멍 둘레는 빠짐없이 그린다.
        let drawn: f64 = round
            .iter()
            .flat_map(|p| {
                let n = p.ring.len();
                (0..n).filter(|i| !p.seams.contains(i)).map(move |i| p.ring[i].distance(p.ring[(i + 1) % n]))
            })
            .sum();
        let around: f64 = (0..circle.len()).map(|i| circle[i].distance(circle[(i + 1) % circle.len()])).sum();
        assert!((drawn - 400.0 - around).abs() < 0.5, "{drawn} {around}");
        // 바깥 사각형의 네 모서리에만 세로선이 있다.
        let posts: Vec<DVec2> = round.iter().flat_map(|p| p.ring.iter().zip(&p.posts).filter(|x| *x.1).map(|x| *x.0)).collect();
        assert!(posts.iter().all(|p| (p.x == 0.0 || p.x == 100.0) && (p.y == 0.0 || p.y == 100.0)));
        // 겹치지 않는 보이드는 영향이 없다.
        assert!((area(&difference(&square(0.0, 100.0), &[square(200.0, 300.0)])) - 10000.0).abs() < 1e-6);
    }
}
