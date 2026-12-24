//! Streaming builder for the typed model.
//!
//! The parser reuses the E2.1 [`Reader`] and consumes events in one pass. It
//! never builds a DOM: each `parse_*` function reads exactly its element's
//! children and returns a typed struct. Element order is preserved because
//! repeated children are appended in document order; the 1-based index used by
//! findings is therefore the element's position in the [`List`](super::List).
//!
//! Matching is on local names, namespace-agnostic, matching the reader
//! (`P1 §5.1`). Elements the FPA12/FPR12 tree does not define at that position
//! are recorded in [`Document::unknown`](super::Document::unknown) and skipped;
//! they are not interpreted.
//!
//! Encoding is detected and validated by [`crate::xml::decode`] before reading:
//! UTF-8 stays borrowed, while UTF-16 and windows-1252 are decoded into owned
//! text so the returned model never borrows a temporary buffer.
//!
//! Text leaves are borrowed (`Cow::Borrowed`) unless they arrive in several runs,
//! an entity reference forces a decoded copy, a `normalizedString`/`TitoloType`
//! value contains XML whitespace that changes, or the input was transcoded.
//! `normalizedString` leaves replace `\t`, `\n`, `\r` with a space without
//! trimming; `TitoloType` collapses (`P1 §7.3` item 5). Numeric and date leaves
//! are never trimmed and are converted here; a lexical failure yields `None`
//! and is reported by the schema layer.

use std::borrow::Cow;
use std::marker::PhantomData;

use crate::num::{Amount, Rate};
use crate::xml::{Element, EntityRef, Event, Limits, Reader, RootKind, decode};

use super::date::CivilDate;
use super::error::ModelError;
use super::semplificata::{
    SemplificataAltriDatiIdentificativi, SemplificataBody, SemplificataCedentePrestatore,
    SemplificataCessionarioCommittente, SemplificataDatiBeniServizi,
    SemplificataDatiFatturaRettificata, SemplificataDatiGenerali,
    SemplificataDatiGeneraliDocumento, SemplificataDatiIva, SemplificataDatiTrasmissione,
    SemplificataDocument, SemplificataHeader, SemplificataIdentificativiFiscali,
    SemplificataRappresentanteFiscale,
};
use super::structs::{
    Allegati, AltriDatiGestionali, Anagrafica, Body, CedentePrestatore, CessionarioCommittente,
    CodiceArticolo, Contatti, DatiAnagrafici, DatiAnagraficiVettore, DatiBeniServizi, DatiBollo,
    DatiCassaPrevidenziale, DatiDdt, DatiDocumentiCorrelati, DatiGenerali, DatiGeneraliDocumento,
    DatiPagamento, DatiRiepilogo, DatiRitenuta, DatiSal, DatiTrasmissione, DatiTrasporto,
    DatiVeicoli, DettaglioLinee, DettaglioPagamento, Document, FatturaPrincipale, Header,
    IdFiscale, Indirizzo, IscrizioneRea, RappresentanteFiscale, RappresentanteFiscaleCessionario,
    ScontoMaggiorazione, TerzoIntermediario,
};
use super::types::{List, Text, UnknownElement};

/// Either invoice format, as selected by its root element.
///
/// Both variants hold a full borrowed model and are returned by value on the
/// hot path; boxing the larger one would add a heap allocation to every parsed
/// invoice, so the enum keeps them inline like [`Document`] itself.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParsedDocument<'a> {
    /// An ordinary `FatturaElettronica` (FPA12/FPR12) document.
    Ordinaria(Document<'a>),
    /// A simplified `FatturaElettronicaSemplificata` (FSM10) document.
    Semplificata(SemplificataDocument<'a>),
}

/// Converts one reader text chunk into a borrowed leaf.
///
/// The caller has already validated UTF-8 in [`crate::xml::decode`]; this
/// function is still fallible so the private parser cannot silently accept
/// malformed bytes.
fn borrowed_chunk(bytes: &[u8]) -> Result<Text<'_>, ModelError> {
    core::str::from_utf8(bytes)
        .map(Cow::Borrowed)
        .map_err(|_| ModelError::InvalidUtf8)
}

/// Converts one reader text chunk into an owned leaf.
///
/// Used when UTF-16 or windows-1252 input was decoded into a temporary buffer
/// that does not outlive the returned model.
fn owned_chunk<'out>(bytes: &[u8]) -> Result<Text<'out>, ModelError> {
    core::str::from_utf8(bytes)
        .map(|value| Cow::Owned(value.to_owned()))
        .map_err(|_| ModelError::InvalidUtf8)
}

/// Builds the typed model from a complete ordinary (FPA12/FPR12) invoice.
///
/// The parser reads until the root element closes. The returned [`Document`]
/// borrows from `input`; only decoded entity references and the input-independent
/// parts of the report allocate.
///
/// # Errors
///
/// Returns [`ModelError`] when the XML is not well-formed, the root is not
/// `FatturaElettronica`, the input ends inside an element, or a text leaf is not
/// valid UTF-8. A `FatturaElettronicaSemplificata` root is reported as
/// [`ModelError::FormatMismatch`]. Lexically invalid numeric or date values do
/// not fail the parse; they become `None` so the schema layer can report every
/// occurrence.
pub fn parse(input: &[u8]) -> Result<Document<'_>, ModelError> {
    let decoded = decode(input).map_err(ModelError::Encoding)?;
    match decoded.into_bytes() {
        Cow::Borrowed(bytes) => {
            let mut parser = Parser::new(Reader::new(bytes, Limits::default()), borrowed_chunk);
            parser.parse_document()
        }
        Cow::Owned(bytes) => {
            let mut parser: Parser<'_, '_> =
                Parser::new(Reader::new(&bytes, Limits::default()), owned_chunk);
            let document: Document<'_> = parser.parse_document()?;
            Ok(document)
        }
    }
}

/// Builds the typed model from a simplified (FSM10) invoice.
///
/// The returned [`SemplificataDocument`] has the FSM10 tree of `P1 §6.1`; the
/// parser never falls back to the ordinary `Document`.
///
/// # Errors
///
/// Returns [`ModelError`] when the XML is not well-formed, the root is not
/// `FatturaElettronicaSemplificata`, the input ends inside an element, or a
/// text leaf is not valid UTF-8. A `FatturaElettronica` root is reported as
/// [`ModelError::FormatMismatch`].
pub fn parse_semplificata(input: &[u8]) -> Result<SemplificataDocument<'_>, ModelError> {
    let decoded = decode(input).map_err(ModelError::Encoding)?;
    match decoded.into_bytes() {
        Cow::Borrowed(bytes) => {
            let mut parser = Parser::new(Reader::new(bytes, Limits::default()), borrowed_chunk);
            parser.parse_semplificata_document()
        }
        Cow::Owned(bytes) => {
            let mut parser: Parser<'_, '_> =
                Parser::new(Reader::new(&bytes, Limits::default()), owned_chunk);
            let document: SemplificataDocument<'_> = parser.parse_semplificata_document()?;
            Ok(document)
        }
    }
}

/// Builds the typed model by dispatching on the root element.
///
/// `FatturaElettronica` yields [`ParsedDocument::Ordinaria`];
/// `FatturaElettronicaSemplificata` yields [`ParsedDocument::Semplificata`].
/// Any other root is [`ModelError::UnsupportedRoot`].
///
/// # Errors
///
/// Propagates the same lexical, structural and well-formedness failures as
/// [`parse`] and [`parse_semplificata`].
pub fn parse_any(input: &[u8]) -> Result<ParsedDocument<'_>, ModelError> {
    let decoded = decode(input).map_err(ModelError::Encoding)?;
    match decoded.into_bytes() {
        Cow::Borrowed(bytes) => {
            let mut parser = Parser::new(Reader::new(bytes, Limits::default()), borrowed_chunk);
            parser.parse_any_document()
        }
        Cow::Owned(bytes) => {
            let mut parser: Parser<'_, '_> =
                Parser::new(Reader::new(&bytes, Limits::default()), owned_chunk);
            let document: ParsedDocument<'_> = parser.parse_any_document()?;
            Ok(document)
        }
    }
}

/// One reader event with self-closing tags normalised to `Start` + `End`.
///
/// `quick-xml` distinguishes `<x/>` from `<x></x>`; the model does not. A
/// self-closing tag is reported as `Start` and makes the next call return
/// `End`, so every `parse_*` function has a single shape and a single set of
/// branches.
enum Node<'buf> {
    Start(Element<'buf>),
    End,
    Text(crate::xml::Text<'buf>),
    Entity(EntityRef<'buf>),
    /// End of input or a reader failure. The first error, if any, is stored in
    /// [`Parser::error`].
    Abort,
}

struct Parser<'buf, 'out> {
    reader: Reader<'buf>,
    synthetic_end: bool,
    unknown: List<UnknownElement>,
    error: Option<ModelError>,
    chunk: fn(&'buf [u8]) -> Result<Text<'out>, ModelError>,
    marker: PhantomData<&'out ()>,
}

impl<'buf, 'out> Parser<'buf, 'out> {
    fn new(reader: Reader<'buf>, chunk: fn(&'buf [u8]) -> Result<Text<'out>, ModelError>) -> Self {
        Self {
            reader,
            synthetic_end: false,
            unknown: List::new(),
            error: None,
            chunk,
            marker: PhantomData,
        }
    }

    /// Keeps the first fatal error; later failures cannot replace the cause.
    fn record_error(&mut self, error: ModelError) {
        if self.error.is_none() {
            self.error = Some(error);
        }
    }

    fn next_node(&mut self) -> Node<'buf> {
        if self.synthetic_end {
            self.synthetic_end = false;
            return Node::End;
        }
        let event = match self.reader.read_event() {
            Ok(event) => event,
            Err(error) => {
                self.record_error(ModelError::Xml(error));
                return Node::Abort;
            }
        };
        match event {
            Event::Start(element) => Node::Start(element),
            Event::Empty(element) => {
                self.synthetic_end = true;
                Node::Start(element)
            }
            Event::End(_) => Node::End,
            Event::Text(text) => Node::Text(text),
            Event::EntityRef(entity) => Node::Entity(entity),
            Event::Eof => Node::Abort,
        }
    }

    fn take_root(&mut self) -> Result<Element<'buf>, ModelError> {
        loop {
            match self.next_node() {
                Node::Start(element) => return Ok(element),
                Node::Abort => {
                    if let Some(error) = self.error.take() {
                        return Err(error);
                    }
                    return Err(ModelError::MissingRoot);
                }
                Node::End | Node::Text(_) | Node::Entity(_) => {}
            }
        }
    }

    fn parse_any_document(&mut self) -> Result<ParsedDocument<'out>, ModelError> {
        let root = self.take_root()?;
        match root.name().local() {
            b"FatturaElettronica" => self.finish_document(&root).map(ParsedDocument::Ordinaria),
            b"FatturaElettronicaSemplificata" => self
                .finish_semplificata(&root)
                .map(ParsedDocument::Semplificata),
            _ => Err(ModelError::UnsupportedRoot),
        }
    }

    fn parse_document(&mut self) -> Result<Document<'out>, ModelError> {
        let root = self.take_root()?;
        match root.name().local() {
            b"FatturaElettronica" => self.finish_document(&root),
            b"FatturaElettronicaSemplificata" => Err(ModelError::FormatMismatch {
                expected: RootKind::Invoice,
                found: RootKind::Simplified,
            }),
            _ => Err(ModelError::UnsupportedRoot),
        }
    }

    fn finish_document(&mut self, root: &Element<'buf>) -> Result<Document<'out>, ModelError> {
        let mut document = Document::default();
        let (versione, sistema_emittente) = read_root_attributes(root);
        document.versione = versione;
        document.sistema_emittente = sistema_emittente;
        self.children(|parser, child| parser.parse_root_child(&mut document, &child));
        document.unknown = core::mem::take(&mut self.unknown);
        if let Some(error) = self.error.take() {
            return Err(error);
        }
        Ok(document)
    }

    fn parse_semplificata_document(&mut self) -> Result<SemplificataDocument<'out>, ModelError> {
        let root = self.take_root()?;
        match root.name().local() {
            b"FatturaElettronicaSemplificata" => self.finish_semplificata(&root),
            b"FatturaElettronica" => Err(ModelError::FormatMismatch {
                expected: RootKind::Simplified,
                found: RootKind::Invoice,
            }),
            _ => Err(ModelError::UnsupportedRoot),
        }
    }

    fn finish_semplificata(
        &mut self,
        root: &Element<'buf>,
    ) -> Result<SemplificataDocument<'out>, ModelError> {
        let mut document = SemplificataDocument::default();
        let (versione, sistema_emittente) = read_root_attributes(root);
        document.versione = versione;
        document.sistema_emittente = sistema_emittente;
        self.children(|parser, child| {
            parser.parse_semplificata_root_child(&mut document, &child);
        });
        document.unknown = core::mem::take(&mut self.unknown);
        if let Some(error) = self.error.take() {
            return Err(error);
        }
        Ok(document)
    }

    fn parse_semplificata_root_child(
        &mut self,
        document: &mut SemplificataDocument<'out>,
        element: &Element<'buf>,
    ) {
        match element.name().local() {
            b"FatturaElettronicaHeader" => {
                document.header = Some(self.parse_semplificata_header());
            }
            b"FatturaElettronicaBody" => {
                document.bodies.push(self.parse_semplificata_body());
            }
            b"Signature" => {
                document.signature = true;
                self.skip_children();
            }
            _ => self.skip_unknown(element),
        }
    }

    fn parse_root_child(&mut self, document: &mut Document<'out>, element: &Element<'buf>) {
        match element.name().local() {
            b"FatturaElettronicaHeader" => {
                document.header = Some(self.parse_header());
            }
            b"FatturaElettronicaBody" => {
                document.bodies.push(self.parse_body());
            }
            b"Signature" => {
                // The XAdES subtree is E8's concern; only its presence has to
                // survive into the model.
                document.signature = true;
                self.skip_children();
            }
            _ => self.skip_unknown(element),
        }
    }

    /// Consumes children of the current element, calling `visit` for each.
    fn children<F>(&mut self, mut visit: F)
    where
        F: FnMut(&mut Self, Element<'buf>),
    {
        loop {
            match self.next_node() {
                Node::Start(element) => visit(self, element),
                Node::End | Node::Abort => return,
                Node::Text(_) | Node::Entity(_) => {}
            }
        }
    }

    fn skip_children(&mut self) {
        loop {
            match self.next_node() {
                Node::Start(_) => self.skip_children(),
                Node::End | Node::Abort => return,
                Node::Text(_) | Node::Entity(_) => {}
            }
        }
    }

    fn skip_unknown(&mut self, element: &Element<'buf>) {
        self.unknown.push(UnknownElement::new(
            element.name(),
            element.offset(),
            element.depth(),
        ));
        self.skip_children();
    }

    fn take_text_event(&mut self, value: &mut Option<Text<'out>>, text: crate::xml::Text<'buf>) {
        if let Err(error) = take_text(value, text, self.chunk) {
            self.record_error(error);
        }
    }

    fn append_entity_event(&mut self, value: &mut Option<Text<'out>>, entity: &EntityRef<'buf>) {
        if let Err(error) = append_entity(value, entity) {
            self.record_error(error);
        }
    }

    fn text(&mut self) -> Text<'out> {
        let mut value: Option<Text<'out>> = None;
        loop {
            match self.next_node() {
                Node::Text(text) => self.take_text_event(&mut value, text),
                Node::Entity(entity) => self.append_entity_event(&mut value, &entity),
                Node::End | Node::Abort => return value.unwrap_or(Cow::Borrowed("")),
                Node::Start(_) => {
                    self.record_error(ModelError::UnexpectedElement);
                    return value.unwrap_or(Cow::Borrowed(""));
                }
            }
        }
    }

    fn text_normalized(&mut self) -> Text<'out> {
        normalize_whitespace(self.text())
    }

    fn text_collapsed(&mut self) -> Text<'out> {
        collapse_whitespace(self.text())
    }

    fn amount8(&mut self) -> Option<Amount> {
        let text = self.text();
        Amount::parse_amount8(text.as_ref()).ok()
    }

    fn amount2(&mut self) -> Option<Amount> {
        let text = self.text();
        Amount::parse_amount2(text.as_ref()).ok()
    }

    fn rate(&mut self) -> Option<Rate> {
        let text = self.text();
        Rate::parse(text.as_ref()).ok()
    }

    fn date(&mut self) -> Option<CivilDate> {
        let text = self.text();
        CivilDate::parse(text.as_ref()).ok()
    }

    fn integer(&mut self) -> Option<u32> {
        let text = self.text();
        text.parse::<u32>().ok()
    }

    fn parse_header(&mut self) -> Header<'out> {
        let mut out = Header::default();
        self.children(|parser, child| match child.name().local() {
            b"DatiTrasmissione" => {
                out.dati_trasmissione = Some(parser.parse_dati_trasmissione());
            }
            b"CedentePrestatore" => {
                out.cedente_prestatore = Some(parser.parse_cedente_prestatore());
            }
            b"RappresentanteFiscale" => {
                out.rappresentante_fiscale = Some(parser.parse_rappresentante_fiscale());
            }
            b"CessionarioCommittente" => {
                out.cessionario_committente = Some(parser.parse_cessionario_committente());
            }
            b"TerzoIntermediarioOSoggettoEmittente" => {
                out.terzo_intermediario_o_soggetto_emittente =
                    Some(parser.parse_terzo_intermediario());
            }
            b"SoggettoEmittente" => {
                out.soggetto_emittente = Some(parser.text());
            }
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_dati_trasmissione(&mut self) -> DatiTrasmissione<'out> {
        let mut out = DatiTrasmissione::default();
        self.children(|parser, child| match child.name().local() {
            b"IdTrasmittente" => {
                out.id_trasmittente = Some(parser.parse_id_fiscale());
            }
            b"ProgressivoInvio" => out.progressivo_invio = Some(parser.text_normalized()),
            b"FormatoTrasmissione" => out.formato_trasmissione = Some(parser.text()),
            b"CodiceDestinatario" => out.codice_destinatario = Some(parser.text()),
            b"ContattiTrasmittente" => {
                out.contatti_trasmittente = Some(parser.parse_contatti());
            }
            b"PECDestinatario" => out.pec_destinatario = Some(parser.text()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_id_fiscale(&mut self) -> IdFiscale<'out> {
        let mut out = IdFiscale::default();
        self.children(|parser, child| match child.name().local() {
            b"IdPaese" => out.id_paese = Some(parser.text()),
            b"IdCodice" => out.id_codice = Some(parser.text()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_contatti(&mut self) -> Contatti<'out> {
        let mut out = Contatti::default();
        self.children(|parser, child| match child.name().local() {
            b"Telefono" => out.telefono = Some(parser.text_normalized()),
            b"Fax" => out.fax = Some(parser.text_normalized()),
            b"Email" => out.email = Some(parser.text()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_anagrafica(&mut self) -> Anagrafica<'out> {
        let mut out = Anagrafica::default();
        self.children(|parser, child| match child.name().local() {
            b"Denominazione" => out.denominazione = Some(parser.text_normalized()),
            b"Nome" => out.nome = Some(parser.text_normalized()),
            b"Cognome" => out.cognome = Some(parser.text_normalized()),
            b"Titolo" => out.titolo = Some(parser.text_collapsed()),
            b"CodEORI" => out.cod_eori = Some(parser.text_normalized()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_dati_anagrafici(&mut self) -> DatiAnagrafici<'out> {
        let mut out = DatiAnagrafici::default();
        self.children(|parser, child| match child.name().local() {
            b"IdFiscaleIVA" => out.id_fiscale_iva = Some(parser.parse_id_fiscale()),
            b"CodiceFiscale" => out.codice_fiscale = Some(parser.text()),
            b"Anagrafica" => out.anagrafica = Some(parser.parse_anagrafica()),
            b"AlboProfessionale" => out.albo_professionale = Some(parser.text_normalized()),
            b"ProvinciaAlbo" => out.provincia_albo = Some(parser.text()),
            b"NumeroIscrizioneAlbo" => out.numero_iscrizione_albo = Some(parser.text_normalized()),
            b"DataIscrizioneAlbo" => out.data_iscrizione_albo = parser.date(),
            b"RegimeFiscale" => out.regime_fiscale = Some(parser.text()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_indirizzo(&mut self) -> Indirizzo<'out> {
        let mut out = Indirizzo::default();
        self.children(|parser, child| match child.name().local() {
            b"Indirizzo" => out.indirizzo = Some(parser.text_normalized()),
            b"NumeroCivico" => out.numero_civico = Some(parser.text_normalized()),
            b"CAP" => out.cap = Some(parser.text()),
            b"Comune" => out.comune = Some(parser.text_normalized()),
            b"Provincia" => out.provincia = Some(parser.text()),
            b"Nazione" => out.nazione = Some(parser.text()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_iscrizione_rea(&mut self) -> IscrizioneRea<'out> {
        let mut out = IscrizioneRea::default();
        self.children(|parser, child| match child.name().local() {
            b"Ufficio" => out.ufficio = Some(parser.text()),
            b"NumeroREA" => out.numero_rea = Some(parser.text_normalized()),
            b"CapitaleSociale" => out.capitale_sociale = parser.amount2(),
            b"SocioUnico" => out.socio_unico = Some(parser.text()),
            b"StatoLiquidazione" => out.stato_liquidazione = Some(parser.text()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_cedente_prestatore(&mut self) -> CedentePrestatore<'out> {
        let mut out = CedentePrestatore::default();
        self.children(|parser, child| match child.name().local() {
            b"DatiAnagrafici" => {
                out.dati_anagrafici = Some(parser.parse_dati_anagrafici());
            }
            b"Sede" => out.sede = Some(parser.parse_indirizzo()),
            b"StabileOrganizzazione" => {
                out.stabile_organizzazione = Some(parser.parse_indirizzo());
            }
            b"IscrizioneREA" => {
                out.iscrizione_rea = Some(parser.parse_iscrizione_rea());
            }
            b"Contatti" => out.contatti = Some(parser.parse_contatti()),
            b"RiferimentoAmministrazione" => {
                out.riferimento_amministrazione = Some(parser.text_normalized());
            }
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_rappresentante_fiscale(&mut self) -> RappresentanteFiscale<'out> {
        let mut out = RappresentanteFiscale::default();
        self.children(|parser, child| match child.name().local() {
            b"DatiAnagrafici" => {
                out.dati_anagrafici = Some(parser.parse_dati_anagrafici());
            }
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_rappresentante_fiscale_cessionario(
        &mut self,
    ) -> RappresentanteFiscaleCessionario<'out> {
        let mut out = RappresentanteFiscaleCessionario::default();
        self.children(|parser, child| match child.name().local() {
            b"IdFiscaleIVA" => out.id_fiscale_iva = Some(parser.parse_id_fiscale()),
            b"Denominazione" => out.denominazione = Some(parser.text_normalized()),
            b"Nome" => out.nome = Some(parser.text_normalized()),
            b"Cognome" => out.cognome = Some(parser.text_normalized()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_cessionario_committente(&mut self) -> CessionarioCommittente<'out> {
        let mut out = CessionarioCommittente::default();
        self.children(|parser, child| match child.name().local() {
            b"DatiAnagrafici" => {
                out.dati_anagrafici = Some(parser.parse_dati_anagrafici());
            }
            b"Sede" => out.sede = Some(parser.parse_indirizzo()),
            b"StabileOrganizzazione" => {
                out.stabile_organizzazione = Some(parser.parse_indirizzo());
            }
            b"RappresentanteFiscale" => {
                out.rappresentante_fiscale =
                    Some(parser.parse_rappresentante_fiscale_cessionario());
            }
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_terzo_intermediario(&mut self) -> TerzoIntermediario<'out> {
        let mut out = TerzoIntermediario::default();
        self.children(|parser, child| match child.name().local() {
            b"DatiAnagrafici" => {
                out.dati_anagrafici = Some(parser.parse_dati_anagrafici());
            }
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_body(&mut self) -> Body<'out> {
        let mut out = Body::default();
        self.children(|parser, child| match child.name().local() {
            b"DatiGenerali" => out.dati_generali = Some(parser.parse_dati_generali()),
            b"DatiBeniServizi" => {
                out.dati_beni_servizi = Some(parser.parse_dati_beni_servizi());
            }
            b"DatiVeicoli" => out.dati_veicoli = Some(parser.parse_dati_veicoli()),
            b"DatiPagamento" => {
                out.dati_pagamento.push(parser.parse_dati_pagamento());
            }
            b"Allegati" => out.allegati.push(parser.parse_allegati()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_dati_generali(&mut self) -> DatiGenerali<'out> {
        let mut out = DatiGenerali::default();
        self.children(|parser, child| match child.name().local() {
            b"DatiGeneraliDocumento" => {
                out.dati_generali_documento = Some(parser.parse_dati_generali_documento());
            }
            b"DatiOrdineAcquisto" => out
                .dati_ordine_acquisto
                .push(parser.parse_dati_documenti_correlati()),
            b"DatiContratto" => out
                .dati_contratto
                .push(parser.parse_dati_documenti_correlati()),
            b"DatiConvenzione" => out
                .dati_convenzione
                .push(parser.parse_dati_documenti_correlati()),
            b"DatiRicezione" => out
                .dati_ricezione
                .push(parser.parse_dati_documenti_correlati()),
            b"DatiFattureCollegate" => out
                .dati_fatture_collegate
                .push(parser.parse_dati_documenti_correlati()),
            b"DatiSAL" => out.dati_sal.push(parser.parse_dati_sal()),
            b"DatiDDT" => out.dati_ddt.push(parser.parse_dati_ddt()),
            b"DatiTrasporto" => {
                out.dati_trasporto = Some(parser.parse_dati_trasporto());
            }
            b"FatturaPrincipale" => {
                out.fattura_principale = Some(parser.parse_fattura_principale());
            }
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_dati_generali_documento(&mut self) -> DatiGeneraliDocumento<'out> {
        let mut out = DatiGeneraliDocumento::default();
        self.children(|parser, child| match child.name().local() {
            b"TipoDocumento" => out.tipo_documento = Some(parser.text()),
            b"Divisa" => out.divisa = Some(parser.text()),
            b"Data" => out.data = parser.date(),
            b"Numero" => out.numero = Some(parser.text_normalized()),
            b"DatiRitenuta" => {
                out.dati_ritenuta.push(parser.parse_dati_ritenuta());
            }
            b"DatiBollo" => out.dati_bollo = Some(parser.parse_dati_bollo()),
            b"DatiCassaPrevidenziale" => out
                .dati_cassa_previdenziale
                .push(parser.parse_dati_cassa_previdenziale()),
            b"ScontoMaggiorazione" => out
                .sconto_maggiorazione
                .push(parser.parse_sconto_maggiorazione()),
            b"ImportoTotaleDocumento" => out.importo_totale_documento = parser.amount2(),
            b"Arrotondamento" => out.arrotondamento = parser.amount2(),
            b"Causale" => out.causale.push(parser.text_normalized()),
            b"Art73" => out.art73 = Some(parser.text()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_dati_ritenuta(&mut self) -> DatiRitenuta<'out> {
        let mut out = DatiRitenuta::default();
        self.children(|parser, child| match child.name().local() {
            b"TipoRitenuta" => out.tipo_ritenuta = Some(parser.text()),
            b"ImportoRitenuta" => out.importo_ritenuta = parser.amount2(),
            b"AliquotaRitenuta" => out.aliquota_ritenuta = parser.rate(),
            b"CausalePagamento" => out.causale_pagamento = Some(parser.text()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_dati_bollo(&mut self) -> DatiBollo<'out> {
        let mut out = DatiBollo::default();
        self.children(|parser, child| match child.name().local() {
            b"BolloVirtuale" => out.bollo_virtuale = Some(parser.text()),
            b"ImportoBollo" => out.importo_bollo = parser.amount2(),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_dati_cassa_previdenziale(&mut self) -> DatiCassaPrevidenziale<'out> {
        let mut out = DatiCassaPrevidenziale::default();
        self.children(|parser, child| match child.name().local() {
            b"TipoCassa" => out.tipo_cassa = Some(parser.text()),
            b"AlCassa" => out.al_cassa = parser.rate(),
            b"ImportoContributoCassa" => out.importo_contributo_cassa = parser.amount2(),
            b"ImponibileCassa" => out.imponibile_cassa = parser.amount2(),
            b"AliquotaIVA" => out.aliquota_iva = parser.rate(),
            b"Ritenuta" => out.ritenuta = Some(parser.text()),
            b"Natura" => out.natura = Some(parser.text()),
            b"RiferimentoAmministrazione" => {
                out.riferimento_amministrazione = Some(parser.text_normalized());
            }
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_sconto_maggiorazione(&mut self) -> ScontoMaggiorazione<'out> {
        let mut out = ScontoMaggiorazione::default();
        self.children(|parser, child| match child.name().local() {
            b"Tipo" => out.tipo = Some(parser.text()),
            b"Percentuale" => out.percentuale = parser.rate(),
            b"Importo" => out.importo = parser.amount8(),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_dati_documenti_correlati(&mut self) -> DatiDocumentiCorrelati<'out> {
        let mut out = DatiDocumentiCorrelati::default();
        self.children(|parser, child| match child.name().local() {
            b"RiferimentoNumeroLinea" => {
                if let Some(line) = parser.integer() {
                    out.riferimento_numero_linea.push(line);
                }
            }
            b"IdDocumento" => out.id_documento = Some(parser.text_normalized()),
            b"Data" => out.data = parser.date(),
            b"NumItem" => out.num_item = Some(parser.text_normalized()),
            b"CodiceCommessaConvenzione" => {
                out.codice_commessa_convenzione = Some(parser.text_normalized());
            }
            b"CodiceCUP" => out.codice_cup = Some(parser.text_normalized()),
            b"CodiceCIG" => out.codice_cig = Some(parser.text_normalized()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_dati_sal(&mut self) -> DatiSal {
        let mut out = DatiSal::default();
        self.children(|parser, child| match child.name().local() {
            b"RiferimentoFase" => {
                out.riferimento_fase = parser.integer();
            }
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_dati_ddt(&mut self) -> DatiDdt<'out> {
        let mut out = DatiDdt::default();
        self.children(|parser, child| match child.name().local() {
            b"NumeroDDT" => out.numero_ddt = Some(parser.text_normalized()),
            b"DataDDT" => out.data_ddt = parser.date(),
            b"RiferimentoNumeroLinea" => {
                if let Some(line) = parser.integer() {
                    out.riferimento_numero_linea.push(line);
                }
            }
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_dati_anagrafici_vettore(&mut self) -> DatiAnagraficiVettore<'out> {
        let mut out = DatiAnagraficiVettore::default();
        self.children(|parser, child| match child.name().local() {
            b"IdFiscaleIVA" => out.id_fiscale_iva = Some(parser.parse_id_fiscale()),
            b"CodiceFiscale" => out.codice_fiscale = Some(parser.text()),
            b"Anagrafica" => out.anagrafica = Some(parser.parse_anagrafica()),
            b"NumeroLicenzaGuida" => out.numero_licenza_guida = Some(parser.text_normalized()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_dati_trasporto(&mut self) -> DatiTrasporto<'out> {
        let mut out = DatiTrasporto::default();
        self.children(|parser, child| match child.name().local() {
            b"DatiAnagraficiVettore" => {
                out.dati_anagrafici_vettore = Some(parser.parse_dati_anagrafici_vettore());
            }
            b"MezzoTrasporto" => out.mezzo_trasporto = Some(parser.text_normalized()),
            b"CausaleTrasporto" => out.causale_trasporto = Some(parser.text_normalized()),
            b"NumeroColli" => out.numero_colli = parser.integer(),
            b"Descrizione" => out.descrizione = Some(parser.text_normalized()),
            b"UnitaMisuraPeso" => out.unita_misura_peso = Some(parser.text_normalized()),
            b"PesoLordo" => out.peso_lordo = parser.amount2(),
            b"PesoNetto" => out.peso_netto = parser.amount2(),
            b"DataOraRitiro" => out.data_ora_ritiro = Some(parser.text()),
            b"DataInizioTrasporto" => out.data_inizio_trasporto = parser.date(),
            b"TipoResa" => out.tipo_resa = Some(parser.text()),
            b"IndirizzoResa" => out.indirizzo_resa = Some(parser.parse_indirizzo()),
            b"DataOraConsegna" => out.data_ora_consegna = Some(parser.text()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_fattura_principale(&mut self) -> FatturaPrincipale<'out> {
        let mut out = FatturaPrincipale::default();
        self.children(|parser, child| match child.name().local() {
            b"NumeroFatturaPrincipale" => {
                out.numero_fattura_principale = Some(parser.text_normalized());
            }
            b"DataFatturaPrincipale" => out.data_fattura_principale = parser.date(),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_dati_beni_servizi(&mut self) -> DatiBeniServizi<'out> {
        let mut out = DatiBeniServizi::default();
        self.children(|parser, child| match child.name().local() {
            b"DettaglioLinee" => {
                out.dettaglio_linee.push(parser.parse_dettaglio_linee());
            }
            b"DatiRiepilogo" => {
                out.dati_riepilogo.push(parser.parse_dati_riepilogo());
            }
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_codice_articolo(&mut self) -> CodiceArticolo<'out> {
        let mut out = CodiceArticolo::default();
        self.children(|parser, child| match child.name().local() {
            b"CodiceTipo" => out.codice_tipo = Some(parser.text_normalized()),
            b"CodiceValore" => out.codice_valore = Some(parser.text_normalized()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_altri_dati_gestionali(&mut self) -> AltriDatiGestionali<'out> {
        let mut out = AltriDatiGestionali::default();
        self.children(|parser, child| match child.name().local() {
            b"TipoDato" => out.tipo_dato = Some(parser.text_normalized()),
            b"RiferimentoTesto" => out.riferimento_testo = Some(parser.text_normalized()),
            b"RiferimentoNumero" => out.riferimento_numero = parser.amount8(),
            b"RiferimentoData" => out.riferimento_data = parser.date(),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_dettaglio_linee(&mut self) -> DettaglioLinee<'out> {
        let mut out = DettaglioLinee::default();
        self.children(|parser, child| match child.name().local() {
            b"NumeroLinea" => out.numero_linea = parser.integer(),
            b"TipoCessionePrestazione" => {
                out.tipo_cessione_prestazione = Some(parser.text());
            }
            b"CodiceArticolo" => {
                out.codice_articolo.push(parser.parse_codice_articolo());
            }
            b"Descrizione" => out.descrizione = Some(parser.text_normalized()),
            b"Quantita" => out.quantita = parser.amount8(),
            b"UnitaMisura" => out.unita_misura = Some(parser.text_normalized()),
            b"DataInizioPeriodo" => out.data_inizio_periodo = parser.date(),
            b"DataFinePeriodo" => out.data_fine_periodo = parser.date(),
            b"PrezzoUnitario" => out.prezzo_unitario = parser.amount8(),
            b"ScontoMaggiorazione" => out
                .sconto_maggiorazione
                .push(parser.parse_sconto_maggiorazione()),
            b"PrezzoTotale" => out.prezzo_totale = parser.amount8(),
            b"AliquotaIVA" => out.aliquota_iva = parser.rate(),
            b"Ritenuta" => out.ritenuta = Some(parser.text()),
            b"Natura" => out.natura = Some(parser.text()),
            b"RiferimentoAmministrazione" => {
                out.riferimento_amministrazione = Some(parser.text_normalized());
            }
            b"AltriDatiGestionali" => out
                .altri_dati_gestionali
                .push(parser.parse_altri_dati_gestionali()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_dati_riepilogo(&mut self) -> DatiRiepilogo<'out> {
        let mut out = DatiRiepilogo::default();
        self.children(|parser, child| match child.name().local() {
            b"AliquotaIVA" => out.aliquota_iva = parser.rate(),
            b"Natura" => out.natura = Some(parser.text()),
            b"SpeseAccessorie" => out.spese_accessorie = parser.amount2(),
            b"Arrotondamento" => out.arrotondamento = parser.amount8(),
            b"ImponibileImporto" => out.imponibile_importo = parser.amount2(),
            b"Imposta" => out.imposta = parser.amount2(),
            b"EsigibilitaIVA" => out.esigibilita_iva = Some(parser.text()),
            b"RiferimentoNormativo" => out.riferimento_normativo = Some(parser.text_normalized()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_dati_veicoli(&mut self) -> DatiVeicoli<'out> {
        let mut out = DatiVeicoli::default();
        self.children(|parser, child| match child.name().local() {
            b"Data" => out.data = parser.date(),
            b"TotalePercorso" => out.totale_percorso = Some(parser.text_normalized()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_dati_pagamento(&mut self) -> DatiPagamento<'out> {
        let mut out = DatiPagamento::default();
        self.children(|parser, child| match child.name().local() {
            b"CondizioniPagamento" => out.condizioni_pagamento = Some(parser.text()),
            b"DettaglioPagamento" => {
                out.dettaglio_pagamento
                    .push(parser.parse_dettaglio_pagamento());
            }
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_dettaglio_pagamento(&mut self) -> DettaglioPagamento<'out> {
        let mut out = DettaglioPagamento::default();
        self.children(|parser, child| match child.name().local() {
            b"Beneficiario" => out.beneficiario = Some(parser.text_normalized()),
            b"ModalitaPagamento" => out.modalita_pagamento = Some(parser.text()),
            b"DataRiferimentoTerminiPagamento" => {
                out.data_riferimento_termini_pagamento = parser.date();
            }
            b"GiorniTerminiPagamento" => out.giorni_termini_pagamento = parser.integer(),
            b"DataScadenzaPagamento" => out.data_scadenza_pagamento = parser.date(),
            b"ImportoPagamento" => out.importo_pagamento = parser.amount2(),
            b"CodUfficioPostale" => out.cod_ufficio_postale = Some(parser.text_normalized()),
            b"CognomeQuietanzante" => out.cognome_quietanzante = Some(parser.text_normalized()),
            b"NomeQuietanzante" => out.nome_quietanzante = Some(parser.text_normalized()),
            b"CFQuietanzante" => out.cf_quietanzante = Some(parser.text()),
            b"TitoloQuietanzante" => out.titolo_quietanzante = Some(parser.text_collapsed()),
            b"IstitutoFinanziario" => out.istituto_finanziario = Some(parser.text_normalized()),
            b"IBAN" => out.iban = Some(parser.text()),
            b"ABI" => out.abi = Some(parser.text()),
            b"CAB" => out.cab = Some(parser.text()),
            b"BIC" => out.bic = Some(parser.text()),
            b"ScontoPagamentoAnticipato" => {
                out.sconto_pagamento_anticipato = parser.amount2();
            }
            b"DataLimitePagamentoAnticipato" => {
                out.data_limite_pagamento_anticipato = parser.date();
            }
            b"PenalitaPagamentiRitardati" => {
                out.penalita_pagamenti_ritardati = parser.amount2();
            }
            b"DataDecorrenzaPenale" => out.data_decorrenza_penale = parser.date(),
            b"CodicePagamento" => out.codice_pagamento = Some(parser.text_normalized()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_allegati(&mut self) -> Allegati<'out> {
        let mut out = Allegati::default();
        self.children(|parser, child| match child.name().local() {
            b"NomeAttachment" => out.nome_attachment = Some(parser.text_normalized()),
            b"AlgoritmoCompressione" => {
                out.algoritmo_compressione = Some(parser.text_normalized());
            }
            b"FormatoAttachment" => out.formato_attachment = Some(parser.text_normalized()),
            b"DescrizioneAttachment" => {
                out.descrizione_attachment = Some(parser.text_normalized());
            }
            b"Attachment" => out.attachment = Some(parser.text()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_semplificata_header(&mut self) -> SemplificataHeader<'out> {
        let mut out = SemplificataHeader::default();
        self.children(|parser, child| match child.name().local() {
            b"DatiTrasmissione" => {
                out.dati_trasmissione = Some(parser.parse_semplificata_dati_trasmissione());
            }
            b"CedentePrestatore" => {
                out.cedente_prestatore = Some(parser.parse_semplificata_cedente_prestatore());
            }
            b"CessionarioCommittente" => {
                out.cessionario_committente =
                    Some(parser.parse_semplificata_cessionario_committente());
            }
            b"SoggettoEmittente" => out.soggetto_emittente = Some(parser.text()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_semplificata_dati_trasmissione(&mut self) -> SemplificataDatiTrasmissione<'out> {
        let mut out = SemplificataDatiTrasmissione::default();
        self.children(|parser, child| match child.name().local() {
            b"IdTrasmittente" => out.id_trasmittente = Some(parser.parse_id_fiscale()),
            b"ProgressivoInvio" => out.progressivo_invio = Some(parser.text_normalized()),
            b"FormatoTrasmissione" => out.formato_trasmissione = Some(parser.text()),
            b"CodiceDestinatario" => out.codice_destinatario = Some(parser.text()),
            b"PECDestinatario" => out.pec_destinatario = Some(parser.text()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_semplificata_cedente_prestatore(&mut self) -> SemplificataCedentePrestatore<'out> {
        let mut out = SemplificataCedentePrestatore::default();
        self.children(|parser, child| match child.name().local() {
            b"IdFiscaleIVA" => out.id_fiscale_iva = Some(parser.parse_id_fiscale()),
            b"CodiceFiscale" => out.codice_fiscale = Some(parser.text()),
            b"Denominazione" => out.denominazione = Some(parser.text_normalized()),
            b"Nome" => out.nome = Some(parser.text_normalized()),
            b"Cognome" => out.cognome = Some(parser.text_normalized()),
            b"Sede" => out.sede = Some(parser.parse_indirizzo()),
            b"StabileOrganizzazione" => {
                out.stabile_organizzazione = Some(parser.parse_indirizzo());
            }
            b"RappresentanteFiscale" => {
                out.rappresentante_fiscale =
                    Some(parser.parse_semplificata_rappresentante_fiscale());
            }
            b"IscrizioneREA" => {
                out.iscrizione_rea = Some(parser.parse_iscrizione_rea());
            }
            b"RegimeFiscale" => out.regime_fiscale = Some(parser.text()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_semplificata_rappresentante_fiscale(
        &mut self,
    ) -> SemplificataRappresentanteFiscale<'out> {
        let mut out = SemplificataRappresentanteFiscale::default();
        self.children(|parser, child| match child.name().local() {
            b"IdFiscaleIVA" => out.id_fiscale_iva = Some(parser.parse_id_fiscale()),
            b"Denominazione" => out.denominazione = Some(parser.text_normalized()),
            b"Nome" => out.nome = Some(parser.text_normalized()),
            b"Cognome" => out.cognome = Some(parser.text_normalized()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_semplificata_cessionario_committente(
        &mut self,
    ) -> SemplificataCessionarioCommittente<'out> {
        let mut out = SemplificataCessionarioCommittente::default();
        self.children(|parser, child| match child.name().local() {
            b"IdentificativiFiscali" => {
                out.identificativi_fiscali =
                    Some(parser.parse_semplificata_identificativi_fiscali());
            }
            b"AltriDatiIdentificativi" => {
                out.altri_dati_identificativi =
                    Some(parser.parse_semplificata_altri_dati_identificativi());
            }
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_semplificata_identificativi_fiscali(
        &mut self,
    ) -> SemplificataIdentificativiFiscali<'out> {
        let mut out = SemplificataIdentificativiFiscali::default();
        self.children(|parser, child| match child.name().local() {
            b"IdFiscaleIVA" => out.id_fiscale_iva = Some(parser.parse_id_fiscale()),
            b"CodiceFiscale" => out.codice_fiscale = Some(parser.text()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_semplificata_altri_dati_identificativi(
        &mut self,
    ) -> SemplificataAltriDatiIdentificativi<'out> {
        let mut out = SemplificataAltriDatiIdentificativi::default();
        self.children(|parser, child| match child.name().local() {
            b"Denominazione" => out.denominazione = Some(parser.text_normalized()),
            b"Nome" => out.nome = Some(parser.text_normalized()),
            b"Cognome" => out.cognome = Some(parser.text_normalized()),
            b"Sede" => out.sede = Some(parser.parse_indirizzo()),
            b"StabileOrganizzazione" => {
                out.stabile_organizzazione = Some(parser.parse_indirizzo());
            }
            b"RappresentanteFiscale" => {
                out.rappresentante_fiscale =
                    Some(parser.parse_semplificata_rappresentante_fiscale());
            }
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_semplificata_body(&mut self) -> SemplificataBody<'out> {
        let mut out = SemplificataBody::default();
        self.children(|parser, child| match child.name().local() {
            b"DatiGenerali" => {
                out.dati_generali = Some(parser.parse_semplificata_dati_generali());
            }
            b"DatiBeniServizi" => out
                .dati_beni_servizi
                .push(parser.parse_semplificata_dati_beni_servizi()),
            b"Allegati" => out.allegati.push(parser.parse_allegati()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_semplificata_dati_generali(&mut self) -> SemplificataDatiGenerali<'out> {
        let mut out = SemplificataDatiGenerali::default();
        self.children(|parser, child| match child.name().local() {
            b"DatiGeneraliDocumento" => {
                out.dati_generali_documento =
                    Some(parser.parse_semplificata_dati_generali_documento());
            }
            b"DatiFatturaRettificata" => {
                out.dati_fattura_rettificata =
                    Some(parser.parse_semplificata_dati_fattura_rettificata());
            }
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_semplificata_dati_generali_documento(
        &mut self,
    ) -> SemplificataDatiGeneraliDocumento<'out> {
        let mut out = SemplificataDatiGeneraliDocumento::default();
        self.children(|parser, child| match child.name().local() {
            b"TipoDocumento" => out.tipo_documento = Some(parser.text()),
            b"Divisa" => out.divisa = Some(parser.text()),
            b"Data" => out.data = parser.date(),
            b"Numero" => out.numero = Some(parser.text_normalized()),
            b"BolloVirtuale" => out.bollo_virtuale = Some(parser.text()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_semplificata_dati_fattura_rettificata(
        &mut self,
    ) -> SemplificataDatiFatturaRettificata<'out> {
        let mut out = SemplificataDatiFatturaRettificata::default();
        self.children(|parser, child| match child.name().local() {
            b"NumeroFR" => out.numero_fr = Some(parser.text_normalized()),
            b"DataFR" => out.data_fr = parser.date(),
            b"ElementiRettificati" => out.elementi_rettificati = Some(parser.text_normalized()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_semplificata_dati_beni_servizi(&mut self) -> SemplificataDatiBeniServizi<'out> {
        let mut out = SemplificataDatiBeniServizi::default();
        self.children(|parser, child| match child.name().local() {
            b"Descrizione" => out.descrizione = Some(parser.text_normalized()),
            b"Importo" => out.importo = parser.amount2(),
            b"DatiIVA" => out.dati_iva = Some(parser.parse_semplificata_dati_iva()),
            b"Natura" => out.natura = Some(parser.text()),
            b"RiferimentoNormativo" => out.riferimento_normativo = Some(parser.text_normalized()),
            _ => parser.skip_unknown(&child),
        });
        out
    }

    fn parse_semplificata_dati_iva(&mut self) -> SemplificataDatiIva {
        let mut out = SemplificataDatiIva::default();
        self.children(|parser, child| match child.name().local() {
            b"Imposta" => out.imposta = parser.amount2(),
            b"Aliquota" => out.aliquota = parser.rate(),
            _ => parser.skip_unknown(&child),
        });
        out
    }
}

/// Reads `@versione` and `@SistemaEmittente`, ignoring namespace declarations.
///
/// Attribute values borrow from the parser's event buffer rather than from the
/// input slice, so the two root values are copied once. They are the only
/// attribute values the model keeps. `@SistemaEmittente` is a
/// `normalizedString` (`String10Type`), so XML whitespace is replaced by a
/// space; `@versione` is an enumeration and is kept verbatim (`P1 §7.3`).
fn read_root_attributes<'a>(element: &Element<'_>) -> (Option<Text<'a>>, Option<Text<'a>>) {
    let mut versione = None;
    let mut sistema_emittente = None;
    for attribute in element.attributes().filter_map(Result::ok) {
        let name = attribute.name();
        if name.prefix().is_some() {
            continue;
        }
        match name.local() {
            b"versione" => {
                versione = core::str::from_utf8(attribute.value())
                    .ok()
                    .map(|text| Cow::Owned(text.to_owned()));
            }
            b"SistemaEmittente" => {
                sistema_emittente = core::str::from_utf8(attribute.value())
                    .ok()
                    .map(|text| normalize_whitespace(Cow::Owned(text.to_owned())));
            }
            _ => {}
        }
    }
    (versione, sistema_emittente)
}

/// Appends one reader text node, borrowing when the reader kept the bytes.
fn take_text<'buf, 'out>(
    value: &mut Option<Text<'out>>,
    text: crate::xml::Text<'buf>,
    chunk: fn(&'buf [u8]) -> Result<Text<'out>, ModelError>,
) -> Result<(), ModelError> {
    match text.into_raw() {
        Cow::Borrowed(bytes) => {
            let chunk = chunk(bytes)?;
            append_chunk(value, chunk);
        }
        Cow::Owned(bytes) => {
            let chunk = core::str::from_utf8(&bytes).map_err(|_| ModelError::InvalidUtf8)?;
            let owned: Text<'out> = Cow::Owned(chunk.to_owned());
            append_chunk(value, owned);
        }
    }
    Ok(())
}

/// Appends a converted chunk, keeping a single borrowed chunk zero-copy.
fn append_chunk<'out>(value: &mut Option<Text<'out>>, chunk: Text<'out>) {
    match value {
        None => *value = Some(chunk),
        Some(existing) => {
            if let Cow::Owned(owned) = existing {
                owned.push_str(chunk.as_ref());
            } else {
                let mut owned = String::with_capacity(existing.len().saturating_add(chunk.len()));
                owned.push_str(existing);
                owned.push_str(chunk.as_ref());
                *existing = Cow::Owned(owned);
            }
        }
    }
}

fn append_entity(value: &mut Option<Text<'_>>, entity: &EntityRef<'_>) -> Result<(), ModelError> {
    let character = match entity.resolve_char_ref() {
        Ok(Some(character)) => character,
        // Named references resolve to `None`; only the five XML predefined
        // entities exist because DTDs are rejected before this point.
        Ok(None) => match entity.raw() {
            b"amp" => '&',
            b"lt" => '<',
            b"gt" => '>',
            b"apos" => '\'',
            b"quot" => '"',
            _ => return Err(ModelError::UndefinedEntity),
        },
        Err(_) => return Err(ModelError::UndefinedEntity),
    };

    match value {
        None => {
            let mut owned = String::new();
            owned.push(character);
            *value = Some(Cow::Owned(owned));
        }
        Some(Cow::Borrowed(previous)) => {
            let mut owned = String::with_capacity(previous.len().saturating_add(1));
            owned.push_str(previous);
            owned.push(character);
            *value = Some(Cow::Owned(owned));
        }
        Some(Cow::Owned(owned)) => owned.push(character),
    }
    Ok(())
}

/// XML Schema `whiteSpace=replace` semantics for `normalizedString` types:
/// `#x9`, `#xA` and `#xD` become a single space, with no trimming and no
/// collapsing (`P1 §7.3` item 5, `P3 §8` plumbing item 5).
///
/// A value without those characters is returned untouched, so the common case
/// stays borrowed and allocation-free.
fn normalize_whitespace(text: Text<'_>) -> Text<'_> {
    if memchr::memchr3(b'\t', b'\n', b'\r', text.as_bytes()).is_none() {
        return text;
    }
    let mut output = String::with_capacity(text.len());
    for character in text.chars() {
        if matches!(character, '\t' | '\n' | '\r') {
            output.push(' ');
        } else {
            output.push(character);
        }
    }
    Cow::Owned(output)
}

/// XML Schema `whiteSpace=collapse` semantics for `TitoloType`: perform the
/// `normalizedString` replacement, trim leading and trailing spaces, and
/// collapse internal runs of spaces to one (`P1 §7.3` item 5).
///
/// Collapse is used **only** for `TitoloType`; other strings never lose spaces.
fn collapse_whitespace(text: Text<'_>) -> Text<'_> {
    let needs_change = memchr::memchr3(b'\t', b'\n', b'\r', text.as_bytes()).is_some()
        || text.starts_with(' ')
        || text.ends_with(' ')
        || text.as_bytes().windows(2).any(|window| window == b"  ");
    if !needs_change {
        return text;
    }
    let mut output = String::with_capacity(text.len());
    let mut pending_space = false;
    for character in text.chars() {
        if matches!(character, ' ' | '\t' | '\n' | '\r') {
            pending_space = !output.is_empty();
        } else {
            if pending_space {
                output.push(' ');
                pending_space = false;
            }
            output.push(character);
        }
    }
    Cow::Owned(output)
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects,
        clippy::assert_is_empty
    )]

    use std::borrow::Cow;

    use crate::xml::Text as XmlText;
    use crate::xml::{Limits, Reader};

    use super::{
        Parser, Text, borrowed_chunk, collapse_whitespace, normalize_whitespace, owned_chunk,
        take_text,
    };

    fn owned_text(bytes: &[u8]) -> XmlText<'static> {
        XmlText::new(Cow::Owned(bytes.to_vec()), false, 1, 0)
    }

    #[test]
    fn copied_reader_text_fills_every_owned_state() {
        let mut value: Option<Text<'static>> = None;
        take_text(&mut value, owned_text(b"abc"), owned_chunk).unwrap();
        assert_eq!(value.as_deref(), Some("abc"));

        let mut value: Option<Text<'static>> = Some(Cow::Borrowed("x"));
        take_text(&mut value, owned_text(b"y"), owned_chunk).unwrap();
        assert_eq!(value.as_deref(), Some("xy"));

        take_text(&mut value, owned_text(b"z"), owned_chunk).unwrap();
        assert_eq!(value.as_deref(), Some("xyz"));

        // The borrowed sink must also copy an already-owned reader buffer.
        let mut value: Option<Text<'static>> = None;
        take_text(&mut value, owned_text(b"abc"), borrowed_chunk).unwrap();
        assert_eq!(value.as_deref(), Some("abc"));
        take_text(&mut value, owned_text(b"def"), borrowed_chunk).unwrap();
        assert_eq!(value.as_deref(), Some("abcdef"));
    }

    #[test]
    fn borrowed_reader_text_is_rejected_when_not_utf8() {
        let mut value: Option<Text<'static>> = None;
        let text = XmlText::new(Cow::Borrowed(&[0xff][..]), false, 1, 0);
        assert_eq!(
            take_text(&mut value, text, borrowed_chunk)
                .unwrap_err()
                .to_string(),
            "text is not valid UTF-8"
        );
    }

    #[test]
    fn borrowed_reader_text_borrows_once_then_joins() {
        let source = b"abcdefgh";
        let mut value: Option<Text<'static>> = None;
        let text = XmlText::new(Cow::Borrowed(&source[..2]), false, 1, 0);
        take_text(&mut value, text, borrowed_chunk).unwrap();
        assert_eq!(value.as_deref(), Some("ab"));
        assert_eq!(value.as_deref().unwrap().as_ptr(), source.as_ptr());

        let text = XmlText::new(Cow::Borrowed(&source[2..4]), false, 1, 2);
        take_text(&mut value, text, borrowed_chunk).unwrap();
        assert_eq!(value.as_deref(), Some("abcd"));
        assert!(
            !source
                .as_ptr_range()
                .contains(&value.as_deref().unwrap().as_ptr())
        );

        // An owned sink produces an owned leaf on the first chunk and appends
        // in place afterwards.
        let mut owned: Option<Text<'static>> = None;
        let text = XmlText::new(Cow::Borrowed(&source[..2]), false, 1, 0);
        take_text(&mut owned, text, owned_chunk).unwrap();
        assert_eq!(owned.as_deref(), Some("ab"));
        assert!(
            !source
                .as_ptr_range()
                .contains(&owned.as_deref().unwrap().as_ptr())
        );
        let text = XmlText::new(Cow::Borrowed(&source[2..4]), false, 1, 2);
        take_text(&mut owned, text, owned_chunk).unwrap();
        assert_eq!(owned.as_deref(), Some("abcd"));
    }

    #[test]
    fn invalid_utf8_inside_private_parser_is_recorded() {
        // Public entry points validate UTF-8 in `decode`; this private test
        // covers the defensive error path of `take_text_event`.
        let mut input = Vec::from(
            &b"<FatturaElettronica versione=\"FPR12\"><FatturaElettronicaBody><DatiBeniServizi><DettaglioLinee><Descrizione>"[..],
        );
        input.push(0xff);
        input.extend_from_slice(
            b"</Descrizione></DettaglioLinee></DatiBeniServizi></FatturaElettronicaBody></FatturaElettronica>",
        );
        let mut parser = Parser::new(Reader::new(&input, Limits::default()), borrowed_chunk);
        assert_eq!(
            parser.parse_document().unwrap_err().to_string(),
            "text is not valid UTF-8"
        );
        let mut parser = Parser::new(Reader::new(&input, Limits::default()), owned_chunk);
        assert_eq!(
            parser.parse_document().unwrap_err().to_string(),
            "text is not valid UTF-8"
        );
    }

    #[test]
    fn owned_sink_error_paths_are_recorded() {
        let mut parser = Parser::new(
            Reader::new(
                b"<FatturaElettronica><FatturaElettronicaHeader><SoggettoEmittente>&nope;</SoggettoEmittente></FatturaElettronicaHeader></FatturaElettronica>",
                Limits::default(),
            ),
            owned_chunk,
        );
        assert_eq!(
            parser.parse_document().unwrap_err().to_string(),
            "undefined XML entity reference"
        );

        let mut parser = Parser::new(
            Reader::new(
                b"<FatturaElettronica><FatturaElettronicaHeader><SoggettoEmittente><b/></SoggettoEmittente></FatturaElettronicaHeader></FatturaElettronica>",
                Limits::default(),
            ),
            owned_chunk,
        );
        assert_eq!(
            parser.parse_document().unwrap_err().to_string(),
            "element inside a text-only field"
        );

        let mut parser = Parser::new(
            Reader::new(
                b"<FatturaElettronicaSemplificata versione=\"FSM10\"/>",
                Limits::default(),
            ),
            owned_chunk,
        );
        assert_eq!(
            parser.parse_document().unwrap_err().to_string(),
            "cross-format input: expected FatturaElettronica (FPA12/FPR12) but found FatturaElettronicaSemplificata (FSM10)"
        );

        let mut parser = Parser::new(Reader::new(b"<Altro/>", Limits::default()), owned_chunk);
        assert_eq!(
            parser.parse_any_document().unwrap_err().to_string(),
            "unsupported root element (expected FatturaElettronica or FatturaElettronicaSemplificata)"
        );
    }

    #[test]
    fn fsm10_errors_inside_the_root_are_recorded_for_both_sinks() {
        let input = b"<FatturaElettronicaSemplificata versione=\"FSM10\"><FatturaElettronicaBody><DatiBeniServizi><Descrizione>&nope;</Descrizione></DatiBeniServizi></FatturaElettronicaBody></FatturaElettronicaSemplificata>";
        let mut borrowed = Parser::new(Reader::new(input, Limits::default()), borrowed_chunk);
        assert_eq!(
            borrowed
                .parse_semplificata_document()
                .unwrap_err()
                .to_string(),
            "undefined XML entity reference"
        );
        let mut owned = Parser::new(Reader::new(input, Limits::default()), owned_chunk);
        assert_eq!(
            owned.parse_semplificata_document().unwrap_err().to_string(),
            "undefined XML entity reference"
        );
    }

    #[test]
    fn whitespace_normalization_returns_borrowed_when_unchanged() {
        let source = String::from("plain text");
        let normalized = normalize_whitespace(Cow::Borrowed(source.as_str()));
        assert_eq!(normalized, "plain text");
        assert_eq!(normalized.as_ptr(), source.as_ptr());
        let source = String::from("two words");
        let collapsed = collapse_whitespace(Cow::Borrowed(source.as_str()));
        assert_eq!(collapsed, "two words");
        assert_eq!(collapsed.as_ptr(), source.as_ptr());

        assert_eq!(normalize_whitespace(Cow::Borrowed("a\tb\nc\rd")), "a b c d");
        assert_eq!(normalize_whitespace(Cow::Borrowed("café\n")), "café ");
        assert_eq!(
            collapse_whitespace(Cow::Borrowed("  a\t b\n  c  ")),
            "a b c"
        );
        assert_eq!(collapse_whitespace(Cow::Borrowed(" \t\n ")), "");
        assert_eq!(collapse_whitespace(Cow::Borrowed("a  b")), "a b");
        assert_eq!(collapse_whitespace(Cow::Borrowed("a ")), "a");
        assert_eq!(collapse_whitespace(Cow::Borrowed(" a")), "a");
        assert_eq!(collapse_whitespace(Cow::Borrowed("café à\n")), "café à");
    }

    #[test]
    fn valid_document_exercises_the_successful_parser_paths() {
        let document = super::parse(
            b"<FatturaElettronica versione=\"FPR12\"><FatturaElettronicaHeader><SoggettoEmittente>A&amp;B</SoggettoEmittente></FatturaElettronicaHeader><FatturaElettronicaBody><DatiGenerali><DatiGeneraliDocumento><Causale>x</Causale></DatiGeneraliDocumento></DatiGenerali><DatiBeniServizi><DettaglioLinee><Descrizione>  y  </Descrizione><PrezzoTotale>1.00</PrezzoTotale></DettaglioLinee></DatiBeniServizi></FatturaElettronicaBody></FatturaElettronica>",
        )
        .unwrap();
        assert_eq!(
            document
                .header
                .as_ref()
                .unwrap()
                .soggetto_emittente
                .as_deref(),
            Some("A&B")
        );
        assert_eq!(
            document.bodies[0]
                .dati_beni_servizi
                .as_ref()
                .unwrap()
                .dettaglio_linee[0]
                .descrizione
                .as_deref(),
            Some("  y  ")
        );
        let simplified = super::parse_semplificata(
            b"<FatturaElettronicaSemplificata versione=\"FSM10\"><FatturaElettronicaBody><DatiBeniServizi><Descrizione>z</Descrizione></DatiBeniServizi></FatturaElettronicaBody></FatturaElettronicaSemplificata>",
        )
        .unwrap();
        assert_eq!(
            simplified.bodies[0].dati_beni_servizi[0]
                .descrizione
                .as_deref(),
            Some("z")
        );
    }

    #[test]
    fn owned_reader_text_is_rejected_when_not_utf8() {
        let mut value: Option<Text<'static>> = None;
        assert_eq!(
            take_text(&mut value, owned_text(&[0xff]), owned_chunk)
                .unwrap_err()
                .to_string(),
            "text is not valid UTF-8"
        );
        assert_eq!(
            take_text(&mut value, owned_text(&[0xff]), borrowed_chunk)
                .unwrap_err()
                .to_string(),
            "text is not valid UTF-8"
        );
    }
}
