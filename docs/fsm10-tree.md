# FSM10 simplified invoice — verified schema tree

**Verified against:** `Schema VFSM10` v1.0.2, vendored at
`crates/fattura-core/data/xsd/Schema_VFSM10v_1.0.2.xsd`
(SHA-256 `1640503a126507a4834ad730eb0b5d570585f964e52f1088ffc67cc4bfe095f9`,
23,759 bytes, source URL and date in
[`SOURCES.md`](../crates/fattura-core/data/xsd/SOURCES.md)).

**Research inputs:** `P1 §5.1`, `P1 §6.1`, `P1 §7`, `P1 §11` item 3; `P2 §2.2`,
`P2 §3.2`. This document resolves every `[?]` marker in `P1 §6.1` from the
schema itself, so the FSM10 model does not inherit assumptions from the
ordinary FPA12/FPR12 tree.

The simplified invoice is a **separate schema**, not a subset of ordinary
FatturaPA:

* root `FatturaElettronicaSemplificata` (the ordinary root is
  `FatturaElettronica`);
* namespace `http://ivaservizi.agenziaentrate.gov.it/docs/xsd/fatture/v1.0`
  (ordinary: `.../v1.2`);
* `@versione` is `FormatoTrasmissioneType`, restricted to `FSM10` (length 5,
  single enumeration); `@SistemaEmittente` is optional `String10Type`;
* `ds:Signature` is optional after the bodies, as in the ordinary schema.

Validating an FSM10 document against the ordinary schema or vice versa must be
reported as a cross-format error (`ModelError::FormatMismatch`), not as a
generic parse failure.

## Verified tree (v1.0.2)

Cardinality `min..max`; `min` defaults to `1`, `max` to `1`. Child order is the
XSD sequence order.

```
FatturaElettronicaSemplificata                     (root; @versione=FSM10, @SistemaEmittente?)
├─ FatturaElettronicaHeader                        1..1
│  ├─ DatiTrasmissione                             1..1
│  │  ├─ IdTrasmittente                            1..1  (IdFiscaleType)
│  │  ├─ ProgressivoInvio                          1..1  String10Type
│  │  ├─ FormatoTrasmissione                       1..1  only FSM10
│  │  ├─ CodiceDestinatario                        1..1  [A-Z0-9]{7}
│  │  └─ PECDestinatario                           0..1  EmailType
│  ├─ CedentePrestatore                            1..1
│  │  ├─ IdFiscaleIVA                              1..1  (IdFiscaleType)
│  │  ├─ CodiceFiscale                             0..1
│  │  ├─ choice: Denominazione 1..1 | Nome 1..1 + Cognome 1..1
│  │  ├─ Sede                                      1..1  IndirizzoType
│  │  ├─ StabileOrganizzazione                     0..1  IndirizzoType
│  │  ├─ RappresentanteFiscale                     0..1  IdFiscaleIVA 1..1 + choice
│  │  ├─ IscrizioneREA                             0..1
│  │  └─ RegimeFiscale                             1..1
│  ├─ CessionarioCommittente                       1..1
│  │  ├─ IdentificativiFiscali                     1..1
│  │  │  ├─ IdFiscaleIVA                           0..1
│  │  │  └─ CodiceFiscale                          0..1
│  │  └─ AltriDatiIdentificativi                   0..1
│  │     ├─ choice: Denominazione 1..1 | Nome 1..1 + Cognome 1..1
│  │     ├─ Sede                                   1..1  IndirizzoType
│  │     ├─ StabileOrganizzazione                  0..1  IndirizzoType
│  │     └─ RappresentanteFiscale                  0..1  IdFiscaleIVA + choice
│  └─ SoggettoEmittente                            0..1  CC | TZ
├─ FatturaElettronicaBody                          1..unbounded
│  ├─ DatiGenerali                                 1..1
│  │  ├─ DatiGeneraliDocumento                     1..1
│  │  │  ├─ TipoDocumento                          1..1  TD07 | TD08 | TD09
│  │  │  ├─ Divisa                                 1..1  [A-Z]{3}
│  │  │  ├─ Data                                    1..1  xs:date, >= 1970-01-01
│  │  │  ├─ Numero                                  1..1  String20Type
│  │  │  └─ BolloVirtuale                           0..1  SI
│  │  └─ DatiFatturaRettificata                    0..1
│  │     ├─ NumeroFR                               1..1  String20Type
│  │     ├─ DataFR                                 1..1  xs:date, >= 1970-01-01
│  │     └─ ElementiRettificati                    1..1  String1000LatinType
│  ├─ DatiBeniServizi                              1..unbounded
│  │  ├─ Descrizione                               1..1  String1000LatinType
│  │  ├─ Importo                                   1..1  Amount2DecimalType
│  │  ├─ DatiIVA                                   1..1
│  │  │  ├─ Imposta                                0..1  Amount2DecimalType
│  │  │  └─ Aliquota                               0..1  RateType
│  │  ├─ Natura                                    0..1  FSM subset (below)
│  │  └─ RiferimentoNormativo                      0..1  String100LatinType
│  └─ Allegati                                     0..unbounded
│     ├─ NomeAttachment                            1..1
│     ├─ AlgoritmoCompressione                     0..1
│     ├─ FormatoAttachment                         0..1
│     ├─ DescrizioneAttachment                     0..1
│     └─ Attachment                                1..1  xs:base64Binary
└─ ds:Signature                                    0..1
```

Shared complex types with identical definitions are reused by the model:
`IdFiscaleType`, `IndirizzoType`, `IscrizioneREAType` and `AllegatiType`.
Everything whose shape differs from the ordinary schema has a dedicated FSM10
struct in `crates/fattura-core/src/model/semplificata.rs`.

## Resolution of the `[?]` markers in `P1 §6.1`

| `P1 §6.1` item | Verified answer (`Schema VFSM10` v1.0.2) |
| --- | --- |
| `RappresentanteFiscale` (header) | **Absent** as a header child. It exists only inside `CedentePrestatore` (`0..1`) and `AltriDatiIdentificativi` (`0..1`), each with `IdFiscaleIVA` + name choice. |
| `TerzoIntermediarioOSoggettoEmittente` | **Absent**. |
| `ContattiTrasmittente` | **Absent**; `DatiTrasmissione` has only `IdTrasmittente`, `ProgressivoInvio`, `FormatoTrasmissione`, `CodiceDestinatario`, `PECDestinatario`. |
| `DatiPagamento` | **Absent**. |
| `DatiVeicoli` | **Absent**. |
| `DatiTrasporto` | **Absent**. |
| `DatiOrdineAcquisto` / `DatiContratto` / `DatiConvenzione` / `DatiRicezione` / `DatiFattureCollegate` | **All absent**. `DatiGenerali` contains only `DatiGeneraliDocumento` and `DatiFatturaRettificata`. |
| `DatiDDT` | **Absent**. |
| `FatturaPrincipale` | **Absent**. |
| `Allegati` | **Present**, directly under `FatturaElettronicaBody`, `0..unbounded`. |
| `BolloVirtuale` position | **Directly under `DatiGeneraliDocumento`**, `0..1`, value `SI`; there is no `DatiBollo` wrapper and no `ImportoBollo`. |
| `Natura` subset | `N1`, `N2`, `N2.1`, `N2.2`, `N3`, `N3.1`, `N3.2`, `N3.3`, `N3.4`, `N3.5`, `N3.6`, `N4`, `N5`. No `N6.x`, no `N7`. |
| `TipoDocumento` | `TD07`, `TD08`, `TD09` only. |
| `CodiceDestinatario` | `[A-Z0-9]{7}` (seven characters, no six-character form). |
| `RegimeFiscale` | `RF01`, `RF02`, `RF04`–`RF20` (19 values; `RF03` is absent). |
| 00460 amount cap | Not a schema facet; belongs to E5.7 (`P3 §2.4`, threshold/derogation still `[?]` in the research). |

## Additional verified differences from the ordinary tree

These are also enforced by the model shape so a mixed document cannot silently
occupy an ordinary field:

* `CedentePrestatore` has **no** `DatiAnagrafici`/`Anagrafica` wrapper: the
  identity fields (`IdFiscaleIVA`, `CodiceFiscale`, name choice) are direct
  children. `RegimeFiscale` is a direct child of `CedentePrestatore`, not of
  `DatiAnagrafici`.
* `CessionarioCommittente` always has `IdentificativiFiscali` (both children
  optional) and optionally `AltriDatiIdentificativi`, where the address lives.
  There is no direct `Sede` or `DatiAnagrafici`.
* `DatiGeneraliDocumento` stops after `BolloVirtuale`: there are no
  `DatiRitenuta`, `DatiBollo`, `DatiCassaPrevidenziale`, `ScontoMaggiorazione`,
  `ImportoTotaleDocumento`, `Arrotondamento`, `Causale` or `Art73` blocks.
* `DatiBeniServizi` is a **repeating block** (`1..unbounded`) with
  `Descrizione`, `Importo`, `DatiIVA` (`Imposta` and `Aliquota`, each optional),
  optional `Natura` and optional `RiferimentoNormativo`. It is not the ordinary
  "lines + VAT summary" container.
* `Semplificata` has no `DatiSAL` and no `DatiFatturaRettificata` equivalent in
  ordinary FatturaPA; `DatiFatturaRettificata` is FSM10-only.
* Leaf simple types that the model parses are the same names and facets for the
  reused leaves (`Amount2DecimalType`, `RateType` max 100.00,
  `DataFatturaType` min 1970-01-01, `CAPType`, `ProvinciaType`, `NazioneType`).
  Full facet enforcement lives in E3.3.

## Tests and code

* Model: `crates/fattura-core/src/model/semplificata.rs`
* Parser: `parse_semplificata` and `parse_any` in
  `crates/fattura-core/src/model/parse.rs`; an ordinary root passed to the
  simplified parser (or vice versa) returns `ModelError::FormatMismatch`.
* Fixtures and README: `crates/fattura-core/tests/data/fsm10/`. The fixtures
  qualify only the root via a `p:` prefix: the XSD omits `elementFormDefault`,
  so local children are unqualified (`P1 §5.1`). `minimal.xml` and `lotto.xml`
  validate against the vendored 1.0.2 schema with `xmllint`; `complete.xml`
  deliberately exercises both arms of every `choice` and carries an unknown
  element plus a signature stub, so its XSD errors are expected until E3.4.
* Integration tests: `crates/fattura-core/tests/fsm10.rs`
