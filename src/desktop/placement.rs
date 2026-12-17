//! Window placement for the GPUI probe. All bounds are in GPUI
//! logical pixels. The platform applies the destination scale exactly once.
use gpui::{
    App, Bounds, DisplayId, Pixels, Point, Window, WindowBounds, WindowOptions, point, px, size,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{env, fs, io::Write, path::PathBuf};

mod live;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod x11;
pub(crate) use live::{center, changed, install, track};

type Rect = Bounds<Pixels>;

#[derive(Clone)]
struct Screen {
    id: DisplayId,
    uuid: Option<String>,
    work: Rect,
}

struct Saved {
    uuid: Option<String>,
    work: Rect,
    normal: Rect,
    maximized: bool,
    scale: f32,
}

pub(super) fn directory() -> Option<PathBuf> {
    if let Some(dir) = env::var_os("NISABA_STATE_DIR") {
        return (!dir.is_empty()).then(|| PathBuf::from(dir));
    }
    let home = || env::var_os("HOME").map(PathBuf::from);
    let base = if cfg!(target_os = "windows") {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)?
    } else if cfg!(target_os = "macos") {
        home()?.join("Library/Application Support")
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| home().map(|p| p.join(".config")))?
    };
    base.is_absolute().then(|| base.join("nisaba-dev"))
}

pub fn reset() -> anyhow::Result<()> {
    let dir = directory().ok_or_else(|| {
        anyhow::anyhow!(tr!(
            "設定の保存先がありません",
            "No settings location",
            "未指定设置保存位置",
            "설정 저장 위치가 없습니다"
        ))
    })?;
    reset_in(&dir)
}

fn reset_in(dir: &std::path::Path) -> anyhow::Result<()> {
    use std::io::Read;
    super::folders::check_directory(dir)?;
    let path = dir.canonicalize()?.join("window.json");
    if let Some(file) = super::macro_store::open_regular(&path, false)? {
        let mut bytes = Vec::new();
        (&file).take(8193).read_to_end(&mut bytes)?;
        anyhow::ensure!(
            bytes.len() <= 8192 && Saved::parse(&bytes).is_some(),
            tr!(
                "位置記録の形式を確認してください",
                "Check the saved window placement format",
                "请检查已保存的窗口位置记录格式",
                "저장된 창 위치 기록 형식을 확인하세요"
            )
        );
        drop(file);
        fs::remove_file(path)?;
    }
    Ok(())
}

fn valid(rect: Rect) -> bool {
    [
        rect.origin.x,
        rect.origin.y,
        rect.size.width,
        rect.size.height,
    ]
    .into_iter()
    .all(|p| f32::from(p).abs() <= 1_000_000.)
        && rect.size.width >= px(1.)
        && rect.size.height >= px(1.)
}

impl Saved {
    fn json(&self) -> Value {
        json!({
            "display": self.uuid,
            "work": self.work,
            "normal": self.normal,
            "maximized": self.maximized,
            "scale": self.scale
        })
    }

    fn parse(bytes: &[u8]) -> Option<Self> {
        Self::from_value(&serde_json::from_slice(bytes).ok()?)
    }

    fn from_value(data: &Value) -> Option<Self> {
        let saved = Self {
            uuid: Option::<String>::deserialize(data.get("display")?).ok()?,
            work: Rect::deserialize(data.get("work")?).ok()?,
            normal: Rect::deserialize(data.get("normal")?).ok()?,
            maximized: data.get("maximized")?.as_bool()?,
            scale: data.get("scale")?.as_f64()? as f32,
        };
        (valid(saved.work) && valid(saved.normal) && saved.scale.is_finite() && saved.scale > 0.)
            .then_some(saved)
    }

    fn save(&self, dir: PathBuf) -> std::io::Result<()> {
        fs::create_dir_all(&dir)?;
        let temp = dir.join(format!("window-{}.tmp", std::process::id()));
        let mut file = fs::File::create_new(&temp)?;
        let result = (|| {
            file.write_all(self.json().to_string().as_bytes())?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, dir.join("window.json"))
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
}

// Some platforms report the maximized frame even when asked for
// window_bounds(). Keep the last ordinary frame independently.
pub struct Normal {
    rect: Option<Rect>,
    // Conversion at the time the normal frame was measured. The desktop
    // DPI can change while this window is maximized or minimized.
    factor: f32,
}

impl Default for Normal {
    fn default() -> Self {
        Self::initial(None)
    }
}

impl Normal {
    pub fn initial(bounds: Option<WindowBounds>) -> Self {
        Self {
            rect: bounds.map(|b| b.get_bounds()).filter(|b| valid(*b)),
            factor: 1.,
        }
    }

    fn observe(&mut self, bounds: WindowBounds, maximized: bool, factor: f32) {
        if let WindowBounds::Windowed(frame) = bounds
            && !maximized
            && valid(frame)
        {
            self.rect = Some(frame);
            self.factor = factor;
        }
    }

    pub fn update(&mut self, win: &Window, cx: &App) {
        #[cfg(windows)]
        if windows::minimized(win) {
            return;
        }
        self.observe(
            win.window_bounds(),
            win.is_maximized() || win.is_fullscreen(),
            win.scale_factor() / live::display_scale(win, cx),
        );
    }

    fn capture(&mut self, win: &Window, cx: &App) -> Option<Saved> {
        self.update(win, cx);
        #[cfg(not(target_os = "linux"))]
        let display = win.display(cx)?;
        let bounds = win.window_bounds();
        let normal = self.rect.unwrap_or_else(|| bounds.get_bounds());
        #[cfg(target_os = "linux")]
        let normal = if !win.is_maximized() && !win.is_fullscreen() {
            let rect = x11::bounds(win).map_or(normal, |(rect, _)| rect);
            if valid(rect) {
                self.rect = Some(rect);
            }
            rect
        } else {
            normal
        };
        #[cfg(target_os = "linux")]
        let screen = largest_overlap(&screens(cx), normal)?.clone();
        #[cfg(not(target_os = "linux"))]
        let screen = Screen {
            id: display.id(),
            uuid: display.uuid().ok().map(|id| id.to_string()),
            work: display.visible_bounds(),
        };
        let factor = self.factor;
        let scale = win.scale_factor() / factor;
        let saved = Saved {
            uuid: screen.uuid,
            work: screen.work.map(|p| p * factor),
            normal: normal.map(|p| p * factor),
            maximized: matches!(bounds, WindowBounds::Maximized(_)) || win.is_maximized(),
            scale,
        };
        (valid(saved.work) && valid(saved.normal) && saved.scale.is_finite() && saved.scale > 0.)
            .then_some(saved)
    }

    /// Additional windows store placement with their view in the session.
    pub fn snapshot(&mut self, win: &Window, cx: &App) -> Option<Value> {
        self.capture(win, cx).map(|saved| saved.json())
    }

    pub fn remember(&mut self, win: &Window, cx: &App) -> anyhow::Result<()> {
        if let (Some(dir), Some(saved)) = (directory(), self.capture(win, cx)) {
            saved.save(dir)?;
        }
        Ok(())
    }
}

// Screens are ordered primary first, so ties (including zero overlap) prefer it.
fn target<'a>(screens: &'a [Screen], saved: &Saved) -> Option<&'a Screen> {
    if let Some(uuid) = &saved.uuid
        && let Some(same) = screens.iter().find(|s| s.uuid.as_ref() == Some(uuid))
    {
        return Some(same);
    }
    largest_overlap(screens, saved.normal)
}

fn largest_overlap(screens: &[Screen], rect: Rect) -> Option<&Screen> {
    screens.iter().rev().max_by(|a, b| {
        let area = |s: &Screen| {
            let overlap = s.work.intersect(&rect).size;
            f32::from(overlap.width) * f32::from(overlap.height)
        };
        area(a).total_cmp(&area(b))
    })
}

fn fit(work: Rect, saved: Option<&Saved>) -> WindowBounds {
    let mut rect = if let Some(old) = saved {
        let mut rect = old.normal;
        rect.origin = work.origin + (old.normal.origin - old.work.origin);
        rect
    } else {
        Bounds::centered_at(work.center(), size(px(1100.), px(710.)).min(&work.size))
    };
    rect.size = rect.size.max(&size(px(320.), px(200.))).min(&work.size);
    let free = work.size - rect.size;
    rect.origin.x = rect
        .origin
        .x
        .clamp(work.origin.x, work.origin.x + free.width);
    rect.origin.y = rect
        .origin
        .y
        .clamp(work.origin.y, work.origin.y + free.height);
    if saved.is_some_and(|s| s.maximized) {
        WindowBounds::Maximized(rect)
    } else {
        WindowBounds::Windowed(rect)
    }
}

fn screens(cx: &App) -> Vec<Screen> {
    let primary = cx.primary_display().map(|d| d.id());
    #[cfg(target_os = "linux")]
    if let Some(id) = primary
        && !live::monitors(cx).is_empty()
    {
        return live::monitors(cx)
            .iter()
            .map(|(name, work)| Screen {
                id,
                uuid: Some(name.clone()),
                work: *work,
            })
            .collect();
    }
    let mut screens: Vec<_> = cx
        .displays()
        .into_iter()
        .map(|d| Screen {
            id: d.id(),
            uuid: d.uuid().ok().map(|id| id.to_string()),
            work: d.visible_bounds(),
        })
        .filter(|s| valid(s.work))
        .collect();
    screens.sort_by_key(|s| Some(s.id) != primary);
    screens
}

pub fn options(cx: &App, restore: bool) -> WindowOptions {
    let screens = screens(cx);
    let saved = directory().filter(|_| restore).and_then(|dir| {
        let path = dir.join("window.json");
        if fs::metadata(&path).ok()?.len() > 8192 {
            return None;
        }
        Saved::parse(&fs::read(path).ok()?)
    });
    let screen = saved
        .as_ref()
        .and_then(|s| target(&screens, s))
        .or_else(|| screens.first());
    WindowOptions {
        display_id: screen.map(|s| s.id),
        window_bounds: screen.map(|s| fit(s.work, saved.as_ref())),
        ..Default::default()
    }
}

pub(super) fn valid_placement(value: &Value) -> bool {
    Saved::from_value(value).is_some()
}

pub fn secondary_options(
    cx: &App,
    saved: Option<&Value>,
    primary: Option<Rect>,
    ordinal: usize,
    occupied: &[Rect],
) -> WindowOptions {
    let screens = screens(cx);
    let saved = saved.and_then(Saved::from_value);
    let primary = primary.filter(|r| valid(*r));
    let screen = saved
        .as_ref()
        .and_then(|s| target(&screens, s))
        .or_else(|| primary.and_then(|r| largest_overlap(&screens, r)))
        .or_else(|| screens.first());
    WindowOptions {
        display_id: screen.map(|s| s.id),
        window_bounds: screen
            .map(|s| secondary_bounds(s.work, saved.as_ref(), primary, ordinal, occupied)),
        ..Default::default()
    }
}

fn secondary_bounds(
    work: Rect,
    saved: Option<&Saved>,
    primary: Option<Rect>,
    ordinal: usize,
    occupied: &[Rect],
) -> WindowBounds {
    let bounds = fit(work, saved);
    let mut rect = bounds.get_bounds();
    let clear = |origin: Point<Pixels>, gap: Pixels| {
        primary.iter().chain(occupied).all(|other| {
            (other.origin.x - origin.x).abs() >= gap || (other.origin.y - origin.y).abs() >= gap
        })
    };
    // Newly created views follow the main window on its current screen.
    if saved.is_none() {
        rect.size = rect
            .size
            .min(&size(work.size.width * 0.85, work.size.height * 0.85))
            .max(&size(px(320.), px(200.)))
            .min(&work.size);
        if let Some(parent) = primary {
            rect.origin = parent.origin;
        }
    }
    let free = work.size - rect.size;
    let step = px(32. * (1 + ordinal % 8) as f32);
    let offset = |pos: Pixels, start: Pixels, room: Pixels| {
        let end = start + room;
        if pos + step <= end || pos - start < end - pos {
            (pos + step).clamp(start, end)
        } else {
            (pos - step).clamp(start, end)
        }
    };
    rect.origin.x = offset(rect.origin.x, work.origin.x, free.width);
    rect.origin.y = offset(rect.origin.y, work.origin.y, free.height);
    // A removed monitor can clamp many windows to the same corner. Even the
    // usual cascade can land on another frame, especially at the work edges.
    // Keep the saved position if possible. Try different rows first and
    // accept smaller gaps on cramped screens, retaining the fitted size.
    for gap in [px(16.), px(1.)] {
        if saved.is_some() && clear(bounds.get_bounds().origin, gap) {
            return bounds;
        }
        if clear(rect.origin, gap) {
            break;
        }
        let slots = |start: Pixels, room: Pixels| {
            let steps = (f32::from(room) / f32::from(gap)).ceil() as usize;
            (0..=steps).map(move |i| start + (gap * i as f32).min(room))
        };
        if let Some(origin) = slots(work.origin.x, free.width)
            .flat_map(|x| slots(work.origin.y, free.height).map(move |y| point(x, y)))
            .find(|&p| clear(p, gap))
        {
            rect.origin = origin;
            break;
        }
    }
    if saved.is_some_and(|s| s.maximized) {
        WindowBounds::Maximized(rect)
    } else {
        WindowBounds::Windowed(rect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    fn left() -> Saved {
        Saved {
            uuid: Some("left".into()),
            work: rect(-1920., 24., 1920., 1056.),
            normal: rect(-1700., 48., 980., 650.),
            maximized: false,
            scale: 2.,
        }
    }

    #[test]
    fn preference_reset_only_removes_a_valid_window_record() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        fs::write(root.join("window.json"), "invalid")?;
        assert!(reset_in(root).is_err());
        assert_eq!(fs::read(root.join("window.json"))?, b"invalid");
        fs::write(root.join("window.json"), left().json().to_string())?;
        fs::write(root.join("display.json"), "display")?;
        reset_in(root)?;
        assert!(!root.join("window.json").exists());
        assert_eq!(fs::read(root.join("display.json"))?, b"display");
        Ok(())
    }

    #[test]
    fn same_display_preserves_negative_origin_and_scale_independent_size() {
        let saved = Saved::parse(&left().json().to_string().into_bytes()).unwrap();
        assert_eq!(
            fit(saved.work, Some(&saved)),
            WindowBounds::Windowed(saved.normal)
        );
        assert_eq!(
            fit(rect(0., 0., 1600., 900.), Some(&saved)).get_bounds(),
            rect(220., 24., 980., 650.)
        );
    }

    #[test]
    fn shrink_clamps_restore_bounds_before_maximizing() {
        let mut old = left();
        old.maximized = true;
        let work = rect(10., 8., 780., 660.);
        assert_eq!(
            fit(work, Some(&old)),
            WindowBounds::Maximized(rect(10., 18., 780., 650.))
        );
        let tiny = rect(-50., 2., 100., 80.);
        assert_eq!(fit(tiny, Some(&old)), WindowBounds::Maximized(tiny));
    }

    #[test]
    fn detached_display_uses_largest_overlap_then_primary() {
        let mut old = left();
        let screens = [
            Screen {
                id: DisplayId::new(1),
                uuid: Some("main".into()),
                work: rect(0., 0., 1200., 900.),
            },
            Screen {
                id: DisplayId::new(2),
                uuid: Some("second".into()),
                work: rect(1200., 0., 1200., 900.),
            },
        ];
        assert!(target(&screens, &old).unwrap().id == screens[0].id);
        old.normal.origin.x = px(1100.);
        assert!(target(&screens, &old).unwrap().id == screens[1].id);
        old.uuid = Some("main".into());
        assert!(target(&screens, &old).unwrap().id == screens[0].id);
    }

    #[test]
    fn maximized_and_fullscreen_do_not_replace_normal_frame() {
        let mut frame = Normal::initial(None);
        let old = left();
        frame.observe(WindowBounds::Windowed(old.normal), false, 1.);
        for mode in [
            WindowBounds::Maximized(old.work),
            WindowBounds::Windowed(old.work),
            WindowBounds::Fullscreen(old.work),
        ] {
            frame.observe(mode, true, 0.8);
            assert_eq!(frame.rect, Some(old.normal));
            assert_eq!(frame.factor, 1.);
        }
        frame.observe(WindowBounds::Windowed(old.work), false, 0.8);
        assert_eq!(frame.rect, Some(old.work));
        assert_eq!(frame.factor, 0.8);
    }

    #[test]
    fn invalid_state_uses_centered_default() {
        assert!(Saved::parse(b"{").is_none());
        let mut old = left();
        old.normal.size.width = px(-100.);
        assert!(Saved::parse(old.json().to_string().as_bytes()).is_none());
        assert_eq!(
            fit(rect(0., 20., 1300., 810.), None).get_bounds(),
            rect(100., 70., 1100., 710.)
        );
    }

    #[test]
    fn session_geometry_rejects_invalid_display_bounds_and_scale() {
        let mut data = left().json();
        data["display"] = Value::Null;
        assert!(Saved::from_value(&data).is_some());
        for (field, bad) in [
            ("display", json!(1)),
            ("work", json!(rect(0., 0., 1., 0.))),
            ("normal", json!(rect(1_000_001., 0., 10., 10.))),
            ("maximized", json!("true")),
            ("scale", json!(1e100)),
            ("scale", json!(-1)),
        ] {
            let mut broken = data.clone();
            broken[field] = bad;
            assert!(Saved::from_value(&broken).is_none(), "{field}");
        }
    }

    #[test]
    fn secondary_frames_follow_main_window_and_stay_inside_work_area() {
        let work = rect(-1400., 20., 1400., 910.);
        let primary = Some(rect(-1100., 220., 1100., 710.));
        let first = secondary_bounds(work, None, primary, 0, &[]).get_bounds();
        let next = secondary_bounds(work, None, primary, 1, &[first]).get_bounds();
        assert_eq!(first, rect(-1132., 188., 1100., 710.));
        assert_ne!(first, next);
        for work in [
            work,
            rect(10., 15., 1160., 780.),
            rect(-100., 30., 100., 150.),
        ] {
            let frame = secondary_bounds(work, None, Some(work), usize::MAX, &[]).get_bounds();
            assert_eq!(work.intersect(&frame), frame);
        }
    }

    #[test]
    fn secondary_restores_its_own_monitor_and_offsets_coincident_frames() {
        let mut old = left();
        old.maximized = true;
        let main = Some(rect(100., 45., 860., 540.));
        assert_eq!(
            secondary_bounds(old.work, Some(&old), main, 1, &[]),
            WindowBounds::Maximized(old.normal)
        );
        let shifted = secondary_bounds(old.work, Some(&old), Some(old.normal), 0, &[]);
        assert_eq!(
            shifted,
            WindowBounds::Maximized(rect(-1668., 80., 980., 650.))
        );
        let removed = rect(0., 0., 680., 520.);
        assert_eq!(
            secondary_bounds(removed, Some(&old), Some(removed), 0, &[]),
            WindowBounds::Maximized(removed)
        );
    }

    #[test]
    fn windows_clamped_to_the_same_edge_spread_and_stay_put_on_restart() {
        let work = rect(-1028., -650., 1028., 650.);
        let mut old = left();
        old.maximized = true;
        let primary = rect(-1028., -650., 850., 540.);
        let mut placed = vec![];
        for ordinal in 0..3 {
            let placement = secondary_bounds(work, Some(&old), Some(primary), ordinal, &placed);
            let WindowBounds::Maximized(frame) = placement else {
                panic!("lost maximized state");
            };
            assert_eq!(work.intersect(&frame), frame);
            assert_eq!(frame.size, old.normal.size);
            assert!((frame.origin.x - primary.origin.x).abs() >= px(16.));
            for other in &placed {
                assert!((frame.origin.x - other.origin.x).abs() >= px(16.));
            }
            let subsequent = Saved {
                work,
                normal: frame,
                ..left()
            };
            assert_eq!(
                secondary_bounds(work, Some(&subsequent), Some(primary), ordinal, &placed),
                WindowBounds::Windowed(frame)
            );
            placed.push(frame);
        }
    }

    #[test]
    fn secondary_frames_use_the_remaining_space_on_small_screens() {
        let old = left();
        let work = rect(-10., 20., 980., 657.);
        let mut placed = vec![];
        for ordinal in 0..4 {
            let frame = secondary_bounds(work, Some(&old), None, ordinal, &placed).get_bounds();
            assert_eq!(work.intersect(&frame), frame);
            assert!(placed.iter().all(|other| other.origin != frame.origin));
            let subsequent = Saved {
                work,
                normal: frame,
                ..left()
            };
            assert_eq!(
                secondary_bounds(work, Some(&subsequent), None, ordinal, &placed).get_bounds(),
                frame
            );
            placed.push(frame);
        }
        let tiny = rect(-140., 0., 130., 150.);
        assert_eq!(
            secondary_bounds(tiny, Some(&old), Some(tiny), 1, &[tiny]),
            WindowBounds::Windowed(tiny)
        );
    }
}
