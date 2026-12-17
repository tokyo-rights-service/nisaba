//! GPUI's X11 display is the entire X screen as it was at startup. Read
//! live monitor and desktop geometry on a separate connection so polling
//! never consumes events from GPUI's own queue.
use super::{Rect, valid};
use anyhow::{Result, bail, ensure};
use gpui::{Window, point, px, size};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::sync::OnceLock;
use x11rb::{
    connection::Connection,
    protocol::{
        randr::ConnectionExt as _,
        xproto::{Atom, AtomEnum, ConfigureWindowAux, ConnectionExt as _},
    },
    rust_connection::RustConnection,
};

struct Server {
    connection: RustConnection,
    root: u32,
    desktop: Atom,
    workarea: Atom,
    extents: Atom,
    randr_monitors: bool,
}

fn server() -> Result<&'static Server> {
    static SERVER: OnceLock<Server> = OnceLock::new();
    if let Some(server) = SERVER.get() {
        return Ok(server);
    }
    let (connection, index) = x11rb::connect(None)?;
    let root = connection.setup().roots[index].root;
    let desktop = connection
        .intern_atom(false, b"_NET_CURRENT_DESKTOP")?
        .reply()?
        .atom;
    let workarea = connection
        .intern_atom(false, b"_NET_WORKAREA")?
        .reply()?
        .atom;
    let extents = connection
        .intern_atom(false, b"_NET_FRAME_EXTENTS")?
        .reply()?
        .atom;
    let randr_monitors = connection
        .randr_query_version(1, 5)
        .ok()
        .and_then(|c| c.reply().ok())
        .is_some_and(|v| (v.major_version, v.minor_version) >= (1, 5));
    Ok(SERVER.get_or_init(|| Server {
        connection,
        root,
        desktop,
        workarea,
        extents,
        randr_monitors,
    }))
}

fn physical(x: i32, y: i32, width: u32, height: u32) -> Rect {
    Rect::new(
        point(px(x as f32), px(y as f32)),
        size(px(width as f32), px(height as f32)),
    )
}

impl Server {
    fn desktop_workarea(&self) -> Option<Rect> {
        let property = |atom, offset, count| {
            self.connection
                .get_property(false, self.root, atom, AtomEnum::CARDINAL, offset, count)
                .ok()?
                .reply()
                .ok()
        };
        let desktop = property(self.desktop, 0, 1)
            .and_then(|p| p.value32()?.next())
            .unwrap_or(0);
        let reply = property(self.workarea, desktop.checked_mul(4)?, 4)?;
        let mut values = reply.value32()?;
        let work = physical(
            values.next()? as i32,
            values.next()? as i32,
            values.next()?,
            values.next()?,
        );
        valid(work).then_some(work)
    }

    fn screens(&self, scale: f32) -> Result<Vec<(String, Rect)>> {
        let c = &self.connection;
        let geometry = c.get_geometry(self.root)?.reply()?;
        let root = physical(0, 0, geometry.width.into(), geometry.height.into());
        let work = self
            .desktop_workarea()
            .map(|r| r.intersect(&root))
            .filter(|r| valid(*r))
            .unwrap_or(root);
        let mut screens = Vec::new();
        if self.randr_monitors
            && let Ok(mut reply) = c.randr_get_monitors(self.root, true)?.reply()
        {
            reply.monitors.sort_by_key(|m| !m.primary);
            for m in reply.monitors {
                let area = physical(m.x.into(), m.y.into(), m.width.into(), m.height.into())
                    .intersect(&work);
                if valid(area) {
                    let atom = c.get_atom_name(m.name)?.reply()?;
                    let id = format!("x11:{}", String::from_utf8_lossy(&atom.name));
                    screens.push((id, area.map(|p| p / scale)));
                }
            }
        }
        if screens.is_empty() && valid(work) {
            screens.push(("x11:root".to_owned(), work.map(|p| p / scale)));
        }
        Ok(screens)
    }
}

// GPUI reports the original root in logical units. Infer its fixed
// scale once, before a RandR resize can change the physical dimensions.
pub(super) fn scale(logical: Rect) -> Option<f32> {
    let server = server().ok()?;
    let root = server
        .connection
        .setup()
        .roots
        .iter()
        .find(|s| s.root == server.root)?;
    let scale = f32::from(root.width_in_pixels) / f32::from(logical.size.width);
    (scale.is_finite() && scale > 0.).then_some(scale)
}

// Xft.dpi is a desktop-wide setting. GPUI reads it on launch only.
// An explicit GPUI scale (including "randr") overrides the X resource.
pub(super) fn xft_scale() -> Option<f32> {
    if std::env::var_os("GPUI_X11_SCALE_FACTOR").is_some_and(|s| !s.is_empty()) {
        return None;
    }
    let db =
        x11rb::resource_manager::new_from_resource_manager(&server().ok()?.connection).ok()??;
    let dpi = db.get_value::<f32>("Xft.dpi", "Xft.dpi").ok()??;
    (24.0..=768.0).contains(&dpi).then_some(dpi / 96.)
}

pub(super) fn monitors(scale: f32) -> Vec<(String, Rect)> {
    if !scale.is_finite() || scale <= 0. {
        return vec![];
    }
    server().and_then(|s| s.screens(scale)).unwrap_or_default()
}

fn device_rect(rect: Rect, scale: f32) -> Result<(i32, i32, u32, u32)> {
    ensure!(
        valid(rect) && scale.is_finite() && scale > 0.,
        tr!(
            "X11 の表示領域が不正です",
            "Invalid X11 display area",
            "X11 显示区域无效",
            "X11 표시 영역이 잘못되었습니다"
        )
    );
    let bounds = rect.to_device_pixels(scale);
    let x = i16::try_from(bounds.origin.x.0)?;
    let y = i16::try_from(bounds.origin.y.0)?;
    let width = u16::try_from(bounds.size.width.0.max(1))?;
    let height = u16::try_from(bounds.size.height.0.max(1))?;
    Ok((x.into(), y.into(), width.into(), height.into()))
}

fn window_id(win: &Window) -> Result<u32> {
    let RawWindowHandle::Xcb(handle) = HasWindowHandle::window_handle(win)?.as_raw() else {
        bail!(tr!(
            "X11 ウィンドウを取得できません",
            "Could not access the X11 window",
            "无法获取 X11 窗口",
            "X11 창을 가져올 수 없습니다"
        ));
    };
    Ok(handle.window.get())
}

// GPUI caches the requested origin on creation, and can ignore an origin
// delivered together with a resize. Ask X for the actual root coordinates.
pub(super) fn bounds(win: &Window) -> Option<(Rect, gpui::Size<gpui::Pixels>)> {
    let id = window_id(win).ok()?;
    let server = server().ok()?;
    let position = server
        .connection
        .translate_coordinates(id, server.root, 0, 0)
        .ok()?
        .reply()
        .ok()?;
    let extents = server
        .connection
        .get_property(false, id, server.extents, AtomEnum::CARDINAL, 0, 4)
        .ok()?
        .reply()
        .ok()?;
    let mut values = extents.value32().into_iter().flatten();
    let borders = std::array::from_fn(|_| values.next().unwrap_or(0) as f32);
    Some(client_frame(
        win.bounds(),
        position.dst_x,
        position.dst_y,
        borders,
        win.scale_factor(),
    ))
}

// ConfigureWindow positions the decorated frame but sizes the client.
// Reserve the frame margins in the work area so repeated restores keep
// the same client dimensions even with a server-side title bar.
fn client_frame(
    mut rect: Rect,
    x: i16,
    y: i16,
    [left, right, top, bottom]: [f32; 4],
    scale: f32,
) -> (Rect, gpui::Size<gpui::Pixels>) {
    rect.origin = point(
        px((f32::from(x) - left) / scale),
        px((f32::from(y) - top) / scale),
    );
    (
        rect,
        size(px((left + right) / scale), px((top + bottom) / scale)),
    )
}

pub(super) fn apply(win: &mut Window, rect: Rect, scale: f32) -> Result<()> {
    let id = window_id(win)?;
    let (x, y, width, height) = device_rect(rect, scale)?;
    let c = &server()?.connection;
    // GPUI ignores the origin of a ConfigureNotify that also changes the
    // size. Request a separate move so its persisted position stays current.
    let resize = c.configure_window(id, &ConfigureWindowAux::new().width(width).height(height))?;
    let move_to = c.configure_window(id, &ConfigureWindowAux::new().x(x).y(y))?;
    resize.check()?;
    move_to.check()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_extents_reserve_space_for_the_title_and_borders() {
        let (client, delta) = client_frame(physical(0, 0, 640, 400), 24, 72, [4., 6., 32., 8.], 2.);
        assert_eq!(client, physical(10, 20, 640, 400));
        assert_eq!(delta, size(px(5.), px(20.)));
    }

    #[test]
    fn monitor_units_round_trip_without_double_scaling() -> Result<()> {
        let monitor = physical(-1920, 0, 1920, 1080);
        let work = physical(-1920, 45, 3840, 1035);
        let rect = monitor.intersect(&work).map(|p| p / 1.5);
        assert_eq!(device_rect(rect, 1.5)?, (-1920, 45, 1920, 1035));
        assert!(device_rect(rect, f32::NAN).is_err());
        assert!(device_rect(physical(32768, 0, 640, 480), 1.).is_err());
        Ok(())
    }
}
