//! 호스트 기반 패밀리. 객체의 위치·높이·방향을 호스트에 대한 상대값으로 기억하고,
//! 호스트가 바뀌면 다시 계산한다. 객체를 직접 옮기면 호스트 위에 다시 붙인다.

use crate::i18n::{tr, trf};
use crate::model::{Category, Kind, Project};
use glam::DVec2;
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
        self.prisms().iter().filter(|s| s.owner == host).flat_map(|s| s.triangles()).filter_map(|(_, t)| height_at(t, at)).fold(
            None,
            |found, z| {
                let (top, bottom) = found.unwrap_or((z, z));
                Some((f64::max(top, z), f64::min(bottom, z)))
            },
        )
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
            Hosting { host, u: d.x, v: d.y, turn: angle - axis.0, axis: Some(axis), ..Default::default() }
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
            let z = if kind == HostType::Ceiling { bottom - max_z } else { top - min_z };
            (level, at, z, h.turn + base)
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
                self.hosting.remove(&id);
                continue;
            }
            let mut h = h;
            if kind != HostType::Wall {
                let now = self.frame(h.host);
                let (old, length) = h.axis.unwrap_or((0.0, f64::NAN));
                // 회전·이동이 아니라 모양을 고친 것이면 객체의 모델상 방향을 유지한다.
                if h.axis != Some(now) && !((length - now.1).abs() < 0.5) {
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
                    (next.u, next.v, next.turn) = (d.x, d.y, angle - base);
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
