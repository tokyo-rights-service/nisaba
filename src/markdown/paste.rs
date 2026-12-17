//! Explicit table conversion. Clipboard access and document edits stay in the UI.
use super::{render, table_with_options};
use crate::delimited;
use anyhow::{Context, Result, bail, ensure};
use pulldown_cmark::{Event, Tag, TagEnd};

const PASTE_LIMIT: usize = 1024 * 1024;
const SIZE_LIMIT: usize = 8 * PASTE_LIMIT;
const CELL_LIMIT: usize = 100_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Align {
    #[default]
    Default,
    Left,
    Center,
    Right,
}

#[derive(Debug)]
pub struct Converted {
    pub markdown: String,
    /// Input records, including the optional header.
    pub rows: usize,
    pub columns: usize,
    pub has_spaces: bool,
    pub has_breaks: bool,
}

fn check_delimiter(delimiter: char) -> Result<()> {
    ensure!(
        matches!(delimiter, ',' | '\t'),
        tr!(
            "CSV または TSV を選択してください",
            "Select CSV or TSV",
            "请选择 CSV 或 TSV",
            "CSV 또는 TSV를 선택하세요"
        )
    );
    Ok(())
}

pub fn convert(
    text: &str,
    delimiter: char,
    header: bool,
    align: Align,
    allow_breaks: bool,
) -> Result<Converted> {
    check_delimiter(delimiter)?;
    ensure!(
        text.len() <= PASTE_LIMIT,
        tr!(
            "表の貼り付けは 1 MiB までです",
            "Pasted tables are limited to 1 MiB",
            "粘贴的表格不能超过 1 MiB",
            "붙여넣을 표는 최대 1 MiB입니다"
        )
    );
    let index = delimited::index(text, delimiter, false);
    if let Some(issue) = &index.issue {
        bail!(trf!(
            "{} 行目の引用符を確認してください",
            "Check the quotes on line {}",
            "请检查第 {} 行的引号",
            "{}번째 줄의 따옴표를 확인하세요",
            issue.line
        ));
    }
    let columns = index.width;
    ensure!(
        !index.is_empty(),
        tr!(
            "貼り付けるセルがありません",
            "No cells to paste",
            "没有可粘贴的单元格",
            "붙여넣을 셀이 없습니다"
        )
    );
    ensure!(
        columns.saturating_mul(index.len()) <= CELL_LIMIT,
        tr!(
            "表は10万セルまでです",
            "Tables are limited to 100,000 cells",
            "表格最多包含 100,000 个单元格",
            "표는 최대 100,000셀까지 지원합니다"
        )
    );

    let mut rows = Vec::with_capacity(index.len());
    let mut has_spaces = false;
    let mut has_breaks = false;
    for row in 0..index.len() {
        let cells = index.cells(row, 0..columns).context(tr!(
            "表の行を読み取れません",
            "Cannot read the table row",
            "无法读取表格行",
            "표의 행을 읽을 수 없습니다"
        ))?;
        ensure!(
            cells.len() == columns,
            trf!(
                "{} 行目の列数が揃っていません。空欄を区切り文字で明示してください",
                "Line {} has a different column count. Use delimiters to mark empty cells.",
                "第 {} 行的列数不一致。请用分隔符标明空单元格。",
                "{}번째 줄의 열 수가 다릅니다. 빈 셀을 구분자로 표시하세요.",
                index.line(row).unwrap_or(row + 1)
            )
        );
        let values = cells
            .into_iter()
            .map(|cell| {
                let value = cell.value;
                has_spaces |= value.trim_matches([' ', '\t', '　']).len() != value.len();
                has_breaks |= value.contains(['\r', '\n']);
                value
            })
            .collect();
        rows.push(values);
    }
    let mut markdown = table_with_options(&rows, header, allow_breaks)?;
    if align != Align::Default {
        let marker = match align {
            Align::Left => " :--- |",
            Align::Center => " :---: |",
            Align::Right => " ---: |",
            Align::Default => unreachable!(),
        };
        // Embedded line breaks have already been converted to <br>, so
        // only the second physical line is the alignment row.
        let start = markdown.find('\n').context(tr!(
            "見出しがありません",
            "Missing header",
            "缺少表头",
            "머리글이 없습니다"
        ))? + 1;
        let end = start
            + markdown[start..].find('\n').context(tr!(
                "区切り行がありません",
                "Missing separator row",
                "缺少分隔行",
                "구분 행이 없습니다"
            ))?;
        markdown.replace_range(start + 1..end, &marker.repeat(columns));
    }
    ensure!(
        markdown.len() <= SIZE_LIMIT,
        tr!(
            "変換後の表は 8 MiB までです",
            "Converted tables are limited to 8 MiB",
            "转换后的表格不能超过 8 MiB",
            "변환한 표는 최대 8 MiB입니다"
        )
    );
    Ok(Converted {
        markdown,
        rows: rows.len(),
        columns,
        has_spaces,
        has_breaks,
    })
}

/// Copy visible text, including the heading row but excluding the alignment row.
pub fn copy_table(text: &str, at: usize, delimiter: char) -> Result<String> {
    copy(text, at, delimiter, false)
}

/// Preserve cell syntax, omitting only the padding around each field.
pub fn copy_table_source(text: &str, at: usize, delimiter: char) -> Result<String> {
    copy(text, at, delimiter, true)
}

fn copy(text: &str, at: usize, delimiter: char, raw: bool) -> Result<String> {
    check_delimiter(delimiter)?;
    ensure!(
        text.is_char_boundary(at),
        tr!(
            "カーソル位置が無効です",
            "Invalid cursor position",
            "光标位置无效",
            "커서 위치가 올바르지 않습니다"
        )
    );
    ensure!(
        text.len() <= SIZE_LIMIT,
        tr!(
            "表のコピーは 8 MiB 以内の文書で利用できます",
            "Copying tables requires a document of 8 MiB or less",
            "仅可在不超过 8 MiB 的文档中复制表格",
            "표 복사는 8 MiB 이하 문서에서 사용할 수 있습니다"
        )
    );
    let mut events = render::events(text);
    let width = events
        .find_map(|(event, span)| {
            let Event::Start(Tag::Table(columns)) = event else {
                return None;
            };
            // Include the caret after the last cell at EOF, but not a blank line
            // following the table.
            let end = span.start + text[span.clone()].trim_end_matches(['\r', '\n']).len();
            (span.start <= at && at <= end).then_some(columns.len())
        })
        .context(tr!(
            "コピーする Markdown 表の中にカーソルを移動してください",
            "Move the cursor into the Markdown table you want to copy",
            "请将光标移至要复制的 Markdown 表格内",
            "복사하려는 Markdown 표 안으로 커서를 옮기세요"
        ))?;
    let mut result = String::new();
    let mut cell = String::new();
    let mut labels = Vec::new();
    let mut cells: usize = 0;
    let mut row_end = 0;
    let mut last_end = 0;
    for (event, span) in events {
        match event {
            Event::End(TagEnd::Table) => return Ok(result),
            Event::Start(Tag::TableHead | Tag::TableRow) => {
                ensure!(
                    cells.saturating_add(width) <= CELL_LIMIT,
                    tr!(
                        "表は10万セルまでです",
                        "Tables are limited to 100,000 cells",
                        "表格最多包含 100,000 个单元格",
                        "표는 최대 100,000셀까지 지원합니다"
                    )
                );
                if cells != 0 {
                    result.push('\n');
                }
                row_end = span.end;
            }
            Event::Start(Tag::TableCell) => {
                // pulldown-cmark inserts zero-length synthetic cells at the
                // end of a short row. A real empty field precedes a pipe.
                ensure!(
                    span.start < row_end,
                    tr!(
                        "列の足りない行があります。原文を確認してください",
                        "A row has missing columns. Check the source.",
                        "有行缺少列，请检查源文本。",
                        "열이 부족한 행이 있습니다. 원문을 확인하세요."
                    )
                );
                last_end = span.end;
                cell.clear();
                if raw {
                    cell.push_str(text[span].trim_matches([' ', '\t']));
                }
            }
            Event::End(TagEnd::TableCell) => {
                if !cells.is_multiple_of(width) {
                    result.push(delimiter);
                }
                write_field(&mut result, &cell, delimiter, width == 1);
                ensure!(
                    result.len() <= SIZE_LIMIT,
                    tr!(
                        "変換後の表は 8 MiB までです",
                        "Converted tables are limited to 8 MiB",
                        "转换后的表格不能超过 8 MiB",
                        "변환한 표는 최대 8 MiB입니다"
                    )
                );
                cells += 1;
            }
            Event::End(TagEnd::TableHead | TagEnd::TableRow) => {
                // The parser silently drops excess columns. Only the
                // optional closing pipe may follow its last retained cell.
                let tail = text.get(last_end..row_end).context(tr!(
                    "表の列を確認してください",
                    "Check the table columns",
                    "请检查表格的列",
                    "표의 열을 확인하세요"
                ))?;
                ensure!(
                    matches!(tail.trim_ascii(), "" | "|"),
                    tr!(
                        "見出しより列が多い行があります。原文を確認してください",
                        "A row has more columns than the header. Check the source.",
                        "有行的列数超过表头。请检查源文本。",
                        "머리글보다 열이 많은 행이 있습니다. 원문을 확인하세요."
                    )
                );
            }
            _ if raw => (),
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => labels.push(cell.len()),
            Event::End(tag @ (TagEnd::Link | TagEnd::Image)) => {
                if labels.pop() == Some(cell.len()) {
                    cell.push_str(if tag == TagEnd::Link {
                        "［リンク］"
                    } else {
                        "［画像］"
                    });
                }
            }
            Event::Text(s) | Event::Code(s) => cell.push_str(&s),
            Event::FootnoteReference(s) => {
                cell.push('[');
                cell.push_str(&s);
                cell.push(']');
            }
            Event::InlineHtml(tag) if matches!(tag.as_ref(), "<br>" | "<br/>" | "<br />") => {
                cell.push('\n')
            }
            Event::InlineHtml(_) | Event::Html(_) => {
                bail!(tr!(
                    "HTML が含まれています。記法を含めてコピーしてください",
                    "This table contains HTML. Copy it with markup.",
                    "此表格包含 HTML。请连同标记一起复制。",
                    "HTML이 포함되어 있습니다. 마크업과 함께 복사하세요."
                ))
            }
            Event::HardBreak | Event::SoftBreak => cell.push('\n'),
            _ => (),
        }
    }
    bail!(tr!(
        "表の末尾を確認できません",
        "Cannot determine where the table ends",
        "无法确定表格末尾",
        "표의 끝을 확인할 수 없습니다"
    ))
}

fn write_field(out: &mut String, value: &str, delimiter: char, single_column: bool) {
    if value.contains([delimiter, '"', '\r', '\n']) || single_column && value.is_empty() {
        out.push('"');
        out.push_str(&value.replace('"', "\"\""));
        out.push('"');
    } else {
        out.push_str(value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t6_keeps_all_four_fields_under_each_alignment() -> Result<()> {
        let source = "00123\t麦|秋\t\t12500";
        for (align, separator) in [
            (Align::Default, " --- |"),
            (Align::Left, " :--- |"),
            (Align::Center, " :---: |"),
            (Align::Right, " ---: |"),
        ] {
            let table = convert(source, '\t', false, align, false)?;
            assert_eq!((table.rows, table.columns), (1, 4));
            assert!(!table.has_breaks && !table.has_spaces);
            assert_eq!(
                table.markdown,
                format!(
                    "| 列1 | 列2 | 列3 | 列4 |\n|{}\n| 00123 | 麦\\|秋 |  | 12500 |\n",
                    separator.repeat(4)
                )
            );
            let cursor = table.markdown.find('秋').unwrap();
            assert_eq!(
                copy_table(&table.markdown, cursor, '\t')?,
                format!("列1\t列2\t列3\t列4\n{source}")
            );
            assert_eq!(
                copy_table_source(&table.markdown, cursor, ',')?,
                "列1,列2,列3,列4\n00123,麦\\|秋,,12500"
            );
        }
        Ok(())
    }

    #[test]
    fn explicit_breaks_quote_multiline_csv_and_tsv_values() -> Result<()> {
        let source = "コード,作品,金額\r\n00001,\"秋, \"\"風\"\"\r\n続き\",\r00124, 星 ,15\n";
        assert!(convert(source, ',', true, Align::Right, false).is_err());
        let table = convert(source, ',', true, Align::Right, true)?;
        assert_eq!((table.rows, table.columns), (3, 3));
        assert!(table.has_breaks && table.has_spaces);
        assert!(table.markdown.contains("<br>"));
        assert_eq!(
            copy_table(&table.markdown, 0, ',')?,
            "コード,作品,金額\n00001,\"秋, \"\"風\"\"\n続き\",\n00124, 星 ,15"
        );
        assert_eq!(
            copy_table(&table.markdown, 0, '\t')?,
            "コード\t作品\t金額\n00001\t\"秋, \"\"風\"\"\n続き\"\t\n00124\t 星 \t15"
        );
        Ok(())
    }

    #[test]
    fn punctuation_and_blank_records_survive_the_return_trip() -> Result<()> {
        let source = "name\tvalue\n1\t \\| **字** [資料](x) <div> &lt; \n2\t<BR>\n3\t`code`";
        let table = convert(source, '\t', true, Align::Default, false)?;
        assert!(table.has_spaces);
        assert_eq!(copy_table(&table.markdown, 0, '\t')?, source);
        let table = convert("見出し\n\n", '\t', true, Align::Default, false)?;
        assert_eq!(copy_table(&table.markdown, 0, '\t')?, "見出し\n\"\"");
        Ok(())
    }

    #[test]
    fn copy_uses_the_selected_table_not_literal_pipes_in_code() -> Result<()> {
        let source = "~~~md\n|a|b|\n|---|---|\n|q|r|\n~~~\n\n|L|R|\n|---|---|\n|甲|乙|\n\nA|B\r\n---|---\r\n**aa**|[bb](https://example.org)";
        assert!(copy_table(source, source.find('q').unwrap(), ',').is_err());
        assert!(copy_table(source, source.find("\n\nA").unwrap() + 1, ',').is_err());
        assert_eq!(
            copy_table(source, source.find('甲').unwrap(), ',')?,
            "L,R\n甲,乙"
        );
        assert_eq!(copy_table(source, source.len(), ',')?, "A,B\naa,bb");
        assert_eq!(
            copy_table_source(source, source.len(), ',')?,
            "A,B\n**aa**,[bb](https://example.org)"
        );
        Ok(())
    }

    #[test]
    fn yaml_boundaries_and_empty_labels_match_the_preview() -> Result<()> {
        let source = "---\n|a|b|\n|---|---|\n|1|2|\n---\n\n|名前|画像|\n|--|--|\n|[](a)|![](b)|\n";
        assert!(copy_table(source, source.find('1').unwrap(), ',').is_err());
        assert_eq!(
            copy_table(source, source.find('名').unwrap(), ',')?,
            "名前,画像\n［リンク］,［画像］"
        );
        assert_eq!(
            copy_table_source(source, source.find('名').unwrap(), ',')?,
            "名前,画像\n[](a),![](b)"
        );
        Ok(())
    }

    #[test]
    fn literal_symbols_and_quoted_tabs_do_not_change_cell_boundaries() -> Result<()> {
        let symbols = [
            "\\", "|", "*", "_", "<br>", "&lt;", " ", "`", "\t", "Ｚ", "!", "(", ")", "[", "]",
            "\"",
        ];
        let mut expected = vec![String::from("値")];
        for a in symbols {
            for b in symbols {
                expected.push(format!("{a}{b}"));
            }
        }
        let csv = expected
            .iter()
            .map(|v| format!("\"{}\"", v.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join("\r\n");
        let table = convert(&csv, ',', true, Align::Default, false)?;
        let tsv = copy_table(&table.markdown, 0, '\t')?;
        let parsed = delimited::parse(&tsv, '\t', false);
        assert_eq!(parsed.width, 1);
        assert_eq!(parsed.rows.len(), expected.len());
        for (row, value) in parsed.rows.iter().zip(expected) {
            assert_eq!(row.cells[0].value, value);
        }
        Ok(())
    }

    #[test]
    fn refuse_lossy_or_excessive_conversions() {
        for text in ["", "a,b\n1", "a,b\n1,2,3", "a,\"quoted", "nul\0"] {
            assert!(
                convert(text, ',', false, Align::Default, true).is_err(),
                "{text:?}"
            );
        }
        assert!(
            convert(
                &"x".repeat(PASTE_LIMIT + 1),
                ',',
                false,
                Align::Default,
                false
            )
            .is_err()
        );
        assert!(convert(&",".repeat(CELL_LIMIT), ',', false, Align::Default, false).is_err());
        assert!(convert("a|b", '|', false, Align::Default, false).is_err());
        for row in ["|1|2|3|", "|1|2||", "|1|", "1", "1|2|3", "1|2||"] {
            let source = format!("|a|b|\n|---|---|\n{row}");
            assert!(copy_table(&source, 0, ',').is_err(), "{row:?}");
            assert!(copy_table_source(&source, 0, '\t').is_err(), "{row:?}");
        }
        let source = "|a|b|\n|---|---|\n|<script>|2|";
        assert!(copy_table(source, 0, ',').is_err());
        assert!(copy_table_source(source, 0, ',').is_ok());
    }
}
