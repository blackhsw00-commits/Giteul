//! 그룹: 묶인 객체는 하나를 선택하면 모두 선택된다.

use crate::model::Project;

impl Project {
    /// 요소 두 개 이상을 묶는다. 이미 다른 그룹에 있던 요소는 새 그룹으로 옮긴다.
    pub fn group(&mut self, ids: &[u64]) -> bool {
        let members: Vec<u64> = self.expand(ids).into_iter().filter(|id| self.element(*id).is_some()).collect();
        if members.len() < 2 {
            return false;
        }
        self.ungroup(&members);
        self.groups.push(members);
        true
    }

    pub fn ungroup(&mut self, ids: &[u64]) {
        self.groups.retain(|g| !g.iter().any(|id| ids.contains(id)));
    }

    /// 선택에 그룹의 나머지 요소를 더한다.
    pub fn expand(&self, ids: &[u64]) -> Vec<u64> {
        let mut out = ids.to_vec();
        for g in &self.groups {
            if g.iter().any(|id| ids.contains(id)) {
                out.extend(g.iter().filter(|id| !ids.contains(id) && self.element(**id).is_some()));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Kind, LocationLine, WallTop};
    use glam::DVec2;

    #[test]
    fn group_selects_copies_and_ungroups() {
        let mut p = Project::new();
        let type_id = p.types[0].id;
        let level = p.levels[0].id;
        let ids: Vec<u64> = [0.0, 1000.0]
            .iter()
            .map(|y| {
                p.add(
                    type_id,
                    Kind::Wall {
                        a: DVec2::new(0.0, *y),
                        b: DVec2::new(3000.0, *y),
                        location: LocationLine::Center,
                        base: level,
                        base_offset: 0.0,
                        top: WallTop::Unconnected(3000.0),
                        bulge: 0.0,
                    },
                )
            })
            .collect();
        assert!(p.group(&ids));
        assert_eq!(p.expand(&ids[..1]), ids);
        let source = p.clone();
        let copies = p.paste(&source, &ids[..1].to_vec(), DVec2::new(0.0, 5000.0), None);
        assert_eq!(copies.len(), 2);
        assert_eq!(p.expand(&copies[..1]).len(), 2);
        p.ungroup(&ids[..1]);
        assert_eq!(p.expand(&ids[..1]).len(), 1);
    }
}
