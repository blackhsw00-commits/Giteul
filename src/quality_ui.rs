//! 모델 품질 검사 창.

use crate::i18n::{tr, trf};
use crate::model::Project;
use crate::quality::{self, Check, Fix, Issue, Severity};
use crate::view::Camera2D;
use crate::{App, ViewId};
use eframe::egui;

#[derive(Default)]
pub struct Panel {
    pub open: bool,
    issues: Vec<Issue>,
    /// 검사한 때의 모델. 모델이 바뀌면 다시 검사한다.
    seen: Option<Box<Project>>,
    severity: Option<Severity>,
    check: Option<Check>,
    /// None: 전부, Some(false): 프로젝트, Some(true): 링크 모델
    linked: Option<bool>,
    selected: Option<usize>,
    /// 적용 전 미리 보기: (수정, 바뀔 내용)
    preview: Option<(Vec<Fix>, Vec<String>)>,
    /// 손상 파일 복구 결과
    repair: Option<Repair>,
}

struct Repair {
    project: Project,
    changes: Vec<String>,
    left: Vec<Issue>,
}

fn lines(ui: &mut egui::Ui, id: &str, list: &[String]) {
    egui::ScrollArea::vertical().id_salt(id).max_height(110.0).show(ui, |ui| {
        for line in list.iter().take(200) {
            ui.label(egui::RichText::new(line).small());
        }
        if list.len() > 200 {
            ui.label(trf!("… and {} more", "… 외 {}건", list.len() - 200));
        }
    });
}

impl App {
    pub(crate) fn quality_window(&mut self, ctx: &egui::Context) {
        if !self.quality.open {
            return;
        }
        if self.quality.seen.as_deref() != Some(&self.project) {
            self.quality.issues = quality::check(&self.project);
            self.quality.seen = Some(Box::new(self.project.clone()));
            self.quality.selected = None;
            self.quality.preview = None;
        }
        let mut open = true;
        egui::Window::new(tr("Model Check", "모델 검사"))
            .open(&mut open)
            .default_pos([ctx.content_rect().right() - 520.0, 110.0])
            .default_width(490.0)
            .show(ctx, |ui| self.quality_contents(ui));
        self.quality.open = open;
    }

    fn show_issue(&mut self, issue: &Issue, three_d: bool) {
        let element = self.project.element(issue.id).is_some() || self.project.link_object(issue.id).is_some();
        self.hidden.remove(&issue.id);
        let level = issue.level.filter(|l| self.project.level(*l).is_some()).or_else(|| self.project.levels.first().map(|l| l.id));
        if three_d {
            self.open_view(ViewId::ThreeD);
            if let Some(at) = issue.at {
                self.cam3.target = at + glam::DVec3::new(0.0, 0.0, 1500.0);
                self.cam3.distance = 10_000.0;
            }
        } else if let Some(level) = level {
            self.open_view(ViewId::Plan(level, 0));
            if let Some(at) = issue.at {
                let scale = self.cam2.get(&level).map_or(0.08, |c| c.scale);
                // 오른쪽의 검사 창에 가리지 않게 화면 왼쪽에 둔다.
                let center = at.truncate() + glam::DVec2::new(250.0 / scale, 0.0);
                self.cam2.insert(level, Camera2D { center, scale });
            }
        }
        self.selection = if element { vec![issue.id] } else { vec![] };
    }

    fn preview_fixes(&mut self, fixes: Vec<Fix>) {
        let mut copy = self.project.clone();
        let (_, outcome) = copy.apply_edit(|p| quality::apply_all(p, &fixes));
        let changes = match outcome.rejected {
            Some(reason) => {
                self.message = reason;
                return;
            }
            None => quality::difference(&self.project, &copy),
        };
        self.quality.preview = Some((fixes, changes));
    }

    fn quality_contents(&mut self, ui: &mut egui::Ui) {
        let count = |s: Severity| self.quality.issues.iter().filter(|i| i.severity == s).count();
        ui.label(trf!(
            "Errors {} / Warnings {} / Info {}",
            "오류 {} / 경고 {} / 정보 {}",
            count(Severity::Error),
            count(Severity::Warning),
            count(Severity::Info)
        ));
        ui.horizontal(|ui| {
            let filter = &mut self.quality;
            egui::ComboBox::from_id_salt("quality severity")
                .selected_text(filter.severity.map_or(tr("All severities", "모든 심각도"), Severity::label))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut filter.severity, None, tr("All severities", "모든 심각도"));
                    for s in [Severity::Error, Severity::Warning, Severity::Info] {
                        ui.selectable_value(&mut filter.severity, Some(s), s.label());
                    }
                });
            egui::ComboBox::from_id_salt("quality check")
                .width(180.0)
                .selected_text(filter.check.map_or(tr("All checks", "모든 검사"), Check::label))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut filter.check, None, tr("All checks", "모든 검사"));
                    for c in Check::ALL {
                        ui.selectable_value(&mut filter.check, Some(c), c.label());
                    }
                });
            let scope = |v: Option<bool>| match v {
                None => tr("Project and links", "프로젝트+링크"),
                Some(false) => tr("Project only", "프로젝트만"),
                Some(true) => tr("Links only", "링크만"),
            };
            egui::ComboBox::from_id_salt("quality scope").selected_text(scope(filter.linked)).show_ui(ui, |ui| {
                for v in [None, Some(false), Some(true)] {
                    ui.selectable_value(&mut filter.linked, v, scope(v));
                }
            });
        });
        let (severity, check, linked) = (self.quality.severity, self.quality.check, self.quality.linked);
        let shown: Vec<usize> = (0..self.quality.issues.len())
            .filter(|i| {
                let x = &self.quality.issues[*i];
                severity.is_none_or(|s| s == x.severity)
                    && check.is_none_or(|c| c == x.check)
                    && linked.is_none_or(|l| l != x.model.is_empty())
            })
            .collect();
        let mut clicked = None;
        egui::ScrollArea::vertical().id_salt("quality list").max_height(200.0).min_scrolled_height(200.0).show(ui, |ui| {
            if shown.is_empty() {
                ui.label(tr("No problems found", "문제가 없습니다"));
            }
            for &i in &shown {
                let x = &self.quality.issues[i];
                let fixable = if x.fix.is_some() { tr(" [fixable]", " [수정 가능]") } else { "" };
                let model = if x.model.is_empty() { String::new() } else { format!("[{}] ", x.model) };
                let text = format!("{} · {} · {model}{} {}{fixable}", x.severity.label(), x.check.label(), x.id, x.name);
                if ui.selectable_label(self.quality.selected == Some(i), text).on_hover_text(&x.text).clicked() {
                    clicked = Some(i);
                }
            }
        });
        if let Some(i) = clicked {
            self.quality.selected = Some(i);
            self.quality.preview = None;
            let issue = self.quality.issues[i].clone();
            if issue.at.is_some() || self.project.element(issue.id).is_some() || !issue.model.is_empty() {
                self.show_issue(&issue, self.view == ViewId::ThreeD);
            }
        }
        if let Some(issue) = self.quality.selected.and_then(|i| self.quality.issues.get(i)).cloned() {
            ui.separator();
            ui.label(&issue.text);
            let at = issue.at.map_or_else(|| "-".into(), |p| format!("{:.0}, {:.0}, {:.0}", p.x, p.y, p.z));
            ui.label(trf!("ID {} / Location {at}", "ID {} / 위치 {at}", issue.id));
            ui.horizontal(|ui| {
                if ui.button(tr("Show in Plan", "평면에서 보기")).clicked() {
                    self.show_issue(&issue, false);
                }
                if ui.button(tr("Show in 3D", "3D에서 보기")).clicked() {
                    self.show_issue(&issue, true);
                }
                if let Some(fix) = &issue.fix
                    && ui.button(tr("Preview Fix", "수정 미리 보기")).clicked()
                {
                    self.preview_fixes(vec![fix.clone()]);
                }
            });
        }
        ui.separator();
        ui.horizontal(|ui| {
            let all: Vec<Fix> = shown.iter().filter_map(|&i| self.quality.issues.get(i)?.fix.clone()).collect();
            if ui.add_enabled(!all.is_empty(), egui::Button::new(tr("Preview All Shown", "표시된 것 모두 미리 보기"))).clicked() {
                self.preview_fixes(all);
            }
            if ui.button(tr("Repair File…", "손상 파일 복구…")).clicked()
                && let Some(path) = rfd::FileDialog::new().add_filter(tr("Giteul Project", "기틀 프로젝트"), &["gtl"]).pick_file()
            {
                match Project::read_unchecked(&path) {
                    Ok(damaged) => {
                        let (project, changes, left) = quality::repair(damaged);
                        self.quality.repair = Some(Repair { project, changes, left });
                    }
                    Err(e) => self.message = e,
                }
            }
        });
        if let Some((fixes, changes)) = self.quality.preview.clone() {
            ui.label(tr("Before → After (can be undone with Undo)", "수정 전 → 수정 후 (Undo로 되돌릴 수 있습니다)"));
            lines(ui, "quality preview", &changes);
            ui.horizontal(|ui| {
                if ui.button(tr("Apply", "적용")).clicked() {
                    self.edit(|p| quality::apply_all(p, &fixes));
                    self.quality.preview = None;
                }
                if ui.button(tr("Cancel", "취소")).clicked() {
                    self.quality.preview = None;
                }
            });
        }
        let mut close = false;
        let mut opened = None;
        if let Some(r) = &self.quality.repair {
            ui.separator();
            ui.label(trf!("Repair: {} change(s), {} problem(s) left", "복구: 변경 {}건, 남은 문제 {}건", r.changes.len(), r.left.len()));
            lines(ui, "quality repair", &r.changes);
            let usable = r.project.validate();
            if let Err(e) = &usable {
                ui.label(e);
            }
            ui.horizontal(|ui| {
                if ui.add_enabled(usable.is_ok(), egui::Button::new(tr("Open Repaired Copy", "복구본 열기"))).clicked() {
                    opened = Some(r.project.clone());
                }
                close = ui.button(tr("Discard", "버리기")).clicked();
            });
        }
        if let Some(project) = opened
            && self.confirm_discard()
        {
            // 원본 파일은 그대로 두고, 이름 없는 새 프로젝트로 연다.
            self.replace_project(project, None);
            self.saved = Project::new();
            close = true;
        }
        if close {
            self.quality.repair = None;
        }
    }
}
