//! An open request names a saved byte revision. A copy never has a path.
//! Only install verified snapshots on the foreground thread.
use super::*;
use bridge::{App as Peer, Reply, Request, Source};
use pages::{Location, Rows};
use sha2::{Digest, Sha256};
use std::io::Read;

const COPY_LIMIT: usize = 8 * 1024 * 1024;
#[derive(Clone, Copy)]
pub enum Action {
    Open,
    Selection,
    Csv,
    Tsv,
    Header,
    Original,
    Copy,
    Existing,
}
#[derive(Clone, Copy)]
pub struct Layout {
    pub csv: bool,
    pub header: usize,
}
// An asynchronous save must never send the main window's active tab or
// cursor in place of the document and position picked in a detached view.
pub(super) struct Pending {
    layout: Layout,
    target: Location,
    window: Option<(WeakEntity<Editor>, WeakEntity<Input>)>,
}

impl Pending {
    pub(super) fn current(&self, editor: &Editor, index: usize, cx: &App) -> bool {
        let Some((view, source)) = &self.window else {
            return editor.active == index;
        };
        let (Some(view), Some(source)) = (view.upgrade(), source.upgrade()) else {
            return false;
        };
        let view = view.read(cx);
        view.input == source
            && !view.linking
            && !view.macros.recording
            && !view.macros.playing()
            && view.panel.is_none()
            && view.file_menu.is_none()
            && view.draft.is_none()
            && view.keyboard.page.is_none()
            && editor.seere_current(index, &source)
    }
}

impl Layout {
    fn delimiter(self) -> char {
        if self.csv { ',' } else { '\t' }
    }
}
#[derive(Clone, Copy)]
pub struct Plan {
    pub layout: Layout,
    pub dirty: bool,
    pub selection: bool,
}

fn supported(path: &Path) -> bool {
    path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
        ["csv", "tsv", "txt"]
            .iter()
            .any(|e| s.eq_ignore_ascii_case(e))
    })
}

fn fingerprint(file: &FileSession) -> String {
    hex(file.original_sha256())
}
fn hex(bytes: [u8; 32]) -> String {
    use std::fmt::Write;
    let mut hash = String::with_capacity(64);
    for n in bytes {
        write!(hash, "{n:02x}").unwrap();
    }
    hash
}

impl Tab {
    pub fn header(&self, cx: &App, input: &Entity<Input>) -> usize {
        self.linked_header
            .unwrap_or_else(|| usize::from(input.read(cx).settings().options.header))
    }

    fn seere_position(&self, layout: Layout) -> Location {
        let at = self.selection.anchor.min(self.selection.head);
        match self.linked_empty {
            Some((rev, offset, sep, l, c))
                if self.file.document().revision() == rev
                    && offset == at
                    && sep == layout.delimiter()
                    && self.selection.anchor == self.selection.head =>
            {
                Location::Cell(l, c)
            }
            _ => Location::Caret(at),
        }
    }

    fn source(&self, layout: Layout) -> Result<Source> {
        let path = self.file.path().context(tr!(
            "先にファイルを保存してください",
            "Save the file first",
            "请先保存文件",
            "먼저 파일을 저장하세요"
        ))?;
        ensure!(
            supported(path),
            tr!(
                "原本は CSV・TSV・TXT に対応しています",
                "Original files must be CSV, TSV or TXT",
                "原文件仅支持 CSV、TSV、TXT",
                "원본 파일은 CSV, TSV, TXT만 지원합니다"
            )
        );
        ensure!(
            self.file.document().complete()
                && !self.file.document().dirty()
                && !self.loading.saving,
            tr!(
                "読み込みと保存を完了してください",
                "Wait for loading and saving to finish",
                "请等待加载和保存完成",
                "불러오기와 저장이 완료될 때까지 기다리세요"
            )
        );
        let codec = self.file.codec();
        Ok(Source {
            path: path.to_owned(),
            sha256: fingerprint(&self.file),
            encoding: codec.charset.name().to_owned(),
            bom: codec.bom,
            delimiter: layout.delimiter(),
            header: (layout.header != 0).then_some(layout.header),
            line: None,
            column: None,
        })
    }

    fn compatible(&self, other: &Tab) -> Result<()> {
        self.compatible_view(other, self.mode, self.simple, self.linked_header)
    }

    pub(super) fn compatible_view(
        &self,
        other: &Tab,
        mode: Mode,
        simple: bool,
        header: Option<usize>,
    ) -> Result<()> {
        ensure!(
            self.file.document().complete() && !self.loading.saving,
            tr!(
                "読み込み・保存の完了後に再試行してください",
                "Try again after loading and saving finish",
                "请在加载和保存完成后重试",
                "불러오기와 저장이 완료된 후 다시 시도하세요"
            )
        );
        ensure!(
            !self.file.document().dirty(),
            tr!(
                "編集中のタブがあります",
                "A tab has unsaved changes",
                "有标签页包含未保存的更改",
                "저장하지 않은 변경 사항이 있는 탭이 있습니다"
            )
        );
        ensure!(
            self.file.original_sha256() == other.file.original_sha256(),
            tr!(
                "編集中の原本と版が異なります。タブを確認してください",
                "The open file is a different version. Check the tab.",
                "正在编辑的文件版本不同。请检查标签页。",
                "편집 중인 원본의 버전이 다릅니다. 탭을 확인하세요."
            )
        );
        ensure!(
            !simple
                && self.file.codec() == other.file.codec()
                && (!matches!(mode, Mode::Csv | Mode::Tsv) || mode == other.mode)
                && header.is_none_or(|h| Some(h) == other.linked_header),
            tr!(
                "開いているタブの文字コード・区切り・見出し設定が異なります",
                "The open tab uses different encoding, delimiter or header settings",
                "已打开标签页的编码、分隔符或表头设置不同",
                "열려 있는 탭의 인코딩, 구분 기호 또는 머리글 설정이 다릅니다"
            )
        );
        Ok(())
    }
}

// Verify again before launching, including the path-only compatibility case.
fn original(
    mut source: Source,
    buffer: nisaba::buffer::Buffer,
    target: Location,
) -> Result<Request> {
    folders::check_file(&source.path)?;
    let mut hash = Sha256::new();
    let mut f = std::fs::File::open(&source.path)?.take(nisaba::stream::MAX_BYTES + 1);
    let mut bytes = vec![0; 128 * 1024];
    loop {
        let count = f.read(&mut bytes)?;
        if count == 0 {
            break;
        }
        hash.update(&bytes[..count]);
    }
    ensure!(
        f.limit() != 0 && hex(hash.finalize().into()) == source.sha256,
        tr!(
            "原本が変更されました。現在の内容を渡すには一時コピーを選択してください",
            "The original file changed. Choose a temporary copy to send the current contents.",
            "原文件已更改。请选择临时副本以发送当前内容。",
            "원본 파일이 변경되었습니다. 현재 내용을 보내려면 임시 사본을 선택하세요."
        )
    );
    if let Some(pos) = Rows::locate(&buffer, source.delimiter as u8, target)
        && pos.line > source.header.unwrap_or_default() as u64
    {
        source.line = Some(pos.line);
        source.column = Some(pos.column);
    }
    Ok(Request::Open(source))
}

fn receive_original(src: &Source) -> Result<Tab> {
    ensure!(
        supported(&src.path) && src.path.is_absolute(),
        tr!(
            "CSV・TSV・TXT の原本を指定してください",
            "Select a CSV, TSV or TXT original file",
            "请选择 CSV、TSV 或 TXT 原文件",
            "CSV, TSV 또는 TXT 원본 파일을 지정하세요"
        )
    );
    folders::check_file(&src.path)?;
    session::check_destination(&src.path)?;
    let charset = [
        Charset::Utf8,
        Charset::Utf16Le,
        Charset::Utf16Be,
        Charset::Cp932,
        Charset::EucJp,
    ]
    .into_iter()
    .find(|c| c.name() == src.encoding)
    .context(tr!(
        "非対応の文字コードです",
        "Unsupported encoding",
        "不支持此编码",
        "지원하지 않는 인코딩입니다"
    ))?;
    let codec = Codec {
        charset,
        bom: src.bom,
    };
    let file = if src.path.metadata()?.len() > COPY_LIMIT as u64 {
        ensure!(
            charset == Charset::Utf8,
            tr!(
                "8 MiB を超える原本は UTF-8 のみ対応しています",
                "Original files over 8 MiB must be UTF-8",
                "超过 8 MiB 的原文件仅支持 UTF-8",
                "8 MiB를 초과하는 원본 파일은 UTF-8만 지원합니다"
            )
        );
        let (mut file, mut reader) = FileSession::start_stream(&src.path)?;
        while !file.document().complete() {
            file.append(reader.next_chunk()?)?;
        }
        file
    } else {
        let mut bytes = Vec::new();
        std::fs::File::open(&src.path)?
            .take(COPY_LIMIT as u64 + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() <= COPY_LIMIT,
            tr!(
                "読み込み中にファイルが変更されました",
                "The file changed while loading",
                "加载过程中文件已更改",
                "불러오는 중에 파일이 변경되었습니다"
            )
        );
        FileSession::open_snapshot(&src.path, bytes, codec)?
    };
    ensure!(
        file.codec() == codec && file.path() == Some(&src.path) && fingerprint(&file) == src.sha256,
        tr!(
            "原本が変更されています。seere で再読込してください",
            "The original file changed. Reload it in seere.",
            "原文件已更改。请在 seere 中重新加载。",
            "원본 파일이 변경되었습니다. seere에서 다시 불러오세요."
        )
    );
    let mut tab = Tab::opened(file, mode(src.delimiter)?);
    tab.linked_header = Some(src.header.unwrap_or_default());
    if let Some(header) = src.header {
        ensure!(
            Rows::locate(
                tab.file.document().buffer(),
                src.delimiter as u8,
                Location::Cell(header as u64, 1)
            )
            .is_some(),
            tr!(
                "見出しの行が見つかりません",
                "Header row not found",
                "找不到表头行",
                "머리글 행을 찾을 수 없습니다"
            )
        );
    }
    match (src.line, src.column) {
        (Some(line), Some(col)) => {
            let pos = Rows::locate(
                tab.file.document().buffer(),
                src.delimiter as u8,
                Location::Cell(line, col),
            )
            .context(tr!(
                "指定行・列を特定できません。原本を確認してください",
                "Could not locate the row or column. Check the original file.",
                "找不到指定的行或列。请检查原文件。",
                "지정한 행 또는 열을 찾을 수 없습니다. 원본 파일을 확인하세요."
            ))?;
            // Keep the head at the field start for a round trip to the same
            // cell even if the following byte is a delimiter.
            if pos.range.is_empty() {
                tab.linked_empty = Some((
                    tab.file.document().revision(),
                    pos.range.start,
                    src.delimiter,
                    line,
                    col,
                ));
            }
            tab.selection = ViewState::select(pos.range.end, pos.range.start);
        }
        (None, None) => (),
        _ => anyhow::bail!(tr!(
            "行・列を両方指定してください",
            "Specify both a row and a column",
            "请同时指定行和列",
            "행과 열을 모두 지정하세요"
        )),
    }
    Ok(tab)
}

fn mode(delimiter: char) -> Result<Mode> {
    match delimiter {
        ',' => Ok(Mode::Csv),
        '\t' => Ok(Mode::Tsv),
        _ => anyhow::bail!(tr!(
            "非対応の区切り文字です",
            "Unsupported delimiter",
            "不支持此分隔符",
            "지원하지 않는 구분 기호입니다"
        )),
    }
}
fn validate_copy(text: &str, delimiter: char) -> Result<()> {
    ensure!(
        !text.is_empty() && text.len() <= COPY_LIMIT,
        tr!(
            "空でない 8 MiB 以内の範囲を指定してください",
            "Select a nonempty range up to 8 MiB",
            "请选择不超过 8 MiB 的非空范围",
            "8 MiB 이하의 비어 있지 않은 범위를 선택하세요"
        )
    );
    let index = delimited::index(text, delimiter, false);
    ensure!(
        index.issue.is_none() && !index.is_empty(),
        tr!(
            "選択範囲の引用符と区切りを確認してください",
            "Check quotes and delimiters in the selection",
            "请检查选区内的引号和分隔符",
            "선택 영역의 따옴표와 구분 기호를 확인하세요"
        )
    );
    Ok(())
}
fn prepare(req: &Request) -> Result<Tab> {
    match req {
        Request::Open(s) => receive_original(s),
        Request::Copy {
            text,
            delimiter,
            header,
        } => {
            validate_copy(text, *delimiter)?;
            let mut doc = Document::new("");
            doc.replace(0..0, text)?;
            let mut tab = Tab::opened(FileSession::draft(doc, UTF8), mode(*delimiter)?);
            tab.linked_header = Some(usize::from(*header));
            Ok(tab)
        }
        Request::Saved { .. } => anyhow::bail!(tr!(
            "非対応の要求です",
            "Unsupported request",
            "不支持此请求",
            "지원하지 않는 요청입니다"
        )),
    }
}

impl Editor {
    pub fn seere_label(&self, cx: &App) -> String {
        self.input
            .read(cx)
            .settings()
            .options
            .seere_path
            .clone()
            .or_else(|| bridge::discover(Peer::Nisaba).map(|p| p.display().to_string()))
            .unwrap_or_else(|| {
                tr!(
                    "未検出 ・ 起動中の seere に接続できます",
                    "Not found · Can connect to a running seere instance",
                    "未检测到 · 可连接到运行中的 seere",
                    "찾을 수 없음 · 실행 중인 seere에 연결할 수 있습니다"
                )
                .into()
            })
    }
    pub fn seere_action(&mut self, action: Action, cx: &mut Context<Self>) -> Result<()> {
        use self::Action::*;
        if let Some(Panel::Existing(rev)) = self.panel
            && matches!(action, Existing)
        {
            self.panel = None;
            self.remember_selection(cx);
            let index = self
                .tabs
                .iter()
                .position(|t| t.file.document().same_document(rev))
                .context(tr!(
                    "対象の文書が閉じられました",
                    "The target document was closed",
                    "目标文档已关闭",
                    "대상 문서가 닫혔습니다"
                ))?;
            if !self.receive_in_window(index, None, false, cx)? {
                self.active = index;
                self.sync(cx);
            }
            return Ok(());
        }
        ensure!(
            !self.linking,
            tr!(
                "seere と連携中です",
                "Connecting to seere",
                "正在连接 seere",
                "seere에 연결 중입니다"
            )
        );
        if let Some(Panel::Seere(plan)) = &mut self.panel {
            match action {
                Csv => plan.layout.csv = true,
                Tsv => plan.layout.csv = false,
                Header => plan.layout.header = usize::from(plan.layout.header == 0),
                Copy => {
                    let plan = *plan;
                    ensure!(
                        plan.layout.header <= 1,
                        tr!(
                            "一時コピーでは先頭行だけを見出しにできます",
                            "Temporary copies can only use the first row as the header",
                            "临时副本只能将首行用作表头",
                            "임시 사본은 첫 행만 머리글로 사용할 수 있습니다"
                        )
                    );
                    let text = if plan.selection {
                        self.input.read(cx).transfer_selection()
                    } else {
                        ensure!(
                            self.doc().complete() && self.doc().buffer().len() <= COPY_LIMIT,
                            tr!(
                                "一時コピーは読み込み済みの 8 MiB までです",
                                "Temporary copies require loaded content up to 8 MiB",
                                "临时副本仅支持已加载的内容，最多 8 MiB",
                                "임시 사본은 불러온 내용 중 최대 8 MiB까지 지원합니다"
                            )
                        );
                        self.doc().text()
                    };
                    let delimiter = plan.layout.delimiter();
                    validate_copy(&text, delimiter)?;
                    self.panel = None;
                    self.send_seere(
                        move || {
                            Ok(Request::Copy {
                                text,
                                delimiter,
                                header: plan.layout.header != 0,
                            })
                        },
                        cx,
                    );
                }
                Original if !plan.selection => {
                    let layout = plan.layout;
                    self.start_original(layout, cx)?;
                    self.panel = None;
                }
                _ => {}
            }
            return Ok(());
        }
        if self.panel.is_some() || !matches!(action, Open | Selection) {
            return Ok(());
        }
        let tab = self.tab();
        let selection = matches!(action, Selection);
        ensure!(
            !self.grid.missing(tab),
            tr!(
                "この列は原本にありません。セルを編集して適用するか、別のセルを選んでください",
                "This column is missing from the original file. Edit and apply the cell or choose another cell.",
                "原文件中没有此列。请编辑并应用单元格，或选择其他单元格。",
                "원본 파일에 이 열이 없습니다. 셀을 편집해 적용하거나 다른 셀을 선택하세요."
            )
        );
        ensure!(
            !tab.simple,
            tr!(
                "seere は引用ありで読み込みます。表で「単純区切り」を解除してください",
                "seere recognizes quotes. Turn off simple delimiters in the table.",
                "seere 会识别引号。请在表格中关闭简单分隔模式。",
                "seere는 따옴표를 인식합니다. 표에서 단순 구분을 해제하세요."
            )
        );
        ensure!(
            !tab.loading.saving && (selection || self.doc().complete()),
            tr!(
                "読み込み・保存を完了してください",
                "Wait for loading and saving to finish",
                "请等待加载和保存完成",
                "불러오기와 저장이 완료될 때까지 기다리세요"
            )
        );
        let actual = self.seere_tab(cx)?;
        let dirty = actual.file.path().is_none() || actual.file.document().dirty();
        let inferred = if tab.mode == Mode::Text {
            actual.file.path().map_or(Mode::Text, Mode::for_path)
        } else {
            tab.mode
        };
        let layout = Layout {
            csv: inferred == Mode::Csv
                || (inferred == Mode::Text
                    && self
                        .input
                        .read(cx)
                        .text()
                        .lines()
                        .next()
                        .is_some_and(|s| s.contains(',') && !s.contains('\t'))),
            header: if selection {
                0
            } else {
                tab.header(cx, &self.input)
            },
        };
        if selection {
            ensure!(
                !self.input.read(cx).transfer_selection().is_empty(),
                tr!(
                    "先に転送する範囲を選択してください",
                    "Select a range to send first",
                    "请先选择要发送的范围",
                    "먼저 보낼 범위를 선택하세요"
                )
            );
        }
        if !dirty
            && !selection
            && matches!(inferred, Mode::Csv | Mode::Tsv)
            && actual.file.path().is_some_and(supported)
        {
            self.start_original(layout, cx)?;
        } else {
            self.panel = Some(Panel::Seere(Plan {
                dirty,
                layout,
                selection,
            }));
        }
        Ok(())
    }

    pub fn seere_title(&self, cx: &App) -> String {
        self.seere_tab(cx)
            .map_or_else(|_| self.tab().title(), Tab::title)
    }

    fn start_original(&mut self, layout: Layout, cx: &mut Context<Self>) -> Result<()> {
        let tab = self.seere_tab(cx)?;
        let file = &tab.file;
        let path = file.path();
        let save = path.is_none() || file.document().dirty();
        if let Some(path) = path {
            ensure!(
                supported(path),
                tr!(
                    "原本は CSV・TSV・TXT に対応しています。一時コピーを利用してください",
                    "Only CSV, TSV and TXT originals are supported. Use a temporary copy.",
                    "原文件仅支持 CSV、TSV、TXT。请使用临时副本。",
                    "원본 파일은 CSV, TSV, TXT만 지원합니다. 임시 사본을 사용하세요."
                )
            );
            if save {
                session::check_destination(path)?;
            }
        }
        let link = Pending {
            target: self.tab().seere_position(layout),
            layout,
            window: self
                .projection
                .as_ref()
                .map(|_| (cx.weak_entity(), self.input.downgrade())),
        };
        let mode = self.tab().mode;
        let version = self.doc().revision();
        let prepare = |owner: &mut Self, cx: &mut Context<Self>| -> Result<_> {
            let index = owner
                .tabs
                .iter()
                .position(|t| t.file.document().revision() == version)
                .context(tr!(
                    "対象の文書が変更されました",
                    "The target document changed",
                    "目标文档已更改",
                    "대상 문서가 변경되었습니다"
                ))?;
            let actual = &owner.tabs[index];
            if save {
                if actual.file.path().is_none() {
                    owner.save_prompt_at(index, mode, actual.file.codec(), Some(link), cx);
                    return Ok(None);
                }
                if actual.file.is_streamed() {
                    owner.save_stream_at(index, None, Some(link), cx)?;
                    return Ok(None);
                }
                owner.tabs[index].file.save()?;
                owner.saved_tab(index, cx);
            }
            owner.prepare_seere(index, link).map(Some)
        };
        let prepared = if let Some(owner) = self.seere_owner()? {
            owner.update(cx, prepare)?
        } else {
            prepare(self, cx)?
        };
        if let Some((source, buffer, target)) = prepared {
            self.send_seere(move || original(source, buffer, target), cx);
        }
        Ok(())
    }

    fn prepare_seere(
        &self,
        index: usize,
        link: Pending,
    ) -> Result<(Source, nisaba::buffer::Buffer, Location)> {
        let tab = &self.tabs[index];
        let source = tab.source(link.layout)?;
        let buffer = tab.file.document().buffer().clone();
        Ok((source, buffer, link.target))
    }

    pub(super) fn saved_in_seere(&mut self, index: usize, link: Pending, cx: &mut Context<Self>) {
        let view = link.window.as_ref().and_then(|(v, _)| v.upgrade());
        let prepared = self.prepare_seere(index, link);
        let send = |s: &mut Self, cx: &mut Context<Self>| {
            s.send_seere(
                move || {
                    let (source, buffer, target) = prepared?;
                    original(source, buffer, target)
                },
                cx,
            );
            cx.notify();
        };
        if let Some(view) = view {
            view.update(cx, send);
        } else {
            send(self, cx);
        }
    }

    fn send_seere(
        &mut self,
        work: impl FnOnce() -> Result<Request> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let path = self
            .input
            .read(cx)
            .settings()
            .options
            .seere_path
            .as_ref()
            .map(PathBuf::from);
        self.linking = true;
        self.notice = tr!(
            "seere に接続しています…",
            "Connecting to seere…",
            "正在连接 seere…",
            "seere에 연결 중…"
        )
        .into();
        let sender = self.input.downgrade();
        let version = self.doc().revision();
        let task = cx.background_spawn(async move {
            let request = work()?;
            let original = matches!(request, Request::Open(_));
            let reply = bridge::send(Peer::Nisaba, path, request)?;
            Ok::<_, anyhow::Error>((original, reply))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                s.linking = false;
                if matches!(result, Ok((true, Reply::Opened { .. }))) {
                    s.remember_seere_sender(version, sender, cx);
                }
                s.notice = match result.map(|(_, reply)| reply) {
                    Ok(Reply::Opened {
                        existing,
                        positioned,
                    }) => trf!("seere で{}を開きました{}", "Opened {} in seere{}", "已在 seere 中打开{}{}", "seere에서 {} 열기 완료{}",
                        if existing {
                            tr!("既存のタブ", "an existing tab", "已有标签页", "기존 탭")
                        } else {
                            tr!("新しいタブ", "a new tab", "新标签页", "새 탭")
                        },
                        if positioned { tr!("（指定セル）", " (selected cell)", "（指定单元格）", " (지정한 셀)") } else { "" }
                    ),
                    Ok(Reply::Legacy) => {
                        tr!("旧版の seere に原本のみ渡しました。位置・設定は引き継がれません", "Sent only the original file to an older version of seere. Position and settings were omitted.", "仅向旧版 seere 发送了原文件，未传递位置和设置。", "이전 버전의 seere에 원본 파일만 보냈습니다. 위치와 설정은 전달되지 않습니다.").into()
                    }
                    Ok(Reply::Ignored) => tr!("seere の状態を確認してください", "Check seere", "请检查 seere 的状态", "seere 상태를 확인하세요").into(),
                    Ok(Reply::Attention(msg) | Reply::Failed(msg)) => trf!("seere　{msg}", "seere  {msg}", "seere　{msg}", "seere  {msg}"),
                    Err(e) => trf!("seere　{e}　設定 → seere 連携", "seere  {e}  Settings → seere", "seere　{e}　设置 → seere 集成", "seere  {e}  설정 → seere 연동"),
                };
                cx.notify();
            });
        })
        .detach();
    }
    pub fn notify_seere(&self, index: usize, cx: &mut Context<Self>) {
        let file = &self.tabs[index].file;
        let Some(path) = file.path().filter(|p| supported(p)).map(Path::to_owned) else {
            return;
        };
        let sha256 = fingerprint(file);
        cx.background_spawn(async move {
            let _ = bridge::send(Peer::Nisaba, None, Request::Saved { path, sha256 });
        })
        .detach();
    }

    pub fn listen_seere(&mut self, win: &Window, cx: &mut Context<Self>) {
        // Detached renderers also observe the primary editor. Its last
        // rendering window can therefore be the very destination we need
        // to inspect. Always receive on the actual primary window.
        let main = win
            .window_handle()
            .downcast::<Editor>()
            .expect("primary editor window");
        let server = match bridge::Server::start(Peer::Nisaba) {
            Ok(server) => server,
            Err(e) => {
                self.notice = trf!(
                    "{}　seere からの受信を開始できません（{e}）",
                    "{}  Cannot receive requests from seere ({e})",
                    "{}　无法开始接收 seere 的请求（{e}）",
                    "{}  seere 요청 수신을 시작할 수 없습니다({e})",
                    self.notice
                );
                return;
            }
        };
        cx.spawn(async move |this, cx| {
            while this.upgrade().is_some() {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                let Some(message) = server.poll() else {
                    continue;
                };
                let _ = this.update(cx, |s, cx| {
                    s.notice = tr!(
                        "seere から受信中 ・ 原本と位置を確認しています…",
                        "Receiving from seere · Checking file and position…",
                        "正在从 seere 接收 · 正在检查原文件和位置…",
                        "seere에서 수신 중 · 원본 파일 및 위치 확인 중…"
                    )
                    .into();
                    cx.notify();
                });
                let (message, tab) = cx
                    .background_spawn(async move {
                        let tab = prepare(&message.request);
                        (message, tab)
                    })
                    .await;
                let reply = main
                    .update(cx, |s, win, cx| {
                        let result =
                            tab.and_then(|tab| s.install_seere(tab, &message.request, win, cx));
                        let reply = result.unwrap_or_else(|e| Reply::Attention(e.to_string()));
                        if let Reply::Attention(msg) = &reply {
                            s.notice = msg.clone();
                        }
                        cx.notify();
                        reply
                    })
                    .unwrap_or(Reply::Ignored);
                message.reply(reply);
            }
        })
        .detach();
    }

    fn install_seere(
        &mut self,
        tab: Tab,
        req: &Request,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Reply> {
        self.ready_to_close(cx)?;
        ensure!(
            !self.macros.recording && self.confirm.is_none(),
            tr!(
                "確認・記録が終わってから再試行してください",
                "Try again after confirmation and recording finish",
                "请在确认和录制完成后重试",
                "확인과 녹화가 끝난 후 다시 시도하세요"
            )
        );
        self.remember_selection(cx);
        let pos = match req {
            Request::Open(s) => s.line.zip(s.column),
            _ => None,
        };
        let index = tab
            .file
            .path()
            .and_then(|p| self.tabs.iter().position(|t| t.file.path() == Some(p)));
        if let Some(i) = index {
            if self.tabs[i].file.document().dirty() {
                self.panel = Some(Panel::Existing(self.tabs[i].file.document().revision()));
                win.activate_window();
                return Ok(Reply::Attention(
                    tr!(
                        "nisaba の未保存の変更を確認してください",
                        "Check unsaved changes in nisaba",
                        "请检查 nisaba 中未保存的更改",
                        "nisaba에서 저장하지 않은 변경 사항을 확인하세요"
                    )
                    .into(),
                ));
            }
            if self.receive_in_window(i, Some(&tab), pos.is_some(), cx)? {
                self.notice.clear();
                return Ok(Reply::Opened {
                    existing: true,
                    positioned: pos.is_some(),
                });
            }
            self.tabs[i].compatible(&tab)?;
            if self.active == i && pos.is_some() && self.grid.missing(self.tab()) {
                self.grid = view::Grid::new(cx);
            }
            self.active = i;
            let existing = self.tab_mut();
            existing.mode = tab.mode;
            existing.linked_header = tab.linked_header;
            if pos.is_some() {
                existing.selection = tab.selection;
                existing.linked_empty = tab
                    .linked_empty
                    .map(|(_, at, d, l, c)| (existing.file.document().revision(), at, d, l, c));
            }
        } else {
            if let Some(path) = tab.file.path() {
                self.workspace.opened(path);
                self.retry.retain(|p| p != path);
            }
            self.active = self.tabs.len();
            self.tabs.push(tab);
        }
        self.grid_cursor = None;
        self.sync(cx);
        self.notice = match pos {
            Some((l, c)) => trf!(
                "seere から開きました　元の {l} 行目・{c} 列目",
                "Opened from seere · Original row {l}, column {c}",
                "已从 seere 打开　原文件第 {l} 行、第 {c} 列",
                "seere에서 열었습니다 · 원본 {l}행 {c}열"
            ),
            None if self.tab().file.path().is_none() => tr!(
                "seere の選択範囲を新規文書にコピーしました",
                "Copied the seere selection to a new document",
                "已将 seere 的选区复制到新文档",
                "seere 선택 영역을 새 문서에 복사했습니다"
            )
            .into(),
            None => tr!(
                "seere から開きました",
                "Opened from seere",
                "已从 seere 打开",
                "seere에서 열었습니다"
            )
            .into(),
        };
        self.schedule(cx);
        win.activate_window();
        self.input.update(cx, |input, cx| input.focus(win, cx));
        Ok(Reply::Opened {
            existing: index.is_some(),
            positioned: pos.is_some(),
        })
    }
}

#[cfg(test)]
mod tests;
