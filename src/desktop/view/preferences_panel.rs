use super::*;
use options_panel::{Action as A, Screen};
use preferences::{FIELDS, GROUPS, State};

fn row() -> Div {
    div().flex().items_center().gap_2()
}
fn small(text: impl Into<SharedString>) -> Div {
    div().text_xs().text_color(rgb(MUTED)).child(text.into())
}
fn field(input: &Entity<Input>) -> Div {
    div()
        .flex_1()
        .h(px(38.))
        .min_w_0()
        .bg(rgb(0xffffff))
        .rounded_md()
        .border_1()
        .border_color(rgb(OLIVE))
        .child(input.clone())
}
fn action(a: A) -> Command {
    Command::Keyboard(keyboard::Action::Preferences(a))
}
fn tool(
    cx: &Context<Editor>,
    name: impl Into<SharedString>,
    a: A,
    active: bool,
) -> impl IntoElement {
    button(cx, name, action(a), active)
}

impl Editor {
    pub(super) fn preferences_panel(&self, win: &Window, cx: &Context<Self>) -> impl IntoElement {
        let p = &self.preferences;
        let k = &self.keyboard;
        let state = self.preference_state(cx);
        let title = match p.screen {
            Screen::List => "設定",
            Screen::Pick(i) => FIELDS[i].title,
            Screen::Confirm => p.plan.as_ref().unwrap().title,
            Screen::Transfer(true) => "設定をインポート",
            Screen::Transfer(false) => "設定をエクスポート",
        };
        let mut size = win.viewport_size();
        if let Some(view) = &self.projection {
            size.width = px(view.width);
            size.height -= px(chrome::outside_editor(self.workspace.hide_toolbar)
                + if self.tab().file.is_streamed() {
                    chrome::STREAM_HEIGHT
                } else {
                    0.
                });
        }
        let wide = size.width >= px(700.);
        let mut card = div()
            .flex()
            .flex_col()
            .p_4()
            .gap_3()
            .bg(rgb(PAPER))
            .rounded_lg()
            .w(px(if p.screen == Screen::List { 820. } else { 670. }))
            .max_w_full();
        let header = row()
            .flex_wrap()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(BROWN))
                    .child(title),
            )
            .child(div().flex_1())
            .when(p.screen == Screen::List, |d| {
                d.child(tool(cx, "キーボード設定", A::Keys, false))
                    .child(tool(cx, "再読込", A::Reload, false))
            })
            .child(tool(cx, "閉じる", A::Close, false));
        card = card.child(header);
        let mut footer = row().flex_wrap();
        match p.screen {
            Screen::List => {
                let query = k.query.read(cx).text();
                let indices = p.fields(query);
                let count = indices.len();
                card = card.child(
                    row()
                        .child(small("設定を検索"))
                        .child(field(&k.query))
                        .child(small(format!("{count} 件"))),
                );
                let mut categories = div()
                    .flex()
                    .bg(rgb(OAT))
                    .rounded_md()
                    .p_2()
                    .flex_shrink_0()
                    .when(wide, |d| d.flex_col().w(px(158.)).gap_1())
                    .when(!wide, |d| d.flex_wrap().text_xs());
                // Reserve space for transfer buttons even when a save
                // confirmation appears beneath the category list.
                if wide && size.height < px(556.) {
                    categories = categories.text_xs().gap_0().py_1();
                }
                for (i, name) in GROUPS.iter().enumerate() {
                    categories = categories.child(tool(
                        cx,
                        *name,
                        A::Group(i),
                        query.trim().is_empty() && i == p.group,
                    ));
                }
                let height = (size.height - px(282.)).clamp(px(172.), px(348.));
                let subtitle = if query.trim().is_empty() {
                    GROUPS[p.group]
                } else {
                    "すべての検索結果"
                };
                let mut area = div().flex().flex_col().flex_1().min_w_0().gap_2().child(
                    row()
                        .px_2()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(OLIVE))
                                .child(subtitle),
                        )
                        .child(div().flex_1())
                        .child(small("↑ ↓  選択　Enter  変更")),
                );
                if count == 0 {
                    area = area.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .h(height)
                            .child("該当する設定がありません"),
                    );
                } else {
                    let default = State::default();
                    area = area.child(
                        uniform_list(
                            "preferences-items",
                            count,
                            cx.processor(move |s, range: Range<usize>, _, cx| {
                                range
                                    .filter_map(|n| {
                                        let i = *indices.get(n)?;
                                        let f = FIELDS[i];
                                        let value = state.value(f);
                                        let changed = value != default.value(f);
                                        let label = f.label(&value);
                                        let control = row()
                                            .id(("pref-value", i))
                                            .flex_1()
                                            .min_w_0()
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |s, _, w, cx| {
                                                s.dispatch(action(A::Pick(i)), w, cx)
                                            }))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_1()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .child(
                                                        div()
                                                            .truncate()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .child(f.title),
                                                    )
                                                    .child(small(f.hint).truncate()),
                                            )
                                            .child(
                                                row()
                                                    .rounded_md()
                                                    .border_1()
                                                    .border_color(rgb(HAIR))
                                                    .bg(rgb(PAPER))
                                                    .px_2()
                                                    .py_1()
                                                    .max_w(px(if wide { 175. } else { 112. }))
                                                    .hover(|d| d.bg(rgb(0xffefcb)))
                                                    .child(
                                                        div()
                                                            .min_w_0()
                                                            .truncate()
                                                            .text_color(rgb(if changed {
                                                                BROWN
                                                            } else {
                                                                OLIVE
                                                            }))
                                                            .child(label),
                                                    )
                                                    .child(small(if value.is_boolean() {
                                                        "↔"
                                                    } else {
                                                        "▾"
                                                    })),
                                            );
                                        Some(
                                            row()
                                                .id(("pref-row", i))
                                                .h(px(65.))
                                                .w_full()
                                                .px_2()
                                                .rounded_md()
                                                .when(s.preferences.selected == n, |d| {
                                                    d.bg(rgb(0xe4ebd2))
                                                })
                                                .hover(|d| d.bg(rgb(0xe9ecd9)))
                                                .child(control)
                                                .child(
                                                    div().text_xs().text_color(rgb(MUTED)).child(
                                                        tool(cx, "既定", A::Reset(i), false),
                                                    ),
                                                ),
                                        )
                                    })
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .track_scroll(&p.scroll)
                        .w_full()
                        .h(height),
                    );
                }
                let mut extra = row().flex_wrap().text_xs().text_color(rgb(OLIVE));
                if query.trim().is_empty() {
                    extra = match p.group {
                        0 => extra.child(small(concat!(
                            "nisaba  ",
                            env!("CARGO_PKG_VERSION"),
                            "　コード MIT ・ イラストは別条件"
                        ))),
                        3 => {
                            extra.child(small("空白記号の表示をオンにすると選択した記号が見えます"))
                        }
                        6 => extra
                            .child(tool(cx, "検索履歴を消去", A::ClearHistory, false))
                            .child(tool(cx, "マクロ管理", A::Macro, false)),
                        7 => extra.child(tool(cx, "ウィンドウ位置をリセット", A::Center, false)),
                        8 => extra
                            .child(tool(cx, "seere を選択…", A::SeerePath(false), false))
                            .child(tool(
                                cx,
                                "自動検出",
                                A::SeerePath(true),
                                self.input.read(cx).settings().options.seere_path.is_none(),
                            ))
                            .child(small(self.seere_label(cx)).truncate().min_w_0().flex_1()),
                        _ => extra,
                    };
                }
                area = area.child(extra);
                card = card.child(
                    div()
                        .flex()
                        .gap_3()
                        .when(!wide, |d| d.flex_col())
                        .child(categories)
                        .child(area),
                );
                footer = footer
                    .child(tool(cx, "インポート", A::Transfer(true), false))
                    .child(tool(cx, "エクスポート", A::Transfer(false), false))
                    .child(div().flex_1())
                    .child(tool(cx, "すべて初期化", A::ResetAll, false));
            }
            Screen::Pick(i) => {
                let choices = FIELDS[i].choices(&p.fonts);
                let current = state.value(FIELDS[i]);
                let h = (size.height - px(205.))
                    .clamp(px(72.), px(360.))
                    .min(px(choices.len() as f32 * 36.));
                card = card.child(small(FIELDS[i].hint)).child(
                    uniform_list(
                        "pref-choice",
                        choices.len(),
                        cx.processor(move |s, range: Range<usize>, _, cx| {
                            range
                                .filter_map(|n| {
                                    let (v, label) = choices.get(n)?;
                                    Some(
                                        row()
                                            .id(("option", n))
                                            .px_3()
                                            .w_full()
                                            .h(px(36.))
                                            .cursor_pointer()
                                            .rounded_md()
                                            .when(n == s.preferences.selected, |d| {
                                                d.bg(rgb(0xe4ebd2))
                                            })
                                            .hover(|d| d.bg(rgb(0xffefcb)))
                                            .child(div().flex_1().truncate().child(label.clone()))
                                            .when(*v == current, |d| d.child(small("現在の値")))
                                            .on_click(cx.listener(move |s, _, w, cx| {
                                                s.dispatch(action(A::Choose(n)), w, cx)
                                            })),
                                    )
                                })
                                .collect::<Vec<_>>()
                        }),
                    )
                    .w_full()
                    .h(h)
                    .track_scroll(&p.scroll),
                );
                footer = footer
                    .child(div().flex_1())
                    .child(tool(cx, "キャンセル", A::Back, false))
                    .child(tool(cx, "選択", A::Accept, true));
            }
            Screen::Transfer(import) => {
                card=card.child(small(if import{"JSON ファイルを指定し、適用前に変更内容を確認してください。"}else{"新しい JSON ファイルを指定します。端末パス、履歴、文書、マクロ本文は含みません。"}));
                if !import {
                    card = card.child(row().child(tool(
                        cx,
                        if p.include_keys {
                            "キー割当も含める　オン"
                        } else {
                            "キー割当も含める　オフ"
                        },
                        A::IncludeKeys,
                        p.include_keys,
                    )));
                }
                card = card.child(row().child(field(&k.value)).child(tool(
                    cx,
                    "参照",
                    A::Browse,
                    false,
                )));
                footer = footer
                    .child(div().flex_1())
                    .child(tool(cx, "キャンセル", A::Back, false))
                    .child(tool(
                        cx,
                        if import {
                            "変更を確認"
                        } else {
                            "書き出す"
                        },
                        A::Accept,
                        true,
                    ));
            }
            Screen::Confirm => {
                let plan = p.plan.as_ref().unwrap();
                if plan.reset && !plan.center {
                    card = card.child(row().child(tool(
                        cx,
                        if p.include_keys {
                            "キー割当も初期化　オン"
                        } else {
                            "キー割当も初期化　オフ"
                        },
                        A::IncludeKeys,
                        p.include_keys,
                    )));
                }
                card = card.child(small(plan.note.clone()));
                if !plan.center {
                    card = card.child(
                        div()
                            .text_color(rgb(OLIVE))
                            .child(format!("変更予定　{} 件", plan.changes.len())),
                    );
                    if !plan.changes.is_empty() {
                        card = card.child(
                            uniform_list(
                                "pref-changes",
                                plan.changes.len(),
                                cx.processor(|s, range: Range<usize>, _, _| {
                                    range
                                        .filter_map(|n| {
                                            let (name, old, new) =
                                                s.preferences.plan.as_ref()?.changes.get(n)?;
                                            Some(
                                                row()
                                                    .w_full()
                                                    .h(px(34.))
                                                    .px_2()
                                                    .bg(rgb(OAT))
                                                    .child(
                                                        div()
                                                            .min_w_0()
                                                            .flex_1()
                                                            .truncate()
                                                            .child(name.clone()),
                                                    )
                                                    .child(
                                                        small(old.clone())
                                                            .max_w(px(175.))
                                                            .truncate(),
                                                    )
                                                    .child("→")
                                                    .child(
                                                        div()
                                                            .text_color(rgb(OLIVE))
                                                            .max_w(px(195.))
                                                            .truncate()
                                                            .child(new.clone()),
                                                    ),
                                            )
                                        })
                                        .collect::<Vec<_>>()
                                }),
                            )
                            .h(px(34. * plan.changes.len().min(8) as f32))
                            .w_full(),
                        );
                    }
                }
                footer = footer
                    .child(div().flex_1())
                    .child(tool(cx, "キャンセル", A::Back, false))
                    .when(plan.reset || !plan.changes.is_empty(), |d| {
                        d.child(tool(
                            cx,
                            if plan.center {
                                "リセット"
                            } else if plan.reset {
                                "初期化する"
                            } else {
                                "有効な変更を適用"
                            },
                            A::Accept,
                            true,
                        ))
                    });
            }
        }
        if !k.message.is_empty() {
            card = card.child(
                div()
                    .text_xs()
                    .text_color(rgb(BROWN))
                    .child(k.message.clone()),
            );
        }
        div()
            .id("preferences-panel")
            .absolute()
            .inset_0()
            .occlude()
            .track_focus(&self.file_focus)
            .bg(rgba(0x37251545))
            .flex()
            .items_center()
            .justify_center()
            .p_2()
            .child(
                div()
                    .id("preferences-scroll")
                    .max_w_full()
                    .max_h_full()
                    .overflow_y_scroll()
                    .rounded_lg()
                    .shadow_lg()
                    .child(card.child(footer)),
            )
    }
}
