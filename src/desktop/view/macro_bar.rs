use super::*;
use automation::Action;

fn tool(
    cx: &Context<Editor>,
    label: impl Into<SharedString>,
    action: Action,
    on: bool,
) -> impl IntoElement {
    button(cx, label, Command::Macro(action), on)
}

fn row() -> Div {
    div().flex().items_center().gap_1()
}

fn header_row(row: Div) -> Div {
    // Keep the embedded name and repeat-count scrollbars independently usable.
    scrollbar::strip("macro-header", row.pb(px(7.)), 39.)
}

fn field(input: &Entity<Input>) -> Div {
    div()
        .h(px(32.))
        .bg(rgb(PAPER))
        .rounded_md()
        .border_1()
        .border_color(rgb(HAIR))
        .child(input.clone())
}

fn key_label(key: Option<u8>) -> String {
    let modifier = if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl+"
    };
    key.map_or_else(|| "キー割当".into(), |n| format!("{modifier}{n}"))
}

impl Editor {
    pub(super) fn macro_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        use self::Action::*;
        let m = &self.macros;
        let draft = !m.pending.is_empty();
        let mut pane = div()
            .id("macro-bar")
            .flex()
            .flex_col()
            .gap_1()
            .flex_shrink_0()
            .text_xs()
            .bg(rgb(OAT))
            .border_b_1()
            .border_color(rgb(HAIR))
            .px_3()
            .py_2();
        let mut header = row().child(
            div()
                .text_color(rgb(BROWN))
                .font_weight(FontWeight::SEMIBOLD)
                .child("マクロ"),
        );
        if m.playing() {
            return pane.child(header_row(
                header
                    .child(tool(cx, "停止  Esc", Stop, true))
                    .child(m.status.clone()),
            ));
        }
        if m.recording {
            header = header
                .child(tool(
                    cx,
                    self.keyboard.badge("macro.record", "■ 記録停止"),
                    Record,
                    true,
                ))
                .child(
                    div()
                        .text_color(rgb(BROWN))
                        .child(format!("● 記録中　{} 操作", m.pending.len())),
                )
                .child("位置は方向キー・検索・表で指定　文書の文字列も記録されます");
        } else {
            if draft {
                header = header
                    .child(format!("{} 操作", m.pending.len()))
                    .child("名前")
                    .child(field(&m.name).flex_1().min_w(px(100.)).max_w(px(216.)))
                    .child(tool(cx, "保存", Save, true));
            } else {
                header = header
                    .child(tool(
                        cx,
                        self.keyboard.badge("macro.record", "記録開始"),
                        Record,
                        false,
                    ))
                    .child(tool(
                        cx,
                        format!("一覧  {}", m.store.entries().len()),
                        List,
                        m.list,
                    ));
                if let Some(entry) = m.entry() {
                    header = header
                        .child(
                            div()
                                .flex_shrink_0()
                                .min_w(px(50.))
                                .child(entry.name.clone()),
                        )
                        .child(format!("{} 操作", entry.steps.len()));
                }
            }
            if draft || m.entry().is_some() {
                header = header
                    .child(if draft {
                        tool(cx, key_label(m.key()), Keys, m.keys).into_any_element()
                    } else {
                        button(
                            cx,
                            self.keyboard.macro_label(m.selected.unwrap(), "キー割当"),
                            Command::Keyboard(keyboard::Action::MacroKeys),
                            false,
                        )
                        .into_any_element()
                    })
                    .child(field(&m.count).w(px(58.)))
                    .child("回")
                    .child(tool(
                        cx,
                        self.keyboard.badge("macro.play", "再生"),
                        Play(false),
                        true,
                    ))
                    .child(tool(cx, "末尾まで", Play(true), false))
                    .child(tool(
                        cx,
                        match (draft, m.confirming) {
                            (true, false) => "破棄",
                            (true, true) => "破棄する",
                            (false, false) => "削除",
                            (false, true) => "削除する",
                        },
                        Remove,
                        m.confirming,
                    ));
            }
            header = header
                .child(div().flex_1())
                .child(tool(cx, "閉じる", Toggle, false));
        }
        pane = pane.child(header_row(header));
        if m.list {
            let n = m.store.entries().len();
            if n == 0 {
                pane = pane.child("保存したマクロはありません");
            } else {
                pane = pane.child(
                    aux_list::rows(
                        "macro-list",
                        n,
                        cx.processor(|s, range: Range<usize>, _, cx| {
                            range
                                .map(|i| {
                                    let entry = &s.macros.store.entries()[i];
                                    div()
                                        .id(("macro-choice", i))
                                        .cursor_pointer()
                                        .w_full()
                                        .h(px(28.))
                                        .px_2()
                                        .flex()
                                        .items_center()
                                        .gap_3()
                                        .when(s.macros.selected == Some(i), |d| d.bg(rgb(0xdce6bc)))
                                        .hover(|d| d.bg(rgb(0xffefcb)))
                                        .child(
                                            div()
                                                .flex_grow_1()
                                                .flex_shrink_0()
                                                .child(entry.name.clone()),
                                        )
                                        .child(format!("{} 操作", entry.steps.len()))
                                        .child(s.keyboard.macro_label(i, "未割当"))
                                        .on_click(cx.listener(move |s, _, w, cx| {
                                            s.dispatch(Command::Macro(Select(i)), w, cx)
                                        }))
                                })
                                .collect::<Vec<_>>()
                        }),
                    )
                    .h(px(n.min(5) as f32 * 28.)),
                );
            }
        }
        if m.keys {
            let mut keys =
                row()
                    .child("割当")
                    .child(tool(cx, "なし", Bind(None), m.key().is_none()));
            for i in 1..=9 {
                let key = Some(i);
                let label = key_label(key);
                keys = keys.child(tool(cx, label, Bind(key), m.key() == key));
            }
            pane = pane.child(scrollbar::strip("macro-keys", keys, 32.));
        }
        if draft && !m.recording {
            pane=pane.child(div().text_color(rgb(MUTED))
                    .child("記録には文書の文字列が含まれます。保存すると、この端末の macros.json に平文で残ります。"));
        }
        if !m.store.warning().is_empty() {
            pane = pane.child(
                div()
                    .text_color(rgb(BROWN))
                    .child(m.store.warning().to_owned()),
            );
        }
        if !m.status.is_empty() {
            pane = pane.child(div().text_color(rgb(BROWN)).child(m.status.clone()));
        }
        pane
    }
}
