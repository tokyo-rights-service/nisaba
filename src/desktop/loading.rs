use super::{
    Confirm, Editor, Tab, ViewState,
    pages::{Move, RowCache, Rows},
    session,
};
use anyhow::{Context as _, Result, ensure};
use gpui::{AppContext, Context, Task};
use nisaba::{codec::Codec, storage::StreamReader};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Loading {
    pub task: Option<Task<()>>,
    pub failure: Option<String>,
    pub saving: bool,
    generation: u64,
    pub index: RowCache,
}

impl Tab {
    pub fn has_more(&self) -> bool {
        self.file.is_streamed() && !self.file.document().complete()
    }
    pub fn pause(&mut self) {
        self.loading.generation += 1;
        self.loading.task = None;
    }
    pub fn status(&self) -> String {
        if self.loading.saving {
            return tr!("保存中…", "Saving…", "正在保存…", "저장 중…").into();
        }
        let Some((done, total)) = self.file.stream_progress() else {
            return String::new();
        };
        if let Some(message) = &self.loading.failure {
            return trf!(
                "読込停止　{message}",
                "Loading stopped · {message}",
                "加载停止　{message}",
                "불러오기 중단 · {message}"
            );
        }
        if self.has_more() {
            let state = if self.loading.task.is_some() {
                tr!("読込中", "Loading", "正在加载", "불러오는 중")
            } else {
                tr!("一時停止", "Paused", "已暂停", "일시 중지")
            };
            return trf!(
                "{state} {}%　完了まで保存不可",
                "{state} {}% · Save available when complete",
                "{state} {}%　完成后才能保存",
                "{state} {}% · 완료 후 저장 가능",
                done * 100 / total.max(1)
            );
        }
        trf!(
            "読込完了　{:.1} MiB",
            "Loaded {:.1} MiB",
            "已加载 {:.1} MiB",
            "{:.1} MiB 불러옴",
            total as f64 / 1048576.
        )
    }

    pub fn update_page(&mut self, text: &str, position: ViewState) -> Result<()> {
        let old = self.visible_text();
        let base = self.visible().start;
        let (range, change) = super::difference(&old, text);
        self.file
            .document_mut()
            .replace(base + range.start..base + range.end, change)?;
        self.loading.index.invalidate(base);
        self.page.end = base + text.len();
        self.selection = self.absolute(position);
        Ok(())
    }
}

// A label's close button can prompt for an inactive tab. Its revision must
// remain stable until the user answers, without stalling unrelated readers.
fn hold_chunk(tab: &Tab, active: bool, draft: bool, prompt: Option<Confirm>) -> bool {
    active && draft
        || match prompt {
            Some(Confirm::Tab(revision)) => tab.file.document().same_document(revision),
            Some(Confirm::Quit) => active,
            None => false,
        }
}

impl Editor {
    pub(super) fn start_reader(
        &mut self,
        i: usize,
        mut reader: StreamReader,
        cx: &mut Context<Self>,
    ) {
        let tab = &mut self.tabs[i];
        if !tab.has_more() {
            return;
        }
        tab.pause();
        tab.loading.failure = None;
        let generation = tab.loading.generation;
        let identity = tab.file.document().revision();
        tab.loading.task = Some(cx.spawn(async move |this, cx| {
            let mut last_refresh = Instant::now();
            loop {
                let (next, result) = cx
                    .background_spawn(async move {
                        let result = reader.next_chunk();
                        (reader, result)
                    })
                    .await;
                reader = next;
                let mut pending = Some(result);
                // Backpressure: at most one pending chunk per document. A
                // field patch or discard prompt refers to a specific revision.
                loop {
                    let keep_going = this
                        .update(cx, |s, cx| {
                            let Some(index) = s
                                .tabs
                                .iter()
                                .position(|t| t.file.document().same_document(identity))
                            else {
                                return false;
                            };
                            if s.tabs[index].loading.generation != generation {
                                return false;
                            }
                            if hold_chunk(
                                &s.tabs[index],
                                s.active == index,
                                s.draft.is_some(),
                                s.confirm,
                            ) || s.views.holds_reader(&s.tabs[index])
                            {
                                return true;
                            }
                            let tab = &mut s.tabs[index];
                            let result = pending
                                .take()
                                .unwrap()
                                .and_then(|chunk| tab.file.append(chunk));
                            if let Err(e) = result {
                                tab.loading.failure = Some(e.to_string());
                            }
                            let more = tab.has_more() && tab.loading.failure.is_none();
                            if !more {
                                tab.loading.task = None;
                            }
                            s.continue_paging(index, cx);
                            if !more || last_refresh.elapsed() >= Duration::from_millis(125) {
                                last_refresh = Instant::now();
                                if !more {
                                    s.refresh_find(cx);
                                    s.schedule(cx);
                                }
                                cx.notify();
                            }
                            more
                        })
                        .unwrap_or(false);
                    if !keep_going {
                        return;
                    }
                    if pending.is_none() {
                        break;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(60))
                        .await;
                }
            }
        }));
    }

    pub(super) fn toggle_read(&mut self, cx: &mut Context<Self>) -> Result<()> {
        self.toggle_reader_at(self.active, cx)
    }
    pub(super) fn toggle_reader_at(&mut self, index: usize, cx: &mut Context<Self>) -> Result<()> {
        ensure!(
            self.tabs[index].has_more(),
            tr!(
                "読み込みは完了しています",
                "Loading is complete",
                "加载完成",
                "불러오기가 완료되었습니다"
            )
        );
        if self.tabs[index].loading.task.is_some() {
            self.tabs[index].pause();
        } else {
            let reader = self.tabs[index].file.resume_reader()?;
            self.start_reader(index, reader, cx);
        }
        self.schedule(cx);
        Ok(())
    }

    pub(super) fn page_move(&mut self, m: Move, cx: &mut Context<Self>) {
        if self.tab_mut().navigate(m) {
            self.sync(cx);
            self.schedule(cx);
        } else if self.tab().has_more() && matches!(m, Move::Forward) {
            self.notice = tr!(
                "ここまで読み込み済みです",
                "Loaded up to here",
                "已加载至此",
                "여기까지 불러왔습니다"
            )
            .into()
        }
    }

    pub(super) fn refresh_rows(&mut self, cx: &mut Context<Self>) {
        self.grid_cursor = None;
        self.rows = None;
        self.row_scan = None;
        let tab = self.tab();
        let simple = tab.simple;
        if !tab.paged_table() || tab.page.start == 0 {
            self.rows = Some(Rows::new(simple));
            return;
        }
        let delimiter = tab.mode.delimiter() as u8;
        let id = self.doc().revision();
        let start = tab.page.start;
        let (at, state) = self
            .tab_mut()
            .loading
            .index
            .nearest(start, delimiter, simple);
        if at == start {
            self.rows = Some(state);
            return;
        }
        let prefix = self.doc().buffer().slice(at..start).unwrap();
        let job = cx.background_spawn(async move { state.scan(at, &prefix, delimiter) });
        self.row_scan = Some(cx.spawn(async move |this, cx| {
            let (rows, points) = job.await;
            let _ = this.update(cx, |s, cx| {
                if s.doc().same_document(id)
                    && s.tab().paged_table()
                    && s.tab().page.start == start
                    && s.tab().mode.delimiter() as u8 == delimiter
                    && s.tab().simple == simple
                {
                    s.tab_mut().loading.index.extend(points);
                    s.rows = Some(rows);
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn aligned_rows(&self, text: &str) -> Result<Rows> {
        self.rows
            .context(tr!(
                "行の位置を確認中です",
                "Locating the line…",
                "正在定位行…",
                "줄 위치 확인 중"
            ))?
            .aligned(text, self.tab().mode.delimiter() as u8, self.tab().at_eof())
    }

    pub(super) fn save_stream(
        &mut self,
        dest: Option<(PathBuf, Codec)>,
        link: Option<super::seere::Pending>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.save_stream_at(self.active, dest, link, cx)
    }
    pub(super) fn save_stream_at(
        &mut self,
        index: usize,
        dest: Option<(PathBuf, Codec)>,
        link: Option<super::seere::Pending>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let tab = &self.tabs[index];
        ensure!(
            !tab.loading.saving,
            tr!(
                "保存中です",
                "Saving in progress",
                "正在保存",
                "저장 중입니다"
            )
        );
        ensure!(
            tab.file.document().complete(),
            tr!(
                "読み込みが終わるまで保存できません",
                "Wait for loading to finish before saving",
                "请在加载完成后保存",
                "불러온 후 저장할 수 있습니다"
            )
        );
        let mut copy = tab.file.streamed_copy()?;
        let id = tab.file.document().revision();
        if let Some((path, _)) = &dest {
            session::check_destination(path)?
        }
        self.tabs[index].loading.saving = true;
        let work = cx.background_spawn(async move {
            if let Some((path, codec)) = dest {
                copy.save_as_new(&path, codec)?;
            } else {
                copy.save()?;
            }
            Ok::<_, anyhow::Error>(copy)
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |s, cx| {
                let Some(index) = s
                    .tabs
                    .iter()
                    .position(|t| t.file.document().same_document(id))
                else {
                    return;
                };
                s.tabs[index].loading.saving = false;
                let title = s.tabs[index].title();
                let result = result.and_then(|copy| s.tabs[index].file.adopt_save(copy));
                let current = s.tabs[index].file.document().dirty();
                let msg = match result {
                    Ok(()) => {
                        if index == s.active {
                            let codec = s.tab().file.codec();
                            s.input.update(cx, |i, cx| i.update_codec(codec, cx));
                        }
                        s.saved_tab(index, cx);
                        if !current
                            && let Some(link) = link
                            && link.current(s, index, cx)
                        {
                            s.saved_in_seere(index, link, cx);
                            cx.notify();
                            return;
                        }
                        if current {
                            tr!(
                                "保存後の追加編集があります",
                                "More edits since the last save",
                                "保存后有新的编辑",
                                "저장 후 추가로 편집했습니다"
                            )
                            .to_owned()
                        } else {
                            tr!("保存しました", "Saved", "已保存", "저장했습니다").to_owned()
                        }
                    }
                    Err(e) => e.to_string(),
                };
                s.views
                    .notify_document(s.tabs[index].file.document().revision(), &msg);
                s.notice = if index == s.active {
                    msg
                } else {
                    format!("{title}　{msg}")
                };
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_confirmation_holds_only_its_target_even_in_the_background() {
        let tab = Tab::blank();
        let other = Tab::blank();
        let prompt = Some(Confirm::Tab(tab.file.document().revision()));
        assert!(hold_chunk(&tab, false, false, prompt));
        assert!(!hold_chunk(&other, true, false, prompt));
        assert!(!hold_chunk(&tab, false, false, None));
        assert!(hold_chunk(&other, true, true, None));
        assert!(hold_chunk(&other, true, false, Some(Confirm::Quit)));
    }
}
