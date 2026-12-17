//! Model and commands for the source search bar. No filesystem writes.
use super::*;
use find_scan::{Job, LIMIT, Matches, Row, Snapshot, Source};
use nisaba::search::{Column, Hit, Options, Query, edits_in_column};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    Document,
    Selection,
    Column,
    Tabs,
    Folder,
}
impl Scope {
    pub fn local(self) -> bool {
        matches!(self, Self::Document | Self::Selection | Self::Column)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Pattern,
    Value,
    Column,
    Directory,
    Mask,
}

#[derive(Clone, Copy)]
pub enum Flag {
    Case,
    Word,
    Regex,
    Width,
    Kana,
    Compose,
    Escapes,
    Recursive,
}

#[derive(Clone, Copy)]
pub enum Action {
    Open(Scope, bool),
    Close,
    Scope(Scope),
    Toggle(Flag),
    ReplaceMode,
    Run,
    Stop,
    Step(bool),
    Go(usize),
    Apply(bool),
    ChooseFolder,
    Results,
    History,
    Recall(usize),
    Clear,
    Focus(Field),
}

#[derive(Clone, PartialEq, Eq)]
pub struct Past {
    pub pattern: String,
    pub value: Option<String>,
    options: Options,
}

pub struct Find {
    pub visible: bool,
    pub replace: bool,
    pub scope: Scope,
    pub options: Options,
    pub recursive: bool,
    pub pattern: Entity<Input>,
    pub value: Entity<Input>,
    pub column: Entity<Input>,
    pub directory: Entity<Input>,
    pub mask: Entity<Input>,
    pub results: Matches,
    pub current: Option<usize>,
    pub status: String,
    pub expanded: bool,
    pub scroll: UniformListScrollHandle,
    pub remember_history: bool,
    pub history: Vec<Past>,
    pub history_visible: bool,
    pub confirm: bool,
    anchor: Option<(Revision, Range<usize>)>,
    cancel: Arc<AtomicBool>,
    task: Option<Task<()>>,
    queued: Option<bool>,
    navigating: bool,
    // Rebuild an all-tabs query only when a member, its order, label or
    // contents change. Selecting a result must not cancel the next F3.
    tab_set: Vec<(Revision, String, bool)>,
    highlighted: Option<(Revision, Range<usize>)>,
    // Never insert twice at a zero-width match just shifted by replacement.
    skip_boundary: Option<usize>,
}
impl Find {
    pub fn new(cx: &mut Context<Editor>) -> Self {
        let mut field = |text: &str| {
            let widget = cx.new(Input::filter);
            widget.update(cx, |w, cx| {
                w.set(text.into(), ViewState::select(0, text.len()), cx)
            });
            cx.subscribe(&widget, |s, _, &Changed, cx| {
                s.update_find(false, cx);
                cx.notify();
            })
            .detach();
            widget
        };
        Self {
            visible: false,
            replace: false,
            scope: Scope::Document,
            options: Options::default(),
            recursive: true,
            pattern: field(""),
            value: field(""),
            column: field("1"),
            directory: field(""),
            mask: field("*"),
            results: Matches::default(),
            current: None,
            status: String::new(),
            expanded: false,
            scroll: Default::default(),
            remember_history: true,
            history: vec![],
            history_visible: false,
            confirm: false,
            anchor: None,
            cancel: Default::default(),
            task: None,
            queued: None,
            navigating: false,
            tab_set: Vec::new(),
            highlighted: None,
            skip_boundary: None,
        }
    }
    pub fn field(&self, f: Field) -> &Entity<Input> {
        match f {
            Field::Pattern => &self.pattern,
            Field::Value => &self.value,
            Field::Column => &self.column,
            Field::Directory => &self.directory,
            Field::Mask => &self.mask,
        }
    }
    pub fn fields(&self) -> Vec<Field> {
        let mut fields = vec![Field::Pattern];
        if self.replace {
            fields.push(Field::Value);
        }
        match self.scope {
            Scope::Column => fields.push(Field::Column),
            Scope::Folder => fields.extend([Field::Directory, Field::Mask]),
            _ => {}
        }
        fields
    }
    pub fn composing(&self, cx: &App) -> bool {
        self.visible
            && self
                .fields()
                .iter()
                .any(|f| self.field(*f).read(cx).composing())
    }
    pub fn busy(&self) -> bool {
        self.task.is_some()
    }
    pub fn focus(&self, f: Field, select: bool, win: &mut Window, cx: &mut Context<Editor>) {
        self.field(f).update(cx, |w, cx| {
            if select {
                w.select_match(0..w.text().len(), cx);
            }
            w.focus(win, cx)
        });
    }
    fn set(&self, f: Field, text: String, cx: &mut Context<Editor>) {
        self.field(f).update(cx, |w, cx| {
            let end = text.len();
            w.set(text, ViewState::select(0, end), cx);
        });
    }
    pub fn invalidate(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.task = None;
        self.queued = None;
        self.skip_boundary = None;
        self.current = None;
        self.confirm = false;
        self.history_visible = false;
        self.status.clear();
        self.results = Matches::default();
        self.highlighted = None;
        self.scroll = Default::default();
    }
    fn remember(&mut self, cx: &App) {
        if !self.remember_history {
            return;
        }
        let pattern = self.pattern.read(cx).text().to_owned();
        if pattern.is_empty() {
            return;
        }
        let item = Past {
            pattern,
            value: self.replace.then(|| self.value.read(cx).text().to_owned()),
            options: self.options.clone(),
        };
        self.history.retain(|p| p != &item);
        self.history.insert(0, item);
        self.history.truncate(12);
    }
    fn col(&self, cx: &App) -> Result<usize> {
        self.column
            .read(cx)
            .text()
            .trim()
            .parse::<usize>()
            .ok()
            .filter(|&n| n > 0 && n < usize::MAX)
            .map(|n| n - 1)
            .context(tr!(
                "列番号は 1 以上で指定してください",
                "Enter a column number of 1 or more",
                "请输入不小于 1 的列号",
                "열 번호는 1 이상으로 지정하세요"
            ))
    }
    pub fn selected(&self) -> Option<&Row> {
        self.current.and_then(|i| self.results.rows.get(i))
    }
    pub fn step(&self, forward: bool, version: Revision, at: usize) -> Option<usize> {
        let rows = &self.results.rows;
        if rows.is_empty() {
            return None;
        }
        let last = rows.len() - 1;
        if let Some(i) = self.current {
            if forward && i == last && rows[i].empty_match() {
                return None;
            }
            return Some(if forward {
                (i + 1) % rows.len()
            } else {
                i.checked_sub(1).unwrap_or(last)
            });
        }
        if forward && self.skip_boundary == Some(at) {
            return rows.iter().position(|row|matches!(row,Row::Document{version:v,hit,..} if *v==version && hit.range.start>at));
        }
        let candidate = |row: &Row| {
            matches!(row,Row::Document{version:v,hit,..} if *v==version &&
            if forward {hit.range.start>=at} else {hit.range.start<at})
        };
        Some(if forward {
            rows.iter().position(candidate).unwrap_or(0)
        } else {
            rows.iter().rposition(candidate).unwrap_or(last)
        })
    }
}
impl Drop for Find {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Editor {
    fn capture_selection(&mut self, cx: &App) {
        let state = self.tab().absolute(self.input.read(cx).state());
        let span = state.head.min(state.anchor)..state.head.max(state.anchor);
        self.find.anchor = (!span.is_empty() && self.input.read(cx).plain_selection())
            .then_some((self.doc().revision(), span));
    }

    fn column_spec(&self, cx: &App) -> Result<Column> {
        Ok(Column {
            delimiter: self.tab().mode.delimiter(),
            simple: self.tab().simple,
            column: self.find.col(cx)?,
        })
    }

    fn build_job(&self, cx: &App) -> Result<Job> {
        let f = &self.find;
        let source = if f.scope == Scope::Folder {
            let dir = f.directory.read(cx).text();
            ensure!(
                !dir.trim().is_empty(),
                tr!(
                    "フォルダを指定してください",
                    "Choose a folder",
                    "请指定文件夹",
                    "폴더를 지정하세요"
                )
            );
            Source::Folder {
                path: PathBuf::from(dir),
                pattern: f.mask.read(cx).text().into(),
                recursive: f.recursive,
            }
        } else {
            let selection = if f.scope == Scope::Selection {
                let (version, range) = f.anchor.as_ref().context(tr!(
                    "原文で通常の範囲を1つ選び、もう一度「選択内」を押してください",
                    "Select one continuous range in the source and press Selection again",
                    "请在源文本中选择一个连续范围，再次点击“选区”",
                    "원문에서 연속된 범위 하나를 선택하고 ‘선택 영역’을 다시 누르세요"
                ))?;
                ensure!(
                    *version == self.doc().revision(),
                    tr!(
                        "対象が変わりました。範囲を選び直してください",
                        "Target changed. Select the range again.",
                        "目标已更改。请重新选择范围。",
                        "대상이 바뀌었습니다. 범위를 다시 선택하세요"
                    )
                );
                Some(range.clone())
            } else {
                None
            };
            let column = if f.scope == Scope::Column {
                ensure!(
                    matches!(self.tab().mode, Mode::Csv | Mode::Tsv),
                    tr!(
                        "CSV または TSV 表示で列を選べます",
                        "Choose a column in CSV or TSV view",
                        "可在 CSV 或 TSV 视图中选择列",
                        "CSV나 TSV 보기에서 열을 선택할 수 있습니다"
                    )
                );
                ensure!(
                    self.doc().complete(),
                    tr!(
                        "指定列の検索は読み込み完了後に利用できます",
                        "Column search is available after loading",
                        "加载完成后可搜索指定列",
                        "불러오기가 끝나면 지정한 열에서 검색할 수 있습니다"
                    )
                );
                Some(self.column_spec(cx)?)
            } else {
                None
            };
            let snapshots = self
                .search_tabs(cx)?
                .into_iter()
                .enumerate()
                .filter(|(_, tab)| {
                    f.scope == Scope::Tabs
                        || tab.file.document().same_document(self.doc().revision())
                })
                .map(|(i, tab)| {
                    // Local Replace can enqueue a scan before the owner has
                    // committed its new revision. Use the projected text then.
                    let data = if f.scope.local() { self.tab() } else { tab };
                    Snapshot::capture(data, i + 1, tab.title_data())
                })
                .collect();
            Source::Docs {
                snapshots,
                selection,
                column,
            }
        };
        Ok(Job {
            source,
            pattern: f.pattern.read(cx).text().into(),
            options: f.options.clone(),
            replacement: f.replace.then(|| f.value.read(cx).text().into()),
        })
    }

    pub fn hide_find(&mut self, cx: &mut Context<Self>) {
        self.find.invalidate();
        self.find.visible = false;
        self.input.update(cx, |w, cx| w.highlights(vec![], cx));
    }
    pub fn refresh_find(&mut self, cx: &mut Context<Self>) {
        if self.find.visible && !self.find.navigating && self.find.scope != Scope::Folder {
            self.update_find(false, cx);
        }
    }

    fn tab_set(&self, cx: &App) -> Vec<(Revision, String, bool)> {
        self.search_tabs(cx)
            .unwrap_or_default()
            .into_iter()
            .map(|tab| {
                let doc = tab.file.document();
                (doc.revision(), tab.title(), doc.dirty())
            })
            .collect()
    }

    pub fn refresh_tab_search(&mut self, cx: &mut Context<Self>) {
        if !self.find.visible || self.find.scope != Scope::Tabs || self.find.navigating {
            return;
        }
        if self.find.tab_set != self.tab_set(cx) {
            self.refresh_find(cx);
        } else if self.find.highlighted.as_ref()
            != Some(&(self.doc().revision(), self.tab().visible()))
        {
            self.highlight_find(cx);
        }
    }

    fn update_find(&mut self, explicit: bool, cx: &mut Context<Self>) {
        if !self.find.visible {
            return;
        }
        self.find.invalidate();
        self.input.update(cx, |w, cx| w.highlights(vec![], cx));
        if self.projection.is_some() && self.find.scope == Scope::Tabs {
            self.find.tab_set = self.tab_set(cx);
        }
        if self.find.pattern.read(cx).text().is_empty() {
            self.find.status = tr!(
                "検索語を入力してください",
                "Enter a search term",
                "请输入搜索词",
                "검색어를 입력하세요"
            )
            .into();
            return;
        }
        if !explicit && self.find.scope == Scope::Folder {
            self.find.status = tr!(
                "「実行」で保存済みファイルを検索",
                "Press Run to search saved files",
                "点击“执行”搜索已保存的文件",
                "‘실행’을 눌러 저장된 파일 검색"
            )
            .into();
            return;
        }
        let job = match self.build_job(cx) {
            Ok(job) => job,
            Err(e) => {
                self.find.status = e.to_string();
                return;
            }
        };
        let stop = Arc::new(AtomicBool::new(false));
        self.find.cancel = stop.clone();
        let delay = cx
            .background_executor()
            .timer(Duration::from_millis(if explicit { 0 } else { 150 }));
        self.find.task = Some(cx.spawn(async move |this, cx| {
            delay.await;
            let flag = stop.clone();
            let result = cx.background_spawn(async move { job.run(&flag) }).await;
            let _ = this.update(cx, |s, cx| {
                if stop.load(Ordering::Relaxed) || !Arc::ptr_eq(&stop, &s.find.cancel) {
                    return;
                }
                s.find.task = None;
                match result {
                    Ok(results) => {
                        s.find.results = results;
                        s.highlight_find(cx);
                        if let Some(forward) = s.find.queued.take()
                            && s.ready_to_close(cx).is_ok()
                            && s.confirm.is_none()
                            && let Err(e) = s.step_find(forward, cx)
                        {
                            s.find.status = e.to_string();
                        }
                    }
                    Err(e) => s.find.status = format!("{e:#}").replace(['\r', '\n'], " "),
                }
                cx.notify();
            });
        }));
    }

    fn highlight_find(&mut self, cx: &mut Context<Self>) {
        let version = self.doc().revision();
        let page = self.tab().visible();
        self.find.highlighted = Some((version, page.clone()));
        let ranges = self
            .find
            .results
            .rows
            .iter()
            .filter_map(|row| {
                let Row::Document {
                    version: v, hit, ..
                } = row
                else {
                    return None;
                };
                if *v != version || hit.range.end < page.start || hit.range.start > page.end {
                    return None;
                }
                Some(
                    hit.range.start.saturating_sub(page.start)
                        ..hit.range.end.min(page.end) - page.start,
                )
            })
            .collect();
        self.input.update(cx, |w, cx| w.highlights(ranges, cx));
    }

    fn macro_query(&self, cx: &App) -> Result<nisaba::macros::Search> {
        let column = match self.find.scope {
            Scope::Document => None,
            Scope::Column => {
                ensure!(
                    !self.tab().simple,
                    tr!(
                        "単純区切りの列操作は記録できません",
                        "Cannot record column operations with simple delimiters",
                        "无法录制简单分隔模式下的列操作",
                        "단순 구분 모드에서는 열 작업을 기록할 수 없습니다"
                    )
                );
                Some((self.tab().mode.delimiter(), self.find.col(cx)?))
            }
            _ => anyhow::bail!(tr!(
                "記録中は文書または指定列を選んでください",
                "Select Document or Column while recording",
                "录制时请选择“文档”或“指定列”",
                "기록 중에는 ‘문서’ 또는 ‘열 지정’을 선택하세요"
            )),
        };
        Ok(nisaba::macros::Search {
            pattern: self.find.pattern.read(cx).text().into(),
            options: self.find.options.clone(),
            column,
        })
    }

    fn step_find(&mut self, forward: bool, cx: &mut Context<Self>) -> Result<()> {
        self.find.remember(cx);
        if self.find.busy() {
            self.find.queued = Some(forward);
            return Ok(());
        }
        if self.find.scope != Scope::Folder && !self.current_match_selected(cx) {
            self.find.current = None;
        }
        let pos = self.tab().absolute(self.input.read(cx).state());
        let next = if self.macros.recording {
            let cursor = nisaba::macros::Cursor {
                anchor: pos.anchor,
                head: pos.head,
            };
            let skip = self.find.current.is_some() || self.find.skip_boundary == Some(pos.head);
            let ok = |r: &Row| matches!(r,Row::Document{hit,..} if nisaba::macros::eligible(&hit.range,cursor,forward,skip));
            let rows = &self.find.results.rows;
            if forward {
                rows.iter().position(ok)
            } else {
                rows.iter().rposition(ok)
            }
        } else {
            self.find.step(forward, self.doc().revision(), pos.head)
        };
        if let Some(i) = next {
            let query = self
                .macros
                .recording
                .then(|| self.macro_query(cx))
                .transpose()?;
            self.goto_find(i, cx)?;
            if let Some(query) = query {
                self.capture_step(nisaba::macros::Step::Find { query, forward }, cx);
            }
        } else if !self.find.results.rows.is_empty() {
            anyhow::bail!(tr!(
                "検索方向に一致はありません",
                "No matches in this direction",
                "此方向没有匹配项",
                "이 방향에 일치하는 항목이 없습니다"
            ));
        }
        Ok(())
    }

    fn goto_find(&mut self, i: usize, cx: &mut Context<Self>) -> Result<()> {
        match self.find.results.rows.get(i).context(tr!(
            "再検索してください",
            "Search again",
            "请重新搜索",
            "다시 검색하세요"
        ))? {
            Row::Document { version, hit, .. } => {
                let range = hit.range.clone();
                let version = *version;
                self.find.navigating = true;
                let target = self.find_document_target(version, range.len(), cx);
                self.find.navigating = false;
                let index = target.inspect_err(|_| self.refresh_find(cx))?;
                self.select_result(i, index, range, cx);
            }
            Row::File(entry) => self.verify_result(i, entry.clone(), cx)?,
        }
        Ok(())
    }

    fn verify_result(
        &mut self,
        i: usize,
        entry: grep::Entry,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let active = self.doc().revision();
        let input = self.input.clone();
        let page = self.tab().visible();
        let cursor = self.input.read(cx).state();
        let open = self
            .document_owner(cx)?
            .tabs
            .iter()
            .find(|t| t.file.path() == Some(&entry.path));
        let version = open.map(|t| t.file.document().revision());
        let dirty = if let Some(tab) = open {
            ensure!(
                tab.file.original_sha256() == entry.hash && tab.file.codec() == entry.codec,
                tr!(
                    "開いている原文と保存済みファイルが異なります。全タブで検索してください",
                    "The source differs from the saved file. Search All tabs.",
                    "源文本与已保存的文件不同。请搜索所有标签页。",
                    "원문과 저장된 파일이 다릅니다. 모든 탭에서 검색하세요"
                )
            );
            let doc = tab.file.document();
            ensure!(
                doc.buffer().len() <= 8 * 1024 * 1024,
                tr!(
                    "開いた文書が大きいため全タブで検索してください",
                    "This document is large. Search All tabs.",
                    "文档较大。请搜索所有标签页。",
                    "문서가 큽니다. 모든 탭에서 검색하세요"
                )
            );
            doc.dirty().then(|| doc.buffer().clone())
        } else {
            None
        };
        let pattern = self.find.pattern.read(cx).text().to_owned();
        let options = self.find.options.clone();
        self.find.cancel.store(true, Ordering::Relaxed);
        let token = Arc::new(AtomicBool::new(false));
        self.find.cancel = token.clone();
        self.find.task = Some(cx.spawn(async move |this, cx| {
            let stop = token.clone();
            let range = entry.range.clone();
            let checked = cx
                .background_spawn(async move {
                    session::check_destination(&entry.path)?;
                    let file = grep::verify(&entry)?;
                    if let Some(buffer) = dirty {
                        let query = Query::new(&pattern, options)?;
                        let found = query.scan(&buffer.text(), None, LIMIT, &stop)?;
                        ensure!(
                            found.iter().any(|h| h.range == entry.range),
                            tr!("未保存の変更で一致位置が変わりました。全タブで検索してください", "Unsaved edits moved the match. Search All tabs.", "未保存的更改移动了匹配位置。请搜索所有标签页。", "저장하지 않은 변경으로 일치 항목의 위치가 바뀌었습니다. 모든 탭에서 검색하세요")
                        );
                    }
                    Ok::<_, anyhow::Error>(file)
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if token.load(Ordering::Relaxed) || !Arc::ptr_eq(&token, &s.find.cancel) {
                    return;
                }
                s.find.task = None;
                let result = checked.and_then(|file| {
                    s.ready_to_close(cx)?;
                    let now = s.input.read(cx).state();
                    ensure!(
                        s.confirm.is_none()
                            && s.input == input
                            && s.doc().revision() == active
                            && s.tab().visible() == page
                            && cursor.head == now.head
                            && cursor.anchor == now.anchor,
                        tr!("移動を中止しました。結果を選び直してください", "Navigation canceled. Select the result again.", "已取消跳转。请重新选择结果。", "이동을 취소했습니다. 결과를 다시 선택하세요")
                    );
                    s.find.navigating = true;
                    let target = s.find_grep_target(file, version, cx);
                    s.find.navigating = false;
                    let index = target?;
                    s.select_result(i, index, range, cx);
                    Ok(())
                });
                if let Err(e) = result {
                    s.find.status = e.to_string();
                }
                cx.notify();
            });
        }));
        Ok(())
    }

    fn select_result(
        &mut self,
        i: usize,
        index: usize,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) {
        self.remember_selection(cx);
        let switch = self.active != index;
        self.active = index;
        if self.tree_only() {
            self.tab_mut().tree.layout = tree::Layout::Split;
        }
        if self.table_only() {
            self.tab_mut().table_layout = TableLayout::Split;
        }
        if self.preview_only() {
            self.tab_mut().md.layout = md::Layout::Split;
            if !switch {
                self.refresh_preview(cx);
            }
        }
        self.tab_mut().selection = ViewState::select(range.start, range.end);
        let page = self.tab().visible();
        if switch || range.start < page.start || range.end > page.end {
            if self.tab().file.is_streamed() {
                // Keep both ends selectable even across a normal page edge.
                self.tab_mut().page = 0..0;
                self.tab_mut().prepare();
                if self.tab().visible().start > range.start && range.len() <= 2 * pages::BLOCK {
                    self.tab_mut().page = range.clone();
                    self.tab_mut().selection = ViewState::select(range.start, range.end);
                }
            }
            self.find.navigating = true;
            self.sync(cx);
            self.find.navigating = false;
            self.remember_result_page(cx);
            self.highlight_find(cx);
        } else {
            self.input.update(cx, |w, cx| {
                w.select_match(range.start - page.start..range.end - page.start, cx)
            });
        }
        if self.projection.is_some()
            && self.find.highlighted.as_ref()
                != Some(&(self.doc().revision(), self.tab().visible()))
        {
            self.highlight_find(cx);
        }
        self.find.status.clear();
        self.find.skip_boundary = None;
        self.find.current = Some(i);
        self.find.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        self.schedule(cx);
    }

    fn current_match_selected(&self, cx: &App) -> bool {
        let Some(Row::Document { version, hit, .. }) = self.find.selected() else {
            return false;
        };
        let selection = self.tab().absolute(self.input.read(cx).state());
        *version == self.doc().revision()
            && selection.anchor == hit.range.start
            && selection.head == hit.range.end
            && self.input.read(cx).plain_selection()
    }
    fn apply_find(&mut self, all: bool, cx: &mut Context<Self>) -> Result<()> {
        ensure!(
            self.find.replace && self.find.scope.local() && !self.find.busy(),
            tr!(
                "検索結果を確認してください",
                "Check the search results",
                "请检查搜索结果",
                "검색 결과를 확인하세요"
            )
        );
        ensure!(
            self.doc().complete(),
            tr!(
                "読み込み完了後に置換してください",
                "Wait for loading to finish before replacing",
                "请在加载完成后再替换",
                "불러오기가 끝나면 바꾸세요"
            )
        );
        let rows = &self.find.results.rows;
        ensure!(
            !rows.is_empty(),
            tr!(
                "置換できる一致がありません",
                "No matches can be replaced",
                "没有可替换的匹配项",
                "바꿀 수 있는 항목이 없습니다"
            )
        );
        if all {
            ensure!(
                !self.find.results.partial(),
                tr!(
                    "検索が未完了のため全置換できません",
                    "Finish searching before replacing all",
                    "搜索尚未完成，无法全部替换",
                    "검색이 끝나지 않아 모두 바꿀 수 없습니다"
                )
            );
            if !self.find.confirm {
                self.find.confirm = true;
                return Ok(());
            }
        } else if !self.current_match_selected(cx) {
            self.step_find(true, cx)?;
            ensure!(
                self.find.current.is_some(),
                tr!(
                    "置換する一致がありません",
                    "No match to replace",
                    "没有要替换的匹配项",
                    "바꿀 항목이 없습니다"
                )
            );
            self.find.status = tr!(
                "一致を選択しました。「1件置換」で確定",
                "Match selected. Press Replace one to confirm.",
                "已选中匹配项。点击“替换一处”确认。",
                "일치 항목을 선택했습니다. ‘하나 바꾸기’를 눌러 확인하세요"
            )
            .into();
            return Ok(());
        }
        let index = self.find.current.unwrap_or(0);
        let version = self.doc().revision();
        let hits = rows
            .iter()
            .enumerate()
            .filter(|(i, _)| all || *i == index)
            .map(|(_, row)| {
                let Row::Document {
                    version: v, hit, ..
                } = row
                else {
                    anyhow::bail!(tr!(
                        "文書内で置換してください",
                        "Replace within a document",
                        "请在文档内替换",
                        "문서 내에서 바꾸세요"
                    ))
                };
                ensure!(
                    *v == version && !hit.ambiguous,
                    tr!(
                        "原文または一致範囲を確認してください",
                        "Check the source or matched range",
                        "请检查源文本或匹配范围",
                        "원문 또는 일치 범위를 확인하세요"
                    )
                );
                Ok(hit.clone())
            })
            .collect::<Result<Vec<Hit>>>()?;
        let count = hits.len();
        let zero = !all && hits[0].range.is_empty();
        let mut column_after = None;
        let edits = if self.find.scope == Scope::Column {
            let edits = edits_in_column(&self.doc().text(), self.column_spec(cx)?, &hits)?;
            // Re-quoting rewrites the whole field. Resume inside it, after
            // the actual insertion and any newly doubled quotes.
            if !all && let Some((span, encoded)) = edits.first() {
                let added_quote = !self.tab().simple
                    && encoded.starts_with('"')
                    && self.doc().buffer().byte(span.start) != Some(b'"');
                let value = hits[0].replacement.as_deref().context(tr!(
                    "置換内容が不明です",
                    "Replacement text is unknown",
                    "无法确定替换文本",
                    "바꿀 내용을 확인할 수 없습니다"
                ))?;
                let prefix = if added_quote {
                    1 + self
                        .doc()
                        .buffer()
                        .slice(span.start..hits[0].range.start)?
                        .text()
                        .matches('"')
                        .count()
                } else {
                    0
                };
                let doubled = if self.tab().simple {
                    0
                } else {
                    value.matches('"').count()
                };
                column_after = Some(hits[0].range.start + prefix + value.len() + doubled);
            }
            edits
        } else {
            hits.into_iter()
                .map(|h| {
                    Ok((
                        h.range,
                        h.replacement.context(tr!(
                            "置換内容が不明です",
                            "Replacement text is unknown",
                            "无法确定替换文本",
                            "바꿀 내용을 확인할 수 없습니다"
                        ))?,
                    ))
                })
                .collect::<Result<Vec<_>>>()?
        };
        let (first, value) = edits.first().context(tr!(
            "置換対象がありません",
            "Nothing to replace",
            "没有替换目标",
            "바꿀 대상이 없습니다"
        ))?;
        let after = column_after.unwrap_or(first.start + value.len());
        let old_len = self.doc().buffer().len();
        let step = if self.macros.recording {
            Some(nisaba::macros::Step::Replace {
                query: self.macro_query(cx)?,
                value: self.find.value.read(cx).text().into(),
                all,
            })
        } else {
            None
        };
        self.doc_mut().apply(version, edits)?;
        if let Some(step) = step {
            self.capture_step(step, cx);
        }
        if self.find.scope == Scope::Selection
            && let Some((_, span)) = self.find.anchor.take()
        {
            let end = self.doc().buffer().len() - (old_len - span.end);
            self.find.anchor = Some((self.doc().revision(), span.start..end));
        }
        self.tab_mut().selection = ViewState::select(after, after);
        if self.tab().file.is_streamed() {
            self.tab_mut().loading.index.invalidate(0);
            self.tab_mut().page = 0..0;
        }
        self.find.remember(cx);
        self.sync(cx);
        self.schedule(cx);
        self.find.skip_boundary = zero.then_some(after);
        self.notice = trf!(
            "{count} 件を置換しました",
            "Replaced {count} matches",
            "已替换 {count} 处",
            "{count}개를 바꿨습니다"
        );
        Ok(())
    }
    fn pick_directory(&mut self, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let result = prompt.await;
            let _ = this.update(cx, |s, cx| {
                if !s.find.visible || s.find.scope != Scope::Folder || s.find.composing(cx) {
                    return;
                }
                match result {
                    Ok(Ok(Some(paths))) if !paths.is_empty() => {
                        if let Some(name) = paths[0].to_str() {
                            s.find.set(Field::Directory, name.into(), cx);
                            s.update_find(false, cx);
                        } else {
                            s.find.status = tr!(
                                "フォルダ名を表示できません",
                                "Cannot display the folder name",
                                "无法显示文件夹名称",
                                "폴더 이름을 표시할 수 없습니다"
                            )
                            .into();
                        }
                    }
                    Ok(Ok(_)) => {}
                    _ => {
                        s.find.status = tr!(
                            "フォルダを直接入力してください",
                            "Enter the folder path directly",
                            "请直接输入文件夹路径",
                            "폴더 경로를 직접 입력하세요"
                        )
                        .into()
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn default_root(&mut self, cx: &mut Context<Self>) {
        if !self.find.directory.read(cx).text().is_empty() {
            return;
        }
        if let Some(path) = self.search_root(cx) {
            #[cfg(windows)]
            let path = dunce::simplified(path);
            if let Some(dir) = path.to_str() {
                self.find.set(Field::Directory, dir.into(), cx);
            }
        }
    }

    pub fn find_action(
        &mut self,
        cmd: Action,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.ready_to_close(cx)?;
        if self.macros.recording {
            ensure!(
                !matches!(
                    cmd,
                    Action::Open(Scope::Folder, ..)
                        | Action::Scope(Scope::Folder | Scope::Selection | Scope::Tabs)
                ),
                tr!(
                    "記録中は文書または指定列を選んでください",
                    "Select Document or Column while recording",
                    "录制时请选择“文档”或“指定列”",
                    "기록 중에는 ‘문서’ 또는 ‘열 지정’을 선택하세요"
                )
            );
            ensure!(
                !matches!(cmd, Action::Go(_)),
                tr!(
                    "記録中は前・次で移動してください",
                    "Use Prev or Next while recording",
                    "录制时请使用“上一处”或“下一处”移动",
                    "기록 중에는 ‘이전’과 ‘다음’으로 이동하세요"
                )
            );
        }
        if !matches!(cmd, Action::Open(..)) && !self.find.visible {
            return Ok(());
        }
        self.confirm = None;
        self.notice.clear();
        let mut focus = self
            .find
            .fields()
            .into_iter()
            .find(|f| self.find.field(*f).read(cx).focused(win))
            .unwrap_or(Field::Pattern);
        let mut select = false;
        let mut update = false;
        if !matches!(cmd, Action::Apply(true)) {
            self.find.confirm = false;
        }
        match cmd {
            Action::Open(scope, replace) => {
                if !self.find.visible || self.input.read(cx).focused(win) {
                    self.capture_selection(cx);
                    if let Some((_, r)) = &self.find.anchor
                        && r.len() <= 1024
                    {
                        let text = self.doc().buffer().slice(r.clone())?.text();
                        if !text.contains(['\r', '\n', '\t']) {
                            self.find.set(Field::Pattern, text, cx);
                        }
                    }
                }
                self.find.visible = true;
                self.find.scope = scope;
                self.find.replace = replace;
                self.find.expanded = !scope.local();
                if scope == Scope::Folder {
                    self.default_root(cx);
                }
                focus = Field::Pattern;
                select = true;
                update = true;
            }
            Action::Close => {
                self.hide_find(cx);
                self.input.update(cx, |w, cx| w.focus(win, cx));
                return Ok(());
            }
            Action::Scope(scope) => {
                if scope == Scope::Selection
                    && (self.find.anchor.is_none()
                        || self.find.scope == Scope::Selection
                        || self.input.read(cx).focused(win))
                {
                    self.capture_selection(cx);
                }
                self.find.scope = scope;
                if !scope.local() {
                    self.find.replace = false;
                }
                if scope == Scope::Folder {
                    self.default_root(cx);
                }
                self.find.expanded = !scope.local();
                focus = if scope == Scope::Column {
                    Field::Column
                } else {
                    Field::Pattern
                };
                select = true;
                update = true;
            }
            Action::Toggle(flag) => {
                let opts = &mut self.find.options;
                match flag {
                    Flag::Case => opts.case = !opts.case,
                    Flag::Word => opts.word = !opts.word,
                    Flag::Regex => {
                        opts.regex = !opts.regex;
                        if opts.regex {
                            opts.width = false;
                            opts.kana = false;
                            opts.compose = false;
                        }
                    }
                    Flag::Width => {
                        opts.regex = false;
                        opts.width = !opts.width;
                    }
                    Flag::Kana => {
                        opts.regex = false;
                        opts.kana = !opts.kana;
                    }
                    Flag::Compose => {
                        opts.regex = false;
                        opts.compose = !opts.compose;
                    }
                    Flag::Escapes => opts.escapes = !opts.escapes,
                    Flag::Recursive => self.find.recursive = !self.find.recursive,
                }
                update = true;
            }
            Action::ReplaceMode => {
                self.find.replace = !self.find.replace && self.find.scope.local();
                focus = if self.find.replace {
                    Field::Value
                } else {
                    Field::Pattern
                };
                select = true;
                update = true;
            }
            Action::Run => {
                self.find.remember(cx);
                self.find.expanded = true;
                self.update_find(true, cx);
            }
            Action::Step(forward) => self.step_find(forward, cx)?,
            Action::Go(i) => {
                self.find.remember(cx);
                self.goto_find(i, cx)?;
                self.input.update(cx, |w, cx| w.focus(win, cx));
                return Ok(());
            }
            Action::Apply(all) => {
                let before = self.doc().revision();
                self.apply_find(all, cx)?;
                if before != self.doc().revision() {
                    self.input.update(cx, |w, cx| w.focus(win, cx));
                    return Ok(());
                }
            }
            Action::ChooseFolder => self.pick_directory(cx),
            Action::Stop => {
                self.find.invalidate();
                self.find.status = tr!(
                    "検索を中止しました",
                    "Search canceled",
                    "已取消搜索",
                    "검색을 취소했습니다"
                )
                .into();
            }
            Action::Results => {
                self.find.expanded = !self.find.expanded;
                self.find.history_visible = false;
            }
            Action::History => self.find.history_visible = !self.find.history_visible,
            Action::Clear => {
                self.find.history.clear();
                self.find.history_visible = false;
            }
            Action::Recall(index) => {
                if let Some(item) = self.find.history.get(index).cloned() {
                    self.find.set(Field::Pattern, item.pattern, cx);
                    self.find.options = item.options;
                    if self.find.scope.local() {
                        self.find.replace = item.value.is_some();
                        self.find
                            .set(Field::Value, item.value.unwrap_or_default(), cx);
                    }
                    focus = Field::Pattern;
                    select = true;
                    update = true;
                }
            }
            Action::Focus(field) => {
                focus = field;
                select = true;
            }
        }
        if update {
            self.update_find(false, cx);
        }
        self.find.focus(focus, select, win, cx);
        Ok(())
    }

    pub fn find_keys(
        &mut self,
        ev: &KeyDownEvent,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mods = ev.keystroke.modifiers;
        let field = self
            .find
            .visible
            .then(|| {
                self.find
                    .fields()
                    .into_iter()
                    .find(|f| self.find.field(*f).read(cx).focused(win))
            })
            .flatten();
        if self.find.composing(cx) {
            return true;
        }
        let key = ev.keystroke.key.as_str();
        let action = match key {
            "escape" if self.find.visible && !self.input.read(cx).composing() => Action::Close,
            "enter" if field.is_some() && self.find.scope == Scope::Folder => Action::Run,
            "enter" if field.is_some() => Action::Step(!mods.shift),
            "tab" if field.is_some() && !mods.secondary(cx) => {
                let fields = self.find.fields();
                let i = fields
                    .iter()
                    .position(|&f| Some(f) == field)
                    .unwrap_or_default();
                Action::Focus(
                    fields[(i + if mods.shift { fields.len() - 1 } else { 1 }) % fields.len()],
                )
            }
            _ => return false,
        };
        win.prevent_default();
        cx.stop_propagation();
        self.dispatch(Command::Find(action), win, cx);
        true
    }
}
