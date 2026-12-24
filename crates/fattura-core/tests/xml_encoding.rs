//! L1 encoding coverage: BOMs, UTF-16, windows-1252 and declaration mismatches
//! (E2.5, `P3 §8` plumbing items 1–2, `P1 §9.3`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::assert_is_empty
)]

use fattura_core::diag::{Level, SdiCode, Severity};
use fattura_core::model::{ModelError, ParsedDocument, parse, parse_any, parse_semplificata};
use fattura_core::xml::{
    Encoding, EncodingError, Event, Limits, RULE_ENCODING, Reader, RootKind, decode, scan,
};

const UTF8: &[u8] = include_bytes!("data/xml/encoding/utf8.xml");
const UTF8_BOM: &[u8] = include_bytes!("data/xml/encoding/utf8_bom.xml");
const UTF16LE: &[u8] = include_bytes!("data/xml/encoding/utf16le.xml");
const UTF16BE: &[u8] = include_bytes!("data/xml/encoding/utf16be.xml");
const UTF16LE_NO_BOM: &[u8] = include_bytes!("data/xml/encoding/utf16le_no_bom.xml");
const UTF16BE_NO_BOM: &[u8] = include_bytes!("data/xml/encoding/utf16be_no_bom.xml");
const WINDOWS_1252: &[u8] = include_bytes!("data/xml/encoding/windows1252.xml");
const MISMATCH_UTF8_BYTES: &[u8] = include_bytes!("data/xml/encoding/mismatch_utf8_bytes.xml");
const MISMATCH_UTF16_BOM: &[u8] = include_bytes!("data/xml/encoding/mismatch_utf16_bom_decl.xml");
const MISMATCH_UTF8_BOM: &[u8] = include_bytes!("data/xml/encoding/mismatch_utf8_bom_decl16.xml");

fn assert_parsed_accented(document: &fattura_core::model::Document<'_>) {
    assert_eq!(document.versione.as_deref(), Some("FPR12"));
    assert_eq!(
        document
            .header
            .as_ref()
            .unwrap()
            .cedente_prestatore
            .as_ref()
            .unwrap()
            .dati_anagrafici
            .as_ref()
            .unwrap()
            .anagrafica
            .as_ref()
            .unwrap()
            .denominazione
            .as_deref(),
        Some("Società è bella")
    );
    let body = &document.bodies[0];
    let general = body
        .dati_generali
        .as_ref()
        .unwrap()
        .dati_generali_documento
        .as_ref()
        .unwrap();
    assert_eq!(general.causale[0], "Causale à");
    let line = &body.dati_beni_servizi.as_ref().unwrap().dettaglio_linee[0];
    assert_eq!(line.descrizione.as_deref(), Some("Servizio è"));
}

#[test]
fn utf8_with_and_without_bom_stays_borrowed_and_parses() {
    let plain = decode(UTF8).unwrap();
    assert_eq!(plain.encoding(), Encoding::Utf8);
    assert!(!plain.has_bom());
    assert!(plain.is_borrowed());
    assert!(plain.as_bytes().starts_with(b"<?xml"));

    let bommed = decode(UTF8_BOM).unwrap();
    assert_eq!(bommed.encoding(), Encoding::Utf8);
    assert!(bommed.has_bom());
    assert!(bommed.is_borrowed());
    assert_eq!(bommed.as_bytes(), UTF8);

    for bytes in [UTF8, UTF8_BOM] {
        let result = scan(bytes, Limits::default());
        assert!(result.completed, "{:?}", result.findings);
        assert!(result.is_well_formed());
        let root = result.root.expect("root");
        assert_eq!(root.kind(), Some(RootKind::Invoice));
        assert_eq!(root.prefix(), Some(b"p".as_slice()));
        assert_eq!(root.local_name(), b"FatturaElettronica");
        let document = parse(bytes).unwrap();
        assert_parsed_accented(&document);
    }

    // The bare reader skips a leading UTF-8 BOM as well.
    let mut reader = Reader::new(UTF8_BOM, Limits::default());
    loop {
        match reader.read_event().unwrap() {
            Event::Start(element) => {
                assert_eq!(element.name().local(), b"FatturaElettronica");
                break;
            }
            Event::Eof => panic!("expected a root element"),
            Event::Text(_) | Event::End(_) | Event::Empty(_) | Event::EntityRef(_) => {}
        }
    }
}

#[test]
fn utf16_with_and_without_bom_is_transcoded_and_parsed() {
    let cases: &[(&[u8], Encoding, bool)] = &[
        (UTF16LE, Encoding::Utf16Le, true),
        (UTF16BE, Encoding::Utf16Be, true),
        (UTF16LE_NO_BOM, Encoding::Utf16Le, false),
        (UTF16BE_NO_BOM, Encoding::Utf16Be, false),
    ];
    for (bytes, expected_encoding, expected_bom) in cases {
        let decoded = decode(bytes).unwrap();
        assert_eq!(decoded.encoding(), *expected_encoding);
        assert_eq!(decoded.has_bom(), *expected_bom);
        assert!(!decoded.is_borrowed());
        assert!(decoded.as_bytes().starts_with(b"<?xml"));

        let result = scan(bytes, Limits::default());
        assert!(result.completed, "{:?}", result.findings);
        assert!(result.is_well_formed());
        let root = result.root.expect("root");
        assert_eq!(root.kind(), Some(RootKind::Invoice));
        assert_eq!(root.version(), Some("FPR12"));
        assert_eq!(
            root.namespace(),
            Some("http://ivaservizi.agenziaentrate.gov.it/docs/xsd/fatture/v1.2")
        );

        assert_parsed_accented(&parse(bytes).unwrap());
        assert_parsed_accented(&parse_semplificata_error_then_parse_any(bytes));
    }
}

fn parse_semplificata_error_then_parse_any(bytes: &[u8]) -> fattura_core::model::Document<'_> {
    // `parse_semplificata` must decode too, and then reject the ordinary root
    // with a typed cross-format error (never a malformed-XML error).
    assert!(matches!(
        parse_semplificata(bytes).unwrap_err(),
        ModelError::FormatMismatch {
            expected: RootKind::Simplified,
            found: RootKind::Invoice
        }
    ));
    match parse_any(bytes).unwrap() {
        ParsedDocument::Ordinaria(document) => document,
        ParsedDocument::Semplificata(_) => panic!("expected an ordinary invoice"),
    }
}

#[test]
fn windows1252_declared_is_transcoded_and_parsed() {
    let decoded = decode(WINDOWS_1252).unwrap();
    assert_eq!(decoded.encoding(), Encoding::Windows1252);
    assert!(!decoded.has_bom());
    assert!(!decoded.is_borrowed());
    assert!(decoded.as_bytes().starts_with(b"<?xml"));

    let result = scan(WINDOWS_1252, Limits::default());
    assert!(result.completed, "{:?}", result.findings);
    assert!(result.is_well_formed());
    assert_eq!(result.root.expect("root").kind(), Some(RootKind::Invoice));

    assert_parsed_accented(&parse(WINDOWS_1252).unwrap());
    match parse_any(WINDOWS_1252).unwrap() {
        ParsedDocument::Ordinaria(document) => assert_parsed_accented(&document),
        ParsedDocument::Semplificata(_) => panic!("expected an ordinary invoice"),
    }
}

#[test]
fn windows1252_maps_the_complete_extra_block_and_rejects_undefined_bytes() {
    let mapped = [
        (0x80u8, "\u{20AC}"),
        (0x82, "\u{201A}"),
        (0x83, "\u{0192}"),
        (0x84, "\u{201E}"),
        (0x85, "\u{2026}"),
        (0x86, "\u{2020}"),
        (0x87, "\u{2021}"),
        (0x88, "\u{02C6}"),
        (0x89, "\u{2030}"),
        (0x8A, "\u{0160}"),
        (0x8B, "\u{2039}"),
        (0x8C, "\u{0152}"),
        (0x8E, "\u{017D}"),
        (0x91, "\u{2018}"),
        (0x92, "\u{2019}"),
        (0x93, "\u{201C}"),
        (0x94, "\u{201D}"),
        (0x95, "\u{2022}"),
        (0x96, "\u{2013}"),
        (0x97, "\u{2014}"),
        (0x98, "\u{02DC}"),
        (0x99, "\u{2122}"),
        (0x9A, "\u{0161}"),
        (0x9B, "\u{203A}"),
        (0x9C, "\u{0153}"),
        (0x9E, "\u{017E}"),
        (0x9F, "\u{0178}"),
    ];
    let mut document = Vec::from(&b"<?xml version=\"1.0\" encoding=\"windows-1252\"?><r>"[..]);
    for (byte, _) in mapped {
        document.push(byte);
    }
    document.extend_from_slice(b"</r>");
    let decoded = decode(&document).unwrap();
    let mut expected = String::from("<r>");
    for (_, character) in mapped {
        expected.push_str(character);
    }
    expected.push_str("</r>");
    let text = core::str::from_utf8(decoded.as_bytes()).unwrap();
    assert_eq!(
        text,
        format!("<?xml version=\"1.0\" encoding=\"windows-1252\"?>{expected}")
    );
    assert_eq!(
        scan(&document, Limits::default())
            .root
            .expect("root")
            .local_name(),
        b"r"
    );

    for byte in [0x81u8, 0x8D, 0x8F, 0x90, 0x9D] {
        let mut invalid = Vec::from(&b"<?xml version=\"1.0\" encoding=\"windows-1252\"?><r>a"[..]);
        let offset = invalid.len();
        invalid.push(byte);
        invalid.extend_from_slice(b"</r>");
        let error = decode(&invalid).unwrap_err();
        assert_eq!(
            error,
            EncodingError::InvalidWindows1252 {
                offset: offset as u64,
                byte,
            }
        );
        let result = scan(&invalid, Limits::default());
        assert!(!result.completed);
        assert_eq!(result.findings.len(), 1);
        assert_eq!(result.findings[0].rule, RULE_ENCODING);
        assert_eq!(result.findings[0].severity, Severity::Error);
        assert!(
            result.findings[0]
                .message
                .contains("no windows-1252 mapping")
        );
    }
}

#[test]
fn declaration_mismatches_become_precise_l1_findings() {
    type Matcher = fn(&EncodingError) -> bool;
    let cases: &[(&[u8], Matcher)] = &[
        (MISMATCH_UTF8_BYTES, |error| {
            matches!(error, EncodingError::InvalidUtf8 { .. })
        }),
        (MISMATCH_UTF16_BOM, |error| {
            matches!(error, EncodingError::DeclarationMismatch { .. })
        }),
        (MISMATCH_UTF8_BOM, |error| {
            matches!(error, EncodingError::DeclarationMismatch { .. })
        }),
    ];
    for (bytes, matches_expected) in cases {
        let error = decode(bytes).unwrap_err();
        assert!(matches_expected(&error), "{error:?}");
        let result = scan(bytes, Limits::default());
        assert!(!result.completed);
        assert!(!result.is_well_formed());
        assert!(result.root.is_none());
        assert_eq!(result.elements, 0);
        assert_eq!(result.max_depth, 0);
        assert_eq!(result.findings.len(), 1);
        let finding = &result.findings[0];
        assert_eq!(finding.rule, RULE_ENCODING);
        assert_eq!(finding.code, Some(SdiCode::EMPTY_OR_CORRUPT_FILE));
        assert_eq!(finding.level, Level::L1);
        assert_eq!(finding.severity, Severity::Error);
        assert!(finding.hint.is_some());
        assert!(finding.message.contains("line "));
        assert!(finding.message.contains("column "));

        let model_error = parse(bytes).unwrap_err();
        assert!(matches!(model_error, ModelError::Encoding(_)));
        assert!(model_error.to_string().contains("encoding error"));
        assert!(std::error::Error::source(&model_error).is_some());
        assert!(matches!(
            parse_any(bytes).unwrap_err(),
            ModelError::Encoding(_)
        ));
        assert!(matches!(
            parse_semplificata(bytes).unwrap_err(),
            ModelError::Encoding(_)
        ));
    }
}

#[test]
fn bom_and_declaration_compatibility_matrix() {
    // UTF-8 BOM with a windows-1252 declaration is a contradiction.
    let mut utf8_bom_1252 =
        Vec::from(&b"\xEF\xBB\xBF<?xml version=\"1.0\" encoding=\"windows-1252\"?><r/>"[..]);
    let result = scan(&utf8_bom_1252, Limits::default());
    assert_eq!(result.findings[0].rule, RULE_ENCODING);
    assert!(result.findings[0].message.contains("windows-1252"));
    assert!(matches!(
        parse(&utf8_bom_1252).unwrap_err(),
        ModelError::Encoding(EncodingError::DeclarationMismatch { .. })
    ));
    utf8_bom_1252.clear();

    // UTF-16LE BOM with the opposite endianness in the declaration.
    let xml_le_be = "<?xml version=\"1.0\" encoding=\"UTF-16BE\"?><r/>";
    let mut left = Vec::from(&[0xFFu8, 0xFE][..]);
    left.extend(xml_le_be.encode_utf16().flat_map(u16::to_le_bytes));
    let error = decode(&left).unwrap_err();
    assert!(matches!(
        error,
        EncodingError::DeclarationMismatch {
            actual: Encoding::Utf16Le,
            ..
        }
    ));

    // BOM-less UTF-16 with a mismatching declaration.
    let mut le = xml_le_be
        .replace("UTF-16BE", "UTF-8")
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<u8>>();
    let error = decode(&le).unwrap_err();
    assert!(matches!(
        error,
        EncodingError::DeclarationMismatch {
            actual: Encoding::Utf16Le,
            ..
        }
    ));
    le.clear();

    // Be explicit about no-BOM UTF-16 requiring a declaration decoder to find
    // the pattern: a UTF-16LE document declaring UTF-16 is accepted.
    let no_bom_generic = "<?xml version=\"1.0\" encoding=\"UTF-16\"?><r/>"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<u8>>();
    assert_eq!(
        decode(&no_bom_generic).unwrap().encoding(),
        Encoding::Utf16Le
    );

    // UTF-16 without BOM and without a recognisable pattern but declaring
    // UTF-16 is rejected with a precise MissingBom error.
    for declared in ["UTF-16", "UTF-16LE", "UTF-16BE"] {
        let bytes = format!("<?xml version=\"1.0\" encoding=\"{declared}\"?><r/>");
        let error = decode(bytes.as_bytes()).unwrap_err();
        assert_eq!(
            error,
            EncodingError::MissingBom {
                declared: match declared {
                    "UTF-16" => "UTF-16",
                    "UTF-16LE" => "UTF-16LE",
                    _ => "UTF-16BE",
                }
            }
        );
        let finding = &scan(bytes.as_bytes(), Limits::default()).findings[0];
        assert!(finding.message.contains("requires a UTF-16 BOM"));
    }
}

#[test]
fn unsupported_declared_encoding_is_reported_not_guessed() {
    let input = b"<?xml version=\"1.0\" encoding=\"ISO-8859-15\"?><r/>";
    let error = decode(input).unwrap_err();
    assert_eq!(
        error,
        EncodingError::UnsupportedEncoding {
            offset: 30,
            name: "ISO-8859-15".to_owned(),
        }
    );
    let result = scan(input, Limits::default());
    assert_eq!(result.findings.len(), 1);
    assert_eq!(result.findings[0].rule, RULE_ENCODING);
    assert!(
        result.findings[0]
            .message
            .contains("unsupported declared encoding")
    );
    assert!(result.findings[0].message.contains("ISO-8859-15"));
    assert!(matches!(
        parse(input).unwrap_err(),
        ModelError::Encoding(EncodingError::UnsupportedEncoding { .. })
    ));
}

#[test]
fn utf16_decoding_rejects_malformed_sequences() {
    let cases: &[(&[u8], &str)] = &[
        (&[0xFF, 0xFE, b'<'], "odd number of bytes"),
        (&[0xFF, 0xFE, 0x00, 0xD8], "lone high surrogate"),
        (
            &[0xFF, 0xFE, 0x00, 0xD8, 0x41, 0x00],
            "high surrogate without low surrogate",
        ),
        (&[0xFF, 0xFE, 0x00, 0xDC], "lone low surrogate"),
        // Big-endian forms exercise the other `read_unit` branch on errors.
        (&[0xFE, 0xFF, b'<'], "odd number of bytes"),
        (&[0xFE, 0xFF, 0xD8, 0x00], "lone high surrogate"),
        (&[0xFE, 0xFF, 0xDC, 0x00], "lone low surrogate"),
    ];
    for (bytes, reason) in cases {
        let error = decode(bytes).unwrap_err();
        assert!(
            matches!(error, EncodingError::InvalidUtf16 { reason: actual, .. } if actual == *reason),
            "{bytes:?}: {error:?}"
        );
        let result = scan(bytes, Limits::default());
        assert!(!result.completed);
        assert_eq!(result.findings.len(), 1);
        assert_eq!(result.findings[0].rule, RULE_ENCODING);
        assert!(result.findings[0].message.contains(reason));
        assert!(matches!(
            parse(bytes).unwrap_err(),
            ModelError::Encoding(EncodingError::InvalidUtf16 { .. })
        ));
    }

    // A valid surrogate pair is decoded to one scalar value.
    let mut pair = Vec::from(&[0xFFu8, 0xFE][..]);
    pair.extend_from_slice(&[0x3D, 0xD8, 0x00, 0xDE]); // U+1F600
    let decoded = decode(&pair).unwrap();
    assert_eq!(decoded.as_bytes(), "😀".as_bytes());

    // Malformed UTF-16 in the BOM-less inferred path exercises the `?` there.
    let inferred_bad = [0x3C, 0x00, 0x3F, 0x00, 0x00, 0xD8];
    assert!(matches!(
        decode(&inferred_bad).unwrap_err(),
        EncodingError::InvalidUtf16 { .. }
    ));

    // An unsupported declaration inside a UTF-16 document is reported with a
    // typed error through the `finish_utf16` path.
    let mut bom_bad_decl = Vec::from(&[0xFFu8, 0xFE][..]);
    bom_bad_decl.extend(
        "<?xml version=\"1.0\" encoding=\"bogus\"?><r/>"
            .encode_utf16()
            .flat_map(u16::to_le_bytes),
    );
    assert!(matches!(
        decode(&bom_bad_decl).unwrap_err(),
        EncodingError::UnsupportedEncoding { .. }
    ));
}

#[test]
fn utf16_without_declaration_is_accepted_and_bom_only_utf8_is_accepted() {
    let utf16 = {
        let mut bytes = Vec::from(&[0xFFu8, 0xFE][..]);
        bytes.extend("<r/>".encode_utf16().flat_map(u16::to_le_bytes));
        bytes
    };
    let decoded = decode(&utf16).unwrap();
    assert_eq!(decoded.encoding(), Encoding::Utf16Le);
    assert!(decoded.has_bom());
    let result = scan(&utf16, Limits::default());
    assert!(result.is_well_formed());
    assert_eq!(result.root.expect("root").local_name(), b"r");

    let mut utf8 = Vec::from(&[0xEFu8, 0xBB, 0xBF][..]);
    utf8.extend_from_slice(b"<r/>");
    let decoded = decode(&utf8).unwrap();
    assert!(decoded.has_bom());
    assert_eq!(decoded.as_bytes(), b"<r/>");
    assert!(scan(&utf8, Limits::default()).is_well_formed());
}

#[test]
fn complete_ordinary_and_fsm_fixtures_parse_identically_when_transcoded() {
    fn as_utf16le(xml: &str) -> Vec<u8> {
        // `UTF-16` is one byte longer than `UTF-8`; removing the newline after
        // the declaration keeps every byte offset comparable with the UTF-8
        // fixture, so the whole model (including unknown offsets) can be
        // asserted equal.
        let xml = xml.replace("UTF-8", "UTF-16").replacen("?>\n", "?>", 1);
        let mut bytes = Vec::from(&[0xFFu8, 0xFE][..]);
        bytes.extend(xml.encode_utf16().flat_map(u16::to_le_bytes));
        bytes
    }

    let ordinary = include_str!("data/model/complete.xml");
    let decoded_bytes = as_utf16le(ordinary);
    let expected = parse(ordinary.as_bytes()).unwrap();
    let decoded = parse(&decoded_bytes).unwrap();
    assert_eq!(decoded, expected);
    match parse_any(&decoded_bytes).unwrap() {
        ParsedDocument::Ordinaria(document) => assert_eq!(document, expected),
        ParsedDocument::Semplificata(_) => panic!("expected an ordinary invoice"),
    }

    let simplified = include_str!("data/fsm10/complete.xml");
    let decoded_bytes = as_utf16le(simplified);
    let expected = parse_semplificata(simplified.as_bytes()).unwrap();
    let decoded = parse_semplificata(&decoded_bytes).unwrap();
    assert_eq!(decoded, expected);
    match parse_any(&decoded_bytes).unwrap() {
        ParsedDocument::Semplificata(document) => assert_eq!(document, expected),
        ParsedDocument::Ordinaria(_) => panic!("expected a simplified invoice"),
    }
}

#[test]
fn decoded_inputs_propagate_parser_errors_through_every_entry_point() {
    fn utf16le(xml: &str) -> Vec<u8> {
        let mut bytes = Vec::from(&[0xFFu8, 0xFE][..]);
        bytes.extend(xml.encode_utf16().flat_map(u16::to_le_bytes));
        bytes
    }

    let truncated = utf16le(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?><FatturaElettronica versione=\"FPR12\"><FatturaElettronicaBody><DatiGenerali>",
    );
    assert!(matches!(parse(&truncated).unwrap_err(), ModelError::Xml(_)));
    assert!(matches!(
        parse_any(&truncated).unwrap_err(),
        ModelError::Xml(_)
    ));
    assert!(matches!(
        parse_semplificata(&truncated).unwrap_err(),
        ModelError::FormatMismatch { .. }
    ));

    let truncated_fsm = utf16le(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?><FatturaElettronicaSemplificata versione=\"FSM10\"><FatturaElettronicaBody><DatiGenerali>",
    );
    assert!(matches!(
        parse_semplificata(&truncated_fsm).unwrap_err(),
        ModelError::Xml(_)
    ));
    assert!(matches!(
        parse_any(&truncated_fsm).unwrap_err(),
        ModelError::Xml(_)
    ));
    assert!(matches!(
        parse(&truncated_fsm).unwrap_err(),
        ModelError::FormatMismatch { .. }
    ));

    // An unknown root in decoded input reaches the same typed error in every
    // entry point (not a well-formedness failure).
    let unknown = utf16le("<?xml version=\"1.0\" encoding=\"UTF-16\"?><Altro/>");
    assert!(matches!(
        parse(&unknown).unwrap_err(),
        ModelError::UnsupportedRoot
    ));
    assert!(matches!(
        parse_semplificata(&unknown).unwrap_err(),
        ModelError::UnsupportedRoot
    ));
    assert!(matches!(
        parse_any(&unknown).unwrap_err(),
        ModelError::UnsupportedRoot
    ));
}

#[test]
fn fsm10_and_unknown_elements_survive_transcoding() {
    let fsm = "<?xml version=\"1.0\" encoding=\"UTF-16\"?><FatturaElettronicaSemplificata versione=\"FSM10\"><FatturaElettronicaBody><DatiBeniServizi><Descrizione>Società</Descrizione><DatiIVA/></DatiBeniServizi><Ignoto/></FatturaElettronicaBody></FatturaElettronicaSemplificata>";
    let mut bytes = Vec::from(&[0xFFu8, 0xFE][..]);
    bytes.extend(fsm.encode_utf16().flat_map(u16::to_le_bytes));
    let document = parse_semplificata(&bytes).unwrap();
    assert_eq!(
        document.bodies[0].dati_beni_servizi[0]
            .descrizione
            .as_deref(),
        Some("Società")
    );
    assert_eq!(document.unknown.len(), 1);
    assert_eq!(document.unknown[0].name().local(), b"Ignoto");
    assert!(matches!(
        parse_any(&bytes).unwrap(),
        ParsedDocument::Semplificata(_)
    ));
}
