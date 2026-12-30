//! 렌더링: 광선 추적으로 햇빛, 부드러운 그림자, 간접광, 유리 비침을 계산해 PNG로 저장한다.

use crate::family::Material;
use crate::i18n::{tr, trf};
use crate::model::{Category, LIGHT, Project, ViewSettings};
use crate::terrain::{self, CHUNKS};
use crate::view::{Camera3D, base_color};
use eframe::egui::{self, Rect};
use glam::{DVec2, DVec3};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const SIZES: [(usize, usize); 3] = [(1280, 720), (1920, 1080), (3840, 2160)];
const QUALITIES: [u32; 3] = [16, 64, 256];

#[derive(Clone, Copy)]
struct Surface {
    color: DVec3,
    pattern: u8,
    glass: bool,
    /// 켜진 조명 기구 면
    emit: bool,
}

struct Triangle {
    a: DVec3,
    e1: DVec3,
    e2: DVec3,
    normals: [DVec3; 3],
    surface: Surface,
}

struct Node {
    lo: DVec3,
    hi: DVec3,
    /// 잎이면 삼각형 범위, 아니면 (오른쪽 자식 번호, 0)
    start: u32,
    count: u32,
}

struct Hit {
    t: f64,
    normal: DVec3,
    face: DVec3,
    surface: Surface,
}

pub struct Model {
    triangles: Vec<Triangle>,
    nodes: Vec<Node>,
    clip: Option<[DVec3; 2]>,
    /// 지형이 없을 때 바닥면 높이
    floor: Option<f64>,
    sun: Option<DVec3>,
    /// 점광원 위치 (조명 패밀리 아래쪽)
    lights: Vec<DVec3>,
}

/// 조명 방식. Revit처럼 해와 인공 조명을 고른다.
#[derive(Clone, Copy, PartialEq, Default)]
pub enum Scheme {
    #[default]
    SunAndArtificial,
    Sun,
    Artificial,
}

/// 조명 빛의 색(선형)과 세기 (1 m 거리 기준)
const LAMP: DVec3 = DVec3::new(5.0, 4.3, 3.3);

fn linear(c: [f32; 3]) -> DVec3 {
    DVec3::new((c[0] as f64).powf(2.2), (c[1] as f64).powf(2.2), (c[2] as f64).powf(2.2))
}

impl Model {
    pub fn new(project: &Project, settings: &ViewSettings, hidden: &HashSet<u64>) -> Self {
        let types: HashMap<u64, (Option<[u8; 3]>, u8)> =
            project.elements.iter().filter_map(|e| project.ty(e.type_id).map(|t| (e.id, (t.color, t.pattern)))).collect();
        let prisms: Vec<_> = project.prisms().into_iter().filter(|p| !hidden.contains(&p.owner)).collect();
        let mut triangles = Vec::new();
        let mut push = |points: [DVec3; 3], normals: [DVec3; 3], surface: Surface| {
            let (e1, e2) = (points[1] - points[0], points[2] - points[0]);
            if e1.cross(e2).length_squared() > 1e-6 {
                triangles.push(Triangle { a: points[0], e1, e2, normals, surface });
            }
        };
        let lamps: HashSet<u64> = project
            .elements
            .iter()
            .filter(|e| project.ty(e.type_id).is_some_and(|t| t.source == 0 && t.family == LIGHT))
            .map(|e| e.id)
            .collect();
        // 조명마다 형상 상자를 구해 바닥 면 바로 아래에 광원을 둔다.
        let mut boxes: std::collections::BTreeMap<u64, [DVec3; 2]> = Default::default();
        for p in prisms.iter().filter(|p| lamps.contains(&p.owner)) {
            let b = boxes.entry(p.owner).or_insert([DVec3::splat(f64::MAX), DVec3::splat(f64::MIN)]);
            for point in p.triangles().into_iter().flat_map(|t| t.1) {
                *b = [b[0].min(point), b[1].max(point)];
            }
        }
        let lights = boxes.values().map(|[lo, hi]| DVec3::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0, lo.z - 40.0)).collect();
        for p in &prisms {
            let (color, pattern) = types.get(&p.owner).copied().unwrap_or((None, 0));
            let color = p.material.map_or_else(|| color.map_or(base_color(p.category), |c| c.map(|v| v as f32 / 255.0)), |m| m.color());
            let glass = p.material == Some(Material::Glass) || (p.material.is_none() && p.category == Category::Window);
            let surface = Surface {
                color: linear(color),
                pattern: if p.material.is_none() { pattern } else { 0 },
                glass,
                emit: lamps.contains(&p.owner),
            };
            for (normals, points) in p.triangles() {
                push(points, normals, surface);
            }
        }
        let linked = Surface { color: linear([0.62, 0.66, 0.72]), pattern: 0, glass: false, emit: false };
        let shown = project.underlays.iter().flat_map(|u| {
            let hidden: Vec<_> = u.objects.iter().filter(|o| o.hidden).map(|o| o.start..o.start + o.len).collect();
            u.mesh.iter().enumerate().filter(move |(i, _)| !hidden.iter().any(|r| r.contains(i))).map(|(_, t)| t)
        });
        for t in shown {
            let normal = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
            push(*t, [normal; 3], linked);
        }
        let ground = project.ground();
        if let Some(heights) = &ground {
            let surface = Surface { color: linear([0.36, 0.46, 0.27]), pattern: 0, glass: false, emit: false };
            for cy in 0..CHUNKS {
                for cx in 0..CHUNKS {
                    for t in terrain::chunk_triangles(heights, cx, cy, 2, [2; 4]) {
                        push(t, t.map(|p| terrain::normal(heights, p)), surface);
                    }
                }
            }
        }
        let floor = if ground.is_some() {
            None
        } else {
            // 가장 낮은 객체의 바로 아래에 바닥을 둔다.
            Some(
                prisms
                    .iter()
                    .map(|p| p.z0)
                    .chain(project.underlays.iter().flat_map(|u| u.mesh.iter().flatten().map(|p| p.z)))
                    .min_by(f64::total_cmp)
                    .unwrap_or(0.0)
                    - 5.0,
            )
        };
        let (azimuth, altitude) = (settings.azimuth.to_radians(), settings.altitude.clamp(5.0, 89.0).to_radians());
        let sun = DVec3::new(azimuth.sin() * altitude.cos(), azimuth.cos() * altitude.cos(), altitude.sin());
        let mut model = Model { triangles, nodes: vec![], clip: settings.section_box, floor, sun: Some(sun), lights };
        if !model.triangles.is_empty() {
            model.build(0, model.triangles.len());
        }
        model
    }

    pub fn with_scheme(mut self, scheme: Scheme) -> Self {
        match scheme {
            Scheme::SunAndArtificial => {}
            Scheme::Sun => self.lights.clear(),
            Scheme::Artificial => self.sun = None,
        }
        self
    }

    /// 삼각형 범위를 감싸는 상자 나무를 만든다.
    fn build(&mut self, start: usize, end: usize) -> usize {
        let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
        for t in &self.triangles[start..end] {
            for p in [t.a, t.a + t.e1, t.a + t.e2] {
                (lo, hi) = (lo.min(p), hi.max(p));
            }
        }
        let index = self.nodes.len();
        self.nodes.push(Node { lo, hi, start: start as u32, count: (end - start) as u32 });
        if end - start > 4 {
            let size = hi - lo;
            let axis = if size.x > size.y && size.x > size.z {
                0
            } else if size.y > size.z {
                1
            } else {
                2
            };
            let middle = (start + end) / 2;
            self.triangles[start..end].select_nth_unstable_by(middle - start, |a, b| {
                let center = |t: &Triangle| t.a[axis] * 3.0 + t.e1[axis] + t.e2[axis];
                center(a).total_cmp(&center(b))
            });
            self.build(start, middle);
            let right = self.build(middle, end);
            self.nodes[index].start = right as u32;
            self.nodes[index].count = 0;
        }
        index
    }

    fn inside(&self, p: DVec3) -> bool {
        self.clip.is_none_or(|[lo, hi]| p.cmpge(lo).all() && p.cmple(hi).all())
    }

    /// reach 안에서 가장 가까운 교차점. any면 아무 교차나 찾으면 끝낸다 (그림자, 유리는 통과).
    fn trace(&self, origin: DVec3, dir: DVec3, any: bool, reach: f64) -> Option<Hit> {
        let mut best: Option<Hit> = None;
        let mut limit = reach;
        if let Some(z) = self.floor {
            let t = (z - origin.z) / dir.z;
            if t > 1e-3 && t < reach && self.inside(origin + dir * t) {
                limit = t;
                best = Some(Hit {
                    t,
                    normal: DVec3::Z,
                    face: DVec3::Z,
                    surface: Surface { color: DVec3::splat(0.16), pattern: 0, glass: false, emit: false },
                });
                if any {
                    return best;
                }
            }
        }
        if self.nodes.is_empty() {
            return best;
        }
        let inverse = dir.recip();
        let mut stack = [0usize; 64];
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let index = stack[top];
            let node = &self.nodes[index];
            let (a, b) = ((node.lo - origin) * inverse, (node.hi - origin) * inverse);
            let (near, far) = (a.min(b).max_element(), a.max(b).min_element());
            if near > far || far < 0.0 || near > limit {
                continue;
            }
            if node.count == 0 {
                stack[top] = node.start as usize;
                stack[top + 1] = index + 1;
                top += 2;
                continue;
            }
            for tri in &self.triangles[node.start as usize..(node.start + node.count) as usize] {
                let h = dir.cross(tri.e2);
                let det = tri.e1.dot(h);
                if det.abs() < 1e-9 {
                    continue;
                }
                let q = origin - tri.a;
                let u = q.dot(h) / det;
                if !(0.0..=1.0).contains(&u) {
                    continue;
                }
                let k = q.cross(tri.e1);
                let v = dir.dot(k) / det;
                if v < 0.0 || u + v > 1.0 {
                    continue;
                }
                let t = tri.e2.dot(k) / det;
                if t <= 1e-3 || t >= limit || (any && tri.surface.glass) || !self.inside(origin + dir * t) {
                    continue;
                }
                limit = t;
                let mut face = tri.e1.cross(tri.e2).normalize();
                if face.dot(dir) > 0.0 {
                    face = -face;
                }
                let mut normal = (tri.normals[0] * (1.0 - u - v) + tri.normals[1] * u + tri.normals[2] * v).normalize_or(face);
                if normal.dot(face) < 0.0 {
                    normal = -normal;
                }
                best = Some(Hit { t, normal, face, surface: tri.surface });
                if any {
                    return best;
                }
            }
        }
        best
    }

    fn sky(&self, dir: DVec3) -> DVec3 {
        if self.sun.is_none() {
            return DVec3::new(0.012, 0.016, 0.03);
        }
        let k = dir.z.max(0.0).sqrt();
        DVec3::new(0.80, 0.85, 0.92).lerp(DVec3::new(0.28, 0.48, 0.85), k)
    }

    /// 광선 하나가 가져오는 빛 (선형 색)
    fn radiance(&self, mut origin: DVec3, mut dir: DVec3, random: &mut Random) -> DVec3 {
        let mut total = DVec3::ZERO;
        let mut weight = DVec3::ONE;
        let mut bounces = 0;
        for _ in 0..8 {
            let Some(hit) = self.trace(origin, dir, false, f64::MAX) else {
                return total + weight * self.sky(dir);
            };
            let point = origin + dir * hit.t;
            if hit.surface.glass {
                // 비스듬히 볼수록 많이 비친다.
                let reflect = 0.18 + 0.82 * (1.0 - hit.face.dot(-dir).max(0.0)).powi(5);
                if random.next() < reflect {
                    dir -= hit.face * 2.0 * dir.dot(hit.face);
                    origin = point + hit.face;
                } else {
                    weight *= DVec3::splat(0.75) + hit.surface.color * 0.25;
                    origin = point + dir * 1.0;
                }
                continue;
            }
            if hit.surface.emit {
                // 직접 빛은 광원에서 계산하므로 눈에 바로 보일 때만 밝게 한다.
                if bounces == 0 && !self.lights.is_empty() {
                    total += weight * LAMP * 0.3;
                }
                if !self.lights.is_empty() {
                    break;
                }
            }
            let color = hit.surface.color * pattern(hit.surface.pattern, point, hit.face);
            let start = point + hit.face;
            // 태양은 약간의 크기가 있어 그림자 가장자리가 부드럽다.
            if let Some(sun) = self.sun {
                let toward = (sun + random.sphere() * 0.01).normalize();
                let facing = hit.normal.dot(toward);
                if facing > 0.0 && hit.face.dot(toward) > 0.0 && self.trace(start, toward, true, f64::MAX).is_none() {
                    total += weight * color * DVec3::new(1.35, 1.26, 1.12) * facing;
                }
            }
            for lamp in &self.lights {
                // 거리의 제곱에 반비례한다. 광원에도 약간의 크기를 준다.
                let to = *lamp + random.sphere() * 60.0 - start;
                let distance = to.length();
                let toward = to / distance;
                let facing = hit.normal.dot(toward);
                if facing > 0.0 && hit.face.dot(toward) > 0.0 && self.trace(start, toward, true, distance).is_none() {
                    let meters = (distance / 1000.0).max(0.5);
                    total += weight * color * LAMP * facing / (meters * meters);
                }
            }
            bounces += 1;
            if bounces > 2 {
                break;
            }
            weight *= color;
            origin = start;
            dir = (hit.normal + random.sphere()).normalize_or(hit.normal);
            if dir.dot(hit.face) < 0.0 {
                dir -= hit.face * 2.0 * dir.dot(hit.face);
            }
        }
        total
    }
}

fn pattern(kind: u8, p: DVec3, normal: DVec3) -> f64 {
    let uv =
        if normal.z.abs() < 0.7 { DVec2::new(if normal.x.abs() > normal.y.abs() { p.y } else { p.x }, p.z) } else { DVec2::new(p.x, p.y) };
    let hash = |x: f64, y: f64| ((x * 12.9898 + y * 78.233).sin() * 43758.5453).rem_euclid(1.0);
    let joint = |x: f64, size: f64, width: f64| x.rem_euclid(size) <= width;
    match kind {
        1 => {
            let row = (uv.y / 75.0).floor();
            let x = uv.x + row.rem_euclid(2.0) * 105.0;
            if joint(uv.y, 75.0, 10.0) || joint(x, 210.0, 10.0) { 1.25 } else { 0.9 + 0.14 * hash((x / 210.0).floor(), row) }
        }
        2 => {
            if joint(uv.x, 600.0, 8.0) || joint(uv.y, 600.0, 8.0) {
                0.7
            } else {
                0.96 + 0.08 * hash((uv.x / 600.0).floor(), (uv.y / 600.0).floor())
            }
        }
        3 => {
            let row = (uv.y / 150.0).floor();
            let x = uv.x + hash(row, 1.0) * 1800.0;
            if joint(uv.y, 150.0, 5.0) || joint(x, 1800.0, 5.0) { 0.6 } else { 0.9 + 0.18 * hash((x / 1800.0).floor(), row) }
        }
        4 => 0.93 + 0.14 * hash((uv.x / 25.0).floor(), (uv.y / 25.0).floor()),
        _ => 1.0,
    }
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn sphere(&mut self) -> DVec3 {
        let z = self.next() * 2.0 - 1.0;
        let a = self.next() * std::f64::consts::TAU;
        let r = (1.0 - z * z).sqrt();
        DVec3::new(r * a.cos(), r * a.sin(), z)
    }
}

/// 한 번의 표본을 sum에 더한다.
fn pass(model: &Model, camera: &Camera3D, width: usize, sum: &mut [DVec3], number: u32, stop: &AtomicBool) {
    let height = sum.len() / width;
    let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width as f32, height as f32));
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    // 줄마다 계산량이 달라 잘게 나눠 번갈아 맡긴다.
    let rows: Mutex<Vec<(usize, &mut [DVec3])>> = Mutex::new(sum.chunks_mut(width).enumerate().collect());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let Some((y, row)) = rows.lock().ok().and_then(|mut r| r.pop()) else { break };
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let mut random = Random(
                        (y as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (number as u64 + 1).wrapping_mul(0xD1B5_4A32_D192_ED03) | 1,
                    );
                    for (x, out) in row.iter_mut().enumerate() {
                        let at = egui::pos2(x as f32 + random.next() as f32, y as f32 + random.next() as f32);
                        let (origin, dir) = camera.ray(rect, at);
                        *out += model.radiance(origin, dir, &mut random);
                    }
                }
            });
        }
    });
}

fn to_rgba(sum: &[DVec3], samples: u32) -> Vec<u8> {
    let map = |v: f64| {
        // 밝은 부분이 하얗게 날아가지 않게 눌러 준다.
        let v = v / samples as f64;
        let v = if v > 0.8 { 0.8 + 0.2 * (1.0 - (-(v - 0.8) / 0.2).exp()) } else { v };
        (v.max(0.0).powf(1.0 / 2.2) * 255.0 + 0.5) as u8
    };
    sum.iter().flat_map(|c| [map(c.x), map(c.y), map(c.z), 255]).collect()
}

fn write_png(path: &std::path::Path, width: usize, height: usize, rgba: &[u8]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().and_then(|mut w| w.write_image_data(rgba)).map_err(|e| e.to_string())
}

#[derive(Default)]
struct Output {
    rgba: Vec<u8>,
    samples: u32,
    changed: bool,
}

struct Job {
    width: usize,
    height: usize,
    target: u32,
    output: Arc<Mutex<Output>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub struct Window {
    size: usize,
    quality: usize,
    scheme: Scheme,
    job: Option<Job>,
    texture: Option<egui::TextureHandle>,
    message: String,
}

impl Window {
    pub fn new() -> Self {
        Self { quality: 1, ..Self::default() }
    }

    fn start(&mut self, model: Model, camera: Camera3D) {
        let ((width, height), target) = (SIZES[self.size], QUALITIES[self.quality]);
        let output = Arc::new(Mutex::new(Output::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (out, halt) = (output.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut sum = vec![DVec3::ZERO; width * height];
            for n in 0..target {
                pass(&model, &camera, width, &mut sum, n, &halt);
                if halt.load(Ordering::Relaxed) {
                    break;
                }
                let rgba = to_rgba(&sum, n + 1);
                if let Ok(mut o) = out.lock() {
                    *o = Output { rgba, samples: n + 1, changed: true };
                }
            }
        });
        self.texture = None;
        self.message.clear();
        self.job = Some(Job { width, height, target, output, stop });
    }

    /// 창을 그린다. 닫으면 false.
    pub fn show(&mut self, ctx: &egui::Context, camera: Camera3D, model: impl FnOnce() -> Model) -> bool {
        let mut open = true;
        let mut begin = false;
        egui::Window::new(tr("Render", "렌더링")).open(&mut open).collapsible(false).default_width(720.0).default_pos([300.0, 130.0]).show(
            ctx,
            |ui| {
                let samples = self.job.as_ref().and_then(|j| j.output.lock().ok().map(|o| o.samples)).unwrap_or(0);
                let running = self.job.as_ref().is_some_and(|j| samples < j.target && !j.stop.load(Ordering::Relaxed));
                ui.horizontal(|ui| {
                    let label = |i: usize| format!("{} × {}", SIZES[i].0, SIZES[i].1);
                    egui::ComboBox::from_id_salt("render size").selected_text(label(self.size)).show_ui(ui, |ui| {
                        for i in 0..SIZES.len() {
                            ui.selectable_value(&mut self.size, i, label(i));
                        }
                    });
                    let names = [tr("Draft", "초안"), tr("Medium", "보통"), tr("High", "고품질")];
                    egui::ComboBox::from_id_salt("render quality").selected_text(names[self.quality]).show_ui(ui, |ui| {
                        for (i, name) in names.iter().enumerate() {
                            ui.selectable_value(&mut self.quality, i, *name);
                        }
                    });
                    let schemes = [
                        (Scheme::SunAndArtificial, tr("Sun and artificial", "해 + 인공 조명")),
                        (Scheme::Sun, tr("Sun only", "해만")),
                        (Scheme::Artificial, tr("Artificial only", "인공 조명만")),
                    ];
                    let selected = schemes.iter().find(|s| s.0 == self.scheme).map_or("", |s| s.1);
                    egui::ComboBox::from_id_salt("render scheme").selected_text(selected).show_ui(ui, |ui| {
                        for (scheme, name) in schemes {
                            ui.selectable_value(&mut self.scheme, scheme, name);
                        }
                    });
                    if running {
                        if ui.button(tr("Stop", "중지")).clicked() {
                            if let Some(job) = &self.job {
                                job.stop.store(true, Ordering::Relaxed);
                            }
                        }
                    } else if ui.button(tr("Render", "렌더")).clicked() {
                        begin = true;
                    }
                    if ui.add_enabled(samples > 0, egui::Button::new(tr("Save PNG…", "PNG 저장…"))).clicked() {
                        if let Some(path) = rfd::FileDialog::new().add_filter("PNG", &["png"]).set_file_name("render.png").save_file() {
                            if let Some(job) = &self.job {
                                let data = job.output.lock().map(|o| o.rgba.clone()).unwrap_or_default();
                                self.message = match write_png(&path, job.width, job.height, &data) {
                                    Ok(()) => tr("Saved", "저장했습니다").into(),
                                    Err(e) => e,
                                };
                            }
                        }
                    }
                });
                if let Some(job) = &self.job {
                    if let Ok(mut o) = job.output.lock() {
                        if o.changed {
                            o.changed = false;
                            let image = egui::ColorImage::from_rgba_unmultiplied([job.width, job.height], &o.rgba);
                            self.texture = Some(ctx.load_texture("render", image, egui::TextureOptions::LINEAR));
                        }
                    }
                    let target = job.target;
                    ui.label(trf!("Samples {samples} / {target}", "표본 {samples} / {target}"));
                }
                if let Some(texture) = &self.texture {
                    ui.add(egui::Image::new(texture).max_width(ui.available_width()).max_height(420.0).maintain_aspect_ratio(true));
                }
                if !self.message.is_empty() {
                    ui.label(&self.message);
                }
                if running {
                    ctx.request_repaint_after(std::time::Duration::from_millis(200));
                }
            },
        );
        if begin {
            self.start(model().with_scheme(self.scheme), camera);
        }
        open
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Kind, LocationLine, WallTop};

    #[test]
    fn a_ceiling_light_brightens_the_floor_at_night() {
        let mut p = Project::new();
        let level = p.levels[0].id;
        let lamp = p.types.iter().find(|t| t.family == LIGHT).map(|t| (t.id, t.thickness)).unwrap();
        let at = DVec2::ZERO;
        let offset = p.light_offset(level, at, lamp.1);
        p.add(lamp.0, Kind::Component { level, position: at, offset, angle: 0.0 });
        // 바닥 높이를 0으로 정하기 위한 벽
        let wall = p.types[0].id;
        p.add(
            wall,
            Kind::Wall {
                a: DVec2::new(-2000.0, 9000.0),
                b: DVec2::new(2000.0, 9000.0),
                location: LocationLine::Center,
                base: level,
                base_offset: 0.0,
                top: WallTop::Unconnected(3000.0),
                bulge: 0.0,
            },
        );
        let settings = ViewSettings::default();
        let night = Model::new(&p, &settings, &HashSet::new()).with_scheme(Scheme::Artificial);
        assert_eq!(night.lights.len(), 1);
        let mut random = Random(7);
        let below = night.radiance(DVec3::new(0.0, -100.0, 1000.0), -DVec3::Z, &mut random);
        let far = night.radiance(DVec3::new(20000.0, 0.0, 1000.0), -DVec3::Z, &mut random);
        assert!(below.x > far.x * 5.0, "{below} {far}");
        let sunny = Model::new(&p, &settings, &HashSet::new()).with_scheme(Scheme::Sun);
        assert!(sunny.lights.is_empty() && sunny.sun.is_some());
    }

    #[test]
    fn a_wall_is_hit_and_casts_a_shadow() {
        let mut p = Project::new();
        let (type_id, level) = (p.types[0].id, p.levels[0].id);
        p.add(
            type_id,
            Kind::Wall {
                a: DVec2::new(-2000.0, 0.0),
                b: DVec2::new(2000.0, 0.0),
                location: LocationLine::Center,
                base: level,
                base_offset: 0.0,
                top: WallTop::Unconnected(3000.0),
                bulge: 0.0,
            },
        );
        let settings = ViewSettings { azimuth: 0.0, altitude: 45.0, ..Default::default() };
        let model = Model::new(&p, &settings, &HashSet::new());
        assert!(model.trace(DVec3::new(0.0, -5000.0, 1500.0), DVec3::Y, false, f64::MAX).is_some());
        assert!(model.trace(DVec3::new(0.0, -1000.0, 0.0), model.sun.unwrap(), true, f64::MAX).is_some());
        assert!(model.trace(DVec3::new(0.0, 1000.0, 0.0), model.sun.unwrap(), true, f64::MAX).is_none());
        let stop = AtomicBool::new(false);
        let mut sum = vec![DVec3::ZERO; 32 * 18];
        pass(&model, &Camera3D::new(), 32, &mut sum, 0, &stop);
        assert!(sum.iter().all(|c| c.is_finite()) && sum.iter().any(|c| c.length() > 0.1));
        let path = std::env::temp_dir().join(format!("giteul-render-{}.png", std::process::id()));
        write_png(&path, 32, 18, &to_rgba(&sum, 1)).unwrap();
        assert!(std::fs::read(&path).unwrap().starts_with(b"\x89PNG"));
        let _ = std::fs::remove_file(path);
    }
}
