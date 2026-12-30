//! 이슈 첨부 파일의 이름·용량·형식 검증

use crate::trf;

/// 첨부 하나의 상한
pub const FILE_LIMIT: usize = 10 << 20;
/// 이슈 하나에 담는 첨부 전체의 상한 (.gtl 안에 저장된다)
pub const TOPIC_LIMIT: usize = 32 << 20;

/// 받는 형식. 실행 파일과 스크립트는 받지 않는다.
pub const ALLOWED: [&str; 18] =
    ["pdf", "png", "jpg", "jpeg", "txt", "md", "csv", "xlsx", "docx", "pptx", "ifc", "ifczip", "xml", "xsd", "json", "dxf", "dwg", "zip"];

/// 경로와 제어 문자를 뺀 파일 이름
pub fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = base.chars().filter(|c| !c.is_control() && !"<>:\"|?*".contains(*c)).collect();
    let clean = clean.trim().trim_matches('.').trim();
    if clean.is_empty() { "file".into() } else { clean.chars().rev().take(120).collect::<Vec<_>>().into_iter().rev().collect() }
}

/// 받을 수 있으면 저장할 이름을 돌려준다. `used`는 이미 담긴 용량
pub fn check(name: &str, data: &[u8], used: usize) -> Result<String, String> {
    let name = safe_name(name);
    let extension = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    if !ALLOWED.contains(&extension.as_str()) {
        return Err(trf!("{name}: this file type is not allowed", "{name}: 허용하지 않는 파일 형식입니다"));
    }
    if data.len() > FILE_LIMIT {
        return Err(trf!("{name}: larger than 10 MB", "{name}: 10 MB를 넘습니다"));
    }
    if used.saturating_add(data.len()) > TOPIC_LIMIT {
        return Err(trf!("{name}: attachments of one issue exceed 32 MB", "{name}: 이슈 하나의 첨부가 32 MB를 넘습니다"));
    }
    // 내용이 확장자와 맞는지 앞부분으로 확인한다.
    let signature: &[u8] = match extension.as_str() {
        "pdf" => b"%PDF",
        "png" => b"\x89PNG",
        "jpg" | "jpeg" => b"\xff\xd8",
        "xlsx" | "docx" | "pptx" | "zip" | "ifczip" => b"PK",
        _ => b"",
    };
    if !data.starts_with(signature) {
        return Err(trf!("{name}: the content does not match the file type", "{name}: 내용이 파일 형식과 다릅니다"));
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_types_and_sizes_are_checked() {
        assert_eq!(check("../../a/보고서.PDF", b"%PDF-1.4", 0).unwrap(), "보고서.PDF");
        assert_eq!(safe_name("..\\..\\"), "file");
        assert!(check("run.exe", b"MZ", 0).is_err());
        assert!(check("a.png", b"MZ", 0).is_err());
        assert!(check("a.txt", &vec![0; FILE_LIMIT + 1], 0).is_err());
        assert!(check("a.txt", b"x", TOPIC_LIMIT).is_err());
    }
}
