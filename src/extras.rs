//! 경사 바닥, 커튼월 패널, 재료 라이브러리, 난간 단면 (화면 코드와 분리).

use crate::i18n::tr;
use crate::model::*;
use eframe::egui;
use glam::{DVec2, DVec3};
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

/// 칸 간격을 직접 편집한 커튼월. columns는 시작점부터의 거리, rows는 밑에서의 높이 (mm, 안쪽 선만)
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct CurtainGrid {
    pub wall: u64,
    pub columns: Vec<f64>,
    pub rows: Vec<f64>,
}

/// 그리드 선 사이의 최소 간격
const MIN_CELL: f64 = 100.0;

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
    /// 손잡이 단면. (가로 0~1, 높이 0~1) 점을 순서대로 잇는다. count가 0이면 사각형.
    #[serde(default)]
    pub shape: [[f64; 2]; RAIL_POINTS],
    #[serde(default)]
    pub count: u8,
}

pub const RAIL_POINTS: usize = 16;

impl Rail {
    pub fn profile(&self) -> &[[f64; 2]] {
        &self.shape[..(self.count as usize).min(RAIL_POINTS)]
    }

    pub fn set_profile(&mut self, points: &[[f64; 2]]) {
        let count = points.len().min(RAIL_POINTS);
        self.shape = [[0.0; 2]; RAIL_POINTS];
        self.shape[..count].copy_from_slice(&points[..count]);
        self.count = count as u8;
    }

    /// 단면을 높이별 띠로 자른다: (아래 높이, 위 높이, 아래 [왼, 오른], 위 [왼, 오른]). 모두 0~1.
    /// 한 높이에서 가로로 오목한 부분은 채운다.
    pub fn bands(&self) -> Vec<(f64, f64, [f64; 2], [f64; 2])> {
        let points = self.profile();
        if points.len() < 3 {
            return vec![(0.0, 1.0, [0.0, 1.0], [0.0, 1.0])];
        }
        let mut heights: Vec<f64> = points.iter().map(|p| p[1]).collect();
        heights.sort_by(f64::total_cmp);
        heights.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
        let mut out = Vec::new();
        for pair in heights.windows(2) {
            let (lo, hi) = (pair[0], pair[1]);
            let (mut low, mut high) = ([f64::MAX, f64::MIN], [f64::MAX, f64::MIN]);
            for i in 0..points.len() {
                let (p, q) = (points[i], points[(i + 1) % points.len()]);
                if p[1].min(q[1]) > lo + 1e-6 || p[1].max(q[1]) < hi - 1e-6 {
                    continue;
                }
                let x = |y: f64| p[0] + (q[0] - p[0]) * (y - p[1]) / (q[1] - p[1]);
                low = [low[0].min(x(lo)), low[1].max(x(lo))];
                high = [high[0].min(x(hi)), high[1].max(x(hi))];
            }
            if low[0] <= low[1] {
                out.push((lo, hi, low, high));
            }
        }
        out
    }
}

pub fn round_profile() -> Vec<[f64; 2]> {
    (0..RAIL_POINTS)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / RAIL_POINTS as f64;
            [0.5 + 0.5 * a.cos(), 0.5 + 0.5 * a.sin()]
        })
        .collect()
}

/// 손에 잡기 좋은 버섯 모양
pub fn handrail_profile() -> Vec<[f64; 2]> {
    vec![[0.3, 0.0], [0.7, 0.0], [0.7, 0.4], [1.0, 0.6], [0.85, 0.9], [0.5, 1.0], [0.15, 0.9], [0.0, 0.6], [0.3, 0.4]]
}

impl Default for Rail {
    fn default() -> Self {
        Rail { height: 1100.0, spacing: 1000.0, rail_width: 50.0, rail_depth: 50.0, post: 50.0, shape: [[0.0; 2]; RAIL_POINTS], count: 0 }
    }
}

/// 유형 속성의 손잡이 단면 편집
pub fn rail_profile_ui(ui: &mut egui::Ui, rail: &mut Rail) {
    let presets =
        [(tr("Rectangle", "사각형"), Vec::new()), (tr("Round", "원형"), round_profile()), (tr("Handrail", "손잡이형"), handrail_profile())];
    let current = presets.iter().find(|p| p.1 == rail.profile()).map_or(tr("Custom", "사용자 지정"), |p| p.0);
    ui.horizontal(|ui| {
        ui.label(tr("Profile", "단면"));
        egui::ComboBox::from_id_salt("rail profile").selected_text(current).show_ui(ui, |ui| {
            for (name, points) in &presets {
                if ui.selectable_label(current == *name, *name).clicked() {
                    rail.set_profile(points);
                }
            }
            if ui.selectable_label(false, tr("Custom", "사용자 지정")).clicked() {
                rail.set_profile(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
            }
        });
    });
    let mut points = rail.profile().to_vec();
    if points.is_empty() {
        return;
    }
    egui::CollapsingHeader::new(tr("Profile points (X, Y)", "단면 점 (X, Y)")).id_salt("rail points").show(ui, |ui| {
        let (mut add, mut remove) = (None, None);
        let count = points.len();
        for (i, p) in points.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                for v in p.iter_mut() {
                    ui.add(egui::DragValue::new(v).range(0.0..=1.0).speed(0.01).fixed_decimals(2));
                }
                if count < RAIL_POINTS && ui.small_button("+").clicked() {
                    add = Some(i);
                }
                if count > 3 && ui.small_button("−").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = add {
            let next = points[(i + 1) % count];
            points.insert(i + 1, [(points[i][0] + next[0]) / 2.0, (points[i][1] + next[1]) / 2.0]);
        }
        if let Some(i) = remove {
            points.remove(i);
        }
        rail.set_profile(&points);
    });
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

    /// 다른 프로젝트의 형상을 이 프로젝트 좌표의 삼각형으로 바꾼다. 두 프로젝트의 측량 좌표를 맞춘다.
    pub fn appended_mesh(&self, source: &Project) -> Vec<[DVec3; 3]> {
        let (from, to) = (source.location, self.location);
        let turn = DVec2::from_angle(-to.angle.to_radians());
        let place = |p: DVec3| {
            let at = turn.rotate(from.survey(p.truncate()) - DVec2::new(to.east, to.north));
            at.extend(p.z + from.elevation - to.elevation)
        };
        let own = source.prisms().into_iter().flat_map(|s| s.triangles().into_iter().map(|t| t.1).collect::<Vec<_>>());
        let linked = source.underlays.iter().flat_map(|u| u.mesh.iter().copied());
        own.chain(linked).map(|t| t.map(place)).collect()
    }

    /// 커튼월의 세로선·가로선 위치. 양 끝을 포함한다.
    pub fn curtain_lines(&self, wall: u64) -> Option<(Vec<f64>, Vec<f64>)> {
        let t = self.ty(self.element(wall)?.type_id).filter(|t| t.family == CURTAIN)?;
        let (s, (z0, z1)) = (self.wall_shape(wall)?, self.wall_z(wall)?);
        let spacing = t.width.max(200.0);
        let edited = self.curtain_grids.iter().find(|g| g.wall == wall);
        let lines = |total: f64, inner: Option<&Vec<f64>>| {
            let mut out = vec![0.0];
            match inner {
                // 벽이 짧아지면 밖으로 나간 선은 쓰지 않는다.
                Some(inner) => out.extend(inner.iter().copied().filter(|v| *v > 1.0 && *v < total - 1.0)),
                None => {
                    let cells = (total / spacing).ceil().max(1.0) as usize;
                    out.extend((1..cells).map(|i| total * i as f64 / cells as f64));
                }
            }
            out.push(total);
            out
        };
        Some((lines(s.length, edited.map(|g| &g.columns)), lines(z1 - z0, edited.map(|g| &g.rows))))
    }

    /// 커튼월의 (열, 행) 수
    pub fn curtain_cells(&self, wall: u64) -> Option<(usize, usize)> {
        let (columns, rows) = self.curtain_lines(wall)?;
        Some((columns.len() - 1, rows.len() - 1))
    }

    /// 편집할 수 있게 현재 선을 저장해 둔다.
    fn curtain_grid_mut(&mut self, wall: u64) -> Option<&mut CurtainGrid> {
        if !self.curtain_grids.iter().any(|g| g.wall == wall) {
            let (columns, rows) = self.curtain_lines(wall)?;
            let inner = |v: Vec<f64>| v[1..v.len() - 1].to_vec();
            self.curtain_grids.push(CurtainGrid { wall, columns: inner(columns), rows: inner(rows) });
        }
        self.curtain_grids.iter_mut().find(|g| g.wall == wall)
    }

    /// 가장 넓은 칸을 반으로 나누는 선을 넣는다. vertical이면 세로선.
    pub fn add_curtain_line(&mut self, wall: u64, vertical: bool) -> bool {
        let Some((columns, rows)) = self.curtain_lines(wall) else { return false };
        let lines = if vertical { columns } else { rows };
        let widest = lines.windows(2).enumerate().rev().max_by(|a, b| (a.1[1] - a.1[0]).total_cmp(&(b.1[1] - b.1[0])));
        let Some((cell, pair)) = widest.filter(|(_, w)| w[1] - w[0] >= MIN_CELL * 2.0) else { return false };
        let middle = (pair[0] + pair[1]) / 2.0;
        let Some(grid) = self.curtain_grid_mut(wall) else { return false };
        let inner = if vertical { &mut grid.columns } else { &mut grid.rows };
        inner.push(middle);
        inner.sort_by(f64::total_cmp);
        // 뒤쪽 칸의 번호를 밀고, 나눈 칸은 같은 패널로 채운다.
        let mut copies = Vec::new();
        for p in self.panels.iter_mut().filter(|p| p.wall == wall) {
            let index = if vertical { &mut p.column } else { &mut p.row };
            if *index > cell {
                *index += 1;
            } else if *index == cell {
                let mut copy = *p;
                *(if vertical { &mut copy.column } else { &mut copy.row }) += 1;
                copies.push(copy);
            }
        }
        self.panels.extend(copies);
        true
    }

    /// index번째 안쪽 선을 지우고 양옆 칸을 합친다 (앞 칸의 패널이 남는다).
    pub fn remove_curtain_line(&mut self, wall: u64, vertical: bool, index: usize) {
        let Some(grid) = self.curtain_grid_mut(wall) else { return };
        let inner = if vertical { &mut grid.columns } else { &mut grid.rows };
        if index >= inner.len() {
            return;
        }
        inner.remove(index);
        let at = |p: &Panel| if vertical { p.column } else { p.row };
        self.panels.retain(|p| p.wall != wall || at(p) != index + 1);
        for p in self.panels.iter_mut().filter(|p| p.wall == wall) {
            let i = if vertical { &mut p.column } else { &mut p.row };
            if *i > index + 1 {
                *i -= 1;
            }
        }
    }

    /// index번째 안쪽 선을 옮긴다. 이웃 선을 넘지 않는다.
    pub fn move_curtain_line(&mut self, wall: u64, vertical: bool, index: usize, to: f64) {
        let Some((columns, rows)) = self.curtain_lines(wall) else { return };
        let lines = if vertical { columns } else { rows };
        let (Some(&low), Some(&high)) = (lines.get(index), lines.get(index + 2)) else { return };
        if high - low < MIN_CELL * 2.0 || !to.is_finite() {
            return;
        }
        let Some(grid) = self.curtain_grid_mut(wall) else { return };
        if let Some(line) = (if vertical { &mut grid.columns } else { &mut grid.rows }).get_mut(index) {
            *line = to.clamp(low + MIN_CELL, high - MIN_CELL);
        }
    }

    /// 유형의 간격으로 되돌린다.
    pub fn reset_curtain_grid(&mut self, wall: u64) {
        self.curtain_grids.retain(|g| g.wall != wall);
        let Some((columns, rows)) = self.curtain_cells(wall) else { return };
        self.panels.retain(|p| p.wall != wall || (p.column < columns && p.row < rows));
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
    fn curtain_grid_lines_add_move_remove() {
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
        p.set_panel(wall, 1, 0, 1);
        assert!(p.add_curtain_line(wall, true));
        // 첫 칸을 나눴으므로 솔리드 칸은 한 칸 뒤로 밀린다.
        assert_eq!(p.curtain_lines(wall).unwrap().0, vec![0.0, 750.0, 1500.0, 3000.0]);
        assert_eq!((p.panel_of(wall, 1, 0), p.panel_of(wall, 2, 0)), (0, 1));
        p.move_curtain_line(wall, true, 0, 5000.0);
        assert_eq!(p.curtain_lines(wall).unwrap().0[1], 1400.0);
        p.remove_curtain_line(wall, true, 0);
        assert_eq!(p.curtain_cells(wall), Some((2, 2)));
        assert_eq!(p.panel_of(wall, 1, 0), 1);
        p.remove_curtain_line(wall, false, 0);
        assert_eq!(p.curtain_cells(wall), Some((2, 1)));
        let glass = p.prisms().iter().filter(|s| s.category == Category::Window).count();
        assert_eq!(glass, 1);
        p.reset_curtain_grid(wall);
        assert_eq!(p.curtain_cells(wall), Some((2, 2)));
    }

    #[test]
    fn appended_models_follow_survey_coordinates() {
        let mut host = Project::new();
        let source = crate::sample_project();
        let same = host.appended_mesh(&source);
        assert!(!same.is_empty());
        host.location.east = 1000.0;
        host.location.elevation = -500.0;
        let moved = host.appended_mesh(&source);
        assert!((moved[0][0] - same[0][0] - DVec3::new(-1000.0, 0.0, 500.0)).length() < 1e-6);
    }

    #[test]
    fn rail_profile_is_cut_into_bands() {
        let mut rail = Rail::default();
        assert_eq!(rail.bands(), vec![(0.0, 1.0, [0.0, 1.0], [0.0, 1.0])]);
        rail.set_profile(&[[0.0, 0.0], [1.0, 0.0], [0.5, 1.0]]);
        assert_eq!(rail.bands(), vec![(0.0, 1.0, [0.0, 1.0], [0.5, 0.5])]);
        rail.set_profile(&handrail_profile());
        let bands = rail.bands();
        assert_eq!(bands.len(), 4);
        assert!(bands.windows(2).all(|w| w[0].1 == w[1].0));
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
