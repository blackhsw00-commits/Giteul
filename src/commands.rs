//! 레빗의 편집 보조 명령: 인스턴스 선택, 유사 작성, 마지막 명령 반복, 우클릭 메뉴, 가시성, 선택 필터.

use crate::graphics::{Detail, ViewFilter};
use crate::i18n::{tr, trf};
use crate::model::{Category, Kind, Project};
use crate::settings::shortcut_label;
use crate::{Action, App, Tool, ViewId};
use eframe::egui;
use std::collections::HashSet;

pub const CATEGORIES: [Category; 12] = [
    Category::Wall,
    Category::Door,
    Category::Window,
    Category::Floor,
    Category::Ceiling,
    Category::Roof,
    Category::Column,
    Category::Beam,
    Category::Stair,
    Category::Railing,
    Category::Component,
    Category::Pad,
];

enum TemplateAction {
    Save(String),
    Apply(String),
    AllPlans(String),
    Delete(String),
}

impl Project {
    /// 선택한 요소와 같은 유형의 모든 요소
    pub fn all_instances(&self, ids: &[u64]) -> Vec<u64> {
        let types: HashSet<u64> = ids.iter().filter_map(|id| self.element(*id)).map(|e| e.type_id).collect();
        self.elements.iter().filter(|e| types.contains(&e.type_id)).map(|e| e.id).collect()
    }

    /// 선택한 벽에 끝점으로 이어진 벽을 모두 더한다.
    pub fn wall_chain(&self, start: u64) -> Vec<u64> {
        let ends = |id: u64| match self.element(id).map(|e| &e.kind) {
            Some(Kind::Wall { a, b, base, .. }) => Some((*a, *b, *base)),
            _ => None,
        };
        let mut chain = vec![start];
        let mut at = 0;
        while at < chain.len() {
            if let Some((a, b, base)) = ends(chain[at]) {
                for e in &self.elements {
                    let Some((c, d, level)) = ends(e.id) else { continue };
                    if level == base && !chain.contains(&e.id) && [a, b].iter().any(|p| p.distance(c) < 1.0 || p.distance(d) < 1.0) {
                        chain.push(e.id);
                    }
                }
            }
            at += 1;
        }
        chain
    }

    /// 여러 객체의 유형을 바꾼다. 고정한 객체는 건드리지 않는다.
    pub fn set_types(&mut self, ids: &[u64], type_id: u64) {
        for e in &mut self.elements {
            if ids.contains(&e.id) && !self.pinned.contains(&e.id) {
                e.type_id = type_id;
            }
        }
    }

    /// 분류별 가시성에서 끈 요소
    pub fn invisible(&self) -> HashSet<u64> {
        if self.hidden_categories.is_empty() {
            return HashSet::new();
        }
        self.elements.iter().filter(|e| self.hidden_categories.contains(&self.category_of(e))).map(|e| e.id).collect()
    }
}

/// 비트로 저장한 뷰별 가시성에서 이 분류를 껐는지
fn category_off(bits: u32, category: Category) -> bool {
    CATEGORIES.iter().position(|c| *c == category).is_some_and(|i| bits & (1 << i) != 0)
}

impl App {
    /// 분류 가시성을 임시 숨김 목록에 반영한다. 직접 숨긴 것은 건드리지 않는다.
    pub(crate) fn sync_visibility(&mut self) {
        let mut wanted = self.project.invisible();
        let view = self.view_key().and_then(|k| self.project.view_settings.get(&k)).copied().unwrap_or_default();
        let off = view.hidden;
        wanted.extend(self.project.hidden_by_phase(view.phase));
        if let Some(key) = self.view_key() {
            wanted.extend(self.project.hidden_by_filters(&key));
        }
        if off != 0 {
            wanted.extend(self.project.elements.iter().filter(|e| category_off(off, self.project.category_of(e))).map(|e| e.id));
        }
        for id in self.by_category.drain() {
            self.hidden.remove(&id);
        }
        self.by_category = wanted.into_iter().filter(|id| !self.hidden.contains(id)).collect();
        self.hidden.extend(self.by_category.iter().copied());
    }

    pub(crate) fn override_in_view(&mut self, value: Option<Option<[u8; 3]>>) {
        let Some(key) = self.view_key() else { return };
        let ids = self.selection.clone();
        if ids.is_empty() {
            return;
        }
        self.edit(|p| p.set_override(&key, &ids, value));
        // 색이 보이도록, 숨긴 객체가 남지 않도록 선택을 푼다.
        self.selection.clear();
    }

    /// 선택한 객체가 로드한 패밀리면 그 패밀리
    pub(crate) fn instance_family(&self) -> Option<crate::family::Family> {
        let e = self.project.element(*self.selection.first()?)?;
        let source = self.project.ty(e.type_id)?.source;
        self.project.families.iter().find(|f| f.id == source).map(|f| f.family.clone())
    }

    pub(crate) fn edit_instance_family(&mut self) {
        let Some(family) = self.instance_family() else {
            self.message = tr("Select a loaded family instance", "로드한 패밀리의 객체를 선택하십시오").into();
            return;
        };
        if self.editor.as_mut().is_none_or(crate::editor::Editor::confirm_discard) {
            self.editor = Some(crate::editor::Editor::edit(family));
            self.in_editor = true;
        }
    }

    /// 3D 뷰의 방향 버튼
    pub(crate) fn view_directions(&mut self, ui: &mut egui::Ui) {
        use std::f64::consts::FRAC_PI_2;
        let views = [
            (tr("Top", "위"), -FRAC_PI_2, 1.5),
            (tr("Front", "앞"), -FRAC_PI_2, 0.0),
            (tr("Right", "오른쪽"), 0.0, 0.0),
            (tr("Back", "뒤"), FRAC_PI_2, 0.0),
            (tr("Left", "왼쪽"), 2.0 * FRAC_PI_2, 0.0),
            (tr("Iso", "등각"), -2.2, 0.55),
        ];
        ui.menu_button(tr("Orient", "방향"), |ui| {
            for (name, yaw, pitch) in views {
                if ui.button(name).clicked() {
                    (self.cam3.yaw, self.cam3.pitch) = (yaw, pitch);
                    self.need_fit = true;
                    ui.close();
                }
            }
        });
    }

    pub(crate) fn select_instances(&mut self) {
        let found = self.project.all_instances(&self.selection);
        if found.is_empty() {
            self.message = tr("Select an element first", "먼저 요소를 선택하십시오").into();
        } else {
            self.message = trf!("{} selected", "{}개 선택", found.len());
            self.selection = found;
        }
    }

    /// 선택한 요소의 유형으로 같은 작성 도구를 켠다.
    pub(crate) fn create_similar(&mut self) {
        let Some(e) = self.selection.first().and_then(|id| self.project.element(*id)) else {
            self.message = tr("Select an element first", "먼저 요소를 선택하십시오").into();
            return;
        };
        let (category, type_id) = (self.project.category_of(e), e.type_id);
        let tool = match category {
            Category::Wall => Tool::Wall,
            Category::Door => Tool::Door,
            Category::Window => Tool::Window,
            Category::Floor => Tool::Floor,
            Category::Ceiling => Tool::Ceiling,
            Category::Roof => Tool::Roof,
            Category::Column => Tool::Column,
            Category::Beam => Tool::Beam,
            Category::Stair => Tool::Stair,
            Category::Railing => Tool::Railing,
            Category::Component => Tool::Component,
            Category::Pad => Tool::Pad,
        };
        if !matches!(self.view, ViewId::Plan(..)) {
            let level = self.project.levels[0].id;
            self.open_view(ViewId::Plan(level, 0));
        }
        self.set_tool(tool);
        self.chosen[category as usize] = type_id;
    }

    /// 우클릭 메뉴
    pub(crate) fn context_actions(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(220.0);
        let item = |ui: &mut egui::Ui, label: &str, key: &str| {
            let mut button = egui::Button::new(label);
            if !key.is_empty() {
                button = button.shortcut_text(key);
            }
            let clicked = ui.add(button).clicked();
            if clicked {
                ui.close();
            }
            clicked
        };
        let mut chosen = None;
        if let Some(tool) = self.last_tool {
            let name = tool.label().split(" (").next().unwrap_or_default();
            if item(ui, &trf!("Repeat {name}", "{name} 반복"), "Enter") {
                chosen = Some(Action::SetTool(tool));
            }
        }
        if !self.previous.is_empty() && item(ui, tr("Select Previous", "이전 선택"), "Ctrl+←") {
            self.selection = std::mem::take(&mut self.previous);
        }
        if !self.selection.is_empty() {
            ui.separator();
            if item(ui, tr("Create Similar", "유사 작성"), &shortcut_label("CS")) {
                chosen = Some(Action::CreateSimilar);
            }
            if item(ui, tr("Select All Instances", "모든 인스턴스 선택"), &shortcut_label("SA")) {
                chosen = Some(Action::SelectAll);
            }
            let wall = self
                .selection
                .first()
                .filter(|id| self.project.element(**id).is_some_and(|e| matches!(e.kind, Kind::Wall { .. })))
                .copied();
            if let Some(id) = wall {
                if item(ui, tr("Select Wall Chain", "연결된 벽 선택"), "") {
                    self.selection = self.project.wall_chain(id);
                }
            }
            let section = self.selection.first().filter(|id| self.project.sections.iter().any(|x| x.id == **id)).copied();
            if let Some(id) = section {
                if item(ui, tr("Go to View", "뷰로 이동"), "") {
                    chosen = Some(Action::OpenView(ViewId::Section(id)));
                }
            }
            if self.instance_family().is_some() && item(ui, tr("Edit Family", "패밀리 편집"), "") {
                chosen = Some(Action::EditInstanceFamily);
            }
            if item(ui, tr("Copy to Clipboard", "클립보드에 복사"), "Ctrl+C") {
                chosen = Some(Action::Copy);
            }
            if item(ui, tr("Hide Temporarily", "임시 숨기기"), &shortcut_label("HH")) {
                chosen = Some(Action::Hide);
            }
            if item(ui, tr("Hide in View", "뷰에서 숨기기"), &shortcut_label("EH")) {
                chosen = Some(Action::OverrideInView(Some(None)));
            }
            ui.menu_button(tr("Override Color in View", "뷰에서 색 지정"), |ui| {
                for (name, color) in [
                    (tr("Red", "빨강"), [225, 80, 70]),
                    (tr("Orange", "주황"), [235, 150, 40]),
                    (tr("Green", "초록"), [40, 170, 90]),
                    (tr("Blue", "파랑"), [50, 130, 230]),
                    (tr("Purple", "보라"), [160, 90, 210]),
                    (tr("Gray", "회색"), [125, 125, 132]),
                ] {
                    if ui.button(name).clicked() {
                        chosen = Some(Action::OverrideInView(Some(Some(color))));
                        ui.close();
                    }
                }
                if ui.button(tr("Reset", "원래대로")).clicked() {
                    chosen = Some(Action::OverrideInView(None));
                    ui.close();
                }
            });
            // 분류 명령은 객체에만 적용된다.
            if self.selection.iter().any(|id| self.project.element(*id).is_some()) {
                if item(ui, tr("Hide Category", "분류 숨기기"), &shortcut_label("HC")) {
                    chosen = Some(Action::HideCategory);
                }
                if item(ui, tr("Isolate Category", "분류 격리"), &shortcut_label("IC")) {
                    chosen = Some(Action::IsolateCategory);
                }
                if item(ui, tr("Hide Category in View", "뷰에서 분류 숨기기"), &shortcut_label("VH")) {
                    chosen = Some(Action::HideCategoryInView);
                }
            }
            if self.selection.iter().any(|id| self.revealed.contains(id))
                && item(ui, tr("Unhide Element", "선택 숨김 해제"), &shortcut_label("EU"))
            {
                chosen = Some(Action::UnhideElement);
            }
            if item(ui, tr("Delete", "삭제"), "Del") {
                chosen = Some(Action::Delete);
            }
        }
        ui.separator();
        if item(ui, tr("Visibility/Graphics", "가시성/그래픽"), &shortcut_label("VV")) {
            chosen = Some(Action::Visibility);
        }
        if item(ui, tr("Zoom Fit", "전체 보기"), &shortcut_label("ZF")) {
            chosen = Some(Action::Fit);
        }
        if let Some(action) = chosen {
            self.apply(action);
        }
    }

    pub(crate) fn visibility_window(&mut self, ctx: &egui::Context) {
        if !self.visibility_open {
            return;
        }
        let mut open = true;
        let mut off = self.project.hidden_categories.clone();
        let key = self.view_key();
        let old = key.as_ref().and_then(|k| self.project.view_settings.get(k)).copied().unwrap_or_default();
        let mut view = old;
        // 선 설정과 상세 수준은 평면 뷰에 적용한다.
        let plan = matches!(self.view, ViewId::Plan(..));
        // 선 두께는 모든 모델 뷰에 적용한다.
        let weighted = key.is_some();
        let old_graphics = key.as_ref().map(|k| self.project.graphics_of(k)).unwrap_or_default();
        let mut graphics = old_graphics.clone();
        let templates: Vec<String> = self.project.templates.iter().map(|t| t.name.clone()).collect();
        let linked = key.as_ref().and_then(|k| self.project.template_links.get(k)).cloned();
        let mut template = None;
        let mut filter_change = None;
        let sets: Vec<(u64, String)> = self.project.sets.iter().map(|s| (s.id, s.name.clone())).collect();
        let filters = key.as_ref().and_then(|k| self.project.view_filters.get(k)).cloned().unwrap_or_default();
        egui::Window::new(tr("Visibility/Graphics", "가시성/그래픽"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos([360.0, 120.0])
            .show(ctx, |ui| {
                egui::Grid::new("visibility").num_columns(if weighted { 5 } else { 4 }).show(ui, |ui| {
                    ui.label(tr("Category", "분류"));
                    ui.label(tr("All views", "모든 뷰"));
                    ui.label(tr("This view", "이 뷰"));
                    if key.is_some() {
                        ui.label(tr("Line color", "선 색상"));
                    }
                    if weighted {
                        ui.label(tr("Line weight", "선 두께"));
                    }
                    ui.end_row();
                    for (i, category) in CATEGORIES.into_iter().enumerate() {
                        ui.label(category.label());
                        let mut on = !off.contains(&category);
                        if ui.checkbox(&mut on, "").changed() {
                            if on {
                                off.retain(|c| *c != category);
                            } else {
                                off.push(category);
                            }
                        }
                        let mut here = view.hidden & (1 << i) == 0;
                        if ui.add_enabled(key.is_some(), egui::Checkbox::new(&mut here, "")).changed() {
                            view.hidden ^= 1 << i;
                        }
                        if key.is_some() {
                            let mut style = graphics.line(category);
                            ui.horizontal(|ui| {
                                let mut custom = style.color.is_some();
                                if ui.checkbox(&mut custom, tr("Custom", "지정")).changed() {
                                    style.color = custom.then_some([255, 159, 10]);
                                }
                                if let Some(color) = &mut style.color {
                                    ui.color_edit_button_srgb(color);
                                }
                            });
                            let mut weight = style.weight.unwrap_or(1.0);
                            if weighted && ui.add(egui::DragValue::new(&mut weight).range(0.5..=5.0).speed(0.05).prefix("×")).changed() {
                                style.weight = (weight != 1.0).then_some(weight);
                            }
                            graphics.set_line(style);
                        }
                        ui.end_row();
                    }
                });
                if plan {
                    ui.horizontal(|ui| {
                        ui.label(tr("Detail level", "상세 수준"));
                        ui.selectable_value(&mut graphics.detail, Detail::Coarse, tr("Coarse", "낮음"));
                        ui.selectable_value(&mut graphics.detail, Detail::Medium, tr("Medium", "중간"));
                        ui.selectable_value(&mut graphics.detail, Detail::Fine, tr("Fine", "높음"));
                    });
                }
                ui.separator();
                ui.label(tr("Filters (this view)", "필터 (이 뷰)"));
                if sets.is_empty() {
                    ui.weak(tr("Create a set in View > Sets first.", "먼저 뷰 > 세트에서 세트를 만드십시오."));
                }
                for (set, name) in &sets {
                    let old = filters.iter().find(|f| f.set == *set).copied();
                    let mut new = old;
                    ui.horizontal(|ui| {
                        ui.label(name);
                        let off = tr("Off", "끔");
                        let text = match old {
                            None => off,
                            Some(ViewFilter { color: Some(_), .. }) => tr("Color", "색"),
                            Some(_) => tr("Hide", "숨김"),
                        };
                        ui.add_enabled_ui(key.is_some(), |ui| {
                            egui::ComboBox::from_id_salt(("view filter", set)).selected_text(text).show_ui(ui, |ui| {
                                ui.selectable_value(&mut new, None, off);
                                let color = old.and_then(|f| f.color).unwrap_or([40, 160, 90]);
                                if ui.selectable_label(old.is_some_and(|f| f.color.is_some()), tr("Color", "색")).clicked() {
                                    new = Some(ViewFilter { set: *set, color: Some(color) });
                                }
                                ui.selectable_value(&mut new, Some(ViewFilter { set: *set, color: None }), tr("Hide", "숨김"));
                            });
                        });
                        if let Some(color) = new.as_mut().and_then(|f| f.color.as_mut()) {
                            ui.color_edit_button_srgb(color);
                        }
                    });
                    if new != old {
                        filter_change = Some((*set, new));
                    }
                }
                ui.separator();
                ui.label(tr("View templates", "뷰 템플릿"));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.template_name).desired_width(160.0).hint_text(tr("Name", "이름")));
                    let ready = key.is_some() && !self.template_name.trim().is_empty();
                    if ui.add_enabled(ready, egui::Button::new(tr("Save this view", "이 뷰 저장"))).clicked() {
                        template = Some(TemplateAction::Save(self.template_name.clone()));
                    }
                });
                for name in &templates {
                    ui.horizontal(|ui| {
                        if linked.as_ref() == Some(name) {
                            ui.label(format!("{name} ({})", tr("linked", "연결됨")));
                        } else {
                            ui.label(name);
                        }
                        if ui.add_enabled(key.is_some(), egui::Button::new(tr("Apply", "적용"))).clicked() {
                            template = Some(TemplateAction::Apply(name.clone()));
                        }
                        if ui.button(tr("Apply to all plans", "모든 평면에 적용")).clicked() {
                            template = Some(TemplateAction::AllPlans(name.clone()));
                        }
                        if ui.button(tr("Delete", "삭제")).clicked() {
                            template = Some(TemplateAction::Delete(name.clone()));
                        }
                    });
                }
            });
        if let (Some((set, filter)), Some(key)) = (filter_change, &key) {
            self.edit(|p| p.set_view_filter(key, set, filter));
        }
        if off != self.project.hidden_categories {
            self.edit(|p| p.hidden_categories = off);
        }
        if view != old {
            if let Some(key) = &key {
                self.edit(|p| {
                    p.template_links.remove(key);
                    p.view_settings.insert(key.clone(), view)
                });
            }
        }
        if graphics != old_graphics {
            if let Some(key) = &key {
                self.edit(|p| {
                    p.template_links.remove(key);
                    p.set_graphics(key, graphics)
                });
            }
        }
        if let Some(action) = template {
            self.edit(|p| match (action, &key) {
                (TemplateAction::Save(name), Some(key)) => p.save_template(key, &name),
                (TemplateAction::Apply(name), Some(key)) => p.apply_template(&name, key),
                (TemplateAction::AllPlans(name), _) => p.plan_keys().iter().for_each(|k| p.apply_template(&name, k)),
                (TemplateAction::Delete(name), _) => p.delete_template(&name),
                _ => {}
            });
        }
        self.visibility_open = open;
    }

    /// 선택한 바닥·천장의 경사, 커튼월의 칸 편집
    pub(crate) fn slope_and_panels(&mut self, ui: &mut egui::Ui, id: u64) {
        let Some(e) = self.project.element(id) else { return };
        if matches!(e.kind, Kind::Floor { .. }) {
            let gradient = self.project.slope_of(id);
            let mut percent = gradient.length() * 100.0;
            let mut degrees = if percent > 0.0 { gradient.to_angle().to_degrees() } else { 0.0 };
            let mut changed = false;
            ui.horizontal(|ui| {
                ui.label(tr("Slope", "경사"));
                changed |= ui.add(egui::DragValue::new(&mut percent).range(0.0..=100.0).speed(0.2).suffix("%")).changed();
                ui.label(tr("Uphill", "오르는 방향"));
                changed |= ui.add(egui::DragValue::new(&mut degrees).suffix("°")).changed();
            });
            if changed {
                // 경사가 0이면 방향을 잃으므로 아주 작은 값을 남긴다.
                let new = glam::DVec2::from_angle(degrees.to_radians()) * (percent / 100.0).max(2e-6);
                self.edit(|p| p.set_slope(id, new));
            }
        }
        if let Some((columns, rows)) = self.project.curtain_cells(id) {
            ui.label(tr("Panels (G glass, S solid, - empty)", "칸 (G 유리, S 솔리드, - 비움)"));
            let mut change = None;
            egui::ScrollArea::horizontal().show(ui, |ui| {
                egui::Grid::new("panels").spacing([2.0, 2.0]).show(ui, |ui| {
                    for row in (0..rows).rev() {
                        for column in 0..columns {
                            let kind = self.project.panel_of(id, column, row);
                            if ui.small_button(["G", "S", "-"][(kind as usize).min(2)]).clicked() {
                                change = Some((column, row, (kind + 1) % 3));
                            }
                        }
                        ui.end_row();
                    }
                });
            });
            if let Some((column, row, kind)) = change {
                self.edit(|p| p.set_panel(id, column, row, kind));
            }
            self.curtain_grid_lines(ui, id);
        }
    }

    /// 커튼월 그리드 선을 하나씩 옮기고 넣고 뺀다.
    fn curtain_grid_lines(&mut self, ui: &mut egui::Ui, id: u64) {
        let Some((columns, rows)) = self.project.curtain_lines(id) else { return };
        ui.collapsing(tr("Grid Lines", "그리드 선"), |ui| {
            for (vertical, lines, title) in [(true, &columns, tr("Vertical", "세로선")), (false, &rows, tr("Horizontal", "가로선"))] {
                ui.horizontal(|ui| {
                    ui.label(title);
                    if ui.small_button(tr("Add", "추가")).clicked() {
                        self.edit(|p| {
                            p.add_curtain_line(id, vertical);
                        });
                    }
                });
                for (index, line) in lines.iter().skip(1).take(lines.len() - 2).enumerate() {
                    ui.horizontal(|ui| {
                        let mut value = *line;
                        let field = crate::theme::length(&mut value).speed(10.0).update_while_editing(false);
                        if ui.add(field).changed() {
                            self.edit(|p| p.move_curtain_line(id, vertical, index, value));
                        }
                        if ui.small_button("×").clicked() {
                            self.edit(|p| p.remove_curtain_line(id, vertical, index));
                        }
                    });
                }
            }
            if ui.button(tr("Reset Grid", "그리드 초기화")).clicked() {
                self.edit(|p| p.reset_curtain_grid(id));
            }
        });
    }

    pub(crate) fn coordinates_window(&mut self, ctx: &egui::Context) {
        if !self.coordinates_open {
            return;
        }
        let mut open = true;
        let mut at = self.project.location;
        egui::Window::new(tr("Project Coordinates", "프로젝트 좌표"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos([360.0, 140.0])
            .show(ctx, |ui| {
                egui::Grid::new("coordinates").num_columns(2).show(ui, |ui| {
                    for (label, value) in [
                        (tr("East/West (mm)", "동서 (mm)"), &mut at.east),
                        (tr("North/South (mm)", "남북 (mm)"), &mut at.north),
                        (tr("Elevation (mm)", "표고 (mm)"), &mut at.elevation),
                    ] {
                        ui.label(label);
                        ui.add(egui::DragValue::new(value).speed(100.0));
                        ui.end_row();
                    }
                    ui.label(tr("Angle to True North", "진북 각도"));
                    ui.add(egui::DragValue::new(&mut at.angle).range(-360.0..=360.0).suffix("°"));
                    ui.end_row();
                });
                ui.label(tr("Applied to IFC export.", "IFC 내보내기에 적용됩니다."));
            });
        if at != self.project.location {
            self.edit(|p| p.location = at);
        }
        self.coordinates_open = open;
    }

    /// 여러 개를 골랐을 때의 분류별 필터
    pub(crate) fn selection_filter(&mut self, ui: &mut egui::Ui) {
        self.common_type(ui);
        ui.label(tr("Filter (uncheck to deselect)", "필터 (해제하면 선택에서 제외)"));
        let category = |id: u64| self.project.element(id).map(|e| self.project.category_of(e));
        let mut drop = None;
        for c in CATEGORIES.iter().map(|c| Some(*c)).chain([None]) {
            let count = self.selection.iter().filter(|id| category(**id) == c).count();
            if count > 0 {
                let mut on = true;
                let name = c.map_or(tr("Other", "기타"), |c| c.label());
                if ui.checkbox(&mut on, format!("{name}: {count}")).changed() {
                    drop = Some(c);
                }
            }
        }
        if let Some(c) = drop {
            let keep: Vec<u64> = self.selection.iter().copied().filter(|id| category(*id) != c).collect();
            self.previous = std::mem::replace(&mut self.selection, keep);
        }
    }

    /// 같은 분류만 골랐으면 유형을 한 번에 바꾼다.
    fn common_type(&mut self, ui: &mut egui::Ui) {
        let elements: Vec<_> = self.selection.iter().filter_map(|id| self.project.element(*id)).collect();
        let Some(first) = elements.first() else { return };
        let category = self.project.category_of(first);
        if elements.len() != self.selection.len() || elements.iter().any(|e| self.project.category_of(e) != category) {
            return;
        }
        let current = elements.iter().all(|e| e.type_id == first.type_id).then_some(first.type_id);
        let label = |t: &crate::model::FamilyType| format!("{} : {}", t.family, t.name);
        let mut chosen = None;
        egui::ComboBox::from_id_salt("common_type")
            .width(200.0)
            .selected_text(current.and_then(|id| self.project.ty(id)).map_or_else(|| tr("<varies>", "<다양함>").to_string(), label))
            .show_ui(ui, |ui| {
                for t in self.project.types_of(category) {
                    if ui.selectable_label(current == Some(t.id), label(t)).clicked() {
                        chosen = Some(t.id);
                    }
                }
            });
        if let Some(type_id) = chosen {
            let ids = self.selection.clone();
            self.edit(|p| p.set_types(&ids, type_id));
        }
    }

    /// 식별 데이터(마크, 주석)와 계산값
    pub(crate) fn identity_data(&mut self, ui: &mut egui::Ui, id: u64) {
        let mut remark = self.project.remarks.get(&id).cloned().unwrap_or_default();
        let before = remark.clone();
        ui.separator();
        ui.label(tr("Identity Data", "식별 데이터"));
        for (label, value) in [(tr("Mark", "마크"), &mut remark.mark), (tr("Comments", "주석"), &mut remark.comments)] {
            ui.horizontal(|ui| {
                ui.label(label);
                ui.text_edit_singleline(value);
            });
        }
        let volume: f64 = self.project.prisms().iter().filter(|p| p.owner == id).map(|p| p.volume()).sum();
        if volume > 0.0 {
            ui.label(trf!("Volume: {:.3} m³", "체적: {:.3} m³", volume / 1e9));
        }
        if remark != before {
            self.edit(|p| {
                if remark == Default::default() {
                    p.remarks.remove(&id);
                } else {
                    p.remarks.insert(id, remark);
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{LocationLine, WallTop};
    use glam::DVec2;

    #[test]
    fn instances_chain_and_category_visibility() {
        let mut p = Project::new();
        let (type_id, level) = (p.types[0].id, p.levels[0].id);
        let mut wall = |a: (f64, f64), b: (f64, f64)| {
            p.add(
                type_id,
                Kind::Wall {
                    a: DVec2::new(a.0, a.1),
                    b: DVec2::new(b.0, b.1),
                    location: LocationLine::Center,
                    base: level,
                    base_offset: 0.0,
                    top: WallTop::Unconnected(3000.0),
                    bulge: 0.0,
                },
            )
        };
        let first = wall((0.0, 0.0), (3000.0, 0.0));
        let second = wall((3000.0, 0.0), (3000.0, 2000.0));
        let apart = wall((9000.0, 0.0), (9000.0, 2000.0));
        assert_eq!(p.all_instances(&[first]), vec![first, second, apart]);
        assert_eq!(p.wall_chain(first), vec![first, second]);
        assert!(p.invisible().is_empty());
        p.hidden_categories.push(Category::Wall);
        assert_eq!(p.invisible().len(), 3);
    }

    #[test]
    fn several_elements_change_type_together() {
        let mut p = crate::sample_project();
        let walls: Vec<u64> = p.elements.iter().filter(|e| p.category_of(e) == Category::Wall).map(|e| e.id).collect();
        let other = p.types_of(Category::Wall).nth(1).unwrap().id;
        p.pinned.insert(walls[0]);
        p.set_types(&walls, other);
        assert_ne!(p.element(walls[0]).unwrap().type_id, other);
        assert!(walls[1..].iter().all(|w| p.element(*w).unwrap().type_id == other));
    }
}
