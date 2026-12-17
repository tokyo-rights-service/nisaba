//! Confirm a single tree target, then update document paths only on success.
use super::*;
use file_ops::{Operation, Operation::*, Target as Item};

#[derive(Clone)]
pub enum Action {
    Select(PathBuf, bool),
    Current,
    Choose(Operation),
    CopyPath,
    Confirm,
    Cancel,
}

pub struct Menu {
    pub path: PathBuf,
    pub dir: bool,
    pub operation: Option<Operation>,
    pub busy: bool,
    target: Item,
}

impl Menu {
    pub fn naming(&self) -> bool {
        matches!(
            self.operation,
            Some(NewFile | NewFolder | Duplicate | Rename)
        ) && !self.busy
    }
}

fn relocated(path: &Path, old: &Path, new: &Path) -> PathBuf {
    match path.strip_prefix(old) {
        Ok(suffix) if suffix.as_os_str().is_empty() => new.to_path_buf(),
        Ok(suffix) => new.join(suffix),
        Err(_) => path.to_path_buf(),
    }
}

fn protect_state(path: &Path) -> Result<()> {
    session::check_destination(path)?;
    if let Some(state) = placement::directory().filter(|p| p.exists()) {
        let root = state.canonicalize()?;
        ensure!(
            !root.starts_with(path),
            "nisaba の設定・復元記録を含む場所です"
        );
    }
    Ok(())
}

pub(super) fn update_history(
    paths: &mut Vec<PathBuf>,
    op: Operation,
    old: &Path,
    dest: Option<&Path>,
) {
    match (op, dest) {
        (Rename, Some(new)) => {
            for path in paths {
                *path = relocated(path, old, new);
            }
        }
        (Trash, _) => paths.retain(|p| !p.starts_with(old)),
        _ => (),
    }
}

impl workspace::Workspace {
    pub fn update_paths(&mut self, op: Operation, old: &Path, dest: Option<&Path>, reveal: bool) {
        match (op, dest) {
            (Rename, Some(new)) => self.tree.relocate(old, new),
            (Trash, _) => self.tree.forget(old),
            _ => self.tree.refresh(),
        }
        if let Some(path) = dest.filter(|_| reveal) {
            if op != Rename {
                self.tree.reveal(path);
            }
            self.reveal = Some(path.to_owned());
        }
    }
}

impl Editor {
    pub fn file_action(&mut self, action: Action, cx: &mut Context<Self>) -> Result<()> {
        ensure!(
            !self.file_name.read(cx).composing(),
            "名前の入力を確定してください"
        );
        ensure!(
            !self.file_menu.as_ref().is_some_and(|m| m.busy),
            "ファイル操作中です"
        );
        self.notice.clear();
        match action {
            Action::Current => {
                let path = self
                    .current_path(cx)
                    .context("保存済みのファイルを選択してください")?
                    .to_owned();
                return self.file_action(Action::Select(path, false), cx);
            }
            Action::Select(path, dir) => {
                self.ready_to_close(cx)?;
                ensure!(
                    !self
                        .document_owner(cx)?
                        .tabs
                        .iter()
                        .any(|t| t.loading.saving),
                    "保存中です"
                );
                self.remember_selection(cx);
                ensure!(
                    path.to_str()
                        .is_some_and(|s| !s.chars().any(char::is_control)),
                    "正確に表示できないパスの操作を中止しました"
                );
                let target = Item::inspect(&path, dir)?;
                self.file_menu = Some(Menu {
                    path,
                    dir,
                    target,
                    operation: None,
                    busy: false,
                });
            }
            Action::Cancel => self.file_menu = None,
            Action::CopyPath => {
                let menu = self.file_menu.as_ref().context("項目を選択してください")?;
                #[cfg(windows)]
                let path = dunce::simplified(&menu.path);
                #[cfg(not(windows))]
                let path = &menu.path;
                cx.write_to_clipboard(ClipboardItem::new_string(
                    path.to_str()
                        .context("パスを文字列に変換できません")?
                        .to_owned(),
                ));
                self.file_menu = None;
                self.notice = "フルパスをコピーしました".into();
            }
            Action::Choose(op) => {
                let menu = self.file_menu.as_mut().context("項目を選択してください")?;
                menu.operation = Some(op);
                if op == Browse {
                    return self.execute_file(cx);
                }
                if menu.naming() {
                    let name = match op {
                        Rename => workspace::name(&menu.path),
                        Duplicate => format!("コピー - {}", workspace::name(&menu.path)),
                        NewFolder => "新しいフォルダ".into(),
                        _ => "新規メモ.txt".into(),
                    };
                    let end = if menu.dir {
                        name.len()
                    } else {
                        Path::new(&name).file_stem().map_or(name.len(), |s| s.len())
                    };
                    self.file_name
                        .update(cx, |w, cx| w.set(name, ViewState::select(0, end), cx));
                }
            }
            Action::Confirm => self.execute_file(cx)?,
        }
        Ok(())
    }

    fn execute_file(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let menu = self.file_menu.as_ref().context("項目を選択してください")?;
        let op = menu.operation.context("操作を選択してください")?;
        let path = menu.path.clone();
        let item = menu.target.clone();
        let name = self.file_name.read(cx).text().to_owned();
        let dest = item.destination(op, &name)?;
        let owner = self.document_owner(cx)?;
        ensure!(!owner.tabs.iter().any(|t| t.loading.saving), "保存中です");
        if matches!(op, Trash | Rename | Duplicate) {
            protect_state(&path)?;
        }
        if let Some(dest) = &dest {
            protect_state(dest)?;
            ensure!(
                !owner
                    .tabs
                    .iter()
                    .filter_map(|t| t.file.path())
                    .any(|p| p.starts_with(dest)),
                "変更先を使用中のタブがあります"
            );
        }
        let mut originals = Vec::new();
        if matches!(op, Trash | Rename) {
            for tab in &owner.tabs {
                if let Some(p) = tab.file.path().filter(|p| p.starts_with(&path)) {
                    ensure!(op != Trash, "先に対象のタブを閉じてください");
                    ensure!(
                        tab.file.document().complete(),
                        "読み込み完了後に名前を変更してください"
                    );
                    originals.push((p.to_owned(), tab.file.original_sha256()));
                }
            }
            if !originals.is_empty() {
                self.update_owner(cx, |owner, _, cx| owner.flush(false, false, cx))?;
            }
        }
        self.file_menu.as_mut().unwrap().busy = true;
        let job = cx.background_spawn(async move {
            use sha2::{Digest, Sha256};
            for (p, hash) in originals {
                folders::check_file(&p)?;
                let mut digest = Sha256::new();
                use std::io::Read;
                let mut file = std::fs::File::open(p)?;
                let mut buf = vec![0; 64 * 1024];
                loop {
                    let n = file.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    digest.update(&buf[..n]);
                }
                ensure!(
                    <[u8; 32]>::from(digest.finalize()) == hash,
                    "原本が外部で変更されています"
                );
            }
            item.execute(op, &name)
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |s, cx| {
                s.file_menu = None;
                let outcome = s.update_owner(cx, |owner, origin, cx| {
                    if let Some(id) = origin {
                        ensure!(owner.views.editing == Some(id), "操作元の窓が変わりました");
                        owner.views.editing = None;
                    }
                    owner.finish_file(op, &path, result?, origin, cx)
                });
                s.notice = outcome.unwrap_or_else(|err| err.to_string());
                s.restore_focus = true;
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }

    fn finish_file(
        &mut self,
        op: Operation,
        old: &Path,
        dest: Option<PathBuf>,
        origin: Option<u64>,
        cx: &mut Context<Self>,
    ) -> Result<String> {
        if op == Browse {
            return Ok(String::new());
        }
        self.update_window_paths(op, old, dest.as_deref(), origin, cx);
        self.workspace
            .update_paths(op, old, dest.as_deref(), origin.is_none());
        update_history(&mut self.workspace.closed, op, old, dest.as_deref());
        self.refresh_folders(cx);
        self.schedule(cx);
        let Some(path) = dest else {
            self.retry.retain(|p| !p.starts_with(old));
            return Ok("ごみ箱に移動しました".into());
        };
        let label = match op {
            Rename => {
                for tab in &mut self.tabs {
                    tab.file.follow_rename(old, &path);
                }
                for p in &mut self.retry {
                    *p = relocated(p, old, &path);
                }
                if self.find.scope == find::Scope::Tabs {
                    self.refresh_find(cx);
                }
                if self.flush(false, false, cx).is_ok() {
                    "名前を変更しました"
                } else {
                    "名前を変更しましたが復元先の更新に失敗しました。再試行します"
                }
            }
            NewFile => {
                if let Some(id) = origin {
                    self.local_tab(id, Some(path.clone()), cx)?;
                } else {
                    self.open(path.clone(), None, cx)?;
                }
                "作成しました"
            }
            Duplicate => "複製しました",
            _ => "作成しました",
        };
        Ok(format!("{}　{}", label, workspace::name(&path)))
    }
}
