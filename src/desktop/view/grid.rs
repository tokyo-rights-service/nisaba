//! A view of the current source window. Row and column numbers never identify
//! an edit on their own: they belong to a revision, page and dialect.
use super::*;

type Index = Arc<delimited::RowIndex<'static>>;
type Address = (usize, usize);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Key {
    revision: Revision,
    page: Range<usize>,
    mode: Mode,
    simple: bool,
    eof: bool,
}

impl Key {
    fn of(tab: &Tab) -> Self {
        Self {
            revision: tab.file.document().revision(),
            page: tab.visible(),
            mode: tab.mode,
            simple: tab.simple,
            eof: tab.at_eof(),
        }
    }
}

pub(crate) struct Grid {
    pub(crate) focus: FocusHandle,
    key: Option<Key>,
    index: Option<Index>,
    task: Option<Task<()>>,
    first: usize,
    pub(crate) active: Option<Address>,
    // Several missing cells can have the same insertion point.
    picked: Option<(usize, Address)>,
}

impl Grid {
    pub(crate) fn new(cx: &mut Context<Editor>) -> Self {
        Self {
            focus: cx.focus_handle(),
            key: None,
            index: None,
            task: None,
            first: 0,
            active: None,
            picked: None,
        }
    }

    pub(crate) fn missing(&self, tab: &Tab) -> bool {
        self.key.as_ref() == Some(&Key::of(tab))
            && self.picked.is_some_and(|(at, _)| {
                tab.selection.anchor == tab.selection.head
                    && tab.selection.head == at + tab.visible().start
            })
    }

    fn columns(&mut self, total: usize, count: usize, follow: bool) -> Range<usize> {
        if follow && let Some((_, col)) = self.active {
            if col < self.first {
                self.first = col
            }
            if col >= self.first + count {
                self.first = col + 1 - count
            }
        }
        self.first = self.first.min(total.saturating_sub(count));
        self.first..(self.first + count).min(total)
    }
}

fn label(mut col: usize) -> String {
    let mut name = String::new();
    loop {
        name.insert(0, (b'A' + (col % 26) as u8) as char);
        if col < 26 {
            return name;
        }
        col = col / 26 - 1;
    }
}

fn display(value: &str) -> String {
    let end = value.floor_char_boundary(value.len().min(512));
    let mut short = value[..end]
        .replace("\r\n", "↵")
        .replace(['\r', '\n'], "↵")
        .replace('\t', "⇥");
    if end != value.len() {
        short.push('…')
    }
    short
}

fn primary(
    table: &delimited::RowIndex<'_>,
    text: &str,
    state: ViewState,
    skip: usize,
) -> Option<Address> {
    let at = state.head.checked_sub(skip)?;
    // A forward selection ends *after* the selected text. The delimiter
    // following the selection is not part of it.
    if state.anchor < state.head && at > 0 {
        let prev = text.get(skip..state.head)?.char_indices().next_back()?.0;
        return table.cell_at(prev);
    }
    table.cell_at(at)
}

struct Layout {
    columns: Range<usize>,
    gutter: f32,
    cell_width: f32,
    selected: Option<Address>,
    ranges: Vec<Range<usize>>,
    rows: pages::Rows,
}

impl Layout {
    fn line(&self, table: &Index, row: usize, cx: &Context<Editor>) -> Div {
        let mut line = bar().h(px(33.)).child(
            div()
                .w(px(self.gutter))
                .flex_shrink_0()
                .text_xs()
                .text_color(rgb(if self.selected.is_some_and(|(r, _)| r == row) {
                    OLIVE
                } else {
                    MUTED
                }))
                .child((self.rows.count + row + 1).to_string()),
        );
        let cells = table.cells(row, self.columns.clone()).unwrap_or_default();
        for (i, c) in self.columns.clone().enumerate() {
            let cell = cells.get(i);
            let active = self.selected == Some((row, c));
            let marked = cell.is_some_and(|cell| {
                let left = self.rows.skip + cell.range.start;
                let right = self.rows.skip + cell.range.end;
                let first = self.ranges.partition_point(|r| r.end <= left);
                self.ranges.get(first).is_some_and(|r| r.start < right)
            });
            let snapshot = table.clone();
            let missing = cell.is_none();
            line = line.child(
                div()
                    .id(("cell", row * 32 + i))
                    .w(px(self.cell_width))
                    .flex_shrink_0()
                    .px_1()
                    .h(px(25.))
                    .truncate()
                    .border_r_1()
                    .border_color(rgb(HAIR))
                    .cursor_pointer()
                    .when(missing, |d| d.bg(rgb(OAT)).text_color(rgb(MUTED)))
                    .when(marked, |d| d.bg(rgb(0xe6ebd6)))
                    .when(active, |d| {
                        d.bg(rgb(0xdce6bc)).border_1().border_color(rgb(OLIVE))
                    })
                    .when(!active, |d| d.hover(|s| s.bg(rgb(0xe6ebd6))))
                    .on_click(
                        cx.listener(move |s: &mut Editor, event: &ClickEvent, w, cx| {
                            if s.grid
                                .index
                                .as_ref()
                                .is_some_and(|now| Arc::ptr_eq(now, &snapshot))
                            {
                                s.pick_cell((row, c), event.click_count() >= 2, w, cx);
                            }
                        }),
                    )
                    .child(cell.map_or_else(|| "╱".to_owned(), |cell| display(&cell.value))),
            );
        }
        line
    }
}

impl Editor {
    pub(crate) fn table_visible(&self) -> bool {
        self.draft.is_none()
            && matches!(self.tab().mode, Mode::Csv | Mode::Tsv)
            && self.tab().table_layout != TableLayout::Source
    }

    pub(crate) fn table_only(&self) -> bool {
        self.table_visible() && self.tab().table_layout == TableLayout::Table
    }

    fn pick_cell(
        &mut self,
        (row, col): Address,
        edit: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(e) = self.ready_to_close(cx) {
            self.notice = e.to_string();
            cx.notify();
            return;
        }
        if self.grid.key.as_ref() != Some(&Key::of(self.tab())) {
            return;
        }
        let Some(table) = self.grid.index.clone() else {
            return;
        };
        if row >= table.len() || col >= table.width {
            return;
        }
        // The macro step already combines relative selection and editing.
        if self.macros.recording {
            self.dispatch(Command::Edit(Target::Cell(row, col)), w, cx);
            return;
        }
        let Ok(rows) = self.aligned_rows(self.input.read(cx).text()) else {
            return;
        };
        let range = table.cell_range(row, col);
        let end = table.row_end(row).unwrap();
        let span = range.clone().unwrap_or(end..end);
        let local = rows.skip + span.start..rows.skip + span.end;
        self.confirm = None;
        self.notice = if range.is_none() {
            "列がありません。適用すると区切りを追加します".into()
        } else {
            String::new()
        };
        self.grid.picked = range.is_none().then_some((local.start, (row, col)));
        self.grid.active = Some((row, col));
        self.grid_cursor = None;
        let abs = self.tab().visible().start + local.start;
        self.tab_mut().linked_empty = range.filter(|r| r.is_empty()).map(|_| {
            (
                self.doc().revision(),
                abs,
                self.tab().mode.delimiter(),
                (rows.physical + table.line(row).unwrap()) as u64,
                col + 1,
            )
        });
        self.input.update(cx, |s, cx| s.select_match(local, cx));
        self.remember_selection(cx);
        self.schedule(cx);
        if edit {
            self.dispatch(Command::Edit(Target::Cell(row, col)), w, cx);
        } else {
            self.grid.focus.focus(w, cx);
            cx.notify();
        }
    }

    pub(super) fn grid_key(
        &mut self,
        ev: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.grid.focus.is_focused(w)
            || ev.keystroke.modifiers.modified()
            || ev.prefer_character_input
        {
            return false;
        }
        let key = ev.keystroke.key.as_str();
        if key == "escape" {
            if self.table_only() {
                self.tab_mut().table_layout = TableLayout::Split;
                self.schedule(cx);
            }
            self.input.update(cx, |s, cx| s.focus(w, cx));
            cx.notify();
            w.prevent_default();
            cx.stop_propagation();
            return true;
        }
        let Some((row, col)) = self.grid.active else {
            return false;
        };
        let dest = match key {
            "up" => (row.saturating_sub(1), col),
            "down" => (row + 1, col),
            "left" => (row, col.saturating_sub(1)),
            "right" => (row, col + 1),
            "home" => (row, 0),
            "end" => (
                row,
                self.grid
                    .index
                    .as_ref()
                    .map_or(0, |t| t.width.saturating_sub(1)),
            ),
            "enter" | "f2" => (row, col),
            _ => return false,
        };
        w.prevent_default();
        cx.stop_propagation();
        self.pick_cell(dest, matches!(key, "enter" | "f2"), w, cx);
        true
    }

    fn grid_index(&mut self, rows: pages::Rows, cx: &mut Context<Self>) -> Option<Index> {
        let key = Key::of(self.tab());
        if self.grid.key.as_ref() != Some(&key) {
            self.grid.index = None;
            self.grid.task = None;
            self.grid.active = None;
            self.grid.picked = None;
            self.grid.key = Some(key.clone());
            self.grid_cursor = None;
            let text = self.tab().visible_text();
            let build = move || {
                Arc::new(
                    delimited::index_prefix(
                        &text[rows.skip..],
                        key.mode.delimiter(),
                        key.simple,
                        key.eof,
                    )
                    .into_owned(),
                )
            };
            if key.page.len() <= 2 * pages::BLOCK {
                self.grid.index = Some(build());
            } else {
                let work = cx.background_spawn(async move { build() });
                self.grid.task = Some(cx.spawn(async move |this, cx| {
                    let index = work.await;
                    let _ = this.update(cx, |s, cx| {
                        if s.grid.key.as_ref() == Some(&key) {
                            s.grid.index = Some(index);
                            cx.notify();
                        }
                    });
                }));
            }
        }
        self.grid.index.clone()
    }

    pub(super) fn table_pane(&mut self, width: f32, cx: &mut Context<Self>) -> Div {
        let simple = self.tab().simple;
        let header = self.tab().header(cx, &self.input);
        let mut pane = div()
            // Retain keyboard access to Esc and commands even before parsing
            // completes, or when the source cannot be aligned to records.
            .track_focus(&self.grid.focus)
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .border_l_1()
            .border_color(rgb(HAIR));
        let text = self.input.read(cx).text();
        let rows = match self.aligned_rows(text) {
            Ok(rows) => rows,
            Err(e) => return pane.child(div().p_3().child(e.to_string())),
        };
        let Some(table) = self.grid_index(rows, cx) else {
            return pane.child(div().p_3().child("表を解析中…"));
        };
        let state = self.input.read(cx).state();
        let selection = state.anchor.min(state.head);
        let mut active = primary(&table, self.input.read(cx).text(), state, rows.skip);
        if state.anchor == state.head {
            if let Some((rev, offset, d, line, c)) = self.tab().linked_empty
                && rev == self.doc().revision()
                && offset == selection + self.tab().visible().start
                && d == self.tab().mode.delimiter()
                && let Some(r) = (line as usize)
                    .checked_sub(rows.physical)
                    .and_then(|l| table.row_at_line(l))
            {
                active = Some((r, c - 1));
            }
            self.grid.picked = self.grid.picked.filter(|(at, _)| *at == selection);
            if let Some((_, cell)) = self.grid.picked {
                active = Some(cell);
            }
        } else {
            self.grid.picked = None;
        }
        self.grid.active = active;
        let gutter = if self.tab().file.is_streamed() {
            72.
        } else {
            44.
        };
        let count = (((width - gutter - 32.) / 112.) as usize).clamp(1, 32);
        let cursor = Some((state.head, state.anchor, count));
        let follow = self.grid_cursor != cursor;
        if follow && let Some((row, _)) = active {
            self.grid_scroll
                .scroll_to_item(row, ScrollStrategy::Nearest);
        }
        self.grid_cursor = cursor;
        let columns = self.grid.columns(table.width, count, follow);
        let mut ranges = self.input.read(cx).selected_ranges();
        ranges.retain(|r| !r.is_empty());
        ranges.sort_unstable_by_key(|r| r.start);
        let cell_width = ((width - gutter - 30.) / columns.len().max(1) as f32 - 4.).max(48.);
        let cell_width = if self.table_only() {
            cell_width
        } else {
            cell_width.min(152.)
        };
        let layout = Layout {
            cell_width,
            columns: columns.clone(),
            rows,
            gutter,
            selected: active,
            ranges,
        };
        // Keep the column headings and first row stationary when resizing,
        // changing delimiter interpretation or choosing a different header.
        let custom_header = header != usize::from(self.input.read(cx).settings().options.header);
        let mut tools = bar()
            .h(px(30.))
            .border_t_1()
            .px_2()
            .text_xs()
            .text_color(rgb(OLIVE))
            .when(simple, |d| d.child("単純区切り"))
            .when(custom_header, |d| {
                d.child(div().truncate().child(if header == 0 {
                    "見出しなし".into()
                } else {
                    format!("{header} 行目が見出し")
                }))
            });
        if table.width > count {
            tools = tools.child(div().flex_1().min_w_0());
            for next in [false, true] {
                if next {
                    tools = tools.child(div().truncate().child(format!(
                        "{}–{} / {}",
                        columns.start + 1,
                        columns.end,
                        table.width
                    )));
                }
                let enabled = if next {
                    columns.end < table.width
                } else {
                    columns.start > 0
                };
                tools = tools.child(
                    div()
                        .id(("cols", next as usize))
                        .flex_shrink_0()
                        .py_1()
                        .px_2()
                        .rounded_md()
                        .when(enabled, |d| {
                            d.cursor_pointer()
                                .hover(|d| d.bg(rgb(HAIR)))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    let first = &mut s.grid.first;
                                    *first = if next {
                                        *first + count
                                    } else {
                                        first.saturating_sub(count)
                                    };
                                    cx.notify();
                                }))
                        })
                        .when(!enabled, |d| d.opacity(0.35))
                        .child(if next { "▶" } else { "◀" }),
                );
            }
        }
        if let Some(issue) = &table.issue {
            pane = pane.child(div().px_2().py_1().text_color(rgb(BROWN)).child(format!(
                "原文 {} 行目の引用を確認するか、単純区切りに切り替えてください",
                rows.physical + issue.line
            )));
        }
        let mut headings = bar()
            .h(px(36.))
            .bg(rgb(OAT))
            .text_color(rgb(MUTED))
            .child(div().w(px(gutter)).flex_shrink_0().child("行"));
        let labels = header
            .checked_sub(rows.physical)
            .and_then(|l| table.row_at_line(l))
            .and_then(|row| table.cells(row, columns.clone()))
            .unwrap_or_default();
        for (i, c) in columns.enumerate() {
            let name = labels
                .get(i)
                .filter(|cell| !cell.value.is_empty())
                .map(|cell| display(&cell.value))
                .unwrap_or_else(|| label(c));
            headings = headings.child(
                div()
                    .w(px(cell_width))
                    .flex_shrink_0()
                    .px_1()
                    .truncate()
                    .when(active.is_some_and(|(_, col)| col == c), |d| {
                        d.text_color(rgb(OLIVE)).font_weight(FontWeight::SEMIBOLD)
                    })
                    .child(name),
            );
        }
        pane = pane.child(headings);
        let show_tools = simple || custom_header || table.width > count;
        let pending = table.pending.is_some();
        let list = uniform_list(
            "records",
            table.len(),
            cx.processor(move |_, range: Range<usize>, _, cx| {
                range.map(|row| layout.line(&table, row, cx)).collect()
            }),
        )
        .track_scroll(&self.grid_scroll)
        .flex_1()
        .min_h_0();
        pane.child(list)
            .when(show_tools, |d| d.child(tools))
            .when(pending, |d| {
                d.child(
                    div()
                        .px_2()
                        .text_color(rgb(MUTED))
                        .child("未確定の行は原文で確認できます"),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{ViewState, delimited, display, label, primary};

    #[test]
    fn selected_edge_and_separator_point_to_different_cells() {
        let text = "先\nあ,星,𠮷\r\n\"未閉じ";
        let skip = "先\n".len();
        let table = delimited::index(&text[skip..], ',', false);
        let at = |a, b| primary(&table, text, ViewState::select(a + skip, b + skip), skip);
        assert_eq!(at(0, 3), Some((0, 0)));
        assert_eq!(at(3, 3), Some((0, 1)));
        assert_eq!(at(7, 4), Some((0, 1)));
        assert_eq!(at(8, 12), Some((0, 2)));
        assert_eq!(at(14, 15), None);
        assert_eq!(at(15, 14), None);
        assert_eq!(at(12, 14), Some((0, 2)));
    }

    #[test]
    fn column_titles_and_previews_are_bounded() {
        assert_eq!(
            [0, 25, 26, 51, 52, 701, 702].map(label),
            ["A", "Z", "AA", "AZ", "BA", "ZZ", "AAA"]
        );
        assert_eq!(display("a\r\nb\tc"), "a↵b⇥c");
        assert_eq!(display(&"麦".repeat(200)), format!("{}…", "麦".repeat(170)));
    }
}
