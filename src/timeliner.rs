//! TimeLiner: 작업에 객체를 연결해 날짜별 공정을 3D로 보여 준다 (Navisworks).

use crate::analysis::{self, Selector};
use crate::i18n::{tr, trf};
use crate::model::{Kind, Project};
use crate::view::Paint;
use crate::{App, ViewId};
use eframe::egui::{self, Color32, Rect, Sense};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Default)]
pub enum TaskType {
    /// 시작 전에는 없고, 공사 중에는 초록, 끝나면 그대로
    #[default]
    Construct,
    /// 처음부터 있고, 공사 중에는 빨강, 끝나면 없음
    Demolish,
    /// 공사 기간에만 있음 (노랑)
    Temporary,
}

const TYPES: [TaskType; 3] = [TaskType::Construct, TaskType::Demolish, TaskType::Temporary];

impl TaskType {
    fn label(self) -> &'static str {
        match self {
            TaskType::Construct => tr("Construct", "시공"),
            TaskType::Demolish => tr("Demolish", "철거"),
            TaskType::Temporary => tr("Temporary", "가설"),
        }
    }

    fn color(self) -> [f32; 3] {
        match self {
            TaskType::Construct => [0.18, 0.80, 0.36],
            TaskType::Demolish => [0.95, 0.24, 0.20],
            TaskType::Temporary => [0.96, 0.78, 0.20],
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Task {
    pub name: String,
    /// 1970-01-01부터의 날 수. 끝나는 날도 공사 기간에 든다.
    pub start: i64,
    pub end: i64,
    #[serde(default)]
    pub kind: TaskType,
    pub items: Selector,
}

/// 날 수를 (년, 월, 일)로 바꾼다.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

pub fn date(days: i64) -> String {
    let (y, m, d) = civil(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// "2026-12-30" 또는 날 수
fn parse_date(text: &str) -> Option<i64> {
    let mut parts = text.trim().split('-').map(|p| p.trim().parse::<i64>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    if parts.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) || !(1900..=2999).contains(&y) {
        return None;
    }
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2.rem_euclid(400);
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    (civil(days) == (y, m as u32, d as u32)).then_some(days)
}

fn today() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| (d.as_secs() / 86_400) as i64)
}

/// 그 날짜의 모습: (숨길 객체, 색을 입힐 객체)
pub fn state(p: &Project, day: i64) -> (HashSet<u64>, HashMap<u64, [f32; 3]>) {
    let (mut hidden, mut colors) = (HashSet::new(), HashMap::new());
    let mut assigned = HashSet::new();
    let mut tasks: Vec<&Task> = p.tasks.iter().collect();
    // 늦게 시작하는 작업이 앞선 작업의 모습을 덮어쓴다.
    tasks.sort_by_key(|t| t.start);
    for task in tasks {
        for id in analysis::members(p, &task.items) {
            let first = assigned.insert(id);
            // 아직 시작하지 않은 뒤 작업은 앞선 작업의 결과를 바꾸지 않는다.
            if day < task.start && !first {
                continue;
            }
            hidden.remove(&id);
            colors.remove(&id);
            let during = day >= task.start && day <= task.end;
            let gone = match task.kind {
                TaskType::Construct => day < task.start,
                TaskType::Demolish => day > task.end,
                TaskType::Temporary => !during,
            };
            if gone {
                hidden.insert(id);
            } else if during {
                colors.insert(id, task.kind.color());
            }
        }
    }
    // 작업에 없는 문·창은 벽을 따라간다.
    for e in &p.elements {
        if let Kind::Opening { host, .. } = e.kind {
            if !assigned.contains(&e.id) && hidden.contains(&host) {
                hidden.insert(e.id);
            }
        }
    }
    (hidden, colors)
}

#[derive(Default)]
pub struct Panel {
    pub open: bool,
    current: Option<usize>,
    day: Option<i64>,
    playing: bool,
    /// 하루보다 짧은 재생 시간의 나머지
    elapsed: f32,
    seconds_per_day: Option<f32>,
}

impl App {
    /// 3D에 적용할 공정 상태
    pub(crate) fn timeline_state(&self) -> Option<(HashSet<u64>, Paint)> {
        let day = self.timeline.day.filter(|_| self.timeline.open)?;
        let (hidden, colors) = state(&self.project, day);
        Some((hidden, Paint { colors, dim: false }))
    }

    pub(crate) fn timeliner_window(&mut self, ctx: &egui::Context) {
        if !self.timeline.open {
            (self.timeline.day, self.timeline.playing) = (None, false);
            return;
        }
        let mut open = true;
        egui::Window::new("TimeLiner")
            .open(&mut open)
            .default_pos([ctx.content_rect().right() - 540.0, 150.0])
            .default_width(500.0)
            .show(ctx, |ui| self.timeliner_contents(ui));
        self.timeline.open = open;
    }

    fn timeliner_contents(&mut self, ui: &mut egui::Ui) {
        let mut tasks = self.project.tasks.clone();
        let current = self.timeline.current.filter(|i| *i < tasks.len());
        ui.horizontal(|ui| {
            if ui.button(tr("Add Task", "작업 추가")).clicked() {
                // 마지막 작업 다음 날부터 일주일
                let start = tasks.iter().map(|t| t.end + 1).max().unwrap_or_else(today);
                let name = (1..).map(|n| trf!("Task {n}", "작업 {n}")).find(|n| tasks.iter().all(|t| t.name != *n)).unwrap_or_default();
                let items = Selector::Elements(self.selection.clone());
                tasks.push(Task { name, start, end: start + 6, kind: TaskType::Construct, items });
                self.timeline.current = Some(tasks.len() - 1);
            }
        });
        let first = tasks.iter().map(|t| t.start).min();
        let last = tasks.iter().map(|t| t.end).max();
        egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
            for (i, t) in tasks.iter().enumerate() {
                ui.horizontal(|ui| {
                    let label = format!("{}  {} ~ {}", t.name, date(t.start), date(t.end));
                    if ui.selectable_label(current == Some(i), label).clicked() {
                        self.timeline.current = Some(i);
                    }
                    // 막대 도표
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(140.0, 14.0), Sense::hover());
                    if let (Some(first), Some(last)) = (first, last) {
                        let x = |day: i64| rect.left() + rect.width() * (day - first) as f32 / (last - first + 1) as f32;
                        let bar = Rect::from_x_y_ranges(x(t.start)..=x(t.end + 1), rect.y_range());
                        let [r, g, b] = t.kind.color().map(|v| (v * 255.0) as u8);
                        ui.painter().rect_filled(bar, 3.0, Color32::from_rgb(r, g, b));
                        if let Some(day) = self.timeline.day {
                            ui.painter().vline(x(day), rect.y_range(), (2.0, ui.visuals().text_color()));
                        }
                    }
                });
            }
        });
        if let Some(i) = current {
            ui.separator();
            let mut delete = false;
            egui::Grid::new("task").num_columns(2).show(ui, |ui| {
                let t = &mut tasks[i];
                ui.label(tr("Name", "이름"));
                ui.text_edit_singleline(&mut t.name);
                ui.end_row();
                for (label, value) in [(tr("Start", "시작"), &mut t.start), (tr("End", "종료"), &mut t.end)] {
                    ui.label(label);
                    let field = egui::DragValue::new(value)
                        .speed(0.2)
                        .custom_formatter(|v, _| date(v as i64))
                        .custom_parser(|s| parse_date(s).map(|d| d as f64))
                        .update_while_editing(false);
                    ui.add(field);
                    ui.end_row();
                }
                t.end = t.end.max(t.start);
                ui.label(tr("Task Type", "작업 유형"));
                egui::ComboBox::from_id_salt("task type").selected_text(t.kind.label()).show_ui(ui, |ui| {
                    for k in TYPES {
                        ui.selectable_value(&mut t.kind, k, k.label());
                    }
                });
                ui.end_row();
                ui.label(tr("Attached", "연결"));
                let count = analysis::members(&self.project, &t.items).len();
                egui::ComboBox::from_id_salt("task items").selected_text(trf!("{count} item(s)", "객체 {count}개")).show_ui(ui, |ui| {
                    if !self.selection.is_empty() {
                        let count = self.selection.len();
                        let now = Selector::Elements(self.selection.clone());
                        ui.selectable_value(&mut t.items, now, trf!("Current selection ({count})", "현재 선택 ({count})"));
                    }
                    for set in &self.project.sets {
                        ui.selectable_value(&mut t.items, Selector::Set(set.id), &set.name);
                    }
                    for c in crate::commands::CATEGORIES {
                        ui.selectable_value(&mut t.items, Selector::Category(c), c.label());
                    }
                });
                ui.end_row();
            });
            if ui.button(tr("Delete Task", "작업 삭제")).clicked() {
                delete = true;
            }
            if delete {
                tasks.remove(i);
                self.timeline.current = None;
            }
        }
        if let (Some(first), Some(last)) = (first, last) {
            ui.separator();
            // 첫 작업 하루 전(아무것도 없는 상태)부터 마지막 작업 다음 날(완성)까지
            let (from, to) = (first - 1, last + 1);
            let mut day = self.timeline.day.unwrap_or(to).clamp(from, to);
            let mut speed = self.timeline.seconds_per_day.unwrap_or(0.2);
            ui.horizontal(|ui| {
                let play = if self.timeline.playing { tr("Stop", "중지") } else { tr("Play", "재생") };
                if ui.button(play).clicked() {
                    self.timeline.playing = !self.timeline.playing;
                    self.timeline.elapsed = 0.0;
                    if self.timeline.playing {
                        if day >= to {
                            day = from;
                        }
                        self.timeline.day = Some(day);
                        self.open_view(ViewId::ThreeD);
                    }
                }
                ui.spacing_mut().slider_width = 260.0;
                let slider = egui::Slider::new(&mut day, from..=to).show_value(false).trailing_fill(true);
                if ui.add(slider).changed() {
                    self.timeline.day = Some(day);
                    self.open_view(ViewId::ThreeD);
                }
                ui.label(date(day));
            });
            ui.horizontal(|ui| {
                ui.label(tr("Seconds per day", "하루당 초"));
                ui.add(egui::DragValue::new(&mut speed).range(0.02..=5.0).speed(0.01));
                if ui.add_enabled(self.timeline.day.is_some(), egui::Button::new(tr("Show Finished Model", "완성 모델 보기"))).clicked()
                {
                    (self.timeline.day, self.timeline.playing) = (None, false);
                }
            });
            self.timeline.seconds_per_day = Some(speed);
            if self.timeline.playing {
                self.timeline.elapsed += ui.input(|i| i.stable_dt.min(0.1));
                let steps = (self.timeline.elapsed / speed) as i64;
                self.timeline.elapsed -= steps as f32 * speed;
                day = (day + steps).min(to);
                self.timeline.day = Some(day);
                self.timeline.playing = day < to;
                ui.ctx().request_repaint();
            }
        }
        if tasks != self.project.tasks {
            self.edit(|p| p.tasks = tasks);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Category;

    #[test]
    fn dates_round_trip() {
        assert_eq!(date(0), "1970-01-01");
        for text in ["2026-12-30", "2028-02-29", "2100-03-01", "1999-12-31"] {
            assert_eq!(date(parse_date(text).unwrap()), text);
        }
        assert_eq!(parse_date("2027-02-29"), None);
        assert_eq!(parse_date("abc"), None);
    }

    #[test]
    fn walls_appear_and_are_demolished() {
        let mut p = crate::sample_project();
        let walls = analysis::members(&p, &Selector::Category(Category::Wall));
        let door = p.elements.iter().find(|e| matches!(e.kind, Kind::Opening { .. })).unwrap().id;
        let task = |start, end, kind| Task { name: "t".into(), start, end, kind, items: Selector::Category(Category::Wall) };
        p.tasks = vec![task(10, 12, TaskType::Construct), task(20, 22, TaskType::Demolish)];
        let (hidden, _) = state(&p, 9);
        assert!(hidden.contains(&walls[0]) && hidden.contains(&door));
        let (hidden, colors) = state(&p, 11);
        assert!(hidden.is_empty() && colors[&walls[0]] == TaskType::Construct.color());
        let (hidden, colors) = state(&p, 15);
        assert!(hidden.is_empty() && colors.is_empty());
        assert_eq!(state(&p, 21).1[&walls[0]], TaskType::Demolish.color());
        assert!(state(&p, 23).0.contains(&walls[0]));
    }
}
