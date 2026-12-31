//! 중첩 패밀리와 공유 패밀리.
//! 하위 패밀리의 정의는 상위 파일 안에 함께 저장해 파일 경로에 의존하지 않는다.
//! 배치는 위치·회전 수식, 유형, 매개변수 연결을 가진다. 공유로 지정한 배치는 프로젝트에서 따로 식별한다.

use crate::family::{Family, TypeDef, evaluate};
use crate::i18n::{tr, trf};
use crate::model::Project;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// 중첩을 허용하는 최대 깊이
pub const MAX_DEPTH: usize = 6;
/// 한 패밀리에 펼쳐지는 하위 구성요소의 한도
pub const MAX_PARTS: usize = 2000;

/// 상위 패밀리에 놓은 하위 패밀리 하나
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct Nested {
    pub id: u64,
    pub name: String,
    /// children의 uid
    pub child: String,
    pub type_name: String,
    /// 상위 원점에서의 위치 수식 (mm)
    pub x: String,
    pub y: String,
    pub z: String,
    /// 세로축 회전 수식 (도)
    pub angle: String,
    /// (하위 매개변수, 상위 수식)
    pub links: Vec<(String, String)>,
    pub shared: bool,
    /// 0이면 숨기는 수식. 비어 있으면 항상 보인다.
    pub visible: String,
}

/// 객체의 하위 구성요소에 따로 지정한 유형과 값
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct PartValue {
    pub type_name: String,
    pub values: BTreeMap<String, f64>,
    /// 상위 패밀리 좌표에서 옮긴 거리 (mm). 상위 객체는 움직이지 않는다.
    #[serde(skip_serializing_if = "is_zero_offset")]
    pub offset: [f64; 3],
    /// 추가 회전 (도)
    #[serde(skip_serializing_if = "is_zero")]
    pub turn: f64,
    /// 잠근 구성요소는 옮기거나 복사·삭제할 수 없다.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// 화면에서만 숨긴다. 일람표와 내보내기에는 남는다.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// 이 객체에서 삭제한 구성요소
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub removed: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mirrored: bool,
}

fn is_zero_offset(v: &[f64; 3]) -> bool {
    *v == [0.0; 3]
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// 3D에서 객체를 다시 눌렀을 때 고를 하위 구성요소. current는 고른 경로, hit은 누른 형상의 경로.
/// 한 번에 한 단계씩 내려가고, 다른 가지를 누르면 같은 단계의 구성요소를 고른다. 상위 형상이면 None.
pub fn drill(current: Option<&str>, hit: Option<&str>) -> Option<String> {
    let hit: Vec<&str> = hit?.split('/').collect();
    let depth = match current {
        None => 1,
        Some(c) => {
            let c: Vec<&str> = c.split('/').collect();
            if hit.starts_with(&c) { c.len() + 1 } else { c.len() }
        }
    };
    Some(hit[..depth.min(hit.len())].join("/"))
}

/// path가 root이거나 그 아래인지
pub fn under(path: &str, root: &str) -> bool {
    path.strip_prefix(root).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// 경로의 마지막 칸이 가리키는 배치 id. 복사본은 "3~1"처럼 원본 id 뒤에 번호가 붙는다.
pub fn segment_id(segment: &str) -> Option<u64> {
    segment.split('~').next()?.parse().ok()
}

/// 경로가 이 객체에서 만든 복사본인지
pub fn is_copy(path: &str) -> bool {
    path.rsplit('/').next().is_some_and(|s| s.contains('~'))
}

fn parent_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |p| p.0)
}

/// 계산한 배치
pub struct Placed<'a> {
    pub child: &'a Family,
    pub def: TypeDef,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// 라디안
    pub angle: f64,
    pub mirrored: bool,
}

/// 객체 안의 하위 구성요소
pub struct Part<'a> {
    /// "3" 또는 "3/5"
    pub path: String,
    pub depth: usize,
    pub nested: &'a Nested,
    pub family: &'a Family,
    pub type_name: String,
}

pub fn join(path: &str, id: u64) -> String {
    if path.is_empty() { id.to_string() } else { format!("{path}/{id}") }
}

impl Family {
    /// 파일 경로와 무관한 식별자. 없으면 내용에서 만들어 같은 파일은 같은 값이 된다.
    pub fn ensure_uid(&mut self) {
        if self.uid.is_empty() {
            let text = serde_json::to_string(self).unwrap_or_default();
            let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
            self.uid = format!("{hash:016x}");
        }
    }

    pub fn child(&self, uid: &str) -> Option<&Family> {
        self.children.iter().find(|c| c.uid == uid)
    }

    /// 자신을 포함한 중첩 단계 수
    pub fn depth(&self) -> usize {
        1 + self.children.iter().map(Family::depth).max().unwrap_or(0)
    }

    /// 자신이나 하위에 같은 패밀리가 있는지
    fn includes(&self, uid: &str, name: &str) -> bool {
        (!uid.is_empty() && self.uid == uid) || self.name == name || self.children.iter().any(|c| c.includes(uid, name))
    }

    fn accept_child(&self, child: &mut Family) -> Result<(), String> {
        child.validate()?;
        child.ensure_uid();
        child.ensure_type_ids();
        // 다른 이름으로 저장한 사본이 같은 식별자를 가지면 새 식별자를 준다.
        if self.children.iter().any(|c| c.uid == child.uid && c.name != child.name) {
            child.uid.clear();
            child.ensure_uid();
        }
        if child.includes(&self.uid, &self.name) {
            return Err(trf!("{}: a family cannot contain itself", "{}: 패밀리가 자기 자신을 포함할 수 없습니다", child.name));
        }
        if child.depth() + 1 > MAX_DEPTH {
            return Err(trf!("Nesting is limited to {MAX_DEPTH} levels", "중첩은 {MAX_DEPTH}단계까지입니다"));
        }
        Ok(())
    }

    /// 하위 패밀리를 원점에 놓는다. 같은 uid의 정의가 있으면 새 정의로 바꾼다. 배치 id를 돌려준다.
    pub fn insert_child(&mut self, mut child: Family) -> Result<u64, String> {
        self.accept_child(&mut child)?;
        self.next_id += 1;
        let id = self.next_id;
        let number = self.nested.iter().filter(|n| n.child == child.uid).count() + 1;
        self.nested.push(Nested {
            id,
            name: format!("{} {number}", child.name),
            child: child.uid.clone(),
            type_name: child.types.first().map(|t| t.name.clone()).unwrap_or_default(),
            x: "0".into(),
            y: "0".into(),
            z: "0".into(),
            angle: "0".into(),
            ..Default::default()
        });
        match self.children.iter_mut().find(|c| c.uid == child.uid) {
            Some(old) => *old = child,
            None => self.children.push(child),
        }
        Ok(id)
    }

    /// 배치 하나의 하위 패밀리를 다른 것으로 바꾼다. 위치와 연결(이름이 맞는 것)은 남긴다.
    pub fn replace_child(&mut self, id: u64, mut child: Family) -> Result<Vec<String>, String> {
        self.accept_child(&mut child)?;
        let Some(n) = self.nested.iter_mut().find(|n| n.id == id) else {
            return Err(tr("Nested family not found", "중첩 패밀리 없음").into());
        };
        n.child = child.uid.clone();
        if !child.types.iter().any(|t| t.name == n.type_name) {
            n.type_name = child.types.first().map(|t| t.name.clone()).unwrap_or_default();
        }
        let mut dropped = Vec::new();
        n.links.retain(|l| {
            let keep = child.params.iter().any(|p| p.name == l.0);
            if !keep {
                dropped.push(format!("{} = {}", l.0, l.1));
            }
            keep
        });
        match self.children.iter_mut().find(|c| c.uid == child.uid) {
            Some(old) => *old = child,
            None => self.children.push(child),
        }
        self.drop_unused_children();
        Ok(dropped)
    }

    pub fn remove_nested(&mut self, id: u64) {
        self.nested.retain(|n| n.id != id);
        self.drop_unused_children();
    }

    fn drop_unused_children(&mut self) {
        let nested = &self.nested;
        self.children.retain(|c| nested.iter().any(|n| n.child == c.uid));
    }

    /// path 아래의 배치: 패밀리의 배치와 객체에서 복사한 배치. 삭제한 것은 빠진다.
    pub(crate) fn placements<'a>(&'a self, path: &str, own: Option<&BTreeMap<String, PartValue>>) -> Vec<(String, &'a Nested)> {
        let mut out: Vec<(String, &Nested)> = self.nested.iter().map(|n| (join(path, n.id), n)).collect();
        for key in own.into_iter().flat_map(|o| o.keys()).filter(|k| is_copy(k) && parent_of(k) == path) {
            let id = key.rsplit('/').next().and_then(segment_id);
            if let Some(n) = self.nested.iter().find(|n| Some(n.id) == id) {
                out.push((key.clone(), n));
            }
        }
        out.retain(|(p, _)| !own.and_then(|o| o.get(p)).is_some_and(|v| v.removed));
        out
    }

    /// 상위 값으로 배치를 계산한다. 숨긴 배치는 None
    pub fn place_nested(&self, n: &Nested, values: &HashMap<String, f64>, own: Option<&PartValue>) -> Result<Option<Placed<'_>>, String> {
        let number = |expr: &str| -> Result<f64, String> {
            if expr.trim().is_empty() {
                return Ok(0.0);
            }
            let v = evaluate(expr, &mut |name| {
                values.get(name).copied().ok_or_else(|| trf!("Parameter '{name}' not found", "파라미터 '{name}' 없음"))
            })
            .map_err(|e| format!("{}: {e}", n.name))?;
            if v.abs() > 1e7 {
                return Err(format!("{}: {}", n.name, tr("Value out of range", "값의 범위를 벗어났습니다")));
            }
            Ok(v)
        };
        let child = self.child(&n.child).ok_or_else(|| trf!("{}: nested family is missing", "{}: 중첩 패밀리가 없습니다", n.name))?;
        if !n.visible.trim().is_empty() && number(&n.visible)? == 0.0 {
            return Ok(None);
        }
        let wanted = own.map(|o| o.type_name.as_str()).filter(|t| !t.is_empty()).unwrap_or(&n.type_name);
        let mut def = child.types.iter().find(|t| t.name == wanted).or_else(|| child.types.first()).cloned().unwrap_or(TypeDef {
            id: 0,
            name: String::new(),
            values: vec![],
            ..Default::default()
        });
        let mut set = |name: &str, value: f64| match def.values.iter_mut().find(|v| v.0 == name) {
            Some(v) => v.1 = value,
            None => def.values.push((name.to_string(), value)),
        };
        for (param, expr) in &n.links {
            set(param, number(expr).map_err(|e| format!("{e} ({param} = {expr})"))?);
        }
        // 객체별 값은 연결하지 않은 인스턴스 매개변수에만 적용한다.
        for (name, value) in own.into_iter().flat_map(|o| &o.values) {
            if child.is_instance(name) && !n.links.iter().any(|l| l.0 == *name) {
                set(name, *value);
            }
        }
        let (offset, turn) = own.map_or(([0.0; 3], 0.0), |o| (o.offset, o.turn));
        Ok(Some(Placed {
            child,
            def,
            x: number(&n.x)? + offset[0],
            y: number(&n.y)? + offset[1],
            z: number(&n.z)? + offset[2],
            angle: (number(&n.angle)? + turn).to_radians(),
            mirrored: own.is_some_and(|o| o.mirrored),
        }))
    }

    /// 적용되지 않거나 의심스러운 연결. 파일을 여는 것은 막지 않고 알려 준다.
    pub fn link_problems(&self, n: &Nested) -> Vec<String> {
        let Some(child) = self.child(&n.child) else {
            return vec![trf!("{}: nested family is missing", "{}: 중첩 패밀리가 없습니다", n.name)];
        };
        let mut out = Vec::new();
        for (param, expr) in &n.links {
            let link = format!("{}: {param} = {expr}", n.name);
            let Some(target) = child.params.iter().find(|p| p.name == *param) else {
                out.push(format!("{link} — {}", tr("the nested family has no such parameter", "하위 패밀리에 없는 매개변수")));
                continue;
            };
            if !target.formula.trim().is_empty() {
                out.push(format!("{link} — {}", tr("the parameter is driven by its own formula", "자체 수식이 있는 매개변수")));
            }
            if target.kind.is_text() {
                out.push(format!("{link} — {}", tr("text parameters cannot be linked", "문자 매개변수는 연결할 수 없음")));
            }
            let source = self.params.iter().find(|p| p.name == expr.trim());
            if source.is_some_and(|s| s.kind.is_text() || s.kind.dim() != target.kind.dim()) {
                out.push(format!("{link} — {}", tr("units do not match", "단위가 맞지 않음")));
            }
        }
        out
    }

    /// 다른 패밀리로 바꿀 때 하위 구성요소의 객체별 값을 이름이 같은 배치로 옮긴다.
    pub fn remap_parts(&self, to: &Family, values: &BTreeMap<String, PartValue>) -> BTreeMap<String, PartValue> {
        let find = |path: &str| -> Option<String> {
            let (mut old, mut new, mut out) = (self, to, String::new());
            for segment in path.split('/') {
                let a = old.nested.iter().find(|n| Some(n.id) == segment_id(segment))?;
                let same = |n: &&Nested| n.name == a.name;
                let b = new.nested.iter().find(|n| n.id == a.id && same(n)).or_else(|| new.nested.iter().find(same))?;
                let copy = segment.find('~').map_or("", |i| &segment[i..]);
                out = join(&out, b.id) + copy;
                (old, new) = (old.child(&a.child)?, new.child(&b.child)?);
            }
            Some(out)
        };
        values.iter().filter_map(|(path, v)| Some((find(path)?, v.clone()))).collect()
    }

    /// 펼쳤을 때의 하위 구성요소 수
    pub(crate) fn part_count(&self) -> usize {
        self.nested.iter().map(|n| 1 + self.child(&n.child).map_or(0, Family::part_count)).fold(0, usize::saturating_add)
    }

    /// 모든 유형에서 배치를 계산할 수 있는지 확인
    pub fn validate_nested(&self) -> Result<(), String> {
        if self.depth() > MAX_DEPTH {
            return Err(trf!("Nesting is limited to {MAX_DEPTH} levels", "중첩은 {MAX_DEPTH}단계까지입니다"));
        }
        if self.part_count() > MAX_PARTS {
            return Err(trf!("Too many nested parts (limit {MAX_PARTS})", "중첩 구성요소가 너무 많습니다 (최대 {MAX_PARTS})"));
        }
        for c in &self.children {
            if c.includes(&self.uid, &self.name) {
                return Err(trf!("{}: a family cannot contain itself", "{}: 패밀리가 자기 자신을 포함할 수 없습니다", c.name));
            }
            c.validate()?;
        }
        for t in &self.types {
            let values = self.values(Some(t))?;
            for n in &self.nested {
                if let Some(placed) = self.place_nested(n, &values, None)? {
                    if placed.child.blocks(Some(&placed.def))?.is_empty() && placed.child.nested.is_empty() {
                        return Err(trf!("{}: no geometry", "{}: 형상이 없습니다", n.name));
                    }
                }
            }
        }
        Ok(())
    }

    fn collect_parts<'a>(&'a self, def: Option<&TypeDef>, path: &str, own: Option<&BTreeMap<String, PartValue>>, out: &mut Vec<Part<'a>>) {
        let Ok(values) = self.values(def) else { return };
        for (path, n) in self.placements(path, own) {
            let value = own.and_then(|o| o.get(&path));
            let Ok(Some(placed)) = self.place_nested(n, &values, value) else { continue };
            out.push(Part {
                depth: path.matches('/').count(),
                path: path.clone(),
                nested: n,
                family: placed.child,
                type_name: placed.def.name.clone(),
            });
            placed.child.collect_parts(Some(&placed.def), &path, own, out);
        }
    }
}

impl Project {
    /// 객체가 가진 하위 구성요소 (보이는 것)
    pub fn parts(&self, element: u64) -> Vec<Part<'_>> {
        let mut out = Vec::new();
        let Some(e) = self.element(element) else { return out };
        let Some(t) = self.ty(e.type_id) else { return out };
        let Some(loaded) = self.families.iter().find(|f| f.id == t.source) else { return out };
        let def = loaded.family.types.iter().find(|d| d.name == t.name);
        let own = self.instance_values.get(&element).map(|v| loaded.family.with_instance(def, v));
        loaded.family.collect_parts(own.as_ref().or(def), "", self.nested_values.get(&element), &mut out);
        out
    }

    /// 하위 구성요소의 유형, 값, 이동을 객체별로 정한다. None이면 상위 패밀리의 설정으로 되돌린다.
    pub fn set_part_value(&mut self, element: u64, path: &str, value: Option<PartValue>) -> Result<(), String> {
        let error = || tr("This element has no editable parameter", "바꿀 수 있는 매개변수가 없는 객체입니다").to_string();
        if self.pinned.contains(&element) {
            return Err(error());
        }
        {
            let parts = self.parts(element);
            let part = parts.iter().find(|p| p.path == path).ok_or_else(error)?;
            if let Some(v) = &value {
                if v.values.values().chain(&v.offset).chain([&v.turn]).any(|x| !x.is_finite() || x.abs() > 1e7) {
                    return Err(error());
                }
                let wanted = if v.type_name.is_empty() { &part.type_name } else { &v.type_name };
                let def = part.family.types.iter().find(|t| t.name == *wanted);
                let changed = part.family.with_instance(def, &v.values);
                if part.family.nested.is_empty() && part.family.blocks(Some(&changed))?.is_empty() {
                    return Err(tr("These values make no geometry", "이 값으로는 형상을 만들 수 없습니다").into());
                }
            }
        }
        let old = self.nested_values.get(&element).and_then(|m| m.get(path)).cloned().unwrap_or_default();
        if self.part_locked(element, path) {
            // 잠긴 구성요소는 잠금·숨김만 바꿀 수 있다.
            let mut allowed = old.clone();
            if let Some(v) = &value {
                (allowed.locked, allowed.hidden) = (v.locked, v.hidden);
            }
            if value.as_ref() != Some(&allowed) {
                return Err(tr("This component is locked", "잠긴 구성요소입니다").into());
            }
        }
        let list = self.nested_values.entry(element).or_default();
        // 복사본은 값이 모두 기본이어도 남긴다.
        match value.filter(|v| *v != PartValue::default() || is_copy(path)) {
            Some(v) => list.insert(path.to_string(), v),
            None => list.remove(path),
        };
        if list.is_empty() {
            self.nested_values.remove(&element);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::family::FamilyCategory;
    use crate::model::{Category, Kind};
    use glam::DVec2;

    fn desk() -> Family {
        let mut top = Family::template(FamilyCategory::Furniture);
        top.name = "Desk".into();
        top.ensure_type_ids();
        top
    }

    fn handle() -> Family {
        let mut f = Family::template(FamilyCategory::GenericModel);
        f.name = "Handle".into();
        for p in &mut f.params {
            p.value = 100.0;
            p.instance = p.name == "Width";
        }
        f.types[0].name = "Small".into();
        f.types.push(TypeDef { id: 0, name: "Tall".into(), values: vec![("Height".into(), 300.0)], ..Default::default() });
        f.ensure_type_ids();
        f
    }

    fn placed(p: &mut Project, f: &Family) -> u64 {
        let t = p.load_family(f).unwrap();
        let level = p.levels[0].id;
        p.add(t, Kind::Component { level, offset: 0.0, position: DVec2::new(1000.0, 0.0), angle: 0.0 })
    }

    fn volume(p: &Project, id: u64) -> f64 {
        p.prisms().iter().filter(|s| s.owner == id).map(|s| s.volume()).sum()
    }

    #[test]
    fn nested_families_follow_the_parent_and_survive_saving() {
        let mut f = desk();
        let alone = {
            let mut p = Project::new();
            let id = placed(&mut p, &f);
            volume(&p, id)
        };
        let n = f.insert_child(handle()).unwrap();
        {
            let nested = f.nested.iter_mut().find(|x| x.id == n).unwrap();
            nested.x = "Width".into();
            nested.z = "Height".into();
            nested.links = vec![("Depth".into(), "Width/8".into())];
        }
        f.validate().unwrap();
        let width = f.values(f.types.first()).unwrap()["Width"];
        let mut p = Project::new();
        let id = placed(&mut p, &f);
        assert!((volume(&p, id) - alone - 100.0 * width / 8.0 * 100.0).abs() < 1.0);
        let max = p.prisms().iter().flat_map(|s| s.poly.clone()).fold(f64::MIN, |m, v| m.max(v.x));
        assert!((max - (1000.0 + width + 50.0)).abs() < 1.0);
        // 유형을 바꾸면 하위 형상이 따라 바뀐다.
        let before = volume(&p, id);
        f.nested[0].type_name = "Tall".into();
        p.load_family(&f).unwrap();
        assert!(volume(&p, id) > before);
        let text = serde_json::to_string(&p).unwrap();
        let saved: Project = serde_json::from_str(&text).unwrap();
        assert_eq!(saved, p);
        assert_eq!(volume(&saved, id), volume(&p, id));
        let kept: Family = serde_json::from_str(&serde_json::to_string(&f).unwrap()).unwrap();
        assert_eq!(kept, f);
    }

    #[test]
    fn cycles_depth_and_removal_are_checked() {
        let mut f = desk();
        f.ensure_uid();
        assert!(f.insert_child(f.clone()).is_err());
        let mut middle = handle();
        middle.insert_child(desk()).unwrap();
        assert!(f.insert_child(middle).is_err());
        let mut chain = handle();
        for i in 0..MAX_DEPTH {
            let mut outer = handle();
            outer.name = format!("Level {i}");
            let result = outer.insert_child(chain.clone());
            assert_eq!(result.is_err(), i + 2 > MAX_DEPTH, "{i}");
            if result.is_ok() {
                chain = outer;
            }
        }
        let a = f.insert_child(handle()).unwrap();
        let b = f.insert_child(handle()).unwrap();
        assert_eq!(f.children.len(), 1);
        f.remove_nested(a);
        assert_eq!(f.children.len(), 1);
        let mut other = handle();
        other.name = "Knob".into();
        f.replace_child(b, other).unwrap();
        assert_eq!(f.children.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Knob"]);
        f.remove_nested(b);
        assert!(f.children.is_empty() && f.nested.is_empty());
    }

    #[test]
    fn shared_parts_are_identified_scheduled_and_exported() {
        let mut f = desk();
        let n = f.insert_child(handle()).unwrap();
        f.nested[0].z = "Height".into();
        let mut p = Project::new();
        let id = placed(&mut p, &f);
        let path = n.to_string();
        // 공유가 아니어도 객체별 값을 줄 수 있고, 기본값이면 저장하지 않는다.
        assert!(!p.parts(id)[0].nested.shared);
        p.set_part_value(id, &path, Some(PartValue::default())).unwrap();
        assert!(p.nested_values.is_empty());
        f.nested[0].shared = true;
        p.load_family(&f).unwrap();
        assert!(p.parts(id)[0].nested.shared);
        assert!(p.prisms().iter().any(|s| s.part.as_deref() == Some(path.as_str())));
        let before = volume(&p, id);
        let value = PartValue { type_name: "Tall".into(), values: [("Width".to_string(), 200.0)].into(), ..Default::default() };
        p.set_part_value(id, &path, Some(value.clone())).unwrap();
        assert!(volume(&p, id) > before * 1.0);
        // 공유 여부를 바꿔도 객체별 값은 그대로 적용된다.
        let changed = volume(&p, id);
        f.nested[0].shared = false;
        p.load_family(&f).unwrap();
        assert!((volume(&p, id) - changed).abs() < 1.0);
        f.nested[0].shared = true;
        p.load_family(&f).unwrap();
        assert!((volume(&p, id) - changed).abs() < 1.0);
        // 상위 패밀리를 다시 불러와도 객체별 값이 남는다.
        p.load_family(&f).unwrap();
        assert_eq!(p.nested_values[&id][&path], value);
        let table = crate::schedule::schedule(&p, Category::Component);
        assert_eq!(table.rows.len(), 2);
        assert!(table.rows.iter().all(|r| r.1.len() == table.headers.len()));
        let ifc = crate::ifc::export(&p);
        assert!(ifc.contains("'Handle : Tall'"));
        assert_eq!(ifc, crate::ifc::export(&p));
        p.delete(&[id]);
        assert!(p.nested_values.is_empty());
    }

    fn assembly() -> (Project, u64, String) {
        let mut top = desk();
        let n = top.insert_child(handle()).unwrap();
        let mut mid = desk();
        mid.name = "Unit".into();
        mid.uid = String::new();
        let outer = mid.insert_child(top).unwrap();
        let mut p = Project::new();
        let t = p.load_family(&mid).unwrap();
        let level = p.levels[0].id;
        let id = p.add(t, Kind::Component { level, offset: 0.0, position: DVec2::ZERO, angle: 0.0 });
        (p, id, join(&outer.to_string(), n))
    }

    #[test]
    fn repeated_clicks_drill_down_one_level() {
        assert_eq!(drill(None, Some("3/5")), Some("3".into()));
        assert_eq!(drill(Some("3"), Some("3/5")), Some("3/5".into()));
        assert_eq!(drill(Some("3/5"), Some("3/5")), Some("3/5".into()));
        assert_eq!(drill(Some("3/5"), Some("3/7")), Some("3/7".into()));
        assert_eq!(drill(Some("3"), Some("4/1")), Some("4".into()));
        assert_eq!(drill(Some("3"), None), None);
        assert!(under("3/5", "3") && under("3", "3") && !under("31", "3"));
    }

    #[test]
    fn a_nested_component_moves_without_moving_its_parent() {
        let (mut p, id, path) = assembly();
        let element = p.element(id).unwrap().clone();
        let bounds = |p: &Project, root: &str, inside: bool| {
            let mut out: Vec<(i64, i64)> = p
                .prisms()
                .iter()
                .filter(|s| s.nest.as_deref().is_some_and(|n| under(n, root)) == inside)
                .flat_map(|s| s.poly.iter().map(|q| (q.x.round() as i64, q.y.round() as i64)))
                .collect();
            out.sort();
            out
        };
        let (before, rest) = (bounds(&p, &path, true), bounds(&p, &path, false));
        assert!(!before.is_empty() && !rest.is_empty());
        let value = PartValue { offset: [500.0, 0.0, 0.0], ..Default::default() };
        p.set_part_value(id, &path, Some(value)).unwrap();
        assert_eq!(p.element(id).unwrap(), &element);
        assert_eq!(bounds(&p, &path, false), rest);
        let moved: Vec<(i64, i64)> = before.iter().map(|v| (v.0 + 500, v.1)).collect();
        assert_eq!(bounds(&p, &path, true), moved);
        let file = std::env::temp_dir().join(format!("giteul-part-{}.gtl", std::process::id()));
        p.save(&file).unwrap();
        assert_eq!(Project::load(&file).unwrap(), p);
        std::fs::remove_file(&file).unwrap();
        assert!(p.set_part_value(id, "999", Some(PartValue::default())).is_err());
        assert!(p.set_part_value(id, &path, Some(PartValue { turn: f64::NAN, ..Default::default() })).is_err());
    }

    #[test]
    fn one_parent_parameter_drives_several_components_and_survives_changes() {
        let mut top = desk();
        let a = top.insert_child(handle()).unwrap();
        let b = top.insert_child(handle()).unwrap();
        for n in &mut top.nested {
            n.links.push(("Height".into(), "Height / 2".into()));
            n.x = "Width / 2".into();
        }
        let height = |f: &Family| {
            let v = f.values(f.types.first()).unwrap();
            f.nested
                .iter()
                .map(|n| f.place_nested(n, &v, None).unwrap().unwrap().def.values.iter().find(|x| x.0 == "Height").unwrap().1)
                .collect::<Vec<_>>()
        };
        let set = |f: &mut Family, value: f64| {
            f.params.iter_mut().find(|p| p.name == "Height").unwrap().value = value;
            f.types[0].values.clear();
        };
        set(&mut top, 900.0);
        assert_eq!(height(&top), vec![450.0, 450.0]);
        // 하위 유형을 바꿔도 연결은 남는다.
        top.nested.iter_mut().find(|n| n.id == a).unwrap().type_name = "Tall".into();
        assert_eq!(height(&top), vec![450.0, 450.0]);
        // 이름 변경은 연결 수식을 따라 고친다.
        top.rename_param("Height", "Rise").unwrap();
        assert_eq!(top.nested[0].links[0], ("Height".into(), "Rise / 2".into()));
        // 상위 매개변수를 지우면 어느 연결인지 알려 주며 거부한다.
        let mut broken = top.clone();
        broken.params.retain(|p| p.name != "Rise");
        broken.types.iter_mut().for_each(|t| t.values.retain(|v| v.0 != "Rise"));
        assert!(broken.validate_nested().unwrap_err().contains("Height = Rise / 2"));
        top.nested.iter_mut().find(|n| n.id == b).unwrap().links.push(("Missing".into(), "Rise".into()));
        let n = top.nested.iter().find(|n| n.id == b).unwrap();
        assert_eq!(top.link_problems(n).len(), 1);
        let mut with_knob = handle();
        with_knob.params.push(crate::family::Param { name: "Knob".into(), value: 1.0, ..Default::default() });
        top.replace_child(a, with_knob).unwrap();
        top.nested.iter_mut().find(|n| n.id == a).unwrap().links.push(("Knob".into(), "Rise".into()));
        assert_eq!(top.replace_child(a, handle()).unwrap(), vec!["Knob = Rise".to_string()]);
    }

    #[test]
    fn replacing_the_parent_family_keeps_values_of_matching_components() {
        let (mut p, id, path) = assembly();
        let value = PartValue { offset: [0.0, 100.0, 0.0], ..Default::default() };
        p.set_part_value(id, &path, Some(value.clone())).unwrap();
        let old = p.ty(p.element(id).unwrap().type_id).unwrap().source;
        let mut next = p.families.iter().find(|f| f.id == old).unwrap().family.clone();
        next.name = "Unit B".into();
        next.uid = String::new();
        p.replace_family(old, &next).unwrap();
        assert_eq!(p.nested_values[&id][&path], value);
    }

    fn shared_pair() -> (Project, u64, Vec<String>, Family) {
        let mut top = desk();
        let a = top.insert_child(handle()).unwrap();
        let b = top.insert_child(handle()).unwrap();
        let c = top.insert_child(handle()).unwrap();
        for n in &mut top.nested {
            n.shared = n.id != c;
            n.x = (n.id * 500).to_string();
        }
        let mut p = Project::new();
        let id = placed(&mut p, &top);
        (p, id, vec![a.to_string(), b.to_string()], top)
    }

    #[test]
    fn shared_components_keep_their_identity_everywhere() {
        let (mut p, id, paths, top) = shared_pair();
        let guids: Vec<String> = paths.iter().map(|x| crate::ifc::part_element_guid(id, x)).collect();
        assert!(guids[0] != guids[1] && guids[0] != crate::ifc::element_guid(id));
        // 저장·재로드와 상위 패밀리 재로드 후에도 같다.
        let file = std::env::temp_dir().join(format!("giteul-shared-{}.gtl", std::process::id()));
        p.save(&file).unwrap();
        let again = Project::load(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        p.load_family(&top).unwrap();
        for model in [&p, &again] {
            let ifc = crate::ifc::export(model);
            assert!(guids.iter().all(|g| ifc.matches(&format!("'{g}'")).count() == 1));
            // 공유하지 않은 것은 따로 내보내지 않는다.
            assert_eq!(ifc.matches("'Handle : Small'").count(), 2);
            let index = crate::bcf::guid_index(model);
            assert!(guids.iter().all(|g| index[g] == id));
            // 모든 GlobalId는 서로 다르다.
            let mut all: Vec<&str> = ifc
                .lines()
                .filter_map(|l| l.split_once("('").map(|x| x.1))
                .filter_map(|r| r.split_once('\'').map(|x| x.0))
                .filter(|g| g.len() == 22)
                .collect();
            let count = all.len();
            all.sort_unstable();
            all.dedup();
            assert_eq!(all.len(), count);
        }
        let table = crate::schedule::schedule(&p, Category::Component);
        let parts: Vec<_> = table.rows.iter().filter(|r| r.0 & crate::schedule::PART_ROW != 0).collect();
        assert_eq!(parts.len(), 2);
        assert_ne!(parts[0].1, parts[1].1);
        let mut view = crate::bcf::TopicView::capture(&p, &crate::view::Camera3D::new(), Default::default(), &[id], &[], vec![]);
        assert_eq!(view.selected_parts(&p), None);
        view.selection = vec![guids[1].clone()];
        assert_eq!(view.selected_parts(&p), Some((id, vec![paths[1].clone()])));
        assert_eq!(view.selected(&p), vec![id]);
        let before = crate::compare::from_project(&p);
        assert_eq!(before.len(), 3);
        let value = PartValue { type_name: "Tall".into(), ..Default::default() };
        p.set_part_value(id, &paths[1], Some(value)).unwrap();
        let after = crate::compare::from_project(&p);
        let changes = crate::compare::compare(&before, &after);
        let changed: Vec<&str> = changes.iter().map(|c| c.object(&before, &after).guid.as_str()).collect();
        assert_eq!(changed, vec![guids[1].as_str()]);
    }
}
