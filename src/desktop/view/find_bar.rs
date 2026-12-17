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
            .child(tr!("検索", "Find", "查找", "찾기"))
            .child(field(&f.pattern))
            .child(control(
                cx,
                tr!("前", "Prev", "上一处", "이전"),
                Action::Step(false),
                false,
            ))
            .child(control(
                cx,
                tr!("次", "Next", "下一处", "다음"),
                Action::Step(true),
                false,
            ));
        if f.scope.local() {
            top = top.child(control(
                cx,
                tr!("置換", "Replace", "替换", "바꾸기"),
                Action::ReplaceMode,
                f.replace,
            ));
        }
        top = top
            .child(control(
                cx,
                tr!("一覧", "Results", "结果", "결과"),
                Action::Results,
                f.expanded && !f.history_visible,
            ))
            .child(control(
                cx,
                tr!("履歴", "History", "历史记录", "기록"),
                Action::History,
                f.history_visible,
            ))
            .when(f.busy(), |d| {
                d.child(control(
                    cx,
                    tr!("中止", "Stop", "停止", "중지"),
                    Action::Stop,
                    false,
                ))
            })
            .child(control(
                cx,
                tr!("閉じる", "Close", "关闭", "닫기"),
                Action::Close,
                false,
            ));
        let mut options = line();
        for (label, scope) in [
            (tr!("文書", "Document", "文档", "문서"), Scope::Document),
            (
                tr!("選択内", "Selection", "选区", "선택 영역"),
                Scope::Selection,
            ),
            (tr!("指定列", "Column", "指定列", "열 지정"), Scope::Column),
            (
                tr!("全タブ", "All tabs", "所有标签页", "모든 탭"),
                Scope::Tabs,
            ),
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
            (
                tr!("大小区別", "Match case", "区分大小写", "대소문자 구분"),
                Flag::Case,
                o.case,
            ),
            (
                tr!("単語", "Whole word", "全字匹配", "단어 단위"),
                Flag::Word,
                o.word,
            ),
            (
                tr!("正規表現", "Regex", "正则表达式", "정규식"),
                Flag::Regex,
                o.regex,
            ),
            (r"\n \t", Flag::Escapes, o.escapes),
            (
                tr!("全半角", "Fold width", "忽略全半角", "전각·반각 무시"),
                Flag::Width,
                o.width,
            ),
            (
                tr!("かな", "Fold kana", "忽略假名差异", "가나 구분 안 함"),
                Flag::Kana,
                o.kana,
            ),
            (
                tr!("合成", "Normalize", "规范化", "정규화"),
                Flag::Compose,
                o.compose,
            ),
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
                trf!(
                    "{n} 件を置換する",
                    "Replace {n} matches",
                    "替换 {n} 处",
                    "{n}개 바꾸기"
                )
            } else {
                tr!("全置換", "Replace all", "全部替换", "모두 바꾸기").into()
            };
            bar = bar.child(
                line()
                    .flex_wrap()
                    .child(tr!("置換", "Replace", "替换", "바꾸기"))
                    .child(field(&f.value))
                    .when(o.regex, |d| {
                        d.child(tr!(
                            "参照 $1, $2",
                            "Groups $1, $2",
                            "分组 $1, $2",
                            "그룹 $1, $2"
                        ))
                    })
                    .child(control(
                        cx,
                        tr!("1件置換", "Replace one", "替换一处", "하나 바꾸기"),
                        Action::Apply(false),
                        false,
                    ))
                    .child(control(cx, label, Action::Apply(true), f.confirm)),
            );
        } else if f.scope == Scope::Folder {
            bar = bar.child(
                line()
                    .flex_wrap()
                    .child(tr!("場所", "Folder", "文件夹", "폴더"))
                    .child(field(&f.directory))
                    .child(control(
                        cx,
                        tr!("参照", "Browse", "浏览", "찾아보기"),
                        Action::ChooseFolder,
                        false,
                    ))
                    .child(tr!("対象", "Files", "文件", "파일"))
                    .child(div().flex().w(px(124.)).child(field(&f.mask)))
                    .child(control(
                        cx,
                        tr!("再帰", "Subfolders", "含子文件夹", "하위 폴더 포함"),
                        Action::Toggle(Flag::Recursive),
                        f.recursive,
                    ))
                    .child(control(
                        cx,
                        tr!("実行", "Run", "执行", "실행"),
                        Action::Run,
                        true,
                    )),
            );
        }
        let status = if f.busy() {
            tr!("検索中…", "Searching…", "正在搜索…", "검색 중…").into()
        } else if !f.status.is_empty() {
            f.status.clone()
        } else {
            let prefix = if f.results.partial() {
                tr!("一部のみ　", "Partial · ", "部分结果　", "일부 결과　")
            } else {
                ""
            };
            let current = f
                .current
                .map(|i| format!("{} / ", i + 1))
                .unwrap_or_default();
            trf!(
                "{prefix}{current}{n} 件　{}",
                "{prefix}{current}{n} matches  {}",
                "{prefix}{current}{n} 处　{}",
                "{prefix}{current}{n}개　{}",
                f.results.detail()
            )
        };
        let hint = if !f.status.is_empty() || f.results.partial() {
            ""
        } else if o.regex || o.width || o.kana || o.compose {
            tr!(
                "正規表現と表記ゆれは併用できません",
                "Regex and normalized matching cannot be combined",
                "正则表达式与模糊匹配不能同时使用",
                "정규식과 표기 변형 검색은 함께 사용할 수 없습니다"
            )
        } else if f.scope == Scope::Folder {
            tr!(
                "対象例　*.txt;*.md",
                "Example  *.txt;*.md",
                "示例　*.txt;*.md",
                "예시　*.txt;*.md"
            )
        } else if f.scope == Scope::Column {
            tr!(
                "CSV・TSV の左からの列番号",
                "CSV/TSV column number from the left",
                "从左侧开始的 CSV/TSV 列号",
                "CSV·TSV 왼쪽부터 센 열 번호"
            )
        } else {
            tr!(
                "Enter で次へ　Shift + Enter で前へ",
                "Enter next · Shift+Enter previous",
                "Enter 下一处　Shift+Enter 上一处",
                "Enter 다음　Shift+Enter 이전"
            )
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
                            .text_color(rgb(if f.results.partial() || !f.status.is_empty() {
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
            .min_h_0();
        if history {
            pane = pane.child(
                line()
                    .px_3()
                    .bg(rgb(OAT))
                    .child(tr!(
                        "検索・置換履歴（この起動中のみ）",
                        "Find and replace history (this session)",
                        "查找和替换历史记录（仅本次会话）",
                        "찾기·바꾸기 기록(현재 세션)"
                    ))
                    .child(control(
                        cx,
                        tr!("履歴を消去", "Clear history", "清除历史记录", "기록 지우기"),
                        Action::Clear,
                        false,
                    )),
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
            .when(!history, |d| d.track_scroll(&f.scroll));
        // Constrain the virtual list itself, rather than clipping a fixed
        // five-row list. Keyboard navigation then uses the visible height.
        pane.when(count > 0, |d| {
            d.child(
                div()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .h(px(26. * count.min(5) as f32 + scrollbar::THICKNESS))
                    .child(list),
            )
        })
    }
}
