//! 경사 바닥, 커튼월 패널, 재료 라이브러리, 난간 단면 (화면 코드와 분리).

use crate::i18n::tr;
use crate::model::*;
use glam::DVec2;
use serde::{Deserialize, Serialize};

/// 바닥·천장의 경사. gradient는 수평 1에 대한 높이 (x, y 방향). 첫 경계점이 기준이다.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct Slope {
    pub floor: u64,
    pub gradient: DVec2,
}

/// 커튼월 한 칸. kind: 0 유리, 1 솔리드 패널, 2 비움
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct Panel {
    pub wall: u64,
    pub column: usize,
    pub row: usize,
    pub kind: u8,
}

/// 재료 라이브러리 항목
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Preset {
    pub name: String,
    pub color: [u8; 3],
    pub pattern: u8,
}

/// 난간 단면 (mm)
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct Rail {
    pub height: f64,
    pub spacing: f64,
    pub rail_width: f64,
    pub rail_depth: f64,
    pub post: f64,
}

impl Default for Rail {
    fn default() -> Self {
        Rail { height: 1100.0, spacing: 1000.0, rail_width: 50.0, rail_depth: 50.0, post: 50.0 }
    }
}

pub fn built_in_materials() -> Vec<Preset> {
    [
        (tr("Concrete", "콘크리트"), [180, 180, 175], 4),
        (tr("Brick", "벽돌"), [165, 90, 70], 1),
        (tr("Wood", "나무"), [170, 125, 80], 3),
        (tr("Tile", "타일"), [200, 200, 205], 2),
        (tr("White Paint", "흰색 도장"), [235, 232, 225], 0),
    ]
    .map(|(name, color, pattern)| Preset { name: name.into(), color, pattern })
    .to_vec()
}

impl Project {
    pub fn slope_of(&self, floor: u64) -> DVec2 {
        self.slopes.iter().find(|s| s.floor == floor).map_or(DVec2::ZERO, |s| s.gradient)
    }

    pub fn set_slope(&mut self, floor: u64, gradient: DVec2) {
        self.slopes.retain(|s| s.floor != floor);
        if gradient.length() > 1e-6 {
            self.slopes.push(Slope { floor, gradient });
        }
    }

    pub fn panel_of(&self, wall: u64, column: usize, row: usize) -> u8 {
        self.panels.iter().find(|p| (p.wall, p.column, p.row) == (wall, column, row)).map_or(0, |p| p.kind)
    }

    pub fn set_panel(&mut self, wall: u64, column: usize, row: usize, kind: u8) {
        self.panels.retain(|p| (p.wall, p.column, p.row) != (wall, column, row));
        if kind != 0 {
            self.panels.push(Panel { wall, column, row, kind });
        }
    }

    /// 탐색기에서 뷰 `from`을 `to`의 자리로 옮기고 같은 폴더에 넣는다. 같은 종류끼리만.
    pub fn move_view(&mut self, from: &str, to: &str) -> bool {
        fn reorder<T>(list: &mut Vec<T>, key: impl Fn(&T) -> String, from: &str, to: &str) -> bool {
            let find = |k: &str| list.iter().position(|x| key(x) == k);
            let (Some(a), Some(b)) = (find(from), find(to)) else { return false };
            let item = list.remove(a);
            list.insert(b, item);
            a != b
        }
        let moved = reorder(&mut self.sheets, |x| format!("sheet{}", x.id), from, to)
            | reorder(&mut self.sections, |x| format!("sec{}", x.id), from, to)
            | reorder(&mut self.plan_views, |x| format!("plan{}-{}", x.level, x.id), from, to);
        if moved {
            let folder = self.folders.get(to).cloned();
            self.set_folder(from, folder.as_deref());
        }
        moved
    }

    pub fn set_folder(&mut self, key: &str, folder: Option<&str>) {
        match folder.map(str::trim).filter(|f| !f.is_empty()) {
            Some(f) => self.folders.insert(key.to_string(), f.to_string()),
            None => self.folders.remove(key),
        };
    }

    /// 폴더 이름을 바꾼다. 빈 이름이거나 이미 있는 이름이면 바꾸지 않는다.
    pub fn rename_folder(&mut self, old: &str, new: &str) -> bool {
        let new = new.trim();
        if new.is_empty() || new == old || self.folders.values().any(|f| f == new) {
            return false;
        }
        self.folders.values_mut().filter(|f| *f == old).for_each(|f| *f = new.to_string());
        true
    }

    /// 아직 쓰지 않는 새 폴더 이름
    pub fn new_folder_name(&self) -> String {
        (1..).map(|n| format!("{} {n}", tr("Folder", "폴더"))).find(|name| !self.folders.values().any(|f| f == name)).unwrap_or_default()
    }

    /// 커튼월의 (열, 행) 수
    pub fn curtain_cells(&self, wall: u64) -> Option<(usize, usize)> {
        let t = self.ty(self.element(wall)?.type_id).filter(|t| t.family == CURTAIN)?;
        let (s, (z0, z1)) = (self.wall_shape(wall)?, self.wall_z(wall)?);
        let spacing = t.width.max(200.0);
        Some(((s.length / spacing).ceil().max(1.0) as usize, ((z1 - z0) / spacing).ceil().max(1.0) as usize))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn folder_rename_keeps_members_and_refuses_duplicates() {
        let mut p = crate::model::Project::new();
        p.set_folder("a", Some("One"));
        p.set_folder("b", Some("One"));
        p.set_folder("c", Some("Two"));
        assert!(!p.rename_folder("One", "Two") && !p.rename_folder("One", " "));
        assert!(p.rename_folder("One", "Plans"));
        assert_eq!(p.folders["a"], "Plans");
        assert_eq!(p.folders["b"], "Plans");
        assert_eq!(p.folders["c"], "Two");
    }

    use super::*;

    #[test]
    fn sloped_floor_follows_gradient_through_copy() {
        let mut p = crate::sample_project();
        let floor = p.elements.iter().find(|e| p.category_of(e) == Category::Floor).unwrap().id;
        p.set_slope(floor, DVec2::new(0.1, 0.0));
        let prism = p.prisms().into_iter().find(|s| s.owner == floor).unwrap();
        // 첫 점(x=-4000)이 기준이고 8m 뒤는 800mm 높다.
        assert!((prism.lift(DVec2::new(4000.0, 0.0)) - 800.0).abs() < 1e-6);
        let source = p.clone();
        let copy = p.paste(&source, &[floor], DVec2::new(10000.0, 0.0), None)[0];
        assert_eq!(p.slope_of(copy), DVec2::new(0.1, 0.0));
        p.transform(&[copy], |q| q.perp());
        assert!(p.slope_of(copy).distance(DVec2::new(0.0, 0.1)) < 1e-9);
    }

    #[test]
    fn views_reorder_and_move_into_folders() {
        let mut p = Project::new();
        for (id, name) in [(901, "A"), (902, "B")] {
            p.sheets.push(Sheet { id, number: name.into(), name: name.into(), large: false, viewports: vec![] });
        }
        p.set_folder("sheet901", Some("Plans"));
        assert!(p.move_view("sheet902", "sheet901"));
        assert_eq!(p.sheets[0].id, 902);
        assert_eq!(p.folders["sheet902"], "Plans");
        assert!(!p.move_view("sheet902", "sec1"));
        p.set_folder("sheet902", None);
        assert!(!p.folders.contains_key("sheet902"));
    }

    #[test]
    fn curtain_panels_change_geometry() {
        let mut p = Project::new();
        p.ensure_types();
        let t = p.types.iter().find(|t| t.family == CURTAIN).unwrap().id;
        let level = p.levels[0].id;
        let wall = p.add(
            t,
            Kind::Wall {
                a: DVec2::ZERO,
                b: DVec2::new(3000.0, 0.0),
                location: LocationLine::Center,
                base: level,
                base_offset: 0.0,
                top: WallTop::Unconnected(3000.0),
                bulge: 0.0,
            },
        );
        assert_eq!(p.curtain_cells(wall), Some((2, 2)));
        let count = |p: &Project, c| p.prisms().iter().filter(|s| s.category == c).count();
        assert_eq!(count(&p, Category::Window), 4);
        p.set_panel(wall, 0, 0, 1);
        p.set_panel(wall, 1, 1, 2);
        assert_eq!((count(&p, Category::Window), count(&p, Category::Wall)), (2, 1));
    }
}
