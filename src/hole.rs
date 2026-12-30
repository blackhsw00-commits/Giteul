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
        let id = self.take_id();
        self.holes.push(Hole { id, floor, min, max });
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
