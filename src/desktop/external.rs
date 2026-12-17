//! Files opened by Finder, Explorer or a second command-line invocation.
use super::{Application, Context, Duration, Editor, PathBuf, Result, Window, folders, placement};
use crate::bridge::instance::{self, Start};

#[derive(Default)]
struct Batch {
    paths: Vec<PathBuf>,
    rejected: usize,
}

impl Batch {
    fn urls(urls: Vec<String>) -> Self {
        let mut batch = Self::default();
        for s in urls {
            let local = url::Url::parse(&s)
                .ok()
                .filter(|url| {
                    url.scheme() == "file"
                        && url.host_str().is_none()
                        && url.query().is_none()
                        && url.fragment().is_none()
                })
                .and_then(|url| url.to_file_path().ok())
                .filter(|path| {
                    path.is_absolute() && !path.as_os_str().as_encoded_bytes().contains(&0)
                });
            if let Some(path) = local {
                batch.paths.push(path);
            } else {
                batch.rejected += 1;
            }
        }
        batch
    }
}

pub struct Inbox {
    instance: Option<instance::Instance>,
    warning: Option<String>,
    receive: async_channel::Receiver<Batch>,
    send: async_channel::Sender<Batch>,
}

impl Inbox {
    pub fn new() -> Self {
        let (send, receive) = async_channel::bounded(128);
        Self {
            instance: None,
            warning: None,
            receive,
            send,
        }
    }

    // At launch AppKit supplies file URLs before didFinishLaunching.
    // Include them in both the handoff decision and initial focus policy.
    pub fn initial(&mut self, mut paths: Vec<PathBuf>) -> Vec<PathBuf> {
        let mut rejected = 0;
        while let Ok(batch) = self.receive.try_recv() {
            paths.extend(batch.paths);
            rejected += batch.rejected;
        }
        if rejected != 0 {
            self.warning = Some(trf!(
                "ローカルファイル以外の指定を {rejected} 件開けませんでした",
                "Could not open {rejected} non-local items",
                "无法打开 {rejected} 个非本地项目",
                "로컬 파일이 아닌 항목 {rejected}개를 열 수 없습니다"
            ));
        }
        paths
    }

    pub fn claim(mut self, paths: &[PathBuf]) -> Option<Self> {
        let forward = self.send.clone();
        if let Some(root) = placement::directory() {
            match instance::start(&root, paths, move |paths| {
                forward.try_send(Batch { paths, rejected: 0 }).is_ok()
            }) {
                Ok(Start::Primary(instance)) => self.instance = Some(instance),
                Ok(Start::Forwarded) => return None,
                Ok(Start::Unavailable(e)) => {
                    self.warning = Some(trf!(
                        "別の起動から受信できません（{e}）",
                        "Cannot receive requests from another instance ({e})",
                        "无法接收其他实例的请求（{e}）",
                        "다른 인스턴스의 요청을 받을 수 없습니다({e})"
                    ))
                }
                Err(e) => {
                    super::window_error(&e);
                    std::process::exit(1);
                }
            }
        }
        Some(self)
    }

    // Register before Application::run. macOS can deliver its initial URLs
    // before the main window or the restored documents exist.
    pub fn register(&self, app: &Application) {
        let send = self.send.clone();
        app.on_open_urls(move |urls| {
            if send.try_send(Batch::urls(urls)).is_err() {
                eprintln!(
                    "{}",
                    tr!(
                        "開く操作が多すぎます。分けて開いてください",
                        "Too many open requests. Open in smaller groups.",
                        "打开请求过多。请分批打开。",
                        "열기 요청이 너무 많습니다. 나누어 여세요."
                    )
                );
            }
        });
    }

    pub fn listen(self, editor: &mut Editor, win: &Window, cx: &mut Context<Editor>) {
        if let Some(warning) = self.warning {
            editor.notice = format!("{warning}　{}", editor.notice);
        }
        let main = win
            .window_handle()
            .downcast::<Editor>()
            .expect("primary editor window");
        // A task waiting for a new request can outlive the window. Stop
        // accepting launches as soon as the primary editor closes.
        let mut owner = self.instance;
        let send = self.send;
        cx.on_window_closed(move |_, id| {
            if main.window_id() == id {
                send.close();
                drop(owner.take());
            }
        })
        .detach();
        cx.spawn(async move |_, cx| {
            while let Ok(mut batch) = self.receive.recv().await {
                // Explorer can launch a process per selection. Combine queued
                // items so one successful open does not hide a sibling error.
                for _ in 0..self.receive.len() {
                    let Ok(next) = self.receive.try_recv() else {
                        break;
                    };
                    batch.paths.extend(next.paths);
                    batch.rejected += next.rejected;
                }
                // Preserve in-progress conversions, dialogs and value edits.
                // The originating process never sends text or UI commands.
                loop {
                    let ready = main.update(cx, |s, win, cx| {
                        if (!batch.paths.is_empty() || batch.rejected > 0)
                            && s.ready_to_open(cx).is_err()
                        {
                            return false;
                        }
                        if !batch.paths.is_empty() {
                            s.open_paths(std::mem::take(&mut batch.paths), cx);
                            s.input.update(cx, |i, cx| i.focus(win, cx));
                        }
                        if batch.rejected != 0 {
                            s.notice = trf!(
                                "ローカルファイル以外の指定を {} 件開けませんでした　{}",
                                "Could not open {} non-local items  {}",
                                "无法打开 {} 个非本地项目　{}",
                                "로컬 파일이 아닌 항목 {}개를 열 수 없습니다  {}",
                                batch.rejected,
                                s.notice
                            );
                        }
                        win.activate_window();
                        cx.activate(true);
                        cx.notify();
                        true
                    });
                    match ready {
                        Ok(true) => break,
                        Ok(false) => {
                            cx.background_executor()
                                .timer(Duration::from_millis(200))
                                .await
                        }
                        Err(_) => return,
                    }
                }
            }
        })
        .detach();
    }
}

// A single selection can contain files, folders and paths that no longer
// exist. Both kinds of editor window use this same ordering and error policy.
pub(super) fn open_each(paths: &[PathBuf], mut open: impl FnMut(PathBuf) -> Result<()>) -> String {
    let mut seen = std::collections::HashSet::new();
    let mut errors = vec![];
    for path in paths {
        let result = path
            .canonicalize()
            .map_err(anyhow::Error::from)
            .and_then(|p| {
                if !seen.insert(p.clone()) {
                    return Ok(());
                }
                if p.is_dir() {
                    folders::check_directory(&p)?;
                }
                open(p)
            });
        if let Err(e) = result {
            errors.push(format!("{}　{e}", path.display()));
        }
    }
    errors.join("　")
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::ensure;

    #[test]
    fn finder_accepts_only_local_file_urls_and_decodes_once() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("麦 #1 + %20 &.txt");
        let url = url::Url::from_file_path(&path).unwrap();
        let batch = Batch::urls(vec![
            url.to_string(),
            "https://example.invalid/".into(),
            "file://server/tmp/file".into(),
            "file:///tmp/a%00b".into(),
            format!("{url}#fragment"),
            format!("{url}?option"),
        ]);
        assert_eq!(batch.paths, std::slice::from_ref(&path));
        assert_eq!(batch.rejected, 5);
        let mut inbox = Inbox::new();
        assert!(inbox.send.try_send(batch).is_ok());
        assert_eq!(inbox.initial(vec![]), [path]);
        assert!(inbox.warning.is_some());
        assert!(inbox.receive.is_empty());
        Ok(())
    }

    #[test]
    fn mixed_selection_skips_duplicates_and_reports_only_failed_items() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("a #あ 100%.txt");
        let folder = dir.path().join("b & c");
        let bad = dir.path().join("unreadable");
        std::fs::write(&file, "x")?;
        std::fs::write(&bad, "y")?;
        std::fs::create_dir(&folder)?;
        std::fs::write(folder.join("nested"), "z")?;
        let mut got = vec![];
        let errors = open_each(
            &[
                file.clone(),
                dir.path().join("missing"),
                file.clone(),
                bad.clone(),
                folder.clone(),
            ],
            |path| {
                ensure!(path != bad.canonicalize()?, "read error");
                got.push(path);
                Ok(())
            },
        );
        assert_eq!(got, [file.canonicalize()?, folder.canonicalize()?]);
        assert!(
            errors.contains("missing")
                && errors.contains("unreadable")
                && errors.contains("read error")
        );
        assert!(!errors.contains("100%") && !errors.contains("b & c"));
        Ok(())
    }
}
