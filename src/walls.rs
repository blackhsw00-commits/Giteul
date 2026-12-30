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

impl Project {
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
            out.extend(segments);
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
}
