use super::*;
use keyboard::{Action as K, Page};

fn keys(map: &keymap::Map, id: &str) -> String {
    let keys = &map[id];
    if keys.is_empty() {
        tr!("未割当", "Unassigned", "未分配", "미지정").into()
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
        let confirmation = k.pending.as_ref().map(|p| p.labels(k));
        let title = match page {
            Page::Preferences => unreachable!(),
            Page::Palette => tr!(
                "コマンドパレット",
                "Command palette",
                "命令面板",
                "명령 팔레트"
            ),
            Page::Settings => tr!(
                "キーボード設定",
                "Keyboard settings",
                "键盘设置",
                "키보드 설정"
            ),
            Page::Line => tr!("指定行へ移動", "Go to line", "转到行", "줄로 이동"),
            Page::Transfer(true) => tr!(
                "キー割当をインポート",
                "Import shortcuts",
                "导入快捷键",
                "단축키 가져오기"
            ),
            Page::Transfer(false) => tr!(
                "キー割当をエクスポート",
                "Export shortcuts",
                "导出快捷键",
                "단축키 내보내기"
            ),
            Page::Capture => tr!(
                "新しいキーを押してください",
                "Press a new shortcut",
                "请按下新的快捷键",
                "새 단축키를 누르세요"
            ),
            Page::Confirm => confirmation.as_ref().unwrap().0,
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
            Page::Palette => {
                header = header.child(tool(
                    tr!(
                        "キーボード設定",
                        "Keyboard settings",
                        "键盘设置",
                        "키보드 설정"
                    ),
                    K::Settings,
                    false,
                ))
            }
            Page::Settings => {
                header = header
                    .child(tool(
                        tr!("パレット", "Palette", "命令面板", "팔레트"),
                        K::Palette,
                        false,
                    ))
                    .child(tool(
                        tr!("再読込", "Reload", "重新加载", "다시 불러오기"),
                        K::Reload,
                        false,
                    ))
            }
            _ => (),
        }
        let mut card = div()
            .flex()
            .flex_col()
            .gap_3()
            .rounded_lg()
            .p_4()
            .bg(rgb(PAPER))
            .child(header.flex_wrap().child(tool(
                tr!("閉じる", "Close", "关闭", "닫기"),
                K::Close,
                false,
            )));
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
                        .child(hint(tr!("絞り込み", "Filter", "筛选", "필터")))
                        .child(field(&k.query))
                        .child(hint(trf!("{n} 件", "Matches {n}", "{n} 项", "{n}개"))),
                );
                if n == 0 {
                    card = card.child(
                        div()
                            .h(height)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(tr!(
                                "該当する機能がありません",
                                "No matching commands",
                                "没有匹配的命令",
                                "일치하는 명령이 없습니다"
                            )),
                    );
                } else {
                    card = card.child(
                        aux_list::rows(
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
                                                        .flex_grow_1()
                                                        .flex_shrink_0()
                                                        .child(item.name.clone()),
                                                )
                                                .when_some(reason, |d, r| d.child(hint(r)))
                                                .when(settings && changed, |d| {
                                                    d.child(hint(tr!(
                                                        "変更済み",
                                                        "Modified",
                                                        "已更改",
                                                        "변경됨"
                                                    )))
                                                })
                                                .child(
                                                    div()
                                                        .rounded_md()
                                                        .border_1()
                                                        .border_color(rgb(HAIR))
                                                        .px_2()
                                                        .text_xs()
                                                        .bg(rgb(OAT))
                                                        .flex_shrink_0()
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
                        .h(height)
                        .track_scroll(&k.scroll),
                    );
                }
                if settings {
                    card = card.child(
                        row()
                            .flex_wrap()
                            .bg(rgb(OAT))
                            .p_1()
                            .rounded_md()
                            .child(div().flex_auto().child(k.selected_item().map_or_else(
                                String::new,
                                |item| {
                                    trf!(
                                        "既定　{}",
                                        "Default  {}",
                                        "默认　{}",
                                        "기본값  {}",
                                        if item.defaults.is_empty() {
                                            tr!("未割当", "Unassigned", "未分配", "미지정").into()
                                        } else {
                                            commands::label(&item.defaults)
                                        }
                                    )
                                },
                            )))
                            .child(tool(
                                tr!("解除", "Unbind", "取消分配", "해제"),
                                K::Unbind,
                                false,
                            ))
                            .child(tool(
                                tr!("既定に戻す", "Restore default", "恢复默认值", "기본값 복원"),
                                K::Reset,
                                false,
                            ))
                            .child(tool(tr!("変更", "Change", "更改", "변경"), K::Accept, true)),
                    );
                    footer = footer
                        .child(tool(
                            tr!("インポート", "Import", "导入", "가져오기"),
                            K::Transfer(true),
                            false,
                        ))
                        .child(tool(
                            tr!("エクスポート", "Export", "导出", "내보내기"),
                            K::Transfer(false),
                            false,
                        ))
                        .child(div().flex_1())
                        .child(tool(
                            tr!("すべて初期化", "Reset all", "全部重置", "모두 초기화"),
                            K::ResetAll,
                            false,
                        ));
                } else {
                    footer = footer
                        .child(hint(tr!(
                            "機能名・マクロ名・ID・キーで検索",
                            "Find by name, ID or shortcut",
                            "按命令名、宏名称、ID 或按键搜索",
                            "이름, ID, 단축키로 검색"
                        )))
                        .child(div().flex_1())
                        .child(hint(tr!(
                            "↑ ↓  選択　Enter  実行　Esc  閉じる",
                            "↑ ↓  Select  Enter  Run  Esc  Close",
                            "↑ ↓  选择　Enter  执行　Esc  关闭",
                            "↑ ↓  선택  Enter  실행  Esc  닫기"
                        )));
                }
            }
            Page::Capture => {
                if let Some(item) = k.selected_item() {
                    card = card.child(scrollbar::strip(
                        "key-capture",
                        row()
                            .px_3()
                            .bg(rgb(OAT))
                            .rounded_md()
                            .child(div().flex_grow_1().flex_shrink_0().child(item.name.clone()))
                            .child(keys(&k.map, &item.id)),
                        48.,
                    ));
                }
                card = card.child(hint(if cfg!(target_os = "macos") {
                    tr!(
                        "Command と英字・数字・方向キーなどの組み合わせ、またはファンクションキー",
                        "Use Command with a letter, number or arrow key, or use a function key.",
                        "使用 Command 加字母、数字或方向键等组合键，或使用功能键。",
                        "Command와 문자, 숫자, 방향키 등을 조합하거나 기능 키를 사용하세요."
                    )
                } else {
                    tr!(
                        "Ctrl と英字・数字・方向キーなどの組み合わせ、またはファンクションキー",
                        "Use Ctrl with a letter, number or arrow key, or use a function key.",
                        "使用 Ctrl 加字母、数字或方向键等组合键，或使用功能键。",
                        "Ctrl과 문자, 숫자, 방향키 등을 조합하거나 기능 키를 사용하세요."
                    )
                }));
                footer = footer
                    .child(tool(
                        tr!("解除", "Unbind", "取消分配", "해제"),
                        K::Unbind,
                        false,
                    ))
                    .child(tool(
                        tr!("既定に戻す", "Restore default", "恢复默认值", "기본값 복원"),
                        K::Reset,
                        false,
                    ))
                    .child(div().flex_1())
                    .child(tool(
                        tr!("キャンセル", "Cancel", "取消", "취소"),
                        K::Back,
                        false,
                    ));
            }
            Page::Line => {
                card = card.child(
                    row()
                        .child(tr!("行番号", "Line number", "行号", "줄 번호"))
                        .child(field(&k.value)),
                );
                footer = footer
                    .child(tool(
                        tr!("キャンセル", "Cancel", "取消", "취소"),
                        K::Back,
                        false,
                    ))
                    .child(tool(tr!("移動", "Go", "转到", "이동"), K::Accept, true));
            }
            Page::Transfer(import) => {
                card = card
                    .child(hint(if import {
                        tr!("JSON ファイルを指定してください。次の画面で変更内容を確認できます。", "Choose a JSON file. Review changes on the next screen.", "请选择 JSON 文件。下一步可查看更改。", "JSON 파일을 선택하세요. 다음 화면에서 변경 사항을 확인할 수 있습니다.")
                    } else {
                        tr!("新しい JSON ファイルを指定してください。マクロ名や本文は含まれません。", "Choose a new JSON file. Macro names and contents are excluded.", "请选择新的 JSON 文件。不会包含宏名称和内容。", "새 JSON 파일을 지정하세요. 매크로 이름과 내용은 포함되지 않습니다.")
                    }))
                    .child(
                        row()
                            .child(field(&k.value))
                            .child(tool(tr!("参照", "Browse", "浏览", "찾아보기"), K::Browse, false)),
                    );
                footer = footer
                    .child(tool(
                        tr!("キャンセル", "Cancel", "取消", "취소"),
                        K::Back,
                        false,
                    ))
                    .child(tool(
                        if import {
                            tr!("変更を確認", "Review changes", "查看更改", "변경 사항 확인")
                        } else {
                            tr!("書き出す", "Export", "导出", "내보내기")
                        },
                        K::Accept,
                        true,
                    ));
            }
            Page::Confirm => {
                let p = k.pending.as_ref().unwrap();
                let (_, detail, accept) = confirmation.unwrap();
                card = card
                    .child(scrollbar::strip("key-detail", div().child(detail), 30.))
                    .child(hint(trf!(
                        "変更予定　{} 件",
                        "Pending changes  {}",
                        "待更改　{} 项",
                        "변경 예정  {}개",
                        p.changes.len()
                    )));
                if !p.changes.is_empty() {
                    card = card.child(
                        aux_list::rows(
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
                                                        .flex_grow_1()
                                                        .flex_shrink_0()
                                                        .child(item.name.clone()),
                                                )
                                                .child(hint(keys(&k.map, &item.id)).flex_shrink_0())
                                                .child("→")
                                                .child(
                                                    div()
                                                        .text_color(rgb(OLIVE))
                                                        .flex_shrink_0()
                                                        .child(keys(&p.map, &item.id)),
                                                ),
                                        )
                                    })
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .h(px(36. * p.changes.len().min(6) as f32)),
                    );
                }
                footer = footer
                    .child(tool(
                        tr!("キャンセル", "Cancel", "取消", "취소"),
                        K::Back,
                        false,
                    ))
                    .when(!p.changes.is_empty(), |d| {
                        d.child(tool(accept, K::Accept, true))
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
            .child(scroll_card("palette-scroll", 660., card.child(footer)))
    }
}
