//! Single catalogue for dispatch, shortcut preferences and command search.
use super::*;
use sha2::{Digest, Sha256};

pub struct Item {
    pub id: String,
    pub name: String,
    names: &'static str,
    aliases: &'static str,
    pub defaults: Vec<String>,
    pub command: Command,
}

impl Item {
    pub fn matches(&self, words: &str, keys: &[String]) -> bool {
        let haystack = format!(
            "{} {} {} {} {} {}",
            self.names,
            self.name,
            self.aliases,
            self.id,
            keys.join(" "),
            label(keys)
        )
        .to_lowercase();
        words.split_whitespace().all(|word| haystack.contains(word))
    }
}

pub fn label(keys: &[String]) -> String {
    let keys = keys.join(" / ");
    if cfg!(target_os = "macos") {
        keys.replace("Ctrl+", "Command+").replace("Alt+", "Option+")
    } else {
        keys
    }
}

// IDs are independent of the current list order, slot and display locale.
// A macro with the same name but different steps must not inherit a binding.
pub fn macro_id(name: &str, steps: &[nisaba::macros::Step]) -> String {
    let mut digest = Sha256::new();
    digest.update(name.as_bytes());
    digest.update([0]);
    digest.update(serde_json::to_vec(steps).expect("validated macro"));
    use std::fmt::Write;
    let mut id = String::from("macro.user.");
    for byte in digest.finalize() {
        write!(id, "{byte:02x}").unwrap();
    }
    id
}

// Keep every translated name searchable when switching languages.
macro_rules! title {
    ($ja:literal, $en:literal, $zh:literal, $ko:literal $(,)?) => {
        (
            tr!($ja, $en, $zh, $ko),
            concat!($ja, " ", $en, " ", $zh, " ", $ko),
        )
    };
}

pub fn catalog(entries: &[macro_store::Entry]) -> Vec<Item> {
    use Command::*;
    use automation::Action as M;
    use find::{Action as F, Scope};
    use input::Toggle as T;
    use keyboard::Action as K;
    use workspace::Action as W;
    let mut items = Vec::new();
    let mut add = |id: &str, (name, names): (&str, &'static str), aliases, keys: &str, command| {
        items.push(Item {
            id: id.into(),
            name: name.into(),
            names,
            aliases,
            defaults: keys.split_whitespace().map(str::to_owned).collect(),
            command,
        });
    };
    add(
        "file.new",
        title!("新規文書", "New document", "新建文档", "새 문서"),
        "作成",
        "Ctrl+N",
        New,
    );
    add(
        "file.open",
        title!("ファイルを開く", "Open file", "打开文件", "파일 열기"),
        "読込",
        "Ctrl+O",
        Open,
    );
    add(
        "file.save",
        title!("上書き保存", "Save", "保存", "저장"),
        "保存",
        "Ctrl+S",
        Save,
    );
    add(
        "file.saveAs",
        title!(
            "名前を付けて保存",
            "Save as",
            "另存为",
            "다른 이름으로 저장"
        ),
        "別名 保存先",
        "Ctrl+Shift+S",
        SaveCopy,
    );
    add(
        "file.utf8",
        title!(
            "UTF-8（BOM なし）で別名保存",
            "Save as UTF-8 without BOM",
            "另存为 UTF-8（无 BOM）",
            "UTF-8(BOM 없음)로 다른 이름으로 저장"
        ),
        "文字コード",
        "",
        SaveUtf8,
    );
    add(
        "folder.add",
        title!("フォルダを追加", "Add folder", "添加文件夹", "폴더 추가"),
        "開く",
        "Ctrl+Shift+O",
        Workspace(W::Add),
    );
    add(
        "tab.close",
        title!("タブを閉じる", "Close tab", "关闭标签页", "탭 닫기"),
        "",
        "Ctrl+W",
        CloseTab,
    );
    add(
        "tab.reopen",
        title!(
            "閉じたタブを開き直す",
            "Reopen closed tab",
            "重新打开已关闭的标签页",
            "닫은 탭 다시 열기"
        ),
        "復元",
        "Ctrl+Shift+T",
        Workspace(W::Reopen),
    );
    add(
        "tab.pin",
        title!(
            "タブの固定を切替",
            "Toggle tab pin",
            "切换标签页固定状态",
            "탭 고정 전환"
        ),
        "ピン",
        "Ctrl+P",
        Workspace(W::Pin),
    );
    add(
        "tab.next",
        title!("次のタブ", "Next tab", "下一个标签页", "다음 탭"),
        "",
        "Ctrl+Tab",
        Cycle(true),
    );
    add(
        "tab.previous",
        title!("前のタブ", "Previous tab", "上一个标签页", "이전 탭"),
        "",
        "Ctrl+Shift+Tab",
        Cycle(false),
    );
    add(
        "file.reveal",
        title!(
            "ツリーで現在のファイルを表示",
            "Show current file in tree",
            "在文件树中显示当前文件",
            "트리에서 현재 파일 표시"
        ),
        "フォルダ 位置",
        "",
        Workspace(W::Reveal),
    );
    add(
        "file.copyPath",
        title!(
            "ファイルのパスをコピー",
            "Copy file path",
            "复制文件路径",
            "파일 경로 복사"
        ),
        "",
        "",
        Workspace(W::CopyPath),
    );
    add(
        "folder.refresh",
        title!(
            "フォルダツリーを更新",
            "Refresh folder tree",
            "刷新文件夹树",
            "폴더 트리 새로 고침"
        ),
        "再読込",
        "",
        Workspace(W::Refresh),
    );
    add(
        "file.actions",
        title!(
            "現在のファイルを操作",
            "Current file actions",
            "当前文件操作",
            "현재 파일 작업"
        ),
        "複製 名前変更 ごみ箱 フルパス 場所を開く",
        "",
        Files(operations::Action::Current),
    );
    add(
        "edit.undo",
        title!("元に戻す", "Undo", "撤销", "실행 취소"),
        "取消",
        "Ctrl+Z",
        Undo,
    );
    add(
        "edit.redo",
        title!("やり直す", "Redo", "重做", "다시 실행"),
        "再実行",
        "Ctrl+Y Ctrl+Shift+Z",
        Redo,
    );
    add(
        "edit.selectAll",
        title!("すべて選択", "Select all", "全选", "모두 선택"),
        "全選択",
        "Ctrl+A",
        Source("a", false),
    );
    add(
        "edit.copy",
        title!("コピー", "Copy", "复制", "복사"),
        "",
        "Ctrl+C",
        Source("c", false),
    );
    add(
        "edit.cut",
        title!("切り取り", "Cut", "剪切", "잘라내기"),
        "",
        "Ctrl+X",
        Source("x", false),
    );
    add(
        "edit.paste",
        title!("貼り付け", "Paste", "粘贴", "붙여넣기"),
        "ペースト",
        "Ctrl+V",
        Source("v", false),
    );
    add(
        "edit.cursorUp",
        title!(
            "上にカーソルを追加",
            "Add cursor above",
            "在上方添加光标",
            "위에 커서 추가"
        ),
        "複数",
        "Ctrl+Alt+Up",
        Source("up", false),
    );
    add(
        "edit.cursorDown",
        title!(
            "下にカーソルを追加",
            "Add cursor below",
            "在下方添加光标",
            "아래에 커서 추가"
        ),
        "複数",
        "Ctrl+Alt+Down",
        Source("down", false),
    );
    add(
        "edit.first",
        title!(
            "文書の先頭へ移動",
            "Go to start of document",
            "转到文档开头",
            "문서 처음으로 이동"
        ),
        "",
        "Ctrl+Home",
        Source("home", false),
    );
    add(
        "edit.last",
        title!(
            "文書の末尾へ移動",
            "Go to end of document",
            "转到文档末尾",
            "문서 끝으로 이동"
        ),
        "",
        "Ctrl+End",
        Source("end", false),
    );
    add(
        "edit.selectFirst",
        title!(
            "文書の先頭まで選択",
            "Select to start of document",
            "选至文档开头",
            "문서 처음까지 선택"
        ),
        "",
        "Ctrl+Shift+Home",
        Source("home", true),
    );
    add(
        "edit.selectLast",
        title!(
            "文書の末尾まで選択",
            "Select to end of document",
            "选至文档末尾",
            "문서 끝까지 선택"
        ),
        "",
        "Ctrl+Shift+End",
        Source("end", true),
    );
    add(
        "search.find",
        title!(
            "文書内を検索",
            "Find in document",
            "在文档中查找",
            "문서에서 찾기"
        ),
        "",
        "Ctrl+F",
        Find(F::Open(Scope::Document, false)),
    );
    add(
        "search.replace",
        title!(
            "検索と置換",
            "Find and replace",
            "查找和替换",
            "찾기 및 바꾸기"
        ),
        "置き換え",
        if cfg!(target_os = "macos") {
            "Ctrl+Alt+F"
        } else {
            "Ctrl+H"
        },
        Find(F::Open(Scope::Document, true)),
    );
    add(
        "search.grep",
        title!(
            "Grep ・ フォルダ内を検索",
            "Grep · Find in folder",
            "Grep · 在文件夹中查找",
            "Grep · 폴더에서 찾기"
        ),
        "ファイル",
        "Ctrl+Shift+F",
        Find(F::Open(Scope::Folder, false)),
    );
    add(
        "search.next",
        title!(
            "次の検索結果へ",
            "Next match",
            "下一个匹配项",
            "다음 검색 결과"
        ),
        "",
        "F3",
        Find(F::Step(true)),
    );
    add(
        "search.previous",
        title!(
            "前の検索結果へ",
            "Previous match",
            "上一个匹配项",
            "이전 검색 결과"
        ),
        "",
        "Shift+F3",
        Find(F::Step(false)),
    );
    add(
        "edit.gotoLine",
        title!("指定行へ移動", "Go to line", "转到行", "줄로 이동"),
        "行番号 ジャンプ",
        if cfg!(target_os = "macos") {
            "Ctrl+L"
        } else {
            "Ctrl+G"
        },
        Keyboard(K::Line),
    );
    add(
        "view.sidebar",
        title!(
            "サイドバーの表示切替",
            "Toggle sidebar",
            "切换侧边栏",
            "사이드바 전환"
        ),
        "フォルダ",
        "Ctrl+B",
        Workspace(W::Sidebar),
    );
    add(
        "view.toolbar",
        title!(
            "ツールバーの表示切替",
            "Toggle toolbar",
            "切换工具栏",
            "도구 모음 전환"
        ),
        "",
        "Ctrl+Shift+B",
        Workspace(W::Toolbar),
    );
    add(
        "view.display",
        title!(
            "原文の表示設定",
            "Source display settings",
            "源文本显示设置",
            "원문 표시 설정"
        ),
        "空白 改行 記号",
        "Ctrl+,",
        Display,
    );
    add(
        "view.margin",
        title!(
            "行番号・行文字数の表示切替",
            "Toggle line numbers and counts",
            "切换行号与每行字数",
            "줄 번호 및 글자 수 전환"
        ),
        "バイト数",
        "",
        ToggleGuides(T::Margin),
    );
    add(
        "view.ruler",
        title!(
            "ルーラーの表示切替",
            "Toggle ruler",
            "切换标尺",
            "눈금자 전환"
        ),
        "",
        "",
        ToggleGuides(T::Ruler),
    );
    add(
        "view.marks",
        title!(
            "空白記号の表示切替",
            "Toggle whitespace marks",
            "切换空白字符标记",
            "공백 문자 표시 전환"
        ),
        "タブ 改行",
        "",
        ToggleGuides(T::Marks),
    );
    add(
        "view.guide",
        title!(
            "桁ガイドの表示切替",
            "Toggle column guide",
            "切换列参考线",
            "열 안내선 전환"
        ),
        "",
        "",
        ToggleGuides(T::Guide),
    );
    add(
        "view.text",
        title!(
            "原文のみ表示",
            "Show source only",
            "仅显示源文本",
            "원문만 표시"
        ),
        "テキスト",
        "",
        Show(Mode::Text),
    );
    add(
        "table.simple",
        title!(
            "単純区切りを切替",
            "Toggle simple delimiters",
            "切换简单分隔模式",
            "단순 구분 전환"
        ),
        "引用符 CSV TSV",
        "",
        Simple,
    );
    add(
        "table.header",
        title!(
            "表の見出しを切替",
            "Toggle table header",
            "切换表头",
            "표 머리글 전환"
        ),
        "先頭行 CSV TSV",
        "",
        TableHeader,
    );
    add(
        "view.csv",
        title!(
            "CSV 表を表示",
            "Show CSV table",
            "显示 CSV 表格",
            "CSV 표 표시"
        ),
        "カンマ",
        "",
        Show(Mode::Csv),
    );
    add(
        "view.tsv",
        title!(
            "TSV 表を表示",
            "Show TSV table",
            "显示 TSV 表格",
            "TSV 표 표시"
        ),
        "タブ",
        "",
        Show(Mode::Tsv),
    );
    use super::TableLayout as TL;
    for (id, label, layout) in [
        (
            "table.source",
            title!(
                "CSV・TSV 原文のみ",
                "CSV/TSV source only",
                "仅显示 CSV/TSV 源文本",
                "CSV/TSV 원문만 표시"
            ),
            TL::Source,
        ),
        (
            "table.split",
            title!(
                "CSV・TSV 分割表示",
                "CSV/TSV split view",
                "CSV/TSV 拆分视图",
                "CSV/TSV 분할 보기"
            ),
            TL::Split,
        ),
        (
            "table.table",
            title!(
                "CSV・TSV 表のみ",
                "CSV/TSV table only",
                "仅显示 CSV/TSV 表格",
                "CSV/TSV 표만 표시"
            ),
            TL::Table,
        ),
    ] {
        add(id, label, "表", "", TableLayout(layout));
    }
    add(
        "view.json",
        title!(
            "JSON ツリーを表示",
            "Show JSON tree",
            "显示 JSON 树",
            "JSON 트리 표시"
        ),
        "構造",
        "",
        Show(Mode::Json),
    );
    add(
        "view.markdown",
        title!(
            "Markdown プレビューを表示",
            "Show Markdown preview",
            "显示 Markdown 预览",
            "Markdown 미리 보기 표시"
        ),
        "",
        "",
        Show(Mode::Markdown),
    );
    use tree::{Action as J, Layout as JL};
    for (id, name, cmd) in [
        (
            "view.jsonc",
            title!(
                "JSONC に切替",
                "Switch to JSONC",
                "切换到 JSONC",
                "JSONC로 전환"
            ),
            Show(Mode::Jsonc),
        ),
        (
            "view.jsonl",
            title!(
                "JSONL に切替",
                "Switch to JSONL",
                "切换到 JSONL",
                "JSONL로 전환"
            ),
            Show(Mode::Jsonl),
        ),
        (
            "view.ndjson",
            title!(
                "NDJSON に切替",
                "Switch to NDJSON",
                "切换到 NDJSON",
                "NDJSON으로 전환"
            ),
            Show(Mode::Ndjson),
        ),
        (
            "json.source",
            title!(
                "JSON 原文のみ",
                "JSON source only",
                "仅显示 JSON 源文本",
                "JSON 원문만 표시"
            ),
            Json(J::Layout(JL::Source)),
        ),
        (
            "json.split",
            title!(
                "JSON 分割表示",
                "JSON split view",
                "JSON 拆分视图",
                "JSON 분할 보기"
            ),
            Json(J::Layout(JL::Split)),
        ),
        (
            "json.tree",
            title!(
                "JSON ツリーのみ",
                "JSON tree only",
                "仅显示 JSON 树",
                "JSON 트리만 표시"
            ),
            Json(J::Layout(JL::Tree)),
        ),
        (
            "json.copyPath",
            title!(
                "JSON パスをコピー",
                "Copy JSON path",
                "复制 JSON 路径",
                "JSON 경로 복사"
            ),
            Json(J::CopyPath),
        ),
        (
            "json.edit",
            title!(
                "JSON 値を編集",
                "Edit JSON value",
                "编辑 JSON 值",
                "JSON 값 편집"
            ),
            Json(J::Edit),
        ),
        (
            "json.issue",
            title!(
                "JSON 診断位置へ移動",
                "Go to JSON issue",
                "转到 JSON 问题",
                "JSON 문제로 이동"
            ),
            Json(J::Issue(false)),
        ),
        (
            "json.nextIssue",
            title!(
                "JSON 次の診断へ移動",
                "Go to next JSON issue",
                "转到下一个 JSON 问题",
                "다음 JSON 문제로 이동"
            ),
            Json(J::Issue(true)),
        ),
        (
            "json.expand",
            title!(
                "JSON ツリーをすべて展開",
                "Expand entire JSON tree",
                "展开整个 JSON 树",
                "JSON 트리 모두 펼치기"
            ),
            Json(J::Expand),
        ),
    ] {
        add(id, name, "JSON", "", cmd);
    }
    add(
        "json.format",
        title!(
            "JSON を整形",
            "Format JSON",
            "格式化 JSON",
            "JSON 서식 지정"
        ),
        "インデント",
        "",
        Format(true),
    );
    add(
        "json.minify",
        title!("JSON を圧縮", "Minify JSON", "压缩 JSON", "JSON 압축"),
        "",
        "",
        Format(false),
    );
    use md::{Action as D, Layout as L};
    use nisaba::markdown::edit::Action as E;
    for (id, name, keys, action) in [
        (
            "markdown.heading",
            title!(
                "Markdown 見出しの階層を変更",
                "Change Markdown heading level",
                "更改 Markdown 标题级别",
                "Markdown 제목 수준 변경"
            ),
            "",
            D::Edit(E::Heading),
        ),
        (
            "markdown.task",
            title!(
                "Markdown チェック項目を追加・切替",
                "Add or toggle Markdown task",
                "添加或切换 Markdown 任务",
                "Markdown 할 일 추가 또는 전환"
            ),
            "",
            D::Edit(E::Task),
        ),
        (
            "markdown.bold",
            title!(
                "Markdown 太字",
                "Markdown bold",
                "Markdown 粗体",
                "Markdown 굵게"
            ),
            "",
            D::Edit(E::Bold),
        ),
        (
            "markdown.italic",
            title!(
                "Markdown 斜体",
                "Markdown italic",
                "Markdown 斜体",
                "Markdown 기울임꼴"
            ),
            "",
            D::Edit(E::Italic),
        ),
        (
            "markdown.strike",
            title!(
                "Markdown 取り消し線",
                "Markdown strikethrough",
                "Markdown 删除线",
                "Markdown 취소선"
            ),
            "",
            D::Edit(E::Strike),
        ),
        (
            "markdown.code",
            title!(
                "Markdown インラインコード",
                "Markdown inline code",
                "Markdown 行内代码",
                "Markdown 인라인 코드"
            ),
            "",
            D::Edit(E::Code),
        ),
        (
            "markdown.link",
            title!(
                "Markdown リンクを挿入",
                "Insert Markdown link",
                "插入 Markdown 链接",
                "Markdown 링크 삽입"
            ),
            "",
            D::Edit(E::Link),
        ),
        (
            "markdown.image",
            title!(
                "Markdown 画像を挿入",
                "Insert Markdown image",
                "插入 Markdown 图片",
                "Markdown 이미지 삽입"
            ),
            "",
            D::Edit(E::Image),
        ),
        (
            "markdown.indent",
            title!(
                "Markdown インデントを増やす",
                "Increase Markdown indent",
                "增加 Markdown 缩进",
                "Markdown 들여쓰기 늘리기"
            ),
            "",
            D::Edit(E::Indent),
        ),
        (
            "markdown.outdent",
            title!(
                "Markdown インデントを減らす",
                "Decrease Markdown indent",
                "减少 Markdown 缩进",
                "Markdown 들여쓰기 줄이기"
            ),
            "",
            D::Edit(E::Outdent),
        ),
        (
            "markdown.source",
            title!(
                "Markdown 原文のみ",
                "Markdown source only",
                "仅显示 Markdown 源文本",
                "Markdown 원문만 표시"
            ),
            "",
            D::Layout(L::Source),
        ),
        (
            "markdown.split",
            title!(
                "Markdown 分割表示",
                "Markdown split view",
                "Markdown 拆分视图",
                "Markdown 분할 보기"
            ),
            "",
            D::Layout(L::Split),
        ),
        (
            "markdown.preview",
            title!(
                "Markdown プレビューのみ",
                "Markdown preview only",
                "仅显示 Markdown 预览",
                "Markdown 미리 보기만 표시"
            ),
            "",
            D::Layout(L::Preview),
        ),
        (
            "markdown.inline",
            title!(
                "Markdown インライン表示",
                "Markdown inline view",
                "Markdown 行内视图",
                "Markdown 인라인 보기"
            ),
            "",
            D::Layout(L::Inline),
        ),
        (
            "markdown.outline",
            title!(
                "Markdown アウトラインを切替",
                "Toggle Markdown outline",
                "切换 Markdown 大纲",
                "Markdown 개요 전환"
            ),
            "",
            D::Outline,
        ),
        (
            "markdown.refresh",
            title!(
                "Markdown プレビューを更新",
                "Refresh Markdown preview",
                "刷新 Markdown 预览",
                "Markdown 미리 보기 새로 고침"
            ),
            "",
            D::Refresh,
        ),
        (
            "markdown.auto",
            title!(
                "Markdown 自動更新に戻す",
                "Resume Markdown auto-refresh",
                "恢复自动刷新 Markdown",
                "Markdown 자동 새로 고침 재개"
            ),
            "",
            D::Automatic,
        ),
        (
            "markdown.pasteTable",
            title!(
                "Markdown 表として貼り付け",
                "Paste as Markdown table",
                "粘贴为 Markdown 表格",
                "Markdown 표로 붙여넣기"
            ),
            "Ctrl+Shift+V",
            D::Paste,
        ),
        (
            "markdown.copyCsv",
            title!(
                "Markdown 表の表示値を CSV でコピー",
                "Copy Markdown table values as CSV",
                "将 Markdown 表格值复制为 CSV",
                "Markdown 표 값을 CSV로 복사"
            ),
            "",
            D::Copy(',', false),
        ),
        (
            "markdown.copyTsv",
            title!(
                "Markdown 表の表示値を TSV でコピー",
                "Copy Markdown table values as TSV",
                "将 Markdown 表格值复制为 TSV",
                "Markdown 표 값을 TSV로 복사"
            ),
            "",
            D::Copy('\t', false),
        ),
        (
            "markdown.copyCsvSource",
            title!(
                "Markdown 表の記法を CSV でコピー",
                "Copy Markdown table source as CSV",
                "将 Markdown 表格源文本复制为 CSV",
                "Markdown 표 원문을 CSV로 복사"
            ),
            "",
            D::Copy(',', true),
        ),
        (
            "markdown.copyTsvSource",
            title!(
                "Markdown 表の記法を TSV でコピー",
                "Copy Markdown table source as TSV",
                "将 Markdown 表格源文本复制为 TSV",
                "Markdown 표 원문을 TSV로 복사"
            ),
            "",
            D::Copy('\t', true),
        ),
    ] {
        add(id, name, "md", keys, Markdown(action));
    }
    add(
        "macro.toggle",
        title!(
            "マクロ欄の表示切替",
            "Toggle macro panel",
            "切换宏面板",
            "매크로 패널 전환"
        ),
        "",
        "Ctrl+Shift+M",
        Macro(M::Toggle),
    );
    add(
        "macro.record",
        title!(
            "マクロの記録開始・停止",
            "Start or stop macro recording",
            "开始或停止录制宏",
            "매크로 녹화 시작 또는 중지"
        ),
        "録画",
        "F6",
        Macro(M::Record),
    );
    add(
        "macro.play",
        title!("マクロを再生", "Play macro", "播放宏", "매크로 재생"),
        "実行",
        "F7",
        Macro(M::Play(false)),
    );
    add(
        "macro.untilEnd",
        title!(
            "マクロを末尾まで再生",
            "Play macro to end",
            "重复播放宏至文档末尾",
            "끝까지 매크로 재생"
        ),
        "繰り返し",
        "",
        Macro(M::Play(true)),
    );
    add(
        "app.palette",
        title!(
            "コマンドパレットを開く",
            "Open command palette",
            "打开命令面板",
            "명령 팔레트 열기"
        ),
        "",
        "Ctrl+Shift+P",
        Keyboard(K::Palette),
    );
    add(
        "app.keyboard",
        title!(
            "キーボード設定",
            "Keyboard settings",
            "键盘设置",
            "키보드 설정"
        ),
        "ショートカット キー割当 割り当て shortcut keymap 快捷键 键位 단축키 키 지정",
        "",
        Keyboard(K::Settings),
    );
    add(
        "session.recovery",
        title!(
            "復旧と未保存の文書",
            "Recovery and unsaved documents",
            "恢复与未保存的文档",
            "복구 및 저장하지 않은 문서"
        ),
        "全ウィンドウ 自動復元 救出 記録 recovery",
        "",
        Recovery,
    );
    add(
        "app.preferences",
        title!("設定を開く", "Open settings", "打开设置", "설정 열기"),
        "一般 外観 フォント 編集 文字コード 改行 初期化 保存 復元 言語 settings import export language font encoding 语言 字体 编码 导入 导出 언어 글꼴 인코딩 가져오기 내보내기 インポート エクスポート",
        "",
        Keyboard(K::Preferences(options_panel::Action::Open)),
    );
    add(
        "seere.open",
        title!(
            "seere で開く",
            "Open in seere",
            "用 seere 打开",
            "seere에서 열기"
        ),
        "外部アプリ 表 連携 open",
        "",
        Seere(seere::Action::Open),
    );
    add(
        "seere.selection",
        title!(
            "選択範囲を seere にコピー",
            "Copy selection to seere",
            "将选中内容复制到 seere",
            "선택 영역을 seere로 복사"
        ),
        "表 連携 copy selection",
        "",
        Seere(seere::Action::Selection),
    );
    use panes::Action as V;
    for (id, label, keys, action) in [
        (
            "view.splitRight",
            title!("左右に分割", "Split right", "左右拆分", "좌우 분할"),
            "Ctrl+Shift+J",
            V::Right,
        ),
        (
            "view.splitBelow",
            title!("上下に分割", "Split below", "上下拆分", "상하 분할"),
            "Ctrl+Shift+K",
            V::Below,
        ),
        (
            "view.focusOther",
            title!(
                "分割ペインの切替",
                "Switch split panes",
                "切换拆分窗格",
                "분할 창 전환"
            ),
            "F8",
            V::Focus,
        ),
        (
            "view.single",
            title!("分割を解除", "Remove split", "取消拆分", "분할 해제"),
            "Ctrl+Shift+U",
            V::Single,
        ),
        (
            "view.window",
            title!(
                "同じ文書を別窓で開く",
                "Open same document in separate window",
                "在独立窗口打开同一文档",
                "별도 창에서 같은 문서 열기"
            ),
            "Ctrl+Shift+N",
            V::Window,
        ),
        (
            "window.new",
            title!(
                "新規メモを別窓で開く",
                "New note in separate window",
                "在独立窗口中新建笔记",
                "별도 창에서 새 메모 작성"
            ),
            "",
            V::New,
        ),
    ] {
        add(id, label, "分割 ペイン ウィンドウ", keys, View(action));
    }
    for (i, entry) in entries.iter().enumerate() {
        let key = entry.key.map(|n| format!("Ctrl+{n}")).unwrap_or_default();
        add(
            &macro_id(&entry.name, &entry.steps),
            (
                &trf!(
                    "マクロ  ・  {}",
                    "Macro · {}",
                    "宏 · {}",
                    "매크로 · {}",
                    entry.name
                ),
                "マクロ Macro 宏 매크로",
            ),
            "再生",
            &key,
            Macro(M::Shortcut(i)),
        );
    }
    items
}

impl Editor {
    pub fn unavailable(&self, cmd: &Command, cx: &App) -> Option<&'static str> {
        use Command::*;
        use automation::Action as M;
        use md::Action as D;
        use workspace::Action as W;
        let m = &self.macros;
        if self.projection.is_some()
            && let Some(reason) = self.window_disabled(cmd, cx)
        {
            return Some(reason);
        }
        if self.keyboard.page == Some(keyboard::Page::Palette)
            && self.keyboard.from_side
            && let Some(tab) = self.side_tab()
        {
            match cmd {
                Undo | Redo => {
                    return tab
                        .file
                        .document()
                        .history_cursor(matches!(cmd, Redo))
                        .is_none()
                        .then_some(tr!("履歴なし", "No history", "无历史记录", "기록 없음"));
                }
                Source(..)
                | Save
                | SaveCopy
                | SaveUtf8
                | View(panes::Action::Window | panes::Action::Right | panes::Action::Below) => {
                    return None;
                }
                _ if panes::primary_command(cmd) => {
                    return Some(tr!(
                        "主画面から実行",
                        "Use the main window",
                        "请在主窗口执行",
                        "기본 창에서 실행"
                    ));
                }
                _ => (),
            }
        }
        let paged = self.tab().file.is_streamed();
        if m.recording
            && !matches!(
                cmd,
                Macro(M::Record)
                    | Find(_)
                    | Source(..)
                    | ToggleGuides(_)
                    | Save
                    | Workspace(W::Toolbar | W::Sidebar)
                    | Keyboard(keyboard::Action::Palette)
            )
        {
            return Some(tr!("記録中", "Recording", "正在录制", "녹화 중"));
        }
        match cmd {
            View(panes::Action::Single | panes::Action::Focus)
                if self.projection.is_none() && self.views.side().is_none() =>
            {
                Some(tr!(
                    "分割中のみ",
                    "Split view only",
                    "仅限拆分视图",
                    "분할 보기 전용"
                ))
            }
            Source("x" | "v", _)
                if self.keyboard.page == Some(keyboard::Page::Palette)
                    && self.keyboard.from_grid =>
            {
                Some(tr!(
                    "Enter でセルを開いてください",
                    "Press Enter to open the cell",
                    "按 Enter 打开单元格",
                    "Enter 키로 셀 열기"
                ))
            }
            Simple | TableHeader | TableLayout(_)
                if !matches!(self.tab().mode, Mode::Tsv | Mode::Csv) =>
            {
                Some(tr!(
                    "CSV・TSV 表示のみ",
                    "CSV/TSV only",
                    "仅限 CSV/TSV",
                    "CSV/TSV 전용"
                ))
            }
            Seere(_) if self.tab().simple => Some(tr!(
                "単純区切りを解除",
                "Turn off simple delimiters",
                "请关闭简单分隔模式",
                "단순 구분 끄기"
            )),
            Seere(_) if self.linking => Some(tr!(
                "seere と連携中",
                "Connecting to seere",
                "正在连接 seere",
                "seere 연결 중"
            )),
            Seere(_) if self.tab().loading.saving => {
                Some(tr!("保存中", "Saving", "正在保存", "저장 중"))
            }
            Seere(seere::Action::Open) if !self.doc().complete() => {
                Some(tr!("読み込み中", "Loading", "正在加载", "불러오는 중"))
            }
            Macro(M::Record | M::Shortcut(_)) if !m.recording && !m.pending.is_empty() => {
                Some(tr!(
                    "未保存の記録あり",
                    "Unsaved recording",
                    "有未保存的录制内容",
                    "저장하지 않은 녹화 있음"
                ))
            }
            Macro(M::Play(_)) if m.entry().is_none() && m.pending.is_empty() => Some(tr!(
                "マクロ未選択",
                "No macro selected",
                "未选择宏",
                "선택한 매크로 없음"
            )),
            Macro(M::Shortcut(_) | M::Play(_)) if self.doc().buffer().len() > 8 * 1024 * 1024 => {
                Some(tr!("8 MiB まで", "Up to 8 MiB", "最多 8 MiB", "최대 8 MiB"))
            }
            Macro(M::Record) if !m.recording && paged => Some(tr!(
                "通常文書のみ",
                "Standard documents only",
                "仅限普通文档",
                "일반 문서 전용"
            )),
            Macro(M::Play(_) | M::Shortcut(_)) | Save | SaveCopy | SaveUtf8
                if self.tab().loading.saving =>
            {
                Some(tr!("保存中", "Saving", "正在保存", "저장 중"))
            }
            Macro(M::Play(_) | M::Shortcut(_) | M::Record) | Save | SaveCopy | SaveUtf8
                if !self.doc().complete() =>
            {
                Some(tr!("読み込み中", "Loading", "正在加载", "불러오는 중"))
            }
            Macro(M::Play(_) | M::Shortcut(_) | M::Record)
                if !m.recording && !self.input.read(cx).plain_selection() =>
            {
                Some(tr!(
                    "複数選択中",
                    "Multiple selections",
                    "已选择多处",
                    "여러 영역 선택 중"
                ))
            }
            Source("up" | "down", _) | Find(find::Action::Open(find::Scope::Folder, _))
                if m.recording =>
            {
                Some(tr!("記録中", "Recording", "正在录制", "녹화 중"))
            }
            Source("home" | "end", true)
            | Show(Mode::Json | Mode::Jsonc | Mode::Jsonl | Mode::Ndjson | Mode::Markdown)
                if paged =>
            {
                Some(tr!(
                    "通常文書のみ",
                    "Standard documents only",
                    "仅限普通文档",
                    "일반 문서 전용"
                ))
            }
            Keyboard(keyboard::Action::Line) if !paged && !self.input.read(cx).measured() => {
                Some(tr!(
                    "行を計測中",
                    "Counting lines",
                    "正在统计行数",
                    "줄 수 계산 중"
                ))
            }
            Undo | Redo
                if self.projection.is_none()
                    && self.doc().history_cursor(matches!(cmd, Redo)).is_none() =>
            {
                Some(tr!("履歴なし", "No history", "无历史记录", "기록 없음"))
            }
            Cycle(_) if self.projection.is_none() && self.next_tab(true) == self.active => {
                Some(tr!(
                    "タブが1つ",
                    "Only one tab",
                    "仅有一个标签页",
                    "탭이 하나뿐입니다"
                ))
            }
            Workspace(W::Reopen)
                if self.projection.is_none() && self.workspace.closed.is_empty() =>
            {
                Some(tr!("履歴なし", "No history", "无历史记录", "기록 없음"))
            }
            Workspace(W::Reveal | W::CopyPath) | Files(operations::Action::Current)
                if self.current_path(cx).is_none() =>
            {
                Some(tr!("未保存", "Unsaved", "未保存", "저장하지 않음"))
            }
            Format(_) | Json(_) if self.tab().mode.dialect().is_none() => Some(tr!(
                "JSON 表示のみ",
                "JSON view only",
                "仅限 JSON 视图",
                "JSON 보기 전용"
            )),
            Format(true) if self.tab().mode.dialect().is_some_and(json::Dialect::lines) => {
                Some(tr!(
                    "1行1レコードのため整形不可",
                    "One record per line",
                    "每行一条记录，无法格式化",
                    "한 줄에 한 레코드만 허용"
                ))
            }
            Json(tree::Action::CopyPath | tree::Action::Edit) if self.json_node().is_none() => {
                Some(tr!(
                    "値を選択してください",
                    "Select a value",
                    "请选择值",
                    "값 선택"
                ))
            }
            Json(tree::Action::Issue(_))
                if self
                    .tree
                    .index
                    .as_ref()
                    .is_none_or(|t| t.data.issues.is_empty()) =>
            {
                Some(tr!("診断なし", "No issues", "无诊断信息", "문제 없음"))
            }
            Source(..) if self.tree_only() => Some(tr!(
                "原文を表示してください",
                "Show the source",
                "请显示源文本",
                "원문 표시"
            )),
            Source(key, _) if *key != "c" && self.table_only() => Some(tr!(
                "原文を表示してください",
                "Show the source",
                "请显示源文本",
                "원문 표시"
            )),
            Source(key, _)
                if *key != "c"
                    && self.keyboard.page == Some(keyboard::Page::Palette)
                    && self.keyboard.from_tree =>
            {
                Some(tr!(
                    "Esc で原文に戻ってください",
                    "Press Esc to return to source",
                    "按 Esc 返回源文本",
                    "Esc 키로 원문으로 돌아가기"
                ))
            }
            Macro(M::Record | M::Play(_) | M::Shortcut(_))
                if self.preview_only() || self.tree_only() || self.table_only() =>
            {
                Some(tr!(
                    "原文を表示してください",
                    "Show the source",
                    "请显示源文本",
                    "원문 표시"
                ))
            }
            Markdown(_) if self.tab().mode != Mode::Markdown => Some(tr!(
                "Markdown のみ",
                "Markdown only",
                "仅限 Markdown",
                "Markdown 전용"
            )),
            Markdown(D::Edit(_) | D::Paste | D::Copy(..)) | Source(..) if self.preview_only() => {
                Some(tr!(
                    "原文または分割表示で操作してください",
                    "Use source or split view",
                    "请使用源文本或拆分视图",
                    "원문 또는 분할 보기 사용"
                ))
            }
            Find(find::Action::Step(_)) if !self.find.visible => Some(tr!(
                "検索欄を開く",
                "Open search",
                "打开搜索栏",
                "검색창 열기"
            )),
            _ => None,
        }
    }
}
