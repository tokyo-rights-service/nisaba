//! Windows reports each monitor in its own DPI units. Use the real outer
//! frame (including the title bar), not GPUI's client or restore rectangle.
use super::Rect;
use anyhow::{Context, Result, bail, ensure};
use gpui::{AnyWindowHandle, AsyncApp, DisplayId, Window, point, px, size};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromWindow},
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::{
            GetWindowRect, IsIconic, IsZoomed, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER,
            SetWindowPos,
        },
    },
};

fn hwnd(win: &Window) -> Result<HWND> {
    let handle = HasWindowHandle::window_handle(win).ok().context(tr!(
        "Windows の窓を取得できません",
        "Could not access the Windows window handle",
        "无法获取 Windows 窗口句柄",
        "Windows 창 핸들을 가져올 수 없습니다"
    ))?;
    let RawWindowHandle::Win32(raw) = handle.as_raw() else {
        bail!(tr!(
            "Windows の窓を取得できません",
            "Could not access the Windows window handle",
            "无法获取 Windows 窗口句柄",
            "Windows 창 핸들을 가져올 수 없습니다"
        ));
    };
    Ok(raw.hwnd.get() as HWND)
}

pub(super) fn minimized(win: &Window) -> bool {
    hwnd(win).is_ok_and(|h| unsafe { IsIconic(h) != 0 })
}

pub(super) fn frame(win: &Window) -> Option<(Rect, Option<DisplayId>, f32)> {
    let h = hwnd(win).ok()?;
    let mut r = RECT::default();
    // The HWND belongs to the live GPUI window. Monitor handles are
    // queried afresh, never reused after a topology change.
    let monitor = unsafe {
        if IsIconic(h) != 0 || GetWindowRect(h, &mut r) == 0 {
            return None;
        }
        MonitorFromWindow(h, MONITOR_DEFAULTTOPRIMARY)
    };
    let mut scale = win.scale_factor();
    if !monitor.is_null() {
        let (mut x, mut y) = (0, 0);
        if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) } >= 0 && x != 0 {
            scale = x as f32 / 96.;
        }
    }
    let logical = |n: i32| px(n as f32 / scale);
    let rect = Rect::new(
        point(logical(r.left), logical(r.top)),
        size(logical(r.right - r.left), logical(r.bottom - r.top)),
    );
    let id = (!monitor.is_null()).then(|| DisplayId::new(monitor as u64));
    Some((rect, id, scale))
}

// SetWindowPos sends synchronous WM_MOVE/WM_SIZE callbacks. Release the
// GPUI application and window borrows before calling it on the UI thread.
pub(super) fn apply(
    handle: AnyWindowHandle,
    rect: Rect,
    scale: f32,
    cx: &mut AsyncApp,
) -> Result<()> {
    let h = handle.update(cx, |_, win, _| hwnd(win))??;
    let r = rect.to_device_pixels(scale);
    ensure!(
        r.size.width.0 > 0 && r.size.height.0 > 0,
        tr!(
            "無効なウィンドウサイズです",
            "Invalid window size",
            "窗口大小无效",
            "창 크기가 잘못되었습니다"
        )
    );
    // No await or message pump between acquiring the handle and using it.
    unsafe {
        if IsIconic(h) != 0 || IsZoomed(h) != 0 {
            return Ok(());
        }
        if SetWindowPos(
            h,
            std::ptr::null_mut(),
            r.origin.x.0,
            r.origin.y.0,
            r.size.width.0,
            r.size.height.0,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER,
        ) == 0
        {
            return Err(std::io::Error::last_os_error()).context(tr!(
                "窓を移動できません",
                "Could not move the window",
                "无法移动窗口",
                "창을 이동할 수 없습니다"
            ));
        }
    }
    Ok(())
}
