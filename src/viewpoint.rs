//! 저장 뷰포인트와 레드라인 (Navisworks의 Saved Viewpoints).

use crate::i18n::{tr, trf};
use crate::model::ViewSettings;
use crate::view::Camera3D;
use crate::{App, ViewId};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke};
use glam::DVec3;
use serde::{Deserialize, Serialize};

/// 화면 가운데를 원점, 화면 높이를 1로 한 선
pub type Line = Vec<[f32; 2]>;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Viewpoint {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub comment: String,
    pub target: DVec3,
    pub yaw: f64,
    pub pitch: f64,
    pub distance: f64,
    #[serde(default)]
    pub ortho: bool,
    pub settings: ViewSettings,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub redlines: Vec<Line>,
}

impl Viewpoint {
    fn capture(name: String, camera: &Camera3D, settings: ViewSettings, mut hidden: Vec<u64>) -> Self {
        hidden.sort_unstable();
        let Camera3D { target, yaw, pitch, distance, ortho, .. } = *camera;
        Viewpoint { name, comment: String::new(), target, yaw, pitch, distance, ortho, settings, hidden, redlines: vec![] }
    }

    /// 지금 화면이 이 뷰포인트의 시점인가. 레드라인은 그때만 보인다.
    fn matches(&self, camera: &Camera3D) -> bool {
        self.target.distance(camera.target) < 0.5
            && (self.yaw - camera.yaw).abs() < 1e-6
            && (self.pitch - camera.pitch).abs() < 1e-6
            && (self.distance - camera.distance).abs() < 0.5
            && self.ortho == camera.ortho
    }

    pub(crate) fn apply(&self, camera: &mut Camera3D) {
        (camera.target, camera.yaw, camera.pitch, camera.distance, camera.ortho) =
            (self.target, self.yaw, self.pitch, self.distance, self.ortho);
    }
}

#[derive(Default)]
pub struct Panel {
    pub open: bool,
    current: Option<usize>,
    redline: bool,
    stroke: Line,
}

impl Panel {
    /// 선을 그리는 중이면 화면 조작을 막는다.
    pub fn redlining(&self) -> bool {
        self.open && self.redline
    }
}

impl App {
    fn settings_3d(&self) -> ViewSettings {
        self.project.view_settings.get("3d").copied().unwrap_or_default()
    }

    pub(crate) fn viewpoint_window(&mut self, ctx: &egui::Context) {
        if !self.viewpoints.open {
            self.viewpoints.redline = false;
            return;
        }
        let mut open = true;
        egui::Window::new(tr("Saved Viewpoints", "저장 뷰포인트"))
            .open(&mut open)
            .default_pos([ctx.content_rect().right() - 340.0, 150.0])
            .default_width(300.0)
            .show(ctx, |ui| self.viewpoint_contents(ui));
        self.viewpoints.open = open;
    }

    fn viewpoint_contents(&mut self, ui: &mut egui::Ui) {
        let mut list = self.project.viewpoints.clone();
        let current = self.viewpoints.current.filter(|i| *i < list.len());
        let mut restore = None;
        if ui.button(tr("Save Viewpoint", "뷰포인트 저장")).clicked() {
            let name = (1..).map(|n| trf!("View {n}", "뷰 {n}")).find(|n| list.iter().all(|v| v.name != *n)).unwrap_or_default();
            list.push(Viewpoint::capture(name, &self.cam3, self.settings_3d(), self.hidden.iter().copied().collect()));
            self.viewpoints.current = Some(list.len() - 1);
            self.open_view(ViewId::ThreeD);
        }
        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
            for (i, v) in list.iter().enumerate() {
                if ui.selectable_label(current == Some(i), &v.name).clicked() {
                    restore = Some(i);
                }
            }
        });
        if let Some(i) = current {
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(tr("Name", "이름"));
                ui.text_edit_singleline(&mut list[i].name);
            });
            ui.label(tr("Comment", "메모"));
            ui.text_edit_multiline(&mut list[i].comment);
            let mut delete = false;
            ui.horizontal(|ui| {
                if ui.button(tr("Update", "갱신")).clicked() {
                    let old = &list[i];
                    let mut new =
                        Viewpoint::capture(old.name.clone(), &self.cam3, self.settings_3d(), self.hidden.iter().copied().collect());
                    new.comment = old.comment.clone();
                    list[i] = new;
                }
                delete = ui.button(tr("Delete", "삭제")).clicked();
            });
            ui.horizontal(|ui| {
                if ui.selectable_label(self.viewpoints.redline, tr("Redline", "레드라인")).clicked() {
                    self.viewpoints.redline = !self.viewpoints.redline;
                    if self.viewpoints.redline {
                        restore = Some(i);
                    }
                }
                if ui.add_enabled(!list[i].redlines.is_empty(), egui::Button::new(tr("Erase Redlines", "레드라인 지우기"))).clicked()
                {
                    list[i].redlines.clear();
                }
            });
            if delete {
                list.remove(i);
                self.viewpoints.current = None;
                self.viewpoints.redline = false;
            }
        }
        if list != self.project.viewpoints {
            self.edit(|p| p.viewpoints = list);
        }
        if let Some(i) = restore {
            self.restore_viewpoint(i);
        }
    }

    fn restore_viewpoint(&mut self, index: usize) {
        let Some(v) = self.project.viewpoints.get(index).cloned() else { return };
        self.open_view(ViewId::ThreeD);
        v.apply(&mut self.cam3);
        self.need_fit = false;
        self.hidden = v.hidden.iter().copied().collect();
        if v.settings != self.settings_3d() {
            self.edit(|p| p.view_settings.insert("3d".to_string(), v.settings));
        }
        self.viewpoints.current = Some(index);
    }

    /// 지금 화면에 보이는 레드라인의 주인: 이슈 뷰포인트(이슈 창) 또는 저장 뷰포인트
    fn redline_target(&self) -> Option<(Option<(String, String)>, usize, &Viewpoint)> {
        if let Some((topic, view)) = self.issues.shown() {
            let found = self.project.issues.iter().find(|t| t.guid == topic).and_then(|t| t.views.iter().find(|v| v.guid == view));
            if let Some(v) = found.filter(|v| v.view.matches(&self.cam3)) {
                return Some((Some((topic.to_string(), view.to_string())), 0, &v.view));
            }
        }
        let index = self.viewpoints.current.filter(|_| self.viewpoints.open)?;
        self.project.viewpoints.get(index).filter(|v| v.matches(&self.cam3)).map(|v| (None, index, v))
    }

    pub(crate) fn shown_redlines(&self) -> Vec<Line> {
        self.redline_target().map_or(vec![], |(_, _, v)| v.redlines.clone())
    }

    /// 3D 화면 위에 레드라인을 그리고, 그리기 상태면 끌어서 선을 더한다.
    pub(crate) fn redline_overlay(&mut self, ui: &egui::Ui, rect: Rect, response: &egui::Response) {
        let Some((issue, index, view)) = self.redline_target() else {
            self.viewpoints.stroke.clear();
            return;
        };
        let to_screen = |p: &[f32; 2]| rect.center() + egui::vec2(p[0], p[1]) * rect.height();
        let painter = ui.painter_at(rect);
        let pen = Stroke::new(3.0, Color32::from_rgb(255, 69, 58));
        for line in view.redlines.iter().chain([&self.viewpoints.stroke]) {
            let points: Vec<Pos2> = line.iter().map(to_screen).collect();
            if points.len() > 1 {
                painter.add(egui::Shape::line(points, pen));
            }
        }
        let drawing = if issue.is_some() { self.issues.redline } else { self.viewpoints.redline };
        if !drawing {
            return;
        }
        if response.dragged_by(egui::PointerButton::Primary) {
            if let Some(p) = response.interact_pointer_pos() {
                let at = (p - rect.center()) / rect.height();
                if self.viewpoints.stroke.last().is_none_or(|l| (l[0] - at.x).abs() + (l[1] - at.y).abs() > 0.004) {
                    self.viewpoints.stroke.push([at.x, at.y]);
                }
            }
        } else if self.viewpoints.stroke.len() > 1 {
            let line = std::mem::take(&mut self.viewpoints.stroke);
            self.edit(|p| {
                let target = match &issue {
                    Some((topic, view)) => p
                        .issues
                        .iter_mut()
                        .filter(|t| t.guid == *topic)
                        .flat_map(|t| &mut t.views)
                        .find(|v| v.guid == *view)
                        .map(|v| &mut v.view),
                    None => p.viewpoints.get_mut(index),
                };
                if let Some(v) = target {
                    v.redlines.push(line);
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewpoint_restores_the_camera_and_survives_saving() {
        let mut camera = Camera3D::new();
        camera.yaw = 0.7;
        let mut v = Viewpoint::capture("a".into(), &camera, ViewSettings::default(), vec![5, 2]);
        v.redlines.push(vec![[0.0, 0.0], [0.1, 0.1]]);
        let mut other = Camera3D::new();
        assert!(!v.matches(&other));
        v.apply(&mut other);
        assert!(v.matches(&other) && v.hidden == vec![2, 5]);
        let mut p = crate::model::Project::new();
        p.viewpoints.push(v);
        let text = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<crate::model::Project>(&text).unwrap().viewpoints, p.viewpoints);
    }
}
