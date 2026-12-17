use super::*;
use keyboard::{Action as K, Page};

fn keys(map: &keymap::Map, id: &str) -> String {
    let keys = &map[id];
    if keys.is_empty() {
        "未割当".into()
    } else {
        commands::label(keys)
    }
}
fn field(input: &Entity<Input>) -> Div {
    div()
        .h(px(38.))
        .flex_1()
        .min_w_0()
        .rounded_md()
        .border_1()
        .border_color(rgb(OLIVE))
        .bg(rgb(0xffffff))
        .child(input.clone())
}
fn row() -> Div {
    div().flex().items_center().gap_2()
}
fn hint(text: impl Into<SharedString>) -> Div {
    div().text_xs().text_color(rgb(MUTED)).child(text.into())
}

impl Editor {
    pub(super) fn palette(&self, page: Page, win: &Window, cx: &Context<Self>) -> impl IntoElement {
        let k = &self.keyboard;
        let tool = |text, action, on| button(cx, text, Command::Keyboard(action), on);
        let title = match page {
            Page::Preferences => unreachable!(),
            Page::Palette => "コマンドパレット",
            Page::Settings => "キーボード設定",
            Page::Line => "指定行へ移動",
            Page::Transfer(true) => "キー割当をインポート",
            Page::Transfer(false) => "キー割当をエクスポート",
            Page::Capture => "新しいキーを押してください",
            Page::Confirm => &k.pending.as_ref().unwrap().title,
        };
        let mut header = row()
            .child(
                div()
                    .text_lg()
                    .text_color(rgb(BROWN))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title.to_owned()),
            )
            .child(div().flex_1());
        match page {
            Page::Palette => header = header.child(tool("キーボード設定", K::Settings, false)),
            Page::Settings => {
                header = header
                    .child(tool("パレット", K::Palette, false))
                    .child(tool("再読込", K::Reload, false))
            }
            _ => (),
        }
        let mut card = div()
            .w(px(660.))
            .max_w_full()
            .flex()
            .flex_col()
            .gap_3()
            .rounded_lg()
            .p_4()
            .bg(rgb(PAPER))
            .child(header.flex_wrap().child(tool("閉じる", K::Close, false)));
        let mut footer = row().flex_wrap().justify_end();
        match page {
            Page::Preferences => unreachable!(),
            Page::Palette | Page::Settings => {
                let settings = page == Page::Settings;
                let n = k.rows.len();
                let height = (win.viewport_size().height - px(if settings { 320. } else { 265. }))
                    .clamp(px(72.), px(288.));
                card = card.child(
                    row()
                        .child(hint("絞り込み"))
                        .child(field(&k.query))
                        .child(hint(format!("{n} 件"))),
                );
                if n == 0 {
                    card = card.child(
                        div()
                            .h(height)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child("該当する機能がありません"),
                    );
                } else {
                    card = card.child(
                        uniform_list(
                            "commands",
                            n,
                            cx.processor(move |s, range: Range<usize>, _, cx| {
                                let k = &s.keyboard;
                                range
                                    .filter_map(|i| {
                                        let item = &k.items[*k.rows.get(i)?];
                                        let reason = (!settings)
                                            .then(|| s.unavailable(&item.command, cx))
                                            .flatten();
                                        let changed = k.map[&item.id] != item.defaults;
                                        Some(
                                            row()
                                                .id(("command", i))
                                                .px_2()
                                                .h(px(36.))
                                                .w_full()
                                                .rounded_md()
                                                .cursor_pointer()
                                                .when(k.selected == i, |d| d.bg(rgb(0xe4ebd2)))
                                                .hover(|d| d.bg(rgb(0xffefcb)))
                                                .when(reason.is_some(), |d| {
                                                    d.text_color(rgb(MUTED))
                                                })
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .child(item.name.clone()),
                                                )
                                                .when_some(reason, |d, r| d.child(hint(r)))
                                                .when(settings && changed, |d| {
                                                    d.child(hint("変更済み"))
                                                })
                                                .child(
                                                    div()
                                                        .rounded_md()
                                                        .border_1()
                                                        .border_color(rgb(HAIR))
                                                        .px_2()
                                                        .text_xs()
                                                        .bg(rgb(OAT))
                                                        .max_w(px(255.))
                                                        .truncate()
                                                        .child(keys(&k.map, &item.id)),
                                                )
                                                .on_click(cx.listener(move |s, _, w, cx| {
                                                    s.dispatch(
                                                        Command::Keyboard(K::Choose(i)),
                                                        w,
                                                        cx,
                                                    )
                                                })),
                                        )
                                    })
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .track_scroll(&k.scroll)
                        .w_full()
                        .h(height),
                    );
                }
                if settings {
                    card = card.child(
                        row()
                            .bg(rgb(OAT))
                            .p_1()
                            .rounded_md()
                            .child(div().flex_1().min_w_0().truncate().child(
                                k.selected_item().map_or_else(String::new, |item| {
                                    format!(
                                        "既定　{}",
                                        if item.defaults.is_empty() {
                                            "未割当".into()
                                        } else {
                                            commands::label(&item.defaults)
                                        }
                                    )
                                }),
                            ))
                            .child(tool("解除", K::Unbind, false))
                            .child(tool("既定に戻す", K::Reset, false))
                            .child(tool("変更", K::Accept, true)),
                    );
                    footer = footer
                        .child(tool("インポート", K::Transfer(true), false))
                        .child(tool("エクスポート", K::Transfer(false), false))
                        .child(div().flex_1())
                        .child(tool("すべて初期化", K::ResetAll, false));
                } else {
                    footer = footer
                        .child(hint("機能名・マクロ名・キーで検索"))
                        .child(div().flex_1())
                        .child(hint("↑ ↓  選択　Enter  実行　Esc  閉じる"));
                }
            }
            Page::Capture => {
                if let Some(item) = k.selected_item() {
                    card = card.child(
                        row()
                            .p_3()
                            .bg(rgb(OAT))
                            .rounded_md()
                            .child(div().flex_1().truncate().child(item.name.clone()))
                            .child(keys(&k.map, &item.id)),
                    );
                }
                card = card.child(hint(if cfg!(target_os = "macos") {
                    "Command と英字・数字・方向キーなどの組み合わせ、またはファンクションキー"
                } else {
                    "Ctrl と英字・数字・方向キーなどの組み合わせ、またはファンクションキー"
                }));
                footer = footer
                    .child(tool("解除", K::Unbind, false))
                    .child(tool("既定に戻す", K::Reset, false))
                    .child(div().flex_1())
                    .child(tool("キャンセル", K::Back, false));
            }
            Page::Line => {
                card = card.child(row().child("行番号").child(field(&k.value)));
                footer = footer.child(tool("キャンセル", K::Back, false)).child(tool(
                    "移動",
                    K::Accept,
                    true,
                ));
            }
            Page::Transfer(import) => {
                card = card
                    .child(hint(if import {
                        "JSON ファイルを指定してください。次の画面で変更内容を確認できます。"
                    } else {
                        "新しい JSON ファイルを指定してください。マクロ名や本文は含まれません。"
                    }))
                    .child(
                        row()
                            .child(field(&k.value))
                            .child(tool("参照", K::Browse, false)),
                    );
                footer = footer.child(tool("キャンセル", K::Back, false)).child(tool(
                    if import {
                        "変更を確認"
                    } else {
                        "書き出す"
                    },
                    K::Accept,
                    true,
                ));
            }
            Page::Confirm => {
                let p = k.pending.as_ref().unwrap();
                card = card
                    .child(div().truncate().child(p.detail.clone()))
                    .child(hint(format!("変更予定　{} 件", p.changes.len())));
                if !p.changes.is_empty() {
                    card = card.child(
                        uniform_list(
                            "binding-changes",
                            p.changes.len(),
                            cx.processor(|s, range: Range<usize>, _, _| {
                                let k = &s.keyboard;
                                range
                                    .filter_map(|i| {
                                        let p = k.pending.as_ref()?;
                                        let item = &k.items[*p.changes.get(i)?];
                                        Some(
                                            row()
                                                .w_full()
                                                .h(px(36.))
                                                .px_2()
                                                .bg(rgb(OAT))
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .flex_1()
                                                        .truncate()
                                                        .child(item.name.clone()),
                                                )
                                                .child(
                                                    hint(keys(&k.map, &item.id))
                                                        .truncate()
                                                        .max_w(px(170.)),
                                                )
                                                .child("→")
                                                .child(
                                                    div()
                                                        .text_color(rgb(OLIVE))
                                                        .max_w(px(170.))
                                                        .truncate()
                                                        .child(keys(&p.map, &item.id)),
                                                ),
                                        )
                                    })
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .w_full()
                        .h(px(36. * p.changes.len().min(6) as f32)),
                    );
                }
                footer = footer
                    .child(tool("キャンセル", K::Back, false))
                    .when(!p.changes.is_empty(), |d| {
                        d.child(tool(p.accept, K::Accept, true))
                    });
            }
        }
        for text in [&k.warning, &k.message] {
            if !text.is_empty() {
                card = card.child(div().text_color(rgb(BROWN)).text_xs().child(text.clone()));
            }
        }
        div()
            .id("command-panel")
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
                    .id("palette-scroll")
                    .max_w_full()
                    .max_h_full()
                    .overflow_y_scroll()
                    .rounded_lg()
                    .shadow_lg()
                    .child(card.child(footer)),
            )
    }
}
