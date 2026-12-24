//! Deterministic fuzz smoke target for the L1 ingestion surface (E2.5).
//!
//! This is the bounded-budget smoke target that E9.5 (`cargo-fuzz`) will turn
//! into coverage-guided fuzz targets. It is deterministic: a fixed xorshift
//! seed mutates a corpus of encoding/BOM/PI/whitespace fixtures, truncations,
//! invalid bytes, deep nesting and entity bombs, then feeds every case to
//! `decode`, `scan`, `parse`, `parse_semplificata` and `parse_any`.
//!
//! The work budget is a fixed number of mutations (no wall-clock, no sleeps,
//! no external randomness), so the test is reproducible and completes in a few
//! milliseconds. A panic in any entry point fails the test.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::assert_is_empty
)]

use fattura_core::model::{parse, parse_any, parse_semplificata};
use fattura_core::xml::{Limits, scan};

const MUTATIONS: usize = 4096;

const UTF8: &[u8] = include_bytes!("data/xml/encoding/utf8.xml");
const UTF8_BOM: &[u8] = include_bytes!("data/xml/encoding/utf8_bom.xml");
const UTF16LE: &[u8] = include_bytes!("data/xml/encoding/utf16le.xml");
const WINDOWS_1252: &[u8] = include_bytes!("data/xml/encoding/windows1252.xml");
const FPR12: &[u8] = include_bytes!("data/xml/fpr12_mixed_prefix.xml");

const INTERESTING: &[u8] = &[
    0x00, 0x09, 0x0A, 0x0D, 0x20, 0x26, 0x3C, 0x3E, 0x81, 0x8D, 0x90, 0x9D, 0xFF, 0xFE, 0xEF, 0xBB,
    0xBF,
];

struct XorShift64 {
    state: u64,
}

impl XorShift64 {
    const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next(&mut self) -> u64 {
        let mut value = self.state;
        value ^= value << 13;
        value ^= value >> 7;
        value ^= value << 17;
        self.state = value;
        value
    }

    fn below(&mut self, bound: usize) -> usize {
        if bound == 0 {
            return 0;
        }
        usize::try_from(self.next() % u64::try_from(bound).unwrap_or(u64::MAX)).unwrap_or_default()
    }
}

fn exercise(bytes: &[u8]) {
    let _ = fattura_core::xml::decode(bytes);
    let result = scan(bytes, Limits::default());
    if result.completed && result.root.is_some() {
        // Well-formed scans never report an error finding.
        assert!(
            result.is_well_formed(),
            "completed scan has an error: {:?}",
            result.findings
        );
    }
    let _ = parse(bytes);
    let _ = parse_semplificata(bytes);
    let _ = parse_any(bytes);
    // A tiny limit stresses the guard-error paths without huge inputs.
    let _ = scan(bytes, Limits::new(4, 32));
}

#[test]
fn adversarial_inputs_never_panic() {
    let cases: Vec<Vec<u8>> = vec![
        b"".to_vec(),
        b"\xEF".to_vec(),
        b"\xEF\xBB".to_vec(),
        b"\xEF\xBB\xBF".to_vec(),
        b"\xFF\xFE".to_vec(),
        b"\xFE\xFF".to_vec(),
        b"\xFF\xFE<\x00".to_vec(),
        b"\xFE\xFF\x00<\x00?".to_vec(),
        b" <?xml version=\"1.0\"?><r/>".to_vec(),
        b"<?xml version=\"1.0\" encoding=\"UTF-16\"?><r/>".to_vec(),
        b"<?xml version=\"1.0\" encoding=\"bogus\"?><r/>".to_vec(),
        b"<?xml version=\"1.0\" encoding=\"windows-1252\"?><r>\x81</r>".to_vec(),
        b"<?xml-stylesheet href=\"x\"?><!-- c --><?pi?><r/>".to_vec(),
        b"<!DOCTYPE r [<!ENTITY xxe SYSTEM \"file:///etc/passwd\">]><r>&xxe;</r>".to_vec(),
        b"<!DOCTYPE lolz [<!ENTITY lol \"lol\"><!ENTITY lol2 \"&lol;&lol;\">]><r>&lol2;</r>"
            .to_vec(),
        b"<r>&#0;&#xZZ;&amp;&nope;</r>".to_vec(),
        {
            let mut deep = Vec::with_capacity(8_000);
            for _ in 0..2_000 {
                deep.extend_from_slice(b"<a>");
            }
            deep.extend_from_slice(b"</a>");
            deep
        },
        {
            let mut long = Vec::with_capacity(2_100);
            long.extend_from_slice(b"<r>");
            long.extend(std::iter::repeat_n(b'x', 2_000));
            long.extend_from_slice(b"</r>");
            long
        },
    ];
    for case in &cases {
        exercise(case);
    }
}

#[test]
fn truncated_fixture_prefixes_never_panic() {
    for bytes in [UTF8, UTF8_BOM, UTF16LE, WINDOWS_1252] {
        for cut in 0..=bytes.len().min(160) {
            exercise(&bytes[..cut]);
        }
    }
}

#[test]
fn deterministic_mutation_budget_never_panics() {
    let corpus = [UTF8, UTF8_BOM, UTF16LE, WINDOWS_1252, FPR12];
    let mut rng = XorShift64::new(0x9E37_79B9_7F4A_7C15);
    for _ in 0..MUTATIONS {
        let source = corpus[rng.below(corpus.len())];
        let mut buffer = source.to_vec();
        let operations = 1 + rng.below(3);
        for _ in 0..operations {
            match rng.below(6) {
                0 => {
                    let position = rng.below(buffer.len().saturating_add(1));
                    buffer.insert(position, INTERESTING[rng.below(INTERESTING.len())]);
                }
                1 if !buffer.is_empty() => {
                    let position = rng.below(buffer.len());
                    buffer.remove(position);
                }
                2 if !buffer.is_empty() => {
                    let position = rng.below(buffer.len());
                    buffer[position] = INTERESTING[rng.below(INTERESTING.len())];
                }
                3 => {
                    let cut = rng.below(buffer.len().saturating_add(1));
                    buffer.truncate(cut);
                }
                4 => {
                    let prefix: &[u8] = match rng.below(4) {
                        0 => &[0xEF, 0xBB, 0xBF],
                        1 => &[0xFF, 0xFE],
                        2 => &[0xFE, 0xFF],
                        _ => &[0x00],
                    };
                    let mut prefixed =
                        Vec::with_capacity(prefix.len().saturating_add(buffer.len()));
                    prefixed.extend_from_slice(prefix);
                    prefixed.extend_from_slice(&buffer);
                    buffer = prefixed;
                }
                _ => {
                    let position = rng.below(buffer.len().saturating_add(1));
                    let tail = buffer.get(position..).unwrap_or_default().to_vec();
                    buffer.extend_from_slice(&tail);
                }
            }
        }
        exercise(&buffer);
    }
}
