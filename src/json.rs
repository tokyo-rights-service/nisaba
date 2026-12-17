//! JSON-family indexes over the original UTF-8 source. Nodes own positions,
//! not serialized values, so editing does not normalize unrelated tokens.
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
};

pub mod layout;
pub use layout::{format, format_document, format_with_indent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    Json,
    Jsonc,
    Jsonl,
    Ndjson,
}

impl Dialect {
    pub fn lines(self) -> bool {
        matches!(self, Self::Jsonl | Self::Ndjson)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Object,
    Array,
    String,
    Number,
    Bool,
    Null,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// Path within one root. JSONL records have independent paths.
    pub path: String,
    pub key: String,
    pub key_range: Option<Range<usize>>,
    pub range: Range<usize>,
    pub kind: Kind,
    pub depth: usize,
    /// Physical line of the value, starting at one.
    pub line: usize,
    /// Exclusive end of this subtree in Analysis.nodes.
    pub end: usize,
    /// The path is ambiguous, possibly because an ancestor key was repeated.
    pub duplicate: bool,
    source: u64,
    dialect: Dialect,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub line: usize,
    pub column: usize,
    pub range: Range<usize>,
    pub message: String,
    pub warning: bool,
}

#[derive(Debug, Default)]
pub struct Analysis {
    pub nodes: Vec<Node>,
    pub issues: Vec<Issue>,
}

fn fingerprint(text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

fn whitespace(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\r' | '\n')
}

const MAX_NODES: usize = 500_000;
const MAX_PATH_BYTES: usize = 32 * 1024 * 1024;
const MAX_ISSUES: usize = 10_000;

struct Index<'a> {
    text: &'a str,
    dialect: Dialect,
    source: u64,
    pos: usize,
    limit: usize,
    line: usize,
    column: usize,
    output: Analysis,
    path_bytes: usize,
}

impl Index<'_> {
    fn rest(&self) -> &str {
        &self.text[self.pos..self.limit]
    }

    fn byte(&self) -> Option<u8> {
        self.rest().as_bytes().first().copied()
    }

    fn advance(&mut self, len: usize) {
        let end = self.pos + len;
        self.column += self.text[self.pos..end].chars().count();
        self.pos = end;
    }

    fn newline(&mut self) {
        self.pos += if self.text[self.pos..].starts_with("\r\n") {
            2
        } else {
            1
        };
        self.line += 1;
        self.column = 1;
    }

    fn report(
        &mut self,
        line: usize,
        column: usize,
        range: Range<usize>,
        message: &str,
        warning: bool,
    ) {
        let issues = &mut self.output.issues;
        if let Some(summary) = issues.get_mut(MAX_ISSUES) {
            // Never let a long list of warnings hide a syntax error. Keep
            // the location of the first omitted error available for jumps.
            if summary.warning && !warning {
                summary.warning = false;
                summary.line = line;
                summary.column = column;
                summary.range = range;
            }
            return;
        }
        let message = if issues.len() == MAX_ISSUES {
            tr!(
                "以降の診断を省略しました",
                "Further diagnostics omitted",
                "已省略后续诊断",
                "이후 진단은 생략했습니다"
            )
        } else {
            message
        };
        issues.push(Issue {
            line,
            column,
            range,
            message: message.into(),
            warning,
        });
    }

    fn peek(&mut self) -> Result<Option<u8>> {
        loop {
            match self.byte() {
                Some(b' ' | b'\t') => self.advance(1),
                Some(b'\r' | b'\n') => self.newline(),
                Some(b'/') if self.dialect == Dialect::Jsonc && self.rest().starts_with("//") => {
                    self.advance(self.rest().find(['\r', '\n']).unwrap_or(self.rest().len()));
                }
                Some(b'/') if self.dialect == Dialect::Jsonc && self.rest().starts_with("/*") => {
                    let end = self.pos
                        + 4
                        + self.rest()[2..].find("*/").context(tr!(
                            "ブロックコメントが閉じていません",
                            "Unclosed block comment",
                            "块注释未闭合",
                            "블록 주석이 닫히지 않았습니다"
                        ))?;
                    while let Some(n) = self.text[self.pos..end].find(['\r', '\n']) {
                        self.pos += n;
                        self.newline();
                    }
                    self.advance(end - self.pos);
                }
                ch => return Ok(ch),
            }
        }
    }

    fn take(&mut self, byte: u8) -> Result<bool> {
        let found = self.peek()? == Some(byte);
        if found {
            self.advance(1)
        }
        Ok(found)
    }

    // Parse strings individually to validate escapes and surrogate pairs.
    fn string(&mut self) -> Result<String> {
        let mut tokens = serde_json::Deserializer::from_str(self.rest()).into_iter::<String>();
        match tokens.next().context(tr!(
            "文字列が必要です",
            "Expected a string",
            "应为字符串",
            "문자열이 필요합니다"
        ))? {
            Ok(value) => {
                self.advance(tokens.byte_offset());
                Ok(value)
            }
            Err(err) => {
                let at = if err.is_eof() || err.line() > 1 {
                    self.rest().len()
                } else {
                    err.column().saturating_sub(1)
                };
                let at = self.rest().floor_char_boundary(at.min(self.rest().len()));
                self.advance(self.rest()[..at].find(['\r', '\n']).unwrap_or(at));
                bail!(tr!(
                    "文字列の引用符とエスケープを確認してください",
                    "Check quotes and escapes in the string",
                    "请检查字符串的引号和转义字符",
                    "문자열의 따옴표와 이스케이프 문자를 확인하세요"
                ));
            }
        }
    }

    // Keep the exact numeric spelling, including arbitrarily large exponents.
    // An immediately following JSONC comment is a valid token separator.
    fn digits(&mut self) -> Result<()> {
        let n = self.rest().bytes().take_while(u8::is_ascii_digit).count();
        ensure!(
            n > 0,
            tr!(
                "数字が必要です",
                "Expected a digit",
                "应为数字",
                "숫자가 필요합니다"
            )
        );
        self.advance(n);
        Ok(())
    }

    fn number(&mut self) -> Result<()> {
        if self.byte() == Some(b'-') {
            self.advance(1)
        }
        if self.byte() == Some(b'0') {
            self.advance(1);
        } else {
            self.digits()?;
        }
        if self.byte() == Some(b'.') {
            self.advance(1);
            self.digits()?;
        }
        if matches!(self.byte(), Some(b'e' | b'E')) {
            self.advance(1);
            if matches!(self.byte(), Some(b'+' | b'-')) {
                self.advance(1)
            }
            self.digits()?;
        }
        Ok(())
    }

    fn value(
        &mut self,
        path: String,
        key: String,
        key_range: Option<Range<usize>>,
        depth: usize,
    ) -> Result<()> {
        self.path_bytes += path.len();
        ensure!(
            depth <= 128,
            tr!(
                "JSON の階層が深すぎます",
                "JSON nesting is too deep",
                "JSON 嵌套过深",
                "JSON 중첩이 너무 깊습니다"
            )
        );
        ensure!(
            self.output.nodes.len() < MAX_NODES && self.path_bytes <= MAX_PATH_BYTES,
            tr!(
                "ツリー表示の上限を超えました。原文で編集してください",
                "Tree view limit exceeded. Edit the source.",
                "已超出树视图上限。请编辑源文本。",
                "트리 보기 한도를 넘었습니다. 원문을 편집하세요."
            )
        );
        let first = self.peek()?.context(tr!(
            "値が必要です",
            "Expected a value",
            "缺少值",
            "값이 필요합니다"
        ))?;
        let start = self.pos;
        let kind = match first {
            b'{' => Kind::Object,
            b'[' => Kind::Array,
            b'"' => Kind::String,
            b't' | b'f' => Kind::Bool,
            b'n' => Kind::Null,
            b'-' | b'0'..=b'9' => Kind::Number,
            _ => bail!(tr!(
                "JSON の値が必要です",
                "Expected a JSON value",
                "应为 JSON 值",
                "JSON 값이 필요합니다"
            )),
        };
        let index = self.output.nodes.len();
        self.output.nodes.push(Node {
            range: start..start,
            path,
            key,
            key_range,
            depth,
            line: self.line,
            end: 0,
            kind,
            duplicate: false,
            source: self.source,
            dialect: self.dialect,
        });
        match kind {
            Kind::Object | Kind::Array => self.container(index, depth, kind == Kind::Object)?,
            Kind::String => {
                self.string()?;
            }
            Kind::Number => self.number()?,
            Kind::Bool | Kind::Null => {
                let literal = match first {
                    b't' => "true",
                    b'f' => "false",
                    _ => "null",
                };
                for ch in literal.bytes() {
                    ensure!(
                        self.byte() == Some(ch),
                        tr!(
                            "true、false、null の綴りを確認してください",
                            "Check the spelling of true, false or null",
                            "请检查 true、false 或 null 的拼写",
                            "true, false 또는 null의 철자를 확인하세요"
                        )
                    );
                    self.advance(1);
                }
            }
        }
        self.output.nodes[index].range.end = self.pos;
        self.output.nodes[index].end = self.output.nodes.len();
        Ok(())
    }

    fn container(&mut self, parent: usize, depth: usize, object: bool) -> Result<()> {
        self.advance(1);
        let close = if object { b'}' } else { b']' };
        if self.take(close)? {
            return Ok(());
        }
        let mut seen = HashMap::<String, usize>::new();
        let mut item = 0;
        loop {
            let first = self.output.nodes.len();
            let (key, key_range, previous, path) = if object {
                ensure!(
                    self.peek()? == Some(b'"'),
                    tr!(
                        "キーが必要です",
                        "Expected a key",
                        "缺少键",
                        "키가 필요합니다"
                    )
                );
                let (at, line, column) = (self.pos, self.line, self.column);
                let key = self.string()?;
                let range = at..self.pos;
                let previous = seen.insert(key.clone(), first);
                if previous.is_some() {
                    self.report(
                        line,
                        column,
                        range.clone(),
                        tr!(
                            "重複キーのためパスだけでは区別できません",
                            "Duplicate key. The path alone cannot identify this entry.",
                            "键重复，仅凭路径无法区分此项。",
                            "키가 중복되어 경로만으로 구분할 수 없습니다."
                        ),
                        true,
                    );
                }
                ensure!(
                    self.take(b':')?,
                    tr!(
                        "キーの後にコロンが必要です",
                        "Expected a colon after the key",
                        "键后缺少冒号",
                        "키 뒤에 콜론이 필요합니다"
                    )
                );
                let prefix = &self.output.nodes[parent].path;
                let path = if key.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                    && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    format!("{prefix}.{key}")
                } else {
                    format!("{prefix}[{}]", serde_json::to_string(&key)?)
                };
                (key, Some(range), previous, path)
            } else {
                let key = format!("[{item}]");
                let path = format!("{}{}", self.output.nodes[parent].path, key);
                (key, None, None, path)
            };
            self.value(path, key, key_range, depth + 1)?;
            if let Some(previous) = previous {
                let nodes = &mut self.output.nodes;
                let end = nodes[previous].end;
                for n in &mut nodes[previous..end] {
                    n.duplicate = true;
                }
                for n in &mut nodes[first..] {
                    n.duplicate = true;
                }
            }
            if self.take(close)? {
                return Ok(());
            }
            let (comma, line, column) = (self.pos, self.line, self.column);
            ensure!(
                self.take(b',')?,
                tr!(
                    "カンマか閉じ括弧が必要です",
                    "Expected a comma or closing bracket",
                    "缺少逗号或右括号",
                    "쉼표 또는 닫는 괄호가 필요합니다"
                )
            );
            if self.dialect == Dialect::Jsonc && self.take(close)? {
                self.report(
                    line,
                    column,
                    comma..comma + 1,
                    tr!(
                        "末尾カンマは標準 JSON では使用できません",
                        "Standard JSON does not allow trailing commas",
                        "标准 JSON 不允许末尾逗号",
                        "표준 JSON에서는 후행 쉼표를 사용할 수 없습니다"
                    ),
                    true,
                );
                return Ok(());
            }
            item += 1;
        }
    }

    fn record(&mut self) -> Result<()> {
        let start = self.pos;
        if self.dialect.lines() && self.peek()?.is_none() {
            self.report(
                self.line,
                1,
                start..self.limit,
                tr!(
                    "空のレコードです",
                    "Empty record",
                    "记录为空",
                    "빈 레코드입니다"
                ),
                true,
            );
            return Ok(());
        }
        self.value("$".into(), "$".into(), None, 0)?;
        ensure!(
            self.peek()?.is_none(),
            tr!(
                "値の後に余分な文字があります",
                "Extra characters after the value",
                "值后有多余字符",
                "값 뒤에 불필요한 문자가 있습니다"
            )
        );
        Ok(())
    }
}

/// Every node has an absolute UTF-8 span. A broken record exposes no editable
/// nodes. In line-oriented formats, parsing resumes at the next physical line.
pub fn analyze(text: &str, dialect: Dialect) -> Analysis {
    let mut index = Index {
        text,
        dialect,
        source: fingerprint(text),
        pos: 0,
        limit: text.len(),
        line: 1,
        column: 1,
        output: Analysis::default(),
        path_bytes: 0,
    };
    loop {
        if dialect.lines() {
            index.limit = text[index.pos..]
                .find(['\r', '\n'])
                .map_or(text.len(), |n| index.pos + n);
        }
        let first = index.output.nodes.len();
        let paths = index.path_bytes;
        if let Err(err) = index.record() {
            index.output.nodes.truncate(first);
            index.path_bytes = paths;
            let end = index.pos
                + if index.rest().starts_with("\r\n") {
                    2
                } else {
                    index.rest().chars().next().map_or(0, char::len_utf8)
                };
            index.report(
                index.line,
                index.column,
                index.pos..end,
                &err.to_string(),
                false,
            );
        }
        if index.limit == text.len() {
            break;
        }
        index.pos = index.limit;
        index.newline();
        if index.pos == text.len() {
            break;
        }
    }
    index.output
}

/// Root first, then children in source order. Byte ranges exclude whitespace.
pub fn nodes(text: &str) -> Result<Vec<Node>> {
    let analysis = analyze(text, Dialect::Json);
    if let Some(error) = analysis.issues.iter().find(|i| !i.warning) {
        bail!(trf!(
            "{}行 {}列付近: {}",
            "Near line {}, column {} · {}",
            "第 {} 行第 {} 列附近　{}",
            "{}행 {}열 근처　{}",
            error.line,
            error.column,
            error.message
        ));
    }
    Ok(analysis.nodes)
}

pub fn replacement(text: &str, node: &Node, raw: &str) -> Result<(Range<usize>, String)> {
    replace_value(text, node, raw, Dialect::Json, false)
}

/// Revalidate the exact node and its replacement. The value may contain
/// comments in JSONC, but no leading or trailing comment may escape its span.
pub fn replace_value(
    text: &str,
    node: &Node,
    raw: &str,
    dialect: Dialect,
    allow_type_change: bool,
) -> Result<(Range<usize>, String)> {
    ensure!(
        node.dialect == dialect && node.source == fingerprint(text),
        tr!(
            "原文が変更されました。ツリーを開き直してください",
            "The source changed. Reopen the tree.",
            "源文本已更改，请重新打开树视图。",
            "원문이 변경되었습니다. 트리를 다시 여세요."
        )
    );
    ensure!(
        !dialect.lines() || !raw.contains(['\r', '\n']),
        tr!(
            "1 行の JSON 値を入力してください",
            "Enter a JSON value on one line",
            "请在一行内输入 JSON 值",
            "한 줄로 된 JSON 값을 입력하세요"
        )
    );
    let index = analyze(text, dialect)
        .nodes
        .iter()
        .position(|n| n == node)
        .context(tr!(
            "原文が変更されました。ツリーを開き直してください",
            "The source changed. Reopen the tree.",
            "源文本已更改，请重新打开树视图。",
            "원문이 변경되었습니다. 트리를 다시 여세요."
        ))?;
    let token = raw.trim_matches(whitespace);
    let parsed = analyze(token, dialect);
    if let Some(error) = parsed.issues.iter().find(|i| !i.warning) {
        bail!(trf!(
            "{}行 {}列付近: {}",
            "Near line {}, column {} · {}",
            "第 {} 行第 {} 列附近　{}",
            "{}행 {}열 근처　{}",
            error.line,
            error.column,
            error.message
        ))
    }
    let root = parsed.nodes.first().context(tr!(
        "値が必要です",
        "Expected a value",
        "缺少值",
        "값이 필요합니다"
    ))?;
    ensure!(
        root.range == (0..token.len()),
        tr!(
            "値の外側にコメントを追加できません",
            "Cannot add comments outside the value",
            "无法在值之外添加注释",
            "값 바깥에 주석을 추가할 수 없습니다"
        )
    );
    let kind = root.kind;
    ensure!(
        allow_type_change || kind == node.kind,
        tr!(
            "値の型が異なります",
            "Value type mismatch",
            "值类型不匹配",
            "값의 형식이 다릅니다"
        )
    );
    drop(parsed);
    let mut next = text.to_owned();
    next.replace_range(node.range.clone(), token);
    let edited = analyze(&next, dialect);
    ensure!(
        edited.nodes.get(index).is_some_and(|n| n.range
            == (node.range.start..node.range.start + token.len())
            && n.kind == kind
            && n.path == node.path),
        tr!(
            "編集後の値を確認できません。原文で編集してください",
            "Cannot verify the edited value. Edit the source.",
            "无法确认编辑后的值。请编辑源文本。",
            "편집한 값을 확인할 수 없습니다. 원문을 편집하세요."
        )
    );
    Ok((node.range.clone(), token.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_language_changes_diagnostics_only() -> Result<()> {
        use crate::i18n::{Language, with_language};

        let source = r#"{"麦":"한국어","麦":"简体中文","x":1.00}"#;
        let tree = nodes(source)?;
        let formatted = format_with_indent(source, true, 2)?;
        for (language, expected) in [
            (Language::Ja, "キーが必要です"),
            (Language::En, "Expected a key"),
            (Language::Zh, "缺少键"),
            (Language::Ko, "키가 필요합니다"),
        ] {
            with_language(language, || -> Result<()> {
                let invalid = r#"{"麦":1,?}"#;
                let analysis = analyze(invalid, Dialect::Json);
                let issue = &analysis.issues[0];
                assert_eq!(issue.message, expected);
                assert_eq!(&invalid[issue.range.clone()], "?");
                assert!(nodes(invalid).unwrap_err().to_string().contains(expected));
                assert_eq!(nodes(source)?, tree);
                assert_eq!(format_with_indent(source, true, 2)?, formatted);
                Ok(())
            })?;
        }
        Ok(())
    }

    #[test]
    fn configured_indent_preserves_values_and_line_ending() -> Result<()> {
        let input = "{\r\n\"a\":[1.00,\" x \"]\r\n}";
        let edited = format_with_indent(input, true, 4)?;
        assert_eq!(
            edited,
            "{\r\n    \"a\": [\r\n        1.00,\r\n        \" x \"\r\n    ]\r\n}"
        );
        assert!(format_with_indent(input, true, usize::MAX).is_err());
        Ok(())
    }

    #[test]
    fn edit_only_one_token_and_retain_duplicates() -> Result<()> {
        let text =
            r#"{"works":[{"code":"00123","title":"\u9ea6","price":1.00,"n":null,"n":false}]}"#;
        let tree = nodes(text)?;
        let title = tree.iter().find(|n| n.path == "$.works[0].title").unwrap();
        assert_eq!(&text[title.range.clone()], r#""\u9ea6""#);
        assert_eq!(tree.iter().filter(|n| n.duplicate).count(), 2);
        let (range, patch) = replacement(text, title, r#""黄金の麦""#)?;
        let mut edited = text.to_owned();
        edited.replace_range(range, &patch);
        assert_eq!(edited, text.replace(r"\u9ea6", "黄金の麦"));
        assert!(replacement(&edited, title, r#""旧""#).is_err());
        assert!(replacement(text, title, r#""abc", "x":2"#).is_err());
        assert!(replacement(text, title, "42").is_err());
        Ok(())
    }

    #[test]
    fn duplicate_subtrees_are_patched_by_range() -> Result<()> {
        let text = r#"{"a.b":{"\u7532":1},"a.b":{"甲":1}}"#;
        let tree = nodes(text)?;
        assert_eq!(tree[4].path, r#"$["a.b"]["甲"]"#);
        assert!(tree[2].duplicate && tree[4].duplicate);
        let (range, patch) = replacement(text, &tree[4], "2")?;
        let mut edited = text.to_owned();
        edited.replace_range(range, &patch);
        assert_eq!(edited, r#"{"a.b":{"\u7532":1},"a.b":{"甲":2}}"#);
        Ok(())
    }

    #[test]
    fn valid_formatting_preserves_escapes_and_large_numbers() -> Result<()> {
        let text = r#"{"a":[{},false,1e400,1.000,-0],"a":"x\"},\t","b":"麦"}"#;
        let pretty = format(text, true)?;
        assert!(pretty.contains("\n  \"a\": [\n    {},"));
        assert_eq!(format(&pretty, false)?, text);
        assert_eq!(format("  [1, 2]\r\n", true)?, "  [\r\n  1,\r\n  2\r\n]\r\n");
        Ok(())
    }

    #[test]
    fn invalid_or_incomplete_inputs_do_not_offer_edits() {
        for input in [
            "",
            "{",
            "[1,]",
            "01",
            "[.1]",
            "null false",
            "{\"key\":",
            "[1 2]",
            "[1,\r\n甲]",
            "\"\\q\"",
            "[truefalse]",
        ] {
            assert!(nodes(input).is_err(), "{input}");
        }
        assert!(nodes(&"[".repeat(5000)).is_err());
    }

    #[test]
    fn jsonc_keeps_comment_boundaries_and_trailing_commas() -> Result<()> {
        let text = "// 見出し\r\n{ /*複数\n行*/ \"a.b\" /*注*/ : [1.00/*数*/,\"//\",], //行末\r\"z\":true,\n} /*末尾*/";
        let analysis = analyze(text, Dialect::Jsonc);
        assert_eq!(analysis.issues.len(), 2);
        for issue in &analysis.issues {
            assert!(issue.warning);
            assert_eq!(&text[issue.range.clone()], ",");
        }
        let nodes = &analysis.nodes;
        assert_eq!(nodes.len(), 5);
        assert_eq!(nodes[0].end, 5);
        assert_eq!(nodes[1].end, 4);
        assert_eq!(nodes[1].line, 3);
        assert_eq!(nodes[4].line, 4);
        assert_eq!(nodes[2].depth, 2);
        assert_eq!(nodes[2].key, "[0]");
        assert_eq!(nodes[2].path, r#"$["a.b"][0]"#);
        assert_eq!(&text[nodes[1].key_range.clone().unwrap()], r#""a.b""#);
        assert_eq!(
            &text[nodes[0].range.clone()],
            &text[text.find('{').unwrap()..=text.find('}').unwrap()]
        );
        let (range, value) = replace_value(text, &nodes[2], " -0.10e+99 ", Dialect::Jsonc, false)?;
        let mut edited = text.to_string();
        edited.replace_range(range, &value);
        assert_eq!(edited, text.replace("1.00", "-0.10e+99"));
        assert!(
            replace_value(
                text,
                &nodes[1],
                "[ // note\n0,/* 注 */ ]",
                Dialect::Jsonc,
                false
            )
            .is_ok()
        );
        for raw in ["2/**/", "2//", "/*x*/2", "2/*"] {
            assert!(replace_value(text, &nodes[2], raw, Dialect::Jsonc, false).is_err());
        }
        assert!(analyze(text, Dialect::Json).nodes.is_empty());
        Ok(())
    }

    #[test]
    fn broken_records_do_not_hide_other_lines_or_shift_selections() -> Result<()> {
        let text = "{\"a\":1}\r\n{\"麦\":0, }\n \t\r{\"a\":1}\r\n";
        for dialect in [Dialect::Jsonl, Dialect::Ndjson] {
            let analysis = analyze(text, dialect);
            assert_eq!(analysis.issues.len(), 2);
            let bad = &analysis.issues[0];
            assert!(!bad.warning);
            assert_eq!((bad.line, bad.column), (2, 9));
            assert_eq!(&text[bad.range.clone()], "}");
            let blank = &analysis.issues[1];
            assert!(blank.warning);
            assert_eq!(blank.line, 3);
            assert_eq!(&text[blank.range.clone()], " \t");
            assert_eq!(analysis.nodes.len(), 4);
            assert_eq!(analysis.nodes[0].end, 2);
            assert_eq!(analysis.nodes[2].end, 4);
            let last = &analysis.nodes[3];
            assert_eq!(last.path, "$.a");
            assert_eq!(last.line, 4);
            assert!(!last.duplicate);
            assert!(replace_value(text, last, "false", dialect, false).is_err());
            assert!(replace_value(text, last, "true\nfalse", dialect, true).is_err());
            assert!(replace_value(text, last, "2\r", dialect, true).is_err());
            assert!(replace_value(text, last, "3", Dialect::Json, false).is_err());
            let (range, patch) = replace_value(text, last, "false", dialect, true)?;
            let mut edited = text.to_owned();
            edited.replace_range(range, &patch);
            assert_eq!(edited, "{\"a\":1}\r\n{\"麦\":0, }\n \t\r{\"a\":false}\r\n");
            assert!(replace_value(&edited, &analysis.nodes[1], "2", dialect, false).is_err());
        }
        Ok(())
    }

    #[test]
    fn paths_decode_keys_and_disambiguate_repeated_subtrees() {
        let text = r#"{"\u9ea6":[0],"麦":[1],"ok":true,"麦":[2]}"#;
        let analysis = analyze(text, Dialect::Json);
        assert_eq!(analysis.issues.len(), 2);
        for (i, n) in analysis.nodes.iter().enumerate() {
            assert_eq!(n.duplicate, !matches!(i, 0 | 5));
            if n.depth == 2 {
                assert_eq!(n.path, r#"$["麦"][0]"#)
            }
        }
        let first = &analysis.nodes[1];
        assert_eq!(first.key, "麦");
        assert_eq!(&text[first.key_range.clone().unwrap()], r#""\u9ea6""#);
        let mut wrong = first.clone();
        wrong.range = analysis.nodes[3].range.clone();
        assert!(replacement(text, &wrong, "[]").is_err());
    }

    #[test]
    fn diagnostics_point_to_physical_lines_and_unicode_scalars() {
        for nl in ["\n", "\r", "\r\n"] {
            let broken = format!("{{\"a\":\"麦{nl}続き\"}}");
            let issue = &analyze(&broken, Dialect::Json).issues[0];
            assert_eq!(&broken[issue.range.clone()], nl);
            assert_eq!(
                (issue.line, issue.column, issue.range.start),
                (1, 8, broken.find(nl).unwrap())
            );
        }
        let text = "/* あ\r\nい */\r[\"麦\",🍞]";
        let a = analyze(text, Dialect::Jsonc);
        let error = &a.issues[0];
        assert_eq!((error.line, error.column), (3, 6));
        assert_eq!(&text[error.range.clone()], "🍞");
        for text in [
            "1e+",
            "-",
            "0.0.0",
            "1.//a",
            "[1,,]",
            "0/*",
            r#""\uD800""#,
            r#""\q""#,
            "true false",
            "// no value",
            "{/* unfinished",
        ] {
            let analysis = analyze(text, Dialect::Jsonc);
            assert!(analysis.nodes.is_empty(), "{text}");
            assert!(
                analysis
                    .issues
                    .iter()
                    .any(|i| !i.warning && text.get(i.range.clone()).is_some())
            );
        }
    }

    #[test]
    fn diagnostics_are_bounded_and_cannot_mask_invalid_records() {
        let text = "\n".repeat(MAX_ISSUES + 3) + "? invalid\r\n0";
        let analysis = analyze(&text, Dialect::Jsonl);
        assert_eq!(analysis.issues.len(), MAX_ISSUES + 1);
        let summary = analysis.issues.last().unwrap();
        assert!(!summary.warning);
        assert_eq!(&text[summary.range.clone()], "?");
        assert_eq!(analysis.nodes.len(), 1);
    }
}
