//! A detached window uses the same structured controls as the primary editor.
//! Only the active tab has a renderer. Its input is the existing peer, and a
//! field draft uses a separate input that can never emit a source edit.
use super::*;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Format {
    pub mode: Mode,
    markdown: md::Layout,
    outline: bool,
    pub tree: tree::Settings,
    #[serde(default)]
    table_layout: TableLayout,
    #[serde(default)]
    format_split: view::FormatSplit,
    pub(super) simple: bool,
    pub header: Option<usize>,
}

pub(super) fn restore<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Format>, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(d)?).ok())
}

impl From<&Tab> for Format {
    fn from(tab: &Tab) -> Self {
        Self {
            mode: tab.mode,
            markdown: tab.md.layout,
            outline: tab.md.outline,
            tree: tab.tree.clone(),
            table_layout: tab.table_layout,
            format_split: tab.format_split,
            simple: tab.simple,
            header: tab.linked_header,
        }
    }
}

impl Format {
    fn stage(&self, tab: &Tab, page: Range<usize>) -> Tab {
        let mode = if tab.file.is_streamed() && self.mode.structured() {
            Mode::Text
        } else {
            self.mode
        };
        let mut view = Tab::opened(tab.file.stage_view(), mode);
        view.crlf = tab.crlf;
        view.page = page;
        view.md.layout = self.markdown;
        view.md.outline = self.outline;
        view.tree = self.tree.clone();
        view.table_layout = self.table_layout;
        view.format_split = self.format_split;
        view.simple = self.simple;
        view.linked_header = self.header;
        view
    }
}

pub struct Projection {
    pub(super) owner: WeakEntity<Editor>,
    pub(super) id: u64,
    pub(super) subscriptions: Vec<Subscription>,
    pub(super) options: Option<preferences::Options>,
    pub field: Entity<Input>,
    pub source: Entity<Input>,
    pub width: f32,
}

pub(super) fn local_command(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::Show(_)
            | Command::Markdown(_)
            | Command::Json(_)
            | Command::JsonType(_)
            | Command::Format(_)
            | Command::Simple
            | Command::TableHeader
            | Command::TableLayout(_)
            | Command::Edit(_)
            | Command::Apply
            | Command::Cancel
            | Command::Display
            | Command::ToggleGuides(_)
            | Command::Files(_)
            | Command::DismissPanel
    )
}

impl Editor {
    pub(super) fn format_view(
        owner: &Entity<Editor>,
        id: u64,
        source: Entity<Input>,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = cx.new(Input::new);
        let filter = cx.new(Input::filter);
        let binding = Projection {
            owner: owner.downgrade(),
            id,
            source: source.clone(),
            field,
            width: 0.,
            subscriptions: vec![],
            options: None,
        };
        let tab = Tab::configured(&source.read(cx).settings().options);
        // Includes folding and Esc from tree-only mode, which are direct
        // view actions rather than document commands.
        cx.observe_self(|s, cx| {
            let v = s.projection.as_ref().unwrap();
            let _ = v.owner.update(cx, |owner, cx| {
                if let Some(g) = owner.views.group_mut(v.id) {
                    g.pending_macro = s.macros.recording || !s.macros.pending.is_empty();
                }
                if let Some(p) = owner.views.peers.iter_mut().find(|p| p.input == v.source) {
                    let format = Format::from(s.tab());
                    if p.format.as_ref() != Some(&format) {
                        p.format = Some(format);
                        owner.schedule(cx);
                    }
                }
            });
        })
        .detach();
        Self::with_input(
            tab,
            source,
            filter,
            owner.read(cx).artwork.clone(),
            Some(binding),
            cx,
        )
    }

    pub(super) fn bind_window_input(&mut self, source: Entity<Input>, cx: &mut Context<Self>) {
        let v = self.projection.as_mut().unwrap();
        let width = v.width;
        if v.subscriptions.is_empty() || v.source != source {
            v.source.update(cx, |i, cx| i.highlights(vec![], cx));
            v.source = source.clone();
            self.input = source.clone();
            self.notice.clear();
            let scroll = cx.subscribe(&source, |s: &mut Self, _, event: &input::Scrolled, cx| {
                s.scroll_markdown(event.0, cx);
            });
            let observe = cx.observe(&source, |s, input, cx| {
                if s.draft.is_none() {
                    let state = input.read(cx).state();
                    let last = s.tab().selection;
                    s.tab_mut().selection = s.tab().absolute(state);
                    if s.tab().selection.head != last.head
                        || s.tab().selection.anchor != last.anchor
                    {
                        s.follow_markdown(state.head);
                        s.follow_json(state);
                    }
                    cx.notify();
                }
            });
            let recorded = cx.subscribe(&source, |s, _, event: &input::Recorded, cx| {
                if s.macros.recording && s.draft.is_none() {
                    match event {
                        input::Recorded::Command(step) => s.capture_step(step.clone(), cx),
                        input::Recorded::Unsupported => s.stop_recording(
                            tr!("入力を相対位置に変換できないため記録を停止しました", "Recording stopped. Could not convert input to a relative position.", "无法将输入转换为相对位置，已停止录制。", "입력을 상대 위치로 변환할 수 없어 기록을 중지했습니다"),
                            cx,
                        ),
                    }
                    cx.notify();
                }
            });
            v.subscriptions = vec![scroll, observe, recorded];
        }
        self.update_format(width, cx);
        self.refresh_tab_search(cx);
    }

    pub(super) fn update_format(&mut self, width: f32, cx: &mut Context<Self>) {
        let v = self.projection.as_mut().unwrap();
        let resized = v.width != width;
        v.width = width;
        let Some(owner) = v.owner.upgrade() else {
            return;
        };
        let owner = owner.read(cx);
        let Some(p) = owner.views.peer(&v.source) else {
            return;
        };
        let Some(index) = tab_index(&owner.tabs, p.revision) else {
            return;
        };
        let tab = &owner.tabs[index];
        let doc = tab.file.document();
        self.tabs[0].loading.saving = tab.loading.saving;
        if !p.current(doc) {
            return;
        }
        let first = !self.doc().same_document(p.revision);
        let page_changed = self.tab().visible() != p.page;
        // The page index also identifies missing columns with the same
        // source offset. Do not rebuild it for unrelated appended bytes.
        let append = !first
            && tab.file.is_streamed()
            && !page_changed
            && doc.same_edits(&self.doc().stream_anchor())
            && self.tab().at_eof() == (doc.complete() && p.page.end == doc.buffer().len());
        if !first && !page_changed && (self.doc().revision() == doc.revision() || append) {
            if self.tab().file.codec() != tab.file.codec()
                || (append
                    && doc.revision() != self.doc().revision()
                    && (self.find.visible || self.doc().complete() != doc.complete()))
            {
                self.tab_mut().file = tab.file.stage_view();
                if self.find.scope.local() {
                    self.refresh_find(cx);
                }
                cx.notify();
            }
            if resized {
                cx.notify();
            }
            return;
        }
        let state = p.absolute(p.input.read(cx));
        if first {
            self.tabs[0] = p
                .format
                .clone()
                .unwrap_or_else(|| Format::from(tab))
                .stage(tab, p.page.clone());
        } else {
            let old = self.doc().stream_anchor();
            self.tab_mut().file = tab.file.stage_view();
            self.tab_mut().page = p.page.clone();
            self.tab_mut().linked_empty = None;
            if !doc.same_edits(&old) {
                self.tab_mut().loading.index.invalidate(0);
            }
        }
        self.tab_mut().selection = state;
        self.tab_mut().loading.saving = tab.loading.saving;
        self.refresh_rows(cx);
        self.refresh_preview(cx);
        self.refresh_json(cx);
        if self.find.scope != find::Scope::Tabs {
            self.refresh_find(cx);
        }
        cx.notify();
    }

    pub fn dispatch_format(&mut self, cmd: Command, w: &mut Window, cx: &mut Context<Self>) {
        if !local_command(&cmd) {
            return;
        }
        self.with_view_edit(cx, |s, cx| {
            s.dispatch_edit(cmd, w, cx);
            true
        });
    }

    pub fn view_enter(
        &mut self,
        ev: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.tab().mode != Mode::Markdown || ev.keystroke.key != "enter" {
            return false;
        }
        self.with_view_edit(cx, |s, cx| s.markdown_enter(ev, w, cx))
    }

    pub(super) fn with_view_edit(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Self, &mut Context<Self>) -> bool,
    ) -> bool {
        let v = self.projection.as_ref().unwrap();
        let id = v.id;
        let source = v.source.clone();
        let Some(owner) = v.owner.upgrade() else {
            return false;
        };
        let editor = owner.read(cx);
        let active = editor.views.group(id).is_some_and(|g| g.input() == &source);
        let Some(index) = tab_index(&editor.tabs, self.doc().revision()) else {
            return false;
        };
        // Stream chunks can arrive between redraws. Only an append, with
        // the same edit chain and page, may advance a pending action.
        let file = &editor.tabs[index].file;
        let doc = file.document();
        if file.is_streamed()
            && self.doc().revision() != doc.revision()
            && doc.same_edits(&self.doc().stream_anchor())
        {
            self.tab_mut().file = file.stage_view();
        }
        let base = self.doc().revision();
        let same = doc.revision() == base
            && editor
                .views
                .peer(&source)
                .is_some_and(|p| p.page == self.tab().visible());
        if !active
            || !same
            || (editor.views.editing != Some(id)
                && (editor.ready_to_close(cx).is_err()
                    || editor.macros.recording
                    || editor.confirm.is_some()))
        {
            self.notice = if !same {
                tr!(
                    "原文の更新後にもう一度操作してください",
                    "Try again after the source updates",
                    "请在源文本更新后重试",
                    "원문 업데이트가 끝나면 다시 시도하세요"
                )
            } else {
                tr!(
                    "他の画面での操作を完了してください",
                    "Finish the action in the other window",
                    "请完成其他窗口中的操作",
                    "다른 창에서 작업을 완료하세요"
                )
            }
            .into();
            cx.notify();
            return false;
        }
        // No yield between checking the version, applying the command and
        // committing. An invalid value leaves the field and original intact.
        let handled = edit(self, cx);
        if !handled {
            return false;
        }
        let modal = self.draft.is_some()
            || self.panel.is_some()
            || self.file_menu.is_some()
            || self.keyboard.page == Some(keyboard::Page::Preferences)
            || self.macros.playing();
        owner.update(cx, |editor, cx| {
            editor.views.editing = modal.then_some(id);
            if self.doc().same_document(base) && self.doc().revision() != base {
                let result = editor.commit_format(index, &source, base, self.tab(), cx);
                self.tab_mut().file = editor.tabs[index].file.stage_view();
                if let Err(e) = result {
                    self.notice = e.to_string();
                    if let Some(p) = editor.views.peers.iter_mut().find(|p| p.input == source) {
                        p.load(&editor.tabs[index], ViewState::default(), cx);
                    }
                    self.refresh_rows(cx);
                    self.refresh_json(cx);
                    self.refresh_preview(cx);
                }
            }
            editor.schedule(cx);
            cx.notify();
        });
        true
    }

    fn commit_format(
        &mut self,
        index: usize,
        source: &Entity<Input>,
        base: Revision,
        view: &Tab,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let peer = self
            .views
            .peers
            .iter_mut()
            .find(|p| &p.input == source)
            .context(tr!(
                "別窓が閉じられました",
                "Separate window closed",
                "独立窗口已关闭",
                "별도 창이 닫혔습니다"
            ))?;
        let tab = &mut self.tabs[index];
        let anchor = tab
            .file
            .is_streamed()
            .then(|| tab.file.document().stream_anchor());
        let old = (anchor.is_none() && index != self.active).then(|| tab.visible_text());
        tab.file
            .document_mut()
            .commit_view(base, view.file.document())?;
        peer.page = view.visible();
        peer.revision = tab.file.document().revision();
        peer.message.clear();
        if anchor.is_some() {
            peer.anchor = Some(tab.file.document().stream_anchor());
        }
        self.reflect_peer_change(index, source, old, anchor, cx);
        Ok(())
    }

    pub(super) fn reflect_peer_change(
        &mut self,
        index: usize,
        source: &Entity<Input>,
        old: Option<String>,
        anchor: Option<nisaba::document::StreamAnchor>,
        cx: &mut Context<Self>,
    ) {
        let tab = &mut self.tabs[index];
        tab.linked_empty = None;
        if let Some(anchor) = anchor {
            tab.loading.index.invalidate(0);
            if index == self.active {
                tab.selection = tab.absolute(self.input.read(cx).state());
            }
            stream::map_page(
                tab.file.document(),
                &anchor,
                &mut tab.page,
                &mut tab.selection,
            );
        } else {
            let text = source.read(cx).text();
            tab.selection = match old {
                None => self.input.read(cx).mirror_state(text),
                Some(old) => input::mirror_selection(&old, text, tab.selection),
            };
        }
        self.notice.clear();
        self.updated_from_peer(index, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{Detached, Format, Mode, Saved, Tab, md, tree};
    use serde_json::json;

    #[test]
    fn detached_table_layout_is_distinct_from_the_original() {
        use crate::TableLayout;
        let mut tab = Tab::blank();
        tab.mode = Mode::Tsv;
        let revision = tab.file.document().revision();
        let mut local = Format::from(&tab);
        local.table_layout = TableLayout::Table;
        local.format_split = serde_json::from_str("62").unwrap();
        tab.table_layout = TableLayout::Source;
        let mut record = json!(local);
        for expected in [TableLayout::Table, TableLayout::Split] {
            let format: Format = serde_json::from_value(record.clone()).unwrap();
            let staged = format.stage(&tab, 0..0);
            assert_eq!(staged.table_layout, expected);
            let split = if expected == TableLayout::Table {
                local.format_split
            } else {
                Default::default()
            };
            assert_eq!(staged.format_split, split);
            assert_eq!(tab.format_split, Default::default());
            record.as_object_mut().unwrap().remove("format_split");
            assert_eq!(staged.mode, Mode::Tsv);
            assert_eq!(staged.file.document().revision(), revision);
            assert_eq!(tab.table_layout, TableLayout::Source);
            record.as_object_mut().unwrap().remove("table_layout");
        }
    }

    #[test]
    fn local_modes_and_folds_survive_reopen_independently() {
        let mut t = Tab::blank();
        t.mode = Mode::Jsonc;
        t.tree.layout = tree::Layout::Tree;
        t.tree.folded.insert(3);
        let mut slot = Detached {
            format: Some(Format::from(&t)),
            ..Default::default()
        };
        t.mode = Mode::Markdown;
        t.md.layout = md::Layout::Inline;
        let raw = Saved {
            window: Some(slot.clone()),
            others: vec![Detached {
                format: Some(Format::from(&t)),
                ..Default::default()
            }],
            ..Default::default()
        }
        .encode();
        let saved = Saved::decode(raw.clone(), false);
        let v = saved.window.unwrap().format.unwrap().stage(&t, 0..0);
        assert_eq!(v.mode, Mode::Jsonc);
        assert!(v.tree.folded.contains(&3));
        assert_eq!(
            saved.others[0].format.as_ref().unwrap().markdown,
            md::Layout::Inline
        );
        assert!(
            Saved::decode(raw, true)
                .window
                .unwrap()
                .format
                .unwrap()
                .tree
                .folded
                .is_empty()
        );
        slot.format = None;
        let mut record = json!({"window":slot,"hidden":true});
        record["window"]["format"] = json!({"mode":"unknown"});
        let saved = Saved::decode(Some(record), false);
        assert!(saved.hidden && saved.window.unwrap().format.is_none());
    }
}
