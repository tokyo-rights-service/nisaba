//! Read-only CSV/TSV views over one UTF-8 revision. Apply edits to that
//! revision through the editor, never by serializing the table.

mod detect;
pub use detect::detect_delimiter;

use anyhow::{Result, ensure};
use std::{borrow::Cow, ops::Range};

#[derive(Debug, PartialEq, Eq)]
pub struct Cell {
    /// Absolute UTF-8 byte range, including any surrounding quotes.
    pub range: Range<usize>,
    pub value: String,
    pub quoted: bool,
}

impl Cell {
    /// Map a decoded caret to the source, accounting for doubled quotes.
    pub fn source_offset(&self, value_byte: usize) -> Option<usize> {
        let prefix = self.value.get(..value_byte)?;
        let extra = if self.quoted {
            1 + prefix.matches('"').count()
        } else {
            0
        };
        Some(self.range.start + value_byte + extra)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Row {
    /// One-based starting physical line, including any preceding blank lines.
    pub line: usize,
    pub cells: Vec<Cell>,
    // Erasing a lone field can remove an unterminated final record, or
    // join the preceding CR and the following LF into one line ending.
    empty_would_merge: bool,
}

impl Row {
    fn column_at(&self, offset: usize) -> usize {
        self.cells
            .partition_point(|c| c.range.end <= offset)
            .min(self.cells.len() - 1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssueKind {
    UnclosedQuote,
    AfterQuote,
    InvalidDelimiter,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub kind: IssueKind,
    pub line: usize,
    /// From the first ambiguous record through the end of this snapshot.
    pub range: Range<usize>,
}

#[derive(Clone, Copy, Debug)]
struct Dialect {
    delimiter: char,
    simple: bool,
}

#[derive(Debug)]
pub struct Table {
    pub rows: Vec<Row>,
    pub issue: Option<Issue>,
    pub width: usize,
    dialect: Dialect,
    caret_limit: usize,
}

impl Table {
    /// A delimiter belongs to its right cell, a line terminator to its left.
    pub fn cell_at(&self, offset: usize) -> Option<(usize, usize)> {
        if offset >= self.caret_limit {
            return None;
        }
        let row = self
            .rows
            .partition_point(|r| r.cells[0].range.start <= offset)
            .checked_sub(1)?;
        Some((row, self.rows[row].column_at(offset)))
    }

    /// A missing trailing column is editable only within the known grid.
    pub fn replacement(
        &self,
        row: usize,
        col: usize,
        value: &str,
    ) -> Result<(Range<usize>, String)> {
        let row = self.rows.get(row).ok_or_else(|| {
            anyhow::anyhow!(tr!(
                "編集できない行です",
                "This row cannot be edited",
                "无法编辑此行",
                "이 행은 편집할 수 없습니다"
            ))
        })?;
        ensure!(
            col < self.width,
            tr!(
                "列が表の範囲外です",
                "Column outside the table",
                "列超出表格范围",
                "열이 표 범위를 벗어났습니다"
            )
        );
        match row.cells.get(col) {
            Some(cell) => self.dialect.replacement(cell, row.empty_would_merge, value),
            None => self.dialect.extend(
                row.cells.last().unwrap().range.end,
                col + 1 - row.cells.len(),
                value,
            ),
        }
    }
}

impl Dialect {
    fn extend(self, end: usize, count: usize, value: &str) -> Result<(Range<usize>, String)> {
        let mut text = String::new();
        text.extend(std::iter::repeat_n(self.delimiter, count));
        self.encode(&mut text, value, false, false)?;
        Ok((end..end, text))
    }

    fn replacement(
        self,
        cell: &Cell,
        empty_would_merge: bool,
        value: &str,
    ) -> Result<(Range<usize>, String)> {
        let mut text = String::new();
        if cell.value == value {
            return Ok((cell.range.start..cell.range.start, text));
        }
        self.encode(&mut text, value, cell.quoted, empty_would_merge)?;
        Ok((cell.range.clone(), text))
    }

    fn encode(
        self,
        text: &mut String,
        value: &str,
        quoted: bool,
        empty_would_merge: bool,
    ) -> Result<()> {
        let structural =
            value.contains([self.delimiter, '\r', '\n']) || (value.is_empty() && empty_would_merge);
        if self.simple {
            ensure!(
                !structural,
                tr!(
                    "単純区切りのままでは行と列を保てません",
                    "Simple delimiters cannot preserve the rows and columns",
                    "使用简单分隔符无法保留原有行列结构",
                    "단순 구분자로는 행과 열을 유지할 수 없습니다"
                )
            );
            text.push_str(value);
        } else if structural || value.contains('"') || quoted {
            text.push('"');
            text.push_str(&value.replace('"', "\"\""));
            text.push('"');
        } else {
            text.push_str(value);
        }
        Ok(())
    }
}

#[derive(Debug)]
struct Record {
    start: usize,
    line: usize,
}

/// Holds only the starting byte and physical line per complete record.
#[derive(Debug)]
pub struct RowIndex<'a> {
    text: Cow<'a, str>,
    records: Vec<Record>,
    dialect: Dialect,
    pub width: usize,
    pub issue: Option<Issue>,
    /// Incomplete suffix when indexing a prefix still being loaded.
    pub pending: Option<Range<usize>>,
}

impl RowIndex<'_> {
    /// Retain a bounded table window for deferred rendering.
    pub fn into_owned(self) -> RowIndex<'static> {
        RowIndex {
            text: Cow::Owned(self.text.into_owned()),
            records: self.records,
            dialect: self.dialect,
            width: self.width,
            issue: self.issue,
            pending: self.pending,
        }
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    fn caret_limit(&self) -> usize {
        if let Some(issue) = &self.issue {
            return issue.range.start;
        }
        if let Some(range) = &self.pending {
            return range.start;
        }
        self.text.len() + usize::from(!self.text.ends_with(['\r', '\n']))
    }

    /// Look up a cell with no allocation, even on rows with large fields.
    pub fn cell_at(&self, offset: usize) -> Option<(usize, usize)> {
        if offset >= self.caret_limit() || !self.text.is_char_boundary(offset) {
            return None;
        }
        let row = self
            .records
            .partition_point(|r| r.start <= offset)
            .checked_sub(1)?;
        let Record {
            start: mut at,
            mut line,
        } = self.records[row];
        for col in 0..self.width {
            let (range, _, more) = self
                .dialect
                .scan_field(&self.text, &mut at, &mut line)
                .ok()?;
            if !more || range.end > offset {
                return Some((row, col));
            }
        }
        None
    }

    /// Return the row starting at this one-based physical line, e.g. for seere.
    pub fn row_at_line(&self, line: usize) -> Option<usize> {
        self.records.binary_search_by_key(&line, |r| r.line).ok()
    }

    /// One-based physical line at the start of a zero-based record.
    pub fn line(&self, row: usize) -> Option<usize> {
        Some(self.records.get(row)?.line)
    }

    /// Byte position before this record's terminator, or EOF.
    pub fn row_end(&self, row: usize) -> Option<usize> {
        self.records.get(row)?;
        let next = self.records.get(row + 1).map_or_else(
            || self.caret_limit().min(self.text.len()),
            |record| record.start,
        );
        let text = &self.text[..next];
        let text = text.strip_suffix('\n').unwrap_or(text);
        Some(text.strip_suffix('\r').unwrap_or(text).len())
    }

    // A short row stops at its final field, which gives us both the insertion
    // position and the number of separators needed to reach the target.
    fn field_or_last(&self, row: usize, column: usize) -> Option<(usize, Range<usize>, bool)> {
        let record = self.records.get(row)?;
        let (mut at, mut line) = (record.start, record.line);
        for col in 0..=column {
            let (range, quoted, more) = self
                .dialect
                .scan_field(&self.text, &mut at, &mut line)
                .ok()?;
            if col == column || !more {
                return Some((col, range, quoted));
            }
        }
        None
    }

    /// Raw UTF-8 bytes, including quotes. Empty fields have a range, missing
    /// fields have none. No decoded values are allocated.
    pub fn cell_range(&self, row: usize, col: usize) -> Option<Range<usize>> {
        let (found, range, _) = self.field_or_last(row, col)?;
        (found == col).then_some(range)
    }

    fn decode(&self, range: Range<usize>, quoted: bool) -> Cell {
        let value = if quoted {
            self.text[range.start + 1..range.end - 1].replace("\"\"", "\"")
        } else {
            self.text[range.clone()].to_owned()
        };
        Cell {
            range,
            value,
            quoted,
        }
    }

    /// Only allocate values for visible columns. Ranges remain document-relative.
    pub fn cells(&self, row: usize, columns: Range<usize>) -> Option<Vec<Cell>> {
        let mut at = self.records.get(row)?.start;
        let mut cells = Vec::new();
        let mut line = self.records[row].line;
        for col in 0..columns.end {
            let (range, quoted, more) = self
                .dialect
                .scan_field(&self.text, &mut at, &mut line)
                .ok()?;
            if col >= columns.start {
                cells.push(self.decode(range, quoted));
            }
            if !more {
                break;
            }
        }
        Some(cells)
    }

    fn empty_would_merge(&self, range: &Range<usize>) -> bool {
        self.text.len() == range.end
            || (self.text[..range.start].ends_with('\r')
                && self.text[range.end..].starts_with('\n'))
    }

    pub fn row(&self, row: usize) -> Option<Row> {
        let record = self.records.get(row)?;
        let cells = self.cells(row, 0..self.width)?;
        let empty_would_merge = match cells.as_slice() {
            [cell] => self.empty_would_merge(&cell.range),
            _ => false,
        };
        Some(Row {
            line: record.line,
            cells,
            empty_would_merge,
        })
    }

    pub fn replacement(
        &self,
        row: usize,
        col: usize,
        value: &str,
    ) -> Result<(Range<usize>, String)> {
        ensure!(
            col < self.width,
            tr!(
                "列が表の範囲外です",
                "Column outside the table",
                "列超出表格范围",
                "열이 표 범위를 벗어났습니다"
            )
        );
        let (found, range, quoted) = self.field_or_last(row, col).ok_or_else(|| {
            anyhow::anyhow!(tr!(
                "編集できない行です",
                "This row cannot be edited",
                "无法编辑此行",
                "이 행은 편집할 수 없습니다"
            ))
        })?;
        if found < col {
            return self.dialect.extend(range.end, col - found, value);
        }
        let empty_would_merge = col == 0 && self.empty_would_merge(&range);
        self.dialect
            .replacement(&self.decode(range, quoted), empty_would_merge, value)
    }
}

fn consume_newline(bytes: &[u8], at: &mut usize, line: &mut usize) {
    let crlf = bytes[*at] == b'\r' && bytes.get(*at + 1) == Some(&b'\n');
    *at += if crlf { 2 } else { 1 };
    *line += 1;
}

impl Dialect {
    /// Leave the cursor after the delimiter, or on the record terminator/EOF.
    /// Only slice on recognised UTF-8 boundaries, never at a continuation byte.
    fn scan_field(
        self,
        text: &str,
        at: &mut usize,
        line: &mut usize,
    ) -> Result<(Range<usize>, bool, bool), IssueKind> {
        let bytes = text.as_bytes();
        let start = *at;
        let quoted = !self.simple && bytes.get(start) == Some(&b'"');
        if quoted {
            *at += 1;
            loop {
                match bytes.get(*at) {
                    Some(b'"') if bytes.get(*at + 1) == Some(&b'"') => *at += 2,
                    Some(b'"') => {
                        *at += 1;
                        break;
                    }
                    Some(b'\r' | b'\n') => consume_newline(bytes, at, line),
                    Some(_) => *at += 1,
                    None => return Err(IssueKind::UnclosedQuote),
                }
            }
        }
        let mut buf = [0; 4];
        let separator = self.delimiter.encode_utf8(&mut buf).as_bytes();
        while let Some(&byte) = bytes.get(*at) {
            if byte == b'\r' || byte == b'\n' {
                break;
            }
            if byte == separator[0] && bytes[*at..].starts_with(separator) {
                let range = start..*at;
                *at += separator.len();
                return Ok((range, quoted, true));
            }
            if quoted {
                return Err(IssueKind::AfterQuote);
            }
            *at += 1;
        }
        Ok((start..*at, quoted, false))
    }
}

pub fn index(text: &str, delimiter: char, simple: bool) -> RowIndex<'_> {
    index_prefix(text, delimiter, simple, true)
}

/// A short read cannot establish that the last field or lone CR is complete.
pub fn index_prefix(text: &str, delimiter: char, simple: bool, eof: bool) -> RowIndex<'_> {
    let dialect = Dialect { delimiter, simple };
    let mut index = RowIndex {
        text: Cow::Borrowed(text),
        records: Vec::new(),
        dialect,
        width: 0,
        issue: None,
        pending: None,
    };
    if matches!(delimiter, '\r' | '\n') || (!simple && delimiter == '"') {
        index.issue = Some(Issue {
            kind: IssueKind::InvalidDelimiter,
            line: 1,
            range: 0..text.len(),
        });
        return index;
    }
    let (mut at, mut line) = (0, 1);
    while at < text.len() {
        let record = Record { start: at, line };
        let mut count = 0;
        loop {
            count += 1;
            match dialect.scan_field(text, &mut at, &mut line) {
                Ok((_, _, true)) => continue,
                Ok((_, _, false)) => break,
                Err(kind) => {
                    let range = record.start..text.len();
                    if !eof && kind == IssueKind::UnclosedQuote {
                        index.pending = Some(range);
                    } else {
                        index.issue = Some(Issue {
                            kind,
                            line: record.line,
                            range,
                        });
                    }
                    return index;
                }
            }
        }
        if !eof && matches!(&text.as_bytes()[at..], b"" | b"\r") {
            index.pending = Some(record.start..text.len());
            break;
        }
        index.width = index.width.max(count);
        index.records.push(record);
        if at < text.len() {
            consume_newline(text.as_bytes(), &mut at, &mut line);
        }
    }
    index
}

/// Materialize a small document. Use [index] for paged access to large tables.
pub fn parse(text: &str, delimiter: char, simple: bool) -> Table {
    let index = index(text, delimiter, simple);
    Table {
        rows: (0..index.len()).map(|i| index.row(i).unwrap()).collect(),
        caret_limit: index.caret_limit(),
        issue: index.issue,
        width: index.width,
        dialect: index.dialect,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(source: &str, (range, value): (Range<usize>, String)) -> String {
        let mut result = source.to_owned();
        result.replace_range(range, &value);
        result
    }

    #[test]
    fn t1_only_the_quoted_title_changes() {
        let source = "00123\t\"麦の歌\"\t\t12500\t\r\n00124\t星の記憶\t\t8300\t";
        let expected = "00123\t\"黄金の麦\"\t\t12500\t\r\n00124\t星の記憶\t\t8300\t";
        let table = parse(source, '\t', false);
        assert!(table.issue.is_none());
        assert_eq!(table.width, 5);
        assert_eq!(table.cell_at(0), Some((0, 0)));
        assert_eq!(table.cell_at(5), Some((0, 1)));
        assert_eq!(table.cell_at(source.len()), Some((1, 4)));
        assert_eq!(table.cell_at(source.len() + 1), None);
        let original = &table.rows[0].cells[1];
        assert!(original.quoted);
        assert_eq!(&source[original.range.clone()], "\"麦の歌\"");
        let noop = table.replacement(0, 1, "麦の歌").unwrap();
        assert!(noop.0.is_empty() && noop.1.is_empty());
        let edit = table.replacement(0, 1, "黄金の麦").unwrap();
        assert_eq!(edit.0, original.range);
        assert_eq!(apply(source, edit), expected);
        assert_eq!(
            parse(expected, '\t', false).rows[0].cells[1].value,
            "黄金の麦"
        );
        assert_eq!(
            apply(
                source,
                index(source, '\t', false)
                    .replacement(0, 1, "黄金の麦")
                    .unwrap()
            ),
            expected
        );
    }

    #[test]
    fn t2_physical_lines_and_escaped_quotes() {
        let source = "code,title,note\r\n00123,\"秋, \"\"風\"\"\r\n続き\",\n00124,星,末尾";
        let table = parse(source, ',', false);
        let idx = index(source, ',', false);
        assert_eq!(table.rows.len(), 3);
        assert_eq!(
            table.rows.iter().map(|r| r.line).collect::<Vec<_>>(),
            [1, 2, 4]
        );
        assert_eq!(idx.row_at_line(4), Some(2));
        assert_eq!(idx.row_at_line(3), None);
        let cell = &table.rows[1].cells[1];
        assert_eq!(cell.value, "秋, \"風\"\r\n続き");
        assert_eq!(table.cell_at(source.find('続').unwrap()), Some((1, 1)));
        assert_eq!(
            cell.source_offset(cell.value.find('風').unwrap()),
            source.find('風')
        );
        assert_eq!(cell.source_offset(1), None);
        assert_eq!(
            cell.source_offset(cell.value.len()),
            Some(cell.range.end - 1)
        );
        for (offset, _) in source.char_indices() {
            assert_eq!(idx.cell_at(offset), table.cell_at(offset));
        }
        let replacement = "冬,\"雪\"\n下";
        let edit = table.replacement(1, 1, replacement).unwrap();
        assert_eq!(edit.1, "\"冬,\"\"雪\"\"\n下\"");
        let changed = apply(source, edit);
        let reparsed = parse(&changed, ',', false);
        assert_eq!(reparsed.rows[1].cells[1].value, replacement);
        assert_eq!(reparsed.rows[2].line, 4);
        let changed = apply(source, table.replacement(2, 1, "a,b").unwrap());
        assert!(changed.ends_with("00124,\"a,b\",末尾"));
    }

    #[test]
    fn short_empty_and_missing_are_distinct() {
        let source = "a,b,c,d\ra,,\r\n\nq";
        let table = parse(source, ',', false);
        assert_eq!(
            table.rows.iter().map(|r| r.cells.len()).collect::<Vec<_>>(),
            [4, 3, 1, 1]
        );
        assert_eq!(table.rows[1].cells[2].value, "");
        assert_eq!(table.rows[2].cells[0].range, 13..13);
        assert_eq!(
            apply(source, table.replacement(1, 3, "末").unwrap()),
            "a,b,c,d\ra,,,末\r\n\nq"
        );
        assert_eq!(
            apply(source, table.replacement(3, 2, "x").unwrap()),
            "a,b,c,d\ra,,\r\n\nq,,x"
        );
        assert!(table.replacement(3, usize::MAX, "").is_err());
        assert!(table.replacement(4, 0, "").is_err());
        assert_eq!(table.cell_at(11), Some((1, 2)));
        assert_eq!(table.cell_at(12), Some((1, 2)));
        assert_eq!(table.cell_at(13), Some((2, 0)));
        assert_eq!(parse("", ',', false).cell_at(0), None);
        assert_eq!(parse("\n", ',', false).cell_at(1), None);
    }

    #[test]
    fn malformed_suffix_is_never_editable_as_a_valid_row() {
        for (suffix, kind) in [
            ("x,\"word\nb,c\n", IssueKind::UnclosedQuote),
            ("x,\"word\"oops\nb,c\n", IssueKind::AfterQuote),
        ] {
            let source = format!("a,b\r\n{suffix}");
            let table = parse(&source, ',', false);
            assert_eq!(
                table.issue,
                Some(Issue {
                    kind,
                    line: 2,
                    range: 5..source.len()
                })
            );
            assert_eq!(table.rows.len(), 1);
            assert!(table.replacement(1, 0, "x").is_err());
            assert!(table.cell_at(5).is_none());
            let result = apply(&source, table.replacement(0, 1, "X").unwrap());
            assert_eq!(result, format!("a,X\r\n{suffix}"));
            let simple = parse(&source, ',', true);
            assert_eq!(simple.rows.len(), 3);
            assert!(simple.issue.is_none());
            assert!(simple.rows[1].cells[1].value.starts_with('"'));
            assert!(simple.replacement(1, 1, "a,b").is_err());
            assert!(simple.replacement(1, 1, "a\rb").is_err());
            assert_eq!(simple.replacement(1, 1, "\"").unwrap().1, "\"");
        }
    }

    #[test]
    fn pending_input_excludes_last_unconfirmed_record() {
        let source = "a,b\r\nx,\"a\"\"b,\r\n\"";
        for end in 0..=source.len() {
            let idx = index_prefix(&source[..end], ',', false, false);
            assert!(idx.issue.is_none());
            assert_eq!(idx.len(), usize::from(end >= 5));
            assert_eq!(idx.pending.is_some(), end != 0 && end != 5);
            assert_eq!(idx.cell_at(end), None);
        }
        let full = index(source, ',', false);
        assert_eq!(full.len(), 2);
        assert_eq!(full.row(1).unwrap().cells[1].value, "a\"b,\r\n");
    }

    #[test]
    fn clearing_the_last_value_cannot_drop_a_record() {
        for source in ["x", "x\rz", "x\rz\nw"] {
            let row = usize::from(source.len() > 1);
            let table = parse(source, ',', false);
            let changed = apply(source, table.replacement(row, 0, "").unwrap());
            let restored = parse(&changed, ',', false);
            assert_eq!(table.rows.len(), restored.rows.len());
            assert_eq!(restored.rows[row].cells[0].value, "");
            assert!(parse(source, ',', true).replacement(row, 0, "").is_err());
        }
    }

    #[test]
    fn viewport_is_absolute_and_accepts_unicode_delimiters() {
        let source = "い・ろ・は\n二・番・目";
        let idx = index(source, '・', false);
        let visible = idx.cells(1, 1..2).unwrap();
        assert_eq!(visible.len(), 1);
        assert_eq!(&source[visible[0].range.clone()], "番");
        assert_eq!(idx.cell_at(source.find('番').unwrap()), Some((1, 1)));
        assert_eq!(idx.cells(0, 5..7).unwrap(), []);
        assert!(idx.cells(2, 0..1).is_none());
        assert_eq!(
            index(source, '\n', false).issue.unwrap().kind,
            IssueKind::InvalidDelimiter
        );
    }

    #[test]
    fn indexed_positions_and_edits_match_materialized_rows() {
        for source in [
            "a,b,c,d\ra,,\r\n\nq",
            "一,\"冬,\"\"雪\"\"\r\n下\",\n\"\",,B\r\n",
            "a\rZ\nb\n\r\r\nX",
            "a,b\r\n\"閉じず\n次",
            "a,,c\n\"\"!",
        ] {
            for simple in [false, true] {
                let idx = index(source, ',', simple);
                let table = parse(source, ',', simple);
                for (row, record) in table.rows.iter().enumerate() {
                    assert_eq!(idx.line(row), Some(record.line));
                    assert_eq!(
                        idx.row_end(row),
                        Some(record.cells.last().unwrap().range.end)
                    );
                    for col in 0..idx.width {
                        assert_eq!(
                            idx.cell_range(row, col),
                            record.cells.get(col).map(|c| c.range.clone())
                        );
                        for value in ["", "x", "a,b", "\"", "\n"] {
                            assert_eq!(
                                idx.replacement(row, col, value).ok(),
                                table.replacement(row, col, value).ok()
                            );
                        }
                    }
                }
                assert!(idx.line(idx.len()).is_none());
                assert!(idx.row_end(idx.len()).is_none());
                assert!(idx.cell_range(idx.len(), 0).is_none());
                assert!(idx.cell_range(0, usize::MAX).is_none());
                assert!(idx.replacement(0, usize::MAX, "").is_err());
            }
        }
        let partial = index_prefix("短い\r\n次,\"中", ',', false, false);
        assert_eq!(partial.row_end(0), Some("短い".len()));
        assert!(partial.row_end(1).is_none());
    }

    #[test]
    fn wide_record_edits_target_one_field() -> Result<()> {
        let col = 200_000;
        let source = format!("{}\"末尾\"\r\n短い", ",".repeat(col));
        let idx = index(&source, ',', false);
        let range = col..col + "\"末尾\"".len();
        assert_eq!(idx.cell_range(0, col), Some(range.clone()));
        assert_eq!(idx.replacement(0, col, "変更")?, (range, "\"変更\"".into()));
        assert_eq!(idx.replacement(0, 0, "先頭")?, (0..0, "先頭".into()));
        assert_eq!(
            idx.replacement(1, 3, "")?,
            (source.len()..source.len(), ",,,".into())
        );
        Ok(())
    }

    #[test]
    #[ignore = "synthetic million-record index, run in release mode"]
    fn million_record_index() {
        let record = "00123\t\"麦の歌\"\t\t12500\t\r\n";
        let source = record.repeat(1_000_000);
        let start = std::time::Instant::now();
        let idx = index(&source, '\t', false);
        let build = start.elapsed();
        assert_eq!(idx.len(), 1_000_000);
        assert_eq!(idx.width, 5);
        let start = std::time::Instant::now();
        for row in (0..idx.len()).step_by(100) {
            let cells = idx.cells(row, 1..3).unwrap();
            assert_eq!(cells[0].range.start, row * record.len() + 6);
            assert_eq!(cells[0].value, "麦の歌");
            assert!(cells[1].value.is_empty());
        }
        assert_eq!(idx.cell_at(source.len() - 1), Some((999_999, 4)));
        eprintln!(
            "{} bytes, {} index capacity bytes, build {build:?}, 10000 two-cell reads {:?}",
            source.len(),
            idx.records.capacity() * size_of::<Record>(),
            start.elapsed()
        );
    }
}
