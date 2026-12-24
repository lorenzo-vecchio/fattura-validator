# Vendored XSD sources

Provenance of the official XML schemas committed under this directory. Every
file is stored byte-for-byte as downloaded; the checksum is the authoritative
identity of the schema, not the file name or the directory label.

`MANIFEST.tsv` is the machine-readable provenance manifest. Its SHA-256 is
embedded in `fattura-core` at build time (`build.rs`) and carried in every
`Report` under `xsd.manifest_sha256`, so a report can state exactly which schema
files and checksums were compiled into the build. The table below is maintained
by `cargo xtask fetch-xsd --write`; do not edit it by hand.

## Current files

<!-- manifest-table:start -->
| File | Format | Version | Source URL | Retrieved (UTC) | Bytes | SHA-256 |
| --- | --- | --- | --- | --- | --- | --- |
| `Schema_VFPA12_V1.2.3.xsd` | FPA12 | 1.2.3 | <https://www.fatturapa.gov.it/export/documenti/fatturapa/v1.4/Schema_VFPA12_V1.2.3.xsd> | 2026-12-24 | 68619 | `152944f6eef9f5d69ef6e955ee173b32142b00a8c1c5222fc97dfab5910e8a8c` |
| `Schema_VFPR12_v1.2.3.xsd` | FPR12 | 1.2.3 | <https://www.fatturapa.gov.it/export/documenti/fatturapa/v1.4/Schema_VFPR12_v1.2.3.xsd> | 2026-12-24 | 68619 | `152944f6eef9f5d69ef6e955ee173b32142b00a8c1c5222fc97dfab5910e8a8c` |
| `Schema_VFSM10v_1.0.2.xsd` | FSM10 | 1.0.2 | <https://www.fatturapa.gov.it/export/documenti/fatturapa/v1.4/Schema_VFSM10v_1.0.2.xsd> | 2026-12-20 | 23759 | `1640503a126507a4834ad730eb0b5d570585f964e52f1088ffc67cc4bfe095f9` |
| `xmldsig-core-schema.xsd` | XMLDSig | REC-2002-02-12 | <https://www.w3.org/TR/2002/REC-xmldsig-core-20020212/xmldsig-core-schema.xsd> | 2026-12-24 | 10293 | `35cf8197da812c85e40d57891b35c94187569ed474a2dac813ce5090dafcd35c` |
<!-- manifest-table:end -->

## Verification and offline builds

* `cargo xtask check-xsd` (run in CI) verifies the committed files against
  `MANIFEST.tsv`, rejects unlisted `.xsd` files and checks that this table is in
  sync. It never touches the network.
* `cargo xtask fetch-xsd` downloads the official URLs and verifies them against
  the manifest. Any change fails; `--write` updates the schema, the manifest and
  this table. Re-fetching an unchanged file leaves the working tree
  byte-identical and preserves the original retrieval date.
* Builds of the workspace read only the committed files and `MANIFEST.tsv` via
  `build.rs`: **no build step needs network access** and no schema is read at
  runtime (`ADR 0002`). The only network operation in the repository is the
  maintainer-invoked `xtask fetch-xsd` command.

## Source-site discrepancy (risk R5)

On 2026-12-20 the publisher hosted two documentation directories:

* `v1.4/` — the versions pinned by the plan: `Schema_VFPA12_V1.2.3.xsd`,
  `Schema_VFPR12_v1.2.3.xsd` and `Schema_VFSM10v_1.0.2.xsd`;
* `v1.5/` — newer schemas (`Schema_VFPA12_v1.2.4.xsd`,
  `Schema_VFPR12_v1.2.4.xsd`, `Schema_VFSM10_v1.0.3.xsd`).

**Observed on 2026-12-24:** the `v1.4/` PA and ordinary URLs served
byte-identical files (both 68,619 bytes, SHA-256 `152944f6…e8a8c`), and both
enumerate `FPA12` and `FPR12` in `FormatoTrasmissioneType`. This differs from
the note in `P1 §2` that the two 1.2.3 files differ in their allowed
`FormatoTrasmissione` value; the checksum, not the plan note or file name, is
the pinned identity. Both files are vendored because both URLs are normative
entry points and either may diverge in a future publication.

The same nominal version can also differ between `fatturapa.gov.it` and
`agenziaentrate.gov.it`. Never trust the version label in a filename: fetch
from the official site, compute the SHA-256, and update the manifest only
through `xtask fetch-xsd --write`. A schema upgrade is an explicit change with
new manifest entries and regenerated tables (`ADR 0002`), never a silent
re-fetch.

The schemas also disagree on the XMLDSig import form: the ordinary schema uses
a relative `schemaLocation="xmldsig-core-schema.xsd"` while the simplified
schema uses the absolute W3C URL. `xmldsig-core-schema.xsd` is vendored
alongside them so offline tooling (for example `xmllint --schema` with an XML
catalogue in E3.5) can resolve both without network access.

## Licensing and attribution (PLAN §10 R5)

The FatturaPA and Fattura Semplificata XSDs are published by the Agenzia delle
Entrate (`fatturapa.gov.it`) as part of the official technical specifications
for the electronic invoice format. They are redistributed here verbatim, with
source URL, retrieval date, byte size and SHA-256 recorded above, for offline
validation, code generation and differential testing. The download pages do
not state an explicit open-source licence; redistribution terms therefore
remain under review as risk R5 in `PLAN §10` and must be confirmed before 1.0.

`xmldsig-core-schema.xsd` is the W3C XML Signature schema (REC 2002-02-12,
file revision 1.1, embedded copyright notice by The Internet Society and the
W3C, MIT / INRIA / Keio University). It is redistributed verbatim with its
copyright notice under the W3C Software License and Document License terms; the
file header carries the notice and links to
<http://www.w3.org/Consortium/Legal/>.

None of these files may be edited in place: a changed schema must arrive with
a new manifest entry, retrieval metadata and any regenerated tables.
