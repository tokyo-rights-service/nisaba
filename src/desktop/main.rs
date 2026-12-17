//! GPUI interaction probe. The editor widget mirrors a single revision. Only
//! committed changes are sent to the shared document, never IME pre-edit text.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
#[macro_use]
extern crate nisaba;
mod automation;
mod bridge;
mod language;
mod scrollbar;
mod seere;

fn bridge_hmac(key: &[u8], data: &[u8]) -> [u8; 32] {
    use hmac::{Hmac, KeyInit, Mac};
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().into()
}
mod chrome;
mod commands;
mod external;
mod file_ops;
mod find;
mod find_scan;
mod folders;
mod grep;
mod icons;
mod input;
mod key_store;
mod keyboard;
mod keymap;
mod loading;
mod macro_store;
mod md;
mod metrics;
mod operations;
mod options_panel;
mod pages;
mod panes;
mod placement;
mod preferences;
mod session;
mod settings;
mod theme;
mod tree;
mod view;
mod workspace;

use anyhow::{Context as _, Result, ensure};
use gpui::{Context, prelude::*, *};
use input::{Changed, Input, ViewState};
use nisaba::{
    codec::{Charset, Codec},
    delimited,
    document::{Document, Revision},
    json, markdown,
    storage::FileSession,
};
use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

const UTF8: Codec = Codec {
    charset: Charset::Utf8,
    bom: false,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Mode {
    #[default]
    Text,
    Tsv,
    Csv,
    Markdown,
    Json,
    Jsonc,
    Jsonl,
    Ndjson,
}
impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::Text => tr!("原文", "Source", "源文本", "원문"),
            Self::Tsv => "TSV",
            Self::Csv => "CSV",
            Self::Markdown => "Markdown",
            Self::Json => "JSON",
            Self::Jsonc => "JSONC",
            Self::Jsonl => "JSONL",
            Self::Ndjson => "NDJSON",
        }
    }
    fn for_path(path: &Path) -> Self {
        match path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "tsv" => Self::Tsv,
            "csv" => Self::Csv,
            "md" | "markdown" => Self::Markdown,
            "json" => Self::Json,
            "jsonc" => Self::Jsonc,
            "jsonl" => Self::Jsonl,
            "ndjson" => Self::Ndjson,
            _ => Self::Text,
        }
    }
    // Only newly opened files use the sample. Restored views, manual choices
    // and seere transfers already have an explicit mode.
    fn for_open(path: &Path, file: &FileSession) -> Self {
        let mode = Self::for_path(path);
        if file.is_streamed() && mode.structured() {
            return Self::Text;
        }
        if path
            .extension()
            .is_some_and(|ext| !ext.eq_ignore_ascii_case("txt"))
        {
            return mode;
        }
        let doc = file.document();
        let buffer = doc.buffer();
        let mut end = buffer.len().min(64 * 1024);
        while !buffer.is_char_boundary(end) {
            end -= 1;
        }
        let Ok(sample) = buffer.slice(0..end) else {
            return mode;
        };
        match delimited::detect_delimiter(&sample.text(), doc.complete() && end == buffer.len()) {
            Some(',') => Self::Csv,
            Some('\t') => Self::Tsv,
            _ => mode,
        }
    }

    fn delimiter(self) -> char {
        if self == Self::Csv { ',' } else { '\t' }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum TableLayout {
    Source,
    #[default]
    Split,
    Table,
}

struct Tab {
    views: panes::Saved,
    md: md::Settings,
    tree: tree::Settings,
    table_layout: TableLayout,
    format_split: view::FormatSplit,
    simple: bool,
    // None follows editor preferences, zero explicitly means no header.
    linked_header: Option<usize>,
    linked_empty: Option<(Revision, usize, char, u64, usize)>,
    crlf: bool,
    pinned: bool,
    page: Range<usize>,
    loading: loading::Loading,
    file: FileSession,
    mode: Mode,
    selection: ViewState,
    rescued: Option<String>,
}
impl Tab {
    #[cfg(test)]
    fn blank() -> Self {
        Self::configured(&preferences::Options::default())
    }
    fn configured(opts: &preferences::Options) -> Self {
        let mut tab = Self::opened(
            FileSession::draft(Document::new(""), opts.encoding.codec()),
            opts.mode,
        );
        tab.crlf = opts.crlf;
        tab
    }
    fn opened(file: FileSession, mode: Mode) -> Self {
        Self {
            views: Default::default(),
            md: Default::default(),
            tree: Default::default(),
            table_layout: Default::default(),
            format_split: Default::default(),
            simple: false,
            linked_header: None,
            linked_empty: None,
            crlf: cfg!(windows),
            pinned: false,
            page: 0..0,
            loading: Default::default(),
            file,
            mode,
            selection: ViewState::default(),
            rescued: None,
        }
    }
    fn history(&mut self, redo: bool) {
        let doc = self.file.document_mut();
        if let Some(at) = doc.history_cursor(redo) {
            if redo {
                doc.redo();
            } else {
                doc.undo();
            }
            self.selection = ViewState::select(at, at);
            if self.file.is_streamed() {
                self.loading.index.invalidate(0);
                self.page = 0..0;
            }
        }
    }
    fn title(&self) -> String {
        self.title_data().to_string()
    }

    fn title_data(&self) -> TabTitle {
        if let Some(name) = &self.rescued {
            return TabTitle::Recovered(name.clone());
        }
        self.file
            .path()
            .and_then(Path::file_name)
            .map_or(TabTitle::Untitled, |name| {
                TabTitle::File(name.to_string_lossy().into_owned())
            })
    }
}

// Retain the original name separately from any translated label. A real file
// can have exactly the same name as the default title in any language.
enum TabTitle {
    File(String),
    Recovered(String),
    Untitled,
}

impl std::fmt::Display for TabTitle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::File(name) => f.write_str(name),
            Self::Untitled => f.write_str(tr!("新規メモ", "New note", "新建笔记", "새 메모")),
            Self::Recovered(n) => f.write_str(&trf!(
                "救出・{n}",
                "Recovered · {n}",
                "已恢复 · {n}",
                "복구됨 · {n}"
            )),
        }
    }
}

#[derive(Clone)]
enum Target {
    Cell(usize, usize),
    Token(Box<json::Node>, json::Kind),
}
struct Draft {
    cell_line: Option<u64>,
    target: Target,
    version: Revision,
    label: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Confirm {
    Quit,
    Tab(Revision),
}

enum Panel {
    Recovery,
    Markdown(md::Paste),
    Views,
    Seere(seere::Plan),
    Existing(Revision),
    Display,
    Paste(input::PasteRequest),
}

struct Editor {
    ui_language: nisaba::i18n::Language,
    menu: chrome::State,
    projection: Option<panes::Projection>,
    views: panes::Hub,
    linking: bool,
    preferences: options_panel::Panel,
    keyboard: keyboard::Keyboard,
    macros: automation::Controls,
    find: find::Find,
    panel: Option<Panel>,
    file_menu: Option<operations::Menu>,
    file_name: Entity<Input>,
    file_focus: FocusHandle,
    restore_focus: bool,
    workspace: workspace::Workspace,
    filter: Entity<Input>,
    tabs: Vec<Tab>,
    active: usize,
    input: Entity<Input>,
    draft: Option<Draft>,
    notice: String,
    retry: std::collections::VecDeque<PathBuf>,
    preview: md::Preview,
    tree: tree::Tree,
    rows: Option<pages::Rows>,
    row_scan: Option<Task<()>>,
    grid_scroll: UniformListScrollHandle,
    grid_cursor: Option<(usize, usize, usize)>,
    grid: view::Grid,
    footer_state: Option<(usize, usize, bool, bool, usize)>,
    artwork: Arc<Image>,
    confirm: Option<Confirm>,
    recovery: session::Autosave,
    normal: placement::Normal,
    save_bounds: Option<Task<()>>,
}

#[derive(Clone)]
enum Command {
    Recovery,
    RecordSession,
    ShowUnsaved(Revision),
    Seere(seere::Action),
    Keyboard(keyboard::Action),
    Source(&'static str, bool),
    Cycle(bool),
    Macro(automation::Action),
    Find(find::Action),
    Display,
    DismissPanel,
    PasteAll,
    ToggleGuides(input::Toggle),
    Files(operations::Action),
    Workspace(workspace::Action),
    View(panes::Action),
    Navigate(pages::Move),
    MainWindow,
    SidePage(Option<pages::Move>),
    ToggleRead,
    New,
    Open,
    Retry(Charset),
    Save,
    SaveCopy,
    SaveUtf8,
    Tab(usize),
    Show(Mode),
    TableLayout(TableLayout),
    Simple,
    TableHeader,
    Undo,
    Redo,
    Edit(Target),
    Apply,
    Cancel,
    Format(bool),
    Json(tree::Action),
    JsonType(json::Kind),
    Markdown(md::Action),
    CloseTab,
    CloseLabel(Revision),
    DiscardTab(Revision),
    KeepAndQuit,
    DiscardAndQuit,
    CancelQuit,
    Dismiss,
}

fn difference<'a>(old: &str, new: &'a str) -> (Range<usize>, &'a str) {
    let common = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let start = old.floor_char_boundary(common);
    let same_end = old[start..]
        .bytes()
        .rev()
        .zip(new[start..].bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let end = old.ceil_char_boundary(old.len() - same_end);
    (start..end, &new[start..new.len() - (old.len() - end)])
}

impl Editor {
    fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }
    fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }
    fn doc(&self) -> &Document {
        self.tab().file.document()
    }
    fn doc_mut(&mut self) -> &mut Document {
        self.tab_mut().file.document_mut()
    }

    fn new(settings: settings::Settings, cx: &mut Context<Self>) -> Self {
        let input = cx.new(Input::new);
        let initial = Tab::configured(&settings.options);
        input.update(cx, |w, _| *w.settings_mut() = settings);
        let filter = cx.new(Input::filter);
        cx.subscribe(&filter, |app: &mut Self, widget, &Changed, cx| {
            app.workspace.filter(widget.read(cx).text());
            cx.notify();
        })
        .detach();
        cx.subscribe(&input, |app: &mut Self, _, event: &input::Recorded, cx| {
            if app.macros.recording && app.draft.is_none() {
                match event {
                    input::Recorded::Command(step) => app.capture_step(step.clone(), cx),
                    input::Recorded::Unsupported => {
                        app.stop_recording(tr!("入力を相対位置に変換できないため記録を停止しました", "Recording stopped because input could not be mapped to a relative position", "无法将输入转换为相对位置，已停止录制", "입력을 상대 위치로 변환할 수 없어 기록을 중지했습니다"), cx)
                    }
                }
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&input, |app: &mut Self, _, event: &input::Scrolled, cx| {
            app.scroll_markdown(event.0, cx);
        })
        .detach();
        Self::watch_paging(&input, cx);
        let mut previous_view = None;
        cx.observe(&input, move |app: &mut Self, input, cx| {
            let widget = input.read(cx);
            let state = widget.state();
            if app.draft.is_none()
                && let Some((rev, at, _, _, _)) = app.tab().linked_empty
                && (state.head != state.anchor
                    || state.head + app.tab().visible().start != at
                    || rev != app.doc().revision())
            {
                app.tab_mut().linked_empty = None;
            }
            let current = (
                state.head,
                state.anchor,
                widget.composing(),
                widget.measured(),
                widget.selection_count(),
            );
            if app.footer_state != Some(current) || widget.text().is_empty() {
                if app.footer_state.is_none_or(|prev| prev.0 != state.head) {
                    app.follow_markdown(state.head);
                }
                app.follow_json(state);
                app.footer_state = Some(current);
                cx.notify()
            }
            let position = (state.anchor, state.head, state.scroll);
            if previous_view
                .replace(position)
                .is_some_and(|old| old != position)
                && app.draft.is_none()
                && app.projection.is_none()
            {
                app.schedule(cx);
            }
        })
        .detach();
        cx.subscribe(&input, |app, _, request: &input::PasteRequest, cx| {
            if app.file_menu.is_none() && app.panel.is_none() && app.draft.is_none() {
                app.notice.clear();
                app.confirm = None;
                app.panel = Some(Panel::Paste(request.clone()));
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&input, |app, widget, &Changed, cx| {
            app.confirm = None;
            if app.draft.is_none() {
                let input = widget.read(cx);
                if let Err(e) = app.tab_mut().update_page(input.text(), input.state()) {
                    if app.macros.recording {
                        app.stop_recording(
                            tr!(
                                "原文を更新できないため記録を停止しました",
                                "Recording stopped because the source could not be updated",
                                "无法更新源文本，已停止录制",
                                "원문을 업데이트할 수 없어 기록을 중지했습니다"
                            ),
                            cx,
                        );
                    }
                    app.notice = e.to_string();
                    app.sync(cx);
                } else if app.tab().file.is_streamed() && app.tab().page.len() > 2 * pages::BLOCK {
                    app.sync(cx);
                } else {
                    app.refresh_preview(cx);
                    app.refresh_json(cx);
                    app.refresh_find(cx);
                }
                app.schedule(cx);
            }
            cx.notify()
        })
        .detach();
        cx.observe_self(|app: &mut Self, cx| app.sync_views(cx))
            .detach();
        let artwork = icons::artwork();
        Self::with_input(initial, input, filter, artwork, None, cx)
    }

    fn with_input(
        initial: Tab,
        input: Entity<Input>,
        filter: Entity<Input>,
        artwork: Arc<Image>,
        projection: Option<panes::Projection>,
        cx: &mut Context<Self>,
    ) -> Self {
        let primary = projection.is_none();
        let macros = automation::Controls::new(primary, cx);
        Self {
            ui_language: nisaba::i18n::language(),
            projection,
            views: Default::default(),
            preferences: Default::default(),
            menu: Default::default(),
            keyboard: keyboard::Keyboard::new(&macros, primary, cx),
            panel: None,
            find: find::Find::new(cx),
            macros,
            file_menu: None,
            file_name: cx.new(Input::filter),
            file_focus: cx.focus_handle(),
            restore_focus: false,
            workspace: Default::default(),
            filter,
            tabs: vec![initial],
            active: 0,
            input,
            draft: None,
            notice: String::new(),
            retry: Default::default(),
            preview: md::Preview::new(cx),
            tree: tree::Tree::new(cx),
            rows: Some(pages::Rows::default()),
            row_scan: None,
            grid_scroll: Default::default(),
            grid_cursor: None,
            grid: view::Grid::new(cx),
            footer_state: None,
            confirm: None,
            linking: false,
            recovery: session::Autosave::default(),
            normal: placement::Normal::default(),
            save_bounds: None,
            artwork,
        }
    }

    fn sync(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = &self.projection {
            self.input = view.source.clone();
        }
        self.tab_mut().views.hidden = false;
        self.workspace.tabs.scroll_to_item(
            self.tabs[..self.active]
                .iter()
                .filter(|t| !t.views.hidden)
                .count(),
        );
        let range = self.tab_mut().prepare();
        let text = self.tab().visible_text();
        self.refresh_rows(cx);
        let tab = self.tab();
        self.input
            .update(cx, |w, cx| w.set_document(text, range, tab, cx));
        self.refresh_preview(cx);
        self.refresh_json(cx);
        self.refresh_find(cx);
        cx.notify();
    }

    fn open(&mut self, path: PathBuf, codec: Option<Codec>, cx: &mut Context<Self>) -> Result<()> {
        ensure!(
            self.draft.is_none()
                && self.keyboard.page.is_none()
                && !self.macros.recording
                && !self.macros.playing()
                && !self.macros.composing(cx)
                && !self.input.read(cx).composing()
                && !self.views.composing(cx)
                && !self.filter.read(cx).composing()
                && !self.find.composing(cx),
            tr!(
                "編集中の入力を確定してください",
                "Finish the current input first",
                "请先确认当前输入",
                "편집 중인 입력을 확정하세요"
            )
        );
        self.confirm = None;
        self.remember_selection(cx);
        self.active = self.load_document(path.clone(), codec, false, cx)?;
        self.workspace.opened(&path);
        self.retry.retain(|p| p != &path);
        self.notice.clear();
        self.sync(cx);
        self.schedule(cx);
        Ok(())
    }

    fn load_document(
        &mut self,
        path: PathBuf,
        codec: Option<Codec>,
        background: bool,
        cx: &mut Context<Self>,
    ) -> Result<usize> {
        folders::check_file(&path).context(tr!(
            "ファイルの場所を確認できません。フォルダを更新してください",
            "Cannot locate the file. Refresh the folder",
            "无法确定文件位置，请刷新文件夹",
            "파일 위치를 찾을 수 없습니다. 폴더를 새로 고치세요"
        ))?;
        session::check_destination(&path)?;
        if let Some(i) = self
            .tabs
            .iter()
            .position(|t| t.file.path() == Some(path.as_path()))
        {
            return Ok(i);
        }
        let meta = path.metadata()?;
        ensure!(
            meta.is_file(),
            tr!(
                "通常ファイルを選んでください",
                "Select a regular file",
                "请选择普通文件",
                "일반 파일을 선택하세요"
            )
        );
        let (file, reader) = if meta.len() > 8 * 1024 * 1024 {
            let (file, reader) = FileSession::start_stream(&path)?;
            (file, Some(reader))
        } else {
            let file = FileSession::open(&path, codec).inspect_err(|_| {
                if !background && !self.retry.contains(&path) {
                    self.retry.push_back(path.clone());
                }
            })?;
            (file, None)
        };
        ensure!(
            file.path() == Some(path.as_path()),
            tr!(
                "ファイルの場所が変わりました",
                "The file location changed",
                "文件位置已更改",
                "파일 위치가 변경되었습니다"
            )
        );
        let mode = Mode::for_open(&path, &file);
        self.tabs.push(Tab::opened(file, mode));
        let index = self.tabs.len() - 1;
        self.tabs[index].views.hidden = background;
        if let Some(reader) = reader {
            self.start_reader(index, reader, cx);
        }
        Ok(index)
    }

    fn open_prompt(&mut self, folders: bool, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: !folders,
            directories: folders,
            multiple: true,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let result = prompt.await;
            let _ = this.update(cx, |s, cx| {
                match result {
                    Ok(Ok(Some(paths))) => {
                        s.open_paths(paths, cx);
                    }
                    Ok(Ok(None)) => (),
                    _ => {
                        s.notice = tr!(
                            "ファイル選択を利用できません。起動引数から開けます",
                            "File picker unavailable. Open the file from the command line",
                            "文件选择器不可用，可通过启动参数打开文件",
                            "파일 선택기를 사용할 수 없습니다. 명령줄에서 파일을 여세요"
                        )
                        .into()
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_prompt(&mut self, codec: Codec, link: Option<seere::Pending>, cx: &mut Context<Self>) {
        self.save_prompt_at(self.active, self.tab().mode, codec, link, cx);
    }
    fn save_prompt_at(
        &mut self,
        index: usize,
        mode: Mode,
        codec: Codec,
        link: Option<seere::Pending>,
        cx: &mut Context<Self>,
    ) {
        let suggested = match mode {
            Mode::Markdown => tr!("議事録.md", "Minutes.md", "会议记录.md", "회의록.md"),
            Mode::Tsv => tr!("明細.tsv", "Details.tsv", "明细.tsv", "명세.tsv"),
            Mode::Csv => tr!("明細.csv", "Details.csv", "明细.csv", "명세.csv"),
            Mode::Json => tr!("作品.json", "Work.json", "作品.json", "작품.json"),
            Mode::Jsonc => tr!("作品.jsonc", "Work.jsonc", "作品.jsonc", "작품.jsonc"),
            Mode::Jsonl => tr!("作品.jsonl", "Work.jsonl", "作品.jsonl", "작품.jsonl"),
            Mode::Ndjson => tr!("作品.ndjson", "Work.ndjson", "作品.ndjson", "작품.ndjson"),
            _ => tr!("メモ.txt", "Note.txt", "笔记.txt", "메모.txt"),
        };
        let home = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let path = cx.prompt_for_new_path(&home, Some(suggested));
        let version = self.tabs[index].file.document().revision();
        cx.spawn(async move |this, cx| {
            let result = path.await;
            let _ = this.update(cx, |s, cx| {
                let target = s
                    .tabs
                    .iter()
                    .position(|t| t.file.document().revision() == version);
                s.notice = match (result, target) {
                    (Ok(Ok(Some(path))), Some(tab))
                        if link.as_ref().is_none_or(|l| l.current(s, tab, cx))
                            && s.panel.is_none()
                            && s.keyboard.page.is_none()
                            && s.file_menu.is_none()
                            && s.confirm.is_none()
                            && s.draft.is_none()
                            && s.views.editing.is_none()
                            && !s.input.read(cx).composing()
                            && !s.views.composing(cx)
                            && !s.find.composing(cx)
                            && !s.macros.playing()
                            && !s.macros.composing(cx) =>
                    {
                        if s.tabs[tab].file.is_streamed() {
                            if let Err(e) = s.save_stream_at(tab, Some((path, codec)), link, cx) {
                                s.notice = e.to_string();
                            }
                            cx.notify();
                            return;
                        }
                        match session::check_destination(&path)
                            .and_then(|_| s.tabs[tab].file.save_as_new(&path, codec))
                        {
                            Ok(()) => {
                                if s.active == tab {
                                    s.input.update(cx, |w, cx| w.update_codec(codec, cx));
                                }
                                s.saved_tab(tab, cx);
                                if let Some(link) = link {
                                    s.saved_in_seere(tab, link, cx);
                                    cx.notify();
                                    return;
                                }
                                trf!(
                                    "{} で保存しました",
                                    "Saved as {}",
                                    "已按 {} 保存",
                                    "{} 형식으로 저장했습니다",
                                    codec.charset.name()
                                )
                            }
                            Err(e) => e.to_string(),
                        }
                    }
                    (Ok(Ok(Some(_))), _) => tr!(
                        "文書が変わったため保存を中止しました",
                        "Save canceled because the document changed",
                        "文档已更改，已取消保存",
                        "문서가 변경되어 저장을 취소했습니다"
                    )
                    .into(),
                    (Ok(Ok(None)), _) => String::new(),
                    _ => tr!(
                        "保存先を選べませんでした",
                        "Could not select a save location",
                        "无法选择保存位置",
                        "저장 위치를 선택할 수 없습니다"
                    )
                    .into(),
                };
                // A cancelled Save As may refer to an earlier revision of the
                // same tab, even after other tabs have moved or been closed.
                if let Some(owner) = s
                    .tabs
                    .iter()
                    .find(|t| t.file.document().same_document(version))
                {
                    s.views
                        .notify_document(owner.file.document().revision(), &s.notice);
                }
                cx.notify()
            });
        })
        .detach();
    }

    fn start_field(&mut self, target: Target, cx: &mut Context<Self>) -> Result<()> {
        let source = self.tab().visible_text();
        let mut cell_line = None;
        let (label, text) = match &target {
            Target::Cell(row, col) => {
                let rows = self.aligned_rows(&source)?;
                let index = self.tab().table(&source[rows.skip..]);
                let mut cells = index.cells(*row, *col..*col + 1).context(tr!(
                    "行が変わりました",
                    "The row changed",
                    "行已更改",
                    "행이 변경되었습니다"
                ))?;
                ensure!(
                    *col < index.width,
                    tr!(
                        "列が変わりました",
                        "The column changed",
                        "列已更改",
                        "열이 변경되었습니다"
                    )
                );
                let cell = cells.pop();
                cell_line = Some(
                    (rows.physical
                        + index.line(*row).context(tr!(
                            "行が変わりました",
                            "The row changed",
                            "行已更改",
                            "행이 변경되었습니다"
                        ))?) as u64,
                );
                if self.macros.recording {
                    ensure!(
                        !self.tab().simple && cell.is_some(),
                        tr!(
                            "単純区切り・欠損列の編集は記録できません",
                            "Cannot record edits in simple mode or missing columns",
                            "无法录制简单分隔模式或缺失列的编辑",
                            "단순 구분 모드나 누락된 열의 편집은 기록할 수 없습니다"
                        )
                    );
                }
                let suffix = if cell.is_some() {
                    ""
                } else {
                    tr!(
                        "（適用時に列を追加）",
                        " (adds a column on apply)",
                        "（应用时添加列）",
                        " (적용 시 열 추가)"
                    )
                };
                (
                    trf!(
                        "{} 行 {} 列{suffix}",
                        "Row {}, column {}{suffix}",
                        "第 {} 行第 {} 列{suffix}",
                        "{}행 {}열{suffix}",
                        row + rows.count + 1,
                        col + 1
                    ),
                    cell.map(|cell| cell.value).unwrap_or_default(),
                )
            }
            Target::Token(n, _) => (
                tree::label(n, self.tab().mode),
                source
                    .get(n.range.clone())
                    .context(tr!(
                        "位置が変わりました",
                        "The position changed",
                        "位置已更改",
                        "위치가 변경되었습니다"
                    ))?
                    .to_owned(),
            ),
        };
        if let Some(view) = &self.projection {
            self.input = view.field.clone();
            self.input
                .update(cx, |field, cx| field.inherit_display(&view.source, cx));
        }
        self.draft = Some(Draft {
            cell_line,
            target,
            version: self.doc().revision(),
            label,
        });
        self.input.update(cx, |input, cx| {
            let range = ViewState::select(0, text.len());
            input.set(text, range, cx)
        });
        Ok(())
    }

    fn apply_field(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let draft = self.draft.as_ref().context(tr!(
            "編集対象がありません",
            "Nothing to edit",
            "没有可编辑的内容",
            "편집할 대상이 없습니다"
        ))?;
        let source = self.tab().visible_text();
        let text = self.input.read(cx).text();
        let patch = match &draft.target {
            Target::Cell(row, col) => {
                let rows = self.aligned_rows(&source)?;
                self.tab().cell_patch(&source, rows, *row, *col, text)?
            }
            Target::Token(n, kind) => {
                let dialect = self.tab().mode.dialect().context(tr!(
                    "JSON 表示に切り替えてください",
                    "Switch to JSON view",
                    "请切换到 JSON 视图",
                    "JSON 보기로 전환하세요"
                ))?;
                if *kind != n.kind {
                    ensure!(
                        json::nodes(text)?[0].kind == *kind,
                        tr!(
                            "変更先の型と入力した値が異なります",
                            "The value does not match the target type",
                            "输入值与目标类型不匹配",
                            "입력한 값이 대상 유형과 다릅니다"
                        )
                    );
                }
                json::replace_value(&source, n, text, dialect, *kind != n.kind)?
            }
        };
        let mut range = patch.0.start..patch.0.start + patch.1.len();
        let removed = patch.0.len();
        let inserted = patch.1.len();
        // Row extension prefixes the encoded field with new separators.
        // They must not be replaced by the next keystroke in the source.
        let cell = if let (Target::Cell(_, col), Some(line)) = (&draft.target, draft.cell_line) {
            let delimiter = self.tab().mode.delimiter();
            range.start += patch
                .1
                .bytes()
                .take_while(|b| *b == delimiter as u8)
                .count();
            Some((delimiter, line, col + 1))
        } else {
            None
        };
        let version = draft.version;
        let step = if self.macros.recording
            && let Target::Cell(row, column) = draft.target
        {
            let delimiter = self.tab().mode.delimiter();
            let base = nisaba::macros::record_at(&source, delimiter, self.tab().selection.head)?;
            let rows = row as i64 - base as i64;
            if patch.0.is_empty() && patch.1.is_empty() {
                range = self
                    .tab()
                    .table(&source)
                    .cells(row, column..column + 1)
                    .and_then(|mut cells| cells.pop())
                    .context(tr!(
                        "セルがありません",
                        "No cell",
                        "无单元格",
                        "셀이 없습니다"
                    ))?
                    .range;
                Some(nisaba::macros::Step::SelectCell {
                    delimiter,
                    rows,
                    column,
                })
            } else {
                Some(nisaba::macros::Step::Cell {
                    delimiter,
                    rows,
                    column,
                    value: text.to_owned(),
                })
            }
        } else {
            None
        };
        self.doc_mut().apply(version, vec![patch])?;
        if let Some(step) = step {
            self.tab_mut().selection = ViewState::select(range.start, range.end);
            self.capture_step(step, cx);
        }
        if version != self.doc().revision() {
            if self.tab().file.is_streamed() {
                let old = self.tab().page.clone();
                self.tab_mut().loading.index.invalidate(old.start);
                let end = old.end + inserted - removed;
                self.tab_mut().page = old.start..end;
            }
            self.tab_mut().selection = ViewState::select(range.start, range.end);
            self.tab_mut().linked_empty = cell
                .filter(|_| range.is_empty())
                .map(|(d, l, c)| (self.doc().revision(), range.start, d, l, c));
        }
        self.draft = None;
        Ok(())
    }

    fn run(&mut self, cmd: Command, win: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        if matches!(self.panel, Some(Panel::Views)) && matches!(cmd, Command::View(_)) {
            self.panel = None;
        }
        if self.panel.is_some() {
            self.notice.clear();
            match cmd {
                Command::DismissPanel => self.panel = None,
                Command::RecordSession if matches!(self.panel, Some(Panel::Recovery)) => {
                    self.remember_window(win, cx);
                    self.checkpoint(cx);
                }
                Command::ShowUnsaved(revision) if matches!(self.panel, Some(Panel::Recovery)) => {
                    self.show_unsaved(revision, cx)?;
                    self.panel = None;
                }
                Command::Markdown(action) => return self.markdown_panel_action(action, cx),
                Command::Seere(action) => return self.seere_action(action, cx),
                Command::ToggleGuides(toggle) if matches!(self.panel, Some(Panel::Display)) => {
                    let input = self.document_owner(cx)?.input.clone();
                    input.update(cx, |w, cx| w.toggle(toggle, cx))?;
                }
                Command::PasteAll if matches!(self.panel, Some(Panel::Paste(_))) => {
                    if let Some(Panel::Paste(request)) = self.panel.take() {
                        self.input
                            .update(cx, |w, cx| w.paste_all(&request, win, cx))?;
                    }
                }
                _ => {}
            }
            return Ok(());
        }
        let confirmation = self.confirm.take();
        if matches!(cmd, Command::CancelQuit) {
            return Ok(());
        }
        if let Command::Files(action) = cmd {
            return self.file_action(action, cx);
        }
        if let Command::JsonType(kind) = cmd {
            ensure!(
                !self.input.read(cx).composing(),
                tr!(
                    "変換を確定してください",
                    "Finish composing text first",
                    "请先确认输入",
                    "입력 중인 글자를 확정하세요"
                )
            );
            if let Some(Draft {
                target: Target::Token(n, selected),
                ..
            }) = &mut self.draft
                && tree::scalar(n.kind)
                && tree::scalar(kind)
            {
                *selected = kind;
                self.notice.clear();
            }
            return Ok(());
        }
        if !matches!(cmd, Command::Apply | Command::Cancel) {
            self.ready_to_close(cx)?;
        } else {
            ensure!(
                !self.input.read(cx).composing(),
                tr!(
                    "日本語入力を確定してください",
                    "Finish composing text first",
                    "请先确认输入",
                    "입력 중인 글자를 확정하세요"
                )
            );
        }
        self.remember_selection(cx);
        if confirmation == Some(Confirm::Quit)
            && matches!(cmd, Command::DiscardAndQuit | Command::KeepAndQuit)
        {
            ensure!(
                !self.views.pending_macros(),
                tr!(
                    "別窓に未保存のマクロがあります",
                    "Another window has an unsaved macro",
                    "其他窗口中有未保存的宏",
                    "다른 창에 저장하지 않은 매크로가 있습니다"
                )
            );
            ensure!(
                !self.tabs.iter().any(|t| t.loading.saving),
                tr!(
                    "保存が完了してから終了してください",
                    "Wait for saving to finish before quitting",
                    "请在保存完成后退出",
                    "저장 완료 후 종료하세요"
                )
            );
            if let Err(e) = self.flush(true, matches!(cmd, Command::DiscardAndQuit), cx) {
                self.confirm = confirmation;
                return Err(e);
            }
            self.remember_window(win, cx);
            self.views.close_windows(cx);
            win.remove_window();
            return Ok(());
        }
        self.notice.clear();
        if matches!(cmd, Command::Save | Command::SaveCopy | Command::SaveUtf8) {
            ensure!(
                self.doc().complete(),
                tr!(
                    "読み込みが終わるまで保存できません",
                    "Wait for loading to finish before saving",
                    "请在加载完成后保存",
                    "불러온 후 저장할 수 있습니다"
                )
            );
            ensure!(
                !self.tab().loading.saving,
                tr!(
                    "保存中です",
                    "Saving in progress",
                    "正在保存",
                    "저장 중입니다"
                )
            );
        }
        if self.tab().file.is_streamed()
            && matches!(
                cmd,
                Command::Format(_)
                    | Command::Markdown(_)
                    | Command::Json(_)
                    | Command::Show(
                        Mode::Json | Mode::Jsonc | Mode::Jsonl | Mode::Ndjson | Mode::Markdown
                    )
            )
        {
            anyhow::bail!(tr!(
                "大容量ファイルは原文・CSV・TSV に対応しています",
                "Large files support Source, CSV and TSV views",
                "大文件支持源文本、CSV 和 TSV 视图",
                "대용량 파일은 원문, CSV, TSV 보기를 지원합니다"
            ));
        }
        match cmd {
            Command::Seere(action) => return self.seere_action(action, cx),
            Command::ToggleGuides(toggle) => {
                let input = self.document_owner(cx)?.input.clone();
                input.update(cx, |w, cx| w.toggle(toggle, cx))?;
                return Ok(());
            }
            Command::Recovery => {
                self.panel = Some(Panel::Recovery);
                return Ok(());
            }
            Command::RecordSession
            | Command::ShowUnsaved(_)
            | Command::DismissPanel
            | Command::PasteAll => return Ok(()),
            Command::Display => {
                self.panel = Some(Panel::Display);
                return Ok(());
            }
            Command::Keyboard(_)
            | Command::Source(..)
            | Command::Files(_)
            | Command::Find(_)
            | Command::Macro(_) => unreachable!(),
            Command::Cycle(next) => self.active = self.next_tab(next),
            Command::Workspace(action) => return self.workspace_action(action, cx),
            Command::View(action) => return self.view_action(action, win, cx),
            Command::MainWindow | Command::SidePage(_) => unreachable!(),
            Command::Navigate(m) => {
                self.page_move(m, cx);
                return Ok(());
            }
            Command::ToggleRead => return self.toggle_read(cx),
            Command::CloseTab => return self.close_remembered(self.doc().revision(), false, cx),
            Command::CloseLabel(revision) => return self.close_remembered(revision, false, cx),
            Command::DiscardTab(revision) if confirmation == Some(Confirm::Tab(revision)) => {
                return self.close_remembered(revision, true, cx);
            }
            Command::New => {
                self.active = self.tabs.len();
                self.tabs
                    .push(Tab::configured(&self.input.read(cx).settings().options))
            }
            Command::Tab(n) => self.active = n,
            Command::Open => {
                self.open_prompt(false, cx);
                return Ok(());
            }
            Command::Retry(charset) => {
                let path = self.retry.front().cloned().context(tr!(
                    "ファイルを選択してください",
                    "Select a file",
                    "请选择文件",
                    "파일을 선택하세요"
                ))?;
                return self.open(
                    path,
                    Some(Codec {
                        charset,
                        bom: false,
                    }),
                    cx,
                );
            }
            Command::Save if self.tab().file.path().is_some() => {
                if let Some(path) = self.tab().file.path() {
                    session::check_destination(path)?;
                }
                if self.tab().file.is_streamed() {
                    return self.save_stream(None, None, cx);
                }
                self.tab_mut().file.save()?;
                self.after_save(cx);
                self.notice = tr!("保存しました", "Saved", "已保存", "저장했습니다").into();
                return Ok(());
            }
            Command::SaveCopy | Command::Save | Command::SaveUtf8 => {
                let codec = if matches!(cmd, Command::SaveUtf8) {
                    UTF8
                } else {
                    self.tab().file.codec()
                };
                self.save_prompt(codec, None, cx);
                return Ok(());
            }
            Command::Simple | Command::TableHeader | Command::TableLayout(_) => {
                ensure!(
                    matches!(self.tab().mode, Mode::Csv | Mode::Tsv),
                    tr!(
                        "CSV または TSV を表示してください",
                        "Switch to CSV or TSV view",
                        "请切换到 CSV 或 TSV 视图",
                        "CSV 또는 TSV 보기를 선택하세요"
                    )
                );
                if let Command::TableLayout(layout) = cmd {
                    self.tab_mut().table_layout = layout;
                } else if matches!(cmd, Command::Simple) {
                    self.tab_mut().simple = !self.tab().simple;
                    self.tab_mut().linked_empty = None;
                    self.refresh_rows(cx);
                    self.refresh_find(cx);
                } else {
                    let header = self.tab().header(cx, &self.input);
                    self.tab_mut().linked_header = Some(usize::from(header == 0));
                }
                self.schedule(cx);
                return Ok(());
            }
            Command::Show(mode) => {
                self.tab_mut().mode = mode;
                self.refresh_rows(cx);
                self.refresh_preview(cx);
                self.refresh_json(cx);
                self.refresh_find(cx);
                self.schedule(cx);
                return Ok(());
            }
            Command::Undo => self.tab_mut().history(false),
            Command::Redo => self.tab_mut().history(true),
            Command::Edit(target) => {
                self.hide_find(cx);
                self.start_field(target, cx)?;
                return Ok(());
            }
            Command::Cancel => self.draft = None,
            Command::Apply => self.apply_field(cx)?,
            Command::Json(action) => return self.json_action(action, cx),
            Command::JsonType(_) => unreachable!(),
            Command::Format(pretty) => {
                let source = self.tab().visible_text();
                let formatted = json::format_document(
                    &source,
                    self.tab().mode.dialect().context(tr!(
                        "JSON 表示に切り替えてください",
                        "Switch to JSON view",
                        "请切换到 JSON 视图",
                        "JSON 보기로 전환하세요"
                    ))?,
                    pretty,
                    self.input.read(cx).settings().options.indent,
                )?;
                let (range, change) = difference(&source, &formatted);
                let pos = range.start + change.len();
                if source != formatted {
                    self.doc_mut().replace(range, change)?;
                    self.tab_mut().selection = ViewState::select(pos, pos);
                }
            }
            Command::Markdown(action) => return self.markdown_action(action, cx),
            Command::DiscardAndQuit
            | Command::KeepAndQuit
            | Command::DiscardTab(_)
            | Command::CancelQuit => return Ok(()),
            Command::Dismiss => {
                self.retry.pop_front();
                return Ok(());
            }
        }
        self.sync(cx);
        self.schedule(cx);
        Ok(())
    }

    fn ready_to_close(&self, cx: &Context<Self>) -> Result<()> {
        ensure!(
            self.views.editing.is_none(),
            tr!(
                "別窓の編集を適用またはキャンセルしてください",
                "Apply or cancel the edit in the other window",
                "请在其他窗口中应用或取消编辑",
                "다른 창에서 편집을 적용하거나 취소하세요"
            )
        );
        ensure!(
            !self.views.composing(cx),
            tr!(
                "分割・別窓の変換を確定してください",
                "Finish composing in the split view or other window",
                "请先确认分屏或其他窗口中的输入",
                "분할 보기나 다른 창에서 입력을 확정하세요"
            )
        );
        ensure!(
            !self.macros.playing(),
            tr!(
                "マクロの再生を停止してください",
                "Stop macro playback first",
                "请先停止播放宏",
                "매크로 재생을 중지하세요"
            )
        );
        ensure!(
            !self.macros.composing(cx),
            tr!(
                "マクロ欄の入力を確定してください",
                "Finish typing in the macro field",
                "请确认宏输入框中的输入",
                "매크로 입력란에서 입력을 확정하세요"
            )
        );
        ensure!(
            self.keyboard.page.is_none(),
            tr!(
                "コマンド画面を閉じてください",
                "Close the command panel",
                "请关闭命令面板",
                "명령 패널을 닫으세요"
            )
        );
        ensure!(
            self.panel.is_none(),
            tr!(
                "ダイアログを閉じてください",
                "Close the dialog",
                "请关闭对话框",
                "대화 상자를 닫으세요"
            )
        );
        ensure!(
            self.file_menu.is_none(),
            tr!(
                "ファイル操作を完了してください",
                "Finish the file operation",
                "请完成文件操作",
                "파일 작업을 완료하세요"
            )
        );
        ensure!(
            !self.input.read(cx).composing(),
            tr!(
                "日本語入力を確定してください",
                "Finish composing text first",
                "请先确认输入",
                "입력 중인 글자를 확정하세요"
            )
        );
        ensure!(
            !self.filter.read(cx).composing(),
            tr!(
                "絞り込みの入力を確定してください",
                "Finish typing in the filter",
                "请确认筛选输入",
                "필터 입력을 확정하세요"
            )
        );
        ensure!(
            !self.find.composing(cx),
            tr!(
                "検索欄の入力を確定してください",
                "Finish typing in the search field",
                "请确认搜索框中的输入",
                "검색 입력을 확정하세요"
            )
        );
        ensure!(
            self.draft.is_none(),
            tr!(
                "値を適用またはキャンセルしてください",
                "Apply or cancel the value",
                "请应用或取消该值",
                "값을 적용하거나 취소하세요"
            )
        );
        Ok(())
    }

    fn remember_window(&mut self, win: &Window, cx: &App) {
        if self.input.read(cx).settings().options.window
            && !self.preferences.reset_position
            && let Err(error) = self.normal.remember(win, cx)
        {
            self.notice = trf!(
                "主画面の位置を記録できませんでした（{error}）",
                "Could not save the main window position ({error})",
                "无法保存主窗口位置（{error}）",
                "기본 창 위치를 저장할 수 없습니다 ({error})"
            );
        }
    }

    fn request_quit(&mut self, win: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.views.pending_macros() {
            self.notice = tr!(
                "別窓でマクロの記録を停止し、保存または破棄してください",
                "Stop recording in the other window and save or discard the macro",
                "请在其他窗口中停止录制并保存或放弃宏",
                "다른 창에서 기록을 중지한 후 매크로를 저장하거나 버리세요"
            )
            .into();
        } else if self.macros.recording || !self.macros.pending.is_empty() {
            self.macros.visible = true;
            self.macros.status = if self.macros.recording {
                tr!(
                    "終了する前に記録を停止してください",
                    "Stop recording before quitting",
                    "请在退出前停止录制",
                    "종료하기 전에 기록을 중지하세요"
                )
            } else {
                tr!(
                    "記録を保存または破棄してから終了してください",
                    "Save or discard the recording before quitting",
                    "退出前请保存或放弃录制内容",
                    "종료하기 전에 기록을 저장하거나 버리세요"
                )
            }
            .into();
            self.notice = self.macros.status.clone();
        } else if self.tabs.iter().any(|t| t.loading.saving) {
            self.notice = tr!(
                "保存が完了してから終了してください",
                "Wait for saving to finish before quitting",
                "请在保存完成后退出",
                "저장 완료 후 종료하세요"
            )
            .into();
        } else if let Err(e) = self.ready_to_close(cx) {
            self.notice = e.to_string();
        } else if self.tabs.iter().any(|t| t.file.document().dirty()) {
            self.confirm = Some(Confirm::Quit);
        } else if let Err(e) = self.flush(true, false, cx) {
            self.confirm = Some(Confirm::Quit);
            self.notice = e.to_string();
        } else {
            self.remember_window(win, cx);
            self.views.close_windows(cx);
            return true;
        }
        cx.notify();
        false
    }

    fn dispatch(&mut self, cmd: Command, win: &mut Window, cx: &mut Context<Self>) {
        if self.projection.is_some() {
            self.dispatch_window(cmd, win, cx);
            return;
        }
        if self.macros.playing() {
            match cmd {
                Command::Tab(n) if n != self.active => self.macros.cancel(Some(n)),
                Command::Macro(automation::Action::Stop) => self.macros.cancel(None),
                _ => {}
            }
            cx.notify();
            return;
        }
        if let Command::SidePage(m) = cmd {
            self.side_page(m, win, cx);
            return;
        }
        if self.route_split(&cmd, win, cx) {
            return;
        }
        if let Command::Keyboard(action) = cmd {
            if matches!(
                action,
                keyboard::Action::Preferences(options_panel::Action::Open)
            ) && matches!(self.panel, Some(Panel::Display))
            {
                self.panel = None;
            }
            if let Err(e) = self.keyboard_action(action, win, cx) {
                if self.keyboard.page.is_some() {
                    self.keyboard.message = e.to_string();
                } else {
                    self.notice = e.to_string();
                }
            }
            cx.notify();
            return;
        }
        if self.keyboard.page.is_some() {
            return;
        }
        if let Command::Source(key, extend) = cmd {
            if self.preview_only() || self.tree_only() || (self.table_only() && key != "c") {
                return;
            }
            if self.tree.focus.is_focused(win) && key != "c" {
                self.notice = tr!(
                    "Enter で値を編集するか、Esc で原文へ戻ってください",
                    "Press Enter to edit or Esc to return to the source",
                    "按 Enter 编辑值，按 Esc 返回源文本",
                    "Enter로 값을 편집하거나 Esc로 원문으로 돌아가세요"
                )
                .into();
                cx.notify();
                return;
            }
            if self.grid.focus.is_focused(win) && matches!(key, "x" | "v") {
                self.notice = tr!(
                    "Enter でセルを開いてから切り取り・貼り付けを行ってください",
                    "Press Enter to open the cell before cutting or pasting",
                    "剪切或粘贴前请按 Enter 打开单元格",
                    "잘라내거나 붙여넣기 전에 Enter로 셀을 여세요"
                )
                .into();
                cx.notify();
                return;
            }
            if self.tab().file.is_streamed() && matches!(key, "home" | "end") {
                self.dispatch(
                    Command::Navigate(if key == "home" {
                        pages::Move::First
                    } else {
                        pages::Move::Last
                    }),
                    win,
                    cx,
                );
            } else {
                self.input
                    .update(cx, |input, cx| input.invoke(key, extend, win, cx));
            }
            return;
        }
        if let Command::Macro(action) = cmd {
            if let Err(e) = self.macro_action(action, win, cx) {
                self.macros.status = e.to_string();
                self.notice = e.to_string();
            }
            if matches!(
                action,
                automation::Action::Save | automation::Action::Remove | automation::Action::Bind(_)
            ) {
                self.keyboard.refresh(&self.macros);
            }
            cx.notify();
            return;
        }
        if self.macros.recording
            && !matches!(
                cmd,
                Command::Find(_)
                    | Command::Edit(Target::Cell(..))
                    | Command::Apply
                    | Command::Cancel
                    | Command::ToggleGuides(_)
                    | Command::Save
                    | Command::Workspace(workspace::Action::Toolbar | workspace::Action::Sidebar)
            )
        {
            self.macros.status = tr!(
                "この操作の前に記録を停止してください",
                "Stop recording before this action",
                "操作前请停止录制",
                "이 작업 전에 기록을 중지하세요"
            )
            .into();
            cx.notify();
            return;
        }
        if let Command::Find(action) = cmd {
            if let Err(e) = self.find_action(action, win, cx) {
                if self.find.visible {
                    self.find.status = e.to_string();
                } else {
                    self.notice = e.to_string();
                }
            }
            cx.notify();
            return;
        }
        self.dispatch_edit(cmd, win, cx)
    }

    fn dispatch_edit(&mut self, cmd: Command, win: &mut Window, cx: &mut Context<Self>) {
        // Closing a label is independent of the current input (including a split,
        // grid or search field). Leave focus there on cancellation and on refusal.
        let closing = matches!(
            cmd,
            Command::CloseTab
                | Command::CloseLabel(_)
                | Command::DiscardTab(_)
                | Command::CancelQuit
        );
        let previous = self.doc().revision();
        let was_side = self.views.side_focused(win, cx);
        let return_tree = (self.tree.focus.is_focused(win)
            && matches!(
                cmd,
                Command::Json(tree::Action::CopyPath | tree::Action::Expand)
                    | Command::Save
                    | Command::Undo
                    | Command::Redo
            ))
            || (matches!(cmd, Command::Apply | Command::Cancel)
                && self
                    .draft
                    .as_ref()
                    .is_some_and(|d| matches!(d.target, Target::Token(..))));
        let side_focus = matches!(cmd, Command::View(panes::Action::Focus))
            || (self.views.side_focused(win, cx)
                && matches!(cmd, Command::View(panes::Action::Resize(_))));
        if let Err(e) = self.run(cmd, win, cx) {
            self.notice = e.to_string();
        }
        if closing
            && (if was_side {
                self.views.side().is_some()
            } else {
                self.doc().same_document(previous)
            })
        {
            cx.notify();
            return;
        }
        if self.panel.is_some() {
            self.file_focus.focus(win, cx);
        } else if let Some(menu) = &self.file_menu {
            if menu.naming() {
                self.file_name.update(cx, |input, cx| input.focus(win, cx));
            } else {
                self.file_focus.focus(win, cx);
            }
        } else if return_tree
            && self.draft.is_none()
            && self.tab().mode.dialect().is_some()
            && self.tab().tree.layout != tree::Layout::Source
        {
            self.tree.focus.focus(win, cx);
        } else if !side_focus
            && !self.filter.read(cx).composing()
            && !self.find.composing(cx)
            && !self.macros.composing(cx)
        {
            self.input.update(cx, |input, cx| input.focus(win, cx));
        }
        cx.notify();
    }
}

fn window_error(error: &anyhow::Error) {
    let message = trf!(
        "nisaba を開始できませんでした。\n\n{error:#}",
        "Could not start nisaba.\n\n{error:#}",
        "无法启动 nisaba。\n\n{error:#}",
        "nisaba를 시작할 수 없습니다.\n\n{error:#}"
    );
    eprintln!("{message}");
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        let text: Vec<u16> = message.encode_utf16().chain([0]).collect();
        // There is no GPUI window to own the dialog. Both NUL-terminated
        // strings remain alive throughout the synchronous call.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                windows_sys::w!("nisaba"),
                MB_OK | MB_ICONERROR,
            );
        }
    }
}

fn main() {
    language::apply(nisaba::i18n::Preference::System);
    let paths = std::env::args_os()
        .skip(1)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect::<Vec<_>>();
    let inbox = external::Inbox::new();
    // Command-line invocations normally forward without starting a GUI.
    // A Finder launch needs the initial Apple event before forwarding.
    #[cfg(not(target_os = "macos"))]
    let Some(inbox) = inbox.claim(&paths) else {
        return;
    };
    let app = gpui_platform::application();
    inbox.register(&app);
    app.run(move |cx: &mut App| {
        let mut inbox = inbox;
        let paths = inbox.initial(paths);
        #[cfg(target_os = "macos")]
        let Some(inbox) = inbox.claim(&paths) else {
            cx.quit();
            return;
        };
        placement::install(cx);
        let mut settings = settings::Settings::default();
        let error = settings.load(placement::directory()).err();
        language::apply(settings.options.language);
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some(language::title().into()),
                ..Default::default()
            }),
            ..placement::options(cx, settings.options.window)
        };
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        let bounds = options.window_bounds;
        let initial = placement::Normal::initial(bounds);
        let opening = cx.open_window(options, move |win, cx| {
            placement::track(win, bounds, cx);
            let entity = cx.new(|cx| {
                let mut editor = Editor::new(settings, cx);
                editor.reflect_settings(None, cx);
                cx.observe_window_appearance(win, |_, _, cx| cx.notify())
                    .detach();
                editor.normal = initial;
                editor.sync(cx);
                cx.observe_window_activation(win, |s, win, cx| {
                    if !win.is_window_active() {
                        s.menu.dismiss(cx);
                    }
                    if win.is_window_active() && s.views.focused_window(None) {
                        s.schedule(cx);
                    }
                })
                .detach();
                cx.observe_window_bounds(win, |s, win, cx| {
                    placement::changed(cx);
                    s.normal.update(win, cx);
                    // Window placement is independent of document recovery.
                    // Coalesce resize events and recheck reset/opt-out at write time.
                    let timer = cx
                        .background_executor()
                        .timer(std::time::Duration::from_millis(500));
                    // Other windows render this entity too. Its most recent
                    // rendering window is not necessarily the one that moved.
                    let main = win
                        .window_handle()
                        .downcast::<Editor>()
                        .expect("primary editor window");
                    s.save_bounds = Some(cx.spawn(async move |_, cx| {
                        timer.await;
                        let _ = main.update(cx, |s, win, cx| {
                            s.remember_window(win, cx);
                        });
                    }));
                })
                .detach();
                if let Err(e) = editor.resume(cx) {
                    editor.recovery.warning = trf!(
                        "自動復元を利用できません ({e})",
                        "Automatic recovery unavailable ({e})",
                        "无法自动恢复（{e}）",
                        "자동 복구를 사용할 수 없습니다 ({e})"
                    );
                }
                editor.refresh_folders(cx);
                let restore_focus = paths.is_empty();
                if !paths.is_empty() {
                    let recovery = std::mem::take(&mut editor.notice);
                    editor.open_paths(paths, cx);
                    if !recovery.is_empty() {
                        editor.notice = format!("{recovery}　{}", editor.notice);
                    }
                }
                inbox.listen(&mut editor, win, cx);
                editor.listen_seere(win, cx);
                if let Some(error) = error {
                    editor.notice = trf!(
                        "設定　{error}　{}",
                        "Settings · {error} · {}",
                        "设置　{error}　{}",
                        "설정 · {error} · {}",
                        editor.notice
                    );
                }
                editor.input.update(cx, |input, cx| input.focus(win, cx));
                editor.restore_views(restore_focus, win, cx);
                editor
            });
            let weak = entity.downgrade();
            win.on_window_should_close(cx, move |win, cx| {
                weak.update(cx, |s, cx| s.request_quit(win, cx))
                    .unwrap_or(true)
            });
            entity
        });
        cx.spawn(async move |cx| match opening.await {
            Ok(_) => cx.update(|cx| cx.activate(true)),
            Err(error) => {
                window_error(&error);
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}

#[cfg(test)]
mod tests {
    use super::{Charset, Codec, FileSession, Mode, Tab, ViewState, difference};
    use anyhow::Result;
    use std::fs;

    #[test]
    fn infer_only_text_and_extensionless_files_after_decoding() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let text = "商品,単価\r\n麦,120\r\n";
        for (name, charset, bom, expected) in [
            ("価格.TxT", Charset::Utf16Le, true, Mode::Csv),
            ("価格.txt", Charset::Cp932, false, Mode::Csv),
            ("価格", Charset::Utf8, true, Mode::Csv),
            ("価格.tsv", Charset::Utf8, false, Mode::Tsv),
            ("価格.md", Charset::Utf8, false, Mode::Markdown),
            ("価格.json", Charset::Utf8, false, Mode::Json),
            ("価格.log", Charset::Utf8, false, Mode::Text),
        ] {
            let codec = Codec { charset, bom };
            let path = dir.path().join(name);
            let bytes = codec.encode(text)?;
            fs::write(&path, &bytes)?;
            let file = FileSession::open(&path, Some(codec))?;
            assert_eq!(Mode::for_open(&path, &file), expected);
            assert!(!file.document().dirty());
            assert_eq!(file.document().buffer().text(), text);
            assert_eq!(fs::read(&path)?, bytes);
        }
        Ok(())
    }

    #[test]
    fn bounded_detection_uses_only_complete_utf8_records() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("sample.txt");
        for (prefix, expected) in [("a\tb\n", Mode::Text), ("a\tb\n1\t2\n", Mode::Tsv)] {
            // The sample ends inside a three-byte character in a longer row.
            let text = format!(
                "{prefix}x\t{}麦\n",
                "y".repeat(64 * 1024 - prefix.len() - 3)
            );
            fs::write(&path, text)?;
            let file = FileSession::open(&path, Some(super::UTF8))?;
            assert_eq!(Mode::for_open(&path, &file), expected);
            let (stream, _) = FileSession::start_stream(&path)?;
            assert!(!stream.document().complete());
            assert_eq!(Mode::for_open(&path, &stream), expected);
        }
        Ok(())
    }

    #[test]
    fn undoing_a_long_cell_does_not_select_the_next_field() -> Result<()> {
        let mut tab = Tab::blank();
        tab.file.document_mut().replace(0..0, "a\tb\tc")?;
        tab.file.document_mut().replace(2..3, "verylongname")?;
        tab.selection = ViewState::select(2, 14);
        for redo in [false, true, false] {
            tab.history(redo);
            assert_eq!(tab.selection.anchor, tab.selection.head);
            assert_eq!(tab.selection.head, if redo { 14 } else { 3 });
        }
        tab.file
            .document_mut()
            .replace(tab.selection.anchor..tab.selection.head, "x")?;
        assert_eq!(tab.file.document().text(), "a\tbx\tc");
        Ok(())
    }
    #[test]
    fn diff_respects_multibyte_boundaries() {
        for (a, b) in [
            ("あい", "あう"),
            ("🌾麦", "🌽麦"),
            ("é", "ĩ"),
            ("", "文"),
            ("甲", ""),
        ] {
            let (range, value) = difference(a, b);
            let mut s = a.to_owned();
            s.replace_range(range, value);
            assert_eq!(s, b);
        }
    }
}
