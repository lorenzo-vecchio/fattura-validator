//! Integration tests for the typed FSM10 simplified-invoice model (E2.3).
//!
//! The verified tree and the resolution of every `[?]` marker of `P1 §6.1`
//! live in `docs/fsm10-tree.md`. Fixtures live in `tests/data/fsm10/`; every
//! assertion names the XML node it covers so a failure points at the schema.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::assert_is_empty
)]

use fattura_core::model::{
    CivilDate, ModelError, ParsedDocument, SemplificataDocument, parse, parse_any,
    parse_semplificata,
};
use fattura_core::num::{Amount, Rate};
use fattura_core::xml::RootKind;

fn amount2(text: &str) -> Amount {
    Amount::parse_amount2(text).unwrap()
}

fn rate(text: &str) -> Rate {
    Rate::parse(text).unwrap()
}

fn complete_document() -> SemplificataDocument<'static> {
    parse_semplificata(include_bytes!("data/fsm10/complete.xml")).unwrap()
}

#[test]
fn parses_the_minimal_fsm10_fixture() {
    let document = parse_semplificata(include_bytes!("data/fsm10/minimal.xml")).unwrap();
    assert_eq!(document.versione.as_deref(), Some("FSM10"));
    assert!(document.sistema_emittente.is_none());
    assert!(!document.signature);
    assert!(document.unknown.is_empty());

    let header = document.header.as_ref().unwrap();
    let transmission = header.dati_trasmissione.as_ref().unwrap();
    assert_eq!(
        transmission
            .id_trasmittente
            .as_ref()
            .unwrap()
            .id_paese
            .as_deref(),
        Some("IT")
    );
    assert_eq!(
        transmission
            .id_trasmittente
            .as_ref()
            .unwrap()
            .id_codice
            .as_deref(),
        Some("01234567890")
    );
    assert_eq!(transmission.progressivo_invio.as_deref(), Some("00001"));
    assert_eq!(transmission.formato_trasmissione.as_deref(), Some("FSM10"));
    assert_eq!(transmission.codice_destinatario.as_deref(), Some("ABC1234"));
    assert!(transmission.pec_destinatario.is_none());

    let seller = header.cedente_prestatore.as_ref().unwrap();
    assert_eq!(
        seller.id_fiscale_iva.as_ref().unwrap().id_paese.as_deref(),
        Some("IT")
    );
    assert_eq!(
        seller.denominazione.as_deref(),
        Some("Fornitore Semplificato")
    );
    assert!(seller.codice_fiscale.is_none());
    assert!(seller.nome.is_none());
    assert!(seller.cognome.is_none());
    assert!(seller.stabile_organizzazione.is_none());
    assert!(seller.rappresentante_fiscale.is_none());
    assert!(seller.iscrizione_rea.is_none());
    assert_eq!(seller.regime_fiscale.as_deref(), Some("RF01"));
    let seller_address = seller.sede.as_ref().unwrap();
    assert_eq!(seller_address.indirizzo.as_deref(), Some("Via Roma 1"));
    assert_eq!(seller_address.cap.as_deref(), Some("00100"));
    assert_eq!(seller_address.comune.as_deref(), Some("Roma"));
    assert_eq!(seller_address.nazione.as_deref(), Some("IT"));

    let buyer = header.cessionario_committente.as_ref().unwrap();
    let fiscal = buyer.identificativi_fiscali.as_ref().unwrap();
    assert!(fiscal.id_fiscale_iva.is_none());
    assert_eq!(fiscal.codice_fiscale.as_deref(), Some("RSSMRA80A01H501U"));
    let other = buyer.altri_dati_identificativi.as_ref().unwrap();
    assert_eq!(other.denominazione.as_deref(), Some("Cliente Privato"));
    assert!(other.nome.is_none());
    assert!(other.cognome.is_none());
    assert!(other.stabile_organizzazione.is_none());
    assert!(other.rappresentante_fiscale.is_none());
    assert_eq!(other.sede.as_ref().unwrap().cap.as_deref(), Some("20100"));
    assert!(header.soggetto_emittente.is_none());

    assert_eq!(document.bodies.len(), 1);
    let body = &document.bodies[0];
    let general = body.dati_generali.as_ref().unwrap();
    let document_data = general.dati_generali_documento.as_ref().unwrap();
    assert_eq!(document_data.tipo_documento.as_deref(), Some("TD07"));
    assert_eq!(document_data.divisa.as_deref(), Some("EUR"));
    assert_eq!(
        document_data.data,
        Some(CivilDate::from_ymd(2026, 12, 20).unwrap())
    );
    assert_eq!(document_data.numero.as_deref(), Some("1/2026"));
    assert!(document_data.bollo_virtuale.is_none());
    assert!(general.dati_fattura_rettificata.is_none());

    assert_eq!(body.dati_beni_servizi.len(), 1);
    let block = &body.dati_beni_servizi[0];
    assert_eq!(block.descrizione.as_deref(), Some("Consulenza"));
    assert_eq!(block.importo, Some(amount2("100.00")));
    let vat = block.dati_iva.as_ref().unwrap();
    assert_eq!(vat.imposta, Some(amount2("22.00")));
    assert_eq!(vat.aliquota, Some(rate("22.00")));
    assert!(block.natura.is_none());
    assert!(block.riferimento_normativo.is_none());
    assert!(body.allegati.is_empty());
}

#[test]
fn complete_fsm10_header() {
    let document = complete_document();
    assert_eq!(document.versione.as_deref(), Some("FSM10"));
    assert_eq!(document.sistema_emittente.as_deref(), Some("TEST"));
    assert!(document.signature);

    let header = document.header.as_ref().unwrap();
    let transmission = header.dati_trasmissione.as_ref().unwrap();
    assert_eq!(
        transmission.pec_destinatario.as_deref(),
        Some("destinatario@example.it")
    );

    let seller = header.cedente_prestatore.as_ref().unwrap();
    assert_eq!(seller.codice_fiscale.as_deref(), Some("01234567890"));
    assert_eq!(
        seller.denominazione.as_deref(),
        Some("Fornitore Semplificato S.r.l.")
    );
    assert_eq!(seller.nome.as_deref(), Some("Mario"));
    assert_eq!(seller.cognome.as_deref(), Some("Rossi"));
    let address = seller.sede.as_ref().unwrap();
    assert_eq!(address.numero_civico.as_deref(), Some("10/A"));
    assert_eq!(address.provincia.as_deref(), Some("RM"));
    assert!(seller.stabile_organizzazione.is_some());

    let representative = seller.rappresentante_fiscale.as_ref().unwrap();
    assert_eq!(
        representative
            .id_fiscale_iva
            .as_ref()
            .unwrap()
            .id_codice
            .as_deref(),
        Some("09876543210")
    );
    assert_eq!(
        representative.denominazione.as_deref(),
        Some("Rappresentante Venditore S.r.l.")
    );
    assert_eq!(representative.nome.as_deref(), Some("Luigi"));
    assert_eq!(representative.cognome.as_deref(), Some("Bianchi"));

    let rea = seller.iscrizione_rea.as_ref().unwrap();
    assert_eq!(rea.ufficio.as_deref(), Some("RM"));
    assert_eq!(rea.numero_rea.as_deref(), Some("123456"));
    assert_eq!(rea.capitale_sociale, Some(amount2("10000.00")));
    assert_eq!(rea.socio_unico.as_deref(), Some("SU"));
    assert_eq!(rea.stato_liquidazione.as_deref(), Some("LN"));
    assert_eq!(seller.regime_fiscale.as_deref(), Some("RF01"));

    let buyer = header.cessionario_committente.as_ref().unwrap();
    let fiscal = buyer.identificativi_fiscali.as_ref().unwrap();
    assert_eq!(
        fiscal.id_fiscale_iva.as_ref().unwrap().id_paese.as_deref(),
        Some("IT")
    );
    assert_eq!(fiscal.codice_fiscale.as_deref(), Some("RSSMRA80A01H501U"));
    let other = buyer.altri_dati_identificativi.as_ref().unwrap();
    assert_eq!(other.denominazione.as_deref(), Some("Cliente Privato"));
    assert_eq!(other.nome.as_deref(), Some("Mario"));
    assert_eq!(other.cognome.as_deref(), Some("Rossi"));
    assert_eq!(
        other.sede.as_ref().unwrap().comune.as_deref(),
        Some("Milano")
    );
    assert_eq!(
        other
            .stabile_organizzazione
            .as_ref()
            .unwrap()
            .cap
            .as_deref(),
        Some("10100")
    );
    let buyer_representative = other.rappresentante_fiscale.as_ref().unwrap();
    assert_eq!(
        buyer_representative
            .id_fiscale_iva
            .as_ref()
            .unwrap()
            .id_codice
            .as_deref(),
        Some("10987654321")
    );
    assert_eq!(
        buyer_representative.denominazione.as_deref(),
        Some("Rappresentante Cliente S.r.l.")
    );
    assert_eq!(buyer_representative.nome.as_deref(), Some("Anna"));
    assert_eq!(buyer_representative.cognome.as_deref(), Some("Verdi"));
    assert_eq!(header.soggetto_emittente.as_deref(), Some("TZ"));
}

#[test]
fn complete_fsm10_body() {
    let document = complete_document();
    assert_eq!(document.bodies.len(), 1);
    let body = &document.bodies[0];

    let general = body.dati_generali.as_ref().unwrap();
    let document_data = general.dati_generali_documento.as_ref().unwrap();
    assert_eq!(document_data.tipo_documento.as_deref(), Some("TD08"));
    assert_eq!(document_data.divisa.as_deref(), Some("EUR"));
    assert_eq!(
        document_data.data,
        Some(CivilDate::from_ymd(2026, 12, 20).unwrap())
    );
    assert_eq!(document_data.numero.as_deref(), Some("2/2026"));
    assert_eq!(document_data.bollo_virtuale.as_deref(), Some("SI"));

    let corrected = general.dati_fattura_rettificata.as_ref().unwrap();
    assert_eq!(corrected.numero_fr.as_deref(), Some("1/2026"));
    assert_eq!(
        corrected.data_fr,
        Some(CivilDate::from_ymd(2026, 12, 1).unwrap())
    );
    assert_eq!(
        corrected.elementi_rettificati.as_deref(),
        Some("Importo rettificato & descrizione")
    );

    assert_eq!(body.dati_beni_servizi.len(), 2);
    let first = &body.dati_beni_servizi[0];
    assert_eq!(first.descrizione.as_deref(), Some("Prima prestazione"));
    assert_eq!(first.importo, Some(amount2("100.00")));
    assert_eq!(
        first.dati_iva.as_ref().unwrap().imposta,
        Some(amount2("22.00"))
    );
    assert_eq!(
        first.dati_iva.as_ref().unwrap().aliquota,
        Some(rate("22.00"))
    );
    assert_eq!(first.natura.as_deref(), Some("N1"));
    assert_eq!(first.riferimento_normativo.as_deref(), Some("Art. 1"));

    let second = &body.dati_beni_servizi[1];
    assert_eq!(second.descrizione.as_deref(), Some("Seconda prestazione"));
    assert_eq!(second.importo, Some(amount2("50.00")));
    let empty_vat = second.dati_iva.as_ref().unwrap();
    assert!(empty_vat.imposta.is_none());
    assert!(empty_vat.aliquota.is_none());
    assert!(second.natura.is_none());
    assert!(second.riferimento_normativo.is_none());

    assert_eq!(body.allegati.len(), 1);
    let attachment = &body.allegati[0];
    assert_eq!(attachment.nome_attachment.as_deref(), Some("allegato.txt"));
    assert_eq!(attachment.algoritmo_compressione.as_deref(), Some("ZIP"));
    assert_eq!(attachment.formato_attachment.as_deref(), Some("TXT"));
    assert_eq!(
        attachment.descrizione_attachment.as_deref(),
        Some("Allegato di prova")
    );
    assert_eq!(attachment.attachment.as_deref(), Some("SGVsbG8="));

    assert_eq!(document.unknown.len(), 1);
    let unknown = &document.unknown[0];
    assert_eq!(unknown.name().local(), b"ElementoSconosciuto");
    let source = include_bytes!("data/fsm10/complete.xml");
    let needle = b"<ElementoSconosciuto";
    let expected = source
        .windows(needle.len())
        .position(|window| window == needle)
        .unwrap();
    assert_eq!(usize::try_from(unknown.offset()).unwrap(), expected);
    assert_eq!(unknown.depth(), 3);
}

#[test]
fn parses_the_fsm10_lotto_in_order() {
    let document = parse_semplificata(include_bytes!("data/fsm10/lotto.xml")).unwrap();
    assert_eq!(document.bodies.len(), 2);
    let numbers: Vec<&str> = document
        .bodies
        .iter()
        .map(|body| {
            body.dati_generali
                .as_ref()
                .unwrap()
                .dati_generali_documento
                .as_ref()
                .unwrap()
                .numero
                .as_deref()
                .unwrap()
        })
        .collect();
    assert_eq!(numbers, ["BODY-1", "BODY-2"]);
    assert_eq!(document.bodies[0].dati_beni_servizi.len(), 1);
    assert_eq!(document.bodies[1].dati_beni_servizi.len(), 2);
    assert_eq!(
        document.bodies[1].dati_beni_servizi[1]
            .descrizione
            .as_deref(),
        Some("Secondo corpo B")
    );
    assert!(
        document.bodies[1].dati_beni_servizi[1]
            .dati_iva
            .as_ref()
            .unwrap()
            .imposta
            .is_none()
    );
}

#[test]
fn parses_the_three_body_fsm10_lotto_in_order() {
    let document = parse_semplificata(include_bytes!("data/fsm10/lotto_three_bodies.xml")).unwrap();
    assert_eq!(document.bodies.len(), 3);
    let numbers: Vec<&str> = document
        .bodies
        .iter()
        .map(|body| {
            body.dati_generali
                .as_ref()
                .unwrap()
                .dati_generali_documento
                .as_ref()
                .unwrap()
                .numero
                .as_deref()
                .unwrap()
        })
        .collect();
    assert_eq!(numbers, ["FSM-1", "FSM-2", "FSM-3"]);
    let counts: Vec<usize> = document
        .bodies
        .iter()
        .map(|body| body.dati_beni_servizi.len())
        .collect();
    assert_eq!(counts, [1, 2, 3]);
    assert_eq!(
        document.bodies[2].dati_beni_servizi[2]
            .descrizione
            .as_deref(),
        Some("Terzo corpo C")
    );
}

#[test]
fn fsm10_malformed_value_in_body_2_does_not_hide_body_3() {
    let document = parse_semplificata(
        br#"<FatturaElettronicaSemplificata versione="FSM10">
<FatturaElettronicaBody><DatiGenerali><DatiGeneraliDocumento><Data>2024-07-01</Data><Numero>1</Numero></DatiGeneraliDocumento></DatiGenerali><DatiBeniServizi><Descrizione>uno</Descrizione><Importo>10.00</Importo><DatiIVA><Imposta>2.20</Imposta><Aliquota>22.00</Aliquota></DatiIVA></DatiBeniServizi></FatturaElettronicaBody>
<FatturaElettronicaBody><DatiGenerali><DatiGeneraliDocumento><Data>2023-02-29</Data><Numero>2</Numero></DatiGeneraliDocumento></DatiGenerali><DatiBeniServizi><Descrizione>due</Descrizione><Importo>abc</Importo><DatiIVA><Imposta>abc</Imposta><Aliquota>101.00</Aliquota></DatiIVA></DatiBeniServizi></FatturaElettronicaBody>
<FatturaElettronicaBody><DatiGenerali><DatiGeneraliDocumento><Data>2024-07-03</Data><Numero>3</Numero></DatiGeneraliDocumento></DatiGenerali><DatiBeniServizi><Descrizione>tre</Descrizione><Importo>30.00</Importo><DatiIVA><Imposta>6.60</Imposta><Aliquota>22.00</Aliquota></DatiIVA></DatiBeniServizi></FatturaElettronicaBody>
</FatturaElettronicaSemplificata>"#,
    )
    .unwrap();
    assert_eq!(document.bodies.len(), 3);
    assert_eq!(
        document.bodies[1]
            .dati_generali
            .as_ref()
            .unwrap()
            .dati_generali_documento
            .as_ref()
            .unwrap()
            .data,
        None
    );
    assert_eq!(document.bodies[1].dati_beni_servizi[0].importo, None);
    assert_eq!(
        document.bodies[2]
            .dati_generali
            .as_ref()
            .unwrap()
            .dati_generali_documento
            .as_ref()
            .unwrap()
            .data,
        Some(CivilDate::from_ymd(2024, 7, 3).unwrap())
    );
    assert_eq!(
        document.bodies[2].dati_beni_servizi[0].importo,
        Some(amount2("30.00"))
    );
}

#[test]
fn unknown_elements_are_retained_in_every_fsm10_container() {
    let document = parse_semplificata(include_bytes!("data/fsm10/unknown_everywhere.xml")).unwrap();
    assert_eq!(document.unknown.len(), 14);
    assert_eq!(document.unknown[0].name().local(), b"IgnotoRadice");
    let source = include_bytes!("data/fsm10/unknown_everywhere.xml");
    let needle = b"<IgnotoRadice";
    let expected = source
        .windows(needle.len())
        .position(|window| window == needle)
        .unwrap();
    assert_eq!(
        usize::try_from(document.unknown[0].offset()).unwrap(),
        expected
    );
    assert_eq!(document.unknown[0].depth(), 2);
    let names: Vec<&[u8]> = document
        .unknown
        .iter()
        .map(|unknown| unknown.name().local())
        .collect();
    for expected in [
        b"IgnotoHeader".as_slice(),
        b"IgnotoTrasmissione".as_slice(),
        b"IgnotoCedente".as_slice(),
        b"IgnotoRappresentante".as_slice(),
        b"IgnotoCessionario".as_slice(),
        b"IgnotoIdentificativi".as_slice(),
        b"IgnotoAltriDati".as_slice(),
        b"IgnotoBody".as_slice(),
        b"IgnotoDatiGenerali".as_slice(),
        b"IgnotoDocumento".as_slice(),
        b"IgnotoRettificata".as_slice(),
        b"IgnotoBeniServizi".as_slice(),
        b"IgnotoDatiIva".as_slice(),
    ] {
        assert!(names.contains(&expected), "{expected:?}");
    }
    assert_eq!(document.bodies.len(), 1);
}

#[test]
fn cross_format_roots_are_reported_explicitly() {
    let ordinary = include_bytes!("data/model/minimal.xml");
    let simplified = include_bytes!("data/fsm10/minimal.xml");

    let error = parse_semplificata(ordinary).unwrap_err();
    assert!(matches!(
        error,
        ModelError::FormatMismatch {
            expected: RootKind::Simplified,
            found: RootKind::Invoice
        }
    ));
    let message = error.to_string();
    assert!(message.contains("FatturaElettronicaSemplificata (FSM10)"));
    assert!(message.contains("FatturaElettronica (FPA12/FPR12)"));

    let error = parse(simplified).unwrap_err();
    assert!(matches!(
        error,
        ModelError::FormatMismatch {
            expected: RootKind::Invoice,
            found: RootKind::Simplified
        }
    ));
    assert!(error.to_string().contains("cross-format input"));

    assert!(matches!(
        parse_any(ordinary).unwrap(),
        ParsedDocument::Ordinaria(_)
    ));
    assert!(matches!(
        parse_any(simplified).unwrap(),
        ParsedDocument::Semplificata(_)
    ));

    for error in [
        parse(b"<Altro versione=\"FSM10\"/>").unwrap_err(),
        parse_semplificata(b"<Altro versione=\"FSM10\"/>").unwrap_err(),
        parse_any(b"<Altro versione=\"FSM10\"/>").unwrap_err(),
    ] {
        assert!(matches!(error, ModelError::UnsupportedRoot));
        assert!(error.to_string().contains("unsupported root element"));
    }
}

#[test]
fn fsm10_missing_root_malformed_and_truncated_are_typed_errors() {
    for error in [
        parse_semplificata(b"").unwrap_err(),
        parse_semplificata(b"  \n<?xml version=\"1.0\"?>").unwrap_err(),
        parse_any(b"").unwrap_err(),
    ] {
        assert!(matches!(error, ModelError::MissingRoot));
    }

    let malformed = parse_semplificata(b"<").unwrap_err();
    assert!(matches!(malformed, ModelError::Xml(_)));
    assert!(std::error::Error::source(&malformed).is_some());
    assert!(matches!(parse_any(b"<").unwrap_err(), ModelError::Xml(_)));

    let truncated =
        parse_semplificata(b"<FatturaElettronicaSemplificata versione=\"FSM10\"><FatturaElettronicaHeader><DatiTrasmissione>")
            .unwrap_err();
    assert!(matches!(truncated, ModelError::Xml(_)));
}

#[test]
fn fsm10_invalid_numeric_and_date_values_become_none() {
    let document = parse_semplificata(
        br#"<FatturaElettronicaSemplificata versione="FSM10">
<FatturaElettronicaHeader><CedentePrestatore><IdFiscaleIVA><IdPaese>IT</IdPaese><IdCodice>01234567890</IdCodice></IdFiscaleIVA><Denominazione>x</Denominazione><Sede><Indirizzo>v</Indirizzo><CAP>00100</CAP><Comune>Roma</Comune><Nazione>IT</Nazione></Sede><RegimeFiscale>RF01</RegimeFiscale></CedentePrestatore></FatturaElettronicaHeader>
<FatturaElettronicaBody><DatiGenerali><DatiGeneraliDocumento><Data>2023-02-29</Data></DatiGeneraliDocumento><DatiFatturaRettificata><DataFR>2023-02-29</DataFR></DatiFatturaRettificata></DatiGenerali>
<DatiBeniServizi><Importo>abc</Importo><DatiIVA><Imposta>abc</Imposta><Aliquota>101.00</Aliquota></DatiIVA></DatiBeniServizi></FatturaElettronicaBody>
</FatturaElettronicaSemplificata>"#,
    )
    .unwrap();
    let body = &document.bodies[0];
    let general = body.dati_generali.as_ref().unwrap();
    assert_eq!(general.dati_generali_documento.as_ref().unwrap().data, None);
    assert_eq!(
        general.dati_fattura_rettificata.as_ref().unwrap().data_fr,
        None
    );
    let block = &body.dati_beni_servizi[0];
    assert_eq!(block.importo, None);
    let vat = block.dati_iva.as_ref().unwrap();
    assert_eq!(vat.imposta, None);
    assert_eq!(vat.aliquota, None);
}

#[test]
fn fsm10_accepts_a_prefixed_root_and_decodes_entities_in_cdata() {
    let document = parse_semplificata(
        br#"<p:FatturaElettronicaSemplificata xmlns:p="urn:x" versione="FSM10" SistemaEmittente="X">
<FatturaElettronicaBody><DatiBeniServizi><Descrizione><![CDATA[a&]]>b</Descrizione><DatiIVA/></DatiBeniServizi></FatturaElettronicaBody>
</p:FatturaElettronicaSemplificata>"#,
    )
    .unwrap();
    assert_eq!(document.versione.as_deref(), Some("FSM10"));
    assert_eq!(document.sistema_emittente.as_deref(), Some("X"));
    let block = &document.bodies[0].dati_beni_servizi[0];
    assert_eq!(block.descrizione.as_deref(), Some("a&b"));
    assert!(block.dati_iva.as_ref().unwrap().imposta.is_none());
    assert!(block.importo.is_none());
}

#[test]
fn fsm10_empty_root_has_no_children_but_keeps_attributes() {
    let document =
        parse_semplificata(br#"<FatturaElettronicaSemplificata versione="FSM10"/>"#).unwrap();
    assert_eq!(document.versione.as_deref(), Some("FSM10"));
    assert!(document.header.is_none());
    assert!(document.bodies.is_empty());
    assert!(document.unknown.is_empty());
}

#[test]
fn model_error_variants_render_including_format_mismatch() {
    let errors = [
        ModelError::MissingRoot,
        ModelError::UnsupportedRoot,
        ModelError::UnexpectedElement,
        ModelError::UnexpectedEof,
        ModelError::UndefinedEntity,
        ModelError::InvalidUtf8,
        ModelError::FormatMismatch {
            expected: RootKind::Invoice,
            found: RootKind::Simplified,
        },
        ModelError::FormatMismatch {
            expected: RootKind::Simplified,
            found: RootKind::Invoice,
        },
    ];
    for error in errors {
        assert!(!error.to_string().is_empty());
        assert!(std::error::Error::source(&error).is_none());
    }
}

#[test]
fn fsm10_document_value_is_reported() {
    let size = std::mem::size_of::<SemplificataDocument<'static>>();
    assert!(size <= 16_384, "SemplificataDocument is {size} bytes");
    println!("SemplificataDocument<'_>: {size} bytes");
}
