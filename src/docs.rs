//! 도면 요소: 단면, 입면·단면의 기준선, 일람표 화면

use super::*;

/// 단면선(a에서 u 방향)이 입체를 자르는 사각형들. 각 점은 (선 위 거리, 높이)
pub fn cut_quads(s: &Prism, a: DVec2, u: DVec2) -> Vec<[(f64, f64); 4]> {
    let spans = |poly: &[DVec2]| {
        let mut t = Vec::new();
        for i in 0..poly.len() {
            let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
            let (d0, d1) = (u.perp_dot(p - a), u.perp_dot(q - a));
            if (d0 > 0.0) != (d1 > 0.0) {
                t.push((p + (q - p) * (d0 / (d0 - d1)) - a).dot(u));
            }
        }
        t.sort_by(f64::total_cmp);
        t
    };
    let (low, high) = (spans(&s.poly), spans(s.top_poly()));
    if low.len() != high.len() {
        return Vec::new();
    }
    low.chunks_exact(2)
        .zip(high.chunks_exact(2))
        .map(|(l, h)| {
            let z = |base: f64, t: f64| (t, base + s.lift(a + u * t));
            [z(s.z0, l[0]), z(s.z0, l[1]), z(s.z1, h[1]), z(s.z1, h[0])]
        })
        .collect()
}

/// 단면이 바라보는 방향 (a에서 b로 그은 선의 왼쪽)
pub fn section_direction(s: &Section) -> DVec2 {
    (s.b - s.a).normalize_or_zero().perp()
}

impl App {
    /// 단면 뷰의 카메라. 목표점은 항상 절단면 위에 둔다.
    pub(crate) fn section_camera(&mut self, id: u64, rect: Rect) -> Option<Camera3D> {
        let s = self.project.sections.iter().find(|s| s.id == id)?.clone();
        let d = section_direction(&s);
        let mut cam = self.cam_section.get(&id).copied().unwrap_or_else(|| {
            let top = self.project.prisms().iter().map(|p| p.z1).fold(3000.0, f64::max);
            let aspect = (rect.width() / rect.height()) as f64;
            let half = (s.a.distance(s.b) / 2.0 / aspect).max(top / 2.0 + 800.0);
            Camera3D { target: ((s.a + s.b) / 2.0).extend(top / 2.0), distance: half / 0.35 * 1.1, ..Camera3D::new() }
        });
        cam.yaw = (-d).to_angle();
        cam.pitch = 0.0;
        cam.ortho = true;
        cam.cut = true;
        let off = (cam.target.truncate() - s.a).dot(d);
        cam.target -= (d * off).extend(0.0);
        Some(cam)
    }

    /// 시트에 놓을 때의 축척: 평면도는 뷰의 축척을 따른다.
    fn sheet_scale(&self, view: SheetView) -> f64 {
        match view {
            SheetView::Plan(level) => self.project.plan_settings(level, 0).scale,
            SheetView::PlanCopy(level, id) => self.project.plan_settings(level, id).scale,
            _ => 100.0,
        }
    }

    pub(crate) fn sheet_properties(&mut self, ui: &mut egui::Ui, id: u64) {
        let Some(mut s) = self.project.sheets.iter().find(|s| s.id == id).cloned() else { return };
        let mut views: Vec<SheetView> = self.project.levels.iter().map(|l| SheetView::Plan(l.id)).collect();
        views.extend(self.project.plan_views.iter().filter(|v| v.id != 0).map(|v| SheetView::PlanCopy(v.level, v.id)));
        views.extend((0..4).map(SheetView::Elevation));
        views.extend(self.project.sections.iter().map(|x| SheetView::Section(x.id)));
        // 객체가 있는 분류의 일람표만 고를 수 있게 한다.
        let used = |c: &Category| self.project.elements.iter().any(|e| self.project.category_of(e) == *c);
        views.extend(Category::ALL.into_iter().filter(used).map(SheetView::Schedule));
        if !self.project.rooms.is_empty() {
            views.push(SheetView::RoomSchedule);
        }
        views.push(SheetView::Takeoff);
        ui.horizontal(|ui| {
            ui.label(tr("Number", "번호"));
            let sheets = &self.project.sheets;
            let taken = |number: &str| sheets.iter().any(|o| o.id != id && o.number == number);
            if let Some(number) = crate::feel::name_field(ui, ("sheet", id), &s.number, taken) {
                s.number = number;
            }
        });
        ui.horizontal(|ui| {
            ui.label(tr("Name", "이름"));
            ui.text_edit_singleline(&mut s.name);
        });
        ui.horizontal(|ui| {
            ui.label(tr("Paper", "용지"));
            ui.selectable_value(&mut s.large, false, "A3");
            ui.selectable_value(&mut s.large, true, "A1");
        });
        let mut info = self.project.info.clone();
        ui.collapsing(tr("Project Information", "프로젝트 정보"), |ui| {
            for (label, value) in [
                (tr("Project number", "프로젝트 번호"), &mut info.number),
                (tr("Client", "건축주"), &mut info.client),
                (tr("Address", "주소"), &mut info.address),
                (tr("Drawn by", "작성자"), &mut info.author),
                (tr("Date", "날짜"), &mut info.date),
            ] {
                ui.label(label);
                ui.text_edit_singleline(value);
            }
        });
        if info != self.project.info {
            self.edit(|p| p.info = info);
        }
        let old = self.project.revisions.get(&id).cloned().unwrap_or_default();
        let mut revisions = old.clone();
        ui.collapsing(tr("Revisions on this sheet", "이 시트의 개정"), |ui| {
            let mut remove = None;
            for (i, (date, text)) in revisions.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.label((i + 1).to_string());
                    ui.add(
                        egui::TextEdit::singleline(date).id_salt(("revision date", i)).hint_text(tr("Date", "날짜")).desired_width(70.0),
                    );
                    ui.add(
                        egui::TextEdit::singleline(text)
                            .id_salt(("revision text", i))
                            .hint_text(tr("Description", "내용"))
                            .desired_width(90.0),
                    );
                    if ui.button("×").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                revisions.remove(i);
            }
            if ui.button(tr("Add Revision", "개정 추가")).clicked() {
                revisions.push(Default::default());
            }
        });
        if revisions != old {
            self.edit(|p| {
                if revisions.is_empty() {
                    p.revisions.remove(&id);
                } else {
                    p.revisions.insert(id, revisions);
                }
            });
        }
        ui.menu_button(tr("Add View", "뷰 추가"), |ui| {
            for v in views {
                if ui.button(sheet::view_title(&self.project, v)).clicked() {
                    let position = s.size() / 2.0;
                    let scale = self.sheet_scale(v);
                    s.viewports.push(Viewport { view: v, position, scale });
                    ui.close();
                }
            }
        });
        let mut remove = None;
        for (i, v) in s.viewports.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.label(sheet::view_title(&self.project, v.view));
                if !matches!(v.view, SheetView::Schedule(_) | SheetView::RoomSchedule | SheetView::Takeoff) {
                    ui.add(egui::DragValue::new(&mut v.scale).range(1.0..=2000.0).prefix("1:"));
                }
                if ui.button("×").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            s.viewports.remove(i);
        }
        if ui.button(tr("Export PDF…", "PDF 내보내기…")).clicked() {
            if let Some(path) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).set_file_name(format!("{}.pdf", s.number)).save_file() {
                let (prims, _) = sheet::compose(&self.project, &s);
                self.message = match std::fs::write(&path, sheet::pdf(&[(prims, s.size())])) {
                    Ok(()) => trf!("Saved: {}", "저장: {}", path.display()),
                    Err(e) => trf!("Save failed: {e}", "저장 실패: {e}"),
                };
            }
        }
        if self.project.sheets.len() > 1 && ui.button(tr("Export All Sheets…", "모든 시트 내보내기…")).clicked() {
            if let Some(path) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).set_file_name("sheets.pdf").save_file() {
                let mut sheets = self.project.sheets.clone();
                sheets.sort_by(|a, b| a.number.cmp(&b.number));
                let pages: Vec<_> = sheets.iter().map(|x| (sheet::compose(&self.project, x).0, x.size())).collect();
                self.message = match std::fs::write(&path, sheet::pdf(&pages)) {
                    Ok(()) => trf!("Saved: {}", "저장: {}", path.display()),
                    Err(e) => trf!("Save failed: {e}", "저장 실패: {e}"),
                };
            }
        }
        if ui.button(tr("Delete Sheet", "시트 삭제")).clicked() {
            self.edit(|p| p.sheets.retain(|x| x.id != id));
            self.drop_missing_views();
            return;
        }
        self.edit(|p| {
            if let Some(old) = p.sheets.iter_mut().find(|o| o.id == id) {
                *old = s;
            }
        });
    }

    /// 종이 위에 시트를 그린다. 배치한 뷰는 끌어서 옮긴다.
    pub(crate) fn sheet_view(&mut self, ui: &mut egui::Ui, id: u64) {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let Some(s) = self.project.sheets.iter().find(|s| s.id == id).cloned() else { return };
        let size = s.size();
        let zoom = (rect.width() as f64 / size.x).min(rect.height() as f64 / size.y) * 0.96;
        let middle = rect.center();
        let at = |p: DVec2| Pos2::new(middle.x + ((p.x - size.x / 2.0) * zoom) as f32, middle.y - ((p.y - size.y / 2.0) * zoom) as f32);
        let back = |q: Pos2| DVec2::new((q.x - middle.x) as f64 / zoom + size.x / 2.0, (middle.y - q.y) as f64 / zoom + size.y / 2.0);
        let painter = ui.painter_at(rect);
        painter.rect_filled(Rect::from_two_pos(at(DVec2::ZERO), at(size)), 4.0, Color32::WHITE);
        let (prims, boxes) = sheet::compose(&self.project, &s);
        let (mut ink, mut weight) = (Color32::BLACK, 1.0);
        for prim in &prims {
            match prim {
                sheet::Prim::Pen([r, g, b], w) => (ink, weight) = (Color32::from_rgb(*r, *g, *b), *w),
                sheet::Prim::Fill(v, [r, g, b]) => {
                    for t in triangulate(v) {
                        painter.add(Shape::convex_polygon(t.map(at).to_vec(), Color32::from_rgb(*r, *g, *b), Stroke::NONE));
                    }
                }
                sheet::Prim::Polygon(v, fill) => {
                    let points: Vec<Pos2> = v.iter().map(|p| at(*p)).collect();
                    match fill {
                        Some(g) if *g > 1.0 => {
                            // 개구부를 뺀 바닥 조각은 오목할 수 있다.
                            for t in triangulate(v) {
                                painter.add(Shape::convex_polygon(t.iter().map(|p| at(*p)).collect(), Color32::WHITE, Stroke::NONE));
                            }
                        }
                        Some(g) => {
                            let gray = Color32::from_gray((g * 255.0) as u8);
                            // 오목할 수 있으므로 삼각형으로 나누어 칠한다.
                            for t in triangulate(v) {
                                painter.add(Shape::convex_polygon(t.iter().map(|p| at(*p)).collect(), gray, Stroke::NONE));
                            }
                            painter.add(Shape::closed_line(points, Stroke::new(weight as f32, ink)));
                        }
                        None => {
                            painter.add(Shape::closed_line(points, Stroke::new(weight as f32, ink)));
                        }
                    }
                }
                sheet::Prim::Line(a, b, w) => {
                    painter.line_segment([at(*a), at(*b)], Stroke::new((w * zoom * weight).max(0.5) as f32, ink));
                }
                sheet::Prim::Text(p, h, t) => {
                    painter.text(at(*p), Align2::CENTER_CENTER, t, FontId::proportional((h * zoom * 1.3).max(6.0) as f32), Color32::BLACK);
                }
            }
        }
        let under = |q: Pos2| {
            let p = back(q);
            boxes.iter().position(|(lo, hi)| p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y)
        };
        let target = |i: usize| {
            s.viewports.get(i).map(|v| match v.view {
                SheetView::Plan(level) => ViewId::Plan(level, 0),
                SheetView::PlanCopy(level, id) => ViewId::Plan(level, id),
                SheetView::Elevation(i) => ViewId::Elevation(i),
                SheetView::Section(id) => ViewId::Section(id),
                SheetView::Schedule(c) => ViewId::Schedule(c),
                SheetView::RoomSchedule => ViewId::RoomSchedule,
                SheetView::Takeoff => ViewId::Takeoff,
            })
        };
        // 뷰포트를 두 번 클릭하면 그 뷰를 열고, 오른쪽 클릭하면 메뉴를 띄운다.
        if response.double_clicked() {
            if let Some(view) = response.interact_pointer_pos().and_then(under).and_then(target) {
                self.open_view(view);
                return;
            }
        }
        let menu = ui.scope_id().with("viewport menu");
        if response.secondary_clicked() {
            let hit = response.interact_pointer_pos().and_then(under);
            ui.data_mut(|d| d.insert_temp(menu, hit));
        }
        let mut chosen = None;
        response.context_menu(|ui| {
            let Some(i) = ui.data(|d| d.get_temp::<Option<usize>>(menu)).flatten() else {
                ui.close();
                return;
            };
            if ui.button(tr("Open View", "뷰 열기")).clicked() {
                chosen = Some((i, false));
                ui.close();
            }
            if ui.button(tr("Remove from Sheet", "시트에서 제거")).clicked() {
                chosen = Some((i, true));
                ui.close();
            }
        });
        match chosen {
            Some((i, false)) => {
                if let Some(view) = target(i) {
                    self.open_view(view);
                    return;
                }
            }
            Some((i, true)) => self.edit(|p| {
                if let Some(o) = p.sheets.iter_mut().find(|o| o.id == id) {
                    if i < o.viewports.len() {
                        o.viewports.remove(i);
                    }
                }
            }),
            None => {}
        }
        if let Some(view) = response.dnd_release_payload::<SheetView>() {
            if let Some(position) = response.hover_pos().or_else(|| ui.input(|i| i.pointer.latest_pos())).map(back) {
                let position = position.clamp(DVec2::ZERO, size);
                let scale = self.sheet_scale(*view);
                self.edit(|p| {
                    if let Some(o) = p.sheets.iter_mut().find(|o| o.id == id) {
                        o.viewports.push(Viewport { view: *view, position, scale });
                    }
                });
                return;
            }
        }
        if response.drag_started_by(egui::PointerButton::Primary) {
            self.dragged = ui
                .input(|i| i.pointer.press_origin())
                .map(back)
                .and_then(|p| boxes.iter().position(|(lo, hi)| p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y));
        }
        if let Some(i) = self.dragged {
            if let Some((lo, hi)) = boxes.get(i) {
                painter.rect_stroke(Rect::from_two_pos(at(*lo), at(*hi)), 0.0, Stroke::new(1.5, BLUE), egui::StrokeKind::Outside);
            }
            let delta = response.drag_delta();
            if delta != egui::Vec2::ZERO {
                self.edit(|p| {
                    if let Some(v) = p.sheets.iter_mut().find(|o| o.id == id).and_then(|o| o.viewports.get_mut(i)) {
                        v.position += DVec2::new(delta.x as f64, -delta.y as f64) / zoom;
                    }
                });
            }
            if response.drag_stopped() {
                self.dragged = None;
            }
        }
    }

    /// 평면의 치수와 룸
    pub(crate) fn annotations(&self, painter: &egui::Painter, rect: Rect, cam: &Camera2D, level: u64) {
        for l in self.project.lines.iter().filter(|l| l.visible_on(level) && !self.hidden.contains(&l.id)) {
            let (a, b) = (cam.to_screen(rect, l.a), cam.to_screen(rect, l.b));
            let color = if self.selection.contains(&l.id) {
                BLUE
            } else if l.reference {
                Color32::from_rgb(48, 209, 88)
            } else {
                crate::theme::ink()
            };
            if l.reference {
                painter.extend(Shape::dashed_line(&[a, b], Stroke::new(1.0, color), 10.0, 6.0));
            } else {
                painter.line_segment([a, b], Stroke::new(1.0, color));
            }
        }
        for r in self.project.regions.iter().filter(|r| r.level == level && !self.hidden.contains(&r.id)) {
            let color = if self.selection.contains(&r.id) {
                BLUE
            } else if r.cloud {
                Color32::from_rgb(255, 105, 97)
            } else {
                crate::theme::ink()
            };
            for [a, b] in r.hatch(200.0) {
                painter.line_segment([cam.to_screen(rect, a), cam.to_screen(rect, b)], Stroke::new(0.6, color));
            }
            painter.add(Shape::line(r.outline().into_iter().map(|p| cam.to_screen(rect, p)).collect(), Stroke::new(1.2, color)));
        }
        for s in self.project.spots.iter().filter(|s| s.level == level && !self.hidden.contains(&s.id)) {
            let at = cam.to_screen(rect, s.position);
            let color = if self.selection.contains(&s.id) { BLUE } else { crate::theme::ink() };
            let mark = vec![at, at + egui::vec2(-6.0, -9.0), at + egui::vec2(6.0, -9.0)];
            painter.add(Shape::closed_line(mark, Stroke::new(1.0, color)));
            let height = self.project.spot_height(level, s.position);
            painter.text(
                at + egui::vec2(8.0, -10.0),
                Align2::LEFT_CENTER,
                format!("{:+.3}", height / 1000.0),
                FontId::proportional(13.0),
                color,
            );
        }
        for n in self.project.notes.iter().filter(|n| n.level == level && !self.hidden.contains(&n.id)) {
            let size = ((n.height * cam.scale) as f32 * 1.3).clamp(6.0, 200.0);
            painter.text(
                cam.to_screen(rect, n.position),
                Align2::CENTER_CENTER,
                &n.text,
                FontId::proportional(size),
                if self.selection.contains(&n.id) { BLUE } else { crate::theme::ink() },
            );
        }
        if self.project.tags {
            for (id, at, mark) in self.project.opening_tags(level) {
                if self.hidden.contains(&id) {
                    continue;
                }
                let color = if self.selection.contains(&id) { BLUE } else { crate::theme::ink() };
                let at = cam.to_screen(rect, at);
                painter.circle_stroke(at, 12.0, Stroke::new(1.0, color));
                painter.text(at, Align2::CENTER_CENTER, mark, FontId::proportional(12.0), color);
            }
        }
        for r in self.project.rooms.iter().filter(|r| r.level == level && !self.hidden.contains(&r.id)) {
            let selected = self.selection.contains(&r.id);
            let color = if selected { BLUE } else { crate::theme::ink() };
            let at = cam.to_screen(rect, r.tag_at());
            if r.tag.length() > 500.0 {
                painter.line_segment([cam.to_screen(rect, r.position), at], Stroke::new(0.7, color));
            }
            let boundary = annotate::room_boundary(&self.project, level, r.position);
            if let Some(b) = boundary.as_ref().filter(|_| selected) {
                let points: Vec<Pos2> = b.iter().map(|p| cam.to_screen(rect, *p)).collect();
                painter.add(Shape::closed_line(points, Stroke::new(2.0, BLUE)));
            }
            let area =
                boundary.map_or_else(|| tr("Not enclosed", "닫히지 않음").to_string(), |b| format!("{:.2} m²", polygon_area(&b) / 1e6));
            painter.text(at, Align2::CENTER_BOTTOM, &r.name, FontId::proportional(14.0), color);
            painter.text(
                at + egui::vec2(0.0, 2.0),
                Align2::CENTER_TOP,
                area,
                FontId::proportional(12.0),
                if selected { BLUE } else { theme::MUTED },
            );
        }
        for d in self.project.dimensions.iter().filter(|d| d.level == level && !self.hidden.contains(&d.id)) {
            self.draw_dimension(painter, rect, cam, d, if self.selection.contains(&d.id) { BLUE } else { crate::theme::ink() });
        }
    }

    /// 룸을 이름별 색으로 채운다. 벽과 객체보다 먼저 그린다.
    pub(crate) fn color_fill(&self, painter: &egui::Painter, rect: Rect, cam: &Camera2D, level: u64) {
        let scheme = annotate::color_scheme(&self.project, level);
        for r in self.project.rooms.iter().filter(|r| r.level == level && !self.hidden.contains(&r.id)) {
            let Some(boundary) = annotate::room_boundary(&self.project, level, r.position) else { continue };
            let Some(&(_, [red, green, blue])) = scheme.iter().find(|s| s.0 == r.name) else { continue };
            let color = Color32::from_rgba_unmultiplied(red, green, blue, 90);
            for t in triangulate(&boundary) {
                painter.add(Shape::convex_polygon(t.map(|p| cam.to_screen(rect, p)).to_vec(), color, Stroke::NONE));
            }
        }
    }

    /// 색 채우기 범례 (왼쪽 위)
    pub(crate) fn color_legend(&self, painter: &egui::Painter, rect: Rect, level: u64) {
        let mut at = rect.left_top() + egui::vec2(16.0, 16.0);
        for (name, [red, green, blue]) in annotate::color_scheme(&self.project, level) {
            painter.rect_filled(Rect::from_min_size(at, egui::vec2(14.0, 14.0)), 3.0, Color32::from_rgb(red, green, blue));
            painter.text(at + egui::vec2(22.0, 7.0), Align2::LEFT_CENTER, name, FontId::proportional(13.0), crate::theme::ink());
            at.y += 20.0;
        }
    }

    pub(crate) fn draw_dimension(&self, painter: &egui::Painter, rect: Rect, cam: &Camera2D, d: &Dimension, color: Color32) {
        let at = |p| cam.to_screen(rect, p);
        let (label_at, label) = d.label();
        for (i, [a, b]) in d.segments().into_iter().enumerate() {
            let thin = d.kind == 0 && i > 0;
            painter.line_segment([at(a), at(b)], Stroke::new(if thin { 0.5 } else { 1.0 }, color));
        }
        // 끝 표시 (사선)
        let ends = match d.kind {
            0 => {
                let (a, b) = d.line();
                vec![a, b]
            }
            1 => vec![d.b],
            _ => vec![],
        };
        for end in ends {
            painter.line_segment([at(end) + egui::vec2(-4.0, 4.0), at(end) + egui::vec2(4.0, -4.0)], Stroke::new(2.0, color));
        }
        let mut up = egui::vec2(0.0, -1.0);
        if d.kind == 0 {
            let (a, b) = d.line();
            let along = (at(b) - at(a)).normalized();
            up = egui::vec2(along.y, -along.x);
            if up.y > 0.0 {
                up = -up;
            }
        }
        painter.text(at(label_at) + up * 10.0, Align2::CENTER_CENTER, label, FontId::proportional(13.0), color);
    }

    /// 단면선의 두 끝 사이에 해당하는 화면 영역
    pub(crate) fn crop(&self, rect: Rect, cam: &Camera3D, id: u64) -> Rect {
        let Some(s) = self.project.sections.iter().find(|s| s.id == id) else { return rect };
        let x = |p: DVec2| cam.project(rect, p.extend(cam.target.z)).map(|q| q.x);
        let (Some(a), Some(b)) = (x(s.a), x(s.b)) else { return rect };
        rect.intersect(Rect::from_x_y_ranges(a.min(b)..=a.max(b), rect.y_range()))
    }

    /// 입면과 단면에 잘린 면, 그리드, 레벨을 겹쳐 그린다.
    pub(crate) fn datum_overlay(&self, ui: &egui::Ui, rect: Rect, cam: &Camera3D, section: Option<u64>, paper: bool) {
        // 은선 스타일은 흰 바탕이라 글자와 선을 어둡게 한다.
        let (ink, back) = if paper { (Color32::from_gray(20), Color32::WHITE) } else { (crate::theme::ink(), crate::theme::canvas()) };
        let painter = ui.painter_at(rect);
        let right = cam.right().truncate();
        let top = self.project.levels.iter().map(|l| l.elevation).fold(3000.0, f64::max);
        let bottom = self.project.levels.iter().map(|l| l.elevation).fold(0.0, f64::min);
        let section = section.and_then(|id| self.project.sections.iter().find(|s| s.id == id));
        if let Some(s) = section {
            let at = |t: f64, z: f64| cam.project(rect, (s.a + right * t).extend(z));
            let mut outlines = Vec::new();
            let painter = ui.painter_at(self.crop(rect, cam, s.id));
            for prism in self.project.view_prisms() {
                let fill = if self.selection.contains(&prism.owner) { BLUE } else { Color32::from_rgb(70, 70, 74) };
                for quad in cut_quads(&prism, s.a, right) {
                    let points: Vec<Pos2> = quad.iter().filter_map(|(t, z)| at(*t, *z)).collect();
                    outlines.push(points.clone());
                    painter.add(Shape::convex_polygon(points, fill, Stroke::NONE));
                    // 바닥·천장·지붕의 층 경계 (위에서부터)
                    if matches!(prism.category, Category::Floor | Category::Ceiling | Category::Roof) {
                        let lines = self
                            .project
                            .elements
                            .iter()
                            .find(|e| e.id == prism.owner)
                            .and_then(|e| self.project.ty(e.type_id))
                            .map_or_else(Vec::new, |t| t.layer_lines());
                        for share in lines {
                            let mix = |i: usize, j: usize| {
                                (quad[i].0 + (quad[j].0 - quad[i].0) * share, quad[i].1 + (quad[j].1 - quad[i].1) * share)
                            };
                            let (l, r) = (mix(3, 0), mix(2, 1));
                            if let (Some(l), Some(r)) = (at(l.0, l.1), at(r.0, r.1)) {
                                outlines.push(vec![l, r]);
                            }
                        }
                    }
                }
            }
            for points in outlines {
                painter.add(Shape::closed_line(points, Stroke::new(2.0, ink)));
            }
            if let Some(ground) = self.project.ground() {
                let length = s.a.distance(s.b);
                let points: Vec<Pos2> = (0..=400)
                    .filter_map(|i| {
                        let t = length * i as f64 / 400.0;
                        Terrain::height_at(&ground, s.a + right * t).and_then(|z| at(t, z))
                    })
                    .collect();
                painter.add(Shape::line(points, Stroke::new(2.0, Color32::from_rgb(120, 180, 100))));
            }
        }
        let datum = Stroke::new(1.0, Color32::from_rgb(140, 142, 165));
        for g in &self.project.grids {
            // 뷰 방향과 나란한 그리드만 세로선으로 보인다. 단면에서는 절단선과 만나는 것만.
            if (g.b - g.a).normalize_or_zero().dot(right).abs() > 0.1 {
                continue;
            }
            if let Some(s) = section {
                let side = |p: DVec2| right.perp_dot(p - s.a);
                if side(g.a) * side(g.b) > 0.0 {
                    continue;
                }
            }
            let (Some(p), Some(q)) = (cam.project(rect, g.a.extend(top + 1500.0)), cam.project(rect, g.a.extend(bottom - 500.0))) else {
                continue;
            };
            painter.extend(Shape::dashed_line(&[p, q], datum, 14.0, 6.0));
            painter.circle(p, 11.0, back, datum);
            painter.text(p, Align2::CENTER_CENTER, &g.name, FontId::proportional(13.0), ink);
        }
        for l in &self.project.levels {
            let Some(s) = cam.project(rect, cam.target.with_z(l.elevation)) else { continue };
            let (from, to) = (Pos2::new(rect.left() + 12.0, s.y), Pos2::new(rect.right() - 130.0, s.y));
            painter.extend(Shape::dashed_line(&[from, to], datum, 12.0, 6.0));
            painter.circle(to, 6.0, back, datum);
            painter.text(to + egui::vec2(12.0, -1.0), Align2::LEFT_BOTTOM, &l.name, FontId::proportional(13.0), ink);
            painter.text(
                to + egui::vec2(12.0, 1.0),
                Align2::LEFT_TOP,
                format!("{:.0}", l.elevation),
                FontId::proportional(12.0),
                theme::MUTED,
            );
        }
    }

    pub(crate) fn schedule_view(&mut self, ui: &mut egui::Ui) {
        let (mut table, file) = match self.view {
            ViewId::Schedule(c) => (schedule::schedule(&self.project, c), c.english()),
            ViewId::Takeoff => (schedule::materials(&self.project), "Materials"),
            _ => (schedule::rooms(&self.project), "Rooms"),
        };
        // 머리글을 누르면 그 열로 정렬하고, 다시 누르면 반대로 정렬한다.
        let sort_id = egui::Id::unique(("schedule sort", file));
        let mut sort = ui.data(|d| d.get_temp::<(usize, bool)>(sort_id));
        if let Some((column, descending)) = sort.filter(|s| s.0 < table.headers.len()) {
            table.sort(column, descending);
        }
        let rooms = !matches!(self.view, ViewId::Schedule(_) | ViewId::Takeoff);
        let mut edited = None;
        let mut phase = self.project.schedule_phase;
        let phased = !self.project.phasing.is_empty() && matches!(self.view, ViewId::Schedule(_) | ViewId::Takeoff);
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading(self.view_name(self.view));
                if phased {
                    ui.label(tr("Phase filter", "공정 필터"));
                    crate::phase_choice(ui, "schedule phase", &mut phase);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(tr("Export CSV…", "CSV 내보내기…")).clicked() {
                        if let Some(path) =
                            rfd::FileDialog::new().add_filter("CSV", &["csv"]).set_file_name(format!("{file}.csv")).save_file()
                        {
                            self.message = match std::fs::write(&path, table.to_csv()) {
                                Ok(()) => trf!("Saved: {}", "저장: {}", path.display()),
                                Err(e) => trf!("Save failed: {e}", "저장 실패: {e}"),
                            };
                        }
                    }
                });
            });
            egui::ScrollArea::both().auto_shrink([false, true]).show(ui, |ui| {
                egui::Grid::new("schedule").striped(true).spacing([24.0, 8.0]).show(ui, |ui| {
                    for (i, h) in table.headers.iter().enumerate() {
                        let arrow = match sort {
                            Some((column, down)) if column == i => {
                                if down {
                                    " ▼"
                                } else {
                                    " ▲"
                                }
                            }
                            _ => "",
                        };
                        if ui.selectable_label(false, egui::RichText::new(format!("{h}{arrow}")).color(theme::MUTED)).clicked() {
                            sort = Some((i, sort.is_some_and(|s| s.0 == i && !s.1)));
                        }
                    }
                    ui.end_row();
                    for (id, row) in &table.rows {
                        for (i, cell) in row.iter().enumerate() {
                            if i == 0 && rooms {
                                let mut text = cell.clone();
                                let field = egui::TextEdit::singleline(&mut text).id_salt((*id, i)).desired_width(160.0);
                                let response = ui.add(field);
                                if response.has_focus() {
                                    self.selection = vec![*id];
                                }
                                if response.changed() {
                                    edited = Some((*id, false, text));
                                }
                            } else if i == 0 {
                                if ui.selectable_label(self.selection.contains(id), cell).clicked() {
                                    self.selection = vec![*id];
                                }
                            } else if !matches!(self.view, ViewId::Takeoff)
                                && *id & schedule::PART_ROW == 0
                                && (table.headers[i] == tr("Mark", "마크") || table.headers[i] == tr("Comments", "주석"))
                            {
                                let mut text = cell.clone();
                                let field = egui::TextEdit::singleline(&mut text).id_salt((*id, i)).desired_width(120.0);
                                if ui.add(field).changed() {
                                    edited = Some((*id, table.headers[i] == tr("Mark", "마크"), text));
                                }
                            } else {
                                ui.label(cell);
                            }
                        }
                        ui.end_row();
                    }
                    for cell in &table.total {
                        ui.strong(cell);
                    }
                    ui.end_row();
                });
            });
        });
        if let Some(sort) = sort {
            ui.data_mut(|d| d.insert_temp(sort_id, sort));
        }
        if let Some((id, mark, text)) = edited {
            self.edit(|p| {
                if rooms {
                    if let Some(r) = p.rooms.iter_mut().find(|r| r.id == id) {
                        r.name = text;
                    }
                    return;
                }
                let remark = p.remarks.entry(id).or_default();
                if mark {
                    remark.mark = text;
                } else {
                    remark.comments = text;
                }
                if *remark == Default::default() {
                    p.remarks.remove(&id);
                }
            });
        }
        if phase != self.project.schedule_phase {
            self.edit(|p| p.schedule_phase = phase);
        }
    }
}
