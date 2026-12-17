use super::*;
use find::{Action, Flag, Scope};

fn control(
    cx: &Context<Editor>,
    label: impl Into<SharedString>,
    action: Action,
    on: bool,
) -> impl IntoElement {
    let label = label.into();
    div()
        .id(label.clone())
        .flex_shrink_0()
        .cursor_pointer()
        .px_2()
        .py_1()
        .rounded_md()
        .when(on, |d| d.bg(rgb(OLIVE)).text_color(rgb(PAPER)))
        .when(!on, |d| d.hover(|s| s.bg(rgb(0xe9ecd9))))
        .child(label)
        .on_click(cx.listener(move |s, _, w, cx| s.dispatch(Command::Find(action), w, cx)))
}
fn field(input: &Entity<Input>) -> Div {
    div()
        .rounded_md()
        .border_1()
        .border_color(rgb(HAIR))
        .bg(rgb(PAPER))
        .h(px(32.))
        .min_w(px(92.))
        .flex_1()
        .child(input.clone())
}
fn line() -> Div {
    div().flex().items_center().gap_1().flex_shrink_0()
}
impl Editor {
    pub(super) fn find_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        let f = &self.find;
        let n = f.results.rows.len();
        let mut top = line()
            .flex_wrap()
            .child("検索")
            .child(field(&f.pattern))
            .child(control(cx, "前", Action::Step(false), false))
            .child(control(cx, "次", Action::Step(true), false));
        if f.scope.local() {
            top = top.child(control(cx, "置換", Action::ReplaceMode, f.replace));
        }
        top = top
            .child(control(
                cx,
                "一覧",
                Action::Results,
                f.expanded && !f.history_visible,
            ))
            .child(control(cx, "履歴", Action::History, f.history_visible))
            .when(f.busy(), |d| {
                d.child(control(cx, "中止", Action::Stop, false))
            })
            .child(control(cx, "閉じる", Action::Close, false));
        let mut options = line();
        for (label, scope) in [
            ("文書", Scope::Document),
            ("選択内", Scope::Selection),
            ("指定列", Scope::Column),
            ("全タブ", Scope::Tabs),
            ("Grep", Scope::Folder),
        ] {
            options = options.child(control(cx, label, Action::Scope(scope), f.scope == scope));
            if scope == Scope::Column && f.scope == scope {
                options = options.child(div().flex().w(px(54.)).child(field(&f.column).min_w_0()));
            }
        }
        options = options.child(div().w(px(1.)).h(px(16.)).mx_1().bg(rgb(HAIR)));
        let o = &f.options;
        for (label, flag, active) in [
            ("大小区別", Flag::Case, o.case),
            ("単語", Flag::Word, o.word),
            ("正規表現", Flag::Regex, o.regex),
            (r"\n \t", Flag::Escapes, o.escapes),
            ("全半角", Flag::Width, o.width),
            ("かな", Flag::Kana, o.kana),
            ("合成", Flag::Compose, o.compose),
        ] {
            options = options.child(control(cx, label, Action::Toggle(flag), active));
        }
        let mut bar = div()
            .id("find-bar")
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_1()
            .px_3()
            .py_2()
            .text_xs()
            .bg(rgb(OAT))
            .border_b_1()
            .border_color(rgb(HAIR))
            .child(top);
        if f.replace {
            let label = if f.confirm {
                format!("{n} 件を置換する")
            } else {
                "全置換".into()
            };
            bar = bar.child(
                line()
                    .flex_wrap()
                    .child("置換")
                    .child(field(&f.value))
                    .when(o.regex, |d| d.child("参照 $1, $2"))
                    .child(control(cx, "1件置換", Action::Apply(false), false))
                    .child(control(cx, label, Action::Apply(true), f.confirm)),
            );
        } else if f.scope == Scope::Folder {
            bar = bar.child(
                line()
                    .flex_wrap()
                    .child("場所")
                    .child(field(&f.directory))
                    .child(control(cx, "参照", Action::ChooseFolder, false))
                    .child("対象")
                    .child(div().flex().w(px(124.)).child(field(&f.mask)))
                    .child(control(
                        cx,
                        "再帰",
                        Action::Toggle(Flag::Recursive),
                        f.recursive,
                    ))
                    .child(control(cx, "実行", Action::Run, true)),
            );
        }
        let status = if f.busy() {
            "検索中…".into()
        } else if !f.status.is_empty() {
            f.status.clone()
        } else {
            let prefix = if f.results.partial {
                "一部のみ　"
            } else {
                ""
            };
            let current = f
                .current
                .map(|i| format!("{} / ", i + 1))
                .unwrap_or_default();
            format!("{prefix}{current}{n} 件　{}", f.results.detail)
        };
        let hint = if !f.status.is_empty() || f.results.partial {
            ""
        } else if o.regex || o.width || o.kana || o.compose {
            "正規表現と表記ゆれは併用できません"
        } else if f.scope == Scope::Folder {
            "対象例　*.txt;*.md"
        } else if f.scope == Scope::Column {
            "CSV・TSV の左からの列番号"
        } else {
            "Enter で次へ　Shift + Enter で前へ"
        };
        // Keep the column input's own scrollbar above the options scrollbar.
        bar.child(scrollbar::strip("search-options", options.pb(px(7.)), 39.))
            .child(scrollbar::strip(
                "search-status",
                line()
                    .pb_1()
                    .child(
                        div()
                            .flex_grow_1()
                            .flex_shrink_0()
                            .text_color(rgb(if f.results.partial || !f.status.is_empty() {
                                BROWN
                            } else {
                                OLIVE
                            }))
                            .child(status),
                    )
                    .child(div().flex_shrink_0().text_color(rgb(MUTED)).child(hint)),
                24.,
            ))
    }

    pub(super) fn find_results(&self, cx: &Context<Self>) -> impl IntoElement {
        let f = &self.find;
        let history = f.history_visible;
        let count = if history {
            f.history.len()
        } else {
            f.results.rows.len()
        };
        let mut pane = div()
            .id("find-results")
            .bg(rgb(PAPER))
            .text_xs()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(rgb(HAIR))
            .flex_shrink_0();
        if history {
            pane = pane.child(
                line()
                    .px_3()
                    .bg(rgb(OAT))
                    .child("検索・置換履歴（この起動中のみ）")
                    .child(control(cx, "履歴を消去", Action::Clear, false)),
            );
        }
        let list =
            aux_list::rows(
                if history { "history" } else { "matches" },
                count,
                cx.processor(move |s, range: Range<usize>, _, cx| {
                    range
                        .map(|i| {
                            let (label, cmd) = if history {
                                let item = &s.find.history[i];
                                (
                                    match &item.value {
                                        Some(value) => format!("{}　→　{value}", item.pattern),
                                        None => item.pattern.clone(),
                                    },
                                    Action::Recall(i),
                                )
                            } else {
                                (s.find.results.rows[i].label(), Action::Go(i))
                            };
                            div()
                                .id(("match", i))
                                .w_full()
                                .px_3()
                                .h(px(26.))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .when(!history && s.find.current == Some(i), |d| {
                                    d.bg(rgb(0xdce6bc))
                                })
                                .hover(|d| d.bg(rgb(0xffefcb)))
                                .child(label)
                                .on_click(cx.listener(move |s, _, w, cx| {
                                    s.dispatch(Command::Find(cmd), w, cx)
                                }))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .h(px(26. * count.min(5) as f32))
            .when(!history, |d| d.track_scroll(&f.scroll));
        pane.when(count > 0, |d| d.child(list))
    }
}
