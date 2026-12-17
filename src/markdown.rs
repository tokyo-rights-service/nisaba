//! Side-effect-free Markdown views and edits in UTF-8 source coordinates.
use anyhow::{Result, bail, ensure};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::{fmt::Write, ops::Range};
pub mod edit;
pub mod paste;
pub mod render;
pub mod syntax;

fn parse(text: &str) -> Parser<'_> {
    Parser::new_ext(
        text,
        Options::ENABLE_GFM
            | Options::ENABLE_TABLES
            | Options::ENABLE_TASKLISTS
            | Options::ENABLE_STRIKETHROUGH
            | Options::ENABLE_FOOTNOTES
            | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS,
    )
}

/// Verify that explicit paste produced a table in the document, not
/// literal text inside a code fence or metadata.
pub fn table_at(text: &str, start: usize) -> bool {
    render::events(text)
        .take_while(|(_, r)| r.start <= start)
        .any(|(event, r)| r.start == start && matches!(event, Event::Start(Tag::Table(_))))
}

/// Plain text only. Image alt text and link labels are kept; there is no
/// resource loader and neither raw HTML nor links become executable.
pub fn preview(text: &str) -> String {
    let mut out = String::new();
    let mut lists = Vec::new();
    let mut first_cell = true;
    let mut events = render::events(text).map(|(event, _)| event).peekable();
    while let Some(event) = events.next() {
        match event {
            Event::Text(s) | Event::Code(s) => out.push_str(&s),
            Event::SoftBreak | Event::HardBreak => out.push('\n'),
            Event::Start(Tag::List(number)) => {
                line_break(&mut out);
                lists.push(number);
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                line_break(&mut out);
                out.push_str(&"  ".repeat(lists.len().saturating_sub(1)));
                if let Some(Some(n)) = lists.last_mut() {
                    write!(out, "{n}. ").unwrap();
                    *n += 1;
                } else if !matches!(events.peek(), Some(Event::TaskListMarker(_))) {
                    out.push_str("• ");
                }
            }
            Event::TaskListMarker(done) => out.push_str(if done { "☑ " } else { "☐ " }),
            Event::Start(Tag::TableHead | Tag::TableRow) => first_cell = true,
            Event::Start(Tag::TableCell) => {
                if !first_cell {
                    out.push('\t');
                }
                first_cell = false;
            }
            Event::Start(Tag::FootnoteDefinition(label)) => write!(out, "[{label}] ").unwrap(),
            Event::FootnoteReference(label) => write!(out, "[{label}]").unwrap(),
            Event::Rule => out.push_str("────\n"),
            Event::InlineHtml(tag) if matches!(tag.as_ref(), "<br>" | "<br/>" | "<br />") => {
                out.push('\n')
            }
            Event::End(TagEnd::TableRow | TagEnd::TableHead) => out.push('\n'),
            Event::End(
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::CodeBlock
                | TagEnd::Item
                | TagEnd::MetadataBlock(_),
            ) => line_break(&mut out),
            _ => {}
        }
    }
    out
}

fn line_break(out: &mut String) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}

/// Toggle the task on the given physical line. Checking parser events prevents
/// matching a literal "- [ ]" inside code fences or indented code.
pub fn toggle_task(text: &str, cursor: usize) -> Result<(Range<usize>, String)> {
    ensure!(
        text.is_char_boundary(cursor),
        tr!(
            "カーソル位置が無効です",
            "Invalid cursor position",
            "光标位置无效",
            "커서 위치가 올바르지 않습니다"
        )
    );
    let start = text[..cursor].rfind(['\n', '\r']).map_or(0, |i| i + 1);
    let end = text[cursor..]
        .find(['\n', '\r'])
        .map_or(text.len(), |i| cursor + i);
    for (event, range) in render::events(text) {
        if range.start > end {
            break;
        }
        if let Event::TaskListMarker(done) = event
            && range.start >= start
            && let Some(offset) = text[range.clone()].find('[')
        {
            let pos = range.start + offset + 1;
            return Ok((pos..pos + 1, if done { " " } else { "x" }.to_owned()));
        }
    }
    bail!(tr!(
        "この行にチェック項目はありません",
        "This line has no checklist item",
        "此行没有复选项",
        "이 줄에 체크리스트 항목이 없습니다"
    ))
}

/// Default paste never consumes the first data row or converts newlines
/// without confirmation.
pub fn table(rows: &[Vec<String>]) -> Result<String> {
    table_with_options(rows, false, false)
}

pub fn table_with_options(
    rows: &[Vec<String>],
    first_row_header: bool,
    allow_breaks: bool,
) -> Result<String> {
    let width = rows.first().map_or(0, Vec::len);
    ensure!(
        width > 0,
        tr!(
            "貼り付けるセルがありません",
            "No cells to paste",
            "没有可粘贴的单元格",
            "붙여넣을 셀이 없습니다"
        )
    );
    ensure!(
        rows.iter().all(|row| row.len() == width),
        tr!(
            "列数が一致しません",
            "Column count mismatch",
            "列数不一致",
            "열 수가 일치하지 않습니다"
        )
    );
    let mut out = String::new();
    let body = if first_row_header {
        write_row(&mut out, &rows[0], allow_breaks)?;
        &rows[1..]
    } else {
        out.push('|');
        for i in 1..=width {
            write!(out, " 列{i} |")?;
        }
        out.push('\n');
        rows
    };
    out.push('|');
    for _ in 0..width {
        out.push_str(" --- |");
    }
    out.push('\n');
    for row in body {
        write_row(&mut out, row, allow_breaks)?;
    }
    Ok(out)
}

fn write_row(out: &mut String, row: &[String], allow_breaks: bool) -> Result<()> {
    out.push('|');
    for cell in row {
        out.push(' ');
        let mut chars = cell.char_indices().peekable();
        while let Some((idx, ch)) = chars.next() {
            match ch {
                '\r' | '\n' => {
                    ensure!(
                        allow_breaks,
                        tr!(
                            "セル内改行を <br> に変換するには確認が必要です",
                            "Confirm conversion of line breaks in cells to <br>",
                            "将单元格内换行转换为 <br> 需要确认",
                            "셀 안의 줄 바꿈을 <br>로 변환하려면 확인이 필요합니다"
                        )
                    );
                    if ch == '\r' {
                        chars.next_if(|(_, c)| *c == '\n');
                    }
                    out.push_str("<br>");
                }
                ' ' if idx == 0 || chars.peek().is_none() => out.push_str("&#32;"),
                '\t' => out.push_str("&#9;"),
                '\0' => bail!(tr!(
                    "NUL を含む値は Markdown 表に変換できません",
                    "Values containing NUL cannot be converted to a Markdown table",
                    "无法将包含 NUL 的值转换为 Markdown 表格",
                    "NUL이 포함된 값은 Markdown 표로 변환할 수 없습니다"
                )),
                '\\' | '|' | '`' | '*' | '_' | '~' | '<' | '>' | '[' | ']' | '&' => {
                    out.push('\\');
                    out.push(ch);
                }
                _ => out.push(ch),
            }
        }
        out.push_str(" |");
    }
    out.push('\n');
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_toggle_and_preview_preserve_source_ranges() -> Result<()> {
        let text = "# 定例会\r\n\r\n- [ ] 修正\n説明  \n続き\n\n|列|値|\n|---|---|\n|甲|乙|\n\n~~~text\n- [ ] 例\n|a|b|\n~~~";
        let view = preview(text);
        assert!(view.contains("定例会\n☐ 修正\n説明\n続き"));
        assert!(view.contains("列\t値\n甲\t乙\n"));
        assert!(view.contains("- [ ] 例\n|a|b|"));
        assert!(toggle_task(text, text.find('例').unwrap()).is_err());
        assert!(toggle_task(text, text.rfind('例').unwrap()).is_err());
        let (range, patch) = toggle_task(text, text.find('修').unwrap())?;
        let mut next = text.to_owned();
        next.replace_range(range, &patch);
        assert_eq!(next, text.replacen("[ ]", "[x]", 1));
        assert!(preview(&next).contains("☑ 修正"));
        let (range, patch) = toggle_task(&next, next.find('修').unwrap())?;
        next.replace_range(range, &patch);
        assert_eq!(next, text);
        Ok(())
    }

    #[test]
    fn links_and_images_are_inert() {
        let out = preview(
            "![表紙](file:///book.png) [資料](https://example.org)\n\n<script>bad()</script>",
        );
        assert_eq!(out.trim(), "表紙 資料");
    }

    #[test]
    fn table_paste_preserves_data_and_literal_punctuation() -> Result<()> {
        let rows = vec![
            vec!["00123".into(), "麦|秋".into(), "".into(), "12500".into()],
            vec![
                " \\| ".into(),
                "**字**".into(),
                "[資料](x)".into(),
                "<script>".into(),
            ],
        ];
        let markdown = table(&rows)?;
        assert!(markdown.contains("| 00123 | 麦\\|秋 |  | 12500 |"));
        let out = preview(&markdown);
        let data: Vec<_> = out.lines().skip(1).collect();
        assert_eq!(data, rows.iter().map(|r| r.join("\t")).collect::<Vec<_>>());
        Ok(())
    }

    #[test]
    fn header_and_newline_conversion_are_explicit() -> Result<()> {
        assert!(table(&[]).is_err());
        assert!(table(&[vec!["a".into()], vec![]]).is_err());
        let rows = [vec!["項目".into()], vec!["1\r\n2".into()]];
        assert!(table(&rows).is_err());
        assert_eq!(
            table_with_options(&rows, true, true)?,
            "| 項目 |\n| --- |\n| 1<br>2 |\n"
        );
        Ok(())
    }
}
