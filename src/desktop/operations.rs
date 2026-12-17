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
            tr!(
                "nisaba の設定・復元記録を含む場所です",
                "This location contains nisaba settings and recovery files",
                "此位置包含 nisaba 设置和恢复记录",
                "nisaba 설정 및 복구 기록이 있는 위치입니다"
            )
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
            tr!(
                "名前の入力を確定してください",
                "Finish typing the name",
                "请确认名称输入",
                "이름 입력을 확정하세요"
            )
        );
        ensure!(
            !self.file_menu.as_ref().is_some_and(|m| m.busy),
            tr!(
                "ファイル操作中です",
                "File operation in progress",
                "正在操作文件",
                "파일 작업 중입니다"
            )
        );
        self.notice.clear();
        match action {
            Action::Current => {
                let path = self
                    .current_path(cx)
                    .context(tr!(
                        "保存済みのファイルを選択してください",
                        "Select a saved file",
                        "请选择已保存的文件",
                        "저장된 파일을 선택하세요"
                    ))?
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
                    tr!(
                        "保存中です",
                        "Saving in progress",
                        "正在保存",
                        "저장 중입니다"
                    )
                );
                self.remember_selection(cx);
                ensure!(
                    path.to_str()
                        .is_some_and(|s| !s.chars().any(char::is_control)),
                    tr!(
                        "正確に表示できないパスの操作を中止しました",
                        "Operation canceled because the path cannot be displayed accurately",
                        "无法准确显示路径，已取消操作",
                        "경로를 정확히 표시할 수 없어 작업을 취소했습니다"
                    )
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
                let menu = self.file_menu.as_ref().context(tr!(
                    "項目を選択してください",
                    "Select an item",
                    "请选择项目",
                    "항목을 선택하세요"
                ))?;
                #[cfg(windows)]
                let path = dunce::simplified(&menu.path);
                #[cfg(not(windows))]
                let path = &menu.path;
                cx.write_to_clipboard(ClipboardItem::new_string(
                    path.to_str()
                        .context(tr!(
                            "パスを文字列に変換できません",
                            "Cannot convert the path to text",
                            "无法将路径转换为文本",
                            "경로를 텍스트로 변환할 수 없습니다"
                        ))?
                        .to_owned(),
                ));
                self.file_menu = None;
                self.notice = tr!(
                    "フルパスをコピーしました",
                    "Full path copied",
                    "已复制完整路径",
                    "전체 경로를 복사했습니다"
                )
                .into();
            }
            Action::Choose(op) => {
                let menu = self.file_menu.as_mut().context(tr!(
                    "項目を選択してください",
                    "Select an item",
                    "请选择项目",
                    "항목을 선택하세요"
                ))?;
                menu.operation = Some(op);
                if op == Browse {
                    return self.execute_file(cx);
                }
                if menu.naming() {
                    let name = match op {
                        Rename => workspace::name(&menu.path),
                        Duplicate => trf!(
                            "コピー - {}",
                            "Copy - {}",
                            "副本 - {}",
                            "복사본 - {}",
                            workspace::name(&menu.path)
                        ),
                        NewFolder => {
                            tr!("新しいフォルダ", "New folder", "新建文件夹", "새 폴더").into()
                        }
                        _ => tr!(
                            "新規メモ.txt",
                            "New note.txt",
                            "新建笔记.txt",
                            "새 메모.txt"
                        )
                        .into(),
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
        let menu = self.file_menu.as_ref().context(tr!(
            "項目を選択してください",
            "Select an item",
            "请选择项目",
            "항목을 선택하세요"
        ))?;
        let op = menu.operation.context(tr!(
            "操作を選択してください",
            "Select an action",
            "请选择操作",
            "작업을 선택하세요"
        ))?;
        let path = menu.path.clone();
        let item = menu.target.clone();
        let name = self.file_name.read(cx).text().to_owned();
        let dest = item.destination(op, &name)?;
        let owner = self.document_owner(cx)?;
        ensure!(
            !owner.tabs.iter().any(|t| t.loading.saving),
            tr!(
                "保存中です",
                "Saving in progress",
                "正在保存",
                "저장 중입니다"
            )
        );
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
                tr!(
                    "変更先を使用中のタブがあります",
                    "Another tab is using the destination",
                    "其他标签页正在使用目标位置",
                    "다른 탭에서 대상 위치를 사용 중입니다"
                )
            );
        }
        let mut originals = Vec::new();
        if matches!(op, Trash | Rename) {
            for tab in &owner.tabs {
                if let Some(p) = tab.file.path().filter(|p| p.starts_with(&path)) {
                    ensure!(
                        op != Trash,
                        tr!(
                            "先に対象のタブを閉じてください",
                            "Close the affected tabs first",
                            "请先关闭相关标签页",
                            "먼저 해당 탭을 닫으세요"
                        )
                    );
                    ensure!(
                        tab.file.document().complete(),
                        tr!(
                            "読み込み完了後に名前を変更してください",
                            "Wait for loading to finish before renaming",
                            "请在加载完成后重命名",
                            "불러온 후 이름을 바꾸세요"
                        )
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
                    tr!(
                        "原本が外部で変更されています",
                        "The original file changed outside nisaba",
                        "原文件已在外部更改",
                        "외부에서 원본을 변경했습니다"
                    )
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
                        ensure!(
                            owner.views.editing == Some(id),
                            tr!(
                                "操作元の窓が変わりました",
                                "The originating window changed",
                                "发起操作的窗口已更改",
                                "작업을 시작한 창이 변경되었습니다"
                            )
                        );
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
            return Ok(tr!(
                "ごみ箱に移動しました",
                "Moved to trash",
                "已移至回收站",
                "휴지통으로 이동했습니다"
            )
            .into());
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
                    tr!(
                        "名前を変更しました",
                        "Renamed",
                        "已重命名",
                        "이름을 변경했습니다"
                    )
                } else {
                    tr!(
                        "名前を変更しましたが復元先の更新に失敗しました。再試行します",
                        "Renamed. Could not update the recovery path. Retrying…",
                        "已重命名。恢复路径更新失败，将重试",
                        "이름을 변경했습니다. 복구 경로 업데이트 실패로 다시 시도합니다"
                    )
                }
            }
            NewFile => {
                if let Some(id) = origin {
                    self.local_tab(id, Some(path.clone()), cx)?;
                } else {
                    self.open(path.clone(), None, cx)?;
                }
                tr!("作成しました", "Created", "已创建", "만들었습니다")
            }
            Duplicate => tr!("複製しました", "Duplicated", "已创建副本", "복제했습니다"),
            _ => tr!("作成しました", "Created", "已创建", "만들었습니다"),
        };
        Ok(format!("{}　{}", label, workspace::name(&path)))
    }
}
