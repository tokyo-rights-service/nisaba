use super::*;
use options_panel::{Action as A, Screen};
use preferences::{FIELDS, State, groups};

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
            Screen::List => tr!("設定", "Settings", "设置", "설정"),
            Screen::Pick(i) => FIELDS[i].title(),
            Screen::Confirm => p.plan.as_ref().unwrap().title,
            Screen::Transfer(true) => tr!(
                "設定をインポート",
                "Import settings",
                "导入设置",
                "설정 가져오기"
            ),
            Screen::Transfer(false) => tr!(
                "設定をエクスポート",
                "Export settings",
                "导出设置",
                "설정 내보내기"
            ),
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
            .rounded_lg();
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
                d.child(tool(
                    cx,
                    tr!(
                        "キーボード設定",
                        "Keyboard shortcuts",
                        "键盘快捷键",
                        "단축키"
                    ),
                    A::Keys,
                    false,
                ))
                .child(tool(
                    cx,
                    tr!("再読込", "Reload", "重新加载", "다시 불러오기"),
                    A::Reload,
                    false,
                ))
            })
            .child(tool(
                cx,
                tr!("閉じる", "Close", "关闭", "닫기"),
                A::Close,
                false,
            ));
        card = card.child(header);
        let mut footer = row().flex_wrap();
        match p.screen {
            Screen::List => {
                let query = k.query.read(cx).text();
                let indices = p.fields(query);
                let count = indices.len();
                card = card.child(
                    row()
                        .child(small(tr!(
                            "設定を検索",
                            "Search settings",
                            "搜索设置",
                            "설정 검색"
                        )))
                        .child(field(&k.query))
                        .child(small(trf!(
                            "{count} 件",
                            "Results {count}",
                            "{count} 项",
                            "{count}개"
                        ))),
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
                for (i, name) in groups().iter().enumerate() {
                    categories = categories.child(tool(
                        cx,
                        *name,
                        A::Group(i),
                        query.trim().is_empty() && i == p.group,
                    ));
                }
                let height = (size.height - px(282.)).clamp(px(172.), px(348.));
                let subtitle = if query.trim().is_empty() {
                    groups()[p.group]
                } else {
                    tr!(
                        "すべての検索結果",
                        "All results",
                        "所有搜索结果",
                        "모든 검색 결과"
                    )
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
                        .child(small(tr!(
                            "↑ ↓  選択　Enter  変更",
                            "↑ ↓  Select    Enter  Change",
                            "↑ ↓  选择　Enter  更改",
                            "↑ ↓  선택　Enter  변경"
                        ))),
                );
                if count == 0 {
                    area = area.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .h(height)
                            .child(tr!(
                                "該当する設定がありません",
                                "No matching settings",
                                "未找到匹配的设置",
                                "일치하는 설정이 없습니다"
                            )),
                    );
                } else {
                    let default = State::default();
                    area = area.child(
                        aux_list::rows(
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
                                            .flex_grow_1()
                                            .flex_shrink_0()
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |s, _, w, cx| {
                                                s.dispatch(action(A::Pick(i)), w, cx)
                                            }))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_1()
                                                    .flex_grow_1()
                                                    .flex_shrink_0()
                                                    .child(
                                                        div()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .child(f.title()),
                                                    )
                                                    .child(small(f.hint())),
                                            )
                                            .child(
                                                row()
                                                    .rounded_md()
                                                    .border_1()
                                                    .border_color(rgb(HAIR))
                                                    .bg(rgb(PAPER))
                                                    .px_2()
                                                    .py_1()
                                                    .flex_shrink_0()
                                                    .hover(|d| d.bg(rgb(0xffefcb)))
                                                    .child(
                                                        div()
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
                                                        tool(
                                                            cx,
                                                            tr!("既定", "Reset", "默认", "기본값"),
                                                            A::Reset(i),
                                                            false,
                                                        ),
                                                    ),
                                                ),
                                        )
                                    })
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .h(height)
                        .track_scroll(&p.scroll),
                    );
                }
                let mut extra = row().flex_wrap().text_xs().text_color(rgb(OLIVE));
                if query.trim().is_empty() {
                    extra = match p.group {
                        0 => extra.child(small(format!(
                            "nisaba  {}{}",
                            env!("CARGO_PKG_VERSION"),
                            tr!(
                                "　コード MIT ・ イラストは別条件",
                                "  MIT code · Separate terms for artwork",
                                "　代码采用 MIT 许可 · 插图另有条款",
                                "　코드 MIT · 일러스트 별도 조건"
                            )
                        ))),
                        3 => extra.child(small(tr!(
                            "空白記号の表示をオンにすると選択した記号が見えます",
                            "Turn on “Show whitespace” to see the selected symbols.",
                            "开启“显示空白符号”可查看所选符号。",
                            "‘공백 기호 표시’를 켜면 선택한 기호가 보입니다."
                        ))),
                        6 => extra
                            .child(tool(
                                cx,
                                tr!(
                                    "検索履歴を消去",
                                    "Clear search history",
                                    "清除搜索历史",
                                    "검색 기록 지우기"
                                ),
                                A::ClearHistory,
                                false,
                            ))
                            .child(tool(
                                cx,
                                tr!("マクロ管理", "Manage macros", "管理宏", "매크로 관리"),
                                A::Macro,
                                false,
                            )),
                        7 => extra.child(tool(
                            cx,
                            tr!(
                                "ウィンドウ位置をリセット",
                                "Reset window positions",
                                "重置窗口位置",
                                "창 위치 재설정"
                            ),
                            A::Center,
                            false,
                        )),
                        8 => extra
                            .child(tool(
                                cx,
                                tr!(
                                    "seere を選択…",
                                    "Select seere…",
                                    "选择 seere…",
                                    "seere 선택…"
                                ),
                                A::SeerePath(false),
                                false,
                            ))
                            .child(tool(
                                cx,
                                tr!("自動検出", "Auto-detect", "自动检测", "자동 감지"),
                                A::SeerePath(true),
                                self.input.read(cx).settings().options.seere_path.is_none(),
                            ))
                            .child(
                                scrollbar::horizontal(
                                    "seere-path",
                                    small(self.seere_label(cx))
                                        .whitespace_nowrap()
                                        .flex_shrink_0(),
                                )
                                .min_w(px(100.))
                                .flex_1()
                                .h(px(26.)),
                            ),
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
                    .child(tool(
                        cx,
                        tr!("インポート", "Import", "导入", "가져오기"),
                        A::Transfer(true),
                        false,
                    ))
                    .child(tool(
                        cx,
                        tr!("エクスポート", "Export", "导出", "내보내기"),
                        A::Transfer(false),
                        false,
                    ))
                    .child(div().flex_1())
                    .child(tool(
                        cx,
                        tr!("すべて初期化", "Reset all", "全部重置", "모두 초기화"),
                        A::ResetAll,
                        false,
                    ));
            }
            Screen::Pick(i) => {
                let choices = FIELDS[i].choices(&p.fonts);
                let current = state.value(FIELDS[i]);
                let h = (size.height - px(205.))
                    .clamp(px(72.), px(360.))
                    .min(px(choices.len() as f32 * 36.));
                card = card.child(small(FIELDS[i].hint())).child(
                    aux_list::rows(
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
                                            .child(
                                                div()
                                                    .flex_grow_1()
                                                    .flex_shrink_0()
                                                    .child(label.clone()),
                                            )
                                            .when(*v == current, |d| {
                                                d.child(small(tr!(
                                                    "現在の値",
                                                    "Current",
                                                    "当前值",
                                                    "현재 값"
                                                )))
                                            })
                                            .on_click(cx.listener(move |s, _, w, cx| {
                                                s.dispatch(action(A::Choose(n)), w, cx)
                                            })),
                                    )
                                })
                                .collect::<Vec<_>>()
                        }),
                    )
                    .h(h)
                    .track_scroll(&p.scroll),
                );
                footer = footer
                    .child(div().flex_1())
                    .child(tool(
                        cx,
                        tr!("キャンセル", "Cancel", "取消", "취소"),
                        A::Back,
                        false,
                    ))
                    .child(tool(
                        cx,
                        tr!("選択", "Select", "选择", "선택"),
                        A::Accept,
                        true,
                    ));
            }
            Screen::Transfer(import) => {
                card = card.child(small(if import {
                    tr!(
                        "JSON ファイルを指定し、適用前に変更内容を確認してください。",
                        "Select a JSON file and review the changes before applying them.",
                        "请选择 JSON 文件并在应用前确认更改。",
                        "JSON 파일을 선택하고 적용하기 전에 변경 사항을 확인하세요."
                    )
                } else {
                    tr!(
                        "新しい JSON ファイルを指定します。端末パス、履歴、文書、マクロ本文は含みません。",
                        "Choose a new JSON file. Local paths, history, documents and macro contents are excluded.",
                        "请选择新 JSON 文件。不包含本机路径、历史、文档或宏内容。",
                        "새 JSON 파일을 지정하세요. 로컬 경로, 기록, 문서와 매크로 내용은 제외됩니다."
                    )
                }));
                if !import {
                    card = card.child(row().child(tool(
                        cx,
                        if p.include_keys {
                            tr!(
                                "キー割当も含める　オン",
                                "Include shortcuts · On",
                                "包含快捷键　开",
                                "단축키 포함　켜기"
                            )
                        } else {
                            tr!(
                                "キー割当も含める　オフ",
                                "Include shortcuts · Off",
                                "包含快捷键　关",
                                "단축키 포함　끄기"
                            )
                        },
                        A::IncludeKeys,
                        p.include_keys,
                    )));
                }
                card = card.child(row().child(field(&k.value)).child(tool(
                    cx,
                    tr!("参照", "Browse", "浏览", "찾아보기"),
                    A::Browse,
                    false,
                )));
                footer = footer
                    .child(div().flex_1())
                    .child(tool(
                        cx,
                        tr!("キャンセル", "Cancel", "取消", "취소"),
                        A::Back,
                        false,
                    ))
                    .child(tool(
                        cx,
                        if import {
                            tr!("変更を確認", "Review changes", "确认更改", "변경 사항 확인")
                        } else {
                            tr!("書き出す", "Export", "导出", "내보내기")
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
                            tr!(
                                "キー割当も初期化　オン",
                                "Reset shortcuts · On",
                                "同时重置快捷键　开",
                                "단축키도 초기화　켜기"
                            )
                        } else {
                            tr!(
                                "キー割当も初期化　オフ",
                                "Reset shortcuts · Off",
                                "同时重置快捷键　关",
                                "단축키도 초기화　끄기"
                            )
                        },
                        A::IncludeKeys,
                        p.include_keys,
                    )));
                }
                card = card.child(small(plan.note.clone()));
                if !plan.center {
                    card = card.child(div().text_color(rgb(OLIVE)).child(trf!(
                        "変更予定　{} 件",
                        "Pending changes  {}",
                        "待更改　{} 项",
                        "변경 예정　{}개",
                        plan.changes.len()
                    )));
                    if !plan.changes.is_empty() {
                        card = card.child(
                            aux_list::rows(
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
                                                            .flex_grow_1()
                                                            .flex_shrink_0()
                                                            .child(name.clone()),
                                                    )
                                                    .child(small(old.clone()).flex_shrink_0())
                                                    .child("→")
                                                    .child(
                                                        div()
                                                            .text_color(rgb(OLIVE))
                                                            .flex_shrink_0()
                                                            .child(new.clone()),
                                                    ),
                                            )
                                        })
                                        .collect::<Vec<_>>()
                                }),
                            )
                            .h(px(34. * plan.changes.len().min(8) as f32)),
                        );
                    }
                }
                footer = footer
                    .child(div().flex_1())
                    .child(tool(
                        cx,
                        tr!("キャンセル", "Cancel", "取消", "취소"),
                        A::Back,
                        false,
                    ))
                    .when(plan.reset || !plan.changes.is_empty(), |d| {
                        d.child(tool(
                            cx,
                            if plan.center {
                                tr!("リセット", "Reset", "重置", "재설정")
                            } else if plan.reset {
                                tr!("初期化する", "Reset", "重置", "초기화")
                            } else {
                                tr!(
                                    "有効な変更を適用",
                                    "Apply valid changes",
                                    "应用有效更改",
                                    "유효한 변경 적용"
                                )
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
            .child(scroll_card(
                "preferences-scroll",
                if p.screen == Screen::List { 820. } else { 670. },
                card.child(footer),
            ))
    }
}
