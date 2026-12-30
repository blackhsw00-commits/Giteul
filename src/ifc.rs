//! IFC4 내보내기. 레벨은 층, 요소는 분류에 맞는 IFC 객체, 형상은 면 모음(Brep)으로 쓴다. 단위 mm.

use crate::model::{Category, FamilyType, Kind, Project};
use glam::DVec3;
use std::collections::HashMap;

struct File {
    lines: Vec<String>,
}

impl File {
    fn add(&mut self, body: String) -> usize {
        self.lines.push(body);
        self.lines.len()
    }
}

/// STEP 문자열: ASCII 밖의 글자는 \X2\....\X0\ 로 쓴다.
fn text(s: &str) -> String {
    let mut out = String::from("'");
    for c in s.chars() {
        match c {
            '\'' => out.push_str("''"),
            '\\' => out.push_str("\\\\"),
            ' '..='~' => out.push(c),
            _ => {
                let mut units = [0u16; 2];
                out.push_str("\\X2\\");
                for u in c.encode_utf16(&mut units) {
                    out.push_str(&format!("{u:04X}"));
                }
                out.push_str("\\X0\\");
            }
        }
    }
    out.push('\'');
    out
}

/// 22자리 고유 ID. 같은 객체는 다시 내보내도 같은 값이 된다.
fn guid(kind: u64, id: u64) -> String {
    const CHARS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz_$";
    let mut n: u128 = ((kind as u128) << 64) | id as u128;
    let mut out = [b'0'; 22];
    for c in out.iter_mut().rev() {
        *c = CHARS[(n % 64) as usize];
        n /= 64;
    }
    format!("'{}'", String::from_utf8_lossy(&out))
}

fn real(v: f64) -> String {
    let v = if v.abs() < 5e-7 { 0.0 } else { v };
    let s = format!("{v:.6}");
    s.trim_end_matches('0').to_string()
}

fn list(ids: &[usize]) -> String {
    format!("({})", ids.iter().map(|i| format!("#{i}")).collect::<Vec<_>>().join(","))
}

fn class(c: Category) -> Option<&'static str> {
    Some(match c {
        Category::Wall => "IFCWALL",
        Category::Door => "IFCDOOR",
        Category::Window => "IFCWINDOW",
        Category::Floor => "IFCSLAB",
        Category::Roof => "IFCROOF",
        Category::Column => "IFCCOLUMN",
        Category::Stair => "IFCSTAIR",
        Category::Railing => "IFCRAILING",
        Category::Ceiling => "IFCCOVERING",
        Category::Component => "IFCBUILDINGELEMENTPROXY",
        Category::Pad => return None,
    })
}

/// 속성 매핑: 유형 이름·패밀리·마크·주석·두께를 IFC 속성 세트로 쓴다.
fn properties(f: &mut File, element: u64, product: usize, project: &Project, ty: &FamilyType) {
    let remark = project.remarks.get(&element);
    let mut values = vec![("Reference", text(&ty.name)), ("Family", text(&ty.family))];
    if let Some(r) = remark {
        if !r.mark.is_empty() {
            values.push(("Mark", text(&r.mark)));
        }
        if !r.comments.is_empty() {
            values.push(("Comments", text(&r.comments)));
        }
    }
    let mut ids: Vec<usize> = values.into_iter().map(|(n, v)| f.add(format!("IFCPROPERTYSINGLEVALUE('{n}',$,IFCLABEL({v}),$)"))).collect();
    if ty.thickness > 0.0 {
        ids.push(f.add(format!("IFCPROPERTYSINGLEVALUE('Thickness',$,IFCLENGTHMEASURE({}),$)", real(ty.thickness))));
    }
    let set = f.add(format!("IFCPROPERTYSET({},$,'Pset_Giteul',$,{})", guid(7, element), list(&ids)));
    f.add(format!("IFCRELDEFINESBYPROPERTIES({},$,$,$,(#{product}),#{set})", guid(8, element)));
}

pub fn export(project: &Project) -> String {
    let mut f = File { lines: vec![] };
    let origin = f.add("IFCCARTESIANPOINT((0.,0.,0.))".into());
    let axis = f.add(format!("IFCAXIS2PLACEMENT3D(#{origin},$,$)"));
    // 프로젝트 좌표: 모든 객체의 배치 원점을 측량 위치로 옮기고 진북만큼 돌린다.
    let at = project.location;
    let placement = if at.is_default() {
        f.add(format!("IFCLOCALPLACEMENT($,#{axis})"))
    } else {
        let point = f.add(format!("IFCCARTESIANPOINT(({},{},{}))", real(at.east), real(at.north), real(at.elevation)));
        let up = f.add("IFCDIRECTION((0.,0.,1.))".into());
        let (sin, cos) = at.angle.to_radians().sin_cos();
        let side = f.add(format!("IFCDIRECTION(({},{},0.))", real(cos), real(sin)));
        let site = f.add(format!("IFCAXIS2PLACEMENT3D(#{point},#{up},#{side})"));
        f.add(format!("IFCLOCALPLACEMENT($,#{site})"))
    };
    let context = f.add(format!("IFCGEOMETRICREPRESENTATIONCONTEXT($,'Model',3,1.E-5,#{axis},$)"));
    let mm = f.add("IFCSIUNIT(*,.LENGTHUNIT.,.MILLI.,.METRE.)".into());
    let rad = f.add("IFCSIUNIT(*,.PLANEANGLEUNIT.,$,.RADIAN.)".into());
    let units = f.add(format!("IFCUNITASSIGNMENT((#{mm},#{rad}))"));
    let root = f.add(format!("IFCPROJECT({},$,{},$,$,$,$,(#{context}),#{units})", guid(1, 0), text(&project.name)));
    let building = f.add(format!("IFCBUILDING({},$,{},$,$,#{placement},$,$,.ELEMENT.,$,$,$)", guid(2, 0), text(&project.name)));
    f.add(format!("IFCRELAGGREGATES({},$,$,$,#{root},(#{building}))", guid(3, 0)));
    let mut levels = project.levels.clone();
    levels.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
    let storeys: Vec<usize> = levels
        .iter()
        .map(|l| {
            f.add(format!("IFCBUILDINGSTOREY({},$,{},$,$,#{placement},$,$,.ELEMENT.,{})", guid(4, l.id), text(&l.name), real(l.elevation)))
        })
        .collect();
    if !storeys.is_empty() {
        f.add(format!("IFCRELAGGREGATES({},$,$,$,#{building},{})", guid(3, 1), list(&storeys)));
    }

    let mut solids: HashMap<u64, Vec<usize>> = HashMap::new();
    for prism in project.prisms() {
        let n = prism.poly.len();
        if n < 3 || prism.z1 - prism.z0 < 1e-6 {
            continue;
        }
        let mut points: HashMap<[String; 3], usize> = HashMap::new();
        let mut faces = Vec::new();
        let mut face = |f: &mut File, corners: &[DVec3]| {
            let ids: Vec<usize> = corners
                .iter()
                .map(|p| {
                    let key = [real(p.x), real(p.y), real(p.z)];
                    *points.entry(key.clone()).or_insert_with(|| f.add(format!("IFCCARTESIANPOINT(({}))", key.join(","))))
                })
                .collect();
            let ring = f.add(format!("IFCPOLYLOOP({})", list(&ids)));
            let bound = f.add(format!("IFCFACEOUTERBOUND(#{ring},.T.)"));
            faces.push(f.add(format!("IFCFACE((#{bound}))")));
        };
        // 면이 바깥을 향하도록 아랫면은 시계 방향, 윗면은 반시계 방향으로 쓴다.
        let ccw = crate::model::polygon_area(&prism.poly) > 0.0;
        let mut order: Vec<usize> = (0..n).collect();
        if !ccw {
            order.reverse();
        }
        let top = prism.top_poly();
        let low: Vec<DVec3> = order.iter().map(|&i| prism.poly[i].extend(prism.z0 + prism.lift(prism.poly[i]))).collect();
        let high: Vec<DVec3> = order.iter().map(|&i| top[i].extend(prism.z1 + prism.lift(top[i]))).collect();
        face(&mut f, &low.iter().rev().copied().collect::<Vec<_>>());
        face(&mut f, &high);
        for i in 0..n {
            let j = (i + 1) % n;
            // 윗면이 다른 입체는 옆면이 평면이 아닐 수 있어 삼각형으로 나눈다.
            if prism.top.is_some() {
                face(&mut f, &[low[i], low[j], high[j]]);
                face(&mut f, &[low[i], high[j], high[i]]);
            } else {
                face(&mut f, &[low[i], low[j], high[j], high[i]]);
            }
        }
        let shell = f.add(format!("IFCCLOSEDSHELL({})", list(&faces)));
        solids.entry(prism.owner).or_default().push(f.add(format!("IFCFACETEDBREP(#{shell})")));
    }

    let mut contained: Vec<Vec<usize>> = vec![vec![]; levels.len()];
    for e in &project.elements {
        let (Some(items), Some(ty)) = (solids.get(&e.id), project.ty(e.type_id)) else { continue };
        let Some(name) = class(ty.category) else { continue };
        let level = match &e.kind {
            Kind::Wall { base, .. } => Some(*base),
            Kind::Opening { host, .. } => project.element(*host).and_then(|h| match h.kind {
                Kind::Wall { base, .. } => Some(base),
                _ => None,
            }),
            Kind::Floor { level, .. }
            | Kind::Roof { level, .. }
            | Kind::Pad { level, .. }
            | Kind::Component { level, .. }
            | Kind::Column { level, .. }
            | Kind::Stair { level, .. }
            | Kind::Railing { level, .. } => Some(*level),
        };
        let shape = f.add(format!("IFCSHAPEREPRESENTATION(#{context},'Body','Brep',{})", list(items)));
        let product = f.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{shape}))"));
        let head =
            format!("{},$,{},$,{},#{placement},#{product},$", guid(5, e.id), text(&format!("{} : {}", ty.family, ty.name)), text(&ty.name));
        // 문·창은 높이·폭 속성이 더 있다.
        let tail = match ty.category {
            Category::Door | Category::Window => format!(",{},{},$,$,$", real(ty.height), real(ty.width)),
            _ => ",$".to_string(),
        };
        let id = f.add(format!("{name}({head}{tail})"));
        properties(&mut f, e.id, id, project, ty);
        if let Some(i) = level.and_then(|l| levels.iter().position(|x| x.id == l)) {
            contained[i].push(id);
        } else if let Some(first) = contained.first_mut() {
            first.push(id);
        }
    }
    for (i, members) in contained.iter().enumerate().filter(|(_, m)| !m.is_empty()) {
        f.add(format!("IFCRELCONTAINEDINSPATIALSTRUCTURE({},$,$,$,{},#{})", guid(6, levels[i].id), list(members), storeys[i]));
    }

    let mut out = String::from("ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('ViewDefinition [ReferenceView]'),'2;1');\n");
    out.push_str(&format!("FILE_NAME({},'',(''),(''),'Giteul','Giteul','');\n", text(&format!("{}.ifc", project.name))));
    out.push_str("FILE_SCHEMA(('IFC4'));\nENDSEC;\nDATA;\n");
    for (i, line) in f.lines.iter().enumerate() {
        out.push_str(&format!("#{}={line};\n", i + 1));
    }
    out.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{LocationLine, WallTop};
    use glam::DVec2;

    #[test]
    fn exports_a_wall_on_a_storey() {
        let mut p = Project::new();
        let (type_id, level) = (p.types[0].id, p.levels[0].id);
        p.add(
            type_id,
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
        let out = export(&p);
        assert!(out.starts_with("ISO-10303-21;"));
        assert!(out.ends_with("END-ISO-10303-21;\n"));
        assert_eq!(out.matches("=IFCWALL(").count(), 1);
        assert_eq!(out.matches("=IFCFACE(").count(), 6);
        assert!(out.contains("IFCRELCONTAINEDINSPATIALSTRUCTURE"));
        assert!(out.contains("'Pset_Giteul'") && out.contains("IFCRELDEFINESBYPROPERTIES"));
        p.location = crate::model::Location { east: 1000.0, north: 2000.0, elevation: 0.0, angle: 90.0 };
        assert!(export(&p).contains("IFCCARTESIANPOINT((1000.,2000.,0.))"));
        assert_eq!(text("벽 'A'"), "'\\X2\\BCBD\\X0\\ ''A'''");
    }
}
