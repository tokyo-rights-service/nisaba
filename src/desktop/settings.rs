//! Local settings live outside the recovery journal. No document data is stored.
use super::{folders, key_store, macro_store, preferences::Options};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

const FILE: &str = "display.json";
const LOCK: &str = "display.lock";
const BACKUPS: &str = "display-backups";
const TEMP: &str = ".nisaba-display-";
const LIMIT: u64 = 64 * 1024;
const VERSION: u8 = 1;

pub fn reserved(name: &OsStr) -> bool {
    super::key_store::reserved(name)
        || super::macro_store::reserved(name)
        || name
            .as_encoded_bytes()
            .get(..TEMP.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(TEMP.as_bytes()))
        || [FILE, LOCK, BACKUPS]
            .iter()
            .any(|entry| name.eq_ignore_ascii_case(entry))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    Margin,
    Ruler,
    Marks,
    Mark(Mark),
    Guide,
    Reset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Margin {
    Chars,
    Bytes,
    Number,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ruler {
    Column,
    Byte,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    Space,
    WideSpace,
    Tab,
    Cr,
    Lf,
    Crlf,
    End,
}

fn mark_choices() -> [(Mark, &'static str); 7] {
    [
        (
            Mark::Space,
            tr!("半角スペース", "Space", "半角空格", "반각 공백"),
        ),
        (
            Mark::WideSpace,
            tr!("全角スペース", "Full-width space", "全角空格", "전각 공백"),
        ),
        (Mark::Tab, tr!("タブ", "Tab", "制表符", "탭")),
        (
            Mark::Cr,
            tr!("改行 CR", "CR line ending", "CR 换行", "CR 줄 바꿈"),
        ),
        (
            Mark::Lf,
            tr!("改行 LF", "LF line ending", "LF 换行", "LF 줄 바꿈"),
        ),
        (
            Mark::Crlf,
            tr!("改行 CRLF", "CRLF line ending", "CRLF 换行", "CRLF 줄 바꿈"),
        ),
        (
            Mark::End,
            tr!("文書の終端", "End of document", "文档末尾", "문서 끝"),
        ),
    ]
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Display {
    version: u8,
    pub margin: Margin,
    pub ruler: Ruler,
    pub guide: usize,
    pub visible: bool,
    pub marks: BTreeSet<Mark>,
}

impl Default for Display {
    fn default() -> Self {
        Self {
            version: VERSION,
            margin: Margin::Chars,
            ruler: Ruler::Column,
            guide: 0,
            visible: false,
            marks: mark_choices().map(|(mark, _)| mark).into_iter().collect(),
        }
    }
}

impl Display {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.version == VERSION,
            tr!(
                "表示設定の形式が未対応です",
                "Unsupported display settings format",
                "不支持此显示设置格式",
                "지원하지 않는 표시 설정 형식입니다"
            )
        );
        ensure!(
            matches!(self.guide, 0 | 40 | 80 | 120) && !self.marks.is_empty(),
            tr!(
                "表示設定の値が不正です",
                "Invalid display setting",
                "显示设置值无效",
                "표시 설정값이 올바르지 않습니다"
            )
        );
        Ok(())
    }

    fn change(&mut self, toggle: Toggle) {
        match toggle {
            Toggle::Margin => {
                self.margin = match self.margin {
                    Margin::Chars => Margin::Bytes,
                    Margin::Bytes => Margin::Number,
                    Margin::Number => Margin::Off,
                    Margin::Off => Margin::Chars,
                }
            }
            Toggle::Ruler => {
                self.ruler = match self.ruler {
                    Ruler::Column => Ruler::Byte,
                    Ruler::Byte => Ruler::Off,
                    Ruler::Off => Ruler::Column,
                }
            }
            Toggle::Guide => self.guide = (self.guide + 40) % 160,
            Toggle::Marks => self.visible = !self.visible,
            Toggle::Mark(mark) => {
                if !self.visible {
                    self.marks = BTreeSet::from([mark]);
                    self.visible = true;
                } else if !self.marks.remove(&mark) {
                    self.marks.insert(mark);
                } else if self.marks.is_empty() {
                    self.visible = false;
                    self.marks = Self::default().marks;
                }
            }
            Toggle::Reset => *self = Self::default(),
        }
    }

    pub fn choices(&self) -> Vec<(&'static str, Toggle, bool)> {
        mark_choices()
            .into_iter()
            .map(|(mark, label)| {
                (
                    label,
                    Toggle::Mark(mark),
                    self.visible && self.marks.contains(&mark),
                )
            })
            .collect()
    }

    pub fn symbol(&self, rest: &str, line_end: bool, eof: bool) -> Option<&'static str> {
        if !self.visible {
            return None;
        }
        // Classify CRLF before filtering. A disabled CRLF must not become a CR.
        let (mark, symbol) = match rest {
            "" if eof => (Mark::End, "∎"),
            s if s.starts_with("\r\n") => (Mark::Crlf, "CRLF"),
            s if s.starts_with('\r') => (Mark::Cr, "CR"),
            s if s.starts_with('\n') => (Mark::Lf, "LF"),
            _ if line_end => return None,
            s if s.starts_with(' ') => (Mark::Space, "·"),
            s if s.starts_with('　') => (Mark::WideSpace, "□"),
            s if s.starts_with('\t') => (Mark::Tab, "→"),
            _ => return None,
        };
        self.marks.contains(&mark).then_some(symbol)
    }
}

// Keep the original v1 layout and field order. Avoid serde(flatten), which
// does not support deny_unknown_fields on the nested display structure.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    version: u8,
    margin: Margin,
    ruler: Ruler,
    guide: usize,
    visible: bool,
    marks: BTreeSet<Mark>,
    #[serde(default, skip_serializing_if = "default_options")]
    options: Options,
}

fn default_options(options: &Options) -> bool {
    options == &Options::default()
}

impl Stored {
    fn encode(display: &Display, options: &Options) -> Result<Vec<u8>> {
        display.validate()?;
        options.validate()?;
        let bytes = serde_json::to_vec_pretty(&Self {
            version: display.version,
            margin: display.margin,
            ruler: display.ruler,
            guide: display.guide,
            visible: display.visible,
            marks: display.marks.clone(),
            options: options.clone(),
        })?;
        ensure!(
            bytes.len() as u64 <= LIMIT,
            tr!(
                "設定が大きすぎます",
                "Settings exceed the size limit",
                "设置过大",
                "설정이 너무 큽니다"
            )
        );
        Ok(bytes)
    }

    fn decode(bytes: &[u8]) -> Result<(Display, Options)> {
        let stored: Self = serde_json::from_slice(bytes)?;
        let display = Display {
            version: stored.version,
            margin: stored.margin,
            ruler: stored.ruler,
            guide: stored.guide,
            visible: stored.visible,
            marks: stored.marks,
        };
        display.validate()?;
        stored.options.validate()?;
        Ok((display, stored.options))
    }
}

#[derive(Default)]
pub struct Settings {
    pub display: Display,
    pub options: Options,
    dir: Option<PathBuf>,
    original: Option<Vec<u8>>,
    damaged: bool,
}

impl Settings {
    pub fn load(&mut self, dir: Option<PathBuf>) -> Result<()> {
        *self = Self::default();
        let dir = dir.context(tr!(
            "表示設定の保存先がありません",
            "No location for display settings",
            "没有可用的显示设置保存位置",
            "표시 설정을 저장할 위치가 없습니다"
        ))?;
        let dir = macro_store::prepare_root(&dir)?;
        let bytes = read(&dir)?;
        self.dir = Some(dir);
        self.install(bytes)
    }

    fn install(&mut self, bytes: Option<Vec<u8>>) -> Result<()> {
        self.original = bytes;
        self.damaged = false;
        if let Some(bytes) = &self.original {
            match Stored::decode(bytes) {
                Ok((display, options)) => {
                    self.display = display;
                    self.options = options;
                }
                Err(_) => {
                    self.damaged = true;
                    bail!(tr!(
                        "表示設定を読み取れません。表示の初期化で元の設定を退避して再作成できます",
                        "Cannot read display settings. Reset them to back up the original and create new settings.",
                        "无法读取显示设置。重置显示设置可备份原设置并重新创建。",
                        "표시 설정을 읽을 수 없습니다. 표시 설정을 초기화하면 원본을 백업하고 다시 만듭니다."
                    ));
                }
            }
        } else {
            self.display = Display::default();
            self.options = Options::default();
        }
        Ok(())
    }

    pub fn toggle(&mut self, toggle: Toggle) -> Result<()> {
        let mut display = self.display.clone();
        display.change(toggle);
        if let Some(warning) = self.commit(
            display,
            self.options.clone(),
            None,
            toggle == Toggle::Reset,
            true,
        )? {
            bail!("{warning}");
        }
        Ok(())
    }

    pub fn apply(
        &mut self,
        display: Display,
        options: Options,
        keys: Option<(&mut key_store::Store, &[u8])>,
        reset: bool,
    ) -> Result<Option<String>> {
        self.commit(display, options, keys, reset, false)
    }

    fn commit(
        &mut self,
        display: Display,
        options: Options,
        keys: Option<(&mut key_store::Store, &[u8])>,
        reset: bool,
        reload_on_conflict: bool,
    ) -> Result<Option<String>> {
        let bytes = Stored::encode(&display, &options)?;
        let dir = self.dir.as_deref().context(tr!(
            "設定の保存先を利用できません",
            "Settings location unavailable",
            "设置保存位置不可用",
            "설정 저장 위치를 사용할 수 없습니다"
        ))?;
        folders::check_directory(dir)?;
        let lock = macro_store::open_regular(&dir.join(LOCK), true)?.context(tr!(
            "設定をロックできません",
            "Cannot lock settings",
            "无法锁定设置",
            "설정을 잠글 수 없습니다"
        ))?;
        lock.try_lock().context(tr!(
            "他のウィンドウが設定を保存中です",
            "Another window is saving settings",
            "其他窗口正在保存设置",
            "다른 창에서 설정을 저장하고 있습니다"
        ))?;

        let latest = read(dir)?;
        if latest != self.original {
            // A toggle can be retried against the latest state. A complete
            // import must be previewed again before replacing any changes.
            if reload_on_conflict
                && latest
                    .as_deref()
                    .map(Stored::decode)
                    .transpose()
                    .is_ok_and(|data| data.unwrap_or_default().1 == self.options)
            {
                self.install(latest)?;
                bail!(tr!(
                    "外部で変更された設定を読み込みました。確認してもう一度操作してください",
                    "Loaded external changes to settings. Review them and try again.",
                    "已载入外部更改的设置。请确认后重试。",
                    "외부에서 변경한 설정을 불러왔습니다. 확인한 후 다시 시도하세요."
                ));
            }
            bail!(tr!(
                "外部で設定が変更されました。再読み込みしてください",
                "Settings changed externally. Reload them.",
                "设置已在外部更改，请重新加载。",
                "외부에서 설정을 변경했습니다. 다시 불러오세요."
            ));
        }
        ensure!(
            !self.damaged || reset,
            tr!(
                "設定を変更するには、先に初期化してください",
                "Reset settings before changing them",
                "请先重置设置再进行更改",
                "설정을 변경하려면 먼저 초기화하세요"
            )
        );
        let path = dir.join(FILE);
        let writable = || -> Result<()> {
            if self.original.is_some() {
                ensure!(
                    !fs::symlink_metadata(&path)?.permissions().readonly(),
                    tr!(
                        "設定は読み取り専用です",
                        "Settings are read-only",
                        "设置为只读",
                        "설정이 읽기 전용입니다"
                    )
                );
            }
            Ok(())
        };
        writable()?;
        let mut temp = tempfile::Builder::new().prefix(TEMP).tempfile_in(dir)?;
        temp.write_all(&bytes)?;
        temp.as_file().sync_all()?;
        if self.damaged {
            let backup = macro_store::prepare_root(&dir.join(BACKUPS))?;
            let mut copy = tempfile::Builder::new()
                .prefix("display-")
                .suffix(".json")
                .tempfile_in(&backup)?;
            copy.write_all(self.original.as_deref().context(tr!(
                "退避する設定がありません",
                "No settings to back up",
                "没有可备份的设置",
                "백업할 설정이 없습니다"
            ))?)?;
            copy.as_file().sync_all()?;
            copy.keep().context(tr!(
                "元の設定を退避できません",
                "Cannot back up the original settings",
                "无法备份原设置",
                "기존 설정을 백업할 수 없습니다"
            ))?;
            sync_parent(&backup)?;
        }

        let finish = || -> Result<()> {
            folders::check_directory(dir)?;
            ensure!(
                read(dir)? == self.original,
                tr!(
                    "保存中に設定が変更されました。再確認してください",
                    "Settings changed while saving. Review them again.",
                    "保存时设置发生了变化，请重新确认。",
                    "저장 중에 설정이 변경되었습니다. 다시 확인하세요."
                )
            );
            writable()?;
            if self.original.is_none() {
                temp.persist_noclobber(&path)?;
            } else {
                temp.persist(&path)?;
            }
            Ok(())
        };
        match keys {
            Some((store, next)) => store.save_pair(dir, next, finish)?,
            None => finish()?,
        }
        self.original = Some(bytes);
        self.damaged = false;
        self.display = display;
        self.options = options;
        // Both files were replaced. A durability warning must not make the
        // UI revert to the old settings and diverge from the saved bytes.
        Ok(sync_parent(dir).err().map(|error| format!("{error:#}")))
    }
}

fn sync_parent(_dir: &Path) -> Result<()> {
    #[cfg(unix)]
    fs::File::open(_dir)
        .and_then(|dir| dir.sync_all())
        .context(tr!(
            "設定の更新後に同期できませんでした",
            "Could not sync settings after updating them",
            "更新设置后无法同步",
            "업데이트한 설정을 동기화하지 못했습니다"
        ))?;
    Ok(())
}

fn read(dir: &Path) -> Result<Option<Vec<u8>>> {
    let Some(file) = macro_store::open_regular(&dir.join(FILE), false)? else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= LIMIT,
        tr!(
            "表示設定が大きすぎるため読み込みを中止しました",
            "Display settings are too large to load",
            "显示设置过大，已停止加载",
            "표시 설정이 너무 커서 불러오기를 중단했습니다"
        )
    );
    Ok(Some(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nisaba::i18n::Preference;
    use std::fs::File;

    fn load(dir: &Path) -> Result<Settings> {
        let mut settings = Settings::default();
        settings.load(Some(dir.canonicalize()?))?;
        Ok(settings)
    }

    #[test]
    fn legacy_profile_without_language_follows_system_and_keeps_options() -> Result<()> {
        let mut legacy = serde_json::to_value(Display::default())?;
        legacy["options"] = serde_json::json!({"tab_width":8, "history":false});
        let (display, options) = Stored::decode(&serde_json::to_vec(&legacy)?)?;
        assert_eq!(display, Display::default());
        assert_eq!(options.language, Preference::System);
        assert_eq!(options.tab_width, 8);
        assert!(!options.history);
        Ok(())
    }

    #[test]
    fn legacy_layout_and_display_reset_preserve_general_options() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let path = root.join(FILE);
        let legacy = serde_json::to_vec_pretty(&Display::default())?;
        fs::write(&path, &legacy)?;
        let mut state = load(&root)?;
        assert_eq!(state.options, Options::default());
        state.toggle(Toggle::Reset)?;
        assert_eq!(fs::read(&path)?, legacy);

        let mut options = state.options.clone();
        options.tab_width = 8;
        options.language = Preference::Zh;
        state.apply(state.display.clone(), options.clone(), None, false)?;
        let mut reopened = load(&root)?;
        assert_eq!(reopened.options, options);
        for toggle in [Toggle::Guide, Toggle::Reset] {
            reopened.toggle(toggle)?;
            assert_eq!(load(&root)?.options, options);
        }
        assert_eq!(reopened.display, Display::default());
        reopened.apply(Display::default(), Options::default(), None, true)?;
        assert_eq!(load(&root)?.options.language, Preference::System);
        assert_eq!(fs::read(path)?, legacy);
        Ok(())
    }

    #[test]
    fn unknown_or_invalid_fields_are_never_silently_dropped() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let path = root.join(FILE);
        let mut wrong_version = serde_json::to_value(Display::default())?;
        wrong_version["version"] = 42.into();
        let mut extra = serde_json::to_value(Display::default())?;
        extra["unknown"] = true.into();
        let mut invalid = serde_json::to_value(Display::default())?;
        invalid["options"] = serde_json::to_value(Options::default())?;
        invalid["options"]["tab_width"] = 0.into();
        let mut invalid_language = serde_json::to_value(Display::default())?;
        invalid_language["options"] = serde_json::json!({"language":"invalid"});
        for value in [wrong_version, extra, invalid, invalid_language] {
            let bytes = serde_json::to_vec(&value)?;
            fs::write(&path, &bytes)?;
            let mut state = Settings::default();
            assert!(state.load(Some(root.clone())).is_err());
            assert!(
                state
                    .apply(Display::default(), Options::default(), None, false)
                    .is_err()
            );
            assert_eq!(fs::read(&path)?, bytes);
        }
        Ok(())
    }

    #[test]
    fn combined_save_respects_both_locks_and_conflicts() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let mut state = load(&root)?;
        let mut store = key_store::Store::load(Some(root.clone()));
        let options = Options {
            tab_width: 2,
            ..Options::default()
        };
        let display = Display::default();
        let save = |state: &mut Settings, store: &mut key_store::Store| {
            state.apply(
                display.clone(),
                options.clone(),
                Some((store, b"new keys")),
                false,
            )
        };
        let key_lock = store.lock_current()?;
        assert!(save(&mut state, &mut store).is_err());
        assert!(!root.join(FILE).exists());
        drop(key_lock);
        let display_lock = File::options()
            .read(true)
            .write(true)
            .open(root.join(LOCK))?;
        display_lock.try_lock()?;
        assert!(save(&mut state, &mut store).is_err());
        assert!(store.original().is_none());
        drop(display_lock);
        let mut other = key_store::Store::load(Some(root.clone()));
        other.save(b"other keys")?;
        assert!(save(&mut state, &mut store).is_err());
        assert_eq!(state.options, Options::default());
        assert!(!root.join(FILE).exists());
        store = key_store::Store::load(Some(root.clone()));
        load(&root)?.toggle(Toggle::Guide)?;
        assert!(save(&mut state, &mut store).is_err());
        assert_eq!(state.display, display);
        assert_eq!(fs::read(root.join("keymap.json"))?, b"other keys");
        state = load(&root)?;
        save(&mut state, &mut store)?;
        assert_eq!(store.original().unwrap(), b"new keys");
        assert_eq!(fs::read(root.join("keymap.json"))?, b"new keys");
        assert_eq!(load(&root)?.options, options);
        assert_eq!(load(&root)?.display, display);
        Ok(())
    }

    #[test]
    fn invalid_settings_and_unstaged_keys_leave_both_files_intact() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let mut state = load(&root)?;
        state.toggle(Toggle::Marks)?;
        let original = fs::read(root.join(FILE))?;
        let mut store = key_store::Store::load(Some(root.clone()));
        store.save(b"old")?;
        let mut options = state.options.clone();
        options.tab_width = 0;
        assert!(
            state
                .apply(
                    Display::default(),
                    options,
                    Some((&mut store, b"new")),
                    false
                )
                .is_err()
        );
        let large = vec![0; 1024 * 1024 + 1];
        assert!(
            state
                .apply(
                    Display::default(),
                    Options::default(),
                    Some((&mut store, &large)),
                    true
                )
                .is_err()
        );
        assert_eq!(fs::read(root.join(FILE))?, original);
        assert_eq!(fs::read(root.join("keymap.json"))?, b"old");
        assert_eq!(store.original().unwrap(), b"old");
        assert!(state.display.visible);
        Ok(())
    }

    #[test]
    fn a_display_toggle_cannot_silently_install_external_editor_options() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut a = load(dir.path())?;
        let mut b = load(dir.path())?;
        let changed = Options {
            tab_width: 8,
            history: false,
            ..Default::default()
        };
        b.apply(Display::default(), changed.clone(), None, false)?;
        for _ in 0..2 {
            assert!(a.toggle(Toggle::Ruler).is_err());
            assert_eq!(a.options, Options::default());
            assert_eq!(a.display, Display::default());
        }
        assert_eq!(load(dir.path())?.options, changed);
        Ok(())
    }

    #[test]
    fn separate_marks_do_not_split_crlf_or_mark_partial_eof() {
        let mut display = Display::default();
        assert!(display.choices().iter().all(|entry| !entry.2));
        display.change(Toggle::Mark(Mark::Cr));
        assert_eq!(display.symbol("\r", true, false), Some("CR"));
        assert_eq!(display.symbol("\r\n", true, false), None);
        assert_eq!(display.symbol("\n", true, false), None);
        display.change(Toggle::Mark(Mark::Crlf));
        display.change(Toggle::Mark(Mark::End));
        assert_eq!(display.symbol("\r\n", true, false), Some("CRLF"));
        assert_eq!(display.symbol("", true, false), None);
        assert_eq!(display.symbol("", true, true), Some("∎"));
        let choices = display.choices();
        display.change(Toggle::Marks);
        assert!(display.choices().iter().all(|entry| !entry.2));
        display.change(Toggle::Marks);
        assert_eq!(display.choices(), choices);
    }

    #[test]
    fn marks_and_guides_follow_their_individual_switches() {
        let mut display = Display::default();
        display.change(Toggle::Marks);
        for (mark, sample, label) in [
            (Mark::Space, " a", "·"),
            (Mark::WideSpace, "　", "□"),
            (Mark::Tab, "\t", "→"),
            (Mark::Cr, "\r", "CR"),
            (Mark::Lf, "\n", "LF"),
            (Mark::Crlf, "\r\n", "CRLF"),
            (Mark::End, "", "∎"),
        ] {
            assert_eq!(display.symbol(sample, false, true), Some(label));
            display.change(Toggle::Mark(mark));
            assert_eq!(display.symbol(sample, false, true), None);
        }
        assert!(!display.visible);
        for column in [40, 80, 120, 0] {
            display.change(Toggle::Guide);
            assert_eq!(display.guide, column);
        }
    }

    #[test]
    fn changed_display_survives_restart_and_reset_leaves_other_files_untouched() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        fs::write(root.join("window.json"), "window")?;
        fs::create_dir(root.join("recovery"))?;
        fs::write(root.join("recovery/session.v1"), "session")?;
        let mut state = load(root)?;
        assert!(!root.join(FILE).exists());
        for toggle in [
            Toggle::Mark(Mark::Tab),
            Toggle::Margin,
            Toggle::Ruler,
            Toggle::Guide,
        ] {
            state.toggle(toggle)?;
            assert_eq!(load(root)?.display, state.display);
        }
        state.toggle(Toggle::Reset)?;
        assert_eq!(load(root)?.display, Display::default());
        assert_eq!(fs::read(root.join("window.json"))?, b"window");
        assert_eq!(fs::read(root.join("recovery/session.v1"))?, b"session");
        Ok(())
    }

    #[test]
    fn external_update_is_not_overwritten_and_a_locked_save_does_not_apply() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut first = load(dir.path())?;
        let mut second = load(dir.path())?;
        first.toggle(Toggle::Margin)?;
        let path = dir.path().join(FILE);
        let bytes = fs::read(&path)?;
        assert!(second.toggle(Toggle::Guide).is_err());
        assert_eq!(fs::read(&path)?, bytes);
        assert_eq!(first.display, second.display);
        let lock = File::options()
            .read(true)
            .write(true)
            .open(dir.path().join(LOCK))?;
        lock.try_lock()?;
        assert!(second.toggle(Toggle::Guide).is_err());
        assert_eq!(first.display, second.display);
        drop(lock);
        second.toggle(Toggle::Guide)?;
        assert_eq!(load(dir.path())?.display.guide, 40);
        assert_eq!(second.display.margin, Margin::Bytes);
        Ok(())
    }

    #[test]
    fn damaged_settings_are_backed_up_only_on_explicit_reset() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join(FILE);
        let damaged = b"{bad json";
        fs::write(&path, damaged)?;
        let mut state = Settings::default();
        assert!(state.load(Some(dir.path().canonicalize()?)).is_err());
        assert!(state.toggle(Toggle::Marks).is_err());
        assert_eq!(fs::read(&path)?, damaged);
        assert!(!dir.path().join(BACKUPS).exists());
        state.toggle(Toggle::Reset)?;
        let mut backups = fs::read_dir(dir.path().join(BACKUPS))?;
        assert_eq!(fs::read(backups.next().unwrap()?.path())?, damaged);
        assert!(backups.next().is_none());
        assert_eq!(load(dir.path())?.display, Display::default());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn links_cannot_redirect_settings_to_an_original() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let original = dir.path().join("note.md");
        fs::write(&original, "原稿")?;
        let mut state = load(dir.path())?;
        std::os::unix::fs::symlink(&original, dir.path().join(FILE))?;
        assert!(state.toggle(Toggle::Reset).is_err());
        assert!(load(dir.path()).is_err());
        assert_eq!(fs::read_to_string(original)?, "原稿");
        Ok(())
    }
}
