//! Source, inline Markdown and multiline fields share one vertical offset.
//! The display rows already describe wraps and the current loaded page.
use super::*;
use crate::scrollbar;

pub(super) struct Vertical {
    pub track: Bounds<Pixels>,
    max: f32,
    top: f32,
    length: f32,
}

impl Vertical {
    pub(super) fn layout(
        body: Bounds<Pixels>,
        height: Pixels,
        rows: usize,
        offset: &mut Pixels,
        reveal: Option<usize>,
    ) -> Option<Self> {
        let viewport = body.size.height;
        let content = height * rows;
        if viewport <= px(0.) || content <= viewport {
            *offset = px(0.);
            return None;
        }
        if let Some(row) = reveal {
            let top = height * row;
            *offset = (*offset).min(top).max(top + height - viewport);
        }
        let max = content - viewport;
        *offset = (*offset).clamp(px(0.), max);
        let (top, length) = scrollbar::thumb(viewport.into(), content.into(), (*offset).into());
        Some(Self {
            track: Bounds::new(
                point(body.right(), body.top()),
                size(px(THICKNESS), viewport),
            ),
            max: max.into(),
            top,
            length,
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
        scrollbar::paint_vertical(
            hitbox,
            self.max,
            self.top,
            self.length,
            grab,
            w,
            move |y, _, cx| {
                input.update(cx, |s, cx| {
                    s.scroll_vertical(px(y), cx);
                    s.reveal = false;
                    cx.notify();
                });
            },
        );
    }
}

impl Input {
    // Send the same byte anchor to
    // synchronized previews for track clicks, thumb drags and wheel gestures.
    pub(super) fn scroll_vertical(&mut self, y: Pixels, cx: &mut Context<Self>) {
        if self.single_line {
            return;
        }
        let Some(body) = self.body else { return };
        let max = (self.height * self.rows.len() - body.size.height).max(px(0.));
        let down = y > self.scroll.y || (y == self.scroll.y && y >= max);
        self.pending_page = None;
        self.scroll.y = y.clamp(px(0.), max);
        let row = ((self.scroll.y / self.height).floor() as usize).min(self.rows.len() - 1);
        cx.emit(Scrolled(self.rows[row].start));
        let visible = ((self.scroll.y + body.size.height) / self.height).ceil() as usize;
        if (down && visible + 8 >= self.rows.len()) || (!down && row <= 8) {
            self.request_source_page(row, down, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(111.), px(24.)), size(px(300.), px(height)))
    }

    #[test]
    fn tracks_meet_without_covering_either_axis_or_the_ruler() {
        let body = body(80.);
        let mut scroll = point(px(49.), px(3000.));
        let vertical = Vertical::layout(body, px(20.), 100, &mut scroll.y, None).unwrap();
        let horizontal = Bar::layout(body, px(900.), &mut scroll.x, None).unwrap();
        assert_eq!(scroll, point(px(49.), px(1920.)));
        assert_eq!(vertical.top + vertical.length, 80.);
        assert_eq!(vertical.track.top(), body.top());
        assert_eq!(vertical.track.left(), horizontal.track.right());
        assert_eq!(vertical.track.bottom(), horizontal.track.top());
    }

    #[test]
    fn page_changes_and_resize_recompute_extent_and_clamp_offsets() {
        let mut y = px(41.);
        let short = Vertical::layout(body(80.), px(20.), 10, &mut y, None).unwrap();
        let long = Vertical::layout(body(80.), px(20.), 100_000, &mut y, None).unwrap();
        assert!(long.max > short.max);
        assert!(long.length < short.length);
        assert_eq!(y, px(41.));
        assert!(Vertical::layout(body(200.), px(20.), 10, &mut y, None).is_none());
        assert_eq!(y, px(0.));
        assert!(Vertical::layout(body(0.), px(20.), 10, &mut y, None).is_none());
    }

    #[test]
    fn wrapped_caret_reveal_respects_manual_scroll_until_next_jump() {
        let (rows, _) = lines(&"a".repeat(10_000), Tabs::default());
        assert_eq!(rows.len(), 3);
        let mut y = px(14.);
        let mut layout = |row| {
            Vertical::layout(body(35.), px(20.), rows.len(), &mut y, row).unwrap();
            y
        };
        assert_eq!(layout(None), px(14.));
        assert_eq!(layout(Some(2)), px(25.));
        assert_eq!(layout(Some(0)), px(0.));
    }
}
