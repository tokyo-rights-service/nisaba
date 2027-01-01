//! One shared tree per window. Only read performs filesystem I/O.
//! Collapsed directories retain expansion choices but not pending requests.
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    ffi::OsString,
    fs, io,
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Clone, Debug)]
pub struct Row {
    pub path: PathBuf,
    pub depth: usize,
    pub dir: bool,
    pub root: bool,
    pub expanded: bool,
    pub favorite: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Entry {
    path: PathBuf,
    dir: bool,
}

enum Listing {
    Loading(u64),
    Ready(Vec<Entry>),
    Failed(String),
}

#[derive(Default)]
pub struct Tree {
    roots: Vec<PathBuf>,
    favorites: BTreeSet<PathBuf>,
    expanded: BTreeSet<PathBuf>,
    listings: HashMap<PathBuf, Listing>,
}

// OsString round-trips native paths, including non-UTF-8 Unix names.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Saved {
    roots: Vec<(OsString, bool)>,
    expanded: Vec<OsString>,
}

impl Tree {
    pub fn first_root(&self) -> Option<&Path> {
        self.roots.first().map(PathBuf::as_path)
    }
}

fn valid(path: &Path) -> bool {
    path.is_absolute()
        && !path.as_os_str().as_encoded_bytes().contains(&0)
        && !path
            .components()
            .any(|part| matches!(part, Component::CurDir | Component::ParentDir))
}

fn link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT includes directory junctions.
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.is_symlink()
    }
}

pub(super) fn check_directory(path: &Path) -> io::Result<()> {
    if !valid(path) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            tr!(
                "フォルダの場所が不正です",
                "Invalid folder location",
                "文件夹位置无效",
                "잘못된 폴더 위치입니다"
            ),
        ));
    }
    // A restored root or a previously listed ancestor may since have been
    // replaced with a link. Inspect components from the root down.
    for part in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let meta = fs::symlink_metadata(part)?;
        if link(&meta) || !meta.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                tr!(
                    "通常のフォルダではありません",
                    "Not a regular folder",
                    "不是普通文件夹",
                    "일반 폴더가 아닙니다"
                ),
            ));
        }
    }
    Ok(())
}

// A tree row, a retry and a closed-tab path are snapshots. Recheck them
// before opening rather than following a newly created link.
pub fn check_file(path: &Path) -> io::Result<()> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    check_directory(parent)?;
    let meta = fs::symlink_metadata(path)?;
    if link(&meta) || !meta.is_file() || path.canonicalize()?.as_os_str() != path.as_os_str() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            tr!(
                "ファイルの場所が変わりました",
                "The file location changed",
                "文件位置已更改",
                "파일 위치가 변경되었습니다"
            ),
        ));
    }
    Ok(())
}

pub fn read(path: &Path) -> io::Result<Vec<Entry>> {
    check_directory(path)?;
    let mut entries = Vec::new();
    for item in fs::read_dir(path)? {
        let item = item?;
        #[cfg(windows)]
        let kind = {
            let meta = item.metadata()?;
            if link(&meta) {
                continue;
            }
            meta.file_type()
        };
        #[cfg(not(windows))]
        let kind = item.file_type()?;
        if kind.is_dir() || kind.is_file() {
            entries.push(Entry {
                path: item.path(),
                dir: kind.is_dir(),
            });
        }
    }
    check_directory(path)?;
    entries.sort_unstable_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.path.cmp(&b.path)));
    Ok(entries)
}

impl Tree {
    pub fn add(&mut self, path: PathBuf) {
        if !valid(&path) {
            return;
        }
        if !self.roots.contains(&path) {
            self.roots.push(path.clone());
        }
        self.expanded.insert(path);
    }

    pub fn remove(&mut self, path: &Path) {
        let Some(index) = self.roots.iter().position(|root| root == path) else {
            return;
        };
        self.roots.remove(index);
        self.favorites.remove(path);
        let reachable = |p: &Path| self.roots.iter().any(|root| p.starts_with(root));
        self.expanded.retain(|p| reachable(p));
        self.listings.retain(|p, _| reachable(p));
    }

    pub fn favorite(&mut self, path: &Path) {
        if !valid(path) {
            return;
        }
        if !self.roots.iter().any(|root| root == path) {
            self.add(path.to_owned());
        }
        if !self.favorites.remove(path) {
            self.favorites.insert(path.to_owned());
        }
    }

    fn contains(&self, path: &Path) -> bool {
        self.roots.iter().any(|root| path.starts_with(root))
    }

    pub fn toggle(&mut self, path: &Path) {
        if !valid(path) || !self.contains(path) {
            return;
        }
        if self.expanded.remove(path) {
            self.listings.retain(|p, _| {
                !p.starts_with(path)
                    || self
                        .roots
                        .iter()
                        .any(|root| root != path && root.starts_with(path) && p.starts_with(root))
            });
        } else {
            self.expanded.insert(path.to_owned());
        }
    }

    pub fn reveal(&mut self, path: &Path) {
        if !valid(path) {
            return;
        }
        let Some(parent) = path.parent() else { return };
        if !self.contains(parent) {
            self.add(parent.to_owned());
        }
        let mut child = path;
        for dir in parent.ancestors() {
            self.expanded.insert(dir.to_owned());
            // A newly created file may not be in the last directory listing.
            if let Some(listing) = self.listings.get(dir) {
                let retry = match listing {
                    Listing::Failed(_) => true,
                    Listing::Ready(entries) => !entries.iter().any(|e| e.path == child),
                    Listing::Loading(_) => false,
                };
                if retry {
                    self.listings.remove(dir);
                }
            }
            if self.roots.iter().any(|root| root == dir) {
                break;
            }
            child = dir;
        }
    }

    pub fn refresh(&mut self) {
        self.listings.clear();
    }

    pub fn relocate(&mut self, old: &Path, new: &Path) {
        if !valid(old) || !valid(new) || old.parent() != new.parent() {
            return;
        }
        let moved = |path: PathBuf| match path.strip_prefix(old) {
            Ok(suffix) if suffix.as_os_str().is_empty() => new.to_owned(),
            Ok(suffix) => new.join(suffix),
            Err(_) => path,
        };
        let mut seen = HashSet::new();
        self.roots = std::mem::take(&mut self.roots)
            .into_iter()
            .map(moved)
            .filter(|p| seen.insert(p.clone()))
            .collect();
        self.favorites = std::mem::take(&mut self.favorites)
            .into_iter()
            .map(moved)
            .collect();
        self.expanded = std::mem::take(&mut self.expanded)
            .into_iter()
            .map(moved)
            .collect();
        self.refresh();
    }

    pub fn forget(&mut self, path: &Path) {
        if !valid(path) {
            return;
        }
        self.roots.retain(|p| !p.starts_with(path));
        self.favorites.retain(|p| !p.starts_with(path));
        self.expanded.retain(|p| !p.starts_with(path));
        self.refresh();
    }

    // Materialize only visible rows. A child promoted to a root is displayed
    // once; removing that root exposes it in its parent again.
    fn walk(&self, mut visit: impl FnMut(&Path, usize, bool)) {
        let roots: HashSet<&Path> = self.roots.iter().map(PathBuf::as_path).collect();
        let mut stack = Vec::new();
        for favorite in [false, true] {
            for root in self.roots.iter().rev() {
                if self.favorites.contains(root) == favorite {
                    stack.push((root.as_path(), 0, true));
                }
            }
        }
        while let Some((path, depth, dir)) = stack.pop() {
            visit(path, depth, dir);
            if dir
                && self.expanded.contains(path)
                && let Some(Listing::Ready(entries)) = self.listings.get(path)
            {
                for entry in entries.iter().rev() {
                    if !roots.contains(entry.path.as_path()) {
                        stack.push((&entry.path, depth + 1, entry.dir));
                    }
                }
            }
        }
    }

    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        self.walk(|path, depth, dir| {
            rows.push(Row {
                path: path.to_owned(),
                depth,
                dir,
                root: depth == 0,
                favorite: depth == 0 && self.favorites.contains(path),
                expanded: dir && self.expanded.contains(path),
                error: match self.listings.get(path) {
                    Some(Listing::Failed(message)) => Some(message.clone()),
                    _ => None,
                },
            });
        });
        rows
    }

    pub fn requests(&mut self) -> Vec<(u64, PathBuf)> {
        // A task from a replaced tree may finish after session restore.
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let mut pending = Vec::new();
        self.walk(|path, _, dir| {
            if dir && self.expanded.contains(path) && !self.listings.contains_key(path) {
                pending.push((NEXT.fetch_add(1, Ordering::Relaxed), path.to_owned()));
            }
        });
        for (id, path) in &pending {
            self.listings.insert(path.clone(), Listing::Loading(*id));
        }
        pending
    }

    pub fn finish(&mut self, id: u64, path: PathBuf, entries: io::Result<Vec<Entry>>) -> bool {
        if !matches!(self.listings.get(&path), Some(Listing::Loading(current)) if *current == id) {
            return false;
        }
        let listing = match entries {
            Ok(mut entries) => {
                entries.retain(|e| e.path.parent() == Some(path.as_path()));
                Listing::Ready(entries)
            }
            Err(error) => Listing::Failed(error.to_string()),
        };
        self.listings.insert(path, listing);
        true
    }

    pub fn saved(&self) -> Saved {
        Saved {
            roots: self
                .roots
                .iter()
                .map(|path| (path.as_os_str().to_owned(), self.favorites.contains(path)))
                .collect(),
            expanded: self
                .expanded
                .iter()
                .map(|p| p.as_os_str().to_owned())
                .collect(),
        }
    }

    pub fn restore(saved: Saved) -> Self {
        let mut tree = Self::default();
        for (path, favorite) in saved.roots {
            let path = PathBuf::from(path);
            if valid(&path) {
                if favorite {
                    tree.favorites.insert(path.clone());
                }
                tree.add(path);
            }
        }
        tree.expanded = saved
            .expanded
            .into_iter()
            .map(PathBuf::from)
            .filter(|p| valid(p) && tree.contains(p))
            .collect();
        tree
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_or_forgetting_a_subtree_invalidates_its_pending_reads() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let old = root.join("old");
        let new = root.join("new");
        let mut tree = Tree::default();
        tree.add(root.clone());
        tree.favorite(&old.join("sub"));
        tree.reveal(&old.join("sub/nested/file"));
        let requests = tree.requests();
        tree.relocate(&old, &new);
        for (id, path) in requests {
            assert!(!tree.finish(id, path, Ok(vec![])));
        }
        assert!(tree.favorites.contains(&new.join("sub")));
        assert!(tree.expanded.contains(&new.join("sub/nested")));
        tree.forget(&new);
        assert_eq!(tree.roots, [root]);
        assert!(tree.favorites.is_empty());
        assert_eq!(tree.expanded.len(), 1);
        Ok(())
    }

    #[test]
    #[cfg(unix)]
    fn stale_file_and_directory_aliases_are_rejected() -> io::Result<()> {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let dir = root.join("folder");
        fs::create_dir(&dir)?;
        fs::write(dir.join("old"), "data")?;
        check_file(&dir.join("old"))?;
        symlink("old", dir.join("alias"))?;
        assert!(check_file(&dir.join("alias")).is_err());
        fs::rename(&dir, root.join("new"))?;
        symlink("new", &dir)?;
        assert!(check_file(&dir.join("old")).is_err());
        Ok(())
    }

    fn load(tree: &mut Tree) {
        for _ in 0..8 {
            let tasks = tree.requests();
            if tasks.is_empty() {
                return;
            }
            assert!(tree.requests().is_empty());
            for (id, path) in tasks {
                let result = read(&path);
                assert!(tree.finish(id, path, result));
            }
        }
        panic!("tree did not settle");
    }

    #[test]
    fn reveals_only_requested_ancestors_and_orders_folders_first() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let child = root.join("章");
        let branch = child.join("節");
        let file = branch.join("本文.md");
        fs::create_dir_all(&branch)?;
        fs::write(&file, "")?;
        fs::write(root.join("b"), "")?;
        fs::write(root.join("a"), "")?;
        let mut tree = Tree::default();
        tree.add(root.clone());
        tree.add(root.clone());
        load(&mut tree);
        let rows = tree.rows();
        assert_eq!(rows.len(), 4);
        assert!(rows[0].root && rows[0].expanded);
        assert!(rows[1].dir && !rows[1].expanded);
        assert_eq!(rows[2].path, root.join("a"));
        assert_eq!(rows[3].path, root.join("b"));
        tree.reveal(&file);
        load(&mut tree);
        assert_eq!(tree.rows()[3].path, file);
        assert_eq!(tree.rows()[3].depth, 3);
        tree.toggle(&child);
        assert_eq!(tree.rows().len(), 4);
        tree.toggle(&child);
        load(&mut tree);
        assert_eq!(tree.rows()[3].path, file);
        tree.remove(&child);
        tree.remove(&root);
        assert!(tree.rows().is_empty());
        assert!(file.is_file());
        tree.reveal(&file);
        load(&mut tree);
        assert_eq!(tree.rows()[0].path, branch);
        Ok(())
    }

    #[test]
    fn favorites_round_trip_without_duplicate_subtrees() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let child = root.join("favorite");
        fs::create_dir(&child)?;
        let mut tree = Tree::default();
        tree.add(root.clone());
        tree.favorite(&child);
        tree.toggle(&child);
        let data = serde_json::to_vec(&tree.saved())?;
        let mut restored = Tree::restore(serde_json::from_slice(&data)?);
        load(&mut restored);
        let rows = restored.rows();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].path, child);
        assert!(rows[0].favorite && !rows[0].expanded);
        restored.favorite(&child);
        assert_eq!(restored.rows()[0].path, root);
        restored.remove(&child);
        assert_eq!(restored.rows()[1].depth, 1);
        assert!(child.is_dir());
        Ok(())
    }

    #[test]
    fn stale_reads_and_failed_directories_do_not_loop() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?.join("missing");
        let mut tree = Tree::default();
        tree.add(root.clone());
        let (old, _) = tree.requests().pop().unwrap();
        tree.refresh();
        let (current, _) = tree.requests().pop().unwrap();
        assert!(!tree.finish(old, root.clone(), Ok(vec![])));
        assert!(tree.finish(current, root.clone(), read(&root)));
        assert!(tree.rows()[0].error.is_some());
        assert!(tree.requests().is_empty());
        tree.refresh();
        let (pending, _) = tree.requests().pop().unwrap();
        tree.toggle(&root);
        tree.toggle(&root);
        assert!(!tree.finish(pending, root.clone(), Ok(vec![])));
        let (pending, _) = tree.requests().pop().unwrap();
        tree.remove(&root);
        assert!(!tree.finish(pending, root, Ok(vec![])));
        Ok(())
    }

    #[test]
    fn invalid_roots_and_unreachable_expansions_are_discarded() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let valid = root.join("folder").into_os_string();
        // On Windows, PathBuf::push resolves ".." on a verbatim path
        // returned by canonicalize. Supply the literal journal bytes instead.
        let mut invalid = valid.clone();
        invalid.push(std::path::MAIN_SEPARATOR_STR);
        invalid.push("..");
        assert!(!super::valid(Path::new(&invalid)));
        let mut tree = Tree::restore(Saved {
            roots: vec![
                (valid.clone(), false),
                (valid.clone(), true),
                (invalid.clone(), false),
                ("relative".into(), false),
            ],
            expanded: vec![invalid, root.into_os_string(), valid],
        });
        assert_eq!(tree.saved().expanded.len(), 1);
        assert_eq!(tree.requests().len(), 1);
        assert_eq!(tree.rows().len(), 1);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn native_names_survive_and_links_are_never_descended() -> anyhow::Result<()> {
        use std::os::unix::{ffi::OsStringExt, fs::symlink};
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        // APFS rejects non-UTF-8 directory entries. Test the raw name
        // round trip independently of what the host volume can create.
        let native = root.join(OsString::from_vec(vec![0xff]));
        let child = if cfg!(target_os = "macos") {
            root.join("資料")
        } else {
            native.clone()
        };
        fs::create_dir(&child)?;
        symlink(&root, root.join("loop"))?;
        assert_eq!(read(&root)?.len(), 1);
        assert!(read(&root.join("loop")).is_err());
        assert!(read(&root.join("loop").join(child.file_name().unwrap())).is_err());
        let mut tree = Tree::default();
        tree.add(native.clone());
        let json = serde_json::to_vec(&tree.saved())?;
        let restored = Tree::restore(serde_json::from_slice(&json)?);
        assert_eq!(restored.rows()[0].path, native);
        Ok(())
    }
}
