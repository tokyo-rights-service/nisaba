//! Single writer for an editor profile. Reuse only the authenticated framing
//! and protected endpoint file. The seere protocol cannot send open batches.
use super::*;

pub const DIRECTORY: &str = "open-v1";
const APP: App = App::Nisaba;
const MAX_BATCH: usize = 1024 * 1024;

impl Control for Vec<std::ffi::OsString> {
    const LABEL: &'static [u8] = b"open-v1/paths";
    const LIMIT: usize = MAX_BATCH;
    fn valid_shape(text: &str) -> bool {
        text.starts_with('[') && text.ends_with(']')
    }
}

impl Control for bool {
    const LABEL: &'static [u8] = b"open-v1/accepted";
    const LIMIT: usize = 5;
    fn valid_shape(text: &str) -> bool {
        matches!(text, "true" | "false")
    }
}

pub struct Instance {
    _guard: File,
    endpoint: Endpoint,
    dir: PathBuf,
    stop: Arc<AtomicBool>,
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if lookup(&self.dir, APP).is_ok_and(|current| current == self.endpoint) {
            let _ = fs::remove_file(endpoint_path(&self.dir, APP));
        }
    }
}

pub enum Start {
    Primary(Instance),
    Forwarded,
    // Failure to initialize local IPC must not block standalone editing.
    Unavailable(anyhow::Error),
}

pub fn start(
    base: &Path,
    paths: &[PathBuf],
    accept: impl Fn(Vec<PathBuf>) -> bool + Send + 'static,
) -> Result<Start> {
    let dir = match prepare(&base.join(DIRECTORY)) {
        Ok(dir) => dir,
        Err(e) => return Ok(Start::Unavailable(e)),
    };
    let guard = match lock(&dir, APP, "lock") {
        Ok(Some(guard)) => guard,
        Ok(None) => {
            forward(&dir, paths).context(tr!(
                "起動中の nisaba に渡せません。開いている画面を確認してください",
                "Could not pass files to the running instance of nisaba. Check the open window.",
                "无法将文件传递给运行中的 nisaba。请检查已打开的窗口。",
                "실행 중인 nisaba로 파일을 보낼 수 없습니다. 열린 창을 확인하세요."
            ))?;
            return Ok(Start::Forwarded);
        }
        Err(e) => return Ok(Start::Unavailable(e)),
    };
    Ok(match listen(dir, guard, accept) {
        Ok(instance) => Start::Primary(instance),
        Err(e) => Start::Unavailable(e),
    })
}

fn listen(
    dir: PathBuf,
    guard: File,
    accept: impl Fn(Vec<PathBuf>) -> bool + Send + 'static,
) -> Result<Instance> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let secret = random()?;
    let endpoint = Endpoint {
        port: listener.local_addr()?.port(),
        key: secret,
    };
    let stop = Arc::new(AtomicBool::new(false));
    publish(&dir, APP, &endpoint)?;
    let instance = Instance {
        _guard: guard,
        endpoint,
        dir,
        stop: stop.clone(),
    };
    thread::Builder::new()
        .name("nisaba-open".into())
        .spawn(move || {
            while !stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, addr)) if addr.ip().is_loopback() => {
                        let _ = receive(stream, &secret, &accept);
                    }
                    _ => thread::sleep(Duration::from_millis(50)),
                }
            }
        })?;
    Ok(instance)
}

fn receive(
    stream: TcpStream,
    secret: &Token,
    accept: &impl Fn(Vec<PathBuf>) -> bool,
) -> Result<()> {
    let mut session = Session::begin(stream, secret, true)?;
    session.read(b"open-v1/hello", 0)?;
    session.write(b"open-v1/ready", &[], 0)?;
    let names: Vec<std::ffi::OsString> = session.get()?;
    let paths: Vec<_> = names.into_iter().map(PathBuf::from).collect();
    let valid = paths
        .iter()
        .all(|p| p.is_absolute() && !p.as_os_str().as_encoded_bytes().contains(&0));
    session.put(&(valid && accept(paths)))
}

fn connect(dir: &Path) -> Result<Session> {
    let endpoint = lookup(dir, APP)?;
    let stream = TcpStream::connect_timeout(&endpoint.address(), Duration::from_millis(250))?;
    let mut session = Session::begin(stream, &endpoint.key, false)?;
    session.write(b"open-v1/hello", &[], 0)?;
    session.read(b"open-v1/ready", 0)?;
    Ok(session)
}

fn forward(dir: &Path, paths: &[PathBuf]) -> Result<()> {
    // Resolve relative paths in the calling process. A nonexistent file
    // must not prevent other selections from reaching the editor.
    let paths = paths
        .iter()
        .map(|p| std::path::absolute(p).map(PathBuf::into_os_string))
        .collect::<std::io::Result<Vec<_>>>()?;
    let bytes = serde_json::to_vec(&paths)?;
    ensure!(
        bytes.len() <= MAX_BATCH,
        tr!(
            "選択が多すぎます。分けて開いてください",
            "Too many items selected. Open in smaller groups.",
            "选择的项目过多。请分批打开。",
            "선택한 항목이 너무 많습니다. 나누어 여세요."
        )
    );
    let started = Instant::now();
    let mut session = loop {
        // A simultaneous start may see the lock before the new descriptor,
        // or a stale descriptor after a crash. Retry only before sending.
        match connect(dir) {
            Ok(session) => break session,
            Err(e) if started.elapsed() >= SHORT => return Err(e),
            Err(_) => thread::sleep(Duration::from_millis(50)),
        }
    };
    session.write(Vec::<std::ffi::OsString>::LABEL, &bytes, MAX_BATCH)?;
    ensure!(
        session.get::<bool>()?,
        tr!(
            "開く操作を受け付けられませんでした",
            "Could not accept the open request",
            "无法接受打开请求",
            "열기 요청을 수락하지 못했습니다"
        )
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_owner_per_profile_and_lossless_batch_handoff() -> Result<()> {
        let root = tempfile::tempdir()?;
        let (send, recv) = mpsc::channel();
        let Start::Primary(owner) = start(root.path(), &[], move |paths| send.send(paths).is_ok())?
        else {
            bail!("missing primary")
        };
        let mut paths = vec![
            PathBuf::from("日本語 # & 100%.txt"),
            root.path().join("未作成.md"),
        ];
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            paths.push(root.path().join(std::ffi::OsString::from_vec(vec![0xff])));
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStringExt;
            paths.push(root.path().join(std::ffi::OsString::from_wide(&[0xd800])));
        }
        assert!(matches!(
            start(root.path(), &paths, |_| false)?,
            Start::Forwarded
        ));
        assert_eq!(
            recv.recv_timeout(SHORT)?,
            vec![
                std::path::absolute(&paths[0])?,
                paths[1].clone(),
                paths[2].clone()
            ]
        );
        assert!(matches!(
            start(root.path(), &[], |_| false)?,
            Start::Forwarded
        ));
        assert!(recv.recv_timeout(SHORT)?.is_empty());
        let other = tempfile::tempdir()?;
        assert!(matches!(
            start(other.path(), &[], |_| false)?,
            Start::Primary(_)
        ));
        drop(owner);
        assert!(matches!(
            start(root.path(), &[], |_| false)?,
            Start::Primary(_)
        ));
        Ok(())
    }

    #[test]
    fn refused_handoff_does_not_start_a_second_writer() -> Result<()> {
        let root = tempfile::tempdir()?;
        let (sender, received) = mpsc::channel();
        let Start::Primary(owner) = start(root.path(), &[], move |paths| {
            sender.send(paths).unwrap();
            false
        })?
        else {
            bail!("missing primary")
        };
        assert!(start(root.path(), &[], |_| true).is_err());
        assert!(received.recv_timeout(SHORT)?.is_empty());
        let mut session = connect(&owner.dir)?;
        session.put(&vec![std::ffi::OsString::from("relative.txt")])?;
        assert!(!session.get::<bool>()?);
        assert!(received.try_recv().is_err());
        Ok(())
    }
}
