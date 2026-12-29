#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Instant;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const FONT: &[u8] = include_bytes!("../assets/NanumGothic-Regular.ttf");
const FORMAT_VERSION: u32 = 1;
const WARMUP_SECS: f64 = 1.0;
const MEASURE_SECS: f64 = 5.0;

// ---------------------------------------------------------------- 프로젝트 파일(.gtl)

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
struct Project {
    format: String,
    format_version: u32,
    name: String,
    levels: Vec<Level>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
struct Level {
    id: u64,
    name: String,
    elevation_mm: f64,
}

impl Project {
    fn sample() -> Self {
        Self {
            format: "giteul-project".into(),
            format_version: FORMAT_VERSION,
            name: "새 프로젝트".into(),
            levels: vec![
                Level { id: 1, name: "1층".into(), elevation_mm: 0.0 },
                Level { id: 2, name: "2층".into(), elevation_mm: 3000.0 },
            ],
        }
    }

    fn save(&self, path: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| e.to_string())
    }

    fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let project: Self = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        if project.format != "giteul-project" {
            return Err("기틀 프로젝트 파일이 아닙니다".into());
        }
        if project.format_version > FORMAT_VERSION {
            return Err("더 새로운 버전에서 저장한 파일입니다".into());
        }
        Ok(project)
    }
}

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

fn check_project_file() -> Result<String, String> {
    let path = std::env::temp_dir().join(format!("giteul-check-{}.gtl", std::process::id()));
    let original = Project::sample();
    let result = original.save(&path).and_then(|_| Project::load(&path));
    let _ = std::fs::remove_file(&path);
    if result? == original { Ok("저장 후 다시 연 내용이 같음".into()) } else { Err("다시 연 내용이 다름".into()) }
}

fn build_report(info: &[String], checks: &[Check]) -> String {
    let passed = checks.iter().filter(|c| c.result.is_ok()).count();
    let mut out = format!("기틀(Giteul) {VERSION} 점검 결과\n");
    out += &format!("통과 {} / 실패 {}\n\n", passed, checks.len() - passed);
    for c in checks {
        out += &match &c.result {
            Ok(m) => format!("[통과] {}: {}\n", c.name, m),
            Err(m) => format!("[실패] {}: {}\n", c.name, m),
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

fn write_failure(message: String) {
    let text = build_report(&[system_line()], &[Check { name: "실행", result: Err(message) }]);
    let _ = write_report(&output_dir(), &text);
}

fn system_line() -> String {
    format!("운영체제: {} {}", std::env::consts::OS, std::env::consts::ARCH)
}

// ---------------------------------------------------------------- 화면

struct App {
    started: Instant,
    frames: u32,
    measure_from: Option<Instant>,
    report: Option<String>,
    status: String,
    auto_exit: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, auto_exit: bool) -> Self {
        let mut fonts = egui::FontDefinitions::default();
        fonts.font_data.insert("nanum".into(), std::sync::Arc::new(egui::FontData::from_static(FONT)));
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts.families.entry(family).or_default().insert(0, "nanum".into());
        }
        cc.egui_ctx.set_fonts(fonts);
        Self {
            started: Instant::now(),
            frames: 0,
            measure_from: None,
            report: None,
            status: String::new(),
            auto_exit,
        }
    }

    fn finish(&mut self, ctx: &egui::Context, frame: &eframe::Frame, elapsed: f64) {
        let fps = self.frames as f64 / elapsed;
        let mut info = vec![system_line()];
        let gpu = match frame.wgpu_render_state() {
            Some(state) => {
                let a = state.adapter.get_info();
                info.push(format!("GPU 종류: {:?}", a.device_type));
                info.push(format!("드라이버: {} {}", a.driver, a.driver_info));
                Ok(format!("{} ({:?})", a.name, a.backend))
            }
            None => Err("GPU 정보를 읽지 못함".into()),
        };
        let size = ctx.content_rect().size();
        info.push(format!("창 크기: {:.0} x {:.0}, 배율 {:.2}", size.x, size.y, ctx.pixels_per_point()));
        let dir = output_dir();
        let checks = [
            Check { name: "GPU", result: gpu },
            Check {
                name: "화면 속도",
                result: if fps >= 20.0 { Ok(format!("{fps:.0} FPS")) } else { Err(format!("{fps:.0} FPS (기준 20)")) },
            },
            Check { name: "프로젝트 파일(.gtl)", result: check_project_file() },
        ];
        let text = build_report(&info, &checks);
        self.status = match write_report(&dir, &text) {
            Ok(path) => format!("저장 위치: {}", path.display()),
            Err(e) => format!("report.txt 저장 실패: {e}"),
        };
        self.report = Some(text);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.report.is_none() {
            // 창이 처음 뜰 때의 지연은 속도 측정에서 제외한다.
            match self.measure_from {
                None if self.started.elapsed().as_secs_f64() >= WARMUP_SECS => self.measure_from = Some(Instant::now()),
                None => {}
                Some(t) => {
                    self.frames += 1;
                    let elapsed = t.elapsed().as_secs_f64();
                    if elapsed >= MEASURE_SECS {
                        self.finish(&ctx, frame, elapsed);
                    }
                }
            }
            ctx.request_repaint();
        } else if self.auto_exit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading(format!("기틀 (Giteul) {VERSION}"));
            ui.add_space(12.0);
            match &self.report {
                None => {
                    ui.label("점검 중입니다. 약 6초 동안 창을 그대로 두십시오.");
                }
                Some(text) => {
                    ui.label(text);
                    ui.add_space(12.0);
                    ui.label(&self.status);
                }
            }
        });
    }
}

fn main() {
    std::panic::set_hook(Box::new(|p| write_failure(format!("프로그램 오류: {p}"))));
    let auto_exit = std::env::args().any(|a| a == "--auto-exit");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("기틀 (Giteul)").with_inner_size([960.0, 640.0]),
        ..Default::default()
    };
    if let Err(e) = eframe::run_native("Giteul", options, Box::new(move |cc| Ok(Box::new(App::new(cc, auto_exit))))) {
        write_failure(format!("창을 열지 못함: {e}"));
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_round_trip() {
        check_project_file().unwrap();
    }

    #[test]
    fn rejects_newer_and_foreign_files() {
        let path = std::env::temp_dir().join("giteul-test-reject.gtl");
        let mut p = Project::sample();
        p.format_version = FORMAT_VERSION + 1;
        p.save(&path).unwrap();
        assert!(Project::load(&path).is_err());
        p = Project::sample();
        p.format = "other".into();
        p.save(&path).unwrap();
        assert!(Project::load(&path).is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn report_counts() {
        let text = build_report(&[], &[Check { name: "a", result: Ok("1".into()) }, Check { name: "b", result: Err("2".into()) }]);
        assert!(text.contains("통과 1 / 실패 1"));
    }
}
