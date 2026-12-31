//! 패밀리 편집기 화면

use crate::family::Section;
use crate::family::*;
use crate::i18n::{tr, trf};
use crate::model::{History, Kind, Project};
use crate::view::{self, Camera3D};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Sense, Shape, Stroke, Vec2};
use eframe::egui_wgpu;
use glam::DVec2;
use std::path::PathBuf;

const PLANE: Color32 = Color32::from_rgb(90, 200, 120);
use crate::theme::{self};
fn axes() -> [&'static str; 3] {
    [tr("Left/Right (X)", "좌우 (X)"), tr("Front/Back (Y)", "앞뒤 (Y)"), tr("Height (Z)", "높이 (Z)")]
}

pub enum Outcome {
    None,
    Close,
    Load(Family),
}

/// 곡면 예시: 원판 상판, 원기둥 기둥, 원뿔대 받침
fn section_name(s: &Section) -> &'static str {
    if s.horizontal {
        return tr("Horizontal Sweep", "수평 스윕");
    }
    match (s.top.is_empty(), s.path.is_empty()) {
        (true, true) => tr("Extrusion", "돌출"),
        (false, true) => tr("Blend", "블렌드"),
        (true, false) => tr("Sweep", "스윕"),
        (false, false) => tr("Swept Blend", "스윕 블렌드"),
    }
}

fn percent_row(ui: &mut egui::Ui, point: &mut [f64; 2], range: std::ops::RangeInclusive<f64>) {
    ui.horizontal(|ui| {
        for v in point.iter_mut() {
            let mut percent = *v * 100.0;
            if ui.add(egui::DragValue::new(&mut percent).range(range.clone()).suffix("%")).changed() {
                *v = percent / 100.0;
            }
        }
    });
}

/// 단면 점과 경로 점 편집. 윗면은 아랫면과 점의 수가 같게 유지한다.
/// 단면을 화면에서 편집한다. 끌기: 점 이동, 두 번 클릭: 점 추가, 오른쪽 클릭: 점 삭제. 구속한 축은 움직이지 않는다.
/// 캔버스에서 고른 점. 구속을 추가하거나 함께 옮길 때 쓴다.
fn picked_points(ui: &egui::Ui, key: egui::Id) -> Vec<usize> {
    ui.data(|d| d.get_temp::<Vec<usize>>(key)).unwrap_or_default()
}

/// 구속 목록에서 가리킨 구속의 점
fn hinted_points(ui: &egui::Ui, key: egui::Id) -> Vec<usize> {
    ui.data(|d| d.get_temp::<Vec<usize>>(key.with("hint"))).unwrap_or_default()
}

fn draw_points(ui: &egui::Ui, painter: &egui::Painter, points: &[Pos2], key: egui::Id, locked: &[usize]) {
    let (picked, hinted) = (picked_points(ui, key), hinted_points(ui, key));
    let ink = ui.visuals().text_color();
    let orange = Color32::from_rgb(255, 159, 10);
    for (i, p) in points.iter().enumerate() {
        if hinted.contains(&i) {
            painter.circle_stroke(*p, 9.0, Stroke::new(2.0, Color32::from_rgb(70, 200, 110)));
        }
        if picked.contains(&i) {
            painter.circle_stroke(*p, 6.5, Stroke::new(2.0, Color32::WHITE));
        }
        painter.circle_filled(*p, 4.0, if locked.contains(&i) { orange } else { crate::BLUE });
        // 오른쪽 끝의 점은 번호를 왼쪽에 적는다.
        let (offset, align) =
            if p.x > painter.clip_rect().right() - 28.0 { (-7.0, Align2::RIGHT_BOTTOM) } else { (7.0, Align2::LEFT_BOTTOM) };
        painter.text(*p + egui::vec2(offset, -7.0), align, format!("P{i}"), FontId::proportional(11.0), ink);
    }
}

/// 누르기와 끌기. Shift로 여러 점을 고르고, 고른 점 중 하나를 끌면 함께 움직인다.
/// 돌려주는 값은 (옮길 점 번호, 이동량)이다.
fn drag_points(
    ui: &egui::Ui,
    response: &egui::Response,
    points: &[Pos2],
    key: egui::Id,
    ratio: &dyn Fn(Pos2) -> [f64; 2],
) -> Option<(Vec<usize>, [f64; 2])> {
    let near = |p: Pos2| (0..points.len()).find(|&i| points[i].distance(p) < 10.0);
    let mut picked = picked_points(ui, key);
    picked.retain(|&i| i < points.len());
    let shift = ui.input(|i| i.modifiers.shift);
    let pointer = response.interact_pointer_pos();
    if response.clicked() {
        match pointer.and_then(near) {
            Some(i) if shift && picked.contains(&i) => picked.retain(|&x| x != i),
            Some(i) if shift => picked.push(i),
            Some(i) => picked = vec![i],
            None if !shift => picked.clear(),
            None => {}
        }
    }
    let drag = key.with("drag");
    if response.drag_started() {
        // 끌기가 시작된 곳(누른 위치)의 점을 잡는다.
        let origin = ui.input(|input| input.pointer.press_origin());
        if let Some((i, at)) = origin.and_then(|p| Some((near(p)?, p))) {
            if !picked.contains(&i) {
                picked = vec![i];
            }
            ui.data_mut(|d| d.insert_temp(drag, (i, ratio(at))));
        }
    }
    let mut moved = None;
    if let (true, Some((i, last)), Some(p)) = (response.dragged(), ui.data(|d| d.get_temp::<(usize, [f64; 2])>(drag)), pointer) {
        let now = ratio(p);
        if now != last {
            ui.data_mut(|d| d.insert_temp(drag, (i, now)));
            moved = Some((picked.clone(), [now[0] - last[0], now[1] - last[1]]));
        }
    }
    if response.drag_stopped() {
        ui.data_mut(|d| d.remove_temp::<(usize, [f64; 2])>(drag));
    }
    ui.data_mut(|d| d.insert_temp(key, picked));
    moved
}

fn profile_canvas(ui: &mut egui::Ui, s: &mut Section, key: egui::Id) {
    const SIZE: f32 = 220.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(SIZE, SIZE), egui::Sense::click_and_drag());
    let area = rect.shrink(10.0);
    let screen = |p: [f64; 2]| egui::pos2(area.left() + p[0] as f32 * area.width(), area.bottom() - p[1] as f32 * area.height());
    // 5% 간격에 맞춘다.
    let ratio = |p: egui::Pos2| {
        let snap = |v: f32| ((v as f64 * 20.0).round() / 20.0).clamp(0.0, 1.0);
        [snap((p.x - area.left()) / area.width()), snap((area.bottom() - p.y) / area.height())]
    };
    let painter = ui.painter_at(rect);
    let ink = ui.visuals().text_color();
    painter.rect_stroke(area, 0.0, egui::Stroke::new(1.0, ink.gamma_multiply(0.25)), egui::StrokeKind::Inside);
    let points: Vec<egui::Pos2> = s.profile.iter().map(|p| screen(*p)).collect();
    painter.add(egui::Shape::closed_line(points.clone(), egui::Stroke::new(1.5, ink)));
    let locked: Vec<usize> = s.locks.iter().map(|l| l.0).collect();
    draw_points(ui, &painter, &points, key, &locked);
    if let Some((chosen, delta)) = drag_points(ui, &response, &points, key, &ratio) {
        for i in chosen {
            let held: Vec<usize> = s.locks.iter().filter(|l| l.0 == i).map(|l| l.1).collect();
            if let Some(point) = s.profile.get_mut(i) {
                for axis in (0..2).filter(|a| !held.contains(a)) {
                    point[axis] = (point[axis] + delta[axis]).clamp(0.0, 1.0);
                }
            }
        }
    }
    let near = |p: egui::Pos2| (0..points.len()).find(|&i| points[i].distance(p) < 10.0);
    let Some(p) = response.interact_pointer_pos() else { return };
    if response.double_clicked() && near(p).is_none() {
        // 가장 가까운 변에 끼워 넣는다.
        let distance = |i: usize| {
            let (a, b) = (points[i], points[(i + 1) % points.len()]);
            let t = ((p - a).dot(b - a) / (b - a).length_sq().max(1.0)).clamp(0.0, 1.0);
            p.distance(a + (b - a) * t)
        };
        if let Some(edge) = (0..points.len()).min_by(|&a, &b| distance(a).total_cmp(&distance(b))) {
            s.insert_point(edge + 1, ratio(p));
            ui.data_mut(|d| d.remove_temp::<Vec<usize>>(key));
        }
    }
    if response.secondary_clicked() {
        if let Some(i) = near(p) {
            s.remove_point(i);
            ui.data_mut(|d| d.remove_temp::<Vec<usize>>(key));
        }
    }
}

/// 점을 넣거나 지운 위치. 구속의 점 번호를 맞추는 데 쓴다.
enum PointEdit {
    Inserted(usize),
    Removed(usize),
}

/// 점 목록을 화면에서 편집한다. lo..hi는 가로·세로의 값 범위, editable이면 점을 더하고 지울 수 있다.
fn point_canvas(
    ui: &mut egui::Ui,
    points: &mut Vec<[f64; 2]>,
    closed: bool,
    (lo, hi): (f64, f64),
    editable: bool,
    key: egui::Id,
) -> Option<PointEdit> {
    const SIZE: f32 = 180.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(SIZE, SIZE), Sense::click_and_drag());
    let area = rect.shrink(10.0);
    let span = (hi - lo) as f32;
    let screen = |p: [f64; 2]| {
        egui::pos2(area.left() + (p[0] - lo) as f32 / span * area.width(), area.bottom() - (p[1] - lo) as f32 / span * area.height())
    };
    let ratio = |p: egui::Pos2| {
        let snap = |t: f32| (((lo as f32 + t * span) as f64 * 20.0).round() / 20.0).clamp(lo, hi);
        [snap((p.x - area.left()) / area.width()), snap((area.bottom() - p.y) / area.height())]
    };
    let painter = ui.painter_at(rect);
    let ink = ui.visuals().text_color();
    painter.rect_stroke(area, 0.0, Stroke::new(1.0, ink.gamma_multiply(0.25)), egui::StrokeKind::Inside);
    let shown: Vec<Pos2> = points.iter().map(|p| screen(*p)).collect();
    let line =
        if closed { Shape::closed_line(shown.clone(), Stroke::new(1.5, ink)) } else { Shape::line(shown.clone(), Stroke::new(1.5, ink)) };
    painter.add(line);
    draw_points(ui, &painter, &shown, key, &[]);
    if let Some((chosen, delta)) = drag_points(ui, &response, &shown, key, &ratio) {
        for i in chosen {
            if let Some(point) = points.get_mut(i) {
                *point = [(point[0] + delta[0]).clamp(lo, hi), (point[1] + delta[1]).clamp(lo, hi)];
            }
        }
    }
    let near = |p: Pos2| (0..shown.len()).find(|&i| shown[i].distance(p) < 10.0);
    let p = response.interact_pointer_pos().filter(|_| editable)?;
    if response.double_clicked() && near(p).is_none() {
        let count = shown.len();
        let edges = if closed { count } else { count.saturating_sub(1) };
        let distance = |i: usize| {
            let (a, b) = (shown[i], shown[(i + 1) % count]);
            let t = ((p - a).dot(b - a) / (b - a).length_sq().max(1.0)).clamp(0.0, 1.0);
            p.distance(a + (b - a) * t)
        };
        let at = (0..edges).min_by(|&a, &b| distance(a).total_cmp(&distance(b))).map_or(count, |e| e + 1);
        points.insert(at, ratio(p));
        ui.data_mut(|d| d.remove_temp::<Vec<usize>>(key));
        return Some(PointEdit::Inserted(at));
    }
    if response.secondary_clicked() && points.len() > if closed { 3 } else { 2 } {
        if let Some(i) = near(p) {
            points.remove(i);
            ui.data_mut(|d| d.remove_temp::<Vec<usize>>(key));
            return Some(PointEdit::Removed(i));
        }
    }
    None
}

/// 윗면 단면, 스윕 경로의 직접 편집과 단면의 회전·뒤집기
fn shape_tools(ui: &mut egui::Ui, s: &mut Section) {
    ui.horizontal_wrapped(|ui| {
        // 상자 중심을 기준으로 하므로 범위를 벗어나지 않는다. 평면에 잠긴 점이 있으면 쓸 수 없다.
        let free = s.locks.is_empty() && s.top_locks.is_empty();
        let locked = tr("Points are locked to planes", "평면에 잠긴 점이 있습니다");
        let turn =
            ui.add_enabled(free, egui::Button::new(tr("Rotate Profile 90°", "단면 90° 회전"))).on_disabled_hover_text(locked).clicked();
        let flip = ui.add_enabled(free, egui::Button::new(tr("Mirror Profile", "단면 뒤집기"))).on_disabled_hover_text(locked).clicked();
        if turn || flip {
            for p in s.profile.iter_mut().chain(&mut s.top) {
                *p = if turn { [1.0 - p[1], p[0]] } else { [1.0 - p[0], p[1]] };
            }
        }
        if s.path.len() > 1 && ui.button(tr("Reverse Path", "경로 방향 반전")).clicked() {
            s.reverse_path();
        }
        if s.path.len() > 1 {
            ui.add(egui::DragValue::new(&mut s.turn).range(-360.0..=360.0).prefix(tr("Angle ", "각도 ")).suffix("°"));
        }
    });
}

/// 구속을 거는 대상
#[derive(Clone, Copy, PartialEq)]
enum Target {
    /// 닫힌 단면
    Profile,
    /// 열린 경로. true면 평면 경로(수평 스윕), false면 높이별 이동량
    Path(bool),
}

/// 점 구속 목록: 추가, 점 번호와 값 수정, 삭제. 캔버스에서 고른 점이 있으면 그 점으로 추가한다.
/// issues는 문제가 있는 구속이며 그 자리에 원인을 보인다.
fn constraint_list(
    ui: &mut egui::Ui,
    list: &mut Vec<crate::constraint::Constraint>,
    count: usize,
    key: egui::Id,
    target: Target,
    issues: &[crate::constraint::Issue],
) {
    use crate::constraint::Constraint as C;
    let last = count.saturating_sub(1);
    let picked = picked_points(ui, key);
    ui.label(tr("Constraints (Shift-click points on the canvas first)", "구속 (캔버스에서 Shift-클릭으로 점을 먼저 선택)"));
    ui.menu_button(tr("Add Constraint", "구속 추가"), |ui| {
        let value = || "100".to_string();
        for mut c in [
            C::Horizontal(0, 1.min(last)),
            C::Vertical(0, last),
            C::Coincident(0, 1.min(last)),
            C::Distance(0, 1.min(last), value()),
            C::Radius(0, 1.min(last), value()),
            C::Angle(1.min(last), 0, last, "90".into()),
            C::Midpoint(1.min(last), 0, 2.min(last)),
            C::Symmetric(0, 1.min(last), 0),
            C::Equal(0, 1.min(last), 1.min(last), 2.min(last)),
            C::Parallel(0, 1.min(last), 3.min(last), 2.min(last)),
            C::Perpendicular(0, 1.min(last), 1.min(last), 2.min(last)),
            C::Offset(0, 0, "0".into()),
            C::Edge(0, 0, value()),
            C::LineDistance(0, 1.min(last), 2.min(last), value()),
            C::Direction(0, 1.min(last), "0".into()),
        ] {
            let fits = match target {
                Target::Profile => true,
                // 열린 경로에 맞지 않는 구속은 빼고, 상자 기준 치수는 평면 경로에만 둔다.
                Target::Path(plan) => !matches!(c, C::Radius(..) | C::Symmetric(..)) && (plan || !matches!(c, C::Offset(..) | C::Edge(..))),
            };
            if !fits {
                continue;
            }
            if let (Target::Path(_), C::Angle(a, b, c, _)) = (target, &mut c) {
                (*a, *b, *c) = (0, 1.min(last), 2.min(last));
            }
            if ui.button(c.label()).clicked() {
                let mut slots = c.points_mut();
                if picked.len() >= slots.len() {
                    slots.iter_mut().zip(&picked).for_each(|(slot, p)| **slot = *p);
                }
                list.push(c);
                ui.close();
            }
        }
    });
    let mut remove = None;
    let mut hint = Vec::new();
    for (i, c) in list.iter_mut().enumerate() {
        let issue = issues.iter().find(|x| x.index == i);
        let color = issue.map(|x| if x.kind.is_error() { Color32::from_rgb(255, 130, 110) } else { Color32::from_rgb(255, 200, 90) });
        let row = ui.horizontal_wrapped(|ui| {
            let title = egui::RichText::new(format!("#{} {}", i + 1, c.label()));
            ui.label(color.map_or(title.clone(), |color| title.color(color)));
            for point in c.points_mut() {
                ui.add(egui::DragValue::new(point).range(0..=last).speed(0.05).prefix("P"));
            }
            if let C::Symmetric(_, _, axis) | C::Offset(_, axis, _) | C::Edge(_, axis, _) = c {
                if ui.button(if *axis == 0 { "X" } else { "Y" }).clicked() {
                    *axis = 1 - (*axis).min(1);
                }
            }
            if let Some(expr) = c.expr() {
                ui.add(egui::TextEdit::singleline(expr).desired_width(80.0));
            }
            if ui.small_button("×").clicked() {
                remove = Some(i);
            }
        });
        if ui.rect_contains_pointer(row.response.rect) {
            hint = c.points();
        }
        if let (Some(issue), Some(color)) = (issue, color) {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(color, &issue.message);
                // 원인이 되는 점을 캔버스에서 고른다.
                if ui.small_button(tr("Show points", "점 보기")).clicked() {
                    let mut points = c.points();
                    points.sort_unstable();
                    points.dedup();
                    ui.data_mut(|d| d.insert_temp(key, points));
                }
            });
        }
    }
    if issues.iter().any(|x| x.index >= list.len()) {
        ui.colored_label(Color32::from_rgb(255, 130, 110), &issues[0].message);
    }
    ui.data_mut(|d| d.insert_temp(key.with("hint"), hint));
    if let Some(i) = remove {
        list.remove(i);
    }
}

/// 점의 두 축을 참조 평면에 연결하는 선택 상자
fn plane_locks(ui: &mut egui::Ui, salt: &str, point: usize, locks: &mut Vec<(usize, usize, u64)>, planes: &[(u64, usize, String)]) {
    ui.horizontal(|ui| {
        for (axis, label) in [(0, "X"), (1, "Y")] {
            let current = locks.iter().find(|l| (l.0, l.1) == (point, axis)).map(|l| l.2);
            let name = current.and_then(|id| planes.iter().find(|p| p.0 == id)).map_or_else(|| "-".to_string(), |p| p.2.clone());
            let mut chosen = current;
            egui::ComboBox::from_id_salt((salt, point, axis)).width(80.0).selected_text(format!("{label}: {name}")).show_ui(ui, |ui| {
                ui.selectable_value(&mut chosen, None, tr("Free", "구속 없음"));
                for p in planes.iter().filter(|p| p.1 == axis) {
                    ui.selectable_value(&mut chosen, Some(p.0), &p.2);
                }
            });
            if chosen != current {
                locks.retain(|l| (l.0, l.1) != (point, axis));
                locks.extend(chosen.map(|plane| (point, axis, plane)));
            }
        }
    });
}

fn section_editor(ui: &mut egui::Ui, s: &mut Section, planes: &[(u64, usize, String)], issues: &[Vec<crate::constraint::Issue>; 3]) {
    if s.horizontal {
        ui.horizontal(|ui| {
            ui.label(tr("Profile width (X %)", "단면 폭 (X %)"));
            let mut percent = s.width * 100.0;
            if ui.add(egui::DragValue::new(&mut percent).range(1.0..=100.0).suffix("%")).changed() {
                s.width = percent / 100.0;
            }
        });
    }
    let title = if s.horizontal {
        tr("Profile (across %, height %)", "단면 (가로 %, 높이 %)")
    } else {
        tr("Profile (X %, Y %)", "단면 (X %, Y %)")
    };
    ui.collapsing(title, |ui| {
        let key = egui::Id::unique("section points");
        profile_canvas(ui, s, key);
        ui.label(tr(
            "Drag: move / Shift-click: multi-select / Double-click: add / Right-click: remove",
            "끌기: 이동 / Shift-클릭: 다중 선택 / 두 번 클릭: 추가 / 오른쪽 클릭: 삭제",
        ));
        let picked = picked_points(ui, key);
        if picked.len() > 1 && s.profile.len() > 3 && ui.button(tr("Remove selected points", "선택한 점 삭제")).clicked() {
            let mut order = picked;
            order.sort_unstable_by(|a, b| b.cmp(a));
            order.into_iter().for_each(|i| s.remove_point(i));
            ui.data_mut(|d| d.remove_temp::<Vec<usize>>(key));
        }
        let count = s.profile.len();
        constraint_list(ui, &mut s.constraints, count, key, Target::Profile, &issues[0]);
        for i in 0..s.profile.len() {
            percent_row(ui, &mut s.profile[i], 0.0..=100.0);
            if !s.horizontal {
                plane_locks(ui, "lock", i, &mut s.locks, planes);
            }
        }
        ui.horizontal(|ui| {
            if ui.button(tr("Add point", "점 추가")).clicked() {
                if let (Some(&a), Some(&b)) = (s.profile.last(), s.profile.first()) {
                    s.insert_point(s.profile.len(), [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]);
                }
            }
            if s.profile.len() > 3 && ui.button(tr("Remove point", "점 삭제")).clicked() {
                s.remove_point(s.profile.len() - 1);
            }
        });
    });
    if !s.top.is_empty() {
        ui.collapsing(tr("Top profile (X %, Y %)", "윗면 단면 (X %, Y %)"), |ui| {
            point_canvas(ui, &mut s.top, true, (0.0, 1.0), false, egui::Id::unique("top points"));
            let count = s.top.len();
            constraint_list(ui, &mut s.top_constraints, count, egui::Id::unique("top points"), Target::Profile, &issues[1]);
            if ui
                .button(tr("Link every point to the base", "모든 점을 아랫면에 연결"))
                .on_hover_text(tr(
                    "Top points follow their base points and keep the current difference",
                    "윗면 점이 현재 차이를 유지하며 아랫면 점을 따라갑니다",
                ))
                .clicked()
            {
                let locked: Vec<usize> = s.top_locks.iter().map(|l| l.0).collect();
                s.top_links = (0..s.top.len().min(s.profile.len())).filter(|i| !locked.contains(i)).map(|i| (i, i)).collect();
            }
            if let Some(error) = s.link_error() {
                ui.colored_label(Color32::from_rgb(255, 130, 110), error);
            }
            for i in 0..s.top.len() {
                percent_row(ui, &mut s.top[i], 0.0..=100.0);
                let base = s.top_links.iter().find(|l| l.0 == i).map(|l| l.1);
                let mut chosen = base;
                let name = |b: usize| format!("P{}", b + 1);
                let text = base.map_or_else(|| "-".to_string(), name);
                egui::ComboBox::from_id_salt(("top link", i))
                    .width(80.0)
                    .selected_text(format!("{}: {text}", tr("Base", "아랫면")))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut chosen, None, tr("Free", "구속 없음"));
                        for b in 0..s.profile.len() {
                            ui.selectable_value(&mut chosen, Some(b), name(b));
                        }
                    });
                if chosen != base {
                    s.top_links.retain(|l| l.0 != i);
                    s.top_links.extend(chosen.map(|b| (i, b)));
                }
                if !s.horizontal {
                    plane_locks(ui, "top lock", i, &mut s.top_locks, planes);
                }
            }
        });
    } else if ui
        .button(tr("Use a separate top profile", "윗면 단면 따로 만들기"))
        .on_hover_text(tr("Edit and constrain the top face", "윗면을 따로 수정하고 구속합니다"))
        .clicked()
    {
        s.top = s.profile.clone();
    }
    if !s.path.is_empty() {
        let title = if s.horizontal {
            tr("Path on plan (X %, Y %)", "평면 경로 (X %, Y %)")
        } else {
            tr("Path offsets, bottom to top (X %, Y %)", "경로 이동량, 아래에서 위 (X %, Y %)")
        };
        ui.collapsing(title, |ui| {
            let range = if s.horizontal { (0.0, 1.0) } else { (-1.0, 1.0) };
            let key = egui::Id::unique("path points");
            match point_canvas(ui, &mut s.path, false, range, true, key) {
                Some(PointEdit::Inserted(at)) => s.path_inserted(at),
                Some(PointEdit::Removed(at)) => s.path_removed(at),
                None => {}
            }
            let count = s.path.len();
            constraint_list(ui, &mut s.path_constraints, count, key, Target::Path(s.horizontal), &issues[2]);
            for i in 0..s.path.len() {
                percent_row(ui, &mut s.path[i], -500.0..=500.0);
                plane_locks(ui, "path lock", i, &mut s.path_locks, planes);
            }
            ui.horizontal(|ui| {
                if ui.button(tr("Add point", "점 추가")).clicked() {
                    s.path.extend(s.path.last().copied());
                }
                if s.path.len() > 2 && ui.button(tr("Remove point", "점 삭제")).clicked() {
                    s.path.pop();
                    s.path_removed(s.path.len());
                }
            });
        });
    }
}

fn round_table() -> Family {
    let mut f = Family::template(FamilyCategory::Component);
    f.name = "Round Table".into();
    let top = f.solids[0].clone();
    let foot = f.planes.iter().find(|p| p.name == "Floor").map(|p| p.id);
    let under = top.min[2];
    let inner = |axis: usize| {
        let mut ids = f.solids.iter().skip(1).flat_map(|s| [s.min[axis], s.max[axis]]).collect::<Vec<_>>();
        ids.sort();
        ids.dedup();
        ids
    };
    let (x, y) = (inner(0), inner(1));
    f.solids = vec![Solid { name: "Top".into(), profile: cylinder(), ..top.clone() }];
    if let Some(foot) = foot {
        // 상판 면과 안쪽 평면에 잠가 기둥과 받침을 만든다.
        if x.len() >= 3 && y.len() >= 3 {
            f.add_symmetric(0, "Leg");
            f.add_symmetric(1, "Leg");
            let pair = |f: &Family, axis: usize| {
                let mut list = f.planes.iter().filter(|p| p.axis == axis && p.expr.ends_with("Leg/2")).map(|p| p.id);
                (list.next().unwrap_or_default(), list.next().unwrap_or_default())
            };
            let (px, py) = (pair(&f, 0), pair(&f, 1));
            f.add_solid("Column", px, py, (foot, under), false, Material::Metal);
            if let Some(s) = f.solids.last_mut() {
                s.profile = cylinder();
            }
            let height = f.add_plane(2, "Base Top", "40");
            f.add_solid("Base", (top.min[0], top.max[0]), (top.min[1], top.max[1]), (foot, height), false, Material::Metal);
            if let Some(s) = f.solids.last_mut() {
                s.profile = cone();
            }
        }
    }
    f
}

/// 종류에 맞는 값 입력 칸. 바뀌면 새 저장 값을 돌려준다.
pub fn value_field(ui: &mut egui::Ui, salt: impl std::hash::Hash + std::fmt::Debug, kind: ParamKind, value: f64) -> Option<f64> {
    match kind {
        ParamKind::Boolean => {
            let mut on = value != 0.0;
            ui.checkbox(&mut on, "").changed().then_some(if on { 1.0 } else { 0.0 })
        }
        ParamKind::Material => {
            let mut chosen = (value as usize).min(Material::ALL.len() - 1);
            let before = chosen;
            egui::ComboBox::from_id_salt(salt).width(90.0).selected_text(Material::ALL[chosen].label()).show_ui(ui, |ui| {
                for (i, m) in Material::ALL.into_iter().enumerate() {
                    ui.selectable_value(&mut chosen, i, m.label());
                }
            });
            (chosen != before).then_some(chosen as f64)
        }
        _ => {
            let scale = kind.scale();
            let mut shown = value / scale;
            let speed = match kind {
                ParamKind::Area | ParamKind::Volume => 0.05,
                ParamKind::Integer => 0.1,
                ParamKind::Angle => 0.5,
                _ => 5.0,
            };
            let limit = if kind == ParamKind::Angle { -360.0..=360.0 } else { 0.0..=100000.0 };
            let field = egui::DragValue::new(&mut shown).speed(speed).range(limit).update_while_editing(false);
            ui.add(field).changed().then(|| kind.normalize(shown * scale))
        }
    }
}

/// 매개변수 표: 값, 수식, 종류, 객체별 여부, 순서, 상세 설정
fn params_editor(ui: &mut egui::Ui, f: &mut Family, current: usize) -> Result<(), String> {
    let values = f.values(f.types.get(current)).unwrap_or_default();
    let (mut remove, mut swap, mut rename) = (None, None, None);
    let mut group = String::new();
    egui::Grid::new("params").num_columns(6).striped(true).show(ui, |ui| {
        ui.label(tr("Name", "이름"));
        ui.label(tr("Value", "값"));
        ui.label(tr("Formula", "수식"));
        ui.label(tr("Unit", "단위"));
        ui.label(tr("Inst.", "객체별"));
        ui.end_row();
        for i in 0..f.params.len() {
            let p = f.params[i].clone();
            if p.group != group {
                group = p.group.clone();
                ui.strong(if group.is_empty() { tr("Other", "기타") } else { &group });
                ui.end_row();
            }
            // 이름은 입력을 마치면 모든 참조와 함께 바꾼다.
            let id = egui::Id::unique(("param name", i));
            let mut name = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| p.name.clone());
            let response = ui.add_sized([96.0, 22.0], egui::TextEdit::singleline(&mut name));
            if response.has_focus() {
                ui.data_mut(|d| d.insert_temp(id, name));
            } else {
                if response.lost_focus() && name != p.name {
                    rename = Some((p.name.clone(), name.trim().to_string()));
                }
                ui.data_mut(|d| d.remove_temp::<String>(id));
            }
            let t = f.types.get_mut(current);
            if p.kind.is_text() {
                let mut text = match &t {
                    Some(t) => t.texts.iter().find(|x| x.0 == p.name).map_or_else(|| p.text.clone(), |x| x.1.clone()),
                    None => p.text.clone(),
                };
                if ui.add(egui::TextEdit::singleline(&mut text).desired_width(90.0)).changed() {
                    match t {
                        Some(t) => match t.texts.iter_mut().find(|x| x.0 == p.name) {
                            Some(x) => x.1 = text,
                            None => t.texts.push((p.name.clone(), text)),
                        },
                        None => f.params[i].text = text,
                    }
                }
            } else if p.formula.trim().is_empty() {
                let shown = values.get(&p.name).copied().unwrap_or(p.value);
                if let Some(v) = value_field(ui, ("value", i), p.kind, shown) {
                    match t {
                        Some(t) => match t.values.iter_mut().find(|x| x.0 == p.name) {
                            Some(x) => x.1 = v,
                            None => t.values.push((p.name.clone(), v)),
                        },
                        None => f.params[i].value = v,
                    }
                }
            } else {
                let digits = if p.kind.scale() > 1.0 { 2 } else { 0 };
                let shown = values.get(&p.name).map(|v| format!("{:.digits$}", v / p.kind.scale()));
                ui.label(shown.unwrap_or_else(|| tr("Error", "오류").into()));
            }
            ui.add_enabled(!p.kind.is_text(), egui::TextEdit::singleline(&mut f.params[i].formula).desired_width(90.0));
            egui::ComboBox::from_id_salt(("kind", i)).width(56.0).selected_text(p.kind.label()).show_ui(ui, |ui| {
                for k in ParamKind::ALL {
                    ui.selectable_value(&mut f.params[i].kind, k, k.label());
                }
            });
            ui.add_enabled(p.formula.trim().is_empty(), egui::Checkbox::without_text(&mut f.params[i].instance));
            ui.menu_button("…", |ui| {
                let p = &mut f.params[i];
                ui.horizontal(|ui| {
                    ui.label(tr("Group", "그룹"));
                    ui.text_edit_singleline(&mut p.group);
                });
                let scale = p.kind.scale();
                let start = p.value;
                for (label, limit) in [(tr("Minimum", "최솟값"), &mut p.min), (tr("Maximum", "최댓값"), &mut p.max)] {
                    ui.horizontal(|ui| {
                        let mut on = limit.is_some();
                        if ui.checkbox(&mut on, label).changed() {
                            *limit = on.then_some(start);
                        }
                        if let Some(v) = limit {
                            let mut shown = *v / scale;
                            if ui.add(egui::DragValue::new(&mut shown)).changed() {
                                *v = shown * scale;
                            }
                        }
                    });
                }
                ui.checkbox(&mut p.read_only, tr("Read-only in projects", "프로젝트에서 읽기 전용"));
                ui.horizontal(|ui| {
                    if ui.button(tr("Move Up", "위로")).clicked() && i > 0 {
                        swap = Some((i, i - 1));
                        ui.close();
                    }
                    if ui.button(tr("Move Down", "아래로")).clicked() {
                        swap = Some((i, i + 1));
                        ui.close();
                    }
                });
                if ui.button(tr("Delete", "삭제")).clicked() {
                    remove = Some(i);
                    ui.close();
                }
            });
            ui.end_row();
        }
    });
    if let Some((a, b)) = swap.filter(|x| x.1 < f.params.len()) {
        f.params.swap(a, b);
    }
    if let Some(i) = remove {
        f.params.remove(i);
    }
    match rename {
        Some((old, new)) => f.rename_param(&old, &new),
        None => Ok(()),
    }
}

/// 중첩 패밀리의 삽입·배치·매개변수 연결·교체·삭제
fn nested_editor(ui: &mut egui::Ui, f: &mut Family, current: usize) -> Result<(), String> {
    let pick = || rfd::FileDialog::new().add_filter(tr("Giteul Family", "기틀 패밀리"), &["gfa"]).pick_file();
    let mut result = Ok(());
    ui.horizontal(|ui| {
        if ui.button(tr("Insert from File", "파일에서 삽입")).clicked() {
            if let Some(path) = pick() {
                result = Family::load(&path).and_then(|child| f.insert_child(child).map(|_| ()));
            }
        }
        ui.menu_button(tr("Insert Built-in", "기본 패밀리 삽입"), |ui| {
            for c in FamilyCategory::ALL {
                if ui.button(c.label()).clicked() {
                    ui.close();
                    let mut child = Family::template(c);
                    if child.name == f.name {
                        child.name += " 2";
                    }
                    result = f.insert_child(child).map(|_| ());
                }
            }
        });
    });
    let values = f.values(f.types.get(current)).unwrap_or_default();
    let parent_params: Vec<String> = f.params.iter().map(|p| p.name.clone()).collect();
    let (mut remove, mut replace) = (None, None);
    for i in 0..f.nested.len() {
        let mut n = f.nested[i].clone();
        let Some(child) = f.child(&n.child) else { continue };
        let types: Vec<String> = child.types.iter().map(|t| t.name.clone()).collect();
        let params: Vec<String> = child.params.iter().filter(|p| p.formula.trim().is_empty()).map(|p| p.name.clone()).collect();
        let title = format!("{} — {} ({})", n.name, child.name, child.category.label());
        ui.push_id(n.id, |ui| {
            ui.separator();
            ui.strong(title);
            egui::Grid::new("place").num_columns(2).show(ui, |ui| {
                ui.label(tr("Name", "이름"));
                ui.text_edit_singleline(&mut n.name);
                ui.end_row();
                ui.label(tr("Type", "유형"));
                egui::ComboBox::from_id_salt("child_type").selected_text(&n.type_name).show_ui(ui, |ui| {
                    for t in &types {
                        ui.selectable_value(&mut n.type_name, t.clone(), t);
                    }
                });
                ui.end_row();
                for (label, expr) in [
                    ("X", &mut n.x),
                    ("Y", &mut n.y),
                    ("Z", &mut n.z),
                    (tr("Rotation (deg)", "회전 (도)"), &mut n.angle),
                    (tr("Visible (0 = hide)", "표시 (0이면 숨김)"), &mut n.visible),
                ] {
                    ui.label(label);
                    ui.add(egui::TextEdit::singleline(expr).desired_width(160.0));
                    ui.end_row();
                }
                let mut unlink = None;
                for (k, (param, expr)) in n.links.iter_mut().enumerate() {
                    let by_instance =
                        f.params.iter().any(|p| f.is_instance(&p.name) && crate::formula::rename(expr, &p.name, "_") != *expr);
                    let scope = if by_instance { tr("instance", "인스턴스") } else { tr("type", "유형") };
                    ui.label(format!("{param} ({scope}) ="));
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(expr).desired_width(130.0));
                        if ui.small_button("×").clicked() {
                            unlink = Some(k);
                        }
                    });
                    ui.end_row();
                }
                if let Some(k) = unlink {
                    n.links.remove(k);
                }
            });
            ui.checkbox(&mut n.shared, tr("Shared", "공유"));
            ui.horizontal(|ui| {
                ui.menu_button(tr("Link Parameter", "매개변수 연결"), |ui| {
                    for param in params.iter().filter(|p| !n.links.iter().any(|l| l.0 == **p)).cloned().collect::<Vec<_>>() {
                        ui.menu_button(&param, |ui| {
                            for parent in &parent_params {
                                if ui.button(parent).clicked() {
                                    ui.close();
                                    n.links.push((param.clone(), parent.clone()));
                                }
                            }
                        });
                    }
                });
                if ui.button(tr("Replace", "교체")).clicked() {
                    replace = Some(n.id);
                }
                if ui.button(tr("Delete", "삭제")).clicked() {
                    remove = Some(n.id);
                }
            });
            for problem in f.link_problems(&n) {
                ui.colored_label(Color32::from_rgb(255, 170, 60), problem);
            }
            if let Err(e) = f.place_nested(&n, &values, None) {
                ui.colored_label(Color32::from_rgb(255, 130, 110), e);
            }
        });
        f.nested[i] = n;
    }
    if let Some(id) = replace {
        if let Some(path) = pick() {
            result = Family::load(&path).and_then(|child| f.replace_child(id, child)).and_then(|dropped| {
                if dropped.is_empty() {
                    Ok(())
                } else {
                    let list = dropped.join(", ");
                    Err(trf!("Replaced. Links removed: {list}", "교체했습니다. 제거한 연결: {list}"))
                }
            });
        }
    }
    if let Some(id) = remove {
        f.remove_nested(id);
    }
    result
}

pub struct Editor {
    family: Family,
    saved: Family,
    history: History<Family>,
    path: Option<PathBuf>,
    current: usize,
    cam: Camera3D,
    need_fit: bool,
    new_param: String,
    new_plane_axis: usize,
    /// 0: 전체, 1: 3D, 2: 평면, 3: 정면, 4: 측면
    view: usize,
    selected: std::collections::BTreeSet<usize>,
    /// 마지막으로 만들 수 있었던 미리보기. 입력이 잘못되면 이 형상을 보인다.
    last_good: Option<Project>,
    /// 마지막으로 검증을 통과한 상태. 오류가 나면 여기로 되돌릴 수 있다.
    valid: Option<Family>,
    /// 솔리드별 구속 진단 (계산한 패밀리, 유형 번호, 결과)
    diagnosis: Option<(Family, usize, Vec<[Vec<crate::constraint::Issue>; 3]>)>,
    message: String,
}

impl Editor {
    pub fn new(category: FamilyCategory) -> Self {
        let mut family = Family::template(category);
        family.ensure_type_ids();
        Self {
            saved: family.clone(),
            family,
            history: Default::default(),
            path: None,
            current: 0,
            cam: Camera3D::new(),
            need_fit: true,
            new_param: String::new(),
            new_plane_axis: 0,
            view: 0,
            selected: Default::default(),
            last_good: None,
            valid: None,
            diagnosis: None,
            message: String::new(),
        }
    }

    /// 프로젝트에 들어 있는 패밀리를 편집한다.
    pub fn edit(mut family: Family) -> Self {
        family.ensure_type_ids();
        let category = family.category;
        Self { saved: family.clone(), family, ..Self::new(category) }
    }

    pub fn dirty(&self) -> bool {
        self.family != self.saved
    }

    /// 저장하지 않은 내용이 있으면 확인한다. false면 작업을 중단한다.
    pub fn confirm_discard(&mut self) -> bool {
        if !self.dirty() {
            return true;
        }
        match rfd::MessageDialog::new()
            .set_title(tr("Giteul", "기틀"))
            .set_description(tr("Save changes to the family?", "패밀리 변경 내용을 저장하시겠습니까?"))
            .set_buttons(rfd::MessageButtons::YesNoCancel)
            .show()
        {
            rfd::MessageDialogResult::Yes => self.save(),
            rfd::MessageDialogResult::No => true,
            _ => false,
        }
    }

    fn save(&mut self) -> bool {
        let path = self.path.clone().or_else(|| {
            rfd::FileDialog::new()
                .add_filter(tr("Giteul Family", "기틀 패밀리"), &["gfa"])
                .set_file_name(format!("{}.gfa", self.family.name))
                .save_file()
        });
        let Some(path) = path else { return false };
        let path = path.with_extension("gfa");
        let mut family = self.family.clone();
        family.ensure_uid();
        family.revision += 1;
        match family.save(&path) {
            Ok(()) => {
                self.family = family;
                self.saved = self.family.clone();
                self.message = trf!("Saved: {}", "저장: {}", path.display());
                self.path = Some(path);
                true
            }
            Err(e) => {
                self.message = trf!("Save failed: {e}", "저장 실패: {e}");
                false
            }
        }
    }

    fn replace(&mut self, mut family: Family, path: Option<PathBuf>) {
        family.ensure_type_ids();
        self.saved = family.clone();
        self.family = family;
        self.path = path;
        self.history = Default::default();
        self.current = 0;
        self.selected.clear();
        self.need_fit = true;
        self.message.clear();
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) -> Outcome {
        let ctx = ui.ctx().clone();
        let typing = ctx.egui_wants_keyboard_input();
        self.history.group(typing || ctx.input(|i| i.pointer.primary_down()));
        let (mut undo, mut redo, mut save) = ctx.input(|i| {
            let c = i.modifiers.command && !typing;
            (
                c && !i.modifiers.shift && i.key_pressed(egui::Key::Z),
                c && (i.key_pressed(egui::Key::Y) || (i.modifiers.shift && i.key_pressed(egui::Key::Z))),
                i.modifiers.command && i.key_pressed(egui::Key::S),
            )
        });
        let mut outcome = Outcome::None;

        egui::Panel::top("family_ribbon").frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::symmetric(16, 8))).show(
            ui,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(tr("Family Editor", "패밀리 편집기"));
                    ui.menu_button(tr("New Family", "새 패밀리"), |ui| {
                        if ui.button(tr("Round Table", "원형 탁자")).clicked() {
                            ui.close();
                            if self.confirm_discard() {
                                self.replace(round_table(), None);
                            }
                        }
                        for c in FamilyCategory::ALL {
                            if ui.button(c.label()).clicked() {
                                ui.close();
                                if self.confirm_discard() {
                                    self.replace(Family::template(c), None);
                                }
                            }
                        }
                    });
                    if ui.button(tr("Open", "열기")).clicked() && self.confirm_discard() {
                        if let Some(path) = rfd::FileDialog::new().add_filter(tr("Giteul Family", "기틀 패밀리"), &["gfa"]).pick_file()
                        {
                            match Family::load(&path) {
                                Ok(f) => self.replace(f, Some(path)),
                                Err(e) => self.message = trf!("Open failed: {e}", "열기 실패: {e}"),
                            }
                        }
                    }
                    save |= ui.button(tr("Save", "저장")).clicked();
                    undo |= ui.button(tr("Undo", "되돌리기")).clicked();
                    redo |= ui.button(tr("Redo", "다시 실행")).clicked();
                    ui.separator();
                    if ui.button(tr("Load into Project", "프로젝트에 로드")).clicked() {
                        match self.family.validate() {
                            Ok(()) => outcome = Outcome::Load(self.family.clone()),
                            Err(e) => self.message = e,
                        }
                    }
                    if ui.button(tr("Close Editor", "편집기 닫기")).clicked() && self.confirm_discard() {
                        outcome = Outcome::Close;
                    }
                });
            },
        );
        if undo {
            self.history.undo(&mut self.family);
        }
        if redo {
            self.history.redo(&mut self.family);
        }
        if save {
            self.save();
        }
        self.current = self.current.min(self.family.types.len().saturating_sub(1));

        let error = self.family.validate().err();
        if error.is_none() && self.valid.as_ref() != Some(&self.family) {
            self.valid = Some(self.family.clone());
        }
        let mut restore = false;
        let warnings = self.family.warnings(self.family.types.get(self.current));
        egui::Panel::bottom("family_status")
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::symmetric(16, 4)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    match &error {
                        Some(e) => ui.colored_label(Color32::from_rgb(255, 130, 110), e),
                        None => ui.label(format!("{}{}", self.family.name, if self.dirty() { " *" } else { "" })),
                    };
                    if error.is_some()
                        && self.valid.is_some()
                        && ui.button(tr("Restore last valid", "마지막 정상 상태로 되돌리기")).clicked()
                    {
                        restore = true;
                    }
                    for w in &warnings {
                        ui.separator();
                        ui.colored_label(Color32::from_rgb(255, 200, 90), w);
                    }
                    if !self.message.is_empty() {
                        ui.separator();
                        ui.label(&self.message);
                    }
                });
            });
        if let Some(valid) = self.valid.clone().filter(|_| restore) {
            self.history.run(&mut self.family, |old| *old = valid);
        }
        egui::Panel::left("family_side")
            .default_size(450.0)
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(16)))
            .show(ui, |ui| {
                egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                    let mut f = self.family.clone();
                    self.side(ui, &mut f);
                    self.history.run(&mut self.family, |old| *old = f);
                });
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(8)))
            .show(ui, |ui| self.views(ui));
        outcome
    }

    /// 솔리드별 구속 문제. 패밀리가 바뀔 때만 다시 계산한다.
    fn issues(&mut self, f: &Family) -> Vec<[Vec<crate::constraint::Issue>; 3]> {
        if let Some((_, _, found)) = self.diagnosis.as_ref().filter(|d| d.0 == *f && d.1 == self.current) {
            return found.clone();
        }
        let ty = f.types.get(self.current);
        let found: Vec<_> = f.solids.iter().map(|s| f.issues(s, ty)).collect();
        self.diagnosis = Some((f.clone(), self.current, found.clone()));
        found
    }

    fn side(&mut self, ui: &mut egui::Ui, f: &mut Family) {
        ui.horizontal(|ui| {
            ui.label(tr("Name", "이름"));
            ui.text_edit_singleline(&mut f.name);
        });
        ui.label(trf!("Category: {}", "분류: {}", f.category.label()));
        // 문·창은 벽 개구부로 배치하므로 호스트를 고르지 않는다.
        if !f.category.is_opening() {
            ui.horizontal(|ui| {
                ui.label(tr("Host", "호스트"));
                egui::ComboBox::from_id_salt("host").selected_text(f.host.label()).show_ui(ui, |ui| {
                    for h in crate::host::HostType::ALL {
                        ui.selectable_value(&mut f.host, h, h.label());
                    }
                });
            });
            if f.host.needs_element() && f.host != crate::host::HostType::Wall {
                use crate::host::HostAlign;
                ui.horizontal(|ui| {
                    ui.label(tr("On sloped host", "경사 호스트에서"));
                    egui::ComboBox::from_id_salt("host align").selected_text(f.host_align.label()).show_ui(ui, |ui| {
                        for a in HostAlign::ALL {
                            let same = std::mem::discriminant(&a) == std::mem::discriminant(&f.host_align);
                            if ui.selectable_label(same, a.label()).clicked() && !same {
                                f.host_align = a;
                            }
                        }
                    });
                    if let HostAlign::Custom(degrees) = &mut f.host_align {
                        ui.add(egui::DragValue::new(degrees).range(-80.0..=80.0).suffix("°"));
                    }
                });
            }
        }

        ui.separator();
        ui.strong(tr("Type", "유형"));
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("ftype")
                .selected_text(f.types.get(self.current).map_or(tr("None", "없음"), |t| t.name.as_str()))
                .show_ui(ui, |ui| {
                    for (i, t) in f.types.iter().enumerate() {
                        ui.selectable_value(&mut self.current, i, &t.name);
                    }
                });
            if ui.button(tr("Duplicate", "복제")).clicked() {
                let mut t = f.types.get(self.current).cloned().unwrap_or(TypeDef {
                    id: 0,
                    name: "Type".into(),
                    values: vec![],
                    ..Default::default()
                });
                while f.types.iter().any(|o| o.name == t.name) {
                    t.name += " 2";
                }
                t.id = 0;
                f.types.push(t);
                f.ensure_type_ids();
                self.current = f.types.len() - 1;
            }
            if f.types.len() > 1 && ui.button(tr("Delete", "삭제")).clicked() {
                f.types.remove(self.current);
                self.current = 0;
            }
        });
        if let Some(name) = f.types.get(self.current).map(|t| t.name.clone()) {
            let mut edited = name.clone();
            ui.horizontal(|ui| {
                ui.label(tr("Type name", "유형 이름"));
                ui.text_edit_singleline(&mut edited);
            });
            if edited != name && !f.types.iter().any(|t| t.name == edited) {
                f.types[self.current].name = edited;
            }
        }

        ui.separator();
        ui.strong(tr("Parameters (mm)", "파라미터 (mm)"));
        if let Err(e) = params_editor(ui, f, self.current) {
            self.message = e;
        }
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.new_param)
                    .hint_text(tr("New parameter name", "새 파라미터 이름"))
                    .desired_width(150.0),
            );
            let name = self.new_param.trim().to_string();
            let valid = name.chars().next().is_some_and(|c| c.is_alphabetic())
                && name.chars().all(|c| c.is_alphanumeric() || c == '_')
                && !f.params.iter().any(|p| p.name == name);
            if ui.add_enabled(valid, egui::Button::new(tr("Add", "추가"))).clicked() {
                f.params.push(Param {
                    name,
                    value: 100.0,
                    formula: String::new(),
                    kind: ParamKind::Length,
                    instance: false,
                    ..Default::default()
                });
                self.new_param.clear();
            }
        });

        ui.separator();
        ui.collapsing(tr("Nested Families", "중첩 패밀리"), |ui| {
            if let Err(e) = nested_editor(ui, f, self.current) {
                self.message = e;
            }
        });
        ui.collapsing(tr("Reference Planes", "참조 평면"), |ui| {
            let mut delete = None;
            for axis in 0..3 {
                ui.label(axes()[axis]);
                for i in 0..f.planes.len() {
                    if f.planes[i].axis != axis {
                        continue;
                    }
                    let used = f.plane_in_use(f.planes[i].id);
                    ui.horizontal(|ui| {
                        // 이름은 입력을 마치면 다른 평면의 수식과 함께 바꾼다.
                        let key = egui::Id::unique(("plane name", f.planes[i].id));
                        let mut name = ui.data(|d| d.get_temp::<String>(key)).unwrap_or_else(|| f.planes[i].name.clone());
                        let response = ui.add(egui::TextEdit::singleline(&mut name).desired_width(110.0));
                        if response.has_focus() {
                            ui.data_mut(|d| d.insert_temp(key, name));
                        } else {
                            if response.lost_focus() && name != f.planes[i].name {
                                if let Err(e) = f.rename_plane(f.planes[i].id, &name) {
                                    self.message = e;
                                }
                            }
                            ui.data_mut(|d| d.remove_temp::<String>(key));
                        }
                        ui.label("=");
                        ui.add(egui::TextEdit::singleline(&mut f.planes[i].expr).desired_width(130.0));
                        if ui
                            .add_enabled(!used, egui::Button::new("×").small())
                            .on_disabled_hover_text(tr("A solid is locked to this plane", "형상이 잠겨 있는 평면"))
                            .clicked()
                        {
                            delete = Some(i);
                        }
                    });
                }
            }
            if let Some(i) = delete {
                f.planes.remove(i);
            }
            // 같은 방향의 평면을 현재 위치 순으로 묶어 등간격으로 만든다.
            let positions = f.plane_positions(f.types.get(self.current)).unwrap_or_default();
            ui.horizontal_wrapped(|ui| {
                let mut remove = None;
                for (k, chain) in f.equal_spacing.iter().enumerate() {
                    let names: Vec<&str> =
                        chain.iter().filter_map(|id| f.planes.iter().find(|p| p.id == *id)).map(|p| p.name.as_str()).collect();
                    if ui.small_button(format!("EQ {} ×", names.join(" | "))).clicked() {
                        remove = Some(k);
                    }
                }
                if let Some(k) = remove {
                    f.equal_spacing.remove(k);
                }
                if ui
                    .button(tr("Equal Spacing", "등간격"))
                    .on_hover_text(tr("All planes of the chosen axis", "선택한 방향의 모든 평면"))
                    .clicked()
                {
                    let mut chain: Vec<u64> = f.planes.iter().filter(|p| p.axis == self.new_plane_axis).map(|p| p.id).collect();
                    chain.sort_by(|a, b| positions.get(a).unwrap_or(&0.0).total_cmp(positions.get(b).unwrap_or(&0.0)));
                    if chain.len() >= 3 {
                        f.equal_spacing.retain(|c| !c.iter().any(|id| chain.contains(id)));
                        f.equal_spacing.push(chain);
                    } else {
                        self.message = tr("At least 3 planes are needed", "평면이 3개 이상 필요합니다").into();
                    }
                }
            });
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("axis").selected_text(axes()[self.new_plane_axis]).show_ui(ui, |ui| {
                    for (i, a) in axes().into_iter().enumerate() {
                        ui.selectable_value(&mut self.new_plane_axis, i, a);
                    }
                });
                if ui.button(tr("Add Plane", "평면 추가")).clicked() {
                    let n = f.free_plane_name();
                    f.add_plane(self.new_plane_axis, &n, "0");
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("EQ plane pair:", "EQ 평면 쌍:"));
                for p in f.params.clone() {
                    let exists = f.planes.iter().any(|pl| pl.axis == self.new_plane_axis && pl.expr == format!("{}/2", p.name));
                    if !exists && ui.small_button(&p.name).clicked() {
                        f.add_symmetric(self.new_plane_axis, &p.name);
                    }
                }
            });
        });

        ui.collapsing(tr("Solids and Voids (faces locked to planes)", "솔리드·보이드 (면을 참조 평면에 잠금)"), |ui| {
            let planes = f.planes.clone();
            let mut delete = None;
            let material_params: Vec<String> = f.params.iter().filter(|p| p.kind == ParamKind::Material).map(|p| p.name.clone()).collect();
            let lock_planes: Vec<(u64, usize, String)> = f.planes.iter().map(|p| (p.id, p.axis, p.name.clone())).collect();
            let issues = self.issues(f);
            for (i, s) in f.solids.iter_mut().enumerate() {
                ui.push_id(i, |ui| {
                    ui.horizontal(|ui| {
                        let mut picked = self.selected.contains(&i);
                        if ui.checkbox(&mut picked, "").on_hover_text(tr("Select", "선택")).changed() {
                            if picked {
                                self.selected.insert(i);
                            } else {
                                self.selected.remove(&i);
                            }
                        }
                        ui.add(egui::TextEdit::singleline(&mut s.name).desired_width(100.0));
                        if ui.small_button("×").clicked() {
                            delete = Some(i);
                        }
                        ui.checkbox(&mut s.void, tr("Void", "보이드"));
                        if !s.void {
                            egui::ComboBox::from_id_salt("op").width(80.0).selected_text(s.op.label()).show_ui(ui, |ui| {
                                for op in SolidOp::ALL {
                                    ui.selectable_value(&mut s.op, op, op.label());
                                }
                            });
                        }
                        egui::ComboBox::from_id_salt("mat").selected_text(s.material.label()).show_ui(ui, |ui| {
                            for m in Material::ALL {
                                ui.selectable_value(&mut s.material, m, m.label());
                            }
                        });
                    });
                    if !s.void {
                        let shapes = [
                            (tr("Box", "직육면체"), Vec::new()),
                            (tr("Cylinder", "원기둥"), cylinder()),
                            (tr("Cone", "원뿔대"), cone()),
                            (tr("Sphere", "구"), sphere()),
                        ];
                        let kind = s.section.as_ref().map(section_name);
                        let current = if let Some(name) = kind {
                            name
                        } else if s.profile.is_empty() {
                            tr("Box", "직육면체")
                        } else {
                            shapes.iter().find(|x| x.1 == s.profile).map_or(tr("Revolve", "회전"), |x| x.0)
                        };
                        ui.horizontal(|ui| {
                            ui.label(tr("Shape", "형태"));
                            egui::ComboBox::from_id_salt("shape").height(360.0).selected_text(current).show_ui(ui, |ui| {
                                for (label, profile) in shapes {
                                    if ui.selectable_label(current == label, label).clicked() {
                                        s.profile = profile;
                                        s.section = None;
                                        s.constraints.clear();
                                    }
                                }
                                for section in [
                                    Section::extrusion(),
                                    Section::blend(),
                                    Section::sweep(),
                                    Section::swept_blend(),
                                    Section::horizontal_sweep(),
                                ] {
                                    let label = section_name(&section);
                                    if ui.selectable_label(current == label, label).clicked() {
                                        s.profile.clear();
                                        s.section = Some(section);
                                        s.constraints.clear();
                                    }
                                }
                            });
                        });
                        if let Some(section) = &mut s.section {
                            section_editor(ui, section, &lock_planes, &issues[i]);
                            shape_tools(ui, section);
                        }
                        if !s.profile.is_empty() {
                            ui.collapsing(tr("Profile (radius %, height %)", "회전 단면 (반지름 %, 높이 %)"), |ui| {
                                let key = egui::Id::unique("revolve points");
                                match point_canvas(ui, &mut s.profile, false, (0.0, 1.0), true, key) {
                                    Some(PointEdit::Inserted(at)) => crate::constraint::point_inserted(&mut s.constraints, at),
                                    Some(PointEdit::Removed(at)) => crate::constraint::point_removed(&mut s.constraints, at),
                                    None => {}
                                }
                                let count = s.profile.len();
                                constraint_list(ui, &mut s.constraints, count, key, Target::Profile, &issues[i][0]);
                                for point in &mut s.profile {
                                    ui.horizontal(|ui| {
                                        for v in point.iter_mut() {
                                            let mut percent = *v * 100.0;
                                            if ui.add(egui::DragValue::new(&mut percent).range(0.0..=100.0)).changed() {
                                                *v = percent / 100.0;
                                            }
                                        }
                                    });
                                }
                                ui.horizontal(|ui| {
                                    if ui.button(tr("Add point", "점 추가")).clicked() {
                                        let n = s.profile.len();
                                        let (a, b) = (s.profile[n - 2], s.profile[n - 1]);
                                        s.profile.insert(n - 1, [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]);
                                        crate::constraint::point_inserted(&mut s.constraints, n - 1);
                                    }
                                    if s.profile.len() > 2 && ui.button(tr("Remove point", "점 삭제")).clicked() {
                                        let at = s.profile.len() - 2;
                                        s.profile.remove(at);
                                        crate::constraint::point_removed(&mut s.constraints, at);
                                    }
                                });
                            });
                        }
                    }
                    if !s.void && s.section.is_none() {
                        ui.horizontal(|ui| {
                            ui.label(tr("Chamfer", "챔퍼"));
                            ui.add(crate::theme::length(&mut s.chamfer).range(0.0..=5000.0));
                            ui.label(tr("Segments", "세그먼트"));
                            let mut segments = s.segments.max(1);
                            if ui.add(egui::DragValue::new(&mut segments).range(1..=12).speed(0.1)).changed() {
                                s.segments = segments;
                            }
                        });
                    }
                    ui.horizontal(|ui| {
                        ui.label(tr("Material parameter", "재료 매개변수"));
                        let selected = if s.material_param.is_empty() { "-" } else { &s.material_param };
                        egui::ComboBox::from_id_salt("material_param").selected_text(selected.to_string()).show_ui(ui, |ui| {
                            ui.selectable_value(&mut s.material_param, String::new(), "-");
                            for name in &material_params {
                                ui.selectable_value(&mut s.material_param, name.clone(), name);
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label(tr("Visible (0 = hide)", "표시 (0이면 숨김)"));
                        ui.add(egui::TextEdit::singleline(&mut s.visible).desired_width(150.0));
                    });
                    for axis in 0..3 {
                        ui.horizontal(|ui| {
                            ui.label(["X", "Y", "Z"][axis]);
                            for (side, value) in [("a", &mut s.min[axis]), ("b", &mut s.max[axis])] {
                                let name = planes.iter().find(|p| p.id == *value).map_or("?", |p| p.name.as_str());
                                egui::ComboBox::from_id_salt((axis, side)).width(110.0).selected_text(name).show_ui(ui, |ui| {
                                    for p in planes.iter().filter(|p| p.axis == axis) {
                                        ui.selectable_value(value, p.id, &p.name);
                                    }
                                });
                            }
                        });
                    }
                    ui.separator();
                });
            }
            if let Some(i) = delete {
                f.solids.remove(i);
                self.selected.clear();
            }
            self.selected.retain(|i| *i < f.solids.len());
            if !self.selected.is_empty() {
                ui.horizontal(|ui| {
                    ui.label(trf!("{} selected", "{}개 선택", self.selected.len()));
                    if ui.button(tr("Duplicate Selected", "선택 복제")).clicked() {
                        let copies: Vec<Solid> = self.selected.iter().map(|&i| f.solids[i].clone()).collect();
                        for mut c in copies {
                            c.name += " 2";
                            f.solids.push(c);
                        }
                        self.selected.clear();
                    }
                    if ui.button(tr("Delete Selected", "선택 삭제")).clicked() {
                        let mut i = 0;
                        f.solids.retain(|_| {
                            i += 1;
                            !self.selected.contains(&(i - 1))
                        });
                        self.selected.clear();
                    }
                });
            }
            if ui.button(tr("Add Solid", "솔리드 추가")).clicked() {
                let mut ends = [(0, 0); 3];
                for (axis, end) in ends.iter_mut().enumerate() {
                    let mut ids = f.planes.iter().filter(|p| p.axis == axis).map(|p| p.id);
                    let a = ids.next();
                    let b = ids.next();
                    match (a, b) {
                        (Some(a), Some(b)) => *end = (a, b),
                        _ => {
                            self.message = trf!(
                                "At least 2 reference planes are needed for {}",
                                "{} 방향의 참조 평면이 2개 이상 필요합니다",
                                axes()[axis]
                            );
                            return;
                        }
                    }
                }
                let n = format!("Solid {}", f.solids.len() + 1);
                f.add_solid(&n, ends[0], ends[1], ends[2], false, Material::Wood);
            }
        });
    }

    /// 임시 프로젝트에 현재 유형 하나만 배치한다.
    fn preview(&self) -> Result<Project, String> {
        let def = self.family.types.get(self.current);
        self.family.blocks(def)?;
        let mut preview = Project::new();
        let first = preview.load_family(&self.family)?;
        let type_id = def.and_then(|d| preview.types.iter().find(|t| t.source != 0 && t.name == d.name)).map_or(first, |t| t.id);
        let level = preview.levels[0].id;
        preview.add(type_id, Kind::Component { level, offset: 0.0, position: DVec2::ZERO, angle: 0.0 });
        Ok(preview)
    }

    fn views(&mut self, ui: &mut egui::Ui) {
        let plans =
            [(tr("Plan (X-Y)", "평면 (X-Y)"), 0, 1), (tr("Front (X-Z)", "정면 (X-Z)"), 0, 2), (tr("Side (Y-Z)", "측면 (Y-Z)"), 1, 2)];
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.view, 0, tr("All", "전체"));
            ui.selectable_value(&mut self.view, 1, "3D");
            for (i, (title, ..)) in plans.iter().enumerate() {
                ui.selectable_value(&mut self.view, i + 2, *title);
            }
        });
        let full = ui.available_size();
        if self.view >= 2 {
            let (title, h, v) = plans[(self.view - 2).min(2)];
            ui.label(title);
            self.drawing(ui, Vec2::new(full.x, (full.y - 24.0).max(100.0)), h, v);
            return;
        }
        let height = if self.view == 1 { full.y - 24.0 } else { full.y * 0.55 };
        ui.label(tr("3D preview (drag: orbit, wheel: zoom)", "3D 미리보기 (드래그: 회전, 휠: 확대)"));
        let (rect, response) = ui.allocate_exact_size(Vec2::new(full.x, height.max(100.0)), Sense::click_and_drag());
        ui.painter().rect_filled(rect, 0.0, theme::SKY);
        let (preview, error) = match self.preview() {
            Ok(p) => {
                self.last_good = Some(p.clone());
                (p, None)
            }
            Err(e) => (self.last_good.clone().unwrap_or_else(Project::new), Some(e)),
        };
        if self.need_fit {
            self.cam.fit(&preview.prisms());
            self.need_fit = false;
        }
        if response.dragged() {
            self.cam.orbit(ui.input(|i| i.pointer.delta()));
        }
        if response.contains_pointer() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            self.cam.zoom(pinch as f64 * (scroll as f64 * 0.003).exp());
        }
        ui.painter().add(egui_wgpu::Callback::new_paint_callback(
            rect,
            view::build_scene(
                &preview,
                &self.cam,
                rect,
                &[],
                &Default::default(),
                &Default::default(),
                &Default::default(),
                &Default::default(),
                None,
                &[],
            ),
        ));
        if let Some(e) = error {
            let text = trf!("Showing the last valid shape — {e}", "마지막 정상 형상 표시 중 — {e}");
            ui.painter().text(
                rect.left_top() + Vec2::splat(8.0),
                Align2::LEFT_TOP,
                text,
                FontId::proportional(13.0),
                Color32::from_rgb(255, 130, 110),
            );
        }

        if self.view == 1 {
            return;
        }
        let part = Vec2::new((full.x - 16.0) / 3.0, ui.available_height().max(80.0) - 20.0);
        ui.horizontal(|ui| {
            for (title, h, v) in plans {
                ui.vertical(|ui| {
                    ui.label(title);
                    self.drawing(ui, part, h, v);
                });
            }
        });
    }

    /// 참조 평면(점선)과 치수를 표시하는 2D 도면
    fn drawing(&self, ui: &mut egui::Ui, size: Vec2, h: usize, v: usize) {
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, crate::theme::canvas());
        let def = self.family.types.get(self.current);
        let Ok(positions) = self.family.plane_positions(def) else { return };
        let extent = |axis: usize| {
            let values = self.family.planes.iter().filter(|p| p.axis == axis).filter_map(|p| positions.get(&p.id).copied());
            values.fold((0.0f64, 100.0f64), |(lo, hi), x| (lo.min(x), hi.max(x)))
        };
        let ((x0, x1), (y0, y1)) = (extent(h), extent(v));
        let scale = ((rect.width() as f64 - 165.0) / (x1 - x0)).min((rect.height() as f64 - 50.0) / (y1 - y0)).max(0.001);
        let at = |x: f64, y: f64| {
            Pos2::new(
                rect.center().x - 58.0 + ((x - (x0 + x1) / 2.0) * scale) as f32,
                rect.center().y + 8.0 - ((y - (y0 + y1) / 2.0) * scale) as f32,
            )
        };
        // 실제 형상: 아랫면·윗면 윤곽과 세로 모서리를 투영한다.
        for prism in self.preview().ok().or_else(|| self.last_good.clone()).unwrap_or_else(Project::new).prisms() {
            let c = prism.material.map_or([0.6; 3], |m| m.color()).map(|c| (c * 255.0) as u8);
            let fill = Color32::from_rgba_unmultiplied(c[0], c[1], c[2], 60);
            let stroke = Stroke::new(1.0, crate::theme::ink());
            let top = prism.top_poly();
            let point = |p: DVec2, z: f64| {
                let q = [p.x, p.y, z];
                at(q[h], q[v])
            };
            if v == 1 {
                // 가는 삼각형의 테두리 번짐을 막기 위해 가장자리 다듬기 없이 채운다.
                let mut mesh = egui::Mesh::default();
                for t in crate::model::triangulate(&prism.poly) {
                    let base = mesh.vertices.len() as u32;
                    for p in t {
                        mesh.colored_vertex(point(p, prism.z0), fill);
                    }
                    mesh.add_triangle(base, base + 1, base + 2);
                }
                painter.add(Shape::mesh(mesh));
            }
            let n = prism.poly.len();
            for i in 0..n {
                let j = (i + 1) % n;
                if v == 2 {
                    let face = vec![
                        point(prism.poly[i], prism.z0),
                        point(prism.poly[j], prism.z0),
                        point(top[j], prism.z1),
                        point(top[i], prism.z1),
                    ];
                    painter.add(Shape::convex_polygon(face, fill.gamma_multiply(0.4), Stroke::NONE));
                }
                if prism.draws_edge(i) {
                    painter.line_segment([point(prism.poly[i], prism.z0), point(prism.poly[j], prism.z0)], stroke);
                    painter.line_segment([point(top[i], prism.z1), point(top[j], prism.z1)], stroke);
                }
                if prism.draws_post(i) {
                    painter.line_segment([point(prism.poly[i], prism.z0), point(top[i], prism.z1)], stroke);
                }
            }
        }
        // 선택한 솔리드는 평면이 정하는 범위를 강조한다.
        for solid in self.selected.iter().filter_map(|&i| self.family.solids.get(i)) {
            let span = |axis: usize| Some((*positions.get(&solid.min[axis])?, *positions.get(&solid.max[axis])?));
            if let (Some((a, b)), Some((c, d))) = (span(h), span(v)) {
                let area = egui::Rect::from_two_pos(at(a, c), at(b, d));
                painter.rect_stroke(area, 0.0, Stroke::new(2.5, crate::BLUE), egui::StrokeKind::Outside);
            }
        }
        // 가까운 평면의 글자는 겹치지 않도록 한 줄씩 비킨다.
        let mut planes: Vec<(&Plane, f64)> = self
            .family
            .planes
            .iter()
            .filter_map(|p| Some((p, *positions.get(&p.id)?)))
            .filter(|(p, _)| p.axis == h || p.axis == v)
            .collect();
        planes.sort_by(|a, b| a.1.total_cmp(&b.1));
        let stroke = Stroke::new(1.0, PLANE);
        let (mut last_right, mut top_row, mut last_top, mut shift) = (f32::MIN, 0, f32::MAX, 0.0);
        for (p, value) in planes {
            if p.axis == h {
                let x = at(value, y0).x;
                painter.extend(Shape::dashed_line(&[Pos2::new(x, rect.top() + 30.0), Pos2::new(x, rect.bottom() - 4.0)], stroke, 6.0, 4.0));
                top_row = if x - last_right < 34.0 { (top_row + 1) % 2 } else { 0 };
                last_right = x;
                painter.text(
                    Pos2::new(x, rect.top() + 4.0 + 13.0 * top_row as f32),
                    Align2::CENTER_TOP,
                    format!("{value:.0}"),
                    FontId::proportional(11.0),
                    PLANE,
                );
            } else {
                let y = at(x0, value).y;
                painter.extend(Shape::dashed_line(
                    &[Pos2::new(rect.left() + 4.0, y), Pos2::new(rect.right() - 125.0, y)],
                    stroke,
                    6.0,
                    4.0,
                ));
                shift = if last_top - y < 12.0 { shift + 12.0 - (last_top - y) } else { 0.0 };
                last_top = y;
                painter.text(
                    Pos2::new(rect.right() - 121.0, y - shift),
                    Align2::LEFT_CENTER,
                    format!("{} {value:.0}", p.name),
                    FontId::proportional(11.0),
                    PLANE,
                );
            }
        }
    }
}
