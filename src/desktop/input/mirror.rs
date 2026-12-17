//! Keep the inactive editor anchored to the same content after a peer edits.
use super::*;
use unicode_segmentation::GraphemeCursor;

impl Input {
    pub fn mirror_state(&self, next: &str) -> ViewState {
        let mut state = self.state();
        let Some(change) = Change::between(self.text(), next) else {
            return state;
        };
        change.selection(&mut state);
        if let Some(scroll) = &mut state.scroll {
            scroll.y = change.scroll_y(&self.rows, scroll.y, self.height);
        }
        state
    }
}

/// Hidden tabs have no measured row height. Retain their last pixel offset.
pub fn mirror_selection(old: &str, next: &str, mut state: ViewState) -> ViewState {
    if let Some(change) = Change::between(old, next) {
        change.selection(&mut state);
    }
    state
}

struct Change<'a> {
    removed: Range<usize>,
    end: usize,
    next: &'a str,
}

impl<'a> Change<'a> {
    fn between(old: &str, next: &'a str) -> Option<Self> {
        let (removed, value) = crate::difference(old, next);
        if removed.is_empty() && value.is_empty() {
            return None;
        }
        Some(Self {
            end: removed.start + value.len(),
            removed,
            next,
        })
    }

    fn map(&self, at: usize, right: bool) -> usize {
        let byte = if at < self.removed.start {
            at
        } else if at > self.removed.end {
            self.end.saturating_add(at - self.removed.end)
        } else if right {
            self.end
        } else {
            self.removed.start
        };
        // Guard a restored selection before asking the grapheme cursor.
        let byte = self.next.floor_char_boundary(byte.min(self.next.len()));
        // In particular, removing text between CR and LF joins two stops.
        let mut cursor = GraphemeCursor::new(byte, self.next.len(), true);
        if cursor.is_boundary(self.next, 0) == Ok(true) {
            byte
        } else if right {
            cursor
                .next_boundary(self.next, 0)
                .ok()
                .flatten()
                .unwrap_or(self.next.len())
        } else {
            cursor
                .prev_boundary(self.next, 0)
                .ok()
                .flatten()
                .unwrap_or(0)
        }
    }

    fn selection(&self, state: &mut ViewState) {
        let range = ordered(state.anchor, state.head);
        // Keep insertions at either edge outside the selection. Collapse a
        // replaced selection rather than selecting the other view's new text.
        let before =
            range.is_empty() && !self.removed.is_empty() && range.start == self.removed.start;
        let left = self.map(range.start, !before);
        let right = self.map(range.end, false).max(left);
        (state.anchor, state.head) = if state.head < state.anchor {
            (right, left)
        } else {
            (left, right)
        };
    }

    fn scroll_y(&self, rows: &[Range<usize>], y: Pixels, height: Pixels) -> Pixels {
        let first = (y / height).floor() as usize;
        let Some(top) = rows.get(first) else {
            return y;
        };
        if top.start < self.removed.start {
            return y;
        }
        // Reflow only the lines touched by the change. Start before a
        // possible CR/LF join, including any preceding wrap of this line.
        let mut base = rows.partition_point(|r| r.end < self.removed.start.saturating_sub(1));
        base = base.min(first);
        while base > 0 && rows[base - 1].end == rows[base].start {
            base -= 1;
        }
        let start = rows[base].start;
        let suffix = &self.next[self.end..];
        let rest = suffix.find(['\r', '\n']).map_or(suffix.len(), |at| {
            at + if suffix[at..].starts_with("\r\n") {
                2
            } else {
                1
            }
        });
        let stop = self.end + rest;
        let old_stop = self.removed.end + rest;
        let (new_rows, _) = lines(&self.next[start..stop], Tabs::default());
        let next = if top.start > old_stop {
            let previous = rows.partition_point(|r| r.start <= old_stop);
            base + new_rows.len() + (first - previous)
        } else {
            let anchor = self
                .map(
                    top.start,
                    self.removed.is_empty() || top.start > self.removed.start,
                )
                .saturating_sub(start);
            base + new_rows
                .partition_point(|r| r.start <= anchor)
                .saturating_sub(1)
        };
        height * next + (y - height * first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mapped(old: &str, new: &str, anchor: usize, head: usize) -> (usize, usize) {
        let result = mirror_selection(old, new, ViewState::select(anchor, head));
        (result.anchor, result.head)
    }

    #[test]
    fn outside_insertions_preserve_reversed_selection() {
        let old = "冬麦秋";
        assert_eq!(mapped(old, "冬🌾麦秋", 6, 3), (10, 7));
        assert_eq!(mapped(old, "冬麦🌾秋", 6, 3), (6, 3));
        assert_eq!(mapped(old, "冬🌾麦秋", 9, 3), (13, 7));
        assert_eq!(mapped(old, "冬麦🌾秋", 9, 3), (13, 3));
        assert_eq!(mapped(old, "冬麦🌾秋", 6, 6), (10, 10));
        assert_eq!(mapped(old, old, 6, 3), (6, 3));
    }

    #[test]
    fn replacement_only_selects_surviving_edges() {
        let (old, new) = ("abcdef", "ab麦f");
        assert_eq!(mapped(old, new, 0, 4), (0, 2));
        assert_eq!(mapped(old, new, 6, 4), (6, 5));
        assert_eq!(mapped(old, new, 5, 2), (5, 5));
        assert_eq!(mapped(old, new, 2, 2), (2, 2));
        assert_eq!(mapped(old, new, 3, 3), (5, 5));
        assert_eq!(mapped(old, new, 0, 6), (0, 6));
        assert_eq!(mapped(old, "", 6, 0), (0, 0));
    }

    #[test]
    fn joined_clusters_have_no_intermediate_stop() {
        assert_eq!(mapped("麦", "麦秋", usize::MAX, 1), (6, 0));
        assert_eq!(mapped("a\rx\nb", "a\r\nb", 3, 3), (3, 3));
        assert_eq!(mapped("a\rx\nb", "a\r\nb", 2, 2), (1, 1));
        assert_eq!(mapped("a\rx\nb", "a\r\nb", 2, 3), (3, 3));
        assert_eq!(mapped("🌾X", "🌾\u{FE0F}X", 0, 4), (0, 0));
        let emoji = "👩\u{200d}💻";
        assert_eq!(mapped("👩💻", emoji, 4, 4), (emoji.len(), emoji.len()));
    }

    #[test]
    fn visual_row_follows_inserted_and_removed_lines() {
        let long = "あ".repeat(3500);
        for (left, right) in [
            ("", "abc\r\n"),
            ("\r", "\r\n"),
            ("\n", "\r\n"),
            ("\rx\n", "\r\n"),
            ("a", "b\n\nc"),
            ("a", &long),
        ] {
            let text = |s: &str| format!("先頭\r\n一\n二\r{s}\n三\n{long}後\r\n末尾\r");
            let a = text(left);
            let b = text(right);
            for (old, new) in [(&a, &b), (&b, &a)] {
                let Some(change) = Change::between(old, new) else {
                    continue;
                };
                let (rows, _) = lines(old, Tabs::default());
                let (other, _) = lines(new, Tabs::default());
                let height = px(21.);
                for (n, row) in rows.iter().enumerate() {
                    let after =
                        mirror_selection(old, new, ViewState::select(row.start, row.start)).head;
                    let expected = other.partition_point(|r| r.start <= after) - 1;
                    assert_eq!(
                        change.scroll_y(&rows, height * n + px(3.), height),
                        height * expected + px(3.),
                        "row {n}, {:?} to {}",
                        change.removed,
                        change.end
                    );
                }
            }
        }
    }
}
