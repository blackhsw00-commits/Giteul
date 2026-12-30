//! DXF 밑그림 가져오기. ENTITIES 구역의 선·폴리선·원·호를 선분(mm)으로 바꾼다.
//! 블록(INSERT)은 풀어서 읽고, 문자(TEXT·MTEXT)도 읽는다. 해치·치수 등은 개수만 센다.

use glam::{DAffine2, DVec2};
use std::collections::HashMap;

const LIMIT: usize = 50_000;
const STEPS: f64 = 64.0;

pub struct Import {
    pub lines: Vec<[DVec2; 2]>,
    /// (위치, 글자 높이 mm, 내용)
    pub texts: Vec<(DVec2, f64, String)>,
    /// 읽지 않은 객체 수
    pub skipped: usize,
    /// 선분이 너무 많아 잘렸는가
    pub truncated: bool,
}

struct Entity {
    kind: String,
    pairs: Vec<(i32, String)>,
}

impl Entity {
    fn get(&self, code: i32) -> Option<&str> {
        self.pairs.iter().find(|p| p.0 == code).map(|p| p.1.as_str())
    }
    fn num(&self, code: i32) -> f64 {
        self.get(code).and_then(|v| v.parse().ok()).unwrap_or(0.0)
    }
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

/// MTEXT의 서식 코드를 지운다.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '{' | '}' => {}
            '\\' => match chars.next() {
                Some('P') => out.push(' '),
                Some(c @ ('\\' | '{' | '}')) => out.push(c),
                Some('L' | 'l' | 'O' | 'o' | 'K' | 'k' | '~') => {}
                // 글꼴·색 등 값이 있는 코드는 ;까지 버린다.
                Some(_) => {
                    chars.by_ref().find(|c| *c == ';');
                }
                None => {}
            },
            c => out.push(c),
        }
    }
    out.replace("%%d", "°").replace("%%c", "Ø").replace("%%p", "±")
}

struct Block {
    base: DVec2,
    entities: Vec<Entity>,
}

#[derive(Default)]
struct Reader {
    blocks: HashMap<String, Block>,
    lines: Vec<[DVec2; 2]>,
    texts: Vec<(DVec2, f64, String)>,
    skipped: usize,
    visited: usize,
    truncated: bool,
}

impl Reader {
    fn emit(&mut self, entities: &[Entity], place: DAffine2, depth: usize) {
        let mut i = 0;
        while i < entities.len() && !self.truncated {
            let e = &entities[i];
            i += 1;
            // 블록이 여러 겹 반복되는 파일에서 멈추지 않도록 방문 수도 제한한다.
            self.visited += 1;
            if self.visited > 20 * LIMIT {
                self.truncated = true;
                break;
            }
            if depth == 0 && e.num(67) == 1.0 {
                continue; // 배치 공간
            }
            // 뒤집힌 좌표계(법선 -Z)의 호·폴리선·블록은 x가 반대다.
            let flipped = e.num(230) < 0.0;
            let mirror = if flipped { -1.0 } else { 1.0 };
            let point = |x: f64, y: f64| DVec2::new(x * mirror, y);
            let mut out = Vec::new();
            match e.kind.as_str() {
                "LINE" => out.push([DVec2::new(e.num(10), e.num(20)), DVec2::new(e.num(11), e.num(21))]),
                "CIRCLE" | "ARC" => {
                    let (start, sweep) =
                        if e.kind == "ARC" { (e.num(50), (e.num(51) - e.num(50)).rem_euclid(360.0)) } else { (0.0, 360.0) };
                    arc(&mut out, DVec2::new(e.num(10), e.num(20)), e.num(40), start.to_radians(), sweep.to_radians());
                    out.iter_mut().flatten().for_each(|p| p.x *= mirror);
                }
                "LWPOLYLINE" => {
                    let mut v: Vec<(DVec2, f64)> = Vec::new();
                    let mut x = 0.0;
                    for (code, value) in &e.pairs {
                        let n: f64 = value.parse().unwrap_or(0.0);
                        match code {
                            10 => x = n,
                            20 => v.push((point(x, n), 0.0)),
                            42 => {
                                if let Some(last) = v.last_mut() {
                                    last.1 = n * mirror
                                }
                            }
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
                "TEXT" | "MTEXT" => {
                    // 정렬이 있는 TEXT는 두 번째 점이 기준이다.
                    let aligned = e.kind == "TEXT" && (e.num(72) != 0.0 || e.num(73) != 0.0) && e.get(11).is_some();
                    let at = if aligned { point(e.num(11), e.num(21)) } else { point(e.num(10), e.num(20)) };
                    let raw: String =
                        e.pairs.iter().filter(|p| p.0 == 3).chain(e.pairs.iter().filter(|p| p.0 == 1)).map(|p| p.1.as_str()).collect();
                    let text = plain(&raw);
                    if !text.trim().is_empty() && self.texts.len() < LIMIT {
                        let height = e.num(40) * place.matrix2.y_axis.length();
                        self.texts.push((place.transform_point2(at), height, text));
                    }
                }
                "INSERT" => {
                    let Some(block) = e.get(2).and_then(|n| self.blocks.remove_entry(n)) else {
                        self.skipped += 1;
                        continue;
                    };
                    // 처리하는 동안 빼 두므로 자기 자신을 넣는 블록은 무시된다.
                    let scale = |c| if e.get(c).is_some() { e.num(c) } else { 1.0 };
                    let rotation = DAffine2::from_angle(e.num(50).to_radians());
                    let size = DAffine2::from_scale(DVec2::new(scale(41), scale(42)));
                    let (columns, rows) = ((e.num(70) as usize).clamp(1, 1000), (e.num(71) as usize).clamp(1, 1000));
                    for column in 0..columns {
                        for row in 0..rows {
                            let step = DVec2::new(column as f64 * e.num(44), row as f64 * e.num(45));
                            let inner = place
                                * DAffine2::from_scale(DVec2::new(mirror, 1.0))
                                * DAffine2::from_translation(DVec2::new(e.num(10), e.num(20)))
                                * rotation
                                * DAffine2::from_translation(step)
                                * size
                                * DAffine2::from_translation(-block.1.base);
                            if depth < 16 {
                                self.emit(&block.1.entities, inner, depth + 1);
                            }
                        }
                    }
                    self.blocks.insert(block.0, block.1);
                }
                "VERTEX" | "SEQEND" | "ATTDEF" => {}
                _ => self.skipped += 1,
            }
            self.lines.extend(out.into_iter().map(|l| l.map(|p| place.transform_point2(p))));
            if self.lines.len() > LIMIT {
                self.lines.truncate(LIMIT);
                self.truncated = true;
            }
        }
    }
}

pub fn parse(data: &[u8]) -> Result<Import, &'static str> {
    if data.starts_with(b"AutoCAD Binary DXF") {
        return Err("binary DXF is not supported; save as ASCII DXF");
    }
    // 2007 이전의 한글 도면은 CP949다.
    let text = std::str::from_utf8(data).map(Into::into).unwrap_or_else(|_| encoding_rs::EUC_KR.decode(data).0);
    let mut lines = text.lines().map(str::trim);
    let mut reader = Reader::default();
    let mut entities: Vec<Entity> = Vec::new();
    let mut definitions: Vec<Entity> = Vec::new();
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
        } else if section == "ENTITIES" || section == "BLOCKS" {
            let list = if section == "ENTITIES" { &mut entities } else { &mut definitions };
            if code == 0 {
                list.push(Entity { kind: value.to_string(), pairs: vec![] });
            } else if let Some(e) = list.last_mut() {
                e.pairs.push((code, value.to_string()));
            }
        }
    }
    let mut current: Option<(String, Block)> = None;
    for e in definitions {
        match e.kind.as_str() {
            "BLOCK" => {
                current =
                    Some((e.get(2).unwrap_or_default().to_string(), Block { base: DVec2::new(e.num(10), e.num(20)), entities: vec![] }))
            }
            "ENDBLK" => {
                if let Some((name, block)) = current.take() {
                    reader.blocks.insert(name, block);
                }
            }
            _ => {
                if let Some((_, block)) = &mut current {
                    block.entities.push(e);
                }
            }
        }
    }
    reader.emit(&entities, DAffine2::IDENTITY, 0);
    // 단위가 없으면 mm로 본다.
    let unit = match units {
        1 => 25.4,
        2 => 304.8,
        4 => 1.0,
        5 => 10.0,
        6 => 1000.0,
        _ => 1.0,
    };
    let Reader { lines: mut out, mut texts, skipped, truncated, .. } = reader;
    out.iter_mut().flatten().for_each(|p| *p *= unit);
    texts.iter_mut().for_each(|t| (t.0, t.1) = (t.0 * unit, t.1 * unit));
    out.retain(|l| l[0].is_finite() && l[1].is_finite() && l[0].distance(l[1]) > 0.01);
    if out.is_empty() {
        return Err("no lines found");
    }
    Ok(Import { lines: out, texts, skipped, truncated })
}

/// 레빗의 기본 배치(Center to Center): 밑그림의 중심을 주어진 점에 맞춘다.
pub fn center_on(lines: &mut [[DVec2; 2]], texts: &mut [(DVec2, f64, String)], target: DVec2) {
    let (lo, hi) = lines.iter().flatten().fold((DVec2::splat(f64::MAX), DVec2::splat(f64::MIN)), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
    let shift = (target - (lo + hi) / 2.0).round();
    lines.iter_mut().flatten().for_each(|p| *p += shift);
    texts.iter_mut().for_each(|t| t.0 += shift);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dxf(header: &str, body: &str) -> String {
        format!("0\nSECTION\n2\nHEADER\n{header}0\nENDSEC\n0\nSECTION\n2\nENTITIES\n{body}0\nENDSEC\n0\nEOF\n")
    }

    #[test]
    fn reads_lines_polylines_and_arcs_in_meters() {
        let text = dxf(
            "9\n$INSUNITS\n70\n6\n",
            "0\nLINE\n8\n0\n10\n0\n20\n0\n11\n3\n21\n0\n0\nLWPOLYLINE\n70\n1\n10\n0\n20\n0\n10\n2\n20\n0\n10\n2\n20\n1\n0\nARC\n10\n0\n20\n0\n40\n1\n50\n0\n51\n90\n0\nINSERT\n2\nA\n",
        );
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
        center_on(&mut r.lines, &mut r.texts, DVec2::ZERO);
        let low = r.lines.iter().flatten().map(|p| p.x).fold(f64::MAX, f64::min);
        assert!((low + 1000.0).abs() <= 1.0);
    }

    #[test]
    fn expands_blocks_and_reads_korean_text() {
        let blocks = "0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n2\nA\n10\n0\n20\n0\n0\nLINE\n10\n0\n20\n0\n11\n100\n21\n0\n0\nINSERT\n2\nA\n0\nENDBLK\n0\nENDSEC\n";
        let body = "0\nINSERT\n2\nA\n10\n1000\n20\n500\n41\n2\n42\n2\n50\n90\n";
        let text = format!("{blocks}{}", dxf("", &format!("{body}0\nMTEXT\n10\n0\n20\n0\n40\n200\n1\n{{\\fArial;거실}}\n")));
        let r = parse(text.as_bytes()).unwrap();
        assert_eq!(r.lines.len(), 1);
        assert!(r.lines[0][0].distance(DVec2::new(1000.0, 500.0)) < 1e-6 && r.lines[0][1].distance(DVec2::new(1000.0, 700.0)) < 1e-6);
        assert_eq!(r.texts[0].2, "거실");
        // CP949
        let (bytes, ..) = encoding_rs::EUC_KR.encode(&text);
        assert_eq!(parse(&bytes).unwrap().texts[0].2, "거실");
    }

    #[test]
    fn rejects_other_files() {
        assert!(parse(b"hello\nworld\n").is_err());
    }
}
