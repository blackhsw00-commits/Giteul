//! 패밀리 라이브러리: 폴더 검색, 버전 보관, 유형 카탈로그, 로드 상태 확인, 언로드와 교체.

use crate::family::{Family, Param, ParamKind, TypeDef};
use crate::i18n::{tr, trf};
use crate::model::Project;
use std::path::{Path, PathBuf};

pub struct Entry {
    pub path: PathBuf,
    /// 읽지 못한 파일은 사유를 남긴다.
    pub family: Result<Family, String>,
    /// 이름이나 식별자가 겹치는 다른 항목의 번호
    pub duplicate: Option<usize>,
}

/// 폴더와 하위 폴더의 패밀리 파일. 이전 버전 보관 폴더는 건너뛴다.
pub fn scan(folder: &Path) -> Vec<Entry> {
    fn visit(folder: &Path, depth: usize, out: &mut Vec<Entry>) {
        let Ok(list) = std::fs::read_dir(folder) else { return };
        for item in list.flatten() {
            let path = item.path();
            if out.len() >= 2000 {
                return;
            }
            if path.is_dir() {
                if depth < 3 && path.file_name().is_some_and(|n| n != ".history") {
                    visit(&path, depth + 1, out);
                }
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gfa")) {
                let family = Family::load(&path);
                out.push(Entry { path, family, duplicate: None });
            }
        }
    }
    let mut out = Vec::new();
    visit(folder, 0, &mut out);
    out.sort_by(|a, b| a.path.cmp(&b.path));
    mark_duplicates(&mut out);
    out
}

/// 같은 식별자나 이름을 가진 파일은 어느 것을 쓸지 알 수 없으므로 서로의 경로를 알린다.
fn mark_duplicates(entries: &mut [Entry]) {
    let keys: Vec<Option<(String, String)>> =
        entries.iter().map(|e| e.family.as_ref().ok().map(|f| (f.uid.clone(), f.name.clone()))).collect();
    for i in 0..entries.len() {
        let Some((uid, name)) = &keys[i] else { continue };
        entries[i].duplicate = keys
            .iter()
            .enumerate()
            .find(|(j, k)| *j != i && k.as_ref().is_some_and(|(u, n)| n == name || (!uid.is_empty() && u == uid)))
            .map(|(j, _)| j);
    }
}

fn safe_name(name: &str) -> String {
    let cleaned: String = name.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' }).collect();
    if cleaned.trim().is_empty() { "family".into() } else { cleaned.trim().to_string() }
}

/// 라이브러리에 저장한다. 내용이 다른 파일이 있으면 .history에 보관한다.
pub fn store(folder: &Path, family: &Family) -> Result<PathBuf, String> {
    let path = folder.join(format!("{}.gfa", safe_name(&family.name)));
    let mut next = family.clone();
    next.ensure_uid();
    if path.exists() {
        let old = Family::load(&path)?;
        // 파일 이름으로 쓸 수 없는 글자 때문에 이름이 다른 패밀리가 같은 파일을 가리킬 수 있다.
        if old.name != next.name && (old.uid.is_empty() || old.uid != next.uid) {
            return Err(trf!(
                "'{}' already uses the file of '{}'. Rename the family",
                "'{}' 파일을 다른 패밀리 '{}'가 쓰고 있습니다. 패밀리 이름을 바꾸십시오",
                path.display(),
                old.name
            ));
        }
        next.revision = old.revision;
        if old == next {
            return Ok(path);
        }
        let history = folder.join(".history");
        std::fs::create_dir_all(&history).map_err(|e| e.to_string())?;
        let stem = safe_name(&family.name);
        let free = (0..)
            .map(|n| {
                history.join(if n == 0 { format!("{stem}-r{}.gfa", old.revision) } else { format!("{stem}-r{}-{n}.gfa", old.revision) })
            })
            .find(|p| !p.exists())
            .ok_or_else(|| tr("Cannot keep the old version", "이전 버전을 보관할 수 없습니다").to_string())?;
        std::fs::copy(&path, free).map_err(|e| e.to_string())?;
        next.revision = old.revision.max(family.revision) + 1;
    }
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    next.save(&path)?;
    Ok(path)
}

/// 보관한 이전 버전
pub fn history(folder: &Path, name: &str) -> Vec<PathBuf> {
    let prefix = format!("{}-r", safe_name(name));
    let mut out: Vec<PathBuf> = std::fs::read_dir(folder.join(".history"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        // "Chair"의 이력에 "Chair-right"가 섞이지 않도록 접두어 뒤는 개정 번호여야 한다.
        .filter(|p| {
            let rest = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix(&prefix));
            rest.and_then(|r| r.strip_suffix(".gfa")).is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit() || c == '-'))
        })
        .collect();
    out.sort();
    out
}

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    NotLoaded,
    Same,
    /// 같은 이름이 있고 내용이 다르다 (개정 번호: 프로젝트의 것)
    Differs(u64),
    /// 같은 식별자가 다른 이름으로 들어 있다.
    OtherName(String),
}

pub fn status(p: &Project, family: &Family) -> Status {
    if let Some(loaded) = p.families.iter().find(|f| f.family.name == family.name) {
        let mut a = loaded.family.clone();
        let mut b = family.clone();
        a.ensure_type_ids();
        b.ensure_type_ids();
        return if a == b { Status::Same } else { Status::Differs(loaded.family.revision) };
    }
    match p.families.iter().find(|f| !family.uid.is_empty() && f.family.uid == family.uid) {
        Some(f) => Status::OtherName(f.family.name.clone()),
        None => Status::NotLoaded,
    }
}

/// 프로젝트에 로드한 패밀리와 라이브러리 원본의 차이
pub fn differences(loaded: &Family, source: &Family) -> Vec<String> {
    fn named<T: PartialEq>(out: &mut Vec<String>, what: &str, a: &[T], b: &[T], name: impl Fn(&T) -> String) {
        for x in a {
            match b.iter().find(|y| name(y) == name(x)) {
                None => out.push(trf!("{what} '{}': only in project", "{what} '{}': 프로젝트에만 있음", name(x))),
                Some(y) if y != x => out.push(trf!("{what} '{}': changed", "{what} '{}': 변경", name(x))),
                Some(_) => {}
            }
        }
        for y in b.iter().filter(|y| !a.iter().any(|x| name(x) == name(y))) {
            out.push(trf!("{what} '{}': only in library", "{what} '{}': 라이브러리에만 있음", name(y)));
        }
    }
    let (mut a, mut b) = (loaded.clone(), source.clone());
    a.ensure_type_ids();
    b.ensure_type_ids();
    let mut out = Vec::new();
    if a.revision != b.revision {
        out.push(trf!("Revision: project r{}, library r{}", "개정: 프로젝트 r{}, 라이브러리 r{}", a.revision, b.revision));
    }
    if a.category != b.category {
        out.push(trf!("Category: {} → {}", "분류: {} → {}", a.category.label(), b.category.label()));
    }
    if a.host != b.host {
        out.push(trf!("Hosting: {} → {}", "호스트: {} → {}", a.host.label(), b.host.label()));
    }
    named(&mut out, tr("Parameter", "파라미터"), &a.params, &b.params, |p| p.name.clone());
    named(&mut out, tr("Type", "유형"), &a.types, &b.types, |t| t.name.clone());
    named(&mut out, tr("Solid", "솔리드"), &a.solids, &b.solids, |x| x.name.clone());
    named(&mut out, tr("Reference plane", "참조 평면"), &a.planes, &b.planes, |x| x.name.clone());
    named(&mut out, tr("Nested component", "중첩 구성요소"), &a.nested, &b.nested, |x| x.name.clone());
    named(&mut out, tr("Nested family", "중첩 패밀리"), &a.children, &b.children, |x| x.name.clone());
    if a.equal_spacing != b.equal_spacing {
        out.push(tr("Equal spacing changed", "등간격 구속 변경").into());
    }
    if a.host_align != b.host_align {
        out.push(tr("Host alignment changed", "호스트 면 자세 변경").into());
    }
    if out.is_empty() && a != b {
        out.push(tr("Other settings differ", "기타 설정이 다릅니다").into());
    }
    out
}

impl Project {
    /// 패밀리의 유형을 쓰는 객체 수
    pub fn family_users(&self, family: u64) -> usize {
        self.elements.iter().filter(|e| self.ty(e.type_id).is_some_and(|t| t.source == family)).count()
    }

    /// 쓰는 객체가 없는 패밀리를 프로젝트에서 뺀다.
    pub fn unload_family(&mut self, family: u64) -> Result<(), String> {
        let used = self.family_users(family);
        if used > 0 {
            return Err(trf!("{used} elements use this family", "객체 {used}개가 이 패밀리를 사용합니다"));
        }
        self.types.retain(|t| t.source != family);
        self.families.retain(|f| f.id != family);
        Ok(())
    }

    /// 객체가 쓰는 패밀리를 다른 패밀리로 바꾼다. 유형은 이름이 같은 것, 없으면 첫 유형.
    pub fn replace_family(&mut self, old: u64, family: &Family) -> Result<usize, String> {
        let mut next = self.clone();
        let first = next.load_family(family)?;
        let new = next.ty(first).map(|t| (t.source, t.category));
        let Some((source, category)) = new.filter(|n| n.0 != old) else {
            // 같은 이름은 제자리에서 갱신된다. 갱신된 객체 수를 알린다.
            *self = next;
            return Ok(self.family_users(old));
        };
        if next.types.iter().any(|t| t.source == old && t.category != category) {
            return Err(tr("Doors, windows and components cannot replace each other", "문·창·구성요소는 서로 바꿀 수 없습니다").into());
        }
        let map: Vec<(u64, u64)> = next
            .types
            .iter()
            .filter(|t| t.source == old)
            .map(|t| (t.id, next.types.iter().find(|n| n.source == source && n.name == t.name).map_or(first, |n| n.id)))
            .collect();
        let definition = |list: &[crate::model::LoadedFamily], id: u64| list.iter().find(|f| f.id == id).map(|f| f.family.clone());
        let (before, after) = (definition(&next.families, old), definition(&next.families, source));
        let mut changed = 0;
        for i in 0..next.elements.len() {
            if let Some(&(_, to)) = map.iter().find(|m| m.0 == next.elements[i].type_id) {
                let id = next.elements[i].id;
                next.elements[i].type_id = to;
                next.instance_values.remove(&id);
                if let (Some(values), Some(a), Some(b)) = (next.nested_values.remove(&id), &before, &after) {
                    let moved = a.remap_parts(b, &values);
                    if !moved.is_empty() {
                        next.nested_values.insert(id, moved);
                    }
                }
                changed += 1;
            }
        }
        next.unload_family(old)?;
        next.sync_hosts();
        *self = next;
        Ok(changed)
    }
}

/// CSV 한 줄. 큰따옴표로 감싼 칸의 쉼표와 따옴표를 처리한다.
fn split(line: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                out.last_mut().unwrap().push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(String::new()),
            c => out.last_mut().unwrap().push(c),
        }
    }
    out.into_iter().map(|s| s.trim().to_string()).collect()
}

fn quote(text: &str) -> String {
    if text.contains([',', '"', '\n']) { format!("\"{}\"", text.replace('"', "\"\"")) } else { text.to_string() }
}

/// 카탈로그 값에 곱해 저장 단위(mm, mm², mm³, 도)로 바꾸는 배율. 종류에 맞지 않는 단위면 None.
fn unit_factor(kind: ParamKind, unit: &str) -> Option<f64> {
    if unit.is_empty() {
        return Some(kind.scale());
    }
    Some(match (kind, unit) {
        (ParamKind::Length, "millimeters" | "mm") => 1.0,
        (ParamKind::Length, "centimeters" | "cm") => 10.0,
        (ParamKind::Length, "meters" | "m") => 1000.0,
        (ParamKind::Length, "inches" | "in") => 25.4,
        (ParamKind::Length, "feet" | "ft") => 304.8,
        (ParamKind::Area, "square_millimeters") => 1.0,
        (ParamKind::Area, "square_centimeters") => 100.0,
        (ParamKind::Area, "square_meters" | "m2") => 1e6,
        (ParamKind::Area, "square_inches") => 645.16,
        (ParamKind::Area, "square_feet") => 92_903.04,
        (ParamKind::Volume, "cubic_millimeters") => 1.0,
        (ParamKind::Volume, "cubic_centimeters") => 1000.0,
        (ParamKind::Volume, "liters") => 1e6,
        (ParamKind::Volume, "cubic_meters" | "m3") => 1e9,
        (ParamKind::Volume, "cubic_inches") => 16_387.064,
        (ParamKind::Volume, "cubic_feet") => 28_316_846.592,
        (ParamKind::Angle, "degrees" | "deg") => 1.0,
        (ParamKind::Angle, "radians" | "rad") => 180.0 / std::f64::consts::PI,
        (ParamKind::Number | ParamKind::Integer | ParamKind::Boolean | ParamKind::Material, "general" | "other") => 1.0,
        (ParamKind::Text | ParamKind::Url, "general" | "other") => 1.0,
        _ => return None,
    })
}

/// 가져오기 전에 보여 주는 카탈로그 결과
pub struct CatalogPreview {
    pub added: Vec<String>,
    pub updated: Vec<String>,
    /// 카탈로그에 없어 기존 값을 쓰는 매개변수
    pub missing: Vec<String>,
    pub family: Family,
}

impl Family {
    /// 유형 카탈로그를 읽어 결과를 만든다. 패밀리는 바꾸지 않는다. 오류는 줄과 열을 모두 알린다.
    /// 머리글: `,Width##length##millimeters,...` 또는 `name,Width,...`
    pub fn read_type_catalog(&self, text: &str) -> Result<CatalogPreview, String> {
        let mut lines =
            text.trim_start_matches('\u{feff}').lines().enumerate().map(|(i, l)| (i + 1, l)).filter(|(_, l)| !l.trim().is_empty());
        let header = split(lines.next().ok_or_else(|| tr("The catalog is empty", "카탈로그가 비어 있습니다").to_string())?.1);
        let mut errors: Vec<String> = Vec::new();
        let mut columns: Vec<Option<(Param, f64)>> = Vec::new();
        for (index, cell) in header.iter().enumerate().skip(1) {
            let mut parts = cell.split("##");
            let name = parts.next().unwrap_or_default().trim();
            let unit = parts.nth(1).unwrap_or_default().trim().to_ascii_lowercase();
            let column = index + 1;
            let at = |reason: String| trf!("Column {column} '{name}': {reason}", "{column}열 '{name}': {reason}");
            let Some(param) = self.params.iter().find(|p| p.name == name) else {
                errors.push(at(tr("parameter not found", "파라미터 없음").into()));
                columns.push(None);
                continue;
            };
            if header.iter().skip(1).filter(|h| h.split("##").next().unwrap_or_default().trim() == name).count() > 1 {
                errors.push(at(tr("duplicate column", "열 중복").into()));
            }
            if !param.formula.trim().is_empty() {
                errors.push(at(tr("has a formula", "수식 파라미터").into()));
            }
            match unit_factor(param.kind, &unit) {
                Some(factor) => columns.push(Some((param.clone(), factor))),
                None => {
                    errors.push(at(trf!("unit '{unit}' does not fit {}", "단위 '{unit}'은(는) {}에 쓸 수 없음", param.kind.label())));
                    columns.push(None);
                }
            }
        }
        let mut next = self.clone();
        let (mut added, mut updated) = (Vec::new(), Vec::new());
        let mut seen: Vec<(String, usize)> = Vec::new();
        for (row, line) in lines {
            let cells = split(line);
            if cells.len() != header.len() {
                let (found, wanted) = (cells.len(), header.len());
                errors.push(trf!("Line {row}: {found} cells, expected {wanted}", "{row}번째 줄: 칸 {found}개, 필요 {wanted}개"));
                continue;
            }
            let name = cells[0].clone();
            if name.is_empty() {
                errors.push(trf!("Line {row}: empty type name", "{row}번째 줄: 유형 이름 없음"));
                continue;
            }
            if let Some((_, first)) = seen.iter().find(|s| s.0 == name) {
                errors.push(trf!(
                    "Line {row}: type '{name}' repeats line {first}",
                    "{row}번째 줄: 유형 '{name}'이(가) {first}번째 줄과 중복"
                ));
                continue;
            }
            if seen.len() >= 500 {
                errors.push(trf!("Line {row}: more than 500 types", "{row}번째 줄: 유형 500개 초과"));
                break;
            }
            seen.push((name.clone(), row));
            let index = match next.types.iter().position(|t| t.name == name) {
                Some(i) => {
                    updated.push(name);
                    i
                }
                None => {
                    let base = self.types.first().cloned().unwrap_or_default();
                    next.types.push(TypeDef { id: 0, name: name.clone(), ..base });
                    added.push(name);
                    next.types.len() - 1
                }
            };
            for (column, (cell, spec)) in cells.iter().skip(1).zip(&columns).enumerate() {
                let Some((param, factor)) = spec else { continue };
                let t = &mut next.types[index];
                if param.kind.is_text() {
                    t.texts.retain(|v| v.0 != param.name);
                    t.texts.push((param.name.clone(), cell.clone()));
                } else if let Some(value) = cell.parse::<f64>().ok().filter(|v| v.is_finite()) {
                    t.values.retain(|v| v.0 != param.name);
                    t.values.push((param.name.clone(), param.kind.normalize(value * factor)));
                } else {
                    let (column, name) = (column + 2, &param.name);
                    errors.push(trf!(
                        "Line {row}, column {column} '{name}': '{cell}' is not a number",
                        "{row}번째 줄 {column}열 '{name}': '{cell}'은(는) 숫자가 아님"
                    ));
                }
            }
        }
        if !errors.is_empty() {
            let more = errors.len().saturating_sub(20);
            errors.truncate(20);
            if more > 0 {
                errors.push(trf!("and {more} more", "외 {more}건"));
            }
            return Err(errors.join("\n"));
        }
        next.ensure_type_ids();
        next.validate()?;
        let missing = self
            .params
            .iter()
            .filter(|p| p.formula.trim().is_empty() && !columns.iter().flatten().any(|c| c.0.name == p.name))
            .map(|p| p.name.clone())
            .collect();
        Ok(CatalogPreview { added, updated, missing, family: next })
    }

    /// 유형 카탈로그로 여러 유형을 한 번에 만든다. 같은 이름은 갱신한다. 실패하면 아무것도 바꾸지 않는다.
    #[cfg(test)]
    pub fn apply_type_catalog(&mut self, text: &str) -> Result<usize, String> {
        let preview = self.read_type_catalog(text)?;
        let count = preview.added.len() + preview.updated.len();
        *self = preview.family;
        Ok(count)
    }

    /// 수식이 아닌 매개변수의 유형별 값을 CSV로 만든다.
    pub fn type_catalog(&self) -> String {
        let params: Vec<_> = self.params.iter().filter(|p| p.formula.trim().is_empty()).collect();
        let mut out = String::from("name");
        params.iter().for_each(|p| out += &format!(",{}", quote(&p.name)));
        out.push('\n');
        for t in &self.types {
            out += &quote(&t.name);
            for p in &params {
                let cell = if p.kind.is_text() {
                    self.text_of(Some(t), &p.name)
                } else {
                    let v = t.values.iter().find(|v| v.0 == p.name).map_or(p.value, |v| v.1);
                    format!("{}", v / p.kind.scale())
                };
                out += &format!(",{}", quote(&cell));
            }
            out.push('\n');
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::family::FamilyCategory;
    use crate::model::Kind;
    use glam::DVec2;

    fn family(name: &str) -> Family {
        let mut f = Family::template(FamilyCategory::Furniture);
        f.name = name.into();
        f.ensure_type_ids();
        f
    }

    #[test]
    fn catalog_creates_many_types_atomically() {
        let mut f = family("Desk");
        f.params.push(Param { name: "Code".into(), kind: ParamKind::Text, ..Default::default() });
        let n = f.apply_type_catalog(",Width##length##meters,Code##text##\nSmall,0.8,\"A, 1\"\nLarge,1.6,B\n").unwrap();
        assert_eq!(n, 2);
        let large = f.types.iter().find(|t| t.name == "Large").unwrap();
        assert_eq!(f.values(Some(large)).unwrap()["Width"], 1600.0);
        let before = f.clone();
        assert!(f.apply_type_catalog("name,Width\nOk,900\nBad,abc\n").is_err());
        assert!(f.apply_type_catalog("name,Nope\nA,1\n").is_err());
        assert_eq!(f, before);
        let mut again = before.clone();
        again.apply_type_catalog(&before.type_catalog()).unwrap();
        assert_eq!(again.types.len(), before.types.len());
        assert!(before.type_catalog().contains("\"A, 1\""));
    }

    #[test]
    fn folder_keeps_old_versions_and_reports_status() {
        let folder = std::env::temp_dir().join(format!("giteul-lib-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut f = family("Desk");
        let path = store(&folder, &f).unwrap();
        store(&folder, &f).unwrap();
        assert!(history(&folder, "Desk").is_empty());
        f.params[0].value += 100.0;
        f.types[0].values.clear();
        store(&folder, &f).unwrap();
        assert_eq!(history(&folder, "Desk").len(), 1);
        assert_eq!(Family::load(&path).unwrap().revision, 1);
        std::fs::write(folder.join("broken.gfa"), "{ not json").unwrap();
        let entries = scan(&folder);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries.iter().filter(|e| e.family.is_err()).count(), 1);
        let mut p = Project::new();
        let stored = Family::load(&path).unwrap();
        assert_eq!(status(&p, &stored), Status::NotLoaded);
        p.load_family(&stored).unwrap();
        assert_eq!(status(&p, &stored), Status::Same);
        p.load_family(&stored).unwrap();
        assert_eq!(p.families.len(), 1);
        let mut other = stored.clone();
        other.name = "Desk B".into();
        assert_eq!(status(&p, &other), Status::OtherName("Desk".into()));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn unload_and_replace_check_dependents() {
        let mut p = Project::new();
        let t = p.load_family(&family("Desk")).unwrap();
        let level = p.levels[0].id;
        let id = p.add(t, Kind::Component { level, offset: 0.0, position: DVec2::ZERO, angle: 0.0 });
        let old = p.ty(t).unwrap().source;
        assert!(p.unload_family(old).is_err());
        assert_eq!(p.replace_family(old, &family("Bench")).unwrap(), 1);
        assert_eq!(p.families.len(), 1);
        assert_eq!(p.ty(p.element(id).unwrap().type_id).unwrap().family, "Bench");
        let new = p.families[0].id;
        p.delete(&[id]);
        p.unload_family(new).unwrap();
        assert!(p.families.is_empty() && p.types.iter().all(|t| t.source == 0));
    }

    #[test]
    fn invalid_family_files_fail_without_changing_the_project() {
        let folder = std::env::temp_dir().join(format!("giteul-bad-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let good = folder.join("good.gfa");
        family("Good").save(&good).unwrap();
        let text = std::fs::read_to_string(&good).unwrap();
        let cases = [
            String::new(),
            "[]".into(),
            "{\"format\":\"giteul-family\"}".into(),
            text[..text.len() / 2].to_string(),
            text.replace("\"format_version\": 1", "\"format_version\": 99"),
        ];
        for (i, case) in cases.iter().enumerate() {
            let path = folder.join(format!("bad{i}.gfa"));
            std::fs::write(&path, case).unwrap();
            assert!(Family::load(&path).is_err(), "case {i}");
        }
        // 정의가 없는 중첩 참조는 로드를 거부한다.
        let mut broken = family("Broken");
        broken.nested.push(crate::nested::Nested { id: 1, child: "missing".into(), ..Default::default() });
        let mut p = Project::new();
        let before = p.clone();
        assert!(p.load_family(&broken).is_err());
        assert_eq!(p, before);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn large_nested_family_loads_and_the_part_limit_holds() {
        let mut child = family("Part");
        child.ensure_uid();
        let mut host = family("Rack");
        host.insert_child(child).unwrap();
        let base = host.nested[0].clone();
        let copy = |i: u64| crate::nested::Nested { id: base.id + i, name: format!("P{i}"), shared: i.is_multiple_of(2), ..base.clone() };
        host.nested.extend((1..300).map(copy));
        host.next_id += 300;
        let started = std::time::Instant::now();
        let mut p = Project::new();
        let t = p.load_family(&host).unwrap();
        let level = p.levels[0].id;
        for i in 0..5 {
            p.add(t, Kind::Component { level, offset: 0.0, position: DVec2::new(i as f64 * 3000.0, 0.0), angle: 0.0 });
        }
        assert!(p.prisms().len() >= 1500);
        println!("nested 300 parts x 5: {:?}", started.elapsed());
        host.nested.extend((300..=crate::nested::MAX_PARTS as u64).map(copy));
        assert!(host.validate_nested().is_err());
    }

    #[test]
    fn catalog_units_match_parameter_kinds_and_change_geometry() {
        let mut f = family("Unit");
        f.params.push(Param { name: "Area".into(), value: 1e6, kind: ParamKind::Area, ..Default::default() });
        f.params.push(Param { name: "Turn".into(), value: 0.0, kind: ParamKind::Angle, ..Default::default() });
        let preview = f
            .read_type_catalog(",Width##length##meters,Area##area##square_feet,Turn##angle##radians\nBig,2,10,3.141592653589793\n")
            .unwrap();
        assert_eq!(preview.added, vec!["Big".to_string()]);
        assert!(preview.missing.contains(&"Depth".to_string()) && preview.updated.is_empty());
        let t = preview.family.types.iter().find(|t| t.name == "Big").unwrap();
        let v = preview.family.values(Some(t)).unwrap();
        assert!((v["Width"] - 2000.0).abs() < 1e-9 && (v["Area"] - 929_030.4).abs() < 1e-6 && (v["Turn"] - 180.0).abs() < 1e-9);
        let block = preview.family.blocks(Some(t)).unwrap().remove(0);
        assert!((block.max[0] - block.min[0] - 2000.0).abs() < 1e-6);
    }

    #[test]
    fn catalog_errors_name_every_bad_row_and_column() {
        let f = family("Bad");
        let before = f.clone();
        let text = ",Width##length##liters,Depth,Nope\nA,1,x,3\nA,1,2,3\nB,1\n";
        let error = f.read_type_catalog(text).err().unwrap();
        for part in ["2", "Width", "liters", "Nope", "Depth", "'x'", "3", "4"] {
            assert!(error.contains(part), "{part}: {error}");
        }
        assert_eq!(error.lines().count(), 5, "{error}");
        assert_eq!(f, before);
    }

    #[test]
    fn differences_list_what_changed_between_project_and_library() {
        let a = family("Same");
        assert!(differences(&a, &a).is_empty());
        let mut b = a.clone();
        b.revision = 2;
        b.params[0].value += 1.0;
        b.params.push(Param { name: "Extra".into(), ..Default::default() });
        let text = differences(&a, &b).join("\n");
        assert!(text.contains("r2") && text.contains(&b.params[0].name) && text.contains("Extra"), "{text}");
    }

    /// 한계 크기의 시간 측정. `cargo test --release -- --nocapture limits` 로 값을 본다.
    #[test]
    fn limits_hold_at_the_boundary_with_repeats_reload_and_roundtrip() {
        use crate::nested::{MAX_PARTS, Nested};
        let mut child = family("Part");
        child.ensure_uid();
        let mut host = family("Rack");
        host.insert_child(child).unwrap();
        let base = host.nested[0].clone();
        let copy = |i: u64| Nested { id: base.id + i, name: format!("P{i}"), shared: i.is_multiple_of(2), ..base.clone() };
        host.nested.extend((1..MAX_PARTS as u64).map(copy));
        host.next_id += MAX_PARTS as u64 + 1;
        assert_eq!(host.part_count(), MAX_PARTS);
        host.validate().unwrap();
        let mut over = host.clone();
        over.nested.push(copy(MAX_PARTS as u64));
        assert!(over.validate().is_err());

        let mut time = std::time::Instant::now();
        let mut lap = |what: &str| {
            println!("{what}: {:?}", time.elapsed());
            time = std::time::Instant::now();
        };
        let mut p = Project::new();
        let t = p.load_family(&host).unwrap();
        lap("load 2000 parts");
        let level = p.levels[0].id;
        let ids: Vec<u64> = (0..3)
            .map(|i| p.add(t, Kind::Component { level, offset: 0.0, position: DVec2::new(i as f64 * 5000.0, 0.0), angle: 0.0 }))
            .collect();
        assert!(p.prisms().len() >= MAX_PARTS * 3);
        lap("prisms of 3 placements");
        // 공유 구성요소의 식별자는 객체·경로마다 달라야 한다.
        let mut guids = std::collections::BTreeSet::new();
        for &id in &ids {
            for part in p.parts(id) {
                assert!(guids.insert(crate::ifc::part_element_guid(id, &part.path)));
            }
        }
        assert_eq!(guids.len(), MAX_PARTS * 3);
        lap("6000 part identifiers");
        let text = serde_json::to_string(&p).unwrap();
        let saved: Project = serde_json::from_str(&text).unwrap();
        assert_eq!(saved, p);
        lap("project save and load");
        // 부모를 바꿔 다시 로드하면 하위 형상이 바로 갱신된다.
        let old = p.families[0].id;
        let top = |p: &Project| p.prisms().iter().map(|s| s.z1).fold(f64::MIN, f64::max);
        let before = top(&p);
        let mut taller = host.clone();
        taller.children = taller.children.iter().map(taller_child).collect();
        assert_eq!(p.replace_family(old, &taller).unwrap(), 3);
        // 같은 내용을 다시 로드해도 늘어나지 않는다.
        for _ in 0..3 {
            assert_eq!(p.replace_family(p.families[0].id, &taller).unwrap(), 3);
        }
        assert_eq!(p.families.len(), 1);
        assert!(top(&p) > before + 1.0);
        lap("reload 3 times");
    }

    fn taller_child(f: &Family) -> Family {
        let mut f = f.clone();
        f.types.iter_mut().for_each(|t| t.values.retain(|v| v.0 != "Height"));
        f.params.iter_mut().filter(|p| p.name == "Height").for_each(|p| p.value = 900.0);
        f
    }

    #[test]
    fn bad_files_are_rejected_and_unknown_fields_survive() {
        let folder = std::env::temp_dir().join(format!("giteul-unknown-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for (name, text) in [("a", ""), ("b", "{"), ("c", "[1,2]"), ("d", "{\"format\":\"other\"}")] {
            let path = folder.join(format!("{name}.gfa"));
            std::fs::write(&path, text).unwrap();
            assert!(Family::load(&path).is_err(), "{name}");
        }
        let mut json = serde_json::to_value(family("Future")).unwrap();
        json["future_field"] = serde_json::json!({ "keep": 7 });
        let path = folder.join("e.gfa");
        std::fs::write(&path, json.to_string()).unwrap();
        let loaded = Family::load(&path).unwrap();
        loaded.save(&path).unwrap();
        let again: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(again["future_field"]["keep"], 7);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_file_name_collision_does_not_overwrite_another_family() {
        let folder = std::env::temp_dir().join(format!("giteul-collide-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let first = family("A/B");
        let path = store(&folder, &first).unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(store(&folder, &family("A_B")).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn history_and_duplicates_are_kept_apart() {
        let folder = std::env::temp_dir().join(format!("giteul-history-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        for name in ["Chair", "Chair-right"] {
            let mut f = family(name);
            store(&folder, &f).unwrap();
            f.types[0].name = "Changed".into();
            store(&folder, &f).unwrap();
        }
        assert_eq!(history(&folder, "Chair").len(), 1);
        assert_eq!(history(&folder, "Chair-right").len(), 1);
        assert!(scan(&folder).iter().all(|e| e.duplicate.is_none()));
        std::fs::create_dir_all(folder.join("copy")).unwrap();
        std::fs::copy(folder.join("Chair.gfa"), folder.join("copy/Chair.gfa")).unwrap();
        std::fs::write(folder.join("broken.gfa"), "{").unwrap();
        let entries = scan(&folder);
        assert_eq!(entries.iter().filter(|e| e.duplicate.is_some()).count(), 2);
        assert_eq!(entries.iter().filter(|e| e.family.is_err()).count(), 1);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    #[ignore = "성능 측정용"]
    fn measure_many_types() {
        let f = family("Many");
        let width = f.params[0].name.clone();
        let text: String = (0..500).map(|i| format!("T{i},{}\n", 500 + i)).collect();
        let text = format!("name,{width}\n{text}");
        for _ in 0..5 {
            let started = std::time::Instant::now();
            f.read_type_catalog(&text).unwrap();
            let read = started.elapsed();
            let mut many = f.clone();
            many.apply_type_catalog(&text).unwrap();
            let started = std::time::Instant::now();
            Project::new().load_family(&many).unwrap();
            println!("catalog {read:?} load {:?}", started.elapsed());
        }
    }
}
