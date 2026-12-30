//! 지형: 정사각 격자의 높이맵. 시드로 자동 생성하고 브러시로 편집한다.

use glam::{DVec2, DVec3};
use serde::{Deserialize, Serialize};

pub const CELLS: usize = 256;
pub const SPACING: f64 = 1000.0;
/// 한 청크의 칸 수
pub const CHUNK: usize = 32;
pub const CHUNKS: usize = CELLS / CHUNK;
const SIDE: usize = CELLS + 1;
const LIMIT: f32 = 100_000.0;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Terrain {
    pub seed: u64,
    pub amplitude: f64,
    /// 격자점 높이(mm), 행 우선
    pub heights: Vec<f32>,
    /// 해수면 높이(mm). 없으면 물을 그리지 않는다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sea: Option<f64>,
    /// 끈 청크 번호(행 우선)
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub hidden: std::collections::BTreeSet<usize>,
}

/// 자동 생성하는 지형의 유형
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Landform {
    #[default]
    Hills,
    Mountain,
    Plain,
    Coast,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Brush {
    Raise,
    Lower,
    Flatten,
    Smooth,
}

/// 격자점의 평면 좌표
pub fn position(i: usize, j: usize) -> DVec2 {
    DVec2::new(i as f64, j as f64) * SPACING - DVec2::splat(CELLS as f64 * SPACING / 2.0)
}

fn lattice(seed: u64, x: i64, y: i64) -> f64 {
    let mut h = seed ^ (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((h ^ (h >> 31)) >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

fn noise(seed: u64, x: f64, y: f64) -> f64 {
    let (xi, yi) = (x.floor(), y.floor());
    let smooth = |t: f64| t * t * (3.0 - 2.0 * t);
    let (tx, ty) = (smooth(x - xi), smooth(y - yi));
    let (xi, yi) = (xi as i64, yi as i64);
    let row = |dy| lattice(seed, xi, yi + dy) * (1.0 - tx) + lattice(seed, xi + 1, yi + dy) * tx;
    row(0) * (1.0 - ty) + row(1) * ty
}

impl Terrain {
    /// 여러 크기의 잡음을 겹쳐 만든다. 같은 시드는 같은 지형이 된다.
    #[cfg(test)]
    pub fn generate(seed: u64, amplitude: f64) -> Self {
        Terrain::landform(seed, amplitude, Landform::Hills)
    }

    /// 유형에 따라 같은 잡음의 모양을 바꾼다. 해안은 동쪽이 높고 해수면 0이 생긴다.
    pub fn landform(seed: u64, amplitude: f64, kind: Landform) -> Self {
        let mut heights = Vec::with_capacity(SIDE * SIDE);
        for j in 0..SIDE {
            for i in 0..SIDE {
                let mut total = 0.0;
                let (mut scale, mut weight) = (1.0 / 96.0, 1.0);
                for octave in 0..4 {
                    total += noise(seed.wrapping_add(octave), i as f64 * scale, j as f64 * scale) * weight;
                    scale *= 2.0;
                    weight *= 0.45;
                }
                let base = total / 1.6;
                let shaped = match kind {
                    Landform::Hills => base,
                    // 잡음이 0인 곳을 능선으로 세운다.
                    Landform::Mountain => (1.0 - base.abs() * 1.6).max(0.0).powi(2) * 2.0 - 1.0,
                    Landform::Plain => base * 0.15,
                    Landform::Coast => (i as f64 / CELLS as f64 - 0.5) * 1.4 + base * 0.3,
                };
                heights.push((shaped.clamp(-1.0, 1.0) * amplitude).round() as f32);
            }
        }
        Terrain { seed, amplitude, heights, sea: (kind == Landform::Coast).then_some(0.0), hidden: Default::default() }
    }

    /// 위치가 끈 청크 안에 있는가
    pub fn is_hidden(&self, p: DVec2) -> bool {
        let q = (p - position(0, 0)) / (SPACING * CHUNK as f64);
        let cell = |v: f64| (v.max(0.0) as usize).min(CHUNKS - 1);
        self.hidden.contains(&(cell(q.y) * CHUNKS + cell(q.x)))
    }

    pub fn valid(&self) -> bool {
        self.heights.len() == SIDE * SIDE
    }

    /// 임의 위치의 높이. 범위 밖이면 None.
    pub fn height_at(heights: &[f32], p: DVec2) -> Option<f64> {
        let q = (p - position(0, 0)) / SPACING;
        if q.x < 0.0 || q.y < 0.0 || q.x > CELLS as f64 || q.y > CELLS as f64 {
            return None;
        }
        let (i, j) = ((q.x as usize).min(CELLS - 1), (q.y as usize).min(CELLS - 1));
        let (u, v) = (q.x - i as f64, q.y - j as f64);
        let h = |a: usize, b: usize| heights[b * SIDE + a] as f64;
        // 그리는 삼각형과 같은 대각선을 사용한다.
        Some(if u >= v {
            h(i, j) + (h(i + 1, j) - h(i, j)) * u + (h(i + 1, j + 1) - h(i + 1, j)) * v
        } else {
            h(i, j) + (h(i + 1, j + 1) - h(i, j + 1)) * u + (h(i, j + 1) - h(i, j)) * v
        })
    }

    /// 브러시를 한 번 적용한다. strength는 중심에서의 변화량(mm), 평탄화·부드럽게는 비율(0~1).
    pub fn brush(&mut self, mode: Brush, center: DVec2, radius: f64, strength: f64, target: f64) {
        let source = (mode == Brush::Smooth).then(|| self.heights.clone());
        let q = (center - position(0, 0)) / SPACING;
        let r = radius / SPACING;
        let range = |c: f64| ((c - r).floor().max(0.0) as usize)..=((c + r).ceil().clamp(0.0, CELLS as f64) as usize);
        for j in range(q.y) {
            for i in range(q.x) {
                let d = position(i, j).distance(center) / radius;
                if d >= 1.0 {
                    continue;
                }
                let fall = (1.0 - d * d).powi(2);
                let k = j * SIDE + i;
                let h = self.heights[k] as f64;
                let next = match mode {
                    Brush::Raise => h + strength * fall,
                    Brush::Lower => h - strength * fall,
                    Brush::Flatten => h + (target - h) * (strength * fall).clamp(0.0, 1.0),
                    Brush::Smooth => {
                        let s = source.as_ref().unwrap();
                        let at = |a: usize, b: usize| s[b * SIDE + a] as f64;
                        let mean = (at(i.saturating_sub(1), j)
                            + at((i + 1).min(CELLS), j)
                            + at(i, j.saturating_sub(1))
                            + at(i, (j + 1).min(CELLS)))
                            / 4.0;
                        h + (mean - h) * (strength * fall).clamp(0.0, 1.0)
                    }
                };
                self.heights[k] = (next as f32).clamp(-LIMIT, LIMIT);
            }
        }
    }

    /// 광선이 지표와 처음 만나는 점
    pub fn raycast(heights: &[f32], origin: DVec3, dir: DVec3) -> Option<DVec3> {
        let above = |t: f64| {
            let p = origin + dir * t;
            Terrain::height_at(heights, p.truncate()).map(|h| p.z - h)
        };
        let step = SPACING / 2.0;
        let mut previous: Option<f64> = None;
        for n in 0..4000 {
            let t = n as f64 * step;
            match above(t) {
                Some(d) if d <= 0.0 => {
                    let (mut lo, mut hi) = (previous?, t);
                    for _ in 0..24 {
                        let mid = (lo + hi) / 2.0;
                        if above(mid).is_some_and(|d| d > 0.0) {
                            lo = mid;
                        } else {
                            hi = mid;
                        }
                    }
                    return Some(origin + dir * hi);
                }
                Some(_) => previous = Some(t),
                None => previous = None,
            }
        }
        None
    }
}

/// 청크 하나의 삼각형 (격자 좌표). step은 LOD 간격, neighbors는 [서, 동, 남, 북] 이웃의 간격.
/// 이웃이 더 거칠면 경계의 점을 이웃의 선분 위로 옮겨 틈이 생기지 않게 한다.
pub fn chunk_triangles(heights: &[f32], cx: usize, cy: usize, step: usize, neighbors: [usize; 4]) -> Vec<[DVec3; 3]> {
    let (x0, y0) = (cx * CHUNK, cy * CHUNK);
    let h = |i: usize, j: usize| heights[j * SIDE + i] as f64;
    let vertex = |i: usize, j: usize| {
        let (li, lj) = (i - x0, j - y0);
        let mut z = h(i, j);
        let edge = |side: usize, along: usize| {
            (neighbors[side] > step && along % neighbors[side] != 0).then_some((neighbors[side], along % neighbors[side]))
        };
        let vertical = if li == 0 {
            edge(0, lj)
        } else if li == CHUNK {
            edge(1, lj)
        } else {
            None
        };
        let horizontal = if lj == 0 {
            edge(2, li)
        } else if lj == CHUNK {
            edge(3, li)
        } else {
            None
        };
        if let Some((coarse, rest)) = vertical {
            let t = rest as f64 / coarse as f64;
            z = h(i, j - rest) * (1.0 - t) + h(i, j - rest + coarse) * t;
        } else if let Some((coarse, rest)) = horizontal {
            let t = rest as f64 / coarse as f64;
            z = h(i - rest, j) * (1.0 - t) + h(i - rest + coarse, j) * t;
        }
        position(i, j).extend(z)
    };
    let mut out = Vec::with_capacity((CHUNK / step) * (CHUNK / step) * 2);
    for j in (y0..y0 + CHUNK).step_by(step) {
        for i in (x0..x0 + CHUNK).step_by(step) {
            let (a, b, c, d) = (vertex(i, j), vertex(i + step, j), vertex(i + step, j + step), vertex(i, j + step));
            out.push([a, b, c]);
            out.push([a, c, d]);
        }
    }
    out
}

/// 격자점의 법선 (부드러운 음영용)
pub fn normal(heights: &[f32], p: DVec3) -> DVec3 {
    let at = |dx: f64, dy: f64| Terrain::height_at(heights, DVec2::new(p.x + dx, p.y + dy)).unwrap_or(p.z);
    DVec3::new(at(-SPACING, 0.0) - at(SPACING, 0.0), at(0.0, -SPACING) - at(0.0, SPACING), 2.0 * SPACING).normalize()
}

/// 지정한 높이 하나의 등고선 (물가선)
pub fn shoreline(heights: &[f32], level: f64) -> Vec<[DVec2; 2]> {
    let mut out = Vec::new();
    for j in 0..CELLS {
        for i in 0..CELLS {
            let p = |a: usize, b: usize| position(a, b).extend(heights[b * SIDE + a] as f64);
            let (a, b, c, d) = (p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1));
            for t in [[a, b, c], [a, c, d]] {
                let cut: Vec<DVec2> = (0..3)
                    .filter_map(|k| {
                        let (p, q) = (t[k], t[(k + 1) % 3]);
                        ((p.z < level) != (q.z < level)).then(|| (p + (q - p) * ((level - p.z) / (q.z - p.z))).truncate())
                    })
                    .collect();
                if cut.len() == 2 {
                    out.push([cut[0], cut[1]]);
                }
            }
        }
    }
    out
}

/// 등고선 선분
pub fn contours(heights: &[f32], interval: f64) -> Vec<[DVec2; 2]> {
    let mut out = Vec::new();
    for j in 0..CELLS {
        for i in 0..CELLS {
            let p = |a: usize, b: usize| position(a, b).extend(heights[b * SIDE + a] as f64);
            let (a, b, c, d) = (p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1));
            for t in [[a, b, c], [a, c, d]] {
                let lo = t.iter().map(|v| v.z).fold(f64::MAX, f64::min);
                let hi = t.iter().map(|v| v.z).fold(f64::MIN, f64::max);
                let mut level = (lo / interval).floor() * interval + interval;
                while level <= hi {
                    let cut: Vec<DVec2> = (0..3)
                        .filter_map(|k| {
                            let (p, q) = (t[k], t[(k + 1) % 3]);
                            ((p.z < level) != (q.z < level)).then(|| (p + (q - p) * ((level - p.z) / (q.z - p.z))).truncate())
                        })
                        .collect();
                    if cut.len() == 2 {
                        out.push([cut[0], cut[1]]);
                    }
                    level += interval;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn landforms_differ_and_coast_has_a_shore() {
        let hills = Terrain::generate(3, 5000.0);
        assert_eq!(hills, Terrain::landform(3, 5000.0, Landform::Hills));
        let plain = Terrain::landform(3, 5000.0, Landform::Plain);
        assert!(plain.heights.iter().all(|h| h.abs() <= 750.0));
        let mountain = Terrain::landform(3, 5000.0, Landform::Mountain);
        assert!(mountain.valid() && mountain.heights != hills.heights);
        let coast = Terrain::landform(3, 5000.0, Landform::Coast);
        assert_eq!(coast.sea, Some(0.0));
        assert!(Terrain::height_at(&coast.heights, position(2, 128)).unwrap() < 0.0);
        assert!(Terrain::height_at(&coast.heights, position(254, 128)).unwrap() > 0.0);
        assert!(!shoreline(&coast.heights, 0.0).is_empty());
    }

    #[test]
    fn hidden_chunks_are_saved_and_old_files_open() {
        let mut t = Terrain::generate(1, 1000.0);
        let old = serde_json::to_string(&t).unwrap();
        assert!(!old.contains("sea") && !old.contains("hidden"));
        t.hidden.insert(0);
        assert!(t.is_hidden(position(1, 1)) && !t.is_hidden(position(CHUNK + 1, 1)));
        let back: Terrain = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
        assert_eq!(back, t);
    }

    #[test]
    fn same_seed_same_terrain() {
        let a = Terrain::generate(7, 5000.0);
        assert!(a.valid());
        assert_eq!(a, Terrain::generate(7, 5000.0));
        assert_ne!(a, Terrain::generate(8, 5000.0));
        assert!(a.heights.iter().all(|h| h.abs() <= 5000.0));
    }

    #[test]
    fn chunk_borders_match_at_any_lod() {
        let t = Terrain::generate(3, 8000.0);
        let border = position(CHUNK, 0).x;
        // 두 청크의 경계를 이루는 선분에서 임의의 y의 높이
        let edge_height = |triangles: &[[DVec3; 3]], y: f64| {
            triangles
                .iter()
                .flat_map(|t| (0..3).map(move |k| (t[k], t[(k + 1) % 3])))
                .filter(|(p, q)| (p.x - border).abs() < 1.0 && (q.x - border).abs() < 1.0 && p.y <= y && q.y >= y && q.y > p.y)
                .map(|(p, q)| p.z + (q.z - p.z) * (y - p.y) / (q.y - p.y))
                .next()
                .or_else(|| {
                    triangles
                        .iter()
                        .flat_map(|t| (0..3).map(move |k| (t[k], t[(k + 1) % 3])))
                        .filter(|(p, q)| (p.x - border).abs() < 1.0 && (q.x - border).abs() < 1.0 && q.y <= y && p.y >= y && p.y > q.y)
                        .map(|(p, q)| q.z + (p.z - q.z) * (y - q.y) / (p.y - q.y))
                        .next()
                })
        };
        for left in [1, 2, 4] {
            for right in [1, 2, 4] {
                let a = chunk_triangles(&t.heights, 0, 0, left, [left, right, left, left]);
                let b = chunk_triangles(&t.heights, 1, 0, right, [left, right, right, right]);
                for k in 0..=CHUNK * 2 {
                    let y = position(0, 0).y + k as f64 * SPACING / 2.0;
                    let (za, zb) = (edge_height(&a, y).unwrap(), edge_height(&b, y).unwrap());
                    assert!((za - zb).abs() < 0.01, "LOD {left}/{right} y={y}: {za} {zb}");
                }
            }
        }
    }

    #[test]
    fn brush_and_raycast() {
        let mut t = Terrain::generate(1, 0.0);
        t.brush(Brush::Raise, DVec2::ZERO, 10_000.0, 2000.0, 0.0);
        assert!((Terrain::height_at(&t.heights, DVec2::ZERO).unwrap() - 2000.0).abs() < 1.0);
        assert_eq!(Terrain::height_at(&t.heights, DVec2::new(20_000.0, 0.0)), Some(0.0));
        let hit = Terrain::raycast(&t.heights, DVec3::new(0.0, 0.0, 50_000.0), DVec3::NEG_Z).unwrap();
        assert!((hit.z - 2000.0).abs() < 1.0);
        t.brush(Brush::Flatten, DVec2::ZERO, 10_000.0, 1.0, 500.0);
        assert!((Terrain::height_at(&t.heights, DVec2::ZERO).unwrap() - 500.0).abs() < 1.0);
    }
}
