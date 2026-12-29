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

    /// 점 위치에서 벽을 둘로 나눈다.
    pub fn split_wall(&mut self, id: u64, at: DVec2) -> Result<u64, String> {
        let (a, b) = self.straight(id)?;
        let dir = (b - a).normalize_or_zero();
        let s = (at - a).dot(dir);
        if s < 100.0 || s > a.distance(b) - 100.0 {
            return Err(tr("Too close to the end of the wall", "벽 끝에 너무 가깝습니다").into());
        }
        if self.openings(id).iter().any(|o| o.0 < s && s < o.1) {
            return Err(tr("Cannot split through a door or window", "문·창 위치에서는 나눌 수 없습니다").into());
        }
        let Some(mut wall) = self.element(id).cloned() else { return Err(String::new()) };
        let x = a + dir * s;
        let new = self.take_id();
        wall.id = new;
        if let Kind::Wall { a, .. } = &mut wall.kind {
            *a = x;
        }
        self.elements.push(wall);
        for e in &mut self.elements {
            if let Kind::Opening { host, along, .. } = &mut e.kind {
                if *host == id && *along > s {
                    (*host, *along) = (new, *along - s);
                }
            }
        }
        if let Some(Kind::Wall { b, .. }) = self.element_mut(id).map(|e| &mut e.kind) {
            *b = x;
        }
        Ok(new)
    }

    /// 벽을 `side` 쪽으로 거리만큼 띄워 복사한다.
    pub fn offset_wall(&mut self, id: u64, distance: f64, side: DVec2) -> Result<u64, String> {
        let (a, b) = self.straight(id)?;
        let n = (b - a).normalize_or_zero().perp();
        let shift = n * distance * if (side - a).dot(n) < 0.0 { -1.0 } else { 1.0 };
        let Some(mut wall) = self.element(id).cloned() else { return Err(String::new()) };
        wall.id = self.take_id();
        if let Kind::Wall { a, b, .. } = &mut wall.kind {
            (*a, *b) = (*a + shift, *b + shift);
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
