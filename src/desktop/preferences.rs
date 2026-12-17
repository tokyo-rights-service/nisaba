//! Portable preferences use an explicit list of IDs. Never serialize the
//! editor, search history, recovery journal or macro library for transfer.
use super::{
    Mode, UTF8, keymap,
    settings::{Display, Settings},
};
use anyhow::{Result, anyhow, ensure};
use nisaba::codec::{Charset, Codec};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Encoding {
    #[default]
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Cp932,
    EucJp,
}
impl Encoding {
    pub fn codec(self) -> Codec {
        match self {
            Self::Utf8 => UTF8,
            Self::Utf8Bom => Codec { bom: true, ..UTF8 },
            Self::Utf16Le => Codec {
                charset: Charset::Utf16Le,
                bom: true,
            },
            Self::Utf16Be => Codec {
                charset: Charset::Utf16Be,
                bom: true,
            },
            Self::Cp932 => Codec {
                charset: Charset::Cp932,
                bom: false,
            },
            Self::EucJp => Codec {
                charset: Charset::EucJp,
                bom: false,
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    pub neutral: bool,
    pub tone: Tone,
    pub font: String,
    pub font_size: u8,
    pub tab_width: usize,
    pub character: bool,
    pub mode: Mode,
    pub encoding: Encoding,
    pub crlf: bool,
    pub header: bool,
    pub indent: usize,
    pub preview_ms: u64,
    pub history: bool,
    pub case: bool,
    pub word: bool,
    pub recursive: bool,
    pub session: bool,
    pub checkpoint_seconds: u64,
    pub window: bool,
    pub seere_button: bool,
    // This local path is deliberately absent from FIELDS and portable files.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seere_path: Option<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            neutral: false,
            tone: Tone::System,
            font: String::new(),
            font_size: 14,
            tab_width: 4,
            character: true,
            mode: Mode::Text,
            encoding: Encoding::Utf8,
            crlf: cfg!(windows),
            header: false,
            indent: 2,
            preview_ms: 120,
            history: true,
            case: false,
            word: false,
            recursive: true,
            session: true,
            checkpoint_seconds: 2,
            window: true,
            seere_button: true,
            seere_path: None,
        }
    }
}

pub fn font_name(name: &str) -> bool {
    name.len() <= 256
        && name.trim() == name
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(char::is_control)
}
impl Options {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            font_name(&self.font)
                && (10..=32).contains(&self.font_size)
                && matches!(self.tab_width, 2 | 4 | 8)
                && matches!(self.indent, 2 | 4 | 8)
                && matches!(self.preview_ms, 0 | 120 | 300 | 600 | 1000)
                && matches!(self.checkpoint_seconds, 1 | 2 | 5 | 10 | 15),
            "設定値が範囲外です"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct State {
    pub display: Display,
    pub options: Options,
}

#[derive(Clone, Copy)]
pub struct Field {
    pub id: &'static str,
    pub group: &'static str,
    pub title: &'static str,
    pub hint: &'static str,
}

pub const GROUPS: [&str; 9] = [
    "一般",
    "外観・フォント",
    "編集",
    "空白記号",
    "文字コード・改行",
    "文書形式",
    "検索・置換",
    "保存・復元",
    "seere 連携",
];
macro_rules! fields {
    ($(($n:literal,$id:literal,$title:literal,$hint:literal)),* $(,)?)=>{
        pub const FIELDS:&[Field]=&[$(Field{group:GROUPS[$n],id:$id,title:$title,hint:$hint}),*];
    }
}
fields![
    (
        0,
        "mode",
        "新規メモの形式",
        "次に新規作成する文書の表示モード"
    ),
    (
        0,
        "character",
        "ニサバのイラスト",
        "空の新規メモにキャラクターを表示"
    ),
    (
        1,
        "neutral",
        "テーマ",
        "nisaba の麦色とオリーブ、または無彩色"
    ),
    (1, "tone", "明るさ", "OS に合わせる、ライト、ダーク"),
    (
        1,
        "font",
        "フォント",
        "この端末の書体を原文と値の編集に使用"
    ),
    (1, "font_size", "文字サイズ", "本文のフォントサイズ（px）"),
    (
        2,
        "tab_width",
        "タブ幅",
        "表示桁数を変更。原文のタブ文字は維持"
    ),
    (
        2,
        "display.margin",
        "行番号・行の長さ",
        "左余白の文字数とバイト数"
    ),
    (
        2,
        "display.ruler",
        "ルーラー",
        "上部の目盛りを表示桁またはバイトで表示"
    ),
    (
        2,
        "display.guide",
        "縦ガイド",
        "指定した桁に目安の縦線を表示"
    ),
    (
        3,
        "display.visible",
        "空白記号を表示",
        "以下で選んだ記号をまとめて表示"
    ),
    (3, "mark.space", "半角スペース", "空白位置に点を表示"),
    (
        3,
        "mark.wide_space",
        "全角スペース",
        "全角の空白に四角を表示"
    ),
    (3, "mark.tab", "タブ記号", "タブの位置に矢印を表示"),
    (3, "mark.cr", "改行 CR", "CR 単独の行末"),
    (3, "mark.lf", "改行 LF", "LF 単独の行末"),
    (
        3,
        "mark.crlf",
        "改行 CRLF",
        "CR と LF の組を一つの記号で表示"
    ),
    (3, "mark.end", "文書の終端", "原文の末尾に印を表示"),
    (
        4,
        "encoding",
        "新規の文字コード",
        "次の新規メモから適用。既存ファイルは原本優先"
    ),
    (
        4,
        "crlf",
        "新規の改行コード",
        "次の新規メモで最初に Enter を押したとき"
    ),
    (
        5,
        "header",
        "CSV・TSV の見出し",
        "先頭レコードを列名にも表示。行の編集は維持"
    ),
    (
        5,
        "indent",
        "JSON のインデント",
        "次の整形操作で使用する空白の数"
    ),
    (
        5,
        "preview_ms",
        "Markdown プレビュー",
        "入力後にプレビューを更新するまでの待ち時間"
    ),
    (
        6,
        "history",
        "検索・置換の履歴",
        "この起動中だけ記録。オフにすると履歴を消去"
    ),
    (
        6,
        "case",
        "大文字・小文字を区別",
        "検索条件の初期値。変更すると検索欄にも反映"
    ),
    (
        6,
        "word",
        "単語単位の検索",
        "検索条件の初期値。変更すると検索欄にも反映"
    ),
    (
        6,
        "recursive",
        "Grep のサブフォルダ検索",
        "フォルダ検索の再帰指定の初期値"
    ),
    (
        7,
        "session",
        "セッションと自動復元",
        "次回起動から適用。無効時は未保存作業を記録しません"
    ),
    (
        7,
        "checkpoint_seconds",
        "復元記録の待ち時間",
        "入力停止後の秒数。連続入力中は最長30秒"
    ),
    (
        7,
        "window",
        "ウィンドウ位置・サイズ",
        "終了時に記録し、次の起動時に表示領域へ調整"
    ),
    (
        8,
        "seere_button",
        "「seere で開く」を表示",
        "原文・表の操作欄に連携ボタンを表示"
    ),
];

impl Field {
    pub fn matches(&self, query: &str) -> bool {
        let text =
            format!("{} {} {} {}", self.group, self.title, self.id, self.hint).to_lowercase();
        query.split_whitespace().all(|w| text.contains(w))
    }
    pub fn choices(&self, fonts: &[String]) -> Vec<(Value, String)> {
        let pair = |v: Value, label: &str| (v, label.to_owned());
        let names =
            |values: &[(&str, &str)]| values.iter().map(|(v, s)| pair(json!(v), s)).collect();
        let numbers = |values: &[u64], unit: &str| {
            values
                .iter()
                .map(|v| (json!(v), format!("{v}{unit}")))
                .collect()
        };
        match self.id {
            "mode" => names(&[
                ("Text", "原文"),
                ("Tsv", "TSV"),
                ("Csv", "CSV"),
                ("Markdown", "Markdown"),
                ("Json", "JSON"),
                ("Jsonc", "JSONC"),
                ("Jsonl", "JSONL"),
                ("Ndjson", "NDJSON"),
            ]),
            "neutral" => vec![
                pair(json!(false), "nisaba"),
                pair(json!(true), "ニュートラル"),
            ],
            "tone" => names(&[
                ("system", "OS に合わせる"),
                ("light", "ライト"),
                ("dark", "ダーク"),
            ]),
            "font" => std::iter::once(pair(json!(""), "標準"))
                .chain(fonts.iter().map(|s| (json!(s), s.clone())))
                .collect(),
            "font_size" => numbers(&(10..=32).collect::<Vec<_>>(), " px"),
            "indent" | "tab_width" => numbers(&[2, 4, 8], ""),
            "display.margin" => names(&[
                ("chars", "行番号＋文字数"),
                ("bytes", "行番号＋バイト数"),
                ("number", "行番号のみ"),
                ("off", "なし"),
            ]),
            "display.ruler" => names(&[("column", "表示桁"), ("byte", "バイト"), ("off", "なし")]),
            "display.guide" => numbers(&[0, 40, 80, 120], " 桁"),
            "encoding" => names(&[
                ("utf8", "UTF-8"),
                ("utf8_bom", "UTF-8 BOM 付き"),
                ("utf16_le", "UTF-16LE BOM 付き"),
                ("utf16_be", "UTF-16BE BOM 付き"),
                ("cp932", "CP932"),
                ("euc_jp", "EUC-JP"),
            ]),
            "crlf" => vec![pair(json!(false), "LF"), pair(json!(true), "CRLF")],
            "preview_ms" => numbers(&[0, 120, 300, 600, 1000], " ms"),
            "checkpoint_seconds" => numbers(&[1, 2, 5, 10, 15], " 秒"),
            _ => vec![pair(json!(true), "オン"), pair(json!(false), "オフ")],
        }
    }
    pub fn label(&self, value: &Value) -> String {
        if self.id == "font"
            && let Some(name) = value.as_str()
            && !name.is_empty()
        {
            return name.into();
        }
        if self.id == "display.guide" && value == 0 {
            return "なし".into();
        }
        self.choices(&[])
            .into_iter()
            .find(|(v, _)| v == value)
            .map(|(_, s)| s)
            .unwrap_or_default()
    }
}

impl State {
    pub fn current(settings: &Settings) -> Self {
        Self {
            display: settings.display.clone(),
            options: settings.options.clone(),
        }
    }
    pub fn value(&self, field: Field) -> Value {
        let id = field.id;
        if let Some(mark) = id.strip_prefix("mark.") {
            return json!(self.display.marks.iter().any(|m| json!(m) == mark));
        }
        if let Some(name) = id.strip_prefix("display.") {
            return json!(self.display)[name].take();
        }
        json!(self.options)[id].take()
    }
    pub fn set(&mut self, field: Field, value: Value, fonts: &[String]) -> Result<()> {
        ensure!(
            field.choices(fonts).iter().any(|(v, _)| *v == value),
            "「{}」の値が不正です",
            field.title
        );
        if let Some(mark) = field.id.strip_prefix("mark.") {
            let mark = serde_json::from_value(json!(mark))?;
            if value == true {
                self.display.marks.insert(mark);
            } else {
                self.display.marks.remove(&mark);
            }
        } else if let Some(name) = field.id.strip_prefix("display.") {
            let mut d = json!(self.display);
            d[name] = value;
            self.display = serde_json::from_value(d)?;
        } else {
            let mut o = json!(self.options);
            o[field.id] = value;
            self.options = serde_json::from_value(o)?;
        }
        Ok(())
    }
    pub fn validate(&self) -> Result<()> {
        self.options.validate()?;
        ensure!(
            !self.display.marks.is_empty(),
            "空白記号を一つ以上選んでください。まとめて隠すには「空白記号を表示」をオフにします"
        );
        self.display.validate()
    }
    pub fn changes(&self, next: &Self) -> Vec<(String, String, String)> {
        FIELDS
            .iter()
            .filter_map(|f| {
                let from = self.value(*f);
                let to = next.value(*f);
                (from != to).then(|| (f.title.into(), f.label(&from), f.label(&to)))
            })
            .collect()
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: String,
    value: Value,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bundle {
    version: u8,
    settings: Vec<Entry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    keymap: Option<keymap::File>,
}

pub fn export(state: &State, keys: Option<&keymap::Map>) -> Result<Vec<u8>> {
    state.validate()?;
    let settings = FIELDS
        .iter()
        .map(|f| Entry {
            id: f.id.to_owned(),
            value: state.value(*f),
        })
        .collect();
    let keymap = keys
        .map(|map| serde_json::from_slice(&keymap::encode(map)?).map_err(anyhow::Error::from))
        .transpose()?;
    Ok(serde_json::to_vec_pretty(&Bundle {
        version: 1,
        settings,
        keymap,
    })?)
}

pub struct Import {
    pub next: State,
    pub keys: Option<keymap::Preview>,
    pub unknown: usize,
    pub missing_font: bool,
}
pub fn preview(
    bytes: &[u8],
    current: &State,
    fonts: &[String],
    keys: &keymap::Map,
    valid: fn(&str) -> bool,
) -> Result<Import> {
    let file: Bundle =
        serde_json::from_slice(bytes).map_err(|_| anyhow!("設定ファイルの形式が不正です"))?;
    ensure!(file.version == 1, "未対応の設定ファイルです");
    let mut next = current.clone();
    let mut unknown = 0;
    let mut missing_font = false;
    let mut seen = BTreeSet::new();
    for entry in file.settings {
        ensure!(
            !entry.id.is_empty()
                && !entry.id.chars().any(char::is_control)
                && seen.insert(entry.id.clone()),
            "設定の項目 ID が不正または重複しています"
        );
        let Some(field) = FIELDS.iter().find(|f| f.id == entry.id) else {
            unknown += 1;
            continue;
        };
        if entry.id == "font" {
            let name = entry
                .value
                .as_str()
                .filter(|v| font_name(v))
                .ok_or_else(|| anyhow!("フォントの指定が不正です"))?;
            if !name.is_empty() && !fonts.iter().any(|f| f == name) {
                missing_font = true;
                continue;
            }
        }
        next.set(*field, entry.value, fonts)?;
    }
    next.validate()?;
    let keys = file
        .keymap
        .map(|k| keymap::preview(&serde_json::to_vec(&k)?, keys, valid))
        .transpose()?;
    Ok(Import {
        next,
        keys,
        unknown,
        missing_font,
    })
}

#[cfg(test)]
mod tests {
    use super::super::keyboard::valid;
    use super::*;

    #[test]
    fn every_visible_choice_survives_export_and_import() -> Result<()> {
        let state = State::default();
        let fonts = ["日本語等幅".to_owned()];
        let mut ids = BTreeSet::new();
        for field in FIELDS {
            assert!(ids.insert(field.id));
            assert!(field.matches(&field.title.to_lowercase()));
            let choices = field.choices(&fonts);
            let current = state.value(*field);
            assert!(choices.iter().any(|(v, _)| v == &current), "{}", field.id);
            for (value, _) in choices {
                let mut next = state.clone();
                next.set(*field, value.clone(), &fonts)?;
                assert_eq!(next.value(*field), value);
                let bytes = export(&next, None)?;
                let imported = preview(&bytes, &state, &fonts, &keymap::Map::new(), valid)?;
                assert_eq!(imported.next, next);
                assert!(imported.keys.is_none());
                assert_eq!(state.changes(&next).len(), usize::from(value != current));
            }
        }
        assert!(FIELDS.iter().any(|f| f.matches("外観 書体")));
        assert!(FIELDS.iter().any(|f| f.matches("桁 タブ幅")));
        Ok(())
    }

    #[test]
    fn transfer_between_profiles_omits_local_files_and_previews_key_exclusions() -> Result<()> {
        let source = tempfile::tempdir()?;
        let dest = tempfile::tempdir()?;
        for local in ["window.json", "recent.txt", "macros.json", "session.v1"] {
            std::fs::write(source.path().join(local), "secret document")?;
        }
        let mut from = Settings::default();
        from.load(Some(source.path().into()))?;
        let options = Options {
            font: "Unavailable".into(),
            seere_path: Some("secret-local-executable".into()),
            tab_width: 8,
            tone: Tone::Dark,
            indent: 4,
            ..Default::default()
        };
        from.apply(Display::default(), options, None, false)?;
        let keys = keymap::Map::from([
            ("file.save".into(), vec!["F8".into()]),
            ("macro.user.abc".into(), vec!["F9".into()]),
        ]);
        let bytes = export(&State::current(&from), Some(&keys))?;
        let text = std::str::from_utf8(&bytes)?;
        for hidden in [
            "secret",
            "recent.txt",
            "window.json",
            "macros.json",
            "session.v1",
            source.path().to_string_lossy().as_ref(),
        ] {
            assert!(!text.contains(hidden));
        }
        let mut target = Settings::default();
        target.load(Some(dest.path().into()))?;
        let previous = State::current(&target);
        let local = keymap::Map::from([("file.save".into(), vec!["Ctrl+S".into()])]);
        let p = preview(&bytes, &previous, &[], &local, valid)?;
        assert!(p.missing_font);
        let k = p.keys.unwrap();
        assert_eq!(k.missing_macros, 1);
        assert_eq!(k.map["file.save"], ["F8"]);
        assert_eq!(State::current(&target), previous);
        assert!(!dest.path().join("display.json").exists());
        let mut store = super::super::key_store::Store::load(Some(dest.path().into()));
        target.apply(
            p.next.display,
            p.next.options,
            Some((&mut store, &keymap::encode(&k.map)?)),
            false,
        )?;
        let mut reopened = Settings::default();
        reopened.load(Some(dest.path().into()))?;
        assert_eq!(reopened.options.tab_width, 8);
        assert!(reopened.options.font.is_empty());
        assert_eq!(reopened.options.tone, Tone::Dark);
        assert_eq!(
            keymap::load(store.original().unwrap(), &local, valid)?,
            k.map
        );
        Ok(())
    }

    #[test]
    fn reject_broken_versions_duplicate_ids_and_paths_without_echoing_data() {
        let current = State::default();
        let empty = keymap::Map::new();
        for value in [
            json!({"version":2,"settings":[]}),
            json!({"version":1,"settings":[{"id":"font","value":"C:/secret/notes"}]}),
            json!({"version":1,"settings":[{"id":"tab_width","value":4},{"id":"tab_width","value":8}]}),
            json!({"version":1,"settings":[{"id":"word","value":true},{"id":"indent","value":9999}]}),
            json!({"version":1,"settings":[{"id":"crlf","value":"secret"}]}),
            json!({"version":1,"settings":[],"keymap":{"version":1,"bindings":[{"id":"secret"}]}}),
            json!({"version":1,"settings":[],"keymap":{"version":99,"bindings":[]}}),
        ] {
            let err = preview(value.to_string().as_bytes(), &current, &[], &empty, valid)
                .err()
                .unwrap();
            assert!(!err.to_string().contains("secret"));
        }
        let bytes =
            br#"{"version":1,"settings":[{"id":"future","value":1},{"id":"indent","value":8}]}"#;
        let p = preview(bytes, &current, &[], &empty, valid).unwrap();
        assert_eq!(p.unknown, 1);
        assert_eq!(p.next.options.indent, 8);
        assert_eq!(current, State::default());
    }
}
