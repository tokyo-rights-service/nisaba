//! A window searches its own ordered strip, while Grep validates against
//! every open session. A projection has neither paths nor original bytes.
use super::*;

// The hash was checked on a worker. Check again against the live session
// because it may have been opened, saved, edited or closed in the meantime.
fn verified_tab(
    tabs: &[Tab],
    file: &FileSession,
    version: Option<Revision>,
) -> Result<Option<usize>> {
    let existing = tabs.iter().position(|t| t.file.path() == file.path());
    ensure!(
        existing.map(|n| tabs[n].file.document().revision()) == version,
        tr!(
            "タブが変更されました。結果を選び直してください",
            "Tab changed. Select the result again.",
            "标签页已更改。请重新选择结果。",
            "탭이 바뀌었습니다. 결과를 다시 선택하세요"
        )
    );
    if let Some(n) = existing {
        ensure!(
            tabs[n].file.original_sha256() == file.original_sha256()
                && tabs[n].file.codec() == file.codec(),
            tr!(
                "保存状態が変わりました。再検索してください",
                "Save status changed. Search again.",
                "保存状态已更改。请重新搜索。",
                "저장 상태가 바뀌었습니다. 다시 검색하세요"
            )
        );
    }
    Ok(existing)
}

impl Editor {
    pub(crate) fn search_tabs<'a>(&'a self, cx: &'a App) -> Result<Vec<&'a Tab>> {
        let Some(v) = &self.projection else {
            return Ok(self.tabs.iter().filter(|t| !t.views.hidden).collect());
        };
        let owner = self.document_owner(cx)?;
        let g = owner.views.group(v.id).context(tr!(
            "窓が閉じられました",
            "Window closed",
            "窗口已关闭",
            "창이 닫혔습니다"
        ))?;
        g.items
            .iter()
            .map(|item| {
                let p = owner.views.peer(&item.input).context(tr!(
                    "表示が閉じられました",
                    "View closed",
                    "视图已关闭",
                    "보기가 닫혔습니다"
                ))?;
                let index = tab_index(&owner.tabs, p.revision).context(tr!(
                    "タブが閉じられました",
                    "Tab closed",
                    "标签页已关闭",
                    "탭이 닫혔습니다"
                ))?;
                Ok(&owner.tabs[index])
            })
            .collect()
    }

    pub(crate) fn search_root<'a>(&'a self, cx: &'a App) -> Option<&'a Path> {
        if let Some(v) = &self.projection {
            let owner = self.document_owner(cx).ok()?;
            let group = owner.views.group(v.id)?;
            return group
                .sidebar
                .read(cx)
                .workspace
                .tree
                .first_root()
                .or_else(|| {
                    let i = tab_index(&owner.tabs, self.doc().revision())?;
                    owner.tabs[i].file.path()?.parent()
                });
        }
        self.tab().file.path().and_then(Path::parent).or_else(|| {
            self.workspace
                .rows
                .iter()
                .find(|r| r.root)
                .map(|r| r.path.as_path())
        })
    }

    // Use the verified snapshot rather than reopening a file after checking
    // its hash. An existing document might be visible only in another window.
    fn grep_target(
        &mut self,
        file: FileSession,
        version: Option<Revision>,
        detached: bool,
    ) -> Result<usize> {
        let path = file.path().context(tr!(
            "ファイルの場所が不明です",
            "File location unknown",
            "文件位置未知",
            "파일 위치를 알 수 없습니다"
        ))?;
        if let Some(n) = verified_tab(&self.tabs, &file, version)? {
            return Ok(n);
        }
        if !detached {
            self.workspace.opened(path);
            self.retry.retain(|p| p != path);
        }
        let mode = Mode::for_open(path, &file);
        let mut tab = Tab::opened(file, mode);
        tab.views.hidden = detached;
        self.tabs.push(tab);
        Ok(self.tabs.len() - 1)
    }

    pub(crate) fn find_grep_target(
        &mut self,
        file: FileSession,
        version: Option<Revision>,
        cx: &mut Context<Self>,
    ) -> Result<usize> {
        if self.projection.is_none() {
            return self.grep_target(file, version, false);
        }
        self.select_window_result(cx, true, |owner| owner.grep_target(file, version, true))?;
        self.restore_focus = true;
        Ok(self.active)
    }

    pub(crate) fn find_document_target(
        &mut self,
        version: Revision,
        len: usize,
        cx: &mut Context<Self>,
    ) -> Result<usize> {
        let lookup = |s: &mut Self| {
            let index = s
                .tabs
                .iter()
                .position(|t| t.file.document().revision() == version)
                .context(tr!(
                    "原文が変わりました。再検索してください",
                    "Source changed. Search again.",
                    "源文本已更改。请重新搜索。",
                    "원문이 바뀌었습니다. 다시 검색하세요"
                ))?;
            ensure!(
                !s.tabs[index].file.is_streamed() || len <= 2 * pages::BLOCK,
                tr!(
                    "一致範囲が大きく 1 ページで選択できません",
                    "Match too large to select on one page",
                    "匹配范围过大，无法在一页中选择",
                    "일치 범위가 너무 커서 한 페이지에서 선택할 수 없습니다"
                )
            );
            Ok(index)
        };
        if self.projection.is_none() {
            return lookup(self);
        }
        self.select_window_result(cx, false, lookup)?;
        Ok(self.active)
    }

    fn select_window_result(
        &mut self,
        cx: &mut Context<Self>,
        allow_open: bool,
        resolve: impl FnOnce(&mut Self) -> Result<usize>,
    ) -> Result<()> {
        let v = self.projection.as_ref().unwrap();
        let input = v.owner.update(cx, |owner, cx| -> Result<Entity<Input>> {
            let group = owner.views.group(v.id).context(tr!(
                "窓が閉じられました",
                "Window closed",
                "窗口已关闭",
                "창이 닫혔습니다"
            ))?;
            ensure!(
                group.input() == &v.source && !group.composing(cx),
                tr!(
                    "タブが変更されたか編集中です。結果を選び直してください",
                    "Tab changed or is being edited. Select the result again.",
                    "标签页已更改或正在编辑。请重新选择结果。",
                    "탭이 바뀌었거나 편집 중입니다. 결과를 다시 선택하세요"
                )
            );
            let current = owner.views.peer(&v.source).context(tr!(
                "表示が閉じられました",
                "View closed",
                "视图已关闭",
                "보기가 닫혔습니다"
            ))?;
            let i = tab_index(&owner.tabs, current.revision).context(tr!(
                "タブが閉じられました",
                "Tab closed",
                "标签页已关闭",
                "탭이 닫혔습니다"
            ))?;
            let doc = owner.tabs[i].file.document();
            ensure!(
                current.current(doc)
                    && doc.revision() == self.doc().revision()
                    && current.page == self.tab().visible(),
                tr!(
                    "原文が変わりました。結果を選び直してください",
                    "Source changed. Select the result again.",
                    "源文本已更改。请重新选择结果。",
                    "원문이 바뀌었습니다. 결과를 다시 선택하세요"
                )
            );
            owner.ready_to_close(cx)?;
            ensure!(
                !owner.macros.recording && owner.confirm.is_none(),
                tr!(
                    "他の画面での操作を完了してください",
                    "Finish the action in the other window",
                    "请完成其他窗口中的操作",
                    "다른 창에서 작업을 완료하세요"
                )
            );
            let target = resolve(owner)?;
            if target == i {
                return Ok(v.source.clone());
            }
            let doc = owner.tabs[target].file.document();
            let group = owner.views.group(v.id).context(tr!(
                "窓が閉じられました",
                "Window closed",
                "窗口已关闭",
                "창이 닫혔습니다"
            ))?;
            let peer = group
                .items
                .iter()
                .filter_map(|item| owner.views.peer(&item.input))
                .find(|p| doc.same_document(p.revision));
            ensure!(
                peer.map_or(allow_open, |p| p.current(doc)),
                tr!(
                    "対象のタブが変わりました。再検索してください",
                    "Target tab changed. Search again.",
                    "目标标签页已更改。请重新搜索。",
                    "대상 탭이 바뀌었습니다. 다시 검색하세요"
                )
            );
            Ok(owner.attach_local(v.id, target, cx))
        })??;
        if input != self.input {
            self.bind_window_input(input, cx);
        }
        Ok(())
    }

    // select_result has already prepared the local input at this page.
    // Keep its authoritative page in sync before any input notifications.
    pub(crate) fn remember_result_page(&self, cx: &mut Context<Self>) {
        if let Some(v) = &self.projection
            && self.tab().file.is_streamed()
        {
            let _ = v.owner.update(cx, |owner, cx| {
                if let Some(p) = owner.views.peers.iter_mut().find(|p| p.input == v.source)
                    && self.doc().same_document(p.revision)
                {
                    p.page = self.tab().page.clone();
                    owner.schedule(cx);
                    cx.notify();
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{FileSession, Mode, Result, Tab, verified_tab};

    #[test]
    fn grep_reuses_hidden_sessions_and_rejects_stale_verification() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("match.txt");
        std::fs::write(&path, "\u{feff}麦\n")?;
        let file = FileSession::open(&path, None)?;
        let mut tabs = vec![Tab::blank()];
        assert_eq!(verified_tab(&tabs, &file, None)?, None);

        let mut tab = Tab::opened(FileSession::open(&path, None)?, Mode::Text);
        tab.views.hidden = true;
        let original = tab.file.document().revision();
        tabs.push(tab);
        assert!(verified_tab(&tabs, &file, None).is_err());
        assert_eq!(verified_tab(&tabs, &file, Some(original))?, Some(1));

        tabs[1].file.document_mut().replace(4..4, "穂")?;
        let edited = tabs[1].file.document().revision();
        assert!(verified_tab(&tabs, &file, Some(original)).is_err());
        assert_eq!(verified_tab(&tabs, &file, Some(edited))?, Some(1));
        std::fs::write(&path, "\u{feff}麦\n変更")?;
        let changed = FileSession::open(&path, None)?;
        assert!(verified_tab(&tabs, &changed, Some(edited)).is_err());
        tabs.pop();
        assert!(verified_tab(&tabs, &file, Some(edited)).is_err());
        Ok(())
    }
}
