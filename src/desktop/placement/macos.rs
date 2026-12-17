//! GPUI describes each Mac screen in local points from its top left.
//! AppKit positions the complete NSWindow frame in global bottom-left points.
use super::Rect;
use anyhow::{Context, Result, bail};
use gpui::{App, DisplayId, Window};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSScreen, NSView, NSWindow, NSWindowStyleMask};
use objc2_foundation::{NSNumber, NSPoint, NSRect, NSSize, ns_string};
use raw_window_handle::RawWindowHandle;

fn native_window(win: &Window) -> Result<Retained<NSWindow>> {
    MainThreadMarker::new().context(tr!(
        "画面の調整にはメインスレッドが必要です",
        "Display adjustment requires the main thread",
        "调整屏幕需要主线程",
        "화면 조정에는 메인 스레드가 필요합니다"
    ))?;
    let handle = raw_window_handle::HasWindowHandle::window_handle(win)
        .ok()
        .context(tr!(
            "窓の情報を取得できません",
            "Could not get window information",
            "无法获取窗口信息",
            "창 정보를 가져올 수 없습니다"
        ))?;
    let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
        bail!(tr!(
            "AppKit の窓を取得できません",
            "Could not access the AppKit window",
            "无法获取 AppKit 窗口",
            "AppKit 창을 가져올 수 없습니다"
        ));
    };
    // SAFETY: GPUI's borrowed AppKit handle supplies a live NSView on the
    // main thread. Only its retained NSWindow crosses the task boundary.
    let view = unsafe { raw.ns_view.cast::<NSView>().as_ref() };
    view.window().context(tr!(
        "表示先の窓がありません",
        "No destination window",
        "没有目标窗口",
        "대상 창이 없습니다"
    ))
}

fn screen_id(screen: &NSScreen) -> Option<DisplayId> {
    let number = screen
        .deviceDescription()
        .objectForKey(ns_string!("NSScreenNumber"))?;
    Some(DisplayId::new(
        number.downcast_ref::<NSNumber>()?.unsignedIntValue().into(),
    ))
}

fn screen_for(display: DisplayId) -> Option<Retained<NSScreen>> {
    NSScreen::screens(MainThreadMarker::new()?)
        .to_vec()
        .into_iter()
        .find(|s| screen_id(s) == Some(display))
}

pub(super) fn frame(win: &Window, primary: DisplayId) -> Option<(Rect, Option<DisplayId>, f32)> {
    let native = native_window(win).ok()?;
    if native.isMiniaturized() || native.inLiveResize() {
        return None;
    }
    // Occlusion includes covered and fully off-screen windows. Even with
    // no associated screen, the actual AppKit frame is available.
    let screen = native.screen().or_else(|| screen_for(primary))?;
    let base = screen.frame();
    let r = native.frame();
    let x = r.origin.x - base.origin.x;
    let y = base.origin.y + base.size.height - r.origin.y - r.size.height;
    let rect = Rect::new(
        gpui::point(gpui::px(x as f32), gpui::px(y as f32)),
        gpui::size(
            gpui::px(r.size.width as f32),
            gpui::px(r.size.height as f32),
        ),
    );
    Some((rect, screen_id(&screen), win.scale_factor()))
}

pub(super) fn apply(
    win: &mut Window,
    rect: Rect,
    _scale: f32,
    display: DisplayId,
    cx: &App,
) -> Result<()> {
    let native = native_window(win)?;
    let screen = screen_for(display).context(tr!(
        "移動先のディスプレイが見つかりません",
        "Destination display not found",
        "找不到目标显示器",
        "대상 디스플레이를 찾을 수 없습니다"
    ))?;
    let frame = screen.frame();
    let size = NSSize::new(rect.size.width.into(), rect.size.height.into());
    let origin = NSPoint::new(
        frame.origin.x + f64::from(rect.origin.x),
        frame.origin.y + frame.size.height - f64::from(rect.origin.y) - size.height,
    );
    let target = NSRect::new(origin, size);
    let previous = native.frame();
    let id = Window::window_handle(win);
    // setFrame:display: can synchronously re-enter GPUI's move and resize
    // callbacks. Release the app borrow first and respect intervening moves.
    cx.spawn(async move |cx| {
        if cx.update(|cx| cx.windows().contains(&id))
            && native.frame() == previous
            && screen.frame() == frame
            && !native.inLiveResize()
            && !native.isMiniaturized()
            && !native.styleMask().contains(NSWindowStyleMask::FullScreen)
        {
            native.setFrame_display(target, true);
        }
    })
    .detach();
    Ok(())
}
