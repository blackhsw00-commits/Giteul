//! DWG 읽기·쓰기. DWG를 DXF로 바꿔 기존 DXF 처리를 그대로 쓴다. (acadrust, MPL-2.0)

use std::io::Cursor;

use acadrust::{DwgReader, DwgWriter, DxfReader, DxfVersion, DxfWriter};

/// 손상된 파일에서 라이브러리가 패닉을 내도 프로그램은 살아 있게 한다.
fn guarded<T>(work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
        .unwrap_or_else(|_| Err(crate::i18n::tr("The DWG file could not be processed", "DWG 파일을 처리할 수 없습니다").into()))
}

pub fn to_dxf(data: &[u8]) -> Result<Vec<u8>, String> {
    guarded(|| {
        let document = DwgReader::from_stream(Cursor::new(data.to_vec())).read().map_err(|e| e.to_string())?;
        DxfWriter::new(&document).write_to_vec().map_err(|e| e.to_string())
    })
}

pub fn from_dxf(text: &str) -> Result<Vec<u8>, String> {
    guarded(|| {
        let reader = DxfReader::from_reader(Cursor::new(text.as_bytes().to_vec())).map_err(|e| e.to_string())?;
        let mut document = reader.read().map_err(|e| e.to_string())?;
        document.version = DxfVersion::AC1032;
        DwgWriter::write_to_vec(&document).map_err(|e| e.to_string())
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn plan_survives_a_dwg_round_trip() {
        let project = crate::sample_project();
        let text = crate::annotate::plan_dxf(&project, project.levels[0].id);
        let before = crate::dxf::parse(text.as_bytes()).unwrap();
        let data = super::from_dxf(&text).unwrap();
        assert!(data.starts_with(b"AC1032"));
        let after = crate::dxf::parse(&super::to_dxf(&data).unwrap()).unwrap();
        assert_eq!(before.lines.len(), after.lines.len());
        assert_eq!(before.texts.len(), after.texts.len());
        assert!(super::to_dxf(b"AC1032 broken").is_err());
    }
}
