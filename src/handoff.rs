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
    ensure!(
        peer != Peer::Unavailable,
        tr!(
            "連携先がありません",
            "No receiving app",
            "没有可接收的应用",
            "받을 앱이 없습니다"
        )
    );
    ensure!(
        !source.is_streamed(),
        tr!(
            "大容量の原本は連携の対象外です",
            "Large files cannot be shared between apps",
            "不支持在应用间传递大文件",
            "대용량 파일은 앱 간에 전달할 수 없습니다"
        )
    );
    let path = source.path().context(tr!(
        "未保存文書はコピーしてください",
        "Send a copy of the unsaved document",
        "请发送未保存文档的副本",
        "저장하지 않은 문서는 복사본을 보내세요"
    ))?;
    ensure!(
        source.document().complete() && !source.document().dirty(),
        tr!(
            "読み込みを完了し、保存またはコピーを選んでください",
            "Finish loading, then choose Save or Copy",
            "加载完毕后，请选择保存或复制",
            "불러오기가 끝나면 저장 또는 복사를 선택하세요"
        )
    );
    let extension = path.extension().and_then(|s| s.to_str()).unwrap_or("");
    ensure!(
        ["csv", "tsv", "txt"]
            .iter()
            .any(|ext| extension.eq_ignore_ascii_case(ext)),
        tr!(
            "対応しない原本です",
            "Unsupported original file",
            "不支持此原始文件",
            "지원하지 않는 원본 파일입니다"
        )
    );
    ensure!(
        fs::read(path)? == source.original_bytes(),
        tr!(
            "原本が変更されています",
            "The original file has changed",
            "原始文件已更改",
            "원본 파일이 변경되었습니다"
        )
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
        let path = receiver.path().context(tr!(
            "原本がありません",
            "Original file missing",
            "找不到原始文件",
            "원본 파일이 없습니다"
        ))?;
        ensure!(
            !source.is_streamed() && !receiver.is_streamed(),
            tr!(
                "大容量の原本は連携の対象外です",
                "Large files cannot be shared between apps",
                "不支持在应用间传递大文件",
                "대용량 파일은 앱 간에 전달할 수 없습니다"
            )
        );
        ensure!(
            source.path() == Some(path)
                && source.original_bytes() == receiver.original_bytes()
                && fs::read(path)? == receiver.original_bytes()
                && receiver.document().complete()
                && !receiver.document().dirty(),
            tr!(
                "受信先で原本の状態を確認してください",
                "Check the original file in the receiving app",
                "请在接收应用中检查原始文件的状态",
                "받는 앱에서 원본 파일의 상태를 확인하세요"
            )
        );
        ensure!(
            source.codec() == receiver.codec() && *layout == receiver_layout,
            tr!(
                "文字コードまたは区切り設定が異なります",
                "Encoding or delimiter settings differ",
                "编码或分隔符设置不一致",
                "인코딩 또는 구분자 설정이 다릅니다"
            )
        );
        let Some(pos) = position else {
            return Ok(None);
        };
        let text = receiver.document().text();
        let index = delimited::index(&text, layout.delimiter, layout.simple);
        let row = index.row_at_line(pos.physical_line).context(tr!(
            "レコードの開始行ではありません",
            "This line does not start a record",
            "此行不是记录的起始行",
            "레코드의 시작 줄이 아닙니다"
        ))?;
        let col = pos.column.checked_sub(1).context(tr!(
            "列は1から始まります",
            "Column numbers start at 1",
            "列号从 1 开始",
            "열 번호는 1부터 시작합니다"
        ))?;
        let cell = index
            .cells(row, col..col + 1)
            .and_then(|mut c| c.pop())
            .context(tr!(
                "指定列が存在しません",
                "Column does not exist",
                "指定的列不存在",
                "지정한 열이 없습니다"
            ))?;
        ensure!(
            visible(row, col),
            tr!(
                "対象セルは非表示です",
                "Target cell is hidden",
                "目标单元格已隐藏",
                "대상 셀이 숨겨져 있습니다"
            )
        );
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
        ensure!(
            peer == Peer::Version1,
            tr!(
                "連携先はコピーを受け取れません",
                "The receiving app cannot accept a copy",
                "接收应用无法接收副本",
                "상대 앱에서 복사본을 받을 수 없습니다"
            )
        );
        ensure!(
            !self.entries.contains_key(&id),
            tr!(
                "この要求は処理済みです",
                "Request already processed",
                "此请求已处理",
                "이미 처리된 요청입니다"
            )
        );
        let parsed = delimited::parse(&snapshot.tsv, '\t', false);
        ensure!(
            rows > 0
                && columns > 0
                && parsed.issue.is_none()
                && parsed.rows.len() == rows
                && parsed.rows.iter().all(|row| row.cells.len() == columns),
            tr!(
                "コピーの行列が一致しません",
                "Copied rows and columns do not match",
                "副本的行列不匹配",
                "복사본의 행과 열이 일치하지 않습니다"
            )
        );
        self.entries.insert(id, Entry::Pending(snapshot));
        Ok(())
    }

    pub fn cancel(&mut self, id: u64) -> Result<()> {
        let entry = self.entries.get_mut(&id).context(tr!(
            "不明な要求です",
            "Unknown request",
            "未知请求",
            "알 수 없는 요청입니다"
        ))?;
        ensure!(
            matches!(entry, Entry::Pending(_)),
            tr!(
                "処理済みの要求です",
                "Request already processed",
                "此请求已处理",
                "이미 처리된 요청입니다"
            )
        );
        *entry = Entry::Cancelled;
        Ok(())
    }

    /// Repeated delivery after an acknowledged success does not create a tab.
    pub fn deliver(&mut self, id: u64, receive: impl FnOnce(CopyData) -> Result<()>) -> Result<()> {
        let entry = self.entries.get_mut(&id).context(tr!(
            "不明な要求です",
            "Unknown request",
            "未知请求",
            "알 수 없는 요청입니다"
        ))?;
        match entry {
            Entry::Delivered => return Ok(()),
            Entry::Cancelled | Entry::Failed => bail!(tr!(
                "取消または失敗した要求です",
                "Request canceled or failed",
                "请求已取消或失败",
                "취소되거나 실패한 요청입니다"
            )),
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
