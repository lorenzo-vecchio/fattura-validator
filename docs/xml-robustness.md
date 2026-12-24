# L1 XML robustness (E2.5)

This note documents how `fattura-core` ingests real-world invoice bytes without
crashing or silently changing values (`P1 §7.3`, `P1 §9.3`, `P3 §8` plumbing
items 1–6). The L1 entry points are `xml::decode`, `xml::scan` and the model
parsers `model::parse`, `model::parse_semplificata`, `model::parse_any`.

## Encodings, BOMs and declarations

`xml::decode` detects the character encoding before any parsing:

| Input | Detection | Result |
| --- | --- | --- |
| UTF-8, no BOM | default / `encoding="UTF-8"` | borrowed slice, no copy |
| UTF-8 + BOM `EF BB BF` | BOM | borrowed slice with BOM skipped |
| UTF-16LE/BE + BOM `FF FE` / `FE FF` | BOM | transcoded to owned UTF-8 |
| UTF-16LE/BE without BOM | XML 1.0 Appendix F pattern `3C 00 3F 00` / `00 3C 00 3F` | transcoded to owned UTF-8 |
| windows-1252 | `encoding="windows-1252"` (case-insensitive) | transcoded to owned UTF-8 |

The XML declaration is read without a full parse. Only a declaration at byte 0
(after the BOM) is recognised; `<?xml-stylesheet?>` and other processing
instructions are not declarations. The declaration is compared with the actual
bytes:

* a mismatch between the BOM/byte pattern and `encoding=` is
  `EncodingError::DeclarationMismatch`;
* declaring UTF-16 without a BOM or UTF-16 byte pattern is
  `EncodingError::MissingBom`;
* any unknown declared encoding is `EncodingError::UnsupportedEncoding` (never
  guessed or silently treated as UTF-8);
* invalid UTF-8, odd-length UTF-16, lone surrogates and unmapped windows-1252
  bytes (`0x81`, `0x8D`, `0x8F`, `0x90`, `0x9D`) are typed errors with the
  original byte offset.

`xml::scan` turns every encoding failure into one L1 finding with rule
`xml.encoding`, severity `error`, level `L1`, official code `00106`
(*file/archive empty or corrupt*, `PLAN` Appendix A; `P3 §2.1`) and a hint
listing the supported encodings. No lossy replacement is performed.

## Processing instructions, comments, attributes

`<?xml-stylesheet?>` and other PIs are skipped, comments are validated but not
treated as character data, and `xsi:schemaLocation` is tolerated without being
required (`P1 §5.1`, `P3 §8` item 4). Children are matched by local name,
namespace-agnostically (`P3 §8` item 6). A DOCTYPE is rejected before any
entity declaration is parsed, so XXE and entity-expansion bombs never reach a
resolver; undefined entity references and invalid character references become
L1 findings.

## Whitespace semantics

Text is **never trimmed**. The model applies XML Schema white-space facets per
type (`P1 §7.3` item 5):

* `normalizedString` fields (`Descrizione`, `Causale`, `String*Type`,
  `NumeroCivicoType`, `String35LatinExtType`, …) replace `#x9`, `#xA`, `#xD`
  with a single space, leaving leading/trailing/multiple spaces untouched;
* `TitoloType` (`Anagrafica/Titolo`, `TitoloQuietanzante`) additionally
  collapses runs of spaces and trims the ends;
* `xs:string` and enumerated leaves (including `EmailType`, codes and
  identifiers) are kept verbatim;
* numeric and date leaves are never normalised: `" 10.00 "` is still invalid.

A value without XML whitespace stays borrowed (`Cow::Borrowed`) from the input;
only values that actually change (or come from a decoded input) allocate.

## Resource guards and fuzzing

Element nesting depth (default 64) and contiguous text-run size (default
1 MiB) are guarded by `xml::Limits`; a breach stops the reader with a typed
`ReadError::DepthLimit`/`ReadError::TextLimit`, reported as an L1 warning (local
policy, no official code). Truncated input, invalid bytes and deep nesting
never panic. `tests/fuzz_smoke.rs` is the deterministic smoke target: fixed
seed, fixed mutation budget, no wall-clock or external randomness. E9.5 replaces
it with the coverage-guided `cargo-fuzz` harness and corpus.
