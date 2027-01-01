use nisaba::buffer::Buffer;
use std::ops::Range;
pub const BLOCK: usize = 64 * 1024;
// When jumping to a block, establish CSV quoting from the original start
// before allowing cell edits. A line inside a quoted value is not a row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Field {
    #[default]
    Start,
    Bare,
    Quoted,
    Close,
    Invalid,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Rows {
    field: Field,
    pub(crate) simple: bool,
    pub skip: usize,
    pub count: usize,
    /// Physical line breaks before the aligned window, including quoted ones.
    pub physical: usize,
    // The record may start on a previous page and span several physical lines.
    record_start: usize,
    mid_record: bool,
    cr: bool,
}

// Prefix checkpoints are valid up to the first changed byte. Positions
// always fall between pieces, so a scan can resume even inside a quoted cell.
#[derive(Default)]
pub struct RowCache {
    delimiter: u8,
    simple: bool,
    points: Vec<(usize, Rows)>,
}

impl RowCache {
    pub fn invalidate(&mut self, from: usize) {
        self.points
            .truncate(self.points.partition_point(|(at, _)| *at <= from));
    }

    pub fn nearest(&mut self, start: usize, delimiter: u8, simple: bool) -> (usize, Rows) {
        if self.delimiter != delimiter || self.simple != simple {
            self.points.clear();
            self.delimiter = delimiter;
            self.simple = simple;
        }
        let end = self.points.partition_point(|(at, _)| *at <= start);
        self.points[..end]
            .last()
            .copied()
            .unwrap_or((0, Rows::new(simple)))
    }

    pub fn extend(&mut self, points: Vec<(usize, Rows)>) {
        if let Some(&(at, _)) = points.first() {
            self.points
                .truncate(self.points.partition_point(|(pos, _)| *pos < at));
            self.points.extend(points);
        }
    }
}

pub enum Location {
    Caret(usize),
    Cell(u64, usize),
}
#[derive(Debug, PartialEq, Eq)]
pub struct CellPosition {
    pub line: u64,
    pub column: usize,
    pub range: Range<usize>,
}

impl Rows {
    pub fn new(simple: bool) -> Self {
        Self {
            simple,
            ..Self::default()
        }
    }

    fn advance(&mut self, c: u8, delimiter: u8) {
        use Field::*;
        if self.field == Invalid {
            return;
        }
        let after_cr = std::mem::take(&mut self.cr);
        if after_cr && c == b'\n' {
            return;
        }
        if matches!(c, b'\r' | b'\n') {
            self.cr = c == b'\r';
            self.physical += 1;
            if self.field == Quoted {
                return;
            }
            self.field = Start;
            self.record_start = self.physical;
            self.mid_record = false;
            self.count += 1;
            return;
        }
        self.mid_record = true;
        self.field = match (self.field, c) {
            (Quoted, b'"') => Close,
            (Quoted, _) => Quoted,
            (_, c) if c == delimiter => Start,
            (Start | Close, b'"') if !self.simple => Quoted,
            (Close, _) => Invalid,
            _ => Bare,
        }
    }
    // Scan the immutable pieces without allocating a row index for the whole
    // file. Inside a quoted field only the physical line count advances.
    pub fn locate(buffer: &Buffer, delimiter: u8, target: Location) -> Option<CellPosition> {
        let mut state = Self::default();
        let mut hit = None;
        let mut column = 1usize;
        let mut start = 0;
        let mut offset = 0;
        let matches = |record, column, start: usize, end: usize, separator: bool| match target {
            Location::Cell(l, c) => l == record && c == column,
            // Match RowIndex::cell_at. A separator belongs to the right
            // field, and both bytes of a CRLF belong to the final field.
            Location::Caret(pos) => {
                let left = start - usize::from(column > 1);
                let crlf = pos == end + 1
                    && buffer.byte(end) == Some(b'\r')
                    && buffer.byte(end + 1) == Some(b'\n');
                pos >= left && (pos < end || (!separator && pos <= end + usize::from(crlf)))
            }
        };
        buffer.visit(&mut |part| {
            if hit.is_some() || state.field == Field::Invalid {
                return;
            }
            for byte in part.bytes() {
                let at = offset;
                offset += 1;
                let continuation = state.cr && byte == b'\n';
                let newline = matches!(byte, b'\r' | b'\n');
                let outside = state.field != Field::Quoted;
                let record = state.record_start as u64 + 1;
                state.advance(byte, delimiter);
                if state.field == Field::Invalid {
                    return;
                }
                if !outside {
                    continue;
                }
                if continuation {
                    start = offset;
                    continue;
                }
                if newline || byte == delimiter {
                    if matches(record, column, start, at, byte == delimiter) {
                        hit = Some(CellPosition {
                            line: record,
                            column,
                            range: start..at,
                        });
                        return;
                    }
                    start = offset;
                    if newline {
                        column = 1;
                    } else {
                        column += 1;
                    }
                }
            }
        });
        let record = state.record_start as u64 + 1;
        if hit.is_none()
            && state.mid_record
            && !matches!(state.field, Field::Quoted | Field::Invalid)
            && matches(record, column, start, offset, false)
        {
            hit = Some(CellPosition {
                line: record,
                column,
                range: start..offset,
            });
        }
        hit
    }
    pub fn scan(
        mut self,
        mut at: usize,
        before: &Buffer,
        delimiter: u8,
    ) -> (Self, Vec<(usize, Self)>) {
        let mut points = Vec::new();
        let end = at + before.len();
        let mut checkpoint = at;
        before.visit(&mut |s| {
            for c in s.bytes() {
                self.advance(c, delimiter);
            }
            at += s.len();
            if at - checkpoint >= BLOCK || at == end {
                points.push((at, self));
                checkpoint = at;
            }
        });
        (self, points)
    }
    #[cfg(test)]
    pub(crate) fn prefix(before: &Buffer, delimiter: u8) -> Self {
        Self::default().scan(0, before, delimiter).0
    }
    pub fn aligned(mut self, text: &str, delimiter: u8, eof: bool) -> anyhow::Result<Self> {
        if !self.mid_record {
            self.skip = usize::from(self.cr && text.starts_with('\n'));
            return Ok(self);
        }
        for (at, c) in text.bytes().enumerate() {
            if self.field == Field::Invalid {
                break;
            }
            self.advance(c, delimiter);
            if !self.mid_record {
                self.skip =
                    at + 1 + usize::from(c == b'\r' && text.as_bytes().get(at + 1) == Some(&b'\n'));
                return Ok(self);
            }
        }
        let line = self.record_start + 1;
        if self.field == Field::Invalid || (self.field == Field::Quoted && eof) {
            anyhow::bail!(trf!(
                "{line} 行目からの引用を確認してください。原文で編集するか単純区切りを選べます",
                "Check quoting from line {line}. Edit the source or use simple delimiters",
                "请检查第 {line} 行起的引号。可编辑源文本或选择简单分隔",
                "{line}번째 줄부터 따옴표를 확인하세요. 원문을 편집하거나 단순 구분을 선택할 수 있습니다"
            ));
        }
        anyhow::bail!(trf!(
            "{line} 行目からのレコードの途中です。この区間は原文で編集できます",
            "Part of a record starting on line {line}. Edit this section in the source",
            "这是第 {line} 行起的部分记录，可在源文本中编辑此段",
            "{line}번째 줄부터 시작한 레코드의 일부입니다. 원문에서 이 구간을 편집할 수 있습니다"
        ))
    }
}
