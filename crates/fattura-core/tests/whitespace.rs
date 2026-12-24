//! XML Schema whitespace semantics for model text leaves (E2.5).
//!
//! `P1 §7.3` item 5 and `P3 §8` plumbing item 5: never trim arbitrary values;
//! `normalizedString` replaces `\t`, `\n`, `\r` with a space, and only
//! `TitoloType` uses `whiteSpace=collapse`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::assert_is_empty
)]

use std::borrow::Cow;

use fattura_core::model::{parse, parse_semplificata};

fn ordinary(document_fragment: &str) -> Vec<u8> {
    format!(
        "<FatturaElettronica versione=\"FPR12\"><FatturaElettronicaHeader><DatiTrasmissione><DatiTrasmissione/></DatiTrasmissione><CedentePrestatore><DatiAnagrafici><Anagrafica><Denominazione>Fornitore</Denominazione><Titolo>{}</Titolo></Anagrafica></DatiAnagrafici></CedentePrestatore></FatturaElettronicaHeader><FatturaElettronicaBody>{}</FatturaElettronicaBody></FatturaElettronica>",
        document_fragment
            .split("|||")
            .next()
            .unwrap_or_default(),
        document_fragment
            .split("|||")
            .nth(1)
            .unwrap_or_default()
    )
    .into_bytes()
}

#[test]
fn descrizione_and_causale_never_trim_and_replace_xml_whitespace() {
    let input = ordinary(
        "  Sig.\\t  Dott.\\n |||<DatiGenerali><DatiGeneraliDocumento><Causale>  Nota\\t1\\n2  </Causale></DatiGeneraliDocumento></DatiGenerali><DatiBeniServizi><DettaglioLinee><Descrizione>  Servizio\\t di\\nconsulenza  </Descrizione><Quantita>1.00</Quantita><PrezzoUnitario>10.00</PrezzoUnitario><PrezzoTotale>10.00</PrezzoTotale><AliquotaIVA>22.00</AliquotaIVA></DettaglioLinee><DatiRiepilogo><AliquotaIVA>22.00</AliquotaIVA><ImponibileImporto>10.00</ImponibileImporto><Imposta>2.20</Imposta></DatiRiepilogo></DatiBeniServizi>",
    );
    // Unescape the literal backslashes used to keep the Rust string readable.
    let input = core::str::from_utf8(&input)
        .unwrap()
        .replace("\\t", "\t")
        .replace("\\n", "\n")
        .into_bytes();
    let document = parse(&input).unwrap();
    let line = &document.bodies[0]
        .dati_beni_servizi
        .as_ref()
        .unwrap()
        .dettaglio_linee[0];
    assert_eq!(
        line.descrizione.as_deref(),
        Some("  Servizio  di consulenza  ")
    );
    let general = document.bodies[0]
        .dati_generali
        .as_ref()
        .unwrap()
        .dati_generali_documento
        .as_ref()
        .unwrap();
    assert_eq!(general.causale[0], "  Nota 1 2  ");
}

#[test]
fn cdata_and_entity_newlines_are_also_normalized() {
    let input = b"<FatturaElettronica versione=\"FPR12\"><FatturaElettronicaBody><DatiGenerali><DatiGeneraliDocumento><Causale><![CDATA[a\nb]]>&#10;c</Causale></DatiGeneraliDocumento></DatiGenerali></FatturaElettronicaBody></FatturaElettronica>";
    let document = parse(input).unwrap();
    let general = document.bodies[0]
        .dati_generali
        .as_ref()
        .unwrap()
        .dati_generali_documento
        .as_ref()
        .unwrap();
    assert_eq!(general.causale[0], "a b c");
}

#[test]
fn titolo_uses_collapse_and_collapse_is_reserved_for_titles() {
    let input = ordinary(
        "  Sig.\\t  Dott.\\n |||<DatiPagamento><DettaglioPagamento><TitoloQuietanzante>  Sig.ra\\n  Rosa  </TitoloQuietanzante></DettaglioPagamento></DatiPagamento>",
    );
    let input = core::str::from_utf8(&input)
        .unwrap()
        .replace("\\t", "\t")
        .replace("\\n", "\n")
        .into_bytes();
    let document = parse(&input).unwrap();
    let titolo = &document
        .header
        .as_ref()
        .unwrap()
        .cedente_prestatore
        .as_ref()
        .unwrap()
        .dati_anagrafici
        .as_ref()
        .unwrap()
        .anagrafica
        .as_ref()
        .unwrap()
        .titolo;
    assert_eq!(titolo.as_deref(), Some("Sig. Dott."));
    let title_payment = &document.bodies[0].dati_pagamento[0].dettaglio_pagamento[0];
    assert_eq!(
        title_payment.titolo_quietanzante.as_deref(),
        Some("Sig.ra Rosa")
    );
    // No adjacent spaces remain in the collapsed value.
    assert!(
        !title_payment
            .titolo_quietanzante
            .as_deref()
            .unwrap()
            .contains("  ")
    );
}

#[test]
fn title_collapse_handles_whitespace_only_and_empty_values() {
    let input = ordinary(
        " |||<DatiGenerali><DatiGeneraliDocumento><Causale/></DatiGeneraliDocumento></DatiGenerali>",
    );
    let document = parse(&input).unwrap();
    assert_eq!(
        document
            .header
            .as_ref()
            .unwrap()
            .cedente_prestatore
            .as_ref()
            .unwrap()
            .dati_anagrafici
            .as_ref()
            .unwrap()
            .anagrafica
            .as_ref()
            .unwrap()
            .titolo
            .as_deref(),
        Some("")
    );

    let input = ordinary(
        "  \\t\\n  |||<DatiGenerali><DatiGeneraliDocumento><Causale/></DatiGeneraliDocumento></DatiGenerali>",
    );
    let input = core::str::from_utf8(&input)
        .unwrap()
        .replace("\\t", "\t")
        .replace("\\n", "\n")
        .into_bytes();
    let document = parse(&input).unwrap();
    assert_eq!(
        document
            .header
            .as_ref()
            .unwrap()
            .cedente_prestatore
            .as_ref()
            .unwrap()
            .dati_anagrafici
            .as_ref()
            .unwrap()
            .anagrafica
            .as_ref()
            .unwrap()
            .titolo
            .as_deref(),
        Some("")
    );
}

#[test]
fn values_without_xml_whitespace_stay_borrowed_from_the_input() {
    let input = b"<FatturaElettronica versione=\"FPR12\"><FatturaElettronicaBody><DatiGenerali><DatiGeneraliDocumento><Causale>Causale</Causale></DatiGeneraliDocumento></DatiGenerali><DatiBeniServizi><DettaglioLinee><Descrizione>Servizio</Descrizione><PrezzoTotale>10.00</PrezzoTotale><AliquotaIVA>22.00</AliquotaIVA></DettaglioLinee></DatiBeniServizi></FatturaElettronicaBody></FatturaElettronica>";
    let document = parse(input).unwrap();
    let line = &document.bodies[0]
        .dati_beni_servizi
        .as_ref()
        .unwrap()
        .dettaglio_linee[0];
    let descrizione = line.descrizione.as_ref().unwrap();
    assert!(matches!(descrizione, Cow::Borrowed(_)));
    let range = input.as_ptr_range();
    assert!(range.contains(&descrizione.as_bytes().as_ptr()));

    let general = document.bodies[0]
        .dati_generali
        .as_ref()
        .unwrap()
        .dati_generali_documento
        .as_ref()
        .unwrap();
    let causale = &general.causale[0];
    assert!(matches!(causale, Cow::Borrowed(_)));
    assert!(range.contains(&causale.as_bytes().as_ptr()));
}

#[test]
fn numeric_and_date_leaves_are_not_trimmed() {
    let input = b"<FatturaElettronica versione=\"FPR12\"><FatturaElettronicaBody><DatiGenerali><DatiGeneraliDocumento><Data> 2026-12-24 </Data></DatiGeneraliDocumento></DatiGenerali><DatiBeniServizi><DettaglioLinee><Descrizione>x</Descrizione><Quantita>1.00 </Quantita><PrezzoUnitario> 10.00</PrezzoUnitario><PrezzoTotale>10.00\n</PrezzoTotale><AliquotaIVA> 22.00</AliquotaIVA></DettaglioLinee></DatiBeniServizi></FatturaElettronicaBody></FatturaElettronica>";
    let document = parse(input).unwrap();
    let general = document.bodies[0]
        .dati_generali
        .as_ref()
        .unwrap()
        .dati_generali_documento
        .as_ref()
        .unwrap();
    assert_eq!(general.data, None);
    let line = &document.bodies[0]
        .dati_beni_servizi
        .as_ref()
        .unwrap()
        .dettaglio_linee[0];
    assert_eq!(line.quantita, None);
    assert_eq!(line.prezzo_unitario, None);
    assert_eq!(line.prezzo_totale, None);
    assert_eq!(line.aliquota_iva, None);

    let missing = b"<FatturaElettronica versione=\"FPR12\"><FatturaElettronicaBody><DatiGenerali><DatiGeneraliDocumento><Causale> </Causale></DatiGeneraliDocumento></DatiGenerali></FatturaElettronicaBody></FatturaElettronica>";
    let document = parse(missing).unwrap();
    assert_eq!(
        document.bodies[0]
            .dati_generali
            .as_ref()
            .unwrap()
            .dati_generali_documento
            .as_ref()
            .unwrap()
            .causale[0],
        " "
    );
}

#[test]
fn email_and_enumeration_leaves_are_kept_verbatim() {
    let input = b"<FatturaElettronica versione=\"FPR12\"><FatturaElettronicaHeader><DatiTrasmissione><ContattiTrasmittente><Email>a\tb@example.it</Email></ContattiTrasmittente></DatiTrasmissione></FatturaElettronicaHeader><FatturaElettronicaBody><DatiGenerali><DatiGeneraliDocumento><TipoDocumento>TD01</TipoDocumento><Causale>x\t</Causale></DatiGeneraliDocumento></DatiGenerali></FatturaElettronicaBody></FatturaElettronica>";
    let document = parse(input).unwrap();
    let transmission = document
        .header
        .as_ref()
        .unwrap()
        .dati_trasmissione
        .as_ref()
        .unwrap();
    assert_eq!(
        transmission
            .contatti_trasmittente
            .as_ref()
            .unwrap()
            .email
            .as_deref(),
        Some("a\tb@example.it")
    );
    let general = document.bodies[0]
        .dati_generali
        .as_ref()
        .unwrap()
        .dati_generali_documento
        .as_ref()
        .unwrap();
    assert_eq!(general.tipo_documento.as_deref(), Some("TD01"));
    // Causale is a normalizedString: the tab becomes a space.
    assert_eq!(general.causale[0], "x ");
}

#[test]
fn fsm10_text_leaves_use_the_same_normalization() {
    let input = "<FatturaElettronicaSemplificata versione=\"FSM10\"><FatturaElettronicaBody><DatiGenerali><DatiGeneraliDocumento><Numero>1\n2</Numero></DatiGeneraliDocumento><DatiFatturaRettificata><NumeroFR>a\tb</NumeroFR><ElementiRettificati>  è\n  </ElementiRettificati></DatiFatturaRettificata></DatiGenerali><DatiBeniServizi><Descrizione>  uno\tdue  </Descrizione><DatiIVA/></DatiBeniServizi></FatturaElettronicaBody></FatturaElettronicaSemplificata>";
    let document = parse_semplificata(input.as_bytes()).unwrap();
    let body = &document.bodies[0];
    let general = body.dati_generali.as_ref().unwrap();
    assert_eq!(
        general
            .dati_generali_documento
            .as_ref()
            .unwrap()
            .numero
            .as_deref(),
        Some("1 2")
    );
    let rettificata = general.dati_fattura_rettificata.as_ref().unwrap();
    assert_eq!(rettificata.numero_fr.as_deref(), Some("a b"));
    assert_eq!(rettificata.elementi_rettificati.as_deref(), Some("  è   "));
    assert_eq!(
        body.dati_beni_servizi[0].descrizione.as_deref(),
        Some("  uno due  ")
    );
}

#[test]
fn fsm_description_and_riferimento_normativo_preserve_spaces() {
    let input = "<FatturaElettronicaSemplificata versione=\"FSM10\"><FatturaElettronicaBody><DatiBeniServizi><Descrizione> a&nbsp;</Descrizione><RiferimentoNormativo>x</RiferimentoNormativo><DatiIVA/></DatiBeniServizi></FatturaElettronicaBody></FatturaElettronicaSemplificata>";
    // `&nbsp;` is not an XML predefined entity; use a plain space instead.
    let input = input.replace("&nbsp;", " ");
    let document = parse_semplificata(input.as_bytes()).unwrap();
    let block = &document.bodies[0].dati_beni_servizi[0];
    assert_eq!(block.descrizione.as_deref(), Some(" a "));
    assert_eq!(block.riferimento_normativo.as_deref(), Some("x"));
}
