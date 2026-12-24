//! Encoding detection, declared-vs-actual checking and conversion to UTF-8.
//!
//! The L1 layer accepts the three encodings that occur in Italian invoices and
//! in the official schema (`P3 §8` plumbing items 1–2, `P1 §9.3`):
//!
//! * UTF-8, with or without a leading `EF BB BF` byte-order mark;
//! * UTF-16LE/BE, identified by the BOM (or the XML declaration byte pattern
//!   of XML 1.0 Appendix F when the BOM is absent);
//! * windows-1252, only when the XML declaration says so. It is transcoded to
//!   UTF-8 so the rest of the pipeline validates UTF-8 bytes.
//!
//! UTF-8 input without a BOM is returned as a borrowed slice, so the hot path
//! stays zero-copy. Every conversion allocates only when the input genuinely
//! needs transcoding. The XML declaration is compared with the actual bytes:
//! a contradiction is an [`EncodingError::DeclarationMismatch`], never a silent
//! guess, and an unknown declared encoding is reported rather than assumed.
//!
//! This module is the L1 foundation that E7.5 (`file/encoding`) reuses for
//! file-layer diagnostics. It never performs lossy replacement: a byte that
//! cannot be decoded produces an error with its original byte offset.

use core::fmt;
use std::borrow::Cow;

/// A character encoding accepted by the L1 layer.
///
/// The names match the XML encoding declarations (case-insensitive).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Encoding {
    /// UTF-8 (`UTF-8`).
    Utf8,
    /// UTF-16 little-endian (`UTF-16LE` or generic `UTF-16`).
    Utf16Le,
    /// UTF-16 big-endian (`UTF-16BE` or generic `UTF-16`).
    Utf16Be,
    /// Windows-1252 (`windows-1252`), a Latin-1 superset.
    Windows1252,
}

impl Encoding {
    /// Returns the canonical label used in diagnostics.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf16Le => "UTF-16LE",
            Self::Utf16Be => "UTF-16BE",
            Self::Windows1252 => "windows-1252",
        }
    }
}

/// Bytes normalised to UTF-8 plus the encoding evidence that produced them.
///
/// `bytes` is borrowed for UTF-8 input (with or without a BOM) and owned after
/// a UTF-16 or windows-1252 conversion. Callers can hand [`as_bytes`](Self::as_bytes)
/// to the reader, scanner and model parser.
#[derive(Debug)]
pub struct Decoded<'a> {
    encoding: Encoding,
    bom: bool,
    bytes: Cow<'a, [u8]>,
}

impl<'a> Decoded<'a> {
    /// Returns the UTF-8 bytes with any byte-order mark removed.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        self.bytes.as_ref()
    }

    /// Consumes the value and returns the owned or borrowed UTF-8 buffer.
    ///
    /// A borrowed buffer still points inside the caller's input slice; an
    /// owned buffer carries the transcoded UTF-16 or windows-1252 content.
    #[must_use]
    pub fn into_bytes(self) -> Cow<'a, [u8]> {
        self.bytes
    }

    /// Returns the encoding the bytes were in before conversion.
    #[must_use]
    pub const fn encoding(&self) -> Encoding {
        self.encoding
    }

    /// Returns `true` when a byte-order mark was present and removed.
    #[must_use]
    pub const fn has_bom(&self) -> bool {
        self.bom
    }

    /// Returns `true` when the returned buffer borrows from the input.
    ///
    /// False means a conversion allocated and produced UTF-8 bytes.
    #[must_use]
    pub const fn is_borrowed(&self) -> bool {
        matches!(self.bytes, Cow::Borrowed(_))
    }
}

/// A failure while detecting or decoding the character encoding.
///
/// Every variant carries the original input byte offset where the problem was
/// observed (clamped conversions use `u64::MAX` only on impossible platforms),
/// so [`Position::at`](super::Position::at) can turn it into line and column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EncodingError {
    /// The input is not valid UTF-8 at the given byte.
    InvalidUtf8 {
        /// Original input byte offset of the first invalid sequence.
        offset: u64,
    },
    /// The XML declaration names an encoding this layer does not support.
    UnsupportedEncoding {
        /// Original input byte offset of the encoding attribute value.
        offset: u64,
        /// The declared name, copied only on the error path.
        name: String,
    },
    /// The XML declaration names UTF-16 but there is neither a BOM nor a
    /// UTF-16 XML declaration byte pattern.
    MissingBom {
        /// Name from the declaration.
        declared: &'static str,
    },
    /// The XML declaration contradicts the BOM or the UTF-16 byte pattern.
    DeclarationMismatch {
        /// Name from the declaration.
        declared: &'static str,
        /// Encoding established from the bytes.
        actual: Encoding,
    },
    /// The input is not well-formed UTF-16 (odd length, lone surrogate).
    InvalidUtf16 {
        /// Original input byte offset of the offending code unit.
        offset: u64,
        /// Short machine-readable reason.
        reason: &'static str,
    },
    /// A byte has no windows-1252 mapping.
    InvalidWindows1252 {
        /// Original input byte offset.
        offset: u64,
        /// The unmappable byte.
        byte: u8,
    },
}

impl EncodingError {
    /// Returns the original input byte offset of the error.
    #[must_use]
    pub const fn offset(&self) -> u64 {
        match self {
            Self::InvalidUtf8 { offset }
            | Self::UnsupportedEncoding { offset, .. }
            | Self::InvalidUtf16 { offset, .. }
            | Self::InvalidWindows1252 { offset, .. } => *offset,
            Self::MissingBom { .. } | Self::DeclarationMismatch { .. } => 0,
        }
    }
}

impl fmt::Display for EncodingError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUtf8 { offset } => {
                write!(formatter, "input is not valid UTF-8 at byte {offset}")
            }
            Self::UnsupportedEncoding { offset, name } => {
                write!(
                    formatter,
                    "unsupported declared encoding `{name}` at byte {offset}"
                )
            }
            Self::MissingBom { declared } => write!(
                formatter,
                "declared encoding `{declared}` requires a UTF-16 BOM"
            ),
            Self::DeclarationMismatch { declared, actual } => write!(
                formatter,
                "declared encoding `{declared}` contradicts the actual bytes ({})",
                actual.label()
            ),
            Self::InvalidUtf16 { offset, reason } => {
                write!(formatter, "invalid UTF-16 at byte {offset}: {reason}")
            }
            Self::InvalidWindows1252 { offset, byte } => write!(
                formatter,
                "byte 0x{byte:02X} at byte {offset} has no windows-1252 mapping"
            ),
        }
    }
}

impl std::error::Error for EncodingError {}

/// What the XML declaration's `encoding` attribute asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Declared {
    Utf8,
    Utf16,
    Utf16Le,
    Utf16Be,
    Windows1252,
}

impl Declared {
    const fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf16 => "UTF-16",
            Self::Utf16Le => "UTF-16LE",
            Self::Utf16Be => "UTF-16BE",
            Self::Windows1252 => "windows-1252",
        }
    }
}

/// Detects the encoding, verifies the XML declaration and returns UTF-8 bytes.
///
/// The returned slice borrows the input for UTF-8 (a leading UTF-8 BOM is
/// skipped without copying). UTF-16 and windows-1252 are transcoded to an owned
/// UTF-8 buffer; no byte is ever replaced out of existence silently.
///
/// # Errors
///
/// Returns [`EncodingError`] when the declaration names an unsupported
/// encoding, contradicts the byte-order mark or byte pattern, or when the
/// bytes are not valid in the selected encoding.
pub fn decode(input: &[u8]) -> Result<Decoded<'_>, EncodingError> {
    let detected_bom = detect_bom(input);
    if let Some((encoding, bom_len)) = detected_bom {
        if matches!(encoding, Encoding::Utf16Le | Encoding::Utf16Be) {
            let body = input.get(bom_len..).unwrap_or_default();
            let decoded = decode_utf16(body, bom_len, encoding)?;
            return finish_utf16(decoded, encoding, true);
        }
    }

    if detected_bom.is_none() {
        if let Some(encoding) = infer_utf16(input) {
            let decoded = decode_utf16(input, 0, encoding)?;
            return finish_utf16(decoded, encoding, false);
        }
    }

    let (skip, bom) = match detected_bom {
        Some((Encoding::Utf8, length)) => (length, true),
        _ => (0, false),
    };
    let body = input.get(skip..).unwrap_or_default();
    let declared = parse_declared_encoding(body, skip)?;

    if let Some(declared) = declared {
        if bom && declared != Declared::Utf8 {
            return Err(EncodingError::DeclarationMismatch {
                declared: declared.label(),
                actual: Encoding::Utf8,
            });
        }
        if !bom {
            match declared {
                Declared::Windows1252 => {
                    let bytes = decode_windows1252(body, skip)?;
                    return Ok(Decoded {
                        encoding: Encoding::Windows1252,
                        bom: false,
                        bytes: Cow::Owned(bytes),
                    });
                }
                Declared::Utf16 | Declared::Utf16Le | Declared::Utf16Be => {
                    return Err(EncodingError::MissingBom {
                        declared: declared.label(),
                    });
                }
                Declared::Utf8 => {}
            }
        }
    }

    validate_utf8(body, skip)?;
    Ok(Decoded {
        encoding: Encoding::Utf8,
        bom,
        bytes: Cow::Borrowed(body),
    })
}

/// Returns the UTF-8 bytes of a declaration-matched UTF-16 document.
fn finish_utf16<'a>(
    bytes: Vec<u8>,
    actual: Encoding,
    bom: bool,
) -> Result<Decoded<'a>, EncodingError> {
    let declared = parse_declared_encoding(&bytes, 0)?;
    if let Some(declared) = declared {
        let compatible = matches!(
            (declared, actual),
            (Declared::Utf16, Encoding::Utf16Le | Encoding::Utf16Be)
                | (Declared::Utf16Le, Encoding::Utf16Le)
                | (Declared::Utf16Be, Encoding::Utf16Be)
        );
        if !compatible {
            return Err(EncodingError::DeclarationMismatch {
                declared: declared.label(),
                actual,
            });
        }
    }
    Ok(Decoded {
        encoding: actual,
        bom,
        bytes: Cow::Owned(bytes),
    })
}

fn detect_bom(input: &[u8]) -> Option<(Encoding, usize)> {
    if input.starts_with(&[0xEF, 0xBB, 0xBF]) {
        Some((Encoding::Utf8, 3))
    } else if input.starts_with(&[0xFF, 0xFE]) {
        Some((Encoding::Utf16Le, 2))
    } else if input.starts_with(&[0xFE, 0xFF]) {
        Some((Encoding::Utf16Be, 2))
    } else {
        None
    }
}

/// XML 1.0 Appendix F: a BOM-less UTF-16 document starts with an XML
/// declaration encoded in that endianness (`< ? x m` with interleaved NULs).
fn infer_utf16(input: &[u8]) -> Option<Encoding> {
    if input.starts_with(&[0x3C, 0x00, 0x3F, 0x00]) {
        Some(Encoding::Utf16Le)
    } else if input.starts_with(&[0x00, 0x3C, 0x00, 0x3F]) {
        Some(Encoding::Utf16Be)
    } else {
        None
    }
}

fn validate_utf8(body: &[u8], base_offset: usize) -> Result<(), EncodingError> {
    // Most invoices are pure ASCII; skipping the UTF-8 decoder on that fast
    // path keeps the L1 pass close to the raw XML scan throughput.
    if body.is_ascii() {
        return Ok(());
    }
    match core::str::from_utf8(body) {
        Ok(_) => Ok(()),
        Err(error) => Err(EncodingError::InvalidUtf8 {
            offset: to_u64(base_offset.saturating_add(error.valid_up_to())),
        }),
    }
}

fn decode_utf16(
    input: &[u8],
    base_offset: usize,
    encoding: Encoding,
) -> Result<Vec<u8>, EncodingError> {
    let little = encoding == Encoding::Utf16Le;
    if input.len() % 2 != 0 {
        return Err(EncodingError::InvalidUtf16 {
            offset: to_u64(base_offset.saturating_add(input.len().saturating_sub(1))),
            reason: "odd number of bytes",
        });
    }

    let mut output = Vec::with_capacity(input.len());
    let mut index = 0usize;
    while index < input.len() {
        let unit = read_unit(input, index, little);
        let (code, units_used) = if (0xD800..=0xDBFF).contains(&unit) {
            let Some(_) = input.get(index.saturating_add(2)) else {
                return Err(EncodingError::InvalidUtf16 {
                    offset: to_u64(base_offset.saturating_add(index)),
                    reason: "lone high surrogate",
                });
            };
            let low = read_unit(input, index.saturating_add(2), little);
            if !(0xDC00..=0xDFFF).contains(&low) {
                return Err(EncodingError::InvalidUtf16 {
                    offset: to_u64(base_offset.saturating_add(index)),
                    reason: "high surrogate without low surrogate",
                });
            }
            let high_bits = u32::from(unit.saturating_sub(0xD800)) << 10;
            let low_bits = u32::from(low.saturating_sub(0xDC00));
            (0x1_0000u32 | high_bits | low_bits, 2usize)
        } else if (0xDC00..=0xDFFF).contains(&unit) {
            return Err(EncodingError::InvalidUtf16 {
                offset: to_u64(base_offset.saturating_add(index)),
                reason: "lone low surrogate",
            });
        } else {
            (u32::from(unit), 1usize)
        };
        push_utf8(&mut output, code);
        index = index.saturating_add(units_used.saturating_mul(2));
    }
    Ok(output)
}

fn read_unit(input: &[u8], index: usize, little: bool) -> u16 {
    let first = input.get(index).copied().unwrap_or(0);
    let second = input.get(index.saturating_add(1)).copied().unwrap_or(0);
    if little {
        u16::from_le_bytes([first, second])
    } else {
        u16::from_be_bytes([first, second])
    }
}

/// Encodes one validated Unicode scalar value as UTF-8 bytes.
///
/// `decode_utf16` has already rejected surrogates and combined surrogate pairs,
/// so `code` is always in `0..=0x10FFFF` and is not a surrogate; every branch
/// below is reachable and none can fail.
fn push_utf8(output: &mut Vec<u8>, code: u32) {
    if code <= 0x7F {
        output.push(u8::try_from(code).unwrap_or(0));
    } else if code <= 0x7FF {
        let first = 0xC0 | u8::try_from(code >> 6).unwrap_or(0);
        let second = 0x80 | u8::try_from(code & 0x3F).unwrap_or(0);
        output.extend_from_slice(&[first, second]);
    } else if code <= 0xFFFF {
        let first = 0xE0 | u8::try_from(code >> 12).unwrap_or(0);
        let second = 0x80 | u8::try_from((code >> 6) & 0x3F).unwrap_or(0);
        let third = 0x80 | u8::try_from(code & 0x3F).unwrap_or(0);
        output.extend_from_slice(&[first, second, third]);
    } else {
        let first = 0xF0 | u8::try_from(code >> 18).unwrap_or(0);
        let second = 0x80 | u8::try_from((code >> 12) & 0x3F).unwrap_or(0);
        let third = 0x80 | u8::try_from((code >> 6) & 0x3F).unwrap_or(0);
        let fourth = 0x80 | u8::try_from(code & 0x3F).unwrap_or(0);
        output.extend_from_slice(&[first, second, third, fourth]);
    }
}

fn decode_windows1252(input: &[u8], base_offset: usize) -> Result<Vec<u8>, EncodingError> {
    let mut output = String::with_capacity(input.len());
    for (index, &byte) in input.iter().enumerate() {
        let character = if (0x80..=0x9F).contains(&byte) {
            let slot = usize::from(byte.saturating_sub(0x80));
            let mapped = WINDOWS_1252_EXTRA.get(slot).copied().unwrap_or('\0');
            if mapped == '\0' {
                return Err(EncodingError::InvalidWindows1252 {
                    offset: to_u64(base_offset.saturating_add(index)),
                    byte,
                });
            }
            mapped
        } else {
            char::from(byte)
        };
        output.push(character);
    }
    Ok(output.into_bytes())
}

/// Unicode code points for windows-1252 bytes `0x80..=0x9F`; `0` marks the
/// five unmapped slots (`0x81`, `0x8D`, `0x8F`, `0x90`, `0x9D`).
const WINDOWS_1252_EXTRA: [char; 32] = [
    '\u{20AC}', '\0', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\0', '\u{017D}', '\0', '\0',
    '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}', '\u{02DC}',
    '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\0', '\u{017E}', '\u{0178}',
];

/// Extracts the `encoding` attribute of a leading XML declaration, if any.
///
/// Only a declaration at the very start of the document is recognised;
/// `<?xml-stylesheet?>` and other processing instructions are ignored
/// (`P3 §8` plumbing item 3). A syntactically malformed declaration returns
/// `Ok(None)` and is left for the XML parser to reject with its precise
/// position.
fn parse_declared_encoding(
    bytes: &[u8],
    base_offset: usize,
) -> Result<Option<Declared>, EncodingError> {
    if !bytes.starts_with(b"<?xml") {
        return Ok(None);
    }
    match bytes.get(5).copied() {
        Some(byte) if is_xml_whitespace(byte) => {}
        _ => return Ok(None),
    }
    let Some(end) = find_declaration_end(bytes) else {
        return Ok(None);
    };
    let content = bytes.get(5..end).unwrap_or_default();
    let mut cursor = 0usize;
    while cursor < content.len() {
        cursor = skip_whitespace(content, cursor);
        let name_start = cursor;
        while let Some(&byte) = content.get(cursor) {
            if is_xml_whitespace(byte) || byte == b'=' {
                break;
            }
            cursor = cursor.saturating_add(1);
        }
        let name = content.get(name_start..cursor).unwrap_or_default();
        if name.is_empty() {
            return Ok(None);
        }
        cursor = skip_whitespace(content, cursor);
        if content.get(cursor) != Some(&b'=') {
            return Ok(None);
        }
        cursor = cursor.saturating_add(1);
        cursor = skip_whitespace(content, cursor);
        let Some(&quote) = content.get(cursor) else {
            return Ok(None);
        };
        if quote != b'"' && quote != b'\'' {
            return Ok(None);
        }
        cursor = cursor.saturating_add(1);
        let value_start = cursor;
        while let Some(&byte) = content.get(cursor) {
            if byte == quote {
                break;
            }
            cursor = cursor.saturating_add(1);
        }
        if content.get(cursor) != Some(&quote) {
            return Ok(None);
        }
        let value = content.get(value_start..cursor).unwrap_or_default();
        if name == b"encoding" {
            let offset = base_offset.saturating_add(5).saturating_add(value_start);
            return match_declared(value, offset);
        }
        cursor = cursor.saturating_add(1);
    }
    Ok(None)
}

fn find_declaration_end(bytes: &[u8]) -> Option<usize> {
    let mut cursor = 5usize;
    while cursor < bytes.len() {
        if bytes.get(cursor) == Some(&b'?') && bytes.get(cursor.saturating_add(1)) == Some(&b'>') {
            return Some(cursor);
        }
        cursor = cursor.saturating_add(1);
    }
    None
}

fn skip_whitespace(bytes: &[u8], mut cursor: usize) -> usize {
    while let Some(&byte) = bytes.get(cursor) {
        if !is_xml_whitespace(byte) {
            break;
        }
        cursor = cursor.saturating_add(1);
    }
    cursor
}

const fn is_xml_whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
}

fn match_declared(value: &[u8], offset: usize) -> Result<Option<Declared>, EncodingError> {
    if value.eq_ignore_ascii_case(b"utf-8") {
        Ok(Some(Declared::Utf8))
    } else if value.eq_ignore_ascii_case(b"utf-16") {
        Ok(Some(Declared::Utf16))
    } else if value.eq_ignore_ascii_case(b"utf-16le") {
        Ok(Some(Declared::Utf16Le))
    } else if value.eq_ignore_ascii_case(b"utf-16be") {
        Ok(Some(Declared::Utf16Be))
    } else if value.eq_ignore_ascii_case(b"windows-1252") {
        Ok(Some(Declared::Windows1252))
    } else {
        Err(EncodingError::UnsupportedEncoding {
            offset: to_u64(offset),
            name: String::from_utf8_lossy(value).into_owned(),
        })
    }
}

fn to_u64(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects,
        clippy::assert_is_empty
    )]

    use super::{
        Decoded, Encoding, EncodingError, decode, parse_declared_encoding, push_utf8, to_u64,
    };

    #[test]
    fn encoding_labels_cover_every_variant() {
        assert_eq!(Encoding::Utf8.label(), "UTF-8");
        assert_eq!(Encoding::Utf16Le.label(), "UTF-16LE");
        assert_eq!(Encoding::Utf16Be.label(), "UTF-16BE");
        assert_eq!(Encoding::Windows1252.label(), "windows-1252");
    }

    #[test]
    fn decoded_accessors_report_encoding_and_ownership() {
        let decoded = decode(b"<r/>").unwrap();
        assert_eq!(decoded.encoding(), Encoding::Utf8);
        assert!(!decoded.has_bom());
        assert!(decoded.is_borrowed());
        assert_eq!(decoded.as_bytes(), b"<r/>");
        let bytes = decoded.into_bytes();
        assert_eq!(bytes.as_ref(), b"<r/>");

        let decoded: Decoded<'_> = decode(&[0xEF, 0xBB, 0xBF, b'<', b'r', b'/', b'>']).unwrap();
        assert!(decoded.has_bom());
        assert!(decoded.is_borrowed());
        assert_eq!(decoded.as_bytes(), b"<r/>");
    }

    #[test]
    fn error_offsets_and_display_cover_every_variant() {
        let errors = [
            (
                EncodingError::InvalidUtf8 { offset: 3 },
                "input is not valid UTF-8 at byte 3",
                3,
            ),
            (
                EncodingError::UnsupportedEncoding {
                    offset: 9,
                    name: "klingon".to_owned(),
                },
                "unsupported declared encoding `klingon` at byte 9",
                9,
            ),
            (
                EncodingError::MissingBom { declared: "UTF-16" },
                "declared encoding `UTF-16` requires a UTF-16 BOM",
                0,
            ),
            (
                EncodingError::DeclarationMismatch {
                    declared: "UTF-8",
                    actual: Encoding::Utf16Le,
                },
                "declared encoding `UTF-8` contradicts the actual bytes (UTF-16LE)",
                0,
            ),
            (
                EncodingError::InvalidUtf16 {
                    offset: 4,
                    reason: "odd number of bytes",
                },
                "invalid UTF-16 at byte 4: odd number of bytes",
                4,
            ),
            (
                EncodingError::InvalidWindows1252 {
                    offset: 7,
                    byte: 0x81,
                },
                "byte 0x81 at byte 7 has no windows-1252 mapping",
                7,
            ),
        ];
        for (error, message, offset) in errors {
            assert_eq!(error.to_string(), message);
            assert_eq!(error.offset(), offset);
            assert!(std::error::Error::source(&error).is_none());
        }
    }

    #[test]
    fn declaration_parser_handles_malformed_and_missing_attributes() {
        assert_eq!(parse_declared_encoding(b"<r/>", 0).unwrap(), None);
        assert_eq!(
            parse_declared_encoding(b"<?xml-stylesheet?>", 0).unwrap(),
            None
        );
        assert_eq!(parse_declared_encoding(b"<?xml?>", 0).unwrap(), None);
        assert_eq!(
            parse_declared_encoding(b"<?xml version=\"1.0\"", 0).unwrap(),
            None
        );
        assert_eq!(
            parse_declared_encoding(b"<?xml version=\"1.0\"?>", 0).unwrap(),
            None
        );
        assert_eq!(
            parse_declared_encoding(b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>", 0).unwrap(),
            Some(super::Declared::Utf8)
        );
        // Single quotes and odd whitespace around `=`.
        assert_eq!(
            parse_declared_encoding(b"<?xml version = '1.0' encoding\t=\n'utf-8' ?>", 0).unwrap(),
            Some(super::Declared::Utf8)
        );
        // Malformed pieces are left for the XML parser.
        assert_eq!(
            parse_declared_encoding(b"<?xml =\"1.0\"?>", 0).unwrap(),
            None
        );
        assert_eq!(
            parse_declared_encoding(b"<?xml version \"1.0\"?>", 0).unwrap(),
            None
        );
        assert_eq!(
            parse_declared_encoding(b"<?xml version=?>", 0).unwrap(),
            None
        );
        assert_eq!(
            parse_declared_encoding(b"<?xml version=\"1.0\" encoding=UTF-8?>", 0).unwrap(),
            None
        );
        assert_eq!(
            parse_declared_encoding(b"<?xml version=\"1.0\" encoding=\"UTF-8?>", 0).unwrap(),
            None
        );
    }

    #[test]
    fn declared_names_are_case_insensitive_and_unknown_names_are_errors() {
        let cases: &[(&[u8], super::Declared)] = &[
            (b"UTF-8", super::Declared::Utf8),
            (b"utf-16", super::Declared::Utf16),
            (b"Utf-16Le", super::Declared::Utf16Le),
            (b"UTF-16BE", super::Declared::Utf16Be),
            (b"Windows-1252", super::Declared::Windows1252),
        ];
        for (name, expected) in cases {
            assert_eq!(
                parse_declared_encoding(
                    format!(
                        "<?xml version=\"1.0\" encoding=\"{}\"?>",
                        String::from_utf8_lossy(name)
                    )
                    .as_bytes(),
                    0
                )
                .unwrap(),
                Some(*expected)
            );
        }
        let error =
            parse_declared_encoding(b"<?xml version=\"1.0\" encoding=\"bogus\"?>", 10).unwrap_err();
        assert_eq!(
            error,
            EncodingError::UnsupportedEncoding {
                offset: 40,
                name: "bogus".to_owned(),
            }
        );
    }

    #[test]
    fn utf8_encoder_handles_every_scalar_width() {
        let mut output = Vec::new();
        for (code, expected) in [
            (0x41u32, "A".as_bytes()),
            (0xE9, "é".as_bytes()),
            (0x20AC, "€".as_bytes()),
            (0x1F600, "😀".as_bytes()),
        ] {
            output.clear();
            push_utf8(&mut output, code);
            assert_eq!(output, expected);
        }
    }

    #[test]
    fn to_u64_clamps_only_impossible_values() {
        assert_eq!(to_u64(42), 42);
        assert_eq!(
            to_u64(usize::MAX),
            u64::try_from(usize::MAX).unwrap_or(u64::MAX)
        );
    }

    #[test]
    fn declared_encoding_with_quote_inside_other_attribute_is_skipped() {
        assert_eq!(
            parse_declared_encoding(
                b"<?xml version=\"1.0\" encoding='windows-1252' standalone='yes'?>",
                0
            )
            .unwrap(),
            Some(super::Declared::Windows1252)
        );
    }
}
