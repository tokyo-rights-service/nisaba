//! Local protocol rehearsal. No process launch, IPC, or file-system mailbox.
//! Each Transfers instance is scoped to a single sending peer.
use crate::{delimited, storage::FileSession};
use anyhow::{Context, Result, bail, ensure};
use std::{collections::HashMap, fs, ops::Range, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Peer {
    Unavailable,
    PathOnly,
    Version1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub delimiter: char,
    pub simple: bool,
    pub header_line: Option<usize>,
}

/// Both coordinates are one-based, before filtering or reordering.
#[derive(Clone, Copy, Debug)]
pub struct Position {
    pub physical_line: usize,
    pub column: usize,
}

pub enum OpenPlan<'a> {
    /// The legacy app accepts only paths, never position flags or copy data.
    PathOnly(&'a Path),
    Original {
        source: &'a FileSession,
        layout: Layout,
        position: Option<Position>,
    },
}

pub fn plan_open(
    peer: Peer,
    source: &FileSession,
    layout: Layout,
    position: Option<Position>,
) -> Result<OpenPlan<'_>> {
    ensure!(peer != Peer::Unavailable, "連携先がありません");
    ensure!(!source.is_streamed(), "大容量の原本は連携の対象外です");
    let path = source.path().context("未保存文書はコピーしてください")?;
    ensure!(
        source.document().complete() && !source.document().dirty(),
        "読み込みを完了し、保存またはコピーを選んでください"
    );
    let extension = path.extension().and_then(|s| s.to_str()).unwrap_or("");
    ensure!(
        ["csv", "tsv", "txt"]
            .iter()
            .any(|ext| extension.eq_ignore_ascii_case(ext)),
        "対応しない原本です"
    );
    ensure!(
        fs::read(path)? == source.original_bytes(),
        "原本が変更されています"
    );
    if peer == Peer::PathOnly {
        return Ok(OpenPlan::PathOnly(path));
    }
    Ok(OpenPlan::Original {
        source,
        layout,
        position,
    })
}

impl OpenPlan<'_> {
    /// A mismatched revision or hidden row requires user intervention.
    /// Never substitute a nearby, visible row.
    pub fn resolve(
        &self,
        receiver: &FileSession,
        receiver_layout: Layout,
        visible: impl FnOnce(usize, usize) -> bool,
    ) -> Result<Option<Range<usize>>> {
        let Self::Original {
            source,
            layout,
            position,
        } = self
        else {
            return Ok(None);
        };
        let path = receiver.path().context("原本がありません")?;
        ensure!(
            !source.is_streamed() && !receiver.is_streamed(),
            "大容量の原本は連携の対象外です"
        );
        ensure!(
            source.path() == Some(path)
                && source.original_bytes() == receiver.original_bytes()
                && fs::read(path)? == receiver.original_bytes()
                && receiver.document().complete()
                && !receiver.document().dirty(),
            "受信先で原本の状態を確認してください"
        );
        ensure!(
            source.codec() == receiver.codec() && *layout == receiver_layout,
            "文字コードまたは区切り設定が異なります"
        );
        let Some(pos) = position else {
            return Ok(None);
        };
        let text = receiver.document().text();
        let index = delimited::index(&text, layout.delimiter, layout.simple);
        let row = index
            .row_at_line(pos.physical_line)
            .context("レコードの開始行ではありません")?;
        let col = pos.column.checked_sub(1).context("列は1から始まります")?;
        let cell = index
            .cells(row, col..col + 1)
            .and_then(|mut c| c.pop())
            .context("指定列が存在しません")?;
        ensure!(visible(row, col), "対象セルは非表示です");
        Ok(Some(cell.range))
    }
}

/// Ownership of this snapshot passes to the receiver only on delivery.
/// A copy intentionally has no original path or save target.
pub struct CopyData {
    pub tsv: String,
    pub header: bool,
}

enum Entry {
    Pending(CopyData),
    Delivered,
    Cancelled,
    Failed,
}

#[derive(Default)]
pub struct Transfers {
    entries: HashMap<u64, Entry>,
}

impl Transfers {
    /// Input is a fixed selection or the complete extraction, in display order.
    pub fn stage(
        &mut self,
        peer: Peer,
        id: u64,
        snapshot: CopyData,
        rows: usize,
        columns: usize,
    ) -> Result<()> {
        ensure!(peer == Peer::Version1, "連携先はコピーを受け取れません");
        ensure!(!self.entries.contains_key(&id), "この要求は処理済みです");
        let parsed = delimited::parse(&snapshot.tsv, '\t', false);
        ensure!(
            rows > 0
                && columns > 0
                && parsed.issue.is_none()
                && parsed.rows.len() == rows
                && parsed.rows.iter().all(|row| row.cells.len() == columns),
            "コピーの行列が一致しません"
        );
        self.entries.insert(id, Entry::Pending(snapshot));
        Ok(())
    }

    pub fn cancel(&mut self, id: u64) -> Result<()> {
        let entry = self.entries.get_mut(&id).context("不明な要求です")?;
        ensure!(matches!(entry, Entry::Pending(_)), "処理済みの要求です");
        *entry = Entry::Cancelled;
        Ok(())
    }

    /// Repeated delivery after an acknowledged success does not create a tab.
    pub fn deliver(&mut self, id: u64, receive: impl FnOnce(CopyData) -> Result<()>) -> Result<()> {
        let entry = self.entries.get_mut(&id).context("不明な要求です")?;
        match entry {
            Entry::Delivered => return Ok(()),
            Entry::Cancelled | Entry::Failed => bail!("取消または失敗した要求です"),
            Entry::Pending(_) => {}
        }
        let Entry::Pending(data) = std::mem::replace(entry, Entry::Failed) else {
            unreachable!()
        };
        receive(data)?;
        *entry = Entry::Delivered;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        codec::{Charset, Codec},
        document::Document,
    };

    const UTF8: Codec = Codec {
        charset: Charset::Utf8,
        bom: false,
    };
    const CSV: Layout = Layout {
        delimiter: ',',
        simple: false,
        header_line: Some(1),
    };
    const TEXT: &str = "code,title,note\r\n00123,\"秋, \"\"風\"\"\r\n続き\",\n00124,星,末尾";
    const STAR: Position = Position {
        physical_line: 4,
        column: 2,
    };

    fn copy() -> CopyData {
        CopyData {
            tsv: "00124\t\"空\t星\"\t\r\n00123\t\"麦\n秋\"\t".into(),
            header: false,
        }
    }

    #[test]
    fn legacy_has_no_copy_or_unsaved_document_fallback() -> Result<()> {
        let dir = tempfile::tempdir()?;
        for ext in ["csv", "TSV", "txt", "xlsx", "md"] {
            let file = dir.path().join(format!("原本 1.{ext}"));
            fs::write(&file, TEXT)?;
            let mut session = FileSession::open(&file, Some(UTF8))?;
            let plan = plan_open(Peer::PathOnly, &session, CSV, Some(STAR));
            if matches!(ext, "xlsx" | "md") {
                assert!(plan.is_err());
                continue;
            }
            assert!(matches!(plan?, OpenPlan::PathOnly(path) if Some(path)==session.path()));
            session.document_mut().replace(0..0, "x")?;
            assert!(plan_open(Peer::PathOnly, &session, CSV, None).is_err());
        }
        let draft = FileSession::draft(Document::new(TEXT), UTF8);
        assert!(plan_open(Peer::Version1, &draft, CSV, None).is_err());
        let mut transfers = Transfers::default();
        assert!(transfers.stage(Peer::PathOnly, 1, copy(), 2, 3).is_err());
        assert!(transfers.stage(Peer::Unavailable, 1, copy(), 2, 3).is_err());
        assert!(transfers.entries.is_empty());
        Ok(())
    }

    #[test]
    fn position_requires_exact_revision_layout_and_physical_line() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("明細.csv");
        fs::write(&path, TEXT)?;
        let from = FileSession::open(&path, Some(UTF8))?;
        let mut to = FileSession::open(&path, Some(UTF8))?;
        let plan = plan_open(Peer::Version1, &from, CSV, Some(STAR))?;
        let inside = Position {
            physical_line: 3,
            ..STAR
        };
        let ambiguous = plan_open(Peer::Version1, &from, CSV, Some(inside))?;
        assert!(ambiguous.resolve(&to, CSV, |_, _| true).is_err());
        let range = plan
            .resolve(&to, CSV, |row, col| (row, col) == (2, 1))?
            .unwrap();
        assert_eq!(&TEXT[range], "星");
        assert!(plan.resolve(&to, CSV, |_, _| false).is_err());
        assert!(
            plan.resolve(
                &to,
                Layout {
                    simple: true,
                    ..CSV
                },
                |_, _| true
            )
            .is_err()
        );
        to.document_mut().replace(0..1, "C")?;
        assert!(plan.resolve(&to, CSV, |_, _| true).is_err());
        assert!(to.document().dirty());
        let clean = FileSession::open(&path, Some(UTF8))?;
        fs::write(&path, TEXT.replace('星', "空"))?;
        assert!(plan.resolve(&clean, CSV, |_, _| true).is_err());
        Ok(())
    }

    #[test]
    fn snapshots_are_retired_once_even_after_cancel_or_failure() -> Result<()> {
        let mut transfers = Transfers::default();
        assert!(transfers.stage(Peer::Version1, 1, copy(), 1, 3).is_err());
        for id in 1..=3 {
            transfers.stage(Peer::Version1, id, copy(), 2, 3)?;
        }
        let mut tab = None;
        transfers.deliver(1, |data| {
            tab = Some(data.tsv);
            Ok(())
        })?;
        transfers.deliver(1, |_| panic!("duplicate delivery"))?;
        assert!(transfers.stage(Peer::Version1, 1, copy(), 2, 3).is_err());
        transfers.cancel(2)?;
        assert!(transfers.deliver(2, |_| panic!("cancelled")).is_err());
        assert!(transfers.deliver(3, |_| bail!("import failed")).is_err());
        assert!(transfers.deliver(3, |_| panic!("failed")).is_err());
        assert!(
            !transfers
                .entries
                .values()
                .any(|e| matches!(e, Entry::Pending(_)))
        );
        drop(transfers);
        assert_eq!(tab.unwrap(), copy().tsv);
        Ok(())
    }
}
