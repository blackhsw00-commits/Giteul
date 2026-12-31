//! 옵션: 언어, 객체 스냅, 자동 저장, 단축키. 실행 파일 옆(또는 홈 폴더)의 settings.json에 보관한다.

use crate::i18n::{self, tr};
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::RwLock;

/// (기본 단축키, 영어 이름, 한국어 이름). 기본 단축키가 명령의 ID다.
pub const COMMANDS: [(&str, &str, &str); 66] = [
    ("MD", "Select", "선택"),
    ("WA", "Wall", "벽"),
    ("DR", "Door", "문"),
    ("WN", "Window", "창"),
    ("SB", "Floor", "바닥"),
    ("CG", "Ceiling", "천장"),
    ("RF", "Roof", "지붕"),
    ("BP", "Building Pad", "건물 패드"),
    ("TE", "Edit Terrain", "지형 편집"),
    ("GR", "Grid", "그리드"),
    ("CM", "Component", "구성요소"),
    ("CL", "Column", "기둥"),
    ("BM", "Beam", "보"),
    ("ST", "Stair", "계단"),
    ("RL", "Railing", "난간"),
    ("DI", "Dimension", "치수"),
    ("RM", "Room", "룸"),
    ("MV", "Move", "이동"),
    ("CO", "Copy", "복사"),
    ("RO", "Rotate", "회전"),
    ("MM", "Mirror", "대칭"),
    ("AR", "Array", "배열"),
    ("TR", "Trim to Corner", "모서리 정리"),
    ("SL", "Split", "분할"),
    ("OF", "Offset", "간격띄우기"),
    ("AL", "Align", "정렬"),
    ("MA", "Match Type", "유형 일치"),
    ("TX", "Text", "문자"),
    ("SO", "Floor Opening", "바닥 개구부"),
    ("ME", "Measure", "측정"),
    ("HH", "Hide", "숨기기"),
    ("HI", "Isolate", "격리"),
    ("EH", "Hide in View", "뷰에서 숨기기"),
    ("HR", "Reset Hidden", "숨김 해제"),
    ("GP", "Group", "그룹"),
    ("UG", "Ungroup", "그룹 해제"),
    ("PN", "Pin", "고정"),
    ("UP", "Unpin", "고정 해제"),
    ("DE", "Delete", "삭제"),
    ("LL", "Level", "레벨"),
    ("ZF", "Zoom Fit", "전체 보기"),
    ("ZE", "Zoom Extents", "범위 확대"),
    ("ZR", "Zoom in Region", "영역 확대"),
    ("BX", "Selection Box", "선택 상자"),
    ("WF", "Wireframe", "와이어프레임"),
    ("HL", "Hidden Line", "은선"),
    ("SD", "Solid", "솔리드"),
    ("UN", "Project Units", "단위"),
    ("RR", "Render", "렌더링"),
    ("KS", "Keyboard Shortcuts", "단축키"),
    ("OP", "Options", "옵션"),
    ("ET", "Trim/Extend Single", "단일 연장/자르기"),
    ("PU", "Purge Unused", "사용하지 않는 항목 제거"),
    ("SA", "Select All Instances", "모든 인스턴스 선택"),
    ("CS", "Create Similar", "유사 작성"),
    ("VV", "Visibility/Graphics", "가시성/그래픽"),
    ("DL", "Detail Line", "상세선"),
    ("RP", "Reference Plane", "참조 평면"),
    ("EL", "Spot Elevation", "지정점 표고"),
    ("HC", "Hide Category", "분류 숨기기"),
    ("IC", "Isolate Category", "분류 격리"),
    ("VH", "Hide Category in View", "뷰에서 분류 숨기기"),
    ("ZO", "Zoom Out 2x", "2배 축소"),
    ("ZP", "Previous Zoom", "이전 확대 상태"),
    ("RH", "Reveal Hidden", "숨긴 요소 보기"),
    ("EU", "Unhide Element", "선택 숨김 해제"),
];

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub korean: bool,
    pub light_canvas: bool,
    /// 치수 표시 단위. 0 mm, 1 cm, 2 m
    pub units: u8,
    pub snap_end: bool,
    pub snap_mid: bool,
    pub snap_ortho: bool,
    pub snap_grid: bool,
    /// 최근에 연 프로젝트
    pub recent: Vec<std::path::PathBuf>,
    /// 0이면 자동 저장하지 않는다.
    pub autosave_minutes: u64,
    /// 명령 ID -> 바꾼 단축키. 빈 문자열은 사용 안 함.
    pub shortcuts: BTreeMap<String, String>,
    /// 패밀리 라이브러리 폴더
    pub library: Option<std::path::PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            korean: false,
            recent: Vec::new(),
            library: None,
            light_canvas: false,
            units: 0,
            snap_end: true,
            snap_mid: true,
            snap_ortho: true,
            snap_grid: true,
            autosave_minutes: 1,
            shortcuts: BTreeMap::new(),
        }
    }
}

const FILE: &str = "settings.json";

/// 버튼에 바뀐 단축키를 보여 주기 위한 사본
static CUSTOM: RwLock<BTreeMap<String, String>> = RwLock::new(BTreeMap::new());

/// 기본 단축키 표시를 지금 쓰는 단축키로 바꾼다.
pub fn shortcut_label(default: &str) -> String {
    CUSTOM.read().ok().and_then(|m| m.get(default).cloned()).unwrap_or_else(|| default.to_string())
}

impl Settings {
    pub fn load(dir: &Path) -> Self {
        let settings: Settings =
            std::fs::read_to_string(dir.join(FILE)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| {
                // 이전 버전의 언어 설정 파일
                Settings { korean: std::fs::read_to_string(dir.join("language.txt")).is_ok_and(|t| t.trim() == "ko"), ..Default::default() }
            });
        settings.apply();
        settings
    }

    pub fn apply(&self) {
        i18n::set_korean(self.korean);
        crate::theme::set_light(self.light_canvas);
        crate::model::UNIT.store(self.units, std::sync::atomic::Ordering::Relaxed);
        if let Ok(mut m) = CUSTOM.write() {
            m.clone_from(&self.shortcuts);
        }
    }

    pub fn save(&self, dir: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(FILE), text).map_err(|e| e.to_string())
    }

    pub fn key<'a>(&'a self, command: &'a str) -> &'a str {
        self.shortcuts.get(command).map_or(command, String::as_str)
    }

    /// 입력한 두 글자가 가리키는 명령 ID
    pub fn command(&self, typed: &str) -> Option<&'static str> {
        COMMANDS.iter().map(|c| c.0).find(|id| self.key(id) == typed)
    }

    pub fn set_key(&mut self, command: &str, key: &str) {
        let key: String = key.chars().filter(char::is_ascii_alphabetic).take(2).collect::<String>().to_ascii_uppercase();
        if key == command {
            self.shortcuts.remove(command);
        } else {
            self.shortcuts.insert(command.to_string(), key);
        }
    }

    /// 두 명령 이상이 쓰는 단축키
    pub fn duplicates(&self) -> Vec<&str> {
        let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
        for (id, ..) in &COMMANDS {
            let key = self.key(id);
            if key.len() == 2 {
                *seen.entry(key).or_default() += 1;
            }
        }
        seen.into_iter().filter(|s| s.1 > 1).map(|s| s.0).collect()
    }

    /// 옵션 창을 그린다. 닫으면 false.
    pub fn show(&mut self, ctx: &egui::Context, search: &mut String) -> bool {
        let mut open = true;
        egui::Window::new(tr("Options", "옵션")).open(&mut open).collapsible(false).default_width(420.0).default_pos([360.0, 100.0]).show(
            ctx,
            |ui| {
                ui.heading(tr("General", "일반"));
                ui.horizontal(|ui| {
                    ui.label(tr("Language", "언어"));
                    ui.selectable_value(&mut self.korean, false, "English");
                    ui.selectable_value(&mut self.korean, true, "한국어");
                });
                ui.horizontal(|ui| {
                    ui.label(tr("Autosave every (0 = off)", "자동 저장 간격 (0 = 끔)"));
                    ui.add(egui::DragValue::new(&mut self.autosave_minutes).range(0..=60).suffix(tr(" min", "분")));
                });
                ui.checkbox(&mut self.light_canvas, tr("Light drawing background", "밝은 작도 배경"));
                ui.horizontal(|ui| {
                    ui.label(tr("Dimension units", "치수 단위"));
                    for (unit, name) in ["mm", "cm", "m"].into_iter().enumerate() {
                        ui.selectable_value(&mut self.units, unit as u8, name);
                    }
                });
                ui.separator();
                ui.heading(tr("Object Snaps", "객체 스냅"));
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.snap_end, tr("Endpoint", "끝점"));
                    ui.checkbox(&mut self.snap_mid, tr("Midpoint", "중간점"));
                    ui.checkbox(&mut self.snap_ortho, tr("Ortho / 45°", "직교 / 45°"));
                    ui.checkbox(&mut self.snap_grid, tr("Length increment", "길이 단위"));
                });
                ui.separator();
                ui.heading(tr("Keyboard Shortcuts", "단축키"));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(search).hint_text(tr("Search", "검색")).desired_width(200.0));
                    if ui.button(tr("Reset All", "모두 초기화")).clicked() {
                        self.shortcuts.clear();
                    }
                });
                let duplicates: Vec<String> = self.duplicates().into_iter().map(str::to_string).collect();
                if !duplicates.is_empty() {
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 159, 10),
                        format!("{}: {}", tr("Duplicate", "중복"), duplicates.join(", ")),
                    );
                }
                let needle = search.to_lowercase();
                egui::ScrollArea::vertical().max_height(300.0).min_scrolled_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
                    egui::Grid::new("shortcuts").num_columns(2).striped(true).min_col_width(180.0).show(ui, |ui| {
                        for (id, en, ko) in COMMANDS {
                            if !needle.is_empty() && ![en, ko, self.key(id)].iter().any(|s| s.to_lowercase().contains(&needle)) {
                                continue;
                            }
                            ui.label(tr(en, ko));
                            let mut key = self.key(id).to_string();
                            if ui.add(egui::TextEdit::singleline(&mut key).desired_width(48.0).char_limit(2)).changed() {
                                self.set_key(id, &key);
                            }
                            ui.end_row();
                        }
                    });
                });
            },
        );
        open
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_can_be_changed_and_saved() {
        let mut s = Settings::default();
        assert_eq!(s.command("WA"), Some("WA"));
        assert!(s.duplicates().is_empty());
        s.set_key("WA", "qq");
        assert_eq!(s.command("QQ"), Some("WA"));
        assert_eq!(s.command("WA"), None);
        s.set_key("DR", "QQ");
        assert_eq!(s.duplicates(), vec!["QQ"]);
        let text = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), s);
        s.set_key("WA", "WA");
        assert!(!s.shortcuts.contains_key("WA"));
    }
}
