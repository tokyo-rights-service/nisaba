use super::*;
use nisaba::markdown::syntax::{Ink, Mark};

#[derive(Default)]
pub(super) struct Markup {
    pub marks: Vec<Mark>,
    inline: bool,
}

pub struct Scrolled(pub usize);
impl EventEmitter<Scrolled> for Input {}

impl Input {
    pub fn set_markup(&mut self, marks: Vec<Mark>, inline: bool, cx: &mut Context<Self>) {
        self.markup = Markup { marks, inline };
        cx.notify();
    }

    pub fn newline(&self) -> &'static str {
        self.draft.newline(self.crlf)
    }

    pub fn view_from(&mut self, at: usize, cx: &mut Context<Self>) {
        if self.composing() || self.dragging.is_some() {
            return;
        }
        let row = self
            .rows
            .partition_point(|row| row.start <= at)
            .saturating_sub(1);
        self.scroll.y = self.height * row;
        self.reveal = false;
        cx.notify();
    }

    pub(super) fn source_line(&self, range: Range<usize>, w: &Window) -> Line {
        let marks = &self.markup.marks;
        let first = marks.partition_point(|m| m.range.end <= range.start);
        let last = marks.partition_point(|m| m.range.start < range.end);
        if self.composing() || first >= last || range.is_empty() {
            return Line::new(&self.draft.text, range, &self.wraps, &self.style, w);
        }
        let selection = self.draft.selection();
        // Keep each editing target fully expanded and preserve the original
        // graph of caret stops, including for a rectangle or IME conversion.
        let collapse = self.markup.inline
            && self.plain_selection()
            && self.dragging.is_none()
            && (selection.end < range.start || selection.start > range.end);
        let (mut display, mut stops) = expand(
            &self.draft.text[range.clone()],
            self.wraps
                .columns
                .get(&range.start)
                .copied()
                .unwrap_or_default(),
            self.wraps.tabs,
        );
        let base = TextRun {
            font: self.style.font(),
            color: rgb(0x422d22).into(),
            ..Default::default()
        };
        let mut runs = vec![];
        let mut start = 0;
        let mut hidden = Vec::new();
        for m in &marks[first..last] {
            let pos = |at: usize| {
                let at = at.clamp(range.start, range.end) - range.start;
                stops[stops.partition_point(|&(from, _)| from < at)].1
            };
            let lo = pos(m.range.start);
            let hi = pos(m.range.end);
            if hi <= lo {
                continue;
            }
            if start < lo {
                runs.push(TextRun {
                    len: lo - start,
                    ..base.clone()
                });
            }
            start = hi;
            if collapse && m.hide {
                hidden.push(lo..hi);
                continue;
            }
            let mut run = TextRun {
                len: hi - lo,
                ..base.clone()
            };
            run.color = rgb(match m.ink {
                Ink::Heading | Ink::Strong | Ink::Task => 0x586531,
                Ink::Code | Ink::Link | Ink::Emphasis => 0x803f21,
                Ink::Strike | Ink::Marker => 0x736e60,
            })
            .into();
            if collapse {
                match m.ink {
                    Ink::Strong | Ink::Heading => run.font.weight = gpui::FontWeight::BOLD,
                    Ink::Emphasis => run.font.style = gpui::FontStyle::Italic,
                    Ink::Strike => {
                        run.strikethrough = Some(gpui::StrikethroughStyle {
                            thickness: px(1.),
                            color: None,
                        })
                    }
                    _ => {}
                }
            }
            runs.push(run);
        }
        if start < display.len() {
            runs.push(TextRun {
                len: display.len() - start,
                ..base
            })
        }
        if !hidden.is_empty() {
            collapse_markers(&mut display, &mut stops, &hidden)
        }
        let shaped = w.text_system().shape_line(
            display.into(),
            self.style.font_size.to_pixels(w.rem_size()),
            &runs,
            None,
        );
        Line {
            tabs: self.wraps.tabs,
            range,
            stops,
            shaped,
            origin: Point::default(),
        }
    }
}

fn collapse_markers(text: &mut String, stops: &mut [(usize, usize)], hidden: &[Range<usize>]) {
    let mut next = hidden.iter().peekable();
    let mut removed = 0;
    for (_, x) in stops {
        while let Some(span) = next.next_if(|r| r.end <= *x) {
            removed += span.len()
        }
        if let Some(span) = next.peek()
            && span.start < *x
        {
            *x = span.start
        }
        *x -= removed;
    }
    let mut visible = String::with_capacity(text.len() - removed);
    let mut from = 0;
    for span in hidden {
        visible.push_str(&text[from..span.start]);
        from = span.end;
    }
    visible.push_str(&text[from..]);
    *text = visible;
}

#[cfg(test)]
mod tests {
    use super::{Tabs, collapse_markers, expand};
    #[test]
    fn folded_markup_preserves_caret_positions() {
        let (mut text, mut stops) = expand("**星**\t音", 0, Tabs::new(4));
        collapse_markers(&mut text, &mut stops, &[0..2, 5..7]);
        assert_eq!(text, "星  音");
        assert_eq!(
            &stops[..6],
            &[(0, 0), (1, 0), (2, 0), (5, 3), (6, 3), (7, 3)]
        );
        assert_eq!(stops.last().unwrap().1, text.len());
    }
}
