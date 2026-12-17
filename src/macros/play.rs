//! Replay against the caller's working document. Each command is validated
//! before publishing its edit; the caller groups the staged result for Undo.
use super::{Cursor, Motion, Repeat, Report, Search, Step, Tabs, validate};
use crate::{
    delimited,
    document::Document,
    search::{Query, column_edits},
};
use anyhow::{Context, Result, ensure};
use std::{
    ops::Range,
    sync::atomic::{AtomicBool, Ordering},
};
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_ACTIONS: usize = 100_000;
const LIMIT: usize = 2_000;

pub fn record_at(text: &str, delimiter: char, at: usize) -> Result<usize> {
    let index = delimited::index(text, delimiter, false);
    ensure!(
        index.issue.is_none(),
        tr!(
            "表の引用符または区切り文字が不正です",
            "Invalid table quoting or delimiter",
            "表格的引号或分隔符无效",
            "표의 따옴표 또는 구분자가 올바르지 않습니다"
        )
    );
    row_at(&index, at)
}

fn row_at(index: &delimited::RowIndex<'_>, at: usize) -> Result<usize> {
    index.cell_at(at).map(|(row, _)| row).context(tr!(
        "カーソルがレコードの範囲外です",
        "Cursor outside the record",
        "光标超出记录范围",
        "커서가 레코드 범위를 벗어났습니다"
    ))
}

fn collapsed(at: usize) -> Cursor {
    Cursor {
        anchor: at,
        head: at,
    }
}

fn selected(c: Cursor) -> Range<usize> {
    c.anchor.min(c.head)..c.anchor.max(c.head)
}

fn adjacent(text: &str, at: usize, right: bool) -> Result<usize> {
    let mut cursor = GraphemeCursor::new(at, text.len(), true);
    ensure!(
        cursor.is_boundary(text, 0) == Ok(true),
        tr!(
            "書記素の途中です",
            "Position inside a grapheme cluster",
            "位置在字素簇内部",
            "문자소 중간 위치입니다"
        )
    );
    let next = if right {
        cursor.next_boundary(text, 0)
    } else {
        cursor.prev_boundary(text, 0)
    };
    next.ok().flatten().context(tr!(
        "文書の範囲外です",
        "Outside the document",
        "超出文档范围",
        "문서 범위를 벗어났습니다"
    ))
}

fn line(text: &str, at: usize) -> Range<usize> {
    let start = text[..at].rfind(['\n', '\r']).map_or(0, |p| p + 1);
    let end = text[at..].find(['\n', '\r']).map_or(text.len(), |n| at + n);
    start..end
}

pub fn move_to(
    text: &str,
    cursor: Cursor,
    motion: Motion,
    extend: bool,
    goal: &mut Option<usize>,
) -> Result<usize> {
    Tabs::default().move_to(text, cursor, motion, extend, goal)
}

impl Tabs {
    pub fn move_to(
        self,
        text: &str,
        cursor: Cursor,
        motion: Motion,
        extend: bool,
        goal: &mut Option<usize>,
    ) -> Result<usize> {
        ensure!(
            text.is_char_boundary(cursor.head) && text.is_char_boundary(cursor.anchor),
            tr!(
                "カーソルが範囲外です",
                "Cursor out of bounds",
                "光标超出范围",
                "커서가 범위를 벗어났습니다"
            )
        );
        let range = selected(cursor);
        let at = cursor.head;
        Ok(match motion {
            Motion::First => 0,
            Motion::Last => text.len(),
            Motion::Left if !extend && !range.is_empty() => range.start,
            Motion::Right if !extend && !range.is_empty() => range.end,
            Motion::Left | Motion::Right => adjacent(text, at, motion == Motion::Right)?,
            Motion::Home => line(text, at).start,
            Motion::End => line(text, at).end,
            Motion::Up | Motion::Down => {
                let here = line(text, at);
                let wanted = *goal.get_or_insert_with(|| {
                    text[here.start..at]
                        .graphemes(true)
                        .fold(0, |c, g| self.advance(c, g))
                });
                let other = if motion == Motion::Down {
                    line(text, adjacent(text, here.end, true)?)
                } else {
                    line(text, adjacent(text, here.start, false)?)
                };
                let mut col = 0;
                let mut dest = other.start;
                for g in text[other].graphemes(true) {
                    let next = self.advance(col, g);
                    if next.abs_diff(wanted) > col.abs_diff(wanted) {
                        break;
                    }
                    col = next;
                    dest += g.len();
                }
                dest
            }
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Zero {
    Found,
    Replaced,
}

struct Player<'a> {
    doc: &'a mut Document,
    cursor: &'a mut Cursor,
    text: String,
    delimiter: Option<char>,
    stop: &'a AtomicBool,
    goal: Option<usize>,
    tabs: Tabs,
    zero: Option<Zero>,
    query: Option<(Search, Query)>,
    edits_left: usize,
    bytes_left: usize,
}

impl Player<'_> {
    fn check(&self) -> Result<()> {
        ensure!(
            !self.stop.load(Ordering::Relaxed),
            tr!(
                "マクロを中止しました",
                "Macro canceled",
                "已取消宏",
                "매크로를 취소했습니다"
            )
        );
        Ok(())
    }

    fn apply(&mut self, edits: Vec<(Range<usize>, String)>, next: Cursor) -> Result<()> {
        let removed: usize = edits.iter().map(|(r, _)| r.len()).sum();
        let inserted: usize = edits.iter().map(|(_, s)| s.len()).sum();
        ensure!(
            self.text.len() - removed + inserted <= MAX_BYTES,
            tr!(
                "マクロの対象文書が 8 MiB を超えます",
                "Document exceeds the 8 MiB macro limit",
                "宏操作的文档超过 8 MiB",
                "매크로 대상 문서가 8 MiB를 넘습니다"
            )
        );
        self.bytes_left = self.bytes_left.checked_sub(inserted).context(tr!(
            "マクロの挿入量が 64 MiB を超えます",
            "Macro insertions exceed 64 MiB",
            "宏插入的内容超过 64 MiB",
            "매크로가 삽입하는 내용이 64 MiB를 넘습니다"
        ))?;
        self.edits_left = self.edits_left.checked_sub(edits.len()).context(tr!(
            "変更箇所が上限を超えます",
            "Too many changes",
            "更改处数超出上限",
            "변경 위치 수가 한도를 넘습니다"
        ))?;
        self.check()?;
        if edits.len() == 1 {
            self.doc.apply(self.doc.revision(), edits.clone())?;
            let (range, value) = &edits[0];
            self.text.replace_range(range.clone(), value);
        } else if !edits.is_empty() {
            self.doc.apply(self.doc.revision(), edits)?;
            self.text = self.doc.text();
        }
        *self.cursor = next;
        Ok(())
    }

    fn cell(
        &mut self,
        delimiter: char,
        rows: i64,
        column: usize,
        value: Option<&str>,
    ) -> Result<()> {
        ensure!(
            self.delimiter == Some(delimiter),
            tr!(
                "表の種類が異なります",
                "Table type mismatch",
                "表格类型不一致",
                "표 형식이 다릅니다"
            )
        );
        let index = delimited::index(&self.text, delimiter, false);
        ensure!(
            index.issue.is_none(),
            tr!(
                "表の引用符または区切り文字が不正です",
                "Invalid table quoting or delimiter",
                "表格的引号或分隔符无效",
                "표의 따옴표 또는 구분자가 올바르지 않습니다"
            )
        );
        let row = row_at(&index, self.cursor.head)?
            .checked_add_signed(isize::try_from(rows)?)
            .context(tr!(
                "レコードの範囲外です",
                "Outside the record",
                "超出记录范围",
                "레코드 범위를 벗어났습니다"
            ))?;
        let cell = index
            .cells(row, column..column + 1)
            .and_then(|mut cells| cells.pop())
            .context(tr!(
                "セルの範囲外です",
                "Outside the cell",
                "超出单元格范围",
                "셀 범위를 벗어났습니다"
            ))?;
        let start = cell.range.start;
        let (patch, end) = if let Some(value) = value.filter(|&v| cell.value != v) {
            let edit = index.replacement(row, column, value)?;
            let end = start + edit.1.len();
            (vec![edit], end)
        } else {
            (Vec::new(), cell.range.end)
        };
        self.apply(
            patch,
            Cursor {
                anchor: start,
                head: end,
            },
        )
    }

    fn search(
        &mut self,
        spec: &Search,
        forward: bool,
        replace: Option<&str>,
        all: bool,
    ) -> Result<()> {
        if self.query.as_ref().is_none_or(|(s, _)| s != spec) {
            self.query = Some((
                spec.clone(),
                Query::new(&spec.pattern, spec.options.clone())?,
            ));
            self.zero = None;
        }
        let query = &self.query.as_ref().unwrap().1;
        let current = selected(*self.cursor);
        // Keep the full input for anchors, word boundaries and quoted fields.
        let limit = if !all && forward && current.end == 0 && self.zero.is_none() {
            1
        } else {
            LIMIT + 1
        };
        let mut hits = if let Some((d, col)) = spec.column {
            ensure!(
                self.delimiter == Some(d),
                tr!(
                    "検索する表の種類が異なります",
                    "Search table type mismatch",
                    "搜索的表格类型不一致",
                    "검색할 표의 형식이 다릅니다"
                )
            );
            query.column(&self.text, d, col, replace, limit, self.stop)?
        } else {
            query.scan(&self.text, replace, limit, self.stop)?
        };
        self.check()?;
        ensure!(
            !hits.is_empty(),
            tr!(
                "一致が見つかりません",
                "No matches found",
                "未找到匹配项",
                "일치하는 항목이 없습니다"
            )
        );
        if all {
            ensure!(
                hits.len() <= LIMIT,
                tr!(
                    "一致が 2,000 件を超えるため全置換できません",
                    "Replace All is unavailable for more than 2,000 matches",
                    "匹配项超过 2,000 个，无法全部替换",
                    "일치 항목이 2,000개를 넘어 모두 바꿀 수 없습니다"
                )
            );
        } else {
            // A Find followed by Replace consumes the selected zero-width
            // match once. Other repetitions must pass that same boundary.
            let skip =
                self.zero == Some(Zero::Replaced) || (replace.is_none() && self.zero.is_some());
            let ok = |h: &crate::search::Hit| {
                (replace.is_some() && h.range == current && !(skip && current.is_empty()))
                    || super::eligible(&h.range, *self.cursor, forward, skip)
            };
            let chosen = if forward {
                hits.iter().position(ok)
            } else {
                hits.iter().rposition(ok)
            };
            ensure!(
                hits.len() <= LIMIT || chosen.is_some_and(|i| i < LIMIT),
                tr!(
                    "検索範囲が 2,000 件の上限を超えました",
                    "Search exceeds the limit of 2,000 matches",
                    "搜索范围超出 2,000 项的上限",
                    "검색 범위가 2,000개 한도를 넘었습니다"
                )
            );
            let at = chosen.context(tr!(
                "検索方向に一致が見つかりません",
                "No matches in this direction",
                "此方向上没有匹配项",
                "검색 방향에 일치하는 항목이 없습니다"
            ))?;
            hits = vec![hits.swap_remove(at)];
        }
        ensure!(
            !hits.iter().any(|h| h.ambiguous),
            tr!(
                "一致を原文の位置に対応付けられません",
                "Cannot map the match to the source",
                "无法将匹配项对应到源文本位置",
                "일치 항목을 원문 위치에 연결할 수 없습니다"
            )
        );
        let first = hits[0].range.clone();
        if replace.is_none() {
            self.zero = first.is_empty().then_some(Zero::Found);
            *self.cursor = Cursor {
                anchor: first.start,
                head: first.end,
            };
            return Ok(());
        }
        let value = hits[0].replacement.as_deref().context(tr!(
            "置換文字列がありません",
            "No replacement text",
            "没有替换文本",
            "바꿀 문자열이 없습니다"
        ))?;
        let mut after = first.start + value.len();
        let edits = if let Some((d, col)) = spec.column {
            let edits = column_edits(&self.text, d, col, &hits)?;
            if let Some((r, encoded)) = edits.first() {
                if all {
                    after = r.start + encoded.len();
                } else {
                    // Newly quoted fields double quotes in the original
                    // prefix too, not just those in the replacement.
                    if encoded.starts_with('"') && !self.text[r.clone()].starts_with('"') {
                        after += 1 + self.text[r.start..first.start].matches('"').count();
                    }
                    after += value.matches('"').count();
                }
            } else {
                after = first.end;
            }
            edits
        } else {
            hits.into_iter()
                .map(|h| {
                    Ok((
                        h.range,
                        h.replacement.context(tr!(
                            "置換文字列がありません",
                            "No replacement text",
                            "没有替换文本",
                            "바꿀 문자열이 없습니다"
                        ))?,
                    ))
                })
                .collect::<Result<_>>()?
        };
        self.zero = first.is_empty().then_some(Zero::Replaced);
        self.apply(edits, collapsed(after))
    }

    fn step(&mut self, step: &Step) -> Result<()> {
        self.check()?;
        if !matches!(
            step,
            Step::Move {
                motion: Motion::Up | Motion::Down,
                ..
            }
        ) {
            self.goal = None;
        }
        if !matches!(step, Step::Find { .. } | Step::Replace { .. }) {
            self.zero = None;
        }
        let mut r = selected(*self.cursor);
        match step {
            Step::Text(value) => {
                let end = r.start + value.len();
                self.apply(vec![(r, value.clone())], collapsed(end))?;
            }
            Step::DeleteSelection => {
                ensure!(
                    !r.is_empty(),
                    tr!(
                        "切り取る範囲が選択されていません",
                        "Select a range to cut",
                        "请选择要剪切的范围",
                        "잘라낼 범위를 선택하세요"
                    )
                );
                let at = r.start;
                self.apply(vec![(r, String::new())], collapsed(at))?;
            }
            Step::Delete { backward } => {
                if r.is_empty() {
                    let next = adjacent(&self.text, r.start, !backward)?;
                    r = r.start.min(next)..r.end.max(next);
                }
                let after = r.start;
                self.apply(vec![(r, String::new())], collapsed(after))?;
            }
            Step::Move { motion, extend } => {
                let to = self.tabs.move_to(
                    &self.text,
                    *self.cursor,
                    *motion,
                    *extend,
                    &mut self.goal,
                )?;
                if !extend {
                    self.cursor.anchor = to;
                }
                self.cursor.head = to;
            }
            Step::SelectAll => {
                *self.cursor = Cursor {
                    anchor: 0,
                    head: self.text.len(),
                }
            }
            Step::Cell {
                delimiter,
                rows,
                column,
                value,
            } => self.cell(*delimiter, *rows, *column, Some(value))?,
            Step::SelectCell {
                delimiter,
                rows,
                column,
            } => self.cell(*delimiter, *rows, *column, None)?,
            Step::Find { query, forward } => self.search(query, *forward, None, false)?,
            Step::Replace { query, value, all } => self.search(query, true, Some(value), *all)?,
        }
        Ok(())
    }
}

pub fn play(
    doc: &mut Document,
    selection: &mut Cursor,
    steps: &[Step],
    repeat: Repeat,
    delimiter: Option<char>,
    stop: &AtomicBool,
) -> Report {
    play_with_tabs(
        doc,
        selection,
        steps,
        repeat,
        delimiter,
        stop,
        Tabs::default(),
    )
}

pub(super) fn play_with_tabs(
    doc: &mut Document,
    selection: &mut Cursor,
    steps: &[Step],
    repeat: Repeat,
    delimiter: Option<char>,
    stop: &AtomicBool,
    tabs: Tabs,
) -> Report {
    let mut completed = 0;
    let result = (|| -> Result<()> {
        validate(steps)?;
        ensure!(
            doc.complete(),
            tr!(
                "読み込み完了後に再生してください",
                "Wait for loading to finish before playback",
                "请在加载完成后回放",
                "불러오기가 끝난 후 재생하세요"
            )
        );
        ensure!(
            doc.buffer().len() <= MAX_BYTES,
            tr!(
                "マクロの対象文書は 8 MiB までです",
                "Macros support documents up to 8 MiB",
                "宏操作的文档大小上限为 8 MiB",
                "매크로 대상 문서는 최대 8 MiB입니다"
            )
        );
        ensure!(
            doc.buffer().is_char_boundary(selection.anchor)
                && doc.buffer().is_char_boundary(selection.head),
            tr!(
                "選択範囲が不正です",
                "Invalid selection",
                "选择范围无效",
                "선택 범위가 올바르지 않습니다"
            )
        );
        ensure!(
            repeat != Repeat::Count(0),
            tr!(
                "正の再生回数を指定してください",
                "Enter a positive playback count",
                "回放次数必须为正数",
                "재생 횟수는 양수로 지정하세요"
            )
        );
        let mut player = Player {
            text: doc.text(),
            doc,
            cursor: selection,
            delimiter,
            stop,
            goal: None,
            tabs,
            zero: None,
            query: None,
            edits_left: MAX_ACTIONS,
            bytes_left: 64 * 1024 * 1024,
        };
        let mut actions = 0;
        loop {
            player.check()?;
            // Remaining input shrinks when we traverse or consume original
            // bytes. Typing at the same target grows length and head equally.
            let before = player.text.len() - player.cursor.head;
            if repeat == Repeat::End && before == 0 {
                break;
            }
            for step in steps {
                ensure!(
                    actions < MAX_ACTIONS,
                    tr!(
                        "マクロの操作数が上限に達しました",
                        "Macro action limit reached",
                        "宏操作数已达上限",
                        "매크로 작업 수가 한도에 도달했습니다"
                    )
                );
                player.step(step)?;
                actions += 1;
            }
            completed += 1;
            match repeat {
                Repeat::Count(n) if completed == n => break,
                Repeat::End => ensure!(
                    player.text.len() - player.cursor.head < before,
                    tr!(
                        "対象位置が前進しないため停止しました",
                        "Stopped because the target position did not advance",
                        "目标位置未前进，已停止",
                        "대상 위치가 앞으로 이동하지 않아 중단했습니다"
                    )
                ),
                _ => {}
            }
        }
        Ok(())
    })();
    Report {
        completed,
        reason: result.err().map_or_else(
            || tr!("完了", "Done", "已完成", "완료").into(),
            |e| e.to_string(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::Options;

    static RUN: AtomicBool = AtomicBool::new(false);

    fn motion(motion: Motion) -> Step {
        Step::Move {
            motion,
            extend: false,
        }
    }

    fn query(pattern: &str) -> Search {
        Search {
            pattern: pattern.into(),
            options: Options {
                regex: true,
                ..Options::default()
            },
            column: None,
        }
    }

    fn run(text: &str, at: usize, steps: &[Step], repeat: Repeat) -> (String, Cursor, Report) {
        let mut doc = Document::new(text);
        let mut cur = collapsed(at);
        let report = play(&mut doc, &mut cur, steps, repeat, Some(','), &RUN);
        (doc.text(), cur, report)
    }

    #[test]
    fn counted_insertion_is_allowed_but_growth_alone_is_not_progress() {
        let insert = [Step::Text("麦".into())];
        let (text, cursor, report) = run("abc", 0, &insert, Repeat::Count(3));
        assert_eq!(text, "麦麦麦abc");
        assert_eq!(cursor, collapsed(9));
        assert_eq!(report.completed, 3);
        assert_eq!(report.reason, "完了");
        let (text, cursor, report) = run("abc", 0, &insert, Repeat::End);
        assert_eq!(text, "麦abc");
        assert_eq!(cursor, collapsed(3));
        assert_eq!(report.completed, 1);
        assert!(report.reason.contains("前進"));
        let (_, _, report) = run(
            "abc",
            0,
            &[motion(Motion::Right), motion(Motion::Left)],
            Repeat::End,
        );
        assert_eq!(report.completed, 1);
        assert!(report.reason.contains("前進"));
    }

    #[test]
    fn end_and_deletion_consume_whole_graphemes_including_crlf() {
        let text = "か\u{3099}👨‍👩‍👧‍👦\r\n終";
        let (out, cursor, report) = run(
            text,
            0,
            &[motion(Motion::Right), Step::Text("!".into())],
            Repeat::End,
        );
        assert_eq!(out, "か\u{3099}!👨‍👩‍👧‍👦!\r\n!終!");
        assert_eq!(cursor, collapsed(out.len()));
        assert_eq!(report.completed, 4);
        let (out, _, report) = run(text, 0, &[Step::Delete { backward: false }], Repeat::End);
        assert_eq!(out, "");
        assert_eq!(report.completed, 4);
        let (out, _, report) = run(
            text,
            text.len(),
            &[Step::Delete { backward: true }],
            Repeat::Count(3),
        );
        assert_eq!(out, "か\u{3099}");
        assert_eq!(report.completed, 3);
    }

    #[test]
    fn recording_and_playback_use_the_same_active_tab_stops() {
        let text = "a\t\n0123456789";
        for width in [2, 4, 8] {
            let tabs = Tabs::new(width);
            let cursor = collapsed(2);
            let at = tabs
                .move_to(text, cursor, Motion::Down, false, &mut None)
                .unwrap();
            assert_eq!(at, 3 + width);
            let mut doc = Document::new(text);
            let mut player = crate::macros::Playback::new(&doc, cursor).with_tabs(tabs);
            let report = player.run(&[motion(Motion::Down)], Repeat::Count(1), None, &RUN);
            assert_eq!(report.completed, 1);
            assert_eq!(player.commit(&mut doc).unwrap(), collapsed(at));
        }
    }

    #[test]
    fn vertical_movement_preserves_the_goal_across_short_lines() {
        let steps = [
            motion(Motion::Down),
            motion(Motion::Down),
            Step::Move {
                motion: Motion::End,
                extend: true,
            },
            Step::Text("!".into()),
        ];
        let (text, _, report) = run("a\tb\r\nx\r麦穂末", 2, &steps, Repeat::Count(1));
        assert_eq!(text, "a\tb\r\nx\r麦穂!");
        assert_eq!(report.completed, 1);
    }

    #[test]
    fn search_uses_original_context_does_not_wrap_and_keeps_completed_commands() {
        let q = query(r"^(\d+)");
        let steps = [
            Step::Find {
                query: q.clone(),
                forward: true,
            },
            Step::Replace {
                query: q,
                value: "[$1]".into(),
                all: false,
            },
        ];
        let (text, cursor, report) = run("012\n34\n56", 1, &steps, Repeat::Count(3));
        assert_eq!(text, "012\n[34]\n[56]");
        assert_eq!(cursor, collapsed(text.len()));
        assert_eq!(report.completed, 2);
        assert!(report.reason.contains("一致"));
        let steps = [
            Step::Text("先".into()),
            Step::Find {
                query: query("x"),
                forward: false,
            },
            Step::SelectAll,
        ];
        let (text, cursor, report) = run("x", 0, &steps, Repeat::Count(1));
        assert_eq!(text, "先x");
        assert_eq!(cursor, collapsed(3));
        assert_eq!(report.completed, 0);
    }

    #[test]
    fn consecutive_zero_width_replacements_skip_the_shifted_boundary() {
        let q = query("(?:)");
        let steps = [
            Step::Find {
                query: q.clone(),
                forward: true,
            },
            Step::Replace {
                query: q,
                value: "*".into(),
                all: false,
            },
        ];
        let (text, cursor, report) = run("麦b", 0, &steps, Repeat::Count(4));
        assert_eq!(text, "*麦*b*");
        assert_eq!(cursor, collapsed(text.len()));
        assert_eq!(report.completed, 3);
        assert!(report.reason.contains("一致"));
    }

    #[test]
    fn cell_steps_use_logical_rows_and_preserve_quoting_and_stop_at_missing_fields() {
        let original = "0,\"a\nb\"\r\n1,c\r\n2";
        assert_eq!(record_at(original, ',', 5).unwrap(), 0);
        let edit = Step::Cell {
            delimiter: ',',
            rows: 1,
            column: 1,
            value: "麦,穂".into(),
        };
        let (out, cursor, report) = run(original, 5, std::slice::from_ref(&edit), Repeat::Count(2));
        assert_eq!(out, "0,\"a\nb\"\r\n1,\"麦,穂\"\r\n2");
        assert_eq!(&out[selected(cursor)], "\"麦,穂\"");
        assert_eq!(report.completed, 1);
        assert!(report.reason.contains("範囲外"));
        let mut unchanged = Document::new(original);
        let mut cur = collapsed(5);
        let report = play(
            &mut unchanged,
            &mut cur,
            &[edit],
            Repeat::Count(1),
            Some('\t'),
            &RUN,
        );
        assert_eq!(report.completed, 0);
        assert_eq!(unchanged.text(), original);
        assert!(report.reason.contains("種類"));
    }

    #[test]
    fn column_replacement_accounts_for_newly_doubled_quotes_before_the_match() {
        let mut q = query("B");
        q.column = Some((',', 1));
        let step = Step::Replace {
            query: q,
            value: "麦".into(),
            all: false,
        };
        let (out, cursor, report) = run("B,a\"qB", 0, &[step], Repeat::Count(1));
        assert_eq!(report.completed, 1);
        assert_eq!(out, "B,\"a\"\"q麦\"");
        assert_eq!(cursor, collapsed(out.len() - 1));
    }

    #[test]
    fn reject_invalid_or_incomplete_input_cancel_and_truncated_replace_all() {
        let step = Step::Replace {
            query: query("X"),
            value: "Y".into(),
            all: true,
        };
        let original = "X".repeat(LIMIT + 1);
        let (out, _, report) = run(&original, 0, std::slice::from_ref(&step), Repeat::Count(1));
        assert_eq!(out, original);
        assert_eq!(report.completed, 0);
        let (out, _, report) = run("X X", 3, &[step], Repeat::Count(1));
        assert_eq!(out, "Y Y");
        assert_eq!(report.completed, 1);
        let steps = [Step::Text("!".into())];
        for (at, repeat) in [(1, Repeat::Count(1)), (0, Repeat::Count(0))] {
            let (out, _, report) = run("麦", at, &steps, repeat);
            assert_eq!(report.completed, 0);
            assert_eq!(out, "麦");
        }
        let mut doc = Document::streaming();
        doc.receive(0, b"read", false).unwrap();
        let mut cur = collapsed(0);
        assert_eq!(
            play(&mut doc, &mut cur, &steps, Repeat::End, None, &RUN).completed,
            0
        );
        doc.receive(4, b"", true).unwrap();
        let report = play(
            &mut doc,
            &mut cur,
            &steps,
            Repeat::Count(3),
            None,
            &AtomicBool::new(true),
        );
        assert!(report.reason.contains("中止"));
        assert_eq!(doc.text(), "read");
    }
}
