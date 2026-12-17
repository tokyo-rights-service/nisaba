//! Window-local scrollbars. The bar is a sibling of the scrolling
//! region so it stays in place and never contributes to the measured overflow.
use crate::theme::rgb;
use gpui::{prelude::*, *};
use std::{cell::Cell, rc::Rc};

pub const THICKNESS: f32 = 7.;

type Grab = Rc<Cell<Option<f32>>>;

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

/// Nested scroll regions must use their own axis. By default GPUI also
/// converts an ordinary wheel event to horizontal motion on the outer row,
/// and a horizontal wheel event to vertical motion on the inner list.
pub fn list_viewport(id: impl Into<ElementId>, mut list: UniformList, container: Div) -> Div {
    list.style().restrict_scroll_to_axis = Some(true);
    let mut row = div().flex().child(container.child(list));
    row.style().restrict_scroll_to_axis = Some(true);
    viewport(id.into(), row, None)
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
        .h(px(THICKNESS));
        div().relative().size_full().child(row).child(bar)
    }
}

pub fn strip(id: impl Into<ElementId>, row: Div, height: f32) -> Div {
    horizontal(id, row.whitespace_nowrap().flex_shrink_0().min_w_full())
        .w_full()
        .h(px(height))
        .flex_shrink_0()
}

/// A native scrolling column with a fixed track outside its scrolling subtree.
/// The content supplies its own right padding, border and background.
pub fn vertical(id: impl Into<ElementId>, content: Div, handle: Option<&ScrollHandle>) -> Div {
    column().child(Column {
        id: id.into(),
        content,
        handle: handle.cloned(),
        fill: false,
    })
}

/// Both stacked panes need space for the header, controls, ruler and at
/// least one line. Let the stack itself scroll only after both reach their
/// minimum, without replacing the ratio persisted for larger windows.
pub fn stack(content: Div, minimum: Pixels) -> Div {
    let panels = content.size_full().min_h(minimum).pr(px(THICKNESS));
    column().flex_1().child(Column {
        id: "pane-stack".into(),
        content: div().size_full().child(panels),
        handle: None,
        fill: true,
    })
}

fn column() -> Div {
    div().relative().flex().flex_col().min_h_0().min_w_0()
}

#[derive(IntoElement)]
struct Column {
    id: ElementId,
    content: Div,
    handle: Option<ScrollHandle>,
    fill: bool,
}

impl RenderOnce for Column {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = self.handle.unwrap_or_else(|| {
            window
                .use_keyed_state(self.id.clone(), cx, |_, _| ScrollHandle::new())
                .read(cx)
                .clone()
        });
        column()
            .when(self.fill, |d| d.size_full())
            .child(
                self.content
                    .id(self.id.clone())
                    .overflow_y_scroll()
                    .track_scroll(&handle),
            )
            .child(VerticalTrack {
                id: self.id,
                handle,
                changed: None,
            })
    }
}

pub type OnChange = Rc<dyn Fn(&mut Window, &mut App)>;

/// Keep the track fixed even if the list itself is wider than the viewport.
/// Read the measured list bounds after it has applied keyboard/scroll targets,
/// excluding headers, horizontal scrollbars and any padding outside the list.
pub fn list_track(
    id: &'static str,
    handle: &UniformListScrollHandle,
    changed: Option<OnChange>,
) -> impl IntoElement + use<> {
    VerticalTrack {
        id: id.into(),
        handle: handle.0.borrow().base_handle.clone(),
        changed,
    }
}

#[derive(IntoElement)]
struct VerticalTrack {
    id: ElementId,
    handle: ScrollHandle,
    changed: Option<OnChange>,
}

impl RenderOnce for VerticalTrack {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let grab = window
            .use_keyed_state(self.id, cx, |_, _| Grab::default())
            .read(cx)
            .clone();
        let handle = self.handle;
        let measure = handle.clone();
        canvas(
            move |mut bounds, w, _| {
                let view = measure.bounds();
                let max = f32::from(measure.max_offset().y);
                let height = f32::from(view.size.height);
                if max <= 0. || height <= 0. || bounds.size.width <= px(0.) {
                    return None;
                }
                bounds.origin.y = view.top();
                bounds.size.height = view.size.height;
                let (top, len) = thumb(height, height + max, -f32::from(measure.offset().y));
                Some((
                    w.insert_hitbox(bounds, HitboxBehavior::BlockMouseExceptScroll),
                    max,
                    top,
                    len,
                ))
            },
            move |_, layout, w, _| {
                let Some((hitbox, max, top, len)) = layout else {
                    grab.set(None);
                    return;
                };
                paint_vertical(hitbox, max, top, len, grab, w, move |offset, w, cx| {
                    handle.set_offset(point(handle.offset().x, px(-offset)));
                    if let Some(changed) = &self.changed {
                        changed(w, cx);
                    }
                    w.refresh();
                });
            },
        )
        .absolute()
        .right_0()
        .top_0()
        .h_full()
        .w(px(THICKNESS))
    }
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
    paint_axis(Axis::Horizontal, hitbox, max, (x, len), grab, w, on_scroll);
}

pub fn paint_vertical(
    hitbox: Hitbox,
    max: f32,
    top: f32,
    len: f32,
    grab: Grab,
    w: &mut Window,
    on_scroll: impl Fn(f32, &mut Window, &mut App) + 'static,
) {
    paint_axis(Axis::Vertical, hitbox, max, (top, len), grab, w, on_scroll);
}

fn paint_axis(
    axis: Axis,
    hitbox: Hitbox,
    max: f32,
    (start, len): (f32, f32),
    grab: Grab,
    w: &mut Window,
    on_scroll: impl Fn(f32, &mut Window, &mut App) + 'static,
) {
    let bounds = hitbox.bounds;
    w.paint_quad(fill(bounds, rgb(0xe1ded2)));
    let mut slider = bounds;
    slider.origin = bounds.origin.apply_along(axis, |p| p + px(start));
    slider.size = bounds.size.apply_along(axis, |_| px(len));
    w.paint_quad(fill(slider, rgb(0x586531)));
    w.set_cursor_style(CursorStyle::PointingHand, &hitbox);
    let on_scroll = Rc::new(on_scroll);
    // Some tracks are beside the viewport rather than over it. Keep wheel
    // gestures on the pointed list, including right after a thumb drag.
    if axis == Axis::Vertical {
        let track = hitbox.clone();
        let wheel = on_scroll.clone();
        let travel = f32::from(bounds.size.height) - len;
        let offset = Cell::new(start * max / travel.max(f32::EPSILON));
        let line = w.line_height();
        w.on_mouse_event(move |ev: &ScrollEvent, phase, w, cx| {
            if phase.capture() && track.is_hovered(w) && !ev.modifiers.shift {
                let delta = f32::from(ev.delta.pixel_delta(line).y);
                if delta != 0. {
                    let next = (offset.get() - delta).clamp(0., max);
                    offset.set(next);
                    wheel(next, w, cx);
                    cx.stop_propagation();
                }
            }
        });
    }
    let move_to = Rc::new(
        move |pos: Pixels, anchor: f32, w: &mut Window, cx: &mut App| {
            let travel = f32::from(bounds.size.along(axis)) - len;
            if travel <= 0. {
                return;
            }
            let fraction =
                ((f32::from(pos - bounds.origin.along(axis)) - anchor) / travel).clamp(0., 1.);
            on_scroll(fraction * max, w, cx);
        },
    );
    let down = grab.clone();
    let jump = move_to.clone();
    w.on_mouse_event(move |ev: &MouseDownEvent, phase, w, cx| {
        if phase.bubble() && ev.button == MouseButton::Left && hitbox.is_hovered(w) {
            let pos = f32::from(ev.position.along(axis) - bounds.origin.along(axis));
            let anchor = if (start..=start + len).contains(&pos) {
                pos - start
            } else {
                jump(ev.position.along(axis), len / 2., w, cx);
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
                move_to(ev.position.along(axis), anchor, w, cx);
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
