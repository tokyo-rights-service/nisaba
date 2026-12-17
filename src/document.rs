//! One version and undo stack per document. Views own their own selections.
use crate::buffer::Buffer;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Revision {
    document: u64,
    sequence: u64,
}

impl Revision {
    pub fn sequence(self) -> u64 {
        self.sequence
    }
}

#[derive(Clone, Default)]
struct State {
    buffer: Buffer,
    point: u64,
    edits: Option<Arc<Edit>>,
    cursor: Option<(usize, usize)>,
}

/// One replacement in execution order. Both fragments share the piece tree.
/// A saved state can be on a different branch after Save, Undo, then typing.
struct Edit {
    parent: Option<Arc<Edit>>,
    start: usize,
    removed: Buffer,
    inserted: Buffer,
    depth: usize,
}

impl Drop for Edit {
    fn drop(&mut self) {
        // Dropping a long, abandoned branch must not recurse through every edit.
        let mut parent = self.parent.take();
        while let Some(mut edit) = parent.and_then(Arc::into_inner) {
            parent = edit.parent.take();
        }
    }
}

pub(crate) type Patch = (Range<usize>, String);

/// A streamed view's position in the shared edit history. Incoming chunks
/// append to every state without moving the edit head.
#[derive(Clone)]
pub struct StreamAnchor {
    revision: Revision,
    edits: Option<Arc<Edit>>,
    len: usize,
}

// Walk back to the common ancestor, then replay the other branch in order.
// A view only needs the lengths. Only the journal materializes any strings.
fn visit_changes(
    mut from: Option<&Edit>,
    mut to: Option<&Edit>,
    mut visit: impl FnMut(usize, &Buffer, &Buffer),
) {
    let mut forward = Vec::new();
    while from.is_some() || to.is_some() {
        if let (Some(a), Some(b)) = (from, to)
            && std::ptr::eq(a, b)
        {
            break;
        }
        if let Some(edit) = from
            && to.is_none_or(|e| e.depth <= edit.depth)
        {
            visit(edit.start, &edit.inserted, &edit.removed);
            from = edit.parent.as_deref();
        } else if let Some(edit) = to {
            forward.push(edit);
            to = edit.parent.as_deref();
        }
    }
    for edit in forward.into_iter().rev() {
        visit(edit.start, &edit.removed, &edit.inserted);
    }
}

/// O(1) capture on the editor thread. Materialize only the path between
/// the saved and captured heads when encoding the journal in the worker.
pub(crate) struct StreamDelta {
    saved: Option<Arc<Edit>>,
    current: Option<Arc<Edit>>,
}

impl StreamDelta {
    pub(crate) fn patches(&self) -> Vec<Patch> {
        let mut patches = Vec::new();
        visit_changes(
            self.saved.as_deref(),
            self.current.as_deref(),
            |start, removed, inserted| {
                patches.push((start..start + removed.len(), inserted.text()))
            },
        );
        patches
    }
}

/// Clones share immutable pieces and the document identity. A background
/// snapshot must not be edited as an independent live document.
#[derive(Clone)]
pub struct Document {
    current: State,
    undo: Vec<State>,
    redo: Vec<State>,
    saved: u64,
    version: Revision,
    incoming: Option<ReadProgress>,
    streaming: bool,
    staging: Option<Revision>,
    saved_edits: Option<Arc<Edit>>,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReadProgress {
    offset: usize,
    pending: Vec<u8>,
}

fn confirmed_prefix(bytes: &[u8], eof: bool) -> Result<usize> {
    let mut boundary = match std::str::from_utf8(bytes) {
        Ok(s) => s.len(),
        Err(e) if !eof && e.error_len().is_none() => e.valid_up_to(),
        Err(e) => return Err(e.into()),
    };
    if !eof && bytes[..boundary].ends_with(b"\r") {
        boundary -= 1;
    }
    Ok(boundary)
}

impl Document {
    pub fn new(source: impl Into<Arc<str>>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            current: State {
                buffer: Buffer::from(source.into()),
                point: 0,
                edits: None,
                cursor: None,
            },
            undo: vec![],
            redo: vec![],
            saved: 0,
            version: Revision {
                document: NEXT.fetch_add(1, Ordering::Relaxed),
                sequence: 0,
            },
            incoming: None,
            streaming: false,
            staging: None,
            saved_edits: None,
        }
    }
    // A worker owns a persistent snapshot, with no copies of the live undo
    // history. Keep stream edits for recovery, but no intermediate undo states.
    pub(crate) fn stage(&self) -> Self {
        Self {
            current: self.current.clone(),
            undo: vec![],
            redo: vec![],
            saved: self.saved,
            version: self.version,
            incoming: self.incoming.clone(),
            streaming: self.streaming,
            saved_edits: self.saved_edits.clone(),
            staging: Some(self.staging.unwrap_or(self.version)),
        }
    }

    /// Accept exactly one edit from a view of this revision. Preserve the
    /// replacement's own endpoints for Undo and Redo, including streamed edits.
    pub fn commit_view(&mut self, base: Revision, view: &Self) -> Result<()> {
        ensure!(
            self.version == base
                && view.staging == Some(base)
                && view.same_document(base)
                && view.version.sequence == base.sequence + 1,
            tr!(
                "原文が変更されました。再度編集してください",
                "The source changed. Edit it again.",
                "源文本已更改，请重新编辑。",
                "원문이 변경되었습니다. 다시 편집하세요."
            )
        );
        let (before, after) = view.current.cursor.context(tr!(
            "変更がありません",
            "No changes",
            "没有更改",
            "변경 사항이 없습니다"
        ))?;
        self.commit_group(base, view.stage(), before, after)
    }

    pub(crate) fn commit_group(
        &mut self,
        base: Revision,
        work: Self,
        before: usize,
        after: usize,
    ) -> Result<()> {
        ensure!(
            self.version == base && work.staging == Some(base) && work.same_document(base),
            tr!(
                "再生中に原文が変更されました",
                "The source changed during playback",
                "回放时源文本已更改",
                "재생 중에 원문이 변경되었습니다"
            )
        );
        if work.version == base {
            return Ok(());
        }
        ensure!(
            self.buffer().is_char_boundary(before) && work.buffer().is_char_boundary(after),
            tr!(
                "再生位置を確認できません",
                "Cannot verify the playback position",
                "无法确认回放位置",
                "재생 위치를 확인할 수 없습니다"
            )
        );
        let mut next = work.current;
        next.cursor = Some((before, after));
        self.undo.push(std::mem::replace(&mut self.current, next));
        self.version = work.version;
        self.redo.clear();
        Ok(())
    }

    pub fn revision(&self) -> Revision {
        self.version
    }
    pub fn same_document(&self, rev: Revision) -> bool {
        self.version.document == rev.document
    }
    pub fn stream_anchor(&self) -> StreamAnchor {
        StreamAnchor {
            revision: self.version,
            edits: self.current.edits.clone(),
            len: self.buffer().len(),
        }
    }
    /// True when a streamed page can keep its existing byte offsets. The
    /// document revision can still change as new source bytes arrive.
    pub fn same_edits(&self, anchor: &StreamAnchor) -> bool {
        if !self.streaming {
            return anchor.revision == self.version;
        }
        self.same_document(anchor.revision)
            && match (&anchor.edits, &self.current.edits) {
                (None, None) => true,
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                _ => false,
            }
    }
    /// Map an absolute streamed byte offset through edits, undo and redo.
    /// At an insertion or inside a replacement, `right` chooses the far edge.
    /// The old end of a nonempty replacement always follows the new end.
    pub fn map_stream_offset(&self, anchor: &StreamAnchor, at: usize, right: bool) -> usize {
        if !self.same_document(anchor.revision) {
            return 0;
        }
        let mut at = at.min(anchor.len);
        visit_changes(
            anchor.edits.as_deref(),
            self.current.edits.as_deref(),
            |start, removed, inserted| {
                let end = start + removed.len();
                if at > end || (at == end && !removed.is_empty()) {
                    at = start + inserted.len() + (at - end);
                } else if at >= start {
                    at = if right { start + inserted.len() } else { start };
                }
            },
        );
        let buf = self.buffer();
        at = at.min(buf.len());
        while !buf.is_char_boundary(at) {
            at = if right { at + 1 } else { at - 1 };
        }
        if at > 0 && buf.byte(at - 1) == Some(b'\r') && buf.byte(at) == Some(b'\n') {
            at = if right { at + 1 } else { at - 1 };
        }
        at
    }
    pub fn dirty(&self) -> bool {
        self.saved != self.current.point
    }
    pub fn complete(&self) -> bool {
        self.incoming.is_none()
    }
    pub fn buffer(&self) -> &Buffer {
        &self.current.buffer
    }
    pub fn text(&self) -> String {
        self.buffer().text()
    }
    pub(crate) fn mark_saved(&mut self) {
        self.saved = self.current.point;
        self.saved_edits = self.current.edits.clone();
    }
    /// Advance only the baseline. The live document may already have been
    /// edited, undone or branched while the worker was writing the snapshot.
    pub(crate) fn adopt_save(&mut self, snapshot: &Self) -> Result<()> {
        ensure!(
            self.same_document(snapshot.revision())
                && snapshot.complete()
                && !snapshot.dirty()
                && snapshot.revision().sequence <= self.revision().sequence,
            tr!(
                "保存した版を現在の文書に反映できません",
                "Cannot apply the saved version to the current document",
                "无法将已保存的版本应用于当前文档",
                "현재 문서에 저장된 버전을 적용할 수 없습니다"
            )
        );
        self.saved = snapshot.saved;
        self.saved_edits = snapshot.saved_edits.clone();
        Ok(())
    }
    pub(crate) fn stream_delta(&self) -> StreamDelta {
        StreamDelta {
            saved: self.saved_edits.clone(),
            current: self.current.edits.clone(),
        }
    }
    /// Replay in order against the verified source, with a fresh user undo
    /// boundary. Keep the edit chain so the next recovery still works.
    pub(crate) fn replay(&mut self, patches: Vec<Patch>) -> Result<()> {
        ensure!(
            self.streaming && !self.dirty(),
            tr!(
                "復元する基準版が不正です",
                "Invalid base version for recovery",
                "恢复所需的基准版本无效",
                "복구할 기준 버전이 올바르지 않습니다"
            )
        );
        for change in patches {
            let before = self.revision();
            self.apply(before, vec![change])?;
            ensure!(
                self.revision() != before,
                tr!(
                    "復元する変更が無効です",
                    "Invalid edits in recovery data",
                    "要恢复的更改无效",
                    "복구할 변경 사항이 올바르지 않습니다"
                )
            );
            self.undo.clear();
        }
        Ok(())
    }
    pub(crate) fn read_progress(&self) -> Option<ReadProgress> {
        self.incoming.clone()
    }

    /// Start a fresh undo history at the captured version. The old original
    /// remains the save baseline but must not be an undo destination.
    pub(crate) fn restored(
        text: String,
        dirty: bool,
        incoming: Option<ReadProgress>,
    ) -> Result<Self> {
        if let Some(progress) = &incoming {
            ensure!(
                progress.pending.len() <= progress.offset
                    && confirmed_prefix(&progress.pending, false)? == 0,
                tr!(
                    "復元した読み込み位置が不正です",
                    "Invalid restored read position",
                    "恢复的读取位置无效",
                    "복원한 읽기 위치가 올바르지 않습니다"
                )
            );
        }
        let mut doc = Self::new(text);
        doc.incoming = incoming;
        if dirty {
            doc.version.sequence = 1;
            doc.current.point = 1;
        }
        Ok(doc)
    }

    /// Start a confirmed UTF-8 stream (without BOM). Source offsets are not
    /// document offsets: edits can already be changing the prefix.
    pub fn streaming() -> Self {
        let mut d = Self::new("");
        d.incoming = Some(ReadProgress::default());
        d.streaming = true;
        d
    }
    pub fn receive(&mut self, offset: usize, chunk: &[u8], eof: bool) -> Result<()> {
        let Some(progress) = &self.incoming else {
            anyhow::bail!(tr!(
                "読み込みが完了しています",
                "Loading is complete",
                "已加载完毕",
                "불러오기가 완료되었습니다"
            ));
        };
        ensure!(
            progress.offset == offset,
            tr!(
                "読み込み位置が一致しません",
                "Read position mismatch",
                "读取位置不匹配",
                "읽기 위치가 일치하지 않습니다"
            )
        );
        let next = offset.checked_add(chunk.len()).ok_or_else(|| {
            anyhow::anyhow!(tr!(
                "読み込み位置が上限を超えました",
                "Read position exceeds the limit",
                "读取位置超出上限",
                "읽기 위치가 한도를 넘었습니다"
            ))
        })?;
        let mut bytes = progress.pending.clone();
        bytes.extend_from_slice(chunk);
        let boundary = confirmed_prefix(&bytes, eof)?;
        let suffix = Buffer::from(Arc::from(std::str::from_utf8(&bytes[..boundary])?));
        // Undoing an early edit must never discard bytes received later.
        for state in std::iter::once(&mut self.current)
            .chain(&mut self.undo)
            .chain(&mut self.redo)
        {
            state.buffer = Buffer::join(state.buffer.clone(), suffix.clone());
        }
        self.incoming = (!eof).then(|| ReadProgress {
            offset: next,
            pending: bytes[boundary..].to_vec(),
        });
        self.version.sequence += 1;
        Ok(())
    }

    pub fn replace(&mut self, range: Range<usize>, text: &str) -> Result<()> {
        self.apply(self.revision(), vec![(range, text.to_owned())])
    }

    /// All positions refer to the supplied revision, including for multi-cursor edits.
    pub fn apply(
        &mut self,
        version: Revision,
        mut changes: Vec<(Range<usize>, String)>,
    ) -> Result<()> {
        ensure!(
            version == self.revision(),
            tr!(
                "原文が更新されました。位置を再確認してください",
                "The source changed. Check the position again.",
                "源文本已更新，请重新确认位置。",
                "원문이 변경되었습니다. 위치를 다시 확인하세요."
            )
        );
        changes.sort_by_key(|(r, _)| (r.start, r.end));
        changes.dedup();
        for pair in changes.windows(2) {
            ensure!(
                pair[0].0.end <= pair[1].0.start && pair[0].0.start != pair[1].0.start,
                tr!(
                    "編集範囲が重なっています",
                    "Edit ranges overlap",
                    "编辑范围重叠",
                    "편집 범위가 겹칩니다"
                )
            );
        }
        let mut next = self.buffer().clone();
        let mut edits = self.current.edits.clone();
        let mut cursor = None;
        for (range, value) in changes.into_iter().rev() {
            if range.len() == value.len() && next.slice(range.clone())?.text() == value {
                continue;
            }
            let updated = next.replace(range.clone(), &value)?;
            cursor = Some((range.end, range.start + value.len()));
            if self.streaming {
                let start = range.start;
                edits = Some(Arc::new(Edit {
                    start,
                    removed: next.slice(range)?,
                    inserted: updated.slice(start..start + value.len())?,
                    depth: edits.as_ref().map_or(1, |e| e.depth + 1),
                    parent: edits,
                }));
            }
            next = updated;
        }
        if cursor.is_some() {
            self.version.sequence += 1;
            let new = State {
                buffer: next,
                point: self.version.sequence,
                edits,
                cursor,
            };
            if self.staging.is_some() {
                self.current = new;
            } else {
                self.undo.push(std::mem::replace(&mut self.current, new));
            }
            self.redo.clear();
        }
        Ok(())
    }
    /// Position after the next Undo/Redo, at the end of the leftmost change.
    pub fn history_cursor(&self, redo: bool) -> Option<usize> {
        if redo {
            self.redo.last()?.cursor.map(|(_, end)| end)
        } else {
            self.undo.last()?;
            self.current.cursor.map(|(end, _)| end)
        }
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo.pop() else {
            return false;
        };
        self.redo.push(std::mem::replace(&mut self.current, prev));
        self.version.sequence += 1;
        true
    }
    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.undo.push(std::mem::replace(&mut self.current, next));
        self.version.sequence += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_commits_one_patch_and_cannot_overwrite_another_editor() -> Result<()> {
        let mut doc = Document::new("abc");
        doc.replace(0..1, "A")?;
        let base = doc.revision();
        let mut view = doc.stage();
        let mut stale = doc.stage();
        view.replace(1..2, "麦")?;
        stale.replace(0..3, "XYZ")?;
        assert!(!view.undo());
        doc.commit_view(base, &view)?;
        assert!(doc.commit_view(base, &stale).is_err());
        stale.replace(0..1, "旧")?;
        assert!(doc.commit_view(doc.revision(), &stale).is_err());
        assert_eq!(doc.text(), "A麦c");
        assert_eq!(doc.history_cursor(false), Some(2));
        assert!(doc.undo());
        assert_eq!(doc.text(), "Abc");
        assert_eq!(doc.history_cursor(true), Some(4));
        assert!(doc.undo());
        assert_eq!(doc.text(), "abc");
        Ok(())
    }

    #[test]
    fn view_edits_keep_stream_offsets_and_later_chunks() -> Result<()> {
        let mut doc = Document::streaming();
        doc.receive(0, b"x,y\n", false)?;
        let before = doc.stream_anchor();
        let mut view = doc.stage();
        view.replace(2..3, "小麦")?;
        doc.commit_view(doc.revision(), &view)?;
        doc.receive(4, b"a,b", true)?;
        assert_eq!(doc.map_stream_offset(&before, 4, true), 9);
        assert_eq!(doc.text(), "x,小麦\na,b");
        assert!(doc.undo());
        assert_eq!(doc.text(), "x,y\na,b");
        Ok(())
    }

    #[test]
    fn stream_anchors_ignore_appends_but_follow_insertions() -> Result<()> {
        let mut doc = Document::streaming();
        doc.receive(0, b"ab", false)?;
        let page = doc.stream_anchor();
        doc.receive(2, b"cd", true)?;
        assert!(doc.same_edits(&page));
        assert_eq!(doc.map_stream_offset(&page, 2, true), 2);
        doc.replace(2..2, "麦")?;
        assert!(!doc.same_edits(&page));
        assert_eq!(doc.map_stream_offset(&page, 2, false), 2);
        assert_eq!(doc.map_stream_offset(&page, 2, true), 5);
        assert!(doc.undo() && doc.same_edits(&page));
        let other = Document::streaming();
        assert!(!other.same_edits(&page));
        assert_eq!(other.map_stream_offset(&page, 2, true), 0);
        Ok(())
    }

    #[test]
    fn stream_offsets_survive_branches_and_grouped_edits() -> Result<()> {
        let mut doc = Document::streaming();
        doc.receive(0, b"abcde", false)?;
        doc.replace(0..0, "🌾")?;
        let common = doc.stream_anchor();
        doc.replace(5..7, "麦")?;
        let branch = doc.stream_anchor();
        assert_eq!(doc.map_stream_offset(&common, 6, false), 5);
        assert_eq!(doc.map_stream_offset(&common, 6, true), 8);
        assert_eq!(doc.map_stream_offset(&common, 7, false), 8);
        doc.receive(5, b"tt", true)?;
        doc.mark_saved();
        assert!(doc.same_edits(&branch));
        assert!(doc.undo() && doc.same_edits(&common));
        assert_eq!(doc.map_stream_offset(&branch, 8, false), 7);
        assert!(doc.redo() && doc.same_edits(&branch));
        assert!(doc.undo());
        doc.apply(doc.revision(), vec![(4..5, "🥖".into()), (6..7, "".into())])?;
        assert_eq!(doc.text(), "🌾🥖bdett");
        assert!(!doc.same_edits(&branch));
        assert_eq!(doc.map_stream_offset(&branch, 8, false), 9);
        assert_eq!(doc.map_stream_offset(&branch, 10, true), 11);
        Ok(())
    }

    #[test]
    fn stream_offsets_avoid_partial_characters_and_joined_crlf() -> Result<()> {
        let mut doc = Document::streaming();
        doc.receive(0, "麦\rx\n".as_bytes(), true)?;
        let page = doc.stream_anchor();
        doc.replace(4..5, "")?;
        assert_eq!(doc.map_stream_offset(&page, 1, false), 0);
        assert_eq!(doc.map_stream_offset(&page, 1, true), 3);
        assert_eq!(doc.map_stream_offset(&page, 4, false), 3);
        assert_eq!(doc.map_stream_offset(&page, 5, true), 5);
        assert_eq!(doc.map_stream_offset(&page, usize::MAX, true), 5);
        Ok(())
    }

    #[test]
    fn prefix_edits_survive_later_chunks_and_undo() -> Result<()> {
        let mut d = Document::streaming();
        let bytes = "先頭\r\n続き".as_bytes();
        d.receive(0, &bytes[..7], false)?;
        assert_eq!(d.text(), "先頭");
        d.replace(0..3, "変更")?;
        d.receive(7, &bytes[7..9], false)?;
        assert!(d.receive(7, b"x", false).is_err());
        assert!(d.undo());
        d.receive(9, &bytes[9..], true)?;
        assert_eq!(d.text(), "先頭\r\n続き");
        assert!(d.redo());
        assert_eq!(d.text(), "変更頭\r\n続き");
        Ok(())
    }
    #[test]
    fn atomic_changes_and_revision_guard() -> Result<()> {
        let mut d = Document::new("ab");
        let v = d.revision();
        assert!(
            d.apply(v, vec![(0..2, "x".into()), (1..2, "y".into())])
                .is_err()
        );
        assert!(!d.dirty());
        d.apply(v, vec![(0..0, "先".into()), (2..2, "末".into())])?;
        assert_eq!(d.text(), "先ab末");
        assert!(d.undo());
        assert!(!d.dirty());
        assert!(d.apply(v, vec![(0..1, "x".into())]).is_err());
        assert!(d.same_document(v));
        assert!(!d.same_document(Document::new("ab").revision()));
        assert_ne!(d.revision(), Document::new("ab").revision());
        Ok(())
    }

    #[test]
    fn history_cursor_tracks_leftmost_effective_change() -> Result<()> {
        let mut doc = Document::new("a麦b");
        assert_eq!(doc.history_cursor(false), None);
        doc.apply(
            doc.revision(),
            vec![(0..1, "a".into()), (1..4, "🌾".into()), (5..5, "!".into())],
        )?;
        assert_eq!(doc.history_cursor(false), Some(4));
        assert_eq!(doc.history_cursor(true), None);
        assert!(doc.undo());
        assert_eq!(doc.history_cursor(true), Some(5));
        assert!(doc.redo());
        doc.replace(1..5, "")?;
        assert_eq!(doc.history_cursor(false), Some(5));
        assert!(doc.undo());
        assert_eq!(doc.history_cursor(true), Some(1));
        doc.replace(0..0, "+")?;
        assert_eq!(doc.history_cursor(true), None);
        Ok(())
    }

    #[test]
    fn completed_background_save_advances_only_the_baseline() -> Result<()> {
        let mut doc = Document::streaming();
        doc.receive(0, b"abc", true)?;
        doc.replace(0..1, "A")?;
        let mut snapshot = doc.clone();
        assert!(doc.adopt_save(&snapshot).is_err());
        assert!(doc.adopt_save(&Document::new("Abc")).is_err());
        doc.replace(2..3, "C")?;
        let live_revision = doc.revision();
        snapshot.mark_saved();
        doc.adopt_save(&snapshot)?;
        assert_eq!(doc.revision(), live_revision);
        assert_eq!(doc.text(), "AbC");
        assert!(doc.dirty());
        assert_eq!(doc.stream_delta().patches(), vec![(2..3, "C".into())]);
        assert!(doc.undo() && !doc.dirty());
        assert!(doc.redo() && doc.dirty());
        Ok(())
    }

    #[test]
    fn inverse_edits_replay_in_order_across_saves_and_branches() -> Result<()> {
        let mut doc = Document::streaming();
        doc.receive(0, b"abc", false)?;
        doc.replace(1..2, "麦")?;
        doc.apply(
            doc.revision(),
            vec![(0..1, "1".into()), (1..4, "".into()), (5..5, "!".into())],
        )?;
        doc.receive(3, b"def", true)?;
        doc.mark_saved();
        let saved = doc.text();
        assert_eq!(saved, "1c!def");
        assert!(doc.stream_delta().patches().is_empty());
        assert!(doc.undo());
        let undone = doc.stream_delta();
        assert!(doc.redo());
        assert!(doc.stream_delta().patches().is_empty());
        assert!(doc.undo());
        assert!(doc.undo());
        doc.replace(0..2, "新")?;
        assert!(!doc.redo());
        for (delta, expected) in [(undone, "a麦cdef"), (doc.stream_delta(), "新cdef")] {
            let mut restored = Document::streaming();
            restored.receive(0, saved.as_bytes(), true)?;
            restored.replay(delta.patches())?;
            assert_eq!(restored.text(), expected);
            assert!(restored.dirty() && !restored.undo());
            assert_eq!(restored.stream_delta().patches(), delta.patches());
        }
        Ok(())
    }
}
