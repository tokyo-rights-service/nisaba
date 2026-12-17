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
    key.map_or_else(
        || tr!("キー割当", "Shortcut", "快捷键", "단축키").into(),
        |n| format!("{modifier}{n}"),
    )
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
                .child(tr!("マクロ", "Macros", "宏", "매크로")),
        );
        if m.playing() {
            return pane.child(header_row(
                header
                    .child(tool(
                        cx,
                        tr!("停止  Esc", "Stop  Esc", "停止  Esc", "중지  Esc"),
                        Stop,
                        true,
                    ))
                    .child(m.status.clone()),
            ));
        }
        if m.recording {
            header = header
                .child(tool(
                    cx,
                    self.keyboard.badge(
                        "macro.record",
                        tr!(
                            "■ 記録停止",
                            "■ Stop recording",
                            "■ 停止录制",
                            "■ 기록 중지"
                        ),
                    ),
                    Record,
                    true,
                ))
                .child(div().text_color(rgb(BROWN)).child(trf!(
                    "● 記録中　{} 操作",
                    "● Recording  {} steps",
                    "● 正在录制　{} 步",
                    "● 기록 중　{}단계",
                    m.pending.len()
                )))
                .child(tr!(
                    "位置は方向キー・検索・表で指定　文書の文字列も記録されます",
                    "Move with arrow keys, Find or the table. Document text is also recorded.",
                    "可用方向键、查找或表格定位。文档中的文本也会被录制。",
                    "방향키, 찾기 또는 표로 이동하세요. 문서의 텍스트도 기록됩니다."
                ));
        } else {
            if draft {
                header = header
                    .child(trf!(
                        "{} 操作",
                        "{} steps",
                        "{} 步",
                        "{}단계",
                        m.pending.len()
                    ))
                    .child(tr!("名前", "Name", "名称", "이름"))
                    .child(field(&m.name).flex_1().min_w(px(100.)).max_w(px(216.)))
                    .child(tool(cx, tr!("保存", "Save", "保存", "저장"), Save, true));
            } else {
                header = header
                    .child(tool(
                        cx,
                        self.keyboard.badge(
                            "macro.record",
                            tr!("記録開始", "Record", "开始录制", "기록 시작"),
                        ),
                        Record,
                        false,
                    ))
                    .child(tool(
                        cx,
                        trf!(
                            "一覧  {}",
                            "List  {}",
                            "列表  {}",
                            "목록  {}",
                            m.store.entries().len()
                        ),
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
                        .child(trf!(
                            "{} 操作",
                            "{} steps",
                            "{} 步",
                            "{}단계",
                            entry.steps.len()
                        ));
                }
            }
            if draft || m.entry().is_some() {
                header = header
                    .child(if draft {
                        tool(cx, key_label(m.key()), Keys, m.keys).into_any_element()
                    } else {
                        button(
                            cx,
                            self.keyboard.macro_label(
                                m.selected.unwrap(),
                                tr!("キー割当", "Shortcut", "快捷键", "단축키"),
                            ),
                            Command::Keyboard(keyboard::Action::MacroKeys),
                            false,
                        )
                        .into_any_element()
                    })
                    .child(field(&m.count).w(px(58.)))
                    .child(tr!("回", "times", "次", "회"))
                    .child(tool(
                        cx,
                        self.keyboard
                            .badge("macro.play", tr!("再生", "Play", "播放", "재생")),
                        Play(false),
                        true,
                    ))
                    .child(tool(
                        cx,
                        tr!("末尾まで", "To end", "直到末尾", "끝까지"),
                        Play(true),
                        false,
                    ))
                    .child(tool(
                        cx,
                        match (draft, m.confirming) {
                            (true, false) => tr!("破棄", "Discard", "放弃", "버리기"),
                            (true, true) => {
                                tr!("破棄する", "Confirm discard", "确认放弃", "버리기 확인")
                            }
                            (false, false) => tr!("削除", "Delete", "删除", "삭제"),
                            (false, true) => {
                                tr!("削除する", "Confirm delete", "确认删除", "삭제 확인")
                            }
                        },
                        Remove,
                        m.confirming,
                    ));
            }
            header = header.child(div().flex_1()).child(tool(
                cx,
                tr!("閉じる", "Close", "关闭", "닫기"),
                Toggle,
                false,
            ));
        }
        pane = pane.child(header_row(header));
        if m.list {
            let n = m.store.entries().len();
            if n == 0 {
                pane = pane.child(tr!(
                    "保存したマクロはありません",
                    "No saved macros",
                    "没有已保存的宏",
                    "저장된 매크로가 없습니다"
                ));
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
                                        .child(trf!(
                                            "{} 操作",
                                            "{} steps",
                                            "{} 步",
                                            "{}단계",
                                            entry.steps.len()
                                        ))
                                        .child(s.keyboard.macro_label(
                                            i,
                                            tr!("未割当", "Unassigned", "未分配", "미지정"),
                                        ))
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
            let mut keys = row()
                .child(tr!("割当", "Assign", "分配", "할당"))
                .child(tool(
                    cx,
                    tr!("なし", "None", "无", "없음"),
                    Bind(None),
                    m.key().is_none(),
                ));
            for i in 1..=9 {
                let key = Some(i);
                let label = key_label(key);
                keys = keys.child(tool(cx, label, Bind(key), m.key() == key));
            }
            pane = pane.child(scrollbar::strip("macro-keys", keys, 32.));
        }
        if draft && !m.recording {
            pane=pane.child(div().text_color(rgb(MUTED))
                    .child(tr!("記録には文書の文字列が含まれます。保存すると、この端末の macros.json に平文で残ります。", "Recordings include document text. Saving stores it as plain text in macros.json on this device.", "录制内容包含文档文本。保存后，这些文本将以明文形式存储在本机的 macros.json 中。", "기록에는 문서의 텍스트가 포함됩니다. 저장하면 이 기기의 macros.json에 평문으로 남습니다.")));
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
