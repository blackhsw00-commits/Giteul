//! 데이터 구조와 형상 계산. 화면과 분리되어 있어 GitHub에서 자동 테스트한다.
//! 길이 단위는 mm, 높이 축은 Z.

use crate::family::{Family, FamilyCategory, Material};
use glam::{DVec2, DVec3};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const FORMAT_VERSION: u32 = 1;
const JOIN_TOL: f64 = 1.0;
const UNDO_LIMIT: usize = 200;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category { Wall, Door, Window, Floor, Roof, Component }

impl Category {
    pub const ALL: [Category; 6] = [Category::Wall, Category::Door, Category::Window, Category::Floor, Category::Roof, Category::Component];
    pub fn label(self) -> &'static str {
        match self { Self::Wall => "벽", Self::Door => "문", Self::Window => "창", Self::Floor => "바닥", Self::Roof => "지붕", Self::Component => "가구·일반" }
    }
}

/// 유형. 벽·바닥·지붕은 thickness, 문·창은 width/height/sill(새로 넣을 때 기본값)을 사용한다.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct FamilyType {
    pub id: u64,
    pub category: Category,
    pub family: String,
    pub name: String,
    pub thickness: f64,
    pub width: f64,
    pub height: f64,
    pub sill: f64,
    /// 로드한 패밀리의 id. 0이면 내장 유형.
    #[serde(default)]
    pub source: u64,
}

/// 프로젝트 안에 저장되는 로드한 패밀리의 사본
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct LoadedFamily { pub id: u64, pub family: Family }

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Level { pub id: u64, pub name: String, pub elevation: f64 }

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Grid { pub id: u64, pub name: String, pub a: DVec2, pub b: DVec2 }

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocationLine { Center, Exterior, Interior }

impl LocationLine {
    pub const ALL: [LocationLine; 3] = [LocationLine::Center, LocationLine::Exterior, LocationLine::Interior];
    pub fn label(self) -> &'static str {
        match self { Self::Center => "벽 중심선", Self::Exterior => "마감면: 외부", Self::Interior => "마감면: 내부" }
    }
    /// 위치선에서 벽 중심선까지의 거리 (그리는 방향의 왼쪽이 +, 왼쪽이 외부).
    fn center_shift(self, thickness: f64) -> f64 {
        match self { Self::Center => 0.0, Self::Exterior => -thickness / 2.0, Self::Interior => thickness / 2.0 }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum WallTop { Unconnected(f64), Level { level: u64, offset: f64 } }

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum Kind {
    Wall { a: DVec2, b: DVec2, location: LocationLine, base: u64, base_offset: f64, top: WallTop },
    /// 문·창. along은 호스트 벽 시작점에서 개구부 중심까지의 거리.
    Opening { host: u64, along: f64, sill: f64, flip: bool, hand: bool },
    Floor { level: u64, offset: f64, points: Vec<DVec2> },
    Roof { level: u64, offset: f64, points: Vec<DVec2> },
    /// 가구 등 배치 구성요소. angle은 라디안.
    Component { level: u64, offset: f64, position: DVec2, angle: f64 },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Element { pub id: u64, pub type_id: u64, pub kind: Kind }

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Project {
    pub format: String,
    pub format_version: u32,
    pub name: String,
    pub next_id: u64,
    pub levels: Vec<Level>,
    pub types: Vec<FamilyType>,
    pub grids: Vec<Grid>,
    pub elements: Vec<Element>,
    #[serde(default)]
    pub families: Vec<LoadedFamily>,
}

/// 위·아래 높이가 있는 볼록 다각형 기둥. 모든 3D 형상은 이것으로 만든다.
#[derive(Debug, Clone)]
pub struct Prism { pub owner: u64, pub category: Category, pub poly: Vec<DVec2>, pub z0: f64, pub z1: f64, pub material: Option<Material> }

impl Prism {
    pub fn volume(&self) -> f64 { polygon_area(&self.poly).abs() * (self.z1 - self.z0) }
    /// 삼각형 목록 (꼭짓점 3개씩, 바깥을 향한 법선).
    pub fn triangles(&self) -> Vec<(DVec3, [DVec3; 3])> {
        let mut out = Vec::new();
        let ccw = polygon_area(&self.poly) > 0.0;
        let at = |p: DVec2, z: f64| DVec3::new(p.x, p.y, z);
        for t in triangulate(&self.poly) {
            out.push((DVec3::Z, [at(t[0], self.z1), at(t[1], self.z1), at(t[2], self.z1)]));
            out.push((DVec3::NEG_Z, [at(t[0], self.z0), at(t[2], self.z0), at(t[1], self.z0)]));
        }
        let n = self.poly.len();
        for i in 0..n {
            let (p, q) = (self.poly[i], self.poly[(i + 1) % n]);
            let d = (q - p).normalize_or_zero();
            let side = if ccw { DVec2::new(d.y, -d.x) } else { DVec2::new(-d.y, d.x) };
            let normal = DVec3::new(side.x, side.y, 0.0);
            out.push((normal, [at(p, self.z0), at(q, self.z0), at(q, self.z1)]));
            out.push((normal, [at(p, self.z0), at(q, self.z1), at(p, self.z1)]));
        }
        out
    }
}

pub fn polygon_area(p: &[DVec2]) -> f64 {
    (0..p.len()).map(|i| p[i].perp_dot(p[(i + 1) % p.len()])).sum::<f64>() / 2.0
}

pub fn point_in_polygon(pt: DVec2, p: &[DVec2]) -> bool {
    let mut inside = false;
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        if (a.y > pt.y) != (b.y > pt.y) && pt.x < a.x + (pt.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            inside = !inside;
        }
    }
    inside
}

pub fn segment_distance(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let d = b - a;
    let t = if d.length_squared() > 0.0 { ((p - a).dot(d) / d.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
    p.distance(a + d * t)
}

fn segments_cross(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
    let o = |p: DVec2, q: DVec2, r: DVec2| (q - p).perp_dot(r - p);
    o(a, b, c) * o(a, b, d) < 0.0 && o(c, d, a) * o(c, d, b) < 0.0
}

/// 스케치 경계선이 바닥·지붕을 만들 수 있는 모양인지 확인한다.
pub fn validate_boundary(p: &[DVec2]) -> Result<(), String> {
    if p.len() < 3 { return Err("경계선은 점이 3개 이상이어야 합니다".into()); }
    if polygon_area(p).abs() < 10_000.0 { return Err("면적이 너무 작습니다".into()); }
    let n = p.len();
    for i in 0..n {
        for j in i + 1..n {
            if segments_cross(p[i], p[(i + 1) % n], p[j], p[(j + 1) % n]) { return Err("경계선이 서로 교차합니다".into()); }
        }
    }
    Ok(())
}

/// 귀 자르기 방식의 삼각 분할 (단순 다각형).
pub fn triangulate(poly: &[DVec2]) -> Vec<[DVec2; 3]> {
    let mut v = poly.to_vec();
    if polygon_area(&v) < 0.0 { v.reverse(); }
    let mut out = Vec::new();
    while v.len() > 3 {
        let n = v.len();
        let ear = (0..n).find(|&i| {
            let (a, b, c) = (v[(i + n - 1) % n], v[i], v[(i + 1) % n]);
            (b - a).perp_dot(c - b) > 0.0
                && !v.iter().any(|&p| p != a && p != b && p != c
                    && (b - a).perp_dot(p - a) >= 0.0 && (c - b).perp_dot(p - b) >= 0.0 && (a - c).perp_dot(p - c) >= 0.0)
        });
        let Some(i) = ear else {
            // 일직선 점이 남은 경우 하나를 제거하고 계속한다.
            v.remove(0);
            continue;
        };
        out.push([v[(i + n - 1) % n], v[i], v[(i + 1) % n]]);
        v.remove(i);
    }
    if v.len() == 3 { out.push([v[0], v[1], v[2]]); }
    out
}

fn line_intersection(p: DVec2, r: DVec2, q: DVec2, s: DVec2) -> Option<DVec2> {
    let den = r.perp_dot(s);
    if den.abs() < 1e-6 * r.length() * s.length() { return None; }
    Some(p + r * ((q - p).perp_dot(s) / den))
}

/// 결합까지 반영한 벽의 평면 형상.
#[derive(Debug, Clone, Copy)]
pub struct WallShape {
    pub a: DVec2,
    pub dir: DVec2,
    pub length: f64,
    pub half: f64,
    /// [왼쪽, 오른쪽] 끝점
    pub start: [DVec2; 2],
    pub end: [DVec2; 2],
}

impl WallShape {
    pub fn normal(&self) -> DVec2 { self.dir.perp() }
    pub fn footprint(&self) -> Vec<DVec2> { vec![self.start[1], self.end[1], self.end[0], self.start[0]] }
    /// 시작점에서 s만큼 떨어진 위치의 [왼쪽, 오른쪽]
    fn cross_section(&self, s: f64) -> [DVec2; 2] {
        let c = self.a + self.dir * s;
        [c + self.normal() * self.half, c - self.normal() * self.half]
    }
}

impl Project {
    pub fn new() -> Self {
        let mut p = Project {
            format: "giteul-project".into(), format_version: FORMAT_VERSION, name: "새 프로젝트".into(),
            next_id: 1, levels: vec![], types: vec![], grids: vec![], elements: vec![], families: vec![],
        };
        p.add_level("1층", 0.0);
        p.add_level("2층", 3000.0);
        use Category::*;
        for (cat, family, name, t, w, h, s) in [
            (Wall, "기본 벽", "일반 200mm", 200.0, 0.0, 0.0, 0.0),
            (Wall, "기본 벽", "일반 100mm", 100.0, 0.0, 0.0, 0.0),
            (Wall, "기본 벽", "외벽 300mm", 300.0, 0.0, 0.0, 0.0),
            (Door, "외여닫이문", "900 x 2100", 0.0, 900.0, 2100.0, 0.0),
            (Door, "외여닫이문", "800 x 2100", 0.0, 800.0, 2100.0, 0.0),
            (Window, "고정창", "1200 x 1200", 0.0, 1200.0, 1200.0, 900.0),
            (Window, "고정창", "600 x 600", 0.0, 600.0, 600.0, 1500.0),
            (Floor, "바닥", "일반 150mm", 150.0, 0.0, 0.0, 0.0),
            (Roof, "기본 지붕", "평지붕 250mm", 250.0, 0.0, 0.0, 0.0),
        ] {
            let id = p.take_id();
            p.types.push(FamilyType { id, category: cat, family: family.into(), name: name.into(), thickness: t, width: w, height: h, sill: s, source: 0 });
        }
        p
    }

    pub fn take_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn add_level(&mut self, name: &str, elevation: f64) -> u64 {
        let id = self.take_id();
        self.levels.push(Level { id, name: name.into(), elevation });
        self.levels.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
        id
    }

    pub fn add_grid(&mut self, a: DVec2, b: DVec2) -> u64 {
        let id = self.take_id();
        let mut n = self.grids.len() + 1;
        while self.grids.iter().any(|g| g.name == n.to_string()) { n += 1; }
        self.grids.push(Grid { id, name: n.to_string(), a, b });
        id
    }

    pub fn add(&mut self, type_id: u64, kind: Kind) -> u64 {
        let id = self.take_id();
        self.elements.push(Element { id, type_id, kind });
        id
    }

    pub fn level(&self, id: u64) -> Option<&Level> { self.levels.iter().find(|l| l.id == id) }
    pub fn ty(&self, id: u64) -> Option<&FamilyType> { self.types.iter().find(|t| t.id == id) }
    pub fn element(&self, id: u64) -> Option<&Element> { self.elements.iter().find(|e| e.id == id) }
    pub fn element_mut(&mut self, id: u64) -> Option<&mut Element> { self.elements.iter_mut().find(|e| e.id == id) }
    pub fn types_of(&self, c: Category) -> impl Iterator<Item = &FamilyType> { self.types.iter().filter(move |t| t.category == c) }
    pub fn category_of(&self, e: &Element) -> Category { self.ty(e.type_id).map_or(Category::Wall, |t| t.category) }

    fn elevation(&self, level: u64) -> f64 { self.level(level).map_or(0.0, |l| l.elevation) }

    pub fn wall_z(&self, id: u64) -> Option<(f64, f64)> {
        let Kind::Wall { base, base_offset, top, .. } = self.element(id)?.kind else { return None };
        let z0 = self.elevation(base) + base_offset;
        let z1 = match top {
            WallTop::Unconnected(h) => z0 + h,
            WallTop::Level { level, offset } => self.elevation(level) + offset,
        };
        Some((z0, z1.max(z0 + 1.0)))
    }

    /// 결합 전의 중심선과 반두께
    fn centerline(&self, e: &Element) -> Option<(DVec2, DVec2, f64)> {
        let Kind::Wall { a, b, location, .. } = e.kind else { return None };
        let t = self.ty(e.type_id)?.thickness;
        let shift = (b - a).normalize_or_zero().perp() * location.center_shift(t);
        Some((a + shift, b + shift, t / 2.0))
    }

    /// 벽 끝 결합: 끝점이 하나의 벽과 만나면 모서리를 비스듬히 맞추고(L),
    /// 다른 벽의 중간에 닿으면 그 벽의 면까지 맞춘다(T).
    pub fn wall_shape(&self, id: u64) -> Option<WallShape> {
        let e = self.element(id)?;
        let Kind::Wall { a: la, b: lb, base, .. } = e.kind else { return None };
        let (a, b, half) = self.centerline(e)?;
        let length = a.distance(b);
        if length < 1.0 { return None; }
        let dir = (b - a) / length;
        let n = dir.perp();
        let mut shape = WallShape { a, dir, length, half, start: [a + n * half, a - n * half], end: [b + n * half, b - n * half] };

        for (is_end, joint) in [(false, la), (true, lb)] {
            // 이 끝에서 벽이 뻗어 나가는 방향
            let out = if is_end { -dir } else { dir };
            let endpoint = if is_end { b } else { a };
            let corner = |side: f64| endpoint + out.perp() * half * side;
            let mut meets = Vec::new();
            let mut tee = None;
            for o in &self.elements {
                let Kind::Wall { a: oa, b: ob, base: obase, .. } = o.kind else { continue };
                if o.id == id || obase != base { continue; }
                if oa.distance(joint) < JOIN_TOL { meets.push((o, true)); }
                else if ob.distance(joint) < JOIN_TOL { meets.push((o, false)); }
                else if segment_distance(joint, oa, ob) < JOIN_TOL { tee = Some(o); }
            }
            // result[0] = out 기준 왼쪽, result[1] = 오른쪽
            let mut result = None;
            if meets.len() == 1 {
                let (o, at_start) = meets[0];
                if let Some((oa, ob, ohalf)) = self.centerline(o) {
                    let odir = if at_start { (ob - oa).normalize_or_zero() } else { (oa - ob).normalize_or_zero() };
                    let oend = if at_start { oa } else { ob };
                    let ocorner = |side: f64| oend + odir.perp() * ohalf * side;
                    // 내 왼쪽 면은 상대의 오른쪽 면과, 오른쪽 면은 상대의 왼쪽 면과 만난다.
                    let l = line_intersection(corner(1.0), out, ocorner(-1.0), odir);
                    let r = line_intersection(corner(-1.0), out, ocorner(1.0), odir);
                    if let (Some(l), Some(r)) = (l, r) {
                        let limit = 6.0 * half.max(ohalf);
                        if l.distance(endpoint) < limit && r.distance(endpoint) < limit { result = Some([l, r]); }
                    }
                }
            } else if meets.is_empty() {
                if let Some(o) = tee {
                    if let Some((oa, ob, ohalf)) = self.centerline(o) {
                        let odir = (ob - oa).normalize_or_zero();
                        let mut on = odir.perp();
                        if on.dot(out) < 0.0 { on = -on; }
                        let face = oa + on * ohalf;
                        let l = line_intersection(corner(1.0), out, face, odir);
                        let r = line_intersection(corner(-1.0), out, face, odir);
                        if let (Some(l), Some(r)) = (l, r) { result = Some([l, r]); }
                    }
                }
            }
            if let Some([l, r]) = result {
                if is_end { shape.end = [r, l]; } else { shape.start = [l, r]; }
            }
        }
        Some(shape)
    }

    /// 벽에 있는 개구부 (시작, 끝, 아래 높이, 위 높이, 객체 id). 거리는 벽 시작점 기준, 높이는 절대값.
    pub fn openings(&self, wall: u64) -> Vec<(f64, f64, f64, f64, u64)> {
        let Some((z0, z1)) = self.wall_z(wall) else { return vec![] };
        let mut list: Vec<_> = self.elements.iter().filter_map(|e| {
            let Kind::Opening { host, along, sill, .. } = e.kind else { return None };
            if host != wall { return None; }
            let t = self.ty(e.type_id)?;
            let low = (z0 + sill).clamp(z0, z1);
            let high = (z0 + sill + t.height).clamp(z0, z1);
            Some((along - t.width / 2.0, along + t.width / 2.0, low, high, e.id))
        }).collect();
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
        list
    }

    /// 벽에 폭 width의 개구부를 넣을 수 있는 위치로 보정한다. 자리가 없으면 None.
    pub fn fit_opening(&self, wall: u64, along: f64, width: f64, ignore: u64) -> Option<f64> {
        let s = self.wall_shape(wall)?;
        if s.length < width { return None; }
        let along = along.clamp(width / 2.0, s.length - width / 2.0);
        let overlaps = self.openings(wall).iter().any(|o| o.4 != ignore && along - width / 2.0 < o.1 - 0.5 && along + width / 2.0 > o.0 + 0.5);
        (!overlaps).then_some(along)
    }

    /// 화면에 그릴 모든 3D 형상
    pub fn prisms(&self) -> Vec<Prism> {
        let mut out = Vec::new();
        for e in &self.elements {
            let category = self.category_of(e);
            let Some(t) = self.ty(e.type_id) else { continue };
            match &e.kind {
                Kind::Wall { .. } => {
                    let (Some(s), Some((z0, z1))) = (self.wall_shape(e.id), self.wall_z(e.id)) else { continue };
                    let mut push = |from: [DVec2; 2], to: [DVec2; 2], lo: f64, hi: f64| {
                        if hi - lo > 0.5 { out.push(Prism { owner: e.id, category, poly: vec![from[1], to[1], to[0], from[0]], z0: lo, z1: hi, material: None }); }
                    };
                    let mut prev = s.start;
                    let mut prev_s = 0.0;
                    for (from, to, low, high, _) in self.openings(e.id) {
                        let (left, right) = (s.cross_section(from), s.cross_section(to));
                        if from - prev_s > 0.5 { push(prev, left, z0, z1); }
                        push(left, right, z0, low);
                        push(left, right, high, z1);
                        prev = right;
                        prev_s = to;
                    }
                    if s.length - prev_s > 0.5 { push(prev, s.end, z0, z1); }
                }
                Kind::Opening { host, along, sill, flip, .. } => {
                    let (Some(s), Some((z0, _))) = (self.wall_shape(*host), self.wall_z(*host)) else { continue };
                    // 문짝 또는 유리판
                    let side = if *flip { -1.0 } else { 1.0 };
                    if t.source != 0 {
                        // 로드한 문·창 패밀리: X는 벽 방향, Y는 벽 두께 방향
                        let origin = s.a + s.dir * *along;
                        out.extend(self.family_prisms(e.id, t, origin, s.dir, s.normal() * -side, z0 + sill));
                        continue;
                    }
                    let (depth, offset) = if category == Category::Door { (40.0, (s.half - 20.0) * side) } else { (24.0, 0.0) };
                    let c = s.a + s.dir * *along + s.normal() * offset;
                    let (h, d) = (s.dir * (t.width / 2.0 - 1.0), s.normal() * (depth / 2.0));
                    out.push(Prism { owner: e.id, category, poly: vec![c - h - d, c + h - d, c + h + d, c - h + d], z0: z0 + sill, z1: z0 + sill + t.height - 1.0, material: None });
                }
                Kind::Floor { level, offset, points } => {
                    let top = self.elevation(*level) + offset;
                    out.push(Prism { owner: e.id, category, poly: points.clone(), z0: top - t.thickness, z1: top, material: None });
                }
                Kind::Roof { level, offset, points } => {
                    let bottom = self.elevation(*level) + offset;
                    out.push(Prism { owner: e.id, category, poly: points.clone(), z0: bottom, z1: bottom + t.thickness, material: None });
                }
                Kind::Component { level, offset, position, angle } => {
                    let dir = DVec2::from_angle(*angle);
                    out.extend(self.family_prisms(e.id, t, *position, dir, dir.perp(), self.elevation(*level) + offset));
                }
            }
        }
        out
    }

    fn family_prisms(&self, owner: u64, t: &FamilyType, origin: DVec2, x: DVec2, y: DVec2, z: f64) -> Vec<Prism> {
        let Some(loaded) = self.families.iter().find(|f| f.id == t.source) else { return vec![] };
        let def = loaded.family.types.iter().find(|d| d.name == t.name);
        let at = |px: f64, py: f64| origin + x * px + y * py;
        loaded.family.blocks(def).unwrap_or_default().into_iter().map(|b| Prism {
            owner, category: t.category, material: Some(b.material),
            poly: vec![at(b.min[0], b.min[1]), at(b.max[0], b.min[1]), at(b.max[0], b.max[1]), at(b.min[0], b.max[1])],
            z0: z + b.min[2], z1: z + b.max[2],
        }).collect()
    }

    /// 패밀리를 프로젝트에 로드한다. 같은 이름이 있으면 덮어쓰고 배치된 객체를 갱신한다.
    /// 반환값은 첫 번째 유형의 id.
    pub fn load_family(&mut self, family: &Family) -> Result<u64, String> {
        family.validate()?;
        let category = match family.category { FamilyCategory::Component => Category::Component, FamilyCategory::Door => Category::Door, FamilyCategory::Window => Category::Window };
        let old = self.families.iter().position(|f| f.family.name == family.name);
        if let Some(i) = old {
            if self.families[i].family.category != family.category { return Err("같은 이름의 다른 분류 패밀리가 있습니다. 이름을 바꾸십시오".into()); }
        }
        let fid = match old { Some(i) => self.families[i].id, None => self.take_id() };
        match old {
            Some(i) => self.families[i].family = family.clone(),
            None => self.families.push(LoadedFamily { id: fid, family: family.clone() }),
        }
        let previous: Vec<FamilyType> = self.types.iter().filter(|t| t.source == fid).cloned().collect();
        self.types.retain(|t| t.source != fid);
        let mut ids = Vec::new();
        for def in &family.types {
            let v = family.values(Some(def))?;
            let id = match previous.iter().find(|t| t.name == def.name) { Some(t) => t.id, None => self.take_id() };
            let sill = previous.iter().find(|t| t.id == id).map_or(if category == Category::Window { 900.0 } else { 0.0 }, |t| t.sill);
            self.types.push(FamilyType {
                id, category, family: family.name.clone(), name: def.name.clone(), thickness: 0.0,
                width: v.get("폭").copied().unwrap_or(0.0), height: v.get("높이").copied().unwrap_or(0.0), sill, source: fid,
            });
            ids.push(id);
        }
        // 없어진 유형을 쓰던 객체는 첫 번째 유형으로 바꾼다.
        for e in &mut self.elements {
            if previous.iter().any(|t| t.id == e.type_id) && !ids.contains(&e.type_id) { e.type_id = ids[0]; }
        }
        Ok(ids[0])
    }

    /// 객체 삭제. 벽을 지우면 그 벽의 문·창도 함께 지운다.
    pub fn delete(&mut self, ids: &[u64]) {
        self.elements.retain(|e| !ids.contains(&e.id) && !matches!(e.kind, Kind::Opening { host, .. } if ids.contains(&host)));
        self.grids.retain(|g| !ids.contains(&g.id));
    }

    /// 선택한 객체에 평면 변환을 적용한다. 문·창은 호스트 벽을 따라가고, 단독 선택이면 벽 위에서만 이동한다.
    pub fn transform(&mut self, ids: &[u64], f: impl Fn(DVec2) -> DVec2) {
        let mirrored = (f(DVec2::X) - f(DVec2::ZERO)).perp_dot(f(DVec2::Y) - f(DVec2::ZERO)) < 0.0;
        let mut moves = Vec::new();
        for e in &self.elements {
            if let Kind::Opening { host, along, .. } = e.kind {
                if ids.contains(&e.id) && !ids.contains(&host) {
                    if let (Some(s), Some(t)) = (self.wall_shape(host), self.ty(e.type_id)) {
                        let moved = f(s.a + s.dir * along);
                        if let Some(n) = self.fit_opening(host, (moved - s.a).dot(s.dir), t.width, e.id) { moves.push((e.id, n)); }
                    }
                }
            }
        }
        for e in &mut self.elements {
            match &mut e.kind {
                Kind::Wall { a, b, .. } if ids.contains(&e.id) => { *a = f(*a); *b = f(*b); }
                Kind::Floor { points, .. } | Kind::Roof { points, .. } if ids.contains(&e.id) => points.iter_mut().for_each(|p| *p = f(*p)),
                // 대칭하면 벽의 왼쪽과 오른쪽이 바뀌므로 방향도 뒤집는다.
                Kind::Opening { host, flip, .. } if mirrored && ids.contains(host) => *flip = !*flip,
                Kind::Component { position, angle, .. } if ids.contains(&e.id) => {
                    let moved = f(*position);
                    *angle = (f(*position + DVec2::from_angle(*angle)) - moved).to_angle();
                    *position = moved;
                }
                _ => {}
            }
            if let (Some((_, n)), Kind::Opening { along, .. }) = (moves.iter().find(|m| m.0 == e.id), &mut e.kind) { *along = *n; }
        }
        for g in &mut self.grids {
            if ids.contains(&g.id) { g.a = f(g.a); g.b = f(g.b); }
        }
    }

    /// 복사본을 만들고 새 id 목록을 돌려준다. 벽을 복사하면 문·창도 복사한다.
    pub fn duplicate(&mut self, ids: &[u64]) -> Vec<u64> {
        let source: Vec<Element> = self.elements.iter().filter(|e| {
            ids.contains(&e.id) || matches!(e.kind, Kind::Opening { host, .. } if ids.contains(&host))
        }).cloned().collect();
        let mut map = std::collections::HashMap::new();
        for e in &source { map.insert(e.id, self.take_id()); }
        for mut e in source {
            if let Kind::Opening { host, .. } = &mut e.kind {
                if let Some(n) = map.get(host) { *host = *n; }
            }
            e.id = map[&e.id];
            self.elements.push(e);
        }
        let grids: Vec<Grid> = self.grids.iter().filter(|g| ids.contains(&g.id)).cloned().collect();
        let mut new: Vec<u64> = map.values().copied().collect();
        for g in grids { new.push(self.add_grid(g.a, g.b)); }
        new
    }

    /// 벽 길이를 바꾼다(시작점 고정). 끝점에 이어진 벽도 따라간다.
    pub fn set_wall_length(&mut self, id: u64, length: f64) {
        let Some(e) = self.element(id) else { return };
        let Kind::Wall { a, b, .. } = e.kind else { return };
        if length < 10.0 { return; }
        let new_b = a + (b - a).normalize_or_zero() * length;
        for e in &mut self.elements {
            if let Kind::Wall { a, b: wb, .. } = &mut e.kind {
                if a.distance(b) < JOIN_TOL { *a = new_b; }
                if wb.distance(b) < JOIN_TOL { *wb = new_b; }
            }
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        // 저장 중 종료되어도 기존 파일이 남도록 임시 파일에 쓴 뒤 바꾼다.
        let tmp = path.with_extension("gtl.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let value: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        if value["format"] != "giteul-project" { return Err("기틀 프로젝트 파일이 아닙니다".into()); }
        if value["format_version"].as_u64().unwrap_or(0) > FORMAT_VERSION as u64 { return Err("더 새로운 버전에서 저장한 파일입니다".into()); }
        serde_json::from_value(value).map_err(|e| e.to_string())
    }
}

/// 되돌리기: 명령 하나마다 직전 상태를 보관한다.
pub struct History<T = Project> { undo: Vec<T>, redo: Vec<T>, hold: bool, open: bool }

impl<T> Default for History<T> {
    fn default() -> Self { Self { undo: Vec::new(), redo: Vec::new(), hold: false, open: false } }
}

impl<T: Clone + PartialEq> History<T> {
    /// 명령을 실행한다. 내용이 바뀐 경우에만 기록한다.
    pub fn run<R>(&mut self, project: &mut T, f: impl FnOnce(&mut T) -> R) -> R {
        let before = project.clone();
        let out = f(project);
        if *project != before {
            if !self.open {
                self.undo.push(before);
                if self.undo.len() > UNDO_LIMIT { self.undo.remove(0); }
                self.redo.clear();
            }
            self.open = self.hold;
        }
        out
    }
    /// 값을 끌거나 입력하는 동안(active)의 변경은 하나의 되돌리기 단위로 묶는다.
    pub fn group(&mut self, active: bool) {
        self.hold = active;
        if !active { self.open = false; }
    }
    pub fn undo(&mut self, p: &mut T) {
        self.open = false;
        if let Some(prev) = self.undo.pop() { self.redo.push(std::mem::replace(p, prev)); }
    }
    pub fn redo(&mut self, p: &mut T) {
        if let Some(next) = self.redo.pop() { self.undo.push(std::mem::replace(p, next)); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64) -> DVec2 { DVec2::new(x, y) }
    fn type_id(p: &Project, c: Category) -> u64 { p.types_of(c).next().unwrap().id }
    fn wall(p: &mut Project, a: DVec2, b: DVec2) -> u64 {
        let t = type_id(p, Category::Wall);
        let (base, top) = (p.levels[0].id, p.levels[1].id);
        p.add(t, Kind::Wall { a, b, location: LocationLine::Center, base, base_offset: 0.0, top: WallTop::Level { level: top, offset: 0.0 } })
    }
    fn volume(p: &Project, owner: u64) -> f64 { p.prisms().iter().filter(|s| s.owner == owner).map(Prism::volume).sum() }

    #[test]
    fn single_wall_volume() {
        let mut p = Project::new();
        let w = wall(&mut p, v(0.0, 0.0), v(4000.0, 0.0));
        assert!((volume(&p, w) - 4000.0 * 200.0 * 3000.0).abs() < 1.0);
    }

    #[test]
    fn l_join_is_mitered() {
        let mut p = Project::new();
        let a = wall(&mut p, v(0.0, 0.0), v(4000.0, 0.0));
        let b = wall(&mut p, v(4000.0, 0.0), v(4000.0, 3000.0));
        let (sa, sb) = (p.wall_shape(a).unwrap(), p.wall_shape(b).unwrap());
        assert!(sa.end[0].distance(v(3900.0, 100.0)) < 1e-6 && sa.end[1].distance(v(4100.0, -100.0)) < 1e-6);
        assert!(sb.start[0].distance(sa.end[0]) < 1e-6 && sb.start[1].distance(sa.end[1]) < 1e-6);
    }

    #[test]
    fn l_join_works_when_both_walls_start_at_the_corner() {
        let mut p = Project::new();
        let a = wall(&mut p, v(0.0, 0.0), v(4000.0, 0.0));
        let b = wall(&mut p, v(0.0, 0.0), v(0.0, 3000.0));
        let (sa, sb) = (p.wall_shape(a).unwrap(), p.wall_shape(b).unwrap());
        assert!(sa.start[0].distance(v(100.0, 100.0)) < 1e-6 && sa.start[1].distance(v(-100.0, -100.0)) < 1e-6);
        assert!(sb.start[1].distance(v(100.0, 100.0)) < 1e-6 && sb.start[0].distance(v(-100.0, -100.0)) < 1e-6);
    }

    #[test]
    fn t_join_stops_at_the_face() {
        let mut p = Project::new();
        wall(&mut p, v(0.0, 0.0), v(4000.0, 0.0));
        let b = wall(&mut p, v(2000.0, 3000.0), v(2000.0, 0.0));
        let s = p.wall_shape(b).unwrap();
        assert!((s.end[0].y - 100.0).abs() < 1e-6 && (s.end[1].y - 100.0).abs() < 1e-6);
    }

    #[test]
    fn door_cuts_the_wall_and_follows_it() {
        let mut p = Project::new();
        let w = wall(&mut p, v(0.0, 0.0), v(4000.0, 0.0));
        let door = type_id(&p, Category::Door);
        let d = p.add(door, Kind::Opening { host: w, along: 2000.0, sill: 0.0, flip: false, hand: false });
        assert!((volume(&p, w) - (4000.0 * 3000.0 - 900.0 * 2100.0) * 200.0).abs() < 1.0);
        assert!(p.fit_opening(w, 2300.0, 900.0, 0).is_none(), "겹치는 위치");
        assert_eq!(p.fit_opening(w, 0.0, 900.0, 0), Some(450.0));
        p.transform(&[w], |q| q + v(0.0, 1000.0));
        assert!(p.prisms().iter().filter(|s| s.owner == d).all(|s| s.poly.iter().all(|q| q.y > 900.0)));
        let copies = p.duplicate(&[w]);
        assert_eq!(copies.len(), 2);
        p.delete(&[w]);
        assert!(p.element(d).is_none() && p.elements.len() == 2);
    }

    #[test]
    fn level_change_updates_wall_height() {
        let mut p = Project::new();
        let w = wall(&mut p, v(0.0, 0.0), v(4000.0, 0.0));
        p.levels[1].elevation = 3600.0;
        assert_eq!(p.wall_z(w), Some((0.0, 3600.0)));
    }

    #[test]
    fn length_change_moves_connected_walls() {
        let mut p = Project::new();
        let a = wall(&mut p, v(0.0, 0.0), v(4000.0, 0.0));
        let b = wall(&mut p, v(4000.0, 0.0), v(4000.0, 3000.0));
        p.set_wall_length(a, 5000.0);
        assert!(matches!(p.element(b).unwrap().kind, Kind::Wall { a, .. } if a == v(5000.0, 0.0)));
    }

    #[test]
    fn concave_floor_triangulates_to_the_same_area() {
        let l = [v(0.0, 0.0), v(4000.0, 0.0), v(4000.0, 2000.0), v(2000.0, 2000.0), v(2000.0, 4000.0), v(0.0, 4000.0)];
        assert!(validate_boundary(&l).is_ok());
        let sum: f64 = triangulate(&l).iter().map(|t| polygon_area(t).abs()).sum();
        assert!((sum - 12_000_000.0).abs() < 1.0);
        assert!(validate_boundary(&[v(0.0, 0.0), v(1000.0, 1000.0), v(1000.0, 0.0), v(0.0, 1000.0)]).is_err());
    }

    #[test]
    fn continuous_edit_is_one_undo_step() {
        let mut p = Project::new();
        let empty = p.clone();
        let mut h = History::default();
        h.group(true);
        for i in 1..5 { h.run(&mut p, |p| p.levels[1].elevation = 3000.0 + i as f64); }
        h.group(false);
        h.undo(&mut p);
        assert_eq!(p, empty);
    }

    #[test]
    fn loaded_family_is_placed_and_reloaded() {
        let mut p = Project::new();
        let mut f = Family::template(FamilyCategory::Component);
        let t = p.load_family(&f).unwrap();
        let level = p.levels[0].id;
        let id = p.add(t, Kind::Component { level, offset: 0.0, position: v(1000.0, 0.0), angle: 0.0 });
        let right = |p: &Project| p.prisms().iter().filter(|s| s.owner == id).flat_map(|s| s.poly.clone()).map(|q| q.x).fold(f64::MIN, f64::max);
        assert_eq!(right(&p), 1600.0);
        f.types[0].values[0].1 = 2000.0;
        assert_eq!(p.load_family(&f).unwrap(), t);
        assert_eq!(right(&p), 2000.0);
        assert_eq!(p.families.len(), 1);
        p.transform(&[id], |q| v(-q.x, q.y));
        assert!(right(&p).abs() < 1e-6);
        let door = Family::template(FamilyCategory::Door);
        let d = p.load_family(&door).unwrap();
        let w = wall(&mut p, v(0.0, 3000.0), v(4000.0, 3000.0));
        let o = p.add(d, Kind::Opening { host: w, along: 2000.0, sill: 0.0, flip: false, hand: false });
        assert!(p.prisms().iter().any(|s| s.owner == o && s.material == Some(Material::Wood)));
    }

    #[test]
    fn undo_redo_and_file_round_trip() {
        let mut p = Project::new();
        let empty = p.clone();
        let mut h = History::default();
        h.run(&mut p, |p| wall(p, v(0.0, 0.0), v(1000.0, 0.0)));
        let one = p.clone();
        h.undo(&mut p);
        assert_eq!(p, empty);
        h.redo(&mut p);
        assert_eq!(p, one);
        let path = std::env::temp_dir().join(format!("giteul-model-{}.gtl", std::process::id()));
        p.save(&path).unwrap();
        assert_eq!(Project::load(&path).unwrap(), p);
        let mut newer = p.clone();
        newer.format_version += 1;
        newer.save(&path).unwrap();
        assert!(Project::load(&path).is_err());
        let _ = std::fs::remove_file(&path);
    }
}
