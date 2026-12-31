//! 객체 안의 하위 구성요소 수정: 이동, 회전, 복사, 대칭, 배열, 잠금, 숨김, 삭제.
//! 패밀리 정의와 상위 객체는 바꾸지 않고 `Project.nested_values`에만 저장한다.

use crate::model::{Prism, Project};
use crate::nested::{MAX_PARTS, PartValue, is_copy, join, segment_id, under};
use crate::tr;
use glam::{DMat2, DQuat, DVec2, DVec3};

/// 하위 구성요소의 현재 자리
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    /// 모델 좌표의 원점
    pub origin: DVec2,
    /// 상위(부모 패밀리) 좌표축
    pub px: DVec2,
    pub py: DVec2,
    /// 자신의 좌표축 (대칭 반영)
    pub x: DVec2,
    /// 부모 좌표에서의 회전 (라디안)
    pub angle: f64,
    pub mirrored: bool,
    /// 객체 밑면에서 원점까지의 높이 (상위 좌표)
    pub z: f64,
}

/// 기운 객체의 평면 좌표와 객체 좌표(기울기 전 모델 좌표) 사이의 변환.
/// 수정 도구의 입력은 화면에 보이는 좌표이고 저장하는 값은 객체 좌표다.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    turn: DQuat,
    position: DVec2,
    pivot: f64,
}

impl Frame {
    fn matrix(&self) -> DMat2 {
        DMat2::from_cols((self.turn * DVec3::X).truncate(), (self.turn * DVec3::Y).truncate())
    }

    /// 화면(평면)에서의 이동량을 객체 좌표의 이동량으로
    pub fn delta(&self, d: DVec2) -> DVec2 {
        self.matrix().inverse() * d
    }

    /// 화면(평면)의 점을 객체 좌표의 점으로. z는 그 점이 놓인 객체 좌표의 높이
    pub fn point(&self, p: DVec2, z: f64) -> DVec2 {
        let lift = (self.turn * DVec3::Z).truncate() * (z - self.pivot);
        self.position + self.delta(p - self.position - lift)
    }

    /// 객체의 기울어진 면의 법선
    pub fn up(&self) -> DVec3 {
        self.turn * DVec3::Z
    }

    /// 3D에서의 이동량을 객체 좌표의 (평면 이동, 높이)로
    pub fn delta3(&self, d: DVec3) -> (DVec2, f64) {
        let local = self.turn.inverse() * d;
        (local.truncate(), local.z)
    }
}

impl Project {
    /// 객체의 기울기를 반영한 좌표 변환. 기울지 않았으면 그대로다.
    pub fn part_frame(&self, element: u64) -> Frame {
        let position = self.family_frame(element).map_or(DVec2::ZERO, |f| f.0);
        let tilt = self.tilts.get(&element);
        let up = tilt.map_or(DVec3::Z, |t| DVec3::from_array(t.up).normalize_or(DVec3::Z));
        // 형상을 기울이지 않는 범위(tilt_prisms)는 변환도 하지 않는다.
        let turn = if up.z < 0.05 { DQuat::IDENTITY } else { DQuat::from_rotation_arc(DVec3::Z, up) };
        Frame { turn, position, pivot: tilt.map_or(0.0, |t| t.pivot) }
    }

    pub fn part_pose(&self, element: u64, path: &str) -> Option<Pose> {
        let t = self.ty(self.element(element)?.type_id)?;
        let mut family = &self.families.iter().find(|f| f.id == t.source)?.family;
        let mut def = family.types.iter().find(|d| d.name == t.name).cloned();
        if let Some(v) = self.instance_values.get(&element) {
            def = Some(family.with_instance(def.as_ref(), v));
        }
        let (mut origin, mut x, mut y, _) = self.family_frame(element)?;
        let own = self.nested_values.get(&element);
        let mut walked = String::new();
        let mut pose = None;
        let mut z = 0.0;
        for segment in path.split('/') {
            let id = segment_id(segment)?;
            let (full, n) =
                family.placements(&walked, own).into_iter().find(|(p, n)| n.id == id && p.rsplit('/').next() == Some(segment))?;
            let values = family.values(def.as_ref()).ok()?;
            let placed = family.place_nested(n, &values, own.and_then(|o| o.get(&full))).ok()??;
            let (sin, cos) = placed.angle.sin_cos();
            let (px, py) = (x, y);
            origin += px * placed.x + py * placed.y;
            z += placed.z;
            x = (px * cos + py * sin) * if placed.mirrored { -1.0 } else { 1.0 };
            y = py * cos - px * sin;
            pose = Some(Pose { origin, px, py, x, angle: placed.angle, mirrored: placed.mirrored, z });
            (family, def, walked) = (placed.child, Some(placed.def), full);
        }
        pose
    }

    /// 자신이나 상위 구성요소가 잠겼는지
    pub fn part_locked(&self, element: u64, path: &str) -> bool {
        self.pinned.contains(&element)
            || self.nested_values.get(&element).is_some_and(|m| m.iter().any(|(p, v)| v.locked && under(path, p)))
    }

    /// 화면에서 숨긴 구성요소의 형상인지
    pub fn part_hidden(&self, prism: &Prism) -> bool {
        let (Some(path), Some(values)) = (&prism.nest, self.nested_values.get(&prism.owner)) else { return false };
        values.iter().any(|(p, v)| v.hidden && under(path, p))
    }

    /// 화면과 도면에 그리는 형상 (숨긴 구성요소 제외)
    pub fn view_prisms(&self) -> Vec<Prism> {
        let mut out = self.prisms();
        out.retain(|s| !self.part_hidden(s));
        out
    }

    fn part_value(&self, element: u64, path: &str) -> PartValue {
        self.nested_values.get(&element).and_then(|m| m.get(path)).cloned().unwrap_or_default()
    }

    fn store_part(&mut self, element: u64, path: &str, value: PartValue) {
        let list = self.nested_values.entry(element).or_default();
        if value == PartValue::default() && !is_copy(path) {
            list.remove(path);
        } else {
            list.insert(path.to_string(), value);
        }
        if list.is_empty() {
            self.nested_values.remove(&element);
        }
    }

    /// 상위가 함께 고른 것과 잠긴 것은 뺀 수정 대상. 남는 것이 없으면 잠금 오류다.
    fn part_roots(&self, element: u64, paths: &[String]) -> Result<Vec<(String, Pose)>, String> {
        let roots: Vec<&String> = paths.iter().filter(|p| !paths.iter().any(|q| q != *p && under(p, q))).collect();
        let all = roots.len();
        let roots: Vec<&String> = roots.into_iter().filter(|p| !self.part_locked(element, p)).collect();
        if roots.is_empty() && all > 0 {
            return Err(tr("A locked component cannot be changed", "잠긴 구성요소는 바꿀 수 없습니다").into());
        }
        roots
            .into_iter()
            .map(|p| {
                let pose = self.part_pose(element, p).ok_or_else(|| tr("Component not found", "구성요소 없음").to_string())?;
                Ok((p.clone(), pose))
            })
            .collect()
    }

    /// 부모 좌표의 오프셋에 모델 좌표의 이동량을 더한다.
    fn shift(value: &mut PartValue, pose: &Pose, delta: DVec2) {
        value.offset[0] += delta.dot(pose.px);
        value.offset[1] += delta.dot(pose.py);
    }

    pub fn move_parts(&mut self, element: u64, paths: &[String], delta: DVec2, rise: f64) -> Result<(), String> {
        for (path, pose) in self.part_roots(element, paths)? {
            let mut value = self.part_value(element, &path);
            Self::shift(&mut value, &pose, delta);
            value.offset[2] += rise;
            self.store_part(element, &path, value);
        }
        Ok(())
    }

    /// center를 중심으로 모델 좌표에서 angle(라디안) 돌린다.
    pub fn rotate_parts(&mut self, element: u64, paths: &[String], center: DVec2, angle: f64) -> Result<(), String> {
        let turn = DVec2::from_angle(angle);
        for (path, pose) in self.part_roots(element, paths)? {
            let mut value = self.part_value(element, &path);
            Self::shift(&mut value, &pose, center + turn.rotate(pose.origin - center) - pose.origin);
            // 대칭된 상위 좌표에서는 회전 방향이 반대다.
            value.turn += angle.to_degrees() * pose.px.perp_dot(pose.py).signum();
            value.turn %= 360.0;
            self.store_part(element, &path, value);
        }
        Ok(())
    }

    /// 새 복사본 경로를 만들고 원본의 값과 하위 값을 옮긴다.
    fn duplicate_part(&mut self, element: u64, path: &str) -> Result<String, String> {
        let (parent, segment) = path.rsplit_once('/').map_or((String::new(), path), |(a, b)| (a.to_string(), b));
        let id = segment_id(segment).ok_or_else(|| tr("Component not found", "구성요소 없음").to_string())?;
        let used = self.nested_values.get(&element);
        let new = (1..)
            .map(|k| format!("{}~{k}", join(&parent, id)))
            .find(|p| !used.is_some_and(|m| m.keys().any(|key| under(key, p))))
            .unwrap_or_default();
        let inner: Vec<(String, PartValue)> = used
            .into_iter()
            .flatten()
            .filter(|(k, _)| under(k, path))
            .map(|(k, v)| (format!("{new}{}", &k[path.len()..]), v.clone()))
            .collect();
        let value = self.part_value(element, path);
        let list = self.nested_values.entry(element).or_default();
        list.insert(new.clone(), value);
        list.extend(inner.into_iter().filter(|(k, _)| *k != new));
        Ok(new)
    }

    fn check_part_count(&self, element: u64) -> Result<(), String> {
        if self.parts(element).len() > MAX_PARTS {
            return Err(crate::trf!("Too many nested parts (limit {MAX_PARTS})", "중첩 구성요소가 너무 많습니다 (최대 {MAX_PARTS})"));
        }
        Ok(())
    }

    /// 복사해서 delta만큼 옮긴다. 새 경로를 돌려준다. 실패하면 아무것도 바꾸지 않는다.
    pub fn copy_parts(&mut self, element: u64, paths: &[String], steps: &[DVec2]) -> Result<Vec<String>, String> {
        let mut next = self.clone();
        let mut out = Vec::new();
        for (path, _) in self.part_roots(element, paths)? {
            for &step in steps {
                let new = next.duplicate_part(element, &path)?;
                next.move_parts(element, std::slice::from_ref(&new), step, 0.0)?;
                out.push(new);
            }
        }
        next.check_part_count(element)?;
        *self = next;
        Ok(out)
    }

    /// a를 지나고 n 방향인 축에 대칭인 복사본을 만든다.
    pub fn mirror_parts(&mut self, element: u64, paths: &[String], a: DVec2, n: DVec2) -> Result<Vec<String>, String> {
        let n = n.normalize_or_zero();
        let reflect = |v: DVec2| n * v.dot(n) * 2.0 - v;
        let mut next = self.clone();
        let mut out = Vec::new();
        for (path, pose) in self.part_roots(element, paths)? {
            let new = next.duplicate_part(element, &path)?;
            let mut value = next.part_value(element, &new);
            Self::shift(&mut value, &pose, a + reflect(pose.origin - a) - pose.origin);
            value.mirrored = !pose.mirrored;
            let axis = reflect(pose.x) * if value.mirrored { -1.0 } else { 1.0 };
            let angle = axis.dot(pose.py).atan2(axis.dot(pose.px));
            value.turn = (value.turn + (angle - pose.angle).to_degrees()) % 360.0;
            next.store_part(element, &new, value);
            out.push(new);
        }
        next.check_part_count(element)?;
        *self = next;
        Ok(out)
    }

    /// 복사본은 없애고, 패밀리의 구성요소는 이 객체에서 삭제 표시한다.
    pub fn delete_parts(&mut self, element: u64, paths: &[String]) -> Result<(), String> {
        for (path, _) in self.part_roots(element, paths)? {
            if let Some(list) = self.nested_values.get_mut(&element) {
                list.retain(|k, _| !under(k, &path));
            }
            // 복사본도 삭제 표시를 남긴다. 같은 번호(IFC GUID)를 다른 객체에 다시 쓰지 않기 위해서다.
            self.store_part(element, &path, PartValue { removed: true, ..Default::default() });
        }
        Ok(())
    }

    /// 삭제 표시한 구성요소를 되돌린다.
    pub fn restore_parts(&mut self, element: u64) {
        if let Some(list) = self.nested_values.get_mut(&element) {
            list.retain(|k, v| !v.removed || is_copy(k));
            if list.is_empty() {
                self.nested_values.remove(&element);
            }
        }
    }

    pub fn flag_parts(&mut self, element: u64, paths: &[String], locked: Option<bool>, hidden: Option<bool>) {
        for path in paths {
            let mut value = self.part_value(element, path);
            value.locked = locked.unwrap_or(value.locked);
            value.hidden = hidden.unwrap_or(value.hidden);
            self.store_part(element, path, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::family::{Family, FamilyCategory};
    use crate::model::{History, Kind};

    fn v(x: f64, y: f64) -> DVec2 {
        DVec2::new(x, y)
    }

    /// 상자 하나와 오른쪽으로 500 떨어진 손잡이를 가진 객체. 90도 돌려 놓는다.
    fn setup(shared: bool) -> (Project, u64, String) {
        let mut child = Family::template(FamilyCategory::GenericModel);
        child.name = "Knob".into();
        let mut host = Family::template(FamilyCategory::GenericModel);
        host.name = "Cabinet".into();
        host.insert_child(child).unwrap();
        host.nested[0].x = "500".into();
        host.nested[0].angle = "30".into();
        host.nested[0].shared = shared;
        let path = host.nested[0].id.to_string();
        let mut p = Project::new();
        let t = p.load_family(&host).unwrap();
        let level = p.levels[0].id;
        let angle = std::f64::consts::FRAC_PI_2;
        let id = p.add(t, Kind::Component { level, offset: 0.0, position: v(1000.0, 2000.0), angle });
        (p, id, path)
    }

    fn points(p: &Project, id: u64, path: Option<&str>) -> Vec<DVec2> {
        p.prisms().into_iter().filter(|s| s.owner == id && s.nest.as_deref() == path).flat_map(|s| s.poly).collect()
    }

    fn bottom(p: &Project, id: u64, path: &str) -> f64 {
        p.prisms().into_iter().filter(|s| s.owner == id && s.nest.as_deref() == Some(path)).map(|s| s.z0).fold(f64::MAX, f64::min)
    }

    fn close(a: DVec2, b: DVec2) -> bool {
        a.distance(b) < 0.1
    }

    fn center(p: &[DVec2]) -> DVec2 {
        p.iter().sum::<DVec2>() / p.len() as f64
    }

    #[test]
    fn moving_and_rotating_a_part_leaves_the_parent_and_survives_save() {
        let (mut p, id, path) = setup(true);
        let parent = points(&p, id, None);
        let start = p.part_pose(id, &path).unwrap();
        assert!(close(start.origin, v(1000.0, 2500.0)), "{start:?}");
        assert!(close(center(&points(&p, id, Some(&path))), start.origin));
        let before = p.clone();
        let low = bottom(&p, id, &path);
        let mut history: History<Project> = Default::default();
        history.run(&mut p, |p| p.move_parts(id, std::slice::from_ref(&path), v(100.0, -200.0), 50.0).unwrap());
        let moved = p.part_pose(id, &path).unwrap();
        assert!(close(moved.origin, v(1100.0, 2300.0)) && (bottom(&p, id, &path) - low - 50.0).abs() < 1e-9);
        history.run(&mut p, |p| p.rotate_parts(id, std::slice::from_ref(&path), v(1000.0, 2000.0), 0.5).unwrap());
        let turned = p.part_pose(id, &path).unwrap();
        assert!(close(turned.origin, v(1000.0, 2000.0) + DVec2::from_angle(0.5).rotate(v(100.0, 300.0))));
        assert!((turned.x.to_angle() - moved.x.to_angle() - 0.5).abs() < 1e-6);
        assert_eq!(points(&p, id, None), parent);
        assert_eq!(p.element(id), before.element(id));
        let saved: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert!(close(saved.part_pose(id, &path).unwrap().origin, turned.origin));
        history.undo(&mut p);
        history.undo(&mut p);
        assert_eq!(p, before);
        history.redo(&mut p);
        assert!(close(p.part_pose(id, &path).unwrap().origin, moved.origin));
    }

    #[test]
    fn copies_get_unique_paths_and_identifiers() {
        for shared in [false, true] {
            let (mut p, id, path) = setup(shared);
            let paths = vec![path.clone()];
            let first = p.copy_parts(id, &paths, &[v(0.0, 300.0), v(0.0, 600.0)]).unwrap();
            assert_eq!(first, vec![format!("{path}~1"), format!("{path}~2")]);
            let again = p.copy_parts(id, &first[..1], &[v(300.0, 0.0)]).unwrap();
            assert_eq!(again, vec![format!("{path}~3")]);
            assert_eq!(p.parts(id).len(), 4);
            let guids: std::collections::BTreeSet<String> =
                p.parts(id).iter().map(|x| crate::ifc::part_element_guid(id, &x.path)).collect();
            assert_eq!(guids.len(), 4);
            let pose = p.part_pose(id, &again[0]).unwrap();
            assert!(close(pose.origin, v(1300.0, 2800.0)), "{pose:?}");
            p.delete_parts(id, &first[..1]).unwrap();
            assert_eq!(p.parts(id).len(), 3);
            assert!(close(p.part_pose(id, &again[0]).unwrap().origin, v(1300.0, 2800.0)));
            let saved: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
            assert_eq!(saved.parts(id).len(), 3);
        }
    }

    #[test]
    fn mirroring_reflects_the_geometry() {
        let (mut p, id, path) = setup(true);
        // 비대칭 모양이 되도록 하위 패밀리의 형상을 한쪽으로 늘린다.
        for f in &mut p.families {
            let solid = &mut f.family.children[0].solids[0];
            solid.profile.clear();
            solid.section =
                Some(crate::family::Section { profile: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 0.5]], ..crate::family::Section::extrusion() });
        }
        let axis = (v(0.0, 0.0), v(1.0, 0.0));
        let new = p.mirror_parts(id, std::slice::from_ref(&path), axis.0, axis.1).unwrap();
        let (a, b) = (points(&p, id, Some(&path)), points(&p, id, Some(&new[0])));
        assert_eq!(a.len(), b.len());
        for q in &a {
            assert!(b.iter().any(|r| close(*r, v(q.x, -q.y))), "{q} {b:?}");
        }
        let volume = |path: &str| -> f64 { p.prisms().iter().filter(|s| s.nest.as_deref() == Some(path)).map(Prism::volume).sum() };
        assert!((volume(&path) - volume(&new[0])).abs() < 1.0);
    }

    #[test]
    fn locked_parts_reject_changes_and_removed_parts_can_be_restored() {
        let (mut p, id, path) = setup(false);
        let paths = vec![path.clone()];
        p.flag_parts(id, &paths, Some(true), Some(true));
        let locked = p.clone();
        assert!(p.move_parts(id, &paths, v(1.0, 0.0), 0.0).is_err());
        assert!(p.rotate_parts(id, &paths, v(0.0, 0.0), 1.0).is_err());
        assert!(p.copy_parts(id, &paths, &[v(1.0, 0.0)]).is_err());
        assert!(p.mirror_parts(id, &paths, v(0.0, 0.0), v(1.0, 0.0)).is_err());
        assert!(p.delete_parts(id, &paths).is_err());
        assert!(p.set_part_value(id, &path, Some(PartValue { turn: 5.0, ..Default::default() })).is_err());
        assert!(p.set_part_value(id, &path, None).is_err());
        assert_eq!(p, locked);
        assert!(p.prisms().iter().filter(|s| s.nest.is_some()).all(|s| p.part_hidden(s)));
        p.flag_parts(id, &paths, Some(false), Some(false));
        assert!(p.nested_values.is_empty());
        p.delete_parts(id, &paths).unwrap();
        assert!(p.parts(id).is_empty() && points(&p, id, Some(&path)).is_empty());
        p.restore_parts(id);
        assert_eq!(p.parts(id).len(), 1);
    }

    #[test]
    fn several_parts_move_together() {
        let (mut p, id, path) = setup(false);
        let copy = p.copy_parts(id, std::slice::from_ref(&path), &[v(0.0, 400.0)]).unwrap().remove(0);
        let both = vec![path.clone(), copy.clone()];
        let before: Vec<DVec2> = both.iter().map(|x| p.part_pose(id, x).unwrap().origin).collect();
        p.move_parts(id, &both, v(-250.0, 75.0), 0.0).unwrap();
        for (x, old) in both.iter().zip(before) {
            assert!(close(p.part_pose(id, x).unwrap().origin, old + v(-250.0, 75.0)));
        }
    }

    #[test]
    fn shared_copies_keep_their_ids_in_schedule_ifc_bcf_and_compare() {
        let (mut p, id, path) = setup(true);
        let guid = |path: &str| crate::ifc::part_element_guid(id, path);
        let before = crate::compare::from_project(&p);
        let new = p.copy_parts(id, std::slice::from_ref(&path), &[v(300.0, 0.0), v(600.0, 0.0)]).unwrap();
        assert_eq!(new.len(), 2);
        let ifc = crate::ifc::export(&p);
        for part in std::iter::once(&path).chain(&new) {
            assert_eq!(ifc.matches(&guid(part)).count(), 1, "{part}");
        }
        assert!(crate::compare::from_project(&p).len() == before.len() + 2);
        // BCF 뷰포인트는 상위 객체가 아니라 고른 공유 구성요소들을 되살린다.
        let mut view = crate::bcf::TopicView::capture(&p, &crate::view::Camera3D::new(), Default::default(), &[id], &[], vec![]);
        view.selection = new.iter().map(|x| guid(x)).collect();
        assert_eq!(view.selected_parts(&p), Some((id, new.clone())));
        assert_eq!(view.selected(&p), vec![id]);
        // 지운 복사본의 번호는 다시 쓰지 않는다.
        p.delete_parts(id, &new[..1]).unwrap();
        let next = p.copy_parts(id, std::slice::from_ref(&path), &[v(900.0, 0.0)]).unwrap();
        assert!(!new.contains(&next[0]), "{next:?}");
        p.restore_parts(id);
        assert!(p.parts(id).iter().all(|x| x.path != new[0]));
        // 공유 설정을 끄고 켜도 객체별 값이 남고 GUID가 같다.
        p.move_parts(id, std::slice::from_ref(&path), v(10.0, 20.0), 0.0).unwrap();
        let values = p.nested_values.clone();
        let set = |p: &mut Project, on: bool| p.families.iter_mut().for_each(|f| f.family.nested.iter_mut().for_each(|n| n.shared = on));
        set(&mut p, false);
        assert!(!crate::ifc::export(&p).contains(&guid(&path)));
        set(&mut p, true);
        assert_eq!(p.nested_values, values);
        assert!(crate::ifc::export(&p).contains(&guid(&path)));
    }

    /// 3차 이전 버전(fefa0a3)으로 저장한 파일이 같은 형상·식별자로 열린다.
    #[test]
    fn files_saved_by_the_previous_version_open_unchanged() {
        let project: crate::model::Project = serde_json::from_str(include_str!("testdata/v2.gtl")).unwrap();
        let file = std::env::temp_dir().join(format!("giteul-old-{}.gtl", std::process::id()));
        std::fs::write(&file, include_str!("testdata/v2.gtl")).unwrap();
        let loaded = crate::model::Project::load(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        for p in [&project, &loaded] {
            let id = 25;
            assert!(p.tilts.is_empty());
            assert_eq!(crate::ifc::part_element_guid(id, "11"), "27_9C7jBeALm000000000P");
            assert_eq!(crate::ifc::part_element_guid(id, "12"), "27_9G7jBeC2W000000000P");
            let prisms: Vec<_> = p.prisms().into_iter().filter(|s| s.owner == id).collect();
            assert_eq!(prisms.len(), 4);
            let moved = &prisms[1];
            assert!((moved.poly[0].x - 6584.644660940672).abs() < 1e-6 && (moved.poly[0].y + 101.23724356957945).abs() < 1e-6);
            assert!((moved.z0 - 30.0).abs() < 1e-9);
        }
        let family = std::env::temp_dir().join(format!("giteul-old-{}.gfa", std::process::id()));
        std::fs::write(&family, include_str!("testdata/v2.gfa")).unwrap();
        let f = crate::family::Family::load(&family).unwrap();
        std::fs::remove_file(&family).unwrap();
        assert_eq!(f.host_align, crate::host::HostAlign::Vertical);
        assert_eq!(f.nested.len(), 3);
    }

    fn tilted(p: &mut Project, id: u64, degrees: f64) {
        let (sin, cos) = degrees.to_radians().sin_cos();
        p.tilts.insert(id, crate::host::Tilt { up: [sin * 0.6, sin * 0.8, cos], pivot: 0.0 });
    }

    fn moved_by(before: &[DVec2], after: &[DVec2], d: DVec2) -> bool {
        before.len() == after.len() && before.iter().zip(after).all(|(a, b)| close(*a + d, *b))
    }

    #[test]
    fn parts_in_a_tilted_parent_follow_the_screen_direction() {
        for degrees in [0.0, 30.0, 45.0] {
            let (mut p, id, path) = setup(false);
            if degrees > 0.0 {
                tilted(&mut p, id, degrees);
            }
            let parent = points(&p, id, None);
            let before = points(&p, id, Some(&path));
            let d = v(300.0, -200.0);
            let local = p.part_frame(id).delta(d);
            p.move_parts(id, std::slice::from_ref(&path), local, 0.0).unwrap();
            assert!(moved_by(&before, &points(&p, id, Some(&path)), d), "{degrees}");
            assert!(moved_by(&parent, &points(&p, id, None), DVec2::ZERO));
            // 복사본도 같은 규칙으로 옮긴다.
            let at = points(&p, id, Some(&path));
            let new = p.copy_parts(id, std::slice::from_ref(&path), &[local]).unwrap();
            assert!(moved_by(&at, &points(&p, id, Some(&new[0])), d), "{degrees}");
            // 상위를 옮기거나 돌려도 저장한 값은 그대로다.
            let stored = p.nested_values[&id].clone();
            let Some(e) = p.elements.iter_mut().find(|e| e.id == id) else { panic!() };
            let Kind::Component { position, angle, .. } = &mut e.kind else { panic!() };
            (*position, *angle) = (v(-4000.0, 90.0), 0.7);
            assert_eq!(p.nested_values[&id], stored);
        }
    }

    #[test]
    fn screen_points_map_back_onto_a_tilted_parent() {
        let (mut p, id, path) = setup(false);
        tilted(&mut p, id, 30.0);
        let frame = p.part_frame(id);
        let pose = p.part_pose(id, &path).unwrap();
        let prism = p.prisms().into_iter().find(|s| s.owner == id && s.nest.as_deref() == Some(path.as_str())).unwrap();
        let shown = center(&prism.poly);
        // 화면에 보이는 밑면 중심은 객체 좌표의 구성요소 원점이다.
        assert!(close(frame.point(shown, pose.z), pose.origin), "{:?} {:?}", frame.point(shown, pose.z), pose.origin);
        // 화면의 그 점을 중심으로 돌리면 제자리에서 돈다.
        p.rotate_parts(id, std::slice::from_ref(&path), frame.point(shown, pose.z), 0.5).unwrap();
        assert!(close(p.part_pose(id, &path).unwrap().origin, pose.origin));
    }

    #[test]
    fn three_levels_in_a_tilted_parent_move_on_screen() {
        let knob = Family::template(FamilyCategory::GenericModel);
        let mut mid = Family::template(FamilyCategory::GenericModel);
        mid.name = "Mid".into();
        mid.insert_child(knob).unwrap();
        mid.nested[0].x = "300".into();
        mid.nested[0].angle = "20".into();
        let mut upper = Family::template(FamilyCategory::GenericModel);
        upper.name = "Upper".into();
        upper.insert_child(mid).unwrap();
        upper.nested[0].angle = "45".into();
        let mut top = Family::template(FamilyCategory::GenericModel);
        top.name = "Top".into();
        top.insert_child(upper).unwrap();
        top.nested[0].y = "250".into();
        let mut p = Project::new();
        let t = p.load_family(&top).unwrap();
        let level = p.levels[0].id;
        let id = p.add(t, Kind::Component { level, offset: 0.0, position: v(100.0, 100.0), angle: 0.8 });
        tilted(&mut p, id, 30.0);
        let deepest = p.parts(id).iter().map(|x| x.path.clone()).max_by_key(|x| x.matches('/').count()).unwrap();
        assert_eq!(deepest.matches('/').count(), 2);
        let before = points(&p, id, Some(&deepest));
        assert!(!before.is_empty());
        let d = v(-120.0, 410.0);
        let local = p.part_frame(id).delta(d);
        p.move_parts(id, std::slice::from_ref(&deepest), local, 0.0).unwrap();
        assert!(moved_by(&before, &points(&p, id, Some(&deepest)), d));
        let file = std::env::temp_dir().join(format!("giteul-tilt-{}.gtl", std::process::id()));
        p.save(&file).unwrap();
        let again = Project::load(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert!(moved_by(&points(&p, id, Some(&deepest)), &points(&again, id, Some(&deepest)), DVec2::ZERO));
    }

    #[test]
    fn locked_parts_are_left_out_of_a_group_move() {
        let (mut p, id, path) = setup(false);
        let copy = p.copy_parts(id, std::slice::from_ref(&path), &[v(800.0, 0.0)]).unwrap().remove(0);
        p.flag_parts(id, std::slice::from_ref(&path), Some(true), None);
        let (kept, moved) = (points(&p, id, Some(&path)), points(&p, id, Some(&copy)));
        p.move_parts(id, &[path.clone(), copy.clone()], v(0.0, 100.0), 0.0).unwrap();
        assert!(moved_by(&kept, &points(&p, id, Some(&path)), DVec2::ZERO));
        assert!(moved_by(&moved, &points(&p, id, Some(&copy)), v(0.0, 100.0)));
    }

    /// 기운 객체의 구성요소를 배열·대칭 복사한 뒤 실행 취소·다시 실행·저장 후 다시 열기.
    #[test]
    fn array_and_mirror_in_a_tilted_parent_survive_undo_and_reload() {
        let (mut p, id, path) = setup(true);
        tilted(&mut p, id, 30.0);
        let original = p.clone();
        let mut history = crate::model::History::default();
        let copies = history.run(&mut p, |p| p.copy_parts(id, std::slice::from_ref(&path), &[v(200.0, 0.0), v(400.0, 0.0)])).unwrap();
        let mirrored = history.run(&mut p, |p| p.mirror_parts(id, std::slice::from_ref(&path), v(0.0, 0.0), v(1.0, 0.0))).unwrap();
        assert_eq!((copies.len(), mirrored.len()), (2, 1));
        let changed = p.clone();
        let guids: Vec<String> = copies.iter().chain(&mirrored).map(|x| crate::ifc::part_element_guid(id, x)).collect();
        assert!(guids.iter().all(|g| crate::ifc::export(&p).contains(g.as_str())));

        history.undo(&mut p);
        history.undo(&mut p);
        assert_eq!(p, original);
        history.redo(&mut p);
        history.redo(&mut p);
        assert_eq!(p, changed);

        let file = std::env::temp_dir().join(format!("giteul-array-{}.gtl", std::process::id()));
        p.save(&file).unwrap();
        let loaded = Project::load(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert_eq!(loaded.nested_values, p.nested_values);
        for x in copies.iter().chain(&mirrored) {
            assert!(moved_by(&points(&p, id, Some(x)), &points(&loaded, id, Some(x)), DVec2::ZERO));
        }
        assert!(guids.iter().all(|g| crate::ifc::export(&loaded).contains(g.as_str())));
    }
}
