//! Conservative inference for text files with no explicit table format.
use super::{Dialect, IssueKind, consume_newline};

/// Compare complete logical records in a decoded sample. Pass `eof = false`
/// when more input follows so a cut field cannot vote for either format.
pub fn detect_delimiter(sample: &str, eof: bool) -> Option<char> {
    let csv = support(sample, ',', eof);
    let tsv = support(sample, '\t', eof);
    match csv.cmp(&tsv) {
        std::cmp::Ordering::Greater => Some(','),
        std::cmp::Ordering::Less => Some('\t'),
        std::cmp::Ordering::Equal => None,
    }
}

#[derive(Clone, Copy, Default)]
struct Shape {
    columns: usize,
    tabular: bool,
    quoted: bool,
}

// Compare the number of regular rows, then well-formed quoting. Scan with
// the editor's CSV dialect, without decoding fields or materializing a table.
fn support(text: &str, delimiter: char, eof: bool) -> Option<(usize, bool)> {
    if !text.contains(delimiter) {
        return None;
    }
    let dialect = Dialect {
        delimiter,
        simple: false,
    };
    let mut sample = [Shape::default(); 32];
    let mut rows = 0;
    let (mut at, mut line) = (0, 1);
    'records: while at < text.len() && rows < sample.len() {
        let start = at;
        let mut columns = 0;
        let mut populated = 0;
        let mut spaced = true;
        let mut numeric = false;
        let mut has_quote = false;
        loop {
            let (range, quoted, more) = match dialect.scan_field(text, &mut at, &mut line) {
                Ok(field) => field,
                Err(IssueKind::UnclosedQuote) if !eof => break 'records,
                Err(_) => return None,
            };
            let field = &text[range];
            if columns > 0 && !field.starts_with(' ') {
                spaced = false;
            }
            columns += 1;
            let value = field.trim();
            populated += usize::from(!value.is_empty());
            has_quote |= quoted;
            numeric |= value.starts_with(|c: char| c.is_ascii_digit());
            if !more {
                break;
            }
        }
        if !eof && matches!(&text.as_bytes()[at..], b"" | b"\r") {
            break;
        }
        let record = text[start..at].trim();
        if at < text.len() {
            consume_newline(text.as_bytes(), &mut at, &mut line);
        }
        if record.is_empty() {
            continue;
        }
        // Repeated indentation, JSON lines and "Hello, world" paragraphs
        // can all have perfectly regular separator counts.
        let content = record.trim_end_matches(',');
        let json = (content.starts_with('{') && content.ends_with('}'))
            || (content.starts_with('[') && content.ends_with(']'));
        sample[rows] = Shape {
            columns,
            tabular: !json
                && populated >= 2
                && (delimiter == '\t' || !spaced || has_quote || numeric || columns > 2),
            quoted: has_quote,
        };
        rows += 1;
    }
    if rows < 2 {
        return None;
    }
    let sample = &mut sample[..rows];
    sample.sort_unstable_by_key(|r| r.columns);
    let regular = sample
        .chunk_by(|a, b| a.columns == b.columns)
        .find(|group| group[0].columns > 1 && group.len() * 4 >= rows * 3)?;
    regular
        .iter()
        .any(|r| r.tabular)
        .then(|| (regular.len(), regular.iter().any(|r| r.quoted)))
}

#[cfg(test)]
mod tests {
    use super::detect_delimiter;

    #[test]
    fn compares_logical_records_including_quotes_and_blank_lines() {
        for (text, expected) in [
            ("id,name\r\n001,麦穂", ','),
            ("a,\"x\ty\"\nb,\"c\td\"", ','),
            ("a\t\"x,y\"\nb\t\"c,d\"", '\t'),
            ("名前, 年齢\n山田, 20", ','),
            ("\r\nid\tname\tqty\r001\t\"a,b\"\t3\r\r002\tx,y\t4\r", '\t'),
            (
                "\"code\",\"note\"\n1,\"hi\t\"\"there\"\"\r\ncontinued\"",
                ',',
            ),
            ("id\tcomment\n1\t\"two\nlines, with commas\"", '\t'),
            ("a,b,c\n1,2,3\n4,5\n6,,8", ','),
            ("a,b,\n1,2,", ','),
            ("item\tprice\nA\t1,000\nB\t2,000\nC\t3,000", '\t'),
        ] {
            assert_eq!(detect_delimiter(text, true), Some(expected), "{text:?}");
        }
    }

    #[test]
    fn ambiguous_or_malformed_notes_stay_text() {
        for text in [
            "",
            "a,b,c\n",
            "a\tb",
            "one,two\nthree",
            "a,b\nx,y,z",
            "hello, world.\r\nGoodbye, everyone.",
            "a,b,c\nHello, world.\nGoodbye, everyone.\nSee you, friends.",
            "\tfirst\n\tsecond",
            "  text\n  more",
            "a,b\tc\n1,2\t3",
            "\"one,two\"\n\"three,four\"",
            "a,b\nx,y\nz,\"unclosed",
            "a,b\nx,y\nz,\"bad\"quote",
            "{\"id\":1,\"n\":2}\n{\"id\":3,\"n\":4}",
        ] {
            assert_eq!(detect_delimiter(text, true), None, "{text:?}");
        }
    }

    #[test]
    fn sample_end_is_not_a_record_boundary() {
        assert_eq!(detect_delimiter("a,b\nc,d", false), None);
        assert_eq!(detect_delimiter("a,b\nc,d\r", false), None);
        for tail in ["a,b,c", "\"a\nb", "a,b,c\r", ""] {
            assert_eq!(
                detect_delimiter(&format!("a,b\nc,d\r\n{tail}"), false),
                Some(',')
            );
        }
    }
}
