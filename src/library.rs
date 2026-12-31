//! 패밀리 라이브러리: 폴더 검색, 버전 보관, 유형 카탈로그, 로드 상태 확인, 언로드와 교체.

use crate::family::{Family, TypeDef};
use crate::i18n::{tr, trf};
use crate::model::Project;
use std::path::{Path, PathBuf};

pub struct Entry {
    pub path: PathBuf,
    /// 읽지 못한 파일은 사유를 남긴다.
    pub family: Result<Family, String>,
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
                out.push(Entry { path, family });
            }
        }
    }
    let mut out = Vec::new();
    visit(folder, 0, &mut out);
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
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
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(&prefix)))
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
            *self = next;
            return Ok(0);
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

impl Family {
    /// 유형 카탈로그로 여러 유형을 한 번에 만든다. 같은 이름은 갱신한다. 실패하면 아무것도 바꾸지 않는다.
    /// 머리글: `,Width##length##millimeters,...` 또는 `name,Width,...`
    pub fn apply_type_catalog(&mut self, text: &str) -> Result<usize, String> {
        let mut lines = text.trim_start_matches('\u{feff}').lines().filter(|l| !l.trim().is_empty());
        let header = split(lines.next().ok_or_else(|| tr("The catalog is empty", "카탈로그가 비어 있습니다").to_string())?);
        let mut columns = Vec::new();
        for cell in header.iter().skip(1) {
            let mut parts = cell.split("##");
            let name = parts.next().unwrap_or_default().trim();
            let unit = parts.nth(1).unwrap_or_default().to_ascii_lowercase();
            let param = self.params.iter().find(|p| p.name == name).cloned();
            let param = param.ok_or_else(|| trf!("Parameter '{name}' not found", "파라미터 '{name}' 없음"))?;
            if !param.formula.trim().is_empty() {
                return Err(trf!("'{name}' has a formula", "'{name}'은 수식 파라미터입니다"));
            }
            let factor = match unit.as_str() {
                "meters" => 1000.0,
                "centimeters" => 10.0,
                "inches" => 25.4,
                "feet" => 304.8,
                _ => param.kind.scale(),
            };
            columns.push((param, factor));
        }
        let mut next = self.clone();
        let mut count = 0;
        for (number, line) in lines.enumerate() {
            let cells = split(line);
            let row = number + 2;
            if cells.len() != columns.len() + 1 || cells[0].is_empty() || count >= 500 {
                return Err(trf!("Catalog line {row} is invalid", "카탈로그 {row}번째 줄 오류"));
            }
            let index = match next.types.iter().position(|t| t.name == cells[0]) {
                Some(i) => i,
                None => {
                    let base = self.types.first().cloned().unwrap_or_default();
                    next.types.push(TypeDef { id: 0, name: cells[0].clone(), ..base });
                    next.types.len() - 1
                }
            };
            for ((param, factor), cell) in columns.iter().zip(cells.iter().skip(1)) {
                let t = &mut next.types[index];
                if param.kind.is_text() {
                    t.texts.retain(|v| v.0 != param.name);
                    t.texts.push((param.name.clone(), cell.clone()));
                } else {
                    let value = cell.parse::<f64>().ok().filter(|v| v.is_finite());
                    let value = value.ok_or_else(|| trf!("Catalog line {row} is invalid", "카탈로그 {row}번째 줄 오류"))?;
                    t.values.retain(|v| v.0 != param.name);
                    t.values.push((param.name.clone(), param.kind.normalize(value * factor)));
                }
            }
            count += 1;
        }
        next.ensure_type_ids();
        next.validate()?;
        *self = next;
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
    use crate::family::{FamilyCategory, Param, ParamKind};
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
}
