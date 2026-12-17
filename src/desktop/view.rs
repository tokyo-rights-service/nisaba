use super::*;
mod aux_list;
mod find_bar;
mod grid;
mod json_pane;
mod notes;
pub(crate) mod sidebar;
mod splits;
pub(super) use grid::Grid;
pub(crate) use splits::FormatSplit;
mod macro_bar;
mod palette;
mod preferences_panel;
use crate::theme::rgb;
use unicode_segmentation::UnicodeSegmentation;

const OLIVE: u32 = 0x586531;
const HAIR: u32 = 0xe1ded2;
const PAPER: u32 = 0xfffefa;
const OAT: u32 = 0xf7f5ee;
const BROWN: u32 = 0x803f21;
const MUTED: u32 = 0x736e60;

fn bar() -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .px_3()
        .h(px(43.))
        .flex_shrink_0()
        .border_b_1()
        .border_color(rgb(HAIR))
}

fn button(
    cx: &Context<Editor>,
    label: impl Into<SharedString>,
    cmd: Command,
    active: bool,
) -> impl IntoElement {
    let label = label.into();
    div()
        .id(label.clone())
        .cursor_pointer()
        .px_3()
        .py_1()
        .rounded_md()
        .flex_shrink_0()
        .when(active, |d| d.bg(rgb(OLIVE)).text_color(rgb(PAPER)))
        .when(!active, |d| d.hover(|s| s.bg(rgb(0xe9ecd9))))
        .on_click(cx.listener(move |s, _, win, cx| s.dispatch(cmd.clone(), win, cx)))
        .child(label)
}

impl Editor {
    fn editor_panel(&self, panel: &Panel, cx: &Context<Self>) -> impl IntoElement {
        let input = self.input.read(cx);
        let title = |s| {
            div()
                .text_lg()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(BROWN))
                .child(s)
        };
        let mut card = div()
            .flex()
            .flex_col()
            .bg(rgb(PAPER))
            .gap_3()
            .w(px(530.))
            .max_w_full()
            .p_5()
            .rounded_lg()
            .shadow_lg();
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap_2();
        match panel {
            Panel::Recovery => {
                let dirty = self
                    .tabs
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| t.file.document().dirty());
                let count = dirty.clone().count();
                card = card
                    .child(title("復旧と未保存の文書"))
                    .child(self.recovery.status());
                if !self.recovery.warning.is_empty() {
                    card = card.child(
                        div()
                            .text_color(rgb(BROWN))
                            .child(self.recovery.warning.clone()),
                    );
                }
                if !self.recovery.report.is_empty() {
                    card = card.child(
                        div()
                            .text_sm()
                            .p_2()
                            .rounded_md()
                            .bg(rgb(OAT))
                            .child(format!("今回の起動時　{}", self.recovery.report)),
                    );
                }
                card = card.child(format!("全ウィンドウの未保存文書　{count} 件"));
                for (index, tab) in dirty {
                    let doc = tab.file.document();
                    let revision = doc.revision();
                    let location = self.window_labels(index);
                    let label = format!("{}　{}　{} B", tab.title(), location, doc.buffer().len());
                    let path = tab
                        .file
                        .path()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| {
                            if tab.rescued.is_some() {
                                "救出した内容は別名で保存してください".into()
                            } else {
                                let text = doc.buffer();
                                let mut end = text.len().min(120);
                                while !text.is_char_boundary(end) {
                                    end -= 1;
                                }
                                let preview =
                                    text.slice(0..end).map(|s| s.text()).unwrap_or_default();
                                let first = preview.trim().lines().next().unwrap_or("");
                                format!("保存先未指定　{first}")
                            }
                        });
                    card = card.child(
                        div()
                            .id(("unsaved", index))
                            .cursor_pointer()
                            .flex()
                            .flex_col()
                            .flex_shrink_0()
                            .p_2()
                            .rounded_md()
                            .bg(rgb(OAT))
                            .hover(|d| d.bg(rgb(HAIR)))
                            .child(div().text_color(rgb(OLIVE)).child(label))
                            .child(scrollbar::strip(
                                ("unsaved-path", index),
                                div().text_xs().child(path),
                                22.,
                            ))
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.dispatch(Command::ShowUnsaved(revision), w, cx)
                            })),
                    );
                }
                if self.recovery.enabled() {
                    card = card.child(div().text_xs().text_color(rgb(MUTED)).child(
                        "確定済みの本文や変更、窓の状態を端末内に記録します。原本は更新しません。",
                    ));
                    if let Some(path) = placement::directory() {
                        card = card.child(
                            div()
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .child(path.join("recovery").display().to_string()),
                        );
                    }
                    actions =
                        actions.child(button(cx, "今すぐ記録", Command::RecordSession, false));
                }
                actions = actions.child(button(cx, "閉じる", Command::DismissPanel, true));
            }
            Panel::Views => {
                card = card.child(title("分割・別窓")).child(self.view_choices(cx));
                actions = actions.child(button(cx, "閉じる", Command::DismissPanel, false));
            }
            Panel::Markdown(p) => {
                card = card
                    .child(title("Markdown 表として貼り付け"))
                    .child(notes::paste_card(p, cx));
                actions = actions.child(button(cx, "キャンセル", Command::DismissPanel, false));
                if p.converted
                    .as_ref()
                    .is_ok_and(|c| !c.has_breaks || p.breaks)
                {
                    actions = actions.child(button(
                        cx,
                        "貼り付け",
                        Command::Markdown(md::Action::Apply),
                        true,
                    ));
                }
            }
            Panel::Display => {
                let mut row = div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .bg(rgb(OAT))
                    .p_1()
                    .rounded_md();
                for (name, toggle) in input
                    .labels()
                    .into_iter()
                    .chain([(input.guide_label(), input::Toggle::Guide)])
                {
                    row = row.child(button(cx, name, Command::ToggleGuides(toggle), false));
                }
                let mut marks = div().flex().flex_wrap().gap_1();
                for (name, toggle, active) in input.choices() {
                    marks = marks.child(button(cx, name, Command::ToggleGuides(toggle), active));
                }
                card = card
                    .child(title("原文の表示設定"))
                    .child(row)
                    .child(
                        div()
                            .text_color(rgb(MUTED))
                            .text_xs()
                            .child("空白・改行記号　　選択した項目を表示します"),
                    )
                    .child(marks)
                    .child(
                        div()
                            .border_t_1()
                            .border_color(rgb(HAIR))
                            .pt_2()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(if cfg!(target_os = "macos") {
                                "⌘＋クリックでカーソル追加　Option＋ドラッグで矩形選択　Esc で解除"
                            } else {
                                "Ctrl＋クリックでカーソル追加　Alt＋ドラッグで矩形選択　Esc で解除"
                            }),
                    );
                actions = actions
                    .child(button(
                        cx,
                        "表示を初期化",
                        Command::ToggleGuides(input::Toggle::Reset),
                        false,
                    ))
                    .child(div().flex_1())
                    .child(button(
                        cx,
                        "すべての設定",
                        Command::Keyboard(keyboard::Action::Preferences(
                            options_panel::Action::Open,
                        )),
                        false,
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child("変更は自動保存"),
                    )
                    .child(button(cx, "閉じる", Command::DismissPanel, true));
            }
            Panel::Existing(rev) => {
                card = card
                    .child(title("nisaba に未保存の変更があります"))
                    .child(
                        self.tabs
                            .iter()
                            .find(|t| t.file.document().same_document(*rev))
                            .map_or_else(|| "文書が閉じられました".to_string(), Tab::title),
                    )
                    .child(
                        "原本の再読み込みとセル移動を保留しました。編集中のタブを表示しますか？",
                    );
                actions = actions
                    .child(button(cx, "キャンセル", Command::DismissPanel, false))
                    .child(button(
                        cx,
                        "編集中のタブを表示",
                        Command::Seere(seere::Action::Existing),
                        true,
                    ));
            }
            Panel::Seere(plan) => {
                use seere::Action::*;
                let link = |label, action, on| button(cx, label, Command::Seere(action), on);
                card = card.child(title(if plan.selection { "選択範囲を seere にコピー" } else { "seere で開く" }))
                  .child(scrollbar::strip("seere-title",div().child(self.seere_title(cx)),26.))
                  .child(div().flex().flex_wrap().gap_2()
                    .child(link("CSV",Csv,plan.layout.csv))
                    .child(link("TSV",Tsv,!plan.layout.csv))
                    .child(link(if plan.layout.header==0 {"見出しなし"} else {"見出しあり"},Header,plan.layout.header!=0)))
                  .child(div().text_sm().text_color(rgb(MUTED)).child(if plan.selection{
                     "選択したテキストを指定の区切りで表として開きます。原本は変更しません。"
                  } else if plan.dirty {
                     "保存すると原本を開きます。一時コピーは現在の内容を渡し、編集状態を保ちます。"
                  } else {
                     "指定の区切りで保存済みの原本を開きます。"
                  }));
                actions = actions.child(button(cx, "キャンセル", Command::DismissPanel, false));
                if plan.dirty || plan.selection {
                    actions = actions.child(link("一時コピーを渡す", Copy, plan.selection));
                }
                if !plan.selection {
                    actions = actions.child(link(
                        if plan.dirty {
                            "保存して開く"
                        } else {
                            "原本を開く"
                        },
                        Original,
                        true,
                    ));
                }
            }
            Panel::Paste(request) => {
                card=card.child(title("複数箇所への貼り付け"))
                    .child(format!("コピーした内容は {} 行、選択は {} か所です。各位置にすべての行を貼り付けますか？",request.lines,input.selection_count()));
                actions = actions
                    .child(button(cx, "キャンセル", Command::DismissPanel, false))
                    .child(button(
                        cx,
                        "各位置に全文を貼り付け",
                        Command::PasteAll,
                        true,
                    ));
            }
        }
        if !self.notice.is_empty() {
            card = card.child(div().text_color(rgb(BROWN)).child(self.notice.clone()));
        }
        div()
            .id("editor-panel")
            .absolute()
            .inset_0()
            .occlude()
            .track_focus(&self.file_focus)
            .bg(rgba(0x37251540))
            .flex()
            .items_center()
            .justify_center()
            .child(
                card.id("panel-card")
                    .max_h_full()
                    .overflow_y_scroll()
                    .child(actions),
            )
    }

    fn file_dialog(&self, menu: &operations::Menu, cx: &Context<Self>) -> impl IntoElement {
        use file_ops::Operation::*;
        use operations::Action::*;
        let action =
            |label: &'static str, cmd, active| button(cx, label, Command::Files(cmd), active);
        let mut panel = div()
            .w(px(490.))
            .max_w_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_5()
            .bg(rgb(PAPER))
            .rounded_lg()
            .shadow_lg()
            .child(scrollbar::strip(
                "file-name",
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(BROWN))
                    .child(workspace::name(&menu.path)),
                32.,
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(menu.path.display().to_string()),
            );
        if menu.busy {
            panel = panel.child("処理中…");
        } else if let Some(op) = menu.operation {
            let label = match op {
                NewFile => "ファイルを作成",
                NewFolder => "フォルダを作成",
                Duplicate => "複製",
                Rename => "名前を変更",
                Trash => "ごみ箱に移動",
                Browse => "場所を開く",
            };
            if op == Duplicate {
                panel = panel.child("保存済みの内容を同じフォルダに複製します。");
            }
            if op == Trash {
                panel = panel.child(if menu.dir {
                    "配下の項目を含め、ごみ箱に移動しますか？"
                } else {
                    "ごみ箱に移動しますか？"
                });
            }
            let mut blocked = false;
            if matches!(op, Trash | Rename) {
                let tabs: Vec<_> = self
                    .document_owner(cx)
                    .unwrap_or(self)
                    .tabs
                    .iter()
                    .filter(|t| t.file.path().is_some_and(|p| p.starts_with(&menu.path)))
                    .collect();
                if !tabs.is_empty() {
                    blocked = op == Trash;
                    let dirty = tabs.iter().filter(|t| t.file.document().dirty()).count();
                    panel = panel.child(div().text_color(rgb(BROWN)).child(format!(
                        "対象のタブ {} 件（未保存 {} 件）　{}",
                        tabs.len(),
                        dirty,
                        if op == Trash {
                            "先に閉じてください"
                        } else {
                            "変更後も編集を継続できます"
                        }
                    )));
                }
            }
            if menu.naming() {
                panel = panel.child(
                    div()
                        .h(px(36.))
                        .border_1()
                        .border_color(rgb(OLIVE))
                        .rounded_md()
                        .child(self.file_name.clone()),
                );
            }
            panel = panel.child(
                div()
                    .flex()
                    .justify_end()
                    .flex_wrap()
                    .gap_2()
                    .child(action("キャンセル", Cancel, false))
                    .when(!blocked, |d| d.child(action(label, Confirm, true))),
            );
        } else {
            let mut items = div().flex().flex_wrap().gap_2();
            if menu.dir {
                items = items
                    .child(action("新規ファイル", Choose(NewFile), true))
                    .child(action("新規フォルダ", Choose(NewFolder), false));
            } else {
                items = items.child(action("複製", Choose(Duplicate), false));
            }
            items = items
                .child(action("名前変更", Choose(Rename), false))
                .child(action("場所を開く", Choose(Browse), false))
                .child(action("フルパスをコピー", CopyPath, false))
                .child(action("ごみ箱へ…", Choose(Trash), false));
            panel = panel
                .child(items)
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .child(action("キャンセル", Cancel, false)),
                );
        }
        if !self.notice.is_empty() {
            panel = panel.child(div().text_color(rgb(BROWN)).child(self.notice.clone()));
        }
        div()
            .absolute()
            .inset_0()
            .occlude()
            .track_focus(&self.file_focus)
            .bg(rgba(0x37251540))
            .flex()
            .items_center()
            .justify_center()
            .child(panel.id("file-card").max_h_full().overflow_y_scroll())
    }

    fn top(&self, cx: &Context<Self>) -> Div {
        let mut line = bar().bg(rgb(OAT)).child(
            div()
                .text_color(rgb(BROWN))
                .text_xl()
                .font_weight(FontWeight::BOLD)
                .mr_4()
                .id("nisaba-palette")
                .cursor_pointer()
                .on_click(cx.listener(|s, _, w, cx| {
                    s.dispatch(Command::Keyboard(keyboard::Action::Palette), w, cx)
                }))
                .child("nisaba"),
        );
        if let Some(confirm) = self.confirm {
            if let Confirm::Tab(revision) = confirm {
                let visible = || self.tabs.iter().filter(|t| !t.views.hidden);
                let Some((index, tab)) = visible()
                    .enumerate()
                    .find(|(_, t)| t.file.document().revision() == revision)
                else {
                    return line.child(button(cx, "戻る", Command::CancelQuit, true));
                };
                let title = tab.file.path().map_or_else(
                    || tab.title(),
                    |p| workspace::tab_label(p, visible().filter_map(|t| t.file.path())),
                );
                let text = format!("未保存  ・  {}  {}", index + 1, title);
                return line
                    .child(
                        scrollbar::horizontal(
                            "confirm-title",
                            div()
                                .id("confirm-tab")
                                .flex_shrink_0()
                                .child(text.clone())
                                .tooltip(move |_, cx| chrome::tip(text.clone(), cx)),
                        )
                        .w(px(262.))
                        .h(px(28.))
                        .flex_shrink_0(),
                    )
                    .child(button(
                        cx,
                        if self.recovery.protected() {
                            "今回の変更を破棄して閉じる"
                        } else {
                            "破棄して閉じる"
                        },
                        Command::DiscardTab(revision),
                        false,
                    ))
                    .child(button(cx, "戻る", Command::CancelQuit, true));
            }
            let keep = self.recovery.enabled();
            line = line.child("作業を終了しますか？");
            if keep {
                line = line.child(button(cx, "作業を残して終了", Command::KeepAndQuit, true));
            }
            return line
                .child(button(
                    cx,
                    if self.recovery.protected() {
                        "今回の変更を破棄して終了"
                    } else {
                        "すべて破棄して終了"
                    },
                    Command::DiscardAndQuit,
                    false,
                ))
                .child(button(cx, "戻る", Command::CancelQuit, !keep));
        }
        if let Some(draft) = &self.draft {
            return line
                .child(button(cx, "適用", Command::Apply, true))
                .child(button(cx, "キャンセル", Command::Cancel, false))
                .child(
                    scrollbar::horizontal(
                        "draft-label",
                        div()
                            .whitespace_nowrap()
                            .flex_shrink_0()
                            .child(draft.label.clone()),
                    )
                    .flex_1()
                    .h(px(28.)),
                );
        }
        line
    }

    fn tabs(&self, bars: &chrome::Bars<'_>, cx: &Context<Self>) -> Div {
        let visible = || {
            self.tabs
                .iter()
                .enumerate()
                .filter(|(_, t)| !t.views.hidden)
        };
        let labels = visible().map(|(i, tab)| chrome::TabLabel {
            index: i,
            revision: tab.file.document().revision(),
            mode: tab.mode,
            pinned: tab.pinned,
            dirty: tab.file.document().dirty(),
            title: tab.file.path().map_or_else(
                || tab.title(),
                |path| workspace::tab_label(path, visible().filter_map(|(_, t)| t.file.path())),
            ),
        });
        bars.tabs(labels, self.active, &self.workspace.tabs, cx)
    }

    fn sidebar(&self, cx: &Context<Self>) -> impl IntoElement {
        sidebar::panel(
            self,
            &self.filter,
            "",
            self.input.read(cx).settings().options.neutral,
            chrome::hint(self, "folder.add", "フォルダを追加"),
            cx,
        )
    }

    fn focus_format(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        if !self.table_visible() && self.grid.focus.is_focused(win) {
            self.input.update(cx, |i, cx| i.focus(win, cx));
        }
        if self.tree_only() && self.input.read(cx).focused(win) {
            self.tree.focus.focus(win, cx);
        } else if self.tree.focus.is_focused(win)
            && (self.tab().mode.dialect().is_none()
                || self.tab().tree.layout == tree::Layout::Source
                || self.draft.is_some())
        {
            self.input.update(cx, |i, cx| i.focus(win, cx));
        }
        if self.preview_only() && self.input.read(cx).focused(win) {
            self.preview.focus.focus(win, cx);
        } else if !self.preview_only() && self.preview.focus.is_focused(win) {
            self.input.update(cx, |i, cx| i.focus(win, cx));
        }
        if self.table_only() && self.input.read(cx).focused(win) {
            self.grid.focus.focus(win, cx);
        }
    }

    fn field_key(&mut self, ev: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let s = self;
        if s.draft.is_some() && !ev.prefer_character_input && !s.input.read(cx).composing() {
            let key = ev.keystroke.key.as_str();
            let mods = ev.keystroke.modifiers;
            if (key == "escape" && !mods.modified()) || (key == "enter" && mods.secondary(cx)) {
                w.prevent_default();
                cx.stop_propagation();
                if !ev.is_held {
                    s.dispatch(
                        if key == "escape" {
                            Command::Cancel
                        } else {
                            Command::Apply
                        },
                        w,
                        cx,
                    );
                }
                return true;
            }
        }
        false
    }

    fn edit_content(&mut self, width: f32, cx: &mut Context<Self>) -> Div {
        let content = div().flex().flex_1().min_w_0().min_h_0().overflow_hidden();
        if self.draft.is_none() && (self.preview_only() || self.tree_only() || self.table_only()) {
            return content.child(self.pane(width, cx));
        }
        let split = self.draft.is_none()
            && match self.tab().mode {
                Mode::Text => false,
                Mode::Markdown => self.tab().md.layout == md::Layout::Split,
                m if m.dialect().is_some() => self.tab().tree.layout == tree::Layout::Split,
                _ => self.table_visible(),
            };
        let widths = split.then(|| self.tab().format_split.columns(width));
        let input = self.input.read(cx);
        let content = content.child(
            div()
                .map(|d| match widths {
                    Some((left, _)) => d.flex_shrink_0().w(px(left)),
                    None => d.flex_1(),
                })
                .min_w_0()
                .relative()
                .h_full()
                .child(self.input.clone())
                .when(
                    self.projection.is_none()
                        && input.settings().options.character
                        && input.text().is_empty()
                        && !input.composing()
                        && self.tab().file.path().is_none()
                        && self.draft.is_none(),
                    |d| {
                        let side = px(232.);
                        d.child(
                            img(self.artwork.clone())
                                .absolute()
                                .top(px(99.))
                                .left(relative(0.5))
                                .ml(-side / 2.)
                                .size(side),
                        )
                    },
                ),
        );
        if let Some((_, right)) = widths {
            self.format_columns(content, right, cx)
        } else {
            content
        }
    }

    fn format_tools(&self, d: Div, cx: &Context<Self>) -> Div {
        d.when(self.draft.is_some() || !self.retry.is_empty(), |d| {
            d.child(self.modes(cx))
        })
        .when(
            self.projection.is_none()
                && self.draft.is_none()
                && self.retry.is_empty()
                && self.tab().file.is_streamed(),
            |d| d.child(chrome::stream(self.tab(), cx)),
        )
        .when(
            self.tab().mode.dialect().is_some() && self.draft.is_none(),
            |d| d.child(self.json_tools(cx)),
        )
        .when(
            self.tab().mode == Mode::Markdown && !self.preview_only(),
            |d| d.child(self.markdown_tools(cx)),
        )
    }

    fn modal_key(&mut self, ev: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let s = self;
        if s.panel.is_some() {
            cx.stop_propagation();
            w.prevent_default();
            if ev.keystroke.key == "escape" {
                s.dispatch(Command::DismissPanel, w, cx);
            } else if !ev.is_held && ev.keystroke.key == "enter" {
                if matches!(s.panel, Some(Panel::Markdown(_))) {
                    s.dispatch(Command::Markdown(md::Action::Apply), w, cx);
                    return true;
                }
                use seere::Action::*;
                let action = match &s.panel {
                    Some(Panel::Existing(_)) => Existing,
                    Some(Panel::Seere(p)) if p.selection => Copy,
                    Some(Panel::Seere(_)) => Original,
                    _ => return true,
                };
                s.dispatch(Command::Seere(action), w, cx);
            }
            return true;
        }
        if let Some(menu) = &s.file_menu {
            if !menu.busy && !s.file_name.read(cx).composing() {
                let action = match ev.keystroke.key.as_str() {
                    "escape" => operations::Action::Cancel,
                    "enter" if menu.naming() => operations::Action::Confirm,
                    _ => return true,
                };
                cx.stop_propagation();
                w.prevent_default();
                s.dispatch(Command::Files(action), w, cx);
            }
            return true;
        }
        false
    }
    fn focus_dialog(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        if self.keyboard.page == Some(keyboard::Page::Preferences)
            && self.file_focus.is_focused(win)
            && matches!(
                self.preferences.screen,
                options_panel::Screen::List | options_panel::Screen::Transfer(_)
            )
        {
            self.preference_focus(win, cx);
        }
        if self.panel.is_some() && !self.file_focus.is_focused(win) {
            self.file_focus.focus(win, cx);
        }
        if std::mem::take(&mut self.restore_focus)
            && self.file_menu.is_none()
            && self.keyboard.page.is_none()
        {
            self.input.update(cx, |input, cx| input.focus(win, cx));
        }
    }

    fn render_format(&mut self, win: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        self.focus_dialog(win, cx);
        self.focus_format(win, cx);
        let content = self.edit_content(self.projection.as_ref().unwrap().width, cx);
        let mut column = div().flex().flex_col().size_full().relative();
        if let Some(draft) = &self.draft {
            column = column.child(
                bar()
                    .bg(rgb(OAT))
                    .child(button(cx, "適用", Command::Apply, true))
                    .child(button(cx, "キャンセル", Command::Cancel, false))
                    .child(
                        scrollbar::horizontal(
                            "draft-label",
                            div()
                                .whitespace_nowrap()
                                .flex_shrink_0()
                                .child(draft.label.clone()),
                        )
                        .flex_1()
                        .h(px(28.)),
                    ),
            );
        }
        self.format_tools(column, cx)
            .when(self.macros.visible, |d| d.child(self.macro_bar(cx)))
            .when(self.find.visible, |d| d.child(self.find_bar(cx)))
            .child(content)
            .when(
                self.find.visible && (self.find.expanded || self.find.history_visible),
                |d| d.child(self.find_results(cx)),
            )
            .when_some(self.keyboard.page, |d, p| {
                if p == keyboard::Page::Preferences {
                    d.child(self.preferences_panel(win, cx))
                } else {
                    d.child(self.palette(p, win, cx))
                }
            })
            .when(!self.notice.is_empty(), |d| {
                d.child(
                    div()
                        .px_3()
                        .text_xs()
                        .text_color(rgb(BROWN))
                        .child(self.notice.clone()),
                )
            })
            .when_some(self.panel.as_ref(), |d, p| {
                d.child(self.editor_panel(p, cx))
            })
            .when_some(self.file_menu.as_ref(), |d, m| {
                d.child(self.file_dialog(m, cx))
            })
            .id("window-format")
            .capture_key_down(cx.listener(|s, ev: &KeyDownEvent, w, cx| {
                if s.keyboard.page.is_some() {
                    s.capture_panel_key(ev, w, cx);
                } else if s.file_menu.is_none() && s.panel.is_none() && !s.field_key(ev, w, cx) {
                    s.view_enter(ev, w, cx);
                }
            }))
            .on_key_down(cx.listener(|s, ev: &KeyDownEvent, w, cx| {
                if s.keyboard.page.is_some() {
                    return;
                }
                if s.macros.playing() && ev.keystroke.key == "escape" {
                    w.prevent_default();
                    cx.stop_propagation();
                    s.dispatch(Command::Macro(automation::Action::Stop), w, cx);
                } else if !s.modal_key(ev, w, cx)
                    && s.draft.is_none()
                    && !s.tree_key(ev, w, cx)
                    && !s.grid_key(ev, w, cx)
                    && !s.macro_keys(ev, w, cx)
                {
                    s.find_keys(ev, w, cx);
                }
            }))
    }

    fn modes(&self, cx: &Context<Self>) -> impl IntoElement {
        scrollbar::strip("mode-tools", self.mode_row(cx), 43.)
    }
    fn mode_row(&self, cx: &Context<Self>) -> Div {
        let mut line = bar();
        if let Some(draft) = &self.draft {
            if let Target::Token(n, kind) = &draft.target {
                return self.json_field(line, n, *kind, cx);
            }
            return line.child(if cfg!(target_os = "macos") {
                "セルの内容を編集　·　⌘ Enter で適用　Esc で取消"
            } else {
                "セルの内容を編集　·　Ctrl+Enter で適用　Esc で取消"
            });
        }
        if let Some(path) = self.retry.front() {
            let label = workspace::tab_label(path, self.retry.iter().map(PathBuf::as_path));
            line = line.child(
                div()
                    .min_w(px(100.))
                    .flex_grow_1()
                    .flex_shrink_0()
                    .child(format!(
                        "{}　文字コード指定（残り{}件）",
                        label,
                        self.retry.len()
                    )),
            );
            for ch in [
                Charset::Utf8,
                Charset::Cp932,
                Charset::EucJp,
                Charset::Iso2022Jp,
                Charset::Utf16Le,
                Charset::Utf16Be,
            ] {
                line = line.child(button(cx, ch.name(), Command::Retry(ch), false))
            }
            return line.child(button(cx, "取消", Command::Dismiss, false));
        }
        line
    }

    fn pane(&mut self, width: f32, cx: &mut Context<Self>) -> Div {
        match self.tab().mode {
            Mode::Tsv | Mode::Csv => self.table_pane(width, cx),
            Mode::Markdown => self.markdown_pane(cx),
            Mode::Text => unreachable!(),
            _ => self.json_pane(cx),
        }
    }
}

impl Render for Editor {
    fn render(&mut self, win: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let options = &self.input.read(cx).settings().options;
        theme::activate(
            options.neutral,
            match options.tone {
                preferences::Tone::System => matches!(
                    win.appearance(),
                    WindowAppearance::Dark | WindowAppearance::VibrantDark
                ),
                preferences::Tone::Light => false,
                preferences::Tone::Dark => true,
            },
        );
        if self.projection.is_some() {
            return self.render_format(win, cx);
        }
        self.focus_dialog(win, cx);
        let show_tree = self.workspace.sidebar
            && win.viewport_size().width >= px(self.workspace.width as f32 + sidebar::MIN_CONTENT);
        if !show_tree && self.filter.read(cx).focused(win) && !self.filter.read(cx).composing() {
            self.input.update(cx, |input, cx| input.focus(win, cx));
        }
        self.focus_format(win, cx);
        let width = f32::from(win.viewport_size().width)
            - if show_tree {
                self.workspace.width as f32
            } else {
                0.
            };
        let ratio = self
            .split()
            .filter(|s| !s.below)
            .map_or(1., |s| f32::from(s.percent) / 100.);
        let mut content = self.edit_content(width * ratio, cx);
        let secondary = self.views.side_focused(win, cx) && self.draft.is_none();
        if self.draft.is_none() && self.views.side().is_some() {
            if (secondary || self.input.read(cx).focused(win))
                && self.split().is_some_and(|s| s.focused != secondary)
            {
                for t in &mut self.tabs {
                    if let Some(split) = &mut t.views.split {
                        split.focused = secondary;
                    }
                }
                self.schedule(cx);
            }
            content = self.split_content(content, secondary, cx);
        }
        let modal = self.draft.is_some()
            || self.confirm.is_some()
            || self.file_menu.is_some()
            || self.panel.is_some()
            || self.keyboard.page.is_some();
        if modal {
            self.menu = Default::default();
        }
        let input = if secondary {
            self.views.side().unwrap().input.read(cx)
        } else {
            self.input.read(cx)
        };
        let position = if self.draft.is_some() {
            format!("{} 文字", input.text().graphemes(true).count())
        } else {
            input.status()
        };
        let file = if secondary {
            &self.side_tab().unwrap().file
        } else {
            &self.tab().file
        };
        let bars = chrome::Bars {
            editor: self,
            state: &self.menu,
            workspace: &self.workspace,
            width: win.viewport_size().width.into(),
            height: win.viewport_size().height.into(),
            pinned: self.tab().pinned,
            split: self.views.side().is_some(),
            side: secondary,
            window: win,
            filter: self.filter.read(cx).focused(win),
        };
        let footer = bar()
            .h(px(32.))
            .bg(rgb(OAT))
            .text_xs()
            .child(div().flex_shrink_0().child(position))
            .when(self.draft.is_none(), |d| {
                d.children(input.labels().into_iter().map(|(label, toggle)| {
                    div()
                        .id(label)
                        .px_1()
                        .cursor_pointer()
                        .text_color(rgb(OLIVE))
                        .hover(|s| s.bg(rgb(HAIR)))
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.dispatch(Command::ToggleGuides(toggle), w, cx)
                        }))
                        .child(label)
                }))
            })
            .when(self.draft.is_none(), |d| {
                d.child(button(cx, "表示設定", Command::Display, false))
            })
            .when(self.draft.is_none() && self.confirm.is_none(), |d| {
                d.child(button(cx, "復旧", Command::Recovery, false))
            })
            .when(!self.recovery.warning.is_empty(), |s| {
                s.child(
                    div()
                        .text_color(rgb(BROWN))
                        .flex_shrink_0()
                        .child(self.recovery.warning.clone()),
                )
            })
            .child(
                div()
                    .flex_grow_1()
                    .ml_3()
                    .text_color(rgb(if self.notice.is_empty() { MUTED } else { BROWN }))
                    .flex_shrink_0()
                    .child(if self.notice.is_empty() {
                        if file.is_streamed() && self.draft.is_none() {
                            let range = if secondary {
                                self.views.side().unwrap().page.clone()
                            } else {
                                self.tab().visible()
                            };
                            format!(
                                "表示範囲 {}–{} B ／ 既読本文 {} B",
                                range.start,
                                range.end,
                                file.document().buffer().len()
                            )
                        } else {
                            file.path()
                                .map(|p| p.display().to_string())
                                .unwrap_or_default()
                        }
                    } else {
                        self.notice.clone()
                    }),
            )
            .child(self.tab().mode.name())
            .child(div().ml_3().child(file.codec().charset.name()))
            .when(file.codec().bom, |d| d.child("BOM"));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(PAPER))
            .text_color(rgb(0x352f27))
            .text_sm()
            .font_family(if cfg!(target_os = "windows") {
                "Yu Gothic UI"
            } else if cfg!(target_os = "macos") {
                "Hiragino Sans"
            } else {
                "IPAGothic"
            })
            .id("editor")
            .on_drop(cx.listener(|s, paths: &ExternalPaths, win, cx| {
                if s.ready_to_open(cx).is_err() {
                    return;
                }
                s.open_paths(paths.paths().to_vec(), cx);
                s.input.update(cx, |input, cx| input.focus(win, cx));
            }))
            .capture_key_down(cx.listener(|s, ev: &KeyDownEvent, w, cx| {
                if s.menu.visible() || s.field_key(ev, w, cx) {
                    return;
                }
                if s.markdown_enter(ev, w, cx) {
                    return;
                }
                s.capture_panel_key(ev, w, cx);
            }))
            .on_key_down(cx.listener(|s, ev: &KeyDownEvent, w, cx| {
                if s.keyboard.page.is_some() {
                    return;
                }
                if s.modal_key(ev, w, cx) {
                    return;
                }
                let mods = ev.keystroke.modifiers;
                if s.macros.playing() && ev.keystroke.key == "escape" {
                    w.prevent_default();
                    cx.stop_propagation();
                    s.dispatch(Command::Macro(automation::Action::Stop), w, cx);
                    return;
                }
                use workspace::Action::Clear;
                if s.filter.read(cx).focused(w) {
                    if !s.filter.read(cx).composing()
                        && matches!(ev.keystroke.key.as_str(), "escape" | "enter" | "tab")
                    {
                        w.prevent_default();
                        cx.stop_propagation();
                        if ev.keystroke.key == "escape" {
                            s.dispatch(Command::Workspace(Clear), w, cx);
                        } else {
                            s.input.update(cx, |input, cx| input.focus(w, cx));
                        }
                    }
                    return;
                }
                if s.tree_key(ev, w, cx) || s.grid_key(ev, w, cx) {
                    return;
                }
                if s.macro_keys(ev, w, cx) {
                    return;
                }
                if s.find_keys(ev, w, cx) {
                    return;
                }
                if s.draft.is_some() || s.confirm.is_some() || ev.prefer_character_input {
                    return;
                }
                if !mods.modified() && matches!(ev.keystroke.key.as_str(), "pageup" | "pagedown") {
                    let side = s.views.side_focused(w, cx);
                    if (side && s.side_tab().is_some_and(|t| t.file.is_streamed()))
                        || (s.input.read(cx).focused(w) && s.tab().file.is_streamed())
                    {
                        w.prevent_default();
                        cx.stop_propagation();
                        let m = if ev.keystroke.key == "pageup" {
                            pages::Move::Back
                        } else {
                            pages::Move::Forward
                        };
                        s.dispatch(
                            if side {
                                Command::SidePage(Some(m))
                            } else {
                                Command::Navigate(m)
                            },
                            w,
                            cx,
                        );
                        return;
                    }
                }
                s.mapped_key(ev, w, cx);
            }))
            .child(if self.confirm.is_some() || self.draft.is_some() {
                scrollbar::strip("prompt", self.top(cx), 43.).into_any_element()
            } else {
                bars.header(cx).into_any_element()
            })
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .when(show_tree, |d| d.child(self.sidebar(cx)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(self.tabs(&bars, cx))
                            .map(|d| self.format_tools(d, cx))
                            .when(self.macros.visible, |d| d.child(self.macro_bar(cx)))
                            .when(self.find.visible, |d| d.child(self.find_bar(cx)))
                            .child(content)
                            .when(
                                self.find.visible
                                    && (self.find.expanded || self.find.history_visible),
                                |d| d.child(self.find_results(cx)),
                            ),
                    ),
            )
            .child(scrollbar::strip("footer", footer, 32.))
            .when(!modal, |d| bars.bind(d, cx))
            .when_some(self.keyboard.page, |d, p| {
                if p == keyboard::Page::Preferences {
                    d.child(self.preferences_panel(win, cx))
                } else {
                    d.child(self.palette(p, win, cx))
                }
            })
            .when_some(self.panel.as_ref(), |d, p| {
                d.child(self.editor_panel(p, cx))
            })
            .when_some(self.file_menu.as_ref(), |d, m| {
                d.child(self.file_dialog(m, cx))
            })
    }
}
