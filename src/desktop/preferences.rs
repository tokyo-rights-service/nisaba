//! Portable preferences use an explicit list of IDs. Never serialize the
//! editor, search history, recovery journal or macro library for transfer.
use super::{
    Mode, UTF8, keymap,
    settings::{Display, Settings},
};
use anyhow::{Result, anyhow, ensure};
use nisaba::{
    codec::{Charset, Codec},
    i18n::Preference,
};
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
    pub language: Preference,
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
            language: Preference::System,
            neutral: cfg!(windows),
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
            tr!(
                "設定値が範囲外です",
                "A setting is out of range",
                "设置值超出范围",
                "설정값이 허용 범위를 벗어났습니다"
            )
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
    pub group: usize,
    title: fn() -> &'static str,
    hint: fn() -> &'static str,
}

pub fn groups() -> [&'static str; 9] {
    [
        tr!("一般", "General", "常规", "일반"),
        tr!("外観・フォント", "Appearance", "外观和字体", "모양 및 글꼴"),
        tr!("編集", "Editing", "编辑", "편집"),
        tr!("空白記号", "Whitespace", "空白符号", "공백 기호"),
        tr!(
            "文字コード・改行",
            "File encoding",
            "编码和换行",
            "인코딩 및 줄 바꿈"
        ),
        tr!("文書形式", "Formats", "文档格式", "문서 형식"),
        tr!(
            "検索・置換",
            "Find & replace",
            "查找和替换",
            "찾기 및 바꾸기"
        ),
        tr!("保存・復元", "Save & recover", "保存和恢复", "저장 및 복구"),
        tr!("seere 連携", "seere", "seere 集成", "seere 연동"),
    ]
}
macro_rules! fields {
    ($(($group:literal, $id:literal, $title:expr, $hint:expr)),* $(,)?) => {
        // Keep stable IDs and indexes. Resolve text when it is displayed or searched.
        pub const FIELDS: &[Field] = &[$(Field {
            group: $group,
            id: $id,
            title: || $title,
            hint: || $hint,
        }),*];
    };
}
fields![
    (
        0,
        "language",
        tr!("表示言語", "Display language", "显示语言", "표시 언어"),
        tr!(
            "すべてのウィンドウに適用",
            "Applies to all windows",
            "应用于所有窗口",
            "모든 창에 적용"
        )
    ),
    (
        0,
        "mode",
        tr!(
            "新規メモの形式",
            "New note format",
            "新建笔记格式",
            "새 메모 형식"
        ),
        tr!(
            "次に新規作成する文書の表示モード",
            "View mode for new documents",
            "新建文档的显示模式",
            "새 문서의 표시 모드"
        )
    ),
    (
        0,
        "character",
        tr!(
            "ニサバのイラスト",
            "Nisaba illustration",
            "Nisaba 插图",
            "니사바 일러스트"
        ),
        tr!(
            "空の新規メモにキャラクターを表示",
            "Show the character in blank notes",
            "在空白笔记中显示角色",
            "빈 메모에 캐릭터 표시"
        )
    ),
    (
        1,
        "neutral",
        tr!("テーマ", "Theme", "主题", "테마"),
        tr!(
            "nisaba の麦色とオリーブ、または無彩色",
            "Wheat and olive or neutral colors",
            "麦黄和橄榄绿或中性色",
            "밀색과 올리브색 또는 무채색"
        )
    ),
    (
        1,
        "tone",
        tr!("明るさ", "Brightness", "亮度", "밝기"),
        tr!(
            "OS に合わせる、ライト、ダーク",
            "Follow system, light or dark",
            "跟随系统、浅色或深色",
            "시스템 설정 따르기, 밝게 또는 어둡게"
        )
    ),
    (
        1,
        "font",
        tr!("フォント", "Font", "字体", "글꼴"),
        tr!(
            "この端末の書体を原文と値の編集に使用",
            "Local font for editing source and values",
            "编辑源文本和值时使用本机字体",
            "원문과 값 편집에 이 기기의 글꼴 사용"
        )
    ),
    (
        1,
        "font_size",
        tr!("文字サイズ", "Font size", "字号", "글자 크기"),
        tr!(
            "本文のフォントサイズ（px）",
            "Editor font size in pixels",
            "正文字号（像素）",
            "본문 글자 크기(픽셀)"
        )
    ),
    (
        2,
        "tab_width",
        tr!("タブ幅", "Tab width", "制表符宽度", "탭 너비"),
        tr!(
            "表示桁数を変更。原文のタブ文字は維持",
            "Adjust the width without altering tabs",
            "仅更改显示宽度，保留原制表符",
            "원문의 탭 문자를 유지하고 표시 너비만 변경"
        )
    ),
    (
        2,
        "display.margin",
        tr!(
            "行番号・行の長さ",
            "Line numbers and length",
            "行号和行长度",
            "줄 번호 및 길이"
        ),
        tr!(
            "左余白の文字数とバイト数",
            "Character or byte count in the left margin",
            "在左侧显示字符数或字节数",
            "왼쪽 여백에 문자 수 또는 바이트 수 표시"
        )
    ),
    (
        2,
        "display.ruler",
        tr!("ルーラー", "Ruler", "标尺", "눈금자"),
        tr!(
            "上部の目盛りを表示桁またはバイトで表示",
            "Show columns or bytes above the editor",
            "在顶部按显示列或字节显示刻度",
            "상단 눈금에 표시 열 또는 바이트 표시"
        )
    ),
    (
        2,
        "display.guide",
        tr!("縦ガイド", "Vertical guide", "垂直参考线", "세로 안내선"),
        tr!(
            "指定した桁に目安の縦線を表示",
            "Show a line at the specified column",
            "在指定列显示垂直参考线",
            "지정한 열에 세로선 표시"
        )
    ),
    (
        3,
        "display.visible",
        tr!(
            "空白記号を表示",
            "Show whitespace",
            "显示空白符号",
            "공백 기호 표시"
        ),
        tr!(
            "以下で選んだ記号をまとめて表示",
            "Show all symbols selected below",
            "显示下方所选的全部符号",
            "아래에서 선택한 기호를 모두 표시"
        )
    ),
    (
        3,
        "mark.space",
        tr!("半角スペース", "Space", "半角空格", "반각 공백"),
        tr!(
            "空白位置に点を表示",
            "Mark spaces with dots",
            "用圆点标记空格",
            "공백을 점으로 표시"
        )
    ),
    (
        3,
        "mark.wide_space",
        tr!("全角スペース", "Full-width space", "全角空格", "전각 공백"),
        tr!(
            "全角の空白に四角を表示",
            "Mark full-width spaces with squares",
            "用方框标记全角空格",
            "전각 공백을 사각형으로 표시"
        )
    ),
    (
        3,
        "mark.tab",
        tr!("タブ記号", "Tab symbol", "制表符", "탭 기호"),
        tr!(
            "タブの位置に矢印を表示",
            "Mark tabs with arrows",
            "用箭头标记制表符",
            "탭을 화살표로 표시"
        )
    ),
    (
        3,
        "mark.cr",
        tr!("改行 CR", "CR line ending", "CR 换行", "CR 줄 바꿈"),
        tr!(
            "CR 単独の行末",
            "Lines ending in CR alone",
            "仅以 CR 结尾的行",
            "CR만으로 끝나는 줄"
        )
    ),
    (
        3,
        "mark.lf",
        tr!("改行 LF", "LF line ending", "LF 换行", "LF 줄 바꿈"),
        tr!(
            "LF 単独の行末",
            "Lines ending in LF alone",
            "仅以 LF 结尾的行",
            "LF만으로 끝나는 줄"
        )
    ),
    (
        3,
        "mark.crlf",
        tr!("改行 CRLF", "CRLF line ending", "CRLF 换行", "CRLF 줄 바꿈"),
        tr!(
            "CR と LF の組を一つの記号で表示",
            "Show each CRLF pair as one symbol",
            "用一个符号表示每对 CR 和 LF",
            "CR과 LF 쌍을 하나의 기호로 표시"
        )
    ),
    (
        3,
        "mark.end",
        tr!("文書の終端", "End of document", "文档末尾", "문서 끝"),
        tr!(
            "原文の末尾に印を表示",
            "Mark the end of the source",
            "在源文本末尾显示标记",
            "원문 끝에 기호 표시"
        )
    ),
    (
        4,
        "encoding",
        tr!(
            "新規の文字コード",
            "New note encoding",
            "新建笔记的编码",
            "새 메모 인코딩"
        ),
        tr!(
            "次の新規メモから適用。既存ファイルは原本優先",
            "Existing files keep their original encoding",
            "应用于新笔记，已有文件保留原编码",
            "새 메모부터 적용하고 기존 파일의 인코딩 유지"
        )
    ),
    (
        4,
        "crlf",
        tr!(
            "新規の改行コード",
            "New note line ending",
            "新建笔记的换行符",
            "새 메모 줄 바꿈"
        ),
        tr!(
            "次の新規メモで最初に Enter を押したとき",
            "Used on the first Enter in a new note",
            "在新笔记中首次按 Enter 时使用",
            "새 메모에서 처음 Enter를 누를 때 사용"
        )
    ),
    (
        5,
        "header",
        tr!(
            "CSV・TSV の見出し",
            "CSV / TSV headers",
            "CSV 和 TSV 表头",
            "CSV 및 TSV 머리글"
        ),
        tr!(
            "先頭レコードを列名にも表示。行の編集は維持",
            "Use the editable first row as column names",
            "将可编辑的首行同时用作列名",
            "편집 가능한 첫 행을 열 이름으로도 표시"
        )
    ),
    (
        5,
        "indent",
        tr!(
            "JSON のインデント",
            "JSON indentation",
            "JSON 缩进",
            "JSON 들여쓰기"
        ),
        tr!(
            "次の整形操作で使用する空白の数",
            "Spaces to use the next time you format",
            "下次格式化时使用的空格数",
            "다음 서식 지정에 사용할 공백 수"
        )
    ),
    (
        5,
        "preview_ms",
        tr!(
            "Markdown プレビュー",
            "Markdown preview",
            "Markdown 预览",
            "Markdown 미리 보기"
        ),
        tr!(
            "入力後にプレビューを更新するまでの待ち時間",
            "Delay before refreshing after typing",
            "输入后刷新预览前的等待时间",
            "입력 후 미리 보기를 갱신하기까지 대기 시간"
        )
    ),
    (
        6,
        "history",
        tr!(
            "検索・置換の履歴",
            "Find and replace history",
            "查找和替换历史",
            "찾기 및 바꾸기 기록"
        ),
        tr!(
            "この起動中だけ記録。オフにすると履歴を消去",
            "Kept until exit or until you turn this off",
            "仅本次运行期间记录，关闭此项即清除",
            "이번 실행 중에만 기록하며 끄면 기록 삭제"
        )
    ),
    (
        6,
        "case",
        tr!(
            "大文字・小文字を区別",
            "Match case",
            "区分大小写",
            "대소문자 구분"
        ),
        tr!(
            "検索条件の初期値。変更すると検索欄にも反映",
            "Default for searches. Also updates the find bar.",
            "搜索默认选项，同时更新查找栏",
            "기본 검색 조건이며 찾기 창에도 적용"
        )
    ),
    (
        6,
        "word",
        tr!(
            "単語単位の検索",
            "Whole words",
            "全字匹配",
            "단어 단위 검색"
        ),
        tr!(
            "検索条件の初期値。変更すると検索欄にも反映",
            "Default for searches. Also updates the find bar.",
            "搜索默认选项，同时更新查找栏",
            "기본 검색 조건이며 찾기 창에도 적용"
        )
    ),
    (
        6,
        "recursive",
        tr!(
            "Grep のサブフォルダ検索",
            "Grep subfolders",
            "Grep 搜索子文件夹",
            "Grep 하위 폴더 검색"
        ),
        tr!(
            "フォルダ検索の再帰指定の初期値",
            "Search subfolders by default",
            "默认递归搜索子文件夹",
            "기본적으로 하위 폴더도 검색"
        )
    ),
    (
        7,
        "session",
        tr!(
            "セッションと自動復元",
            "Session and auto recovery",
            "会话和自动恢复",
            "세션 및 자동 복구"
        ),
        tr!(
            "次回起動から適用。無効時は未保存作業を記録しません",
            "Off stops backing up unsaved work after restart",
            "重启后生效。关闭后不记录未保存的工作",
            "재시작 후 적용. 끄면 미저장 작업 기록 안 함"
        )
    ),
    (
        7,
        "checkpoint_seconds",
        tr!(
            "復元記録の待ち時間",
            "Recovery delay",
            "恢复记录间隔",
            "복구 기록 대기 시간"
        ),
        tr!(
            "入力停止後の秒数。連続入力中は最長30秒",
            "Seconds after typing stops, up to 30 s while typing",
            "停止输入后等待的秒数。连续输入时最长 30 秒",
            "입력 중단 후 대기 시간(초). 연속 입력 시 최대 30초"
        )
    ),
    (
        7,
        "window",
        tr!(
            "ウィンドウ位置・サイズ",
            "Window position and size",
            "窗口位置和大小",
            "창 위치 및 크기"
        ),
        tr!(
            "終了時に記録し、次の起動時に表示領域へ調整",
            "Save on exit and fit to the screen on startup",
            "退出时记录，启动时调整至屏幕范围内",
            "종료 시 기록하고 시작 시 화면에 맞춤"
        )
    ),
    (
        8,
        "seere_button",
        tr!(
            "「seere で開く」を表示",
            "Show “Open in seere”",
            "显示“在 seere 中打开”",
            "‘seere에서 열기’ 표시"
        ),
        tr!(
            "原文・表の操作欄に連携ボタンを表示",
            "Show the button in source and table views",
            "在源文本和表格工具栏显示按钮",
            "원문과 표 도구 모음에 버튼 표시"
        )
    ),
];

impl Field {
    pub fn title(&self) -> &'static str {
        (self.title)()
    }

    pub fn hint(&self) -> &'static str {
        (self.hint)()
    }

    pub fn matches(&self, query: &str) -> bool {
        let mut text = format!(
            "{} {} {} {}",
            groups()[self.group],
            self.title(),
            self.id,
            self.hint()
        );
        // Make the language picker discoverable even when the current UI is unfamiliar.
        if self.id == "language" {
            for preference in Preference::ALL {
                text.push(' ');
                text.push_str(preference.label());
                if preference != Preference::System {
                    let lang = preference.resolve(nisaba::i18n::language());
                    text.push(' ');
                    text.push_str(nisaba::i18n::with_language(lang, || self.title()));
                }
            }
        }
        let text = text.to_lowercase();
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
            "language" => Preference::ALL
                .into_iter()
                .map(|p| pair(json!(p), p.label()))
                .collect(),
            "mode" => names(&[
                ("Text", tr!("原文", "Source", "源文本", "원문")),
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
                pair(
                    json!(true),
                    tr!("ニュートラル", "Neutral", "中性", "무채색"),
                ),
            ],
            "tone" => names(&[
                ("system", Preference::System.label()),
                ("light", tr!("ライト", "Light", "浅色", "밝게")),
                ("dark", tr!("ダーク", "Dark", "深色", "어둡게")),
            ]),
            "font" => std::iter::once(pair(json!(""), tr!("標準", "Default", "默认", "기본값")))
                .chain(fonts.iter().map(|s| (json!(s), s.clone())))
                .collect(),
            "font_size" => numbers(&(10..=32).collect::<Vec<_>>(), " px"),
            "indent" | "tab_width" => numbers(&[2, 4, 8], ""),
            "display.margin" => names(&[
                (
                    "chars",
                    tr!(
                        "行番号＋文字数",
                        "Lines + characters",
                        "行号和字符数",
                        "줄 번호와 문자 수"
                    ),
                ),
                (
                    "bytes",
                    tr!(
                        "行番号＋バイト数",
                        "Lines + bytes",
                        "行号和字节数",
                        "줄 번호와 바이트 수"
                    ),
                ),
                (
                    "number",
                    tr!("行番号のみ", "Line numbers only", "仅行号", "줄 번호만"),
                ),
                ("off", tr!("なし", "None", "无", "없음")),
            ]),
            "display.ruler" => names(&[
                ("column", tr!("表示桁", "Columns", "显示列", "표시 열")),
                ("byte", tr!("バイト", "Bytes", "字节", "바이트")),
                ("off", tr!("なし", "None", "无", "없음")),
            ]),
            "display.guide" => numbers(&[0, 40, 80, 120], tr!(" 桁", " columns", " 列", "열")),
            "encoding" => names(&[
                ("utf8", "UTF-8"),
                (
                    "utf8_bom",
                    tr!(
                        "UTF-8 BOM 付き",
                        "UTF-8 with BOM",
                        "UTF-8 带 BOM",
                        "UTF-8 BOM 포함"
                    ),
                ),
                (
                    "utf16_le",
                    tr!(
                        "UTF-16LE BOM 付き",
                        "UTF-16LE with BOM",
                        "UTF-16LE 带 BOM",
                        "UTF-16LE BOM 포함"
                    ),
                ),
                (
                    "utf16_be",
                    tr!(
                        "UTF-16BE BOM 付き",
                        "UTF-16BE with BOM",
                        "UTF-16BE 带 BOM",
                        "UTF-16BE BOM 포함"
                    ),
                ),
                ("cp932", "CP932"),
                ("euc_jp", "EUC-JP"),
            ]),
            "crlf" => vec![pair(json!(false), "LF"), pair(json!(true), "CRLF")],
            "preview_ms" => numbers(&[0, 120, 300, 600, 1000], " ms"),
            "checkpoint_seconds" => numbers(&[1, 2, 5, 10, 15], tr!(" 秒", " s", " 秒", "초")),
            _ => vec![
                pair(json!(true), tr!("オン", "On", "开", "켜기")),
                pair(json!(false), tr!("オフ", "Off", "关", "끄기")),
            ],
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
            return tr!("なし", "None", "无", "없음").into();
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
            trf!(
                "「{}」の値が不正です",
                "Invalid value for “{}”",
                "“{}”的值无效",
                "‘{}’ 값이 올바르지 않습니다",
                field.title()
            )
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
            tr!(
                "空白記号を一つ以上選んでください。まとめて隠すには「空白記号を表示」をオフにします",
                "Select at least one symbol. Turn off “Show whitespace” to hide them all.",
                "请至少选择一个符号。关闭“显示空白符号”可全部隐藏。",
                "기호를 하나 이상 선택하세요. 모두 숨기려면 ‘공백 기호 표시’를 끄세요."
            )
        );
        self.display.validate()
    }
    pub fn changes(&self, next: &Self) -> Vec<(String, String, String)> {
        FIELDS
            .iter()
            .filter_map(|f| {
                let from = self.value(*f);
                let to = next.value(*f);
                (from != to).then(|| (f.title().into(), f.label(&from), f.label(&to)))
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
    let file: Bundle = serde_json::from_slice(bytes).map_err(|_| {
        anyhow!(tr!(
            "設定ファイルの形式が不正です",
            "Invalid settings file format",
            "设置文件格式无效",
            "설정 파일 형식이 올바르지 않습니다"
        ))
    })?;
    ensure!(
        file.version == 1,
        tr!(
            "未対応の設定ファイルです",
            "Unsupported settings file",
            "不支持此设置文件",
            "지원하지 않는 설정 파일입니다"
        )
    );
    let mut next = current.clone();
    let mut unknown = 0;
    let mut missing_font = false;
    let mut seen = BTreeSet::new();
    for entry in file.settings {
        ensure!(
            !entry.id.is_empty()
                && !entry.id.chars().any(char::is_control)
                && seen.insert(entry.id.clone()),
            tr!(
                "設定の項目 ID が不正または重複しています",
                "Invalid or duplicate setting ID",
                "设置项 ID 无效或重复",
                "설정 ID가 올바르지 않거나 중복됩니다"
            )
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
                .ok_or_else(|| {
                    anyhow!(tr!(
                        "フォントの指定が不正です",
                        "Invalid font name",
                        "字体名称无效",
                        "글꼴 이름이 올바르지 않습니다"
                    ))
                })?;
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
    use nisaba::i18n::{Language, with_language};

    #[test]
    fn language_picker_uses_localized_text_and_stable_ids() -> Result<()> {
        let field = FIELDS[0];
        assert_eq!((field.group, field.id), (0, "language"));
        let original = State::default();
        let exported = export(&original, None)?;
        for (lang, title, group, follow) in [
            (Language::Ja, "表示言語", "一般", "OS に合わせる"),
            (Language::En, "Display language", "General", "Follow system"),
            (Language::Zh, "显示语言", "常规", "跟随系统"),
            (Language::Ko, "표시 언어", "일반", "시스템 설정 따르기"),
        ] {
            with_language(lang, || -> Result<()> {
                assert_eq!(field.title(), title);
                assert_eq!(groups()[field.group], group);
                let choices = field.choices(&[]);
                let mut value = original.clone();
                for ((id, label), (expected_id, expected_label)) in choices.iter().zip([
                    ("system", follow),
                    ("ja", "日本語"),
                    ("en", "English"),
                    ("zh-CN", "简体中文"),
                    ("ko", "한국어"),
                ]) {
                    assert_eq!(id, expected_id);
                    assert_eq!(label, expected_label);
                    assert!(field.matches(&label.to_lowercase()));
                    value.set(field, id.clone(), &[])?;
                    assert_eq!(field.label(&value.value(field)), *label);
                }
                assert_eq!(choices.len(), 5);
                for query in ["language", "表示言語", "显示语言", "표시 언어"] {
                    assert!(field.matches(query));
                }
                assert_eq!(
                    original.changes(&value),
                    [(title.into(), follow.into(), "한국어".into())]
                );
                let error = value.set(field, json!("unsupported"), &[]).unwrap_err();
                assert!(error.to_string().contains(title));
                assert_eq!(value.options.language, Preference::Ko);
                value.set(field, original.value(field), &[])?;
                assert_eq!(value.options.language, Preference::System);
                assert_eq!(export(&value, None)?, exported);
                Ok(())
            })?;
        }
        Ok(())
    }

    #[test]
    fn every_visible_choice_survives_export_and_import() -> Result<()> {
        let state = State::default();
        let fonts = ["日本語等幅".to_owned()];
        let mut ids = BTreeSet::new();
        for field in FIELDS {
            assert!(ids.insert(field.id));
            assert!(field.matches(&field.title().to_lowercase()));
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
            language: Preference::Ko,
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
        assert_eq!(reopened.options.language, Preference::Ko);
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
            json!({"version":1,"settings":[{"id":"language","value":"secret"}]}),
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
