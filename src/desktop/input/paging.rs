//! Only user movement requests more text. Layout, restore, search and manual
//! navigation can also position the viewport at an edge without paging.
use super::*;
use crate::{Tab, pages};

pub struct NearEnd;
impl EventEmitter<NearEnd> for Input {}

pub(super) struct Request {
    visible: Range<usize>,
    forward: bool,
    grid_focus: bool,
}

fn row_at(rows: &[Range<usize>], byte: usize) -> usize {
    rows.partition_point(|r| r.start <= byte).saturating_sub(1)
}

impl Input {
    pub(super) fn edge_arrow(&self, key: &str) -> Option<&'static str> {
        match key {
            "left" if self.draft.head == 0 => Some("left"),
            "right" if self.draft.head == self.draft.text.len() => Some("right"),
            "up" if self.cursor_row() == 0 => Some("up"),
            "down" if self.cursor_row() + 1 == self.rows.len() => Some("down"),
            _ => None,
        }
    }

    pub(super) fn approach_end(&mut self, direction: Option<bool>, cx: &mut Context<Self>) {
        if !self.guides.paged || !self.draft.selection().is_empty() {
            return;
        }
        let row = self.cursor_row();
        let forward = direction.unwrap_or(row >= self.rows.len() / 2);
        if (forward && row + 9 >= self.rows.len()) || (!forward && row <= 8) {
            let top = (self.scroll.y / self.height).floor() as usize;
            self.request_source_page(top.min(row), forward, cx);
        }
    }

    pub(super) fn request_source_page(
        &mut self,
        top: usize,
        forward: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(body) = self.body else { return };
        let count = ((body.size.height / self.height).ceil() as usize).max(1);
        // Very long lines can fill an entire block with only a few wrapped
        // rows. Still allow the opposite edge to slide out of view.
        let last = self.rows.len() - 1;
        let first = if forward && top == 0 && self.rows.len() <= count + 1 {
            last / 2
        } else {
            top
        };
        let bottom = if !forward && top + count >= last {
            (top + last) / 2
        } else {
            (top + count).min(last)
        };
        self.request_page(
            Request {
                visible: self.rows[first].start..self.rows[bottom].end,
                forward,
                grid_focus: false,
            },
            cx,
        );
    }

    pub fn request_grid_page(
        &mut self,
        visible: Range<usize>,
        forward: bool,
        grid_focus: bool,
        cx: &mut Context<Self>,
    ) {
        self.request_page(
            Request {
                visible,
                forward,
                grid_focus,
            },
            cx,
        );
    }

    fn request_page(&mut self, request: Request, cx: &mut Context<Self>) {
        if self.guides.enabled() && self.guides.paged && self.can_extend() {
            self.pending_page = Some(request);
            cx.emit(NearEnd);
        }
    }

    pub(super) fn can_extend(&self) -> bool {
        !self.blocked
            && !self.composing()
            && !self.recording
            && self.plain_selection()
            && self.dragging.is_none()
    }

    pub fn awaiting_page(&self) -> bool {
        self.pending_page.is_some()
    }

    pub fn extend_page(
        &mut self,
        tab: &Tab,
        page: &Range<usize>,
        cx: &mut Context<Self>,
    ) -> Option<(Range<usize>, ViewState)> {
        let request = self.pending_page.take()?;
        if !self.can_extend() || !tab.file.is_streamed() || self.text().len() != page.len() {
            return None;
        }
        let b = tab.file.document().buffer();
        if request.forward && page.end == b.len() && tab.has_more() {
            // Retry on reader delivery, unless the user has moved or edited.
            // A paused reader remains paused.
            self.pending_page = Some(request);
            return None;
        }
        let mut keep = request.visible.clone();
        if !request.grid_focus && (self.reveal || !self.draft.selection().is_empty()) {
            keep.start = keep.start.min(self.draft.selection().start);
            keep.end = keep.end.max(self.draft.selection().end);
        }
        let next = pages::extend_page(b, page, keep, request.forward)?;
        let top = ((self.scroll.y / self.height).floor() as usize).min(self.rows.len() - 1);
        let anchor = page.start + self.rows[top].start;
        let fraction = self.scroll.y - self.height * top;
        let mut state = self.state();
        state.head += page.start;
        state.anchor += page.start;
        if state.head.min(state.anchor) < next.start || state.head.max(state.anchor) > next.end {
            // An idle caret or old grid cell cannot stay in an evicted
            // block. Source selections pin both ends in the window above.
            state.head = page.start + request.visible.start;
            state.anchor = state.head;
        }
        state.head -= next.start;
        state.anchor -= next.start;
        let reveal = self.reveal;
        let goal = self.goal_x;
        let text = b.slice(next.clone()).ok()?.text();
        self.set_range(text, state, tab, next.clone(), cx);
        let new_top = row_at(&self.rows, anchor.saturating_sub(next.start));
        self.scroll.y = self.height * new_top + fraction;
        self.reveal = reveal;
        self.goal_x = goal;
        state = self.state();
        state.anchor += next.start;
        state.head += next.start;
        Some((next, state))
    }
}
