# Lotto semantics and rule scoping

A *lotto* is a single invoice file containing one or more
`FatturaElettronicaBody` elements (`1..unbounded`). The shared
`FatturaElettronicaHeader` applies to every body. Processing only the first
body is the most common implementation defect (`P3 §4.7`), so the model keeps
every body in document order and every body-scoped finding is addressed by its
1-based body index (`P1 §6`, `PLAN §4`).

## Model and paths

* `Document::bodies` and `SemplificataDocument::bodies` preserve document
  order. Position `0` in the list is body `1` in paths (`Body[1]`).
* `rules::scope::LottoDocument::body_contexts` yields a
  `rules::scope::BodyContext` per body with its 1-based index and typed body.
  `BodyContext::path` builds `Body[n]`; `child_path` and `indexed_path` append
  children. `ElementPath::for_body` and `ElementPath::body_index` are the
  lower-level primitives.
* Header and body elements are never merged: a header-scoped finding has the
  `Header/...` or `File/...` prefix, while a body-scoped finding starts at
  `Body[n]`. Therefore a failure in body 2 cannot hide or overwrite a finding
  in body 3.

## Rule scoping

The classification below covers the offline controls (`P3 §2`–§3). It is
recorded in the rustdoc of `rules::scope::RuleScope`; new rules must declare
which scope they belong to and cite their official code.

| Scope | Rule / control area | Rationale |
| --- | --- | --- |
| **File** (once) | `00001` file name, `00003` size, `00106` empty/corrupt file, `00200` schema, `00103` signature presence, `E8` signature checks | File and signature are properties of the whole artifact (`P1 §9`, `P1 §10`). |
| **File** (once) | `00313` `XXXXXXX` recipient, `00330` disallowed PEC, `00426` PEC/code coherence, `00427` recipient-code length, `00428` version/format coherence | These read the shared `FatturaElettronicaHeader` and the root `@versione`. The header checks run once per file. |
| **File** (once) | `00409` duplicate invoice **within the batch** | Compares the key of every body against every other body in the same file (`P3 §3.12`); the pairs span bodies. |
| **Body** (per body) | `00400`/`00401`, `00403`, `00411`, `00413`–`00415`, `00417`–`00425`, `00429`/`00430`, `00437`/`00438`, `00443`–`00445`, `00460`, `00471`–`00476` | `Data`, arithmetic, `DatiRiepilogo` coverage/matching, `TipoDocumento` matrix and line/fund checks are confined to one `FatturaElettronicaBody` (`P3 §3.1`–§3.11). Data from the header is read-only context. |
| **Not checked** | `00404` historical duplicate, `003xx` registries, `00002` duplicate file name | Require SdI/registry state (`P3 §7`, `PLAN §5.2`); disclosed in `not_checked`. |

`00419`–`00444` are body-scoped: the sets of VAT rates, natures, lines and
`DatiRiepilogo` blocks are collected from the same body only. `00409` is the
deliberate cross-body exception: it compares bodies of the same lotto and emits
findings on the later body (or both, depending on the final ruleset), with the
paths keeping the two body indices distinct.

## Report summary

When the report builder is given the body count
(`ReportBuilder::set_body_count`), `Report::lotto` exposes:

* `bodies` — total body count;
* `per_body` — one `{index, findings}` entry per body, including zero counts;
* `file_findings` — findings whose path is outside any known body (file- and
  header-scoped rules, unindexed `Body`, or an out-of-range `Body[n]`).

This is an additive optional field within report schema version `1`; reports
built without a body count keep the previous JSON shape (see
[`release-policy.md`](release-policy.md)).

## Fixtures

Synthetic three-body fixtures for both formats live in
`crates/fattura-core/tests/data/model/fpa03_lotto.xml`,
`fpr03_lotto.xml` and `tests/data/fsm10/lotto_three_bodies.xml`. They model
the shape of the official `FPA03`/`FPR03` examples without vendoring them
(official corpus provenance is E3.1).

## References

* `P1 §6` — complete element tree and `1..unbounded` bodies.
* `P1 §9.3` — file-level controls are on the whole lotto file.
* `P3 §3.1`–§3.12 — per-body control pseudocode and the `00409` comparison
  scope.
* `P3 §4.7` — multi-body processing defect.
