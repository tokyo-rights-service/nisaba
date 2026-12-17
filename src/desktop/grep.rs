//! Read-only folder search. Source offsets refer to decoded UTF-8, while
//! fingerprints cover every original byte, including the BOM.
use super::{folders, placement, settings};
use anyhow::{Context, Result, ensure};
use nisaba::{codec::Codec, search::Query};
use regex::{Regex, RegexBuilder};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, ReadDir},
    io::Read,
    ops::Range,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub range: Range<usize>,
    pub line: usize,
    pub preview: String,
    pub hash: [u8; 32],
    pub codec: Codec,
}

#[derive(Default, Debug)]
pub struct Report {
    pub entries: Vec<Entry>,
    pub files: usize,
    pub errors: usize,
    pub first_error: Option<String>,
    pub truncated: bool,
}

impl Report {
    fn record_error(&mut self, path: &Path, error: impl std::fmt::Display) {
        self.errors += 1;
        self.first_error
            .get_or_insert_with(|| format!("{error:#}　{}", path.display()));
    }
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    ensure!(
        !cancel.load(Ordering::Relaxed),
        tr!(
            "フォルダ内検索を中止しました",
            "Folder search canceled",
            "已取消文件夹搜索",
            "폴더 검색을 취소했습니다"
        )
    );
    Ok(())
}

fn filenames(pattern: &str) -> Result<Regex> {
    let mut parts = Vec::new();
    for term in pattern.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        ensure!(
            !term.contains(['/', '\\', '\0']),
            tr!(
                "パスを含まないファイル名パターンを指定してください",
                "Enter a file name pattern without a path",
                "请输入不含路径的文件名模式",
                "경로 없이 파일 이름 패턴을 입력하세요"
            )
        );
        parts.push(regex::escape(term).replace(r"\*", ".*").replace(r"\?", "."));
    }
    if parts.is_empty() {
        parts.push(".*".into());
    }
    Ok(RegexBuilder::new(&format!(r"\A(?:{})\z", parts.join("|")))
        .case_insensitive(true)
        .dot_matches_new_line(true)
        .build()?)
}

fn state_root() -> Result<Option<PathBuf>> {
    let Some(path) = placement::directory() else {
        return Ok(None);
    };
    if path.try_exists()? {
        Ok(Some(path.canonicalize()?))
    } else {
        Ok(Some(std::path::absolute(path)?))
    }
}

fn reserved(path: &Path, state: Option<&Path>) -> bool {
    let Some(first) = state
        .and_then(|root| path.strip_prefix(root).ok())
        .and_then(|rest| rest.iter().next())
    else {
        return false;
    };
    let name = first.to_string_lossy();
    settings::reserved(first)
        || first.eq_ignore_ascii_case("recovery")
        || first.eq_ignore_ascii_case("window.json")
        || (name.starts_with("window-") && name.ends_with(".tmp"))
        || name.starts_with(".tmp")
}

#[cfg(unix)]
type DirectoryId = (u64, u64);
#[cfg(windows)]
type DirectoryId = PathBuf;

// Keep only the open ancestors, not a list of all files in a large directory.
struct Folder {
    path: PathBuf,
    id: DirectoryId,
    children: ReadDir,
}

impl Folder {
    fn open(path: PathBuf) -> Result<Self> {
        folders::check_directory(&path)?;
        #[cfg(unix)]
        let id = {
            use std::os::unix::fs::MetadataExt;
            let meta = fs::symlink_metadata(&path)?;
            (meta.dev(), meta.ino())
        };
        #[cfg(windows)]
        let id = path.canonicalize()?;
        let children = fs::read_dir(&path)?;
        Ok(Self { path, id, children })
    }
}

fn regular(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false; // All reparse points, including junctions.
        }
    }
    meta.is_file() || meta.is_dir()
}

fn read(path: &Path) -> Result<Vec<u8>> {
    folders::check_file(path)?;
    #[cfg(unix)]
    let file = {
        use rustix::fs::{Mode, OFlags, open};
        File::from(open(
            path,
            OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
            Mode::empty(),
        )?)
    };
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::OpenOptionsExt;
        use windows::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        File::options()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(path)?
    };
    let meta = file.metadata()?;
    ensure!(
        regular(&meta) && meta.is_file(),
        tr!(
            "通常ファイルではありません",
            "Not a regular file",
            "不是普通文件",
            "일반 파일이 아닙니다"
        )
    );
    ensure!(
        meta.len() <= MAX_BYTES,
        tr!(
            "8 MiB を超えるため検索対象外です",
            "Skipped files over 8 MiB",
            "超过 8 MiB，已跳过",
            "8 MiB를 초과하여 검색에서 제외했습니다"
        )
    );
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == meta.len(),
        tr!(
            "読み込み中にファイルサイズが変わりました",
            "File size changed while loading",
            "加载时文件大小发生了变化",
            "불러오는 중에 파일 크기가 바뀌었습니다"
        )
    );
    folders::check_file(path)?;
    Ok(bytes)
}

/// The UI must separately check any unsaved edits in an already open tab.
pub fn verify(entry: &Entry) -> Result<nisaba::storage::FileSession> {
    ensure!(
        !reserved(&entry.path, state_root()?.as_deref()),
        tr!(
            "アプリの設定・復元記録は開けません",
            "Cannot open app settings or recovery records",
            "无法打开应用设置或恢复记录",
            "앱 설정과 복구 기록은 열 수 없습니다"
        )
    );
    let bytes = read(&entry.path)?;
    ensure!(
        <[u8; 32]>::from(Sha256::digest(&bytes)) == entry.hash,
        tr!(
            "検索後にファイルが変更されました。再検索してください",
            "File changed after the search. Search again.",
            "搜索后文件已更改。请重新搜索。",
            "검색 후 파일이 바뀌었습니다. 다시 검색하세요"
        )
    );
    let file = nisaba::storage::FileSession::open_snapshot(&entry.path, bytes, entry.codec)?;
    file.document()
        .buffer()
        .slice(entry.range.clone())
        .context(tr!(
            "検索位置を確認できません",
            "Cannot verify the match position",
            "无法确认匹配位置",
            "일치 위치를 확인할 수 없습니다"
        ))?;
    Ok(file)
}

// Bound both scans even on multi-megabyte single lines, and never put an
// actual line break into a single-row result.
pub(super) fn preview(text: &str, at: usize) -> String {
    let start = text[..at]
        .char_indices()
        .rev()
        .take(30)
        .take_while(|(_, c)| !matches!(c, '\n' | '\r'))
        .last()
        .map_or(at, |(index, _)| index);
    let mut result: String = text[start..]
        .chars()
        .take(80)
        .take_while(|c| !matches!(c, '\n' | '\r'))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if result.is_empty() {
        result.push(if at == text.len() { '∎' } else { '↵' });
    }
    result
}

fn scan_file(
    path: &Path,
    query: &Query,
    limit: usize,
    cancel: &AtomicBool,
    report: &mut Report,
) -> Result<()> {
    let bytes = read(path)?;
    check_cancel(cancel)?;
    let codec = Codec::detect(&bytes)?;
    let text = codec.decode(&bytes)?;
    check_cancel(cancel)?;
    // Probe one extra match to distinguish exactly-full from incomplete.
    let remaining = limit - report.entries.len();
    let hits = query.scan(&text, None, remaining.saturating_add(1), cancel)?;
    report.files += 1;
    if hits.is_empty() {
        return Ok(());
    }
    report.truncated = hits.len() > remaining;
    let hash: [u8; 32] = Sha256::digest(&bytes).into();
    let mut line = 1;
    let mut cursor = 0;
    let source = text.as_bytes();
    for hit in hits.into_iter().take(remaining) {
        check_cancel(cancel)?;
        // Hits are in document order. Count CRLF only after the LF.
        while cursor < hit.range.start {
            let ch = source[cursor];
            if ch == b'\n' || (ch == b'\r' && source.get(cursor + 1) != Some(&b'\n')) {
                line += 1;
            }
            cursor += 1;
        }
        report.entries.push(Entry {
            path: path.to_owned(),
            preview: preview(&text, hit.range.start),
            range: hit.range,
            line,
            hash,
            codec,
        });
    }
    Ok(())
}

pub fn run(
    root: &Path,
    pattern: &str,
    recursive: bool,
    query: &Query,
    limit: usize,
    cancel: &AtomicBool,
) -> Result<Report> {
    check_cancel(cancel)?;
    let filter = filenames(pattern)?;
    let state = state_root()?;
    let root = std::path::absolute(root)?;
    folders::check_directory(&root)?;
    let root = root.canonicalize()?;
    ensure!(
        !reserved(&root, state.as_deref()),
        tr!(
            "設定・復元用フォルダは検索できません",
            "Cannot search settings or recovery folders",
            "无法搜索设置或恢复文件夹",
            "설정 및 복구 폴더는 검색할 수 없습니다"
        )
    );
    let mut stack = vec![Folder::open(root.clone()).with_context(|| {
        trf!(
            "{} を開けません",
            "Cannot open {}",
            "无法打开 {}",
            "{} 열기 실패",
            root.display()
        )
    })?];
    let mut report = Report::default();
    while let Some(folder) = stack.last_mut() {
        check_cancel(cancel)?;
        let Some(child) = folder.children.next() else {
            stack.pop();
            continue;
        };
        let item = match child {
            Ok(item) => item,
            Err(error) => {
                report.record_error(&folder.path, error);
                continue;
            }
        };
        let path = item.path();
        if reserved(&path, state.as_deref()) {
            continue;
        }
        let meta = match item.metadata() {
            Ok(meta) => meta,
            Err(error) => {
                report.record_error(&path, error);
                continue;
            }
        };
        if !regular(&meta) {
            continue;
        }
        if meta.is_dir() {
            if recursive {
                match Folder::open(path.clone()) {
                    Ok(next) if !stack.iter().any(|ancestor| ancestor.id == next.id) => {
                        stack.push(next)
                    }
                    Ok(_) => (),
                    Err(error) => report.record_error(&path, error),
                }
            }
        } else if filter.is_match(&item.file_name().to_string_lossy()) {
            if let Err(error) = scan_file(&path, query, limit, cancel, &mut report) {
                check_cancel(cancel)?;
                report.record_error(&path, error);
            }
            if report.truncated {
                break;
            }
        }
    }
    check_cancel(cancel)?;
    report
        .entries
        .sort_unstable_by(|a, b| a.path.cmp(&b.path).then(a.range.start.cmp(&b.range.start)));
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nisaba::{codec::Charset, search::Options};

    fn query() -> Result<Query> {
        Query::new("KEY", Options::default())
    }

    #[test]
    fn glob_is_anchored_and_only_wildcards_are_special() -> Result<()> {
        let filter = filenames(" *.txt ; 章?.md;本文[1].log ")?;
        for name in ["note.TXT", "章一.md", "本文[1].log"] {
            assert!(filter.is_match(name));
        }
        for name in ["note.txt.bak", "章12.md", "本文1.log", "本文[1]Xlog"] {
            assert!(!filter.is_match(name));
        }
        assert!(filenames(" ; ")?.is_match("拡張子なし"));
        assert!(filenames("../*.txt").is_err());
        Ok(())
    }

    #[test]
    fn positions_use_decoded_bytes_and_hash_covers_bom_and_original_encoding() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("原稿.txt");
        let text = "麦KEY\r\nKEY\rKEY\nKEY\t終";
        let codec = Codec {
            charset: Charset::Utf16Be,
            bom: true,
        };
        let bytes = codec.encode(text)?;
        fs::write(&path, &bytes)?;
        let report = run(dir.path(), "", false, &query()?, 4, &AtomicBool::new(false))?;
        assert_eq!(
            (report.files, report.errors, report.truncated),
            (1, 0, false)
        );
        assert_eq!(report.entries.len(), 4);
        for (index, hit) in report.entries.iter().enumerate() {
            assert_eq!(hit.line, index + 1);
            assert_eq!(&text[hit.range.clone()], "KEY");
            assert_eq!(hit.codec, codec);
            assert_eq!(hit.hash, <[u8; 32]>::from(Sha256::digest(&bytes)));
            assert!(hit.preview.contains("KEY") && !hit.preview.contains(['\r', '\n', '\t']));
            verify(hit)?;
        }
        fs::write(path, codec.encode(&text.replace("KEY", "ABC"))?)?;
        assert!(verify(&report.entries[0]).is_err());
        Ok(())
    }

    #[test]
    fn recursion_limit_and_cancellation_are_distinct() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let child = dir.path().join("child");
        fs::create_dir(&child)?;
        fs::write(dir.path().join("one.txt"), "KEY")?;
        fs::write(child.join("two.md"), "KEY KEY")?;
        fs::write(child.join("skip.log"), "KEY")?;
        let cancel = AtomicBool::new(false);
        let query = query()?;
        let scan =
            |recursive, limit| run(dir.path(), "*.txt;*.md", recursive, &query, limit, &cancel);
        let flat = scan(false, 1)?;
        assert_eq!(flat.entries.len(), 1);
        assert!(!flat.truncated);
        let all = scan(true, 3)?;
        assert_eq!((all.entries.len(), all.files, all.errors), (3, 2, 0));
        assert!(!all.truncated);
        let partial = scan(true, 2)?;
        assert_eq!(partial.entries.len(), 2);
        assert!(partial.truncated);
        assert!(scan(true, 0)?.truncated);
        cancel.store(true, Ordering::Relaxed);
        assert!(scan(true, 3).is_err());
        Ok(())
    }

    #[test]
    fn oversized_and_undecodable_files_are_reported_alongside_good_results() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let big = dir.path().join("big.txt");
        File::create(&big)?.set_len(MAX_BYTES + 1)?;
        fs::write(dir.path().join("broken.log"), b"\xff\xfe\x00")?;
        fs::write(dir.path().join("good.md"), "KEY")?;
        let cancel = AtomicBool::new(false);
        let big_only = run(dir.path(), "*.txt", true, &query()?, 10, &cancel)?;
        assert_eq!(big_only.errors, 1);
        assert!(big_only.first_error.unwrap().contains("8 MiB"));
        let all = run(dir.path(), "", true, &query()?, 10, &cancel)?;
        assert_eq!((all.entries.len(), all.files, all.errors), (1, 1, 2));
        Ok(())
    }

    #[test]
    fn reserves_only_private_state_and_bounds_preview_on_long_lines() {
        let root = Path::new("state");
        for path in [
            "keymap.json",
            "KEYMAP.LOCK",
            ".nisaba-keymap-example",
            "display.json",
            "window.json",
            "display.lock",
            "display-backups/old",
            "recovery/session.v1",
        ] {
            assert!(reserved(&root.join(path), Some(root)));
        }
        assert!(!reserved(&root.join("source/display.json"), Some(root)));
        assert!(!reserved(Path::new("another/recovery"), Some(root)));
        let text = "木".repeat(20_000) + "KEY" + &"🐭".repeat(200);
        let excerpt = preview(&text, 60_000);
        assert!(excerpt.contains("KEY"));
        assert!(excerpt.chars().count() <= 80);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_skipped_even_if_a_result_was_replaced_with_one() -> Result<()> {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("one.txt");
        let link = dir.path().join("loop");
        fs::write(&file, "KEY")?;
        symlink(dir.path(), &link)?;
        symlink(&file, dir.path().join("alias"))?;
        let cancel = AtomicBool::new(false);
        let report = run(dir.path(), "*", true, &query()?, 10, &cancel)?;
        assert_eq!(
            (report.entries.len(), report.files, report.errors),
            (1, 1, 0)
        );
        assert!(run(&link, "*", true, &query()?, 10, &cancel).is_err());
        let moved = dir.path().join("moved");
        fs::rename(&file, &moved)?;
        symlink(moved, file)?;
        assert!(verify(&report.entries[0]).is_err());
        Ok(())
    }
}
