//! UTF-8 input in contiguous, verified chunks. The reader lives on a worker.
//! Byte counts and SHA-256 cover the source BOM; document offsets exclude it.
use crate::{
    buffer::Buffer,
    codec::{Charset, Codec},
    document::Document,
    storage::check_original_path,
};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, Metadata},
    io::{BufWriter, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

pub const MAX_BYTES: u64 = 1024 * 1024 * 1024;
const FIRST: u64 = 64 * 1024;
const BLOCK: u64 = 1024 * 1024;
const BOM: &[u8] = b"\xef\xbb\xbf";
fn original_changed() -> &'static str {
    tr!(
        "読み込み中に原本が変更されました。別版として開いてください",
        "Original file changed during loading. Open it as a separate version.",
        "原始文件在加载时已更改。请作为其他版本打开。",
        "불러오는 중에 원본 파일이 변경되었습니다. 별도 버전으로 여세요."
    )
}

#[derive(PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: SystemTime,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
    #[cfg(windows)]
    created: SystemTime,
}

impl Stamp {
    fn read(meta: Metadata) -> Result<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;

        ensure!(
            meta.is_file(),
            tr!(
                "通常ファイルを指定してください",
                "Choose a regular file",
                "请选择普通文件",
                "일반 파일을 지정하세요"
            )
        );
        Ok(Self {
            len: meta.len(),
            modified: meta.modified()?,
            #[cfg(unix)]
            identity: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
            #[cfg(windows)]
            created: meta.created()?,
        })
    }
}

struct Source {
    path: PathBuf,
    stamp: Stamp,
}

impl Source {
    fn new(path: &Path) -> Result<Self> {
        let stamp = Stamp::read(check_original_path(path)?)?;
        ensure!(
            stamp.len <= MAX_BYTES,
            tr!(
                "1 GiB を超えるファイルは対象外です",
                "Files larger than 1 GiB are unsupported",
                "不支持超过 1 GiB 的文件",
                "1 GiB를 넘는 파일은 지원하지 않습니다"
            )
        );
        Ok(Self {
            path: path.to_owned(),
            stamp,
        })
    }

    fn check(&self) -> Result<()> {
        ensure!(
            Stamp::read(check_original_path(&self.path)?)? == self.stamp,
            original_changed()
        );
        Ok(())
    }

    fn open(&self) -> Result<File> {
        self.check()?;
        let file = File::open(&self.path)?;
        ensure!(
            Stamp::read(file.metadata()?)? == self.stamp,
            original_changed()
        );
        Ok(file)
    }
}

fn hash_prefix(file: &mut File, mut count: u64) -> Result<Sha256> {
    let mut hash = Sha256::new();
    let mut buf = vec![0; count.min(BLOCK) as usize];
    while count != 0 {
        let bytes = &mut buf[..count.min(BLOCK) as usize];
        file.read_exact(bytes)?;
        hash.update(&*bytes);
        count -= bytes.len() as u64;
    }
    Ok(hash)
}

fn validate(bytes: &[u8]) -> Result<()> {
    ensure!(
        !bytes.contains(&0) && !bytes.contains(&0x1b),
        tr!(
            "大容量ファイルは NUL・ESC を含まない UTF-8 に対応しています",
            "Large files require UTF-8 without NUL or ESC",
            "大文件需为不含 NUL 或 ESC 的 UTF-8 文件",
            "대용량 파일은 NUL과 ESC가 없는 UTF-8만 지원합니다"
        )
    );
    Ok(())
}

pub struct Chunk {
    source: Arc<Source>,
    offset: u64,
    bytes: Vec<u8>,
    sha256: [u8; 32],
}

pub struct StreamReader {
    source: Arc<Source>,
    file: Option<File>,
    offset: u64,
    hash: Sha256,
    expected: [u8; 32],
}

impl StreamReader {
    pub fn next_chunk(&mut self) -> Result<Chunk> {
        ensure!(
            self.offset < self.source.stamp.len,
            tr!(
                "読み込みは完了しています",
                "Loading is complete",
                "已加载完毕",
                "불러오기가 완료되었습니다"
            )
        );
        self.read(BLOCK)
    }

    fn read(&mut self, limit: u64) -> Result<Chunk> {
        // After interruption or an I/O error, recheck every consumed byte
        // before trusting the offset. This work stays off the UI thread.
        let mut file = if let Some(file) = self.file.take() {
            self.source.check()?;
            file
        } else {
            let mut file = self.source.open()?;
            self.hash = hash_prefix(&mut file, self.offset)?;
            ensure!(
                <[u8; 32]>::from(self.hash.clone().finalize()) == self.expected,
                original_changed()
            );
            file
        };
        let offset = self.offset;
        let size = limit.min(self.source.stamp.len - offset);
        let mut bytes = vec![0; size as usize];
        file.read_exact(&mut bytes)?;
        validate(&bytes)?;
        self.source.check()?;
        self.hash.update(&bytes);
        self.expected = self.hash.clone().finalize().into();
        self.offset += size;
        // A completed reader may outlive its final chunk. In particular,
        // Windows must be able to replace the original on the next save.
        if self.offset < self.source.stamp.len {
            self.file = Some(file);
        }
        Ok(Chunk {
            source: self.source.clone(),
            offset,
            bytes,
            sha256: self.expected,
        })
    }
}

#[derive(Clone)]
pub(crate) struct Stream {
    pub offset: u64,
    pub total: u64,
    pub sha256: [u8; 32],
    source: Option<Arc<Source>>,
}

impl Stream {
    pub fn modified(&self) -> Option<SystemTime> {
        self.source.as_ref().map(|source| source.stamp.modified)
    }

    pub fn start(
        path: &Path,
        through: Option<u64>,
    ) -> Result<(Self, Codec, Document, StreamReader)> {
        let source = Arc::new(Source::new(path)?);
        let total = source.stamp.len;
        let end = through.unwrap_or_else(|| FIRST.min(total));
        ensure!(
            (total.min(3)..=total).contains(&end),
            tr!(
                "読み込み位置が不正です",
                "Invalid read position",
                "读取位置无效",
                "읽기 위치가 올바르지 않습니다"
            )
        );
        let mut stream = Self {
            offset: 0,
            total,
            sha256: Sha256::digest([]).into(),
            source: Some(source),
        };
        let mut reader = stream.reader()?;
        let first = reader.read(end.min(FIRST))?;
        let codec = Codec {
            charset: Charset::Utf8,
            bom: first.bytes.starts_with(BOM),
        };
        let mut doc = Document::streaming();
        stream.append(first, codec, &mut doc)?;
        while stream.offset < end {
            let chunk = reader.read((end - stream.offset).min(BLOCK))?;
            stream.append(chunk, codec, &mut doc)?;
        }
        Ok((stream, codec, doc, reader))
    }

    pub fn reader(&self) -> Result<StreamReader> {
        Ok(StreamReader {
            source: self.source.clone().context(tr!(
                "読み込みは完了しています",
                "Loading is complete",
                "已加载完毕",
                "불러오기가 완료되었습니다"
            ))?,
            file: None,
            offset: self.offset,
            hash: Sha256::new(),
            expected: self.sha256,
        })
    }

    pub fn append(&mut self, chunk: Chunk, codec: Codec, doc: &mut Document) -> Result<()> {
        let source = self.source.as_ref().context(tr!(
            "読み込みは完了しています",
            "Loading is complete",
            "已加载完毕",
            "불러오기가 완료되었습니다"
        ))?;
        ensure!(
            Arc::ptr_eq(source, &chunk.source) && chunk.offset == self.offset,
            tr!(
                "異なる原本または読み込み位置です",
                "Original file or read position differs",
                "原始文件或读取位置不一致",
                "원본 파일 또는 읽기 위치가 다릅니다"
            )
        );
        source.check()?;
        let end = self.offset + chunk.bytes.len() as u64;
        let skip = if codec.bom { BOM.len() } else { 0 };
        let bytes = if self.offset == 0 {
            &chunk.bytes[skip..]
        } else {
            &chunk.bytes
        };
        let offset = (self.offset as usize).saturating_sub(skip);
        doc.receive(offset, bytes, end == self.total).context(tr!(
            "大容量ファイルは UTF-8 のみ読み込めます",
            "Large files can only be opened as UTF-8",
            "大文件仅支持以 UTF-8 打开",
            "대용량 파일은 UTF-8로만 열 수 있습니다"
        ))?;
        self.offset = end;
        self.sha256 = chunk.sha256;
        if self.offset == self.total {
            self.source = None;
        }
        Ok(())
    }

    pub fn verify(&self, path: &Path) -> Result<()> {
        let current = Source::new(path)?;
        ensure!(
            current.stamp.len == self.total,
            tr!(
                "外部でファイルが変更されています",
                "File changed externally",
                "文件已在外部更改",
                "파일이 외부에서 변경되었습니다"
            )
        );
        let mut file = current.open()?;
        let actual: [u8; 32] = hash_prefix(&mut file, self.total)?.finalize().into();
        current.check()?;
        ensure!(
            actual == self.sha256,
            tr!(
                "外部でファイルが変更されています。別名で保存してください",
                "File changed externally. Save under a different name.",
                "文件已在外部更改，请另存为其他名称。",
                "파일이 외부에서 변경되었습니다. 다른 이름으로 저장하세요."
            )
        );
        Ok(())
    }

    pub fn write(buffer: &Buffer, codec: Codec, file: &mut File) -> Result<Self> {
        ensure!(
            codec.charset == Charset::Utf8,
            tr!(
                "大容量ファイルの保存は UTF-8 を指定してください",
                "Choose UTF-8 to save large files",
                "保存大文件时请选择 UTF-8",
                "대용량 파일을 저장하려면 UTF-8을 지정하세요"
            )
        );
        let bom = if codec.bom { BOM } else { &[] };
        let total = buffer.len() as u64 + bom.len() as u64;
        ensure!(
            total <= MAX_BYTES,
            tr!(
                "保存後のサイズが 1 GiB を超えています",
                "Saved size would exceed 1 GiB",
                "保存后的大小将超过 1 GiB",
                "저장 후 크기가 1 GiB를 넘습니다"
            )
        );
        let mut writer = BufWriter::new(file);
        let mut hash = Sha256::new();
        writer.write_all(bom)?;
        hash.update(bom);
        let mut first = true;
        let mut write = |part: &str| -> Result<()> {
            ensure!(
                !first || codec.bom || !part.starts_with('\u{feff}'),
                tr!(
                    "先頭文字が BOM と競合しています",
                    "First character conflicts with the BOM",
                    "首字符与 BOM 冲突",
                    "첫 문자가 BOM과 충돌합니다"
                )
            );
            first = false;
            validate(part.as_bytes())?;
            writer.write_all(part.as_bytes())?;
            hash.update(part.as_bytes());
            Ok(())
        };
        let mut result = Ok(());
        buffer.visit(&mut |part| {
            if result.is_ok() {
                result = write(part);
            }
        });
        result?;
        writer.flush()?;
        Ok(Self {
            offset: total,
            total,
            sha256: hash.finalize().into(),
            source: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        handoff::{Layout, Peer, plan_open},
        storage::FileSession,
    };
    use std::fs;

    const UTF8: Codec = Codec {
        charset: Charset::Utf8,
        bom: false,
    };

    #[test]
    fn early_edit_and_resume_preserve_bom_boundaries_and_undo() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("source.csv");
        let copy = dir.path().join("other.csv");
        // The first boundary is inside the emoji. The second divides CRLF.
        // Both are within a quoted CSV field.
        let first = format!("001,\"{}", "a".repeat(FIRST as usize - 10));
        let text = format!("{first}🐭{}\r\n麦\",\n", "b".repeat(BLOCK as usize - 3));
        let codec = Codec { bom: true, ..UTF8 };
        let bytes = codec.encode(&text)?;
        fs::write(&path, &bytes)?;
        let (mut file, mut reader) = FileSession::start_stream(&path)?;
        assert_eq!(file.stream_progress(), Some((FIRST, bytes.len() as u64)));
        assert_eq!(file.codec(), codec);
        assert_eq!(file.document().text(), first);
        assert!(file.original_bytes().is_empty());
        file.document_mut().replace(0..3, "先頭")?;
        assert!(file.save().is_err());
        assert!(file.save_as_new(&copy, codec).is_err());
        assert!(!copy.exists());
        let old = reader.next_chunk()?;
        drop(reader);
        let mut reader = file.resume_reader()?;
        file.append(reader.next_chunk()?)?;
        assert!(file.append(old).is_err());
        assert!(file.document().text().ends_with('b'));
        assert_eq!(
            file.stream_progress(),
            Some((FIRST + BLOCK, bytes.len() as u64))
        );
        file.append(reader.next_chunk()?)?;
        assert!(file.document().complete());
        assert!(reader.next_chunk().is_err());
        assert!(reader.file.is_none());
        assert!(file.resume_reader().is_err());
        assert!(file.document_mut().undo());
        assert_eq!(file.document().text(), text);
        assert!(file.document_mut().redo());
        file.save()?;
        let expected = text.replacen("001", "先頭", 1);
        assert_eq!(fs::read(&path)?, codec.encode(&expected)?);
        assert!(!file.document().dirty());
        file.save_as_new(&copy, UTF8)?;
        assert_eq!(fs::read(&copy)?, expected.as_bytes());
        let len = expected.len() as u64;
        assert_eq!(file.stream_progress(), Some((len, len)));
        assert_eq!(
            file.original_sha256(),
            <[u8; 32]>::from(Sha256::digest(expected.as_bytes()))
        );
        Ok(())
    }

    #[test]
    fn foreign_chunk_and_replacement_between_read_and_append_stop_safely() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("a");
        let text = "a".repeat(FIRST as usize + 20);
        fs::write(&path, &text)?;
        let (mut file, mut reader) = FileSession::start_stream(&path)?;
        let (_, mut other) = FileSession::start_stream(&path)?;
        assert!(file.append(other.next_chunk()?).is_err());
        let last = reader.next_chunk()?;
        file.document_mut().replace(0..1, "編集")?;
        fs::write(&path, "new")?;
        assert!(file.append(last).is_err());
        assert!(file.resume_reader()?.next_chunk().is_err());
        assert!(!file.document().complete());
        assert!(file.document().text().starts_with("編集"));
        assert!(file.save().is_err());
        assert_eq!(fs::read_to_string(&path)?, "new");
        Ok(())
    }

    #[test]
    fn malformed_input_and_unsupported_exports_never_replace_original() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("a");
        for invalid in [&b"\xff\xfe"[..], b"x\0y", b"\x1b$B", b"\x82\xa0"] {
            fs::write(&path, invalid)?;
            assert!(FileSession::start_stream(&path).is_err());
        }
        let mut bytes = vec![b'a'; FIRST as usize];
        bytes.push(0xc2);
        fs::write(&path, &bytes)?;
        let (mut file, mut reader) = FileSession::start_stream(&path)?;
        file.document_mut().replace(0..1, "星")?;
        assert!(file.append(reader.next_chunk()?).is_err());
        assert!(file.save().is_err());
        assert_eq!(fs::read(&path)?, bytes);
        drop(reader);
        fs::write(&path, "abc")?;
        let (mut file, _) = FileSession::start_stream(&path)?;
        file.document_mut().replace(0..0, "\u{feff}")?;
        assert!(file.save().is_err());
        let copy = dir.path().join("copy");
        assert!(
            file.save_as_new(
                &copy,
                Codec {
                    charset: Charset::Cp932,
                    bom: false
                }
            )
            .is_err()
        );
        assert!(!copy.exists());
        assert_eq!(fs::read_to_string(&path)?, "abc");
        Ok(())
    }

    #[test]
    fn adopting_background_save_keeps_later_edits_and_detects_stale_source() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("a.tsv");
        fs::write(&path, "A")?;
        let (mut file, _) = FileSession::start_stream(&path)?;
        let layout = Layout {
            delimiter: '\t',
            simple: false,
            header_line: None,
        };
        assert!(plan_open(Peer::Version1, &file, layout, None).is_err());
        file.document_mut().replace(0..1, "B")?;
        let mut background = file.streamed_copy()?;
        file.document_mut().replace(1..1, "C")?;
        background.save()?;
        file.adopt_save(background)?;
        assert_eq!(file.document().text(), "BC");
        assert!(file.document().dirty());
        assert!(file.document_mut().undo());
        assert!(!file.document().dirty());
        assert!(file.document_mut().redo());
        file.save()?;
        assert_eq!(fs::read_to_string(&path)?, "BC");
        file.document_mut().replace(0..1, "D")?;
        fs::write(&path, "XY")?;
        assert!(file.save().is_err());
        assert!(file.document().dirty());
        assert_eq!(fs::read_to_string(&path)?, "XY");
        let copy = dir.path().join("copy");
        file.save_as_new(&copy, UTF8)?;
        assert_eq!(fs::read_to_string(copy)?, "DC");
        Ok(())
    }

    /// D2. The default ignored-test run uses 10 MB. Opt in explicitly to
    /// 1 GB, which needs another 1 GB for the staged replacement.
    #[test]
    #[ignore = "synthetic TSV stream and save, run separately in release mode"]
    fn d2_stream_save_reload() -> Result<()> {
        use std::time::Instant;
        let blocks = if std::env::var("NISABA_TEST_GB").as_deref() == Ok("1") {
            1000
        } else {
            10
        };
        let pair = |title: &str| {
            format!(
                "00123\t\"{title}\"\t{}\t12500\t\r\n00124\t\"星の記憶\"\t{}\t8300\t\n",
                "x".repeat(223),
                "y".repeat(222)
            )
        };
        let before = pair("麦の歌");
        assert_eq!(before.len(), 500);
        let block = before.repeat(2000);
        let first = pair("黄金の麦") + &before.repeat(1999);
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("d2.tsv");
        let mut source = File::create(&path)?;
        for _ in 0..blocks {
            source.write_all(block.as_bytes())?;
        }
        source.sync_all()?;
        drop(source);

        let start = Instant::now();
        let (mut file, mut reader) = FileSession::start_stream(&path)?;
        let ready = start.elapsed();
        file.document_mut().replace(7..16, "黄金の麦")?;
        let edited = start.elapsed();
        while !file.document().complete() {
            file.append(reader.next_chunk()?)?;
        }
        drop(reader);
        let loaded = start.elapsed();
        let input_hash = file.original_sha256();
        let saving = Instant::now();
        file.save()?;
        let saved = saving.elapsed();
        let output_hash = file.original_sha256();
        drop(file);

        let start = Instant::now();
        let (mut file, mut reader) = FileSession::start_stream(&path)?;
        while !file.document().complete() {
            file.append(reader.next_chunk()?)?;
        }
        let reloaded = start.elapsed();
        assert_eq!(output_hash, file.original_sha256());
        let mut at = 0;
        file.document().buffer().visit(&mut |part| {
            let mut bytes = part.as_bytes();
            while !bytes.is_empty() {
                let expected = if at < first.len() {
                    &first.as_bytes()[at..]
                } else {
                    &block.as_bytes()[(at - first.len()) % block.len()..]
                };
                let n = bytes.len().min(expected.len());
                assert!(
                    bytes[..n] == expected[..n],
                    "reloaded bytes differ at block offset {at}"
                );
                at += n;
                bytes = &bytes[n..];
            }
        });
        assert_eq!(at, first.len() + (blocks - 1) * block.len());
        let edit = edited - ready;
        eprintln!(
            "{blocks} MB, ready={ready:?} edit={edit:?} loaded={loaded:?} save={saved:?} reload={reloaded:?} bytes={at}"
        );
        eprintln!("sha256 {input_hash:02x?} -> {output_hash:02x?}");
        Ok(())
    }
}
