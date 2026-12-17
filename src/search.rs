//! Search compares a temporary view and always returns UTF-8 byte ranges
//! in the original source. Column edits operate on decoded field values.
use crate::delimited::{self, Cell};
use anyhow::{Context, Result, bail, ensure};
use icu_normalizer::ComposingNormalizer;
use regex::{Captures, Regex, RegexBuilder};
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    ops::Range,
    sync::atomic::{AtomicBool, Ordering},
};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Options {
    pub case: bool,
    pub word: bool,
    pub regex: bool,
    pub width: bool,
    pub kana: bool,
    pub compose: bool,
    pub escapes: bool,
}

impl Options {
    fn fuzzy(&self) -> bool {
        self.width || self.kana || self.compose
    }
}

/// Shared by every window in one search, including the look-ahead hit.
#[derive(Debug)]
pub struct ReplacementBudget(usize);

impl Default for ReplacementBudget {
    fn default() -> Self {
        Self(64 * 1024 * 1024)
    }
}

#[derive(Clone, Debug)]
pub struct Query {
    expression: Regex,
    options: Options,
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub range: Range<usize>,
    pub replacement: Option<String>,
    pub ambiguous: bool,
    cell: Option<CellMatch>,
}

#[derive(Clone, Debug)]
struct CellMatch {
    simple: bool,
    revision: [u8; 32],
    delimiter: char,
    column: usize,
    row: usize,
    value: Range<usize>,
}

fn check(cancel: &AtomicBool) -> Result<()> {
    ensure!(
        !cancel.load(Ordering::Relaxed),
        tr!(
            "検索を取り消しました",
            "Search canceled",
            "搜索已取消",
            "검색을 취소했습니다"
        )
    );
    Ok(())
}

fn unescape(s: &str, enabled: bool) -> Result<Cow<'_, str>> {
    if !enabled || !s.contains('\\') {
        return Ok(Cow::Borrowed(s));
    }
    let mut chars = s.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        out.push(if c == '\\' {
            match chars.next() {
                Some('r') => '\r',
                Some('n') => '\n',
                Some('t') => '\t',
                Some('\\') => '\\',
                _ => bail!(tr!(
                    "不正なエスケープです",
                    "Invalid escape sequence",
                    "转义序列无效",
                    "이스케이프 시퀀스가 올바르지 않습니다"
                )),
            }
        } else {
            c
        });
    }
    Ok(Cow::Owned(out))
}

struct Change {
    compared: Range<usize>,
    original: Range<usize>,
}

struct Comparison<'a> {
    text: Cow<'a, str>,
    changes: Vec<Change>,
}

impl<'a> Comparison<'a> {
    fn new(text: &'a str, flags: &Options, cancel: &AtomicBool) -> Result<Self> {
        check(cancel)?;
        let mut changes = Vec::new();
        if !flags.fuzzy() {
            return Ok(Self {
                text: Cow::Borrowed(text),
                changes,
            });
        }
        let nfc = ComposingNormalizer::new_nfc();
        let nfkc = ComposingNormalizer::new_nfkc();
        let mut view = String::with_capacity(text.len());
        for (at, g) in text.grapheme_indices(true) {
            check(cancel)?;
            let start = view.len();
            // Never apply compatibility normalization to e.g. circled numbers.
            // Treat a half-width kana and its voiced mark as a single unit.
            let width = flags.width
                && g.chars()
                    .any(|c| matches!(c, '\u{3000}' | '\u{ff01}'..='\u{ffef}'));
            let folded = if width {
                nfkc.normalize(g)
            } else if flags.compose && !g.is_ascii() {
                nfc.normalize(g)
            } else {
                Cow::Borrowed(g)
            };
            if flags.kana {
                view.extend(folded.chars().map(|c| match c {
                    'ぁ'..='ゖ' | 'ゝ'..='ゞ' => char::from_u32(c as u32 + 0x60).unwrap(),
                    _ => c,
                }));
            } else {
                view.push_str(&folded);
            }
            // A one-to-one scalar with unchanged byte length needs no map.
            let output = &view[start..];
            if output.len() != g.len()
                || (output != g && (g.chars().nth(1).is_some() || output.chars().nth(1).is_some()))
            {
                changes.push(Change {
                    compared: start..view.len(),
                    original: at..at + g.len(),
                });
            }
        }
        Ok(Self {
            text: Cow::Owned(view),
            changes,
        })
    }

    fn boundary(&self, at: usize, end: bool) -> (usize, bool) {
        let count = self
            .changes
            .partition_point(|change| change.compared.start < at);
        if count == 0 {
            return (at, false);
        }
        let change = &self.changes[count - 1];
        if at < change.compared.end {
            let r = &change.original;
            (if end { r.end } else { r.start }, true)
        } else {
            (change.original.end + (at - change.compared.end), false)
        }
    }
}

// Compile and validate the template once per scan. regex::Captures::expand
// silently drops unknown references, which is unsafe for replace-all.
enum Part {
    Literal(String),
    Capture(usize),
}

impl Query {
    pub fn new(pattern: &str, options: Options) -> Result<Self> {
        ensure!(
            !pattern.is_empty(),
            tr!(
                "検索文字列を指定してください",
                "Enter text to find",
                "请输入查找内容",
                "찾을 문자열을 입력하세요"
            )
        );
        ensure!(
            !(options.regex && options.fuzzy()),
            tr!(
                "正規表現とあいまい検索は併用できません",
                "Regular expressions and fuzzy search cannot be combined",
                "正则表达式不能与模糊搜索同时使用",
                "정규식과 유사 검색은 함께 사용할 수 없습니다"
            )
        );
        let mut source = if options.regex {
            pattern.to_owned()
        } else {
            let plain = unescape(pattern, options.escapes)?;
            let compared = Comparison::new(&plain, &options, &AtomicBool::new(false))?;
            regex::escape(&compared.text)
        };
        if options.word {
            source = format!(r"\b(?:{source})\b");
        }
        let expression = RegexBuilder::new(&source)
            .case_insensitive(!options.case)
            .multi_line(true)
            .crlf(true)
            .build()?;
        Ok(Self {
            expression,
            options,
        })
    }

    fn template(&self, replacement: &str) -> Result<Vec<Part>> {
        let value = unescape(replacement, self.options.escapes)?;
        let mut input = &*value;
        let mut parts = Vec::new();
        while self.options.regex
            && let Some((literal, tail)) = input.split_once('$')
        {
            if !literal.is_empty() {
                parts.push(Part::Literal(literal.into()));
            }
            if let Some(rest) = tail.strip_prefix('$') {
                parts.push(Part::Literal("$".into()));
                input = rest;
                continue;
            }
            let (name, rest) = if let Some(braced) = tail.strip_prefix('{') {
                braced.split_once('}').context(tr!(
                    "置換の捕捉名に閉じ括弧がありません",
                    "Missing closing brace in replacement capture name",
                    "替换文本中的捕获组名缺少右花括号",
                    "바꾸기 캡처 이름에 닫는 중괄호가 없습니다"
                ))?
            } else {
                let n = tail
                    .bytes()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
                    .count();
                tail.split_at(n)
            };
            let index = name
                .parse::<usize>()
                .ok()
                .filter(|&i| i < self.expression.captures_len())
                .or_else(|| {
                    self.expression
                        .capture_names()
                        .position(|s| s == Some(name))
                })
                .context(tr!(
                    "置換の捕捉番号・名前が不正です。ドル記号は $$ と記入してください",
                    "Invalid capture number or name. Use $$ for a literal dollar sign.",
                    "捕获组编号或名称无效。请用 $$ 表示美元符号。",
                    "캡처 번호 또는 이름이 올바르지 않습니다. 달러 기호는 $$로 입력하세요."
                ))?;
            parts.push(Part::Capture(index));
            input = rest;
        }
        if !input.is_empty() {
            parts.push(Part::Literal(input.into()));
        }
        Ok(parts)
    }

    pub fn scan(
        &self,
        text: &str,
        replacement: Option<&str>,
        limit: usize,
        cancel: &AtomicBool,
    ) -> Result<Vec<Hit>> {
        self.scan_window(
            text,
            replacement,
            limit,
            cancel,
            &mut ReplacementBudget::default(),
        )
    }

    pub fn scan_window(
        &self,
        text: &str,
        replacement: Option<&str>,
        limit: usize,
        cancel: &AtomicBool,
        budget: &mut ReplacementBudget,
    ) -> Result<Vec<Hit>> {
        let mut run = Run::new(self, replacement, limit, cancel)?;
        run.remaining = budget.0;
        run.collect(self, text)?;
        budget.0 = run.remaining;
        Ok(run.hits)
    }

    /// Only within a single column, interpreting double quotes as CSV quotes.
    pub fn column(
        &self,
        text: &str,
        delimiter: char,
        column: usize,
        replacement: Option<&str>,
        limit: usize,
        cancel: &AtomicBool,
    ) -> Result<Vec<Hit>> {
        self.in_column(
            text,
            Column {
                delimiter,
                column,
                simple: false,
            },
            replacement,
            limit,
            cancel,
        )
    }

    pub fn in_column(
        &self,
        text: &str,
        Column {
            delimiter,
            column,
            simple,
        }: Column,
        replacement: Option<&str>,
        limit: usize,
        cancel: &AtomicBool,
    ) -> Result<Vec<Hit>> {
        let mut run = Run::new(self, replacement, limit, cancel)?;
        if limit == 0 {
            return Ok(run.hits);
        }
        let index = table(text, delimiter, column, simple)?;
        check(cancel)?;
        let revision = Sha256::digest(text.as_bytes()).into();
        for row in 0..index.len() {
            check(cancel)?;
            if run.hits.len() == limit {
                break;
            }
            let Some(cell) = field(&index, row, column)? else {
                continue;
            };
            let first = run.hits.len();
            run.collect(self, &cell.value)?;
            let mut offsets = Offsets::new(&cell);
            for hit in &mut run.hits[first..] {
                hit.cell = Some(CellMatch {
                    simple,
                    revision,
                    delimiter,
                    column,
                    row,
                    value: hit.range.clone(),
                });
                hit.range = offsets.map(&hit.range)?;
            }
        }
        check(cancel)?;
        Ok(run.hits)
    }
}

struct Run<'a> {
    cancel: &'a AtomicBool,
    limit: usize,
    template: Option<Vec<Part>>,
    remaining: usize,
    hits: Vec<Hit>,
}

impl<'a> Run<'a> {
    fn new(
        query: &Query,
        replacement: Option<&str>,
        limit: usize,
        cancel: &'a AtomicBool,
    ) -> Result<Self> {
        check(cancel)?;
        Ok(Self {
            cancel,
            limit,
            template: replacement.map(|s| query.template(s)).transpose()?,
            // Bound repeated captures or large pasted values before allocation.
            remaining: ReplacementBudget::default().0,
            hits: Vec::new(),
        })
    }

    fn expand(&mut self, caps: &Captures<'_>) -> Result<Option<String>> {
        let Some(parts) = &self.template else {
            return Ok(None);
        };
        let mut value = String::new();
        for part in parts {
            let piece = match part {
                Part::Literal(value) => value.as_str(),
                Part::Capture(i) => caps.get(*i).map_or("", |s| s.as_str()),
            };
            self.remaining = self.remaining.checked_sub(piece.len()).context(tr!(
                "置換結果が64 MiBを超えました",
                "Replacement result exceeds 64 MiB",
                "替换结果超过 64 MiB",
                "바꾸기 결과가 64 MiB를 넘었습니다"
            ))?;
            value.push_str(piece);
        }
        Ok(Some(value))
    }

    fn collect(&mut self, query: &Query, text: &str) -> Result<()> {
        if self.hits.len() == self.limit {
            return Ok(());
        }
        let compared = Comparison::new(text, &query.options, self.cancel)?;
        let mut last_end = 0;
        for captures in query.expression.captures_iter(&compared.text) {
            check(self.cancel)?;
            let found = captures.get(0).unwrap();
            let (start, a) = compared.boundary(found.start(), false);
            let (end, b) = compared.boundary(found.end(), true);
            let ambiguous = a || b || start < last_end;
            ensure!(
                !ambiguous || self.template.is_none(),
                tr!(
                    "一致した範囲を原文に一意に対応付けられません",
                    "Cannot uniquely map the match to the source",
                    "无法唯一确定匹配项在源文本中的位置",
                    "일치 범위를 원문에서 하나로 특정할 수 없습니다"
                )
            );
            let replacement = self.expand(&captures)?;
            self.hits.push(Hit {
                range: start..end,
                replacement,
                ambiguous,
                cell: None,
            });
            last_end = end;
            if self.hits.len() == self.limit {
                break;
            }
        }
        check(self.cancel)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Column {
    pub delimiter: char,
    pub column: usize,
    pub simple: bool,
}

fn table(
    text: &str,
    delimiter: char,
    column: usize,
    simple: bool,
) -> Result<delimited::RowIndex<'_>> {
    let index = delimited::index(text, delimiter, simple);
    ensure!(
        index.issue.is_none(),
        tr!(
            "表の引用符または区切り文字が不正です",
            "Invalid table quoting or delimiter",
            "表格的引号或分隔符无效",
            "표의 따옴표 또는 구분자가 올바르지 않습니다"
        )
    );
    ensure!(
        column < index.width,
        tr!(
            "指定した列がありません",
            "Column does not exist",
            "指定的列不存在",
            "지정한 열이 없습니다"
        )
    );
    Ok(index)
}

fn field(index: &delimited::RowIndex<'_>, row: usize, column: usize) -> Result<Option<Cell>> {
    Ok(index
        .cells(row, column..column + 1)
        .context(tr!(
            "行が見つかりません",
            "Row not found",
            "未找到行",
            "행을 찾을 수 없습니다"
        ))?
        .pop())
}

// Consume successive ranges in order, visiting each doubled quote only once.
struct Offsets<'a> {
    cell: &'a Cell,
    at: usize,
    extra: usize,
}

impl<'a> Offsets<'a> {
    fn new(cell: &'a Cell) -> Self {
        Self {
            cell,
            at: 0,
            extra: usize::from(cell.quoted),
        }
    }
    fn offset(&mut self, at: usize) -> Result<usize> {
        let part = self.cell.value.get(self.at..at).context(tr!(
            "セルの範囲が不正です",
            "Invalid cell range",
            "单元格范围无效",
            "셀 범위가 올바르지 않습니다"
        ))?;
        if self.cell.quoted {
            self.extra += part.matches('"').count();
        }
        self.at = at;
        Ok(self.cell.range.start + at + self.extra)
    }
    fn map(&mut self, r: &Range<usize>) -> Result<Range<usize>> {
        Ok(self.offset(r.start)?..self.offset(r.end)?)
    }
}

pub fn column_edits(
    text: &str,
    delimiter: char,
    column: usize,
    hits: &[Hit],
) -> Result<Vec<(Range<usize>, String)>> {
    edits_in_column(
        text,
        Column {
            delimiter,
            column,
            simple: false,
        },
        hits,
    )
}

pub fn edits_in_column(
    text: &str,
    Column {
        delimiter,
        column,
        simple,
    }: Column,
    hits: &[Hit],
) -> Result<Vec<(Range<usize>, String)>> {
    if hits.is_empty() {
        return Ok(Vec::new());
    }
    let index = table(text, delimiter, column, simple)?;
    let revision: [u8; 32] = Sha256::digest(text.as_bytes()).into();
    let mut previous = None::<&Hit>;
    let mut verified = Vec::with_capacity(hits.len());
    for hit in hits {
        let info = hit.cell.as_ref().context(tr!(
            "列の検索結果ではありません",
            "This result is from a different search type",
            "此结果并非来自列搜索",
            "열 검색 결과가 아닙니다"
        ))?;
        ensure!(
            info.simple == simple
                && info.revision == revision
                && info.column == column
                && info.delimiter == delimiter,
            tr!(
                "検索後に原文または対象列が変わりました",
                "The source or target column changed after the search",
                "搜索后源文本或目标列已更改",
                "검색 후 원문 또는 대상 열이 변경되었습니다"
            )
        );
        ensure!(
            !hit.ambiguous,
            tr!(
                "置換する範囲が一意ではありません",
                "Replacement range is ambiguous",
                "替换范围不唯一",
                "바꿀 범위가 명확하지 않습니다"
            )
        );
        let replacement = hit.replacement.as_deref().context(tr!(
            "置換文字列がありません",
            "No replacement text",
            "没有替换文本",
            "바꿀 문자열이 없습니다"
        ))?;
        if let Some(prev) = previous {
            ensure!(
                prev.range.end <= hit.range.start && prev.range.start < hit.range.start,
                tr!(
                    "置換範囲が重複しています",
                    "Replacement ranges overlap",
                    "替换范围重叠",
                    "바꿀 범위가 겹칩니다"
                )
            );
        }
        previous = Some(hit);
        verified.push((info, &hit.range, replacement));
    }
    let mut edits = Vec::new();
    for group in verified.chunk_by(|a, b| a.0.row == b.0.row) {
        let row = group[0].0.row;
        let cell = field(&index, row, column)?.context(tr!(
            "置換対象のセルがありません",
            "No cells to replace",
            "没有要替换的单元格",
            "바꿀 셀이 없습니다"
        ))?;
        let mut offsets = Offsets::new(&cell);
        let mut out = String::new();
        let mut from = 0;
        for &(info, source, replacement) in group {
            let r = &info.value;
            ensure!(
                offsets.map(r)? == *source,
                tr!(
                    "検索したセルの範囲が変わりました",
                    "The searched cell range changed",
                    "搜索的单元格范围已更改",
                    "검색한 셀 범위가 변경되었습니다"
                )
            );
            out.push_str(&cell.value[from..r.start]);
            out.push_str(replacement);
            from = r.end;
        }
        out.push_str(&cell.value[from..]);
        if out != cell.value {
            edits.push(index.replacement(row, column, &out)?);
        }
    }
    Ok(edits)
}

#[cfg(test)]
mod tests {
    use super::*;

    static RUN: AtomicBool = AtomicBool::new(false);
    #[test]
    fn replacement_budget_is_shared_across_scan_windows() -> Result<()> {
        let query = Query::new("a", Options::default())?;
        let mut budget = ReplacementBudget(5);
        query.scan_window("a", Some("麦"), 10, &RUN, &mut budget)?;
        assert_eq!(budget.0, 2);
        assert!(
            query
                .scan_window("a", Some("麦"), 10, &RUN, &mut budget)
                .is_err()
        );
        Ok(())
    }

    fn regex(pattern: &str) -> Result<Query> {
        Query::new(
            pattern,
            Options {
                regex: true,
                escapes: true,
                ..Options::default()
            },
        )
    }

    #[test]
    fn japanese_options_map_back_to_entire_original_sequences() -> Result<()> {
        let s = "Ａｶﾞ/が/カ\u{3099}/ガ/か\u{3099}Ｚ";
        let flags = Options {
            width: true,
            kana: true,
            compose: true,
            ..Options::default()
        };
        let query = Query::new("ガ", flags.clone())?;
        let hits = query.scan(s, Some("麦"), 10, &RUN)?;
        assert_eq!(
            hits.iter().map(|h| &s[h.range.clone()]).collect::<Vec<_>>(),
            ["ｶﾞ", "が", "カ\u{3099}", "ガ", "か\u{3099}"]
        );
        let mut out = s.to_owned();
        for hit in hits.into_iter().rev() {
            out.replace_range(hit.range, &hit.replacement.unwrap());
        }
        assert_eq!(out, "Ａ麦/麦/麦/麦/麦Ｚ");
        let query = Query::new("aガ", flags)?;
        assert_eq!(query.scan(s, None, 1, &RUN)?[0].range, 0..9);
        let width = Options {
            width: true,
            ..Options::default()
        };
        assert_eq!(
            Query::new("ガ", width.clone())?
                .scan(s, None, 10, &RUN)?
                .len(),
            2
        );
        assert!(Query::new("1", width)?.scan("①", None, 1, &RUN)?.is_empty());
        Ok(())
    }

    #[test]
    fn partial_normalized_cluster_cannot_be_replaced() -> Result<()> {
        // U+0344 decomposes to U+0308 and U+0301 even under NFC.
        let query = Query::new(
            "\u{0308}",
            Options {
                compose: true,
                ..Options::default()
            },
        )?;
        let hits = query.scan("\u{0344}", None, 5, &RUN)?;
        assert!(hits[0].ambiguous);
        assert_eq!(hits[0].range, 0..2);
        assert!(query.scan("\u{0344}", Some("!"), 5, &RUN).is_err());
        Ok(())
    }

    #[test]
    fn named_numeric_and_optional_captures_and_zero_width_matches() -> Result<()> {
        let query = regex(r"(?P<name>麦)([0-9]+)?")?;
        let hits = query.scan("麦2 麦", Some(r"$2\t${name}$$"), 10, &RUN)?;
        assert_eq!(hits[0].replacement.as_deref(), Some("2\t麦$"));
        assert_eq!(hits[1].replacement.as_deref(), Some("\t麦$"));
        assert!(query.scan("麦", Some("$9"), 10, &RUN).is_err());
        let positions = regex("(?:)")?.scan("麦a", Some("*"), 10, &RUN)?;
        assert_eq!(
            positions
                .iter()
                .map(|h| h.range.clone())
                .collect::<Vec<_>>(),
            [0..0, 3..3, 4..4]
        );
        let starts = regex("^")?.scan("a\r\nb\rc\nd", None, 10, &RUN)?;
        assert_eq!(
            starts.iter().map(|h| h.range.start).collect::<Vec<_>>(),
            [0, 3, 5, 7]
        );
        Ok(())
    }

    #[test]
    fn literal_escapes_limits_cancellation_and_invalid_queries() -> Result<()> {
        let opts = Options {
            escapes: true,
            ..Options::default()
        };
        let query = Query::new(r"\t\r\n", opts.clone())?;
        let hits = query.scan("a\t\r\nb", Some(r"\n$1"), 1, &RUN)?;
        assert_eq!(hits[0].range, 1..4);
        assert_eq!(hits[0].replacement.as_deref(), Some("\n$1"));
        assert!(Query::new(r"\x", opts).is_err());
        assert!(Query::new("", Options::default()).is_err());
        assert!(regex("(").is_err());
        assert!(
            Query::new(
                "a",
                Options {
                    regex: true,
                    kana: true,
                    ..Options::default()
                }
            )
            .is_err()
        );
        let query = Query::new(
            "a",
            Options {
                word: true,
                ..Options::default()
            },
        )?;
        assert_eq!(query.scan("A xa a", None, 10, &RUN)?.len(), 2);
        assert_eq!(query.scan("A xa a", None, 1, &RUN)?.len(), 1);
        assert!(query.scan("a", None, 0, &RUN)?.is_empty());
        assert!(query.scan("", None, 5, &AtomicBool::new(true)).is_err());
        assert!(
            Query::new(
                "a",
                Options {
                    case: true,
                    ..Options::default()
                }
            )?
            .scan("A", None, 1, &RUN)?
            .is_empty()
        );
        Ok(())
    }

    #[test]
    fn simple_columns_keep_quotes_literal_and_reject_structural_edits() -> Result<()> {
        let text = "x,\"a,b\nq,c,d";
        let spec = Column {
            delimiter: ',',
            column: 1,
            simple: true,
        };
        let hits = regex("a")?.in_column(text, spec, Some("b"), 20, &RUN)?;
        assert_eq!(
            edits_in_column(text, spec, &hits)?,
            vec![(2..4, "\"b".into())]
        );
        assert!(column_edits(text, ',', 1, &hits).is_err());
        let hits = regex("a")?.in_column(text, spec, Some(","), 20, &RUN)?;
        assert!(edits_in_column(text, spec, &hits).is_err());
        Ok(())
    }

    #[test]
    fn column_edits_map_escaped_quotes_and_group_by_cell() -> Result<()> {
        let text = "x,\"a\"\"b\r\na\"\"\",a\r\ny,a,a\r\nz";
        let query = regex(r#"(a)("?)"#)?;
        let hits = query.column(text, ',', 1, Some("$2,$1"), 10, &RUN)?;
        assert_eq!(hits.len(), 3);
        assert_eq!(&text[hits[0].range.clone()], "a\"\"");
        let edits = column_edits(text, ',', 1, &hits)?;
        assert_eq!(edits.len(), 2);
        let mut out = text.to_owned();
        for (range, value) in edits.into_iter().rev() {
            out.replace_range(range, &value);
        }
        assert_eq!(out, "x,\"\"\",ab\r\n\"\",a\",a\r\ny,\",a\",a\r\nz");
        assert!(column_edits(text, ',', 0, &hits).is_err());
        assert!(column_edits(&text.replace('x', "w"), ',', 1, &hits).is_err());
        assert!(column_edits(text, ',', 1, &[hits[0].clone(), hits[0].clone()]).is_err());
        assert!(query.column("a,\"oops", ',', 0, None, 10, &RUN).is_err());
        assert!(query.column(text, ',', usize::MAX, None, 10, &RUN).is_err());
        Ok(())
    }

    #[test]
    fn zero_width_empty_cell_and_unquoted_row_end() -> Result<()> {
        let text = "a\t\tb\r\nonly\nend\t\"\"";
        let hits = regex("^$")?.column(text, '\t', 1, Some("新"), 10, &RUN)?;
        assert_eq!(hits.len(), 2);
        let mut out = text.to_owned();
        for (r, v) in column_edits(text, '\t', 1, &hits)?.into_iter().rev() {
            out.replace_range(r, &v);
        }
        assert_eq!(out, "a\t新\tb\r\nonly\nend\t\"新\"");
        Ok(())
    }
}
