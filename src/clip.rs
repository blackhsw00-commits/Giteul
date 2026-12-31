//! 고정(Pin)과 복사·붙여넣기

use crate::model::*;
use glam::DVec2;
use std::collections::HashMap;

impl Project {
    /// 고정하지 않은 것만 남긴다.
    pub fn movable(&self, ids: &[u64]) -> Vec<u64> {
        ids.iter().copied().filter(|id| !self.pinned.contains(id)).collect()
    }

    /// 객체의 평면상 점들 (붙여넣기 기준점 계산용)
    fn plan_points(&self, id: u64) -> Vec<DVec2> {
        match self.element(id).map(|e| &e.kind) {
            Some(Kind::Wall { a, b, .. }) => vec![*a, *b],
            Some(Kind::Floor { points, .. } | Kind::Roof { points, .. } | Kind::Pad { points, .. } | Kind::Railing { points, .. }) => {
                points.clone()
            }
            Some(Kind::Component { position, .. } | Kind::Column { position, .. }) => vec![*position],
            Some(Kind::Stair { start, end, .. }) => vec![*start, *end],
            _ => vec![],
        }
    }

    /// 선택한 객체들을 감싸는 범위의 중심
    pub fn group_center(&self, ids: &[u64]) -> DVec2 {
        let (lo, hi) = ids
            .iter()
            .flat_map(|id| self.plan_points(*id))
            .fold((DVec2::splat(f64::MAX), DVec2::splat(f64::MIN)), |(lo, hi), p| (lo.min(p), hi.max(p)));
        if lo.x > hi.x { DVec2::ZERO } else { (lo + hi) / 2.0 }
    }

    /// `source`의 객체를 offset만큼 옮겨 붙인다. level을 주면 그 레벨에 맞춘다.
    /// 문·창은 호스트 벽이 함께 복사될 때만 따라온다.
    pub fn paste(&mut self, source: &Project, ids: &[u64], offset: DVec2, level: Option<u64>) -> Vec<u64> {
        let ids = &source.expand(ids)[..];
        let walls: Vec<u64> =
            source.elements.iter().filter(|e| ids.contains(&e.id) && matches!(e.kind, Kind::Wall { .. })).map(|e| e.id).collect();
        let chosen: Vec<&Element> = source
            .elements
            .iter()
            .filter(|e| match e.kind {
                Kind::Opening { host, .. } => walls.contains(&host),
                _ => ids.contains(&e.id),
            })
            .filter(|e| self.ty(e.type_id).is_some())
            .collect();
        let map: HashMap<u64, u64> = chosen.iter().map(|e| (e.id, self.take_id())).collect();
        let mut new = Vec::new();
        // 객체에 딸린 값과 호스트 관계를 함께 옮긴다.
        for e in &chosen {
            let id = map[&e.id];
            if let Some(v) = source.instance_values.get(&e.id) {
                self.instance_values.insert(id, v.clone());
            }
            if let Some(v) = source.instance_texts.get(&e.id) {
                self.instance_texts.insert(id, v.clone());
            }
            if let Some(v) = source.nested_values.get(&e.id) {
                self.nested_values.insert(id, v.clone());
            }
            if let Some(h) = source.hosting.get(&e.id) {
                if let Some(host) = map.get(&h.host) {
                    self.hosting.insert(id, crate::host::Hosting { host: *host, ..h.clone() });
                }
            }
        }
        for e in chosen {
            let mut kind = e.kind.clone();
            match &mut kind {
                Kind::Wall { a, b, base, top, .. } => {
                    (*a, *b) = (*a + offset, *b + offset);
                    if let Some(target) = level {
                        // 위쪽이 레벨에 묶여 있으면 같은 층고의 레벨을 찾고, 없으면 높이를 고정한다.
                        if let WallTop::Level { level: above, offset: extra } = *top {
                            let rise = source.elevation(above) - source.elevation(*base);
                            let wanted = self.elevation(target) + rise;
                            *top = match self.levels.iter().find(|l| (l.elevation - wanted).abs() < 1.0) {
                                Some(l) => WallTop::Level { level: l.id, offset: extra },
                                None => WallTop::Unconnected(rise + extra),
                            };
                        }
                        *base = target;
                    }
                }
                Kind::Opening { host, .. } => {
                    let Some(h) = map.get(host) else { continue };
                    *host = *h;
                }
                Kind::Floor { level: l, points, .. }
                | Kind::Roof { level: l, points, .. }
                | Kind::Pad { level: l, points, .. }
                | Kind::Railing { level: l, points, .. } => {
                    points.iter_mut().for_each(|p| *p += offset);
                    *l = level.unwrap_or(*l);
                }
                Kind::Component { level: l, position, .. } | Kind::Column { level: l, position, .. } => {
                    *position += offset;
                    *l = level.unwrap_or(*l);
                }
                Kind::Beam { level: l, a, b, .. } => {
                    (*a, *b) = (*a + offset, *b + offset);
                    *l = level.unwrap_or(*l);
                }
                Kind::Stair { level: l, start, end, turns, .. } => {
                    (*start, *end) = (*start + offset, *end + offset);
                    turns.iter_mut().for_each(|p| *p += offset);
                    *l = level.unwrap_or(*l);
                }
            }
            let id = map[&e.id];
            self.elements.push(Element { id, type_id: e.type_id, kind });
            new.push(id);
        }
        for s in source.slopes.iter().filter(|s| map.contains_key(&s.floor)) {
            self.set_slope(map[&s.floor], s.gradient);
        }
        for g in source.curtain_grids.iter().filter(|g| map.contains_key(&g.wall)) {
            let wall = map[&g.wall];
            self.curtain_grids.retain(|old| old.wall != wall);
            self.curtain_grids.push(crate::extras::CurtainGrid { wall, ..g.clone() });
        }
        for s in source.panels.iter().filter(|s| map.contains_key(&s.wall)) {
            self.set_panel(map[&s.wall], s.column, s.row, s.kind);
        }
        let holes: Vec<Hole> = source.holes.iter().filter(|h| map.contains_key(&h.floor)).cloned().collect();
        for h in holes {
            let id = self.take_id();
            self.holes.push(Hole { id, floor: map[&h.floor], min: h.min + offset, max: h.max + offset });
        }
        for g in &source.groups {
            let copied: Vec<u64> = g.iter().filter_map(|id| map.get(id).copied()).filter(|id| new.contains(id)).collect();
            if copied.len() > 1 {
                self.groups.push(copied);
            }
        }
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_to_another_level_keeps_openings() {
        let mut p = crate::sample_project();
        let ids: Vec<u64> = p.elements.iter().map(|e| e.id).collect();
        let source = p.clone();
        let upper = p.levels[1].id;
        let new = p.paste(&source, &ids, DVec2::ZERO, Some(upper));
        assert_eq!(new.len(), ids.len());
        let openings = p
            .elements
            .iter()
            .filter(|e| new.contains(&e.id) && matches!(e.kind, Kind::Opening { host, .. } if new.contains(&host)))
            .count();
        assert_eq!(openings, 5);
    }

    #[test]
    fn pinned_elements_are_not_moved_or_deleted() {
        let mut p = crate::sample_project();
        let wall = p.elements.iter().find(|e| matches!(e.kind, Kind::Wall { .. })).unwrap().id;
        p.pinned.insert(wall);
        let before = p.element(wall).unwrap().clone();
        p.transform(&[wall], |q| q + DVec2::X * 100.0);
        p.delete(&[wall]);
        assert_eq!(p.element(wall), Some(&before));
    }
}
