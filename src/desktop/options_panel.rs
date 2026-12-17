//! Preferences share the keyboard modal's text fields and IME guards.
use super::*;
use keyboard::{Action as K, Page};
use preferences::{FIELDS, Options, State};
use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Open,
    Close,
    Back,
    Group(usize),
    Pick(usize),
    Choose(usize),
    Reset(usize),
    ResetAll,
    Transfer(bool),
    IncludeKeys,
    Browse,
    Accept,
    Reload,
    Center,
    SeerePath(bool),
    ClearHistory,
    Macro,
    Keys,
}
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    #[default]
    List,
    Pick(usize),
    Transfer(bool),
    Confirm,
}
pub struct Plan {
    pub title: &'static str,
    pub note: String,
    pub changes: Vec<(String, String, String)>,
    pub next: State,
    pub keys: Option<keymap::Map>,
    pub reset: bool,
    pub center: bool,
}
#[derive(Default)]
pub struct Panel {
    pub screen: Screen,
    pub group: usize,
    pub fonts: Vec<String>,
    pub selected: usize,
    pub scroll: UniformListScrollHandle,
    pub plan: Option<Plan>,
    pub include_keys: bool,
    pub reset_position: bool,
}
impl Panel {
    pub fn fields(&self, query: &str) -> Vec<usize> {
        let q = query.trim().to_lowercase();
        let mut rows: Vec<_> = FIELDS
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                if q.is_empty() {
                    f.group == preferences::GROUPS[self.group]
                } else {
                    f.matches(&q)
                }
            })
            .map(|(n, _)| n)
            .collect();
        if !q.is_empty() {
            rows.sort_by_key(|&i| FIELDS[i].id != q && FIELDS[i].title.to_lowercase() != q);
        }
        rows
    }
    pub fn select(&mut self, n: usize) {
        self.selected = n;
        self.scroll.scroll_to_item(n, ScrollStrategy::Nearest);
    }
}

impl Editor {
    pub fn preference_state(&self, cx: &App) -> State {
        State::current(self.input.read(cx).settings())
    }
    pub fn reflect_settings(&mut self, previous: Option<&Options>, cx: &mut Context<Self>) {
        let o = self.input.read(cx).settings().options.clone();
        if previous.is_none_or(|p| {
            p.font != o.font || p.font_size != o.font_size || p.tab_width != o.tab_width
        }) {
            let family = (!o.font.is_empty()
                && cx.text_system().all_font_names().contains(&o.font))
            .then(|| o.font.clone());
            self.input.update(cx, |w, cx| {
                w.configure_text(family, o.font_size, o.tab_width, cx)
            });
        }
        self.find.remember_history = o.history;
        if !o.history {
            self.find.history.clear();
            self.find.history_visible = false;
        }
        let old = self.find.options.clone();
        if previous.is_none_or(|p| p.case != o.case) {
            self.find.options.case = o.case;
        }
        if previous.is_none_or(|p| p.word != o.word) {
            self.find.options.word = o.word;
        }
        if previous.is_none_or(|p| p.recursive != o.recursive) {
            self.find.recursive = o.recursive;
        }
        if old != self.find.options || previous.is_some_and(|p| p.recursive != o.recursive) {
            self.find.invalidate();
            self.refresh_find(cx);
        }
        if previous.is_some_and(|p| p.preview_ms != o.preview_ms) {
            self.refresh_preview(cx);
        }
        cx.notify();
    }
    pub fn preference_focus(&self, win: &mut Window, cx: &mut Context<Self>) {
        match self.preferences.screen {
            Screen::List => self.keyboard.query.update(cx, |w, cx| w.focus(win, cx)),
            Screen::Transfer(_) => self.keyboard.value.update(cx, |w, cx| w.focus(win, cx)),
            _ => self.file_focus.focus(win, cx),
        }
    }
    fn show_preferences(&mut self, screen: Screen, win: &mut Window, cx: &mut Context<Self>) {
        self.keyboard.page = Some(Page::Preferences);
        self.preferences.screen = screen;
        self.preferences.scroll = Default::default();
        self.preferences.select(0);
        self.preference_focus(win, cx);
    }
    fn set_seere_path(&mut self, path: Option<&Path>, cx: &mut Context<Self>) -> Result<()> {
        let mut next = self.preference_state(cx);
        next.options.seere_path = if let Some(path) = path {
            bridge::validate_executable(bridge::App::Nisaba, path)?;
            Some(path.to_str().context("パスを保存できません")?.to_owned())
        } else {
            None
        };
        self.apply_preferences(next, None, false, cx)
    }
    // Only the primary settings store owns the persisted revision. A peer's
    // input has a display copy, without the original bytes or storage path.
    fn reflect_shared_preferences(
        &mut self,
        previous: &Options,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.update_owner(cx, |owner, _, cx| {
            owner.reflect_settings(Some(previous), cx);
            owner.sync_views(cx);
            Ok(())
        })
    }
    fn apply_preferences(
        &mut self,
        next: State,
        keys: Option<&keymap::Map>,
        reset: bool,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        next.validate()?;
        let previous = self.preference_state(cx);
        let input = self.document_owner(cx)?.input.clone();
        let k = &mut self.keyboard;
        let keys = keys.filter(|m| **m != k.map);
        let bytes = keys.map(|map| k.differences(map)).transpose()?;
        let _lock = keys.map(|_| self.macros.store.lock_current()).transpose()?;
        let warning = input.update(cx, |w, cx| {
            let result = w.settings_mut().apply(
                next.display,
                next.options,
                bytes.as_deref().map(|b| (&mut k.store, b)),
                reset,
            );
            cx.notify();
            result
        })?;
        if let Some(map) = keys {
            k.map = map.clone();
            k.generation = std::sync::Arc::new(());
        }
        k.message = warning.unwrap_or_else(|| "設定を保存しました".into());
        self.reflect_shared_preferences(&previous.options, cx)
    }
    fn plan(
        &mut self,
        next: State,
        keys: Option<keymap::Map>,
        note: String,
        reset: bool,
        cx: &App,
    ) -> Plan {
        let current = self.preference_state(cx);
        let mut changes = current.changes(&next);
        if reset && current.options.seere_path.is_some() {
            changes.push(("seere の場所".into(), "手動指定".into(), "自動検出".into()));
        }
        if let Some(map) = &keys {
            for item in &self.keyboard.items {
                let old = &self.keyboard.map[&item.id];
                let new = &map[&item.id];
                if old != new {
                    let label = |keys: &[String]| {
                        if keys.is_empty() {
                            "未割当".into()
                        } else {
                            commands::label(keys)
                        }
                    };
                    changes.push((item.name.clone(), label(old), label(new)));
                }
            }
        }
        Plan {
            title: if reset {
                "設定を初期化"
            } else {
                "インポートの確認"
            },
            note,
            changes,
            next,
            keys,
            reset,
            center: false,
        }
    }
    fn transfer_preferences(&mut self, import: bool, cx: &Context<Self>) -> Result<()> {
        let path = Path::new(self.keyboard.value.read(cx).text());
        ensure!(path.is_absolute(), "ファイルの絶対パスを指定してください");
        session::check_destination(path)?;
        let state = self.preference_state(cx);
        if import {
            let p = preferences::preview(
                &key_store::import(path)?,
                &state,
                &self.preferences.fonts,
                &self.keyboard.map,
                keyboard::valid,
            )?;
            let mut note = format!(
                "除外　不明な設定 {}　未導入フォント {}",
                p.unknown,
                usize::from(p.missing_font)
            );
            if let Some(keys) = &p.keys {
                note.push_str(&format!(
                    "　不明な機能 {}　未導入マクロ {}　非対応キー {}　競合 {}",
                    keys.unknown, keys.missing_macros, keys.unsupported, keys.conflicts
                ));
            }
            self.preferences.plan = Some(self.plan(p.next, p.keys.map(|p| p.map), note, false, cx));
        } else {
            let keys = self.preferences.include_keys.then_some(&self.keyboard.map);
            ensure!(
                keys.is_none() || self.keyboard.warning.is_empty(),
                "キー設定の読込状態を確認してください"
            );
            key_store::export(path, &preferences::export(&state, keys)?)?;
            self.keyboard.message = "設定を書き出しました".into();
        }
        Ok(())
    }

    pub fn preference_action(
        &mut self,
        a: Action,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use self::Action::*;
        match a {
            Open | Group(_) => {
                if a == Open {
                    self.preferences.group = 0;
                    let mut fonts = cx.text_system().all_font_names();
                    fonts.retain(|s| !s.is_empty() && preferences::font_name(s));
                    fonts.sort_by_key(|s| s.to_lowercase());
                    fonts.dedup();
                    self.preferences.fonts = fonts;
                }
                if let Group(g) = a {
                    self.preferences.group = g;
                }
                self.keyboard
                    .query
                    .update(cx, |q, cx| q.set(String::new(), ViewState::default(), cx));
                self.show_preferences(Screen::List, win, cx);
            }
            Back | Close => {
                self.preferences.plan = None;
                if a == Close || self.preferences.screen == Screen::List {
                    self.keyboard.page = None;
                    self.keyboard_focus(win, cx);
                } else {
                    self.show_preferences(Screen::List, win, cx);
                }
            }
            Pick(i) => {
                let f = FIELDS[i];
                let state = self.preference_state(cx);
                let current = state.value(f);
                let choices = f.choices(&self.preferences.fonts);
                if current.is_boolean() {
                    let mut next = state;
                    next.set(f, Value::Bool(current == false), &self.preferences.fonts)?;
                    self.apply_preferences(next, None, false, cx)?;
                } else {
                    self.show_preferences(Screen::Pick(i), win, cx);
                    self.preferences.select(
                        choices
                            .iter()
                            .position(|(v, _)| v == &current)
                            .unwrap_or_default(),
                    );
                }
            }
            Reset(i) => {
                let mut next = self.preference_state(cx);
                next.set(
                    FIELDS[i],
                    State::default().value(FIELDS[i]),
                    &self.preferences.fonts,
                )?;
                self.apply_preferences(next, None, false, cx)?;
            }
            Choose(n) => {
                let Screen::Pick(i) = self.preferences.screen else {
                    return Ok(());
                };
                let mut next = self.preference_state(cx);
                let f = FIELDS[i];
                let value = f
                    .choices(&self.preferences.fonts)
                    .get(n)
                    .context("値を選択してください")?
                    .0
                    .clone();
                next.set(f, value, &self.preferences.fonts)?;
                self.apply_preferences(next, None, false, cx)?;
                self.show_preferences(Screen::List, win, cx);
                let indices = self.preferences.fields(self.keyboard.query.read(cx).text());
                self.preferences
                    .select(indices.iter().position(|&id| id == i).unwrap_or_default());
            }
            ResetAll | Center => {
                self.preferences.include_keys = false;
                let mut p = self.plan(
                    State::default(),
                    None,
                    "キー割当・マクロ・文書・復元記録・ウィンドウ座標は保持します".into(),
                    true,
                    cx,
                );
                if a == Center {
                    p.center = true;
                    p.title = "ウィンドウ位置をリセット";
                    p.note =
                        "各窓を今の画面の中央に戻し、次回も標準サイズで開きます。編集中の文書は残ります。".into();
                    p.changes.clear();
                }
                self.preferences.plan = Some(p);
                self.show_preferences(Screen::Confirm, win, cx);
            }
            IncludeKeys => {
                self.preferences.include_keys = !self.preferences.include_keys;
                if self.preferences.screen == Screen::Confirm {
                    let keys = self
                        .preferences
                        .include_keys
                        .then(|| self.keyboard.defaults.clone());
                    let note = if keys.is_some() {
                        "キー割当も初期化します。マクロ・文書・復元記録は保持します"
                    } else {
                        "キー割当・マクロ・文書・復元記録は保持します"
                    };
                    self.preferences.plan =
                        Some(self.plan(State::default(), keys, note.into(), true, cx));
                }
            }
            Transfer(import) => {
                self.preferences.include_keys = false;
                self.keyboard
                    .value
                    .update(cx, |q, cx| q.set(String::new(), ViewState::default(), cx));
                self.show_preferences(Screen::Transfer(import), win, cx);
            }
            Browse => {
                if let Screen::Transfer(import) = self.preferences.screen {
                    self.keyboard.browse(import, cx)
                }
            }
            Accept => match self.preferences.screen {
                Screen::List => {
                    let rows = self.preferences.fields(self.keyboard.query.read(cx).text());
                    let i = *rows
                        .get(self.preferences.selected)
                        .context("該当する設定がありません")?;
                    self.preference_action(Pick(i), win, cx)?;
                }
                Screen::Pick(_) => {
                    self.preference_action(Choose(self.preferences.selected), win, cx)?
                }
                Screen::Transfer(import) => {
                    self.transfer_preferences(import, cx)?;
                    self.show_preferences(
                        if import {
                            Screen::Confirm
                        } else {
                            Screen::List
                        },
                        win,
                        cx,
                    );
                }
                Screen::Confirm => {
                    let p = self
                        .preferences
                        .plan
                        .take()
                        .context("確認内容がありません")?;
                    if p.center {
                        if let Err(e) = placement::reset() {
                            self.preferences.plan = Some(p);
                            return Err(e);
                        }
                        self.update_owner(cx, |owner, _, _| {
                            owner.preferences.reset_position = true;
                            Ok(())
                        })?;
                        placement::center(cx);
                        self.keyboard.message = "ウィンドウの位置をリセットしました".into();
                    } else if (p.reset || !p.changes.is_empty())
                        && let Err(e) =
                            self.apply_preferences(p.next.clone(), p.keys.as_ref(), p.reset, cx)
                    {
                        self.preferences.plan = Some(p);
                        return Err(e);
                    }
                    self.show_preferences(Screen::List, win, cx);
                }
            },
            Reload => {
                let previous = self.preference_state(cx);
                let mut loaded = settings::Settings::default();
                loaded.load(placement::directory())?;
                let input = self.document_owner(cx)?.input.clone();
                input.update(cx, |w, cx| {
                    *w.settings_mut() = loaded;
                    cx.notify();
                });
                self.reflect_shared_preferences(&previous.options, cx)?;
                self.keyboard_action(K::Reload, win, cx)?;
                self.show_preferences(Screen::List, win, cx);
                self.keyboard.message = "設定とキー割当を再読込しました".into();
            }
            SeerePath(auto) => {
                if auto {
                    self.set_seere_path(None, cx)?;
                } else {
                    let dialog = cx.prompt_for_paths(PathPromptOptions {
                        files: true,
                        directories: false,
                        multiple: false,
                        prompt: Some("seere を選択".into()),
                    });
                    cx.spawn(async move |this, cx| {
                        let result = dialog.await;
                        let _ = this.update(cx, |s, cx| {
                            if s.keyboard.page != Some(Page::Preferences)
                                || s.preferences.screen != Screen::List
                            {
                                return;
                            }
                            match result {
                                Ok(Ok(Some(paths))) if paths.len() == 1 => {
                                    if let Err(error) = s.set_seere_path(Some(&paths[0]), cx) {
                                        s.keyboard.message = error.to_string();
                                    }
                                }
                                Ok(Ok(None)) => (),
                                _ => s.keyboard.message = "seere を選択できませんでした".into(),
                            }
                            cx.notify()
                        });
                    })
                    .detach();
                }
            }
            ClearHistory => {
                self.find.history.clear();
                self.find.history_visible = false;
                self.keyboard.message = "検索・置換の履歴を消去しました".into();
            }
            Keys | Macro => {
                self.keyboard.page = None;
                self.keyboard_focus(win, cx);
                if a == Keys {
                    self.keyboard_action(K::Settings, win, cx)?;
                } else if !self.macros.visible {
                    self.dispatch(Command::Macro(automation::Action::Toggle), win, cx);
                }
            }
        }
        if self.keyboard.page == Some(Page::Preferences) {
            self.preference_focus(win, cx);
        }
        Ok(())
    }
    pub fn preference_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let s = &mut self.preferences;
        let action = match e.keystroke.key.as_str() {
            "escape" => Some(Action::Back),
            "enter" => Some(Action::Accept),
            key @ ("up" | "down") => {
                let n = match s.screen {
                    Screen::List => s.fields(self.keyboard.query.read(cx).text()).len(),
                    Screen::Pick(i) => FIELDS[i].choices(&s.fonts).len(),
                    _ => return,
                };
                if n != 0 {
                    s.select((s.selected + if key == "down" { 1 } else { n - 1 }) % n);
                }
                None
            }
            _ => return,
        };
        w.prevent_default();
        cx.stop_propagation();
        if let Some(action) = action
            && !e.is_held
        {
            self.dispatch(Command::Keyboard(K::Preferences(action)), w, cx);
        }
        cx.notify();
    }
}
