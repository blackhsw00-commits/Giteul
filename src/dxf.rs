//! DXF 밑그림 가져오기. ENTITIES 구역의 선·폴리선·원·호를 선분(mm)으로 바꾼다.
//! 블록(INSERT), 문자, 해치 등은 읽지 않고 개수만 센다.

use glam::DVec2;

const LIMIT: usize = 50_000;
const STEPS: f64 = 64.0;

pub struct Import {
    pub lines: Vec<[DVec2; 2]>,
    /// 읽지 않은 객체 수
    pub skipped: usize,
    /// 선분이 너무 많아 잘렸는가
    pub truncated: bool,
}

struct Entity { kind: String, pairs: Vec<(i32, String)> }

impl Entity {
    fn num(&self, code: i32) -> f64 { self.pairs.iter().find(|p| p.0 == code).and_then(|p| p.1.parse().ok()).unwrap_or(0.0) }
}

/// 중심에서 from부터 sweep(라디안)만큼 도는 호
fn arc(out: &mut Vec<[DVec2; 2]>, center: DVec2, radius: f64, from: f64, sweep: f64) {
    let n = (sweep.abs() / std::f64::consts::TAU * STEPS).ceil().max(1.0) as usize;
    let at = |i: usize| center + DVec2::from_angle(from + sweep * i as f64 / n as f64) * radius;
    out.extend((0..n).map(|i| [at(i), at(i + 1)]));
}

/// 폴리선의 한 구간. bulge = tan(중심각/4), 양수면 반시계 방향.
fn segment(out: &mut Vec<[DVec2; 2]>, a: DVec2, b: DVec2, bulge: f64) {
    if bulge.abs() < 1e-6 || a.distance(b) < 1e-9 {
        out.push([a, b]);
        return;
    }
    let center = (a + b) / 2.0 + (b - a).perp() * (1.0 - bulge * bulge) / (4.0 * bulge);
    let start = (a - center).to_angle();
    arc(out, center, a.distance(center), start, 4.0 * bulge.atan());
}

fn polyline(out: &mut Vec<[DVec2; 2]>, vertices: &[(DVec2, f64)], closed: bool) {
    for w in vertices.windows(2) {
        segment(out, w[0].0, w[1].0, w[0].1);
    }
    if closed && vertices.len() > 2 {
        let (first, last) = (vertices[0], vertices[vertices.len() - 1]);
        segment(out, last.0, first.0, last.1);
    }
}

pub fn parse(data: &[u8]) -> Result<Import, &'static str> {
    if data.starts_with(b"AutoCAD Binary DXF") {
        return Err("binary DXF is not supported; save as ASCII DXF");
    }
    let text = String::from_utf8_lossy(data);
    let mut lines = text.lines().map(str::trim);
    let mut entities: Vec<Entity> = Vec::new();
    let (mut section, mut variable, mut units) = (String::new(), String::new(), 0i32);
    let mut naming = false;
    while let (Some(code), Some(value)) = (lines.next(), lines.next()) {
        let Ok(code) = code.parse::<i32>() else { return Err("not a DXF file") };
        if naming && code == 2 {
            section = value.to_string();
            naming = false;
        } else if code == 0 && value == "SECTION" {
            naming = true;
        } else if code == 0 && value == "ENDSEC" {
            section.clear();
        } else if section == "HEADER" {
            if code == 9 {
                variable = value.to_string();
            } else if variable == "$INSUNITS" && code == 70 {
                units = value.parse().unwrap_or(0);
            }
        } else if section == "ENTITIES" {
            if code == 0 {
                entities.push(Entity { kind: value.to_string(), pairs: vec![] });
            } else if let Some(e) = entities.last_mut() {
                e.pairs.push((code, value.to_string()));
            }
        }
    }
    // 단위가 없으면 mm로 본다.
    let unit = match units { 1 => 25.4, 2 => 304.8, 4 => 1.0, 5 => 10.0, 6 => 1000.0, _ => 1.0 };
    let mut out = Vec::new();
    let mut skipped = 0;
    let mut truncated = false;
    let mut i = 0;
    while i < entities.len() {
        let e = &entities[i];
        i += 1;
        if e.num(67) == 1.0 {
            continue; // 배치 공간
        }
        // 뒤집힌 좌표계(법선 -Z)의 호·폴리선은 x가 반대다.
        let mirror = if e.pairs.iter().any(|p| p.0 == 230) && e.num(230) < 0.0 { -1.0 } else { 1.0 };
        let point = |x: f64, y: f64| DVec2::new(x * mirror, y);
        let from = out.len();
        match e.kind.as_str() {
            "LINE" => out.push([DVec2::new(e.num(10), e.num(20)), DVec2::new(e.num(11), e.num(21))]),
            "CIRCLE" | "ARC" => {
                let (start, sweep) = if e.kind == "ARC" {
                    (e.num(50), (e.num(51) - e.num(50)).rem_euclid(360.0))
                } else {
                    (0.0, 360.0)
                };
                arc(&mut out, DVec2::new(e.num(10), e.num(20)), e.num(40), start.to_radians(), sweep.to_radians());
                for l in &mut out[from..] {
                    l.iter_mut().for_each(|p| p.x *= mirror);
                }
            }
            "LWPOLYLINE" => {
                let mut v: Vec<(DVec2, f64)> = Vec::new();
                let mut x = 0.0;
                for (code, value) in &e.pairs {
                    let n: f64 = value.parse().unwrap_or(0.0);
                    match code {
                        10 => x = n,
                        20 => v.push((point(x, n), 0.0)),
                        42 => if let Some(last) = v.last_mut() { last.1 = n * mirror },
                        _ => {}
                    }
                }
                polyline(&mut out, &v, e.num(70) as i64 & 1 == 1);
            }
            "POLYLINE" => {
                let closed = e.num(70) as i64 & 1 == 1;
                let mut v = Vec::new();
                while i < entities.len() && entities[i].kind == "VERTEX" {
                    let q = &entities[i];
                    v.push((point(q.num(10), q.num(20)), q.num(42) * mirror));
                    i += 1;
                }
                polyline(&mut out, &v, closed);
            }
            "VERTEX" | "SEQEND" => {}
            _ => skipped += 1,
        }
        if out.len() > LIMIT {
            out.truncate(LIMIT);
            truncated = true;
            break;
        }
    }
    for l in &mut out {
        l.iter_mut().for_each(|p| *p *= unit);
    }
    out.retain(|l| l[0].is_finite() && l[1].is_finite() && l[0].distance(l[1]) > 0.01);
    if out.is_empty() {
        return Err("no lines found (blocks are not supported; explode them first)");
    }
    Ok(Import { lines: out, skipped, truncated })
}

/// 레빗의 기본 배치(Center to Center): 밑그림의 중심을 주어진 점에 맞춘다.
pub fn center_on(lines: &mut [[DVec2; 2]], target: DVec2) {
    let (lo, hi) = lines.iter().flatten().fold((DVec2::splat(f64::MAX), DVec2::splat(f64::MIN)), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
    let shift = (target - (lo + hi) / 2.0).round();
    lines.iter_mut().flatten().for_each(|p| *p += shift);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dxf(header: &str, body: &str) -> String {
        format!("0\nSECTION\n2\nHEADER\n{header}0\nENDSEC\n0\nSECTION\n2\nENTITIES\n{body}0\nENDSEC\n0\nEOF\n")
    }

    #[test]
    fn reads_lines_polylines_and_arcs_in_meters() {
        let text = dxf("9\n$INSUNITS\n70\n6\n", "0\nLINE\n8\n0\n10\n0\n20\n0\n11\n3\n21\n0\n0\nLWPOLYLINE\n70\n1\n10\n0\n20\n0\n10\n2\n20\n0\n10\n2\n20\n1\n0\nARC\n10\n0\n20\n0\n40\n1\n50\n0\n51\n90\n0\nINSERT\n2\nA\n");
        let r = parse(text.as_bytes()).unwrap();
        assert_eq!(r.lines.len(), 1 + 3 + 16);
        assert_eq!(r.lines[0], [DVec2::ZERO, DVec2::new(3000.0, 0.0)]);
        assert!(r.lines.last().unwrap()[1].distance(DVec2::new(0.0, 1000.0)) < 1e-6);
        assert_eq!(r.skipped, 1);
    }

    #[test]
    fn bulge_is_a_half_circle_and_centering_moves_it() {
        let text = dxf("", "0\nLWPOLYLINE\n70\n0\n10\n0\n20\n0\n42\n1\n10\n2000\n20\n0\n");
        let mut r = parse(text.as_bytes()).unwrap();
        // 반시계 반원이므로 아래로 1000 내려간다.
        let low = r.lines.iter().flatten().map(|p| p.y).fold(f64::MAX, f64::min);
        assert!((low + 1000.0).abs() < 1.0);
        center_on(&mut r.lines, DVec2::ZERO);
        let low = r.lines.iter().flatten().map(|p| p.x).fold(f64::MAX, f64::min);
        assert!((low + 1000.0).abs() <= 1.0);
    }

    #[test]
    fn rejects_other_files() {
        assert!(parse(b"hello\nworld\n").is_err());
    }
}
