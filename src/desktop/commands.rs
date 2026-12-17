//! Single catalogue for dispatch, shortcut preferences and command search.
use super::*;
use sha2::{Digest, Sha256};

pub struct Item {
    pub id: String,
    pub name: String,
    aliases: &'static str,
    pub defaults: Vec<String>,
    pub command: Command,
}

impl Item {
    pub fn matches(&self, words: &str, keys: &[String]) -> bool {
        let haystack = format!(
            "{} {} {} {} {}",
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

pub fn catalog(entries: &[macro_store::Entry]) -> Vec<Item> {
    use Command::*;
    use automation::Action as M;
    use find::{Action as F, Scope};
    use input::Toggle as T;
    use keyboard::Action as K;
    use workspace::Action as W;
    let mut items = Vec::new();
    let mut add = |id: &str, name: &str, aliases, keys: &str, command| {
        items.push(Item {
            id: id.into(),
            name: name.into(),
            aliases,
            defaults: keys.split_whitespace().map(str::to_owned).collect(),
            command,
        });
    };
    add("file.new", "新規文書", "作成", "Ctrl+N", New);
    add("file.open", "ファイルを開く", "読込", "Ctrl+O", Open);
    add("file.save", "上書き保存", "保存", "Ctrl+S", Save);
    add(
        "file.saveAs",
        "名前を付けて保存",
        "別名 保存先",
        "Ctrl+Shift+S",
        SaveCopy,
    );
    add(
        "file.utf8",
        "UTF-8（BOM なし）で別名保存",
        "文字コード",
        "",
        SaveUtf8,
    );
    add(
        "folder.add",
        "フォルダを追加",
        "開く",
        "Ctrl+Shift+O",
        Workspace(W::Add),
    );
    add("tab.close", "タブを閉じる", "", "Ctrl+W", CloseTab);
    add(
        "tab.reopen",
        "閉じたタブを開き直す",
        "復元",
        "Ctrl+Shift+T",
        Workspace(W::Reopen),
    );
    add(
        "tab.pin",
        "タブの固定を切替",
        "ピン",
        "Ctrl+P",
        Workspace(W::Pin),
    );
    add("tab.next", "次のタブ", "", "Ctrl+Tab", Cycle(true));
    add(
        "tab.previous",
        "前のタブ",
        "",
        "Ctrl+Shift+Tab",
        Cycle(false),
    );
    add(
        "file.reveal",
        "ツリーで現在のファイルを表示",
        "フォルダ 位置",
        "",
        Workspace(W::Reveal),
    );
    add(
        "file.copyPath",
        "ファイルのパスをコピー",
        "",
        "",
        Workspace(W::CopyPath),
    );
    add(
        "folder.refresh",
        "フォルダツリーを更新",
        "再読込",
        "",
        Workspace(W::Refresh),
    );
    add(
        "file.actions",
        "現在のファイルを操作",
        "複製 名前変更 ごみ箱 フルパス 場所を開く",
        "",
        Files(operations::Action::Current),
    );
    add("edit.undo", "元に戻す", "取消", "Ctrl+Z", Undo);
    add(
        "edit.redo",
        "やり直す",
        "再実行",
        "Ctrl+Y Ctrl+Shift+Z",
        Redo,
    );
    add(
        "edit.selectAll",
        "すべて選択",
        "全選択",
        "Ctrl+A",
        Source("a", false),
    );
    add("edit.copy", "コピー", "", "Ctrl+C", Source("c", false));
    add("edit.cut", "切り取り", "", "Ctrl+X", Source("x", false));
    add(
        "edit.paste",
        "貼り付け",
        "ペースト",
        "Ctrl+V",
        Source("v", false),
    );
    add(
        "edit.cursorUp",
        "上にカーソルを追加",
        "複数",
        "Ctrl+Alt+Up",
        Source("up", false),
    );
    add(
        "edit.cursorDown",
        "下にカーソルを追加",
        "複数",
        "Ctrl+Alt+Down",
        Source("down", false),
    );
    add(
        "edit.first",
        "文書の先頭へ移動",
        "",
        "Ctrl+Home",
        Source("home", false),
    );
    add(
        "edit.last",
        "文書の末尾へ移動",
        "",
        "Ctrl+End",
        Source("end", false),
    );
    add(
        "edit.selectFirst",
        "文書の先頭まで選択",
        "",
        "Ctrl+Shift+Home",
        Source("home", true),
    );
    add(
        "edit.selectLast",
        "文書の末尾まで選択",
        "",
        "Ctrl+Shift+End",
        Source("end", true),
    );
    add(
        "search.find",
        "文書内を検索",
        "",
        "Ctrl+F",
        Find(F::Open(Scope::Document, false)),
    );
    add(
        "search.replace",
        "検索と置換",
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
        "Grep ・ フォルダ内を検索",
        "ファイル",
        "Ctrl+Shift+F",
        Find(F::Open(Scope::Folder, false)),
    );
    add(
        "search.next",
        "次の検索結果へ",
        "",
        "F3",
        Find(F::Step(true)),
    );
    add(
        "search.previous",
        "前の検索結果へ",
        "",
        "Shift+F3",
        Find(F::Step(false)),
    );
    add(
        "edit.gotoLine",
        "指定行へ移動",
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
        "サイドバーの表示切替",
        "フォルダ",
        "Ctrl+B",
        Workspace(W::Sidebar),
    );
    add(
        "view.toolbar",
        "ツールバーの表示切替",
        "",
        "Ctrl+Shift+B",
        Workspace(W::Toolbar),
    );
    add(
        "view.display",
        "原文の表示設定",
        "空白 改行 記号",
        "Ctrl+,",
        Display,
    );
    add(
        "view.margin",
        "行番号・行文字数の表示切替",
        "バイト数",
        "",
        ToggleGuides(T::Margin),
    );
    add(
        "view.ruler",
        "ルーラーの表示切替",
        "",
        "",
        ToggleGuides(T::Ruler),
    );
    add(
        "view.marks",
        "空白記号の表示切替",
        "タブ 改行",
        "",
        ToggleGuides(T::Marks),
    );
    add(
        "view.guide",
        "桁ガイドの表示切替",
        "",
        "",
        ToggleGuides(T::Guide),
    );
    add(
        "view.text",
        "原文のみ表示",
        "テキスト",
        "",
        Show(Mode::Text),
    );
    add(
        "table.simple",
        "単純区切りを切替",
        "引用符 CSV TSV",
        "",
        Simple,
    );
    add(
        "table.header",
        "表の見出しを切替",
        "先頭行 CSV TSV",
        "",
        TableHeader,
    );
    add("view.csv", "CSV 表を表示", "カンマ", "", Show(Mode::Csv));
    add("view.tsv", "TSV 表を表示", "タブ", "", Show(Mode::Tsv));
    use super::TableLayout as TL;
    for (id, label, layout) in [
        ("table.source", "CSV・TSV 原文のみ", TL::Source),
        ("table.split", "CSV・TSV 分割表示", TL::Split),
        ("table.table", "CSV・TSV 表のみ", TL::Table),
    ] {
        add(id, label, "表", "", TableLayout(layout));
    }
    add(
        "view.json",
        "JSON ツリーを表示",
        "構造",
        "",
        Show(Mode::Json),
    );
    add(
        "view.markdown",
        "Markdown プレビューを表示",
        "",
        "",
        Show(Mode::Markdown),
    );
    use tree::{Action as J, Layout as JL};
    for (id, name, cmd) in [
        ("view.jsonc", "JSONC に切替", Show(Mode::Jsonc)),
        ("view.jsonl", "JSONL に切替", Show(Mode::Jsonl)),
        ("view.ndjson", "NDJSON に切替", Show(Mode::Ndjson)),
        ("json.source", "JSON 原文のみ", Json(J::Layout(JL::Source))),
        ("json.split", "JSON 分割表示", Json(J::Layout(JL::Split))),
        ("json.tree", "JSON ツリーのみ", Json(J::Layout(JL::Tree))),
        ("json.copyPath", "JSON パスをコピー", Json(J::CopyPath)),
        ("json.edit", "JSON 値を編集", Json(J::Edit)),
        ("json.issue", "JSON 診断位置へ移動", Json(J::Issue(false))),
        (
            "json.nextIssue",
            "JSON 次の診断へ移動",
            Json(J::Issue(true)),
        ),
        ("json.expand", "JSON ツリーをすべて展開", Json(J::Expand)),
    ] {
        add(id, name, "JSON", "", cmd);
    }
    add("json.format", "JSON を整形", "インデント", "", Format(true));
    add("json.minify", "JSON を圧縮", "", "", Format(false));
    use md::{Action as D, Layout as L};
    use nisaba::markdown::edit::Action as E;
    for (id, name, keys, action) in [
        (
            "markdown.heading",
            "Markdown 見出しの階層を変更",
            "",
            D::Edit(E::Heading),
        ),
        (
            "markdown.task",
            "Markdown チェック項目を追加・切替",
            "",
            D::Edit(E::Task),
        ),
        ("markdown.bold", "Markdown 太字", "", D::Edit(E::Bold)),
        ("markdown.italic", "Markdown 斜体", "", D::Edit(E::Italic)),
        (
            "markdown.strike",
            "Markdown 取り消し線",
            "",
            D::Edit(E::Strike),
        ),
        (
            "markdown.code",
            "Markdown インラインコード",
            "",
            D::Edit(E::Code),
        ),
        (
            "markdown.link",
            "Markdown リンクを挿入",
            "",
            D::Edit(E::Link),
        ),
        (
            "markdown.image",
            "Markdown 画像を挿入",
            "",
            D::Edit(E::Image),
        ),
        (
            "markdown.indent",
            "Markdown インデントを増やす",
            "",
            D::Edit(E::Indent),
        ),
        (
            "markdown.outdent",
            "Markdown インデントを減らす",
            "",
            D::Edit(E::Outdent),
        ),
        (
            "markdown.source",
            "Markdown 原文のみ",
            "",
            D::Layout(L::Source),
        ),
        (
            "markdown.split",
            "Markdown 分割表示",
            "",
            D::Layout(L::Split),
        ),
        (
            "markdown.preview",
            "Markdown プレビューのみ",
            "",
            D::Layout(L::Preview),
        ),
        (
            "markdown.inline",
            "Markdown インライン表示",
            "",
            D::Layout(L::Inline),
        ),
        (
            "markdown.outline",
            "Markdown アウトラインを切替",
            "",
            D::Outline,
        ),
        (
            "markdown.refresh",
            "Markdown プレビューを更新",
            "",
            D::Refresh,
        ),
        ("markdown.auto", "Markdown 自動更新に戻す", "", D::Automatic),
        (
            "markdown.pasteTable",
            "Markdown 表として貼り付け",
            "Ctrl+Shift+V",
            D::Paste,
        ),
        (
            "markdown.copyCsv",
            "Markdown 表の表示値を CSV でコピー",
            "",
            D::Copy(',', false),
        ),
        (
            "markdown.copyTsv",
            "Markdown 表の表示値を TSV でコピー",
            "",
            D::Copy('\t', false),
        ),
        (
            "markdown.copyCsvSource",
            "Markdown 表の記法を CSV でコピー",
            "",
            D::Copy(',', true),
        ),
        (
            "markdown.copyTsvSource",
            "Markdown 表の記法を TSV でコピー",
            "",
            D::Copy('\t', true),
        ),
    ] {
        add(id, name, "md", keys, Markdown(action));
    }
    add(
        "macro.toggle",
        "マクロ欄の表示切替",
        "",
        "Ctrl+Shift+M",
        Macro(M::Toggle),
    );
    add(
        "macro.record",
        "マクロの記録開始・停止",
        "録画",
        "F6",
        Macro(M::Record),
    );
    add(
        "macro.play",
        "マクロを再生",
        "実行",
        "F7",
        Macro(M::Play(false)),
    );
    add(
        "macro.untilEnd",
        "マクロを末尾まで再生",
        "繰り返し",
        "",
        Macro(M::Play(true)),
    );
    add(
        "app.palette",
        "コマンドパレットを開く",
        "",
        "Ctrl+Shift+P",
        Keyboard(K::Palette),
    );
    add(
        "app.keyboard",
        "キーボード設定",
        "ショートカット キー割当 割り当て shortcut keymap",
        "",
        Keyboard(K::Settings),
    );
    add(
        "session.recovery",
        "復旧と未保存の文書",
        "全ウィンドウ 自動復元 救出 記録 recovery",
        "",
        Recovery,
    );
    add(
        "app.preferences",
        "設定を開く",
        "一般 外観 フォント 編集 文字コード 改行 初期化 保存 復元 settings import export インポート エクスポート",
        "",
        Keyboard(K::Preferences(options_panel::Action::Open)),
    );
    add(
        "seere.open",
        "seere で開く",
        "外部アプリ 表 連携 open",
        "",
        Seere(seere::Action::Open),
    );
    add(
        "seere.selection",
        "選択範囲を seere にコピー",
        "表 連携 copy selection",
        "",
        Seere(seere::Action::Selection),
    );
    use panes::Action as V;
    for (id, label, keys, action) in [
        ("view.splitRight", "左右に分割", "Ctrl+Shift+J", V::Right),
        ("view.splitBelow", "上下に分割", "Ctrl+Shift+K", V::Below),
        ("view.focusOther", "分割ペインの切替", "F8", V::Focus),
        ("view.single", "分割を解除", "Ctrl+Shift+U", V::Single),
        (
            "view.window",
            "同じ文書を別窓で開く",
            "Ctrl+Shift+N",
            V::Window,
        ),
        ("window.new", "新規メモを別窓で開く", "", V::New),
    ] {
        add(id, label, "分割 ペイン ウィンドウ", keys, View(action));
    }
    for (i, entry) in entries.iter().enumerate() {
        let key = entry.key.map(|n| format!("Ctrl+{n}")).unwrap_or_default();
        add(
            &macro_id(&entry.name, &entry.steps),
            &format!("マクロ  ・  {}", entry.name),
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
                        .then_some("履歴なし");
                }
                Source(..)
                | Save
                | SaveCopy
                | SaveUtf8
                | View(panes::Action::Window | panes::Action::Right | panes::Action::Below) => {
                    return None;
                }
                _ if panes::primary_command(cmd) => return Some("主画面から実行"),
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
            return Some("記録中");
        }
        match cmd {
            View(panes::Action::Single | panes::Action::Focus)
                if self.projection.is_none() && self.views.side().is_none() =>
            {
                Some("分割中のみ")
            }
            Source("x" | "v", _)
                if self.keyboard.page == Some(keyboard::Page::Palette)
                    && self.keyboard.from_grid =>
            {
                Some("Enter でセルを開いてください")
            }
            Simple | TableHeader | TableLayout(_)
                if !matches!(self.tab().mode, Mode::Tsv | Mode::Csv) =>
            {
                Some("CSV・TSV 表示のみ")
            }
            Seere(_) if self.tab().simple => Some("単純区切りを解除"),
            Seere(_) if self.linking => Some("seere と連携中"),
            Seere(_) if self.tab().loading.saving => Some("保存中"),
            Seere(seere::Action::Open) if !self.doc().complete() => Some("読み込み中"),
            Macro(M::Record | M::Shortcut(_)) if !m.recording && !m.pending.is_empty() => {
                Some("未保存の記録あり")
            }
            Macro(M::Play(_)) if m.entry().is_none() && m.pending.is_empty() => {
                Some("マクロ未選択")
            }
            Macro(M::Shortcut(_) | M::Play(_)) if self.doc().buffer().len() > 8 * 1024 * 1024 => {
                Some("8 MiB まで")
            }
            Macro(M::Record) if !m.recording && paged => Some("通常文書のみ"),
            Macro(M::Play(_) | M::Shortcut(_)) | Save | SaveCopy | SaveUtf8
                if self.tab().loading.saving =>
            {
                Some("保存中")
            }
            Macro(M::Play(_) | M::Shortcut(_) | M::Record) | Save | SaveCopy | SaveUtf8
                if !self.doc().complete() =>
            {
                Some("読み込み中")
            }
            Macro(M::Play(_) | M::Shortcut(_) | M::Record)
                if !m.recording && !self.input.read(cx).plain_selection() =>
            {
                Some("複数選択中")
            }
            Source("up" | "down", _) | Find(find::Action::Open(find::Scope::Folder, _))
                if m.recording =>
            {
                Some("記録中")
            }
            Source("home" | "end", true)
            | Show(Mode::Json | Mode::Jsonc | Mode::Jsonl | Mode::Ndjson | Mode::Markdown)
            | Keyboard(keyboard::Action::Line)
                if paged =>
            {
                Some("通常文書のみ")
            }
            Keyboard(keyboard::Action::Line) if !self.input.read(cx).measured() => {
                Some("行を計測中")
            }
            Undo | Redo
                if self.projection.is_none()
                    && self.doc().history_cursor(matches!(cmd, Redo)).is_none() =>
            {
                Some("履歴なし")
            }
            Cycle(_) if self.projection.is_none() && self.next_tab(true) == self.active => {
                Some("タブが1つ")
            }
            Workspace(W::Reopen)
                if self.projection.is_none() && self.workspace.closed.is_empty() =>
            {
                Some("履歴なし")
            }
            Workspace(W::Reveal | W::CopyPath) | Files(operations::Action::Current)
                if self.current_path(cx).is_none() =>
            {
                Some("未保存")
            }
            Format(_) | Json(_) if self.tab().mode.dialect().is_none() => Some("JSON 表示のみ"),
            Format(true) if self.tab().mode.dialect().is_some_and(json::Dialect::lines) => {
                Some("1行1レコードのため整形不可")
            }
            Json(tree::Action::CopyPath | tree::Action::Edit) if self.json_node().is_none() => {
                Some("値を選択してください")
            }
            Json(tree::Action::Issue(_))
                if self
                    .tree
                    .index
                    .as_ref()
                    .is_none_or(|t| t.data.issues.is_empty()) =>
            {
                Some("診断なし")
            }
            Source(..) if self.tree_only() => Some("原文を表示してください"),
            Source(key, _) if *key != "c" && self.table_only() => Some("原文を表示してください"),
            Source(key, _)
                if *key != "c"
                    && self.keyboard.page == Some(keyboard::Page::Palette)
                    && self.keyboard.from_tree =>
            {
                Some("Esc で原文に戻ってください")
            }
            Macro(M::Record | M::Play(_) | M::Shortcut(_))
                if self.preview_only() || self.tree_only() || self.table_only() =>
            {
                Some("原文を表示してください")
            }
            Markdown(_) if self.tab().mode != Mode::Markdown => Some("Markdown のみ"),
            Markdown(D::Edit(_) | D::Paste | D::Copy(..)) | Source(..) if self.preview_only() => {
                Some("原文または分割表示で操作してください")
            }
            Find(find::Action::Step(_)) if !self.find.visible => Some("検索欄を開く"),
            _ => None,
        }
    }
}
