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
    low.chunks_exact(2).zip(high.chunks_exact(2)).map(|(l, h)| [(l[0], s.z0), (l[1], s.z0), (h[1], s.z1), (h[0], s.z1)]).collect()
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

    /// 평면의 치수와 룸
    pub(crate) fn annotations(&self, painter: &egui::Painter, rect: Rect, cam: &Camera2D, level: u64) {
        for r in self.project.rooms.iter().filter(|r| r.level == level) {
            let selected = self.selection.contains(&r.id);
            let color = if selected { BLUE } else { INK };
            let at = cam.to_screen(rect, r.position);
            let boundary = annotate::room_boundary(&self.project, level, r.position);
            if let Some(b) = boundary.as_ref().filter(|_| selected) {
                let points: Vec<Pos2> = b.iter().map(|p| cam.to_screen(rect, *p)).collect();
                painter.add(Shape::closed_line(points, Stroke::new(2.0, BLUE)));
            }
            let area = boundary.map_or_else(|| tr("Not enclosed", "닫히지 않음").to_string(), |b| format!("{:.2} m²", polygon_area(&b) / 1e6));
            painter.text(at, Align2::CENTER_BOTTOM, &r.name, FontId::proportional(14.0), color);
            painter.text(at + egui::vec2(0.0, 2.0), Align2::CENTER_TOP, area, FontId::proportional(12.0), if selected { BLUE } else { theme::MUTED });
        }
        for d in self.project.dimensions.iter().filter(|d| d.level == level) {
            self.draw_dimension(painter, rect, cam, d, if self.selection.contains(&d.id) { BLUE } else { INK });
        }
    }

    pub(crate) fn draw_dimension(&self, painter: &egui::Painter, rect: Rect, cam: &Camera2D, d: &Dimension, color: Color32) {
        let (a, b) = d.line();
        let (a, b) = (cam.to_screen(rect, a), cam.to_screen(rect, b));
        let stroke = Stroke::new(1.0, color);
        painter.line_segment([a, b], stroke);
        for (point, end) in [(d.a, a), (d.b, b)] {
            painter.line_segment([cam.to_screen(rect, point), end], Stroke::new(0.5, color));
            // 끝 표시 (사선)
            painter.line_segment([end + egui::vec2(-4.0, 4.0), end + egui::vec2(4.0, -4.0)], Stroke::new(2.0, color));
        }
        let along = (b - a).normalized();
        let mut up = egui::vec2(along.y, -along.x);
        if up.y > 0.0 {
            up = -up;
        }
        painter.text(a + (b - a) / 2.0 + up * 10.0, Align2::CENTER_CENTER, format!("{:.0}", d.a.distance(d.b)), FontId::proportional(13.0), color);
    }

    /// 단면선의 두 끝 사이에 해당하는 화면 영역
    pub(crate) fn crop(&self, rect: Rect, cam: &Camera3D, id: u64) -> Rect {
        let Some(s) = self.project.sections.iter().find(|s| s.id == id) else { return rect };
        let x = |p: DVec2| cam.project(rect, p.extend(cam.target.z)).map(|q| q.x);
        let (Some(a), Some(b)) = (x(s.a), x(s.b)) else { return rect };
        rect.intersect(Rect::from_x_y_ranges(a.min(b)..=a.max(b), rect.y_range()))
    }

    /// 입면과 단면에 잘린 면, 그리드, 레벨을 겹쳐 그린다.
    pub(crate) fn datum_overlay(&self, ui: &egui::Ui, rect: Rect, cam: &Camera3D, section: Option<u64>) {
        let painter = ui.painter_at(rect);
        let right = cam.right().truncate();
        let top = self.project.levels.iter().map(|l| l.elevation).fold(3000.0, f64::max);
        let bottom = self.project.levels.iter().map(|l| l.elevation).fold(0.0, f64::min);
        let section = section.and_then(|id| self.project.sections.iter().find(|s| s.id == id));
        if let Some(s) = section {
            let at = |t: f64, z: f64| cam.project(rect, (s.a + right * t).extend(z));
            let mut outlines = Vec::new();
            let painter = ui.painter_at(self.crop(rect, cam, s.id));
            for prism in self.project.prisms() {
                let fill = if self.selection.contains(&prism.owner) { BLUE } else { Color32::from_rgb(70, 70, 74) };
                for quad in cut_quads(&prism, s.a, right) {
                    let points: Vec<Pos2> = quad.iter().filter_map(|(t, z)| at(*t, *z)).collect();
                    outlines.push(points.clone());
                    painter.add(Shape::convex_polygon(points, fill, Stroke::NONE));
                }
            }
            for points in outlines {
                painter.add(Shape::closed_line(points, Stroke::new(2.0, INK)));
            }
            if let Some(ground) = self.project.ground() {
                let length = s.a.distance(s.b);
                let points: Vec<Pos2> = (0..=400).filter_map(|i| {
                    let t = length * i as f64 / 400.0;
                    Terrain::height_at(&ground, s.a + right * t).and_then(|z| at(t, z))
                }).collect();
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
            let (Some(p), Some(q)) = (cam.project(rect, g.a.extend(top + 1500.0)), cam.project(rect, g.a.extend(bottom - 500.0))) else { continue };
            painter.extend(Shape::dashed_line(&[p, q], datum, 14.0, 6.0));
            painter.circle(p, 11.0, CANVAS, datum);
            painter.text(p, Align2::CENTER_CENTER, &g.name, FontId::proportional(13.0), INK);
        }
        for l in &self.project.levels {
            let Some(s) = cam.project(rect, cam.target.with_z(l.elevation)) else { continue };
            let (from, to) = (Pos2::new(rect.left() + 12.0, s.y), Pos2::new(rect.right() - 130.0, s.y));
            painter.extend(Shape::dashed_line(&[from, to], datum, 12.0, 6.0));
            painter.circle(to, 6.0, CANVAS, datum);
            painter.text(to + egui::vec2(12.0, -1.0), Align2::LEFT_BOTTOM, &l.name, FontId::proportional(13.0), INK);
            painter.text(to + egui::vec2(12.0, 1.0), Align2::LEFT_TOP, format!("{:.0}", l.elevation), FontId::proportional(12.0), theme::MUTED);
        }
    }

    pub(crate) fn schedule_view(&mut self, ui: &mut egui::Ui) {
        let (table, file) = match self.view {
            ViewId::Schedule(c) => (schedule::schedule(&self.project, c), c.english()),
            _ => (schedule::rooms(&self.project), "Rooms"),
        };
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading(self.view_name(self.view));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(tr("Export CSV…", "CSV 내보내기…")).clicked() {
                        if let Some(path) = rfd::FileDialog::new().add_filter("CSV", &["csv"]).set_file_name(format!("{file}.csv")).save_file() {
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
                    for h in &table.headers {
                        ui.label(egui::RichText::new(*h).color(theme::MUTED));
                    }
                    ui.end_row();
                    for (id, row) in &table.rows {
                        for (i, cell) in row.iter().enumerate() {
                            if i == 0 {
                                if ui.selectable_label(self.selection.contains(id), cell).clicked() {
                                    self.selection = vec![*id];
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
    }
}
