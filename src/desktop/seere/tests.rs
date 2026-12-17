use super::{
    Charset, Codec, FileSession, Layout, Location, Mode, Request, Rows, Source, Tab, UTF8,
    delimited, original, prepare, receive_original,
};
#[cfg(windows)]
use super::{PathBuf, Peer, Reply, bridge};
use anyhow::Result;
#[cfg(windows)]
use anyhow::{Context as _, ensure};
use nisaba::buffer::Buffer;
use std::fs;
use std::path::Path;

const T2: &str = "code,title,note\r\n00123,\"秋, \"\"風\"\"\r\n続き\",\n00124,星,末尾";

fn sample(path: &Path, codec: Codec) -> Result<Source> {
    fs::write(path, codec.encode(T2)?)?;
    let tab = Tab::opened(FileSession::open(path, Some(codec))?, Mode::Csv);
    let Request::Open(s) = original(
        tab.source(Layout {
            csv: true,
            header: 1,
        })?,
        tab.file.document().buffer().clone(),
        Location::Caret(T2.find('星').unwrap()),
    )?
    else {
        unreachable!()
    };
    Ok(s)
}
#[test]
fn t2_roundtrip_preserves_physical_line_header_bom_and_bytes() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("明細 ＆ test.csv");
    for charset in [
        Charset::Utf8,
        Charset::Cp932,
        Charset::EucJp,
        Charset::Utf16Le,
        Charset::Utf16Be,
    ] {
        let codec = Codec {
            charset,
            bom: matches!(charset, Charset::Utf16Le | Charset::Utf16Be | Charset::Utf8),
        };
        let mut s = sample(&path, codec)?;
        assert_eq!((s.line, s.column, s.header), (Some(4), Some(2), Some(1)));
        let tab = receive_original(&s)?;
        assert_eq!(tab.file.codec(), codec);
        assert_eq!(&T2[tab.selection.head..tab.selection.anchor], "星");
        assert_eq!(tab.linked_header, Some(1));
        s.line = Some(3);
        assert!(receive_original(&s).is_err());
        s.line = Some(2);
        s.column = Some(3);
        assert!(receive_original(&s)?.linked_empty.is_some());
        assert_eq!(fs::read(&path)?, codec.encode(T2)?);
    }
    Ok(())
}
#[test]
fn position_matches_editor_across_separators_and_pieces() -> Result<()> {
    for text in [T2, "a,,b\r\n,2,\nq,\r\n\n", "\"a\"\"b\r\nx\",2\r3,"] {
        let mut b = Buffer::default();
        for ch in text.chars() {
            b = b.replace(b.len()..b.len(), &ch.to_string())?;
        }
        let table = delimited::parse(text, ',', false);
        for at in text.char_indices().map(|v| v.0).chain([text.len()]) {
            let found = Rows::locate(&b, b',', Location::Caret(at));
            let expected = table
                .cell_at(at)
                .map(|(row, col)| crate::pages::CellPosition {
                    line: table.rows[row].line as u64,
                    column: col + 1,
                    range: table.rows[row].cells[col].range.clone(),
                });
            assert_eq!(found, expected, "at {at}");
        }
    }
    Ok(())
}
#[test]
fn reject_stale_original_and_protect_edits() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("test.csv");
    let s = sample(&path, UTF8)?;
    let mut tab = receive_original(&s)?;
    let mut other = receive_original(&s)?;
    tab.compatible(&other)?;
    tab.simple = true;
    assert!(tab.compatible(&other).is_err());
    tab.simple = false;
    other.mode = Mode::Tsv;
    assert!(tab.compatible(&other).is_err());
    tab.file.document_mut().replace(0..0, "未保存")?;
    assert!(
        tab.source(Layout {
            csv: true,
            header: 1
        })
        .is_err()
    );
    assert!(tab.compatible(&receive_original(&s)?).is_err());
    fs::write(&path, "changed")?;
    assert!(receive_original(&s).is_err());
    assert!(
        original(
            s,
            other.file.document().buffer().clone(),
            Location::Caret(0)
        )
        .is_err()
    );
    assert_eq!(tab.file.document().text(), format!("未保存{T2}"));
    Ok(())
}
#[test]
fn copy_is_an_independent_dirty_tab_with_no_destination() -> Result<()> {
    let copy = |text: &str| {
        prepare(&Request::Copy {
            text: text.into(),
            delimiter: '\t',
            header: false,
        })
    };
    let text = "001\t\"a\r\nb\"\t";
    let tab = copy(text)?;
    assert!(tab.file.document().dirty() && tab.file.path().is_none());
    assert_eq!(tab.file.document().text(), text);
    assert_eq!(tab.mode, Mode::Tsv);
    assert!(copy("\"unfinished").is_err());
    Ok(())
}

// Explicitly started by the local Windows smoke test. Both windows must be
// running in the test's isolated state directory. Never launch a fallback.
#[cfg(windows)]
#[test]
#[ignore = "requires paired GUI processes in a fresh private test directory"]
fn paired_receivers() -> Result<()> {
    let dir =
        PathBuf::from(std::env::var_os("NISABA_SEERE_DIR").context("isolated profile required")?);
    ensure!(
        dir.starts_with(std::env::temp_dir()) && dir.join("paired-test").exists(),
        "test marker required"
    );
    let path = dir.join("T2 新規.csv");
    let source = sample(&path, UTF8)?;
    for from in [Peer::Seere, Peer::Nisaba] {
        for existing in [false, true] {
            let reply = bridge::send(
                from,
                Some(dir.join("no-launch")),
                Request::Open(source.clone()),
            )?;
            ensure!(
                matches!(reply,Reply::Opened{existing:x,positioned:true} if x==existing),
                "{from:?} reply {reply:?}"
            );
        }
    }
    assert_eq!(fs::read(&path)?, T2.as_bytes());
    Ok(())
}

#[test]
fn detached_tab_uses_its_own_layout_and_selection_with_the_shared_original() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("二窓.csv");
    let mut source = sample(&path, UTF8)?;
    source.line = Some(2);
    source.column = Some(3);
    let incoming = receive_original(&source)?;
    let mut shared = Tab::opened(FileSession::open(&path, Some(UTF8))?, Mode::Tsv);
    shared.simple = true;
    shared.linked_header = Some(0);
    // The main window's independent interpretation cannot override this view.
    assert!(shared.compatible(&incoming).is_err());
    shared.compatible_view(&incoming, Mode::Csv, false, Some(1))?;
    assert!(
        shared
            .compatible_view(&incoming, Mode::Csv, false, Some(0))
            .is_err()
    );
    assert!(
        shared
            .compatible_view(&incoming, Mode::Csv, true, Some(1))
            .is_err()
    );

    let mut detached = Tab::opened(shared.file.stage_view(), Mode::Csv);
    detached.selection = incoming.selection;
    detached.linked_empty = incoming
        .linked_empty
        .map(|(_, at, d, l, c)| (shared.file.document().revision(), at, d, l, c));
    let layout = Layout {
        csv: true,
        header: 1,
    };
    assert!(detached.file.path().is_none());
    let target = detached.seere_position(layout);
    assert!(matches!(target, Location::Cell(2, 3)));
    let Request::Open(sent) = original(
        shared.source(layout)?,
        shared.file.document().buffer().clone(),
        target,
    )?
    else {
        unreachable!()
    };
    assert_eq!(
        (sent.path, sent.line, sent.column),
        (source.path, Some(2), Some(3))
    );
    shared.file.document_mut().replace(0..0, "未保存")?;
    assert!(
        shared
            .compatible_view(&incoming, Mode::Csv, false, Some(1))
            .is_err()
    );
    assert_eq!(fs::read(path)?, T2.as_bytes());
    Ok(())
}
