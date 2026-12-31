//! Clash Detective 창.

use crate::analysis::{self, ClashTest, ClashType, STATUSES, Selector, Status};
use crate::i18n::{tr, trf};
use crate::view::Paint;
use crate::{App, ViewId};
use eframe::egui;

#[derive(Default)]
pub struct Panel {
    test: usize,
    result: Option<usize>,
    filter: Option<Status>,
    /// 보여 주는 충돌의 (A, B)
    focus: Option<(u64, u64)>,
    /// 나머지를 흐리게 하지 않음
    solid_others: bool,
}

impl Panel {
    pub fn paint(&self) -> Option<Paint> {
        let (a, b) = self.focus?;
        Some(Paint { colors: [(a, [0.95, 0.24, 0.20]), (b, [0.18, 0.80, 0.36])].into(), dim: !self.solid_others })
    }
}

fn selector_label(p: &crate::model::Project, s: &Selector) -> String {
    match s {
        Selector::All => tr("All", "전체").into(),
        Selector::Category(c) => c.label().into(),
        Selector::Elements(ids) => {
            let count = ids.len();
            trf!("Selected items ({count})", "선택한 객체 ({count})")
        }
        Selector::Link(id) => {
            p.underlays.iter().find(|u| u.id == *id).map_or_else(|| tr("<removed model>", "<제거된 모델>").into(), |u| u.name.clone())
        }
        Selector::Set(id) => {
            p.sets.iter().find(|s| s.id == *id).map_or_else(|| tr("<deleted set>", "<삭제된 세트>").into(), |s| s.name.clone())
        }
    }
}

fn kind_label(k: ClashType) -> &'static str {
    match k {
        ClashType::Hard => "Hard",
        ClashType::Clearance => "Clearance",
        ClashType::Duplicate => tr("Duplicate", "중복"),
    }
}

impl App {
    pub(crate) fn clash_window(&mut self, ctx: &egui::Context) {
        if !self.clash_open {
            self.clash.focus = None;
            return;
        }
        let mut open = true;
        egui::Window::new("Clash Detective")
            .open(&mut open)
            .default_pos([ctx.content_rect().right() - 490.0, 150.0])
            .default_width(460.0)
            .show(ctx, |ui| self.clash_contents(ui));
        self.clash_open = open;
    }

    fn clash_contents(&mut self, ui: &mut egui::Ui) {
        let mut tests = self.project.clash_tests.clone();
        let count = tests.len();
        self.clash.test = self.clash.test.min(count.saturating_sub(1));
        let mut run = None;
        ui.horizontal_wrapped(|ui| {
            for (i, t) in tests.iter().enumerate() {
                if ui.selectable_label(self.clash.test == i, &t.name).clicked() {
                    (self.clash.test, self.clash.result, self.clash.focus) = (i, None, None);
                }
            }
            if ui.button(tr("Add Test", "검사 추가")).clicked() {
                let name = (1..).map(|n| trf!("Test {n}", "검사 {n}")).find(|n| tests.iter().all(|t| t.name != *n));
                tests.push(ClashTest::new(name.unwrap_or_default()));
                (self.clash.test, self.clash.result, self.clash.focus) = (count, None, None);
            }
        });
        let index = self.clash.test;
        let mut delete = false;
        let mut show = None;
        let mut issue = None;
        if let Some(test) = tests.get_mut(index) {
            ui.separator();
            egui::Grid::new("clash settings").num_columns(2).show(ui, |ui| {
                ui.label(tr("Name", "이름"));
                ui.text_edit_singleline(&mut test.name);
                ui.end_row();
                for (salt, label, selector) in [("clash a", "Selection A", &mut test.a), ("clash b", "Selection B", &mut test.b)] {
                    ui.label(label);
                    egui::ComboBox::from_id_salt(salt).selected_text(selector_label(&self.project, selector)).height(420.0).show_ui(
                        ui,
                        |ui| {
                            ui.selectable_value(selector, Selector::All, tr("All", "전체"));
                            if !self.selection.is_empty() {
                                let now = Selector::Elements(self.selection.clone());
                                let text = selector_label(&self.project, &now);
                                ui.selectable_value(selector, now, text);
                            }
                            for u in self.project.underlays.iter().filter(|u| !u.mesh.is_empty()) {
                                ui.selectable_value(selector, Selector::Link(u.id), &u.name);
                            }
                            for set in &self.project.sets {
                                ui.selectable_value(selector, Selector::Set(set.id), &set.name);
                            }
                            for c in crate::commands::CATEGORIES {
                                ui.selectable_value(selector, Selector::Category(c), c.label());
                            }
                        },
                    );
                    ui.end_row();
                }
                ui.label(tr("Type", "유형"));
                egui::ComboBox::from_id_salt("clash kind").selected_text(kind_label(test.kind)).show_ui(ui, |ui| {
                    for k in [ClashType::Hard, ClashType::Clearance, ClashType::Duplicate] {
                        ui.selectable_value(&mut test.kind, k, kind_label(k));
                    }
                });
                ui.end_row();
                ui.label(tr("Tolerance", "허용치"));
                ui.add(crate::theme::length(&mut test.tolerance).range(0.0..=100000.0).speed(1.0).update_while_editing(false));
                ui.end_row();
            });
            ui.horizontal(|ui| {
                if ui.button(tr("Run", "검토")).clicked() {
                    run = Some(false);
                }
                if ui.button(tr("Run All", "모두 검토")).clicked() {
                    run = Some(true);
                }
                if ui.button(tr("Delete Test", "검사 삭제")).clicked() {
                    delete = true;
                }
                if ui.button(tr("Report…", "보고서…")).clicked() {
                    self.clash_report();
                }
                ui.checkbox(&mut self.clash.solid_others, tr("Show others solid", "다른 객체 보이기"));
            });
            ui.separator();
            let total = test.results.len();
            ui.horizontal(|ui| {
                ui.label(trf!("{total} result(s)", "결과 {total}건"));
                let all = tr("All statuses", "모든 상태");
                egui::ComboBox::from_id_salt("clash filter").selected_text(self.clash.filter.map_or(all, |s| s.label())).show_ui(
                    ui,
                    |ui| {
                        ui.selectable_value(&mut self.clash.filter, None, all);
                        for s in STATUSES {
                            ui.selectable_value(&mut self.clash.filter, Some(s), s.label());
                        }
                    },
                );
            });
            ui.horizontal(|ui| {
                if ui.button(tr("Group by object", "객체별 그룹")).clicked() {
                    analysis::auto_group(&mut test.results);
                }
                if ui.button(tr("Ungroup", "그룹 해제")).clicked() {
                    test.results.iter_mut().for_each(|r| r.group.clear());
                }
            });
            let filter = self.clash.filter;
            let mut groups: Vec<String> = test.results.iter().map(|r| r.group.clone()).filter(|g| !g.is_empty()).collect();
            groups.sort_by_key(|g| (g.len(), g.clone()));
            groups.dedup();
            groups.push(String::new());
            egui::ScrollArea::vertical().max_height(140.0).min_scrolled_height(140.0).show(ui, |ui| {
                for group in &groups {
                    let shown: Vec<usize> = (0..test.results.len())
                        .filter(|i| test.results[*i].group == *group && filter.is_none_or(|s| test.results[*i].status == s))
                        .collect();
                    if shown.is_empty() {
                        continue;
                    }
                    let mut rows = |ui: &mut egui::Ui, results: &mut Vec<analysis::ClashResult>| {
                        for &i in &shown {
                            let r = &mut results[i];
                            ui.horizontal(|ui| {
                                egui::ComboBox::from_id_salt(("clash status", i)).width(80.0).selected_text(r.status.label()).show_ui(
                                    ui,
                                    |ui| {
                                        for s in STATUSES {
                                            ui.selectable_value(&mut r.status, s, s.label());
                                        }
                                    },
                                );
                                let text = format!("{}  {:.0} mm", r.name, r.distance);
                                let detail = format!("{}\n{}", analysis::label(&self.project, r.a), analysis::label(&self.project, r.b));
                                if ui.selectable_label(self.clash.result == Some(i), text).on_hover_text(&detail).clicked() {
                                    self.clash.result = Some(i);
                                    show = Some((r.a, r.b, r.point));
                                }
                            });
                        }
                    };
                    if group.is_empty() {
                        rows(ui, &mut test.results);
                        continue;
                    }
                    let title = format!("{group} ({})", shown.len());
                    egui::CollapsingHeader::new(title).id_salt(("clash group", group)).default_open(true).show(ui, |ui| {
                        // 그룹의 상태를 한 번에 바꾼다.
                        ui.horizontal(|ui| {
                            ui.label(tr("Set all", "모두 변경"));
                            for s in STATUSES {
                                if ui.small_button(s.label()).clicked() {
                                    shown.iter().for_each(|&i| test.results[i].status = s);
                                }
                            }
                        });
                        rows(ui, &mut test.results);
                    });
                }
            });
            if let Some(r) = self.clash.result.and_then(|i| test.results.get_mut(i)) {
                ui.separator();
                ui.colored_label(egui::Color32::from_rgb(242, 80, 70), analysis::label(&self.project, r.a));
                ui.colored_label(egui::Color32::from_rgb(60, 204, 100), analysis::label(&self.project, r.b));
                ui.horizontal(|ui| {
                    ui.label(tr("Comment", "메모"));
                    ui.text_edit_singleline(&mut r.comment);
                });
                if ui.button(tr("Create BCF Issue", "BCF 이슈 만들기")).clicked() {
                    issue = Some((test.name.clone(), r.name.clone(), r.a, r.b));
                    show = Some((r.a, r.b, r.point));
                }
            }
        }
        match run {
            Some(true) => tests.iter_mut().for_each(|t| analysis::run(&self.project, t)),
            Some(false) => {
                if let Some(t) = tests.get_mut(index) {
                    analysis::run(&self.project, t);
                }
            }
            None => {}
        }
        if run.is_some() {
            (self.clash.result, self.clash.focus) = (None, None);
        }
        if delete && index < tests.len() {
            tests.remove(index);
            (self.clash.result, self.clash.focus) = (None, None);
        }
        if tests != self.project.clash_tests {
            self.edit(|p| p.clash_tests = tests);
        }
        if let Some((a, b, point)) = show {
            self.show_clash(a, b, point);
        }
        if let Some((test, name, a, b)) = issue {
            self.issue_from_clash(&test, &name, a, b);
        }
    }

    /// 3D 뷰에서 충돌 위치를 가까이 보여 준다.
    fn show_clash(&mut self, a: u64, b: u64, point: glam::DVec3) {
        self.open_view(ViewId::ThreeD);
        self.selection.clear();
        self.clash.focus = Some((a, b));
        let prisms = self.project.prisms();
        // 두 객체 중 작은 쪽이 잘 보이는 거리
        let size = [a, b]
            .iter()
            .filter_map(|id| {
                let mut camera = self.cam3;
                if let Some((u, o)) = self.project.link_object(*id) {
                    let (lo, hi) = u.bounds(o)?;
                    return Some((hi - lo).length() * 2.5);
                }
                self.project.element(*id)?;
                camera.fit(&prisms.iter().filter(|s| s.owner == *id).cloned().collect::<Vec<_>>());
                Some(camera.distance)
            })
            .fold(f64::MAX, f64::min);
        self.cam3.target = point;
        self.cam3.distance = size.clamp(3000.0, 30000.0);
    }

    fn clash_report(&mut self) {
        let dialog = rfd::FileDialog::new().add_filter("HTML", &["html"]).add_filter("CSV", &["csv"]).set_file_name("clash-report.html");
        let Some(path) = dialog.save_file() else { return };
        let csv = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv"));
        let text = if csv {
            analysis::report_csv(&self.project, &self.project.clash_tests)
        } else {
            analysis::report_html(&self.project, &self.project.clash_tests)
        };
        self.message = match std::fs::write(&path, text) {
            Ok(()) => tr("Saved", "저장했습니다").into(),
            Err(e) => e.to_string(),
        };
    }
}
