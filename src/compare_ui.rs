//! 모델 비교 창: 이전 버전과 새 버전을 골라 바뀐 객체를 색으로 보여 준다.

use crate::compare::{self, Change, Kind, Match, Source};
use crate::i18n::{tr, trf};
use crate::ifc_import::{Object, feature_edges};
use crate::model::{Location, Project};
use crate::view::{Camera3D, Paint};
use crate::{App, ViewId};
use eframe::egui::{self, Color32, Rect, Stroke};
use glam::{DMat2, DVec2, DVec3};
use std::collections::HashMap;
use std::path::Path;

struct Found {
    old: Vec<Object>,
    new: Vec<Object>,
    changes: Vec<Change>,
    /// 화면에 선으로 그릴 것: (변경 번호, 색, 모서리 — 지금 프로젝트 좌표)
    edges: Vec<(usize, Color32, Vec<[DVec3; 2]>)>,
    /// 지금 프로젝트의 객체에 입힐 색
    colors: HashMap<u64, [f32; 3]>,
}

#[derive(Default)]
pub struct Panel {
    pub open: bool,
    old: Option<(String, Source)>,
    /// None이면 지금 프로젝트
    new: Option<(String, Source)>,
    found: Option<Found>,
    /// 지금 프로젝트와 비교했을 때의 모습 (바뀌면 다시 비교)
    seen: Option<Box<Project>>,
    error: String,
    filter: Option<Kind>,
    selected: Option<usize>,
}

impl Panel {
    pub fn paint(&self) -> Option<Paint> {
        let found = self.found.as_ref().filter(|_| self.open)?;
        (!found.changes.is_empty()).then(|| Paint { colors: found.colors.clone(), dim: true })
    }

    /// 3D 화면 위에 삭제된 객체와 바뀌기 전 위치를 선으로 그린다.
    pub fn overlay(&self, ui: &egui::Ui, rect: Rect, camera: &Camera3D) {
        let Some(found) = self.found.as_ref().filter(|_| self.open) else { return };
        let painter = ui.painter_at(rect);
        for (i, color, edges) in &found.edges {
            if self.filter.is_some_and(|k| !found.changes[*i].kinds.contains(&k)) {
                continue;
            }
            let width = if self.selected == Some(*i) { 3.0 } else { 1.5 };
            for [a, b] in edges {
                if let (Some(a), Some(b)) = (camera.project(rect, *a), camera.project(rect, *b)) {
                    painter.line_segment([a, b], Stroke::new(width, *color));
                }
            }
        }
    }
}

fn color32(c: [f32; 3]) -> Color32 {
    Color32::from_rgb((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8)
}

fn local(at: &Location, p: DVec3) -> DVec3 {
    let xy = DMat2::from_angle(-at.angle.to_radians()) * (p.truncate() - DVec2::new(at.east, at.north));
    xy.extend(p.z - at.elevation)
}

fn open_source(path: &Path) -> Result<Source, String> {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ifc")) {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        Ok(Source::Ifc(String::from_utf8_lossy(&bytes).into_owned()))
    } else {
        Project::load(path).map(|p| Source::Gtl(Box::new(p)))
    }
}

fn run(panel: &Panel, project: &Project) -> Result<Found, String> {
    let Some((_, old_source)) = &panel.old else { return Err(String::new()) };
    let current;
    let new_source = match &panel.new {
        Some((_, s)) => s,
        None => {
            current = Source::Gtl(Box::new(project.clone()));
            &current
        }
    };
    let (old, new) = compare::objects(old_source, new_source)?;
    let changes = compare::compare(&old, &new);
    let index = crate::bcf::guid_index(project);
    let mut colors = HashMap::new();
    let mut edges = vec![];
    let lines = |o: &Object| {
        let mesh: Vec<[DVec3; 3]> = o.mesh.iter().map(|t| t.map(|p| local(&project.location, p))).collect();
        feature_edges(&mesh)
    };
    for (i, c) in changes.iter().enumerate() {
        let kind = c.kinds[0];
        let in_project = panel.new.is_none() && c.new.and_then(|j| index.get(&new[j].guid)).is_some();
        if in_project {
            if let Some(&id) = c.new.and_then(|j| index.get(&new[j].guid)) {
                colors.insert(id, kind.color());
            }
        } else if let Some(j) = c.new {
            edges.push((i, color32(kind.color()), lines(&new[j])));
        }
        // 삭제는 빨강, 옮겨지거나 모양이 바뀐 객체의 이전 모습은 회색
        match c.old {
            Some(j) if c.new.is_none() => edges.push((i, color32(Kind::Deleted.color()), lines(&old[j]))),
            Some(j) if c.kinds.iter().any(|k| matches!(k, Kind::Moved | Kind::Geometry)) => {
                edges.push((i, Color32::from_gray(150), lines(&old[j])));
            }
            _ => {}
        }
    }
    Ok(Found { old, new, changes, edges, colors })
}

impl App {
    fn compare_now(&mut self) {
        self.compare.selected = None;
        self.compare.seen = self.compare.new.is_none().then(|| Box::new(self.project.clone()));
        self.compare.error.clear();
        self.compare.found = None;
        if self.compare.old.is_none() {
            return;
        }
        match run(&self.compare, &self.project) {
            Ok(found) => self.compare.found = Some(found),
            Err(e) => self.compare.error = e,
        }
    }

    /// 변경된 객체를 3D에서 보여 준다.
    fn show_change(&mut self, i: usize) {
        let Some(found) = &self.compare.found else { return };
        let change = &found.changes[i];
        let object = change.object(&found.old, &found.new);
        let mut points = object.mesh.iter().flatten().map(|p| local(&self.project.location, *p));
        let bounds = points.next().map(|first| points.fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p))));
        let id = crate::bcf::guid_index(&self.project).get(&object.guid).copied();
        let id = id.filter(|_| change.new.is_some());
        self.compare.selected = Some(i);
        self.open_view(ViewId::ThreeD);
        self.selection = id.into_iter().collect();
        if let Some((lo, hi)) = bounds {
            self.cam3.target = (lo + hi) / 2.0;
            self.cam3.distance = ((hi - lo).length() * 2.5).clamp(5000.0, 200_000.0);
            self.need_fit = false;
        }
    }

    pub(crate) fn compare_window(&mut self, ctx: &egui::Context) {
        if !self.compare.open {
            return;
        }
        if self.compare.found.is_some() && self.compare.seen.as_deref().is_some_and(|p| *p != self.project) {
            let selected = self.compare.selected;
            self.compare_now();
            self.compare.selected = selected.filter(|i| self.compare.found.as_ref().is_some_and(|f| *i < f.changes.len()));
        }
        let mut open = true;
        egui::Window::new(tr("Compare Models", "모델 비교"))
            .open(&mut open)
            .default_pos([ctx.content_rect().right() - 440.0, 110.0])
            .default_width(410.0)
            .show(ctx, |ui| self.compare_contents(ui));
        self.compare.open = open;
    }

    fn compare_contents(&mut self, ui: &mut egui::Ui) {
        let mut pick = None;
        let mut again = false;
        let current = tr("Current project", "지금 프로젝트");
        egui::Grid::new("compare sources").num_columns(3).show(ui, |ui| {
            ui.label(tr("Older", "이전 버전"));
            ui.label(self.compare.old.as_ref().map_or("-", |s| s.0.as_str()));
            ui.horizontal(|ui| {
                if ui.button(tr("Open…", "열기…")).clicked() {
                    pick = Some(true);
                }
                if ui.button(tr("Keep current", "지금 상태 보관")).clicked() {
                    let name = tr("Kept state", "보관한 상태").to_string();
                    self.compare.old = Some((name, Source::Gtl(Box::new(self.project.clone()))));
                    again = true;
                }
            });
            ui.end_row();
            ui.label(tr("Newer", "새 버전"));
            ui.label(self.compare.new.as_ref().map_or(current, |s| s.0.as_str()));
            ui.horizontal(|ui| {
                if ui.button(tr("Open… ", "열기… ")).clicked() {
                    pick = Some(false);
                }
                if self.compare.new.is_some() && ui.button(current).clicked() {
                    self.compare.new = None;
                    again = true;
                }
            });
            ui.end_row();
        });
        if let Some(older) = pick {
            if let Some(path) = rfd::FileDialog::new().add_filter("IFC, GTL", &["ifc", "gtl"]).pick_file() {
                match open_source(&path) {
                    Ok(source) => {
                        let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                        if older {
                            self.compare.old = Some((name, source));
                        } else {
                            self.compare.new = Some((name, source));
                        }
                        again = true;
                    }
                    Err(e) => self.compare.error = e,
                }
            }
        }
        if again {
            self.compare_now();
        }
        if !self.compare.error.is_empty() {
            ui.colored_label(color32(Kind::Deleted.color()), &self.compare.error);
        }
        let Some(found) = &self.compare.found else {
            ui.weak(tr("Choose the older version (IFC or GTL).", "이전 버전(IFC 또는 GTL)을 고르십시오."));
            return;
        };
        ui.separator();
        let total = found.changes.len();
        ui.label(trf!("{total} changed object(s)", "바뀐 객체 {total}개"));
        ui.horizontal_wrapped(|ui| {
            if ui.selectable_label(self.compare.filter.is_none(), tr("All", "전체")).clicked() {
                self.compare.filter = None;
            }
            for kind in Kind::ALL {
                let count = found.changes.iter().filter(|c| c.kinds.contains(&kind)).count();
                let text = egui::RichText::new(format!("{} {count}", kind.label())).color(color32(kind.color()));
                if ui.selectable_label(self.compare.filter == Some(kind), text).clicked() {
                    self.compare.filter = Some(kind);
                }
            }
        });
        let shown: Vec<usize> = (0..total).filter(|&i| self.compare.filter.is_none_or(|k| found.changes[i].kinds.contains(&k))).collect();
        let mut clicked = None;
        let row = ui.text_style_height(&egui::TextStyle::Button) + 6.0;
        egui::ScrollArea::vertical().max_height(220.0).show_rows(ui, row, shown.len(), |ui, range| {
            for &i in &shown[range] {
                let c = &found.changes[i];
                let o = c.object(&found.old, &found.new);
                let kinds = c.kinds.iter().map(|k| k.label()).collect::<Vec<_>>().join("+");
                let text = egui::RichText::new(format!("{kinds} · {}", o.name)).color(color32(c.kinds[0].color()));
                if ui.selectable_label(self.compare.selected == Some(i), text).clicked() {
                    clicked = Some(i);
                }
            }
        });
        if let Some((i, c)) = self.compare.selected.and_then(|i| found.changes.get(i).map(|c| (i, c))) {
            let o = c.object(&found.old, &found.new);
            ui.separator();
            ui.label(&o.name);
            ui.weak(format!("GUID {}", o.guid));
            if c.old.is_some() && c.new.is_some() {
                ui.weak(match c.by {
                    Match::Guid => tr("Matched by GUID", "GUID로 연결"),
                    Match::Shape => tr("Matched by shape (GUID differs)", "모양으로 연결 (GUID 다름)"),
                    Match::Position => tr("Matched by type and position (GUID differs)", "유형과 위치로 연결 (GUID 다름)"),
                });
            }
            egui::ScrollArea::vertical().id_salt(("compare details", i)).max_height(90.0).show(ui, |ui| {
                for line in &c.details {
                    ui.label(line);
                }
            });
        }
        let mut save = false;
        ui.separator();
        ui.horizontal(|ui| {
            save = ui.button(tr("Export CSV…", "CSV 저장…")).clicked();
            if ui.button(tr("Clear", "지우기")).clicked() {
                clicked = None;
                again = true;
                self.compare.old = None;
                self.compare.new = None;
            }
        });
        if save {
            let text = compare::csv(&found.changes, &found.old, &found.new);
            if let Some(path) = rfd::FileDialog::new().add_filter("CSV", &["csv"]).set_file_name("changes.csv").save_file() {
                self.message = match std::fs::write(&path, text) {
                    Ok(()) => trf!("Saved: {}", "저장: {}", path.display()),
                    Err(e) => trf!("Save failed: {e}", "저장 실패: {e}"),
                };
            }
        }
        if self.compare.old.is_none() {
            self.compare_now();
        } else if let Some(i) = clicked {
            self.show_change(i);
        }
    }
}
