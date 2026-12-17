//! Two independent scroll axes for virtual lists of uniform-height rows.
use super::*;
use std::{cell::RefCell, rc::Rc};

// Retain only the widest row encountered, not a cache of the whole list.
// Moving it out of view must not clamp a horizontal scroll back to zero.
#[derive(Clone, Copy, PartialEq)]
struct Widest {
    count: usize,
    language: nisaba::i18n::Language,
    row: usize,
    width: Pixels,
}

impl Widest {
    fn updated(self, visible: Range<usize>, next: Self) -> Self {
        if self.count == next.count
            && self.language == next.language
            && !visible.contains(&self.row)
            && self.width > next.width
        {
            self
        } else {
            next
        }
    }
}

#[derive(IntoElement)]
pub(super) struct Rows {
    id: &'static str,
    list: UniformList,
    measured: Rc<RefCell<(Range<usize>, Widest)>>,
    height: Option<Pixels>,
    handle: Option<UniformListScrollHandle>,
    changed: Option<scrollbar::OnChange>,
}

pub(super) fn rows<R: IntoElement>(
    id: &'static str,
    count: usize,
    render: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<R> + 'static,
) -> Rows {
    let initial = Widest {
        count,
        language: nisaba::i18n::language(),
        row: 0,
        width: px(0.),
    };
    let measured = Rc::new(RefCell::new((0..0, initial)));
    let width = measured.clone();
    let list = uniform_list(id, count, move |range, window, cx| {
        let mut items = render(range.clone(), window, cx)
            .into_iter()
            .map(IntoElement::into_any_element)
            .collect::<Vec<_>>();
        // GPUI probes one row for height, then requests the visible range.
        // Measure those same elements before GPUI gives them a fixed width.
        let space = size(AvailableSpace::MaxContent, AvailableSpace::MinContent);
        let mut widest = initial;
        for (row, item) in range.clone().zip(&mut items) {
            let size = item.layout_as_root(space, window, cx).width;
            if size > widest.width {
                widest.width = size;
                widest.row = row;
            }
        }
        *width.borrow_mut() = (range, widest);
        items
    });
    Rows {
        id,
        list,
        measured,
        height: None,
        handle: None,
        changed: None,
    }
}

impl Rows {
    pub(super) fn h(mut self, height: Pixels) -> Self {
        self.height = Some(height);
        self
    }

    pub(super) fn track_scroll(mut self, handle: &UniformListScrollHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }

    pub(super) fn on_scroll(
        mut self,
        listener: impl Fn(&(), &mut Window, &mut App) + 'static,
    ) -> Self {
        let listener: scrollbar::OnChange = Rc::new(move |w, cx| listener(&(), w, cx));
        self.changed = Some(listener.clone());
        self.list = self.list.on_scroll(move |_, w, cx| listener(w, cx));
        self
    }
}

impl RenderOnce for Rows {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let width = window.use_keyed_state(self.id, cx, |_, _| self.measured.borrow().1);
        // Lists with no external keyboard controller still need a stable
        // handle shared by the native wheel handler and the draggable thumb.
        let handle = self.handle.unwrap_or_else(|| {
            window
                .use_keyed_state(self.id, cx, |_, _| UniformListScrollHandle::new())
                .read(cx)
                .clone()
        });
        let gutter = px(scrollbar::THICKNESS);
        // Use the previous frame's measured overflow. Uniform rows cannot
        // rewrap when the track appears, so this settles in one more frame.
        let vertical = handle.0.borrow().base_handle.clone();
        let has_track = vertical.max_offset().y > px(0.);
        let right = if has_track { gutter } else { px(0.) };
        let container = div()
            .size_full()
            .min_w(width.read(cx).width + right)
            .flex_shrink_0()
            .pb(gutter)
            .pr(right);
        let list = self.list.track_scroll(&handle).size_full();
        scrollbar::list_viewport(self.id, list, container)
            .whitespace_nowrap()
            .child(scrollbar::list_track(self.id, &handle, self.changed))
            .w_full()
            .map(|d| match self.height {
                Some(height) => d.h(height + gutter).flex_shrink_0(),
                None => d.flex_1().min_h_0(),
            })
            // Ignore the GPUI height probe and commit only the visible range.
            .child(
                canvas(
                    move |_, _, cx| {
                        let (visible, widest) = self.measured.borrow().clone();
                        let next = width.read(cx).updated(visible, widest);
                        if next != *width.read(cx)
                            || has_track != (vertical.max_offset().y > px(0.))
                        {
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

#[cfg(test)]
mod tests {
    use super::Widest;
    use gpui::px;
    use nisaba::i18n::Language;

    #[test]
    fn keep_horizontal_range_until_the_widest_row_changes_or_the_list_resets() {
        let wide = Widest {
            count: 200,
            language: Language::Ja,
            row: 8,
            width: px(600.),
        };
        let narrow = Widest {
            row: 120,
            width: px(48.),
            ..wide
        };
        assert_eq!(wide.updated(115..130, narrow).width, wide.width);
        let changed = Widest { row: 4, ..narrow };
        let filtered = Widest {
            count: 150,
            ..narrow
        };
        let translated = Widest {
            language: Language::En,
            ..narrow
        };
        assert_eq!(wide.updated(0..15, changed).width, narrow.width);
        assert_eq!(wide.updated(115..130, filtered).width, narrow.width);
        assert_eq!(wide.updated(115..130, translated).width, narrow.width);
    }
}
