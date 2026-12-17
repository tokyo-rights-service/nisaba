use anyhow::Result;
use nisaba::{
    codec::{Charset, Codec},
    delimited,
    document::Document,
    json, markdown,
    storage::FileSession,
};
use std::fs;

const UTF8: Codec = Codec {
    charset: Charset::Utf8,
    bom: false,
};

#[test]
fn tsv_cell_patch_is_the_only_byte_difference() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("明細 12月.tsv");
    let original = "\u{feff}00123\t\"麦の歌\"\t\t12500\t\r\n00124\t星の記憶\t\t8300\t";
    fs::write(&path, original)?;
    let mut file = FileSession::open(&path, None)?;
    let d = file.document_mut();
    let source = d.text();
    let table = delimited::index(&source, '\t', false);
    assert_eq!(table.cell_at(source.find("00123").unwrap()), Some((0, 0)));
    assert!(!d.dirty());
    let patch = table.replacement(0, 1, "黄金の麦")?;
    d.apply(d.revision(), vec![patch])?;
    assert!(d.undo());
    assert!(!d.dirty());
    assert!(d.redo());
    file.save()?;
    let expected = original.replace("麦の歌", "黄金の麦");
    assert_eq!(fs::read(&path)?, expected.as_bytes());
    let reopen = FileSession::open(&path, None)?;
    assert_eq!(
        reopen.document().text(),
        expected.trim_start_matches('\u{feff}')
    );
    assert!(file.document_mut().undo());
    assert!(file.document().dirty());
    Ok(())
}

#[test]
fn pasted_tsv_switches_without_an_undo_step() -> Result<()> {
    let source = "00123\t\"麦の歌\"\t\t12500\t\r\n00124\t星の記憶\t\t8300\t";
    let mut file = FileSession::draft(Document::new(""), UTF8);
    let doc = file.document_mut();
    doc.replace(0..0, source)?;
    let rev = doc.revision();
    let at = source.find("麦の歌").unwrap();
    let text = doc.text();
    let quoted = delimited::index(&text, '\t', false);
    let simple = delimited::index(&text, '\t', true);
    for idx in [&quoted, &simple] {
        assert_eq!(idx.cell_at(at), Some((0, 1)));
        assert_eq!(&text[idx.cell_range(0, 1).unwrap()], "\"麦の歌\"");
        assert_eq!(idx.cell_range(1, 4), Some(text.len()..text.len()));
    }
    assert_eq!(simple.cells(0, 1..2).unwrap()[0].value, "\"麦の歌\"");
    assert_eq!(quoted.cells(0, 1..2).unwrap()[0].value, "麦の歌");
    doc.apply(rev, vec![quoted.replacement(0, 1, "黄金の麦")?])?;
    assert!(doc.undo());
    assert_eq!(doc.text(), source);
    assert!(doc.undo());
    assert_eq!(doc.text(), "");
    assert!(doc.redo() && doc.redo());
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("貼付.tsv");
    file.save_as_new(&path, UTF8)?;
    let expected = "00123\t\"黄金の麦\"\t\t12500\t\r\n00124\t星の記憶\t\t8300\t";
    assert_eq!(fs::read(&path)?, expected.as_bytes());
    Ok(())
}

#[test]
fn quoted_csv_and_malformed_tail_survive_cell_edits() -> Result<()> {
    let original = "code,title,note\r\n00123,\"秋, \"\"風\"\"\r\n続き\",\n00124,星,末尾";
    let suffix = "\r\n\n短い\r長い,,,列\n\"未閉じ\n次";
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("引用.csv");
    fs::write(&path, format!("{original}{suffix}"))?;
    let mut file = FileSession::open(&path, Some(UTF8))?;
    let doc = file.document_mut();
    let text = doc.text();
    let quoted = delimited::index(&text, ',', false);
    assert_eq!(quoted.line(2), Some(4));
    assert_eq!(quoted.issue.as_ref().unwrap().line, 8);
    assert!(quoted.replacement(6, 0, "x").is_err());
    assert_eq!(quoted.cell_at(text.find("続き").unwrap()), Some((1, 1)));
    assert!(quoted.cell_range(4, 2).is_none());
    let simple = delimited::index(&text, ',', true);
    assert_eq!(simple.line(8), Some(9));
    assert!(simple.issue.is_none());
    assert!(simple.replacement(7, 0, "改\n行").is_err());
    assert!(!doc.dirty());
    doc.apply(
        doc.revision(),
        vec![quoted.replacement(1, 1, "冬, \"雪\"\n続き")?],
    )?;
    let text = doc.text();
    let updated = delimited::index(&text, ',', false);
    doc.apply(doc.revision(), vec![updated.replacement(4, 2, "追加")?])?;
    assert!(doc.undo());
    assert_eq!(doc.text(), text);
    assert!(doc.redo());
    let at = doc.text().find('星').unwrap();
    doc.replace(at..at + '星'.len_utf8(), "空")?;
    file.save()?;
    let expected = "code,title,note\r\n00123,\"冬, \"\"雪\"\"\n続き\",\n00124,空,末尾\r\n\n短い,,追加\r長い,,,列\n\"未閉じ\n次";
    assert_eq!(fs::read(&path)?, expected.as_bytes());
    let reopened = FileSession::open(&path, Some(UTF8))?;
    let source = reopened.document().text();
    let idx = delimited::index(&source, ',', false);
    assert_eq!(idx.cells(1, 1..2).unwrap()[0].value, "冬, \"雪\"\n続き");
    assert_eq!(idx.cells(2, 1..2).unwrap()[0].value, "空");
    assert_eq!(idx.line(4), Some(6));
    assert_eq!(idx.cells(4, 2..3).unwrap()[0].value, "追加");
    Ok(())
}

#[test]
fn new_meeting_note_split_preview_and_save() -> Result<()> {
    let mut file = FileSession::draft(Document::new(""), UTF8);
    let doc = file.document_mut();
    doc.replace(
        0..0,
        "定例会\r\n- [ ] 修正\n本文  \n続き\n\n~~~text\n- [ ] 例\n~~~\n",
    )?;
    doc.replace(0..0, "# ")?;
    let before = doc.text();
    let task = markdown::toggle_task(&before, before.find("修正").unwrap())?;
    doc.apply(doc.revision(), vec![task])?;
    assert!(markdown::preview(&doc.text()).contains("☑ 修正"));
    let v = doc.revision();
    doc.undo();
    assert!(markdown::preview(&doc.text()).contains("☐ 修正"));
    assert_ne!(doc.revision(), v);
    doc.redo();
    let before_table = doc.text();
    let table = markdown::table(&[vec![
        "00123".into(),
        "麦|秋".into(),
        "".into(),
        "12500".into(),
    ]])?;
    let end = doc.buffer().len();
    doc.replace(end..end, &table)?;
    assert!(doc.undo());
    assert_eq!(doc.text(), before_table);
    doc.redo();
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("議事録.md");
    file.save_as_new(&path, UTF8)?;
    let reopened = FileSession::open(&path, Some(UTF8))?;
    assert_eq!(reopened.document().text(), before_table + &table);
    Ok(())
}

#[test]
fn json_edit_does_not_rewrite_other_tokens() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("作品.json");
    let source = r#"{"works":[{"code":"00123","title":"\u9ea6","price":1.00,"n":null,"n":false}]}"#;
    fs::write(&path, source)?;
    let mut file = FileSession::open(&path, None)?;
    let node = json::nodes(source)?
        .into_iter()
        .find(|n| n.path == "$.works[0].title")
        .unwrap();
    let patch = json::replacement(source, &node, r#""黄金の麦""#)?;
    let doc = file.document_mut();
    doc.apply(doc.revision(), vec![patch])?;
    file.save()?;
    assert_eq!(
        FileSession::open(&path, Some(UTF8))?.document().text(),
        source.replace(r#"\u9ea6"#, "黄金の麦")
    );
    Ok(())
}

#[test]
fn failed_writes_keep_original_and_unsaved_edits() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("original.txt");
    let codec = Codec {
        charset: Charset::Cp932,
        bom: false,
    };
    let bytes = codec.encode("文書\r\n2\n3\r")?;
    fs::write(&path, &bytes)?;
    let mut f = FileSession::open(&path, Some(codec))?;
    f.document_mut().replace(0..0, "😊")?;
    assert!(f.save().is_err());
    assert_eq!(fs::read(&path)?, bytes);
    assert!(f.document_mut().undo());
    f.document_mut().replace(0..0, "変更")?;
    assert!(f.save_as_new(&path, UTF8).is_err());
    assert_eq!(fs::read(&path)?, bytes);
    fs::write(&path, "他の編集内容")?;
    assert!(f.save().is_err());
    assert_eq!(fs::read_to_string(&path)?, "他の編集内容");
    assert!(f.document().dirty());
    assert!(f.document().text().starts_with("変更"));
    assert!(f.save_as_new(&dir.path().join("absent/x"), UTF8).is_err());
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}

#[test]
fn partial_file_cannot_be_saved_as_complete() -> Result<()> {
    let mut doc = Document::streaming();
    doc.receive(0, b"01\t\"a", false)?;
    doc.replace(0..2, "00123")?;
    let mut f = FileSession::draft(doc, UTF8);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("output.tsv");
    assert!(f.save_as_new(&path, UTF8).is_err());
    assert!(!path.exists());
    f.document_mut().receive(5, b"\"\t\r\n", true)?;
    f.save_as_new(&path, UTF8)?;
    assert_eq!(fs::read_to_string(&path)?, "00123\t\"a\"\t\r\n");
    Ok(())
}

#[test]
fn save_as_keeps_bom_and_original_encoding() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for charset in [
        Charset::Utf8,
        Charset::Utf16Le,
        Charset::Utf16Be,
        Charset::Cp932,
        Charset::EucJp,
    ] {
        let codec = Codec {
            charset,
            bom: matches!(charset, Charset::Utf8 | Charset::Utf16Le | Charset::Utf16Be),
        };
        let source = dir.path().join("original.txt");
        let path = dir.path().join(charset.name());
        let bytes = codec.encode("確認\r\n本文\r")?;
        fs::write(&source, &bytes)?;
        let mut file = FileSession::open(&source, Some(codec))?;
        file.document_mut().replace(0..0, "変更")?;
        file.save_as_new(&path, file.codec())?;
        assert_eq!(fs::read(&source)?, bytes);
        assert_eq!(fs::read(&path)?, codec.encode("変更確認\r\n本文\r")?);
    }
    Ok(())
}

#[test]
fn iso2022_edits_require_explicit_utf8_export() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("original.txt");
    let copy = dir.path().join("copy.txt");
    let codec = Codec {
        charset: Charset::Iso2022Jp,
        bom: false,
    };
    let bytes = codec.encode("議事録")?;
    fs::write(&path, &bytes)?;
    let mut file = FileSession::open(&path, None)?;
    file.document_mut().replace(0..0, "仮")?;
    assert!(file.save().is_err());
    assert!(file.save_as_new(&copy, codec).is_err());
    assert!(file.document().dirty());
    file.save_as_new(&copy, UTF8)?;
    assert_eq!(fs::read(&path)?, bytes);
    assert_eq!(fs::read_to_string(&copy)?, "仮議事録");
    Ok(())
}

#[test]
fn edit_json_records_preserves_invalid_lines_bom_and_exact_newlines() -> Result<()> {
    use json::Dialect;
    let dir = tempfile::tempdir()?;
    for (name, dialect, text) in [
        (
            "書誌.jsonc",
            Dialect::Jsonc,
            "\u{feff}{//注釈\r\n\"title\":\"星\", /* 価格 */ \"price\":1.00,}\n",
        ),
        (
            "書誌.jsonl",
            Dialect::Jsonl,
            "\u{feff}{\"id\":\"00123\"}\r\n{bad}\n{\"title\":\"星\"}\r",
        ),
        (
            "書誌.ndjson",
            Dialect::Ndjson,
            "\u{feff}{bad}\r\n \n{\"title\":\"星\"}",
        ),
    ] {
        let path = dir.path().join(name);
        fs::write(&path, text)?;
        let mut file = FileSession::open(&path, None)?;
        let doc = file.document_mut();
        let source = doc.text();
        let index = json::analyze(&source, dialect);
        let node = index.nodes.iter().find(|n| n.path == "$.title").unwrap();
        let patch = json::replace_value(&source, node, r#""黄金の麦""#, dialect, false)?;
        doc.apply(doc.revision(), vec![patch])?;
        file.save()?;
        assert_eq!(fs::read(&path)?, text.replace("星", "黄金の麦").as_bytes());
        assert!(file.document_mut().undo());
        file.save()?;
        assert_eq!(fs::read(&path)?, text.as_bytes());
    }
    Ok(())
}
