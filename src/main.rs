#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod analysis;
mod annotate;
mod attach;
mod bcf;
mod bcf_ui;
mod clash_ui;
mod clip;
mod commands;
mod compare;
mod compare_ui;
mod constraint;
mod curve;
mod cut;
mod depend;
mod docs;
mod dwg;
mod dxf;
mod editor;
mod extras;
mod family;
mod feel;
mod formula;
mod graphics;
mod group;
mod handles;
mod hole;
mod host;
mod i18n;
mod ifc;
mod ifc_import;
mod library;
mod library_ui;
mod link;
mod link_ui;
mod model;
mod modify;
mod nested;
mod params;
mod parts;
mod parts_ui;
mod phase;
mod quality;
mod quality_ui;
mod render;
mod roof;
#[cfg(test)]
mod scenario;
mod schedule;
mod sets;
mod settings;
mod sheet;
mod solid;
mod terrain;
mod theme;
mod timeliner;
mod view;
mod viewpoint;
mod walk;
mod walls;

use crate::i18n::{tr, trf};
use curve::Curve;
use editor::Editor;
use eframe::egui::{self, Align2, Color32, FontId, Key, Pos2, Rect, Sense, Shape, Stroke, Vec2};
use eframe::egui_wgpu;
use family::{Family, FamilyCategory};
use glam::{DVec2, DVec3};
use model::*;
use std::path::{Path, PathBuf};
use std::time::Instant;
use terrain::{Brush, Landform, Terrain};
use view::{Camera2D, Camera3D};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const FONT: &[u8] = include_bytes!("../assets/NanumGothic-Regular.ttf");
const WARMUP_SECS: f64 = 1.0;
const MEASURE_SECS: f64 = 4.0;
const CUT_HEIGHT: f64 = 1200.0;
fn elevation_names() -> [&'static str; 4] {
    [tr("South", "남쪽 입면"), tr("East", "동쪽 입면"), tr("North", "북쪽 입면"), tr("West", "서쪽 입면")]
}
// 다크 모드 색상
use theme::ACCENT as BLUE;

// ---------------------------------------------------------------- 점검과 report.txt

struct Check {
    name: &'static str,
    result: Result<String, String>,
}

fn is_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".giteul-{}.tmp", std::process::id()));
    let ok = std::fs::write(&probe, b"ok").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

/// 실행 파일 옆(Mac은 .app 옆) -> 홈 폴더 -> 임시 폴더 순서로 쓸 수 있는 위치를 찾는다.
fn output_dir() -> PathBuf {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        let bundle = exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app"));
        if let Some(dir) = bundle.unwrap_or(&exe).parent() {
            candidates.push(dir.to_path_buf());
        }
    }
    for key in ["USERPROFILE", "HOME"] {
        if let Ok(home) = std::env::var(key) {
            candidates.push(PathBuf::from(home));
        }
    }
    candidates.into_iter().find(|d| is_writable(d)).unwrap_or_else(std::env::temp_dir)
}

fn build_report(info: &[String], checks: &[Check]) -> String {
    let passed = checks.iter().filter(|c| c.result.is_ok()).count();
    let mut out = trf!("Giteul {VERSION} self-check\n", "기틀(Giteul) {VERSION} 점검 결과\n");
    out += &trf!("Passed {} / Failed {}\n\n", "통과 {} / 실패 {}\n\n", passed, checks.len() - passed);
    for c in checks {
        out += &match &c.result {
            Ok(m) => trf!("[PASS] {}: {}\n", "[통과] {}: {}\n", c.name, m),
            Err(m) => trf!("[FAIL] {}: {}\n", "[실패] {}: {}\n", c.name, m),
        };
    }
    out += "\n";
    for line in info {
        out += line;
        out += "\n";
    }
    out
}

/// 메모장에서 한글이 깨지지 않도록 UTF-8 BOM을 붙인다.
fn write_report(dir: &Path, text: &str) -> Result<PathBuf, String> {
    let path = dir.join("report.txt");
    std::fs::write(&path, format!("\u{feff}{text}")).map_err(|e| e.to_string())?;
    Ok(path)
}

fn system_line() -> String {
    trf!("OS: {} {}", "운영체제: {} {}", std::env::consts::OS, std::env::consts::ARCH)
}

fn write_failure(message: String) {
    let text = build_report(&[system_line()], &[Check { name: tr("Run", "실행"), result: Err(message) }]);
    let _ = write_report(&output_dir(), &text);
}

/// 뷰의 공정 필터 선택
fn phase_choice(ui: &mut egui::Ui, salt: impl std::hash::Hash + std::fmt::Debug, phase: &mut phase::PhaseFilter) -> bool {
    let old = *phase;
    egui::ComboBox::from_id_salt(salt).selected_text(phase.label()).show_ui(ui, |ui| {
        for f in phase::PhaseFilter::ALL {
            ui.selectable_value(phase, f, f.label());
        }
    });
    *phase != old
}

/// 탐색기에서 순서를 바꾸려고 끄는 뷰의 키
struct BrowserDrag(String);

/// 폴더가 없는 항목을 먼저, 그다음 폴더별로 묶어 그린다.
fn in_folders(
    ui: &mut egui::Ui,
    folders: &std::collections::BTreeMap<String, String>,
    list: Vec<(ViewId, String, String)>,
    open: Option<bool>,
    item: &mut dyn FnMut(&mut egui::Ui, ViewId, String),
) {
    let mut grouped = std::collections::BTreeMap::<&String, Vec<(ViewId, String)>>::new();
    for (view, key, name) in list {
        match folders.get(&key) {
            Some(folder) => grouped.entry(folder).or_default().push((view, name)),
            None => item(ui, view, name),
        }
    }
    let editing = egui::Id::unique("folder editing");
    for (folder, members) in grouped {
        // 이름을 바꾸는 중인 폴더는 머리글 위에 입력칸을 둔다. (원래 이름, 입력한 이름)
        if let Some((old, mut text)) = ui.data(|d| d.get_temp::<(String, String)>(editing)).filter(|e| &e.0 == folder) {
            let field = ui.text_edit_singleline(&mut text);
            if field.lost_focus() {
                ui.data_mut(|d| d.remove_temp::<(String, String)>(editing));
                if !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    ui.data_mut(|d| d.insert_temp(egui::Id::unique("folder renamed"), (old, text)));
                }
            } else {
                // 입력 위치를 얻을 때까지만 요청한다. 메뉴가 닫히는 동안에는 바로 얻지 못한다.
                let asked = editing.with("focused");
                if field.has_focus() {
                    ui.data_mut(|d| d.insert_temp(asked, true));
                } else if !ui.data(|d| d.get_temp::<bool>(asked).unwrap_or(false)) {
                    field.request_focus();
                    ui.ctx().request_repaint();
                }
                ui.data_mut(|d| d.insert_temp(editing, (old, text)));
            }
        }
        let header = egui::CollapsingHeader::new(folder.as_str()).id_salt(folder).default_open(true).open(open).show(ui, |ui| {
            for (view, name) in members {
                item(ui, view, name);
            }
        });
        header.header_response.context_menu(|ui| {
            if ui.button(tr("Rename Folder", "폴더 이름 바꾸기")).clicked() {
                ui.data_mut(|d| {
                    d.remove_temp::<bool>(editing.with("focused"));
                    d.insert_temp(editing, (folder.clone(), folder.clone()));
                });
                ui.close();
            }
        });
        if let Some(drag) = header.header_response.dnd_release_payload::<BrowserDrag>() {
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("folder drop"), (drag.0.clone(), folder.clone())));
        }
    }
}

/// 점검용이자 처음 살펴볼 수 있는 예제 주택
fn sample_project() -> Project {
    let mut p = Project::new();
    p.name = "Sample House".into();
    let (l1, l2) = (p.levels[0].id, p.levels[1].id);
    let ty = |p: &Project, c| p.types_of(c).next().unwrap().id;
    let (wall, door, window, floor, roof) =
        (ty(&p, Category::Wall), ty(&p, Category::Door), ty(&p, Category::Window), ty(&p, Category::Floor), ty(&p, Category::Roof));
    let pts = [DVec2::new(-4000.0, -3000.0), DVec2::new(-4000.0, 3000.0), DVec2::new(4000.0, 3000.0), DVec2::new(4000.0, -3000.0)];
    let walls: Vec<u64> = (0..4)
        .map(|i| {
            p.add(
                wall,
                Kind::Wall {
                    a: pts[i],
                    b: pts[(i + 1) % 4],
                    location: LocationLine::Center,
                    base: l1,
                    base_offset: 0.0,
                    top: WallTop::Level { level: l2, offset: 0.0 },
                    bulge: 0.0,
                },
            )
        })
        .collect();
    p.add(door, Kind::Opening { host: walls[3], along: 2500.0, sill: 0.0, flip: true, hand: false });
    for (host, along) in [(walls[3], 6000.0), (walls[1], 2000.0), (walls[1], 6000.0), (walls[2], 3000.0)] {
        p.add(window, Kind::Opening { host, along, sill: 900.0, flip: false, hand: false });
    }
    p.add(floor, Kind::Floor { level: l1, offset: 0.0, points: pts.to_vec() });
    let eaves = pts.map(|q| q + q.signum() * 400.0);
    p.add(roof, Kind::Roof { level: l2, offset: 0.0, points: eaves.to_vec(), slope: 0.0, gables: vec![] });
    p.add_grid(DVec2::new(-4000.0, -5000.0), DVec2::new(-4000.0, 5000.0));
    p.add_grid(DVec2::new(4000.0, -5000.0), DVec2::new(4000.0, 5000.0));
    p
}

fn model_checks() -> Vec<Check> {
    let p = sample_project();
    let path = std::env::temp_dir().join(format!("giteul-check-{}.gtl", std::process::id()));
    let file = p.save(&path).and_then(|_| Project::load(&path));
    let _ = std::fs::remove_file(&path);
    let prisms = p.prisms();
    let volume: f64 = prisms.iter().filter(|s| s.category == Category::Wall).map(Prism::volume).sum();
    // 8m x 6m 벽 4개(결합) - 문 1개, 창 4개
    let expected = (28_000.0 * 3000.0 - 900.0 * 2100.0 - 4.0 * 1200.0 * 1200.0) * 200.0;
    let mut with_family = Project::new();
    let family = with_family.load_family(&Family::template(FamilyCategory::Window));
    vec![
        Check {
            name: tr("Family (.gfa) load", "패밀리(.gfa) 로드"),
            result: family.map(|_| trf!("{} types", "유형 {}개", with_family.types.iter().filter(|t| t.source != 0).count())),
        },
        Check {
            name: tr("Project file (.gtl)", "프로젝트 파일(.gtl)"),
            result: match file {
                Ok(loaded) if loaded == p => Ok(tr("Reopened file matches", "저장 후 다시 연 내용이 같음").into()),
                Ok(_) => Err(tr("Reopened file differs", "다시 연 내용이 다름").into()),
                Err(e) => Err(e),
            },
        },
        Check {
            name: tr("Wall joins and openings", "벽 결합과 문·창 구멍"),
            result: if (volume - expected).abs() < 1000.0 {
                Ok(tr("Volume matches", "부피 일치").into())
            } else {
                Err(trf!("Volume {volume:.0}, expected {expected:.0}", "부피 {volume:.0}, 기준 {expected:.0}"))
            },
        },
    ]
}

// ---------------------------------------------------------------- 상태

#[derive(Clone, Copy, PartialEq)]
enum ViewId {
    Plan(u64, u64),
    ThreeD,
    Elevation(usize),
    Section(u64),
    Schedule(Category),
    RoomSchedule,
    Takeoff,
    Sheet(u64),
}

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Select,
    Wall,
    Door,
    Window,
    Floor,
    Ceiling,
    Roof,
    Component,
    Pad,
    Sculpt,
    Grid,
    Section,
    Column,
    Beam,
    Stair,
    Railing,
    Dimension,
    Room,
    Move,
    Copy,
    Rotate,
    Mirror,
    Array,
    Trim,
    Split,
    Offset,
    Align,
    Match,
    Paste,
    Text,
    Measure,
    Opening,
    DetailLine,
    RefPlane,
    Spot,
    Extend,
    AngleDim,
    RadiusDim,
    FilledRegion,
    Cloud,
}

impl Tool {
    fn label(self) -> &'static str {
        match self {
            Self::Align => tr("Align (AL)", "정렬 (AL)"),
            Self::Match => tr("Match Type (MA)", "유형 일치 (MA)"),
            Self::Paste => tr("Paste", "붙여넣기"),
            Self::Opening => tr("Floor Opening (SO)", "바닥 개구부 (SO)"),
            Self::AngleDim => tr("Angular Dimension", "각도 치수"),
            Self::RadiusDim => tr("Radial Dimension", "반지름 치수"),
            Self::FilledRegion => tr("Filled Region", "채워진 영역"),
            Self::Cloud => tr("Revision Cloud", "구름형 수정기호"),
            Self::Extend => tr("Trim/Extend Single (ET)", "단일 연장/자르기 (ET)"),
            Self::DetailLine => tr("Detail Line (DL)", "상세선 (DL)"),
            Self::RefPlane => tr("Reference Plane (RP)", "참조 평면 (RP)"),
            Self::Spot => tr("Spot Elevation (EL)", "지정점 표고 (EL)"),
            Self::Text => tr("Text (TX)", "문자 (TX)"),
            Self::Measure => tr("Measure (ME)", "측정 (ME)"),
            Self::Select => tr("Select (MD)", "선택 (MD)"),
            Self::Wall => tr("Wall (WA)", "벽 (WA)"),
            Self::Door => tr("Door (DR)", "문 (DR)"),
            Self::Window => tr("Window (WN)", "창 (WN)"),
            Self::Floor => tr("Floor (SB)", "바닥 (SB)"),
            Self::Ceiling => tr("Ceiling (CG)", "천장 (CG)"),
            Self::Roof => tr("Roof (RF)", "지붕 (RF)"),
            Self::Pad => tr("Building Pad (BP)", "건물 패드 (BP)"),
            Self::Sculpt => tr("Edit Terrain (TE)", "지형 편집 (TE)"),
            Self::Component => tr("Component (CM)", "구성요소 (CM)"),
            Self::Column => tr("Column (CL)", "기둥 (CL)"),
            Self::Beam => tr("Beam (BM)", "보 (BM)"),
            Self::Stair => tr("Stair (ST)", "계단 (ST)"),
            Self::Railing => tr("Railing (RL)", "난간 (RL)"),
            Self::Grid => tr("Grid (GR)", "그리드 (GR)"),
            Self::Section => tr("Section", "단면"),
            Self::Dimension => tr("Dimension (DI)", "치수 (DI)"),
            Self::Room => tr("Room (RM)", "룸 (RM)"),
            Self::Move => tr("Move (MV)", "이동 (MV)"),
            Self::Copy => tr("Copy (CO)", "복사 (CO)"),
            Self::Rotate => tr("Rotate (RO)", "회전 (RO)"),
            Self::Mirror => tr("Mirror (MM)", "대칭 (MM)"),
            Self::Array => tr("Array (AR)", "배열 (AR)"),
            Self::Trim => tr("Trim to Corner (TR)", "모서리 정리 (TR)"),
            Self::Split => tr("Split (SL)", "분할 (SL)"),
            Self::Offset => tr("Offset (OF)", "간격띄우기 (OF)"),
        }
    }
    fn category(self) -> Option<Category> {
        match self {
            Self::Wall => Some(Category::Wall),
            Self::Door => Some(Category::Door),
            Self::Window => Some(Category::Window),
            Self::Floor => Some(Category::Floor),
            Self::Ceiling => Some(Category::Ceiling),
            Self::Roof => Some(Category::Roof),
            Self::Component => Some(Category::Component),
            Self::Pad => Some(Category::Pad),
            Self::Column => Some(Category::Column),
            Self::Beam => Some(Category::Beam),
            Self::Stair => Some(Category::Stair),
            Self::Railing => Some(Category::Railing),
            _ => None,
        }
    }
}

/// 리본 탭
#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Architecture,
    Site,
    View,
    Family,
    Modify,
}

/// 벽·바닥·지붕을 그리는 방법
#[derive(Clone, Copy, PartialEq)]
enum DrawMode {
    Line,
    Arc,
    Circle,
}

enum Action {
    New,
    ImportDxf,
    NewSheet,
    Sample,
    ExportDxf,
    ExportObj,
    ExportIfc,
    ImportIfc,
    IfcMapping,
    ClearIfcMapping,
    Render,
    Options,
    Recover,
    Open,
    Save,
    SaveAs,
    Undo,
    Redo,
    Delete,
    SetTool(Tool),
    AddLevel,
    Fit,
    OpenView(ViewId),
    Finish,
    Cancel,
    EditFamily,
    LoadFamily,
    MakeTerrain,
    Hide,
    Isolate,
    Unhide,
    Pin,
    Unpin,
    Copy,
    PasteStart,
    PasteLevel(u64),
    ToggleTags,
    Group,
    Ungroup,
    SelectAll,
    CreateSimilar,
    Visibility,
    Clash,
    Coordinates,
    Purge,
    EditInstanceFamily,
    Nudge(i8, i8, bool),
    ZoomRegion,
    SelectionBox,
    ViewStyle(Style),
    SelectPrevious,
    HideCategory,
    IsolateCategory,
    HideCategoryInView,
    /// 선택 객체를 이 뷰에 저장해 숨기거나 색을 지정한다.
    OverrideInView(Option<Option<[u8; 3]>>),
    ZoomOut,
    ZoomPrevious,
    RevealHidden,
    UnhideElement,
}

struct Measure {
    started: Instant,
    from: Option<Instant>,
    frames: u32,
    done: bool,
}

struct App {
    chain: Option<DVec2>,
    drag_end: Option<(u64, usize)>,
    drag_level: Option<u64>,
    /// 선택 객체를 끌어 옮기는 시작점
    moving: Option<DVec2>,
    moving3: Option<glam::DVec3>,
    /// 탐색기에서 이름을 고치는 중인 뷰
    renaming: Option<(ViewId, String)>,
    /// 탐색기 검색어, 이름순 정렬, 이름을 바꾸는 중인 유형
    browser_search: String,
    browser_sort: bool,
    renaming_type: Option<(u64, String)>,
    /// 새 뷰 템플릿 이름
    template_name: String,
    /// 복사 도구를 끝내지 않고 계속 붙인다
    copy_multiple: bool,
    /// Shift·Ctrl로 함께 고른 하위 구성요소
    part_more: Vec<String>,
    /// 끌어 옮기는 중인 하위 구성요소의 시작점
    part_drag: Option<glam::DVec3>,
    /// 바닥 개구부를 모든 층에 뚫기
    shaft: bool,
    /// 다음 영역 끌기는 선택이 아니라 확대 (ZR)
    zoom_region: bool,
    /// Tab으로 고른 겹친 객체 (커서 위치, 순번)
    tab_pick: Option<(Pos2, usize)>,
    cut: f64,
    last_tool: Option<Tool>,
    previous: Vec<u64>,
    /// ZP로 돌아갈 평면 뷰의 (레벨, 카메라)
    zoom_history: Vec<(u64, Camera2D)>,
    by_category: std::collections::HashSet<u64>,
    /// 숨긴 요소 보기(RH). 켜져 있는 동안 숨긴 것은 여기에 옮겨 두고 자홍색으로 그린다.
    reveal: bool,
    revealed: std::collections::HashSet<u64>,
    visibility_open: bool,
    /// 간섭 검토 창: 열림, 비교할 두 분류의 순번, 결과
    clash_open: bool,
    clash: clash_ui::Panel,
    quality: quality_ui::Panel,
    issues: bcf_ui::Panel,
    compare: compare_ui::Panel,
    library: library_ui::Panel,
    viewpoints: viewpoint::Panel,
    sets: sets::Panel,
    walk: walk::Walk,
    timeline: timeliner::Panel,
    coordinates_open: bool,
    settings: settings::Settings,
    options_open: bool,
    shortcut_search: String,
    render: Option<render::Window>,
    project: Project,
    saved: Project,
    history: History,
    path: Option<PathBuf>,
    tool: Tool,
    selection: Vec<u64>,
    /// 고른 하위 구성요소: (객체, 중첩 경로)
    part: Option<(u64, String)>,
    chosen: [u64; 12],
    tab: Tab,
    brush: Brush,
    brush_radius: f64,
    /// 브러시 세기 (1~10)
    brush_strength: f64,
    /// 평탄화 목표 높이 (드래그를 시작한 지점)
    flatten_target: Option<f64>,
    seed: u64,
    amplitude: f64,
    landform: Landform,
    angle: f64,
    draw: DrawMode,
    /// 원호를 그릴 때 정해 둔 끝점
    arc_end: Option<DVec2>,
    editor: Option<Editor>,
    /// 편집기를 화면에 표시 중인지 (프로젝트로 돌아가도 편집 내용은 유지)
    in_editor: bool,
    location: LocationLine,
    wall_height: Option<f64>,
    array_count: usize,
    offset_distance: f64,
    /// 꺾인 계단을 그리는 중인지
    turned_stair: bool,
    points: Vec<DVec2>,
    typed: String,
    keys: String,
    key_time: Instant,
    hand: bool,
    tabs: Vec<ViewId>,
    view: ViewId,
    cam2: std::collections::HashMap<u64, Camera2D>,
    cam3: Camera3D,
    elev: [Camera3D; 4],
    cam_section: std::collections::HashMap<u64, Camera3D>,
    /// 시트에서 끌고 있는 뷰의 번호
    dragged: Option<usize>,
    /// 임시로 숨긴 객체
    hidden: std::collections::HashSet<u64>,
    /// 복사한 시점의 모델과 객체
    clipboard: Option<(Project, Vec<u64>)>,
    need_fit: bool,
    box_start: Option<Pos2>,
    dim_edit: Option<String>,
    message: String,
    measure: Measure,
    auto_exit: bool,
    allow_close: bool,
    autosaved: Instant,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, auto_exit: bool) -> Self {
        let mut fonts = egui::FontDefinitions::default();
        fonts.font_data.insert("nanum".into(), std::sync::Arc::new(egui::FontData::from_static(FONT)));
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts.families.entry(family).or_default().insert(0, "nanum".into());
        }
        cc.egui_ctx.set_fonts(fonts);
        theme::apply(&cc.egui_ctx);
        if let Some(state) = &cc.wgpu_render_state {
            view::init_gpu(state);
        }
        let project = if auto_exit { sample_project() } else { Project::new() };
        let first = project.levels[0].id;
        let mut app = Self {
            saved: project.clone(),
            project,
            history: History::default(),
            path: None,
            tool: Tool::Select,
            selection: vec![],
            part: None,
            chosen: [0; 12],
            tab: Tab::Architecture,
            brush: Brush::Raise,
            brush_radius: 8000.0,
            brush_strength: 4.0,
            flatten_target: None,
            seed: 1,
            amplitude: 6000.0,
            landform: Landform::default(),
            angle: 0.0,
            draw: DrawMode::Line,
            arc_end: None,
            editor: None,
            in_editor: false,
            location: LocationLine::Center,
            turned_stair: false,
            array_count: 3,
            offset_distance: 1000.0,
            wall_height: None,
            points: vec![],
            typed: String::new(),
            keys: String::new(),
            key_time: Instant::now(),
            hand: false,
            tabs: vec![ViewId::Plan(first, 0), ViewId::ThreeD],
            view: if auto_exit { ViewId::ThreeD } else { ViewId::Plan(first, 0) },
            cam2: Default::default(),
            cam3: Camera3D::new(),
            elev: [0, 1, 2, 3].map(Camera3D::elevation),
            cam_section: Default::default(),
            dragged: None,
            hidden: Default::default(),
            render: None,
            drag_end: None,
            drag_level: None,
            moving: None,
            moving3: None,
            renaming: None,
            browser_search: String::new(),
            browser_sort: false,
            renaming_type: None,
            template_name: String::new(),
            copy_multiple: false,
            part_more: Vec::new(),
            part_drag: None,
            shaft: false,
            zoom_region: false,
            tab_pick: None,
            cut: CUT_HEIGHT,
            chain: None,
            last_tool: None,
            previous: vec![],
            zoom_history: vec![],
            by_category: Default::default(),
            reveal: false,
            revealed: Default::default(),
            visibility_open: false,
            clash_open: false,
            clash: Default::default(),
            quality: Default::default(),
            issues: Default::default(),
            compare: Default::default(),
            library: Default::default(),
            viewpoints: Default::default(),
            sets: Default::default(),
            walk: Default::default(),
            timeline: Default::default(),
            coordinates_open: false,
            settings: settings::Settings::load(&output_dir()),
            options_open: false,
            shortcut_search: String::new(),
            clipboard: None,
            need_fit: auto_exit,
            box_start: None,
            dim_edit: None,
            message: String::new(),
            measure: Measure { started: Instant::now(), from: None, frames: 0, done: false },
            auto_exit,
            allow_close: false,
            autosaved: Instant::now(),
        };
        app.reset_types();
        app
    }

    fn reset_types(&mut self) {
        for c in Category::ALL {
            self.chosen[c as usize] = self.project.types_of(c).next().map_or(0, |t| t.id);
        }
    }

    fn edit<T>(&mut self, f: impl FnOnce(&mut Project) -> T) -> T {
        let (result, outcome) = self.history.run(&mut self.project, |p| {
            let out = p.apply_edit(f);
            p.prune_viewports();
            out
        });
        if let Some(message) = outcome.message() {
            self.message = message;
        }
        result
    }

    fn import_dxf(&mut self, level: u64, path: &std::path::Path) {
        let is_dwg = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dwg"));
        let result = std::fs::read(path)
            .map_err(|e| e.to_string())
            .and_then(|d| if is_dwg { dwg::to_dxf(&d) } else { Ok(d) })
            .and_then(|d| dxf::parse(&d).map_err(str::to_string));
        match result {
            Ok(mut r) => {
                // 모델이 있으면 모델 중심에, 없으면 원점에 맞춘다.
                let points: Vec<DVec2> = self.project.prisms().iter().flat_map(|s| s.poly.clone()).collect();
                let (lo, hi) = points.iter().fold((DVec2::splat(f64::MAX), DVec2::splat(f64::MIN)), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
                dxf::center_on(&mut r.lines, &mut r.texts, if points.is_empty() { DVec2::ZERO } else { (lo + hi) / 2.0 });
                let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                let (count, skipped) = (r.lines.len(), r.skipped);
                self.message = if r.truncated {
                    trf!("Imported {count} lines (limit reached)", "선분 {count}개를 가져왔습니다(한도 도달)")
                } else {
                    trf!("Imported {count} lines, {skipped} objects skipped", "선분 {count}개, 제외한 객체 {skipped}개")
                };
                self.edit(|p| p.add_underlay(level, name, r.lines, r.texts));
                self.open_view(ViewId::Plan(level, 0));
                self.need_fit = true;
            }
            Err(e) => self.message = trf!("Import failed: {e}", "가져오기 실패: {e}"),
        }
    }

    fn set_tool(&mut self, tool: Tool) {
        if tool != Tool::Select && tool != Tool::Paste {
            self.last_tool = Some(tool);
        }
        if tool == Tool::Component {
            if self.project.types_of(Category::Component).next().is_none() {
                self.message = tr(
                    "Use 'Load Family' or 'Load into Project' first",
                    "먼저 '패밀리 로드' 또는 패밀리 편집기의 '프로젝트에 로드'를 사용하십시오",
                )
                .into();
                return;
            }
            if self.project.ty(self.chosen[Category::Component as usize]).is_none() {
                self.reset_types();
            }
        }
        if let Some(c) = tool.category().filter(|c| {
            matches!(
                c,
                Category::Wall
                    | Category::Pad
                    | Category::Beam
                    | Category::Column
                    | Category::Stair
                    | Category::Railing
                    | Category::Ceiling
            )
        }) {
            // 이전 버전에서 저장한 프로젝트에는 없는 유형이 있다.
            if self.project.types_of(c).next().is_none()
                || (c == Category::Wall && !self.project.types_of(c).any(|t| t.family == CURTAIN))
                || (c == Category::Stair && !self.project.types_of(c).any(|t| t.family == RAMP))
            {
                self.edit(Project::ensure_types);
                self.reset_types();
            }
        }
        if tool == Tool::Sculpt {
            if self.project.terrain.is_none() {
                self.message = tr("Create a terrain first", "먼저 지형을 생성하십시오").into();
                return;
            }
            if !matches!(self.view, ViewId::ThreeD) {
                self.open_view(ViewId::ThreeD);
            }
        }
        if matches!(tool, Tool::Move | Tool::Copy | Tool::Rotate | Tool::Mirror | Tool::Array) && self.selection.is_empty() {
            self.message = tr("Select an element first", "먼저 객체를 선택하십시오").into();
            return;
        }
        if !matches!(tool, Tool::Select | Tool::Sculpt) && !matches!(self.view, ViewId::Plan(..)) {
            // 그리기와 수정 도구는 평면 뷰에서 작업한다.
            let level = self.project.levels[0].id;
            self.open_view(ViewId::Plan(level, 0));
        }
        if tool.category().is_some()
            || matches!(
                tool,
                Tool::Grid
                    | Tool::Section
                    | Tool::Dimension
                    | Tool::AngleDim
                    | Tool::RadiusDim
                    | Tool::Room
                    | Tool::Text
                    | Tool::Measure
                    | Tool::DetailLine
                    | Tool::RefPlane
                    | Tool::Spot
                    | Tool::FilledRegion
                    | Tool::Cloud
            )
        {
            self.selection.clear();
        }
        self.tool = tool;
        self.points.clear();
        self.arc_end = None;
        self.typed.clear();
        self.dim_edit = None;
        self.message.clear();
    }

    fn open_view(&mut self, v: ViewId) {
        if !self.tabs.contains(&v) {
            self.tabs.push(v);
        }
        self.view = v;
        self.points.clear();
        self.arc_end = None;
        self.typed.clear();
        self.dim_edit = None;
    }

    fn dirty(&self) -> bool {
        self.project != self.saved
    }

    /// 저장하지 않은 내용이 있으면 확인한다. false면 작업을 중단한다.
    fn confirm_discard(&mut self) -> bool {
        if !self.dirty() {
            return true;
        }
        let answer = rfd::MessageDialog::new()
            .set_title(tr("Giteul", "기틀"))
            .set_description(tr("Save changes?", "변경 내용을 저장하시겠습니까?"))
            .set_buttons(rfd::MessageButtons::YesNoCancel)
            .show();
        match answer {
            rfd::MessageDialogResult::Yes => self.save(false),
            rfd::MessageDialogResult::No => true,
            _ => false,
        }
    }

    fn save(&mut self, choose: bool) -> bool {
        let path = match (&self.path, choose) {
            (Some(p), false) => Some(p.clone()),
            _ => rfd::FileDialog::new()
                .add_filter(tr("Giteul Project", "기틀 프로젝트"), &["gtl"])
                .set_file_name("New Project.gtl")
                .save_file(),
        };
        let Some(path) = path else { return false };
        let path = path.with_extension("gtl");
        match self.project.save(&path) {
            Ok(()) => {
                self.saved = self.project.clone();
                self.message = trf!("Saved: {}", "저장: {}", path.display());
                self.note_recent(&path);
                self.path = Some(path);
                true
            }
            Err(e) => {
                self.message = trf!("Save failed: {e}", "저장 실패: {e}");
                false
            }
        }
    }

    fn replace_project(&mut self, project: Project, path: Option<PathBuf>) {
        self.saved = project.clone();
        self.project = project;
        self.path = path;
        self.history = History::default();
        self.hidden.clear();
        self.revealed.clear();
        self.reveal = false;
        self.clipboard = None;
        self.selection.clear();
        self.tool = Tool::Select;
        self.points.clear();
        self.arc_end = None;
        self.cam2.clear();
        self.cam_section.clear();
        let level = self.project.levels.first().map_or(0, |l| l.id);
        self.tabs = vec![ViewId::Plan(level, 0), ViewId::ThreeD];
        self.view = ViewId::Plan(level, 0);
        self.need_fit = true;
        self.reset_types();
    }

    fn apply(&mut self, action: Action) {
        if matches!(action, Action::Delete | Action::Pin | Action::Unpin | Action::Group | Action::Ungroup | Action::Copy) {
            self.drop_linked_from_selection();
        }
        self.check_part();
        // 하위 구성요소를 고른 상태에서는 상위 객체를 지우거나 옮기지 않는다.
        if self.part.is_some() {
            match action {
                Action::Delete => return self.edit_parts(|p, id, paths| p.delete_parts(id, paths)),
                Action::Nudge(x, y, big) => {
                    let (x, y) = (f64::from(x), f64::from(y));
                    let direction = if self.view == ViewId::ThreeD { feel::screen_axis(x, y, self.cam3.yaw) } else { DVec2::new(x, y) };
                    let offset = direction * if big { 100.0 } else { 10.0 };
                    return self.edit_parts(|p, id, paths| p.move_parts(id, paths, offset, 0.0));
                }
                Action::Copy => {
                    self.message = tr("Use Copy (CO) for nested components", "하위 구성요소는 복사 도구(CO)를 사용하십시오").into();
                    return;
                }
                _ => {}
            }
        }
        match action {
            Action::New => {
                if self.confirm_discard() {
                    self.replace_project(Project::new(), None);
                }
            }
            Action::ImportDxf => {
                let level = match self.view {
                    ViewId::Plan(l, _) => l,
                    _ => self.project.levels[0].id,
                };
                if let Some(path) = rfd::FileDialog::new().add_filter("DXF, DWG", &["dxf", "DXF", "dwg", "DWG"]).pick_file() {
                    self.import_dxf(level, &path);
                }
            }
            Action::ExportDxf => {
                let level = match self.view {
                    ViewId::Plan(l, _) => l,
                    _ => self.project.levels[0].id,
                };
                if let Some(path) =
                    rfd::FileDialog::new().add_filter("DXF", &["dxf"]).add_filter("DWG", &["dwg"]).set_file_name("plan.dxf").save_file()
                {
                    let text = annotate::plan_dxf(&self.project, level);
                    let is_dwg = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dwg"));
                    let data = if is_dwg { dwg::from_dxf(&text) } else { Ok(text.into_bytes()) };
                    self.message = match data.and_then(|d| std::fs::write(&path, d).map_err(|e| e.to_string())) {
                        Ok(()) => trf!("Saved: {}", "저장: {}", path.display()),
                        Err(e) => trf!("Save failed: {e}", "저장 실패: {e}"),
                    };
                }
            }
            Action::ExportObj => {
                if let Some(path) = rfd::FileDialog::new().add_filter("OBJ", &["obj"]).set_file_name("model.obj").save_file() {
                    self.message = match std::fs::write(&path, annotate::obj(&self.project)) {
                        Ok(()) => trf!("Saved: {}", "저장: {}", path.display()),
                        Err(e) => trf!("Save failed: {e}", "저장 실패: {e}"),
                    };
                }
            }
            Action::Recover => {
                if self.confirm_discard() {
                    match Project::load(&output_dir().join(AUTOSAVE_FILE)) {
                        Ok(p) if !p.levels.is_empty() => {
                            self.replace_project(p, None);
                            // 저장하지 않은 상태로 표시해 다시 저장하게 한다.
                            self.saved = Project::new();
                        }
                        Err(e) if output_dir().join(AUTOSAVE_FILE).exists() => self.message = trf!("Recover failed: {e}", "복구 실패: {e}"),
                        _ => self.message = tr("No autosave file", "자동 저장 파일이 없습니다").into(),
                    }
                }
            }
            Action::NewSheet => {
                let id = self.edit(Project::add_sheet);
                self.open_view(ViewId::Sheet(id));
            }
            Action::Sample => {
                if self.confirm_discard() {
                    self.replace_project(sample_project(), None);
                }
            }
            Action::Open => {
                if self.confirm_discard() {
                    if let Some(path) = rfd::FileDialog::new().add_filter(tr("Giteul Project", "기틀 프로젝트"), &["gtl"]).pick_file()
                    {
                        self.open_path(path);
                    }
                }
            }
            Action::Save => {
                self.save(false);
            }
            Action::SaveAs => {
                self.save(true);
            }
            Action::Undo | Action::Redo => {
                if matches!(action, Action::Undo) {
                    self.history.undo(&mut self.project);
                } else {
                    self.history.redo(&mut self.project);
                }
                let project = &self.project;
                self.selection.retain(|id| project.has(*id));
                self.drop_missing_views();
                self.points.clear();
                self.arc_end = None;
            }
            Action::Hide => {
                self.hidden.extend(std::mem::take(&mut self.selection));
            }
            Action::Isolate => {
                if !self.selection.is_empty() {
                    let p = &self.project;
                    let all = p
                        .elements
                        .iter()
                        .map(|e| e.id)
                        .chain(p.grids.iter().map(|g| g.id))
                        .chain(p.sections.iter().map(|x| x.id))
                        .chain(p.dimensions.iter().map(|d| d.id))
                        .chain(p.rooms.iter().map(|r| r.id))
                        .chain(p.notes.iter().map(|n| n.id))
                        .chain(p.lines.iter().map(|l| l.id))
                        .chain(p.spots.iter().map(|s| s.id))
                        .chain(p.regions.iter().map(|r| r.id));
                    // 고른 문·창의 벽과 고른 벽의 문·창도 함께 남긴다.
                    let keep = |id: u64| {
                        self.selection.contains(&id)
                            || p.elements.iter().any(|e| match e.kind {
                                Kind::Opening { host, .. } => {
                                    (e.id == id && self.selection.contains(&host)) || (host == id && self.selection.contains(&e.id))
                                }
                                _ => false,
                            })
                    };
                    self.hidden = all.filter(|id| !keep(*id)).collect();
                }
            }
            Action::Unhide => {
                self.hidden.clear();
                self.revealed.clear();
            }
            Action::RevealHidden => self.reveal = !self.reveal,
            Action::OverrideInView(value) => self.override_in_view(value),
            Action::UnhideElement => {
                if let Some(key) = self.view_key() {
                    let own = self.project.view_overrides.get(&key);
                    let ids: Vec<u64> = self.selection.iter().copied().filter(|id| own.is_some_and(|o| o.get(id) == Some(&None))).collect();
                    if !ids.is_empty() {
                        self.edit(|p| p.set_override(&key, &ids, None));
                    }
                }
                for id in &self.selection {
                    self.hidden.remove(id);
                    self.revealed.remove(id);
                }
            }
            Action::ToggleTags => self.edit(|p| p.tags = !p.tags),
            Action::ExportIfc => {
                if let Some(path) = rfd::FileDialog::new().add_filter("IFC", &["ifc"]).set_file_name("model.ifc").save_file() {
                    self.message = match std::fs::write(&path, ifc::export(&self.project)) {
                        Ok(()) => tr("Exported", "내보냈습니다").into(),
                        Err(e) => e.to_string(),
                    };
                }
            }
            Action::IfcMapping => {
                if let Some(path) = rfd::FileDialog::new().add_filter("Text", &["txt"]).pick_file() {
                    let read = std::fs::read(&path).map_err(|e| e.to_string()).and_then(|bytes| {
                        let source = String::from_utf8_lossy(&bytes).into_owned();
                        ifc::parse_mapping(&source).map(|m| (source, m.len()))
                    });
                    match read {
                        Ok((source, count)) => {
                            self.edit(|p| p.ifc_mapping = source);
                            self.message = trf!("IFC property sets: {count}", "IFC 속성 세트 {count}개");
                        }
                        Err(e) => self.message = e,
                    }
                }
            }
            Action::ClearIfcMapping => {
                if !self.project.ifc_mapping.is_empty() {
                    self.edit(|p| p.ifc_mapping.clear());
                    self.message = tr("IFC property mapping cleared", "IFC 속성 매핑을 해제했습니다").into();
                }
            }
            Action::ImportIfc => self.append_model(),
            Action::Render => {
                self.open_view(ViewId::ThreeD);
                self.render.get_or_insert_with(render::Window::new);
            }
            Action::Options => self.options_open = true,
            Action::Group => {
                let ids = self.selection.clone();
                if self.edit(|p| p.group(&ids)) {
                    self.selection = self.project.expand(&ids);
                    self.message = tr("Grouped", "그룹으로 묶었습니다").into();
                } else {
                    self.message = tr("Select two or more elements", "요소를 두 개 이상 선택하십시오").into();
                }
            }
            Action::Ungroup => {
                let ids = self.selection.clone();
                self.edit(|p| p.ungroup(&ids));
            }
            Action::Pin | Action::Unpin => {
                let (ids, pin) = (self.selection.clone(), matches!(action, Action::Pin));
                self.edit(|p| {
                    for id in ids {
                        if pin {
                            p.pinned.insert(id);
                        } else {
                            p.pinned.remove(&id);
                        }
                    }
                });
            }
            Action::Copy => {
                if !self.selection.is_empty() {
                    self.clipboard = Some((self.project.clone(), self.selection.clone()));
                    self.message = tr("Copied. Ctrl+V to paste", "복사했습니다. Ctrl+V로 붙여넣습니다").into();
                }
            }
            Action::PasteStart => {
                if self.clipboard.is_some() {
                    self.set_tool(Tool::Paste);
                }
            }
            Action::PasteLevel(level) => {
                if let Some((source, ids)) = self.clipboard.clone() {
                    self.selection = self.edit(|p| p.paste(&source, &ids, DVec2::ZERO, Some(level)));
                    self.open_view(ViewId::Plan(level, 0));
                }
            }
            Action::Delete => {
                let ids = std::mem::take(&mut self.selection);
                self.edit(|p| p.delete(&ids));
                self.drop_missing_views();
            }
            Action::SetTool(t) => self.set_tool(t),
            Action::AddLevel => {
                let top = self.project.levels.iter().map(|l| l.elevation).fold(0.0, f64::max);
                let name = format!("Level {}", self.project.levels.len() + 1);
                let id = self.edit(|p| p.add_level(&name, top + 3000.0));
                self.open_view(ViewId::Plan(id, 0));
            }
            Action::Fit => {
                self.remember_zoom();
                self.need_fit = true;
            }
            Action::ZoomOut => self.zoom_out(),
            Action::ZoomPrevious => self.zoom_previous(),
            Action::HideCategory => self.hide_category(false),
            Action::IsolateCategory => self.hide_category(true),
            Action::HideCategoryInView => self.hide_category_in_view(),
            Action::ZoomRegion => {
                if matches!(self.view, ViewId::Plan(..)) {
                    self.set_tool(Tool::Select);
                    self.zoom_region = true;
                    self.message = tr("Drag a region to zoom into", "확대할 영역을 끌어 지정하십시오").into();
                }
            }
            Action::SelectionBox => self.selection_box(),
            Action::ViewStyle(style) => {
                // 평면은 표시 스타일이 하나뿐이다.
                if let Some(key) = self.view_key().filter(|_| !matches!(self.view, ViewId::Plan(..))) {
                    let mut view = self.project.view_settings.get(&key).copied().unwrap_or_default();
                    view.style = style;
                    self.edit(|p| p.view_settings.insert(key, view));
                }
            }
            // 방향키: 100mm씩, Shift는 1000mm씩
            Action::Nudge(x, y, big) => {
                if self.tool == Tool::Select && matches!(self.view, ViewId::Plan(..) | ViewId::ThreeD) && !self.selection.is_empty() {
                    let (x, y) = (f64::from(x), f64::from(y));
                    let direction = if self.view == ViewId::ThreeD { feel::screen_axis(x, y, self.cam3.yaw) } else { DVec2::new(x, y) };
                    let offset = direction * if big { 1000.0 } else { 100.0 };
                    let ids = self.selection.clone();
                    self.move_by(&ids, offset, false);
                }
            }
            Action::OpenView(v) => self.open_view(v),
            Action::SelectPrevious => {
                if !self.previous.is_empty() {
                    std::mem::swap(&mut self.selection, &mut self.previous);
                }
            }
            Action::Finish => {
                // 레빗처럼 선택 상태에서 Enter는 마지막 명령을 반복한다.
                match self.last_tool.filter(|_| self.tool == Tool::Select && self.points.is_empty()) {
                    Some(tool) => self.set_tool(tool),
                    None => self.finish_sketch(),
                }
            }
            Action::SelectAll => self.select_instances(),
            Action::CreateSimilar => self.create_similar(),
            Action::Visibility => self.visibility_open = true,
            Action::Clash => self.clash_open = true,
            Action::Coordinates => self.coordinates_open = true,
            Action::Purge => {
                let removed = self.edit(|p| p.purge_unused());
                self.message = trf!("Purged {removed} unused types", "사용하지 않는 유형 {removed}개를 제거했습니다");
            }
            Action::EditInstanceFamily => self.edit_instance_family(),
            Action::EditFamily => {
                self.editor.get_or_insert_with(|| Editor::new(FamilyCategory::Component));
                self.in_editor = true;
            }
            Action::LoadFamily => {
                if let Some(path) = rfd::FileDialog::new().add_filter(tr("Giteul Family", "기틀 패밀리"), &["gfa"]).pick_file() {
                    match Family::load(&path) {
                        Ok(f) => self.load_family(&f),
                        Err(e) => self.message = trf!("Open failed: {e}", "열기 실패: {e}"),
                    }
                }
            }
            Action::MakeTerrain => {
                let terrain = Terrain::landform(self.seed, self.amplitude, self.landform);
                self.edit(|p| p.terrain = Some(terrain));
                self.tool = Tool::Sculpt;
                self.selection.clear();
                self.open_view(ViewId::ThreeD);
                self.cam3.target = glam::DVec3::ZERO;
                self.cam3.distance = 120_000.0;
            }
            Action::Cancel if self.zoom_region => {
                self.zoom_region = false;
                self.message.clear();
            }
            Action::Cancel => {
                if self.points.is_empty() && self.part.is_some() {
                    // 하위 구성요소 선택을 풀고 상위 객체를 고른 상태로 돌아간다.
                    self.part = None;
                    self.part_more.clear();
                } else if self.points.is_empty() {
                    self.tool = Tool::Select;
                    self.selection.clear();
                } else {
                    self.points.clear();
                    self.arc_end = None;
                }
                self.typed.clear();
                self.dim_edit = None;
                self.message.clear();
            }
        }
    }

    /// 없어진 레벨·단면의 뷰 탭을 닫는다.
    fn drop_missing_views(&mut self) {
        let project = &self.project;
        self.tabs.retain(|v| match v {
            ViewId::Plan(l, v) => project.level(*l).is_some() && (*v == 0 || project.plan_views.iter().any(|p| p.id == *v)),
            ViewId::Section(id) => project.sections.iter().any(|s| s.id == *id),
            ViewId::Sheet(id) => project.sheets.iter().any(|s| s.id == *id),
            _ => true,
        });
        if !self.tabs.contains(&self.view) {
            self.open_view(ViewId::ThreeD);
        }
    }

    /// 패밀리를 로드하고 바로 배치할 수 있게 해당 도구를 선택한다.
    fn load_family(&mut self, f: &Family) {
        let before: Vec<u64> = self.project.elements.iter().map(|e| e.type_id).collect();
        match self.edit(|p| p.load_family(f)) {
            Ok(type_id) => {
                let switched = self.project.elements.iter().zip(&before).filter(|(e, old)| e.type_id != **old).count();
                let Some(category) = self.project.ty(type_id).map(|t| t.category) else { return };
                self.chosen[category as usize] = type_id;
                self.set_tool(match category {
                    Category::Door => Tool::Door,
                    Category::Window => Tool::Window,
                    _ => Tool::Component,
                });
                self.message = trf!("'{}' loaded", "'{}' 로드됨", f.name);
                if switched > 0 {
                    self.message += &trf!(
                        ". {switched} elements used a removed type and now use the first type",
                        ". 없어진 유형을 쓰던 객체 {switched}개를 첫 번째 유형으로 바꿨습니다"
                    );
                }
            }
            Err(e) => self.message = e,
        }
    }

    /// 난간과 꺾인 계단처럼 열린 경로를 확정한다.
    fn finish_path(&mut self, level: u64) {
        if self.points.len() < 2 {
            self.message = tr("Click at least two points", "두 점 이상 클릭하십시오").into();
            return;
        }
        let points = std::mem::take(&mut self.points);
        let type_id = self.chosen[self.tool.category().unwrap() as usize];
        let kind = if self.tool == Tool::Railing {
            Kind::Railing { level, offset: 0.0, points }
        } else {
            Kind::Stair { level, offset: 0.0, start: points[0], end: points[1], turns: points[2..].to_vec() }
        };
        self.edit(|p| p.add(type_id, kind));
    }

    fn finish_sketch(&mut self) {
        let ViewId::Plan(level, _) = self.view else { return };
        if self.tool == Tool::Railing || (self.tool == Tool::Stair && self.turned_stair) {
            self.finish_path(level);
            return;
        }
        if !matches!(self.tool, Tool::Floor | Tool::Ceiling | Tool::Roof | Tool::Pad | Tool::FilledRegion | Tool::Cloud) {
            return;
        }
        if let Err(e) = validate_boundary(&self.points) {
            self.message = e;
            return;
        }
        let points = std::mem::take(&mut self.points);
        let tool = self.tool;
        if matches!(tool, Tool::FilledRegion | Tool::Cloud) {
            let id = self.edit(|p| {
                let id = p.take_id();
                p.regions.push(model::Region { id, level, points, cloud: tool == Tool::Cloud });
                id
            });
            self.tool = Tool::Select;
            self.selection = vec![id];
            return;
        }
        let type_id = self.chosen[tool.category().unwrap() as usize];
        let kind = match tool {
            Tool::Floor => Kind::Floor { level, offset: 0.0, points },
            // 천장은 유형만 다른 바닥이다. 윗면 높이 2600.
            Tool::Ceiling => Kind::Floor { level, offset: 2600.0, points },
            Tool::Pad => Kind::Pad { level, offset: 0.0, points },
            _ => Kind::Roof { level, offset: 0.0, points, slope: 0.0, gables: vec![] },
        };
        let id = self.edit(|p| p.add(type_id, kind));
        self.tool = Tool::Select;
        self.selection = vec![id];
    }

    fn add_wall(&mut self, level: u64, curve: Curve) {
        let type_id = self.chosen[Category::Wall as usize];
        let elevation = self.project.level(level).map_or(0.0, |l| l.elevation);
        let above = self.project.levels.iter().find(|l| l.elevation > elevation + 1.0).map(|l| l.id);
        let top = match (self.wall_height, above) {
            (None, Some(l)) => WallTop::Level { level: l, offset: 0.0 },
            (h, _) => WallTop::Unconnected(h.unwrap_or(3000.0)),
        };
        let location = self.location;
        self.edit(|pr| {
            pr.add(type_id, Kind::Wall { a: curve.a, b: curve.b, location, base: level, base_offset: 0.0, top, bulge: curve.bulge })
        });
    }

    /// 평면에서 점 하나를 확정했을 때
    fn click_point(&mut self, level: u64, p: DVec2) {
        self.typed.clear();
        let last = self.points.last().copied();
        if self.part.is_some() && self.click_part_tool(p) {
            return;
        }
        match self.tool {
            Tool::Wall => match self.draw {
                DrawMode::Line => {
                    if let Some(a) = last {
                        if a.distance(p) < 10.0 {
                            return;
                        }
                        self.add_wall(level, Curve { a, b: p, bulge: 0.0 });
                        // 시작점으로 돌아오면 연속 그리기를 끝낸다.
                        if self.points.first().is_some_and(|f| f.distance(p) < 1.0) {
                            self.points.clear();
                            return;
                        }
                    }
                    self.points.push(p);
                }
                DrawMode::Arc => match (last, self.arc_end) {
                    (None, _) => self.points.push(p),
                    (Some(a), None) => {
                        if a.distance(p) >= 10.0 {
                            self.arc_end = Some(p);
                        }
                    }
                    (Some(a), Some(end)) => {
                        self.add_wall(level, Curve::through(a, end, p));
                        self.arc_end = None;
                        self.points = vec![end];
                    }
                },
                DrawMode::Circle => match last {
                    None => self.points.push(p),
                    Some(c) => {
                        let r = c.distance(p);
                        if r >= 100.0 {
                            let d = DVec2::new(r, 0.0);
                            self.add_wall(level, Curve { a: c - d, b: c + d, bulge: 1.0 });
                            self.add_wall(level, Curve { a: c + d, b: c - d, bulge: 1.0 });
                            self.points.clear();
                        }
                    }
                },
            },
            Tool::FilledRegion | Tool::Cloud => {
                if self.points.len() >= 3 && self.points[0].distance(p) < 1.0 {
                    self.finish_sketch();
                } else if last.is_none_or(|a| a.distance(p) >= 10.0) {
                    self.points.push(p);
                }
            }
            Tool::Floor | Tool::Ceiling | Tool::Roof | Tool::Pad => match self.draw {
                DrawMode::Line => {
                    if self.points.len() >= 3 && self.points[0].distance(p) < 1.0 {
                        self.finish_sketch();
                    } else if last.is_none_or(|a| a.distance(p) >= 10.0) {
                        self.points.push(p);
                    }
                }
                DrawMode::Arc => match (last, self.arc_end) {
                    (None, _) => self.points.push(p),
                    (Some(a), None) => {
                        if a.distance(p) >= 10.0 {
                            self.arc_end = Some(p);
                        }
                    }
                    (Some(a), Some(end)) => {
                        self.arc_end = None;
                        let mut arc = Curve::through(a, end, p).points();
                        arc.remove(0);
                        let closed = end.distance(self.points[0]) < 1.0;
                        if closed {
                            arc.pop();
                        }
                        self.points.extend(arc);
                        if closed {
                            self.finish_sketch();
                        }
                    }
                },
                DrawMode::Circle => match last {
                    None => self.points.push(p),
                    Some(c) => {
                        if c.distance(p) >= 100.0 {
                            self.points = curve::circle(c, c.distance(p));
                            self.finish_sketch();
                        }
                    }
                },
            },
            Tool::Column => {
                let type_id = self.chosen[Category::Column as usize];
                let angle = self.angle;
                self.edit(|pr| pr.add(type_id, Kind::Column { level, offset: 0.0, position: p, angle }));
            }
            Tool::Railing => {
                if last.is_none_or(|a| a.distance(p) >= 100.0) {
                    self.points.push(p);
                }
            }
            Tool::Stair if self.turned_stair => {
                if last.is_none_or(|a| a.distance(p) >= 100.0) {
                    self.points.push(p);
                }
            }
            Tool::Stair => {
                if let Some(a) = last {
                    if a.distance(p) >= 100.0 {
                        let type_id = self.chosen[Category::Stair as usize];
                        self.edit(|pr| pr.add(type_id, Kind::Stair { level, offset: 0.0, start: a, end: p, turns: vec![] }));
                        self.points.clear();
                    }
                } else {
                    self.points.push(p);
                }
            }
            Tool::Beam => match last {
                Some(a) if a.distance(p) >= 100.0 => {
                    let type_id = self.chosen[Category::Beam as usize];
                    // 윗면은 바로 위 레벨
                    let offset = self.project.rise(level);
                    self.edit(|pr| pr.add(type_id, Kind::Beam { level, offset, a, b: p }));
                    self.points = vec![p];
                }
                Some(_) => {}
                None => self.points = vec![p],
            },
            Tool::Component => {
                let type_id = self.chosen[Category::Component as usize];
                let angle = self.angle;
                let light = self.project.ty(type_id).filter(|t| t.source == 0 && t.family == model::LIGHT).map(|t| t.thickness);
                let offset = light.map_or(0.0, |h| self.project.light_offset(level, p, h));
                let kind = self.project.type_host(type_id);
                if kind.needs_element() {
                    let placed = self.edit(|pr| {
                        let mut trial = pr.clone();
                        let id = trial.add(type_id, Kind::Component { level, offset, position: p, angle });
                        let host = trial.find_host(id, level, p)?;
                        trial.attach_host(id, host).ok()?;
                        *pr = trial;
                        Some(id)
                    });
                    if placed.is_none() {
                        self.message = trf!("{}: click on a suitable host", "{}: 맞는 호스트 위를 클릭하십시오", kind.label());
                    }
                } else {
                    self.edit(|pr| pr.add(type_id, Kind::Component { level, offset, position: p, angle }));
                }
            }
            Tool::Grid => {
                if let Some(a) = last {
                    if a.distance(p) >= 10.0 {
                        self.edit(|pr| pr.add_grid(a, p));
                        self.points.clear();
                        self.arc_end = None;
                    }
                } else {
                    self.points.push(p);
                }
            }
            Tool::Section => {
                if let Some(a) = last {
                    if a.distance(p) >= 500.0 {
                        let id = self.edit(|pr| pr.add_section(a, p));
                        self.set_tool(Tool::Select);
                        self.selection = vec![id];
                    }
                } else {
                    self.points.push(p);
                }
            }
            Tool::Dimension => match self.points.len() {
                // 치수선을 놓은 뒤에는 다음 점을 클릭할 때마다 같은 줄에 치수를 잇는다.
                1 if self.chain.is_some() => {
                    let (a, place) = (self.points[0], self.chain.unwrap_or(p));
                    let axis = self
                        .project
                        .dimensions
                        .last()
                        .map_or(p - a, |d| {
                            let (x, y) = d.line();
                            y - x
                        })
                        .normalize_or(DVec2::X);
                    // 앞 치수와 같은 방향의 길이를 잰다.
                    let b = a + axis * (p - a).dot(axis);
                    if a.distance(b) >= 1.0 {
                        self.edit(|pr| {
                            let id = pr.take_id();
                            let anchors = [pr.anchor_at(a), pr.anchor_at(p).filter(|_| p.distance(b) < 1.0)];
                            pr.dimensions.push(Dimension { id, level, a, b, place, anchors, kind: 0, vertex: DVec2::ZERO });
                        });
                        self.points = vec![b];
                    }
                }
                0 => {
                    self.chain = None;
                    self.points.push(p);
                }
                1 => {
                    if self.points[0].distance(p) >= 1.0 {
                        self.points.push(p);
                    }
                }
                _ => {
                    let (a, b) = (self.points[0], self.points[1]);
                    self.edit(|pr| {
                        let id = pr.take_id();
                        let anchors = [pr.anchor_at(a), pr.anchor_at(b)];
                        pr.dimensions.push(Dimension { id, level, a, b, place: p, anchors, kind: 0, vertex: DVec2::ZERO });
                    });
                    self.chain = Some(p);
                    self.points = vec![b];
                }
            },
            Tool::Room => {
                if annotate::room_boundary(&self.project, level, p).is_some() {
                    self.edit(|pr| pr.add_room(level, p));
                } else {
                    self.message = tr("Click inside an area enclosed by walls", "벽으로 닫힌 영역 안을 클릭하십시오").into();
                }
            }
            Tool::Split | Tool::Offset => {
                let Some(id) = self.wall_at(level, p) else {
                    self.message = tr("Click a wall", "벽을 클릭하십시오").into();
                    return;
                };
                let (tool, distance) = (self.tool, self.offset_distance);
                let done = self.edit(|pr| if tool == Tool::Split { pr.split_wall(id, p) } else { pr.offset_wall(id, distance, p) });
                self.message = done.err().unwrap_or_default();
            }
            Tool::Opening => {
                if let Some(a) = last {
                    let shaft = self.shaft;
                    let done = self.edit(|pr| {
                        if shaft {
                            pr.add_shaft(a, p).map(|n| trf!("Cut {n} floor(s) and ceiling(s)", "바닥·천장 {n}개를 뚫었습니다"))
                        } else {
                            pr.add_hole(level, a, p).map(|_| String::new())
                        }
                    });
                    self.message = done.unwrap_or_else(|e| e);
                    self.points.clear();
                } else {
                    self.points.push(p);
                }
            }
            Tool::DetailLine | Tool::RefPlane => match last {
                Some(a) if a.distance(p) >= 10.0 => {
                    let reference = self.tool == Tool::RefPlane;
                    self.edit(|pr| pr.add_line(level, a, p, reference));
                    // 상세선은 이어 그리고, 참조 평면은 한 번에 끝낸다.
                    self.points = if reference { vec![] } else { vec![p] };
                }
                Some(_) => {}
                None => self.points = vec![p],
            },
            Tool::RadiusDim => {
                let curve = self.centerline_at(level, p, 150.0).filter(|c| c.is_arc());
                match curve {
                    Some(c) => {
                        let (center, on) = (c.center(), c.point(c.project(p).0));
                        self.edit(|pr| {
                            let id = pr.take_id();
                            pr.dimensions.push(Dimension {
                                id,
                                level,
                                a: center,
                                b: on,
                                place: on,
                                anchors: [None; 2],
                                kind: 1,
                                vertex: DVec2::ZERO,
                            });
                        });
                    }
                    None => self.message = tr("Click a curved wall", "곡선 벽을 클릭하십시오").into(),
                }
            }
            Tool::AngleDim => {
                if self.points.len() < 2 {
                    match self.centerline_at(level, p, 150.0).filter(|c| !c.is_arc()) {
                        Some(_) => self.points.push(p),
                        None => self.message = tr("Click a straight wall", "직선 벽을 클릭하십시오").into(),
                    }
                } else {
                    let (q, r) = (self.points[0], self.points[1]);
                    let line = |at: DVec2| self.centerline_at(level, at, 150.0).map(|c| (c.a, c.b));
                    let found = line(q).zip(line(r));
                    let done = found.is_some_and(|(x, y)| {
                        Dimension::angle(0, level, x, y, q, r, p).is_some_and(|mut d| {
                            self.edit(|pr| {
                                d.id = pr.take_id();
                                pr.dimensions.push(d);
                            });
                            true
                        })
                    });
                    if !done {
                        self.message = tr("The walls are parallel", "두 벽이 평행합니다").into();
                    }
                    self.points.clear();
                }
            }
            Tool::Spot => {
                self.edit(|pr| pr.add_spot(level, p));
            }
            Tool::Text => {
                let id = self.edit(|pr| pr.add_note(level, p));
                self.tool = Tool::Select;
                self.selection = vec![id];
            }
            Tool::Measure => {
                self.points.push(p);
                if self.points.len() > 1 {
                    let total: f64 = self.points.windows(2).map(|w| w[0].distance(w[1])).sum();
                    let segment = self.points[self.points.len() - 2].distance(p);
                    // 시작점으로 돌아오면 면적을 알려 준다.
                    if self.points.len() > 3 && self.points[0].distance(p) < 1.0 {
                        let area = polygon_area(&self.points[..self.points.len() - 1]).abs() / 1e6;
                        self.message = trf!("Perimeter {total:.0} mm, area {area:.2} m²", "둘레 {total:.0} mm, 면적 {area:.2} m²");
                        self.points.clear();
                    } else {
                        self.message = trf!("Segment {segment:.0} mm, total {total:.0} mm", "구간 {segment:.0} mm, 합계 {total:.0} mm");
                    }
                }
            }
            Tool::Paste => {
                if let Some((source, ids)) = self.clipboard.clone() {
                    let offset = p - source.group_center(&ids);
                    self.selection = self.edit(|pr| pr.paste(&source, &ids, offset, Some(level)));
                }
                self.tool = Tool::Select;
            }
            Tool::Align => match last {
                None => match self.project.reference_line(level, p, 250.0) {
                    Some(_) => {
                        self.points = vec![p];
                        self.message.clear();
                    }
                    None => self.message = tr("No reference line here", "기준선이 없습니다").into(),
                },
                Some(first) => {
                    let (Some(reference), Some(id)) = (self.project.reference_line(level, first, 250.0), self.wall_at(level, p)) else {
                        self.message = tr("Click a wall", "벽을 클릭하십시오").into();
                        return;
                    };
                    self.message = self.edit(|pr| pr.align_wall(id, p, reference)).err().unwrap_or_default();
                    self.points.clear();
                }
            },
            Tool::Match => {
                let Some(id) = self.hit(level, p, 250.0) else { return };
                // 원본은 첫 클릭 위치로 다시 찾는다.
                match last.and_then(|first| self.hit(level, first, 250.0)) {
                    Some(source) => self.message = self.edit(|pr| pr.match_type(source, id)).err().unwrap_or_default(),
                    None => self.points = vec![p],
                }
            }
            Tool::Extend => {
                let Some(id) = self.wall_at(level, p) else {
                    self.message = tr("Click a wall", "벽을 클릭하십시오").into();
                    return;
                };
                match last.and_then(|a| self.wall_at(level, a)) {
                    Some(boundary) => {
                        let mut next = self.project.clone();
                        match next.extend_to(boundary, id, p) {
                            Ok(()) => {
                                self.edit(|pr| *pr = next);
                                self.message.clear();
                            }
                            Err(e) => self.message = e,
                        }
                    }
                    None => self.points = vec![p],
                }
            }
            Tool::Trim => {
                let Some(id) = self.wall_at(level, p) else {
                    self.message = tr("Click a wall", "벽을 클릭하십시오").into();
                    return;
                };
                match last.and_then(|a| self.wall_at(level, a).map(|first| (first, a))) {
                    Some((first, a)) => {
                        // 실패하면 아무것도 바꾸지 않는다.
                        let mut next = self.project.clone();
                        match next.trim_corner(first, a, id, p) {
                            Ok(()) => {
                                self.edit(|pr| *pr = next);
                                self.message.clear();
                            }
                            Err(e) => self.message = e,
                        }
                        self.points.clear();
                    }
                    None => self.points = vec![p],
                }
            }
            Tool::Array => {
                if let Some(a) = last {
                    let (ids, step, count) = (self.selection.clone(), p - a, self.array_count);
                    if step.length() >= 10.0 {
                        self.edit(|pr| {
                            for k in 1..count {
                                let new = pr.duplicate(&ids);
                                pr.transform(&new, |q| q + step * k as f64);
                            }
                        });
                        self.set_tool(Tool::Select);
                    }
                } else {
                    self.points.push(p);
                }
            }
            Tool::Move | Tool::Copy => {
                if let Some(a) = last {
                    let d = p - a;
                    let ids = self.selection.clone();
                    if self.tool == Tool::Copy {
                        let new = self.edit(|pr| {
                            let new = pr.duplicate(&ids);
                            pr.transform(&new, |q| q + d);
                            new
                        });
                        // 연속 복사는 원본과 기준점을 유지한다.
                        if !self.copy_multiple {
                            self.selection = new;
                            self.set_tool(Tool::Select);
                        }
                        self.typed.clear();
                    } else {
                        self.edit(|pr| pr.move_joined(&ids, d));
                        self.set_tool(Tool::Select);
                    }
                } else {
                    self.points.push(p);
                }
            }
            Tool::Rotate => {
                // 1) 회전 중심 2) 기준 방향 3) 목표 방향
                if self.points.len() == 2 {
                    let (c, r) = (self.points[0], self.points[1]);
                    let angle = DVec2::from_angle((r - c).angle_to(p - c));
                    let ids = self.selection.clone();
                    self.edit(|pr| pr.transform(&ids, |q| c + angle.rotate(q - c)));
                    self.set_tool(Tool::Select);
                } else if last.is_none_or(|a| a.distance(p) >= 10.0) {
                    self.points.push(p);
                }
            }
            Tool::Mirror => {
                if let Some(a) = last {
                    if a.distance(p) >= 10.0 {
                        let n = (p - a).normalize();
                        let ids = self.selection.clone();
                        self.selection = self.edit(|pr| {
                            let new = pr.duplicate(&ids);
                            pr.transform(&new, |q| a + n * (q - a).dot(n) * 2.0 - (q - a));
                            new
                        });
                        self.set_tool(Tool::Select);
                    }
                } else {
                    self.points.push(p);
                }
            }
            _ => {}
        }
    }

    /// 끝점, 중간점, 직교, 격자 순으로 스냅한다.
    fn snap(&self, level: u64, raw: DVec2, scale: f64, shift: bool) -> (DVec2, &'static str) {
        let tol = 10.0 / scale;
        let mut ends = Vec::new();
        let mut mids = Vec::new();
        for e in &self.project.elements {
            match &e.kind {
                Kind::Wall { a, b, base, bulge, .. } if *base == level => {
                    let c = Curve { a: *a, b: *b, bulge: *bulge };
                    ends.extend([*a, *b]);
                    mids.push(c.point(c.length() / 2.0));
                }
                Kind::Floor { level: l, points, .. } | Kind::Roof { level: l, points, .. } | Kind::Pad { level: l, points, .. }
                    if *l == level =>
                {
                    ends.extend(points.iter().copied())
                }
                Kind::Component { level: l, position, .. } | Kind::Column { level: l, position, .. } if *l == level => ends.push(*position),
                Kind::Beam { level: l, a, b, .. } if *l == level => ends.extend([*a, *b]),
                Kind::Stair { level: l, start, .. } if *l == level => ends.push(*start),
                Kind::Railing { level: l, points, .. } if *l == level => ends.extend(points.iter().copied()),
                _ => {}
            }
        }
        for g in &self.project.grids {
            ends.extend([g.a, g.b]);
        }
        for l in self.project.lines.iter().filter(|l| l.visible_on(level)) {
            ends.extend([l.a, l.b]);
        }
        for (i, g) in self.project.grids.iter().enumerate() {
            for h in &self.project.grids[i + 1..] {
                let (r, s) = (g.b - g.a, h.b - h.a);
                let den = r.perp_dot(s);
                if den.abs() > 1e-6 {
                    ends.push(g.a + r * ((h.a - g.a).perp_dot(s) / den));
                }
            }
        }
        ends.extend(self.project.underlays.iter().filter(|u| u.level == level).flat_map(|u| u.lines.iter().flatten().copied()));
        ends.extend(self.points.iter().copied());
        if !self.settings.snap_end {
            ends.clear();
        }
        if !self.settings.snap_mid {
            mids.clear();
        }
        for (list, name) in [(ends, tr("Endpoint", "끝점")), (mids, tr("Midpoint", "중간점"))] {
            if let Some(p) = list.into_iter().filter(|p| p.distance(raw) < tol).min_by(|a, b| a.distance(raw).total_cmp(&b.distance(raw))) {
                return (p, name);
            }
        }
        let step = if !self.settings.snap_grid {
            1.0
        } else if scale > 0.5 {
            10.0
        } else if scale > 0.03 {
            100.0
        } else {
            500.0
        };
        if let Some(&from) = self.points.last().filter(|_| self.settings.snap_ortho || shift) {
            let d = raw - from;
            let quarter = std::f64::consts::FRAC_PI_4;
            let angle = (d.y.atan2(d.x) / quarter).round() * quarter;
            let dir = DVec2::new(angle.cos(), angle.sin());
            if shift || d.angle_to(dir).abs() < 4f64.to_radians() {
                let length = (d.dot(dir) / step).round() * step;
                // 45도가 아니면 좌표에 소수점이 남지 않도록 정리한다.
                let p = from + dir * length;
                return (DVec2::new((p.x * 1000.0).round() / 1000.0, (p.y * 1000.0).round() / 1000.0), tr("Ortho", "직교"));
            }
        }
        ((raw / step).round() * step, "")
    }

    /// 평면 뷰에서 클릭한 위치의 객체
    /// p 가까이에 있는 벽의 중심선
    fn centerline_at(&self, level: u64, p: DVec2, tol: f64) -> Option<curve::Curve> {
        let elevation = self.project.level(level)?.elevation;
        self.project
            .elements
            .iter()
            .filter_map(|e| match e.kind {
                Kind::Wall { a, b, bulge, .. } if !self.hidden.contains(&e.id) && self.visible_wall(e.id, elevation) => {
                    let c = curve::Curve { a, b, bulge };
                    let distance = c.project(p).1;
                    (distance <= self.project.wall_shape(e.id)?.half + tol).then_some((c, distance))
                }
                _ => None,
            })
            .min_by(|x, y| x.1.total_cmp(&y.1))
            .map(|x| x.0)
    }

    fn hit(&self, level: u64, p: DVec2, tol: f64) -> Option<u64> {
        let elevation = self.project.level(level)?.elevation;
        // 문·창 -> 벽 -> 그리드 -> 지붕·바닥 순
        for e in &self.project.elements {
            if let Some(Kind::Opening { host, along, .. }) = Some(&e.kind).filter(|_| !self.hidden.contains(&e.id)).cloned() {
                if self.visible_wall(host, elevation) {
                    let (Some(s), Some(t)) = (self.project.wall_shape(host), self.project.ty(e.type_id)) else { continue };
                    let (at, distance) = s.curve.project(p);
                    if (at - along).abs() <= t.width / 2.0 && distance <= s.half + tol {
                        return Some(e.id);
                    }
                }
            }
        }
        let mut prisms = self.project.view_prisms();
        prisms.retain(|s| !self.hidden.contains(&s.owner));
        for e in &self.project.elements {
            if matches!(e.kind, Kind::Component { level: l, .. } | Kind::Column { level: l, .. } | Kind::Stair { level: l, .. } | Kind::Railing { level: l, .. } | Kind::Beam { level: l, .. } if l == level)
                && prisms.iter().any(|s| s.owner == e.id && point_in_polygon(p, &s.poly))
            {
                return Some(e.id);
            }
        }
        for e in &self.project.elements {
            if matches!(e.kind, Kind::Wall { .. }) && self.visible_wall(e.id, elevation) {
                if let Some(s) = self.project.wall_shape(e.id) {
                    if point_in_polygon(p, &s.footprint()) || s.curve.project(p).1 < tol {
                        return Some(e.id);
                    }
                }
            }
        }
        if let Some(g) = self.project.grids.iter().find(|g| !self.hidden.contains(&g.id) && segment_distance(p, g.a, g.b) < tol) {
            return Some(g.id);
        }
        if let Some(d) = self.project.dimensions.iter().find(|d| {
            !self.hidden.contains(&d.id) && d.level == level && d.segments().iter().any(|[a, b]| segment_distance(p, *a, *b) < tol)
        }) {
            return Some(d.id);
        }
        if let Some(s) =
            self.project.spots.iter().find(|s| !self.hidden.contains(&s.id) && s.level == level && s.position.distance(p) < tol * 3.0)
        {
            return Some(s.id);
        }
        if let Some(l) =
            self.project.lines.iter().find(|l| !self.hidden.contains(&l.id) && l.visible_on(level) && segment_distance(p, l.a, l.b) < tol)
        {
            return Some(l.id);
        }
        if let Some(r) = self.project.regions.iter().find(|r| {
            !self.hidden.contains(&r.id)
                && r.level == level
                && r.points.iter().enumerate().any(|(i, a)| segment_distance(p, *a, r.points[(i + 1) % r.points.len()]) < tol * 2.0)
        }) {
            return Some(r.id);
        }
        if let Some(n) = self.project.notes.iter().find(|n| {
            !self.hidden.contains(&n.id)
                && n.level == level
                && (p.x - n.position.x).abs() <= n.height * n.text.chars().count() as f64 * 0.35 + tol
                && (p.y - n.position.y).abs() <= n.height * 0.7 + tol
        }) {
            return Some(n.id);
        }
        if let Some(r) = self.project.rooms.iter().find(|r| {
            !self.hidden.contains(&r.id) && r.level == level && (r.position.distance(p) < tol * 5.0 || r.tag_at().distance(p) < tol * 5.0)
        }) {
            return Some(r.id);
        }
        if let Some(x) = self.project.sections.iter().find(|x| !self.hidden.contains(&x.id) && segment_distance(p, x.a, x.b) < tol) {
            return Some(x.id);
        }
        if let Some(h) = self.project.holes.iter().find(|h| {
            let c = [h.min, DVec2::new(h.max.x, h.min.y), h.max, DVec2::new(h.min.x, h.max.y)];
            self.project.element(h.floor).is_some_and(|e| matches!(e.kind, Kind::Floor { level: l, .. } if l == level))
                && (0..4).any(|i| segment_distance(p, c[i], c[(i + 1) % 4]) < tol)
        }) {
            return Some(h.id);
        }
        for e in self.project.elements.iter().rev().filter(|e| !self.hidden.contains(&e.id)) {
            match &e.kind {
                Kind::Floor { level: l, points, .. } | Kind::Pad { level: l, points, .. }
                    if *l == level && self.project.category_of(e) != Category::Ceiling && point_in_polygon(p, points) =>
                {
                    return Some(e.id);
                }
                Kind::Floor { level: l, points, .. } | Kind::Roof { level: l, points, .. }
                    if *l == level
                        && self.project.category_of(e) == Category::Ceiling
                        && (0..points.len()).any(|i| segment_distance(p, points[i], points[(i + 1) % points.len()]) < tol) =>
                {
                    return Some(e.id);
                }
                Kind::Roof { level: l, points, .. } if *l == level => {
                    if (0..points.len()).any(|i| segment_distance(p, points[i], points[(i + 1) % points.len()]) < tol) {
                        return Some(e.id);
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// 점에서 가장 가까운 벽
    fn wall_at(&self, level: u64, p: DVec2) -> Option<u64> {
        let elevation = self.project.level(level)?.elevation;
        self.project
            .elements
            .iter()
            .filter(|e| matches!(e.kind, Kind::Wall { .. }) && self.visible_wall(e.id, elevation))
            .filter_map(|e| self.project.wall_shape(e.id).map(|w| (e.id, w.curve.project(p).1 - w.half)))
            .filter(|x| x.1 < 250.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|x| x.0)
    }

    fn visible_wall(&self, id: u64, elevation: f64) -> bool {
        !self.hidden.contains(&id) && self.project.wall_z(id).is_some_and(|(z0, z1)| z0 <= elevation + self.cut && z1 > elevation + 1.0)
    }

    /// 마우스 위치의 벽에 문·창을 넣을 수 있는 위치 (벽, 거리, 방향)
    fn opening_at(&self, level: u64, p: DVec2, tol: f64) -> Option<(u64, f64, bool)> {
        let elevation = self.project.level(level)?.elevation;
        let type_id = self.chosen[self.tool.category()? as usize];
        let width = self.project.ty(type_id)?.width;
        let (id, s) = self
            .project
            .elements
            .iter()
            .filter(|e| matches!(e.kind, Kind::Wall { .. }) && self.visible_wall(e.id, elevation))
            .filter_map(|e| Some((e.id, self.project.wall_shape(e.id)?)))
            .filter(|(_, s)| s.curve.project(p).1 <= s.half + tol)
            .min_by(|a, b| a.1.curve.project(p).1.total_cmp(&b.1.curve.project(p).1))?;
        let along = (s.curve.project(p).0 / 50.0).round() * 50.0;
        let along = self.project.fit_opening(id, along, width, 0)?;
        Some((id, along, (p - s.point(along)).dot(s.normal(along)) < 0.0))
    }

    // ------------------------------------------------------------ 키보드

    fn keyboard(&mut self, ctx: &egui::Context) -> Vec<Action> {
        let mut actions = Vec::new();
        if ctx.egui_wants_keyboard_input() {
            return actions;
        }
        let events = ctx.input(|i| i.events.clone());
        for event in events {
            match event {
                egui::Event::Copy => {
                    actions.push(Action::Copy);
                    // 붙여넣기 이벤트는 클립보드에 글자가 있어야 온다.
                    ctx.copy_text("giteul".into());
                    continue;
                }
                egui::Event::Paste(_) => {
                    actions.push(Action::PasteStart);
                    continue;
                }
                _ => {}
            }
            let egui::Event::Key { key, physical_key, pressed: true, modifiers, .. } = event else { continue };
            // 한글 입력 상태에서도 단축키가 동작하도록 키 위치를 사용한다.
            let key = physical_key.unwrap_or(key);
            if modifiers.command {
                match key {
                    Key::Z if modifiers.shift => actions.push(Action::Redo),
                    Key::Z => actions.push(Action::Undo),
                    Key::ArrowLeft => actions.push(Action::SelectPrevious),
                    Key::Y => actions.push(Action::Redo),
                    Key::S if modifiers.shift => actions.push(Action::SaveAs),
                    Key::S => actions.push(Action::Save),
                    Key::O => actions.push(Action::Open),
                    Key::N => actions.push(Action::New),
                    _ => {}
                }
                continue;
            }
            // 보행 중에는 WASD와 방향키가 단축키나 객체 이동이 되지 않게 한다.
            if self.walk.active() && self.view == ViewId::ThreeD {
                continue;
            }
            match key {
                Key::Escape => actions.push(Action::Cancel),
                Key::Delete => actions.push(Action::Delete),
                Key::ArrowLeft => actions.push(Action::Nudge(-1, 0, modifiers.shift)),
                Key::ArrowRight => actions.push(Action::Nudge(1, 0, modifiers.shift)),
                Key::ArrowUp => actions.push(Action::Nudge(0, 1, modifiers.shift)),
                Key::ArrowDown => actions.push(Action::Nudge(0, -1, modifiers.shift)),
                Key::Backspace if !self.typed.is_empty() => {
                    self.typed.pop();
                }
                Key::Backspace if !self.points.is_empty() => {
                    self.points.pop();
                }
                Key::Backspace => actions.push(Action::Delete),
                Key::Enter if self.typed.is_empty() => actions.push(Action::Finish),
                Key::Space => {
                    if matches!(self.tool, Tool::Door | Tool::Window) {
                        self.hand = !self.hand;
                    } else if self.tool == Tool::Component {
                        self.angle = (self.angle + std::f64::consts::FRAC_PI_2) % std::f64::consts::TAU;
                    } else {
                        let ids = self.selection.clone();
                        self.edit(|p| ids.into_iter().for_each(|id| p.turn(id)));
                    }
                }
                _ => {
                    let name = key.name();
                    if !self.points.is_empty() && name.len() == 1 && name.chars().all(|c| c.is_ascii_digit()) {
                        self.typed.push_str(name);
                    } else if self.tool == Tool::Rotate && !self.points.is_empty() && self.typed.is_empty() && key == Key::Minus {
                        self.typed.push('-');
                    } else if !self.points.is_empty() && key == Key::Period {
                        self.typed.push('.');
                    } else if name.len() == 1 && name.chars().all(|c| c.is_ascii_alphabetic()) {
                        if self.key_time.elapsed().as_secs_f32() > 1.5 {
                            self.keys.clear();
                        }
                        self.key_time = Instant::now();
                        self.keys.push_str(name);
                        if self.keys.len() >= 2 {
                            let code = std::mem::take(&mut self.keys);
                            actions.extend(match self.settings.command(&code).unwrap_or("") {
                                "WA" => Some(Action::SetTool(Tool::Wall)),
                                "DR" => Some(Action::SetTool(Tool::Door)),
                                "WN" => Some(Action::SetTool(Tool::Window)),
                                "SB" => Some(Action::SetTool(Tool::Floor)),
                                "CG" => Some(Action::SetTool(Tool::Ceiling)),
                                "RF" => Some(Action::SetTool(Tool::Roof)),
                                "BP" => Some(Action::SetTool(Tool::Pad)),
                                "TE" => Some(Action::SetTool(Tool::Sculpt)),
                                "GR" => Some(Action::SetTool(Tool::Grid)),
                                "CM" => Some(Action::SetTool(Tool::Component)),
                                "CL" => Some(Action::SetTool(Tool::Column)),
                                "BM" => Some(Action::SetTool(Tool::Beam)),
                                "ST" => Some(Action::SetTool(Tool::Stair)),
                                "RL" => Some(Action::SetTool(Tool::Railing)),
                                "DI" => Some(Action::SetTool(Tool::Dimension)),
                                "RM" => Some(Action::SetTool(Tool::Room)),
                                "MV" => Some(Action::SetTool(Tool::Move)),
                                "CO" => Some(Action::SetTool(Tool::Copy)),
                                "RO" => Some(Action::SetTool(Tool::Rotate)),
                                "MM" => Some(Action::SetTool(Tool::Mirror)),
                                "MD" => Some(Action::SetTool(Tool::Select)),
                                "TX" => Some(Action::SetTool(Tool::Text)),
                                "SO" => Some(Action::SetTool(Tool::Opening)),
                                "ME" => Some(Action::SetTool(Tool::Measure)),
                                "HH" => Some(Action::Hide),
                                "EH" => Some(Action::OverrideInView(Some(None))),
                                "HI" => Some(Action::Isolate),
                                "HR" => Some(Action::Unhide),
                                "GP" => Some(Action::Group),
                                "UG" => Some(Action::Ungroup),
                                "PN" => Some(Action::Pin),
                                "UP" => Some(Action::Unpin),
                                "AR" => Some(Action::SetTool(Tool::Array)),
                                "TR" => Some(Action::SetTool(Tool::Trim)),
                                "SL" => Some(Action::SetTool(Tool::Split)),
                                "OF" => Some(Action::SetTool(Tool::Offset)),
                                "AL" => Some(Action::SetTool(Tool::Align)),
                                "MA" => Some(Action::SetTool(Tool::Match)),
                                "DE" => Some(Action::Delete),
                                "LL" => Some(Action::AddLevel),
                                "ZF" | "ZE" => Some(Action::Fit),
                                "ZR" => Some(Action::ZoomRegion),
                                "ZO" => Some(Action::ZoomOut),
                                "RH" => Some(Action::RevealHidden),
                                "EU" => Some(Action::UnhideElement),
                                "ZP" => Some(Action::ZoomPrevious),
                                "HC" => Some(Action::HideCategory),
                                "IC" => Some(Action::IsolateCategory),
                                "VH" => Some(Action::HideCategoryInView),
                                "WF" => Some(Action::ViewStyle(Style::Wireframe)),
                                "HL" => Some(Action::ViewStyle(Style::HiddenLine)),
                                "SD" => Some(Action::ViewStyle(Style::Shaded)),
                                "BX" => Some(Action::SelectionBox),
                                "RR" => Some(Action::Render),
                                "SA" => Some(Action::SelectAll),
                                "CS" => Some(Action::CreateSimilar),
                                "VV" | "VG" => Some(Action::Visibility),
                                "DL" => Some(Action::SetTool(Tool::DetailLine)),
                                "ET" => Some(Action::SetTool(Tool::Extend)),
                                "PU" => Some(Action::Purge),
                                "RP" => Some(Action::SetTool(Tool::RefPlane)),
                                "EL" => Some(Action::SetTool(Tool::Spot)),
                                "KS" | "OP" | "UN" => Some(Action::Options),
                                _ => None,
                            });
                        }
                    }
                }
            }
        }
        actions
    }

    // ------------------------------------------------------------ 평면 뷰

    fn plan_view(&mut self, ui: &mut egui::Ui, level: u64, variant: u64) {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let frame = ui.painter_at(rect);
        frame.rect_filled(rect, 12.0, crate::theme::canvas());
        let settings = self.project.plan_settings(level, variant);
        self.cut = settings.cut;
        let Some(elevation) = self.project.level(level).map(|l| l.elevation) else { return };
        // 처음 여는 평면은 내용에 맞춰 보여 준다.
        let first = !self.cam2.contains_key(&level);
        let mut cam = *self.cam2.entry(level).or_insert(Camera2D { center: DVec2::ZERO, scale: 0.06 });
        if self.need_fit || first {
            let mut pts: Vec<DVec2> = self.project.prisms().iter().flat_map(|s| s.poly.clone()).collect();
            pts.extend(self.project.grids.iter().flat_map(|g| [g.a, g.b]));
            pts.extend(self.project.sections.iter().flat_map(|x| [x.a, x.b]));
            pts.extend(self.project.underlays.iter().filter(|u| u.level == level).flat_map(|u| u.lines.iter().flatten().copied()));
            cam.fit(rect, &pts);
            self.need_fit = false;
        }
        let (pointer, scroll, pinch, shift, ctrl, delta) = ui.input(|i| {
            (i.pointer.hover_pos(), i.smooth_scroll_delta.y, i.zoom_delta(), i.modifiers.shift, i.modifiers.command, i.pointer.delta())
        });
        let hover = pointer.filter(|p| rect.contains(*p) && response.contains_pointer());
        if let Some(p) = hover {
            let factor = pinch as f64 * (scroll as f64 * 0.003).exp();
            if (factor - 1.0).abs() > 1e-6 {
                cam.zoom_at(rect, p, factor);
            }
        }
        if response.double_clicked_by(egui::PointerButton::Middle) {
            self.need_fit = true;
        }
        if response.dragged_by(egui::PointerButton::Middle) || response.dragged_by(egui::PointerButton::Secondary) {
            ui.set_cursor_icon(egui::CursorIcon::Grabbing);
            cam.pan(delta);
        }
        self.cam2.insert(level, cam);
        let at = |p: DVec2| cam.to_screen(rect, p);
        // 자르기 영역 밖은 그리지 않는다.
        let crop = settings.crop.map(|[lo, hi]| Rect::from_two_pos(at(lo), at(hi)));
        if let Some(area) = crop {
            frame.rect_stroke(area, 0.0, Stroke::new(1.0, theme::MUTED), egui::StrokeKind::Outside);
        }
        let painter = ui.painter_at(crop.map_or(rect, |c| c.intersect(rect)));

        // 배경 격자
        let step = feel::grid_step(cam.scale);
        let (lo, hi) = (cam.to_world(rect, rect.left_bottom()), cam.to_world(rect, rect.right_top()));
        let faint = Stroke::new(1.0, theme::grid());
        let mut x = (lo.x / step).floor() * step;
        while x <= hi.x {
            painter.line_segment([at(DVec2::new(x, lo.y)), at(DVec2::new(x, hi.y))], faint);
            x += step;
        }
        let mut y = (lo.y / step).floor() * step;
        while y <= hi.y {
            painter.line_segment([at(DVec2::new(lo.x, y)), at(DVec2::new(hi.x, y))], faint);
            y += step;
        }

        let draw_underlays = |painter: &egui::Painter, front: bool| {
            let color = Color32::from_rgb(92, 112, 128);
            for u in self.project.underlays.iter().filter(|u| u.level == level && u.front == front) {
                for [a, b] in u.shown_lines(&self.hidden).iter() {
                    painter.line_segment([at(*a), at(*b)], Stroke::new(1.0, color));
                }
                for (p, height, text) in &u.texts {
                    let size = (height * cam.scale) as f32 * 1.3;
                    if size >= 5.0 {
                        painter.text(at(*p), Align2::LEFT_BOTTOM, text, FontId::proportional(size.min(200.0)), color);
                    }
                }
            }
        };
        draw_underlays(&painter, false);

        // 지형 등고선 (1 m, 5 m마다 진하게)
        if let Some(ground) = self.project.ground() {
            for (interval, gray) in [(1000.0, 62), (5000.0, 96)] {
                let stroke = Stroke::new(1.0, Color32::from_rgb(gray / 2, gray, gray / 2));
                for [a, b] in terrain::contours(&ground, interval) {
                    if self.project.terrain.as_ref().is_some_and(|t| t.is_hidden((a + b) / 2.0)) {
                        continue;
                    }
                    let (a, b) = (at(a), at(b));
                    if rect.contains(a) || rect.contains(b) {
                        painter.line_segment([a, b], stroke);
                    }
                }
            }
        }

        // 물가선
        if let (Some(ground), Some(t)) = (self.project.ground(), &self.project.terrain) {
            if let Some(sea) = t.sea {
                for [a, b] in terrain::shoreline(&ground, sea) {
                    if !t.is_hidden((a + b) / 2.0) && (rect.contains(at(a)) || rect.contains(at(b))) {
                        painter.line_segment([at(a), at(b)], Stroke::new(2.0, Color32::from_rgb(50, 120, 200)));
                    }
                }
            }
        }

        let selected = |id: u64| self.selection.contains(&id);
        // 이 뷰의 분류별 선 색상·두께
        let graphics = self.project.graphics_of(&format!("plan{level}-{variant}"));
        let pen = |id: u64| self.project.element(id).map(|e| graphics.line(self.project.category_of(e)));
        let phase_filter = self.project.view_settings.get(&format!("plan{level}-{variant}")).map_or_else(Default::default, |v| v.phase);
        let phased = |id: u64| phase::PhaseFilter::tint(phase_filter, self.project.phase_of(id));
        let filtered = self.project.filter_colors(&format!("plan{level}-{variant}"));
        let color = |id: u64| match filtered.get(&id).copied().or_else(|| phased(id)).or_else(|| pen(id).and_then(|p| p.color)) {
            _ if selected(id) => BLUE,
            Some([r, g, b]) => Color32::from_rgb(r, g, b),
            None => crate::theme::ink(),
        };
        let weight = |id: u64| pen(id).and_then(|p| p.weight).unwrap_or(1.0);

        // 바닥과 지붕
        for e in &self.project.elements {
            let (l, points, roof) = match &e.kind {
                Kind::Floor { level: l, points, .. } => (*l, points, self.project.category_of(e) == Category::Ceiling),
                Kind::Roof { level: l, points, .. } => (*l, points, true),
                Kind::Pad { level: l, points, .. } => (*l, points, true),
                _ => continue,
            };
            if l != level || self.hidden.contains(&e.id) {
                continue;
            }
            if !roof {
                let fill = if selected(e.id) { Color32::from_rgb(38, 62, 94) } else { Color32::from_gray(42) };
                for t in self.project.floor_pieces(e.id, points).iter().flat_map(|piece| triangulate(piece)) {
                    painter.add(Shape::convex_polygon(t.map(at).to_vec(), fill, Stroke::NONE));
                }
            }
            let mut outline: Vec<Pos2> = points.iter().map(|p| at(*p)).collect();
            outline.push(outline[0]);
            let stroke = Stroke::new(if selected(e.id) { 2.0 } else { 1.0 } * weight(e.id), color(e.id));
            if let Some(t) = self.project.ty(e.type_id).filter(|t| t.category == Category::Ceiling) {
                for [a, b] in self.project.grid_lines(points, t.grid) {
                    painter.line_segment([at(a), at(b)], Stroke::new(0.5, color(e.id)));
                }
            }
            if roof {
                painter.extend(Shape::dashed_line(&outline, stroke, 8.0, 5.0));
            } else {
                painter.add(Shape::line(outline, stroke));
            }
        }

        for h in &self.project.holes {
            if !self.project.element(h.floor).is_some_and(|e| matches!(e.kind, Kind::Floor { level: l, .. } if l == level))
                || self.hidden.contains(&h.floor)
            {
                continue;
            }
            let c = [h.min, DVec2::new(h.max.x, h.min.y), h.max, DVec2::new(h.min.x, h.max.y)].map(at);
            let stroke = Stroke::new(1.0, color(h.id));
            painter.add(Shape::closed_line(c.to_vec(), stroke));
            painter.line_segment([c[0], c[2]], stroke);
            painter.line_segment([c[1], c[3]], stroke);
        }

        if settings.color_fill {
            self.color_fill(&painter, rect, &cam, level);
        }

        // 벽
        for e in &self.project.elements {
            if !matches!(e.kind, Kind::Wall { .. }) || !self.visible_wall(e.id, elevation) {
                continue;
            }
            let Some(s) = self.project.wall_shape(e.id) else { continue };
            let tint = filtered.get(&e.id).map(|&[r, g, b]| Color32::from_rgb(r / 2, g / 2, b / 2));
            let fill = if selected(e.id) { Color32::from_rgb(52, 96, 150) } else { tint.unwrap_or(Color32::from_gray(96)) };
            // 다른 벽이 관통하는 곳에서 끊어 그린다.
            let cut_z = self.project.elevation(level) + self.project.plan_settings(level, variant).cut;
            for sections in self.project.wall_runs(e.id, &s, cut_z) {
                for w in sections.windows(2) {
                    painter.add(Shape::convex_polygon(vec![at(w[0][1]), at(w[1][1]), at(w[1][0]), at(w[0][0])], fill, Stroke::NONE));
                }
                for side in 0..2 {
                    for [a, b] in self.project.face_segments(e.id, &sections, if side == 0 { 1.0 } else { -1.0 }) {
                        painter.line_segment([at(a), at(b)], Stroke::new(1.5 * weight(e.id), color(e.id)));
                    }
                }
            }
            for [a, b] in self.project.layer_segments(e.id, cut_z, graphics.detail) {
                painter.line_segment([at(a), at(b)], Stroke::new(0.75 * weight(e.id), color(e.id)));
            }
            // 다른 벽과 결합되지 않은 끝에만 마감선을 그린다.
            let Kind::Wall { a: ea, b: eb, .. } = e.kind else { continue };
            for (cap, joint, distance) in [(s.start, ea, 0.0), (s.end, eb, s.length)] {
                let square = (cap[0] - cap[1]).dot(s.tangent(distance)).abs() < 1e-3;
                let joined = self.project.elements.iter().any(|o| match o.kind {
                    Kind::Wall { a, b, bulge, .. } => o.id != e.id && Curve { a, b, bulge }.project(joint).1 < 1.0,
                    _ => false,
                });
                if square && !joined {
                    painter.line_segment([at(cap[0]), at(cap[1])], Stroke::new(1.5 * weight(e.id), color(e.id)));
                }
            }
        }

        // 문과 창
        let draw_opening =
            |painter: &egui::Painter, s: &WallShape, along: f64, width: f64, door: bool, flip: bool, hand: bool, c: Color32, w: f32| {
                let normal = s.normal(along);
                let n = normal * s.half;
                let l = s.point(along) - s.tangent(along) * (width / 2.0);
                let r = s.point(along) + s.tangent(along) * (width / 2.0);
                painter.add(Shape::convex_polygon(vec![at(l - n), at(r - n), at(r + n), at(l + n)], crate::theme::canvas(), Stroke::NONE));
                let thin = Stroke::new(1.2 * w, c);
                painter.line_segment([at(l - n), at(l + n)], thin);
                painter.line_segment([at(r - n), at(r + n)], thin);
                if door {
                    let side = if flip { -1.0 } else { 1.0 };
                    let (hinge, other) = if hand { (r, l) } else { (l, r) };
                    let h = hinge + n * side;
                    let closed = other + n * side - h;
                    let open = normal * side * width;
                    painter.line_segment([at(h), at(h + open)], Stroke::new(2.0 * w, c));
                    let turn = closed.angle_to(open);
                    let arc: Vec<Pos2> = (0..=16).map(|i| at(h + DVec2::from_angle(turn * i as f64 / 16.0).rotate(closed))).collect();
                    painter.add(Shape::line(arc, thin));
                } else {
                    for k in [-0.2, 0.2] {
                        painter.line_segment([at(l + n * k), at(r + n * k)], thin);
                    }
                    painter.line_segment([at(l - n), at(r - n)], thin);
                    painter.line_segment([at(l + n), at(r + n)], thin);
                }
            };
        for e in &self.project.elements {
            let Kind::Opening { host, along, flip, hand, .. } = e.kind else { continue };
            if !self.visible_wall(host, elevation) || self.hidden.contains(&e.id) {
                continue;
            }
            let (Some(s), Some(t)) = (self.project.wall_shape(host), self.project.ty(e.type_id)) else { continue };
            draw_opening(&painter, &s, along, t.width, t.category == Category::Door, flip, hand, color(e.id), weight(e.id));
        }
        draw_underlays(&painter, true);
        for (u, o) in self.selection.iter().filter_map(|id| self.project.link_object(*id)).filter(|(u, _)| u.level == level) {
            for [a, b] in ifc_import::plan_lines(u.triangles(o)) {
                painter.line_segment([at(a), at(b)], Stroke::new(2.0, BLUE));
            }
        }

        // 가구 등 구성요소
        let prisms = self.project.view_prisms();
        for e in &self.project.elements {
            if !matches!(e.kind, Kind::Component { level: l, .. } | Kind::Column { level: l, .. } | Kind::Stair { level: l, .. } | Kind::Railing { level: l, .. } | Kind::Beam { level: l, .. } if l == level)
                || self.hidden.contains(&e.id)
            {
                continue;
            }
            for s in prisms.iter().filter(|s| s.owner == e.id) {
                let points: Vec<Pos2> = s.poly.iter().map(|p| at(*p)).collect();
                if matches!(e.kind, Kind::Column { .. }) {
                    painter.add(Shape::convex_polygon(points.clone(), Color32::from_gray(90), Stroke::NONE));
                }
                for i in (0..points.len()).filter(|i| s.draws_edge(*i)) {
                    painter.line_segment([points[i], points[(i + 1) % points.len()]], Stroke::new(weight(e.id), color(e.id)));
                }
            }
            // 계단의 오르는 방향
            if let Kind::Stair { start, end, ref turns, .. } = e.kind {
                let dir = (end - start).normalize_or(DVec2::X);
                let (steps, _) = self.project.stair_steps(level);
                let stroke = Stroke::new(1.0, color(e.id));
                // 마지막 구간의 끝이 화살표 위치
                let ramp = self.project.ty(e.type_id).is_some_and(|t| t.family == RAMP);
                let spiral = self.project.ty(e.type_id).filter(|t| t.family == model::SPIRAL).map(|t| t.width);
                if let Some(width) = spiral {
                    let parts = self.project.spiral_parts(level, start, end, width);
                    // 디딤판 가운데를 잇는 선이 오르는 방향이다.
                    let walk: Vec<Pos2> = parts.iter().take(steps - 1).map(|(q, _, _)| at((q[0] + q[2] + q[4] + q[2]) / 4.0)).collect();
                    if let [.., a, b] = walk[..] {
                        let dir = (b - a).normalized();
                        let side = egui::vec2(-dir.y, dir.x);
                        for s in [side, -side] {
                            painter.line_segment([b, b - dir * 10.0 + s * 5.0], stroke);
                        }
                    }
                    painter.text(
                        walk.first().copied().unwrap_or(at(end)),
                        Align2::CENTER_BOTTOM,
                        "UP",
                        FontId::proportional(12.0),
                        color(e.id),
                    );
                    painter.add(Shape::line(walk, stroke));
                    continue;
                }
                let (dir_tip, tip) = if ramp {
                    (dir, end)
                } else if turns.is_empty() {
                    (dir, start + dir * (TREAD * (steps - 1) as f64))
                } else {
                    let path: Vec<DVec2> = [start, end].into_iter().chain(turns.iter().copied()).collect();
                    ((path[path.len() - 1] - path[path.len() - 2]).normalize_or(dir), path[path.len() - 1])
                };
                for w in [start, end].into_iter().chain(turns.iter().copied()).collect::<Vec<_>>().windows(2) {
                    let to = if turns.is_empty() || ramp { tip } else { w[1] };
                    painter.line_segment([at(w[0]), at(to)], stroke);
                }
                let dir = dir_tip;
                for side in [dir.perp(), -dir.perp()] {
                    painter.line_segment([at(tip), at(tip - dir * 250.0 + side * 120.0)], stroke);
                }
                painter.text(
                    at(start - (end - start).normalize_or(DVec2::X) * 300.0),
                    Align2::CENTER_CENTER,
                    "UP",
                    FontId::proportional(12.0),
                    color(e.id),
                );
            }
        }

        // 그리드
        for g in self.project.grids.iter().filter(|g| !self.hidden.contains(&g.id)) {
            let stroke = Stroke::new(1.0, if selected(g.id) { BLUE } else { Color32::from_rgb(140, 142, 165) });
            painter.extend(Shape::dashed_line(&[at(g.a), at(g.b)], stroke, 14.0, 6.0));
            for end in [g.a, g.b] {
                let c = at(end);
                painter.circle(c, 11.0, crate::theme::canvas(), stroke);
                painter.text(c, Align2::CENTER_CENTER, &g.name, FontId::proportional(13.0), crate::theme::ink());
            }
        }

        // 단면선과 보는 방향 표시
        for x in self.project.sections.iter().filter(|x| !self.hidden.contains(&x.id)) {
            let color = if selected(x.id) { BLUE } else { crate::theme::ink() };
            let stroke = Stroke::new(1.5, color);
            painter.extend(Shape::dashed_line(&[at(x.a), at(x.b)], stroke, 18.0, 8.0));
            let d = docs::section_direction(x);
            let d = egui::vec2(d.x as f32, -d.y as f32);
            for end in [at(x.a), at(x.b)] {
                let side = egui::vec2(-d.y, d.x);
                painter.add(Shape::convex_polygon(vec![end + d * 18.0, end + side * 8.0, end - side * 8.0], color, Stroke::NONE));
            }
            painter.text(at(x.a) - d * 14.0, Align2::CENTER_CENTER, &x.name, FontId::proportional(13.0), color);
        }
        self.dimension_lock(ui, &painter, rect, &cam, level);
        // 로드한 패밀리의 객체를 두 번 클릭하면 패밀리 편집기를 연다.
        if self.tool == Tool::Select && response.double_clicked() && self.instance_family().is_some() {
            self.apply(Action::EditInstanceFamily);
        }
        // 단면선이나 머리를 두 번 클릭하면 단면 뷰를 연다.
        let mut open_section = None;
        if self.tool == Tool::Select && response.double_clicked() {
            if let Some(p) = hover.map(|p| cam.to_world(rect, p)) {
                open_section = self.project.sections.iter().find(|x| segment_distance(p, x.a, x.b) < 8.0 / cam.scale).map(|x| x.id);
            }
        }

        self.plan_changes(&painter, rect, &cam, level, elevation);
        self.annotations(&painter, rect, &cam, level);
        if settings.color_fill {
            self.color_legend(&painter, rect, level);
        }

        // ---- 입력 처리
        let raw = hover.map(|p| cam.to_world(rect, p));
        let tol = 6.0 / cam.scale;
        let mut cursor = None;
        match self.tool {
            Tool::Select => {
                // 우클릭한 객체가 선택에 없으면 먼저 선택한다.
                if response.secondary_clicked() {
                    let under = raw.and_then(|p| {
                        self.hit(level, p, tol).or_else(|| self.project.link_at(level, p, tol, |id| self.hidden.contains(&id)))
                    });
                    if let Some(id) = under.filter(|id| !self.selection.contains(id)) {
                        self.selection = self.project.expand(&[id]);
                    }
                }
                response.context_menu(|ui| self.context_actions(ui));
                let flipped =
                    self.flip_handle(ui, &painter, rect, &cam, &response) || self.opening_handles(ui, &painter, rect, &cam, &response);
                let holding = self.end_handles(ui, &painter, rect, &cam, &response);
                self.draw_revealed(&painter, rect, &cam);
                let part = self.plan_parts(ui, &painter, rect, &cam, &response);
                let moving = part || self.pointer_feel(ui, &painter, rect, &cam, level, &response, holding || self.zoom_region);
                self.draw_parts(&painter, rect, &cam);
                if self.zoom_region {
                    ui.set_cursor_icon(egui::CursorIcon::ZoomIn);
                }
                if holding || moving {
                    self.box_start = None;
                } else if response.drag_started_by(egui::PointerButton::Primary) {
                    self.box_start = ui.input(|i| i.pointer.press_origin());
                }
                if let (Some(start), Some(now)) = (self.box_start, pointer) {
                    let window = now.x >= start.x;
                    let area = Rect::from_two_pos(start, now);
                    let c = if window { BLUE } else { Color32::from_rgb(70, 200, 110) };
                    painter.rect_stroke(area, 0.0, Stroke::new(1.0, c), egui::StrokeKind::Middle);
                    if response.drag_stopped() {
                        // 왼쪽->오른쪽: 완전히 포함, 오른쪽->왼쪽: 걸치면 선택
                        let inside = |pts: &[DVec2]| {
                            let mut hits = pts.iter().map(|p| area.contains(at(*p)));
                            if window { hits.all(|b| b) } else { hits.any(|b| b) }
                        };
                        let mut found: Vec<u64> = self
                            .project
                            .elements
                            .iter()
                            .filter(|e| match &e.kind {
                                Kind::Wall { a, b, bulge, .. } => {
                                    self.visible_wall(e.id, elevation) && inside(&Curve { a: *a, b: *b, bulge: *bulge }.points())
                                }
                                Kind::Floor { level: l, points, .. }
                                | Kind::Roof { level: l, points, .. }
                                | Kind::Pad { level: l, points, .. } => *l == level && inside(points),
                                Kind::Beam { level: l, a, b, .. } => *l == level && inside(&[*a, *b]),
                                Kind::Component { level: l, position, .. } | Kind::Column { level: l, position, .. } => {
                                    *l == level && inside(&[*position])
                                }
                                Kind::Stair { level: l, start, end, .. } => *l == level && inside(&[*start, *end]),
                                Kind::Railing { level: l, points, .. } => *l == level && inside(points),
                                Kind::Opening { host, along, .. } => {
                                    self.visible_wall(*host, elevation)
                                        && self.project.wall_shape(*host).is_some_and(|s| inside(&[s.point(*along)]))
                                }
                            })
                            .map(|e| e.id)
                            .collect();
                        found.retain(|id| !self.hidden.contains(id));
                        found.extend(self.project.grids.iter().filter(|g| inside(&[g.a, g.b])).map(|g| g.id));
                        found.extend(self.project.sections.iter().filter(|x| inside(&[x.a, x.b])).map(|x| x.id));
                        found.extend(
                            self.project.dimensions.iter().filter(|d| d.level == level && inside(&d.segments().concat())).map(|d| d.id),
                        );
                        found.extend(self.project.notes.iter().filter(|n| n.level == level && inside(&[n.position])).map(|n| n.id));
                        found.extend(self.project.rooms.iter().filter(|r| r.level == level && inside(&[r.position])).map(|r| r.id));
                        found.extend(self.project.lines.iter().filter(|l| l.visible_on(level) && inside(&[l.a, l.b])).map(|l| l.id));
                        found.extend(self.project.spots.iter().filter(|s| s.level == level && inside(&[s.position])).map(|s| s.id));
                        found.extend(self.project.regions.iter().filter(|r| r.level == level && inside(&r.points)).map(|r| r.id));
                        // 링크 객체: 평면의 꼭짓점으로 판정한다.
                        for u in self.project.underlays.iter().filter(|u| u.level == level) {
                            for o in u.objects.iter().filter(|o| !o.hidden) {
                                let points: Vec<DVec2> = u.triangles(o).iter().flatten().map(|p| p.truncate()).collect();
                                if !points.is_empty() && inside(&points) {
                                    found.push(o.id);
                                }
                            }
                        }
                        found.retain(|id| !self.hidden.contains(id));
                        let found = self.project.expand(&found);
                        let chosen = if self.zoom_region {
                            self.selection.clone()
                        } else if ctrl {
                            let new: Vec<u64> = found.iter().copied().filter(|id| !self.selection.contains(id)).collect();
                            self.selection.iter().copied().chain(new).collect()
                        } else if shift {
                            self.selection.iter().copied().filter(|id| !found.contains(id)).collect()
                        } else {
                            found
                        };
                        self.previous = std::mem::replace(&mut self.selection, chosen);
                        if std::mem::take(&mut self.zoom_region) {
                            let corners = [cam.to_world(rect, area.min), cam.to_world(rect, area.max)];
                            let mut zoomed = cam;
                            zoomed.fit(rect, &corners);
                            self.remember_zoom();
                            self.cam2.insert(level, zoomed);
                            self.message.clear();
                        }
                        self.box_start = None;
                    }
                }
                // 하위 구성요소를 고른 클릭은 객체 선택에 다시 쓰지 않는다.
                if response.clicked() && !flipped && !part {
                    self.dim_edit = None;
                    let found = raw.and_then(|p| {
                        self.under_cursor(level, p, tol).or_else(|| self.project.link_at(level, p, tol, |id| self.hidden.contains(&id)))
                    });
                    let members = found.map(|id| self.project.expand(&[id]));
                    if !self.selection.is_empty() {
                        self.previous = self.selection.clone();
                    }
                    match found {
                        Some(id) if shift || ctrl => {
                            let members = members.unwrap_or_default();
                            if self.selection.contains(&id) {
                                self.selection.retain(|s| !members.contains(s));
                            } else {
                                self.selection.extend(members);
                            }
                        }
                        Some(_) => self.selection = members.unwrap_or_default(),
                        None => self.selection.clear(),
                    }
                }
            }
            Tool::Door | Tool::Window => {
                if let Some(p) = raw {
                    if let Some((host, along, flip)) = self.opening_at(level, p, tol) {
                        let type_id = self.chosen[self.tool.category().unwrap() as usize];
                        let (width, sill, door) =
                            self.project.ty(type_id).map_or((900.0, 0.0, true), |t| (t.width, t.sill, t.category == Category::Door));
                        if let Some(s) = self.project.wall_shape(host) {
                            draw_opening(&painter, &s, along, width, door, flip, self.hand, BLUE, 1.0);
                            painter.text(
                                at(s.point(along)) - Vec2::new(0.0, 16.0),
                                Align2::CENTER_BOTTOM,
                                format!("{along:.0}"),
                                FontId::proportional(13.0),
                                BLUE,
                            );
                        }
                        if response.clicked() {
                            let hand = self.hand;
                            self.edit(|pr| pr.add(type_id, Kind::Opening { host, along, sill, flip, hand }));
                        }
                    }
                }
                if response.secondary_clicked() {
                    self.set_tool(Tool::Select);
                }
            }
            _ => {
                if let Some(p) = raw {
                    // 객체를 고르는 도구는 격자에 맞추지 않은 위치를 쓴다.
                    let (mut point, label) = if matches!(self.tool, Tool::Align | Tool::Match | Tool::Trim | Tool::Extend) {
                        (p, "")
                    } else {
                        self.snap(level, p, cam.scale, shift)
                    };
                    // 입력한 길이가 있으면 마우스 방향으로 그 길이만큼
                    if self.typed_rotation(ui.input(|i| i.key_pressed(Key::Enter))) {
                        // 입력값은 길이가 아니라 각도
                    } else if let (Some(&from), Ok(length)) = (self.points.last(), model::parse_length(&self.typed).ok_or(())) {
                        let dir = (point - from).normalize_or(DVec2::X);
                        point = from + dir * length;
                        if ui.input(|i| i.key_pressed(Key::Enter)) {
                            self.click_point(level, point);
                        }
                    }
                    cursor = Some(point);
                    self.edit_preview(&painter, rect, &cam, point);
                    if response.contains_pointer() {
                        self.highlight_target(&painter, rect, &cam, level, p);
                        ui.set_cursor_icon(egui::CursorIcon::Crosshair);
                    }
                    if matches!(self.tool, Tool::Component | Tool::Column) {
                        let mut ghost = self.project.clone();
                        let id = if self.tool == Tool::Column {
                            ghost.add(
                                self.chosen[Category::Column as usize],
                                Kind::Column { level, offset: 0.0, position: point, angle: self.angle },
                            )
                        } else {
                            ghost.add(
                                self.chosen[Category::Component as usize],
                                Kind::Component { level, offset: 0.0, position: point, angle: self.angle },
                            )
                        };
                        for s in ghost.prisms().iter().filter(|s| s.owner == id) {
                            let n = s.poly.len();
                            for i in (0..n).filter(|&i| s.draws_edge(i)) {
                                painter.line_segment([at(s.poly[i]), at(s.poly[(i + 1) % n])], Stroke::new(1.0, BLUE));
                            }
                        }
                    }
                    if response.clicked() {
                        self.click_point(level, point);
                    }
                    if self.tool == Tool::Dimension && self.points.len() == 2 {
                        self.draw_dimension(
                            &painter,
                            rect,
                            &cam,
                            &Dimension {
                                id: 0,
                                level,
                                a: self.points[0],
                                b: self.points[1],
                                place: point,
                                anchors: [None; 2],
                                kind: 0,
                                vertex: DVec2::ZERO,
                            },
                            BLUE,
                        );
                    }
                    let c = at(point);
                    painter.circle_stroke(c, 5.0, Stroke::new(1.5, BLUE));
                    if !label.is_empty() {
                        painter.text(c + Vec2::new(12.0, 12.0), Align2::LEFT_TOP, label, FontId::proportional(12.0), BLUE);
                    }
                }
                if self.points.is_empty() {
                    if response.secondary_clicked() {
                        self.apply(Action::Cancel);
                    }
                } else {
                    response.context_menu(|ui| self.drawing_actions(ui));
                }
            }
        }

        // 원호와 원 미리보기
        if matches!(self.tool, Tool::Wall | Tool::Floor | Tool::Ceiling | Tool::Roof | Tool::Pad) && self.draw != DrawMode::Line {
            if let (Some(c), Some(&from)) = (cursor, self.points.last()) {
                let preview = match (self.draw, self.arc_end) {
                    (DrawMode::Circle, _) => {
                        let mut ring = curve::circle(from, from.distance(c));
                        ring.push(ring[0]);
                        ring
                    }
                    (_, Some(end)) => Curve::through(from, end, c).points(),
                    _ => vec![from, c],
                };
                painter.add(Shape::line(preview.into_iter().map(at).collect(), Stroke::new(1.5, BLUE)));
            }
        }

        // 그리는 중인 선과 길이
        if !self.points.is_empty()
            && (self.draw == DrawMode::Line || !matches!(self.tool, Tool::Wall | Tool::Floor | Tool::Ceiling | Tool::Roof | Tool::Pad))
        {
            let mut pts: Vec<Pos2> = self.points.iter().map(|p| at(*p)).collect();
            if matches!(self.tool, Tool::Wall) {
                pts = vec![*pts.last().unwrap()];
            }
            if let Some(c) = cursor {
                pts.push(at(c));
                let from = *self.points.last().unwrap();
                let length = from.distance(c);
                let d = c - from;
                let text = if self.typed.is_empty() { model::format_length(length) } else { format!("{}_", self.typed) };
                // 직각은 안내 글자와 겹치므로 각도를 생략한다.
                let tilted = (d.y.atan2(d.x).to_degrees().rem_euclid(90.0) - 45.0).abs() < 44.5;
                let text = if length > 1.0 && tilted { format!("{text}  ∠{:.0}°", d.y.atan2(d.x).to_degrees().abs()) } else { text };
                painter.text(at((from + c) / 2.0) - Vec2::new(0.0, 8.0), Align2::CENTER_BOTTOM, text, FontId::proportional(14.0), BLUE);
            }
            painter.add(Shape::line(pts, Stroke::new(1.5, BLUE)));
        }

        self.temporary_dimension(ui, &painter, rect, &cam);
        if let Some(id) = open_section {
            self.open_view(ViewId::Section(id));
        }
    }

    /// 선택한 벽의 길이, 문·창의 위치를 표시하고 클릭하면 값을 입력한다.
    fn temporary_dimension(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, rect: Rect, cam: &Camera2D) {
        if self.tool != Tool::Select || self.selection.len() != 1 {
            return;
        }
        let id = self.selection[0];
        self.neighbor_dimensions(ui, painter, rect, cam, id);
        if self.project.pinned.contains(&id) {
            return;
        }
        let Some(e) = self.project.element(id) else { return };
        let (from, to, value, offset) = match e.kind {
            Kind::Wall { a, b, bulge, .. } if bulge == 0.0 => {
                (a, b, a.distance(b), self.project.ty(e.type_id).map_or(100.0, |t| t.thickness))
            }
            Kind::Opening { host, along, .. } => {
                let Some(s) = self.project.wall_shape(host) else { return };
                if s.curve.is_arc() {
                    return;
                }
                (s.curve.a, s.point(along), along, s.half)
            }
            _ => return,
        };
        let n = (to - from).normalize_or_zero().perp();
        let shift = n * (offset + 24.0 / cam.scale);
        let (a, b) = (cam.to_screen(rect, from + shift), cam.to_screen(rect, to + shift));
        let stroke = Stroke::new(1.0, BLUE);
        painter.line_segment([a, b], stroke);
        for (p, q) in [(a, cam.to_screen(rect, from)), (b, cam.to_screen(rect, to))] {
            painter.line_segment([p, q], Stroke::new(0.5, BLUE));
            painter.circle_filled(p, 2.5, BLUE);
        }
        let area = Rect::from_center_size(a.lerp(b, 0.5), Vec2::new(70.0, 22.0));
        let lock = match e.kind {
            Kind::Wall { .. } => model::Lock::Length { wall: id, value },
            _ => model::Lock::Opening { id, value },
        };
        self.lock_toggle(ui, painter, area, egui::Id::unique("tempdim lock"), lock);
        match &mut self.dim_edit {
            Some(text) => {
                let response = ui.put(area, egui::TextEdit::singleline(text));
                let enter = ui.input(|i| i.key_pressed(Key::Enter));
                if response.lost_focus() {
                    let parsed = model::parse_length(&text).filter(|v| *v > 0.0);
                    self.dim_edit = None;
                    if let (true, Some(v)) = (enter, parsed) {
                        let result = self.edit(|p| match p.element(id).map(|e| e.kind.clone()) {
                            Some(Kind::Wall { .. }) => p.set_wall_length(id, v),
                            Some(Kind::Opening { .. }) => p.set_opening_along(id, v),
                            _ => Ok(()),
                        });
                        if let Err(e) = result {
                            self.message = e;
                        }
                    }
                } else {
                    response.request_focus();
                }
            }
            None => {
                painter.rect_filled(area, 3.0, Color32::from_rgb(24, 40, 62));
                painter.text(area.center(), Align2::CENTER_CENTER, model::format_length(value), FontId::proportional(14.0), BLUE);
                if ui.interact(area, egui::Id::unique("tempdim"), Sense::click()).clicked() {
                    if self.project.is_locked(&lock) {
                        self.message = locked_value();
                    } else {
                        self.dim_edit = Some(model::format_length(value));
                    }
                }
            }
        }
    }

    /// 선택한 정렬 치수의 자물쇠
    pub(crate) fn dimension_lock(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, rect: Rect, cam: &Camera2D, level: u64) {
        let [id] = self.selection[..] else { return };
        let Some(d) = self.project.dimensions.iter().find(|d| d.id == id && d.level == level && d.kind == 0) else { return };
        let (at, _) = d.label();
        let value = d.a.distance(d.b);
        let spot = cam.to_screen(rect, at);
        let value_box = Rect::from_center_size(spot + Vec2::new(0.0, -10.0), Vec2::new(60.0, 18.0));
        self.lock_toggle(ui, painter, value_box, egui::Id::unique(("dimension lock", id)), model::Lock::Dimension { id, value });
    }

    /// 치수 옆의 자물쇠. 누르면 지금 값으로 잠그거나 푼다.
    fn lock_toggle(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, value_box: Rect, key: egui::Id, lock: model::Lock) {
        let center = Pos2::new(value_box.right() + 12.0, value_box.center().y);
        let locked = self.project.is_locked(&lock);
        let response = ui.interact(Rect::from_center_size(center, Vec2::splat(18.0)), key, Sense::click());
        let color = if locked || response.hovered() { BLUE } else { Color32::from_gray(150) };
        let body = Rect::from_center_size(center + Vec2::new(0.0, 3.0), Vec2::new(11.0, 8.0));
        if locked {
            painter.rect_filled(body, 1.5, color);
        } else {
            painter.rect_stroke(body, 1.5, Stroke::new(1.2, color), egui::StrokeKind::Inside);
        }
        // 풀린 자물쇠는 고리의 한쪽이 떠 있다.
        let right = if locked { body.top() } else { body.top() - 3.0 };
        let shackle = vec![
            Pos2::new(center.x - 3.5, body.top()),
            Pos2::new(center.x - 3.5, body.top() - 5.0),
            Pos2::new(center.x + 3.5, body.top() - 5.0),
            Pos2::new(center.x + 3.5, right),
        ];
        painter.add(Shape::line(shackle, Stroke::new(1.4, color)));
        let hint = if locked { tr("Unlock dimension", "치수 잠금 해제") } else { tr("Lock dimension", "치수 잠금") };
        if response.on_hover_text(hint).clicked() {
            self.edit(|p| p.toggle_lock(lock));
        }
    }

    /// 선택한 벽과 나란한 양옆 벽까지의 거리(직선), 반지름(곡선). 값을 입력하면 벽이 움직인다.
    fn neighbor_dimensions(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, rect: Rect, cam: &Camera2D, id: u64) {
        if self.project.pinned.contains(&id) {
            return;
        }
        let mut shown = Vec::new();
        // 문·창: 벽 끝에서의 거리
        if let Some(Kind::Opening { host, along, .. }) = self.project.element(id).map(|e| e.kind.clone()) {
            if let Some(w) = self.project.wall_shape(host).filter(|w| !w.curve.is_arc()) {
                let shift = w.curve.tangent(0.0).perp() * (w.half + 24.0 / cam.scale);
                let from_end = w.length - along;
                shown.push((w.curve.b + shift, w.point(along) + shift, from_end, DimEdit::FromEnd(w.length), None));
            }
        }
        if let Some(Kind::Wall { a, b, bulge, .. }) = self.project.element(id).map(|e| e.kind.clone()) {
            let curve = curve::Curve { a, b, bulge };
            if curve.is_arc() {
                let (center, on) = (curve.center(), curve.point(curve.length() / 2.0));
                let lock = model::Lock::Radius { wall: id, value: curve.radius() };
                shown.push((center, on, curve.radius(), DimEdit::Radius, Some(lock)));
            } else {
                for (from, to, normal) in self.project.neighbors(id) {
                    // 이웃 벽을 찾아 간격 잠금의 대상으로 삼는다.
                    let gap = from.distance(to);
                    let other = self.project.elements.iter().find(|e| {
                        e.id != id
                            && self.project.spacing(id, e.id).is_some_and(|s| (s.abs() - gap).abs() < 0.5)
                            && matches!(e.kind, Kind::Wall { a, b, .. } if curve::Curve { a, b, bulge: 0.0 }.project(to).1 < 1.0)
                    });
                    let lock = other.map(|o| model::Lock::Spacing { first: id, second: o.id, value: gap });
                    shown.push((from, to, gap, DimEdit::Move(normal), lock));
                }
            }
        }
        for (i, (from, to, value, action, lock)) in shown.into_iter().enumerate() {
            let (a, b) = (cam.to_screen(rect, from), cam.to_screen(rect, to));
            painter.line_segment([a, b], Stroke::new(1.0, BLUE));
            painter.circle_filled(a, 2.5, BLUE);
            painter.circle_filled(b, 2.5, BLUE);
            let key = egui::Id::unique(("neighbor", id, i));
            let area = Rect::from_center_size(a.lerp(b, 0.5), Vec2::new(70.0, 22.0));
            if let Some(lock) = lock {
                self.lock_toggle(ui, painter, area, egui::Id::unique(("neighbor lock", id, i)), lock);
            }
            let editing: Option<String> = ui.data(|d| d.get_temp(key));
            if let Some(mut text) = editing {
                let response = ui.put(area, egui::TextEdit::singleline(&mut text));
                if response.lost_focus() {
                    ui.data_mut(|d| d.remove::<String>(key));
                    let parsed = model::parse_length(&text).filter(|v| *v > 0.0);
                    if let (true, Some(v)) = (ui.input(|i| i.key_pressed(Key::Enter)), parsed) {
                        match action {
                            // n은 선택한 벽에서 이웃 벽으로 향하는 방향
                            DimEdit::Move(n) => self.edit(|p| p.move_joined(&[id], n * (value - v))),
                            DimEdit::Radius => self.edit(|p| p.set_radius(id, v)),
                            DimEdit::FromEnd(length) => {
                                if let Err(e) = self.edit(|p| p.set_opening_along(id, length - v)) {
                                    self.message = e;
                                }
                            }
                        }
                    }
                } else {
                    response.request_focus();
                    ui.data_mut(|d| d.insert_temp(key, text));
                }
            } else {
                painter.rect_filled(area, 3.0, Color32::from_rgb(24, 40, 62));
                let text = if !matches!(action, DimEdit::Radius) {
                    model::format_length(value)
                } else {
                    format!("R {}", model::format_length(value))
                };
                painter.text(area.center(), Align2::CENTER_CENTER, text, FontId::proportional(14.0), BLUE);
                if ui.interact(area, key, Sense::click()).clicked() {
                    if lock.is_some_and(|l| self.project.is_locked(&l)) {
                        self.message = locked_value();
                    } else {
                        ui.data_mut(|d| d.insert_temp(key, model::format_length(value)));
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------ 3D·입면 뷰

    fn model_view(&mut self, ui: &mut egui::Ui, view: ViewId) {
        let elevation_view = match view {
            ViewId::Elevation(i) => Some(i),
            _ => None,
        };
        let section_view = match view {
            ViewId::Section(id) => Some(id),
            _ => None,
        };
        let flat = elevation_view.is_some() || section_view.is_some();
        let key = match view {
            ViewId::Elevation(i) => format!("elev{i}"),
            ViewId::Section(id) => format!("sec{id}"),
            _ => "3d".to_string(),
        };
        let settings = self.view_bar(ui, &key, flat);
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        if rect.width() < 2.0 || rect.height() < 2.0 {
            return;
        }
        let graphics = self.view_key().map(|k| self.project.graphics_of(&k)).unwrap_or_default();
        let line_colors: std::collections::HashMap<u64, [f32; 3]> = self
            .project
            .elements
            .iter()
            .filter_map(|e| Some((e.id, graphics.line(self.project.category_of(e)).color?.map(|c| c as f32 / 255.0))))
            .collect();
        let line_weights: std::collections::HashMap<u64, f32> =
            self.project.elements.iter().filter_map(|e| Some((e.id, graphics.line(self.project.category_of(e)).weight?))).collect();
        ui.painter().rect_filled(rect, 12.0, if settings.style == Style::HiddenLine { Color32::WHITE } else { theme::SKY });
        let mut prisms = self.project.view_prisms();
        prisms.retain(|s| !self.hidden.contains(&s.owner));
        if self.need_fit {
            if let Some(id) = section_view {
                self.cam_section.remove(&id);
            }
        }
        let mut cam = match (elevation_view, section_view) {
            (Some(i), _) => self.elev[i],
            (_, Some(id)) => match self.section_camera(id, rect) {
                Some(c) => c,
                None => return,
            },
            _ => self.cam3,
        };
        if self.need_fit && section_view.is_none() {
            // IFC 링크도 화면에 들어오게 한다.
            let mut all = prisms.to_vec();
            all.extend(self.project.underlays.iter().flat_map(|u| &u.mesh).map(|t| {
                let (z0, z1) = (t[0].z.min(t[1].z).min(t[2].z), t[0].z.max(t[1].z).max(t[2].z));
                model::Prism::new(0, Category::Component, t.iter().map(|p| p.truncate()).collect(), z0, z1)
            }));
            cam.fit(&all);
        }
        self.need_fit = false;
        let (pointer, scroll, pinch, shift, delta) =
            ui.input(|i| (i.pointer.hover_pos(), i.smooth_scroll_delta.y, i.zoom_delta(), i.modifiers.shift, i.pointer.delta()));
        let walking_now = !flat && self.walk.active();
        if response.contains_pointer() {
            let factor = pinch as f64 * (scroll as f64 * 0.003).exp();
            match pointer {
                _ if walking_now => {}
                Some(p) if factor != 1.0 => cam.zoom_at(rect, p, factor),
                _ => cam.zoom(factor),
            }
        }
        let sculpting = self.tool == Tool::Sculpt && !flat;
        let mut ring = None;
        if sculpting {
            let ground = pointer.filter(|p| rect.contains(*p) && response.contains_pointer()).and_then(|p| {
                let (origin, dir) = cam.ray(rect, p);
                Terrain::raycast(&self.project.terrain.as_ref()?.heights, origin, dir)
            });
            if let Some(hit) = ground {
                ring = Some(hit.truncate());
                if response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down()) {
                    let target = *self.flatten_target.get_or_insert(hit.z);
                    let dt = ui.input(|i| i.stable_dt.min(0.05)) as f64;
                    // 올리기·내리기는 초당 높이 변화, 나머지는 초당 비율
                    let amount = match self.brush {
                        Brush::Raise | Brush::Lower => self.brush_strength * 1000.0 * dt,
                        _ => self.brush_strength * dt,
                    };
                    let (mode, radius) = (self.brush, self.brush_radius);
                    self.edit(|p| {
                        if let Some(t) = &mut p.terrain {
                            t.brush(mode, hit.truncate(), radius, amount, target);
                        }
                    });
                    ui.ctx().request_repaint();
                }
            }
            if !ui.input(|i| i.pointer.primary_down()) {
                self.flatten_target = None;
            }
        }
        let middle = response.dragged_by(egui::PointerButton::Middle);
        let right = response.dragged_by(egui::PointerButton::Secondary);
        let left = response.dragged_by(egui::PointerButton::Primary) && !sculpting;
        if response.double_clicked_by(egui::PointerButton::Middle) {
            self.need_fit = true;
        }
        // 레벨 손잡이를 잡았으면 화면을 옮기지 않는다.
        let held = flat && self.level_drag(ui, rect, &cam, &response);
        let redlining = !flat && (self.viewpoints.redlining() || (self.issues.open && self.issues.redline));
        let walking = !flat && self.walk.active() && !redlining;
        if walking {
            self.walk_step(ui, &response, &mut cam, &prisms);
        }
        let dragging = !flat
            && !redlining
            && !walking
            && (self.drag_part_3d(ui, rect, &cam, &prisms, &response) || self.drag_3d(ui, rect, &cam, &prisms, &response));
        if redlining || walking {
        } else if flat {
            if middle || right || (left && !held) {
                cam.pan(delta, rect.height());
            }
        } else if (middle && shift) || right || (left && !shift && !dragging) {
            cam.orbit(delta);
        } else if middle || (left && shift) {
            cam.pan(delta, rect.height());
        }
        if response.clicked() && !sculpting && !dragging && !redlining && !walking {
            // 단면 상자 밖의 객체는 고르지 않는다.
            let inside = |s: &Prism| {
                settings.section_box.is_none_or(|[lo, hi]| {
                    s.z1 >= lo.z && s.z0 <= hi.z && s.poly.iter().any(|p| p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y)
                })
            };
            let shown: Vec<Prism> = prisms.iter().filter(|s| inside(s)).cloned().collect();
            let mut nest = None;
            let found = pointer.and_then(|p| {
                let own = cam.pick_prism(rect, p, &shown).map(|(d, s)| {
                    nest = s.nest.clone();
                    (d, s.owner)
                });
                let in_box = |q: DVec3| settings.section_box.is_none_or(|[lo, hi]| (q.cmpge(lo - 1.0) & q.cmple(hi + 1.0)).all());
                let linked = self.pick_linked(&cam, rect, p, in_box);
                [own, linked].into_iter().flatten().min_by(|a, b| a.0.total_cmp(&b.0)).map(|h| h.1)
            });
            let add = ui.input(|i| i.modifiers.command || i.modifiers.shift);
            if add && self.add_part(found, nest.as_deref()) {
                return;
            }
            self.part_more.clear();
            // 이미 고른 객체를 다시 누르면 하위 구성요소로 내려간다.
            self.part = match found {
                Some(id) if !add && self.selection == [id] => {
                    let current = self.part.as_ref().filter(|p| p.0 == id).map(|p| p.1.as_str());
                    crate::nested::drill(current, nest.as_deref()).map(|path| (id, path))
                }
                _ => None,
            };
            match found {
                Some(id) if add && self.selection.contains(&id) => self.selection.retain(|s| *s != id),
                Some(id) if add => self.selection.push(id),
                Some(id) => self.selection = vec![id],
                None if !add => self.selection.clear(),
                None => {}
            }
        }
        let crop = section_view.map_or(rect, |id| self.crop(rect, &cam, id));
        // 공정 시뮬레이션이 켜져 있으면 3D에서 아직 없는 객체를 숨기고 진행 중인 객체에 색을 입힌다.
        let timeline = self.timeline_state().filter(|_| !flat);
        let mut unseen = self.hidden.clone();
        let paint = match timeline {
            Some((gone, paint)) => {
                unseen.extend(gone);
                Some(paint)
            }
            None => self.clash.paint().or_else(|| self.compare.paint()).or_else(|| self.issue_paint()).or_else(|| self.filter_paint()),
        };
        ui.painter_at(crop).add(egui_wgpu::Callback::new_paint_callback(
            rect,
            view::build_scene(
                &self.project,
                &cam,
                rect,
                &self.selection,
                &settings,
                &unseen,
                &line_colors,
                &line_weights,
                paint.as_ref(),
                &self.part_paths(),
            ),
        ));
        if view == ViewId::ThreeD {
            self.issues.view_rect = Some(crop);
        }
        // 삭제된 객체와 바뀌기 전 위치는 입면·단면에도 선으로 그린다.
        self.compare.overlay(ui, crop, &cam);
        if !flat {
            self.redline_overlay(ui, crop, &response);
        }
        match settings.section_box {
            Some([lo, hi]) => {
                // 잘려서 보이지 않는 객체는 강조하지 않는다.
                let shown: Vec<Prism> = prisms
                    .iter()
                    .filter(|s| {
                        s.z1 >= lo.z && s.z0 <= hi.z && s.poly.iter().any(|p| p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y)
                    })
                    .cloned()
                    .collect();
                self.hover_3d(ui, crop, &cam, &shown, &response);
            }
            None => self.hover_3d(ui, crop, &cam, &prisms, &response),
        }
        // 브러시 범위
        if let (Some(center), Some(ground)) = (ring, self.project.ground()) {
            let painter = ui.painter_at(rect);
            let points: Vec<Pos2> = curve::circle(center, self.brush_radius)
                .into_iter()
                .chain([center + DVec2::new(self.brush_radius, 0.0)])
                .filter_map(|q| {
                    let z = Terrain::height_at(&ground, q).unwrap_or(0.0);
                    cam.project(rect, q.extend(z + 100.0))
                })
                .collect();
            painter.add(Shape::line(points, Stroke::new(2.0, BLUE)));
        }
        if flat {
            let paper = settings.style == Style::HiddenLine;
            self.datum_overlay(ui, rect, &cam, section_view, paper);
        }
        match (elevation_view, section_view) {
            (Some(i), _) => self.elev[i] = cam,
            (_, Some(id)) => {
                self.cam_section.insert(id, cam);
            }
            _ => self.cam3 = cam,
        }
    }

    /// 뷰 위의 표시 설정 막대 (레빗의 뷰 조절 막대)
    fn view_bar(&mut self, ui: &mut egui::Ui, key: &str, flat: bool) -> ViewSettings {
        let old = self.project.view_settings.get(key).copied().unwrap_or_default();
        let mut s = old;
        let name = |style| match style {
            Style::Wireframe => tr("Wireframe", "와이어프레임"),
            Style::HiddenLine => tr("Hidden Line", "은선"),
            Style::Shaded => tr("Solid", "솔리드"),
            Style::Consistent => tr("Consistent Colors", "색 일치"),
        };
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(6.0);
            egui::ComboBox::from_id_salt(("style", key)).selected_text(name(s.style)).show_ui(ui, |ui| {
                for style in [Style::Wireframe, Style::HiddenLine, Style::Shaded, Style::Consistent] {
                    ui.selectable_value(&mut s.style, style, name(style));
                }
            });
            phase_choice(ui, ("phase", key), &mut s.phase);
            if !flat {
                self.view_directions(ui);
            }
            if !flat {
                self.walk_controls(ui);
            }
            if !flat && ui.button(tr("Render…", "렌더링…")).clicked() {
                self.render.get_or_insert_with(render::Window::new);
            }
            if !flat {
                ui.checkbox(&mut self.cam3.ortho, tr("Orthographic", "직교 투영"));
                ui.checkbox(&mut s.shadows, tr("Shadows", "그림자"));
                if s.shadows {
                    ui.add(egui::DragValue::new(&mut s.azimuth).range(0.0..=360.0).prefix(tr("Sun ", "태양 ")).suffix("°"));
                    ui.add(egui::DragValue::new(&mut s.altitude).range(5.0..=89.0).suffix("°"));
                }
                let mut on = s.section_box.is_some();
                if ui.checkbox(&mut on, tr("Section Box", "단면 상자")).changed() {
                    s.section_box = on.then(|| {
                        let prisms = self.project.prisms();
                        let points = prisms.iter().flat_map(|p| p.poly.iter().flat_map(move |q| [q.extend(p.z0), q.extend(p.z1)]));
                        let (lo, hi) = points.fold((DVec3::splat(f64::MAX), DVec3::splat(f64::MIN)), |(lo, hi), p| (lo.min(p), hi.max(p)));
                        if lo.x > hi.x {
                            [DVec3::splat(-5000.0), DVec3::splat(5000.0)]
                        } else {
                            [lo - DVec3::splat(500.0), hi + DVec3::splat(500.0)]
                        }
                    });
                }
            }
        });
        if let Some([lo, hi]) = &mut s.section_box {
            ui.horizontal_wrapped(|ui| {
                for (label, low, high) in [("X", &mut lo.x, &mut hi.x), ("Y", &mut lo.y, &mut hi.y), ("Z", &mut lo.z, &mut hi.z)] {
                    ui.label(label);
                    ui.add(egui::DragValue::new(low).speed(20.0).range(f64::MIN..=*high));
                    ui.add(egui::DragValue::new(high).speed(20.0).range(*low..=f64::MAX));
                }
            });
        }
        if s != old {
            self.edit(|p| p.view_settings.insert(key.to_string(), s));
        }
        s
    }

    // ------------------------------------------------------------ 리본, 특성, 탐색기

    /// 위쪽 막대: 파일 메뉴와 탭, 아래 줄에는 선택한 탭의 도구만 보인다.
    fn ribbon(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let tool = self.tool;
        ui.horizontal(|ui| {
            ui.menu_button(tr("File", "파일"), |ui| {
                for (label, a) in [
                    (tr("New", "새로"), Action::New),
                    (tr("Open…", "열기…"), Action::Open),
                    (tr("Save", "저장"), Action::Save),
                    (tr("Save As…", "다른 이름으로…"), Action::SaveAs),
                    (tr("Open Sample", "예제 열기"), Action::Sample),
                    (tr("Import DXF/DWG (Underlay)…", "DXF·DWG 가져오기(밑그림)…"), Action::ImportDxf),
                    (tr("Export Plan DXF/DWG…", "평면 DXF·DWG 내보내기…"), Action::ExportDxf),
                    (tr("Export 3D OBJ…", "3D OBJ 내보내기…"), Action::ExportObj),
                    (tr("Export IFC…", "IFC 내보내기…"), Action::ExportIfc),
                    (tr("Append Model (IFC, GTL)…", "모델 추가(IFC, GTL)…"), Action::ImportIfc),
                    (tr("IFC Property Mapping…", "IFC 속성 매핑…"), Action::IfcMapping),
                    (tr("Clear IFC Property Mapping", "IFC 속성 매핑 해제"), Action::ClearIfcMapping),
                    (tr("Recover Autosave", "자동 저장 복구"), Action::Recover),
                    (tr("Purge Unused", "사용하지 않는 항목 제거"), Action::Purge),
                ] {
                    let open = matches!(a, Action::Open);
                    if ui.button(label).clicked() {
                        actions.push(a);
                        ui.close();
                    }
                    if open {
                        self.recent_menu(ui);
                    }
                }
                ui.separator();
                if ui.button(tr("Options… (OP)", "옵션… (OP)").replace("OP", &settings::shortcut_label("OP"))).clicked() {
                    actions.push(Action::Options);
                    ui.close();
                }
            });
            ui.add_space(16.0);
            for (tab, label) in [
                (Tab::Architecture, tr("Architecture", "건축")),
                (Tab::Site, tr("Site", "대지")),
                (Tab::View, tr("View", "뷰")),
                (Tab::Family, tr("Family", "패밀리")),
                (Tab::Modify, tr("Modify", "수정")),
            ] {
                if theme::tool(ui, self.tab == tab, label).clicked() {
                    self.tab = tab;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                for (label, a) in [
                    ("3D", Action::OpenView(ViewId::ThreeD)),
                    (tr("Zoom Fit (ZF)", "전체 보기 (ZF)"), Action::Fit),
                    (tr("Redo", "다시 실행"), Action::Redo),
                    (tr("Undo", "되돌리기"), Action::Undo),
                ] {
                    let enabled = match a {
                        Action::Undo => self.history.can_undo(),
                        Action::Redo => self.history.can_redo(),
                        _ => true,
                    };
                    if ui.add_enabled_ui(enabled, |ui| theme::tool(ui, false, label)).inner.clicked() {
                        actions.push(a);
                    }
                }
            });
        });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            let tool_button = |ui: &mut egui::Ui, t: Tool, actions: &mut Vec<Action>| {
                if theme::tool(ui, tool == t, t.label()).clicked() {
                    actions.push(Action::SetTool(t));
                }
            };
            match self.tab {
                Tab::Architecture => {
                    for t in [
                        Tool::Wall,
                        Tool::Door,
                        Tool::Window,
                        Tool::Floor,
                        Tool::Opening,
                        Tool::Ceiling,
                        Tool::Roof,
                        Tool::Column,
                        Tool::Beam,
                        Tool::Stair,
                        Tool::Railing,
                        Tool::Component,
                        Tool::Grid,
                    ] {
                        tool_button(ui, t, actions);
                    }
                    if theme::tool(ui, false, tr("Level (LL)", "레벨 (LL)")).clicked() {
                        actions.push(Action::AddLevel);
                    }
                }
                Tab::Site => {
                    // 이미 지형이 있으면 덮어쓰지 않고 특성에서 다시 생성하게 한다.
                    if theme::tool(ui, false, tr("Terrain", "지형 생성")).clicked() {
                        actions.push(if self.project.terrain.is_some() { Action::SetTool(Tool::Sculpt) } else { Action::MakeTerrain });
                    }
                    for t in [Tool::Sculpt, Tool::Pad] {
                        tool_button(ui, t, actions);
                    }
                    if theme::tool(ui, self.coordinates_open, tr("Coordinates", "프로젝트 좌표")).clicked() {
                        actions.push(Action::Coordinates);
                    }
                }
                Tab::View => {
                    tool_button(ui, Tool::Dimension, actions);
                    tool_button(ui, Tool::AngleDim, actions);
                    tool_button(ui, Tool::RadiusDim, actions);
                    tool_button(ui, Tool::Room, actions);
                    tool_button(ui, Tool::Text, actions);
                    tool_button(ui, Tool::DetailLine, actions);
                    tool_button(ui, Tool::Spot, actions);
                    tool_button(ui, Tool::FilledRegion, actions);
                    tool_button(ui, Tool::Cloud, actions);
                    tool_button(ui, Tool::RefPlane, actions);
                    if theme::tool(ui, self.visibility_open, tr("Visibility (VV)", "가시성 (VV)")).clicked() {
                        actions.push(Action::Visibility);
                    }
                    if theme::tool(ui, self.project.tags, tr("Tag All", "모두 태그")).clicked() {
                        actions.push(Action::ToggleTags);
                    }
                    if theme::tool(ui, self.clash_open, tr("Clash Detective", "간섭 검토")).clicked() {
                        actions.push(Action::Clash);
                    }
                    if theme::tool(ui, self.quality.open, tr("Model Check", "모델 검사")).clicked() {
                        self.quality.open = !self.quality.open;
                    }
                    if theme::tool(ui, self.issues.open, tr("Issues", "이슈")).clicked() {
                        self.issues.open = !self.issues.open;
                    }
                    if theme::tool(ui, self.compare.open, tr("Compare", "비교")).clicked() {
                        self.compare.open = !self.compare.open;
                    }
                    if theme::tool(ui, self.viewpoints.open, tr("Viewpoints", "뷰포인트")).clicked() {
                        self.viewpoints.open = !self.viewpoints.open;
                    }
                    if theme::tool(ui, self.sets.open, tr("Sets", "세트")).clicked() {
                        self.sets.open = !self.sets.open;
                    }
                    if theme::tool(ui, self.timeline.open, "TimeLiner").clicked() {
                        self.timeline.open = !self.timeline.open;
                    }
                    tool_button(ui, Tool::Measure, actions);
                    tool_button(ui, Tool::Section, actions);
                    if theme::tool(ui, false, tr("New Sheet", "새 시트")).clicked() {
                        actions.push(Action::NewSheet);
                    }
                    if theme::tool(ui, false, tr("3D View", "3D 뷰")).clicked() {
                        actions.push(Action::OpenView(ViewId::ThreeD));
                    }
                    ui.menu_button(tr("Schedules", "일람표"), |ui| {
                        if ui.button(tr("Room", "룸")).clicked() {
                            actions.push(Action::OpenView(ViewId::RoomSchedule));
                            ui.close();
                        }
                        for c in Category::ALL {
                            if ui.button(c.label()).clicked() {
                                actions.push(Action::OpenView(ViewId::Schedule(c)));
                                ui.close();
                            }
                        }
                    });
                }
                Tab::Family => {
                    if theme::tool(ui, false, tr("Family Editor", "패밀리 편집기")).clicked() {
                        actions.push(Action::EditFamily);
                    }
                    if theme::tool(ui, false, tr("Load Family", "패밀리 로드")).clicked() {
                        actions.push(Action::LoadFamily);
                    }
                    if theme::tool(ui, self.library.open, tr("Library", "라이브러리")).clicked() {
                        self.library.open = !self.library.open;
                    }
                }
                Tab::Modify => {
                    for t in [
                        Tool::Select,
                        Tool::Move,
                        Tool::Copy,
                        Tool::Rotate,
                        Tool::Mirror,
                        Tool::Array,
                        Tool::Align,
                        Tool::Trim,
                        Tool::Extend,
                        Tool::Split,
                        Tool::Offset,
                        Tool::Match,
                    ] {
                        tool_button(ui, t, actions);
                    }
                    for (label, a) in [
                        (tr("Delete (DE)", "삭제 (DE)"), Action::Delete),
                        (tr("Copy to Clipboard (Ctrl+C)", "클립보드에 복사 (Ctrl+C)"), Action::Copy),
                        (tr("Paste (Ctrl+V)", "붙여넣기 (Ctrl+V)"), Action::PasteStart),
                        (tr("Pin (PN)", "고정 (PN)"), Action::Pin),
                        (tr("Unpin (UP)", "고정 해제 (UP)"), Action::Unpin),
                        (tr("Group (GP)", "그룹 (GP)"), Action::Group),
                        (tr("Ungroup (UG)", "그룹 해제 (UG)"), Action::Ungroup),
                        (tr("Hide (HH)", "숨기기 (HH)"), Action::Hide),
                        (tr("Isolate (HI)", "격리 (HI)"), Action::Isolate),
                        (tr("Reset Hidden (HR)", "숨김 해제 (HR)"), Action::Unhide),
                        (tr("Reveal Hidden (RH)", "숨긴 요소 보기 (RH)"), Action::RevealHidden),
                    ] {
                        if theme::tool(ui, false, label).clicked() {
                            actions.push(a);
                        }
                    }
                    if self.clipboard.is_some() {
                        ui.menu_button(tr("Paste to Level", "레벨에 붙여넣기"), |ui| {
                            for l in &self.project.levels {
                                if ui.button(&l.name).clicked() {
                                    actions.push(Action::PasteLevel(l.id));
                                    ui.close();
                                }
                            }
                        });
                    }
                }
            }
            if matches!(tool, Tool::Floor | Tool::Ceiling | Tool::Roof | Tool::Pad | Tool::Railing | Tool::FilledRegion | Tool::Cloud)
                || (tool == Tool::Stair && self.turned_stair)
            {
                ui.add_space(24.0);
                if ui.add(egui::Button::new(egui::RichText::new(tr("Finish", "완료")).color(Color32::WHITE)).fill(BLUE)).clicked() {
                    actions.push(Action::Finish);
                }
                if theme::tool(ui, false, tr("Cancel", "취소")).clicked() {
                    actions.push(Action::SetTool(Tool::Select));
                }
            }
        });
    }

    /// 유형 선택과 유형 특성 (같은 유형의 모든 객체에 적용)
    fn type_properties(&mut self, ui: &mut egui::Ui, category: Category, current: u64) -> u64 {
        let mut chosen = current;
        let label = |t: &FamilyType| format!("{} : {}", t.family, t.name);
        egui::ComboBox::from_id_salt("type").width(200.0).selected_text(self.project.ty(current).map(label).unwrap_or_default()).show_ui(
            ui,
            |ui| {
                for t in self.project.types_of(category) {
                    ui.selectable_value(&mut chosen, t.id, label(t));
                }
            },
        );
        let Some(mut t) = self.project.ty(chosen).cloned() else { return chosen };
        ui.collapsing(tr("Edit Type", "유형 편집"), |ui| {
            ui.horizontal(|ui| {
                ui.label(tr("Name", "이름"));
                ui.text_edit_singleline(&mut t.name);
            });
            let number = |ui: &mut egui::Ui, label: &str, v: &mut f64, lo: f64| {
                ui.horizontal(|ui| {
                    ui.label(label);
                    ui.add(crate::theme::length(v).range(lo..=20000.0).speed(5.0).update_while_editing(false));
                });
            };
            if t.source != 0 {
                ui.label(trf!("Width {:.0} / Height {:.0}", "폭 {:.0} / 높이 {:.0}", t.width, t.height));
                if category != Category::Component {
                    number(ui, tr("Default sill height", "기본 씰 높이"), &mut t.sill, 0.0);
                }
                ui.label(tr("Edit geometry in the Family Editor", "형상과 치수는 패밀리 편집기에서 수정"));
                return;
            }
            if matches!(category, Category::Door | Category::Window) {
                number(ui, tr("Width", "폭"), &mut t.width, 100.0);
                number(ui, tr("Height", "높이"), &mut t.height, 100.0);
                number(ui, tr("Default sill height", "기본 씰 높이"), &mut t.sill, 0.0);
            } else if category == Category::Beam {
                number(ui, tr("Width", "폭"), &mut t.width, 50.0);
                number(ui, tr("Depth", "춤"), &mut t.thickness, 50.0);
            } else if category == Category::Column {
                number(ui, tr("Width", "폭"), &mut t.width, 50.0);
                if t.family != ROUND_COLUMN {
                    number(ui, tr("Depth", "깊이"), &mut t.thickness, 50.0);
                }
            } else if t.family == CURTAIN {
                number(ui, tr("Grid spacing", "그리드 간격"), &mut t.width, 200.0);
            } else if t.source == 0 && t.family == model::LIGHT {
                number(ui, tr("Diameter", "지름"), &mut t.width, 50.0);
                number(ui, tr("Height", "높이"), &mut t.thickness, 10.0);
            } else if category == Category::Railing {
                let mut rail = t.rail.unwrap_or_default();
                number(ui, tr("Height", "높이"), &mut rail.height, 300.0);
                number(ui, tr("Post spacing", "기둥 간격"), &mut rail.spacing, 100.0);
                number(ui, tr("Rail width", "손잡이 폭"), &mut rail.rail_width, 10.0);
                number(ui, tr("Rail depth", "손잡이 두께"), &mut rail.rail_depth, 10.0);
                number(ui, tr("Post size", "기둥 크기"), &mut rail.post, 10.0);
                extras::rail_profile_ui(ui, &mut rail);
                if rail != t.rail.unwrap_or_default() {
                    t.rail = Some(rail);
                }
            } else if category == Category::Stair {
                number(ui, tr("Width", "폭"), &mut t.width, 600.0);
            } else if matches!(category, Category::Wall | Category::Floor | Category::Ceiling | Category::Roof) && !t.layers.is_empty() {
                ui.label(trf!("Thickness: {:.0} mm", "두께: {:.0} mm", t.thickness));
            } else {
                number(ui, tr("Thickness", "두께"), &mut t.thickness, 10.0);
            }
            if category == Category::Ceiling {
                number(ui, tr("Grid spacing (0: none)", "그리드 간격 (0: 없음)"), &mut t.grid, 0.0);
            }
            if matches!(category, Category::Wall | Category::Floor | Category::Ceiling | Category::Roof) && t.family != model::CURTAIN {
                layer_editor(ui, &mut t);
                if category == Category::Wall && t.layers.len() > 1 {
                    ui.checkbox(&mut t.wrap, tr("Wrap finishes at openings and ends", "개구부·끝에서 마감층 감싸기"));
                }
            }
            let mut save = false;
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("material library").selected_text(tr("Material library", "재료 라이브러리")).show_ui(
                    ui,
                    |ui| {
                        for m in extras::built_in_materials().iter().chain(&self.project.materials) {
                            if ui.selectable_label(false, &m.name).clicked() {
                                (t.color, t.pattern) = (Some(m.color), m.pattern);
                            }
                        }
                    },
                );
                save = ui
                    .button(tr("Save", "저장"))
                    .on_hover_text(tr("Add this color and pattern to the library", "지금 색과 무늬를 라이브러리에 저장"))
                    .clicked();
            });
            if let Some(color) = t.color.filter(|_| save) {
                let preset = extras::Preset { name: t.name.clone(), color, pattern: t.pattern };
                self.edit(|p| {
                    p.materials.retain(|m| m.name != preset.name);
                    p.materials.push(preset);
                });
            }
            let mut custom = t.color.is_some();
            ui.horizontal(|ui| {
                if ui.checkbox(&mut custom, tr("Material color", "재료 색")).changed() {
                    t.color = custom.then_some([200, 195, 185]);
                }
                if let Some(c) = &mut t.color {
                    ui.color_edit_button_srgb(c);
                }
            });
            let names = [tr("None", "없음"), tr("Brick", "벽돌"), tr("Tile", "타일"), tr("Wood", "나무"), tr("Concrete", "콘크리트")];
            egui::ComboBox::from_label(tr("Surface pattern", "표면 무늬")).selected_text(names[(t.pattern as usize).min(4)]).show_ui(
                ui,
                |ui| {
                    for (i, name) in names.iter().enumerate() {
                        ui.selectable_value(&mut t.pattern, i as u8, *name);
                    }
                },
            );
            if ui.button(tr("Duplicate Type", "유형 복제")).clicked() {
                let mut copy = t.clone();
                chosen = self.edit(|p| {
                    copy.id = p.take_id();
                    copy.name += " 2";
                    let id = copy.id;
                    p.types.push(copy);
                    id
                });
            }
        });
        if chosen == t.id && self.project.ty(t.id) != Some(&t) {
            self.edit(|p| {
                if let Some(old) = p.types.iter_mut().find(|o| o.id == t.id) {
                    *old = t;
                }
            });
        }
        chosen
    }

    /// 호스트 기반 객체의 호스트 표시, 다시 지정, 분리
    fn host_property(&mut self, ui: &mut egui::Ui, id: u64) {
        let kind = self.project.host_type(id);
        if !kind.needs_element() {
            return;
        }
        let current = self.project.hosting.get(&id).map(|h| h.host);
        let name = current
            .and_then(|h| self.project.element(h))
            .and_then(|e| self.project.ty(e.type_id))
            .map_or_else(|| tr("None", "없음").to_string(), |t| format!("{} : {}", t.family, t.name));
        ui.label(format!("{}: {name} ({})", tr("Host", "호스트"), kind.label()));
        ui.horizontal(|ui| {
            if ui.button(tr("Pick Host Below", "현재 위치에서 호스트 지정")).clicked() {
                let result = self.edit(|p| {
                    let Some(Kind::Component { level, position, .. }) = p.element(id).map(|e| e.kind.clone()) else { return None };
                    let host = p.find_host(id, level, position)?;
                    Some(p.attach_host(id, host))
                });
                match result {
                    Some(Ok(())) => {}
                    Some(Err(e)) => self.message = e,
                    None => self.message = tr("No suitable host here", "이 위치에 맞는 호스트가 없습니다").into(),
                }
            }
            if current.is_some() && ui.button(tr("Detach", "분리")).clicked() {
                self.edit(|p| p.detach_host(id));
            }
            // 호스트에서 떨어진 객체는 마지막 자세를 유지하며, 여기서 바로 세울 수 있다.
            if current.is_none() && self.project.tilts.contains_key(&id) && ui.button(tr("Make Upright", "수직으로 세우기")).clicked()
            {
                self.edit(|p| {
                    p.tilts.remove(&id);
                });
            }
        });
    }

    /// 선택한 객체의 공유 구성요소. 유형과 객체별 매개변수를 따로 정한다.
    /// 고른 하위 구성요소의 속성. 상위 객체의 위치와 형상은 바꾸지 않는다.
    fn part_properties(&mut self, ui: &mut egui::Ui, id: u64, path: &str) {
        let own = self.project.nested_values.get(&id).and_then(|m| m.get(path)).cloned().unwrap_or_default();
        let parent = self.project.element(id).and_then(|e| self.project.ty(e.type_id)).map(|t| format!("{} : {}", t.family, t.name));
        let parts = self.project.parts(id);
        let Some(p) = parts.iter().find(|p| p.path == path) else { return };
        let trail: Vec<String> = parts.iter().filter(|x| crate::nested::under(path, &x.path)).map(|x| x.nested.name.clone()).collect();
        let locked = self.project.part_locked(id, path);
        let def = p.family.types.iter().find(|t| t.name == p.type_name);
        let changed = p.family.with_instance(def, &own.values);
        let values = p.family.values(Some(&changed)).unwrap_or_default();
        // (이름, 값, 종류, 읽기 전용 사유)
        let params: Vec<(String, String, f64, family::ParamKind, Option<String>)> = p
            .family
            .params
            .iter()
            .map(|x| {
                let value = values.get(&x.name).copied().unwrap_or(x.value);
                let text = if x.kind.is_text() {
                    p.family.text_of(def, &x.name)
                } else {
                    format!("{}", (value / x.kind.scale() * 1000.0).round() / 1000.0)
                };
                let locked = match p.nested.links.iter().find(|l| l.0 == x.name) {
                    Some(l) => Some(trf!("linked: {}", "연결: {}", l.1)),
                    None if !x.formula.trim().is_empty() => Some(tr("formula", "수식").to_string()),
                    None if x.kind.is_text() || x.read_only || !p.family.is_instance(&x.name) => Some(tr("type", "유형").to_string()),
                    None => None,
                };
                (x.name.clone(), text, value, x.kind, locked)
            })
            .collect();
        let (name, family_name, category) = (p.nested.name.clone(), p.family.name.clone(), p.family.category.label());
        let (type_name, shared) = (p.type_name.clone(), p.nested.shared);
        let types: Vec<String> = p.family.types.iter().map(|t| t.name.clone()).collect();
        drop(parts);

        ui.label(parent.unwrap_or_default());
        if ui.button(tr("Select Parent (Esc)", "상위 객체 선택 (Esc)")).clicked() {
            self.part = None;
        }
        ui.separator();
        ui.strong(if crate::nested::is_copy(path) { format!("{name} ({})", tr("copy", "복사본")) } else { name });
        ui.label(format!("{family_name} ({category})"));
        ui.label(trf!("Path: {} [{path}]", "경로: {} [{path}]", trail.join(" / ")));
        ui.label(if shared {
            tr("Shared component", "공유 구성요소")
        } else {
            tr("Nested component (not shared)", "중첩 구성요소 (비공유)")
        });
        let mut value = own.clone();
        ui.horizontal(|ui| {
            ui.checkbox(&mut value.locked, tr("Locked", "잠금"));
            ui.checkbox(&mut value.hidden, tr("Hidden", "숨김"));
        });
        self.part_tools(ui, locked);
        ui.add_enabled_ui(!locked, |ui| {
            ui.push_id(("part", path), |ui| {
                let mut chosen = type_name.clone();
                ui.horizontal(|ui| {
                    ui.label(tr("Type", "유형"));
                    egui::ComboBox::from_id_salt("part_type").selected_text(&type_name).show_ui(ui, |ui| {
                        for t in &types {
                            ui.selectable_value(&mut chosen, t.clone(), t);
                        }
                    });
                });
                if chosen != type_name {
                    value.type_name = chosen;
                }
                for (param, text, current, kind, locked) in &params {
                    ui.horizontal(|ui| {
                        ui.label(param);
                        match locked {
                            Some(reason) => ui.label(format!("{text}  [{reason}]")),
                            None => {
                                let mut shown = current / kind.scale();
                                let response = ui.add(egui::DragValue::new(&mut shown).range(0.0..=100000.0).update_while_editing(false));
                                if response.changed() {
                                    value.values.insert(param.clone(), shown * kind.scale());
                                }
                                response
                            }
                        };
                    });
                }
                ui.label(tr("Offset in the parent family", "상위 패밀리 안에서 이동"));
                ui.horizontal(|ui| {
                    for (axis, prefix) in ["X ", "Y ", "Z "].into_iter().enumerate() {
                        ui.add(egui::DragValue::new(&mut value.offset[axis]).speed(5.0).prefix(prefix).update_while_editing(false));
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(tr("Rotation", "회전"));
                    ui.add(egui::DragValue::new(&mut value.turn).suffix("°").update_while_editing(false));
                });
                if own != Default::default() && ui.button(tr("Reset", "초기화")).clicked() {
                    value = Default::default();
                }
            });
        });
        if value != own {
            if let Err(e) = self.edit(|p| p.set_part_value(id, path, Some(value))) {
                self.message = e;
            }
        }
    }

    fn instance_parameters(&mut self, ui: &mut egui::Ui, id: u64) {
        let Some((family, def)) = self.project.element(id).and_then(|e| self.project.ty(e.type_id)).and_then(|t| {
            let family = &self.project.families.iter().find(|f| f.id == t.source)?.family;
            Some((family, family.types.iter().find(|d| d.name == t.name)))
        }) else {
            return;
        };
        let own = self.project.instance_values.get(&id).cloned().unwrap_or_default();
        let values = family.values(Some(&family.with_instance(def, &own))).unwrap_or_default();
        // (이름, 값, 종류, 객체별로 바꿨는지, 읽기 전용)
        let rows: Vec<(String, f64, family::ParamKind, bool, bool)> = family
            .params
            .iter()
            .filter(|p| !p.kind.is_text() && (family.is_instance(&p.name) || (p.instance && p.read_only)))
            .map(|p| {
                let value = values.get(&p.name).copied().unwrap_or(p.value);
                (p.name.clone(), value, p.kind, own.contains_key(&p.name), p.read_only)
            })
            .collect();
        let texts: Vec<(String, String)> = family
            .params
            .iter()
            .filter(|p| p.kind.is_text() && family.is_instance(&p.name))
            .map(|p| {
                let value = self.project.text_value(id, &p.name).map_or_else(|| family.text_of(def, &p.name), str::to_string);
                (p.name.clone(), value)
            })
            .collect();
        let mut change = None;
        for (name, value, kind, changed, read_only) in rows {
            ui.horizontal(|ui| {
                ui.label(&name);
                ui.add_enabled_ui(!read_only, |ui| {
                    if let Some(v) = editor::value_field(ui, ("instance", &name), kind, value) {
                        change = Some((name.clone(), Some(v)));
                    }
                });
                ui.label(kind.unit());
                if changed && ui.small_button(tr("Reset", "유형 값")).clicked() {
                    change = Some((name.clone(), None));
                }
            });
        }
        if let Some((name, value)) = change {
            if let Err(e) = self.edit(|p| p.set_instance_value(id, &name, value)) {
                self.message = e;
            }
        }
        for (name, value) in texts {
            self.text_field(ui, id, &name, &value);
        }
    }

    /// 문자 값 한 칸. 입력을 마치면 저장한다.
    fn text_field(&mut self, ui: &mut egui::Ui, id: u64, name: &str, value: &str) {
        let key = egui::Id::unique(("text value", id, name));
        let mut text = ui.data(|d| d.get_temp::<String>(key)).unwrap_or_else(|| value.to_string());
        let response = ui.horizontal(|ui| {
            ui.label(name);
            ui.text_edit_singleline(&mut text)
        });
        let response = response.inner;
        if response.has_focus() {
            ui.data_mut(|d| d.insert_temp(key, text));
            return;
        }
        ui.data_mut(|d| d.remove_temp::<String>(key));
        if response.lost_focus() && text != value {
            if let Err(e) = self.edit(|p| p.set_text(id, name, &text)) {
                self.message = e;
            }
        }
    }

    /// 프로젝트 매개변수의 값 입력과 추가·삭제
    fn project_parameters(&mut self, ui: &mut egui::Ui, id: u64) {
        let Some(category) = self.project.element(id).map(|e| self.project.category_of(e)) else { return };
        ui.collapsing(tr("Project Parameters", "프로젝트 매개변수"), |ui| {
            let list: Vec<(String, String)> = self
                .project
                .project_params
                .iter()
                .filter(|p| p.applies(category))
                .map(|p| (p.name.clone(), self.project.text_value(id, &p.name).unwrap_or_default().to_string()))
                .collect();
            let mut remove = None;
            for (name, value) in list {
                ui.horizontal(|ui| {
                    self.text_field(ui, id, &name, &value);
                    if ui.small_button("×").on_hover_text(tr("Remove from project", "프로젝트에서 삭제")).clicked() {
                        remove = Some(name.clone());
                    }
                });
            }
            if let Some(name) = remove {
                self.edit(|p| p.remove_project_param(&name));
            }
            let key = egui::Id::unique("new project parameter");
            let (mut name, mut kind, mut all) = ui.data(|d| d.get_temp::<(String, family::ParamKind, bool)>(key)).unwrap_or((
                String::new(),
                family::ParamKind::Text,
                false,
            ));
            ui.separator();
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut name).hint_text(tr("New parameter name", "새 파라미터 이름")).desired_width(120.0));
                egui::ComboBox::from_id_salt("project param kind").selected_text(kind.label()).show_ui(ui, |ui| {
                    for k in family::ParamKind::ALL {
                        ui.selectable_value(&mut kind, k, k.label());
                    }
                });
            });
            let mut add = false;
            ui.horizontal(|ui| {
                ui.checkbox(&mut all, tr("All categories", "모든 분류"));
                add = ui.add_enabled(!name.trim().is_empty(), egui::Button::new(tr("Add", "추가"))).clicked();
            });
            if add {
                let categories = if all { vec![] } else { vec![category] };
                match self.edit(|p| p.add_project_param(&name, kind, categories)) {
                    Ok(()) => name.clear(),
                    Err(e) => self.message = e,
                }
            }
            ui.data_mut(|d| d.insert_temp(key, (name, kind, all)));
        });
    }

    /// 3D·입면·단면에 뷰 필터 색을 입힌다. 선택한 객체는 선택 색을 유지한다.
    fn filter_paint(&self) -> Option<view::Paint> {
        let colors: std::collections::HashMap<u64, [f32; 3]> = self
            .project
            .filter_colors(&self.view_key()?)
            .into_iter()
            .filter(|(id, _)| !self.selection.contains(id))
            .map(|(id, c)| (id, c.map(|v| f32::from(v) / 255.0)))
            .collect();
        (!colors.is_empty()).then_some(view::Paint { colors, dim: false })
    }

    /// 선택한 객체의 공정을 한 번에 바꾼다.
    fn phase_property(&mut self, ui: &mut egui::Ui) {
        let ids: Vec<u64> = self.selection.iter().copied().filter(|id| self.project.element(*id).is_some()).collect();
        let Some(&first) = ids.first() else { return };
        let current = self.project.phase_of(first);
        let mixed = ids.iter().any(|&id| self.project.phase_of(id) != current);
        let mut chosen = None;
        ui.horizontal(|ui| {
            ui.label(tr("Phase", "공정"));
            let text = if mixed { tr("Varies", "여러 값") } else { phase::label(current) };
            egui::ComboBox::from_id_salt("element phase").selected_text(text).show_ui(ui, |ui| {
                for p in [None, Some(phase::Phase::Existing), Some(phase::Phase::Demolished)] {
                    if ui.selectable_label(!mixed && current == p, phase::label(p)).clicked() {
                        chosen = Some(p);
                    }
                }
            });
        });
        if let Some(p) = chosen {
            self.edit(|project| project.set_phase(&ids, p));
        }
    }

    fn properties(&mut self, ui: &mut egui::Ui) {
        ui.heading(tr("Properties", "특성"));
        if self.tool == Tool::Sculpt {
            ui.label(tr("Terrain brush", "지형 브러시"));
            ui.horizontal_wrapped(|ui| {
                for (mode, label) in [
                    (Brush::Raise, tr("Raise", "올리기")),
                    (Brush::Lower, tr("Lower", "내리기")),
                    (Brush::Flatten, tr("Flatten", "평탄화")),
                    (Brush::Smooth, tr("Smooth", "부드럽게")),
                ] {
                    ui.selectable_value(&mut self.brush, mode, label);
                }
            });
            ui.add(egui::Slider::new(&mut self.brush_radius, 2000.0..=40000.0).text(tr("Radius (mm)", "반지름 (mm)")));
            ui.add(egui::Slider::new(&mut self.brush_strength, 1.0..=10.0).text(tr("Strength", "세기")));
            ui.separator();
            ui.label(tr("Generate", "자동 생성"));
            ui.horizontal(|ui| {
                ui.label(tr("Seed", "시드"));
                ui.add(egui::DragValue::new(&mut self.seed));
            });
            ui.horizontal_wrapped(|ui| {
                for (kind, label) in [
                    (Landform::Hills, tr("Hills", "구릉")),
                    (Landform::Mountain, tr("Mountain", "산")),
                    (Landform::Plain, tr("Plain", "평야")),
                    (Landform::Coast, tr("Coast", "해안")),
                ] {
                    ui.selectable_value(&mut self.landform, kind, label);
                }
            });
            ui.horizontal(|ui| {
                ui.label(tr("Height range", "높낮이"));
                ui.add(crate::theme::length(&mut self.amplitude).range(0.0..=50000.0).speed(100.0));
            });
            ui.horizontal(|ui| {
                if ui.button(tr("Regenerate", "다시 생성")).clicked() {
                    let terrain = Terrain::landform(self.seed, self.amplitude, self.landform);
                    self.edit(|p| p.terrain = Some(terrain));
                }
                if ui.button(tr("Delete terrain", "지형 삭제")).clicked() {
                    self.edit(|p| p.terrain = None);
                    self.tool = Tool::Select;
                }
            });
            if let Some((sea, hidden)) = self.project.terrain.as_ref().map(|t| (t.sea, t.hidden.clone())) {
                let mut water = sea.is_some();
                let mut level = sea.unwrap_or(0.0);
                let mut changed = ui.checkbox(&mut water, tr("Sea level", "해수면")).changed();
                if water {
                    let field = crate::theme::length(&mut level).range(-100000.0..=100000.0).speed(100.0);
                    changed |= ui.add(field.update_while_editing(false)).changed();
                }
                if changed {
                    self.edit(|p| {
                        if let Some(t) = &mut p.terrain {
                            t.sea = water.then_some(level);
                        }
                    });
                }
                // 청크 켜기/끄기. 북쪽 행이 위에 온다.
                ui.collapsing(tr("Chunks", "청크"), |ui| {
                    for cy in (0..terrain::CHUNKS).rev() {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            for cx in 0..terrain::CHUNKS {
                                let index = cy * terrain::CHUNKS + cx;
                                let mut shown = !hidden.contains(&index);
                                if ui.checkbox(&mut shown, "").changed() {
                                    self.edit(|p| {
                                        if let Some(t) = &mut p.terrain {
                                            if shown {
                                                t.hidden.remove(&index);
                                            } else {
                                                t.hidden.insert(index);
                                            }
                                        }
                                    });
                                }
                            }
                        });
                    }
                });
            }
            return;
        }
        if self.tool == Tool::Offset {
            ui.horizontal(|ui| {
                ui.label(tr("Offset distance", "간격띄우기 거리"));
                ui.add(crate::theme::length(&mut self.offset_distance).range(10.0..=100000.0).speed(10.0));
            });
            return;
        }
        if self.tool == Tool::Opening {
            ui.checkbox(&mut self.shaft, tr("Shaft (all levels)", "샤프트(모든 층)"));
            return;
        }
        if self.tool == Tool::Copy {
            ui.checkbox(&mut self.copy_multiple, tr("Multiple", "연속 복사"));
            return;
        }
        if self.tool == Tool::Array {
            ui.horizontal(|ui| {
                ui.label(tr("Total count", "전체 개수"));
                ui.add(egui::DragValue::new(&mut self.array_count).range(2..=100));
            });
            return;
        }
        if let Some(category) = self.tool.category() {
            ui.label(trf!("New {}", "새 {}", category.label()));
            let i = category as usize;
            // 언로드·실행 취소로 없어진 유형이 골라져 있으면 첫 유형으로 바꾼다.
            if self.project.ty(self.chosen[i]).is_none() {
                self.chosen[i] = self.project.types_of(category).next().map_or(0, |t| t.id);
            }
            self.chosen[i] = self.type_properties(ui, category, self.chosen[i]);
            if matches!(self.tool, Tool::Wall | Tool::Floor | Tool::Ceiling | Tool::Roof | Tool::Pad) {
                let before = self.draw;
                ui.horizontal(|ui| {
                    ui.label(tr("Draw", "그리기"));
                    for (mode, label) in
                        [(DrawMode::Line, tr("Line", "직선")), (DrawMode::Arc, tr("Arc", "호")), (DrawMode::Circle, tr("Circle", "원"))]
                    {
                        ui.selectable_value(&mut self.draw, mode, label);
                    }
                });
                if self.draw != before {
                    self.points.clear();
                    self.arc_end = None;
                }
            }
            if self.tool == Tool::Stair {
                let before = self.turned_stair;
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.turned_stair, false, tr("Straight", "직선"));
                    ui.selectable_value(&mut self.turned_stair, true, tr("With landings", "꺾임 (참)"));
                });
                if before != self.turned_stair {
                    self.points.clear();
                }
            }
            if self.tool == Tool::Wall {
                egui::ComboBox::from_id_salt("location").selected_text(self.location.label()).show_ui(ui, |ui| {
                    for l in LocationLine::ALL {
                        ui.selectable_value(&mut self.location, l, l.label());
                    }
                });
                let mut fixed = self.wall_height.is_some();
                if ui.checkbox(&mut fixed, tr("Set height (off: up to next level)", "높이 직접 지정 (해제: 위 레벨까지)")).changed()
                {
                    self.wall_height = fixed.then_some(3000.0);
                }
                if let Some(h) = &mut self.wall_height {
                    ui.add(crate::theme::length(h).range(100.0..=50000.0));
                }
            }
            return;
        }
        self.phase_property(ui);
        if let [id] = self.selection[..] {
            if self.project.link_object(id).is_some() {
                self.link_properties(ui, id);
                return;
            }
        }
        if self.selection.len() > 1 {
            ui.label(trf!("{} selected", "{}개 선택", self.selection.len()));
            self.selection_filter(ui);
            return;
        }
        self.check_part();
        if let Some((id, path)) = self.part.clone() {
            if self.part_more.is_empty() {
                self.part_properties(ui, id, &path);
            } else {
                self.parts_properties(ui, id);
            }
            self.component_tree(ui, id);
            return;
        }
        if let Some(&id) = self.selection.first() {
            if let Some(mut grid) = self.project.grids.iter().find(|g| g.id == id).cloned() {
                ui.label(tr("Grid", "그리드"));
                ui.horizontal(|ui| {
                    ui.label(tr("Name", "이름"));
                    let grids = &self.project.grids;
                    let taken = |name: &str| grids.iter().any(|g| g.id != id && g.name == name);
                    if let Some(name) = feel::name_field(ui, ("grid", id), &grid.name, taken) {
                        grid.name = name;
                    }
                });
                self.edit(|p| {
                    if let Some(g) = p.grids.iter_mut().find(|g| g.id == id) {
                        *g = grid;
                    }
                });
                return;
            }
            if let Some(mut x) = self.project.sections.iter().find(|x| x.id == id).cloned() {
                ui.label(tr("Section", "단면"));
                ui.horizontal(|ui| {
                    ui.label(tr("Name", "이름"));
                    let sections = &self.project.sections;
                    let taken = |name: &str| sections.iter().any(|s| s.id != id && s.name == name);
                    if let Some(name) = feel::name_field(ui, ("section", id), &x.name, taken) {
                        x.name = name;
                    }
                });
                if ui.button(tr("Flip direction", "방향 반전")).clicked() {
                    std::mem::swap(&mut x.a, &mut x.b);
                }
                if self.view != ViewId::Section(id) && ui.button(tr("Open view", "뷰 열기")).clicked() {
                    self.open_view(ViewId::Section(id));
                }
                self.edit(|p| {
                    if let Some(old) = p.sections.iter_mut().find(|o| o.id == id) {
                        *old = x;
                    }
                });
                return;
            }
            if let Some(d) = self.project.dimensions.iter().find(|d| d.id == id) {
                ui.label(trf!("Dimension: {}", "치수: {}", d.label().1));
                return;
            }
            if let Some(mut r) = self.project.rooms.iter().find(|r| r.id == id).cloned() {
                ui.label(tr("Room", "룸"));
                ui.horizontal(|ui| {
                    ui.label(tr("Name", "이름"));
                    ui.text_edit_singleline(&mut r.name);
                });
                match annotate::room_boundary(&self.project, r.level, r.position) {
                    Some(b) => ui.label(trf!("Area: {:.2} m²", "면적: {:.2} m²", polygon_area(&b) / 1e6)),
                    None => ui.label(tr("Not enclosed", "닫히지 않음")),
                };
                if r.tag != DVec2::ZERO && ui.button(tr("Reset Tag Position", "태그 위치 초기화")).clicked() {
                    r.tag = DVec2::ZERO;
                }
                self.edit(|p| {
                    if let Some(old) = p.rooms.iter_mut().find(|o| o.id == id) {
                        *old = r;
                    }
                });
                return;
            }
            let Some(mut e) = self.project.element(id).cloned() else { return };
            let category = self.project.category_of(&e);
            ui.label(category.label());
            let type_id = self.type_properties(ui, category, e.type_id);
            // 유형 편집 후의 최신 상태에서 인스턴스 특성을 수정한다.
            let Some(latest) = self.project.element(id).cloned() else { return };
            e = latest;
            e.type_id = type_id;
            ui.separator();
            ui.label(tr("Instance properties", "인스턴스 특성"));
            // 고정한 객체는 값을 바꿀 수 없다.
            if self.project.pinned.contains(&id) {
                ui.disable();
            }
            let levels = self.project.levels.clone();
            let level_combo = |ui: &mut egui::Ui, label: &str, value: &mut u64| {
                ui.horizontal(|ui| {
                    ui.label(label);
                    let name = levels.iter().find(|l| l.id == *value).map_or("", |l| l.name.as_str());
                    egui::ComboBox::from_id_salt(label).selected_text(name).show_ui(ui, |ui| {
                        for l in &levels {
                            ui.selectable_value(value, l.id, &l.name);
                        }
                    });
                });
            };
            let number = |ui: &mut egui::Ui, label: &str, v: &mut f64| {
                ui.horizontal(|ui| {
                    ui.label(label);
                    ui.add(crate::theme::length(v).speed(10.0).update_while_editing(false));
                });
            };
            match &mut e.kind {
                Kind::Wall { a, b, location, base, base_offset, top, bulge: _ } => {
                    egui::ComboBox::from_id_salt("location").selected_text(location.label()).show_ui(ui, |ui| {
                        for l in LocationLine::ALL {
                            ui.selectable_value(location, l, l.label());
                        }
                    });
                    level_combo(ui, tr("Base Constraint", "베이스 구속"), base);
                    number(ui, tr("Base Offset", "베이스 간격띄우기"), base_offset);
                    let mut connected = matches!(top, WallTop::Level { .. });
                    if ui.checkbox(&mut connected, tr("Top constrained to level", "상단을 레벨에 구속")).changed() {
                        *top = if connected {
                            WallTop::Level { level: levels.last().map_or(*base, |l| l.id), offset: 0.0 }
                        } else {
                            WallTop::Unconnected(3000.0)
                        };
                    }
                    match top {
                        WallTop::Level { level, offset } => {
                            level_combo(ui, tr("Top Constraint", "상단 구속"), level);
                            number(ui, tr("Top Offset", "상단 간격띄우기"), offset);
                        }
                        WallTop::Unconnected(h) => number(ui, tr("Height", "높이"), h),
                    }
                    ui.label(trf!("Length: {} {}", "길이: {} {}", model::format_length(a.distance(*b)), model::unit().1));
                }
                Kind::Opening { sill, flip, hand, .. } => {
                    number(ui, tr("Sill Height", "씰 높이"), sill);
                    ui.checkbox(flip, tr("Flip facing (Space)", "안팎 반전 (Space)"));
                    ui.checkbox(hand, tr("Flip hand", "좌우 반전"));
                }
                Kind::Component { level, offset, position: _, angle } | Kind::Column { level, offset, position: _, angle } => {
                    level_combo(ui, tr("Level", "레벨"), level);
                    number(ui, tr("Height Offset", "높이 간격띄우기"), offset);
                    ui.horizontal(|ui| {
                        ui.label(tr("Revolve", "회전"));
                        let mut degrees = angle.to_degrees();
                        if ui.add(egui::DragValue::new(&mut degrees).suffix("°").update_while_editing(false)).changed() {
                            *angle = degrees.to_radians();
                        }
                    });
                }
                Kind::Railing { level, offset, points } => {
                    level_combo(ui, tr("Level", "레벨"), level);
                    number(ui, tr("Height Offset", "높이 간격띄우기"), offset);
                    ui.label(trf!(
                        "Length: {} {}",
                        "길이: {} {}",
                        model::format_length(points.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>()),
                        model::unit().1
                    ));
                }
                Kind::Beam { level, offset, a, b } => {
                    level_combo(ui, tr("Reference Level", "참조 레벨"), level);
                    number(ui, tr("Height Offset", "높이 간격띄우기"), offset);
                    ui.label(trf!("Length: {} {}", "길이: {} {}", model::format_length(a.distance(*b)), model::unit().1));
                }
                Kind::Stair { level, offset, .. } => {
                    level_combo(ui, tr("Base Level", "베이스 레벨"), level);
                    number(ui, tr("Height Offset", "높이 간격띄우기"), offset);
                    let (n, riser) = self.project.stair_steps(*level);
                    ui.label(trf!("Risers: {n} x {riser:.1} mm / Tread {:.0}", "챌판: {n} x {riser:.1} mm / 디딤판 {:.0}", TREAD));
                }
                Kind::Roof { level, offset, points, slope, gables } => {
                    level_combo(ui, tr("Level", "레벨"), level);
                    number(ui, tr("Height Offset", "높이 간격띄우기"), offset);
                    ui.horizontal(|ui| {
                        ui.label(tr("Slope", "경사"));
                        ui.add(egui::DragValue::new(slope).range(0.0..=75.0).speed(0.5).suffix("°").update_while_editing(false));
                    });
                    if *slope > 0.0 {
                        if roof::build(points, *slope, gables).is_none() {
                            ui.label(tr(
                                "A sloped roof needs a convex or right-angled boundary with sloped edges on opposite sides.",
                                "경사 지붕은 볼록하거나 직각으로 꺾인 경계와, 마주 보는 쪽의 경사 변이 필요합니다.",
                            ));
                        }
                        ui.label(tr("Edges that define slope", "경사를 만드는 변"));
                        for i in 0..points.len() {
                            let d = points[(i + 1) % points.len()] - points[i];
                            let side = if d.x.abs() >= d.y.abs() {
                                if d.x > 0.0 { tr("East-going", "동쪽 방향") } else { tr("West-going", "서쪽 방향") }
                            } else if d.y > 0.0 {
                                tr("North-going", "북쪽 방향")
                            } else {
                                tr("South-going", "남쪽 방향")
                            };
                            let mut on = !gables.contains(&i);
                            if ui.checkbox(&mut on, format!("{}: {side} {:.0} mm", i + 1, d.length())).changed() {
                                gables.retain(|g| *g != i);
                                if !on {
                                    gables.push(i);
                                }
                            }
                        }
                    }
                    ui.label(trf!("Area: {:.2} m²", "면적: {:.2} m²", polygon_area(points).abs() / 1e6));
                }
                Kind::Floor { level, offset, points } | Kind::Pad { level, offset, points } => {
                    level_combo(ui, tr("Level", "레벨"), level);
                    number(ui, tr("Height Offset", "높이 간격띄우기"), offset);
                    ui.label(trf!("Area: {:.2} m²", "면적: {:.2} m²", polygon_area(points).abs() / 1e6));
                }
            }
            self.edit(|p| p.replace_element(e));
            self.instance_parameters(ui, id);
            self.host_property(ui, id);
            self.component_tree(ui, id);
            self.project_parameters(ui, id);
            self.slope_and_panels(ui, id);
            self.identity_data(ui, id);
            if matches!(self.project.element(id).map(|e| &e.kind), Some(Kind::Wall { .. })) {
                for (end, label) in [(0, tr("Join at start", "시작점 결합")), (1, tr("Join at end", "끝점 결합"))] {
                    let mut allow = !self.project.unjoined.contains(&(id, end));
                    if ui.checkbox(&mut allow, label).changed() {
                        self.edit(|p| p.set_joinable(id, end, allow));
                    }
                }
            }
            if matches!(self.project.element(id).map(|e| &e.kind), Some(Kind::Wall { .. })) {
                if self.project.attached.contains_key(&id) {
                    if ui.button(tr("Detach Top", "상단 분리")).clicked() {
                        self.edit(|p| p.detach_from_roof(id));
                    }
                } else if ui.button(tr("Attach Top to Roof", "상단을 지붕에 부착")).clicked() && !self.edit(|p| p.attach_to_roof(id))
                {
                    self.message = tr("No roof covers this wall", "이 벽을 덮는 지붕이 없습니다").into();
                }
            }
            return;
        }
        if let ViewId::Sheet(id) = self.view {
            self.sheet_properties(ui, id);
        }
        if let ViewId::Plan(level, _) = self.view {
            let mut remove = None;
            let mut changed = None;
            for u in self.project.underlays.iter().filter(|u| u.level == level) {
                ui.horizontal(|ui| {
                    ui.label(trf!("Underlay: {}", "밑그림: {}", u.name));
                    if ui.button("×").clicked() {
                        remove = Some(u.id);
                    }
                });
                let (old, mut center, mut angle, mut front) = (u.center(), u.center(), u.angle, u.front);
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut center.x).speed(10.0).prefix("X "));
                    ui.add(egui::DragValue::new(&mut center.y).speed(10.0).prefix("Y "));
                    ui.add(egui::DragValue::new(&mut angle).suffix("°"));
                });
                ui.checkbox(&mut front, tr("Foreground", "모델 위에 표시"));
                if center != old || angle != u.angle || front != u.front {
                    changed = Some((u.id, center, angle, front));
                }
            }
            if let Some((id, center, angle, front)) = changed {
                self.edit(|p| {
                    if let Some(u) = p.underlays.iter_mut().find(|u| u.id == id) {
                        u.place(center, angle);
                        u.front = front;
                    }
                });
            }
            if let Some(id) = remove {
                self.edit(|p| p.underlays.retain(|u| u.id != id));
            }
        }
        self.link_list(ui);
        if self.selection.iter().any(|id| self.project.pinned.contains(id)) {
            ui.label(tr("Pinned (UP to unpin)", "고정됨 (UP으로 해제)"));
        }
        if let [id] = self.selection[..] {
            if let Some(mut note) = self.project.notes.iter().find(|n| n.id == id).cloned() {
                ui.label(tr("Text", "문자"));
                ui.text_edit_multiline(&mut note.text);
                ui.horizontal(|ui| {
                    ui.label(tr("Height", "글자 높이"));
                    ui.add(crate::theme::length(&mut note.height).range(50.0..=5000.0).speed(5.0));
                });
                self.edit(|p| {
                    if let Some(old) = p.notes.iter_mut().find(|n| n.id == id) {
                        *old = note;
                    }
                });
                return;
            }
        }
        if let [id] = self.selection[..] {
            if let Some(e) = self.project.element(id) {
                if let Kind::Stair { level, start, end, .. } = e.kind {
                    if self.project.ty(e.type_id).is_some_and(|t| t.family == RAMP) {
                        let ratio = start.distance(end) / self.project.rise(level);
                        ui.label(trf!("Slope 1 : {ratio:.1}", "경사 1 : {ratio:.1}"));
                        if ratio < 12.0 {
                            ui.colored_label(Color32::from_rgb(255, 159, 10), tr("Steeper than 1 : 12", "1 : 12보다 가파릅니다"));
                        }
                    }
                }
            }
        }
        // 선택이 없으면 현재 뷰의 특성
        if let ViewId::Plan(level, variant) = self.view {
            if let Some(mut l) = self.project.level(level).cloned() {
                ui.label(tr("Level of this plan view", "평면 뷰의 레벨"));
                ui.horizontal(|ui| {
                    ui.label(tr("Name", "이름"));
                    let levels = &self.project.levels;
                    let taken = |name: &str| levels.iter().any(|o| o.id != level && o.name == name);
                    if let Some(name) = feel::name_field(ui, ("level", level), &l.name, taken) {
                        l.name = name;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(tr("Elevation", "입면도"));
                    ui.add(crate::theme::length(&mut l.elevation).speed(10.0).update_while_editing(false));
                });
                self.edit(|p| {
                    if let Some(old) = p.levels.iter_mut().find(|o| o.id == level) {
                        *old = l;
                    }
                    p.levels.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
                });
                self.view_properties(ui, level, variant);
            }
        }
    }

    /// 평면 뷰의 이름·축척·절단 높이·자르기 영역, 복제와 삭제
    fn view_properties(&mut self, ui: &mut egui::Ui, level: u64, variant: u64) {
        let old = self.project.plan_settings(level, variant);
        let mut view = old.clone();
        ui.separator();
        if variant != 0 {
            ui.horizontal(|ui| {
                ui.label(tr("View name", "뷰 이름"));
                let views = &self.project.plan_views;
                let taken = |name: &str| views.iter().any(|v| !(v.level == level && v.id == variant) && v.name == name);
                if let Some(name) = feel::name_field(ui, ("plan view", variant), &view.name, taken) {
                    view.name = name;
                }
            });
        }
        ui.horizontal(|ui| {
            ui.label(tr("Scale 1:", "축척 1:"));
            ui.add(egui::DragValue::new(&mut view.scale).range(1.0..=5000.0).update_while_editing(false));
        });
        ui.horizontal(|ui| {
            ui.label(tr("Cut plane", "절단 높이"));
            ui.add(crate::theme::length(&mut view.cut).range(0.0..=100000.0).speed(10.0).update_while_editing(false));
        });
        ui.checkbox(&mut view.color_fill, tr("Color fill rooms", "룸 색 채우기"));
        let key = format!("plan{level}-{variant}");
        let mut settings = self.project.view_settings.get(&key).copied().unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label(tr("Phase filter", "공정 필터"));
            if phase_choice(ui, ("plan phase", &key), &mut settings.phase) {
                self.edit(|p| p.view_settings.insert(key.clone(), settings));
            }
        });
        let mut cropped = view.crop.is_some();
        if ui.checkbox(&mut cropped, tr("Crop Region", "자르기 영역")).changed() {
            view.crop = cropped.then(|| {
                let points = self.project.prisms();
                let points = points.iter().flat_map(|s| s.poly.iter().copied());
                let (lo, hi) = points.fold((DVec2::splat(f64::MAX), DVec2::splat(f64::MIN)), |(lo, hi), p| (lo.min(p), hi.max(p)));
                if lo.x > hi.x {
                    [DVec2::splat(-10000.0), DVec2::splat(10000.0)]
                } else {
                    [lo - DVec2::splat(1000.0), hi + DVec2::splat(1000.0)]
                }
            });
        }
        if let Some([lo, hi]) = &mut view.crop {
            for (label, low, high) in [("X", &mut lo.x, &mut hi.x), ("Y", &mut lo.y, &mut hi.y)] {
                ui.horizontal(|ui| {
                    ui.label(label);
                    ui.add(egui::DragValue::new(low).speed(20.0).range(f64::MIN..=*high));
                    ui.add(egui::DragValue::new(high).speed(20.0).range(*low..=f64::MAX));
                });
            }
        }
        if view != old {
            self.edit(|p| p.set_plan_settings(view));
        }
        if ui.button(tr("Duplicate View", "뷰 복제")).clicked() {
            let id = self.edit(|p| p.duplicate_plan(level, variant));
            self.open_view(ViewId::Plan(level, id));
        }
        if variant != 0 && ui.button(tr("Delete View", "뷰 삭제")).clicked() {
            self.edit(|p| p.plan_views.retain(|v| v.id != variant));
            self.tabs.retain(|t| *t != ViewId::Plan(level, variant));
            self.open_view(ViewId::Plan(level, 0));
        }
    }

    fn view_name(&self, v: ViewId) -> String {
        match v {
            ViewId::Plan(l, v) => {
                let name = self.project.plan_settings(l, v).name;
                let name = if name.is_empty() { self.project.level(l).map_or_else(|| "?".to_string(), |l| l.name.clone()) } else { name };
                trf!("Plan: {}", "평면: {}", name)
            }
            ViewId::ThreeD => "3D".into(),
            ViewId::Elevation(i) => elevation_names()[i].into(),
            ViewId::Section(id) => self.project.sections.iter().find(|s| s.id == id).map_or_else(|| "?".into(), |s| s.name.clone()),
            ViewId::Schedule(c) => trf!("Schedule: {}", "일람표: {}", c.label()),
            ViewId::RoomSchedule => tr("Schedule: Rooms", "일람표: 룸").into(),
            ViewId::Takeoff => tr("Material Takeoff", "재료 물량").into(),
            ViewId::Sheet(id) => {
                self.project.sheets.iter().find(|s| s.id == id).map_or_else(|| "?".into(), |s| format!("{} {}", s.number, s.name))
            }
        }
    }

    fn browser(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.heading(tr("Project Browser", "프로젝트 탐색기"));
        ui.add(egui::TextEdit::singleline(&mut self.browser_search).hint_text(tr("Search", "검색")).desired_width(f32::INFINITY));
        ui.checkbox(&mut self.browser_sort, tr("Sort by name", "이름순 정렬"));
        let query = self.browser_search.trim().to_lowercase();
        let found = |name: &str| query.is_empty() || name.to_lowercase().contains(&query);
        let sort = self.browser_sort;
        // 검색 중에는 모든 묶음을 펼친다.
        let open = (!query.is_empty()).then_some(true);
        let mut renaming = self.renaming.take();
        let mut renamed = None;
        let mut command = None;
        let (mut moved, mut filed) = (None::<(String, String)>, None::<(String, Option<String>)>);
        let folders = self.project.folders.clone();
        let mut item = |ui: &mut egui::Ui, v: ViewId, name: String| {
            if !found(&name) {
                return;
            }
            if let Some((_, text)) = renaming.as_mut().filter(|r| r.0 == v) {
                let response = ui.text_edit_singleline(text);
                if response.lost_focus() {
                    if !ui.input(|i| i.key_pressed(Key::Escape)) {
                        renamed = Some((v, text.clone()));
                    }
                    renaming = None;
                } else {
                    response.request_focus();
                }
                return;
            }
            let label = ui.selectable_label(self.view == v, name);
            // 시트를 열어 둔 상태에서는 뷰를 끌어다 놓을 수 있다.
            if matches!(self.view, ViewId::Sheet(_)) {
                let view = match v {
                    ViewId::Plan(level, 0) => Some(SheetView::Plan(level)),
                    ViewId::Plan(level, variant) => Some(SheetView::PlanCopy(level, variant)),
                    ViewId::Elevation(i) => Some(SheetView::Elevation(i)),
                    ViewId::Section(id) => Some(SheetView::Section(id)),
                    ViewId::Schedule(c) => Some(SheetView::Schedule(c)),
                    ViewId::RoomSchedule => Some(SheetView::RoomSchedule),
                    ViewId::Takeoff => Some(SheetView::Takeoff),
                    _ => None,
                };
                if let Some(view) = view {
                    label.interact(egui::Sense::click_and_drag()).dnd_set_drag_payload(view);
                }
            }
            let order_key = match v {
                ViewId::Plan(level, variant) if variant != 0 => Some(format!("plan{level}-{variant}")),
                ViewId::Section(id) => Some(format!("sec{id}")),
                ViewId::Sheet(id) => Some(format!("sheet{id}")),
                _ => None,
            };
            if let Some(key) = &order_key {
                // 시트를 연 상태에서 뷰를 끄는 것은 시트 배치용이다.
                if !matches!(self.view, ViewId::Sheet(_)) || matches!(v, ViewId::Sheet(_)) {
                    label.interact(egui::Sense::click_and_drag()).dnd_set_drag_payload(BrowserDrag(key.clone()));
                }
                if let Some(from) = label.dnd_release_payload::<BrowserDrag>() {
                    moved = Some((from.0.clone(), key.clone()));
                }
                if let Some(folder) = folders.get(key) {
                    label.context_menu(|ui| {
                        if ui.button(tr("Remove from Folder", "폴더에서 빼기")).clicked() {
                            filed = Some((key.clone(), None));
                            ui.close();
                        }
                        ui.label(folder);
                    });
                }
            }
            if label.clicked() {
                actions.push(Action::OpenView(v));
            }
            if let Some(current) = self.editable_name(v) {
                label.context_menu(|ui| {
                    if ui.button(tr("Rename", "이름 바꾸기")).clicked() {
                        renaming = Some((v, current));
                        ui.close();
                    }
                    if matches!(v, ViewId::Plan(..)) && ui.button(tr("Duplicate View", "뷰 복제")).clicked() {
                        command = Some((v, false));
                        ui.close();
                    }
                    if let Some(key) = &order_key {
                        if ui.button(tr("Move to New Folder", "새 폴더에 넣기")).clicked() {
                            filed = Some((key.clone(), Some(self.project.new_folder_name())));
                            ui.close();
                        }
                        if folders.contains_key(key) && ui.button(tr("Remove from Folder", "폴더에서 빼기")).clicked() {
                            filed = Some((key.clone(), None));
                            ui.close();
                        }
                    }
                    // 레벨의 기본 평면도는 지우지 않는다.
                    if !matches!(v, ViewId::Plan(_, 0)) && ui.button(tr("Delete", "삭제")).clicked() {
                        command = Some((v, true));
                        ui.close();
                    }
                });
            }
        };
        egui::CollapsingHeader::new(tr("Floor Plans", "평면도")).open(open).show(ui, |ui| {
            let mut levels: Vec<&model::Level> = self.project.levels.iter().collect();
            if sort {
                levels.sort_by_key(|l| l.name.to_lowercase());
            }
            for l in levels {
                item(ui, ViewId::Plan(l.id, 0), self.view_name(ViewId::Plan(l.id, 0)).replacen(tr("Plan: ", "평면: "), "", 1));
                let mut copies: Vec<&model::PlanView> = self.project.plan_views.iter().filter(|v| v.level == l.id && v.id != 0).collect();
                if sort {
                    copies.sort_by_key(|v| v.name.to_lowercase());
                }
                for v in copies {
                    item(ui, ViewId::Plan(l.id, v.id), v.name.clone());
                }
            }
        });
        egui::CollapsingHeader::new(tr("3D Views", "3D 뷰"))
            .default_open(true)
            .open(open)
            .show(ui, |ui| item(ui, ViewId::ThreeD, "3D".into()));
        egui::CollapsingHeader::new(tr("Elevation", "입면도")).default_open(true).open(open).show(ui, |ui| {
            for (i, name) in elevation_names().iter().enumerate() {
                item(ui, ViewId::Elevation(i), name.to_string());
            }
        });
        egui::CollapsingHeader::new(tr("Sections", "단면도")).default_open(true).open(open).show(ui, |ui| {
            let mut sections: Vec<&model::Section> = self.project.sections.iter().collect();
            if sort {
                sections.sort_by_key(|x| x.name.to_lowercase());
            }
            let list = sections.iter().map(|x| (ViewId::Section(x.id), format!("sec{}", x.id), x.name.clone())).collect();
            in_folders(ui, &folders, list, open, &mut item);
        });
        egui::CollapsingHeader::new(tr("Schedules", "일람표")).open(open).show(ui, |ui| {
            item(ui, ViewId::RoomSchedule, tr("Room", "룸").into());
            item(ui, ViewId::Takeoff, tr("Material Takeoff", "재료 물량").into());
            for c in Category::ALL {
                item(ui, ViewId::Schedule(c), c.label().into());
            }
        });
        egui::CollapsingHeader::new(tr("Sheets", "시트")).default_open(true).open(open).show(ui, |ui| {
            let mut sheets: Vec<_> = self.project.sheets.iter().collect();
            if sort {
                sheets.sort_by_key(|x| x.name.to_lowercase());
            }
            let list = sheets.iter().map(|x| (ViewId::Sheet(x.id), format!("sheet{}", x.id), format!("{} {}", x.number, x.name))).collect();
            in_folders(ui, &folders, list, open, &mut item);
        });
        // 폴더 머리글에 끌어다 놓으면 그 폴더로 들어간다.
        if let Some((key, folder)) = ui.ctx().data_mut(|d| d.remove_temp::<(String, String)>(egui::Id::unique("folder drop"))) {
            filed = Some((key, Some(folder)));
        }
        if let Some((from, to)) = moved {
            self.edit(|p| p.move_view(&from, &to));
        }
        if let Some((old, new)) = ui.ctx().data_mut(|d| d.remove_temp::<(String, String)>(egui::Id::unique("folder renamed"))) {
            self.edit(|p| p.rename_folder(&old, &new));
        }
        if let Some((key, folder)) = filed {
            self.edit(|p| p.set_folder(&key, folder.as_deref()));
        }
        let mut renaming_type = self.renaming_type.take();
        let (mut renamed_type, mut picked) = (None, None);
        egui::CollapsingHeader::new(tr("Family", "패밀리")).open(open).show(ui, |ui| {
            for c in Category::ALL {
                let mut types: Vec<_> = self.project.types_of(c).filter(|t| found(&format!("{} : {}", t.family, t.name))).collect();
                if types.is_empty() && !query.is_empty() {
                    continue;
                }
                if sort {
                    types.sort_by_key(|t| (t.family.to_lowercase(), t.name.to_lowercase()));
                }
                // 구성요소는 패밀리 분류별로 묶어 보인다.
                let group = |id: u64| self.project.family_category(id).map_or("", |f| f.label());
                if c == Category::Component {
                    types.sort_by_key(|t| group(t.id));
                }
                egui::CollapsingHeader::new(c.label()).open(open).show(ui, |ui| {
                    let mut last = "";
                    for t in types {
                        if c == Category::Component && group(t.id) != last {
                            last = group(t.id);
                            ui.weak(last);
                        }
                        if let Some((_, text)) = renaming_type.as_mut().filter(|r| r.0 == t.id) {
                            let response = ui.text_edit_singleline(text);
                            if response.lost_focus() {
                                if !ui.input(|i| i.key_pressed(Key::Escape)) {
                                    renamed_type = Some((t.id, text.clone()));
                                }
                                renaming_type = None;
                            } else {
                                response.request_focus();
                            }
                            continue;
                        }
                        let label = ui.selectable_label(false, format!("{} : {}", t.family, t.name));
                        if label.clicked() {
                            picked = Some((c, t.id));
                        }
                        if t.source == 0 {
                            label.context_menu(|ui| {
                                if ui.button(tr("Rename", "이름 바꾸기")).clicked() {
                                    renaming_type = Some((t.id, t.name.clone()));
                                    ui.close();
                                }
                            });
                        }
                    }
                });
            }
        });
        self.renaming_type = renaming_type;
        if let Some((id, name)) = renamed_type {
            if !self.edit(|p| p.rename_type(id, &name)) {
                self.message = tr("The name is empty or already used", "이름이 비었거나 이미 있습니다").into();
            }
        }
        // 유형을 누르면 그 유형으로 배치 도구를 시작한다.
        if let Some((category, id)) = picked {
            let tools = [
                Tool::Wall,
                Tool::Door,
                Tool::Window,
                Tool::Floor,
                Tool::Ceiling,
                Tool::Roof,
                Tool::Component,
                Tool::Pad,
                Tool::Column,
                Tool::Stair,
                Tool::Railing,
            ];
            if let Some(tool) = tools.into_iter().find(|t| t.category() == Some(category)) {
                self.chosen[category as usize] = id;
                if !matches!(self.view, ViewId::Plan(..)) {
                    if let Some(level) = self.project.levels.first().map(|l| l.id) {
                        self.open_view(ViewId::Plan(level, 0));
                    }
                }
                self.set_tool(tool);
            }
        }
        self.renaming = renaming;
        if let Some((view, name)) = renamed {
            self.rename_view(view, &name);
        }
        match command {
            Some((view, true)) => self.delete_view(view),
            Some((ViewId::Plan(level, variant), false)) => {
                let id = self.edit(|p| p.duplicate_plan(level, variant));
                self.open_view(ViewId::Plan(level, id));
            }
            _ => {}
        }
    }

    fn prompt(&self) -> &'static str {
        if matches!(self.tool, Tool::Wall | Tool::Floor | Tool::Ceiling | Tool::Roof | Tool::Pad) {
            match (self.draw, self.points.len(), self.arc_end) {
                (DrawMode::Arc, 0, _) => return tr("Click the arc start point", "호의 시작점을 클릭하십시오"),
                (DrawMode::Arc, _, None) => return tr("Click the arc end point", "호의 끝점을 클릭하십시오"),
                (DrawMode::Arc, _, Some(_)) => return tr("Click a point on the arc", "호가 지나는 점을 클릭하십시오"),
                (DrawMode::Circle, 0, _) => return tr("Click the circle center", "원의 중심을 클릭하십시오"),
                (DrawMode::Circle, _, _) => {
                    return tr("Click the radius, or type it and press Enter", "반지름 위치를 클릭하거나 반지름 입력 후 Enter");
                }
                _ => {}
            }
        }
        match (self.tool, self.points.len()) {
            (Tool::Select, _) => tr(
                "Click: select / Drag: box select / Wheel: zoom / Right drag: pan",
                "클릭: 선택 / 드래그: 영역 선택 / 휠: 확대·축소 / 오른쪽 드래그: 이동",
            ),
            (Tool::Wall, 0) => tr("Click the wall start point", "벽 시작점을 클릭하십시오"),
            (Tool::Wall, _) => {
                tr("Click next point, or type a length and press Enter / Esc: end", "다음 점 클릭 또는 길이 입력 후 Enter / Esc: 끝내기")
            }
            (Tool::Door | Tool::Window, _) => {
                tr("Click on a wall / Space: flip hand / Esc: end", "벽 위를 클릭하십시오 / Space: 좌우 반전 / Esc: 끝내기")
            }
            (Tool::Floor | Tool::Ceiling | Tool::Roof | Tool::Pad | Tool::FilledRegion | Tool::Cloud, _) => tr(
                "Click boundary points; click the first point or press Enter to finish",
                "경계점을 차례로 클릭하고 첫 점 클릭 또는 Enter로 완료",
            ),
            (Tool::Sculpt, _) => tr(
                "Drag: sculpt / Right drag: orbit / Wheel: zoom / Esc: end",
                "드래그: 지형 편집 / 오른쪽 드래그: 회전 / 휠: 확대 / Esc: 끝내기",
            ),
            (Tool::Grid, _) => tr("Click two points for the grid line", "그리드의 두 점을 클릭하십시오"),
            (Tool::Section, 0) => tr(
                "Click the section start point (view looks to the left of the line)",
                "단면 시작점을 클릭하십시오 (선의 왼쪽을 바라봅니다)",
            ),
            (Tool::Section, _) => tr("Click the section end point", "단면 끝점을 클릭하십시오"),
            (Tool::Dimension, 1) if self.chain.is_some() => {
                tr("Click more points to continue / Esc: finish", "점을 더 클릭하면 이어집니다 / Esc: 끝내기")
            }
            (Tool::Dimension, 0) => tr("Click the first point to measure", "첫 번째 측정점을 클릭하십시오"),
            (Tool::Dimension, 1) => tr("Click the second point", "두 번째 측정점을 클릭하십시오"),
            (Tool::Dimension, _) => tr("Click where to place the dimension line", "치수선 위치를 클릭하십시오"),
            (Tool::Room, _) => tr("Click inside walls to place a room / Esc: end", "벽 안쪽을 클릭해 룸을 배치하십시오 / Esc: 끝내기"),
            (Tool::Column, _) => {
                tr("Click to place / Space: rotate 90° / Esc: end", "배치할 위치를 클릭하십시오 / Space: 90° 회전 / Esc: 끝내기")
            }
            (Tool::Railing, _) => tr("Click path points, press Enter to finish", "경로 점을 클릭하고 Enter로 완료"),
            (Tool::Stair, _) if self.turned_stair => {
                tr("Click the bottom, then each corner and the top; press Enter", "시작점, 꺾이는 점, 끝점을 클릭하고 Enter")
            }
            (Tool::Stair, n) if self.project.ty(self.chosen[Category::Stair as usize]).is_some_and(|t| t.family == model::SPIRAL) => {
                if n == 0 {
                    tr("Click the center of the spiral", "나선의 중심을 클릭하십시오")
                } else {
                    tr("Click the outer edge of the first step", "첫 디딤판의 바깥쪽을 클릭하십시오")
                }
            }
            (Tool::Stair, 0) => tr("Click the bottom of the stair", "계단 시작점(아래)을 클릭하십시오"),
            (Tool::Stair, _) => tr("Click the direction going up", "올라가는 방향을 클릭하십시오"),
            (Tool::Component, _) => {
                tr("Click to place / Space: rotate 90° / Esc: end", "배치할 위치를 클릭하십시오 / Space: 90° 회전 / Esc: 끝내기")
            }
            (Tool::Beam, 0) => tr("Click the beam start point", "보의 시작점을 클릭하십시오"),
            (Tool::Beam, _) => tr("Click the next point / Esc: end", "다음 점을 클릭하십시오 / Esc: 끝내기"),
            (Tool::Move | Tool::Copy, 0) => tr("Click the base point", "기준점을 클릭하십시오"),
            (Tool::Move | Tool::Copy, _) => {
                tr("Click the target, or type a distance and press Enter", "목적점 클릭 또는 거리 입력 후 Enter")
            }
            (Tool::Rotate, 0) => tr("Click the rotation center", "회전 중심을 클릭하십시오"),
            (Tool::Rotate, 1) => {
                tr("Click the reference direction, or type an angle and press Enter", "기준 방향 클릭 또는 각도 입력 후 Enter")
            }
            (Tool::Rotate, _) => tr("Click the target direction", "목표 방향을 클릭하십시오"),
            (Tool::Array, 0) => tr("Click the base point", "기준점을 클릭하십시오"),
            (Tool::Array, _) => tr("Click where the second copy goes", "두 번째 복사본 위치를 클릭하십시오"),
            (Tool::Extend, 0) => tr("Click the boundary wall", "기준이 될 벽을 클릭하십시오"),
            (Tool::Extend, _) => tr("Click walls to extend or trim / Esc: finish", "연장하거나 자를 벽을 클릭하십시오 / Esc: 끝내기"),
            (Tool::Trim, 0) => tr("Click the part of the first wall to keep", "첫 번째 벽의 남길 부분을 클릭하십시오"),
            (Tool::Trim, _) => tr("Click the part of the second wall to keep", "두 번째 벽의 남길 부분을 클릭하십시오"),
            (Tool::Opening, 0) => tr("Click the first corner of the opening", "개구부의 첫 모서리를 클릭하십시오"),
            (Tool::Opening, _) => tr("Click the opposite corner", "반대쪽 모서리를 클릭하십시오"),
            (Tool::DetailLine | Tool::RefPlane, _) => tr("Click two points / Esc: finish", "두 점을 클릭하십시오 / Esc: 끝내기"),
            (Tool::RadiusDim, _) => tr("Click a curved wall", "곡선 벽을 클릭하십시오"),
            (Tool::AngleDim, 0) => tr("Click the first wall", "첫 번째 벽을 클릭하십시오"),
            (Tool::AngleDim, 1) => tr("Click the second wall", "두 번째 벽을 클릭하십시오"),
            (Tool::AngleDim, _) => tr("Click where to place the dimension arc", "치수 호의 위치를 클릭하십시오"),
            (Tool::Spot, _) => tr("Click a point to show its elevation", "표고를 표시할 위치를 클릭하십시오"),
            (Tool::Text, _) => tr("Click where to place the text", "문자를 놓을 위치를 클릭하십시오"),
            (Tool::Measure, 0 | 1) => tr("Click two or more points to measure / Esc: end", "잴 점을 차례로 클릭하십시오 / Esc: 끝내기"),
            (Tool::Measure, _) => "",
            (Tool::Paste, _) => tr("Click where to place the copy", "붙여넣을 위치를 클릭하십시오"),
            (Tool::Align, 0) => tr("Click the reference line (wall face, grid or underlay)", "기준선(벽 면·그리드·밑그림)을 클릭하십시오"),
            (Tool::Align, _) => tr("Click the wall face to align", "맞출 벽 면을 클릭하십시오"),
            (Tool::Match, 0) => tr("Click the element whose type to copy", "유형을 가져올 객체를 클릭하십시오"),
            (Tool::Match, _) => tr("Click elements to change / Esc: end", "바꿀 객체를 클릭하십시오 / Esc: 끝내기"),
            (Tool::Split, _) => tr("Click a wall where to split it", "벽에서 나눌 위치를 클릭하십시오"),
            (Tool::Offset, _) => tr("Click a wall on the side to offset to", "벽에서 띄울 방향 쪽을 클릭하십시오"),
            (Tool::Mirror, _) => tr("Click two points of the mirror axis", "대칭축의 두 점을 클릭하십시오"),
        }
    }

    // ------------------------------------------------------------ 점검

    fn run_measure(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if self.measure.done {
            if self.auto_exit {
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        }
        ctx.request_repaint();
        let Some(from) = self.measure.from else {
            // 창이 처음 뜰 때의 지연은 속도 측정에서 제외한다.
            if self.measure.started.elapsed().as_secs_f64() >= WARMUP_SECS {
                self.measure.from = Some(Instant::now());
            }
            return;
        };
        self.measure.frames += 1;
        let elapsed = from.elapsed().as_secs_f64();
        if elapsed < MEASURE_SECS {
            return;
        }
        self.measure.done = true;
        let fps = self.measure.frames as f64 / elapsed;
        let mut info = vec![system_line()];
        let gpu = match frame.wgpu_render_state() {
            Some(state) => {
                let a = state.adapter.get_info();
                info.push(trf!("GPU type: {:?}", "GPU 종류: {:?}", a.device_type));
                info.push(trf!("Driver: {} {}", "드라이버: {} {}", a.driver, a.driver_info));
                Ok(format!("{} ({:?})", a.name, a.backend))
            }
            None => Err(tr("Could not read GPU info", "GPU 정보를 읽지 못함").into()),
        };
        let size = ctx.content_rect().size();
        info.push(trf!("Window: {:.0} x {:.0}, scale {:.2}", "창 크기: {:.0} x {:.0}, 배율 {:.2}", size.x, size.y, ctx.pixels_per_point()));
        let mut checks = vec![
            Check { name: "GPU", result: gpu },
            Check {
                name: tr("Frame rate", "화면 속도"),
                result: if fps >= 20.0 {
                    Ok(format!("{fps:.0} FPS"))
                } else {
                    Err(trf!("{fps:.0} FPS (minimum 20)", "{fps:.0} FPS (기준 20)"))
                },
            },
        ];
        checks.extend(model_checks());
        let text = build_report(&info, &checks);
        let passed = checks.iter().filter(|c| c.result.is_ok()).count();
        self.message = match write_report(&output_dir(), &text) {
            Ok(path) => {
                trf!("Self-check passed {} / failed {} - {}", "점검 통과 {} / 실패 {} - {}", passed, checks.len() - passed, path.display())
            }
            Err(e) => trf!("Could not write report.txt: {e}", "report.txt 저장 실패: {e}"),
        };
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.run_measure(&ctx, frame);
        self.hidden.extend(self.revealed.drain());
        self.sync_visibility();
        if self.reveal {
            self.revealed = std::mem::take(&mut self.hidden);
        }
        self.visibility_window(&ctx);
        // 스크린샷을 찍는 프레임에는 창을 그리지 않는다.
        if !self.issues.capturing() {
            self.clash_window(&ctx);
            self.quality_window(&ctx);
            self.issue_window(&ctx);
            self.compare_window(&ctx);
            self.library_window(&ctx);
            self.viewpoint_window(&ctx);
            self.sets_window(&ctx);
            self.timeliner_window(&ctx);
            self.coordinates_window(&ctx);
        }
        self.snapshot_step(&ctx);
        let typing = ctx.egui_wants_keyboard_input();
        self.history.group(typing || ctx.input(|i| i.pointer.primary_down()));
        if let Some(mut window) = self.render.take() {
            let settings = self.project.view_settings.get("3d").copied().unwrap_or_default();
            if window.show(&ctx, self.cam3, || render::Model::new(&self.project, &settings, &self.hidden)) {
                self.render = Some(window);
            }
        }

        self.dropped_files(&ctx);
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            if self.editor.as_mut().is_none_or(Editor::confirm_discard) && self.confirm_discard() {
                self.allow_close = true;
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
        }
        // 정한 간격마다 바뀐 내용을 따로 저장한다. 원본 파일은 건드리지 않는다.
        if self.options_open {
            let before = self.settings.clone();
            self.options_open = self.settings.show(&ctx, &mut self.shortcut_search);
            if before != self.settings {
                self.settings.apply();
                if let Err(e) = self.settings.save(&output_dir()) {
                    self.message = e;
                }
            }
        }
        let every = self.settings.autosave_minutes * 60;
        if every > 0 && self.autosaved.elapsed().as_secs() >= every {
            self.autosaved = Instant::now();
            if self.dirty() {
                if let Err(e) = self.project.save(&output_dir().join(AUTOSAVE_FILE)) {
                    self.message = trf!("Autosave failed: {e}", "자동 저장 실패: {e}");
                }
            }
        }
        if every > 0 {
            ctx.request_repaint_after(std::time::Duration::from_secs(every));
        }
        let title = trf!(
            "Giteul {VERSION} - {}{}",
            "기틀 {VERSION} - {}{}",
            self.path.as_ref().and_then(|p| p.file_name()).map_or(self.project.name.clone(), |n| n.to_string_lossy().into_owned()),
            if self.dirty() { " *" } else { "" }
        );
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));

        if self.in_editor {
            if let Some(editor) = &mut self.editor {
                match editor.ui(ui) {
                    editor::Outcome::None => {}
                    editor::Outcome::Close => {
                        self.editor = None;
                        self.in_editor = false;
                    }
                    editor::Outcome::Load(f) => {
                        self.in_editor = false;
                        self.load_family(&f);
                    }
                }
                return;
            }
        }
        let before = self.selection.clone();
        let mut actions = self.keyboard(&ctx);
        egui::Panel::top("ribbon")
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::symmetric(16, 8)))
            .show(ui, |ui| self.ribbon(ui, &mut actions));
        egui::Panel::bottom("status").frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::symmetric(16, 4))).show(
            ui,
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(self.prompt());
                    if !self.message.is_empty() {
                        ui.separator();
                        ui.colored_label(BLUE, &self.message);
                    }
                    if !self.selection.is_empty() {
                        ui.separator();
                        ui.label(trf!("{} selected", "{}개 선택", self.selection.len()));
                    }
                });
            },
        );
        egui::Panel::left("side").default_size(272.0).frame(egui::Frame::new().fill(theme::PANEL).inner_margin(12)).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                theme::card(ui, |ui| self.properties(ui));
                ui.add_space(8.0);
                theme::card(ui, |ui| self.browser(ui, &mut actions));
            });
        });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(8))).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let mut close = None;
                let mut only = None;
                for v in self.tabs.clone() {
                    let tab = theme::tool(ui, self.view == v, &self.view_name(v));
                    if tab.clicked() {
                        actions.push(Action::OpenView(v));
                    }
                    if self.tabs.len() > 1 {
                        tab.context_menu(|ui| {
                            if ui.button(tr("Close", "닫기")).clicked() {
                                close = Some(v);
                                ui.close();
                            }
                            if ui.button(tr("Close Inactive Views", "비활성 뷰 닫기")).clicked() {
                                only = Some(self.view);
                                ui.close();
                            }
                        });
                    }
                    if self.tabs.len() > 1 && tab.middle_clicked() {
                        close = Some(v);
                    }
                    if self.tabs.len() > 1 && ui.add(egui::Button::new("×").frame_when_inactive(false)).clicked() {
                        close = Some(v);
                    }
                    ui.add_space(8.0);
                }
                if let Some(v) = only {
                    self.tabs.retain(|t| *t == v);
                }
                if let Some(v) = close {
                    self.tabs.retain(|t| *t != v);
                    if self.view == v {
                        self.view = self.tabs[0];
                    }
                }
            });
            if self.view_key().is_some() {
                egui::Panel::bottom("view_control")
                    .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(4, 2)))
                    .show_separator_line(false)
                    .show(ui, |ui| self.view_control(ui, &mut actions));
            }
            let area = ui.available_rect_before_wrap();
            match self.view {
                ViewId::Plan(level, variant) => self.plan_view(ui, level, variant),
                ViewId::Schedule(_) | ViewId::RoomSchedule | ViewId::Takeoff => self.schedule_view(ui),
                ViewId::Sheet(id) => self.sheet_view(ui, id),
                v => self.model_view(ui, v),
            }
            if self.view_key().is_some() {
                self.visibility_frame(ui, area);
            }
        });
        for a in actions {
            self.apply(a);
        }
        // 객체가 움직였으면 연결된 치수를 맞춘다.
        if !self.project.dimensions.is_empty() && self.project != self.saved {
            self.project.update_dimensions();
        }
        // 선택이 바뀌거나 풀리면 직전 선택을 기억한다 (이전 선택).
        if !before.is_empty() && self.selection != before {
            self.previous = before.clone();
        }
        // Revit처럼 객체를 선택하면 수정 탭을 연다.
        if before.is_empty() && !self.selection.is_empty() && self.tool == Tool::Select {
            self.tab = Tab::Modify;
            ctx.request_repaint();
        }
    }
}

const AUTOSAVE_FILE: &str = "autosave.gtl";

/// 벽·바닥·천장·지붕의 층 편집. 층이 있으면 두께는 층 두께의 합이다.
fn layer_editor(ui: &mut egui::Ui, t: &mut model::FamilyType) {
    let names = [tr("Structure", "구조"), tr("Substrate", "바탕"), tr("Insulation", "단열"), tr("Finish", "마감")];
    ui.label(tr("Layers (exterior/top first)", "층 (바깥·윗면부터)"));
    let mut remove = None;
    for (i, layer) in t.layers.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt(("layer", i)).width(100.0).selected_text(names[(layer.function as usize).min(3)]).show_ui(
                ui,
                |ui| {
                    for (f, name) in names.iter().enumerate() {
                        ui.selectable_value(&mut layer.function, f as u8, *name);
                    }
                },
            );
            ui.add(crate::theme::length(&mut layer.thickness).range(1.0..=2000.0));
            if ui.button("×").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        t.layers.remove(i);
    }
    if ui.button(tr("Add Layer", "층 추가")).clicked() {
        // 첫 층은 지금 두께의 구조층
        let thickness = if t.layers.is_empty() { t.thickness } else { 20.0 };
        let function = if t.layers.is_empty() { 0 } else { 3 };
        t.layers.push(model::Layer { function, thickness });
    }
    if !t.layers.is_empty() {
        t.thickness = t.layers.iter().map(|l| l.thickness).sum();
    }
}

/// 임시 치수에 값을 입력했을 때 하는 일
#[derive(Clone, Copy)]
enum DimEdit {
    Move(DVec2),
    Radius,
    /// 벽 끝에서의 거리 (벽 길이)
    FromEnd(f64),
}

fn locked_value() -> String {
    tr("This dimension is locked. Unlock it to change the value", "잠긴 치수입니다. 값을 바꾸려면 잠금을 해제하십시오").to_string()
}

fn main() {
    settings::Settings::load(&output_dir());
    std::panic::set_hook(Box::new(|p| write_failure(trf!("Program error: {p}", "프로그램 오류: {p}"))));
    let auto_exit = std::env::args().any(|a| a == "--auto-exit");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title(tr("Giteul", "기틀 (Giteul)")).with_inner_size([1280.0, 800.0]),
        depth_buffer: 32,
        multisampling: 0,
        ..Default::default()
    };
    if let Err(e) = eframe::run_native(
        "Giteul",
        options,
        Box::new(move |cc| {
            let mut app = App::new(cc, auto_exit);
            if let Some(path) =
                std::env::args_os().skip(1).map(PathBuf::from).find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("gtl")))
            {
                app.open_path(path);
            }
            Ok(Box::new(app))
        }),
    ) {
        write_failure(trf!("Could not open the window: {e}", "창을 열지 못함: {e}"));
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_passes_model_checks() {
        for c in model_checks() {
            assert!(c.result.is_ok(), "{}: {:?}", c.name, c.result);
        }
    }

    #[test]
    fn report_counts() {
        let text = build_report(&[], &[Check { name: "a", result: Ok("1".into()) }, Check { name: "b", result: Err("2".into()) }]);
        assert!(text.contains("Passed 1 / Failed 1"));
    }
}
