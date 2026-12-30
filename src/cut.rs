//! 수직 각기둥의 평면 다각형에서 보이드 다각형을 뺀다.

use crate::model::{polygon_area, triangulate};
use crate::{tr, trf};
use glam::DVec2;

/// 남은 볼록 조각 하나
pub struct Piece {
    pub ring: Vec<DVec2>,
    /// 조각끼리 맞닿은 변 (그리지 않는다)
    pub seams: Vec<usize>,
    /// 세로 모서리 선을 그릴 꼭짓점
    pub posts: Vec<bool>,
}

/// 도형 크기에 비례하는 길이 허용오차(mm). 큰 좌표에서도 반올림 오차보다 크고, 작은 도형을 지우지 않는다.
fn tolerance(points: &[DVec2]) -> f64 {
    let lo = points.iter().fold(DVec2::INFINITY, |a, p| a.min(*p));
    let hi = points.iter().fold(DVec2::NEG_INFINITY, |a, p| a.max(*p));
    let far = points.iter().fold(0.0_f64, |a, p| a.max(p.abs().max_element()));
    ((hi - lo).max_element() * 1e-7).max(far * 1e-12).max(1e-9)
}

fn distance_to(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let t = ((p - a).dot(b - a) / (b - a).length_squared().max(1e-30)).clamp(0.0, 1.0);
    p.distance(a.lerp(b, t))
}

/// 두 선분이 끝점이 아닌 곳에서 엇갈리는지
fn crossing(a: DVec2, b: DVec2, c: DVec2, d: DVec2, tol: f64) -> Option<DVec2> {
    let side = |p: DVec2, q: DVec2, r: DVec2| (q - p).normalize_or_zero().perp_dot(r - p);
    let (s, t, u, v) = (side(a, b, c), side(a, b, d), side(c, d, a), side(c, d, b));
    let apart = |x: f64, y: f64| (x > tol && y < -tol) || (x < -tol && y > tol);
    (apart(s, t) && apart(u, v)).then(|| a.lerp(b, u / (u - v)))
}

/// 겹친 꼭짓점과 일직선 꼭짓점을 지우고, 넓이가 없거나 선이 엇갈리는 다각형은 거절한다.
/// 삼각 분할의 넓이가 다각형 넓이와 다르면 잘못된 분할로 보고 거절한다.
pub fn clean(ring: &[DVec2]) -> Result<Vec<DVec2>, String> {
    if ring.iter().any(|p| !p.is_finite()) {
        return Err(tr("The profile has invalid coordinates", "단면 좌표가 올바르지 않습니다").into());
    }
    let tol = tolerance(ring);
    let mut out: Vec<DVec2> = ring.to_vec();
    let mut i = 0;
    while out.len() >= 3 && i < out.len() {
        let n = out.len();
        let (a, p, b) = (out[(i + n - 1) % n], out[i], out[(i + 1) % n]);
        if p.distance(b) <= tol || distance_to(p, a, b) <= tol {
            out.remove(i);
            i = 0;
        } else {
            i += 1;
        }
    }
    let n = out.len();
    let too_small = || tr("The profile has no area", "단면에 넓이가 없습니다").to_string();
    if n < 3 {
        return Err(too_small());
    }
    for i in 0..n {
        for j in i + 2..n {
            if crossing(out[i], out[(i + 1) % n], out[j], out[(j + 1) % n], tol).is_some() {
                return Err(tr("The profile lines cross each other", "단면의 선이 서로 엇갈립니다").into());
            }
        }
    }
    let area = polygon_area(&out).abs();
    if area <= tol * tol {
        return Err(too_small());
    }
    let parts: f64 = triangulate(&out).iter().map(|t| polygon_area(t).abs()).sum();
    if (parts - area).abs() > area * 1e-6 {
        return Err(trf!("The profile cannot be triangulated ({} points)", "단면을 삼각형으로 나눌 수 없습니다 (점 {}개)", n));
    }
    Ok(counter_clockwise(out))
}

/// a->b의 왼쪽(sign 1) 또는 오른쪽(sign -1)만 남긴다.
fn half_plane(points: &[DVec2], a: DVec2, b: DVec2, sign: f64, tol: f64) -> Vec<DVec2> {
    let side = |p: DVec2| (b - a).normalize_or_zero().perp_dot(p - a) * sign;
    let mut out: Vec<DVec2> = Vec::new();
    for i in 0..points.len() {
        let (p, q) = (points[i], points[(i + 1) % points.len()]);
        let (s, t) = (side(p), side(q));
        if s >= -tol {
            out.push(p);
        }
        if (s > tol && t < -tol) || (s < -tol && t > tol) {
            out.push(p.lerp(q, s / (s - t)));
        }
    }
    out.dedup_by(|a, b| a.distance(*b) <= tol);
    if out.len() > 1 && out[0].distance(out[out.len() - 1]) <= tol {
        out.pop();
    }
    out
}

/// 폭이 허용오차보다 넓은 조각만 남긴다.
fn solid(points: &[DVec2], tol: f64) -> bool {
    let longest = (0..points.len()).fold(0.0_f64, |m, i| m.max(points[i].distance(points[(i + 1) % points.len()])));
    points.len() >= 3 && polygon_area(points).abs() > longest * tol
}

fn counter_clockwise(mut ring: Vec<DVec2>) -> Vec<DVec2> {
    if polygon_area(&ring) < 0.0 {
        ring.reverse();
    }
    ring
}

/// subject에서 holes를 뺀다. 입력이나 결과가 올바르지 않으면 형상을 만들지 않고 사유를 돌려준다.
pub fn difference(subject: &[DVec2], holes: &[Vec<DVec2>]) -> Result<Vec<Piece>, String> {
    let subject = clean(subject)?;
    let holes = holes.iter().map(|h| clean(h)).collect::<Result<Vec<_>, _>>()?;
    let tol = tolerance(&subject);
    let mut pieces: Vec<Vec<DVec2>> = triangulate(&subject).into_iter().map(|t| counter_clockwise(t.to_vec())).collect();
    for hole in &holes {
        for t in triangulate(hole) {
            let t = counter_clockwise(t.to_vec());
            let mut next = Vec::new();
            for mut rest in pieces {
                // 겹치지 않는 조각은 더 나누지 않는다.
                let mut overlap = rest.clone();
                for i in 0..3 {
                    overlap = half_plane(&overlap, t[i], t[(i + 1) % 3], 1.0, tol);
                }
                if !solid(&overlap, tol) {
                    next.push(rest);
                    continue;
                }
                for i in 0..3 {
                    let (a, b) = (t[i], t[(i + 1) % 3]);
                    let outside = half_plane(&rest, a, b, -1.0, tol);
                    if solid(&outside, tol) {
                        next.push(outside);
                    }
                    rest = half_plane(&rest, a, b, 1.0, tol);
                }
            }
            pieces = next;
        }
    }
    let area = polygon_area(&subject);
    let left: f64 = pieces.iter().map(|p| polygon_area(p)).sum();
    let removable: f64 = holes.iter().map(|h| polygon_area(h)).sum();
    if left > area * (1.0 + 1e-6) || left < area - removable - area * 1e-6 {
        return Err(tr("The void could not be cut accurately", "보이드를 정확하게 자를 수 없습니다").into());
    }
    let rings: Vec<&Vec<DVec2>> = std::iter::once(&subject).chain(&holes).collect();
    let on_boundary = |p: DVec2| {
        rings.iter().any(|r| {
            (0..r.len()).any(|i| {
                let (a, b) = (r[i], r[(i + 1) % r.len()]);
                distance_to(p, a, b) <= tol * 10.0
            })
        })
    };
    // 원 모양의 촘촘한 꼭짓점에는 세로선을 긋지 않고, 30도 넘게 꺾이는 곳만 긋는다.
    let corner = |p: DVec2| {
        rings.iter().any(|r| {
            (0..r.len()).any(|i| {
                let n = r.len();
                let (before, after) = (r[i] - r[(i + n - 1) % n], r[(i + 1) % n] - r[i]);
                r[i].distance(p) <= tol * 10.0 && before.angle_to(after).abs() > 0.5
            })
        })
    };
    // 보이드가 경계나 다른 보이드와 만나는 곳에도 세로선을 긋는다.
    let mut meets = Vec::new();
    for (k, r) in rings.iter().enumerate() {
        for q in &rings[k + 1..] {
            for i in 0..r.len() {
                for j in 0..q.len() {
                    let (a, b) = (r[i], r[(i + 1) % r.len()]);
                    meets.extend(crossing(a, b, q[j], q[(j + 1) % q.len()], tol));
                }
            }
        }
    }
    Ok(pieces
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
                    .filter(|&(t, p)| t * length > tol && (1.0 - t) * length > tol && p.distance(a.lerp(b, t)) <= tol * 10.0)
                    .collect();
                on.sort_by(|a, b| a.0.total_cmp(&b.0));
                on.dedup_by(|a, b| a.1.distance(b.1) <= tol);
                split.push(a);
                split.extend(on.into_iter().map(|x| x.1));
            }
            let ring = split;
            let n = ring.len();
            let seams = (0..n).filter(|&i| !on_boundary(ring[i].lerp(ring[(i + 1) % n], 0.5))).collect();
            let posts = ring.iter().map(|p| corner(*p) || meets.iter().any(|m| m.distance(*p) <= tol * 10.0)).collect();
            Piece { ring, seams, posts }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<DVec2> {
        vec![DVec2::new(x0, y0), DVec2::new(x1, y0), DVec2::new(x1, y1), DVec2::new(x0, y1)]
    }
    fn square(lo: f64, hi: f64) -> Vec<DVec2> {
        rect(lo, lo, hi, hi)
    }
    fn circle(center: f64, radius: f64) -> Vec<DVec2> {
        (0..32).map(|i| DVec2::splat(center) + DVec2::from_angle(i as f64 / 32.0 * std::f64::consts::TAU) * radius).collect()
    }
    fn left(subject: &[DVec2], holes: &[Vec<DVec2>]) -> f64 {
        difference(subject, holes).unwrap().iter().map(|p| polygon_area(&p.ring)).sum()
    }
    fn near(a: f64, b: f64) {
        assert!((a - b).abs() <= b.abs() * 1e-9 + 1e-9, "{a} {b}");
    }

    #[test]
    fn hole_area_is_removed_and_seams_are_hidden() {
        let pieces = difference(&square(0.0, 100.0), &[square(25.0, 75.0)]).unwrap();
        assert!(pieces.iter().any(|p| !p.seams.is_empty()));
        near(left(&square(0.0, 100.0), &[square(25.0, 75.0)]), 7500.0);
        let hole = circle(50.0, 20.0);
        let round = difference(&square(0.0, 100.0), std::slice::from_ref(&hole)).unwrap();
        near(left(&square(0.0, 100.0), std::slice::from_ref(&hole)), 10000.0 - polygon_area(&hole));
        // 구멍 둘레는 빠짐없이 그린다.
        let drawn: f64 = round
            .iter()
            .flat_map(|p| {
                let n = p.ring.len();
                (0..n).filter(|i| !p.seams.contains(i)).map(move |i| p.ring[i].distance(p.ring[(i + 1) % n]))
            })
            .sum();
        let around: f64 = (0..hole.len()).map(|i| hole[i].distance(hole[(i + 1) % hole.len()])).sum();
        near(drawn, 400.0 + around);
        // 바깥 사각형의 네 모서리에만 세로선이 있다.
        let posts = round.iter().flat_map(|p| p.ring.iter().zip(&p.posts).filter(|x| *x.1).map(|x| *x.0));
        assert!(posts.into_iter().all(|p| (p.x == 0.0 || p.x == 100.0) && (p.y == 0.0 || p.y == 100.0)));
    }

    #[test]
    fn overlapping_separate_and_edge_voids() {
        let s = square(0.0, 100.0);
        near(left(&s, &[square(200.0, 300.0)]), 10000.0);
        near(left(&s, &[square(10.0, 50.0), square(30.0, 70.0)]), 10000.0 - 1600.0 - 1600.0 + 400.0);
        near(left(&s, &[square(10.0, 30.0), square(60.0, 80.0)]), 10000.0 - 800.0);
        near(left(&s, &[square(10.0, 30.0), square(10.0, 30.0)]), 10000.0 - 400.0);
        near(left(&s, &[rect(80.0, 20.0, 130.0, 40.0)]), 10000.0 - 400.0);
        near(left(&s, &[rect(0.0, 0.0, 100.0, 40.0)]), 6000.0);
        near(left(&s, &[square(-10.0, 110.0)]), 0.0);
        // 경계를 걸친 보이드가 만나는 점에는 세로선이 있다.
        let pieces = difference(&s, &[rect(80.0, 20.0, 130.0, 40.0)]).unwrap();
        for y in [20.0, 40.0] {
            let at = DVec2::new(100.0, y);
            assert!(pieces.iter().any(|p| p.ring.iter().zip(&p.posts).any(|(q, post)| *post && q.distance(at) < 1e-6)));
        }
        // 가운데를 완전히 가로지르면 두 덩어리가 된다.
        near(left(&s, &[rect(40.0, -10.0, 60.0, 110.0)]), 8000.0);
    }

    #[test]
    fn concave_convex_and_round_sections() {
        let l = vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(100.0, 0.0),
            DVec2::new(100.0, 40.0),
            DVec2::new(40.0, 40.0),
            DVec2::new(40.0, 100.0),
            DVec2::new(0.0, 100.0),
        ];
        near(left(&l, &[]), 6400.0);
        near(left(&l, &[square(50.0, 90.0)]), 6400.0);
        near(left(&l, &[square(20.0, 60.0)]), 6400.0 - 1200.0);
        near(left(&square(-10.0, 110.0), std::slice::from_ref(&l)), 14400.0 - 6400.0);
        let disc = circle(0.0, 50.0);
        near(left(&disc, &[square(-10.0, 10.0)]), polygon_area(&disc) - 400.0);
    }

    #[test]
    fn tiny_huge_and_dirty_inputs() {
        // 중복 점, 일직선 점, 시계 방향
        let mut dirty = square(0.0, 100.0);
        dirty.insert(1, DVec2::new(0.0, 0.0));
        dirty.insert(2, DVec2::new(50.0, 0.0));
        dirty.push(DVec2::new(1e-10, 1e-10));
        dirty.reverse();
        assert_eq!(clean(&dirty).unwrap().len(), 4);
        near(left(&dirty, &[square(25.0, 75.0)]), 7500.0);
        // 거의 일치하는 경계는 얇은 조각을 남기지 않는다.
        near(left(&square(0.0, 1000.0), &[rect(500.0, -1.0, 1000.0 - 1e-9, 1001.0)]), 500_000.0);
        for scale in [1e-3, 1.0, 1e4] {
            let v = |p: Vec<DVec2>| p.into_iter().map(|p| p * scale).collect::<Vec<_>>();
            near(left(&v(square(0.0, 100.0)), &[v(square(25.0, 75.0))]), 7500.0 * scale * scale);
        }
        let far = |p: Vec<DVec2>| p.into_iter().map(|p| p + DVec2::splat(1e7)).collect::<Vec<_>>();
        assert!((left(&far(square(0.0, 100.0)), &[far(square(25.0, 75.0))]) - 7500.0).abs() < 1e-2);
    }

    #[test]
    fn invalid_profiles_are_rejected() {
        let bowtie = vec![DVec2::ZERO, DVec2::new(100.0, 100.0), DVec2::new(100.0, 0.0), DVec2::new(0.0, 100.0)];
        let line = vec![DVec2::ZERO, DVec2::new(50.0, 0.0), DVec2::new(100.0, 0.0)];
        let nan = vec![DVec2::ZERO, DVec2::new(f64::NAN, 0.0), DVec2::new(1.0, 1.0)];
        for bad in [&bowtie, &line, &nan] {
            assert!(clean(bad).is_err());
            assert!(difference(bad, &[]).is_err());
            assert!(difference(&square(0.0, 100.0), std::slice::from_ref(bad)).is_err());
        }
    }
}
