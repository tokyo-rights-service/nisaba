//! Reconcile all editor windows together, after the OS has completed a
//! display transition. An ordinary drag does not keep snapping back.
use super::*;
#[cfg(target_os = "linux")]
use gpui::AppContext;
use gpui::{AnyWindowHandle, AsyncApp, Global, Task};
use std::{collections::HashMap, time::Duration};

#[derive(Default)]
struct Watch {
    tracked: HashMap<AnyWindowHandle, Tracked>,
    pending: Option<Task<()>>,
    topology: bool,
    #[cfg(target_os = "linux")]
    monitors: Vec<(String, Rect)>,
    #[cfg(target_os = "linux")]
    xft_scale: Option<f32>,
}
impl Global for Watch {}

#[derive(Default)]
struct Tracked {
    last: Option<Frame>,
    initial: Option<Rect>,
    pending_topology: bool,
    check: bool,
    center: bool,
}

#[derive(Clone)]
struct Frame {
    area: Screen,
    rect: Rect,
    scale: f32,
}

impl Frame {
    fn read(win: &Window, cx: &App, screens: &[Screen]) -> Option<Self> {
        if win.is_maximized()
            || win.is_fullscreen()
            || (cfg!(windows) && !win.visibility().is_visible())
        {
            return None;
        }
        #[cfg(any(windows, target_os = "macos"))]
        let _ = cx;
        #[cfg(windows)]
        let (rect, display, scale) = windows::frame(win)?;
        #[cfg(target_os = "macos")]
        let (rect, display, scale) = macos::frame(win, screens.first()?.id)?;
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        let (rect, display, scale) = (
            win.bounds(),
            win.display(cx).map(|d| d.id()),
            win.scale_factor(),
        );
        #[cfg(target_os = "linux")]
        let scale = display_scale(win, cx);
        #[cfg(target_os = "linux")]
        let (rect, decoration) = x11::bounds(win)?;
        if !valid(rect) || !scale.is_finite() || scale <= 0. {
            return None;
        }
        #[cfg(target_os = "linux")]
        let (area, rect) = {
            let mut current = largest_overlap(screens, rect)?.clone();
            current.work.size = current.work.size - decoration;
            if !valid(current.work) {
                return None;
            }
            let factor = win.scale_factor() / scale;
            current.work = current.work.map(|p| p * factor);
            (current, rect.map(|p| p * factor))
        };
        #[cfg(not(target_os = "linux"))]
        let area = screens
            .iter()
            .find(|s| Some(s.id) == display)
            .or_else(|| screens.first())?
            .clone();
        Some(Self { area, rect, scale })
    }

    fn fits(&self) -> bool {
        let r = self.rect;
        let w = self.area.work;
        // Allow a half-device-pixel error when crossing fractional scales.
        let e = px(0.5 / self.scale);
        r.left() >= w.left() - e
            && r.top() >= w.top() - e
            && r.right() <= w.right() + e
            && r.bottom() <= w.bottom() + e
    }
}

impl Screen {
    fn same(&self, other: &Self) -> bool {
        match (&self.uuid, &other.uuid) {
            (Some(a), Some(b)) => a == b,
            _ => self.id == other.id,
        }
    }
}

impl Tracked {
    fn target(&mut self, now: &Frame, topology: bool, occupied: &[Rect]) -> Rect {
        let topology = topology | std::mem::take(&mut self.pending_topology);
        let center = std::mem::take(&mut self.center);
        let check = std::mem::take(&mut self.check);
        let previous = self.last.as_ref();
        let moved = previous.is_some_and(|p| !now.area.same(&p.area));
        let dpi = previous.is_some_and(|p| now.scale != p.scale);
        let work_changed = previous.is_some_and(|p| now.area.work != p.area.work);
        let offscreen = !valid(now.area.work.intersect(&now.rect));
        // Leave intentional multi-monitor placement alone during normal editing.
        if !center
            && !offscreen
            && !dpi
            && !check
            && previous.is_some()
            && !topology
            && (!work_changed || moved)
        {
            return now.rect;
        }
        let work = now.area.work;
        let mut rect = now.rect;
        // GPUI 0.3 creates an X11 window two device pixels to the right.
        // Only undo that exact startup offset, never a later user move.
        if let Some(initial) = self.initial.take()
            && cfg!(target_os = "linux")
        {
            let expected = initial.to_device_pixels(now.scale);
            let actual = rect.to_device_pixels(now.scale);
            if actual.origin.y == expected.origin.y && actual.origin.x.0 == expected.origin.x.0 + 2
            {
                rect.origin = initial.origin;
            }
        }
        if center {
            rect = fit(work, None).get_bounds();
        } else if let Some(old) = previous {
            if dpi || (topology && moved) || offscreen {
                rect.size = old.rect.size;
            }
            if (topology && moved) || offscreen || (!moved && (work_changed || dpi)) {
                rect.origin = work.origin + (old.rect.origin - old.area.work.origin);
            }
        }
        if !center && rect == now.rect && now.fits() && !moved {
            return now.rect;
        }
        let preferred = Saved {
            normal: rect,
            work,
            uuid: None,
            scale: now.scale,
            maximized: false,
        };
        secondary_bounds(work, Some(&preferred), None, occupied.len(), occupied).get_bounds()
    }
}

pub(crate) fn install(cx: &mut App) {
    cx.set_global(Watch::default());
    #[cfg(target_os = "linux")]
    let scale = {
        let scale = cx
            .primary_display()
            .and_then(|d| x11::scale(d.bounds()))
            .unwrap_or(1.);
        cx.global_mut::<Watch>().monitors = x11::monitors(scale);
        cx.global_mut::<Watch>().xft_scale = x11::xft_scale();
        scale
    };
    cx.observe_displays(|_, cx| request(cx, true)).detach();
    cx.on_system_wake(|cx| request(cx, true)).detach();
    cx.on_window_closed(|cx, id| {
        cx.global_mut::<Watch>()
            .tracked
            .retain(|handle, _| handle.window_id() != id);
    })
    .detach();
    #[cfg(target_os = "linux")]
    cx.spawn(async move |cx| {
        loop {
            // X11 GPUI caches the root size and emits no RandR callbacks.
            // Query once per application, outside the UI thread.
            let (next, xft) = cx
                .background_spawn(async move { (x11::monitors(scale), x11::xft_scale()) })
                .await;
            cx.update(|cx| {
                let watch = cx.global_mut::<Watch>();
                if !next.is_empty() && (watch.monitors != next || watch.xft_scale != xft) {
                    watch.monitors = next;
                    watch.xft_scale = xft;
                    request(cx, true);
                }
            });
            cx.background_executor().timer(Duration::from_secs(1)).await;
        }
    })
    .detach();
}

#[cfg(target_os = "linux")]
pub(super) fn monitors(cx: &App) -> &[(String, Rect)] {
    &cx.global::<Watch>().monitors
}

pub(super) fn display_scale(win: &Window, _cx: &App) -> f32 {
    #[cfg(target_os = "linux")]
    if let Some(scale) = _cx.global::<Watch>().xft_scale {
        return scale;
    }
    win.scale_factor()
}

pub(crate) fn track(win: &Window, bounds: Option<WindowBounds>, cx: &mut App) {
    let handle = win.window_handle();
    let factor = win.scale_factor() / display_scale(win, cx);
    cx.global_mut::<Watch>().tracked.insert(
        handle,
        Tracked {
            initial: bounds.map(|b| b.get_bounds().map(|v| v * factor)),
            ..Default::default()
        },
    );
    win.observe_window_display(|_, cx| changed(cx)).detach();
    win.observe_window_visibility(|visibility, _, cx| {
        if visibility.is_visible() {
            changed(cx);
        }
    })
    .detach();
    changed(cx);
}

pub(crate) fn center(cx: &mut App) {
    for tracked in cx.global_mut::<Watch>().tracked.values_mut() {
        tracked.center = true;
    }
    changed(cx);
}

pub(crate) fn changed(cx: &mut App) {
    request(cx, false);
}

fn request(cx: &mut App, topology: bool) {
    let timer = cx.background_executor().timer(Duration::from_millis(180));
    let task = cx.spawn(async move |cx| {
        timer.await;
        let moves = cx.update(plan);
        for (handle, frame) in moves {
            if let Err(error) = apply(handle, frame, cx) {
                eprintln!(
                    "{}",
                    trf!(
                        "画面の変更に伴うウィンドウ調整に失敗しました（{error}）",
                        "Could not adjust the window after a display change ({error})",
                        "显示器变更后调整窗口失败（{error}）",
                        "화면 변경 후 창을 조정하지 못했습니다({error})"
                    )
                );
            }
        }
    });
    let watch = cx.global_mut::<Watch>();
    watch.topology |= topology;
    watch.pending = Some(task);
}

fn plan(cx: &mut App) -> Vec<(AnyWindowHandle, Frame)> {
    let screens = screens(cx);
    if screens.is_empty() {
        return vec![];
    }
    let topology = std::mem::take(&mut cx.global_mut::<Watch>().topology);
    let mut moves = vec![];
    let mut placed: Vec<Frame> = vec![];
    let mut windows = cx.windows();
    windows.retain(|h| cx.global::<Watch>().tracked.contains_key(h));
    // Keep unaffected windows in place. Fit other windows around them.
    let mut frames = Vec::new();
    for handle in windows {
        let Ok(sample) = handle.update(cx, |_, win, cx| Frame::read(win, cx, &screens)) else {
            continue;
        };
        if let Some(frame) = sample {
            frames.push((handle, frame));
        } else if let Some(entry) = cx.global_mut::<Watch>().tracked.get_mut(&handle) {
            // Never show a minimized window or break fullscreen/zoom.
            entry.check = true;
            entry.pending_topology |= topology;
        }
    }
    let watch = cx.global_mut::<Watch>();
    frames.sort_by_key(|(handle, frame)| {
        let old = &watch.tracked[handle];
        old.center || !frame.fits() || old.last.as_ref().is_some_and(|p| !p.area.same(&frame.area))
    });
    for (handle, mut frame) in frames {
        let state = watch.tracked.get_mut(&handle).unwrap();
        let occupied: Vec<_> = placed
            .iter()
            .filter(|p| p.area.same(&frame.area))
            .map(|p| p.rect)
            .collect();
        let target = state.target(&frame, topology, &occupied);
        if target != frame.rect {
            frame.rect = target;
            moves.push((handle, frame.clone()));
        }
        state.last = Some(frame.clone());
        placed.push(frame);
    }
    moves
}

fn apply(handle: AnyWindowHandle, frame: Frame, cx: &mut AsyncApp) -> anyhow::Result<()> {
    #[cfg(windows)]
    return windows::apply(handle, frame.rect, frame.scale, cx);
    #[cfg(target_os = "macos")]
    return handle.update(cx, |_, win, cx| {
        macos::apply(win, frame.rect, frame.scale, frame.area.id, cx)
    })?;
    #[cfg(target_os = "linux")]
    return handle.update(cx, |_, win, _| x11::apply(win, frame.rect, frame.scale))?;
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    handle.update(cx, |_, win, _| win.resize(frame.rect.size))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    fn frame(id: u64, work: Rect, rect: Rect, scale: f32) -> Frame {
        Frame {
            area: Screen {
                id: DisplayId::new(id),
                uuid: Some(id.to_string()),
                work,
            },
            rect,
            scale,
        }
    }

    fn before(frame: Frame) -> Tracked {
        Tracked {
            last: Some(frame),
            ..Default::default()
        }
    }

    #[test]
    fn dpi_change_preserves_logical_size_and_applies_destination_scale_once() {
        let old = frame(
            1,
            rect(-1920., 30., 1920., 1050.),
            rect(-1820., 80., 900., 600.),
            1.,
        );
        // The OS may have already resized the window before delivering the event.
        let next = frame(
            1,
            rect(-1280., 20., 1280., 700.),
            rect(-1213., 53., 600., 400.),
            1.5,
        );
        let desired = before(old).target(&next, false, &[]);
        assert_eq!(desired, rect(-1180., 70., 900., 600.));
        let device = desired.to_device_pixels(next.scale);
        assert_eq!((device.origin.x.0, device.origin.y.0), (-1770, 105));
        assert_eq!((device.size.width.0, device.size.height.0), (1350, 900));
        let settled = Frame {
            rect: desired,
            ..next
        };
        assert_eq!(before(settled.clone()).target(&settled, true, &[]), desired);
    }

    #[test]
    fn drag_to_higher_dpi_monitor_uses_new_origin_and_clamps_size() {
        let old = frame(
            1,
            rect(0., 0., 1920., 1040.),
            rect(250., 25., 1200., 880.),
            1.,
        );
        let next = frame(
            2,
            rect(960., -400., 980., 740.),
            rect(1620., 40., 600., 440.),
            2.,
        );
        assert_eq!(before(old).target(&next, false, &[]), next.area.work);
        let small = frame(
            1,
            rect(0., 0., 1920., 1040.),
            rect(90., 10., 530., 360.),
            1.,
        );
        let moved = Frame {
            rect: rect(1080., -350., 539., 367.),
            ..next
        };
        assert_eq!(
            before(small).target(&moved, false, &[]),
            rect(1080., -350., 530., 360.)
        );
    }

    #[test]
    fn disconnect_uses_relative_position_and_spreads_relocated_windows() {
        let lost = frame(
            2,
            rect(-1600., -900., 1600., 900.),
            rect(-1450., -810., 720., 510.),
            1.25,
        );
        let next = frame(
            1,
            rect(0., 40., 1200., 860.),
            rect(40., 40., 700., 510.),
            1.,
        );
        let first = before(lost.clone()).target(&next, true, &[]);
        assert_eq!(first, rect(150., 130., 720., 510.));
        let second = before(lost).target(&next, true, &[first]);
        assert_ne!(first.origin, second.origin);
        assert_eq!(second.intersect(&next.area.work), second);
    }

    #[test]
    fn ordinary_drag_is_free_and_unrelated_changes_keep_visible_windows_still() {
        let work = rect(0., 0., 1200., 800.);
        let normal = frame(1, work, rect(120., 100., 720., 580.), 1.);
        let mut state = before(normal.clone());
        let shown = frame(1, work, rect(-80., 120., 720., 580.), 1.);
        assert_eq!(state.target(&shown, false, &[]), shown.rect);
        assert_eq!(state.target(&normal, true, &[]), normal.rect);
        let lost = frame(1, work, rect(-23000., -23000., 720., 580.), 1.);
        assert_eq!(state.target(&lost, false, &[]), normal.rect);
    }

    #[test]
    fn disconnect_while_minimized_survives_an_intervening_layout_pass() {
        let mut state = before(frame(
            2,
            rect(1300., 0., 900., 800.),
            rect(1370., 30., 600., 410.),
            1.,
        ));
        state.pending_topology = true;
        state.check = true;
        let restored = frame(
            1,
            rect(0., 40., 1300., 760.),
            rect(10., 50., 400., 310.),
            1.,
        );
        assert_eq!(
            state.target(&restored, false, &[]),
            rect(70., 70., 600., 410.)
        );
        assert!(!state.pending_topology);
        assert_eq!(state.target(&restored, false, &[]), restored.rect);
    }

    #[test]
    fn deferred_check_and_position_reset_are_consumed_only_once() {
        let work = rect(-1600., -50., 1600., 900.);
        let old = frame(1, work, rect(-200., 500., 800., 650.), 1.);
        let mut state = before(old.clone());
        state.check = true;
        assert_eq!(
            state.target(&old, false, &[]),
            rect(-800., 200., 800., 650.)
        );
        assert!(!state.check);
        state.center = true;
        assert_eq!(
            state.target(&old, false, &[]),
            rect(-1350., 45., 1100., 710.)
        );
        assert!(!state.center);
        assert_eq!(state.target(&old, false, &[]), old.rect);
    }
}
