//! Walk(보행) 모드: 사람 눈높이에서 걸어 다니며 검토한다 (Navisworks의 Walk).

use crate::App;
use crate::i18n::tr;
use crate::model::{Category, Prism};
use crate::terrain::Terrain;
use crate::view::Camera3D;
use eframe::egui::{self, Key, PointerButton};
use glam::{DVec2, DVec3};

/// 눈높이, 몸 반지름, 오를 수 있는 턱 (mm)
const EYE: f64 = 1600.0;
const RADIUS: f64 = 300.0;
const STEP: f64 = 400.0;
/// 눈에서 시점 목표점까지의 거리
const AHEAD: f64 = 1000.0;

#[derive(Default)]
pub struct Walk {
    /// 켜기 전 시점. Some이면 보행 중이다.
    before: Option<Camera3D>,
    pub gravity: bool,
    pub collision: bool,
    fall: f64,
}

impl Walk {
    pub fn active(&self) -> bool {
        self.before.is_some()
    }
}

/// 눈 위치와 방향으로 카메라를 둔다.
fn place(camera: &mut Camera3D, eye: DVec3, yaw: f64, pitch: f64) {
    let back = DVec3::new(yaw.cos() * pitch.cos(), yaw.sin() * pitch.cos(), pitch.sin());
    (camera.yaw, camera.pitch, camera.distance, camera.ortho) = (yaw, pitch, AHEAD, false);
    camera.target = eye - back * AHEAD;
}

/// 광선과 삼각형의 교차 거리
fn hit(origin: DVec3, dir: DVec3, [a, b, c]: &[DVec3; 3]) -> Option<f64> {
    let (e1, e2) = (*b - *a, *c - *a);
    let h = dir.cross(e2);
    let det = e1.dot(h);
    if det.abs() < 1e-9 {
        return None;
    }
    let s = origin - *a;
    let u = s.dot(h) / det;
    let q = s.cross(e1);
    let v = dir.dot(q) / det;
    let t = e2.dot(q) / det;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 1e-6).then_some(t)
}

fn nearest(origin: DVec3, dir: DVec3, solid: &[[DVec3; 3]]) -> Option<f64> {
    solid.iter().filter_map(|t| hit(origin, dir, t)).min_by(f64::total_cmp)
}

/// 수평 이동. 벽에 막히면 x, y 방향으로 나눠 미끄러진다.
fn slide(eye: DVec3, step: DVec2, solid: &[[DVec3; 3]]) -> DVec3 {
    let free = |from: DVec3, step: DVec2| {
        let length = step.length();
        if length < 1e-9 {
            return false;
        }
        let dir = (step / length).extend(0.0);
        let side = DVec3::new(-dir.y, dir.x, 0.0) * RADIUS * 0.7;
        // 턱보다 높은 곳부터 머리까지, 몸의 가운데와 양옆을 검사한다.
        [EYE - STEP - 50.0, 700.0, 0.0].iter().all(|down| {
            [DVec3::ZERO, side, -side]
                .iter()
                .all(|offset| nearest(from + *offset - DVec3::Z * *down, dir, solid).is_none_or(|t| t > length + RADIUS))
        })
    };
    let mut at = eye;
    if free(at, step) {
        return at + step.extend(0.0);
    }
    for part in [DVec2::new(step.x, 0.0), DVec2::new(0.0, step.y)] {
        if free(at, part) {
            at += part.extend(0.0);
        }
    }
    at
}

/// 발밑의 바닥 높이. 턱 높이까지는 올라선다.
fn floor_below(eye: DVec3, solid: &[[DVec3; 3]], ground: f64) -> f64 {
    let from = eye - DVec3::Z * (EYE - STEP);
    let under = nearest(from, -DVec3::Z, solid).map(|t| from.z - t);
    under.map_or(ground, |z| if ground <= from.z { z.max(ground) } else { z })
}

/// 부딪치는 면. 문은 지나갈 수 있다.
fn solid_of(prisms: &[Prism]) -> Vec<[DVec3; 3]> {
    prisms.iter().filter(|p| p.category != Category::Door).flat_map(|p| p.triangles().into_iter().map(|t| t.1)).collect()
}

impl App {
    fn ground_at(&self, at: DVec2) -> f64 {
        let terrain = self.project.ground().and_then(|g| Terrain::height_at(&g, at));
        terrain.unwrap_or_else(|| self.project.levels.iter().map(|l| l.elevation).min_by(f64::total_cmp).unwrap_or(0.0))
    }

    /// 뷰 막대의 Walk 단추와 설정
    pub(crate) fn walk_controls(&mut self, ui: &mut egui::Ui) {
        if ui.selectable_label(self.walk.active(), tr("Walk", "보행")).clicked() {
            match self.walk.before.take() {
                Some(camera) => self.cam3 = camera,
                None => {
                    self.walk = Walk { before: Some(self.cam3), gravity: true, collision: true, fall: 0.0 };
                    // 보고 있던 곳의 수평 위치, 가장 낮은 레벨(지형) 위에서 시작한다.
                    let forward = DVec2::new(-self.cam3.yaw.cos(), -self.cam3.yaw.sin());
                    let start = self.cam3.target.truncate() - forward * 4000.0;
                    let eye = start.extend(self.ground_at(start) + EYE);
                    let yaw = self.cam3.yaw;
                    place(&mut self.cam3, eye, yaw, 0.0);
                    self.need_fit = false;
                }
            }
        }
        if self.walk.active() {
            ui.checkbox(&mut self.walk.gravity, tr("Gravity", "중력"));
            ui.checkbox(&mut self.walk.collision, tr("Collision", "충돌"));
            ui.weak(tr(
                "Left drag: move / turn · Right drag: look · WASD · Q/E: up/down · Esc: exit",
                "왼쪽 끌기: 이동/회전 · 오른쪽 끌기: 둘러보기 · WASD · Q/E: 위/아래 · Esc: 끝",
            ));
        }
    }

    /// 입력에 따라 한 프레임 걷는다.
    pub(crate) fn walk_step(&mut self, ui: &egui::Ui, response: &egui::Response, camera: &mut Camera3D, prisms: &[Prism]) {
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            if let Some(before) = self.walk.before.take() {
                *camera = before;
            }
            return;
        }
        let typing = ui.ctx().egui_wants_keyboard_input();
        let (dt, shift, keys) = ui.input(|i| {
            let axis = |plus: Key, other: Key, minus: Key, another: Key| {
                (i.key_down(plus) || i.key_down(other)) as i32 as f64 - (i.key_down(minus) || i.key_down(another)) as i32 as f64
            };
            let keys = DVec3::new(
                axis(Key::D, Key::ArrowRight, Key::A, Key::ArrowLeft),
                axis(Key::W, Key::ArrowUp, Key::S, Key::ArrowDown),
                axis(Key::E, Key::PageUp, Key::Q, Key::PageDown),
            );
            (i.stable_dt.min(0.05) as f64, i.modifiers.shift, if typing { DVec3::ZERO } else { keys })
        });
        let (mut yaw, mut pitch) = (camera.yaw, camera.pitch);
        let mut eye = camera.eye();
        let mut drive = 0.0;
        if response.dragged_by(PointerButton::Secondary) || response.dragged_by(PointerButton::Middle) {
            let d = ui.input(|i| i.pointer.delta());
            yaw -= d.x as f64 * 0.005;
            pitch = (pitch + d.y as f64 * 0.005).clamp(-1.3, 1.3);
        } else if response.dragged_by(PointerButton::Primary) {
            // 누른 자리에서 벌어진 만큼 계속 걷고 돈다.
            let (from, now) = ui.input(|i| (i.pointer.press_origin(), i.pointer.interact_pos()));
            if let (Some(from), Some(now)) = (from, now) {
                let d = now - from;
                yaw -= (d.x as f64 / 150.0).clamp(-2.0, 2.0) * dt;
                drive = (-d.y as f64 / 100.0).clamp(-2.0, 2.0);
            }
        }
        let speed = if shift { 4000.0 } else { 1800.0 };
        let forward = DVec2::new(-yaw.cos(), -yaw.sin());
        let side = DVec2::new(-yaw.sin(), yaw.cos());
        let step = (forward * (keys.y + drive) + side * keys.x) * speed * dt;
        let solid = if self.walk.collision || self.walk.gravity { solid_of(prisms) } else { vec![] };
        if step != DVec2::ZERO {
            eye = if self.walk.collision { slide(eye, step, &solid) } else { eye + step.extend(0.0) };
        }
        eye.z += keys.z * 1500.0 * dt;
        let mut moving = step != DVec2::ZERO || keys.z != 0.0 || response.dragged();
        if self.walk.gravity {
            let stand = floor_below(eye, &solid, self.ground_at(eye.truncate())) + EYE;
            if eye.z > stand + 1.0 {
                self.walk.fall += 9800.0 * dt;
                eye.z = (eye.z - self.walk.fall * dt).max(stand);
                moving = true;
            } else {
                (eye.z, self.walk.fall) = (stand, 0.0);
            }
        }
        place(camera, eye, yaw, pitch);
        if moving {
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(x0: f64, x1: f64, z1: f64, category: Category) -> Prism {
        let poly = vec![DVec2::new(x0, -1000.0), DVec2::new(x1, -1000.0), DVec2::new(x1, 1000.0), DVec2::new(x0, 1000.0)];
        Prism::new(1, category, poly, 0.0, z1)
    }

    #[test]
    fn walls_stop_and_steps_are_climbed() {
        let eye = DVec3::new(0.0, 0.0, EYE);
        let wall = solid_of(&[block(500.0, 700.0, 3000.0, Category::Wall)]);
        assert_eq!(slide(eye, DVec2::new(400.0, 0.0), &wall), eye);
        // 벽을 따라서는 미끄러진다.
        assert_eq!(slide(eye, DVec2::new(400.0, 100.0), &wall), eye + DVec3::Y * 100.0);
        let door = solid_of(&[block(500.0, 700.0, 2100.0, Category::Door)]);
        assert_eq!(slide(eye, DVec2::new(400.0, 0.0), &door).x, 400.0);
        let step = solid_of(&[block(-100.0, 900.0, 200.0, Category::Floor)]);
        assert_eq!(slide(eye, DVec2::new(400.0, 0.0), &step).x, 400.0);
        assert_eq!(floor_below(eye, &step, 0.0), 200.0);
        assert_eq!(floor_below(eye, &[], 0.0), 0.0);
    }

    #[test]
    fn the_camera_sits_at_the_eye() {
        let mut camera = Camera3D::new();
        let eye = DVec3::new(100.0, 200.0, 1600.0);
        place(&mut camera, eye, 0.3, 0.2);
        assert!(camera.eye().distance(eye) < 1e-9);
    }
}
