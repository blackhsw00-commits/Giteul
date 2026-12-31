//! 시트: 평면·입면·단면을 축척에 맞춰 종이에 배치하고 PDF로 내보낸다.
//! 좌표는 종이 위 mm, 원점은 왼쪽 아래.

use crate::model::*;
use glam::{DVec2, DVec3};

pub enum Prim {
    /// 채움(0=검정, 1=흰색)과 외곽선 여부
    Polygon(Vec<DVec2>, Option<f64>),
    Line(DVec2, DVec2, f64),
    /// 가운데 정렬 글자 (위치, 글자 높이 mm, 내용)
    Text(DVec2, f64, String),
    /// 외곽선 없는 색 채움 (룸 색 채우기와 범례)
    Fill(Vec<DVec2>, [u8; 3]),
    /// 이후 선과 외곽선의 색(RGB)과 두께 배율
    Pen([u8; 3], f64),
}

const PLAIN: Prim = Prim::Pen([0, 0, 0], 1.0);

/// 자르기 영역 밖의 그림을 잘라 낸다.
fn cropped(prims: Vec<Prim>, crop: Option<[DVec2; 2]>) -> Vec<Prim> {
    let Some([a, b]) = crop else { return prims };
    let (lo, hi) = (a.min(b), a.max(b));
    let inside = |q: DVec2| q.cmpge(lo).all() && q.cmple(hi).all();
    prims
        .into_iter()
        .filter_map(|prim| match prim {
            Prim::Polygon(points, fill) => {
                let mut points = points;
                for (axis, limit, sign) in [(0, lo.x, 1.0), (0, hi.x, -1.0), (1, lo.y, 1.0), (1, hi.y, -1.0)] {
                    let keep = |q: DVec2| (q[axis] - limit) * sign >= 0.0;
                    let mut out = Vec::new();
                    for i in 0..points.len() {
                        let (from, to) = (points[i], points[(i + 1) % points.len()]);
                        if keep(from) {
                            out.push(from);
                        }
                        if keep(from) != keep(to) {
                            out.push(from.lerp(to, (limit - from[axis]) / (to[axis] - from[axis])));
                        }
                    }
                    points = out;
                }
                (points.len() >= 3).then_some(Prim::Polygon(points, fill))
            }
            Prim::Line(from, to, width) => {
                let d = to - from;
                let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
                for (p, q) in [(-d.x, from.x - lo.x), (d.x, hi.x - from.x), (-d.y, from.y - lo.y), (d.y, hi.y - from.y)] {
                    if p == 0.0 {
                        if q < 0.0 {
                            return None;
                        }
                    } else if p < 0.0 {
                        t0 = t0.max(q / p);
                    } else {
                        t1 = t1.min(q / p);
                    }
                }
                (t0 <= t1).then(|| Prim::Line(from + d * t0, from + d * t1, width))
            }
            Prim::Text(at, height, text) => inside(at).then_some(Prim::Text(at, height, text)),
            Prim::Fill(points, color) => match cropped(vec![Prim::Polygon(points, None)], crop).pop() {
                Some(Prim::Polygon(points, _)) => Some(Prim::Fill(points, color)),
                _ => None,
            },
            pen @ Prim::Pen(..) => Some(pen),
        })
        .collect()
}

/// 뷰에 보이지 않는 객체: 끈 분류, 공정 필터, 뷰 필터의 숨김
fn view_hidden(p: &Project, key: &str) -> std::collections::HashSet<u64> {
    let phase = p.view_settings.get(key).map(|v| v.phase).unwrap_or_default();
    let mut hidden: std::collections::HashSet<u64> = p.elements.iter().filter(|e| p.hidden_in(key, e)).map(|e| e.id).collect();
    hidden.extend(p.hidden_by_phase(phase));
    hidden.extend(p.hidden_by_filters(key));
    hidden
}

/// 뷰에서 객체의 선 색: 뷰 필터, 공정, 분류 설정 순
fn view_colors<'a>(p: &'a Project, key: &str) -> impl Fn(u64) -> Option<[u8; 3]> + use<'a> {
    let phase = p.view_settings.get(key).map(|v| v.phase).unwrap_or_default();
    let graphics = p.graphics_of(key);
    let filtered = p.filter_colors(key);
    move |id| {
        filtered
            .get(&id)
            .copied()
            .or_else(|| phase.tint(p.phase_of(id)))
            .or_else(|| p.element(id).and_then(|e| graphics.line(p.category_of(e)).color))
    }
}

/// 일람표 뷰의 표
fn table_of(p: &Project, view: SheetView) -> Option<crate::schedule::Table> {
    match view {
        SheetView::Schedule(c) => Some(crate::schedule::schedule(p, c)),
        SheetView::RoomSchedule => Some(crate::schedule::rooms(p)),
        SheetView::Takeoff => Some(crate::schedule::materials(p)),
        _ => None,
    }
}

/// 표를 종이 위에 그린다(축척 없음). middle은 표의 중심. 돌려주는 값은 표가 차지하는 영역
fn table_drawing(table: &crate::schedule::Table, title: String, middle: DVec2, out: &mut Vec<Prim>) -> (DVec2, DVec2) {
    const ROW: f64 = 6.0;
    const HEIGHT: f64 = 2.5;
    // PDF의 영문 글꼴로 나오도록 위 첨자를 숫자로 쓴다.
    let plain = |s: &str| s.replace('²', "2").replace('³', "3");
    let width_of = |s: &str| s.chars().map(advance).sum::<f64>() * HEIGHT * 1.4;
    let header: Vec<String> = table.headers.iter().map(|h| plain(h)).collect();
    let lines: Vec<&[String]> =
        std::iter::once(header.as_slice()).chain(table.rows.iter().map(|r| r.1.as_slice())).chain([table.total.as_slice()]).collect();
    let widths: Vec<f64> =
        (0..header.len()).map(|i| lines.iter().filter_map(|l| l.get(i)).map(|c| width_of(c)).fold(8.0, f64::max) * 1.15 + 4.0).collect();
    let size = DVec2::new(widths.iter().sum(), ROW * lines.len() as f64);
    let (lo, hi) = (middle - size / 2.0, middle + size / 2.0);
    out.push(PLAIN);
    for i in 0..=lines.len() {
        let y = hi.y - ROW * i as f64;
        out.push(Prim::Line(DVec2::new(lo.x, y), DVec2::new(hi.x, y), if i == 1 { 0.35 } else { 0.13 }));
    }
    let mut x = lo.x;
    for (i, width) in widths.iter().enumerate() {
        out.push(Prim::Line(DVec2::new(x, lo.y), DVec2::new(x, hi.y), 0.13));
        for (row, line) in lines.iter().enumerate() {
            if let Some(cell) = line.get(i).filter(|c| !c.is_empty()) {
                // 글자는 가운데 정렬이므로 왼쪽에서 폭의 절반만큼 옮긴다.
                out.push(Prim::Text(DVec2::new(x + 2.0 + width_of(cell) / 2.0, hi.y - ROW * (row as f64 + 0.5)), HEIGHT, cell.clone()));
            }
        }
        x += width;
    }
    out.push(Prim::Line(DVec2::new(x, lo.y), DVec2::new(x, hi.y), 0.13));
    out.push(Prim::Text(DVec2::new(middle.x, hi.y + 5.0), 3.5, title));
    (lo, hi)
}

/// 모델 좌표를 뷰 평면의 좌표로 바꾼 그림. 먼 것부터 그린다.
fn view_drawing(p: &Project, view: SheetView) -> Vec<Prim> {
    match view {
        SheetView::Schedule(_) | SheetView::RoomSchedule | SheetView::Takeoff => vec![],
        SheetView::Plan(level) => cropped(plan(p, level, 0), p.plan_settings(level, 0).crop),
        SheetView::PlanCopy(level, id) => cropped(plan(p, level, id), p.plan_settings(level, id).crop),
        SheetView::Elevation(i) => {
            // 0=남, 1=동, 2=북, 3=서에서 바라본다.
            let right = [DVec2::X, DVec2::Y, -DVec2::X, -DVec2::Y][i % 4];
            projected(p, &format!("elev{}", i % 4), DVec2::ZERO, right, None)
        }
        SheetView::Section(id) => match p.sections.iter().find(|s| s.id == id) {
            Some(s) => {
                let right = (s.b - s.a).normalize_or(DVec2::X);
                projected(p, &format!("sec{id}"), s.a, right, Some(s.a.distance(s.b)))
            }
            None => vec![],
        },
    }
}

fn plan(p: &Project, level: u64, variant: u64) -> Vec<Prim> {
    let Some(z) = p.level(level).map(|l| l.elevation) else { return vec![] };
    let cut_z = z + p.plan_settings(level, variant).cut;
    let key = format!("plan{level}-{variant}");
    let graphics = p.graphics_of(&key);
    let color = view_colors(p, &key);
    let pen = |id: u64| {
        let style = p.element(id).map(|e| graphics.line(p.category_of(e)));
        Prim::Pen(color(id).unwrap_or([0, 0, 0]), style.and_then(|s| s.weight).map_or(1.0, f64::from))
    };
    // 뷰에서 보이지 않는 객체는 시트에도 그리지 않는다.
    let hidden = view_hidden(p, &key);
    let mut prisms: Vec<Prism> = p
        .view_prisms()
        .into_iter()
        .filter(|s| !hidden.contains(&s.owner))
        .filter(|s| s.z0 <= cut_z && s.z1 >= z - 1.0 && !matches!(s.category, Category::Roof | Category::Ceiling))
        .collect();
    prisms.sort_by(|a, b| a.z1.total_cmp(&b.z1));
    let cut = |id: u64| p.holes_of(id).next().is_some();
    let mut out: Vec<Prim> = prisms
        .iter()
        .filter(|s| s.category != Category::Wall)
        .flat_map(|s| {
            let mut list = vec![pen(s.owner)];
            if s.posts.is_none() {
                list.push(Prim::Polygon(s.poly.clone(), Some(if cut(s.owner) { 1.0 + 1e-9 } else { 1.0 })));
            } else {
                // 보이드로 나뉜 조각은 이음선을 뺀 외곽선만 긋는다.
                let n = s.poly.len();
                list.extend((0..n).filter(|&i| s.draws_edge(i)).map(|i| Prim::Line(s.poly[i], s.poly[(i + 1) % n], 0.25)));
            }
            list
        })
        .collect();
    for e in &p.elements {
        let Kind::Floor { level: l, points, .. } = &e.kind else { continue };
        if *l != level || !cut(e.id) || hidden.contains(&e.id) {
            continue;
        }
        out.push(pen(e.id));
        out.extend(p.floor_outline(e.id, points).into_iter().map(|[a, b]| Prim::Line(a, b, 0.25)));
    }
    for e in &p.elements {
        let Kind::Floor { level: l, points, .. } = &e.kind else { continue };
        let Some(t) = p.ty(e.type_id).filter(|t| t.category == Category::Ceiling) else { continue };
        if *l != level || hidden.contains(&e.id) {
            continue;
        }
        // 그리드는 다른 선보다 연하게 긋는다.
        out.push(Prim::Pen([170, 170, 170], 1.0));
        out.extend(p.grid_lines(points, t.grid).into_iter().map(|[a, b]| Prim::Line(a, b, 0.09)));
    }
    // 룸 색 채우기는 바닥 위, 벽 아래에 옅게 칠한다.
    if p.plan_settings(level, variant).color_fill {
        let scheme = crate::annotate::color_scheme(p, level);
        for r in p.rooms.iter().filter(|r| r.level == level && !hidden.contains(&r.id)) {
            let Some(boundary) = crate::annotate::room_boundary(p, level, r.position) else { continue };
            if let Some((_, color)) = scheme.iter().find(|s| s.0 == r.name) {
                let pale = color.map(|v| (f64::from(v) * 0.35 + 255.0 * 0.65).round() as u8);
                out.extend(triangulate(&boundary).into_iter().map(|t| Prim::Fill(t.to_vec(), pale)));
            }
        }
    }
    // 벽은 이음선이 없도록 전체 외곽을 칠한다. 개구부는 위에 다시 그린다.
    for e in &p.elements {
        if let (Some(w), Some((z0, z1)), false) = (p.wall_shape(e.id), p.wall_z(e.id), hidden.contains(&e.id)) {
            if z0 <= cut_z && z1 > z + 1.0 {
                out.push(pen(e.id));
                for run in p.wall_runs(e.id, &w, cut_z) {
                    let ring = run.iter().map(|c| c[1]).chain(run.iter().rev().map(|c| c[0])).collect();
                    out.push(Prim::Polygon(ring, Some(0.75)));
                }
                out.extend(p.layer_segments(e.id, cut_z, graphics.detail).into_iter().map(|[a, b]| Prim::Line(a, b, 0.09)));
                for (from, to, low, _, _) in p.openings(e.id) {
                    if low <= cut_z {
                        let ([a, b], [c, d]) = (w.cross_section(from), w.cross_section(to));
                        out.push(Prim::Polygon(vec![a, c, d, b], Some(1.0)));
                    }
                }
            }
        }
    }
    out.extend(
        prisms
            .iter()
            .filter(|s| matches!(s.category, Category::Door | Category::Window))
            .flat_map(|s| [pen(s.owner), Prim::Polygon(s.poly.clone(), Some(1.0))]),
    );
    // 문 열림 표시
    for e in &p.elements {
        let Kind::Opening { host, along, flip, hand, .. } = e.kind else { continue };
        let (Some(w), Some((z0, z1)), Some(t)) = (p.wall_shape(host), p.wall_z(host), p.ty(e.type_id)) else { continue };
        if hidden.contains(&e.id) || hidden.contains(&host) || t.category != Category::Door || z0 > cut_z || z1 <= z + 1.0 {
            continue;
        }
        let normal = w.normal(along);
        let side = if flip { -1.0 } else { 1.0 };
        let l = w.point(along) - w.tangent(along) * (t.width / 2.0);
        let r = w.point(along) + w.tangent(along) * (t.width / 2.0);
        let (hinge, other) = if hand { (r, l) } else { (l, r) };
        let h = hinge + normal * w.half * side;
        let closed = other + normal * w.half * side - h;
        let open = normal * side * t.width;
        out.push(pen(e.id));
        out.push(Prim::Line(h, h + open, 0.25));
        let turn = closed.angle_to(open);
        let at = |i: usize| h + DVec2::from_angle(turn * i as f64 / 16.0).rotate(closed);
        out.extend((0..16).map(|i| Prim::Line(at(i), at(i + 1), 0.1)));
    }
    out.push(PLAIN);
    for u in p.underlays.iter().filter(|u| u.level == level) {
        out.extend(u.lines.iter().map(|[a, b]| Prim::Line(*a, *b, 0.09)));
    }
    for l in p.lines.iter().filter(|l| !l.reference && l.level == level) {
        out.push(Prim::Line(l.a, l.b, 0.13));
    }
    for r in p.regions.iter().filter(|r| r.level == level) {
        out.extend(r.hatch(200.0).into_iter().map(|[a, b]| Prim::Line(a, b, 0.09)));
        out.extend(r.outline().windows(2).map(|w| Prim::Line(w[0], w[1], 0.18)));
    }
    for s in p.spots.iter().filter(|s| s.level == level) {
        out.push(Prim::Text(s.position, 2.5, format!("{:+.3}", p.spot_height(level, s.position) / 1000.0)));
    }
    for n in p.notes.iter().filter(|n| n.level == level) {
        out.push(Prim::Text(n.position, n.height / 100.0, n.text.clone()));
    }
    if p.tags {
        for (_, at, mark) in p.opening_tags(level) {
            out.push(Prim::Text(at, 2.5, mark));
        }
    }
    for g in &p.grids {
        out.push(Prim::Line(g.a, g.b, 0.1));
        out.push(Prim::Text(g.a, 3.5, g.name.clone()));
    }
    for d in p.dimensions.iter().filter(|d| d.level == level) {
        for [from, to] in d.segments() {
            out.push(Prim::Line(from, to, 0.1));
        }
        // 글자는 치수선 위(세로 치수는 왼쪽)에 쓴다.
        let along = d.segments().first().map_or(DVec2::X, |[a, b]| (*b - *a).normalize_or(DVec2::X));
        let mut side = along.perp();
        if side.y < -0.01 || (side.y.abs() <= 0.01 && side.x > 0.0) {
            side = -side;
        }
        let (at, label) = d.label();
        out.push(Prim::Text(at + side * (250.0 * side.y.abs() + 800.0 * side.x.abs()), 2.5, label));
    }
    for r in p.rooms.iter().filter(|r| r.level == level) {
        // 태그를 룸 위치에서 옮겼으면 지시선을 긋는다.
        if r.tag.length() > 500.0 {
            out.push(Prim::Line(r.position, r.tag_at(), 0.09));
        }
        out.push(Prim::Text(r.tag_at(), 3.0, r.name.clone()));
        if let Some(boundary) = crate::annotate::room_boundary(p, level, r.position) {
            // PDF의 영문 글꼴로 나오도록 m2로 쓴다.
            let area = polygon_area(&boundary) / 1e6;
            out.push(Prim::Text(r.tag_at() - DVec2::new(0.0, 500.0), 2.5, format!("{area:.2} m2")));
        }
    }
    out
}

/// 한 평면의 삼각형 변 중에서 한 번만 덮인 구간이 외곽선이다. 대각선과 조각 이음선은 두 번 덮인다.
fn outline(edges: &[(DVec2, DVec2)]) -> Vec<(DVec2, DVec2)> {
    // 같은 직선 위의 변끼리: (방향, 원점에서의 거리)
    let mut lines: std::collections::BTreeMap<(i64, i64, i64), (DVec2, DVec2, Vec<(f64, f64)>)> = Default::default();
    for &(a, b) in edges {
        let mut d = (b - a).normalize_or_zero();
        if d.x < -1e-6 || (d.x.abs() <= 1e-6 && d.y < 0.0) {
            d = -d;
        }
        let offset = d.perp().dot(a);
        let line = lines.entry(((d.x * 1000.0).round() as i64, (d.y * 1000.0).round() as i64, offset.round() as i64)).or_insert((
            d,
            d.perp() * offset,
            vec![],
        ));
        let (s, t) = (a.dot(line.0), b.dot(line.0));
        line.2.push((s.min(t), s.max(t)));
    }
    let mut out = Vec::new();
    for (d, base, spans) in lines.into_values() {
        let mut marks: Vec<(f64, i32)> = spans.iter().flat_map(|s| [(s.0, 1), (s.1, -1)]).collect();
        marks.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut cover = 0;
        for pair in marks.windows(2) {
            cover += pair[0].1;
            if cover == 1 && pair[1].0 - pair[0].0 > 1.0 {
                out.push((base + d * pair[0].0, base + d * pair[1].0));
            }
        }
    }
    out
}

/// 면을 먼 것부터 흰색으로 덮어 가려진 선을 지운다. length가 있으면 단면.
fn projected(p: &Project, key: &str, origin: DVec2, right: DVec2, length: Option<f64>) -> Vec<Prim> {
    let graphics = p.graphics_of(key);
    let hidden = view_hidden(p, key);
    let color = view_colors(p, key);
    // 선 설정이 있는 분류만 따로 묶어 그 색·두께로 그린다.
    let style = |owner: u64| {
        let Some(e) = p.element(owner) else { return ([0u8; 3], 1000u64) };
        let line = graphics.line(p.category_of(e));
        (color(owner).unwrap_or([0, 0, 0]), line.weight.map_or(1000, |w| (w * 1000.0).round() as u64))
    };
    // depth: 보는 방향으로 멀어지는 거리
    let forward = right.perp();
    // 같은 평면의 삼각형을 한 묶음으로: (깊이 합, 삼각형)
    type Key = (([u8; 3], u64), [i64; 4]);
    let mut planes: std::collections::BTreeMap<Key, (f64, Vec<Vec<DVec2>>)> = Default::default();
    for s in p.view_prisms().into_iter().filter(|s| !hidden.contains(&s.owner)) {
        for (_, triangle) in s.triangles() {
            let depth = |v: DVec3| (v.truncate() - origin).dot(forward);
            let d: Vec<f64> = triangle.iter().map(|v| depth(*v)).collect();
            // 단면에서는 절단면 뒤쪽만 보인다.
            if length.is_some() && d.iter().all(|d| *d < -1.0) {
                continue;
            }
            let flat: Vec<DVec2> = triangle.iter().map(|v| DVec2::new((v.truncate() - origin).dot(right), v.z)).collect();
            if (flat[1] - flat[0]).perp_dot(flat[2] - flat[0]).abs() < 1.0 {
                continue;
            }
            let mut n = (triangle[1] - triangle[0]).cross(triangle[2] - triangle[0]).normalize();
            if n.to_array().into_iter().find(|v| v.abs() > 1e-3).is_some_and(|v| v < 0.0) {
                n = -n;
            }
            let key = [
                (n.x * 1000.0).round() as i64,
                (n.y * 1000.0).round() as i64,
                (n.z * 1000.0).round() as i64,
                n.dot(triangle[0]).round() as i64,
            ];
            let group = planes.entry((style(s.owner), key)).or_default();
            group.0 += d.iter().sum::<f64>() / 3.0;
            group.1.push(flat);
        }
    }
    let mut groups: Vec<(f64, ([u8; 3], u64), Vec<Vec<DVec2>>)> =
        planes.into_iter().map(|((style, _), (sum, f))| (sum / f.len() as f64, style, f)).collect();
    groups.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out = Vec::new();
    for (_, (color, width), faces) in groups {
        out.push(Prim::Pen(color, width as f64 / 1000.0));
        let edges: Vec<(DVec2, DVec2)> = faces.iter().flat_map(|f| (0..3).map(|k| (f[k], f[(k + 1) % 3]))).collect();
        out.extend(faces.into_iter().map(|f| Prim::Polygon(f, Some(1.0 + 1e-9))));
        out.extend(outline(&edges).into_iter().map(|(a, b)| Prim::Line(a, b, 0.18)));
    }
    if let Some(length) = length {
        for s in p.view_prisms().into_iter().filter(|s| !hidden.contains(&s.owner)) {
            let (color, width) = style(s.owner);
            out.push(Prim::Pen(color, width as f64 / 1000.0));
            for quad in crate::docs::cut_quads(&s, origin, right) {
                out.push(Prim::Polygon(quad.iter().map(|(t, z)| DVec2::new(*t, *z)).collect(), Some(0.6)));
            }
        }
        for prim in &mut out {
            match prim {
                Prim::Polygon(v, _) => v.iter_mut().for_each(|q| q.x = q.x.clamp(0.0, length)),
                Prim::Line(a, b, _) => (a.x, b.x) = (a.x.clamp(0.0, length), b.x.clamp(0.0, length)),
                Prim::Text(..) | Prim::Pen(..) | Prim::Fill(..) => {}
            }
        }
    }
    out.push(PLAIN);
    for l in &p.levels {
        let xs = out.iter().flat_map(|q| match q {
            Prim::Polygon(v, _) => v.clone(),
            _ => vec![],
        });
        let (lo, hi) = xs.fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v.x), hi.max(v.x)));
        if lo < hi {
            out.push(Prim::Line(DVec2::new(lo - 500.0, l.elevation), DVec2::new(hi + 1500.0, l.elevation), 0.1));
            out.push(Prim::Text(DVec2::new(hi + 2200.0, l.elevation + 250.0), 2.5, format!("{} {:.0}", l.name, l.elevation)));
        }
    }
    out
}

/// 배치한 뷰가 차지하는 모델 좌표 범위의 중심
fn center(drawing: &[Prim]) -> DVec2 {
    let (mut lo, mut hi) = (DVec2::splat(f64::MAX), DVec2::splat(f64::MIN));
    for prim in drawing {
        if let Prim::Polygon(v, _) = prim {
            for p in v {
                (lo, hi) = (lo.min(*p), hi.max(*p));
            }
        }
    }
    if lo.x > hi.x { DVec2::ZERO } else { (lo + hi) / 2.0 }
}

pub fn view_title(p: &Project, view: SheetView) -> String {
    match view {
        SheetView::Plan(l) => format!("Plan - {}", p.level(l).map_or("?", |l| &l.name)),
        SheetView::PlanCopy(l, id) => p.plan_settings(l, id).name,
        SheetView::Elevation(i) => ["South", "East", "North", "West"][i % 4].to_string() + " Elevation",
        SheetView::Section(id) => p.sections.iter().find(|s| s.id == id).map_or_else(|| "?".into(), |s| s.name.clone()),
        SheetView::Schedule(c) => format!("{}: {}", crate::i18n::tr("Schedule", "일람표"), c.label()),
        SheetView::RoomSchedule => crate::i18n::tr("Room Schedule", "룸 일람표").into(),
        SheetView::Takeoff => crate::i18n::tr("Material Takeoff", "재료 물량표").into(),
    }
}

/// 시트 전체의 그림. 두 번째 값은 배치한 뷰마다의 영역(마우스로 옮길 때 사용).
pub fn compose(p: &Project, sheet: &Sheet) -> (Vec<Prim>, Vec<(DVec2, DVec2)>) {
    let size = sheet.size();
    let rect = |a: DVec2, b: DVec2| vec![a, DVec2::new(b.x, a.y), b, DVec2::new(a.x, b.y)];
    let mut out = vec![Prim::Polygon(rect(DVec2::splat(10.0), size - DVec2::splat(10.0)), None)];
    // 표제란
    let block = DVec2::new(size.x - 110.0, 10.0);
    // 프로젝트 정보가 있으면 표제란을 위로 늘려 적는다.
    let info = &p.info;
    let rows: Vec<String> = [
        ("Project No.", &info.number),
        ("Client", &info.client),
        ("Address", &info.address),
        ("Drawn by", &info.author),
        ("Date", &info.date),
    ]
    .into_iter()
    .filter(|(_, v)| !v.trim().is_empty())
    .map(|(k, v)| format!("{k}: {}", v.trim()))
    .collect();
    let top = 40.0 + 5.0 * rows.len() as f64;
    out.push(Prim::Polygon(rect(block, DVec2::new(size.x - 10.0, top)), None));
    for (i, row) in rows.iter().enumerate() {
        out.push(Prim::Text(DVec2::new(size.x - 60.0, top - 4.0 - 5.0 * i as f64), 2.5, row.clone()));
    }
    if !rows.is_empty() {
        out.push(Prim::Line(DVec2::new(block.x, 38.0), DVec2::new(size.x - 10.0, 38.0), 0.13));
    }
    for (y, h, text) in
        [(32.0, 5.0, format!("{}  {}", sheet.number, sheet.name)), (22.0, 3.5, p.name.clone()), (15.0, 3.0, "Giteul".to_string())]
    {
        out.push(Prim::Text(DVec2::new(size.x - 60.0, y), h, text));
    }
    // 개정표: 표제란 바로 위에 번호, 날짜, 내용을 아래에서 위로 쌓는다.
    let revisions = p.revisions.get(&sheet.id).map_or(&[][..], Vec::as_slice);
    let heading = (!revisions.is_empty()).then(|| ["Rev".to_string(), "Date".to_string(), "Description".to_string()]);
    let lines =
        heading.into_iter().chain(revisions.iter().enumerate().map(|(i, (date, text))| [(i + 1).to_string(), date.clone(), text.clone()]));
    for (row, cells) in lines.enumerate() {
        let y = top + 5.0 * row as f64;
        out.push(Prim::Polygon(rect(DVec2::new(block.x, y), DVec2::new(size.x - 10.0, y + 5.0)), None));
        for (x, cell) in [5.0, 20.0, 65.0].into_iter().zip(cells) {
            out.push(Prim::Text(DVec2::new(block.x + x, y + 2.5), 2.2, cell));
        }
    }
    let mut boxes = Vec::new();
    for v in &sheet.viewports {
        if let Some(table) = table_of(p, v.view) {
            boxes.push(table_drawing(&table, view_title(p, v.view), v.position, &mut out));
            continue;
        }
        let drawing = view_drawing(p, v.view);
        let middle = center(&drawing);
        let place = |q: DVec2| v.position + (q - middle) / v.scale;
        let (mut lo, mut hi) = (v.position, v.position);
        // 제목은 치수선·글자까지 포함한 가장 아래쪽보다 밑에 둔다.
        let mut bottom = f64::MAX;
        for prim in drawing {
            match &prim {
                Prim::Line(a, b, _) => bottom = bottom.min(place(*a).y).min(place(*b).y),
                Prim::Text(at, h, _) => bottom = bottom.min(place(*at).y - h),
                Prim::Polygon(..) | Prim::Pen(..) | Prim::Fill(..) => {}
            }
            out.push(match prim {
                Prim::Polygon(q, fill) => {
                    let q: Vec<DVec2> = q.into_iter().map(place).collect();
                    for p in &q {
                        (lo, hi) = (lo.min(*p), hi.max(*p));
                    }
                    Prim::Polygon(q, fill)
                }
                Prim::Line(a, b, w) => Prim::Line(place(a), place(b), w),
                Prim::Text(at, h, t) => Prim::Text(place(at), h, t),
                Prim::Fill(q, color) => Prim::Fill(q.into_iter().map(place).collect(), color),
                pen @ Prim::Pen(..) => pen,
            });
        }
        out.push(Prim::Text(
            DVec2::new((lo.x + hi.x) / 2.0, bottom.min(lo.y) - 8.0),
            3.5,
            format!("{}  1:{:.0}", view_title(p, v.view), v.scale),
        ));
        // 색 채우기 범례는 뷰 오른쪽에 둔다.
        let plan = match v.view {
            SheetView::Plan(level) => Some((level, 0)),
            SheetView::PlanCopy(level, id) => Some((level, id)),
            _ => None,
        };
        if let Some((level, _)) = plan.filter(|&(l, id)| p.plan_settings(l, id).color_fill) {
            let mut at = DVec2::new(hi.x + 8.0, hi.y);
            for (name, color) in crate::annotate::color_scheme(p, level) {
                let pale = color.map(|v| (f64::from(v) * 0.35 + 255.0 * 0.65).round() as u8);
                out.push(Prim::Fill(rect(at - DVec2::new(0.0, 4.0), at + DVec2::new(4.0, 0.0)), pale));
                // 글자는 가운데 정렬이므로 폭의 절반만큼 옮긴다.
                let half = name.chars().map(advance).sum::<f64>() * 3.0 * 0.7;
                out.push(Prim::Text(at + DVec2::new(6.0 + half, -2.0), 3.0, name));
                at.y -= 6.0;
            }
        }
        boxes.push((lo, hi));
    }
    (out, boxes)
}

/// 글자 폭(글꼴 크기 대비). 한글·한자는 전각, 영문은 절반으로 본다.
fn advance(c: char) -> f64 {
    if c.is_ascii() { 0.5 } else { 1.0 }
}

fn page(prims: &[Prim]) -> String {
    const PT: f64 = 72.0 / 25.4;
    let mut c = String::from("1 J 1 j\n");
    let xy = |p: DVec2| format!("{:.2} {:.2}", p.x * PT, p.y * PT);
    let (mut ink, mut weight) = (String::from("0 G"), 1.0);
    for prim in prims {
        match prim {
            Prim::Fill(v, rgb) => {
                let Some(first) = v.first() else { continue };
                let [r, g, b] = rgb.map(|v| v as f64 / 255.0);
                c += &format!("{r:.2} {g:.2} {b:.2} rg {} m ", xy(*first));
                for p in &v[1..] {
                    c += &format!("{} l ", xy(*p));
                }
                // 글자 색은 검정으로 되돌린다.
                c += "h f 0 g\n";
            }
            Prim::Pen(rgb, w) => {
                let [r, g, b] = rgb.map(|v| v as f64 / 255.0);
                ink = if *rgb == [0, 0, 0] { "0 G".into() } else { format!("{r:.2} {g:.2} {b:.2} RG") };
                weight = *w;
            }
            Prim::Polygon(v, fill) => {
                let Some(first) = v.first() else { continue };
                c += &format!("{} m ", xy(*first));
                for p in &v[1..] {
                    c += &format!("{} l ", xy(*p));
                }
                match fill {
                    // 1보다 큰 값은 외곽선 없이 칠하기만 한다.
                    Some(g) if *g > 1.0 => c += "h 1 g f\n",
                    Some(g) => c += &format!("h {g:.2} g {ink} {:.2} w B\n", 0.25 * PT * weight),
                    None => c += &format!("h {ink} {:.2} w S\n", 0.35 * PT * weight),
                }
            }
            Prim::Line(a, b, w) => c += &format!("{ink} {:.2} w {} m {} l S\n", w * PT * weight, xy(*a), xy(*b)),
            Prim::Text(at, h, t) => {
                let font = h * PT * 1.4;
                let width: f64 = t.chars().map(advance).sum::<f64>() * font;
                // 영문은 Helvetica, 그 밖의 글자가 있으면 한글 글꼴(UCS-2)로 쓴다.
                let (name, text) = if t.is_ascii() {
                    let escaped: String = t
                        .chars()
                        .map(|ch| match ch {
                            '(' | ')' | '\\' => format!("\\{ch}"),
                            ch if ch.is_control() => " ".into(),
                            ch => ch.to_string(),
                        })
                        .collect();
                    ("F1", format!("({escaped})"))
                } else {
                    let hex: String = t
                        .chars()
                        .map(|ch| {
                            let code = u32::from(ch);
                            format!("{:04X}", if code > 0xFFFF || ch.is_control() { 0x3F } else { code })
                        })
                        .collect();
                    ("F2", format!("<{hex}>"))
                };
                c +=
                    &format!("BT 0 g /{name} {font:.2} Tf {:.2} {:.2} Td {text} Tj ET\n", at.x * PT - width / 2.0, at.y * PT - font * 0.35);
            }
        }
    }
    c
}

/// 시트 한 장이 한 쪽인 PDF. 한글 글꼴은 넣지 않고 보는 프로그램의 것을 쓴다.
pub fn pdf(pages: &[(Vec<Prim>, DVec2)]) -> Vec<u8> {
    const PT: f64 = 72.0 / 25.4;
    // 1 목록, 2 쪽 모음, 3~6 글꼴, 그 뒤로 쪽마다 (쪽, 내용)
    let kids: String = (0..pages.len()).map(|i| format!("{} 0 R ", 7 + i * 2)).collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", pages.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        "<< /Type /Font /Subtype /Type0 /BaseFont /HYGoThic-Medium /Encoding /UniKS-UCS2-H /DescendantFonts [5 0 R] >>".to_string(),
        "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /HYGoThic-Medium /CIDSystemInfo << /Registry (Adobe) /Ordering (Korea1) /Supplement 2 >> /FontDescriptor 6 0 R /DW 1000 /W [1 95 500] >>".to_string(),
        "<< /Type /FontDescriptor /FontName /HYGoThic-Medium /Flags 4 /FontBBox [0 -148 1000 880] /ItalicAngle 0 /Ascent 880 /Descent -148 /CapHeight 737 /StemV 80 >>".to_string(),
    ];
    for (i, (prims, size)) in pages.iter().enumerate() {
        let c = page(prims);
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Contents {} 0 R /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> >>",
            size.x * PT,
            size.y * PT,
            8 + i * 2
        ));
        objects.push(format!("<< /Length {} >>\nstream\n{c}endstream", c.len()));
    }
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out += &format!("{} 0 obj\n{object}\nendobj\n", i + 1);
    }
    let xref = out.len();
    out += &format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for o in offsets {
        out += &format!("{o:010} 00000 n \n");
    }
    out += &format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1);
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_cuts_drawing_and_deleted_copy_leaves_sheet() {
        let square = vec![DVec2::ZERO, DVec2::new(10.0, 0.0), DVec2::new(10.0, 10.0), DVec2::new(0.0, 10.0)];
        let crop = Some([DVec2::new(5.0, -1.0), DVec2::new(20.0, 20.0)]);
        let out = cropped(vec![Prim::Polygon(square, None), Prim::Line(DVec2::ZERO, DVec2::new(4.0, 0.0), 1.0)], crop);
        assert_eq!(out.len(), 1);
        let Prim::Polygon(points, _) = &out[0] else { panic!() };
        assert!(points.iter().all(|q| q.x >= 5.0));
        let mut p = Project::new();
        let level = p.levels[0].id;
        let copy = p.duplicate_plan(level, 0);
        p.sheets.push(Sheet {
            id: 999,
            number: "A1".into(),
            name: String::new(),
            large: false,
            viewports: vec![Viewport { view: SheetView::PlanCopy(level, copy), position: DVec2::ZERO, scale: 100.0 }],
        });
        p.prune_viewports();
        assert_eq!(p.sheets[0].viewports.len(), 1);
        p.plan_views.clear();
        p.prune_viewports();
        assert!(p.sheets[0].viewports.is_empty());
    }

    #[test]
    fn sheet_exports_to_pdf() {
        let mut p = crate::sample_project();
        let level = p.levels[0].id;
        let id = p.add_sheet();
        let sheet = p.sheets.iter_mut().find(|s| s.id == id).unwrap();
        sheet.viewports.push(Viewport { view: SheetView::Plan(level), position: DVec2::new(120.0, 180.0), scale: 100.0 });
        sheet.viewports.push(Viewport { view: SheetView::Elevation(0), position: DVec2::new(300.0, 180.0), scale: 100.0 });
        let sheet = sheet.clone();
        let (prims, boxes) = compose(&p, &sheet);
        // 8000mm 벽은 1:100에서 80mm 남짓
        assert!((boxes[0].1.x - boxes[0].0.x - 82.0).abs() < 10.0);
        let mut korean = vec![Prim::Text(DVec2::new(200.0, 100.0), 6.0, "거실 1층 (평면) A-101".into())];
        korean.extend(compose(&p, &sheet).0);
        let file = pdf(&[(prims, sheet.size()), (korean, sheet.size())]);
        assert!(file.starts_with(b"%PDF") && file.ends_with(b"%%EOF\n"));
        std::fs::write(std::env::temp_dir().join("giteul_sheet.pdf"), file).unwrap();
    }

    #[test]
    fn sheets_follow_filters_phasing_and_color_fill() {
        let mut p = crate::link::tests::walls(2);
        let ids: Vec<u64> = p.elements.iter().map(|e| e.id).collect();
        let level = p.levels[0].id;
        let key = format!("plan{level}-0");
        let pens = |p: &Project| {
            plan(p, level, 0).into_iter().filter_map(|q| if let Prim::Pen(c, _) = q { Some(c) } else { None }).collect::<Vec<_>>()
        };
        p.set_phase(&ids[..1], Some(crate::phase::Phase::Demolished));
        assert!(pens(&p).contains(&[225, 80, 70]));
        p.view_settings.entry(key.clone()).or_default().phase = crate::phase::PhaseFilter::Completed;
        assert!(!pens(&p).contains(&[225, 80, 70]));
        let id = p.take_id();
        p.sets.push(crate::sets::SelectionSet { id, name: "s".into(), content: crate::sets::Content::Items(ids[1..].to_vec()) });
        p.set_view_filter(&key, id, Some(crate::graphics::ViewFilter { set: id, color: Some([1, 2, 3]) }));
        assert!(pens(&p).contains(&[1, 2, 3]));
        p.set_view_filter(&key, id, Some(crate::graphics::ViewFilter { set: id, color: None }));
        assert!(!plan(&p, level, 0).iter().any(|q| matches!(q, Prim::Polygon(_, Some(g)) if *g == 0.75)));
    }

    #[test]
    fn schedules_can_be_placed_on_sheets() {
        let p = crate::link::tests::walls(2);
        let middle = DVec2::new(200.0, 150.0);
        let s = Sheet {
            id: 1,
            number: "A1".into(),
            name: "s".into(),
            large: false,
            viewports: vec![Viewport { view: SheetView::Schedule(Category::Wall), position: middle, scale: 100.0 }],
        };
        let (prims, boxes) = compose(&p, &s);
        assert!(((boxes[0].0 + boxes[0].1) / 2.0 - middle).length() < 1e-6);
        assert!(prims.iter().any(|q| matches!(q, Prim::Text(_, _, t) if t.contains("Generic"))));
        assert!(!pdf(&[(prims, s.size())]).is_empty());
    }

    #[test]
    fn title_block_shows_project_information() {
        let mut p = crate::link::tests::walls(1);
        let s = Sheet { id: 1, number: "A1".into(), name: "s".into(), large: false, viewports: vec![] };
        assert!(!serde_json::to_string(&p).unwrap().contains("\"info\""));
        p.info.client = "Kim".into();
        let (prims, _) = compose(&p, &s);
        assert!(prims.iter().any(|q| matches!(q, Prim::Text(_, _, t) if t == "Client: Kim")));
        let saved: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(saved.info, p.info);
        p.revisions.insert(s.id, vec![("2026-12-31".into(), "Door moved".into())]);
        let (prims, _) = compose(&p, &s);
        assert!(prims.iter().any(|q| matches!(q, Prim::Text(_, _, t) if t == "Door moved")));
    }
}
