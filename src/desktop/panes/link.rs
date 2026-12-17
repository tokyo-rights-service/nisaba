//! Choose the actual session for a detached view and return a seere request
//! to its sending tab. A view's stage has no path or original byte hash.
use super::*;

impl Editor {
    // Only an acknowledged original changes the return destination. Each
    // document has its own sender, and closing a view drops its marker.
    pub(crate) fn remember_seere_sender(
        &mut self,
        revision: Revision,
        input: WeakEntity<Input>,
        cx: &mut Context<Self>,
    ) {
        let Some(input) = input.upgrade() else { return };
        let remember = |owner: &mut Self| {
            let Some(index) = tab_index(&owner.tabs, revision) else {
                return;
            };
            let doc = owner.tabs[index].file.document();
            for p in &mut owner.views.peers {
                if doc.same_document(p.revision) {
                    p.seere_origin = p.input == input;
                }
            }
        };
        if let Some(v) = &self.projection {
            let _ = v.owner.update(cx, |owner, _| remember(owner));
        } else {
            remember(self);
        }
    }

    pub(crate) fn seere_owner(&self) -> Result<Option<Entity<Self>>> {
        self.projection
            .as_ref()
            .map(|v| v.owner.upgrade().context("窓が閉じられました"))
            .transpose()
    }

    pub(crate) fn seere_tab<'a>(&'a self, cx: &'a App) -> Result<&'a Tab> {
        let Some(owner) = self.seere_owner()? else {
            return Ok(self.tab());
        };
        let owner = owner.read(cx);
        let index =
            tab_index(&owner.tabs, self.doc().revision()).context("文書が閉じられました")?;
        Ok(&owner.tabs[index])
    }

    pub(crate) fn seere_current(&self, index: usize, source: &Entity<Input>) -> bool {
        self.views.groups.iter().any(|g| g.input() == source)
            && self
                .views
                .peer(source)
                .is_some_and(|p| p.current(self.tabs[index].file.document()))
    }

    pub fn window_seere(&mut self, action: seere::Action, cx: &mut Context<Self>) -> Result<()> {
        if self.panel.is_none() {
            self.ready_to_close(cx)?;
        }
        ensure!(!self.macros.recording, "先に記録を停止してください");
        let mut result = Ok(());
        // Reuse the version, composition and modal guards of table editing.
        // Saves run against the canonical session and do not edit the stage.
        self.with_view_edit(cx, |s, cx| {
            s.remember_selection(cx);
            s.notice.clear();
            result = s.seere_action(action, cx);
            cx.notify();
            true
        });
        result
    }

    // Return to the sender if the document is still there. Otherwise use the
    // main tab when visible and only then fall back to another detached view.
    fn seere_destination(&self, tab: &Tab) -> Option<(usize, usize)> {
        let mut fallback = None;
        for (n, g) in self.views.groups.iter().enumerate() {
            for (i, item) in g.items.iter().enumerate() {
                let Some(p) = self.views.peer(&item.input) else {
                    continue;
                };
                if tab.file.document().same_document(p.revision) {
                    if p.seere_origin {
                        return Some((n, i));
                    }
                    if tab.views.hidden && fallback.is_none() {
                        fallback = Some((n, i));
                    }
                }
            }
        }
        fallback
    }

    pub(crate) fn receive_in_window(
        &mut self,
        index: usize,
        incoming: Option<&Tab>,
        positioned: bool,
        cx: &mut Context<Self>,
    ) -> Result<bool> {
        let tab = &self.tabs[index];
        let Some((n, i)) = self.seere_destination(tab) else {
            return Ok(false);
        };
        let g = &self.views.groups[n];
        let handle = g
            .handle
            .and_then(|h| h.downcast::<detached::SourceWindow>())
            .context("別窓の表示後に再試行してください")?;
        let w = handle.read(cx)?;
        let view = w
            .format
            .as_ref()
            .context("別窓の表示後に再試行してください")?
            .clone();
        let v = view.read(cx);
        ensure!(
            !w.tools_busy(cx) && !v.macros.recording && !v.macros.playing() && !g.composing(cx),
            "別窓での操作を完了してから再試行してください"
        );
        let input = g.items[i].input.clone();
        let peer = self
            .views
            .peers
            .iter_mut()
            .find(|p| p.input == input)
            .context("表示が閉じられました")?;
        ensure!(peer.current(tab.file.document()), "別窓の原文を更新中です");
        let version = tab.file.document().revision();
        let update = if let Some(incoming) = incoming {
            let mut format = peer.format.clone().unwrap_or_else(|| Format::from(tab));
            tab.compatible_view(incoming, format.mode, format.simple, format.header)?;
            format.mode = incoming.mode;
            format.header = incoming.linked_header;
            peer.format = Some(format);
            if positioned {
                let pos = incoming.selection;
                // A reverse selection keeps the caret at the field start.
                // Replacing the contents of the same page also erases active
                // search highlights, so only load when the page must change.
                if peer.revision == version
                    && pos.head >= peer.page.start
                    && pos.anchor <= peer.page.end
                {
                    let state =
                        ViewState::select(pos.anchor - peer.page.start, pos.head - peer.page.start);
                    input.update(cx, |i, cx| i.restore_selection(state, cx));
                } else {
                    peer.load(tab, pos, cx);
                }
            }
            let empty = incoming
                .linked_empty
                .map(|(_, at, sep, l, c)| (version, at, sep, l, c));
            Some((incoming.mode, incoming.linked_header, empty))
        } else {
            // The user accepted "show edits" after a conflict. Never read
            // from disk or apply the old requested position in this branch.
            None
        };
        self.views.groups[n].active = i;
        self.schedule(cx);
        cx.notify();
        // Rebinding the renderer reads its owner, so wait for this update
        // to finish. Check focus and identity before touching the window.
        let owner = cx.weak_entity();
        cx.defer(move |cx| {
            let Some(owner) = owner.upgrade() else { return };
            let s = owner.read(cx);
            if !s.views.groups.iter().any(|g| g.input() == &input)
                || !s.views.peer(&input).is_some_and(|p| p.revision == version)
            {
                return;
            }
            let _ = handle.update(cx, |w, win, cx| {
                if w.tools_busy(cx) {
                    return;
                }
                view.update(cx, |v, cx| {
                    v.bind_window_input(input.clone(), cx);
                    if let Some((mode, header, empty)) = update {
                        if positioned && v.grid.missing(v.tab()) {
                            // A missing column may share its insertion point
                            // with the incoming empty field.
                            v.grid = view::Grid::new(cx);
                        }
                        v.tab_mut().mode = mode;
                        v.tab_mut().linked_header = header;
                        if positioned {
                            v.tab_mut().linked_empty = empty;
                        }
                        v.grid_cursor = None;
                        v.refresh_rows(cx);
                        v.refresh_json(cx);
                        v.refresh_preview(cx);
                        v.notice = "seere から開きました".into();
                    }
                    cx.notify();
                });
                win.activate_window();
                input.update(cx, |i, cx| i.focus(win, cx));
                cx.notify();
            });
        });
        Ok(true)
    }
}
