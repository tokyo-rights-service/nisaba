//! A range and an edit-chain marker per view. Appending data does not
//! invalidate an existing page or make an in-progress edit stale.
use super::*;
use nisaba::document::StreamAnchor;

pub(super) fn map_page(
    doc: &Document,
    anchor: &StreamAnchor,
    range: &mut Range<usize>,
    state: &mut ViewState,
) {
    let map = |pos, right| doc.map_stream_offset(anchor, pos, right);
    *range = map(range.start, false)..map(range.end, true);
    let (a, h) = (state.anchor, state.head);
    state.anchor = map(a, a >= h);
    state.head = map(h, h >= a);
}

impl Peer {
    pub(super) fn current(&self, doc: &Document) -> bool {
        self.revision == doc.revision() || self.anchor.as_ref().is_some_and(|a| doc.same_edits(a))
    }

    pub(super) fn absolute(&self, input: &Input) -> ViewState {
        let mut state = input.state();
        state.head += self.page.start;
        state.anchor += self.page.start;
        state
    }

    pub(super) fn load(&mut self, tab: &Tab, mut state: ViewState, cx: &mut App) {
        let doc = tab.file.document();
        let local = if tab.file.is_streamed() {
            self.anchor = Some(doc.stream_anchor());
            pages::prepare_page(doc.buffer(), &mut self.page, &mut state)
        } else {
            self.page = tab.visible();
            state
        };
        let text = doc
            .buffer()
            .slice(self.page.clone())
            .expect("validated view range")
            .text();
        self.input.update(cx, |i, cx| {
            i.set_range(text, local, tab, self.page.clone(), cx)
        });
        self.revision = doc.revision();
        self.message.clear();
    }

    pub(super) fn refresh(&mut self, tab: &Tab, cx: &mut App) {
        let doc = tab.file.document();
        let input = self.input.read(cx);
        if let Some(anchor) = &self.anchor {
            if doc.same_edits(anchor) && !self.page.is_empty() {
                self.revision = doc.revision();
                return;
            }
            let mut state = self.absolute(input);
            map_page(doc, anchor, &mut self.page, &mut state);
            self.load(tab, state, cx);
        } else {
            let text = tab.visible_text();
            let state = input.mirror_state(&text);
            self.page = tab.visible();
            self.input
                .update(cx, |i, cx| i.set_document(text, state, tab, cx));
            self.message.clear();
            self.revision = doc.revision();
        }
    }

    pub(super) fn navigate(&mut self, tab: &Tab, m: pages::Move, cx: &mut App) -> Result<()> {
        ensure!(
            tab.file.is_streamed(),
            tr!(
                "段階読込の文書のみ",
                "Incrementally loaded documents only",
                "仅适用于分段加载的文档",
                "단계별로 불러오는 문서 전용"
            )
        );
        let mut state = ViewState::default();
        if pages::navigate_page(tab.file.document().buffer(), &mut self.page, &mut state, m) {
            self.load(tab, state, cx);
        } else if tab.has_more() && matches!(m, pages::Move::Forward) {
            anyhow::bail!(tr!(
                "ここまで読み込み済みです",
                "Loaded up to this point",
                "已加载至此处",
                "여기까지 불러왔습니다"
            ))
        }
        Ok(())
    }

    pub fn range_label(&self) -> String {
        format!("{}–{} B", self.page.start, self.page.end)
    }
}

#[cfg(test)]
mod tests {
    use super::{Document, ViewState, map_page, pages};
    #[test]
    fn distant_pages_survive_edit_append_and_history() {
        let mut d = Document::streaming();
        let s = "あいうえお\r\n".repeat(20000);
        d.receive(0, s.as_bytes(), false).unwrap();
        let mut p = 0..0;
        let mut cursor = ViewState::default();
        assert!(pages::navigate_page(
            d.buffer(),
            &mut p,
            &mut cursor,
            pages::Move::Last
        ));
        let before = p.clone();
        let initial = d.stream_anchor();
        d.replace(0..3, "先頭").unwrap();
        d.receive(s.len(), "追加".as_bytes(), true).unwrap();
        map_page(&d, &initial, &mut p, &mut cursor);
        assert_eq!(p, before.start + 3..before.end + 3);
        assert_eq!(cursor.head, p.end);
        let edited = d.stream_anchor();
        d.undo();
        map_page(&d, &edited, &mut p, &mut cursor);
        assert_eq!(p, before);
        assert_eq!(cursor.head, s.len());
        let local = pages::prepare_page(d.buffer(), &mut p, &mut cursor);
        assert_eq!(local.head, p.len());
        assert!(p.len() <= pages::BLOCK);
    }
}
