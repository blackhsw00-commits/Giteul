//! 패밀리(.gfa): 파라미터(수식), 참조 평면, 솔리드·보이드, 유형.
//! Revit처럼 형상의 각 면을 참조 평면에 잠그고, 참조 평면 위치를 치수 레이블(수식)로 정한다.
//! 좌표: X 폭, Y 깊이(문·창은 벽 두께 방향), Z 높이. 원점은 바닥 중심.

use crate::i18n::{tr, trf};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

pub const FORMAT_VERSION: u32 = 1;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum FamilyCategory {
    Component,
    Door,
    Window,
}

impl FamilyCategory {
    pub const ALL: [FamilyCategory; 3] = [Self::Component, Self::Door, Self::Window];
    pub fn label(self) -> &'static str {
        match self {
            Self::Component => tr("Furniture/Generic", "가구·일반"),
            Self::Door => tr("Door", "문"),
            Self::Window => tr("Window", "창"),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Material {
    Wood,
    Glass,
    Concrete,
    Metal,
    White,
}

impl Material {
    pub const ALL: [Material; 5] = [Self::Wood, Self::Glass, Self::Concrete, Self::Metal, Self::White];
    pub fn label(self) -> &'static str {
        match self {
            Self::Wood => tr("Wood", "목재"),
            Self::Glass => tr("Glass", "유리"),
            Self::Concrete => tr("Concrete", "콘크리트"),
            Self::Metal => tr("Metal", "금속"),
            Self::White => tr("White Paint", "흰색 도장"),
        }
    }
    pub fn color(self) -> [f32; 3] {
        match self {
            Self::Wood => [0.62, 0.45, 0.28],
            Self::Glass => [0.55, 0.74, 0.88],
            Self::Concrete => [0.66, 0.66, 0.68],
            Self::Metal => [0.45, 0.48, 0.52],
            Self::White => [0.90, 0.89, 0.86],
        }
    }
}

/// formula가 비어 있으면 value를 그대로 쓴다.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Param {
    pub name: String,
    pub value: f64,
    pub formula: String,
}

/// 참조 평면. axis 0=X(좌우), 1=Y(앞뒤), 2=Z(높이). expr은 원점에서의 거리 수식.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Plane {
    pub id: u64,
    pub axis: usize,
    pub name: String,
    pub expr: String,
}

/// 여섯 면이 참조 평면에 잠긴 직육면체. 보이드는 목록에서 앞에 있는 솔리드를 파낸다.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Solid {
    pub name: String,
    pub min: [u64; 3],
    pub max: [u64; 3],
    pub void: bool,
    pub material: Material,
    /// 세로축 회전 형상의 단면 [반지름 비율, 높이 비율]. 비어 있으면 직육면체.
    #[serde(default)]
    pub profile: Vec<[f64; 2]>,
    /// 모서리 깎기 크기(mm)와 분할 수. 분할 1은 모따기, 2 이상은 둥근 모서리.
    #[serde(default)]
    pub chamfer: f64,
    #[serde(default)]
    pub segments: u32,
}

pub fn cylinder() -> Vec<[f64; 2]> {
    vec![[1.0, 0.0], [1.0, 1.0]]
}
pub fn cone() -> Vec<[f64; 2]> {
    vec![[1.0, 0.0], [0.5, 1.0]]
}
pub fn sphere() -> Vec<[f64; 2]> {
    (0..=16)
        .map(|i| {
            let a = std::f64::consts::PI * (i as f64 / 16.0 - 0.5);
            [a.cos().max(0.0), (a.sin() + 1.0) / 2.0]
        })
        .collect()
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct TypeDef {
    pub name: String,
    pub values: Vec<(String, f64)>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Family {
    pub format: String,
    pub format_version: u32,
    pub name: String,
    pub category: FamilyCategory,
    pub next_id: u64,
    pub params: Vec<Param>,
    pub planes: Vec<Plane>,
    pub solids: Vec<Solid>,
    pub types: Vec<TypeDef>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Block {
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub material: Material,
    /// 만든 솔리드 번호
    pub solid: usize,
    /// 보이드에 잘리면 깎기를 적용하지 않는다.
    pub chamfer: f64,
    pub segments: u32,
    pub round: bool,
}

impl Block {
    #[cfg(test)]
    pub fn volume(&self) -> f64 {
        (0..3).map(|i| self.max[i] - self.min[i]).product()
    }
    /// 직육면체에서 cut을 뺀 나머지 (최대 6조각)
    fn subtract(&self, cut: &Block) -> Vec<Block> {
        // 곡면 형상은 보이드로 자르지 않는다.
        if self.round || (0..3).any(|i| cut.max[i] <= self.min[i] || cut.min[i] >= self.max[i]) {
            return vec![*self];
        }
        let mut out = Vec::new();
        let mut rest = Block { chamfer: 0.0, ..*self };
        for i in 0..3 {
            if cut.min[i] > rest.min[i] {
                let mut piece = rest;
                piece.max[i] = cut.min[i];
                out.push(piece);
                rest.min[i] = cut.min[i];
            }
            if cut.max[i] < rest.max[i] {
                let mut piece = rest;
                piece.min[i] = cut.max[i];
                out.push(piece);
                rest.max[i] = cut.max[i];
            }
        }
        out
    }
}

// ---------------------------------------------------------------- 수식

struct Parser<'a> {
    s: Vec<char>,
    i: usize,
    lookup: &'a mut dyn FnMut(&str) -> Result<f64, String>,
    depth: usize,
}

impl Parser<'_> {
    fn peek(&mut self) -> Option<char> {
        while self.s.get(self.i).is_some_and(|c| c.is_whitespace()) {
            self.i += 1;
        }
        self.s.get(self.i).copied()
    }
    fn expr(&mut self) -> Result<f64, String> {
        let mut v = self.term()?;
        while let Some(op @ ('+' | '-')) = self.peek() {
            self.i += 1;
            let r = self.term()?;
            v = if op == '+' { v + r } else { v - r };
        }
        Ok(v)
    }
    fn term(&mut self) -> Result<f64, String> {
        let mut v = self.factor()?;
        while let Some(op @ ('*' | '/')) = self.peek() {
            self.i += 1;
            let r = self.factor()?;
            if op == '/' && r == 0.0 {
                return Err(tr("Division by zero", "0으로 나눌 수 없습니다").into());
            }
            v = if op == '*' { v * r } else { v / r };
        }
        Ok(v)
    }
    fn factor(&mut self) -> Result<f64, String> {
        self.depth += 1;
        if self.depth > 100 {
            return Err(tr("Formula is too complex", "수식이 너무 복잡합니다").into());
        }
        let out = match self.peek() {
            Some('-') => {
                self.i += 1;
                Ok(-self.factor()?)
            }
            Some('(') => {
                self.i += 1;
                let v = self.expr()?;
                if self.peek() != Some(')') {
                    return Err(tr("Unclosed parenthesis", "괄호가 닫히지 않았습니다").into());
                }
                self.i += 1;
                Ok(v)
            }
            Some(c) if c.is_ascii_digit() || c == '.' => {
                let start = self.i;
                while self.s.get(self.i).is_some_and(|c| c.is_ascii_digit() || *c == '.') {
                    self.i += 1;
                }
                self.s[start..self.i].iter().collect::<String>().parse().map_err(|_| tr("Invalid number", "숫자 형식 오류").to_string())
            }
            Some(c) if c.is_alphabetic() || c == '_' => {
                let start = self.i;
                while self.s.get(self.i).is_some_and(|c| c.is_alphanumeric() || *c == '_') {
                    self.i += 1;
                }
                let name: String = self.s[start..self.i].iter().collect();
                (self.lookup)(&name)
            }
            _ => Err(tr("Formula error", "수식 오류").into()),
        };
        self.depth -= 1;
        out
    }
}

pub fn evaluate(text: &str, lookup: &mut dyn FnMut(&str) -> Result<f64, String>) -> Result<f64, String> {
    if text.len() > 200 {
        return Err(tr("Formula is too long", "수식이 너무 깁니다").into());
    }
    let mut p = Parser { s: text.chars().collect(), i: 0, lookup, depth: 0 };
    let v = p.expr()?;
    if p.peek().is_some() {
        return Err(tr("Formula error", "수식 오류").into());
    }
    if !v.is_finite() || v.abs() > 1e7 {
        return Err(tr("Value out of range", "값의 범위를 벗어났습니다").into());
    }
    Ok(v)
}

impl Family {
    fn resolve(&self, name: &str, ty: Option<&TypeDef>, stack: &mut Vec<String>) -> Result<f64, String> {
        let p =
            self.params.iter().find(|p| p.name == name).ok_or_else(|| trf!("Parameter '{name}' not found", "파라미터 '{name}' 없음"))?;
        if p.formula.trim().is_empty() {
            return Ok(ty.and_then(|t| t.values.iter().find(|v| v.0 == name)).map_or(p.value, |v| v.1));
        }
        if stack.iter().any(|n| n == name) {
            return Err(trf!("Formula of '{name}' refers to itself", "'{name}' 수식이 자기 자신을 참조합니다"));
        }
        stack.push(name.to_string());
        let v = evaluate(&p.formula, &mut |n| self.resolve(n, ty, stack));
        stack.pop();
        v
    }

    /// 유형의 모든 파라미터 값
    pub fn values(&self, ty: Option<&TypeDef>) -> Result<HashMap<String, f64>, String> {
        self.params.iter().map(|p| Ok((p.name.clone(), self.resolve(&p.name, ty, &mut Vec::new())?))).collect()
    }

    pub fn plane_positions(&self, ty: Option<&TypeDef>) -> Result<HashMap<u64, f64>, String> {
        let values = self.values(ty)?;
        self.planes
            .iter()
            .map(|pl| {
                let v = evaluate(&pl.expr, &mut |n| {
                    values.get(n).copied().ok_or_else(|| trf!("Parameter '{n}' not found", "파라미터 '{n}' 없음"))
                })
                .map_err(|e| format!("{}: {e}", pl.name))?;
                Ok((pl.id, v))
            })
            .collect()
    }

    /// 보이드를 적용한 최종 형상
    pub fn blocks(&self, ty: Option<&TypeDef>) -> Result<Vec<Block>, String> {
        let pos = self.plane_positions(ty)?;
        let mut out: Vec<Block> = Vec::new();
        for (index, s) in self.solids.iter().enumerate() {
            let get = |id: u64| pos.get(&id).copied().ok_or_else(|| trf!("{}: reference plane missing", "{}: 참조 평면 없음", s.name));
            let mut b = Block {
                min: [0.0; 3],
                max: [0.0; 3],
                material: s.material,
                solid: index,
                chamfer: s.chamfer,
                segments: s.segments,
                round: !s.void && s.profile.len() > 1,
            };
            for i in 0..3 {
                let (a, c) = (get(s.min[i])?, get(s.max[i])?);
                b.min[i] = a.min(c);
                b.max[i] = a.max(c);
            }
            if (0..3).any(|i| b.max[i] - b.min[i] < 0.5) {
                continue;
            }
            if s.void {
                out = out.iter().flat_map(|o| o.subtract(&b)).collect();
            } else {
                out.push(b);
            }
        }
        Ok(out)
    }

    fn take_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    pub fn add_plane(&mut self, axis: usize, name: &str, expr: &str) -> u64 {
        let id = self.take_id();
        self.planes.push(Plane { id, axis, name: name.into(), expr: expr.into() });
        id
    }

    /// EQ: 중심에서 같은 거리에 있는 평면 한 쌍을 만들고 파라미터로 전체 치수를 건다.
    pub fn add_symmetric(&mut self, axis: usize, param: &str) -> (u64, u64) {
        let a = self.add_plane(axis, &format!("{param} -"), &format!("-{param}/2"));
        let b = self.add_plane(axis, &format!("{param} +"), &format!("{param}/2"));
        (a, b)
    }

    pub fn add_solid(&mut self, name: &str, x: (u64, u64), y: (u64, u64), z: (u64, u64), void: bool, material: Material) {
        self.solids.push(Solid {
            name: name.into(),
            min: [x.0, y.0, z.0],
            max: [x.1, y.1, z.1],
            void,
            material,
            profile: vec![],
            chamfer: 0.0,
            segments: 1,
        });
    }

    /// 사용 중인 평면은 지우지 않는다.
    pub fn plane_in_use(&self, id: u64) -> bool {
        self.solids.iter().any(|s| s.min.contains(&id) || s.max.contains(&id))
    }

    fn empty(name: &str, category: FamilyCategory) -> Self {
        Family {
            format: "giteul-family".into(),
            format_version: FORMAT_VERSION,
            name: name.into(),
            category,
            next_id: 0,
            params: vec![],
            planes: vec![],
            solids: vec![],
            types: vec![],
        }
    }

    fn param(&mut self, name: &str, value: f64) {
        self.params.push(Param { name: name.into(), value, formula: String::new() });
    }

    /// 분류별 기본 틀
    pub fn template(category: FamilyCategory) -> Self {
        match category {
            FamilyCategory::Component => {
                let mut f = Self::empty("Table", category);
                for (n, v) in [("Width", 1200.0), ("Depth", 700.0), ("Height", 750.0), ("TopThickness", 40.0), ("Leg", 60.0)] {
                    f.param(n, v);
                }
                let x = f.add_symmetric(0, "Width");
                let y = f.add_symmetric(1, "Depth");
                let floor = f.add_plane(2, "Floor", "0");
                let top = f.add_plane(2, "Top Ref", "Height");
                let under = f.add_plane(2, "Under Top", "Height-TopThickness");
                let xl = f.add_plane(0, "Left Leg Inner", "-Width/2+Leg");
                let xr = f.add_plane(0, "Right Leg Inner", "Width/2-Leg");
                let yf = f.add_plane(1, "Front Leg Inner", "-Depth/2+Leg");
                let yb = f.add_plane(1, "Back Leg Inner", "Depth/2-Leg");
                f.add_solid("Top", x, y, (under, top), false, Material::Wood);
                for (i, (lx, ly)) in
                    [((x.0, xl), (y.0, yf)), ((xr, x.1), (y.0, yf)), ((x.0, xl), (yb, y.1)), ((xr, x.1), (yb, y.1))].into_iter().enumerate()
                {
                    f.add_solid(&format!("Leg {}", i + 1), lx, ly, (floor, under), false, Material::Metal);
                }
                f.types = vec![
                    TypeDef { name: "1200 x 700".into(), values: vec![("Width".into(), 1200.0), ("Depth".into(), 700.0)] },
                    TypeDef { name: "1800 x 900".into(), values: vec![("Width".into(), 1800.0), ("Depth".into(), 900.0)] },
                ];
                f
            }
            FamilyCategory::Door | FamilyCategory::Window => {
                let door = category == FamilyCategory::Door;
                let mut f = Self::empty(if door { "Framed Door" } else { "Framed Window" }, category);
                for (n, v) in [
                    ("Width", if door { 900.0 } else { 1500.0 }),
                    ("Height", if door { 2100.0 } else { 1200.0 }),
                    ("FrameWidth", 50.0),
                    ("FrameDepth", 220.0),
                ] {
                    f.param(n, v);
                }
                let x = f.add_symmetric(0, "Width");
                let y = f.add_symmetric(1, "FrameDepth");
                let z0 = f.add_plane(2, "Sill", "0");
                let z1 = f.add_plane(2, "Head", "Height");
                let ix = (f.add_plane(0, "Inner Left", "-Width/2+FrameWidth"), f.add_plane(0, "Inner Right", "Width/2-FrameWidth"));
                let iz = (
                    f.add_plane(2, "Inner Bottom", if door { "0" } else { "FrameWidth" }),
                    f.add_plane(2, "Inner Top", "Height-FrameWidth"),
                );
                let leaf = f.add_symmetric(1, "40");
                f.add_solid("Frame", x, y, (z0, z1), false, Material::White);
                f.add_solid("Opening Void", ix, y, iz, true, Material::White);
                f.add_solid(if door { "Panel" } else { "Glass" }, ix, leaf, iz, false, if door { Material::Wood } else { Material::Glass });
                let sizes: &[(f64, f64)] = if door { &[(900.0, 2100.0), (1000.0, 2300.0)] } else { &[(1500.0, 1200.0), (2400.0, 1500.0)] };
                f.types = sizes
                    .iter()
                    .map(|(w, h)| TypeDef { name: format!("{w:.0} x {h:.0}"), values: vec![("Width".into(), *w), ("Height".into(), *h)] })
                    .collect();
                f
            }
        }
    }

    /// 프로젝트에 로드하기 전 확인
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err(tr("Family name is empty", "패밀리 이름이 없습니다").into());
        }
        if self.types.is_empty() {
            return Err(tr("At least one type is required", "유형이 하나 이상 필요합니다").into());
        }
        for (i, p) in self.params.iter().enumerate() {
            if self.params[..i].iter().any(|q| q.name == p.name) {
                return Err(trf!("Duplicate parameter name: {}", "파라미터 이름 중복: {}", p.name));
            }
        }
        for (i, t) in self.types.iter().enumerate() {
            if t.name.trim().is_empty() {
                return Err(tr("A type name is empty", "유형 이름이 없습니다").into());
            }
            if self.types[..i].iter().any(|q| q.name == t.name) {
                return Err(trf!("Duplicate type name: {}", "유형 이름 중복: {}", t.name));
            }
        }
        for (i, p) in self.planes.iter().enumerate() {
            if p.axis > 2 || self.planes[..i].iter().any(|q| q.id == p.id) {
                return Err(tr("Invalid reference plane data", "참조 평면 데이터 오류").into());
            }
        }
        let values = self.params.iter().map(|p| p.value).chain(self.types.iter().flat_map(|t| t.values.iter().map(|v| v.1)));
        if values.into_iter().any(|v| !v.is_finite()) || self.params.iter().any(|p| p.name.trim().is_empty()) {
            return Err(tr("Invalid parameter", "파라미터 오류").into());
        }
        for t in &self.types {
            if self.blocks(Some(t))?.is_empty() {
                return Err(trf!("{}: no geometry", "{}: 형상이 없습니다", t.name));
            }
            if self.category != FamilyCategory::Component {
                let v = self.values(Some(t))?;
                if ![["Width", "폭"], ["Height", "높이"]].iter().all(|n| n.iter().any(|n| v.get(*n).is_some_and(|x| *x >= 10.0))) {
                    return Err(tr(
                        "Doors and windows need 'Width' and 'Height' parameters",
                        "문·창은 '폭'과 '높이' 파라미터가 필요합니다",
                    )
                    .into());
                }
            }
        }
        Ok(())
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("gfa.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let value: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        if value["format"] != "giteul-family" {
            return Err(tr("Not a Giteul family file", "기틀 패밀리 파일이 아닙니다").into());
        }
        if value["format_version"].as_u64().unwrap_or(0) > FORMAT_VERSION as u64 {
            return Err(tr("File was saved by a newer version", "더 새로운 버전에서 저장한 파일입니다").into());
        }
        let f: Self = serde_json::from_value(value).map_err(|e| e.to_string())?;
        if f.planes.iter().any(|p| p.axis > 2) {
            return Err(tr("Invalid reference plane data", "참조 평면 데이터 오류").into());
        }
        Ok(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas() {
        let mut look = |n: &str| if n == "Width" { Ok(900.0) } else { Err("없음".into()) };
        assert_eq!(evaluate("Width*2 + 10", &mut look), Ok(1810.0));
        assert_eq!(evaluate("-(Width - 100)/2", &mut look), Ok(-400.0));
        assert!(evaluate("Width/0", &mut look).is_err());
        assert!(evaluate("Width +", &mut look).is_err());
        assert!(evaluate("Height", &mut look).is_err());
    }

    #[test]
    fn formula_cycle_is_reported() {
        let mut f = Family::template(FamilyCategory::Component);
        f.params[0].formula = "Depth".into();
        f.params[1].formula = "Width".into();
        assert!(f.values(None).is_err());
    }

    #[test]
    fn templates_are_valid_and_follow_parameters() {
        for c in FamilyCategory::ALL {
            Family::template(c).validate().unwrap();
        }
        let f = Family::template(FamilyCategory::Component);
        let width = |t: usize| f.blocks(Some(&f.types[t])).unwrap().iter().map(|b| b.max[0]).fold(0.0, f64::max);
        assert_eq!((width(0), width(1)), (600.0, 900.0));
    }

    #[test]
    fn void_cuts_the_solids_before_it() {
        let f = Family::template(FamilyCategory::Window);
        let blocks = f.blocks(None).unwrap();
        let frame: f64 = blocks.iter().filter(|b| b.material == Material::White).map(Block::volume).sum();
        assert!((frame - (1500.0 * 1200.0 - 1400.0 * 1100.0) * 220.0).abs() < 1.0);
        assert_eq!(blocks.iter().filter(|b| b.material == Material::Glass).count(), 1);
    }

    #[test]
    fn file_round_trip() {
        let f = Family::template(FamilyCategory::Door);
        let path = std::env::temp_dir().join(format!("giteul-{}.gfa", std::process::id()));
        f.save(&path).unwrap();
        assert_eq!(Family::load(&path).unwrap(), f);
        let _ = std::fs::remove_file(&path);
    }
}
