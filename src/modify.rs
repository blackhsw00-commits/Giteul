//! 벽 편집: 모서리 정리, 분할, 간격띄우기

use crate::i18n::tr;
use crate::model::*;
use glam::DVec2;

impl Project {
    fn straight(&self, id: u64) -> Result<(DVec2, DVec2), String> {
        match self.element(id).map(|e| &e.kind) {
            Some(Kind::Wall { a, b, bulge, .. }) if *bulge == 0.0 => Ok((*a, *b)),
            _ => Err(tr("Only straight walls are supported", "직선 벽만 지원합니다").into()),
        }
    }

    /// 벽 끝점을 바꾼다. 문·창은 제자리를 지키고, 벽 밖으로 벗어나면 지운다.
    fn set_ends(&mut self, id: u64, new_a: DVec2, new_b: DVec2) {
        let Ok((a, b)) = self.straight(id) else { return };
        let shift = (new_a - a).dot((b - a).normalize_or_zero());
        if let Some(Kind::Wall { a, b, .. }) = self.element_mut(id).map(|e| &mut e.kind) {
            (*a, *b) = (new_a, new_b);
        }
        let length = new_a.distance(new_b);
        let mut lost = Vec::new();
        for e in &mut self.elements {
            let width = self.types.iter().find(|t| t.id == e.type_id).map_or(0.0, |t| t.width);
            if let Kind::Opening { host, along, .. } = &mut e.kind {
                if *host == id {
                    *along -= shift;
                    if *along < width / 2.0 || *along > length - width / 2.0 {
                        lost.push(e.id);
                    }
                }
            }
        }
        self.elements.retain(|e| !lost.contains(&e.id));
    }

    /// 두 벽을 연장하거나 잘라 모서리를 만든다. 클릭한 쪽이 남는다.
    pub fn trim_corner(&mut self, first: u64, keep_first: DVec2, second: u64, keep_second: DVec2) -> Result<(), String> {
        let ((a, b), (c, d)) = (self.straight(first)?, self.straight(second)?);
        let det = (b - a).perp_dot(d - c);
        if first == second || det.abs() < 1e-3 {
            return Err(tr("The walls are parallel", "두 벽이 평행합니다").into());
        }
        let x = a + (b - a) * ((c - a).perp_dot(d - c) / det);
        for (id, from, to, keep) in [(first, a, b, keep_first), (second, c, d, keep_second)] {
            let dir = (to - from).normalize();
            let (na, nb) = if (keep - x).dot(dir) < 0.0 { (from, x) } else { (x, to) };
            if na.distance(nb) < 10.0 || (nb - na).dot(dir) <= 0.0 {
                return Err(tr("Click the part of each wall to keep", "각 벽에서 남길 쪽을 클릭하십시오").into());
            }
            self.set_ends(id, na, nb);
        }
        Ok(())
    }

    fn wall_curve(&self, id: u64) -> Result<(crate::curve::Curve, crate::curve::Curve), String> {
        let location = match self.element(id).map(|e| &e.kind) {
            Some(Kind::Wall { a, b, bulge, .. }) => crate::curve::Curve { a: *a, b: *b, bulge: *bulge },
            _ => return Err(tr("Click a wall", "벽을 클릭하십시오").into()),
        };
        // 문·창의 위치(along)는 벽 중심선을 따라 잰다.
        let center = self.wall_shape(id).map(|w| w.curve).ok_or_else(String::new)?;
        Ok((location, center))
    }

    /// 점 위치에서 벽을 둘로 나눈다. 곡선 벽도 지원한다.
    pub fn split_wall(&mut self, id: u64, at: DVec2) -> Result<u64, String> {
        let (location, center) = self.wall_curve(id)?;
        let s = center.project(at).0;
        if s < 100.0 || s > center.length() - 100.0 {
            return Err(tr("Too close to the end of the wall", "벽 끝에 너무 가깝습니다").into());
        }
        if self.openings(id).iter().any(|o| o.0 < s && s < o.1) {
            return Err(tr("Cannot split through a door or window", "문·창 위치에서는 나눌 수 없습니다").into());
        }
        let Some(mut wall) = self.element(id).cloned() else { return Err(String::new()) };
        let fraction = s / center.length();
        let x = location.point(location.length() * fraction);
        let sweep = 4.0 * location.bulge.atan();
        let (first, second) = ((sweep * fraction / 4.0).tan(), (sweep * (1.0 - fraction) / 4.0).tan());
        let new = self.take_id();
        wall.id = new;
        if let Kind::Wall { a, bulge, .. } = &mut wall.kind {
            (*a, *bulge) = (x, second);
        }
        self.elements.push(wall);
        for e in &mut self.elements {
            if let Kind::Opening { host, along, .. } = &mut e.kind {
                if *host == id && *along > s {
                    (*host, *along) = (new, *along - s);
                }
            }
        }
        if let Some(Kind::Wall { b, bulge, .. }) = self.element_mut(id).map(|e| &mut e.kind) {
            (*b, *bulge) = (x, first);
        }
        Ok(new)
    }

    /// 벽을 `side` 쪽으로 거리만큼 띄워 복사한다. 곡선 벽은 같은 중심의 호가 된다.
    pub fn offset_wall(&mut self, id: u64, distance: f64, side: DVec2) -> Result<u64, String> {
        let (location, _) = self.wall_curve(id)?;
        let s = location.project(side).0.clamp(0.0, location.length());
        let left = (side - location.point(s)).dot(location.tangent(s).perp()) >= 0.0;
        let signed = if left { distance } else { -distance };
        // 호의 안쪽으로는 반지름보다 적게 띄워야 한다.
        if location.is_arc() && signed * location.bulge.signum() > location.radius() - 100.0 {
            return Err(tr("The distance is larger than the arc radius", "거리가 호의 반지름보다 큽니다").into());
        }
        let moved = location.offset(signed);
        let Some(mut wall) = self.element(id).cloned() else { return Err(String::new()) };
        wall.id = self.take_id();
        if let Kind::Wall { a, b, .. } = &mut wall.kind {
            (*a, *b) = (moved.a, moved.b);
        }
        let new = wall.id;
        self.elements.push(wall);
        Ok(new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wall(p: &mut Project, a: (f64, f64), b: (f64, f64)) -> u64 {
        let t = p.types_of(Category::Wall).next().unwrap().id;
        let base = p.levels[0].id;
        p.add(t, Kind::Wall { a: DVec2::new(a.0, a.1), b: DVec2::new(b.0, b.1), location: LocationLine::Center, base, base_offset: 0.0, top: WallTop::Unconnected(3000.0), bulge: 0.0 })
    }

    #[test]
    fn trim_makes_a_corner() {
        let mut p = Project::new();
        let (h, v) = (wall(&mut p, (0.0, 0.0), (3000.0, 0.0)), wall(&mut p, (4000.0, 1000.0), (4000.0, 3000.0)));
        p.trim_corner(h, DVec2::new(1000.0, 0.0), v, DVec2::new(4000.0, 2000.0)).unwrap();
        assert_eq!(p.straight(h).unwrap().1, DVec2::new(4000.0, 0.0));
        assert_eq!(p.straight(v).unwrap().0, DVec2::new(4000.0, 0.0));
    }

    #[test]
    fn curved_walls_split_and_offset() {
        use crate::curve::Curve;
        let mut p = Project::new();
        let w = wall(&mut p, (-2000.0, 0.0), (2000.0, 0.0));
        if let Some(Kind::Wall { bulge, .. }) = p.element_mut(w).map(|e| &mut e.kind) {
            *bulge = 1.0; // 반원
        }
        let curve = |p: &Project, id| match p.element(id).unwrap().kind {
            Kind::Wall { a, b, bulge, .. } => Curve { a, b, bulge },
            _ => unreachable!(),
        };
        let outer = p.offset_wall(w, 500.0, DVec2::new(0.0, -3000.0)).unwrap();
        assert!((curve(&p, outer).radius() - 2500.0).abs() < 1e-6);
        assert!(curve(&p, outer).center().distance(DVec2::ZERO) < 1e-6);
        assert!(p.offset_wall(w, 2500.0, DVec2::ZERO).is_err());
        let new = p.split_wall(w, DVec2::new(0.0, -2000.0)).unwrap();
        for id in [w, new] {
            assert!((curve(&p, id).radius() - 2000.0).abs() < 1e-6);
            assert!((curve(&p, id).length() - std::f64::consts::PI * 1000.0).abs() < 1.0);
        }
    }

    #[test]
    fn split_moves_openings_to_the_new_wall() {
        let mut p = Project::new();
        let w = wall(&mut p, (0.0, 0.0), (6000.0, 0.0));
        let t = p.types_of(Category::Door).next().unwrap().id;
        let door = p.add(t, Kind::Opening { host: w, along: 4000.0, sill: 0.0, flip: false, hand: false });
        assert!(p.split_wall(w, DVec2::new(4000.0, 0.0)).is_err());
        let new = p.split_wall(w, DVec2::new(2000.0, 0.0)).unwrap();
        assert!(matches!(p.element(door).unwrap().kind, Kind::Opening { host, along, .. } if host == new && along == 2000.0));
    }
}
