//! Macro controls for the current editor. Playback never dispatches UI or file commands.
use super::*;
use nisaba::macros::{self, Cursor, Playback, Repeat, Step};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Toggle,
    Record,
    Save,
    Remove,
    List,
    Select(usize),
    Keys,
    Bind(Option<u8>),
    Play(bool),
    Shortcut(usize),
    Stop,
    Focus(bool),
}

pub struct Controls {
    pub visible: bool,
    pub recording: bool,
    pub pending: Vec<Step>,
    pub name: Entity<Input>,
    pub count: Entity<Input>,
    pub store: macro_store::Store,
    pub selected: Option<usize>,
    pub list: bool,
    pub keys: bool,
    pub confirming: bool,
    pub status: String,
    bytes: usize,
    assigned: Option<u8>,
    stop: Option<Arc<AtomicBool>>,
    switch_after: Option<usize>,
}

impl Controls {
    pub fn new(primary: bool, cx: &mut Context<Editor>) -> Self {
        let store = if primary {
            macro_store::Store::load(placement::directory())
        } else {
            Default::default()
        };
        let count = cx.new(Input::filter);
        count.update(cx, |w, cx| w.set("1".into(), ViewState::select(0, 1), cx));
        Self {
            visible: false,
            recording: false,
            pending: vec![],
            name: cx.new(Input::filter),
            count,
            selected: (!store.entries().is_empty()).then_some(0),
            store,
            list: false,
            keys: false,
            confirming: false,
            status: String::new(),
            bytes: 0,
            assigned: None,
            stop: None,
            switch_after: None,
        }
    }
    pub fn playing(&self) -> bool {
        self.stop.is_some()
    }
    pub fn composing(&self, cx: &App) -> bool {
        self.visible && (self.name.read(cx).composing() || self.count.read(cx).composing())
    }
    pub fn entry(&self) -> Option<&macro_store::Entry> {
        self.selected.and_then(|n| self.store.entries().get(n))
    }
    pub fn key(&self) -> Option<u8> {
        if self.pending.is_empty() {
            self.entry().and_then(|v| v.key)
        } else {
            self.assigned
        }
    }
    fn reset(&mut self) {
        self.pending.clear();
        self.bytes = 0;
        self.assigned = None;
    }
    fn push(&mut self, command: Step) -> Result<()> {
        let bytes = self.bytes + command.text_bytes();
        ensure!(
            bytes <= macros::MAX_TEXT,
            "文字列の上限（1 MiB）に達しました"
        );
        if let Step::Text(value) = &command
            && let Some(Step::Text(last)) = self.pending.last_mut()
        {
            last.push_str(value);
        } else {
            ensure!(
                self.pending.len() < macros::MAX_STEPS,
                "操作数の上限に達しました"
            );
            self.pending.push(command);
        }
        self.bytes = bytes;
        Ok(())
    }
    pub fn cancel(&mut self, switch: Option<usize>) {
        if let Some(stop) = &self.stop {
            stop.store(true, Ordering::Relaxed);
            self.switch_after = switch;
            self.status = "再生を停止しています…".into();
        }
    }
}
impl Drop for Controls {
    fn drop(&mut self) {
        self.cancel(None);
    }
}

impl Editor {
    pub fn capture_step(&mut self, step: Step, cx: &mut Context<Self>) {
        if self.macros.recording
            && let Err(e) = self.macros.push(step)
        {
            self.stop_recording(&format!("記録を停止しました　{e}"), cx);
        }
    }

    pub fn stop_recording(&mut self, reason: &str, cx: &mut Context<Self>) {
        self.macros.recording = false;
        self.macros.status = reason.into();
        self.input.update(cx, |w, _| w.set_recording(false));
        cx.notify();
    }

    fn focus_macro_field(&self, name: bool, win: &mut Window, cx: &mut Context<Self>) {
        let field = if name {
            &self.macros.name
        } else {
            &self.macros.count
        };
        field.update(cx, |w, cx| {
            w.select_match(0..w.text().len(), cx);
            w.focus(win, cx);
        });
    }

    pub fn macro_action(
        &mut self,
        action: Action,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use self::Action::*;
        self.ready_to_close(cx)?;
        ensure!(
            !(self.preview_only() || self.tree_only() || self.table_only())
                || !matches!(action, Record | Play(_) | Shortcut(_)),
            "原文を表示してからマクロを操作してください"
        );
        ensure!(self.confirm.is_none(), "先に確認を完了してください");
        let m = &mut self.macros;
        ensure!(
            !m.recording || matches!(action, Record | Stop | Toggle),
            "マクロを記録中です"
        );
        let confirm = action == Remove && m.confirming;
        m.confirming = false;
        m.status.clear();
        self.notice.clear();
        let visible = m.visible;
        m.visible = true;
        if action != List {
            m.list = false;
        }
        if action != Keys {
            m.keys = false;
        }
        match action {
            Toggle => {
                ensure!(!m.recording, "記録を停止してから閉じてください");
                m.visible = !visible;
            }
            Record | Stop if m.recording => {
                let empty = m.pending.is_empty();
                self.hide_find(cx);
                self.stop_recording(
                    if empty {
                        "記録した操作はありません"
                    } else {
                        "記録を停止しました"
                    },
                    cx,
                );
                if !empty {
                    self.focus_macro_field(true, win, cx);
                    return Ok(());
                }
            }
            Stop => return Ok(()),
            Record => {
                ensure!(m.pending.is_empty(), "前の記録を保存または破棄してください");
                ensure!(
                    self.input.read(cx).plain_selection(),
                    "複数選択を解除してください"
                );
                ensure!(
                    self.tabs[self.active].file.document().complete()
                        && !self.tabs[self.active].file.is_streamed(),
                    "通常の読み込み済み文書で記録してください"
                );
                m.reset();
                m.name
                    .update(cx, |w, cx| w.set(String::new(), ViewState::default(), cx));
                m.recording = true;
                self.hide_find(cx);
                self.input.update(cx, |w, _| w.set_recording(true));
            }
            Focus(name) => {
                self.focus_macro_field(name, win, cx);
                return Ok(());
            }
            Save => {
                ensure!(!m.pending.is_empty(), "保存する記録がありません");
                let name = m.name.read(cx).text();
                let _lock = self.keyboard.prepare_recording(m, name)?;
                // Only a slot already freed by a keyboard override may be reused.
                let released = m
                    .assigned
                    .and_then(|n| m.store.entries().iter().position(|e| e.key == Some(n)));
                m.store
                    .save_recording(name, &m.pending, m.assigned, released)?;
                m.selected = m.store.entries().len().checked_sub(1);
                m.reset();
                m.status = "この端末に保存しました".into();
            }
            Remove => {
                if !confirm {
                    m.confirming = true;
                    m.status = "もう一度押して確定してください".into();
                } else if m.pending.is_empty() {
                    let i = m.selected.context("マクロを選んでください")?;
                    m.selected = None;
                    m.store.delete(i)?;
                    m.status = "マクロを削除しました".into();
                } else {
                    m.reset();
                    m.status = "未保存の記録を破棄しました".into();
                }
            }
            List => {
                ensure!(m.pending.is_empty(), "記録を保存または破棄してください");
                m.list = !m.list;
            }
            Select(i) => {
                ensure!(
                    m.pending.is_empty() && i < m.store.entries().len(),
                    "マクロを選び直してください"
                );
                m.selected = Some(i);
            }
            Keys => m.keys = !m.keys,
            Bind(key) => {
                self.keyboard.check_slot(key)?;
                ensure!(!m.pending.is_empty(), "記録を選んでください");
                m.assigned = key;
            }
            Play(_) | Shortcut(_) => {
                let repeat = match action {
                    Shortcut(i) => {
                        ensure!(m.pending.is_empty(), "記録を保存または破棄してください");
                        m.selected = Some(i);
                        Repeat::Count(1)
                    }
                    Play(true) => Repeat::End,
                    _ => {
                        let n = m
                            .count
                            .read(cx)
                            .text()
                            .trim()
                            .parse::<usize>()
                            .ok()
                            .filter(|n| *n > 0)
                            .context("再生回数は正の整数で指定してください")?;
                        Repeat::Count(n)
                    }
                };
                let steps = if m.pending.is_empty() {
                    m.entry()
                        .context("再生するマクロを選んでください")?
                        .steps
                        .clone()
                } else {
                    m.pending.clone()
                };
                self.play_macro(steps, repeat, cx)?;
            }
        }
        self.input.update(cx, |w, cx| w.focus(win, cx));
        Ok(())
    }

    fn play_macro(
        &mut self,
        steps: Vec<Step>,
        repeat: Repeat,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            !self.tab().loading.saving && self.doc().complete(),
            "読み込み・保存の完了後に再生してください"
        );
        ensure!(
            self.input.read(cx).plain_selection(),
            "複数選択を解除してください"
        );
        self.hide_find(cx);
        self.remember_selection(cx);
        let state = self.tab().selection;
        let mut playback = Playback::new(
            self.doc(),
            Cursor {
                anchor: state.anchor,
                head: state.head,
            },
        )
        .with_tabs(nisaba::macros::Tabs::new(
            self.input.read(cx).settings().options.tab_width,
        ));
        let delimiter = match self.tab().mode {
            Mode::Csv | Mode::Tsv if !self.tab().simple => Some(self.tab().mode.delimiter()),
            _ => None,
        };
        let stop = Arc::new(AtomicBool::new(false));
        self.macros.stop = Some(stop.clone());
        self.macros.status = "再生中　Esc で停止".into();
        self.input.update(cx, |w, _| w.blocked = true);
        let origin = self.active;
        cx.spawn(async move |this, cx| {
            let (playback, report) = cx
                .background_spawn(async move {
                    let report = playback.run(&steps, repeat, delimiter, &stop);
                    (playback, report)
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.macros.stop = None;
                s.input.update(cx, |w, _| w.blocked = false);
                if s.projection.is_some() {
                    let switch = s.macros.switch_after.take();
                    s.finish_window_playback(playback, report, switch, cx);
                    return;
                }
                let tab = &mut s.tabs[origin];
                match playback.commit(tab.file.document_mut()) {
                    Ok(cursor) => {
                        tab.selection = ViewState::select(cursor.anchor, cursor.head);
                        if tab.file.is_streamed() {
                            tab.page = 0..0;
                            tab.loading.index.invalidate(0);
                        }
                        let line = tab
                            .file
                            .document()
                            .buffer()
                            .slice(0..cursor.head)
                            .map_or(1, |b| b.line_breaks() + 1);
                        s.macros.status = format!(
                            "{}　再生 {} 回　{} 行目（UTF-8 {} B）",
                            report.reason, report.completed, line, cursor.head
                        );
                    }
                    Err(e) => s.macros.status = e.to_string(),
                }
                if let Some(n) = s.macros.switch_after.take()
                    && n < s.tabs.len()
                {
                    s.active = n;
                }
                s.sync(cx);
                s.schedule(cx);
                s.restore_focus = true;
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }

    pub fn macro_keys(
        &mut self,
        event: &KeyDownEvent,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use self::Action::*;
        let key = event.keystroke.key.as_str();
        let m = &self.macros;
        if m.composing(cx) || self.input.read(cx).composing() || self.find.composing(cx) {
            return true;
        }
        let name = m.visible && m.name.read(cx).focused(win);
        let count = m.visible && m.count.read(cx).focused(win);
        let action = match key {
            "escape" if m.playing() => Stop,
            _ if m.playing() => return false,
            "enter" if name => Save,
            "enter" if count => Play(false),
            "tab" if (name || count) && !m.pending.is_empty() => Focus(!name),
            "escape" if (name || count) || (m.visible && !m.recording && !self.find.visible) => {
                Toggle
            }
            _ => return false,
        };
        cx.stop_propagation();
        win.prevent_default();
        self.dispatch(Command::Macro(action), win, cx);
        true
    }
}
