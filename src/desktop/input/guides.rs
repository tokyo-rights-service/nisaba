//! The source editor's margins never participate in selection or text input.
use super::*;
use crate::{Tab, metrics::Metrics};
use gpui::{AppContext, Task};
use nisaba::codec::Codec;

pub use crate::settings::Toggle;
use crate::settings::{Margin, Ruler, Settings};

#[derive(Default)]
pub(super) struct Guides {
    settings: Settings,
    codec: Option<Codec>,
    metrics: Option<Metrics>,
    scan: Option<Task<()>>,
    prefix: Option<Task<()>>,
    base: Option<usize>,
    partial: bool,
    pub(super) paged: bool,
    eof: bool,
}

impl Guides {
    pub(super) fn clear(&mut self) {
        self.codec = None;
        self.metrics = None;
        self.scan = None;
        self.prefix = None;
    }
    pub(super) fn enabled(&self) -> bool {
        self.codec.is_some()
    }
    fn number(&self, row: usize) -> String {
        self.base
            .map_or_else(|| "…".into(), |base| (base + row + 1).to_string())
    }
    pub(super) fn body(&self, mut bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        if self.enabled() {
            let gutter = match self.settings.display.margin {
                Margin::Off => 6.,
                Margin::Number => 64.,
                _ => 111.,
            };
            let top = if self.settings.display.ruler == Ruler::Off {
                0.
            } else {
                24.
            };
            // Keep the source and its horizontal track reachable when two
            // independent split views leave less room than the usual margin.
            let gutter = px(gutter).min((bounds.size.width - px(40.)).max(px(0.)));
            bounds.origin.x += gutter;
            bounds.origin.y += px(top);
            bounds.size.width = (bounds.size.width - gutter).max(px(1.));
            bounds.size.height = (bounds.size.height - px(top)).max(px(1.));
        }
        bounds
    }

    pub(super) fn end_mark(&self, rest: &str, w: &Window) -> Pixels {
        if self.metrics.is_some()
            && let Some(mark) = self.settings.display.symbol(rest, true, self.eof)
        {
            return caption(mark, Point::default(), px(11.), 0x929b76, w)
                .shaped
                .width;
        }
        px(0.)
    }
}

impl Input {
    pub fn set_document(
        &mut self,
        text: String,
        state: ViewState,
        tab: &Tab,
        cx: &mut Context<Self>,
    ) {
        self.set_range(text, state, tab, tab.visible(), cx)
    }
    pub fn set_range(
        &mut self,
        text: String,
        state: ViewState,
        tab: &Tab,
        range: std::ops::Range<usize>,
        cx: &mut Context<Self>,
    ) {
        let g = &mut self.guides;
        g.clear();
        g.paged = tab.file.is_streamed();
        g.eof = tab.file.document().complete() && range.end == tab.file.document().buffer().len();
        let from = range.start;
        let b = tab.file.document().buffer();
        g.partial = from > 0 && !matches!(b.byte(from - 1), Some(b'\r' | b'\n'));
        g.codec = Some(tab.file.codec());
        g.base = (from == 0).then_some(0);
        if from != 0 {
            let prefix = b.slice(0..from).expect("valid page boundary");
            g.prefix = Some(cx.spawn(async move |this, cx| {
                let count = cx
                    .background_spawn(async move { prefix.line_breaks() })
                    .await;
                let _ = this.update(cx, |s, cx| {
                    s.guides.base = Some(count);
                    cx.notify();
                });
            }));
        }
        self.crlf = tab.crlf;
        self.set_content(text, state, cx)
    }
    pub fn update_codec(&mut self, codec: Codec, cx: &mut Context<Self>) {
        if self.guides.codec.replace(codec) != Some(codec) {
            self.measure(cx);
            cx.notify();
        }
    }
    pub fn line_start(&self, number: usize) -> Option<usize> {
        let metrics = self.guides.metrics.as_ref()?;
        let line = number.checked_sub(1)?;
        (!self.guides.paged && line < metrics.len()).then(|| metrics.range(line).start)
    }

    pub fn measured(&self) -> bool {
        self.guides.base.is_some() && self.guides.metrics.is_some()
    }

    pub(super) fn measure(&mut self, cx: &mut Context<Self>) {
        let tabs = self.wraps.tabs;
        let g = &mut self.guides;
        let Some(mut codec) = g.codec else { return };
        // A page is a UTF-8 fragment. Its first literal U+FEFF is not a BOM.
        if g.paged && g.prefix.is_some() {
            codec.bom = true;
        }
        g.scan = None;
        g.metrics = None;
        if self.draft.ime.is_some() {
            return;
        }
        if self.draft.text.len() <= 65536 {
            g.metrics = Some(Metrics::with_tabs(&self.draft.text, codec, tabs));
            return;
        }
        // Replacing the task drops the previous receiver on edits and tab changes.
        let timer = cx
            .background_executor()
            .timer(std::time::Duration::from_millis(90));
        g.scan = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let Ok(text) = this.update(cx, |s, _| s.draft.text.clone()) else {
                return;
            };
            let metrics = cx
                .background_spawn(async move { Metrics::with_tabs(&text, codec, tabs) })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.guides.metrics = Some(metrics);
                cx.notify();
            });
        }));
    }

    pub fn settings(&self) -> &Settings {
        &self.guides.settings
    }

    pub fn settings_mut(&mut self) -> &mut Settings {
        &mut self.guides.settings
    }

    pub fn toggle(&mut self, what: Toggle, cx: &mut Context<Self>) -> anyhow::Result<()> {
        let before = &self.guides.settings.display;
        let old_layout = (before.margin, before.ruler);
        let result = self.guides.settings.toggle(what);
        let after = &self.guides.settings.display;
        if old_layout != (after.margin, after.ruler) {
            self.reveal = true;
        }
        cx.notify();
        result
    }
    pub fn choices(&self) -> Vec<(&'static str, Toggle, bool)> {
        self.guides.settings.display.choices()
    }
    pub fn guide_label(&self) -> &'static str {
        match self.guides.settings.display.guide {
            40 => tr!("40桁線", "Guide 40", "40 列线", "40열 선"),
            80 => tr!("80桁線", "Guide 80", "80 列线", "80열 선"),
            120 => tr!("120桁線", "Guide 120", "120 列线", "120열 선"),
            _ => tr!("桁線なし", "No guide", "无列线", "열 선 없음"),
        }
    }
    pub fn labels(&self) -> [(&'static str, Toggle); 3] {
        let g = &self.guides.settings.display;
        [
            (
                match g.margin {
                    Margin::Chars => tr!("行＋文字", "Ln + chars", "行号＋字符", "행＋문자"),
                    Margin::Bytes => tr!("行＋B", "Ln + B", "行号＋B", "행＋B"),
                    Margin::Number => tr!("行番号", "Line no.", "行号", "행 번호"),
                    Margin::Off => tr!("余白なし", "No gutter", "无边栏", "여백 없음"),
                },
                Toggle::Margin,
            ),
            (
                match g.ruler {
                    Ruler::Column => tr!("桁目盛", "Col ruler", "列标尺", "열 눈금"),
                    Ruler::Byte => tr!("B目盛", "Byte ruler", "字节标尺", "바이트 눈금"),
                    Ruler::Off => tr!("目盛なし", "No ruler", "无标尺", "눈금 없음"),
                },
                Toggle::Ruler,
            ),
            (
                if g.visible {
                    tr!("空白表示", "Spaces on", "显示空白", "공백 표시")
                } else {
                    tr!("空白非表示", "Spaces off", "隐藏空白", "공백 숨김")
                },
                Toggle::Marks,
            ),
        ]
    }

    pub fn status(&self) -> String {
        if self.composing() {
            return tr!("変換中", "Composing", "输入中", "조합 중").into();
        }
        let g = &self.guides;
        let Some(m) = &g.metrics else {
            return tr!("計算中…", "Calculating…", "正在计算…", "계산 중…").into();
        };
        let text = self.text();
        let head = self.draft.head;
        let row = m.line(head);
        let at = head.min(m.range(row).end);
        let col = if row == 0 && g.partial {
            "…".into()
        } else {
            (self.draft.head_column(m.column(text, at)) + 1).to_string()
        };
        let selection = self.draft.selection();
        let (label, count) = if !self.draft.spans.is_empty() {
            let mut total = crate::metrics::Count {
                chars: 0,
                bytes: Some(0),
            };
            for span in &self.draft.spans {
                if span.range().is_empty() || span.tab_caret(text) {
                    continue;
                }
                let add = m.count(text, span.range());
                total.chars += add.chars;
                total.bytes = total.bytes.zip(add.bytes).map(|(a, b)| a + b);
            }
            (
                tr!(
                    "原文選択 ",
                    "Source selection ",
                    "源文本选区 ",
                    "원문 선택 "
                ),
                total,
            )
        } else if !selection.is_empty() {
            (
                tr!("選択 ", "Selection ", "选区 ", "선택 "),
                m.count(text, selection),
            )
        } else if g.paged {
            (
                tr!("区間 ", "Range ", "范围 ", "구간 "),
                m.count(text, 0..text.len()),
            )
        } else {
            ("", m.total())
        };
        let bytes = match (count.bytes, m.error) {
            (Some(n), _) => format!("{n} B"),
            (None, Some(at)) => trf!(
                "変換不可（{} 行 {} 桁）",
                "Cannot encode (Ln {}, Col {})",
                "无法编码（第 {} 行第 {} 列）",
                "인코딩 불가({}행 {}열)",
                g.number(m.line(at)),
                m.column(text, at) + 1
            ),
            _ => tr!("変換不可", "Cannot encode", "无法编码", "인코딩 불가").into(),
        };
        trf!(
            "{} 行 {} 桁　{}{}{} 文字　{}　{}",
            "Ln {}, Col {}  {}{}{} chars  {}  {}",
            "第 {} 行第 {} 列　{}{}{} 字符　{}　{}",
            "{}행 {}열　{}{}{}자　{}　{}",
            g.number(row),
            col,
            if self.draft.spans.is_empty() {
                String::new()
            } else {
                trf!(
                    "{} か所　",
                    "{} selections  ",
                    "{} 处　",
                    "{}곳　",
                    self.selection_count()
                )
            },
            label,
            count.chars,
            bytes,
            m.ending()
        )
    }

    pub(super) fn paint_guides(
        &self,
        bounds: Bounds<Pixels>,
        body: Bounds<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let g = &self.guides;
        if !g.enabled() {
            return;
        }
        let display = &g.settings.display;
        if display.guide > 0 {
            // The text area's horizontal origin shifts with the document.
            // Use the same shaped space as the editor, including its font size.
            let space = self.space;
            let x = body.left() - self.scroll.x + space * display.guide;
            if x >= body.left() && x + px(1.) <= body.right() {
                let line = Bounds::new(point(x, body.top()), size(px(1.), body.size.height));
                let mut color = rgb(0x98784e);
                color.a = 1.0 / 3.0;
                w.paint_quad(fill(line, color));
            }
        }
        let width = (body.left() - bounds.left() - px(6.)).max(px(0.));
        let margin = Bounds::new(
            point(bounds.left(), body.top()),
            size(width, body.size.height),
        );
        let top = Bounds::new(
            bounds.origin,
            size(bounds.size.width, body.top() - bounds.top()),
        );
        if width > px(0.) {
            w.paint_quad(fill(margin, rgb(0xf7f6ef)));
        }
        if display.ruler != Ruler::Off {
            w.paint_quad(fill(top, rgb(0xf7f6ef)));
        }
        let Some(m) = &g.metrics else { return };
        let active = m.line(self.draft.head);
        let text = self.text();
        let split = margin.left() + px(51.).min((width - px(5.)).max(px(0.)));
        let show_count = width >= px(100.);
        if width > px(0.) {
            w.with_content_mask(Some(ContentMask { bounds: margin }), |w| {
                for line in &self.visible {
                    let row = m.line(line.range.start);
                    let span = m.range(row);
                    let y = line.origin.y;
                    let color = if row == active { 0x803f21 } else { 0x756e5f };
                    let label =
                        |s: &str, x, w: &Window| caption(s, point(x, y), self.height, color, w);
                    if span.start != line.range.start {
                        label("↪", split, w).draw(w, cx);
                        continue;
                    }
                    label(&g.number(row), split, w).draw(w, cx);
                    if !show_count || display.margin == Margin::Number {
                        continue;
                    }
                    let value = if (row == 0 && g.partial) || (row + 1 == m.len() && !g.eof) {
                        "…".into()
                    } else {
                        let count = m.count(text, span);
                        match (display.margin, count.bytes) {
                            (Margin::Bytes, None) => tr!("不可", "N/A", "不可", "불가").into(),
                            (Margin::Bytes, Some(n)) => n.to_string(),
                            _ => count.chars.to_string(),
                        }
                    };
                    label(&value, margin.right() - px(5.), w).draw(w, cx);
                }
            });
        }
        if display.ruler != Ruler::Off {
            caption(
                if width == px(0.) {
                    ""
                } else {
                    tr!("行", "Ln", "行", "행")
                },
                point(split, top.top()),
                top.size.height,
                0x59672d,
                w,
            )
            .draw(w, cx);
            let unit = match display.margin {
                Margin::Chars if show_count => tr!("文字", "Chars", "字符", "문자"),
                Margin::Bytes if show_count => "B",
                _ => "",
            };
            caption(
                unit,
                point(margin.right() - px(5.), top.top()),
                top.size.height,
                0x59672d,
                w,
            )
            .draw(w, cx);
            if let Some(line) = self
                .visible
                .iter()
                .find(|l| l.range == self.rows[self.cursor_row()])
                .or_else(|| self.visible.first())
            {
                let bounds = Bounds::new(
                    point(body.left(), top.top()),
                    size(body.size.width, top.size.height),
                );
                w.with_content_mask(Some(ContentMask { bounds }), |w| {
                    self.paint_ruler(line, m, bounds, w, cx)
                });
            }
        }
        if display.visible {
            w.with_content_mask(Some(ContentMask { bounds: body }), |w| {
                for line in &self.visible {
                    for &(byte, off) in &line.stops {
                        let at = line.range.start + byte;
                        let x = line.origin.x + line.shaped.x_for_index(off);
                        if x < body.left() {
                            continue;
                        }
                        if x > body.right() {
                            break;
                        }
                        let Some(mark) = display.symbol(&text[at..], at == line.range.end, g.eof)
                        else {
                            continue;
                        };
                        let mut label =
                            caption(mark, point(x, line.origin.y), self.height, 0x929b76, w);
                        label.origin.x = x;
                        label.draw(w, cx);
                    }
                }
            });
        }
    }

    fn paint_ruler(
        &self,
        line: &Line,
        m: &Metrics,
        bounds: Bounds<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self.text();
        let row = m.line(line.range.start);
        if row == 0 && self.guides.partial {
            return;
        }
        let mut n = match self.guides.settings.display.ruler {
            Ruler::Byte => {
                let Some(n) = m.count(text, m.range(row).start..line.range.start).bytes else {
                    return;
                };
                n
            }
            _ => m.column(text, line.range.start),
        };
        let mut last = bounds.left() - px(60.);
        let mut next = n.next_multiple_of(10);
        for (i, &(byte, off)) in line.stops.iter().enumerate() {
            let x = line.origin.x + line.shaped.x_for_index(off);
            if x > bounds.right() {
                break;
            }
            let at = line.range.start + byte;
            if x >= bounds.left() {
                let h = if n >= next { 7. } else { 3. };
                w.paint_quad(fill(
                    Bounds::new(point(x, bounds.bottom() - px(h)), size(px(1.), px(h))),
                    rgb(0xc4bfad),
                ));
                if n >= next && x - last >= px(40.) {
                    let mut label =
                        caption(&n.to_string(), point(x, bounds.top()), px(18.), 0x756e5f, w);
                    label.origin.x = x;
                    label.draw(w, cx);
                    last = x;
                }
                if at == self.draft.head {
                    w.paint_quad(fill(
                        Bounds::new(point(x, bounds.bottom() - px(6.)), size(px(2.), px(6.))),
                        rgb(0x803f21),
                    ));
                }
            }
            if n >= next {
                next = (n / 10 + 1) * 10;
            }
            let Some(&(end, _)) = line.stops.get(i + 1) else {
                break;
            };
            let range = at..line.range.start + end;
            if self.guides.settings.display.ruler == Ruler::Byte {
                let Some(delta) = m.count(text, range).bytes else {
                    break;
                };
                n += delta;
            } else {
                n = self.wraps.tabs.advance(n, &text[range]);
            }
        }
    }
}

struct Caption {
    shaped: ShapedLine,
    origin: Point<Pixels>,
    height: Pixels,
}

fn caption(s: &str, mut origin: Point<Pixels>, height: Pixels, color: u32, w: &Window) -> Caption {
    let run = TextRun {
        len: s.len(),
        font: w.text_style().font(),
        color: rgb(color).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = w
        .text_system()
        .shape_line(s.to_owned().into(), px(11.), &[run], None);
    origin.x -= shaped.width;
    Caption {
        shaped,
        origin,
        height,
    }
}
impl Caption {
    fn draw(self, w: &mut Window, cx: &mut Context<Input>) {
        let _ = self
            .shaped
            .paint(self.origin, self.height, TextAlign::Left, None, w, cx);
    }
}
