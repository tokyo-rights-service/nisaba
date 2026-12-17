//! The input paints its own text. Horizontal movement uses the same positive
//! pixel offset for text, hit testing, IME bounds, rulers and the thumb.
use super::*;
use crate::scrollbar;
use std::{cell::Cell, rc::Rc};

pub(super) type Grab = Rc<Cell<Option<f32>>>;

pub(super) struct Bar {
    pub track: Bounds<Pixels>,
    max: f32,
    left: f32,
    width: f32,
}

impl Bar {
    pub(super) fn layout(
        body: Bounds<Pixels>,
        content: Pixels,
        offset: &mut Pixels,
        reveal: Option<Pixels>,
    ) -> Option<Self> {
        let viewport = body.size.width;
        let max = content - viewport;
        if max <= px(0.) || viewport <= px(0.) {
            *offset = px(0.);
            return None;
        }
        if let Some(x) = reveal {
            // Leave room for the caret stroke at the right edge.
            let usable = (viewport - px(3.)).max(px(0.));
            *offset = (*offset).clamp(x - usable, x);
        }
        *offset = (*offset).clamp(px(0.), max);
        let (left, width) = scrollbar::thumb(viewport.into(), content.into(), (*offset).into());
        Some(Self {
            track: Bounds::new(
                point(body.left(), body.bottom()),
                size(viewport, px(THICKNESS)),
            ),
            max: max.into(),
            left,
            width,
        })
    }

    pub(super) fn paint(
        self,
        hitbox: gpui::Hitbox,
        grab: Grab,
        w: &mut Window,
        cx: &mut Context<Input>,
    ) {
        let input = cx.entity();
        scrollbar::paint(
            hitbox,
            self.max,
            self.left,
            self.width,
            grab,
            w,
            move |x, _, cx| {
                input.update(cx, |s, cx| {
                    s.scroll.x = px(x);
                    s.reveal = false;
                    cx.notify();
                });
            },
        );
    }
}

impl Wraps {
    fn measure_chunks(
        &mut self,
        single_line: bool,
        rows: &[Range<usize>],
        mut width: impl FnMut(&Self, Range<usize>) -> Pixels,
    ) -> bool {
        if !single_line || rows.len() <= 1 || rows.len() != self.columns.len() + 1 {
            return false;
        }
        if self.chunk_offsets.is_empty() {
            self.chunk_offsets.push(px(0.));
            let mut x = px(0.);
            for range in rows {
                x += width(self, range.clone());
                self.chunk_offsets.push(x);
            }
        }
        true
    }

    pub(super) fn row_origin(&self, row: usize, height: Pixels) -> Point<Pixels> {
        match self.chunk_offsets.get(row) {
            Some(x) => point(*x, px(0.)),
            None => point(px(0.), height * row),
        }
    }

    fn visible_chunks(&self, offset: Pixels, width: Pixels) -> Range<usize> {
        let edges = &self.chunk_offsets;
        let first = edges
            .partition_point(|&x| x <= offset)
            .saturating_sub(1)
            .min(edges.len() - 2);
        let last = edges.partition_point(|&x| x < offset + width);
        first..last.clamp(first + 1, edges.len() - 1)
    }
}

impl Input {
    // Search and other single-line fields have no vertical room for a
    // continuation row. Cache cumulative widths per revision so panning a
    // long pasted query only reshapes the chunks that enter the viewport.
    pub(super) fn measure_chunks(&mut self, w: &Window) -> bool {
        self.wraps
            .measure_chunks(self.single_line, &self.rows, |wraps, range| {
                Line::new(&self.draft.text, range, wraps, &self.style, w)
                    .shaped
                    .width
            })
    }

    // Also update the pending scroll before an early IME bounds query.
    pub(super) fn chunk_bar(&mut self, body: Bounds<Pixels>, w: &Window) -> Option<Bar> {
        self.scroll.y = px(0.);
        let caret = self.reveal.then(|| {
            let row = self.cursor_row();
            let line = self.source_line(self.rows[row].clone(), w);
            self.wraps.chunk_offsets[row] + line.x(self.draft.head)
        });
        let width = self.wraps.chunk_offsets[self.rows.len()] + px(3.);
        Bar::layout(body, width, &mut self.scroll.x, caret)
    }

    pub(super) fn layout_chunks(&mut self, body: Bounds<Pixels>, w: &Window) -> Option<Bar> {
        let bar = self.chunk_bar(body, w);
        let range = self.wraps.visible_chunks(self.scroll.x, body.size.width);
        self.visible = self.rows[range]
            .iter()
            .map(|r| self.source_line(r.clone(), w))
            .collect();
        bar
    }

    // Track the widest measured row within this revision. Offscreen rows
    // cost at most one extra shape, even for a large unpaged document.
    pub(super) fn content_width(&mut self, first: usize, w: &Window) -> Pixels {
        let candidate = self.wraps.widest;
        let offscreen = (!(first..first + self.visible.len()).contains(&candidate))
            .then(|| self.source_line(self.rows[candidate].clone(), w));
        let mut width = px(0.);
        for (row, line) in self
            .visible
            .iter()
            .enumerate()
            .map(|(i, line)| (first + i, line))
            .chain(offscreen.as_ref().map(|line| (candidate, line)))
        {
            let end = self.guides.end_mark(&self.draft.text[line.range.end..], w);
            let measured = line.shaped.width + end.max(px(3.));
            if measured > width {
                self.wraps.widest = row;
                width = measured;
            }
        }
        width
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(width: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(110.), px(24.)), size(px(width), px(80.)))
    }

    #[test]
    fn ime_query_after_invalidation_rebuilds_horizontal_origins_before_paint() {
        let mut draft = Draft {
            text: "a".repeat(8300),
            head: 8250,
            anchor: 8250,
            ..Default::default()
        };
        draft.mark(None, "むぎ", None);
        let (rows, mut wraps) = lines(&draft.text, Tabs::default());
        let span = draft.ime.as_ref().unwrap().marked.clone();
        let row = rows.partition_point(|r| r.start <= span.start) - 1;
        assert_eq!(row, 2);
        assert!(wraps.chunk_offsets.is_empty());
        assert!(!wraps.measure_chunks(false, &rows, |_, _| unreachable!()));
        assert!(wraps.measure_chunks(true, &rows, |_, r| px(7.) * r.len()));
        assert_eq!(
            wraps.row_origin(row, px(18.)),
            point(px(7.) * 8192usize, px(0.))
        );
        assert!(wraps.measure_chunks(true, &rows, |_, _| unreachable!()));
    }

    #[test]
    fn track_follows_text_not_the_gutter_or_vertical_offset() {
        let mut scroll = point(px(600.), px(7.));
        let bar = Bar::layout(body(100.), px(500.), &mut scroll.x, None).unwrap();
        assert_eq!(scroll, point(px(400.), px(7.)));
        assert_eq!(bar.track.origin, point(px(110.), px(104.)));
        assert_eq!(bar.left + bar.width, 100.);
        assert_eq!(bar.max, 400.);
        assert!(Bar::layout(body(500.), px(500.), &mut scroll.x, None).is_none());
        assert_eq!(scroll, point(px(0.), px(7.)));
    }

    #[test]
    fn manual_pan_survives_repaint_until_caret_motion() {
        let mut x = px(20.);
        let _ = Bar::layout(body(100.), px(500.), &mut x, None);
        assert_eq!(x, px(20.));
        let _ = Bar::layout(body(100.), px(500.), &mut x, Some(px(497.)));
        assert_eq!(x, px(400.));
        let _ = Bar::layout(body(100.), px(500.), &mut x, Some(px(12.)));
        assert_eq!(x, px(12.));
        assert!(Bar::layout(body(100.), px(80.), &mut x, None).is_none());
        assert_eq!(x, px(0.));
    }

    #[test]
    fn width_candidate_follows_wrapped_rows_and_replacement_pages() {
        let (_, wraps) = lines(&format!("a\n{}\nb", "字".repeat(3000)), Tabs::default());
        assert!((1..=2).contains(&wraps.widest));
        let (_, wraps) = lines("次\nabcde", Tabs::default());
        assert_eq!(wraps.widest, 1);
        let (_, wraps) = lines("", Tabs::default());
        assert_eq!(wraps.widest, 0);
    }

    #[test]
    fn single_line_fields_pan_across_shape_boundaries() {
        let mut wraps = Wraps::default();
        assert_eq!(wraps.row_origin(1, px(18.)), point(px(0.), px(18.)));
        wraps.chunk_offsets = vec![px(0.), px(3100.), px(7200.), px(7210.)];
        assert_eq!(wraps.row_origin(1, px(18.)), point(px(3100.), px(0.)));
        assert_eq!(wraps.visible_chunks(px(0.), px(150.)), 0..1);
        assert_eq!(wraps.visible_chunks(px(3000.), px(150.)), 0..2);
        assert_eq!(wraps.visible_chunks(px(3100.), px(150.)), 1..2);
        assert_eq!(wraps.visible_chunks(px(7063.), px(150.)), 1..3);
    }
}
