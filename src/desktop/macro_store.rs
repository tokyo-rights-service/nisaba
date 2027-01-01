//! Private, versioned macro library. Never include a serde or step-validation
//! error in diagnostics: either can contain a fragment of the recorded text.
use super::folders;
use anyhow::{Context, Result, anyhow, bail, ensure};
use nisaba::macros::{Step, validate};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    ffi::OsStr,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const FILE: &str = "macros.json";
const LOCK: &str = "macros.lock";
const TEMP: &str = ".nisaba-macros-";
const VERSION: u8 = 1;
const MAX_BYTES: usize = 8 * 1024 * 1024;
fn invalid() -> &'static str {
    tr!(
        "マクロの保存内容が不正です。元のファイルは変更していません",
        "Invalid macro data. The original file is unchanged.",
        "宏数据无效。原文件未更改。",
        "매크로 데이터가 잘못되었습니다. 원본 파일은 변경되지 않았습니다"
    )
}
fn changed() -> &'static str {
    tr!(
        "外部で変更されたマクロ一覧を読み込みました。対象を選び直してください",
        "Reloaded macros changed elsewhere. Select the macro again.",
        "已重新加载在外部更改的宏列表。请重新选择宏。",
        "외부에서 변경된 매크로 목록을 불러왔습니다. 매크로를 다시 선택하세요"
    )
}

// IDs are independent of the current list order, slot and display locale.
// A macro with the same name but different steps must not inherit a binding.
pub fn macro_id(name: &str, steps: &[nisaba::macros::Step]) -> String {
    let mut digest = Sha256::new();
    digest.update(name.as_bytes());
    digest.update([0]);
    digest.update(serde_json::to_vec(steps).expect("validated macro"));
    use std::fmt::Write;
    let mut id = String::from("macro.user.");
    for byte in digest.finalize() {
        write!(id, "{byte:02x}").unwrap();
    }
    id
}

pub fn reserved(name: &OsStr) -> bool {
    name.eq_ignore_ascii_case(FILE)
        || name.eq_ignore_ascii_case(LOCK)
        || name
            .as_encoded_bytes()
            .get(..TEMP.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(TEMP.as_bytes()))
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub name: String,
    pub steps: Vec<Step>,
    pub key: Option<u8>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    version: u8,
    entries: Vec<Entry>,
    checksum: [u8; 32],
}

fn check_bindings(entries: &[Entry]) -> Result<()> {
    let mut names = HashSet::new();
    let mut keys = HashSet::new();
    for entry in entries {
        let name = &entry.name;
        ensure!(
            !name.is_empty() && name.trim() == name && !name.chars().any(char::is_control),
            tr!(
                "マクロ名に空欄や改行は使えません",
                "Macro names cannot be blank or contain line breaks",
                "宏名称不能为空或包含换行符",
                "매크로 이름은 비워 두거나 줄 바꿈을 포함할 수 없습니다"
            )
        );
        ensure!(
            names.insert(name.to_lowercase()),
            tr!(
                "同じ名前のマクロがあります",
                "A macro with this name already exists",
                "已有同名宏",
                "같은 이름의 매크로가 있습니다"
            )
        );
        if let Some(key) = entry.key {
            ensure!(
                (1..=9).contains(&key),
                tr!(
                    "割り当てる番号は 1〜9 です",
                    "Choose a number from 1 to 9",
                    "请选择 1 到 9 的数字",
                    "1~9 사이의 숫자를 선택하세요"
                )
            );
            ensure!(
                keys.insert(key),
                tr!(
                    "このキーは別のマクロに割り当て済みです",
                    "This key is assigned to another macro",
                    "此键已分配给其他宏",
                    "다른 매크로에 할당된 키입니다"
                )
            );
        }
    }
    Ok(())
}

fn checksum(entries: &[Entry]) -> Result<[u8; 32]> {
    let bytes = serde_json::to_vec(entries).map_err(|_| anyhow!(invalid()))?;
    Ok(Sha256::digest(bytes).into())
}

fn decode(bytes: Option<&[u8]>) -> Result<Vec<Entry>> {
    let Some(bytes) = bytes else {
        return Ok(vec![]);
    };
    let record: Record = serde_json::from_slice(bytes).map_err(|_| anyhow!(invalid()))?;
    ensure!(
        record.version == VERSION,
        tr!(
            "未対応のマクロ保存形式です",
            "Unsupported macro file format",
            "不支持此宏文件格式",
            "지원하지 않는 매크로 파일 형식입니다"
        )
    );
    ensure!(checksum(&record.entries)? == record.checksum, invalid());
    check_bindings(&record.entries).map_err(|_| anyhow!(invalid()))?;
    for entry in &record.entries {
        validate(&entry.steps).map_err(|_| anyhow!(invalid()))?;
    }
    Ok(record.entries)
}

fn encode(entries: Vec<Entry>) -> Result<(Record, Vec<u8>)> {
    check_bindings(&entries)?;
    let record = Record {
        version: VERSION,
        checksum: checksum(&entries)?,
        entries,
    };
    let bytes = serde_json::to_vec(&record).map_err(|_| anyhow!(invalid()))?;
    ensure!(
        bytes.len() <= MAX_BYTES,
        tr!(
            "マクロの保存容量が 8 MiB を超えています",
            "Macro storage exceeds 8 MiB",
            "宏存储空间超过 8 MiB",
            "매크로 저장 용량이 8 MiB를 초과했습니다"
        )
    );
    Ok((record, bytes))
}

pub(super) fn prepare_root(root: &Path) -> Result<PathBuf> {
    let root = std::path::absolute(root)?;
    // Reject a linked ancestor before the recursive creation can leave
    // directories behind outside the chosen state directory.
    for parent in root.ancestors() {
        match fs::symlink_metadata(parent) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err.into()),
            Ok(_) => {
                folders::check_directory(parent).context(tr!(
                    "設定保存先が通常のフォルダではありません",
                    "The settings location is not a regular folder",
                    "设置保存位置不是普通文件夹",
                    "설정 저장 위치가 일반 폴더가 아닙니다"
                ))?;
                break;
            }
        }
    }
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&root).context(tr!(
        "設定保存先を作成できません",
        "Cannot create the settings folder",
        "无法创建设置文件夹",
        "설정 폴더를 만들 수 없습니다"
    ))?;
    folders::check_directory(&root).context(tr!(
        "設定保存先が通常のフォルダではありません",
        "The settings location is not a regular folder",
        "设置保存位置不是普通文件夹",
        "설정 저장 위치가 일반 폴더가 아닙니다"
    ))?;
    let root = root.canonicalize()?;
    Ok(root)
}

#[derive(Clone, Default)]
pub struct Store {
    root: Option<PathBuf>,
    original: Option<Vec<u8>>,
    entries: Vec<Entry>,
    warning: String,
}

impl Store {
    pub fn load(root: Option<PathBuf>) -> Self {
        let mut store = Self::default();
        if let Err(error) = store.open(root) {
            store.warning = error.to_string();
        }
        store
    }

    fn open(&mut self, root: Option<PathBuf>) -> Result<()> {
        let root = root.context(tr!(
            "マクロの保存先がありません",
            "No macro storage location",
            "没有宏保存位置",
            "매크로 저장 위치가 없습니다"
        ))?;
        let root = prepare_root(&root)?;
        let original = read(&root)?;
        self.root = Some(root);
        self.entries = decode(original.as_deref())?;
        self.original = original;
        Ok(())
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn warning(&self) -> &str {
        &self.warning
    }

    pub fn lock_current(&self) -> Result<File> {
        let root = self.root.as_deref().context(tr!(
            "マクロ保存先がありません",
            "No macro storage location",
            "没有宏保存位置",
            "매크로 저장 위치가 없습니다"
        ))?;
        folders::check_directory(root)?;
        let lock = open_regular(&root.join(LOCK), true)?.context(tr!(
            "マクロをロックできません",
            "Cannot lock the macro file",
            "无法锁定宏文件",
            "매크로 파일을 잠글 수 없습니다"
        ))?;
        lock.try_lock().context(tr!(
            "他のウィンドウがマクロを保存中です",
            "Another window is saving macros",
            "其他窗口正在保存宏",
            "다른 창에서 매크로를 저장하고 있습니다"
        ))?;
        ensure!(
            read(root)? == self.original,
            tr!(
                "マクロ一覧が変更されました。キーボード設定で再読込してください",
                "Macro list changed. Reload it in Keyboard settings.",
                "宏列表已更改。请在键盘设置中重新加载。",
                "매크로 목록이 바뀌었습니다. 키보드 설정에서 다시 불러오세요"
            )
        );
        Ok(lock)
    }

    #[cfg(test)]
    pub fn save(&mut self, name: &str, steps: &[Step], key: Option<u8>) -> Result<()> {
        self.save_recording(name, steps, key, None)
    }

    pub fn save_recording(
        &mut self,
        name: &str,
        steps: &[Step],
        key: Option<u8>,
        released: Option<usize>,
    ) -> Result<()> {
        ensure!(
            !name.chars().any(char::is_control),
            tr!(
                "マクロ名に制御文字は使えません",
                "Macro names cannot contain control characters",
                "宏名称不能包含控制字符",
                "매크로 이름에 제어 문자를 사용할 수 없습니다"
            )
        );
        ensure!(
            name.len() <= MAX_BYTES,
            tr!(
                "マクロ名が長すぎます",
                "Macro name is too long",
                "宏名称过长",
                "매크로 이름이 너무 깁니다"
            )
        );
        validate(steps).map_err(|_| {
            anyhow!(tr!(
                "記録した操作を確認できません",
                "Cannot verify recorded steps",
                "无法验证录制的操作",
                "기록한 단계를 확인할 수 없습니다"
            ))
        })?;
        self.update(|entries| {
            if let Some(index) = released {
                let previous = entries.get_mut(index).context(tr!(
                    "マクロの割当を確認できません",
                    "Cannot verify macro assignment",
                    "无法验证宏分配",
                    "매크로 할당을 확인할 수 없습니다"
                ))?;
                ensure!(
                    previous.key == key,
                    tr!(
                        "マクロの割当が変わりました",
                        "Macro assignment changed",
                        "宏分配已更改",
                        "매크로 할당이 변경되었습니다"
                    )
                );
                previous.key = None;
            }
            entries.push(Entry {
                name: name.trim().to_owned(),
                steps: steps.to_vec(),
                key,
            });
            Ok(())
        })
    }

    #[cfg(any(test, target_os = "macos"))]
    pub fn bind(&mut self, index: usize, key: Option<u8>) -> Result<()> {
        self.update(|entries| {
            entries
                .get_mut(index)
                .context(tr!(
                    "対象のマクロがありません",
                    "Macro not found",
                    "未找到宏",
                    "매크로를 찾을 수 없습니다"
                ))?
                .key = key;
            Ok(())
        })
    }

    pub fn delete(&mut self, index: usize) -> Result<()> {
        self.update(|entries| {
            ensure!(
                index < entries.len(),
                tr!(
                    "対象のマクロがありません",
                    "Macro not found",
                    "未找到宏",
                    "매크로를 찾을 수 없습니다"
                )
            );
            entries.remove(index);
            Ok(())
        })
    }

    // Never apply an old index to a different version, including after a
    // concurrent delete. The caller must choose again against the new list.
    fn update(&mut self, change: impl FnOnce(&mut Vec<Entry>) -> Result<()>) -> Result<()> {
        let root = self.root.as_deref().context(tr!(
            "マクロの保存先を利用できません",
            "Macro storage location unavailable",
            "宏保存位置不可用",
            "매크로 저장 위치를 사용할 수 없습니다"
        ))?;
        folders::check_directory(root)?;
        let lock = open_regular(&root.join(LOCK), true)?.context(tr!(
            "マクロをロックできません",
            "Cannot lock the macro file",
            "无法锁定宏文件",
            "매크로 파일을 잠글 수 없습니다"
        ))?;
        lock.try_lock().context(tr!(
            "他のウィンドウがマクロを保存中です",
            "Another window is saving macros",
            "其他窗口正在保存宏",
            "다른 창에서 매크로를 저장하고 있습니다"
        ))?;
        let latest = read(root)?;
        if latest != self.original {
            match decode(latest.as_deref()) {
                Ok(entries) => {
                    self.original = latest;
                    self.entries = entries;
                    self.warning.clear();
                    bail!(changed());
                }
                Err(error) => {
                    self.warning = error.to_string();
                    return Err(error);
                }
            }
        }

        let mut entries = self.entries.clone();
        change(&mut entries)?;
        let (record, bytes) = encode(entries)?;
        let mut temp = tempfile::Builder::new().prefix(TEMP).tempfile_in(root)?;
        temp.write_all(&bytes)?;
        temp.as_file().sync_all()?;
        // Recheck changes made by tools outside the advisory lock.
        ensure!(
            read(root)? == self.original,
            tr!(
                "保存中にマクロが変更されました。もう一度確認してください",
                "Macros changed while saving. Check again.",
                "保存时宏已更改。请再次确认。",
                "저장 중에 매크로가 변경되었습니다. 다시 확인하세요"
            )
        );
        let path = root.join(FILE);
        if self.original.is_some() {
            ensure!(
                !fs::symlink_metadata(&path)?.permissions().readonly(),
                tr!(
                    "マクロのファイルが読み取り専用です",
                    "Macro file is read-only",
                    "宏文件为只读",
                    "매크로 파일이 읽기 전용입니다"
                )
            );
            temp.persist(path).context(tr!(
                "マクロを更新できません",
                "Cannot update macros",
                "无法更新宏",
                "매크로를 업데이트할 수 없습니다"
            ))?;
        } else {
            temp.persist_noclobber(path).context(tr!(
                "マクロを新規保存できません",
                "Cannot save a new macro file",
                "无法保存新宏文件",
                "새 매크로 파일을 저장할 수 없습니다"
            ))?;
        }
        self.original = Some(bytes);
        self.entries = record.entries;
        self.warning.clear();
        #[cfg(unix)]
        File::open(root)?.sync_all().context(tr!(
            "マクロ更新後の同期に失敗しました",
            "Sync failed after updating macros",
            "更新宏后同步失败",
            "매크로 업데이트 후 동기화에 실패했습니다"
        ))?;
        Ok(())
    }
}

pub(super) fn open_regular(path: &Path, lock: bool) -> Result<Option<File>> {
    match fs::symlink_metadata(path) {
        Ok(_) => folders::check_file(path)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if !lock {
                return Ok(None);
            }
        }
        Err(error) => return Err(error.into()),
    }
    let mut options = File::options();
    options.read(true).write(lock).create(lock).truncate(false);
    #[cfg(unix)]
    {
        use rustix::fs::OFlags;
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0);
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file(),
        tr!(
            "通常ファイルではありません",
            "Not a regular file",
            "不是普通文件",
            "일반 파일이 아닙니다"
        )
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            metadata.nlink() == 1,
            tr!(
                "リンクは設定ファイルに使えません",
                "Links cannot be used as settings files",
                "无法使用链接作为设置文件",
                "링크를 설정 파일로 사용할 수 없습니다"
            )
        );
    }
    folders::check_file(path)?;
    Ok(Some(file))
}

fn read(root: &Path) -> Result<Option<Vec<u8>>> {
    folders::check_directory(root)?;
    let Some(file) = open_regular(&root.join(FILE), false)? else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= MAX_BYTES,
        tr!(
            "マクロの保存容量が 8 MiB を超えています",
            "Macro storage exceeds 8 MiB",
            "宏存储空间超过 8 MiB",
            "매크로 저장 용량이 8 MiB를 초과했습니다"
        )
    );
    Ok(Some(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn sample() -> Vec<Step> {
        vec![Step::SelectAll, Step::Text("麦\r\n🐭\t".to_owned())]
    }

    fn load(root: &Path) -> Store {
        // macOS may expose the system temporary directory through /var.
        Store::load(Some(root.canonicalize().unwrap()))
    }

    #[test]
    fn persistence_rebinding_and_removal_do_not_touch_other_data() -> Result<()> {
        let dir = tempdir()?;
        let root = dir.path();
        fs::write(root.join("display.json"), b"display")?;
        fs::create_dir(root.join("recovery"))?;
        fs::write(root.join("recovery/session.v1"), b"session")?;
        let mut store = load(root);
        assert!(store.entries().is_empty() && store.warning().is_empty());
        assert!(!root.join(FILE).exists());
        store.save("  目次  ", &sample(), Some(1))?;
        store.save("注記", &sample(), None)?;
        let mut reopened = load(root);
        assert_eq!(reopened.entries().len(), 2);
        assert_eq!(reopened.entries()[0].name, "目次");
        assert!(reopened.entries()[0].steps == sample());
        assert_eq!(reopened.entries()[0].key, Some(1));
        reopened.bind(0, None)?;
        reopened.bind(1, Some(1))?;
        reopened.delete(0)?;
        let mut remaining = load(root);
        assert_eq!(remaining.entries().len(), 1);
        assert_eq!(remaining.entries()[0].name, "注記");
        assert_eq!(remaining.entries()[0].key, Some(1));
        remaining.delete(0)?;
        assert!(load(root).entries().is_empty());
        assert_eq!(fs::read(root.join("display.json"))?, b"display");
        assert_eq!(fs::read(root.join("recovery/session.v1"))?, b"session");
        Ok(())
    }

    #[test]
    fn invalid_changes_and_duplicate_bindings_are_atomic() -> Result<()> {
        let dir = tempdir()?;
        let mut store = load(dir.path());
        store.save("Title", &sample(), Some(9))?;
        store.save("第二", &sample(), None)?;
        let path = dir.path().join(FILE);
        let bytes = fs::read(&path)?;
        for name in ["title", "  TITLE ", " ", "\tname", "name\n"] {
            assert!(store.save(name, &sample(), None).is_err());
        }
        for key in [0, 9, 10] {
            assert!(store.save("new", &sample(), Some(key)).is_err());
            assert!(store.bind(1, Some(key)).is_err());
        }
        assert!(store.save("empty", &[], None).is_err());
        assert!(store.bind(2, None).is_err());
        assert!(store.delete(2).is_err());
        assert!(fs::read(path)? == bytes);
        assert_eq!(store.entries().len(), 2);
        assert_eq!(store.entries()[1].key, None);
        Ok(())
    }

    #[test]
    fn competing_writer_cannot_apply_a_stale_index() -> Result<()> {
        let dir = tempdir()?;
        let mut first = load(dir.path());
        first.save("前", &sample(), None)?;
        first.save("後", &sample(), None)?;
        let mut stale = load(dir.path());
        first.delete(0)?;
        assert!(stale.delete(0).is_err());
        assert_eq!(stale.entries()[0].name, "後");
        let lock = File::options()
            .read(true)
            .write(true)
            .open(dir.path().join(LOCK))?;
        lock.try_lock()?;
        assert!(stale.bind(0, Some(2)).is_err());
        assert!(load(dir.path()).entries()[0].key.is_none());
        drop(lock);
        stale.bind(0, Some(2))?;
        assert_eq!(load(dir.path()).entries()[0].key, Some(2));
        Ok(())
    }

    #[test]
    fn malformed_or_tampered_data_is_preserved_without_echoing_content() -> Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join(FILE);
        const PRIVATE: &str = "synthetic-private-fragment";
        let mut first = load(dir.path());
        first.save("test", &sample(), None)?;
        let mut changed: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
        changed["entries"][0]["steps"][1]["Text"] = PRIVATE.into();
        for damaged in [
            serde_json::to_vec(&changed)?,
            format!(r#"{{"{PRIVATE}":true}}"#).into_bytes(),
            vec![0xff],
        ] {
            fs::write(&path, &damaged)?;
            let mut fresh = load(dir.path());
            assert!(!fresh.warning().is_empty());
            assert!(!fresh.warning().contains(PRIVATE));
            assert!(fresh.entries().is_empty());
            let error = fresh.save("other", &sample(), None).unwrap_err();
            assert!(!format!("{error:#}").contains(PRIVATE));
            assert!(first.delete(0).is_err());
            assert!(fs::read(&path)? == damaged);
        }
        Ok(())
    }

    #[test]
    fn valid_checksum_cannot_bypass_format_and_command_validation() -> Result<()> {
        let entry = Entry {
            name: "テスト".to_owned(),
            key: Some(1),
            steps: sample(),
        };
        let mut second = entry.clone();
        second.name = "別名".to_owned();
        let mut invalid = entry.clone();
        invalid.steps = vec![Step::Text(String::new())];
        for (version, entries) in [
            (VERSION + 1, vec![entry.clone()]),
            (VERSION, vec![entry, second]),
            (VERSION, vec![invalid]),
        ] {
            let bytes = serde_json::to_vec(&Record {
                version,
                checksum: checksum(&entries)?,
                entries,
            })?;
            assert!(decode(Some(&bytes)).is_err());
        }
        Ok(())
    }

    #[test]
    fn reserved_and_unavailable_paths() -> Result<()> {
        for name in ["macros.json", "MACROS.LOCK", ".nisaba-macros-aBc"] {
            assert!(reserved(OsStr::new(name)));
        }
        assert!(!reserved(OsStr::new("macros.json.txt")));
        let mut disabled = Store::load(None);
        assert!(!disabled.warning().is_empty());
        assert!(disabled.save("不可", &sample(), None).is_err());
        let dir = tempdir()?;
        let path = dir.path().join(FILE);
        File::create(&path)?.set_len((MAX_BYTES + 1) as u64)?;
        let mut oversized = load(dir.path());
        assert!(!oversized.warning().is_empty());
        assert!(oversized.save("不可", &sample(), None).is_err());
        assert_eq!(path.metadata()?.len(), (MAX_BYTES + 1) as u64);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn links_cannot_redirect_writes_and_new_files_are_private() -> Result<()> {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempdir()?;
        let root = dir.path();
        let note = root.join("draft");
        fs::write(&note, "original")?;
        let linked = root.canonicalize()?.join("link");
        symlink(root, &linked)?;
        assert!(!Store::load(Some(linked.join("state"))).warning().is_empty());
        assert!(!root.join("state").exists());
        let mut store = load(root);
        for name in [LOCK, FILE] {
            let path = root.join(name);
            symlink(&note, &path)?;
            assert!(store.save("不可", &sample(), None).is_err());
            fs::remove_file(path)?;
            assert_eq!(fs::read_to_string(&note)?, "original");
        }
        store.save("確認", &sample(), Some(3))?;
        assert_eq!(root.join(FILE).metadata()?.permissions().mode() & 0o077, 0);
        Ok(())
    }
}
