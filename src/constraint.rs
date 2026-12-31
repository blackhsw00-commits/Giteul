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
    /// 두 변(a-b, c-d)이 평행
    Parallel(usize, usize, usize, usize),
    /// 두 변이 직각
    Perpendicular(usize, usize, usize, usize),
    /// 기준선(상자의 왼쪽 변 0, 아래 변 1)에서 점까지의 거리
    Edge(usize, usize, String),
    /// 두 점을 지나는 기준선(뒤의 두 점)에서 점까지의 거리
    LineDistance(usize, usize, usize, String),
    /// 선분 a-b가 가로축과 이루는 각도 (도). 경로의 구간 방향을 정한다.
    Direction(usize, usize, String),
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
            Constraint::Parallel(..) => tr("Parallel", "평행"),
            Constraint::Perpendicular(..) => tr("Perpendicular", "직각"),
            Constraint::Edge(..) => tr("From edge", "변에서 거리"),
            Constraint::LineDistance(..) => tr("Point to line", "점과 선 거리"),
            Constraint::Direction(..) => tr("Segment angle", "구간 각도"),
        }
    }

    /// 사용하는 점 번호
    pub fn points(&self) -> Vec<usize> {
        self.clone().points_mut().into_iter().map(|i| *i).collect()
    }

    pub fn points_mut(&mut self) -> Vec<&mut usize> {
        match self {
            Constraint::Horizontal(a, b) | Constraint::Vertical(a, b) | Constraint::Coincident(a, b) => vec![a, b],
            Constraint::Distance(a, b, _)
            | Constraint::Radius(a, b, _)
            | Constraint::Symmetric(a, b, _)
            | Constraint::Direction(a, b, _) => vec![a, b],
            Constraint::Angle(a, b, c, _) | Constraint::Midpoint(a, b, c) | Constraint::LineDistance(a, b, c, _) => vec![a, b, c],
            Constraint::Equal(a, b, c, d) | Constraint::Parallel(a, b, c, d) | Constraint::Perpendicular(a, b, c, d) => vec![a, b, c, d],
            Constraint::Offset(a, _, _) | Constraint::Edge(a, _, _) => vec![a],
        }
    }

    /// 점 번호가 겹쳐 뜻이 없어지는지
    fn degenerate(&self) -> bool {
        match *self {
            Constraint::Parallel(a, b, c, d) | Constraint::Perpendicular(a, b, c, d) => a == b || c == d,
            Constraint::LineDistance(p, a, b, _) => a == b || p == a || p == b,
            _ => {
                let used = self.points();
                used.len() > 1 && used[0] == used[1]
            }
        }
    }

    pub fn expr(&mut self) -> Option<&mut String> {
        match self {
            Constraint::Distance(_, _, v)
            | Constraint::Radius(_, _, v)
            | Constraint::Angle(_, _, _, v)
            | Constraint::Offset(_, _, v)
            | Constraint::Edge(_, _, v)
            | Constraint::LineDistance(_, _, _, v)
            | Constraint::Direction(_, _, v) => Some(v),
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
        let cross = |u: [f64; 2], v: [f64; 2]| u[0] * v[1] - u[1] * v[0];
        match *self.c {
            Constraint::Parallel(a, b, c, d) => out.push(cross(sub(a, b), sub(c, d)) / len(c, d).max(1.0)),
            Constraint::Perpendicular(a, b, c, d) => {
                let (u, v) = (sub(a, b), sub(c, d));
                out.push((u[0] * v[0] + u[1] * v[1]) / len(c, d).max(1.0));
            }
            Constraint::Edge(a, axis, _) => out.push(p[a][axis.min(1)] - self.value),
            Constraint::LineDistance(q, a, b, _) => out.push(cross(sub(a, b), sub(a, q)).abs() / len(a, b).max(1.0) - self.value),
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
            Constraint::Direction(a, b, _) => {
                let (sin, cos) = self.value.to_radians().sin_cos();
                let u = sub(a, b);
                let turn = (cos * u[1] - sin * u[0]).atan2(cos * u[0] + sin * u[1]);
                out.push(turn * len(a, b).max(1.0));
            }
        }
    }
}

/// 점을 at에 끼웠을 때 구속의 점 번호를 옮긴다.
pub fn point_inserted(list: &mut [Constraint], at: usize) {
    for c in list {
        c.points_mut().into_iter().filter(|i| **i >= at).for_each(|i| *i += 1);
    }
}

/// 점 at을 지웠을 때: 그 점의 구속은 없애고 나머지 번호를 당긴다.
pub fn point_removed(list: &mut Vec<Constraint>, at: usize) {
    list.retain(|c| !c.points().contains(&at));
    for c in list {
        c.points_mut().into_iter().filter(|i| **i > at).for_each(|i| *i -= 1);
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
        if used.iter().any(|&i| i >= profile.len()) || c.degenerate() {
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

/// 구속 문제의 종류
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum IssueKind {
    /// 이 형상에 적용할 수 없음 (없는 점, 잘못된 수식)
    Invalid,
    /// 같은 구속이 이미 있음
    Duplicate,
    /// 다른 구속과 모순
    Conflict,
    /// 다른 구속으로 이미 정해짐 (과다 구속)
    Redundant,
    /// 혼자서도 만족할 수 없음
    Unsolvable,
}

impl IssueKind {
    /// 형상을 만들 수 없게 하는 문제인지
    pub fn is_error(self) -> bool {
        matches!(self, IssueKind::Invalid | IssueKind::Conflict | IssueKind::Unsolvable)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Issue {
    pub index: usize,
    pub kind: IssueKind,
    /// 함께 원인이 되는 구속 번호
    pub with: Vec<usize>,
    pub message: String,
}

/// 두 구속이 같은 것인지
fn same(a: &Constraint, b: &Constraint) -> bool {
    use Constraint::*;
    match (a, b) {
        (Horizontal(a, b), Horizontal(c, d)) | (Vertical(a, b), Vertical(c, d)) | (Coincident(a, b), Coincident(c, d)) => {
            (a, b) == (c, d) || (a, b) == (d, c)
        }
        (Distance(a, b, v), Distance(c, d, w)) | (Radius(a, b, v), Radius(c, d, w)) => ((a, b) == (c, d) || (a, b) == (d, c)) && v == w,
        _ => a == b,
    }
}

/// 문제가 되는 구속을 하나씩 가려낸다. 모두 만족하고 중복이 없으면 빈 목록.
pub fn diagnose(
    profile: &[[f64; 2]],
    size: [f64; 2],
    fixed: &[(usize, usize)],
    constraints: &[Constraint],
    value: &mut dyn FnMut(&str) -> Result<f64, String>,
) -> Vec<Issue> {
    if constraints.is_empty() || constraints.len() > 60 {
        return match solve(profile, size, fixed, constraints, value) {
            Err(message) => vec![Issue { index: 0, kind: IssueKind::Conflict, with: vec![], message }],
            Ok(_) => vec![],
        };
    }
    if solve(profile, size, fixed, constraints, value).is_ok_and(|s| s.redundant.is_empty()) {
        return vec![];
    }
    let mut out = Vec::new();
    let mut active: Vec<usize> = Vec::new();
    let pick = |list: &[usize]| -> Vec<Constraint> { list.iter().map(|&i| constraints[i].clone()).collect() };
    let numbers = |list: &[usize]| list.iter().map(|i| format!("#{}", i + 1)).collect::<Vec<_>>().join(", ");
    for (i, c) in constraints.iter().enumerate() {
        let mut issue = |kind, with: Vec<usize>, message: String| out.push(Issue { index: i, kind, with, message });
        let mut copy = c.clone();
        let expression = copy.expr().map(|e| value(e));
        if c.points().iter().any(|&p| p >= profile.len()) || c.degenerate() {
            issue(IssueKind::Invalid, vec![], tr("Cannot apply: invalid points", "적용할 수 없음: 점 번호 오류").into());
            continue;
        }
        if let Some(Err(e)) = expression {
            issue(IssueKind::Invalid, vec![], trf!("Cannot apply: {e}", "적용할 수 없음: {e}"));
            continue;
        }
        if let Some(&j) = active.iter().find(|&&j| same(c, &constraints[j])) {
            let n = j + 1;
            issue(IssueKind::Duplicate, vec![j], trf!("Duplicate of #{n}", "#{n}과 중복"));
            continue;
        }
        let mut next = active.clone();
        next.push(i);
        match solve(profile, size, fixed, &pick(&next), value) {
            Ok(solved) => {
                if solved.redundant.contains(&(next.len() - 1)) {
                    issue(
                        IssueKind::Redundant,
                        vec![],
                        tr("Over-constrained: already fixed by others", "과다 구속: 이미 정해진 값").into(),
                    );
                }
                active = next;
            }
            Err(e) => {
                if solve(profile, size, fixed, &pick(&[i]), value).is_err() {
                    issue(IssueKind::Unsolvable, vec![], trf!("Cannot be satisfied: {e}", "만족할 수 없음: {e}"));
                    continue;
                }
                let with: Vec<usize> = active
                    .iter()
                    .copied()
                    .filter(|&j| {
                        let rest: Vec<usize> = next.iter().copied().filter(|&k| k != j).collect();
                        solve(profile, size, fixed, &pick(&rest), value).is_ok()
                    })
                    .collect();
                let message = if with.is_empty() {
                    tr("Conflicts with the constraints above", "위의 구속들과 충돌").into()
                } else {
                    let list = numbers(&with);
                    trf!("Conflicts with {list}", "{list}과(와) 충돌")
                };
                issue(IssueKind::Conflict, with, message);
            }
        }
    }
    out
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
    fn diagnosis_points_at_the_offending_constraint() {
        use Constraint::*;
        let check = |c: &[Constraint]| diagnose(&QUAD, [1000.0, 800.0], &[], c, &mut |e| e.parse().map_err(|_| "bad".to_string()));
        assert!(check(&[Horizontal(0, 1), Distance(0, 1, "600".into())]).is_empty());
        let found = check(&[Distance(0, 1, "600".into()), Horizontal(0, 1), Distance(1, 0, "600".into())]);
        assert_eq!((found[0].index, found[0].kind, found[0].with.clone()), (2, IssueKind::Duplicate, vec![0]));
        let found = check(&[Horizontal(0, 1), Distance(0, 1, "600".into()), Distance(0, 1, "500".into())]);
        assert_eq!((found.len(), found[0].index, found[0].kind, found[0].with.clone()), (1, 2, IssueKind::Conflict, vec![1]));
        let found = check(&[Distance(0, 7, "1".into()), Distance(0, 1, "x".into())]);
        assert!(found.iter().all(|i| i.kind == IssueKind::Invalid) && found.len() == 2);
        let found = check(&[Horizontal(0, 1), Horizontal(2, 3), Parallel(0, 1, 2, 3)]);
        assert_eq!((found[0].index, found[0].kind), (2, IssueKind::Redundant));
    }

    #[test]
    fn a_segment_angle_turns_the_segment() {
        let s = run(&QUAD, &[Constraint::Direction(0, 1, "30".into())]).unwrap();
        let mm: Vec<[f64; 2]> = s.profile.iter().map(|p| [p[0] * 1000.0, p[1] * 800.0]).collect();
        let angle = (mm[1][1] - mm[0][1]).atan2(mm[1][0] - mm[0][0]).to_degrees();
        assert!((angle - 30.0).abs() < 0.01, "{angle}");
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

    #[test]
    fn parallel_perpendicular_and_line_distance() {
        use Constraint::*;
        let c = [
            Horizontal(0, 1),
            Parallel(0, 1, 3, 2),
            Perpendicular(0, 1, 1, 2),
            Edge(0, 1, "80".into()),
            LineDistance(3, 0, 1, "500".into()),
        ];
        let s = run(&QUAD, &c).unwrap();
        let mm: Vec<[f64; 2]> = s.profile.iter().map(|p| [p[0] * 1000.0, p[1] * 800.0]).collect();
        assert!((mm[0][1] - 80.0).abs() < 0.1 && (mm[1][1] - 80.0).abs() < 0.1, "{mm:?}");
        assert!((mm[3][1] - mm[2][1]).abs() < 0.1 && (mm[2][0] - mm[1][0]).abs() < 0.1);
        assert!((mm[3][1] - 580.0).abs() < 0.2);
        assert!(run(&QUAD, &[Parallel(0, 0, 1, 2)]).is_err());
    }

    #[test]
    fn revolve_and_horizontal_sweep_profiles_accept_constraints() {
        use crate::family::{Family, FamilyCategory, Section};
        use Constraint::*;
        let mut f = Family::template(FamilyCategory::GenericModel);
        f.ensure_type_ids();
        let width = f.values(f.types.first()).unwrap()["Width"];
        // 회전 단면: 반지름을 폭의 1/4로
        f.solids[0].profile = vec![[1.0, 0.0], [1.0, 1.0]];
        f.solids[0].constraints = vec![Edge(0, 0, "Width / 4".into()), Vertical(0, 1)];
        f.validate().unwrap();
        let block = f.blocks(f.types.first()).unwrap().remove(0);
        assert!((block.profile[1][0] * width / 2.0 - width / 4.0).abs() < 0.1);
        // 만족할 수 없으면 거부하고 저장된 점은 그대로 둔다.
        let before = f.solids[0].profile.clone();
        f.solids[0].constraints.push(Edge(0, 0, "Width".into()));
        assert!(f.validate().is_err());
        assert_eq!(f.solids[0].profile, before);
        f.solids[0].profile = Vec::new();
        f.solids[0].constraints = Vec::new();
        // 수평 스윕 단면
        let mut section = Section::horizontal_sweep();
        section.constraints = vec![Edge(1, 0, "Width * 0.05".into())];
        f.solids[0].section = Some(section);
        f.validate().unwrap();
        let block = f.blocks(f.types.first()).unwrap().remove(0);
        let x = block.section.unwrap().profile[1][0];
        assert!((x * 0.1 * width - width * 0.05).abs() < 0.1, "{x}");
    }

    #[test]
    fn top_profile_constraints_shape_only_the_top() {
        use crate::family::{Family, FamilyCategory, Section};
        use Constraint::*;
        let mut f = Family::template(FamilyCategory::GenericModel);
        f.ensure_type_ids();
        let width = f.values(f.types.first()).unwrap()["Width"];
        let mut section = Section::blend();
        section.top_constraints = vec![Distance(0, 1, "Width / 4".into())];
        f.solids[0].section = Some(section);
        f.validate().unwrap();
        let block = f.blocks(f.types.first()).unwrap().remove(0).section.unwrap();
        assert!(((block.top[1][0] - block.top[0][0]).abs() * width - width / 4.0).abs() < 0.5);
        assert_eq!(block.profile, Section::blend().profile);
        // 윗면이 없으면 적용할 수 없다.
        f.solids[0].section.as_mut().unwrap().top.clear();
        assert!(f.validate().is_err());
        // 점을 끼우면 윗면 구속의 번호도 옮긴다.
        let mut s = Section::blend();
        s.top_constraints = vec![Horizontal(1, 2)];
        s.insert_point(1, [0.5, 0.0]);
        assert_eq!(s.top_constraints, vec![Horizontal(2, 3)]);
    }

    #[test]
    fn sweep_paths_accept_distance_angle_and_plane_links() {
        use crate::family::{Family, FamilyCategory, Section};
        use Constraint::*;
        let mut f = Family::template(FamilyCategory::GenericModel);
        f.ensure_type_ids();
        let values = f.values(f.types.first()).unwrap();
        let (w, d) = (values["Width"], values["Depth"]);
        let mut section = Section::horizontal_sweep();
        section.path_constraints = vec![Distance(0, 1, "Width / 2".into()), Horizontal(0, 1), Direction(1, 2, "90".into())];
        f.solids[0].section = Some(section);
        f.validate().unwrap();
        let path = f.blocks(f.types.first()).unwrap().remove(0).section.unwrap().path;
        assert!((((path[1][0] - path[0][0]) * w).abs() - w / 2.0).abs() < 0.5, "{path:?}");
        assert!(((path[2][0] - path[1][0]) * w).abs() < 0.5 && (path[2][1] - path[1][1]) * d > 0.0);
        // 수직 스윕 경로
        let mut section = Section::sweep();
        section.path_constraints = vec![Distance(1, 2, "100".into()), Horizontal(1, 2)];
        section.path = vec![[0.0, 0.0], [0.2, 0.0], [0.3, 0.1]];
        f.solids[0].section = Some(section.clone());
        let path = f.blocks(f.types.first()).unwrap().remove(0).section.unwrap().path;
        assert!((((path[2][0] - path[1][0]) * w).abs() - 100.0).abs() < 0.5 && ((path[2][1] - path[1][1]) * d).abs() < 0.5, "{path:?}");
        // 경로 점을 참조 평면에 연결하면 평면을 따라간다.
        let plane = f.add_plane(0, "Rail", "150");
        let mut section = Section::horizontal_sweep();
        section.path_locks = vec![(1, 0, plane)];
        f.solids[0].section = Some(section);
        let at = |f: &Family| {
            let b = f.blocks(f.types.first()).unwrap().remove(0);
            b.min[0] + (b.max[0] - b.min[0]) * b.section.unwrap().path[1][0]
        };
        assert!((at(&f) - 150.0).abs() < 0.1);
        f.planes.iter_mut().find(|p| p.id == plane).unwrap().expr = "200".into();
        assert!((at(&f) - 200.0).abs() < 0.1);
        // 방향을 뒤집어도 같은 점이 연결된다.
        let section = f.solids[0].section.as_mut().unwrap();
        section.reverse_path();
        assert_eq!(section.path_locks, vec![(1, 0, plane)]);
    }

    #[test]
    fn a_conflict_keeps_stored_points_and_names_the_cause() {
        use crate::family::{Family, FamilyCategory, Section};
        use Constraint::*;
        let mut f = Family::template(FamilyCategory::GenericModel);
        f.ensure_type_ids();
        f.solids[0].section = Some(Section::horizontal_sweep());
        let good = f.clone();
        let section = f.solids[0].section.as_mut().unwrap();
        section.path_constraints = vec![Distance(0, 1, "300".into()), Distance(0, 1, "400".into())];
        assert!(f.validate().is_err());
        assert_eq!(f.solids[0].section.as_ref().unwrap().path, Section::horizontal_sweep().path);
        let issues = f.issues(&f.solids[0], f.types.first());
        assert_eq!((issues[2][0].index, issues[2][0].with.clone()), (1, vec![0]));
        assert!(issues[0].is_empty() && issues[1].is_empty());
        // 원인 구속을 지우면 형상이 다시 만들어진다.
        f.solids[0].section.as_mut().unwrap().path_constraints.clear();
        assert_eq!(f, good);
        f.validate().unwrap();
        // 저장 후 다시 읽어도 새 항목이 유지되고, 없는 예전 파일은 기본값이다.
        f.solids[0].section.as_mut().unwrap().path_constraints = vec![Vertical(1, 2)];
        let text = serde_json::to_string(&f).unwrap();
        assert_eq!(serde_json::from_str::<Family>(&text).unwrap(), f);
        let old: Section = serde_json::from_str(r#"{"profile":[[0,0],[1,0],[1,1]]}"#).unwrap();
        assert!(old.top_constraints.is_empty() && old.path_constraints.is_empty() && old.path_locks.is_empty());
    }

    #[test]
    fn profile_rotation_is_continuous_and_stays_inside_the_box() {
        use crate::family::{Family, FamilyCategory, Section};
        let mut f = Family::template(FamilyCategory::GenericModel);
        f.ensure_type_ids();
        f.solids[0].section = Some(Section::sweep());
        let ring = |f: &Family| f.blocks(f.types.first()).unwrap().remove(0).section.unwrap().profile;
        let flat = ring(&f);
        f.solids[0].section.as_mut().unwrap().turn = 33.0;
        f.validate().unwrap();
        let turned = ring(&f);
        assert!(turned != flat && turned.iter().flatten().all(|v| (-1e-9..=1.0 + 1e-9).contains(v)));
        // 저장한 점은 바뀌지 않는다.
        assert_eq!(f.solids[0].section.as_ref().unwrap().profile, flat);
        f.solids[0].section.as_mut().unwrap().turn = 0.0;
        assert_eq!(ring(&f), flat);
    }

    #[test]
    fn renaming_planes_keeps_constraints_and_undo_restores_everything() {
        use crate::family::{Family, FamilyCategory, Section};
        use crate::model::History;
        let mut f = Family::template(FamilyCategory::GenericModel);
        let a = f.add_plane(2, "Base", "100");
        let b = f.add_plane(2, "Shelf", "Base + 50");
        let mut section = Section::extrusion();
        section.locks = vec![(0, 0, f.solids[0].min[0])];
        f.solids[0].section = Some(section);
        let locked = f.solids[0].section.clone();
        f.rename_plane(a, "Ground").unwrap();
        assert_eq!(f.plane_positions(None).unwrap()[&b], 150.0);
        assert_eq!(f.solids[0].section, locked);
        assert!(f.rename_plane(a, "Shelf").is_err() && f.rename_plane(a, "two words").is_err());
        // 점 삭제와 구속 변경을 되돌리면 형상·구속이 함께 돌아온다.
        let mut h: History<Family> = Default::default();
        let before = f.clone();
        h.run(&mut f, |f| {
            let s = f.solids[0].section.as_mut().unwrap();
            s.constraints.push(Constraint::Horizontal(0, 1));
            s.remove_point(0);
        });
        assert_ne!(f, before);
        h.undo(&mut f);
        assert_eq!(f, before);
    }

    /// 돌출에 윗면 단면을 만든 가구 패밀리. 오른쪽 면과 가운데 평면을 쓴다.
    fn tapered() -> (crate::family::Family, u64) {
        use crate::family::{Family, FamilyCategory, Section};
        let mut f = Family::template(FamilyCategory::GenericModel);
        let mid = f.add_plane(0, "Mid", "100");
        let mut section = Section::extrusion();
        section.profile = vec![[0.0, 0.0], [0.8, 0.0], [0.8, 1.0], [0.0, 1.0]];
        section.top = section.profile.clone();
        f.solids[0].section = Some(section);
        (f, mid)
    }

    fn top_x(f: &crate::family::Family, point: usize) -> f64 {
        f.blocks(f.types.first()).unwrap()[0].section.as_ref().unwrap().top[point][0]
    }

    #[test]
    fn top_points_lock_to_planes_and_follow_them() {
        let (mut f, mid) = tapered();
        f.solids[0].section.as_mut().unwrap().top_locks = vec![(1, 0, mid)];
        assert!(f.validate().is_ok(), "{:?}", f.validate());
        let before = top_x(&f, 1);
        f.planes.iter_mut().find(|p| p.id == mid).unwrap().expr = "200".into();
        assert!(top_x(&f, 1) > before);
        assert_eq!(f.blocks(None).unwrap()[0].section.as_ref().unwrap().profile[1][0], 0.8);
        // 이름을 바꿔도 연결은 남고, 쓰는 평면은 지울 수 없다.
        f.rename_plane(mid, "Edge").unwrap();
        assert_eq!(f.solids[0].section.as_ref().unwrap().top_locks, vec![(1, 0, mid)]);
        assert!(f.plane_in_use(mid));
        let file = std::env::temp_dir().join(format!("giteul-toplock-{}.gfa", std::process::id()));
        f.save(&file).unwrap();
        let again = crate::family::Family::load(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert_eq!(again.solids[0].section, f.solids[0].section);
    }

    #[test]
    fn linked_top_points_follow_the_base_and_report_bad_links() {
        let (mut f, mid) = tapered();
        {
            let s = f.solids[0].section.as_mut().unwrap();
            s.top[1][0] = 0.7;
            s.locks = vec![(1, 0, mid)];
            s.top_links = vec![(1, 1)];
        }
        let base = |f: &crate::family::Family| f.blocks(None).unwrap()[0].section.as_ref().unwrap().profile[1][0];
        // 저장한 차이(-0.1)를 유지하며 따라간다.
        assert!((top_x(&f, 1) - (base(&f) - 0.1)).abs() < 1e-9);
        f.planes.iter_mut().find(|p| p.id == mid).unwrap().expr = "200".into();
        assert!((top_x(&f, 1) - (base(&f) - 0.1)).abs() < 1e-9);
        let mut s = f.solids[0].section.clone().unwrap();
        s.top_links = vec![(1, 1), (2, 3)];
        assert!(s.link_error().unwrap().contains("order"));
        s.top_links = vec![(1, 1), (1, 2)];
        assert!(s.link_error().unwrap().contains("duplicate"));
        s.top_links = vec![(1, 1)];
        s.top_locks = vec![(1, 0, mid)];
        assert!(s.link_error().unwrap().contains("over-constrained"));
        s.top_locks.clear();
        s.top.pop();
        assert!(s.link_error().unwrap().contains("point count"));
        // 점을 지우면 연결 번호가 따라간다.
        let mut s = f.solids[0].section.clone().unwrap();
        s.top_links = vec![(2, 2)];
        s.remove_point(0);
        assert_eq!(s.top_links, vec![(1, 1)]);
        s.insert_point(0, [0.1, 0.1]);
        assert_eq!(s.top_links, vec![(2, 2)]);
        s.remove_point(2);
        assert!(s.top_links.is_empty());
    }

    #[test]
    fn a_top_constraint_against_a_lock_is_reported_and_recoverable() {
        let (mut f, mid) = tapered();
        {
            let s = f.solids[0].section.as_mut().unwrap();
            s.top_locks = vec![(0, 0, mid), (1, 0, mid)];
            s.top_constraints = vec![Constraint::Distance(0, 1, "300".into())];
        }
        assert!(f.blocks(f.types.first()).is_err());
        let issues = f.issues(&f.solids[0], f.types.first());
        assert!(!issues[1].is_empty(), "{issues:?}");
        f.solids[0].section.as_mut().unwrap().top_constraints.clear();
        assert!(f.blocks(f.types.first()).is_ok());
    }
}
