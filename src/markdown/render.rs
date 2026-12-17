//! Source-backed, inert Markdown display blocks. Ranges in a Block address the
//! source document. Ranges in a Span address the rendered UTF-8 string.
use super::parse;
pub use pulldown_cmark::Alignment;
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use regex::Regex;
use std::{
    ops::Range,
    sync::{Arc, LazyLock},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub range: Range<usize>,
    pub kind: Kind,
    pub text: String,
    pub spans: Vec<Span>,
    pub depth: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Paragraph,
    Heading(u8),
    Quote,
    Item(String),
    Task {
        done: bool,
        at: usize,
    },
    Code(String),
    Metadata,
    Rule,
    Footnote(String),
    Table {
        header: bool,
        cells: Vec<String>,
        alignment: Arc<[Alignment]>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub style: Style,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Bold,
    Italic,
    Strike,
    Code,
    Link,
    Image,
    Keyword,
    String,
    Comment,
    Number,
}

// pulldown-cmark accepts a pair of rules anywhere in the document as metadata.
// Probe only the leading candidate. Incomplete metadata remains ordinary Markdown.
fn front_matter_candidate(text: &str) -> usize {
    if !text.starts_with("---") {
        return 0;
    }
    let mut end = 0;
    for (i, line) in text.split_inclusive(['\r', '\n']).enumerate() {
        end += line.len();
        if i > 0 && matches!(line.trim_end_matches(['\r', '\n', ' ']), "---" | "...") {
            return end;
        }
    }
    0
}

pub(super) fn events(text: &str) -> impl Iterator<Item = (Event<'_>, Range<usize>)> {
    let end = front_matter_candidate(text);
    let mut yaml = parse(&text[..end]).into_offset_iter().peekable();
    let valid = matches!(yaml.peek(), Some((Event::Start(Tag::MetadataBlock(_)), _)));
    let offset = if valid { end } else { 0 };
    let opts = Options::ENABLE_GFM
        | Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES;
    let body = Parser::new_ext(&text[offset..], opts).into_offset_iter();
    valid
        .then_some(yaml)
        .into_iter()
        .flatten()
        .chain(body.map(move |(ev, r)| (ev, r.start + offset..r.end + offset)))
}

const MAX_SPANS: usize = 4096;
const MAX_BLOCKS: usize = 20_000;
static URL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)\b(?:https?://|www\.)[^\s<>"'（）「」。，、]+"#).unwrap());

// A small lexical pass for common fenced languages. Unrecognised languages
// keep their complete source text with no guessed syntax highlighting.
fn tokens(comment: &str) -> Regex {
    let expression = [
        "(?P<comment>",
        comment,
        ")",
        r#"|(?P<string>"(?:\\.|[^"\\\r\n])*"|'(?:\\.|[^'\\\r\n])*')"#,
        r"|(?P<number>\b[0-9]+(?:\.[0-9]+)?\b)",
        r"|\b(?:as|async|await|break|case|class|const|continue|def|else|enum|export|false|",
        "False|fn|for|from|function|if|impl|import|in|let|match|mod|mut|new|None|null|pub|",
        r"return|self|static|struct|switch|throw|true|True|try|type|use|var|while)\b",
    ]
    .concat();
    Regex::new(&expression).expect("static code token pattern")
}
static TOKENS: LazyLock<Regex> = LazyLock::new(|| tokens(r"//[^\r\n]*|(?s:/\*.*?(?:\*/|\z))"));
static HASH_TOKENS: LazyLock<Regex> = LazyLock::new(|| tokens(r"#[^\r\n]*"));

impl Block {
    fn style(&mut self, range: Range<usize>, style: Style) {
        if range.is_empty() {
            return;
        }
        if let Some(last) = self.spans.last_mut()
            && last.style == style
            && last.range.end == range.start
        {
            last.range.end = range.end;
        } else if self.spans.len() < MAX_SPANS {
            self.spans.push(Span { range, style });
        }
    }

    fn push(&mut self, s: &str, style: Option<Style>) {
        let start = self.text.len();
        self.text.push_str(s);
        if let Some(style) = style {
            self.style(start..self.text.len(), style);
        } else if !matches!(self.kind, Kind::Code(_) | Kind::Metadata) && s.contains([':', '.']) {
            for m in URL.find_iter(s) {
                let url = m
                    .as_str()
                    .trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']']);
                self.style(
                    start + m.start()..start + m.start() + url.len(),
                    Style::Link,
                );
            }
        }
    }

    fn highlight_code(&mut self) {
        let syntax = match &self.kind {
            Kind::Code(lang) => match lang.to_ascii_lowercase().as_str() {
                "rs" | "rust" | "js" | "ts" | "javascript" | "typescript" | "json" | "jsonc"
                | "c" | "cpp" | "java" | "go" => &*TOKENS,
                "python" | "py" | "sh" | "bash" | "yaml" | "yml" | "toml" => &*HASH_TOKENS,
                _ => return,
            },
            Kind::Metadata => &*HASH_TOKENS,
            _ => return,
        };
        for token in syntax.captures_iter(&self.text).take(MAX_SPANS) {
            let style = if token.name("comment").is_some() {
                Style::Comment
            } else if token.name("string").is_some() {
                Style::String
            } else if token.name("number").is_some() {
                Style::Number
            } else {
                Style::Keyword
            };
            self.spans.push(Span {
                range: token.get(0).unwrap().range(),
                style,
            });
        }
    }
}

#[derive(Default)]
struct Builder {
    out: Vec<Block>,
    block: Option<Block>,
    // The innermost style wins. GPUI requires ordered, non-overlapping runs.
    styles: Vec<(Style, usize)>,
    lists: Vec<Option<u64>>,
    quotes: usize,
    cell: usize,
    alignment: Arc<[Alignment]>,
}

impl Builder {
    fn finish(&mut self, text: &str, boundary: usize) {
        let Some(mut b) = self.block.take() else {
            return;
        };
        self.styles.clear();
        // An item's range includes its nested list. End the first block
        // before that list so every displayed child owns its own source.
        b.range.end = b.range.end.min(boundary);
        let Some(source) = text.get(b.range.clone()) else {
            return;
        };
        b.range.end = b.range.start + source.trim_end_matches(['\r', '\n']).len();
        if matches!(b.kind, Kind::Code(_) | Kind::Metadata) && b.text.ends_with('\n') {
            b.text.pop();
        }
        b.highlight_code();
        self.out.push(b);
    }

    fn start(&mut self, text: &str, kind: Kind, range: Range<usize>) {
        self.finish(text, range.start);
        let depth = self.lists.len().saturating_sub(1) + self.quotes.saturating_sub(1);
        self.block = Some(Block {
            range,
            kind,
            depth,
            text: String::new(),
            spans: vec![],
        });
    }

    fn inline(&mut self, ev: Event<'_>, range: Range<usize>) {
        let Some(b) = &mut self.block else { return };
        let style = self.styles.last().map(|m| m.0);
        match ev {
            Event::Text(s) => b.push(&s, style),
            Event::Code(s) => b.push(&s, Some(Style::Code)),
            Event::FootnoteReference(s) => b.push(&format!("[{s}]"), Some(Style::Link)),
            Event::TaskListMarker(done) => {
                b.kind = Kind::Task {
                    done,
                    at: range.start,
                }
            }
            Event::SoftBreak | Event::HardBreak => b.text.push('\n'),
            Event::InlineHtml(s) if matches!(s.as_ref(), "<br>" | "<br />" | "<br/>") => {
                b.text.push('\n')
            }
            Event::Start(Tag::TableCell) => {
                if let Kind::Table { cells, .. } = &b.kind
                    && !cells.is_empty()
                {
                    b.text.push('\t')
                }
                self.cell = b.text.len();
            }
            Event::End(TagEnd::TableCell) => {
                if let Kind::Table { cells, .. } = &mut b.kind {
                    cells.push(b.text[self.cell..].to_owned())
                }
            }
            Event::Start(t) => {
                let style = match t {
                    Tag::Strong => Style::Bold,
                    Tag::Emphasis => Style::Italic,
                    Tag::Strikethrough => Style::Strike,
                    Tag::Link { .. } => Style::Link,
                    Tag::Image { .. } => Style::Image,
                    _ => return,
                };
                self.styles.push((style, b.text.len()))
            }
            Event::End(
                TagEnd::Strong
                | TagEnd::Emphasis
                | TagEnd::Strikethrough
                | TagEnd::Link
                | TagEnd::Image,
            ) => {
                if let Some((style, start)) = self.styles.pop()
                    && start == b.text.len()
                {
                    match style {
                        Style::Image => b.push(
                            tr!("［画像］", "[Image]", "［图片］", "[이미지]"),
                            Some(style),
                        ),
                        Style::Link => b.push(
                            tr!("［リンク］", "[Link]", "［链接］", "[링크]"),
                            Some(style),
                        ),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}

pub fn blocks(text: &str) -> Vec<Block> {
    let mut view = Builder::default();
    for (ev, range) in events(text) {
        match ev {
            Event::Start(Tag::List(n)) => {
                view.finish(text, range.start);
                view.lists.push(n);
            }
            Event::End(TagEnd::List(_)) => {
                view.lists.pop();
            }
            Event::Start(Tag::BlockQuote(_)) => {
                view.finish(text, range.start);
                view.quotes += 1;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                view.quotes -= 1;
            }
            Event::Start(Tag::FootnoteDefinition(label)) => {
                view.start(text, Kind::Footnote(label.into_string()), range)
            }
            Event::Start(Tag::Item) => {
                let marker = if let Some(Some(n)) = view.lists.last_mut() {
                    let label = format!("{n}.");
                    *n += 1;
                    label
                } else {
                    "•".into()
                };
                view.start(text, Kind::Item(marker), range);
            }
            Event::Start(Tag::Paragraph) => {
                if let Some(b) = view.block.as_mut()
                    && matches!(
                        b.kind,
                        Kind::Item(_) | Kind::Task { .. } | Kind::Footnote(_)
                    )
                    && b.text.is_empty()
                {
                    b.range.end = range.end;
                } else {
                    view.start(
                        text,
                        if view.quotes > 0 {
                            Kind::Quote
                        } else {
                            Kind::Paragraph
                        },
                        range,
                    )
                }
            }
            Event::Start(Tag::Heading { level, .. }) => {
                view.start(text, Kind::Heading(level as u8), range)
            }
            Event::Start(Tag::CodeBlock(lang)) => {
                let label = match lang {
                    CodeBlockKind::Fenced(info) => info
                        .split_whitespace()
                        .next()
                        .unwrap_or_default()
                        .to_owned(),
                    CodeBlockKind::Indented => String::new(),
                };
                view.start(text, Kind::Code(label), range);
            }
            Event::Start(Tag::MetadataBlock(_)) => view.start(text, Kind::Metadata, range),
            Event::Start(Tag::Table(alignment)) => view.alignment = alignment.into(),
            Event::Start(t @ (Tag::TableHead | Tag::TableRow)) => view.start(
                text,
                Kind::Table {
                    header: matches!(t, Tag::TableHead),
                    cells: vec![],
                    alignment: view.alignment.clone(),
                },
                range,
            ),
            Event::Rule => {
                let end = range.end;
                view.start(text, Kind::Rule, range);
                view.finish(text, end);
            }
            Event::End(
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::Item
                | TagEnd::TableHead
                | TagEnd::TableRow
                | TagEnd::CodeBlock
                | TagEnd::MetadataBlock(_)
                | TagEnd::FootnoteDefinition,
            ) => view.finish(text, range.end),
            _ => view.inline(ev, range),
        }
        // Container end events refer back to the start of the entire
        // container. Only a real extra block warrants a truncation notice.
        if view.out.len() > MAX_BLOCKS {
            break;
        }
    }
    if view.out.len() <= MAX_BLOCKS {
        view.finish(text, text.len());
    }
    if let Some(extra) = view.out.get_mut(MAX_BLOCKS) {
        *extra = Block {
            range: extra.range.start..extra.range.start,
            kind: Kind::Paragraph,
            text: tr!(
                "… 以降は原文で確認してください",
                "… See the source for the rest",
                "… 请在源文本中查看后续内容",
                "… 나머지는 원문에서 확인하세요"
            )
            .into(),
            depth: 0,
            spans: vec![],
        };
    }
    view.out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checked(text: &str) -> Vec<Block> {
        let result = blocks(text);
        let mut pos = 0;
        for b in &result {
            assert!(
                pos <= b.range.start && text.get(b.range.clone()).is_some(),
                "{b:?}"
            );
            pos = b.range.end;
            let mut end = 0;
            for s in &b.spans {
                assert!(
                    s.range.start >= end
                        && !s.range.is_empty()
                        && b.text.get(s.range.clone()).is_some(),
                    "{s:?}"
                );
                end = s.range.end;
            }
        }
        result
    }

    #[test]
    fn t4_tasks_and_tables_are_not_scanned_in_fences() {
        let text = "# 定例会\r\n\r\n- [ ] 修正\n説明  \n続き\n\n|列|値|\n|---|---|\n|甲|乙|\n\n~~~text\n- [ ] 例\n|a|b|\n~~~";
        let result = checked(text);
        assert_eq!(result.len(), 5);
        assert_eq!(result[0].kind, Kind::Heading(1));
        assert_eq!(&text[result[0].range.clone()], "# 定例会");
        let Kind::Task { done: false, at } = result[1].kind else {
            panic!()
        };
        let (span, value) = super::super::toggle_task(text, at).unwrap();
        let mut next = text.to_owned();
        next.replace_range(span, &value);
        assert_eq!(next, text.replacen("[ ]", "[x]", 1));
        assert_eq!(result[1].text, "修正\n説明\n続き");
        assert_eq!(
            result[2].kind,
            Kind::Table {
                header: true,
                cells: vec!["列".into(), "値".into()],
                alignment: Arc::from([Alignment::None; 2])
            }
        );
        assert_eq!(
            result[3].kind,
            Kind::Table {
                header: false,
                cells: vec!["甲".into(), "乙".into()],
                alignment: Arc::from([Alignment::None; 2])
            }
        );
        assert_eq!(result[4].kind, Kind::Code("text".into()));
        assert_eq!(result[4].text, "- [ ] 例\n|a|b|");
    }

    #[test]
    fn yaml_only_starts_at_the_beginning_and_closes_explicitly() {
        let text = "---\r\ntitle: 麦\r\n---\r\n\r\n# 題名\n\n---\n- [x] 項目\n\n---\n";
        let result = checked(text);
        assert_eq!(result.len(), 5);
        assert_eq!(result[0].kind, Kind::Metadata);
        assert_eq!(result[0].text, "title: 麦");
        assert_eq!(result[1].range.start, text.find('#').unwrap());
        assert_eq!(result[2].kind, Kind::Rule);
        assert_eq!(result[4].kind, Kind::Rule);
        let Kind::Task { done: true, at } = result[3].kind else {
            panic!()
        };
        assert_eq!(at, text.find("[x]").unwrap());
        assert!(super::super::toggle_task(text, at).is_ok());
        let incomplete = checked("---\nkey: x\n# 見出し");
        assert_eq!(incomplete[0].kind, Kind::Rule);
        assert_eq!(incomplete[1].text, "key: x");
        assert_eq!(incomplete[2].kind, Kind::Heading(1));
    }

    #[test]
    fn lists_footnotes_and_styles_use_distinct_coordinates() {
        let result = checked(
            "3. **日*本*語** と ~~取消~~\n   - [x] 子\n4. 続き\n\n> 引用と `a`[^n]\n\n[^n]: 説明",
        );
        assert_eq!(result[0].kind, Kind::Item("3.".into()));
        assert_eq!(result[0].text, "日本語 と 取消");
        assert_eq!(result[0].spans[0].range, 0..3);
        assert_eq!(result[0].spans[1].style, Style::Italic);
        assert_eq!(result[0].spans[2].style, Style::Bold);
        assert_eq!(result[0].spans[3].style, Style::Strike);
        assert_eq!(result[1].depth, 1);
        assert!(matches!(result[1].kind, Kind::Task { done: true, .. }));
        assert_eq!(result[2].kind, Kind::Item("4.".into()));
        assert_eq!(result[3].kind, Kind::Quote);
        assert_eq!(result[3].text, "引用と a[n]");
        assert_eq!(result[3].spans[0].style, Style::Code);
        assert_eq!(result[4].kind, Kind::Footnote("n".into()));
        assert_eq!(result[4].text, "説明");
    }

    #[test]
    fn code_tokens_are_optional_and_do_not_change_the_text() {
        let text = "~~~rust\nlet x = 12; // 星\nprintln!(\"引用\");\n~~~\n\n~~~python\nreturn 3 # 背景\n~~~\n\n~~~unknown\nreturn 3\n~~~";
        let result = checked(text);
        assert_eq!(result[0].text, "let x = 12; // 星\nprintln!(\"引用\");");
        assert_eq!(
            result[0].spans.iter().map(|s| s.style).collect::<Vec<_>>(),
            vec![Style::Keyword, Style::Number, Style::Comment, Style::String]
        );
        assert_eq!(result[1].spans[2].style, Style::Comment);
        assert_eq!(result[2].text, "return 3");
        assert!(result[2].spans.is_empty());
    }

    #[test]
    fn external_and_local_resources_remain_inert() {
        let result = checked(
            "![表紙](file:///x) [例](javascript:alert(1)) https://example.org\n\n<script>forbidden()</script>",
        );
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].text, "表紙 例 https://example.org");
        assert_eq!(
            result[0].spans.iter().map(|s| s.style).collect::<Vec<_>>(),
            vec![Style::Image, Style::Link, Style::Link]
        );
        let result = checked("![](https://example.org/preview.png)");
        assert_eq!(result[0].text, "［画像］");
    }

    #[test]
    fn list_at_limit_does_not_reuse_outer_source_offsets() {
        let text = "- 零\n".repeat(MAX_BLOCKS);
        let result = checked(&text);
        assert_eq!(result.len(), MAX_BLOCKS);
        assert_eq!(result.last().unwrap().text, "零");
        let longer = format!("{text}- 壱\n- 弐");
        let result = checked(&longer);
        assert_eq!(result.len(), MAX_BLOCKS + 1);
        assert_eq!(result[MAX_BLOCKS].range, text.len()..text.len());
    }

    #[test]
    fn literal_table_data_and_empty_trailing_columns() {
        let rows = vec![
            vec!["00123".into(), "麦|秋".into(), "".into(), "12500".into()],
            vec!["\\|".into(), "**字**".into(), "\t".into(), "".into()],
        ];
        let md = super::super::table(&rows).unwrap();
        let parsed = checked(&md);
        for (i, cells) in rows.into_iter().enumerate() {
            assert_eq!(
                parsed[i + 1].kind,
                Kind::Table {
                    header: false,
                    alignment: Arc::from([Alignment::None; 4]),
                    cells
                }
            );
        }
    }
}
