//! 룸 경계 찾기와 평면 DXF 내보내기

use crate::model::*;
use glam::DVec2;

/// 벽 끝이 살짝 어긋나도 이어지도록 늘리는 길이
const REACH: f64 = 600.0;

/// 그 레벨 평면에서 점을 둘러싼 벽 안쪽 경계. 닫혀 있지 않으면 None.
/// 색 채우기 색상표
pub const FILL: [[u8; 3]; 10] = [
    [78, 121, 167],
    [242, 142, 43],
    [89, 161, 79],
    [225, 87, 89],
    [176, 122, 161],
    [118, 183, 178],
    [237, 201, 72],
    [255, 157, 167],
    [156, 117, 95],
    [186, 176, 172],
];

/// 그 층의 룸 이름(가나다순)과 색. 같은 이름은 같은 색이다.
pub fn color_scheme(p: &Project, level: u64) -> Vec<(String, [u8; 3])> {
    let names: std::collections::BTreeSet<&str> = p.rooms.iter().filter(|r| r.level == level).map(|r| r.name.as_str()).collect();
    names.into_iter().zip(FILL.iter().cycle()).map(|(n, c)| (n.to_string(), *c)).collect()
}

pub fn room_boundary(p: &Project, level: u64, at: DVec2) -> Option<Vec<DVec2>> {
    let z = p.level(level)?.elevation;
    // (시작, 끝, 반두께)
    let mut lines: Vec<(DVec2, DVec2, f64)> = Vec::new();
    for e in &p.elements {
        let (Some(w), Some((z0, z1))) = (p.wall_shape(e.id), p.wall_z(e.id)) else { continue };
        if z0 > z + 1200.0 || z1 <= z + 1.0 {
            continue;
        }
        let stations = w.curve.stations();
        for (i, s) in stations.windows(2).enumerate() {
            let (mut a, mut b) = (w.point(s[0]), w.point(s[1]));
            let dir = (b - a).normalize_or_zero();
            if i == 0 {
                a -= dir * REACH;
            }
            if i + 2 == stations.len() {
                b += dir * REACH;
            }
            lines.push((a, b, w.half));
        }
    }
    // 교차점에서 나눈다.
    let mut nodes: Vec<DVec2> = Vec::new();
    let mut node = |q: DVec2| match nodes.iter().position(|n| n.distance(q) < 2.0) {
        Some(i) => i,
        None => {
            nodes.push(q);
            nodes.len() - 1
        }
    };
    let mut edges: Vec<(usize, usize, f64)> = Vec::new();
    for (i, &(a, b, half)) in lines.iter().enumerate() {
        let d = b - a;
        let mut cuts = vec![0.0, 1.0];
        for (j, &(c, e, _)) in lines.iter().enumerate() {
            let f = e - c;
            let det = d.perp_dot(f);
            if i == j || det.abs() < 1e-6 {
                continue;
            }
            let (t, u) = ((c - a).perp_dot(f) / det, (c - a).perp_dot(d) / det);
            if (-1e-9..=1.0 + 1e-9).contains(&t) && (-1e-9..=1.0 + 1e-9).contains(&u) {
                cuts.push(t.clamp(0.0, 1.0));
            }
        }
        cuts.sort_by(f64::total_cmp);
        for w in cuts.windows(2) {
            let (m, n) = (node(a + d * w[0]), node(a + d * w[1]));
            if m != n {
                edges.push((m, n, half));
            }
        }
    }
    // 끝이 열린 선분을 없앤다.
    loop {
        let mut degree = vec![0; nodes.len()];
        for e in &edges {
            degree[e.0] += 1;
            degree[e.1] += 1;
        }
        let before = edges.len();
        edges.retain(|e| degree[e.0] > 1 && degree[e.1] > 1);
        if edges.len() == before {
            break;
        }
    }
    // 오른쪽으로 쏜 선이 처음 만나는 변에서 시작해 점이 왼쪽에 있도록 돈다.
    let mut start: Option<(f64, usize, usize)> = None;
    for &(m, n, _) in &edges {
        let (a, b) = (nodes[m], nodes[n]);
        if (a.y > at.y) != (b.y > at.y) {
            let x = a.x + (b.x - a.x) * (at.y - a.y) / (b.y - a.y);
            if x > at.x && start.is_none_or(|s| x < s.0) {
                start = Some(if a.y < b.y { (x, m, n) } else { (x, n, m) });
            }
        }
    }
    let (_, first, second) = start?;
    let (mut from, mut to) = (first, second);
    let mut path: Vec<(usize, f64)> = Vec::new();
    loop {
        let half = edges.iter().find(|e| (e.0, e.1) == (from, to) || (e.1, e.0) == (from, to))?.2;
        path.push((from, half));
        let incoming = (nodes[to] - nodes[from]).to_angle();
        // 가장 크게 왼쪽으로 꺾는 변 (되돌아가기는 마지막 선택)
        let next = edges
            .iter()
            .filter_map(|e| {
                if e.0 == to {
                    Some(e.1)
                } else if e.1 == to {
                    Some(e.0)
                } else {
                    None
                }
            })
            .max_by(|&x, &y| {
                let turn = |n: usize| {
                    if n == from {
                        return -10.0;
                    }
                    let a = (nodes[n] - nodes[to]).to_angle() - incoming;
                    (a + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI
                };
                turn(x).total_cmp(&turn(y))
            })?;
        (from, to) = (to, next);
        if (from, to) == (first, second) {
            break;
        }
        if path.len() > edges.len() * 2 {
            return None;
        }
    }
    // 각 변을 반두께만큼 안으로 옮기고 모서리를 다시 구한다.
    let n = path.len();
    let shifted: Vec<(DVec2, DVec2)> = (0..n)
        .map(|i| {
            let (a, b) = (nodes[path[i].0], nodes[path[(i + 1) % n].0]);
            let dir = (b - a).normalize_or_zero();
            (a + dir.perp() * path[i].1, dir)
        })
        .collect();
    let corners: Vec<DVec2> = (0..n)
        .map(|i| {
            let ((a, d), (c, f)) = (shifted[(i + n - 1) % n], shifted[i]);
            let det = d.perp_dot(f);
            if det.abs() < 1e-3 { c } else { a + d * ((c - a).perp_dot(f) / det) }
        })
        .collect();
    (polygon_area(&corners) > 1.0 && point_in_polygon(at, &corners)).then_some(corners)
}

/// 평면을 DXF(R12)로 바꾼다. 단위는 mm.
pub fn plan_dxf(p: &Project, level: u64) -> String {
    let mut out = String::from("0\nSECTION\n2\nENTITIES\n");
    // 좌표는 IFC와 같은 측량 좌표로 쓴다.
    let at_survey = p.location;
    let line = |out: &mut String, layer: &str, a: DVec2, b: DVec2| {
        let (a, b) = (at_survey.survey(a), at_survey.survey(b));
        out.push_str(&format!("0\nLINE\n8\n{layer}\n10\n{:.3}\n20\n{:.3}\n11\n{:.3}\n21\n{:.3}\n", a.x, a.y, b.x, b.y));
    };
    let text = |out: &mut String, layer: &str, at: DVec2, value: &str| {
        let (at, angle) = (at_survey.survey(at), at_survey.angle);
        out.push_str(&format!("0\nTEXT\n8\n{layer}\n10\n{:.3}\n20\n{:.3}\n40\n200\n50\n{angle:.3}\n1\n{value}\n", at.x, at.y));
    };
    let Some(z) = p.level(level).map(|l| l.elevation) else { return out };
    for s in p.prisms() {
        // 절단 높이에 걸치거나 그 아래 레벨에 놓인 것
        if s.z0 > z + 1200.0 || s.z1 < z - 1.0 || s.category == Category::Roof {
            continue;
        }
        let layer = match s.category {
            Category::Wall => "A-WALL",
            Category::Door => "A-DOOR",
            Category::Window => "A-GLAZ",
            Category::Floor => "A-FLOR",
            Category::Column => "A-COLS",
            Category::Beam => "S-BEAM",
            Category::Stair => "A-STRS",
            Category::Railing => "A-RAIL",
            Category::Ceiling => "A-CLNG",
            _ => "A-FURN",
        };
        for i in 0..s.poly.len() {
            line(&mut out, layer, s.poly[i], s.poly[(i + 1) % s.poly.len()]);
        }
    }
    for g in &p.grids {
        line(&mut out, "S-GRID", g.a, g.b);
        text(&mut out, "S-GRID", g.a, &g.name);
    }
    for d in p.dimensions.iter().filter(|d| d.level == level) {
        for [from, to] in d.segments() {
            line(&mut out, "A-ANNO-DIMS", from, to);
        }
        let (at, label) = d.label();
        text(&mut out, "A-ANNO-DIMS", at, &label);
    }
    for r in p.regions.iter().filter(|r| r.level == level) {
        for w in r.outline().windows(2) {
            line(&mut out, "A-ANNO-REGN", w[0], w[1]);
        }
        for [a, b] in r.hatch(200.0) {
            line(&mut out, "A-ANNO-REGN", a, b);
        }
    }
    for r in p.rooms.iter().filter(|r| r.level == level) {
        let area = room_boundary(p, level, r.position).map_or(0.0, |b| polygon_area(&b) / 1e6);
        text(&mut out, "A-AREA", r.tag_at(), &format!("{} {area:.2} m2", r.name));
    }
    out + "0\nENDSEC\n0\nEOF\n"
}

/// 3D 형상을 OBJ로 바꾼다. 단위는 m, Y가 위.
pub fn obj(p: &Project) -> String {
    let mut out = String::from("# Giteul\n");
    let mut n = 1;
    let mut owner = None;
    for s in p.prisms() {
        if owner != Some(s.owner) {
            owner = Some(s.owner);
            out.push_str(&format!("o {}_{}\n", s.category.english(), s.owner));
        }
        for (_, triangle) in s.triangles() {
            // 넓이가 없는 삼각형은 뺀다 (지붕 마루 등).
            if (triangle[1] - triangle[0]).cross(triangle[2] - triangle[0]).length() < 1.0 {
                continue;
            }
            for v in triangle {
                out.push_str(&format!("v {:.4} {:.4} {:.4}\n", v.x / 1000.0, v.z / 1000.0, -v.y / 1000.0));
            }
            out.push_str(&format!("f {} {} {}\n", n, n + 1, n + 2));
            n += 3;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn plan_dxf_uses_survey_coordinates() {
        let mut p = crate::model::Project::new();
        p.grids.clear();
        let level = p.levels[0].id;
        p.add_room(level, glam::DVec2::new(1000.0, 0.0));
        p.location = crate::model::Location { east: 5000.0, north: 7000.0, elevation: 0.0, angle: 90.0 };
        let out = super::plan_dxf(&p, level);
        assert!(out.contains("10\n5000.000\n20\n8000.000") && out.contains("50\n90.000"), "{out}");
    }

    use super::*;

    #[test]
    fn rooms_with_the_same_name_share_a_color() {
        let mut p = Project::new();
        let level = p.levels[0].id;
        for name in ["B", "A", "B"] {
            let id = p.take_id();
            p.rooms.push(crate::model::Room { id, level, name: name.into(), position: DVec2::ZERO, tag: DVec2::ZERO });
        }
        let scheme = color_scheme(&p, level);
        assert_eq!(scheme.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), ["A", "B"]);
        assert_ne!(scheme[0].1, scheme[1].1);
    }

    #[test]
    fn room_area_inside_wall_faces() {
        // 8000 x 6000 중심선, 두께 200
        let p = crate::sample_project();
        let level = p.levels[0].id;
        let b = room_boundary(&p, level, DVec2::new(1000.0, 1000.0)).expect("closed room");
        assert!((polygon_area(&b) / 1e6 - 7.8 * 5.8).abs() < 0.01, "{}", polygon_area(&b) / 1e6);
        assert!(room_boundary(&p, level, DVec2::new(20000.0, 0.0)).is_none());
    }

    #[test]
    fn obj_has_faces() {
        let text = obj(&crate::sample_project());
        assert!(text.contains("o Wall_") && text.lines().filter(|l| l.starts_with("f ")).count() > 100);
    }

    #[test]
    fn dxf_has_wall_lines() {
        let p = crate::sample_project();
        let dxf = plan_dxf(&p, p.levels[0].id);
        assert!(dxf.contains("A-WALL") && dxf.ends_with("EOF\n"));
    }
}
