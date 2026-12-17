use super::*;
mod aux_list;
mod find_bar;
mod grid;
mod json_pane;
mod notes;
pub(crate) mod sidebar;
mod splits;
pub(super) use grid::Grid;
pub(crate) use splits::{FormatSplit, pane_minimum};
mod macro_bar;
mod palette;
mod preferences_panel;
use crate::theme::rgb;
use unicode_segmentation::UnicodeSegmentation;

const OLIVE: u32 = 0x586531;
const HAIR: u32 = 0xe1ded2;
const PAPER: u32 = 0xfffefa;
const OAT: u32 = 0xf7f5ee;
const BROWN: u32 = 0x803f21;
const MUTED: u32 = 0x736e60;

fn bar() -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .px_3()
        .h(px(43.))
        .flex_shrink_0()
        .border_b_1()
        .border_color(rgb(HAIR))
}

fn button(
    cx: &Context<Editor>,
    label: impl Into<SharedString>,
    cmd: Command,
    active: bool,
) -> impl IntoElement {
    let label = label.into();
    div()
        .id(label.clone())
        .cursor_pointer()
        .px_3()
        .py_1()
        .rounded_md()
        .flex_shrink_0()
        .when(active, |d| d.bg(rgb(OLIVE)).text_color(rgb(PAPER)))
        .when(!active, |d| d.hover(|s| s.bg(rgb(0xe9ecd9))))
        .on_click(cx.listener(move |s, _, win, cx| s.dispatch(cmd.clone(), win, cx)))
        .child(label)
}

// Keep dialog contents at their natural height. Only the viewport shrinks,
// so a short window still exposes the last row of actions by scrolling.
fn scroll_card(id: &'static str, width: f32, card: Div) -> Div {
    scrollbar::vertical(id, div().w_full().child(card.w_full()), None)
        .w(px(width))
        .max_w_full()
        .max_h_full()
        .rounded_lg()
        .shadow_lg()
}

impl Editor {
    fn editor_panel(&self, panel: &Panel, cx: &Context<Self>) -> impl IntoElement {
        let input = self.input.read(cx);
        let title = |s| {
            div()
                .text_lg()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(BROWN))
                .child(s)
        };
        let mut card = div()
            .flex()
            .flex_col()
            .bg(rgb(PAPER))
            .gap_3()
            .p_5()
            .rounded_lg();
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap_2();
        match panel {
            Panel::Recovery => {
                let dirty = self
                    .tabs
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| t.file.document().dirty());
                let count = dirty.clone().count();
                card = card
                    .child(title(tr!(
                        "復旧と未保存の文書",
                        "Recovery and unsaved documents",
                        "恢复与未保存的文档",
                        "복구 및 저장하지 않은 문서"
                    )))
                    .child(self.recovery.status());
                if !self.recovery.warning.is_empty() {
                    card = card.child(
                        div()
                            .text_color(rgb(BROWN))
                            .child(self.recovery.warning.clone()),
                    );
                }
                if !self.recovery.report.is_empty() {
                    card = card.child(div().text_sm().p_2().rounded_md().bg(rgb(OAT)).child(trf!(
                        "今回の起動時　{}",
                        "At startup · {}",
                        "本次启动　{}",
                        "시작 시 · {}",
                        self.recovery.report
                    )));
                }
                card = card.child(trf!(
                    "全ウィンドウの未保存文書　{count} 件",
                    "Unsaved documents across all windows · {count}",
                    "所有窗口中未保存的文档　{count} 个",
                    "모든 창에서 저장하지 않은 문서 {count}개"
                ));
                for (index, tab) in dirty {
                    let doc = tab.file.document();
                    let revision = doc.revision();
                    let location = self.window_labels(index);
                    let label = format!("{}　{}　{} B", tab.title(), location, doc.buffer().len());
                    let path = tab
                        .file
                        .path()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| {
                            if tab.rescued.is_some() {
                                tr!(
                                    "救出した内容は別名で保存してください",
                                    "Save recovered content under a new name",
                                    "请将恢复的内容另存为新文件",
                                    "복구된 내용은 다른 이름으로 저장하세요"
                                )
                                .into()
                            } else {
                                let text = doc.buffer();
                                let mut end = text.len().min(120);
                                while !text.is_char_boundary(end) {
                                    end -= 1;
                                }
                                let preview =
                                    text.slice(0..end).map(|s| s.text()).unwrap_or_default();
                                let first = preview.trim().lines().next().unwrap_or("");
                                trf!(
                                    "保存先未指定　{first}",
                                    "No save location · {first}",
                                    "未指定保存位置　{first}",
                                    "저장 위치 미지정 · {first}"
                                )
                            }
                        });
                    card = card.child(
                        div()
                            .id(("unsaved", index))
                            .cursor_pointer()
                            .flex()
                            .flex_col()
                            .flex_shrink_0()
                            .p_2()
                            .rounded_md()
                            .bg(rgb(OAT))
                            .hover(|d| d.bg(rgb(HAIR)))
                            .child(div().text_color(rgb(OLIVE)).child(label))
                            .child(scrollbar::strip(
                                ("unsaved-path", index),
                                div().text_xs().child(path),
                                22.,
                            ))
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.dispatch(Command::ShowUnsaved(revision), w, cx)
                            })),
                    );
                }
                if self.recovery.enabled() {
                    card = card.child(div().text_xs().text_color(rgb(MUTED)).child(
                        tr!("確定済みの本文や変更、窓の状態を端末内に記録します。原本は更新しません。", "Records committed text, edits and window state locally. Original files stay unchanged.", "在本机记录已确认的文本、更改和窗口状态，不会修改原文件。", "확정한 본문, 변경 사항 및 창 상태를 기기에 기록합니다. 원본은 변경하지 않습니다."),
                    ));
                    if let Some(path) = placement::directory() {
                        card = card.child(
                            div()
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .child(path.join("recovery").display().to_string()),
                        );
                    }
                    actions = actions.child(button(
                        cx,
                        tr!("今すぐ記録", "Back up now", "立即记录", "지금 기록"),
                        Command::RecordSession,
                        false,
                    ));
                }
                actions = actions.child(button(
                    cx,
                    tr!("閉じる", "Close", "关闭", "닫기"),
                    Command::DismissPanel,
                    true,
                ));
            }
            Panel::Views => {
                card = card
                    .child(title(tr!(
                        "分割・別窓",
                        "Splits & windows",
                        "分屏与窗口",
                        "분할 및 별도 창"
                    )))
                    .child(self.view_choices(cx));
                actions = actions.child(button(
                    cx,
                    tr!("閉じる", "Close", "关闭", "닫기"),
                    Command::DismissPanel,
                    false,
                ));
            }
            Panel::Markdown(p) => {
                card = card
                    .child(title(tr!(
                        "Markdown 表として貼り付け",
                        "Paste as Markdown table",
                        "粘贴为 Markdown 表格",
                        "Markdown 표로 붙여넣기"
                    )))
                    .child(notes::paste_card(p, cx));
                actions = actions.child(button(
                    cx,
                    tr!("キャンセル", "Cancel", "取消", "취소"),
                    Command::DismissPanel,
                    false,
                ));
                if p.converted
                    .as_ref()
                    .is_ok_and(|c| !c.has_breaks || p.breaks)
                {
                    actions = actions.child(button(
                        cx,
                        tr!("貼り付け", "Paste", "粘贴", "붙여넣기"),
                        Command::Markdown(md::Action::Apply),
                        true,
                    ));
                }
            }
            Panel::Display => {
                let mut row = div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .bg(rgb(OAT))
                    .p_1()
                    .rounded_md();
                for (name, toggle) in input
                    .labels()
                    .into_iter()
                    .chain([(input.guide_label(), input::Toggle::Guide)])
                {
                    row = row.child(button(cx, name, Command::ToggleGuides(toggle), false));
                }
                let mut marks = div().flex().flex_wrap().gap_1();
                for (name, toggle, active) in input.choices() {
                    marks = marks.child(button(cx, name, Command::ToggleGuides(toggle), active));
                }
                card = card
                    .child(title(tr!("原文の表示設定", "Source view settings", "源文本显示设置", "원문 표시 설정")))
                    .child(row)
                    .child(
                        div()
                            .text_color(rgb(MUTED))
                            .text_xs()
                            .child(tr!("空白・改行記号　　選択した項目を表示します", "Show selected whitespace and line break markers", "显示选中的空白和换行标记", "선택한 공백 및 줄바꿈 기호 표시")),
                    )
                    .child(marks)
                    .child(
                        div()
                            .border_t_1()
                            .border_color(rgb(HAIR))
                            .pt_2()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(if cfg!(target_os = "macos") {
                                tr!("⌘＋クリックでカーソル追加　Option＋ドラッグで矩形選択　Esc で解除", "⌘+click adds a cursor · Option+drag selects a rectangle · Esc clears", "⌘+单击添加光标　Option+拖动矩形选择　Esc 取消", "⌘+클릭 커서 추가　Option+드래그 사각형 선택　Esc 해제")
                            } else {
                                tr!("Ctrl＋クリックでカーソル追加　Alt＋ドラッグで矩形選択　Esc で解除", "Ctrl+click adds a cursor · Alt+drag selects a rectangle · Esc clears", "Ctrl+单击添加光标　Alt+拖动矩形选择　Esc 取消", "Ctrl+클릭 커서 추가　Alt+드래그 사각형 선택　Esc 해제")
                            }),
                    );
                actions = actions
                    .child(button(
                        cx,
                        tr!("表示を初期化", "Reset display", "重置显示", "표시 초기화"),
                        Command::ToggleGuides(input::Toggle::Reset),
                        false,
                    ))
                    .child(div().flex_1())
                    .child(button(
                        cx,
                        tr!("すべての設定", "All settings", "全部设置", "모든 설정"),
                        Command::Keyboard(keyboard::Action::Preferences(
                            options_panel::Action::Open,
                        )),
                        false,
                    ))
                    .child(div().text_xs().text_color(rgb(MUTED)).child(tr!(
                        "変更は自動保存",
                        "Changes autosaved",
                        "自动保存更改",
                        "변경 사항 자동 저장"
                    )))
                    .child(button(
                        cx,
                        tr!("閉じる", "Close", "关闭", "닫기"),
                        Command::DismissPanel,
                        true,
                    ));
            }
            Panel::Existing(rev) => {
                card = card
                    .child(title(tr!(
                        "nisaba に未保存の変更があります",
                        "nisaba has unsaved changes",
                        "nisaba 中有未保存的更改",
                        "nisaba에 저장하지 않은 변경 사항이 있습니다"
                    )))
                    .child(
                        self.tabs
                            .iter()
                            .find(|t| t.file.document().same_document(*rev))
                            .map_or_else(
                                || {
                                    tr!(
                                        "文書が閉じられました",
                                        "The document was closed",
                                        "文档已关闭",
                                        "문서가 닫혔습니다"
                                    )
                                    .to_string()
                                },
                                Tab::title,
                            ),
                    )
                    .child(tr!(
                        "原本の再読み込みとセル移動を保留しました。編集中のタブを表示しますか？",
                        "Reload and cell navigation are on hold. Show the tab being edited?",
                        "已暂停重新加载原文件和单元格跳转。要显示正在编辑的标签页吗？",
                        "원본 다시 불러오기와 셀 이동을 보류했습니다. 편집 중인 탭을 표시할까요?"
                    ));
                actions = actions
                    .child(button(
                        cx,
                        tr!("キャンセル", "Cancel", "取消", "취소"),
                        Command::DismissPanel,
                        false,
                    ))
                    .child(button(
                        cx,
                        tr!(
                            "編集中のタブを表示",
                            "Show edited tab",
                            "显示编辑中的标签页",
                            "편집 중인 탭 보기"
                        ),
                        Command::Seere(seere::Action::Existing),
                        true,
                    ));
            }
            Panel::Seere(plan) => {
                use seere::Action::*;
                let link = |label, action, on| button(cx, label, Command::Seere(action), on);
                card = card.child(title(if plan.selection { tr!("選択範囲を seere にコピー", "Copy selection to seere", "将选区复制到 seere", "선택 영역을 seere로 복사") } else { tr!("seere で開く", "Open in seere", "在 seere 中打开", "seere에서 열기") }))
                  .child(scrollbar::strip("seere-title",div().child(self.seere_title(cx)),26.))
                  .child(div().flex().flex_wrap().gap_2()
                    .child(link("CSV",Csv,plan.layout.csv))
                    .child(link("TSV",Tsv,!plan.layout.csv))
                    .child(link(if plan.layout.header==0 {tr!("見出しなし", "No header", "无表头", "머리글 없음")} else {tr!("見出しあり", "Header", "有表头", "머리글 있음")},Header,plan.layout.header!=0)))
                  .child(div().text_sm().text_color(rgb(MUTED)).child(if plan.selection{
                     tr!("選択したテキストを指定の区切りで表として開きます。原本は変更しません。", "Open the selected text as a table with this delimiter. The original stays unchanged.", "用所选分隔符将选中的文本作为表格打开，不会修改原文件。", "선택한 텍스트를 지정한 구분 기호로 표로 엽니다. 원본은 변경하지 않습니다.")
                  } else if plan.dirty {
                     tr!("保存すると原本を開きます。一時コピーは現在の内容を渡し、編集状態を保ちます。", "Save to open the original, or send a temporary copy to keep editing here.", "保存后打开原文件。也可发送临时副本并保留当前编辑状态。", "저장하면 원본을 엽니다. 임시 사본을 보내면 현재 편집 상태가 유지됩니다.")
                  } else {
                     tr!("指定の区切りで保存済みの原本を開きます。", "Open the saved file with the selected delimiter.", "用所选分隔符打开已保存的原文件。", "저장한 원본을 지정한 구분 기호로 엽니다.")
                  }));
                actions = actions.child(button(
                    cx,
                    tr!("キャンセル", "Cancel", "取消", "취소"),
                    Command::DismissPanel,
                    false,
                ));
                if plan.dirty || plan.selection {
                    actions = actions.child(link(
                        tr!(
                            "一時コピーを渡す",
                            "Send temp copy",
                            "发送临时副本",
                            "임시 사본 보내기"
                        ),
                        Copy,
                        plan.selection,
                    ));
                }
                if !plan.selection {
                    actions = actions.child(link(
                        if plan.dirty {
                            tr!(
                                "保存して開く",
                                "Save and open",
                                "保存并打开",
                                "저장 후 열기"
                            )
                        } else {
                            tr!("原本を開く", "Open original", "打开原文件", "원본 열기")
                        },
                        Original,
                        true,
                    ));
                }
            }
            Panel::Paste(request) => {
                card=card.child(title(tr!("複数箇所への貼り付け", "Paste at multiple positions", "粘贴到多个位置", "여러 위치에 붙여넣기")))
                    .child(trf!("コピーした内容は {} 行、選択は {} か所です。各位置にすべての行を貼り付けますか？", "Copied {} lines for {} selections. Paste all lines at each position?", "已复制 {} 行，共有 {} 个选区。要在每个位置粘贴所有行吗？", "복사한 내용은 {}줄이고 선택 영역은 {}곳입니다. 각 위치에 모든 줄을 붙여넣을까요?",request.lines,input.selection_count()));
                actions = actions
                    .child(button(
                        cx,
                        tr!("キャンセル", "Cancel", "取消", "취소"),
                        Command::DismissPanel,
                        false,
                    ))
                    .child(button(
                        cx,
                        tr!(
                            "各位置に全文を貼り付け",
                            "Paste all at each position",
                            "在每处粘贴全部内容",
                            "각 위치에 모두 붙여넣기"
                        ),
                        Command::PasteAll,
                        true,
                    ));
            }
        }
        if !self.notice.is_empty() {
            card = card.child(div().text_color(rgb(BROWN)).child(self.notice.clone()));
        }
        div()
            .id("editor-panel")
            .absolute()
            .inset_0()
            .occlude()
            .track_focus(&self.file_focus)
            .bg(rgba(0x37251540))
            .flex()
            .items_center()
            .justify_center()
            .child(scroll_card("panel-card", 530., card.child(actions)))
    }

    fn file_dialog(&self, menu: &operations::Menu, cx: &Context<Self>) -> impl IntoElement {
        use file_ops::Operation::*;
        use operations::Action::*;
        let action =
            |label: &'static str, cmd, active| button(cx, label, Command::Files(cmd), active);
        let mut panel = div()
            .flex()
            .flex_col()
            .gap_3()
            .p_5()
            .bg(rgb(PAPER))
            .rounded_lg()
            .child(scrollbar::strip(
                "file-name",
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(BROWN))
                    .child(workspace::name(&menu.path)),
                32.,
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(menu.path.display().to_string()),
            );
        if menu.busy {
            panel = panel.child(tr!("処理中…", "Working…", "处理中…", "처리 중…"));
        } else if let Some(op) = menu.operation {
            let label = match op {
                NewFile => tr!("ファイルを作成", "Create file", "创建文件", "파일 만들기"),
                NewFolder => tr!(
                    "フォルダを作成",
                    "Create folder",
                    "创建文件夹",
                    "폴더 만들기"
                ),
                Duplicate => tr!("複製", "Duplicate", "创建副本", "복제"),
                Rename => tr!("名前を変更", "Rename", "重命名", "이름 바꾸기"),
                Trash => tr!(
                    "ごみ箱に移動",
                    "Move to trash",
                    "移至回收站",
                    "휴지통으로 이동"
                ),
                Browse => tr!("場所を開く", "Open location", "打开所在位置", "위치 열기"),
            };
            if op == Duplicate {
                panel = panel.child(tr!(
                    "保存済みの内容を同じフォルダに複製します。",
                    "Duplicate the saved file in the same folder.",
                    "在同一文件夹中复制已保存的内容。",
                    "저장한 내용을 같은 폴더에 복제합니다."
                ));
            }
            if op == Trash {
                panel = panel.child(if menu.dir {
                    tr!(
                        "配下の項目を含め、ごみ箱に移動しますか？",
                        "Move this folder and its contents to the trash?",
                        "将此文件夹及其内容移至回收站？",
                        "하위 항목을 포함해 휴지통으로 이동할까요?"
                    )
                } else {
                    tr!(
                        "ごみ箱に移動しますか？",
                        "Move to the trash?",
                        "移至回收站？",
                        "휴지통으로 이동할까요?"
                    )
                });
            }
            let mut blocked = false;
            if matches!(op, Trash | Rename) {
                let tabs: Vec<_> = self
                    .document_owner(cx)
                    .unwrap_or(self)
                    .tabs
                    .iter()
                    .filter(|t| t.file.path().is_some_and(|p| p.starts_with(&menu.path)))
                    .collect();
                if !tabs.is_empty() {
                    blocked = op == Trash;
                    let dirty = tabs.iter().filter(|t| t.file.document().dirty()).count();
                    panel = panel.child(div().text_color(rgb(BROWN)).child(trf!(
                        "対象のタブ {} 件（未保存 {} 件）　{}",
                        "Affected tabs · {} ({} unsaved) · {}",
                        "涉及 {} 个标签页（{} 个未保存）　{}",
                        "관련 탭 {}개 (미저장 {}개) · {}",
                        tabs.len(),
                        dirty,
                        if op == Trash {
                            tr!(
                                "先に閉じてください",
                                "Close them first",
                                "请先关闭",
                                "먼저 닫으세요"
                            )
                        } else {
                            tr!(
                                "変更後も編集を継続できます",
                                "You can continue editing",
                                "更改后可继续编辑",
                                "변경 후에도 편집할 수 있습니다"
                            )
                        }
                    )));
                }
            }
            if menu.naming() {
                panel = panel.child(
                    div()
                        .h(px(36.))
                        .border_1()
                        .border_color(rgb(OLIVE))
                        .rounded_md()
                        .child(self.file_name.clone()),
                );
            }
            panel = panel.child(
                div()
                    .flex()
                    .justify_end()
                    .flex_wrap()
                    .gap_2()
                    .child(action(
                        tr!("キャンセル", "Cancel", "取消", "취소"),
                        Cancel,
                        false,
                    ))
                    .when(!blocked, |d| d.child(action(label, Confirm, true))),
            );
        } else {
            let mut items = div().flex().flex_wrap().gap_2();
            if menu.dir {
                items = items
                    .child(action(
                        tr!("新規ファイル", "New file", "新建文件", "새 파일"),
                        Choose(NewFile),
                        true,
                    ))
                    .child(action(
                        tr!("新規フォルダ", "New folder", "新建文件夹", "새 폴더"),
                        Choose(NewFolder),
                        false,
                    ));
            } else {
                items = items.child(action(
                    tr!("複製", "Duplicate", "创建副本", "복제"),
                    Choose(Duplicate),
                    false,
                ));
            }
            items = items
                .child(action(
                    tr!("名前変更", "Rename", "重命名", "이름 변경"),
                    Choose(Rename),
                    false,
                ))
                .child(action(
                    tr!("場所を開く", "Open location", "打开所在位置", "위치 열기"),
                    Choose(Browse),
                    false,
                ))
                .child(action(
                    tr!(
                        "フルパスをコピー",
                        "Copy full path",
                        "复制完整路径",
                        "전체 경로 복사"
                    ),
                    CopyPath,
                    false,
                ))
                .child(action(
                    tr!("ごみ箱へ…", "Move to trash…", "移至回收站…", "휴지통으로…"),
                    Choose(Trash),
                    false,
                ));
            panel = panel
                .child(items)
                .child(div().flex().justify_end().child(action(
                    tr!("キャンセル", "Cancel", "取消", "취소"),
                    Cancel,
                    false,
                )));
        }
        if !self.notice.is_empty() {
            panel = panel.child(div().text_color(rgb(BROWN)).child(self.notice.clone()));
        }
        div()
            .absolute()
            .inset_0()
            .occlude()
            .track_focus(&self.file_focus)
            .bg(rgba(0x37251540))
            .flex()
            .items_center()
            .justify_center()
            .child(scroll_card("file-card", 490., panel))
    }

    fn top(&self, cx: &Context<Self>) -> Div {
        let mut line = bar().bg(rgb(OAT)).child(
            div()
                .text_color(rgb(BROWN))
                .text_xl()
                .font_weight(FontWeight::BOLD)
                .mr_4()
                .id("nisaba-palette")
                .cursor_pointer()
                .on_click(cx.listener(|s, _, w, cx| {
                    s.dispatch(Command::Keyboard(keyboard::Action::Palette), w, cx)
                }))
                .child("nisaba"),
        );
        if let Some(confirm) = self.confirm {
            if let Confirm::Tab(revision) = confirm {
                let visible = || self.tabs.iter().filter(|t| !t.views.hidden);
                let Some((index, tab)) = visible()
                    .enumerate()
                    .find(|(_, t)| t.file.document().revision() == revision)
                else {
                    return line.child(button(
                        cx,
                        tr!("戻る", "Back", "返回", "뒤로"),
                        Command::CancelQuit,
                        true,
                    ));
                };
                let title = tab.file.path().map_or_else(
                    || tab.title(),
                    |p| workspace::tab_label(p, visible().filter_map(|t| t.file.path())),
                );
                let text = trf!(
                    "未保存  ・  {}  {}",
                    "Unsaved · {}  {}",
                    "未保存 · {}  {}",
                    "미저장 · {}  {}",
                    index + 1,
                    title
                );
                return line
                    .child(
                        scrollbar::horizontal(
                            "confirm-title",
                            div()
                                .id("confirm-tab")
                                .flex_shrink_0()
                                .child(text.clone())
                                .tooltip(move |_, cx| chrome::tip(text.clone(), cx)),
                        )
                        .w(px(262.))
                        .h(px(28.))
                        .flex_shrink_0(),
                    )
                    .child(button(
                        cx,
                        if self.recovery.protected() {
                            tr!(
                                "今回の変更を破棄して閉じる",
                                "Discard recent edits and close",
                                "放弃本次更改并关闭",
                                "이번 변경 사항을 버리고 닫기"
                            )
                        } else {
                            tr!(
                                "破棄して閉じる",
                                "Discard and close",
                                "放弃并关闭",
                                "버리고 닫기"
                            )
                        },
                        Command::DiscardTab(revision),
                        false,
                    ))
                    .child(button(
                        cx,
                        tr!("戻る", "Back", "返回", "뒤로"),
                        Command::CancelQuit,
                        true,
                    ));
            }
            let keep = self.recovery.enabled();
            line = line.child(tr!(
                "作業を終了しますか？",
                "Quit nisaba?",
                "退出 nisaba？",
                "작업을 종료할까요?"
            ));
            if keep {
                line = line.child(button(
                    cx,
                    tr!(
                        "作業を残して終了",
                        "Keep work and quit",
                        "保留工作并退出",
                        "작업 유지 후 종료"
                    ),
                    Command::KeepAndQuit,
                    true,
                ));
            }
            return line
                .child(button(
                    cx,
                    if self.recovery.protected() {
                        tr!(
                            "今回の変更を破棄して終了",
                            "Discard recent edits and quit",
                            "放弃本次更改并退出",
                            "이번 변경 사항을 버리고 종료"
                        )
                    } else {
                        tr!(
                            "すべて破棄して終了",
                            "Discard all and quit",
                            "全部放弃并退出",
                            "모두 버리고 종료"
                        )
                    },
                    Command::DiscardAndQuit,
                    false,
                ))
                .child(button(
                    cx,
                    tr!("戻る", "Back", "返回", "뒤로"),
                    Command::CancelQuit,
                    !keep,
                ));
        }
        if let Some(draft) = &self.draft {
            return line
                .child(button(
                    cx,
                    tr!("適用", "Apply", "应用", "적용"),
                    Command::Apply,
                    true,
                ))
                .child(button(
                    cx,
                    tr!("キャンセル", "Cancel", "取消", "취소"),
                    Command::Cancel,
                    false,
                ))
                .child(
                    scrollbar::horizontal(
                        "draft-label",
                        div()
                            .whitespace_nowrap()
                            .flex_shrink_0()
                            .child(draft.label.clone()),
                    )
                    .flex_1()
                    .h(px(28.)),
                );
        }
        line
    }

    fn tabs(&self, bars: &chrome::Bars<'_>, cx: &Context<Self>) -> Div {
        let visible = || {
            self.tabs
                .iter()
                .enumerate()
                .filter(|(_, t)| !t.views.hidden)
        };
        let labels = visible().map(|(i, tab)| chrome::TabLabel {
            index: i,
            revision: tab.file.document().revision(),
            mode: tab.mode,
            pinned: tab.pinned,
            dirty: tab.file.document().dirty(),
            title: tab.file.path().map_or_else(
                || tab.title(),
                |path| workspace::tab_label(path, visible().filter_map(|(_, t)| t.file.path())),
            ),
        });
        bars.tabs(labels, self.active, &self.workspace.tabs, cx)
    }

    fn sidebar(&self, cx: &Context<Self>) -> impl IntoElement {
        sidebar::panel(
            self,
            &self.filter,
            "",
            self.input.read(cx).settings().options.neutral,
            chrome::hint(
                self,
                "folder.add",
                tr!("フォルダを追加", "Add folder", "添加文件夹", "폴더 추가"),
            ),
            cx,
        )
    }

    fn focus_format(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        if !self.table_visible() && self.grid.focus.is_focused(win) {
            self.input.update(cx, |i, cx| i.focus(win, cx));
        }
        if self.tree_only() && self.input.read(cx).focused(win) {
            self.tree.focus.focus(win, cx);
        } else if self.tree.focus.is_focused(win)
            && (self.tab().mode.dialect().is_none()
                || self.tab().tree.layout == tree::Layout::Source
                || self.draft.is_some())
        {
            self.input.update(cx, |i, cx| i.focus(win, cx));
        }
        if self.preview_only() && self.input.read(cx).focused(win) {
            self.preview.focus.focus(win, cx);
        } else if !self.preview_only() && self.preview.focus.is_focused(win) {
            self.input.update(cx, |i, cx| i.focus(win, cx));
        }
        if self.table_only() && self.input.read(cx).focused(win) {
            self.grid.focus.focus(win, cx);
        }
    }

    fn field_key(&mut self, ev: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let s = self;
        if s.draft.is_some() && !ev.prefer_character_input && !s.input.read(cx).composing() {
            let key = ev.keystroke.key.as_str();
            let mods = ev.keystroke.modifiers;
            if (key == "escape" && !mods.modified()) || (key == "enter" && mods.secondary(cx)) {
                w.prevent_default();
                cx.stop_propagation();
                if !ev.is_held {
                    s.dispatch(
                        if key == "escape" {
                            Command::Cancel
                        } else {
                            Command::Apply
                        },
                        w,
                        cx,
                    );
                }
                return true;
            }
        }
        false
    }

    fn edit_content(&mut self, width: f32, cx: &mut Context<Self>) -> Div {
        let content = div().flex().flex_1().min_w_0().min_h_0().overflow_hidden();
        if self.draft.is_none() && (self.preview_only() || self.tree_only() || self.table_only()) {
            return content.child(self.pane(width, cx));
        }
        let split = self.draft.is_none()
            && match self.tab().mode {
                Mode::Text => false,
                Mode::Markdown => self.tab().md.layout == md::Layout::Split,
                m if m.dialect().is_some() => self.tab().tree.layout == tree::Layout::Split,
                _ => self.table_visible(),
            };
        let widths = split.then(|| self.tab().format_split.columns(width));
        let input = self.input.read(cx);
        let content = content.child(
            div()
                .map(|d| match widths {
                    Some((left, _)) => d.flex_shrink_0().w(px(left)),
                    None => d.flex_1(),
                })
                .min_w_0()
                .relative()
                .h_full()
                .child(self.input.clone())
                .when(
                    self.projection.is_none()
                        && input.settings().options.character
                        && input.text().is_empty()
                        && !input.composing()
                        && self.tab().file.path().is_none()
                        && self.draft.is_none(),
                    |d| {
                        let side = px(232.);
                        d.child(
                            img(self.artwork.clone())
                                .absolute()
                                .top(px(99.))
                                .left(relative(0.5))
                                .ml(-side / 2.)
                                .size(side),
                        )
                    },
                ),
        );
        if let Some((_, right)) = widths {
            self.format_columns(content, right, cx)
        } else {
            content
        }
    }

    fn editor_column(&self, d: Div, content: Div, cx: &Context<Self>) -> Div {
        d.when(self.draft.is_some() || !self.retry.is_empty(), |d| {
            d.child(self.modes(cx))
        })
        .when(
            self.projection.is_none()
                && self.draft.is_none()
                && self.retry.is_empty()
                && self.tab().file.is_streamed(),
            |d| d.child(chrome::stream(self.tab(), cx)),
        )
        .when(
            self.tab().mode.dialect().is_some() && self.draft.is_none(),
            |d| d.child(self.json_tools(cx)),
        )
        .when(
            self.tab().mode == Mode::Markdown && !self.preview_only(),
            |d| d.child(self.markdown_tools(cx)),
        )
        .when(self.macros.visible, |d| {
            d.child(scrollbar::vertical(
                "macro-scroll",
                div().w_full().child(self.macro_bar(cx)),
                None,
            ))
        })
        .when(self.find.visible, |d| {
            d.child(scrollbar::vertical(
                "find-scroll",
                div().w_full().child(self.find_bar(cx)),
                None,
            ))
        })
        // Share the shrinkage with the tools when both are open or the
        // window is short. A zero flex basis would collapse the editor first.
        .child(content.when(self.find.visible || self.macros.visible, |d| {
            d.flex_basis(px(150.))
        }))
        .when(
            self.find.visible && (self.find.expanded || self.find.history_visible),
            |d| d.child(self.find_results(cx)),
        )
    }

    fn modal_key(&mut self, ev: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let s = self;
        if s.panel.is_some() {
            cx.stop_propagation();
            w.prevent_default();
            if ev.keystroke.key == "escape" {
                s.dispatch(Command::DismissPanel, w, cx);
            } else if !ev.is_held && ev.keystroke.key == "enter" {
                if matches!(s.panel, Some(Panel::Markdown(_))) {
                    s.dispatch(Command::Markdown(md::Action::Apply), w, cx);
                    return true;
                }
                use seere::Action::*;
                let action = match &s.panel {
                    Some(Panel::Existing(_)) => Existing,
                    Some(Panel::Seere(p)) if p.selection => Copy,
                    Some(Panel::Seere(_)) => Original,
                    _ => return true,
                };
                s.dispatch(Command::Seere(action), w, cx);
            }
            return true;
        }
        if let Some(menu) = &s.file_menu {
            if !menu.busy && !s.file_name.read(cx).composing() {
                let action = match ev.keystroke.key.as_str() {
                    "escape" => operations::Action::Cancel,
                    "enter" if menu.naming() => operations::Action::Confirm,
                    _ => return true,
                };
                cx.stop_propagation();
                w.prevent_default();
                s.dispatch(Command::Files(action), w, cx);
            }
            return true;
        }
        false
    }
    fn focus_dialog(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        if self.keyboard.page == Some(keyboard::Page::Preferences)
            && self.file_focus.is_focused(win)
            && matches!(
                self.preferences.screen,
                options_panel::Screen::List | options_panel::Screen::Transfer(_)
            )
        {
            self.preference_focus(win, cx);
        }
        if self.panel.is_some() && !self.file_focus.is_focused(win) {
            self.file_focus.focus(win, cx);
        }
        if std::mem::take(&mut self.restore_focus)
            && self.file_menu.is_none()
            && self.keyboard.page.is_none()
        {
            self.input.update(cx, |input, cx| input.focus(win, cx));
        }
    }

    fn render_format(&mut self, win: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        self.focus_dialog(win, cx);
        self.focus_format(win, cx);
        let content = self.edit_content(self.projection.as_ref().unwrap().width, cx);
        let mut column = div().flex().flex_col().size_full().relative();
        if let Some(draft) = &self.draft {
            column = column.child(
                bar()
                    .bg(rgb(OAT))
                    .child(button(
                        cx,
                        tr!("適用", "Apply", "应用", "적용"),
                        Command::Apply,
                        true,
                    ))
                    .child(button(
                        cx,
                        tr!("キャンセル", "Cancel", "取消", "취소"),
                        Command::Cancel,
                        false,
                    ))
                    .child(
                        scrollbar::horizontal(
                            "draft-label",
                            div()
                                .whitespace_nowrap()
                                .flex_shrink_0()
                                .child(draft.label.clone()),
                        )
                        .flex_1()
                        .h(px(28.)),
                    ),
            );
        }
        self.editor_column(column, content, cx)
            .when_some(self.keyboard.page, |d, p| {
                if p == keyboard::Page::Preferences {
                    d.child(self.preferences_panel(win, cx))
                } else {
                    d.child(self.palette(p, win, cx))
                }
            })
            .when(!self.notice.is_empty(), |d| {
                d.child(scrollbar::vertical(
                    "window-notice",
                    div()
                        .w_full()
                        .px_3()
                        .text_xs()
                        .text_color(rgb(BROWN))
                        .child(self.notice.clone()),
                    None,
                ))
            })
            .when_some(self.panel.as_ref(), |d, p| {
                d.child(self.editor_panel(p, cx))
            })
            .when_some(self.file_menu.as_ref(), |d, m| {
                d.child(self.file_dialog(m, cx))
            })
            .id("window-format")
            .capture_key_down(cx.listener(|s, ev: &KeyDownEvent, w, cx| {
                if s.keyboard.page.is_some() {
                    s.capture_panel_key(ev, w, cx);
                } else if s.file_menu.is_none() && s.panel.is_none() && !s.field_key(ev, w, cx) {
                    s.view_enter(ev, w, cx);
                }
            }))
            .on_key_down(cx.listener(|s, ev: &KeyDownEvent, w, cx| {
                if s.keyboard.page.is_some() {
                    return;
                }
                if s.macros.playing() && ev.keystroke.key == "escape" {
                    w.prevent_default();
                    cx.stop_propagation();
                    s.dispatch(Command::Macro(automation::Action::Stop), w, cx);
                } else if !s.modal_key(ev, w, cx)
                    && s.draft.is_none()
                    && !s.tree_key(ev, w, cx)
                    && !s.grid_key(ev, w, cx)
                    && !s.macro_keys(ev, w, cx)
                {
                    s.find_keys(ev, w, cx);
                }
            }))
    }

    fn modes(&self, cx: &Context<Self>) -> impl IntoElement {
        scrollbar::strip("mode-tools", self.mode_row(cx), 43.)
    }
    fn mode_row(&self, cx: &Context<Self>) -> Div {
        let mut line = bar();
        if let Some(draft) = &self.draft {
            if let Target::Token(n, kind) = &draft.target {
                return self.json_field(line, n, *kind, cx);
            }
            return line.child(if cfg!(target_os = "macos") {
                tr!(
                    "セルの内容を編集　·　⌘ Enter で適用　Esc で取消",
                    "Edit cell · ⌘ Enter to apply · Esc to cancel",
                    "编辑单元格　·　⌘ Enter 应用　Esc 取消",
                    "셀 편집 · ⌘ Enter 적용　Esc 취소"
                )
            } else {
                tr!(
                    "セルの内容を編集　·　Ctrl+Enter で適用　Esc で取消",
                    "Edit cell · Ctrl+Enter to apply · Esc to cancel",
                    "编辑单元格　·　Ctrl+Enter 应用　Esc 取消",
                    "셀 편집 · Ctrl+Enter 적용　Esc 취소"
                )
            });
        }
        if let Some(path) = self.retry.front() {
            let label = workspace::tab_label(path, self.retry.iter().map(PathBuf::as_path));
            line = line.child(
                div()
                    .min_w(px(100.))
                    .flex_grow_1()
                    .flex_shrink_0()
                    .child(trf!(
                        "{}　文字コード指定（残り{}件）",
                        "{} · Encoding ({} left)",
                        "{}　指定编码（剩余 {} 个）",
                        "{} · 인코딩 지정 ({}개 남음)",
                        label,
                        self.retry.len()
                    )),
            );
            for ch in [
                Charset::Utf8,
                Charset::Cp932,
                Charset::EucJp,
                Charset::Iso2022Jp,
                Charset::Utf16Le,
                Charset::Utf16Be,
            ] {
                line = line.child(button(cx, ch.name(), Command::Retry(ch), false))
            }
            return line.child(button(
                cx,
                tr!("取消", "Cancel", "取消", "취소"),
                Command::Dismiss,
                false,
            ));
        }
        line
    }

    fn pane(&mut self, width: f32, cx: &mut Context<Self>) -> Div {
        match self.tab().mode {
            Mode::Tsv | Mode::Csv => self.table_pane(width, cx),
            Mode::Markdown => self.markdown_pane(cx),
            Mode::Text => unreachable!(),
            _ => self.json_pane(cx),
        }
    }
}

impl Render for Editor {
    fn render(&mut self, win: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_language(win, cx);
        let options = &self.input.read(cx).settings().options;
        theme::activate(
            options.neutral,
            match options.tone {
                preferences::Tone::System => matches!(
                    win.appearance(),
                    WindowAppearance::Dark | WindowAppearance::VibrantDark
                ),
                preferences::Tone::Light => false,
                preferences::Tone::Dark => true,
            },
        );
        if self.projection.is_some() {
            return self.render_format(win, cx);
        }
        self.focus_dialog(win, cx);
        let show_tree = self.workspace.sidebar
            && win.viewport_size().width >= px(self.workspace.width as f32 + sidebar::MIN_CONTENT);
        if !show_tree && self.filter.read(cx).focused(win) && !self.filter.read(cx).composing() {
            self.input.update(cx, |input, cx| input.focus(win, cx));
        }
        self.focus_format(win, cx);
        let width = f32::from(win.viewport_size().width)
            - if show_tree {
                self.workspace.width as f32
            } else {
                0.
            };
        let ratio = self
            .split()
            .filter(|s| !s.below)
            .map_or(1., |s| f32::from(s.percent) / 100.);
        let stack_gutter = if self.draft.is_none() && self.split().is_some_and(|s| s.below) {
            scrollbar::THICKNESS
        } else {
            0.
        };
        let mut content = self.edit_content(width * ratio - stack_gutter, cx);
        let secondary = self.views.side_focused(win, cx) && self.draft.is_none();
        if self.draft.is_none() && self.views.side().is_some() {
            if (secondary || self.input.read(cx).focused(win))
                && self.split().is_some_and(|s| s.focused != secondary)
            {
                for t in &mut self.tabs {
                    if let Some(split) = &mut t.views.split {
                        split.focused = secondary;
                    }
                }
                self.schedule(cx);
            }
            content = self.split_content(content, secondary, cx);
        }
        let modal = self.draft.is_some()
            || self.confirm.is_some()
            || self.file_menu.is_some()
            || self.panel.is_some()
            || self.keyboard.page.is_some();
        if modal {
            self.menu = Default::default();
        }
        let input = if secondary {
            self.views.side().unwrap().input.read(cx)
        } else {
            self.input.read(cx)
        };
        let position = if self.draft.is_some() {
            trf!(
                "{} 文字",
                "{} chars",
                "{} 个字符",
                "{}자",
                input.text().graphemes(true).count()
            )
        } else {
            input.status()
        };
        let file = if secondary {
            &self.side_tab().unwrap().file
        } else {
            &self.tab().file
        };
        let bars = chrome::Bars {
            editor: self,
            state: &self.menu,
            workspace: &self.workspace,
            width: win.viewport_size().width.into(),
            height: win.viewport_size().height.into(),
            pinned: self.tab().pinned,
            split: self.views.side().is_some(),
            side: secondary,
            window: win,
            filter: self.filter.read(cx).focused(win),
        };
        let footer = bar()
            .h(px(32.))
            .bg(rgb(OAT))
            .text_xs()
            .child(div().flex_shrink_0().child(position))
            .when(self.draft.is_none(), |d| {
                d.children(input.labels().into_iter().map(|(label, toggle)| {
                    div()
                        .id(label)
                        .px_1()
                        .cursor_pointer()
                        .text_color(rgb(OLIVE))
                        .hover(|s| s.bg(rgb(HAIR)))
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.dispatch(Command::ToggleGuides(toggle), w, cx)
                        }))
                        .child(label)
                }))
            })
            .when(self.draft.is_none(), |d| {
                d.child(button(
                    cx,
                    tr!("表示設定", "Display", "显示设置", "표시 설정"),
                    Command::Display,
                    false,
                ))
            })
            .when(self.draft.is_none() && self.confirm.is_none(), |d| {
                d.child(button(
                    cx,
                    tr!("復旧", "Recovery", "恢复", "복구"),
                    Command::Recovery,
                    false,
                ))
            })
            .when(!self.recovery.warning.is_empty(), |s| {
                s.child(
                    div()
                        .text_color(rgb(BROWN))
                        .flex_shrink_0()
                        .child(self.recovery.warning.clone()),
                )
            })
            .child(
                div()
                    .flex_grow_1()
                    .ml_3()
                    .text_color(rgb(if self.notice.is_empty() { MUTED } else { BROWN }))
                    .flex_shrink_0()
                    .child(if self.notice.is_empty() {
                        if file.is_streamed() && self.draft.is_none() {
                            let range = if secondary {
                                self.views.side().unwrap().page.clone()
                            } else {
                                self.tab().visible()
                            };
                            trf!(
                                "表示範囲 {}–{} B ／ 既読本文 {} B",
                                "Viewing {}–{} B / Loaded {} B",
                                "显示 {}–{} B ／ 已读正文 {} B",
                                "표시 범위 {}–{} B / 읽은 본문 {} B",
                                range.start,
                                range.end,
                                file.document().buffer().len()
                            )
                        } else {
                            file.path()
                                .map(|p| p.display().to_string())
                                .unwrap_or_default()
                        }
                    } else {
                        self.notice.clone()
                    }),
            )
            .child(self.tab().mode.name())
            .child(div().ml_3().child(file.codec().charset.name()))
            .when(file.codec().bom, |d| d.child("BOM"));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(PAPER))
            .text_color(rgb(0x352f27))
            .text_sm()
            .font_family(crate::language::family())
            .id("editor")
            .on_drop(cx.listener(|s, paths: &ExternalPaths, win, cx| {
                if s.ready_to_open(cx).is_err() {
                    return;
                }
                s.open_paths(paths.paths().to_vec(), cx);
                s.input.update(cx, |input, cx| input.focus(win, cx));
            }))
            .capture_key_down(cx.listener(|s, ev: &KeyDownEvent, w, cx| {
                if s.menu.visible() || s.field_key(ev, w, cx) {
                    return;
                }
                if s.markdown_enter(ev, w, cx) {
                    return;
                }
                s.capture_panel_key(ev, w, cx);
            }))
            .on_key_down(cx.listener(|s, ev: &KeyDownEvent, w, cx| {
                if s.keyboard.page.is_some() {
                    return;
                }
                if s.modal_key(ev, w, cx) {
                    return;
                }
                let mods = ev.keystroke.modifiers;
                if s.macros.playing() && ev.keystroke.key == "escape" {
                    w.prevent_default();
                    cx.stop_propagation();
                    s.dispatch(Command::Macro(automation::Action::Stop), w, cx);
                    return;
                }
                use workspace::Action::Clear;
                if s.filter.read(cx).focused(w) {
                    if !s.filter.read(cx).composing()
                        && matches!(ev.keystroke.key.as_str(), "escape" | "enter" | "tab")
                    {
                        w.prevent_default();
                        cx.stop_propagation();
                        if ev.keystroke.key == "escape" {
                            s.dispatch(Command::Workspace(Clear), w, cx);
                        } else {
                            s.input.update(cx, |input, cx| input.focus(w, cx));
                        }
                    }
                    return;
                }
                if s.tree_key(ev, w, cx) || s.grid_key(ev, w, cx) {
                    return;
                }
                if s.macro_keys(ev, w, cx) {
                    return;
                }
                if s.find_keys(ev, w, cx) {
                    return;
                }
                if s.draft.is_some() || s.confirm.is_some() || ev.prefer_character_input {
                    return;
                }
                if !mods.modified() && matches!(ev.keystroke.key.as_str(), "pageup" | "pagedown") {
                    let side = s.views.side_focused(w, cx);
                    if (side && s.side_tab().is_some_and(|t| t.file.is_streamed()))
                        || ((s.input.read(cx).focused(w) || s.grid.focus.is_focused(w))
                            && s.tab().file.is_streamed())
                    {
                        w.prevent_default();
                        cx.stop_propagation();
                        let m = if ev.keystroke.key == "pageup" {
                            pages::Move::Back
                        } else {
                            pages::Move::Forward
                        };
                        s.dispatch(
                            if side {
                                Command::SidePage(Some(m))
                            } else {
                                Command::Navigate(m)
                            },
                            w,
                            cx,
                        );
                        return;
                    }
                }
                s.mapped_key(ev, w, cx);
            }))
            .child(if self.confirm.is_some() || self.draft.is_some() {
                scrollbar::strip("prompt", self.top(cx), 43.).into_any_element()
            } else {
                bars.header(cx).into_any_element()
            })
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .when(show_tree, |d| d.child(self.sidebar(cx)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(self.tabs(&bars, cx))
                            .map(|d| self.editor_column(d, content, cx)),
                    ),
            )
            .child(scrollbar::strip("footer", footer, 32.))
            .when(!modal, |d| bars.bind(d, cx))
            .when_some(self.keyboard.page, |d, p| {
                if p == keyboard::Page::Preferences {
                    d.child(self.preferences_panel(win, cx))
                } else {
                    d.child(self.palette(p, win, cx))
                }
            })
            .when_some(self.panel.as_ref(), |d, p| {
                d.child(self.editor_panel(p, cx))
            })
            .when_some(self.file_menu.as_ref(), |d, m| {
                d.child(self.file_dialog(m, cx))
            })
    }
}
