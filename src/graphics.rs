//! 뷰마다의 선 표시·상세 수준과 뷰 템플릿 (화면 코드와 분리한 데이터).

use crate::model::*;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Default)]
pub enum Detail {
    /// 벽의 층 경계를 그리지 않는다.
    Coarse,
    /// 구조층의 경계만 그린다.
    Medium,
    #[default]
    Fine,
}

/// 분류의 선 색상(RGB)과 두께 배율. None은 기본값.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct LineStyle {
    pub category: Category,
    #[serde(default)]
    pub color: Option<[u8; 3]>,
    #[serde(default)]
    pub weight: Option<f32>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct Graphics {
    pub detail: Detail,
    pub lines: Vec<LineStyle>,
}

impl Graphics {
    pub fn line(&self, category: Category) -> LineStyle {
        self.lines.iter().find(|l| l.category == category).copied().unwrap_or(LineStyle { category, color: None, weight: None })
    }

    /// 기본값만 남으면 항목을 지운다.
    pub fn set_line(&mut self, style: LineStyle) {
        self.lines.retain(|l| l.category != style.category);
        if style.color.is_some() || style.weight.is_some() {
            self.lines.push(style);
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct ViewTemplate {
    pub name: String,
    #[serde(default)]
    pub settings: ViewSettings,
    #[serde(default)]
    pub graphics: Graphics,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<ViewFilter>,
}

/// 뷰 필터: 선택 세트(검색 세트)에 맞는 객체를 이 뷰에서 칠하거나 숨긴다.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct ViewFilter {
    pub set: u64,
    /// None이면 숨김
    pub color: Option<[u8; 3]>,
}

impl Project {
    fn filtered(&self, key: &str) -> impl Iterator<Item = (Vec<u64>, Option<[u8; 3]>)> + '_ {
        self.view_filters
            .get(key)
            .into_iter()
            .flatten()
            .filter_map(|f| self.sets.iter().find(|s| s.id == f.set).map(|s| (crate::sets::members(self, s), f.color)))
    }

    /// 필터가 숨기는 객체
    pub fn hidden_by_filters(&self, key: &str) -> Vec<u64> {
        let own = self.view_overrides.get(key).into_iter().flatten().filter(|o| o.1.is_none()).map(|o| *o.0);
        self.filtered(key).filter(|f| f.1.is_none()).flat_map(|f| f.0).chain(own).collect()
    }

    /// 이 뷰에서 객체를 따로 지정한다. Some(Some(색)), Some(None)=숨김, None=원래대로
    pub fn set_override(&mut self, key: &str, ids: &[u64], value: Option<Option<[u8; 3]>>) {
        let list = self.view_overrides.entry(key.to_string()).or_default();
        for id in ids {
            match value {
                Some(v) => list.insert(*id, v),
                None => list.remove(id),
            };
        }
        if list.is_empty() {
            self.view_overrides.remove(key);
        }
    }

    /// 필터가 칠하는 객체. 여러 필터에 걸리면 먼저 만든 세트의 색
    pub fn filter_colors(&self, key: &str) -> std::collections::HashMap<u64, [u8; 3]> {
        let mut out = std::collections::HashMap::new();
        for (ids, color) in self.filtered(key) {
            if let Some(color) = color {
                for id in ids {
                    out.entry(id).or_insert(color);
                }
            }
        }
        // 객체별 지정이 필터보다 우선한다.
        out.extend(self.view_overrides.get(key).into_iter().flatten().filter_map(|(id, c)| c.map(|c| (*id, c))));
        out
    }

    pub fn set_view_filter(&mut self, key: &str, set: u64, filter: Option<ViewFilter>) {
        let list = self.view_filters.entry(key.to_string()).or_default();
        list.retain(|f| f.set != set);
        list.extend(filter);
        // 색이 겹칠 때의 순서를 세트 번호로 고정한다.
        list.sort_by_key(|f| f.set);
        if list.is_empty() {
            self.view_filters.remove(key);
        }
    }

    pub fn graphics_of(&self, key: &str) -> Graphics {
        self.graphics.get(key).cloned().unwrap_or_default()
    }

    pub fn set_graphics(&mut self, key: &str, graphics: Graphics) {
        if graphics == Graphics::default() {
            self.graphics.remove(key);
        } else {
            self.graphics.insert(key.to_string(), graphics);
        }
    }

    /// 뷰의 현재 설정을 템플릿으로 저장한다. 같은 이름은 덮어쓴다. 단면 상자는 담지 않는다.
    pub fn save_template(&mut self, key: &str, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let mut settings = self.view_settings.get(key).copied().unwrap_or_default();
        settings.section_box = None;
        let filters = self.view_filters.get(key).cloned().unwrap_or_default();
        let template = ViewTemplate { name: name.to_string(), settings, graphics: self.graphics_of(key), filters };
        match self.templates.iter_mut().find(|t| t.name == name) {
            Some(old) => *old = template,
            None => self.templates.push(template),
        }
        // 이 뷰와, 같은 템플릿에 연결된 뷰를 새 값으로 맞춘다.
        self.template_links.insert(key.to_string(), name.to_string());
        let linked: Vec<String> = self.template_links.iter().filter(|l| l.1 == name).map(|l| l.0.clone()).collect();
        for key in linked {
            self.apply_template(name, &key);
        }
    }

    pub fn delete_template(&mut self, name: &str) {
        self.templates.retain(|t| t.name != name);
        self.template_links.retain(|_, n| n != name);
    }

    /// 템플릿 값을 뷰에 적용하고 연결한다. 뷰에서 직접 바꾸면 연결이 풀린다.
    pub fn apply_template(&mut self, name: &str, key: &str) {
        let Some(t) = self.templates.iter().find(|t| t.name == name).cloned() else { return };
        let mut settings = t.settings;
        settings.section_box = self.view_settings.get(key).and_then(|s| s.section_box);
        self.view_settings.insert(key.to_string(), settings);
        self.set_graphics(key, t.graphics);
        match t.filters.is_empty() {
            true => drop(self.view_filters.remove(key)),
            false => drop(self.view_filters.insert(key.to_string(), t.filters)),
        }
        self.template_links.insert(key.to_string(), t.name);
    }

    pub fn plan_keys(&self) -> Vec<String> {
        let base = self.levels.iter().map(|l| format!("plan{}-0", l.id));
        base.chain(self.plan_views.iter().filter(|v| v.id != 0).map(|v| format!("plan{}-{}", v.level, v.id))).collect()
    }

    /// 뷰에서 보이지 않는 요소인지 (모든 뷰 또는 이 뷰에서 끈 분류)
    pub fn hidden_in(&self, key: &str, element: &Element) -> bool {
        let category = self.category_of(element);
        let bits = self.view_settings.get(key).map_or(0, |v| v.hidden);
        self.hidden_categories.contains(&category)
            || crate::commands::CATEGORIES.iter().position(|c| *c == category).is_some_and(|i| bits & (1 << i) != 0)
    }

    /// 직접 만든 유형의 이름을 바꾼다. 불러온 패밀리의 유형은 다시 불러올 때 이름으로 찾으므로 바꾸지 않는다.
    pub fn rename_type(&mut self, id: u64, name: &str) -> bool {
        let name = name.trim();
        let Some(t) = self.ty(id) else { return false };
        let taken = self.types.iter().any(|o| o.id != id && o.family == t.family && o.category == t.category && o.name == name);
        if name.is_empty() || t.source != 0 || taken {
            return false;
        }
        if let Some(t) = self.types.iter_mut().find(|t| t.id == id) {
            t.name = name.to_string();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_copy_view_display_and_survive_saving() {
        let mut p = Project::new();
        let mut g = Graphics { detail: Detail::Coarse, lines: vec![] };
        g.set_line(LineStyle { category: Category::Wall, color: Some([255, 0, 0]), weight: Some(2.0) });
        p.set_graphics("plan1-0", g.clone());
        p.view_settings.insert("plan1-0".into(), ViewSettings { hidden: 1 << 2, ..Default::default() });
        p.save_template("plan1-0", " Walls ");
        p.apply_template("Walls", "plan9-0");
        assert_eq!(p.graphics_of("plan9-0"), g);
        assert_eq!(p.view_settings["plan9-0"].hidden, 1 << 2);
        let json = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<Project>(&json).unwrap(), p);
        // 템플릿을 다시 저장하면 연결된 뷰도 바뀐다.
        p.set_graphics("plan1-0", Graphics::default());
        p.save_template("plan1-0", "Walls");
        assert_eq!(p.graphics_of("plan9-0"), Graphics::default());
        p.delete_template("Walls");
        assert!(p.template_links.is_empty());
        g.set_line(LineStyle { category: Category::Wall, color: None, weight: None });
        assert!(g.lines.is_empty());
    }

    #[test]
    fn types_are_renamed_without_duplicates() {
        let mut p = Project::new();
        let (id, other) = {
            let walls: Vec<&FamilyType> = p.types_of(Category::Wall).filter(|t| t.family == p.types[0].family).collect();
            (walls[0].id, walls.get(1).map(|t| t.name.clone()))
        };
        assert!(p.rename_type(id, "My wall"));
        assert!(!p.rename_type(id, "  "));
        if let Some(other) = other {
            assert!(!p.rename_type(id, &other));
        }
    }

    #[test]
    fn medium_detail_draws_only_structure_boundaries() {
        let mut p = Project::new();
        let mut t = p.types.remove(0);
        t.layers = [3u8, 1, 0, 2, 3].map(|function| Layer { function, thickness: 20.0 }).to_vec();
        assert_eq!(t.detail_lines(Detail::Coarse), Vec::<f64>::new());
        assert_eq!(t.detail_lines(Detail::Medium), vec![0.4, 0.6]);
        assert_eq!(t.detail_lines(Detail::Fine).len(), 4);
    }

    #[test]
    fn view_filters_color_and_hide_set_members() {
        let mut p = crate::link::tests::walls(2);
        let ids: Vec<u64> = p.elements.iter().map(|e| e.id).collect();
        for (i, item) in [ids[..1].to_vec(), ids.clone()].into_iter().enumerate() {
            let id = p.take_id();
            p.sets.push(crate::sets::SelectionSet { id, name: format!("s{i}"), content: crate::sets::Content::Items(item) });
        }
        let (a, b) = (p.sets[0].id, p.sets[1].id);
        p.set_view_filter("3d", b, Some(ViewFilter { set: b, color: Some([0, 0, 255]) }));
        p.set_view_filter("3d", a, Some(ViewFilter { set: a, color: Some([255, 0, 0]) }));
        let colors = p.filter_colors("3d");
        assert_eq!((colors[&ids[0]], colors[&ids[1]]), ([255, 0, 0], [0, 0, 255]));
        p.set_view_filter("3d", a, Some(ViewFilter { set: a, color: None }));
        assert_eq!(p.hidden_by_filters("3d"), vec![ids[0]]);
        assert!(p.filter_colors("plan1-0").is_empty());
        p.save_template("3d", "F");
        p.apply_template("F", "plan9-0");
        assert_eq!(p.view_filters["plan9-0"], p.view_filters["3d"]);
        p.view_filters.remove("plan9-0");
        p.set_override("3d", &ids[1..], Some(Some([9, 9, 9])));
        assert_eq!(p.filter_colors("3d")[&ids[1]], [9, 9, 9]);
        p.set_override("3d", &ids[1..], Some(None));
        assert!(p.hidden_by_filters("3d").contains(&ids[1]));
        p.set_override("3d", &ids[1..], None);
        assert!(p.view_overrides.is_empty());
        p.set_view_filter("3d", a, None);
        p.set_view_filter("3d", b, None);
        assert!(p.view_filters.is_empty());
    }
}
