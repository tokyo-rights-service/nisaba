//! The folder list and its actions have one layout. Each window supplies
//! the tree, the active file and its own destination for clicks.
use super::*;
use crate::{icons::icon, workspace::Action as W};

pub(crate) const MIN_CONTENT: f32 = 400.;

struct Divider(EntityId);

// A fractional logical pixel beyond the available width would hide the whole
// tree. Leave the preference alone when a window itself becomes too narrow.
fn width_delta(current: u16, requested: f32, available: f32) -> i16 {
    if !requested.is_finite() || available < f32::from(current) {
        return 0;
    }
    (requested.round().min(available.floor()) - f32::from(current)) as i16
}

#[derive(Clone)]
pub(crate) enum Request {
    Work(W),
    Menu(PathBuf, bool),
    Error(String),
}

pub(crate) trait Host: Sized + 'static {
    fn tree(&self) -> &workspace::Workspace;
    fn tree_mut(&mut self) -> &mut workspace::Workspace;
    fn min_content(&self) -> f32 {
        MIN_CONTENT
    }
    fn active_path(&self) -> Option<&Path>;
    fn handle_tree(&mut self, request: Request, w: &mut Window, cx: &mut Context<Self>);
    fn layout_changed(&mut self, cx: &mut Context<Self>);
}

impl Host for Editor {
    fn tree(&self) -> &workspace::Workspace {
        &self.workspace
    }

    fn tree_mut(&mut self) -> &mut workspace::Workspace {
        &mut self.workspace
    }

    fn active_path(&self) -> Option<&Path> {
        self.tab().file.path()
    }

    fn handle_tree(&mut self, request: Request, w: &mut Window, cx: &mut Context<Self>) {
        match request {
            Request::Work(action) => self.dispatch(Command::Workspace(action), w, cx),
            Request::Menu(path, dir) => {
                self.dispatch(Command::Files(operations::Action::Select(path, dir)), w, cx)
            }
            Request::Error(message) => {
                self.notice = message;
                cx.notify();
            }
        }
    }

    fn layout_changed(&mut self, cx: &mut Context<Self>) {
        self.schedule(cx);
    }
}

fn drag_divider<T: Host>(
    host: &mut T,
    event: &DragMoveEvent<Divider>,
    w: &mut Window,
    cx: &mut Context<T>,
) {
    if event.drag(cx).0 != cx.entity_id() {
        return;
    }
    let current = host.tree().width;
    let requested = f32::from(event.event.position.x - event.bounds.origin.x);
    let available = f32::from(w.viewport_size().width) - host.min_content();
    // Avoid refreshing the file list or moving focus on every pointer event.
    host.tree_mut()
        .resize(width_delta(current, requested, available));
    if host.tree().width != current {
        host.layout_changed(cx);
        cx.notify();
    }
}

fn control<T: Host>(
    cx: &Context<T>,
    id: impl Into<ElementId>,
    glyph: &'static str,
    hint: impl Into<String>,
    request: Request,
    color: u32,
) -> Stateful<Div> {
    let hint = hint.into();
    div()
        .id(id)
        .size(px(28.))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded_md()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(HAIR)))
        .tooltip(move |_, cx| chrome::tip(hint.clone(), cx))
        .on_click(cx.listener(move |s, _, w, cx| {
            let mut action = request.clone();
            if let Request::Work(W::Resize(by)) = &mut action {
                let current = s.tree().width;
                let available = f32::from(w.viewport_size().width) - s.min_content();
                *by = width_delta(current, f32::from(current) + f32::from(*by), available);
                if *by == 0 {
                    return;
                }
            }
            s.handle_tree(action, w, cx)
        }))
        .child(icon(glyph, 15., color))
}

fn row<T: Host>(host: &T, index: usize, cx: &Context<T>) -> Div {
    use Request::*;
    let tree = host.tree();
    let item = &tree.rows[index];
    let path = &item.path;
    let selected = host.active_path() == Some(path);
    let (glyph, color) = if item.dir {
        (
            if item.expanded {
                "folder-open"
            } else {
                "folder"
            },
            0xba7310,
        )
    } else {
        match Mode::for_path(path) {
            Mode::Csv | Mode::Tsv => ("table-2", OLIVE),
            Mode::Text | Mode::Markdown => ("file-text", MUTED),
            _ => ("braces", 0xba7310),
        }
    };
    let open = if item.dir {
        W::Toggle(path.clone())
    } else {
        W::File(path.clone())
    };
    let full_name = path.to_string_lossy().into_owned();
    let entry = div()
        .id(("entry", index))
        .flex()
        .gap_1()
        .items_center()
        .h_full()
        .flex_1()
        .min_w_0()
        .cursor_pointer()
        .tooltip(move |_, cx| chrome::tip(full_name.clone(), cx))
        .on_click(cx.listener(move |s, _, w, cx| s.handle_tree(Work(open.clone()), w, cx)))
        .child(div().w(px(14.)).flex_shrink_0().when(item.dir, |d| {
            d.child(icon(
                if item.expanded {
                    "chevron-down"
                } else {
                    "chevron-right"
                },
                14.,
                MUTED,
            ))
        }))
        .child(icon(glyph, 15., color))
        .child(div().min_w_0().truncate().child(workspace::name(path)));

    let action = |id: &'static str, glyph, hint: &'static str, request, color, always: bool| {
        control(cx, (id, index), glyph, hint, request, color)
            .size(px(24.))
            .when(!always, |d| {
                d.invisible().group_hover("folder-entry", |s| s.visible())
            })
    };
    div()
        .flex()
        .items_center()
        .w(px(tree.width as f32 - 1.))
        .px(px(5.))
        .h(px(workspace::ROW_HEIGHT))
        .child(
            div()
                .group("folder-entry")
                .flex()
                .size_full()
                .items_center()
                .rounded_md()
                .pl(px(6. + item.depth.min(6) as f32 * 13.))
                .hover(|s| s.bg(rgb(0xe9ecd9)))
                .when(selected, |d| d.bg(rgb(0xe3e9d2)).text_color(rgb(OLIVE)))
                .when(item.root || selected, |d| {
                    d.font_weight(FontWeight::SEMIBOLD)
                })
                .child(entry)
                .child(action(
                    "operations",
                    "ellipsis",
                    if item.dir {
                        "フォルダの操作"
                    } else {
                        "ファイルの操作"
                    },
                    Menu(path.clone(), item.dir),
                    MUTED,
                    false,
                ))
                .when(item.dir, |d| {
                    d.child(action(
                        "favorite",
                        if item.favorite { "star-filled" } else { "star" },
                        if item.favorite {
                            "お気に入りから外す"
                        } else {
                            "お気に入りに追加"
                        },
                        Work(W::Favorite(path.clone())),
                        if item.favorite { 0xba7310 } else { MUTED },
                        item.favorite,
                    ))
                })
                .when(item.root, |d| {
                    d.child(action(
                        "remove",
                        "x",
                        "フォルダ一覧から外す",
                        Work(W::Remove(path.clone())),
                        MUTED,
                        false,
                    ))
                })
                .when_some(item.error.as_ref(), |d, message| {
                    d.child(action(
                        "folder-error",
                        "circle-dot",
                        "エラーの詳細",
                        Error(message.clone()),
                        BROWN,
                        true,
                    ))
                }),
        )
}

pub(crate) fn panel<T: Host>(
    host: &T,
    filter: &Entity<Input>,
    notice: &str,
    neutral: bool,
    add_hint: String,
    cx: &Context<T>,
) -> Stateful<Div> {
    use Request::Work;
    let tree = host.tree();
    let filtered = !filter.read(cx).text().is_empty();
    let tool =
        |name, hint: &'static str, action| control(cx, name, name, hint, Work(action), MUTED);
    let header = div()
        .flex()
        .items_center()
        .h(px(42.))
        .px_2()
        .flex_shrink_0()
        .text_color(rgb(MUTED))
        .child(
            div()
                .pl_2()
                .flex_1()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .child("フォルダ"),
        )
        .child(control(
            cx,
            "add",
            "folder-plus",
            add_hint,
            Work(W::Add),
            MUTED,
        ))
        .child(tool("refresh-cw", "フォルダツリーを更新", W::Refresh));
    let search = div()
        .mx_2()
        .mb_2()
        .pl_2()
        .rounded_md()
        .border_1()
        .border_color(rgb(HAIR))
        .bg(rgb(PAPER))
        .h(px(32.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .child(icon("search", 14., MUTED))
        .child(div().pl_1().text_xs().text_color(rgb(MUTED)).child("絞込"))
        .child(div().flex_1().h_full().min_w_0().child(filter.clone()))
        .when(filtered, |d| d.child(tool("x", "絞り込みを解除", W::Clear)));
    let footer = div()
        .flex_shrink_0()
        .border_t_1()
        .border_color(rgb(HAIR))
        .text_color(rgb(MUTED))
        .text_xs()
        .when(tree.loading > 0, |d| {
            d.child(div().px_3().py_1().child("フォルダを読み込み中…"))
        })
        .when(!notice.is_empty(), |d| {
            d.child(
                div()
                    .px_3()
                    .py_1()
                    .text_color(rgb(BROWN))
                    .child(notice.to_owned()),
            )
        })
        .child(
            div()
                .flex()
                .items_center()
                .px_2()
                .py_1()
                .when(host.active_path().is_some(), |d| {
                    d.child(tool("locate", "現在のファイルを表示", W::Reveal))
                        .child(tool("copy", "ファイルのパスをコピー", W::CopyPath))
                })
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .justify_center()
                        .when(!neutral, |d| d.child(icon("wheat", 22., 0x98784e))),
                )
                .child("表示幅")
                .child(tool("minus", "フォルダ欄を狭める", W::Resize(-24)))
                .child(tool("plus", "フォルダ欄を広げる", W::Resize(24))),
        );
    let mut pane = div()
        .id("folder-pane")
        .relative()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .h_full()
        .w(px(tree.width as f32))
        .bg(rgb(OAT))
        .overflow_hidden()
        .on_drag_move(cx.listener(drag_divider))
        .child(header)
        .child(search);
    if tree.rows.is_empty() {
        pane = pane.child(
            div()
                .flex_1()
                .min_h_0()
                .px_4()
                .py_3()
                .text_sm()
                .text_color(rgb(MUTED))
                .child(if filtered {
                    "一致するファイルがありません。"
                } else {
                    "上のフォルダ追加ボタンか、ドロップで開けます。"
                }),
        );
    } else {
        pane = pane.child(
            uniform_list(
                "folders",
                tree.rows.len(),
                cx.processor(|s, range: Range<usize>, _, cx| {
                    range.map(|i| row(s, i, cx)).collect()
                }),
            )
            .track_scroll(&tree.scroll)
            .on_scroll(cx.listener(|s, _, _, cx| s.layout_changed(cx)))
            .flex_1()
            .min_h_0(),
        );
    }
    pane.child(footer).child(
        div()
            .id("folder-divider")
            .absolute()
            .right_0()
            .top_0()
            .h_full()
            .w(px(6.))
            .border_r_1()
            .border_color(rgb(HAIR))
            .cursor_col_resize()
            .hover(|s| s.bg(rgb(OLIVE)).border_color(rgb(OLIVE)))
            .occlude()
            .on_drag(Divider(cx.entity_id()), |_, _, _, cx| cx.new(|_| Empty)),
    )
}

#[cfg(test)]
mod tests {
    use super::{MIN_CONTENT, width_delta, workspace};

    #[test]
    fn drag_respects_workspace_bounds_and_restores_the_preference() {
        let mut tree = workspace::Workspace::default();
        for (pointer, expected) in [(-50., 208), (320.6, 321), (2_000., 416)] {
            tree.resize(width_delta(tree.width, pointer, 900.));
            assert_eq!(tree.width, expected);
        }
        let mut restored = workspace::Workspace::default();
        restored.restore(tree.saved());
        assert_eq!(restored.width, tree.width);
    }

    #[test]
    fn narrow_windows_keep_the_tree_visible_without_losing_a_hidden_width() {
        let current = 232;
        for available in [650.75 - MIN_CONTENT, 790.75 - 540.] {
            assert_eq!(width_delta(current, 256., available), 18);
            assert_eq!(width_delta(current, 700., available), 18);
            assert_eq!(width_delta(250, 700., available), 0);
            assert_eq!(width_delta(250, 222., available), -28);
        }
        assert_eq!(width_delta(current, 212., 230.), 0);
        assert_eq!(width_delta(current, f32::NAN, 300.), 0);
    }
}
