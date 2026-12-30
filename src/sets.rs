//! 선택 세트와 검색 세트 (Navisworks의 Sets).

use crate::App;
use crate::i18n::{tr, trf};
use crate::model::{Element, Kind, Project};
use eframe::egui;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum Field {
    Category,
    Family,
    Type,
    Level,
    Mark,
    Comments,
}

const FIELDS: [Field; 6] = [Field::Category, Field::Family, Field::Type, Field::Level, Field::Mark, Field::Comments];

impl Field {
    fn label(self) -> &'static str {
        match self {
            Field::Category => tr("Category", "분류"),
            Field::Family => tr("Family", "패밀리"),
            Field::Type => tr("Type", "유형"),
            Field::Level => tr("Level", "레벨"),
            Field::Mark => tr("Mark", "마크"),
            Field::Comments => tr("Comments", "주석"),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum Operator {
    Contains,
    Equals,
    NotContains,
}

impl Operator {
    fn label(self) -> &'static str {
        match self {
            Operator::Contains => tr("contains", "포함"),
            Operator::Equals => tr("equals", "일치"),
            Operator::NotContains => tr("does not contain", "포함하지 않음"),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Condition {
    pub field: Field,
    pub operator: Operator,
    pub value: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum Content {
    /// 직접 고른 객체
    Items(Vec<u64>),
    /// 모든 조건에 맞는 객체. 모델이 바뀌면 결과도 바뀐다.
    Search(Vec<Condition>),
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct SelectionSet {
    pub id: u64,
    pub name: String,
    pub content: Content,
}

/// 객체가 속한 레벨. 문·창은 호스트 벽의 레벨.
fn level_of(p: &Project, e: &Element) -> Option<u64> {
    match &e.kind {
        Kind::Wall { base, .. } => Some(*base),
        Kind::Opening { host, .. } => match p.element(*host)?.kind {
            Kind::Wall { base, .. } => Some(base),
            _ => None,
        },
        Kind::Floor { level, .. }
        | Kind::Roof { level, .. }
        | Kind::Pad { level, .. }
        | Kind::Component { level, .. }
        | Kind::Column { level, .. }
        | Kind::Beam { level, .. }
        | Kind::Stair { level, .. }
        | Kind::Railing { level, .. } => Some(*level),
    }
}

fn value_of(p: &Project, e: &Element, field: Field) -> String {
    let ty = p.ty(e.type_id);
    let remark = p.remarks.get(&e.id);
    match field {
        Field::Category => p.category_of(e).label().to_string(),
        Field::Family => ty.map_or_else(String::new, |t| t.family.clone()),
        Field::Type => ty.map_or_else(String::new, |t| t.name.clone()),
        Field::Level => level_of(p, e).and_then(|id| p.levels.iter().find(|l| l.id == id)).map_or_else(String::new, |l| l.name.clone()),
        Field::Mark => remark.map_or_else(String::new, |r| r.mark.clone()),
        Field::Comments => remark.map_or_else(String::new, |r| r.comments.clone()),
    }
}

/// 세트에 지금 들어 있는 객체. 영문 대소문자는 구분하지 않는다.
pub fn members(p: &Project, set: &SelectionSet) -> Vec<u64> {
    let matches = |e: &Element, c: &Condition| {
        let (have, want) = (value_of(p, e, c.field).to_lowercase(), c.value.to_lowercase());
        match c.operator {
            // 값을 아직 적지 않은 조건은 아무것도 고르지 않는다. 일치는 빈 값(마크 없음 등)도 찾는다.
            Operator::Contains => !want.is_empty() && have.contains(&want),
            Operator::Equals => have == want,
            Operator::NotContains => !want.is_empty() && !have.contains(&want),
        }
    };
    p.elements
        .iter()
        .filter(|e| match &set.content {
            Content::Items(ids) => ids.contains(&e.id),
            // 조건이 없는 검색은 아무것도 고르지 않는다.
            Content::Search(conditions) => !conditions.is_empty() && conditions.iter().all(|c| matches(e, c)),
        })
        .map(|e| e.id)
        .collect()
}

#[derive(Default)]
pub struct Panel {
    pub open: bool,
    current: Option<u64>,
}

impl App {
    pub(crate) fn sets_window(&mut self, ctx: &egui::Context) {
        if !self.sets.open {
            return;
        }
        let mut open = true;
        egui::Window::new(tr("Sets", "세트"))
            .open(&mut open)
            .default_pos([ctx.content_rect().right() - 440.0, 150.0])
            .default_width(400.0)
            .show(ctx, |ui| self.sets_contents(ui));
        self.sets.open = open;
    }

    fn sets_contents(&mut self, ui: &mut egui::Ui) {
        let mut list = self.project.sets.clone();
        let mut select = None;
        let next = list.iter().map(|s| s.id).max().unwrap_or(0) + 1;
        let name = |list: &[SelectionSet]| {
            (1..).map(|n| trf!("Set {n}", "세트 {n}")).find(|n| list.iter().all(|s| s.name != *n)).unwrap_or_default()
        };
        ui.horizontal(|ui| {
            let save = egui::Button::new(tr("Save Selection", "선택 저장"));
            if ui.add_enabled(!self.selection.is_empty(), save).clicked() {
                list.push(SelectionSet { id: next, name: name(&list), content: Content::Items(self.selection.clone()) });
                self.sets.current = Some(next);
            }
            if ui.button(tr("New Search", "새 검색")).clicked() {
                let first = Condition { field: Field::Category, operator: Operator::Contains, value: String::new() };
                list.push(SelectionSet { id: next, name: name(&list), content: Content::Search(vec![first]) });
                self.sets.current = Some(next);
            }
        });
        egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
            for set in &list {
                let count = members(&self.project, set).len();
                let kind = if matches!(set.content, Content::Search(_)) { tr("search", "검색") } else { tr("selection", "선택") };
                let label = format!("{}  ({kind}, {count})", set.name);
                if ui.selectable_label(self.sets.current == Some(set.id), label).clicked() {
                    self.sets.current = Some(set.id);
                    select = Some(set.id);
                }
            }
        });
        let index = list.iter().position(|s| Some(s.id) == self.sets.current);
        if let Some(i) = index {
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(tr("Name", "이름"));
                ui.text_edit_singleline(&mut list[i].name);
            });
            match &mut list[i].content {
                Content::Search(conditions) => {
                    let mut remove = None;
                    for (k, c) in conditions.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt(("set field", k)).width(90.0).selected_text(c.field.label()).show_ui(ui, |ui| {
                                for f in FIELDS {
                                    ui.selectable_value(&mut c.field, f, f.label());
                                }
                            });
                            egui::ComboBox::from_id_salt(("set operator", k)).width(90.0).selected_text(c.operator.label()).show_ui(
                                ui,
                                |ui| {
                                    for o in [Operator::Contains, Operator::Equals, Operator::NotContains] {
                                        ui.selectable_value(&mut c.operator, o, o.label());
                                    }
                                },
                            );
                            ui.add(egui::TextEdit::singleline(&mut c.value).desired_width(110.0));
                            if ui.small_button("×").clicked() {
                                remove = Some(k);
                            }
                        });
                    }
                    if let Some(k) = remove {
                        conditions.remove(k);
                    }
                    if ui.button(tr("Add Condition", "조건 추가")).clicked() {
                        conditions.push(Condition { field: Field::Type, operator: Operator::Contains, value: String::new() });
                    }
                }
                Content::Items(ids) => {
                    let update = egui::Button::new(tr("Replace with Selection", "현재 선택으로 바꾸기"));
                    if ui.add_enabled(!self.selection.is_empty(), update).clicked() {
                        ids.clone_from(&self.selection);
                    }
                }
            }
            ui.horizontal(|ui| {
                if ui.button(tr("Select", "선택")).clicked() {
                    select = Some(list[i].id);
                }
                if ui.button(tr("Delete Set", "세트 삭제")).clicked() {
                    list.remove(i);
                    self.sets.current = None;
                }
            });
        }
        if list != self.project.sets {
            self.edit(|p| p.sets = list);
        }
        if let Some(set) = select.and_then(|id| self.project.sets.iter().find(|s| s.id == id)) {
            self.selection = members(&self.project, set);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Category;

    #[test]
    fn search_sets_follow_the_model() {
        let mut p = crate::sample_project();
        let walls = p.elements.iter().filter(|e| p.category_of(e) == Category::Wall).count();
        let condition = |field, operator, value: &str| Condition { field, operator, value: value.into() };
        let mut set = SelectionSet {
            id: 1,
            name: "w".into(),
            content: Content::Search(vec![condition(Field::Category, Operator::Equals, Category::Wall.label())]),
        };
        assert_eq!(members(&p, &set).len(), walls);
        let first = members(&p, &set)[0];
        p.remarks.entry(first).or_default().mark = "A-01".into();
        if let Content::Search(c) = &mut set.content {
            c.push(condition(Field::Mark, Operator::Contains, "a-0"));
        }
        assert_eq!(members(&p, &set), vec![first]);
        set.content = Content::Search(vec![]);
        assert!(members(&p, &set).is_empty());
        set.content = Content::Items(vec![first, 999_999]);
        assert_eq!(members(&p, &set), vec![first]);
    }
}
