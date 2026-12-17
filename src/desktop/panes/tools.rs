//! One search bar, recorder and command palette per native window. File
//! operations and undo always go back to the owning window's real peers.
use super::*;
use automation::Action as Macro;
use keyboard::{Action as Key, Page};
use nisaba::macros::{Playback, Report};
use workspace::Action as Workspace;

impl EventEmitter<Command> for Editor {}

pub(super) fn tool_command(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::Find(_)
            | Command::Macro(_)
            | Command::Keyboard(_)
            | Command::Seere(_)
            | Command::Files(_)
            | Command::Display
            | Command::ToggleGuides(_)
    )
}

fn selected_macro(
    previous: &[commands::Item],
    selected: Option<usize>,
    updated: &[commands::Item],
) -> Option<usize> {
    let mut entries = previous.iter().filter_map(|item| match item.command {
        Command::Macro(Macro::Shortcut(i)) => Some((i, &item.id)),
        _ => None,
    });
    let id = if let Some(index) = selected {
        Some(entries.find(|(i, _)| *i == index)?.1)
    } else if entries.next().is_some() {
        // A previous deletion left this window with no selection.
        return None;
    } else {
        None
    };
    updated.iter().find_map(|item| match item.command {
        Command::Macro(Macro::Shortcut(i)) if id.is_none_or(|id| *id == item.id) => Some(i),
        _ => None,
    })
}

impl Editor {
    // Stored commands are shared. Keep the selection by stable command ID:
    // deleting a macro in another window must not silently retarget F7.
    fn adopt_catalog(&mut self, other: &Editor, cx: &App) {
        if Arc::ptr_eq(&self.keyboard.generation, &other.keyboard.generation) {
            return;
        }
        self.macros.selected = selected_macro(
            &self.keyboard.items,
            self.macros.selected,
            &other.keyboard.items,
        );
        self.macros.confirming = false;
        self.macros.list = false;
        self.macros.store = other.macros.store.clone();
        let k = &mut self.keyboard;
        k.store = other.keyboard.store.clone();
        k.refresh(&self.macros);
        k.generation = other.keyboard.generation.clone();
        if k.page.is_some() {
            if k.page == Some(Page::Preferences) {
                // Keep the preferences modal and its release path intact.
                // A confirmation could describe an obsolete set of keys.
                self.preferences.plan = None;
                self.preferences.screen = options_panel::Screen::List;
                self.preferences.select(0);
            } else {
                if !matches!(k.page, Some(Page::Palette | Page::Line)) {
                    k.page = Some(Page::Settings);
                }
                k.filter(cx);
            }
            k.pending = None;
            k.message = "キー割当またはマクロが更新されました。対象を確認してください".into();
        }
    }

    pub(super) fn sync_window_tools(&mut self, owner: &Entity<Editor>, cx: &mut Context<Self>) {
        if !Arc::ptr_eq(
            &self.keyboard.generation,
            &owner.read(cx).keyboard.generation,
        ) {
            self.adopt_catalog(owner.read(cx), cx);
            cx.notify();
        }
        let v = self.projection.as_mut().unwrap();
        let options = &v.source.read(cx).settings().options;
        if v.options.as_ref() != Some(options) && self.draft.is_none() {
            let previous = v.options.replace(options.clone());
            self.reflect_settings(previous.as_ref(), cx);
        }
    }

    pub fn window_disabled(&self, cmd: &Command, cx: &App) -> Option<&'static str> {
        let v = self.projection.as_ref()?;
        let owner = v.owner.upgrade()?;
        let editor = owner.read(cx);
        let group = editor.views.group(v.id)?;
        match cmd {
            Command::Undo | Command::Redo => {
                let i = tab_index(&editor.tabs, self.doc().revision())?;
                editor.tabs[i]
                    .file
                    .document()
                    .history_cursor(matches!(cmd, Command::Redo))
                    .is_none()
                    .then_some("履歴なし")
            }
            Command::Cycle(_) if group.items.len() == 1 => Some("タブが1つ"),
            Command::View(Action::Focus | Action::Single) if group.split.is_none() => {
                Some("分割中のみ")
            }
            Command::Workspace(Workspace::Reopen) if group.closed.is_empty() => Some("履歴なし"),
            Command::Recovery => Some("主画面から実行"),
            _ => None,
        }
    }

    pub fn dispatch_window(&mut self, cmd: Command, w: &mut Window, cx: &mut Context<Self>) {
        if self.macros.playing() {
            if matches!(cmd, Command::Macro(Macro::Stop)) {
                self.macros.cancel(None);
            }
            cx.notify();
            return;
        }
        if let Command::Keyboard(action) = cmd {
            if matches!(action, Key::Preferences(_)) {
                self.with_view_edit(cx, |s, cx| {
                    if matches!(s.panel, Some(Panel::Display)) {
                        s.panel = None;
                    }
                    s.window_keyboard(action, w, cx);
                    true
                });
            } else {
                self.window_keyboard(action, w, cx);
            }
            return;
        }
        if self.keyboard.page.is_some() {
            return;
        }
        if self.macros.recording
            && !matches!(
                cmd,
                Command::Find(_)
                    | Command::Macro(_)
                    | Command::Edit(Target::Cell(..))
                    | Command::Apply
                    | Command::Cancel
                    | Command::Source(..)
                    | Command::Save
            )
        {
            self.macros.status = "この操作の前に記録を停止してください".into();
            cx.notify();
            return;
        }
        match cmd {
            Command::Seere(action) => {
                if let Err(e) = self.window_seere(action, cx) {
                    self.notice = e.to_string();
                }
                if self.panel.is_some() {
                    self.file_focus.focus(w, cx);
                } else {
                    self.input.update(cx, |i, cx| i.focus(w, cx));
                }
                cx.notify();
            }
            Command::Find(action) => {
                let mut run = |s: &mut Self, cx: &mut Context<Self>| {
                    if let Err(e) = s.find_action(action, w, cx) {
                        if s.find.visible {
                            s.find.status = e.to_string()
                        } else {
                            s.notice = e.to_string()
                        }
                    }
                    cx.notify();
                    true
                };
                if matches!(action, find::Action::Apply(_)) {
                    self.with_view_edit(cx, run);
                } else {
                    run(self, cx);
                }
            }
            Command::Macro(action) => {
                let Some(owner) = self.projection.as_ref().unwrap().owner.upgrade() else {
                    return;
                };
                if !Arc::ptr_eq(
                    &owner.read(cx).keyboard.generation,
                    &self.keyboard.generation,
                ) && !self.macros.recording
                {
                    self.adopt_catalog(owner.read(cx), cx);
                    self.macros.status = "マクロ一覧を更新しました。対象を確認してください".into();
                    self.macros.visible = true;
                    cx.notify();
                    return;
                }
                let mut run = |s: &mut Self, cx: &mut Context<Self>| {
                    if let Err(e) = s.macro_action(action, w, cx) {
                        s.macros.status = e.to_string();
                        s.notice = e.to_string();
                    }
                    if matches!(action, Macro::Save | Macro::Remove) {
                        s.keyboard.refresh(&s.macros);
                        let _ = s
                            .projection
                            .as_ref()
                            .unwrap()
                            .owner
                            .update(cx, |owner, cx| {
                                owner.adopt_catalog(s, cx);
                                cx.notify()
                            });
                    }
                    cx.notify();
                    true
                };
                if matches!(action, Macro::Stop)
                    || (action == Macro::Record && self.macros.recording)
                {
                    run(self, cx);
                } else {
                    self.with_view_edit(cx, run);
                }
            }
            cmd if formats::local_command(&cmd) => self.dispatch_format(cmd, w, cx),
            cmd => cx.emit(cmd),
        }
    }

    fn window_keyboard(&mut self, action: Key, w: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.projection.as_ref().unwrap().owner.upgrade() else {
            return;
        };
        let result = (|| -> Result<()> {
            if self.macros.recording {
                ensure!(
                    matches!(
                        action,
                        Key::Palette | Key::Choose(_) | Key::Accept | Key::Close | Key::Back
                    ),
                    "マクロを記録中です"
                );
            }
            let editor = owner.read(cx);
            if !Arc::ptr_eq(&editor.keyboard.generation, &self.keyboard.generation) {
                self.adopt_catalog(editor, cx);
                return Ok(());
            }
            if matches!(action, Key::Reload)
                || (self.keyboard.page == Some(Page::Confirm) && action == Key::Accept)
            {
                editor.ready_to_close(cx)?;
                ensure!(
                    editor.confirm.is_none() && !editor.macros.recording,
                    "主画面の操作を完了してください"
                );
            }
            let previous = self.keyboard.generation.clone();
            self.keyboard_action(action, w, cx)?;
            if !Arc::ptr_eq(&previous, &self.keyboard.generation) {
                owner.update(cx, |editor, cx| {
                    editor.adopt_catalog(self, cx);
                    cx.notify()
                });
            }
            Ok(())
        })();
        if let Err(e) = result {
            if self.keyboard.page.is_some() {
                self.keyboard.message = e.to_string()
            } else {
                self.notice = e.to_string()
            }
        }
        cx.notify();
    }

    // Playback can contain many edits. Commit its worker once directly to
    // the authoritative document, never one commit per replayed keystroke.
    pub fn finish_window_playback(
        &mut self,
        playback: Playback,
        report: Report,
        switch: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let v = self.projection.as_ref().unwrap();
        let Some(owner) = v.owner.upgrade() else {
            return;
        };
        let id = v.id;
        let source = v.source.clone();
        let result = owner.update(cx, |editor, cx| -> Result<(usize, usize)> {
            ensure!(editor.views.editing == Some(id), "再生元が変わりました");
            editor.views.editing = None;
            cx.notify();
            let p = editor
                .views
                .peers
                .iter_mut()
                .find(|p| p.input == source)
                .context("表示が閉じられました")?;
            let index = tab_index(&editor.tabs, p.revision).context("再生元が閉じられました")?;
            let tab = &mut editor.tabs[index];
            let doc = tab.file.document();
            let before = doc.revision();
            let anchor = tab.file.is_streamed().then(|| doc.stream_anchor());
            let old = (anchor.is_none() && index != editor.active).then(|| tab.visible_text());
            let cursor = playback.commit(tab.file.document_mut())?;
            let line = tab
                .file
                .document()
                .buffer()
                .slice(0..cursor.head)?
                .line_breaks()
                + 1;
            let changed = before != tab.file.document().revision();
            let state = ViewState::select(cursor.anchor, cursor.head);
            if !changed && !tab.file.is_streamed() {
                source.update(cx, |i, cx| i.restore_selection(state, cx));
            } else {
                p.load(tab, state, cx);
            }
            if changed {
                editor.reflect_peer_change(index, &source, old, anchor, cx);
            }
            Ok((line, cursor.head))
        });
        self.macros.status = match result {
            Ok((line, at)) => format!(
                "{}　再生 {} 回　{} 行目（UTF-8 {} B）",
                report.reason, report.completed, line, at
            ),
            Err(e) => e.to_string(),
        };
        self.bind_window_input(source, cx);
        if let Some(n) = switch {
            cx.emit(Command::Tab(n));
        } else {
            self.restore_focus = true;
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{commands, macro_store, selected_macro};

    #[test]
    fn deleting_a_macro_cannot_redirect_playback_after_another_update() {
        let entry = |name: &str| macro_store::Entry {
            name: name.into(),
            steps: vec![],
            key: None,
        };
        let original = commands::catalog(&[entry("A"), entry("B")]);
        let remaining = commands::catalog(&[entry("A")]);
        let updated = commands::catalog(&[entry("C"), entry("A")]);
        let deleted = selected_macro(&original, Some(1), &remaining);
        assert_eq!(deleted, None);
        assert_eq!(selected_macro(&remaining, deleted, &updated), None);
        assert_eq!(selected_macro(&remaining, Some(0), &updated), Some(1));
        assert_eq!(selected_macro(&[], None, &original), Some(0));
    }
}
