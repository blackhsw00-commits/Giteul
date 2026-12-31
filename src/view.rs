//! 평면 뷰 좌표 변환, 3D·입면 카메라와 GPU 그리기.

use crate::model::{Category, Prism, Project, Style, ViewSettings};
use crate::terrain::{self, CHUNK, CHUNKS};
use eframe::egui::{self, Pos2, Rect, Vec2};
use eframe::egui_wgpu::{self, wgpu};
use glam::{DMat4, DVec2, DVec3, DVec4};
use std::collections::HashSet;

#[derive(Clone, Copy)]
pub struct Camera2D {
    pub center: DVec2,
    pub scale: f64,
}

impl Camera2D {
    pub fn to_screen(&self, r: Rect, p: DVec2) -> Pos2 {
        let d = (p - self.center) * self.scale;
        Pos2::new(r.center().x + d.x as f32, r.center().y - d.y as f32)
    }
    pub fn to_world(&self, r: Rect, p: Pos2) -> DVec2 {
        let d = p - r.center();
        self.center + DVec2::new(d.x as f64, -d.y as f64) / self.scale
    }
    pub fn zoom_at(&mut self, r: Rect, pointer: Pos2, factor: f64) {
        let before = self.to_world(r, pointer);
        self.scale = (self.scale * factor).clamp(0.002, 5.0);
        self.center += before - self.to_world(r, pointer);
    }
    pub fn pan(&mut self, delta: Vec2) {
        self.center -= DVec2::new(delta.x as f64, -delta.y as f64) / self.scale;
    }
    pub fn fit(&mut self, r: Rect, points: &[DVec2]) {
        let Some(&first) = points.first() else { return };
        let (lo, hi) = points.iter().fold((first, first), |(a, b), &p| (a.min(p), b.max(p)));
        let size = (hi - lo).max(DVec2::splat(1000.0));
        self.center = (lo + hi) / 2.0;
        self.scale = (r.width() as f64 / size.x).min(r.height() as f64 / size.y) * 0.85;
    }
}

#[derive(Clone, Copy)]
pub struct Camera3D {
    pub target: DVec3,
    pub yaw: f64,
    pub pitch: f64,
    pub distance: f64,
    pub ortho: bool,
    /// 목표점을 지나는 면보다 앞쪽을 잘라낸다 (단면).
    pub cut: bool,
}

impl Camera3D {
    pub fn new() -> Self {
        Self { target: DVec3::new(0.0, 0.0, 1500.0), yaw: -2.2, pitch: 0.55, distance: 20000.0, ortho: false, cut: false }
    }
    /// 입면: direction은 0=남, 1=동, 2=북, 3=서 (해당 방향에서 바라봄)
    pub fn elevation(direction: usize) -> Self {
        use std::f64::consts::FRAC_PI_2;
        Self { yaw: -FRAC_PI_2 + direction as f64 * FRAC_PI_2, pitch: 0.0, ortho: true, ..Self::new() }
    }
    /// 목표점에서 카메라를 향하는 방향
    fn back(&self) -> DVec3 {
        DVec3::new(self.yaw.cos() * self.pitch.cos(), self.yaw.sin() * self.pitch.cos(), self.pitch.sin())
    }
    pub fn right(&self) -> DVec3 {
        DVec3::new(-self.yaw.sin(), self.yaw.cos(), 0.0)
    }
    pub fn up(&self) -> DVec3 {
        self.back().cross(self.right())
    }
    /// 목표점을 원점으로 하는 투영 행렬 (큰 좌표에서도 떨림이 없도록 상대 좌표 사용)
    pub fn matrix(&self, aspect: f64) -> DMat4 {
        let view = DMat4::look_at_rh(self.back() * self.distance, DVec3::ZERO, self.up());
        let near = (self.distance * 0.01).max(10.0);
        let far = self.distance * 20.0 + 500_000.0;
        let proj = if self.ortho {
            let h = self.distance * 0.35;
            DMat4::orthographic_rh(-h * aspect, h * aspect, -h, h, if self.cut { self.distance } else { -far }, far)
        } else {
            DMat4::perspective_rh(40f64.to_radians(), aspect, near, far)
        };
        proj * view
    }
    pub fn orbit(&mut self, d: Vec2) {
        self.yaw -= d.x as f64 * 0.008;
        self.pitch = (self.pitch + d.y as f64 * 0.008).clamp(-1.5, 1.5);
    }
    pub fn pan(&mut self, d: Vec2, height: f32) {
        let per_pixel = self.distance * 0.72 / height.max(1.0) as f64;
        self.target += (-self.right() * d.x as f64 + self.up() * d.y as f64) * per_pixel;
    }
    pub fn zoom(&mut self, factor: f64) {
        self.distance = (self.distance / factor).clamp(500.0, 2_000_000.0);
    }
    /// 커서가 가리키는 곳이 화면에서 움직이지 않게 확대한다.
    pub fn zoom_at(&mut self, r: Rect, pointer: Pos2, factor: f64) {
        let (origin, dir) = self.ray(r, pointer);
        let forward = -self.back();
        let along = dir.dot(forward);
        let old = self.distance;
        self.zoom(factor);
        if along.abs() > 1e-6 {
            let point = origin + dir * ((self.target - origin).dot(forward) / along);
            self.target += (point - self.target) * (1.0 - self.distance / old);
        }
    }
    pub fn fit(&mut self, prisms: &[Prism]) {
        let mut lo = DVec3::splat(f64::MAX);
        let mut hi = DVec3::splat(f64::MIN);
        for s in prisms {
            for p in &s.poly {
                lo = lo.min(DVec3::new(p.x, p.y, s.z0));
                hi = hi.max(DVec3::new(p.x, p.y, s.z1));
            }
        }
        if prisms.is_empty() {
            return;
        }
        self.target = (lo + hi) / 2.0;
        self.distance = ((hi - lo).length() * 1.6).max(2000.0);
    }
    pub fn eye(&self) -> DVec3 {
        self.target + self.back() * self.distance
    }
    /// 화면 좌표 -> 월드 좌표
    pub fn project(&self, r: Rect, p: DVec3) -> Option<Pos2> {
        let c = self.matrix((r.width() / r.height()) as f64) * (p - self.target).extend(1.0);
        if c.w <= 0.0 {
            return None;
        }
        Some(Pos2::new(r.center().x + (c.x / c.w) as f32 * r.width() / 2.0, r.center().y - (c.y / c.w) as f32 * r.height() / 2.0))
    }
    pub fn ray(&self, r: Rect, p: Pos2) -> (DVec3, DVec3) {
        let inv = self.matrix((r.width() / r.height()) as f64).inverse();
        let x = ((p.x - r.center().x) / (r.width() / 2.0)) as f64;
        let y = ((r.center().y - p.y) / (r.height() / 2.0)) as f64;
        let unproject = |z: f64| {
            let v = inv * DVec4::new(x, y, z, 1.0);
            v.truncate() / v.w
        };
        let (a, b) = (unproject(0.0), unproject(1.0));
        (a + self.target, (b - a).normalize())
    }
    /// 화면의 한 점에서 가장 가까운 객체
    pub fn pick(&self, r: Rect, p: Pos2, prisms: &[Prism]) -> Option<u64> {
        self.pick_hit(r, p, prisms).map(|h| h.1)
    }

    /// 가장 가까운 객체와 그 거리
    pub fn pick_hit(&self, r: Rect, p: Pos2, prisms: &[Prism]) -> Option<(f64, u64)> {
        self.pick_prism(r, p, prisms).map(|(d, s)| (d, s.owner))
    }

    /// 가장 가까운 형상 조각과 그 거리
    pub fn pick_prism<'a>(&self, r: Rect, p: Pos2, prisms: &'a [Prism]) -> Option<(f64, &'a Prism)> {
        let (origin, dir) = self.ray(r, p);
        let mut best: Option<(f64, &Prism)> = None;
        for s in prisms {
            for (_, t) in s.triangles() {
                if let Some(d) = ray_triangle(origin, dir, t).filter(|d| best.is_none_or(|b| *d < b.0)) {
                    best = Some((d, s));
                }
            }
        }
        best
    }
}

/// 광선이 삼각형에 닿는 거리
pub fn ray_triangle(origin: DVec3, dir: DVec3, [a, b, c]: [DVec3; 3]) -> Option<f64> {
    let (e1, e2) = (b - a, c - a);
    let h = dir.cross(e2);
    let det = e1.dot(h);
    if det.abs() < 1e-9 {
        return None;
    }
    let q = origin - a;
    let u = q.dot(h) / det;
    let k = q.cross(e1);
    let v = dir.dot(k) / det;
    let t = e2.dot(k) / det;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 0.0).then_some(t)
}

// ---------------------------------------------------------------- GPU

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pos: [f32; 3],
    color: [f32; 3],
    pattern: f32,
}

const SHADER: &str = "
struct U { view_proj: mat4x4<f32>, gamma: vec4<f32>, lo: vec4<f32>, hi: vec4<f32> };
@group(0) @binding(0) var<uniform> u: U;
struct Out { @builtin(position) pos: vec4<f32>, @location(0) color: vec3<f32>, @location(1) world: vec3<f32>, @location(2) pattern: f32 };
@vertex fn vs(@location(0) pos: vec3<f32>, @location(1) color: vec3<f32>, @location(2) pattern: f32) -> Out {
    return Out(u.view_proj * vec4<f32>(pos, 1.0), color, pos, pattern);
}
fn hash(p: vec2<f32>) -> f32 { return fract(sin(dot(p, vec2<f32>(12.9898, 78.233))) * 43758.5453); }
// 줄눈 폭 w 안쪽이면 1
fn joint(x: f32, size: f32, w: f32) -> f32 { return step(fract(x / size) * size, w); }
// uv는 mm 단위의 면 좌표
fn surface(kind: i32, uv: vec2<f32>) -> f32 {
    if (kind == 1) {
        let row = floor(uv.y / 75.0);
        let x = uv.x + (row - 2.0 * floor(row / 2.0)) * 105.0;
        let mortar = max(joint(uv.y, 75.0, 10.0), joint(x, 210.0, 10.0));
        return mix(0.9 + 0.14 * hash(vec2<f32>(floor(x / 210.0), row)), 1.25, mortar);
    }
    if (kind == 2) {
        let mortar = max(joint(uv.x, 600.0, 8.0), joint(uv.y, 600.0, 8.0));
        return mix(0.96 + 0.08 * hash(floor(uv / 600.0)), 0.7, mortar);
    }
    if (kind == 3) {
        let row = floor(uv.y / 150.0);
        let x = uv.x + hash(vec2<f32>(row, 1.0)) * 1800.0;
        let seam = max(joint(uv.y, 150.0, 5.0), joint(x, 1800.0, 5.0));
        let grain = 0.05 * sin(uv.y * 0.21 + 2.0 * sin(x * 0.006 + row));
        return mix(0.9 + 0.18 * hash(vec2<f32>(floor(x / 1800.0), row)) + grain, 0.6, seam);
    }
    if (kind == 4) { return 0.93 + 0.14 * hash(floor(uv / 25.0)); }
    return 1.0;
}
@fragment fn fs(i: Out) -> @location(0) vec4<f32> {
    // 단면 상자 밖은 그리지 않는다.
    if (u.lo.w > 0.5 && (any(i.world < u.lo.xyz) || any(i.world > u.hi.xyz))) { discard; }
    // 면의 방향을 구해 벽은 (길이, 높이), 바닥은 (X, Y)로 무늬를 입힌다.
    let n = abs(normalize(cross(dpdx(i.world), dpdy(i.world))));
    // 화면 좌표는 카메라 중심 기준이므로 원래 위치로 되돌려야 무늬가 움직이지 않는다.
    let p = i.world + u.gamma.yzw;
    var uv = p.xy;
    if (n.z < 0.7) { uv = vec2<f32>(select(p.x, p.y, n.x > n.y), p.z); }
    // 멀리 있는 면은 무늬를 흐리게 해 물결무늬를 막는다.
    let pixel = max(length(dpdx(uv)), length(dpdy(uv)));
    let shade = mix(surface(i32(round(i.pattern)), uv), 1.0, smoothstep(10.0, 45.0, pixel));
    return vec4<f32>(pow(min(i.color * shade, vec3<f32>(1.0)), vec3<f32>(u.gamma.x)), 1.0);
}
";

struct Gpu {
    triangles: wgpu::RenderPipeline,
    lines: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    bind: wgpu::BindGroup,
    tri_buf: wgpu::Buffer,
    line_buf: wgpu::Buffer,
    tri_count: u32,
    line_count: u32,
    gamma: f32,
}

/// 일부 그래픽 환경에서 MSAA를 켜면 창이 표시되지 않아 사용하지 않는다.
pub const SAMPLES: u16 = 1;
const BUFFER_BYTES: u64 = 32 * 1024 * 1024;

pub fn init_gpu(state: &egui_wgpu::RenderState) {
    let device = &state.device;
    let shader = device
        .create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("giteul"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        }],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let make = |topology: wgpu::PrimitiveTopology, bias: i32| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32],
                })],
            },
            primitive: wgpu::PrimitiveState { topology, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                // 모서리 선이 면에 묻히지 않도록 면을 약간 뒤로 민다.
                bias: wgpu::DepthBiasState { constant: bias, slope_scale: if bias != 0 { 1.0 } else { 0.0 }, clamp: 0.0 },
            }),
            multisample: wgpu::MultisampleState { count: SAMPLES as u32, ..Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(state.target_format.into())],
            }),
            multiview_mask: None,
            cache: None,
        })
    };
    let buffer = |size: u64, usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    };
    let uniform = buffer(112, wgpu::BufferUsages::UNIFORM);
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &layout,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
    });
    let gpu = Gpu {
        triangles: make(wgpu::PrimitiveTopology::TriangleList, 2),
        lines: make(wgpu::PrimitiveTopology::LineList, 0),
        uniform,
        bind,
        tri_buf: buffer(BUFFER_BYTES, wgpu::BufferUsages::VERTEX),
        line_buf: buffer(BUFFER_BYTES, wgpu::BufferUsages::VERTEX),
        tri_count: 0,
        line_count: 0,
        gamma: if state.target_format.is_srgb() { 2.2 } else { 1.0 },
    };
    state.renderer.write().callback_resources.insert(gpu);
}

pub fn base_color(c: Category) -> [f32; 3] {
    match c {
        Category::Wall => [0.82, 0.80, 0.76],
        Category::Door => [0.62, 0.45, 0.28],
        Category::Window => [0.55, 0.74, 0.88],
        Category::Floor => [0.66, 0.66, 0.68],
        Category::Roof => [0.66, 0.36, 0.30],
        Category::Component => [0.72, 0.70, 0.66],
        Category::Pad => [0.58, 0.54, 0.48],
        Category::Column => [0.74, 0.74, 0.76],
        Category::Beam => [0.66, 0.68, 0.72],
        Category::Stair => [0.70, 0.66, 0.58],
        Category::Railing => [0.45, 0.46, 0.50],
        Category::Ceiling => [0.86, 0.86, 0.84],
    }
}

pub struct Scene {
    origin: [f32; 3],
    matrix: [f32; 16],
    clip: [f32; 8],
    triangles: Vec<Vertex>,
    lines: Vec<Vertex>,
}

/// 현재 모델을 GPU에 보낼 꼭짓점으로 바꾼다.
/// GPU 선은 1px이므로 두꺼운 선은 화면의 가로·세로 방향으로 조금씩 밀어 겹쳐 그린다. 1 미만은 1px이다.
fn thicken(lines: &mut Vec<Vertex>, ranges: &[(usize, usize, f32)], cam: &Camera3D, rect: Rect) {
    let pixel = cam.distance * 0.72 / rect.height().max(1.0) as f64;
    for &(from, to, weight) in ranges {
        let copies = ((weight - 1.0) * 2.0).round().max(0.0) as usize;
        for k in 1..=copies {
            let step = pixel * 0.7 * k.div_ceil(2) as f64 * if k % 2 == 0 { -1.0 } else { 1.0 };
            for axis in [cam.right(), cam.up()] {
                let shift = (axis * step).as_vec3();
                for i in from..to {
                    let mut v = lines[i];
                    v.pos = (glam::Vec3::from(v.pos) + shift).to_array();
                    lines.push(v);
                }
            }
        }
    }
}

/// 객체에 덧입히는 색 (간섭 검토, 공정 시뮬레이션). dim이면 나머지는 윤곽선만 그린다.
#[derive(Default)]
pub struct Paint {
    pub colors: std::collections::HashMap<u64, [f32; 3]>,
    pub dim: bool,
}

pub fn build_scene(
    project: &Project,
    cam: &Camera3D,
    rect: Rect,
    selection: &[u64],
    settings: &ViewSettings,
    hidden: &HashSet<u64>,
    line_colors: &std::collections::HashMap<u64, [f32; 3]>,
    line_weights: &std::collections::HashMap<u64, f32>,
    paint: Option<&Paint>,
    part: &[(u64, &str)],
) -> Scene {
    let style = settings.style;
    let m = cam.matrix((rect.width() / rect.height()) as f64);
    let mut clip = [0f32; 8];
    if let Some([lo, hi]) = settings.section_box {
        let (lo, hi) = (lo - cam.target, hi - cam.target);
        clip = [lo.x as f32, lo.y as f32, lo.z as f32, 1.0, hi.x as f32, hi.y as f32, hi.z as f32, 0.0];
    }
    let mut scene = Scene {
        origin: cam.target.to_array().map(|v| v as f32),
        matrix: m.to_cols_array().map(|v| v as f32),
        clip,
        triangles: vec![],
        lines: vec![],
    };
    let light = DVec3::new(-0.4, -0.65, 0.65).normalize();
    let rel = |p: DVec3, color| {
        let q = p - cam.target;
        Vertex { pos: [q.x as f32, q.y as f32, q.z as f32], color, pattern: 0.0 }
    };
    // 유형에 지정한 색
    let painted: std::collections::HashMap<u64, [f32; 3]> = project
        .elements
        .iter()
        .filter_map(|e| project.ty(e.type_id).and_then(|t| t.color).map(|c| (e.id, c.map(|v| v as f32 / 255.0))))
        .collect();
    let patterns: std::collections::HashMap<u64, f32> =
        project.elements.iter().filter_map(|e| project.ty(e.type_id).filter(|t| t.pattern > 0).map(|t| (e.id, t.pattern as f32))).collect();
    // 선과 면의 색
    let ink = if style == Style::Wireframe { [0.80, 0.80, 0.83] } else { [0.08, 0.08, 0.09] };
    let prisms: Vec<Prism> = project.view_prisms().into_iter().filter(|s| !hidden.contains(&s.owner)).collect();
    if settings.shadows && style != Style::Wireframe && project.terrain.is_none() && !(cam.ortho && cam.pitch == 0.0) {
        shadows(&mut scene, &prisms, settings, &rel);
    }
    // IFC 링크
    let dim = paint.is_some_and(|f| f.dim);
    let painted_link = |id: u64| paint.and_then(|f| f.colors.get(&id).copied());
    for u in &project.underlays {
        // 객체가 있는 링크는 객체별로, 예전 링크는 통째로 그린다.
        let parts: Vec<(u64, &[[DVec3; 3]])> = if u.objects.is_empty() {
            vec![(u.id, u.mesh.as_slice())]
        } else {
            u.objects.iter().filter(|o| !o.hidden).map(|o| (o.id, u.triangles(o))).collect()
        };
        for (id, mesh) in parts.into_iter().filter(|p| !hidden.contains(&p.0) && !hidden.contains(&u.id)) {
            let selected = id != u.id && selection.contains(&id);
            let marked = painted_link(id).or_else(|| painted_link(u.id)).or_else(|| selected.then_some([0.31, 0.65, 1.0]));
            if dim && marked.is_none() {
                continue;
            }
            for t in mesh {
                let normal = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
                let base = marked.unwrap_or([0.62f32, 0.66, 0.72]);
                let color = match style {
                    Style::Wireframe if marked.is_none() => continue,
                    Style::HiddenLine if marked.is_none() => [1.0; 3],
                    Style::Consistent => base,
                    Style::Shaded | Style::Wireframe | Style::HiddenLine => {
                        base.map(|c| c * (0.62 + 0.38 * normal.dot(light).abs()) as f32)
                    }
                };
                scene.triangles.extend(t.map(|p| rel(p, color)));
            }
            for edge in crate::ifc_import::feature_edges(mesh) {
                scene.lines.extend(edge.map(|p| rel(p, ink)));
            }
        }
    }
    // 천장 그리드는 천장 아랫면에 선으로 그린다.
    for e in &project.elements {
        let crate::model::Kind::Floor { points, .. } = &e.kind else { continue };
        let Some(t) = project.ty(e.type_id).filter(|t| t.category == Category::Ceiling) else { continue };
        let Some(below) = prisms.iter().find(|s| s.owner == e.id) else { continue };
        for line in project.grid_lines(points, t.grid) {
            scene.lines.extend(line.map(|p| rel(DVec3::new(p.x, p.y, below.z0 + below.lift(p) - 2.0), ink)));
        }
    }
    let mut thick: Vec<(usize, usize, f32)> = Vec::new();
    for s in &prisms {
        let first_line = scene.lines.len();
        // 하위 구성요소를 고르면 그 형상만 강조한다.
        let selected = if part.iter().any(|p| p.0 == s.owner) {
            s.nest.as_deref().is_some_and(|n| part.iter().any(|p| p.0 == s.owner && crate::nested::under(n, p.1)))
        } else {
            selection.contains(&s.owner)
        };
        let marked = paint.and_then(|f| f.colors.get(&s.owner).copied());
        let phased = settings.phase.tint(project.phase_of(s.owner)).map(|c| c.map(|v| f32::from(v) / 255.0));
        let base = if let Some(color) = marked {
            color
        } else if selected {
            [0.31, 0.65, 1.0]
        } else if let Some(color) = phased {
            color
        } else {
            s.material.map_or_else(|| painted.get(&s.owner).copied().unwrap_or(base_color(s.category)), |m| m.color())
        };
        for (normals, tri) in s.triangles() {
            for (normal, p) in normals.into_iter().zip(tri) {
                let color = match style {
                    _ if dim && marked.is_none() => continue,
                    Style::Wireframe if marked.is_none() => continue,
                    Style::HiddenLine if marked.is_none() => {
                        if selected {
                            [0.75, 0.86, 1.0]
                        } else {
                            [1.0; 3]
                        }
                    }
                    Style::Consistent => base,
                    Style::Shaded | Style::Wireframe | Style::HiddenLine => {
                        let k = (0.62 + 0.38 * normal.dot(light).max(0.0) + 0.08 * normal.z.max(0.0)) as f32;
                        base.map(|c| (c * k).min(1.0))
                    }
                };
                let mut vertex = rel(p, color);
                if !selected && marked.is_none() && s.material.is_none() && style != Style::HiddenLine {
                    vertex.pattern = patterns.get(&s.owner).copied().unwrap_or(0.0);
                }
                scene.triangles.push(vertex);
            }
        }
        let edge = if selected {
            if style == Style::HiddenLine { [0.04, 0.36, 0.85] } else { [0.75, 0.9, 1.0] }
        } else {
            line_colors.get(&s.owner).copied().unwrap_or(ink)
        };
        // 벽은 구멍 때문에 조각으로 나뉘어 있으므로 외곽선을 따로 그린다.
        let cut_floor = project.holes.iter().any(|h| h.floor == s.owner);
        let n = if s.category == Category::Wall || cut_floor { 0 } else { s.poly.len() };
        let top = s.top_poly();
        for i in 0..n {
            let j = (i + 1) % n;
            let at = |p: DVec2, z: f64| rel(DVec3::new(p.x, p.y, z + s.lift(p)), edge);
            if s.rings[0] && s.draws_edge(i) {
                scene.lines.extend([at(s.poly[i], s.z0), at(s.poly[j], s.z0)]);
            }
            if s.rings[1] && s.draws_edge(i) {
                scene.lines.extend([at(top[i], s.z1), at(top[j], s.z1)]);
            }
            if s.draws_post(i) {
                scene.lines.extend([at(s.poly[i], s.z0), at(top[i], s.z1)]);
            }
        }
        if let Some(w) = line_weights.get(&s.owner) {
            thick.push((first_line, scene.lines.len(), *w));
        }
    }
    // 개구부가 있는 바닥은 조각 이음선 대신 경계와 개구부만 긋는다.
    for e in &project.elements {
        let crate::model::Kind::Floor { level, offset, points } = &e.kind else { continue };
        if hidden.contains(&e.id) || project.holes_of(e.id).next().is_none() {
            continue;
        }
        let Some(t) = project.ty(e.type_id) else { continue };
        let top = project.elevation(*level) + offset;
        let edge = if selection.contains(&e.id) { [0.31, 0.65, 1.0] } else { line_colors.get(&e.id).copied().unwrap_or(ink) };
        let rings = std::iter::once(points.clone())
            .chain(project.holes_of(e.id).map(|h| vec![h.min, DVec2::new(h.max.x, h.min.y), h.max, DVec2::new(h.min.x, h.max.y)]));
        for ring in rings {
            for i in 0..ring.len() {
                let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
                for z in [top - t.thickness, top] {
                    scene.lines.extend([rel(a.extend(z), edge), rel(b.extend(z), edge)]);
                }
                scene.lines.extend([rel(a.extend(top - t.thickness), edge), rel(a.extend(top), edge)]);
            }
        }
    }
    for e in &project.elements {
        if hidden.contains(&e.id) {
            continue;
        }
        let (Some(w), Some((z0, z1))) = (project.wall_shape(e.id), project.wall_z(e.id)) else { continue };
        let edge = if selection.contains(&e.id) {
            if style == Style::HiddenLine { [0.04, 0.36, 0.85] } else { [0.75, 0.9, 1.0] }
        } else {
            line_colors.get(&e.id).copied().unwrap_or(ink)
        };
        let first_line = scene.lines.len();
        let at = |p: DVec2, z: f64| rel(DVec3::new(p.x, p.y, z), edge);
        for z in [z0, z1] {
            let runs = project.wall_runs(e.id, &w, z);
            if runs.len() == 1 {
                let f = w.footprint();
                for i in 0..f.len() {
                    scene.lines.extend([at(f[i], z), at(f[(i + 1) % f.len()], z)]);
                }
                continue;
            }
            // 관통 부분에는 선을 긋지 않는다.
            for (i, run) in runs.iter().enumerate() {
                for side in 0..2 {
                    scene.lines.extend(run.windows(2).flat_map(|p| [at(p[0][side], z), at(p[1][side], z)]));
                }
                let ends = [(i == 0).then(|| run[0]), (i + 1 == runs.len()).then(|| run[run.len() - 1])];
                scene.lines.extend(ends.into_iter().flatten().flat_map(|[l, r]| [at(l, z), at(r, z)]));
            }
        }
        for c in w.start.into_iter().chain(w.end) {
            scene.lines.extend([at(c, z0), at(c, z1)]);
        }
        for (from, to, low, high, opening) in project.openings(e.id) {
            if hidden.contains(&opening) {
                continue;
            }
            let mut stations = vec![from];
            stations.extend(w.curve.stations().into_iter().filter(|s| *s > from && *s < to));
            stations.push(to);
            for side in 0..2 {
                for pair in stations.windows(2) {
                    let (p, q) = (w.cross_section(pair[0])[side], w.cross_section(pair[1])[side]);
                    scene.lines.extend([at(p, low), at(q, low), at(p, high), at(q, high)]);
                }
                for s in [from, to] {
                    let p = w.cross_section(s)[side];
                    scene.lines.extend([at(p, low), at(p, high)]);
                }
            }
            for s in [from, to] {
                let [l, r] = w.cross_section(s);
                scene.lines.extend([at(l, low), at(r, low), at(l, high), at(r, high)]);
            }
        }
        if let Some(weight) = line_weights.get(&e.id) {
            thick.push((first_line, scene.lines.len(), *weight));
        }
    }
    thicken(&mut scene.lines, &thick, cam, rect);
    // 지형 (입면에서는 건물을 가리므로 그리지 않는다)
    let elevation_view = cam.ortho && cam.pitch == 0.0;
    if let Some(ground) = project.ground().filter(|_| !elevation_view) {
        // 카메라에서 먼 청크는 간격을 넓힌다.
        let eye = cam.eye();
        let mut steps = [[1usize; CHUNKS]; CHUNKS];
        for (cy, row) in steps.iter_mut().enumerate() {
            for (cx, step) in row.iter_mut().enumerate() {
                let center = terrain::position(cx * CHUNK + CHUNK / 2, cy * CHUNK + CHUNK / 2);
                let distance = eye.distance(center.extend(0.0));
                *step = if distance < 80_000.0 {
                    1
                } else if distance < 160_000.0 {
                    2
                } else {
                    4
                };
            }
        }
        let range = project.terrain.as_ref().map_or(1.0, |t| t.amplitude.max(1000.0));
        for cy in 0..CHUNKS {
            for cx in 0..CHUNKS {
                let near = |x: usize, y: usize| steps[y.min(CHUNKS - 1)][x.min(CHUNKS - 1)];
                let neighbors = [near(cx.saturating_sub(1), cy), near(cx + 1, cy), near(cx, cy.saturating_sub(1)), near(cx, cy + 1)];
                if project.terrain.as_ref().is_some_and(|t| t.hidden.contains(&(cy * CHUNKS + cx))) {
                    continue;
                }
                for tri in terrain::chunk_triangles(&ground, cx, cy, steps[cy][cx], neighbors) {
                    if style == Style::Wireframe {
                        for k in 0..3 {
                            scene.lines.extend([rel(tri[k], [0.25, 0.4, 0.25]), rel(tri[(k + 1) % 3], [0.25, 0.4, 0.25])]);
                        }
                    }
                    for p in tri {
                        let n = terrain::normal(&ground, p);
                        // 낮은 곳은 녹색, 높은 곳은 갈색
                        let t = ((p.z / range + 1.0) / 2.0).clamp(0.0, 1.0) as f32;
                        let base = [0.27 + 0.30 * t, 0.42 + 0.06 * t, 0.24 + 0.08 * t];
                        let k = (0.45 + 0.65 * n.dot(light).max(0.0)) as f32;
                        match style {
                            Style::Wireframe => {}
                            Style::HiddenLine => scene.triangles.push(rel(p, [1.0; 3])),
                            Style::Consistent => scene.triangles.push(rel(p, base)),
                            Style::Shaded => scene.triangles.push(rel(p, base.map(|c| (c * k).min(1.0)))),
                        }
                    }
                }
            }
        }
    }
    // 해수면. 물 아래 지형을 가린다.
    if let Some(t) = project.terrain.as_ref().filter(|_| !elevation_view) {
        if let Some(sea) = t.sea {
            let water = [0.16, 0.36, 0.58];
            for cy in 0..CHUNKS {
                for cx in (0..CHUNKS).filter(|cx| !t.hidden.contains(&(cy * CHUNKS + cx))) {
                    let corner = |x: usize, y: usize| terrain::position(x * CHUNK, y * CHUNK).extend(sea);
                    let [a, b, c, d] = [corner(cx, cy), corner(cx + 1, cy), corner(cx + 1, cy + 1), corner(cx, cy + 1)];
                    if style == Style::Wireframe {
                        for (from, to) in [(a, b), (b, c), (c, d), (d, a)] {
                            scene.lines.extend([rel(from, water), rel(to, water)]);
                        }
                    } else {
                        let color = if style == Style::HiddenLine { [1.0; 3] } else { water };
                        scene.triangles.extend([a, b, c, a, c, d].map(|p| rel(p, color)));
                    }
                }
            }
        }
    }
    // 레벨 1 높이의 바닥 격자
    let ground = [0.30, 0.32, 0.35];
    let z = project.levels.first().map_or(0.0, |l| l.elevation) - 1.0;
    if !cam.ortho && project.terrain.is_none() {
        for i in -20..=20 {
            let d = i as f64 * 1000.0;
            scene.lines.extend(
                [DVec3::new(d, -20000.0, z), DVec3::new(d, 20000.0, z), DVec3::new(-20000.0, d, z), DVec3::new(20000.0, d, z)]
                    .map(|p| rel(p, ground)),
            );
        }
    }
    scene
}

/// 가장 낮은 높이의 평평한 지면과 그 위에 드리운 그림자
fn shadows(scene: &mut Scene, prisms: &[Prism], settings: &ViewSettings, rel: &impl Fn(DVec3, [f32; 3]) -> Vertex) {
    let Some(z) = prisms.iter().map(|s| s.z0).min_by(f64::total_cmp) else { return };
    let (azimuth, altitude) = (settings.azimuth.to_radians(), settings.altitude.clamp(5.0, 89.0).to_radians());
    let sun = DVec3::new(azimuth.sin() * altitude.cos(), azimuth.cos() * altitude.cos(), altitude.sin());
    let (ground, shade) = ([0.62, 0.62, 0.64], [0.33, 0.33, 0.36]);
    let size = 40_000.0;
    let corner = |x: f64, y: f64| rel(DVec3::new(x * size, y * size, z - 6.0), ground);
    scene.triangles.extend([
        corner(-1.0, -1.0),
        corner(1.0, -1.0),
        corner(1.0, 1.0),
        corner(-1.0, -1.0),
        corner(1.0, 1.0),
        corner(-1.0, 1.0),
    ]);
    for s in prisms {
        for (_, triangle) in s.triangles() {
            scene.triangles.extend(triangle.map(|p| rel((p - sun * ((p.z - z) / sun.z)).truncate().extend(z - 3.0), shade)));
        }
    }
}

impl egui_wgpu::CallbackTrait for Scene {
    fn prepare(
        &self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &egui_wgpu::ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(gpu) = resources.get_mut::<Gpu>() {
            let max = (BUFFER_BYTES as usize / std::mem::size_of::<Vertex>()) / 6 * 6;
            let tris = &self.triangles[..self.triangles.len().min(max)];
            let lines = &self.lines[..self.lines.len().min(max)];
            let mut uniform = [0f32; 20];
            uniform[..16].copy_from_slice(&self.matrix);
            uniform[16] = gpu.gamma;
            uniform[17..20].copy_from_slice(&self.origin);
            let mut all = [0f32; 28];
            all[..20].copy_from_slice(&uniform);
            all[20..].copy_from_slice(&self.clip);
            queue.write_buffer(&gpu.uniform, 0, bytemuck::cast_slice(&all));
            queue.write_buffer(&gpu.tri_buf, 0, bytemuck::cast_slice(tris));
            queue.write_buffer(&gpu.line_buf, 0, bytemuck::cast_slice(lines));
            gpu.tri_count = tris.len() as u32;
            gpu.line_count = lines.len() as u32;
        }
        vec![]
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &egui_wgpu::CallbackResources) {
        let Some(gpu) = resources.get::<Gpu>() else { return };
        pass.set_bind_group(0, &gpu.bind, &[]);
        pass.set_pipeline(&gpu.triangles);
        pass.set_vertex_buffer(0, gpu.tri_buf.slice(..));
        pass.draw(0..gpu.tri_count, 0..1);
        pass.set_pipeline(&gpu.lines);
        pass.set_vertex_buffer(0, gpu.line_buf.slice(..));
        pass.draw(0..gpu.line_count, 0..1);
    }
}

#[cfg(test)]
mod camera_tests {
    use super::*;

    #[test]
    fn zoom_keeps_point_under_cursor() {
        let r = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        for ortho in [false, true] {
            let mut cam = Camera3D { ortho, ..Camera3D::new() };
            let pointer = Pos2::new(600.0, 200.0);
            let (origin, dir) = cam.ray(r, pointer);
            let forward = (cam.target - cam.eye()).normalize();
            let point = origin + dir * ((cam.target - origin).dot(forward) / dir.dot(forward));
            cam.zoom_at(r, pointer, 2.0);
            assert!(cam.project(r, point).unwrap().distance(pointer) < 1.0);
        }
    }
}
