# FSM10 typed-model fixtures

Synthetic fixtures authored for E2.3 on 2026-12-20 from the vendored official
`Schema VFSM10` v1.0.2 (see `docs/fsm10-tree.md` and
`crates/fattura-core/data/xsd/SOURCES.md`). They are not official AdE files.

The root uses the `p` prefix (`<p:FatturaElettronicaSemplificata ...>`) and
children are unprefixed: the official XSD declares `targetNamespace` without
`elementFormDefault="qualified"`, so local elements are unqualified, as
documented in `P1 §5.1`. Putting the target namespace on a default `xmlns`
would qualify the children and make the file fail the XSD even though the
namespace-agnostic model would parse it.

* `minimal.xml` — one body with only the required FSM10 elements: transmission,
  seller, buyer (`IdentificativiFiscali` + `AltriDatiIdentificativi`), document
  header and one `DatiBeniServizi` block.
* `complete.xml` — every element of the FSM10 schema at least once, including
  both `Denominazione` and `Nome`/`Cognome` in the containers where the XSD
  offers a choice (so every parser arm is exercised; the choice itself is
  enforced by E3.4), `BolloVirtuale` directly under `DatiGeneraliDocumento`,
  `DatiFatturaRettificata`, two repeating `DatiBeniServizi` blocks of different
  shapes, an attachment, an unknown element and a `ds:Signature` subtree.
* `lotto.xml` — two `FatturaElettronicaBody` elements with different document
  numbers and `DatiBeniServizi` counts, for order and per-body scoping.
* `lotto_three_bodies.xml` — three `FatturaElettronicaBody` elements with
  `DatiBeniServizi` counts 1, 2 and 3, for the E2.4 multi-body contract.
* `unknown_everywhere.xml` — one unknown child in each FSM10 container, to prove
  it is retained with offset/depth and skipped rather than guessed.

Do not edit these files to fit an implementation: a fixture change is a contract
decision and must be reviewed with the test that consumes it.
