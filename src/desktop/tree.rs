//! Revision-bound JSON outline. The index owns source ranges, never a
//! second editable copy of the document. Display labels are made on demand.
use super::*;
use json::{Analysis, Dialect, Kind, Node};
use std::collections::BTreeSet;

impl Mode {
    pub fn dialect(self) -> Option<Dialect> {
        Some(match self {
            Self::Json => Dialect::Json,
            Self::Jsonc => Dialect::Jsonc,
            Self::Jsonl => Dialect::Jsonl,
            Self::Ndjson => Dialect::Ndjson,
            _ => return None,
        })
    }
    pub fn structured(self) -> bool {
        self == Self::Markdown || self.dialect().is_some()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Layout {
    Source,
    #[default]
    Split,
    Tree,
}

#[derive(Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    pub layout: Layout,
    pub folded: BTreeSet<usize>,
}

#[derive(Clone, Copy)]
pub enum Action {
    Layout(Layout),
    CopyPath,
    Edit,
    Issue(bool),
    Expand,
}

pub fn scalar(kind: Kind) -> bool {
    !matches!(kind, Kind::Object | Kind::Array)
}
pub const MAX_LABEL_BYTES: usize = 16 * 1024;

pub fn label(n: &Node, mode: Mode) -> String {
    let path = if n.path.len() > MAX_LABEL_BYTES {
        tr!(
            "長いパスを省略（パスをコピーで全文を取得）",
            "Long path hidden. Use Copy path for the full path.",
            "长路径已省略。使用“复制路径”获取完整路径。",
            "긴 경로 생략. ‘경로 복사’로 전체 경로를 가져오세요"
        )
    } else {
        &n.path
    };
    if mode.dialect().is_some_and(Dialect::lines) {
        trf!(
            "{} 行　{}",
            "Ln {}  {}",
            "第 {} 行　{}",
            "{}행　{}",
            n.line,
            path
        )
    } else {
        path.to_owned()
    }
}

pub struct Tree {
    pub focus: FocusHandle,
    pub scroll: UniformListScrollHandle,
    pub index: Option<Outline>,
    pub key: Option<(Revision, Mode)>,
    pending: Option<Task<()>>,
}

impl Tree {
    pub fn new(cx: &mut Context<Editor>) -> Self {
        Self {
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            index: None,
            key: None,
            pending: None,
        }
    }
}

pub struct Outline {
    pub data: Analysis,
    pub rows: Vec<usize>,
    // Intrinsic widths of the virtualized key and value columns, in pixels.
    pub columns: [Pixels; 2],
    pub current: Option<usize>,
    pub issue: usize,
    pub counts: Vec<usize>,
    parents: Vec<Option<usize>>,
}

fn start(n: &Node) -> usize {
    n.key_range.as_ref().unwrap_or(&n.range).start
}

impl Outline {
    const MIN_COLUMNS: [Pixels; 2] = [px(62.), px(46.)];

    fn new(data: Analysis) -> Self {
        let mut parents = Vec::with_capacity(data.nodes.len());
        let mut counts = vec![0; data.nodes.len()];
        let mut stack = Vec::new();
        for (ix, n) in data.nodes.iter().enumerate() {
            stack.truncate(n.depth);
            let parent = stack.last().copied();
            if let Some(p) = parent {
                counts[p] += 1;
            }
            parents.push(parent);
            stack.push(ix);
        }
        let issue = data.issues.iter().position(|i| !i.warning).unwrap_or(0);
        Self {
            data,
            parents,
            counts,
            rows: vec![],
            columns: Self::MIN_COLUMNS,
            issue,
            current: None,
        }
    }

    fn rebuild(&mut self, folded: &BTreeSet<usize>) {
        self.rows.clear();
        self.columns = Self::MIN_COLUMNS;
        let mut ix = 0;
        while let Some(n) = self.data.nodes.get(ix) {
            self.rows.push(ix);
            ix = if folded.contains(&ix) { n.end } else { ix + 1 };
        }
    }

    // A key and the colon before its value belong to the child node.
    // The following record in a line stream must never inherit this path.
    fn locate(&self, state: ViewState) -> Option<usize> {
        let left = state.head.min(state.anchor);
        let right = state.head.max(state.anchor);
        let mut i = self
            .data
            .nodes
            .partition_point(|n| start(n) <= left)
            .checked_sub(1)?;
        loop {
            let n = &self.data.nodes[i];
            if right <= n.range.end {
                return Some(i);
            }
            i = self.parents[i]?;
        }
    }

    fn reveal(&mut self, state: ViewState, folded: &mut BTreeSet<usize>) -> Option<usize> {
        self.current = self.locate(state);
        let ix = self.current?;
        let mut parent = self.parents[ix];
        let mut changed = false;
        while let Some(p) = parent {
            changed |= folded.remove(&p);
            parent = self.parents[p];
        }
        if changed {
            self.rebuild(folded);
        }
        self.rows.binary_search(&ix).ok()
    }
}

impl Editor {
    pub fn tree_only(&self) -> bool {
        self.draft.is_none()
            && self.tab().mode.dialect().is_some()
            && self.tab().tree.layout == Layout::Tree
    }

    pub fn refresh_json(&mut self, cx: &mut Context<Self>) {
        let mode = self.tab().mode;
        let key = (self.doc().revision(), mode);
        if self.tree.key == Some(key) {
            self.follow_json(self.input.read(cx).state());
            return;
        }
        self.tree.index = None;
        self.tree.key = None;
        self.tree.pending = None;
        let Some(dialect) = mode.dialect() else {
            return;
        };
        if self.tab().file.is_streamed() {
            return;
        }
        self.tree.key = Some(key);
        let snapshot = self.doc().buffer().clone();
        let wait = cx.background_executor().timer(Duration::from_millis(95));
        self.tree.pending = Some(cx.spawn(async move |this, cx| {
            wait.await;
            let mut index = cx
                .background_spawn(
                    async move { Outline::new(json::analyze(&snapshot.text(), dialect)) },
                )
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.tree.key != Some(key) || (s.doc().revision(), s.tab().mode) != key {
                    return;
                }
                index.rebuild(&s.tab().tree.folded);
                s.tree.pending = None;
                s.tree.index = Some(index);
                s.follow_json(s.input.read(cx).state());
                cx.notify();
            });
        }));
    }

    pub fn follow_json(&mut self, state: ViewState) {
        if self.draft.is_some() || self.tree.key != Some((self.doc().revision(), self.tab().mode)) {
            return;
        }
        if let Some(index) = &mut self.tree.index
            && let Some(row) = index.reveal(state, &mut self.tabs[self.active].tree.folded)
        {
            self.tree
                .scroll
                .scroll_to_item(row, ScrollStrategy::Nearest);
        }
    }

    pub fn json_node(&self) -> Option<&Node> {
        if self.tree.key != Some((self.doc().revision(), self.tab().mode)) {
            return None;
        }
        let index = self.tree.index.as_ref()?;
        index.data.nodes.get(index.current?)
    }

    pub fn json_action(&mut self, action: Action, cx: &mut Context<Self>) -> Result<()> {
        let mode = self.tab().mode;
        mode.dialect().context(tr!(
            "JSON 表示に切り替えてください",
            "Switch to JSON view",
            "请切换到 JSON 视图",
            "JSON 보기로 전환하세요"
        ))?;
        if let Action::Layout(layout) = action {
            self.tab_mut().tree.layout = layout;
            self.follow_json(self.input.read(cx).state());
            self.schedule(cx);
            return Ok(());
        }
        ensure!(
            self.tree.key == Some((self.doc().revision(), mode)) && self.tree.index.is_some(),
            tr!("解析中です", "Parsing…", "正在解析…", "분석 중…")
        );
        match action {
            Action::Layout(_) => unreachable!(),
            Action::CopyPath | Action::Edit => {
                let n = self.json_node().context(tr!(
                    "原文またはツリーで値を選択してください",
                    "Select a value in the source or tree",
                    "请在源文本或树中选择值",
                    "원문 또는 트리에서 값을 선택하세요"
                ))?;
                if matches!(action, Action::CopyPath) {
                    let warning = n.duplicate;
                    cx.write_to_clipboard(ClipboardItem::new_string(n.path.clone()));
                    self.notice = if warning {
                        tr!(
                            "パスをコピーしました。重複キーのためパスだけでは特定できません",
                            "Path copied. Duplicate keys make this path ambiguous.",
                            "已复制路径。由于键重复，无法仅凭路径唯一定位。",
                            "경로를 복사했습니다. 중복 키가 있어 경로만으로 구별할 수 없습니다"
                        )
                    } else if mode.dialect().is_some_and(Dialect::lines) {
                        tr!(
                            "行内パスをコピーしました",
                            "Path within the line copied",
                            "已复制行内路径",
                            "행 내 경로를 복사했습니다"
                        )
                    } else {
                        tr!(
                            "パスをコピーしました",
                            "Path copied",
                            "已复制路径",
                            "경로를 복사했습니다"
                        )
                    }
                    .into();
                } else {
                    let target = Target::Token(Box::new(n.clone()), n.kind);
                    self.hide_find(cx);
                    self.start_field(target, cx)?;
                }
            }
            Action::Issue(next) => {
                let index = self.tree.index.as_mut().unwrap();
                let count = index.data.issues.len();
                ensure!(
                    count > 0,
                    tr!(
                        "問題は見つかりませんでした",
                        "No issues found",
                        "未发现问题",
                        "문제가 없습니다"
                    )
                );
                if next {
                    index.issue = (index.issue + 1) % count;
                }
                let range = index.data.issues[index.issue].range.clone();
                if self.tree_only() {
                    self.tab_mut().tree.layout = Layout::Split;
                }
                self.input.update(cx, |i, cx| i.select_match(range, cx));
                self.remember_selection(cx);
                self.schedule(cx);
            }
            Action::Expand => {
                self.tab_mut().tree.folded.clear();
                let index = self.tree.index.as_mut().unwrap();
                index.rebuild(&BTreeSet::new());
                self.follow_json(self.input.read(cx).state());
                self.schedule(cx);
            }
        }
        Ok(())
    }

    pub fn pick_node(
        &mut self,
        key: (Revision, Mode),
        ix: usize,
        op: Pick,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tree.key != Some(key)
            || key != (self.doc().revision(), self.tab().mode)
            || self.ready_to_close(cx).is_err()
            || self.macros.recording
        {
            return;
        }
        let Some(index) = &mut self.tree.index else {
            return;
        };
        let Some(n) = index.data.nodes.get(ix) else {
            return;
        };
        let range = op.source_range(n);
        if op == Pick::Fold && n.end > ix + 1 {
            let folded = &mut self.tabs[self.active].tree.folded;
            if !folded.remove(&ix) {
                folded.insert(ix);
            }
            index.rebuild(folded);
        }
        self.confirm = None;
        self.notice.clear();
        self.input.update(cx, |i, cx| i.select_match(range, cx));
        self.remember_selection(cx);
        self.follow_json(self.tab().selection);
        self.schedule(cx);
        if matches!(op, Pick::KeySource | Pick::ValueSource) {
            if self.tree_only() {
                self.tab_mut().tree.layout = Layout::Split;
                self.schedule(cx);
            }
            self.input.update(cx, |i, cx| i.focus(w, cx));
            cx.notify();
        } else if op == Pick::Edit {
            self.dispatch(Command::Json(Action::Edit), w, cx);
        } else {
            self.tree.focus.focus(w, cx);
            cx.notify();
        }
    }

    pub fn tree_key(&mut self, ev: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.tree.focus.is_focused(w)
            || ev.prefer_character_input
            || ev.keystroke.modifiers.modified()
        {
            return false;
        }
        let key = ev.keystroke.key.as_str();
        if key == "escape" {
            if self.tree_only() {
                self.tab_mut().tree.layout = Layout::Split;
                self.schedule(cx);
            }
            self.input.update(cx, |i, cx| i.focus(w, cx));
            cx.notify();
        } else {
            let (Some(rev), Some(index)) = (self.tree.key, &self.tree.index) else {
                return false;
            };
            if index.rows.is_empty() {
                return false;
            }
            // An invalid record has no tree selection. Enter must not open
            // another record merely because it happens to be visible.
            if index.current.is_none() {
                match key {
                    "up" | "down" | "home" | "end" => {
                        let first = if key == "end" {
                            *index.rows.last().unwrap()
                        } else {
                            index.rows[0]
                        };
                        self.pick_node(rev, first, Pick::Select, w, cx);
                    }
                    "enter" | "f2" => {
                        self.notice = tr!(
                            "ツリーで値を選択してください",
                            "Select a value in the tree",
                            "请在树中选择值",
                            "트리에서 값을 선택하세요"
                        )
                        .into();
                        cx.notify();
                    }
                    _ => return false,
                }
                w.prevent_default();
                cx.stop_propagation();
                return true;
            }
            let ix = index.current.unwrap();
            let row = index.rows.binary_search(&ix).unwrap_or(0);
            let folded = self.tab().tree.folded.contains(&ix);
            let children = index.counts[ix] > 0;
            let (next, op) = match key {
                "up" => (index.rows[row.saturating_sub(1)], Pick::Select),
                "down" => (
                    index.rows[(row + 1).min(index.rows.len() - 1)],
                    Pick::Select,
                ),
                "home" => (index.rows[0], Pick::Select),
                "end" => (*index.rows.last().unwrap(), Pick::Select),
                "left" if children && !folded => (ix, Pick::Fold),
                "left" => (index.parents[ix].unwrap_or(ix), Pick::Select),
                "right" if children && folded => (ix, Pick::Fold),
                "right" if children => (ix + 1, Pick::Select),
                "enter" | "f2" => (ix, Pick::Edit),
                _ => return false,
            };
            self.pick_node(rev, next, op, w, cx);
        }
        w.prevent_default();
        cx.stop_propagation();
        true
    }
}
#[derive(PartialEq, Clone, Copy)]
pub enum Pick {
    Select,
    Fold,
    Edit,
    KeySource,
    ValueSource,
}

impl Pick {
    fn source_range(self, node: &Node) -> Range<usize> {
        if self == Self::KeySource
            && let Some(range) = &node.key_range
        {
            return range.clone();
        }
        node.range.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::{BTreeSet, Dialect, Mode, Outline, Path, ViewState, json};

    #[test]
    fn extensions_do_not_change_plain_text() {
        for (name, mode) in [
            ("a.JSON", Mode::Json),
            ("a.JsonC", Mode::Jsonc),
            ("a.jsonl", Mode::Jsonl),
            ("a.ndjson", Mode::Ndjson),
            ("a.json.txt", Mode::Text),
        ] {
            assert_eq!(Mode::for_path(Path::new(name)), mode);
        }
    }

    #[test]
    fn key_and_value_reveal_correct_duplicate_past_first_five_hundred_rows() {
        let text = format!(r#"{{"items":[{}{{"a.b":1,"a.b":2}}]}}"#, "0,".repeat(850));
        let mut index = Outline::new(json::analyze(&text, Dialect::Json));
        let mut folded = BTreeSet::from([1, 852]);
        index.rebuild(&folded);
        assert_eq!(index.rows, [0, 1]);
        assert_eq!(index.counts[1], 851);
        let key = text.rfind("\"a.b\"").unwrap();
        let row = index
            .reveal(ViewState::select(key, key + 5), &mut folded)
            .unwrap();
        assert!(folded.is_empty());
        let node = &index.data.nodes[index.rows[row]];
        assert_eq!(node.path, r#"$.items[850]["a.b"]"#);
        assert!(node.duplicate);
        assert_eq!(&text[node.range.clone()], "2");
        assert_eq!(
            index.locate(ViewState::select(node.range.end, node.range.start)),
            Some(854)
        );
        assert_eq!(index.parents[854], Some(852));
    }

    #[test]
    fn oversized_labels_still_target_the_complete_original_token() {
        let name = "麦".repeat(super::MAX_LABEL_BYTES);
        let text = format!(r#"{{"{name}":"{name}!"}}"#);
        let analysis = json::analyze(&text, Dialect::Json);
        let node = &analysis.nodes[1];
        assert!(super::label(node, Mode::Json).contains("省略"));
        assert!(node.path.contains(&name));
        assert_eq!(
            &text[super::Pick::KeySource.source_range(node)],
            format!(r#""{name}""#)
        );
        assert_eq!(
            &text[super::Pick::ValueSource.source_range(node)],
            format!(r#""{name}!""#)
        );
    }

    #[test]
    fn folding_resets_cached_column_widths() {
        let mut index = Outline::new(json::analyze(r#"{"child":1}"#, Dialect::Json));
        index.columns = [super::px(900.); 2];
        index.rebuild(&BTreeSet::from([0]));
        assert_eq!(index.rows, [0]);
        assert_eq!(index.columns, Outline::MIN_COLUMNS);
    }

    #[test]
    fn invalid_or_blank_line_does_not_inherit_a_neighboring_record() {
        let text = "true\r\n{bad}\n\n{\"valid\":1}";
        let index = Outline::new(json::analyze(text, Dialect::Jsonl));
        for at in [6, 7, 11, 12] {
            assert_eq!(index.locate(ViewState::select(at, at)), None);
        }
        let value = text.find('1').unwrap();
        assert_eq!(index.locate(ViewState::select(value, value)), Some(2));
        assert_eq!(index.data.nodes[2].line, 4);
        assert_eq!(index.parents[1], None);
    }
}
