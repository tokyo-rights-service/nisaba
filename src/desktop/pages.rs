//! Bounded UTF-8 windows onto a persistent document. Input uses local byte
//! positions, tabs and undo keep absolute positions. Appending data never
//! replaces the string being edited (including the IME's marked range).
use super::{Mode, Tab, ViewState, delimited};
use nisaba::buffer::Buffer;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub use crate::rows::BLOCK;
#[derive(Clone, Copy)]
pub enum Move {
    First,
    Back,
    Forward,
    Last,
}

pub fn moves() -> [(&'static str, Move); 2] {
    [
        (tr!("先頭", "First", "首页", "처음"), Move::First),
        (tr!("末尾", "Last", "末页", "마지막"), Move::Last),
    ]
}
fn edge(b: &Buffer, at: usize, forward: bool) -> usize {
    if at == 0 || at >= b.len() {
        return at.min(b.len());
    }
    let mut l = at.saturating_sub(512);
    let mut r = (at + 512).min(b.len());
    while !b.is_char_boundary(l) {
        l -= 1
    }
    while !b.is_char_boundary(r) {
        r += 1
    }
    let text = b.slice(l..r).expect("aligned window").text();
    let mut previous = l;
    for (offset, _) in text.grapheme_indices(true) {
        let next = l + offset;
        if next == at {
            return at;
        }
        if next > at {
            return if forward { next } else { previous };
        }
        previous = next;
    }
    if forward { r } else { previous }
}

fn forward(b: &Buffer, start: usize) -> Range<usize> {
    let end = edge(b, start + BLOCK, false);
    // Prefer starting the following block on a new physical line.
    if end < b.len() && end > start + 4096 {
        let from = edge(b, end - 4096, false);
        let last = b.slice(from..end).unwrap().text();
        if let Some(at) = last.rfind(['\r', '\n']) {
            return start..from + at + 1;
        }
    }
    start..end
}

/// Extend in the requested direction, keeping the visible span and at
/// most two blocks. Prefer physical line boundaries for both ends.
pub fn extend_page(
    b: &Buffer,
    page: &Range<usize>,
    keep: Range<usize>,
    next: bool,
) -> Option<Range<usize>> {
    if keep.end > page.len() || keep.start > keep.end || page.end > b.len() {
        return None;
    }
    let mut range = page.clone();
    if next {
        if page.end == b.len() {
            return None;
        }
        range.end = forward(b, page.end).end;
        if range.len() > 2 * BLOCK {
            let retained = backward(b, page.end).start;
            range.start = retained.min(page.start + keep.start).max(page.start);
            if range.len() > 2 * BLOCK {
                range.end = edge(b, range.start + 2 * BLOCK, false);
            }
        }
        (range.end > page.end).then_some(range)
    } else {
        if page.start == 0 {
            return None;
        }
        range.start = backward(b, page.start).start;
        if range.len() > 2 * BLOCK {
            let retained = forward(b, page.start).end;
            range.end = retained.max(page.start + keep.end).min(page.end);
            if range.len() > 2 * BLOCK {
                range.start = edge(b, range.end - 2 * BLOCK, true);
            }
        }
        (range.start < page.start).then_some(range)
    }
}

fn backward(b: &Buffer, end: usize) -> Range<usize> {
    let start = edge(b, end.saturating_sub(BLOCK), true);
    if start > 0 && end > start + 4096 {
        let to = edge(b, start + 4096, true);
        let first = b.slice(start..to).unwrap().text();
        if let Some(at) = first.find(['\r', '\n']) {
            return edge(b, start + at + 1, true)..end;
        }
    }
    start..end
}

pub fn prepare_page(b: &Buffer, page: &mut Range<usize>, selection: &mut ViewState) -> ViewState {
    let at = selection.head.min(b.len());
    if page.start >= page.end
        || page.end > b.len()
        || page.len() > 2 * BLOCK
        || at < page.start
        || at > page.end
        || !b.is_char_boundary(page.start)
        || !b.is_char_boundary(page.end)
    {
        *page = if at <= BLOCK / 2 {
            forward(b, 0)
        } else if at + BLOCK / 2 >= b.len() {
            backward(b, b.len())
        } else {
            forward(b, edge(b, at - BLOCK / 2, false))
        };
        selection.scroll = None;
    }
    let mut local = *selection;
    if local.anchor < page.start || local.anchor > page.end {
        local.anchor = at;
        selection.anchor = at;
    }
    local.anchor -= page.start;
    local.head = at - page.start;
    local
}
pub fn navigate_page(
    b: &Buffer,
    page: &mut Range<usize>,
    selection: &mut ViewState,
    m: Move,
) -> bool {
    let (range, to_end) = match m {
        Move::First => (forward(b, 0), false),
        Move::Back if page.start > 0 => (backward(b, edge(b, page.start, true)), true),
        Move::Forward if page.end < b.len() => (forward(b, edge(b, page.end, false)), false),
        Move::Last => (backward(b, b.len()), true),
        _ => return false,
    };
    let at = if to_end { range.end } else { range.start };
    *page = range;
    *selection = ViewState::select(at, at);
    true
}
impl Tab {
    pub fn visible(&self) -> Range<usize> {
        if self.file.is_streamed() {
            self.page.clone()
        } else {
            0..self.file.document().buffer().len()
        }
    }
    pub fn visible_text(&self) -> String {
        self.file
            .document()
            .buffer()
            .slice(self.visible())
            .expect("valid editor page")
            .text()
    }
    pub fn at_eof(&self) -> bool {
        self.file.document().complete() && self.visible().end == self.file.document().buffer().len()
    }
    pub fn absolute(&self, mut local: ViewState) -> ViewState {
        let start = self.visible().start;
        local.head += start;
        local.anchor += start;
        local
    }
    pub fn prepare(&mut self) -> ViewState {
        if !self.file.is_streamed() {
            return self.selection;
        }
        prepare_page(
            self.file.document().buffer(),
            &mut self.page,
            &mut self.selection,
        )
    }
    pub fn navigate(&mut self, m: Move) -> bool {
        if !self.file.is_streamed() {
            return false;
        }
        navigate_page(
            self.file.document().buffer(),
            &mut self.page,
            &mut self.selection,
            m,
        )
    }
    pub fn table<'a>(&self, text: &'a str) -> delimited::RowIndex<'a> {
        delimited::index_prefix(text, self.mode.delimiter(), self.simple, self.at_eof())
    }
    pub fn cell_patch(
        &self,
        source: &str,
        rows: Rows,
        row: usize,
        col: usize,
        text: &str,
    ) -> anyhow::Result<(Range<usize>, String)> {
        anyhow::ensure!(
            rows.simple == self.simple,
            tr!(
                "区切りの設定が変わりました",
                "Delimiter settings changed",
                "分隔符设置已更改",
                "구분 기호 설정이 변경되었습니다"
            )
        );
        let (span, mut value) = self
            .table(&source[rows.skip..])
            .replacement(row, col, text)?;
        let base = self.visible().start + rows.skip;
        let absolute = base + span.start..base + span.end;
        // RowIndex cannot see the previous block's line ending. An empty
        // cell between CR and LF must not merge two logical rows.
        let b = self.file.document().buffer();
        if !absolute.is_empty()
            && value.is_empty()
            && absolute.start > 0
            && b.byte(absolute.start - 1) == Some(b'\r')
            && b.byte(absolute.end) == Some(b'\n')
        {
            anyhow::ensure!(
                !self.simple,
                tr!(
                    "単純区切りのままでは行と列を保てません",
                    "Simple delimiters cannot preserve these rows and columns",
                    "简单分隔无法保留现有行和列",
                    "단순 구분으로 행과 열을 유지할 수 없습니다"
                )
            );
            value = "\"\"".into();
        }
        Ok((absolute, value))
    }
    pub fn paged_table(&self) -> bool {
        self.file.is_streamed() && matches!(self.mode, Mode::Csv | Mode::Tsv)
    }
}

#[cfg(test)]
pub use crate::rows::CellPosition;
pub use crate::rows::{Location, RowCache, Rows};

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    #[test]
    fn clearing_first_cell_does_not_join_line_endings_across_pages() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("boundary.tsv");
        std::fs::write(&path, format!("{}\rX\nend", "a".repeat(BLOCK - 2)))?;
        let (mut file, mut reader) = nisaba::storage::FileSession::start_stream(&path)?;
        file.append(reader.next_chunk()?)?;
        let mut tab = Tab::blank();
        tab.mode = Mode::Tsv;
        tab.file = file;
        tab.page = BLOCK - 1..tab.file.document().buffer().len();
        let prefix = tab.file.document().buffer().slice(0..tab.page.start)?;
        let rows = Rows::prefix(&prefix, b'\t');
        let text = tab.visible_text();
        let aligned = rows.aligned(&text, b'\t', true)?;
        assert_eq!(
            tab.cell_patch(&text, aligned, 0, 0, "")?,
            (BLOCK - 1..BLOCK, "\"\"".into())
        );
        assert_eq!(rows.aligned("\nend", b'\t', true)?.skip, 1);
        tab.simple = true;
        assert!(tab.cell_patch(&text, aligned, 0, 0, "新").is_err());
        let simple = Rows::new(true).scan(0, &prefix, b'\t').0;
        let aligned = simple.aligned(&text, b'\t', true)?;
        assert!(tab.cell_patch(&text, aligned, 0, 0, "").is_err());
        assert_eq!(
            tab.cell_patch(&text, aligned, 0, 0, "\"新\"")?,
            (BLOCK - 1..BLOCK, "\"新\"".into())
        );
        Ok(())
    }

    #[test]
    fn changing_quote_rules_realigns_the_page_at_a_split_crlf() {
        let prefix = Buffer::from(Arc::from("code,title,note\r\n00123,\"秋, \"\"風\"\"\r"));
        let page = "\n続き\",\n00124,星,末尾\r\n\"未閉じ";
        let mut cache = RowCache::default();
        for simple in [false, true, false] {
            let (from, state) = cache.nearest(prefix.len(), b',', simple);
            assert_eq!(from, 0);
            let (_, points) = state.scan(from, &prefix, b',');
            cache.extend(points);
            let (from, state) = cache.nearest(prefix.len(), b',', simple);
            assert_eq!(from, prefix.len());
            let rows = state.aligned(page, b',', true).unwrap();
            let rest = &page[rows.skip..];
            let index = delimited::index(rest, ',', simple);
            assert_eq!(rows.count, 2);
            if simple {
                assert_eq!(rows.physical, 2);
                assert_eq!(rest, &page[1..]);
                assert_eq!(index.len(), 3);
                assert!(index.issue.is_none());
            } else {
                assert_eq!(rows.physical, 3);
                assert!(rest.starts_with("00124"));
                assert_eq!(index.len(), 1);
                assert_eq!(rows.physical + index.issue.unwrap().line, 5);
            }
        }
    }

    #[test]
    fn only_complete_records_are_editable_while_streaming() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("partial.tsv");
        let suffix = format!("00124\t\"{}\r\n続き\"\t", "a".repeat(BLOCK));
        let source = format!("00123\t\"麦の歌\"\t\t12500\t\r\n{suffix}");
        std::fs::write(&path, &source)?;
        let (file, mut reader) = nisaba::storage::FileSession::start_stream(&path)?;
        let mut tab = Tab::opened(file, Mode::Tsv);
        tab.prepare();
        let page = tab.visible_text();
        for simple in [true, false] {
            tab.simple = simple;
            let table = tab.table(&page);
            assert_eq!(table.len(), 1);
            assert!(table.pending.is_some() && table.issue.is_none());
            assert!(
                tab.cell_patch(&page, Rows::new(simple), 1, 1, "変更")
                    .is_err()
            );
        }
        let (span, value) = tab.cell_patch(&page, Rows::default(), 0, 1, "黄金の麦")?;
        tab.file.document_mut().replace(span, &value)?;
        assert!(tab.file.save().is_err());
        assert_eq!(std::fs::read_to_string(&path)?, source);
        tab.file.append(reader.next_chunk()?)?;
        assert!(tab.file.document_mut().undo());
        assert_eq!(tab.file.document().text(), source);
        assert!(tab.file.document_mut().redo());
        tab.file.save()?;
        assert_eq!(
            std::fs::read_to_string(&path)?,
            format!("00123\t\"黄金の麦\"\t\t12500\t\r\n{suffix}")
        );
        Ok(())
    }
    #[test]
    fn cached_prefix_restarts_inside_quotes_and_invalidates_on_change() {
        let mut cache = RowCache::default();
        let (at, start) = cache.nearest(0, b',', false);
        let first = Buffer::from(Arc::from("1,a\r\n2,\"first\n"));
        let (_, points) = start.scan(at, &first, b',');
        cache.extend(points);
        let (at, state) = cache.nearest(100, b',', false);
        assert_eq!(at, first.len());
        let second = Buffer::from(Arc::from("last\"\r"));
        let (state, points) = state.scan(at, &second, b',');
        cache.extend(points);
        assert_eq!(state.count, 2);
        assert_eq!(state.aligned("\n3,x", b',', true).unwrap().skip, 1);
        cache.invalidate(first.len());
        assert_eq!(cache.nearest(100, b',', false).0, first.len());
        assert_eq!(cache.nearest(100, b'\t', false).0, 0);
    }

    #[test]
    fn sliding_window_is_bounded_and_never_loses_the_visible_text() {
        for unit in ["🍞あe\u{301}\r\n", "界", "a,b,\"x\ny\"\r\n"] {
            let text = unit.repeat(7 * BLOCK / unit.len());
            let b = Buffer::from(Arc::from(text.as_str()));
            let mut page = forward(&b, 0);
            for next in [true, false] {
                let mut steps = 0;
                loop {
                    let n = page.len();
                    let keep = if next {
                        text.floor_char_boundary(page.end.saturating_sub(4096))
                            .max(page.start)
                            - page.start..n
                    } else {
                        0..text.floor_char_boundary((page.start + 4096).min(page.end)) - page.start
                    };
                    let Some(new) = extend_page(&b, &page, keep.clone(), next) else {
                        break;
                    };
                    assert!(new.len() <= 2 * BLOCK);
                    assert!(
                        new.start <= page.start + keep.start && new.end >= page.start + keep.end
                    );
                    assert!(if next {
                        new.end > page.end
                    } else {
                        new.start < page.start
                    });
                    assert!(!text[new.clone()].starts_with(['\n', '\u{301}']));
                    assert!(!text[new.clone()].ends_with(['\r', 'e']));
                    page = new;
                    steps += 1;
                    assert!(steps <= 10);
                }
                assert!(steps >= 5);
                if next {
                    assert_eq!(page.end, b.len());
                } else {
                    assert_eq!(page.start, 0);
                }
            }
        }
    }

    #[test]
    fn a_selection_can_pin_the_page_until_released() {
        let b = Buffer::from(Arc::from("abcd".repeat(BLOCK)));
        let page = BLOCK..3 * BLOCK;
        for next in [false, true] {
            assert!(extend_page(&b, &page, 0..page.len(), next).is_none());
            assert!(extend_page(&b, &page, BLOCK..BLOCK, next).is_some());
        }
    }

    #[test]
    fn adjacent_blocks_cover_the_input_in_both_directions() {
        for text in ["麦🌾e\u{301}\r\n".repeat(31000), "中".repeat(96000)] {
            let b = Buffer::from(Arc::from(text.as_str()));
            let mut parts = vec![];
            let mut at = 0;
            while at < b.len() {
                let span = forward(&b, at);
                assert!(span.end > at && span.len() <= BLOCK);
                assert!(!text[span.clone()].ends_with('\r'));
                at = span.end;
                parts.push(&text[span]);
            }
            assert_eq!(parts.concat(), text);
            parts.clear();
            while at > 0 {
                let span = backward(&b, at);
                assert!(span.start < at && span.len() <= BLOCK);
                at = span.start;
                parts.push(&text[span]);
            }
            parts.reverse();
            assert_eq!(parts.concat(), text);
        }
    }
    #[test]
    fn quoted_record_across_page_is_never_a_new_cell() {
        let before = Buffer::from(Arc::from("a,b\r\n1,\"麦\"\"\n"));
        let text = "後半\",c\r\n3,end\n";
        let state = Rows::prefix(&before, b',');
        let rows = state.aligned(text, b',', true).unwrap();
        assert_eq!(rows.count, 2);
        assert_eq!(&text[rows.skip..], "3,end\n");
        let message = |suffix, eof| state.aligned(suffix, b',', eof).unwrap_err().to_string();
        assert!(message("続き\n", false).starts_with("2 行目からのレコードの途中"));
        assert!(message("続き\n", true).starts_with("2 行目からの引用"));
        assert!(message("続き\"破損", false).starts_with("2 行目からの引用"));
    }
}
