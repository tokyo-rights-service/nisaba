//! Physical line and save-encoding metrics for a single input revision.
//! Byte offsets always refer to the original UTF-8 input, before shaping.
use encoding_rs::{DecoderResult, EUC_JP, EncoderResult, ISO_2022_JP, SHIFT_JIS};
use nisaba::codec::{Charset, Codec};
use nisaba::macros::Tabs;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Count {
    pub chars: usize,
    pub bytes: Option<usize>,
}

#[derive(Clone, Copy, Default)]
struct Step {
    grapheme: bool,
    // Encoded bytes emitted at this scalar's start. Continuation bytes
    // contribute zero. A failed round trip invalidates just this position.
    encoded: u8,
}
const UNMAPPABLE: u8 = u8::MAX;

#[derive(Clone, Copy, Default)]
struct Prefix {
    chars: usize,
    bytes: usize,
    errors: usize,
}

impl Prefix {
    fn extend(mut self, steps: &[Step]) -> Self {
        for step in steps {
            self.chars += usize::from(step.grapheme);
            if step.encoded == UNMAPPABLE {
                self.errors += 1;
            } else {
                self.bytes += usize::from(step.encoded);
            }
        }
        self
    }
}

// A selection query visits at most two partial blocks, including when the
// selection spans the entire document or a physical line is very long.
const BLOCK: usize = 128;

pub struct Metrics {
    tabs: Tabs,
    lines: Vec<Range<usize>>,
    ending: &'static str,
    columns: Vec<(usize, usize)>,
    steps: Vec<Step>,
    prefixes: Vec<Prefix>,
    total: Count,
    pub error: Option<usize>,
}

impl Metrics {
    #[cfg(test)]
    pub fn new(text: &str, codec: Codec) -> Self {
        Self::with_tabs(text, codec, Tabs::default())
    }

    pub fn with_tabs(text: &str, codec: Codec, tabs: Tabs) -> Self {
        let mut steps = vec![Step::default(); text.len()];
        let mut lines = Vec::new();
        let mut start = 0;
        let mut endings = 0;
        let mut columns = vec![(0, 0)];
        let mut width = 0;
        for (at, g) in text.grapheme_indices(true) {
            if at - columns.last().unwrap().0 >= 1024 {
                columns.push((at, width));
            }
            width = tabs.advance(width, g);
            steps[at].grapheme = true;
            endings |= match g {
                "\n" => 1,
                "\r\n" => 2,
                "\r" => 4,
                _ => continue,
            };
            lines.push(start..at);
            start = at + g.len();
        }
        lines.push(start..text.len());
        let ending = match endings {
            0 => tr!("改行なし", "No EOL", "无换行符", "줄 바꿈 없음"),
            1 => "LF",
            2 => "CRLF",
            4 => "CR",
            _ => tr!("混在", "Mixed", "混合", "혼합"),
        };

        measure_bytes(text, codec, &mut steps);
        let mut prefix = Prefix::default();
        let mut prefixes = Vec::with_capacity(steps.len() / BLOCK + 1);
        prefixes.push(prefix);
        for block in steps.chunks(BLOCK) {
            prefix = prefix.extend(block);
            prefixes.push(prefix);
        }
        let bom = match (codec.bom, codec.charset) {
            (false, _) => Some(0),
            (true, Charset::Utf8) => Some(3),
            (true, Charset::Utf16Le | Charset::Utf16Be) => Some(2),
            _ => None,
        };
        let error = (prefix.errors > 0)
            .then(|| steps.iter().position(|s| s.encoded == UNMAPPABLE))
            .flatten();
        let total = Count {
            chars: prefix.chars,
            bytes: bom.filter(|_| prefix.errors == 0).map(|n| n + prefix.bytes),
        };
        Self {
            tabs,
            lines,
            ending,
            columns,
            steps,
            prefixes,
            total,
            error,
        }
    }

    pub fn column(&self, text: &str, at: usize) -> usize {
        let (from, col) = self.columns[self.columns.partition_point(|(n, _)| *n <= at) - 1];
        text[from..at]
            .graphemes(true)
            .fold(col, |c, g| self.tabs.advance(c, g))
    }

    pub fn line(&self, at: usize) -> usize {
        self.lines.partition_point(|r| r.start <= at) - 1
    }

    pub fn range(&self, line: usize) -> Range<usize> {
        self.lines
            .get(line)
            .cloned()
            .unwrap_or(self.steps.len()..self.steps.len())
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn ending(&self) -> &'static str {
        self.ending
    }

    fn prefix(&self, at: usize) -> Prefix {
        let block = at / BLOCK;
        self.prefixes[block].extend(&self.steps[block * BLOCK..at])
    }

    /// Ranges exclude the file's BOM but include all selected line breaks.
    pub fn count(&self, text: &str, range: Range<usize>) -> Count {
        if text.len() != self.steps.len() || text.get(range.clone()).is_none() {
            return Count {
                chars: 0,
                bytes: None,
            };
        }
        let before = self.prefix(range.start);
        let after = self.prefix(range.end);
        let boundary = |i: usize| self.steps.get(i).is_none_or(|s| s.grapheme);
        let chars = if boundary(range.start) && boundary(range.end) {
            after.chars - before.chars
        } else {
            // An external selection or IME may split a grapheme (e.g. CRLF).
            text[range].graphemes(true).count()
        };
        Count {
            chars,
            bytes: (before.errors == after.errors).then_some(after.bytes - before.bytes),
        }
    }

    /// The complete save size, including any BOM and final shift sequence.
    pub fn total(&self) -> Count {
        self.total
    }
}

fn measure_bytes(text: &str, codec: Codec, steps: &mut [Step]) {
    let encoding = match codec.charset {
        Charset::Utf8 | Charset::Utf16Le | Charset::Utf16Be => {
            for (at, ch) in text.char_indices() {
                let utf8 = codec.charset == Charset::Utf8;
                steps[at].encoded =
                    if at == 0 && !codec.bom && (ch == '\u{feff}' || (!utf8 && ch == '\u{fffe}')) {
                        // Codec::encode rejects an accidental BOM on round trip.
                        UNMAPPABLE
                    } else if utf8 {
                        ch.len_utf8() as u8
                    } else {
                        (2 * ch.len_utf16()) as u8
                    };
            }
            return;
        }
        Charset::Cp932 => SHIFT_JIS,
        Charset::EucJp => EUC_JP,
        Charset::Iso2022Jp => ISO_2022_JP,
    };

    // Maintain one stream through every range boundary. A shift counts with
    // the character requesting it, the final ASCII reset with the last scalar.
    // Decode continuously too: CP932 yen and ISO half-width kana are lossy.
    let mut encoder = encoding.new_encoder();
    let mut decoder = encoding.new_decoder_without_bom_handling();
    let mut bytes = [0; 16];
    let mut decoded = [0; 16];
    for (at, ch) in text.char_indices() {
        if ch.is_ascii() && !encoder.has_pending_state() && !matches!(ch, '\x0e' | '\x0f' | '\x1b')
        {
            steps[at].encoded = 1;
            continue;
        }
        let end = at + ch.len_utf8();
        let last = end == text.len();
        let input = &text[at..end];
        let (result, read, n) =
            encoder.encode_from_utf8_without_replacement(input, &mut bytes, last);
        let (back, used, out) =
            decoder.decode_to_utf8_without_replacement(&bytes[..n], &mut decoded, last);
        steps[at].encoded = if matches!(result, EncoderResult::InputEmpty)
            && read == input.len()
            && matches!(back, DecoderResult::InputEmpty)
            && used == n
            && decoded[..out] == *input.as_bytes()
        {
            n as u8
        } else {
            // No save stream exists past an error. Resume at a known state so
            // independent valid lines still have useful counts.
            encoder = encoding.new_encoder();
            decoder = encoding.new_decoder_without_bom_handling();
            UNMAPPABLE
        };
    }
}

#[cfg(test)]
pub fn columns(text: &str) -> usize {
    text.graphemes(true)
        .fold(0, |c, g| Tabs::default().advance(c, g))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(charset: Charset) -> Codec {
        Codec {
            charset,
            bom: false,
        }
    }

    #[test]
    fn grapheme_width_and_utf8_bytes_are_distinct() {
        for (s, chars, cols, bytes) in [
            ("ABCあい", 5, 7, 9),
            ("ｱｲｳｴｵ", 5, 5, 15),
            ("A\tB", 3, 5, 3),
            ("が", 1, 2, 3),
            ("か\u{3099}", 1, 2, 6),
            ("👨‍👩‍👧‍👦", 1, 2, 25),
        ] {
            let index = Metrics::new(s, plain(Charset::Utf8));
            let count = Count {
                chars,
                bytes: Some(bytes),
            };
            assert_eq!(index.total(), count);
            assert_eq!(index.count(s, index.range(0)), count);
            assert_eq!(columns(s), cols);
        }
        assert_eq!(columns("全角\t次"), 10);
    }

    #[test]
    fn physical_lines_keep_breaks_out_of_line_counts_but_in_selections() {
        let s = "麦\r\n\nX\r";
        let index = Metrics::new(s, plain(Charset::Utf8));
        assert_eq!(index.len(), 4);
        assert_eq!(index.ending(), "混在");
        assert_eq!(index.range(0), 0..3);
        assert_eq!(index.range(1), 5..5);
        assert_eq!(index.range(2), 6..7);
        assert_eq!(index.range(3), 8..8);
        assert_eq!(index.line(4), 0);
        assert_eq!(index.line(5), 1);
        assert_eq!(index.line(8), 3);
        assert_eq!(
            index.count(s, 3..6),
            Count {
                chars: 2,
                bytes: Some(3)
            }
        );
        assert_eq!(
            index.count(s, 4..6),
            Count {
                chars: 2,
                bytes: Some(2)
            }
        );
        for (text, ending) in [
            ("", "改行なし"),
            ("\r", "CR"),
            ("\n", "LF"),
            ("\r\n", "CRLF"),
        ] {
            let index = Metrics::new(text, plain(Charset::Utf8));
            assert_eq!(index.ending(), ending);
            assert_eq!(index.len(), if text.is_empty() { 1 } else { 2 });
        }
    }

    #[test]
    fn bom_is_file_only_and_selection_counts_utf16_surrogates() {
        let text = format!("{}😀\r\n終", "a".repeat(BLOCK - 1));
        for charset in [Charset::Utf8, Charset::Utf16Be, Charset::Utf16Le] {
            let codec = Codec { charset, bom: true };
            let index = Metrics::new(&text, codec);
            let file_size = codec.encode(&text).unwrap().len();
            assert_eq!(index.total().bytes, Some(file_size));
            let bom = if charset == Charset::Utf8 { 3 } else { 2 };
            assert_eq!(
                index.count(&text, 0..text.len()).bytes,
                Some(file_size - bom)
            );
            assert_eq!(
                index.count(&text, BLOCK - 1..BLOCK + 3),
                Count {
                    chars: 1,
                    bytes: Some(4)
                }
            );
            assert_eq!(index.count(&text, BLOCK..BLOCK + 3).bytes, None);
        }
    }

    #[test]
    fn iso_shift_state_crosses_selections_and_includes_final_reset_once() {
        let s = "日本語\r\n¥abc\\終";
        let codec = plain(Charset::Iso2022Jp);
        let index = Metrics::new(s, codec);
        assert_eq!(index.count(s, 0..3).bytes, Some(5));
        assert_eq!(index.count(s, 3..6).bytes, Some(2));
        assert_eq!(index.count(s, 6..9).bytes, Some(2));
        assert_eq!(index.count(s, 9..11).bytes, Some(5));
        assert_eq!(index.count(s, s.len() - 3..s.len()).bytes, Some(8));
        let sum: usize = s
            .char_indices()
            .map(|(at, ch)| index.count(s, at..at + ch.len_utf8()).bytes.unwrap())
            .sum();
        assert_eq!(sum, codec.encode(s).unwrap().len());
        assert_eq!(index.total().bytes, Some(sum));
    }

    #[test]
    fn rejects_lossy_or_unmappable_ranges_without_hiding_other_lines() {
        for (charset, bad) in [
            (Charset::Cp932, "¥"),
            (Charset::EucJp, "😀"),
            (Charset::Iso2022Jp, "ｱ"),
        ] {
            let codec = plain(charset);
            let s = format!("{bad}\n次A");
            assert!(codec.encode(&s).is_err());
            let index = Metrics::new(&s, codec);
            assert_eq!(index.total().bytes, None);
            assert_eq!(index.error, Some(0));
            assert_eq!(index.count(&s, index.range(0)).bytes, None);
            assert_eq!(
                index.count(&s, index.range(1)).bytes,
                Some(codec.encode("次A").unwrap().len())
            );
        }
    }
}
