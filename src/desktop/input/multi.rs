//! Multi-selection operations on one immutable UTF-8 revision. All input
//! offsets refer to the original text; output carets refer to the result.
use nisaba::macros::Tabs;
use std::{cmp::Reverse, ops::Range};
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Span {
    pub anchor: usize,
    pub head: usize,
    // A partly selected tab is included in the byte range. These columns
    // remain on the left and right regardless of the selection direction.
    pub before: usize,
    pub after: usize,
    // Virtual columns past the end of a short line.
    pub pad: usize,
    pub(super) tabs: Tabs,
}

impl Span {
    pub fn new(anchor: usize, head: usize) -> Self {
        Self {
            anchor,
            head,
            ..Self::default()
        }
    }

    pub fn range(self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    pub(super) fn tab_caret(self, text: &str) -> bool {
        let r = self.range();
        (self.before > 0 || self.after > 0)
            && text.get(r.clone()) == Some("\t")
            && self.before.checked_add(self.after) == Some(tab_width(text, r.start, self.tabs))
    }

    // Keep the selected byte range and project the two inner edges onto the
    // newly expanded spaces. A rectangle caret must stay zero-width.
    pub(super) fn retab(&mut self, text: &str, tabs: Tabs) {
        if self.tabs == tabs || (self.before == 0 && self.after == 0) || !self.valid(text) {
            return;
        }
        let range = self.range();
        let caret = self.tab_caret(text);
        let scale = |n: usize, at| n * tab_width(text, at, tabs) / tab_width(text, at, self.tabs);
        if self.before > 0 {
            self.before = scale(self.before, range.start);
        }
        if caret {
            self.after = tab_width(text, range.start, tabs) - self.before;
        } else if self.after > 0 {
            self.after = scale(self.after, range.end - 1);
        }
        self.tabs = tabs;
    }

    fn valid(self, text: &str) -> bool {
        let r = self.range();
        let Some(selected) = text.get(r.clone()) else {
            return false;
        };
        if !boundary(text, r.start) || !boundary(text, r.end) {
            return false;
        }
        if self.pad > 0
            && (!r.is_empty() || !(r.end == text.len() || text[r.end..].starts_with(['\r', '\n'])))
        {
            return false;
        }
        if self.before > 0
            && (!selected.starts_with('\t') || self.before > tab_width(text, r.start, self.tabs))
        {
            return false;
        }
        if self.after > 0
            && (!selected.ends_with('\t') || self.after > tab_width(text, r.end - 1, self.tabs))
        {
            return false;
        }
        selected != "\t" || self.before + self.after <= tab_width(text, r.start, self.tabs)
    }
}

fn boundary(text: &str, at: usize) -> bool {
    GraphemeCursor::new(at, text.len(), true).is_boundary(text, 0) == Ok(true)
}

fn tab_width(text: &str, at: usize, tabs: Tabs) -> usize {
    let start = text[..at].rfind(['\r', '\n']).map_or(0, |i| i + 1);
    let col = text[start..at]
        .graphemes(true)
        .fold(0, |c, g| tabs.advance(c, g));
    tabs.advance(col, "\t") - col
}

pub fn normalize(mut spans: Vec<Span>) -> Vec<Span> {
    // Longest first at equal starts, so a caret inside a selection is absorbed.
    spans.sort_by_key(|s| (s.range().start, Reverse(s.range().end), s.pad));
    let mut result = Vec::<Span>::with_capacity(spans.len());
    for span in spans {
        let r = span.range();
        if let Some(prev) = result.last_mut() {
            let p = prev.range();
            if r.start < p.end
                || (r.start == p.end && r.is_empty() && (p.is_empty() || span.pad == 0))
            {
                if r.is_empty() {
                    continue;
                }
                if r.start == p.start {
                    prev.before = prev.before.min(span.before);
                }
                if r.end == p.end {
                    prev.after = prev.after.min(span.after);
                } else if r.end > p.end {
                    prev.after = span.after;
                    if span.after > 0 {
                        prev.tabs = span.tabs;
                    }
                    if prev.anchor > prev.head {
                        prev.anchor = r.end;
                    } else {
                        prev.head = r.end;
                    }
                }
                continue;
            }
        }
        result.push(span);
    }
    result
}

pub fn copy(text: &str, spans: &[Span], newline: &str) -> String {
    let mut out = String::new();
    for (i, &span) in spans.iter().enumerate() {
        if i != 0 {
            out.push_str(newline);
        }
        if !span.valid(text) {
            continue;
        }
        let mut r = span.range();
        if span.before == 0 && span.after == 0 {
            out.push_str(&text[r]);
            continue;
        }
        if r.len() == 1 {
            let n = tab_width(text, r.start, span.tabs) - span.before - span.after;
            out.extend(std::iter::repeat_n(' ', n));
            continue;
        }
        if span.before > 0 {
            let n = tab_width(text, r.start, span.tabs) - span.before;
            out.extend(std::iter::repeat_n(' ', n));
            r.start += 1;
        }
        if span.after > 0 {
            r.end -= 1;
        }
        out.push_str(&text[r.clone()]);
        if span.after > 0 {
            let n = tab_width(text, r.end, span.tabs) - span.after;
            out.extend(std::iter::repeat_n(' ', n));
        }
    }
    out
}

pub fn split_paste(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut start = 0;
    for (i, ch) in text.match_indices(['\r', '\n']) {
        if i < start {
            continue;
        }
        lines.push(&text[start..i]);
        start = i + 1;
        if ch == "\r" && text[start..].starts_with('\n') {
            start += 1;
        }
    }
    lines.push(&text[start..]);
    lines
}

/// Use a single forward pass so earlier insertions never invalidate later
/// source ranges. A stale range or ambiguous paste cancels the entire edit.
pub fn replace(text: &str, spans: &[Span], values: &[&str]) -> (String, Vec<Span>) {
    let unchanged = || (text.to_owned(), spans.to_vec());
    if values.len() != 1 && values.len() != spans.len() {
        return unchanged();
    }
    let mut out = String::with_capacity(text.len());
    let mut carets = Vec::with_capacity(spans.len());
    let mut from = 0;
    for (i, &s) in spans.iter().enumerate() {
        let r = s.range();
        if r.start < from || !s.valid(text) {
            return unchanged();
        }
        let value = if values.len() == 1 {
            values[0]
        } else {
            values[i]
        };
        out.push_str(&text[from..r.start]);
        from = r.end;
        if value.is_empty() && (r.is_empty() || s.tab_caret(text)) {
            // Copy/cut of a zero-width rectangle must not expand a tab or pad.
            let start = out.len();
            out.push_str(&text[r]);
            carets.push(Span {
                anchor: start,
                head: out.len(),
                ..s
            });
            continue;
        }
        if out.try_reserve(s.pad).is_err() {
            return unchanged();
        }
        out.extend(std::iter::repeat_n(' ', s.pad));
        out.extend(std::iter::repeat_n(' ', s.before));
        out.push_str(value);
        carets.push(Span::new(out.len(), out.len()));
        out.extend(std::iter::repeat_n(' ', s.after));
    }
    out.push_str(&text[from..]);
    // A replacement can join two clusters (notably CR and LF).
    for caret in &mut carets {
        if caret.head == caret.anchor && !boundary(&out, caret.head) {
            let mut cursor = GraphemeCursor::new(caret.head, out.len(), true);
            if let Ok(Some(next)) = cursor.next_boundary(&out, 0) {
                *caret = Span::new(next, next);
            }
        }
    }
    (out, normalize(carets))
}

pub fn erase(text: &str, spans: &[Span], right: bool) -> (String, Vec<Span>) {
    let mut ranges = normalize(spans.to_vec());
    for s in &mut ranges {
        if !s.valid(text) {
            return (text.to_owned(), spans.to_vec());
        }
        if s.pad > 0 {
            if !right {
                s.pad -= 1;
            }
            continue;
        }
        if s.tab_caret(text) {
            if right && s.after > 0 {
                s.after -= 1;
                continue;
            }
            if !right && s.before > 0 {
                s.before -= 1;
                continue;
            }
            let at = if right {
                s.range().end
            } else {
                s.range().start
            };
            *s = Span::new(at, at);
        }
        if s.anchor == s.head {
            let mut cursor = GraphemeCursor::new(s.head, text.len(), true);
            let next = if right {
                cursor.next_boundary(text, 0)
            } else {
                cursor.prev_boundary(text, 0)
            };
            if let Ok(Some(at)) = next {
                s.head = at;
            }
        }
    }
    replace(text, &normalize(ranges), &[""])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caret(at: usize) -> Span {
        Span::new(at, at)
    }

    fn part(start: usize, before: usize, after: usize) -> Span {
        Span {
            before,
            after,
            ..Span::new(start, start + 1)
        }
    }

    #[test]
    fn merge_overlaps_and_duplicates_but_keep_adjacent_selections_distinct() {
        let spans = normalize(vec![
            caret(8),
            Span::new(4, 6),
            Span::new(3, 1),
            caret(2),
            Span::new(2, 4),
            caret(8),
        ]);
        assert_eq!(spans, [Span::new(4, 1), Span::new(4, 6), caret(8)]);
        let (text, after) = replace("01234567", &spans, &["麦"]);
        assert_eq!(text, "0麦麦67麦");
        assert_eq!(after, [caret(4), caret(7), caret(12)]);
        assert_eq!(
            normalize(vec![part(1, 1, 1), part(1, 2, 0)]),
            [part(1, 1, 0)]
        );
    }

    #[test]
    fn rectangular_copy_and_input_expand_only_partial_tabs_and_virtual_padding() {
        let text = "A\tQ\t\r\nZ\r\n🌾!";
        let spans = [part(1, 1, 1), Span { pad: 2, ..caret(7) }, Span::new(13, 9)];
        assert_eq!(copy(text, &spans, "\r\n"), " \r\n\r\n🌾");
        let (out, after) = replace(text, &spans, &["麦"]);
        assert_eq!(out, "A 麦 Q\t\r\nZ  麦\r\n麦!");
        assert_eq!(after, [caret(5), caret(16), caret(21)]);
        let (cut, _) = replace(text, &spans, &[""]);
        assert_eq!(cut, "A  Q\t\r\nZ\r\n!");
        let paste = split_paste("1\r\n2\n");
        assert_eq!(replace(text, &spans, &paste).0, "A 1 Q\t\r\nZ  2\r\n!");
    }

    #[test]
    fn changing_tabs_preserves_rectangle_carets_and_partial_coverage() {
        let mut range = part(0, 1, 1);
        let mut caret = part(0, 3, 1);
        range.retab("\t", Tabs::new(8));
        caret.retab("\t", Tabs::new(8));
        assert_eq!(copy("\t", &[range], ""), "    ");
        assert_eq!(replace("\t", &[range], &["!"]).0, "  !  ");
        assert!(caret.tab_caret("\t"));
        assert_eq!(replace("\t", &[caret], &["!"]).0, "      !  ");
        caret.retab("\t", Tabs::new(2));
        assert!(caret.tab_caret("\t"));
        assert_eq!(replace("\t", &[caret], &["!"]).0, " ! ");
        assert_eq!(erase("\t", &[caret], false).0, " ");
        let mut wide = part(0, 1, 0);
        wide.tabs = Tabs::new(8);
        assert_eq!(copy("\t", &[wide], ""), "       ");
    }

    #[test]
    fn copy_keeps_full_tabs_between_partial_ends_and_uses_display_width() {
        let text = "麦\tX\tY\t!";
        let range = Span {
            before: 1,
            after: 2,
            ..Span::new(8, 3)
        };
        assert_eq!(copy(text, &[range], "\n"), " X\tY ");
        assert_eq!(
            replace(text, &[range], &["Z"]),
            ("麦 Z  !".into(), vec![caret(5)])
        );
        assert_eq!(split_paste("\rA\n\r\nB\r"), ["", "A", "", "B", ""]);
        assert_eq!(split_paste(""), [""]);
    }

    #[test]
    fn zero_width_tab_and_virtual_carets_do_not_change_text_on_copy_or_cut() {
        let text = "\t!\nX";
        let spans = [part(0, 2, 2), Span { pad: 3, ..caret(4) }];
        assert_eq!(copy(text, &spans, "\n"), "\n");
        assert_eq!(replace(text, &spans, &[""]), (text.into(), spans.to_vec()));
        let (right, carets) = erase(text, &spans, true);
        assert_eq!(right, "   !\nX");
        assert_eq!(carets, [caret(2), Span { pad: 3, ..caret(6) }]);
        let (left, carets) = erase(text, &spans, false);
        assert_eq!(left, right);
        assert_eq!(carets, [caret(1), Span { pad: 2, ..caret(6) }]);
    }

    #[test]
    fn delete_and_backspace_respect_combining_marks_emoji_and_crlf() {
        let a = "か\u{3099}";
        let b = "👨‍👩‍👧‍👦";
        let text = format!("{a}{b}\r\n!");
        let end = a.len() + b.len();
        let delete = [caret(0), caret(a.len()), caret(end)];
        let backspace = [caret(a.len()), caret(end), caret(end + 2)];
        for (spans, right) in [(delete, true), (backspace, false)] {
            assert_eq!(erase(&text, &spans, right), ("!".into(), vec![caret(0)]));
        }
        assert_eq!(
            erase("\rX\n", &[caret(1)], true),
            ("\r\n".into(), vec![caret(2)])
        );
    }

    #[test]
    fn stale_positions_and_mismatched_values_leave_all_text_intact() {
        let text = "a麦か\u{3099}";
        for invalid in [caret(2), caret(7), caret(usize::MAX), part(0, 1, 1)] {
            let spans = [caret(0), invalid];
            assert_eq!(replace(text, &spans, &["x"]).0, text);
            assert_eq!(erase(text, &spans, true).0, text);
        }
        assert_eq!(
            replace(text, &[caret(0), caret(1)], &["x", "y", "z"]).0,
            text
        );
    }
}
