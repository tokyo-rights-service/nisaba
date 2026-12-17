//! A view of the current source window. Row and column numbers never identify
//! an edit on their own: they belong to a revision, page and dialect.
use super::*;

type Index = Arc<delimited::RowIndex<'static>>;
type Address = (usize, usize);
const ROW_HEIGHT: f32 = 33.;

// The source can start in the middle of a quoted field. Count records, not
// physical lines, when translating the scroll offset to the extended page.
struct GridPage {
    edits: nisaba::document::StreamAnchor,
    rows: pages::Rows,
    caret: (usize, usize),
    edge_move: Option<(Address, AnyWindowHandle)>,
}

fn visible_records(offset: Pixels, height: Pixels, count: usize) -> Range<usize> {
    let row = px(ROW_HEIGHT);
    let top = (-offset).clamp(px(0.), (row * count - height).max(px(0.)));
    (top / row).floor() as usize..(((top + height) / row).ceil() as usize).min(count)
}

fn record_window(
    table: &delimited::RowIndex<'_>,
    bytes: Range<usize>,
    mut visible: Range<usize>,
    target: Option<usize>,
    forward: bool,
) -> Option<Range<usize>> {
    let near = if forward {
        target.map_or(visible.end, |row| row + 1) + 8 >= table.len() && table.issue.is_none()
    } else {
        target.unwrap_or(visible.start) <= 8
    };
    if !near {
        return None;
    }
    if let Some(row) = target.filter(|&r| r < table.len() && !visible.contains(&r)) {
        // A keyboard move can bring a previously off-screen cell into view.
        visible = row..row + 1;
    }
    // A handful of very large records can fill the entire byte budget while
    // still fitting on screen. Allow the farthest record to be evicted.
    if bytes.len() > pages::BLOCK && visible == (0..table.len()) && visible.len() > 1 {
        if forward {
            visible.start += 1;
        } else {
            visible.end -= 1;
        }
    }
    let start = |row| table.cell_range(row, 0).map(|r| bytes.start + r.start);
    let first = start(visible.start).unwrap_or(bytes.start);
    let last = start(visible.end)
        .or_else(|| table.pending.as_ref().map(|r| bytes.start + r.start))
        .unwrap_or(bytes.end);
    Some(first..last)
}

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
    page: Option<GridPage>,
    index: Option<Index>,
    task: Option<Task<()>>,
    first: usize,
    thumb_down: Option<(Pixels, usize)>,
    pub(crate) active: Option<Address>,
    // Several missing cells can have the same insertion point.
    picked: Option<(usize, Address)>,
}

impl Grid {
    pub(crate) fn new(cx: &mut Context<Editor>) -> Self {
        Self {
            focus: cx.focus_handle(),
            key: None,
            page: None,
            index: None,
            task: None,
            first: 0,
            thumb_down: None,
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
}

/// Headings, virtual rows, page buttons and the thumb use one column range.
/// Scrolling changes its origin, never the selection in the source.
#[derive(Clone, Copy)]
struct Columns {
    first: usize,
    visible: usize,
    last_start: usize,
}

impl Columns {
    fn new(total: usize, count: usize, mut first: usize, reveal: Option<usize>) -> Self {
        let visible = count.max(1).min(total);
        let last_start = total - visible;
        if let Some(col) = reveal.filter(|&c| c < total) {
            first = first.clamp((col + 1).saturating_sub(visible), col);
        }
        Self {
            first: first.min(last_start),
            visible,
            last_start,
        }
    }

    fn range(self) -> Range<usize> {
        self.first..self.first + self.visible
    }

    fn page(self, next: bool) -> usize {
        if next {
            (self.first + self.visible).min(self.last_start)
        } else {
            self.first.saturating_sub(self.visible)
        }
    }

    fn thumb_fraction(self, track: f32) -> f32 {
        // Keep the thumb usable even on a sheet with thousands of columns.
        let minimum = (24. / track.max(1.)).min(0.5);
        (self.visible as f32 / (self.visible + self.last_start) as f32).max(minimum)
    }

    fn drag(self, start: usize, delta: f32, travel: f32) -> usize {
        if travel <= 0. || !travel.is_finite() {
            return self.first;
        }
        let shift = f64::from(delta) / f64::from(travel) * self.last_start as f64;
        ((start as f64 + shift).round() as usize).min(self.last_start)
    }
}

struct ThumbDrag(EntityId);

fn column_scrollbar(cols: Columns, width: f32, cx: &Context<Editor>) -> Div {
    // The pane has a one-pixel border and the track has eight pixels of
    // padding on each side. Dragging below uses the actual rendered bounds.
    let thumb = cols.thumb_fraction(width - 17.);
    let left = (1. - thumb) * cols.first as f32 / cols.last_start as f32;
    let page = |next| {
        div()
            .id(("column-page", next as usize))
            .h_full()
            .cursor_pointer()
            .on_click(cx.listener(move |s, _, _, cx| {
                s.grid.first = cols.page(next);
                cx.notify();
            }))
    };
    let handle = div()
        .id("column-thumb")
        .w(relative(thumb))
        .h_full()
        .rounded_md()
        .bg(rgb(0xadb18c))
        .hover(|d| d.bg(rgb(OLIVE)))
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|s, ev: &MouseDownEvent, _, _| {
                s.grid.thumb_down = Some((ev.position.x, s.grid.first));
            }),
        )
        .on_drag(ThumbDrag(cx.entity_id()), |_, _, _, cx| cx.new(|_| Empty));
    let track = div()
        .flex()
        .w_full()
        .h(px(10.))
        .rounded_md()
        .bg(rgb(HAIR))
        .on_drag_move(cx.listener(move |s, ev: &DragMoveEvent<ThumbDrag>, _, cx| {
            if ev.drag(cx).0 != cx.entity_id() {
                return;
            }
            let Some((x, first)) = s.grid.thumb_down else {
                return;
            };
            let delta = f32::from(ev.event.position.x - x);
            let travel = f32::from(ev.bounds.size.width) * (1. - thumb);
            let next = cols.drag(first, delta, travel);
            if next != s.grid.first {
                s.grid.first = next;
                cx.notify();
            }
        }))
        .child(page(false).w(relative(left)))
        .child(handle)
        .child(page(true).flex_1());
    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .px_2()
        .h(px(16.))
        .child(track)
}

fn label(mut col: usize) -> String {
    let number = col + 1;
    let mut name = String::new();
    loop {
        name.insert(0, (b'A' + (col % 26) as u8) as char);
        if col < 26 {
            return format!("{number}({name})");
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
        let mut line = bar().h(px(ROW_HEIGHT)).child(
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
            tr!(
                "列がありません。適用すると区切りを追加します",
                "Missing column. Applying adds the delimiter.",
                "缺少此列。应用时会添加分隔符。",
                "없는 열입니다. 적용하면 구분 기호가 추가됩니다."
            )
            .into()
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
        // An explicit jump can land directly on the first or last
        // complete record, before the adjacent records have been indexed.
        if let Some(page) = self.grid.page.as_mut() {
            let next = match key {
                "up" if row == 0 => page.rows.count.checked_sub(1),
                "down" if self.grid.index.as_ref().is_some_and(|t| dest.0 == t.len()) => {
                    Some(page.rows.count + dest.0)
                }
                _ => None,
            };
            page.edge_move = next.map(|r| ((r, col), w.window_handle()));
        }
        self.pick_cell(dest, matches!(key, "enter" | "f2"), w, cx);
        if matches!(key, "up" | "down") {
            self.request_more_records(Some(dest.0), key == "down", w, cx);
        }
        true
    }

    // Only user input requests another block. The list is also measured
    // during layout, restore and search, sometimes with its last row visible.
    fn request_more_records(
        &self,
        target: Option<usize>,
        forward: bool,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(page), Some(table)) = (&self.grid.page, &self.grid.index) else {
            return;
        };
        if self.grid.key.as_ref() != Some(&Key::of(self.tab()))
            || (forward && self.tab().at_eof())
            || (!forward && self.tab().page.start == 0)
            || self.draft.is_some()
        {
            return;
        }
        let handle = &self.grid_scroll.0.borrow().base_handle;
        let visible = visible_records(handle.offset().y, handle.bounds().size.height, table.len());
        let bytes = page.rows.skip..self.tab().page.len();
        if let Some(range) = record_window(table, bytes, visible, target, forward) {
            let grid_focused = self.grid.focus.is_focused(w);
            self.input.update(cx, |input, cx| {
                input.request_grid_page(range, forward, grid_focused, cx)
            });
        }
    }

    fn grid_index(&mut self, rows: pages::Rows, cx: &mut Context<Self>) -> Option<Index> {
        let key = Key::of(self.tab());
        if self.grid.key.as_ref() != Some(&key) {
            // Appending source bytes also changes the revision. Preserve a
            // manual scroll on the same page while its column extent grows.
            let same_stream_page = self.tab().file.is_streamed()
                && self.grid.key.as_ref().is_some_and(|old| {
                    !old.eof
                        && self.doc().same_document(old.revision)
                        && old.page.start == key.page.start
                        && old.mode == key.mode
                        && old.simple == key.simple
                });
            if !same_stream_page {
                self.grid_cursor = None;
                self.grid.thumb_down = None;
            }
            let picked = self.grid.picked.take();
            if let (Some(old), Some(page)) = (&self.grid.key, &self.grid.page)
                && old.mode == key.mode
                && old.simple == key.simple
                && ((old.page.contains(&key.page.start) && key.page.end > old.page.end)
                    || (key.page.contains(&old.page.start) && key.page.start < old.page.start))
                && self.doc().same_edits(&page.edits)
            {
                if let Some(((record, col), window)) = page.edge_move
                    && let Some(row) = record.checked_sub(rows.count)
                {
                    let view = cx.weak_entity();
                    let expected = key.clone();
                    cx.defer(move |cx| {
                        let _ = window.update(cx, |_, w, cx| {
                            let _ = view.update(cx, |s, cx| {
                                if s.grid.focus.is_focused(w)
                                    && s.grid.key.as_ref() == Some(&expected)
                                {
                                    s.pick_cell((row, col), false, w, cx);
                                }
                            });
                        });
                    });
                }
                let removed = rows.count as isize - page.rows.count as isize;
                let handle = &self.grid_scroll.0.borrow().base_handle;
                let mut offset = handle.offset();
                offset.y = (offset.y + px(ROW_HEIGHT * removed as f32)).min(px(0.));
                handle.set_offset(offset);
                // A wheel gesture must not scroll back to an idle selection.
                // A keyboard move, however, still needs the newly active row.
                let state = self.input.read(cx).state();
                let at = key.page.start;
                if page.caret == (at + state.head, at + state.anchor) {
                    self.grid_cursor = Some((state.head, state.anchor, 0));
                }
                self.grid.picked = picked.and_then(|(pos, (row, col))| {
                    let absolute = old.page.start + pos;
                    key.page.contains(&absolute).then_some((
                        absolute.checked_sub(at)?,
                        (row.checked_add_signed(-removed)?, col),
                    ))
                });
            }
            self.grid.index = None;
            self.grid.task = None;
            self.grid.active = None;
            self.grid.page = self.tab().file.is_streamed().then(|| GridPage {
                edits: self.doc().stream_anchor(),
                rows,
                caret: (0, 0),
                edge_move: None,
            });
            self.grid.key = Some(key.clone());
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
            return pane.child(div().p_3().child(tr!(
                "表を解析中…",
                "Reading table…",
                "正在解析表格…",
                "표 분석 중…"
            )));
        };
        let state = self.input.read(cx).state();
        if let Some(page) = &mut self.grid.page {
            let start = self.tabs[self.active].page.start;
            page.caret = (start + state.head, start + state.anchor);
        }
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
        let follow = self
            .grid_cursor
            .is_none_or(|(head, anchor, _)| (head, anchor) != (state.head, state.anchor));
        if follow && let Some((row, _)) = active {
            self.grid_scroll
                .scroll_to_item(row, ScrollStrategy::Nearest);
        }
        let reveal = active.and_then(|(_, col)| {
            // Keep the active cell visible on shrink unless a manual scroll
            // has already moved it out of view.
            let was_visible = self.grid_cursor.is_some_and(|(_, _, old_count)| {
                (self.grid.first..self.grid.first + old_count).contains(&col)
            });
            (follow || was_visible).then_some(col)
        });
        self.grid_cursor = Some((state.head, state.anchor, count));
        let cols = Columns::new(table.width, count, self.grid.first, reveal);
        self.grid.first = cols.first;
        let columns = cols.range();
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
            .when(simple, |d| {
                d.child(tr!(
                    "単純区切り",
                    "Simple delimiters",
                    "简单分隔",
                    "단순 구분"
                ))
            })
            .when(custom_header, |d| {
                d.child(div().flex_shrink_0().child(if header == 0 {
                    tr!("見出しなし", "No header", "无表头", "머리글 없음").into()
                } else {
                    trf!(
                        "{header} 行目が見出し",
                        "Header row {header}",
                        "第 {header} 行为表头",
                        "머리글 {header}행"
                    )
                }))
            });
        if cols.last_start > 0 {
            tools = tools.child(div().flex_1().min_w_0());
            for next in [false, true] {
                if next {
                    tools = tools.child(div().flex_shrink_0().child(format!(
                        "{}–{} / {}",
                        columns.start + 1,
                        columns.end,
                        table.width
                    )));
                }
                let enabled = cols.page(next) != cols.first;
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
                                    s.grid.first = cols.page(next);
                                    cx.notify();
                                }))
                        })
                        .when(!enabled, |d| d.opacity(0.35))
                        .child(if next { "▶" } else { "◀" }),
                );
            }
        }
        if let Some(issue) = &table.issue {
            pane = pane.child(div().px_2().py_1().text_color(rgb(BROWN)).child(trf!(
                "原文 {} 行目の引用を確認するか、単純区切りに切り替えてください",
                "Check quotes on source line {} or use simple delimiters.",
                "请检查源文本第 {} 行的引号，或切换到简单分隔。",
                "원문 {}행의 따옴표를 확인하거나 단순 구분으로 전환하세요.",
                rows.physical + issue.line
            )));
        }
        let mut headings = bar().h(px(36.)).bg(rgb(OAT)).text_color(rgb(MUTED)).child(
            div()
                .w(px(gutter))
                .flex_shrink_0()
                .child(tr!("行", "Row", "行", "행")),
        );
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
        let show_tools = simple || custom_header || cols.last_start > 0;
        let pending = table.pending.is_some();
        let mut list = uniform_list(
            "records",
            table.len(),
            cx.processor(move |_, range: Range<usize>, _, cx| {
                range.map(|row| layout.line(&table, row, cx)).collect()
            }),
        )
        .track_scroll(&self.grid_scroll)
        .size_full();
        let mut changed: Option<scrollbar::OnChange> = None;
        if self.grid.page.is_some() {
            list = list.on_scroll(cx.listener(|s, event: &ScrollEvent, w, cx| {
                let delta = event.delta.pixel_delta(w.line_height()).y;
                if delta != px(0.) {
                    s.request_more_records(None, delta < px(0.), w, cx);
                }
            }));
            let before = self.grid_scroll.0.borrow().base_handle.offset().y;
            let listener = cx.listener(move |s, _: &(), w, cx| {
                let after = s.grid_scroll.0.borrow().base_handle.offset().y;
                if after != before {
                    s.request_more_records(None, after < before, w, cx);
                }
            });
            changed = Some(std::rc::Rc::new(move |w, cx| listener(&(), w, cx)));
        }
        // Rows and headings have a matching right inset. The track stays in
        // that inset and ends before the tools and the column scrollbar.
        pane.child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(list)
                .child(scrollbar::list_track("records", &self.grid_scroll, changed)),
        )
        .when(show_tools, |d| {
            d.child(scrollbar::strip("grid-tools", tools, 30.))
        })
        .when(pending, |d| {
            d.child(div().px_2().text_color(rgb(MUTED)).child(tr!(
                "未確定の行は原文で確認できます",
                "See the source for incomplete rows.",
                "可在源文本中查看不完整的行。",
                "미완성 행은 원문에서 확인하세요."
            )))
        })
        .when(cols.last_start > 0, |d| {
            d.child(column_scrollbar(cols, width, cx))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Columns, ViewState, delimited, display, label, pages, primary, px, record_window,
        visible_records,
    };

    #[test]
    fn paging_preserves_partial_rows_and_uses_confirmed_records() {
        assert_eq!(visible_records(px(-33.5), px(99.), 40), 1..5);
        assert_eq!(visible_records(px(-2000.), px(99.), 40), 37..40);
        let row = "\"a\nb\",c\r\n";
        let text = row.repeat(40) + "\"pending";
        let table = delimited::index_prefix(&text, ',', false, false);
        let bytes = 7..7 + text.len();
        let at = |i| 7 + i * row.len();
        let window =
            |visible, target, next| record_window(&table, bytes.clone(), visible, target, next);
        assert_eq!(window(9..31, None, true), None);
        assert_eq!(window(9..31, None, false), None);
        assert_eq!(window(8..30, None, false), Some(at(8)..at(30)));
        assert_eq!(window(10..32, None, true), Some(at(10)..at(32)));
        assert_eq!(window(20..40, None, true), Some(at(20)..at(40)));
        assert_eq!(window(9..31, Some(31), true), Some(at(31)..at(32)));
        assert_eq!(window(9..31, Some(8), false), Some(at(8)..at(9)));
    }

    #[test]
    fn a_full_byte_window_with_few_records_can_move_both_ways() {
        let row = "x".repeat(pages::BLOCK - 2) + "\t\n";
        let text = row.repeat(2);
        let table = delimited::index_prefix(&text, '\t', false, false);
        let window = |next| record_window(&table, 0..text.len(), 0..2, None, next);
        assert_eq!(window(true), Some(row.len()..text.len()));
        assert_eq!(window(false), Some(0..row.len()));
    }

    #[test]
    fn thumb_uses_its_travel_and_preserves_the_grab_point() {
        let cols = Columns::new(20, 4, 4, None);
        let thumb = cols.thumb_fraction(500.);
        assert_eq!(thumb, 0.2);
        let travel = (1. - thumb) * 500.;
        assert_eq!(cols.drag(4, 0., travel), 4);
        assert_eq!(cols.drag(4, 25., travel), 5);
        assert_eq!(cols.drag(4, -300., travel), 0);
        assert_eq!(cols.drag(4, 300., travel), 16);
        assert_eq!(cols.drag(4, 600., travel), 16);
        assert_eq!(cols.drag(4, 20., 0.), 4);
        let wide = Columns::new(8000, 4, 0, None);
        assert_eq!(wide.thumb_fraction(500.) * 500., 24.);
        assert_eq!(wide.drag(0, 476., 476.), 7996);
    }

    #[test]
    fn column_paging_selection_and_resizing_share_the_same_limits() {
        let cols = Columns::new(11, 4, 0, None);
        assert_eq!(cols.page(false), 0);
        let next = Columns::new(11, 4, cols.page(true), None);
        assert_eq!(next.range(), 4..8);
        assert_eq!(next.page(true), 7);
        assert_eq!(Columns::new(11, 2, next.first, None).range(), 4..6);
        assert_eq!(Columns::new(11, 2, next.first, Some(7)).range(), 6..8);
        assert_eq!(Columns::new(11, 4, 7, Some(0)).range(), 0..4);
        let fit = Columns::new(11, 12, 7, None);
        assert_eq!(fit.range(), 0..11);
        assert_eq!(fit.last_start, 0);
        assert_eq!(Columns::new(0, 4, 7, None).range(), 0..0);
    }

    #[test]
    fn scrollbar_only_reaches_columns_in_confirmed_records() {
        for delimiter in [',', '\t'] {
            let source = "a,b,c\nx\n0,1,2,3,4,5".replace(',', &delimiter.to_string());
            let partial = delimited::index_prefix(&source, delimiter, false, false);
            assert!(partial.pending.is_some());
            let old = Columns::new(partial.width, 2, 5, None);
            assert_eq!(old.range(), 1..3);
            let full = delimited::index_prefix(&source, delimiter, false, true);
            let grown = Columns::new(full.width, 2, old.first, None);
            assert_eq!(grown.range(), old.range());
            assert!(grown.thumb_fraction(400.) < old.thumb_fraction(400.));
            let end = Columns::new(full.width, 2, grown.first, Some(5));
            assert_eq!(end.range(), 4..6);
            assert!(full.cells(1, end.range()).unwrap().is_empty());
            assert_eq!(full.cells(2, end.range()).unwrap()[1].value, "5");
        }
    }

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
    fn column_titles_pair_one_based_numbers_with_letters() {
        assert_eq!(
            [0, 1, 2, 25, 26, 51, 52, 701, 702].map(label),
            [
                "1(A)", "2(B)", "3(C)", "26(Z)", "27(AA)", "52(AZ)", "53(BA)", "702(ZZ)",
                "703(AAA)"
            ]
        );
    }

    #[test]
    fn cell_previews_are_bounded() {
        assert_eq!(display("a\r\nb\tc"), "a↵b⇥c");
        assert_eq!(display(&"麦".repeat(200)), format!("{}…", "麦".repeat(170)));
    }
}
