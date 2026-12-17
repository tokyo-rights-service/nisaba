//! Persistent piece tree. Split and join copy only paths to the edited leaves.
//! All positions are UTF-8 byte offsets, independent of the storage encoding.
use anyhow::{Result, ensure};
use std::{
    ops::Range,
    sync::{Arc, OnceLock},
};

#[derive(Clone, Default)]
pub struct Buffer(Option<Arc<Node>>);

struct Node {
    bytes: usize,
    height: u32,
    breaks: OnceLock<Breaks>,
    body: Body,
}

#[derive(Clone, Copy, Default)]
struct Breaks {
    count: usize,
    starts_lf: bool,
    ends_cr: bool,
}

impl Breaks {
    fn scan(text: &str) -> Self {
        let mut count = 0;
        let mut cr = false;
        for byte in text.bytes() {
            count += usize::from(byte == b'\r' || (byte == b'\n' && !cr));
            cr = byte == b'\r';
        }
        Self {
            count,
            starts_lf: text.starts_with('\n'),
            ends_cr: cr,
        }
    }

    // Both children of a branch are non-empty. A CRLF straddling their
    // boundary would otherwise be counted once in each cached child.
    fn join(self, next: Self) -> Self {
        Self {
            count: self.count + next.count - usize::from(self.ends_cr && next.starts_lf),
            starts_lf: self.starts_lf,
            ends_cr: next.ends_cr,
        }
    }
}

enum Body {
    Piece { data: Arc<str>, span: Range<usize> },
    Branch(Buffer, Buffer),
}

impl From<Arc<str>> for Buffer {
    fn from(s: Arc<str>) -> Self {
        let len = s.len();
        Self::piece(s, 0..len)
    }
}

impl Buffer {
    pub fn len(&self) -> usize {
        self.0.as_ref().map_or(0, |n| n.bytes)
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }
    /// Number of physical breaks, not lines. A trailing break counts once.
    /// Unchanged subtrees share their lazy count across revisions and slices.
    pub fn line_breaks(&self) -> usize {
        self.breaks().count
    }

    /// Byte offset of a one-based physical line, including the empty line
    /// after a final break. The first lookup can populate lazy subtree counts.
    pub fn line_start(&self, number: usize) -> Option<usize> {
        let mut remaining = number.checked_sub(1)?;
        if remaining == 0 {
            return Some(0);
        }
        match &self.0.as_ref()?.body {
            Body::Branch(left, right) => {
                let breaks = left.breaks();
                // A break belongs to the subtree containing its final byte.
                let split_crlf = breaks.ends_cr && right.byte(0) == Some(b'\n');
                let before = breaks.count - usize::from(split_crlf);
                if remaining <= before {
                    left.line_start(number)
                } else {
                    right.line_start(number - before).map(|at| left.len() + at)
                }
            }
            Body::Piece { data, span } => {
                let bytes = &data.as_bytes()[span.clone()];
                for (i, &byte) in bytes.iter().enumerate() {
                    if byte == b'\n' || (byte == b'\r' && bytes.get(i + 1) != Some(&b'\n')) {
                        remaining -= 1;
                        if remaining == 0 {
                            return Some(i + 1);
                        }
                    }
                }
                None
            }
        }
    }

    fn breaks(&self) -> Breaks {
        let Some(node) = &self.0 else {
            return Breaks::default();
        };
        *node.breaks.get_or_init(|| match &node.body {
            Body::Piece { data, span } => Breaks::scan(&data[span.clone()]),
            Body::Branch(a, b) => a.breaks().join(b.breaks()),
        })
    }
    /// Locate one byte without materializing the surrounding pieces.
    pub fn byte(&self, at: usize) -> Option<u8> {
        let node = self.0.as_ref()?;
        if at >= node.bytes {
            return None;
        }
        match &node.body {
            Body::Piece { data, span } => Some(data.as_bytes()[span.start + at]),
            Body::Branch(a, _) if at < a.len() => a.byte(at),
            Body::Branch(a, b) => b.byte(at - a.len()),
        }
    }
    pub fn is_char_boundary(&self, at: usize) -> bool {
        at == self.len() || self.byte(at).is_some_and(|b| b & 0xc0 != 0x80)
    }
    fn height(&self) -> u32 {
        self.0.as_ref().map_or(0, |n| n.height)
    }

    fn piece(data: Arc<str>, span: Range<usize>) -> Self {
        if span.is_empty() {
            return Self::default();
        }
        Self(Some(Arc::new(Node {
            bytes: span.len(),
            height: 1,
            breaks: OnceLock::new(),
            body: Body::Piece { data, span },
        })))
    }

    fn branch(a: Self, b: Self) -> Self {
        if a.is_empty() {
            return b;
        }
        if b.is_empty() {
            return a;
        }
        Self(Some(Arc::new(Node {
            bytes: a.len() + b.len(),
            height: a.height().max(b.height()) + 1,
            breaks: OnceLock::new(),
            body: Body::Branch(a, b),
        })))
    }

    fn children(&self) -> (&Self, &Self) {
        match &self.0.as_ref().unwrap().body {
            Body::Branch(a, b) => (a, b),
            _ => unreachable!("rotation requires a branch"),
        }
    }

    fn balance(a: Self, b: Self) -> Self {
        if a.height() > b.height() + 1 {
            let (l, r) = a.children();
            if l.height() >= r.height() {
                return Self::branch(l.clone(), Self::branch(r.clone(), b));
            }
            let (rl, rr) = r.children();
            return Self::branch(
                Self::branch(l.clone(), rl.clone()),
                Self::branch(rr.clone(), b),
            );
        }
        if b.height() > a.height() + 1 {
            let (l, r) = b.children();
            if r.height() >= l.height() {
                return Self::branch(Self::branch(a, l.clone()), r.clone());
            }
            let (ll, lr) = l.children();
            return Self::branch(
                Self::branch(a, ll.clone()),
                Self::branch(lr.clone(), r.clone()),
            );
        }
        Self::branch(a, b)
    }

    pub(crate) fn join(a: Self, b: Self) -> Self {
        if a.height() > b.height() + 1 {
            let (l, r) = a.children();
            Self::balance(l.clone(), Self::join(r.clone(), b))
        } else if b.height() > a.height() + 1 {
            let (l, r) = b.children();
            Self::balance(Self::join(a, l.clone()), r.clone())
        } else {
            Self::branch(a, b)
        }
    }

    fn split(&self, at: usize) -> Result<(Self, Self)> {
        ensure!(
            at <= self.len(),
            tr!(
                "文書の範囲外です",
                "Outside the document",
                "超出文档范围",
                "문서 범위를 벗어났습니다"
            )
        );
        if at == 0 {
            return Ok((Self::default(), self.clone()));
        }
        if at == self.len() {
            return Ok((self.clone(), Self::default()));
        }
        match &self.0.as_ref().unwrap().body {
            Body::Piece { data, span } => {
                let mid = span.start + at;
                ensure!(
                    data.is_char_boundary(mid),
                    tr!(
                        "文字の途中では分割できません",
                        "Cannot split a character",
                        "无法在字符中间拆分",
                        "문자 중간에서 나눌 수 없습니다"
                    )
                );
                Ok((
                    Self::piece(data.clone(), span.start..mid),
                    Self::piece(data.clone(), mid..span.end),
                ))
            }
            Body::Branch(a, b) if at < a.len() => {
                let (l, r) = a.split(at)?;
                Ok((l, Self::join(r, b.clone())))
            }
            Body::Branch(a, b) => {
                let (l, r) = b.split(at - a.len())?;
                Ok((Self::join(a.clone(), l), r))
            }
        }
    }

    pub fn replace(&self, span: Range<usize>, text: &str) -> Result<Self> {
        ensure!(
            span.start <= span.end,
            tr!(
                "変更範囲が逆です",
                "Edit range is reversed",
                "编辑范围的起止位置颠倒",
                "편집 범위의 시작과 끝이 뒤바뀌었습니다"
            )
        );
        let (left, rest) = self.split(span.start)?;
        let (_, right) = rest.split(span.len())?;
        Ok(Self::join(
            Self::join(left, Self::from(Arc::from(text))),
            right,
        ))
    }

    pub fn slice(&self, span: Range<usize>) -> Result<Self> {
        ensure!(
            span.start <= span.end,
            tr!(
                "選択範囲が逆です",
                "Selection range is reversed",
                "选择范围的起止位置颠倒",
                "선택 범위의 시작과 끝이 뒤바뀌었습니다"
            )
        );
        self.split(span.start)?.1.split(span.len()).map(|(s, _)| s)
    }

    pub fn visit(&self, f: &mut impl FnMut(&str)) {
        if let Some(n) = &self.0 {
            match &n.body {
                Body::Piece { data, span } => f(&data[span.clone()]),
                Body::Branch(a, b) => {
                    a.visit(f);
                    b.visit(f)
                }
            }
        }
    }

    pub fn text(&self) -> String {
        let mut s = String::with_capacity(self.len());
        self.visit(&mut |p| s.push_str(p));
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn check(t: &Buffer) {
        if t.height() > 1 {
            let (a, b) = t.children();
            assert!(a.height().abs_diff(b.height()) <= 1);
            assert_eq!(t.len(), a.len() + b.len());
            check(a);
            check(b);
        }
    }
    #[test]
    fn physical_breaks_are_lazy_and_shared_across_edits() -> Result<()> {
        let left = Buffer::from(Arc::from("先\r"));
        let right = Buffer::from(Arc::from("\n次\n"));
        let text = Buffer::join(left.clone(), right.clone());
        assert!(left.0.as_ref().unwrap().breaks.get().is_none());
        assert_eq!(text.line_breaks(), 2);
        assert_eq!(left.0.as_ref().unwrap().breaks.get().unwrap().count, 1);
        assert_eq!(right.line_breaks(), 2);
        let apart = text.replace(left.len()..left.len(), "X")?;
        assert_eq!(apart.line_breaks(), 3);
        assert_eq!(apart.replace(4..5, "")?.line_breaks(), 2);
        assert_eq!(text.line_breaks(), 2);
        Ok(())
    }

    #[test]
    fn every_slice_counts_mixed_breaks_across_balanced_piece_boundaries() -> Result<()> {
        let text = "\n\r\n\r\r\n麦\n\n猫\r\n\r";
        let mut tree = Buffer::default();
        for c in text.chars() {
            tree = Buffer::join(tree, Buffer::from(Arc::from(c.to_string())));
        }
        for start in (0..=text.len()).filter(|&i| text.is_char_boundary(i)) {
            for end in (start..=text.len()).filter(|&i| text.is_char_boundary(i)) {
                let flat = text[start..end].replace("\r\n", "\n");
                let expected = flat.matches(['\n', '\r']).count();
                assert_eq!(
                    tree.slice(start..end)?.line_breaks(),
                    expected,
                    "{start}..{end}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn line_starts_handle_empty_text_mixed_endings_and_every_piece_split() -> Result<()> {
        for text in ["", "猫", "猫\r\n麦\n\r\r\n\n最後\r", "\n\n", "先\r\n次"] {
            let mut starts = vec![0];
            let mut chars = text.char_indices().peekable();
            while let Some((i, c)) = chars.next() {
                if c == '\n' || (c == '\r' && !matches!(chars.peek(), Some((_, '\n')))) {
                    starts.push(i + 1);
                }
            }
            let buffer = Buffer::from(Arc::from(text));
            for at in (0..=text.len()).filter(|&i| text.is_char_boundary(i)) {
                let (a, b) = buffer.split(at)?;
                let tree = Buffer::join(a, b);
                for (i, &pos) in starts.iter().enumerate() {
                    assert_eq!(tree.line_start(i + 1), Some(pos), "{text:?} split {at}");
                }
                assert_eq!(tree.line_start(0), None);
                assert_eq!(tree.line_start(starts.len() + 1), None);
                assert_eq!(tree.line_start(usize::MAX), None);
            }
        }
        Ok(())
    }

    #[test]
    fn distant_line_lookup_tracks_edits_and_preserves_the_snapshot() -> Result<()> {
        let mut text = Buffer::default();
        let piece = Buffer::from(Arc::from("字\r\n".repeat(16384)));
        for _ in 0..128 {
            text = Buffer::join(text, piece.clone());
        }
        let line = 1_000_001;
        let expected = (line - 1) * "字\r\n".len();
        assert_eq!(text.line_start(line), Some(expected));
        let edited = text.replace(3..5, "文")?;
        assert_eq!(edited.line_start(line), Some(expected + "字文".len()));
        assert_eq!(text.line_start(line), Some(expected));
        Ok(())
    }

    #[test]
    fn edits_match_string_and_remain_balanced() -> Result<()> {
        let original = Buffer::from(Arc::from("文書😀"));
        assert!(original.replace(2..3, "").is_err());
        let mut t = original.clone();
        let mut s = t.text();
        let mut seed = 7u64;
        for i in 0..5000 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let at = s.floor_char_boundary((seed as usize) % (s.len() + 1));
            let end = s.ceil_char_boundary((at + (i % 5)).min(s.len()));
            let v = ["a", "ß", "🗒", "あいう", ""][i % 5];
            t = t.replace(at..end, v)?;
            s.replace_range(at..end, v);
            if i % 50 == 0 {
                check(&t);
                assert_eq!(s, t.text());
            }
        }
        assert_eq!(original.text(), "文書😀");
        assert_eq!(s, t.text());
        Ok(())
    }
}
