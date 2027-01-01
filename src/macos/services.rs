//! Keep workers off the AppKit thread. Only apply a staged edit to its original revision.
use super::*;
use crate::{
    TabTitle,
    find_scan::{Job, Matches, Row, Snapshot, Source},
    grep, key_store, keymap, macro_store,
};
use nisaba::search::{Column, edits_in_column};
use std::sync::{Arc, atomic::Ordering};

pub(super) struct Worker<T> {
    cancel: Arc<AtomicBool>,
    receiver: mpsc::Receiver<Result<T>>,
}
impl<T: Send + 'static> Worker<T> {
    pub fn spawn(run: impl FnOnce(&AtomicBool) -> Result<T> + Send + 'static) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let (sender, receiver) = mpsc::channel();
        let lang = i18n::language();
        std::thread::spawn(move || {
            let _ = sender.send(i18n::with_language(lang, || run(&flag)));
        });
        Self { cancel, receiver }
    }
    pub fn take(slot: &mut Option<Self>) -> Result<Option<T>> {
        let result = slot
            .as_ref()
            .context("No pending task")?
            .receiver
            .try_recv();
        if matches!(result, Err(mpsc::TryRecvError::Empty)) {
            return Ok(None);
        }
        *slot = None;
        Ok(Some(result.context("Task interrupted")??))
    }
}
impl<T> Drop for Worker<T> {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(super) struct Services {
    library: Option<macro_store::Store>,
    keys: Option<key_store::Store>,
    search: Option<Worker<Matches>>,
    matches: Option<Matches>,
    column: Option<Column>,
    replace_id: Option<u64>,
    playback: BTreeMap<u64, Worker<(macros::Playback, macros::Report)>>,
}

fn slot(number: usize) -> Result<Option<u8>> {
    ensure!(number <= 9, "Shortcut 1–9");
    Ok((number != 0).then_some(number as u8))
}

impl Services {
    pub(super) fn clear(&mut self, id: u64) {
        self.playback.remove(&id);
    }
    fn library(&mut self, q: &Request) -> Result<Value> {
        if q.op == "library" {
            let root = (!q.path.is_empty()).then(|| PathBuf::from(&q.path));
            self.library = Some(macro_store::Store::load(root.clone()));
            self.keys = Some(key_store::Store::load(root));
        }
        let store = self.library.as_mut().context("Macro library unavailable")?;
        match q.action.as_str() {
            "save" => {
                let steps = serde_json::from_value::<Vec<macros::Step>>(q.data.clone())
                    .map_err(|_| anyhow::anyhow!("Invalid recording"))?;
                store.save_recording(&q.name, &steps, slot(q.count)?, None)?;
            }
            "bind" | "delete" => {
                let entry = store.entries().get(q.row).context("Select a macro")?;
                ensure!(
                    macro_store::macro_id(&entry.name, &entry.steps) == q.name,
                    "Macro changed"
                );
                if q.action == "delete" {
                    store.delete(q.row)?;
                } else {
                    store.bind(q.row, slot(q.count)?)?;
                }
            }
            _ => {}
        }
        let list = store
            .entries()
            .iter()
            .map(|item| {
                json!({"id":macro_store::macro_id(&item.name,&item.steps),
            "name":item.name,"key":item.key,"steps":item.steps.len()})
            })
            .collect::<Vec<_>>();
        Ok(json!({"items":list,"warning":store.warning()}))
    }
    fn keys(&mut self, q: &Request) -> Result<Value> {
        let store = self.keys.as_mut().context("Shortcut storage unavailable")?;
        let defaults: keymap::Map = serde_json::from_value(q.data.clone())?;
        let read = || -> Result<keymap::Map> {
            match store.original() {
                Some(bytes) => keymap::load(bytes, &defaults, keymap::valid),
                None => Ok(defaults.clone()),
            }
        };
        let mut map = if q.action == "resetAll" {
            defaults.clone()
        } else {
            read()?
        };
        let mut out = json!({"warning":store.warning()});
        match q.action.as_str() {
            "load" => {}
            "assign" | "reset" => {
                let keys = if q.action == "reset" {
                    defaults.get(&q.name).context("Unknown command")?.clone()
                } else {
                    q.keys.clone()
                };
                ensure!(keys.iter().all(|s| keymap::valid(s)), "Invalid shortcut");
                map = keymap::assign(&map, &q.name, keys, q.flag)?;
            }
            "export" => key_store::export(Path::new(&q.path), &keymap::encode(&map)?)?,
            "import" | "preview" => {
                let bytes = if q.path.is_empty() {
                    q.text.as_bytes().to_vec()
                } else {
                    key_store::import(Path::new(&q.path))?
                };
                let result = keymap::preview(&bytes, &map, keymap::valid)?;
                out["skipped"] = json!(
                    result.unknown + result.missing_macros + result.unsupported + result.conflicts
                );
                map = result.map;
            }
            "resetAll" => {}
            _ => bail!("Invalid shortcut operation"),
        }
        if matches!(
            q.action.as_str(),
            "assign" | "reset" | "resetAll" | "import"
        ) {
            let overrides = map
                .iter()
                .filter(|(id, keys)| defaults.get(*id) != Some(*keys))
                .map(|(id, keys)| (id.clone(), keys.clone()))
                .collect();
            if let Some(warning) = store.save(&keymap::encode(&overrides)?)? {
                out["warning"] = warning.into();
            }
        }
        out["map"] = serde_json::to_value(map)?;
        Ok(out)
    }
}

impl Backend {
    fn locate(&self, version: nisaba::document::Revision) -> Result<u64> {
        self.files
            .iter()
            .find_map(|(id, s)| (s.file.document().revision() == version).then_some(*id))
            .context("Document changed. Search again.")
    }
    pub(super) fn service(&mut self, q: Request) -> Result<Value> {
        let work = &mut self.services;
        match q.op.as_str() {
            "library" | "macro" => work.library(&q),
            "keys" => work.keys(&q),
            "stop" => {
                if q.action == "search" {
                    work.search = None;
                } else if let Some(worker) = work.playback.get(&q.id) {
                    worker.cancel.store(true, Ordering::Relaxed);
                }
                Ok(json!({}))
            }
            "play" => {
                let file = &self.files.get(&q.id).context("Closed")?.file;
                let doc = file.document();
                ensure!(
                    doc.complete()
                        && doc.buffer().len() <= NORMAL as usize
                        && doc.revision().sequence() == q.revision,
                    "Macro requires a complete document up to 8 MiB"
                );
                let steps = if !q.name.is_empty() {
                    work.library
                        .as_ref()
                        .context("No library")?
                        .entries()
                        .iter()
                        .find(|entry| macro_store::macro_id(&entry.name, &entry.steps) == q.name)
                        .context("Macro not found")?
                        .steps
                        .clone()
                } else {
                    serde_json::from_value(q.data).context("Invalid recording")?
                };
                macros::validate(&steps)?;
                let mut playback = macros::Playback::new(
                    doc,
                    macros::Cursor {
                        anchor: q.start,
                        head: q.end,
                    },
                )
                .with_tabs(macros::Tabs::new(q.column.clamp(1, 16)));
                let repeat = if q.flag {
                    macros::Repeat::End
                } else {
                    macros::Repeat::Count(q.count.clamp(1, 10000))
                };
                let sep = delimiter(&q.mode).ok();
                work.playback.insert(
                    q.id,
                    Worker::spawn(move |stop| {
                        let report = playback.run(&steps, repeat, sep, stop);
                        Ok((playback, report))
                    }),
                );
                Ok(json!({}))
            }
            "played" => {
                let mut worker = work.playback.remove(&q.id);
                let Some((play, report)) = Worker::take(&mut worker)? else {
                    work.playback.insert(q.id, worker.unwrap());
                    return Ok(json!({"pending":true}));
                };
                let s = self.files.get_mut(&q.id).context("Closed")?;
                let cursor = play.commit(s.file.document_mut())?;
                s.cache.invalidate(0);
                s.show(0);
                let mut out = s.info(true)?;
                out["cursor"] = cursor.anchor.min(cursor.head).into();
                out["selection"] = cursor.anchor.max(cursor.head).into();
                out["message"] = format!("{} ×  {}", report.completed, report.reason).into();
                Ok(out)
            }
            "search" => {
                work.matches = None;
                work.search = None;
                work.replace_id = None;
                work.column = None;
                let source = if q.action == "folder" {
                    Source::Folder {
                        path: q.path.into(),
                        pattern: q.name,
                        recursive: q.flag,
                    }
                } else {
                    let ids = if q.action == "tabs" {
                        q.ids
                    } else {
                        vec![q.id]
                    };
                    let mut snapshots = Vec::new();
                    for (number, id) in ids.into_iter().enumerate() {
                        let file = &self.files.get(&id).context("Tab closed")?.file;
                        let title = file
                            .path()
                            .and_then(Path::file_name)
                            .map_or(TabTitle::Untitled, |n| {
                                TabTitle::File(n.to_string_lossy().into())
                            });
                        snapshots.push(Snapshot::from_file(file, number + 1, title));
                    }
                    if q.action != "tabs" {
                        work.replace_id = Some(q.id);
                    }
                    let selection = if q.action == "selection" {
                        let page = &self.files[&q.id].page;
                        ensure!(
                            q.start < q.end && q.end <= page.len(),
                            "Select text to search"
                        );
                        Some(page.start + q.start..page.start + q.end)
                    } else {
                        None
                    };
                    if q.action == "column" {
                        work.column = Some(Column {
                            delimiter: delimiter(&q.mode)?,
                            simple: q.simple,
                            column: q.column.checked_sub(1).context("Column starts at 1")?,
                        });
                    }
                    Source::Docs {
                        snapshots,
                        selection,
                        column: work.column,
                    }
                };
                let replacement = work
                    .replace_id
                    .and_then(|_| q.data.as_str().map(str::to_owned));
                let job = Job {
                    source,
                    pattern: q.text,
                    options: q.options,
                    replacement,
                };
                work.search = Some(Worker::spawn(move |stop| job.run(stop)));
                Ok(json!({}))
            }
            "results" => {
                let Some(matches) = Worker::take(&mut work.search)? else {
                    return Ok(json!({"pending":true}));
                };
                let rows = matches
                    .rows
                    .iter()
                    .map(|row| {
                        let mut out = json!({"title":row.label()});
                        if let Row::Document { hit, .. } = row {
                            out["start"] = hit.range.start.into();
                            out["end"] = hit.range.end.into();
                        }
                        out
                    })
                    .collect::<Vec<_>>();
                let out =
                    json!({"rows":rows,"detail":matches.detail(),"partial":matches.partial()});
                work.matches = Some(matches);
                Ok(out)
            }
            "result" => {
                let row = work
                    .matches
                    .as_ref()
                    .and_then(|m| m.rows.get(q.row))
                    .context("Search again")?
                    .clone();
                match row {
                    Row::Document { version, hit, .. } => Ok(
                        json!({"id":self.locate(version)?,"start":hit.range.start,"end":hit.range.end}),
                    ),
                    Row::File(entry) => {
                        let file = grep::verify(&entry)?;
                        let mut result = json!({"start":entry.range.start,"end":entry.range.end});
                        if let Some((id, s)) = self
                            .files
                            .iter()
                            .find(|(_, s)| s.file.path() == file.path())
                        {
                            ensure!(
                                !s.file.document().dirty()
                                    && s.file.original_sha256() == entry.hash
                                    && s.file.codec() == entry.codec,
                                "Open document differs from search result"
                            );
                            result["id"] = (*id).into();
                        } else {
                            result["file"] = self.add(Session::new(file))?;
                        }
                        Ok(result)
                    }
                }
            }
            "replaceMatches" => {
                let matches = work.matches.as_ref().context("Search again")?;
                ensure!(
                    work.replace_id == Some(q.id) && !(q.flag && matches.partial()),
                    "Incomplete search"
                );
                let s = self.files.get_mut(&q.id).context("Tab closed")?;
                let doc = s.file.document_mut();
                ensure!(doc.complete(), "Wait for loading");
                let mut hits = vec![];
                for (i, row) in matches.rows.iter().enumerate() {
                    if !q.flag && i != q.row {
                        continue;
                    }
                    let Row::Document { version, hit, .. } = row else {
                        bail!("Read-only search")
                    };
                    ensure!(
                        *version == doc.revision() && !hit.ambiguous && hit.replacement.is_some(),
                        "Check the selection and search again"
                    );
                    hits.push(hit.clone());
                }
                ensure!(!hits.is_empty(), "No match");
                let edits = if let Some(col) = work.column {
                    edits_in_column(&doc.text(), col, &hits)?
                } else {
                    hits.into_iter()
                        .map(|h| (h.range, h.replacement.unwrap()))
                        .collect()
                };
                let at = edits.first().context("No edit")?.0.start;
                doc.apply(doc.revision(), edits)?;
                s.cache.invalidate(at);
                s.show(at.saturating_sub(PAGE / 4));
                let mut out = s.info(true)?;
                out["cursor"] = (at - s.page.start).into();
                work.matches = None;
                Ok(out)
            }
            _ => bail!("Unknown service"),
        }
    }
}
