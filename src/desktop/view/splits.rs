use super::*;
use panes::Action as V;

// A tab's source/structured split is independent of the window's second document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(from = "serde_json::Value")]
pub(crate) struct FormatSplit(u8);

impl Default for FormatSplit {
    fn default() -> Self {
        Self(50)
    }
}

impl From<serde_json::Value> for FormatSplit {
    fn from(value: serde_json::Value) -> Self {
        match value.as_u64() {
            Some(percent @ 25..=75) => Self(percent as u8),
            _ => Self::default(),
        }
    }
}

const GRIP: f32 = 5.;

// Include the pane header, ruler, one text line and both scrollbars.
// Tables also have column headings and paging controls. The main host puts
// its format toolbar above the split, while separate windows include it.
pub(crate) fn pane_minimum(mode: Mode, streamed: bool, detached: bool) -> Pixels {
    let body = match mode {
        Mode::Text => 112.,
        Mode::Markdown => 138.,
        _ => 184.,
    };
    let controls = if detached && mode != Mode::Text {
        43.
    } else {
        0.
    };
    px(body + controls + if streamed { chrome::STREAM_HEIGHT } else { 0. })
}

impl FormatSplit {
    // A narrow window can constrain the displayed width without overwriting
    // the preferred ratio in the journal.
    fn limits(width: f32) -> (f32, f32) {
        let free = (width - GRIP).max(0.);
        let min = (free * 0.25).max(140.).min(free / 2.);
        (free, min)
    }

    pub(super) fn columns(self, width: f32) -> (f32, f32) {
        let (free, min) = Self::limits(width);
        let left = (free * f32::from(self.0) / 100.)
            .round()
            .clamp(min, free - min);
        (left, free - left)
    }

    fn dragged(width: f32, x: f32) -> Option<Self> {
        let (free, min) = Self::limits(width);
        if free <= min * 2. || !x.is_finite() {
            return None;
        }
        let left = (x - GRIP / 2.).clamp(min, free - min);
        Some(Self((left * 100. / free).round() as u8))
    }
}

struct FormatDivider(Revision);

impl Editor {
    pub(super) fn format_columns(&mut self, row: Div, right: f32, cx: &mut Context<Self>) -> Div {
        let divider = div()
            .id("format-divider")
            .w(px(GRIP))
            .h_full()
            .flex_shrink_0()
            .cursor_col_resize()
            .bg(rgb(HAIR))
            .hover(|s| s.bg(rgb(OLIVE)))
            .on_drag(FormatDivider(self.doc().revision()), |_, _, _, cx| {
                cx.new(|_| Empty)
            });
        row.on_drag_move(cx.listener(|s, ev: &DragMoveEvent<FormatDivider>, _, cx| {
            if !s.doc().same_document(ev.drag(cx).0) {
                return;
            }
            if let Some(next) = FormatSplit::dragged(
                ev.bounds.size.width.into(),
                (ev.event.position.x - ev.bounds.origin.x).into(),
            ) && next != s.tab().format_split
            {
                s.tab_mut().format_split = next;
                if s.projection.is_none() {
                    s.schedule(cx);
                }
                // Detached views persist via the projection's Format observer.
                cx.notify();
            }
        }))
        .child(divider)
        .child(self.pane(right, cx))
    }
}

struct Divider;

impl Render for Divider {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Editor {
    fn move_divider(
        &mut self,
        event: &DragMoveEvent<Divider>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(split) = self.tabs.iter_mut().find_map(|t| t.views.split.as_mut()) else {
            return;
        };
        let local = event.event.position - event.bounds.origin;
        let size = event.bounds.size;
        let share = if split.below {
            local.y / size.height
        } else {
            local.x / size.width
        };
        if share.is_finite() {
            let next = (share * 100.).round().clamp(25., 75.) as u8;
            if next != split.percent {
                split.percent = next;
                self.schedule(cx);
                cx.notify();
            }
        }
    }

    pub(super) fn view_choices(&self, cx: &Context<Self>) -> Div {
        let item = |label, action| button(cx, label, Command::View(action), false);
        let row = || {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1()
                .bg(rgb(OAT))
                .rounded_md()
                .p_1()
        };
        let mut card = div().flex().flex_col().gap_2().text_sm();
        let split = row()
            .child(item(
                tr!("左右に分割", "Split right", "左右拆分", "좌우 분할"),
                V::Right,
            ))
            .child(item(
                tr!("上下に分割", "Split down", "上下拆分", "상하 분할"),
                V::Below,
            ))
            .when(self.views.side().is_some(), |r| {
                r.child(item(
                    tr!("分割を解除", "Remove split", "取消拆分", "분할 해제"),
                    V::Single,
                ))
            });
        let windows = row()
            .child(item(
                tr!(
                    "同じ文書を別窓で開く",
                    "Open in a separate window",
                    "在独立窗口中打开当前文档",
                    "같은 문서를 별도 창에서 열기"
                ),
                V::Window,
            ))
            .child(item(
                tr!(
                    "新規メモを別窓で開く",
                    "New note in separate window",
                    "在独立窗口中新建笔记",
                    "별도 창에서 새 메모 열기"
                ),
                V::New,
            ));
        card = card.child(split)
                .child(tr!("今のタブの原文をもう一つ表示します。主画面のタブを切り替えても、分割先には同じ文書が残ります。", "The second pane shows this tab’s source. It keeps the same document when you switch tabs in the main pane.", "第二个窗格显示当前标签页的源文本。切换主窗格的标签页时，第二个窗格仍显示原文档。", "두 번째 창에 현재 탭의 원문이 표시됩니다. 기본 창에서 탭을 전환해도 같은 문서가 유지됩니다."))
                .child(windows);
        card.child(
            div().text_xs().text_color(rgb(MUTED)).child(
                tr!("同じ文書の編集・保存・履歴は共通です。別窓のタブとフォルダは独立しています。", "All views of a document share edits, saves and history. Each window has its own tabs and folders.", "同一文档共享编辑、保存和历史记录。每个窗口都有独立的标签页和文件夹。", "같은 문서의 편집, 저장 및 기록은 공유됩니다. 창마다 탭과 폴더는 독립적입니다."),
            ),
        )
    }

    pub(super) fn split(&self) -> Option<&panes::Split> {
        self.side_tab()?.views.split.as_ref()
    }

    pub(super) fn split_content(&self, content: Div, focused: bool, cx: &Context<Self>) -> Div {
        let (Some(split), Some(tab), Some(peer)) =
            (self.split(), self.side_tab(), self.views.side())
        else {
            return content;
        };
        let upper = pane_minimum(self.tab().mode, false, false);
        let lower = pane_minimum(Mode::Text, tab.file.is_streamed(), false);
        let ratio = relative(f32::from(split.percent) / 100.);
        let header = |id: &'static str, tab: &Tab, active: bool| {
            let name = format!(
                "{id}　{}{}",
                tab.title(),
                if tab.file.document().dirty() {
                    " ●"
                } else {
                    ""
                }
            );
            bar()
                .h(px(34.))
                .text_xs()
                .bg(rgb(if active { 0xe9ecd9 } else { OAT }))
                .text_color(rgb(if active { OLIVE } else { MUTED }))
                .child(div().flex_grow_1().flex_shrink_0().child(name))
        };
        let controls = |name: SharedString, action| button(cx, name, Command::View(action), false);
        let group = || {
            div()
                .flex()
                .flex_col()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
        };
        let divider = div()
            .id("view-divider")
            .flex_shrink_0()
            .bg(rgb(HAIR))
            .hover(|s| s.bg(rgb(OLIVE)))
            .when(split.below, |s| s.h(px(5.)).w_full().cursor_row_resize())
            .when(!split.below, |s| s.w(px(5.)).h_full().cursor_col_resize())
            .on_drag(Divider, |_, _, _, cx| cx.new(|_| Divider));
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .on_drag_move(cx.listener(Self::move_divider))
            .when(split.below, |s| s.flex_col())
            .child(
                group()
                    .when(split.below, |d| d.h(ratio).w_full().min_h(upper))
                    .when(!split.below, |d| d.flex_shrink_0().w(ratio).h_full())
                    .child(scrollbar::strip(
                        "primary-bar",
                        header(
                            tr!("主画面", "Main", "主窗格", "기본 창"),
                            self.tab(),
                            !focused,
                        )
                        .child(controls("−".into(), V::Resize(-10)))
                        .child(controls(format!("{}%", split.percent).into(), V::Resize(0)))
                        .child(controls("＋".into(), V::Resize(10))),
                        34.,
                    ))
                    .child(content),
            )
            .child(divider)
            .child(
                group()
                    .flex_1()
                    .when(split.below, |d| d.min_h(lower))
                    .child(scrollbar::strip(
                        "secondary-bar",
                        header(tr!("原文", "Source", "源文本", "원문"), tab, focused)
                            .child(controls(
                                tr!("切替", "Switch", "切换", "전환").into(),
                                V::Focus,
                            ))
                            .child(controls(
                                tr!("解除", "Unsplit", "取消拆分", "분할 해제").into(),
                                V::Single,
                            )),
                        34.,
                    ))
                    .when(tab.file.is_streamed(), |d| {
                        let mut line = bar().h(px(32.)).text_xs();
                        for (label, m) in pages::moves() {
                            line = line.child(button(cx, label, Command::SidePage(Some(m)), false));
                        }
                        if tab.has_more() {
                            line = line.child(button(
                                cx,
                                if tab.loading.task.is_some() {
                                    tr!("一時停止", "Pause", "暂停", "일시 정지")
                                } else {
                                    tr!("再開", "Resume", "继续", "계속")
                                },
                                Command::SidePage(None),
                                false,
                            ));
                        }
                        d.child(scrollbar::strip(
                            "side-page",
                            line.child(if tab.has_more() {
                                tab.status()
                            } else {
                                peer.range_label()
                            }),
                            32.,
                        ))
                    })
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .child(peer.input.clone()),
                    ),
            )
            .when(split.below, |d| {
                scrollbar::stack(d, upper + lower + px(GRIP))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::FormatSplit;

    #[test]
    fn format_divider_tracks_the_actual_pane_and_keeps_both_sides_visible() {
        let split = FormatSplit::dragged(805., 482.5).unwrap();
        assert_eq!(split.columns(805.), (480., 320.));
        assert_eq!(split.columns(305.), (160., 140.));
        assert_eq!(split.columns(205.), (100., 100.));
        assert_eq!(split.columns(805.), (480., 320.));
        assert_eq!(FormatSplit::dragged(805., -2.), Some(FormatSplit(25)));
        assert_eq!(FormatSplit::dragged(805., 1000.), Some(FormatSplit(75)));
        assert_eq!(FormatSplit::dragged(245., 120.), None);
        assert_eq!(FormatSplit::dragged(805., f32::NAN), None);
    }
}
