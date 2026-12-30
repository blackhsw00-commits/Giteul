//! 벽 편집: 모서리 정리, 분할, 간격띄우기

use crate::curve::Curve;
use crate::i18n::tr;
use crate::model::*;
use glam::DVec2;

impl Lock {
    /// 잠근 대상 객체
    fn targets(&self) -> Vec<u64> {
        match *self {
            Lock::Length { wall, .. } | Lock::Radius { wall, .. } => vec![wall],
            Lock::Spacing { first, second, .. } => vec![first, second],
            Lock::Opening { id, .. } | Lock::Dimension { id, .. } => vec![id],
        }
    }

    fn same_target(&self, other: &Lock) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other) && {
            let (mut a, mut b) = (self.targets(), other.targets());
            a.sort_unstable();
            b.sort_unstable();
            a == b
        }
    }
}

fn pinned() -> String {
    tr("The element is pinned", "고정된 객체입니다").into()
}

impl Project {
    fn straight(&self, id: u64) -> Result<(DVec2, DVec2), String> {
        match self.element(id).map(|e| &e.kind) {
            Some(Kind::Wall { a, b, bulge, .. }) if *bulge == 0.0 => Ok((*a, *b)),
            _ => Err(tr("Only straight walls are supported", "직선 벽만 지원합니다").into()),
        }
    }

    /// 벽 끝점을 바꾼다. 문·창은 제자리를 지키고, 벽 밖으로 벗어나면 지운다.
    pub(crate) fn set_ends(&mut self, id: u64, new_a: DVec2, new_b: DVec2) {
        if self.pinned.contains(&id) {
            return;
        }
        let Ok((a, b)) = self.straight(id) else { return };
        let shift = (new_a - a).dot((b - a).normalize_or_zero());
        if let Some(Kind::Wall { a, b, .. }) = self.element_mut(id).map(|e| &mut e.kind) {
            (*a, *b) = (new_a, new_b);
        }
        let length = new_a.distance(new_b);
        let mut lost = Vec::new();
        for e in &mut self.elements {
            let width = self.types.iter().find(|t| t.id == e.type_id).map_or(0.0, |t| t.width);
            if let Kind::Opening { host, along, .. } = &mut e.kind {
                if *host == id {
                    *along -= shift;
                    if *along < width / 2.0 || *along > length - width / 2.0 {
                        lost.push(e.id);
                    }
                }
            }
        }
        self.elements.retain(|e| !lost.contains(&e.id));
    }

    /// 점에서 가장 가까운 직선 (벽 면·중심선, 그리드, 밑그림)
    pub fn reference_line(&self, level: u64, p: DVec2, tol: f64) -> Option<(DVec2, DVec2)> {
        let distance = |&(a, b): &(DVec2, DVec2)| {
            let d = b - a;
            p.distance(a + d * ((p - a).dot(d) / d.length_squared()).clamp(0.0, 1.0))
        };
        let mut lines: Vec<(DVec2, DVec2)> = self.grids.iter().map(|g| (g.a, g.b)).collect();
        for e in &self.elements {
            if matches!(e.kind, Kind::Wall { base, bulge, .. } if base == level && bulge == 0.0) {
                lines.extend(self.wall_lines(e.id));
            }
        }
        lines.extend(self.underlays.iter().filter(|u| u.level == level).flat_map(|u| u.lines.iter().map(|l| (l[0], l[1]))));
        lines.into_iter().filter(|l| l.0.distance(l.1) > 1.0 && distance(l) <= tol).min_by(|a, b| distance(a).total_cmp(&distance(b)))
    }

    /// 직선 벽의 중심선과 두 면
    fn wall_lines(&self, id: u64) -> Vec<(DVec2, DVec2)> {
        let Some(w) = self.wall_shape(id).filter(|w| !w.curve.is_arc()) else { return vec![] };
        let n = w.curve.tangent(0.0).perp() * w.half;
        [DVec2::ZERO, n, -n].into_iter().map(|o| (w.curve.a + o, w.curve.b + o)).collect()
    }

    /// 벽의 면이나 중심선(`pick`에 가까운 것)을 기준선에 맞춘다. 이어진 직각 벽은 따라 늘어난다.
    pub fn align_wall(&mut self, id: u64, pick: DVec2, reference: (DVec2, DVec2)) -> Result<(), String> {
        if self.pinned.contains(&id) {
            return Err(pinned());
        }
        let (a, b) = self.straight(id)?;
        let dir = (b - a).normalize_or_zero();
        let (from, to) = reference;
        if dir.perp_dot((to - from).normalize_or_zero()).abs() > 0.01 {
            return Err(tr("The wall is not parallel to the reference", "벽이 기준선과 평행하지 않습니다").into());
        }
        let n = dir.perp();
        let side = |l: &(DVec2, DVec2)| (pick - l.0).dot(n).abs();
        let Some(line) = self.wall_lines(id).into_iter().min_by(|x, y| side(x).total_cmp(&side(y))) else { return Err(String::new()) };
        let shift = n * (from - line.0).dot(n);
        // 끝점이 붙어 있고 이동 방향으로 뻗은 벽만 함께 늘린다.
        let joined: Vec<(u64, DVec2, DVec2)> = self
            .elements
            .iter()
            .filter(|e| e.id != id && !self.pinned.contains(&e.id))
            .filter_map(|e| {
                let (c, d) = self.straight(e.id).ok()?;
                if (d - c).normalize_or_zero().perp_dot(n).abs() > 0.01 {
                    return None;
                }
                let near = |p: DVec2| p.distance(a) < 1.0 || p.distance(b) < 1.0;
                let moved = |p: DVec2| if near(p) { p + shift } else { p };
                (near(c) || near(d)).then(|| (e.id, moved(c), moved(d)))
            })
            .collect();
        if let Some(Kind::Wall { a, b, .. }) = self.element_mut(id).map(|e| &mut e.kind) {
            (*a, *b) = (*a + shift, *b + shift);
        }
        for (other, c, d) in joined {
            self.set_ends(other, c, d);
        }
        Ok(())
    }

    /// 원본의 유형을 같은 분류의 다른 객체에 입힌다.
    pub fn match_type(&mut self, source: u64, target: u64) -> Result<(), String> {
        if self.pinned.contains(&target) {
            return Err(pinned());
        }
        let category = |id: u64| self.element(id).and_then(|e| self.ty(e.type_id)).map(|t| (t.category, t.id));
        let (Some(from), Some(to)) = (category(source), category(target)) else { return Err(String::new()) };
        if from.0 != to.0 {
            return Err(tr("The categories are different", "분류가 다릅니다").into());
        }
        if let Some(e) = self.element_mut(target) {
            e.type_id = from.1;
        }
        Ok(())
    }

    /// 특성 창에서 고친 객체를 반영한다. 고정한 객체는 바꾸지 않는다.
    pub fn replace_element(&mut self, element: Element) {
        if !self.pinned.contains(&element.id) {
            if let Some(old) = self.element_mut(element.id) {
                *old = element;
            }
        }
    }

    /// 문·창을 벽 시작점에서 along 위치로 옮긴다.
    pub fn set_opening_along(&mut self, id: u64, along: f64) -> Result<(), String> {
        if self.pinned.contains(&id) {
            return Err(pinned());
        }
        let Some((type_id, Kind::Opening { host, .. })) = self.element(id).map(|e| (e.type_id, e.kind.clone())) else { return Ok(()) };
        let width = self.ty(type_id).map_or(0.0, |t| t.width);
        let Some(fitted) = self.fit_opening(host, along, width, id) else {
            return Err(tr("It does not fit there", "그 위치에는 놓을 수 없습니다").into());
        };
        if let Some(Kind::Opening { along, .. }) = self.element_mut(id).map(|e| &mut e.kind) {
            *along = fitted;
        }
        Ok(())
    }

    /// Space 키: 문·창은 안팎 반전, 가구·기둥은 90도 회전, 벽은 뒤집기.
    pub fn turn(&mut self, id: u64) {
        if self.pinned.contains(&id) {
            return;
        }
        match self.element_mut(id).map(|e| &mut e.kind) {
            Some(Kind::Opening { flip, .. }) => *flip = !*flip,
            Some(Kind::Component { angle, .. } | Kind::Column { angle, .. }) => {
                *angle = (*angle + std::f64::consts::FRAC_PI_2) % std::f64::consts::TAU
            }
            Some(Kind::Wall { .. }) => self.flip_wall(id),
            _ => {}
        }
    }

    pub fn detach_from_roof(&mut self, wall: u64) {
        if !self.pinned.contains(&wall) {
            self.attached.remove(&wall);
        }
    }

    fn ends_of(&self, wall: u64) -> Option<(DVec2, DVec2)> {
        self.straight(wall).ok()
    }

    pub fn dimension_length(&self, id: u64) -> Option<f64> {
        self.dimensions.iter().find(|d| d.id == id).map(|d| d.a.distance(d.b))
    }

    /// 잠근 영구 치수: 한쪽 측정 객체만 움직였으면 다른 쪽을 같은 만큼 따라 옮긴다.
    fn follow_dimension(&mut self, before: &Project, id: u64, value: f64) -> bool {
        self.update_dimensions();
        let Some(d) = self.dimensions.iter().find(|d| d.id == id).cloned() else { return true };
        if (d.a.distance(d.b) - value).abs() <= 0.5 {
            return true;
        }
        let Some(old) = before.dimensions.iter().find(|d| d.id == id) else { return false };
        let (first, second) = (d.a - old.a, d.b - old.b);
        let (anchor, moved) = match (first.length() > 1e-6, second.length() > 1e-6) {
            (true, false) => (d.anchors[1], first),
            (false, true) => (d.anchors[0], second),
            _ => return false,
        };
        let Some((other, _)) = anchor else { return false };
        if self.pinned.contains(&other) {
            return false;
        }
        let Some(dir) = (old.b - old.a).try_normalize() else { return false };
        self.move_joined(&[other], dir * moved.dot(dir));
        self.update_dimensions();
        true
    }

    pub fn radius_of(&self, wall: u64) -> Option<f64> {
        let Some(Kind::Wall { a, b, bulge, .. }) = self.element(wall).map(|e| e.kind.clone()) else { return None };
        let curve = crate::curve::Curve { a, b, bulge };
        curve.is_arc().then(|| curve.radius())
    }

    /// 두 벽이 나란하면 첫 벽에서 둘째 벽까지의 부호 있는 거리.
    pub fn spacing(&self, first: u64, second: u64) -> Option<f64> {
        let ((a, b), (c, d)) = (self.ends_of(first)?, self.ends_of(second)?);
        let dir = (b - a).try_normalize()?;
        ((d - c).normalize_or_zero().perp_dot(dir).abs() < 1e-3).then(|| (c - a).dot(dir.perp()))
    }

    /// 지금 값으로 잠그거나, 이미 잠겨 있으면 푼다.
    pub fn toggle_lock(&mut self, lock: Lock) {
        match self.locks.iter().position(|l| l.same_target(&lock)) {
            Some(i) => {
                self.locks.remove(i);
            }
            None => self.locks.push(lock),
        }
    }

    pub fn is_locked(&self, lock: &Lock) -> bool {
        self.locks.iter().any(|l| l.same_target(lock))
    }

    /// 편집 뒤에 잠근 치수를 유지한다. 간격은 상대 벽이, 문·창은 거리가 따라간다.
    /// 유지할 수 없으면 Err이고, 호출한 쪽은 편집 전 상태로 되돌린다.
    pub fn enforce_locks(&mut self, before: &Project) -> Result<(), String> {
        let conflict = || {
            tr("This conflicts with a locked dimension. Unlock it first", "잠긴 치수와 충돌합니다. 먼저 잠금을 해제하십시오").to_string()
        };
        // 지워진 객체의 잠금은 버린다.
        let mut locks = std::mem::take(&mut self.locks);
        locks.retain(|l| match l {
            Lock::Dimension { id, .. } => self.dimensions.iter().any(|d| d.id == *id),
            _ => l.targets().iter().all(|id| self.element(*id).is_some()),
        });
        for lock in &mut locks {
            match lock {
                Lock::Length { .. } | Lock::Radius { .. } => {}
                Lock::Dimension { id, value } => {
                    if !self.follow_dimension(before, *id, *value) {
                        return Err(conflict());
                    }
                }
                Lock::Spacing { first, second, value } => {
                    let (first, second) = (*first, *second);
                    let Some(now) = self.spacing(first, second) else { continue };
                    if (now.abs() - *value).abs() <= 0.5 {
                        continue;
                    }
                    let moved = |id: u64| self.ends_of(id) != before.ends_of(id);
                    let (lead, follow) = match (moved(first), moved(second)) {
                        (true, false) => (first, second),
                        (false, true) => (second, first),
                        _ => return Err(conflict()),
                    };
                    if self.pinned.contains(&follow) {
                        return Err(conflict());
                    }
                    let (Some(gap), Some((a, b)), Some((old, _))) =
                        (before.spacing(lead, follow), self.ends_of(lead), self.ends_of(follow))
                    else {
                        return Err(conflict());
                    };
                    let normal = (b - a).normalize_or_zero().perp();
                    self.move_joined(&[follow], normal * (gap - (old - a).dot(normal)));
                }
                Lock::Opening { id, value } => {
                    let Some(Kind::Opening { host, along, .. }) = self.element(*id).map(|e| e.kind.clone()) else { continue };
                    // 벽을 뒤집으면 시작점이 바뀌므로 거리를 새 시작점 기준으로 바꾼다.
                    if let (Some((a, b)), Some((c, d))) = (before.ends_of(host), self.ends_of(host)) {
                        if a == d && b == c {
                            *value = a.distance(b) - *value;
                        }
                    }
                    if (along - *value).abs() <= 0.5 {
                        continue;
                    }
                    if before.ends_of(host) == self.ends_of(host) {
                        return Err(conflict());
                    }
                    let fitted = self.ty(self.element(*id).map_or(0, |e| e.type_id)).map(|t| t.width);
                    let fitted = fitted.and_then(|w| self.fit_opening(host, *value, w, *id));
                    if fitted.is_none_or(|f| (f - *value).abs() > 0.5) {
                        return Err(conflict());
                    }
                    if let Some(Kind::Opening { along, .. }) = self.element_mut(*id).map(|e| &mut e.kind) {
                        *along = *value;
                    }
                }
            }
        }
        // 마지막으로 모든 잠금이 지켜졌는지 확인한다.
        let kept = locks.iter().all(|lock| match *lock {
            Lock::Length { wall, value } => self.ends_of(wall).is_some_and(|(a, b)| (a.distance(b) - value).abs() <= 0.5),
            Lock::Spacing { first, second, value } => self.spacing(first, second).is_some_and(|s| (s.abs() - value).abs() <= 0.5),
            Lock::Opening { .. } => true,
            Lock::Dimension { id, value } => self.dimension_length(id).is_some_and(|d| (d - value).abs() <= 0.5),
            Lock::Radius { wall, value } => self.radius_of(wall).is_some_and(|r| (r - value).abs() <= 0.5),
        });
        self.locks = locks;
        if kept { Ok(()) } else { Err(conflict()) }
    }

    /// 두 벽을 연장하거나 잘라 모서리를 만든다. 클릭한 쪽이 남는다. 곡선 벽도 지원한다.
    pub fn trim_corner(&mut self, first: u64, keep_first: DVec2, second: u64, keep_second: DVec2) -> Result<(), String> {
        let (c1, c2) = (self.wall_curve(first)?.0, self.wall_curve(second)?.0);
        let found = if first == second { vec![] } else { intersections(&c1, &c2) };
        // 두 벽의 끝에서 가장 가까운 교점을 모서리로 쓴다.
        let cost = |x: &DVec2| c1.a.distance(*x).min(c1.b.distance(*x)) + c2.a.distance(*x).min(c2.b.distance(*x));
        let Some(x) = found.into_iter().min_by(|p, q| cost(p).total_cmp(&cost(q))) else {
            return Err(tr("The walls do not meet", "두 벽이 만나지 않습니다").into());
        };
        if self.movable(&[first, second]).len() < 2 {
            return Err(pinned());
        }
        let keep_error = || tr("Click the part of each wall to keep", "각 벽에서 남길 쪽을 클릭하십시오").to_string();
        let a = trimmed(&c1, keep_first, x).ok_or_else(keep_error)?;
        let b = trimmed(&c2, keep_second, x).ok_or_else(keep_error)?;
        for (id, old, new) in [(first, c1, a), (second, c2, b)] {
            if old.is_arc() {
                self.set_arc(id, old, new);
            } else {
                self.set_ends(id, new.a, new.b);
            }
        }
        Ok(())
    }

    /// boundary까지 target 벽만 늘리거나 자른다. keep은 남길 쪽.
    pub fn extend_to(&mut self, boundary: u64, target: u64, keep: DVec2) -> Result<(), String> {
        let (c1, c2) = (self.wall_curve(boundary)?.0, self.wall_curve(target)?.0);
        let cost = |x: &DVec2| c2.a.distance(*x).min(c2.b.distance(*x));
        let found = if boundary == target { vec![] } else { intersections(&c1, &c2) };
        let Some(x) = found.into_iter().min_by(|p, q| cost(p).total_cmp(&cost(q))) else {
            return Err(tr("The walls do not meet", "두 벽이 만나지 않습니다").into());
        };
        if self.movable(&[target]).is_empty() {
            return Err(pinned());
        }
        let new =
            trimmed(&c2, keep, x).ok_or_else(|| tr("Click the part of the wall to keep", "벽에서 남길 쪽을 클릭하십시오").to_string())?;
        if c2.is_arc() {
            self.set_arc(target, c2, new);
        } else {
            self.set_ends(target, new.a, new.b);
        }
        Ok(())
    }

    /// 같은 원 위에서 호의 양 끝을 바꾼다. 문·창은 제자리에 두고, 벽 밖으로 나가면 지운다.
    fn set_arc(&mut self, id: u64, old: Curve, new: Curve) {
        if self.pinned.contains(&id) {
            return;
        }
        let Some(before) = self.wall_shape(id).map(|w| w.curve) else { return };
        let openings: Vec<(u64, DVec2)> = self
            .elements
            .iter()
            .filter_map(|e| match e.kind {
                Kind::Opening { host, along, .. } if host == id => Some((e.id, before.point(along))),
                _ => None,
            })
            .collect();
        if let Some(Kind::Wall { a, b, bulge, .. }) = self.element_mut(id).map(|e| &mut e.kind) {
            (*a, *b, *bulge) = (new.a, new.b, new.bulge);
        }
        debug_assert!(old.is_arc());
        let Some(after) = self.wall_shape(id).map(|w| w.curve) else { return };
        let mut lost = Vec::new();
        for (opening, point) in openings {
            let (s, distance) = after.project(point);
            let width = self.element(opening).and_then(|e| self.ty(e.type_id)).map_or(0.0, |t| t.width);
            if distance > 1.0 || s < width / 2.0 || s > after.length() - width / 2.0 {
                lost.push(opening);
            } else if let Some(Kind::Opening { along, .. }) = self.element_mut(opening).map(|e| &mut e.kind) {
                *along = s;
            }
        }
        self.elements.retain(|e| !lost.contains(&e.id));
    }

    fn wall_curve(&self, id: u64) -> Result<(crate::curve::Curve, crate::curve::Curve), String> {
        let location = match self.element(id).map(|e| &e.kind) {
            Some(Kind::Wall { a, b, bulge, .. }) => crate::curve::Curve { a: *a, b: *b, bulge: *bulge },
            _ => return Err(tr("Click a wall", "벽을 클릭하십시오").into()),
        };
        // 문·창의 위치(along)는 벽 중심선을 따라 잰다.
        let center = self.wall_shape(id).map(|w| w.curve).ok_or_else(String::new)?;
        Ok((location, center))
    }

    /// 점 위치에서 벽을 둘로 나눈다. 곡선 벽도 지원한다.
    pub fn split_wall(&mut self, id: u64, at: DVec2) -> Result<u64, String> {
        if self.pinned.contains(&id) {
            return Err(pinned());
        }
        let (location, center) = self.wall_curve(id)?;
        let s = center.project(at).0;
        if s < 100.0 || s > center.length() - 100.0 {
            return Err(tr("Too close to the end of the wall", "벽 끝에 너무 가깝습니다").into());
        }
        if self.openings(id).iter().any(|o| o.0 < s && s < o.1) {
            return Err(tr("Cannot split through a door or window", "문·창 위치에서는 나눌 수 없습니다").into());
        }
        let Some(mut wall) = self.element(id).cloned() else { return Err(String::new()) };
        let fraction = s / center.length();
        let x = location.point(location.length() * fraction);
        let sweep = 4.0 * location.bulge.atan();
        let (first, second) = ((sweep * fraction / 4.0).tan(), (sweep * (1.0 - fraction) / 4.0).tan());
        let new = self.take_id();
        wall.id = new;
        if let Kind::Wall { a, bulge, .. } = &mut wall.kind {
            (*a, *bulge) = (x, second);
        }
        self.elements.push(wall);
        if self.unjoined.remove(&(id, 1)) {
            self.unjoined.insert((new, 1));
        }
        for e in &mut self.elements {
            if let Kind::Opening { host, along, .. } = &mut e.kind {
                if *host == id && *along > s {
                    (*host, *along) = (new, *along - s);
                }
            }
        }
        if let Some(Kind::Wall { b, bulge, .. }) = self.element_mut(id).map(|e| &mut e.kind) {
            (*b, *bulge) = (x, first);
        }
        Ok(new)
    }

    /// 벽을 `side` 쪽으로 거리만큼 띄워 복사한다. 곡선 벽은 같은 중심의 호가 된다.
    pub fn offset_wall(&mut self, id: u64, distance: f64, side: DVec2) -> Result<u64, String> {
        let (location, _) = self.wall_curve(id)?;
        let s = location.project(side).0.clamp(0.0, location.length());
        let left = (side - location.point(s)).dot(location.tangent(s).perp()) >= 0.0;
        let signed = if left { distance } else { -distance };
        // 호의 안쪽으로는 반지름보다 적게 띄워야 한다.
        if location.is_arc() && signed * location.bulge.signum() > location.radius() - 100.0 {
            return Err(tr("The distance is larger than the arc radius", "거리가 호의 반지름보다 큽니다").into());
        }
        let moved = location.offset(signed);
        let Some(mut wall) = self.element(id).cloned() else { return Err(String::new()) };
        wall.id = self.take_id();
        if let Kind::Wall { a, b, .. } = &mut wall.kind {
            (*a, *b) = (moved.a, moved.b);
        }
        let new = wall.id;
        self.elements.push(wall);
        Ok(new)
    }
}

/// 두 직선·원의 교점 (벽의 연장선 포함)
fn intersections(p: &Curve, q: &Curve) -> Vec<DVec2> {
    match (p.is_arc(), q.is_arc()) {
        (false, false) => {
            let (d, e) = (p.b - p.a, q.b - q.a);
            let det = d.perp_dot(e);
            if det.abs() < 1e-3 { vec![] } else { vec![p.a + d * ((q.a - p.a).perp_dot(e) / det)] }
        }
        (false, true) => line_circle(p, q),
        (true, false) => line_circle(q, p),
        (true, true) => {
            let (c, d, r, t) = (p.center(), q.center(), p.radius(), q.radius());
            let gap = c.distance(d);
            if gap < 1e-6 || gap > r + t + 1e-6 || gap < (r - t).abs() - 1e-6 {
                return vec![];
            }
            let along = (r * r - t * t + gap * gap) / (2.0 * gap);
            let high = (r * r - along * along).max(0.0).sqrt();
            let u = (d - c) / gap;
            vec![c + u * along + u.perp() * high, c + u * along - u.perp() * high]
        }
    }
}

fn line_circle(line: &Curve, arc: &Curve) -> Vec<DVec2> {
    let u = (line.b - line.a).normalize_or_zero();
    let foot = line.a + u * (arc.center() - line.a).dot(u);
    let inside = arc.radius().powi(2) - foot.distance_squared(arc.center());
    if inside < -1.0 {
        return vec![];
    }
    let h = inside.max(0.0).sqrt();
    vec![foot + u * h, foot - u * h]
}

/// x에서 잘랐을 때 keep 쪽에 남는 곡선
fn trimmed(c: &Curve, keep: DVec2, x: DVec2) -> Option<Curve> {
    if !c.is_arc() {
        let dir = (c.b - c.a).normalize_or_zero();
        let (a, b) = if (keep - x).dot(dir) < 0.0 { (c.a, x) } else { (x, c.b) };
        return (a.distance(b) >= 10.0 && (b - a).dot(dir) > 0.0).then_some(Curve { a, b, bulge: 0.0 });
    }
    use std::f64::consts::TAU;
    let (center, sign) = (c.center(), c.bulge.signum());
    let turn = |p: DVec2| ((c.a - center).angle_to(p - center) * sign).rem_euclid(TAU);
    let sweep = 4.0 * c.bulge.abs().atan();
    let (at, kept) = (turn(x), c.project(keep).0 / c.length() * sweep);
    let (from, to) = if at <= sweep {
        if kept < at { (0.0, at) } else { (at, sweep) }
    } else if at - sweep <= TAU - at {
        (0.0, at)
    } else {
        (at - TAU, sweep)
    };
    let new = to - from;
    if new * c.radius() < 10.0 || new > TAU - 0.05 {
        return None;
    }
    let point = |t: f64| center + DVec2::from_angle(t * sign).rotate(c.a - center);
    Some(Curve { a: point(from), b: point(to), bulge: sign * (new / 4.0).tan() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wall(p: &mut Project, a: (f64, f64), b: (f64, f64)) -> u64 {
        let t = p.types_of(Category::Wall).next().unwrap().id;
        let base = p.levels[0].id;
        p.add(
            t,
            Kind::Wall {
                a: DVec2::new(a.0, a.1),
                b: DVec2::new(b.0, b.1),
                location: LocationLine::Center,
                base,
                base_offset: 0.0,
                top: WallTop::Unconnected(3000.0),
                bulge: 0.0,
            },
        )
    }

    #[test]
    fn pinned_elements_reject_every_edit() {
        let mut p = Project::new();
        let w = wall(&mut p, (0.0, 0.0), (6000.0, 0.0));
        let other = wall(&mut p, (6000.0, 0.0), (6000.0, 3000.0));
        let thick = p.types_of(Category::Wall).nth(2).unwrap().id;
        let source = wall(&mut p, (0.0, 5000.0), (3000.0, 5000.0));
        p.element_mut(source).unwrap().type_id = thick;
        let door_type = p.types_of(Category::Door).next().unwrap().id;
        let door = p.add(door_type, Kind::Opening { host: w, along: 3000.0, sill: 0.0, flip: false, hand: false });
        p.pinned.extend([w, door]);
        let before = p.clone();
        assert!(p.match_type(source, w).is_err());
        assert!(p.set_wall_length(w, 1000.0).is_err());
        assert!(p.set_opening_along(door, 1000.0).is_err());
        p.set_ends(w, DVec2::ZERO, DVec2::new(100.0, 0.0));
        p.turn(w);
        p.turn(door);
        let mut changed = p.element(w).unwrap().clone();
        changed.type_id = thick;
        p.replace_element(changed);
        assert!(!p.attach_to_roof(w));
        assert_eq!(p, before);
        // 고정한 벽에 이어진 벽을 늘려도 고정한 벽은 그대로다.
        p.set_wall_length(other, 2000.0).unwrap();
        assert_eq!(p.element(w), before.element(w));
    }

    /// 편집 함수를 실행하고 잠금을 적용한다. 충돌하면 되돌린다.
    fn apply(p: &mut Project, f: impl FnOnce(&mut Project)) -> bool {
        let before = p.clone();
        f(p);
        let ok = p.enforce_locks(&before).is_ok();
        if !ok {
            *p = before;
        }
        ok
    }

    #[test]
    fn locked_dimensions_are_kept_through_edits() {
        let mut p = Project::new();
        let bottom = wall(&mut p, (0.0, 0.0), (6000.0, 0.0));
        let top = wall(&mut p, (0.0, 4000.0), (6000.0, 4000.0));
        let door_type = p.types_of(Category::Door).next().unwrap().id;
        let door = p.add(door_type, Kind::Opening { host: bottom, along: 2000.0, sill: 0.0, flip: false, hand: false });
        p.toggle_lock(Lock::Spacing { first: bottom, second: top, value: 4000.0 });
        // 한 벽을 옮기면 상대 벽이 따라간다.
        assert!(apply(&mut p, |p| p.move_joined(&[bottom], DVec2::new(0.0, -500.0))));
        assert_eq!(p.straight(top).unwrap().0.y, 3500.0);
        p.toggle_lock(Lock::Length { wall: bottom, value: 6000.0 });
        let kept = p.clone();
        assert!(!apply(&mut p, |p| p.set_wall_length(bottom, 5000.0).unwrap()));
        assert_eq!(p, kept);
        p.toggle_lock(Lock::Length { wall: bottom, value: 0.0 });
        p.toggle_lock(Lock::Opening { id: door, value: 2000.0 });
        assert!(!apply(&mut p, |p| p.set_opening_along(door, 3000.0).unwrap()));
        // 벽 시작점을 늘려도 시작점에서의 거리는 유지된다.
        assert!(apply(&mut p, |p| p.set_ends(bottom, DVec2::new(-1000.0, -500.0), DVec2::new(6000.0, -500.0))));
        assert!(matches!(p.element(door).unwrap().kind, Kind::Opening { along, .. } if along == 2000.0));
        assert!(apply(&mut p, |p| p.flip_wall(bottom)));
        assert!(matches!(p.element(door).unwrap().kind, Kind::Opening { along, .. } if along == 5000.0));
        assert!(apply(&mut p, |p| p.delete(&[top, door])));
        assert!(p.locks.is_empty());
    }

    #[test]
    fn trim_makes_a_corner() {
        let mut p = Project::new();
        let (h, v) = (wall(&mut p, (0.0, 0.0), (3000.0, 0.0)), wall(&mut p, (4000.0, 1000.0), (4000.0, 3000.0)));
        p.trim_corner(h, DVec2::new(1000.0, 0.0), v, DVec2::new(4000.0, 2000.0)).unwrap();
        assert_eq!(p.straight(h).unwrap().1, DVec2::new(4000.0, 0.0));
        assert_eq!(p.straight(v).unwrap().0, DVec2::new(4000.0, 0.0));
    }

    #[test]
    fn curved_walls_split_and_offset() {
        let mut p = Project::new();
        let w = wall(&mut p, (-2000.0, 0.0), (2000.0, 0.0));
        if let Some(Kind::Wall { bulge, .. }) = p.element_mut(w).map(|e| &mut e.kind) {
            *bulge = 1.0; // 반원
        }
        let curve = |p: &Project, id| match p.element(id).unwrap().kind {
            Kind::Wall { a, b, bulge, .. } => Curve { a, b, bulge },
            _ => unreachable!(),
        };
        let outer = p.offset_wall(w, 500.0, DVec2::new(0.0, -3000.0)).unwrap();
        assert!((curve(&p, outer).radius() - 2500.0).abs() < 1e-6);
        assert!(curve(&p, outer).center().distance(DVec2::ZERO) < 1e-6);
        assert!(p.offset_wall(w, 2500.0, DVec2::ZERO).is_err());
        let new = p.split_wall(w, DVec2::new(0.0, -2000.0)).unwrap();
        for id in [w, new] {
            assert!((curve(&p, id).radius() - 2000.0).abs() < 1e-6);
            assert!((curve(&p, id).length() - std::f64::consts::PI * 1000.0).abs() < 1.0);
        }
    }

    #[test]
    fn align_moves_a_face_and_stretches_joined_walls() {
        let mut p = Project::new();
        let h = wall(&mut p, (0.0, 0.0), (4000.0, 0.0));
        let v = wall(&mut p, (4000.0, 0.0), (4000.0, 3000.0));
        let half = p.wall_shape(h).unwrap().half;
        let grid = (DVec2::new(0.0, -500.0), DVec2::new(4000.0, -500.0));
        p.align_wall(h, DVec2::new(1000.0, -half), grid).unwrap();
        assert!((p.straight(h).unwrap().0.y - (-500.0 + half)).abs() < 1e-6);
        assert!((p.straight(v).unwrap().0.y - (-500.0 + half)).abs() < 1e-6);
        assert!(p.align_wall(v, DVec2::ZERO, grid).is_err());
    }

    #[test]
    fn split_moves_openings_to_the_new_wall() {
        let mut p = Project::new();
        let w = wall(&mut p, (0.0, 0.0), (6000.0, 0.0));
        let t = p.types_of(Category::Door).next().unwrap().id;
        let door = p.add(t, Kind::Opening { host: w, along: 4000.0, sill: 0.0, flip: false, hand: false });
        assert!(p.split_wall(w, DVec2::new(4000.0, 0.0)).is_err());
        let new = p.split_wall(w, DVec2::new(2000.0, 0.0)).unwrap();
        assert!(matches!(p.element(door).unwrap().kind, Kind::Opening { host, along, .. } if host == new && along == 2000.0));
    }

    #[test]
    fn trim_curved_wall_to_a_straight_wall() {
        let mut p = Project::new();
        let arc = wall(&mut p, (-2000.0, 0.0), (2000.0, 0.0));
        if let Some(Kind::Wall { bulge, .. }) = p.element_mut(arc).map(|e| &mut e.kind) {
            *bulge = 1.0; // 아래로 볼록한 반원
        }
        let line = wall(&mut p, (0.0, -3000.0), (0.0, -500.0));
        p.trim_corner(arc, DVec2::new(-2000.0, 0.0), line, DVec2::new(0.0, -2500.0)).unwrap();
        let Kind::Wall { a, b, bulge, .. } = p.element(arc).unwrap().kind else { unreachable!() };
        assert!(a.distance(DVec2::new(-2000.0, 0.0)) < 1e-6);
        assert!(b.distance(DVec2::new(0.0, -2000.0)) < 1e-6);
        assert!((Curve { a, b, bulge }.radius() - 2000.0).abs() < 1e-6);
        assert!(p.straight(line).unwrap().1.distance(DVec2::new(0.0, -2000.0)) < 1e-6);
    }

    #[test]
    fn locked_permanent_dimension_moves_the_other_wall() {
        let mut p = Project::new();
        let left = wall(&mut p, (0.0, 0.0), (0.0, 3000.0));
        let right = wall(&mut p, (4000.0, 0.0), (4000.0, 3000.0));
        let id = p.take_id();
        let level = p.levels[0].id;
        p.dimensions.push(Dimension {
            id,
            level,
            a: DVec2::new(0.0, 0.0),
            b: DVec2::new(4000.0, 0.0),
            place: DVec2::new(2000.0, -500.0),
            anchors: [Some((left, 0)), Some((right, 0))],
            kind: 0,
            vertex: DVec2::ZERO,
        });
        p.toggle_lock(Lock::Dimension { id, value: 4000.0 });
        assert!(apply(&mut p, |p| p.move_joined(&[left], DVec2::new(1000.0, 0.0))));
        assert_eq!(p.straight(right).unwrap().0.x, 5000.0);
        p.pinned.insert(right);
        assert!(!apply(&mut p, |p| p.move_joined(&[left], DVec2::new(500.0, 0.0))));
    }
}
