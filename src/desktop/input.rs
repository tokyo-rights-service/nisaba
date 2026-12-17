//! GPUI input probe. Parent views see committed text and UTF-8 byte positions.
//! Only the platform boundary uses UTF-16; composition is local to this view.
mod guides;
mod horizontal;
mod markup;
mod mirror;
pub use markup::Scrolled;
pub use mirror::mirror_selection;
mod multi;
mod paging;
pub use paging::NearEnd;
mod selection;
mod vertical;
use selection::{Drag, adjacent};
use vertical::Vertical;

#[derive(Clone)]
pub struct PasteRequest {
    spans: Vec<multi::Span>,
    pub text: String,
    pub lines: usize,
}
impl EventEmitter<PasteRequest> for Input {}

use crate::{scrollbar::THICKNESS, theme::rgb};
use gpui::{
    Bounds, ClipboardItem, ContentMask, Context, CursorStyle, ElementInputHandler,
    EntityInputHandler, EventEmitter, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, Pixels, Point, ScrollEvent, ShapedLine, TextAlign, TextRun, UTF16Selection,
    Window, canvas, div, fill, point, prelude::*, px, size,
};
use guides::Guides;
pub use guides::Toggle;
use horizontal::{Bar, Grab};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

use nisaba::macros::{Motion, Step, Tabs};

struct Scrollbars {
    horizontal: Option<(gpui::Hitbox, Bar)>,
    vertical: Option<(gpui::Hitbox, Vertical)>,
}

pub enum Recorded {
    Command(Step),
    Unsupported,
}
impl EventEmitter<Recorded> for Input {}
fn record_commit(valid: bool, text: &str) -> Option<Recorded> {
    if text.is_empty() {
        None
    } else if !valid || text.len() > nisaba::macros::MAX_TEXT {
        Some(Recorded::Unsupported)
    } else {
        Some(Recorded::Command(Step::Text(text.to_owned())))
    }
}

pub struct Changed;
impl EventEmitter<Changed> for Input {}

// Round a UTF-16 offset inside a surrogate pair down to its start.
fn byte_offset(text: &str, units: usize) -> usize {
    let mut consumed = 0;
    for (byte, ch) in text.char_indices() {
        consumed += ch.len_utf16();
        if consumed > units {
            return byte;
        }
    }
    text.len()
}

fn byte_range(text: &str, range: Range<usize>) -> Range<usize> {
    let start = byte_offset(text, range.start);
    start..byte_offset(text, range.end).max(start)
}

fn units(text: &str, range: Range<usize>) -> Range<usize> {
    let start = text[..range.start].encode_utf16().count();
    start..start + text[range].encode_utf16().count()
}

#[derive(Default)]
struct Draft {
    rectangle: bool,
    spans: Vec<multi::Span>,
    text: String,
    anchor: usize,
    head: usize,
    ime: Option<Composition>,
}

struct Composition {
    // Allows cancellation even when the IME replaced a nonempty selection.
    original: String,
    broadcast: bool,
    anchor: usize,
    head: usize,
    marked: Range<usize>,
}

fn ordered(a: usize, b: usize) -> Range<usize> {
    a.min(b)..a.max(b)
}

impl Draft {
    fn selection(&self) -> Range<usize> {
        ordered(self.anchor, self.head)
    }

    fn target(&self, range: Option<Range<usize>>) -> Range<usize> {
        range
            .map(|r| byte_range(&self.text, r))
            .or_else(|| self.ime.as_ref().map(|i| i.marked.clone()))
            .unwrap_or_else(|| self.selection())
    }

    fn cancel(&mut self) {
        if let Some(old) = self.ime.take() {
            self.text = old.original;
            self.anchor = old.anchor;
            self.head = old.head;
        }
    }

    fn mark(&mut self, range: Option<Range<usize>>, text: &str, selected: Option<Range<usize>>) {
        if text.is_empty() {
            self.cancel();
            return;
        }
        let range = self.target(range);
        let start = range.start;
        let broadcast = range == self.selection();
        let ime = self.ime.get_or_insert_with(|| Composition {
            broadcast,
            original: self.text.clone(),
            anchor: self.anchor,
            head: self.head,
            marked: 0..0,
        });
        if !ime.marked.is_empty() && (range.start < ime.marked.start || range.end > ime.marked.end)
        {
            ime.broadcast = false;
        }
        self.text.replace_range(range, text);
        ime.marked = start..start + text.len();
        let span = selected
            .map(|r| byte_range(text, r))
            .unwrap_or(text.len()..text.len());
        self.anchor = start + span.start;
        self.head = start + span.end;
    }

    // A platform can replace only the last segment of an ongoing conversion.
    // Derive the full confirmed insertion from the original selection.
    fn recorded_commit(&self, target: Range<usize>, text: &str) -> Option<Recorded> {
        if text.is_empty() {
            return None;
        }
        let Some(ime) = &self.ime else {
            return record_commit(target == self.selection(), text);
        };
        let old = ordered(ime.anchor, ime.head);
        let suffix = &ime.original[old.end..];
        let Some(end) = self.text.len().checked_sub(suffix.len()) else {
            return Some(Recorded::Unsupported);
        };
        if !ime.broadcast
            || target.start < old.start
            || target.end > end
            || !self.text.starts_with(&ime.original[..old.start])
            || !self.text.ends_with(suffix)
        {
            return Some(Recorded::Unsupported);
        }
        let inserted = [
            &self.text[old.start..target.start],
            text,
            &self.text[target.end..end],
        ];
        if inserted.iter().map(|s| s.len()).sum::<usize>() > nisaba::macros::MAX_TEXT {
            return Some(Recorded::Unsupported);
        }
        Some(Recorded::Command(Step::Text(inserted.concat())))
    }

    fn commit(&mut self, range: Option<Range<usize>>, text: &str) -> bool {
        if self.ime.is_some() && text.is_empty() && range.is_none() {
            self.cancel();
            return false;
        }
        let target = self.target(range);
        if self.ime.is_none() && !self.spans.is_empty() {
            if target == self.selection() {
                return self.replace_many(&[text]);
            }
            self.spans.clear();
        }
        if let Some(ime) = &mut self.ime
            && (target.start < ime.marked.start || target.end > ime.marked.end)
        {
            ime.broadcast = false;
        }
        let changed = self.text[target.clone()] != *text;
        self.head = target.start + text.len();
        self.anchor = self.head;
        self.text.replace_range(target, text);
        self.ime.take().map_or(changed, |ime| self.finish_ime(ime))
    }

    fn adjacent(&self, right: bool) -> usize {
        adjacent(&self.text, self.head, right)
    }

    fn newline(&self, crlf: bool) -> &'static str {
        let at = self.text[..self.head]
            .rfind(['\r', '\n'])
            .or_else(|| self.text.find(['\r', '\n']));
        match at {
            Some(i) if self.text[i..].starts_with("\r\n") || self.text[..=i].ends_with("\r\n") => {
                "\r\n"
            }
            Some(i) if self.text.as_bytes()[i] == b'\r' => "\r",
            _ if at.is_none() && crlf => "\r\n",
            _ => "\n",
        }
    }
}

// Bound shaping work on unusually long lines without inserting newlines or
// separating a base character from combining marks in the next visual row.
#[derive(Default)]
struct Wraps {
    columns: std::collections::BTreeMap<usize, usize>,
    tabs: Tabs,
    widest: usize,
    // Single-line fields lay out the same bounded chunks side by side.
    chunk_offsets: Vec<Pixels>,
}

fn push_line(rows: &mut Vec<Range<usize>>, wraps: &mut Wraps, text: &str, range: Range<usize>) {
    const WRAP_BYTES: usize = 4096;
    let mut start = range.start;
    if range.len() > WRAP_BYTES {
        let mut col = 0;
        for (offset, g) in text[range.clone()].grapheme_indices(true) {
            let at = range.start + offset;
            if at - start >= WRAP_BYTES {
                rows.push(start..at);
                start = at;
                wraps.columns.insert(at, col);
            }
            col = wraps.tabs.advance(col, g);
        }
    }
    rows.push(start..range.end);
}

fn lines(text: &str, tabs: Tabs) -> (Vec<Range<usize>>, Wraps) {
    let mut wraps = Wraps {
        tabs,
        ..Default::default()
    };
    let mut rows = Vec::new();
    let mut start = 0;
    for (i, ch) in text.match_indices(['\n', '\r']) {
        if i < start {
            continue;
        }
        push_line(&mut rows, &mut wraps, text, start..i);
        start = i + 1;
        if ch == "\r" && text.as_bytes().get(start) == Some(&b'\n') {
            start += 1;
        }
    }
    push_line(&mut rows, &mut wraps, text, start..text.len());
    // Seed the width estimate with a likely long row, even below the fold.
    wraps.widest = rows
        .iter()
        .enumerate()
        .max_by_key(|(_, r)| r.len())
        .unwrap()
        .0;
    (rows, wraps)
}

// One entry per grapheme boundary. Expanded tabs and IME underlines are visual
// only; cursor movement and changes always use original document positions.
fn expand(line: &str, mut col: usize, tabs: Tabs) -> (String, Vec<(usize, usize)>) {
    let mut displayed = String::with_capacity(line.len());
    let mut stops = Vec::new();
    for (i, g) in line.grapheme_indices(true) {
        stops.push((i, displayed.len()));
        let next = tabs.advance(col, g);
        if g == "\t" {
            displayed.extend(std::iter::repeat_n(' ', next - col));
        } else {
            displayed.push_str(g);
        }
        col = next;
    }
    stops.push((line.len(), displayed.len()));
    (displayed, stops)
}

struct Line {
    tabs: Tabs,
    range: Range<usize>,
    shaped: ShapedLine,
    stops: Vec<(usize, usize)>,
    origin: Point<Pixels>,
}

impl Line {
    fn new(
        text: &str,
        range: Range<usize>,
        wraps: &Wraps,
        style: &gpui::TextStyle,
        window: &Window,
    ) -> Self {
        let (display, stops) = expand(
            &text[range.clone()],
            wraps.columns.get(&range.start).copied().unwrap_or_default(),
            wraps.tabs,
        );
        let run = TextRun {
            len: display.len(),
            font: style.font(),
            color: rgb(0x422d22).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let shaped = window
            .text_system()
            .shape_line(display.into(), font_size, &[run], None);
        Self {
            tabs: wraps.tabs,
            range,
            shaped,
            stops,
            origin: Point::default(),
        }
    }

    fn x(&self, byte: usize) -> Pixels {
        let byte = byte.clamp(self.range.start, self.range.end) - self.range.start;
        let i = self.stops.partition_point(|&(from, _)| from <= byte) - 1;
        self.origin.x + self.shaped.x_for_index(self.stops[i].1)
    }

    fn hit(&self, x: Pixels) -> usize {
        let x = (x - self.origin.x).max(px(0.));
        let mut pos = self
            .stops
            .partition_point(|&(_, to)| self.shaped.x_for_index(to) <= x)
            .saturating_sub(1);
        if let Some(&(_, end)) = self.stops.get(pos + 1) {
            let left = self.shaped.x_for_index(self.stops[pos].1);
            if x - left > self.shaped.x_for_index(end) - x {
                pos += 1;
            }
        }
        self.range.start + self.stops[pos].0
    }

    fn bounds(&self, range: Range<usize>, height: Pixels) -> Bounds<Pixels> {
        let a = self.x(range.start);
        let b = self.x(range.end);
        Bounds::new(
            point(a.min(b), self.origin.y),
            size((a.max(b) - a.min(b)).max(px(1.)), height),
        )
    }
}

#[derive(Clone, Copy, Default)]
pub struct ViewState {
    pub anchor: usize,
    pub head: usize,
    pub(super) scroll: Option<Point<Pixels>>,
}

impl ViewState {
    pub fn select(anchor: usize, head: usize) -> Self {
        Self {
            anchor,
            head,
            scroll: None,
        }
    }
}

pub struct Input {
    markup: markup::Markup,
    recording: bool,
    record_goal: Option<usize>,
    pub blocked: bool,
    matches: Vec<Range<usize>>,
    guides: Guides,
    single_line: bool,
    crlf: bool,
    focus: FocusHandle,
    draft: Draft,
    rows: Vec<Range<usize>>,
    wraps: Wraps,
    family: Option<String>,
    font_size: u8,
    body: Option<Bounds<Pixels>>,
    visible: Vec<Line>,
    height: Pixels,
    scroll: Point<Pixels>,
    pending_page: Option<paging::Request>,
    horizontal_grab: Grab,
    vertical_grab: Grab,
    reveal: bool,
    dragging: Option<Drag>,
    space: Pixels,
    style: gpui::TextStyle,
    goal_x: Option<Pixels>,
}

impl Input {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            markup: Default::default(),
            recording: false,
            record_goal: None,
            blocked: false,
            guides: Guides::default(),
            matches: vec![],
            single_line: false,
            crlf: cfg!(windows),
            focus: cx.focus_handle(),
            draft: Draft::default(),
            rows: lines("", Tabs::default()).0,
            wraps: Wraps::default(),
            family: None,
            font_size: 14,
            body: None,
            visible: Vec::new(),
            height: px(24.),
            scroll: Point::default(),
            pending_page: None,
            horizontal_grab: Grab::default(),
            vertical_grab: Grab::default(),
            reveal: true,
            dragging: None,
            space: px(7.),
            style: gpui::TextStyle::default(),
            goal_x: None,
        }
    }

    /// Layout changes are not document edits. Keep selections, composition
    /// and search ranges anchored to the same committed byte positions.
    pub fn configure_text(
        &mut self,
        family: Option<String>,
        size: u8,
        tab_width: usize,
        cx: &mut Context<Self>,
    ) {
        let tabs = Tabs::new(tab_width);
        let size = size.clamp(10, 32);
        if self.family == family && self.font_size == size && self.wraps.tabs == tabs {
            return;
        }
        self.family = family;
        self.font_size = size;
        if self.wraps.tabs != tabs {
            self.draft.retab(tabs);
            (self.rows, self.wraps) = lines(&self.draft.text, tabs);
            self.measure(cx);
        }
        self.visible.clear();
        self.dragging = None;
        self.horizontal_grab.set(None);
        self.vertical_grab.set(None);
        self.reveal = true;
        self.goal_x = None;
        self.record_goal = None;
        cx.notify();
    }

    pub fn inherit_display(&mut self, source: &gpui::Entity<Input>, cx: &mut Context<Self>) {
        let from = source.read(cx);
        self.crlf = from.crlf;
        let options = from.settings().options.clone();
        let display = from.settings().display.clone();
        self.configure_text(
            from.family.clone(),
            options.font_size,
            options.tab_width,
            cx,
        );
        self.settings_mut().display = display;
        self.settings_mut().options = options;
    }

    pub fn filter(cx: &mut Context<Self>) -> Self {
        Self {
            single_line: true,
            ..Self::new(cx)
        }
    }
    pub fn focused(&self, win: &Window) -> bool {
        self.focus.is_focused(win)
    }

    pub fn set(&mut self, text: String, selection: ViewState, cx: &mut Context<Self>) {
        self.guides.clear();
        self.set_content(text, selection, cx)
    }

    fn set_content(&mut self, text: String, selection: ViewState, cx: &mut Context<Self>) {
        let anchor = text.floor_char_boundary(selection.anchor.min(text.len()));
        let head = text.floor_char_boundary(selection.head.min(text.len()));
        self.markup = Default::default();
        self.draft = Draft {
            text,
            anchor,
            head,
            ime: None,
            spans: Vec::new(),
            rectangle: false,
        };
        self.dragging = None;
        self.record_goal = None;
        self.scroll = selection.scroll.unwrap_or_default();
        self.invalidate(cx);
        self.reveal = selection.scroll.is_none();
    }

    pub fn text(&self) -> &str {
        self.draft
            .ime
            .as_ref()
            .map_or(&self.draft.text, |i| &i.original)
    }
    pub fn state(&self) -> ViewState {
        let (anchor, head) = self
            .draft
            .ime
            .as_ref()
            .map_or((self.draft.anchor, self.draft.head), |i| (i.anchor, i.head));
        ViewState {
            anchor,
            head,
            scroll: Some(self.scroll),
        }
    }
    pub fn composing(&self) -> bool {
        self.draft.ime.is_some()
    }
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        window.notify_text_input_changed(&self.focus);
    }

    pub fn plain_selection(&self) -> bool {
        self.draft.spans.is_empty()
    }
    pub fn highlights(&mut self, ranges: Vec<Range<usize>>, cx: &mut Context<Self>) {
        self.matches = ranges;
        cx.notify();
    }
    pub fn select_match(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.restore_selection(ViewState::select(range.start, range.end), cx);
    }

    // The source and page are unchanged. Preserve derived layout, inline
    // markup and search highlights, including for a reversed selection.
    pub fn restore_selection(&mut self, state: ViewState, cx: &mut Context<Self>) {
        self.pending_page = None;
        if self.composing()
            || !self.draft.text.is_char_boundary(state.anchor)
            || !self.draft.text.is_char_boundary(state.head)
        {
            return;
        }
        self.record_goal = None;
        self.draft.anchor = state.anchor;
        self.draft.head = state.head;
        self.draft.spans.clear();
        self.draft.rectangle = false;
        self.dragging = None;
        self.goal_x = None;
        if let Some(scroll) = state.scroll {
            self.scroll = scroll;
        }
        self.reveal = state.scroll.is_none();
        cx.notify();
    }
    fn invalidate(&mut self, cx: &mut Context<Self>) {
        self.pending_page = None;
        self.horizontal_grab.set(None);
        self.vertical_grab.set(None);
        self.matches.clear();
        self.measure(cx);
        (self.rows, self.wraps) = lines(&self.draft.text, self.wraps.tabs);
        self.visible.clear();
        self.reveal = true;
        self.goal_x = None;
        cx.notify();
    }

    fn edited(&mut self, changed: bool, window: &Window, cx: &mut Context<Self>) {
        self.dragging = None;
        self.invalidate(cx);
        window.notify_text_input_changed(&self.focus);
        if changed {
            self.markup.marks.clear();
            self.record_goal = None;
            cx.emit(Changed);
        }
    }

    fn jump(&mut self, byte: usize, extend: bool, window: &Window, cx: &mut Context<Self>) {
        self.pending_page = None;
        if !extend {
            self.draft.anchor = byte;
        }
        self.draft.head = byte;
        self.reveal = true;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn point_to_byte(&self, pos: Point<Pixels>) -> Option<usize> {
        let first = self.visible.first()?;
        let index = if self.wraps.chunk_offsets.is_empty() {
            ((pos.y - first.origin.y) / self.height).floor().max(0.) as usize
        } else {
            self.visible
                .partition_point(|line| line.origin.x <= pos.x)
                .saturating_sub(1)
        };
        self.visible
            .get(index)
            .or_else(|| self.visible.last())
            .map(|line| line.hit(pos.x))
    }

    pub fn set_recording(&mut self, on: bool) {
        self.record_goal = None;
        self.recording = on;
        self.dragging = None;
    }
    fn recording_source(&self) -> bool {
        self.recording && self.guides.enabled()
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.guides.enabled() && !self.body.is_some_and(|body| body.contains(&e.position)) {
            return;
        }
        if self.blocked {
            return;
        }
        self.focus(w, cx);
        if self.composing() || self.recording_source() {
            return;
        }
        self.begin_drag(e, w, cx);
    }

    fn cursor_row(&self) -> usize {
        self.rows
            .partition_point(|span| span.start <= self.draft.head)
            - 1
    }

    fn key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.blocked {
            return;
        }
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        if self.composing() {
            if key == "escape" {
                self.draft.cancel();
                self.edited(false, w, cx);
                w.prevent_default();
                cx.stop_propagation();
            }
            return;
        }
        // Application bindings live at the editor level. Auxiliary fields
        // retain their own native editing keys, even while rebinding the source.
        if event.prefer_character_input || (self.guides.enabled() && mods.secondary(cx)) {
            return;
        }
        self.edit_key(key, mods, w, cx);
    }

    pub fn invoke(&mut self, key: &str, shift: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.blocked || self.composing() || !self.guides.enabled() {
            return;
        }
        if matches!(key, "home" | "end") {
            self.draft.spans.clear();
            self.draft.rectangle = false;
            self.dragging = None;
        }
        let mut modifiers = gpui::Modifiers::secondary_key(cx);
        modifiers.alt = matches!(key, "up" | "down");
        modifiers.shift = shift;
        self.edit_key(key, modifiers, w, cx);
    }

    fn edit_key(
        &mut self,
        key: &str,
        mods: gpui::Modifiers,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guides.enabled() && mods.alt && mods.secondary(cx) && matches!(key, "up" | "down") {
            if !self.recording_source() {
                self.extend_cursor(key == "down", w, cx);
            }
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
        if mods.alt || (self.single_line && matches!(key, "enter" | "tab")) {
            return;
        }
        if !matches!(key, "up" | "down") {
            self.goal_x = None;
        }
        if !self.draft.spans.is_empty() {
            match (mods.secondary(cx), key) {
                (true, "x" | "c" | "v") | (false, "backspace" | "delete") => {
                    self.edit_many(key, w, cx)
                }
                (false, "escape") => {
                    self.dragging = None;
                    self.draft.spans.clear();
                    self.jump(self.draft.head, false, w, cx);
                }
                (false, "left" | "right" | "up" | "down" | "home" | "end") => {
                    self.move_many(key, mods.shift, w, cx)
                }
                (true, "a") => {
                    self.draft.spans.clear();
                    self.draft.anchor = 0;
                    self.jump(self.draft.text.len(), true, w, cx);
                }
                _ => return self.single_key(key, mods, w, cx),
            }
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
        self.single_key(key, mods, w, cx);
    }

    fn single_key(
        &mut self,
        key: &str,
        mods: gpui::Modifiers,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selection = self.draft.selection();
        let mut action = None;
        if mods.secondary(cx) {
            match key {
                "home" | "end" if self.guides.enabled() && !self.guides.paged => {
                    let first = key == "home";
                    self.jump(
                        if first { 0 } else { self.draft.text.len() },
                        mods.shift,
                        w,
                        cx,
                    );
                    action = Some(Step::Move {
                        motion: if first { Motion::First } else { Motion::Last },
                        extend: mods.shift,
                    });
                }
                "a" => {
                    action = Some(Step::SelectAll);
                    self.draft.anchor = 0;
                    self.jump(self.draft.text.len(), true, w, cx);
                }
                "x" | "c" => {
                    if !selection.is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            self.draft.text[selection].to_owned(),
                        ));
                        if key == "x" {
                            self.replace_text_in_range(None, "", w, cx);
                            action = Some(Step::DeleteSelection);
                        }
                    }
                }
                "v" => {
                    if let Some(s) = cx.read_from_clipboard().and_then(|item| item.text())
                        && !s.is_empty()
                    {
                        self.replace_text_in_range(None, &s, w, cx);
                    }
                }
                _ => return,
            }
        } else {
            let motion = match key {
                "left" => Some(Motion::Left),
                "right" => Some(Motion::Right),
                "home" => Some(Motion::Home),
                "end" => Some(Motion::End),
                "up" => Some(Motion::Up),
                "down" => Some(Motion::Down),
                _ => None,
            };
            if self.recording_source()
                && let Some(motion) = motion
            {
                if !matches!(motion, Motion::Up | Motion::Down) {
                    self.record_goal = None;
                }
                let cursor = nisaba::macros::Cursor {
                    anchor: self.draft.anchor,
                    head: self.draft.head,
                };
                if let Ok(to) = self.wraps.tabs.move_to(
                    &self.draft.text,
                    cursor,
                    motion,
                    mods.shift,
                    &mut self.record_goal,
                ) {
                    self.jump(to, mods.shift, w, cx);
                    cx.emit(Recorded::Command(Step::Move {
                        motion,
                        extend: mods.shift,
                    }));
                }
                w.prevent_default();
                cx.stop_propagation();
                return;
            }
            let boundary = if self.guides.paged && !mods.shift && selection.is_empty() {
                self.edge_arrow(key)
            } else {
                None
            };
            match key {
                "enter" => self.replace_text_in_range(None, self.draft.newline(self.crlf), w, cx),
                "tab" => self.replace_text_in_range(None, "\t", w, cx),
                "delete" | "backspace" => {
                    if selection.is_empty() {
                        self.draft.anchor = self.draft.adjacent(key == "delete");
                    }
                    if !self.draft.selection().is_empty() {
                        action = Some(if selection.is_empty() {
                            Step::Delete {
                                backward: key == "backspace",
                            }
                        } else {
                            Step::DeleteSelection
                        });
                        self.replace_text_in_range(None, "", w, cx);
                    }
                }
                "left" | "right" => {
                    let target = if mods.shift || selection.is_empty() {
                        self.draft.adjacent(key == "right")
                    } else if key == "left" {
                        selection.start
                    } else {
                        selection.end
                    };
                    self.jump(target, mods.shift, w, cx);
                }
                "home" | "end" | "up" | "down" if self.single_line => {
                    // Shaping chunks are not additional caret rows.
                    let target = match key {
                        "home" => 0,
                        "end" => self.draft.text.len(),
                        _ => self.draft.head,
                    };
                    self.jump(target, mods.shift, w, cx);
                }
                "home" | "end" => {
                    let line = &self.rows[self.cursor_row()];
                    self.jump(
                        if key == "home" { line.start } else { line.end },
                        mods.shift,
                        w,
                        cx,
                    );
                }
                "up" | "down" => {
                    let row = self.cursor_row();
                    let target = if key == "up" {
                        row.saturating_sub(1)
                    } else {
                        (row + 1).min(self.rows.len() - 1)
                    };
                    let x = *self.goal_x.get_or_insert_with(|| {
                        Line::new(
                            &self.draft.text,
                            self.rows[row].clone(),
                            &self.wraps,
                            &self.style,
                            w,
                        )
                        .x(self.draft.head)
                    });
                    let line = Line::new(
                        &self.draft.text,
                        self.rows[target].clone(),
                        &self.wraps,
                        &self.style,
                        w,
                    );
                    self.jump(line.hit(x), mods.shift, w, cx);
                }
                _ => return,
            }
            if motion.is_some() && !mods.shift {
                self.approach_end(Some(matches!(key, "down" | "right" | "end")), cx);
                // Direct jumps may land exactly on a page boundary. Apply
                // the same key once the adjacent line becomes available.
                if let Some(arrow) = boundary
                    && self.awaiting_page()
                {
                    cx.defer_in(w, move |input, w, cx| {
                        if input.edge_arrow(arrow).is_none() && input.can_extend() {
                            input.single_key(arrow, mods, w, cx);
                        }
                    });
                }
            }
        }
        if self.recording_source()
            && let Some(step) = action
        {
            self.record_goal = None;
            cx.emit(Recorded::Command(step));
        }
        w.prevent_default();
        cx.stop_propagation();
    }

    fn layout(&mut self, bounds: Bounds<Pixels>, w: &mut Window) -> Scrollbars {
        let mut body = self.guides.body(bounds);
        // Mouse and keyboard callbacks run outside GPUI's text style stack.
        let style = w.text_style();
        if self.style != style {
            self.wraps.chunk_offsets.clear();
        }
        self.style = style;
        self.space = Line::new(" ", 0..1, &self.wraps, &self.style, w)
            .shaped
            .width
            .max(px(1.));
        let height = w.line_height().max(px(1.));
        self.height = height;
        let (horizontal, vertical) = if self.measure_chunks(w) {
            (self.layout_chunks(body, w), None)
        } else {
            self.layout_rows(body, w)
        };
        self.reveal = false;
        if horizontal.is_none() {
            self.horizontal_grab.set(None);
            if self.single_line {
                body.origin.y += px(3.);
            }
        }
        if vertical.is_none() {
            self.vertical_grab.set(None);
        }
        self.body = Some(body);
        let mut hit = |track| w.insert_hitbox(track, gpui::HitboxBehavior::BlockMouseExceptScroll);
        Scrollbars {
            horizontal: horizontal.map(|bar| (hit(bar.track), bar)),
            vertical: vertical.map(|bar| (hit(bar.track), bar)),
        }
    }

    fn layout_rows(&mut self, body: Bounds<Pixels>, w: &Window) -> (Option<Bar>, Option<Vertical>) {
        let height = self.height;
        let row = self.cursor_row();
        let vertical = if self.single_line {
            self.scroll.y = px(0.);
            None
        } else {
            Vertical::layout(
                body,
                height,
                self.rows.len(),
                &mut self.scroll.y,
                self.reveal.then_some(row),
            )
        };
        let first = ((self.scroll.y / height).floor() as usize).min(self.rows.len() - 1);
        let count = (body.size.height / height).ceil() as usize + 1;
        self.visible = self
            .rows
            .iter()
            .skip(first)
            .take(count)
            .map(|range| self.source_line(range.clone(), w))
            .collect();
        let caret = self
            .visible
            .get(row.saturating_sub(first))
            .filter(|_| self.reveal)
            .map(|line| line.x(self.draft.head));
        let content = self.content_width(first, w);
        (
            Bar::layout(body, content, &mut self.scroll.x, caret),
            vertical,
        )
    }

    fn paint_text(&mut self, bounds: Bounds<Pixels>, w: &mut Window, cx: &mut Context<Self>) {
        let height = self.height;
        let first = self.visible.first().map_or(0, |l| {
            self.rows.partition_point(|r| r.start < l.range.start)
        });
        let primary = [multi::Span::new(self.draft.anchor, self.draft.head)];
        let spans = if self.composing() || self.draft.spans.is_empty() {
            &primary[..]
        } else {
            &self.draft.spans
        };
        let caret = self.focus.is_focused(w);
        for (i, line) in self.visible.iter_mut().enumerate() {
            line.origin = bounds.origin + self.wraps.row_origin(i + first, height) - self.scroll;
            let has_newline = self
                .rows
                .get(i + first + 1)
                .is_some_and(|next| next.start > line.range.end);
            let first_hit = self.matches.partition_point(|r| r.end < line.range.start);
            for hit in self.matches[first_hit..]
                .iter()
                .take_while(|r| r.start <= line.range.end)
            {
                let mut rect = line.bounds(hit.clone(), height);
                if has_newline && hit.end > line.range.end {
                    rect.size.width += px(5.);
                }
                if hit.is_empty() {
                    rect.size.width = px(2.);
                }
                w.paint_quad(fill(
                    rect,
                    rgb(if hit.is_empty() { 0xba7310 } else { 0xffe6a3 }),
                ));
            }
            let start = spans.partition_point(|s| s.range().end < line.range.start);
            let selections = spans[start..]
                .iter()
                .take_while(|s| s.range().start <= line.range.end);
            for &span in selections.clone() {
                let selected = span.range();
                if !selected.is_empty()
                    && selected.start < line.range.end + usize::from(has_newline)
                    && selected.end > line.range.start
                {
                    let mut rect = line.span_bounds(span, height, self.space);
                    if has_newline && selected.end > line.range.end {
                        rect.size.width += px(5.);
                    }
                    w.paint_quad(fill(rect, rgb(0xdce6bc)));
                }
            }
            let _ = line
                .shaped
                .paint(line.origin, height, TextAlign::Left, None, w, cx);
            if let Some(ime) = &self.draft.ime
                && ime.marked.start < line.range.end
                && ime.marked.end > line.range.start
            {
                let mut rect = line.bounds(ime.marked.clone(), height);
                rect.origin.y += height - px(2.);
                rect.size.height = px(1.);
                w.paint_quad(fill(rect, rgb(0x67752e)));
            }
            if caret {
                for &span in selections {
                    if span.head < line.range.start
                        || span.head > line.range.end
                        || self
                            .rows
                            .get(i + first + 1)
                            .is_some_and(|next| span.head == next.start)
                    {
                        continue;
                    }
                    let rect = line.span_bounds(span, height, self.space);
                    let x = if span.before != 0 || span.after != 0 || span.pad != 0 {
                        if span.head > span.anchor {
                            rect.right()
                        } else {
                            rect.left()
                        }
                    } else {
                        line.x(span.head)
                    };
                    let main = span.head == self.draft.head;
                    w.paint_quad(fill(
                        Bounds::new(
                            point(x, line.origin.y),
                            size(px(if main { 1.8 } else { 1.5 }), height),
                        ),
                        rgb(if main { 0x59672d } else { 0x9b4b22 }),
                    ));
                }
            }
        }
    }
}

impl Render for Input {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input = cx.entity();
        let layout = input.clone();
        let focus = self.focus.clone();
        div()
            .size_full()
            .when(!self.single_line, |d| {
                d.text_size(px(self.font_size as f32))
                    .when_some(self.family.clone(), |d, name| d.font_family(name))
            })
            // The tracks occupy the bottom and right padding. They never
            // cover the final glyph or row, or resize one another.
            .when(self.single_line, |d| {
                d.px(px(4.)).pt(px(1.)).pb(px(THICKNESS))
            })
            .when(!self.single_line, |d| {
                if self.guides.enabled() {
                    d.p(px(6.)).pb(px(THICKNESS))
                } else {
                    d.p(px(14.))
                }
                .pr(px(THICKNESS))
            })
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, w, cx| {
                this.drag(e.position, w, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if matches!(this.dragging.take(), Some(Drag::Normal)) {
                        this.approach_end(None, cx);
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = None),
            )
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                let delta = event.delta.pixel_delta(this.height);
                if event.modifiers.shift && delta.x == px(0.) {
                    this.scroll.x -= delta.y;
                } else {
                    this.scroll.x -= delta.x;
                    if delta.y != px(0.) {
                        this.scroll_vertical(this.scroll.y - delta.y, cx);
                    }
                }
                this.reveal = false;
                cx.notify();
                cx.stop_propagation();
            }))
            .child(
                canvas(
                    move |bounds, window, cx| layout.update(cx, |s, _| s.layout(bounds, window)),
                    move |bounds, bars, window, cx| {
                        window.handle_input(
                            &focus,
                            ElementInputHandler::new(bounds, input.clone()),
                            cx,
                        );
                        input.update(cx, |s, cx| {
                            let body = s.body.expect("prepaint established the viewport");
                            window.with_content_mask(Some(ContentMask { bounds: body }), |w| {
                                s.paint_text(body, w, cx)
                            });
                            window.with_content_mask(Some(ContentMask { bounds }), |w| {
                                s.paint_guides(bounds, body, w, cx)
                            });
                            if let Some((hitbox, bar)) = bars.horizontal {
                                bar.paint(hitbox, s.horizontal_grab.clone(), window, cx);
                            }
                            if let Some((hitbox, bar)) = bars.vertical {
                                bar.paint(hitbox, s.vertical_grab.clone(), window, cx);
                            }
                        });
                    },
                )
                .size_full(),
            )
    }
}

impl EntityInputHandler for Input {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let span = byte_range(&self.draft.text, range);
        *adjusted = Some(units(&self.draft.text, span.clone()));
        Some(self.draft.text[span].to_string())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: units(&self.draft.text, self.draft.selection()),
            reversed: self.draft.anchor > self.draft.head,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked {
            return;
        }
        let span = byte_range(&self.draft.text, range);
        if !self.composing() && span != self.draft.selection() {
            self.draft.spans.clear();
        }
        self.draft.anchor = span.start;
        self.goal_x = None;
        self.jump(span.end, true, w, cx);
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.draft.text.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.draft
            .ime
            .as_ref()
            .map(|ime| units(&self.draft.text, ime.marked.clone()))
    }

    fn unmark_text(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.blocked {
            return;
        }
        if let Some(ime) = &self.draft.ime {
            let event = if self.recording_source() {
                self.draft
                    .recorded_commit(ime.marked.clone(), &self.draft.text[ime.marked.clone()])
            } else {
                None
            };
            let ime = self.draft.ime.take().unwrap();
            if let Some(Recorded::Command(Step::Text(text))) = &event {
                self.draft.head = ime.head.min(ime.anchor) + text.len();
                self.draft.anchor = self.draft.head;
            }
            let changed = self.draft.finish_ime(ime);
            self.edited(changed, w, cx);
            if let Some(event) = event {
                cx.emit(event);
            }
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked {
            return;
        }
        // IME updates only touch Draft. Record the final committed replacement
        // relative to the original selection, never the intermediate marks.
        let event = if self.recording_source() && !text.is_empty() {
            let target = self.draft.target(range.clone());
            self.draft.recorded_commit(target, text)
        } else {
            None
        };
        let end = self.draft.ime.as_ref().and_then(|ime| {
            if let Some(Recorded::Command(Step::Text(text))) = &event {
                Some(ime.head.min(ime.anchor) + text.len())
            } else {
                None
            }
        });
        let changed = if self.single_line && text.contains(['\r', '\n', '\t']) {
            self.draft
                .commit(range, &text.replace(['\r', '\n', '\t'], " "))
        } else {
            self.draft.commit(range, text)
        };
        if let Some(end) = end {
            self.draft.anchor = end;
            self.draft.head = end;
        }
        self.edited(changed, w, cx);
        if let Some(event) = event {
            cx.emit(event);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked {
            return;
        }
        self.draft.mark(range, text, selection);
        self.edited(false, w, cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        w: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let span = byte_range(&self.draft.text, range);
        let row = self.rows.partition_point(|line| line.start <= span.start) - 1;
        if let Some(line) = self
            .visible
            .iter()
            .find(|line| line.range == self.rows[row])
        {
            return Some(line.bounds(span, self.height));
        }
        // The native IME may ask for its candidate location before repaint.
        let bounds = self.body.unwrap_or_else(|| self.guides.body(bounds));
        if self.measure_chunks(w) {
            self.chunk_bar(bounds, w);
        }
        let mut line = Line::new(
            &self.draft.text,
            self.rows[row].clone(),
            &self.wraps,
            &self.style,
            w,
        );
        line.origin = bounds.origin + self.wraps.row_origin(row, self.height) - self.scroll;
        Some(line.bounds(span, self.height))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let at = self.point_to_byte(position)?;
        Some(self.draft.text[..at].encode_utf16().count())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn record_entire_confirmed_ime_value_and_ignore_cancellation() {
        let mut d = Draft {
            text: "a原z".into(),
            anchor: 1,
            head: 4,
            ..Default::default()
        };
        d.mark(None, "かな", None);
        d.mark(Some(2..3), "な", None);
        assert!(d.recorded_commit(d.target(None), "").is_none());
        assert!(
            matches!(d.recorded_commit(d.target(None),"名"),Some(Recorded::Command(Step::Text(s))) if s=="か名")
        );
        assert!(
            matches!(d.recorded_commit(d.target(None),"な"),Some(Recorded::Command(Step::Text(s))) if s=="かな")
        );
        d.commit(None, "名");
        assert_eq!(d.text, "aか名z");
    }

    #[test]
    fn utf16_surrogate_and_byte_ranges() {
        let text = "a🐭麦";
        assert_eq!(byte_range(text, 1..3), 1..5);
        assert_eq!(byte_range(text, 2..2), 1..1);
        assert_eq!(byte_range(text, 3..usize::MAX), 5..8);
        assert_eq!(units(text, 1..8), 1..4);
    }

    #[test]
    fn preedit_is_replaced_then_committed_once() {
        let mut d = Draft {
            text: "🐭 旧行\r\n次".into(),
            anchor: 5,
            head: 11,
            ime: None,
            spans: Vec::new(),
            rectangle: false,
        };
        d.mark(None, "むぎ", Some(1..2));
        assert_eq!(d.text, "🐭 むぎ\r\n次");
        assert_eq!(d.selection(), 8..11);
        d.mark(None, "麦🌾", Some(1..3));
        assert_eq!(d.selection(), 8..12);
        assert!(d.commit(None, "麦🌾"));
        assert_eq!(d.text, "🐭 麦🌾\r\n次");
        assert_eq!(d.selection(), 12..12);
        assert!(d.ime.is_none());
    }

    #[test]
    fn cancelling_preedit_restores_reversed_selection() {
        let mut d = Draft {
            text: "A東京".into(),
            anchor: 7,
            head: 1,
            ime: None,
            spans: Vec::new(),
            rectangle: false,
        };
        d.mark(Some(1..3), "とう", None);
        d.mark(None, "とうきょう", None);
        d.mark(None, "", None);
        assert_eq!((&*d.text, d.anchor, d.head), ("A東京", 7, 1));
        d.mark(None, "東京", None);
        assert!(!d.commit(None, ""));
        assert_eq!(d.text, "A東京");
        assert_eq!((d.anchor, d.head), (7, 1));
    }

    #[test]
    fn wrapping_preserves_tab_stops_and_physical_counts() {
        let text = format!("{}あ\tX\r\n次", "a".repeat(4093));
        let (rows, wraps) = lines(&text, Tabs::default());
        let metrics = crate::metrics::Metrics::new(&text, crate::UTF8);
        assert_eq!(wraps.columns[&4096], 4095);
        assert_eq!(metrics.column(&text, 4096), 4095);
        assert_eq!(metrics.column(&text, 4097), 4096);
        assert_eq!(metrics.column(&text, 4100), 0);
        assert_eq!(metrics.len(), 2);
        assert_eq!(metrics.count(&text, metrics.range(0)).chars, 4096);
        assert_eq!(
            expand(&text[rows[1].clone()], wraps.columns[&4096], wraps.tabs).0,
            " X"
        );
    }

    #[test]
    fn wrapped_tab_stops_match_metrics_and_do_not_change_text_bytes() {
        let text = format!("{}\tX\r\n麦\t", "a".repeat(4096));
        for width in [2, 4, 8] {
            let tabs = Tabs::new(width);
            let (rows, wraps) = lines(&text, tabs);
            let metrics = crate::metrics::Metrics::with_tabs(&text, crate::UTF8, tabs);
            let (rendered, stops) = expand(&text[rows[1].clone()], wraps.columns[&4096], tabs);
            assert_eq!(stops, [(0, 0), (1, width), (2, width + 1)]);
            assert_eq!(rendered, format!("{}X", " ".repeat(width)));
            assert_eq!(metrics.column(&text, 4097), 4096 + width);
            assert_eq!(metrics.column(&text, text.len()), width.max(4));
            assert_eq!(metrics.total().bytes, Some(text.len()));
        }
    }

    #[test]
    fn wrapping_only_splits_between_graphemes() {
        let text = format!("{}か\u{3099}🐭\r\n次", "x".repeat(4095));
        let rows = lines(&text, Tabs::default()).0;
        assert_eq!(rows, [0..4101, 4101..4105, 4107..4110]);
        assert!(text[rows[0].clone()].ends_with("か\u{3099}"));
        assert_eq!(&text[rows[1].clone()], "🐭");
    }

    #[test]
    fn graphemes_and_line_endings_remain_atomic() {
        let d = Draft {
            text: "か\u{3099}\r\n麦\n\r".into(),
            head: 6,
            ..Default::default()
        };
        assert_eq!(d.adjacent(false), 0);
        assert_eq!(d.adjacent(true), 8);
        assert_eq!(d.newline(false), "\r\n");
        assert_eq!(
            lines(&d.text, Tabs::default()).0,
            [0..6, 8..11, 12..12, 13..13]
        );
        let (rendered, stops) = expand("か\u{3099}\tA", 0, Tabs::default());
        assert_eq!(rendered, "か\u{3099}  A");
        assert_eq!(stops, [(0, 0), (6, 6), (7, 8), (8, 9)]);
    }
}
