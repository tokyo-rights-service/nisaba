//! Serializable editing commands. OS events and file operations never enter a recording.
use crate::search::{Options, Query};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use unicode_width::UnicodeWidthStr;

mod play;
pub use play::{move_to, play, record_at};

/// Tab stops are a property of the active editor, never serialized into
/// recorded commands. Use the same display columns for shaping and motion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tabs(usize);

impl Default for Tabs {
    fn default() -> Self {
        Self(4)
    }
}

impl Tabs {
    pub fn new(width: usize) -> Self {
        match width {
            2 | 4 | 8 => Self(width),
            _ => Self::default(),
        }
    }

    pub fn advance(self, col: usize, grapheme: &str) -> usize {
        match grapheme {
            "\t" => col + self.0 - col % self.0,
            "\n" | "\r" | "\r\n" => 0,
            _ => col + grapheme.width(),
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub anchor: usize,
    pub head: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repeat {
    Count(usize),
    End,
}

#[derive(Debug)]
pub struct Report {
    pub completed: usize,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    First,
    Last,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Search {
    pub pattern: String,
    pub options: Options,
    pub column: Option<(char, usize)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Step {
    Text(String),
    Move {
        motion: Motion,
        extend: bool,
    },
    Delete {
        backward: bool,
    },
    DeleteSelection,
    SelectAll,
    Find {
        query: Search,
        forward: bool,
    },
    Replace {
        query: Search,
        value: String,
        all: bool,
    },
    SelectCell {
        delimiter: char,
        rows: i64,
        column: usize,
    },
    Cell {
        delimiter: char,
        rows: i64,
        column: usize,
        value: String,
    },
}

/// The recorder and the worker use the same non-wrapping search boundaries.
pub fn eligible(
    hit: &std::ops::Range<usize>,
    cursor: Cursor,
    forward: bool,
    skip_zero: bool,
) -> bool {
    let start = cursor.head.min(cursor.anchor);
    let end = cursor.head.max(cursor.anchor);
    if skip_zero && hit.is_empty() && start == end && start == hit.start {
        return false;
    }
    if forward {
        hit.start >= end
    } else {
        hit.end <= start
    }
}

pub const MAX_STEPS: usize = 4096;
pub const MAX_TEXT: usize = 1024 * 1024;

impl Step {
    pub fn text_bytes(&self) -> usize {
        match self {
            Self::Text(t) | Self::Cell { value: t, .. } => t.len(),
            Self::Find { query, .. } => query.pattern.len(),
            Self::Replace { query, value, .. } => query.pattern.len() + value.len(),
            _ => 0,
        }
    }
}

pub fn validate(steps: &[Step]) -> Result<()> {
    ensure!(
        !steps.is_empty() && steps.len() <= MAX_STEPS,
        tr!(
            "マクロの操作数が範囲外です",
            "Macro action count out of range",
            "宏操作数超出范围",
            "매크로 작업 수가 범위를 벗어났습니다"
        )
    );
    let valid_column = |d: char, n: usize| matches!(d, ',' | '\t') && n < 1_000_000;
    let mut total = 0;
    for step in steps {
        total += step.text_bytes();
        ensure!(
            total <= MAX_TEXT,
            tr!(
                "マクロ内の文字列が 1 MiB を超えています",
                "Macro text exceeds 1 MiB",
                "宏中的字符串超过 1 MiB",
                "매크로 문자열이 1 MiB를 넘습니다"
            )
        );
        match step {
            Step::Text(s) => ensure!(
                !s.is_empty(),
                tr!(
                    "空の入力操作です",
                    "Empty input action",
                    "输入操作为空",
                    "입력 작업이 비어 있습니다"
                )
            ),
            Step::SelectCell {
                delimiter,
                rows,
                column,
            }
            | Step::Cell {
                delimiter,
                rows,
                column,
                ..
            } => ensure!(
                valid_column(*delimiter, *column) && rows.unsigned_abs() <= 1_073_741_824,
                tr!(
                    "セル指定が不正です",
                    "Invalid cell reference",
                    "单元格指定无效",
                    "셀 지정이 올바르지 않습니다"
                )
            ),
            Step::Find { query, .. } | Step::Replace { query, .. } => {
                ensure!(
                    query.column.is_none_or(|(d, n)| valid_column(d, n)),
                    tr!(
                        "検索列が不正です",
                        "Invalid search column",
                        "搜索列无效",
                        "검색 열이 올바르지 않습니다"
                    )
                );
                // Avoid reporting the pattern, which may contain private text.
                ensure!(
                    Query::new(&query.pattern, query.options.clone()).is_ok(),
                    tr!(
                        "マクロの検索条件が不正です",
                        "Invalid macro search options",
                        "宏搜索条件无效",
                        "매크로 검색 조건이 올바르지 않습니다"
                    )
                );
            }
            _ => {}
        }
    }
    Ok(())
}

use crate::document::{Document, Revision};
use std::sync::atomic::AtomicBool;

/// Keep the original revision and cursor with the worker's private snapshot.
pub struct Playback {
    base: Revision,
    start: Cursor,
    cursor: Cursor,
    work: Document,
    tabs: Tabs,
}

impl Playback {
    pub fn new(doc: &Document, start: Cursor) -> Self {
        Self {
            base: doc.revision(),
            start,
            cursor: start,
            work: doc.stage(),
            tabs: Tabs::default(),
        }
    }

    pub fn with_tabs(mut self, tabs: Tabs) -> Self {
        self.tabs = tabs;
        self
    }

    pub fn run(
        &mut self,
        steps: &[Step],
        repeat: Repeat,
        delimiter: Option<char>,
        stop: &AtomicBool,
    ) -> Report {
        play::play_with_tabs(
            &mut self.work,
            &mut self.cursor,
            steps,
            repeat,
            delimiter,
            stop,
            self.tabs,
        )
    }

    pub fn commit(self, target: &mut Document) -> Result<Cursor> {
        target.commit_group(self.base, self.work, self.start.head, self.cursor.head)?;
        Ok(self.cursor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cell_movement_preserves_existing_values_and_adds_no_history() {
        let mut doc = Document::new("見出し,値\r\n麦,00123");
        let mut playback = Playback::new(&doc, Cursor::default());
        let result = playback.run(
            &[Step::SelectCell {
                delimiter: ',',
                rows: 1,
                column: 1,
            }],
            Repeat::Count(1),
            Some(','),
            &AtomicBool::new(false),
        );
        assert_eq!(result.completed, 1);
        let selected = playback.commit(&mut doc).unwrap();
        assert_eq!(&doc.text()[selected.anchor..selected.head], "00123");
        assert!(!doc.dirty() && !doc.undo());
    }

    #[test]
    fn cut_requires_selection_and_movements_use_logical_boundaries() {
        let mut doc = Document::new("abc");
        let mut cursor = Cursor::default();
        let result = play(
            &mut doc,
            &mut cursor,
            &[Step::DeleteSelection],
            Repeat::Count(1),
            None,
            &AtomicBool::new(false),
        );
        assert_eq!(result.completed, 0);
        assert_eq!(doc.text(), "abc");
        assert_eq!(
            move_to(&"a".repeat(5000), cursor, Motion::End, false, &mut None).unwrap(),
            5000
        );
        let within = Cursor { anchor: 5, head: 5 };
        assert!(eligible(&(0..3), within, false, false));
        assert!(!eligible(&(4..7), within, false, false));
    }

    #[test]
    fn grouped_history_preserves_earlier_edits_and_rejects_stale_results() -> Result<()> {
        let mut doc = Document::new("abc");
        doc.replace(0..1, "麦")?;
        let mut p = Playback::new(&doc, Cursor::default());
        let report = p.run(
            &[Step::Text("x".into())],
            Repeat::Count(3),
            None,
            &AtomicBool::new(false),
        );
        assert_eq!(report.completed, 3);
        assert_eq!(doc.text(), "麦bc");
        let mut stale = Playback::new(&doc, Cursor::default());
        stale.run(
            &[Step::Text("y".into())],
            Repeat::Count(1),
            None,
            &AtomicBool::new(false),
        );
        assert_eq!(p.commit(&mut doc)?.head, 3);
        assert!(stale.commit(&mut doc).is_err());
        assert_eq!(doc.text(), "xxx麦bc");
        assert_eq!(doc.history_cursor(false), Some(0));
        assert!(doc.undo());
        assert_eq!(doc.text(), "麦bc");
        assert!(doc.redo());
        assert_eq!(doc.text(), "xxx麦bc");
        assert!(doc.undo() && doc.undo());
        assert_eq!(doc.text(), "abc");
        Ok(())
    }

    #[test]
    fn interrupted_run_keeps_finished_commands_in_one_stream_undo() -> Result<()> {
        let mut doc = Document::streaming();
        doc.receive(0, b"a", true)?;
        let mut p = Playback::new(&doc, Cursor::default());
        let steps = [
            Step::Text("1".into()),
            Step::Text("2".into()),
            Step::Find {
                query: Search {
                    pattern: "z".into(),
                    options: Options::default(),
                    column: None,
                },
                forward: true,
            },
            Step::Text("3".into()),
        ];
        let report = p.run(&steps, Repeat::End, None, &AtomicBool::new(false));
        assert_eq!(report.completed, 0);
        p.commit(&mut doc)?;
        assert_eq!(doc.text(), "12a");
        assert_eq!(doc.stream_delta().patches().len(), 2);
        assert!(doc.undo());
        assert!(doc.stream_delta().patches().is_empty());
        assert_eq!(doc.text(), "a");
        assert!(!doc.undo());
        Ok(())
    }
}
