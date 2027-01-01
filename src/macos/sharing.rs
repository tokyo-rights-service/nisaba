use super::{services::Worker, *};
use crate::{
    bridge::{self, App, Incoming, Reply, Request as Message, Server, Source},
    rows::{Location, Rows},
    transfer,
};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Sharing {
    server: Option<Server>,
    sending: Option<Worker<Reply>>,
    receiving: Option<Worker<Offer>>,
    linked: BTreeSet<u64>,
    waiting: Option<Incoming>,
}
struct Offer {
    incoming: Incoming,
    file: FileSession,
    delimiter: char,
    header: usize,
    range: Option<Range<usize>>,
}
fn accept(message: &Message) -> Result<(FileSession, char, usize, Option<Range<usize>>)> {
    match message {
        Message::Open(src) => {
            let file = transfer::receive_file(src)?;
            let locate = |line, column| {
                Rows::locate(
                    file.document().buffer(),
                    src.delimiter as u8,
                    Location::Cell(line, column),
                )
                .context("Cell not found")
            };
            if let Some(row) = src.header {
                locate(row as u64, 1)?;
            }
            let range = match (src.line, src.column) {
                (Some(line), Some(column)) => Some(locate(line, column)?.range),
                (None, None) => None,
                _ => bail!("Incomplete position"),
            };
            Ok((file, src.delimiter, src.header.unwrap_or(0), range))
        }
        Message::Copy {
            text,
            delimiter,
            header,
        } => {
            transfer::validate_copy(text, *delimiter)?;
            let mut doc = Document::new("");
            doc.replace(0..0, text)?;
            Ok((
                FileSession::draft(doc, codec("UTF-8")?),
                *delimiter,
                usize::from(*header),
                None,
            ))
        }
        Message::Saved { .. } => bail!("Unexpected notification"),
    }
}
impl Backend {
    pub(super) fn share(&mut self, q: Request) -> Result<Value> {
        let state = &mut self.sharing;
        match q.op.as_str() {
            "listen" => {
                if state.server.is_none() {
                    state.server = Some(Server::start(App::Nisaba)?);
                }
            }
            "validateSeere" => bridge::validate_executable(App::Nisaba, Path::new(&q.path))?,
            "send" => {
                ensure!(state.sending.is_none(), "Transfer in progress");
                let s = self.files.get(&q.id).context("Closed")?;
                let file = &s.file;
                let doc = file.document();
                ensure!(doc.revision().sequence() == q.revision, "Document changed");
                let delimiter = delimiter(&q.mode)?;
                let peer = (!q.path.is_empty()).then(|| PathBuf::from(&q.path));
                if let Some(ref path) = peer {
                    bridge::validate_executable(App::Nisaba, path)?;
                }
                if q.action == "original" {
                    ensure!(
                        !q.simple && doc.complete() && !doc.dirty(),
                        "Save first and disable simple delimiters"
                    );
                    let path = file.path().context("Save first")?;
                    ensure!(transfer::supported(path), "CSV, TSV or TXT required");
                    let src = Source {
                        path: path.into(),
                        sha256: transfer::fingerprint(file),
                        encoding: file.codec().charset.name().into(),
                        bom: file.codec().bom,
                        delimiter,
                        header: (q.header > 0).then_some(q.header),
                        line: None,
                        column: None,
                    };
                    let at = s.page.start + q.start;
                    let buffer = doc.buffer().clone();
                    state.sending = Some(Worker::spawn(move |_| {
                        bridge::send(
                            App::Nisaba,
                            peer,
                            transfer::original(src, buffer, Location::Caret(at))?,
                        )
                    }));
                } else {
                    let text = if q.action == "selection" {
                        ensure!(q.start < q.end && q.end <= s.page.len(), "Select text");
                        doc.buffer()
                            .slice(s.page.start + q.start..s.page.start + q.end)?
                            .text()
                    } else {
                        ensure!(
                            doc.complete() && doc.buffer().len() <= NORMAL as usize,
                            "Copy limit 8 MiB"
                        );
                        doc.text()
                    };
                    transfer::validate_copy(&text, delimiter)?;
                    state.sending = Some(Worker::spawn(move |_| {
                        bridge::send(
                            App::Nisaba,
                            peer,
                            Message::Copy {
                                text,
                                delimiter,
                                header: q.header > 0,
                            },
                        )
                    }));
                }
            }
            "sent" => {
                let Some(reply) = Worker::take(&mut state.sending)? else {
                    return Ok(json!({"pending":true}));
                };
                return match reply {
                    Reply::Opened { positioned, .. } => {
                        if q.flag {
                            state.linked.insert(q.id);
                        }
                        Ok(json!({"positioned":positioned}))
                    }
                    Reply::Legacy => Ok(json!({"legacy":true})),
                    Reply::Failed(message) | Reply::Attention(message) => bail!("{message}"),
                    Reply::Ignored => bail!("Check seere"),
                };
            }
            "notify" => {
                if state.linked.contains(&q.id)
                    && let Some(s) = self.files.get(&q.id)
                    && let Some(path) = s.file.path()
                {
                    let msg = Message::Saved {
                        path: path.into(),
                        sha256: transfer::fingerprint(&s.file),
                    };
                    std::thread::spawn(move || {
                        let _ = bridge::send(App::Nisaba, None, msg);
                    });
                }
            }
            "receive" => {
                if state.waiting.is_some() {
                    return Ok(json!({}));
                }
                if state.receiving.is_none() {
                    if let Some(incoming) = state.server.as_ref().and_then(Server::poll) {
                        state.receiving =
                            Some(Worker::spawn(move |_| match accept(&incoming.request) {
                                Ok((file, delimiter, header, range)) => Ok(Offer {
                                    incoming,
                                    file,
                                    delimiter,
                                    header,
                                    range,
                                }),
                                Err(err) => {
                                    incoming.reply(Reply::Failed(err.to_string()));
                                    Err(err)
                                }
                            }));
                    }
                    return Ok(json!({}));
                }
                let Some(offer) = Worker::take(&mut state.receiving)? else {
                    return Ok(json!({}));
                };
                let mut out = json!({"offer":true,"mode":if offer.delimiter==','{"csv"}else{"tsv"},"header":offer.header});
                if let Some(range) = offer.range {
                    out["start"] = range.start.into();
                    out["end"] = range.end.into();
                }
                if let Some((id, current)) = self
                    .files
                    .iter()
                    .find(|(_, s)| s.file.path().is_some() && s.file.path() == offer.file.path())
                {
                    out["id"] = (*id).into();
                    out["changed"] = (current.file.document().dirty()
                        || current.file.original_sha256() != offer.file.original_sha256()
                        || current.file.codec() != offer.file.codec())
                    .into();
                } else {
                    out["file"] = self.add(Session::new(offer.file))?;
                }
                self.sharing.waiting = Some(offer.incoming);
                return Ok(out);
            }
            "answer" => {
                if let Some(request) = state.waiting.take() {
                    let reply = if !q.text.is_empty() {
                        Reply::Attention(q.text)
                    } else {
                        if matches!(request.request, Message::Open(_)) {
                            state.linked.insert(q.id);
                        }
                        Reply::Opened {
                            existing: q.flag,
                            positioned: q.count > 0,
                        }
                    };
                    request.reply(reply);
                }
            }
            _ => bail!("Unknown action"),
        }
        Ok(json!({}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn incoming_copy_is_unsaved_and_has_no_path() -> Result<()> {
        let text = "name\tprice\n麦\t30";
        let (file, delimiter, header, range) = accept(&Message::Copy {
            text: text.into(),
            delimiter: '\t',
            header: true,
        })?;
        assert!(file.path().is_none() && file.document().dirty());
        assert_eq!(file.document().text(), text);
        assert_eq!((delimiter, header, range), ('\t', 1, None));
        Ok(())
    }
    #[test]
    fn incoming_original_checks_revision_and_locates_cell() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().canonicalize()?.join("test.csv");
        let text = "key,value\r\n1,\"A,B\"\r\n2,麦";
        std::fs::write(&path, text)?;
        let file = FileSession::open(&path, Some(codec("UTF-8")?))?;
        let message = Message::Open(Source {
            path: path.clone(),
            sha256: transfer::fingerprint(&file),
            encoding: Charset::Utf8.name().into(),
            bom: false,
            delimiter: ',',
            header: Some(1),
            line: Some(3),
            column: Some(2),
        });
        let (_, _, _, range) = accept(&message)?;
        assert_eq!(&text[range.unwrap()], "麦");
        std::fs::write(path, "different")?;
        assert!(accept(&message).is_err());
        Ok(())
    }
}
