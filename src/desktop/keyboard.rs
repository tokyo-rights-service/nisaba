//! Application shortcuts and modal keyboard controls. Text input and IME
//! composition have priority. A pending change is never used for dispatch.
use super::*;
use commands::{Item, label};
use keymap::Map;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Preferences(options_panel::Action),
    Palette,
    Settings,
    MacroKeys,
    Line,
    Close,
    Back,
    Choose(usize),
    Accept,
    Unbind,
    Reset,
    ResetAll,
    Transfer(bool),
    Browse,
    Reload,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Preferences,
    Palette,
    Settings,
    Capture,
    Confirm,
    Transfer(bool),
    Line,
}

// Another window can change the language while a confirmation is open.
// Keep IDs and counts here, then look up the labels when rendering.
enum Confirmation {
    Assign {
        id: String,
        conflicts: Vec<String>,
    },
    Import {
        unknown: usize,
        missing_macros: usize,
        unsupported: usize,
        conflicts: usize,
    },
    Reset,
}

pub struct Pending {
    confirmation: Confirmation,
    pub changes: Vec<usize>,
    pub map: Map,
}

impl Pending {
    pub fn labels(&self, keyboard: &Keyboard) -> (&'static str, String, &'static str) {
        match &self.confirmation {
            Confirmation::Assign { id, conflicts } => {
                if conflicts.is_empty() {
                    (
                        tr!(
                            "キー割当の変更",
                            "Change shortcut",
                            "更改快捷键",
                            "단축키 변경"
                        ),
                        trf!(
                            "「{}」の割当を変更します",
                            "Change the shortcut for “{}”",
                            "更改“{}”的快捷键",
                            "‘{}’의 단축키 변경",
                            keyboard.name(id)
                        ),
                        tr!("変更する", "Apply", "应用", "적용"),
                    )
                } else {
                    (
                        tr!(
                            "キーが重複しています",
                            "Shortcut conflict",
                            "快捷键冲突",
                            "단축키 충돌"
                        ),
                        trf!(
                            "「{}」から「{}」にキーを移します",
                            "Move shortcuts from “{}” to “{}”",
                            "将快捷键从“{}”移至“{}”",
                            "‘{}’의 단축키를 ‘{}’에 지정",
                            conflicts
                                .iter()
                                .map(|key| keyboard.name(key))
                                .collect::<Vec<_>>()
                                .join(tr!("」「", "”, “", "”、“", "’, ‘")),
                            keyboard.name(id)
                        ),
                        tr!("再割当", "Reassign", "重新分配", "다시 지정"),
                    )
                }
            }
            Confirmation::Import {
                unknown,
                missing_macros,
                unsupported,
                conflicts,
            } => (
                tr!(
                    "インポートの確認",
                    "Confirm import",
                    "确认导入",
                    "가져오기 확인"
                ),
                trf!(
                    "除外項目　不明 {}　未導入マクロ {}　非対応キー {}　競合 {}",
                    "Skipped  Unknown {}  Missing macros {}  Unsupported keys {}  Conflicts {}",
                    "已排除　未知 {}　缺少宏 {}　不支持的按键 {}　冲突 {}",
                    "제외  알 수 없음 {}  없는 매크로 {}  미지원 키 {}  충돌 {}",
                    unknown,
                    missing_macros,
                    unsupported,
                    conflicts
                ),
                tr!(
                    "有効な変更を適用",
                    "Apply valid changes",
                    "应用有效更改",
                    "유효한 변경 사항 적용"
                ),
            ),
            Confirmation::Reset => (
                tr!(
                    "キー割当をすべて初期化",
                    "Reset all shortcuts",
                    "重置所有快捷键",
                    "모든 단축키 초기화"
                ),
                tr!(
                    "マクロ本体や表示設定はそのまま残ります",
                    "Macros and display settings stay unchanged",
                    "宏和显示设置将保持不变",
                    "매크로와 표시 설정은 유지됩니다"
                )
                .into(),
                tr!("初期化する", "Reset", "重置", "초기화"),
            ),
        }
    }
}

pub struct Keyboard {
    language: nisaba::i18n::Language,
    pub generation: Arc<()>,
    pub store: key_store::Store,
    pub defaults: Map,
    pub map: Map,
    pub warning: String,
    pub items: Vec<Item>,
    pub page: Option<Page>,
    pub from_side: bool,
    pub from_grid: bool,
    pub from_tree: bool,
    pub query: Entity<Input>,
    pub value: Entity<Input>,
    pub rows: Vec<usize>,
    pub selected: usize,
    pub scroll: UniformListScrollHandle,
    pub pending: Option<Pending>,
    pub message: String,
    prompt: Option<Task<()>>,
}

pub fn valid(key: &str) -> bool {
    let (ctrl, s) = key
        .strip_prefix("Ctrl+")
        .map_or((false, key), |s| (true, s));
    let (alt, s) = s.strip_prefix("Alt+").map_or((false, s), |s| (true, s));
    let s = s.strip_prefix("Shift+").unwrap_or(s);
    if let Some(n) = s.strip_prefix('F')
        && matches!(
            n,
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "10" | "11" | "12"
        )
    {
        return !(alt && n == "4" || cfg!(target_os = "windows") && n == "12");
    }
    if !ctrl || (cfg!(target_os = "macos") && matches!(key, "Ctrl+Q" | "Ctrl+H" | "Ctrl+M")) {
        return false;
    }
    if alt
        && !cfg!(target_os = "macos")
        && !matches!(s, "Up" | "Down" | "Left" | "Right" | "Home" | "End")
    {
        return false; // Preserve AltGr text.
    }
    matches!(
        s,
        "," | "Tab" | "Up" | "Down" | "Left" | "Right" | "Home" | "End"
    ) || (s.len() == 1
        && (s.as_bytes()[0].is_ascii_uppercase() || s.as_bytes()[0].is_ascii_digit()))
}

pub(super) fn shortcut(event: &KeyDownEvent) -> Option<String> {
    let k = &event.keystroke;
    let m = k.modifiers;
    if event.prefer_character_input
        || k.is_ime_in_progress()
        || (if cfg!(target_os = "macos") {
            m.control
        } else {
            m.platform
        })
    {
        return None;
    }
    let mut key = String::new();
    if m.control || m.platform {
        key.push_str("Ctrl+");
    }
    if m.alt {
        key.push_str("Alt+");
    }
    if m.shift {
        key.push_str("Shift+");
    }
    let mut chars = k.key.chars();
    key.push(chars.next()?.to_ascii_uppercase());
    key.push_str(chars.as_str());
    valid(&key).then_some(key)
}

impl Keyboard {
    pub fn new(macros: &automation::Controls, primary: bool, cx: &mut Context<Editor>) -> Self {
        let query = cx.new(Input::filter);
        cx.subscribe(&query, |app, _, &Changed, cx| {
            if app.keyboard.page == Some(Page::Preferences) {
                app.preferences.select(0);
            } else {
                app.keyboard.filter(cx);
            }
            cx.notify();
        })
        .detach();
        let mut keyboard = Self {
            language: nisaba::i18n::language(),
            generation: Arc::new(()),
            store: if primary {
                key_store::Store::load(placement::directory())
            } else {
                Default::default()
            },
            defaults: Map::new(),
            map: Map::new(),
            items: vec![],
            warning: String::new(),
            page: None,
            from_side: false,
            from_grid: false,
            from_tree: false,
            query,
            value: cx.new(Input::filter),
            rows: vec![],
            selected: 0,
            scroll: Default::default(),
            pending: None,
            message: String::new(),
            prompt: None,
        };
        if primary {
            keyboard.refresh(macros);
        }
        keyboard
    }
    // A language switch changes labels only. Preserve the selected command,
    // pending confirmation and any unsaved key assignment.
    pub fn relocalize(&mut self, macros: &automation::Controls) {
        let language = nisaba::i18n::language();
        if self.language != language && !self.items.is_empty() {
            self.language = language;
            self.items = commands::catalog(macros.store.entries());
        }
    }

    pub fn refresh(&mut self, macros: &automation::Controls) {
        self.language = nisaba::i18n::language();
        self.generation = Arc::new(());
        self.items = commands::catalog(macros.store.entries());
        self.defaults = self
            .items
            .iter()
            .map(|i| (i.id.clone(), i.defaults.clone()))
            .collect();
        self.warning = self.store.warning().to_owned();
        self.map = match self
            .store
            .original()
            .map(|b| keymap::load(b, &self.defaults, valid))
        {
            Some(Ok(map)) => map,
            Some(Err(e)) => {
                self.warning = trf!(
                    "{e}。既定値で起動しました。元の設定を保護しています",
                    "{e}. Defaults loaded. Your original settings are protected.",
                    "{e}。已加载默认设置，原设置已受保护。",
                    "{e}. 기본값을 불러왔습니다. 기존 설정은 보호됩니다."
                );
                self.defaults.clone()
            }
            None => self.defaults.clone(),
        };
        if !self.warning.is_empty() {
            for (id, keys) in &mut self.map {
                if id.starts_with("macro.user.") {
                    keys.clear();
                }
            }
        }
    }
    // The macro library owns the original number slots. Hold the other
    // store's lock across each write and reject a stale view of either file.
    pub fn prepare_recording(
        &mut self,
        macros: &automation::Controls,
        name: &str,
    ) -> Result<std::fs::File> {
        ensure!(
            self.warning.is_empty(),
            tr!(
                "キー設定を確認して再読込してください",
                "Check and reload keyboard settings",
                "请检查并重新加载键盘设置",
                "키보드 설정을 확인하고 다시 불러오세요"
            )
        );
        self.check_slot(macros.key())?;
        let id = commands::macro_id(name.trim(), &macros.pending);
        if !self.map.contains_key(&id)
            && let Some(bytes) = self.store.original()
            && let Some(clean) = keymap::without(bytes, &id)?
        {
            let _lock = macros.store.lock_current()?;
            if let Some(warning) = self.store.save(&clean)? {
                anyhow::bail!(warning);
            }
        }
        self.store.lock_current()
    }

    pub fn differences(&self, map: &Map) -> Result<Vec<u8>> {
        ensure!(
            self.warning.is_empty(),
            tr!(
                "設定ファイルを確認して再読込してください",
                "Check and reload the settings file",
                "请检查并重新加载设置文件",
                "설정 파일을 확인하고 다시 불러오세요"
            )
        );
        let diff = map
            .iter()
            .filter(|(id, keys)| self.defaults[*id] != **keys)
            .map(|(id, k)| (id.clone(), k.clone()))
            .collect();
        keymap::encode(&diff)
    }
    fn save(&mut self, map: Map) -> Result<String> {
        let warning = self.store.save(&self.differences(&map)?)?;
        self.map = map;
        self.generation = Arc::new(());
        Ok(warning.unwrap_or_else(|| {
            tr!(
                "キー割当を保存しました",
                "Shortcuts saved",
                "快捷键已保存",
                "단축키를 저장했습니다"
            )
            .into()
        }))
    }
    pub fn macro_index(&self, index: usize) -> Option<usize> {
        self.items.iter().position(|item|matches!(item.command,Command::Macro(automation::Action::Shortcut(i)) if i==index))
    }
    pub fn macro_label(&self, index: usize, empty: &str) -> String {
        self.macro_index(index)
            .map(|n| label(&self.map[&self.items[n].id]))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| empty.into())
    }
    pub fn badge(&self, id: &str, text: &str) -> String {
        let keys = label(&self.map[id]);
        if keys.is_empty() {
            text.to_owned()
        } else {
            format!("{text}  {keys}")
        }
    }
    pub fn check_slot(&self, key: Option<u8>) -> Result<()> {
        if let Some(n) = key
            && let Some(id) = keymap::owner(&self.map, &format!("Ctrl+{n}"))
        {
            anyhow::bail!(trf!(
                "「{}」に割当済みです。保存後にキーボード設定で変更できます",
                "Already assigned to “{}”. Change it in Keyboard settings after saving.",
                "已分配给“{}”。保存后可在键盘设置中更改。",
                "이미 ‘{}’에 지정되었습니다. 저장 후 키보드 설정에서 변경할 수 있습니다.",
                self.name(id)
            ));
        }
        Ok(())
    }
    fn name(&self, id: &str) -> &str {
        self.items
            .iter()
            .find(|item| item.id == id)
            .map_or("", |item| &item.name)
    }
    pub fn selected_item(&self) -> Option<&Item> {
        self.rows.get(self.selected).map(|&i| &self.items[i])
    }
    fn select(&mut self, index: usize) {
        self.selected = index.min(self.rows.len().saturating_sub(1));
        self.scroll
            .scroll_to_item(self.selected, ScrollStrategy::Center);
    }
    pub(super) fn filter(&mut self, cx: &App) {
        let query = self.query.read(cx).text().to_lowercase();
        self.rows = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| i.matches(&query, &self.map[&i.id]))
            .map(|(n, _)| n)
            .collect();
        self.select(0);
    }
    fn propose(&mut self, map: Map, confirmation: Confirmation) {
        let changes = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| self.map[&i.id] != map[&i.id])
            .map(|(n, _)| n)
            .collect();
        self.pending = Some(Pending {
            confirmation,
            changes,
            map,
        });
        self.page = Some(Page::Confirm);
    }
    fn assign(&mut self, keys: Vec<String>) -> Result<()> {
        let item = self.selected_item().context(tr!(
            "機能を選んでください",
            "Select a command",
            "请选择命令",
            "명령을 선택하세요"
        ))?;
        let conflicts: Vec<_> = keys
            .iter()
            .filter_map(|k| keymap::owner(&self.map, k))
            .filter(|&id| id != item.id)
            .map(str::to_owned)
            .collect();
        let map = keymap::assign(&self.map, &item.id, keys, !conflicts.is_empty())?;
        self.propose(
            map,
            Confirmation::Assign {
                id: item.id.clone(),
                conflicts,
            },
        );
        Ok(())
    }
    fn transfer(&mut self, import: bool, cx: &App) -> Result<()> {
        let path = Path::new(self.value.read(cx).text());
        ensure!(
            path.is_absolute(),
            tr!(
                "ファイルの絶対パスを指定してください",
                "Enter an absolute file path",
                "请输入文件的绝对路径",
                "파일의 절대 경로를 입력하세요"
            )
        );
        session::check_destination(path)?;
        if import {
            let p = keymap::preview(&key_store::import(path)?, &self.map, valid)?;
            self.propose(
                p.map,
                Confirmation::Import {
                    unknown: p.unknown,
                    missing_macros: p.missing_macros,
                    unsupported: p.unsupported,
                    conflicts: p.conflicts,
                },
            );
        } else {
            key_store::export(path, &keymap::encode(&self.map)?)?;
            self.message = tr!(
                "キー割当を書き出しました",
                "Shortcuts exported",
                "快捷键已导出",
                "단축키를 내보냈습니다"
            )
            .into();
            self.page = Some(Page::Settings);
        }
        Ok(())
    }
    pub fn browse(&mut self, import: bool, cx: &mut Context<Editor>) {
        let page = self.page;
        let open = import.then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: None,
            })
        });
        let save = (!import).then(|| {
            cx.prompt_for_new_path(
                &std::env::current_dir().unwrap_or_default(),
                Some(if page == Some(Page::Preferences) {
                    "nisaba-settings.json"
                } else {
                    "nisaba-keys.json"
                }),
            )
        });
        self.prompt = Some(cx.spawn(async move |this, cx| {
            let path = match (open, save) {
                (Some(p), _) => p
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .map(|v| v.and_then(|mut v| v.pop())),
                (_, Some(p)) => p.await.ok().and_then(Result::ok),
                _ => None,
            };
            let _ = this.update(cx, |s, cx| {
                let k = &mut s.keyboard;
                if k.page != page || k.value.read(cx).composing() {
                    return;
                }
                match path {
                    Some(Some(path)) => {
                        if let Some(name) = path.to_str() {
                            k.value.update(cx, |input, cx| {
                                input.set(name.into(), ViewState::select(0, name.len()), cx)
                            });
                        } else {
                            k.message = tr!(
                                "パスを文字列として表示できません",
                                "Cannot display the path as text",
                                "无法以文本显示路径",
                                "경로를 텍스트로 표시할 수 없습니다"
                            )
                            .into();
                        }
                    }
                    Some(None) => (),
                    None => {
                        k.message = tr!(
                            "選択画面を利用できません。パスを直接入力してください",
                            "File picker unavailable. Enter the path manually.",
                            "无法打开文件选择器。请直接输入路径。",
                            "파일 선택기를 사용할 수 없습니다. 경로를 직접 입력하세요."
                        )
                        .into()
                    }
                }
                cx.notify();
            });
        }));
    }
}

impl Editor {
    fn jump_stream_line(&mut self, number: usize, cx: &mut Context<Self>) -> Result<()> {
        self.refresh_line_source(cx)?;
        let buffer = self.doc().buffer().clone();
        let anchor = self.doc().stream_anchor();
        let complete = self.doc().complete();
        self.keyboard.message = tr!(
            "行を計測中",
            "Counting lines",
            "正在统计行数",
            "줄 수 계산 중"
        )
        .into();
        // Cold line counts may scan hundreds of MiB. Closing or resubmitting
        // the dialog drops this task. Appending chunks preserves line offsets.
        self.keyboard.prompt = Some(cx.spawn(async move |this, cx| {
            let at = cx
                .background_spawn(async move { buffer.line_start(number) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.keyboard.page != Some(Page::Line) {
                    return;
                }
                cx.notify();
                s.keyboard.message.clear();
                let input = s.keyboard.value.read(cx);
                if input.composing() || input.text().trim().parse::<usize>() != Ok(number) {
                    return;
                }
                if let Err(error) = s.refresh_line_source(cx) {
                    s.keyboard.message = error.to_string();
                    return;
                }
                if !s.doc().same_edits(&anchor) || s.draft.is_some() || s.input.read(cx).composing()
                {
                    s.keyboard.message = tr!(
                        "原文の更新後にもう一度操作してください",
                        "Try again after the source updates",
                        "请在源文本更新后重试",
                        "원문 업데이트가 끝나면 다시 시도하세요"
                    )
                    .into();
                    return;
                }
                let Some(mut at) = at else {
                    s.keyboard.message = if complete {
                        tr!(
                            "指定した行がありません",
                            "Line not found",
                            "找不到指定行",
                            "해당 줄이 없습니다"
                        )
                    } else {
                        tr!(
                            "読み込み済みの範囲に指定した行がありません",
                            "Line not found in the loaded text",
                            "已加载的文本中没有指定行",
                            "불러온 범위에 해당 줄이 없습니다"
                        )
                    }
                    .into();
                    return;
                };
                // A user-inserted trailing CR may have gained an LF on append.
                let b = s.doc().buffer();
                if at > 0 && b.byte(at - 1) == Some(b'\r') && b.byte(at) == Some(b'\n') {
                    at += 1;
                }
                s.keyboard.page = None;
                if s.table_only() {
                    s.tab_mut().table_layout = TableLayout::Split;
                }
                s.tab_mut().selection = ViewState::select(at, at);
                let page = s.tab().visible();
                if page.contains(&at) {
                    let local = at - page.start;
                    s.input.update(cx, |i, cx| i.select_match(local..local, cx));
                } else {
                    s.tab_mut().page = 0..0;
                    s.sync(cx);
                    s.remember_result_page(cx);
                }
                s.restore_focus = true;
                s.schedule(cx);
            });
        }));
        Ok(())
    }

    pub fn keyboard_focus(&self, win: &mut Window, cx: &mut Context<Self>) {
        let input = match self.keyboard.page {
            Some(Page::Preferences) => return self.preference_focus(win, cx),
            Some(Page::Palette | Page::Settings) => &self.keyboard.query,
            Some(Page::Line | Page::Transfer(_)) => &self.keyboard.value,
            Some(_) => return self.file_focus.focus(win, cx),
            None if self.keyboard.from_side && self.views.side().is_some() => {
                &self.views.side().unwrap().input
            }
            None if self.keyboard.from_tree
                && self.tab().mode.dialect().is_some()
                && self.tab().tree.layout != tree::Layout::Source =>
            {
                return self.tree.focus.focus(win, cx);
            }
            None if self.keyboard.from_grid
                && self.grid.active.is_some()
                && self.table_visible() =>
            {
                return self.grid.focus.focus(win, cx);
            }
            None => &self.input,
        };
        input.update(cx, |w, cx| w.focus(win, cx));
    }
    pub fn keyboard_action(
        &mut self,
        action: Action,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use self::Action::*;
        if self.keyboard.page.is_none() {
            self.keyboard.from_grid = false;
            self.keyboard.from_tree = false;
            self.keyboard.from_side = false;
            self.ready_to_close(cx)?;
            ensure!(
                self.confirm.is_none(),
                tr!(
                    "先に確認を完了してください",
                    "Finish the confirmation first",
                    "请先完成确认",
                    "먼저 확인을 완료하세요"
                )
            );
            ensure!(
                matches!(
                    action,
                    Palette
                        | Settings
                        | MacroKeys
                        | Line
                        | Preferences(options_panel::Action::Open)
                ),
                tr!(
                    "設定画面を開いてください",
                    "Open settings",
                    "请打开设置",
                    "설정을 여세요"
                )
            );
        }
        let k = &mut self.keyboard;
        if k.query.read(cx).composing() || k.value.read(cx).composing() {
            return Ok(());
        }
        k.prompt = None;
        k.message.clear();
        match action {
            Preferences(a) => return self.preference_action(a, win, cx),
            Palette | Settings | MacroKeys => {
                k.from_side = self.views.side_focused(win, cx);
                k.from_grid = self.grid.focus.is_focused(win);
                k.from_tree = self.tree.focus.is_focused(win);
                k.page = Some(if action == Palette {
                    Page::Palette
                } else {
                    Page::Settings
                });
                k.query
                    .update(cx, |q, cx| q.set(String::new(), ViewState::default(), cx));
                k.filter(cx);
                if action == MacroKeys
                    && let Some(index) = self.macros.selected.and_then(|n| k.macro_index(n))
                {
                    k.select(index);
                    k.page = Some(Page::Capture);
                }
            }
            Close | Back => {
                k.pending = None;
                k.page = if action == Close
                    || matches!(k.page, Some(Page::Palette | Page::Settings | Page::Line))
                {
                    None
                } else {
                    Some(Page::Settings)
                };
            }
            Reload => {
                let selected = self
                    .macros
                    .selected
                    .and_then(|index| k.macro_index(index))
                    .map(|i| k.items[i].id.clone());
                self.macros.store = macro_store::Store::load(placement::directory());
                self.macros.confirming = false;
                k.store = key_store::Store::load(placement::directory());
                k.refresh(&self.macros);
                self.macros.selected = selected.and_then(|id| {
                    k.items.iter().find_map(|item| {
                        if let Command::Macro(automation::Action::Shortcut(n)) = item.command
                            && item.id == id
                        {
                            Some(n)
                        } else {
                            None
                        }
                    })
                });
                k.filter(cx);
                k.message = tr!(
                    "保存済みの割当を再読込しました",
                    "Saved shortcuts reloaded",
                    "已重新加载保存的快捷键",
                    "저장된 단축키를 다시 불러왔습니다"
                )
                .into();
            }
            Line | Transfer(_) => {
                k.page = Some(if let Transfer(import) = action {
                    Page::Transfer(import)
                } else {
                    Page::Line
                });
                k.value
                    .update(cx, |q, cx| q.set(String::new(), ViewState::default(), cx));
            }
            Browse => {
                if let Some(Page::Transfer(import)) = k.page {
                    k.browse(import, cx)
                }
            }
            Unbind => k.assign(vec![])?,
            Reset => k.assign(
                k.selected_item()
                    .context(tr!(
                        "機能を選んでください",
                        "Select a command",
                        "请选择命令",
                        "명령을 선택하세요"
                    ))?
                    .defaults
                    .clone(),
            )?,
            ResetAll => k.propose(k.defaults.clone(), Confirmation::Reset),
            Choose(index) => {
                k.select(index);
                return self.keyboard_action(Accept, win, cx);
            }
            Accept => match k.page {
                Some(Page::Palette) => {
                    let cmd = k
                        .selected_item()
                        .context(tr!(
                            "該当する機能がありません",
                            "No matching commands",
                            "没有匹配的命令",
                            "일치하는 명령이 없습니다"
                        ))?
                        .command
                        .clone();
                    if let Some(reason) = self.unavailable(&cmd, cx) {
                        anyhow::bail!(reason)
                    }
                    self.keyboard.page = None;
                    self.sync_views(cx);
                    self.keyboard_focus(win, cx);
                    self.dispatch(cmd, win, cx);
                    return Ok(());
                }
                Some(Page::Settings) => {
                    ensure!(
                        k.selected_item().is_some(),
                        tr!(
                            "機能を選んでください",
                            "Select a command",
                            "请选择命令",
                            "명령을 선택하세요"
                        )
                    );
                    k.page = Some(Page::Capture);
                }
                Some(Page::Confirm) => {
                    let p = k.pending.as_ref().context(tr!(
                        "確認内容がありません",
                        "Nothing to confirm",
                        "没有待确认内容",
                        "확인할 내용이 없습니다"
                    ))?;
                    if !p.changes.is_empty() {
                        let _lock = self.macros.store.lock_current()?;
                        k.message = k.save(p.map.clone())?;
                        k.filter(cx);
                    }
                    k.pending = None;
                    k.page = Some(Page::Settings);
                }
                Some(Page::Transfer(import)) => k.transfer(import, cx)?,
                Some(Page::Line) => {
                    let n = k
                        .value
                        .read(cx)
                        .text()
                        .trim()
                        .parse::<usize>()
                        .ok()
                        .filter(|&n| n > 0)
                        .context(tr!(
                            "1 以上の行番号を入力してください",
                            "Enter a line number of 1 or greater",
                            "请输入不小于 1 的行号",
                            "1 이상의 줄 번호를 입력하세요"
                        ))?;
                    if self.tab().file.is_streamed() {
                        return self.jump_stream_line(n, cx);
                    }
                    let at = self.input.read(cx).line_start(n).context(tr!(
                        "指定した行がありません",
                        "Line not found",
                        "找不到指定行",
                        "해당 줄이 없습니다"
                    ))?;
                    self.input
                        .update(cx, |input, cx| input.select_match(at..at, cx));
                    self.keyboard.page = None;
                    self.keyboard.from_tree = false;
                    if self.tree_only() {
                        self.tab_mut().tree.layout = tree::Layout::Split;
                        self.schedule(cx);
                    }
                    if self.table_only() {
                        self.tab_mut().table_layout = TableLayout::Split;
                        self.schedule(cx);
                    }
                }
                _ => (),
            },
        }
        self.keyboard_focus(win, cx);
        Ok(())
    }

    pub fn capture_panel_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let k = &mut self.keyboard;
        let Some(page) = k.page else { return };
        if k.query.read(cx).composing() || k.value.read(cx).composing() || e.prefer_character_input
        {
            return;
        }
        if page == Page::Preferences {
            return self.preference_key(e, w, cx);
        }
        let key = e.keystroke.key.as_str();
        let list = matches!(page, Page::Palette | Page::Settings);
        let action = match key {
            "escape" => Some(Action::Back),
            _ if page == Page::Capture => {
                if !e.is_held && !e.keystroke.is_modifier_key() {
                    k.message.clear();
                    if let Some(key) = shortcut(e) {
                        if let Err(err) = k.assign(vec![key]) {
                            k.message = err.to_string();
                        }
                    } else {
                        k.message = tr!(
                            "このキーは使用できません",
                            "This key is unavailable",
                            "无法使用此按键",
                            "이 키는 사용할 수 없습니다"
                        )
                        .into();
                    }
                }
                None
            }
            "enter" => Some(Action::Accept),
            "up" | "down" if list => {
                if !k.rows.is_empty() {
                    let n = k.rows.len();
                    k.select((k.selected + if key == "down" { 1 } else { n - 1 }) % n);
                }
                None
            }
            "delete" if page == Page::Settings && k.query.read(cx).text().is_empty() => {
                Some(Action::Unbind)
            }
            _ => return,
        };
        w.prevent_default();
        cx.stop_propagation();
        if let Some(action) = action
            && !e.is_held
        {
            self.dispatch(Command::Keyboard(action), w, cx);
        }
        cx.notify();
    }

    pub fn field_shortcut(&self, cmd: &Command, w: &Window, cx: &App) -> bool {
        let macro_field = self.macros.visible
            && (self.macros.name.read(cx).focused(w) || self.macros.count.read(cx).focused(w));
        matches!(
            cmd,
            Command::Keyboard(_)
                | Command::Macro(
                    automation::Action::Record
                        | automation::Action::Play(_)
                        | automation::Action::Toggle
                )
        ) || (!macro_field && matches!(cmd, Command::Find(_) | Command::Save))
    }

    pub fn mapped_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = shortcut(e) else { return };
        let Some(id) = keymap::owner(&self.keyboard.map, &key) else {
            return;
        };
        let Some(item) = self.keyboard.items.iter().find(|i| i.id == id) else {
            return;
        };
        let cmd = item.command.clone();
        let source = self.input.read(cx).focused(w)
            || self.views.side_focused(w, cx)
            || self.grid.focus.is_focused(w)
            || self.tree.focus.is_focused(w)
            || self.preview.focus.is_focused(w);
        if !source && !self.field_shortcut(&cmd, w, cx) {
            return;
        }
        w.prevent_default();
        cx.stop_propagation();
        if self.macros.playing() {
            if let Command::Cycle(next) = cmd {
                self.dispatch(Command::Tab(self.next_tab(next)), w, cx);
            }
            return;
        }
        if e.is_held
            && !matches!(
                cmd,
                Command::Source(..)
                    | Command::Find(find::Action::Step(_))
                    | Command::Undo
                    | Command::Redo
            )
        {
            return;
        }
        if self.route_split(&cmd, w, cx) {
            return;
        }
        if let Some(reason) = self.unavailable(&cmd, cx) {
            self.notice = reason.into();
            cx.notify();
            return;
        }
        self.dispatch(cmd, w, cx);
    }
    pub fn next_tab(&self, next: bool) -> usize {
        let n = self.tabs.len();
        (1..=n)
            .map(|delta| (self.active + if next { delta } else { n - delta }) % n)
            .find(|&i| !self.tabs[i].views.hidden)
            .unwrap_or(self.active)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        KeyDownEvent, Keystroke, Map, Modifiers, Result, commands, key_store, keymap, macro_store,
        shortcut, valid,
    };
    use nisaba::macros::Step;

    #[test]
    fn catalog_defaults_are_portable_unique_and_searchable() -> Result<()> {
        let items = commands::catalog(&[]);
        let defaults: Map = items
            .iter()
            .map(|i| (i.id.clone(), i.defaults.clone()))
            .collect();
        assert_eq!(defaults.len(), items.len());
        for id in [
            "table.source",
            "table.split",
            "table.table",
            "view.splitRight",
            "view.splitBelow",
            "view.focusOther",
            "view.single",
            "view.window",
            "window.new",
        ] {
            assert!(defaults.contains_key(id));
        }
        assert_eq!(
            keymap::load(&keymap::encode(&defaults)?, &defaults, valid)?,
            defaults
        );
        assert_eq!(
            keymap::owner(&defaults, "Ctrl+Shift+P"),
            Some("app.palette")
        );
        assert_eq!(keymap::owner(&defaults, "Ctrl+Shift+Z"), Some("edit.redo"));
        assert!(items.iter().any(|i| i.matches("検索 ctrl+f", &i.defaults)));
        assert!(items.iter().any(|i| i.matches("表 csv", &i.defaults)));
        Ok(())
    }

    #[test]
    fn languages_preserve_commands_shortcuts_and_search() {
        use nisaba::i18n::{Language::*, with_language};
        let original = commands::catalog(&[]);
        for (lang, expected) in [
            (Ja, "ファイルを開く"),
            (En, "Open file"),
            (Zh, "打开文件"),
            (Ko, "파일 열기"),
        ] {
            let items = with_language(lang, || commands::catalog(&[]));
            assert_eq!(items.len(), original.len());
            for (item, base) in items.iter().zip(&original) {
                assert_eq!(item.id, base.id);
                assert_eq!(item.defaults, base.defaults);
                assert!(item.matches(&base.name.to_lowercase(), &item.defaults));
                assert!(base.matches(&item.name.to_lowercase(), &base.defaults));
            }
            let open = items.iter().find(|i| i.id == "file.open").unwrap();
            assert_eq!(open.name, expected);
            assert!(open.matches("file.open ctrl+o", &open.defaults));
        }
    }

    #[test]
    fn character_input_and_reserved_keys_are_excluded() {
        for key in [
            "K",
            "Shift+Z",
            "Escape",
            "Enter",
            "Ctrl+Space",
            "Alt+F4",
            "Ctrl+Ctrl+S",
            "Ctrl+Shift+Shift+A",
            "F13",
            "Super+T",
            "ctrl+p",
        ] {
            assert!(!valid(key), "{key}");
        }
        let mut e = KeyDownEvent {
            keystroke: Keystroke {
                key: "p".into(),
                key_char: None,
                modifiers: Modifiers {
                    shift: true,
                    control: !cfg!(target_os = "macos"),
                    platform: cfg!(target_os = "macos"),
                    ..Default::default()
                },
            },
            is_held: false,
            prefer_character_input: false,
        };
        assert_eq!(shortcut(&e).as_deref(), Some("Ctrl+Shift+P"));
        e.prefer_character_input = true;
        assert_eq!(shortcut(&e), None);
        e.prefer_character_input = false;
        e.keystroke.modifiers = Modifiers::default();
        assert!(e.keystroke.is_ime_in_progress());
        assert_eq!(shortcut(&e), None);
    }

    #[test]
    fn macro_identity_excludes_private_strings_and_tracks_steps() -> Result<()> {
        let mut entry = macro_store::Entry {
            name: "機密の操作".into(),
            steps: vec![Step::Text("非公開".into())],
            key: Some(3),
        };
        let items = commands::catalog(std::slice::from_ref(&entry));
        let last = items.last().unwrap();
        assert!(last.matches("機密 ctrl+3", &last.defaults));
        let map = Map::from([(last.id.clone(), last.defaults.clone())]);
        let bytes = keymap::encode(&map)?;
        let text = std::str::from_utf8(&bytes)?;
        assert!(!text.contains("機密") && !text.contains("非公開"));
        entry.key = None;
        assert_eq!(
            commands::catalog(std::slice::from_ref(&entry))
                .last()
                .unwrap()
                .id,
            last.id
        );
        entry.steps = vec![Step::Text("別の操作".into())];
        assert_ne!(commands::macro_id(&entry.name, &entry.steps), last.id);
        assert_eq!(
            keymap::preview(&bytes, &Map::new(), valid)?.missing_macros,
            1
        );
        let cleaned = keymap::without(&bytes, &last.id)?.unwrap();
        assert_eq!(keymap::load(&cleaned, &map, valid)?, map);
        assert!(keymap::without(&cleaned, &last.id)?.is_none());
        Ok(())
    }

    #[test]
    fn macro_and_keyboard_writers_reject_stale_peers_and_reuse_released_slots() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = Some(dir.path().canonicalize()?);
        let mut library = macro_store::Store::load(root.clone());
        let old_library = macro_store::Store::load(root.clone());
        let mut store = key_store::Store::load(root.clone());
        let old_store = key_store::Store::load(root);
        let steps = [Step::Text("a".into())];
        {
            let _lock = store.lock_current()?;
            assert!(old_store.lock_current().is_err());
            library.save("A", &steps, Some(1))?;
        }
        assert!(old_library.lock_current().is_err());
        let id = commands::macro_id("A", &steps);
        let bytes = keymap::encode(&Map::from([(id.clone(), vec!["F9".into()])]))?;
        {
            let _lock = library.lock_current()?;
            assert!(library.lock_current().is_err());
            store.save(&bytes)?;
        }
        assert!(old_store.lock_current().is_err());
        let _lock = store.lock_current()?;
        library.save_recording("B", &steps, Some(1), Some(0))?;
        let defaults = commands::catalog(library.entries())
            .into_iter()
            .map(|i| (i.id, i.defaults))
            .collect();
        let map = keymap::load(&bytes, &defaults, valid)?;
        assert_eq!(keymap::owner(&map, "F9"), Some(id.as_str()));
        assert_eq!(
            keymap::owner(&map, "Ctrl+1"),
            Some(commands::macro_id("B", &steps).as_str())
        );
        Ok(())
    }
}
