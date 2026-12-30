//! IFC 가져오기. 레빗의 링크처럼 참조용 형상(삼각형)만 읽어 평면 밑그림과 3D에 보여 준다.
//! 지원: Brep, 삼각·다각형 면 모음, 돌출 형상, 매핑 형상. 개구부 빼기는 하지 않는다.

use crate::i18n::tr;
use crate::model::triangulate;
use glam::{DMat4, DVec2, DVec3, DVec4};
use std::collections::HashMap;

const LIMIT: usize = 200_000;

#[derive(Debug, Clone)]
enum Value {
    Ref(u64),
    Number(f64),
    Text(String),
    List(Vec<Value>),
    Enum(String),
    Empty,
}

struct Entity {
    kind: String,
    args: Vec<Value>,
}

struct Reader<'a> {
    s: &'a [u8],
    i: usize,
}

impl Reader<'_> {
    fn skip(&mut self) {
        loop {
            while self.s.get(self.i).is_some_and(u8::is_ascii_whitespace) {
                self.i += 1;
            }
            if self.s[self.i..].starts_with(b"/*") {
                self.i += 2;
                while self.i < self.s.len() && !self.s[self.i..].starts_with(b"*/") {
                    self.i += 1;
                }
                self.i = (self.i + 2).min(self.s.len());
            } else {
                return;
            }
        }
    }
    fn take(&mut self, c: u8) -> bool {
        self.skip();
        let found = self.s.get(self.i) == Some(&c);
        if found {
            self.i += 1;
        }
        found
    }
    fn word(&mut self) -> String {
        let start = self.i;
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') {
            self.i += 1;
        }
        String::from_utf8_lossy(&self.s[start..self.i]).to_ascii_uppercase()
    }
    fn value(&mut self, depth: usize) -> Value {
        self.skip();
        let Some(&c) = self.s.get(self.i) else { return Value::Empty };
        match c {
            b'#' => {
                self.i += 1;
                self.word().parse().map_or(Value::Empty, Value::Ref)
            }
            b'(' => {
                self.i += 1;
                Value::List(self.list(depth + 1))
            }
            b'\'' => {
                self.i += 1;
                let mut out = Vec::new();
                while let Some(&c) = self.s.get(self.i) {
                    self.i += 1;
                    if c == b'\'' {
                        if self.s.get(self.i) != Some(&b'\'') {
                            break;
                        }
                        self.i += 1;
                    }
                    out.push(c);
                }
                Value::Text(String::from_utf8_lossy(&out).into_owned())
            }
            b'.' => {
                self.i += 1;
                let w = self.word();
                self.take(b'.');
                Value::Enum(w)
            }
            b'$' | b'*' => {
                self.i += 1;
                Value::Empty
            }
            c if c.is_ascii_digit() || c == b'-' || c == b'+' => {
                let start = self.i;
                self.i += 1;
                while self.s.get(self.i).is_some_and(|c| c.is_ascii_digit() || b".Ee+-".contains(c)) {
                    self.i += 1;
                }
                std::str::from_utf8(&self.s[start..self.i]).ok().and_then(|s| s.parse().ok()).map_or(Value::Empty, Value::Number)
            }
            c if c.is_ascii_alphabetic() => {
                // IFCLABEL('x') 같은 형 지정 값
                self.word();
                if self.take(b'(') { self.list(depth + 1).into_iter().next().unwrap_or(Value::Empty) } else { Value::Empty }
            }
            _ => {
                self.i += 1;
                Value::Empty
            }
        }
    }
    fn list(&mut self, depth: usize) -> Vec<Value> {
        let mut out = Vec::new();
        if depth > 32 {
            return out;
        }
        loop {
            if self.take(b')') || self.i >= self.s.len() {
                return out;
            }
            out.push(self.value(depth));
            self.take(b',');
        }
    }
}

fn entities(text: &str) -> HashMap<u64, Entity> {
    let mut r = Reader { s: text.as_bytes(), i: 0 };
    let mut out = HashMap::new();
    while r.i < r.s.len() {
        r.skip();
        if r.take(b'#') {
            let id = r.word().parse::<u64>();
            if r.take(b'=') {
                r.skip();
                let kind = r.word();
                if r.take(b'(') {
                    let args = r.list(0);
                    if let Ok(id) = id {
                        out.insert(id, Entity { kind, args });
                    }
                }
            }
        } else if r.i < r.s.len() {
            // 머리말의 문자열 안 '#'을 건너뛴다.
            if r.s[r.i] == b'\'' {
                r.value(0);
            } else {
                r.i += 1;
            }
        }
    }
    out
}

impl Value {
    fn list(&self) -> &[Value] {
        if let Value::List(l) = self { l } else { &[] }
    }
    fn number(&self) -> f64 {
        if let Value::Number(n) = self { *n } else { 0.0 }
    }
}

struct Model {
    entities: HashMap<u64, Entity>,
    out: Vec<[DVec3; 3]>,
}

impl Model {
    fn get(&self, v: &Value) -> Option<&Entity> {
        match v {
            Value::Ref(id) => self.entities.get(id),
            _ => None,
        }
    }
    fn arg<'a>(e: &'a Entity, i: usize) -> &'a Value {
        e.args.get(i).unwrap_or(&Value::Empty)
    }

    fn point(&self, v: &Value) -> Option<DVec3> {
        let c = Self::arg(self.get(v)?, 0).list();
        let at = |i: usize| c.get(i).map_or(0.0, Value::number);
        Some(DVec3::new(at(0), at(1), at(2)))
    }
    fn direction(&self, v: &Value, default: DVec3) -> DVec3 {
        self.point(v).and_then(DVec3::try_normalize).unwrap_or(default)
    }
    /// IfcAxis2Placement2D/3D
    fn axis(&self, v: &Value) -> DMat4 {
        let Some(e) = self.get(v) else { return DMat4::IDENTITY };
        let origin = self.point(Self::arg(e, 0)).unwrap_or(DVec3::ZERO);
        let (z, x) = if e.kind == "IFCAXIS2PLACEMENT2D" {
            (DVec3::Z, self.direction(Self::arg(e, 1), DVec3::X))
        } else {
            (self.direction(Self::arg(e, 1), DVec3::Z), self.direction(Self::arg(e, 2), DVec3::X))
        };
        let x = (x - z * x.dot(z)).try_normalize().unwrap_or_else(|| z.any_orthonormal_vector());
        DMat4::from_cols(x.extend(0.0), z.cross(x).extend(0.0), z.extend(0.0), origin.extend(1.0))
    }
    fn placement(&self, v: &Value, depth: usize) -> DMat4 {
        match self.get(v) {
            Some(e) if e.kind == "IFCLOCALPLACEMENT" && depth < 32 => {
                self.placement(Self::arg(e, 0), depth + 1) * self.axis(Self::arg(e, 1))
            }
            _ => DMat4::IDENTITY,
        }
    }

    fn polygon(&mut self, points: &[DVec3], m: DMat4) {
        if points.len() < 3 || self.out.len() >= LIMIT {
            return;
        }
        // 면의 법선(Newell)으로 평면을 정해 삼각형으로 나눈다.
        let n = (0..points.len())
            .map(|i| {
                let (a, b) = (points[i] - points[0], points[(i + 1) % points.len()] - points[0]);
                a.cross(b)
            })
            .sum::<DVec3>();
        let Some(n) = n.try_normalize() else { return };
        let u = n.any_orthonormal_vector();
        let v = n.cross(u);
        let flat: Vec<DVec2> = points.iter().map(|p| DVec2::new((*p - points[0]).dot(u), (*p - points[0]).dot(v))).collect();
        for t in triangulate(&flat) {
            self.out.push(t.map(|q| m.transform_point3(points[0] + u * q.x + v * q.y)));
        }
    }

    fn loop_points(&self, v: &Value) -> Vec<DVec3> {
        self.get(v).map_or_else(Vec::new, |e| Self::arg(e, 0).list().iter().filter_map(|p| self.point(p)).collect())
    }

    fn curve(&self, v: &Value) -> Vec<DVec3> {
        let Some(e) = self.get(v) else { return vec![] };
        let mut points = match e.kind.as_str() {
            "IFCPOLYLINE" => self.loop_points(v),
            "IFCINDEXEDPOLYCURVE" => self.get(Self::arg(e, 0)).map_or_else(Vec::new, |list| {
                Self::arg(list, 0)
                    .list()
                    .iter()
                    .map(|p| {
                        let c = p.list();
                        DVec3::new(c.first().map_or(0.0, Value::number), c.get(1).map_or(0.0, Value::number), 0.0)
                    })
                    .collect()
            }),
            _ => vec![],
        };
        if points.len() > 1 && points[0].distance(points[points.len() - 1]) < 1e-9 {
            points.pop();
        }
        points
    }

    fn profile(&self, v: &Value) -> Vec<DVec3> {
        let Some(e) = self.get(v) else { return vec![] };
        let ring =
            |r: f64| (0..32).map(|i| (DVec2::from_angle(std::f64::consts::TAU * i as f64 / 32.0) * r).extend(0.0)).collect::<Vec<_>>();
        match e.kind.as_str() {
            "IFCRECTANGLEPROFILEDEF" => {
                let (m, x, y) = (self.axis(Self::arg(e, 2)), Self::arg(e, 3).number() / 2.0, Self::arg(e, 4).number() / 2.0);
                [(-x, -y), (x, -y), (x, y), (-x, y)].iter().map(|p| m.transform_point3(DVec3::new(p.0, p.1, 0.0))).collect()
            }
            "IFCCIRCLEPROFILEDEF" => {
                let m = self.axis(Self::arg(e, 2));
                ring(Self::arg(e, 3).number()).into_iter().map(|p| m.transform_point3(p)).collect()
            }
            "IFCARBITRARYCLOSEDPROFILEDEF" | "IFCARBITRARYPROFILEDEFWITHVOIDS" => self.curve(Self::arg(e, 2)),
            _ => vec![],
        }
    }

    fn item(&mut self, v: &Value, m: DMat4, depth: usize) {
        if depth > 16 || self.out.len() >= LIMIT {
            return;
        }
        let Some(e) = self.get(v) else { return };
        let (kind, args) = (e.kind.clone(), e.args.clone());
        let arg = |i: usize| args.get(i).cloned().unwrap_or(Value::Empty);
        match kind.as_str() {
            "IFCFACETEDBREP" | "IFCFACETEDBREPWITHVOIDS" => self.item(&arg(0), m, depth + 1),
            "IFCSHELLBASEDSURFACEMODEL" | "IFCFACEBASEDSURFACEMODEL" => {
                for shell in arg(0).list() {
                    self.item(shell, m, depth + 1);
                }
            }
            "IFCCLOSEDSHELL" | "IFCOPENSHELL" | "IFCCONNECTEDFACESET" => {
                for face in arg(0).list() {
                    // 첫 번째 경계만 면으로 쓴다.
                    let Some(bounds) = self.get(face).map(|f| Self::arg(f, 0).list().to_vec()) else { continue };
                    let outer =
                        bounds.iter().find(|b| self.get(b).is_some_and(|b| b.kind == "IFCFACEOUTERBOUND")).or_else(|| bounds.first());
                    let Some(points) = outer.and_then(|b| self.get(b)).map(|b| {
                        let mut points = self.loop_points(Self::arg(b, 0));
                        if matches!(Self::arg(b, 1), Value::Enum(f) if f == "F") {
                            points.reverse();
                        }
                        points
                    }) else {
                        continue;
                    };
                    self.polygon(&points, m);
                }
            }
            "IFCTRIANGULATEDFACESET" | "IFCPOLYGONALFACESET" => {
                let Some(list) = self.get(&arg(0)) else { return };
                let points: Vec<DVec3> = Self::arg(list, 0)
                    .list()
                    .iter()
                    .map(|p| {
                        let c = p.list();
                        let at = |i: usize| c.get(i).map_or(0.0, Value::number);
                        DVec3::new(at(0), at(1), at(2))
                    })
                    .collect();
                let face = |indices: &Value| -> Vec<DVec3> {
                    indices.list().iter().filter_map(|i| points.get((i.number() as usize).checked_sub(1)?).copied()).collect()
                };
                if kind == "IFCTRIANGULATEDFACESET" {
                    for t in arg(3).list() {
                        self.polygon(&face(t), m);
                    }
                } else {
                    for f in arg(2).list() {
                        let Some(indices) = self.get(f).map(|f| Self::arg(f, 0).clone()) else { continue };
                        self.polygon(&face(&indices), m);
                    }
                }
            }
            "IFCEXTRUDEDAREASOLID" => {
                let base = self.profile(&arg(0));
                if base.len() < 3 {
                    return;
                }
                let m = m * self.axis(&arg(1));
                let rise = self.direction(&arg(2), DVec3::Z) * arg(3).number();
                let top: Vec<DVec3> = base.iter().map(|p| *p + rise).collect();
                self.polygon(&base, m);
                self.polygon(&top, m);
                for i in 0..base.len() {
                    let j = (i + 1) % base.len();
                    self.polygon(&[base[i], base[j], top[j], top[i]], m);
                }
            }
            "IFCBOOLEANCLIPPINGRESULT" | "IFCBOOLEANRESULT" => self.item(&arg(1), m, depth + 1),
            "IFCMAPPEDITEM" => {
                let Some(source) = self.get(&arg(0)) else { return };
                let (origin, shape) = (self.axis(Self::arg(source, 0)), Self::arg(source, 1).clone());
                let target = self.get(&arg(1)).map_or(DMat4::IDENTITY, |t| {
                    let at = self.point(Self::arg(t, 2)).unwrap_or(DVec3::ZERO);
                    let x = self.direction(Self::arg(t, 0), DVec3::X);
                    let y = self.direction(Self::arg(t, 1), DVec3::Y);
                    let z = self.direction(Self::arg(t, 4), x.cross(y));
                    let s = match Self::arg(t, 3) {
                        Value::Number(s) => *s,
                        _ => 1.0,
                    };
                    DMat4::from_cols((x * s).extend(0.0), (y * s).extend(0.0), (z * s).extend(0.0), DVec4::from((at, 1.0)))
                });
                let Some(items) = self.get(&shape).map(|r| Self::arg(r, 3).list().to_vec()) else { return };
                for i in &items {
                    self.item(i, m * target * origin, depth + 1);
                }
            }
            _ => {}
        }
    }

    /// 파일의 길이 단위를 mm로 바꾸는 배율
    fn scale(&self) -> f64 {
        let length = |e: &Entity| e.args.iter().any(|a| matches!(a, Value::Enum(u) if u == "LENGTHUNIT"));
        for e in self.entities.values().filter(|e| e.kind == "IFCUNITASSIGNMENT") {
            for unit in Self::arg(e, 0).list().iter().filter_map(|u| self.get(u)).filter(|u| length(u)) {
                if unit.kind == "IFCSIUNIT" {
                    return match Self::arg(unit, 2) {
                        Value::Enum(p) if p == "MILLI" => 1.0,
                        Value::Enum(p) if p == "CENTI" => 10.0,
                        _ => 1000.0,
                    };
                }
                // 피트·인치 같은 환산 단위
                if let Some(Value::Text(name)) = unit.args.get(2) {
                    if name.eq_ignore_ascii_case("foot") {
                        return 304.8;
                    }
                    if name.eq_ignore_ascii_case("inch") {
                        return 25.4;
                    }
                }
            }
        }
        1000.0
    }
}

/// 형상 표현을 가진 객체: (번호, 배치, 형상)
fn products(model: &Model) -> Vec<(u64, Value, Value)> {
    let mut products: Vec<(u64, Value, Value)> = model
        .entities
        .iter()
        .filter(|(_, e)| e.kind != "IFCOPENINGELEMENT" && e.kind != "IFCSPACE")
        .filter_map(|(id, e)| {
            let (place, shape) = (e.args.get(5)?, e.args.get(6)?);
            (model.get(shape)?.kind == "IFCPRODUCTDEFINITIONSHAPE").then(|| (*id, place.clone(), shape.clone()))
        })
        .collect();
    products.sort_by_key(|p| p.0);
    products
}

fn body(model: &mut Model, place: &Value, shape: &Value) {
    let m = model.placement(place, 0);
    let Some(representations) = model.get(shape).map(|s| Model::arg(s, 2).list().to_vec()) else { return };
    for r in &representations {
        let Some(r) = model.get(r) else { continue };
        // 축선, 외곽 상자 표현은 건너뛴다.
        if matches!(Model::arg(r, 1), Value::Text(n) if n != "Body" && n != "Facetation") {
            continue;
        }
        for item in Model::arg(r, 3).list().to_vec() {
            model.item(&item, m, 0);
        }
    }
}

fn open(text: &str) -> Result<Model, String> {
    if !text.trim_start().starts_with("ISO-10303-21") {
        return Err(tr("Not an IFC file", "IFC 파일이 아닙니다").into());
    }
    Ok(Model { entities: entities(text), out: vec![] })
}

/// 모든 객체의 형상을 mm 단위 삼각형으로 읽는다.
#[cfg(test)]
pub fn parse(text: &str) -> Result<Vec<[DVec3; 3]>, String> {
    let mut model = open(text)?;
    for (_, place, shape) in products(&model) {
        body(&mut model, &place, &shape);
    }
    if model.out.is_empty() {
        return Err(tr("No supported geometry in the file", "읽을 수 있는 형상이 없습니다").into());
    }
    let scale = model.scale();
    Ok(model.out.into_iter().map(|t| t.map(|p| p * scale)).collect())
}

/// 비교에 쓰는 객체 하나
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Object {
    /// 원본 파일에서의 객체 번호
    pub id: u64,
    pub guid: String,
    pub class: String,
    pub name: String,
    pub type_name: String,
    pub properties: std::collections::BTreeMap<String, String>,
    pub mesh: Vec<[DVec3; 3]>,
}

/// \X2\....\X0\ 로 적은 유니코드를 되돌린다.
fn decode(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("\\X2\\") {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 4..];
        let end = tail.find("\\X0\\").unwrap_or(tail.len());
        let units: Vec<u16> =
            tail.as_bytes()[..end].chunks(4).filter_map(|c| u16::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect();
        out.push_str(&String::from_utf16_lossy(&units));
        rest = tail.get(end + 4..).unwrap_or_default();
    }
    out.push_str(rest);
    out.replace("\\\\", "\\")
}

fn shown(v: &Value) -> String {
    match v {
        Value::Text(t) => decode(t),
        Value::Number(n) => format!("{}", (n * 1000.0).round() / 1000.0),
        Value::Enum(e) => e.clone(),
        Value::List(l) => l.iter().map(shown).collect::<Vec<_>>().join(", "),
        _ => String::new(),
    }
}

/// IFCPROJECT의 GlobalId
pub fn model_id(text: &str) -> String {
    entities(text).values().find(|e| e.kind == "IFCPROJECT").map(|e| shown(Model::arg(e, 0))).unwrap_or_default()
}

/// 객체별 GlobalId, 분류, 유형, 속성, 형상(mm)
pub fn parse_objects(text: &str) -> Result<Vec<Object>, String> {
    let mut model = open(text)?;
    let scale = model.scale();
    // 객체 번호 -> 속성, 유형 이름
    let mut properties: HashMap<u64, Vec<(String, String)>> = HashMap::new();
    let mut types: HashMap<u64, String> = HashMap::new();
    let references = |v: &Value| v.list().iter().filter_map(|r| if let Value::Ref(id) = r { Some(*id) } else { None }).collect::<Vec<_>>();
    let mut relations: Vec<(&u64, &Entity)> = model.entities.iter().filter(|(_, e)| e.kind.starts_with("IFCREL")).collect();
    relations.sort_by_key(|r| *r.0);
    for (_, e) in relations {
        match e.kind.as_str() {
            "IFCRELDEFINESBYPROPERTIES" => {
                let Some(set) = model.get(Model::arg(e, 5)).filter(|s| s.kind == "IFCPROPERTYSET") else { continue };
                let set_name = shown(Model::arg(set, 2));
                let values: Vec<(String, String)> = Model::arg(set, 4)
                    .list()
                    .iter()
                    .filter_map(|p| model.get(p))
                    .filter(|p| p.kind == "IFCPROPERTYSINGLEVALUE")
                    .map(|p| (format!("{set_name}.{}", shown(Model::arg(p, 0))), shown(Model::arg(p, 2))))
                    .collect();
                for id in references(Model::arg(e, 4)) {
                    properties.entry(id).or_default().extend(values.clone());
                }
            }
            "IFCRELDEFINESBYTYPE" => {
                let name = model.get(Model::arg(e, 5)).map(|t| shown(Model::arg(t, 2))).unwrap_or_default();
                for id in references(Model::arg(e, 4)) {
                    types.insert(id, name.clone());
                }
            }
            "IFCRELCONTAINEDINSPATIALSTRUCTURE" => {
                let name = model.get(Model::arg(e, 5)).map(|t| shown(Model::arg(t, 2))).unwrap_or_default();
                for id in references(Model::arg(e, 4)) {
                    properties.entry(id).or_default().push(("Level".into(), name.clone()));
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for (id, place, shape) in products(&model) {
        body(&mut model, &place, &shape);
        let mesh = std::mem::take(&mut model.out).into_iter().map(|t| t.map(|p| p * scale)).collect();
        let Some(e) = model.entities.get(&id) else { continue };
        let name = shown(Model::arg(e, 2));
        let object_type = shown(Model::arg(e, 4));
        let type_name = match types.get(&id) {
            Some(t) if !t.is_empty() => t.clone(),
            // "패밀리 : 유형" 이름이면 패밀리까지 유형으로 본다.
            _ if !object_type.is_empty() && name.ends_with(&format!(": {object_type}")) => name.clone(),
            _ => object_type,
        };
        out.push(Object {
            id,
            guid: shown(Model::arg(e, 0)),
            class: e.kind.clone(),
            name,
            type_name,
            properties: properties.remove(&id).unwrap_or_default().into_iter().collect(),
            mesh,
        });
    }
    if out.is_empty() {
        return Err(tr("No supported objects in the file", "읽을 수 있는 객체가 없습니다").into());
    }
    Ok(out)
}

/// 각진 모서리와 열린 모서리
pub fn feature_edges(mesh: &[[DVec3; 3]]) -> Vec<[DVec3; 2]> {
    let key = |p: DVec3| [p.x.round() as i64, p.y.round() as i64, p.z.round() as i64];
    let mut edges: HashMap<([i64; 3], [i64; 3]), ([DVec3; 2], DVec3, u32, bool)> = HashMap::new();
    let mut order = Vec::new();
    for t in mesh {
        let normal = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
        for i in 0..3 {
            let (a, b) = (t[i], t[(i + 1) % 3]);
            let (ka, kb) = (key(a), key(b));
            let k = if ka < kb { (ka, kb) } else { (kb, ka) };
            let e = edges.entry(k).or_insert_with(|| {
                order.push(k);
                ([a, b], normal, 0, false)
            });
            e.2 += 1;
            if e.1.dot(normal).abs() < 0.99 {
                e.3 = true;
            }
        }
    }
    order.iter().filter_map(|k| edges.get(k)).filter(|e| e.2 == 1 || e.3).map(|e| e.0).collect()
}

/// 평면에 그릴 선: 모서리를 위에서 내려다본 것
pub fn plan_lines(mesh: &[[DVec3; 3]]) -> Vec<[DVec2; 2]> {
    let mut seen = std::collections::HashSet::new();
    feature_edges(mesh)
        .into_iter()
        .filter_map(|[a, b]| {
            let (a, b) = (a.truncate(), b.truncate());
            let key = |p: DVec2| [p.x.round() as i64, p.y.round() as i64];
            let (ka, kb) = (key(a), key(b));
            (ka != kb && seen.insert(if ka < kb { (ka, kb) } else { (kb, ka) })).then_some([a, b])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Kind, LocationLine, Project, WallTop};

    #[test]
    fn reads_back_an_exported_wall() {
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
                top: WallTop::Unconnected(2800.0),
                bulge: 0.0,
            },
        );
        let mesh = parse(&crate::ifc::export(&p)).unwrap();
        assert_eq!(mesh.len(), 12);
        assert!((mesh.iter().flatten().map(|p| p.z).fold(f64::MIN, f64::max) - 2800.0).abs() < 1e-3);
        assert_eq!(feature_edges(&mesh).len(), 12);
        assert_eq!(plan_lines(&mesh).len(), 4);
    }

    #[test]
    fn reads_an_extrusion_in_metres() {
        let text = "ISO-10303-21;\nDATA;\n#1=IFCSIUNIT(*,.LENGTHUNIT.,$,.METRE.);\n#2=IFCUNITASSIGNMENT((#1));\n#3=IFCCARTESIANPOINT((1.,0.,0.));\n#4=IFCAXIS2PLACEMENT3D(#3,$,$);\n#5=IFCLOCALPLACEMENT($,#4);\n#6=IFCRECTANGLEPROFILEDEF(.AREA.,$,$,2.,1.);\n#7=IFCDIRECTION((0.,0.,1.));\n#8=IFCEXTRUDEDAREASOLID(#6,$,#7,3.);\n#9=IFCSHAPEREPRESENTATION($,'Body','SweptSolid',(#8));\n#10=IFCPRODUCTDEFINITIONSHAPE($,$,(#9));\n#11=IFCWALL('a',$,'W',$,$,#5,#10,$,$);\nENDSEC;\n";
        let mesh = parse(text).unwrap();
        assert_eq!(mesh.len(), 12);
        let hi = mesh.iter().flatten().fold(DVec3::splat(f64::MIN), |a, p| a.max(*p));
        assert!(hi.distance(DVec3::new(2000.0, 500.0, 3000.0)) < 1e-6);
        assert!(parse("hello").is_err());
    }
}
