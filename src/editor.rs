//! 패밀리 편집기 화면

use crate::family::Section;
use crate::family::*;
use crate::i18n::{tr, trf};
use crate::model::{History, Kind, Project};
use crate::view::{self, Camera3D};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Sense, Shape, Stroke, Vec2};
use eframe::egui_wgpu;
use glam::DVec2;
use std::path::PathBuf;

const PLANE: Color32 = Color32::from_rgb(90, 200, 120);
use crate::theme::{self};
fn axes() -> [&'static str; 3] {
    [tr("Left/Right (X)", "좌우 (X)"), tr("Front/Back (Y)", "앞뒤 (Y)"), tr("Height (Z)", "높이 (Z)")]
}

pub enum Outcome {
    None,
    Close,
    Load(Family),
}

/// 곡면 예시: 원판 상판, 원기둥 기둥, 원뿔대 받침
fn section_name(s: &Section) -> &'static str {
    if s.horizontal {
        return tr("Horizontal Sweep", "수평 스윕");
    }
    match (s.top.is_empty(), s.path.is_empty()) {
        (true, true) => tr("Extrusion", "돌출"),
        (false, true) => tr("Blend", "블렌드"),
        (true, false) => tr("Sweep", "스윕"),
        (false, false) => tr("Swept Blend", "스윕 블렌드"),
    }
}

fn percent_row(ui: &mut egui::Ui, point: &mut [f64; 2], range: std::ops::RangeInclusive<f64>) {
    ui.horizontal(|ui| {
        for v in point.iter_mut() {
            let mut percent = *v * 100.0;
            if ui.add(egui::DragValue::new(&mut percent).range(range.clone()).suffix("%")).changed() {
                *v = percent / 100.0;
            }
        }
    });
}

/// 단면 점과 경로 점 편집. 윗면은 아랫면과 점의 수가 같게 유지한다.
fn section_editor(ui: &mut egui::Ui, s: &mut Section) {
    if s.horizontal {
        ui.horizontal(|ui| {
            ui.label(tr("Profile width (X %)", "단면 폭 (X %)"));
            let mut percent = s.width * 100.0;
            if ui.add(egui::DragValue::new(&mut percent).range(1.0..=100.0).suffix("%")).changed() {
                s.width = percent / 100.0;
            }
        });
    }
    let title = if s.horizontal {
        tr("Profile (across %, height %)", "단면 (가로 %, 높이 %)")
    } else {
        tr("Profile (X %, Y %)", "단면 (X %, Y %)")
    };
    ui.collapsing(title, |ui| {
        for point in &mut s.profile {
            percent_row(ui, point, 0.0..=100.0);
        }
        ui.horizontal(|ui| {
            if ui.button(tr("Add point", "점 추가")).clicked() {
                for ring in [&mut s.profile, &mut s.top] {
                    if ring.len() >= 2 {
                        let (a, b) = (ring[ring.len() - 1], ring[0]);
                        ring.push([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]);
                    }
                }
            }
            if s.profile.len() > 3 && ui.button(tr("Remove point", "점 삭제")).clicked() {
                s.profile.pop();
                s.top.pop();
            }
        });
    });
    if !s.top.is_empty() {
        ui.collapsing(tr("Top profile (X %, Y %)", "윗면 단면 (X %, Y %)"), |ui| {
            for point in &mut s.top {
                percent_row(ui, point, 0.0..=100.0);
            }
        });
    }
    if !s.path.is_empty() {
        let title = if s.horizontal {
            tr("Path on plan (X %, Y %)", "평면 경로 (X %, Y %)")
        } else {
            tr("Path offsets, bottom to top (X %, Y %)", "경로 이동량, 아래에서 위 (X %, Y %)")
        };
        ui.collapsing(title, |ui| {
            for point in &mut s.path {
                percent_row(ui, point, -500.0..=500.0);
            }
            ui.horizontal(|ui| {
                if ui.button(tr("Add point", "점 추가")).clicked() {
                    s.path.extend(s.path.last().copied());
                }
                if s.path.len() > 2 && ui.button(tr("Remove point", "점 삭제")).clicked() {
                    s.path.pop();
                }
            });
        });
    }
}

fn round_table() -> Family {
    let mut f = Family::template(FamilyCategory::Component);
    f.name = "Round Table".into();
    let top = f.solids[0].clone();
    let foot = f.planes.iter().find(|p| p.name == "Floor").map(|p| p.id);
    let under = top.min[2];
    let inner = |axis: usize| {
        let mut ids = f.solids.iter().skip(1).flat_map(|s| [s.min[axis], s.max[axis]]).collect::<Vec<_>>();
        ids.sort();
        ids.dedup();
        ids
    };
    let (x, y) = (inner(0), inner(1));
    f.solids = vec![Solid { name: "Top".into(), profile: cylinder(), ..top.clone() }];
    if let Some(foot) = foot {
        // 상판 면과 안쪽 평면에 잠가 기둥과 받침을 만든다.
        if x.len() >= 3 && y.len() >= 3 {
            f.add_symmetric(0, "Leg");
            f.add_symmetric(1, "Leg");
            let pair = |f: &Family, axis: usize| {
                let mut list = f.planes.iter().filter(|p| p.axis == axis && p.expr.ends_with("Leg/2")).map(|p| p.id);
                (list.next().unwrap_or_default(), list.next().unwrap_or_default())
            };
            let (px, py) = (pair(&f, 0), pair(&f, 1));
            f.add_solid("Column", px, py, (foot, under), false, Material::Metal);
            if let Some(s) = f.solids.last_mut() {
                s.profile = cylinder();
            }
            let height = f.add_plane(2, "Base Top", "40");
            f.add_solid("Base", (top.min[0], top.max[0]), (top.min[1], top.max[1]), (foot, height), false, Material::Metal);
            if let Some(s) = f.solids.last_mut() {
                s.profile = cone();
            }
        }
    }
    f
}

pub struct Editor {
    family: Family,
    saved: Family,
    history: History<Family>,
    path: Option<PathBuf>,
    current: usize,
    cam: Camera3D,
    need_fit: bool,
    new_param: String,
    new_plane_axis: usize,
    message: String,
}

impl Editor {
    pub fn new(category: FamilyCategory) -> Self {
        let family = Family::template(category);
        Self {
            saved: family.clone(),
            family,
            history: Default::default(),
            path: None,
            current: 0,
            cam: Camera3D::new(),
            need_fit: true,
            new_param: String::new(),
            new_plane_axis: 0,
            message: String::new(),
        }
    }

    /// 프로젝트에 들어 있는 패밀리를 편집한다.
    pub fn edit(family: Family) -> Self {
        let category = family.category;
        Self { saved: family.clone(), family, ..Self::new(category) }
    }

    pub fn dirty(&self) -> bool {
        self.family != self.saved
    }

    /// 저장하지 않은 내용이 있으면 확인한다. false면 작업을 중단한다.
    pub fn confirm_discard(&mut self) -> bool {
        if !self.dirty() {
            return true;
        }
        match rfd::MessageDialog::new()
            .set_title(tr("Giteul", "기틀"))
            .set_description(tr("Save changes to the family?", "패밀리 변경 내용을 저장하시겠습니까?"))
            .set_buttons(rfd::MessageButtons::YesNoCancel)
            .show()
        {
            rfd::MessageDialogResult::Yes => self.save(),
            rfd::MessageDialogResult::No => true,
            _ => false,
        }
    }

    fn save(&mut self) -> bool {
        let path = self.path.clone().or_else(|| {
            rfd::FileDialog::new()
                .add_filter(tr("Giteul Family", "기틀 패밀리"), &["gfa"])
                .set_file_name(format!("{}.gfa", self.family.name))
                .save_file()
        });
        let Some(path) = path else { return false };
        let path = path.with_extension("gfa");
        match self.family.save(&path) {
            Ok(()) => {
                self.saved = self.family.clone();
                self.message = trf!("Saved: {}", "저장: {}", path.display());
                self.path = Some(path);
                true
            }
            Err(e) => {
                self.message = trf!("Save failed: {e}", "저장 실패: {e}");
                false
            }
        }
    }

    fn replace(&mut self, family: Family, path: Option<PathBuf>) {
        self.saved = family.clone();
        self.family = family;
        self.path = path;
        self.history = Default::default();
        self.current = 0;
        self.need_fit = true;
        self.message.clear();
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) -> Outcome {
        let ctx = ui.ctx().clone();
        let typing = ctx.egui_wants_keyboard_input();
        self.history.group(typing || ctx.input(|i| i.pointer.primary_down()));
        let (mut undo, mut redo, mut save) = ctx.input(|i| {
            let c = i.modifiers.command && !typing;
            (
                c && !i.modifiers.shift && i.key_pressed(egui::Key::Z),
                c && (i.key_pressed(egui::Key::Y) || (i.modifiers.shift && i.key_pressed(egui::Key::Z))),
                i.modifiers.command && i.key_pressed(egui::Key::S),
            )
        });
        let mut outcome = Outcome::None;

        egui::Panel::top("family_ribbon").frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::symmetric(16, 8))).show(
            ui,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(tr("Family Editor", "패밀리 편집기"));
                    ui.menu_button(tr("New Family", "새 패밀리"), |ui| {
                        if ui.button(tr("Round Table", "원형 탁자")).clicked() {
                            ui.close();
                            if self.confirm_discard() {
                                self.replace(round_table(), None);
                            }
                        }
                        for c in FamilyCategory::ALL {
                            if ui.button(c.label()).clicked() {
                                ui.close();
                                if self.confirm_discard() {
                                    self.replace(Family::template(c), None);
                                }
                            }
                        }
                    });
                    if ui.button(tr("Open", "열기")).clicked() && self.confirm_discard() {
                        if let Some(path) = rfd::FileDialog::new().add_filter(tr("Giteul Family", "기틀 패밀리"), &["gfa"]).pick_file()
                        {
                            match Family::load(&path) {
                                Ok(f) => self.replace(f, Some(path)),
                                Err(e) => self.message = trf!("Open failed: {e}", "열기 실패: {e}"),
                            }
                        }
                    }
                    save |= ui.button(tr("Save", "저장")).clicked();
                    undo |= ui.button(tr("Undo", "되돌리기")).clicked();
                    redo |= ui.button(tr("Redo", "다시 실행")).clicked();
                    ui.separator();
                    if ui.button(tr("Load into Project", "프로젝트에 로드")).clicked() {
                        match self.family.validate() {
                            Ok(()) => outcome = Outcome::Load(self.family.clone()),
                            Err(e) => self.message = e,
                        }
                    }
                    if ui.button(tr("Close Editor", "편집기 닫기")).clicked() && self.confirm_discard() {
                        outcome = Outcome::Close;
                    }
                });
            },
        );
        if undo {
            self.history.undo(&mut self.family);
        }
        if redo {
            self.history.redo(&mut self.family);
        }
        if save {
            self.save();
        }
        self.current = self.current.min(self.family.types.len().saturating_sub(1));

        let error = self.family.validate().err();
        egui::Panel::bottom("family_status")
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::symmetric(16, 4)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    match &error {
                        Some(e) => ui.colored_label(Color32::from_rgb(255, 130, 110), e),
                        None => ui.label(format!("{}{}", self.family.name, if self.dirty() { " *" } else { "" })),
                    };
                    if !self.message.is_empty() {
                        ui.separator();
                        ui.label(&self.message);
                    }
                });
            });
        egui::Panel::left("family_side")
            .default_size(370.0)
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(16)))
            .show(ui, |ui| {
                egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                    let mut f = self.family.clone();
                    self.side(ui, &mut f);
                    self.history.run(&mut self.family, |old| *old = f);
                });
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(8)))
            .show(ui, |ui| self.views(ui));
        outcome
    }

    fn side(&mut self, ui: &mut egui::Ui, f: &mut Family) {
        ui.horizontal(|ui| {
            ui.label(tr("Name", "이름"));
            ui.text_edit_singleline(&mut f.name);
        });
        ui.label(trf!("Category: {}", "분류: {}", f.category.label()));

        ui.separator();
        ui.strong(tr("Type", "유형"));
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("ftype")
                .selected_text(f.types.get(self.current).map_or(tr("None", "없음"), |t| t.name.as_str()))
                .show_ui(ui, |ui| {
                    for (i, t) in f.types.iter().enumerate() {
                        ui.selectable_value(&mut self.current, i, &t.name);
                    }
                });
            if ui.button(tr("Add", "추가")).clicked() {
                let mut t = f.types.get(self.current).cloned().unwrap_or(TypeDef { name: "Type".into(), values: vec![] });
                while f.types.iter().any(|o| o.name == t.name) {
                    t.name += " 2";
                }
                f.types.push(t);
                self.current = f.types.len() - 1;
            }
            if f.types.len() > 1 && ui.button(tr("Delete", "삭제")).clicked() {
                f.types.remove(self.current);
                self.current = 0;
            }
        });
        if let Some(name) = f.types.get(self.current).map(|t| t.name.clone()) {
            let mut edited = name.clone();
            ui.horizontal(|ui| {
                ui.label(tr("Type name", "유형 이름"));
                ui.text_edit_singleline(&mut edited);
            });
            if edited != name && !f.types.iter().any(|t| t.name == edited) {
                f.types[self.current].name = edited;
            }
        }

        ui.separator();
        ui.strong(tr("Parameters (mm)", "파라미터 (mm)"));
        let values = f.values(f.types.get(self.current)).unwrap_or_default();
        let mut remove = None;
        egui::Grid::new("params").num_columns(4).striped(true).show(ui, |ui| {
            ui.label(tr("Name", "이름"));
            ui.label(tr("Value", "값"));
            ui.label(tr("Formula", "수식"));
            ui.end_row();
            for i in 0..f.params.len() {
                let p = f.params[i].clone();
                ui.label(&p.name);
                if p.formula.trim().is_empty() {
                    let mut v = values.get(&p.name).copied().unwrap_or(p.value);
                    if ui.add(egui::DragValue::new(&mut v).speed(5.0).range(0.0..=100000.0).update_while_editing(false)).changed() {
                        match f.types.get_mut(self.current) {
                            Some(t) => match t.values.iter_mut().find(|x| x.0 == p.name) {
                                Some(x) => x.1 = v,
                                None => t.values.push((p.name.clone(), v)),
                            },
                            None => f.params[i].value = v,
                        }
                    }
                } else {
                    ui.label(values.get(&p.name).map_or(tr("Error", "오류").into(), |v| format!("{v:.0}")));
                }
                ui.add(egui::TextEdit::singleline(&mut f.params[i].formula).desired_width(110.0));
                if ui.small_button("×").clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
        if let Some(i) = remove {
            f.params.remove(i);
        }
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.new_param)
                    .hint_text(tr("New parameter name", "새 파라미터 이름"))
                    .desired_width(150.0),
            );
            let name = self.new_param.trim().to_string();
            let valid = name.chars().next().is_some_and(|c| c.is_alphabetic())
                && name.chars().all(|c| c.is_alphanumeric() || c == '_')
                && !f.params.iter().any(|p| p.name == name);
            if ui.add_enabled(valid, egui::Button::new(tr("Add", "추가"))).clicked() {
                f.params.push(Param { name, value: 100.0, formula: String::new() });
                self.new_param.clear();
            }
        });

        ui.separator();
        ui.collapsing(tr("Reference Planes", "참조 평면"), |ui| {
            let mut delete = None;
            for axis in 0..3 {
                ui.label(axes()[axis]);
                for i in 0..f.planes.len() {
                    if f.planes[i].axis != axis {
                        continue;
                    }
                    let used = f.plane_in_use(f.planes[i].id);
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut f.planes[i].name).desired_width(110.0));
                        ui.label("=");
                        ui.add(egui::TextEdit::singleline(&mut f.planes[i].expr).desired_width(130.0));
                        if ui
                            .add_enabled(!used, egui::Button::new("×").small())
                            .on_disabled_hover_text(tr("A solid is locked to this plane", "형상이 잠겨 있는 평면"))
                            .clicked()
                        {
                            delete = Some(i);
                        }
                    });
                }
            }
            if let Some(i) = delete {
                f.planes.remove(i);
            }
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("axis").selected_text(axes()[self.new_plane_axis]).show_ui(ui, |ui| {
                    for (i, a) in axes().into_iter().enumerate() {
                        ui.selectable_value(&mut self.new_plane_axis, i, a);
                    }
                });
                if ui.button(tr("Add Plane", "평면 추가")).clicked() {
                    let n = format!("Plane {}", f.planes.len() + 1);
                    f.add_plane(self.new_plane_axis, &n, "0");
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("EQ plane pair:", "EQ 평면 쌍:"));
                for p in f.params.clone() {
                    let exists = f.planes.iter().any(|pl| pl.axis == self.new_plane_axis && pl.expr == format!("{}/2", p.name));
                    if !exists && ui.small_button(&p.name).clicked() {
                        f.add_symmetric(self.new_plane_axis, &p.name);
                    }
                }
            });
        });

        ui.collapsing(tr("Solids and Voids (faces locked to planes)", "솔리드·보이드 (면을 참조 평면에 잠금)"), |ui| {
            let planes = f.planes.clone();
            let mut delete = None;
            for (i, s) in f.solids.iter_mut().enumerate() {
                ui.push_id(i, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut s.name).desired_width(100.0));
                        ui.checkbox(&mut s.void, tr("Void", "보이드"));
                        egui::ComboBox::from_id_salt("mat").selected_text(s.material.label()).show_ui(ui, |ui| {
                            for m in Material::ALL {
                                ui.selectable_value(&mut s.material, m, m.label());
                            }
                        });
                        if ui.small_button("×").clicked() {
                            delete = Some(i);
                        }
                    });
                    if !s.void {
                        let shapes = [
                            (tr("Box", "직육면체"), Vec::new()),
                            (tr("Cylinder", "원기둥"), cylinder()),
                            (tr("Cone", "원뿔대"), cone()),
                            (tr("Sphere", "구"), sphere()),
                        ];
                        let kind = s.section.as_ref().map(section_name);
                        let current = if let Some(name) = kind {
                            name
                        } else if s.profile.is_empty() {
                            tr("Box", "직육면체")
                        } else {
                            shapes.iter().find(|x| x.1 == s.profile).map_or(tr("Revolve", "회전"), |x| x.0)
                        };
                        ui.horizontal(|ui| {
                            ui.label(tr("Shape", "형태"));
                            egui::ComboBox::from_id_salt("shape").height(360.0).selected_text(current).show_ui(ui, |ui| {
                                for (label, profile) in shapes {
                                    if ui.selectable_label(current == label, label).clicked() {
                                        s.profile = profile;
                                        s.section = None;
                                    }
                                }
                                for section in [
                                    Section::extrusion(),
                                    Section::blend(),
                                    Section::sweep(),
                                    Section::swept_blend(),
                                    Section::horizontal_sweep(),
                                ] {
                                    let label = section_name(&section);
                                    if ui.selectable_label(current == label, label).clicked() {
                                        s.profile.clear();
                                        s.section = Some(section);
                                    }
                                }
                            });
                        });
                        if let Some(section) = &mut s.section {
                            section_editor(ui, section);
                        }
                        if !s.profile.is_empty() {
                            ui.collapsing(tr("Profile (radius %, height %)", "회전 단면 (반지름 %, 높이 %)"), |ui| {
                                for point in &mut s.profile {
                                    ui.horizontal(|ui| {
                                        for v in point.iter_mut() {
                                            let mut percent = *v * 100.0;
                                            if ui.add(egui::DragValue::new(&mut percent).range(0.0..=100.0)).changed() {
                                                *v = percent / 100.0;
                                            }
                                        }
                                    });
                                }
                                ui.horizontal(|ui| {
                                    if ui.button(tr("Add point", "점 추가")).clicked() {
                                        let n = s.profile.len();
                                        let (a, b) = (s.profile[n - 2], s.profile[n - 1]);
                                        s.profile.insert(n - 1, [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]);
                                    }
                                    if s.profile.len() > 2 && ui.button(tr("Remove point", "점 삭제")).clicked() {
                                        s.profile.remove(s.profile.len() - 2);
                                    }
                                });
                            });
                        }
                    }
                    if !s.void && s.section.is_none() {
                        ui.horizontal(|ui| {
                            ui.label(tr("Chamfer", "챔퍼"));
                            ui.add(crate::theme::length(&mut s.chamfer).range(0.0..=5000.0));
                            ui.label(tr("Segments", "세그먼트"));
                            let mut segments = s.segments.max(1);
                            if ui.add(egui::DragValue::new(&mut segments).range(1..=12).speed(0.1)).changed() {
                                s.segments = segments;
                            }
                        });
                    }
                    for axis in 0..3 {
                        ui.horizontal(|ui| {
                            ui.label(["X", "Y", "Z"][axis]);
                            for (side, value) in [("a", &mut s.min[axis]), ("b", &mut s.max[axis])] {
                                let name = planes.iter().find(|p| p.id == *value).map_or("?", |p| p.name.as_str());
                                egui::ComboBox::from_id_salt((axis, side)).width(110.0).selected_text(name).show_ui(ui, |ui| {
                                    for p in planes.iter().filter(|p| p.axis == axis) {
                                        ui.selectable_value(value, p.id, &p.name);
                                    }
                                });
                            }
                        });
                    }
                    ui.separator();
                });
            }
            if let Some(i) = delete {
                f.solids.remove(i);
            }
            if ui.button(tr("Add Solid", "솔리드 추가")).clicked() {
                let mut ends = [(0, 0); 3];
                for (axis, end) in ends.iter_mut().enumerate() {
                    let mut ids = f.planes.iter().filter(|p| p.axis == axis).map(|p| p.id);
                    let a = ids.next();
                    let b = ids.next();
                    match (a, b) {
                        (Some(a), Some(b)) => *end = (a, b),
                        _ => {
                            self.message = trf!(
                                "At least 2 reference planes are needed for {}",
                                "{} 방향의 참조 평면이 2개 이상 필요합니다",
                                axes()[axis]
                            );
                            return;
                        }
                    }
                }
                let n = format!("Solid {}", f.solids.len() + 1);
                f.add_solid(&n, ends[0], ends[1], ends[2], false, Material::Wood);
            }
        });
    }

    /// 임시 프로젝트에 현재 유형 하나만 배치한다.
    fn preview(&self) -> Project {
        let def = self.family.types.get(self.current);
        let mut preview = Project::new();
        if let Ok(first) = preview.load_family(&self.family) {
            let type_id = def.and_then(|d| preview.types.iter().find(|t| t.source != 0 && t.name == d.name)).map_or(first, |t| t.id);
            let level = preview.levels[0].id;
            preview.add(type_id, Kind::Component { level, offset: 0.0, position: DVec2::ZERO, angle: 0.0 });
        }
        preview
    }

    fn views(&mut self, ui: &mut egui::Ui) {
        let full = ui.available_size();
        ui.label(tr("3D preview (drag: orbit, wheel: zoom)", "3D 미리보기 (드래그: 회전, 휠: 확대)"));
        let (rect, response) = ui.allocate_exact_size(Vec2::new(full.x, (full.y * 0.55).max(100.0)), Sense::click_and_drag());
        ui.painter().rect_filled(rect, 0.0, theme::SKY);
        let preview = self.preview();
        if self.need_fit {
            self.cam.fit(&preview.prisms());
            self.need_fit = false;
        }
        if response.dragged() {
            self.cam.orbit(ui.input(|i| i.pointer.delta()));
        }
        if response.contains_pointer() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            self.cam.zoom(pinch as f64 * (scroll as f64 * 0.003).exp());
        }
        ui.painter().add(egui_wgpu::Callback::new_paint_callback(
            rect,
            view::build_scene(&preview, &self.cam, rect, &[], &Default::default(), &Default::default(), &Default::default()),
        ));

        let half = Vec2::new((full.x - 8.0) / 2.0, ui.available_height().max(80.0) - 20.0);
        ui.horizontal(|ui| {
            for (title, h, v) in [(tr("Front (X-Z)", "정면 (X-Z)"), 0, 2), (tr("Plan (X-Y)", "평면 (X-Y)"), 0, 1)] {
                ui.vertical(|ui| {
                    ui.label(title);
                    self.drawing(ui, half, h, v);
                });
            }
        });
    }

    /// 참조 평면(점선)과 치수를 표시하는 2D 도면
    fn drawing(&self, ui: &mut egui::Ui, size: Vec2, h: usize, v: usize) {
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, crate::theme::canvas());
        let def = self.family.types.get(self.current);
        let Ok(positions) = self.family.plane_positions(def) else { return };
        let extent = |axis: usize| {
            let values = self.family.planes.iter().filter(|p| p.axis == axis).filter_map(|p| positions.get(&p.id).copied());
            values.fold((0.0f64, 100.0f64), |(lo, hi), x| (lo.min(x), hi.max(x)))
        };
        let ((x0, x1), (y0, y1)) = (extent(h), extent(v));
        let scale = ((rect.width() as f64 - 165.0) / (x1 - x0)).min((rect.height() as f64 - 50.0) / (y1 - y0)).max(0.001);
        let at = |x: f64, y: f64| {
            Pos2::new(
                rect.center().x - 58.0 + ((x - (x0 + x1) / 2.0) * scale) as f32,
                rect.center().y + 8.0 - ((y - (y0 + y1) / 2.0) * scale) as f32,
            )
        };
        // 실제 형상: 아랫면·윗면 윤곽과 세로 모서리를 투영한다.
        for prism in self.preview().prisms() {
            let c = prism.material.map_or([0.6; 3], |m| m.color()).map(|c| (c * 255.0) as u8);
            let fill = Color32::from_rgba_unmultiplied(c[0], c[1], c[2], 60);
            let stroke = Stroke::new(1.0, crate::theme::ink());
            let top = prism.top_poly();
            let point = |p: DVec2, z: f64| {
                let q = [p.x, p.y, z];
                at(q[h], q[v])
            };
            if v == 1 {
                for t in crate::model::triangulate(&prism.poly) {
                    painter.add(Shape::convex_polygon(t.map(|p| point(p, prism.z0)).to_vec(), fill, Stroke::NONE));
                }
            }
            let n = prism.poly.len();
            for i in 0..n {
                let j = (i + 1) % n;
                if v == 2 {
                    let face = vec![
                        point(prism.poly[i], prism.z0),
                        point(prism.poly[j], prism.z0),
                        point(top[j], prism.z1),
                        point(top[i], prism.z1),
                    ];
                    painter.add(Shape::convex_polygon(face, fill.gamma_multiply(0.4), Stroke::NONE));
                }
                painter.line_segment([point(prism.poly[i], prism.z0), point(prism.poly[j], prism.z0)], stroke);
                painter.line_segment([point(top[i], prism.z1), point(top[j], prism.z1)], stroke);
                if !prism.smooth_at(i) {
                    painter.line_segment([point(prism.poly[i], prism.z0), point(top[i], prism.z1)], stroke);
                }
            }
        }
        // 가까운 평면의 글자는 겹치지 않도록 한 줄씩 비킨다.
        let mut planes: Vec<(&Plane, f64)> = self
            .family
            .planes
            .iter()
            .filter_map(|p| Some((p, *positions.get(&p.id)?)))
            .filter(|(p, _)| p.axis == h || p.axis == v)
            .collect();
        planes.sort_by(|a, b| a.1.total_cmp(&b.1));
        let stroke = Stroke::new(1.0, PLANE);
        let (mut last_right, mut top_row, mut last_top, mut shift) = (f32::MIN, 0, f32::MAX, 0.0);
        for (p, value) in planes {
            if p.axis == h {
                let x = at(value, y0).x;
                painter.extend(Shape::dashed_line(&[Pos2::new(x, rect.top() + 30.0), Pos2::new(x, rect.bottom() - 4.0)], stroke, 6.0, 4.0));
                top_row = if x - last_right < 34.0 { (top_row + 1) % 2 } else { 0 };
                last_right = x;
                painter.text(
                    Pos2::new(x, rect.top() + 4.0 + 13.0 * top_row as f32),
                    Align2::CENTER_TOP,
                    format!("{value:.0}"),
                    FontId::proportional(11.0),
                    PLANE,
                );
            } else {
                let y = at(x0, value).y;
                painter.extend(Shape::dashed_line(
                    &[Pos2::new(rect.left() + 4.0, y), Pos2::new(rect.right() - 125.0, y)],
                    stroke,
                    6.0,
                    4.0,
                ));
                shift = if last_top - y < 12.0 { shift + 12.0 - (last_top - y) } else { 0.0 };
                last_top = y;
                painter.text(
                    Pos2::new(rect.right() - 121.0, y - shift),
                    Align2::LEFT_CENTER,
                    format!("{} {value:.0}", p.name),
                    FontId::proportional(11.0),
                    PLANE,
                );
            }
        }
    }
}
