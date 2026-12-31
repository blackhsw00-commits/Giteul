//! 패밀리 라이브러리 창

use crate::App;
use crate::family::{Family, FamilyCategory};
use crate::i18n::{tr, trf};
use crate::library::{self, Status};
use crate::model::{Kind, Project};
use crate::view::{self, Camera3D};
use eframe::egui::{self, Sense, Vec2};
use eframe::egui_wgpu;
use glam::DVec2;

#[derive(Default)]
pub struct Panel {
    pub open: bool,
    entries: Vec<library::Entry>,
    search: String,
    category: Option<FamilyCategory>,
    selected: Option<usize>,
    /// 선택이 바뀌면 다시 만드는 미리보기
    preview: Option<(usize, Project, Camera3D)>,
    scanned: bool,
}

impl App {
    pub(crate) fn library_window(&mut self, ctx: &egui::Context) {
        if !self.library.open {
            return;
        }
        if !self.library.scanned {
            self.rescan_library();
        }
        let mut open = true;
        egui::Window::new(tr("Family Library", "패밀리 라이브러리"))
            .open(&mut open)
            .default_pos([300.0, 90.0])
            .default_width(520.0)
            .show(ctx, |ui| self.library_contents(ui));
        self.library.open = open;
        if !open {
            self.library.scanned = false;
        }
    }

    fn rescan_library(&mut self) {
        self.library.entries = self.settings.library.as_deref().map(library::scan).unwrap_or_default();
        self.library.selected = None;
        self.library.preview = None;
        self.library.scanned = true;
    }

    fn library_contents(&mut self, ui: &mut egui::Ui) {
        let mut rescan = false;
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr("Choose Folder", "폴더 선택")).clicked() {
                if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                    self.settings.library = Some(folder);
                    if let Err(e) = self.settings.save(&crate::output_dir()) {
                        self.message = e;
                    }
                    rescan = true;
                }
            }
            rescan |= ui.button(tr("Refresh", "새로 고침")).clicked();
            let folder = self.settings.library.clone();
            if ui.add_enabled(folder.is_some(), egui::Button::new(tr("Import File", "파일 가져오기"))).clicked() {
                if let Some(path) = rfd::FileDialog::new().add_filter(tr("Giteul Family", "기틀 패밀리"), &["gfa"]).pick_file() {
                    let result = Family::load(&path).and_then(|f| library::store(folder.as_deref().unwrap_or(&path), &f));
                    match result {
                        Ok(p) => self.message = trf!("Saved: {}", "저장: {}", p.display()),
                        Err(e) => self.message = e,
                    }
                    rescan = true;
                }
            }
        });
        match &self.settings.library {
            Some(folder) => ui.label(folder.display().to_string()),
            None => ui.label(tr("Choose a library folder", "라이브러리 폴더를 선택하십시오")),
        };
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.library.search).hint_text(tr("Search", "검색")).desired_width(160.0));
            let chosen = self.library.category.map_or(tr("All categories", "모든 분류"), |c| c.label());
            egui::ComboBox::from_id_salt("library category").selected_text(chosen).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.library.category, None, tr("All categories", "모든 분류"));
                for c in FamilyCategory::ALL {
                    ui.selectable_value(&mut self.library.category, Some(c), c.label());
                }
            });
        });
        let search = self.library.search.to_lowercase();
        egui::ScrollArea::vertical().id_salt("library list").max_height(200.0).show(ui, |ui| {
            for (i, entry) in self.library.entries.iter().enumerate() {
                let file = entry.path.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let text = match &entry.family {
                    Ok(f) => {
                        if self.library.category.is_some_and(|c| c != f.category) {
                            continue;
                        }
                        let state = match library::status(&self.project, f) {
                            Status::NotLoaded => String::new(),
                            Status::Same => format!("  [{}]", tr("loaded", "로드됨")),
                            Status::Differs(r) => format!("  [{} r{r}]", tr("differs from project", "프로젝트와 다름")),
                            Status::OtherName(n) => format!("  [{} {n}]", tr("loaded as", "다른 이름으로 로드:")),
                        };
                        format!("{} — {} · r{} · {} {}{state}", f.name, f.category.label(), f.revision, f.types.len(), tr("types", "유형"))
                    }
                    Err(e) => format!("{file} — {e}"),
                };
                if !search.is_empty() && !text.to_lowercase().contains(&search) && !file.to_lowercase().contains(&search) {
                    continue;
                }
                if ui.selectable_label(self.library.selected == Some(i), text).clicked() {
                    self.library.selected = Some(i);
                }
            }
        });
        let selected = self.library.selected.and_then(|i| Some((i, self.library.entries.get(i)?.family.clone().ok()?)));
        if let Some((i, family)) = selected {
            self.library_preview(ui, i, &family);
            ui.horizontal_wrapped(|ui| {
                if ui.button(tr("Load into Project", "프로젝트에 로드")).clicked() {
                    if library::status(&self.project, &family) == Status::Same {
                        self.message = trf!("'{}' is already loaded", "'{}'은(는) 이미 로드되어 있습니다", family.name);
                    } else {
                        self.load_family(&family);
                    }
                }
                if ui.button(tr("Type Catalog (CSV)", "유형 카탈로그 (CSV)")).clicked() {
                    if let Some(path) = rfd::FileDialog::new().add_filter("CSV", &["csv", "txt"]).pick_file() {
                        let mut next = family.clone();
                        let result = std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| next.apply_type_catalog(&t));
                        match result.and_then(|n| {
                            let folder = self.settings.library.clone().unwrap_or_default();
                            library::store(&folder, &next).map(|_| n)
                        }) {
                            Ok(n) => self.message = trf!("{n} types added or updated", "유형 {n}개를 추가·갱신했습니다"),
                            Err(e) => self.message = e,
                        }
                        rescan = true;
                    }
                }
                if ui.button(tr("Export Catalog", "카탈로그 내보내기")).clicked() {
                    if let Some(path) =
                        rfd::FileDialog::new().add_filter("CSV", &["csv"]).set_file_name(format!("{}.csv", family.name)).save_file()
                    {
                        if let Err(e) = std::fs::write(path, family.type_catalog()) {
                            self.message = e.to_string();
                        }
                    }
                }
            });
            if let Some(folder) = &self.settings.library {
                let old = library::history(folder, &family.name);
                if !old.is_empty() {
                    ui.collapsing(trf!("Previous versions ({})", "이전 버전 ({})", old.len()), |ui| {
                        for path in old {
                            ui.horizontal(|ui| {
                                ui.label(path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
                                if ui.small_button(tr("Load", "로드")).clicked() {
                                    match Family::load(&path) {
                                        Ok(f) => self.load_family(&f),
                                        Err(e) => self.message = e,
                                    }
                                }
                            });
                        }
                    });
                }
            }
        }
        self.loaded_families(ui);
        if rescan {
            self.rescan_library();
        }
    }

    /// 프로젝트에 들어 있는 패밀리: 사용 수, 라이브러리로 내보내기, 교체, 언로드
    fn loaded_families(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.collapsing(tr("Loaded in this project", "이 프로젝트에 로드한 패밀리"), |ui| {
            let list: Vec<(u64, Family, usize)> =
                self.project.families.iter().map(|f| (f.id, f.family.clone(), self.project.family_users(f.id))).collect();
            for (id, family, used) in list {
                ui.horizontal(|ui| {
                    ui.label(format!("{} ({used})", family.name));
                    let folder = self.settings.library.clone();
                    if ui.add_enabled(folder.is_some(), egui::Button::new(tr("Export", "내보내기")).small()).clicked() {
                        match library::store(folder.as_deref().unwrap_or(std::path::Path::new("")), &family) {
                            Ok(p) => {
                                self.message = trf!("Saved: {}", "저장: {}", p.display());
                                self.library.scanned = false;
                            }
                            Err(e) => self.message = e,
                        }
                    }
                    if ui.small_button(tr("Replace", "교체")).clicked() {
                        if let Some(path) = rfd::FileDialog::new().add_filter(tr("Giteul Family", "기틀 패밀리"), &["gfa"]).pick_file()
                        {
                            let result = Family::load(&path).and_then(|f| self.edit(|p| p.replace_family(id, &f)));
                            match result {
                                Ok(n) => self.message = trf!("{n} elements replaced", "객체 {n}개를 교체했습니다"),
                                Err(e) => self.message = e,
                            }
                        }
                    }
                    if ui.add_enabled(used == 0, egui::Button::new(tr("Unload", "언로드")).small()).clicked() {
                        if let Err(e) = self.edit(|p| p.unload_family(id)) {
                            self.message = e;
                        }
                    }
                });
            }
        });
    }

    fn library_preview(&mut self, ui: &mut egui::Ui, index: usize, family: &Family) {
        if self.library.preview.as_ref().is_none_or(|p| p.0 != index) {
            let mut project = Project::new();
            if let Ok(type_id) = project.load_family(family) {
                let level = project.levels[0].id;
                project.add(type_id, Kind::Component { level, offset: 0.0, position: DVec2::ZERO, angle: 0.0 });
            }
            let mut cam = Camera3D::new();
            cam.fit(&project.prisms());
            self.library.preview = Some((index, project, cam));
        }
        let Some((_, project, cam)) = &mut self.library.preview else { return };
        let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width().max(300.0), 200.0), Sense::click_and_drag());
        ui.painter().rect_filled(rect, 0.0, crate::theme::SKY);
        if response.dragged() {
            cam.orbit(ui.input(|i| i.pointer.delta()));
        }
        ui.painter().add(egui_wgpu::Callback::new_paint_callback(
            rect,
            view::build_scene(
                project,
                cam,
                rect,
                &[],
                &Default::default(),
                &Default::default(),
                &Default::default(),
                &Default::default(),
                None,
                None,
            ),
        ));
    }
}
