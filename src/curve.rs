//! 직선과 원호. 원호는 bulge = tan(중심각/4)로 표현하며 +는 시작→끝이 반시계 방향이다.

use glam::DVec2;

const STEP: f64 = 5.0 * std::f64::consts::PI / 180.0;
const MAX_BULGE: f64 = 20.0;

#[derive(Debug, Clone, Copy)]
pub struct Curve {
    pub a: DVec2,
    pub b: DVec2,
    pub bulge: f64,
}

impl Curve {
    pub fn is_arc(&self) -> bool {
        self.bulge.abs() > 1e-6 && self.a.distance(self.b) > 1e-6
    }
    fn sweep(&self) -> f64 {
        4.0 * self.bulge.atan()
    }
    pub fn center(&self) -> DVec2 {
        let c = self.b - self.a;
        (self.a + self.b) / 2.0 + c.perp() * ((1.0 - self.bulge * self.bulge) / (4.0 * self.bulge))
    }
    pub fn radius(&self) -> f64 {
        self.a.distance(self.b) * (1.0 + self.bulge * self.bulge) / (4.0 * self.bulge.abs())
    }
    pub fn length(&self) -> f64 {
        if self.is_arc() { self.radius() * self.sweep().abs() } else { self.a.distance(self.b) }
    }
    /// 시작점에서 곡선을 따라 s만큼 간 위치
    pub fn point(&self, s: f64) -> DVec2 {
        if !self.is_arc() {
            return self.a + self.tangent(0.0) * s;
        }
        let c = self.center();
        c + DVec2::from_angle(self.sweep() * s / self.length()).rotate(self.a - c)
    }
    pub fn tangent(&self, s: f64) -> DVec2 {
        if !self.is_arc() {
            return (self.b - self.a).normalize_or_zero();
        }
        let radial = (self.point(s) - self.center()).normalize_or_zero();
        radial.perp() * self.bulge.signum()
    }
    /// 가장 가까운 위치 (곡선 거리 s, 곡선까지의 거리). 직선은 s가 범위를 벗어날 수 있다.
    pub fn project(&self, p: DVec2) -> (f64, f64) {
        let length = self.length();
        if !self.is_arc() {
            let s = (p - self.a).dot(self.tangent(0.0));
            return (s, p.distance(self.point(s.clamp(0.0, length))));
        }
        let c = self.center();
        let turn = (self.a - c).angle_to(p - c) * self.bulge.signum();
        let turn = turn.rem_euclid(std::f64::consts::TAU);
        let sweep = self.sweep().abs();
        if turn <= sweep {
            (length * turn / sweep, (p.distance(c) - self.radius()).abs())
        } else if p.distance(self.a) < p.distance(self.b) {
            (0.0, p.distance(self.a))
        } else {
            (length, p.distance(self.b))
        }
    }
    /// 분할점의 곡선 거리 (양 끝 포함)
    pub fn stations(&self) -> Vec<f64> {
        let n = if self.is_arc() { (self.sweep().abs() / STEP).ceil().max(2.0) as usize } else { 1 };
        (0..=n).map(|i| self.length() * i as f64 / n as f64).collect()
    }
    pub fn points(&self) -> Vec<DVec2> {
        self.stations().into_iter().map(|s| self.point(s)).collect()
    }
    /// 시작점, 끝점, 호 위의 한 점으로 만든다. 세 점이 일직선이면 직선.
    pub fn through(a: DVec2, b: DVec2, on: DVec2) -> Self {
        let side = (b - a).perp_dot(on - a);
        if side.abs() < 1e-6 * a.distance(b).max(1.0) {
            return Curve { a, b, bulge: 0.0 };
        }
        let angle = (a - on).angle_to(b - on).abs();
        let bulge = (1.0 / (angle / 2.0).tan()).min(MAX_BULGE);
        Curve { a, b, bulge: if side < 0.0 { bulge } else { -bulge } }
    }
    /// 중심에서 offset만큼 왼쪽으로 평행 이동한 같은 중심각의 곡선
    pub fn offset(&self, offset: f64) -> Self {
        Curve { a: self.a + self.tangent(0.0).perp() * offset, b: self.b + self.tangent(self.length()).perp() * offset, bulge: self.bulge }
    }
}

/// 원의 다각형 근사
pub fn circle(center: DVec2, radius: f64) -> Vec<DVec2> {
    (0..72).map(|i| center + DVec2::from_angle(std::f64::consts::TAU * i as f64 / 72.0) * radius).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arc_through_three_points() {
        let (a, b) = (DVec2::new(-1000.0, 0.0), DVec2::new(1000.0, 0.0));
        for on in [DVec2::new(0.0, -1000.0), DVec2::new(0.0, 1000.0), DVec2::new(0.0, 400.0)] {
            let c = Curve::through(a, b, on);
            assert!(c.project(on).1 < 1e-6, "{on:?}");
            assert!(c.point(0.0).distance(a) < 1e-6 && c.point(c.length()).distance(b) < 1e-6);
        }
        let half = Curve::through(a, b, DVec2::new(0.0, -1000.0));
        assert!((half.length() - std::f64::consts::PI * 1000.0).abs() < 1e-6);
        assert!(half.tangent(0.0).distance(DVec2::new(0.0, -1.0)) < 1e-6);
        assert!((half.offset(100.0).radius() - 900.0).abs() < 1e-6);
    }
}
