//! One recovery writer per state directory. Snapshot capture runs on the UI
//! thread. Encoding and periodic writes run on the executor. Close, discard
//! and explicit save establish a synchronous ordering barrier.
use super::{Editor, Mode, Revision, Tab, ViewState, panes::Layout, placement, workspace::Saved};
use anyhow::{Context as _, Result, anyhow, ensure};
use gpui::{AppContext, Context, Task, point, px};
use nisaba::{
    journal::Journal,
    recovery::{self, Snapshot},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

// A document must never alias a path that the application itself replaces.
pub(super) fn check_destination(path: &Path) -> Result<()> {
    if let Some(root) = placement::directory() {
        check_outside(&root, path)?;
    }
    Ok(())
}

fn check_outside(root: &Path, path: &Path) -> Result<()> {
    if !root.try_exists()? {
        return Ok(());
    }
    let root = root.canonicalize()?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?;
    let file = parent.join(path.file_name().context(tr!(
        "ファイル名がありません",
        "Missing file name",
        "缺少文件名",
        "파일 이름이 없습니다"
    ))?);
    let reserved = |dir: &Path| {
        if let Ok(relative) = file.strip_prefix(dir) {
            let mut parts = relative.iter();
            let Some(first) = parts.next() else {
                return true;
            };
            return first.eq_ignore_ascii_case("recovery")
                || first.eq_ignore_ascii_case(super::bridge::instance::DIRECTORY)
                || super::settings::reserved(first)
                || (first.eq_ignore_ascii_case("window.json") && parts.next().is_none());
        }
        false
    };
    ensure!(
        !reserved(&root),
        tr!(
            "アプリの復元記録や設定ファイルは文書として扱えません",
            "Settings and recovery files cannot be opened as documents",
            "无法将应用的恢复记录和设置文件作为文档打开",
            "앱의 복구 기록 및 설정 파일은 문서로 열 수 없습니다"
        )
    );
    Ok(())
}

const MAX_DELAY: Duration = Duration::from_secs(30);

#[derive(Default, Serialize, Deserialize)]
struct View {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    extra: Option<Value>,
    #[serde(default)]
    markdown: super::md::Layout,
    #[serde(default)]
    json_tree: super::tree::Settings,
    #[serde(default)]
    table_layout: super::TableLayout,
    #[serde(default)]
    format_split: super::view::FormatSplit,
    #[serde(default)]
    simple: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    linked_header: Option<usize>,
    #[serde(default)]
    crlf: Option<bool>,
    mode: Mode,
    #[serde(default)]
    pinned: bool,
    anchor: usize,
    head: usize,
    scroll: Option<[f32; 2]>,
    rescued: Option<String>,
    #[serde(default)]
    page: std::ops::Range<usize>,
}

#[derive(Serialize)]
struct Record {
    view: View,
    document: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    workspace: Option<Saved>,
}

struct Capture {
    active: usize,
    tabs: Vec<(View, Snapshot)>,
    workspace: Saved,
    layout: Layout,
}

impl Capture {
    fn new(tabs: &[Tab], active: usize, workspace: Saved) -> Self {
        let tabs = tabs
            .iter()
            .map(|t| {
                let pos = t.selection;
                let view = View {
                    extra: t.views.encode(),
                    markdown: t.md.layout,
                    json_tree: t.tree.clone(),
                    table_layout: t.table_layout,
                    format_split: t.format_split,
                    simple: t.simple,
                    linked_header: t.linked_header,
                    crlf: Some(t.crlf),
                    mode: t.mode,
                    pinned: t.pinned,
                    anchor: pos.anchor,
                    head: pos.head,
                    scroll: pos.scroll.map(|p| [p.x.into(), p.y.into()]),
                    rescued: t.rescued.clone(),
                    page: t.page.clone(),
                };
                (view, Snapshot::capture(&t.file))
            })
            .collect();
        Self {
            active,
            tabs,
            workspace,
            layout: Layout::default(),
        }
    }
    fn encode(self) -> Result<Vec<Value>> {
        let mut workspace = Some(self.workspace);
        self.tabs
            .into_iter()
            .map(|(view, data)| {
                Ok(serde_json::to_value(Record {
                    view,
                    document: data.encode()?,
                    workspace: workspace.take(),
                })?)
            })
            .collect()
    }
}

fn decode(value: &Value) -> Result<(Tab, bool, bool)> {
    // A valid checksum and document suffice to recover the text. A new
    // or malformed display setting must never strand an unsaved document.
    let restored = recovery::restore(value["document"].clone())?;
    let raw = &value["view"];
    let parsed = View::deserialize(raw);
    let reset = parsed.is_err();
    let view = parsed.unwrap_or_else(|_| View {
        extra: raw.get("extra").cloned(),
        rescued: raw["rescued"].as_str().map(str::to_owned),
        ..Default::default()
    });
    if let Some(path) = restored.file.path() {
        check_destination(path)?;
    }
    let selection = if restored.changed {
        ViewState::default()
    } else {
        let text = restored.file.document().buffer();
        if text.is_char_boundary(view.anchor) && text.is_char_boundary(view.head) {
            let scroll = view
                .scroll
                .filter(|s| s.iter().all(|v| v.is_finite() && *v >= 0.0))
                .map(|[x, y]| point(px(x), px(y)));
            ViewState {
                anchor: view.anchor,
                head: view.head,
                scroll,
            }
        } else {
            ViewState::default()
        }
    };
    let partial_rescue = restored.changed && restored.rescued;
    let rescued = if restored.rescued {
        let name = restored
            .original_path
            .as_deref()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned());
        let name =
            name.unwrap_or_else(|| tr!("新規メモ", "New note", "新建笔记", "새 메모").into());
        Some(if partial_rescue {
            trf!(
                "編集断片・{name}",
                "Edits · {name}",
                "编辑片段 · {name}",
                "편집 조각 · {name}"
            )
        } else {
            name
        })
    } else if restored.file.path().is_none() {
        view.rescued
    } else {
        None
    };
    let b = restored.file.document().buffer();
    let page = if !restored.changed
        && restored.file.is_streamed()
        && view.page.start < view.page.end
        && view.page.len() <= super::pages::BLOCK * 2
        && b.is_char_boundary(view.page.start)
        && b.is_char_boundary(view.page.end)
    {
        view.page
    } else {
        0..0
    };
    let mode = if partial_rescue || (restored.file.is_streamed() && view.mode.structured()) {
        Mode::Text
    } else {
        view.mode
    };
    Ok((
        Tab {
            views: super::panes::Saved::decode(view.extra, restored.changed || partial_rescue),
            md: super::md::Settings {
                layout: view.markdown,
                ..Default::default()
            },
            tree: if restored.changed {
                super::tree::Settings {
                    layout: view.json_tree.layout,
                    ..Default::default()
                }
            } else {
                view.json_tree
            },
            simple: view.simple,
            table_layout: view.table_layout,
            format_split: view.format_split,
            linked_empty: None,
            linked_header: view.linked_header.filter(|_| !restored.changed),
            crlf: view.crlf.unwrap_or(cfg!(windows)),
            page,
            pinned: view.pinned,
            loading: Default::default(),
            file: restored.file,
            mode,
            selection,
            rescued,
        },
        partial_rescue,
        reset,
    ))
}

struct Writer {
    journal: Journal,
    committed: Mutex<u64>,
}

#[derive(Default)]
struct Loaded {
    tabs: Vec<Tab>,
    active: usize,
    notice: String,
    workspace: Option<Saved>,
    layout: Layout,
}

impl Writer {
    fn open(path: &Path) -> Result<Self> {
        Ok(Self {
            journal: Journal::open(path)?,
            committed: Mutex::new(0),
        })
    }

    fn load(&self) -> Result<Loaded> {
        let Some(session) = self.journal.load()? else {
            return Ok(Loaded::default());
        };
        let mut messages = vec![];
        let layout = session
            .layout
            .and_then(|v| serde_json::from_value::<Layout>(v).ok())
            .unwrap_or_default();
        let stored = session
            .tabs
            .first()
            .and_then(|v| v.get("workspace"))
            .filter(|v| !v.is_null());
        let workspace = stored
            .into_iter()
            .chain(layout.workspace.as_ref())
            .find_map(|value| Saved::deserialize(value).ok());
        if workspace.is_none() && (stored.is_some() || layout.workspace.is_some()) {
            messages.push(
                tr!(
                    "ワークスペースの設定を復元できないため初期状態に戻しました",
                    "Could not restore workspace settings. Defaults restored",
                    "无法恢复工作区设置，已重置为默认值",
                    "작업 공간 설정을 복원할 수 없어 기본값으로 재설정했습니다"
                )
                .into(),
            );
        }
        let mut tabs = vec![];
        let mut active = 0;
        let mut skipped = 0;
        let mut partial = false;
        let mut reset = 0;
        for (i, value) in session.tabs.into_iter().enumerate() {
            if i == session.active {
                active = tabs.len();
            }
            match decode(&value) {
                Ok((tab, fragments_only, reset_view)) => {
                    reset += usize::from(reset_view);
                    if fragments_only {
                        // The next checkpoint only contains a readable note.
                        // Keep the original replayable record as well.
                        self.journal.preserve(&serde_json::to_vec(&value)?);
                        partial = true;
                    }
                    tabs.push(tab);
                }
                Err(_) => {
                    self.journal.preserve(&serde_json::to_vec(&value)?);
                    skipped += 1;
                }
            }
        }

        if reset != 0 {
            messages.push(trf!(
                "表示設定を読み取れない {reset} 件を原文で開きました",
                "Opened {reset} in Source view because display settings were unreadable",
                "无法读取显示设置，已用源文本视图打开 {reset} 项",
                "표시 설정을 읽을 수 없어 {reset}개를 원문으로 열었습니다"
            ));
        }
        let protected = self.journal.protection().is_some();
        if protected {
            messages.push(
                tr!(
                    "一部の記録を隔離できないため、元の復元記録を保護しています",
                    "Some entries could not be isolated. Keeping the original recovery data safe",
                    "部分记录无法隔离，正在保护原恢复记录",
                    "일부 기록을 격리할 수 없어 기존 복구 기록을 보호합니다"
                )
                .into(),
            );
        } else if session.damaged + skipped > 0 {
            messages.push(trf!(
                "復元できない記録 {} 件を隔離しました",
                "Isolated {} unrecoverable entries",
                "已隔离 {} 条无法恢复的记录",
                "복구할 수 없는 기록 {}개를 격리했습니다",
                session.damaged + skipped
            ));
        }
        if partial && protected {
            messages.push(
                tr!(
                    "大容量の原本を照合できないため編集断片と位置を救出しました",
                    "Could not verify the large file. Recovered edits and their positions",
                    "无法核对大文件原件，已恢复编辑片段和位置",
                    "대용량 원본을 확인할 수 없어 편집 조각과 위치를 복구했습니다"
                )
                .into(),
            );
        } else if partial {
            messages.push(
                tr!("大容量の原本を照合できません。編集断片と位置を救出し、元の復元記録を隔離しました", "Could not verify the large file. Recovered edits and positions and isolated the original recovery data", "无法核对大文件原件，已恢复编辑片段和位置，并隔离原恢复记录", "대용량 원본을 확인할 수 없습니다. 편집 조각과 위치를 복구하고 기존 복구 기록을 격리했습니다")
                    .into(),
            );
        }
        let rescued = tabs.iter().filter(|t| t.rescued.is_some()).count();
        if rescued > 0 {
            messages.push(trf!("原本と照合できない {} 件を別のメモに救出しました", "Recovered {} entries as separate notes because the originals could not be verified", "无法核对原件，已将 {} 项恢复为独立笔记", "원본을 확인할 수 없는 항목 {}개를 별도 메모로 복구했습니다",
                rescued
            ));
        }
        if !session.clean_exit && !tabs.is_empty() {
            messages.push(
                tr!(
                    "最後の復元記録を開きました。直前の入力は残っていない場合があります",
                    "Opened the last recovery snapshot. The latest input may be missing",
                    "已打开上次恢复记录，可能缺少最后的输入",
                    "마지막 복구 기록을 열었습니다. 최근 입력이 누락되었을 수 있습니다"
                )
                .to_owned(),
            );
        } else if tabs.iter().any(|t| t.file.document().dirty()) {
            messages.push(
                tr!(
                    "前回の未保存の作業を復元しました",
                    "Restored unsaved work from the last session",
                    "已恢复上次未保存的工作",
                    "이전에 저장하지 않은 작업을 복원했습니다"
                )
                .to_owned(),
            );
        }
        active = active.min(tabs.len().saturating_sub(1));
        Ok(Loaded {
            tabs,
            active,
            notice: messages.join("　"),
            layout,
            workspace,
        })
    }

    // Serializing can finish out of order. Never let an old task put a
    // discarded or already saved document back into the journal.
    fn commit(&self, seq: u64, capture: Option<Capture>, clean_exit: bool) -> Result<()> {
        let data = capture
            .map(|mut snapshot| -> Result<_> {
                let active = snapshot.active;
                let mut layout = std::mem::take(&mut snapshot.layout);
                layout.workspace = Some(serde_json::to_value(&snapshot.workspace)?);
                Ok((active, snapshot.encode()?, serde_json::to_value(layout)?))
            })
            .transpose();
        let mut current = self.committed.lock().map_err(|_| {
            anyhow!(tr!(
                "復元記録の書き込みが中断されました",
                "Writing recovery data was interrupted",
                "恢复记录写入中断",
                "복구 기록 쓰기가 중단되었습니다"
            ))
        })?;
        if seq <= *current {
            return Ok(());
        }
        *current = seq;
        match data? {
            Some((active, values, layout)) => {
                self.journal
                    .write_with_layout(active, clean_exit, &values, Some(layout))
            }
            None => self.journal.clear(),
        }
    }
}

#[derive(Default)]
pub(super) struct Autosave {
    writer: Option<Arc<Writer>>,
    sequence: u64,
    idle: Option<Task<()>>,
    deadline: Option<Task<()>>,
    pub(super) warning: String,
    opted_out: bool,
    pub(super) report: String,
    writing: bool,
    recorded: bool,
}

impl Autosave {
    pub(super) fn enabled(&self) -> bool {
        self.writable().is_some()
    }
    fn writable(&self) -> Option<&Arc<Writer>> {
        self.writer
            .as_ref()
            .filter(|w| w.journal.protection().is_none())
    }
    pub(super) fn protected(&self) -> bool {
        self.writer.is_some() && !self.enabled()
    }
    pub(super) fn failure(&self) -> Option<&str> {
        (!self.opted_out && !self.warning.is_empty()).then_some(&self.warning)
    }
    pub(super) fn status(&self) -> &'static str {
        if !self.enabled() {
            tr!(
                "復元記録を利用できません",
                "Recovery unavailable",
                "恢复记录不可用",
                "복구 기록을 사용할 수 없습니다"
            )
        } else if self.writing {
            tr!(
                "復元記録を更新中",
                "Updating recovery data",
                "正在更新恢复记录",
                "복구 기록 업데이트 중"
            )
        } else if self.idle.is_some() {
            tr!(
                "自動記録を待っています",
                "Waiting for automatic backup",
                "等待自动记录",
                "자동 기록 대기 중"
            )
        } else if !self.warning.is_empty() {
            tr!(
                "記録に失敗しました",
                "Could not write recovery data",
                "记录失败",
                "기록에 실패했습니다"
            )
        } else if self.recorded {
            tr!(
                "復元記録を更新しました",
                "Recovery data updated",
                "恢复记录已更新",
                "복구 기록을 업데이트했습니다"
            )
        } else {
            tr!(
                "自動復元は有効です",
                "Automatic recovery on",
                "已启用自动恢复",
                "자동 복구 켜짐"
            )
        }
    }
    fn stop_timers(&mut self) {
        self.idle = None;
        self.deadline = None;
    }
    fn next(&mut self) -> u64 {
        self.stop_timers();
        self.writing = false;
        self.sequence += 1;
        self.sequence
    }
}

impl Editor {
    pub(super) fn resume(&mut self, cx: &mut Context<Self>) -> Result<()> {
        if !self.input.read(cx).settings().options.session
            || std::env::var_os("NISABA_RECOVERY").is_some_and(|v| v == "0")
        {
            self.recovery.opted_out = true;
            self.recovery.warning = tr!(
                "自動復元は無効です",
                "Automatic recovery off",
                "已关闭自动恢复",
                "자동 복구 꺼짐"
            )
            .into();
            return Ok(());
        }
        let dir = placement::directory()
            .context(tr!(
                "設定の保存先がありません",
                "No settings location available",
                "无可用的设置保存位置",
                "설정 저장 위치가 없습니다"
            ))?
            .join("recovery");
        let writer = Writer::open(&dir)?;
        let Loaded {
            mut tabs,
            mut active,
            notice,
            workspace,
            layout,
        } = writer.load()?;
        self.views.layout = layout;
        if let Some(error) = writer.journal.protection() {
            self.recovery.warning = trf!(
                "復元記録を保護中です。今回の変更はファイルに保存してください。破棄しても前回の記録は残ります（{error}）",
                "Previous recovery data is protected. Save current edits to a file. Discarding edits leaves earlier data intact ({error})",
                "正在保护恢复记录。请将本次更改保存到文件。即使放弃更改，上次记录也会保留（{error}）",
                "기존 복구 기록을 보호 중입니다. 현재 변경 사항은 파일로 저장하세요. 변경 사항을 버려도 이전 기록은 남습니다 ({error})"
            );
        }
        self.recovery.writer = Some(Arc::new(writer));
        if let Some(saved) = workspace {
            self.workspace.restore(saved);
        }
        if !tabs.is_empty() {
            // Losing the selected main row must not promote a private tab
            // into the main strip just because its index is next.
            if tabs[active].views.hidden {
                active = tabs
                    .iter()
                    .position(|t| !t.views.hidden)
                    .unwrap_or_else(|| {
                        tabs.push(Tab::configured(&self.input.read(cx).settings().options));
                        tabs.len() - 1
                    });
            }
            self.tabs = tabs;
            self.active = active;
            self.sync(cx);
        }
        self.recovery.report.clone_from(&notice);
        self.notice = notice;
        Ok(())
    }

    pub(super) fn remember_selection(&mut self, cx: &Context<Self>) {
        self.sample_views(cx);
        if self.draft.is_none() {
            self.tab_mut().selection = self.tab().absolute(self.input.read(cx).state())
        }
    }

    pub(super) fn schedule(&mut self, cx: &mut Context<Self>) {
        if !self.recovery.enabled() {
            return;
        }
        if self.recovery.deadline.is_none() {
            self.recovery.deadline = Some(Self::alarm(MAX_DELAY, cx));
        }
        self.recovery.idle = Some(Self::alarm(
            Duration::from_secs(self.input.read(cx).settings().options.checkpoint_seconds),
            cx,
        ));
    }

    fn alarm(delay: Duration, cx: &mut Context<Self>) -> Task<()> {
        let timer = cx.background_executor().timer(delay);
        cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |s, cx| s.checkpoint(cx));
        })
    }

    fn capture_session(&mut self, discard: bool, cx: &Context<Self>) -> Option<Capture> {
        if discard {
            // The shared workspace survives closing or discarding every tab.
            // Do not include any document or view being discarded.
            return (!self.workspace.is_default()).then(|| {
                Capture::new(
                    &[Tab::configured(&self.input.read(cx).settings().options)],
                    0,
                    self.workspace.saved(),
                )
            });
        }
        let layout = self.snapshot_windows(cx);
        let mut capture = Capture::new(&self.tabs, self.active, self.workspace.saved());
        capture.layout = layout;
        Some(capture)
    }

    pub(super) fn show_unsaved(
        &mut self,
        revision: Revision,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let index = self
            .tabs
            .iter()
            .position(|t| t.file.document().same_document(revision) && t.file.document().dirty())
            .context(tr!(
                "未保存の文書が見つかりません",
                "Unsaved document not found",
                "找不到未保存的文档",
                "저장하지 않은 문서를 찾을 수 없습니다"
            ))?;
        self.remember_selection(cx);
        if self.tabs[index].views.hidden {
            ensure!(
                self.receive_in_window(index, None, false, cx)?,
                tr!(
                    "別窓が見つかりません",
                    "Window not found",
                    "找不到独立窗口",
                    "별도 창을 찾을 수 없습니다"
                )
            );
        } else {
            self.active = index;
            self.sync(cx);
            self.schedule(cx);
        }
        Ok(())
    }

    pub(super) fn checkpoint(&mut self, cx: &mut Context<Self>) {
        let Some(writer) = self.recovery.writable().cloned() else {
            return;
        };
        self.remember_selection(cx);
        let seq = self.recovery.next();
        let capture = self.capture_session(false, cx);
        self.recovery.writing = true;
        let work = cx.background_spawn(async move { writer.commit(seq, capture, false) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |s, cx| {
                if seq == s.recovery.sequence {
                    s.recovery.writing = false;
                    s.recovery.recorded = result.is_ok();
                    s.recovery.warning = result
                        .err()
                        .map(|e| {
                            trf!(
                                "復元記録に失敗しました ({e})",
                                "Could not save recovery data ({e})",
                                "恢复记录保存失败（{e}）",
                                "복구 기록에 실패했습니다 ({e})"
                            )
                        })
                        .unwrap_or_default();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn flush(
        &mut self,
        clean_exit: bool,
        discard: bool,
        cx: &Context<Self>,
    ) -> Result<()> {
        let Some(writer) = self.recovery.writable().cloned() else {
            return Ok(());
        };
        self.remember_selection(cx);
        let seq = self.recovery.next();
        let capture = self.capture_session(discard, cx);
        let result = writer.commit(seq, capture, clean_exit);
        self.recovery.recorded = result.is_ok();
        self.recovery.warning = result
            .as_ref()
            .err()
            .map(|e| {
                trf!(
                    "復元記録を更新できません ({e})",
                    "Cannot update recovery data ({e})",
                    "无法更新恢复记录（{e}）",
                    "복구 기록을 업데이트할 수 없습니다 ({e})"
                )
            })
            .unwrap_or_default();
        result
    }

    pub(super) fn after_save(&mut self, cx: &mut Context<Self>) {
        self.saved_tab(self.active, cx);
    }

    pub(super) fn saved_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.find.scope == super::find::Scope::Tabs {
            self.refresh_find(cx);
        }
        let file = &self.tabs[index].file;
        for view in &self.views.peers {
            if file.document().same_document(view.revision) {
                view.input
                    .update(cx, |i, cx| i.update_codec(file.codec(), cx));
            }
        }
        self.tabs[index].rescued = None;
        self.notify_seere(index, cx);
        // Failure here leaves the saved file intact and a visible warning.
        let _ = self.flush(false, false, cx);
    }

    pub(super) fn close_tab(&mut self, at: usize, cx: &mut Context<Self>) -> Result<()> {
        ensure!(
            self.draft.is_none() && !self.input.read(cx).composing(),
            tr!(
                "入力を確定してください",
                "Finish composing text first",
                "请确认输入",
                "입력을 확정하세요"
            )
        );
        let active = self.active;
        let last = self.tabs.len() == 1;
        let last_visible = at == active && self.next_tab(true) == at;
        let closing = self.tabs.remove(at);
        if last_visible {
            self.tabs
                .push(Tab::configured(&self.input.read(cx).settings().options));
        }
        self.active = if active == at {
            (at..self.tabs.len())
                .chain((0..at).rev())
                .find(|&n| !self.tabs[n].views.hidden)
                .unwrap_or(0)
        } else {
            active - usize::from(at < active)
        };
        // Capture the remaining tabs without sampling the old input widget.
        if let Some(writer) = self.recovery.writable().cloned() {
            let seq = self.recovery.next();
            let capture = self.capture_session(last, cx);
            if let Err(e) = writer.commit(seq, capture, false) {
                if last_visible {
                    self.tabs.pop();
                }
                self.tabs.insert(at, closing);
                self.active = active;
                self.schedule(cx);
                return Err(e.context(tr!(
                    "復元記録を更新できないため閉じませんでした",
                    "Kept open because recovery data could not be updated",
                    "无法更新恢复记录，未关闭",
                    "복구 기록을 업데이트할 수 없어 닫지 않았습니다"
                )));
            }
            self.recovery.recorded = true;
            self.recovery.warning.clear();
        }
        if closing.views.split.is_some() {
            self.remove_side();
        }
        if at == active {
            self.sync(cx);
        } else {
            self.refresh_find(cx);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nisaba::storage::FileSession;
    use std::fs;
    use tempfile::tempdir;

    fn capture(tabs: &[Tab], active: usize) -> Capture {
        Capture::new(tabs, active, Saved::default())
    }

    #[test]
    fn source_width_is_per_tab_and_missing_or_invalid_width_keeps_the_view() -> Result<()> {
        let mut tabs = [Tab::blank(), Tab::blank()];
        tabs[0].mode = Mode::Markdown;
        tabs[0].format_split = serde_json::from_str("37")?;
        let mut records = capture(&tabs, 0).encode()?;
        assert_eq!(records[0]["view"]["format_split"], 37);
        assert_eq!(records[1]["view"]["format_split"], 50);
        assert_eq!(decode(&records[0])?.0.format_split, tabs[0].format_split);
        let old = &mut records[0];
        old["view"].as_object_mut().unwrap().remove("format_split");
        for bad in [
            None,
            Some(serde_json::json!(-7)),
            Some(serde_json::json!("bad")),
        ] {
            if let Some(value) = bad {
                old["view"]["format_split"] = value;
            }
            let (view, _, reset) = decode(old)?;
            assert!(!reset);
            assert_eq!(view.mode, Mode::Markdown);
            assert_eq!(view.format_split, Default::default());
        }
        Ok(())
    }

    #[test]
    fn table_layout_round_trips_and_older_sessions_keep_split() -> Result<()> {
        use crate::TableLayout;
        let mut tab = Tab::blank();
        tab.mode = Mode::Csv;
        tab.file.document_mut().replace(0..0, "001,\"麦\",\r\n")?;
        tab.selection = ViewState::select(9, 4);
        tab.table_layout = TableLayout::Table;
        let mut record = capture(&[tab], 0).encode()?.pop().unwrap();
        for expected in [TableLayout::Table, TableLayout::Split] {
            let (restored, _, reset) = decode(&record)?;
            assert!(!reset);
            assert_eq!(restored.table_layout, expected);
            assert_eq!(restored.mode, Mode::Csv);
            assert_eq!(restored.visible_text(), "001,\"麦\",\r\n");
            assert_eq!((restored.selection.anchor, restored.selection.head), (9, 4));
            record["view"]
                .as_object_mut()
                .unwrap()
                .remove("table_layout");
        }
        Ok(())
    }

    #[test]
    fn unreadable_view_keeps_verified_text_and_window_membership() -> Result<()> {
        let dir = tempdir()?;
        let writer = Writer::open(dir.path())?;
        let mut tab = Tab::blank();
        tab.file.document_mut().replace(0..0, "救出\n麦穂")?;
        let mut records = capture(&[tab], 0).encode()?;
        let row = &mut records[0];
        row["view"]["mode"] = Value::String("Unsupported".into());
        row["view"]["extra"] = serde_json::json!({
            "hidden": true,
            "window":{"cursor":{"anchor":0,"head":0},"member":{"id":1,"order":0,"active":true,"pinned":false}}
        });
        writer.journal.write(0, false, &records)?;
        let loaded = writer.load()?;
        let tab = &loaded.tabs[0];
        assert_eq!(tab.mode, Mode::Text);
        assert!(tab.file.document().dirty());
        assert_eq!(tab.visible_text(), "救出\n麦穂");
        assert!(tab.views.hidden);
        assert!(loaded.notice.contains("原文"));
        assert!(!loaded.notice.contains("隔離"));
        Ok(())
    }

    #[test]
    fn malformed_workspace_uses_verified_layout() -> Result<()> {
        let dir = tempdir()?;
        let writer = Writer::open(dir.path())?;
        let mut rows = capture(&[Tab::blank()], 0).encode()?;
        rows[0]["workspace"] = Value::Bool(false);
        writer.journal.write_with_layout(
            0,
            true,
            &rows,
            Some(serde_json::json!({
                "workspace":{"width":345}
            })),
        )?;
        let loaded = writer.load()?;
        assert_eq!(serde_json::to_value(loaded.workspace)?["width"], 345);
        assert!(!loaded.notice.contains("ワークスペース"));
        Ok(())
    }

    #[test]
    fn damaged_first_row_keeps_workspace_and_front_window() -> Result<()> {
        let dir = tempdir()?;
        let writer = Writer::open(dir.path())?;
        let mut tabs = [Tab::blank(), Tab::blank()];
        tabs[1].file.document_mut().replace(0..0, "唯一の本文")?;
        let mut state = capture(&tabs, 1);
        state.workspace = serde_json::from_value(serde_json::json!({"sidebar":true,"width":350}))?;
        state.layout.front = Some(1);
        writer.commit(1, Some(state), false)?;
        let path = dir.path().join("session.v1");
        let mut bytes = fs::read(&path)?;
        let first = bytes.iter().position(|b| *b == b'\n').unwrap() + 1;
        bytes[first] = b'!';
        fs::write(&path, bytes)?;
        let loaded = writer.load()?;
        assert!(loaded.notice.contains("隔離"));
        assert_eq!(loaded.layout.front, Some(1));
        assert_eq!(serde_json::to_value(loaded.workspace)?["width"], 350);
        assert_eq!(loaded.active, 0);
        assert_eq!(loaded.tabs[0].visible_text(), "唯一の本文");
        assert_eq!(fs::read_to_string(path)?.matches("唯一の本文").count(), 1);
        Ok(())
    }

    #[test]
    fn each_view_has_a_cursor_but_only_one_unsaved_body() -> Result<()> {
        let dir = tempdir()?;
        let writer = Writer::open(dir.path())?;
        let mut tab = Tab::blank();
        tab.file.document_mut().replace(0..0, "あいう")?;
        tab.selection = ViewState::select(3, 3);
        let extra = serde_json::json!({
          "split":{"below":true,"percent":60,"cursor":{"anchor":9,"head":6,"scroll":[0.,45.]},"focused":true},
          "window":{"cursor":{"anchor":0,"head":3,"scroll":[10.,0.]},"placement":null}
        });
        tab.views = crate::panes::Saved::decode(Some(extra.clone()), false);
        writer.commit(1, Some(capture(&[tab], 0)), true)?;
        let records = writer.journal.load()?.unwrap().tabs;
        assert_eq!(records.len(), 1);
        let restored = writer.load()?;
        let t = &restored.tabs[0];
        assert_eq!(t.visible_text(), "あいう");
        assert_eq!(t.selection.head, 3);
        assert_eq!(t.views.encode(), Some(extra));
        let mut broken = records[0].clone();
        broken["view"]["extra"] = serde_json::json!({"split":"invalid"});
        let (t, _, _) = decode(&broken)?;
        assert!(t.views.encode().is_none());
        assert_eq!(t.visible_text(), "あいう");
        Ok(())
    }

    #[test]
    fn configured_workspace_placeholder_retains_new_document_defaults() -> Result<()> {
        let dir = tempdir()?;
        let writer = Writer::open(dir.path())?;
        let options = crate::preferences::Options {
            mode: Mode::Markdown,
            encoding: crate::preferences::Encoding::Cp932,
            crlf: !cfg!(windows),
            ..Default::default()
        };
        writer.commit(1, Some(capture(&[Tab::configured(&options)], 0)), true)?;
        let loaded = writer.load()?;
        let tab = &loaded.tabs[0];
        assert_eq!(tab.file.codec(), options.encoding.codec());
        assert_eq!(tab.crlf, options.crlf);
        assert_eq!(tab.mode, options.mode);
        assert!(!tab.file.document().dirty());
        Ok(())
    }

    #[test]
    fn shared_workspace_is_stored_once_and_pins_are_per_tab() -> Result<()> {
        let dir = tempdir()?;
        let writer = Writer::open(dir.path())?;
        let mut tabs = [Tab::blank(), Tab::blank()];
        tabs[0].pinned = true;
        writer.commit(1, Some(capture(&tabs, 1)), true)?;
        let records = writer.journal.load()?.unwrap().tabs;
        assert_eq!(
            records[0]["workspace"],
            serde_json::to_value(Saved::default())?
        );
        assert!(records[1].get("workspace").is_none());
        let loaded = writer.load()?;
        assert!(loaded.workspace.is_some());
        assert!(loaded.tabs[0].pinned);
        assert!(!loaded.tabs[1].pinned);
        assert_eq!(loaded.active, 1);
        Ok(())
    }

    #[test]
    fn missing_or_invalid_workspace_never_drops_the_first_document() -> Result<()> {
        let dir = tempdir()?;
        let writer = Writer::open(dir.path())?;
        let mut tab = Tab::blank();
        tab.file.document_mut().replace(0..0, "残す原稿")?;
        let mut records = capture(&[tab], 0).encode()?;
        // Older records have neither workspace nor a pinned bit.
        records[0].as_object_mut().unwrap().remove("workspace");
        records[0]["view"].as_object_mut().unwrap().remove("pinned");
        writer.journal.write(0, true, &records)?;
        let loaded = writer.load()?;
        assert!(!loaded.tabs[0].pinned);
        assert!(loaded.workspace.is_none());
        assert!(!loaded.notice.contains("ワークスペース"));
        assert_eq!(loaded.tabs[0].file.document().text(), "残す原稿");

        records[0]["workspace"] = Value::Bool(false);
        records[0]["view"]["pinned"] = Value::Bool(true);
        writer.journal.write(0, true, &records)?;
        let loaded = writer.load()?;
        assert!(loaded.workspace.is_none());
        assert!(loaded.notice.contains("ワークスペース"));
        assert!(loaded.tabs[0].pinned);
        assert_eq!(loaded.tabs[0].file.document().text(), "残す原稿");
        Ok(())
    }

    #[test]
    fn app_state_cannot_be_used_as_document_destination() -> Result<()> {
        let root = tempdir()?;
        let recovery = root.path().join("recovery");
        fs::create_dir(&recovery)?;
        let backups = root.path().join("display-backups");
        fs::create_dir(&backups)?;
        for path in [
            root.path().join("window.json"),
            root.path().join("open-v1"),
            root.path().join("WINDOW.JSON"),
            root.path().join("keymap.json"),
            root.path().join("KEYMAP.LOCK"),
            root.path().join(".nisaba-keymap-example"),
            root.path().join("display.json"),
            root.path().join("DISPLAY.JSON"),
            root.path().join("display.lock"),
            backups.join("display-example.json"),
            recovery.join("session.v1"),
            recovery.join("session.lock"),
            recovery.join("../window.json"),
        ] {
            assert!(check_outside(root.path(), &path).is_err());
        }
        check_outside(root.path(), &root.path().join("notes.md"))?;
        #[cfg(unix)]
        {
            let alias = root.path().join("alias");
            std::os::unix::fs::symlink(&recovery, &alias)?;
            assert!(check_outside(root.path(), &alias.join("session.v1")).is_err());
        }
        Ok(())
    }

    #[test]
    fn missing_saved_file_does_not_remove_other_unsaved_tabs() -> Result<()> {
        let dir = tempdir()?;
        let state = dir.path().join("recovery");
        let path = dir.path().join("closed.txt");
        fs::write(&path, "original")?;
        let mut tabs = [Tab::blank(), Tab::blank()];
        tabs[0].file = FileSession::open(&path, None)?;
        tabs[1].file.document_mut().replace(0..0, "recover me")?;
        Writer::open(&state)?.commit(1, Some(capture(&tabs, 1)), false)?;
        fs::remove_file(path)?;
        for _ in 0..2 {
            let Loaded {
                tabs,
                active,
                notice,
                workspace,
                ..
            } = Writer::open(&state)?.load()?;
            assert_eq!(active, 0);
            assert!(workspace.is_some());
            assert_eq!(tabs.len(), 1);
            assert_eq!(tabs[0].file.document().text(), "recover me");
            assert!(notice.contains("隔離"));
        }
        Writer::open(&state)?.commit(1, None, true)?;
        for file in fs::read_dir(state)? {
            assert!(!fs::read_to_string(file?.path())?.contains("recover me"));
        }
        Ok(())
    }

    #[test]
    fn late_snapshot_cannot_undo_save_or_discard() -> Result<()> {
        let dir = tempdir()?;
        let writer = Writer::open(&dir.path().join("recovery"))?;
        let mut tab = Tab::blank();
        tab.file.document_mut().replace(0..0, "一時的な入力")?;
        let old = capture(std::slice::from_ref(&tab), 0);
        let path = dir.path().join("本文.txt");
        tab.file.save_as_new(&path, super::super::UTF8)?;
        writer.commit(2, Some(capture(std::slice::from_ref(&tab), 0)), true)?;
        writer.commit(1, Some(old), false)?;
        let tabs = writer.load()?.tabs;
        assert_eq!(tabs.len(), 1);
        assert!(!tabs[0].file.document().dirty());
        assert_eq!(tabs[0].file.path(), Some(path.canonicalize()?.as_path()));
        writer.commit(4, None, true)?;
        writer.commit(3, Some(capture(&tabs, 0)), false)?;
        assert!(writer.journal.load()?.is_none());
        Ok(())
    }

    #[test]
    fn restore_order_mode_selection_scroll_and_detached_edits() -> Result<()> {
        let dir = tempdir()?;
        let writer = Writer::open(&dir.path().join("recovery"))?;
        let path = dir.path().join("file.tsv");
        fs::write(&path, "a\tb")?;
        let mut tabs = [Tab::blank(), Tab::blank()];
        tabs[0].mode = Mode::Markdown;
        tabs[0].md.layout = crate::md::Layout::Inline;
        tabs[0].tree.layout = crate::tree::Layout::Tree;
        tabs[0].tree.folded.insert(2);
        tabs[0].file.document_mut().replace(0..0, "# 麦")?;
        tabs[0].selection = ViewState {
            anchor: 5,
            head: 2,
            scroll: Some(point(px(1.), px(30.))),
        };
        tabs[1].mode = Mode::Tsv;
        tabs[1].simple = true;
        tabs[1].file = FileSession::open(&path, None)?;
        tabs[1].file.document_mut().replace(2..3, "編集中")?;
        writer.commit(1, Some(capture(&tabs, 1)), false)?;
        fs::write(&path, "external")?;
        let Loaded {
            tabs: restored,
            active,
            notice: message,
            ..
        } = writer.load()?;
        assert!(message.contains("救出") && message.contains("直前"));
        assert_eq!(active, 1);
        assert_eq!(restored[0].mode, Mode::Markdown);
        assert_eq!(restored[0].md.layout, crate::md::Layout::Inline);
        assert_eq!(restored[0].tree.layout, crate::tree::Layout::Tree);
        assert!(restored[0].tree.folded.contains(&2));
        assert!(restored[1].simple);
        assert_eq!(
            (restored[0].selection.anchor, restored[0].selection.head),
            (5, 2)
        );
        assert_eq!(restored[0].selection.scroll, tabs[0].selection.scroll);
        assert!(restored[1].file.path().is_none());
        assert_eq!(restored[1].file.document().text(), "a\t編集中");
        assert!(restored[1].file.document().dirty());
        writer.commit(2, Some(capture(&restored, 0)), true)?;
        let again = writer.load()?.tabs;
        assert_eq!(again[1].rescued.as_deref(), Some("file.tsv"));
        assert_eq!(fs::read_to_string(path)?, "external");
        Ok(())
    }

    #[test]
    fn changed_file_reopens_without_stale_selection() -> Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("file.txt");
        fs::write(&path, "123")?;
        let mut tab = Tab::blank();
        tab.file = FileSession::open(&path, None)?;
        tab.selection = ViewState::select(0, 3);
        let record = capture(&[tab], 0).encode()?.pop().unwrap();
        fs::write(&path, "abc")?;
        let (tab, _, _) = decode(&record)?;
        assert_eq!(tab.file.document().text(), "abc");
        assert_eq!(tab.selection.head, 0);
        Ok(())
    }

    #[test]
    fn partial_rescue_preserves_replayable_record_after_checkpoint() -> Result<()> {
        let dir = tempdir()?;
        let state = dir.path().join("recovery");
        let writer = Writer::open(&state)?;
        let path = dir.path().join("large.txt");
        fs::write(&path, "abc")?;
        let mut tab = Tab::blank();
        tab.file = FileSession::start_stream(&path)?.0;
        tab.file.document_mut().replace(1..2, "麦")?;
        writer.commit(1, Some(capture(&[tab], 0)), false)?;
        fs::write(&path, "xyz")?;
        let Loaded { tabs, notice, .. } = writer.load()?;
        assert!(notice.contains("隔離"));
        assert!(tabs[0].file.path().is_none());
        assert!(tabs[0].file.document().text().contains("麦"));
        writer.commit(2, Some(capture(&tabs, 0)), false)?;
        let backup = fs::read_dir(state)?
            .flatten()
            .find(|entry| entry.file_name().to_string_lossy().starts_with("damaged-"))
            .unwrap();
        fs::write(&path, "abc")?;
        let (replayed, partial, _) = decode(&serde_json::from_slice(&fs::read(backup.path())?)?)?;
        assert!(!partial);
        assert_eq!(replayed.file.document().text(), "a麦c");
        Ok(())
    }
}
