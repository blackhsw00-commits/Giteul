//! 하위 구성요소의 선택과 수정 화면

use crate::model::{Prism, Project, point_in_polygon};
use crate::nested::under;
use crate::view::{Camera2D, Camera3D};
use crate::{App, Tool, ViewId, tr, trf};
use eframe::egui::{self, Color32, PointerButton, Rect, Shape, Stroke};
use glam::{DVec2, DVec3};

/// 끌어 옮길 때의 간격 (mm)
const STEP: f64 = 10.0;
/// 고른 하위 구성요소의 색. 상위 객체의 파란색과 구분한다.
const ORANGE: Color32 = Color32::from_rgb(255, 159, 10);

impl App {
    /// 고른 하위 구성요소의 (객체, 경로)
    pub(crate) fn part_paths(&self) -> Vec<(u64, &str)> {
        let Some((id, path)) = &self.part else { return vec![] };
        std::iter::once(path).chain(&self.part_more).map(|p| (*id, p.as_str())).collect()
    }

    /// 선택이 바뀌었거나 하위 구성요소가 없어졌으면 하위 선택을 푼다.
    pub(crate) fn check_part(&mut self) {
        let Some((id, path)) = self.part.clone() else {
            self.part_more.clear();
            return;
        };
        if self.selection != [id] {
            self.part = None;
            self.part_more.clear();
            return;
        }
        let parts = self.project.parts(id);
        let exists = |p: &String| parts.iter().any(|x| x.path == *p);
        self.part_more.retain(|p| exists(p) && *p != path);
        if !exists(&path) {
            self.part = (!self.part_more.is_empty()).then(|| (id, self.part_more.remove(0)));
            // 되돌리기 등으로 대상이 사라지면 수정 도구가 상위 객체에 이어서 적용되지 않게 한다.
            if self.part.is_none() && self.tool != Tool::Select {
                self.set_tool(Tool::Select);
            }
        }
    }

    /// 고른 하위 구성요소를 한 번에 바꾼다.
    pub(crate) fn edit_parts(&mut self, change: impl FnOnce(&mut Project, u64, &[String]) -> Result<(), String>) {
        let Some((id, path)) = self.part.clone() else { return };
        let mut paths = vec![path];
        paths.extend(self.part_more.clone());
        let mut next = self.project.clone();
        match change(&mut next, id, &paths) {
            Ok(()) => self.edit(|p| *p = next),
            Err(e) => self.message = e,
        }
        self.check_part();
    }

    /// Shift·Ctrl 클릭으로 같은 객체의 하위 구성요소를 더하거나 뺀다. 처리했으면 true
    pub(crate) fn add_part(&mut self, found: Option<u64>, nest: Option<&str>) -> bool {
        let Some((id, path)) = self.part.clone() else { return false };
        let Some(nest) = nest else { return false };
        let Some(found) = found else { return false };
        if found != id {
            // 다른 객체의 하위 구성요소는 섞어 고르지 않는다. 객체 전체가 더해지는 것도 막는다.
            self.message = tr(
                "Nested components can only be selected together inside one object (Esc to select objects)",
                "하위 구성요소는 한 객체 안에서만 함께 선택할 수 있습니다 (객체를 고르려면 Esc)",
            )
            .into();
            return true;
        }
        // 지금 고른 것과 같은 단계에서 고른다.
        let depth = path.split('/').count();
        let hit = nest.split('/').take(depth).collect::<Vec<_>>().join("/");
        if hit == path {
            self.part = (!self.part_more.is_empty()).then(|| (id, self.part_more.remove(0)));
        } else if let Some(i) = self.part_more.iter().position(|p| *p == hit) {
            self.part_more.remove(i);
        } else {
            self.part_more.push(hit);
        }
        true
    }

    /// 평면의 점에 있는 가장 위의 중첩 형상
    fn part_at(&self, id: u64, p: DVec2) -> Option<String> {
        self.project
            .prisms()
            .into_iter()
            .filter(|s| s.owner == id && s.nest.is_some() && !self.project.part_hidden(s) && point_in_polygon(p, &s.poly))
            .max_by(|a, b| a.z1.total_cmp(&b.z1))
            .and_then(|s| s.nest)
    }

    fn selected_prisms(&self, prisms: &[Prism]) -> Vec<Prism> {
        let paths = self.part_paths();
        let chosen = |s: &&Prism| s.nest.as_deref().is_some_and(|n| paths.iter().any(|p| p.0 == s.owner && under(n, p.1)));
        prisms.iter().filter(chosen).cloned().collect()
    }

    /// 고른 하위 구성요소의 윤곽. 다른 강조 표시 위에 그린다.
    pub(crate) fn draw_parts(&self, painter: &egui::Painter, rect: Rect, cam: &Camera2D) {
        // 숨긴 구성요소는 선택 중이어도 그리지 않는다.
        for s in self.selected_prisms(&self.project.view_prisms()) {
            let points = s.poly.iter().map(|p| cam.to_screen(rect, *p)).collect();
            painter.add(Shape::closed_line(points, Stroke::new(2.5, ORANGE)));
        }
    }

    /// 평면에서의 하위 구성요소 선택, 강조, 끌기. 처리했으면 true
    pub(crate) fn plan_parts(
        &mut self,
        ui: &mut egui::Ui,
        painter: &egui::Painter,
        rect: Rect,
        cam: &Camera2D,
        response: &egui::Response,
    ) -> bool {
        self.check_part();
        let (origin, latest, add) =
            ui.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos(), i.modifiers.shift || i.modifiers.command));
        let at = |p: DVec2| cam.to_screen(rect, p);
        let outline = |prisms: &[Prism], offset: DVec2, color: Color32| {
            for s in prisms {
                painter.add(Shape::closed_line(s.poly.iter().map(|p| at(*p + offset)).collect(), Stroke::new(2.5, color)));
            }
        };
        let chosen = self.selected_prisms(&self.project.prisms());

        if let [id] = self.selection[..] {
            if add && response.clicked() && self.part.is_some() {
                let other = response.interact_pointer_pos().map(|p| cam.to_world(rect, p)).and_then(|p| {
                    let prisms = self.project.prisms();
                    prisms.iter().find(|s| s.owner != id && s.nest.is_some() && point_in_polygon(p, &s.poly)).cloned()
                });
                if let Some(other) =
                    other.filter(|_| response.interact_pointer_pos().is_some_and(|p| self.part_at(id, cam.to_world(rect, p)).is_none()))
                {
                    self.add_part(Some(other.owner), other.nest.as_deref());
                    return true;
                }
            }
            if response.drag_started_by(PointerButton::Primary) && self.part.is_some() {
                if let Some(start) = origin.map(|p| cam.to_world(rect, p)) {
                    if chosen.iter().any(|s| point_in_polygon(start, &s.poly)) {
                        self.part_drag = Some(start.extend(0.0));
                    }
                }
            }
            // 이미 고른 객체를 다시 누르면 하위 구성요소를 고른다.
            if response.clicked() {
                if let Some(p) = response.interact_pointer_pos().map(|p| cam.to_world(rect, p)) {
                    if let Some(nest) = self.part_at(id, p) {
                        if add && self.add_part(Some(id), Some(&nest)) {
                            return true;
                        }
                        let current = self.part.as_ref().filter(|c| c.0 == id).map(|c| c.1.as_str());
                        self.part_more.clear();
                        self.part = crate::nested::drill(current, Some(&nest)).map(|path| (id, path));
                        return true;
                    }
                }
            }
        }
        let Some(start) = self.part_drag else { return false };
        if let Some(now) = latest.map(|p| cam.to_world(rect, p)) {
            let offset = ((now - start.truncate()) / STEP).round() * STEP;
            outline(&chosen, offset, ORANGE);
            if response.drag_stopped() {
                self.part_drag = None;
                if offset != DVec2::ZERO {
                    self.edit_parts(|p, id, paths| {
                        let d = p.part_frame(id).delta(offset);
                        p.move_parts(id, paths, d, 0.0)
                    });
                }
            }
        }
        true
    }

    /// 3D에서 고른 하위 구성요소를 끌어 같은 높이에서 옮긴다. 상위 객체는 끌리지 않는다.
    pub(crate) fn drag_part_3d(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        cam: &Camera3D,
        prisms: &[Prism],
        response: &egui::Response,
    ) -> bool {
        if self.tool != Tool::Select || self.view != ViewId::ThreeD || self.part.is_none() {
            return false;
        }
        let (origin, latest, shift) = ui.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos(), i.modifiers.shift));
        // 상위 객체의 면(기울었으면 기운 면)을 따라 끈다.
        let id = self.part.as_ref().map_or(0, |p| p.0);
        let frame = self.project.part_frame(id);
        let up = frame.up();
        let plane = |p: egui::Pos2, through: DVec3| -> Option<DVec3> {
            let (from, dir): (DVec3, DVec3) = cam.ray(rect, p);
            let t = (through - from).dot(up) / dir.dot(up);
            (dir.dot(up).abs() > 1e-9 && t > 0.0).then(|| from + dir * t)
        };
        if response.drag_started_by(PointerButton::Primary) && !shift {
            if let Some(start) = origin {
                let hit = cam.pick_prism(rect, start, prisms).map(|h| h.1);
                let paths: Vec<(u64, String)> = self.part_paths().iter().map(|p| (p.0, p.1.to_string())).collect();
                let own = hit.filter(|s| s.nest.as_deref().is_some_and(|n| paths.iter().any(|p| p.0 == s.owner && under(n, &p.1))));
                self.part_drag = own.and_then(|s| s.poly.first().map(|q| q.extend(s.z0 + s.lift(*q)))).and_then(|q| plane(start, q));
                // 상위 객체의 다른 부분을 끌어도 객체는 옮기지 않는다.
                if self.part_drag.is_none() && hit.is_some_and(|s| paths.iter().any(|p| p.0 == s.owner)) {
                    return true;
                }
            }
        }
        let Some(start) = self.part_drag else { return false };
        if let Some(now) = latest.and_then(|p| plane(p, start)) {
            let offset = (frame.delta3(now - start).0 / STEP).round() * STEP;
            if let Some(pointer) = latest {
                let text = trf!("Move {}", "이동 {}", crate::model::format_length(offset.length()));
                let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drag part")));
                painter.text(
                    pointer + egui::vec2(14.0, -14.0),
                    egui::Align2::LEFT_BOTTOM,
                    text,
                    egui::FontId::proportional(13.0),
                    Color32::WHITE,
                );
            }
            if response.drag_stopped() {
                self.part_drag = None;
                if offset != DVec2::ZERO {
                    self.edit_parts(|p, id, paths| p.move_parts(id, paths, offset, 0.0));
                }
            }
        }
        true
    }

    /// 수정 도구의 점 입력을 하위 구성요소에 적용한다. 처리했으면 true
    pub(crate) fn click_part_tool(&mut self, p: DVec2) -> bool {
        let last = self.points.last().copied();
        match self.tool {
            Tool::Move | Tool::Copy => {
                let Some(a) = last else {
                    self.points.push(p);
                    return true;
                };
                let d = self.part_local_delta(p - a);
                if self.tool == Tool::Move {
                    self.edit_parts(|pr, id, paths| pr.move_parts(id, paths, d, 0.0));
                    self.set_tool(Tool::Select);
                } else {
                    let multiple = self.copy_multiple;
                    self.copy_parts_with(&[d], multiple);
                }
            }
            Tool::Rotate => {
                if self.points.len() == 2 {
                    let (c, r) = (self.points[0], self.points[1]);
                    let angle = self.part_local_delta(r - c).angle_to(self.part_local_delta(p - c));
                    let c = self.part_local_point(c);
                    self.edit_parts(|pr, id, paths| pr.rotate_parts(id, paths, c, angle));
                    self.set_tool(Tool::Select);
                } else if last.is_none_or(|a| a.distance(p) >= STEP) {
                    self.points.push(p);
                }
            }
            Tool::Mirror => {
                let Some(a) = last else {
                    self.points.push(p);
                    return true;
                };
                if a.distance(p) >= STEP {
                    let Some((id, path)) = self.part.clone() else { return true };
                    let mut paths = vec![path];
                    paths.extend(self.part_more.clone());
                    let mut next = self.project.clone();
                    let result = next.mirror_parts(id, &paths, self.part_local_point(a), self.part_local_delta(p - a));
                    self.take_parts(id, next, result);
                    self.set_tool(Tool::Select);
                }
            }
            Tool::Array => {
                let Some(a) = last else {
                    self.points.push(p);
                    return true;
                };
                if (p - a).length() >= STEP {
                    let d = self.part_local_delta(p - a);
                    let steps: Vec<DVec2> = (1..self.array_count).map(|k| d * f64::from(k as u32)).collect();
                    self.copy_parts_with(&steps, false);
                }
            }
            _ => return false,
        }
        true
    }

    /// 화면의 이동량을 고른 객체의 좌표로 바꾼다.
    fn part_local_delta(&self, d: DVec2) -> DVec2 {
        self.part.as_ref().map_or(d, |p| self.project.part_frame(p.0).delta(d))
    }

    /// 화면의 점을 고른 구성요소 높이의 객체 좌표로 바꾼다.
    fn part_local_point(&self, at: DVec2) -> DVec2 {
        let Some((id, path)) = &self.part else { return at };
        let z = self.project.part_pose(*id, path).map_or(0.0, |p| p.z);
        self.project.part_frame(*id).point(at, z)
    }

    /// 새로 만든 복사본을 고른다.
    fn take_parts(&mut self, id: u64, next: Project, result: Result<Vec<String>, String>) {
        match result {
            Ok(mut new) if !new.is_empty() => {
                self.edit(|p| *p = next);
                self.part = Some((id, new.remove(0)));
                self.part_more = new;
                self.message.clear();
            }
            Ok(_) => {}
            Err(e) => self.message = e,
        }
    }

    fn copy_parts_with(&mut self, steps: &[DVec2], multiple: bool) {
        let Some((id, path)) = self.part.clone() else { return };
        let mut paths = vec![path];
        paths.extend(self.part_more.clone());
        let mut next = self.project.clone();
        let result = next.copy_parts(id, &paths, steps);
        if multiple {
            // 연속 복사는 원본 선택과 기준점을 유지한다.
            match result {
                Ok(_) => self.edit(|p| *p = next),
                Err(e) => self.message = e,
            }
        } else {
            self.take_parts(id, next, result);
            self.set_tool(Tool::Select);
        }
    }

    /// 속성 패널의 수정 도구 단추
    pub(crate) fn part_tools(&mut self, ui: &mut egui::Ui, locked: bool) {
        ui.add_enabled_ui(!locked, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (label, tool) in [
                    (tr("Move", "이동"), Tool::Move),
                    (tr("Copy", "복사"), Tool::Copy),
                    (tr("Rotate", "회전"), Tool::Rotate),
                    (tr("Mirror", "대칭"), Tool::Mirror),
                    (tr("Array", "배열"), Tool::Array),
                ] {
                    if ui.button(label).clicked() {
                        self.set_tool(tool);
                    }
                }
                if ui.button(tr("Delete", "삭제")).clicked() {
                    self.edit_parts(|p, id, paths| p.delete_parts(id, paths));
                }
            });
        });
    }

    /// 여러 하위 구성요소를 골랐을 때의 속성
    pub(crate) fn parts_properties(&mut self, ui: &mut egui::Ui, id: u64) {
        let count = 1 + self.part_more.len();
        ui.strong(trf!("{count} nested components", "하위 구성요소 {count}개"));
        if ui.button(tr("Select Parent (Esc)", "상위 객체 선택 (Esc)")).clicked() {
            self.part = None;
            self.part_more.clear();
            return;
        }
        let locked = self.part_paths().iter().any(|p| self.project.part_locked(id, p.1));
        let mut flags = (None, None);
        ui.horizontal_wrapped(|ui| {
            for (label, value) in [
                (tr("Lock", "잠금"), (Some(true), None)),
                (tr("Unlock", "잠금 해제"), (Some(false), None)),
                (tr("Hide", "숨기기"), (None, Some(true))),
                (tr("Show", "표시"), (None, Some(false))),
            ] {
                if ui.button(label).clicked() {
                    flags = value;
                }
            }
        });
        if flags != (None, None) {
            self.edit_parts(|p, id, paths| {
                p.flag_parts(id, paths, flags.0, flags.1);
                Ok(())
            });
        }
        self.part_tools(ui, locked);
        ui.add_enabled_ui(!locked, |ui| {
            ui.label(tr("Move all by, parent axes (mm)", "함께 이동, 상위 좌표 (mm)"));
            let key = egui::Id::unique("part offset");
            let mut by = ui.data(|d| d.get_temp::<[f64; 3]>(key)).unwrap_or_default();
            ui.horizontal(|ui| {
                for (value, prefix) in by.iter_mut().zip(["X ", "Y ", "Z "]) {
                    ui.add(egui::DragValue::new(value).speed(5.0).prefix(prefix));
                }
            });
            let apply = ui.add_enabled(by != [0.0; 3], egui::Button::new(tr("Apply Move", "이동 적용"))).clicked();
            if apply {
                self.edit_parts(|p, id, paths| p.move_parts(id, paths, DVec2::new(by[0], by[1]), by[2]));
                by = [0.0; 3];
            }
            ui.data_mut(|d| d.insert_temp(key, by));
        });
    }

    /// 객체의 하위 구성요소 목록. 누르면 고르고 Shift·Ctrl 클릭은 더한다.
    pub(crate) fn component_tree(&mut self, ui: &mut egui::Ui, id: u64) {
        let values = self.project.nested_values.get(&id);
        let rows: Vec<(String, usize, String)> = self
            .project
            .parts(id)
            .iter()
            .map(|p| {
                let own = values.and_then(|v| v.get(&p.path));
                let mut label = format!("{} ({})", p.nested.name, p.family.category.label());
                for (on, text) in [
                    (p.nested.shared, tr("shared", "공유")),
                    (crate::nested::is_copy(&p.path), tr("copy", "복사본")),
                    (own.is_some_and(|v| v.locked), tr("locked", "잠김")),
                    (own.is_some_and(|v| v.hidden), tr("hidden", "숨김")),
                ] {
                    if on {
                        label = format!("{label} · {text}");
                    }
                }
                (p.path.clone(), p.depth, label)
            })
            .collect();
        let removed = values.map_or(0, |v| v.iter().filter(|(k, x)| x.removed && !crate::nested::is_copy(k)).count());
        if rows.is_empty() && removed == 0 {
            return;
        }
        ui.separator();
        let add = ui.input(|i| i.modifiers.shift || i.modifiers.command);
        let chosen: Vec<String> = self.part_paths().iter().filter(|p| p.0 == id).map(|p| p.1.to_string()).collect();
        egui::CollapsingHeader::new(trf!("Nested Components ({})", "하위 구성요소 ({})", rows.len())).id_salt("nested tree").show(
            ui,
            |ui| {
                for (path, depth, label) in rows.iter().take(200) {
                    let row = ui.selectable_label(chosen.contains(path), format!("{}{label}", "    ".repeat(*depth)));
                    if row.clicked() {
                        if add && self.part.as_ref().is_some_and(|p| p.0 == id) {
                            self.add_part(Some(id), Some(path));
                        } else {
                            self.part = Some((id, path.clone()));
                            self.part_more.clear();
                        }
                    }
                }
                if rows.len() > 200 {
                    ui.label(trf!("{} more: click them in the 3D view", "{}개 더 있음: 3D 화면에서 클릭하십시오", rows.len() - 200));
                }
                if removed > 0 && ui.button(trf!("Restore deleted ({removed})", "삭제한 항목 복원 ({removed})")).clicked() {
                    self.edit(|p| p.restore_parts(id));
                }
            },
        );
    }
}
