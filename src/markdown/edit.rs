//! Markdown commands produce a single source edit and a directed UTF-8
//! selection for the resulting document. No command rewrites line endings.
use super::{Event, Tag, render::events};
use anyhow::{Result, ensure};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Heading,
    Task,
    Bold,
    Italic,
    Strike,
    Code,
    Link,
    Image,
    Indent,
    Outdent,
    Enter,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Patch {
    pub range: Range<usize>,
    pub value: String,
    pub anchor: usize,
    pub head: usize,
}

impl Patch {
    fn select(range: Range<usize>, value: String, selected: Range<usize>, reverse: bool) -> Self {
        let (mut anchor, mut head) = (selected.start, selected.end);
        if reverse {
            std::mem::swap(&mut anchor, &mut head);
        }
        Self {
            range,
            value,
            anchor,
            head,
        }
    }

    // Keep selection ends in unchanged content whenever a line prefix changes.
    fn prefix(range: Range<usize>, value: &str, anchor: usize, head: usize) -> Self {
        let map = |p: usize| {
            if p < range.start {
                p
            } else {
                p.max(range.end) - range.len() + value.len()
            }
        };
        let (anchor, head) = (map(anchor), map(head));
        Self {
            range,
            value: value.into(),
            anchor,
            head,
        }
    }
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind(['\r', '\n']).map_or(0, |i| i + 1)
}

fn indent(text: &str, anchor: usize, head: usize, remove: bool) -> Result<Patch> {
    let first = line_start(text, head.min(anchor));
    let last = head.max(anchor);
    let mut value = String::new();
    let mut start = first;
    let mut positions = [anchor, head];
    loop {
        let end = text[start..]
            .find(['\r', '\n'])
            .map_or(text.len(), |n| start + n);
        let line = &text[start..end];
        let trim = if remove {
            if line.starts_with('\t') {
                1
            } else {
                line.bytes().take(2).take_while(|&b| b == b' ').count()
            }
        } else {
            value.push_str("  ");
            0
        };
        if trim > 0 && trim == line.len() {
            ensure!(
                !merges_breaks(text, start, end),
                tr!(
                    "行を結合せずに字下げを解除できません",
                    "Removing the indentation would join lines",
                    "取消缩进会合并行",
                    "들여쓰기를 제거하면 줄이 합쳐집니다"
                )
            );
        }
        for (pos, old) in positions.iter_mut().zip([anchor, head]) {
            if old >= start {
                *pos = first + value.len() + old.saturating_sub(start + trim);
            }
        }
        value.push_str(&line[trim..]);
        let next = end
            + if text[end..].starts_with("\r\n") {
                2
            } else {
                1
            };
        if next >= last {
            return Ok(Patch {
                range: first..end,
                value,
                anchor: positions[0],
                head: positions[1],
            });
        }
        value.push_str(&text[end..next]);
        start = next;
    }
}

// Erasing a whole line between a standalone CR and LF would turn two
// logical breaks into a single CRLF.
fn merges_breaks(text: &str, start: usize, end: usize) -> bool {
    text[..start].ends_with('\r') && text[end..].starts_with('\n')
}

fn decorate(text: &str, mut selection: Range<usize>, action: Action, reverse: bool) -> Patch {
    let mut content = &text[selection.clone()];
    if matches!(action, Action::Bold | Action::Italic | Action::Strike)
        && !content.trim().is_empty()
    {
        // Delimiters next to whitespace are not parsed as emphasis. Keep any
        // hard break and indentation outside the inserted markup.
        selection.start += content.len() - content.trim_start().len();
        content = content.trim();
        selection.end = selection.start + content.len();
    }
    let at = selection.start;
    if matches!(action, Action::Link | Action::Image) {
        let prefix = if action == Action::Image { "![" } else { "[" };
        let value = format!("{prefix}{content}]()");
        let pos = if content.is_empty() {
            at + prefix.len()
        } else {
            at + value.len() - 1
        };
        return Patch::select(selection, value, pos..pos, false);
    }
    let (delim, pad) = match action {
        Action::Bold => ("**".to_owned(), false),
        Action::Italic => ("*".to_owned(), false),
        Action::Strike => ("~~".to_owned(), false),
        Action::Code => {
            // Backticks within a code span require a longer delimiter. Spaces
            // at both ends are normalized away by the Markdown parser.
            let n = content.split(|c| c != '`').map(str::len).max().unwrap_or(0) + 1;
            let pad = content.starts_with('`')
                || content.ends_with('`')
                || (content.starts_with(' ')
                    && content.ends_with(' ')
                    && !content.trim_matches(' ').is_empty());
            ("`".repeat(n), pad)
        }
        _ => unreachable!(),
    };
    let space = if pad { " " } else { "" };
    let left = format!("{delim}{space}");
    let right = format!("{space}{delim}");
    let end = selection.end;
    // Adjacent styled runs can end and begin with identical delimiters.
    // Strip them only if the parser attributes both to the selected text.
    if let Some(before) = text[..at].strip_suffix(&left)
        && text[end..].starts_with(&right)
    {
        let start = before.len();
        let full = start..end + right.len();
        let wrapped = events(text).any(|(ev, r)| {
            r == full
                && matches!(
                    (action, ev),
                    (Action::Bold, Event::Start(Tag::Strong))
                        | (Action::Italic, Event::Start(Tag::Emphasis))
                        | (Action::Strike, Event::Start(Tag::Strikethrough))
                        | (Action::Code, Event::Code(_))
                )
        });
        if wrapped {
            return Patch::select(full, content.into(), start..start + content.len(), reverse);
        }
    }
    let start = at + left.len();
    Patch::select(
        selection,
        format!("{left}{content}{right}"),
        start..start + content.len(),
        reverse,
    )
}

fn skip_spaces(s: &str) -> usize {
    s.len() - s.trim_start_matches([' ', '\t']).len()
}

// Split off a possible quote prefix, including intervening indentation.
fn quote_prefix(line: &str) -> usize {
    let mut at = 0;
    loop {
        let n = at + skip_spaces(&line[at..]);
        if !line[n..].starts_with('>') {
            return at;
        }
        at = n + 1 + usize::from(line[n + 1..].starts_with([' ', '\t']));
    }
}

fn marker_len(item: &str) -> Option<usize> {
    let n = item.bytes().take_while(u8::is_ascii_digit).count();
    match (n, item.as_bytes().get(n)?) {
        (0, b'-' | b'+' | b'*') | (1..=9, b'.' | b')') => (),
        _ => return None,
    }
    (item.len() == n + 1 || item[n + 1..].starts_with([' ', '\t'])).then_some(n + 1)
}

fn enter(
    line: &str,
    start: usize,
    head: usize,
    marker: usize,
    len: usize,
    newline: &str,
) -> Option<Patch> {
    let token = &line[marker..marker + len];
    let body = marker + len + skip_spaces(&line[marker + len..]);
    let task = matches!(
        line.as_bytes().get(body..body + 3),
        Some([b'[', b' ' | b'x' | b'X' | b'\t', b']'])
    ) && (body + 3 == line.len() || line[body + 3..].starts_with([' ', '\t']));
    let content = if task {
        body + 3 + skip_spaces(&line[body + 3..])
    } else {
        body
    };
    if head < start + content {
        return None;
    }
    if content == line.len() {
        let pos = start + quote_prefix(line);
        return Some(Patch::select(pos..head, String::new(), pos..pos, false));
    }
    let mut value = format!("{newline}{}", &line[..marker]);
    if len == 1 {
        value.push_str(token);
    } else {
        let n = token[..len - 1].parse::<usize>().ok()?;
        if n == 999_999_999 {
            return None;
        }
        value.push_str(&format!(
            "{:0width$}{}",
            n + 1,
            &token[len - 1..],
            width = len - 1
        ));
    }
    value.push_str(&line[marker + len..body]);
    if task {
        value.push_str("[ ]");
        value.push_str(&line[body + 3..content]);
    }
    let pos = head + value.len();
    Some(Patch::select(head..head, value, pos..pos, false))
}

/// The caller supplies the same newline it would use for normal Enter.
/// An unhandled Enter returns None so the existing input path can run.
pub fn change(
    text: &str,
    anchor: usize,
    head: usize,
    action: Action,
    newline: &str,
) -> Result<Option<Patch>> {
    for at in [anchor, head] {
        ensure!(
            text.is_char_boundary(at)
                && !(text[..at].ends_with('\r') && text[at..].starts_with('\n')),
            tr!(
                "選択位置を確認してください",
                "Check the selection position",
                "请检查选择位置",
                "선택 위치를 확인하세요"
            )
        );
    }
    let selection = anchor.min(head)..anchor.max(head);
    match action {
        Action::Indent | Action::Outdent => {
            return indent(text, anchor, head, action == Action::Outdent).map(Some);
        }
        Action::Enter if !selection.is_empty() => return Ok(None),
        Action::Heading | Action::Task | Action::Enter => (),
        _ => return Ok(Some(decorate(text, selection, action, anchor > head))),
    }

    let start = line_start(text, head);
    let end = text[head..]
        .find(['\r', '\n'])
        .map_or(text.len(), |i| head + i);
    let line = &text[start..end];
    let quoted = quote_prefix(line);
    let marker = quoted + skip_spaces(&line[quoted..]);
    let item = &line[marker..];
    let at = start + marker;
    let marker_len = marker_len(item);
    if action == Action::Enter && marker_len.is_none() {
        return Ok(None);
    }

    // Validate apparent list markers against the same parser as preview.
    // A rule, code example or front matter entry is not a list item.
    let mut list = false;
    for (event, r) in events(text) {
        if r.start > end {
            break;
        }
        match event {
            Event::Start(
                Tag::CodeBlock(_) | Tag::MetadataBlock(_) | Tag::HtmlBlock | Tag::Table(_),
            ) if r.end > start => {
                if action == Action::Enter {
                    return Ok(None);
                }
                anyhow::bail!(tr!(
                    "このブロックでは見出し・チェック項目を変更できません",
                    "This block does not support changing headings or checklist items",
                    "此块无法更改标题或复选项",
                    "이 블록에서는 제목이나 체크리스트 항목을 변경할 수 없습니다"
                ));
            }
            Event::Start(Tag::Item) if r.start >= start && r.start <= at => list = true,
            Event::TaskListMarker(done) if action == Action::Task && r.start >= start => {
                if let Some(offset) = text[r.clone()].find('[') {
                    let p = r.start + offset + 1;
                    return Ok(Some(Patch::prefix(
                        p..p + 1,
                        if done { " " } else { "x" },
                        anchor,
                        head,
                    )));
                }
            }
            _ => (),
        }
    }
    if action == Action::Enter {
        ensure!(
            matches!(newline, "\n" | "\r" | "\r\n"),
            tr!(
                "改行の種類を確認してください",
                "Check the line ending",
                "请检查换行符类型",
                "줄 바꿈 유형을 확인하세요"
            )
        );
        return Ok(if list {
            marker_len
                .and_then(|len| enter(line, start, head, marker, len, newline))
                .filter(|p| !p.value.is_empty() || !merges_breaks(text, p.range.start, p.range.end))
        } else {
            None
        });
    }
    let patch = if action == Action::Task {
        if let Some(n) = marker_len.filter(|_| list) {
            let p = at + n + skip_spaces(&item[n..]);
            // At EOF pulldown requires whitespace after a task marker.
            // Complete the existing marker instead of inserting a second one.
            match &text[p..end] {
                "[ ]" | "[x]" | "[X]" => {
                    let completed = if &text[p..end] == "[ ]" {
                        "[x] "
                    } else {
                        "[ ] "
                    };
                    Patch::prefix(p..end, completed, anchor, head)
                }
                _ => Patch::prefix(
                    p..p,
                    if p == at + n { " [ ] " } else { "[ ] " },
                    anchor,
                    head,
                ),
            }
        } else {
            Patch::prefix(at..at, "- [ ] ", anchor, head)
        }
    } else {
        let level = item.bytes().take_while(|&b| b == b'#').count();
        if (1..=6).contains(&level)
            && (item.len() == level || item[level..].starts_with([' ', '\t']))
        {
            if level == 6 {
                let remove = level + usize::from(item.len() > level);
                ensure!(
                    !merges_breaks(text, at, at + remove),
                    tr!(
                        "行を結合せずに見出しを解除できません",
                        "Removing the heading would join lines",
                        "取消标题会合并行",
                        "제목을 제거하면 줄이 합쳐집니다"
                    )
                );
                Patch::prefix(at..at + remove, "", anchor, head)
            } else {
                Patch::prefix(at..at, "#", anchor, head)
            }
        } else {
            Patch::prefix(at..at, "# ", anchor, head)
        }
    };
    Ok(Some(patch))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(text: &str, action: Action, anchor: usize, head: usize) -> (String, usize, usize) {
        let patch = change(text, anchor, head, action, "\r\n").unwrap().unwrap();
        let mut next = text.to_owned();
        next.replace_range(patch.range, &patch.value);
        assert!(next.is_char_boundary(patch.anchor) && next.is_char_boundary(patch.head));
        (next, patch.anchor, patch.head)
    }

    #[test]
    fn enter_keeps_list_style_and_exits_empty_items() {
        for (text, expected) in [
            ("- [x] 完了", "- [x] 完了\r\n- [ ] "),
            ("* [ ] 新", "* [ ] 新\r\n* [ ] "),
            ("  + 一つ", "  + 一つ\r\n  + "),
            ("- 親\n    * 子", "- 親\n    * 子\r\n    * "),
            ("> 009) [X] 連絡", "> 009) [X] 連絡\r\n> 010) [ ] "),
            ("- 項目\n- ", "- 項目\n"),
            ("1. ", ""),
            ("> - [ ] ", "> "),
            ("- [ ]", ""),
        ] {
            let (next, anchor, head) = apply(text, Action::Enter, text.len(), text.len());
            assert_eq!(next, expected);
            assert_eq!((anchor, head), (expected.len(), expected.len()));
        }
        let text = "2. 麦穂\n序";
        let at = text.find('穂').unwrap();
        assert_eq!(apply(text, Action::Enter, at, at).0, "2. 麦\r\n3. 穂\n序");
        assert_eq!(change(text, 0, at, Action::Enter, "\n").unwrap(), None);
        assert_eq!(change(text, 0, 0, Action::Enter, "\n").unwrap(), None);
    }

    #[test]
    fn list_lookalikes_are_not_commands() {
        for text in [
            "    - [ ] 例",
            "~~~text\n- [ ] 例\n|a|b|\n~~~",
            "```\r\n- [ ] 例",
            "---\ntitle: 値\n- [ ] 例\n---\n",
            "|列|\n|---|\n|- [ ] 例|",
        ] {
            let at = text.find('例').unwrap() + '例'.len_utf8();
            assert_eq!(
                change(text, at, at, Action::Enter, "\n").unwrap(),
                None,
                "{text}"
            );
            for action in [Action::Task, Action::Heading] {
                assert!(change(text, at, at, action, "\n").is_err(), "{text}");
            }
        }
        for text in ["---", "- - -", "999999999. 値", "普通の文", "-文字"] {
            assert_eq!(
                change(text, text.len(), text.len(), Action::Enter, "\n").unwrap(),
                None,
                "{text}"
            );
        }
    }

    #[test]
    fn tasks_and_headings_only_change_requested_markers() {
        let t4 = "# 定例会\r\n\r\n- [ ] 修正\n説明  \n続き\n\n|列|値|\n|---|---|\n|甲|乙|\n\n~~~text\n- [ ] 例\n|a|b|\n~~~";
        let at = t4.find('修').unwrap();
        let (checked, a, h) = apply(t4, Action::Task, at, at);
        assert_eq!(checked, t4.replacen("[ ]", "[x]", 1));
        assert_eq!(apply(&checked, Action::Task, a, h).0, t4);
        assert_eq!(apply("- [ ]", Action::Task, 5, 5).0, "- [x] ");
        assert_eq!(apply("2) 済", Action::Task, 3, 3).0, "2) [ ] 済");
        assert_eq!(apply("> 新", Action::Task, 2, 2).0, "> - [ ] 新");
        let mut title = "次  \r\n# 二".to_owned();
        let mut at = 0;
        for level in [1, 2, 3, 4, 5, 6, 0] {
            (title, at, _) = apply(&title, Action::Heading, at, at);
            let expected = if level == 0 {
                String::new()
            } else {
                format!("{} ", "#".repeat(level))
            };
            assert_eq!(title, format!("{expected}次  \r\n# 二"));
            assert_eq!(at, expected.len());
        }
    }

    #[test]
    fn indent_keeps_mixed_endings_and_reverse_selection() {
        let text = "開始\r\n麦  \n次\r最後";
        let end = text.find('最').unwrap();
        let begin = text.find('麦').unwrap();
        let (new, anchor, head) = apply(text, Action::Indent, end, begin);
        assert_eq!(new, "開始\r\n  麦  \n  次\r最後");
        assert_eq!((anchor, head), (end + 4, begin + 2));
        assert_eq!(
            apply(&new, Action::Outdent, anchor, head),
            (text.to_owned(), end, begin)
        );
        assert_eq!(
            apply("\t項目", Action::Outdent, 1, 1),
            ("項目".into(), 0, 0)
        );
    }

    #[test]
    fn structural_edits_do_not_merge_cr_and_lf() {
        assert!(change("x\r  \ny", 4, 4, Action::Outdent, "\n").is_err());
        assert!(change("x\r###### \ny", 9, 9, Action::Heading, "\n").is_err());
        assert!(
            change("x\r- \ny", 4, 4, Action::Enter, "\n")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn decoration_preserves_selection_and_special_characters() {
        for (action, content, styled) in [
            (Action::Bold, "麦", "**麦**"),
            (Action::Italic, "麦", "*麦*"),
            (Action::Strike, "麦", "~~麦~~"),
            (Action::Code, "a`b", "``a`b``"),
            (Action::Code, "`麦`", "`` `麦` ``"),
            (Action::Code, " x ", "`  x  `"),
        ] {
            let (new, anchor, head) = apply(content, action, content.len(), 0);
            assert_eq!(new, styled);
            assert_eq!(&new[head..anchor], content);
            assert_eq!(
                apply(&new, action, anchor, head),
                (content.into(), content.len(), 0)
            );
        }
        assert_eq!(apply("麦", Action::Link, 0, 3), ("[麦]()".into(), 6, 6));
        assert_eq!(apply("", Action::Image, 0, 0), ("![]()".into(), 2, 2));
        assert_eq!(apply("*a*b*c*", Action::Italic, 3, 4).0, "*a**b**c*");
        assert_eq!(apply(" a  \n", Action::Bold, 0, 5).0, " **a**  \n");
        assert_eq!(apply("a", Action::Bold, 1, 1), ("a****".into(), 3, 3));
        assert!(change("麦", 1, 1, Action::Heading, "\n").is_err());
        assert!(change("a\r\n", 2, 2, Action::Task, "\n").is_err());
    }
}
