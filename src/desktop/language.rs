//! Resolve the display language once at startup. Only the settings owner
//! changes the process default, even when a secondary window edits it.
use super::*;
use nisaba::i18n::{self, Language, Preference};
use std::sync::OnceLock;

#[cfg(windows)]
fn system() -> Language {
    // SAFETY: No pointers or preconditions. Use the UI language, not the
    // user's regional number and date format.
    let id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    match id {
        0x0804 | 0x1004 | 0x0004 => Language::Zh, // PRC, Singapore, neutral Hans
        n if n & 0x3ff == 0x11 => Language::Ja,
        n if n & 0x3ff == 0x12 => Language::Ko,
        _ => Language::En,
    }
}

#[cfg(target_os = "macos")]
fn system() -> Language {
    objc2_foundation::NSLocale::preferredLanguages()
        .firstObject()
        .map_or(Language::En, |tag| Language::from_locale(&tag.to_string()))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn system() -> Language {
    ["LC_ALL", "LC_MESSAGES", "LANGUAGE", "LANG"]
        .into_iter()
        .filter_map(|key| std::env::var(key).ok())
        .find(|v| !v.is_empty())
        .map_or(Language::En, |tag| Language::from_locale(&tag))
}

pub fn apply(choice: Preference) -> bool {
    static SYSTEM: OnceLock<Language> = OnceLock::new();
    i18n::set_language(choice.resolve(*SYSTEM.get_or_init(system)))
}

pub fn title() -> &'static str {
    tr!(
        "nisaba  ·  プレビュー版",
        "nisaba  ·  Preview",
        "nisaba  ·  预览版",
        "nisaba  ·  미리 보기"
    )
}

pub fn family() -> &'static str {
    use Language::*;
    match (std::env::consts::OS, i18n::language()) {
        ("windows", Ja) => "Yu Gothic UI",
        ("windows", Zh) => "Microsoft YaHei UI",
        ("windows", Ko) => "Malgun Gothic",
        ("windows", En) => "Segoe UI",
        ("macos", Zh) => "PingFang SC",
        ("macos", Ko) => "Apple SD Gothic Neo",
        ("macos", _) => "Hiragino Sans",
        (_, Ja) => "IPAGothic",
        (_, Zh) => "WenQuanYi Zen Hei",
        (_, Ko) => "Noto Sans CJK KR",
        (_, En) => "DejaVu Sans",
    }
}

impl Editor {
    pub fn refresh_language(&mut self, cx: &mut Context<Self>) {
        if self.projection.is_none() && apply(self.input.read(cx).settings().options.language) {
            cx.refresh_windows();
        }
        self.keyboard.relocalize(&self.macros);
    }

    pub fn sync_language(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        let current = i18n::language();
        if self.ui_language == current {
            return;
        }
        self.ui_language = current;
        if self.projection.is_none() {
            win.set_window_title(title());
        }
        self.keyboard.relocalize(&self.macros);
        // An import/reset preview in a different window would commit the old
        // language without listing that change. Require a fresh preview.
        if self.keyboard.page == Some(keyboard::Page::Preferences)
            && self.preferences.screen == options_panel::Screen::Confirm
        {
            self.preferences.plan = None;
            self.preferences.screen = options_panel::Screen::List;
            self.preferences.select(0);
            self.keyboard.message = tr!(
                "表示言語が変わりました。設定の変更をもう一度確認してください",
                "Display language changed. Review the settings changes again.",
                "显示语言已更改，请重新确认设置更改。",
                "표시 언어가 바뀌었습니다. 설정 변경 사항을 다시 확인하세요."
            )
            .into();
        }
        // Diagnostics and measured labels belong to a language. A change of
        // language must never reload the document or reset the source input.
        if self.tab().mode.dialect().is_some()
            && self
                .tree
                .index
                .as_ref()
                .is_none_or(|index| !index.data.issues.is_empty())
        {
            self.tree.key = None;
            self.refresh_json(cx);
        } else if self.tab().mode == Mode::Markdown {
            self.refresh_preview(cx);
        }
    }
}
