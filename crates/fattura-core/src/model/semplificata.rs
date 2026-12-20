//! Typed nodes of the FSM10 simplified invoice tree.
//!
//! The simplified invoice is a **separate schema** (`Schema VFSM10` v1.0.2,
//! namespace `http://ivaservizi.agenziaentrate.gov.it/docs/xsd/fatture/v1.0`,
//! root `FatturaElettronicaSemplificata`, `@versione="FSM10"`). It shares the
//! conceptual structure of the ordinary invoice but not the tree: several
//! wrappers are absent, `BolloVirtuale` sits directly under
//! `DatiGeneraliDocumento`, `DatiBeniServizi` is a repeating block
//! (`1..unbounded`) and `CessionarioCommittente` splits identity into
//! `IdentificativiFiscali` and `AltriDatiIdentificativi` (`P1 §6.1`; verified
//! against `Schema VFSM10` v1.0.2, see `docs/fsm10-tree.md`).
//!
//! Every field is `Option` for the same reason as in the ordinary model: an
//! invalid document still produces a model and the schema layer (E3.4) reports
//! requiredness, order and cardinality. The leaf types shared verbatim with the
//! ordinary schema — [`IdFiscale`], [`Indirizzo`], [`IscrizioneRea`] and
//! [`Allegati`] — are reused; everything whose shape differs has its own type
//! here so the two formats can never be validated against each other by
//! accident.
//!
//! | XML parent | Struct | Cardinality |
//! | --- | --- | --- |
//! | `FatturaElettronicaSemplificata` | [`SemplificataDocument`] | root |
//! | `FatturaElettronicaHeader` | [`SemplificataHeader`] | 1..1 |
//! | `DatiTrasmissione` | [`SemplificataDatiTrasmissione`] | 1..1 |
//! | `IdTrasmittente`, `IdFiscaleIVA` | [`IdFiscale`] | 1..1 / 0..1 by context |
//! | `CedentePrestatore` | [`SemplificataCedentePrestatore`] | 1..1 |
//! | `RappresentanteFiscale` | [`SemplificataRappresentanteFiscale`] | 0..1 |
//! | `CessionarioCommittente` | [`SemplificataCessionarioCommittente`] | 1..1 |
//! | `IdentificativiFiscali` | [`SemplificataIdentificativiFiscali`] | 1..1 |
//! | `AltriDatiIdentificativi` | [`SemplificataAltriDatiIdentificativi`] | 0..1 |
//! | `Sede`, `StabileOrganizzazione` | [`Indirizzo`] | 1..1 / 0..1 by context |
//! | `IscrizioneREA` | [`IscrizioneRea`] | 0..1 |
//! | `FatturaElettronicaBody` | [`SemplificataBody`] | 1..unbounded |
//! | `DatiGenerali` | [`SemplificataDatiGenerali`] | 1..1 |
//! | `DatiGeneraliDocumento` | [`SemplificataDatiGeneraliDocumento`] | 1..1 |
//! | `DatiFatturaRettificata` | [`SemplificataDatiFatturaRettificata`] | 0..1 |
//! | `DatiBeniServizi` | [`SemplificataDatiBeniServizi`] | 1..unbounded |
//! | `DatiIVA` | [`SemplificataDatiIva`] | 1..1 |
//! | `Allegati` | [`Allegati`] | 0..unbounded (shared with FPA12/FPR12) |
//!
//! # Stability
//!
//! Internal crate API until E9.1.

use crate::num::{Amount, Rate};

use super::date::CivilDate;
use super::structs::{Allegati, IdFiscale, Indirizzo, IscrizioneRea};
use super::types::{List, Text, UnknownElement};

/// `FatturaElettronicaSemplificata`: the simplified invoice root and its
/// attributes.
///
/// `Schema VFSM10` v1.0.2 declares `@versione` (`FormatoTrasmissioneType`, only
/// `FSM10`) and `@SistemaEmittente` (`String10Type`, optional), plus the
/// optional `ds:Signature` subtree after the bodies (`P1 §5.1`, `P1 §6.1`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SemplificataDocument<'a> {
    /// `@versione` (`1..1`): `FSM10` for this schema.
    pub versione: Option<Text<'a>>,
    /// `@SistemaEmittente` (`0..1`).
    pub sistema_emittente: Option<Text<'a>>,
    /// `FatturaElettronicaHeader` (`1..1`).
    pub header: Option<SemplificataHeader<'a>>,
    /// `FatturaElettronicaBody` (`1..unbounded`); order preserved.
    pub bodies: List<SemplificataBody<'a>>,
    /// `ds:Signature` is present (`0..1`).
    pub signature: bool,
    /// Elements outside the FSM10 tree for their position, in document order.
    pub unknown: List<UnknownElement<'a>>,
}

/// `FatturaElettronicaHeaderType` in the simplified schema.
///
/// Unlike FPA12/FPR12 it has no `RappresentanteFiscale` and no
/// `TerzoIntermediarioOSoggettoEmittente`; the only optional child is
/// `SoggettoEmittente` (`P1 §6.1`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SemplificataHeader<'a> {
    /// `DatiTrasmissione` (`1..1`).
    pub dati_trasmissione: Option<SemplificataDatiTrasmissione<'a>>,
    /// `CedentePrestatore` (`1..1`).
    pub cedente_prestatore: Option<SemplificataCedentePrestatore<'a>>,
    /// `CessionarioCommittente` (`1..1`).
    pub cessionario_committente: Option<SemplificataCessionarioCommittente<'a>>,
    /// `SoggettoEmittente` (`0..1`): `CC` or `TZ`.
    pub soggetto_emittente: Option<Text<'a>>,
}

/// `DatiTrasmissioneType` in the simplified schema.
///
/// `ContattiTrasmittente` is not part of FSM10 (`P1 §6.1`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SemplificataDatiTrasmissione<'a> {
    /// `IdTrasmittente` (`1..1`).
    pub id_trasmittente: Option<IdFiscale<'a>>,
    /// `ProgressivoInvio` (`1..1`).
    pub progressivo_invio: Option<Text<'a>>,
    /// `FormatoTrasmissione` (`1..1`): only `FSM10`.
    pub formato_trasmissione: Option<Text<'a>>,
    /// `CodiceDestinatario` (`1..1`, seven `[A-Z0-9]` characters).
    pub codice_destinatario: Option<Text<'a>>,
    /// `PECDestinatario` (`0..1`).
    pub pec_destinatario: Option<Text<'a>>,
}

/// `CedentePrestatoreType` in the simplified schema.
///
/// The identity fields are direct children of `CedentePrestatore` (there is no
/// `DatiAnagrafici` or `Anagrafica` wrapper in FSM10): `IdFiscaleIVA`,
/// `CodiceFiscale` (optional), then the `Denominazione` / `Nome`+`Cognome`
/// choice, followed by `Sede`, `StabileOrganizzazione`,
/// `RappresentanteFiscale`, `IscrizioneREA` and `RegimeFiscale` (`P1 §6.1`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SemplificataCedentePrestatore<'a> {
    /// `IdFiscaleIVA` (`1..1`).
    pub id_fiscale_iva: Option<IdFiscale<'a>>,
    /// `CodiceFiscale` (`0..1`).
    pub codice_fiscale: Option<Text<'a>>,
    /// `Denominazione` (`0..1`; alternative to `Nome` + `Cognome`).
    pub denominazione: Option<Text<'a>>,
    /// `Nome` (`0..1`; requires `Cognome`).
    pub nome: Option<Text<'a>>,
    /// `Cognome` (`0..1`; requires `Nome`).
    pub cognome: Option<Text<'a>>,
    /// `Sede` (`1..1`).
    pub sede: Option<Indirizzo<'a>>,
    /// `StabileOrganizzazione` (`0..1`).
    pub stabile_organizzazione: Option<Indirizzo<'a>>,
    /// `RappresentanteFiscale` (`0..1`).
    pub rappresentante_fiscale: Option<SemplificataRappresentanteFiscale<'a>>,
    /// `IscrizioneREA` (`0..1`).
    pub iscrizione_rea: Option<IscrizioneRea<'a>>,
    /// `RegimeFiscale` (`1..1`).
    pub regime_fiscale: Option<Text<'a>>,
}

/// `RappresentanteFiscaleType` in the simplified schema.
///
/// `IdFiscaleIVA` followed by the `Denominazione` / `Nome`+`Cognome` choice
/// (`Schema VFSM10` v1.0.2, used by both seller and buyer).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SemplificataRappresentanteFiscale<'a> {
    /// `IdFiscaleIVA` (`1..1`).
    pub id_fiscale_iva: Option<IdFiscale<'a>>,
    /// `Denominazione` (`0..1`; alternative to `Nome` + `Cognome`).
    pub denominazione: Option<Text<'a>>,
    /// `Nome` (`0..1`; requires `Cognome`).
    pub nome: Option<Text<'a>>,
    /// `Cognome` (`0..1`; requires `Nome`).
    pub cognome: Option<Text<'a>>,
}

/// `CessionarioCommittenteType` in the simplified schema.
///
/// Unlike the ordinary schema, identity is split into `IdentificativiFiscali`
/// (required) and `AltriDatiIdentificativi` (optional), and the address lives
/// inside the latter (`P1 §6.1`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SemplificataCessionarioCommittente<'a> {
    /// `IdentificativiFiscali` (`1..1`).
    pub identificativi_fiscali: Option<SemplificataIdentificativiFiscali<'a>>,
    /// `AltriDatiIdentificativi` (`0..1`).
    pub altri_dati_identificativi: Option<SemplificataAltriDatiIdentificativi<'a>>,
}

/// `IdentificativiFiscaliType` of the simplified buyer.
///
/// Both children are optional in the XSD (`0..1` each), mirroring the ordinary
/// buyer where either the VAT number or the tax code may identify the party
/// (`Schema VFSM10` v1.0.2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SemplificataIdentificativiFiscali<'a> {
    /// `IdFiscaleIVA` (`0..1`).
    pub id_fiscale_iva: Option<IdFiscale<'a>>,
    /// `CodiceFiscale` (`0..1`).
    pub codice_fiscale: Option<Text<'a>>,
}

/// `AltriDatiIdentificativiType` of the simplified buyer.
///
/// `Denominazione` / `Nome`+`Cognome`, then `Sede` (`1..1`),
/// `StabileOrganizzazione` (`0..1`) and `RappresentanteFiscale` (`0..1`)
/// (`Schema VFSM10` v1.0.2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SemplificataAltriDatiIdentificativi<'a> {
    /// `Denominazione` (`0..1`; alternative to `Nome` + `Cognome`).
    pub denominazione: Option<Text<'a>>,
    /// `Nome` (`0..1`; requires `Cognome`).
    pub nome: Option<Text<'a>>,
    /// `Cognome` (`0..1`; requires `Nome`).
    pub cognome: Option<Text<'a>>,
    /// `Sede` (`1..1`).
    pub sede: Option<Indirizzo<'a>>,
    /// `StabileOrganizzazione` (`0..1`).
    pub stabile_organizzazione: Option<Indirizzo<'a>>,
    /// `RappresentanteFiscale` (`0..1`).
    pub rappresentante_fiscale: Option<SemplificataRappresentanteFiscale<'a>>,
}

/// `FatturaElettronicaBodyType` in the simplified schema.
///
/// `DatiBeniServizi` repeats (`1..unbounded`) and each occurrence is one
/// description/amount/VAT block, not a line list plus VAT summary; there is no
/// `DatiVeicoli` and no `DatiPagamento` (`P1 §6.1`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SemplificataBody<'a> {
    /// `DatiGenerali` (`1..1`).
    pub dati_generali: Option<SemplificataDatiGenerali<'a>>,
    /// `DatiBeniServizi` (`1..unbounded`); order preserved.
    pub dati_beni_servizi: List<SemplificataDatiBeniServizi<'a>>,
    /// `Allegati` (`0..unbounded`).
    pub allegati: List<Allegati<'a>>,
}

/// `DatiGeneraliType` in the simplified schema.
///
/// There are no correlated documents, SAL, DDT, transport or main-invoice
/// blocks; only `DatiGeneraliDocumento` and the optional
/// `DatiFatturaRettificata` (`P1 §6.1`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SemplificataDatiGenerali<'a> {
    /// `DatiGeneraliDocumento` (`1..1`).
    pub dati_generali_documento: Option<SemplificataDatiGeneraliDocumento<'a>>,
    /// `DatiFatturaRettificata` (`0..1`).
    pub dati_fattura_rettificata: Option<SemplificataDatiFatturaRettificata<'a>>,
}

/// `DatiGeneraliDocumentoType` in the simplified schema.
///
/// The sequence stops after `Numero` with the optional `BolloVirtuale`. There
/// is no `DatiBollo` wrapper and no `ImportoBollo`, and none of the ordinary
/// withholding, fund, discount, total, rounding or `Causale` blocks (`P1 §6.1`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SemplificataDatiGeneraliDocumento<'a> {
    /// `TipoDocumento` (`1..1`): `TD07`, `TD08` or `TD09`.
    pub tipo_documento: Option<Text<'a>>,
    /// `Divisa` (`1..1`).
    pub divisa: Option<Text<'a>>,
    /// `Data` (`1..1`, `xs:date`).
    pub data: Option<CivilDate>,
    /// `Numero` (`1..1`).
    pub numero: Option<Text<'a>>,
    /// `BolloVirtuale` (`0..1`): only `SI`.
    pub bollo_virtuale: Option<Text<'a>>,
}

/// `DatiFatturaRettificataType`: the corrected-invoice block.
///
/// `NumeroFR`, `DataFR` and `ElementiRettificati` (`Schema VFSM10` v1.0.2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SemplificataDatiFatturaRettificata<'a> {
    /// `NumeroFR` (`1..1`).
    pub numero_fr: Option<Text<'a>>,
    /// `DataFR` (`1..1`, `xs:date`).
    pub data_fr: Option<CivilDate>,
    /// `ElementiRettificati` (`1..1`).
    pub elementi_rettificati: Option<Text<'a>>,
}

/// `DatiBeniServiziType` in the simplified schema.
///
/// One description with its taxable amount, VAT data, optional `Natura` and
/// optional legal reference (`Schema VFSM10` v1.0.2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SemplificataDatiBeniServizi<'a> {
    /// `Descrizione` (`1..1`).
    pub descrizione: Option<Text<'a>>,
    /// `Importo` (`1..1`, `Amount2DecimalType`).
    pub importo: Option<Amount>,
    /// `DatiIVA` (`1..1`).
    pub dati_iva: Option<SemplificataDatiIva>,
    /// `Natura` (`0..1`): the FSM10 subset of `NaturaType`.
    pub natura: Option<Text<'a>>,
    /// `RiferimentoNormativo` (`0..1`).
    pub riferimento_normativo: Option<Text<'a>>,
}

/// `DatiIVAType` in the simplified schema.
///
/// Both `Imposta` and `Aliquota` are optional in the XSD (`0..1` each);
/// requiredness for the VAT-free cases is an L3 concern (`P1 §6.1`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SemplificataDatiIva {
    /// `Imposta` (`0..1`, `Amount2DecimalType`).
    pub imposta: Option<Amount>,
    /// `Aliquota` (`0..1`, `RateType`).
    pub aliquota: Option<Rate>,
}
