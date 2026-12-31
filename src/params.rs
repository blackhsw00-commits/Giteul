//! 프로젝트 매개변수와 객체의 문자 값. 패밀리 매개변수와 달리 분류 전체의 객체에 붙는다.

use crate::family::ParamKind;
use crate::i18n::{tr, trf};
use crate::model::{Category, Project};
use crate::schedule::Table;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct ProjectParam {
    pub name: String,
    pub kind: ParamKind,
    /// 비어 있으면 모든 분류
    pub categories: Vec<Category>,
}

impl ProjectParam {
    pub fn applies(&self, category: Category) -> bool {
        self.categories.is_empty() || self.categories.contains(&category)
    }
}

/// 값이 종류에 맞는지 확인하고 저장할 문자열로 정리한다.
fn clean(kind: ParamKind, value: &str) -> Result<String, String> {
    let value = value.trim();
    let bad = || trf!("'{value}' is not a valid {} value", "'{value}'은(는) {} 값이 아닙니다", kind.label());
    if value.is_empty() || kind.is_text() {
        return Ok(value.to_string());
    }
    match kind {
        ParamKind::Boolean => match value {
            "0" | "1" => Ok(value.to_string()),
            _ => Err(bad()),
        },
        ParamKind::Integer => value.parse::<i64>().map(|v| v.to_string()).map_err(|_| bad()),
        ParamKind::Material => Ok(value.to_string()),
        _ => value.parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| v.to_string()).ok_or_else(bad),
    }
}

impl Project {
    pub fn add_project_param(&mut self, name: &str, kind: ParamKind, categories: Vec<Category>) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.len() > 100 || self.project_params.iter().any(|p| p.name == name) {
            return Err(tr("Invalid or duplicate parameter name", "잘못되었거나 중복된 파라미터 이름입니다").into());
        }
        self.project_params.push(ProjectParam { name: name.into(), kind, categories });
        Ok(())
    }

    pub fn remove_project_param(&mut self, name: &str) {
        self.project_params.retain(|p| p.name != name);
        for values in self.instance_texts.values_mut() {
            values.remove(name);
        }
        self.instance_texts.retain(|_, v| !v.is_empty());
    }

    /// 객체의 문자 값 (프로젝트 매개변수 또는 패밀리의 객체별 문자 매개변수). 빈 값은 지운다.
    pub fn set_text(&mut self, id: u64, name: &str, value: &str) -> Result<(), String> {
        let error = || tr("This element has no editable parameter", "바꿀 수 있는 매개변수가 없는 객체입니다").to_string();
        let element = self.element(id).filter(|_| !self.pinned.contains(&id)).ok_or_else(error)?;
        let category = self.category_of(element);
        let family = self
            .ty(element.type_id)
            .and_then(|t| self.families.iter().find(|f| f.id == t.source))
            .and_then(|f| f.family.params.iter().find(|p| p.name == name && p.kind.is_text() && f.family.is_instance(name)));
        let kind = match family {
            Some(p) => p.kind,
            None => self.project_params.iter().find(|p| p.name == name && p.applies(category)).map(|p| p.kind).ok_or_else(error)?,
        };
        let value = clean(kind, value)?;
        let values = self.instance_texts.entry(id).or_default();
        if value.is_empty() {
            values.remove(name);
        } else {
            values.insert(name.to_string(), value);
        }
        if values.is_empty() {
            self.instance_texts.remove(&id);
        }
        Ok(())
    }

    pub fn text_value(&self, id: u64, name: &str) -> Option<&str> {
        self.instance_texts.get(&id).and_then(|v| v.get(name)).map(String::as_str)
    }

    /// 객체의 패밀리 매개변수를 화면 값으로 (이름, 값)
    pub fn family_values(&self, id: u64) -> Vec<(String, String)> {
        let Some(t) = self.element(id).and_then(|e| self.ty(e.type_id)) else { return vec![] };
        let Some(family) = self.families.iter().find(|f| f.id == t.source).map(|f| &f.family) else { return vec![] };
        let def = family.types.iter().find(|d| d.name == t.name);
        let own = self.instance_values.get(&id).map(|v| family.with_instance(def, v));
        let def_now = own.as_ref().or(def);
        let values = family.values(def_now).unwrap_or_default();
        family
            .params
            .iter()
            .map(|p| {
                let v = values.get(&p.name).copied().unwrap_or(p.value);
                let text = match p.kind {
                    k if k.is_text() => self.text_value(id, &p.name).map_or_else(|| family.text_of(def, &p.name), str::to_string),
                    ParamKind::Boolean => if v != 0.0 { tr("Yes", "예") } else { tr("No", "아니오") }.to_string(),
                    ParamKind::Material => crate::family::Material::ALL.get(v as usize).map_or("", |m| m.label()).to_string(),
                    k => {
                        let shown = v / k.scale();
                        if (shown - shown.round()).abs() < 1e-6 { format!("{shown:.0}") } else { format!("{shown:.2}") }
                    }
                };
                (p.name.clone(), text)
            })
            .collect()
    }
}

/// 일람표 끝에 패밀리 매개변수와 프로젝트 매개변수 열을 붙인다.
pub fn extend_schedule(p: &Project, category: Category, table: &mut Table) {
    let family: Vec<Vec<(String, String)>> = table
        .rows
        .iter()
        .enumerate()
        .map(|(i, (id, _))| {
            // 같은 객체의 두 번째 행은 공유 구성요소이므로 상위 값을 반복하지 않는다.
            if table.rows[..i].iter().any(|r| r.0 == *id) { vec![] } else { p.family_values(*id) }
        })
        .collect();
    let mut names: Vec<String> = Vec::new();
    for (name, _) in family.iter().flatten() {
        if !names.contains(name) && !table.headers.iter().any(|h| h == name) {
            names.push(name.clone());
        }
    }
    let project: Vec<&ProjectParam> = p.project_params.iter().filter(|x| x.applies(category)).collect();
    for name in &names {
        table.headers.push(name.clone());
        table.total.push(String::new());
    }
    for x in &project {
        table.headers.push(x.name.clone());
        table.total.push(String::new());
    }
    for (row, values) in table.rows.iter_mut().zip(family) {
        for name in &names {
            row.1.push(values.iter().find(|v| v.0 == *name).map(|v| v.1.clone()).unwrap_or_default());
        }
        for x in &project {
            row.1.push(p.text_value(row.0, &x.name).unwrap_or_default().to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::family::{Family, FamilyCategory, Param};
    use crate::model::Kind;
    use glam::DVec2;

    #[test]
    fn typed_parameters_schedules_and_export() {
        let mut f = Family::template(FamilyCategory::Furniture);
        f.params.push(Param { name: "Note".into(), kind: ParamKind::Text, instance: true, text: "Std".into(), ..Default::default() });
        f.params.push(Param { name: "Open".into(), kind: ParamKind::Boolean, value: 1.0, instance: true, ..Default::default() });
        f.params.push(Param { name: "Finish".into(), kind: ParamKind::Material, value: 2.0, ..Default::default() });
        f.solids[0].material_param = "Finish".into();
        f.ensure_type_ids();
        let mut p = Project::new();
        let t = p.load_family(&f).unwrap();
        let level = p.levels[0].id;
        let a = p.add(t, Kind::Component { level, offset: 0.0, position: DVec2::ZERO, angle: 0.0 });
        let b = p.add(t, Kind::Component { level, offset: 0.0, position: DVec2::new(3000.0, 0.0), angle: 0.0 });
        assert_eq!(p.prisms()[0].material, Some(crate::family::Material::ALL[2]));
        p.set_text(a, "Note", "Special").unwrap();
        assert!(p.set_text(a, "Missing", "x").is_err());
        p.add_project_param("Cost", ParamKind::Number, vec![Category::Component]).unwrap();
        assert!(p.add_project_param("Cost", ParamKind::Text, vec![]).is_err());
        assert!(p.set_text(a, "Cost", "abc").is_err());
        p.set_text(a, "Cost", "1200.50").unwrap();
        let table = crate::schedule::schedule(&p, Category::Component);
        let cell = |id: u64, name: &str| {
            let i = table.headers.iter().position(|h| h == name).unwrap();
            table.rows.iter().find(|r| r.0 == id).unwrap().1[i].clone()
        };
        assert_eq!((cell(a, "Note"), cell(b, "Note"), cell(a, "Cost")), ("Special".into(), "Std".into(), "1200.5".into()));
        assert!(table.rows.iter().all(|r| r.1.len() == table.headers.len()) && table.total.len() == table.headers.len());
        let ifc = crate::ifc::export(&p);
        assert!(ifc.contains("'Special'") && ifc.contains("'Cost'"));
        // 이름을 바꿔 다시 불러와도 객체 값이 따라간다.
        f.rename_param("Note", "Memo").unwrap();
        p.load_family(&f).unwrap();
        assert_eq!(p.text_value(a, "Memo"), Some("Special"));
        let saved: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(saved, p);
        p.remove_project_param("Cost");
        assert_eq!(p.text_value(a, "Cost"), None);
        p.delete(&[a, b]);
        assert!(p.instance_texts.is_empty());
    }

    #[test]
    fn ranges_read_only_and_units_are_enforced() {
        let mut f = Family::template(FamilyCategory::Furniture);
        f.params[0].instance = true;
        f.params[0].max = Some(5000.0);
        f.params[1].instance = true;
        f.params[1].read_only = true;
        f.ensure_type_ids();
        let mut p = Project::new();
        let t = p.load_family(&f).unwrap();
        let level = p.levels[0].id;
        let id = p.add(t, Kind::Component { level, offset: 0.0, position: DVec2::ZERO, angle: 0.0 });
        let width = f.params[0].name.clone();
        assert!(p.set_instance_value(id, &width, Some(9000.0)).is_err());
        assert!(p.set_instance_value(id, &width, Some(900.0)).is_ok());
        assert!(p.set_instance_value(id, &f.params[1].name.clone(), Some(900.0)).is_err());
        f.params.push(Param { name: "Bad".into(), formula: "Width*Depth + Height".into(), ..Default::default() });
        assert!(f.validate().unwrap_err().contains("Bad"));
    }
}
