use super::*;
use json::{Kind, Node};
use tree::{Action as J, Pick};

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Array => "配列",
        Kind::Object => "オブジェクト",
        Kind::Number => "数値",
        Kind::String => "文字列",
        Kind::Null => "null",
        Kind::Bool => "真偽値",
    }
}

fn short(s: &str) -> String {
    let mut chars = s.chars();
    let mut out = chars
        .by_ref()
        .take(160)
        .map(|c| match c {
            '\r' => '␍',
            '\n' => '↵',
            '\t' => '⇥',
            c if c.is_control() => '�',
            c => c,
        })
        .collect::<String>();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

fn value(raw: &str, kind: Kind, count: usize) -> String {
    match kind {
        Kind::Array => format!("[ {count} 件 ]"),
        Kind::Object => format!("{{ {count} 件 }}"),
        Kind::String if raw.len() <= 16384 => match serde_json::from_str::<String>(raw) {
            Ok(s) if s.is_empty() => "\"\"".into(),
            Ok(s) => short(&s),
            Err(_) => short(raw),
        },
        _ => short(raw),
    }
}

impl Editor {
    pub(super) fn json_field(
        &self,
        mut line: Div,
        n: &Node,
        kind: Kind,
        cx: &Context<Self>,
    ) -> Div {
        line = line.child(format!("元の型　{}", kind_name(n.kind)));
        if tree::scalar(n.kind) {
            line = line.child(div().ml_3().text_color(rgb(MUTED)).child("適用する型"));
            for k in [Kind::String, Kind::Number, Kind::Bool, Kind::Null] {
                line = line.child(button(cx, kind_name(k), Command::JsonType(k), k == kind));
            }
        }
        line.child(div().ml_2().text_color(rgb(MUTED)).child(match kind {
            Kind::String => "引用符を含む JSON 文字列を入力",
            Kind::Number => "例　1.00、-20、1e3",
            Kind::Bool => "true または false を入力",
            Kind::Null => "null を入力",
            _ => "同じ型の JSON 値を入力",
        }))
        .child(div().flex_1())
        .child(if cfg!(target_os = "macos") {
            "⌘ Enter で適用　Esc で取消"
        } else {
            "Ctrl+Enter で適用　Esc で取消"
        })
    }

    pub(super) fn json_tools(&self, cx: &Context<Self>) -> Div {
        let mut row = bar().h(px(37.)).bg(rgb(OAT));
        if self.tab().mode.dialect().is_some_and(json::Dialect::lines) {
            row = row.child(
                div()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child("1 行 1 件・整形不可"),
            );
        } else {
            row = row.child(button(cx, "整形", Command::Format(true), false));
        }
        row = row.child(button(cx, "圧縮", Command::Format(false), false));
        if let Some(n) = self.json_node() {
            row = row
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .ml_3()
                        .text_color(rgb(BROWN))
                        .child(short(&tree::label(n, self.tab().mode))),
                )
                .when(n.duplicate, |d| {
                    d.child(div().text_color(rgb(BROWN)).text_xs().child("重複パス"))
                })
                .child(button(
                    cx,
                    "パスをコピー",
                    Command::Json(J::CopyPath),
                    false,
                ))
                .child(button(cx, "値を編集", Command::Json(J::Edit), false));
        } else {
            row = row.child(div().ml_3().truncate().text_color(rgb(MUTED)).child(
                if self.tree.index.is_none() {
                    "解析中…"
                } else {
                    "原文またはツリーで値を選択"
                },
            ));
        }
        let mut tools = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .child(row.id("json-tools").overflow_x_scroll());
        if let Some(index) = &self.tree.index
            && let Some(issue) = index.data.issues.get(index.issue)
        {
            let count = index.data.issues.len();
            let msg = format!(
                "{}　{} 行 {} 桁　{}",
                if issue.warning { "注意" } else { "エラー" },
                issue.line,
                issue.column,
                issue.message
            );
            tools = tools.child(
                bar()
                    .h(px(34.))
                    .bg(rgb(0xffefcb))
                    .text_color(rgb(BROWN))
                    .child(div().flex_1().min_w_0().truncate().child(msg))
                    .child(format!("{} / {count}", index.issue + 1))
                    .child(button(
                        cx,
                        "該当箇所へ",
                        Command::Json(J::Issue(false)),
                        false,
                    ))
                    .when(count > 1, |d| {
                        d.child(button(cx, "次の診断", Command::Json(J::Issue(true)), false))
                    }),
            );
        }
        tools
    }

    pub(super) fn json_pane(&self, cx: &Context<Self>) -> Div {
        let mut body = div()
            .id("json-tree")
            .track_focus(&self.tree.focus)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0();
        if let Some(index) = &self.tree.index {
            let rows = index.rows.len();
            if rows == 0 {
                body = body.child(
                    div()
                        .p_4()
                        .text_color(rgb(MUTED))
                        .child("表示できる値がありません。原文を確認してください。"),
                );
            } else {
                body = body
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .h(px(35.))
                            .px_3()
                            .border_b_1()
                            .border_color(rgb(HAIR))
                            .text_color(rgb(OLIVE))
                            .child(div().flex_1().pl_2().child("キー"))
                            .child(div().flex_1().child("値"))
                            .child(div().w(px(91.)).child("型")),
                    )
                    .child(
                        uniform_list(
                            "json-rows",
                            rows,
                            cx.processor(|s, range: Range<usize>, _, cx| {
                                let index = s.tree.index.as_ref().unwrap();
                                range
                                    .map(|r| s.json_row(index, index.rows[r], cx))
                                    .collect()
                            }),
                        )
                        .track_scroll(&self.tree.scroll)
                        .flex_1()
                        .min_h_0(),
                    )
                    .child(
                        div()
                            .h(px(33.))
                            .px_3()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_color(rgb(MUTED))
                            .text_xs()
                            .border_t_1()
                            .border_color(rgb(HAIR))
                            .child(format!("{rows} / {} 項目", index.data.nodes.len()))
                            .child(
                                div()
                                    .flex_1()
                                    .truncate()
                                    .child("ダブルクリック・Enter で編集"),
                            )
                            .when(rows < index.data.nodes.len(), |d| {
                                d.child(button(cx, "すべて展開", Command::Json(J::Expand), false))
                            }),
                    );
            }
        }
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .border_l_1()
            .border_color(rgb(HAIR))
            .child(body)
    }

    fn json_row(&self, index: &tree::Outline, ix: usize, cx: &Context<Self>) -> Stateful<Div> {
        let n = &index.data.nodes[ix];
        let key = self.tree.key.unwrap();
        let label = if n.depth == 0 && key.1.dialect().is_some_and(json::Dialect::lines) {
            format!("{} 行　$", n.line)
        } else if n.key.is_empty() {
            "\"\"".to_string()
        } else {
            short(&n.key)
        };
        let selected = index.current == Some(ix);
        let mut name = div()
            .flex()
            .items_center()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .pr_2()
            .child(div().w(px(13. * n.depth.min(8) as f32)).flex_shrink_0());
        if index.counts[ix] > 0 {
            name = name.child(
                div()
                    .id(("json-fold", ix))
                    .w(px(23.))
                    .flex_shrink_0()
                    .text_center()
                    .text_color(rgb(OLIVE))
                    .hover(|d| d.bg(rgb(HAIR)))
                    .on_click(cx.listener(move |s, _, w, cx| {
                        cx.stop_propagation();
                        s.pick_node(key, ix, Pick::Fold, w, cx)
                    }))
                    .child(if self.tab().tree.folded.contains(&ix) {
                        "▶"
                    } else {
                        "▼"
                    }),
            );
        } else {
            name = name.child(div().w(px(23.)).flex_shrink_0());
        }
        name = name
            .child(div().min_w_0().truncate().child(label))
            .when(n.duplicate, |d| {
                d.child(div().text_xs().ml_1().text_color(rgb(BROWN)).child("重複"))
            });
        let raw = self
            .input
            .read(cx)
            .text()
            .get(n.range.clone())
            .unwrap_or_default();
        let display = value(raw, n.kind, index.counts[ix]);
        let color = match n.kind {
            Kind::Object | Kind::Array | Kind::Null => MUTED,
            Kind::String => OLIVE,
            Kind::Bool | Kind::Number => BROWN,
        };
        div()
            .id(("json-node", ix))
            .w_full()
            .h(px(33.))
            .px_3()
            .flex()
            .items_center()
            .cursor_pointer()
            .border_b_1()
            .border_color(rgb(HAIR))
            .when(selected, |d| d.bg(rgb(0xdce6bc)))
            .when(!selected, |d| d.hover(|s| s.bg(rgb(OAT))))
            .child(name)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .pr_2()
                    .text_color(rgb(color))
                    .child(display),
            )
            .child(
                div()
                    .w(px(91.))
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(kind_name(n.kind)),
            )
            .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                s.pick_node(
                    key,
                    ix,
                    if e.click_count() >= 2 {
                        Pick::Edit
                    } else {
                        Pick::Select
                    },
                    w,
                    cx,
                )
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, value};
    #[test]
    fn show_decoded_strings_and_verbatim_numbers() {
        assert_eq!(value(r#""\u9ea6""#, Kind::String, 0), "麦");
        assert_eq!(value(r#""a\nb""#, Kind::String, 0), "a↵b");
        assert_eq!(value("1.00", Kind::Number, 0), "1.00");
    }
}
