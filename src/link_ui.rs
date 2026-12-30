//! 링크 모델 불러오기·다시 불러오기, 객체 선택과 읽기 전용 속성 창

use crate::i18n::tr;
use crate::view::{Camera3D, ray_triangle};
use crate::{App, ViewId, link, trf};
use eframe::egui;
use glam::DVec3;
use std::path::{Path, PathBuf};

fn choose() -> Option<PathBuf> {
    rfd::FileDialog::new().add_filter("IFC, Giteul", &["ifc", "IFC", "gtl"]).pick_file()
}

impl App {
    /// 새 링크 모델을 불러온다.
    pub(crate) fn append_model(&mut self) {
        let level = match self.view {
            ViewId::Plan(l, _) => l,
            _ => self.project.levels[0].id,
        };
        let Some(path) = choose() else { return };
        let name = path.file_name().map_or_else(|| "IFC".into(), |n| n.to_string_lossy().into_owned());
        match link::read(&path, self.project.location) {
            Ok(loaded) => {
                let (count, skipped) = (loaded.items.len(), loaded.skipped);
                self.edit(|p| p.add_link(level, name, path.to_string_lossy().into_owned(), loaded));
                self.message = trf!("Appended model: {count} objects", "모델 추가: 객체 {count}개");
                if skipped > 0 {
                    self.message += &trf!(" ({skipped} without geometry: size limit)", " (용량 상한으로 {skipped}개는 형상 제외)");
                }
            }
            Err(e) => self.message = e,
        }
    }

    /// 저장한 경로에서 다시 읽는다. 파일이 없으면 위치를 다시 묻는다.
    pub(crate) fn reload_model(&mut self, id: u64) {
        let Some(u) = self.project.underlays.iter().find(|u| u.id == id) else { return };
        let path = if Path::new(&u.path).is_file() { Some(PathBuf::from(&u.path)) } else { choose() };
        let Some(path) = path else { return };
        match link::read(&path, self.project.location) {
            Ok(loaded) => {
                let count = loaded.items.len();
                self.edit(|p| p.reload_link(id, path.to_string_lossy().into_owned(), loaded));
                let project = &self.project;
                self.selection.retain(|id| project.has(*id) || project.element(*id).is_some());
                self.message = trf!("Reloaded: {count} objects", "다시 불러옴: 객체 {count}개");
            }
            // 읽지 못하면 지금 내용을 그대로 둔다.
            Err(e) => self.message = e,
        }
    }

    /// 읽기 전용이므로 편집 명령의 대상에서 링크 객체를 뺀다.
    pub(crate) fn drop_linked_from_selection(&mut self) {
        let before = self.selection.len();
        let project = &self.project;
        self.selection.retain(|id| project.link_object(*id).is_none());
        if self.selection.len() < before {
            self.message = tr("Linked objects are read-only", "링크 객체는 읽기 전용입니다").into();
        }
    }

    /// 화면의 점에서 가장 가까운 링크 객체와 거리
    pub(crate) fn pick_linked(
        &self,
        cam: &Camera3D,
        rect: egui::Rect,
        at: egui::Pos2,
        shown: impl Fn(DVec3) -> bool,
    ) -> Option<(f64, u64)> {
        let (origin, dir) = cam.ray(rect, at);
        let mut best: Option<(f64, u64)> = None;
        for u in &self.project.underlays {
            for o in u.objects.iter().filter(|o| !o.hidden && !self.hidden.contains(&o.id)) {
                for &t in u.triangles(o) {
                    let Some(d) = ray_triangle(origin, dir, t) else { continue };
                    if best.is_none_or(|b| d < b.0) && shown(origin + dir * d) {
                        best = Some((d, o.id));
                    }
                }
            }
        }
        best
    }

    pub(crate) fn link_properties(&mut self, ui: &mut egui::Ui, id: u64) {
        let Some((u, o)) = self.project.link_object(id) else { return };
        ui.colored_label(crate::BLUE, tr("Linked object (read-only)", "링크 객체 (읽기 전용)"));
        let row = |ui: &mut egui::Ui, key: &str, value: &str| {
            if !value.is_empty() {
                ui.label(egui::RichText::new(key).weak());
                ui.add(egui::Label::new(value).wrap());
                ui.end_row();
            }
        };
        let point = |p: DVec3| format!("{:.0}, {:.0}, {:.0}", p.x, p.y, p.z);
        egui::Grid::new(("link", id)).num_columns(2).show(ui, |ui| {
            row(ui, tr("Model", "모델"), &u.name);
            row(ui, tr("Name", "이름"), &o.name);
            row(ui, tr("Class", "IFC 클래스·분류"), &o.class);
            row(ui, "GUID", &o.guid);
            row(ui, tr("Family", "패밀리"), &o.family);
            row(ui, tr("Type", "유형"), &o.type_name);
            row(ui, tr("Source ID", "원본 객체 번호"), &o.source_id.to_string());
            if let Some((lo, hi)) = u.bounds(o) {
                let center = (lo + hi) / 2.0;
                row(ui, tr("Center (mm)", "중심 (mm)"), &point(center));
                row(ui, tr("Source center", "원본 중심"), &point(u.source_point(center)));
                let s = hi - lo;
                row(ui, tr("Size (mm)", "크기 (mm)"), &format!("{:.0} × {:.0} × {:.0}", s.x, s.y, s.z));
            }
            row(ui, tr("Triangles", "삼각형"), &o.len.to_string());
        });
        if !o.properties.is_empty() {
            ui.separator();
            ui.label(tr("Source properties", "원본 속성"));
            egui::Grid::new(("link-properties", id)).num_columns(2).striped(true).show(ui, |ui| {
                for (k, v) in &o.properties {
                    row(ui, k, v);
                }
            });
        }
        let mut visible = !o.hidden;
        ui.separator();
        if ui.checkbox(&mut visible, tr("Visible", "표시")).changed() {
            self.edit(|p| {
                if let Some(o) = p.underlays.iter_mut().flat_map(|u| &mut u.objects).find(|o| o.id == id) {
                    o.hidden = !visible;
                }
            });
        }
    }

    /// 링크 모델 목록: 다시 불러오기, 제거, 숨긴 객체 다시 표시
    pub(crate) fn link_list(&mut self, ui: &mut egui::Ui) {
        let (mut reload, mut remove, mut show) = (None, None, None);
        // 평면에 놓인 링크는 그 평면에서 위치·각도 칸과 함께 보인다.
        let level = match self.view {
            ViewId::Plan(l, _) => Some(l),
            _ => None,
        };
        for u in self.project.underlays.iter().filter(|u| !u.mesh.is_empty()) {
            ui.horizontal_wrapped(|ui| {
                ui.label(trf!("Link: {} ({})", "링크: {} ({})", u.name, u.objects.len()));
                let listed = level == Some(u.level);
                if ui.button(tr("Reload", "다시 불러오기")).clicked() {
                    reload = Some(u.id);
                }
                if u.objects.iter().any(|o| o.hidden) && ui.button(tr("Show all", "모두 표시")).clicked() {
                    show = Some(u.id);
                }
                if !listed && ui.button("×").clicked() {
                    remove = Some(u.id);
                }
            });
        }
        if let Some(id) = reload {
            self.reload_model(id);
        }
        if let Some(id) = show {
            self.edit(|p| p.underlays.iter_mut().filter(|u| u.id == id).flat_map(|u| &mut u.objects).for_each(|o| o.hidden = false));
        }
        if let Some(id) = remove {
            self.edit(|p| p.underlays.retain(|u| u.id != id));
            let project = &self.project;
            self.selection.retain(|id| project.has(*id) || project.element(*id).is_some());
        }
    }
}
