//! Window-local horizontal viewports. The bar is a sibling of the scrolling
//! region so it stays in place and never contributes to the measured overflow.
use crate::theme::rgb;
use gpui::{prelude::*, *};
use std::{cell::Cell, rc::Rc};

pub fn thumb(viewport: f32, content: f32, offset: f32) -> (f32, f32) {
    if viewport <= 0. || content <= viewport {
        return (0., viewport.max(0.));
    }
    let width = (viewport * viewport / content).max(24.).min(viewport * 0.9);
    let fraction = (offset / (content - viewport)).clamp(0., 1.);
    (fraction * (viewport - width), width)
}

pub fn horizontal(id: impl Into<ElementId>, content: impl IntoElement) -> Div {
    viewport(id.into(), div().flex().child(content), None)
}

// Keep direct children of a tracked strip addressable by scroll_to_item.
pub fn tracked(id: impl Into<ElementId>, row: Div, handle: &ScrollHandle) -> Div {
    viewport(id.into(), row, Some(handle.clone()))
}

fn viewport(id: ElementId, row: Div, handle: Option<ScrollHandle>) -> Div {
    div()
        .relative()
        .flex()
        .min_w_0()
        .min_h_0()
        .child(Viewport { id, row, handle })
}

#[derive(IntoElement)]
struct Viewport {
    id: ElementId,
    row: Div,
    handle: Option<ScrollHandle>,
}

#[derive(Default, Clone)]
struct State {
    handle: ScrollHandle,
    grab: Rc<Cell<Option<f32>>>,
}

impl RenderOnce for Viewport {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| State::default());
        let State { handle, grab } = state.read(cx).clone();
        let handle = self.handle.unwrap_or(handle);
        let row = self
            .row
            .id(self.id)
            .size_full()
            .overflow_x_scroll()
            .track_scroll(&handle);
        let measure = handle.clone();
        let bar = canvas(
            move |bounds, w, _| {
                let max = f32::from(measure.max_offset().x);
                let width = f32::from(bounds.size.width);
                (max > 0. && width > 0.).then(|| {
                    let (x, len) = thumb(width, width + max, -f32::from(measure.offset().x));
                    (
                        w.insert_hitbox(bounds, HitboxBehavior::BlockMouseExceptScroll),
                        max,
                        x,
                        len,
                    )
                })
            },
            move |_, layout, w, _| {
                let Some((hitbox, max, x, len)) = layout else {
                    grab.set(None);
                    return;
                };
                paint(hitbox, max, x, len, grab, w, move |offset, w, _| {
                    handle.set_offset(point(px(-offset), handle.offset().y));
                    w.refresh();
                });
            },
        )
        .absolute()
        .bottom_0()
        .left_0()
        .w_full()
        .h(px(7.));
        div().relative().size_full().child(row).child(bar)
    }
}

pub fn strip(id: impl Into<ElementId>, row: Div, height: f32) -> Div {
    horizontal(id, row.whitespace_nowrap().flex_shrink_0().min_w_full())
        .w_full()
        .h(px(height))
        .flex_shrink_0()
}

pub fn paint(
    hitbox: Hitbox,
    max: f32,
    x: f32,
    len: f32,
    grab: Rc<Cell<Option<f32>>>,
    w: &mut Window,
    on_scroll: impl Fn(f32, &mut Window, &mut App) + 'static,
) {
    let bounds = hitbox.bounds;
    w.paint_quad(fill(bounds, rgb(0xe1ded2)));
    let mut slider = bounds;
    slider.origin.x += px(x);
    slider.size.width = px(len);
    w.paint_quad(fill(slider, rgb(0x586531)));
    w.set_cursor_style(CursorStyle::PointingHand, &hitbox);
    let move_to = Rc::new(
        move |pos: Pixels, anchor: f32, w: &mut Window, cx: &mut App| {
            let travel = f32::from(bounds.size.width) - len;
            let fraction = ((f32::from(pos - bounds.origin.x) - anchor) / travel).clamp(0., 1.);
            on_scroll(fraction * max, w, cx);
        },
    );
    let down = grab.clone();
    let jump = move_to.clone();
    w.on_mouse_event(move |ev: &MouseDownEvent, phase, w, cx| {
        if phase.bubble() && ev.button == MouseButton::Left && hitbox.is_hovered(w) {
            let pos = f32::from(ev.position.x - bounds.origin.x);
            let anchor = if (x..=x + len).contains(&pos) {
                pos - x
            } else {
                jump(ev.position.x, len / 2., w, cx);
                len / 2.
            };
            down.set(Some(anchor));
            w.prevent_default();
            cx.stop_propagation();
        }
    });
    let drag = grab.clone();
    w.on_mouse_event(move |ev: &MouseMoveEvent, phase, w, cx| {
        if phase.capture()
            && let Some(anchor) = drag.get()
        {
            if ev.dragging() {
                move_to(ev.position.x, anchor, w, cx);
                cx.stop_propagation();
            } else {
                drag.set(None);
            }
        }
    });
    w.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
        if phase.capture() && ev.button == MouseButton::Left && grab.take().is_some() {
            cx.stop_propagation();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::thumb;

    #[test]
    fn thumb_reaches_both_ends_even_for_very_long_lines() {
        assert_eq!(thumb(100., 200., 50.), (25., 50.));
        assert_eq!(thumb(100., 100_000., -10.), (0., 24.));
        assert_eq!(thumb(100., 100_000., 100_000.), (76., 24.));
        assert_eq!(thumb(100., 80., 120.), (0., 100.));
        assert_eq!(thumb(0., 100., 10.), (0., 0.));
    }
}
