//! IFC4 내보내기. 레벨은 층, 요소는 분류에 맞는 IFC 객체, 형상은 면 모음(Brep)으로 쓴다. 단위 mm.

use crate::i18n::trf;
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

/// 공유 구성요소의 GlobalId. 같은 객체의 같은 경로는 항상 같다.
fn part_guid(element: u64, path: &str) -> String {
    guid(part_key(path) | 1 << 63, element)
}

fn part_key(path: &str) -> u64 {
    path.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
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
        Category::Beam => "IFCBEAM",
        Category::Stair => "IFCSTAIR",
        Category::Railing => "IFCRAILING",
        Category::Ceiling => "IFCCOVERING",
        Category::Component => "IFCBUILDINGELEMENTPROXY",
        Category::Pad => return None,
    })
}

/// 사용자 지정 속성 세트. Revit의 속성 세트 정의 파일과 같은 탭 구분 형식이다.
pub struct Mapping {
    set: String,
    classes: Vec<String>,
    /// (IFC 속성 이름, 데이터 형식, 원본 매개변수)
    props: Vec<(String, &'static str, String)>,
}

/// "PropertySet:\t이름\tI\tIfcWall,IfcSlab" 줄과 그 아래의 "\t속성\t형식\t매개변수" 줄을 읽는다. #은 주석.
pub fn parse_mapping(source: &str) -> Result<Vec<Mapping>, String> {
    let mut out: Vec<Mapping> = Vec::new();
    for (number, line) in source.trim_start_matches('\u{feff}').lines().enumerate() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let number = number + 1;
        let error = || trf!("Invalid property mapping at line {number}", "속성 매핑 {number}번째 줄이 잘못되었습니다");
        let cells: Vec<&str> = line.split('\t').map(str::trim).collect();
        if cells[0] == "PropertySet:" {
            let [_, set, _, classes] = cells[..] else { return Err(error()) };
            if set.is_empty() {
                return Err(error());
            }
            let classes = classes.split(',').map(|c| c.trim().to_uppercase()).filter(|c| !c.is_empty()).collect();
            out.push(Mapping { set: set.into(), classes, props: vec![] });
        } else {
            let (Some(mapping), ["", name, kind, rest @ ..]) = (out.last_mut(), &cells[..]) else { return Err(error()) };
            let kind = match kind.to_lowercase().as_str() {
                "text" | "label" => "IFCLABEL",
                "length" => "IFCLENGTHMEASURE",
                "real" => "IFCREAL",
                "integer" => "IFCINTEGER",
                "boolean" => "IFCBOOLEAN",
                _ => return Err(error()),
            };
            if name.is_empty() {
                return Err(error());
            }
            // 원본을 생략하면 속성 이름을 매개변수 이름으로 쓴다.
            let from = rest.first().copied().filter(|r| !r.is_empty()).unwrap_or(name);
            mapping.props.push((name.to_string(), kind, from.to_string()));
        }
    }
    Ok(out)
}

/// 매핑에서 쓸 수 없는 항목: 내보내지 않는 IFC 클래스와 어디에도 없는 원본 매개변수.
pub fn unknown_entries(project: &Project, source: &str) -> Result<Vec<String>, String> {
    const BUILT_IN: [&str; 7] = ["Mark", "Comments", "Type Name", "Family", "Thickness", "Width", "Height"];
    let families = crate::family::FamilyCategory::ALL.map(|c| c.ifc().0);
    let classes: Vec<&str> = Category::ALL.iter().filter_map(|c| class(*c)).chain(families).collect();
    let mut out = Vec::new();
    for m in parse_mapping(source)? {
        for c in m.classes.iter().filter(|c| !classes.contains(&c.as_str())) {
            out.push(trf!("{}: class {c} is never exported", "{}: {c} 클래스는 내보내지 않습니다", m.set));
        }
        for (name, _, from) in &m.props {
            let known =
                BUILT_IN.contains(&from.as_str()) || project.families.iter().any(|f| f.family.params.iter().any(|p| p.name == *from));
            if !known {
                out.push(trf!("{}.{name}: parameter '{from}' does not exist", "{}.{name}: '{from}' 매개변수가 없습니다", m.set));
            }
        }
    }
    Ok(out)
}

enum Value {
    Text(String),
    Number(f64),
}

/// 객체의 매개변수 값. 내장 항목, 패밀리 매개변수 순으로 찾는다.
fn parameter(project: &Project, element: u64, ty: &FamilyType, name: &str) -> Option<Value> {
    let remark = project.remarks.get(&element);
    let text = |s: &str| (!s.is_empty()).then(|| Value::Text(s.to_string()));
    let number = |v: f64| (v > 0.0).then_some(Value::Number(v));
    match name {
        "Mark" => return text(&remark?.mark),
        "Comments" => return text(&remark?.comments),
        "Type Name" => return text(&ty.name),
        "Family" => return text(&ty.family),
        "Thickness" => return number(ty.thickness),
        "Width" => return number(ty.width),
        "Height" => return number(ty.height),
        _ => {}
    }
    let family = &project.families.iter().find(|f| f.id == ty.source)?.family;
    let def = family.types.iter().find(|d| d.name == ty.name);
    let own = project.instance_values.get(&element).map(|v| family.with_instance(def, v));
    let values = own.as_ref().or(def);
    values
        .and_then(|d| d.values.iter().find(|v| v.0 == name).map(|v| v.1))
        .or_else(|| family.params.iter().find(|p| p.name == name && p.formula.trim().is_empty()).map(|p| p.value))
        .map(Value::Number)
}

fn custom_properties(f: &mut File, element: u64, product: usize, project: &Project, ty: &FamilyType, class: &str, mappings: &[Mapping]) {
    for (index, mapping) in mappings.iter().enumerate() {
        if !mapping.classes.iter().any(|c| c == class) {
            continue;
        }
        let mut ids = Vec::new();
        for (name, kind, from) in &mapping.props {
            let Some(value) = parameter(project, element, ty, from) else { continue };
            // 값의 형식이 맞지 않으면 그 속성은 쓰지 않는다.
            let written = match (*kind, value) {
                ("IFCLABEL", Value::Text(s)) => text(&s),
                ("IFCLABEL", Value::Number(v)) => text(real(v).trim_end_matches('.')),
                (_, Value::Text(s)) => match (*kind, s.trim()) {
                    ("IFCBOOLEAN", "Yes" | "yes" | "true" | "1") => ".T.".into(),
                    ("IFCBOOLEAN", "No" | "no" | "false" | "0") => ".F.".into(),
                    ("IFCINTEGER", s) => match s.parse::<i64>() {
                        Ok(v) => v.to_string(),
                        Err(_) => continue,
                    },
                    ("IFCREAL" | "IFCLENGTHMEASURE", s) => match s.parse::<f64>() {
                        Ok(v) if v.is_finite() => real(v),
                        _ => continue,
                    },
                    _ => continue,
                },
                ("IFCBOOLEAN", Value::Number(v)) => if v != 0.0 { ".T." } else { ".F." }.into(),
                ("IFCINTEGER", Value::Number(v)) => format!("{}", v.round() as i64),
                (_, Value::Number(v)) => real(v),
            };
            ids.push(f.add(format!("IFCPROPERTYSINGLEVALUE({},$,{kind}({written}),$)", text(name))));
        }
        if ids.is_empty() {
            continue;
        }
        // 속성 세트마다 다른 ID가 되도록 종류 번호를 나눈다.
        let kind = 100 + index as u64 * 2;
        let set = f.add(format!("IFCPROPERTYSET({},$,{},$,{})", guid(kind, element), text(&mapping.set), list(&ids)));
        f.add(format!("IFCRELDEFINESBYPROPERTIES({},$,$,$,(#{product}),#{set})", guid(kind + 1, element)));
    }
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
    // 패밀리 매개변수와 프로젝트 매개변수
    let mut extra = project.family_values(element);
    if let Some(e) = project.element(element) {
        let category = project.category_of(e);
        for x in project.project_params.iter().filter(|x| x.applies(category)) {
            if let Some(v) = project.text_value(element, &x.name) {
                extra.push((x.name.clone(), v.to_string()));
            }
        }
    }
    for (name, value) in extra {
        ids.push(f.add(format!("IFCPROPERTYSINGLEVALUE({},$,IFCTEXT({}),$)", text(&name), text(&value))));
    }
    // 공정은 IFC의 Status 값으로 쓴다.
    if let Some(phase) = project.phase_of(element) {
        let status = match phase {
            crate::phase::Phase::Existing => "EXISTING",
            crate::phase::Phase::Demolished => "DEMOLISH",
        };
        ids.push(f.add(format!("IFCPROPERTYSINGLEVALUE('Status',$,IFCLABEL('{status}'),$)")));
    }
    let set = f.add(format!("IFCPROPERTYSET({},$,'Pset_Giteul',$,{})", guid(7, element), list(&ids)));
    f.add(format!("IFCRELDEFINESBYPROPERTIES({},$,$,$,(#{product}),#{set})", guid(8, element)));
}

/// 공유 구성요소의 속성: 패밀리, 상위 객체, 매개변수
fn part_properties(f: &mut File, project: &Project, element: u64, part: &crate::nested::Part, product: usize) {
    let mut values = vec![
        ("Family".to_string(), part.family.name.clone()),
        ("Reference".to_string(), part.type_name.clone()),
        ("Component".to_string(), part.nested.name.clone()),
        ("Parent".to_string(), element_guid(element)),
    ];
    let def = part.family.types.iter().find(|t| t.name == part.type_name);
    let own = project.nested_values.get(&element).and_then(|m| m.get(&part.path));
    let changed = own.map(|v| part.family.with_instance(def, &v.values));
    if let Ok(computed) = part.family.values(changed.as_ref().or(def)) {
        for x in &part.family.params {
            let value = if x.kind.is_text() {
                part.family.text_of(def, &x.name)
            } else {
                real(computed.get(&x.name).copied().unwrap_or(x.value) / x.kind.scale()).trim_end_matches('.').to_string()
            };
            values.push((x.name.clone(), value));
        }
    }
    let ids: Vec<usize> =
        values.iter().map(|(n, v)| f.add(format!("IFCPROPERTYSINGLEVALUE({},$,IFCTEXT({}),$)", text(n), text(v)))).collect();
    let key = part_key(&part.path);
    let set = f.add(format!("IFCPROPERTYSET({},$,'Pset_Giteul',$,{})", guid(key >> 3 | 1 << 62, element), list(&ids)));
    f.add(format!("IFCRELDEFINESBYPROPERTIES({},$,$,$,(#{product}),#{set})", guid(key >> 3 | 1 << 61, element)));
}

/// 공유 구성요소의 GlobalId (따옴표 없이)
pub fn part_element_guid(element: u64, path: &str) -> String {
    part_guid(element, path).trim_matches('\'').to_string()
}

/// 객체의 IFC GlobalId. BCF에서 객체를 가리킬 때 쓴다.
pub fn element_guid(id: u64) -> String {
    guid(5, id).trim_matches('\'').to_string()
}

pub fn project_guid() -> String {
    guid(1, 0).trim_matches('\'').to_string()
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

    let mut solids: HashMap<(u64, Option<String>), Vec<usize>> = HashMap::new();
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
        solids.entry((prism.owner, prism.part.clone())).or_default().push(f.add(format!("IFCFACETEDBREP(#{shell})")));
    }

    // 불러올 때 검사한 내용이므로 잘못된 매핑은 건너뛴다.
    let mappings = parse_mapping(&project.ifc_mapping).unwrap_or_default();
    let mut contained: Vec<Vec<usize>> = vec![vec![]; levels.len()];
    for e in &project.elements {
        let Some(ty) = project.ty(e.type_id) else { continue };
        let Some(name) = class(ty.category) else { continue };
        // 로드한 패밀리는 패밀리 분류의 IFC 객체로 쓴다.
        let family = project.family_category(e.type_id).filter(|c| *c != crate::family::FamilyCategory::Component);
        let name = family.map_or(name, |c| c.ifc().0);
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
            | Kind::Beam { level, .. }
            | Kind::Stair { level, .. }
            | Kind::Railing { level, .. } => Some(*level),
        };
        // 공유 중첩 패밀리는 객체 식별자와 경로에서 만든 별도의 IFC 객체로 쓴다.
        let shared: Vec<crate::nested::Part> = project.parts(e.id).into_iter().filter(|p| p.nested.shared).collect();
        for part in &shared {
            let Some(items) = solids.get(&(e.id, Some(part.path.clone()))) else { continue };
            let (entity, kind) = part.family.category.ifc();
            let shape = f.add(format!("IFCSHAPEREPRESENTATION(#{context},'Body','Brep',{})", list(items)));
            let product = f.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{shape}))"));
            let title = text(&format!("{} : {}", part.family.name, part.type_name));
            let head = format!("{},$,{title},$,{},#{placement},#{product},$", part_guid(e.id, &part.path), text(&part.type_name));
            let tail = match part.family.category {
                crate::family::FamilyCategory::Door | crate::family::FamilyCategory::Window => ",$,$,$,$,$".to_string(),
                _ if kind != "NOTDEFINED" => format!(",.{kind}."),
                _ => ",$".to_string(),
            };
            let id = f.add(format!("{entity}({head}{tail})"));
            part_properties(&mut f, project, e.id, part, id);
            if let Some(i) = level.and_then(|l| levels.iter().position(|x| x.id == l)) {
                contained[i].push(id);
            } else if let Some(first) = contained.first_mut() {
                first.push(id);
            }
        }
        let Some(items) = solids.get(&(e.id, None)) else { continue };
        let shape = f.add(format!("IFCSHAPEREPRESENTATION(#{context},'Body','Brep',{})", list(items)));
        let product = f.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{shape}))"));
        let head =
            format!("{},$,{},$,{},#{placement},#{product},$", guid(5, e.id), text(&format!("{} : {}", ty.family, ty.name)), text(&ty.name));
        // 문·창은 높이·폭 속성이 더 있다.
        let tail = match ty.category {
            Category::Door | Category::Window => format!(",{},{},$,$,$", real(ty.height), real(ty.width)),
            _ => match family.map(|c| c.ifc().1) {
                Some(kind) if kind != "NOTDEFINED" => format!(",.{kind}."),
                _ => ",$".to_string(),
            },
        };
        let id = f.add(format!("{name}({head}{tail})"));
        properties(&mut f, e.id, id, project, ty);
        custom_properties(&mut f, e.id, id, project, ty, name, &mappings);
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
    fn user_property_sets_follow_the_mapping_file() {
        let mut p = crate::sample_project();
        p.ifc_mapping =
            "# test\nPropertySet:\tMy_Pset\tI\tIfcWall\n\tFireName\tText\tType Name\n\tThick\tLength\tThickness\n\tMissing\tText\tNope\n"
                .into();
        let out = export(&p);
        assert!(out.contains("'My_Pset'") && out.contains("'FireName'") && out.contains("IFCLENGTHMEASURE("));
        assert!(!out.contains("'Missing'"));
        assert!(parse_mapping("\tNoSet\tText\tMark").is_err());
        assert!(parse_mapping("PropertySet:\tA\tI\tIfcWall\n\tX\tColor\tMark").is_err());
    }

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
