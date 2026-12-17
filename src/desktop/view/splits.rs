use super::*;
use panes::Action as V;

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
            .child(item("左右に分割", V::Right))
            .child(item("上下に分割", V::Below))
            .when(self.views.side().is_some(), |r| {
                r.child(item("分割を解除", V::Single))
            });
        let windows = row()
            .child(item("同じ文書を別窓で開く", V::Window))
            .child(item("新規メモを別窓で開く", V::New));
        card = card.child(split)
                .child("今のタブの原文をもう一つ表示します。主画面のタブを切り替えても、分割先には同じ文書が残ります。")
                .child(windows);
        card.child(
            div().text_xs().text_color(rgb(MUTED)).child(
                "同じ文書の編集・保存・履歴は共通です。別窓のタブとフォルダは独立しています。",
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
                .child(div().min_w_0().flex_1().truncate().child(name))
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
                    .flex_shrink_0()
                    .when(split.below, |d| d.h(ratio).w_full())
                    .when(!split.below, |d| d.w(ratio).h_full())
                    .child(
                        header("主画面", self.tab(), !focused)
                            .child(controls("−".into(), V::Resize(-10)))
                            .child(controls(format!("{}%", split.percent).into(), V::Resize(0)))
                            .child(controls("＋".into(), V::Resize(10)))
                            .id("primary-bar")
                            .overflow_x_scroll(),
                    )
                    .child(content),
            )
            .child(divider)
            .child(
                group()
                    .flex_1()
                    .child(
                        header("原文", tab, focused)
                            .child(controls("切替".into(), V::Focus))
                            .child(controls("解除".into(), V::Single))
                            .id("secondary-bar")
                            .overflow_x_scroll(),
                    )
                    .when(tab.file.is_streamed(), |d| {
                        let mut line = bar()
                            .id("side-page")
                            .overflow_x_scroll()
                            .h(px(32.))
                            .text_xs();
                        for (label, m) in pages::MOVES {
                            line = line.child(button(cx, label, Command::SidePage(Some(m)), false));
                        }
                        if tab.has_more() {
                            line = line.child(button(
                                cx,
                                if tab.loading.task.is_some() {
                                    "一時停止"
                                } else {
                                    "再開"
                                },
                                Command::SidePage(None),
                                false,
                            ));
                        }
                        d.child(line.child(if tab.has_more() {
                            tab.status()
                        } else {
                            peer.range_label()
                        }))
                    })
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .child(peer.input.clone()),
                    ),
            )
    }
}
