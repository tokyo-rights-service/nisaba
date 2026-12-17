//! Byte storage only. The caller checks the keymap schema, validates commands,
//! and excludes application-owned paths from manual imports and exports.
use super::{folders, macro_store};
use anyhow::{Context, Result, ensure};
use std::{
    ffi::OsStr,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

const FILE: &str = "keymap.json";
const LOCK: &str = "keymap.lock";
const TEMP: &str = ".nisaba-keymap-";
const LIMIT: usize = 1024 * 1024;
fn changed() -> &'static str {
    tr!(
        "他の操作でキー割当が変更されました。再読み込みしてください",
        "Shortcuts have changed elsewhere. Reload them.",
        "快捷键已在其他地方更改。请重新加载。",
        "다른 곳에서 단축키가 변경되었습니다. 다시 불러오세요."
    )
}

pub fn reserved(name: &OsStr) -> bool {
    name.eq_ignore_ascii_case(FILE)
        || name.eq_ignore_ascii_case(LOCK)
        || name
            .as_encoded_bytes()
            .get(..TEMP.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(TEMP.as_bytes()))
}

#[derive(Clone, Default)]
pub struct Store {
    root: Option<PathBuf>,
    original: Option<Vec<u8>>,
    warning: String,
}

impl Store {
    pub fn load(root: Option<PathBuf>) -> Self {
        match Self::open(root) {
            Ok(store) => store,
            Err(error) => Self {
                warning: trf!(
                    "キー割当を読み込めませんでした（{error:#}）",
                    "Could not load shortcuts ({error:#})",
                    "无法加载快捷键（{error:#}）",
                    "단축키를 불러올 수 없습니다({error:#})"
                ),
                ..Self::default()
            },
        }
    }

    fn open(root: Option<PathBuf>) -> Result<Self> {
        let root = root.context(tr!(
            "キー割当の保存先がありません",
            "No shortcut storage location",
            "未指定快捷键保存位置",
            "단축키 저장 위치가 없습니다"
        ))?;
        let root = macro_store::prepare_root(&root)?;
        Ok(Self {
            original: read(&root.join(FILE))?,
            root: Some(root),
            warning: String::new(),
        })
    }

    pub fn original(&self) -> Option<&[u8]> {
        self.original.as_deref()
    }

    pub fn warning(&self) -> &str {
        &self.warning
    }

    pub fn lock_current(&self) -> Result<fs::File> {
        let root = self.root.as_deref().context(tr!(
            "キー割当の保存先が使えません",
            "Shortcut storage is unavailable",
            "快捷键保存位置不可用",
            "단축키 저장 위치를 사용할 수 없습니다"
        ))?;
        folders::check_directory(root)?;
        let lock = macro_store::open_regular(&root.join(LOCK), true)?.context(tr!(
            "キー割当をロックできません",
            "Could not lock shortcuts",
            "无法锁定快捷键",
            "단축키를 잠글 수 없습니다"
        ))?;
        lock.try_lock().context(tr!(
            "他のウィンドウがキー割当を保存中です",
            "Another window is saving shortcuts",
            "其他窗口正在保存快捷键",
            "다른 창에서 단축키를 저장하고 있습니다"
        ))?;

        let path = root.join(FILE);
        // Keep the old baseline on conflict. A second click must never turn
        // the same stale change into permission to overwrite someone else's.
        ensure!(read(&path)? == self.original, changed());
        Ok(lock)
    }
    pub fn save(&mut self, bytes: &[u8]) -> Result<Option<String>> {
        let _lock = self.lock_current()?;
        let root = self.root.as_deref().context(tr!(
            "設定保存先がありません",
            "No settings location",
            "未指定设置保存位置",
            "설정 저장 위치가 없습니다"
        ))?;
        self.replace(root, bytes)?;
        self.original = Some(bytes.to_vec());
        // Replacement has already happened. Report durability separately.
        Ok(sync_parent(root).err().map(|e| format!("{e:#}")))
    }

    // The caller holds display.lock, has already staged display.json and
    // syncs the common parent directory once both replacements succeed.
    pub(super) fn save_pair(
        &mut self,
        root: &Path,
        bytes: &[u8],
        finish: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        ensure!(
            self.root.as_deref() == Some(root),
            tr!(
                "設定の保存先が異なります",
                "Settings locations do not match",
                "设置保存位置不一致",
                "설정 저장 위치가 다릅니다"
            )
        );
        let _lock = self.lock_current()?;
        if self.original() == Some(bytes) {
            return finish();
        }
        let mut previous = self.original().map(|old| stage(root, old)).transpose()?;
        self.replace(root, bytes)?;
        if let Err(error) = finish() {
            // Never undo a third party's write. Retain the old bytes in a
            // reserved file if the rollback itself becomes impossible.
            if let Err(recovery) = rollback(root, bytes, &mut previous) {
                let location = match previous {
                    Some(temp) => match temp.keep() {
                        Ok((_, path)) => {
                            trf!(
                                "元のキー割当を {} に退避しました",
                                "Original shortcuts backed up to {}",
                                "原快捷键已备份到 {}",
                                "기존 단축키를 {}에 백업했습니다",
                                path.display()
                            )
                        }
                        Err(_) => tr!(
                            "元のキー割当を退避できませんでした",
                            "Could not back up the original shortcuts",
                            "无法备份原快捷键",
                            "기존 단축키를 백업하지 못했습니다"
                        )
                        .to_owned(),
                    },
                    None => tr!(
                        "キー割当の状態を確認してください",
                        "Check your shortcuts",
                        "请检查快捷键状态",
                        "단축키 상태를 확인하세요"
                    )
                    .to_owned(),
                };
                return Err(error.context(trf!(
                    "キー割当の復元に失敗しました（{recovery:#}）。{location}",
                    "Could not restore shortcuts ({recovery:#}). {location}",
                    "无法恢复快捷键（{recovery:#}）。{location}",
                    "단축키 복원 실패({recovery:#}). {location}"
                )));
            }
            if let Err(sync) = sync_parent(root) {
                return Err(error.context(trf!(
                    "キー割当は元に戻しましたが、同期できませんでした（{sync:#}）",
                    "Shortcuts restored. Sync failed ({sync:#})",
                    "快捷键已恢复，但同步失败（{sync:#}）",
                    "단축키를 복원했으나 동기화에 실패했습니다({sync:#})"
                )));
            }
            return Err(error);
        }
        self.original = Some(bytes.to_vec());
        Ok(())
    }

    fn replace(&self, root: &Path, bytes: &[u8]) -> Result<()> {
        let path = root.join(FILE);
        let temp = stage(root, bytes)?;
        folders::check_directory(root)?;
        ensure!(read(&path)? == self.original, changed());
        if self.original.is_some() {
            ensure!(
                !fs::symlink_metadata(&path)?.permissions().readonly(),
                tr!(
                    "キー割当ファイルは読み取り専用です",
                    "Shortcut file is read-only",
                    "快捷键文件为只读",
                    "단축키 파일이 읽기 전용입니다"
                )
            );
            temp.persist(path).context(tr!(
                "キー割当を更新できません",
                "Could not update shortcuts",
                "无法更新快捷键",
                "단축키를 업데이트할 수 없습니다"
            ))?;
        } else {
            temp.persist_noclobber(path).context(tr!(
                "キー割当を作成できません",
                "Could not create shortcuts",
                "无法创建快捷键",
                "단축키를 만들 수 없습니다"
            ))?;
        }
        Ok(())
    }
}

fn rollback(root: &Path, written: &[u8], previous: &mut Option<NamedTempFile>) -> Result<()> {
    let path = root.join(FILE);
    folders::check_directory(root)?;
    ensure!(read(&path)?.as_deref() == Some(written), changed());
    ensure!(
        !path.symlink_metadata()?.permissions().readonly(),
        tr!(
            "キー割当ファイルは読み取り専用です",
            "Shortcut file is read-only",
            "快捷键文件为只读",
            "단축키 파일이 읽기 전용입니다"
        )
    );
    if let Some(temp) = previous.take() {
        if let Err(error) = temp.persist(&path) {
            *previous = Some(error.file);
            return Err(error.error.into());
        }
    } else {
        fs::remove_file(path)?;
    }
    Ok(())
}

fn check_size(bytes: &[u8]) -> Result<()> {
    ensure!(
        bytes.len() <= LIMIT,
        tr!(
            "キー割当ファイルが 1 MiB を超えています",
            "Shortcut file exceeds 1 MiB",
            "快捷键文件超过 1 MiB",
            "단축키 파일이 1 MiB를 초과합니다"
        )
    );
    Ok(())
}

fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    let Some(file) = macro_store::open_regular(path, false)? else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    file.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
    check_size(&bytes)?;
    Ok(Some(bytes))
}

fn stage(parent: &Path, bytes: &[u8]) -> Result<NamedTempFile> {
    check_size(bytes)?;
    let mut temp = tempfile::Builder::new().prefix(TEMP).tempfile_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    Ok(temp)
}

fn sync_parent(_parent: &Path) -> Result<()> {
    #[cfg(unix)]
    fs::File::open(_parent)?.sync_all().context(tr!(
        "キー割当の書き込み後に同期できませんでした",
        "Could not sync shortcuts after writing",
        "写入快捷键后无法同步",
        "단축키를 기록한 후 동기화하지 못했습니다"
    ))?;
    Ok(())
}

// Canonicalize only the directory. The leaf itself must never be followed.
fn external(path: &Path) -> Result<PathBuf> {
    let name = path.file_name().context(tr!(
        "キー割当ファイル名がありません",
        "Missing shortcut file name",
        "缺少快捷键文件名",
        "단축키 파일 이름이 없습니다"
    ))?;
    ensure!(
        path.as_os_str()
            .as_encoded_bytes()
            .ends_with(name.as_encoded_bytes()),
        tr!(
            "ファイル名の後にフォルダの区切りがあります",
            "File name ends with a folder separator",
            "文件名以文件夹分隔符结尾",
            "파일 이름이 폴더 구분자로 끝납니다"
        )
    );
    #[cfg(windows)]
    ensure!(
        !name.as_encoded_bytes().contains(&b':')
            && !name.as_encoded_bytes().ends_with(b" ")
            && !name.as_encoded_bytes().ends_with(b"."),
        tr!(
            "Windows で使えないファイル名です",
            "Invalid file name on Windows",
            "此文件名在 Windows 上无效",
            "Windows에서 사용할 수 없는 파일 이름입니다"
        )
    );
    let parent = std::path::absolute(
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?;
    folders::check_directory(&parent)?;
    Ok(parent.canonicalize()?.join(name))
}

pub fn import(path: &Path) -> Result<Vec<u8>> {
    read(&external(path)?)?.context(tr!(
        "キー割当ファイルが見つかりません",
        "Shortcut file not found",
        "找不到快捷键文件",
        "단축키 파일을 찾을 수 없습니다"
    ))
}

pub fn export(path: &Path, bytes: &[u8]) -> Result<()> {
    let path = external(path)?;
    let parent = path.parent().context(tr!(
        "書き出し先のフォルダがありません",
        "No export folder",
        "没有导出文件夹",
        "내보낼 폴더가 없습니다"
    ))?;
    let temp = stage(parent, bytes)?;
    folders::check_directory(parent)?;
    if let Err(error) = temp.persist_noclobber(&path) {
        ensure!(
            error.error.kind() != std::io::ErrorKind::AlreadyExists,
            tr!(
                "書き出し先に同名のファイルがあります。別の名前を指定してください",
                "File already exists. Choose a different name.",
                "同名文件已存在。请使用其他名称。",
                "같은 이름의 파일이 있습니다. 다른 이름을 사용하세요."
            )
        );
        return Err(error.error.into());
    }
    sync_parent(parent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn failed_second_replacement_restores_existing_or_absent_keys() -> Result<()> {
        let dir = tempdir()?;
        let root = dir.path().canonicalize()?;
        let path = root.join(FILE);
        let mut store = Store::load(Some(root.clone()));
        for existing in [false, true] {
            if existing {
                store.save(b"old")?;
            }
            let baseline = store.original.clone();
            let failure = store
                .save_pair(&root, b"new", || {
                    assert_eq!(fs::read(&path)?, b"new");
                    anyhow::bail!("display failed")
                })
                .unwrap_err();
            assert_eq!(failure.to_string(), "display failed");
            assert_eq!(read(&path)?, baseline);
            assert_eq!(store.original, baseline);
        }
        Ok(())
    }

    #[test]
    fn failed_rollback_keeps_external_changes_and_original_backup() -> Result<()> {
        let dir = tempdir()?;
        let root = dir.path().canonicalize()?;
        let path = root.join(FILE);
        let mut store = Store::load(Some(root.clone()));
        store.save(b"old")?;
        let error = store
            .save_pair(&root, b"new", || {
                fs::write(&path, b"external")?;
                anyhow::bail!("display failed")
            })
            .unwrap_err();
        assert!(error.to_string().contains("退避"));
        assert_eq!(fs::read(&path)?, b"external");
        assert_eq!(store.original().unwrap(), b"old");
        let mut backups = 0;
        for file in fs::read_dir(&root)? {
            let file = file?;
            if file
                .file_name()
                .as_encoded_bytes()
                .starts_with(TEMP.as_bytes())
            {
                backups += 1;
                assert_eq!(fs::read(file.path())?, b"old");
            }
        }
        assert_eq!(backups, 1);
        Ok(())
    }

    #[test]
    fn save_and_reload_only_touch_the_keymap() -> Result<()> {
        let dir = tempdir()?;
        let root = dir.path().canonicalize()?.join("state");
        let mut store = Store::load(Some(root.clone()));
        assert!(store.warning().is_empty());
        assert!(store.original().is_none());
        assert!(!root.join(FILE).exists());
        fs::write(root.join("display.json"), b"display")?;
        fs::write(root.join("macros.json"), b"macro")?;
        store.save(b"{}")?;
        let bytes = b"{\r\n  \"version\": 1\r\n}\r\n";
        store.save(bytes)?;
        assert_eq!(store.original(), Some(bytes.as_slice()));
        let reloaded = Store::load(Some(root.clone()));
        assert_eq!(reloaded.original(), store.original());
        assert_eq!(fs::read(root.join("display.json"))?, b"display");
        assert_eq!(fs::read(root.join("macros.json"))?, b"macro");
        Ok(())
    }

    #[test]
    fn lock_and_conflicts_preserve_the_old_baseline_until_reload() -> Result<()> {
        let dir = tempdir()?;
        let root = dir.path().canonicalize()?;
        let mut first = Store::load(Some(root.clone()));
        let mut stale = Store::load(Some(root.clone()));
        first.save(b"first")?;
        for _ in 0..2 {
            assert!(stale.save(b"stale").is_err());
            assert!(stale.original().is_none());
        }
        let lock = fs::File::options()
            .read(true)
            .write(true)
            .open(root.join(LOCK))?;
        lock.try_lock()?;
        assert!(first.save(b"locked").is_err());
        assert_eq!(fs::read(root.join(FILE))?, b"first");
        drop(lock);
        let mut other = Store::load(Some(root.clone()));
        other.save(b"other")?;
        assert!(first.save(b"overwrite").is_err());
        assert_eq!(first.original().unwrap(), b"first");
        assert_eq!(fs::read(root.join(FILE))?, b"other");
        fs::remove_file(root.join(FILE))?;
        assert!(other.save(b"recreate").is_err());
        assert!(!root.join(FILE).exists());
        Ok(())
    }

    #[test]
    fn transfer_is_bounded_and_cannot_overwrite() -> Result<()> {
        let dir = tempdir()?;
        let root = dir.path().canonicalize()?;
        let path = root.join("キー割当 1.json");
        assert!(export(&path.join(""), b"invalid").is_err());
        assert!(import(&path).is_err());
        assert!(import(&root).is_err());
        assert!(export(&path, &vec![0; LIMIT + 1]).is_err());
        assert!(!path.exists());
        let bytes = vec![b'a'; LIMIT];
        export(&path, &bytes)?;
        assert!(export(&path, b"other").is_err());
        assert!(import(&path)? == bytes);
        let mut store = Store::load(Some(root.clone()));
        store.save(&bytes)?;
        assert!(store.save(&vec![0; LIMIT + 1]).is_err());
        assert!(fs::read(root.join(FILE))? == bytes);
        fs::File::create(root.join(FILE))?.set_len(LIMIT as u64 + 1)?;
        assert!(import(&root.join(FILE)).is_err());
        let mut failed = Store::load(Some(root.clone()));
        assert!(!failed.warning().is_empty());
        assert!(failed.save(b"overwritten").is_err());
        assert_eq!(root.join(FILE).metadata()?.len(), LIMIT as u64 + 1);
        Ok(())
    }

    #[test]
    fn reserved_paths_and_disabled_store() {
        for name in ["keymap.json", "KEYMAP.LOCK", ".nisaba-keymap-Test"] {
            assert!(reserved(OsStr::new(name)));
        }
        assert!(!reserved(OsStr::new("keymap.json.tmp")));
        let mut store = Store::load(None);
        assert!(!store.warning().is_empty());
        assert!(store.save(b"{}").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn read_only_files_are_preserved_even_in_writable_directories() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempdir()?;
        let root = dir.path().canonicalize()?;
        let mut store = Store::load(Some(root.clone()));
        store.save(b"old")?;
        let path = root.join(FILE);
        assert_eq!(path.metadata()?.permissions().mode() & 0o077, 0);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o400))?;
        store.save_pair(&root, b"old", || Ok(()))?;
        assert!(store.save(b"new").is_err());
        assert_eq!(store.original().unwrap(), b"old");
        assert_eq!(fs::read(path)?, b"old");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn links_do_not_redirect_state_or_transfers() -> Result<()> {
        use std::os::unix::fs::symlink;
        let dir = tempdir()?;
        let root = dir.path().canonicalize()?;
        let mut store = Store::load(Some(root.clone()));
        let draft = root.join("draft");
        fs::write(&draft, b"keep")?;
        for name in [LOCK, FILE] {
            let path = root.join(name);
            symlink(&draft, &path)?;
            assert!(store.save(b"overwrite").is_err());
            assert!(import(&path).is_err());
            assert!(export(&path, b"overwrite").is_err());
            fs::remove_file(path)?;
        }
        let link = root.join("linked");
        symlink(&root, &link)?;
        assert!(export(&link.join("other"), b"no").is_err());
        assert!(!root.join("other").exists());
        assert_eq!(fs::read(draft)?, b"keep");
        Ok(())
    }
}
