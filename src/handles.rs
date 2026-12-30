//! 선택한 벽·그리드·선의 끝점을 끌어 옮기는 손잡이

use crate::model::{Kind, Project};
use crate::{
    App, ViewId,
    view::{Camera2D, Camera3D},
};
use eframe::egui::{self, Color32, Rect, Stroke, Vec2};
use glam::DVec2;

impl Project {
    /// 끌 수 있는 두 끝점 (직선 벽, 그리드, 단면선, 상세선, 참조 평면)
    pub fn end_points(&self, id: u64) -> Option<[DVec2; 2]> {
        if self.pinned.contains(&id) {
            return None;
        }
        if let Some(g) = self.grids.iter().find(|g| g.id == id) {
            return Some([g.a, g.b]);
        }
        if let Some(x) = self.sections.iter().find(|x| x.id == id) {
            return Some([x.a, x.b]);
        }
        if let Some(l) = self.lines.iter().find(|l| l.id == id) {
            return Some([l.a, l.b]);
        }
        match self.element(id)?.kind {
            Kind::Wall { a, b, bulge, .. } if bulge == 0.0 => Some([a, b]),
            _ => None,
        }
    }

    /// 룸 태그를 옮긴다. 룸을 판정하는 위치는 그대로다.
    pub fn move_room_tag(&mut self, id: u64, to: DVec2) {
        if let Some(r) = self.rooms.iter_mut().find(|r| r.id == id) {
            r.tag = (to - r.position).round();
        }
    }

    pub fn move_end(&mut self, id: u64, end: usize, to: DVec2) {
        let Some(mut points) = self.end_points(id) else { return };
        points[end] = to;
        let [a, b] = points;
        if a.distance(b) < 10.0 {
            return;
        }
        if let Some(g) = self.grids.iter_mut().find(|g| g.id == id) {
            (g.a, g.b) = (a, b);
        } else if let Some(x) = self.sections.iter_mut().find(|x| x.id == id) {
            (x.a, x.b) = (a, b);
        } else if let Some(l) = self.lines.iter_mut().find(|l| l.id == id) {
            (l.a, l.b) = (a, b);
        } else {
            self.set_ends(id, a, b);
        }
    }

    /// 벽의 안팎을 뒤집는다 (레빗의 Space). 위치선은 그대로 두고 문·창은 제자리에 남는다.
    pub fn flip_wall(&mut self, id: u64) {
        if self.pinned.contains(&id) {
            return;
        }
        let Some(length) = self.wall_shape(id).map(|s| s.length) else { return };
        let Some(Kind::Wall { a, b, bulge, .. }) = self.element_mut(id).map(|e| &mut e.kind) else { return };
        std::mem::swap(a, b);
        *bulge = -*bulge;
        let ends = [self.unjoined.remove(&(id, 0)), self.unjoined.remove(&(id, 1))];
        for (end, blocked) in [(1, ends[0]), (0, ends[1])] {
            if blocked {
                self.unjoined.insert((id, end));
            }
        }
        for e in &mut self.elements {
            if let Kind::Opening { host, along, flip, hand, .. } = &mut e.kind {
                if *host == id {
                    *along = length - *along;
                    *flip = !*flip;
                    *hand = !*hand;
                }
            }
        }
    }

    /// 이동. 옮기는 벽의 끝에 붙어 있던 다른 직선 벽은 따라 늘어난다(레빗의 결합 유지).
    pub fn move_joined(&mut self, ids: &[u64], offset: DVec2) {
        let moved = self.movable(ids);
        let straight = |e: &crate::model::Element| match e.kind {
            Kind::Wall { a, b, base, bulge, .. } if bulge == 0.0 => Some((e.id, a, b, base)),
            _ => None,
        };
        let walls: Vec<_> = self.elements.iter().filter_map(straight).collect();
        // (이웃 벽, 끝, 새 위치), (옮긴 벽, 끝, 새 위치)
        let mut changes = Vec::new();
        for &(id, a, b, base) in walls.iter().filter(|w| moved.contains(&w.0)) {
            let along = (b - a).normalize_or_zero();
            let slide = along * offset.dot(along);
            for (end, corner) in [a, b].into_iter().enumerate() {
                for &(other, c, d, other_base) in walls.iter().filter(|w| !moved.contains(&w.0) && !self.pinned.contains(&w.0)) {
                    if other_base != base {
                        continue;
                    }
                    let Some(other_end) = [c, d].iter().position(|p| p.distance(corner) < 1.0) else { continue };
                    let direction = (d - c).normalize_or_zero();
                    let cross = direction.perp_dot(along);
                    // 이웃 벽의 방향을 지키며 옮긴 벽의 새 중심선과 만나는 점
                    let to = if cross.abs() > 1e-3 {
                        let across = offset - slide;
                        corner + direction * (across.perp_dot(along) / cross) + slide
                    } else {
                        corner + offset
                    };
                    changes.push((other, other_end, to));
                    changes.push((id, end, to));
                }
            }
        }
        // 옮기는 벽의 가운데에 맞닿은 벽은 자기 방향을 지키며 따라간다.
        for &(other, c, d, other_base) in walls.iter().filter(|w| !moved.contains(&w.0) && !self.pinned.contains(&w.0)) {
            let direction = (d - c).normalize_or_zero();
            for (end, corner) in [c, d].into_iter().enumerate() {
                let host = walls.iter().find(|w| {
                    let (a, b) = (w.1, w.2);
                    let along = (b - a).normalize_or_zero();
                    let t = (corner - a).dot(along);
                    moved.contains(&w.0)
                        && w.3 == other_base
                        && (corner - a).perp_dot(along).abs() < 1.0
                        && t > 1.0
                        && t < a.distance(b) - 1.0
                });
                let Some(&(_, a, b, _)) = host else { continue };
                let along = (b - a).normalize_or_zero();
                let cross = direction.perp_dot(along);
                if cross.abs() > 1e-3 {
                    changes.push((other, end, corner + direction * (offset.perp_dot(along) / cross)));
                }
            }
        }
        // 옮기는 벽 선 위에 그린 바닥·천장·지붕·패드의 경계점도 함께 간다.
        let mut bounds = std::collections::BTreeMap::new();
        for &(id, a, b, _) in walls.iter().filter(|w| moved.contains(&w.0)) {
            let along = (b - a).normalize_or_zero();
            let across = offset - along * offset.dot(along);
            let reach = self.element(id).and_then(|e| self.ty(e.type_id)).map_or(0.0, |t| t.thickness / 2.0) + 1.0;
            let Some((z0, z1)) = self.wall_z(id) else { continue };
            for e in &self.elements {
                let (Kind::Floor { level, offset: rise, points }
                | Kind::Roof { level, offset: rise, points, .. }
                | Kind::Pad { level, offset: rise, points }) = &e.kind
                else {
                    continue;
                };
                let z = self.elevation(*level) + rise;
                if moved.contains(&e.id) || self.pinned.contains(&e.id) || z < z0 - 500.0 || z > z1 + 500.0 {
                    continue;
                }
                for (i, &q) in points.iter().enumerate() {
                    let t = (q - a).dot(along);
                    if (q - a).perp_dot(along).abs() > reach || t < -reach || t > a.distance(b) + reach {
                        continue;
                    }
                    // 벽 끝의 점은 모서리와 똑같이, 중간의 점은 벽에 직각으로만 옮긴다.
                    let delta = changes
                        .iter()
                        .filter(|c| c.0 == id)
                        .find(|c| [a, b][c.1].distance(q) <= reach)
                        .map_or_else(|| if t <= reach || t >= a.distance(b) - reach { offset } else { across }, |c| c.2 - [a, b][c.1]);
                    bounds.entry((e.id, i)).or_insert(delta);
                }
            }
        }
        self.transform(ids, |q| q + offset);
        for ((id, i), delta) in bounds {
            if let Some(Kind::Floor { points, .. } | Kind::Roof { points, .. } | Kind::Pad { points, .. }) =
                self.element_mut(id).map(|e| &mut e.kind)
            {
                points[i] += delta;
            }
        }
        for (id, end, to) in changes {
            self.move_end(id, end, to);
        }
    }
}

impl App {
    /// 손잡이를 그리고 끌기를 처리한다. 손잡이를 잡고 있으면 true (상자 선택을 하지 않는다).
    pub(crate) fn end_handles(
        &mut self,
        ui: &egui::Ui,
        painter: &egui::Painter,
        rect: Rect,
        cam: &Camera2D,
        response: &egui::Response,
    ) -> bool {
        let ViewId::Plan(level, _) = self.view else { return false };
        let [id] = self.selection[..] else {
            self.drag_end = None;
            return false;
        };
        if self.project.rooms.iter().any(|r| r.id == id && r.level == level) {
            return self.room_tag_handle(ui, painter, rect, cam, response, id);
        }
        let Some(points) = self.project.end_points(id) else { return false };
        let mut screen = points.map(|p| cam.to_screen(rect, p));
        if self.project.grids.iter().any(|g| g.id == id) {
            let inward = (screen[1] - screen[0]).normalized() * 17.0;
            screen = [screen[0] + inward, screen[1] - inward];
        }
        let (pointer, origin, shift) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.press_origin(), i.modifiers.shift));
        if response.drag_started_by(egui::PointerButton::Primary) {
            self.drag_end = origin.and_then(|o| (0..2).find(|&i| screen[i].distance(o) < 9.0)).map(|i| (id, i));
        }
        for (i, at) in screen.iter().enumerate() {
            let active = self.drag_end == Some((id, i));
            painter.circle(
                *at,
                5.0,
                if active { Color32::from_rgb(10, 132, 255) } else { Color32::TRANSPARENT },
                Stroke::new(1.5, Color32::from_rgb(10, 132, 255)),
            );
        }
        let Some((held, end)) = self.drag_end.filter(|d| d.0 == id) else { return false };
        if let Some(p) = pointer {
            // 반대쪽 끝을 기준으로 직교 스냅한다.
            let saved = std::mem::replace(&mut self.points, vec![points[1 - end]]);
            let (to, _) = self.snap(level, cam.to_world(rect, p), cam.scale, shift);
            self.points = saved;
            painter.line_segment(
                [cam.to_screen(rect, points[1 - end]), cam.to_screen(rect, to)],
                Stroke::new(1.5, Color32::from_rgb(10, 132, 255)),
            );
            painter.text(
                cam.to_screen(rect, to) + Vec2::new(10.0, -10.0),
                egui::Align2::LEFT_BOTTOM,
                format!("{:.0}", points[1 - end].distance(to)),
                egui::FontId::proportional(13.0),
                Color32::from_rgb(10, 132, 255),
            );
            if response.drag_stopped() {
                self.edit(|pr| pr.move_end(held, end, to));
                self.drag_end = None;
            }
        }
        true
    }
}

impl App {
    /// 선택한 룸의 태그를 끌어 옮기는 손잡이. 잡고 있으면 true.
    fn room_tag_handle(
        &mut self,
        ui: &egui::Ui,
        painter: &egui::Painter,
        rect: Rect,
        cam: &Camera2D,
        response: &egui::Response,
        id: u64,
    ) -> bool {
        let Some(room) = self.project.rooms.iter().find(|r| r.id == id).cloned() else { return false };
        if self.project.pinned.contains(&id) {
            return false;
        }
        let blue = Color32::from_rgb(10, 132, 255);
        // 손잡이는 이름 위에 둔다.
        let lift = Vec2::new(0.0, -24.0);
        let grip = cam.to_screen(rect, room.tag_at()) + lift;
        let (pointer, origin) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.press_origin()));
        if response.drag_started_by(egui::PointerButton::Primary) {
            self.drag_end = origin.filter(|o| grip.distance(*o) < 9.0).map(|_| (id, 0));
        }
        let held = self.drag_end == Some((id, 0));
        painter.circle(grip, 5.0, if held { blue } else { Color32::TRANSPARENT }, Stroke::new(1.5, blue));
        if !held {
            return false;
        }
        if let Some(p) = pointer {
            let to = cam.to_world(rect, p - lift);
            painter.line_segment([cam.to_screen(rect, room.position), cam.to_screen(rect, to)], Stroke::new(1.5, blue));
            if response.drag_stopped() {
                self.edit(|pr| pr.move_room_tag(id, to));
                self.drag_end = None;
            }
        }
        true
    }
}

impl App {
    /// 입면·단면에서 레벨 끝의 동그라미를 끌어 높이를 바꾼다. 잡고 있으면 true.
    pub(crate) fn level_drag(&mut self, ui: &egui::Ui, rect: Rect, cam: &Camera3D, response: &egui::Response) -> bool {
        let screen_y = |z: f64| cam.project(rect, cam.target.with_z(z)).map(|p| p.y);
        let bubble = |y: f32| egui::Pos2::new(rect.right() - 130.0, y);
        let (pointer, origin) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.press_origin()));
        // 레벨 표시를 두 번 클릭하면 그 레벨의 평면도를 연다.
        if response.double_clicked() {
            let hit = response.interact_pointer_pos().and_then(|o| {
                self.project.levels.iter().find(|l| screen_y(l.elevation).is_some_and(|y| bubble(y).distance(o) < 10.0)).map(|l| l.id)
            });
            if let Some(id) = hit {
                self.drag_level = None;
                self.open_view(crate::ViewId::Plan(id, 0));
                return true;
            }
        }
        if let Some(o) = origin {
            if self.drag_level.is_none() {
                self.drag_level =
                    self.project.levels.iter().find(|l| screen_y(l.elevation).is_some_and(|y| bubble(y).distance(o) < 10.0)).map(|l| l.id);
            }
        }
        let Some(id) = self.drag_level else { return false };
        let Some(elevation) = self.project.level(id).map(|l| l.elevation) else {
            self.drag_level = None;
            return false;
        };
        let (Some(pointer), Some(y0), Some(y1)) = (pointer, screen_y(0.0), screen_y(1000.0)) else { return true };
        if (y1 - y0).abs() < 1e-3 {
            return true;
        }
        // 100mm 단위로 맞춘다.
        let z = ((pointer.y - y0) as f64 / (y1 - y0) as f64 * 10.0).round() * 100.0;
        if response.dragged_by(egui::PointerButton::Primary) && (z - elevation).abs() > 1.0 {
            let y = screen_y(z).unwrap_or(pointer.y);
            let painter = ui.painter_at(rect);
            let blue = Color32::from_rgb(10, 132, 255);
            painter.line_segment([egui::Pos2::new(rect.left() + 12.0, y), bubble(y)], Stroke::new(1.5, blue));
            painter.text(
                bubble(y) + Vec2::new(-12.0, -4.0),
                egui::Align2::RIGHT_BOTTOM,
                format!("{z:.0}"),
                egui::FontId::proportional(13.0),
                blue,
            );
        }
        if response.drag_stopped() && (z - elevation).abs() > 1.0 {
            self.edit(|p| p.set_elevation(id, z));
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.drag_level = None;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn moving_a_room_tag_keeps_the_room() {
        use super::*;
        let mut p = crate::model::Project::new();
        let level = p.levels[0].id;
        let id = p.add_room(level, DVec2::new(1000.0, 1000.0));
        let plain = serde_json::to_string(&p.rooms[0]).unwrap();
        assert!(!plain.contains("tag"));
        p.move_room_tag(id, DVec2::new(3000.0, 1000.0));
        assert_eq!(p.rooms[0].position, DVec2::new(1000.0, 1000.0));
        assert_eq!(p.rooms[0].tag_at(), DVec2::new(3000.0, 1000.0));
        p.move_joined(&[id], DVec2::new(0.0, 500.0));
        assert_eq!(p.rooms[0].tag_at(), DVec2::new(3000.0, 1500.0));
    }

    #[test]
    fn flipping_a_wall_keeps_openings_in_place() {
        use super::*;
        let mut p = crate::sample_project();
        let (opening, host, along) = p
            .elements
            .iter()
            .find_map(|e| match e.kind {
                Kind::Opening { host, along, .. } => Some((e.id, host, along)),
                _ => None,
            })
            .unwrap();
        let before = p.wall_shape(host).unwrap().point(along);
        p.flip_wall(host);
        let Some(Kind::Opening { along, .. }) = p.element(opening).map(|e| &e.kind) else { panic!() };
        assert!(p.wall_shape(host).unwrap().point(*along).distance(before) < 1.0);
    }

    #[test]
    fn floor_edges_follow_moved_walls() {
        use super::*;
        let mut p = crate::sample_project();
        let area = |p: &crate::model::Project| {
            p.elements
                .iter()
                .find_map(|e| match &e.kind {
                    Kind::Floor { points, .. } => Some(crate::model::polygon_area(points).abs()),
                    _ => None,
                })
                .unwrap()
        };
        let before = area(&p);
        let top = p
            .elements
            .iter()
            .map(|e| e.id)
            .find(|w| matches!(p.element(*w).unwrap().kind, Kind::Wall { .. }) && p.end_points(*w).unwrap().iter().all(|q| q.y > 0.0))
            .unwrap();
        p.move_joined(&[top], DVec2::new(0.0, 1000.0));
        assert!(area(&p) > before + 7_000_000.0);
    }

    #[test]
    fn moving_a_wall_stretches_joined_walls() {
        use super::*;
        let mut p = crate::sample_project();
        let walls: Vec<u64> = p.elements.iter().filter(|e| matches!(e.kind, Kind::Wall { .. })).map(|e| e.id).collect();
        let ends = |p: &crate::model::Project, id| p.end_points(id).unwrap();
        let top = *walls.iter().find(|w| ends(&p, **w).iter().all(|q| q.y > 0.0)).unwrap();
        p.move_joined(&[top], DVec2::new(0.0, 1000.0));
        let corners = ends(&p, top);
        for corner in corners {
            let joined = walls.iter().filter(|w| **w != top && ends(&p, **w).iter().any(|q| q.distance(corner) < 1.0)).count();
            assert_eq!(joined, 1);
        }
    }

    use super::*;

    #[test]
    fn dragging_a_grid_end() {
        let mut p = Project::new();
        p.add_grid(DVec2::ZERO, DVec2::new(1000.0, 0.0));
        let id = p.grids[0].id;
        p.move_end(id, 1, DVec2::new(5000.0, 0.0));
        assert_eq!(p.end_points(id), Some([DVec2::ZERO, DVec2::new(5000.0, 0.0)]));
        p.move_end(id, 1, DVec2::ZERO);
        assert_eq!(p.grids[0].b, DVec2::new(5000.0, 0.0));
    }
}

#[cfg(test)]
mod dimension_tests {
    use super::*;
    use crate::model::Dimension;

    #[test]
    fn angle_between_two_lines() {
        let x = (DVec2::ZERO, DVec2::new(1000.0, 0.0));
        let y = (DVec2::ZERO, DVec2::new(0.0, 1000.0));
        let d = Dimension::angle(1, 1, x, y, DVec2::new(500.0, 0.0), DVec2::new(0.0, 500.0), DVec2::new(300.0, 300.0)).unwrap();
        assert_eq!(d.label().1, "90.0°");
        assert!(d.vertex.distance(DVec2::ZERO) < 1e-6);
        assert!(Dimension::angle(1, 1, x, x, DVec2::ZERO, DVec2::ZERO, DVec2::ZERO).is_none());
    }
}

#[cfg(test)]
mod region_tests {
    use super::*;
    use crate::model::Region;

    #[test]
    fn hatch_stays_inside_and_cloud_bulges_outward() {
        let square = vec![DVec2::ZERO, DVec2::new(1000.0, 0.0), DVec2::new(1000.0, 1000.0), DVec2::new(0.0, 1000.0)];
        let mut r = Region { id: 1, level: 1, points: square, cloud: false };
        let inside = |p: &DVec2| p.x > -1e-6 && p.x < 1000.0 + 1e-6 && p.y > -1e-6 && p.y < 1000.0 + 1e-6;
        let lines = r.hatch(200.0);
        assert!(!lines.is_empty() && lines.iter().flatten().all(inside));
        r.cloud = true;
        assert!(r.hatch(200.0).is_empty());
        assert!(r.outline().iter().any(|p| p.y < -100.0));
        r.points.reverse();
        assert!(r.outline().iter().any(|p| p.y < -100.0));
    }
}
