//! 界面语言：全局原子保存当前语言，tr() 按语言返回中/英文文案。

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Zh,
    En,
}

static LANGUAGE: AtomicU8 = AtomicU8::new(0);

pub fn set_language(lang: Language) {
    LANGUAGE.store(
        match lang {
            Language::Zh => 0,
            Language::En => 1,
        },
        Ordering::Relaxed,
    );
}

pub fn language() -> Language {
    if LANGUAGE.load(Ordering::Relaxed) == 1 {
        Language::En
    } else {
        Language::Zh
    }
}

pub fn is_en() -> bool {
    language() == Language::En
}

pub fn tr(zh: &'static str, en: &'static str) -> &'static str {
    if is_en() { en } else { zh }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_switches() {
        set_language(Language::Zh);
        assert_eq!(language(), Language::Zh);
        assert_eq!(tr("中文", "English"), "中文");
        set_language(Language::En);
        assert_eq!(language(), Language::En);
        assert_eq!(tr("中文", "English"), "English");
        set_language(Language::Zh);
        assert_eq!(language(), Language::Zh);
    }
}
