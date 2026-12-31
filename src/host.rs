//! 호스트 기반 패밀리. 객체의 위치·높이·방향을 호스트에 대한 상대값으로 기억하고,
//! 호스트가 바뀌면 다시 계산한다. 객체를 직접 옮기면 호스트 위에 다시 붙인다.

use crate::i18n::{tr, trf};
use crate::model::{Category, Kind, Prism, Project};
use glam::{DQuat, DVec2, DVec3};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HostType {
    /// 호스트 없음 (자유 배치)
    #[default]
    Free,
    Level,
    WorkPlane,
    Wall,
    Floor,
    Ceiling,
    Roof,
    Face,
}

impl HostType {
    pub const ALL: [HostType; 8] = [
        HostType::Free,
        HostType::Level,
        HostType::WorkPlane,
        HostType::Wall,
        HostType::Floor,
        HostType::Ceiling,
        HostType::Roof,
        HostType::Face,
    ];
    pub fn is_free(&self) -> bool {
        *self == HostType::Free
    }
    pub fn label(self) -> &'static str {
        match self {
            HostType::Free => tr("Free standing", "자유 배치"),
            HostType::Level => tr("Level based", "레벨 기반"),
            HostType::WorkPlane => tr("Work plane based", "작업면 기반"),
            HostType::Wall => tr("Wall based", "벽 기반"),
            HostType::Floor => tr("Floor based", "바닥 기반"),
            HostType::Ceiling => tr("Ceiling based", "천장 기반"),
            HostType::Roof => tr("Roof based", "지붕 기반"),
            HostType::Face => tr("Face based", "면 기반"),
        }
    }
    /// 객체 호스트가 있어야 놓을 수 있는지
    pub fn needs_element(self) -> bool {
        matches!(self, HostType::Wall | HostType::Floor | HostType::Ceiling | HostType::Roof | HostType::Face)
    }
    /// 호스트를 지우면 함께 지우는지. 면 기반은 남는다.
    pub fn removed_with_host(self) -> bool {
        matches!(self, HostType::Wall | HostType::Floor | HostType::Ceiling | HostType::Roof)
    }
    fn accepts(self, category: Category) -> bool {
        match self {
            HostType::Wall => category == Category::Wall,
            HostType::Floor => matches!(category, Category::Floor | Category::Pad),
            HostType::Ceiling => category == Category::Ceiling,
            HostType::Roof => category == Category::Roof,
            HostType::Face => category != Category::Door && category != Category::Window,
            _ => false,
        }
    }
}

/// 경사진 호스트 면에 놓을 때 패밀리를 세우는 방법
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Default)]
pub enum HostAlign {
    /// 수직 유지 (기본)
    #[default]
    Vertical,
    /// 호스트 면에 수직. 방향은 배치한 방향을 유지한다.
    Perpendicular,
    /// 호스트 면에 수직이며 +Y가 면의 오르막을 향한다.
    FollowFace,
    /// 수직에서 내리막 쪽으로 지정한 각도(도)만큼 기울인다.
    Custom(f64),
}

impl HostAlign {
    pub const ALL: [HostAlign; 4] = [HostAlign::Vertical, HostAlign::Perpendicular, HostAlign::FollowFace, HostAlign::Custom(15.0)];
    pub fn is_vertical(&self) -> bool {
        *self == HostAlign::Vertical
    }
    pub fn label(self) -> &'static str {
        match self {
            HostAlign::Vertical => tr("Stay vertical", "수직 유지"),
            HostAlign::Perpendicular => tr("Perpendicular to face", "호스트 면에 수직"),
            HostAlign::FollowFace => tr("Follow face direction", "호스트 면 방향 따르기"),
            HostAlign::Custom(_) => tr("Custom angle", "사용자 지정 각도"),
        }
    }
}

/// 기울어진 객체의 자세. 호스트 면이 사라져도 남아 마지막 자세를 유지한다.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct Tilt {
    /// 패밀리 Z축의 모델 방향 (단위 벡터, 항상 위쪽)
    pub up: [f64; 3],
    /// 면에 닿는 점의 높이 (객체 원점 기준)
    pub pivot: f64,
}

/// center를 중심으로 형상의 Z축을 up 방향으로 돌린다. 높이 90° 미만이면 기울인 각기둥으로 정확히 표현된다.
pub fn tilt_prisms(prisms: &mut [Prism], center: DVec3, up: [f64; 3]) {
    let up = DVec3::from_array(up).normalize_or(DVec3::Z);
    if up.z < 0.05 {
        return;
    }
    let turn = DQuat::from_rotation_arc(DVec3::Z, up);
    let gradient = DVec2::new(-up.x / up.z, -up.y / up.z);
    let origin = center.truncate();
    let place = |p: DVec2, z: f64| center + turn * (p.extend(z) - center);
    for s in prisms {
        let bottom: Vec<DVec3> = s.poly.iter().map(|p| place(*p, s.z0 + s.lift(*p))).collect();
        let top: Vec<DVec3> = s.top_poly().iter().map(|p| place(*p, s.z1 + s.lift(*p))).collect();
        let (Some(low), Some(high)) = (bottom.first(), top.first()) else { continue };
        let level = |q: &DVec3| q.z - gradient.dot(q.truncate() - origin);
        (s.z0, s.z1) = (level(low), level(high));
        s.poly = bottom.iter().map(|q| q.truncate()).collect();
        s.top = Some(top.iter().map(|q| q.truncate()).collect());
        s.tilt = Some((origin, gradient));
        if let Some(normals) = &mut s.normals {
            normals.iter_mut().flatten().for_each(|n| n.iter_mut().for_each(|v| *v = turn * *v));
        }
    }
}

/// 객체 하나의 호스트 관계
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct Hosting {
    pub host: u64,
    /// 벽: 중심선을 따라간 거리와 면(+1/-1). 그 밖: 호스트 기준점에서의 상대 위치.
    pub u: f64,
    pub v: f64,
    /// 벽 바닥에서의 높이
    pub height: f64,
    /// 호스트 기준 회전 (벽 기반은 쓰지 않는다)
    pub turn: f64,
    /// u·v의 기준 축: 호스트 첫 변의 (각도, 길이). 없으면 모델 좌표축이다.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub axis: Option<(f64, f64)>,
    /// 마지막으로 계산한 위치·높이·방향. 다르면 사용자가 옮긴 것이다.
    pub at: DVec2,
    pub z: f64,
    pub angle: f64,
}

impl Project {
    /// 객체의 패밀리가 요구하는 호스트 종류
    pub fn host_type(&self, element: u64) -> HostType {
        self.element(element).map_or(HostType::Free, |e| self.type_host(e.type_id))
    }

    pub fn type_host(&self, type_id: u64) -> HostType {
        self.ty(type_id).and_then(|t| self.families.iter().find(|f| f.id == t.source)).map_or(HostType::Free, |f| f.family.host)
    }

    /// 호스트의 기준점
    fn anchor(&self, host: u64) -> Option<DVec2> {
        match &self.element(host)?.kind {
            Kind::Floor { points, .. } | Kind::Roof { points, .. } | Kind::Pad { points, .. } => points.first().copied(),
            Kind::Wall { a, .. } | Kind::Beam { a, .. } => Some(*a),
            Kind::Component { position, .. } | Kind::Column { position, .. } => Some(*position),
            Kind::Stair { start, .. } => Some(*start),
            Kind::Railing { points, .. } => points.first().copied(),
            Kind::Opening { .. } => None,
        }
    }

    /// 호스트 첫 변의 (각도, 길이). 길이가 같은 채 각도만 바뀌면 호스트가 회전한 것이다.
    fn frame(&self, host: u64) -> (f64, f64) {
        let edge = |a: DVec2, b: DVec2| ((b - a).to_angle(), a.distance(b));
        match self.element(host).map(|e| &e.kind) {
            Some(Kind::Floor { points, .. } | Kind::Roof { points, .. } | Kind::Pad { points, .. } | Kind::Railing { points, .. })
                if points.len() > 1 =>
            {
                edge(points[0], points[1])
            }
            Some(Kind::Wall { a, b, .. } | Kind::Beam { a, b, .. }) => edge(*a, *b),
            Some(Kind::Component { angle, .. }) => (*angle, 0.0),
            _ => (0.0, 0.0),
        }
    }

    /// 패밀리 형상의 (최소 Y, 최소 Z, 최대 Z). 접하는 면을 맞추는 데 쓴다.
    fn family_extent(&self, element: u64) -> (f64, f64, f64) {
        let empty = (0.0, 0.0, 0.0);
        let Some(t) = self.element(element).and_then(|e| self.ty(e.type_id)) else { return empty };
        let Some(family) = self.families.iter().find(|f| f.id == t.source).map(|f| &f.family) else { return empty };
        let def = family.types.iter().find(|d| d.name == t.name);
        let own = self.instance_values.get(&element).map(|v| family.with_instance(def, v));
        let blocks = family.blocks(own.as_ref().or(def)).unwrap_or_default();
        let fold = |f: fn(f64, f64) -> f64, pick: fn(&crate::family::Block) -> f64| blocks.iter().map(pick).reduce(f).unwrap_or(0.0);
        (fold(f64::min, |b| b.min[1]), fold(f64::min, |b| b.min[2]), fold(f64::max, |b| b.max[2]))
    }

    /// 점 위에 있는 호스트 면의 높이 (위, 아래). 경사 지붕·기울인 바닥은 그 점에서의 면 높이다.
    fn surface(&self, host: u64, at: DVec2) -> Option<(f64, f64)> {
        self.surface_hits(host, at).iter().map(|x| x.0).fold(None, |found, z| {
            let (top, bottom) = found.unwrap_or((z, z));
            Some((f64::max(top, z), f64::min(bottom, z)))
        })
    }

    /// 점을 지나는 수직선과 만나는 호스트 면: (높이, 위를 향하게 한 법선)
    fn surface_hits(&self, host: u64, at: DVec2) -> Vec<(f64, DVec3)> {
        let hit = |t: [DVec3; 3]| {
            let z = height_at(t, at)?;
            let n = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or(DVec3::Z);
            // 뒤집힌 면도 같은 자세가 되도록 위를 향하게 한다.
            Some((z, if n.z < 0.0 { -n } else { n }))
        };
        self.prisms().iter().filter(|s| s.owner == host).flat_map(|s| s.triangles()).filter_map(|(_, t)| hit(t)).collect()
    }

    /// 호스트 면에 닿는 점의 법선. 천장은 아랫면, 그 밖은 윗면
    fn face_up(&self, host: u64, at: DVec2, ceiling: bool) -> Option<DVec3> {
        let hits = self.surface_hits(host, at);
        let order = |a: &&(f64, DVec3), b: &&(f64, DVec3)| a.0.total_cmp(&b.0);
        if ceiling { hits.iter().min_by(order) } else { hits.iter().max_by(order) }.map(|x| x.1)
    }

    /// 객체의 정렬 방법
    fn host_align(&self, element: u64) -> HostAlign {
        let ty = self.element(element).and_then(|e| self.ty(e.type_id));
        ty.and_then(|t| self.families.iter().find(|f| f.id == t.source)).map_or_else(Default::default, |f| f.family.host_align)
    }

    /// 배치 방향(yaw)의 기준 각도. 면 방향 따르기는 오르막, 그 밖은 호스트 첫 변이다.
    fn yaw_base(&self, element: u64, host: u64, at: DVec2, base: f64) -> f64 {
        if self.host_align(element) != HostAlign::FollowFace {
            return base;
        }
        let ceiling = self.host_type(element) == HostType::Ceiling;
        let slope = self.face_up(host, at, ceiling).map(|n| n.truncate()).filter(|d| d.length() > 1e-6);
        slope.map_or(base, |d| (-d).to_angle() - std::f64::consts::FRAC_PI_2)
    }

    /// 호스트 면의 법선과 정렬 방법으로 객체의 Z축을 정한다.
    fn aligned_up(&self, element: u64, normal: DVec3) -> DVec3 {
        match self.host_align(element) {
            HostAlign::Vertical => DVec3::Z,
            HostAlign::Perpendicular | HostAlign::FollowFace => normal,
            HostAlign::Custom(degrees) => {
                let Some(down) = normal.truncate().try_normalize().filter(|_| normal.truncate().length() > 1e-6) else {
                    return DVec3::Z;
                };
                let (sin, cos) = degrees.clamp(-80.0, 80.0).to_radians().sin_cos();
                (down * sin).extend(cos)
            }
        }
    }

    /// 호스트 범위를 벗어난 호스트 기반 객체
    pub fn off_host(&self) -> Vec<u64> {
        let out = |(&id, h): (&u64, &Hosting)| {
            let kind = self.host_type(id);
            let Some(Kind::Component { position, .. }) = self.element(id).map(|e| &e.kind) else { return None };
            (kind != HostType::Wall && self.surface(h.host, *position).is_none()).then_some(id)
        };
        self.hosting.iter().filter_map(out).collect()
    }

    /// 위치에서 놓을 수 있는 호스트를 찾는다. 벽은 가까운 것, 그 밖은 점을 덮는 가장 높은 것.
    pub fn find_host(&self, element: u64, level: u64, at: DVec2) -> Option<u64> {
        let kind = self.host_type(element);
        let candidates = self.elements.iter().filter(|e| e.id != element && kind.accepts(self.category_of(e)));
        if kind == HostType::Wall {
            return candidates
                .filter(|e| matches!(e.kind, Kind::Wall { base, .. } if base == level))
                .filter_map(|e| {
                    let shape = self.wall_shape(e.id)?;
                    let (s, d) = shape.curve.project(at);
                    (d <= shape.half + 500.0 && (0.0..=shape.length).contains(&s)).then_some((e.id, d))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|x| x.0);
        }
        // 선택한 레벨의 객체를 먼저 고른다.
        let on_level = |e: &crate::model::Element| match e.kind {
            Kind::Floor { level: l, .. } | Kind::Roof { level: l, .. } | Kind::Pad { level: l, .. } => l == level,
            _ => true,
        };
        candidates
            .filter_map(|e| self.surface(e.id, at).map(|z| (e.id, on_level(e), z.0)))
            .max_by(|a, b| a.1.cmp(&b.1).then(a.2.total_cmp(&b.2)))
            .map(|x| x.0)
    }

    /// 객체를 호스트에 붙인다. 위치는 객체의 현재 위치에서 잡는다.
    pub fn attach_host(&mut self, element: u64, host: u64) -> Result<(), String> {
        let kind = self.host_type(element);
        let fits = self.element(host).is_some_and(|h| kind.accepts(self.category_of(h)));
        let Some(Kind::Component { position, angle, offset, level }) = self.element(element).map(|e| e.kind.clone()) else {
            return Err(tr("Only placed components can be hosted", "배치한 구성요소만 호스트에 붙일 수 있습니다").into());
        };
        if !fits || element == host || self.hosting.get(&host).is_some_and(|h| h.host == element) {
            return Err(trf!("Choose a suitable host for a {} family", "{} 패밀리에 맞는 호스트를 고르십시오", kind.label()));
        }
        let h = if kind == HostType::Wall {
            let shape = self.wall_shape(host).ok_or_else(|| tr("The wall has no shape", "벽의 형상이 없습니다").to_string())?;
            let s = shape.curve.project(position).0.clamp(0.0, shape.length);
            let side = if shape.curve.tangent(s).perp().dot(position - shape.curve.point(s)) < 0.0 { -1.0 } else { 1.0 };
            // 처음 배치할 때 높이 0이면 벽 가운데 1200mm에 놓는다.
            let z0 = self.wall_z(host).map_or(0.0, |z| z.0);
            let z = self.elevation(level) + offset - z0;
            Hosting { host, u: s, v: side, height: if offset == 0.0 { 1200.0 } else { z }, ..Default::default() }
        } else {
            let anchor = self.anchor(host).unwrap_or_default();
            let axis = self.frame(host);
            let d = DVec2::from_angle(-axis.0).rotate(position - anchor);
            let turn = if self.host_align(element) == HostAlign::FollowFace { 0.0 } else { angle - axis.0 };
            Hosting { host, u: d.x, v: d.y, turn, axis: Some(axis), ..Default::default() }
        };
        self.hosting.insert(element, h);
        self.place_on_host(element);
        Ok(())
    }

    pub fn detach_host(&mut self, element: u64) {
        self.hosting.remove(&element);
    }

    /// 상대 위치로 객체의 위치·높이·방향을 계산한다.
    fn place_on_host(&mut self, element: u64) {
        let Some(mut h) = self.hosting.get(&element).cloned() else { return };
        let kind = self.host_type(element);
        let Some(Kind::Component { level, .. }) = self.element(element).map(|e| e.kind.clone()) else { return };
        let (min_y, min_z, max_z) = self.family_extent(element);
        let mut tilt = None;
        let (level, position, z, angle) = if kind == HostType::Wall {
            let (Some(shape), Some((z0, _))) = (self.wall_shape(h.host), self.wall_z(h.host)) else { return };
            let base = match self.element(h.host).map(|e| &e.kind) {
                Some(Kind::Wall { base, .. }) => *base,
                _ => level,
            };
            h.u = h.u.clamp(0.0, shape.length);
            let normal = shape.curve.tangent(h.u).perp() * h.v;
            // 형상이 벽 면 바깥에 놓이도록 원점을 민다.
            let origin = shape.curve.point(h.u) + normal * (shape.half - min_y);
            (base, origin, z0 + h.height, normal.to_angle() - std::f64::consts::FRAC_PI_2)
        } else {
            let Some(anchor) = self.anchor(h.host) else { return };
            let base = h.axis.map_or(0.0, |a| a.0);
            let at = anchor + DVec2::from_angle(base).rotate(DVec2::new(h.u, h.v));
            let Some((top, bottom)) = self.surface(h.host, at) else {
                // 호스트 범위를 벗어나면 마지막 위치에 둔다.
                return;
            };
            let ceiling = kind == HostType::Ceiling;
            let z = if ceiling { bottom - max_z } else { top - min_z };
            let up = self.face_up(h.host, at, ceiling).map_or(DVec3::Z, |n| self.aligned_up(element, n));
            tilt = (up.z < 1.0 - 1e-9).then(|| Tilt { up: up.to_array(), pivot: if ceiling { max_z } else { min_z } });
            (level, at, z, h.turn + self.yaw_base(element, h.host, at, base))
        };
        match tilt {
            Some(t) => self.tilts.insert(element, t),
            None => self.tilts.remove(&element),
        };
        let offset = z - self.elevation(level);
        h.at = position;
        h.z = offset;
        h.angle = angle;
        if let Some(e) = self.elements.iter_mut().find(|e| e.id == element) {
            e.kind = Kind::Component { level, offset, position, angle };
        }
        self.hosting.insert(element, h);
    }

    /// 호스트 관계를 현재 모델에 맞춘다: 없어진 호스트 정리, 직접 옮긴 객체의 상대값 갱신, 호스트 따라가기.
    pub fn sync_hosts(&mut self) {
        if self.hosting.is_empty() {
            return;
        }
        let ids: Vec<u64> = self.hosting.keys().copied().collect();
        for id in ids {
            let h = self.hosting[&id].clone();
            let kind = self.host_type(id);
            let Some(Kind::Component { position, angle, offset, level }) = self.element(id).map(|e| e.kind.clone()) else {
                self.hosting.remove(&id);
                continue;
            };
            if self.element(h.host).is_none() || !kind.needs_element() {
                if !kind.needs_element() {
                    self.tilts.remove(&id);
                }
                self.hosting.remove(&id);
                continue;
            }
            let mut h = h;
            if kind != HostType::Wall {
                let now = self.frame(h.host);
                let (old, length) = h.axis.unwrap_or((0.0, f64::NAN));
                // 회전·이동이 아니라 모양을 고친 것이면 객체의 모델상 방향을 유지한다.
                if h.axis != Some(now) && !((length - now.1).abs() < 0.5) && self.host_align(id) != HostAlign::FollowFace {
                    let world = DVec2::from_angle(old).rotate(DVec2::new(h.u, h.v));
                    let local = DVec2::from_angle(-now.0).rotate(world);
                    (h.u, h.v, h.turn) = (local.x, local.y, h.turn + old - now.0);
                }
                h.axis = Some(now);
                self.hosting.insert(id, h.clone());
            }
            let moved = position.distance(h.at) > 0.01 || (offset - h.z).abs() > 0.01 || (angle - h.angle).abs() > 1e-6;
            if moved {
                let mut next = h.clone();
                if kind == HostType::Wall {
                    let Some(shape) = self.wall_shape(h.host) else { continue };
                    if position.distance(h.at) > 0.01 {
                        next.u = shape.curve.project(position).0.clamp(0.0, shape.length);
                        let side = shape.curve.tangent(next.u).perp().dot(position - shape.curve.point(next.u));
                        next.v = if side < 0.0 { -1.0 } else { 1.0 };
                    }
                    if (offset - h.z).abs() > 0.01 {
                        next.height = self.elevation(level) + offset - self.wall_z(h.host).map_or(0.0, |z| z.0);
                    }
                } else {
                    let base = h.axis.map_or(0.0, |a| a.0);
                    let d = DVec2::from_angle(-base).rotate(position - self.anchor(h.host).unwrap_or_default());
                    let yaw = self.yaw_base(id, h.host, position, base);
                    (next.u, next.v, next.turn) = (d.x, d.y, angle - yaw);
                }
                self.hosting.insert(id, next);
            }
            self.place_on_host(id);
        }
    }

    /// 지운 객체를 호스트로 쓰던 객체 (함께 지울 것)
    pub fn hosted_by(&self, hosts: &[u64]) -> Vec<u64> {
        self.hosting.iter().filter(|(id, h)| hosts.contains(&h.host) && self.host_type(**id).removed_with_host()).map(|x| *x.0).collect()
    }
}

/// 수직선이 삼각형을 지나는 높이
fn height_at([a, b, c]: [glam::DVec3; 3], at: DVec2) -> Option<f64> {
    let (ab, ac, ap) = (b.truncate() - a.truncate(), c.truncate() - a.truncate(), at - a.truncate());
    let area = ab.perp_dot(ac);
    if area.abs() < 1e-6 {
        return None;
    }
    let (u, v) = (ap.perp_dot(ac) / area, ab.perp_dot(ap) / area);
    (u >= -1e-9 && v >= -1e-9 && u + v <= 1.0 + 1e-9).then(|| a.z + u * (b.z - a.z) + v * (c.z - a.z))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::family::{Family, FamilyCategory};
    use crate::model::{LocationLine, WallTop};

    fn v(x: f64, y: f64) -> DVec2 {
        DVec2::new(x, y)
    }

    fn setup(kind: HostType) -> (Project, u64, u64) {
        let mut f = Family::template(FamilyCategory::GenericModel);
        f.host = kind;
        f.ensure_type_ids();
        let mut p = Project::new();
        let t = p.load_family(&f).unwrap();
        let level = p.levels[0].id;
        let id = p.add(t, Kind::Component { level, offset: 0.0, position: v(2000.0, 300.0), angle: 0.0 });
        (p, id, t)
    }

    fn position(p: &Project, id: u64) -> (DVec2, f64, f64) {
        match p.element(id).unwrap().kind {
            Kind::Component { position, offset, angle, .. } => (position, offset, angle),
            _ => unreachable!(),
        }
    }

    fn wall(p: &mut Project) -> u64 {
        let base = p.levels[0].id;
        let t = p.types.iter().find(|t| t.category == Category::Wall).unwrap().id;
        let kind = Kind::Wall {
            base,
            base_offset: 0.0,
            top: WallTop::Unconnected(3000.0),
            a: v(0.0, 0.0),
            b: v(6000.0, 0.0),
            location: LocationLine::Center,
            bulge: 0.0,
        };
        p.add(t, kind)
    }

    #[test]
    fn wall_based_families_follow_the_wall() {
        let (mut p, id, _) = setup(HostType::Wall);
        assert!(p.find_host(id, p.levels[0].id, v(2000.0, 300.0)).is_none());
        let w = wall(&mut p);
        assert_eq!(p.find_host(id, p.levels[0].id, v(2000.0, 300.0)), Some(w));
        p.attach_host(id, w).unwrap();
        let depth = -p.family_extent(id).0;
        let half = p.wall_shape(w).unwrap().half;
        let (at, offset, _) = position(&p, id);
        assert!((at - v(2000.0, half + depth)).length() < 0.1 && (offset - 1200.0).abs() < 0.1);
        // 벽을 옮기면 따라간다.
        let (_, out) = p.apply_edit(|p| p.move_joined(&[w], v(0.0, 1000.0)));
        assert!(out.rejected.is_none());
        assert!((position(&p, id).0 - v(2000.0, 1000.0 + half + depth)).length() < 0.1);
        // 객체를 반대편으로 옮기면 반대 면에 붙고 방향이 뒤집힌다.
        p.apply_edit(|p| p.move_joined(&[id], v(500.0, -2000.0)));
        let (at, _, angle) = position(&p, id);
        assert!((at - v(2500.0, 1000.0 - half - depth)).length() < 0.1);
        assert!((angle.to_degrees().abs() - 180.0).abs() < 0.1);
        let saved: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(saved, p);
        p.delete(&[w]);
        assert!(p.element(id).is_none() && p.hosting.is_empty());
    }

    #[test]
    fn floor_ceiling_and_face_hosts() {
        for kind in [HostType::Floor, HostType::Ceiling, HostType::Face] {
            let (mut p, id, _) = setup(kind);
            let level = p.levels[0].id;
            let category = if kind == HostType::Ceiling { Category::Ceiling } else { Category::Floor };
            let t = p.types.iter().find(|t| t.category == category).unwrap().id;
            let points = vec![v(0.0, 0.0), v(5000.0, 0.0), v(5000.0, 4000.0), v(0.0, 4000.0)];
            // 천장도 바닥과 같은 경계 객체를 쓴다.
            let host = p.add(t, Kind::Floor { level, offset: if kind == HostType::Ceiling { 2700.0 } else { 0.0 }, points });
            assert_eq!(p.find_host(id, level, v(2000.0, 300.0)), Some(host), "{kind:?}");
            p.attach_host(id, host).unwrap();
            let (_, min_z, max_z) = p.family_extent(id);
            let (top, bottom) = p.surface(host, v(2000.0, 300.0)).unwrap();
            let expected = if kind == HostType::Ceiling { bottom - max_z } else { top - min_z };
            assert!((position(&p, id).1 - expected + p.elevation(level)).abs() < 0.1, "{kind:?}");
            // 호스트 높이를 바꾸면 따라간다.
            p.apply_edit(|p| {
                if let Some(Kind::Floor { offset, .. }) = p.elements.iter_mut().find(|e| e.id == host).map(|e| &mut e.kind) {
                    *offset += 150.0;
                }
            });
            assert!((position(&p, id).1 - expected - 150.0 + p.elevation(level)).abs() < 0.1, "{kind:?}");
            p.delete(&[host]);
            assert_eq!(p.element(id).is_some(), kind == HostType::Face, "{kind:?}");
            assert!(p.hosting.is_empty());
        }
    }

    fn host_floor(p: &mut Project) -> u64 {
        let level = p.levels[0].id;
        let t = p.types.iter().find(|t| t.category == Category::Floor).unwrap().id;
        let points = vec![v(0.0, 0.0), v(5000.0, 0.0), v(5000.0, 4000.0), v(0.0, 4000.0)];
        p.add(t, Kind::Floor { level, offset: 0.0, points })
    }

    fn turn_host(p: &mut Project, host: u64, degrees: f64) {
        let r = DVec2::from_angle(degrees.to_radians());
        if let Some(Kind::Floor { points, .. }) = p.elements.iter_mut().find(|e| e.id == host).map(|e| &mut e.kind) {
            points.iter_mut().for_each(|q| *q = r.rotate(*q));
        }
    }

    #[test]
    fn rotating_a_host_rotates_hosted_objects_and_reshaping_does_not() {
        let (mut p, id, _) = setup(HostType::Floor);
        let host = host_floor(&mut p);
        p.attach_host(id, host).unwrap();
        let start = p.clone();
        let mut history: crate::model::History<Project> = Default::default();
        history.run(&mut p, |p| {
            turn_host(p, host, 90.0);
            p.sync_hosts();
        });
        let (at, _, angle) = position(&p, id);
        assert!((at - v(-300.0, 2000.0)).length() < 0.1 && (angle.to_degrees() - 90.0).abs() < 0.1, "{at} {angle}");
        let mut saved: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        saved.sync_hosts();
        assert!((position(&saved, id).0 - at).length() < 0.1 && saved.hosting[&id].host == host);
        history.undo(&mut p);
        assert_eq!(p, start);
        // 첫 변의 길이가 바뀌는 모양 수정은 객체를 돌리지 않는다.
        if let Some(Kind::Floor { points, .. }) = p.elements.iter_mut().find(|e| e.id == host).map(|e| &mut e.kind) {
            points[1] = v(6000.0, 500.0);
        }
        p.sync_hosts();
        let (at, _, angle) = position(&p, id);
        assert!((at - v(2000.0, 300.0)).length() < 0.1 && angle.abs() < 1e-6, "{at} {angle}");
        // 호스트 밖으로 옮기면 알려 준다.
        assert!(p.off_host().is_empty());
        p.apply_edit(|p| p.move_joined(&[id], v(20000.0, 0.0)));
        assert_eq!(p.off_host(), vec![id]);
    }

    fn roof_setup(kind: HostType, align: HostAlign) -> (Project, u64, u64) {
        let mut f = Family::template(FamilyCategory::GenericModel);
        f.host = kind;
        f.host_align = align;
        f.ensure_type_ids();
        let mut p = Project::new();
        let t = p.load_family(&f).unwrap();
        let level = p.levels[0].id;
        let id = p.add(t, Kind::Component { level, offset: 0.0, position: v(4000.0, 1500.0), angle: 0.0 });
        let t = p.types.iter().find(|t| t.category == Category::Roof).unwrap().id;
        let points = vec![v(0.0, 0.0), v(8000.0, 0.0), v(8000.0, 6000.0), v(0.0, 6000.0)];
        let roof = p.add(t, Kind::Roof { level, offset: 3000.0, points, slope: 30.0, gables: vec![] });
        p.attach_host(id, roof).unwrap();
        (p, id, roof)
    }

    fn up(p: &Project, id: u64) -> DVec3 {
        p.tilts.get(&id).map_or(DVec3::Z, |t| DVec3::from_array(t.up))
    }

    fn turn_roof(p: &mut Project, roof: u64, degrees: f64) {
        let r = DVec2::from_angle(degrees.to_radians());
        let center = v(4000.0, 3000.0);
        p.transform(&[roof], |q| center + r.rotate(q - center));
        p.sync_hosts();
    }

    #[test]
    fn perpendicular_families_follow_the_face_normal_and_host_rotation() {
        let (p, id, roof) = roof_setup(HostType::Roof, HostAlign::Perpendicular);
        let normal = up(&p, id);
        assert!((normal.z - 30f64.to_radians().cos()).abs() < 1e-6, "{normal}");
        // 바닥면 꼭짓점이 모두 지붕면에 닿고 부피는 그대로다.
        let prisms: Vec<_> = p.prisms().into_iter().filter(|s| s.owner == id).collect();
        let (at, ..) = position(&p, id);
        let contact = p.surface(roof, at).unwrap().0;
        for s in &prisms {
            for q in &s.poly {
                let point = q.extend(s.z0 + s.lift(*q));
                assert!(normal.dot(point - at.extend(contact)).abs() < 0.5, "{point}");
            }
        }
        let upright = roof_setup(HostType::Roof, HostAlign::Vertical);
        let volume = |p: &Project, id: u64| p.prisms().iter().filter(|s| s.owner == id).map(Prism::volume).sum::<f64>();
        assert!((volume(&p, id) - volume(&upright.0, upright.1)).abs() < 1.0);
        assert!(upright.0.tilts.is_empty());
        // 호스트를 돌리면 방향이 갱신되고, 저장 후에도 같다.
        let mut turned = p.clone();
        turn_roof(&mut turned, roof, 90.0);
        let expected = DVec2::from_angle(std::f64::consts::FRAC_PI_2).rotate(normal.truncate());
        assert!(up(&turned, id).truncate().distance(expected) < 1e-6, "{} {expected}", up(&turned, id));
        let mut saved: Project = serde_json::from_str(&serde_json::to_string(&turned).unwrap()).unwrap();
        saved.sync_hosts();
        assert_eq!(saved.tilts, turned.tilts);
        // 복사하면 자세도 따라간다.
        let copy = saved.duplicate(&[id])[0];
        assert_eq!(up(&saved, copy), up(&saved, id));
    }

    #[test]
    fn face_direction_and_custom_angle_alignment() {
        let (p, id, roof) = roof_setup(HostType::Face, HostAlign::FollowFace);
        let (_, _, angle) = position(&p, id);
        // +Y가 오르막을 향한다.
        let uphill = DVec2::from_angle(angle + std::f64::consts::FRAC_PI_2);
        assert!(uphill.dot(-up(&p, id).truncate().normalize()) > 0.999, "{uphill}");
        let mut turned = p.clone();
        turn_roof(&mut turned, roof, 90.0);
        let delta = (position(&turned, id).2 - angle).to_degrees().rem_euclid(360.0);
        assert!((delta - 90.0).abs() < 0.01, "{delta}");
        let (c, id, _) = roof_setup(HostType::Roof, HostAlign::Custom(10.0));
        assert!((up(&c, id).z - 10f64.to_radians().cos()).abs() < 1e-9);
    }

    #[test]
    fn a_vanished_face_keeps_the_last_pose() {
        let (mut p, id, roof) = roof_setup(HostType::Face, HostAlign::Perpendicular);
        let tilt = p.tilts[&id];
        let before = position(&p, id);
        p.delete(&[roof]);
        p.sync_hosts();
        assert!(p.hosting.is_empty());
        assert_eq!((p.tilts[&id], position(&p, id)), (tilt, before));
        p.delete(&[id]);
        assert!(p.tilts.is_empty());
        // 예전 파일에는 자세 항목이 없다.
        let text = serde_json::to_string(&Project::new()).unwrap();
        assert!(!text.contains("tilts") && serde_json::from_str::<Project>(&text).unwrap().tilts.is_empty());
    }

    #[test]
    fn roof_hosts_follow_the_slope() {
        let (mut p, id, _) = setup(HostType::Roof);
        let level = p.levels[0].id;
        let t = p.types.iter().find(|t| t.category == Category::Roof).unwrap().id;
        let points = vec![v(0.0, 0.0), v(8000.0, 0.0), v(8000.0, 6000.0), v(0.0, 6000.0)];
        let roof = p.add(t, Kind::Roof { level, offset: 3000.0, points, slope: 30.0, gables: vec![] });
        p.attach_host(id, roof).unwrap();
        let low = position(&p, id).1;
        p.apply_edit(|p| p.move_joined(&[id], v(0.0, 1200.0)));
        let high = position(&p, id).1;
        let rise = 1200.0 * 30f64.to_radians().tan();
        assert!((high - low - rise).abs() < 1.0, "{low} {high}");
    }
}
