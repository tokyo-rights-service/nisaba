//! One extra source view per native window. Only the primary pane follows
//! the tab strip. The secondary pane stays bound to its original document.
use super::*;
use crate::panes::groups::LocalSplit;

// Keep the saved ratio for larger windows. Reserve room for the two
// menu and toolbar, optional format controls, and at least one grid row.
fn visible_percent(side: &LocalSplit, w: &Window, hidden: bool) -> u8 {
    if !side.below {
        return side.percent;
    }
    // Window toolbar, tabs and footer are outside the split.
    let height = (f32::from(w.viewport_size().height) - chrome::outside_editor(hidden)).max(1.);
    let lower = (24000. / height).ceil().min(65.) as u8;
    let upper = (100. - 13500. / height).floor().clamp(65., 75.) as u8;
    side.percent.clamp(lower, upper)
}

struct Divider(u64);

impl Render for Divider {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Editor {
    fn split_local(
        &mut self,
        id: u64,
        below: bool,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let g = self.views.group_mut(id).context(tr!(
            "窓が閉じられました",
            "Window closed",
            "窗口已关闭",
            "창이 닫혔습니다"
        ))?;
        let origin = g.input().clone();
        if let Some(side) = &mut g.split
            && (side.origin == origin || side.input.read(cx).focused(w))
        {
            side.below = below;
            return Ok(());
        }
        let peer = self.views.peer(&origin).context(tr!(
            "タブが閉じられました",
            "Tab closed",
            "标签页已关闭",
            "탭이 닫혔습니다"
        ))?;
        let i = tab_index(&self.tabs, peer.revision).context(tr!(
            "文書が閉じられました",
            "Document closed",
            "文档已关闭",
            "문서가 닫혔습니다"
        ))?;
        ensure!(
            peer.current(self.tabs[i].file.document()),
            tr!(
                "原文を更新中です",
                "Updating source…",
                "正在更新源文本…",
                "원문 업데이트 중…"
            )
        );
        let state = peer.absolute(origin.read(cx));
        let page = peer.page.clone();
        self.views.remove_split(id);
        let input = self.add_view(i, true, page, state, cx);
        self.views.group_mut(id).unwrap().split = Some(LocalSplit {
            origin,
            input,
            below,
            percent: 50,
            focused: false,
        });
        Ok(())
    }
}

impl SourceWindow {
    pub(super) fn split_focus(&self, w: &Window, cx: &mut Context<Self>) -> Option<Entity<Input>> {
        let owner = self.owner.upgrade()?;
        let g = owner.read(cx).views.group(self.id)?;
        let side = g.split.as_ref()?;
        // Restore focus only when the window is first opened. A subsequent
        // tab change always returns focus to the newly selected tab.
        if self.focus && side.focused && w.focused(cx).is_none() {
            return Some(side.input.clone());
        }
        let focused = !self.focus && side.input.read(cx).focused(w);
        if side.focused != focused {
            owner.update(cx, |s, cx| {
                if let Some(side) = s.views.group_mut(self.id).and_then(|g| g.split.as_mut()) {
                    side.focused = focused;
                    s.schedule(cx);
                }
            });
        }
        None
    }

    // Toolbars belong to the tab pane. Bring the focused split's actual
    // document, page and selection there before opening a tool.
    pub(super) fn focus_tool_source(&self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let owner = self.owner.upgrade().context(tr!(
            "窓が閉じられました",
            "Window closed",
            "窗口已关闭",
            "창이 닫혔습니다"
        ))?;
        let g = owner.read(cx).views.group(self.id).context(tr!(
            "窓が閉じられました",
            "Window closed",
            "窗口已关闭",
            "창이 닫혔습니다"
        ))?;
        if g.current(w, cx) == g.input() {
            return Ok(());
        }
        let input = owner.update(cx, |s, cx| -> Result<Entity<Input>> {
            let g = s.views.group_mut(self.id).unwrap();
            let side = g.split.as_ref().unwrap();
            let origin = side.origin.clone();
            let input = side.input.clone();
            let active = g.items.iter().position(|t| t.input == origin).context(tr!(
                "分割元が閉じられました",
                "Original pane closed",
                "原窗格已关闭",
                "원래 창이 닫혔습니다"
            ))?;
            let peer = s.views.peer(&input).context(tr!(
                "表示がありません",
                "No view available",
                "没有可用视图",
                "사용 가능한 보기가 없습니다"
            ))?;
            let index = tab_index(&s.tabs, peer.revision).context(tr!(
                "タブがありません",
                "No tabs",
                "没有标签页",
                "탭이 없습니다"
            ))?;
            let tab = &s.tabs[index];
            ensure!(
                peer.current(tab.file.document()),
                tr!(
                    "文書を更新中です",
                    "Updating document…",
                    "正在更新文档…",
                    "문서 업데이트 중…"
                )
            );
            ensure!(
                input.read(cx).plain_selection(),
                tr!(
                    "分割先の矩形選択・複数選択を解除してください",
                    "Clear rectangular or multiple selections in the second pane",
                    "请取消第二个窗格中的矩形选区或多选",
                    "두 번째 창에서 직사각형 선택 또는 다중 선택을 해제하세요"
                )
            );
            let state = peer.absolute(input.read(cx));
            let page = peer.page.clone();
            let target = s
                .views
                .peers
                .iter_mut()
                .find(|p| p.input == origin)
                .context(tr!(
                    "表示がありません",
                    "No view available",
                    "没有可用视图",
                    "사용 가능한 보기가 없습니다"
                ))?;
            if target.page == page && target.current(tab.file.document()) {
                let local = input.read(cx).state();
                target
                    .input
                    .update(cx, |i, cx| i.restore_selection(local, cx));
            } else {
                target.page = page;
                target.load(tab, state, cx);
            }
            s.views.group_mut(self.id).unwrap().active = active;
            s.schedule(cx);
            cx.notify();
            Ok(origin)
        })?;
        input.update(cx, |i, cx| i.focus(w, cx));
        self.format
            .as_ref()
            .unwrap()
            .update(cx, |s, cx| s.bind_window_input(input, cx));
        Ok(())
    }

    pub(super) fn route_split(
        &mut self,
        command: &Command,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(owner) = self.owner.upgrade() else {
            return false;
        };
        let Some(g) = owner.read(cx).views.group(self.id) else {
            return false;
        };
        let side = g.split.as_ref().map(|s| s.input.clone());
        let focused = side.as_ref().is_some_and(|input| input.read(cx).focused(w));
        match command {
            Command::View(Action::Right | Action::Below) => {
                let below = matches!(command, Command::View(Action::Below));
                if let Err(e) = owner.update(cx, |s, cx| {
                    s.split_local(self.id, below, w, cx)?;
                    s.schedule(cx);
                    cx.notify();
                    Ok::<_, anyhow::Error>(())
                }) {
                    self.notice = e.to_string();
                }
            }
            Command::View(Action::Single) => {
                owner.update(cx, |s, cx| {
                    s.views.remove_split(self.id);
                    s.schedule(cx);
                    cx.notify();
                });
                self.focus = true;
            }
            Command::View(Action::Resize(delta)) => {
                owner.update(cx, |s, cx| {
                    if let Some(side) = s.views.group_mut(self.id).and_then(|g| g.split.as_mut()) {
                        side.percent = if *delta == 0 {
                            50
                        } else {
                            visible_percent(side, w, self.sidebar.read(cx).workspace.hide_toolbar)
                                .saturating_add_signed(*delta)
                                .clamp(25, 75)
                        };
                        s.schedule(cx);
                        cx.notify();
                    }
                });
            }
            Command::View(Action::Focus) if side.is_some() => {
                if focused {
                    self.focus = true;
                } else if let Some(input) = side {
                    self.focus = false;
                    input.update(cx, |i, cx| i.focus(w, cx));
                }
            }
            Command::SidePage(m) => {
                if let Some(input) = side {
                    let cmd = m.map_or(Command::ToggleRead, Command::Navigate);
                    owner.update(cx, |s, cx| s.peer_command(&input, &cmd, w, cx));
                    self.focus = false;
                    input.update(cx, |i, cx| i.focus(w, cx));
                }
            }
            Command::Source(..)
            | Command::Save
            | Command::SaveCopy
            | Command::SaveUtf8
            | Command::Undo
            | Command::Redo
                if focused =>
            {
                if let Some(input) = side {
                    owner.update(cx, |s, cx| s.peer_command(&input, command, w, cx));
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    fn move_divider(
        &mut self,
        event: &DragMoveEvent<Divider>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.drag(cx).0 != self.id {
            return;
        }
        let _ = self.owner.update(cx, |s, cx| {
            let Some(side) = s.views.group_mut(self.id).and_then(|g| g.split.as_mut()) else {
                return;
            };
            let local = event.event.position - event.bounds.origin;
            let size = event.bounds.size;
            let share = if side.below {
                local.y / size.height
            } else {
                local.x / size.width
            };
            if share.is_finite() {
                let next = (share * 100.).round().clamp(25., 75.) as u8;
                if next != side.percent {
                    side.percent = next;
                    s.schedule(cx);
                    cx.notify();
                }
            }
        });
    }

    pub(super) fn split_content(
        &self,
        content: Div,
        editor: &Editor,
        group: &Group,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let Some(side) = &group.split else {
            return content;
        };
        let Some(peer) = editor.views.peer(&side.input) else {
            return content;
        };
        let Some(index) = tab_index(&editor.tabs, peer.revision) else {
            return content;
        };
        let tab = &editor.tabs[index];
        let focused = side.input.read(cx).focused(w);
        let percent = visible_percent(side, w, self.sidebar.read(cx).workspace.hide_toolbar);
        let ratio = relative(f32::from(percent) / 100.);
        let row = |active| {
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .px_1()
                .h(px(34.))
                .text_xs()
                .bg(rgb(if active { 0xe9ecd9 } else { 0xf7f5ee }))
                .text_color(rgb(0x586531))
        };
        let wrap = || {
            div()
                .flex()
                .flex_col()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
        };
        let active = self.format.as_ref().unwrap().read(cx).tab();
        let upper = view::pane_minimum(active.mode, active.file.is_streamed(), true);
        let lower = view::pane_minimum(Mode::Text, tab.file.is_streamed(), false);
        let first = wrap()
            .when(side.below, |d| d.h(ratio).w_full().min_h(upper))
            .when(!side.below, |d| d.flex_shrink_0().w(ratio).h_full())
            .child(scrollbar::strip(
                "primary-bar",
                row(!focused)
                    .child(div().flex_grow_1().flex_shrink_0().child(tr!(
                        "選択中のタブ",
                        "Current tab",
                        "当前标签页",
                        "현재 탭"
                    )))
                    .child(control("−", Command::View(Action::Resize(-10)), cx))
                    .child(
                        div()
                            .id("ratio-reset")
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .hover(|d| d.bg(rgb(0xe3e9d2)))
                            .on_click(cx.listener(|s, _, w, cx| {
                                s.dispatch(Command::View(Action::Resize(0)), w, cx)
                            }))
                            .child(format!("{percent}%")),
                    )
                    .child(control("＋", Command::View(Action::Resize(10)), cx)),
                34.,
            ))
            .child(content);
        let divider = div()
            .id("window-divider")
            .flex_shrink_0()
            .bg(rgb(0xe1ded2))
            .hover(|d| d.bg(rgb(0x586531)))
            .when(side.below, |d| d.h(px(5.)).w_full().cursor_row_resize())
            .when(!side.below, |d| d.w(px(5.)).h_full().cursor_col_resize())
            .on_drag(Divider(self.id), |d, _, _, cx| cx.new(|_| Divider(d.0)));
        let name = trf!(
            "原文　{}{}",
            "Source  {}{}",
            "源文本　{}{}",
            "원문　{}{}",
            tab.title(),
            if tab.file.document().dirty() {
                " ●"
            } else {
                ""
            }
        );
        let mut second =
            wrap()
                .flex_1()
                .when(side.below, |d| d.min_h(lower))
                .child(scrollbar::strip(
                    "secondary-bar",
                    row(focused)
                        .child(div().flex_grow_1().flex_shrink_0().child(name))
                        .child(control(
                            tr!("切替", "Switch", "切换", "전환"),
                            Command::View(Action::Focus),
                            cx,
                        ))
                        .child(control(
                            tr!("解除", "Unsplit", "取消拆分", "분할 해제"),
                            Command::View(Action::Single),
                            cx,
                        )),
                    34.,
                ));
        if tab.file.is_streamed() {
            let mut line = row(false);
            for (label, m) in pages::moves() {
                line = line.child(control(label, Command::SidePage(Some(m)), cx));
            }
            if tab.has_more() {
                line = line.child(control(
                    if tab.loading.task.is_some() {
                        tr!("一時停止", "Pause", "暂停", "일시 정지")
                    } else {
                        tr!("再開", "Resume", "继续", "계속")
                    },
                    Command::SidePage(None),
                    cx,
                ));
            }
            second = second.child(scrollbar::strip(
                "side-page",
                line.child(if tab.has_more() {
                    tab.status()
                } else {
                    peer.range_label()
                }),
                34.,
            ));
        }
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .on_drag_move(cx.listener(Self::move_divider))
            .when(side.below, |d| d.flex_col())
            .child(first)
            .child(divider)
            .child(
                second.child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(side.input.clone()),
                ),
            )
            .when(side.below, |d| scrollbar::stack(d, upper + lower + px(5.)))
    }
}
