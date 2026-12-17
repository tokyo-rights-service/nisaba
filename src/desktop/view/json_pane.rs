use super::*;
use crate::scrollbar::horizontal;
use json::{Kind, Node};
use tree::{Action as J, MAX_LABEL_BYTES, Pick};

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Array => tr!("配列", "Array", "数组", "배열"),
        Kind::Object => tr!("オブジェクト", "Object", "对象", "객체"),
        Kind::Number => tr!("数値", "Number", "数字", "숫자"),
        Kind::String => tr!("文字列", "String", "字符串", "문자열"),
        Kind::Null => "null",
        Kind::Bool => tr!("真偽値", "Boolean", "布尔值", "불리언"),
    }
}

fn single_line(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\r' => '␍',
            '\n' => '↵',
            '\t' => '⇥',
            c if c.is_control() => '�',
            c => c,
        })
        .collect()
}

fn oversized(s: &str) -> String {
    let prefix = single_line(&s[..s.floor_char_boundary(96)]);
    trf!(
        "省略 · クリックで原文へ　{prefix}…",
        "Shortened · Click for source  {prefix}…",
        "已省略，点击查看源文本　{prefix}…",
        "생략됨 · 클릭하여 원문 보기　{prefix}…"
    )
}

fn value(raw: &str, kind: Kind, count: usize) -> String {
    match kind {
        Kind::Array => trf!(
            "[ {count} 件 ]",
            "[ {count} ]",
            "[ {count} 项 ]",
            "[ {count}개 ]"
        ),
        Kind::Object => trf!(
            "{{ {count} 件 }}",
            "{{ {count} }}",
            "{{ {count} 项 }}",
            "{{ {count}개 }}"
        ),
        _ if raw.len() > MAX_LABEL_BYTES => oversized(raw),
        Kind::String => match serde_json::from_str::<String>(raw) {
            Ok(s) if s.is_empty() => "\"\"".into(),
            Ok(s) => single_line(&s),
            Err(_) => single_line(raw),
        },
        _ => single_line(raw),
    }
}

// Measure the children at their natural width. Only mounted rows participate,
// so opening or scrolling a tree never shapes the whole document. Rebuilding
// the outline after a fold clears these maxima.
fn column(index: &tree::Outline, col: usize, cx: &Context<Editor>) -> Div {
    div()
        .flex()
        .items_center()
        .flex_1()
        .min_w(index.columns[col])
        .whitespace_nowrap()
        .on_children_prepainted(cx.processor(move |s, bounds: Vec<Bounds<Pixels>>, w, _| {
            let Some(index) = &mut s.tree.index else {
                return;
            };
            let (Some(first), Some(last)) = (bounds.first(), bounds.last()) else {
                return;
            };
            let width = last.right() - first.left() + px(8.);
            if index.columns[col] < width {
                index.columns[col] = width;
                w.request_animation_frame();
            }
        }))
}

impl Editor {
    pub(super) fn json_field(
        &self,
        mut line: Div,
        n: &Node,
        kind: Kind,
        cx: &Context<Self>,
    ) -> Div {
        line = line.child(trf!(
            "元の型　{}",
            "Original type  {}",
            "原类型　{}",
            "원래 유형　{}",
            kind_name(n.kind)
        ));
        if tree::scalar(n.kind) {
            line = line.child(div().ml_3().text_color(rgb(MUTED)).child(tr!(
                "適用する型",
                "New type",
                "新类型",
                "새 유형"
            )));
            for k in [Kind::String, Kind::Number, Kind::Bool, Kind::Null] {
                line = line.child(button(cx, kind_name(k), Command::JsonType(k), k == kind));
            }
        }
        line.child(div().ml_2().text_color(rgb(MUTED)).child(match kind {
            Kind::String => tr!(
                "引用符を含む JSON 文字列を入力",
                "Enter a JSON string with quotes",
                "请输入带引号的 JSON 字符串",
                "따옴표를 포함한 JSON 문자열 입력"
            ),
            Kind::Number => tr!(
                "例　1.00、-20、1e3",
                "Example  1.00, -20, 1e3",
                "示例　1.00、-20、1e3",
                "예시　1.00, -20, 1e3"
            ),
            Kind::Bool => tr!(
                "true または false を入力",
                "Enter true or false",
                "请输入 true 或 false",
                "true 또는 false 입력"
            ),
            Kind::Null => tr!("null を入力", "Enter null", "请输入 null", "null 입력"),
            _ => tr!(
                "同じ型の JSON 値を入力",
                "Enter a JSON value of the same type",
                "请输入同类型的 JSON 值",
                "같은 유형의 JSON 값 입력"
            ),
        }))
        .child(div().flex_1())
        .child(if cfg!(target_os = "macos") {
            tr!(
                "⌘ Enter で適用　Esc で取消",
                "⌘ Enter apply · Esc cancel",
                "⌘ Enter 应用　Esc 取消",
                "⌘ Enter 적용　Esc 취소"
            )
        } else {
            tr!(
                "Ctrl+Enter で適用　Esc で取消",
                "Ctrl+Enter apply · Esc cancel",
                "Ctrl+Enter 应用　Esc 取消",
                "Ctrl+Enter 적용　Esc 취소"
            )
        })
    }

    pub(super) fn json_tools(&self, cx: &Context<Self>) -> Div {
        let mut row = bar()
            .h(px(37.))
            .bg(rgb(OAT))
            .min_w_full()
            .whitespace_nowrap();
        if self.tab().mode.dialect().is_some_and(json::Dialect::lines) {
            row = row.child(div().text_xs().text_color(rgb(MUTED)).child(tr!(
                "1 行 1 件・整形不可",
                "One per line · Formatting unavailable",
                "每行一项，无法格式化",
                "한 줄에 한 항목 · 서식 지정 불가"
            )));
        } else {
            row = row.child(button(
                cx,
                tr!("整形", "Format", "格式化", "서식 지정"),
                Command::Format(true),
                false,
            ));
        }
        row = row.child(button(
            cx,
            tr!("圧縮", "Minify", "压缩", "압축"),
            Command::Format(false),
            false,
        ));
        if let Some(n) = self.json_node() {
            row = row
                .child(
                    div()
                        .flex_shrink_0()
                        .ml_3()
                        .text_color(rgb(BROWN))
                        .child(single_line(&tree::label(n, self.tab().mode))),
                )
                .child(div().flex_1())
                .when(n.duplicate, |d| {
                    d.child(div().text_color(rgb(BROWN)).text_xs().child(tr!(
                        "重複パス",
                        "Duplicate path",
                        "重复路径",
                        "중복 경로"
                    )))
                })
                .child(button(
                    cx,
                    tr!("パスをコピー", "Copy path", "复制路径", "경로 복사"),
                    Command::Json(J::CopyPath),
                    false,
                ))
                .child(button(
                    cx,
                    tr!("値を編集", "Edit value", "编辑值", "값 편집"),
                    Command::Json(J::Edit),
                    false,
                ));
        } else {
            row = row.child(div().ml_3().flex_shrink_0().text_color(rgb(MUTED)).child(
                if self.tree.index.is_none() {
                    tr!("解析中…", "Parsing…", "正在解析…", "분석 중…")
                } else {
                    tr!(
                        "原文またはツリーで値を選択",
                        "Select a value in the source or tree",
                        "请在源文本或树中选择值",
                        "원문 또는 트리에서 값 선택"
                    )
                },
            ));
        }
        let mut tools = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .child(horizontal("json-tools", row).h(px(37.)).flex_shrink_0());
        if let Some(index) = &self.tree.index
            && let Some(issue) = index.data.issues.get(index.issue)
        {
            let count = index.data.issues.len();
            let msg = trf!(
                "{}　{} 行 {} 桁　{}",
                "{}  Ln {}, Col {}  {}",
                "{}　第 {} 行第 {} 列　{}",
                "{}　{}행 {}열　{}",
                if issue.warning {
                    tr!("注意", "Warning", "警告", "경고")
                } else {
                    tr!("エラー", "Error", "错误", "오류")
                },
                issue.line,
                issue.column,
                issue.message
            );
            tools = tools.child(
                horizontal(
                    "json-issues",
                    bar()
                        .min_w_full()
                        .whitespace_nowrap()
                        .h(px(34.))
                        .bg(rgb(0xffefcb))
                        .text_color(rgb(BROWN))
                        .child(div().flex_shrink_0().child(msg))
                        .child(div().flex_1())
                        .child(format!("{} / {count}", index.issue + 1))
                        .child(button(
                            cx,
                            tr!("該当箇所へ", "Go to issue", "转到此处", "위치로 이동"),
                            Command::Json(J::Issue(false)),
                            false,
                        ))
                        .when(count > 1, |d| {
                            d.child(button(
                                cx,
                                tr!("次の診断", "Next issue", "下一问题", "다음 문제"),
                                Command::Json(J::Issue(true)),
                                false,
                            ))
                        }),
                )
                .h(px(34.))
                .flex_shrink_0(),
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
                body = body.child(div().p_4().text_color(rgb(MUTED)).child(tr!(
                    "表示できる値がありません。原文を確認してください。",
                    "No values to display. Check the source.",
                    "没有可显示的值，请检查源文本。",
                    "표시할 값이 없습니다. 원문을 확인하세요."
                )));
            } else {
                let [key, value] = index.columns;
                let contents = div()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .h_full()
                    .w_full()
                    .min_w(key + value + px(24. + 91. + scrollbar::THICKNESS))
                    .pr(px(scrollbar::THICKNESS))
                    .pb(px(scrollbar::THICKNESS))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .h(px(35.))
                            .px_3()
                            .border_b_1()
                            .border_color(rgb(HAIR))
                            .text_color(rgb(OLIVE))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(key)
                                    .pl_2()
                                    .child(tr!("キー", "Key", "键", "키")),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(value)
                                    .child(tr!("値", "Value", "值", "값")),
                            )
                            .child(
                                div()
                                    .w(px(91.))
                                    .flex_shrink_0()
                                    .child(tr!("型", "Type", "类型", "유형")),
                            ),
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
                    );
                body = body
                    .child(
                        horizontal("json-content", contents)
                            .flex_1()
                            .w_full()
                            .child(scrollbar::list_track("json-rows", &self.tree.scroll, None)),
                    )
                    .child(
                        horizontal(
                            "json-footer",
                            div()
                                .min_w_full()
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .h(px(33.))
                                .px_3()
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_color(rgb(MUTED))
                                .text_xs()
                                .border_t_1()
                                .border_color(rgb(HAIR))
                                .child(trf!(
                                    "{rows} / {} 項目",
                                    "{rows} / {} items",
                                    "{rows} / {} 项",
                                    "{rows} / {}개",
                                    index.data.nodes.len()
                                ))
                                .child(div().flex_shrink_0().child(tr!(
                                    "ダブルクリック・Enter で編集",
                                    "Double-click or press Enter to edit",
                                    "双击或按 Enter 编辑",
                                    "두 번 클릭 또는 Enter로 편집"
                                )))
                                .child(div().flex_1())
                                .when(rows < index.data.nodes.len(), |d| {
                                    d.child(button(
                                        cx,
                                        tr!("すべて展開", "Expand all", "全部展开", "모두 펼치기"),
                                        Command::Json(J::Expand),
                                        false,
                                    ))
                                }),
                        )
                        .h(px(33.))
                        .flex_shrink_0(),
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
            trf!("{} 行　$", "Ln {}  $", "第 {} 行　$", "{}행　$", n.line)
        } else if n.key.is_empty() {
            "\"\"".to_string()
        } else if n.key.len() > MAX_LABEL_BYTES {
            oversized(&n.key)
        } else {
            single_line(&n.key)
        };
        let selected = index.current == Some(ix);
        let mut name =
            column(index, 0, cx).child(div().w(px(13. * n.depth as f32)).flex_shrink_0());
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
            .child(
                div()
                    .flex_shrink_0()
                    .id(("json-key", ix))
                    .when(n.key.len() > MAX_LABEL_BYTES, |d| {
                        d.text_color(rgb(OLIVE))
                            .on_click(cx.listener(move |s, _, w, cx| {
                                cx.stop_propagation();
                                s.pick_node(key, ix, Pick::KeySource, w, cx);
                            }))
                    })
                    .child(label),
            )
            .when(n.duplicate, |d| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .ml_1()
                        .text_color(rgb(BROWN))
                        .child(tr!("重複", "Duplicate", "重复", "중복")),
                )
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
                column(index, 1, cx).child(
                    div()
                        .flex_shrink_0()
                        .text_color(rgb(color))
                        .id(("json-value", ix))
                        .when(tree::scalar(n.kind) && raw.len() > MAX_LABEL_BYTES, |d| {
                            d.on_click(cx.listener(move |s, _, w, cx| {
                                cx.stop_propagation();
                                s.pick_node(key, ix, Pick::ValueSource, w, cx);
                            }))
                        })
                        .child(display),
                ),
            )
            .child(
                div()
                    .w(px(91.))
                    .flex_shrink_0()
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
    fn preserve_the_end_of_long_keys_and_escaped_values() {
        let key = "麦".repeat(200);
        assert_eq!(super::single_line(&key), key);
        let raw = format!(r#""{}\u9ea6""#, "x".repeat(8192));
        assert!(value(&raw, Kind::String, 0).ends_with('麦'));
    }

    #[test]
    fn oversized_scalar_preview_is_bounded_before_json_decoding() {
        let raw = format!(r#""{}""#, "麦".repeat(1024 * 1024));
        let shown = value(&raw, Kind::String, 0);
        assert!(shown.contains("クリックで原文へ") && shown.len() < 256);
        assert_eq!(value(&raw, Kind::Array, 3), "[ 3 件 ]");
    }

    #[test]
    fn show_decoded_strings_and_verbatim_numbers() {
        assert_eq!(value(r#""\u9ea6""#, Kind::String, 0), "麦");
        assert_eq!(value(r#""a\nb""#, Kind::String, 0), "a↵b");
        assert_eq!(value("1.00", Kind::Number, 0), "1.00");
    }
}
