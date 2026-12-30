//! 건물 하나를 처음부터 만들어 저장·다시 열기까지 확인하는 통합 시나리오.
//! 순서는 docs/SCENARIO.md와 같다.

use crate::family::{Family, FamilyCategory};
use crate::model::*;
use crate::{annotate, extras, schedule, sheet};
use glam::DVec2;

fn v(x: f64, y: f64) -> DVec2 {
    DVec2::new(x, y)
}

fn type_of(p: &Project, category: Category, family: &str) -> u64 {
    p.types.iter().find(|t| t.category == category && t.family == family).unwrap_or_else(|| panic!("{family}")).id
}

fn wall(p: &mut Project, t: u64, a: DVec2, b: DVec2, base: u64, top: u64) -> u64 {
    let top = WallTop::Level { level: top, offset: 0.0 };
    p.add(t, Kind::Wall { a, b, location: LocationLine::Center, base, base_offset: 0.0, top, bulge: 0.0 })
}

/// 편집을 적용하고 거절이나 경고가 없어야 한다.
fn step<T>(p: &mut Project, name: &str, f: impl FnOnce(&mut Project) -> T) -> T {
    let (result, outcome) = p.apply_edit(f);
    assert_eq!(outcome.message(), None, "{name}");
    result
}

#[test]
fn build_a_house_save_and_reopen() {
    let mut p = Project::new();
    // 1. 레벨 세 개
    let (l1, l2) = (p.levels[0].id, p.levels[1].id);
    let l3 = step(&mut p, "levels", |p| p.add_level("Roof Level", 6000.0));
    assert_eq!(p.levels.len(), 3);

    // 5. 복합 구조 벽 유형 (외벽 300 = 100 + 100 + 100)
    let outer = type_of(&p, Category::Wall, "Basic Wall");
    let outer = p.types.iter().find(|t| t.name == "Exterior 300mm").map_or(outer, |t| t.id);
    let layer = p.types.iter().find_map(|t| t.layers.first().cloned());
    let inner = p.types.iter().find(|t| t.name == "Generic 100mm").unwrap().id;
    step(&mut p, "layers", |p| {
        let mut base = layer.unwrap_or(Layer { function: 0, thickness: 100.0 });
        base.thickness = 100.0;
        let t = p.types.iter_mut().find(|t| t.id == outer).unwrap();
        t.layers = vec![base; 3];
        t.wrap = true;
    });

    // 2. 외벽과 내부벽, 3. 결합
    let c = [v(0.0, 0.0), v(9000.0, 0.0), v(9000.0, 7000.0), v(0.0, 7000.0)];
    let walls: Vec<u64> = step(&mut p, "exterior", |p| (0..4).map(|i| wall(p, outer, c[i], c[(i + 1) % 4], l1, l2)).collect());
    let upper: Vec<u64> = step(&mut p, "upper", |p| (0..4).map(|i| wall(p, outer, c[i], c[(i + 1) % 4], l2, l3)).collect());
    let split = step(&mut p, "interior", |p| wall(p, inner, v(5000.0, 0.0), v(5000.0, 7000.0), l1, l2));
    let shape = p.wall_shape(walls[0]).unwrap();
    assert!(shape.footprint().len() >= 4);

    // 4. 문과 창
    let door = p.types.iter().find(|t| t.category == Category::Door).unwrap().id;
    let window = p.types.iter().find(|t| t.category == Category::Window).unwrap().id;
    let opening = |host, along, sill| Kind::Opening { host, along, sill, flip: false, hand: false };
    let openings = step(&mut p, "openings", |p| {
        [
            p.add(door, opening(walls[0], 2000.0, 0.0)),
            p.add(door, opening(split, 3500.0, 0.0)),
            p.add(window, opening(walls[0], 7000.0, 900.0)),
            p.add(window, opening(walls[2], 2000.0, 900.0)),
            p.add(window, opening(upper[1], 3500.0, 900.0)),
        ]
    });
    assert!(p.misfit_openings().is_empty() && p.blocked_openings().is_empty());

    // 6. 바닥과 천장, 7. 경사 지붕
    let floor = p.types.iter().find(|t| t.category == Category::Floor).unwrap().id;
    let ceiling = type_of(&p, Category::Ceiling, "Ceiling");
    p.types.iter_mut().find(|t| t.id == ceiling).unwrap().grid = 600.0;
    let roof = p.types.iter().find(|t| t.category == Category::Roof).unwrap().id;
    let (ground, second, top) = step(&mut p, "floors", |p| {
        let ground = p.add(floor, Kind::Floor { level: l1, offset: 0.0, points: c.to_vec() });
        let second = p.add(floor, Kind::Floor { level: l2, offset: 0.0, points: c.to_vec() });
        p.add(ceiling, Kind::Floor { level: l1, offset: 2700.0, points: c.to_vec() });
        let top = p.add(roof, Kind::Roof { level: l3, offset: 0.0, points: c.to_vec(), slope: 30.0, gables: vec![1, 3] });
        (ground, second, top)
    });
    assert!(crate::roof::build(&c, 30.0, &[1, 3]).is_some());
    // 박공 쪽 벽은 지붕에 부착해야 삼각형 부분이 채워진다.
    step(&mut p, "gables", |p| assert!(p.attach_to_roof(upper[1]) && p.attach_to_roof(upper[3])));
    assert!(p.gable_area(upper[1]) > 1e6, "gable {}", p.gable_area(upper[1]));

    // 8. 계단, 개구부, 난간
    let stair_type = type_of(&p, Category::Stair, "Stair");
    let rail_type = type_of(&p, Category::Railing, "Railing");
    step(&mut p, "stair", |p| {
        p.add(stair_type, Kind::Stair { level: l1, offset: 0.0, start: v(6000.0, 1000.0), end: v(6000.0, 5500.0), turns: vec![] });
        p.add_hole(l2, v(5300.0, 900.0), v(6700.0, 5600.0)).unwrap();
        p.add(rail_type, Kind::Railing { level: l2, offset: 0.0, points: vec![v(6700.0, 900.0), v(6700.0, 5600.0)] });
    });
    assert_eq!(p.holes_of(second).count(), 1);

    // 9. 커튼월
    let curtain_type = type_of(&p, Category::Wall, CURTAIN);
    let curtain = step(&mut p, "curtain", |p| {
        let id = wall(p, curtain_type, v(10000.0, 0.0), v(10000.0, 6000.0), l1, l2);
        p.panels.push(extras::Panel { wall: id, column: 0, row: 0, kind: 1 });
        id
    });

    // 10. 패밀리 객체
    let table = step(&mut p, "family", |p| {
        let mut family = Family::template(FamilyCategory::Component);
        family.ensure_type_ids();
        family.params.iter_mut().find(|x| x.name == "Leg").unwrap().instance = true;
        let t = p.load_family(&family).unwrap();
        let id = p.add(t, Kind::Component { level: l1, offset: 0.0, position: v(2500.0, 3500.0), angle: 0.0 });
        p.set_instance_value(id, "Leg", Some(90.0)).unwrap();
        id
    });

    // 11. 치수와 잠금
    step(&mut p, "dimension", |p| {
        let id = p.take_id();
        let anchors = [p.anchor_at(c[0]), p.anchor_at(c[1])];
        assert!(anchors.iter().all(Option::is_some));
        p.dimensions.push(Dimension { id, level: l1, a: c[0], b: c[1], place: v(4500.0, -1000.0), anchors, kind: 0, vertex: DVec2::ZERO });
        p.toggle_lock(Lock::Dimension { id, value: 9000.0 });
    });
    let (_, rejected) = p.apply_edit(|p| p.set_wall_length(walls[0], 8000.0));
    assert!(rejected.rejected.is_some(), "locked dimension");

    // 12. 룸과 일람표
    step(&mut p, "rooms", |p| {
        p.add_room(l1, v(2500.0, 3500.0));
        p.add_room(l1, v(7000.0, 3500.0));
    });
    for r in &p.rooms {
        assert!(annotate::room_boundary(&p, r.level, r.position).is_some(), "{}", r.name);
    }
    let count = |p: &Project, category| schedule::schedule(p, category).rows.len();
    assert_eq!(count(&p, Category::Door), 2);
    assert_eq!(count(&p, Category::Window), 3);
    assert_eq!(count(&p, Category::Wall), 10);
    assert_eq!(schedule::rooms(&p).rows.len(), 2);

    // 13. 단면과 입면, 14. 시트, 15. PDF
    let section = step(&mut p, "section", |p| p.add_section(v(-1000.0, 3500.0), v(11000.0, 3500.0)));
    let sheet_id = step(&mut p, "sheet", |p| {
        let id = p.add_sheet();
        let views = [SheetView::Plan(l1), SheetView::Elevation(0), SheetView::Section(section)];
        let s = p.sheets.iter_mut().find(|s| s.id == id).unwrap();
        s.large = true;
        s.viewports = views
            .iter()
            .enumerate()
            .map(|(i, &view)| Viewport { view, position: v(150.0 + 250.0 * i as f64, 300.0), scale: 100.0 })
            .collect();
        id
    });
    let print = |p: &Project| {
        let s = p.sheets.iter().find(|s| s.id == sheet_id).unwrap();
        let (prims, boxes) = sheet::compose(p, s);
        assert_eq!(boxes.len(), 3);
        assert!(boxes.iter().all(|(a, b)| (*b - *a).min_element() > 10.0), "empty view {boxes:?}");
        sheet::pdf(&[(prims, s.size())])
    };
    let pdf = print(&p);
    assert!(pdf.starts_with(b"%PDF") && pdf.len() > 2000);

    for table in [schedule::rooms(&p), schedule::schedule(&p, Category::Wall), schedule::schedule(&p, Category::Floor)] {
        println!("{}", table.to_csv());
    }
    if let Ok(out) = std::env::var("GITEUL_SCENARIO") {
        p.save(std::path::Path::new(&out)).unwrap();
        std::fs::write(std::path::Path::new(&out).with_extension("pdf"), &pdf).unwrap();
    }

    // 16. 저장 후 종료, 17. 다시 열기
    let path = std::env::temp_dir().join(format!("giteul-scenario-{}.gtl", std::process::id()));
    p.save(&path).unwrap();
    let opened = Project::load(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(opened, p);
    assert_eq!(opened.prisms().len(), p.prisms().len());
    assert_eq!(print(&opened), pdf);
    for category in [Category::Wall, Category::Door, Category::Window, Category::Floor, Category::Roof, Category::Component] {
        assert_eq!(schedule::schedule(&opened, category).to_csv(), schedule::schedule(&p, category).to_csv());
    }
    for id in openings.into_iter().chain([ground, top, curtain, table]) {
        assert!(opened.prisms().iter().any(|s| s.owner == id), "no geometry for {id}");
    }
}
