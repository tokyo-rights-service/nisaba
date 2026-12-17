use super::*;
use crate::scrollbar::{horizontal, tracked};
use markdown::{
    edit::Action as Edit,
    paste::Align,
    render::{Alignment, Kind, Style},
};
use md::{Action as M, Layout};

fn tool(cx: &Context<Editor>, label: &'static str, action: M, active: bool) -> impl IntoElement {
    button(cx, label, Command::Markdown(action), active)
}

impl Editor {
    pub(super) fn markdown_tools(&self, cx: &Context<Self>) -> impl IntoElement {
        let mut row = bar().bg(rgb(OAT)).h(px(36.)).text_sm();
        for (glyph, id, edit) in [
            ("heading", "markdown.heading", Edit::Heading),
            ("task", "markdown.task", Edit::Task),
            ("bold", "markdown.bold", Edit::Bold),
            ("italic", "markdown.italic", Edit::Italic),
            ("strike", "markdown.strike", Edit::Strike),
            ("code", "markdown.code", Edit::Code),
            ("link", "markdown.link", Edit::Link),
            ("image", "markdown.image", Edit::Image),
            ("indent", "markdown.indent", Edit::Indent),
            ("outdent", "markdown.outdent", Edit::Outdent),
        ] {
            let title = &self
                .keyboard
                .items
                .iter()
                .find(|i| i.id == id)
                .expect("registered Markdown command")
                .name;
            let label = chrome::hint(self, id, title);
            row = row.child(
                div()
                    .id(id)
                    .size(px(30.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|d| d.bg(rgb(0xe9ecd9)))
                    .tooltip(move |_, cx| chrome::tip(label.clone(), cx))
                    .on_click(cx.listener(move |s, _, w, cx| {
                        s.dispatch(Command::Markdown(M::Edit(edit)), w, cx)
                    }))
                    .child(icons::icon(glyph, 16., 0x352f27)),
            );
        }
        row = row.child(tool(cx, "表として貼り付け", M::Paste, false));
        if self.tab().md.layout != Layout::Split {
            row = row.child(tool(cx, "目次", M::Outline, false));
            if let Some(reason) = self.tab().md.manual {
                row = row
                    .child(reason)
                    .child(tool(cx, "更新", M::Refresh, false))
                    .child(tool(cx, "自動に戻す", M::Automatic, false));
            }
        }
        horizontal("markdown-tools", row.min_w_full().whitespace_nowrap())
            .h(px(36.))
            .flex_shrink_0()
    }

    pub(super) fn markdown_pane(&self, cx: &Context<Self>) -> Div {
        let md = &self.tab().md;
        let mut header = bar()
            .h(px(37.))
            .text_sm()
            .text_color(rgb(OLIVE))
            .child(tool(
                cx,
                if md.outline { "本文へ" } else { "目次" },
                M::Outline,
                md.outline,
            ))
            .child(
                div()
                    .flex_shrink_0()
                    .child(if self.preview.pending.is_some() {
                        "更新中…".to_string()
                    } else if let Some(reason) = md.manual {
                        format!(
                            "手動 · {} · {}",
                            reason,
                            self.preview
                                .revision
                                .map_or("未更新".to_owned(), |r| format!("版 {}", r.sequence()))
                        )
                    } else if md.outline {
                        format!("見出し　{} 件", self.preview.headings.len())
                    } else {
                        "プレビュー　·　クリックで原文へ".to_owned()
                    }),
            )
            .child(div().flex_1())
            .child(tool(cx, "更新", M::Refresh, false));
        if md.manual.is_some() {
            header = header.child(tool(cx, "自動に戻す", M::Automatic, false));
        }
        let mut body = div()
            .id("markdown-preview")
            .track_focus(&self.preview.focus)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0();
        if let Some(rev) = self.preview.revision {
            if md.outline {
                if self.preview.headings.is_empty() {
                    body = body.child(
                        div()
                            .p_4()
                            .text_color(rgb(MUTED))
                            .child("見出しがありません"),
                    );
                }
                let outline = aux_list::rows(
                    "markdown-outline",
                    self.preview.headings.len(),
                    cx.processor(move |s, range: Range<usize>, _, cx| {
                        range
                            .map(|n| {
                                let ix = s.preview.headings[n];
                                let b = &s.preview.blocks[ix];
                                let level = match b.kind {
                                    Kind::Heading(l) => l,
                                    _ => 1,
                                };
                                div()
                                    .flex()
                                    .pr_3()
                                    .id(("heading", ix))
                                    .h(px(34.))
                                    .pl(px(16. * level as f32))
                                    .py_1()
                                    .cursor_pointer()
                                    .hover(|d| d.bg(rgb(OAT)))
                                    .on_click(cx.listener(move |s, _, w, cx| {
                                        s.dispatch(Command::Markdown(M::Jump(rev, ix)), w, cx)
                                    }))
                                    .child(div().flex_shrink_0().child(
                                        if b.text.len() > md::MAX_LINE_BYTES {
                                            md::OMITTED_LINE.to_owned()
                                        } else {
                                            b.text.replace('\n', " ")
                                        },
                                    ))
                            })
                            .collect()
                    }),
                );
                body = body.child(outline);
            } else {
                let preview = list(
                    self.preview.list.clone(),
                    cx.processor(move |s, ix: usize, _, cx| {
                        paragraph(&s.preview, rev, ix, cx).into_any_element()
                    }),
                )
                .flex_shrink_0()
                .w_full()
                .h_full()
                .min_w(self.preview.table_width.max(self.preview.code_width));
                body = body.child(
                    tracked(
                        "markdown-body",
                        div().flex().pb(px(7.)).child(preview),
                        &self.preview.horizontal,
                    )
                    .flex_1()
                    .w_full(),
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
            .child(
                horizontal("markdown-header", header.min_w_full().whitespace_nowrap())
                    .h(px(37.))
                    .flex_shrink_0(),
            )
            .child(body)
    }
}

fn highlight(style: Style) -> HighlightStyle {
    let mut h = HighlightStyle::default();
    match style {
        Style::Bold => h.font_weight = Some(FontWeight::BOLD),
        Style::Italic => h.font_style = Some(FontStyle::Italic),
        Style::Strike => {
            h.strikethrough = Some(StrikethroughStyle {
                thickness: px(1.),
                color: None,
            })
        }
        Style::Code => {
            h.background_color = Some(rgb(0xf0ede4).into());
            h.color = Some(rgb(BROWN).into());
        }
        Style::Image | Style::Link | Style::String => h.color = Some(rgb(OLIVE).into()),
        Style::Number => h.color = Some(rgb(0xba7310).into()),
        Style::Keyword => {
            h.color = Some(rgb(BROWN).into());
            h.font_weight = Some(FontWeight::BOLD);
        }
        Style::Comment => h.color = Some(rgb(MUTED).into()),
    }
    h
}

fn visible_columns(count: usize, left: Pixels, width: Pixels) -> Range<usize> {
    // Include the maximum indentation and one partial column at each edge.
    let first = (f32::from(left) / md::COLUMN) as usize;
    let end = (f32::from(left + width) / md::COLUMN) as usize + 2;
    first.saturating_sub(2).min(count)..end.min(count)
}

// Keep potential multi-line cells in layout even off screen. Otherwise moving
// sideways changes the height of a table row and the list's vertical anchor.
// Six 16 px glyphs fit inside a 120 px column after padding and the border.
fn may_wrap(text: &str) -> bool {
    text.chars().nth(6).is_some() || text.contains(['\n', '\t'])
}

fn paragraph(
    preview: &md::Preview,
    rev: Revision,
    ix: usize,
    cx: &Context<Editor>,
) -> impl IntoElement {
    let b = &preview.blocks[ix];
    let viewport = preview.horizontal.bounds().size.width;
    let mut row = div()
        .when(
            viewport > px(0.) && !matches!(b.kind, Kind::Code(_) | Kind::Metadata),
            |d| d.max_w(viewport.max(md::table_width(b))),
        )
        .w_full()
        .flex()
        .items_start()
        .gap_2()
        .text_base()
        .line_height(px(25.))
        .pl(px(md::indent(b)))
        .pr_4()
        .py_1();
    let mut body = div().flex_1().min_w_0();
    let mut text = true;
    match &b.kind {
        Kind::Heading(level) => {
            let size = match level {
                1 => 25.,
                2 => 21.,
                3 => 18.,
                _ => 16.,
            };
            body = body
                .pt_2()
                .pb_1()
                .text_size(px(size))
                .line_height(px(size + 9.))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(BROWN));
            if *level <= 2 {
                body = body.border_b_1().border_color(rgb(HAIR));
            }
        }
        Kind::Quote => {
            body = body
                .pl_3()
                .border_l_2()
                .border_color(rgb(OLIVE))
                .text_color(rgb(MUTED))
        }
        Kind::Item(label) | Kind::Footnote(label) => {
            row = row.child(div().text_color(rgb(OLIVE)).child(label.clone()))
        }
        Kind::Task { done, .. } => {
            row = row.child(
                div()
                    .id(("task", ix))
                    .mt(px(3.))
                    .size(px(19.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_1()
                    .border_color(rgb(OLIVE))
                    .rounded_sm()
                    .cursor_pointer()
                    .when(*done, |d| {
                        d.bg(rgb(OLIVE)).text_color(rgb(PAPER)).child("✓")
                    })
                    .on_click(cx.listener(move |s, _, w, cx| {
                        cx.stop_propagation();
                        s.dispatch(Command::Markdown(M::Check(rev, ix)), w, cx)
                    })),
            );
            if *done {
                body = body.text_color(rgb(MUTED));
            }
        }
        Kind::Code(_) | Kind::Metadata => {
            let label = if let Kind::Code(lang) = &b.kind {
                lang.as_str()
            } else {
                "YAML"
            };
            let padding = px(md::indent(b) + 16.);
            row = row.on_children_prepainted(cx.processor(
                move |s, children: Vec<Bounds<Pixels>>, w, _| {
                    if let Some(child) = children.first() {
                        let width = child.size.width + padding;
                        if s.preview.code_width < width {
                            s.preview.code_width = width;
                            w.request_animation_frame();
                        }
                    }
                },
            ));
            body = div()
                .flex_shrink_0()
                .whitespace_nowrap()
                .bg(rgb(OAT))
                .rounded_md()
                .px_3()
                .py_2()
                .text_sm()
                .line_height(px(22.))
                .when(!label.is_empty(), |d| {
                    d.child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(label.to_owned()),
                    )
                });
        }
        Kind::Table {
            header,
            cells,
            alignment,
        } => {
            text = false;
            // A wider table or code block can move every cell off screen.
            row = row.py_0().min_h(px(if *header { 35. } else { 34. }));
            body = body
                .flex()
                .border_l_1()
                .border_color(rgb(HAIR))
                .when(*header, |d| {
                    d.bg(rgb(OAT))
                        .border_t_1()
                        .font_weight(FontWeight::SEMIBOLD)
                });
            let wide = md::table_width(b) > viewport;
            let columns = visible_columns(cells.len(), -preview.horizontal.offset().x, viewport);
            let mut start = 0;
            let mut skipped = 0;
            for (column, cell) in cells.iter().enumerate() {
                let end = start + cell.len();
                if wide && !columns.contains(&column) && !may_wrap(cell) {
                    skipped += 1;
                    start = end + 1;
                    continue;
                }
                if skipped > 0 {
                    body = body.child(div().flex_shrink_0().w(px(skipped as f32 * md::COLUMN)));
                    skipped = 0;
                }
                let content = if cell.len() > md::MAX_LINE_BYTES && !cell.contains('\n') {
                    StyledText::new(md::OMITTED_LINE)
                } else {
                    StyledText::new(cell.clone()).with_highlights(
                        b.spans[b.spans.partition_point(|s| s.range.start < start)..]
                            .iter()
                            .take_while(|s| s.range.end <= end)
                            .map(|s| {
                                (
                                    s.range.start - start..s.range.end - start,
                                    highlight(s.style),
                                )
                            }),
                    )
                };
                start = end + 1;
                body = body.child(
                    div()
                        .map(|d| {
                            if wide {
                                d.w(px(md::COLUMN)).flex_shrink_0()
                            } else {
                                d.flex_1().min_w_0()
                            }
                        })
                        .px_2()
                        .py_1()
                        .border_b_1()
                        .border_r_1()
                        .border_color(rgb(HAIR))
                        .when(
                            matches!(alignment.get(column), Some(Alignment::Center)),
                            |d| d.text_center(),
                        )
                        .when(
                            matches!(alignment.get(column), Some(Alignment::Right)),
                            |d| d.text_right(),
                        )
                        .overflow_hidden()
                        .child(content),
                );
            }
        }
        Kind::Rule => {
            text = false;
            body = body.my_2().h(px(1.)).bg(rgb(HAIR));
        }
        Kind::Paragraph => {}
    }
    if text {
        body = body.child(
            StyledText::new(b.text.clone()).with_highlights(
                b.spans
                    .iter()
                    .map(|span| (span.range.clone(), highlight(span.style))),
            ),
        );
    }
    row.id(("paragraph", ix))
        .cursor_pointer()
        .hover(|d| d.bg(rgb(0xf7f6ef)))
        .on_click(
            cx.listener(move |s, _, w, cx| s.dispatch(Command::Markdown(M::Jump(rev, ix)), w, cx)),
        )
        .child(body)
}

fn sample(id: &'static str, label: &str, text: &str) -> Div {
    let mut box_ = div()
        .min_w_full()
        .flex_shrink_0()
        .whitespace_nowrap()
        .bg(rgb(OAT))
        .p_2()
        .rounded_md()
        .child(
            div()
                .text_xs()
                .text_color(rgb(MUTED))
                .child(label.to_owned()),
        );
    for line in text.lines().take(4) {
        box_ = box_.child(div().child(if line.len() > md::MAX_LINE_BYTES {
            "長い行の見本を省略（貼り付け内容は保持）".to_owned()
        } else {
            line.replace('\t', " ⇥ ")
        }));
    }
    horizontal(id, box_).flex_shrink_0().w_full()
}

pub(super) fn paste_card(p: &md::Paste, cx: &Context<Editor>) -> Div {
    let mut card = div().flex().flex_col().gap_2().child(
        div()
            .flex()
            .flex_wrap()
            .gap_1()
            .child(tool(cx, "CSV", M::Delimiter(','), p.delimiter == ','))
            .child(tool(cx, "TSV", M::Delimiter('\t'), p.delimiter == '\t'))
            .child(tool(cx, "先頭行を見出しにする", M::Header, p.header)),
    );
    let mut align = div().flex().flex_wrap().gap_1();
    for (name, a) in [
        ("指定なし", Align::Default),
        ("左寄せ", Align::Left),
        ("中央", Align::Center),
        ("右寄せ", Align::Right),
    ] {
        align = align.child(tool(cx, name, M::Alignment(a), p.align == a));
    }
    card = card
        .child(align)
        .child(sample("paste-source", "変換前　·　先頭 4 行", &p.source));
    match &p.converted {
        Ok(c) => {
            card = card.child(sample(
                "paste-result",
                &format!("変換後　·　入力 {} 行 × {} 列", c.rows, c.columns),
                &c.markdown,
            ));
            if c.has_spaces {
                card = card.child(
                    div()
                        .text_color(rgb(BROWN))
                        .child("セル前後の空白が表示で省略される場合があります"),
                );
            }
            if c.has_breaks {
                card = card.child(tool(
                    cx,
                    "セル内改行を <br> に変換する",
                    M::Breaks,
                    p.breaks,
                ));
            }
        }
        Err(e) => card = card.child(div().text_color(rgb(BROWN)).child(e.clone())),
    }
    card
}

#[cfg(test)]
mod tests {
    use super::{md, px, visible_columns};
    #[test]
    fn virtual_table_includes_both_ends_and_skips_distant_cells() {
        assert_eq!(visible_columns(10_000, px(0.), px(300.)).start, 0);
        let last = visible_columns(10_000, px(10_000. * md::COLUMN - 300.), px(300.));
        assert_eq!(last.end, 10_000);
        assert!(last.len() <= 6);
        assert!(visible_columns(2, px(1_000.), px(300.)).is_empty());
        assert!(super::may_wrap("a\nb"));
        assert!(super::may_wrap("長い値が折り返される"));
        assert!(!super::may_wrap("値"));
    }
}
