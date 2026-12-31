//! 단면의 기하 구속과 해석기, 참조 평면의 등간격(EQ) 구속.
//! 점 좌표(mm)를 변수로 두고 감쇠 최소제곱법으로 푼다. 처음 위치에서 가장 적게 움직이는 해를 찾는다.

use crate::i18n::{tr, trf};
use serde::{Deserialize, Serialize};

/// 점 번호는 단면의 0부터 센 번호. 값 수식은 mm 또는 도.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum Constraint {
    Horizontal(usize, usize),
    Vertical(usize, usize),
    Coincident(usize, usize),
    /// 두 점 사이 거리
    Distance(usize, usize, String),
    /// 중심점과 점 사이의 반지름
    Radius(usize, usize, String),
    /// 가운데 점에서 잰 끼인각 (a, 꼭짓점, c)
    Angle(usize, usize, usize, String),
    /// 점을 두 점의 중앙에 둔다.
    Midpoint(usize, usize, usize),
    /// 단면 상자의 중심선에 대해 대칭 (축 0: 좌우, 1: 앞뒤)
    Symmetric(usize, usize, usize),
    /// 두 변의 길이가 같다.
    Equal(usize, usize, usize, usize),
    /// 상자 중심에서 점까지의 치수 (축 0=X, 1=Y)
    Offset(usize, usize, String),
}

impl Constraint {
    pub fn label(&self) -> &'static str {
        match self {
            Constraint::Horizontal(..) => tr("Horizontal", "수평"),
            Constraint::Vertical(..) => tr("Vertical", "수직"),
            Constraint::Coincident(..) => tr("Coincident", "일치"),
            Constraint::Distance(..) => tr("Distance", "거리"),
            Constraint::Radius(..) => tr("Radius", "반지름"),
            Constraint::Angle(..) => tr("Angle", "각도"),
            Constraint::Midpoint(..) => tr("Center", "중앙"),
            Constraint::Symmetric(..) => tr("Symmetric", "대칭"),
            Constraint::Equal(..) => tr("Equal length", "같은 길이"),
            Constraint::Offset(..) => tr("From center", "중심에서 치수"),
        }
    }

    /// 사용하는 점 번호
    pub fn points(&self) -> Vec<usize> {
        match *self {
            Constraint::Horizontal(a, b) | Constraint::Vertical(a, b) | Constraint::Coincident(a, b) => vec![a, b],
            Constraint::Distance(a, b, _) | Constraint::Radius(a, b, _) | Constraint::Symmetric(a, b, _) => vec![a, b],
            Constraint::Angle(a, b, c, _) | Constraint::Midpoint(a, b, c) => vec![a, b, c],
            Constraint::Equal(a, b, c, d) => vec![a, b, c, d],
            Constraint::Offset(a, _, _) => vec![a],
        }
    }

    pub fn points_mut(&mut self) -> Vec<&mut usize> {
        match self {
            Constraint::Horizontal(a, b) | Constraint::Vertical(a, b) | Constraint::Coincident(a, b) => vec![a, b],
            Constraint::Distance(a, b, _) | Constraint::Radius(a, b, _) | Constraint::Symmetric(a, b, _) => vec![a, b],
            Constraint::Angle(a, b, c, _) | Constraint::Midpoint(a, b, c) => vec![a, b, c],
            Constraint::Equal(a, b, c, d) => vec![a, b, c, d],
            Constraint::Offset(a, _, _) => vec![a],
        }
    }

    pub fn expr(&mut self) -> Option<&mut String> {
        match self {
            Constraint::Distance(_, _, v) | Constraint::Radius(_, _, v) | Constraint::Angle(_, _, _, v) | Constraint::Offset(_, _, v) => {
                Some(v)
            }
            _ => None,
        }
    }
}

/// 값을 계산한 구속
struct Equation<'a> {
    c: &'a Constraint,
    value: f64,
}

impl Equation<'_> {
    /// 0이면 만족하는 잔차 (mm)
    fn residuals(&self, p: &[[f64; 2]], size: [f64; 2], out: &mut Vec<f64>) {
        let sub = |a: usize, b: usize| [p[b][0] - p[a][0], p[b][1] - p[a][1]];
        let len = |a: usize, b: usize| sub(a, b)[0].hypot(sub(a, b)[1]);
        match *self.c {
            Constraint::Horizontal(a, b) => out.push(p[b][1] - p[a][1]),
            Constraint::Vertical(a, b) => out.push(p[b][0] - p[a][0]),
            Constraint::Coincident(a, b) => out.extend(sub(a, b)),
            Constraint::Distance(a, b, _) | Constraint::Radius(a, b, _) => out.push(len(a, b) - self.value),
            Constraint::Angle(a, b, c, _) => {
                let (u, v) = (sub(b, a), sub(b, c));
                let angle = (u[0] * v[1] - u[1] * v[0]).abs().atan2(u[0] * v[0] + u[1] * v[1]);
                // 각도 오차를 호의 길이로 바꿔 다른 잔차와 크기를 맞춘다.
                out.push((angle - self.value.to_radians()) * len(b, a).min(len(b, c)).max(1.0));
            }
            Constraint::Midpoint(m, a, b) => {
                out.push(p[m][0] - (p[a][0] + p[b][0]) / 2.0);
                out.push(p[m][1] - (p[a][1] + p[b][1]) / 2.0);
            }
            Constraint::Symmetric(a, b, axis) => {
                let axis = axis.min(1);
                out.push(p[a][axis] + p[b][axis] - size[axis]);
                out.push(p[a][1 - axis] - p[b][1 - axis]);
            }
            Constraint::Equal(a, b, c, d) => out.push(len(a, b) - len(c, d)),
            Constraint::Offset(a, axis, _) => {
                let axis = axis.min(1);
                out.push(p[a][axis] - size[axis] / 2.0 - self.value);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Solved {
    /// 상자 크기 대비 비율
    pub profile: Vec<[f64; 2]>,
    /// 남은 자유도
    pub free: usize,
    /// 다른 구속과 중복인 구속 번호 (과다 구속)
    pub redundant: Vec<usize>,
}

/// 행을 차례로 더하며 계수를 센다. 새 행이 기존 행의 조합이면 false
fn independent(basis: &mut Vec<Vec<f64>>, mut row: Vec<f64>) -> bool {
    let norm = |r: &[f64]| r.iter().map(|x| x * x).sum::<f64>().sqrt();
    let original = norm(&row);
    for b in basis.iter() {
        let dot: f64 = row.iter().zip(b).map(|(a, b)| a * b).sum();
        row.iter_mut().zip(b).for_each(|(a, b)| *a -= dot * b);
    }
    let rest = norm(&row);
    if rest <= original.max(1.0) * 1e-5 {
        return false;
    }
    row.iter_mut().for_each(|x| *x /= rest);
    basis.push(row);
    true
}

/// 가우스 소거로 Ax = b를 푼다.
fn gauss(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for i in 0..n {
        let pivot = (i..n).max_by(|&x, &y| a[x][i].abs().total_cmp(&a[y][i].abs()))?;
        if a[pivot][i].abs() < 1e-12 {
            return None;
        }
        a.swap(i, pivot);
        b.swap(i, pivot);
        for r in i + 1..n {
            let k = a[r][i] / a[i][i];
            for c in i..n {
                a[r][c] -= k * a[i][c];
            }
            b[r] -= k * b[i];
        }
    }
    for i in (0..n).rev() {
        let done: f64 = (i + 1..n).map(|c| a[i][c] * b[c]).sum();
        b[i] = (b[i] - done) / a[i][i];
    }
    Some(b)
}

/// 구속을 푼다. size는 단면 상자 크기(mm), fixed는 평면에 잠겨 움직이지 않는 (점, 축),
/// value는 수식 계산 함수.
pub fn solve(
    profile: &[[f64; 2]],
    size: [f64; 2],
    fixed: &[(usize, usize)],
    constraints: &[Constraint],
    value: &mut dyn FnMut(&str) -> Result<f64, String>,
) -> Result<Solved, String> {
    if constraints.len() > 200 || profile.len() > 200 {
        return Err(tr("Too many constraints", "구속이 너무 많습니다").into());
    }
    let size = [size[0].max(1e-6), size[1].max(1e-6)];
    let mut equations = Vec::new();
    for c in constraints {
        let used = c.points();
        if used.iter().any(|&i| i >= profile.len()) || (used.len() > 1 && used[0] == used[1]) {
            return Err(trf!("{}: invalid points", "{}: 점 번호 오류", c.label()));
        }
        let mut c2 = c.clone();
        let v = match c2.expr() {
            Some(expr) => value(expr).map_err(|e| format!("{}: {e}", c.label()))?,
            None => 0.0,
        };
        equations.push(Equation { c, value: v });
    }
    let mut p: Vec<[f64; 2]> = profile.iter().map(|q| [q[0] * size[0], q[1] * size[1]]).collect();
    let variables: Vec<(usize, usize)> = (0..p.len()).flat_map(|i| [(i, 0), (i, 1)]).filter(|v| !fixed.contains(v)).collect();
    let residuals = |p: &[[f64; 2]]| {
        let mut r = Vec::new();
        equations.iter().for_each(|e| e.residuals(p, size, &mut r));
        r
    };
    // 행: 잔차, 열: 변수
    let jacobian = |p: &[[f64; 2]], rows: usize| {
        let mut j = vec![vec![0.0; variables.len()]; rows];
        for (k, &(i, axis)) in variables.iter().enumerate() {
            let mut q = p.to_vec();
            q[i][axis] += 1e-4;
            let up = residuals(&q);
            q[i][axis] -= 2e-4;
            let down = residuals(&q);
            for r in 0..rows {
                j[r][k] = (up[r] - down[r]) / 2e-4;
            }
        }
        j
    };
    let cost = |r: &[f64]| r.iter().map(|x| x * x).sum::<f64>();
    let mut damping = 1e-3;
    for _ in 0..200 {
        let r = residuals(&p);
        if cost(&r) < 1e-12 || variables.is_empty() {
            break;
        }
        let j = jacobian(&p, r.len());
        let n = variables.len();
        let mut a = vec![vec![0.0; n]; n];
        let mut b = vec![0.0; n];
        for (row, res) in j.iter().zip(&r) {
            for x in 0..n {
                b[x] -= row[x] * res;
                for y in 0..n {
                    a[x][y] += row[x] * row[y];
                }
            }
        }
        (0..n).for_each(|x| a[x][x] += damping);
        let Some(step) = gauss(a, b) else { break };
        let mut next = p.clone();
        for (&(i, axis), d) in variables.iter().zip(step) {
            next[i][axis] += d;
        }
        if cost(&residuals(&next)) < cost(&r) {
            p = next;
            damping = (damping * 0.3).max(1e-9);
        } else {
            damping *= 10.0;
            if damping > 1e9 {
                break;
            }
        }
    }
    // 남은 오차가 가장 큰 구속을 원인으로 알린다.
    let worst = equations
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let mut r = Vec::new();
            e.residuals(&p, size, &mut r);
            (i, r.iter().fold(0.0f64, |m, x| m.max(x.abs())))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((i, error)) = worst.filter(|w| w.1 > 0.05) {
        return Err(trf!(
            "Constraints conflict: #{} {} is off by {error:.1} mm",
            "구속이 충돌합니다: #{} {} 오차 {error:.1}mm",
            i + 1,
            constraints[i].label()
        ));
    }
    let rows = residuals(&p).len();
    let j = jacobian(&p, rows);
    let mut basis = Vec::new();
    let mut redundant = Vec::new();
    let mut row = 0;
    for (i, e) in equations.iter().enumerate() {
        let mut r = Vec::new();
        e.residuals(&p, size, &mut r);
        let mut added = false;
        for _ in 0..r.len() {
            added |= independent(&mut basis, j[row].clone());
            row += 1;
        }
        if !added {
            redundant.push(i);
        }
    }
    Ok(Solved {
        profile: p.iter().map(|q| [q[0] / size[0], q[1] / size[1]]).collect(),
        free: variables.len().saturating_sub(basis.len()),
        redundant,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(profile: &[[f64; 2]], c: &[Constraint]) -> Result<Solved, String> {
        solve(profile, [1000.0, 800.0], &[], c, &mut |e| e.parse().map_err(|_| "bad".to_string()))
    }

    const QUAD: [[f64; 2]; 4] = [[0.1, 0.1], [0.9, 0.15], [0.85, 0.9], [0.1, 0.85]];

    #[test]
    fn a_skewed_quad_becomes_a_dimensioned_rectangle() {
        use Constraint::*;
        let c = [
            Horizontal(0, 1),
            Horizontal(3, 2),
            Vertical(0, 3),
            Vertical(1, 2),
            Distance(0, 1, "600".into()),
            Distance(1, 2, "400".into()),
        ];
        let s = run(&QUAD, &c).unwrap();
        let mm: Vec<[f64; 2]> = s.profile.iter().map(|p| [p[0] * 1000.0, p[1] * 800.0]).collect();
        assert!((mm[1][0] - mm[0][0] - 600.0).abs() < 0.1 && (mm[2][1] - mm[1][1] - 400.0).abs() < 0.1);
        assert!((mm[0][1] - mm[1][1]).abs() < 0.1 && (mm[0][0] - mm[3][0]).abs() < 0.1);
        // 위치 2개만 자유롭다.
        assert_eq!((s.free, s.redundant.len()), (2, 0));
    }

    #[test]
    fn conflicts_and_over_constraint_are_told_apart() {
        use Constraint::*;
        let repeated = run(&QUAD, &[Distance(0, 1, "600".into()), Distance(0, 1, "600".into())]).unwrap();
        assert_eq!(repeated.redundant, [1]);
        let error = run(&QUAD, &[Distance(0, 1, "600".into()), Distance(0, 1, "500".into())]).unwrap_err();
        assert!(error.contains('#'), "{error}");
        assert!(run(&QUAD, &[Distance(0, 9, "1".into())]).is_err());
    }

    #[test]
    fn angle_center_symmetry_and_equal_length() {
        use Constraint::*;
        let c = [Symmetric(0, 1, 0), Angle(1, 0, 3, "90".into()), Equal(0, 1, 0, 3), Offset(0, 0, "-200".into())];
        let s = run(&QUAD, &c).unwrap();
        let mm: Vec<[f64; 2]> = s.profile.iter().map(|p| [p[0] * 1000.0, p[1] * 800.0]).collect();
        assert!((mm[0][0] - 300.0).abs() < 0.1 && (mm[1][0] - 700.0).abs() < 0.1);
        assert!(((mm[3][1] - mm[0][1]).hypot(mm[3][0] - mm[0][0]) - 400.0).abs() < 0.2);
        let middle = run(&QUAD, &[Midpoint(1, 0, 2)]).unwrap();
        let p = middle.profile;
        assert!((p[1][0] - (p[0][0] + p[2][0]) / 2.0).abs() < 1e-4);
    }

    #[test]
    fn family_constraints_drive_geometry_from_parameters() {
        use crate::family::{Family, FamilyCategory, Section};
        let mut f = Family::template(FamilyCategory::GenericModel);
        let width = f.params[0].name.clone();
        let mut section = Section { profile: QUAD.to_vec(), ..Default::default() };
        section.constraints = vec![
            Constraint::Horizontal(0, 1),
            Constraint::Vertical(1, 2),
            Constraint::Horizontal(2, 3),
            Constraint::Vertical(3, 0),
            Constraint::Distance(0, 1, format!("{width}/2")),
        ];
        f.solids[0].section = Some(section);
        f.ensure_type_ids();
        f.validate().unwrap();
        let size = |f: &Family| {
            let blocks = f.blocks(f.types.first()).unwrap();
            let p = &blocks[0].section.as_ref().unwrap().profile;
            (p[1][0] - p[0][0]) * (blocks[0].max[0] - blocks[0].min[0])
        };
        let full = f.values(f.types.first()).unwrap()[&width];
        assert!((size(&f) - full / 2.0).abs() < 0.1);
        // 매개변수를 바꾸면 형상이 따라간다.
        f.params[0].value = full * 1.5;
        f.types[0].values.clear();
        assert!((size(&f) - full * 0.75).abs() < 0.1);
        // 평면 사이 치수와 등간격, 순환 참조
        let a = f.add_plane(2, "Shelf1", "0");
        let b = f.add_plane(2, "Shelf2", "Shelf3 - 100");
        let c = f.add_plane(2, "Shelf3", "Shelf1 + 900");
        let at = f.plane_positions(f.types.first()).unwrap();
        assert_eq!((at[&b], at[&c]), (800.0, 900.0));
        f.equal_spacing = vec![vec![a, b, c]];
        assert_eq!(f.plane_positions(f.types.first()).unwrap()[&b], 450.0);
        f.planes.iter_mut().find(|p| p.id == a).unwrap().expr = "Shelf2".into();
        assert!(f.plane_positions(f.types.first()).is_err());
    }
}
