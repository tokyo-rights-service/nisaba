use super::*;
use markdown::{
    edit::{self, Action as Edit},
    paste::{self, Align},
    render::{Block, Kind},
};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Layout {
    Source,
    #[default]
    Split,
    Preview,
    Inline,
}

#[derive(Default)]
pub struct Settings {
    pub layout: Layout,
    pub manual: Option<Manual>,
    pub slow: u8,
    pub allow_large: bool,
    pub outline: bool,
}

#[derive(Clone, Copy)]
pub enum Action {
    Layout(Layout),
    Edit(Edit),
    Outline,
    Refresh,
    Automatic,
    Jump(Revision, usize),
    Check(Revision, usize),
    Paste,
    Copy(char, bool),
    Delimiter(char),
    Header,
    Alignment(Align),
    Breaks,
    Apply,
}

pub struct Preview {
    pub focus: FocusHandle,
    pub blocks: Vec<Block>,
    pub headings: Vec<usize>,
    pub list: ListState,
    pub horizontal: ScrollHandle,
    pub vertical_grab: Rc<Cell<Option<f32>>>,
    sync_after_layout: bool,
    pub code_width: Pixels,
    pub table_width: Pixels,
    pub revision: Option<Revision>,
    pub pending: Option<Task<()>>,
    generation: u64,
}

pub const COLUMN: f32 = 120.;
pub const MAX_LINE_BYTES: usize = 64 * 1024;
const BLOCK_HEIGHT_HINT: f32 = 33.; // A 25 px text line and 4 px padding on each side.
#[derive(Clone, Copy)]
pub enum Manual {
    Large,
    Slow,
}
impl Manual {
    pub fn label(self) -> &'static str {
        match self {
            Self::Large => tr!("2 MiB 超", "Over 2 MiB", "超过 2 MiB", "2 MiB 초과"),
            Self::Slow => tr!("解析が低速", "Slow parsing", "解析缓慢", "분석 지연"),
        }
    }
}

pub fn omitted_line() -> &'static str {
    tr!(
        "長い行を省略 · クリックで原文へ",
        "Long line hidden · Click to view source",
        "已省略长行 · 点击查看源文本",
        "긴 줄 생략 · 클릭하여 원문 보기"
    )
}

// Only unwrapped runs need a guard. Preserve ordinary multiline code and
// the original block range used by Jump, including omitted bytes.
fn prepare_code(block: &mut Block) {
    if let Kind::Code(lang) = &mut block.kind
        && lang.len() > MAX_LINE_BYTES
    {
        *lang = omitted_line().into();
    }
    if matches!(block.kind, Kind::Code(_) | Kind::Metadata)
        && block.text.len() > MAX_LINE_BYTES
        && block.text.split('\n').any(|s| s.len() > MAX_LINE_BYTES)
    {
        block.text = block
            .text
            .split('\n')
            .map(|s| {
                if s.len() > MAX_LINE_BYTES {
                    omitted_line()
                } else {
                    s
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        // Spans are byte ranges in the previous display string.
        block.spans.clear();
    }
}

pub fn indent(b: &Block) -> f32 {
    18. + 16. * b.depth.min(8) as f32
}

pub fn table_width(b: &Block) -> Pixels {
    match &b.kind {
        Kind::Table { cells, .. } => px(indent(b) + cells.len() as f32 * COLUMN + 17.),
        _ => px(0.),
    }
}

impl Preview {
    pub fn new(cx: &mut Context<Editor>) -> Self {
        let list = ListState::new(0, ListAlignment::Top, px(500.));
        list.set_scroll_handler(cx.listener(|s: &mut Editor, _: &ListScrollEvent, w, cx| {
            // GPUI builds visible_range from the previous offset and holds
            // the list borrow during this callback. Read the new anchor once
            // the wheel event has finished.
            s.defer_source_scroll(w, cx);
        }));
        Self {
            focus: cx.focus_handle(),
            list,
            horizontal: ScrollHandle::default(),
            vertical_grab: Default::default(),
            sync_after_layout: false,
            code_width: px(0.),
            table_width: px(0.),
            blocks: vec![],
            headings: vec![],
            revision: None,
            pending: None,
            generation: 0,
        }
    }

    fn visible(&self, ix: usize) -> bool {
        ix < self.blocks.len()
            && self.list.item_is_above_viewport(ix) == Some(false)
            && self.list.item_is_below_viewport(ix) == Some(false)
    }

    fn clear(&mut self) {
        self.horizontal.set_offset(point(px(0.), px(0.)));
        self.vertical_grab.set(None);
        self.sync_after_layout = false;
        self.blocks.clear();
        self.headings.clear();
        self.revision = None;
        self.list.reset(0);
    }
}

impl Editor {
    pub fn preview_only(&self) -> bool {
        self.tab().mode == Mode::Markdown && self.tab().md.layout == Layout::Preview
    }

    fn sync_scroll(&self) -> bool {
        self.tab().mode == Mode::Markdown
            && self.tab().md.layout == Layout::Split
            && !self.tab().md.outline
            && self.preview.revision == Some(self.doc().revision())
    }

    fn defer_source_scroll(&self, w: &mut Window, cx: &mut Context<Self>) {
        let generation = self.preview.generation;
        cx.defer_in(w, move |s, _, cx| {
            if s.preview.generation == generation
                && s.sync_scroll()
                && let Some(block) = s
                    .preview
                    .blocks
                    .get(s.preview.list.logical_scroll_top().item_ix)
            {
                let at = block.range.start;
                s.input.update(cx, |i, cx| i.view_from(at, cx));
            }
        });
    }

    pub fn preview_scroll_range(&mut self, w: &mut Window, cx: &mut Context<Self>) -> (f32, f32) {
        let list = &self.preview.list;
        // GPUI clears height hints when the width changes. Keep the measured
        // sizes and estimate unseen blocks as a single padded line. This
        // avoids laying out the entire Markdown document to size the thumb.
        if list.max_offset_for_scrollbar().y > px(0.) && list.is_scrolled_to_end().is_none() {
            list.clone().with_uniform_item_height(px(BLOCK_HEIGHT_HINT));
            // Refresh visible item bounds, invalidated when installing hints.
            w.request_animation_frame();
        }
        if std::mem::take(&mut self.preview.sync_after_layout) {
            self.defer_source_scroll(w, cx);
        }
        (
            list.max_offset_for_scrollbar().y.into(),
            -f32::from(list.scroll_px_offset_for_scrollbar().y),
        )
    }

    pub fn scroll_preview(&mut self, offset: f32, cx: &mut Context<Self>) {
        let list = &self.preview.list;
        if px(offset) >= list.max_offset_for_scrollbar().y {
            // The final block may be taller than its estimate. GPUI lays out
            // backwards from its actual bottom and resolves the top anchor.
            list.scroll_to_end();
        } else {
            list.set_offset_from_scrollbar(point(px(0.), px(-offset)));
        }
        self.preview.sync_after_layout = self.sync_scroll();
        cx.notify();
    }

    fn scroll_block(&self, at: usize, force: bool) {
        if !self.sync_scroll() || self.preview.blocks.is_empty() {
            return;
        }
        let ix = self
            .preview
            .blocks
            .partition_point(|b| b.range.start <= at)
            .saturating_sub(1);
        if force || !self.preview.visible(ix) {
            self.preview.list.scroll_to(ListOffset {
                item_ix: ix,
                offset_in_item: px(0.),
            });
        }
    }
    pub fn follow_markdown(&self, at: usize) {
        self.scroll_block(at, false)
    }
    pub fn scroll_markdown(&self, at: usize, cx: &mut Context<Self>) {
        if self.sync_scroll() {
            self.scroll_block(at, true);
            cx.notify();
        }
    }

    pub fn refresh_preview(&mut self, cx: &mut Context<Self>) {
        self.request_markdown(false, cx)
    }

    fn request_markdown(&mut self, force: bool, cx: &mut Context<Self>) {
        self.preview.pending = None;
        self.preview.generation += 1;
        let generation = self.preview.generation;
        let layout = self.tab().md.layout;
        let show = matches!(layout, Layout::Split | Layout::Preview);
        let enabled = self.tab().mode == Mode::Markdown && !self.tab().file.is_streamed();
        if !enabled
            || !show
            || self
                .preview
                .revision
                .is_some_and(|rev| !self.doc().same_document(rev))
        {
            self.preview.clear();
        }
        self.input
            .update(cx, |i, cx| i.set_markup(vec![], false, cx));
        if !enabled {
            return;
        }
        if !force && !self.tab().md.allow_large && self.doc().buffer().len() > 2 * 1024 * 1024 {
            self.tab_mut().md.manual = Some(Manual::Large);
        }
        if !force && self.tab().md.manual.is_some() {
            return;
        }
        let revision = self.doc().revision();
        let snapshot = self.doc().buffer().clone();
        let delay = if force {
            0
        } else {
            self.input.read(cx).settings().options.preview_ms
        };
        let timer = cx.background_executor().timer(Duration::from_millis(delay));
        self.preview.pending = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let (blocks, marks, slow) = cx
                .background_spawn(async move {
                    let start = std::time::Instant::now();
                    let text = snapshot.text();
                    let blocks = if show {
                        let mut blocks = markdown::render::blocks(&text);
                        blocks.iter_mut().for_each(prepare_code);
                        blocks
                    } else {
                        vec![]
                    };
                    let marks = if layout != Layout::Preview {
                        markdown::syntax::marks(&text)
                    } else {
                        vec![]
                    };
                    (blocks, marks, start.elapsed() > Duration::from_millis(300))
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.preview.generation != generation
                    || s.tab().mode != Mode::Markdown
                    || s.doc().revision() != revision
                    || s.tab().md.layout != layout
                {
                    return;
                }
                s.preview.pending = None;
                let md = &mut s.tab_mut().md;
                if !force {
                    md.slow = if slow { md.slow.saturating_add(1) } else { 0 };
                    if md.slow >= 3 {
                        md.manual = Some(Manual::Slow);
                    }
                }
                s.input.update(cx, |i, cx| {
                    i.set_markup(marks, layout == Layout::Inline, cx)
                });
                if show {
                    let top = s.preview.list.logical_scroll_top();
                    let head = s.input.read(cx).state().head;
                    let ix = blocks
                        .partition_point(|b| b.range.start <= head)
                        .saturating_sub(1);
                    let restore = s.preview.revision.is_some()
                        && (layout == Layout::Preview || s.preview.visible(ix));
                    s.preview.headings = blocks
                        .iter()
                        .enumerate()
                        .filter_map(|(ix, b)| matches!(b.kind, Kind::Heading(_)).then_some(ix))
                        .collect();
                    s.preview.code_width = px(0.);
                    s.preview.table_width =
                        blocks.iter().map(table_width).max().unwrap_or_default();
                    s.preview
                        .list
                        .reset_with_uniform_height(blocks.len(), px(BLOCK_HEIGHT_HINT));
                    s.preview.blocks = blocks;
                    s.preview.revision = Some(revision);
                    if restore && top.item_ix < s.preview.blocks.len() {
                        s.preview.list.scroll_to(top);
                    } else {
                        s.follow_markdown(head);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn apply_markdown(
        &mut self,
        rev: Revision,
        p: edit::Patch,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.doc_mut().apply(rev, vec![(p.range, p.value)])?;
        self.tab_mut().selection = ViewState::select(p.anchor, p.head);
        self.sync(cx);
        self.schedule(cx);
        Ok(())
    }

    fn edit_markdown(&mut self, action: Edit, cx: &mut Context<Self>) -> Result<bool> {
        let input = self.input.read(cx);
        ensure!(
            input.plain_selection(),
            tr!(
                "単一の選択範囲で操作してください",
                "Use a single selection",
                "请使用单个选区",
                "선택 영역 하나만 사용하세요"
            )
        );
        let state = input.state();
        let Some(p) = edit::change(
            input.text(),
            state.anchor,
            state.head,
            action,
            input.newline(),
        )?
        else {
            return Ok(false);
        };
        self.apply_markdown(self.doc().revision(), p, cx)?;
        Ok(true)
    }

    pub fn markdown_enter(
        &mut self,
        ev: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if ev.keystroke.key != "enter"
            || ev.keystroke.modifiers.modified()
            || ev.prefer_character_input
            // GPUI may send a plain Enter without key_char. Check the marked
            // range (ready_to_close) and IME routing flag instead.

            || self.tab().mode != Mode::Markdown
            || self.preview_only()
            || self.macros.recording
            || self.confirm.is_some()
            || !self.input.read(cx).focused(w)
            || !self.input.read(cx).plain_selection()
            || self.ready_to_close(cx).is_err()
        {
            return false;
        }
        self.remember_selection(cx);
        match self.edit_markdown(Edit::Enter, cx) {
            Ok(false) => return false,
            Ok(true) => self.notice.clear(),
            Err(e) => self.notice = e.to_string(),
        }
        w.prevent_default();
        cx.stop_propagation();
        cx.notify();
        true
    }

    pub fn markdown_action(&mut self, action: Action, cx: &mut Context<Self>) -> Result<()> {
        ensure!(
            self.tab().mode == Mode::Markdown,
            tr!(
                "Markdown に切り替えてください",
                "Switch to Markdown",
                "请切换到 Markdown",
                "Markdown으로 전환하세요"
            )
        );
        match action {
            Action::Layout(layout) => {
                self.tab_mut().md.layout = layout;
                self.tab_mut().md.outline = false;
                self.refresh_preview(cx);
            }
            Action::Outline => {
                let md = &mut self.tab_mut().md;
                md.outline = !md.outline;
                if matches!(md.layout, Layout::Inline | Layout::Source) {
                    md.layout = Layout::Split;
                    self.refresh_preview(cx);
                }
            }
            Action::Refresh => self.request_markdown(true, cx),
            Action::Automatic => {
                self.tab_mut().md.allow_large = self.doc().buffer().len() > 2 * 1024 * 1024;
                self.tab_mut().md.manual = None;
                self.tab_mut().md.slow = 0;
                self.refresh_preview(cx);
            }
            Action::Jump(rev, ix) | Action::Check(rev, ix) => {
                ensure!(
                    self.doc().revision() == rev && self.preview.revision == Some(rev),
                    tr!(
                        "プレビューを更新してください",
                        "Refresh the preview",
                        "请刷新预览",
                        "미리 보기를 새로 고치세요"
                    )
                );
                let b = self.preview.blocks.get(ix).context(tr!(
                    "段落が見つかりません",
                    "Paragraph not found",
                    "未找到段落",
                    "문단을 찾을 수 없습니다"
                ))?;
                if matches!(action, Action::Check(..)) {
                    let Kind::Task { at, .. } = b.kind else {
                        anyhow::bail!(tr!(
                            "チェック項目がありません",
                            "No checklist item",
                            "没有复选项",
                            "체크 항목이 없습니다"
                        ))
                    };
                    let (range, value) = markdown::toggle_task(self.input.read(cx).text(), at)?;
                    // A checkbox replaces just one ASCII byte. Preserve the
                    // source viewport, even when the old caret is off screen.
                    self.doc_mut().apply(rev, vec![(range, value)])?;
                    self.tab_mut().selection = ViewState {
                        anchor: at,
                        head: at,
                        scroll: self.input.read(cx).state().scroll,
                    };
                    self.sync(cx);
                    self.schedule(cx);
                    return Ok(());
                }
                let range = b.range.clone();
                let changed = self.preview_only();
                self.tab_mut().md.layout = Layout::Split;
                self.tab_mut().md.outline = false;
                self.input.update(cx, |i, cx| i.select_match(range, cx));
                if changed {
                    self.refresh_preview(cx);
                }
            }
            Action::Edit(e) => {
                ensure!(
                    !self.preview_only(),
                    tr!(
                        "原文を表示してください",
                        "Show the source",
                        "请显示源文本",
                        "원문을 표시하세요"
                    )
                );
                self.edit_markdown(e, cx)?;
            }
            Action::Paste => {
                let input = self.input.read(cx);
                ensure!(
                    !self.preview_only() && input.plain_selection(),
                    tr!(
                        "原文で挿入先を1箇所選択してください",
                        "Choose one insertion point in the source",
                        "请在源文本中选择一个插入位置",
                        "원문에서 삽입 위치 한 곳을 선택하세요"
                    )
                );
                let state = input.state();
                let source = cx
                    .read_from_clipboard()
                    .and_then(|i| i.text())
                    .context(tr!(
                        "クリップボードに文字列がありません",
                        "No text on the clipboard",
                        "剪贴板中没有文本",
                        "클립보드에 텍스트가 없습니다"
                    ))?;
                self.panel = Some(Panel::Markdown(Paste::new(
                    source,
                    self.doc().revision(),
                    state.anchor.min(state.head)..state.anchor.max(state.head),
                )));
            }
            Action::Copy(delimiter, source) => {
                let i = self.input.read(cx);
                let copy = if source {
                    paste::copy_table_source
                } else {
                    paste::copy_table
                };
                let value = copy(i.text(), i.state().head, delimiter)?;
                cx.write_to_clipboard(ClipboardItem::new_string(value));
                self.notice = tr!(
                    "表をコピーしました",
                    "Table copied",
                    "已复制表格",
                    "표를 복사했습니다"
                )
                .into();
            }
            _ => {}
        }
        self.schedule(cx);
        Ok(())
    }

    pub fn markdown_panel_action(&mut self, action: Action, cx: &mut Context<Self>) -> Result<()> {
        let rev = self.doc().revision();
        let Some(Panel::Markdown(p)) = &mut self.panel else {
            return Ok(());
        };
        match action {
            Action::Delimiter(d) => {
                p.delimiter = d;
                p.breaks = false;
            }
            Action::Header => p.header = !p.header,
            Action::Alignment(a) => p.align = a,
            Action::Breaks => {
                p.breaks = !p.breaks;
                return Ok(());
            }
            Action::Apply => {
                ensure!(
                    rev == p.revision,
                    tr!(
                        "原文が変更されました。貼り付けをやり直してください",
                        "Source changed. Paste again.",
                        "源文本已更改。请重新粘贴。",
                        "원문이 바뀌었습니다. 다시 붙여넣으세요"
                    )
                );
                let input = self.input.read(cx);
                let patch = p.patch(input.text(), input.newline())?;
                self.apply_markdown(rev, patch, cx)?;
                self.panel = None;
                return Ok(());
            }
            _ => return Ok(()),
        }
        p.update();
        Ok(())
    }
}

pub struct Paste {
    pub source: String,
    revision: Revision,
    range: Range<usize>,
    pub delimiter: char,
    pub header: bool,
    pub align: Align,
    pub breaks: bool,
    pub converted: Result<paste::Converted, String>,
}

impl Paste {
    fn new(source: String, revision: Revision, range: Range<usize>) -> Self {
        let delimiter = if source.contains('\t') { '\t' } else { ',' };
        let mut p = Self {
            source,
            revision,
            range,
            delimiter,
            header: false,
            align: Align::Default,
            breaks: false,
            converted: Err(String::new()),
        };
        p.update();
        p
    }
    fn update(&mut self) {
        self.converted =
            paste::convert(&self.source, self.delimiter, self.header, self.align, true)
                .map_err(|e| e.to_string());
    }
    fn patch(&self, text: &str, nl: &str) -> Result<edit::Patch> {
        let c = self
            .converted
            .as_ref()
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        ensure!(
            !c.has_breaks || self.breaks,
            tr!(
                "セル内改行の変換を確認してください",
                "Confirm conversion of line breaks in cells",
                "请确认转换单元格内的换行符",
                "셀 안의 줄 바꿈 변환을 확인하세요"
            )
        );
        let before = &text[..self.range.start];
        let after = &text[self.range.end..];
        // Count actual line breaks at the selection edges, including a
        // neighbouring line that uses a different newline convention.
        let gap = |mut s: &str, end: bool| {
            for missing in (1..=2).rev() {
                let Some(rest) = ["\r\n", "\n", "\r"].into_iter().find_map(|br| {
                    if end {
                        s.strip_suffix(br)
                    } else {
                        s.strip_prefix(br)
                    }
                }) else {
                    return missing;
                };
                if rest.is_empty() {
                    return 0;
                }
                s = rest;
            }
            0
        };
        let mut value = if before.is_empty() {
            String::new()
        } else {
            nl.repeat(gap(before, true))
        };
        let at = before.len() + value.len();
        value.push_str(&c.markdown.trim_end_matches('\n').replace('\n', nl));
        if after.is_empty() {
            value.push_str(nl)
        } else {
            value.push_str(&nl.repeat(gap(after, false)))
        }
        let new = [before, &value, after].concat();
        ensure!(
            markdown::table_at(&new, at),
            tr!(
                "ここでは表になりません。コードやメタデータの外を選択してください",
                "Cannot insert a table here. Choose a position outside code or metadata.",
                "此处无法插入表格。请在代码和元数据之外选择位置。",
                "여기에는 표를 삽입할 수 없습니다. 코드와 메타데이터 밖을 선택하세요"
            )
        );
        Ok(edit::Patch {
            range: self.range.clone(),
            value,
            anchor: at,
            head: at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Document, Paste, Result};
    #[test]
    fn oversized_code_line_keeps_surrounding_lines_and_source_range() {
        let lines = "normal line\n".repeat(6500);
        let source = format!(
            "~~~rs\n{lines}{}\nend\n~~~",
            "x".repeat(super::MAX_LINE_BYTES + 1)
        );
        let mut b = super::markdown::render::blocks(&source).remove(0);
        super::prepare_code(&mut b);
        assert_eq!(&source[b.range], source);
        assert_eq!(b.text, format!("{lines}{}\nend", super::omitted_line()));
        assert!(b.spans.is_empty());
    }

    #[test]
    fn table_paste_preserves_surrounding_source_and_undo() -> Result<()> {
        let source = "前  \r\n\n対象\r\n\r\n後";
        let mut doc = Document::new(source);
        let at = source.find("対象").unwrap();
        let p = Paste::new(
            "00123\t麦|秋\t\t12500".into(),
            doc.revision(),
            at..at + "対象".len(),
        );
        let patch = p.patch(source, "\n")?;
        assert_eq!(patch.head, at);
        assert!(patch.value.starts_with("| 列1"));
        assert!(patch.value.ends_with("12500 |"));
        doc.apply(p.revision, vec![(patch.range.clone(), patch.value.clone())])?;
        assert_eq!(doc.buffer().text(), source.replace("対象", &patch.value));
        assert!(
            doc.apply(p.revision, vec![(patch.range, patch.value)])
                .is_err()
        );
        doc.undo();
        assert_eq!(doc.buffer().text(), source);
        Ok(())
    }

    #[test]
    fn table_paste_needs_confirmation_and_a_valid_location() -> Result<()> {
        let text = "~~~\r\n\r\n~~~";
        let mut p = Paste::new("1,\"甲\n乙\"".into(), Document::new(text).revision(), 5..5);
        assert!(p.patch(text, "\r\n").is_err());
        p.breaks = true;
        assert!(p.patch(text, "\r\n").is_err());
        let patch = p.patch("abcde", "\r\n")?;
        assert!(patch.value.starts_with("\r\n\r\n| 列1"));
        assert!(patch.value.ends_with("甲<br>乙 |\r\n"));
        Ok(())
    }
}
