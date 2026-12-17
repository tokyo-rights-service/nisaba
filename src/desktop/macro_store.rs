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
const INVALID: &str = "マクロの保存内容が不正です。元のファイルは変更していません";
const CHANGED: &str = "外部で変更されたマクロ一覧を読み込みました。対象を選び直してください";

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
            "マクロ名に空欄や改行は使えません"
        );
        ensure!(
            names.insert(name.to_lowercase()),
            "同じ名前のマクロがあります"
        );
        if let Some(key) = entry.key {
            ensure!((1..=9).contains(&key), "割り当てる番号は 1〜9 です");
            ensure!(keys.insert(key), "このキーは別のマクロに割り当て済みです");
        }
    }
    Ok(())
}

fn checksum(entries: &[Entry]) -> Result<[u8; 32]> {
    let bytes = serde_json::to_vec(entries).map_err(|_| anyhow!(INVALID))?;
    Ok(Sha256::digest(bytes).into())
}

fn decode(bytes: Option<&[u8]>) -> Result<Vec<Entry>> {
    let Some(bytes) = bytes else {
        return Ok(vec![]);
    };
    let record: Record = serde_json::from_slice(bytes).map_err(|_| anyhow!(INVALID))?;
    ensure!(record.version == VERSION, "未対応のマクロ保存形式です");
    ensure!(checksum(&record.entries)? == record.checksum, INVALID);
    check_bindings(&record.entries).map_err(|_| anyhow!(INVALID))?;
    for entry in &record.entries {
        validate(&entry.steps).map_err(|_| anyhow!(INVALID))?;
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
    let bytes = serde_json::to_vec(&record).map_err(|_| anyhow!(INVALID))?;
    ensure!(
        bytes.len() <= MAX_BYTES,
        "マクロの保存容量が 8 MiB を超えています"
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
                folders::check_directory(parent)
                    .context("設定保存先が通常のフォルダではありません")?;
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
    builder
        .create(&root)
        .context("設定保存先を作成できません")?;
    folders::check_directory(&root).context("設定保存先が通常のフォルダではありません")?;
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
        let root = root.context("マクロの保存先がありません")?;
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
        let root = self.root.as_deref().context("マクロ保存先がありません")?;
        folders::check_directory(root)?;
        let lock = open_regular(&root.join(LOCK), true)?.context("マクロをロックできません")?;
        lock.try_lock()
            .context("他のウィンドウがマクロを保存中です")?;
        ensure!(
            read(root)? == self.original,
            "マクロ一覧が変更されました。キーボード設定で再読込してください"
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
            "マクロ名に制御文字は使えません"
        );
        ensure!(name.len() <= MAX_BYTES, "マクロ名が長すぎます");
        validate(steps).map_err(|_| anyhow!("記録した操作を確認できません"))?;
        self.update(|entries| {
            if let Some(index) = released {
                let previous = entries
                    .get_mut(index)
                    .context("マクロの割当を確認できません")?;
                ensure!(previous.key == key, "マクロの割当が変わりました");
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

    #[cfg(test)]
    pub fn bind(&mut self, index: usize, key: Option<u8>) -> Result<()> {
        self.update(|entries| {
            entries
                .get_mut(index)
                .context("対象のマクロがありません")?
                .key = key;
            Ok(())
        })
    }

    pub fn delete(&mut self, index: usize) -> Result<()> {
        self.update(|entries| {
            ensure!(index < entries.len(), "対象のマクロがありません");
            entries.remove(index);
            Ok(())
        })
    }

    // Never apply an old index to a different version, including after a
    // concurrent delete. The caller must choose again against the new list.
    fn update(&mut self, change: impl FnOnce(&mut Vec<Entry>) -> Result<()>) -> Result<()> {
        let root = self
            .root
            .as_deref()
            .context("マクロの保存先を利用できません")?;
        folders::check_directory(root)?;
        let lock = open_regular(&root.join(LOCK), true)?.context("マクロをロックできません")?;
        lock.try_lock()
            .context("他のウィンドウがマクロを保存中です")?;
        let latest = read(root)?;
        if latest != self.original {
            match decode(latest.as_deref()) {
                Ok(entries) => {
                    self.original = latest;
                    self.entries = entries;
                    self.warning.clear();
                    bail!(CHANGED);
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
            "保存中にマクロが変更されました。もう一度確認してください"
        );
        let path = root.join(FILE);
        if self.original.is_some() {
            ensure!(
                !fs::symlink_metadata(&path)?.permissions().readonly(),
                "マクロのファイルが読み取り専用です"
            );
            temp.persist(path).context("マクロを更新できません")?;
        } else {
            temp.persist_noclobber(path)
                .context("マクロを新規保存できません")?;
        }
        self.original = Some(bytes);
        self.entries = record.entries;
        self.warning.clear();
        #[cfg(unix)]
        File::open(root)?
            .sync_all()
            .context("マクロ更新後の同期に失敗しました")?;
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
    ensure!(metadata.is_file(), "通常ファイルではありません");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(metadata.nlink() == 1, "リンクは設定ファイルに使えません");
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
        "マクロの保存容量が 8 MiB を超えています"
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
