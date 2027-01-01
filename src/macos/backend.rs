//! Synchronous document operations for the AppKit main thread. No UI objects
//! cross the ABI. IDs are local to this process and never reused.
use crate::bridge::instance;
#[path = "services.rs"]
mod services;
#[path = "sharing.rs"]
mod sharing;
use crate::rows::RowCache;
use anyhow::{Context, Result, bail, ensure};
use nisaba::{
    codec::{Charset, Codec},
    delimited,
    document::Document,
    i18n,
    journal::Journal,
    json, macros, markdown, recovery,
    storage::{FileSession, StreamReader},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    ffi::{CStr, CString, c_char},
    ops::Range,
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, mpsc},
};

#[derive(Default, Deserialize)]
#[serde(default)]
struct Request {
    op: String,
    id: u64,
    revision: u64,
    path: String,
    encoding: String,
    text: String,
    mode: String,
    action: String,
    start: usize,
    end: usize,
    row: usize,
    column: usize,
    count: usize,
    flag: bool,
    paths: Vec<PathBuf>,
    tabs: Vec<Value>,
    data: Value,
    simple: bool,
    span: Option<[usize; 2]>,
    header: usize,
    name: String,
    keys: Vec<String>,
    ids: Vec<u64>,
    options: nisaba::search::Options,
}

const NORMAL: u64 = 8 * 1024 * 1024;
const PAGE: usize = 512 * 1024;

fn codec(name: &str) -> Result<Codec> {
    let charset = match name {
        "UTF-8" | "UTF-8 BOM" | "" => Charset::Utf8,
        "UTF-16LE" => Charset::Utf16Le,
        "UTF-16BE" => Charset::Utf16Be,
        "CP932" => Charset::Cp932,
        "EUC-JP" => Charset::EucJp,
        "ISO-2022-JP" => Charset::Iso2022Jp,
        _ => bail!("Unsupported encoding"),
    };
    Ok(Codec {
        charset,
        bom: matches!(name, "UTF-8 BOM" | "UTF-16LE" | "UTF-16BE"),
    })
}

fn dialect(name: &str) -> Result<json::Dialect> {
    Ok(match name {
        "json" => json::Dialect::Json,
        "jsonc" => json::Dialect::Jsonc,
        "jsonl" => json::Dialect::Jsonl,
        "ndjson" => json::Dialect::Ndjson,
        _ => bail!("Unknown JSON dialect"),
    })
}

fn delimiter(mode: &str) -> Result<char> {
    match mode {
        "csv" => Ok(','),
        "tsv" => Ok('\t'),
        _ => bail!("Expected CSV or TSV"),
    }
}

struct Measures {
    key: (u64, Range<usize>, usize, Codec),
    text: String,
    metrics: crate::metrics::Metrics,
    line: usize,
}
struct Session {
    measures: Option<Measures>,
    file: FileSession,
    reader: Option<StreamReader>,
    page: Range<usize>,
    table_format: Option<(String, bool)>,
    skip: usize,
    cache: RowCache,
    table: Option<delimited::RowIndex<'static>>,
}

impl Session {
    fn new(file: FileSession) -> Self {
        let mut s = Self {
            file,
            reader: None,
            measures: None,
            page: 0..0,
            table_format: None,
            skip: 0,
            cache: RowCache::default(),
            table: None,
        };
        s.show(0);
        s
    }
    fn open(q: &Request) -> Result<Self> {
        let path = Path::new(&q.path);
        crate::destination::check_destination(path)?;
        let meta = path.metadata()?;
        ensure!(
            meta.is_file() && meta.len() <= nisaba::stream::MAX_BYTES,
            "Expected a regular file up to 1 GiB"
        );
        if meta.len() > NORMAL {
            ensure!(
                q.encoding.is_empty() || q.encoding == "UTF-8",
                "Large files require UTF-8"
            );
            let (file, reader) = FileSession::start_stream(path)?;
            let mut s = Self::new(file);
            s.reader = Some(reader);
            Ok(s)
        } else {
            let choice = if q.encoding.is_empty() {
                None
            } else {
                Some(codec(&q.encoding)?)
            };
            Ok(Self::new(FileSession::open(path, choice)?))
        }
    }
    fn show(&mut self, at: usize) {
        let buf = self.file.document().buffer();
        let boundary = |at: usize| {
            let mut i = at.min(buf.len());
            while !buf.is_char_boundary(i) {
                i -= 1;
            }
            if i > 0 && buf.byte(i - 1) == Some(b'\r') && buf.byte(i) == Some(b'\n') {
                i -= 1;
            }
            i
        };
        self.page = if self.file.is_streamed() {
            let start = boundary(at);
            start..boundary(start.saturating_add(PAGE))
        } else {
            0..buf.len()
        };
        self.table = None;
    }
    fn visible(&self) -> Result<String> {
        Ok(self
            .file
            .document()
            .buffer()
            .slice(self.page.clone())?
            .text())
    }
    fn info(&self, full: bool) -> Result<Value> {
        let doc = self.file.document();
        let mut out = json!({
            "path": self.file.path(), "dirty": doc.dirty(), "revision":doc.revision().sequence(),
            "encoding":self.file.codec().charset.name(), "bom":self.file.codec().bom,
            "undo":doc.history_cursor(false).is_some(), "redo":doc.history_cursor(true).is_some(),
            "bytes":doc.buffer().len(), "lines":doc.buffer().line_breaks()+1,
            "complete":doc.complete(), "stream":self.file.stream_progress(),
            "start":self.page.start, "end":self.page.end
        });
        if full {
            out["text"] = self.visible()?.into();
        }
        Ok(out)
    }
    fn focus(&mut self, range: Range<usize>) -> Result<()> {
        ensure!(
            range.start <= range.end && range.end <= self.file.document().buffer().len(),
            "Invalid selection"
        );
        if range.start < self.page.start || range.end > self.page.end {
            self.show(range.start.saturating_sub(PAGE / 4));
            self.page.end = self.page.end.max(range.end);
        }
        Ok(())
    }
    fn change(&mut self, range: Range<usize>, value: &str) -> Result<()> {
        ensure!(
            range.start <= range.end && range.end <= self.page.len(),
            "Invalid edit range"
        );
        let start = self.page.start;
        self.file
            .document_mut()
            .replace(start + range.start..start + range.end, value)?;
        self.cache.invalidate(start + range.start);
        self.page.end = self.page.end - range.len() + value.len();
        self.table = None;
        Ok(())
    }
    fn dispatch(&mut self, q: &Request) -> Result<Value> {
        let doc = self.file.document();
        ensure!(
            q.revision == doc.revision().sequence(),
            "Document changed. Refresh the view."
        );
        let mut cursor = None;
        let mut selection = None;
        match q.op.as_str() {
            "read" => return self.info(true),
            "metrics" => {
                let key = (
                    q.revision,
                    self.page.clone(),
                    q.count.clamp(1, 16),
                    self.file.codec(),
                );
                if self.measures.as_ref().is_none_or(|m| m.key != key) {
                    let text = self.visible()?;
                    let metrics =
                        crate::metrics::Metrics::with_tabs(&text, key.3, macros::Tabs::new(key.2));
                    let line = doc.buffer().slice(0..self.page.start)?.line_breaks();
                    self.measures = Some(Measures {
                        key,
                        text,
                        metrics,
                        line,
                    });
                }
                let m = self.measures.as_ref().unwrap();
                let metrics = &m.metrics;
                let text = &m.text;
                ensure!(text.get(q.start..q.end).is_some(), "Selection changed");
                let count = if q.start == q.end {
                    metrics.total()
                } else {
                    metrics.count(text, q.start..q.end)
                };
                let line = metrics.line(q.start);
                let line_start = metrics.range(line).start;
                if q.action == "ruler" {
                    let positions: Vec<usize> = serde_json::from_value(q.data.clone())?;
                    let end = metrics.range(line).end;
                    ensure!(positions.len() <= 512, "Ruler too wide");
                    let labels = positions
                        .into_iter()
                        .map(|p| {
                            if p < line_start || p > end || !text.is_char_boundary(p) {
                                None
                            } else if q.flag {
                                metrics.count(text, line_start..p).bytes.map(|n| n + 1)
                            } else {
                                Some(metrics.column(text, p) + 1)
                            }
                        })
                        .collect::<Vec<_>>();
                    return Ok(json!({"labels":labels}));
                }
                let encoded = metrics.count(text, line_start..q.start);
                let lines = (q.row..metrics.len().min(q.row.saturating_add(q.column.min(1024))))
                    .map(|i| {
                        let c = metrics.count(text, metrics.range(i));
                        json!([c.chars, c.bytes])
                    })
                    .collect::<Vec<_>>();
                return Ok(
                    json!({"line":m.line+line+1,"column":metrics.column(text,q.start)+1,
                    "byteColumn":encoded.bytes.map(|v|v+1),"chars":count.chars,"encoded":count.bytes,
                    "ending":metrics.ending(),"base":m.line,"counts":lines}),
                );
            }
            "rectangle" => {
                use unicode_segmentation::UnicodeSegmentation;
                let text = self.visible()?;
                let lines = text.get(q.start..q.end).context("Invalid rectangle")?;
                let tabs = macros::Tabs::new(q.count);
                let left = q.column.min(q.row);
                let right = q.column.max(q.row);
                ensure!(right <= 1_000_000, "Column out of range");
                let mut ranges = Vec::new();
                let mut start = q.start;
                let mut iter = lines.split_inclusive(['\n', '\r']).peekable();
                loop {
                    let line = iter.next().unwrap_or_default();
                    let content = line.trim_end_matches(['\n', '\r']);
                    let mut a = start;
                    let (mut b, mut before, mut after, mut col) = (start, 0, 0, 0);
                    for (i, g) in content.grapheme_indices(true) {
                        let next = tabs.advance(col, g);
                        if next <= left {
                            a = start + i + g.len();
                        } else if col < left && g == "\t" {
                            before = left - col;
                        }
                        if col < right {
                            b = start + i + g.len();
                            if next > right && g == "\t" {
                                after = next - right;
                            }
                        }
                        col = next;
                        if col >= right {
                            break;
                        }
                    }
                    ranges.push([a, b, before, after, left.saturating_sub(col)]);
                    start += line.len();
                    if line.ends_with('\r') && iter.peek() == Some(&"\n") {
                        iter.next();
                        start += 1;
                    }
                    if iter.peek().is_none() {
                        if line.ends_with(['\r', '\n']) {
                            ranges.push([start, start, 0, 0, left]);
                        }
                        break;
                    }
                }
                return Ok(json!({"ranges":ranges}));
            }
            "multi" => {
                use crate::multi::*;
                let text = self.visible()?;
                let ranges: Vec<Vec<usize>> = serde_json::from_value(q.data.clone())?;
                ensure!(
                    ranges
                        .iter()
                        .all(|r| matches!(r.len(), 2 | 5) && text.get(r[0]..r[1]).is_some()),
                    "Invalid selections"
                );
                ensure!(
                    ranges
                        .iter()
                        .map(|r| r.get(4).copied().unwrap_or(0))
                        .try_fold(0usize, usize::checked_add)
                        .is_some_and(|sum| sum <= 16 * 1024 * 1024),
                    "Rectangle too large"
                );
                let spans = normalize(
                    ranges
                        .into_iter()
                        .map(|r| {
                            let mut span = Span::new(r[0], r[1]);
                            if r.len() == 5 {
                                span.before = r[2];
                                span.after = r[3];
                                span.pad = r[4];
                                span.tabs = macros::Tabs::new(q.count);
                            }
                            span
                        })
                        .collect(),
                );
                ensure!(!spans.is_empty(), "No selection");
                if q.action == "copy" {
                    return Ok(json!({"text":copy(&text,&spans,&q.name)}));
                }
                let (next, carets) = match q.action.as_str() {
                    "back" | "forward" => erase(&text, &spans, q.action == "forward"),
                    _ => {
                        let lines = split_paste(&q.text);
                        if q.action == "paste" && lines.len() == spans.len() {
                            replace(&text, &spans, &lines)
                        } else {
                            if q.action == "paste" && lines.len() != 1 && !q.flag {
                                return Ok(json!({"confirm":true}));
                            }
                            ensure!(
                                q.text.len().saturating_mul(spans.len()) <= 64 * 1024 * 1024,
                                "Paste too large"
                            );
                            replace(&text, &spans, &[&q.text])
                        }
                    }
                };
                self.change(0..text.len(), &next)?;
                let mut out = self.info(true)?;
                out["carets"] = json!(carets.iter().map(|c| c.head).collect::<Vec<_>>());
                return Ok(out);
            }
            "marks" => {
                return Ok(
                    json!({"marks":markdown::syntax::marks(&self.visible()?).into_iter().map(|m|
                    json!([m.range.start,m.range.end,format!("{:?}",m.ink),m.hide])).collect::<Vec<_>>() }),
                );
            }
            "edit" => {
                self.change(q.start..q.end, &q.text)?;
                return self.info(false);
            }
            "save" => {
                if q.path.is_empty() {
                    self.file.save()?;
                } else {
                    let encoding = if q.encoding.is_empty() {
                        self.file.codec()
                    } else {
                        codec(&q.encoding)?
                    };
                    crate::destination::check_destination(Path::new(&q.path))?;
                    self.file.save_as_new(Path::new(&q.path), encoding)?;
                }
                return self.info(false);
            }
            "undo" | "redo" => {
                let redo = q.op == "redo";
                let at = doc.history_cursor(redo).context("No history")?;
                if redo {
                    self.file.document_mut().redo();
                } else {
                    self.file.document_mut().undo();
                }
                let from = if !self.page.contains(&at) {
                    at.saturating_sub(PAGE / 2)
                } else {
                    self.page.start
                };
                self.cache.invalidate(0);
                self.show(from);
                cursor = Some(at - self.page.start);
            }
            "page" => {
                let at = match q.action.as_str() {
                    "previous" => self.page.start.saturating_sub(PAGE),
                    "next" => self.page.end,
                    "restore" => q.start.min(doc.buffer().len().saturating_sub(1)),
                    "scrollNext" => self.page.end.saturating_sub(32768),
                    "scrollPrev" => self.page.start.saturating_sub(PAGE - 32768),
                    "last" => doc.buffer().len().saturating_sub(PAGE),
                    _ => 0,
                };
                let end = self.page.start;
                self.show(at);
                if q.action == "previous" && end > 0 {
                    self.page.end = end;
                }
            }
            "line" => {
                let at = doc
                    .buffer()
                    .line_start(q.row)
                    .context("Line outside document")?;
                if !self.page.contains(&at) {
                    self.show(at.saturating_sub(PAGE / 4));
                }
                cursor = Some(at - self.page.start);
            }
            "load" => {
                if !doc.complete() {
                    if self.reader.is_none() {
                        self.reader = Some(self.file.resume_reader()?);
                    }
                    let mut reader = self.reader.take().unwrap();
                    let chunk = reader.next_chunk()?;
                    self.file.append(chunk)?;
                    self.reader = Some(reader);
                    if self.file.document().complete() {
                        self.reader = None;
                    }
                }
                return self.info(false);
            }
            "table" => {
                let delimiter = delimiter(&q.mode)?;
                let at = self.page.start;
                let (base, state) = self.cache.nearest(at, delimiter as u8, q.flag);
                let (state, points) =
                    state.scan(base, &doc.buffer().slice(base..at)?, delimiter as u8);
                self.cache.extend(points);
                let text = self.visible()?;
                let eof = doc.complete() && self.page.end == doc.buffer().len();
                let aligned = state.aligned(&text, delimiter as u8, eof)?;
                self.skip = aligned.skip;
                let index = delimited::index_prefix(&text[self.skip..], delimiter, q.flag, eof)
                    .into_owned();
                let meta = json!({"rows":index.len(),"columns":index.width,"base":aligned.count,
                    "issue":index.issue.as_ref().map(|e|e.line+aligned.physical)});
                self.table_format = Some((q.mode.clone(), q.flag));
                self.table = Some(index);
                return Ok(meta);
            }
            "coordinates" => {
                let t = self.table.as_ref().context("Refresh table")?;
                let (row, column) = t
                    .cell_at(q.start.saturating_sub(self.skip))
                    .context("Not in table")?;
                return Ok(json!({"row":row,"column":column}));
            }
            "row" => {
                let t = self.table.as_ref().context("Refresh table")?;
                let cells = t
                    .cells(q.row, q.column..q.column.saturating_add(q.count.min(128)))
                    .context("Invalid row")?;
                return Ok(
                    json!({"cells":cells.into_iter().map(|c|json!([c.value,c.range.start+self.skip,c.range.end+self.skip])).collect::<Vec<_>>()}),
                );
            }
            "cell" => {
                let (range, value) = self
                    .table
                    .as_ref()
                    .context("Refresh table")?
                    .replacement(q.row, q.column, &q.text)?;
                let range = range.start + self.skip..range.end + self.skip;
                let absolute = self.page.start + range.start;
                let before = doc.buffer();
                let mut value = value;
                if value.is_empty()
                    && !range.is_empty()
                    && absolute > 0
                    && before.byte(absolute - 1) == Some(b'\r')
                    && before.byte(self.page.start + range.end) == Some(b'\n')
                {
                    ensure!(!q.simple, "Cannot merge CR and LF");
                    value = "\"\"".into();
                }
                cursor = Some(range.start + value.len());
                self.change(range, &value)?;
            }
            "position" => {
                let len = doc.buffer().len();
                ensure!(
                    q.start <= q.end && q.end <= len && q.end - q.start <= NORMAL as usize,
                    "Invalid match"
                );
                self.focus(q.start..q.end)?;
                cursor = Some(q.start - self.page.start);
                selection = Some(q.end - self.page.start);
            }
            "recordAt" => {
                return Ok(
                    json!({"row":macros::record_at(&self.visible()?,delimiter(&q.mode)?,q.start)?}),
                );
            }
            "copyTable" => {
                let text = self.visible()?;
                let sep = delimiter(&q.mode)?;
                let result = if q.flag {
                    markdown::paste::copy_table_source(&text, q.start, sep)?
                } else {
                    markdown::paste::copy_table(&text, q.start, sep)?
                };
                return Ok(json!({"text":result}));
            }
            "json" | "value" | "format" => {
                ensure!(!self.file.is_streamed(), "Large file");
                let text = doc.text();
                let kind = dialect(&q.mode)?;
                if q.op == "format" {
                    let formatted = json::format_document(&text, kind, q.flag, q.count)?;
                    self.change(0..text.len(), &formatted)?;
                } else {
                    let analysis = json::analyze(&text, kind);
                    if q.op == "json" {
                        let nodes: Vec<_> = analysis
                            .nodes
                            .iter()
                            .map(|n| {
                                let scalar =
                                    !matches!(n.kind, json::Kind::Object | json::Kind::Array);
                                json!([
                                    n.depth,
                                    n.key,
                                    n.path,
                                    n.range.start,
                                    n.range.end,
                                    scalar,
                                    if scalar {
                                        text[n.range.clone()].chars().take(200).collect::<String>()
                                    } else {
                                        format!("{:?}", n.kind)
                                    },
                                    n.key_range.as_ref().map(|r| r.start)
                                ])
                            })
                            .collect();
                        return Ok(
                            json!({"nodes":nodes,"issues":analysis.issues.iter().map(|issue|json!({"start":issue.range.start,"end":issue.range.end,"message":issue.message})).collect::<Vec<_>>(),"issue":analysis.issues.first().map(|i|format!("{}:{}  {}",i.line,i.column,i.message))}),
                        );
                    }
                    let node = analysis.nodes.get(q.row).context("Node missing")?;
                    let (range, value) = json::replace_value(&text, node, &q.text, kind, q.flag)?;
                    cursor = Some(range.start + value.len());
                    self.change(range, &value)?;
                }
            }
            "markdown" => {
                ensure!(!self.file.is_streamed(), "Large file");
                return Ok(json!({"blocks":blocks(&doc.text())}));
            }
            "task" => {
                let (range, value) = markdown::toggle_task(&self.visible()?, q.start)?;
                cursor = Some(range.end);
                self.change(range, &value)?;
            }
            "markup" => {
                use markdown::edit::{self, Action::*};
                let action = match q.action.as_str() {
                    "heading" => Heading,
                    "bold" => Bold,
                    "italic" => Italic,
                    "task" => Task,
                    "code" => Code,
                    "link" => Link,
                    "image" => Image,
                    "enter" => Enter,
                    "strike" => Strike,
                    "indent" => Indent,
                    "outdent" => Outdent,
                    _ => bail!("Unknown command"),
                };
                let patch = edit::change(
                    &self.visible()?,
                    q.start,
                    q.end,
                    action,
                    if q.flag { "\r\n" } else { "\n" },
                )?
                .context("No edit")?;
                cursor = Some(patch.head.min(patch.anchor));
                selection = Some(patch.head.max(patch.anchor));
                self.change(patch.range, &patch.value)?;
            }
            "pasteTable" => {
                let data = markdown::paste::convert(
                    &q.text,
                    delimiter(&q.mode)?,
                    q.flag,
                    match q.action.as_str() {
                        "left" => markdown::paste::Align::Left,
                        "center" => markdown::paste::Align::Center,
                        "right" => markdown::paste::Align::Right,
                        _ => Default::default(),
                    },
                    q.simple,
                )?;
                cursor = Some(q.start + data.markdown.len());
                self.change(q.start..q.end, &data.markdown)?;
            }
            _ => bail!("Unsupported operation"),
        }
        let mut out = self.info(true)?;
        out["cursor"] = cursor.into();
        out["selection"] = selection.into();
        Ok(out)
    }
}

fn blocks(text: &str) -> Vec<Value> {
    use markdown::render::{self, Kind::*};
    render::blocks(text).into_iter().map(|b|{
        let mut block=json!({"text":b.text,"depth":b.depth,"start":b.range.start,"end":b.range.end,
            "spans":b.spans.iter().map(|s|json!([s.range.start,s.range.end,format!("{:?}",s.style)])).collect::<Vec<_>>()});
        let kind=match b.kind {
            Heading(level)=>{block["level"]=level.into();"heading"}
            Item(prefix)|Footnote(prefix)=>{block["prefix"]=prefix.into();"list"}
            Task{done,at}=>{block["done"]=done.into();block["at"]=at.into();"task"}
            Code(_)|Metadata=>"code", Rule=>"rule", Quote=>"quote",
            Table{header,..}=>{block["header"]=header.into();"table"}
            Paragraph=>"paragraph",
        };
        block["kind"]=kind.into();
        block
    }).collect()
}

#[derive(Default)]
struct Backend {
    next: u64,
    target: Option<(PathBuf, crate::file_ops::Target)>,
    services: services::Services,
    sharing: sharing::Sharing,
    files: BTreeMap<u64, Session>,
    journal: Option<Journal>,
    instance: Option<instance::Instance>,
    inbox: Option<mpsc::Receiver<Vec<PathBuf>>>,
}

impl Backend {
    fn add(&mut self, session: Session) -> Result<Value> {
        let mut out = session.info(true)?;
        let text = out["text"].as_str().unwrap();
        let mut end = text.len().min(65536);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        out["delimiter"] = delimited::detect_delimiter(
            &text[..end],
            end == text.len() && session.file.document().complete(),
        )
        .map(|c| if c == ',' { "csv" } else { "tsv" })
        .into();
        self.next += 1;
        out["id"] = self.next.into();
        self.files.insert(self.next, session);
        Ok(out)
    }
    fn call(&mut self, q: Request) -> Result<Value> {
        // Every window owns a viewport, while revisions and undo belong to the file.
        if let Some(session) = self.files.get_mut(&q.id) {
            if q.op == "sync" {
                session.show(q.span.map_or(0, |span| span[0]));
                return session.info(true);
            }
            if let Some([start, end]) = q.span
                && session.page != (start..end)
            {
                let buffer = session.file.document().buffer();
                ensure!(
                    start <= end
                        && end <= buffer.len()
                        && buffer.is_char_boundary(start)
                        && buffer.is_char_boundary(end),
                    "View changed"
                );
                session.page = start..end;
                session.table = None;
            }
            if matches!(q.op.as_str(), "row" | "cell" | "coordinates")
                && (session.table.is_none()
                    || session.table_format.as_ref() != Some(&(q.mode.clone(), q.simple)))
            {
                session.dispatch(&Request {
                    op: "table".into(),
                    revision: q.revision,
                    mode: q.mode.clone(),
                    flag: q.simple,
                    ..Default::default()
                })?;
            }
        }
        match q.op.as_str() {
            "library" | "keys" | "macro" | "search" | "results" | "result" | "replaceMatches"
            | "play" | "played" | "stop" => self.service(q),
            "listen" | "receive" | "send" | "sent" | "notify" | "validateSeere" | "answer" => {
                self.share(q)
            }
            "language" => {
                i18n::set_language(i18n::Language::from_locale(&q.text));
                Ok(json!({}))
            }
            "instance" => {
                let (tx, rx) = mpsc::sync_channel(64);
                match instance::start(Path::new(&q.path), &q.paths, move |paths| {
                    tx.try_send(paths).is_ok()
                })? {
                    instance::Start::Forwarded => return Ok(json!({"forwarded":true})),
                    instance::Start::Primary(guard) => {
                        self.instance = Some(guard);
                        self.inbox = Some(rx);
                    }
                    instance::Start::Unavailable(error) => {
                        return Ok(json!({"warning":error.to_string()}));
                    }
                }
                Ok(json!({}))
            }
            "poll" => Ok(json!({"paths":self.inbox.as_ref().and_then(|rx|rx.try_recv().ok())})),
            "restore" => {
                let journal = Journal::open(Path::new(&q.path))?;
                let mut tabs = Vec::new();
                let mut damaged = 0;
                let mut active = 0;
                if let Some(saved) = journal.load()? {
                    damaged = saved.damaged;
                    active = saved.active;
                    for row in saved.tabs {
                        match recovery::restore(row["document"].clone()) {
                            Ok(restored) => {
                                if restored.rescued && restored.changed {
                                    journal.preserve(&serde_json::to_vec(&row)?);
                                }
                                tabs.push(json!({"file":self.add(Session::new(restored.file))?,"view":row["view"],"rescued":restored.rescued}));
                            }
                            Err(_) => {
                                journal.preserve(&serde_json::to_vec(&row)?);
                                damaged += 1;
                            }
                        }
                    }
                }
                self.journal = Some(journal);
                Ok(json!({"tabs":tabs,"damaged":damaged,"active":active}))
            }
            "checkpoint" => {
                let journal = self.journal.as_ref().context("Recovery unavailable")?;
                let mut rows = vec![];
                for view in q.tabs {
                    let file = &self
                        .files
                        .get(&view["id"].as_u64().context("Missing id")?)
                        .context("Missing document")?
                        .file;
                    rows.push(
                        json!({"document":recovery::Snapshot::capture(file).encode()?,"view":view}),
                    );
                }
                if rows.is_empty() {
                    journal.clear()?;
                } else {
                    journal.write(q.row, q.flag, &rows)?;
                }
                Ok(json!({}))
            }
            "close" => {
                self.services.clear(q.id);
                self.files.remove(&q.id);
                Ok(json!({}))
            }
            "new" => self.add(Session::new(FileSession::draft(
                Document::new(""),
                codec(&q.encoding)?,
            ))),
            "open" => self.add(Session::open(&q)?),
            "inspect" => {
                let path = PathBuf::from(&q.path);
                let target = crate::file_ops::Target::inspect(&path, q.flag)?;
                self.target = Some((path, target));
                Ok(json!({}))
            }
            "filesystem" => {
                use crate::file_ops::Operation::*;
                let path = Path::new(&q.path);
                crate::destination::check_destination(path)?;
                let op = match q.action.as_str() {
                    "new" => NewFile,
                    "folder" => NewFolder,
                    "rename" => Rename,
                    "copy" => Duplicate,
                    "trash" => Trash,
                    _ => bail!("Invalid operation"),
                };
                let (checked, target) = self.target.take().context("Select the item again")?;
                ensure!(checked == path, "Target changed");
                if let Some(next) = target.destination(op, &q.name)? {
                    crate::destination::check_destination(&next)?;
                }
                if op == Trash {
                    ensure!(
                        !self
                            .files
                            .values()
                            .any(|s| s.file.path().is_some_and(|p| p.starts_with(path))),
                        "Close open documents before moving them to Trash"
                    );
                }
                let dest = target.execute(op, &q.name)?;
                if op == Rename
                    && let Some(ref next) = dest
                {
                    for s in self.files.values_mut() {
                        s.file.follow_rename(path, next);
                    }
                }
                Ok(json!({"path":dest}))
            }
            _ => self
                .files
                .get_mut(&q.id)
                .context("Closed document")?
                .dispatch(&q),
        }
    }
}

thread_local! {static CORE:RefCell<Backend>=RefCell::new(Backend::default());}

// SAFETY: Swift passes a NUL-terminated UTF-8 request for this call only.
// Return owned JSON even for errors, never unwind through the Swift runtime.
#[unsafe(no_mangle)]
unsafe extern "C" fn nisaba_request(input: *const c_char) -> *mut c_char {
    let response = std::panic::catch_unwind(|| -> Result<Value> {
        let data = unsafe { CStr::from_ptr(input) }.to_bytes();
        let q = serde_json::from_slice(data)?;
        CORE.with(|core| core.borrow_mut().call(q))
    });
    let body = match response {
        Ok(Ok(out)) => out,
        Ok(Err(e)) => json!({"error":format!("{e:#}")}),
        Err(_) => json!({"error":"Document operation failed"}),
    };
    CString::new(body.to_string()).unwrap().into_raw()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn nisaba_free(ptr: *mut c_char) {
    // SAFETY: each result from nisaba_request is returned once by the caller.
    drop(unsafe { CString::from_raw(ptr) });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(core: &mut Backend, payload: Value) -> Result<Value> {
        core.call(serde_json::from_value(payload)?)
    }

    #[test]
    fn rejects_stale_and_partial_unicode_edits() -> Result<()> {
        let mut core = Backend::default();
        let first = send(&mut core, json!({"op":"new"}))?;
        let id = &first["id"];
        let state = send(&mut core, json!({"op":"edit","id":id,"text":"🥐東京"}))?;
        assert!(send(&mut core, json!({"op":"edit","id":id,"text":"stale"})).is_err());
        let revision = &state["revision"];
        assert!(
            send(
                &mut core,
                json!({"op":"edit","id":id,"revision":revision,"start":1,"end":4})
            )
            .is_err()
        );
        let current = send(&mut core, json!({"op":"read","id":id,"revision":revision}))?;
        assert_eq!(current["text"], "🥐東京");
        Ok(())
    }

    #[test]
    fn recovery_preserves_unsaved_content_and_tab_state() -> Result<()> {
        let root = tempfile::tempdir()?;
        let restore = json!({"op":"restore","path":root.path()});
        let mut core = Backend::default();
        send(&mut core, restore.clone())?;
        let first = send(&mut core, json!({"op":"new"}))?;
        let second = send(&mut core, json!({"op":"new","encoding":"CP932"}))?;
        send(
            &mut core,
            json!({"op":"edit","id":second["id"],"text":"未保存"}),
        )?;
        send(
            &mut core,
            json!({"op":"checkpoint","row":1,"tabs":[{"id":first["id"]},
            {"id":second["id"],"mode":"markdown","layout":1,"offset":3}]}),
        )?;
        drop(core);
        let mut core = Backend::default();
        let state = send(&mut core, restore)?;
        assert_eq!(state["active"], 1);
        assert_eq!(state["tabs"][1]["file"]["text"], "未保存");
        assert_eq!(state["tabs"][1]["file"]["encoding"], "CP932");
        assert_eq!(state["tabs"][1]["view"]["offset"], 3);
        Ok(())
    }

    #[test]
    fn streamed_pages_round_trip_across_crlf_and_unicode() -> Result<()> {
        let root = tempfile::tempdir()?;
        let file = root.path().join("large.txt");
        let source = "x".repeat(PAGE - 1) + "\r\n" + &"日本語\r\n".repeat(740000);
        std::fs::write(&file, &source)?;
        let mut s = Session::open(&Request {
            path: file.to_string_lossy().into_owned(),
            ..Default::default()
        })?;
        assert!(!s.file.document().complete());
        let mut request = Request {
            op: "load".into(),
            ..Default::default()
        };
        while !s.file.document().complete() {
            request.revision = s.file.document().revision().sequence();
            s.dispatch(&request)?;
        }
        s.show(0);
        assert_eq!(s.page.end, PAGE - 1);
        let mut text = String::new();
        loop {
            text.push_str(&s.visible()?);
            if s.page.end == source.len() {
                break;
            }
            s.show(s.page.end);
        }
        assert_eq!(text.len(), source.len());
        assert!(text == source);
        Ok(())
    }
}
