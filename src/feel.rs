//! 조작감: 미리 강조, Tab 순환, 끌어서 이동·복사, 방향키 이동, 최근 파일, 파일 끌어 놓기.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Align2, Color32, FontId, Key, Modifiers, PointerButton, Rect, Shape, Stroke, Vec2};
use glam::{DVec2, DVec3};

use crate::{
    Action, App, ViewId,
    model::{Kind, Prism, Project},
    theme, tr, trf,
    view::{Camera2D, Camera3D},
};

const HOVER: Color32 = Color32::from_rgb(110, 190, 255);

fn tooltip(painter: &egui::Painter, pointer: egui::Pos2, text: String) {
    // 치수 글자에 가려지지 않게 맨 위 층에 그린다.
    let painter = painter.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("hovertip")));
    let galley = painter.layout_no_wrap(text, FontId::proportional(13.0), theme::TEXT);
    let at = pointer + Vec2::new(16.0, 18.0);
    painter.rect_filled(Rect::from_min_size(at, galley.size()).expand(5.0), 6.0, Color32::from_rgb(44, 44, 46));
    painter.galley(at, galley, theme::TEXT);
}

/// 마주 보는 두 화살표 아이콘. outward 방향을 가리킨다. 눌렀으면 true.
fn flip_icon(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    response: &egui::Response,
    at: egui::Pos2,
    along: Vec2,
    outward: Vec2,
    hint: &str,
) -> bool {
    let over = ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| p.distance(at) < 11.0) && response.contains_pointer();
    let color = if over { HOVER } else { Color32::from_rgb(10, 132, 255) };
    painter.circle_filled(at, 10.0, Color32::from_rgb(44, 44, 46));
    for side in [-1.0_f32, 1.0] {
        let base = at + along * side * 3.0;
        let tip = base + outward * side * 6.0;
        let tail = base - outward * side * 6.0;
        painter.line_segment([tail, tip], Stroke::new(1.5, color));
        painter.line_segment([tip, tip - outward * side * 4.0 + along * 2.5], Stroke::new(1.5, color));
        painter.line_segment([tip, tip - outward * side * 4.0 - along * 2.5], Stroke::new(1.5, color));
    }
    if over {
        ui.set_cursor_icon(egui::CursorIcon::PointingHand);
        tooltip(painter, at, hint.to_string());
    }
    over && response.clicked()
}

const REVEAL: Color32 = Color32::from_rgb(255, 69, 255);

/// 3D에서 한 객체의 모서리를 그린다.
fn draw_edges(painter: &egui::Painter, rect: Rect, cam: &Camera3D, prisms: &[Prism], id: u64, color: Color32) {
    let line = |a: DVec3, b: DVec3| {
        if let (Some(a), Some(b)) = (cam.project(rect, a), cam.project(rect, b)) {
            painter.line_segment([a, b], Stroke::new(1.5, color));
        }
    };
    for s in prisms.iter().filter(|s| s.owner == id) {
        let (bottom, top) = (&s.poly, s.top_poly());
        let line = |a: DVec3, b: DVec3| line(a + DVec3::Z * s.lift(a.truncate()), b + DVec3::Z * s.lift(b.truncate()));
        for i in 0..bottom.len() {
            let j = (i + 1) % bottom.len();
            if s.draws_edge(i) {
                line(bottom[i].extend(s.z0), bottom[j].extend(s.z0));
                line(top[i].extend(s.z1), top[j].extend(s.z1));
            }
            if s.draws_post(i) {
                line(bottom[i].extend(s.z0), top[i].extend(s.z1));
            }
        }
    }
}

/// 광선이 높이 z의 수평면과 만나는 점. 거의 평행하거나 뒤쪽이면 없다.
fn on_plane(origin: DVec3, dir: DVec3, z: f64) -> Option<DVec2> {
    let t = (z - origin.z) / dir.z;
    (dir.z.abs() > 0.05 && t > 0.0).then(|| (origin + dir * t).truncate())
}

/// 방향키가 3D 화면에서 가리키는 것에 가장 가까운 평면 축
pub(crate) fn screen_axis(x: f64, y: f64, yaw: f64) -> DVec2 {
    let right = DVec2::new(-yaw.sin(), yaw.cos());
    let away = DVec2::new(-yaw.cos(), -yaw.sin());
    let v = right * x + away * y;
    if v.x.abs() >= v.y.abs() { DVec2::new(v.x.signum(), 0.0) } else { DVec2::new(0.0, v.y.signum()) }
}

/// 끌어 옮길 때의 이동량. 화면 배율에 맞춘 간격으로 맞추고, ortho면 한 축만 움직인다.
pub(crate) fn drag_offset(from: DVec2, to: DVec2, scale: f64, ortho: bool) -> DVec2 {
    let step = if scale > 0.2 {
        10.0
    } else if scale > 0.02 {
        100.0
    } else {
        500.0
    };
    let mut d = to - from;
    if ortho {
        if d.x.abs() >= d.y.abs() { d.y = 0.0 } else { d.x = 0.0 }
    }
    (d / step).round() * step
}

/// 객체의 평면 외곽선. 강조와 이동 미리보기에 쓴다.
fn outlines(p: &Project, id: u64) -> Vec<Vec<DVec2>> {
    let closed = |mut v: Vec<DVec2>| {
        v.extend(v.first().copied());
        v
    };
    let cross = |c: DVec2| vec![vec![c - DVec2::X * 200.0, c + DVec2::X * 200.0], vec![c - DVec2::Y * 200.0, c + DVec2::Y * 200.0]];
    if let Some(e) = p.element(id) {
        return match &e.kind {
            Kind::Wall { .. } => p.wall_shape(id).map(|s| vec![closed(s.footprint())]).unwrap_or_default(),
            Kind::Floor { points, .. } | Kind::Roof { points, .. } | Kind::Pad { points, .. } => vec![closed(points.clone())],
            _ => p.prisms().into_iter().filter(|s| s.owner == id).map(|s| closed(s.poly)).collect(),
        };
    }
    if let Some(g) = p.grids.iter().find(|g| g.id == id) {
        return vec![vec![g.a, g.b]];
    }
    if let Some(s) = p.sections.iter().find(|s| s.id == id) {
        return vec![vec![s.a, s.b]];
    }
    if let Some(l) = p.lines.iter().find(|l| l.id == id) {
        return vec![vec![l.a, l.b]];
    }
    if let Some(d) = p.dimensions.iter().find(|d| d.id == id) {
        return d.segments().into_iter().map(|s| s.to_vec()).collect();
    }
    if let Some(r) = p.regions.iter().find(|r| r.id == id) {
        return vec![r.outline()];
    }
    p.notes
        .iter()
        .find(|n| n.id == id)
        .map(|n| n.position)
        .or_else(|| p.rooms.iter().find(|r| r.id == id).map(|r| r.position))
        .or_else(|| p.spots.iter().find(|s| s.id == id).map(|s| s.position))
        .map(cross)
        .unwrap_or_default()
}

impl App {
    fn describe(&self, id: u64) -> String {
        if let Some(e) = self.project.element(id) {
            let category = self.project.category_of(e).label();
            return match self.project.ty(e.type_id) {
                Some(t) => format!("{category} : {} : {}", t.family, t.name),
                None => category.to_string(),
            };
        }
        let p = &self.project;
        if p.grids.iter().any(|g| g.id == id) {
            tr("Grid", "그리드")
        } else if p.dimensions.iter().any(|d| d.id == id) {
            tr("Dimension", "치수")
        } else if p.sections.iter().any(|d| d.id == id) {
            tr("Section", "단면")
        } else if p.lines.iter().any(|d| d.id == id) {
            tr("Line", "선")
        } else if p.notes.iter().any(|d| d.id == id) {
            tr("Text", "문자")
        } else if p.rooms.iter().any(|d| d.id == id) {
            tr("Room", "룸")
        } else {
            tr("Annotation", "주석")
        }
        .to_string()
    }

    /// 커서 아래에서 index번째 객체와 겹친 객체 수
    fn pick(&mut self, level: u64, at: DVec2, tol: f64, index: usize) -> (Option<u64>, usize) {
        if index == 0 {
            return (self.hit(level, at, tol), 1);
        }
        let saved = self.hidden.clone();
        let mut found = Vec::new();
        while let Some(id) = self.hit(level, at, tol) {
            if found.contains(&id) {
                break;
            }
            found.push(id);
            self.hidden.insert(id);
        }
        self.hidden = saved;
        (found.get(index % found.len().max(1)).copied(), found.len())
    }

    /// Tab으로 고른 순번을 반영한 커서 아래 객체
    pub(crate) fn under_cursor(&mut self, level: u64, at: DVec2, tol: f64) -> Option<u64> {
        let index = self.tab_pick.map_or(0, |t| t.1);
        self.pick(level, at, tol, index).0
    }

    /// 선택 도구의 미리 강조, Tab, 끌어서 이동. 객체를 끌고 있으면 true.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn pointer_feel(
        &mut self,
        ui: &mut egui::Ui,
        painter: &egui::Painter,
        rect: Rect,
        cam: &Camera2D,
        level: u64,
        response: &egui::Response,
        busy: bool,
    ) -> bool {
        let (pointer, origin, shift, command) =
            ui.input(|i| (i.pointer.hover_pos(), i.pointer.press_origin(), i.modifiers.shift, i.modifiers.command));
        let tol = 6.0 / cam.scale;
        let draw = |lines: Vec<Vec<DVec2>>, offset: DVec2, stroke: Stroke| {
            for line in lines {
                painter.add(Shape::line(line.into_iter().map(|p| cam.to_screen(rect, p + offset)).collect(), stroke));
            }
        };

        // 끌기 시작: 선택한 객체를 잡으면 이동한다. 선택하지 않은 문·창·구성요소도 바로 잡는다.
        if response.drag_started_by(PointerButton::Primary) && !busy {
            if let Some(start) = origin.map(|p| cam.to_world(rect, p)) {
                if let Some(id) = self.under_cursor(level, start, tol) {
                    let small = self
                        .project
                        .element(id)
                        .is_some_and(|e| matches!(e.kind, Kind::Opening { .. } | Kind::Component { .. } | Kind::Column { .. }));
                    if !self.selection.contains(&id) && small && !shift && !command {
                        self.selection = self.project.expand(&[id]);
                    }
                    if self.selection.contains(&id) && !self.project.pinned.contains(&id) {
                        self.moving = Some(start);
                    }
                }
            }
        }
        if let Some(start) = self.moving {
            if let Some(now) = ui.input(|i| i.pointer.latest_pos()).map(|p| cam.to_world(rect, p)) {
                let offset = drag_offset(start, now, cam.scale, shift);
                let ids = self.selection.clone();
                for id in &ids {
                    draw(outlines(&self.project, *id), offset, Stroke::new(1.5, HOVER));
                }
                let at = cam.to_screen(rect, now) + Vec2::new(16.0, -16.0);
                let text = if command {
                    trf!("Copy {:.0}", "복사 {:.0}", offset.length())
                } else {
                    trf!("Move {:.0}", "이동 {:.0}", offset.length())
                };
                painter.text(at, Align2::LEFT_BOTTOM, text, FontId::proportional(13.0), HOVER);
                if response.drag_stopped() && offset != DVec2::ZERO {
                    self.move_by(&ids, offset, command);
                }
            }
            ui.set_cursor_icon(egui::CursorIcon::Move);
            if !ui.input(|i| i.pointer.primary_down()) {
                self.moving = None;
            }
            return true;
        }

        if busy || ui.input(|i| i.pointer.any_down()) {
            return false;
        }
        let Some(pointer) = pointer.filter(|p| rect.contains(*p) && response.contains_pointer()) else {
            self.tab_pick = None;
            return false;
        };
        if self.tab_pick.is_some_and(|t| t.0.distance(pointer) > 4.0) {
            self.tab_pick = None;
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab)) {
            let index = self.tab_pick.map_or(0, |t| t.1);
            self.tab_pick = Some((pointer, index + 1));
            ui.memory_mut(|m| {
                if let Some(focused) = m.focused() {
                    m.surrender_focus(focused);
                }
            });
        }
        let index = self.tab_pick.map_or(0, |t| t.1);
        // 메뉴가 열려 있으면 설명 풍선을 띄우지 않는다.
        if egui::Popup::is_any_open(ui.ctx()) {
            return false;
        }
        if let (Some(id), count) = self.pick(level, cam.to_world(rect, pointer), tol, index) {
            draw(outlines(&self.project, id), DVec2::ZERO, Stroke::new(2.0, HOVER));
            let mut text = self.describe(id);
            if count > 1 {
                text = format!("{text}  ({}/{count})", index % count + 1);
            }
            tooltip(painter, pointer, text);
            ui.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        false
    }

    /// 현재 뷰의 표시 설정을 저장하는 이름
    pub(crate) fn view_key(&self) -> Option<String> {
        match self.view {
            ViewId::ThreeD => Some("3d".into()),
            ViewId::Elevation(i) => Some(format!("elev{i}")),
            ViewId::Section(id) => Some(format!("sec{id}")),
            ViewId::Plan(level, id) => Some(format!("plan{level}-{id}")),
            _ => None,
        }
    }

    /// 3D·입면·단면에서 커서 아래 객체의 모서리를 강조한다.
    pub(crate) fn hover_3d(&mut self, ui: &mut egui::Ui, rect: Rect, cam: &Camera3D, prisms: &[Prism], response: &egui::Response) {
        let magenta = ui.painter_at(rect);
        for &id in &self.revealed {
            draw_edges(&magenta, rect, cam, prisms, id, REVEAL);
        }
        if self.tool != crate::Tool::Select
            || ui.input(|i| i.pointer.any_down())
            || !response.contains_pointer()
            || egui::Popup::is_any_open(ui.ctx())
        {
            return;
        }
        let Some(pointer) = ui.input(|i| i.pointer.hover_pos()).filter(|p| rect.contains(*p)) else { return };
        let Some(id) = cam.pick(rect, pointer, prisms) else { return };
        let painter = ui.painter_at(rect);
        draw_edges(&painter, rect, cam, prisms, id, HOVER);
        tooltip(&painter, pointer, self.describe(id));
        ui.set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    /// 선택한 객체만 감싸는 단면 상자로 3D 뷰를 연다 (레빗의 선택 상자).
    pub(crate) fn selection_box(&mut self) {
        let points: Vec<DVec3> = self
            .project
            .prisms()
            .iter()
            .filter(|s| self.selection.contains(&s.owner))
            .flat_map(|s| s.poly.iter().flat_map(|p| [p.extend(s.z0), p.extend(s.z1)]))
            .collect();
        let Some(&first) = points.first() else {
            self.message = tr("Select model elements first", "모델 객체를 먼저 선택하십시오").into();
            return;
        };
        let (lo, hi) = points.iter().fold((first, first), |(a, b), p| (a.min(*p), b.max(*p)));
        let margin = DVec3::splat(500.0);
        let mut view = self.project.view_settings.get("3d").copied().unwrap_or_default();
        view.section_box = Some([lo - margin, hi + margin]);
        self.edit(|p| p.view_settings.insert("3d".into(), view));
        self.open_view(ViewId::ThreeD);
        self.need_fit = false;
        self.cam3.target = (lo + hi) / 2.0;
        self.cam3.distance = ((hi - lo).length() * 2.2).max(4000.0);
    }

    /// 객체를 골라야 하는 도구는 커서 아래 객체를 미리 강조한다.
    pub(crate) fn highlight_target(&self, painter: &egui::Painter, rect: Rect, cam: &Camera2D, level: u64, at: DVec2) {
        use crate::Tool;
        let of_element = |id: Option<u64>| id.map(|id| outlines(&self.project, id)).unwrap_or_default();
        // 클릭했을 때 실제로 골라지는 대상을 그대로 보여 준다.
        let lines = match self.tool {
            Tool::Align if self.points.is_empty() => {
                self.project.reference_line(level, at, 250.0).map(|(a, b)| vec![vec![a, b]]).unwrap_or_default()
            }
            Tool::Align | Tool::Split | Tool::Offset | Tool::Extend | Tool::Trim => of_element(self.wall_at(level, at)),
            Tool::Match => of_element(self.hit(level, at, 250.0)),
            Tool::AngleDim if self.points.len() < 2 => self.centerline_at(level, at, 150.0).map(|c| vec![c.points()]).unwrap_or_default(),
            Tool::RadiusDim => self.centerline_at(level, at, 150.0).filter(|c| c.is_arc()).map(|c| vec![c.points()]).unwrap_or_default(),
            _ => return,
        };
        for line in lines {
            painter.add(Shape::line(line.into_iter().map(|p| cam.to_screen(rect, p)).collect(), Stroke::new(2.0, HOVER)));
        }
    }

    /// 선택한 직선 벽 바깥쪽의 뒤집기 아이콘. 눌렀으면 true.
    pub(crate) fn flip_handle(
        &mut self,
        ui: &mut egui::Ui,
        painter: &egui::Painter,
        rect: Rect,
        cam: &Camera2D,
        response: &egui::Response,
    ) -> bool {
        let [id] = self.selection[..] else { return false };
        if self.project.pinned.contains(&id) || !matches!(self.project.element(id).map(|e| &e.kind), Some(Kind::Wall { .. })) {
            return false;
        }
        let Some(s) = self.project.wall_shape(id) else { return false };
        let middle = s.length / 2.0;
        // 그리는 방향의 왼쪽이 외부. 임시 치수와 겹치지 않게 1/4 지점에 둔다.
        let at = cam.to_screen(rect, s.point(s.length / 4.0));
        let ahead = cam.to_screen(rect, s.point(s.length / 4.0 + middle.min(100.0)));
        let along = (ahead - at).normalized();
        let outward = Vec2::new(along.y, -along.x);
        let at = at + outward * 22.0;
        if flip_icon(ui, painter, response, at, along, outward, tr("Flip wall (Space)", "벽 뒤집기 (Space)")) {
            self.edit(|p| p.flip_wall(id));
            return true;
        }
        false
    }

    /// 선택한 문·창의 안팎·좌우 뒤집기 아이콘. 눌렀으면 true.
    pub(crate) fn opening_handles(
        &mut self,
        ui: &mut egui::Ui,
        painter: &egui::Painter,
        rect: Rect,
        cam: &Camera2D,
        response: &egui::Response,
    ) -> bool {
        let [id] = self.selection[..] else { return false };
        if self.project.pinned.contains(&id) {
            return false;
        }
        let Some(Kind::Opening { host, along: offset, flip, .. }) = self.project.element(id).map(|e| e.kind.clone()) else { return false };
        let Some(s) = self.project.wall_shape(host) else { return false };
        let center = cam.to_screen(rect, s.point(offset));
        let along = (cam.to_screen(rect, s.point(offset + 100.0)) - center).normalized();
        let left = Vec2::new(along.y, -along.x);
        // 아이콘은 문·창이 향하는 쪽에 둔다.
        let outward = if flip { -left } else { left };
        let facing =
            flip_icon(ui, painter, response, center + outward * 52.0, along, outward, tr("Flip facing (Space)", "안팎 뒤집기 (Space)"));
        let hand = flip_icon(ui, painter, response, center + outward * 52.0 + along * 26.0, outward, along, tr("Flip hand", "좌우 뒤집기"));
        if facing || hand {
            self.edit(|p| {
                if let Some(Kind::Opening { flip, hand: side, .. }) = p.element_mut(id).map(|e| &mut e.kind) {
                    *flip ^= facing;
                    *side ^= hand;
                }
            });
        }
        facing || hand
    }

    /// 그리는 중의 우클릭 메뉴
    pub(crate) fn drawing_actions(&mut self, ui: &mut egui::Ui) {
        use crate::{Action, Tool};
        ui.set_min_width(200.0);
        let item = |ui: &mut egui::Ui, label: &str, key: &str| {
            let clicked = ui.add(egui::Button::new(label).shortcut_text(key)).clicked();
            if clicked {
                ui.close();
            }
            clicked
        };
        if item(ui, tr("Undo Last Point", "마지막 점 취소"), "Backspace") {
            self.points.pop();
            self.typed.clear();
        }
        if matches!(
            self.tool,
            Tool::Floor | Tool::Ceiling | Tool::Roof | Tool::Pad | Tool::FilledRegion | Tool::Cloud | Tool::Railing | Tool::Measure
        ) && item(ui, tr("Finish", "완료"), "Enter")
        {
            self.apply(Action::Finish);
        }
        if item(ui, tr("Cancel", "취소"), "Esc") {
            self.apply(Action::Cancel);
        }
    }

    /// 이동·복사·회전·대칭의 결과를 클릭 전에 윤곽선으로 보여 준다.
    pub(crate) fn edit_preview(&self, painter: &egui::Painter, rect: Rect, cam: &Camera2D, to: DVec2) {
        use crate::Tool;
        let map: Box<dyn Fn(DVec2) -> DVec2> = match (self.tool, &self.points[..]) {
            (Tool::Move | Tool::Copy, &[a]) => Box::new(move |q| q + to - a),
            (Tool::Rotate, &[c, r]) => {
                let angle = DVec2::from_angle((r - c).angle_to(to - c));
                Box::new(move |q| c + angle.rotate(q - c))
            }
            (Tool::Mirror, &[a]) if a.distance(to) >= 10.0 => {
                let n = (to - a).normalize();
                Box::new(move |q| a + n * (q - a).dot(n) * 2.0 - (q - a))
            }
            _ => return,
        };
        // 실제 명령을 복사본에 적용해 보여 준다. 문·창은 벽을 따라서만 움직인다.
        let mut ghost = self.project.clone();
        let mut ids = self.selection.clone();
        match self.tool {
            Tool::Move => ghost.move_joined(&ids, to - self.points[0]),
            Tool::Copy | Tool::Mirror => {
                ids = ghost.duplicate(&ids);
                ghost.transform(&ids, map);
            }
            _ => ghost.transform(&ids, map),
        }
        for id in ids {
            for line in outlines(&ghost, id) {
                painter.add(Shape::line(line.into_iter().map(|p| cam.to_screen(rect, p)).collect(), Stroke::new(1.5, HOVER)));
            }
        }
    }

    /// 회전 도구에 각도를 입력하고 Enter를 누르면 그만큼 돌린다 (반시계가 +).
    pub(crate) fn typed_rotation(&mut self, enter: bool) -> bool {
        if self.tool != crate::Tool::Rotate || self.typed.is_empty() {
            return false;
        }
        let (Some(&center), Ok(degrees)) = (self.points.first(), self.typed.parse::<f64>()) else { return false };
        if enter {
            let angle = DVec2::from_angle(degrees.to_radians());
            let ids = self.selection.clone();
            self.edit(|p| p.transform(&ids, |q| center + angle.rotate(q - center)));
            self.set_tool(crate::Tool::Select);
        }
        true
    }

    /// 3D에서 선택한 객체를 잡아 끌면 수평으로 옮긴다 (Ctrl 복사). 옮기는 중이면 true.
    pub(crate) fn drag_3d(&mut self, ui: &mut egui::Ui, rect: Rect, cam: &Camera3D, prisms: &[Prism], response: &egui::Response) -> bool {
        if self.tool != crate::Tool::Select {
            self.moving3 = None;
            return false;
        }
        let (origin, latest, shift, command, down) = ui.input(|i| {
            (i.pointer.press_origin(), i.pointer.latest_pos(), i.modifiers.shift, i.modifiers.command, i.pointer.primary_down())
        });
        if response.drag_started_by(PointerButton::Primary) && !shift {
            if let Some(start) = origin {
                let hit = cam.pick(rect, start, prisms).filter(|id| self.selection.contains(id) && !self.project.pinned.contains(id));
                let z = hit.and_then(|id| prisms.iter().filter(|s| s.owner == id).map(|s| s.z0).min_by(f64::total_cmp));
                let (from, dir) = cam.ray(rect, start);
                self.moving3 = z.and_then(|z| on_plane(from, dir, z).map(|p| p.extend(z)));
            }
        }
        let Some(start) = self.moving3 else { return false };
        let Some(pointer) = latest else { return true };
        let (from, dir) = cam.ray(rect, pointer);
        if let Some(now) = on_plane(from, dir, start.z) {
            let offset = ((now - start.truncate()) / 100.0).round() * 100.0;
            let ids = self.selection.clone();
            let mut ghost = self.project.clone();
            let shown = if command {
                let new = ghost.duplicate(&ids);
                ghost.transform(&new, |q| q + offset);
                new
            } else {
                ghost.move_joined(&ids, offset);
                ids.clone()
            };
            // 3D 화면은 나중에 그려지므로 그 위 층에 그린다.
            let painter =
                ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drag3d"))).with_clip_rect(rect);
            let moved = ghost.prisms();
            for id in shown {
                draw_edges(&painter, rect, cam, &moved, id, HOVER);
            }
            let text = if command {
                trf!("Copy {}", "복사 {}", crate::model::format_length(offset.length()))
            } else {
                trf!("Move {}", "이동 {}", crate::model::format_length(offset.length()))
            };
            tooltip(&painter, pointer, text);
            if response.drag_stopped() && offset != DVec2::ZERO {
                self.move_by(&ids, offset, command);
            }
        }
        ui.set_cursor_icon(egui::CursorIcon::Move);
        if !down {
            self.moving3 = None;
        }
        true
    }

    /// 탐색기에서 이름을 바꿀 수 있는 뷰의 현재 이름
    pub(crate) fn editable_name(&self, view: ViewId) -> Option<String> {
        match view {
            ViewId::Plan(level, 0) => self.project.level(level).map(|l| l.name.clone()),
            ViewId::Plan(_, id) => self.project.plan_views.iter().find(|v| v.id == id).map(|v| v.name.clone()),
            ViewId::Section(id) => self.project.sections.iter().find(|x| x.id == id).map(|x| x.name.clone()),
            ViewId::Sheet(id) => self.project.sheets.iter().find(|x| x.id == id).map(|x| x.name.clone()),
            _ => None,
        }
    }

    pub(crate) fn rename_view(&mut self, view: ViewId, name: &str) {
        let name = name.trim().to_string();
        if name.is_empty() || self.editable_name(view).as_deref() == Some(&name) {
            return;
        }
        let p = &self.project;
        let taken = match view {
            ViewId::Plan(_, 0) => p.levels.iter().any(|l| l.name == name),
            ViewId::Plan(..) => p.plan_views.iter().any(|v| v.name == name),
            ViewId::Section(_) => p.sections.iter().any(|x| x.name == name),
            _ => false,
        };
        if taken {
            self.message = trf!("The name is already used: {name}", "이미 있는 이름입니다: {name}");
            return;
        }
        self.edit(|p| {
            let target = match view {
                ViewId::Plan(level, 0) => p.levels.iter_mut().find(|l| l.id == level).map(|l| &mut l.name),
                ViewId::Plan(_, id) => p.plan_views.iter_mut().find(|v| v.id == id).map(|v| &mut v.name),
                ViewId::Section(id) => p.sections.iter_mut().find(|x| x.id == id).map(|x| &mut x.name),
                ViewId::Sheet(id) => p.sheets.iter_mut().find(|x| x.id == id).map(|x| &mut x.name),
                _ => None,
            };
            if let Some(target) = target {
                *target = name;
            }
        });
    }

    /// 탐색기에서 단면·시트·복제한 평면 뷰를 지운다.
    pub(crate) fn delete_view(&mut self, view: ViewId) {
        match view {
            ViewId::Plan(_, id) if id != 0 => self.edit(|p| p.plan_views.retain(|v| v.id != id)),
            ViewId::Section(id) => self.edit(|p| p.delete(&[id])),
            ViewId::Sheet(id) => self.edit(|p| p.sheets.retain(|s| s.id != id)),
            _ => return,
        }
        self.selection.retain(|s| view != ViewId::Section(*s));
        self.drop_missing_views();
    }

    /// 뷰 아래 조절 막대: 축척, 임시 숨기기/격리, 숨긴 요소 보기, 가시성, 확대.
    pub(crate) fn view_control(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.horizontal(|ui| {
            if let ViewId::Plan(level, variant) = self.view {
                let mut view = self.project.plan_settings(level, variant);
                let old = view.scale;
                egui::ComboBox::from_id_salt("view_scale").width(70.0).selected_text(format!("1:{old:.0}")).show_ui(ui, |ui| {
                    for scale in [20.0, 50.0, 100.0, 200.0, 500.0, 1000.0] {
                        ui.selectable_value(&mut view.scale, scale, format!("1:{scale:.0}"));
                    }
                });
                if view.scale != old {
                    self.edit(|p| p.set_plan_settings(view));
                }
            }
            let chosen = !self.selection.is_empty();
            ui.menu_button(tr("Hide/Isolate", "숨기기/격리"), |ui| {
                for (label, action) in [
                    (tr("Hide Element (HH)", "요소 숨기기 (HH)"), Action::Hide),
                    (tr("Isolate Element (HI)", "요소 격리 (HI)"), Action::Isolate),
                    (tr("Hide Category (HC)", "분류 숨기기 (HC)"), Action::HideCategory),
                    (tr("Isolate Category (IC)", "분류 격리 (IC)"), Action::IsolateCategory),
                ] {
                    if ui.add_enabled(chosen, egui::Button::new(label)).clicked() {
                        actions.push(action);
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button(tr("Reset Temporary Hide (HR)", "임시 숨김 해제 (HR)")).clicked() {
                    actions.push(Action::Unhide);
                    ui.close();
                }
            });
            if ui.selectable_label(self.reveal, tr("Reveal Hidden", "숨긴 요소 보기")).clicked() {
                actions.push(Action::RevealHidden);
            }
            if ui.button(tr("Visibility", "가시성")).clicked() {
                actions.push(Action::Visibility);
            }
            if ui.button(tr("Zoom Fit", "전체 보기")).clicked() {
                actions.push(Action::Fit);
            }
        });
    }

    /// 임시 숨김은 하늘색, 숨긴 요소 보기는 자홍색 테두리로 알린다.
    pub(crate) fn visibility_frame(&self, ui: &egui::Ui, area: Rect) {
        let temporary = self.hidden.iter().any(|id| !self.by_category.contains(id));
        let (color, label) = if self.reveal {
            (REVEAL, tr("Reveal Hidden Elements (RH)", "숨긴 요소 보기 (RH)"))
        } else if temporary {
            (Color32::from_rgb(100, 210, 255), tr("Temporary Hide/Isolate (HR)", "임시 숨기기/격리 (HR)"))
        } else {
            return;
        };
        let painter = ui.painter();
        painter.rect_stroke(area, 12.0, Stroke::new(2.0, color), egui::StrokeKind::Inside);
        painter.text(
            area.left_bottom() + egui::vec2(12.0, -8.0),
            egui::Align2::LEFT_BOTTOM,
            label,
            egui::FontId::proportional(13.0),
            color,
        );
    }

    pub(crate) fn draw_revealed(&self, painter: &egui::Painter, rect: Rect, cam: &Camera2D) {
        for &id in &self.revealed {
            for line in outlines(&self.project, id) {
                painter.add(egui::Shape::line(line.iter().map(|p| cam.to_screen(rect, *p)).collect(), Stroke::new(1.5, REVEAL)));
            }
        }
    }

    pub(crate) fn remember_zoom(&mut self) {
        if let ViewId::Plan(level, _) = self.view {
            if let Some(&cam) = self.cam2.get(&level) {
                self.zoom_history.push((level, cam));
                let extra = self.zoom_history.len().saturating_sub(20);
                self.zoom_history.drain(..extra);
            }
        }
    }

    pub(crate) fn zoom_out(&mut self) {
        match self.view {
            ViewId::Plan(level, _) => {
                self.remember_zoom();
                if let Some(cam) = self.cam2.get_mut(&level) {
                    cam.scale /= 2.0;
                }
            }
            _ => self.cam3.zoom(0.5),
        }
    }

    pub(crate) fn zoom_previous(&mut self) {
        let ViewId::Plan(level, _) = self.view else { return };
        if let Some(i) = self.zoom_history.iter().rposition(|z| z.0 == level) {
            let (_, cam) = self.zoom_history.remove(i);
            self.cam2.insert(level, cam);
        }
    }

    /// HC는 선택한 분류를 임시로 숨기고, IC는 그 분류만 남긴다.
    pub(crate) fn hide_category(&mut self, isolate: bool) {
        let (same, other) = split_by_category(&self.project, &self.selection);
        if same.is_empty() {
            return;
        }
        if isolate {
            // 문·창은 호스트 벽 위에 그려지므로 벽을 남긴다.
            let p = &self.project;
            let hosts: Vec<u64> = same
                .iter()
                .filter_map(|id| p.element(*id))
                .filter_map(|e| match e.kind {
                    crate::model::Kind::Opening { host, .. } => Some(host),
                    _ => None,
                })
                .collect();
            self.hidden = other.into_iter().filter(|id| !hosts.contains(id)).collect();
        } else {
            self.hidden.extend(same);
            self.selection.clear();
        }
    }

    /// VH: 선택한 분류를 이 뷰의 가시성에서 끈다.
    pub(crate) fn hide_category_in_view(&mut self) {
        let Some(key) = self.view_key() else { return };
        let mut view = self.project.view_settings.get(&key).copied().unwrap_or_default();
        for e in self.selection.iter().filter_map(|id| self.project.element(*id)) {
            let category = self.project.category_of(e);
            if let Some(i) = crate::commands::CATEGORIES.iter().position(|c| *c == category) {
                view.hidden |= 1 << i;
            }
        }
        self.edit(|p| p.view_settings.insert(key, view));
        self.selection.clear();
    }

    pub(crate) fn move_by(&mut self, ids: &[u64], offset: DVec2, copy: bool) {
        if copy {
            self.selection = self.edit(|p| {
                let new = p.duplicate(ids);
                p.transform(&new, |q| q + offset);
                new
            });
        } else {
            self.edit(|p| p.move_joined(ids, offset));
        }
    }

    // ------------------------------------------------------------ 파일

    pub(crate) fn note_recent(&mut self, path: &Path) {
        self.settings.recent.retain(|p| p != path);
        self.settings.recent.insert(0, path.to_path_buf());
        self.settings.recent.truncate(8);
        // 저장에 실패해도 작업에는 지장이 없다.
        let _ = self.settings.save(&crate::output_dir());
    }

    pub(crate) fn open_path(&mut self, path: PathBuf) {
        match Project::load(&path) {
            Ok(p) if !p.levels.is_empty() => {
                self.note_recent(&path);
                self.replace_project(p, Some(path));
            }
            Ok(_) => self.message = tr("The file has no levels", "레벨이 없는 파일입니다").into(),
            Err(e) => self.message = trf!("Open failed: {e}", "열기 실패: {e}"),
        }
    }

    /// 창에 끌어다 놓은 .gtl을 연다.
    pub(crate) fn dropped_files(&mut self, ctx: &egui::Context) {
        let path = ctx.input(|i| i.raw.dropped_files.iter().find_map(|f| Some(f.path().to_path_buf())));
        let Some(path) = path.filter(|_| !self.in_editor) else { return };
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gtl")) && self.confirm_discard() {
            self.open_path(path);
        }
    }

    pub(crate) fn recent_menu(&mut self, ui: &mut egui::Ui) {
        let recent = self.settings.recent.clone();
        if recent.is_empty() {
            return;
        }
        ui.menu_button(tr("Recent Files", "최근 파일"), |ui| {
            for path in recent {
                let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                if ui.button(name).on_hover_text(path.display().to_string()).clicked() {
                    ui.close();
                    if self.confirm_discard() {
                        self.open_path(path);
                    }
                }
            }
        });
    }
}

/// 이름 입력란. 겹치는 이름을 입력하면 편집 전 이름으로 되돌리고 알려 준다.
pub(crate) fn name_field(ui: &mut egui::Ui, salt: (&'static str, u64), current: &str, taken: impl Fn(&str) -> bool) -> Option<String> {
    let id = ui.make_persistent_id(salt);
    let (mut text, original) = ui
        .memory(|m| m.has_focus(id))
        .then(|| ui.data(|d| d.get_temp::<(String, String)>(id)))
        .flatten()
        .unwrap_or_else(|| (current.to_string(), current.to_string()));
    // 경고는 입력란 아래에 둔다. 옆에 두면 패널이 넓어진다.
    let response = ui
        .vertical(|ui| {
            let response = ui.add(egui::TextEdit::singleline(&mut text).id(id).desired_width(150.0));
            if text != original && taken(&text) {
                ui.colored_label(Color32::from_rgb(255, 159, 10), tr("Name already used", "이미 있는 이름"));
            }
            response
        })
        .inner;
    ui.data_mut(|d| d.insert_temp(id, (text.clone(), original.clone())));
    if !response.changed() || text.trim().is_empty() {
        return None;
    }
    Some(if taken(&text) { original } else { text })
}

/// (선택한 객체와 같은 분류의 객체, 나머지 객체)
pub(crate) fn split_by_category(project: &Project, selection: &[u64]) -> (Vec<u64>, Vec<u64>) {
    let chosen: Vec<_> = selection.iter().filter_map(|id| project.element(*id)).map(|e| project.category_of(e)).collect();
    if chosen.is_empty() {
        return (vec![], vec![]);
    }
    let (same, other): (Vec<_>, Vec<_>) = project.elements.iter().partition(|e| chosen.contains(&project.category_of(e)));
    (same.iter().map(|e| e.id).collect(), other.iter().map(|e| e.id).collect())
}

/// 배경 격자 간격(mm). 화면에서 40px 이상 벌어지게 한다.
pub(crate) fn grid_step(scale: f64) -> f64 {
    [100.0, 500.0, 1000.0, 5000.0, 10000.0, 50000.0].into_iter().find(|s| s * scale >= 40.0).unwrap_or(100000.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_snaps_and_constrains() {
        let d = drag_offset(DVec2::ZERO, DVec2::new(1234.0, 260.0), 0.1, false);
        assert_eq!(d, DVec2::new(1200.0, 300.0));
        assert_eq!(drag_offset(DVec2::ZERO, DVec2::new(1234.0, 260.0), 0.1, true), DVec2::new(1200.0, 0.0));
    }

    #[test]
    fn arrows_follow_the_3d_view() {
        use std::f64::consts::{FRAC_PI_2, PI};
        // 남쪽에서 보면 오른쪽이 +X, 위쪽이 +Y
        assert_eq!(screen_axis(1.0, 0.0, -FRAC_PI_2), DVec2::X);
        assert_eq!(screen_axis(0.0, 1.0, -FRAC_PI_2), DVec2::Y);
        // 동쪽에서 보면 위쪽이 -X
        assert_eq!(screen_axis(0.0, 1.0, PI * 0.0), DVec2::NEG_X);
    }

    #[test]
    fn every_element_has_an_outline() {
        let p = crate::sample_project();
        for e in &p.elements {
            assert!(!outlines(&p, e.id).is_empty());
        }
    }
}

#[cfg(test)]
mod unit_tests {
    #[test]
    fn lengths_accept_units() {
        use crate::model::parse_length;
        assert_eq!(parse_length("3000"), Some(3000.0));
        assert_eq!(parse_length("2.5 m"), Some(2500.0));
        assert_eq!(parse_length("30cm"), Some(300.0));
        assert_eq!(parse_length("abc"), None);
    }

    #[test]
    fn grid_spacing_follows_zoom() {
        use super::grid_step;
        assert_eq!(grid_step(0.06), 1000.0);
        assert_eq!(grid_step(0.5), 100.0);
        assert_eq!(grid_step(0.005), 10000.0);
    }
}
