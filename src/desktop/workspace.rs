//! The tree belongs to the window. Switching documents never changes its
//! expansion, filter or scroll position. Only Reveal follows the current tab.
use super::{Confirm, Editor, Revision, Tab, folders};
use anyhow::{Context as _, Result, ensure};
use gpui::{
    AppContext, ClipboardItem, Context, ScrollHandle, ScrollStrategy, UniformListScrollHandle, px,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const WIDTH: u16 = 232;
pub const ROW_HEIGHT: f32 = 29.;

#[derive(Clone)]
pub enum Action {
    Sidebar,
    Toolbar,
    Add,
    Toggle(PathBuf),
    File(PathBuf),
    Remove(PathBuf),
    Favorite(PathBuf),
    Reveal,
    Refresh,
    Clear,
    CopyPath,
    Pin,
    Reorder(usize, usize),
    Reopen,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    tree: folders::Saved,
    sidebar: bool,
    hide_toolbar: bool,
    width: u16,
    first_row: usize,
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            tree: Default::default(),
            sidebar: false,
            hide_toolbar: false,
            width: WIDTH,
            first_row: 0,
        }
    }
}

pub struct Workspace {
    pub(super) tree: folders::Tree,
    pub rows: Vec<folders::Row>,
    pub sidebar: bool,
    pub hide_toolbar: bool,
    pub width: u16,
    pub scroll: UniformListScrollHandle,
    pub tabs: ScrollHandle,
    filter: String,
    pub(super) reveal: Option<PathBuf>,
    restore_scroll: Option<usize>,
    pub(super) closed: Vec<PathBuf>,
    pub loading: usize,
}

impl Default for Workspace {
    fn default() -> Self {
        Self {
            tree: Default::default(),
            rows: vec![],
            sidebar: false,
            hide_toolbar: false,
            width: WIDTH,
            scroll: Default::default(),
            tabs: Default::default(),
            filter: String::new(),
            reveal: None,
            restore_scroll: None,
            closed: vec![],
            loading: 0,
        }
    }
}

impl Workspace {
    pub fn is_default(&self) -> bool {
        !self.sidebar && !self.hide_toolbar && self.width == WIDTH && self.tree.rows().is_empty()
    }

    pub fn saved(&self) -> Saved {
        let y = self.scroll.0.borrow().base_handle.offset().y;
        let first_row = self
            .restore_scroll
            .unwrap_or_else(|| (-y / px(ROW_HEIGHT)) as usize);
        Saved {
            tree: self.tree.saved(),
            sidebar: self.sidebar,
            hide_toolbar: self.hide_toolbar,
            width: self.width,
            first_row: if self.filter.is_empty() { first_row } else { 0 },
        }
    }

    pub fn restore(&mut self, saved: Saved) {
        self.tree = folders::Tree::restore(saved.tree);
        self.sidebar = saved.sidebar;
        self.hide_toolbar = saved.hide_toolbar;
        self.width = saved.width.clamp(208, 416);
        self.restore_scroll = Some(saved.first_row);
    }

    pub fn opened(&mut self, path: &Path) {
        // An encoding retry may complete long after the reopen command.
        self.closed.retain(|p| p != path);
    }

    pub fn add_folder(&mut self, path: PathBuf) {
        self.sidebar = true;
        self.tree.add(path);
    }

    pub fn filter(&mut self, text: &str) {
        self.filter = text.trim().to_lowercase();
        self.restore_scroll = Some(0);
        self.reveal = None;
        self.rebuild();
    }

    pub(crate) fn reveal_path(&mut self, path: PathBuf) {
        self.sidebar = true;
        self.tree.reveal(&path);
        self.restore_scroll = None;
        self.reveal = Some(path);
    }

    pub(crate) fn resize(&mut self, by: i16) {
        self.width = self.width.saturating_add_signed(by).clamp(208, 416);
    }

    // Keep the in-flight batches and their completion callbacks local to the
    // entity that owns the tree, even when another window has the same roots.
    pub(crate) fn refresh<T: 'static>(
        &mut self,
        get: fn(&mut T) -> &mut Self,
        cx: &mut Context<T>,
    ) {
        let requests = if self.sidebar {
            self.tree.requests()
        } else {
            Vec::new()
        };
        self.loading += requests.len();
        self.rebuild();
        if !requests.is_empty() {
            // One worker per batch, even when restoring many expanded folders.
            let batch = cx.background_spawn(async move {
                requests
                    .into_iter()
                    .map(|(id, path)| {
                        let result = folders::read(&path);
                        (id, path, result)
                    })
                    .collect::<Vec<_>>()
            });
            cx.spawn(async move |this, cx| {
                let entries = batch.await;
                let _ = this.update(cx, |s, cx| {
                    let workspace = get(s);
                    workspace.loading -= entries.len();
                    for (id, path, result) in entries {
                        workspace.tree.finish(id, path, result);
                    }
                    workspace.refresh(get, cx);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn rebuild(&mut self) {
        self.rows = self.tree.rows();
        if !self.filter.is_empty() {
            self.rows
                .retain(|r| r.dir || name(&r.path).to_lowercase().contains(&self.filter));
        }
        if self.loading == 0 && !self.rows.is_empty() {
            if let Some(path) = self.reveal.take() {
                if let Some(i) = self.rows.iter().position(|r| r.path == path) {
                    self.scroll.scroll_to_item_strict(i, ScrollStrategy::Center);
                }
            } else if let Some(i) = self.restore_scroll.take() {
                self.scroll
                    .scroll_to_item_strict(i.min(self.rows.len() - 1), ScrollStrategy::Top);
            }
        }
    }
}

pub fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

// Show enough of the parent path to disambiguate identical filenames,
// including repeated directory names such as A/notes/day and B/notes/day.
pub fn tab_label<'a>(path: &Path, paths: impl Iterator<Item = &'a Path>) -> String {
    let parts: Vec<_> = path.iter().rev().collect();
    let shared = paths
        .filter(|p| *p != path)
        .map(|other| {
            other
                .iter()
                .rev()
                .zip(&parts)
                .take_while(|(a, b)| a == *b)
                .count()
        })
        .max()
        .unwrap_or(0);
    parts
        .iter()
        .take(shared + 1)
        .rev()
        .map(|s| s.to_string_lossy())
        .collect::<Vec<_>>()
        .join(" / ")
}

fn reorder(tabs: &mut [Tab], active: &mut usize, from: usize, to: usize) -> Result<()> {
    ensure!(
        from < tabs.len() && to < tabs.len(),
        tr!(
            "タブが変わりました",
            "The tab changed",
            "标签页已更改",
            "탭이 변경되었습니다"
        )
    );
    ensure!(
        tabs[from].pinned == tabs[to].pinned,
        tr!(
            "固定タブは固定タブ同士で移動できます",
            "Pinned tabs can only move among pinned tabs",
            "固定标签页只能在固定标签页之间移动",
            "고정 탭은 고정 탭 간에만 이동할 수 있습니다"
        )
    );
    if from < to {
        tabs[from..=to].rotate_left(1);
    } else {
        tabs[to..=from].rotate_right(1);
    }
    if *active == from {
        *active = to;
    } else if from < *active && *active <= to {
        *active -= 1;
    } else if to <= *active && *active < from {
        *active += 1;
    }
    Ok(())
}

// Loading can change a revision between painting a label and clicking it.
// Match its document, then bind a discard to the exact version prompted.
fn close_target(tabs: &[Tab], revision: Revision, discard: bool) -> Result<usize> {
    let at = tabs
        .iter()
        .position(|t| !t.views.hidden && t.file.document().same_document(revision))
        .context(tr!(
            "タブが変更されました。もう一度確認してください",
            "The tab changed. Check again",
            "标签页已更改，请重新确认",
            "탭이 변경되었습니다. 다시 확인하세요"
        ))?;
    ensure!(
        !discard || tabs[at].file.document().revision() == revision,
        tr!(
            "内容が変わりました。もう一度確認してください",
            "The content changed. Check again",
            "内容已更改，请重新确认",
            "내용이 변경되었습니다. 다시 확인하세요"
        )
    );
    Ok(at)
}

fn pin(tabs: &mut [Tab], active: &mut usize) {
    let old = *active;
    let pinned = !tabs[old].pinned;
    tabs[old].pinned = pinned;
    let boundary = tabs.iter().filter(|t| t.pinned).count();
    *active = boundary - usize::from(pinned);
    let at = *active;
    if at < old {
        tabs[at..=old].rotate_right(1);
    } else {
        tabs[old..=at].rotate_left(1);
    }
}

impl Editor {
    pub fn ready_to_open(&self, cx: &Context<Self>) -> Result<()> {
        ensure!(
            self.confirm.is_none(),
            tr!(
                "確認中の操作を完了してください",
                "Finish the pending action",
                "请完成待确认的操作",
                "확인 중인 작업을 완료하세요"
            )
        );
        ensure!(
            !self.macros.recording,
            tr!(
                "マクロの記録を停止してください",
                "Stop macro recording",
                "请停止录制宏",
                "매크로 기록을 중지하세요"
            )
        );
        self.ready_to_close(cx)
    }

    pub fn open_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if let Err(e) = self.ready_to_open(cx) {
            self.notice = e.to_string();
            cx.notify();
            return;
        }
        let mut added = false;
        let errors = super::external::open_each(&paths, |path| {
            if path.is_dir() {
                self.workspace.add_folder(path);
                added = true;
                Ok(())
            } else {
                self.open(path, None, cx)
            }
        });
        if added {
            self.refresh_folders(cx);
            self.schedule(cx);
        }
        self.notice = errors;
        cx.notify();
    }

    pub fn refresh_folders(&mut self, cx: &mut Context<Self>) {
        self.workspace.refresh(|s| &mut s.workspace, cx);
    }

    pub fn close_remembered(
        &mut self,
        revision: Revision,
        discard: bool,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let mut at = close_target(&self.tabs, revision, discard)?;
        let tab = &self.tabs[at];
        let shared = self.has_window(at);
        if !shared {
            ensure!(
                !tab.loading.saving,
                tr!(
                    "保存完了後に閉じてください",
                    "Wait for saving to finish before closing",
                    "保存完成后再关闭",
                    "저장 완료 후 닫으세요"
                )
            );
            if tab.file.document().dirty() && !discard {
                self.confirm = Some(Confirm::Tab(tab.file.document().revision()));
                return Ok(());
            }
        }
        // Remember the path only. Discarded edits and new notes cannot be reopened.
        let path = tab.file.path().map(Path::to_path_buf);
        if shared {
            if tab.pinned {
                let active = self.doc().revision();
                pin(&mut self.tabs, &mut at);
                self.active = self
                    .tabs
                    .iter()
                    .position(|t| t.file.document().same_document(active))
                    .unwrap();
            }
            self.hide_main_tab(at, cx);
        } else {
            self.close_tab(at, cx)?;
        }
        if let Some(path) = path {
            self.workspace.closed.retain(|p| p != &path);
            self.workspace.closed.push(path);
            if self.workspace.closed.len() > 20 {
                self.workspace.closed.remove(0);
            }
        }
        Ok(())
    }

    pub fn workspace_action(&mut self, action: Action, cx: &mut Context<Self>) -> Result<()> {
        use Action::*;
        match action {
            Add => {
                self.open_prompt(true, cx);
                return Ok(());
            }
            File(path) => return self.open(path, None, cx),
            Reopen => {
                let path = self
                    .workspace
                    .closed
                    .last()
                    .context(tr!(
                        "閉じたファイルはありません",
                        "No closed files",
                        "没有已关闭的文件",
                        "닫은 파일이 없습니다"
                    ))?
                    .clone();
                return self.open(path, None, cx);
            }
            Pin => pin(&mut self.tabs, &mut self.active),
            Reorder(from, to) => reorder(&mut self.tabs, &mut self.active, from, to)?,
            Toolbar => self.workspace.hide_toolbar = !self.workspace.hide_toolbar,
            Sidebar => self.workspace.sidebar = !self.workspace.sidebar,
            Toggle(path) => self.workspace.tree.toggle(&path),
            Favorite(path) => self.workspace.tree.favorite(&path),
            Remove(path) => {
                self.workspace.tree.remove(&path);
                self.notice = tr!(
                    "一覧から外しました。ファイルはそのままです",
                    "Removed from list. File unchanged",
                    "已从列表移除，文件未更改",
                    "목록에서 제거했습니다. 파일은 그대로입니다"
                )
                .into();
            }
            Refresh => self.workspace.tree.refresh(),
            CopyPath => {
                let path = self.tab().file.path().context(tr!(
                    "ファイルを選択してください",
                    "Select a file",
                    "请选择文件",
                    "파일을 선택하세요"
                ))?;
                cx.write_to_clipboard(ClipboardItem::new_string(
                    path.to_string_lossy().into_owned(),
                ));
                self.notice = tr!(
                    "ファイルのパスをコピーしました",
                    "File path copied",
                    "已复制文件路径",
                    "파일 경로를 복사했습니다"
                )
                .into();
                return Ok(());
            }
            Clear | Reveal => {
                self.filter
                    .update(cx, |w, cx| w.set(String::new(), Default::default(), cx));
                self.workspace.filter("");
                if matches!(action, Reveal) {
                    let path = self
                        .tab()
                        .file
                        .path()
                        .context(tr!(
                            "ファイルを選択してください",
                            "Select a file",
                            "请选择文件",
                            "파일을 선택하세요"
                        ))?
                        .to_path_buf();
                    self.workspace.reveal_path(path);
                }
            }
        }
        self.workspace.tabs.scroll_to_item(
            self.tabs[..self.active]
                .iter()
                .filter(|t| !t.views.hidden)
                .count(),
        );
        self.refresh_folders(cx);
        self.schedule(cx);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restored_windows_have_independent_folders_and_widths() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let first = dir.path().canonicalize()?;
        let second = first.join("別窓");
        std::fs::create_dir(&second)?;
        let mut main = Workspace::default();
        main.add_folder(first.clone());
        let mut other = Workspace::default();
        other.restore(main.saved());
        other.tree.remove(&first);
        other.add_folder(second.clone());
        other.tree.favorite(&second);
        other.resize(24);
        let mut restored = Workspace::default();
        restored.restore(other.saved());
        assert_eq!(main.tree.rows()[0].path, first);
        assert_eq!(main.width, WIDTH);
        assert_eq!(restored.tree.rows()[0].path, second);
        assert!(restored.tree.rows()[0].favorite);
        assert_eq!(restored.width, WIDTH + 24);
        Ok(())
    }

    #[test]
    fn opening_a_closed_path_consumes_its_history_entry() {
        let mut workspace = Workspace {
            closed: vec!["first.txt".into(), "later.txt".into()],
            ..Default::default()
        };
        workspace.opened(Path::new("later.txt"));
        assert_eq!(workspace.closed, vec![PathBuf::from("first.txt")]);
    }

    #[test]
    fn tab_labels_distinguish_repeated_parent_names() {
        let file = Path::new("A/原稿/本文.md");
        let other = Path::new("B/原稿/本文.md");
        assert_eq!(
            tab_label(file, [file, other].into_iter()),
            "A / 原稿 / 本文.md"
        );
        assert_eq!(tab_label(file, [file].into_iter()), "本文.md");
    }

    #[test]
    fn tab_close_follows_identity_but_discard_requires_the_exact_revision() -> Result<()> {
        let mut tabs = [Tab::blank(), Tab::blank()];
        let label = tabs[0].file.document().revision();
        tabs.swap(0, 1);
        tabs[1].file.document_mut().replace(0..0, "未保存")?;
        assert_eq!(close_target(&tabs, label, false)?, 1);
        assert!(close_target(&tabs, label, true).is_err());
        let confirmed = tabs[1].file.document().revision();
        assert_eq!(close_target(&tabs, confirmed, true)?, 1);
        tabs[1].views.hidden = true;
        assert!(close_target(&tabs, confirmed, true).is_err());
        assert!(close_target(&tabs, label, false).is_err());
        Ok(())
    }

    #[test]
    fn tab_order_retains_active_document_and_protects_pinned_group() -> Result<()> {
        let mut tabs = vec![Tab::blank(), Tab::blank(), Tab::blank()];
        let mut active = 1;
        let current = tabs[active].file.document().revision();
        reorder(&mut tabs, &mut active, 2, 0)?;
        assert_eq!(active, 2);
        pin(&mut tabs, &mut active);
        assert_eq!(active, 0);
        assert!(reorder(&mut tabs, &mut active, 0, 2).is_err());
        assert_eq!(tabs[active].file.document().revision(), current);
        pin(&mut tabs, &mut active);
        reorder(&mut tabs, &mut active, 0, 2)?;
        assert_eq!(active, 2);
        assert_eq!(tabs[active].file.document().revision(), current);
        Ok(())
    }
}
