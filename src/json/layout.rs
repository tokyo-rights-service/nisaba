//! Rearrange whitespace between tokens. Copy the tokens themselves verbatim,
//! including comments, number spellings, escapes, duplicate keys and commas.

use super::{Analysis, Dialect, analyze};
use anyhow::{Result, bail, ensure};

const MAX_OUTPUT: usize = 8 * 1024 * 1024;

pub fn format(text: &str, pretty: bool) -> Result<String> {
    format_with_indent(text, pretty, 2)
}

pub fn format_with_indent(text: &str, pretty: bool, width: usize) -> Result<String> {
    format_document(text, Dialect::Json, pretty, width)
}

fn validated(text: &str, dialect: Dialect) -> Result<Analysis> {
    let tree = analyze(text, dialect);
    if let Some(issue) = tree.issues.iter().find(|issue| !issue.warning) {
        bail!(trf!(
            "{}行 {}列　{}",
            "Line {}, column {} · {}",
            "第 {} 行第 {} 列　{}",
            "{}행 {}열　{}",
            issue.line,
            issue.column,
            issue.message
        ));
    }
    ensure!(
        !tree.nodes.is_empty(),
        tr!(
            "JSON の値がありません",
            "Missing JSON value",
            "缺少 JSON 值",
            "JSON 값이 없습니다"
        )
    );
    Ok(tree)
}

pub fn format_document(text: &str, dialect: Dialect, pretty: bool, width: usize) -> Result<String> {
    ensure!(
        matches!(width, 2 | 4 | 8),
        tr!(
            "インデントの幅が不正です",
            "Invalid indentation width",
            "缩进宽度无效",
            "들여쓰기 너비가 올바르지 않습니다"
        )
    );
    ensure!(
        !(dialect.lines() && pretty),
        tr!(
            "JSONL・NDJSON は1行1件のため、複数行に整形できません",
            "JSONL and NDJSON require one record per line. Multiline formatting is unavailable.",
            "JSONL 和 NDJSON 每行一条记录，无法格式化为多行。",
            "JSONL과 NDJSON은 한 줄에 한 레코드만 허용하므로 여러 줄로 정렬할 수 없습니다."
        )
    );
    let tree = validated(text, dialect)?;
    let newline = match text.find(['\r', '\n']).map(|i| &text[i..]) {
        Some(s) if s.starts_with("\r\n") => "\r\n",
        Some(s) if s.starts_with('\r') => "\r",
        _ => "\n",
    };
    let mut out = String::with_capacity(text.len().min(MAX_OUTPUT));
    let mut pos = 0;
    // The gaps between roots contain every JSONL record separator, including
    // blank lines. Leading and trailing trivia belong to the document too.
    for root in tree.nodes.iter().filter(|n| n.depth == 0) {
        check_size(out.len() + (root.range.start - pos))?;
        out.push_str(&text[pos..root.range.start]);
        write_value(&mut out, &text[root.range.clone()], pretty, width, newline)?;
        pos = root.range.end;
    }
    check_size(out.len() + (text.len() - pos))?;
    out.push_str(&text[pos..]);
    drop(tree);

    // For two valid documents, equality of *all* tokens is stronger than
    // comparing decoded maps, which can lose duplicates and precise numbers.
    validated(&out, dialect)?;
    let spelling = |(_, token)| token;
    ensure!(
        tokens(text).map(spelling).eq(tokens(&out).map(spelling)),
        tr!(
            "変換後の JSON が原文と一致しないため中止しました",
            "Stopped because the converted JSON differs from the source",
            "转换后的 JSON 与源文本不一致，已停止",
            "변환한 JSON이 원문과 달라 중단했습니다"
        )
    );
    Ok(out)
}

fn check_size(bytes: usize) -> Result<()> {
    ensure!(
        bytes <= MAX_OUTPUT,
        tr!(
            "変換後の JSON が 8 MiB を超えるため中止しました",
            "Stopped because the converted JSON exceeds 8 MiB",
            "转换后的 JSON 超过 8 MiB，已停止",
            "변환한 JSON이 8 MiB를 넘어 중단했습니다"
        )
    );
    Ok(())
}

// Both callers work with syntactically validated input. Include the original
// line terminator in a line comment so compaction cannot swallow the next token.
fn tokens(mut text: &str) -> impl Iterator<Item = (&str, &str)> {
    std::iter::from_fn(move || {
        let before = text;
        text = text.trim_start_matches([' ', '\t', '\n', '\r']);
        let gap = &before[..before.len() - text.len()];
        let end = match text.as_bytes().first()? {
            b'"' => {
                let mut escape = false;
                let mut end = text.len();
                for (i, byte) in text.bytes().enumerate().skip(1) {
                    if !escape && byte == b'"' {
                        end = i + 1;
                        break;
                    }
                    escape = !escape && byte == b'\\';
                }
                end
            }
            b'/' if text.starts_with("//") => text.find(['\r', '\n']).map_or(text.len(), |i| {
                i + if text[i..].starts_with("\r\n") { 2 } else { 1 }
            }),
            b'/' => text[2..].find("*/").map_or(text.len(), |i| i + 4),
            b'{' | b'}' | b'[' | b']' | b',' | b':' => 1,
            _ => text
                .find([' ', '\t', '\n', '\r', '/', '}', ']', ','])
                .unwrap_or(text.len()),
        };
        let (token, rest) = text.split_at(end);
        text = rest;
        Some((gap, token))
    })
}

fn write_value(
    out: &mut String,
    text: &str,
    pretty: bool,
    width: usize,
    newline: &str,
) -> Result<()> {
    let mut depth = 0usize;
    let mut previous = "";
    for (gap, token) in tokens(text) {
        let closing = matches!(token, "}" | "]");
        if closing {
            depth -= 1;
        }
        if pretty {
            let after_open = matches!(previous, "{" | "[");
            let line_comment = previous.starts_with("//");
            // Keep an end-of-line note attached to its field, and a standalone
            // comment on its own line.
            let separate = gap.contains(['\r', '\n']);
            let same_line = token.starts_with("//") && !separate;
            let comment_break = separate && (token.starts_with('/') || previous.starts_with("/*"));
            if line_comment
                || after_open != closing
                || (previous == "," && !same_line)
                || comment_break
            {
                if !line_comment {
                    out.push_str(newline);
                }
                let spaces = depth * width;
                check_size(out.len() + spaces)?;
                out.extend(std::iter::repeat_n(' ', spaces));
            } else if previous == ":"
                || token.starts_with('/')
                || (previous.starts_with("/*") && !matches!(token, ":" | ","))
            {
                out.push(' ');
            }
        }
        if matches!(token, "{" | "[") {
            depth += 1;
        }
        check_size(out.len() + token.len())?;
        out.push_str(token);
        previous = token;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jsonc_keeps_comments_commas_escapes_and_numbers() -> Result<()> {
        let text = concat!(
            "// 冒頭\r\n { /* \"}[] */ \"x\" :1.00 , // 末尾  \n",
            r#" "x": ["//\"/*", "\u9ea6", -0, 1E+400, ], "#,
            "/*一\r\n二*/ } // 終端"
        );
        let compact = concat!(
            "// 冒頭\r\n {/* \"}[] */\"x\":1.00,// 末尾  \n",
            r#""x":["//\"/*","\u9ea6",-0,1E+400,],"#,
            "/*一\r\n二*/} // 終端"
        );
        let pretty = format_document(text, Dialect::Jsonc, true, 4)?;
        assert!(pretty.contains("\r\n    /* \"}[] */"));
        assert!(pretty.contains("1.00, // 末尾  \n    \"x\""));
        assert_eq!(format_document(&pretty, Dialect::Jsonc, true, 4)?, pretty);
        assert_eq!(format_document(&pretty, Dialect::Jsonc, false, 4)?, compact);
        assert!(format(text, true).is_err());
        Ok(())
    }

    #[test]
    fn jsonc_comments_before_punctuation_keep_their_endings() -> Result<()> {
        let text = "{ \"x\" // キー\r: [1 // 1\r\n,2 // 2\n] // 値\n}";
        let expected = "{\"x\"// キー\r:[1// 1\r\n,2// 2\n]// 値\n}";
        for pretty in [true, false] {
            let value = format_document(text, Dialect::Jsonc, pretty, 2)?;
            assert_eq!(format_document(&value, Dialect::Jsonc, false, 2)?, expected);
        }
        Ok(())
    }

    #[test]
    fn record_boundaries_blank_lines_and_outer_spaces_survive() -> Result<()> {
        for dialect in [Dialect::Jsonl, Dialect::Ndjson] {
            let input = "  { \"a\" : \"麦\" } \r\n \t\n[ 1.00 , -0 ]\rtrue\r\n";
            let expected = "  {\"a\":\"麦\"} \r\n \t\n[1.00,-0]\rtrue\r\n";
            assert_eq!(format_document(input, dialect, false, 2)?, expected);
            assert!(format_document(input, dialect, true, 2).is_err());
            assert!(format_document("[]\n[1,]\n[ 2 ]", dialect, false, 2).is_err());
        }
        Ok(())
    }

    #[test]
    fn unsafe_or_invalid_transformations_are_rejected() {
        assert!(format_document("[] /*", Dialect::Jsonc, false, 2).is_err());
        assert!(format_document("{\"a\":1,}", Dialect::Json, false, 2).is_err());
        assert!(format_document("[//]", Dialect::Jsonc, true, 2).is_err());
        assert!(format("[ 1 2 ]", false).is_err());
        let deep = format!(
            "{}{}0{}",
            "[".repeat(96),
            "0,".repeat(12_000),
            "]".repeat(96)
        );
        assert!(
            format_with_indent(&deep, true, 8)
                .unwrap_err()
                .to_string()
                .contains("8 MiB")
        );
    }
}
