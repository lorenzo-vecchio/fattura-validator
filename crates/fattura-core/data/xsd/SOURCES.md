# Vendored XSD sources

Provenance of the official XML schemas committed under this directory. Every
file is stored byte-for-byte as downloaded; the checksum is the authoritative
identity of the schema, not the file name or the directory label.

## Current files

| File | Schema version | Source URL | Retrieved (UTC) | Bytes | SHA-256 |
| --- | --- | --- | --- | --- | --- |
| `Schema_VFSM10v_1.0.2.xsd` | FSM10 1.0.2 (`version="1.0.2"`) | <https://www.fatturapa.gov.it/export/documenti/fatturapa/v1.4/Schema_VFSM10v_1.0.2.xsd> | 2026-12-20 | 23,759 | `1640503a126507a4834ad730eb0b5d570585f964e52f1088ffc67cc4bfe095f9` |

The FSM10 schema was vendored as part of E2.3 because the simplified model is
verified against it (`docs/fsm10-tree.md`). E3.1 completes the set with the
PA 1.2.3 schema, the ordinary FPR 1.2.3 schema, the `xmldsig-core-schema.xsd`
import, the `xtask fetch-xsd` verifier, the manifest check in CI and the build
embedded manifest hash.

## Source-site discrepancy (risk R5)

On 2026-12-20 the publisher hosted two documentation directories:

* `v1.4/` — the pinned versions of the plan: `Schema_VFPA12_V1.2.3.xsd`,
  `Schema_VFPR12_v1.2.3.xsd` and `Schema_VFSM10v_1.0.2.xsd`;
* `v1.5/` — newer schemas (`Schema_VFPA12_v1.2.4.xsd`,
  `Schema_VFPR12_v1.2.4.xsd`, `Schema_VFSM10_v1.0.3.xsd`).

The same nominal version can also differ between `fatturapa.gov.it` and
`agenziaentrate.gov.it`, so the build records the schema version from the XSD
itself and checks the SHA-256 above. A schema upgrade is an explicit change
with a new manifest entry and regenerated tables (ADR 0002), never a silent
re-fetch.

## Licensing and attribution

The schemas are published by the Agenzia delle Entrate as part of the official
FatturaPA technical specifications. They are redistributed here verbatim with
attribution for offline validation and differential testing; the full
redistribution review required by PLAN §10 R5 is tracked by E3.1. Do not edit
these files: a changed schema must arrive with a new CSV/checksum entry.
