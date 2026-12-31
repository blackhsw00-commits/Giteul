//! 패밀리(.gfa): 파라미터(수식), 참조 평면, 솔리드·보이드, 유형.
//! Revit처럼 형상의 각 면을 참조 평면에 잠그고, 참조 평면 위치를 치수 레이블(수식)로 정한다.
//! 좌표: X 폭, Y 깊이(문·창은 벽 두께 방향), Z 높이. 원점은 바닥 중심.

use crate::formula::Dim;
use crate::i18n::{tr, trf};
use glam::DVec2;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

pub const FORMAT_VERSION: u32 = 2;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum FamilyCategory {
    Component,
    Door,
    Window,
    GenericModel,
    Furniture,
    StructuralColumn,
    StructuralFraming,
    StructuralConnection,
    LightingFixture,
    ElectricalEquipment,
    MechanicalEquipment,
    PlumbingFixture,
    PipeAccessory,
    DuctAccessory,
    SpecialtyEquipment,
    Casework,
    CurtainPanel,
    Entourage,
    SiteComponent,
}

impl FamilyCategory {
    pub const ALL: [FamilyCategory; 19] = [
        Self::Component,
        Self::Door,
        Self::Window,
        Self::GenericModel,
        Self::Furniture,
        Self::StructuralColumn,
        Self::StructuralFraming,
        Self::StructuralConnection,
        Self::LightingFixture,
        Self::ElectricalEquipment,
        Self::MechanicalEquipment,
        Self::PlumbingFixture,
        Self::PipeAccessory,
        Self::DuctAccessory,
        Self::SpecialtyEquipment,
        Self::Casework,
        Self::CurtainPanel,
        Self::Entourage,
        Self::SiteComponent,
    ];

    /// 벽 개구부를 만드는 분류
    pub fn is_opening(self) -> bool {
        matches!(self, Self::Door | Self::Window)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Component => tr("Furniture/Generic", "가구·일반"),
            Self::Door => tr("Door", "문"),
            Self::Window => tr("Window", "창"),
            Self::GenericModel => tr("Generic Model", "일반 모델"),
            Self::Furniture => tr("Furniture", "가구"),
            Self::StructuralColumn => tr("Structural Column", "구조 기둥"),
            Self::StructuralFraming => tr("Structural Framing", "구조 프레임"),
            Self::StructuralConnection => tr("Structural Connection", "구조 접합부"),
            Self::LightingFixture => tr("Lighting Fixture", "조명 기구"),
            Self::ElectricalEquipment => tr("Electrical Equipment", "전기 장비"),
            Self::MechanicalEquipment => tr("Mechanical Equipment", "기계 장비"),
            Self::PlumbingFixture => tr("Plumbing Fixture", "위생 기구"),
            Self::PipeAccessory => tr("Pipe Accessory", "배관 부속"),
            Self::DuctAccessory => tr("Duct Accessory", "덕트 부속"),
            Self::SpecialtyEquipment => tr("Specialty Equipment", "특수 장비"),
            Self::Casework => tr("Casework", "붙박이장"),
            Self::CurtainPanel => tr("Curtain Panel", "커튼월 패널"),
            Self::Entourage => tr("Entourage", "점경"),
            Self::SiteComponent => tr("Site Component", "대지 구성요소"),
        }
    }

    /// IFC4 객체와 PredefinedType
    pub fn ifc(self) -> (&'static str, &'static str) {
        match self {
            Self::Component => ("IFCBUILDINGELEMENTPROXY", "NOTDEFINED"),
            Self::Door => ("IFCDOOR", "DOOR"),
            Self::Window => ("IFCWINDOW", "WINDOW"),
            Self::GenericModel => ("IFCBUILDINGELEMENTPROXY", "NOTDEFINED"),
            Self::Furniture => ("IFCFURNITURE", "NOTDEFINED"),
            Self::StructuralColumn => ("IFCCOLUMN", "COLUMN"),
            Self::StructuralFraming => ("IFCBEAM", "BEAM"),
            Self::StructuralConnection => ("IFCDISCRETEACCESSORY", "NOTDEFINED"),
            Self::LightingFixture => ("IFCLIGHTFIXTURE", "NOTDEFINED"),
            Self::ElectricalEquipment => ("IFCELECTRICDISTRIBUTIONBOARD", "NOTDEFINED"),
            Self::MechanicalEquipment => ("IFCUNITARYEQUIPMENT", "NOTDEFINED"),
            Self::PlumbingFixture => ("IFCSANITARYTERMINAL", "NOTDEFINED"),
            Self::PipeAccessory => ("IFCVALVE", "NOTDEFINED"),
            Self::DuctAccessory => ("IFCDAMPER", "NOTDEFINED"),
            Self::SpecialtyEquipment => ("IFCBUILDINGELEMENTPROXY", "NOTDEFINED"),
            Self::Casework => ("IFCFURNITURE", "NOTDEFINED"),
            Self::CurtainPanel => ("IFCPLATE", "CURTAIN_PANEL"),
            Self::Entourage => ("IFCBUILDINGELEMENTPROXY", "NOTDEFINED"),
            Self::SiteComponent => ("IFCGEOGRAPHICELEMENT", "NOTDEFINED"),
        }
    }

    /// 상자 하나로 시작하는 분류의 틀: (이름, 폭, 깊이, 높이, 재료, 추가 매개변수)
    fn box_template(self) -> (&'static str, f64, f64, f64, Material, &'static [(&'static str, f64)]) {
        match self {
            Self::Component | Self::Door | Self::Window => ("Block", 500.0, 500.0, 500.0, Material::White, &[]),
            Self::GenericModel => ("Block", 500.0, 500.0, 500.0, Material::White, &[]),
            Self::Furniture => ("Cabinet", 800.0, 450.0, 750.0, Material::Wood, &[]),
            Self::StructuralColumn => ("Steel Column", 300.0, 300.0, 3000.0, Material::Concrete, &[]),
            Self::StructuralFraming => ("Framing", 3000.0, 200.0, 400.0, Material::Metal, &[]),
            Self::StructuralConnection => ("Plate Connection", 200.0, 200.0, 20.0, Material::Metal, &[]),
            Self::LightingFixture => ("Luminaire", 600.0, 600.0, 80.0, Material::White, &[("Wattage", 40.0)]),
            Self::ElectricalEquipment => ("Panelboard", 600.0, 200.0, 900.0, Material::Metal, &[("Voltage", 220.0)]),
            Self::MechanicalEquipment => ("Unit", 1200.0, 800.0, 1000.0, Material::Metal, &[]),
            Self::PlumbingFixture => ("Basin", 600.0, 450.0, 200.0, Material::White, &[]),
            Self::PipeAccessory => ("Valve", 200.0, 100.0, 150.0, Material::Metal, &[]),
            Self::DuctAccessory => ("Damper", 400.0, 200.0, 300.0, Material::Metal, &[]),
            Self::SpecialtyEquipment => ("Equipment", 800.0, 600.0, 1200.0, Material::Metal, &[]),
            Self::Casework => ("Base Cabinet", 900.0, 600.0, 850.0, Material::Wood, &[]),
            Self::CurtainPanel => ("Panel", 1500.0, 30.0, 3000.0, Material::Glass, &[]),
            Self::Entourage => ("Figure", 500.0, 300.0, 1700.0, Material::White, &[]),
            Self::SiteComponent => ("Bollard", 200.0, 200.0, 900.0, Material::Concrete, &[]),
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
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct Param {
    pub name: String,
    pub value: f64,
    pub formula: String,
    /// 값의 단위. 저장 값은 mm, mm², mm³이다.
    #[serde(default, skip_serializing_if = "ParamKind::is_length")]
    pub kind: ParamKind,
    /// 배치한 객체마다 값을 바꿀 수 있는 매개변수
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub instance: bool,
    /// 이름을 바꿔도 유지되는 식별자
    #[serde(default, skip_serializing_if = "no_id")]
    pub id: u64,
    /// 문자·URL의 기본값
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// 프로젝트에서 바꿀 수 없는 매개변수
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
    /// 표시 그룹
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Default)]
pub enum ParamKind {
    #[default]
    Length,
    Area,
    Volume,
    Number,
    Angle,
    Integer,
    Text,
    Boolean,
    Material,
    Url,
}

impl ParamKind {
    pub const ALL: [ParamKind; 10] = [
        ParamKind::Length,
        ParamKind::Area,
        ParamKind::Volume,
        ParamKind::Angle,
        ParamKind::Number,
        ParamKind::Integer,
        ParamKind::Boolean,
        ParamKind::Text,
        ParamKind::Material,
        ParamKind::Url,
    ];
    pub fn is_text(self) -> bool {
        matches!(self, ParamKind::Text | ParamKind::Url)
    }
    pub fn dim(self) -> Dim {
        match self {
            ParamKind::Length => Dim(1, 0),
            ParamKind::Area => Dim(2, 0),
            ParamKind::Volume => Dim(3, 0),
            ParamKind::Angle => Dim::ANGLE,
            _ => Dim::NONE,
        }
    }
    /// 종류에 맞는 값으로 정리한다.
    pub fn normalize(self, v: f64) -> f64 {
        match self {
            ParamKind::Integer => v.round(),
            ParamKind::Boolean => {
                if v != 0.0 {
                    1.0
                } else {
                    0.0
                }
            }
            ParamKind::Material => v.round().clamp(0.0, (Material::ALL.len() - 1) as f64),
            _ => v,
        }
    }
    fn is_length(&self) -> bool {
        *self == ParamKind::Length
    }
    pub fn label(self) -> &'static str {
        match self {
            ParamKind::Length => tr("Length", "길이"),
            ParamKind::Area => tr("Area", "면적"),
            ParamKind::Volume => tr("Volume", "체적"),
            ParamKind::Number => tr("Number", "숫자"),
            ParamKind::Angle => tr("Angle", "각도"),
            ParamKind::Integer => tr("Integer", "정수"),
            ParamKind::Text => tr("Text", "문자"),
            ParamKind::Boolean => tr("Yes/No", "예/아니오"),
            ParamKind::Material => tr("Material", "재료"),
            ParamKind::Url => "URL",
        }
    }
    pub fn unit(self) -> &'static str {
        match self {
            ParamKind::Length => "mm",
            ParamKind::Area => "m²",
            ParamKind::Volume => "m³",
            ParamKind::Angle => "°",
            _ => "",
        }
    }
    /// 저장 값 = 화면 값 x scale
    pub fn scale(self) -> f64 {
        match self {
            ParamKind::Area => 1e6,
            ParamKind::Volume => 1e9,
            _ => 1.0,
        }
    }
}

/// 참조 평면. axis 0=X(좌우), 1=Y(앞뒤), 2=Z(높이). expr은 원점에서의 거리 수식.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Plane {
    pub id: u64,
    pub axis: usize,
    pub name: String,
    pub expr: String,
}

/// 여섯 면이 정한 상자 안의 비율 좌표(0~1)로 만드는 형상.
/// profile만 있으면 돌출, top이 있으면 블렌드, path가 있으면 스윕, 둘 다면 스윕 블렌드.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct Section {
    /// 아랫면 단면 [x, y]
    pub profile: Vec<[f64; 2]>,
    /// 윗면 단면. 비어 있으면 아랫면과 같다. 점의 수는 profile과 같다.
    pub top: Vec<[f64; 2]>,
    /// 같은 간격의 높이마다 단면을 옮기는 양 [x, y] (상자 크기 대비). 비어 있으면 곧게.
    pub path: Vec<[f64; 2]>,
    /// 수평 스윕: path는 평면 경로(상자 X·Y 비율), profile은 [가로 0~1, 높이 비율] 수직 단면.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub horizontal: bool,
    /// 수평 스윕 단면의 가로 폭 (상자 X 크기 대비)
    #[serde(skip_serializing_if = "is_zero")]
    pub width: f64,
    /// 단면 점을 참조 평면에 구속: (점 번호, 0=X 1=Y, 평면 id). 수직 형상에만 적용한다.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub locks: Vec<(usize, usize, u64)>,
    /// 단면 점 사이의 기하 구속. 수직 형상에만 적용한다.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<crate::constraint::Constraint>,
    /// 윗면 단면 점의 구속
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub top_constraints: Vec<crate::constraint::Constraint>,
    /// 윗면 단면 점을 참조 평면에 구속: (점 번호, 0=X 1=Y, 평면 id)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub top_locks: Vec<(usize, usize, u64)>,
    /// 윗면 점이 아랫면 대응점을 따라간다: (윗면 점, 아랫면 점). 저장한 두 점의 차이는 유지한다.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub top_links: Vec<(usize, usize)>,
    /// 경로 점의 구속 (점 번호는 path의 번호)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub path_constraints: Vec<crate::constraint::Constraint>,
    /// 경로 점을 참조 평면에 연결: (점 번호, 0=X 1=Y, 평면 id)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub path_locks: Vec<(usize, usize, u64)>,
    /// 단면을 상자 중심에서 돌리는 각도 (도). 점 좌표와 구속은 돌리기 전 값이다.
    #[serde(skip_serializing_if = "is_zero")]
    pub turn: f64,
}

/// 비율 좌표의 단면들을 실제 크기에서 돌린다. 상자를 벗어나면 중심 기준으로 줄여 넣는다.
fn turn_rings(rings: [&mut Vec<[f64; 2]>; 2], size: [f64; 2], degrees: f64) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let mut reach = 0.5f64;
    let [first, second] = rings;
    for p in first.iter_mut().chain(second.iter_mut()) {
        let (x, y) = ((p[0] - 0.5) * size[0], (p[1] - 0.5) * size[1]);
        *p = [(x * cos - y * sin) / size[0], (x * sin + y * cos) / size[1]];
        reach = reach.max(p[0].abs()).max(p[1].abs());
    }
    for p in first.iter_mut().chain(second.iter_mut()) {
        *p = [0.5 + p[0] * 0.5 / reach, 0.5 + p[1] * 0.5 / reach];
    }
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

impl Section {
    /// L자 단면
    pub fn extrusion() -> Self {
        Section { profile: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 0.4], [0.4, 0.4], [0.4, 1.0], [0.0, 1.0]], ..Default::default() }
    }
    fn square() -> Vec<[f64; 2]> {
        vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]
    }
    pub fn blend() -> Self {
        Section { profile: Self::square(), top: vec![[0.25, 0.25], [0.75, 0.25], [0.75, 0.75], [0.25, 0.75]], ..Default::default() }
    }
    pub fn sweep() -> Self {
        Section { profile: Self::square(), path: vec![[0.0, 0.0], [0.5, 0.0], [0.5, 0.0]], ..Default::default() }
    }
    pub fn swept_blend() -> Self {
        Section { path: Self::sweep().path, ..Self::blend() }
    }
    /// ㄱ자 경로를 따라가는 몰딩
    pub fn horizontal_sweep() -> Self {
        Section {
            profile: Self::extrusion().profile,
            path: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]],
            horizontal: true,
            width: 0.1,
            ..Default::default()
        }
    }
    /// 단면에 점을 끼운다. 윗면은 점의 수를 맞추고, 구속의 점 번호를 옮긴다.
    pub fn insert_point(&mut self, at: usize, point: [f64; 2]) {
        let at = at.min(self.profile.len());
        self.profile.insert(at, point);
        if !self.top.is_empty() {
            let (a, b) = (self.top[(at + self.top.len() - 1) % self.top.len()], self.top[at % self.top.len()]);
            self.top.insert(at, [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]);
        }
        for l in self.locks.iter_mut().chain(&mut self.top_locks).filter(|l| l.0 >= at) {
            l.0 += 1;
        }
        for l in &mut self.top_links {
            l.0 += usize::from(l.0 >= at);
            l.1 += usize::from(l.1 >= at);
        }
        crate::constraint::point_inserted(&mut self.constraints, at);
        crate::constraint::point_inserted(&mut self.top_constraints, at);
    }

    /// 경로에 점을 끼운 뒤 구속과 평면 연결의 점 번호를 옮긴다.
    pub fn path_inserted(&mut self, at: usize) {
        self.path_locks.iter_mut().filter(|l| l.0 >= at).for_each(|l| l.0 += 1);
        crate::constraint::point_inserted(&mut self.path_constraints, at);
    }

    pub fn path_removed(&mut self, at: usize) {
        self.path_locks.retain(|l| l.0 != at);
        self.path_locks.iter_mut().filter(|l| l.0 > at).for_each(|l| l.0 -= 1);
        crate::constraint::point_removed(&mut self.path_constraints, at);
    }

    /// 경로 방향을 뒤집는다. 구속과 연결은 같은 점을 따라간다.
    pub fn reverse_path(&mut self) {
        let last = self.path.len().saturating_sub(1);
        self.path.reverse();
        self.path_locks.iter_mut().for_each(|l| l.0 = last.saturating_sub(l.0));
        for c in &mut self.path_constraints {
            // 구간 각도는 방향이 있으므로 두 점의 순서를 바꿔 같은 각도를 지킨다.
            if let crate::constraint::Constraint::Direction(a, b, _) = c {
                std::mem::swap(a, b);
            }
            c.points_mut().into_iter().for_each(|i| *i = last.saturating_sub(*i));
        }
    }

    pub fn remove_point(&mut self, at: usize) {
        if self.profile.len() <= 3 || at >= self.profile.len() {
            return;
        }
        self.profile.remove(at);
        if at < self.top.len() {
            self.top.remove(at);
        }
        self.locks.retain(|l| l.0 != at);
        self.top_locks.retain(|l| l.0 != at);
        for l in self.locks.iter_mut().chain(&mut self.top_locks).filter(|l| l.0 > at) {
            l.0 -= 1;
        }
        self.top_links.retain(|l| l.0 != at && l.1 != at);
        for l in &mut self.top_links {
            l.0 -= usize::from(l.0 > at);
            l.1 -= usize::from(l.1 > at);
        }
        crate::constraint::point_removed(&mut self.constraints, at);
        crate::constraint::point_removed(&mut self.top_constraints, at);
    }

    /// 높이에 따라 단면이 변하지 않는지 (보이드로 자를 수 있다)
    pub fn prismatic(&self) -> bool {
        self.top.is_empty() && self.path.is_empty()
    }
    /// 윗면 연결과 잠금의 문제. 점의 수, 순서, 중복, 연결과 잠금이 겹친 것을 구분한다.
    pub fn link_error(&self) -> Option<String> {
        if self.top_links.is_empty() && self.top_locks.is_empty() {
            return None;
        }
        let (n, m) = (self.profile.len(), self.top.len());
        if m == 0 {
            return Some(tr("This shape has no top profile", "윗면 단면이 없는 형상입니다").into());
        }
        if n != m {
            return Some(trf!(
                "Base and top profiles differ in point count ({n} and {m})",
                "아랫면과 윗면의 점 수가 다릅니다 ({n}개, {m}개)"
            ));
        }
        let mut shift = None;
        for (i, &(t, b)) in self.top_links.iter().enumerate() {
            let (top, base) = (t + 1, b + 1);
            if t >= n || b >= n {
                return Some(trf!("Top link P{top}-P{base}: no such point", "윗면 연결 P{top}-P{base}: 점이 없습니다"));
            }
            if self.top_links[..i].iter().any(|l| l.0 == t || l.1 == b) {
                return Some(trf!("Top link P{top}-P{base}: duplicate connection", "윗면 연결 P{top}-P{base}: 중복 연결입니다"));
            }
            let step = (b + n - t) % n;
            if *shift.get_or_insert(step) != step {
                return Some(trf!("Top link P{top}-P{base}: point order differs", "윗면 연결 P{top}-P{base}: 점 순서가 다릅니다"));
            }
            if self.top_locks.iter().any(|l| l.0 == t) {
                return Some(trf!(
                    "Top point P{top} is both linked and locked (over-constrained)",
                    "윗면 점 P{top}이 연결과 잠금을 함께 가집니다 (과구속)"
                ));
            }
        }
        None
    }

    /// 연결한 윗면 점을 풀어 놓은 아랫면에 맞춘다. stored는 풀기 전의 단면이다.
    fn follow_links(&mut self, stored: &Section) {
        for &(t, b) in &self.top_links {
            let (Some(&base), Some(&was), Some(&own)) = (self.profile.get(b), stored.profile.get(b), stored.top.get(t)) else {
                continue;
            };
            if let Some(p) = self.top.get_mut(t) {
                *p = [base[0] + own[0] - was[0], base[1] + own[1] - was[1]];
            }
        }
    }

    /// 윗면에서 값이 정해진 좌표: 평면에 잠긴 축과 아랫면에 연결한 점
    fn top_fixed(&self) -> Vec<(usize, usize)> {
        let locked = self.top_locks.iter().map(|l| (l.0, l.1));
        locked.chain(self.top_links.iter().flat_map(|l| [(l.0, 0), (l.0, 1)])).collect()
    }

    pub fn valid(&self) -> bool {
        self.profile.len() >= 3
            && (self.top.is_empty() || self.top.len() == self.profile.len())
            && self.path.len() != 1
            && self.turn.is_finite()
            && (!self.horizontal || (self.path.len() >= 2 && self.width > 0.0 && self.width <= 10.0))
            && self.profile.iter().chain(&self.top).chain(&self.path).flatten().all(|v| v.is_finite() && v.abs() <= 10.0)
    }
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
    /// 회전 단면 점의 구속 (가로 = 반지름, 세로 = 높이)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<crate::constraint::Constraint>,
    /// 모서리 깎기 크기(mm)와 분할 수. 분할 1은 모따기, 2 이상은 둥근 모서리.
    #[serde(default)]
    pub chamfer: f64,
    #[serde(default)]
    pub segments: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<Section>,
    /// 재료를 정하는 재료 매개변수 이름
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub material_param: String,
    /// 0이면 숨기는 수식. 비어 있으면 항상 보인다.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub visible: String,
    /// 앞의 솔리드와의 결합 방식 (보이드는 void를 쓴다)
    #[serde(default, skip_serializing_if = "SolidOp::is_add")]
    pub op: SolidOp,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Default)]
pub enum SolidOp {
    /// 따로 더한다.
    #[default]
    Add,
    /// 합집합: 겹치는 부분을 한 번만 남긴다.
    Union,
    /// 교집합: 앞의 형상에서 이 솔리드와 겹치는 부분만 남긴다.
    Intersect,
}

impl SolidOp {
    pub const ALL: [SolidOp; 3] = [SolidOp::Add, SolidOp::Union, SolidOp::Intersect];
    fn is_add(&self) -> bool {
        *self == SolidOp::Add
    }
    pub fn label(self) -> &'static str {
        match self {
            SolidOp::Add => tr("Add", "추가"),
            SolidOp::Union => tr("Union", "합집합"),
            SolidOp::Intersect => tr("Intersect", "교집합"),
        }
    }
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

fn no_id(v: &u64) -> bool {
    *v == 0
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct TypeDef {
    /// 이름을 바꿔도 배치한 객체가 유형을 잃지 않게 하는 번호. 0이면 아직 없음.
    #[serde(default, skip_serializing_if = "no_id")]
    pub id: u64,
    pub name: String,
    pub values: Vec<(String, f64)>,
    /// 문자·URL 매개변수의 유형별 값
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub texts: Vec<(String, String)>,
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
    /// 배치할 때 필요한 호스트
    #[serde(default, skip_serializing_if = "crate::host::HostType::is_free")]
    pub host: crate::host::HostType,
    /// 경사 호스트 면에 놓을 때의 자세
    #[serde(default, skip_serializing_if = "crate::host::HostAlign::is_vertical")]
    pub host_align: crate::host::HostAlign,
    /// 등간격(EQ) 구속: 순서대로 놓인 평면 id
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub equal_spacing: Vec<Vec<u64>>,
    /// 파일 경로와 무관한 식별자와 개정 번호
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub uid: String,
    #[serde(default, skip_serializing_if = "no_id")]
    pub revision: u64,
    /// 중첩 패밀리의 정의와 배치
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Family>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nested: Vec<crate::nested::Nested>,
    /// 이 버전이 모르는 항목은 그대로 보존한다.
    #[serde(flatten)]
    pub extra: std::collections::BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq)]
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
    /// 보이드에 잘리기 전의 상자 [최소, 최대]. 단면 비율 좌표의 기준.
    pub frame: [[f64; 3]; 2],
    /// 참조 평면 구속을 적용한 단면
    pub section: Option<Section>,
    /// 상자가 아닌 수직 보이드의 평면 다각형. 이 마디의 높이 전체를 뚫는다.
    pub cuts: Vec<Vec<[f64; 2]>>,
    /// 원기둥 솔리드의 평면 원. 보이드가 있으면 이 다각형에서 뺀다.
    pub outline: Option<Vec<[f64; 2]>>,
    /// 곡면 형상을 불리언 연산을 위해 높이별로 나눈 마디. outline을 그대로 세운다.
    pub sliced: bool,
    /// 구속을 푼 회전 단면
    pub profile: Vec<[f64; 2]>,
}

/// 단면 형상의 한 마디: 아랫면, 윗면, 아래·위 높이
pub type Slice = (Vec<[f64; 2]>, Vec<[f64; 2]>, f64, f64);

/// 평면 경로를 따라가는 수직 단면. 단면을 높이별 사다리꼴 띠로 나누고 경로의 각 구간을 모서리에서 맞댄다.
fn horizontal_slices([lo, hi]: [[f64; 3]; 2], section: &Section) -> Vec<Slice> {
    let size = [0, 1, 2].map(|i| hi[i] - lo[i]);
    let mut path: Vec<[f64; 2]> = section.path.iter().map(|p| [lo[0] + size[0] * p[0], lo[1] + size[1] * p[1]]).collect();
    path.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]) < 0.5);
    if path.len() < 2 {
        return vec![];
    }
    let normal = |a: [f64; 2], b: [f64; 2]| {
        let (x, y) = (b[0] - a[0], b[1] - a[1]);
        let l = x.hypot(y);
        [-y / l, x / l]
    };
    // 꼭짓점의 마이터 방향 (길이를 곱하면 간격이 유지된다). 급한 꺾임은 늘어남을 제한한다.
    let miter: Vec<[f64; 2]> = (0..path.len())
        .map(|i| {
            let before = (i > 0).then(|| normal(path[i - 1], path[i]));
            let after = (i + 1 < path.len()).then(|| normal(path[i], path[i + 1]));
            let (a, b) = (before.or(after).unwrap_or([0.0, 1.0]), after.or(before).unwrap_or([0.0, 1.0]));
            let k = 1.0 / (1.0 + a[0] * b[0] + a[1] * b[1]).max(0.2);
            [(a[0] + b[0]) * k, (a[1] + b[1]) * k]
        })
        .collect();
    let width = section.width * size[0];
    let n = section.profile.len();
    let mut heights: Vec<f64> = section.profile.iter().map(|p| p[1]).collect();
    heights.sort_by(f64::total_cmp);
    heights.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    let mut out = Vec::new();
    for band in heights.windows(2) {
        let (h0, h1) = (band[0], band[1]);
        // 띠를 지나는 변: (아래 u, 위 u)
        let mut edges: Vec<(f64, f64)> = (0..n)
            .filter_map(|k| {
                let (a, b) = (section.profile[k], section.profile[(k + 1) % n]);
                let spans = a[1].min(b[1]) <= h0 + 1e-9 && a[1].max(b[1]) >= h1 - 1e-9;
                let u = |h: f64| a[0] + (b[0] - a[0]) * (h - a[1]) / (b[1] - a[1]);
                spans.then(|| (u(h0), u(h1)))
            })
            .collect();
        edges.sort_by(|a, b| (a.0 + a.1).total_cmp(&(b.0 + b.1)));
        for pair in edges.chunks_exact(2) {
            for i in 0..path.len() - 1 {
                let at = |i: usize, u: f64| {
                    let d = (u - 0.5) * width;
                    [path[i][0] + miter[i][0] * d, path[i][1] + miter[i][1] * d]
                };
                let quad = |l: f64, r: f64| vec![at(i, l), at(i + 1, l), at(i + 1, r), at(i, r)];
                out.push((quad(pair[0].0, pair[1].0), quad(pair[0].1, pair[1].1), lo[2] + size[2] * h0, lo[2] + size[2] * h1));
            }
        }
    }
    out
}

/// 다각형에서 축 방향으로 limit의 한쪽만 남긴다.
fn clip(points: Vec<[f64; 2]>, axis: usize, limit: f64, sign: f64) -> Vec<[f64; 2]> {
    let keep = |q: [f64; 2]| (q[axis] - limit) * sign >= -1e-9;
    let mut out = Vec::new();
    for i in 0..points.len() {
        let (a, b) = (points[i], points[(i + 1) % points.len()]);
        if keep(a) {
            out.push(a);
        }
        if keep(a) != keep(b) {
            let t = (limit - a[axis]) / (b[axis] - a[axis]);
            out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        }
    }
    out.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6);
    out
}

/// 상자가 아닌 수직 보이드(압출 단면, 원기둥)의 평면 다각형
fn rectangle(min: [f64; 3], max: [f64; 3]) -> Vec<[f64; 2]> {
    vec![[min[0], min[1]], [max[0], min[1]], [max[0], max[1]], [min[0], max[1]]]
}

/// 마디 목록과 교차하는 부분만 남긴다. 교집합은 바깥 영역을 잘라내는 것과 같다.
fn intersect(blocks: &[Block], cutters: &[(Block, Option<Vec<[f64; 2]>>)]) -> Result<Vec<Block>, String> {
    let mut out = Vec::new();
    for (cut, ring) in cutters {
        let ring: Vec<DVec2> = ring.clone().unwrap_or_else(|| rectangle(cut.min, cut.max)).iter().map(|p| DVec2::from_array(*p)).collect();
        let (mut lo, mut hi) = (DVec2::from_array([cut.min[0], cut.min[1]]), DVec2::from_array([cut.max[0], cut.max[1]]));
        for b in blocks {
            lo = lo.min(DVec2::new(b.min[0], b.min[1]));
            hi = hi.max(DVec2::new(b.max[0], b.max[1]));
        }
        let (lo, hi) = (lo - DVec2::splat(100.0), hi + DVec2::splat(100.0));
        let big = [lo, DVec2::new(hi.x, lo.y), hi, DVec2::new(lo.x, hi.y)];
        let outside: Vec<Vec<[f64; 2]>> =
            crate::cut::difference(&big, &[ring])?.into_iter().map(|p| p.ring.iter().map(|q| q.to_array()).collect()).collect();
        for b in blocks {
            let (z0, z1) = (b.min[2].max(cut.min[2]), b.max[2].min(cut.max[2]));
            let apart = (0..2).any(|i| cut.max[i] <= b.min[i] + OVERLAP || cut.min[i] >= b.max[i] - OVERLAP);
            if z1 - z0 <= OVERLAP || apart {
                continue;
            }
            let mut part = b.clone();
            (part.min[2], part.max[2], part.chamfer) = (z0, z1, 0.0);
            part.cuts.extend(outside.iter().cloned());
            out.push(part);
        }
    }
    Ok(out)
}

fn void_ring(s: &Solid, b: &Block) -> Option<Vec<[f64; 2]>> {
    let [lo, hi] = b.frame;
    let size = [hi[0] - lo[0], hi[1] - lo[1]];
    if let Some(section) = b.section.as_ref().filter(|x| x.valid() && x.prismatic() && !x.horizontal) {
        return Some(section.profile.iter().map(|p| [lo[0] + size[0] * p[0], lo[1] + size[1] * p[1]]).collect());
    }
    // 반지름이 일정한 회전 형상은 원기둥이다.
    let ratio = s.profile.first()?[0];
    if s.profile.len() < 2 || s.profile.iter().any(|p| (p[0] - ratio).abs() > 1e-9) {
        return None;
    }
    let point = |i: usize| {
        let a = std::f64::consts::TAU * i as f64 / 32.0;
        [lo[0] + size[0] / 2.0 * (1.0 + ratio * a.cos()), lo[1] + size[1] / 2.0 * (1.0 + ratio * a.sin())]
    };
    Some((0..32).map(point).collect())
}

/// 높이에 따라 달라지는 보이드를 나누는 마디 수
const VOID_SLICES: usize = 16;

/// 회전 형상(원뿔·구)과 블렌드·스윕 보이드를 높이별 마디로 근사한다. 마디마다 가운데 높이의 단면을 쓴다.
fn sliced_void(s: &Solid, b: &Block) -> Vec<(Block, Option<Vec<[f64; 2]>>)> {
    let cutter = |ring: Vec<[f64; 2]>, z0: f64, z1: f64| {
        let mut slice = b.clone();
        for i in 0..2 {
            slice.min[i] = ring.iter().map(|p| p[i]).fold(f64::MAX, f64::min);
            slice.max[i] = ring.iter().map(|p| p[i]).fold(f64::MIN, f64::max);
        }
        (slice.min[2], slice.max[2]) = (z0, z1);
        (slice, Some(ring))
    };
    if let Some(section) = b.section.as_ref() {
        if !section.valid() {
            return vec![];
        }
        let slices = b.slices(section);
        let count = slices.len().max(1);
        return slices
            .iter()
            .flat_map(|(low, high, z0, z1)| {
                let steps = if low == high { 1 } else { (VOID_SLICES / count).max(4) };
                (0..steps).map(move |i| {
                    let t = (i as f64 + 0.5) / steps as f64;
                    let ring = low.iter().zip(high).map(|(p, q)| [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]).collect();
                    let height = |i: usize| z0 + (z1 - z0) * i as f64 / steps as f64;
                    cutter(ring, height(i), height(i + 1))
                })
            })
            .collect();
    }
    let [lo, hi] = b.frame;
    let size = [hi[0] - lo[0], hi[1] - lo[1]];
    let at = |p: [f64; 2]| [lo[0] + size[0] * p[0], lo[1] + size[1] * p[1]];
    let ring = |t: f64| -> Option<Vec<[f64; 2]>> {
        // 회전 단면: (반지름 비율, 높이 비율)
        let radius = s.profile.windows(2).find_map(|w| {
            let ([r0, h0], [r1, h1]) = (w[0], w[1]);
            (h0.min(h1) <= t && t <= h0.max(h1) && (h1 - h0).abs() > 1e-9).then(|| r0 + (r1 - r0) * (t - h0) / (h1 - h0))
        })?;
        let point = |i: usize| {
            let a = std::f64::consts::TAU * i as f64 / 32.0;
            at([0.5 + radius / 2.0 * a.cos(), 0.5 + radius / 2.0 * a.sin()])
        };
        (radius > 0.01).then(|| (0..32).map(point).collect())
    };
    let height = |i: usize| b.min[2] + (b.max[2] - b.min[2]) * i as f64 / VOID_SLICES as f64;
    (0..VOID_SLICES).filter_map(|i| Some(cutter(ring((i as f64 + 0.5) / VOID_SLICES as f64)?, height(i), height(i + 1)))).collect()
}

/// 이보다 얇게 겹치면 맞닿은 것으로 본다 (mm).
const OVERLAP: f64 = 1e-6;

impl Block {
    fn overlaps(&self, cut: &Block) -> bool {
        (0..3).all(|i| cut.max[i] > self.min[i] + OVERLAP && cut.min[i] < self.max[i] - OVERLAP)
    }

    /// 수직 다각형 보이드로 뚫는다. 높이가 겹치는 마디에만 구멍을 남긴다.
    fn pierce(&self, cut: &Block, ring: &[[f64; 2]]) -> Vec<Block> {
        if (self.round && self.outline.is_none()) || !self.overlaps(cut) {
            return vec![self.clone()];
        }
        let mut out = Vec::new();
        let mut middle = Block { chamfer: 0.0, ..self.clone() };
        if cut.min[2] > middle.min[2] + OVERLAP {
            let mut below = middle.clone();
            below.max[2] = cut.min[2];
            middle.min[2] = cut.min[2];
            out.push(below);
        }
        if cut.max[2] < middle.max[2] - OVERLAP {
            let mut above = middle.clone();
            above.min[2] = cut.max[2];
            middle.max[2] = cut.max[2];
            out.push(above);
        }
        middle.cuts.push(ring.to_vec());
        out.push(middle);
        out
    }

    /// 단면 형상을 패밀리 좌표의 마디로 나눈다.
    pub fn slices(&self, section: &Section) -> Vec<Slice> {
        if section.horizontal {
            return horizontal_slices(self.frame, section);
        }
        let [lo, hi] = self.frame;
        let size = [hi[0] - lo[0], hi[1] - lo[1]];
        let count = section.path.len().max(2);
        let ring = |i: usize| -> Vec<[f64; 2]> {
            let t = i as f64 / (count - 1) as f64;
            let shift = section.path.get(i).copied().unwrap_or([0.0, 0.0]);
            section
                .profile
                .iter()
                .enumerate()
                .map(|(k, p)| {
                    let q = section.top.get(k).unwrap_or(p);
                    [0, 1].map(|a| lo[a] + size[a] * (p[a] + (q[a] - p[a]) * t + shift[a]))
                })
                .collect()
        };
        if section.prismatic() {
            // 보이드가 남긴 영역만 만든다.
            let mut points = ring(0);
            for (axis, limit, sign) in [(0, self.min[0], 1.0), (0, self.max[0], -1.0), (1, self.min[1], 1.0), (1, self.max[1], -1.0)] {
                points = clip(points, axis, limit, sign);
            }
            let area: f64 = (0..points.len())
                .map(|i| {
                    let (a, b) = (points[i], points[(i + 1) % points.len()]);
                    a[0] * b[1] - a[1] * b[0]
                })
                .sum();
            return if points.len() < 3 || area.abs() < 1.0 { vec![] } else { vec![(points.clone(), points, self.min[2], self.max[2])] };
        }
        let height = (hi[2] - lo[2]) / (count - 1) as f64;
        (0..count - 1).map(|i| (ring(i), ring(i + 1), lo[2] + height * i as f64, lo[2] + height * (i + 1) as f64)).collect()
    }

    #[cfg(test)]
    pub fn volume(&self) -> f64 {
        (0..3).map(|i| self.max[i] - self.min[i]).product()
    }
    /// 직육면체에서 cut을 뺀 나머지 (최대 6조각)
    fn subtract(&self, cut: &Block) -> Vec<Block> {
        // 곡면 형상은 보이드로 자르지 않는다.
        if self.round || !self.overlaps(cut) {
            return vec![self.clone()];
        }
        let mut out = Vec::new();
        let mut rest = Block { chamfer: 0.0, ..self.clone() };
        for i in 0..3 {
            if cut.min[i] > rest.min[i] + OVERLAP {
                let mut piece = rest.clone();
                piece.max[i] = cut.min[i];
                out.push(piece);
                rest.min[i] = cut.min[i];
            }
            if cut.max[i] < rest.max[i] - OVERLAP {
                let mut piece = rest.clone();
                piece.min[i] = cut.max[i];
                out.push(piece);
                rest.max[i] = cut.max[i];
            }
        }
        out
    }
}

// ---------------------------------------------------------------- 수식

pub use crate::formula::evaluate;

impl Family {
    /// done에는 계산을 마친 값을 넣어, 서로 여러 번 참조하는 수식도 한 번씩만 계산한다.
    fn resolve(&self, name: &str, ty: Option<&TypeDef>, stack: &mut Vec<String>, done: &mut HashMap<String, f64>) -> Result<f64, String> {
        if let Some(v) = done.get(name) {
            return Ok(*v);
        }
        let p =
            self.params.iter().find(|p| p.name == name).ok_or_else(|| trf!("Parameter '{name}' not found", "파라미터 '{name}' 없음"))?;
        if p.kind.is_text() && !stack.is_empty() {
            return Err(trf!("Text parameter '{name}' cannot be used in a formula", "문자 매개변수 '{name}'은 수식에 쓸 수 없습니다"));
        }
        let v = if p.kind.is_text() {
            0.0
        } else if p.formula.trim().is_empty() {
            ty.and_then(|t| t.values.iter().find(|v| v.0 == name)).map_or(p.value, |v| v.1)
        } else {
            if let Some(start) = stack.iter().position(|n| n == name) {
                let chain = stack[start..].iter().map(String::as_str).chain([name]).collect::<Vec<_>>().join(" → ");
                return Err(trf!("Formula of '{name}' refers to itself: {chain}", "'{name}' 수식이 자기 자신을 참조합니다: {chain}"));
            }
            if stack.len() >= 200 {
                return Err(tr("Formula chain is too long", "수식의 연결이 너무 깁니다").into());
            }
            stack.push(name.to_string());
            let v = evaluate(&p.formula, &mut |n| self.resolve(n, ty, stack, done));
            stack.pop();
            v.map_err(|e| if stack.is_empty() { format!("{name}: {e}") } else { e })?
        };
        let v = p.kind.normalize(v);
        done.insert(name.to_string(), v);
        Ok(v)
    }

    /// 유형의 모든 파라미터 값
    pub fn values(&self, ty: Option<&TypeDef>) -> Result<HashMap<String, f64>, String> {
        let mut done = HashMap::new();
        for p in &self.params {
            self.resolve(&p.name, ty, &mut Vec::new(), &mut done)?;
        }
        Ok(done)
    }

    /// 매개변수 값으로 수식 하나를 계산한다.
    pub fn value_of(&self, expr: &str, ty: Option<&TypeDef>) -> Result<f64, String> {
        let values = self.values(ty)?;
        evaluate(expr, &mut |n| values.get(n).copied().ok_or_else(|| trf!("Parameter '{n}' not found", "파라미터 '{n}' 없음")))
    }

    fn solid_material(&self, s: &Solid, ty: Option<&TypeDef>) -> Material {
        if s.material_param.is_empty() {
            return s.material;
        }
        let value = self.values(ty).ok().and_then(|v| v.get(&s.material_param).copied());
        value.and_then(|v| Material::ALL.get(v as usize).copied()).unwrap_or(s.material)
    }

    /// 문자·URL 매개변수의 값
    pub fn text_of(&self, ty: Option<&TypeDef>, name: &str) -> String {
        ty.and_then(|t| t.texts.iter().find(|v| v.0 == name))
            .map(|v| v.1.clone())
            .or_else(|| self.params.iter().find(|p| p.name == name).map(|p| p.text.clone()))
            .unwrap_or_default()
    }

    /// 수식의 단위가 맞는지 확인한다. 이미 저장된 프로젝트의 형상 계산에는 영향을 주지 않는다.
    pub fn check_units(&self) -> Result<(), String> {
        let check = |label: &str, expr: &str, want: Option<Dim>| -> Result<(), String> {
            if expr.trim().is_empty() {
                return Ok(());
            }
            let parsed = crate::formula::parse(expr).map_err(|e| format!("{label}: {e}"))?;
            let got = crate::formula::dim(&parsed, &mut |n| {
                let plane = self.planes.iter().any(|p| p.name == n).then_some(Dim(1, 0));
                self.params
                    .iter()
                    .find(|p| p.name == n)
                    .map(|p| p.kind.dim())
                    .or(plane)
                    .ok_or_else(|| trf!("Parameter '{n}' not found", "파라미터 '{n}' 없음"))
            })
            .map_err(|e| format!("{label}: {e}"))?;
            match want {
                Some(want) if got != Dim::NONE && got != want => Err(format!(
                    "{label}: {}",
                    trf!("Result is {} but {} is expected", "결과는 {}인데 {}이어야 합니다", got.label(), want.label())
                )),
                _ => Ok(()),
            }
        };
        for p in self.params.iter().filter(|p| !p.kind.is_text()) {
            check(&p.name, &p.formula, Some(p.kind.dim()))?;
        }
        for plane in &self.planes {
            check(&plane.name, &plane.expr, Some(Dim(1, 0)))?;
        }
        for s in &self.solids {
            check(&s.name, &s.visible, None)?;
            let of_section = s.section.iter().flat_map(|x| x.constraints.iter().chain(&x.top_constraints).chain(&x.path_constraints));
            for c in of_section.chain(&s.constraints) {
                let mut c = c.clone();
                use crate::constraint::Constraint as C;
                let want = if matches!(c, C::Angle(..) | C::Direction(..)) { Dim::ANGLE } else { Dim(1, 0) };
                if let Some(expr) = c.expr() {
                    check(&s.name, expr, Some(want))?;
                }
            }
        }
        for n in &self.nested {
            for expr in [&n.x, &n.y, &n.z] {
                check(&n.name, expr, Some(Dim(1, 0)))?;
            }
            check(&n.name, &n.angle, Some(Dim::ANGLE))?;
            check(&n.name, &n.visible, None)?;
            let child = self.child(&n.child);
            for (param, expr) in &n.links {
                let want = child.and_then(|c| c.params.iter().find(|p| p.name == *param)).map(|p| p.kind.dim());
                check(&n.name, expr, want)?;
            }
        }
        Ok(())
    }

    /// 최소·최대 범위를 벗어난 값
    pub fn check_range(&self, ty: Option<&TypeDef>) -> Result<(), String> {
        let values = self.values(ty)?;
        for p in &self.params {
            let v = values.get(&p.name).copied().unwrap_or(p.value);
            let scale = p.kind.scale();
            if p.min.is_some_and(|m| v < m - 1e-9) || p.max.is_some_and(|m| v > m + 1e-9) {
                let shown = |x: Option<f64>| x.map_or_else(|| "-".to_string(), |x| format!("{}", x / scale));
                return Err(trf!(
                    "{}: {} is outside the range {} to {}",
                    "{}: {} 값이 범위 {}~{}를 벗어났습니다",
                    p.name,
                    v / scale,
                    shown(p.min),
                    shown(p.max)
                ));
            }
        }
        Ok(())
    }

    /// 매개변수 이름을 바꾸고 모든 참조를 함께 고친다.
    pub fn rename_param(&mut self, old: &str, new: &str) -> Result<(), String> {
        let valid = new.chars().next().is_some_and(|c| c.is_alphabetic()) && new.chars().all(|c| c.is_alphanumeric() || c == '_');
        if !valid || self.params.iter().any(|p| p.name == new) || !self.params.iter().any(|p| p.name == old) {
            return Err(tr("Invalid or duplicate parameter name", "잘못되었거나 중복된 파라미터 이름입니다").into());
        }
        let fix = |text: &mut String| *text = crate::formula::rename(text, old, new);
        let named = |text: &mut String| {
            if text == old {
                *text = new.to_string();
            }
        };
        for p in &mut self.params {
            fix(&mut p.formula);
            named(&mut p.name);
        }
        self.planes.iter_mut().for_each(|p| fix(&mut p.expr));
        for s in &mut self.solids {
            let of_section =
                s.section.iter_mut().flat_map(|x| x.constraints.iter_mut().chain(&mut x.top_constraints).chain(&mut x.path_constraints));
            for c in of_section.chain(&mut s.constraints) {
                if let Some(expr) = c.expr() {
                    fix(expr);
                }
            }
            fix(&mut s.visible);
            named(&mut s.material_param);
        }
        for n in &mut self.nested {
            [&mut n.x, &mut n.y, &mut n.z, &mut n.angle, &mut n.visible].into_iter().for_each(fix);
            n.links.iter_mut().for_each(|l| fix(&mut l.1));
        }
        for t in &mut self.types {
            t.values.iter_mut().for_each(|v| named(&mut v.0));
            t.texts.iter_mut().for_each(|v| named(&mut v.0));
        }
        Ok(())
    }

    /// 유형 값 위에 객체별 값을 덮어쓴다. 인스턴스 매개변수만 받는다.
    pub fn with_instance(&self, ty: Option<&TypeDef>, values: &std::collections::BTreeMap<String, f64>) -> TypeDef {
        let mut out = ty.cloned().unwrap_or(TypeDef { id: 0, name: String::new(), values: vec![], ..Default::default() });
        for (name, value) in values {
            if !self.is_instance(name) {
                continue;
            }
            match out.values.iter_mut().find(|v| v.0 == *name) {
                Some(v) => v.1 = *value,
                None => out.values.push((name.clone(), *value)),
            }
        }
        out
    }

    /// 객체별로 바꿀 수 있는지. 문·창의 폭과 높이는 벽 개구부와 맞아야 하므로 유형 값만 쓴다.
    pub fn is_instance(&self, name: &str) -> bool {
        let opening = self.category.is_opening() && ["Width", "Height", "폭", "높이"].contains(&name);
        !opening && self.params.iter().any(|p| p.name == name && p.instance && !p.read_only && p.formula.trim().is_empty())
    }

    /// 번호가 없는 유형에 번호를 붙인다.
    pub fn ensure_type_ids(&mut self) {
        for i in 0..self.types.len() {
            if self.types[i].id == 0 {
                self.next_id += 1;
                self.types[i].id = self.next_id;
            }
        }
        for i in 0..self.params.len() {
            if self.params[i].id == 0 {
                self.next_id += 1;
                self.params[i].id = self.next_id;
            }
        }
    }

    /// 평면 수식은 매개변수와 다른 평면의 이름(글자·숫자·_로 된 이름)을 참조할 수 있다.
    pub fn plane_positions(&self, ty: Option<&TypeDef>) -> Result<HashMap<u64, f64>, String> {
        let values = self.values(ty)?;
        let mut done = HashMap::new();
        for plane in &self.planes {
            self.plane_position(plane, &values, &mut Vec::new(), &mut done)?;
        }
        // 등간격: 첫 평면과 끝 평면 사이에 안쪽 평면을 고르게 놓는다.
        let mut spaced = std::collections::HashSet::new();
        for chain in &self.equal_spacing {
            let at: Vec<f64> = chain.iter().filter_map(|id| done.get(id).copied()).collect();
            if at.len() != chain.len() || chain.len() < 3 {
                return Err(tr("Invalid equal spacing constraint", "등간격 구속 오류").into());
            }
            let (first, last) = (at[0], at[at.len() - 1]);
            for (k, id) in chain.iter().enumerate().skip(1).take(chain.len() - 2) {
                if !spaced.insert(*id) {
                    return Err(tr("A plane is over-constrained by equal spacing", "평면이 등간격 구속에 중복되어 있습니다").into());
                }
                done.insert(*id, first + (last - first) * k as f64 / (chain.len() - 1) as f64);
            }
        }
        Ok(done)
    }

    fn plane_position(
        &self,
        plane: &Plane,
        values: &HashMap<String, f64>,
        stack: &mut Vec<u64>,
        done: &mut HashMap<u64, f64>,
    ) -> Result<f64, String> {
        if let Some(v) = done.get(&plane.id) {
            return Ok(*v);
        }
        if stack.contains(&plane.id) {
            return Err(trf!("{}: planes refer to each other", "{}: 참조 평면이 서로를 참조합니다", plane.name));
        }
        stack.push(plane.id);
        let v = evaluate(&plane.expr, &mut |n| {
            if let Some(v) = values.get(n) {
                return Ok(*v);
            }
            match self.planes.iter().find(|p| p.name == n) {
                Some(other) => self.plane_position(other, values, stack, done),
                None => Err(trf!("Parameter '{n}' not found", "파라미터 '{n}' 없음")),
            }
        })
        .map_err(|e| format!("{}: {e}", plane.name))?;
        stack.pop();
        if v.abs() > 1e7 {
            return Err(format!("{}: {}", plane.name, tr("Value out of range", "값의 범위를 벗어났습니다")));
        }
        done.insert(plane.id, v);
        Ok(v)
    }

    /// 평면에 잠긴 점을 상자 [min, max] 안의 비율 좌표로 옮긴다.
    fn apply_locks(ring: &mut [[f64; 2]], locks: &[(usize, usize, u64)], pos: &HashMap<u64, f64>, min: [f64; 3], max: [f64; 3]) {
        for &(point, axis, plane) in locks {
            let (Some(at), Some(p)) = (pos.get(&plane), ring.get_mut(point)) else { continue };
            if axis < 2 {
                p[axis] = ((at - min[axis]) / (max[axis] - min[axis]).max(1e-6)).clamp(0.0, 1.0);
            }
        }
    }

    pub fn solve_section(&self, section: &Section, size: [f64; 2], ty: Option<&TypeDef>) -> Result<crate::constraint::Solved, String> {
        let fixed: Vec<(usize, usize)> = section.locks.iter().map(|l| (l.0, l.1)).collect();
        crate::constraint::solve(&section.profile, size, &fixed, &section.constraints, &mut |e| self.value_of(e, ty))
    }

    /// 솔리드의 구속 문제를 [아랫면(회전 단면), 윗면, 경로] 순서로 가려낸다.
    pub fn issues(&self, s: &Solid, ty: Option<&TypeDef>) -> [Vec<crate::constraint::Issue>; 3] {
        use crate::constraint::diagnose;
        let mut out: [Vec<crate::constraint::Issue>; 3] = Default::default();
        let Ok(pos) = self.plane_positions(ty) else { return out };
        let size = [0, 1, 2].map(|i| (pos.get(&s.max[i]).unwrap_or(&0.0) - pos.get(&s.min[i]).unwrap_or(&0.0)).abs());
        let mut value = |e: &str| self.value_of(e, ty);
        let Some(x) = &s.section else {
            out[0] = diagnose(&s.profile, [size[0] / 2.0, size[2]], &[], &s.constraints, &mut value);
            return out;
        };
        let ring = if x.horizontal { [x.width * size[0], size[2]] } else { [size[0], size[1]] };
        // 평면에 잠긴 점과 연결한 점은 옮긴 값으로 진단한다.
        let mut shown = x.clone();
        if !x.horizontal {
            let corner = [0, 1, 2].map(|i| pos.get(&s.min[i]).unwrap_or(&0.0).min(*pos.get(&s.max[i]).unwrap_or(&0.0)));
            let far = [0, 1, 2].map(|i| corner[i] + size[i]);
            Self::apply_locks(&mut shown.profile, &x.locks, &pos, corner, far);
            Self::apply_locks(&mut shown.top, &x.top_locks, &pos, corner, far);
        }
        shown.follow_links(x);
        let fixed = |locks: &[(usize, usize, u64)]| locks.iter().map(|l| (l.0, l.1)).collect::<Vec<_>>();
        out[0] = diagnose(&shown.profile, ring, &fixed(&x.locks), &x.constraints, &mut value);
        out[1] = diagnose(&shown.top, ring, &x.top_fixed(), &x.top_constraints, &mut value);
        out[2] = diagnose(&x.path, [size[0], size[1]], &fixed(&x.path_locks), &x.path_constraints, &mut value);
        out
    }

    /// 보이드를 적용한 최종 형상
    pub fn blocks(&self, ty: Option<&TypeDef>) -> Result<Vec<Block>, String> {
        self.build(ty).map(|x| x.0)
    }

    /// 형상에 반영하지 못한 보이드 등 사용자에게 알릴 내용
    pub fn warnings(&self, ty: Option<&TypeDef>) -> Vec<String> {
        self.build(ty).map(|x| x.1).unwrap_or_default()
    }

    fn build(&self, ty: Option<&TypeDef>) -> Result<(Vec<Block>, Vec<String>), String> {
        let mut warnings: Vec<String> = Vec::new();
        let pos = self.plane_positions(ty)?;
        let mut out: Vec<Block> = Vec::new();
        for (index, s) in self.solids.iter().enumerate() {
            let get = |id: u64| pos.get(&id).copied().ok_or_else(|| trf!("{}: reference plane missing", "{}: 참조 평면 없음", s.name));
            if !s.visible.trim().is_empty() && self.value_of(&s.visible, ty).map_err(|e| format!("{}: {e}", s.name))? == 0.0 {
                continue;
            }
            let mut b = Block {
                min: [0.0; 3],
                max: [0.0; 3],
                material: self.solid_material(s, ty),
                solid: index,
                chamfer: s.chamfer,
                segments: s.segments,
                round: !s.void && s.section.as_ref().map_or(s.profile.len() > 1, |x| !x.prismatic()),
                frame: [[0.0; 3]; 2],
                section: s.section.clone(),
                cuts: Vec::new(),
                outline: None,
                sliced: false,
                profile: s.profile.clone(),
            };
            for i in 0..3 {
                let (a, c) = (get(s.min[i])?, get(s.max[i])?);
                b.min[i] = a.min(c);
                b.max[i] = a.max(c);
            }
            if (0..3).any(|i| b.max[i] - b.min[i] < 0.5) {
                warnings.push(trf!("{}: thickness is zero, so it was left out", "{}: 두께가 0이라 생략했습니다", s.name));
                continue;
            }
            b.frame = [b.min, b.max];
            if let Some(e) = b.section.as_ref().and_then(Section::link_error) {
                return Err(format!("{}: {e}", s.name));
            }
            if let Some(section) = b.section.as_mut().filter(|x| !x.horizontal) {
                Self::apply_locks(&mut section.profile, &section.locks, &pos, b.min, b.max);
                Self::apply_locks(&mut section.top, &section.top_locks, &pos, b.min, b.max);
            }
            let (dx, dy, dz) = (b.max[0] - b.min[0], b.max[1] - b.min[1], b.max[2] - b.min[2]);
            let outside = |p: &[[f64; 2]]| p.iter().flatten().any(|v| !(-0.001..=1.001).contains(v));
            let leaves = || trf!("{}: a constrained point leaves the solid bounds", "{}: 구속한 점이 형상 범위를 벗어납니다", s.name);
            let over = || trf!("{}: over-constrained (redundant constraints)", "{}: 과다 구속 (중복된 구속)", s.name);
            if let Some(section) = b.section.as_mut().filter(|x| !x.constraints.is_empty()) {
                // 수평 스윕 단면은 (폭 x 높이) 수직 단면이다.
                let size = if section.horizontal { [section.width * dx, dz] } else { [dx, dy] };
                let solved = self.solve_section(section, size, ty).map_err(|e| format!("{}: {e}", s.name))?;
                if outside(&solved.profile) {
                    return Err(leaves());
                }
                if !solved.redundant.is_empty() {
                    warnings.push(over());
                }
                section.profile = solved.profile;
            }
            if let (Some(section), Some(stored)) = (b.section.as_mut().filter(|x| !x.top_links.is_empty()), s.section.as_ref()) {
                section.follow_links(stored);
                if outside(&section.top) {
                    return Err(leaves());
                }
            }
            if let Some(section) = b.section.as_mut().filter(|x| !x.top_constraints.is_empty()) {
                if section.top.is_empty() {
                    return Err(trf!("{}: this shape has no top profile", "{}: 윗면 단면이 없는 형상입니다", s.name));
                }
                let size = if section.horizontal { [section.width * dx, dz] } else { [dx, dy] };
                let fixed = section.top_fixed();
                let solved = crate::constraint::solve(&section.top, size, &fixed, &section.top_constraints, &mut |e| self.value_of(e, ty))
                    .map_err(|e| format!("{} ({}): {e}", s.name, tr("top", "윗면")))?;
                if outside(&solved.profile) {
                    return Err(leaves());
                }
                if !solved.redundant.is_empty() {
                    warnings.push(over());
                }
                section.top = solved.profile;
            }
            if let Some(section) = b.section.as_mut().filter(|x| !x.path_constraints.is_empty() || !x.path_locks.is_empty()) {
                if section.path.len() < 2 {
                    return Err(trf!("{}: this shape has no path", "{}: 경로가 없는 형상입니다", s.name));
                }
                // 수평 스윕의 경로는 상자 비율, 수직 스윕의 경로는 상자 중심에서의 이동량이다.
                let shift = if section.horizontal { 0.0 } else { 0.5 };
                for &(point, axis, plane) in &section.path_locks {
                    let (Some(at), Some(p)) = (pos.get(&plane), section.path.get_mut(point)) else { continue };
                    if axis < 2 {
                        p[axis] = (at - b.min[axis]) / (b.max[axis] - b.min[axis]) - shift;
                    }
                }
                let fixed: Vec<(usize, usize)> = section.path_locks.iter().map(|l| (l.0, l.1)).collect();
                let solved =
                    crate::constraint::solve(&section.path, [dx, dy], &fixed, &section.path_constraints, &mut |e| self.value_of(e, ty))
                        .map_err(|e| format!("{} ({}): {e}", s.name, tr("path", "경로")))?;
                let (low, high) = if section.horizontal { (-0.001, 1.001) } else { (-5.0, 5.0) };
                if solved.profile.iter().flatten().any(|v| !(low..=high).contains(v)) {
                    return Err(trf!(
                        "{}: the constrained path leaves the solid bounds",
                        "{}: 구속한 경로가 형상 범위를 벗어납니다",
                        s.name
                    ));
                }
                if !solved.redundant.is_empty() {
                    warnings.push(over());
                }
                section.path = solved.profile;
            }
            if let Some(section) = b.section.as_mut().filter(|x| x.turn != 0.0) {
                let size = if section.horizontal { [section.width * dx, dz] } else { [dx, dy] };
                let degrees = section.turn;
                turn_rings([&mut section.profile, &mut section.top], [size[0].max(1e-6), size[1].max(1e-6)], degrees);
            }
            let mut revolved = s.clone();
            if !s.profile.is_empty() && !s.constraints.is_empty() {
                let solved = crate::constraint::solve(&s.profile, [dx / 2.0, dz], &[], &s.constraints, &mut |e| self.value_of(e, ty))
                    .map_err(|e| format!("{}: {e}", s.name))?;
                if outside(&solved.profile) {
                    return Err(leaves());
                }
                if solved.profile.windows(2).any(|w| w[1][1] < w[0][1] - 1e-6) {
                    return Err(trf!("{}: constrained profile heights cross", "{}: 구속한 단면의 높이 순서가 뒤집힙니다", s.name));
                }
                if !solved.redundant.is_empty() {
                    warnings.push(over());
                }
                revolved.profile = solved.profile;
                b.profile = revolved.profile.clone();
            }
            let s = &revolved;
            if !s.void && !s.profile.is_empty() {
                b.outline = void_ring(s, &b);
            }
            let op = if s.void { None } else { Some(s.op) };
            if op != Some(SolidOp::Add) {
                let ring = void_ring(s, &b);
                let boxed = s.section.is_none() && s.profile.is_empty();
                // 높이에 따라 달라지는 보이드(원뿔·구·블렌드)는 얇은 마디로 나눠 자른다.
                let cutters: Vec<(Block, Option<Vec<[f64; 2]>>)> = match ring {
                    Some(ring) => vec![(b.clone(), Some(ring))],
                    None if boxed => vec![(b.clone(), None)],
                    None => sliced_void(s, &b),
                };
                // 지원하지 않는 모양을 외접 직육면체로 대신 자르지 않는다.
                if cutters.is_empty() {
                    warnings.push(trf!(
                        "{}: this void shape is not supported and was not applied",
                        "{}: 지원하지 않는 보이드 모양이라 적용하지 않았습니다",
                        s.name
                    ));
                    if op.is_some() {
                        out.push(b);
                    }
                    continue;
                }
                let broken = cutters.iter().filter_map(|c| c.1.as_ref()).find_map(|ring| {
                    let flat: Vec<DVec2> = ring.iter().map(|p| DVec2::from_array(*p)).collect();
                    crate::cut::clean(&flat).err()
                });
                if let Some(e) = broken {
                    warnings.push(format!("{}: {e}", s.name));
                    if op.is_some() {
                        out.push(b);
                    }
                    continue;
                }
                // 곡면 솔리드는 높이별 마디로 나눠 연산한다.
                let mut targets = Vec::new();
                for o in std::mem::take(&mut out) {
                    let needed = o.round && o.outline.is_none() && (op == Some(SolidOp::Intersect) || o.overlaps(&b));
                    if !needed {
                        targets.push(o);
                        continue;
                    }
                    let slices = sliced_void(&self.solids[o.solid], &o);
                    if slices.is_empty() {
                        let name = &self.solids[o.solid].name;
                        warnings.push(trf!("{name}: this shape cannot be cut", "{name}: 이 모양은 자를 수 없습니다"));
                        targets.push(o);
                    }
                    targets.extend(slices.into_iter().map(|(part, outline)| Block {
                        outline,
                        section: None,
                        round: false,
                        chamfer: 0.0,
                        sliced: true,
                        ..part
                    }));
                }
                out = targets;
                if op == Some(SolidOp::Intersect) {
                    match intersect(&out, &cutters) {
                        Ok(result) => out = result,
                        // 실패하면 원래 형상을 그대로 둔다.
                        Err(e) => warnings.push(format!("{}: {e}", s.name)),
                    }
                    continue;
                }
                for (b, ring) in cutters {
                    let rect = vec![[b.min[0], b.min[1]], [b.max[0], b.min[1]], [b.max[0], b.max[1]], [b.min[0], b.max[1]]];
                    out = out
                        .iter()
                        .flat_map(|o| match &ring {
                            Some(ring) => o.pierce(&b, ring),
                            // 다각형 솔리드나 이미 뚫린 조각은 직육면체 보이드도 다각형으로 뺀다.
                            None if o.outline.is_some() || o.section.is_some() || !o.cuts.is_empty() => o.pierce(&b, &rect),
                            None => o.subtract(&b),
                        })
                        .collect();
                }
                if op.is_some() {
                    out.push(b);
                }
            } else {
                out.push(b);
            }
        }
        warnings.dedup();
        Ok((out, warnings))
    }

    fn take_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// 겹치지 않는 평면 이름
    pub fn free_plane_name(&self) -> String {
        (self.planes.len() + 1..).map(|n| format!("Plane {n}")).find(|n| self.planes.iter().all(|p| p.name != *n)).unwrap_or_default()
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
            constraints: Vec::new(),
            name: name.into(),
            min: [x.0, y.0, z.0],
            max: [x.1, y.1, z.1],
            void,
            material,
            profile: vec![],
            chamfer: 0.0,
            segments: 1,
            section: None,
            material_param: String::new(),
            visible: String::new(),
            op: SolidOp::Add,
        });
    }

    /// 사용 중인 평면은 지우지 않는다.
    /// 참조 평면의 이름을 바꾼다. 구속은 id로 연결되어 있고, 다른 평면의 수식에 쓴 이름은 함께 바꾼다.
    pub fn rename_plane(&mut self, id: u64, new: &str) -> Result<(), String> {
        let error = || tr("Invalid or duplicate reference plane name", "잘못되었거나 중복된 참조 평면 이름입니다").to_string();
        let new = new.trim();
        if new.is_empty() || self.planes.iter().any(|p| p.id != id && p.name == new) || self.params.iter().any(|p| p.name == new) {
            return Err(error());
        }
        let old = self.planes.iter().find(|p| p.id == id).ok_or_else(error)?.name.clone();
        let identifier = |t: &str| t.chars().next().is_some_and(char::is_alphabetic) && t.chars().all(|c| c.is_alphanumeric() || c == '_');
        let used = identifier(&old) && self.planes.iter().any(|p| crate::formula::rename(&p.expr, &old, "_") != p.expr);
        if used && !identifier(new) {
            return Err(tr(
                "This name is used in formulas, so it cannot contain spaces or symbols",
                "수식에서 쓰는 이름이므로 공백이나 기호를 넣을 수 없습니다",
            )
            .into());
        }
        for p in &mut self.planes {
            if used {
                p.expr = crate::formula::rename(&p.expr, &old, new);
            }
            if p.id == id {
                p.name = new.to_string();
            }
        }
        Ok(())
    }

    pub fn plane_in_use(&self, id: u64) -> bool {
        if self.equal_spacing.iter().any(|c| c.contains(&id)) {
            return true;
        }
        self.solids.iter().any(|s| {
            s.min.contains(&id)
                || s.max.contains(&id)
                || s.section.as_ref().is_some_and(|x| x.locks.iter().chain(&x.top_locks).chain(&x.path_locks).any(|l| l.2 == id))
        })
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
            host_align: Default::default(),
            equal_spacing: vec![],
            host: Default::default(),
            uid: String::new(),
            revision: 0,
            children: vec![],
            nested: vec![],
            extra: Default::default(),
        }
    }

    fn param(&mut self, name: &str, value: f64) {
        self.params.push(Param {
            name: name.into(),
            value,
            formula: String::new(),
            kind: ParamKind::Length,
            instance: false,
            ..Default::default()
        });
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
                    TypeDef {
                        id: 0,
                        name: "1200 x 700".into(),
                        values: vec![("Width".into(), 1200.0), ("Depth".into(), 700.0)],
                        ..Default::default()
                    },
                    TypeDef {
                        id: 0,
                        name: "1800 x 900".into(),
                        values: vec![("Width".into(), 1800.0), ("Depth".into(), 900.0)],
                        ..Default::default()
                    },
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
                    .map(|(w, h)| TypeDef {
                        id: 0,
                        name: format!("{w:.0} x {h:.0}"),
                        values: vec![("Width".into(), *w), ("Height".into(), *h)],
                        ..Default::default()
                    })
                    .collect();
                f
            }
            _ => {
                let (name, width, depth, height, material, extra) = category.box_template();
                let mut f = Self::empty(name, category);
                for (n, v) in [("Width", width), ("Depth", depth), ("Height", height)] {
                    f.param(n, v);
                }
                for &(n, v) in extra {
                    f.param(n, v);
                    if let Some(p) = f.params.last_mut() {
                        p.kind = ParamKind::Number;
                    }
                }
                let x = f.add_symmetric(0, "Width");
                let y = f.add_symmetric(1, "Depth");
                let z = (f.add_plane(2, "Floor", "0"), f.add_plane(2, "Top Ref", "Height"));
                f.add_solid("Body", x, y, z, false, material);
                f.types = vec![TypeDef { id: 0, name: format!("{width:.0} x {depth:.0} x {height:.0}"), ..Default::default() }];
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
        if self.solids.iter().any(|s| s.section.as_ref().is_some_and(|x| !x.valid())) {
            return Err(tr("Invalid solid profile", "솔리드 단면 오류").into());
        }
        for s in &self.solids {
            let Some(x) = &s.section else { continue };
            for ring in [&x.profile, &x.top] {
                if !ring.is_empty() {
                    let points: Vec<DVec2> = ring.iter().map(|p| DVec2::from_array(*p)).collect();
                    crate::cut::clean(&points).map_err(|e| format!("{}: {e}", s.name))?;
                }
            }
        }
        for t in &self.types {
            if self.blocks(Some(t))?.is_empty() && self.nested.is_empty() {
                return Err(trf!("{}: no geometry", "{}: 형상이 없습니다", t.name));
            }
            if self.category.is_opening() {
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
        self.check_units()?;
        for t in &self.types {
            self.check_range(Some(t))?;
        }
        self.validate_nested()
    }

    /// 버전 1 프로그램이 읽으면 잃는 내용이 있는지
    pub fn uses_new_features(&self) -> bool {
        !self.nested.is_empty()
            || !self.host.is_free()
            || !self.host_align.is_vertical()
            || !self.equal_spacing.is_empty()
            || self.solids.iter().any(|s| {
                !s.material_param.is_empty()
                    || !s.visible.is_empty()
                    || s.op != SolidOp::Add
                    || !s.constraints.is_empty()
                    || s.section.as_ref().is_some_and(|x| {
                        !x.constraints.is_empty()
                            || !x.top_constraints.is_empty()
                            || !x.path_constraints.is_empty()
                            || !x.path_locks.is_empty()
                            || !x.top_locks.is_empty()
                            || !x.top_links.is_empty()
                            || x.turn != 0.0
                    })
            })
            || self.params.iter().any(|p| !matches!(p.kind, ParamKind::Length | ParamKind::Area | ParamKind::Volume | ParamKind::Number))
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        // 이전 버전이 읽을 수 있는 내용이면 버전 1로 저장한다.
        let mut file = self.clone();
        file.format_version = if file.uses_new_features() { FORMAT_VERSION } else { 1 };
        let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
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
        let mut f: Self = serde_json::from_value(value).map_err(|e| e.to_string())?;
        // 메모리에서는 항상 현재 버전이다. 저장할 때 내용에 맞게 다시 정한다.
        f.format_version = FORMAT_VERSION;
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

    /// 첫 솔리드만 주어진 형상으로 바꾼 1000 x 1000 x 1000 상자
    fn shaped(section: Section) -> Family {
        let mut f = Family::template(FamilyCategory::Component);
        f.solids.clear();
        let ends: Vec<(u64, u64)> = (0..3).map(|axis| (f.add_plane(axis, "a", "0"), f.add_plane(axis, "b", "1000"))).collect();
        f.add_solid("s", ends[0], ends[1], ends[2], false, Material::Wood);
        f.solids[0].section = Some(section);
        f
    }

    #[test]
    fn extrusion_is_cut_by_a_void_and_kept_in_the_file() {
        let mut f = shaped(Section::extrusion());
        let slices = f.blocks(None).unwrap()[0].slices(&Section::extrusion());
        assert_eq!(slices.len(), 1);
        // x 500~1000을 보이드로 판다.
        let x = (f.add_plane(0, "c", "500"), f.add_plane(0, "d", "1000"));
        let (y, z) = ((f.solids[0].min[1], f.solids[0].max[1]), (f.solids[0].min[2], f.solids[0].max[2]));
        f.add_solid("v", x, y, z, true, Material::Wood);
        assert!((placed_max_x(&f) - 500.0).abs() < 1e-6);
        let json = serde_json::to_string(&f).unwrap();
        assert_eq!(serde_json::from_str::<Family>(&json).unwrap(), f);
    }

    #[test]
    fn blend_and_sweep_follow_the_box() {
        let f = shaped(Section::swept_blend());
        let slices = f.blocks(None).unwrap()[0].slices(&Section::swept_blend());
        assert_eq!(slices.len(), 2);
        assert_eq!((slices[0].2, slices[1].3), (0.0, 1000.0));
        // 윗면은 25~75%에 경로 이동 50%
        assert_eq!(slices[1].1[0], [750.0, 250.0]);
        assert_eq!(slices[0].1, slices[1].0);
        assert!(f.validate().is_ok());
        let mut bad = f.clone();
        bad.solids[0].section.as_mut().unwrap().top.pop();
        assert!(bad.validate().is_err());
    }

    #[test]
    fn old_family_files_have_no_section() {
        let f = Family::template(FamilyCategory::Door);
        assert!(!serde_json::to_string(&f).unwrap().contains("section"));
    }

    #[test]
    fn horizontal_sweep_follows_the_path_with_mitred_corners() {
        let section = Section::horizontal_sweep();
        let f = shaped(section.clone());
        assert!(f.validate().is_ok());
        let slices = f.blocks(None).unwrap()[0].slices(&section);
        // 높이 띠 2개(L 단면) x 경로 구간 2개
        assert_eq!(slices.len(), 4);
        assert_eq!((slices[0].2, slices[3].3), (0.0, 1000.0));
        // 첫 구간의 끝과 둘째 구간의 시작이 같은 모서리에서 만난다.
        assert_eq!(slices[0].0[1], slices[1].0[0]);
        assert_eq!(slices[0].0[0], [0.0, -50.0]);
        assert_eq!(slices[0].0[1], [1050.0, -50.0]);
    }

    #[test]
    fn locked_profile_point_follows_reference_plane() {
        let mut f = Family::template(FamilyCategory::Component);
        let mid = f.add_plane(0, "Mid", "100");
        let mut section = Section::extrusion();
        section.locks = vec![(1, 0, mid)];
        f.solids[0].section = Some(section);
        let at = |f: &Family| {
            let b = &f.blocks(None).unwrap()[0];
            b.min[0] + (b.max[0] - b.min[0]) * b.section.as_ref().unwrap().profile[1][0]
        };
        assert!((at(&f) - 100.0).abs() < 1e-6);
        f.planes.iter_mut().find(|p| p.id == mid).unwrap().expr = "150".into();
        assert!((at(&f) - 150.0).abs() < 1e-6);
        let s = f.solids[0].section.as_mut().unwrap();
        s.insert_point(0, [0.0, 0.5]);
        assert_eq!(s.locks, vec![(2, 0, mid)]);
        s.remove_point(0);
        assert_eq!(s.locks, vec![(1, 0, mid)]);
    }

    #[test]
    fn cylinder_void_pierces_instead_of_cutting_its_box() {
        let mut f = Family::template(FamilyCategory::Component);
        let mut void = f.solids[0].clone();
        void.void = true;
        void.profile = cylinder();
        f.solids.push(void);
        let blocks = f.blocks(None).unwrap();
        assert_eq!(blocks.iter().map(|b| b.cuts.len()).sum::<usize>(), 1);
    }

    #[test]
    fn box_void_cuts_a_cylinder_solid() {
        let mut f = Family::template(FamilyCategory::Component);
        f.solids[0].profile = cylinder();
        let mut void = f.solids[0].clone();
        void.void = true;
        void.profile = Vec::new();
        f.solids.push(void);
        let blocks = f.blocks(None).unwrap();
        assert!(blocks.iter().any(|b| b.outline.is_some() && b.cuts.len() == 1));
    }

    /// 프로젝트에 배치했을 때의 체적(mm³)
    fn placed_volume(f: &Family) -> f64 {
        let mut p = crate::model::Project::new();
        let t = p.load_family(f).unwrap();
        let level = p.levels[0].id;
        p.add(t, crate::model::Kind::Component { level, offset: 0.0, position: DVec2::ZERO, angle: 0.0 });
        p.prisms().iter().map(|s| s.volume()).sum()
    }

    fn placed_max_x(f: &Family) -> f64 {
        let mut p = crate::model::Project::new();
        let t = p.load_family(f).unwrap();
        let level = p.levels[0].id;
        p.add(t, crate::model::Kind::Component { level, offset: 0.0, position: DVec2::ZERO, angle: 0.0 });
        p.prisms().iter().flat_map(|s| s.poly.iter()).fold(f64::MIN, |m, q| m.max(q.x))
    }

    /// 1000 x 1000 x 100 판 하나
    fn slab() -> (Family, (u64, u64), (u64, u64), (u64, u64)) {
        let mut f = Family::empty("Slab", FamilyCategory::Component);
        f.param("Size", 1000.0);
        let x = f.add_symmetric(0, "Size");
        let y = f.add_symmetric(1, "Size");
        let z = (f.add_plane(2, "Bottom", "0"), f.add_plane(2, "Top", "100"));
        f.add_solid("Slab", x, y, z, false, Material::Wood);
        f.types = vec![TypeDef { id: 0, name: "A".into(), values: vec![], ..Default::default() }];
        (f, x, y, z)
    }

    #[test]
    fn cone_and_blend_voids_are_cut_in_slices() {
        let full = 1000.0 * 1000.0 * 100.0;
        let (mut f, x, y, z) = slab();
        f.add_solid("Cone", x, y, z, true, Material::Wood);
        f.solids[1].profile = vec![[1.0, 0.0], [0.0, 1.0]];
        let cone = std::f64::consts::PI * 500.0 * 500.0 * 100.0 / 3.0;
        let removed = full - placed_volume(&f);
        assert!((removed - cone).abs() < cone * 0.02, "{removed} {cone}");
        // 구 보이드: 판 두께를 지름으로 하는 타원체
        let (mut f, x, y, z) = slab();
        f.add_solid("Ball", x, y, z, true, Material::Wood);
        f.solids[1].profile = sphere();
        let ball = std::f64::consts::PI / 6.0 * 1000.0 * 1000.0 * 100.0;
        let removed = full - placed_volume(&f);
        assert!((removed - ball).abs() < ball * 0.06, "{removed} {ball}");
        assert!(f.warnings(None).is_empty());
        // 아래는 전체, 위는 절반 크기의 사각 블렌드
        let (mut f, x, y, z) = slab();
        f.add_solid("Blend", x, y, z, true, Material::Wood);
        f.solids[1].section = Some(Section {
            profile: Section::square(),
            top: vec![[0.25, 0.25], [0.75, 0.25], [0.75, 0.75], [0.25, 0.75]],
            ..Default::default()
        });
        let blend = 100.0 / 3.0 * (1000.0 * 1000.0 + 1000.0 * 500.0 + 500.0 * 500.0);
        let removed = full - placed_volume(&f);
        assert!((removed - blend).abs() < blend * 0.02, "{removed} {blend}");
    }

    #[test]
    fn sweep_void_follows_its_path() {
        let (mut f, x, y, z) = slab();
        let full = placed_volume(&f);
        f.add_solid("Sweep", x, y, z, true, Material::Wood);
        // 아래 절반에서 옆으로 500 밀리고 위 절반은 그대로
        f.solids[1].section =
            Some(Section { profile: Section::square(), path: vec![[0.0, 0.0], [0.5, 0.0], [0.5, 0.0]], ..Default::default() });
        let removed = full - placed_volume(&f);
        assert!((removed - full * 0.625).abs() < full * 0.02, "{removed}");
    }

    #[test]
    fn voids_change_volume_exactly() {
        let (mut f, x, y, z) = slab();
        let full = 1000.0 * 1000.0 * 100.0;
        assert!((placed_volume(&f) - full).abs() < 1.0);
        // 절반 높이만 파는 원기둥 보이드
        let half = f.add_plane(2, "Mid", "50");
        f.add_solid("Hole", x, y, (half, z.1), true, Material::Wood);
        f.solids[1].profile = cylinder();
        let circle = 32.0 / 2.0 * (std::f64::consts::TAU / 32.0).sin() * 500.0 * 500.0;
        assert!((placed_volume(&f) - (full - circle * 50.0)).abs() < 1.0);
        // 같은 자리에 겹친 보이드는 두 번 빼지 않는다.
        f.solids.push(f.solids[1].clone());
        assert!((placed_volume(&f) - (full - circle * 50.0)).abs() < 1.0);
    }

    #[test]
    fn extruded_solid_with_box_void_keeps_exact_volume() {
        let (mut f, x, _, z) = slab();
        // ㄷ자 단면을 가로지르는 직육면체 보이드는 두 덩어리를 남긴다.
        let mut u = Section::extrusion();
        u.profile = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.7, 1.0], [0.7, 0.3], [0.3, 0.3], [0.3, 1.0], [0.0, 1.0]];
        f.solids[0].section = Some(u);
        let (a, b) = (f.add_plane(1, "A", "100"), f.add_plane(1, "B", "200"));
        f.add_solid("Cut", x, (a, b), z, true, Material::Wood);
        // 단면 넓이 720000, 보이드 띠(y 600~700)가 걸친 두 날개 300 x 100 x 2
        assert!((placed_volume(&f) - (720_000.0 - 60_000.0) * 100.0).abs() < 1.0);
        assert!(f.warnings(None).is_empty());
    }

    #[test]
    fn unsupported_shapes_are_reported_not_silently_cut() {
        let (mut f, x, y, z) = slab();
        let full = placed_volume(&f);
        f.add_solid("Ball", x, y, z, true, Material::Wood);
        f.solids[1].section = Some(Section::swept_blend());
        assert!(placed_volume(&f) < full);
        assert!(f.warnings(None).is_empty());
        // 블렌드 솔리드는 높이별 마디로 나눠 자른다. 늘어나지 않고 줄어든다.
        f.solids[0].section = Some(Section::blend());
        f.solids[1].section = None;
        let mid = (f.add_plane(0, "L", "-100"), f.add_plane(0, "R", "100"));
        f.solids[1].min[0] = mid.0;
        f.solids[1].max[0] = mid.1;
        let cut = placed_volume(&f);
        f.solids.truncate(1);
        let whole = placed_volume(&f);
        assert!(cut < whole && cut > 0.0, "{cut} {whole}");
    }

    #[test]
    fn crossed_profile_is_rejected_on_load() {
        let (mut f, ..) = slab();
        let mut bow = Section::extrusion();
        bow.profile = vec![[0.0, 0.0], [1.0, 1.0], [1.0, 0.0], [0.0, 1.0]];
        f.solids[0].section = Some(bow);
        assert!(f.validate().is_err());
    }

    #[test]
    fn formulas_handle_units_cycles_and_errors() {
        let mut f = Family::template(FamilyCategory::Component);
        let mut add = |name: &str, formula: &str, kind| {
            f.params.push(Param { name: name.into(), value: 0.0, formula: formula.into(), kind, instance: false, ..Default::default() });
        };
        add("Top", "Width*Depth", ParamKind::Area);
        add("Body", "Top*Height", ParamKind::Volume);
        let v = f.values(None).unwrap();
        assert_eq!(v["Top"], 1200.0 * 700.0);
        assert_eq!(v["Body"], 1200.0 * 700.0 * 750.0);
        // 간접 순환, 0으로 나누기, 없는 이름
        f.params.push(Param {
            name: "A".into(),
            value: 0.0,
            formula: "B+1".into(),
            kind: ParamKind::Length,
            instance: false,
            ..Default::default()
        });
        f.params.push(Param {
            name: "B".into(),
            value: 0.0,
            formula: "A+1".into(),
            kind: ParamKind::Length,
            instance: false,
            ..Default::default()
        });
        assert!(f.values(None).unwrap_err().contains("itself") || f.values(None).unwrap_err().contains("자기"));
        f.params.truncate(f.params.len() - 2);
        for bad in ["1/(Width-Width)", "Nothing+1", "(1+2", "1e3"] {
            f.params.last_mut().unwrap().formula = bad.into();
            assert!(f.values(None).is_err(), "{bad}");
        }
    }

    #[test]
    fn long_formula_chains_are_evaluated_once() {
        let mut f = Family::template(FamilyCategory::Component);
        let mut last = "Width".to_string();
        for i in 0..60 {
            let name = format!("p{i}");
            let formula = format!("({last}+{last})/2");
            f.params.push(Param {
                name: name.clone(),
                value: 0.0,
                formula,
                kind: ParamKind::Length,
                instance: false,
                ..Default::default()
            });
            last = name;
        }
        assert_eq!(f.values(None).unwrap()["p59"], 1200.0);
    }

    #[test]
    fn instance_values_change_one_element_only_and_survive_reload() {
        use crate::model::{Kind, Project};
        let mut f = Family::template(FamilyCategory::Component);
        f.params.iter_mut().find(|p| p.name == "Width").unwrap().instance = true;
        for t in &mut f.types {
            t.values.retain(|v| v.0 != "Width");
        }
        f.ensure_type_ids();
        let mut p = Project::new();
        let t = p.load_family(&f).unwrap();
        let level = p.levels[0].id;
        let at = |x: f64| Kind::Component { level, offset: 0.0, position: DVec2::new(x, 0.0), angle: 0.0 };
        let (a, b) = (p.add(t, at(0.0)), p.add(t, at(10000.0)));
        let width = |p: &Project, id: u64| {
            let x: Vec<f64> = p.prisms().iter().filter(|s| s.owner == id).flat_map(|s| s.poly.iter().map(|q| q.x)).collect();
            x.iter().fold(f64::MIN, |m, v| m.max(*v)) - x.iter().fold(f64::MAX, |m, v| m.min(*v))
        };
        p.set_instance_value(a, "Width", Some(2000.0)).unwrap();
        assert_eq!((width(&p, a), width(&p, b)), (2000.0, 1200.0));
        assert!(p.set_instance_value(a, "Depth", Some(900.0)).is_err());
        assert!(p.set_instance_value(a, "Width", Some(f64::NAN)).is_err());
        let copy = p.duplicate(&[a])[0];
        assert_eq!(width(&p, copy), 2000.0);
        p.load_family(&f).unwrap();
        assert_eq!(width(&p, a), 2000.0);
        let json = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<Project>(&json).unwrap(), p);
        p.set_instance_value(a, "Width", None).unwrap();
        assert_eq!(width(&p, a), 1200.0);
        p.delete(&[copy]);
        assert!(p.instance_values.is_empty());
    }

    #[test]
    fn renamed_types_keep_their_elements() {
        use crate::model::Project;
        let mut f = Family::template(FamilyCategory::Component);
        f.ensure_type_ids();
        let mut p = Project::new();
        p.load_family(&f).unwrap();
        let second = p.types.iter().find(|t| t.name == "1800 x 900").unwrap().id;
        f.types[1].name = "Big".into();
        p.load_family(&f).unwrap();
        assert_eq!(p.ty(second).unwrap().name, "Big");
        // 번호가 없던 예전 패밀리에서 이름을 바꿔도 유지된다.
        let mut old = Family::template(FamilyCategory::Door);
        let mut p = Project::new();
        p.load_family(&old).unwrap();
        let first = p.types.iter().find(|t| t.source != 0 && t.name == "900 x 2100").unwrap().id;
        old.ensure_type_ids();
        old.types[0].name = "Narrow".into();
        p.load_family(&old).unwrap();
        assert_eq!(p.ty(first).unwrap().name, "Narrow");
    }

    #[test]
    fn editor_history_undoes_and_redoes_family_changes() {
        let mut f = Family::template(FamilyCategory::Component);
        let start = f.clone();
        let mut history = crate::model::History::<Family>::default();
        history.run(&mut f, |f| f.planes[1].expr = "Width".into());
        let end = f.clone();
        history.undo(&mut f);
        assert_eq!(f, start);
        history.redo(&mut f);
        assert_eq!(f, end);
    }

    #[test]
    fn every_category_has_a_valid_template_that_loads() {
        let mut p = crate::model::Project::new();
        for c in FamilyCategory::ALL {
            let mut f = Family::template(c);
            f.ensure_type_ids();
            f.validate().unwrap();
            let t = p.load_family(&f).unwrap();
            assert_eq!(p.family_category(t), Some(c));
        }
        assert_eq!(p.families.len(), FamilyCategory::ALL.len());
        let level = p.levels[0].id;
        let column = p.types.iter().find(|t| p.family_category(t.id) == Some(FamilyCategory::StructuralColumn)).map(|t| t.id).unwrap();
        p.add(column, crate::model::Kind::Component { level, offset: 0.0, position: DVec2::ZERO, angle: 0.0 });
        let ifc = crate::ifc::export(&p);
        assert!(ifc.contains("IFCCOLUMN(") && ifc.contains(".COLUMN."));
        let table = crate::schedule::schedule(&p, crate::model::Category::Component);
        assert_eq!(table.rows[0].1[1], FamilyCategory::StructuralColumn.label());
        assert!(table.rows.iter().all(|r| r.1.len() == table.headers.len()));
    }

    #[test]
    fn union_difference_and_intersection_volumes() {
        use crate::model::{Kind, Project};
        let volume = |f: &Family| {
            let mut p = Project::new();
            let t = p.load_family(f).unwrap();
            let level = p.levels[0].id;
            let id = p.add(t, Kind::Component { level, offset: 0.0, position: DVec2::ZERO, angle: 0.0 });
            p.prisms().iter().filter(|s| s.owner == id).map(|s| s.volume()).sum::<f64>()
        };
        let mut f = Family::template(FamilyCategory::GenericModel);
        for p in &mut f.params {
            p.value = 1000.0;
        }
        f.types[0].values.clear();
        let full = volume(&f);
        assert!((full - 1e9).abs() < 1.0);
        // x가 500..1500인 두 번째 상자
        let a = f.add_plane(0, "A", "0");
        let b = f.add_plane(0, "B", "1000");
        let base = f.solids[0].clone();
        let second =
            Solid { name: "Second".into(), min: [a, base.min[1], base.min[2]], max: [b, base.max[1], base.max[2]], ..base.clone() };
        f.solids.push(second);
        assert!((volume(&f) - 2e9).abs() < 1.0);
        f.solids[1].op = SolidOp::Union;
        assert!((volume(&f) - 1.5e9).abs() < 1e3);
        f.solids[1].op = SolidOp::Intersect;
        assert!((volume(&f) - 0.5e9).abs() < 1e3);
        f.solids[1].op = SolidOp::Add;
        f.solids[1].void = true;
        assert!((volume(&f) - 0.5e9).abs() < 1e3);
        // 곡면(구) 솔리드도 자르고 교차할 수 있다.
        f.solids[0].profile = vec![[0.0, 0.0], [0.7, 0.15], [1.0, 0.5], [0.7, 0.85], [0.0, 1.0]];
        f.solids.truncate(2);
        let half = volume(&f);
        f.solids[1].void = false;
        f.solids[1].op = SolidOp::Intersect;
        let common = volume(&f);
        f.solids.truncate(1);
        let whole = volume(&f);
        assert!(f.warnings(f.types.first()).is_empty());
        assert!((half + common - whole).abs() < whole * 0.05, "{half} {common} {whole}");
        assert!((half - common).abs() < whole * 0.05);
    }
}
