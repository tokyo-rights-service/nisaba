//! Filesystem commands from a confirmed tree row. A name is a single
//! component, never a second path; no operation replaces an existing item.
use super::folders;
use anyhow::{Context, Result, ensure};
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operation {
    NewFile,
    NewFolder,
    Duplicate,
    Rename,
    Trash,
    Browse,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    identity: (u64, u64),
    modified: SystemTime,
    len: u64,
    #[cfg(unix)]
    changed: (i64, i64),
    #[cfg(windows)]
    created: SystemTime,
}

impl Stamp {
    fn read(file: &File) -> Result<Self> {
        let meta = file.metadata()?;
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Ok(Self {
            #[cfg(unix)]
            identity: (meta.dev(), meta.ino()),
            #[cfg(windows)]
            identity: windows_ops::identity(file)?,
            modified: meta.modified()?,
            len: meta.len(),
            #[cfg(unix)]
            changed: (meta.ctime(), meta.ctime_nsec()),
            #[cfg(windows)]
            created: meta.created()?,
        })
    }
}

fn open_checked(path: &Path, dir: bool, contents: bool) -> Result<File> {
    if dir {
        folders::check_directory(path)?;
        ensure!(
            path.canonicalize()?.as_os_str() == path.as_os_str(),
            tr!(
                "フォルダの場所が変わりました",
                "The folder location changed",
                "文件夹位置已更改",
                "폴더 위치가 변경되었습니다"
            )
        );
    } else {
        folders::check_file(path)?;
    }
    #[cfg(unix)]
    let file = {
        use rustix::fs::{Mode, OFlags, open};
        let mut flags = OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        if dir {
            flags |= OFlags::DIRECTORY;
        }
        #[cfg(target_os = "linux")]
        if !contents {
            flags |= OFlags::PATH;
        }
        #[cfg(not(target_os = "linux"))]
        let _ = contents;
        File::from(open(path, flags, Mode::empty())?)
    };
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        use windows::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_READ_ATTRIBUTES,
        };
        let mut options = File::options();
        options
            .read(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0);
        if !contents {
            options.access_mode(FILE_READ_ATTRIBUTES.0);
        }
        let file = options.open(path)?;
        ensure!(
            file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
            tr!(
                "リンクは操作できません",
                "Cannot perform this operation on links",
                "无法对链接执行此操作",
                "링크에는 이 작업을 수행할 수 없습니다"
            )
        );
        file
    };
    let meta = file.metadata()?;
    ensure!(
        if dir { meta.is_dir() } else { meta.is_file() },
        tr!(
            "項目の種類が変わりました",
            "The item type changed",
            "项目类型已更改",
            "항목 유형이 변경되었습니다"
        )
    );
    Ok(file)
}

fn check_name(name: &str) -> Result<()> {
    ensure!(
        !name.trim().is_empty()
            && !name.chars().any(char::is_control)
            && !matches!(name, "." | "..")
            && !name.contains(['/', '\\', '\0']),
        tr!(
            "パスを含まない名前を指定してください",
            "Enter a name without a path",
            "请输入不含路径的名称",
            "경로를 제외한 이름을 입력하세요"
        )
    );
    #[cfg(windows)]
    {
        let stem = name
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end()
            .to_ascii_uppercase();
        let device = ["COM", "LPT"].into_iter().any(|prefix| {
            stem.strip_prefix(prefix).is_some_and(|suffix| {
                suffix.chars().count() == 1 && "123456789¹²³".contains(suffix)
            })
        });
        ensure!(
            !device
                && !matches!(
                    stem.as_str(),
                    "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
                )
                && !name.ends_with([' ', '.'])
                && !name.contains([':', '*', '?', '"', '<', '>', '|'])
                && !name.chars().any(|ch| ch.is_ascii_control()),
            tr!(
                "Windows で使えない名前です",
                "Invalid name on Windows",
                "此名称在 Windows 上无效",
                "Windows에서 사용할 수 없는 이름입니다"
            )
        );
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct Target {
    path: PathBuf,
    dir: bool,
    stamp: Stamp,
}

impl Target {
    pub fn inspect(path: &Path, dir: bool) -> Result<Self> {
        let file = open_checked(path, dir, false)?;
        Ok(Self {
            path: path.to_owned(),
            dir,
            stamp: Stamp::read(&file)?,
        })
    }

    fn verify(&self, contents: bool) -> Result<File> {
        let file = open_checked(&self.path, self.dir, contents)?;
        ensure!(
            self.stamp == Stamp::read(&file)?,
            tr!(
                "対象が変更されました。選び直してください",
                "The item changed. Select it again.",
                "项目已更改。请重新选择。",
                "항목이 변경되었습니다. 다시 선택하세요."
            )
        );
        Ok(file)
    }

    pub fn destination(&self, op: Operation, name: &str) -> Result<Option<PathBuf>> {
        use Operation::*;
        self.verify(false)?;
        let parent = match op {
            Browse => return Ok(None),
            Trash => {
                ensure!(
                    self.path.parent().is_some(),
                    tr!(
                        "ドライブは移動できません",
                        "Cannot move a drive",
                        "无法移动驱动器",
                        "드라이브를 이동할 수 없습니다"
                    )
                );
                return Ok(None);
            }
            NewFile | NewFolder => {
                ensure!(
                    self.dir,
                    tr!(
                        "作成先フォルダを指定してください",
                        "Choose a destination folder",
                        "请选择目标文件夹",
                        "대상 폴더를 지정하세요"
                    )
                );
                self.path.as_path()
            }
            Duplicate | Rename => {
                ensure!(
                    op != Duplicate || !self.dir,
                    tr!(
                        "ファイルのみ複製できます",
                        "Only files can be duplicated",
                        "只能创建文件的副本",
                        "파일만 복제할 수 있습니다"
                    )
                );
                self.path.parent().context(tr!(
                    "ドライブ名は変更できません",
                    "Cannot rename a drive",
                    "无法重命名驱动器",
                    "드라이브 이름을 변경할 수 없습니다"
                ))?
            }
        };
        check_name(name)?;
        let dest = parent.join(name);
        match fs::symlink_metadata(&dest) {
            Ok(_) => anyhow::bail!(tr!(
                "同じ名前の項目があります",
                "An item with that name already exists",
                "已存在同名项目",
                "같은 이름의 항목이 있습니다"
            )),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Some(dest)),
            Err(e) => Err(e.into()),
        }
    }

    pub fn execute(&self, op: Operation, name: &str) -> Result<Option<PathBuf>> {
        use Operation::*;
        let Some(dest) = self.destination(op, name)? else {
            if op == Trash {
                trash(self)?;
            } else {
                browse(if self.dir {
                    &self.path
                } else {
                    self.path.parent().context(tr!(
                        "親フォルダがありません",
                        "No parent folder",
                        "没有上级文件夹",
                        "상위 폴더가 없습니다"
                    ))?
                })?;
            }
            return Ok(None);
        };
        match op {
            NewFile => {
                File::create_new(&dest)?;
            }
            NewFolder => fs::create_dir(&dest)?,
            Rename => rename(&self.path, &dest)?,
            Duplicate => {
                let mut source = self.verify(true)?;
                let mut copy = tempfile::NamedTempFile::new_in(dest.parent().context(tr!(
                    "親フォルダがありません",
                    "No parent folder",
                    "没有上级文件夹",
                    "상위 폴더가 없습니다"
                ))?)?;
                let written = io::copy(&mut source, copy.as_file_mut())?;
                copy.as_file().sync_all()?;
                ensure!(
                    written == self.stamp.len,
                    tr!(
                        "複製中にファイルが変更されました",
                        "The file changed while being duplicated",
                        "复制过程中文件已更改",
                        "복제 중에 파일이 변경되었습니다"
                    )
                );
                self.verify(false)?;
                copy.persist_noclobber(&dest).context(tr!(
                    "ファイルを複製できません",
                    "Could not duplicate the file",
                    "无法复制文件",
                    "파일을 복제할 수 없습니다"
                ))?;
            }
            Trash | Browse => unreachable!(),
        }
        Ok(Some(dest))
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn rename(from: &Path, to: &Path) -> Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn trash(target: &Target) -> Result<()> {
    let status = std::process::Command::new("/usr/bin/gio")
        .arg("trash")
        .arg(&target.path)
        .status()
        .context(tr!(
            "ごみ箱を利用できません",
            "Trash is unavailable",
            "回收站不可用",
            "휴지통을 사용할 수 없습니다"
        ))?;
    ensure!(
        status.success(),
        tr!(
            "ごみ箱へ移動できません",
            "Could not move the item to the trash",
            "无法将项目移至回收站",
            "항목을 휴지통으로 이동할 수 없습니다"
        )
    );
    Ok(())
}

#[cfg(target_os = "macos")]
fn trash(target: &Target) -> Result<()> {
    use objc2_foundation::{NSFileManager, NSURL};
    let url = if target.dir {
        NSURL::from_directory_path(&target.path)
    } else {
        NSURL::from_file_path(&target.path)
    }
    .context(tr!(
        "ごみ箱へ移動できない名前です",
        "This name prevents moving the item to the trash",
        "此名称无法移至回收站",
        "휴지통으로 이동할 수 없는 이름입니다"
    ))?;
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|_| {
            anyhow::anyhow!(tr!(
                "ごみ箱へ移動できません",
                "Could not move the item to the trash",
                "无法将项目移至回收站",
                "항목을 휴지통으로 이동할 수 없습니다"
            ))
        })
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn browse(path: &Path) -> Result<()> {
    let program = if cfg!(target_os = "macos") {
        "/usr/bin/open"
    } else {
        "/usr/bin/xdg-open"
    };
    ensure!(
        std::process::Command::new(program)
            .arg(path)
            .status()?
            .success(),
        tr!(
            "フォルダを表示できません",
            "Cannot show the folder",
            "无法显示文件夹",
            "폴더를 표시할 수 없습니다"
        )
    );
    Ok(())
}

#[cfg(windows)]
use windows_ops::{browse, rename, trash};

#[cfg(windows)]
mod windows_ops {
    use super::*;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::{
        Foundation::{E_ABORT, HANDLE},
        Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, GetDriveTypeW, GetFileInformationByHandle, MoveFileW,
        },
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        },
        UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL},
    };
    use windows_core::{HRESULT, HSTRING, PCWSTR, Ref, Result as WinResult, implement, w};

    pub(super) fn identity(file: &File) -> Result<(u64, u64)> {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // The borrowed handle remains open for the duration of this call.
        unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info)? };
        let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
        Ok((info.dwVolumeSerialNumber.into(), index))
    }

    pub(super) fn rename(from: &Path, to: &Path) -> Result<()> {
        // MoveFileW has no replace-existing flag. Both strings live through the call.
        unsafe { MoveFileW(&HSTRING::from(from), &HSTRING::from(to))? };
        Ok(())
    }

    pub(super) fn browse(path: &Path) -> Result<()> {
        let folder = HSTRING::from(dunce::simplified(path));
        // The verified directory is a separate shell argument, never a command line.
        let result = unsafe { ShellExecuteW(None, w!("open"), &folder, None, None, SW_SHOWNORMAL) };
        ensure!(
            result.0 as isize > 32,
            tr!(
                "フォルダを表示できません",
                "Cannot show the folder",
                "无法显示文件夹",
                "폴더를 표시할 수 없습니다"
            )
        );
        Ok(())
    }

    // Reject a Shell operation that switches from recycling to direct deletion.
    #[implement(IFileOperationProgressSink)]
    struct RecycleOnly(Target);

    type Item<'a> = Ref<'a, IShellItem>;
    impl IFileOperationProgressSink_Impl for RecycleOnly_Impl {
        fn PreDeleteItem(&self, flags: u32, _: Item<'_>) -> WinResult<()> {
            if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 || self.0.verify(false).is_err()
            {
                return Err(E_ABORT.into());
            }
            Ok(())
        }
        fn PostDeleteItem(&self, _: u32, _: Item<'_>, hr: HRESULT, _: Item<'_>) -> WinResult<()> {
            hr.ok()
        }
        fn StartOperations(&self) -> WinResult<()> {
            Ok(())
        }
        fn FinishOperations(&self, hr: HRESULT) -> WinResult<()> {
            hr.ok()
        }
        fn PreRenameItem(&self, _: u32, _: Item<'_>, _: &PCWSTR) -> WinResult<()> {
            Err(E_ABORT.into())
        }
        fn PostRenameItem(
            &self,
            _: u32,
            _: Item<'_>,
            _: &PCWSTR,
            hr: HRESULT,
            _: Item<'_>,
        ) -> WinResult<()> {
            hr.ok()
        }
        fn PreMoveItem(&self, _: u32, _: Item<'_>, _: Item<'_>, _: &PCWSTR) -> WinResult<()> {
            Err(E_ABORT.into())
        }
        fn PostMoveItem(
            &self,
            _: u32,
            _: Item<'_>,
            _: Item<'_>,
            _: &PCWSTR,
            hr: HRESULT,
            _: Item<'_>,
        ) -> WinResult<()> {
            hr.ok()
        }
        fn PreCopyItem(&self, _: u32, _: Item<'_>, _: Item<'_>, _: &PCWSTR) -> WinResult<()> {
            Err(E_ABORT.into())
        }
        fn PostCopyItem(
            &self,
            _: u32,
            _: Item<'_>,
            _: Item<'_>,
            _: &PCWSTR,
            hr: HRESULT,
            _: Item<'_>,
        ) -> WinResult<()> {
            hr.ok()
        }
        fn PreNewItem(&self, _: u32, _: Item<'_>, _: &PCWSTR) -> WinResult<()> {
            Err(E_ABORT.into())
        }
        fn PostNewItem(
            &self,
            _: u32,
            _: Item<'_>,
            _: &PCWSTR,
            _: &PCWSTR,
            _: u32,
            hr: HRESULT,
            _: Item<'_>,
        ) -> WinResult<()> {
            hr.ok()
        }
        fn UpdateProgress(&self, _: u32, _: u32) -> WinResult<()> {
            Ok(())
        }
        fn ResetTimer(&self) -> WinResult<()> {
            Ok(())
        }
        fn PauseTimer(&self) -> WinResult<()> {
            Ok(())
        }
        fn ResumeTimer(&self) -> WinResult<()> {
            Ok(())
        }
    }

    pub(super) fn trash(target: &Target) -> Result<()> {
        let path = dunce::simplified(&target.path);
        let root = path.ancestors().last().context(tr!(
            "ドライブを確認できません",
            "Could not verify the drive",
            "无法确认驱动器",
            "드라이브를 확인할 수 없습니다"
        ))?;
        let drive = HSTRING::from(root);
        let name = HSTRING::from(path);
        // The Shell can require a single-threaded apartment even on a worker.
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                // Paired with the successful initialization below, including S_FALSE.
                unsafe { CoUninitialize() };
            }
        }
        // All interfaces and the sink stay on this thread until PerformOperations
        // completes. Never retry with another deletion method on any failure.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let _apartment = Apartment;
            const FIXED_DRIVE: u32 = 3;
            ensure!(
                GetDriveTypeW(&drive) == FIXED_DRIVE,
                tr!(
                    "固定ドライブのごみ箱のみ利用できます",
                    "Only the Recycle Bin on fixed drives is supported",
                    "仅支持固定驱动器的回收站",
                    "고정 드라이브의 휴지통만 사용할 수 있습니다"
                )
            );
            let mut info = SHQUERYRBINFO {
                cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
                ..Default::default()
            };
            SHQueryRecycleBinW(&drive, &mut info)?;
            let item: IShellItem = SHCreateItemFromParsingName(&name, None)?;
            let operation: IFileOperation =
                CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
            operation.SetOperationFlags(
                FOFX_RECYCLEONDELETE
                    | FOFX_EARLYFAILURE
                    | FOF_NOERRORUI
                    | FOF_NO_CONNECTED_ELEMENTS
                    | FOF_WANTNUKEWARNING
                    | FOF_ALLOWUNDO,
            )?;
            let callback: IFileOperationProgressSink = RecycleOnly(target.clone()).into();
            operation.DeleteItem(&item, &callback)?;
            operation.PerformOperations()?;
            ensure!(
                !operation.GetAnyOperationsAborted()?.as_bool(),
                tr!(
                    "ごみ箱への移動を中止しました",
                    "Move to Recycle Bin cancelled",
                    "已取消移至回收站",
                    "휴지통으로 이동을 취소했습니다"
                )
            );
        }
        ensure!(
            matches!(fs::symlink_metadata(path), Err(e) if e.kind() == io::ErrorKind::NotFound),
            tr!(
                "ごみ箱への移動を確認できません",
                "Could not confirm the move to the Recycle Bin",
                "无法确认是否已移至回收站",
                "휴지통으로 이동했는지 확인할 수 없습니다"
            )
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Operation::*, *};

    #[test]
    fn creates_renames_and_duplicates_exact_disk_bytes() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let folder = Target::inspect(&root, true)?
            .execute(NewFolder, "新しい フォルダ")?
            .unwrap();
        let source = Target::inspect(&folder, true)?
            .execute(NewFile, "メモ")?
            .unwrap();
        assert_eq!(fs::read(&source)?, b"");
        let bytes = b"\xff\xfe\r\na\0";
        fs::write(&source, bytes)?;
        let target = Target::inspect(&source, false)?;
        let copy = target.execute(Duplicate, "コピー")?.unwrap();
        assert_eq!(fs::read(copy)?, bytes);
        let renamed = target.execute(Rename, "変更後")?.unwrap();
        assert_eq!(fs::read(&renamed)?, bytes);
        assert!(!source.exists());
        let moved = Target::inspect(&folder, true)?
            .execute(Rename, "整理")?
            .unwrap();
        assert_eq!(fs::read(moved.join("変更後"))?, bytes);
        Ok(())
    }

    #[test]
    fn races_and_conflicts_never_overwrite_an_existing_item() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let path = root.join("original");
        fs::write(&path, b"A")?;
        let target = Target::inspect(&path, false)?;
        let dest = target.destination(Rename, "claimed")?.unwrap();
        fs::write(&dest, b"B")?;
        assert!(target.execute(Rename, "claimed").is_err());
        assert!(target.execute(Duplicate, "claimed").is_err());
        assert!(rename(&path, &dest).is_err());
        assert!(
            Target::inspect(&root, true)?
                .execute(NewFile, "claimed")
                .is_err()
        );
        assert_eq!(fs::read(&path)?, b"A");
        assert_eq!(fs::read(&dest)?, b"B");
        fs::rename(&path, root.join("old"))?;
        fs::write(&path, b"C")?;
        assert!(target.execute(Rename, "stale").is_err());
        assert!(target.destination(Trash, "").is_err());
        assert_eq!(fs::read(&path)?, b"C");
        Ok(())
    }

    #[test]
    fn rejects_path_components_wrong_kinds_and_root_mutation() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let dir = Target::inspect(&root, true)?;
        for name in ["", " ", ".", "..", "a/b", "../b", r"a\b", "a\0b"] {
            assert!(dir.destination(NewFile, name).is_err());
        }
        assert!(Target::inspect(&root, false).is_err());
        assert!(dir.destination(Duplicate, "other").is_err());
        assert!(dir.destination(Browse, "")?.is_none());
        assert!(dir.destination(Trash, "")?.is_none());
        let volume = Target::inspect(root.ancestors().last().unwrap(), true)?;
        assert!(volume.destination(Trash, "").is_err());
        assert!(volume.destination(Rename, "other").is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn rejects_links_in_a_replaced_parent_and_dangling_destinations() -> Result<()> {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let before = root.join("folder");
        let moved = root.join("other");
        fs::create_dir(&before)?;
        fs::write(before.join("a"), "unchanged")?;
        symlink("missing", before.join("dangling"))?;
        let target = Target::inspect(&before.join("a"), false)?;
        assert!(target.destination(Rename, "dangling").is_err());
        fs::rename(&before, &moved)?;
        symlink(&moved, &before)?;
        assert!(target.execute(Rename, "b").is_err());
        assert!(Target::inspect(&before, true).is_err());
        assert_eq!(fs::read_to_string(moved.join("a"))?, "unchanged");
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn blocks_devices_streams_and_ambiguous_shell_names() {
        for name in [
            "NUL", "nul.txt", "COM1.out", "Lpt²", "x:y", "end.", "end ", "a*b",
        ] {
            assert!(check_name(name).is_err());
        }
    }
}
