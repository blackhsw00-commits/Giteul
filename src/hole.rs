//! 바닥의 직사각형 개구부

use crate::i18n::tr;
use crate::model::*;
use glam::DVec2;

/// 다각형에서 `keep(p) >= 0`인 쪽만 남긴다.
fn clip(poly: &[DVec2], keep: impl Fn(DVec2) -> f64) -> Vec<DVec2> {
    let mut out: Vec<DVec2> = Vec::new();
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let (da, db) = (keep(a), keep(b));
        if da >= 0.0 {
            out.push(a);
        }
        if (da > 0.0 && db < 0.0) || (da < 0.0 && db > 0.0) {
            out.push(a + (b - a) * (da / (da - db)));
        }
    }
    out.dedup_by(|a, b| a.distance(*b) < 0.5);
    out
}

/// 직사각형을 뺀 나머지를 네 조각 이하로 나눈다.
pub fn subtract(poly: &[DVec2], min: DVec2, max: DVec2) -> Vec<Vec<DVec2>> {
    let left = clip(poly, |p| min.x - p.x);
    let right = clip(poly, |p| p.x - max.x);
    let middle = clip(&clip(poly, |p| p.x - min.x), |p| max.x - p.x);
    let below = clip(&middle, |p| min.y - p.y);
    let above = clip(&middle, |p| p.y - max.y);
    [left, right, below, above].into_iter().filter(|p| p.len() >= 3 && polygon_area(p).abs() > 100.0).collect()
}

impl Project {
    /// 개구부를 뺀 바닥의 실제 외곽선. 겹친 개구부 안쪽과 바닥 밖의 선은 뺀다.
    pub fn floor_outline(&self, floor: u64, points: &[DVec2]) -> Vec<[DVec2; 2]> {
        let holes: Vec<(DVec2, DVec2)> = self.holes_of(floor).map(|h| (h.min, h.max)).collect();
        let ring = |p: &[DVec2]| (0..p.len()).map(|i| (p[i], p[(i + 1) % p.len()])).collect::<Vec<_>>();
        let mut edges = ring(points);
        for &(lo, hi) in &holes {
            edges.extend(ring(&[lo, DVec2::new(hi.x, lo.y), hi, DVec2::new(lo.x, hi.y)]));
        }
        let remaining = |q: DVec2| point_in_polygon(q, points) && !holes.iter().any(|(lo, hi)| q.cmpgt(*lo).all() && q.cmplt(*hi).all());
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for &(a, b) in &edges {
            let d = b - a;
            let length = d.length();
            if length < 0.5 {
                continue;
            }
            // 다른 선과 만나는 곳에서 잘게 나눈다.
            let mut cuts = vec![0.0, 1.0];
            for &(c, e) in &edges {
                let other = e - c;
                let det = d.perp_dot(other);
                if det.abs() > 1e-6 * length * other.length() {
                    let (t, u) = ((c - a).perp_dot(other) / det, (c - a).perp_dot(d) / det);
                    if (-1e-9..=1.0 + 1e-9).contains(&u) {
                        cuts.push(t);
                    }
                } else if (c - a).perp_dot(d).abs() / length < 0.5 {
                    cuts.extend([c, e].map(|p| (p - a).dot(d) / (length * length)));
                }
            }
            cuts.retain(|t| (0.0..=1.0).contains(t));
            cuts.sort_by(f64::total_cmp);
            cuts.dedup_by(|x, y| (*x - *y) * length < 0.5);
            let side = d.perp() / length;
            for w in cuts.windows(2) {
                let (from, to) = (a + d * w[0], a + d * w[1]);
                let middle = from.lerp(to, 0.5);
                let key = |p: DVec2| (p.x.round() as i64, p.y.round() as i64);
                let pair = (key(from).min(key(to)), key(from).max(key(to)));
                if remaining(middle + side) != remaining(middle - side) && seen.insert(pair) {
                    out.push([from, to]);
                }
            }
        }
        out
    }

    pub fn holes_of(&self, floor: u64) -> impl Iterator<Item = &Hole> {
        self.holes.iter().filter(move |h| h.floor == floor)
    }

    /// 개구부를 뺀 바닥 조각
    pub fn floor_pieces(&self, floor: u64, points: &[DVec2]) -> Vec<Vec<DVec2>> {
        self.holes_of(floor).fold(vec![points.to_vec()], |pieces, h| pieces.iter().flat_map(|p| subtract(p, h.min, h.max)).collect())
    }

    /// 두 모서리로 개구부를 만든다. 네 귀퉁이가 모두 같은 바닥 안이어야 한다.
    pub fn add_hole(&mut self, level: u64, a: DVec2, b: DVec2) -> Result<u64, String> {
        let (min, max) = (a.min(b), a.max(b));
        if (max - min).min_element() < 100.0 {
            return Err(tr("The opening is too small", "개구부가 너무 작습니다").into());
        }
        let corners = [min, DVec2::new(max.x, min.y), max, DVec2::new(min.x, max.y)];
        let floor = self
            .elements
            .iter()
            .rev()
            .find(|e| match &e.kind {
                Kind::Floor { level: l, points, .. } => *l == level && corners.iter().all(|c| point_in_polygon(*c, points)),
                _ => false,
            })
            .map(|e| e.id)
            .ok_or_else(|| tr("Draw the opening inside a floor", "바닥 안쪽에 개구부를 그리십시오").to_string())?;
        if self.pinned.contains(&floor) {
            return Err(tr("The element is pinned", "고정된 객체입니다").into());
        }
        let id = self.take_id();
        self.holes.push(Hole { id, floor, min, max });
        Ok(id)
    }

    /// 샤프트 개구부: 사각형을 온전히 품는 모든 레벨의 바닥·천장을 뚫는다. 뚫은 개수를 돌려준다.
    /// 고정된 객체는 건너뛴다. 뒤에 그리는 바닥은 뚫지 않는다.
    pub fn add_shaft(&mut self, a: DVec2, b: DVec2) -> Result<usize, String> {
        let (min, max) = (a.min(b), a.max(b));
        if (max - min).min_element() < 100.0 {
            return Err(tr("The opening is too small", "개구부가 너무 작습니다").into());
        }
        let corners = [min, DVec2::new(max.x, min.y), max, DVec2::new(min.x, max.y)];
        let floors: Vec<u64> = self
            .elements
            .iter()
            .filter(|e| matches!(&e.kind, Kind::Floor { points, .. } if corners.iter().all(|c| point_in_polygon(*c, points))))
            .map(|e| e.id)
            .filter(|id| !self.pinned.contains(id))
            .collect();
        if floors.is_empty() {
            return Err(tr("Draw the opening inside a floor", "바닥 안쪽에 개구부를 그리십시오").into());
        }
        for &floor in &floors {
            let id = self.take_id();
            self.holes.push(Hole { id, floor, min, max });
        }
        Ok(floors.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shaft_cuts_every_floor_above_and_below() {
        let mut p = crate::sample_project();
        let floor = p.elements.iter().find(|e| matches!(e.kind, Kind::Floor { .. })).unwrap().clone();
        let Kind::Floor { points, .. } = &floor.kind else { unreachable!() };
        let c = points.iter().copied().sum::<DVec2>() / points.len() as f64;
        let count = |p: &Project| {
            p.elements.iter().filter(|e| matches!(&e.kind, Kind::Floor { points, .. } if point_in_polygon(c, points))).count()
        };
        let mut upper = floor.kind.clone();
        if let Kind::Floor { level, .. } = &mut upper {
            *level = p.levels[1].id;
        }
        p.add(floor.type_id, upper);
        let expected = count(&p);
        assert!(expected >= 2);
        assert_eq!(p.add_shaft(c - DVec2::splat(300.0), c + DVec2::splat(300.0)), Ok(expected));
        assert_eq!(p.holes.len(), expected);
        assert!(p.add_shaft(c, c + DVec2::splat(1e6)).is_err());
    }

    #[test]
    fn hole_reduces_the_floor() {
        let mut p = crate::sample_project();
        let floor = p.elements.iter().find(|e| matches!(e.kind, Kind::Floor { .. })).unwrap().clone();
        let level = p.levels[0].id;
        let before: f64 = p.prisms().iter().filter(|s| s.owner == floor.id).map(Prism::volume).sum();
        let Kind::Floor { points, .. } = &floor.kind else { unreachable!() };
        let c = points.iter().copied().sum::<DVec2>() / points.len() as f64;
        p.add_hole(level, c - DVec2::splat(500.0), c + DVec2::splat(500.0)).unwrap();
        let after: f64 = p.prisms().iter().filter(|s| s.owner == floor.id).map(Prism::volume).sum();
        let thickness = p.ty(floor.type_id).unwrap().thickness;
        assert!((before - after - 1e6 * thickness).abs() < 1.0);
        assert!(p.add_hole(level, c, c + DVec2::splat(1e6)).is_err());
        p.delete(&[floor.id]);
        assert!(p.holes.is_empty());
    }

    #[test]
    fn ramp_is_a_wedge() {
        let mut p = Project::new();
        p.ensure_types();
        let t = p.types.iter().find(|t| t.family == RAMP).unwrap().id;
        let level = p.levels[0].id;
        let id = p.add(t, Kind::Stair { level, offset: 0.0, start: DVec2::ZERO, end: DVec2::new(36_000.0, 0.0), turns: vec![] });
        let volume: f64 = p.prisms().iter().filter(|s| s.owner == id).map(Prism::volume).sum();
        let expected = 36_000.0 * 1200.0 * p.rise(level) / 2.0;
        assert!((volume - expected).abs() / expected < 0.001, "{volume} {expected}");
    }

    #[test]
    fn outline_merges_overlapping_openings() {
        let mut p = Project::new();
        let level = p.levels[0].id;
        let t = p.types_of(Category::Floor).next().unwrap().id;
        let points = vec![DVec2::ZERO, DVec2::new(10000.0, 0.0), DVec2::new(10000.0, 8000.0), DVec2::new(0.0, 8000.0)];
        let floor = p.add(t, Kind::Floor { level, offset: 0.0, points: points.clone() });
        p.add_hole(level, DVec2::new(1000.0, 1000.0), DVec2::new(4000.0, 4000.0)).unwrap();
        p.add_hole(level, DVec2::new(3000.0, 3000.0), DVec2::new(6000.0, 6000.0)).unwrap();
        let length = |p: &Project| p.floor_outline(floor, &points).iter().map(|[a, b]| a.distance(*b)).sum::<f64>();
        // 바깥 둘레 36m + 겹친 두 정사각형을 합친 둘레 20m
        assert!((length(&p) - 56000.0).abs() < 1.0, "{}", length(&p));
        let area: f64 = p.floor_pieces(floor, &points).iter().map(|s| polygon_area(s).abs()).sum();
        assert!((area - (80.0e6 - 17.0e6)).abs() < 1.0);
        // 바닥 밖으로 걸친 개구부는 안쪽 부분만 남는다.
        p.holes[0].min = DVec2::new(-1000.0, 1000.0);
        p.holes[0].max = DVec2::new(2000.0, 4000.0);
        p.holes.truncate(1);
        assert!((length(&p) - 40000.0).abs() < 1.0, "{}", length(&p));
    }
}
