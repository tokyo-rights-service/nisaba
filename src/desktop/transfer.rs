use crate::{
    bridge::{Request, Source},
    folders,
    rows::{Location, Rows},
};
use anyhow::{Context, Result, ensure};
use nisaba::{
    codec::{Charset, Codec},
    delimited,
    storage::FileSession,
};
use sha2::{Digest, Sha256};
use std::{io::Read, path::Path};
const COPY_LIMIT: usize = 8 * 1024 * 1024;
pub(crate) fn supported(path: &Path) -> bool {
    path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
        ["csv", "tsv", "txt"]
            .iter()
            .any(|e| s.eq_ignore_ascii_case(e))
    })
}

pub(crate) fn fingerprint(file: &FileSession) -> String {
    hex(file.original_sha256())
}
pub(crate) fn hex(bytes: [u8; 32]) -> String {
    use std::fmt::Write;
    let mut hash = String::with_capacity(64);
    for n in bytes {
        write!(hash, "{n:02x}").unwrap();
    }
    hash
}

// Verify again before launching, including the path-only compatibility case.
pub(crate) fn original(
    mut source: Source,
    buffer: nisaba::buffer::Buffer,
    target: Location,
) -> Result<Request> {
    folders::check_file(&source.path)?;
    let mut hash = Sha256::new();
    let mut f = std::fs::File::open(&source.path)?.take(nisaba::stream::MAX_BYTES + 1);
    let mut bytes = vec![0; 128 * 1024];
    loop {
        let count = f.read(&mut bytes)?;
        if count == 0 {
            break;
        }
        hash.update(&bytes[..count]);
    }
    ensure!(
        f.limit() != 0 && hex(hash.finalize().into()) == source.sha256,
        tr!(
            "原本が変更されました。現在の内容を渡すには一時コピーを選択してください",
            "The original file changed. Choose a temporary copy to send the current contents.",
            "原文件已更改。请选择临时副本以发送当前内容。",
            "원본 파일이 변경되었습니다. 현재 내용을 보내려면 임시 사본을 선택하세요."
        )
    );
    if let Some(pos) = Rows::locate(&buffer, source.delimiter as u8, target)
        && pos.line > source.header.unwrap_or_default() as u64
    {
        source.line = Some(pos.line);
        source.column = Some(pos.column);
    }
    Ok(Request::Open(source))
}

pub(crate) fn receive_file(src: &Source) -> Result<FileSession> {
    ensure!(
        supported(&src.path) && src.path.is_absolute(),
        tr!(
            "CSV・TSV・TXT の原本を指定してください",
            "Select a CSV, TSV or TXT original file",
            "请选择 CSV、TSV 或 TXT 原文件",
            "CSV, TSV 또는 TXT 원본 파일을 지정하세요"
        )
    );
    folders::check_file(&src.path)?;
    crate::destination::check_destination(&src.path)?;
    let charset = [
        Charset::Utf8,
        Charset::Utf16Le,
        Charset::Utf16Be,
        Charset::Cp932,
        Charset::EucJp,
    ]
    .into_iter()
    .find(|c| c.name() == src.encoding)
    .context(tr!(
        "非対応の文字コードです",
        "Unsupported encoding",
        "不支持此编码",
        "지원하지 않는 인코딩입니다"
    ))?;
    let codec = Codec {
        charset,
        bom: src.bom,
    };
    let file = if src.path.metadata()?.len() > COPY_LIMIT as u64 {
        ensure!(
            charset == Charset::Utf8,
            tr!(
                "8 MiB を超える原本は UTF-8 のみ対応しています",
                "Original files over 8 MiB must be UTF-8",
                "超过 8 MiB 的原文件仅支持 UTF-8",
                "8 MiB를 초과하는 원본 파일은 UTF-8만 지원합니다"
            )
        );
        let (mut file, mut reader) = FileSession::start_stream(&src.path)?;
        while !file.document().complete() {
            file.append(reader.next_chunk()?)?;
        }
        file
    } else {
        let mut bytes = Vec::new();
        std::fs::File::open(&src.path)?
            .take(COPY_LIMIT as u64 + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() <= COPY_LIMIT,
            tr!(
                "読み込み中にファイルが変更されました",
                "The file changed while loading",
                "加载过程中文件已更改",
                "불러오는 중에 파일이 변경되었습니다"
            )
        );
        FileSession::open_snapshot(&src.path, bytes, codec)?
    };
    ensure!(
        file.codec() == codec && file.path() == Some(&src.path) && fingerprint(&file) == src.sha256,
        tr!(
            "原本が変更されています。seere で再読込してください",
            "The original file changed. Reload it in seere.",
            "原文件已更改。请在 seere 中重新加载。",
            "원본 파일이 변경되었습니다. seere에서 다시 불러오세요."
        )
    );
    Ok(file)
}
pub(crate) fn validate_copy(text: &str, delimiter: char) -> Result<()> {
    ensure!(
        !text.is_empty() && text.len() <= COPY_LIMIT,
        tr!(
            "空でない 8 MiB 以内の範囲を指定してください",
            "Select a nonempty range up to 8 MiB",
            "请选择不超过 8 MiB 的非空范围",
            "8 MiB 이하의 비어 있지 않은 범위를 선택하세요"
        )
    );
    let index = delimited::index(text, delimiter, false);
    ensure!(
        index.issue.is_none() && !index.is_empty(),
        tr!(
            "選択範囲の引用符と区切りを確認してください",
            "Check quotes and delimiters in the selection",
            "请检查选区内的引号和分隔符",
            "선택 영역의 따옴표와 구분 기호를 확인하세요"
        )
    );
    Ok(())
}
