//! All editable views address a single Tab by document identity. Auxiliary
//! inputs own only their local selection, viewport and composition.
use super::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
mod detached;
mod formats;
use formats::Format;
pub use formats::Projection;
mod groups;
mod link;
mod search;
mod stream;
mod tools;
pub(crate) use groups::Layout;
use groups::{Group, Member};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Menu,
    Right,
    Below,
    Single,
    Focus,
    Resize(i8),
    Window,
    New,
}

#[derive(Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
struct Position {
    anchor: usize,
    head: usize,
    scroll: Option<[f32; 2]>,
}
impl From<ViewState> for Position {
    fn from(state: ViewState) -> Self {
        Self {
            anchor: state.anchor,
            head: state.head,
            scroll: state.scroll.map(|s| [s.x.into(), s.y.into()]),
        }
    }
}
impl Position {
    fn state(self, tab: &Tab) -> ViewState {
        let buf = tab.file.document().buffer();
        if !buf.is_char_boundary(self.anchor) || !buf.is_char_boundary(self.head) {
            return ViewState::default();
        }
        ViewState {
            anchor: self.anchor,
            head: self.head,
            scroll: self
                .scroll
                .filter(|s| s.iter().all(|f| f.is_finite() && *f >= 0.))
                .map(|[x, y]| point(px(x), px(y))),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Split {
    pub below: bool,
    pub percent: u8,
    cursor: Position,
    pub focused: bool,
    #[serde(default, skip_serializing_if = "Range::is_empty")]
    page: Range<usize>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
struct Detached {
    #[serde(
        default,
        deserialize_with = "formats::restore",
        skip_serializing_if = "Option::is_none"
    )]
    format: Option<Format>,
    cursor: Position,
    placement: Option<Value>,
    #[serde(default, skip_serializing_if = "Range::is_empty")]
    page: Range<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    member: Option<Member>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Saved {
    pub split: Option<Split>,
    window: Option<Detached>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    others: Vec<Detached>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}
impl Saved {
    pub fn encode(&self) -> Option<Value> {
        if self.split.is_none() && self.window.is_none() {
            None
        } else {
            serde_json::to_value(self).ok()
        }
    }
    pub fn decode(value: Option<Value>, changed: bool) -> Self {
        let mut saved: Self = value
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        if changed {
            saved.split = None;
            for slot in saved.window.iter_mut().chain(&mut saved.others) {
                slot.cursor = Position::default();
                slot.page = 0..0;
                if let Some(m) = &mut slot.member {
                    m.reset_split();
                }
                if let Some(f) = &mut slot.format {
                    f.tree.folded.clear();
                    f.header = None;
                }
            }
        }
        if let Some(split) = &mut saved.split {
            split.percent = split.percent.clamp(25, 75);
        }
        saved
    }
}

pub struct Peer {
    seere_origin: bool,
    format: Option<Format>,
    pub input: Entity<Input>,
    pub revision: Revision,
    detached: bool,
    pub page: Range<usize>,
    anchor: Option<nisaba::document::StreamAnchor>,
    message: String,
}

#[derive(Default)]
pub struct Hub {
    pub editing: Option<u64>,
    pub peers: Vec<Peer>,
    main: Option<AnyWindowHandle>,
    groups: Vec<Group>,
    serial: u64,
    front: Option<u64>,
    pub(crate) layout: groups::Layout,
}

fn close(handle: AnyWindowHandle, cx: &mut App) {
    cx.defer(move |cx| {
        let _ = handle.update(cx, |_, w, _| w.remove_window());
    });
}

impl Editor {
    // Projected editors hold only the visible text snapshot. Paths, sessions,
    // persisted settings and recovery always belong to the primary editor.
    pub fn document_owner<'a>(&'a self, cx: &'a App) -> Result<&'a Self> {
        match &self.projection {
            Some(v) => Ok(v
                .owner
                .upgrade()
                .context(tr!(
                    "窓が閉じられました",
                    "Window closed",
                    "窗口已关闭",
                    "창이 닫혔습니다"
                ))?
                .read(cx)),
            None => Ok(self),
        }
    }
    pub fn update_owner<R>(
        &mut self,
        cx: &mut Context<Self>,
        run: impl FnOnce(&mut Self, Option<u64>, &mut Context<Self>) -> Result<R>,
    ) -> Result<R> {
        if let Some(v) = &self.projection {
            v.owner.update(cx, |s, cx| {
                let result = run(s, Some(v.id), cx);
                cx.notify();
                result
            })?
        } else {
            run(self, None, cx)
        }
    }
    pub fn current_path<'a>(&'a self, cx: &'a App) -> Option<&'a Path> {
        if self.projection.is_none() {
            return self.tab().file.path();
        }
        let owner = self.document_owner(cx).ok()?;
        owner.tabs[tab_index(&owner.tabs, self.doc().revision())?]
            .file
            .path()
    }
}

impl Hub {
    pub fn focused_window(&mut self, id: Option<u64>) -> bool {
        if self.front == id || id.is_some_and(|i| self.group(i).is_none()) {
            return false;
        }
        self.front = id;
        true
    }
    pub fn pending_macros(&self) -> bool {
        self.groups.iter().any(|g| g.pending_macro)
    }
    pub fn holds_reader(&self, tab: &Tab) -> bool {
        self.editing
            .and_then(|id| self.group(id))
            .and_then(|g| self.peer(g.input()))
            .is_some_and(|p| tab.file.document().same_document(p.revision))
    }
    pub fn notify_document(&mut self, rev: Revision, message: &str) {
        for peer in self.peers.iter_mut().filter(|p| p.revision == rev) {
            peer.message = message.to_owned();
        }
    }
    fn notify_input(&mut self, input: &Entity<Input>, message: &str) {
        if let Some(p) = self.peers.iter_mut().find(|p| &p.input == input) {
            p.message = message.to_owned();
        }
    }
    pub fn side(&self) -> Option<&Peer> {
        self.peers.iter().find(|v| !v.detached)
    }
    pub fn side_focused(&self, w: &Window, cx: &App) -> bool {
        self.side().is_some_and(|v| v.input.read(cx).focused(w))
    }
    pub fn composing(&self, cx: &App) -> bool {
        self.peers.iter().any(|v| v.input.read(cx).composing())
    }
    pub fn close_windows(&mut self, cx: &mut App) {
        self.peers.clear();
        for view in self.groups.drain(..) {
            if let Some(handle) = view.handle {
                close(handle, cx);
            }
        }
    }
}

fn tab_index(tabs: &[Tab], rev: Revision) -> Option<usize> {
    tabs.iter()
        .position(|t| t.file.document().same_document(rev))
}

pub fn primary_command(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::Macro(_)
            | Command::Format(_)
            | Command::Find(_)
            | Command::Seere(_)
            | Command::Keyboard(keyboard::Action::Line)
            | Command::Markdown(_)
            | Command::Json(_)
            | Command::Files(_)
    )
}

impl Editor {
    pub fn side_tab(&self) -> Option<&Tab> {
        self.tabs
            .get(tab_index(&self.tabs, self.views.side()?.revision)?)
    }

    fn add_view(
        &mut self,
        index: usize,
        detached: bool,
        page: Range<usize>,
        state: ViewState,
        cx: &mut Context<Self>,
    ) -> Entity<Input> {
        let input = cx.new(Input::new);
        let tab = &self.tabs[index];
        let mut peer = Peer {
            seere_origin: false,
            format: detached.then(|| Format::from(tab)),
            input: input.clone(),
            revision: tab.file.document().revision(),
            detached,
            page,
            anchor: None,
            message: String::new(),
        };
        peer.load(tab, state, cx);
        self.views.peers.push(peer);
        Self::watch_paging(&input, cx);
        cx.subscribe(&input, |s, source, &Changed, cx| {
            if let Err(e) = s.accept_edit(&source, cx) {
                s.notice = e.to_string();
                s.views.notify_input(&source, &s.notice);
                if let Some(peer) = s.views.peers.iter_mut().find(|p| p.input == source)
                    && let Some(i) = tab_index(&s.tabs, peer.revision)
                {
                    let state = peer.absolute(source.read(cx));
                    peer.load(&s.tabs[i], state, cx);
                    peer.message = s.notice.clone();
                }
            }
            cx.notify();
        })
        .detach();
        cx.subscribe(&input, |s, source, _: &input::PasteRequest, cx| {
            s.notice =
                tr!("貼り付ける行数と選択箇所数が異なります。主画面で貼り付けを確認してください", "Line count differs from the number of selections. Confirm the paste in the main window.", "要粘贴的行数与选区数量不同。请在主窗口确认粘贴。", "붙여넣을 줄 수와 선택 영역 수가 다릅니다. 기본 창에서 붙여넣기를 확인하세요").into();
            s.views.notify_input(&source, &s.notice);
            cx.notify();
        })
        .detach();
        let mut previous_view = None;
        cx.observe(&input, move |s, input, cx| {
            let state = input.read(cx).state();
            let position = (state.anchor, state.head, state.scroll);
            let moved = previous_view.replace(position) != Some(position);
            if s.sample_views(cx) || (moved && !s.views.groups.is_empty()) {
                s.schedule(cx);
            }
            cx.notify();
        })
        .detach();
        self.sync_views(cx);
        input
    }

    pub fn sample_views(&mut self, cx: &App) -> bool {
        let mut changed = false;
        for view in &self.views.peers {
            let Some(i) = tab_index(&self.tabs, view.revision) else {
                continue;
            };
            let tab = &mut self.tabs[i];
            if !view.current(tab.file.document()) {
                continue;
            }
            if !view.detached
                && let Some(slot) = &mut tab.views.split
            {
                let next = view.absolute(view.input.read(cx)).into();
                changed |= slot.cursor != next || slot.page != view.page;
                slot.cursor = next;
                slot.page = view.page.clone();
            }
        }
        changed
    }

    pub fn sync_views(&mut self, cx: &mut Context<Self>) {
        if self.views.peers.is_empty() {
            return;
        }
        if self.preferences.reset_position || !self.input.read(cx).settings().options.window {
            for group in &mut self.views.groups {
                group.placement = None;
            }
        }
        let composing = self.views.composing(cx);
        let primary = self.input.read(cx);
        let busy = self.views.editing.is_some()
            || self.draft.is_some()
            || self.panel.is_some()
            || self.file_menu.is_some()
            || self.confirm.is_some()
            || self.macros.playing()
            || self.macros.recording
            || primary.composing()
            || self.keyboard.page.is_some();
        let blocked = self.views.editing.is_some() || composing || self.macros.playing();
        if primary.blocked != blocked {
            self.input.update(cx, |i, cx| {
                i.blocked = blocked;
                cx.notify();
            });
        }
        self.views.peers.retain_mut(|view| {
            let Some(index) = tab_index(&self.tabs, view.revision) else {
                return false;
            };
            let tab = &self.tabs[index];
            let rev = tab.file.document().revision();
            let i = view.input.read(cx);
            if i.composing() {
                return true;
            }
            let blocked = busy || composing;
            let source = self.input.read(cx).settings();
            let settings =
                i.settings().display != source.display || i.settings().options != source.options;
            if i.blocked != blocked || settings {
                let options = source.options.clone();
                let display = source.display.clone();
                view.input.update(cx, |i, cx| {
                    i.blocked = blocked;
                    if settings {
                        let font = (!options.font.is_empty()
                            && cx.text_system().all_font_names().contains(&options.font))
                        .then(|| options.font.clone());
                        i.configure_text(font, options.font_size, options.tab_width, cx);
                        i.settings_mut().display = display;
                        i.settings_mut().options = options;
                    }
                    cx.notify();
                });
            }
            if rev != view.revision {
                view.refresh(tab, cx);
            }
            true
        });
        self.sample_views(cx);
    }

    fn accept_edit(&mut self, input: &Entity<Input>, cx: &mut Context<Self>) -> Result<()> {
        let Some(view) = self.views.peers.iter_mut().find(|v| &v.input == input) else {
            return Ok(());
        };
        let index = tab_index(&self.tabs, view.revision).context(tr!(
            "元の文書が閉じられました",
            "Original document closed",
            "原文档已关闭",
            "원본 문서가 닫혔습니다"
        ))?;
        let tab = &mut self.tabs[index];
        ensure!(
            view.current(tab.file.document()),
            tr!(
                "原文が変わりました。入力し直してください",
                "Source changed. Enter the text again.",
                "源文本已更改。请重新输入。",
                "원문이 바뀌었습니다. 다시 입력하세요"
            )
        );
        ensure!(
            self.views.editing.is_none()
                && self.draft.is_none()
                && !self.input.read(cx).composing()
                && !self.macros.playing()
                && !self.macros.recording,
            tr!(
                "主画面で編集中です",
                "Editing in the main window",
                "正在主窗口编辑",
                "기본 창에서 편집 중입니다"
            )
        );
        let text = input.read(cx).text();
        let doc = tab.file.document();
        let anchor = tab.file.is_streamed().then(|| doc.stream_anchor());
        let old = doc.buffer().slice(view.page.clone())?.text();
        let (range, change) = difference(&old, text);
        let start = view.page.start;
        tab.file
            .document_mut()
            .replace(start + range.start..start + range.end, change)?;
        view.page.end = start + text.len();
        view.message.clear();
        view.revision = tab.file.document().revision();
        tab.linked_empty = None;
        if let Some(anchor) = anchor {
            tab.loading.index.invalidate(start);
            view.anchor = Some(tab.file.document().stream_anchor());
            if index == self.active {
                tab.selection = tab.absolute(self.input.read(cx).state());
            }
            stream::map_page(
                tab.file.document(),
                &anchor,
                &mut tab.page,
                &mut tab.selection,
            );
            if view.page.len() > pages::BLOCK * 2 || view.page.is_empty() {
                view.load(tab, view.absolute(input.read(cx)), cx);
            }
        } else {
            tab.selection = if index == self.active {
                self.input.read(cx).mirror_state(text)
            } else {
                input::mirror_selection(&old, text, tab.selection)
            };
        }
        self.confirm = None;
        self.notice.clear();
        self.updated_from_peer(index, cx);
        Ok(())
    }

    fn updated_from_peer(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.active == index {
            self.sync(cx);
        } else {
            self.refresh_find(cx);
        }
        self.sync_views(cx);
        self.schedule(cx);
        cx.notify();
    }

    pub fn restore_views(&mut self, restore_focus: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.views.main = Some(w.window_handle());
        let mut focus = None;
        for i in 0..self.tabs.len() {
            if let Some(split) = self.tabs[i].views.split.clone() {
                if self.views.side().is_some() {
                    self.tabs[i].views.split = None;
                } else {
                    let input =
                        self.add_view(i, false, split.page, split.cursor.state(&self.tabs[i]), cx);
                    if split.focused && restore_focus {
                        focus = Some(input);
                    }
                }
            }
        }
        self.restore_groups(restore_focus, w, cx);
        if let Some(input) = focus {
            input.update(cx, |i, cx| i.focus(w, cx));
        }
    }

    pub fn view_action(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use self::Action::*;
        match action {
            Menu => self.panel = Some(Panel::Views),
            New | Window => {
                if action == New {
                    let mut tab = Tab::configured(&self.input.read(cx).settings().options);
                    tab.views.hidden = true;
                    self.tabs.push(tab);
                }
                let i = if action == New {
                    self.tabs.len() - 1
                } else {
                    self.active
                };
                self.open_detached(i, None, w, cx);
            }
            Right | Below => {
                if self
                    .views
                    .side()
                    .is_some_and(|v| self.doc().same_document(v.revision))
                {
                    if let Some(split) = &mut self.tab_mut().views.split {
                        split.below = action == Below;
                    }
                } else {
                    self.remove_side();
                    let state = self.tab().selection;
                    self.tab_mut().views.split = Some(Split {
                        below: action == Below,
                        percent: 50,
                        cursor: state.into(),
                        focused: false,
                        page: self.tab().page.clone(),
                    });
                    self.add_view(self.active, false, self.tab().page.clone(), state, cx);
                }
            }
            Single => self.remove_side(),
            Resize(delta) => {
                let index = tab_index(
                    &self.tabs,
                    self.views
                        .side()
                        .context(tr!(
                            "先に分割してください",
                            "Split the view first",
                            "请先拆分视图",
                            "먼저 보기를 분할하세요"
                        ))?
                        .revision,
                )
                .context(tr!(
                    "分割先が閉じられました",
                    "Second pane closed",
                    "第二个窗格已关闭",
                    "두 번째 창이 닫혔습니다"
                ))?;
                if let Some(split) = &mut self.tabs[index].views.split {
                    split.percent = if delta == 0 {
                        50
                    } else {
                        split.percent.saturating_add_signed(delta).clamp(25, 75)
                    };
                }
            }
            Focus => {
                self.views
                    .side()
                    .context(tr!(
                        "先に分割してください",
                        "Split the view first",
                        "请先拆分视图",
                        "먼저 보기를 분할하세요"
                    ))?
                    .input
                    .update(cx, |i, cx| i.focus(w, cx));
            }
        }
        self.schedule(cx);
        cx.notify();
        Ok(())
    }

    pub(super) fn remove_side(&mut self) {
        self.views.peers.retain(|v| v.detached);
        for t in &mut self.tabs {
            t.views.split = None;
        }
    }

    pub fn side_page(&mut self, m: Option<pages::Move>, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.views.side()
            && self.ready_to_close(cx).is_ok()
        {
            let input = p.input.clone();
            let cmd = m.map_or(Command::ToggleRead, Command::Navigate);
            self.peer_command(&input, &cmd, w, cx);
            input.update(cx, |i, cx| i.focus(w, cx));
        }
    }
    pub fn route_split(
        &mut self,
        command: &Command,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.views.side_focused(w, cx) || self.panel.is_some() || self.keyboard.page.is_some() {
            return false;
        }
        if matches!(command, Command::View(Action::Focus)) {
            if !self.views.composing(cx) {
                self.input.update(cx, |i, cx| i.focus(w, cx));
            }
            return true;
        }
        let input = self.views.side().unwrap().input.clone();
        if matches!(command, Command::CloseTab) {
            if !self.views.composing(cx) {
                self.dispatch(Command::View(Action::Single), w, cx);
            }
            return true;
        }
        if let Command::View(action @ (Action::Right | Action::Below)) = command {
            if let Some(split) = self.tabs.iter_mut().find_map(|t| t.views.split.as_mut()) {
                split.below = *action == Action::Below;
                self.schedule(cx);
                cx.notify();
            }
            return true;
        }
        if primary_command(command) {
            self.notice = tr!(
                "主画面に切り替えてから実行してください",
                "Switch to the main window first",
                "请先切换到主窗口",
                "먼저 기본 창으로 전환하세요"
            )
            .into();
            cx.notify();
            return true;
        }
        if matches!(command, Command::View(Action::Window)) {
            if let Err(e) = self.ready_to_close(cx) {
                self.notice = e.to_string();
            } else if let Some(index) = tab_index(&self.tabs, self.views.side().unwrap().revision) {
                self.open_detached(index, Some(&input), w, cx);
            }
            cx.notify();
            return true;
        }
        if matches!(command, Command::Navigate(_) | Command::ToggleRead) {
            return false;
        }
        self.peer_command(&input, command, w, cx)
    }

    fn peer_command(
        &mut self,
        input: &Entity<Input>,
        command: &Command,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(
            command,
            Command::Source(..)
                | Command::Navigate(_)
                | Command::ToggleRead
                | Command::Save
                | Command::SaveCopy
                | Command::SaveUtf8
                | Command::Undo
                | Command::Redo
        ) {
            return false;
        }
        if let Err(e) = self.run_peer(input, command, w, cx) {
            self.notice = e.to_string();
        }
        self.views.notify_input(input, &self.notice);
        cx.notify();
        true
    }

    fn run_peer(
        &mut self,
        input: &Entity<Input>,
        command: &Command,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.ready_to_close(cx)?;
        ensure!(
            !self.macros.recording && self.confirm.is_none(),
            tr!(
                "主画面の操作を完了してください",
                "Finish the action in the main window",
                "请完成主窗口中的操作",
                "기본 창에서 작업을 완료하세요"
            )
        );
        let peer = self
            .views
            .peers
            .iter_mut()
            .find(|v| &v.input == input)
            .context(tr!(
                "ビューが閉じられました",
                "View closed",
                "视图已关闭",
                "보기가 닫혔습니다"
            ))?;
        let index = tab_index(&self.tabs, peer.revision).context(tr!(
            "タブが閉じられました",
            "Tab closed",
            "标签页已关闭",
            "탭이 닫혔습니다"
        ))?;
        let tab = &self.tabs[index];
        ensure!(
            peer.current(tab.file.document()),
            tr!(
                "原文を更新中です",
                "Updating source…",
                "正在更新源文本…",
                "원문 업데이트 중…"
            )
        );
        self.notice.clear();
        if matches!(
            command,
            Command::Save | Command::SaveCopy | Command::SaveUtf8
        ) {
            ensure!(
                tab.file.document().complete(),
                tr!(
                    "読み込みが終わるまで保存できません",
                    "Cannot save until loading finishes",
                    "加载完成前无法保存",
                    "불러오기가 끝날 때까지 저장할 수 없습니다"
                )
            );
            ensure!(
                !tab.loading.saving,
                tr!("保存中です", "Saving…", "正在保存…", "저장 중…")
            );
        }
        match command {
            Command::ToggleRead => return self.toggle_reader_at(index, cx),
            Command::Navigate(m) => {
                peer.navigate(tab, *m, cx)?;
                self.schedule(cx);
            }
            Command::Source(k @ ("home" | "end"), _) if tab.file.is_streamed() => {
                peer.navigate(
                    tab,
                    if *k == "home" {
                        pages::Move::First
                    } else {
                        pages::Move::Last
                    },
                    cx,
                )?;
                self.schedule(cx);
            }
            Command::Source(key, shift) => input.update(cx, |i, cx| i.invoke(key, *shift, w, cx)),
            Command::Save if tab.file.path().is_some() => {
                session::check_destination(tab.file.path().unwrap())?;
                if tab.file.is_streamed() {
                    return self.save_stream_at(index, None, None, cx);
                }
                self.tabs[index].file.save()?;
                self.saved_tab(index, cx);
                self.notice = trf!(
                    "{} を保存しました",
                    "Saved {}",
                    "已保存 {}",
                    "{} 저장 완료",
                    self.tabs[index].title()
                );
            }
            Command::Save | Command::SaveCopy | Command::SaveUtf8 => {
                let codec = if matches!(command, Command::SaveUtf8) {
                    UTF8
                } else {
                    tab.file.codec()
                };
                let mode = peer.format.as_ref().map_or(tab.mode, |f| f.mode);
                self.save_prompt_at(index, mode, codec, None, cx);
            }
            Command::Undo | Command::Redo => {
                let redo = matches!(command, Command::Redo);
                let Some(at) = tab.file.document().history_cursor(redo) else {
                    return Ok(());
                };
                if tab.file.is_streamed() {
                    let anchor = tab.file.document().stream_anchor();
                    let mut page = tab.page.clone();
                    let mut state = if index == self.active {
                        tab.absolute(self.input.read(cx).state())
                    } else {
                        tab.selection
                    };
                    let tab = &mut self.tabs[index];
                    tab.history(redo);
                    stream::map_page(tab.file.document(), &anchor, &mut page, &mut state);
                    tab.page = page;
                    tab.selection = state;
                    peer.load(tab, ViewState::select(at, at), cx);
                    self.updated_from_peer(index, cx);
                    return Ok(());
                }
                let old = tab.visible_text();
                let selection = tab.selection;
                let tab = &mut self.tabs[index];
                tab.history(redo);
                let text = tab.visible_text();
                tab.selection = if index == self.active {
                    self.input.read(cx).mirror_state(&text)
                } else {
                    input::mirror_selection(&old, &text, selection)
                };
                self.updated_from_peer(index, cx);
                input.update(cx, |i, cx| i.select_match(at..at, cx));
            }
            _ => unreachable!(),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Position, Saved, Tab, tab_index};

    #[test]
    fn editing_and_reordering_do_not_change_the_view_owner() {
        let mut tabs = [Tab::blank(), Tab::blank()];
        let id = tabs[0].file.document().revision();
        tabs[0].file.document_mut().replace(0..0, "あいう").unwrap();
        tabs.swap(0, 1);
        assert_ne!(id, tabs[1].file.document().revision());
        assert_eq!(tab_index(&tabs, id), Some(1));
        tabs[1].history(false);
        assert_eq!(tab_index(&tabs, id), Some(1));
        assert_eq!(tab_index(&tabs[..1], id), None);
    }

    #[test]
    fn changed_file_resets_ranges_but_keeps_local_tabs_and_window_settings() {
        let slot = serde_json::json!({"cursor":{"anchor":100,"head":10,"scroll":[30.,20.]},
            "page":{"start":9,"end":200},"placement":{"scale":1.5},
            "member":{"id":7,"order":1,"pinned":true,"active":true,"workspace":{"width":320}}});
        let saved = serde_json::json!({"hidden":true,"window":slot,"others":[slot]});
        let view = Saved::decode(Some(saved), true).encode().unwrap();
        assert_eq!(view["hidden"], true);
        for w in [&view["window"], &view["others"][0]] {
            assert_eq!(w["cursor"]["head"], 0);
            assert!(w["page"].is_null());
            assert_eq!(w["member"]["workspace"]["width"], 320);
            assert_eq!(w["placement"]["scale"], 1.5);
        }
    }

    #[test]
    fn unsafe_positions_and_obsolete_views_are_discarded() {
        let mut tab = Tab::blank();
        tab.file.document_mut().replace(0..0, "あ").unwrap();
        let bad = Position {
            anchor: 1,
            head: 3,
            scroll: Some([-1., 0.]),
        };
        assert_eq!(bad.state(&tab).head, 0);
        assert!(Position { anchor: 0, ..bad }.state(&tab).scroll.is_none());
        let saved =
            serde_json::json!({"split":{"below":false,"percent":0,"cursor":bad,"focused":true}});
        assert_eq!(
            Saved::decode(Some(saved.clone()), false)
                .split
                .unwrap()
                .percent,
            25
        );
        assert!(Saved::decode(Some(saved), true).encode().is_none());
    }
}
