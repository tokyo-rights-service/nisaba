//! Window-local menu interaction. Both window hosts render the same controls
//! and dispatch through their own command route (including focus and IME guards).
use super::*;
use crate::{icons::icon, theme::rgb};

const PAPER: u32 = 0xfffefa;
const OAT: u32 = 0xf7f5ee;
const INK: u32 = 0x352f27;
const BROWN: u32 = 0x803f21;
const OLIVE: u32 = 0x586531;
const LINE: u32 = 0xe1ded2;
const MUTED: u32 = 0x736e60;
const HOVER: u32 = 0xe9ecd9;
const GOLD: u32 = 0xba7310;
const MENU_HEIGHT: f32 = 43.;
const TOOL_HEIGHT: f32 = 42.;
const TAB_HEIGHT: f32 = 42.;
pub const STREAM_HEIGHT: f32 = 43.;
pub fn outside_editor(hidden: bool) -> f32 {
    MENU_HEIGHT + TAB_HEIGHT + 32. + if hidden { 0. } else { TOOL_HEIGHT }
}

pub fn stream<T: Host>(tab: &Tab, cx: &Context<T>) -> Div {
    let action = |title: &'static str, command: Command, primary: bool| {
        div()
            .id(title)
            .px_3()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .flex_shrink_0()
            .when(primary, |d| d.bg(rgb(OLIVE)).text_color(rgb(PAPER)))
            .when(!primary, |d| d.hover(|d| d.bg(rgb(HOVER))))
            .on_click(cx.listener(move |s, _, w, cx| s.run(command.clone(), w, cx)))
            .child(title)
    };
    let mut nav = row(STREAM_HEIGHT, PAPER).px_3().gap_1();
    if tab.has_more() {
        let title = if tab.loading.task.is_some() {
            "一時停止"
        } else if tab.loading.failure.is_some() {
            "再試行"
        } else {
            "再開"
        };
        nav = nav.child(action(title, Command::ToggleRead, true));
    }
    scrollbar::strip(
        "stream",
        nav.child(
            div()
                .flex_grow_1()
                .flex_shrink_0()
                .text_color(rgb(if tab.loading.failure.is_some() {
                    BROWN
                } else {
                    OLIVE
                }))
                .child(tab.status()),
        )
        .children(
            pages::MOVES
                .into_iter()
                .map(|(title, m)| action(title, Command::Navigate(m), false)),
        ),
        STREAM_HEIGHT,
    )
}

struct Tip(String);
impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded_md()
            .shadow_md()
            .px_3()
            .py_1()
            .text_sm()
            .bg(rgb(INK))
            .text_color(rgb(PAPER))
            .child(self.0.clone())
    }
}
pub fn tip(label: String, cx: &mut App) -> AnyView {
    cx.new(|_| Tip(label)).into()
}

fn keys(e: &Editor, id: &str) -> String {
    e.keyboard
        .map
        .get(id)
        .map(|k| commands::label(k))
        .unwrap_or_default()
}
pub fn hint(e: &Editor, id: &str, title: &str) -> String {
    let k = keys(e, id);
    if k.is_empty() {
        title.to_owned()
    } else {
        format!("{title}　{k}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    File,
    Edit,
    Search,
    View,
    Macro,
    Windows,
    Format,
    More,
    Tabs,
}
use Group::*;
const HEADS: [(Group, &str, f32); 6] = [
    (File, "ファイル", 80.),
    (Edit, "編集", 52.),
    (Search, "検索", 52.),
    (View, "表示", 52.),
    (Macro, "マクロ", 66.),
    (Windows, "ウィンドウ", 96.),
];

impl Group {
    fn next(self, reverse: bool) -> Self {
        let i = HEADS.iter().position(|h| h.0 == self).unwrap_or(0);
        HEADS[(i + if reverse { HEADS.len() - 1 } else { 1 }) % HEADS.len()].0
    }
    fn ids(self, mode: Mode, detached: bool) -> Vec<&'static str> {
        let mut ids = match self {
            File => vec![
                "file.new",
                "file.open",
                "folder.add",
                "file.save",
                "file.saveAs",
                "file.utf8",
                "file.actions",
                "file.copyPath",
                "seere.open",
                "seere.selection",
                "tab.close",
            ],
            Edit => vec![
                "edit.undo",
                "edit.redo",
                "edit.cut",
                "edit.copy",
                "edit.paste",
                "edit.selectAll",
                "edit.cursorUp",
                "edit.cursorDown",
            ],
            Search => vec![
                "search.find",
                "search.replace",
                "search.next",
                "search.previous",
                "search.grep",
                "edit.gotoLine",
            ],
            View => vec![
                "view.sidebar",
                "view.toolbar",
                "view.display",
                "view.margin",
                "view.ruler",
                "view.marks",
                "view.guide",
                "@format",
                "app.palette",
                "app.keyboard",
                "app.preferences",
            ],
            Macro => vec![
                "macro.toggle",
                "macro.record",
                "macro.play",
                "macro.untilEnd",
                "app.keyboard",
            ],
            Windows => vec![
                "view.splitRight",
                "view.splitBelow",
                "view.focusOther",
                "view.single",
                "view.window",
                "window.new",
                "tab.previous",
                "tab.next",
                "tab.pin",
                "tab.reopen",
                "tab.close",
            ],
            Format => vec![
                "view.text",
                "view.tsv",
                "view.csv",
                "view.markdown",
                "view.json",
                "view.jsonc",
                "view.jsonl",
                "view.ndjson",
            ],
            More => vec![
                "file.saveAs",
                "folder.add",
                "search.grep",
                "macro.toggle",
                "seere.open",
                "seere.selection",
                "view.display",
                "@format",
                "view.toolbar",
            ],
            Tabs => vec![
                "tab.pin",
                "tab.close",
                "tab.reopen",
                "tab.previous",
                "tab.next",
                "file.reveal",
                "file.copyPath",
                "file.actions",
                "view.window",
            ],
        };
        match self {
            File if !detached => ids.push("session.recovery"),
            Windows if detached => ids.extend(["@main", "@close"]),
            Windows => ids.push("@panes"),
            Edit if mode == Mode::Markdown => ids.extend([
                "markdown.heading",
                "markdown.task",
                "markdown.bold",
                "markdown.italic",
                "markdown.link",
                "markdown.pasteTable",
            ]),
            Edit if mode.dialect().is_some() => {
                ids.extend(["json.format", "json.minify", "json.copyPath", "json.edit"])
            }
            Edit if matches!(mode, Mode::Csv | Mode::Tsv) => {
                ids.extend(["table.simple", "table.header"])
            }
            View => {
                ids.splice(8..8, layouts(mode).iter().map(|l| l.0));
            }
            _ => (),
        }
        ids
    }
}

type Layout = (&'static str, &'static str, &'static str);
fn layouts(mode: Mode) -> &'static [Layout] {
    match mode {
        Mode::Text => &[],
        Mode::Csv | Mode::Tsv => &[
            ("table.source", "原文", "file-text"),
            ("table.split", "分割", "columns-2"),
            ("table.table", "表", "table-2"),
        ],
        Mode::Markdown => &[
            ("markdown.source", "原文", "file-text"),
            ("markdown.split", "分割", "columns-2"),
            ("markdown.preview", "プレビュー", "eye"),
            ("markdown.inline", "インライン", "pen-line"),
        ],
        _ => &[
            ("json.source", "原文", "file-text"),
            ("json.split", "分割", "columns-2"),
            ("json.tree", "ツリー", "list-tree"),
        ],
    }
}

#[derive(Clone)]
enum Job {
    Run(Command),
    Open(Group),
    CloseWindow,
}
#[derive(Default)]
pub struct State {
    open: Option<Group>,
    cursor: Option<usize>,
    scroll: ScrollHandle,
}
impl State {
    pub fn visible(&self) -> bool {
        self.open.is_some()
    }
    pub fn dismiss<T: 'static>(&mut self, cx: &mut Context<T>) {
        if self.open.take().is_some() {
            cx.notify();
        }
    }
    fn open(&mut self, group: Group, keyboard: bool) {
        self.open = Some(group);
        self.cursor = keyboard.then_some(0);
        self.scroll = ScrollHandle::new();
    }
}

pub trait Host: Sized + 'static {
    fn menu(&mut self) -> &mut State;
    fn run(&mut self, cmd: Command, w: &mut Window, cx: &mut Context<Self>);
    fn close_detached(&mut self, _: &mut Window, _: &mut Context<Self>) {}
}
impl Host for Editor {
    fn menu(&mut self) -> &mut State {
        &mut self.menu
    }
    fn run(&mut self, cmd: Command, w: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(cmd, w, cx)
    }
}

fn activate<T: Host>(s: &mut T, job: Job, w: &mut Window, cx: &mut Context<T>) {
    s.menu().dismiss(cx);
    match job {
        Job::Run(cmd) => s.run(cmd, w, cx),
        Job::Open(group) => {
            s.menu().open(group, true);
            cx.notify();
        }
        Job::CloseWindow => s.close_detached(w, cx),
    }
}

pub struct Bars<'a> {
    pub editor: &'a Editor,
    pub state: &'a State,
    pub workspace: &'a workspace::Workspace,
    pub width: f32,
    pub height: f32,
    pub pinned: bool,
    pub split: bool,
    pub side: bool,
    pub window: &'a Window,
    pub filter: bool,
}
struct Item {
    title: String,
    checked: bool,
    reason: Option<&'static str>,
    job: Job,
}

impl Bars<'_> {
    fn item(&self, id: &str, cx: &App) -> Item {
        let e = self.editor;
        let mut checked = false;
        let mut reason = None;
        let (title, job) = match id {
            "@main" => ("主画面へ".into(), Job::Run(Command::MainWindow)),
            "@close" => ("別ウィンドウを閉じる".into(), Job::CloseWindow),
            "@panes" => (
                "分割・別窓の詳細…".into(),
                Job::Run(Command::View(panes::Action::Menu)),
            ),
            "@format" => (
                format!("文書形式　{}　›", e.tab().mode.name()),
                Job::Open(Format),
            ),
            "@stop" => (
                "マクロの再生を停止　Esc".into(),
                Job::Run(Command::Macro(automation::Action::Stop)),
            ),
            _ => {
                let row = e
                    .keyboard
                    .items
                    .iter()
                    .find(|i| i.id == id)
                    .expect("registered menu command");
                let cmd = &row.command;
                checked = match cmd {
                    Command::Show(m) => *m == e.tab().mode,
                    Command::TableLayout(layout) => *layout == e.tab().table_layout,
                    Command::Markdown(md::Action::Layout(layout)) => *layout == e.tab().md.layout,
                    Command::Json(tree::Action::Layout(layout)) => *layout == e.tab().tree.layout,
                    _ => match id {
                        "table.simple" => e.tab().simple,
                        "table.header" => e.tab().header(cx, &e.input) != 0,
                        "tab.pin" => self.pinned,
                        "view.sidebar" => self.workspace.sidebar,
                        "view.toolbar" => !self.workspace.hide_toolbar,
                        "macro.toggle" => e.macros.visible,
                        "macro.record" => e.macros.recording,
                        _ => false,
                    },
                };
                let title = match id {
                    "tab.close" if self.side => "分割を解除",
                    "tab.pin" if self.pinned => "タブの固定を解除",
                    "tab.pin" => "タブを固定",
                    "view.toolbar" => "ツールバー",
                    "view.sidebar" => "フォルダペイン",
                    "macro.toggle" => "マクロ欄",
                    "macro.record" if e.macros.recording => "記録を停止",
                    "macro.record" => "マクロの記録を開始",
                    "view.text" => "テキスト",
                    _ => &row.name,
                };
                if !(self.side
                    && matches!(
                        cmd,
                        Command::Undo
                            | Command::Redo
                            | Command::Source(..)
                            | Command::Save
                            | Command::SaveCopy
                            | Command::SaveUtf8
                    ))
                {
                    reason = e.unavailable(cmd, cx);
                }
                if self.side
                    && matches!(
                        cmd,
                        Command::Show(_)
                            | Command::TableLayout(_)
                            | Command::Simple
                            | Command::TableHeader
                            | Command::Markdown(_)
                            | Command::Json(_)
                            | Command::Format(_)
                    )
                {
                    reason = Some("分割元のペインへ移動してください");
                }
                // Menu commands target the document. Do not edit it while
                // the user is entering a filter, search or macro name.
                if !self.side && !e.input.read(cx).focused(self.window) {
                    let grid = e.grid.focus.is_focused(self.window);
                    let tree = e.tree.focus.is_focused(self.window);
                    if matches!(cmd, Command::Source(..))
                        && !(matches!(cmd, Command::Source("c", _)) && (grid || tree))
                    {
                        reason = Some("原文に移動してください");
                    }
                    if (self.filter
                        || e.find.visible
                            && e.find
                                .fields()
                                .iter()
                                .any(|f| e.find.field(*f).read(cx).focused(self.window))
                        || e.macros.visible
                            && (e.macros.name.read(cx).focused(self.window)
                                || e.macros.count.read(cx).focused(self.window)))
                        && matches!(
                            cmd,
                            Command::Undo
                                | Command::Redo
                                | Command::Markdown(_)
                                | Command::Format(_)
                                | Command::Json(_)
                                | Command::Macro(automation::Action::Play(_))
                        )
                    {
                        reason = Some("文書に移動してください");
                    }
                }
                (title.to_string(), Job::Run(cmd.clone()))
            }
        };
        Item {
            title,
            checked,
            reason,
            job,
        }
    }
    fn detached(&self) -> bool {
        self.editor.projection.is_some()
    }
    fn compact(&self) -> bool {
        self.width < 620.
    }
    fn brand_width(&self) -> f32 {
        if self.width < 366. {
            0.
        } else if self.compact() {
            39.
        } else {
            119.
        }
    }
    fn head_width(&self, width: f32) -> f32 {
        if self.width < 366. {
            return width - 14.;
        }
        if self.compact() { width - 12. } else { width }
    }
    fn x(&self, group: Group) -> f32 {
        self.brand_width()
            + HEADS
                .iter()
                .take_while(|h| h.0 != group)
                .map(|h| self.head_width(h.2))
                .sum::<f32>()
    }

    fn tool<T: Host>(
        &self,
        cx: &Context<T>,
        id: &'static str,
        glyph: &'static str,
        color: u32,
    ) -> Stateful<Div> {
        let item = self.item(id, cx);
        let mut label = hint(self.editor, id, &item.title);
        if let Some(why) = item.reason {
            label.push_str(&format!("（{why}）"));
        }
        let enabled = item.reason.is_none();
        let job = item.job;
        div()
            .id(id)
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .rounded_md()
            .size(px(33.))
            .when(item.checked, |d| d.bg(rgb(HOVER)))
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|d| d.bg(rgb(HOVER)))
                    .on_click(cx.listener(move |s, _, w, cx| activate(s, job.clone(), w, cx)))
            })
            .when(!enabled, |d| d.opacity(0.46))
            .tooltip(move |_, cx| tip(label.clone(), cx))
            .child(icon(glyph, 18., color))
    }
    fn button<T: Host>(
        &self,
        cx: &Context<T>,
        group: Group,
        name: &'static str,
        glyph: &'static str,
    ) -> Stateful<Div> {
        div()
            .id(name)
            .flex()
            .items_center()
            .justify_center()
            .size(px(32.))
            .rounded_md()
            .cursor_pointer()
            .flex_shrink_0()
            .hover(|d| d.bg(rgb(HOVER)))
            .when(self.state.open == Some(group), |d| d.bg(rgb(HOVER)))
            .tooltip(move |_, cx| tip(name.into(), cx))
            .on_click(cx.listener(move |s, _, _, cx| {
                s.menu().open(group, false);
                cx.notify()
            }))
            .child(icon(glyph, 17., INK))
    }
    pub fn header<T: Host>(&self, cx: &Context<T>) -> Div {
        let mut line = row(MENU_HEIGHT, OAT).child(
            div()
                .w(px(self.brand_width()))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .gap_2()
                .when(self.width >= 366., |d| d.child(icons::badge(27.)))
                .when(!self.compact(), |d| {
                    d.child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(BROWN))
                            .child("nisaba"),
                    )
                }),
        );
        for (group, title, width) in HEADS {
            line = line.child(
                div()
                    .id(title)
                    .w(px(self.head_width(width)))
                    .flex_shrink_0()
                    .h(px(31.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .when(self.compact(), |d| d.text_xs())
                    .when(self.state.open == Some(group), |d| {
                        d.bg(rgb(HOVER)).text_color(rgb(OLIVE))
                    })
                    .cursor_pointer()
                    .hover(|d| d.bg(rgb(HOVER)))
                    .on_mouse_move(cx.listener(move |s, _, _, cx| {
                        let state = s.menu();
                        if state.open.is_some() && state.open != Some(group) {
                            state.open(group, false);
                            cx.notify()
                        }
                    }))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        let state = s.menu();
                        if state.open == Some(group) {
                            state.dismiss(cx)
                        } else {
                            state.open(group, false);
                            cx.notify()
                        }
                    }))
                    .child(title),
            );
        }
        line = line.child(div().flex_1()).when(self.width >= 447., |d| {
            d.child(self.tool(cx, "app.palette", "square-terminal", INK))
                .child(self.tool(cx, "app.preferences", "settings", INK))
                .pr_2()
        });
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .child(scrollbar::strip("menu-heads", line, MENU_HEIGHT))
            .when(!self.workspace.hide_toolbar, |d| {
                d.child(scrollbar::strip("toolbar", self.toolbar(cx), TOOL_HEIGHT))
            })
    }
    fn toolbar<T: Host>(&self, cx: &Context<T>) -> Div {
        let e = self.editor;
        let mode = e.tab().mode;
        let options = &e.input.read(cx).settings().options;
        let labels = layouts(mode);
        let cost = match mode {
            Mode::Text => 0.,
            Mode::Markdown => 326.,
            _ => 211.,
        };
        let space = self.width - if self.width < 366. { 0. } else { cost };
        let mut d = row(TOOL_HEIGHT, PAPER)
            .px_3()
            .when(space >= 248., |d| {
                d.child(self.tool(cx, "file.new", "file-plus-2", INK))
                    .child(self.tool(cx, "file.open", "folder-open", INK))
            })
            .when(space >= 170., |d| {
                d.child(self.tool(cx, "file.save", "save", OLIVE))
            })
            .when(space >= 330., |d| {
                d.child(rule())
                    .child(self.tool(cx, "edit.undo", "undo-2", INK))
                    .child(self.tool(cx, "edit.redo", "redo-2", INK))
            })
            .when(space >= 420., |d| {
                d.child(rule())
                    .child(self.tool(cx, "search.find", "search", INK))
                    .child(self.tool(cx, "search.replace", "replace", INK))
            });
        if e.macros.playing() {
            d = d.child(self.tool(cx, "@stop", "square", GOLD));
        } else if space >= 510. || e.macros.recording {
            d = d
                .child(rule())
                .child(self.tool(
                    cx,
                    "macro.record",
                    if e.macros.recording {
                        "square"
                    } else {
                        "circle-dot"
                    },
                    GOLD,
                ))
                .when(!e.macros.recording, |d| {
                    d.child(self.tool(cx, "macro.play", "play", INK))
                });
        }
        d = d
            .child(div().flex_1())
            .when(
                options.seere_button && !mode.structured() && space >= 645.,
                |d| {
                    d.child(
                        self.tool(cx, "seere.open", "external-link", OLIVE)
                            .w(px(113.))
                            .gap_1()
                            .text_xs()
                            .text_color(rgb(OLIVE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if e.linking {
                                "連携中…"
                            } else {
                                "seere で開く"
                            }),
                    )
                },
            )
            .child(self.button(cx, More, "その他の操作", "ellipsis"));
        let show_icons = space >= 200.;
        let format_label = if mode == Mode::Text {
            "テキスト"
        } else {
            mode.name()
        };
        d = d.child(
            self.button(cx, Format, "文書形式", "chevron-down")
                .w_auto()
                .px_2()
                .gap_1()
                .text_xs()
                .when(space >= 180. || mode == Mode::Text, |d| {
                    d.child(format_label)
                }),
        );
        if !labels.is_empty() && self.width >= 366. {
            let mut switch = div()
                .flex()
                .items_center()
                .flex_shrink_0()
                .rounded_md()
                .p(px(2.))
                .border_1()
                .border_color(rgb(LINE))
                .bg(rgb(OAT));
            for &(id, title, glyph) in labels {
                let item = self.item(id, cx);
                let ink = if item.checked { PAPER } else { INK };
                let label = item.reason.map_or_else(
                    || hint(e, id, &item.title),
                    |why| format!("{}（{why}）", item.title),
                );
                let job = item.job;
                switch = switch.child(
                    div()
                        .id(id)
                        .h(px(26.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap_1()
                        .px_2()
                        .rounded_md()
                        .text_xs()
                        .text_color(rgb(ink))
                        .when(item.checked, |d| {
                            d.bg(rgb(OLIVE)).font_weight(FontWeight::SEMIBOLD)
                        })
                        .when(!item.checked, |d| d.hover(|d| d.bg(rgb(HOVER))))
                        .tooltip(move |_, cx| tip(label.clone(), cx))
                        .when(item.reason.is_none(), |d| {
                            d.cursor_pointer().on_click(
                                cx.listener(move |s, _, w, cx| activate(s, job.clone(), w, cx)),
                            )
                        })
                        .when(item.reason.is_some(), |d| d.opacity(0.55))
                        .when(show_icons, |d| d.child(icon(glyph, 14., ink)))
                        .child(title),
                );
            }
            d = d.child(switch);
        }
        d
    }
}

fn menu_icon(id: &str) -> Option<&'static str> {
    Some(match id {
        "file.new" => "file-plus-2",
        "file.open" => "folder-open",
        "file.save" => "save",
        "folder.add" => "folder-plus",
        "file.copyPath" | "edit.copy" => "copy",
        "file.reveal" => "locate",
        "edit.undo" => "undo-2",
        "edit.redo" => "redo-2",
        "edit.cut" => "scissors",
        "edit.paste" => "clipboard",
        "search.find" => "search",
        "search.replace" => "replace",
        "search.grep" => "folder-search",
        "app.palette" => "square-terminal",
        "app.keyboard" => "keyboard",
        "app.preferences" => "settings",
        "view.splitRight" => "columns-2",
        "view.splitBelow" => "rows-2",
        "view.window" | "window.new" => "app-window",
        "tab.pin" => "pin",
        "tab.close" => "x",
        "tab.reopen" | "session.recovery" => "history",
        "seere.open" => "external-link",
        "macro.record" => "circle-dot",
        "macro.play" => "play",
        "@main" => "arrow-left",
        "@close" => "x",
        _ => return None,
    })
}

fn rule() -> Div {
    div()
        .h(px(18.))
        .w(px(1.))
        .bg(rgb(LINE))
        .mx_2()
        .flex_shrink_0()
}
fn row(height: f32, color: u32) -> Div {
    div()
        .flex()
        .items_center()
        .h(px(height))
        .flex_shrink_0()
        .bg(rgb(color))
        .border_b_1()
        .border_color(rgb(LINE))
}

#[derive(Clone)]
struct Drag(EntityId, usize, String);
impl Render for Drag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .bg(rgb(OAT))
            .text_color(rgb(OLIVE))
            .rounded_md()
            .px_3()
            .py_1()
            .child(self.2.clone())
    }
}

pub struct TabLabel {
    pub index: usize,
    pub revision: Revision,
    pub title: String,
    pub mode: Mode,
    pub dirty: bool,
    pub pinned: bool,
}

impl Bars<'_> {
    pub fn tabs<T: Host>(
        &self,
        labels: impl Iterator<Item = TabLabel>,
        active: usize,
        scroll: &ScrollHandle,
        cx: &Context<T>,
    ) -> Div {
        let mut strip = div().flex().items_center();
        let owner = cx.entity_id();
        for TabLabel {
            index: i,
            revision,
            title,
            mode,
            dirty,
            pinned,
        } in labels
        {
            let (glyph, color) = match mode {
                Mode::Markdown => ("file-text", OLIVE),
                Mode::Text => ("file-text", MUTED),
                Mode::Tsv | Mode::Csv => ("table-2", OLIVE),
                _ => ("braces", GOLD),
            };
            let drag = Drag(owner, i, title.clone());
            // Siblings rather than nested click targets. Closing must not select
            // the tab or initiate a reorder, especially for a background tab.
            let label = div()
                .id(("tab-label", i))
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .pl_2()
                .pr_1()
                .h_full()
                .on_click(cx.listener(move |s, _, w, cx| s.run(Command::Tab(i), w, cx)))
                .on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                .child(icon(glyph, 15., color))
                .when(pinned, |d| d.child(icon("pin", 13., BROWN)))
                .child(div().whitespace_nowrap().child(title.clone()))
                .when(dirty, |d| {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .size(px(7.))
                            .bg(rgb(GOLD))
                            .rounded_full(),
                    )
                });
            let close = div()
                .id(("tab-close", i))
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .size(px(22.))
                .rounded_md()
                .hover(|d| d.bg(rgb(LINE)))
                .tooltip(move |_, cx| tip(format!("「{title}」を閉じる"), cx))
                .on_click(
                    cx.listener(move |s, _, w, cx| s.run(Command::CloseLabel(revision), w, cx)),
                )
                .child(icon("x", 14., MUTED));
            strip = strip.child(
                div()
                    .id(("tab", i))
                    .flex()
                    .items_center()
                    .pr_1()
                    .h(px(37.))
                    .mt(px(4.))
                    .flex_shrink_0()
                    .rounded_t_md()
                    .border_t_2()
                    .border_color(rgb(0xf0ede4))
                    .text_color(rgb(MUTED))
                    .cursor_pointer()
                    .when(i == active, |d| {
                        d.bg(rgb(PAPER))
                            .border_color(rgb(OLIVE))
                            .text_color(rgb(INK))
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .hover(|d| d.bg(rgb(HOVER)))
                    .on_drop(cx.listener(move |s, from: &Drag, w, cx| {
                        if from.0 == owner {
                            s.run(
                                Command::Workspace(workspace::Action::Reorder(from.1, i)),
                                w,
                                cx,
                            )
                        }
                    }))
                    .child(label)
                    .child(close),
            );
        }
        row(TAB_HEIGHT, 0xf0ede4)
            .px_1()
            .child(self.tool(cx, "view.sidebar", "panel-left", INK))
            .child(
                scrollbar::tracked(
                    "tabs",
                    strip.child(self.tool(cx, "file.new", "plus", INK)),
                    scroll,
                )
                .flex_1()
                .h_full(),
            )
            .child(self.tool(
                cx,
                "view.splitRight",
                "columns-2",
                if self.split { OLIVE } else { INK },
            ))
            .child(self.button(cx, Tabs, "タブの操作", "ellipsis"))
            .child(self.tool(cx, "tab.close", "x", INK))
    }

    // The popup never takes keyboard focus from the editor. A captured key
    // cannot also insert a newline or move the document caret.
    pub fn bind<T: Host>(&self, root: Stateful<Div>, cx: &Context<T>) -> Stateful<Div> {
        let Some(group) = self.state.open else {
            if keymap::owner(&self.editor.keyboard.map, "F10").is_some()
                || self.editor.macros.playing()
                || self.editor.input.read(cx).composing()
                || self.editor.find.composing(cx)
                || self.editor.macros.composing(cx)
            {
                return root;
            }
            return root.capture_key_down(cx.listener(|s, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "f10"
                    && !e.keystroke.modifiers.modified()
                    && !e.is_held
                    && !e.prefer_character_input
                {
                    w.prevent_default();
                    cx.stop_propagation();
                    s.menu().open(File, true);
                    cx.notify();
                }
            }));
        };
        let top = match group {
            Tabs => {
                if self.workspace.hide_toolbar {
                    TAB_HEIGHT
                } else {
                    TOOL_HEIGHT + TAB_HEIGHT
                }
            }
            More | Format => TOOL_HEIGHT,
            _ => 0.,
        };
        let top = f32::min(top, (self.height - MENU_HEIGHT - 116.).max(0.));
        let width = (self.width - 12.).min(378.);
        let x = match group {
            Tabs | More | Format => self.width - width - 7.,
            _ => self.x(group).min(self.width - width - 6.),
        };
        let mut jobs = Vec::new();
        let mut menu = div()
            .id("menu-list")
            .absolute()
            .top(px(top))
            .left(px(x.max(0.)))
            .w(px(width))
            .max_h(px((self.height - MENU_HEIGHT - top - 6.).max(40.)))
            .flex()
            .flex_col()
            .bg(rgb(PAPER))
            .rounded_md()
            .shadow_lg()
            .border_1()
            .border_color(rgb(LINE))
            .p_1()
            .track_scroll(&self.state.scroll)
            .overflow_y_scroll()
            .occlude();
        for (i, id) in group
            .ids(self.editor.tab().mode, self.detached())
            .into_iter()
            .enumerate()
        {
            let item = self.item(id, cx);
            let disabled = item.reason.is_some();
            let right = keys(self.editor, id);
            let tooltip = if let Some(reason) = item.reason {
                format!("{}（{reason}）", item.title)
            } else {
                hint(self.editor, id, &item.title)
            };
            let job = (!disabled).then_some(item.job);
            jobs.push(job.clone());
            menu = menu.child(
                div()
                    .id(("menu-item", i))
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .h(px(30.))
                    .px_2()
                    .gap_2()
                    .rounded_sm()
                    .when(
                        i > 0
                            && matches!(
                                id,
                                "file.save"
                                    | "file.actions"
                                    | "seere.open"
                                    | "tab.close"
                                    | "edit.cut"
                                    | "edit.cursorUp"
                                    | "search.grep"
                                    | "view.window"
                                    | "tab.previous"
                                    | "@format"
                                    | "app.palette"
                                    | "table.simple"
                                    | "markdown.heading"
                                    | "json.format"
                                    | "@main"
                            ),
                        |d| d.border_t_1().border_color(rgb(LINE)),
                    )
                    .when(self.state.cursor == Some(i), |d| d.bg(rgb(HOVER)))
                    .when(disabled, |d| d.opacity(0.52))
                    .on_mouse_move(cx.listener(move |s, _, _, cx| {
                        let state = s.menu();
                        if state.cursor != Some(i) {
                            state.cursor = Some(i);
                            cx.notify();
                        }
                    }))
                    .tooltip(move |_, cx| tip(tooltip.clone(), cx))
                    .when_some(job, |d, job| {
                        d.cursor_pointer().on_click(
                            cx.listener(move |s, _, w, cx| activate(s, job.clone(), w, cx)),
                        )
                    })
                    .child(div().w(px(15.)).when_some(
                        if item.checked {
                            Some("check")
                        } else {
                            menu_icon(id)
                        },
                        |d, g| d.child(icon(g, 15., if item.checked { OLIVE } else { MUTED })),
                    ))
                    .child(
                        scrollbar::horizontal(
                            ("menu-label", i),
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .min_w_full()
                                .h_full()
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .child(div().flex_grow_1().flex_shrink_0().child(item.title))
                                .child(div().text_xs().text_color(rgb(MUTED)).child(right)),
                        )
                        .flex_1()
                        .h_full(),
                    ),
            );
        }
        root.relative()
            .child(
                div()
                    .absolute()
                    .top(px(MENU_HEIGHT))
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .child(div().absolute().inset_0().occlude().on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|s, _, w, cx| {
                            w.prevent_default();
                            cx.stop_propagation();
                            s.menu().dismiss(cx)
                        }),
                    ))
                    .child(menu),
            )
            .capture_key_down(cx.listener(move |s, e: &KeyDownEvent, w, cx| {
                w.prevent_default();
                cx.stop_propagation();
                let state = s.menu();
                let n = jobs.len();
                let key = e.keystroke.key.as_str();
                match key {
                    "left" | "right" => state.open(group.next(key == "left"), true),
                    "down" | "up" | "home" | "end" => {
                        let i = match key {
                            "home" => 0,
                            "end" => n - 1,
                            "down" => state.cursor.map_or(0, |i| (i + 1) % n),
                            _ => state.cursor.map_or(n - 1, |i| (i + n - 1) % n),
                        };
                        state.cursor = Some(i);
                        state.scroll.scroll_to_item(i);
                    }
                    "enter" | "space" if !e.is_held => {
                        if let Some(job) = state.cursor.and_then(|i| jobs.get(i)?.clone()) {
                            activate(s, job, w, cx);
                        }
                    }
                    "escape" | "f10" => state.dismiss(cx),
                    _ => (),
                }
                cx.notify()
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn menus_use_registered_commands_in_both_windows() {
        let items = commands::catalog(&[]);
        for mode in [
            Mode::Text,
            Mode::Tsv,
            Mode::Csv,
            Mode::Markdown,
            Mode::Json,
            Mode::Jsonc,
            Mode::Jsonl,
            Mode::Ndjson,
        ] {
            for group in HEADS.iter().map(|h| h.0).chain([Format, More, Tabs]) {
                let main = group.ids(mode, false);
                let detached = group.ids(mode, true);
                let shared = main.len().min(detached.len()) - usize::from(group == Windows);
                assert_eq!(&main[..shared], &detached[..shared]);
                for ids in [main, detached] {
                    assert!(!ids.is_empty());
                    for (i, id) in ids.iter().enumerate() {
                        assert!(!ids[..i].contains(id));
                        assert!(
                            matches!(*id, "@panes" | "@main" | "@close" | "@format")
                                || items.iter().any(|r| r.id == *id),
                            "{id}"
                        );
                    }
                }
            }
        }
    }

    #[::core::prelude::v1::test]
    fn keyboard_steps_wrap_and_scroll_is_reset_on_menu_change() {
        assert_eq!(File.next(true), Windows);
        assert_eq!(Windows.next(false), File);
        let mut menu = State::default();
        menu.open(Search, true);
        assert_eq!(menu.cursor, Some(0));
        menu.open(Tabs, false);
        assert_eq!(menu.cursor, None);
    }
}
