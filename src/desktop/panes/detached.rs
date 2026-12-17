//! Native windows own their tree, tab order, focus and scroll. The editor
//! remains the sole owner of file sessions and the recovery journal.
use super::*;
use crate::theme::rgb;
use workspace::Action as W;
mod sidebar;
mod split;
use sidebar::Event;
pub(super) use sidebar::Sidebar;

pub(super) struct SourceWindow {
    menu: chrome::State,
    owner: WeakEntity<Editor>,
    id: u64,
    sidebar: Entity<Sidebar>,
    pub(super) format: Option<Entity<Editor>>,
    normal: placement::Normal,
    title: String,
    focus: bool,
    scroll: ScrollHandle,
    notice: String,
}

fn window_title(name: &str, dirty: bool) -> String {
    let mark = if dirty { " ●" } else { "" };
    trf!(
        "nisaba  ·  {name}{mark}  ·  別窓",
        "nisaba  ·  {name}{mark}  ·  Separate window",
        "nisaba  ·  {name}{mark}  ·  独立窗口",
        "nisaba  ·  {name}{mark}  ·  별도 창"
    )
}

impl Editor {
    pub(super) fn launch_group(
        &mut self,
        id: u64,
        name: String,
        restore: bool,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        let group = self.views.group(id).unwrap();
        let sidebar = group.sidebar.clone();
        let title = window_title(&name, false);
        let occupied = self
            .views
            .groups
            .iter()
            .filter_map(|g| g.bounds)
            .collect::<Vec<_>>();
        let foreground = restore && self.views.front == Some(id);
        let options = WindowOptions {
            focus: !restore || foreground,
            titlebar: Some(TitlebarOptions {
                title: Some(title.clone().into()),
                ..Default::default()
            }),
            ..placement::secondary_options(
                cx,
                group.placement.as_ref(),
                Some(w.bounds()),
                self.views.groups.len() - 1,
                &occupied,
            )
        };
        self.views.group_mut(id).unwrap().bounds = options.window_bounds.map(|b| b.get_bounds());
        let bounds = options.window_bounds;
        let normal = placement::Normal::initial(bounds);
        let owner = cx.weak_entity();
        let open = cx.open_window(options, move |w, cx| {
            placement::track(w, bounds, cx);
            let view = cx.new(|cx| {
                cx.subscribe_in(&sidebar, w, SourceWindow::sidebar_event)
                    .detach();
                if let Some(entity) = owner.upgrade() {
                    cx.observe(&entity, |_, _, cx| cx.notify()).detach();
                }
                cx.observe_window_appearance(w, |_, _, cx| cx.notify())
                    .detach();
                cx.observe_window_activation(w, |s: &mut SourceWindow, w, cx| {
                    if !w.is_window_active() {
                        s.menu.dismiss(cx);
                    }
                    if w.is_window_active() {
                        let _ = s.owner.update(cx, |owner, cx| {
                            if owner.views.focused_window(Some(s.id)) {
                                owner.schedule(cx);
                            }
                        });
                    }
                })
                .detach();
                cx.observe_window_bounds(w, |s: &mut SourceWindow, w, cx| s.remember(w, cx))
                    .detach();
                SourceWindow {
                    menu: Default::default(),
                    owner,
                    id,
                    sidebar,
                    format: None,
                    normal,
                    title,
                    focus: true,
                    scroll: ScrollHandle::default(),
                    notice: String::new(),
                }
            });
            let weak = view.downgrade();
            w.on_window_should_close(cx, move |_, cx| {
                weak.update(cx, |s, cx| s.close(None, cx)).unwrap_or(true)
            });
            view
        });
        cx.spawn(async move |this, cx| match open.await {
            Ok(window) => {
                let handle: AnyWindowHandle = window.into();
                let installed = this
                    .update(cx, |s, cx| {
                        let Some(g) = s.views.group_mut(id) else {
                            return false;
                        };
                        g.handle = Some(handle);
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if installed {
                    let _ = window.update(cx, |v, w, cx| {
                        v.remember(w, cx);
                        if foreground {
                            w.activate_window();
                        }
                    });
                } else {
                    cx.update(|cx| close(handle, cx));
                }
            }
            Err(error) => {
                let _ = this.update(cx, |s, cx| {
                    s.close_local(id, None, cx);
                    s.notice = trf!(
                        "別窓を開けませんでした ({error})",
                        "Could not open a separate window ({error})",
                        "无法打开独立窗口（{error}）",
                        "별도 창을 열 수 없습니다({error})"
                    );
                });
            }
        })
        .detach();
    }
}

impl SourceWindow {
    fn remember(&mut self, w: &Window, cx: &mut Context<Self>) {
        placement::changed(cx);
        let snapshot = self.normal.snapshot(w, cx);
        let _ = self.owner.update(cx, |s, cx| {
            if let Some(g) = s.views.group_mut(self.id) {
                g.bounds = Some(w.window_bounds().get_bounds());
            }
            if !s.preferences.reset_position
                && s.input.read(cx).settings().options.window
                && let Some(g) = s.views.group_mut(self.id)
            {
                g.placement = snapshot;
                s.schedule(cx);
            }
        });
    }

    fn sidebar_event(
        &mut self,
        _sidebar: &Entity<Sidebar>,
        ev: &Event,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ev {
            Event::Open(path) => self.open(Some(path.clone()), cx),
            Event::Changed => {
                let _ = self.owner.update(cx, |s, cx| s.schedule(cx));
            }
            Event::Menu(path, dir) => self.dispatch(
                Command::Files(operations::Action::Select(path.clone(), *dir)),
                w,
                cx,
            ),
            Event::FocusEditor => self.focus = true,
        }
        cx.notify();
    }

    pub(super) fn tools_busy(&self, cx: &App) -> bool {
        self.format.as_ref().is_some_and(|v| {
            let v = v.read(cx);
            v.draft.is_some()
                || v.panel.is_some()
                || v.file_menu.is_some()
                || v.keyboard.page.is_some()
                || v.find.composing(cx)
                || v.macros.composing(cx)
        }) || self.sidebar.read(cx).composing(cx)
    }
    fn composing(&self, cx: &App) -> bool {
        self.tools_busy(cx)
            || self.owner.upgrade().is_some_and(|s| {
                s.read(cx)
                    .views
                    .group(self.id)
                    .is_some_and(|g| g.composing(cx))
            })
    }

    fn close(&mut self, tab: Option<usize>, cx: &mut Context<Self>) -> bool {
        if self.composing(cx) {
            return false;
        }
        let last = tab.is_none()
            || self
                .owner
                .upgrade()
                .and_then(|s| s.read(cx).views.group(self.id))
                .is_none_or(|g| g.items.len() == 1);
        if let Some(v) = &self.format
            && v.update(cx, |s, cx| {
                if s.macros.playing() {
                    s.macros.cancel(None);
                } else if s.macros.recording {
                    s.macros.status = tr!(
                        "閉じる前にマクロの記録を停止してください",
                        "Stop recording the macro before closing",
                        "关闭前请停止录制宏",
                        "닫기 전에 매크로 기록을 중지하세요"
                    )
                    .into();
                } else if last && !s.macros.pending.is_empty() {
                    s.macros.visible = true;
                    s.macros.status = tr!(
                        "記録を保存または破棄してから閉じてください",
                        "Save or discard the recording before closing",
                        "关闭前请保存或丢弃录制内容",
                        "기록을 저장하거나 버린 후 닫으세요"
                    )
                    .into();
                } else {
                    return false;
                }
                cx.notify();
                true
            })
        {
            return false;
        }
        let done = self
            .owner
            .update(cx, |s, cx| s.close_local(self.id, tab, cx))
            .unwrap_or(true);
        cx.notify();
        done
    }

    fn try_open(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) -> Result<()> {
        anyhow::ensure!(
            !self.composing(cx),
            tr!(
                "先に編集中の入力を確定してください",
                "Finish the current input first",
                "请先确认正在编辑的输入",
                "먼저 입력을 확정하세요"
            )
        );
        anyhow::ensure!(
            !self
                .format
                .as_ref()
                .is_some_and(|v| v.read(cx).macros.recording || v.read(cx).macros.playing()),
            tr!(
                "先にマクロを停止してください",
                "Stop the macro first",
                "请先停止宏",
                "먼저 매크로를 중지하세요"
            )
        );
        if let Some(p) = path.as_ref().filter(|p| p.is_dir()) {
            self.sidebar.update(cx, |s, cx| s.add_folder(p.clone(), cx));
        } else {
            self.owner
                .update(cx, |s, cx| s.local_tab(self.id, path, cx))??;
            self.focus = true;
        }
        Ok(())
    }

    fn open(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        self.notice = self
            .try_open(path, cx)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        cx.notify();
    }

    fn open_paths(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        self.notice = crate::external::open_each(paths, |path| self.try_open(Some(path), cx));
        cx.notify();
    }

    fn focused_path(&self, w: &Window, cx: &App) -> Option<PathBuf> {
        let owner = self.owner.upgrade()?;
        let s = owner.read(cx);
        let g = s.views.group(self.id)?;
        let p = s.views.peer(g.current(w, cx))?;
        s.tabs[tab_index(&s.tabs, p.revision)?]
            .file
            .path()
            .map(Path::to_owned)
    }

    fn dispatch(&mut self, mut cmd: Command, w: &mut Window, cx: &mut Context<Self>) {
        if self.composing(cx) {
            return;
        }
        if matches!(cmd, Command::CloseTab)
            && self
                .owner
                .upgrade()
                .and_then(|o| o.read(cx).views.group(self.id))
                .is_some_and(|g| g.current(w, cx) != g.input())
        {
            cmd = Command::View(Action::Single);
        }
        self.notice.clear();
        if let Some(v) = &self.format {
            if v.read(cx).macros.playing() {
                let target = match cmd {
                    Command::Tab(i) => Some(i),
                    Command::Cycle(next) => self
                        .owner
                        .upgrade()
                        .and_then(|o| o.read(cx).views.group(self.id))
                        .map(|g| {
                            let n = g.items.len();
                            (g.active + if next { 1 } else { n - 1 }) % n
                        }),
                    Command::Macro(automation::Action::Stop) => None,
                    _ => return,
                };
                v.update(cx, |s, cx| {
                    s.macros.cancel(target);
                    cx.notify()
                });
                return;
            }
            if v.read(cx).macros.recording
                && !matches!(
                    cmd,
                    Command::Source(..)
                        | Command::Save
                        | Command::Workspace(W::Toolbar | W::Sidebar)
                        | Command::Macro(_)
                        | Command::Keyboard(_)
                        | Command::Find(_)
                        | Command::Edit(Target::Cell(..))
                )
            {
                self.notice = tr!(
                    "先にマクロの記録を停止してください",
                    "Stop recording the macro first",
                    "请先停止录制宏",
                    "먼저 매크로 기록을 중지하세요"
                )
                .into();
                cx.notify();
                return;
            }
            if tools::tool_command(&cmd) {
                if !matches!(
                    cmd,
                    Command::Files(operations::Action::Select(..))
                        | Command::Keyboard(keyboard::Action::Preferences(_))
                        | Command::Display
                        | Command::ToggleGuides(_)
                ) && let Err(e) = self.focus_tool_source(w, cx)
                {
                    self.notice = e.to_string();
                    cx.notify();
                    return;
                }
                if let Some(reason) = v.read(cx).unavailable(&cmd, cx) {
                    self.notice = reason.into();
                    cx.notify();
                    return;
                }
                self.focus = false;
                v.update(cx, |s, cx| s.dispatch(cmd, w, cx));
                return;
            }
        }
        if self.route_split(&cmd, w, cx) {
            return;
        }
        if formats::local_command(&cmd) {
            if let Some(v) = &self.format {
                let side = self.owner.upgrade().is_some_and(|s| {
                    s.read(cx)
                        .views
                        .group(self.id)
                        .is_some_and(|g| g.current(w, cx) != g.input())
                });
                if side {
                    self.notice = tr!(
                        "F8 で元のペインに移動してください",
                        "Press F8 to return to the original pane",
                        "按 F8 返回原窗格",
                        "F8을 눌러 원래 창으로 돌아가세요"
                    )
                    .into();
                } else {
                    v.update(cx, |s, cx| s.dispatch(cmd, w, cx));
                }
            }
            cx.notify();
            return;
        }
        if let Some(view) = &self.format
            && matches!(cmd, Command::Source(..))
        {
            let v = view.read(cx);
            if v.preview_only()
                || v.tree_only()
                || v.table_only() && !matches!(cmd, Command::Source("c", _))
                || v.tree.focus.is_focused(w) && !matches!(cmd, Command::Source("c", _))
                || v.grid.focus.is_focused(w) && matches!(cmd, Command::Source("v" | "x", _))
            {
                self.notice = tr!(
                    "原文または値の入力欄で操作してください",
                    "Use this in the source or value field",
                    "请在源文本或值输入框中操作",
                    "원문 또는 값 입력란에서 작업하세요"
                )
                .into();
                cx.notify();
                return;
            }
        }
        match cmd {
            Command::CloseTab | Command::CloseLabel(_) => {
                let Some(owner) = self.owner.upgrade() else {
                    return;
                };
                let editor = owner.read(cx);
                let Some(group) = editor.views.group(self.id) else {
                    return;
                };
                let at = if let Command::CloseLabel(revision) = cmd {
                    let Some(tab) = tab_index(&editor.tabs, revision) else {
                        return;
                    };
                    let document = editor.tabs[tab].file.document();
                    let Some(index) = group.items.iter().position(|item| {
                        editor
                            .views
                            .peer(&item.input)
                            .is_some_and(|p| document.same_document(p.revision))
                    }) else {
                        return;
                    };
                    index
                } else {
                    group.active
                };
                let current = group.current(w, cx).clone();
                if self.close(Some(at), cx) {
                    w.remove_window();
                } else if owner
                    .read(cx)
                    .views
                    .group(self.id)
                    .is_some_and(|g| g.current(w, cx) != &current)
                {
                    self.focus = true;
                }
                return;
            }
            Command::New => return self.open(None, cx),
            Command::Open => {
                let prompt = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: true,
                    prompt: None,
                });
                cx.spawn(async move |this, cx| {
                    let result = prompt.await;
                    let _ = this.update(cx, |s, cx| match result {
                        Ok(Ok(Some(paths))) => s.open_paths(&paths, cx),
                        Ok(Ok(None)) => (),
                        _ => {
                            s.notice = tr!(
                                "ファイルを選択できませんでした",
                                "Could not select a file",
                                "无法选择文件",
                                "파일을 선택할 수 없습니다"
                            )
                            .into();
                            cx.notify();
                        }
                    });
                })
                .detach();
                return;
            }
            Command::Workspace(a @ (W::Refresh | W::Reveal | W::CopyPath)) => {
                let path = self.focused_path(w, cx);
                if path.is_none() && !matches!(a, W::Refresh) {
                    self.notice = tr!(
                        "保存済みのファイルを選択してください",
                        "Choose a saved file",
                        "请选择已保存的文件",
                        "저장된 파일을 선택하세요"
                    )
                    .into();
                } else {
                    self.sidebar.update(cx, |s, cx| {
                        s.set_current(path, cx);
                        s.navigate(a, cx)
                    });
                }
            }
            Command::Workspace(W::Add) => return self.sidebar.update(cx, |s, cx| s.add_prompt(cx)),
            Command::Workspace(W::Toolbar) => self.sidebar.update(cx, |s, cx| {
                s.workspace.hide_toolbar = !s.workspace.hide_toolbar;
                cx.emit(Event::Changed);
                cx.notify();
            }),
            Command::Workspace(W::Sidebar) => self.sidebar.update(cx, |s, cx| s.toggle(cx)),
            _ => {
                let mut reopen = None;
                let _ = self.owner.update(cx, |s, cx| {
                    let Some(g) = s.views.group_mut(self.id) else {
                        return;
                    };
                    let input = g.input().clone();
                    match cmd {
                        Command::Tab(i) if i < g.items.len() => g.active = i,
                        Command::Cycle(next) => {
                            let n = g.items.len();
                            g.active = (g.active + if next { 1 } else { n - 1 }) % n;
                        }
                        Command::Workspace(W::Pin) => g.pin(),
                        Command::Workspace(W::Reorder(a, b)) => g.move_to(a, b),
                        Command::Workspace(W::Reopen) => {
                            reopen = g.closed.last().cloned();
                            if reopen.is_none() {
                                self.notice = tr!(
                                    "閉じたファイルはありません",
                                    "No recently closed files",
                                    "没有最近关闭的文件",
                                    "최근 닫은 파일이 없습니다"
                                )
                                .into();
                            }
                        }
                        Command::View(Action::New) => {
                            if let Err(e) = s
                                .ready_to_close(cx)
                                .and_then(|_| s.view_action(Action::New, w, cx))
                            {
                                self.notice = e.to_string();
                            }
                        }
                        Command::View(Action::Focus | Action::Window) | Command::MainWindow => {
                            let input = g.current(w, cx).clone();
                            if s.ready_to_close(cx).is_ok()
                                && !s.macros.recording
                                && s.confirm.is_none()
                                && let Some(p) = s.views.peer(&input)
                                && let Some(index) = tab_index(&s.tabs, p.revision)
                            {
                                if matches!(cmd, Command::View(Action::Window)) {
                                    s.open_detached(index, Some(&input), w, cx);
                                } else {
                                    s.remember_selection(cx);
                                    s.active = index;
                                    s.sync(cx);
                                    if let Some(handle) = s.views.main {
                                        let input = s.input.clone();
                                        cx.defer(move |cx| {
                                            let _ = handle.update(cx, |_, w, cx| {
                                                w.activate_window();
                                                input.update(cx, |i, cx| i.focus(w, cx));
                                            });
                                        });
                                    }
                                }
                            } else {
                                self.notice = tr!(
                                    "主画面の操作を完了してください",
                                    "Finish the action in the main window",
                                    "请完成主窗口中的操作",
                                    "기본 창에서 작업을 완료하세요"
                                )
                                .into();
                            }
                        }
                        _ => {
                            if !s.peer_command(&input, &cmd, w, cx) {
                                self.notice = tr!(
                                    "この操作は主画面から実行してください",
                                    "Use the main window for this action",
                                    "请在主窗口执行此操作",
                                    "기본 창에서 이 작업을 실행하세요"
                                )
                                .into();
                            }
                        }
                    }
                    s.schedule(cx);
                    cx.notify();
                });
                if let Some(path) = reopen {
                    self.open(Some(path), cx);
                }
            }
        }
        self.focus = true;
        cx.notify();
    }

    fn key(&mut self, ev: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.composing(cx) {
            return;
        }
        if !ev.prefer_character_input
            && !ev.keystroke.modifiers.modified()
            && matches!(ev.keystroke.key.as_str(), "pageup" | "pagedown")
            && let Some(owner) = self.owner.upgrade()
            && let Some(group) = owner.read(cx).views.group(self.id)
            && (group.current(w, cx).read(cx).focused(w)
                || self
                    .format
                    .as_ref()
                    .is_some_and(|v| v.read(cx).grid.focus.is_focused(w)))
            && owner
                .read(cx)
                .views
                .peer(group.current(w, cx))
                .is_some_and(|p| p.anchor.is_some())
        {
            let side = group.current(w, cx) != group.input();
            cx.stop_propagation();
            w.prevent_default();
            let m = if ev.keystroke.key == "pageup" {
                pages::Move::Back
            } else {
                pages::Move::Forward
            };
            let cmd = if side {
                Command::SidePage(Some(m))
            } else {
                Command::Navigate(m)
            };
            self.dispatch(cmd, w, cx);
            return;
        }
        let Some(key) = keyboard::shortcut(ev) else {
            return;
        };
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let k = &owner.read(cx).keyboard;
        let Some(id) = keymap::owner(&k.map, &key) else {
            return;
        };
        let Some(item) = k.items.iter().find(|i| i.id == id) else {
            return;
        };
        let cmd = item.command.clone();
        if let Some(v) = &self.format {
            let s = v.read(cx);
            let field = s.macros.visible
                && (s.macros.name.read(cx).focused(w) || s.macros.count.read(cx).focused(w))
                || s.find.visible
                    && s.find
                        .fields()
                        .iter()
                        .any(|f| s.find.field(*f).read(cx).focused(w));
            if field && !s.field_shortcut(&cmd, w, cx) {
                return;
            }
        }
        if self.sidebar.read(cx).filter_focused(w, cx)
            && !matches!(cmd, Command::Workspace(W::Sidebar | W::Add))
        {
            return;
        }
        cx.stop_propagation();
        w.prevent_default();
        if !ev.is_held
            || matches!(
                cmd,
                Command::Source(..)
                    | Command::Find(find::Action::Step(_))
                    | Command::Undo
                    | Command::Redo
            )
        {
            self.dispatch(cmd, w, cx)
        }
    }
}

impl chrome::Host for SourceWindow {
    fn menu(&mut self) -> &mut chrome::State {
        &mut self.menu
    }
    fn run(&mut self, cmd: Command, w: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(cmd, w, cx)
    }
    fn close_detached(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.close(None, cx) {
            w.remove_window();
        }
    }
}

fn control(label: &'static str, cmd: Command, cx: &Context<SourceWindow>) -> impl IntoElement {
    div()
        .id(label)
        .px_2()
        .py_1()
        .rounded_md()
        .flex_shrink_0()
        .cursor_pointer()
        .hover(|d| d.bg(rgb(0xe3e9d2)))
        .on_click(cx.listener(move |s, _, w, cx| s.dispatch(cmd.clone(), w, cx)))
        .child(label)
}

impl Render for SourceWindow {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(owner) = self.owner.upgrade() else {
            return div();
        };
        let editor = owner.read(cx);
        let Some(group) = editor.views.group(self.id) else {
            return div();
        };
        let Some(peer) = editor.views.peer(group.input()) else {
            return div();
        };
        let Some(index) = tab_index(&editor.tabs, peer.revision) else {
            return div();
        };
        let path = self.focused_path(w, cx);
        let widget = group.input().clone();
        let active = group.active;
        let neutral = widget.read(cx).settings().options.neutral;
        let hint = chrome::hint(
            editor,
            "folder.add",
            tr!("フォルダを追加", "Add folder", "添加文件夹", "폴더 추가"),
        );
        let dialog = self.format.as_ref().is_some_and(|v| {
            let v = v.read(cx);
            v.file_menu.is_some() || v.panel.is_some() || v.keyboard.page.is_some()
        });
        let min_content = if dialog {
            540.
        } else {
            crate::view::sidebar::MIN_CONTENT
        };
        self.sidebar.update(cx, |s, cx| {
            s.set_style(neutral, hint, min_content, cx);
            s.set_current(path, cx)
        });
        let target = self.split_focus(w, cx);
        let tree = &self.sidebar.read(cx).workspace;
        let hide_toolbar = tree.hide_toolbar;
        let show = tree.sidebar && w.viewport_size().width >= px(tree.width as f32 + min_content);
        let width = (f32::from(w.viewport_size().width)
            - if show { tree.width as f32 } else { 0. })
            * if dialog {
                1.
            } else {
                owner.read(cx).views.group(self.id).unwrap().width_ratio()
            };
        let width = if !dialog
            && owner
                .read(cx)
                .views
                .group(self.id)
                .unwrap()
                .split
                .as_ref()
                .is_some_and(|s| s.below)
        {
            width - scrollbar::THICKNESS
        } else {
            width
        };
        if self.format.is_none() {
            let v = cx.new(|cx| Editor::format_view(&owner, self.id, widget.clone(), cx));
            cx.subscribe_in(&v, w, |s, _, cmd: &Command, w, cx| {
                s.dispatch(cmd.clone(), w, cx)
            })
            .detach();
            cx.observe(&v, |_, _, cx| cx.notify()).detach();
            self.format = Some(v);
        }
        let formats = self.format.as_ref().unwrap();
        formats.update(cx, |s, cx| {
            if s.workspace.hide_toolbar != hide_toolbar {
                s.workspace.hide_toolbar = hide_toolbar;
                cx.notify();
            }
            if s.projection.as_ref().unwrap().width != width {
                s.projection.as_mut().unwrap().width = width;
                cx.notify();
            }
            s.bind_window_input(widget.clone(), cx);
            s.sync_window_tools(&owner, cx);
        });
        let view = formats.read(cx);
        let modal = view.draft.is_some()
            || view.panel.is_some()
            || view.file_menu.is_some()
            || view.keyboard.page.is_some()
            || view.macros.recording
            || view.macros.playing();
        if !modal
            && (std::mem::take(&mut self.focus)
                || (!show && self.sidebar.read(cx).filter_focused(w, cx)))
        {
            target
                .unwrap_or_else(|| widget.clone())
                .update(cx, |i, cx| i.focus(w, cx));
            self.scroll.scroll_to_item(active);
        }
        let editor = owner.read(cx);
        let Some(group) = editor.views.group(self.id) else {
            return div();
        };
        let Some(peer) = editor.views.peer(group.current(w, cx)) else {
            return div();
        };
        let tab = &editor.tabs[index];
        let input = group.current(w, cx).read(cx);
        let opts = &input.settings().options;
        theme::activate(
            opts.neutral,
            match opts.tone {
                preferences::Tone::System => matches!(
                    w.appearance(),
                    WindowAppearance::Dark | WindowAppearance::VibrantDark
                ),
                preferences::Tone::Light => false,
                preferences::Tone::Dark => true,
            },
        );
        let title = window_title(&tab.title(), tab.file.document().dirty());
        if self.title != title {
            w.set_window_title(&title);
            self.title = title;
        }
        let row = || {
            div()
                .flex()
                .items_center()
                .flex_shrink_0()
                .bg(rgb(0xf7f5ee))
                .border_b_1()
                .border_color(rgb(0xe1ded2))
        };
        let locked = dialog || formats.read(cx).draft.is_some();
        if locked {
            self.menu = Default::default();
        }
        let bars = chrome::Bars {
            editor: formats.read(cx),
            state: &self.menu,
            workspace: &self.sidebar.read(cx).workspace,
            width: w.viewport_size().width.into(),
            height: w.viewport_size().height.into(),
            pinned: group.items[active].pinned,
            split: group.split.is_some(),
            side: group.current(w, cx) != group.input(),
            window: w,
            filter: self.sidebar.read(cx).filter_focused(w, cx),
        };
        let bar = bars.header(cx);
        let tabs: Vec<_> = group
            .items
            .iter()
            .filter_map(|item| {
                let p = editor.views.peer(&item.input)?;
                Some(&editor.tabs[tab_index(&editor.tabs, p.revision)?])
            })
            .collect();
        let labels = tabs.iter().enumerate().map(|(i, t)| chrome::TabLabel {
            index: i,
            revision: t.file.document().revision(),
            mode: editor
                .views
                .peer(&group.items[i].input)
                .and_then(|p| p.format.as_ref())
                .map_or(t.mode, |f| f.mode),
            title: t.file.path().map_or_else(
                || t.title(),
                |path| workspace::tab_label(path, tabs.iter().filter_map(|t| t.file.path())),
            ),
            pinned: group.items[i].pinned,
            dirty: t.file.document().dirty(),
        });
        let tabs = bars.tabs(labels, active, &self.scroll, cx);
        let body = div().flex().flex_col().min_w_0().flex_1().child(tabs);
        let mut content = div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .min_w_0()
            .flex_1();
        if tab.file.is_streamed() {
            content = content.child(chrome::stream(tab, cx));
        }
        content = content.child(div().flex_1().min_h_0().child(formats.clone()));
        let body = body.child(if modal {
            content
        } else {
            self.split_content(content, editor, group, w, cx)
        });
        let message = if formats.read(cx).macros.playing() {
            tr!(
                "マクロ再生中　Esc で停止",
                "Playing macro · Esc to stop",
                "正在回放宏　按 Esc 停止",
                "매크로 재생 중　Esc로 중지"
            )
            .into()
        } else if editor.views.editing.is_some() {
            tr!(
                "操作中の画面で確定またはキャンセルしてください",
                "Confirm or cancel in the active window",
                "请在操作中的窗口确认或取消",
                "작업 중인 창에서 확인하거나 취소하세요"
            )
            .into()
        } else if input.blocked {
            tr!(
                "主画面の操作を完了してください",
                "Finish the action in the main window",
                "请完成主窗口中的操作",
                "기본 창에서 작업을 완료하세요"
            )
            .into()
        } else if let Some(error) = editor.recovery.failure() {
            error.to_owned()
        } else if !self.notice.is_empty() {
            self.notice.clone()
        } else if !peer.message.is_empty() {
            peer.message.clone()
        } else if peer.anchor.is_some() {
            peer.range_label()
        } else {
            tab_index(&editor.tabs, peer.revision)
                .and_then(|i| editor.tabs[i].file.path())
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0xfffefa))
            .text_color(rgb(0x352f27))
            .text_sm()
            .font_family(crate::language::family())
            .child(
                div()
                    .id("detached-source")
                    .flex()
                    .flex_col()
                    .size_full()
                    .on_key_down(cx.listener(Self::key))
                    .on_drop(cx.listener(|s, paths: &ExternalPaths, _, cx| {
                        s.open_paths(paths.paths(), cx)
                    }))
                    .child(bar)
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_h_0()
                            .when(show, |d| d.child(self.sidebar.clone()))
                            .child(body),
                    )
                    .child(scrollbar::strip(
                        "detached-footer",
                        row()
                            .h(px(32.))
                            .px_3()
                            .gap_3()
                            .text_xs()
                            .child(input.status())
                            .child(
                                div()
                                    .flex_grow_1()
                                    .flex_shrink_0()
                                    .text_color(rgb(0x803f21))
                                    .child(message),
                            )
                            .when(!bars.side, |d| {
                                d.child(bars.editor.tab().mode.name())
                                    .child(tab.file.codec().charset.name())
                                    .when(tab.file.codec().bom, |d| d.child("BOM"))
                            }),
                        32.,
                    ))
                    .when(!locked, |d| bars.bind(d, cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::window_title;
    use nisaba::i18n::{Language::*, with_language};

    #[test]
    fn window_title_keeps_name_and_dirty_marker_when_language_changes() {
        let name = "別窓.原文.편집.md";
        for (lang, suffix) in [
            (Ja, "別窓"),
            (En, "Separate window"),
            (Zh, "独立窗口"),
            (Ko, "별도 창"),
        ] {
            with_language(lang, || {
                assert_eq!(
                    window_title(name, false),
                    format!("nisaba  ·  {name}  ·  {suffix}")
                );
                assert_eq!(
                    window_title(name, true),
                    format!("nisaba  ·  {name} ●  ·  {suffix}")
                );
            });
        }
    }
}
