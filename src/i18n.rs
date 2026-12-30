//! 화면 언어. 기본은 영어이며 한국어를 선택할 수 있다.

use std::sync::atomic::{AtomicBool, Ordering};

static KOREAN: AtomicBool = AtomicBool::new(false);

pub fn korean() -> bool {
    KOREAN.load(Ordering::Relaxed)
}
pub fn set_korean(on: bool) {
    KOREAN.store(on, Ordering::Relaxed)
}

pub fn tr(en: &'static str, ko: &'static str) -> &'static str {
    if korean() { ko } else { en }
}

/// format!의 영어·한국어 선택판
macro_rules! trf {
    ($en:literal, $ko:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::korean() { format!($ko $(, $arg)*) } else { format!($en $(, $arg)*) }
    };
}
pub(crate) use trf;
