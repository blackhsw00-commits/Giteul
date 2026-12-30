//! 평면에 그리는 벽의 층 선과 마감층 감싸기 (화면 코드와 분리).

use crate::Curve;
use crate::graphics::Detail;
use crate::model::*;
use glam::DVec2;

/// 선분에서 축 방향 구간 [lo, hi]를 뺀 나머지
fn cut(segments: Vec<[DVec2; 2]>, along: impl Fn(DVec2) -> f64, lo: f64, hi: f64) -> Vec<[DVec2; 2]> {
    let mut out = Vec::new();
    for [a, b] in segments {
        let (s, t) = (along(a), along(b));
        let (first, last, s, t) = if s <= t { (a, b, s, t) } else { (b, a, t, s) };
        if t <= lo || s >= hi || t - s < 1e-6 {
            out.push([first, last]);
            continue;
        }
        let at = |x: f64| first.lerp(last, (x - s) / (t - s));
        if s < lo {
            out.push([first, at(lo)]);
        }
        if t > hi {
            out.push([at(hi), last]);
        }
    }
    out
}

/// T·십자 결합: 이 벽의 어느 면(1 왼쪽, -1 오른쪽)에 어느 축 구간이 열리는지와 이어지는 골조 선
pub struct Junction {
    pub side: f64,
    pub lo: f64,
    pub hi: f64,
    pub lines: Vec<[DVec2; 2]>,
}

impl Project {
    /// 직선 벽에 다른 직선 벽의 끝이 맞닿거나(T), 우선순위가 낮은 벽이 가로지르는(십자) 곳
    pub fn junctions(&self, id: u64) -> Vec<Junction> {
        let mut out = Vec::new();
        let (Some(shape), Some(e)) = (self.wall_shape(id).filter(|s| !s.curve.is_arc()), self.element(id)) else { return out };
        let (Some((z0, z1)), Some(t)) = (self.wall_z(id), self.ty(e.type_id)) else { return out };
        let (origin, axis) = (shape.curve.a, shape.tangent(0.0));
        let normal = axis.perp();
        let finish = |t: &FamilyType, first: bool| {
            let l = if first { t.layers.first() } else { t.layers.last() };
            l.filter(|l| l.function == 3 && t.layers.len() > 1).map_or(0.0, |l| l.thickness)
        };
        for o in &self.elements {
            let Kind::Wall { a, b, .. } = o.kind else { continue };
            if o.id == id {
                continue;
            }
            let (Some(s), Some((oz0, oz1)), Some(ot)) =
                (self.wall_shape(o.id).filter(|s| !s.curve.is_arc()), self.wall_z(o.id), self.ty(o.type_id))
            else {
                continue;
            };
            let dir = s.tangent(0.0);
            let sine = axis.perp_dot(dir);
            if sine.abs() < 0.2 || oz1.min(z1) - oz0.max(z0) <= 0.5 || t.family == CURTAIN || ot.family == CURTAIN {
                continue;
            }
            let u = (s.curve.a - origin).perp_dot(dir) / sine;
            if u <= shape.half + 1.0 || u >= shape.length - shape.half - 1.0 {
                continue;
            }
            // 상대 골조의 두 선: 가운데 선에서의 거리
            let core = [s.half - finish(ot, true), -(s.half - finish(ot, false))];
            // 이 벽 골조 면까지의 거리 (side 쪽)
            let reach = |side: f64| shape.half - finish(t, side > 0.0);
            let mut push = |side: f64| {
                let mut along = Vec::new();
                let mut lines = Vec::new();
                for offset in core {
                    let base = s.curve.a + dir.perp() * offset;
                    let meet = |distance: f64| {
                        let w = ((origin + normal * distance * side) - base).dot(normal) / dir.dot(normal);
                        base + dir * w
                    };
                    let (face, inner) = (meet(shape.half), meet(reach(side)));
                    along.push((face - origin).dot(axis));
                    if reach(side) < shape.half - 0.1 {
                        lines.push([face, inner]);
                    }
                }
                out.push(Junction { side, lo: along[0].min(along[1]), hi: along[0].max(along[1]), lines });
            };
            // 끝이 이 벽의 가운데 선에 닿으면 T
            let end = [(a, 1.0), (b, -1.0)].into_iter().find(|(p, _)| shape.curve.project(*p).1 < 1.0);
            if let Some((_, forward)) = end {
                push((dir * forward).dot(normal).signum());
            } else if self.join_priority(o.id) < self.join_priority(id) {
                let v = (s.curve.a - origin).perp_dot(axis) / sine;
                if v > shape.half + 1.0 && v < s.length - shape.half - 1.0 {
                    push(1.0);
                    push(-1.0);
                }
            }
        }
        out
    }

    /// 벽의 한 면(side 1 왼쪽, -1 오른쪽) 외곽선. 결합부에서는 열어 둔다.
    pub fn face_segments(&self, id: u64, sections: &[[DVec2; 2]], side: f64) -> Vec<[DVec2; 2]> {
        let index = usize::from(side < 0.0);
        let mut segments: Vec<[DVec2; 2]> = sections.windows(2).map(|w| [w[0][index], w[1][index]]).collect();
        if let Some(shape) = self.wall_shape(id).filter(|s| !s.curve.is_arc()) {
            let (origin, axis) = (shape.curve.a, shape.tangent(0.0));
            for j in self.junctions(id).iter().filter(|j| j.side == side) {
                segments = cut(segments, |p| (p - origin).dot(axis), j.lo, j.hi);
            }
        }
        segments
    }

    /// 벽의 층 경계 선분. 유형에서 감싸기를 켜면 개구부와 자유 끝에서 마감층이 감싼다 (직선 벽).
    pub fn layer_segments(&self, id: u64, cut_z: f64, detail: Detail) -> Vec<[DVec2; 2]> {
        let Some(e) = self.element(id) else { return vec![] };
        let (Some(t), Some(shape), Kind::Wall { a, b, .. }) = (self.ty(e.type_id), self.wall_shape(id), &e.kind) else { return vec![] };
        let runs = self.wall_runs(id, &shape, cut_z);
        let total: f64 = t.layers.iter().map(|l| l.thickness).sum();
        let finish = |l: Option<&Layer>| l.filter(|l| l.function == 3).map_or(0.0, |l| l.thickness);
        let (outer, inner) = (finish(t.layers.first()), finish(t.layers.last()));
        let wrap = t.wrap && !shape.curve.is_arc() && t.layers.len() > 1 && total > 0.0 && detail != Detail::Coarse;

        // 감싸는 자리: (축 위치, 벽 안쪽 방향)
        let mut jambs = Vec::new();
        if wrap {
            for (from, to, low, high, _) in self.openings(id) {
                if low <= cut_z && cut_z <= high {
                    jambs.extend([(from, -1.0), (to, 1.0)]);
                }
            }
            for (cap, joint, at, inward) in [(shape.start, *a, 0.0, 1.0), (shape.end, *b, shape.length, -1.0)] {
                let square = (cap[0] - cap[1]).dot(shape.tangent(at)).abs() < 1e-3;
                let joined = self.elements.iter().any(|o| match o.kind {
                    Kind::Wall { a, b, bulge, .. } => o.id != id && Curve { a, b, bulge }.project(joint).1 < 1.0,
                    _ => false,
                });
                if square && !joined {
                    jambs.push((at, inward));
                }
            }
        }

        let (origin, axis) = (shape.curve.a, shape.tangent(0.0));
        let along = |p: DVec2| (p - origin).dot(axis);
        let mut out = Vec::new();
        let junctions = self.junctions(id);
        for share in t.detail_lines(detail) {
            let mut segments: Vec<[DVec2; 2]> = runs
                .iter()
                .flat_map(|run| {
                    let line: Vec<DVec2> = run.iter().map(|c| c[0].lerp(c[1], share)).collect();
                    line.windows(2).map(|w| [w[0], w[1]]).collect::<Vec<_>>()
                })
                .collect();
            // 감싸는 마감보다 안쪽의 선은 감싼 선에서 멈춘다.
            let position = share * total;
            let depth = match () {
                _ if position < outer - 0.1 || position > total - inner + 0.1 => 0.0,
                _ if position <= total / 2.0 => outer,
                _ => inner,
            };
            if depth > 0.0 {
                for &(at, inward) in &jambs {
                    let end = at + depth * inward;
                    segments = cut(segments, along, at.min(end), at.max(end));
                }
            }
            // 다른 벽이 닿는 면의 마감 안쪽 선은 그 벽의 골조 폭만큼 끊는다.
            for j in &junctions {
                let near = if j.side > 0.0 { position <= outer + 0.1 } else { position >= total - inner - 0.1 };
                if near {
                    segments = cut(segments, along, j.lo, j.hi);
                }
            }
            out.extend(segments);
        }

        // 맞닿는 벽의 골조 선을 이 벽의 골조 면까지 잇는다.
        if detail != Detail::Coarse {
            out.extend(junctions.iter().flat_map(|j| j.lines.iter().copied()));
        }

        // 개구부·끝을 감싸는 선
        for &(at, inward) in &jambs {
            let middle = match (outer > 0.0, inner > 0.0) {
                (true, true) => (total / 2.0).clamp(outer, total - inner),
                (true, false) => total,
                _ => 0.0,
            };
            for (depth, from, to) in [(outer, outer, middle), (inner, middle, total - inner)] {
                if depth > 0.0 && to - from > 0.1 {
                    let section = shape.cross_section(at + depth * inward);
                    out.push([section[0].lerp(section[1], from / total), section[0].lerp(section[1], to / total)]);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finishes_wrap_free_ends_only_when_enabled() {
        let mut p = Project::new();
        let t = p.types[0].id;
        let ty = p.types.iter_mut().find(|x| x.id == t).unwrap();
        ty.layers = [(3, 20.0), (0, 150.0), (3, 30.0)].map(|(function, thickness)| Layer { function, thickness }).to_vec();
        ty.thickness = 200.0;
        let level = p.levels[0].id;
        let wall = p.add(
            t,
            Kind::Wall {
                a: DVec2::ZERO,
                b: DVec2::new(3000.0, 0.0),
                location: LocationLine::Center,
                base: level,
                base_offset: 0.0,
                top: WallTop::Unconnected(3000.0),
                bulge: 0.0,
            },
        );
        assert_eq!(p.layer_segments(wall, 1200.0, Detail::Fine).len(), 2);
        p.types.iter_mut().find(|x| x.id == t).unwrap().wrap = true;
        let lines = p.layer_segments(wall, 1200.0, Detail::Fine);
        // 층 선 2개 + 양 끝마다 감싸는 선 2개
        assert_eq!(lines.len(), 6);
        assert!(lines.iter().any(|[a, b]| (a.x - 20.0).abs() < 1e-6 && (b.x - 20.0).abs() < 1e-6));
    }

    #[test]
    fn tee_junction_opens_the_face_over_the_butting_core() {
        let mut p = Project::new();
        let t = p.types[0].id;
        let ty = p.types.iter_mut().find(|x| x.id == t).unwrap();
        ty.layers = [(3, 20.0), (0, 160.0), (3, 20.0)].map(|(function, thickness)| Layer { function, thickness }).to_vec();
        ty.thickness = 200.0;
        let level = p.levels[0].id;
        let mut add = |a: DVec2, b: DVec2| {
            let top = WallTop::Unconnected(3000.0);
            p.add(t, Kind::Wall { a, b, location: LocationLine::Center, base: level, base_offset: 0.0, top, bulge: 0.0 })
        };
        let through = add(DVec2::ZERO, DVec2::new(6000.0, 0.0));
        add(DVec2::new(3000.0, 0.0), DVec2::new(3000.0, 3000.0));
        let j = p.junctions(through);
        assert_eq!((j.len(), j[0].side), (1, 1.0));
        assert!((j[0].lo - 2920.0).abs() < 1e-6 && (j[0].hi - 3080.0).abs() < 1e-6);
    }
}
