//! 편집 뒤의 종속 관계: 벽을 따르는 바닥 경계, 잠금 치수, 사용자에게 알릴 경고.

use crate::model::{Kind, Project, WallTop, validate_boundary};
use crate::{tr, trf};
use glam::DVec2;
use std::collections::BTreeSet;

/// 편집 결과
#[derive(Debug, Default, PartialEq)]
pub struct Outcome {
    /// 잠금 치수와 충돌해 편집을 취소한 사유
    pub rejected: Option<String>,
    pub warnings: Vec<String>,
}

impl Outcome {
    pub fn message(&self) -> Option<String> {
        self.rejected.clone().or_else(|| (!self.warnings.is_empty()).then(|| self.warnings.join(" / ")))
    }
}

impl Project {
    /// 벽 밖으로 나가거나 다른 문·창과 겹친 문·창
    pub fn misfit_openings(&self) -> BTreeSet<u64> {
        let mut out = BTreeSet::new();
        for wall in &self.elements {
            if !matches!(wall.kind, Kind::Wall { .. }) {
                continue;
            }
            let list = self.openings(wall.id);
            if list.is_empty() {
                continue;
            }
            let Some(length) = self.wall_shape(wall.id).map(|s| s.length) else { continue };
            for (i, a) in list.iter().enumerate() {
                // 결합으로 벽 면이 줄거나 늘 수 있으므로 중심선 길이에 두께만큼의 여유를 둔다.
                if a.0 < -1.0 || a.1 > length + 1.0 {
                    out.insert(a.4);
                }
                for b in &list[i + 1..] {
                    if a.1.min(b.1) - a.0.max(b.0) > 0.5 && a.3.min(b.3) - a.2.max(b.2) > 0.5 {
                        out.extend([a.4, b.4]);
                    }
                }
            }
        }
        out
    }

    /// 윗면이 밑면 이하라 높이가 없는 벽
    pub fn flat_walls(&self) -> BTreeSet<u64> {
        self.elements
            .iter()
            .filter(|e| matches!(e.kind, Kind::Wall { top: WallTop::Level { .. }, .. }))
            .filter(|e| self.wall_z(e.id).is_some_and(|(a, b)| b - a <= 1.0))
            .map(|e| e.id)
            .collect()
    }

    /// 벽의 끝점과 면 모서리. 끝점이 앞에 온다.
    fn wall_points(&self, id: u64) -> Vec<DVec2> {
        let Some(Kind::Wall { a, b, .. }) = self.element(id).map(|e| &e.kind) else { return vec![] };
        let mut out = vec![*a, *b];
        if let Some(shape) = self.wall_shape(id) {
            out.extend(shape.footprint());
        }
        out
    }

    /// 편집으로 망가진 바닥·지붕·패드 경계는 원래대로 둔다. 되돌린 것이 있으면 false.
    fn keep_boundaries(&mut self, before: &Project) -> bool {
        let mut fine = true;
        for e in &mut self.elements {
            let (Kind::Floor { points, .. } | Kind::Roof { points, .. } | Kind::Pad { points, .. }) = &mut e.kind else { continue };
            let Some(Kind::Floor { points: old, .. } | Kind::Roof { points: old, .. } | Kind::Pad { points: old, .. }) =
                before.element(e.id).map(|e| &e.kind)
            else {
                continue;
            };
            if points != old && validate_boundary(points).is_err() && validate_boundary(old).is_ok() {
                points.clone_from(old);
                fine = false;
            }
        }
        fine
    }

    /// 벽이 움직여 없어진 모서리를 쓰던 바닥·천장의 꼭짓점을 따라 옮긴다.
    /// 경계가 망가지면 그대로 두고 false를 돌려준다.
    pub fn follow_walls(&mut self, before: &Project) -> bool {
        // (레벨, 옛 위치, 새 위치)
        let mut moves: Vec<(Vec<u64>, DVec2, DVec2)> = Vec::new();
        let now: Vec<DVec2> = self.elements.iter().flat_map(|e| self.wall_points(e.id)).collect();
        for e in &before.elements {
            let Kind::Wall { base, top, .. } = e.kind else { continue };
            if self.element(e.id).is_none() {
                continue;
            }
            let mut levels = vec![base];
            if let WallTop::Level { level, .. } = top {
                levels.push(level);
            }
            let (old, new) = (before.wall_points(e.id), self.wall_points(e.id));
            let count = if old.len() == new.len() { old.len() } else { 2 };
            for (from, to) in old.iter().zip(&new).take(count) {
                // 다른 벽이 아직 쓰는 모서리(분할, 뒤집기)는 옮기지 않는다.
                if from.distance(*to) > 0.1 && !now.iter().any(|p| p.distance(*from) < 1.0) {
                    moves.push((levels.clone(), *from, *to));
                }
            }
        }
        if moves.is_empty() {
            return true;
        }
        let mut fine = true;
        let pinned = self.pinned.clone();
        for e in &mut self.elements {
            if pinned.contains(&e.id) || before.element(e.id) != Some(e) {
                continue;
            }
            let Kind::Floor { level, points, .. } = &mut e.kind else { continue };
            let next: Vec<DVec2> =
                points.iter().map(|p| moves.iter().find(|m| m.0.contains(level) && m.1.distance(*p) < 1.0).map_or(*p, |m| m.2)).collect();
            if next == *points {
                continue;
            }
            if validate_boundary(&next).is_ok() {
                *points = next;
            } else {
                fine = false;
            }
        }
        fine
    }

    /// 편집을 적용하고 종속 객체를 갱신한다. 잠금과 충돌하면 전부 되돌린다.
    pub fn apply_edit<T>(&mut self, f: impl FnOnce(&mut Project) -> T) -> (T, Outcome) {
        let before = self.clone();
        let result = f(self);
        let mut out = Outcome::default();
        if *self == before {
            return (result, out);
        }
        // 벽 이동은 move_joined가 경계를 옮긴다. 길이·끝점 편집은 여기에서 따라간다.
        let followed = self.follow_walls(&before);
        // 호스트가 바뀌면 호스트에 붙은 객체도 따라간다.
        self.sync_hosts();
        if !self.keep_boundaries(&before) || !followed {
            out.warnings
                .push(tr("A floor boundary could not follow the walls", "바닥 경계를 벽에 맞출 수 없어 그대로 두었습니다").to_string());
        }
        if !self.locks.is_empty() {
            if let Err(e) = self.enforce_locks(&before) {
                *self = before;
                return (result, Outcome { rejected: Some(e), warnings: vec![] });
            }
        }
        // 직접 지우지 않았는데 호스트 때문에 없어진 문·창
        let lost = before
            .elements
            .iter()
            .filter(|e| {
                let Kind::Opening { host, .. } = e.kind else { return false };
                self.element(e.id).is_none() && self.element(host).map(|h| &h.kind) != before.element(host).map(|h| &h.kind)
            })
            .count();
        if lost > 0 {
            out.warnings
                .push(trf!("{lost} door(s) or window(s) were removed with the wall change", "벽이 바뀌어 문·창 {lost}개가 삭제되었습니다"));
        }
        if self.blocked_openings().difference(&before.blocked_openings()).next().is_some() {
            out.warnings.push(tr("A wall now crosses a door or window", "벽이 문 또는 창을 가로지릅니다").to_string());
        }
        if self.misfit_openings().difference(&before.misfit_openings()).next().is_some() {
            out.warnings.push(
                tr("A door or window does not fit its wall or overlaps another", "문·창이 벽을 벗어나거나 서로 겹칩니다").to_string(),
            );
        }
        let flat = self.flat_walls().difference(&before.flat_walls()).count();
        if flat > 0 {
            out.warnings.push(trf!("{flat} wall(s) have no height", "높이가 없는 벽이 {flat}개 생겼습니다"));
        }
        (result, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::family::{Family, FamilyCategory};
    use crate::model::Lock;
    use crate::model::{Category, History, LocationLine};

    fn v(x: f64, y: f64) -> DVec2 {
        DVec2::new(x, y)
    }

    /// 6000 x 4000 방: 벽 네 개와 바닥, 두 개의 레벨
    fn room() -> (Project, [u64; 4], u64) {
        let mut p = Project::new();
        let (base, top) = (p.levels[0].id, p.levels[1].id);
        let t = p.types_of(Category::Wall).next().unwrap().id;
        let c = [v(0.0, 0.0), v(6000.0, 0.0), v(6000.0, 4000.0), v(0.0, 4000.0)];
        let walls = [0, 1, 2, 3].map(|i| {
            p.add(
                t,
                Kind::Wall {
                    a: c[i],
                    b: c[(i + 1) % 4],
                    location: LocationLine::Center,
                    base,
                    base_offset: 0.0,
                    top: WallTop::Level { level: top, offset: 0.0 },
                    bulge: 0.0,
                },
            )
        });
        let ft = p.types_of(Category::Floor).next().unwrap().id;
        let floor = p.add(ft, Kind::Floor { level: base, offset: 0.0, points: c.to_vec() });
        (p, walls, floor)
    }

    fn door(p: &mut Project, wall: u64, along: f64) -> u64 {
        let t = p.types_of(Category::Door).next().unwrap().id;
        p.add(t, Kind::Opening { host: wall, along, sill: 0.0, flip: false, hand: false })
    }

    fn points(p: &Project, id: u64) -> Vec<DVec2> {
        match &p.element(id).unwrap().kind {
            Kind::Floor { points, .. } => points.clone(),
            _ => vec![],
        }
    }

    #[test]
    fn floor_follows_a_moved_wall_but_not_a_split_one() {
        let (mut p, w, floor) = room();
        let (_, out) = p.apply_edit(|p| p.move_joined(&[w[1]], v(1000.0, 0.0)));
        assert_eq!(out, Outcome::default());
        assert_eq!(points(&p, floor), [v(0.0, 0.0), v(7000.0, 0.0), v(7000.0, 4000.0), v(0.0, 4000.0)]);
        let same = points(&p, floor);
        p.apply_edit(|p| p.split_wall(w[0], v(3000.0, 0.0)).unwrap());
        p.apply_edit(|p| p.flip_wall(w[2]));
        assert_eq!(points(&p, floor), same);
    }

    #[test]
    fn floor_follows_a_length_change() {
        let (mut p, w, floor) = room();
        p.apply_edit(|p| p.set_wall_length(w[0], 7000.0).unwrap());
        assert_eq!(points(&p, floor), [v(0.0, 0.0), v(7000.0, 0.0), v(6000.0, 4000.0), v(0.0, 4000.0)]);
    }

    #[test]
    fn floor_stays_when_pinned_or_when_it_would_break() {
        let (mut p, w, floor) = room();
        p.pinned.insert(floor);
        let same = points(&p, floor);
        p.apply_edit(|p| p.move_joined(&[w[1]], v(1000.0, 0.0)));
        assert_eq!(points(&p, floor), same);
        let (mut p, w, floor) = room();
        // 벽을 반대편까지 끌면 바닥 넓이가 없어지므로 그대로 둔다.
        let (_, out) = p.apply_edit(|p| p.move_joined(&[w[1]], v(-6000.0, 0.0)));
        assert_eq!(points(&p, floor).len(), 4);
        assert!(crate::model::polygon_area(&points(&p, floor)).abs() > 1.0);
        assert!(!out.warnings.is_empty());
    }

    #[test]
    fn shortening_and_deleting_a_host_report_lost_openings() {
        let (mut p, w, _) = room();
        let d = door(&mut p, w[0], 4500.0);
        let (_, out) = p.apply_edit(|p| p.set_wall_length(w[0], 5800.0).unwrap());
        assert!(p.has(d), "{out:?}");
        let (_, out) = p.apply_edit(|p| p.set_wall_length(w[0], 3000.0).unwrap());
        assert!(!p.has(d));
        assert_eq!(out.warnings.len(), 1);
        let (mut p, w, _) = room();
        let d = door(&mut p, w[0], 3000.0);
        let (_, out) = p.apply_edit(|p| p.delete(&[w[0]]));
        assert!(!p.has(d));
        assert_eq!(out.warnings.len(), 1);
        // 문만 직접 지우면 경고하지 않는다.
        let (mut p, w, _) = room();
        let d = door(&mut p, w[0], 3000.0);
        assert_eq!(p.apply_edit(|p| p.delete(&[d])).1, Outcome::default());
    }

    #[test]
    fn level_height_moves_walls_and_reports_flat_ones() {
        let (mut p, w, _) = room();
        let (base, top) = (p.levels[0].id, p.levels[1].id);
        p.apply_edit(|p| p.set_elevation(top, 4500.0));
        assert_eq!(p.wall_z(w[0]), Some((0.0, 4500.0)));
        p.apply_edit(|p| p.set_elevation(base, -300.0));
        assert_eq!(p.wall_z(w[0]), Some((-300.0, 4500.0)));
        let (_, out) = p.apply_edit(|p| p.set_elevation(top, -300.0));
        assert_eq!(p.flat_walls().len(), 4);
        assert!(out.warnings[0].contains('4'), "{out:?}");
    }

    #[test]
    fn type_change_checks_that_openings_still_fit() {
        let (mut p, w, _) = room();
        let a = door(&mut p, w[0], 1000.0);
        let b = door(&mut p, w[0], 2000.0);
        assert!(p.misfit_openings().is_empty());
        let wide = p.types_of(Category::Door).next().unwrap().clone();
        let id = p.take_id();
        p.types.push(crate::model::FamilyType { id, name: "wide".into(), width: 1500.0, ..wide });
        let (_, out) = p.apply_edit(|p| p.element_mut(b).unwrap().type_id = id);
        assert_eq!(p.misfit_openings(), [a, b].into_iter().collect());
        assert_eq!(out.warnings.len(), 1);
    }

    #[test]
    fn reloading_a_family_updates_type_size_and_geometry() {
        let mut p = Project::new();
        let mut f = Family::template(FamilyCategory::Component);
        let t = p.load_family(&f).unwrap();
        let level = p.levels[0].id;
        p.add(t, Kind::Component { level, offset: 0.0, position: DVec2::ZERO, angle: 0.0 });
        let right = |p: &Project| p.prisms().iter().flat_map(|s| s.poly.clone()).fold(f64::MIN, |m, q| m.max(q.x));
        assert_eq!(right(&p), 600.0);
        for t in &mut f.types {
            for value in &mut t.values {
                if value.0 == "Width" {
                    value.1 += 400.0;
                }
            }
        }
        p.apply_edit(|p| p.load_family(&f).unwrap());
        assert_eq!(right(&p), 800.0);
        assert_eq!(p.ty(t).unwrap().width, 1600.0);
    }

    #[test]
    fn locked_dimensions_reject_impossible_edits_without_damage() {
        let (mut p, w, _) = room();
        p.toggle_lock(Lock::Length { wall: w[0], value: 6000.0 });
        let before = p.clone();
        let (_, out) = p.apply_edit(|p| p.set_wall_length(w[0], 5000.0));
        assert!(out.rejected.is_some());
        assert_eq!(p, before);
        let mut history = History::default();
        history.run(&mut p, |p| p.apply_edit(|p| p.move_joined(&[w[1]], v(500.0, 0.0))));
        assert_eq!(p, before);
        assert!(!history.can_undo());
    }

    #[test]
    fn undo_and_redo_restore_every_dependent() {
        let (mut p, w, _) = room();
        door(&mut p, w[0], 4500.0);
        let top = p.levels[1].id;
        let start = p.clone();
        let mut history = History::default();
        history.run(&mut p, |p| p.apply_edit(|p| p.move_joined(&[w[1]], v(-2500.0, 0.0))));
        let moved = p.clone();
        assert_ne!(moved, start);
        history.run(&mut p, |p| p.apply_edit(|p| p.set_elevation(top, 5000.0)));
        history.run(&mut p, |p| p.apply_edit(|p| p.delete(&[w[2]])));
        let end = p.clone();
        for _ in 0..3 {
            history.undo(&mut p);
        }
        assert_eq!(p, start);
        for _ in 0..3 {
            history.redo(&mut p);
        }
        assert_eq!(p, end);
    }
}
