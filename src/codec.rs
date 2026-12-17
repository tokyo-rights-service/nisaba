//! Strict whole-document conversions. The caller retains original bytes:
//! multiple byte sequences can represent the same decoded Japanese text.
use anyhow::{Result, bail, ensure};
use encoding_rs::{
    DecoderResult, EUC_JP, EncoderResult, Encoding, ISO_2022_JP, SHIFT_JIS, UTF_8, UTF_16BE,
    UTF_16LE,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Charset {
    Utf8,
    Utf16Le,
    Utf16Be,
    Cp932,
    EucJp,
    Iso2022Jp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Codec {
    pub charset: Charset,
    pub bom: bool,
}

impl Charset {
    fn encoding(self) -> &'static Encoding {
        match self {
            Self::Utf8 => UTF_8,
            Self::Utf16Le => UTF_16LE,
            Self::Utf16Be => UTF_16BE,
            Self::Cp932 => SHIFT_JIS,
            Self::EucJp => EUC_JP,
            Self::Iso2022Jp => ISO_2022_JP,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Cp932 => "CP932",
            _ => self.encoding().name(),
        }
    }
}

impl Codec {
    fn prefix(self) -> Result<&'static [u8]> {
        if !self.bom {
            return Ok(&[]);
        }
        match self.charset {
            Charset::Utf8 => Ok(b"\xef\xbb\xbf"),
            Charset::Utf16Le => Ok(b"\xff\xfe"),
            Charset::Utf16Be => Ok(b"\xfe\xff"),
            _ => bail!(trf!(
                "{} は BOM に対応していません",
                "{} does not support a BOM",
                "{} 不支持 BOM",
                "{} 인코딩은 BOM을 지원하지 않습니다",
                self.charset.name()
            )),
        }
    }

    /// Require the complete input, including its BOM if present. Never infer
    /// an arbitrary UTF-16 endianness solely from an even byte count.
    pub fn detect(bytes: &[u8]) -> Result<Self> {
        let charset = if let Some((enc, _)) = Encoding::for_bom(bytes) {
            let charset = if enc == UTF_8 {
                Charset::Utf8
            } else if enc == UTF_16LE {
                Charset::Utf16Le
            } else {
                Charset::Utf16Be
            };
            let codec = Self { charset, bom: true };
            codec.read(bytes, |_| Ok(()))?;
            return Ok(codec);
        } else if bytes.contains(&0) {
            let mut hints = [0usize; 2];
            for pair in bytes.as_chunks::<2>().0 {
                for i in 0..2 {
                    let c = pair[1 - i];
                    if pair[i] == 0
                        && (c.is_ascii_graphic() || matches!(c, b' ' | b'\n' | b'\r' | b'\t'))
                    {
                        hints[i] += 1;
                    }
                }
            }
            if hints[1] >= 2 && hints[1] > 4 * hints[0] {
                Charset::Utf16Le
            } else if hints[0] >= 2 && hints[0] > 4 * hints[1] {
                Charset::Utf16Be
            } else {
                bail!(tr!(
                    "NUL を含むため文字コードを指定してください",
                    "Choose an encoding for data containing NUL",
                    "数据包含 NUL，请指定编码",
                    "NUL이 포함되어 있습니다. 인코딩을 지정하세요"
                ))
            }
        } else if bytes.is_ascii() {
            if bytes.contains(&0x1b) {
                Charset::Iso2022Jp
            } else {
                return Ok(Self {
                    charset: Charset::Utf8,
                    bom: false,
                });
            }
        } else {
            let mut matches = Vec::new();
            for charset in [Charset::Utf8, Charset::Cp932, Charset::EucJp] {
                let codec = Self {
                    charset,
                    bom: false,
                };
                if codec.read(bytes, |_| Ok(())).is_ok() {
                    matches.push(charset);
                }
            }
            return match matches.as_slice() {
                [charset] => Ok(Self {
                    charset: *charset,
                    bom: false,
                }),
                [] => bail!(tr!(
                    "文字コードを判定できません。手動で指定してください",
                    "Could not detect the encoding. Choose one manually.",
                    "无法检测编码。请手动指定。",
                    "인코딩을 감지할 수 없습니다. 직접 지정하세요."
                )),
                _ => bail!(trf!(
                    "文字コードを指定してください ({})",
                    "Choose an encoding ({})",
                    "请选择编码（{}）",
                    "인코딩을 지정하세요 ({})",
                    matches
                        .iter()
                        .map(|c| c.name())
                        .collect::<Vec<_>>()
                        .join(" / ")
                )),
            };
        };
        let codec = Self {
            charset,
            bom: false,
        };
        codec.read(bytes, |_| Ok(()))?;
        Ok(codec)
    }

    /// Stream decoded chunks to the consumer. Probing and round-trip checks
    /// do not allocate an additional document-sized string.
    fn read(self, bytes: &[u8], mut consume: impl FnMut(&str) -> Result<()>) -> Result<()> {
        let prefix = self.prefix()?;
        ensure!(
            bytes.starts_with(prefix) && (self.bom || Encoding::for_bom(bytes).is_none()),
            trf!(
                "{} と BOM の指定が一致しません",
                "{} does not match the specified BOM",
                "{} 与指定的 BOM 不匹配",
                "{} 인코딩이 지정한 BOM과 일치하지 않습니다",
                self.charset.name()
            )
        );
        let mut offset = prefix.len();
        let mut decoder = self.charset.encoding().new_decoder_without_bom_handling();
        let mut buffer = [0u8; 16 * 1024];
        loop {
            let (result, read, written) =
                decoder.decode_to_utf8_without_replacement(&bytes[offset..], &mut buffer, true);
            offset += read;
            consume(std::str::from_utf8(&buffer[..written])?)?;
            match result {
                DecoderResult::InputEmpty => return Ok(()),
                DecoderResult::OutputFull => continue,
                DecoderResult::Malformed(len, extra) => bail!(trf!(
                    "{} で読めないデータがあります (バイト位置 {})",
                    "Invalid {} data at byte offset {}",
                    "{} 数据无效（字节偏移量 {}）",
                    "{} 인코딩으로 읽을 수 없습니다(바이트 위치 {})",
                    self.charset.name(),
                    offset - usize::from(len) - usize::from(extra)
                )),
            }
        }
    }

    pub fn decode(self, bytes: &[u8]) -> Result<String> {
        let mut out = String::with_capacity(bytes.len());
        self.read(bytes, |part| {
            out.push_str(part);
            Ok(())
        })?;
        Ok(out)
    }

    /// Reject both unencodable text and mappings which encode successfully
    /// but decode to different characters, e.g. CP932 yen/backslash aliases.
    pub fn encode(self, text: &str) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(text.len() + 3);
        out.extend_from_slice(self.prefix()?);
        match self.charset {
            Charset::Utf8 => out.extend_from_slice(text.as_bytes()),
            Charset::Utf16Le => out.extend(text.encode_utf16().flat_map(u16::to_le_bytes)),
            Charset::Utf16Be => out.extend(text.encode_utf16().flat_map(u16::to_be_bytes)),
            _ => {
                let mut encoder = self.charset.encoding().new_encoder();
                let mut offset = 0;
                loop {
                    out.reserve(16 * 1024);
                    let (result, n) = encoder.encode_from_utf8_to_vec_without_replacement(
                        &text[offset..],
                        &mut out,
                        true,
                    );
                    offset += n;
                    match result {
                        EncoderResult::InputEmpty => break,
                        EncoderResult::OutputFull => continue,
                        EncoderResult::Unmappable(ch) => bail!(trf!(
                            "{} で表現できない文字 {:?} (UTF-8 バイト位置 {})",
                            "{} cannot encode {:?} at UTF-8 byte offset {}",
                            "{} 无法表示字符 {:?}（UTF-8 字节偏移量 {}）",
                            "{} 인코딩으로 {:?} 문자를 표현할 수 없습니다(UTF-8 바이트 위치 {})",
                            self.charset.name(),
                            ch,
                            text[..offset].char_indices().next_back().map_or(0, |p| p.0)
                        )),
                    }
                }
            }
        }
        let mut matched = 0;
        self.read(&out, |chunk| {
            let rest = &text[matched..];
            if !rest.starts_with(chunk) {
                matched += rest
                    .chars()
                    .zip(chunk.chars())
                    .take_while(|(a, b)| a == b)
                    .map(|(c, _)| c.len_utf8())
                    .sum::<usize>();
                bail!(trf!(
                    "{} の変換で文字が変化します (UTF-8 バイト位置 {})",
                    "{} conversion changes text at UTF-8 byte offset {}",
                    "{} 转换会更改字符（UTF-8 字节偏移量 {}）",
                    "{} 변환 시 문자가 변경됩니다(UTF-8 바이트 위치 {})",
                    self.charset.name(),
                    matched
                ));
            }
            matched += chunk.len();
            Ok(())
        })?;
        ensure!(
            matched == text.len(),
            trf!(
                "{} の変換で文字が変化します (UTF-8 バイト位置 {})",
                "{} conversion changes text at UTF-8 byte offset {}",
                "{} 转换会更改字符（UTF-8 字节偏移量 {}）",
                "{} 변환 시 문자가 변경됩니다(UTF-8 바이트 위치 {})",
                self.charset.name(),
                matched
            )
        );
        Ok(out)
    }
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
    fn mixed_line_endings_round_trip_in_every_charset() -> Result<()> {
        for charset in [
            Charset::Utf8,
            Charset::Utf16Le,
            Charset::Utf16Be,
            Charset::Cp932,
            Charset::EucJp,
            Charset::Iso2022Jp,
        ] {
            let text = "見出し\r\n本文\n次\r終";
            let codec = plain(charset);
            let bytes = codec.encode(text)?;
            assert_eq!(codec.decode(&bytes)?, text);
            assert_eq!(codec.encode(&codec.decode(&bytes)?)?, bytes);
        }
        Ok(())
    }

    #[test]
    fn unicode_bom_and_surrogate_pairs() -> Result<()> {
        for charset in [Charset::Utf8, Charset::Utf16Le, Charset::Utf16Be] {
            let text = "ABC 𠮷😀\r\n";
            for bom in [false, true] {
                let codec = Codec { charset, bom };
                let bytes = codec.encode(text)?;
                assert_eq!(Codec::detect(&bytes)?, codec);
                assert_eq!(codec.decode(&bytes)?, text);
                assert!(Codec { charset, bom: !bom }.decode(&bytes).is_err());
            }
        }
        assert!(Codec::detect(b"\xff\xfe\x00\xd8").is_err());
        assert!(Codec::detect(b"\xfe\xff\x00").is_err());
        assert!(Codec::detect(b"\xef\xbb\xbf\xff").is_err());
        assert!(plain(Charset::Utf8).encode("\u{feff}text").is_err());
        assert!(
            Codec {
                charset: Charset::Cp932,
                bom: true
            }
            .encode("a")
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn refuse_ambiguous_bytes_until_user_specifies_encoding() -> Result<()> {
        let bytes = "日本".as_bytes();
        let utf8 = plain(Charset::Utf8).decode(bytes)?;
        let cp932 = plain(Charset::Cp932).decode(bytes)?;
        assert_ne!(utf8, cp932);
        assert!(Codec::detect(bytes).is_err());
        assert_eq!(Codec::detect(b"00123\t")?, plain(Charset::Utf8));
        assert_eq!(Codec::detect(b"\x82\xa0")?, plain(Charset::Cp932));
        assert_eq!(
            Codec::detect(b"\x1b$B$\x22\x1b(B")?,
            plain(Charset::Iso2022Jp)
        );
        assert!(Codec::detect(b"\x1b$").is_err());
        Ok(())
    }

    #[test]
    fn reject_lossy_mappings_and_disclose_noncanonical_source() -> Result<()> {
        let codec = plain(Charset::Cp932);
        assert!(codec.encode("日本語😀").is_err());
        assert!(codec.encode("¥").is_err());
        assert!(codec.decode(b"\x82").is_err());
        let source = b"\xed\x40";
        let decoded = codec.decode(source)?;
        assert_ne!(codec.encode(&decoded)?, source);
        Ok(())
    }

    #[test]
    fn state_and_unicode_boundaries_survive_multiple_output_chunks() -> Result<()> {
        let text = format!("{}見出し\r\n{}\n終", "a".repeat(16383), "あ".repeat(18000));
        for charset in [
            Charset::Utf8,
            Charset::Utf16Le,
            Charset::Utf16Be,
            Charset::Cp932,
            Charset::EucJp,
            Charset::Iso2022Jp,
        ] {
            let codec = plain(charset);
            assert_eq!(codec.decode(&codec.encode(&text)?)?, text);
        }
        Ok(())
    }
}
