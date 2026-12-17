//! Synthetic V3/V5 probe. No user files, disk I/O in the measured operations,
//! rendering or decoding. Each engine keeps the original Arc<str> alive.
//!
//! cargo run --release --example measure -- [MB] [all|piece|rope|index] [both|tsv|json]
//! Run one engine and shape per process for comparable Linux resident sizes.
use anyhow::{Result, ensure};
use nisaba::{buffer::Buffer, delimited};
use ropey::Rope;
use std::{hint::black_box, ops::Range, sync::Arc, time::Instant};

const BLOCK: usize = 250;
const HEAD: usize = 7;
const EDITS: usize = 1_000;
const READS: usize = 10_000;
const VIEW: usize = 150;
const INSERT: &str = "追";
const REPLACE: &str = "稲";

// Both fixtures have 麦 at byte 7 + n * 250. This gives valid, identical
// byte coordinates without walking the huge JSON line to generate each edit.
fn fixture(shape: &str, bytes: usize) -> Arc<str> {
    let title = "麦".repeat(64);
    let text = if shape == "tsv" {
        let record = |eol: &str| {
            let mut r = format!("00123\t\"{title}");
            let tail = format!("\"\t\t12500\t{eol}");
            r.push_str(&" ".repeat(BLOCK - r.len() - tail.len()));
            r.push_str(&tail);
            r
        };
        (record("\r\n") + &record("\n")).repeat(bytes / (2 * BLOCK))
    } else {
        let mut s = String::with_capacity(bytes);
        s.push_str("{\"id\":\"");
        let block = format!("{title}{}", " ".repeat(BLOCK - title.len()));
        for _ in 0..bytes / BLOCK - 1 {
            s.push_str(&block);
        }
        s.push_str(&block[..BLOCK - HEAD - 2]);
        s.push_str("\"}");
        s
    };
    assert_eq!(text.len(), bytes);
    Arc::from(text)
}

fn rss_kib() -> String {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|line| line.starts_with("VmRSS:"))?
                .split_whitespace()
                .nth(1)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "n/a".to_owned())
}

// These adapters operate on the same absolute UTF-8 byte ranges. Ropey's
// character index conversions are part of its edit time.
trait Snapshot: Clone {
    fn build(source: &Arc<str>) -> Self;
    fn replace(&mut self, span: Range<usize>, value: &str) -> Result<()>;
    fn read(&self, span: Range<usize>) -> Result<String>;
    fn visit(&self, f: impl FnMut(&str));
}

impl Snapshot for Buffer {
    fn build(source: &Arc<str>) -> Self {
        Buffer::from(source.clone())
    }
    fn replace(&mut self, span: Range<usize>, value: &str) -> Result<()> {
        *self = Buffer::replace(self, span, value)?;
        Ok(())
    }
    fn read(&self, span: Range<usize>) -> Result<String> {
        Ok(self.slice(span)?.text())
    }
    fn visit(&self, mut f: impl FnMut(&str)) {
        Buffer::visit(self, &mut f);
    }
}

impl Snapshot for Rope {
    fn build(source: &Arc<str>) -> Self {
        Rope::from_str(source)
    }
    fn replace(&mut self, span: Range<usize>, value: &str) -> Result<()> {
        let start = self.byte_to_char(span.start);
        if !span.is_empty() {
            self.remove(start..self.byte_to_char(span.end));
        }
        self.insert(start, value);
        Ok(())
    }
    fn read(&self, span: Range<usize>) -> Result<String> {
        Ok(self.byte_slice(span).to_string())
    }
    fn visit(&self, f: impl FnMut(&str)) {
        self.chunks().for_each(f);
    }
}

// Verify every byte outside the timer. A sequence of slices serves as a
// reference without constructing a second full-size edited string.
fn verify(snapshot: &impl Snapshot, parts: &[&str]) {
    let mut expected = parts.iter().copied().filter(|x| !x.is_empty());
    let mut next = expected.next().unwrap();
    snapshot.visit(|mut piece| {
        while !piece.is_empty() {
            assert!(!next.is_empty(), "unexpected extra data");
            let count = piece.len().min(next.len());
            assert!(piece[..count] == next[..count], "document mismatch");
            piece = &piece[count..];
            next = &next[count..];
            if next.is_empty() {
                next = expected.next().unwrap_or_default();
            }
        }
    });
    assert!(next.is_empty(), "document truncated");
}

fn measure<T: Snapshot>(source: &Arc<str>, engine: &str) -> Result<()> {
    let base = rss_kib();
    let mut history = Vec::with_capacity(2 * EDITS);
    let t = Instant::now();
    let mut doc = T::build(source);
    let build = t.elapsed();
    let loaded = rss_kib();
    let t = Instant::now();
    for _ in 0..EDITS {
        history.push(doc.clone());
        doc.replace(HEAD..HEAD, INSERT)?;
    }
    let head = t.elapsed();
    let stride = source.len() / EDITS;
    let inserted = INSERT.repeat(EDITS);
    let t = Instant::now();
    for i in 0..EDITS {
        let at = HEAD + inserted.len() + i * stride;
        history.push(doc.clone());
        doc.replace(at..at + "麦".len(), REPLACE)?;
    }
    let scatter = t.elapsed();
    let retained = rss_kib();
    let t = Instant::now();
    for i in 0..READS {
        let at = HEAD + inserted.len() + i * 7919 % (source.len() / BLOCK) * BLOCK;
        black_box(doc.read(at..at + VIEW)?);
    }
    let view = t.elapsed();
    verify(&history[0], &[source]);
    verify(
        &history[EDITS],
        &[&source[..HEAD], &inserted, &source[HEAD..]],
    );
    let mut expected = vec![&source[..HEAD], &inserted];
    for i in 0..EDITS {
        let at = HEAD + i * stride;
        assert!(source[at..].starts_with("麦"));
        let end = (at + stride).min(source.len());
        expected.push(REPLACE);
        expected.push(&source[at + "麦".len()..end]);
    }
    verify(&doc, &expected);
    println!(
        "{engine} build_us={} head_us={} scatter_us={} view_us={} rss_kib={base}/{loaded}/{retained} bytes_verified=true",
        build.as_micros(),
        head.as_micros(),
        scatter.as_micros(),
        view.as_micros()
    );
    Ok(())
}

fn measure_index(source: &str) {
    let base = rss_kib();
    let t = Instant::now();
    let index = delimited::index(source, '\t', false);
    let build = t.elapsed();
    let loaded = rss_kib();
    assert_eq!(index.len(), source.len() / BLOCK);
    assert_eq!(index.width, 5);
    assert!(index.issue.is_none());
    let t = Instant::now();
    for i in 0..READS {
        let row = i * 7919 % index.len();
        let cells = index.cells(row, 1..3).unwrap();
        assert_eq!(cells[0].range.start, row * BLOCK + 6);
        assert!(cells[0].value.starts_with('麦') && cells[1].value.is_empty());
        black_box(cells);
    }
    let elapsed = t.elapsed();
    assert_eq!(index.row_at_line(index.len()), Some(index.len() - 1));
    println!(
        "index rows={} build_us={} two_cells_us={} rss_kib={base}/{loaded}",
        index.len(),
        build.as_micros(),
        elapsed.as_micros()
    );
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    let arg = |i: usize, default| args.get(i).map(String::as_str).unwrap_or(default);
    let mb = arg(1, "10").parse::<usize>()?;
    let engine = arg(2, "all");
    let shape = arg(3, "both");
    ensure!((1..=1_000).contains(&mb), "MB must be in 1..=1000");
    ensure!(
        matches!(engine, "piece" | "rope" | "index" | "all"),
        "expected piece, rope, index or all"
    );
    ensure!(
        matches!(shape, "tsv" | "json" | "both") && !(engine == "index" && shape == "json"),
        "index requires TSV"
    );
    for name in ["tsv", "json"] {
        if (shape != "both" && name != shape) || (engine == "index" && name == "json") {
            continue;
        }
        let source = fixture(name, mb * 1_000_000);
        println!(
            "{name} bytes={} head={EDITS} scatter={EDITS} reads={READS}",
            source.len()
        );
        if matches!(engine, "piece" | "all") {
            measure::<Buffer>(&source, "piece")?;
        }
        if matches!(engine, "rope" | "all") {
            measure::<Rope>(&source, "rope")?;
        }
        if name == "tsv" && matches!(engine, "index" | "all") {
            measure_index(&source);
        }
    }
    Ok(())
}
