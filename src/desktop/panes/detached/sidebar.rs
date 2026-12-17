//! Window-local tree. Opening an entry delegates ownership of its document
//! to the editor, without touching the main window's navigation state.
use super::*;
use crate::workspace::{self, Workspace};

use crate::view::sidebar::{self as panel, Host, Request};

pub(super) enum Event {
    Open(PathBuf),
    Changed,
    Menu(PathBuf, bool),
    FocusEditor,
}

pub(in crate::panes) struct Sidebar {
    pub(in crate::panes) workspace: Workspace,
    filter: Entity<Input>,
    current: Option<PathBuf>,
    notice: String,
    neutral: bool,
    add_hint: String,
    min_content: f32,
}

impl EventEmitter<Event> for Sidebar {}

impl Sidebar {
    pub(in crate::panes) fn new(saved: workspace::Saved, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(Input::filter);
        cx.subscribe(&filter, |s, filter, _: &input::Changed, cx| {
            s.workspace.filter(filter.read(cx).text());
            cx.emit(Event::Changed);
            cx.notify();
        })
        .detach();
        let mut workspace = Workspace::default();
        workspace.restore(saved);
        workspace.refresh(|s| &mut s.workspace, cx);
        Self {
            workspace,
            filter,
            current: None,
            notice: String::new(),
            neutral: false,
            add_hint: String::new(),
            min_content: panel::MIN_CONTENT,
        }
    }

    pub(super) fn set_current(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.current != path {
            self.current = path;
            self.notice.clear();
            cx.notify();
        }
    }

    pub(super) fn composing(&self, cx: &App) -> bool {
        self.filter.read(cx).composing()
    }

    pub(super) fn filter_focused(&self, w: &Window, cx: &App) -> bool {
        self.filter.read(cx).focused(w)
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.workspace.refresh(|s| &mut s.workspace, cx);
        cx.emit(Event::Changed);
        cx.notify();
    }

    pub(super) fn toggle(&mut self, cx: &mut Context<Self>) {
        if !self.composing(cx) {
            self.workspace.sidebar = !self.workspace.sidebar;
            self.changed(cx);
        }
    }

    pub(super) fn add_prompt(&mut self, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let result = prompt.await;
            let _ = this.update(cx, |s, cx| match result {
                Ok(Ok(Some(paths))) => {
                    s.notice.clear();
                    for path in paths {
                        s.include_folder(path);
                    }
                    s.changed(cx);
                }
                Ok(Ok(None)) => (),
                _ => {
                    s.workspace.sidebar = true;
                    s.notice = tr!(
                        "フォルダを選択できませんでした",
                        "Could not select a folder",
                        "无法选择文件夹",
                        "폴더를 선택할 수 없습니다"
                    )
                    .into();
                    s.changed(cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn add_folder(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.notice.clear();
        self.include_folder(path);
        self.changed(cx);
    }

    fn include_folder(&mut self, path: PathBuf) {
        self.workspace.sidebar = true;
        match path.canonicalize() {
            Ok(root) if root.is_dir() => self.workspace.add_folder(root),
            _ => {
                self.notice = trf!(
                    "{} を開けませんでした",
                    "Could not open {}",
                    "无法打开 {}",
                    "{} 열기 실패",
                    workspace::name(&path)
                )
            }
        }
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        self.filter
            .update(cx, |f, cx| f.set(String::new(), ViewState::default(), cx));
        self.workspace.filter("");
    }

    fn key(&mut self, ev: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if !self.filter_focused(w, cx) || self.composing(cx) {
            return;
        }
        match ev.keystroke.key.as_str() {
            "escape" => {
                self.clear(cx);
                self.changed(cx);
            }
            "enter" | "tab" => (),
            _ => return,
        }
        w.prevent_default();
        cx.stop_propagation();
        cx.emit(Event::FocusEditor);
    }

    pub(super) fn set_style(
        &mut self,
        neutral: bool,
        add_hint: String,
        min_content: f32,
        cx: &mut Context<Self>,
    ) {
        if self.neutral != neutral || self.add_hint != add_hint || self.min_content != min_content {
            self.neutral = neutral;
            self.add_hint = add_hint;
            self.min_content = min_content;
            cx.notify();
        }
    }

    pub(super) fn navigate(&mut self, action: W, cx: &mut Context<Self>) {
        match action {
            W::Refresh => self.workspace.tree.refresh(),
            W::Reveal => {
                let Some(path) = self.current.clone() else {
                    return;
                };
                self.clear(cx);
                self.workspace.reveal_path(path);
            }
            W::CopyPath => {
                if let Some(path) = &self.current {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        path.to_string_lossy().into_owned(),
                    ));
                    self.notice = tr!(
                        "パスをコピーしました",
                        "Path copied",
                        "已复制路径",
                        "경로를 복사했습니다"
                    )
                    .into();
                    cx.notify();
                }
                return;
            }
            _ => return,
        }
        self.changed(cx);
    }

    pub(in crate::panes) fn update_paths(
        &mut self,
        op: file_ops::Operation,
        old: &Path,
        dest: Option<&Path>,
        reveal: bool,
        cx: &mut Context<Self>,
    ) {
        self.workspace.update_paths(op, old, dest, reveal);
        self.changed(cx);
    }
}

impl Host for Sidebar {
    fn tree(&self) -> &Workspace {
        &self.workspace
    }

    fn tree_mut(&mut self) -> &mut Workspace {
        &mut self.workspace
    }

    fn min_content(&self) -> f32 {
        self.min_content
    }

    fn active_path(&self) -> Option<&Path> {
        self.current.as_deref()
    }

    fn layout_changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(Event::Changed);
    }

    fn handle_tree(&mut self, request: Request, _: &mut Window, cx: &mut Context<Self>) {
        if self.composing(cx) {
            return;
        }
        self.notice.clear();
        match request {
            Request::Menu(path, dir) => cx.emit(Event::Menu(path, dir)),
            Request::Error(message) => self.notice = message,
            Request::Work(action) => {
                match action {
                    W::Add => return self.add_prompt(cx),
                    W::CopyPath | W::Reveal | W::Refresh => return self.navigate(action, cx),
                    W::File(path) => {
                        cx.emit(Event::Open(path));
                        cx.notify();
                        return;
                    }
                    W::Toggle(path) => self.workspace.tree.toggle(&path),
                    W::Favorite(path) => self.workspace.tree.favorite(&path),
                    W::Remove(path) => {
                        self.workspace.tree.remove(&path);
                        self.notice = tr!(
                            "一覧から外しました。ファイルはそのままです",
                            "Removed from the list. Files are unchanged.",
                            "已从列表移除。文件未更改。",
                            "목록에서 제거했습니다. 파일은 그대로 유지됩니다"
                        )
                        .into();
                    }
                    W::Clear => {
                        self.clear(cx);
                        cx.emit(Event::FocusEditor);
                    }
                    _ => return,
                }
                self.changed(cx);
                return;
            }
        }
        cx.notify();
    }
}

impl Render for Sidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        panel::panel(
            self,
            &self.filter,
            &self.notice,
            self.neutral,
            self.add_hint.clone(),
            cx,
        )
        .on_key_down(cx.listener(Self::key))
    }
}
