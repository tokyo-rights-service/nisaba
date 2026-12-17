//! UI text is selected at the call site. Persist only stable identifiers and
//! the preference, never a translated command name or a formatted message.
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    sync::atomic::{AtomicU8, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Language {
    Ja,
    En,
    Zh,
    Ko,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Preference {
    #[default]
    #[serde(rename = "system")]
    System,
    #[serde(rename = "ja")]
    Ja,
    #[serde(rename = "en")]
    En,
    #[serde(rename = "zh-CN")]
    Zh,
    #[serde(rename = "ko")]
    Ko,
}

#[macro_export]
macro_rules! tr {
    ($ja:literal, $en:literal, $zh:literal, $ko:literal $(,)?) => {
        match $crate::i18n::language() {
            $crate::i18n::Language::Ja => $ja,
            $crate::i18n::Language::En => $en,
            $crate::i18n::Language::Zh => $zh,
            $crate::i18n::Language::Ko => $ko,
        }
    };
}

#[macro_export]
macro_rules! trf {
    ($ja:literal, $en:literal, $zh:literal, $ko:literal $(, $arg:expr)* $(,)?) => {
        match $crate::i18n::language() {
            $crate::i18n::Language::Ja => format!($ja $(, $arg)*),
            $crate::i18n::Language::En => format!($en $(, $arg)*),
            $crate::i18n::Language::Zh => format!($zh $(, $arg)*),
            $crate::i18n::Language::Ko => format!($ko $(, $arg)*),
        }
    }
}

impl Preference {
    pub const ALL: [Self; 5] = [Self::System, Self::Ja, Self::En, Self::Zh, Self::Ko];

    pub fn label(self) -> &'static str {
        match self {
            Self::System => tr!(
                "OS に合わせる",
                "Follow system",
                "跟随系统",
                "시스템 설정 따르기"
            ),
            Self::Ja => "日本語",
            Self::En => "English",
            Self::Zh => "简体中文",
            Self::Ko => "한국어",
        }
    }

    pub fn resolve(self, system: Language) -> Language {
        match self {
            Self::System => system,
            Self::Ja => Language::Ja,
            Self::En => Language::En,
            Self::Zh => Language::Zh,
            Self::Ko => Language::Ko,
        }
    }
}

// All windows, including workers preparing error messages, share one preference.
static ACTIVE: AtomicU8 = AtomicU8::new(Language::Ja as u8);
thread_local! {
    static LOCAL: Cell<Option<Language>> = const { Cell::new(None) };
}

pub fn language() -> Language {
    LOCAL
        .get()
        .unwrap_or_else(|| match ACTIVE.load(Ordering::Relaxed) {
            n if n == Language::Ja as u8 => Language::Ja,
            n if n == Language::Zh as u8 => Language::Zh,
            n if n == Language::Ko as u8 => Language::Ko,
            _ => Language::En,
        })
}

pub fn set_language(language: Language) -> bool {
    ACTIVE.swap(language as u8, Ordering::Relaxed) != language as u8
}

/// Render a localized catalog or run an isolated test without affecting other threads.
pub fn with_language<T>(language: Language, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<Language>);
    impl Drop for Restore {
        fn drop(&mut self) {
            LOCAL.set(self.0);
        }
    }
    let _restore = Restore(LOCAL.replace(Some(language)));
    f()
}

impl Language {
    pub fn from_locale(locale: &str) -> Self {
        let tag = locale
            .split([':', '.', '@'])
            .next()
            .unwrap_or_default()
            .replace('_', "-")
            .to_ascii_lowercase();
        let mut parts = tag.split('-');
        match parts.next() {
            Some("ja") => Self::Ja,
            Some("ko") => Self::Ko,
            // A script subtag is more specific than the region, e.g. zh-Hans-HK.
            Some("zh") => match parts.next() {
                Some("hant" | "tw" | "hk" | "mo") => Self::En,
                _ => Self::Zh,
            },
            _ => Self::En,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_locales_and_manual_choices() {
        for (locale, expected) in [
            ("ja_JP.UTF-8", Language::Ja),
            ("KO-kr", Language::Ko),
            ("zh-Hans-CN", Language::Zh),
            ("zh_SG", Language::Zh),
            ("en_US", Language::En),
            ("de-DE", Language::En),
            ("C", Language::En),
            ("zh-TW", Language::En),
            ("zh-Hant", Language::En),
            ("zh-Hant-CN", Language::En),
            ("zh-Hans-HK", Language::Zh),
            ("zh-Hans-TW", Language::Zh),
            ("zh-MO", Language::En),
        ] {
            assert_eq!(
                Preference::System.resolve(Language::from_locale(locale)),
                expected
            );
            assert_eq!(Preference::Ko.resolve(expected), Language::Ko);
        }
        for (p, code) in Preference::ALL
            .into_iter()
            .zip(["system", "ja", "en", "zh-CN", "ko"])
        {
            let json = serde_json::to_value(p).unwrap();
            assert_eq!(json, code);
            assert_eq!(serde_json::from_value::<Preference>(json).unwrap(), p);
        }
        assert!(serde_json::from_str::<Preference>("\"de\"").is_err());
    }

    #[test]
    fn nested_selection_preserves_literal_data() {
        let path = "保存/편집.txt";
        with_language(Language::Ko, || {
            assert_eq!(
                trf!("保存 {path}", "Save {path}", "保存 {path}", "저장 {path}"),
                "저장 保存/편집.txt"
            );
            assert_eq!(
                with_language(Language::En, || Preference::System.label()),
                "Follow system"
            );
            assert_eq!(language(), Language::Ko);
        });
        assert_eq!(language(), Language::Ja);
    }
}
