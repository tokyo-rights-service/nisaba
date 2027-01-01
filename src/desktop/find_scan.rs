//! Searches run on immutable document snapshots. Only the UI thread can commit
//! a patch, after checking the source revision and the search scope.
#[cfg(not(target_os = "macos"))]
use super::Tab;
use super::{TabTitle, grep};
use anyhow::{Result, ensure};
use nisaba::search::Column;
use nisaba::{
    buffer::Buffer,
    document::Revision,
    search::{Hit, Options, Query, ReplacementBudget},
};
use std::sync::Arc;
use std::{
    ops::Range,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

pub const LIMIT: usize = 2000;
const WINDOW: usize = 8 * 1024 * 1024;

// Shared by all matches in a document. Resolve the UI language when drawn.
pub struct SearchTitle {
    number: usize,
    title: TabTitle,
    dirty: bool,
}

impl std::fmt::Display for SearchTitle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} · {}{}",
            self.number,
            self.title,
            if self.dirty { " ●" } else { "" }
        )
    }
}

#[derive(Clone)]
pub enum Row {
    Document {
        version: Revision,
        hit: Hit,
        name: Arc<SearchTitle>,
        line: usize,
        preview: String,
    },
    File(grep::Entry),
}

impl Row {
    pub fn empty_match(&self) -> bool {
        match self {
            Self::Document { hit, .. } => hit.range.is_empty(),
            Self::File(e) => e.range.is_empty(),
        }
    }
    pub fn label(&self) -> String {
        match self {
            Self::Document {
                name,
                line,
                preview,
                ..
            } => trf!(
                "{name}　{line} 行　{preview}",
                "{name}  Ln {line}  {preview}",
                "{name}　第 {line} 行　{preview}",
                "{name}　{line}행　{preview}"
            ),
            Self::File(e) => {
                let path = e.path.as_path();
                #[cfg(windows)]
                let path = dunce::simplified(path);
                trf!(
                    "{}　{} 行　{}",
                    "{}  Ln {}  {}",
                    "{}　第 {} 行　{}",
                    "{}　{}행　{}",
                    path.display(),
                    e.line,
                    e.preview
                )
            }
        }
    }
}

#[derive(Default)]
pub struct Matches {
    pub rows: Vec<Row>,
    files: Option<usize>,
    errors: Option<(usize, String)>,
    reading: bool,
    skipped: bool,
    truncated: bool,
}

impl Matches {
    pub fn partial(&self) -> bool {
        self.truncated || self.reading || self.skipped || self.errors.is_some()
    }

    // A language change should not re-run the search or discard its selection.
    pub fn detail(&self) -> String {
        let mut detail = String::new();
        if let Some(files) = self.files {
            detail = trf!("{} ファイル", "{} files", "{} 个文件", "파일 {}개", files);
            if let Some((count, error)) = &self.errors {
                detail.push_str(&trf!(
                    "　{} 件除外　{}",
                    "  {} skipped  {}",
                    "　已跳过 {} 项　{}",
                    "　{}개 제외　{}",
                    count,
                    error
                ));
            }
            if self.truncated {
                detail.insert_str(
                    0,
                    tr!(
                        "上限到達　",
                        "Limit reached  ",
                        "已达到上限　",
                        "한도 도달　"
                    ),
                );
            }
        } else {
            if self.truncated {
                detail.push_str(tr!(
                    "先頭 2,000 件のみ　",
                    "First 2,000 only  ",
                    "仅前 2,000 项　",
                    "처음 2,000개만 표시　"
                ));
            }
            if self.reading {
                detail.push_str(tr!(
                    "読み込み済みの範囲のみ　",
                    "Loaded range only  ",
                    "仅已加载的范围　",
                    "불러온 범위만 표시　"
                ));
            }
            if self.skipped {
                detail.push_str(tr!(
                    "8 MiB 超で検索できない範囲あり。範囲を選択してください",
                    "Some ranges exceed 8 MiB and were skipped. Select a range.",
                    "部分范围超过 8 MiB，已跳过。请选择范围。",
                    "8 MiB를 초과하는 범위는 검색에서 제외했습니다. 범위를 선택하세요"
                ));
            }
        }
        detail
    }
}

pub struct Snapshot {
    pub version: Revision,
    pub name: Arc<SearchTitle>,
    pub buffer: Buffer,
    pub complete: bool,
}

impl Snapshot {
    #[cfg(not(target_os = "macos"))]
    pub fn capture(tab: &Tab, number: usize, title: TabTitle) -> Self {
        Self::from_file(&tab.file, number, title)
    }
    pub fn from_file(file: &nisaba::storage::FileSession, number: usize, title: TabTitle) -> Self {
        let doc = file.document();
        Self {
            version: doc.revision(),
            buffer: doc.buffer().clone(),
            name: Arc::new(SearchTitle {
                number,
                title,
                dirty: doc.dirty(),
            }),
            complete: doc.complete(),
        }
    }
}

pub enum Source {
    Docs {
        snapshots: Vec<Snapshot>,
        selection: Option<Range<usize>>,
        column: Option<Column>,
    },
    Folder {
        path: PathBuf,
        pattern: String,
        recursive: bool,
    },
}

pub struct Job {
    pub source: Source,
    pub pattern: String,
    pub options: Options,
    pub replacement: Option<String>,
}

impl Job {
    pub fn run(self, stop: &AtomicBool) -> Result<Matches> {
        let query = Query::new(&self.pattern, self.options.clone())?;
        let mut results = Matches::default();
        match self.source {
            Source::Folder {
                path,
                pattern,
                recursive,
            } => {
                let report = grep::run(&path, &pattern, recursive, &query, LIMIT, stop)?;
                results.rows = report.entries.into_iter().map(Row::File).collect();
                results.files = Some(report.files);
                results.truncated = report.truncated;
                if report.errors > 0 {
                    results.errors = Some((report.errors, report.first_error.unwrap_or_default()));
                }
            }
            Source::Docs {
                snapshots,
                selection,
                column,
            } => {
                let mut budget = ReplacementBudget::default();
                let mut reading = false;
                let mut skipped = false;
                for doc in snapshots {
                    let span = selection.clone().unwrap_or(0..doc.buffer.len());
                    reading |= !doc.complete;
                    // Keep whole words, normalised graphemes and tabular quoting
                    // intact. Split only line-local literals at physical breaks.
                    if span.len() > WINDOW {
                        let multiline = self.pattern.contains(['\r', '\n'])
                            || (self.options.escapes
                                && (self.pattern.contains("\\n") || self.pattern.contains("\\r")));
                        if self.options.regex || multiline || column.is_some() {
                            skipped = true;
                            continue;
                        }
                    }
                    let mut start = span.start;
                    loop {
                        ensure!(
                            !stop.load(Ordering::Relaxed),
                            tr!(
                                "検索を中止しました",
                                "Search canceled",
                                "已取消搜索",
                                "검색을 취소했습니다"
                            )
                        );
                        let mut end = (start + WINDOW).min(span.end);
                        while !doc.buffer.is_char_boundary(end) {
                            end -= 1;
                        }
                        let mut text = doc.buffer.slice(start..end)?.text();
                        if end < span.end {
                            if let Some(last) = text.rfind(['\r', '\n']) {
                                text.truncate(last + 1);
                                end = start + text.len();
                                if text.ends_with('\r') && doc.buffer.byte(end) == Some(b'\n') {
                                    text.push('\n');
                                    end += 1;
                                }
                            } else {
                                skipped = true;
                                break;
                            }
                        }
                        let remaining = LIMIT + 1 - results.rows.len();
                        let hits = if let Some(col) = column {
                            query.in_column(
                                &text,
                                col,
                                self.replacement.as_deref(),
                                remaining,
                                stop,
                            )?
                        } else {
                            query.scan_window(
                                &text,
                                self.replacement.as_deref(),
                                remaining,
                                stop,
                                &mut budget,
                            )?
                        };
                        if !hits.is_empty() {
                            append_rows(&mut results.rows, &doc, start, &text, hits)?;
                        }
                        if results.rows.len() > LIMIT || end == span.end {
                            break;
                        }
                        start = end;
                    }
                    if results.rows.len() > LIMIT {
                        break;
                    }
                }
                results.truncated = results.rows.len() > LIMIT;
                results.rows.truncate(LIMIT);
                results.reading = reading;
                results.skipped = skipped;
            }
        }
        Ok(results)
    }
}

fn append_rows(
    rows: &mut Vec<Row>,
    doc: &Snapshot,
    base: usize,
    text: &str,
    hits: Vec<Hit>,
) -> Result<()> {
    let mut line = doc.buffer.slice(0..base)?.line_breaks() + 1;
    let mut from = 0;
    for mut hit in hits {
        let at = hit.range.start;
        for (i, byte) in text.as_bytes()[from..at].iter().enumerate() {
            let pos = from + i;
            if *byte == b'\n' || (*byte == b'\r' && text.as_bytes().get(pos + 1) != Some(&b'\n')) {
                line += 1;
            }
        }
        from = at;
        let preview = grep::preview(text, at);
        hit.range = base + hit.range.start..base + hit.range.end;
        rows.push(Row::Document {
            version: doc.version,
            name: doc.name.clone(),
            line,
            preview,
            hit,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nisaba::document::Document;
    static RUN: AtomicBool = AtomicBool::new(false);

    fn job(doc: &Document, pattern: &str) -> Job {
        Job {
            source: Source::Docs {
                snapshots: vec![Snapshot {
                    version: doc.revision(),
                    name: Arc::new(SearchTitle {
                        number: 1,
                        title: TabTitle::File("原文".into()),
                        dirty: false,
                    }),
                    buffer: doc.buffer().clone(),
                    complete: doc.complete(),
                }],
                selection: None,
                column: None,
            },
            pattern: pattern.into(),
            options: Options::default(),
            replacement: None,
        }
    }
    #[test]
    fn matches_across_windows_and_crlf_use_absolute_positions() -> Result<()> {
        let text = format!("{}\r\nabc麦\r\nabc麦", "x".repeat(WINDOW - 4));
        let doc = Document::new(text);
        let results = job(&doc, "abc麦").run(&RUN)?;
        assert!(!results.partial());
        assert_eq!(results.rows.len(), 2);
        for (i, row) in results.rows.iter().enumerate() {
            let Row::Document { line, hit, .. } = row else {
                unreachable!()
            };
            assert_eq!(*line, i + 2);
            assert_eq!(hit.range.start, WINDOW - 2 + i * 8);
            assert_eq!(doc.buffer().slice(hit.range.clone())?.text(), "abc麦");
        }
        let mut whole = job(&doc, "abc.");
        whole.options.regex = true;
        assert!(whole.run(&RUN)?.partial());
        Ok(())
    }
    #[test]
    fn limit_incomplete_read_and_cancellation_are_distinct() -> Result<()> {
        let mut doc = Document::streaming();
        doc.receive(0, b"abc\n", false)?;
        let results = job(&doc, "missing").run(&RUN)?;
        assert!(results.partial() && results.rows.is_empty());
        assert!(job(&doc, "a").run(&AtomicBool::new(true)).is_err());
        let mut d = Document::new("a".repeat(LIMIT));
        assert!(!job(&d, "a").run(&RUN)?.partial());
        d.replace(0..0, "a")?;
        let hits = job(&d, "a").run(&RUN)?;
        assert!(hits.partial());
        assert_eq!(hits.rows.len(), LIMIT);
        Ok(())
    }
    #[test]
    fn switching_languages_only_relabels_automatic_titles() {
        use nisaba::i18n::{Language::*, with_language};
        let label = |title| SearchTitle {
            number: 2,
            title,
            dirty: true,
        };
        let new = label(TabTitle::Untitled);
        let file = label(TabTitle::File("新規メモ".into()));
        let recovered = label(TabTitle::Recovered("原本.txt".into()));
        with_language(Ja, || assert_eq!(new.to_string(), file.to_string()));
        with_language(En, || {
            assert_eq!(new.to_string(), "2 · New note ●");
            assert_eq!(file.to_string(), "2 · 新規メモ ●");
            assert_eq!(recovered.to_string(), "2 · Recovered · 原本.txt ●");
        });
    }

    #[test]
    fn search_results_relabel_without_changing_text_or_match_ranges() -> Result<()> {
        use nisaba::i18n::{Language::*, with_language};
        let mut doc = Document::streaming();
        doc.receive(0, "맥\n原文".as_bytes(), false)?;
        let hits = job(&doc, "原文").run(&RUN)?;
        assert!(hits.partial());
        let row = &hits.rows[0];
        for (language, line, partial) in [
            (Ja, "2 行", "読み込み済みの範囲のみ"),
            (En, "Ln 2", "Loaded range only"),
            (Zh, "第 2 行", "仅已加载的范围"),
            (Ko, "2행", "불러온 범위만 표시"),
        ] {
            with_language(language, || {
                assert_eq!(hits.detail().trim(), partial);
                let label = row.label();
                assert!(
                    label.starts_with("1 · 原文")
                        && label.contains(line)
                        && label.ends_with("原文")
                );
            });
        }
        let Row::Document { hit, .. } = row else {
            unreachable!()
        };
        assert_eq!(hit.range, 4..10);
        Ok(())
    }

    #[test]
    fn selected_unsaved_source_and_single_undo() -> Result<()> {
        let mut doc = Document::new("x\r\nx x x");
        doc.replace(5..6, "X")?;
        let mut search = job(&doc, "x");
        search.replacement = Some("穂".into());
        let Source::Docs { selection, .. } = &mut search.source else {
            unreachable!()
        };
        *selection = Some(3..6);
        let results = search.run(&RUN)?;
        assert_eq!(results.rows.len(), 2);
        let version = doc.revision();
        let mut edits = vec![];
        for row in results.rows {
            let Row::Document {
                version: v,
                hit,
                line,
                ..
            } = row
            else {
                unreachable!()
            };
            assert_eq!((v, line), (version, 2));
            edits.push((hit.range, hit.replacement.unwrap()));
        }
        doc.apply(version, edits.clone())?;
        assert_eq!(doc.text(), "x\r\n穂 穂 x");
        assert!(doc.apply(version, edits).is_err());
        assert!(doc.undo());
        assert_eq!(doc.text(), "x\r\nx X x");
        assert!(doc.redo());
        assert_eq!(doc.text(), "x\r\n穂 穂 x");
        Ok(())
    }
}
