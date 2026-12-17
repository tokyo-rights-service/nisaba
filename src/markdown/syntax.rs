//! Source marks are byte ranges, never a replacement document. Inline mode
//! can collapse paired markers while retaining every source caret position.
use super::{Event, Tag, render::events};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Heading,
    Marker,
    Strong,
    Emphasis,
    Strike,
    Code,
    Link,
    Task,
}

#[derive(Debug)]
pub struct Mark {
    pub range: Range<usize>,
    pub ink: Ink,
    pub hide: bool,
}

pub fn marks(text: &str) -> Vec<Mark> {
    let mut marks = Vec::new();
    let mut stack = Vec::new();
    for (event, range) in events(text) {
        if marks.len() >= 100_000 {
            break;
        }
        let mut mark = |range: Range<usize>, ink, hide| {
            if !range.is_empty() {
                marks.push(Mark { range, ink, hide })
            }
        };
        let raw = &text[range.clone()];
        let paired = |n: usize| {
            raw.len() >= n * 2
                && raw.is_char_boundary(n)
                && raw.is_char_boundary(raw.len() - n)
                && raw[..n]
                    .bytes()
                    .all(|c| matches!(c, b'*' | b'_' | b'~' | 96))
                && raw[..n] == raw[raw.len() - n..]
        };
        match event {
            Event::Start(tag) => {
                let (ink, n) = match tag {
                    Tag::Heading { .. } => {
                        let n = raw.bytes().take_while(|&b| b == b'#').count();
                        if n > 0 && raw.as_bytes().get(n).is_some_and(u8::is_ascii_whitespace) {
                            let prefix = raw.len() - raw[n..].trim_start_matches([' ', '\t']).len();
                            mark(range.start..range.start + prefix, Ink::Marker, true)
                        }
                        (Some(Ink::Heading), 0)
                    }
                    Tag::Strong => (Some(Ink::Strong), 2),
                    Tag::Emphasis => (Some(Ink::Emphasis), 1),
                    Tag::Strikethrough => {
                        (Some(Ink::Strike), if raw.starts_with("~~") { 2 } else { 1 })
                    }
                    Tag::Link { .. } | Tag::Image { .. } => (Some(Ink::Link), 0),
                    Tag::CodeBlock(_) | Tag::MetadataBlock(_) => (Some(Ink::Code), 0),
                    _ => (stack.last().copied().flatten(), 0),
                };
                if n > 0 && paired(n) {
                    mark(range.start..range.start + n, Ink::Marker, true);
                    mark(range.end - n..range.end, Ink::Marker, true);
                }
                stack.push(ink);
            }
            Event::End(_) => {
                stack.pop();
            }
            Event::Code(_) => {
                let n = raw.bytes().take_while(|&b| b == 96).count();
                if n > 0 && paired(n) {
                    mark(range.start..range.start + n, Ink::Marker, true);
                    mark(range.start + n..range.end - n, Ink::Code, false);
                    mark(range.end - n..range.end, Ink::Marker, true);
                } else {
                    mark(range, Ink::Code, false)
                }
            }
            Event::TaskListMarker(_) => mark(range, Ink::Task, false),
            Event::Text(_) if let Some(Some(ink)) = stack.last() => mark(range, *ink, false),
            _ => {}
        }
    }
    marks.sort_by_key(|m| m.range.start);
    let mut end = 0;
    marks.retain(|m| {
        if m.range.start < end {
            return false;
        }
        end = m.range.end;
        true
    });
    marks
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hide_only_matched_inline_markers() {
        let text = "# 麦 **太字** と ~~例~~\r\n\n~~~\n**コード**\n~~~\n\n*未完";
        let marks = marks(text);
        let mut collapsed = text.to_owned();
        for m in marks.iter().rev().filter(|m| m.hide) {
            collapsed.replace_range(m.range.clone(), "");
        }
        assert_eq!(
            collapsed,
            "麦 太字 と 例\r\n\n~~~\n**コード**\n~~~\n\n*未完"
        );
        assert!(
            marks
                .iter()
                .any(|m| m.ink == Ink::Strong && &text[m.range.clone()] == "太字")
        );
    }
}
