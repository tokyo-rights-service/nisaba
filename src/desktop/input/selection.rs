//! Primary selection for the platform, plus document-ordered edit targets.
//! All targets refer to the same committed revision, even during IME preedit.
use super::*;
use multi::Span;

pub(super) enum Drag {
    Normal,
    Add(Vec<Span>, usize),
    Box { row: usize, x: Pixels },
}

impl Draft {
    pub(super) fn retab(&mut self, tabs: Tabs) {
        let text = self.ime.as_ref().map_or(&self.text, |ime| &ime.original);
        for span in &mut self.spans {
            span.retab(text, tabs);
        }
    }

    pub(super) fn head_column(&self, column: usize) -> usize {
        let Some(main) = self.spans.get(self.primary_index()) else {
            return column;
        };
        if main.anchor < main.head {
            column.saturating_sub(main.after)
        } else {
            column + main.before + main.pad
        }
    }

    fn targets(&self) -> Vec<Span> {
        if self.spans.is_empty() {
            vec![Span::new(self.anchor, self.head)]
        } else {
            self.spans.clone()
        }
    }

    fn has_selection(&self) -> bool {
        self.spans
            .iter()
            .any(|s| !s.range().is_empty() && !s.tab_caret(&self.text))
    }

    fn primary_index(&self) -> usize {
        self.spans
            .iter()
            .position(|s| s.head == self.head && s.anchor == self.anchor)
            .unwrap_or_default()
    }

    fn select_many(&mut self, spans: Vec<Span>, primary: usize) {
        self.rectangle = false;
        let spans = multi::normalize(spans);
        let Some(main) = spans
            .iter()
            .find(|s| s.head == primary)
            .or_else(|| spans.iter().find(|s| s.range().contains(&primary)))
            .or_else(|| spans.last())
        else {
            return;
        };
        self.head = main.head;
        self.anchor = main.anchor;
        self.spans = if spans.len() == 1 && *main == Span::new(main.anchor, main.head) {
            Vec::new()
        } else {
            spans
        };
    }

    fn apply_many(&mut self, (text, spans): (String, Vec<Span>)) -> bool {
        let primary = spans
            .get(self.primary_index())
            .or_else(|| spans.last())
            .map_or(0, |s| s.head);
        let changed = text != self.text;
        self.text = text;
        self.select_many(spans, primary);
        changed
    }

    pub(super) fn replace_many(&mut self, values: &[&str]) -> bool {
        self.apply_many(multi::replace(&self.text, &self.spans, values))
    }

    // The IME may revise the marked string many times. Only the final
    // replacement of the original primary selection is broadcast.
    pub(super) fn finish_ime(&mut self, ime: Composition) -> bool {
        if !self.spans.is_empty() {
            let old = ordered(ime.anchor, ime.head);
            if ime.broadcast
                && let Some(committed) = self
                    .text
                    .strip_prefix(&ime.original[..old.start])
                    .and_then(|s| s.strip_suffix(&ime.original[old.end..]))
            {
                let value = committed.to_owned();
                self.text = ime.original;
                self.anchor = ime.anchor;
                self.head = ime.head;
                return self.replace_many(&[&value]);
            }
            // A platform replacement outside the primary selection has no
            // unambiguous equivalent at the other carets.
            self.spans.clear();
        }
        self.text != ime.original
    }
}

// Edge positions are measured in the shaped row. Only the expanded ASCII
// spaces of a tab can have intermediate positions inside a grapheme.
#[derive(Default)]
struct Edge {
    byte: usize,
    inside: usize,
    remaining: usize,
    pad: usize,
}

impl Line {
    fn edge(&self, x: Pixels, text: &str, space: Pixels) -> Edge {
        let stop = self
            .stops
            .partition_point(|&(_, to)| self.shaped.x_for_index(to) <= x)
            .saturating_sub(1);
        let (byte, off) = self.stops[stop];
        let byte = self.range.start + byte;
        if let Some(&(_, end)) = self.stops.get(stop + 1)
            && text.as_bytes().get(byte) == Some(&b'\t')
        {
            let index = (off..=end)
                .min_by_key(|&i| (self.shaped.x_for_index(i) - x).abs())
                .unwrap();
            if index > off && index < end {
                return Edge {
                    byte,
                    inside: index - off,
                    remaining: end - index,
                    pad: 0,
                };
            }
        }
        let pad =
            if self.range.end < text.len() && !text[self.range.end..].starts_with(['\r', '\n']) {
                0
            } else {
                ((x - self.shaped.width).max(px(0.)) / space.max(px(1.))).round() as usize
            };
        Edge {
            byte: self.hit(x + self.origin.x),
            pad,
            ..Default::default()
        }
    }

    fn rectangle(&self, start: Pixels, end: Pixels, text: &str, space: Pixels) -> Span {
        let left = self.edge(start.min(end), text, space);
        let right = self.edge(start.max(end), text, space);
        let a = left.byte;
        let b = right.byte + usize::from(right.inside > 0);
        Span {
            anchor: if start <= end { a } else { b },
            head: if start <= end { b } else { a },
            before: left.inside,
            after: right.remaining,
            pad: left.pad,
            tabs: if left.inside > 0 || right.remaining > 0 {
                self.tabs
            } else {
                Tabs::default()
            },
        }
    }

    pub(super) fn span_bounds(&self, span: Span, height: Pixels, space: Pixels) -> Bounds<Pixels> {
        let range = span.range();
        let mut rect = self.bounds(range.clone(), height);
        if span.pad > 0 {
            rect.origin.x += space * span.pad;
        }
        // Measure partial tabs using the same shaped spaces as the hit test.
        if span.before > 0 || span.after > 0 {
            let at = |byte: usize| {
                let relative = byte.saturating_sub(self.range.start);
                self.stops[self.stops.partition_point(|&(b, _)| b <= relative) - 1].1
            };
            let before = if range.start >= self.range.start {
                span.before
            } else {
                0
            };
            let after = if range.end <= self.range.end {
                span.after
            } else {
                0
            };
            let a = self.origin.x + self.shaped.x_for_index(at(range.start) + before);
            let b = self.origin.x + self.shaped.x_for_index(at(range.end).saturating_sub(after));
            rect.origin.x = a;
            rect.size.width = (b - a).max(px(1.));
        }
        rect
    }
}

impl Input {
    pub fn selected_ranges(&self) -> Vec<Range<usize>> {
        self.draft
            .targets()
            .into_iter()
            .map(|s| s.range())
            .collect()
    }

    pub fn transfer_selection(&self) -> String {
        multi::copy(
            &self.draft.text,
            &self.draft.targets(),
            self.draft.newline(self.crlf),
        )
    }
    pub fn selection_count(&self) -> usize {
        self.draft.spans.len().max(1)
    }

    fn row_at(&self, pos: Point<Pixels>) -> usize {
        let top = self.body.unwrap().top();
        (((pos.y - top + self.scroll.y) / self.height)
            .floor()
            .max(0.) as usize)
            .min(self.rows.len() - 1)
    }

    fn intrinsic_x(&self, pos: Point<Pixels>) -> Pixels {
        let body = self.body.unwrap();
        pos.x.clamp(body.left(), body.right()) - body.left() + self.scroll.x
    }

    fn shape(&self, row: usize, w: &Window) -> Line {
        Line::new(
            &self.draft.text,
            self.rows[row].clone(),
            &self.wraps,
            &self.style,
            w,
        )
    }

    pub(super) fn begin_drag(&mut self, e: &MouseDownEvent, w: &Window, cx: &mut Context<Self>) {
        let Some(at) = self.point_to_byte(e.position) else {
            return;
        };
        self.goal_x = None;
        if self.guides.enabled() && e.modifiers.alt {
            self.dragging = Some(Drag::Box {
                row: self.row_at(e.position),
                x: self.intrinsic_x(e.position),
            });
            self.drag(e.position, w, cx);
        } else if self.guides.enabled() && e.modifiers.secondary(cx) {
            self.dragging = Some(Drag::Add(self.draft.targets(), at));
            self.drag(e.position, w, cx);
        } else {
            self.draft.spans.clear();
            self.dragging = Some(Drag::Normal);
            self.jump(at, e.modifiers.shift, w, cx);
        }
    }

    pub(super) fn drag(&mut self, pos: Point<Pixels>, w: &Window, cx: &mut Context<Self>) {
        let Some(mode) = &self.dragging else {
            return;
        };
        if self.composing() {
            return;
        }
        match mode {
            Drag::Normal => {
                if let Some(at) = self.point_to_byte(pos) {
                    self.jump(at, true, w, cx);
                }
                return;
            }
            Drag::Add(existing, anchor) => {
                let Some(at) = self.point_to_byte(pos) else {
                    return;
                };
                let mut spans = existing.clone();
                spans.push(Span::new(*anchor, at));
                self.draft.select_many(spans, at);
            }
            Drag::Box { row, x } => {
                let first = *row;
                let last = self.row_at(pos);
                let end = self.intrinsic_x(pos);
                let mut spans = Vec::new();
                let mut primary = 0;
                for i in first.min(last)..=first.max(last) {
                    let line = self.shape(i, w);
                    let span = line.rectangle(*x, end, &self.draft.text, self.space);
                    if i == last {
                        primary = span.head;
                    }
                    spans.push(span);
                }
                self.draft.select_many(spans, primary);
                // Even a one-pixel drag can straddle a grapheme midpoint.
                self.draft.rectangle =
                    (*x - end).abs() >= self.space / 2. || self.draft.has_selection();
            }
        }
        w.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    pub(super) fn extend_cursor(&mut self, down: bool, w: &Window, cx: &mut Context<Self>) {
        let row = self.cursor_row();
        let next = if down {
            (row + 1).min(self.rows.len() - 1)
        } else {
            row.saturating_sub(1)
        };
        if row == next {
            return;
        }
        let x = self
            .goal_x
            .unwrap_or_else(|| self.shape(row, w).x(self.draft.head));
        self.goal_x = Some(x);
        let at = self.shape(next, w).hit(x);
        let mut spans = self.draft.targets();
        spans.push(Span::new(at, at));
        self.draft.select_many(spans, at);
        self.reveal = true;
        w.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    pub(super) fn move_many(
        &mut self,
        key: &str,
        extend: bool,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        let main = self.draft.primary_index();
        let mut spans = self.draft.targets();
        for span in &mut spans {
            let row = self.rows.partition_point(|r| r.start <= span.head) - 1;
            let head = match key {
                "home" => self.rows[row].start,
                "end" => self.rows[row].end,
                "up" | "down" => {
                    let target = if key == "up" {
                        row.saturating_sub(1)
                    } else {
                        (row + 1).min(self.rows.len() - 1)
                    };
                    self.shape(target, w).hit(self.shape(row, w).x(span.head))
                }
                "left" if !extend && span.anchor != span.head => span.range().start,
                "right" if !extend && span.anchor != span.head => span.range().end,
                _ => adjacent(&self.draft.text, span.head, key == "right"),
            };
            *span = Span::new(if extend { span.anchor } else { head }, head);
        }
        let at = spans[main].head;
        self.draft.select_many(spans, at);
        self.reveal = true;
        w.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    pub(super) fn edit_many(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) {
        let changed = match key {
            "delete" | "backspace" if self.draft.rectangle => self.draft.replace_many(&[""]),
            "delete" | "backspace" => self.draft.apply_many(multi::erase(
                &self.draft.text,
                &self.draft.spans,
                key == "delete",
            )),
            "c" | "x" => {
                if !self.draft.has_selection() {
                    return;
                }
                let value = multi::copy(
                    &self.draft.text,
                    &self.draft.spans,
                    self.draft.newline(self.crlf),
                );
                cx.write_to_clipboard(ClipboardItem::new_string(value));
                if key == "c" {
                    return;
                }
                self.draft.replace_many(&[""])
            }
            "v" => {
                let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
                    return;
                };
                let lines = multi::split_paste(&text);
                if lines.len() > 1 && lines.len() != self.selection_count() {
                    cx.emit(PasteRequest {
                        spans: self.draft.spans.clone(),
                        lines: lines.len(),
                        text,
                    });
                    return;
                }
                self.draft.replace_many(&lines)
            }
            _ => unreachable!(),
        };
        self.edited(changed, w, cx);
    }

    pub fn paste_all(
        &mut self,
        request: &PasteRequest,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.composing() && request.spans == self.draft.spans,
            tr!(
                "選択範囲が変わりました",
                "The selection changed",
                "选区已更改",
                "선택 영역이 변경되었습니다"
            )
        );
        let changed = self.draft.replace_many(&[&request.text]);
        self.edited(changed, w, cx);
        Ok(())
    }
}

pub(super) fn adjacent(text: &str, at: usize, right: bool) -> usize {
    if right {
        at + text[at..].graphemes(true).next().map_or(0, str::len)
    } else {
        at - text[..at].graphemes(true).next_back().map_or(0, str::len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two() -> Draft {
        let mut d = Draft {
            text: "ab\ncd".into(),
            ..Default::default()
        };
        d.select_many(vec![Span::new(0, 2), Span::new(3, 5)], 2);
        d
    }

    #[test]
    fn marked_text_is_local_until_commit_and_one_undo_reverses_the_operation() -> anyhow::Result<()>
    {
        let mut tab = crate::Tab::blank();
        let original = "A\tQ\r\nX\r\n🌾";
        tab.update_page(original, ViewState::default())?;
        let mut d = Draft {
            text: original.into(),
            ..Default::default()
        };
        d.select_many(
            vec![
                Span {
                    before: 1,
                    after: 1,
                    ..Span::new(1, 2)
                },
                Span {
                    pad: 1,
                    ..Span::new(6, 6)
                },
                Span::new(8, 12),
            ],
            12,
        );
        let spans = d.spans.clone();
        d.mark(None, "か", None);
        d.mark(None, "仮", None);
        assert_eq!(d.text, "A\tQ\r\nX\r\n仮");
        d.cancel();
        assert_eq!(d.text, original);
        assert_eq!(d.spans, spans);
        d.mark(None, "むぎ", None);
        assert!(d.commit(None, "麦"));
        let result = "A 麦 Q\r\nX 麦\r\n麦";
        assert_eq!(d.text, result);
        assert_eq!(d.spans.len(), 3);
        assert!(d.ime.is_none());
        tab.update_page(&d.text, ViewState::select(d.head, d.head))?;
        tab.history(false);
        assert_eq!(tab.visible_text(), original);
        tab.history(true);
        assert_eq!(tab.visible_text(), result);
        Ok(())
    }

    #[test]
    fn tab_changes_during_composition_keep_committed_byte_ranges() {
        let mut d = Draft {
            text: "\t\n\t".into(),
            ..Default::default()
        };
        d.select_many(
            vec![
                Span {
                    before: 1,
                    after: 1,
                    ..Span::new(0, 1)
                },
                Span {
                    before: 1,
                    after: 1,
                    ..Span::new(2, 3)
                },
            ],
            1,
        );
        assert_eq!(d.head_column(4), 3);
        d.mark(None, "むぎ", None);
        d.retab(Tabs::new(8));
        assert_eq!(d.text, "むぎ\n\t");
        assert_eq!(d.ime.as_ref().unwrap().original, "\t\n\t");
        assert_eq!(d.spans[1].range(), 2..3);
        d.cancel();
        assert_eq!(d.text, "\t\n\t");
        assert_eq!(d.head_column(8), 6);
        d.mark(None, "むぎ", None);
        assert!(d.commit(None, "麦"));
        assert_eq!(d.text, "  麦  \n  麦  ");
    }

    #[test]
    fn partial_reconversion_does_not_copy_unselected_prefix_to_other_lines() {
        let mut d = two();
        d.mark(Some(1..2), "か", None);
        assert!(d.commit(None, "蚊"));
        assert_eq!(d.text, "a蚊\ncd");
        assert!(d.spans.is_empty());
    }

    #[test]
    fn unmark_and_explicit_range_commit_each_broadcast_once() {
        let mut d = two();
        d.mark(Some(0..2), "作物", None);
        let ime = d.ime.take().unwrap();
        assert!(d.finish_ime(ime));
        assert_eq!(d.text, "作物\n作物");
        assert!(d.commit(Some(2..2), "🌾"));
        assert_eq!(d.text, "作物🌾\n作物🌾");
    }
}
