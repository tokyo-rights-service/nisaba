//! Document payloads for the session journal. Capturing a revision shares the
//! persistent buffer. For streamed originals only changed fragments enter
//! the journal, even when the reader hasn't finished yet.
use crate::{
    buffer::Buffer,
    codec::{Charset, Codec},
    document::{Document, Patch, ReadProgress, StreamDelta},
    storage::FileSession,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{ffi::OsString, fmt::Write, path::PathBuf, time::SystemTime};

const FORMAT: u8 = 1;
const MAX_ORIGINAL_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Origin {
    // OsString keeps non-Unicode filesystem names intact on the same OS.
    path: OsString,
    sha256: [u8; 32],
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Record {
    version: u8,
    charset: String,
    bom: bool,
    origin: Option<Origin>,
    body: Body,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
enum Body {
    Saved,
    Stream {
        consumed: u64,
        total: u64,
        modified: Option<SystemTime>,
        patches: Vec<Patch>,
    },
    Captured {
        text: String,
        dirty: bool,
        progress: Option<ReadProgress>,
    },
}

pub struct Snapshot {
    codec: Codec,
    origin: Option<Origin>,
    buffer: Option<Buffer>,
    dirty: bool,
    progress: Option<ReadProgress>,
    stream: Option<StreamCapture>,
}

struct StreamCapture {
    consumed: u64,
    total: u64,
    modified: Option<SystemTime>,
    delta: StreamDelta,
}

impl Snapshot {
    pub fn capture(file: &FileSession) -> Self {
        let doc = file.document();
        let stream = file
            .stream_progress()
            .map(|(consumed, total)| StreamCapture {
                consumed,
                total,
                modified: file.stream_modified(),
                delta: doc.stream_delta(),
            });
        let needs_text =
            stream.is_none() && (file.path().is_none() || doc.dirty() || !doc.complete());
        Self {
            codec: file.codec(),
            origin: file.path().map(|path| Origin {
                path: path.as_os_str().to_owned(),
                sha256: file.original_sha256(),
            }),
            buffer: needs_text.then(|| doc.buffer().clone()),
            dirty: doc.dirty(),
            progress: doc.read_progress(),
            stream,
        }
    }

    pub fn encode(&self) -> Result<Value> {
        let body = if let Some(stream) = &self.stream {
            let patches = stream.delta.patches();
            ensure!(
                self.dirty != patches.is_empty(),
                tr!(
                    "変更記録を確認できません",
                    "Cannot verify the edit history",
                    "无法确认更改记录",
                    "변경 기록을 확인할 수 없습니다"
                )
            );
            Body::Stream {
                consumed: stream.consumed,
                total: stream.total,
                modified: stream.modified,
                patches,
            }
        } else if let Some(buffer) = &self.buffer {
            Body::Captured {
                text: buffer.text(),
                dirty: self.dirty,
                progress: self.progress.clone(),
            }
        } else {
            Body::Saved
        };
        Ok(serde_json::to_value(Record {
            version: FORMAT,
            charset: self.codec.charset.name().to_owned(),
            bom: self.codec.bom,
            origin: self.origin.clone(),
            body,
        })?)
    }
}

pub struct Restored {
    pub file: FileSession,
    /// An edited document was detached from its missing or changed original.
    pub rescued: bool,
    /// Text no longer matches the captured selection. When also rescued,
    /// only the edit fragments were recovered; retain the original record.
    pub changed: bool,
    pub original_path: Option<PathBuf>,
}

pub fn restore(data: Value) -> Result<Restored> {
    let record: Record = serde_json::from_value(data)?;
    ensure!(
        record.version == FORMAT,
        tr!(
            "復元文書の形式が未対応です",
            "Unsupported recovery document format",
            "不支持恢复文档的格式",
            "지원하지 않는 복구 문서 형식입니다"
        )
    );
    let charset = [
        Charset::Utf8,
        Charset::Utf16Le,
        Charset::Utf16Be,
        Charset::Cp932,
        Charset::EucJp,
        Charset::Iso2022Jp,
    ]
    .into_iter()
    .find(|c| c.name() == record.charset)
    .context(tr!(
        "復元文書の文字コードが未対応です",
        "Unsupported recovery document encoding",
        "不支持恢复文档的编码",
        "지원하지 않는 복구 문서 인코딩입니다"
    ))?;
    let codec = Codec {
        charset,
        bom: record.bom,
    };
    // Check the BOM declaration only. Unsaved text need not be encodable yet.
    codec.encode("")?;
    let original_path = record.origin.as_ref().map(|o| PathBuf::from(&o.path));
    let reopen = |origin: &Origin| -> Result<(FileSession, bool)> {
        let file = FileSession::reopen(origin.path.as_ref(), codec, MAX_ORIGINAL_BYTES)?;
        let changed = file.original_sha256() != origin.sha256;
        Ok((file, changed))
    };
    match record.body {
        Body::Stream {
            consumed,
            total,
            modified,
            patches,
        } => {
            let origin = record.origin.context(tr!(
                "復元する原本の場所がありません",
                "Missing original file path for recovery",
                "缺少用于恢复的原始文件路径",
                "복구할 원본 파일의 경로가 없습니다"
            ))?;
            ensure!(
                consumed <= total && codec.charset == Charset::Utf8,
                tr!(
                    "大容量文書の読込記録が不正です",
                    "Invalid loading record for a large file",
                    "大文件的加载记录无效",
                    "대용량 파일의 불러오기 기록이 올바르지 않습니다"
                )
            );
            let reopened =
                FileSession::reopen_stream(origin.path.as_ref(), consumed, total, origin.sha256)
                    .and_then(|file| {
                        // Only the consumed prefix is hashed while streaming. Also
                        // reject a changed timestamp for the still-unread suffix.
                        ensure!(
                            consumed == total
                                || (modified.is_some() && file.stream_modified() == modified),
                            tr!(
                                "読み込み途中の原本が更新されています",
                                "The original file changed before loading finished",
                                "原始文件在加载完成前已更改",
                                "불러오기가 끝나기 전에 원본 파일이 변경되었습니다"
                            )
                        );
                        Ok(file)
                    });
            let (file, rescued) = match reopened {
                Ok(mut file) => {
                    ensure!(
                        file.codec() == codec,
                        tr!(
                            "原本の文字コードが一致しません",
                            "Original file encoding mismatch",
                            "原始文件编码不匹配",
                            "원본 파일의 인코딩이 일치하지 않습니다"
                        )
                    );
                    file.document_mut().replay(patches)?;
                    (file, false)
                }
                Err(e) if patches.is_empty() => return Err(e),
                Err(_) => {
                    // Never splice edits into a different revision. Keep the
                    // ranges as well as insertions so deletions aren't silent.
                    let mut text = String::from(
                        "原本を照合できなかったため変更部分のみ救出しました。原本の本文は含まれていません。\n各範囲は直前の編集結果に対する UTF-8 バイト位置です（末尾を含みません）。\n",
                    );
                    for (index, (range, value)) in patches.into_iter().enumerate() {
                        writeln!(
                            text,
                            "\n変更 {}　{}..{} → {} バイト",
                            index + 1,
                            range.start,
                            range.end,
                            value.len()
                        )?;
                        text.push_str(&value);
                        text.push('\n');
                    }
                    let doc = Document::restored(text, true, None)?;
                    (FileSession::draft(doc, codec), true)
                }
            };
            Ok(Restored {
                file,
                rescued,
                changed: rescued,
                original_path,
            })
        }
        Body::Saved => {
            let origin = record.origin.context(tr!(
                "復元する原本の場所がありません",
                "Missing original file path for recovery",
                "缺少用于恢复的原始文件路径",
                "복구할 원본 파일의 경로가 없습니다"
            ))?;
            let (file, changed) = reopen(&origin)?;
            Ok(Restored {
                file,
                rescued: false,
                changed,
                original_path,
            })
        }
        Body::Captured {
            text,
            dirty,
            progress,
        } => {
            ensure!(
                record.origin.is_none() || dirty || progress.is_some(),
                tr!(
                    "保存済みの原本と復元本文が競合しています",
                    "Saved file conflicts with recovered text",
                    "已保存的原始文件与恢复的文本冲突",
                    "저장된 원본 파일과 복구된 본문이 충돌합니다"
                )
            );
            let matched = record
                .origin
                .as_ref()
                .and_then(|origin| match reopen(origin) {
                    Ok((file, false)) => Some(file),
                    _ => None,
                });
            let rescued = original_path.is_some() && matched.is_none();
            let doc = Document::restored(text, dirty || rescued, progress)?;
            let file = if let Some(mut file) = matched {
                *file.document_mut() = doc;
                file
            } else {
                FileSession::draft(doc, codec)
            };
            Ok(Restored {
                file,
                rescued,
                changed: false,
                original_path,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const UTF8: Codec = Codec {
        charset: Charset::Utf8,
        bom: false,
    };

    #[test]
    fn partial_stream_replays_only_changes_and_resumes_across_utf8_boundary() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("stream");
        // Include a BOM and put a three-byte character across the initial chunk.
        let text = format!("{}麦\r\n後半", "a".repeat(64 * 1024 - 4));
        fs::write(&path, format!("\u{feff}{text}"))?;
        let (mut file, _) = FileSession::start_stream(&path)?;
        assert!(!file.document().complete());
        file.document_mut().replace(0..2, "編集")?;
        let snap = Snapshot::capture(&file);
        assert!(file.document_mut().undo());
        let data = snap.encode()?;
        assert!(data.to_string().len() < 4096);
        let mut restored = restore(data)?.file;
        assert_eq!(restored.stream_progress(), file.stream_progress());
        assert!(restored.document().dirty() && !restored.document().complete());
        assert!(!restored.document_mut().undo());
        let mut reader = restored.resume_reader()?;
        while !restored.document().complete() {
            restored.append(reader.next_chunk()?)?;
        }
        let expected = format!("編集{}", &text[2..]);
        assert_eq!(restored.document().text(), expected);
        let again = Snapshot::capture(&restored).encode()?;
        assert!(again.to_string().len() < 4096);
        assert_eq!(restore(again)?.file.document().text(), expected);
        restored.save()?;
        assert_eq!(fs::read_to_string(&path)?, format!("\u{feff}{expected}"));
        Ok(())
    }

    #[test]
    fn partial_stream_rejects_a_same_size_change_after_the_consumed_prefix() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("stream");
        let mut bytes = vec![b'a'; 256 * 1024];
        fs::write(&path, &bytes)?;
        let (mut file, _) = FileSession::start_stream(&path)?;
        let stamp = file.stream_modified().unwrap();
        file.document_mut().replace(0..0, "変更")?;
        let data = Snapshot::capture(&file).encode()?;
        *bytes.last_mut().unwrap() = b'b';
        fs::write(&path, bytes)?;
        fs::File::options()
            .write(true)
            .open(&path)?
            .set_modified(stamp + std::time::Duration::from_secs(10))?;
        let copy = restore(data)?;
        assert!(copy.rescued && copy.changed && copy.file.path().is_none());
        Ok(())
    }

    #[test]
    fn stream_saves_rebase_recovery_after_undo_redo_and_new_branch() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("stream");
        fs::write(&path, "abc")?;
        let (mut file, _) = FileSession::start_stream(&path)?;
        file.document_mut().replace(0..1, "先")?;
        file.save()?;
        assert!(file.document_mut().undo());
        let undo = Snapshot::capture(&file);
        assert!(file.document_mut().redo());
        let clean = restore(Snapshot::capture(&file).encode()?)?;
        assert!(!clean.file.document().dirty());
        assert_eq!(restore(undo.encode()?)?.file.document().text(), "abc");
        assert!(file.document_mut().undo());
        file.document_mut().replace(2..3, "末")?;
        let mut restored = restore(Snapshot::capture(&file).encode()?)?.file;
        assert_eq!(restored.document().text(), "ab末");
        restored.save()?;
        restored.document_mut().replace(0..2, "再")?;
        let again = restore(Snapshot::capture(&restored).encode()?)?.file;
        assert_eq!(again.document().text(), "再末");
        assert_eq!(fs::read_to_string(&path)?, "ab末");
        Ok(())
    }

    #[test]
    fn stream_rejects_invalid_edits_and_detaches_fragments_on_source_mismatch() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("stream");
        fs::write(&path, "abc")?;
        let (mut file, _) = FileSession::start_stream(&path)?;
        file.document_mut().replace(1..2, "新規")?;
        let snapshot = Snapshot::capture(&file).encode()?;
        let mut invalid = snapshot.clone();
        invalid["body"]["Stream"]["patches"][0][0]["end"] = Value::from(999);
        assert!(restore(invalid).is_err());
        fs::write(&path, "xyz")?;
        for missing in [false, true] {
            if missing {
                fs::remove_file(&path)?;
            }
            let mut copy = restore(snapshot.clone())?;
            assert!(copy.rescued && copy.changed);
            assert!(copy.file.path().is_none() && copy.file.document().dirty());
            assert!(copy.file.document().text().contains("新規"));
            assert!(copy.file.document().text().contains("1..2"));
            assert!(copy.file.save().is_err());
            if missing {
                assert!(!path.exists());
            } else {
                assert_eq!(fs::read_to_string(&path)?, "xyz");
            }
        }
        Ok(())
    }

    #[test]
    fn drafts_retain_captured_revision_and_unencodable_edits() -> Result<()> {
        let codec = Codec {
            charset: Charset::Cp932,
            bom: false,
        };
        let mut file = FileSession::draft(Document::new("メモ"), codec);
        let clean = restore(Snapshot::capture(&file).encode()?)?;
        assert_eq!(clean.file.document().text(), "メモ");
        assert!(!clean.file.document().dirty());
        file.document_mut().replace(0..0, "🐭")?;
        let snapshot = Snapshot::capture(&file);
        file.document_mut().replace(0..4, "")?;
        let restored = restore(snapshot.encode()?)?;
        assert!(restored.file.document().dirty());
        assert_eq!(restored.file.document().text(), "🐭メモ");
        assert_eq!(restored.file.codec(), codec);
        assert!(!restored.rescued && !restored.changed);
        assert!(restored.original_path.is_none());
        Ok(())
    }

    #[test]
    fn matching_original_preserves_bom_mixed_breaks_and_undo_boundary() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("原稿");
        let codec = Codec {
            charset: Charset::Utf16Be,
            bom: true,
        };
        let mut file = FileSession::draft(Document::new("x\r\ny\nz\r"), codec);
        file.save_as_new(&path, codec)?;
        file.document_mut().replace(0..1, "麦")?;
        let mut restored = restore(Snapshot::capture(&file).encode()?)?;
        assert_eq!(restored.file.path(), file.path());
        assert!(!restored.rescued && !restored.changed);
        assert_eq!(restored.file.codec(), codec);
        let doc = restored.file.document_mut();
        assert!(!doc.undo());
        doc.replace(0..3, "新")?;
        assert!(doc.undo() && doc.dirty());
        assert_eq!(doc.text(), "麦\r\ny\nz\r");
        assert!(!doc.undo());
        restored.file.save()?;
        assert_eq!(fs::read(&path)?, codec.encode("麦\r\ny\nz\r")?);
        let saved = Snapshot::capture(&restored.file).encode()?;
        assert_eq!(saved["body"], "Saved");
        assert!(!restore(saved)?.changed);
        Ok(())
    }

    #[test]
    fn changed_or_missing_original_detaches_only_unsaved_text() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("a");
        fs::write(&path, "source")?;
        let mut file = FileSession::open(&path, Some(UTF8))?;
        let clean = Snapshot::capture(&file).encode()?;
        file.document_mut().replace(0..6, "edited")?;
        let edited = Snapshot::capture(&file).encode()?;
        fs::write(&path, "others")?;
        let updated = restore(clean.clone())?;
        assert!(updated.changed && !updated.rescued);
        assert_eq!(updated.file.document().text(), "others");
        for missing in [false, true] {
            if missing {
                fs::remove_file(&path)?;
                assert!(restore(clean.clone()).is_err());
            }
            let mut copy = restore(edited.clone())?;
            assert!(copy.rescued && !copy.changed);
            assert_eq!(copy.original_path.as_deref(), file.path());
            assert!(copy.file.path().is_none());
            assert!(copy.file.save().is_err());
            let again = restore(Snapshot::capture(&copy.file).encode()?)?;
            assert!(again.file.document().dirty());
            assert_eq!(again.file.document().text(), "edited");
            if missing {
                assert!(!path.exists());
            } else {
                assert_eq!(fs::read_to_string(&path)?, "others");
            }
        }
        Ok(())
    }

    #[test]
    fn partial_read_restores_pending_bytes_independently_of_edit_size() -> Result<()> {
        let bytes = "A\r\n🐭終".as_bytes();
        for split in [2, 6] {
            let mut doc = Document::streaming();
            doc.receive(0, &bytes[..split], false)?;
            doc.replace(0..1, "変更")?;
            let file = FileSession::draft(doc, UTF8);
            let data = Snapshot::capture(&file).encode()?;
            let mut restored = restore(data.clone())?.file;
            assert!(!restored.document().complete());
            let dir = tempfile::tempdir()?;
            assert!(restored.save_as_new(&dir.path().join("out"), UTF8).is_err());
            let doc = restored.document_mut();
            assert!(doc.receive(split - 1, b"x", false).is_err());
            doc.receive(split, &bytes[split..], true)?;
            assert_eq!(doc.text(), "変更\r\n🐭終");
            assert!(doc.complete() && doc.dirty());
            assert!(!doc.undo());
            let mut corrupt = data;
            corrupt["body"]["Captured"]["progress"]["offset"] = Value::from(0);
            assert!(restore(corrupt).is_err());
        }
        Ok(())
    }

    #[test]
    fn oversized_and_non_regular_originals_are_not_reopened() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("a");
        fs::write(&path, "ok")?;
        let mut file = FileSession::open(&path, None)?;
        let clean = Snapshot::capture(&file).encode()?;
        file.document_mut().replace(0..2, "recover")?;
        let edited = Snapshot::capture(&file).encode()?;
        fs::File::create(&path)?.set_len(MAX_ORIGINAL_BYTES + 1)?;
        assert!(restore(clean.clone()).is_err());
        assert!(restore(edited.clone())?.rescued);
        fs::remove_file(&path)?;
        fs::create_dir(&path)?;
        assert!(restore(clean).is_err());
        assert!(restore(edited)?.rescued);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn replacing_parent_with_link_never_reattaches_even_identical_bytes() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let folder = dir.path().join("current");
        let moved = dir.path().join("other");
        fs::create_dir(&folder)?;
        let path = folder.join("a");
        fs::write(&path, "same")?;
        let mut file = FileSession::open(&path, None)?;
        let clean = Snapshot::capture(&file).encode()?;
        file.document_mut().replace(0..0, "+")?;
        let edited = Snapshot::capture(&file).encode()?;
        fs::rename(&folder, &moved)?;
        std::os::unix::fs::symlink(&moved, &folder)?;
        assert!(restore(clean).is_err());
        assert!(restore(edited)?.rescued);
        assert!(file.save().is_err());
        assert_eq!(fs::read_to_string(moved.join("a"))?, "same");
        Ok(())
    }
}
