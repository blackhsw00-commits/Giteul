//! 데이터 구조와 형상 계산. 화면과 분리되어 있어 GitHub에서 자동 테스트한다.
//! 길이 단위는 mm, 높이 축은 Z.

use crate::curve::Curve;
use crate::family::{Family, FamilyCategory, Material};
use crate::i18n::{tr, trf};
use crate::terrain::{self, Terrain};
use glam::{DVec2, DVec3};
pub const CURTAIN: &str = "Curtain Wall";
pub const ROUND_COLUMN: &str = "Round Column";
pub const TREAD: f64 = 280.0;
pub const MAX_RISER: f64 = 180.0;

use crate::roof;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const FORMAT_VERSION: u32 = 2;
const JOIN_TOL: f64 = 1.0;
const UNDO_LIMIT: usize = 200;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Wall,
    Door,
    Window,
    Floor,
    Roof,
    Component,
    Pad,
    Column,
    Stair,
    Railing,
    Ceiling,
    Beam,
}

impl Category {
    pub const ALL: [Category; 12] = [
        Category::Wall,
        Category::Door,
        Category::Window,
        Category::Floor,
        Category::Roof,
        Category::Component,
        Category::Pad,
        Category::Column,
        Category::Stair,
        Category::Railing,
        Category::Ceiling,
        Category::Beam,
    ];
    /// 파일 내보내기에 쓰는 이름
    pub fn english(self) -> &'static str {
        match self {
            Self::Wall => "Wall",
            Self::Door => "Door",
            Self::Window => "Window",
            Self::Floor => "Floor",
            Self::Roof => "Roof",
            Self::Pad => "Pad",
            Self::Component => "Component",
            Self::Column => "Column",
            Self::Beam => "Beam",
            Self::Stair => "Stair",
            Self::Railing => "Railing",
            Self::Ceiling => "Ceiling",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Wall => tr("Wall", "벽"),
            Self::Door => tr("Door", "문"),
            Self::Window => tr("Window", "창"),
            Self::Floor => tr("Floor", "바닥"),
            Self::Roof => tr("Roof", "지붕"),
            Self::Pad => tr("Building Pad", "건물 패드"),
            Self::Column => tr("Column", "기둥"),
            Self::Beam => tr("Beam", "보"),
            Self::Stair => tr("Stair", "계단"),
            Self::Railing => tr("Railing", "난간"),
            Self::Ceiling => tr("Ceiling", "천장"),
            Self::Component => tr("Furniture/Generic", "가구·일반"),
        }
    }
}

/// 유형. 벽·바닥·지붕은 thickness, 문·창은 width/height/sill(새로 넣을 때 기본값)을 사용한다.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct FamilyType {
    pub id: u64,
    pub category: Category,
    pub family: String,
    pub name: String,
    pub thickness: f64,
    pub width: f64,
    pub height: f64,
    pub sill: f64,
    /// 로드한 패밀리의 id. 0이면 내장 유형.
    #[serde(default)]
    pub source: u64,
    /// 지정하지 않으면 카테고리 기본색
    #[serde(default)]
    pub color: Option<[u8; 3]>,
    /// 표면 무늬. 0 없음, 1 벽돌, 2 타일, 3 나무, 4 콘크리트
    #[serde(default)]
    pub pattern: u8,
    /// 벽의 복합 구조. 바깥에서 안쪽 순서. 비어 있으면 단일 재료.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<Layer>,
    /// 천장 그리드 간격 (mm). 0이면 없음.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub grid: f64,
    /// 난간 단면. 없으면 기본 단면.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rail: Option<crate::extras::Rail>,
    /// 개구부·자유 끝에서 마감층 감싸기
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wrap: bool,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// 복합 구조의 한 층. function: 0 구조, 1 바탕, 2 단열, 3 마감
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct Layer {
    pub function: u8,
    pub thickness: f64,
}

impl FamilyType {
    /// 상세 수준에 따라 그리는 층 경계
    pub fn detail_lines(&self, detail: crate::graphics::Detail) -> Vec<f64> {
        use crate::graphics::Detail;
        let all = self.layer_lines();
        match detail {
            Detail::Coarse => Vec::new(),
            Detail::Fine => all,
            Detail::Medium => {
                let structure = |i: usize| self.layers.get(i).is_some_and(|l| l.function == 0);
                all.into_iter().enumerate().filter(|(i, _)| structure(*i) != structure(i + 1)).map(|(_, v)| v).collect()
            }
        }
    }

    /// 층 경계의 위치 (두께에 대한 비율, 0과 1 제외)
    pub fn layer_lines(&self) -> Vec<f64> {
        let total: f64 = self.layers.iter().map(|l| l.thickness).sum();
        if total <= 0.0 {
            return Vec::new();
        }
        let mut at = 0.0;
        self.layers
            .iter()
            .take(self.layers.len().saturating_sub(1))
            .map(|l| {
                at += l.thickness;
                at / total
            })
            .collect()
    }
}

/// 프로젝트 안에 저장되는 로드한 패밀리의 사본
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct LoadedFamily {
    pub id: u64,
    pub family: Family,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Level {
    pub id: u64,
    pub name: String,
    pub elevation: f64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Grid {
    pub id: u64,
    pub name: String,
    pub a: DVec2,
    pub b: DVec2,
}

/// 단면선. a에서 b를 보고 왼쪽을 바라본다.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Section {
    pub id: u64,
    pub name: String,
    pub a: DVec2,
    pub b: DVec2,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocationLine {
    Center,
    Exterior,
    Interior,
}

impl LocationLine {
    pub const ALL: [LocationLine; 3] = [LocationLine::Center, LocationLine::Exterior, LocationLine::Interior];
    pub fn label(self) -> &'static str {
        match self {
            Self::Center => tr("Wall Centerline", "벽 중심선"),
            Self::Exterior => tr("Finish Face: Exterior", "마감면: 외부"),
            Self::Interior => tr("Finish Face: Interior", "마감면: 내부"),
        }
    }
    /// 위치선에서 벽 중심선까지의 거리 (그리는 방향의 왼쪽이 +, 왼쪽이 외부).
    fn center_shift(self, thickness: f64) -> f64 {
        match self {
            Self::Center => 0.0,
            Self::Exterior => -thickness / 2.0,
            Self::Interior => thickness / 2.0,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum WallTop {
    Unconnected(f64),
    Level { level: u64, offset: f64 },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum Kind {
    Wall {
        a: DVec2,
        b: DVec2,
        location: LocationLine,
        base: u64,
        base_offset: f64,
        top: WallTop,
        /// 0이면 직선 벽. 원호는 tan(중심각/4).
        #[serde(default)]
        bulge: f64,
    },
    /// 문·창. along은 호스트 벽 시작점에서 개구부 중심까지의 거리.
    Opening {
        host: u64,
        along: f64,
        sill: f64,
        flip: bool,
        hand: bool,
    },
    Floor {
        level: u64,
        offset: f64,
        points: Vec<DVec2>,
    },
    Roof {
        level: u64,
        offset: f64,
        points: Vec<DVec2>,
        /// 경사(도). 0이면 평지붕.
        #[serde(default)]
        slope: f64,
        /// 경사를 두지 않는 변 (박공)
        #[serde(default)]
        gables: Vec<usize>,
    },
    /// 건물 패드: 경계 안의 지형을 패드 아랫면 높이로 만든다.
    Pad {
        level: u64,
        offset: f64,
        points: Vec<DVec2>,
    },
    /// 가구 등 배치 구성요소. angle은 라디안.
    Component {
        level: u64,
        offset: f64,
        position: DVec2,
        angle: f64,
    },
    /// 기둥: 레벨에서 바로 위 레벨까지
    Column {
        level: u64,
        offset: f64,
        position: DVec2,
        angle: f64,
    },
    /// 보: a에서 b까지. 윗면이 레벨 + 간격띄우기 높이.
    Beam {
        level: u64,
        offset: f64,
        a: DVec2,
        b: DVec2,
    },
    /// 직선 계단: start에서 end 방향으로 바로 위 레벨까지 오른다.
    Stair {
        level: u64,
        offset: f64,
        start: DVec2,
        end: DVec2,
        /// end 다음에 이어지는 꺾임 점. 꺾이는 곳에는 참이 생긴다.
        #[serde(default)]
        turns: Vec<DVec2>,
    },
    /// 열린 경로를 따라가는 난간
    Railing {
        level: u64,
        offset: f64,
        points: Vec<DVec2>,
    },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Element {
    pub id: u64,
    pub type_id: u64,
    pub kind: Kind,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct ProjectInfo {
    pub number: String,
    pub client: String,
    pub address: String,
    pub author: String,
    pub date: String,
}

impl ProjectInfo {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

fn is_default_phase(filter: &crate::phase::PhaseFilter) -> bool {
    *filter == Default::default()
}

/// 패밀리 좌표계를 놓는 자리
#[derive(Clone, Copy)]
struct Frame {
    origin: DVec2,
    x: DVec2,
    y: DVec2,
    z: f64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Project {
    pub format: String,
    pub format_version: u32,
    pub name: String,
    pub next_id: u64,
    pub levels: Vec<Level>,
    pub types: Vec<FamilyType>,
    pub grids: Vec<Grid>,
    pub elements: Vec<Element>,
    #[serde(default)]
    pub families: Vec<LoadedFamily>,
    /// 객체 -> 인스턴스 매개변수 값
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub instance_values: std::collections::BTreeMap<u64, std::collections::BTreeMap<String, f64>>,
    /// 객체 -> 경사 호스트에 맞춘 자세
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub tilts: std::collections::BTreeMap<u64, crate::host::Tilt>,
    /// 객체 -> 하위 구성요소 경로 -> 객체별 유형과 값
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub project_params: Vec<crate::params::ProjectParam>,
    /// 객체 -> 호스트 관계
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub hosting: std::collections::BTreeMap<u64, crate::host::Hosting>,
    /// 객체의 문자 값: 매개변수 이름 -> 값
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub instance_texts: std::collections::BTreeMap<u64, std::collections::BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub nested_values: std::collections::BTreeMap<u64, std::collections::BTreeMap<String, crate::nested::PartValue>>,
    #[serde(default)]
    pub terrain: Option<Terrain>,
    #[serde(default)]
    pub sections: Vec<Section>,
    #[serde(default)]
    pub dimensions: Vec<Dimension>,
    #[serde(default)]
    pub rooms: Vec<Room>,
    #[serde(default)]
    pub sheets: Vec<Sheet>,
    #[serde(default)]
    pub underlays: Vec<Underlay>,
    #[serde(default)]
    pub view_settings: std::collections::BTreeMap<String, ViewSettings>,
    /// 고정한 객체
    #[serde(default)]
    pub pinned: std::collections::BTreeSet<u64>,
    #[serde(default)]
    pub notes: Vec<Note>,
    /// 평면에 문·창 태그를 표시
    #[serde(default)]
    pub tags: bool,
    #[serde(default)]
    pub holes: Vec<Hole>,
    #[serde(default)]
    pub groups: Vec<Vec<u64>>,
    /// 상세선과 참조 평면
    #[serde(default)]
    pub lines: Vec<DetailLine>,
    /// 지정점 표고
    #[serde(default)]
    pub spots: Vec<Spot>,
    #[serde(default)]
    pub plan_views: Vec<PlanView>,
    /// 벽 -> 윗면을 부착한 지붕
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub attached: std::collections::BTreeMap<u64, u64>,
    #[serde(default)]
    pub regions: Vec<Region>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slopes: Vec<crate::extras::Slope>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub panels: Vec<crate::extras::Panel>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curtain_grids: Vec<crate::extras::CurtainGrid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub materials: Vec<crate::extras::Preset>,
    /// 탐색기 폴더: 뷰 키 -> 폴더 이름
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub folders: std::collections::BTreeMap<String, String>,
    /// 프로젝트 좌표: 원점의 실제 위치
    #[serde(default, skip_serializing_if = "Location::is_default")]
    pub location: Location,
    /// IFC 사용자 지정 속성 세트 정의 (탭 구분 텍스트)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ifc_mapping: String,
    /// Clash Detective 검사와 결과
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clash_tests: Vec<crate::analysis::ClashTest>,
    /// BCF 이슈
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub issues: Vec<crate::bcf::Topic>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub viewpoints: Vec<crate::viewpoint::Viewpoint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sets: Vec<crate::sets::SelectionSet>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<crate::timeliner::Task>,
    /// 뷰 키 -> 선 표시와 상세 수준
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub graphics: std::collections::BTreeMap<String, crate::graphics::Graphics>,
    /// 뷰 키 -> 연결한 템플릿 이름. 템플릿을 다시 저장하면 연결된 뷰도 바뀐다.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub template_links: std::collections::BTreeMap<String, String>,
    /// 뷰 템플릿
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub templates: Vec<crate::graphics::ViewTemplate>,
    /// 잠근 치수. 편집 후에도 값이 유지되어야 한다.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locks: Vec<Lock>,
    /// 결합을 막은 벽 끝 (벽 id, 0=시작 1=끝)
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub unjoined: std::collections::BTreeSet<(u64, u8)>,
    /// 요소의 마크·주석
    /// 뷰 키별 필터
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub view_filters: std::collections::BTreeMap<String, Vec<crate::graphics::ViewFilter>>,
    /// 뷰 키별 객체 재지정: 색, 또는 None이면 영구 숨김
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub view_overrides: std::collections::BTreeMap<String, std::collections::BTreeMap<u64, Option<[u8; 3]>>>,
    /// 시트별 개정 내역 (날짜, 내용). 표제란 위에 표로 쓴다.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub revisions: std::collections::BTreeMap<u64, Vec<(String, String)>>,
    /// 프로젝트 정보. 시트 표제란에 쓴다.
    #[serde(default, skip_serializing_if = "ProjectInfo::is_empty")]
    pub info: ProjectInfo,
    /// 일람표와 물량표에 적용하는 공정 필터
    #[serde(default, skip_serializing_if = "is_default_phase")]
    pub schedule_phase: crate::phase::PhaseFilter,
    /// 요소의 공정. 없으면 신축
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub phasing: std::collections::BTreeMap<u64, crate::phase::Phase>,
    #[serde(default)]
    pub remarks: std::collections::BTreeMap<u64, Remark>,
    #[serde(default)]
    pub hidden_categories: Vec<Category>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct DetailLine {
    pub id: u64,
    pub level: u64,
    pub a: DVec2,
    pub b: DVec2,
    /// 참조 평면은 모든 평면 뷰에 보인다.
    #[serde(default)]
    pub reference: bool,
}

impl DetailLine {
    pub fn visible_on(&self, level: u64) -> bool {
        self.reference || self.level == level
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Spot {
    pub id: u64,
    pub level: u64,
    pub position: DVec2,
}

/// 평면 뷰의 설정. id 0은 레벨의 원래 뷰, 나머지는 복제한 뷰.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct PlanView {
    pub id: u64,
    pub level: u64,
    pub name: String,
    /// 축척의 분모. 도면에 놓을 때 쓴다.
    pub scale: f64,
    /// 레벨에서 절단면까지의 높이
    pub cut: f64,
    /// 자르기 영역 [최소, 최대]
    #[serde(default)]
    pub crop: Option<[DVec2; 2]>,
    /// 룸 이름별로 바닥을 색으로 채운다 (Color Fill).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub color_fill: bool,
}

/// 채워진 영역(해치) 또는 구름형 수정기호
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Region {
    pub id: u64,
    pub level: u64,
    pub points: Vec<DVec2>,
    #[serde(default)]
    pub cloud: bool,
}

impl Region {
    /// 닫힌 외곽선. 수정기호는 변마다 반원을 잇는다.
    pub fn outline(&self) -> Vec<DVec2> {
        let n = self.points.len();
        if !self.cloud {
            return self.points.iter().chain(self.points.first()).copied().collect();
        }
        let area: f64 = (0..n).map(|i| self.points[i].perp_dot(self.points[(i + 1) % n])).sum();
        let mut out = Vec::new();
        for i in 0..n {
            let (a, b) = (self.points[i], self.points[(i + 1) % n]);
            let count = (a.distance(b) / 500.0).ceil().max(1.0) as usize;
            for k in 0..count {
                let (p, q) = (a.lerp(b, k as f64 / count as f64), a.lerp(b, (k + 1) as f64 / count as f64));
                let (center, half) = ((p + q) / 2.0, (p - q) / 2.0);
                let turn = std::f64::consts::PI * area.signum();
                out.extend((0..=8).map(|s| center + DVec2::from_angle(turn * s as f64 / 8.0).rotate(half)));
            }
        }
        out
    }

    /// 45도 해치선. 다각형 안쪽 구간만 남긴다.
    pub fn hatch(&self, spacing: f64) -> Vec<[DVec2; 2]> {
        if self.cloud || self.points.len() < 3 {
            return Vec::new();
        }
        let turn = DVec2::from_angle(std::f64::consts::FRAC_PI_4);
        let back = DVec2::new(turn.x, -turn.y);
        let local: Vec<DVec2> = self.points.iter().map(|p| back.rotate(*p)).collect();
        let (low, high) = local.iter().fold((f64::MAX, f64::MIN), |(l, h), p| (l.min(p.y), h.max(p.y)));
        let spacing = spacing.max((high - low) / 500.0);
        let mut out = Vec::new();
        let mut y = low + spacing / 2.0;
        while y < high {
            let mut xs: Vec<f64> = (0..local.len())
                .filter_map(|i| {
                    let (p, q) = (local[i], local[(i + 1) % local.len()]);
                    ((p.y > y) != (q.y > y)).then(|| p.x + (q.x - p.x) * (y - p.y) / (q.y - p.y))
                })
                .collect();
            xs.sort_by(f64::total_cmp);
            out.extend(xs.chunks_exact(2).map(|x| [turn.rotate(DVec2::new(x[0], y)), turn.rotate(DVec2::new(x[1], y))]));
            y += spacing;
        }
        out
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct Remark {
    pub mark: String,
    pub comments: String,
}

/// 정렬 치수. a, b는 잰 점이고 place는 치수선이 지나는 점.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Dimension {
    pub id: u64,
    pub level: u64,
    pub a: DVec2,
    pub b: DVec2,
    pub place: DVec2,
    /// 잰 점이 붙은 객체와 점 번호. 객체가 움직이면 치수도 따라간다.
    #[serde(default)]
    pub anchors: [Option<(u64, u8)>; 2],
    /// 0 정렬, 1 반지름 (a 중심, b 호 위), 2 각도 (vertex에서 a, b 방향)
    #[serde(default)]
    pub kind: u8,
    #[serde(default)]
    pub vertex: DVec2,
}

/// 치수 표시 단위. 0 mm, 1 cm, 2 m
pub static UNIT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// 표시 단위 1이 몇 mm인지와 그 이름
pub fn unit() -> (f64, &'static str) {
    match UNIT.load(std::sync::atomic::Ordering::Relaxed) {
        1 => (10.0, "cm"),
        2 => (1000.0, "m"),
        _ => (1.0, "mm"),
    }
}

/// 입력한 길이를 mm로. 단위를 붙이면 그 단위, 없으면 표시 단위로 읽는다.
pub fn parse_length(text: &str) -> Option<f64> {
    let text = text.trim().to_lowercase();
    let (number, factor) = [("mm", 1.0), ("cm", 10.0), ("m", 1000.0)]
        .iter()
        .find_map(|(name, f)| text.strip_suffix(name).map(|n| (n.trim(), *f)))
        .unwrap_or((text.as_str(), unit().0));
    number.parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| v * factor)
}

pub fn format_length(mm: f64) -> String {
    match UNIT.load(std::sync::atomic::Ordering::Relaxed) {
        1 => format!("{:.1}", mm / 10.0),
        2 => format!("{:.3}", mm / 1000.0),
        _ => format!("{mm:.0}"),
    }
}

impl Dimension {
    /// 화면·도면에 그리는 선분
    pub fn segments(&self) -> Vec<[DVec2; 2]> {
        match self.kind {
            1 => vec![[self.a, self.b]],
            2 => {
                let radius = self.vertex.distance(self.place);
                let (u, v) = ((self.a - self.vertex).normalize_or_zero(), (self.b - self.vertex).normalize_or_zero());
                let sweep = u.angle_to(v);
                let arc: Vec<DVec2> =
                    (0..=24).map(|i| self.vertex + DVec2::from_angle(sweep * i as f64 / 24.0).rotate(u) * radius).collect();
                let mut out: Vec<[DVec2; 2]> = arc.windows(2).map(|w| [w[0], w[1]]).collect();
                out.extend([[self.vertex, self.vertex + u * radius], [self.vertex, self.vertex + v * radius]]);
                out
            }
            _ => {
                let (a, b) = self.line();
                vec![[a, b], [self.a, a], [self.b, b]]
            }
        }
    }

    /// 값을 적는 위치와 글자
    pub fn label(&self) -> (DVec2, String) {
        match self.kind {
            1 => (self.a.lerp(self.b, 0.5), format!("R {}", format_length(self.a.distance(self.b)))),
            2 => {
                let (u, v) = ((self.a - self.vertex).normalize_or_zero(), (self.b - self.vertex).normalize_or_zero());
                let sweep = u.angle_to(v);
                (
                    self.vertex + DVec2::from_angle(sweep / 2.0).rotate(u) * self.vertex.distance(self.place),
                    format!("{:.1}°", sweep.abs().to_degrees()),
                )
            }
            _ => {
                let (a, b) = self.line();
                ((a + b) / 2.0, format_length(self.a.distance(self.b)))
            }
        }
    }

    /// 직선 두 개가 만나는 각도 치수. p, q는 각 직선을 클릭한 점. 평행하면 None.
    pub fn angle(id: u64, level: u64, first: (DVec2, DVec2), second: (DVec2, DVec2), p: DVec2, q: DVec2, place: DVec2) -> Option<Self> {
        let (d1, d2) = (first.1 - first.0, second.1 - second.0);
        let cross = d1.perp_dot(d2);
        if cross.abs() < 1e-6 * d1.length() * d2.length() {
            return None;
        }
        let vertex = first.0 + d1 * ((second.0 - first.0).perp_dot(d2) / cross);
        let toward = |d: DVec2, at: DVec2| vertex + d.normalize() * 1000.0 * (at - vertex).dot(d).signum();
        Some(Dimension { id, level, a: toward(d1, p), b: toward(d2, q), place, anchors: [None; 2], kind: 2, vertex })
    }

    /// 치수선의 두 끝
    pub fn line(&self) -> (DVec2, DVec2) {
        let n = (self.b - self.a).normalize_or_zero().perp();
        let off = n * (self.place - self.a).dot(n);
        (self.a + off, self.b + off)
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Room {
    pub id: u64,
    pub level: u64,
    pub name: String,
    pub position: DVec2,
    /// 룸 위치에서 태그(이름·면적)까지의 거리
    #[serde(default, skip_serializing_if = "is_origin")]
    pub tag: DVec2,
}

fn is_origin(p: &DVec2) -> bool {
    *p == DVec2::ZERO
}

impl Room {
    pub fn tag_at(&self) -> DVec2 {
        self.position + self.tag
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum SheetView {
    Plan(u64),
    Elevation(usize),
    Section(u64),
    PlanCopy(u64, u64),
    /// 일람표와 물량표
    Schedule(Category),
    RoomSchedule,
    Takeoff,
}

/// 시트에 배치한 뷰. position은 뷰 중심의 종이 위 좌표(mm), scale은 축척의 분모.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Viewport {
    pub view: SheetView,
    pub position: DVec2,
    pub scale: f64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Sheet {
    pub id: u64,
    pub number: String,
    pub name: String,
    /// A1이면 true, 아니면 A3
    pub large: bool,
    pub viewports: Vec<Viewport>,
}

impl Sheet {
    pub fn size(&self) -> DVec2 {
        if self.large { DVec2::new(841.0, 594.0) } else { DVec2::new(420.0, 297.0) }
    }
}

/// 가져온 DXF 밑그림. 평면에 흐리게 그리고 끝점에 스냅한다.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Underlay {
    pub id: u64,
    pub level: u64,
    pub name: String,
    pub lines: Vec<[DVec2; 2]>,
    #[serde(default)]
    pub texts: Vec<(DVec2, f64, String)>,
    /// 가져온 뒤 돌린 각도(도)
    #[serde(default)]
    pub angle: f64,
    /// 모델 위에 그릴지 여부. 레빗처럼 기본은 뒤(배경).
    #[serde(default)]
    pub front: bool,
    /// IFC 링크의 3D 형상 (mm)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mesh: Vec<[DVec3; 3]>,
    /// 링크 모델의 객체 (읽기 전용). 예전 파일에는 없다.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub objects: Vec<LinkObject>,
    /// 원본 모델 식별자
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model_id: String,
    /// 다시 불러올 파일 경로
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    /// 불러온 좌표에서 옮긴 거리 (회전 `angle` 뒤에 더한다)
    #[serde(default, skip_serializing_if = "is_origin")]
    pub shift: DVec2,
}

/// 링크 모델의 객체 하나. 형상은 `Underlay::mesh`의 `start`부터 `len`개
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct LinkObject {
    /// 이 프로젝트 안의 번호 (원본 객체와 겹치지 않는다)
    pub id: u64,
    /// 원본 파일에서의 객체 번호
    #[serde(default)]
    pub source_id: u64,
    #[serde(default)]
    pub guid: String,
    /// IFC 클래스 또는 Giteul 분류
    #[serde(default)]
    pub class: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub family: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub type_name: String,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub properties: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub start: usize,
    #[serde(default)]
    pub len: usize,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

impl Underlay {
    pub fn center(&self) -> DVec2 {
        let (lo, hi) =
            self.lines.iter().flatten().fold((DVec2::splat(f64::MAX), DVec2::splat(f64::MIN)), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        if lo.x > hi.x { DVec2::ZERO } else { (lo + hi) / 2.0 }
    }

    /// 중심을 옮기고 지정한 각도로 돌린다.
    pub fn place(&mut self, center: DVec2, angle: f64) {
        let old = self.center();
        let turn = DVec2::from_angle((angle - self.angle).to_radians());
        // 중심은 회전할 때마다 범위가 달라지므로 회전 전 중심을 축으로 돈다.
        let map = |p: DVec2| center + turn.rotate(p - old);
        self.lines.iter_mut().flatten().for_each(|p| *p = map(*p));
        self.texts.iter_mut().for_each(|t| t.0 = map(t.0));
        self.mesh.iter_mut().flatten().for_each(|p| *p = map(p.truncate()).extend(p.z));
        self.shift = map(self.shift);
        self.angle = angle;
    }
}

/// 화면 스타일
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Default)]
pub enum Style {
    Wireframe,
    HiddenLine,
    #[default]
    Shaded,
    Consistent,
}

/// 3D·입면·단면 뷰마다의 표시 설정
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(default)]
pub struct ViewSettings {
    pub style: Style,
    pub shadows: bool,
    /// 태양의 방위각(북에서 시계 방향)과 고도 (도)
    pub azimuth: f64,
    pub altitude: f64,
    /// 3D 단면 상자 [최소, 최대]
    pub section_box: Option<[DVec3; 2]>,
    /// 이 뷰에서만 끈 분류 (commands::CATEGORIES 순번의 비트)
    pub hidden: u32,
    /// 이 뷰의 공정 필터
    pub phase: crate::phase::PhaseFilter,
}

impl Default for ViewSettings {
    fn default() -> Self {
        Self {
            style: Style::Shaded,
            shadows: false,
            azimuth: 150.0,
            altitude: 40.0,
            section_box: None,
            hidden: 0,
            phase: Default::default(),
        }
    }
}

/// 평면의 문자 주석. height는 모델 좌표의 글자 높이.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Note {
    pub id: u64,
    pub level: u64,
    pub position: DVec2,
    pub text: String,
    pub height: f64,
}

/// 바닥의 직사각형 개구부
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Hole {
    pub id: u64,
    pub floor: u64,
    pub min: DVec2,
    pub max: DVec2,
}

/// 계단 분류에 속하는 경사로 패밀리
pub const RAMP: &str = "Ramp";
pub const SPIRAL: &str = "Spiral Stair";
pub const LIGHT: &str = "Ceiling Light";

/// 아래·위 다각형을 잇는 입체. 모든 3D 형상은 이것으로 만든다.
#[derive(Debug, Clone)]
pub struct Prism {
    pub owner: u64,
    pub category: Category,
    pub poly: Vec<DVec2>,
    pub z0: f64,
    pub z1: f64,
    pub material: Option<Material>,
    /// 윗면 다각형이 아랫면과 다를 때 (원뿔, 회전 형상)
    pub top: Option<Vec<DVec2>>,
    /// 옆면별 곡면 법선 [p0 아래, p1 아래, p1 위, p0 위]. 없으면 각도로 판단한다.
    pub normals: Option<Vec<Option<[DVec3; 4]>>>,
    /// 아래·위 윤곽선을 그릴지
    pub rings: [bool; 2],
    /// 그리지 않는 옆면 (이웃 조각과 맞닿은 면)
    pub hidden: Vec<usize>,
    /// 보이드로 뚫린 조각: 꼭짓점별 세로선 여부. 있으면 hidden 변의 위아래 선도 긋지 않는다.
    pub posts: Option<Vec<bool>>,
    /// 기울임: (기준점, 기울기). 위아래 면을 함께 기울인다.
    pub tilt: Option<(DVec2, DVec2)>,
    /// 공유 중첩 패밀리의 형상이면 그 경로
    pub part: Option<String>,
    /// 중첩 패밀리의 형상이면 가장 깊은 배치의 경로 (공유 여부와 무관)
    pub nest: Option<String>,
}

/// 인접한 옆면의 각도가 이보다 작으면 곡면으로 보고 부드럽게 칠한다.
const SMOOTH_COS: f64 = 0.866;

impl Prism {
    pub fn new(owner: u64, category: Category, poly: Vec<DVec2>, z0: f64, z1: f64) -> Self {
        Prism {
            owner,
            category,
            poly,
            z0,
            z1,
            material: None,
            top: None,
            normals: None,
            rings: [true, true],
            hidden: vec![],
            posts: None,
            tilt: None,
            part: None,
            nest: None,
        }
    }
    pub fn top_poly(&self) -> &[DVec2] {
        self.top.as_deref().unwrap_or(&self.poly)
    }
    /// 기울임 때문에 그 평면 위치에서 올라가는 높이
    pub fn lift(&self, p: DVec2) -> f64 {
        self.tilt.map_or(0.0, |(origin, gradient)| gradient.dot(p - origin))
    }
    /// 변 i의 위·아래 선을 긋는지
    pub fn draws_edge(&self, i: usize) -> bool {
        self.posts.is_none() || !self.hidden.contains(&i)
    }
    /// 꼭짓점 i의 세로선을 긋는지
    pub fn draws_post(&self, i: usize) -> bool {
        self.posts.as_ref().map_or_else(|| !self.smooth_at(i), |p| p[i])
    }
    pub fn volume(&self) -> f64 {
        let mid: Vec<DVec2> = self.poly.iter().zip(self.top_poly()).map(|(a, b)| (*a + *b) / 2.0).collect();
        (polygon_area(&self.poly).abs() + 4.0 * polygon_area(&mid).abs() + polygon_area(self.top_poly()).abs()) / 6.0 * (self.z1 - self.z0)
    }
    fn face_normal(&self, i: usize) -> DVec3 {
        let j = (i + 1) % self.poly.len();
        let top = self.top_poly();
        let at = |p: DVec2, z: f64| DVec3::new(p.x, p.y, z + self.lift(p));
        let (p, q, r, s) = (at(self.poly[i], self.z0), at(self.poly[j], self.z0), at(top[j], self.z1), at(top[i], self.z1));
        let n = (r - p).cross(s - q).normalize_or_zero();
        if polygon_area(&self.poly) > 0.0 { n } else { -n }
    }
    /// 꼭짓점 i의 모서리가 곡면의 일부인지
    pub fn smooth_at(&self, i: usize) -> bool {
        let n = self.poly.len();
        let previous = (i + n - 1) % n;
        match &self.normals {
            Some(list) => list[i].is_some() && list[previous].is_some(),
            None => self.face_normal(previous).dot(self.face_normal(i)) > SMOOTH_COS,
        }
    }
    /// 삼각형 목록 (꼭짓점별 법선, 꼭짓점).
    pub fn triangles(&self) -> Vec<([DVec3; 3], [DVec3; 3])> {
        let mut out = Vec::new();
        let at = |p: DVec2, z: f64| DVec3::new(p.x, p.y, z + self.lift(p));
        let up = self.tilt.map_or(DVec3::Z, |(_, g)| DVec3::new(-g.x, -g.y, 1.0).normalize());
        for t in triangulate(&self.poly) {
            out.push(([-up; 3], [at(t[0], self.z0), at(t[2], self.z0), at(t[1], self.z0)]));
        }
        for t in triangulate(self.top_poly()) {
            out.push(([up; 3], [at(t[0], self.z1), at(t[1], self.z1), at(t[2], self.z1)]));
        }
        let n = self.poly.len();
        let top = self.top_poly();
        let ccw = polygon_area(&self.poly) > 0.0;
        let faces: Vec<DVec3> = (0..n).map(|i| self.face_normal(i)).collect();
        for i in 0..n {
            if self.hidden.contains(&i) {
                continue;
            }
            let j = (i + 1) % n;
            let corners = [at(self.poly[i], self.z0), at(self.poly[j], self.z0), at(top[j], self.z1), at(top[i], self.z1)];
            let normals = match self.normals.as_ref().and_then(|l| l[i]) {
                Some(v) => v,
                None => {
                    let blend = |other: DVec3| {
                        if self.normals.is_none() && other.dot(faces[i]) > SMOOTH_COS { (other + faces[i]).normalize() } else { faces[i] }
                    };
                    let (start, end) = (blend(faces[(i + n - 1) % n]), blend(faces[j]));
                    [start, end, end, start]
                }
            };
            // 시계 방향 다각형은 감는 순서를 뒤집어 모든 면이 바깥을 향하게 한다.
            let turn = if ccw { [[0, 1, 2], [0, 2, 3]] } else { [[0, 2, 1], [0, 3, 2]] };
            for t in turn {
                out.push((t.map(|k| normals[k]), t.map(|k| corners[k])));
            }
        }
        out
    }
}

/// 다각형이 점을 덮는가 (경계 포함)
fn covers(poly: &[DVec2], p: DVec2) -> bool {
    let n = poly.len();
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let along = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
        if p.distance(a.lerp(b, along)) < 1.0 {
            return true;
        }
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (b.x - a.x) * (p.y - a.y) / (b.y - a.y) {
            inside = !inside;
        }
    }
    inside
}

pub fn polygon_area(p: &[DVec2]) -> f64 {
    (0..p.len()).map(|i| p[i].perp_dot(p[(i + 1) % p.len()])).sum::<f64>() / 2.0
}

pub fn point_in_polygon(pt: DVec2, p: &[DVec2]) -> bool {
    let mut inside = false;
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        if (a.y > pt.y) != (b.y > pt.y) && pt.x < a.x + (pt.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            inside = !inside;
        }
    }
    inside
}

pub fn segment_distance(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let d = b - a;
    let t = if d.length_squared() > 0.0 { ((p - a).dot(d) / d.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
    p.distance(a + d * t)
}

fn segments_cross(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
    let o = |p: DVec2, q: DVec2, r: DVec2| (q - p).perp_dot(r - p);
    o(a, b, c) * o(a, b, d) < 0.0 && o(c, d, a) * o(c, d, b) < 0.0
}

/// 스케치 경계선이 바닥·지붕을 만들 수 있는 모양인지 확인한다.
pub fn validate_boundary(p: &[DVec2]) -> Result<(), String> {
    if p.len() < 3 {
        return Err(tr("A boundary needs at least 3 points", "경계선은 점이 3개 이상이어야 합니다").into());
    }
    if polygon_area(p).abs() < 10_000.0 {
        return Err(tr("Area is too small", "면적이 너무 작습니다").into());
    }
    let n = p.len();
    for i in 0..n {
        for j in i + 1..n {
            if segments_cross(p[i], p[(i + 1) % n], p[j], p[(j + 1) % n]) {
                return Err(tr("Boundary lines intersect", "경계선이 서로 교차합니다").into());
            }
        }
    }
    Ok(())
}

/// 귀 자르기 방식의 삼각 분할 (단순 다각형).
pub fn triangulate(poly: &[DVec2]) -> Vec<[DVec2; 3]> {
    let mut v = poly.to_vec();
    if polygon_area(&v) < 0.0 {
        v.reverse();
    }
    let mut out = Vec::new();
    while v.len() > 3 {
        let n = v.len();
        let ear = (0..n).find(|&i| {
            let (a, b, c) = (v[(i + n - 1) % n], v[i], v[(i + 1) % n]);
            (b - a).perp_dot(c - b) > 0.0
                && !v.iter().any(|&p| {
                    p != a
                        && p != b
                        && p != c
                        && (b - a).perp_dot(p - a) >= 0.0
                        && (c - b).perp_dot(p - b) >= 0.0
                        && (a - c).perp_dot(p - c) >= 0.0
                })
        });
        let Some(i) = ear else {
            // 일직선 점이 남은 경우 하나를 제거하고 계속한다.
            v.remove(0);
            continue;
        };
        out.push([v[(i + n - 1) % n], v[i], v[(i + 1) % n]]);
        v.remove(i);
    }
    if v.len() == 3 {
        out.push([v[0], v[1], v[2]]);
    }
    out
}

fn line_intersection(p: DVec2, r: DVec2, q: DVec2, s: DVec2) -> Option<DVec2> {
    let den = r.perp_dot(s);
    if den.abs() < 1e-6 * r.length() * s.length() {
        return None;
    }
    Some(p + r * ((q - p).perp_dot(s) / den))
}

/// 결합까지 반영한 벽의 평면 형상.
#[derive(Debug, Clone, Copy)]
pub struct WallShape {
    pub curve: Curve,
    pub length: f64,
    pub half: f64,
    /// [왼쪽, 오른쪽] 끝점
    pub start: [DVec2; 2],
    pub end: [DVec2; 2],
}

impl WallShape {
    pub fn point(&self, s: f64) -> DVec2 {
        self.curve.point(s)
    }
    pub fn tangent(&self, s: f64) -> DVec2 {
        self.curve.tangent(s)
    }
    pub fn normal(&self, s: f64) -> DVec2 {
        self.tangent(s).perp()
    }
    /// 시작점에서 s만큼 떨어진 위치의 [왼쪽, 오른쪽]. 양 끝은 결합을 반영한다.
    pub fn cross_section(&self, s: f64) -> [DVec2; 2] {
        if s <= 0.5 {
            return self.start;
        }
        if s >= self.length - 0.5 {
            return self.end;
        }
        let (c, n) = (self.point(s), self.normal(s) * self.half);
        [c + n, c - n]
    }
    /// 평면 외곽선
    pub fn footprint(&self) -> Vec<DVec2> {
        let sections: Vec<[DVec2; 2]> = self.curve.stations().into_iter().map(|s| self.cross_section(s)).collect();
        sections.iter().map(|c| c[1]).chain(sections.iter().rev().map(|c| c[0])).collect()
    }
}

/// 다른 벽이 관통해서 비워야 하는 구간. a, b는 구간 양 끝의 [왼쪽, 오른쪽].
#[derive(Debug, Clone, Copy)]
pub struct Gap {
    pub from: f64,
    pub to: f64,
    pub a: [DVec2; 2],
    pub b: [DVec2; 2],
    pub z0: f64,
    pub z1: f64,
}

/// 프로젝트 원점의 측량 좌표(mm)와 진북 각도(도, 반시계 방향)
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Default)]
#[serde(default)]
pub struct Location {
    pub east: f64,
    pub north: f64,
    pub elevation: f64,
    pub angle: f64,
}

impl Location {
    /// 프로젝트의 평면 좌표를 측량 좌표로 바꾼다. 진북만큼 돌린 뒤 옮긴다.
    pub fn survey(&self, p: DVec2) -> DVec2 {
        DVec2::from_angle(self.angle.to_radians()).rotate(p) + DVec2::new(self.east, self.north)
    }
    pub fn is_default(&self) -> bool {
        *self == Location::default()
    }
}

/// 잠근 치수의 종류와 값 (mm)
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum Lock {
    /// 직선 벽의 길이
    Length { wall: u64, value: f64 },
    /// 나란한 두 직선 벽의 간격
    Spacing { first: u64, second: u64, value: f64 },
    /// 벽 시작점에서 문·창 중심까지의 거리
    Opening { id: u64, value: f64 },
    /// 곡선 벽의 반지름
    Radius { wall: u64, value: f64 },
    /// 영구 정렬 치수의 두 측정점 사이 거리
    Dimension { id: u64, value: f64 },
}

impl Project {
    /// 결합 우선순위: 구조층(없으면 전체)이 두꺼운 벽이 앞서고, 같으면 먼저 만든 벽이 앞선다.
    pub fn join_priority(&self, wall: u64) -> (u64, std::cmp::Reverse<u64>) {
        let core = self.element(wall).and_then(|e| self.ty(e.type_id)).map_or(0.0, |t| {
            let structure: f64 = t.layers.iter().filter(|l| l.function == 0).map(|l| l.thickness).sum();
            if t.layers.is_empty() { t.thickness } else { structure }
        });
        ((core * 1000.0) as u64, std::cmp::Reverse(wall))
    }

    /// 벽 끝의 결합 허용 여부를 바꾼다.
    pub fn set_joinable(&mut self, wall: u64, end: u8, allow: bool) {
        if self.pinned.contains(&wall) {
            return;
        }
        if allow {
            self.unjoined.remove(&(wall, end));
        } else {
            self.unjoined.insert((wall, end));
        }
    }

    /// 우선순위가 높은 직선 벽이 가운데를 가로지르는 구간 (십자 교차).
    pub fn wall_gaps(&self, id: u64) -> Vec<Gap> {
        let straight = |e: &Element| {
            let curve = self.centerline(e).filter(|(c, _)| !c.is_arc())?;
            (self.ty(e.type_id)?.family != CURTAIN).then_some(curve)
        };
        let Some(e) = self.element(id) else { return vec![] };
        let (Some((mine, half)), Some((z0, z1))) = (straight(e), self.wall_z(id)) else {
            let mut curved = self.curved_gaps(id);
            curved.sort_by(|a, b| a.from.total_cmp(&b.from));
            return curved;
        };
        let (dir, length) = (mine.tangent(0.0), mine.length());
        let normal = dir.perp() * half;
        let mut out = Vec::new();
        for o in &self.elements {
            if o.id == id || !matches!(o.kind, Kind::Wall { .. }) || self.join_priority(o.id) <= self.join_priority(id) {
                continue;
            }
            let (Some((other, ohalf)), Some((oz0, oz1))) = (straight(o), self.wall_z(o.id)) else { continue };
            let odir = other.tangent(0.0);
            let (olength, sine) = (other.length(), dir.perp_dot(odir));
            if sine.abs() < 0.1 || oz1.min(z1) - oz0.max(z0) <= 0.5 {
                continue;
            }
            let t = (other.a - mine.a).perp_dot(odir) / sine;
            let u = (other.a - mine.a).perp_dot(dir) / sine;
            // 끝이 닿는 경우(L·T)는 벽 끝 결합에서 처리한다.
            if t <= ohalf + 1.0 || t >= length - ohalf - 1.0 || u <= half + 1.0 || u >= olength - half - 1.0 {
                continue;
            }
            let face = |side: f64| other.a + odir.perp() * ohalf * side;
            let cut = |offset: DVec2| {
                let hit = |side: f64| (line_intersection(mine.a + offset, dir, face(side), odir).unwrap_or(mine.a) - mine.a).dot(dir);
                (hit(1.0).min(hit(-1.0)), hit(1.0).max(hit(-1.0)))
            };
            let (left, right) = (cut(normal), cut(-normal));
            let section = |l: f64, r: f64| [mine.a + normal + dir * (l - normal.dot(dir)), mine.a - normal + dir * (r + normal.dot(dir))];
            let from = ((left.0 + right.0) / 2.0).clamp(0.0, length);
            let to = ((left.1 + right.1) / 2.0).clamp(0.0, length);
            out.push(Gap { from, to, a: section(left.0, right.0), b: section(left.1, right.1), z0: oz0, z1: oz1 });
        }
        out.extend(self.curved_gaps(id));
        out.sort_by(|a, b| a.from.total_cmp(&b.from));
        out
    }

    /// 어느 한쪽이 곡선 벽인 관통. 양쪽 면을 따라가며 상대 벽 안에 들어가는 구간을 찾는다.
    fn curved_gaps(&self, id: u64) -> Vec<Gap> {
        const STEPS: usize = 400;
        let solid = |e: &Element| self.ty(e.type_id).is_some_and(|t| t.family != CURTAIN);
        let Some(e) = self.element(id).filter(|e| solid(e)) else { return vec![] };
        let (Some((mine, half)), Some((z0, z1))) = (self.centerline(e), self.wall_z(id)) else { return vec![] };
        let length = mine.length();
        let mut out = Vec::new();
        for o in &self.elements {
            if o.id == id || !matches!(o.kind, Kind::Wall { .. }) || !solid(o) || self.join_priority(o.id) <= self.join_priority(id) {
                continue;
            }
            let (Some((other, ohalf)), Some((oz0, oz1))) = (self.centerline(o), self.wall_z(o.id)) else { continue };
            if (!mine.is_arc() && !other.is_arc()) || oz1.min(z1) - oz0.max(z0) <= 0.5 {
                continue;
            }
            // 끝이 닿는 경우는 벽 끝 결합에서 처리한다.
            let touches = |c: &Curve, p: DVec2, h: f64| c.project(p).1 <= h + 1.0;
            let ends = [other.a, other.b].iter().any(|p| touches(&mine, *p, half));
            if ends || [mine.a, mine.b].iter().any(|p| touches(&other, *p, ohalf)) {
                continue;
            }
            let point = |s: f64, side: f64| mine.point(s) + mine.tangent(s).perp() * half * side;
            let inside = |s: f64, side: f64| other.project(point(s, side)).1 < ohalf;
            // 한쪽 면에서 상대 안에 있는 구간들
            let spans = |side: f64| {
                let mut list: Vec<(f64, f64)> = Vec::new();
                let mut start = None;
                for i in 0..=STEPS {
                    let s = length * i as f64 / STEPS as f64;
                    let edge = |mut lo: f64, mut hi: f64| {
                        let at_lo = inside(lo, side);
                        for _ in 0..30 {
                            let m = (lo + hi) / 2.0;
                            if inside(m, side) == at_lo { lo = m } else { hi = m }
                        }
                        (lo + hi) / 2.0
                    };
                    match (inside(s, side), start) {
                        (true, None) if i > 0 => start = Some(edge(s - length / STEPS as f64, s)),
                        (false, Some(from)) => {
                            list.push((from, edge(s - length / STEPS as f64, s)));
                            start = None;
                        }
                        _ => {}
                    }
                }
                list
            };
            let (left, right) = (spans(1.0), spans(-1.0));
            for (l, r) in left.iter().zip(&right) {
                let from = (l.0 + r.0) / 2.0;
                let to = (l.1 + r.1) / 2.0;
                out.push(Gap {
                    from,
                    to,
                    a: [point(l.0, 1.0), point(r.0, -1.0)],
                    b: [point(l.1, 1.0), point(r.1, -1.0)],
                    z0: oz0,
                    z1: oz1,
                });
            }
        }
        out
    }

    /// 높이 z의 평면에서 벽이 이어지는 구간들. 각 구간은 [왼쪽, 오른쪽] 단면의 나열이다.
    pub fn wall_runs(&self, id: u64, shape: &WallShape, z: f64) -> Vec<Vec<[DVec2; 2]>> {
        let mut runs = Vec::new();
        let mut run = Vec::new();
        let mut at = 0.0;
        let stations = shape.curve.stations();
        for gap in self.wall_gaps(id).into_iter().filter(|g| g.z0 <= z && z <= g.z1) {
            if gap.from < at {
                continue;
            }
            run.extend(stations.iter().filter(|s| **s >= at && **s < gap.from).map(|s| shape.cross_section(*s)));
            run.push(gap.a);
            runs.push(std::mem::take(&mut run));
            run.push(gap.b);
            at = gap.to;
        }
        run.extend(stations.iter().filter(|s| **s >= at && (at == 0.0 || **s > at)).map(|s| shape.cross_section(*s)));
        runs.push(run);
        runs.retain(|r| r.len() > 1);
        runs
    }

    pub fn new() -> Self {
        let mut p = Project {
            format: "giteul-project".into(),
            format_version: FORMAT_VERSION,
            name: "New Project".into(),
            next_id: 1,
            levels: vec![],
            types: vec![],
            grids: vec![],
            elements: vec![],
            families: vec![],
            instance_values: Default::default(),
            tilts: Default::default(),
            nested_values: Default::default(),
            project_params: Default::default(),
            instance_texts: Default::default(),
            hosting: Default::default(),
            terrain: None,
            sections: vec![],
            dimensions: vec![],
            rooms: vec![],
            sheets: vec![],
            underlays: vec![],
            view_settings: Default::default(),
            pinned: Default::default(),
            notes: vec![],
            tags: false,
            holes: vec![],
            groups: vec![],
            lines: vec![],
            spots: vec![],
            attached: Default::default(),
            plan_views: vec![],
            regions: vec![],
            unjoined: Default::default(),
            locks: vec![],
            location: Default::default(),
            ifc_mapping: String::new(),
            clash_tests: vec![],
            issues: vec![],
            viewpoints: vec![],
            sets: vec![],
            tasks: vec![],
            folders: Default::default(),
            slopes: vec![],
            panels: vec![],
            curtain_grids: vec![],
            materials: vec![],
            graphics: Default::default(),
            templates: vec![],
            template_links: Default::default(),
            remarks: Default::default(),
            hidden_categories: vec![],
            phasing: Default::default(),
            view_filters: Default::default(),
            info: Default::default(),
            revisions: Default::default(),
            schedule_phase: Default::default(),
            view_overrides: Default::default(),
        };
        p.add_level("Level 1", 0.0);
        p.add_level("Level 2", 3000.0);
        use Category::*;
        for (cat, family, name, t, w, h, s) in [
            (Wall, "Basic Wall", "Generic 200mm", 200.0, 0.0, 0.0, 0.0),
            (Wall, "Basic Wall", "Generic 100mm", 100.0, 0.0, 0.0, 0.0),
            (Wall, "Basic Wall", "Exterior 300mm", 300.0, 0.0, 0.0, 0.0),
            (Door, "Single Flush Door", "900 x 2100", 0.0, 900.0, 2100.0, 0.0),
            (Door, "Single Flush Door", "800 x 2100", 0.0, 800.0, 2100.0, 0.0),
            (Window, "Fixed Window", "1200 x 1200", 0.0, 1200.0, 1200.0, 900.0),
            (Window, "Fixed Window", "600 x 600", 0.0, 600.0, 600.0, 1500.0),
            (Floor, "Floor", "Generic 150mm", 150.0, 0.0, 0.0, 0.0),
            (Roof, "Basic Roof", "Flat 250mm", 250.0, 0.0, 0.0, 0.0),
        ] {
            let id = p.take_id();
            p.types.push(FamilyType {
                id,
                category: cat,
                family: family.into(),
                name: name.into(),
                thickness: t,
                width: w,
                height: h,
                sill: s,
                source: 0,
                color: None,
                pattern: 0,
                layers: vec![],
                grid: 0.0,
                rail: None,
                wrap: false,
            });
        }
        p.ensure_types();
        p
    }

    pub fn take_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn add_level(&mut self, name: &str, elevation: f64) -> u64 {
        let id = self.take_id();
        self.levels.push(Level { id, name: name.into(), elevation });
        self.levels.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
        id
    }

    pub fn add_grid(&mut self, a: DVec2, b: DVec2) -> u64 {
        let id = self.take_id();
        let mut n = self.grids.len() + 1;
        while self.grids.iter().any(|g| g.name == n.to_string()) {
            n += 1;
        }
        self.grids.push(Grid { id, name: n.to_string(), a, b });
        id
    }

    /// 치수를 붙일 수 있는 점: 벽·그리드의 양 끝, 기둥·구성요소의 위치
    fn anchor_points(&self) -> Vec<((u64, u8), DVec2)> {
        let mut out = Vec::new();
        for e in &self.elements {
            match e.kind {
                Kind::Wall { a, b, .. } => out.extend([((e.id, 0), a), ((e.id, 1), b)]),
                Kind::Column { position, .. } | Kind::Component { position, .. } => out.push(((e.id, 0), position)),
                _ => {}
            }
        }
        for g in &self.grids {
            out.extend([((g.id, 0), g.a), ((g.id, 1), g.b)]);
        }
        out
    }

    pub fn anchor_at(&self, p: DVec2) -> Option<(u64, u8)> {
        self.anchor_points().into_iter().find(|x| x.1.distance(p) < 1.0).map(|x| x.0)
    }

    /// 연결된 치수의 측정점을 현재 객체 위치로 맞춘다.
    pub fn update_dimensions(&mut self) {
        if self.dimensions.is_empty() {
            return;
        }
        let points = self.anchor_points();
        let at = |anchor: Option<(u64, u8)>| anchor.and_then(|a| points.iter().find(|x| x.0 == a)).map(|x| x.1);
        for d in &mut self.dimensions {
            if let Some(p) = at(d.anchors[0]) {
                // 치수선은 측정점과 함께 움직인다.
                d.place += p - d.a;
                d.a = p;
            }
            if let Some(p) = at(d.anchors[1]) {
                d.b = p;
            }
        }
    }

    pub fn set_elevation(&mut self, level: u64, elevation: f64) {
        if let Some(l) = self.levels.iter_mut().find(|l| l.id == level) {
            l.elevation = elevation;
        }
        self.levels.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
    }

    /// 곡선 벽의 반지름을 바꾼다. 중심과 중심각은 그대로 둔다.
    pub fn set_radius(&mut self, id: u64, radius: f64) {
        let Some(Kind::Wall { a, b, bulge, .. }) = self.element(id).map(|e| e.kind.clone()) else { return };
        let curve = crate::curve::Curve { a, b, bulge };
        if curve.is_arc() {
            let (center, share) = (curve.center(), radius / curve.radius());
            self.transform(&[id], |p| center + (p - center) * share);
        }
    }

    /// 직선 벽의 양옆에서 가장 가까운 나란한 벽까지 (시작점, 끝점, 이웃 쪽 방향). 중심선 거리.
    pub fn neighbors(&self, id: u64) -> Vec<(DVec2, DVec2, DVec2)> {
        let Some(Kind::Wall { a, b, base, bulge, .. }) = self.element(id).map(|e| e.kind.clone()) else { return vec![] };
        if bulge != 0.0 {
            return vec![];
        }
        let Some(dir) = (b - a).try_normalize() else { return vec![] };
        let (normal, length) = (dir.perp(), a.distance(b));
        let mut best: [Option<(f64, DVec2)>; 2] = [None; 2];
        for e in self.elements.iter().filter(|e| e.id != id) {
            let Kind::Wall { a: c, b: d, base: other, bulge, .. } = e.kind else { continue };
            if other != base || bulge != 0.0 || (d - c).normalize_or_zero().perp_dot(dir).abs() > 1e-3 {
                continue;
            }
            // 겹치는 구간의 가운데에서 잰다.
            let (s, t) = ((c - a).dot(dir), (d - a).dot(dir));
            let (low, high) = (s.min(t).max(0.0), s.max(t).min(length));
            let offset = (c - a).dot(normal);
            if high - low < 1.0 || offset.abs() < 1.0 {
                continue;
            }
            let side = usize::from(offset < 0.0);
            if best[side].is_none_or(|(o, _)| offset.abs() < o.abs()) {
                best[side] = Some((offset, a + dir * ((low + high) / 2.0)));
            }
        }
        best.into_iter().flatten().map(|(offset, from)| (from, from + normal * offset, normal * offset.signum())).collect()
    }

    pub fn plan_settings(&self, level: u64, id: u64) -> PlanView {
        self.plan_views.iter().find(|v| v.level == level && v.id == id).cloned().unwrap_or(PlanView {
            id,
            level,
            name: String::new(),
            scale: 100.0,
            cut: 1200.0,
            crop: None,
            color_fill: false,
        })
    }

    pub fn set_plan_settings(&mut self, view: PlanView) {
        match self.plan_views.iter_mut().find(|v| v.level == view.level && v.id == view.id) {
            Some(old) => *old = view,
            None => self.plan_views.push(view),
        }
    }

    /// 없어진 뷰를 가리키는 뷰포트는 시트에서 뺀다.
    pub fn prune_viewports(&mut self) {
        let Project { sheets, levels, sections, plan_views, .. } = self;
        for sheet in sheets {
            sheet.viewports.retain(|v| match v.view {
                SheetView::Plan(level) => levels.iter().any(|l| l.id == level),
                SheetView::PlanCopy(level, id) => levels.iter().any(|l| l.id == level) && plan_views.iter().any(|p| p.id == id),
                SheetView::Section(id) => sections.iter().any(|s| s.id == id),
                SheetView::Elevation(_) | SheetView::Schedule(_) | SheetView::RoomSchedule | SheetView::Takeoff => true,
            });
        }
    }

    pub fn duplicate_plan(&mut self, level: u64, id: u64) -> u64 {
        let mut view = self.plan_settings(level, id);
        let count = self.plan_views.iter().filter(|v| v.level == level && v.id != 0).count() + 1;
        let base = self.level(level).map_or_else(String::new, |l| l.name.clone());
        view.id = self.take_id();
        view.name = format!("{base} Copy {count}");
        self.plan_views.push(view.clone());
        let (from, to) = (format!("plan{level}-{id}"), format!("plan{level}-{}", view.id));
        if let Some(s) = self.view_settings.get(&from).copied() {
            self.view_settings.insert(to.clone(), s);
        }
        self.set_graphics(&to, self.graphics_of(&from));
        view.id
    }

    /// 부착한 지붕의 (처마 높이, 경계, 경사도, 박공 변)
    fn attached_roof(&self, wall: u64) -> Option<(f64, &[DVec2], f64, &[usize])> {
        match &self.element(*self.attached.get(&wall)?)?.kind {
            Kind::Roof { level, offset, points, slope, gables } => Some((self.elevation(*level) + offset, points, *slope, gables)),
            _ => None,
        }
    }

    /// 벽 중심 위를 덮는 지붕에 부착한다. 덮는 지붕이 없으면 false.
    pub fn attach_to_roof(&mut self, wall: u64) -> bool {
        if self.pinned.contains(&wall) {
            return false;
        }
        let Some(Kind::Wall { a, b, bulge, .. }) = self.element(wall).map(|e| e.kind.clone()) else { return false };
        let curve = crate::curve::Curve { a, b, bulge };
        let middle = curve.point(curve.length() / 2.0);
        let found = self.elements.iter().find(|e| matches!(&e.kind, Kind::Roof { points, .. } if covers(points, middle))).map(|e| e.id);
        if let Some(roof) = found {
            self.attached.insert(wall, roof);
        }
        found.is_some()
    }

    const GABLE_STEPS: usize = 96;

    /// 박공의 처마 높이와, 벽 길이를 따라 잰 (위치, 처마 위 높이)
    fn gable_profile(&self, id: u64, shape: &WallShape) -> Option<(f64, Vec<f64>, Vec<f64>)> {
        let (eave, points, slope, gables) = self.attached_roof(id)?;
        if slope <= 0.0 {
            return None;
        }
        let rise = slope.to_radians().tan();
        // 경사 변까지의 거리 중 가장 가까운 것
        let height = |p: DVec2| {
            let n = points.len();
            let near = (0..n)
                .filter(|i| !gables.contains(i))
                .map(|i| {
                    let (a, b) = (points[i], points[(i + 1) % n]);
                    (b - a).normalize_or_zero().perp_dot(p - a).abs()
                })
                .fold(f64::MAX, f64::min);
            if near < f64::MAX && covers(points, p) { near * rise } else { 0.0 }
        };
        let at: Vec<f64> = (0..=Self::GABLE_STEPS).map(|i| shape.length * i as f64 / Self::GABLE_STEPS as f64).collect();
        let h: Vec<f64> = at.iter().map(|s| height(shape.point(*s))).collect();
        Some((eave, at, h))
    }

    /// 처마 위로 올라간 벽면의 면적 (mm²)
    pub fn gable_area(&self, id: u64) -> f64 {
        let Some((_, at, h)) = self.wall_shape(id).and_then(|s| self.gable_profile(id, &s)) else { return 0.0 };
        (1..at.len()).map(|i| (at[i] - at[i - 1]) * (h[i] + h[i - 1]) / 2.0).sum()
    }

    /// 처마 위로 올라간 벽(박공). 지붕 밑면 높이를 따라 상자와 쐐기로 쌓는다.
    fn gable(&self, id: u64, category: Category, shape: &WallShape) -> Vec<Prism> {
        let Some((eave, at, h)) = self.gable_profile(id, shape) else { return vec![] };
        // 기울기가 같은 구간은 합친다.
        let mut keep = vec![0];
        for i in 1..Self::GABLE_STEPS {
            if shape.curve.is_arc() || (h[i + 1] - 2.0 * h[i] + h[i - 1]).abs() > 0.5 {
                keep.push(i);
            }
        }
        keep.push(Self::GABLE_STEPS);
        let mut out = Vec::new();
        // 비스듬한 부분의 끝은 결합(마이터) 대신 직각으로 자른다. 마이터면 윗면이 뒤틀린다.
        let square = |s: f64| {
            let (c, n) = (shape.point(s), shape.normal(s) * shape.half);
            [c + n, c - n]
        };
        let ring = |a: [DVec2; 2], b: [DVec2; 2]| vec![a[1], b[1], b[0], a[0]];
        for w in keep.windows(2) {
            let (from, to) = (square(at[w[0]]), square(at[w[1]]));
            let poly = ring(from, to);
            let (h0, h1) = (h[w[0]], h[w[1]]);
            let (low, high) = (h0.min(h1), h0.max(h1));
            if low > 0.5 {
                // 평평한 아랫부분은 벽 결합을 그대로 따른다.
                let joined = ring(shape.cross_section(at[w[0]]), shape.cross_section(at[w[1]]));
                out.push(Prism::new(id, category, joined, eave, eave + low));
            }
            if high - low > 0.5 {
                // 윗면을 높은 쪽 끝의 얇은 띠로 모아 비스듬한 면을 만든다.
                let top = if h1 > h0 {
                    vec![from[1].lerp(to[1], 0.999), to[1], to[0], from[0].lerp(to[0], 0.999)]
                } else {
                    vec![from[1], to[1].lerp(from[1], 0.999), to[0].lerp(from[0], 0.999), from[0]]
                };
                out.push(Prism { top: Some(top), ..Prism::new(id, category, poly, eave + low, eave + high) });
            }
        }
        out
    }

    pub fn add_section(&mut self, a: DVec2, b: DVec2) -> u64 {
        let id = self.take_id();
        let n = (1..).find(|n| !self.sections.iter().any(|s| s.name == format!("Section {n}"))).unwrap_or(1);
        self.sections.push(Section { id, name: format!("Section {n}"), a, b });
        id
    }

    pub fn add_underlay(&mut self, level: u64, name: String, lines: Vec<[DVec2; 2]>, texts: Vec<(DVec2, f64, String)>) {
        let id = self.take_id();
        self.underlays.push(Underlay {
            id,
            level,
            name,
            lines,
            texts,
            angle: 0.0,
            front: false,
            mesh: vec![],
            objects: vec![],
            model_id: String::new(),
            path: String::new(),
            shift: DVec2::ZERO,
        });
    }

    pub fn add_sheet(&mut self) -> u64 {
        let id = self.take_id();
        let n = (1..).find(|n| !self.sheets.iter().any(|s| s.number == format!("A{}", 100 + n))).unwrap_or(1);
        self.sheets.push(Sheet { id, number: format!("A{}", 100 + n), name: "Sheet".into(), large: false, viewports: vec![] });
        id
    }

    /// 어떤 객체도 쓰지 않는 유형을 지운다. 분류·패밀리마다 하나는 남긴다. 지운 개수를 돌려준다.
    pub fn purge_unused(&mut self) -> usize {
        let used: std::collections::HashSet<u64> = self.elements.iter().map(|e| e.type_id).collect();
        let before = self.types.len();
        let mut kept: Vec<(Category, String)> =
            self.types.iter().filter(|t| used.contains(&t.id)).map(|t| (t.category, t.family.clone())).collect();
        self.types.retain(|t| {
            if used.contains(&t.id) {
                return true;
            }
            // 내장 패밀리는 그리기에 필요하므로 유형 하나를 남긴다.
            let key = (t.category, t.family.clone());
            if t.source == 0 && !kept.contains(&key) {
                kept.push(key);
                return true;
            }
            false
        });
        before - self.types.len()
    }

    pub fn add_line(&mut self, level: u64, a: DVec2, b: DVec2, reference: bool) -> u64 {
        let id = self.take_id();
        self.lines.push(DetailLine { id, level, a, b, reference });
        id
    }

    pub fn add_spot(&mut self, level: u64, position: DVec2) -> u64 {
        let id = self.take_id();
        self.spots.push(Spot { id, level, position });
        id
    }

    /// 그 위치에서 가장 높은 윗면의 높이. 객체가 없으면 지형, 그것도 없으면 레벨 높이.
    pub fn spot_height(&self, level: u64, at: DVec2) -> f64 {
        let top = self.prisms().iter().filter(|p| point_in_polygon(at, &p.poly)).map(|p| p.z1).fold(f64::MIN, f64::max);
        if top > f64::MIN {
            return top;
        }
        self.ground().and_then(|h| crate::terrain::Terrain::height_at(&h, at)).unwrap_or_else(|| self.elevation(level))
    }

    pub fn add_note(&mut self, level: u64, position: DVec2) -> u64 {
        let id = self.take_id();
        self.notes.push(Note { id, level, position, text: "Text".into(), height: 250.0 });
        id
    }

    /// 문·창 태그의 글자와 위치. 번호는 분류 안에서 유형의 순서다.
    pub fn opening_tags(&self, level: u64) -> Vec<(u64, DVec2, String)> {
        let z = self.elevation(level) + 1200.0;
        self.elements
            .iter()
            .filter_map(|e| {
                let Kind::Opening { host, along, flip, .. } = e.kind else { return None };
                let (w, (z0, z1), t) = (self.wall_shape(host)?, self.wall_z(host)?, self.ty(e.type_id)?);
                if z0 > z || z1 <= self.elevation(level) + 1.0 {
                    return None;
                }
                let n = self.types_of(t.category).position(|x| x.id == t.id)? + 1;
                let mark = if t.category == Category::Door { "D" } else { "W" };
                // 문이 열리는 반대쪽에 단다.
                let side = if flip { 1.0 } else { -1.0 };
                Some((e.id, w.point(along) + w.normal(along) * side * (w.half + 350.0), format!("{mark}{n}")))
            })
            .collect()
    }

    pub fn add_room(&mut self, level: u64, position: DVec2) -> u64 {
        let id = self.take_id();
        let n = (1..).find(|n| !self.rooms.iter().any(|r| r.name == format!("Room {n}"))).unwrap_or(1);
        self.rooms.push(Room { id, level, name: format!("Room {n}"), position, tag: DVec2::ZERO });
        id
    }

    /// 객체 외에 선택할 수 있는 것(그리드·단면·치수·룸)인지
    pub fn has(&self, id: u64) -> bool {
        self.element(id).is_some()
            || self.grids.iter().any(|x| x.id == id)
            || self.sections.iter().any(|x| x.id == id)
            || self.dimensions.iter().any(|x| x.id == id)
            || self.rooms.iter().any(|x| x.id == id)
            || self.link_object(id).is_some()
    }

    pub fn add(&mut self, type_id: u64, kind: Kind) -> u64 {
        let id = self.take_id();
        self.elements.push(Element { id, type_id, kind });
        id
    }

    pub fn level(&self, id: u64) -> Option<&Level> {
        self.levels.iter().find(|l| l.id == id)
    }
    pub fn ty(&self, id: u64) -> Option<&FamilyType> {
        self.types.iter().find(|t| t.id == id)
    }
    pub fn element(&self, id: u64) -> Option<&Element> {
        self.elements.iter().find(|e| e.id == id)
    }
    pub fn element_mut(&mut self, id: u64) -> Option<&mut Element> {
        self.elements.iter_mut().find(|e| e.id == id)
    }
    /// 유형이 로드한 패밀리의 것이면 그 패밀리 분류
    pub fn family_category(&self, type_id: u64) -> Option<FamilyCategory> {
        let source = self.ty(type_id)?.source;
        self.families.iter().find(|f| f.id == source).map(|f| f.family.category)
    }

    pub fn types_of(&self, c: Category) -> impl Iterator<Item = &FamilyType> {
        self.types.iter().filter(move |t| t.category == c)
    }
    pub fn category_of(&self, e: &Element) -> Category {
        self.ty(e.type_id).map_or(Category::Wall, |t| t.category)
    }

    pub fn elevation(&self, level: u64) -> f64 {
        self.level(level).map_or(0.0, |l| l.elevation)
    }

    pub fn wall_z(&self, id: u64) -> Option<(f64, f64)> {
        let Kind::Wall { base, base_offset, top, .. } = self.element(id)?.kind else { return None };
        let z0 = self.elevation(base) + base_offset;
        // 지붕에 부착한 벽은 처마 높이까지. 박공 부분은 gable에서 더한다.
        if let Some((eave, ..)) = self.attached_roof(id) {
            return Some((z0, eave.max(z0 + 1.0)));
        }
        let z1 = match top {
            WallTop::Unconnected(h) => z0 + h,
            WallTop::Level { level, offset } => self.elevation(level) + offset,
        };
        Some((z0, z1.max(z0 + 1.0)))
    }

    /// 결합 전의 중심선과 반두께
    fn centerline(&self, e: &Element) -> Option<(Curve, f64)> {
        let Kind::Wall { a, b, location, bulge, .. } = e.kind else { return None };
        let t = self.ty(e.type_id)?.thickness;
        Some((Curve { a, b, bulge }.offset(location.center_shift(t)), t / 2.0))
    }

    /// 벽 끝 결합: 끝점이 하나의 벽과 만나면 모서리를 비스듬히 맞추고(L),
    /// 다른 벽의 중간에 닿으면 그 벽의 면까지 맞춘다(T).
    pub fn wall_shape(&self, id: u64) -> Option<WallShape> {
        let e = self.element(id)?;
        let Kind::Wall { a: la, b: lb, base, .. } = e.kind else { return None };
        let (curve, half) = self.centerline(e)?;
        let (a, b) = (curve.a, curve.b);
        let length = curve.length();
        if a.distance(b) < 1.0 {
            return None;
        }
        let (n0, n1) = (curve.tangent(0.0).perp() * half, curve.tangent(length).perp() * half);
        let mut shape = WallShape { curve, length, half, start: [a + n0, a - n0], end: [b + n1, b - n1] };
        // 원호 벽은 끝점의 접선 방향으로 결합한다.
        let away = |c: &Curve, at_start: bool| if at_start { c.tangent(0.0) } else { -c.tangent(c.length()) };

        for (is_end, joint) in [(false, la), (true, lb)] {
            // 이 끝에서 벽이 뻗어 나가는 방향
            let out = away(&curve, !is_end);
            let endpoint = if is_end { b } else { a };
            let corner = |side: f64| endpoint + out.perp() * half * side;
            if self.unjoined.contains(&(id, is_end as u8)) {
                continue;
            }
            let mut meets = Vec::new();
            let mut tee = None;
            for o in &self.elements {
                let Kind::Wall { a: oa, b: ob, base: obase, bulge: obulge, .. } = o.kind else { continue };
                if o.id == id || obase != base {
                    continue;
                }
                if oa.distance(joint) < JOIN_TOL {
                    if !self.unjoined.contains(&(o.id, 0)) {
                        meets.push((o, true));
                    }
                } else if ob.distance(joint) < JOIN_TOL {
                    if !self.unjoined.contains(&(o.id, 1)) {
                        meets.push((o, false));
                    }
                } else if (Curve { a: oa, b: ob, bulge: obulge }).project(joint).1 < JOIN_TOL {
                    tee = Some(o);
                }
            }
            // 셋 이상이 만나면 주 벽 두 개를 잇고 나머지는 그 면에 맞댄다.
            let mut butt = Vec::new();
            if meets.len() > 1 {
                let mut ends: Vec<(u64, DVec2)> = vec![(id, out)];
                ends.extend(meets.iter().filter_map(|&(o, at_start)| Some((o.id, away(&self.centerline(o)?.0, at_start)))));
                let score = |x: usize, y: usize| {
                    let (p, q) = (self.join_priority(ends[x].0), self.join_priority(ends[y].0));
                    // 일직선으로 이어지는 쌍을 먼저, 그다음 우선순위가 높은 쌍
                    (ends[x].1.dot(ends[y].1) < -0.999, p.max(q), p.min(q))
                };
                let pairs = (0..ends.len()).flat_map(|x| (x + 1..ends.len()).map(move |y| (x, y)));
                if let Some((x, y)) = pairs.max_by_key(|&(x, y)| score(x, y)) {
                    let primary = [ends[x].0, ends[y].0];
                    if primary.contains(&id) {
                        meets.retain(|(o, _)| primary.contains(&o.id));
                    } else {
                        butt = meets.iter().filter(|(o, _)| primary.contains(&o.id)).copied().collect();
                        meets.clear();
                        tee = None;
                    }
                }
            }
            // result[0] = out 기준 왼쪽, result[1] = 오른쪽
            let mut result = None;
            if !butt.is_empty() {
                // 내 쪽을 향한 주 벽 면에서 가장 뒤로 물러난 곳까지
                let limit = 6.0 * half;
                let cut = |side: f64| {
                    let hits = butt.iter().filter_map(|&(o, at_start)| {
                        let (other, ohalf) = self.centerline(o)?;
                        let odir = away(&other, at_start);
                        let oend = if at_start { other.a } else { other.b };
                        let mut on = odir.perp();
                        if on.dot(out) < 0.0 {
                            on = -on;
                        }
                        let hit = line_intersection(corner(side), out, oend + on * ohalf, odir)?;
                        let back = (hit - corner(side)).dot(out);
                        (on.dot(out) > 1e-3 && back.abs() < limit + ohalf * 6.0).then_some((back, hit))
                    });
                    hits.max_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, p)| p)
                };
                if let (Some(l), Some(r)) = (cut(1.0), cut(-1.0)) {
                    result = Some([l, r]);
                }
            } else if meets.len() == 1 {
                let (o, at_start) = meets[0];
                if let Some((other, ohalf)) = self.centerline(o) {
                    let odir = away(&other, at_start);
                    let oend = if at_start { other.a } else { other.b };
                    let ocorner = |side: f64| oend + odir.perp() * ohalf * side;
                    // 내 왼쪽 면은 상대의 오른쪽 면과, 오른쪽 면은 상대의 왼쪽 면과 만난다.
                    let l = line_intersection(corner(1.0), out, ocorner(-1.0), odir);
                    let r = line_intersection(corner(-1.0), out, ocorner(1.0), odir);
                    if let (Some(l), Some(r)) = (l, r) {
                        let limit = 6.0 * half.max(ohalf);
                        if l.distance(endpoint) < limit && r.distance(endpoint) < limit {
                            result = Some([l, r]);
                        }
                    }
                }
            } else if meets.is_empty() {
                if let Some(o) = tee {
                    if let Some((other, ohalf)) = self.centerline(o) {
                        let at = other.project(endpoint).0.clamp(0.0, other.length());
                        let odir = other.tangent(at);
                        let mut on = odir.perp();
                        if on.dot(out) < 0.0 {
                            on = -on;
                        }
                        let face = other.point(at) + on * ohalf;
                        let l = line_intersection(corner(1.0), out, face, odir);
                        let r = line_intersection(corner(-1.0), out, face, odir);
                        if let (Some(l), Some(r)) = (l, r) {
                            result = Some([l, r]);
                        }
                    }
                }
            }
            if let Some([l, r]) = result {
                if is_end {
                    shape.end = [r, l];
                } else {
                    shape.start = [l, r];
                }
            }
        }
        Some(shape)
    }

    /// 벽에 있는 개구부 (시작, 끝, 아래 높이, 위 높이, 객체 id). 거리는 벽 시작점 기준, 높이는 절대값.
    pub fn openings(&self, wall: u64) -> Vec<(f64, f64, f64, f64, u64)> {
        let Some((z0, z1)) = self.wall_z(wall) else { return vec![] };
        let mut list: Vec<_> = self
            .elements
            .iter()
            .filter_map(|e| {
                let Kind::Opening { host, along, sill, .. } = e.kind else { return None };
                if host != wall {
                    return None;
                }
                let t = self.ty(e.type_id)?;
                let low = (z0 + sill).clamp(z0, z1);
                let high = (z0 + sill + t.height).clamp(z0, z1);
                Some((along - t.width / 2.0, along + t.width / 2.0, low, high, e.id))
            })
            .collect();
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
        list
    }

    /// 다른 벽이 가로지르고 있는 문·창.
    pub fn blocked_openings(&self) -> std::collections::BTreeSet<u64> {
        let mut out = std::collections::BTreeSet::new();
        for e in &self.elements {
            let Kind::Opening { host, .. } = e.kind else { continue };
            let Some(s) = self.wall_shape(host).filter(|s| !s.curve.is_arc()) else { continue };
            let (Some((from, to, low, high, _)), Some(_)) = (self.openings(host).into_iter().find(|o| o.4 == e.id), self.wall_z(host))
            else {
                continue;
            };
            let (dir, length) = (s.curve.tangent(0.0), s.length);
            let crossed = self.elements.iter().any(|o| {
                let Kind::Wall { a, b, bulge, .. } = o.kind else { return false };
                let Some((z0, z1)) = self.wall_z(o.id) else { return false };
                if o.id == host || bulge != 0.0 || z1.min(high) - z0.max(low) <= 0.5 {
                    return false;
                }
                let Some(hit) = line_intersection(s.curve.a, dir, a, b - a) else { return false };
                let along = (hit - s.curve.a).dot(dir);
                let across = (hit - a).dot(b - a) / (b - a).length_squared();
                let half = self.ty(o.type_id).map_or(0.0, |t| t.thickness / 2.0);
                // 벽 끝에서 만나는 L자 결합은 제외한다.
                along > 1.0 && along < length - 1.0 && (-1e-6..=1.0 + 1e-6).contains(&across) && along + half > from && along - half < to
            });
            if crossed {
                out.insert(e.id);
            }
        }
        out
    }

    /// 벽에 폭 width의 개구부를 넣을 수 있는 위치로 보정한다. 자리가 없으면 None.
    pub fn fit_opening(&self, wall: u64, along: f64, width: f64, ignore: u64) -> Option<f64> {
        let s = self.wall_shape(wall)?;
        if s.length < width {
            return None;
        }
        let along = along.clamp(width / 2.0, s.length - width / 2.0);
        let overlaps =
            self.openings(wall).iter().any(|o| o.4 != ignore && along - width / 2.0 < o.1 - 0.5 && along + width / 2.0 > o.0 + 0.5);
        // 다른 벽이 관통하는 곳에는 놓지 않는다.
        let crossed = self.wall_gaps(wall).iter().any(|g| along - width / 2.0 < g.to - 0.5 && along + width / 2.0 > g.from + 0.5);
        (!overlaps && !crossed).then_some(along)
    }

    /// 화면에 그릴 모든 3D 형상
    pub fn prisms(&self) -> Vec<Prism> {
        let mut out = Vec::new();
        for e in &self.elements {
            let category = self.category_of(e);
            let Some(t) = self.ty(e.type_id) else { continue };
            match &e.kind {
                Kind::Wall { .. } if t.family == CURTAIN => out.extend(self.curtain_prisms(e.id, t)),
                Kind::Wall { .. } => {
                    let (Some(s), Some((z0, z1))) = (self.wall_shape(e.id), self.wall_z(e.id)) else { continue };
                    let openings = self.openings(e.id);
                    let gaps = self.wall_gaps(e.id);
                    let mut cuts = s.curve.stations();
                    cuts.extend(gaps.iter().flat_map(|g| [g.from, g.to]));
                    cuts.extend(openings.iter().flat_map(|o| [o.0.clamp(0.0, s.length), o.1.clamp(0.0, s.length)]));
                    cuts.sort_by(f64::total_cmp);
                    cuts.dedup_by(|a, b| (*a - *b).abs() <= 0.5);
                    for w in cuts.windows(2) {
                        let section = |at: f64| {
                            let exact = gaps.iter().find_map(|g| match () {
                                _ if (g.from - at).abs() <= 0.5 => Some(g.a),
                                _ if (g.to - at).abs() <= 0.5 => Some(g.b),
                                _ => None,
                            });
                            exact.unwrap_or_else(|| s.cross_section(at))
                        };
                        let (from, to) = (section(w[0]), section(w[1]));
                        let normals = s.curve.is_arc().then(|| {
                            let n = |at: f64| {
                                let n = s.normal(at);
                                DVec3::new(n.x, n.y, 0.0)
                            };
                            let (a, b) = (n(w[0]), n(w[1]));
                            vec![Some([-a, -b, -b, -a]), None, Some([b, a, a, b]), None]
                        });
                        let mut push = |lo: f64, hi: f64| {
                            if hi - lo > 0.5 {
                                // 곡선 벽 내부의 이음면은 그리지 않는다.
                                let mut hidden = Vec::new();
                                let inner = |d: f64| {
                                    d > 0.5
                                        && d < s.length - 0.5
                                        && !openings.iter().any(|o| (o.0 - d).abs() <= 0.5 || (o.1 - d).abs() <= 0.5)
                                };
                                if normals.is_some() && inner(w[1]) {
                                    hidden.push(1);
                                }
                                if normals.is_some() && inner(w[0]) {
                                    hidden.push(3);
                                }
                                out.push(Prism {
                                    normals: normals.clone(),
                                    hidden,
                                    ..Prism::new(e.id, category, vec![from[1], to[1], to[0], from[0]], lo, hi)
                                });
                            }
                        };
                        let middle = (w[0] + w[1]) / 2.0;
                        let hole = openings.iter().find(|o| o.0 < middle && middle < o.1).map(|o| (o.2, o.3));
                        let hole = hole.or_else(|| gaps.iter().find(|g| g.from < middle && middle < g.to).map(|g| (g.z0, g.z1)));
                        match hole {
                            Some((low, high)) => {
                                push(z0, low.min(z1));
                                push(high.max(z0), z1);
                            }
                            None => push(z0, z1),
                        }
                    }
                    out.extend(self.gable(e.id, category, &s));
                }
                Kind::Opening { host, along, sill, flip, .. } => {
                    let (Some(s), Some((z0, _))) = (self.wall_shape(*host), self.wall_z(*host)) else { continue };
                    // 문짝 또는 유리판
                    let side = if *flip { -1.0 } else { 1.0 };
                    if t.source != 0 {
                        // 로드한 문·창 패밀리: X는 벽 방향, Y는 벽 두께 방향
                        out.extend(self.family_prisms(e.id, t, s.point(*along), s.tangent(*along), s.normal(*along) * -side, z0 + sill));
                        continue;
                    }
                    let (depth, offset) = if category == Category::Door { (40.0, (s.half - 20.0) * side) } else { (24.0, 0.0) };
                    let c = s.point(*along) + s.normal(*along) * offset;
                    let (h, d) = (s.tangent(*along) * (t.width / 2.0 - 1.0), s.normal(*along) * (depth / 2.0));
                    out.push(Prism::new(
                        e.id,
                        category,
                        vec![c - h - d, c + h - d, c + h + d, c - h + d],
                        z0 + sill,
                        z0 + sill + t.height - 1.0,
                    ));
                }
                Kind::Floor { level, offset, points } => {
                    let top = self.elevation(*level) + offset;
                    let gradient = self.slope_of(e.id);
                    let tilt = (gradient != DVec2::ZERO && !points.is_empty()).then(|| (points[0], gradient));
                    for piece in self.floor_pieces(e.id, points) {
                        out.push(Prism { tilt, ..Prism::new(e.id, category, piece, top - t.thickness, top) });
                    }
                }
                Kind::Roof { level, offset, points, slope, gables } => {
                    let bottom = self.elevation(*level) + offset;
                    out.push(Prism::new(e.id, category, points.clone(), bottom, bottom + t.thickness));
                    // 처마판 위에 경사면을 쌓는다. 볼록하지 않은 경계는 평지붕으로 남는다.
                    for (low, high, z0, z1) in roof::build(points, *slope, gables).unwrap_or_default() {
                        let base = bottom + t.thickness;
                        out.push(Prism { top: Some(high), ..Prism::new(e.id, category, low, base + z0, base + z1) });
                    }
                }
                Kind::Beam { level, offset, a, b } => {
                    let top = self.elevation(*level) + offset;
                    let side = (*b - *a).normalize_or(DVec2::X).perp() * (t.width / 2.0);
                    let poly = vec![*a - side, *b - side, *b + side, *a + side];
                    out.push(Prism::new(e.id, category, poly, top - t.thickness, top));
                }
                Kind::Column { level, offset, position, angle } => {
                    let z0 = self.elevation(*level) + offset;
                    let z1 = z0 + self.rise(*level);
                    let (x, y) = (DVec2::from_angle(*angle), DVec2::from_angle(*angle).perp());
                    if t.family == ROUND_COLUMN {
                        let poly: Vec<DVec2> = (0..32)
                            .map(|i| *position + DVec2::from_angle(std::f64::consts::TAU * i as f64 / 32.0) * (t.width / 2.0))
                            .collect();
                        let normal = |i: usize| {
                            let n = DVec2::from_angle(std::f64::consts::TAU * i as f64 / 32.0);
                            DVec3::new(n.x, n.y, 0.0)
                        };
                        let normals = (0..32).map(|i| Some([normal(i), normal(i + 1), normal(i + 1), normal(i)])).collect();
                        out.push(Prism { normals: Some(normals), ..Prism::new(e.id, category, poly, z0, z1) });
                    } else {
                        let (w, d) = (x * (t.width / 2.0), y * (t.thickness / 2.0));
                        out.push(Prism::new(
                            e.id,
                            category,
                            vec![*position - w - d, *position + w - d, *position + w + d, *position - w + d],
                            z0,
                            z1,
                        ));
                    }
                }
                Kind::Stair { level, offset, start, end, turns } => {
                    let z0 = self.elevation(*level) + offset;
                    let path: Vec<DVec2> = [*start, *end].into_iter().chain(turns.iter().copied()).collect();
                    if t.family == RAMP {
                        // 아래는 직사각형, 위는 높은 쪽 변으로 접힌 쐐기
                        let side = (*end - *start).normalize_or(DVec2::X).perp() * (t.width / 2.0);
                        let (high_right, high_left) = (*end - side, *end + side);
                        let base = vec![*start - side, high_right, high_left, *start + side];
                        let top = vec![high_right, high_right, high_left, high_left];
                        out.push(Prism { top: Some(top), ..Prism::new(e.id, category, base, z0, z0 + self.rise(*level)) });
                        continue;
                    }
                    if t.family == SPIRAL {
                        for (poly, from, to) in self.spiral_parts(*level, *start, *end, t.width) {
                            out.push(Prism::new(e.id, category, poly, z0 + from, z0 + to));
                        }
                        continue;
                    }
                    for (poly, rise) in self.stair_parts(*level, &path, t.width) {
                        out.push(Prism::new(e.id, category, poly, z0, z0 + rise));
                    }
                }
                Kind::Railing { level, offset, points } => {
                    let z = self.elevation(*level) + offset;
                    let rail = t.rail.unwrap_or_default();
                    let square = |c: DVec2, x: DVec2, half_x: f64, half_y: f64| {
                        let (u, v) = (x * half_x, x.perp() * half_y);
                        vec![c - u - v, c + u - v, c + u + v, c - u + v]
                    };
                    let under = rail.height - rail.rail_depth;
                    for w in points.windows(2) {
                        let (dir, length) = ((w[1] - w[0]).normalize_or(DVec2::X), w[0].distance(w[1]));
                        // 손잡이: 단면의 띠마다 하나
                        let mid = (w[0] + w[1]) / 2.0;
                        let strip = |across: [f64; 2]| {
                            let (u, side) = (dir * (length / 2.0), dir.perp() * rail.rail_width);
                            // 뾰족한 끝도 면을 만들 수 있게 최소 폭을 둔다.
                            let (l, r) = (side * (across[0] - 0.5), side * (across[1].max(across[0] + 0.01) - 0.5));
                            vec![mid - u + l, mid + u + l, mid + u + r, mid - u + r]
                        };
                        let bands = rail.bands();
                        for (i, &(lo, hi, low, high)) in bands.iter().enumerate() {
                            let height = |v: f64| z + under + rail.rail_depth * v;
                            let mut band = Prism::new(e.id, category, strip(low), height(lo), height(hi));
                            band.top = (low != high).then(|| strip(high));
                            band.rings = [i == 0, i + 1 == bands.len()];
                            out.push(band);
                        }
                        // 지정 간격을 넘지 않는 기둥
                        let n = (length / rail.spacing.max(100.0)).ceil().max(1.0) as usize;
                        for i in 0..=n {
                            let at = square(w[0] + dir * (length * i as f64 / n as f64), dir, rail.post / 2.0, rail.post / 2.0);
                            out.push(Prism::new(e.id, category, at, z, z + under));
                        }
                    }
                }
                Kind::Pad { level, offset, points } => {
                    let top = self.elevation(*level) + offset;
                    out.push(Prism::new(e.id, category, points.clone(), top - t.thickness, top));
                }
                Kind::Component { level, offset, position, angle } => {
                    let z = self.elevation(*level) + offset;
                    if t.source == 0 && t.family == LIGHT {
                        let poly =
                            (0..24).map(|i| *position + DVec2::from_angle(std::f64::consts::TAU * i as f64 / 24.0) * (t.width / 2.0));
                        out.push(Prism::new(e.id, category, poly.collect(), z, z + t.thickness));
                        continue;
                    }
                    let dir = DVec2::from_angle(*angle);
                    let z = self.elevation(*level) + offset;
                    let start = out.len();
                    out.extend(self.family_prisms(e.id, t, *position, dir, dir.perp(), z));
                    if let Some(tilt) = self.tilts.get(&e.id) {
                        crate::host::tilt_prisms(&mut out[start..], position.extend(z + tilt.pivot), tilt.up);
                    }
                }
            }
        }
        out
    }

    /// 바로 위 레벨까지의 높이. 없으면 3000.
    pub fn rise(&self, level: u64) -> f64 {
        let z = self.elevation(level);
        self.levels
            .iter()
            .map(|l| l.elevation - z)
            .filter(|d| *d > 1.0)
            .fold(None, |m: Option<f64>, d| Some(m.map_or(d, |m| m.min(d))))
            .unwrap_or(3000.0)
    }

    /// 챌판 수와 챌판 높이 (최대 180mm)
    pub fn stair_steps(&self, level: u64) -> (usize, f64) {
        let rise = self.rise(level);
        let n = (rise / MAX_RISER).ceil().max(2.0) as usize;
        (n, rise / n as f64)
    }

    /// 계단을 이루는 (평면 다각형, 바닥에서 윗면까지 높이). 마지막 챌판은 위층 바닥이 받는다.
    pub fn stair_parts(&self, level: u64, path: &[DVec2], width: f64) -> Vec<(Vec<DVec2>, f64)> {
        let (steps, riser) = self.stair_steps(level);
        let half = width / 2.0;
        let quad = |a: DVec2, b: DVec2, side: DVec2| vec![a - side, b - side, b + side, a + side];
        let mut out = Vec::new();
        let mut used = 0;
        let count = path.len().saturating_sub(1);
        for i in 0..count {
            if used >= steps - 1 {
                break;
            }
            let dir = (path[i + 1] - path[i]).normalize_or(DVec2::X);
            let side = dir.perp() * half;
            let last = i + 1 == count;
            // 참이 차지하는 길이를 빼고 디딤판을 놓는다.
            let from = path[i] + dir * if i == 0 { 0.0 } else { half };
            let room = path[i].distance(path[i + 1]) - if i == 0 { 0.0 } else { half } - half;
            let treads = if last { steps - 1 - used } else { ((room / TREAD).floor().max(0.0) as usize).min(steps - 1 - used) };
            for k in 0..treads {
                let (a, b) = (from + dir * (TREAD * k as f64), from + dir * (TREAD * (k + 1) as f64));
                out.push((quad(a, b, side), riser * (used + k + 1) as f64));
            }
            used += treads;
            if !last && used < steps - 1 {
                used += 1;
                out.push((quad(path[i + 1] - dir * half, path[i + 1] + dir * half, side), riser * used as f64));
            }
        }
        out
    }

    /// 나선형 계단의 (평면 다각형, 아래 높이, 위 높이). center에서 toward 방향이 첫 디딤판이고 그 거리가 바깥 반지름이다.
    pub fn spiral_parts(&self, level: u64, center: DVec2, toward: DVec2, width: f64) -> Vec<(Vec<DVec2>, f64, f64)> {
        const THICK: f64 = 200.0;
        const POST: f64 = 100.0;
        let (steps, riser) = self.stair_steps(level);
        let outer = center.distance(toward).max(POST * 4.0);
        let inner = (outer - width).max(POST);
        // 디딤판 가운데 선에서 잰 너비가 TREAD가 되는 각도
        let angle = TREAD / ((outer + inner) / 2.0);
        let start = (toward - center).to_angle();
        let point = |r: f64, a: f64| center + DVec2::from_angle(a) * r;
        let mut out: Vec<_> = (0..steps - 1)
            .map(|k| {
                let (a, b) = (start + angle * k as f64, start + angle * (k + 1) as f64);
                let m = (a + b) / 2.0;
                let top = riser * (k + 1) as f64;
                let poly = vec![point(inner, a), point(outer, a), point(outer, m), point(outer, b), point(inner, b)];
                (poly, (top - THICK).max(0.0), top)
            })
            .collect();
        let post = (0..16).map(|i| point(POST, std::f64::consts::TAU * i as f64 / 16.0)).collect();
        out.push((post, 0.0, self.rise(level)));
        out
    }

    /// 점 위에 조명을 달 높이 (레벨 기준). 그 자리에 천장이 없으면 2600mm 천장으로 본다.
    pub fn light_offset(&self, level: u64, p: DVec2, height: f64) -> f64 {
        let ceiling = self.elements.iter().find_map(|e| match &e.kind {
            Kind::Floor { level: l, offset, points } if *l == level && point_in_polygon(p, points) => {
                self.ty(e.type_id).filter(|t| t.category == Category::Ceiling).map(|t| offset - t.thickness)
            }
            _ => None,
        });
        ceiling.unwrap_or(2570.0) - height
    }

    /// 천장 그리드 선. 유형의 간격으로 다각형 안을 가로·세로로 나눈다.
    pub fn grid_lines(&self, points: &[DVec2], spacing: f64) -> Vec<[DVec2; 2]> {
        let mut out = Vec::new();
        if spacing < 100.0 || points.len() < 3 {
            return out;
        }
        for flip in [false, true] {
            let swap = |p: DVec2| if flip { DVec2::new(p.y, p.x) } else { p };
            let ring: Vec<DVec2> = points.iter().map(|p| swap(*p)).collect();
            let (lo, hi) = ring.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p.x), hi.max(p.x)));
            let mut x = lo + spacing;
            while x < hi - 1.0 {
                let mut hits: Vec<f64> = (0..ring.len())
                    .filter_map(|i| {
                        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
                        ((a.x > x) != (b.x > x)).then(|| a.y + (b.y - a.y) * (x - a.x) / (b.x - a.x))
                    })
                    .collect();
                hits.sort_by(f64::total_cmp);
                out.extend(hits.chunks_exact(2).map(|h| [swap(DVec2::new(x, h[0])), swap(DVec2::new(x, h[1]))]));
                x += spacing;
            }
        }
        out
    }

    /// 이전 버전 파일에 없는 기본 유형을 넣는다.
    pub fn ensure_types(&mut self) {
        for (category, family, name, t, width) in [
            (Category::Wall, CURTAIN, "1500 Grid", 100.0, 1500.0),
            (Category::Pad, "Building Pad", "Generic 300mm", 300.0, 0.0),
            (Category::Column, "Rectangular Column", "400 x 400", 400.0, 400.0),
            (Category::Column, ROUND_COLUMN, "400 dia", 400.0, 400.0),
            (Category::Beam, "Rectangular Beam", "300 x 600", 600.0, 300.0),
            (Category::Stair, "Stair", "Width 1200", 0.0, 1200.0),
            (Category::Railing, "Railing", "1100mm", 0.0, 0.0),
            (Category::Ceiling, "Ceiling", "30mm", 30.0, 0.0),
            (Category::Stair, RAMP, "Width 1200", 0.0, 1200.0),
            (Category::Stair, SPIRAL, "Width 1000", 0.0, 1000.0),
            (Category::Component, LIGHT, "300 dia", 60.0, 300.0),
        ] {
            if !self.types.iter().any(|x| x.category == category && x.family == family) {
                let id = self.take_id();
                self.types.push(FamilyType {
                    id,
                    category,
                    family: family.into(),
                    name: name.into(),
                    thickness: t,
                    width,
                    height: 0.0,
                    sill: 0.0,
                    source: 0,
                    color: (family == LIGHT).then_some([255, 236, 170]),
                    pattern: 0,
                    layers: vec![],
                    grid: 0.0,
                    rail: None,
                    wrap: false,
                });
            }
        }
    }

    /// 커튼월: 간격(type.width)을 넘지 않게 나눈 유리판과 멀리언
    fn curtain_prisms(&self, id: u64, t: &FamilyType) -> Vec<Prism> {
        let (Some(s), Some((z0, z1))) = (self.wall_shape(id), self.wall_z(id)) else { return vec![] };
        let Some((xs, zs)) = self.curtain_lines(id) else { return vec![] };
        let openings = self.openings(id);
        // from..to 구간을 두께 depth의 다각형으로
        let slab = |from: f64, to: f64, depth: f64| {
            let (a, b) = (s.point(from), s.point(to));
            let (m, n) = (s.normal(from) * (depth / 2.0), s.normal(to) * (depth / 2.0));
            vec![a - m, b - n, b + n, a + m]
        };
        let open = |at: f64, z: f64| openings.iter().any(|o| o.0 < at && at < o.1 && o.2 < z && z < o.3);
        let mut out = Vec::new();
        let mut push = |category, from: f64, to: f64, depth: f64, lo: f64, hi: f64| {
            if to - from > 1.0 && hi - lo > 1.0 && !open((from + to) / 2.0, (lo + hi) / 2.0) {
                out.push(Prism::new(id, category, slab(from, to, depth), lo, hi));
            }
        };
        for (i, cell) in xs.windows(2).enumerate() {
            let (from, to) = (cell[0], cell[1]);
            // 곡선 벽은 한 칸을 다시 잘게 나눈다.
            let pieces = if s.curve.is_arc() { 4 } else { 1 };
            for k in 0..pieces {
                let (p, q) = (from + (to - from) * k as f64 / pieces as f64, from + (to - from) * (k + 1) as f64 / pieces as f64);
                for (j, row) in zs.windows(2).enumerate() {
                    let (lo, hi) = (z0 + row[0], z0 + row[1]);
                    match self.panel_of(id, i, j) {
                        0 => push(Category::Window, p, q, 20.0, lo, hi),
                        1 => push(Category::Wall, p, q, 30.0, lo, hi),
                        _ => {}
                    }
                }
                for z in &zs {
                    let y = (z0 + z - 25.0).clamp(z0, z1 - 50.0);
                    push(Category::Railing, p, q, t.thickness, y, y + 50.0);
                }
            }
        }
        for x in &xs {
            let at = (x - 25.0).clamp(0.0, (s.length - 50.0).max(0.0));
            for row in zs.windows(2) {
                push(Category::Railing, at, at + 50.0, t.thickness + 10.0, z0 + row[0], z0 + row[1]);
            }
        }
        out
    }

    /// 객체의 인스턴스 값을 정한다. None이면 유형 값으로 되돌린다.
    pub fn set_instance_value(&mut self, id: u64, name: &str, value: Option<f64>) -> Result<(), String> {
        let loaded = self
            .element(id)
            .filter(|_| !self.pinned.contains(&id))
            .and_then(|e| self.ty(e.type_id))
            .and_then(|t| Some((self.families.iter().find(|f| f.id == t.source)?, t.name.clone())));
        let Some((loaded, type_name)) = loaded else {
            return Err(tr("This element has no editable parameter", "바꿀 수 있는 매개변수가 없는 객체입니다").into());
        };
        let family = &loaded.family;
        if !family.is_instance(name) || value.is_some_and(|v| !v.is_finite()) {
            return Err(tr("This element has no editable parameter", "바꿀 수 있는 매개변수가 없는 객체입니다").into());
        }
        let mut values = self.instance_values.get(&id).cloned().unwrap_or_default();
        match value {
            Some(v) => values.insert(name.to_string(), v),
            None => values.remove(name),
        };
        let def = family.types.iter().find(|d| d.name == type_name);
        let changed = family.with_instance(def, &values);
        family.check_range(Some(&changed))?;
        if family.blocks(Some(&changed))?.is_empty() && family.nested.is_empty() {
            return Err(tr("The value leaves no geometry", "이 값으로는 형상이 없어집니다").into());
        }
        if values.is_empty() {
            self.instance_values.remove(&id);
        } else {
            self.instance_values.insert(id, values);
        }
        Ok(())
    }

    /// 패밀리 객체의 좌표계: (원점, X, Y, 높이)
    pub(crate) fn family_frame(&self, id: u64) -> Option<(DVec2, DVec2, DVec2, f64)> {
        let e = self.element(id)?;
        match &e.kind {
            Kind::Component { level, offset, position, angle } => {
                let dir = DVec2::from_angle(*angle);
                Some((*position, dir, dir.perp(), self.elevation(*level) + offset))
            }
            Kind::Opening { host, along, sill, flip, .. } => {
                let (s, (z0, _)) = (self.wall_shape(*host)?, self.wall_z(*host)?);
                let side = if *flip { -1.0 } else { 1.0 };
                Some((s.point(*along), s.tangent(*along), s.normal(*along) * -side, z0 + sill))
            }
            _ => None,
        }
    }

    fn family_prisms(&self, owner: u64, t: &FamilyType, origin: DVec2, x: DVec2, y: DVec2, z: f64) -> Vec<Prism> {
        let Some(loaded) = self.families.iter().find(|f| f.id == t.source) else { return vec![] };
        let family = &loaded.family;
        let def = family.types.iter().find(|d| d.name == t.name);
        // 인스턴스 값 때문에 형상을 만들 수 없으면 유형 값을 쓴다.
        let own = self
            .instance_values
            .get(&owner)
            .map(|v| family.with_instance(def, v))
            .filter(|d| family.blocks(Some(d)).is_ok_and(|b| !b.is_empty()));
        let mut out = Vec::new();
        let frame = Frame { origin, x, y, z };
        self.place_family(owner, t.category, family, own.as_ref().or(def), frame, "", None, &mut out);
        out
    }

    /// 패밀리의 형상과 중첩 패밀리를 주어진 좌표계에 놓는다. part는 가장 가까운 공유 배치의 경로
    #[allow(clippy::too_many_arguments)]
    fn place_family(
        &self,
        owner: u64,
        category: Category,
        family: &Family,
        def: Option<&crate::family::TypeDef>,
        frame: Frame,
        path: &str,
        part: Option<&str>,
        out: &mut Vec<Prism>,
    ) {
        let Frame { origin, x, y, z } = frame;
        let start = out.len();
        self.block_prisms(owner, category, family, family.blocks(def).unwrap_or_default(), frame, out);
        for prism in &mut out[start..] {
            prism.part = part.map(str::to_string);
            prism.nest = (!path.is_empty()).then(|| path.to_string());
        }
        let Ok(values) = family.values(def) else { return };
        let own = self.nested_values.get(&owner);
        for (path, n) in family.placements(path, own) {
            let value = own.and_then(|o| o.get(&path));
            let Ok(Some(placed)) = family.place_nested(n, &values, value) else { continue };
            let (sin, cos) = placed.angle.sin_cos();
            let flip = if placed.mirrored { -1.0 } else { 1.0 };
            let child = Frame {
                origin: origin + x * placed.x + y * placed.y,
                x: (x * cos + y * sin) * flip,
                y: y * cos - x * sin,
                z: z + placed.z,
            };
            let part = if n.shared { Some(path.as_str()) } else { part };
            self.place_family(owner, category, placed.child, Some(&placed.def), child, &path, part, out);
        }
    }

    fn block_prisms(
        &self,
        owner: u64,
        category: Category,
        family: &Family,
        blocks: Vec<crate::family::Block>,
        frame: Frame,
        out: &mut Vec<Prism>,
    ) {
        let Frame { origin, x, y, z } = frame;
        let at = |px: f64, py: f64| origin + x * px + y * py;
        for b in blocks {
            let base = |poly| Prism { material: Some(b.material), ..Prism::new(owner, category, poly, z + b.min[2], z + b.max[2]) };
            let size = [0, 1, 2].map(|i| b.max[i] - b.min[i]);
            let chamfer = b.chamfer.min(size[0].min(size[1]).min(size[2]) / 2.0 - 0.5).max(0.0);
            let segments = b.segments.clamp(1, 12) as usize;
            // 아래 모서리의 (안쪽으로 들어간 거리, 바닥에서의 높이, 연직 각도)
            let bevel: Vec<(f64, f64, f64)> = (0..=segments)
                .map(|k| {
                    let a = std::f64::consts::FRAC_PI_2 * k as f64 / segments as f64;
                    (chamfer * (1.0 - a.sin()), chamfer * (1.0 - a.cos()), a)
                })
                .collect();
            let solid = family.solids.get(b.solid);
            if !b.cuts.is_empty() {
                let flat = |ring: &[[f64; 2]]| ring.iter().map(|p| DVec2::from_array(*p)).collect::<Vec<_>>();
                let subject = match b.section.as_ref().filter(|x| x.valid()) {
                    _ if b.outline.is_some() => flat(b.outline.as_deref().unwrap_or_default()),
                    Some(section) => b.slices(section).first().map(|s| flat(&s.0)).unwrap_or_default(),
                    None => flat(&[[b.min[0], b.min[1]], [b.max[0], b.min[1]], [b.max[0], b.max[1]], [b.min[0], b.max[1]]]),
                };
                let holes: Vec<Vec<DVec2>> = b.cuts.iter().map(|c| flat(c)).collect();
                // 자를 수 없으면 원래 모양을 둔다. 사유는 패밀리 편집기에서 알린다.
                let pieces = crate::cut::difference(&subject, &holes).unwrap_or_else(|_| {
                    let posts = vec![true; subject.len()];
                    vec![crate::cut::Piece { ring: subject.clone(), seams: vec![], posts }]
                });
                for piece in pieces {
                    let ring = piece.ring.iter().map(|p| at(p.x, p.y)).collect();
                    out.push(Prism { hidden: piece.seams, posts: Some(piece.posts), ..base(ring) });
                }
                continue;
            }
            if b.sliced {
                let ring = b.outline.iter().flatten().map(|p| at(p[0], p[1])).collect();
                out.push(base(ring));
                continue;
            }
            if let Some(section) = b.section.as_ref().filter(|x| x.valid() && solid.is_some_and(|s| !s.void)) {
                for (bottom, top, z0, z1) in b.slices(section) {
                    let ring = |points: Vec<[f64; 2]>| points.into_iter().map(|p| at(p[0], p[1])).collect::<Vec<_>>();
                    out.push(Prism { z0: z + z0, z1: z + z1, top: Some(ring(top)), ..base(ring(bottom)) });
                }
                continue;
            }
            match solid.filter(|s| !s.profile.is_empty()) {
                None if chamfer < 0.5 => {
                    out.push(base(vec![at(b.min[0], b.min[1]), at(b.max[0], b.min[1]), at(b.max[0], b.max[1]), at(b.min[0], b.max[1])]))
                }
                None => {
                    let corners = [
                        (b.max[0] - chamfer, b.max[1] - chamfer),
                        (b.min[0] + chamfer, b.max[1] - chamfer),
                        (b.min[0] + chamfer, b.min[1] + chamfer),
                        (b.max[0] - chamfer, b.min[1] + chamfer),
                    ];
                    // 평면 모서리의 각도
                    let turns: Vec<(usize, f64)> = (0..4)
                        .flat_map(|c| {
                            (0..=segments).map(move |k| (c, std::f64::consts::FRAC_PI_2 * (c as f64 + k as f64 / segments as f64)))
                        })
                        .collect();
                    let ring = |inset: f64| {
                        turns
                            .iter()
                            .map(|&(c, a)| {
                                let r = (chamfer - inset).max(0.05);
                                at(corners[c].0 + r * a.cos(), corners[c].1 + r * a.sin())
                            })
                            .collect::<Vec<_>>()
                    };
                    let mut levels: Vec<(f64, f64, f64)> = bevel.clone();
                    levels.extend(bevel.iter().rev().map(|&(d, h, a)| (d, size[2] - h, std::f64::consts::PI - a)));
                    let count = levels.len() - 1;
                    for (k, w) in levels.windows(2).enumerate() {
                        let (p, q) = (w[0], w[1]);
                        if q.1 - p.1 < 0.05 {
                            continue;
                        }
                        let normal = |i: usize, tilt: f64| {
                            let a = turns[i % turns.len()].1;
                            let v = x * a.cos() + y * a.sin();
                            DVec3::new(v.x * tilt.sin(), v.y * tilt.sin(), -tilt.cos())
                        };
                        let normals = (segments > 1).then(|| {
                            (0..turns.len())
                                .map(|i| Some([normal(i, p.2), normal(i + 1, p.2), normal(i + 1, q.2), normal(i, q.2)]))
                                .collect()
                        });
                        // 둥근 모서리는 평평한 면과 만나는 곳에만 선을 그린다.
                        let line = |level: usize| segments == 1 || level == segments || level == segments + 1;
                        out.push(Prism {
                            z0: z + b.min[2] + p.1,
                            z1: z + b.min[2] + q.1,
                            top: Some(ring(q.0)),
                            normals,
                            rings: [line(k) && k > 0 || segments == 1, line(k + 1) && k + 1 < count || segments == 1],
                            ..base(ring(p.0))
                        });
                    }
                }
                Some(solid) => {
                    let center = DVec2::new(b.min[0] + b.max[0], b.min[1] + b.max[1]) / 2.0;
                    let radius = DVec2::new(b.max[0] - b.min[0], b.max[1] - b.min[1]) / 2.0;
                    let height = b.max[2] - b.min[2];
                    let mut profile = if b.profile.is_empty() { solid.profile.clone() } else { b.profile.clone() };
                    if chamfer >= 0.5 {
                        // 위·아래 테두리를 깎은 점으로 바꾼다.
                        let shrink = |ratio: f64, inset: f64| (ratio - inset / radius.x.max(0.5)).max(0.0);
                        let (first, last) = (profile[0], profile[profile.len() - 1]);
                        let mut list: Vec<[f64; 2]> = bevel.iter().map(|&(d, h, _)| [shrink(first[0], d), first[1] + h / height]).collect();
                        list.extend_from_slice(&profile[1..profile.len() - 1]);
                        list.extend(bevel.iter().rev().map(|&(d, h, _)| [shrink(last[0], d), last[1] - h / height]));
                        profile = list;
                    }
                    const AROUND: usize = 40;
                    // 프로파일 구간의 바깥 방향 (반지름, 높이)
                    let slope = |k: usize| {
                        DVec2::new((profile[k + 1][1] - profile[k][1]) * height, -(profile[k + 1][0] - profile[k][0]) * radius.x)
                            .normalize_or_zero()
                    };
                    for k in 0..profile.len().saturating_sub(1) {
                        let (p, q) = (profile[k], profile[k + 1]);
                        if (q[1] - p[1]) * height < 0.5 {
                            continue;
                        }
                        let ring = |ratio: f64| {
                            (0..AROUND)
                                .map(|i| {
                                    let a = DVec2::from_angle(std::f64::consts::TAU * i as f64 / AROUND as f64);
                                    let v = center + a * radius * ratio.max(0.001);
                                    at(v.x, v.y)
                                })
                                .collect::<Vec<_>>()
                        };
                        let joined = |other: usize| {
                            let (a, b) = (slope(k), slope(other));
                            if a.dot(b) > SMOOTH_COS { (a + b).normalize() } else { a }
                        };
                        let low = if k > 0 { joined(k - 1) } else { slope(k) };
                        let high = if k + 2 < profile.len() { joined(k + 1) } else { slope(k) };
                        let normal = |i: usize, n: DVec2| {
                            let a = DVec2::from_angle(std::f64::consts::TAU * i as f64 / AROUND as f64);
                            let v = x * a.x + y * a.y;
                            DVec3::new(v.x * n.x, v.y * n.x, n.y)
                        };
                        let normals =
                            (0..AROUND).map(|i| Some([normal(i, low), normal(i + 1, low), normal(i + 1, high), normal(i, high)])).collect();
                        let sharp = |k: usize| k == 0 || k + 1 == profile.len() || slope(k - 1).dot(slope(k)) <= SMOOTH_COS;
                        out.push(Prism {
                            z0: z + b.min[2] + p[1] * height,
                            z1: z + b.min[2] + q[1] * height,
                            top: Some(ring(q[0])),
                            normals: Some(normals),
                            rings: [sharp(k) && p[0] > 0.01, sharp(k + 1) && q[0] > 0.01],
                            ..base(ring(p[0]))
                        });
                    }
                }
            }
        }
    }

    /// 패밀리를 프로젝트에 로드한다. 같은 이름이 있으면 덮어쓰고 배치된 객체를 갱신한다.
    /// 반환값은 첫 번째 유형의 id.
    pub fn load_family(&mut self, family: &Family) -> Result<u64, String> {
        family.validate()?;
        // 도중에 실패해도 원본이 남도록 사본에 적용한 뒤 바꾼다.
        let mut next = self.clone();
        let first = next.apply_family(family)?;
        *self = next;
        Ok(first)
    }

    fn apply_family(&mut self, family: &Family) -> Result<u64, String> {
        let category = match family.category {
            FamilyCategory::Door => Category::Door,
            FamilyCategory::Window => Category::Window,
            // 그 밖의 분류는 배치하는 구성요소다. 세부 분류는 패밀리에서 읽는다.
            _ => Category::Component,
        };
        let old = self.families.iter().position(|f| f.family.name == family.name);
        if let Some(i) = old {
            if self.families[i].family.category != family.category {
                return Err(tr(
                    "A family of another category has this name. Rename it",
                    "같은 이름의 다른 분류 패밀리가 있습니다. 이름을 바꾸십시오",
                )
                .into());
            }
        }
        let fid = match old {
            Some(i) => self.families[i].id,
            None => self.take_id(),
        };
        // 이름만 바뀐 유형: 새 이름 -> 옛 이름
        let renamed: Vec<(String, String)> = old.map_or_else(Vec::new, |i| {
            let mut was = self.families[i].family.clone();
            was.ensure_type_ids();
            family
                .types
                .iter()
                .filter(|d| d.id != 0)
                .filter_map(|d| was.types.iter().find(|o| o.id == d.id && o.name != d.name).map(|o| (d.name.clone(), o.name.clone())))
                .collect()
        });
        // 이름을 바꾼 매개변수: 식별자가 같으면 객체 값의 이름도 바꾼다.
        let moved: Vec<(String, String)> = old.map_or_else(Vec::new, |i| {
            let was = &self.families[i].family;
            family
                .params
                .iter()
                .filter(|p| p.id != 0)
                .filter_map(|p| was.params.iter().find(|o| o.id == p.id && o.name != p.name).map(|o| (o.name.clone(), p.name.clone())))
                .collect()
        });
        if !moved.is_empty() {
            let ids: Vec<u64> =
                self.elements.iter().filter(|e| self.ty(e.type_id).is_some_and(|t| t.source == fid)).map(|e| e.id).collect();
            for id in ids {
                for (from, to) in &moved {
                    if let Some(v) = self.instance_values.get_mut(&id).and_then(|m| m.remove(from)) {
                        self.instance_values.entry(id).or_default().insert(to.clone(), v);
                    }
                    if let Some(v) = self.instance_texts.get_mut(&id).and_then(|m| m.remove(from)) {
                        self.instance_texts.entry(id).or_default().insert(to.clone(), v);
                    }
                }
            }
        }
        match old {
            Some(i) => self.families[i].family = family.clone(),
            None => self.families.push(LoadedFamily { id: fid, family: family.clone() }),
        }
        let previous: Vec<FamilyType> = self.types.iter().filter(|t| t.source == fid).cloned().collect();
        self.types.retain(|t| t.source != fid);
        let mut ids = Vec::new();
        for def in &family.types {
            let v = family.values(Some(def))?;
            let before = renamed.iter().find(|r| r.0 == def.name).map_or(def.name.as_str(), |r| r.1.as_str());
            let id = match previous.iter().find(|t| t.name == before) {
                Some(t) => t.id,
                None => self.take_id(),
            };
            let sill = previous.iter().find(|t| t.id == id).map_or(if category == Category::Window { 900.0 } else { 0.0 }, |t| t.sill);
            self.types.push(FamilyType {
                id,
                category,
                family: family.name.clone(),
                name: def.name.clone(),
                thickness: 0.0,
                width: v.get("Width").or_else(|| v.get("폭")).copied().unwrap_or(0.0).max(0.0),
                height: v.get("Height").or_else(|| v.get("높이")).copied().unwrap_or(0.0).max(0.0),
                sill,
                source: fid,
                pattern: 0,
                layers: vec![],
                color: previous.iter().find(|t| t.id == id).and_then(|t| t.color),
                grid: 0.0,
                rail: None,
                wrap: false,
            });
            ids.push(id);
        }
        // 없어진 유형을 쓰던 객체는 첫 번째 유형으로 바꾼다.
        for e in &mut self.elements {
            if previous.iter().any(|t| t.id == e.type_id) && !ids.contains(&e.type_id) {
                e.type_id = ids[0];
            }
        }
        Ok(ids[0])
    }

    /// 객체 삭제. 벽을 지우면 그 벽의 문·창도 함께 지운다.
    pub fn delete(&mut self, ids: &[u64]) {
        let mut ids = self.movable(ids);
        ids.extend(self.hosted_by(&ids));
        let ids = &ids[..];
        self.elements.retain(|e| !ids.contains(&e.id) && !matches!(e.kind, Kind::Opening { host, .. } if ids.contains(&host)));
        let kept = &self.elements;
        self.instance_values.retain(|id, _| kept.iter().any(|e| e.id == *id));
        self.tilts.retain(|id, _| kept.iter().any(|e| e.id == *id));
        self.nested_values.retain(|id, _| kept.iter().any(|e| e.id == *id));
        self.instance_texts.retain(|id, _| kept.iter().any(|e| e.id == *id));
        self.hosting.retain(|id, h| kept.iter().any(|e| e.id == *id) && kept.iter().any(|e| e.id == h.host));
        self.grids.retain(|g| !ids.contains(&g.id));
        self.sections.retain(|s| !ids.contains(&s.id));
        self.dimensions.retain(|d| !ids.contains(&d.id));
        self.rooms.retain(|r| !ids.contains(&r.id));
        self.notes.retain(|n| !ids.contains(&n.id));
        self.lines.retain(|l| !ids.contains(&l.id));
        self.spots.retain(|s| !ids.contains(&s.id));
        self.regions.retain(|r| !ids.contains(&r.id));
        let elements = &self.elements;
        self.holes.retain(|h| !ids.contains(&h.id) && elements.iter().any(|e| e.id == h.floor));
        for g in &mut self.groups {
            g.retain(|id| elements.iter().any(|e| e.id == *id));
        }
        self.groups.retain(|g| g.len() > 1);
        self.remarks.retain(|id, _| elements.iter().any(|e| e.id == *id));
        self.slopes.retain(|s| elements.iter().any(|e| e.id == s.floor));
        self.panels.retain(|p| elements.iter().any(|e| e.id == p.wall));
        self.curtain_grids.retain(|g| elements.iter().any(|e| e.id == g.wall));
        self.unjoined.retain(|(wall, _)| elements.iter().any(|e| e.id == *wall));
        self.attached.retain(|wall, roof| elements.iter().any(|e| e.id == *wall) && elements.iter().any(|e| e.id == *roof));
    }

    /// 선택한 객체에 평면 변환을 적용한다. 문·창은 호스트 벽을 따라가고, 단독 선택이면 벽 위에서만 이동한다.
    pub fn transform(&mut self, ids: &[u64], f: impl Fn(DVec2) -> DVec2) {
        let ids = &self.movable(ids)[..];
        for l in self.lines.iter_mut().filter(|l| ids.contains(&l.id)) {
            (l.a, l.b) = (f(l.a), f(l.b));
        }
        for r in self.regions.iter_mut().filter(|r| ids.contains(&r.id)) {
            for p in &mut r.points {
                *p = f(*p);
            }
        }
        for s in self.spots.iter_mut().filter(|s| ids.contains(&s.id)) {
            s.position = f(s.position);
        }
        for n in self.notes.iter_mut().filter(|n| ids.contains(&n.id)) {
            n.position = f(n.position);
        }
        for h in self.holes.iter_mut().filter(|h| ids.contains(&h.floor) || ids.contains(&h.id)) {
            let (a, b) = (f(h.min), f(h.max));
            (h.min, h.max) = (a.min(b), a.max(b));
        }
        for s in self.slopes.iter_mut().filter(|s| ids.contains(&s.floor)) {
            // 회전·대칭은 기울기 방향에도 적용한다.
            s.gradient = (f(s.gradient) - f(DVec2::ZERO)).normalize_or_zero() * s.gradient.length();
        }
        let mirrored = (f(DVec2::X) - f(DVec2::ZERO)).perp_dot(f(DVec2::Y) - f(DVec2::ZERO)) < 0.0;
        for (_, tilt) in self.tilts.iter_mut().filter(|t| ids.contains(t.0)) {
            // 회전·대칭은 기울인 방향에도 적용한다.
            let d = f(DVec2::new(tilt.up[0], tilt.up[1])) - f(DVec2::ZERO);
            (tilt.up[0], tilt.up[1]) = (d.x, d.y);
        }
        let mut moves = Vec::new();
        for e in &self.elements {
            if let Kind::Opening { host, along, .. } = e.kind {
                if ids.contains(&e.id) && !ids.contains(&host) {
                    if let (Some(s), Some(t)) = (self.wall_shape(host), self.ty(e.type_id)) {
                        let moved = f(s.point(along));
                        if let Some(n) = self.fit_opening(host, s.curve.project(moved).0, t.width, e.id) {
                            moves.push((e.id, n));
                        }
                    }
                }
            }
        }
        for e in &mut self.elements {
            match &mut e.kind {
                Kind::Wall { a, b, bulge, .. } if ids.contains(&e.id) => {
                    *a = f(*a);
                    *b = f(*b);
                    if mirrored {
                        *bulge = -*bulge;
                    }
                }
                Kind::Floor { points, .. } | Kind::Roof { points, .. } | Kind::Pad { points, .. } if ids.contains(&e.id) => {
                    points.iter_mut().for_each(|p| *p = f(*p))
                }
                Kind::Stair { start, end, turns, .. } if ids.contains(&e.id) => {
                    (*start, *end) = (f(*start), f(*end));
                    turns.iter_mut().for_each(|p| *p = f(*p));
                }
                Kind::Railing { points, .. } if ids.contains(&e.id) => points.iter_mut().for_each(|p| *p = f(*p)),
                // 대칭하면 벽의 왼쪽과 오른쪽이 바뀌므로 방향도 뒤집는다.
                Kind::Opening { host, flip, .. } if mirrored && ids.contains(host) => *flip = !*flip,
                Kind::Beam { a, b, .. } if ids.contains(&e.id) => (*a, *b) = (f(*a), f(*b)),
                Kind::Component { position, angle, .. } | Kind::Column { position, angle, .. } if ids.contains(&e.id) => {
                    let moved = f(*position);
                    *angle = (f(*position + DVec2::from_angle(*angle)) - moved).to_angle();
                    *position = moved;
                }
                _ => {}
            }
            if let (Some((_, n)), Kind::Opening { along, .. }) = (moves.iter().find(|m| m.0 == e.id), &mut e.kind) {
                *along = *n;
            }
        }
        for g in &mut self.grids {
            if ids.contains(&g.id) {
                g.a = f(g.a);
                g.b = f(g.b);
            }
        }
        for d in self.dimensions.iter_mut().filter(|d| ids.contains(&d.id)) {
            (d.a, d.b, d.place, d.vertex) = (f(d.a), f(d.b), f(d.place), f(d.vertex));
        }
        for r in self.rooms.iter_mut().filter(|r| ids.contains(&r.id)) {
            r.position = f(r.position);
        }
        for s in &mut self.sections {
            if ids.contains(&s.id) {
                (s.a, s.b) = (f(s.a), f(s.b));
                // 대칭하면 보는 방향도 대칭되도록 끝점을 바꾼다.
                if mirrored {
                    std::mem::swap(&mut s.a, &mut s.b);
                }
            }
        }
    }

    /// 복사본을 만들고 새 id 목록을 돌려준다. 벽을 복사하면 문·창도 복사한다.
    pub fn duplicate(&mut self, ids: &[u64]) -> Vec<u64> {
        let source: Vec<Element> = self
            .elements
            .iter()
            .filter(|e| ids.contains(&e.id) || matches!(e.kind, Kind::Opening { host, .. } if ids.contains(&host)))
            .cloned()
            .collect();
        let mut map = std::collections::HashMap::new();
        for e in &source {
            map.insert(e.id, self.take_id());
        }
        for mut e in source {
            if let Kind::Opening { host, .. } = &mut e.kind {
                if let Some(n) = map.get(host) {
                    *host = *n;
                }
            }
            if let Some(values) = self.instance_values.get(&e.id).cloned() {
                self.instance_values.insert(map[&e.id], values);
            }
            if let Some(tilt) = self.tilts.get(&e.id).copied() {
                self.tilts.insert(map[&e.id], tilt);
            }
            if let Some(mut h) = self.hosting.get(&e.id).cloned() {
                h.host = map.get(&h.host).copied().unwrap_or(h.host);
                self.hosting.insert(map[&e.id], h);
            }
            if let Some(values) = self.instance_texts.get(&e.id).cloned() {
                self.instance_texts.insert(map[&e.id], values);
            }
            if let Some(values) = self.nested_values.get(&e.id).cloned() {
                self.nested_values.insert(map[&e.id], values);
            }
            e.id = map[&e.id];
            self.elements.push(e);
        }
        let grids: Vec<Grid> = self.grids.iter().filter(|g| ids.contains(&g.id)).cloned().collect();
        let mut new: Vec<u64> = map.values().copied().collect();
        for g in grids {
            new.push(self.add_grid(g.a, g.b));
        }
        let sections: Vec<Section> = self.sections.iter().filter(|s| ids.contains(&s.id)).cloned().collect();
        for s in sections {
            new.push(self.add_section(s.a, s.b));
        }
        new
    }

    /// 벽 길이를 바꾼다(시작점 고정). 끝점에 이어진 벽도 따라간다.
    pub fn set_wall_length(&mut self, id: u64, length: f64) -> Result<(), String> {
        if self.pinned.contains(&id) {
            return Err(tr("The element is pinned", "고정된 객체입니다").into());
        }
        let Some(e) = self.element(id) else { return Ok(()) };
        let Kind::Wall { a, b, bulge, .. } = e.kind else { return Ok(()) };
        // 원호 벽은 길이로 수정하지 않는다.
        if length < 10.0 || bulge != 0.0 {
            return Ok(());
        }
        let new_b = a + (b - a).normalize_or_zero() * length;
        let joined: Vec<(u64, DVec2, DVec2, f64)> = self
            .elements
            .iter()
            .filter(|e| !self.pinned.contains(&e.id))
            .filter_map(|e| match e.kind {
                Kind::Wall { a, b: wb, bulge, .. } if a.distance(b) < JOIN_TOL || wb.distance(b) < JOIN_TOL => {
                    let moved = |p: DVec2| if p.distance(b) < JOIN_TOL { new_b } else { p };
                    Some((e.id, moved(a), moved(wb), bulge))
                }
                _ => None,
            })
            .collect();
        for (other, na, nb, bulge) in joined {
            // 직선 벽은 문·창이 제자리를 지키고, 벽 밖으로 나가면 지워진다.
            if bulge == 0.0 {
                self.set_ends(other, na, nb);
            } else if let Some(Kind::Wall { a, b, .. }) = self.element_mut(other).map(|e| &mut e.kind) {
                (*a, *b) = (na, nb);
            }
        }
        Ok(())
    }

    /// 건물 패드를 반영한 지형 높이. 패드 둘레 한 칸까지 패드 아랫면으로 맞춘다.
    pub fn ground(&self) -> Option<std::borrow::Cow<'_, [f32]>> {
        let terrain = self.terrain.as_ref().filter(|t| t.valid())?;
        let mut heights = std::borrow::Cow::Borrowed(terrain.heights.as_slice());
        for e in &self.elements {
            let Kind::Pad { level, offset, points } = &e.kind else { continue };
            let Some(t) = self.ty(e.type_id) else { continue };
            let z = (self.elevation(*level) + offset - t.thickness) as f32;
            let reach = terrain::SPACING * 1.5;
            let (lo, hi) = points.iter().fold((DVec2::MAX, DVec2::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
            for j in 0..=terrain::CELLS {
                for i in 0..=terrain::CELLS {
                    let p = terrain::position(i, j);
                    if p.x < lo.x - reach || p.y < lo.y - reach || p.x > hi.x + reach || p.y > hi.y + reach {
                        continue;
                    }
                    let n = points.len();
                    if point_in_polygon(p, points) || (0..n).any(|k| segment_distance(p, points[k], points[(k + 1) % n]) < reach) {
                        heights.to_mut()[j * (terrain::CELLS + 1) + i] = z;
                    }
                }
            }
        }
        Some(heights)
    }

    /// 이전 버전이 읽으면 잃는 내용이 있을 때만 파일 버전을 올린다.
    fn file_version(&self) -> u32 {
        let new = !self.nested_values.is_empty()
            || !self.hosting.is_empty()
            || !self.project_params.is_empty()
            || !self.instance_texts.is_empty()
            || self.families.iter().any(|f| f.family.uses_new_features());
        if new { FORMAT_VERSION } else { 1 }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let mut file = self.clone();
        file.format_version = self.file_version();
        let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
        // 저장 중 종료되어도 기존 파일이 남도록 임시 파일에 쓴 뒤 바꾼다.
        let tmp = path.with_extension("gtl.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let project = Self::read_unchecked(path)?;
        project.validate()?;
        Ok(project)
    }

    /// 무결성 검사 없이 읽는다. 손상 파일 복구에만 쓴다.
    pub fn read_unchecked(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let value: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        if value["format"] != "giteul-project" {
            return Err(tr("Not a Giteul project file", "기틀 프로젝트 파일이 아닙니다").into());
        }
        if value["format_version"].as_u64().unwrap_or(0) > FORMAT_VERSION as u64 {
            return Err(tr("File was saved by a newer version", "더 새로운 버전에서 저장한 파일입니다").into());
        }
        let mut project: Self = serde_json::from_value(value)
            .map_err(|e| trf!("Missing or invalid data: {e}", "필수 항목이 없거나 형식이 잘못되었습니다: {e}"))?;
        project.format_version = FORMAT_VERSION;
        Ok(project)
    }

    /// 파일 내용의 무결성 검사. 고치지 않고 원인만 알려 준다.
    pub fn validate(&self) -> Result<(), String> {
        let mut problems = self.problems();
        if problems.is_empty() {
            return Ok(());
        }
        let more = problems.len().saturating_sub(3);
        problems.truncate(3);
        let mut text = problems.join(" / ");
        if more > 0 {
            text += &trf!(" (and {more} more)", " (외 {more}건)");
        }
        Err(trf!("The file is damaged: {text}", "손상된 파일입니다: {text}"))
    }

    pub(crate) fn problems(&self) -> Vec<String> {
        // 모델 좌표의 한계(mm). 1,000km를 넘으면 잘못된 값으로 본다.
        const LIMIT: f64 = 1e9;
        let number = |v: f64| v.is_finite() && v.abs() <= LIMIT;
        let point = |p: &DVec2| number(p.x) && number(p.y);
        let size = |v: f64| number(v) && v >= 0.0;
        let mut out = Vec::new();

        let mut seen = std::collections::HashSet::new();
        let ids = (self.levels.iter().map(|x| x.id))
            .chain(self.types.iter().map(|x| x.id))
            .chain(self.families.iter().map(|x| x.id))
            .chain(self.elements.iter().map(|x| x.id))
            .chain(self.grids.iter().map(|x| x.id))
            .chain(self.sections.iter().map(|x| x.id))
            .chain(self.dimensions.iter().map(|x| x.id))
            .chain(self.rooms.iter().map(|x| x.id))
            .chain(self.notes.iter().map(|x| x.id))
            .chain(self.sheets.iter().map(|x| x.id))
            .chain(self.underlays.iter().map(|x| x.id))
            .chain(self.underlays.iter().flat_map(|u| u.objects.iter().map(|o| o.id)))
            .chain(self.holes.iter().map(|x| x.id))
            .chain(self.lines.iter().map(|x| x.id))
            .chain(self.spots.iter().map(|x| x.id))
            .chain(self.regions.iter().map(|x| x.id))
            // 0번은 레벨의 원래 평면 뷰다.
            .chain(self.plan_views.iter().map(|x| x.id).filter(|id| *id != 0));
        let mut highest = 0;
        for id in ids {
            highest = highest.max(id);
            if !seen.insert(id) {
                out.push(trf!("Duplicate ID {id}", "ID {id} 중복"));
            }
        }
        if self.next_id <= highest {
            out.push(trf!("next_id {} collides with ID {highest}", "next_id {} 값이 ID {highest}와 충돌", self.next_id));
        }

        if self.levels.is_empty() {
            out.push(tr("The file has no levels", "레벨이 없는 파일입니다").into());
        }
        if self.levels.iter().any(|l| !number(l.elevation)) {
            out.push(tr("Invalid level elevation", "레벨 높이 값 오류").into());
        }
        let level = |id: u64| self.levels.iter().any(|l| l.id == id);

        for t in &self.types {
            let id = t.id;
            let solid = matches!(t.category, Category::Wall | Category::Floor | Category::Roof | Category::Pad | Category::Ceiling);
            if ![t.thickness, t.width, t.height].into_iter().all(size) || !number(t.sill) || (solid && t.thickness <= 0.0) {
                out.push(trf!("Type {id}: invalid size", "유형 {id}: 치수 오류"));
            }
            if !t.layers.is_empty() {
                if t.layers.iter().any(|l| !size(l.thickness) || l.thickness <= 0.0) {
                    out.push(trf!("Type {id}: layer thickness must be positive", "유형 {id}: 층 두께는 0보다 커야 합니다"));
                } else if (t.layers.iter().map(|l| l.thickness).sum::<f64>() - t.thickness).abs() > 0.5 {
                    out.push(trf!("Type {id}: layers do not add up to the thickness", "유형 {id}: 층 두께의 합이 전체 두께와 다릅니다"));
                }
            }
            if t.source != 0 && !self.families.iter().any(|f| f.id == t.source) {
                out.push(trf!("Type {id}: family is missing", "유형 {id}: 패밀리가 없습니다"));
            }
        }
        if self.instance_values.values().flat_map(|v| v.values()).any(|v| !number(*v)) {
            out.push(tr("Invalid instance parameter", "인스턴스 매개변수 값 오류").into());
        }
        for f in &self.families {
            if f.family.planes.iter().any(|p| p.axis > 2) {
                out.push(trf!("Family {}: invalid reference plane", "패밀리 {}: 참조 평면 오류", f.family.name));
            }
        }

        for e in &self.elements {
            let id = e.id;
            let Some(category) = self.ty(e.type_id).map(|t| t.category) else {
                out.push(trf!("Element {id}: type is missing", "객체 {id}: 유형이 없습니다"));
                continue;
            };
            use Category as C;
            let (fits, levels, values, points): (bool, Vec<u64>, Vec<f64>, Vec<DVec2>) = match &e.kind {
                Kind::Wall { a, b, base, base_offset, top, bulge, .. } => {
                    let mut levels = vec![*base];
                    let height = match top {
                        WallTop::Unconnected(h) => *h,
                        WallTop::Level { level, offset } => {
                            levels.push(*level);
                            *offset
                        }
                    };
                    (category == C::Wall, levels, vec![*base_offset, *bulge, height], vec![*a, *b])
                }
                Kind::Opening { host, along, sill, .. } => {
                    if !matches!(self.element(*host).map(|h| &h.kind), Some(Kind::Wall { .. })) {
                        out.push(trf!("Element {id}: host wall is missing", "객체 {id}: 호스트 벽이 없습니다"));
                    }
                    (matches!(category, C::Door | C::Window), vec![], vec![*along, *sill], vec![])
                }
                Kind::Floor { level, offset, points } => {
                    (matches!(category, C::Floor | C::Ceiling), vec![*level], vec![*offset], points.clone())
                }
                Kind::Roof { level, offset, points, slope, .. } => {
                    (category == C::Roof, vec![*level], vec![*offset, *slope], points.clone())
                }
                Kind::Pad { level, offset, points } => (category == C::Pad, vec![*level], vec![*offset], points.clone()),
                Kind::Component { level, offset, position, angle } => {
                    (category == C::Component, vec![*level], vec![*offset, *angle], vec![*position])
                }
                Kind::Beam { level, offset, a, b } => (category == C::Beam, vec![*level], vec![*offset], vec![*a, *b]),
                Kind::Column { level, offset, position, angle } => {
                    (category == C::Column, vec![*level], vec![*offset, *angle], vec![*position])
                }
                Kind::Stair { level, offset, start, end, turns } => {
                    (category == C::Stair, vec![*level], vec![*offset], [*start, *end].into_iter().chain(turns.iter().copied()).collect())
                }
                Kind::Railing { level, offset, points } => (category == C::Railing, vec![*level], vec![*offset], points.clone()),
            };
            if !fits {
                out.push(trf!("Element {id}: wrong type category", "객체 {id}: 유형의 분류가 다릅니다"));
            }
            if levels.into_iter().any(|l| !level(l)) {
                out.push(trf!("Element {id}: level is missing", "객체 {id}: 레벨이 없습니다"));
            }
            let needed = match e.kind {
                Kind::Floor { .. } | Kind::Roof { .. } | Kind::Pad { .. } => 3,
                Kind::Railing { .. } => 2,
                _ => 0,
            };
            if !values.into_iter().all(number) || !points.iter().all(point) || points.len() < needed {
                out.push(trf!("Element {id}: invalid shape", "객체 {id}: 형상 좌표 오류"));
            }
        }

        let annotations = (self.dimensions.iter().map(|x| (x.id, x.level)))
            .chain(self.rooms.iter().map(|x| (x.id, x.level)))
            .chain(self.notes.iter().map(|x| (x.id, x.level)))
            .chain(self.underlays.iter().map(|x| (x.id, x.level)))
            .chain(self.lines.iter().map(|x| (x.id, x.level)))
            .chain(self.spots.iter().map(|x| (x.id, x.level)))
            .chain(self.regions.iter().map(|x| (x.id, x.level)));
        for (id, l) in annotations {
            if !level(l) {
                out.push(trf!("Annotation {id}: level is missing", "주석 {id}: 레벨이 없습니다"));
            }
        }
        if self.plan_views.iter().any(|v| !level(v.level) || !number(v.cut) || !number(v.scale) || v.scale <= 0.0) {
            out.push(tr("Invalid plan view", "평면 뷰 설정 오류").into());
        }
        if self.grids.iter().any(|g| !point(&g.a) || !point(&g.b)) || self.sections.iter().any(|s| !point(&s.a) || !point(&s.b)) {
            out.push(tr("Invalid grid or section line", "그리드·단면선 좌표 오류").into());
        }
        if self.holes.iter().any(|h| !point(&h.min) || !point(&h.max)) {
            out.push(tr("Invalid floor opening", "바닥 개구부 좌표 오류").into());
        }
        if self.sheets.iter().flat_map(|s| &s.viewports).any(|v| !point(&v.position) || !number(v.scale) || v.scale <= 0.0) {
            out.push(tr("Invalid sheet viewport", "시트 뷰포트 값 오류").into());
        }
        if self.terrain.as_ref().is_some_and(|t| !t.valid()) {
            out.push(tr("Invalid terrain data", "지형 데이터 오류").into());
        }
        out
    }
}

/// 되돌리기: 명령 하나마다 직전 상태를 보관한다.
pub struct History<T = Project> {
    undo: Vec<T>,
    redo: Vec<T>,
    hold: bool,
    open: bool,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self { undo: Vec::new(), redo: Vec::new(), hold: false, open: false }
    }
}

impl<T: Clone + PartialEq> History<T> {
    /// 명령을 실행한다. 내용이 바뀐 경우에만 기록한다.
    pub fn run<R>(&mut self, project: &mut T, f: impl FnOnce(&mut T) -> R) -> R {
        let before = project.clone();
        let out = f(project);
        if *project != before {
            if !self.open {
                self.undo.push(before);
                if self.undo.len() > UNDO_LIMIT {
                    self.undo.remove(0);
                }
                self.redo.clear();
            }
            self.open = self.hold;
        }
        out
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    /// 값을 끌거나 입력하는 동안(active)의 변경은 하나의 되돌리기 단위로 묶는다.
    pub fn group(&mut self, active: bool) {
        self.hold = active;
        if !active {
            self.open = false;
        }
    }
    pub fn undo(&mut self, p: &mut T) {
        self.open = false;
        if let Some(prev) = self.undo.pop() {
            self.redo.push(std::mem::replace(p, prev));
        }
    }
    pub fn redo(&mut self, p: &mut T) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(p, next));
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn wall_attached_to_gable_roof_rises() {
        use super::*;
        let mut p = crate::sample_project();
        let roof = p.elements.iter().find(|e| matches!(e.kind, Kind::Roof { .. })).unwrap().id;
        let Some(Kind::Roof { points, slope, gables, .. }) = p.element_mut(roof).map(|e| &mut e.kind) else { panic!() };
        // 긴 변은 경사, 짧은 변은 박공
        let long = |i: usize| points[i].distance(points[(i + 1) % 4]) >= points[(i + 1) % 4].distance(points[(i + 2) % 4]);
        *slope = 30.0;
        *gables = (0..4).filter(|i| !long(*i)).collect();
        let walls: Vec<u64> = p.elements.iter().filter(|e| matches!(e.kind, Kind::Wall { .. })).map(|e| e.id).collect();
        let tops = |p: &Project| p.prisms().iter().filter(|s| s.category == Category::Wall).map(|s| s.z1).fold(0.0, f64::max);
        let before = tops(&p);
        for w in &walls {
            assert!(p.attach_to_roof(*w));
        }
        assert!(tops(&p) > before + 1000.0, "{} {}", tops(&p), before);
        // 박공 윗면은 뒤틀리지 않는다(옆면의 네 꼭짓점이 한 평면).
        for s in p.prisms().iter().filter(|s| s.top.is_some()) {
            for pair in s.triangles()[s.triangles().len() - 2 * s.poly.len()..].chunks(2) {
                let [a, b, c] = pair[0].1;
                let n = (b - a).cross(c - a).normalize_or_zero();
                if n != glam::DVec3::ZERO {
                    assert!(n.dot(pair[1].1[2] - a).abs() < 1.0, "twisted face");
                }
            }
        }
    }

    #[test]
    fn curtain_wall_has_panels_and_mullions() {
        let mut p = super::Project::new();
        let t = p.types.iter().find(|t| t.family == super::CURTAIN).unwrap().id;
        let base = p.levels[0].id;
        p.add(
            t,
            super::Kind::Wall {
                a: glam::DVec2::ZERO,
                b: glam::DVec2::new(6000.0, 0.0),
                location: super::LocationLine::Center,
                base,
                base_offset: 0.0,
                top: super::WallTop::Unconnected(3000.0),
                bulge: 0.0,
            },
        );
        let panels = p.prisms().iter().filter(|s| s.category == super::Category::Window).count();
        assert_eq!(panels, 8);
    }

    use super::*;

    fn v(x: f64, y: f64) -> DVec2 {
        DVec2::new(x, y)
    }
    fn type_id(p: &Project, c: Category) -> u64 {
        p.types_of(c).next().unwrap().id
    }
    fn wall(p: &mut Project, a: DVec2, b: DVec2) -> u64 {
        let t = type_id(p, Category::Wall);
        let (base, top) = (p.levels[0].id, p.levels[1].id);
        p.add(
            t,
            Kind::Wall {
                a,
                b,
                location: LocationLine::Center,
                base,
                base_offset: 0.0,
                top: WallTop::Level { level: top, offset: 0.0 },
                bulge: 0.0,
            },
        )
    }
    fn volume(p: &Project, owner: u64) -> f64 {
        p.prisms().iter().filter(|s| s.owner == owner).map(Prism::volume).sum()
    }

    #[test]
    fn single_wall_volume() {
        let mut p = Project::new();
        let w = wall(&mut p, v(0.0, 0.0), v(4000.0, 0.0));
        assert!((volume(&p, w) - 4000.0 * 200.0 * 3000.0).abs() < 1.0);
    }

    #[test]
    fn l_join_is_mitered() {
        let mut p = Project::new();
        let a = wall(&mut p, v(0.0, 0.0), v(4000.0, 0.0));
        let b = wall(&mut p, v(4000.0, 0.0), v(4000.0, 3000.0));
        let (sa, sb) = (p.wall_shape(a).unwrap(), p.wall_shape(b).unwrap());
        assert!(sa.end[0].distance(v(3900.0, 100.0)) < 1e-6 && sa.end[1].distance(v(4100.0, -100.0)) < 1e-6);
        assert!(sb.start[0].distance(sa.end[0]) < 1e-6 && sb.start[1].distance(sa.end[1]) < 1e-6);
    }

    #[test]
    fn l_join_works_when_both_walls_start_at_the_corner() {
        let mut p = Project::new();
        let a = wall(&mut p, v(0.0, 0.0), v(4000.0, 0.0));
        let b = wall(&mut p, v(0.0, 0.0), v(0.0, 3000.0));
        let (sa, sb) = (p.wall_shape(a).unwrap(), p.wall_shape(b).unwrap());
        assert!(sa.start[0].distance(v(100.0, 100.0)) < 1e-6 && sa.start[1].distance(v(-100.0, -100.0)) < 1e-6);
        assert!(sb.start[1].distance(v(100.0, 100.0)) < 1e-6 && sb.start[0].distance(v(-100.0, -100.0)) < 1e-6);
    }

    #[test]
    fn t_join_stops_at_the_face() {
        let mut p = Project::new();
        wall(&mut p, v(0.0, 0.0), v(4000.0, 0.0));
        let b = wall(&mut p, v(2000.0, 3000.0), v(2000.0, 0.0));
        let s = p.wall_shape(b).unwrap();
        assert!((s.end[0].y - 100.0).abs() < 1e-6 && (s.end[1].y - 100.0).abs() < 1e-6);
    }

    #[test]
    fn door_cuts_the_wall_and_follows_it() {
        let mut p = Project::new();
        let w = wall(&mut p, v(0.0, 0.0), v(4000.0, 0.0));
        let door = type_id(&p, Category::Door);
        let d = p.add(door, Kind::Opening { host: w, along: 2000.0, sill: 0.0, flip: false, hand: false });
        assert!((volume(&p, w) - (4000.0 * 3000.0 - 900.0 * 2100.0) * 200.0).abs() < 1.0);
        assert!(p.fit_opening(w, 2300.0, 900.0, 0).is_none(), "겹치는 위치");
        assert_eq!(p.fit_opening(w, 0.0, 900.0, 0), Some(450.0));
        p.transform(&[w], |q| q + v(0.0, 1000.0));
        assert!(p.prisms().iter().filter(|s| s.owner == d).all(|s| s.poly.iter().all(|q| q.y > 900.0)));
        let copies = p.duplicate(&[w]);
        assert_eq!(copies.len(), 2);
        p.delete(&[w]);
        assert!(p.element(d).is_none() && p.elements.len() == 2);
    }

    #[test]
    fn level_change_updates_wall_height() {
        let mut p = Project::new();
        let w = wall(&mut p, v(0.0, 0.0), v(4000.0, 0.0));
        p.levels[1].elevation = 3600.0;
        assert_eq!(p.wall_z(w), Some((0.0, 3600.0)));
    }

    #[test]
    fn length_change_moves_connected_walls() {
        let mut p = Project::new();
        let a = wall(&mut p, v(0.0, 0.0), v(4000.0, 0.0));
        let b = wall(&mut p, v(4000.0, 0.0), v(4000.0, 3000.0));
        p.set_wall_length(a, 5000.0).unwrap();
        assert!(matches!(p.element(b).unwrap().kind, Kind::Wall { a, .. } if a == v(5000.0, 0.0)));
    }

    #[test]
    fn concave_floor_triangulates_to_the_same_area() {
        let l = [v(0.0, 0.0), v(4000.0, 0.0), v(4000.0, 2000.0), v(2000.0, 2000.0), v(2000.0, 4000.0), v(0.0, 4000.0)];
        assert!(validate_boundary(&l).is_ok());
        let sum: f64 = triangulate(&l).iter().map(|t| polygon_area(t).abs()).sum();
        assert!((sum - 12_000_000.0).abs() < 1.0);
        assert!(validate_boundary(&[v(0.0, 0.0), v(1000.0, 1000.0), v(1000.0, 0.0), v(0.0, 1000.0)]).is_err());
    }

    #[test]
    fn continuous_edit_is_one_undo_step() {
        let mut p = Project::new();
        let empty = p.clone();
        let mut h = History::default();
        h.group(true);
        for i in 1..5 {
            h.run(&mut p, |p| p.levels[1].elevation = 3000.0 + i as f64);
        }
        h.group(false);
        h.undo(&mut p);
        assert_eq!(p, empty);
    }

    #[test]
    fn loaded_family_is_placed_and_reloaded() {
        let mut p = Project::new();
        let mut f = Family::template(FamilyCategory::Component);
        let t = p.load_family(&f).unwrap();
        let level = p.levels[0].id;
        let id = p.add(t, Kind::Component { level, offset: 0.0, position: v(1000.0, 0.0), angle: 0.0 });
        let right =
            |p: &Project| p.prisms().iter().filter(|s| s.owner == id).flat_map(|s| s.poly.clone()).map(|q| q.x).fold(f64::MIN, f64::max);
        assert_eq!(right(&p), 1600.0);
        f.types[0].values[0].1 = 2000.0;
        assert_eq!(p.load_family(&f).unwrap(), t);
        assert_eq!(right(&p), 2000.0);
        assert_eq!(p.families.len(), 1);
        p.transform(&[id], |q| v(-q.x, q.y));
        assert!(right(&p).abs() < 1e-6);
        let door = Family::template(FamilyCategory::Door);
        let d = p.load_family(&door).unwrap();
        let w = wall(&mut p, v(0.0, 3000.0), v(4000.0, 3000.0));
        let o = p.add(d, Kind::Opening { host: w, along: 2000.0, sill: 0.0, flip: false, hand: false });
        assert!(p.prisms().iter().any(|s| s.owner == o && s.material == Some(Material::Wood)));
    }

    #[test]
    fn undo_redo_and_file_round_trip() {
        let mut p = Project::new();
        let empty = p.clone();
        let mut h = History::default();
        h.run(&mut p, |p| wall(p, v(0.0, 0.0), v(1000.0, 0.0)));
        let one = p.clone();
        h.undo(&mut p);
        assert_eq!(p, empty);
        h.redo(&mut p);
        assert_eq!(p, one);
        let path = std::env::temp_dir().join(format!("giteul-model-{}.gtl", std::process::id()));
        p.save(&path).unwrap();
        assert_eq!(Project::load(&path).unwrap(), p);
        // 새 기능이 없으면 버전 1로 저장해 이전 버전에서도 열린다.
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"format_version\": 1"));
        let newer = text.replace("\"format_version\": 1", &format!("\"format_version\": {}", FORMAT_VERSION + 1));
        std::fs::write(&path, newer).unwrap();
        assert!(Project::load(&path).is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn arc_wall_with_window_and_round_solid() {
        let mut p = Project::new();
        let (wall, window) = (type_id(&p, Category::Wall), type_id(&p, Category::Window));
        let base = p.levels[0].id;
        let id = p.add(
            wall,
            Kind::Wall {
                a: v(-3000.0, 0.0),
                b: v(3000.0, 0.0),
                location: LocationLine::Center,
                base,
                base_offset: 0.0,
                top: WallTop::Unconnected(3000.0),
                bulge: 1.0,
            },
        );
        let s = p.wall_shape(id).unwrap();
        assert!((s.length - std::f64::consts::PI * 3000.0).abs() < 1.0);
        let full: f64 = p.prisms().iter().map(|x| x.volume()).sum();
        let expected = s.length * s.half * 2.0 * 3000.0;
        assert!((full - expected).abs() < expected * 0.01, "{full} {expected}");
        p.add(window, Kind::Opening { host: id, along: s.length / 2.0, sill: 900.0, flip: false, hand: false });
        let cut: f64 = p.prisms().iter().filter(|x| x.category == Category::Wall).map(|x| x.volume()).sum();
        let t = p.types_of(Category::Window).next().unwrap();
        let hole = t.width * t.height * s.half * 2.0;
        // 분할점이 늘면 다각형 근사 면적이 조금 달라지므로 여유를 둔다.
        assert!((full - cut - hole).abs() < hole * 0.1, "{}", (full - cut) / hole);

        let mut family = Family::template(FamilyCategory::Component);
        for solid in &mut family.solids {
            solid.profile = crate::family::cylinder();
        }
        let first = p.load_family(&family).unwrap();
        let c = p.add(first, Kind::Component { level: base, offset: 0.0, position: v(0.0, 0.0), angle: 0.0 });
        let round: Vec<Prism> = p.prisms().into_iter().filter(|x| x.owner == c).collect();
        assert!(round.iter().all(|x| x.poly.len() > 4 && x.smooth_at(0)));
    }

    #[test]
    fn chamfer_removes_edges() {
        let mut p = Project::new();
        let mut family = Family::template(FamilyCategory::Component);
        family.solids.truncate(1);
        let mut volume = |family: &Family| {
            let ty = p.load_family(family).unwrap();
            let base = p.levels[0].id;
            let id = p.add(ty, Kind::Component { level: base, offset: 0.0, position: v(0.0, 0.0), angle: 0.0 });
            let total: f64 = p.prisms().iter().filter(|x| x.owner == id).map(|x| x.volume()).sum();
            p.delete(&[id]);
            total
        };
        let sharp = volume(&family);
        (family.solids[0].chamfer, family.solids[0].segments) = (15.0, 1);
        let flat = volume(&family);
        family.solids[0].segments = 6;
        let round = volume(&family);
        assert!(flat < round && round < sharp && flat > sharp * 0.9, "{flat} {round} {sharp}");
    }

    #[test]
    fn building_pad_cuts_and_fills_terrain() {
        let mut p = Project::new();
        p.terrain = Some(Terrain::generate(5, 6000.0));
        let pad = type_id(&p, Category::Pad);
        let level = p.levels[0].id;
        p.add(
            pad,
            Kind::Pad { level, offset: 0.0, points: vec![v(-5000.0, -5000.0), v(5000.0, -5000.0), v(5000.0, 5000.0), v(-5000.0, 5000.0)] },
        );
        let ground = p.ground().unwrap();
        for q in [v(0.0, 0.0), v(4999.0, 4999.0), v(-5000.0, 123.0)] {
            assert!((Terrain::height_at(&ground, q).unwrap() + 300.0).abs() < 0.5);
        }
        // 원본 지형은 바뀌지 않는다.
        assert_eq!(p.terrain, Some(Terrain::generate(5, 6000.0)));
    }

    #[test]
    fn damaged_files_are_reported_and_left_untouched() {
        let mut p = Project::new();
        let w = wall(&mut p, v(0.0, 0.0), v(4000.0, 0.0));
        let door = type_id(&p, Category::Door);
        p.add(door, Kind::Opening { host: w, along: 2000.0, sill: 0.0, flip: false, hand: false });
        p.validate().unwrap();
        let damage: [(&str, fn(&mut Project)); 8] = [
            ("Duplicate", |p| p.types[1].id = p.types[0].id),
            ("next_id", |p| p.next_id = 1),
            ("type is missing", |p| p.elements[0].type_id = 0),
            ("host wall", |p| {
                p.elements.remove(0);
            }),
            ("level is missing", |p| {
                if let Kind::Wall { base, .. } = &mut p.elements[0].kind {
                    *base = 9999;
                }
            }),
            ("invalid shape", |p| {
                if let Kind::Wall { b, .. } = &mut p.elements[0].kind {
                    b.x = 1e30;
                }
            }),
            ("invalid size", |p| p.types[0].thickness = -1.0),
            ("layer", |p| p.types[0].layers = vec![Layer { function: 0, thickness: 0.0 }]),
        ];
        let path = std::env::temp_dir().join(format!("giteul-damaged-{}.gtl", std::process::id()));
        for (expected, change) in damage {
            let mut bad = p.clone();
            change(&mut bad);
            bad.save(&path).unwrap();
            let text = std::fs::read_to_string(&path).unwrap();
            let error = Project::load(&path).unwrap_err();
            assert!(error.contains(expected), "{expected}: {error}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
        std::fs::write(&path, r#"{"format":"giteul-project","format_version":1}"#).unwrap();
        assert!(Project::load(&path).unwrap_err().contains("Missing"));
        let _ = std::fs::remove_file(&path);
        assert!(p.types[0].layer_lines().is_empty());
    }

    #[test]
    fn failed_or_repeated_family_reload_keeps_data() {
        let mut p = Project::new();
        for c in FamilyCategory::ALL {
            p.load_family(&Family::template(c)).unwrap();
        }
        p.validate().unwrap();
        let before = p.clone();
        let mut bad = Family::template(FamilyCategory::Component);
        bad.types[1].name = bad.types[0].name.clone();
        assert!(p.load_family(&bad).is_err());
        bad.types.clear();
        assert!(p.load_family(&bad).is_err());
        assert_eq!(p, before);
    }

    /// 프로그램이 만들 수 있는 상태는 손상으로 판정하지 않는다.
    #[test]
    fn everything_the_app_creates_stays_valid() {
        let mut p = Project::new();
        let level = p.levels[0].id;
        let mut walls = vec![];
        for (a, b) in [(v(0.0, 0.0), v(6000.0, 0.0)), (v(6000.0, 0.0), v(6000.0, 4000.0))] {
            walls.push(wall(&mut p, a, b));
        }
        let square = vec![v(0.0, 0.0), v(6000.0, 0.0), v(6000.0, 4000.0), v(0.0, 4000.0)];
        for (category, kind) in [
            (Category::Floor, Kind::Floor { level, offset: 0.0, points: square.clone() }),
            (Category::Ceiling, Kind::Floor { level, offset: 2600.0, points: square.clone() }),
            (Category::Roof, Kind::Roof { level, offset: 3000.0, points: square.clone(), slope: 30.0, gables: vec![] }),
            (Category::Pad, Kind::Pad { level, offset: 0.0, points: square.clone() }),
            (Category::Column, Kind::Column { level, offset: 0.0, position: v(100.0, 100.0), angle: 0.0 }),
            (Category::Beam, Kind::Beam { level, offset: 3000.0, a: v(0.0, 0.0), b: v(2000.0, 0.0) }),
            (Category::Stair, Kind::Stair { level, offset: 0.0, start: v(0.0, 0.0), end: v(3000.0, 0.0), turns: vec![] }),
            (Category::Railing, Kind::Railing { level, offset: 0.0, points: square[..2].to_vec() }),
        ] {
            let t = type_id(&p, category);
            p.add(t, kind);
        }
        p.add_grid(v(0.0, -1000.0), v(0.0, 5000.0));
        p.add_section(v(0.0, 2000.0), v(6000.0, 2000.0));
        p.add_hole(level, v(500.0, 500.0), v(1500.0, 1500.0)).unwrap();
        p.add_room(level, v(3000.0, 2000.0));
        p.add_note(level, v(0.0, 0.0));
        p.add_line(level, v(0.0, 0.0), v(100.0, 0.0), true);
        p.add_spot(level, v(0.0, 0.0));
        let copy = p.duplicate_plan(level, 0);
        let sheet = p.add_sheet();
        p.sheets[0].viewports.push(Viewport { view: SheetView::PlanCopy(level, copy), position: v(100.0, 100.0), scale: 100.0 });
        assert!(p.attach_to_roof(walls[0]));
        p.group(&walls);
        let source = p.clone();
        p.paste(&source, &walls, v(0.0, 8000.0), None);
        p.duplicate(&walls);
        p.split_wall(walls[1], v(6000.0, 2000.0)).unwrap();
        p.transform(&walls, |q| v(-q.x, q.y));
        p.delete(&[walls[0], sheet]);
        p.purge_unused();
        p.validate().unwrap();
    }

    fn footprint_area(p: &Project, id: u64) -> f64 {
        polygon_area(&p.wall_shape(id).unwrap().footprint()).abs()
    }

    #[test]
    fn three_and_four_wall_joints_do_not_overlap() {
        // T: 세 벽의 끝이 한 점에서 만난다. 일직선 두 벽이 이어지고 나머지가 맞댄다.
        let mut p = Project::new();
        let left = wall(&mut p, v(-3000.0, 0.0), v(0.0, 0.0));
        let right = wall(&mut p, v(0.0, 0.0), v(3000.0, 0.0));
        let stem = wall(&mut p, v(0.0, 0.0), v(0.0, 3000.0));
        assert!((footprint_area(&p, left) - 3000.0 * 200.0).abs() < 1.0);
        assert!((footprint_area(&p, stem) - 2900.0 * 200.0).abs() < 1.0);
        // 십자: 네 번째 벽도 주 벽의 면에서 멈춘다.
        let down = wall(&mut p, v(0.0, -3000.0), v(0.0, 0.0));
        for id in [stem, down] {
            assert!((footprint_area(&p, id) - 2900.0 * 200.0).abs() < 1.0);
        }
        assert!((footprint_area(&p, right) - 3000.0 * 200.0).abs() < 1.0);
    }

    #[test]
    fn crossing_walls_are_cut_and_thicker_one_wins() {
        let mut p = Project::new();
        let thin = wall(&mut p, v(-3000.0, 0.0), v(3000.0, 0.0));
        let thick = wall(&mut p, v(0.0, -3000.0), v(0.0, 3000.0));
        let wider = p.types_of(Category::Wall).nth(2).unwrap().id;
        p.element_mut(thick).unwrap().type_id = wider;
        assert!(p.wall_gaps(thick).is_empty());
        let gap = p.wall_gaps(thin)[0];
        assert!((gap.from - 2850.0).abs() < 1e-6 && (gap.to - 3150.0).abs() < 1e-6);
        assert!((volume(&p, thin) - 5700.0 * 200.0 * 3000.0).abs() < 1.0);
        assert!((volume(&p, thick) - 6000.0 * 300.0 * 3000.0).abs() < 1.0);
        let shape = p.wall_shape(thin).unwrap();
        assert_eq!(p.wall_runs(thin, &shape, 1200.0).len(), 2);
        assert!(p.fit_opening(thin, 3000.0, 900.0, 0).is_none());
    }

    #[test]
    fn disallowed_join_stays_square() {
        let mut p = Project::new();
        let a = wall(&mut p, v(0.0, 0.0), v(4000.0, 0.0));
        let b = wall(&mut p, v(4000.0, 0.0), v(4000.0, 3000.0));
        assert!((p.wall_shape(a).unwrap().end[0].x - 3900.0).abs() < 1e-6);
        p.set_joinable(a, 1, false);
        for id in [a, b] {
            let s = p.wall_shape(id).unwrap();
            assert!(((s.start[0] - s.start[1]).dot(s.tangent(0.0))).abs() < 1e-6);
            assert!(((s.end[0] - s.end[1]).dot(s.tangent(s.length))).abs() < 1e-6);
        }
    }

    #[test]
    fn shortening_a_wall_removes_openings_left_outside() {
        let mut p = Project::new();
        let w = wall(&mut p, v(0.0, 0.0), v(6000.0, 0.0));
        let t = type_id(&p, Category::Door);
        let near = p.add(t, Kind::Opening { host: w, along: 1000.0, sill: 0.0, flip: false, hand: false });
        let far = p.add(t, Kind::Opening { host: w, along: 5000.0, sill: 0.0, flip: false, hand: false });
        p.set_wall_length(w, 3000.0).unwrap();
        assert!(p.element(near).is_some() && p.element(far).is_none());
    }

    #[test]
    fn walls_across_openings_are_reported() {
        let mut p = Project::new();
        let host = wall(&mut p, v(0.0, 0.0), v(6000.0, 0.0));
        let door_type = p.types_of(Category::Door).next().unwrap().id;
        let door = p.add(door_type, Kind::Opening { host, along: 2000.0, sill: 0.0, flip: false, hand: false });
        wall(&mut p, v(0.0, 0.0), v(0.0, 3000.0));
        wall(&mut p, v(4000.0, -1000.0), v(4000.0, 1000.0));
        assert!(p.blocked_openings().is_empty());
        wall(&mut p, v(2000.0, -1000.0), v(2000.0, 1000.0));
        assert_eq!(p.blocked_openings().into_iter().collect::<Vec<_>>(), vec![door]);
    }

    #[test]
    fn spiral_u_stair_light_and_ceiling_grid() {
        let mut p = Project::new();
        p.ensure_types();
        let level = p.levels[0].id;
        let (steps, _) = p.stair_steps(level);
        // 나선형: 디딤판과 중심 기둥
        assert_eq!(p.spiral_parts(level, v(0.0, 0.0), v(1500.0, 0.0), 1000.0).len(), steps);
        // U자형: 참 두 곳
        let path = [v(0.0, 0.0), v(2400.0, 0.0), v(2400.0, 2400.0), v(0.0, 2400.0)];
        assert_eq!(p.stair_parts(level, &path, 1200.0).len(), steps - 1);
        let square = [v(0.0, 0.0), v(3000.0, 0.0), v(3000.0, 2400.0), v(0.0, 2400.0)];
        assert_eq!(p.grid_lines(&square, 600.0).len(), 4 + 3);
        assert_eq!(p.light_offset(level, v(0.0, 0.0), 60.0), 2510.0);
    }

    #[test]
    fn curved_wall_is_cut_where_another_wall_crosses() {
        let mut p = Project::new();
        let level = p.levels[0].id;
        let t = p.types[0].id;
        let mut add = |a: DVec2, b: DVec2, bulge: f64| {
            let top = WallTop::Unconnected(3000.0);
            p.add(t, Kind::Wall { a, b, location: LocationLine::Center, base: level, base_offset: 0.0, top, bulge })
        };
        let arc = add(v(-3000.0, 0.0), v(3000.0, 0.0), 0.5);
        let straight = add(v(0.0, -4000.0), v(0.0, 4000.0), 0.0);
        let gaps = p.wall_gaps(arc).len() + p.wall_gaps(straight).len();
        assert_eq!(gaps, 1);
    }
}
