//! Horizontal overflow for virtual lists of uniform-height rows.
use super::*;
use std::{cell::Cell, rc::Rc};

#[derive(IntoElement)]
pub(super) struct Rows {
    id: &'static str,
    list: UniformList,
    measured: Rc<Cell<Pixels>>,
    height: Option<Pixels>,
}

pub(super) fn rows<R: IntoElement>(
    id: &'static str,
    count: usize,
    render: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<R> + 'static,
) -> Rows {
    let measured = Rc::new(Cell::new(px(0.)));
    let width = measured.clone();
    let list = uniform_list(id, count, move |range, window, cx| {
        let mut items = render(range, window, cx)
            .into_iter()
            .map(IntoElement::into_any_element)
            .collect::<Vec<_>>();
        // GPUI probes one row for height, then requests the visible range.
        // Measure those same elements before GPUI gives them a fixed width.
        let space = size(AvailableSpace::MaxContent, AvailableSpace::MinContent);
        width.set(
            items
                .iter_mut()
                .map(|item| item.layout_as_root(space, window, cx).width)
                .max()
                .unwrap_or_default(),
        );
        items
    });
    Rows {
        id,
        list,
        measured,
        height: None,
    }
}

impl Rows {
    pub(super) fn h(mut self, height: Pixels) -> Self {
        self.height = Some(height);
        self
    }

    pub(super) fn track_scroll(mut self, handle: &UniformListScrollHandle) -> Self {
        self.list = self.list.track_scroll(handle);
        self
    }

    pub(super) fn on_scroll(
        mut self,
        listener: impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.list = self.list.on_scroll(listener);
        self
    }
}

impl RenderOnce for Rows {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let width = window.use_keyed_state(self.id, cx, |_, _| px(0.));
        // Keep the last visible label above the overlay, even for a one-row
        // result set. Reserve the same space when filtering hides the bar.
        let list = div()
            .size_full()
            .min_w(*width.read(cx))
            .flex_shrink_0()
            .pb(px(7.))
            .child(self.list.size_full());
        scrollbar::horizontal(self.id, list)
            .whitespace_nowrap()
            .w_full()
            .map(|d| match self.height {
                Some(height) => d.h(height + px(7.)).flex_shrink_0(),
                None => d.flex_1().min_h_0(),
            })
            // Commit only the final (visible) range's width, including when it
            // shrinks after filtering, vertical scrolling or changing the font.
            .child(
                canvas(
                    move |_, _, cx| {
                        let next = self.measured.get();
                        if next != *width.read(cx) {
                            width.update(cx, |value, cx| {
                                *value = next;
                                cx.notify();
                            });
                        }
                    },
                    |_, _, _, _| (),
                )
                .absolute(),
            )
    }
}
