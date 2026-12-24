# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The crate
follows Semantic Versioning; the JSON report contract is versioned independently through
`REPORT_SCHEMA_VERSION` (see [`docs/release-policy.md`](docs/release-policy.md)). Rule
changes cite the official SdI control code and the source document.

## [Unreleased]

### Added

* **E3.2 — Static schema model generated from the vendored XSDs.** `cargo xtask
  codegen-schema` compiles all four vendored schemas (FPA12 1.2.3, ordinary FPR12
  1.2.3, simplified FSM10 1.0.2 and the imported XMLDSig schema) into committed
  static tables (`crates/fattura-core/src/schema/generated.rs`, data contract in
  `schema/model.rs`). Complex types carry ordered sequence/choice/wildcard
  particles, effective `min..max` occurrences, resolved type ids, attributes and
  element/attribute namespaces; simple types carry base type, effective
  `whiteSpace` mode, length bounds, interned `PatternId`, exact integer/decimal/
  date inclusive bounds without `f64`, and enumerations. Identical definitions
  shared by the byte-identical PA/FPR12 XSDs are stored once, global
  `ref="ds:Signature"` resolves statically to XMLDSig `SignatureType`, and no XSD
  or regex is compiled at runtime (`P1 §5.1`, `P1 §6`, `P1 §7`, `ADR 0002`).
  `codegen-schema --check` is wired into CI and fails on drift; unsupported XSD
  constructs fail the generator loudly. `xsd-parser` 1.8.0 was evaluated and
  rejected (no validation engine, absolute-import resolution fails offline,
  data-type generator rather than a compact particle/facet model); the custom
  `quick-xml` fallback and its contract are documented in
  [`docs/schema-model.md`](docs/schema-model.md). Integration tests verify every
  element and attribute declaration of the three invoice XSDs and the imported
  XMLDSig schema by name and occurrence count, plus structural and facet
  landmarks; coverage stays 100% lines/regions/functions. Measured impact:
  native crate compile 5.06 → 5.27 s (+4.1%), WASM crate compile 5.12 → 5.79 s
  (+13%), rlib +476 KiB (bitcode/metadata), linked wasm schema rodata +40,022 B
  (39.1 KiB) — justified as the static replacement for a runtime XSD engine.
* **E3.1 — Vendored official XSDs with checksums and provenance manifest.**
  `crates/fattura-core/data/xsd/` now pins the PA 1.2.3 (`Schema_VFPA12_V1.2.3.xsd`),
  ordinary FPR 1.2.3 (`Schema_VFPR12_v1.2.3.xsd`), simplified FSM10 1.0.2
  (`Schema_VFSM10v_1.0.2.xsd`) and `xmldsig-core-schema.xsd` schemas with a
  machine-readable `MANIFEST.tsv` (URL, retrieval date, byte size, SHA-256) and a
  provenance table in `SOURCES.md` documenting the publisher-site discrepancy and
  the R5 licensing/attribution position (`P1 §3.2–§3.3`, `PLAN §10 R5`).
  `cargo xtask fetch-xsd` re-downloads and verifies against the manifest, with
  `--write` updating changed files/manifest/table while an unchanged re-fetch
  leaves no diff; `cargo xtask check-xsd` is the offline CI check (vendored
  files, catalogue, manifest and SOURCES table must agree and no unlisted `.xsd`
  may be committed). `build.rs` embeds the manifest SHA-256 and entries as
  compile-time constants with no network access; `Report` carries them in the
  additive optional `xsd` field (`manifest_sha256` plus per-schema provenance),
  within report schema version `1`. The manifest check and its snapshot tests
  confirm offline builds need no network.
* **E2.5 — XML robustness: encodings, BOM, PIs, whitespace and malformed input.**
  `xml::decode` detects UTF-8 (with/without BOM), UTF-16LE/BE (BOM or XML 1.0
  Appendix F byte pattern) and declared windows-1252, compares the XML
  declaration against the actual bytes, and reports unsupported encodings,
  contradictions, invalid UTF-16 surrogates and unmapped windows-1252 bytes with
  original byte offsets. `scan` maps every encoding failure to an L1 finding
  (`xml.encoding`, code `00106`). Model parsers accept all supported encodings:
  UTF-8 stays zero-copy, decoded inputs own their leaves without unsafe code.
  `normalizedString` leaves replace `\t`/`\n`/`\r` with a space without trimming
  and `TitoloType` (`Titolo`, `TitoloQuietanzante`) uses `whiteSpace=collapse`
  (`P1 §7.3`, `P3 §8`); numeric/date values are never trimmed. Encoding
  fixtures cover UTF-8, UTF-8+BOM, UTF-16LE/BE (with/without BOM), windows-1252
  and declaration mismatches; a deterministic fuzz smoke target exercises
  truncations, invalid bytes, deep nesting, entity bombs and mutations
  (`docs/xml-robustness.md`). Coverage stays 100% lines/regions/functions.
  Benchmarks before → after on the development machine: XML 20-line scan
  36.0 → 39.1 µs, 5 MiB scan 27.3 → 28.8 ms (173 MiB/s), 12.9 KB model
  107.5 → 121.8 µs, 5 MB lotto 50.1 → 53.8 ms; all within the `PLAN §2.4`
  budgets (150 µs / 60 ms / ≥100 MB/s). The overhead is the encoding
  declaration/UTF-8 pass and the `normalizedString` safeguards.

* **E2.4 — Multi-body lotto support and per-body scoping.** The model keeps
  every `FatturaElettronicaBody` in document order (`P1 §6`); three-body
  synthetic `FPA03`/`FPR03`/FSM10 fixtures and tests prove that a malformed or
  empty middle body never hides findings in a later body. `rules::scope` adds
  the per-body evaluation context (`BodyContext`, `BodyContexts`,
  `LottoDocument` for both formats) and the documented `RuleScope::{File, Body}`
  split (`docs/lotto-scoping.md`): file/header rules and `00409` run once per
  file, while `00400`–`00444`-style rules run once per body with paths rooted at
  `Body[n]` (`ElementPath::for_body`/`body_index`). `Report::lotto` exposes body
  count and per-body finding totals (`LottoSummary`/`BodySummary`) through
  `ReportBuilder::set_body_count`; it is an additive optional field within
  report schema version `1`, so reports built without a body count keep the
  previous JSON shape.
* **E2.3 — Typed FSM10 simplified-invoice model.** A separate typed tree for
  `FatturaElettronicaSemplificata` verified against the vendored official
  `Schema VFSM10` v1.0.2 (SHA-256 recorded in
  `crates/fattura-core/data/xsd/SOURCES.md`): FSM-only header shapes
  (`CedentePrestatore` without `DatiAnagrafici`/`Anagrafica`,
  `CessionarioCommittente` split into `IdentificativiFiscali` and
  `AltriDatiIdentificativi`, no `ContattiTrasmittente`, no header tax
  representative or intermediary), `BolloVirtuale` directly under
  `DatiGeneraliDocumento`, `DatiFatturaRettificata`, repeating
  `DatiBeniServizi` blocks with `DatiIVA`, and attachments; no ordinary-only
  correlated documents, transport, vehicle or payment blocks. `parse_semplificata`
  builds the model, `parse_any` dispatches on the root, and using the wrong
  schema is an explicit `ModelError::FormatMismatch` (never a generic malformed
  parse). Every `[?]` marker of `P1 §6.1` is resolved with the XSD line
  evidence in [`docs/fsm10-tree.md`](docs/fsm10-tree.md). Coverage stays 100%
  lines/regions/functions.
* **E2.2 — Typed FPA12/FPR12 document model.** A streaming, one-pass builder over the E2.1
  reader produces the complete element tree of `P1 §6`: header (transmission, seller, tax
  representatives, buyer, intermediary), body (document data, correlated documents, SAL,
  DDT, transport, main invoice, lines, VAT summary, vehicle, payments, attachments), with
  every nested block. Money is `num::Amount`, rates are `num::Rate`, `xs:date` fields are
  `model::CivilDate` (pure integer calendar, no clock, no `f64`); `xs:dateTime` keeps its
  raw lexical form for E3.3. Repetitions preserve document order in `SmallVec`-backed
  lists, so the 1-based index matches finding paths. Unknown elements are retained with
  their byte offset and depth for XSD reporting. Text borrows from the input unless an
  entity reference forces a decoded copy. A malformed numeric or date value becomes
  `None` and is left to the schema layer, so one bad value never hides the rest of the
  document. Model benchmarks (`benches/model.rs`): a **12.9 KB** exhaustive invoice parses in
  **88–94 µs** (PLAN §2.4 budget: 150 µs) and a **5 MB lotto** in **43–54 ms**
  (88–112 MiB/s; budget: 60 ms) on the development machine;
  `size_of::<Document>()` is **6,368 bytes** (recorded by
  `document_value_stays_small_enough_to_return_by_value`).
* **E2.1 — Streaming XML reader.** A `quick-xml`-backed reader over `&[u8]` that yields
  borrowed element/attribute names and text with byte offsets and element depth. Element
  matching is namespace-agnostic on local names, because the official schema leaves
  children unqualified (`P1 §5.1`); prefixes are recorded for reporting only. Comments
  and processing instructions are skipped; whitespace is never trimmed (`P3 §8`). The
  reader exposes the root prefix, namespace and `@versione`, and a one-pass `scan`
  returns L1 findings. Depth and text-run guards are typed warnings, never aborts.
* XML reader benchmarks (`benches/xml.rs`): 20-line scan **43 µs**, 5 MiB scan **35 ms**,
  throughput **≥140 MiB/s** on the development machine (PLAN §2.4 budgets: 150 µs and
  60 ms). An initial implementation recomputed line/column for every event and measured
  1.7 ms for the 20-line case; positions are now computed only on the error path.

### Security

* DTDs and entity declarations are rejected before parsing, removing the external-entity
  (XXE) and entity-expansion attack surface for invoice input (`P3 §8` plumbing items
  1–6). Undefined entity references and malformed character references are L1 findings.

## [0.1.0] - TBD

**Planned foundation release (milestone M1).** The date is set when the release is cut.
Per PLAN §8, `0.1.0` also covers E2–E4 and E9.1–E9.3; their entries will be added as they
land. Items below are the E1 foundation work.

### Added

* **E1.1 — Workspace skeleton and crate boundaries.** Cargo workspace with
  `fattura-core` (I/O-free, network-free, clock-injected library), `fattura-cli`,
  `fattura-ffi` and `xtask`; edition 2024, MSRV 1.85, shared workspace lints, dual
  MIT/Apache-2.0 licensing.
* **E1.2 — Diagnostic model.** The shared diagnostic vocabulary: `Finding`, `SdiCode`,
  `Severity` (`error`/`warning`/`info`), `Level` (L0–L5), `RuleId`, `ElementPath` and the
  layered `Report`; stable rule identifiers such as `ade.00423`.
* **E1.3 — Exact decimal arithmetic core.** `i128` fixed-point and rational arithmetic
  for amounts, rates, rounding and tolerances; no `f64` in domain arithmetic; decimal
  parse/format round-trip tests.
* **E1.4 — CI quality gates and supply-chain policy.** Required fmt, clippy, test, MSRV,
  rustdoc, wasm, `cargo-deny`, coverage and benchmark jobs, plus the workspace lint
  policy (no panics on user input, no `unsafe` outside the FFI crate).
* **E1.5 — Project documentation and governance.** `CONTRIBUTING.md`,
  `CODE_OF_CONDUCT.md`, `SECURITY.md`, this changelog, the ADR set in
  [`docs/adr/`](docs/adr/), the release policy, GitHub issue/PR templates, and expanded
  crate-level rustdoc.
* Layered-report philosophy: the library reports conformance to L0–L3 and explicitly
  lists L4/L5 as `not_checked`; it never returns a boolean "valid" (PLAN §1.2–§1.3).
* Initial JSON report contract, `REPORT_SCHEMA_VERSION = "1"`.

### Changed

* Documented that `[?]` research items are never emitted as hard `error` findings until
  verified against a primary source (PLAN §11;
  [`docs/release-policy.md`](docs/release-policy.md)).
* Clarified the public licence expression as MIT OR Apache-2.0.

### Security

* Documented the no-network-calls guarantee: no DNS, OCSP/CRL, AdE/SdI, IndicePA or VIES
  access; the core also performs no file I/O and reads no wall clock. Signature trust and
  revocation material is caller-injected; without it the status is `Unverifiable`, never
  `Valid` (PLAN §1.2, §5.1; [`SECURITY.md`](SECURITY.md)).

[Unreleased]: https://github.com/lorenzo-vecchio/fattura-validator/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/lorenzo-vecchio/fattura-validator/releases/tag/v0.1.0
