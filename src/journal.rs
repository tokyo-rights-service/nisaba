//! Private recovery state. Each line is SHA-256 (hex), a tab, JSON and LF.
//! The digest covers the exact JSON bytes, including the original tab index.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

const CURRENT: &str = "session.v1";
const MAX_BODY: usize = 64 * 1024 * 1024 + 32; // 64 MiB of JSON plus [index, ...]
const MAX_LINE: usize = MAX_BODY + 66;

pub struct Journal {
    dir: PathBuf,
    // Keep this inode in place across writes and clear(), even on Unix.
    _lock: File,
    protection: std::sync::OnceLock<String>,
}

#[derive(Debug)]
pub struct Session {
    /// Optional window metadata survives loss of an individual tab row.
    pub layout: Option<Value>,
    pub active: usize,
    pub clean_exit: bool,
    pub tabs: Vec<Value>,
    pub damaged: usize,
}

#[derive(Serialize, Deserialize)]
struct Header {
    version: u8,
    active: usize,
    clean_exit: bool,
    count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    layout: Option<Value>,
}

impl Journal {
    pub fn open(dir: &Path) -> Result<Self> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(dir)?;
        ensure!(
            fs::symlink_metadata(dir)?.is_dir(),
            tr!(
                "復元先が専用ディレクトリではありません",
                "Recovery requires a dedicated directory",
                "恢复需要专用目录",
                "복구 전용 폴더가 필요합니다"
            )
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        }
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("session.lock"))?;
        lock.try_lock().context(tr!(
            "復元先を排他ロックできません",
            "Cannot lock the recovery directory for exclusive access",
            "无法独占锁定恢复目录",
            "복구 폴더를 독점 잠금할 수 없습니다"
        ))?;
        Ok(Self {
            dir: dir.to_owned(),
            _lock: lock,
            protection: Default::default(),
        })
    }

    pub fn load(&self) -> Result<Option<Session>> {
        let path = self.dir.join(CURRENT);
        let file = match File::open(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            result => result?,
        };
        read_session(BufReader::new(file), |row| self.preserve(row)).map(Some)
    }

    /// If a damaged row cannot be isolated, the current journal itself
    /// becomes the only backup. Continue reading other documents under the
    /// same lock but forbid replacement and deletion until the next open.
    pub fn preserve(&self, row: &[u8]) {
        if let Err(error) = self.quarantine(row) {
            let _ = self.protection.set(format!("{error:#}"));
        }
    }

    pub fn protection(&self) -> Option<&str> {
        self.protection.get().map(String::as_str)
    }

    fn writable(&self) -> Result<()> {
        ensure!(
            self.protection().is_none(),
            tr!(
                "隔離できなかった復元記録を保護しています",
                "Protecting recovery data that could not be isolated",
                "正在保护无法隔离的恢复记录",
                "격리하지 못한 복구 기록을 보호하고 있습니다"
            )
        );
        Ok(())
    }

    /// Keep only the failing record. Leave session.v1 in place until a new
    /// checkpoint succeeds. Another crash during restore must be recoverable.
    pub fn quarantine(&self, row: &[u8]) -> Result<()> {
        let id = digest(row);
        let name = format!("damaged-{}.v1", std::str::from_utf8(&id)?);
        let destination = self.dir.join(name);
        if destination.try_exists()? {
            ensure!(
                fs::read(&destination)? == row,
                tr!(
                    "隔離記録の内容が異なります",
                    "Isolated recovery data does not match",
                    "隔离的恢复记录内容不匹配",
                    "격리된 복구 기록의 내용이 다릅니다"
                )
            );
            return Ok(());
        }
        let mut next = NamedTempFile::new_in(&self.dir)?;
        next.write_all(row)?;
        next.as_file().sync_all()?;
        next.persist_noclobber(destination).context(tr!(
            "破損した復元記録を隔離できません",
            "Cannot isolate damaged recovery data",
            "无法隔离受损的恢复记录",
            "손상된 복구 기록을 격리할 수 없습니다"
        ))?;
        self.sync_dir()
    }

    pub fn write(&self, active: usize, clean_exit: bool, tabs: &[Value]) -> Result<()> {
        self.write_with_layout(active, clean_exit, tabs, None)
    }

    pub fn write_with_layout(
        &self,
        active: usize,
        clean_exit: bool,
        tabs: &[Value],
        layout: Option<Value>,
    ) -> Result<()> {
        let header = Header {
            layout,
            version: 1,
            active: active.min(tabs.len().saturating_sub(1)),
            clean_exit,
            count: tabs.len(),
        };
        self.replace(|out| {
            write_row(out, &header)?;
            for (index, tab) in tabs.iter().enumerate() {
                write_row(out, &(index, tab))?;
            }
            Ok(())
        })
    }

    fn replace(&self, write: impl FnOnce(&mut File) -> Result<()>) -> Result<()> {
        self.writable()?;
        let mut next = NamedTempFile::new_in(&self.dir)?;
        write(next.as_file_mut())?;
        next.as_file().sync_all()?;
        next.persist(self.dir.join(CURRENT)).context(tr!(
            "復元記録を更新できません",
            "Cannot update recovery data",
            "无法更新恢复记录",
            "복구 기록을 업데이트할 수 없습니다"
        ))?;
        self.sync_dir()
    }

    pub fn clear(&self) -> Result<()> {
        self.writable()?;
        match fs::remove_file(self.dir.join(CURRENT)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
            Ok(()) => self.sync_dir(),
        }
    }

    fn sync_dir(&self) -> Result<()> {
        #[cfg(unix)]
        File::open(&self.dir)?.sync_all()?;
        Ok(())
    }
}

fn digest(body: &[u8]) -> [u8; 64] {
    let hex = b"0123456789abcdef";
    let mut sum = [0; 64];
    for (pair, byte) in sum
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(Sha256::digest(body))
    {
        pair[0] = hex[usize::from(byte >> 4)];
        pair[1] = hex[usize::from(byte & 15)];
    }
    sum
}

fn write_row(out: &mut File, record: &impl Serialize) -> Result<()> {
    let body = serde_json::to_vec(record)?;
    ensure!(
        body.len() <= MAX_BODY,
        tr!(
            "復元記録のタブが64 MiBを超えました",
            "Tab recovery data exceeds 64 MiB",
            "标签页恢复记录超过 64 MiB",
            "탭 복구 기록이 64 MiB를 넘었습니다"
        )
    );
    out.write_all(&digest(&body))?;
    out.write_all(b"\t")?;
    out.write_all(&body)?;
    out.write_all(b"\n")?;
    Ok(())
}

fn verified(line: &[u8]) -> Option<&[u8]> {
    let (sum, rest) = line.strip_suffix(b"\n")?.split_at_checked(64)?;
    let body = rest.strip_prefix(b"\t")?;
    (digest(body) == sum).then_some(body)
}

fn read_session(mut input: impl BufRead, quarantine: impl Fn(&[u8])) -> Result<Session> {
    let mut header: Option<Header> = None;
    let mut tabs = Vec::new();
    let mut active = 0;
    let mut damaged = 0;
    let mut last = None;
    let mut line = Vec::new();
    loop {
        line.clear();
        let len = input
            .by_ref()
            .take(MAX_LINE as u64)
            .read_until(b'\n', &mut line)?;
        if len == 0 {
            break;
        }
        if line.last() != Some(&b'\n') {
            // A missing delimiter must not cause unbounded allocation.
            loop {
                quarantine(&line);
                if line.ends_with(b"\n") {
                    break;
                }
                line.clear();
                if input
                    .by_ref()
                    .take(MAX_LINE as u64)
                    .read_until(b'\n', &mut line)?
                    == 0
                {
                    break;
                }
            }
            damaged += 1;
            continue;
        }
        let Some(body) = verified(&line) else {
            quarantine(&line);
            damaged += 1;
            continue;
        };
        if header.is_none()
            && tabs.is_empty()
            && body.starts_with(b"{")
            && let Ok(meta) = serde_json::from_slice::<Header>(body)
        {
            ensure!(
                meta.version == 1,
                tr!(
                    "未対応の復元記録です",
                    "Unsupported recovery data",
                    "不支持此恢复记录",
                    "지원하지 않는 복구 기록입니다"
                )
            );
            header = Some(meta);
            continue;
        }
        let Ok((index, tab)) = serde_json::from_slice::<(usize, Value)>(body) else {
            quarantine(&line);
            damaged += 1;
            continue;
        };
        if last.is_some_and(|n| index <= n) || header.as_ref().is_some_and(|h| index >= h.count) {
            quarantine(&line);
            damaged += 1;
            continue;
        }
        if header.as_ref().is_some_and(|h| index < h.active) {
            active += 1;
        }
        last = Some(index);
        tabs.push(tab);
    }
    // A completely missing row has no corrupt bytes to count.
    if let Some(h) = &header {
        damaged = damaged.max(h.count.saturating_sub(tabs.len()));
    } else {
        damaged = damaged.max(1);
    }
    Ok(Session {
        active: active.min(tabs.len().saturating_sub(1)),
        layout: header.as_mut().and_then(|h| h.layout.take()),
        clean_exit: damaged == 0 && header.is_some_and(|h| h.clean_exit),
        tabs,
        damaged,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    #[test]
    fn exclusive_until_drop_and_clear_is_idempotent() -> Result<()> {
        let parent = tempdir()?;
        let dir = parent.path().join("recovery");
        let journal = Journal::open(&dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(dir.metadata()?.permissions().mode() & 0o777, 0o700);
        }
        assert!(journal.load()?.is_none());
        let tabs = [json!({"text":"甲\n\t\r\n🙂"}), json!({"text":"乙"})];
        journal.write(1, true, &tabs)?;
        let saved = journal.load()?.unwrap();
        assert_eq!(saved.tabs, tabs);
        assert_eq!(saved.active, 1);
        assert!(saved.clean_exit);
        assert_eq!(saved.damaged, 0);
        journal.clear()?;
        journal.clear()?;
        assert!(journal.load()?.is_none());
        assert!(Journal::open(&dir).is_err());
        drop(journal);
        Journal::open(&dir)?;
        Ok(())
    }

    #[test]
    fn higher_level_readers_can_quarantine_valid_json() -> Result<()> {
        let dir = tempdir()?;
        let journal = Journal::open(dir.path())?;
        journal.write(0, false, &[json!({"unknown": "version"})])?;
        assert_eq!(journal.load()?.unwrap().damaged, 0);
        journal.quarantine(b"unknown")?;
        journal.quarantine(b"unknown")?;
        assert!(journal.load()?.is_some());
        assert_eq!(fs::read_dir(dir.path())?.count(), 3);
        Ok(())
    }

    #[test]
    fn partial_write_failure_preserves_previous_generation() -> Result<()> {
        let dir = tempdir()?;
        let journal = Journal::open(dir.path())?;
        journal.write(0, false, &[json!("old")])?;
        let result = journal.replace(|out| {
            out.write_all(b"partial")?;
            Err(io::Error::from(io::ErrorKind::StorageFull).into())
        });
        assert!(result.is_err());
        let saved = journal.load()?.unwrap();
        assert_eq!(saved.tabs, [json!("old")]);
        assert!(!saved.clean_exit);
        assert_eq!(fs::read_dir(dir.path())?.count(), 2);
        Ok(())
    }

    #[test]
    fn damaged_row_is_quarantined_and_active_tab_follows_survivors() -> Result<()> {
        let dir = tempdir()?;
        let journal = Journal::open(dir.path())?;
        let path = dir.path().join(CURRENT);
        journal.write(2, true, &[json!("a"), json!("broken"), json!("c")])?;
        let corrupt = fs::read_to_string(&path)?.replace("broken", "edited");
        fs::write(&path, &corrupt)?;
        let saved = journal.load()?.unwrap();
        assert_eq!(saved.tabs, [json!("a"), json!("c")]);
        assert_eq!(saved.active, 1);
        assert!(!saved.clean_exit);
        assert_eq!(saved.damaged, 1);
        drop(journal);
        let journal = Journal::open(dir.path())?;
        assert_eq!(journal.load()?.unwrap().tabs, saved.tabs);
        journal.write(0, false, &saved.tabs)?;
        journal.clear()?;
        let backup = fs::read_dir(dir.path())?
            .filter_map(Result::ok)
            .find(|entry| entry.file_name().to_string_lossy().starts_with("damaged-"))
            .unwrap();
        assert_eq!(
            fs::read_to_string(backup.path())?,
            corrupt.split_inclusive('\n').nth(2).unwrap()
        );
        Ok(())
    }

    #[test]
    fn failed_isolation_protects_journal_and_recovers_other_documents() -> Result<()> {
        let dir = tempdir()?;
        let journal = Journal::open(dir.path())?;
        journal.write(1, true, &[json!("bad"), json!("残す原稿")])?;
        let path = dir.path().join(CURRENT);
        let corrupt = fs::read_to_string(&path)?.replace("\"bad\"", "\"edited\"");
        fs::write(&path, &corrupt)?;
        let row = corrupt.split_inclusive('\n').nth(1).unwrap();
        let id = digest(row.as_bytes());
        let conflict = dir
            .path()
            .join(format!("damaged-{}.v1", std::str::from_utf8(&id)?));
        fs::write(&conflict, "別の記録")?;
        let saved = journal.load()?.unwrap();
        assert_eq!(saved.tabs, [json!("残す原稿")]);
        assert_eq!(saved.damaged, 1);
        assert!(journal.protection().is_some());
        assert!(journal.write(0, false, &saved.tabs).is_err());
        assert!(journal.clear().is_err());
        assert_eq!(fs::read_to_string(&path)?, corrupt);
        assert_eq!(fs::read_to_string(&conflict)?, "別の記録");
        drop(journal);
        fs::remove_file(conflict)?;
        let journal = Journal::open(dir.path())?;
        assert_eq!(journal.load()?.unwrap().tabs, saved.tabs);
        journal.write(0, false, &saved.tabs)?;
        Ok(())
    }

    #[test]
    fn missing_header_or_last_row_still_recovers_other_tabs() -> Result<()> {
        let dir = tempdir()?;
        let journal = Journal::open(dir.path())?;
        let path = dir.path().join(CURRENT);
        journal.write(1, true, &[json!(1), json!(2)])?;
        let original = fs::read_to_string(&path)?;
        let lines: Vec<_> = original.split_inclusive('\n').collect();
        for (fragment, expected) in [
            (lines[1..].concat(), vec![json!(1), json!(2)]),
            (lines[..2].concat(), vec![json!(1)]),
            (String::new(), vec![]),
        ] {
            fs::write(&path, fragment)?;
            let saved = journal.load()?.unwrap();
            assert_eq!(saved.tabs, expected);
            assert_eq!(saved.active, 0);
            assert!(!saved.clean_exit);
            assert_eq!(saved.damaged, 1);
        }
        Ok(())
    }
}
