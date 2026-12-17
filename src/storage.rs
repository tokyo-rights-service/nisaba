//! Files owned by this editor. Never truncate an original in place.
pub use crate::stream::{Chunk, StreamReader};
use crate::{
    codec::{Charset, Codec},
    document::Document,
    stream::Stream,
};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

pub struct FileSession {
    path: Option<PathBuf>,
    original: Vec<u8>,
    original_sha256: [u8; 32],
    stream: Option<Stream>,
    codec: Codec,
    reversible: bool,
    doc: Document,
}

impl FileSession {
    pub(crate) fn original_bytes(&self) -> &[u8] {
        &self.original
    }
    pub fn original_sha256(&self) -> [u8; 32] {
        self.stream
            .as_ref()
            .map_or(self.original_sha256, |stream| stream.sha256)
    }

    pub fn start_stream(path: &Path) -> Result<(Self, StreamReader)> {
        Self::start_at(path.canonicalize()?, None)
    }

    fn start_at(path: PathBuf, through: Option<u64>) -> Result<(Self, StreamReader)> {
        let (stream, codec, doc, reader) = Stream::start(&path, through)?;
        let mut file = Self::draft(doc, codec);
        file.path = Some(path);
        file.stream = Some(stream);
        Ok((file, reader))
    }

    pub(crate) fn reopen_stream(
        path: &Path,
        consumed: u64,
        total: u64,
        sha256: [u8; 32],
    ) -> Result<Self> {
        ensure!(
            check_original_path(path)?.len() == total,
            tr!(
                "原本のサイズが変更されています",
                "Original file size has changed",
                "原始文件大小已更改",
                "원본 파일 크기가 변경되었습니다"
            )
        );
        let (file, _) = Self::start_at(path.to_owned(), Some(consumed))?;
        ensure!(
            file.stream_progress() == Some((consumed, total)) && file.original_sha256() == sha256,
            tr!(
                "原本が変更されています",
                "The original file has changed",
                "原始文件已更改",
                "원본 파일이 변경되었습니다"
            )
        );
        Ok(file)
    }

    /// The view shares the persistent buffer, never the file path, source
    /// bytes or undo stacks. Only the owner can commit a structured edit.
    pub fn stage_view(&self) -> Self {
        let mut view = Self::draft(self.doc.stage(), self.codec);
        view.stream = self.stream.clone();
        view
    }

    pub fn streamed_copy(&self) -> Result<Self> {
        let stream = self.stream.clone().context(tr!(
            "段階読み込みの文書ではありません",
            "This document is not loaded in stages",
            "此文档未使用分段加载",
            "단계별로 불러오는 문서가 아닙니다"
        ))?;
        let mut file = Self::draft(self.doc.clone(), self.codec);
        file.path = self.path.clone();
        file.stream = Some(stream);
        Ok(file)
    }

    /// Install the saved snapshot's baseline without replacing newer edits.
    pub fn adopt_save(&mut self, snapshot: Self) -> Result<()> {
        self.check_complete()?;
        snapshot.check_complete()?;
        ensure!(
            self.is_streamed() && snapshot.is_streamed() && !snapshot.doc.dirty(),
            tr!(
                "保存が完了した大容量ファイルを指定してください",
                "Choose a large file that has finished saving",
                "请选择已保存完毕的大文件",
                "저장이 완료된 대용량 파일을 지정하세요"
            )
        );
        self.doc.adopt_save(&snapshot.doc)?;
        self.path = snapshot.path;
        self.stream = snapshot.stream;
        self.codec = snapshot.codec;
        Ok(())
    }

    pub fn is_streamed(&self) -> bool {
        self.stream.is_some()
    }

    pub fn stream_progress(&self) -> Option<(u64, u64)> {
        self.stream.as_ref().map(|s| (s.offset, s.total))
    }

    pub(crate) fn stream_modified(&self) -> Option<std::time::SystemTime> {
        self.stream.as_ref()?.modified()
    }

    pub fn resume_reader(&self) -> Result<StreamReader> {
        self.stream
            .as_ref()
            .context(tr!(
                "段階読み込みの文書ではありません",
                "This document is not loaded in stages",
                "此文档未使用分段加载",
                "단계별로 불러오는 문서가 아닙니다"
            ))?
            .reader()
    }

    pub fn append(&mut self, chunk: Chunk) -> Result<()> {
        self.stream
            .as_mut()
            .context(tr!(
                "段階読み込みの文書ではありません",
                "This document is not loaded in stages",
                "此文档未使用分段加载",
                "단계별로 불러오는 문서가 아닙니다"
            ))?
            .append(chunk, self.codec, &mut self.doc)
    }
    pub fn open(path: &Path, selected: Option<Codec>) -> Result<Self> {
        let path = path.canonicalize()?;
        let original = fs::read(&path)?;
        Self::from_bytes(path, original, selected)
    }

    /// A stored path was canonical when captured. Never silently follow a
    /// replacement link (including one in an ancestor directory) on restart.
    pub(crate) fn reopen(path: &Path, codec: Codec, limit: u64) -> Result<Self> {
        check_original_path(path)?;
        let file = fs::File::open(path)?;
        let meta = file.metadata()?;
        ensure!(
            meta.is_file() && meta.len() <= limit,
            tr!(
                "復元対象の種類または容量が対象外です",
                "Unsupported file type or size for recovery",
                "不支持恢复此类型或大小的文件",
                "복구할 수 없는 파일 형식 또는 크기입니다"
            )
        );
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        file.take(limit + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= limit,
            tr!(
                "復元対象が容量上限を超えました",
                "File exceeds the recovery size limit",
                "文件超过恢复大小上限",
                "파일이 복구 용량 한도를 넘었습니다"
            )
        );
        check_original_path(path)?;
        Self::from_bytes(path.to_owned(), bytes, Some(codec))
    }

    /// Install bytes already read by a bounded reader. The caller checks
    /// their fingerprint. Saves still compare the baseline to the disk.
    pub fn open_snapshot(path: &Path, original: Vec<u8>, codec: Codec) -> Result<Self> {
        check_original_path(path)?;
        Self::from_bytes(path.to_owned(), original, Some(codec))
    }

    fn from_bytes(path: PathBuf, original: Vec<u8>, selected: Option<Codec>) -> Result<Self> {
        let codec = match selected {
            Some(codec) => codec,
            None => Codec::detect(&original)?,
        };
        let text = codec.decode(&original)?;
        let reversible = codec.encode(&text).is_ok_and(|encoded| encoded == original);
        Ok(Self {
            path: Some(path),
            original_sha256: Sha256::digest(&original).into(),
            stream: None,
            original,
            codec,
            reversible,
            doc: Document::new(text),
        })
    }
    /// Follow a completed filesystem rename, keeping the original save baseline.
    pub fn follow_rename(&mut self, old: &Path, new: &Path) {
        if let Some(path) = &mut self.path
            && let Ok(tail) = path.strip_prefix(old)
        {
            *path = if tail.as_os_str().is_empty() {
                new.to_owned()
            } else {
                new.join(tail)
            };
        }
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }
    pub fn draft(doc: Document, codec: Codec) -> Self {
        Self {
            path: None,
            original: vec![],
            original_sha256: [0; 32],
            stream: None,
            codec,
            reversible: true,
            doc,
        }
    }
    pub fn codec(&self) -> Codec {
        self.codec
    }
    pub fn document(&self) -> &Document {
        &self.doc
    }
    pub fn document_mut(&mut self) -> &mut Document {
        &mut self.doc
    }

    /// New paths only. A failed attempt leaves the document and existing destination intact.
    pub fn save_as_new(&mut self, path: &Path, codec: Codec) -> Result<()> {
        self.check_complete()?;
        if self.is_streamed() {
            let (tmp, next) = self.stage_stream(path, codec)?;
            tmp.persist_noclobber(path).context(tr!(
                "保存先が存在するか作成できません",
                "Destination already exists or cannot be created",
                "目标已存在或无法创建",
                "저장 대상이 이미 있거나 만들 수 없습니다"
            ))?;
            self.path = Some(path.canonicalize()?);
            self.codec = codec;
            self.stream = Some(next);
            self.doc.mark_saved();
            return Ok(());
        }
        let copy_original = self.path.is_some() && self.codec == codec && !self.doc.dirty();
        let bytes = if copy_original {
            self.original.clone()
        } else {
            if self.codec == codec {
                self.check_encoding()?;
            }
            serialize(&self.doc, codec)?
        };
        let tmp = stage(path, &bytes)?;
        tmp.persist_noclobber(path).context(tr!(
            "保存先が存在するか作成できません",
            "Destination already exists or cannot be created",
            "目标已存在或无法创建",
            "저장 대상이 이미 있거나 만들 수 없습니다"
        ))?;
        let path = path.canonicalize()?;
        self.path = Some(path);
        self.accept_save(bytes);
        self.codec = codec;
        if !copy_original {
            self.reversible = true;
        }
        Ok(())
    }

    fn accept_save(&mut self, bytes: Vec<u8>) {
        self.original_sha256 = Sha256::digest(&bytes).into();
        self.original = bytes;
        self.doc.mark_saved();
    }

    fn check_encoding(&self) -> Result<()> {
        // Stateful encodings can change the escape sequences around an edit.
        // Until the original byte spans are tracked, require an explicit export.
        ensure!(
            self.reversible && self.codec.charset != Charset::Iso2022Jp,
            tr!(
                "原本の符号化を保てません。UTF-8 を指定して別名保存してください",
                "Cannot preserve the original encoding. Save as a new file using UTF-8.",
                "无法保留原编码。请用 UTF-8 另存为新文件。",
                "원본 인코딩을 유지할 수 없습니다. UTF-8로 다른 이름으로 저장하세요."
            )
        );
        Ok(())
    }

    fn check_complete(&self) -> Result<()> {
        ensure!(
            self.doc.complete() && self.stream.as_ref().is_none_or(|s| s.offset == s.total),
            tr!(
                "読み込みが終わるまで保存できません",
                "Wait for loading to finish before saving",
                "请等待加载完成后再保存",
                "불러오기가 끝난 후 저장하세요"
            )
        );
        Ok(())
    }

    fn stage_stream(&self, path: &Path, codec: Codec) -> Result<(NamedTempFile, Stream)> {
        let mut tmp = temporary(path)?;
        let stream = Stream::write(self.doc.buffer(), codec, tmp.as_file_mut())?;
        tmp.as_file().sync_all()?;
        Ok((tmp, stream))
    }

    pub fn save(&mut self) -> Result<()> {
        self.check_complete()?;
        let path = self.path.as_deref().context(tr!(
            "保存先を指定してください",
            "Choose a save location",
            "请选择保存位置",
            "저장 위치를 지정하세요"
        ))?;
        if !self.doc.dirty() {
            return Ok(());
        }
        self.check_encoding()?;
        let metadata = check_original_path(path)?;
        ensure!(
            !metadata.permissions().readonly(),
            tr!(
                "書き込み可能な通常ファイルではありません",
                "A writable regular file is required",
                "需要可写的普通文件",
                "쓰기 가능한 일반 파일이 필요합니다"
            )
        );
        if let Some(stream) = &self.stream {
            let (tmp, next) = self.stage_stream(path, self.codec)?;
            tmp.as_file().set_permissions(metadata.permissions())?;
            stream.verify(path)?;
            tmp.persist(path).context(tr!(
                "原本を置き換えられませんでした",
                "Could not replace the original file",
                "无法替换原始文件",
                "원본 파일을 교체하지 못했습니다"
            ))?;
            self.stream = Some(next);
            self.doc.mark_saved();
            return Ok(());
        }
        let bytes = serialize(&self.doc, self.codec)?;
        let tmp = stage(path, &bytes)?;
        tmp.as_file().set_permissions(metadata.permissions())?;
        ensure!(
            check_original_path(path)?.len() == self.original.len() as u64
                && fs::read(path)? == self.original,
            tr!(
                "外部でファイルが変更されています。別名で保存してください",
                "File changed externally. Save under a different name.",
                "文件已在外部更改，请另存为其他名称。",
                "파일이 외부에서 변경되었습니다. 다른 이름으로 저장하세요."
            )
        );
        tmp.persist(path).context(tr!(
            "原本を置き換えられませんでした",
            "Could not replace the original file",
            "无法替换原始文件",
            "원본 파일을 교체하지 못했습니다"
        ))?;
        self.accept_save(bytes);
        Ok(())
    }
}

pub(crate) fn check_original_path(path: &Path) -> Result<fs::Metadata> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        meta.is_file() && path.canonicalize()?.as_os_str() == path.as_os_str(),
        tr!(
            "元の場所に通常ファイルがありません",
            "No regular file at the original location",
            "原位置没有普通文件",
            "원래 위치에 일반 파일이 없습니다"
        )
    );
    Ok(meta)
}

fn serialize(doc: &Document, codec: Codec) -> Result<Vec<u8>> {
    let text = doc.text();
    let bytes = codec.encode(&text)?;
    ensure!(
        codec.decode(&bytes)? == text,
        tr!(
            "保存後に文字が変化するため中止しました",
            "Save stopped because it would change characters",
            "保存会更改字符，已停止",
            "저장하면 문자가 바뀌므로 중단했습니다"
        )
    );
    Ok(bytes)
}

fn temporary(path: &Path) -> Result<NamedTempFile> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    Ok(NamedTempFile::new_in(dir)?)
}

fn stage(path: &Path, bytes: &[u8]) -> Result<NamedTempFile> {
    let mut tmp = temporary(path)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    Ok(tmp)
}
