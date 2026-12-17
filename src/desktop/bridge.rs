//! Shared, local-only nisaba/seere v1 transport. A private rendezvous file
//! contains an ephemeral key and port only. No request is written to disk.
pub mod instance;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::VecDeque,
    env,
    fs::{self, File},
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const PROTOCOL: &str = "NISABA-SEERE-LOCAL/1/2b548728";
const COPY_LIMIT: usize = 8 * 1024 * 1024;
const CONTROL_LIMIT: usize = 128 * 1024;
const SHORT: Duration = Duration::from_secs(3);
const RESPONSE: Duration = Duration::from_secs(120);
type Token = [u8; 32];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum App {
    Nisaba,
    Seere,
}

impl App {
    fn peer(self) -> Self {
        match self {
            Self::Nisaba => Self::Seere,
            Self::Seere => Self::Nisaba,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Nisaba => "nisaba",
            Self::Seere => "seere",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub path: PathBuf,
    pub sha256: String,
    pub encoding: String,
    pub bom: bool,
    pub delimiter: char,
    pub header: Option<usize>,
    pub line: Option<u64>,
    pub column: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Request {
    Open(Source),
    Saved {
        path: PathBuf,
        sha256: String,
    },
    Copy {
        #[serde(skip)]
        text: String,
        delimiter: char,
        header: bool,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Reply {
    Opened { existing: bool, positioned: bool },
    Attention(String),
    Failed(String),
    Legacy,
    Ignored,
}

impl Request {
    fn validate(&self, from: App) -> Result<()> {
        let source = |path: &Path, hash: &str| -> Result<()> {
            ensure!(
                path.is_absolute() && path.to_str().is_some_and(|s| !s.contains('\0')),
                tr!(
                    "連携には絶対パスが必要です",
                    "Integration requires an absolute path",
                    "集成需要绝对路径",
                    "연동하려면 절대 경로가 필요합니다"
                )
            );
            ensure!(
                hash.len() == 64
                    && hash
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
                tr!(
                    "原本の識別情報が不正です",
                    "Invalid original file identifier",
                    "原文件标识无效",
                    "원본 파일 식별 정보가 잘못되었습니다"
                )
            );
            Ok(())
        };
        match self {
            Self::Open(s) => {
                source(&s.path, &s.sha256)?;
                ensure!(
                    matches!(
                        s.encoding.as_str(),
                        "UTF-8" | "UTF-16LE" | "UTF-16BE" | "CP932" | "EUC-JP"
                    ) && !(s.bom && matches!(s.encoding.as_str(), "CP932" | "EUC-JP"))
                        && matches!(s.delimiter, ',' | '\t'),
                    tr!(
                        "連携できない読込設定です",
                        "Unsupported import settings for integration",
                        "集成不支持这些加载设置",
                        "연동에서 지원하지 않는 읽기 설정입니다"
                    )
                );
                ensure!(
                    s.header != Some(0) && s.line != Some(0) && s.column != Some(0),
                    tr!(
                        "連携位置は1から指定してください",
                        "Row and column numbers start at 1",
                        "行号和列号从 1 开始",
                        "행과 열 번호는 1부터 시작합니다"
                    )
                );
            }
            Self::Saved { path, sha256 } => {
                ensure!(
                    from == App::Nisaba,
                    tr!(
                        "保存通知の送信元が不正です",
                        "Invalid save notification sender",
                        "保存通知的发送方无效",
                        "저장 알림 발신자가 올바르지 않습니다"
                    )
                );
                source(path, sha256)?;
            }
            Self::Copy {
                text, delimiter, ..
            } => {
                ensure!(
                    matches!(delimiter, ',' | '\t'),
                    tr!(
                        "連携できない区切り文字です",
                        "Unsupported delimiter for integration",
                        "集成不支持此分隔符",
                        "연동에서 지원하지 않는 구분 기호입니다"
                    )
                );
                ensure!(
                    text.len() <= COPY_LIMIT,
                    tr!(
                        "一時コピーは 8 MiB までです",
                        "Temporary copies are limited to 8 MiB",
                        "临时副本上限为 8 MiB",
                        "임시 사본은 8 MiB까지 허용됩니다"
                    )
                );
            }
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Capabilities {
    protocol: String,
    app: App,
    open: bool,
    saved: bool,
    copy_limit: usize,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    id: Token,
    from: App,
    request: Request,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Response {
    id: Token,
    result: Reply,
}

// Only these protocol schemas and the two single-instance messages can be
// decoded. The type determines the authenticated label and allocation bound.
trait Control: Serialize + DeserializeOwned {
    const LABEL: &'static [u8];
    const LIMIT: usize = CONTROL_LIMIT;
    fn valid_shape(text: &str) -> bool {
        // Serde also accepts positional arrays in place of named fields,
        // including inside enum variants. The only array in a v1 object
        // is its top-level 32-byte ID. Ignore brackets inside JSON strings.
        if !text.starts_with('{') || !text.ends_with('}') {
            return false;
        }
        let mut quoted = false;
        let mut bytes = text.bytes();
        let mut array = false;
        while let Some(byte) = bytes.next() {
            match byte {
                b'\\' if quoted => {
                    bytes.next();
                }
                b'"' => quoted = !quoted,
                b'[' if !quoted && array => return false,
                b'[' if !quoted => array = true,
                _ => {}
            }
        }
        !quoted
    }
}
impl Control for Capabilities {
    const LABEL: &'static [u8] = b"capabilities";
}
impl Control for Envelope {
    const LABEL: &'static [u8] = b"request";
}
impl Control for Response {
    const LABEL: &'static [u8] = b"reply";
}

pub struct Incoming {
    pub request: Request,
    response: mpsc::Sender<Reply>,
}
impl Incoming {
    pub fn reply(self, result: Reply) {
        let _ = self.response.send(result);
    }
}

fn random() -> Result<Token> {
    // The OS must initialize every byte before a key, nonce or request ID
    // can be returned. No fallback value is available on entropy failure.
    let mut storage = [std::mem::MaybeUninit::uninit(); 32];
    let bytes = getrandom::fill_uninit(&mut storage).map_err(|_| {
        anyhow::anyhow!(tr!(
            "連携用の乱数を作成できません",
            "Could not generate a random number for integration",
            "无法生成集成所需的随机数",
            "연동에 필요한 난수를 생성할 수 없습니다"
        ))
    })?;
    Ok(Token::try_from(&*bytes)?)
}

#[cfg(unix)]
fn user() -> u32 {
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    // No parameters or preconditions.
    unsafe { geteuid() }
}

fn directory() -> Result<PathBuf> {
    let base = env::var_os("NISABA_SEERE_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            #[cfg(windows)]
            {
                env::var_os("LOCALAPPDATA").map(PathBuf::from)
            }
            #[cfg(target_os = "macos")]
            {
                Some(PathBuf::from(env::var_os("HOME")?).join("Library/Application Support"))
            }
            #[cfg(all(unix, not(target_os = "macos")))]
            {
                Some(PathBuf::from(env::var_os("HOME")?).join(".local/state"))
            }
        })
        .context(tr!(
            "連携用のユーザーフォルダがありません",
            "No user folder for integration",
            "没有用于集成的用户文件夹",
            "연동에 필요한 사용자 폴더가 없습니다"
        ))?;
    ensure!(
        base.is_absolute(),
        tr!(
            "連携には絶対パスのフォルダが必要です",
            "Integration requires an absolute folder path",
            "集成需要文件夹的绝对路径",
            "연동하려면 폴더의 절대 경로가 필요합니다"
        )
    );
    prepare(&base.join("nisaba-seere-v1"))
}

fn normal(path: &Path, dir: bool) -> Result<fs::Metadata> {
    let meta = path.symlink_metadata()?;
    ensure!(
        if dir { meta.is_dir() } else { meta.is_file() },
        tr!(
            "連携先の種類が不正です",
            "Invalid integration target type",
            "集成目标类型无效",
            "연동 대상 유형이 잘못되었습니다"
        )
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            meta.file_attributes() & 0x400 == 0,
            tr!(
                "リンクは連携に使えません",
                "Links cannot be used for integration",
                "集成不能使用链接",
                "링크는 연동에 사용할 수 없습니다"
            )
        );
    }
    Ok(meta)
}

fn prepare(path: &Path) -> Result<PathBuf> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(path)?;
    let _meta = normal(path, true)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            _meta.uid() == user() && _meta.mode() & 0o077 == 0,
            tr!(
                "連携用フォルダを本人だけが利用できるようにしてください",
                "Restrict access to the integration folder to your account",
                "请将集成文件夹的访问权限限制为仅当前用户",
                "연동 폴더에 본인만 접근할 수 있도록 설정하세요"
            )
        );
    }
    Ok(path.canonicalize()?)
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Endpoint {
    port: u16,
    key: Token,
}
impl Endpoint {
    fn address(&self) -> SocketAddr {
        SocketAddr::from((Ipv4Addr::LOCALHOST, self.port))
    }
}
fn endpoint_path(dir: &Path, app: App) -> PathBuf {
    dir.join(format!("{}.json", app.name()))
}

fn lock(dir: &Path, app: App, suffix: &str) -> Result<Option<File>> {
    let path = dir.join(format!("{}.{suffix}", app.name()));
    // create_new also fails on a dangling link, without creating its target.
    let file = match File::create_new(&path) {
        Ok(new) => new,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            normal(&path, false)?;
            File::options().read(true).write(true).open(&path)?
        }
        Err(e) => return Err(e.into()),
    };
    normal(&path, false)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(e)) => Err(e.into()),
    }
}

fn publish(dir: &Path, app: App, endpoint: &Endpoint) -> Result<()> {
    let path = endpoint_path(dir, app);
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    let bytes = serde_json::to_vec(endpoint)?;
    #[cfg(windows)]
    let bytes = protect(&bytes, true)?;
    temp.write_all(&bytes)?;
    if path.try_exists()? {
        // After a crash a valid stale descriptor can be replaced under the
        // application lock. Never overwrite an unrelated file in its place.
        lookup(dir, app).context(tr!(
            "既存の連携情報を安全に更新できません",
            "Cannot safely update the existing integration data",
            "无法安全更新现有集成信息",
            "기존 연동 정보를 안전하게 업데이트할 수 없습니다"
        ))?;
        temp.persist(path)?;
    } else {
        temp.persist_noclobber(path)?;
    }
    Ok(())
}
fn lookup(dir: &Path, app: App) -> Result<Endpoint> {
    let path = endpoint_path(dir, app);
    normal(&path, false)?;
    let mut bytes = Vec::new();
    File::open(path)?.take(4096).read_to_end(&mut bytes)?;
    #[cfg(windows)]
    let bytes = protect(&bytes, false)?;
    serde_json::from_slice(&bytes).map_err(|_| {
        anyhow::anyhow!(tr!(
            "連携先の認証情報を読めません",
            "Cannot read the other app’s credentials",
            "无法读取另一应用的身份验证信息",
            "상대 앱의 인증 정보를 읽을 수 없습니다"
        ))
    })
}

#[cfg(windows)]
fn protect(input: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    use std::{
        ffi::c_void,
        ptr::{null, null_mut},
    };
    #[repr(C)]
    struct Blob {
        size: u32,
        data: *mut u8,
    }
    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CryptProtectData(
            data: *const Blob,
            description: *const u16,
            entropy: *const Blob,
            reserved: *mut c_void,
            prompt: *mut c_void,
            flags: u32,
            output: *mut Blob,
        ) -> i32;
        fn CryptUnprotectData(
            data: *const Blob,
            description: *mut *mut u16,
            entropy: *const Blob,
            reserved: *mut c_void,
            prompt: *mut c_void,
            flags: u32,
            output: *mut Blob,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(ptr: *mut c_void) -> *mut c_void;
    }
    let data = Blob {
        size: u32::try_from(input.len())?,
        data: input.as_ptr().cast_mut(),
    };
    let mut out = Blob {
        size: 0,
        data: null_mut(),
    };
    // DPAPI with user scope and CRYPTPROTECT_UI_FORBIDDEN. Input is borrowed
    // for the call only. DPAPI allocates the result with LocalAlloc.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(&data, null(), null(), null_mut(), null_mut(), 1, &mut out)
        } else {
            CryptUnprotectData(
                &data,
                null_mut(),
                null(),
                null_mut(),
                null_mut(),
                1,
                &mut out,
            )
        };
        ensure!(
            ok != 0 && !out.data.is_null(),
            tr!(
                "現在のユーザーで連携先を確認できません",
                "Cannot verify the other app for this user",
                "当前用户无法验证另一应用",
                "현재 사용자로 상대 앱을 확인할 수 없습니다"
            )
        );
        let bytes = std::slice::from_raw_parts(out.data, out.size as usize).to_vec();
        LocalFree(out.data.cast());
        Ok(bytes)
    }
}

// Both peers contribute a fresh nonce. Each frame uses a separate HMAC key
// so a frame cannot be reflected, reordered or replayed on a new connection.
struct Session {
    stream: TcpStream,
    context: Token,
}
impl Session {
    fn begin(mut stream: TcpStream, secret: &Token, server: bool) -> Result<Self> {
        // Winsock inherits the listener's nonblocking mode on accept.
        // All frames on the worker use blocking I/O with bounded timeouts.
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(SHORT))?;
        stream.set_write_timeout(Some(SHORT))?;
        stream.set_nodelay(true)?;
        let local = random()?;
        stream.write_all(&local)?;
        let mut remote = [0; 32];
        stream.read_exact(&mut remote)?;
        let mut nonces = [0; 64];
        let (first, second) = if server {
            (local, remote)
        } else {
            (remote, local)
        };
        nonces[..32].copy_from_slice(&first);
        nonces[32..].copy_from_slice(&second);
        Ok(Self {
            stream,
            context: crate::bridge_hmac(secret, &nonces),
        })
    }

    fn tag(&self, label: &[u8], bytes: &[u8]) -> Token {
        crate::bridge_hmac(&crate::bridge_hmac(&self.context, label), bytes)
    }
    fn write(&mut self, label: &[u8], bytes: &[u8], limit: usize) -> Result<()> {
        ensure!(
            bytes.len() <= limit,
            tr!(
                "連携データが大きすぎます",
                "Integration data is too large",
                "集成数据过大",
                "연동 데이터가 너무 큽니다"
            )
        );
        let tag = self.tag(label, bytes);
        self.stream.write_all(&(bytes.len() as u32).to_be_bytes())?;
        self.stream.write_all(&tag)?;
        self.stream.write_all(bytes)?;
        Ok(())
    }
    fn read(&mut self, label: &[u8], limit: usize) -> Result<Vec<u8>> {
        let mut length = [0; 4];
        self.stream.read_exact(&mut length)?;
        let size = u32::from_be_bytes(length) as usize;
        ensure!(
            size <= limit,
            tr!(
                "連携データが大きすぎます",
                "Integration data is too large",
                "集成数据过大",
                "연동 데이터가 너무 큽니다"
            )
        );
        let mut tag = [0; 32];
        self.stream.read_exact(&mut tag)?;
        let mut bytes = vec![0; size];
        self.stream.read_exact(&mut bytes)?;
        let expected = self.tag(label, &bytes);
        let mut difference = 0u8;
        for (a, b) in expected.into_iter().zip(tag) {
            difference |= std::hint::black_box(a ^ b);
        }
        ensure!(
            difference == 0,
            tr!(
                "連携先を認証できません",
                "Could not authenticate the other app",
                "无法验证另一应用的身份",
                "상대 앱을 인증할 수 없습니다"
            )
        );
        Ok(bytes)
    }
    fn put<T: Control>(&mut self, value: &T) -> Result<()> {
        let bytes = serde_json::to_vec(value).map_err(|_| {
            anyhow::anyhow!(tr!(
                "連携要求を変換できません",
                "Could not encode the integration request",
                "无法编码集成请求",
                "연동 요청을 변환할 수 없습니다"
            ))
        })?;
        self.write(T::LABEL, &bytes, T::LIMIT)
    }
    fn get<T: Control>(&mut self) -> Result<T> {
        // read caps the length before allocation and verifies the HMAC.
        let bytes = self.read(T::LABEL, T::LIMIT)?;
        let invalid = || {
            anyhow::anyhow!(tr!(
                "連携データの形式が不正です",
                "Invalid integration data format",
                "集成数据格式无效",
                "연동 데이터 형식이 잘못되었습니다"
            ))
        };
        let text = std::str::from_utf8(&bytes).map_err(|_| invalid())?;
        if !T::valid_shape(text.trim_ascii()) {
            return Err(invalid());
        }
        let mut decoder = serde_json::Deserializer::from_str(text);
        let value = T::deserialize(&mut decoder).map_err(|_| invalid())?;
        decoder.end().map_err(|_| invalid())?;
        Ok(value)
    }
}

pub struct Server {
    queue: mpsc::Receiver<Incoming>,
    stop: Arc<AtomicBool>,
    dir: PathBuf,
    app: App,
    endpoint: Endpoint,
    _lock: File,
}
impl Server {
    pub fn start(app: App) -> Result<Self> {
        Self::start_in(app, &directory()?)
    }
    fn start_in(app: App, dir: &Path) -> Result<Self> {
        let guard = lock(dir, app, "lock")?.context(tr!(
            "別のウィンドウがアプリ連携を受け付けています",
            "Another window is handling integration requests",
            "其他窗口正在处理集成请求",
            "다른 창에서 앱 연동 요청을 처리하고 있습니다"
        ))?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let endpoint = Endpoint {
            port: listener.local_addr()?.port(),
            key: random()?,
        };
        let (tx, queue) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let worker = Worker {
            app,
            tx,
            stop: stop.clone(),
            secret: endpoint.key,
            results: VecDeque::new(),
        };
        publish(dir, app, &endpoint)?;
        let server = Self {
            queue,
            stop,
            dir: dir.to_owned(),
            app,
            endpoint,
            _lock: guard,
        };
        thread::Builder::new()
            .name("local-bridge".into())
            .spawn(move || worker.run(listener))?;
        Ok(server)
    }

    pub fn poll(&self) -> Option<Incoming> {
        self.queue.try_recv().ok()
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if lookup(&self.dir, self.app).is_ok_and(|active| active == self.endpoint) {
            let _ = fs::remove_file(endpoint_path(&self.dir, self.app));
        }
    }
}

struct Worker {
    app: App,
    tx: mpsc::SyncSender<Incoming>,
    stop: Arc<AtomicBool>,
    secret: Token,
    results: VecDeque<Response>,
}
impl Worker {
    fn run(mut self, listener: TcpListener) {
        while !self.stop.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((stream, address)) if address.ip().is_loopback() => {
                    let _ = self.handle(stream);
                }
                _ => thread::sleep(Duration::from_millis(25)),
            }
        }
    }
    fn handle(&mut self, stream: TcpStream) -> Result<()> {
        let mut session = Session::begin(stream, &self.secret, true)?;
        session.read(b"hello", 0)?;
        session.put(&Capabilities {
            protocol: PROTOCOL.to_owned(),
            app: self.app,
            open: true,
            saved: self.app == App::Seere,
            copy_limit: COPY_LIMIT,
        })?;
        let Envelope {
            id,
            from,
            mut request,
        } = session.get()?;
        ensure!(
            from == self.app.peer(),
            tr!(
                "連携元が異なります",
                "Unexpected source app",
                "集成请求的来源不符",
                "연동 요청을 보낸 앱이 일치하지 않습니다"
            )
        );
        if let Request::Copy { text, .. } = &mut request {
            *text = String::from_utf8(session.read(b"copy", COPY_LIMIT)?).map_err(|_| {
                anyhow::anyhow!(tr!(
                    "一時コピーは UTF-8 が必要です",
                    "Temporary copies must be UTF-8",
                    "临时副本必须使用 UTF-8",
                    "임시 사본은 UTF-8이어야 합니다"
                ))
            })?;
        }
        request.validate(from)?;
        if let Some(previous) = self.results.iter().find(|r| r.id == id) {
            return session.put(previous);
        }
        let (response, rx) = mpsc::channel();
        let result = if self.tx.try_send(Incoming { request, response }).is_ok() {
            let start = Instant::now();
            loop {
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(reply) => break reply,
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        break Reply::Failed(
                            tr!(
                                "相手が連携を終了しました",
                                "The other app ended the connection",
                                "另一应用已断开连接",
                                "상대 앱이 연결을 종료했습니다"
                            )
                            .into(),
                        );
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
                if self.stop.load(Ordering::Acquire) || start.elapsed() >= RESPONSE {
                    break Reply::Attention(
                        tr!(
                            "連携先で処理結果を確認してください",
                            "Check the result in the other app",
                            "请在另一应用中查看结果",
                            "상대 앱에서 처리 결과를 확인하세요"
                        )
                        .into(),
                    );
                }
            }
        } else {
            Reply::Failed(
                tr!(
                    "連携先が処理中です",
                    "The other app is busy",
                    "另一应用正忙",
                    "상대 앱이 처리 중입니다"
                )
                .into(),
            )
        };
        // Cache only acknowledgements. Even if the sending connection died
        // after processing, the same ID can retrieve the result exactly once.
        if self.results.len() >= 256 {
            self.results.pop_front();
        }
        self.results.push_back(Response { id, result });
        session.put(self.results.back().unwrap())
    }
}

fn exchange(endpoint: &Endpoint, request: &Envelope) -> Result<Reply> {
    let stream = TcpStream::connect_timeout(&endpoint.address(), SHORT)?;
    let mut session = Session::begin(stream, &endpoint.key, false)?;
    session.write(b"hello", &[], 0)?;
    let caps: Capabilities = session.get()?;
    ensure!(
        caps.app == request.from.peer() && caps.protocol == PROTOCOL,
        tr!(
            "連携先が対応していない形式です",
            "The other app does not support this format",
            "另一应用不支持此格式",
            "상대 앱에서 지원하지 않는 형식입니다"
        )
    );
    match &request.request {
        Request::Copy { text, .. } => ensure!(
            caps.copy_limit > 0 && text.len() <= caps.copy_limit,
            tr!(
                "連携先でこの一時コピーを扱えません",
                "The other app cannot handle this temporary copy",
                "另一应用无法处理此临时副本",
                "상대 앱에서 이 임시 사본을 처리할 수 없습니다"
            )
        ),
        Request::Open(_) => ensure!(
            caps.open,
            tr!(
                "連携先でこの原本を開けません",
                "The other app cannot open this original file",
                "另一应用无法打开此原文件",
                "상대 앱에서 이 원본 파일을 열 수 없습니다"
            )
        ),
        Request::Saved { .. } if !caps.saved => return Ok(Reply::Ignored),
        _ => {}
    }
    session.put(request)?;
    if let Request::Copy { text, .. } = &request.request {
        session.write(b"copy", text.as_bytes(), COPY_LIMIT)?;
    }
    session.stream.set_read_timeout(Some(RESPONSE + SHORT))?;
    let response: Response = session.get()?;
    ensure!(
        response.id == request.id,
        tr!(
            "連携の応答が一致しません",
            "Integration response does not match the request",
            "集成响应与请求不匹配",
            "연동 응답이 요청과 일치하지 않습니다"
        )
    );
    Ok(response.result)
}

fn candidates(app: App) -> Vec<String> {
    let name = app.name();
    #[cfg(windows)]
    {
        let cpu = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "x64"
        };
        vec![
            format!("{name}.exe"),
            format!("{name}-windows-{cpu}-dev.exe"),
            format!("{name}-windows-{cpu}.exe"),
        ]
    }
    #[cfg(not(windows))]
    {
        vec![name.to_owned()]
    }
}

pub fn validate_executable(from: App, path: &Path) -> Result<()> {
    ensure!(
        path.is_absolute()
            && !path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir)),
        tr!(
            "相手アプリの絶対パスを選んでください",
            "Choose the absolute path to the other app",
            "请选择另一应用的绝对路径",
            "상대 앱의 절대 경로를 선택하세요"
        )
    );
    let leaf = path.file_name().context(tr!(
        "実行ファイル名がありません",
        "Missing executable name",
        "缺少可执行文件名",
        "실행 파일 이름이 없습니다"
    ))?;
    ensure!(
        candidates(from.peer())
            .iter()
            .any(|n| leaf.eq_ignore_ascii_case(n)),
        tr!(
            "相手アプリの実行ファイル名が違います",
            "Unexpected executable name for the other app",
            "另一应用的可执行文件名不符",
            "상대 앱의 실행 파일 이름이 다릅니다"
        )
    );
    let parent = path.parent().context(tr!(
        "相手のフォルダがありません",
        "Missing folder for the other app",
        "找不到另一应用的文件夹",
        "상대 앱의 폴더가 없습니다"
    ))?;
    #[cfg(windows)]
    {
        let s = path
            .to_string_lossy()
            .replace('/', "\\")
            .to_ascii_lowercase();
        ensure!(
            !s.starts_with(r"\\")
                || s.starts_with(r"\\wsl$\")
                || s.starts_with(r"\\wsl.localhost\")
                || s.starts_with(r"\\?\unc\wsl$\")
                || s.starts_with(r"\\?\unc\wsl.localhost\")
                || (s.starts_with(r"\\?\") && s.as_bytes().get(5) == Some(&b':')),
            tr!(
                "リモートの実行ファイルは起動できません",
                "Cannot launch a remote executable",
                "无法启动远程可执行文件",
                "원격 실행 파일을 시작할 수 없습니다"
            )
        );
    }
    let _file = normal(path, false)?;
    let _dir = normal(parent, true)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            _file.mode() & 0o111 != 0
                && [&_file, &_dir]
                    .iter()
                    .all(|m| (m.uid() == user() || m.uid() == 0) && m.mode() & 0o022 == 0),
            tr!(
                "実行ファイルの所有者またはアクセス権限を確認してください",
                "Check the executable’s owner and permissions",
                "请检查可执行文件的所有者和访问权限",
                "실행 파일의 소유자 및 접근 권한을 확인하세요"
            )
        );
    }
    Ok(())
}

pub fn discover(from: App) -> Option<PathBuf> {
    let peer = from.peer();
    let mut roots = Vec::new();
    if let Ok(exe) = env::current_exe()
        && let Some(parent) = exe.parent()
    {
        // Never search PATH, a document's directory, or Downloads.
        if !parent
            .iter()
            .any(|part| part.eq_ignore_ascii_case("Downloads") || part == "ダウンロード")
        {
            roots.push(parent.to_owned());
        }
    }
    #[cfg(windows)]
    if let Some(local) = env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        roots.push(local.join(peer.name()).join("current"));
        roots.push(local.join("Programs").join(peer.name()));
    }
    #[cfg(target_os = "macos")]
    {
        let bundle = format!("Applications/{}.app/Contents/MacOS", peer.name());
        roots.push(Path::new("/").join(&bundle));
        if let Some(home) = env::var_os("HOME") {
            roots.push(PathBuf::from(home).join(&bundle));
        }
    }
    let names = candidates(peer);
    for root in roots {
        for name in &names {
            let path = root.join(name);
            if validate_executable(from, &path).is_ok() {
                return Some(path);
            }
        }
    }
    None
}

fn marked(mut reader: impl Read) -> Result<bool> {
    let marker = PROTOCOL.as_bytes();
    let mut buf = vec![0; 128 * 1024];
    let mut keep = 0;
    loop {
        let n = reader.read(&mut buf[keep..])?;
        if n == 0 {
            return Ok(false);
        }
        let total = n + keep;
        if buf[..total].windows(marker.len()).any(|w| w == marker) {
            return Ok(true);
        }
        keep = total.min(marker.len() - 1);
        buf.copy_within(total - keep..total, 0);
    }
}

fn launch(from: App, path: &Path, request: &Request) -> Result<bool> {
    validate_executable(from, path)?;
    let modern = marked(File::open(path)?)?;
    let mut command = Command::new(path);
    if !modern {
        let Request::Open(source) = request else {
            bail!(tr!(
                "旧版には一時コピーを渡せません。相手アプリを更新してください",
                "Older versions cannot receive temporary copies. Update the other app.",
                "旧版无法接收临时副本。请更新另一应用。",
                "이전 버전에는 임시 사본을 보낼 수 없습니다. 상대 앱을 업데이트하세요."
            ))
        };
        ensure!(
            source.path.is_file()
                && source
                    .path
                    .extension()
                    .is_some_and(|e| ["csv", "tsv", "txt"]
                        .iter()
                        .any(|name| e.eq_ignore_ascii_case(name))),
            tr!(
                "旧版で開ける保存済みファイルを選択してください",
                "Choose a saved file that the older version can open",
                "请选择旧版可以打开的已保存文件",
                "이전 버전에서 열 수 있는 저장된 파일을 선택하세요"
            )
        );
        command.arg(&source.path);
    }
    let mut child = command
        .current_dir(path.parent().context(tr!(
            "起動先がありません",
            "Missing launch folder",
            "找不到启动目录",
            "실행 폴더가 없습니다"
        ))?)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context(tr!(
            "相手アプリを起動できません",
            "Could not start the other app",
            "无法启动另一应用",
            "상대 앱을 시작할 수 없습니다"
        ))?;
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(modern)
}

pub fn send(from: App, executable: Option<PathBuf>, request: Request) -> Result<Reply> {
    request.validate(from)?;
    dispatch(
        &directory()?,
        executable,
        Envelope {
            id: random()?,
            from,
            request,
        },
    )
}

fn dispatch(dir: &Path, executable: Option<PathBuf>, request: Envelope) -> Result<Reply> {
    let peer = request.from.peer();
    let start = Instant::now();
    let mut launching = None;
    let endpoint = loop {
        if lock(dir, peer, "lock")?.is_none() {
            if let Ok(endpoint) = lookup(dir, peer) {
                break endpoint;
            }
        } else if matches!(request.request, Request::Saved { .. }) {
            return Ok(Reply::Ignored);
        } else if launching.is_none()
            && let Some(guard) = lock(dir, peer, "launch")?
            && lock(dir, peer, "lock")?.is_some()
        {
            let path = executable
                .as_ref()
                .cloned()
                .or_else(|| discover(request.from))
                .with_context(|| {
                    trf!(
                        "{} が見つかりません。実行ファイルを指定してください",
                        "Could not find {}. Choose its executable.",
                        "找不到 {}。请指定可执行文件。",
                        "{} 앱을 찾을 수 없습니다. 실행 파일을 지정하세요.",
                        peer.name()
                    )
                })?;
            if !launch(request.from, &path, &request.request)? {
                return Ok(Reply::Legacy);
            }
            launching = Some(guard);
        }
        ensure!(
            start.elapsed() < Duration::from_secs(15),
            tr!(
                "相手アプリの起動を確認できませんでした",
                "Could not confirm that the other app started",
                "无法确认另一应用是否已启动",
                "상대 앱의 실행 여부를 확인하지 못했습니다"
            )
        );
        thread::sleep(Duration::from_millis(75));
    };
    drop(launching);
    // Retry only within this exact authentication session, with the same ID.
    // Never relaunch or use a legacy fallback after a possibly accepted request.
    match exchange(&endpoint, &request) {
        Ok(reply) => Ok(reply),
        Err(_) => exchange(&endpoint, &request).context(tr!(
            "連携結果を確認できません。相手アプリの表示をご確認ください",
            "Could not confirm the result. Check the other app.",
            "无法确认集成结果。请查看另一应用。",
            "연동 결과를 확인할 수 없습니다. 상대 앱의 화면을 확인하세요."
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn next(server: &Server) -> Result<Incoming> {
        let start = Instant::now();
        loop {
            if let Some(message) = server.poll() {
                return Ok(message);
            }
            ensure!(start.elapsed() < SHORT, "No incoming request");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn independent_endpoint_keys_and_session_nonces() -> Result<()> {
        let key = random()?;
        assert!(key.iter().any(|&b| b != 0));
        assert_ne!(key, random()?);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let connection = || -> Result<Token> {
            let stream = TcpStream::connect(listener.local_addr()?)?;
            let socket = listener.accept()?.0;
            let peer = thread::spawn(move || Session::begin(socket, &key, true));
            let session = Session::begin(stream, &key, false)?;
            assert_eq!(session.context, peer.join().unwrap()?.context);
            Ok(session.context)
        };
        assert_ne!(connection()?, connection()?);
        Ok(())
    }

    #[test]
    fn authenticated_control_frames_require_a_single_strict_reply() -> Result<()> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let context = random()?;
        let mut peer = Session {
            stream: TcpStream::connect(listener.local_addr()?)?,
            context,
        };
        let mut client = Session {
            stream: listener.accept()?.0,
            context,
        };
        client.stream.set_read_timeout(Some(SHORT))?;
        let id = random()?;
        let opened = serde_json::json!({"Opened": {"existing": true, "positioned": false}});
        let valid = serde_json::json!({"id": id, "result": opened});
        let mut extra = valid.clone();
        extra["unknown"] = true.into();
        let mut nested = valid.clone();
        nested["result"]["Opened"]["unknown"] = false.into();
        let positional = serde_json::json!([id, opened]);
        peer.write(b"reply", valid.to_string().as_bytes(), CONTROL_LIMIT)?;
        let reply: Response = client.get()?;
        assert_eq!(reply.id, id);
        assert!(matches!(
            reply.result,
            Reply::Opened {
                existing: true,
                positioned: false
            }
        ));
        let message = r#"Path "C:\[files]\" contains [brackets] and 麦"#;
        peer.put(&Response {
            id,
            result: Reply::Attention(message.into()),
        })?;
        assert!(
            matches!(client.get::<Response>()?.result, Reply::Attention(text) if text == message)
        );
        let mut accepted = Vec::new();
        for (case, payload) in [
            ("extra field", extra.to_string()),
            ("nested field", nested.to_string()),
            ("positional array", positional.to_string()),
            (
                "nested array",
                serde_json::json!({"id": id, "result": {"Opened": [true,false]}}).to_string(),
            ),
            ("trailing data", format!("{valid} {{}}")),
            ("empty", String::new()),
        ] {
            peer.write(b"reply", payload.as_bytes(), CONTROL_LIMIT)?;
            if client.get::<Response>().is_ok() {
                accepted.push(case);
            }
        }
        peer.write(b"reply", b"{\"id\":\xFF}", CONTROL_LIMIT)?;
        assert!(client.get::<Response>().is_err());
        peer.write(b"request", valid.to_string().as_bytes(), CONTROL_LIMIT)?;
        assert!(client.get::<Response>().is_err());
        let envelope = serde_json::json!({"id": id, "from": "Seere",
            "request": {"Copy": [",", true]}});
        peer.write(b"request", envelope.to_string().as_bytes(), CONTROL_LIMIT)?;
        assert!(client.get::<Envelope>().is_err());
        peer.stream
            .write_all(&((CONTROL_LIMIT + 1) as u32).to_be_bytes())?;
        assert!(client.get::<Response>().is_err());
        assert!(
            accepted.is_empty(),
            "Unexpected accepted frames: {accepted:?}"
        );
        Ok(())
    }

    fn sample() -> Request {
        Request::Copy {
            text: "00123\t\"麦\r\n🐭\"\t\r\n".into(),
            delimiter: '\t',
            header: true,
        }
    }

    #[test]
    fn private_copy_and_deduplication_work_both_ways() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = prepare(&temp.path().join("ipc"))?;
        for app in [App::Nisaba, App::Seere] {
            let server = Server::start_in(app, &dir)?;
            assert!(Server::start_in(app, &dir).is_err());
            let request = Envelope {
                id: random()?,
                from: app.peer(),
                request: sample(),
            };
            let endpoint = lookup(&dir, app)?;
            let mut wrong = lookup(&dir, app)?;
            wrong.key[0] ^= 1;
            assert!(exchange(&wrong, &request).is_err());
            assert!(server.poll().is_none());
            let root = dir.clone();
            let worker = thread::spawn(move || -> Result<()> {
                let result = dispatch(&root, Some(root.join("missing")), request)?;
                ensure!(
                    matches!(
                        result,
                        Reply::Opened {
                            existing: false,
                            positioned: false
                        }
                    ),
                    "wrong ack"
                );
                Ok(())
            });
            let incoming = next(&server).inspect_err(|_| {
                if worker.is_finished() {
                    eprintln!("worker exited before delivery");
                }
            })?;
            assert!(
                matches!(&incoming.request,Request::Copy{text,delimiter:'\t',header:true} if text=="00123\t\"麦\r\n🐭\"\t\r\n")
            );
            incoming.reply(Reply::Opened {
                existing: false,
                positioned: false,
            });
            worker.join().unwrap()?;
            let duplicate = Envelope {
                id: random()?,
                from: app.peer(),
                request: sample(),
            };
            let sender = thread::spawn(move || -> Result<()> {
                for _ in 0..2 {
                    ensure!(
                        matches!(exchange(&endpoint, &duplicate)?, Reply::Ignored),
                        "wrong cached ack"
                    );
                }
                Ok(())
            });
            next(&server)?.reply(Reply::Ignored);
            sender.join().unwrap()?;
            assert!(server.poll().is_none());
            for file in fs::read_dir(&dir)? {
                let path = file?.path();
                if path.extension().is_some_and(|ext| ext == "json") {
                    assert!(!fs::read(path)?.windows(5).any(|w| w == b"00123"));
                }
            }
            drop(server);
            assert!(!endpoint_path(&dir, app).exists());
        }
        Ok(())
    }

    #[test]
    fn stale_registration_is_replaced_but_an_unrelated_file_is_preserved() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = prepare(&temp.path().join("ipc"))?;
        let app = App::Seere;
        let stale = Endpoint {
            port: 1,
            key: random()?,
        };
        publish(&dir, app, &stale)?;
        let server = Server::start_in(app, &dir)?;
        assert!(lookup(&dir, app)? != stale);
        let path = endpoint_path(&dir, app);
        fs::write(&path, b"unrelated")?;
        drop(server);
        assert!(Server::start_in(app, &dir).is_err());
        assert_eq!(fs::read(path)?, b"unrelated");
        Ok(())
    }

    #[test]
    fn stale_endpoint_and_unavailable_peer_never_launch_on_saved() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = prepare(&temp.path().join("ipc"))?;
        publish(
            &dir,
            App::Seere,
            &Endpoint {
                port: 1,
                key: random()?,
            },
        )?;
        let request = Envelope {
            id: random()?,
            from: App::Nisaba,
            request: Request::Saved {
                path: dir.join("a.tsv"),
                sha256: "a".repeat(64),
            },
        };
        request.request.validate(request.from)?;
        assert!(matches!(
            dispatch(&dir, Some(dir.join("missing")), request)?,
            Reply::Ignored
        ));
        Ok(())
    }

    #[test]
    fn source_roundtrip_and_bounds() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut source = Source {
            path: temp.path().join("空 白 & / test.tsv"),
            sha256: "f".repeat(64),
            encoding: "UTF-16LE".into(),
            bom: true,
            delimiter: '\t',
            header: Some(1),
            line: Some(4),
            column: Some(2),
        };
        let encoded = serde_json::to_vec(&Request::Open(source.clone()))?;
        let decoded: Request = serde_json::from_slice(&encoded)?;
        decoded.validate(App::Seere)?;
        assert!(
            matches!(decoded,Request::Open(s) if s.path==source.path && s.line==Some(4) && s.column==Some(2) && s.header==Some(1))
        );
        source.column = Some(0);
        assert!(Request::Open(source.clone()).validate(App::Seere).is_err());
        source.column = None;
        source.sha256 = "A".repeat(64);
        assert!(Request::Open(source).validate(App::Seere).is_err());
        assert!(serde_json::from_str::<Request>(r#"{"Execute":{"cmd":"no"}}"#).is_err());
        assert!(
            Request::Copy {
                text: "a".repeat(COPY_LIMIT + 1),
                delimiter: ',',
                header: false
            }
            .validate(App::Seere)
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn legacy_copy_is_refused_and_marker_spans_chunks() -> Result<()> {
        let mut bytes = vec![0; 128 * 1024 - 5];
        assert!(!marked(&bytes[..])?);
        bytes.extend_from_slice(PROTOCOL.as_bytes());
        assert!(marked(&bytes[..])?);
        let temp = tempfile::tempdir()?;
        let root = prepare(&temp.path().join("apps"))?;
        let peer = root.join(&candidates(App::Seere)[0]);
        fs::write(&peer, b"legacy")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&peer, fs::Permissions::from_mode(0o700))?;
        }
        validate_executable(App::Nisaba, &peer)?;
        assert!(validate_executable(App::Seere, &peer).is_err());
        assert!(
            launch(App::Nisaba, &peer, &sample())
                .unwrap_err()
                .to_string()
                .contains("旧版")
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn refuse_shared_state_and_executable_links() -> Result<()> {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let temp = tempfile::tempdir()?;
        let dir = prepare(&temp.path().join("ipc"))?;
        let link = dir.join("seere");
        symlink("other", &link)?;
        assert!(validate_executable(App::Nisaba, &link).is_err());
        symlink("other", dir.join("seere.lock"))?;
        assert!(lock(&dir, App::Seere, "lock").is_err());
        assert!(!dir.join("other").exists());
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755))?;
        assert!(prepare(&dir).is_err());
        Ok(())
    }
}
