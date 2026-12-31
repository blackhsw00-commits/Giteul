//! 형상 유효성 검사와 불리언 연산의 정확도 측정.
//! 연산 자체는 수직 각기둥 조각을 쓰는 방식이며 B-rep 커널이 아니다.

use crate::model::Prism;
use crate::{tr, trf};
use glam::DVec3;
use std::collections::HashMap;

/// 꼭짓점을 합치는 간격 (mm)
const WELD: f64 = 1e-4;

/// 삼각형 모음이 닫혀 있고 면 방향이 바깥을 향하는지 검사하고 부피(mm3)를 돌려준다.
pub fn closed_volume(triangles: &[[DVec3; 3]]) -> Result<f64, String> {
    if triangles.is_empty() {
        return Err(tr("The solid has no faces", "솔리드에 면이 없습니다").into());
    }
    if triangles.iter().flatten().any(|p| !p.is_finite()) {
        return Err(tr("The solid has invalid coordinates", "솔리드 좌표가 올바르지 않습니다").into());
    }
    let key = |p: DVec3| [p.x, p.y, p.z].map(|v| (v / WELD).round() as i64);
    // 모서리마다 (이 방향으로 지난 횟수 - 반대 방향으로 지난 횟수)가 0이어야 한다.
    let mut edges: HashMap<([i64; 3], [i64; 3]), i64> = HashMap::new();
    let origin = triangles[0][0];
    let mut volume = 0.0;
    for t in triangles {
        let k = t.map(key);
        // 넓이가 없는 삼각형은 건너뛴다.
        if k[0] == k[1] || k[1] == k[2] || k[2] == k[0] {
            continue;
        }
        for i in 0..3 {
            let (a, b) = (k[i], k[(i + 1) % 3]);
            let (edge, step) = if a < b { ((a, b), 1) } else { ((b, a), -1) };
            *edges.entry(edge).or_default() += step;
        }
        volume += (t[0] - origin).dot((t[1] - origin).cross(t[2] - origin)) / 6.0;
    }
    let open = edges.values().filter(|n| **n != 0).count();
    if open > 0 {
        return Err(trf!(
            "The solid is not closed or a face points the wrong way ({open} edges)",
            "솔리드가 닫혀 있지 않거나 면 방향이 뒤집혔습니다 (모서리 {open}개)"
        ));
    }
    if volume <= 0.0 {
        return Err(tr("The solid's faces point inward or it has no volume", "솔리드의 면이 안쪽을 향하거나 부피가 없습니다").into());
    }
    Ok(volume)
}

/// 각기둥 조각 하나의 검사. 조각마다 닫힌 솔리드여야 한다.
pub fn check(prism: &Prism) -> Result<f64, String> {
    // 화면에서 숨기는 조각 사이의 옆면도 솔리드의 경계다.
    let whole = Prism { hidden: vec![], ..prism.clone() };
    let triangles: Vec<[DVec3; 3]> = whole.triangles().into_iter().map(|t| t.1).collect();
    closed_volume(&triangles)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::family::{Family, FamilyCategory, Material, cone, cylinder, sphere};
    use crate::model::{Kind, Project};
    use glam::DVec2;
    use std::f64::consts::PI;

    /// (모양, x범위, y범위, z범위, 보이드)
    type Part = (&'static str, [f64; 2], [f64; 2], [f64; 2], bool);

    fn family(parts: &[Part]) -> Family {
        let mut f = Family::template(FamilyCategory::GenericModel);
        f.solids.clear();
        for (i, &(shape, x, y, z, void)) in parts.iter().enumerate() {
            let mut pair = |axis: usize, r: [f64; 2]| {
                (f.add_plane(axis, &format!("a{i}{axis}"), &r[0].to_string()), f.add_plane(axis, &format!("b{i}{axis}"), &r[1].to_string()))
            };
            let (x, y, z) = (pair(0, x), pair(1, y), pair(2, z));
            f.add_solid(&format!("s{i}"), x, y, z, void, Material::Wood);
            let profile = match shape {
                "cylinder" => cylinder(),
                "cone" => cone(),
                "sphere" => sphere(),
                _ => vec![],
            };
            f.solids.last_mut().unwrap().profile = profile;
        }
        f
    }

    /// 프로젝트에 놓은 형상의 부피. 모든 조각이 닫힌 솔리드인지도 확인한다.
    fn measured(f: &Family) -> f64 {
        let mut p = Project::new();
        let t = p.load_family(f).unwrap();
        let level = p.levels[0].id;
        let id = p.add(t, Kind::Component { level, offset: 0.0, position: DVec2::ZERO, angle: 0.0 });
        p.prisms().iter().filter(|s| s.owner == id).map(|s| check(s).unwrap_or_else(|e| panic!("{e}: {:?}", s.poly))).sum()
    }

    fn relative(got: f64, want: f64) -> f64 {
        (got - want).abs() / want
    }

    /// 32각형 원의 넓이
    fn disc(radius: f64) -> f64 {
        16.0 * radius * radius * (PI / 16.0).sin()
    }

    const BLOCK: Part = ("box", [0.0, 1000.0], [0.0, 1000.0], [0.0, 1000.0], false);

    #[test]
    fn box_and_cylinder_voids_are_exact_for_the_polygon_model() {
        let notch = family(&[BLOCK, ("box", [500.0, 1500.0], [500.0, 1500.0], [500.0, 1500.0], true)]);
        assert!(relative(measured(&notch), 1e9 - 500.0f64.powi(3)) < 1e-9);
        let hole = family(&[BLOCK, ("cylinder", [300.0, 700.0], [300.0, 700.0], [-10.0, 1010.0], true)]);
        assert!(relative(measured(&hole), 1e9 - disc(200.0) * 1000.0) < 1e-9);
        // 32각형 근사와 진짜 원의 차이는 구멍 부피의 0.65% 이내다.
        assert!(relative(disc(200.0), PI * 40_000.0) < 0.0065);
        let round = family(&[
            ("cylinder", [0.0, 1000.0], [0.0, 1000.0], [0.0, 1000.0], false),
            ("cylinder", [300.0, 700.0], [300.0, 700.0], [-10.0, 1010.0], true),
        ]);
        assert!(relative(measured(&round), (disc(500.0) - disc(200.0)) * 1000.0) < 1e-9);
    }

    #[test]
    fn curved_voids_are_slice_approximations_with_bounded_error() {
        let ball = family(&[BLOCK, ("sphere", [100.0, 900.0], [100.0, 900.0], [100.0, 900.0], true)]);
        let removed = 1e9 - measured(&ball);
        let exact = 4.0 / 3.0 * PI * 400.0f64.powi(3);
        // 정확한 값이 아니다. 높이 16분할과 32각형의 오차가 2% 안에 있는지만 확인한다.
        assert!(relative(removed, exact) < 0.02 && relative(removed, exact) > 1e-4, "{}", relative(removed, exact));
        let pointed = family(&[BLOCK, ("cone", [100.0, 900.0], [100.0, 900.0], [0.0, 1000.0], true)]);
        let removed = 1e9 - measured(&pointed);
        // 아래 반지름 400, 위 반지름 200의 원뿔대
        let exact = PI * 1000.0 / 3.0 * (160_000.0 + 80_000.0 + 40_000.0);
        assert!(relative(removed, exact) < 0.01, "{}", relative(removed, exact));
    }

    #[test]
    fn touching_coplanar_thin_and_nested_cases() {
        // 면만 닿는 보이드는 아무것도 자르지 않는다.
        let touching = family(&[BLOCK, ("box", [1000.0, 1500.0], [0.0, 1000.0], [0.0, 1000.0], true)]);
        assert!(relative(measured(&touching), 1e9) < 1e-12);
        // 윗면·옆면이 같은 평면인 보이드
        let flush = family(&[BLOCK, ("box", [0.0, 400.0], [0.0, 1000.0], [600.0, 1000.0], true)]);
        assert!(relative(measured(&flush), 1e9 - 400.0 * 1000.0 * 400.0) < 1e-9);
        // 아주 가까운 틈(0.001mm)
        let gap = family(&[BLOCK, ("box", [0.001, 999.999], [400.0, 600.0], [-1.0, 1001.0], true)]);
        assert!(relative(measured(&gap), 1e9 - 999.998 * 200.0 * 1000.0) < 1e-9);
        // 얇은 벽과 작은 개구부
        let wall = family(&[
            ("box", [0.0, 5000.0], [0.0, 10.0], [0.0, 3000.0], false),
            ("box", [100.0, 105.0], [-5.0, 15.0], [100.0, 105.0], true),
        ]);
        assert!(relative(measured(&wall), 5000.0 * 10.0 * 3000.0 - 250.0) < 1e-9);
        // 겹친 보이드와 보이드 안의 보이드
        let nested = family(&[
            BLOCK,
            ("box", [200.0, 800.0], [200.0, 800.0], [-1.0, 1001.0], true),
            ("box", [300.0, 700.0], [300.0, 700.0], [-1.0, 1001.0], true),
            ("box", [700.0, 900.0], [200.0, 800.0], [-1.0, 1001.0], true),
        ]);
        assert!(relative(measured(&nested), 1e9 - 700.0 * 600.0 * 1000.0) < 1e-9);
        // 두 보이드를 적용한 순서가 달라도 결과가 같다.
        let mut reversed = nested.clone();
        reversed.solids[1..].reverse();
        assert!(relative(measured(&reversed), measured(&nested)) < 1e-12);
    }

    fn intersection(a: Part, b: Part) -> f64 {
        let mut f = family(&[a, b]);
        f.solids[1].op = crate::family::SolidOp::Intersect;
        measured(&f)
    }

    #[test]
    fn intersections_and_tangent_solids() {
        let corner: Part = ("box", [500.0, 1500.0], [500.0, 1500.0], [500.0, 1500.0], false);
        assert!(relative(intersection(BLOCK, corner), 500.0f64.powi(3)) < 1e-9);
        let rod: Part = ("cylinder", [300.0, 700.0], [300.0, 700.0], [-10.0, 1010.0], false);
        assert!(relative(intersection(BLOCK, rod), disc(200.0) * 1000.0) < 1e-9);
        // 중심이 400mm 떨어진 반지름 500mm 원기둥 두 개의 겹침 (렌즈 모양)
        let a: Part = ("cylinder", [0.0, 1000.0], [0.0, 1000.0], [0.0, 1000.0], false);
        let b: Part = ("cylinder", [400.0, 1400.0], [0.0, 1000.0], [0.0, 1000.0], false);
        let (r, d) = (500.0f64, 400.0f64);
        let lens = (2.0 * r * r * (d / (2.0 * r)).acos() - d / 2.0 * (4.0 * r * r - d * d).sqrt()) * 1000.0;
        assert!(relative(intersection(a, b), lens) < 0.012, "{}", relative(intersection(a, b), lens));
        // 구와 상자
        let ball: Part = ("sphere", [100.0, 900.0], [100.0, 900.0], [100.0, 900.0], false);
        let exact = 4.0 / 3.0 * PI * 400.0f64.powi(3);
        assert!(relative(intersection(BLOCK, ball), exact) < 0.02);
        // 원뿔대와 상자
        let cone: Part = ("cone", [100.0, 900.0], [100.0, 900.0], [0.0, 1000.0], false);
        let exact = PI * 1000.0 / 3.0 * (160_000.0 + 80_000.0 + 40_000.0);
        assert!(relative(intersection(BLOCK, cone), exact) < 0.01);
        // 옆면에 접하는 원기둥 보이드는 부피를 바꾸지 않거나 접점 근처만 자른다.
        let tangent = family(&[BLOCK, ("cylinder", [1000.0, 1400.0], [300.0, 700.0], [-10.0, 1010.0], true)]);
        assert!(relative(measured(&tangent), 1e9) < 1e-9);
        let inside = family(&[BLOCK, ("cylinder", [600.0, 1000.0], [300.0, 700.0], [-10.0, 1010.0], true)]);
        assert!(relative(measured(&inside), 1e9 - disc(200.0) * 1000.0) < 1e-9);
    }

    #[test]
    #[ignore = "오차 수치 출력용"]
    fn report_errors() {
        let ball = family(&[BLOCK, ("sphere", [100.0, 900.0], [100.0, 900.0], [100.0, 900.0], true)]);
        println!("sphere void {}", relative(1e9 - measured(&ball), 4.0 / 3.0 * PI * 400.0f64.powi(3)));
        let cone = family(&[BLOCK, ("cone", [100.0, 900.0], [100.0, 900.0], [0.0, 1000.0], true)]);
        println!("cone void {}", relative(1e9 - measured(&cone), PI * 1000.0 / 3.0 * 280_000.0));
        println!("circle area {}", relative(disc(1.0), PI));
    }

    #[test]
    fn saved_building_models_have_only_closed_solids() {
        let p: Project = serde_json::from_str(include_str!("testdata/v2.gtl")).unwrap();
        for s in p.prisms().iter().filter(|s| s.poly.len() >= 3 && s.z1 - s.z0 > 1e-6) {
            check(s).unwrap_or_else(|e| panic!("#{}: {e}: {:?}", s.owner, s.poly));
        }
    }

    #[test]
    fn clockwise_profiles_face_outward_too() {
        let square = vec![DVec2::ZERO, DVec2::Y * 100.0, DVec2::new(100.0, 100.0), DVec2::X * 100.0];
        let p = Prism::new(1, crate::model::Category::Floor, square, 0.0, 100.0);
        assert!((check(&p).unwrap() - 1e6).abs() < 1e-6);
        for (normals, corners) in p.triangles() {
            let face = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
            assert!(normals.iter().all(|n| n.dot(face) > 0.0));
        }
    }

    #[test]
    fn open_and_inverted_solids_are_reported() {
        let p = Prism::new(1, crate::model::Category::Component, vec![DVec2::ZERO, DVec2::X * 100.0, DVec2::Y * 100.0], 0.0, 100.0);
        assert!((check(&p).unwrap() - 500_000.0).abs() < 1e-6);
        let triangles: Vec<[DVec3; 3]> = p.triangles().into_iter().map(|t| t.1).collect();
        assert!(closed_volume(&triangles[1..]).unwrap_err().contains("not closed"));
        let inverted: Vec<[DVec3; 3]> = triangles.iter().map(|t| [t[0], t[2], t[1]]).collect();
        assert!(closed_volume(&inverted).unwrap_err().contains("inward"));
        assert!(closed_volume(&[]).is_err());
    }
}
