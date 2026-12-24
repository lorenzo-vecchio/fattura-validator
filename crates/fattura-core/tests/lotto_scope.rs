//! Lotto context and scope tests for E2.4.
//!
//! Verifies that every body of both invoice formats receives an independent
//! 1-based context whose paths are rooted at `Body[n]`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]

use fattura_core::model::{parse, parse_semplificata};
use fattura_core::rules::scope::{LottoDocument, RuleScope};

#[test]
fn ordinary_lotto_contexts_are_one_based_and_preserve_order() {
    let document = parse(include_bytes!("data/model/fpr03_lotto.xml")).unwrap();
    assert_eq!(document.body_count(), 3);

    let mut contexts = document.body_contexts();
    assert_eq!(contexts.len(), 3);
    assert_eq!(contexts.size_hint(), (3, Some(3)));

    let numbers: Vec<String> = contexts
        .by_ref()
        .map(|context| {
            context
                .body()
                .dati_generali
                .as_ref()
                .unwrap()
                .dati_generali_documento
                .as_ref()
                .unwrap()
                .numero
                .as_deref()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(numbers, ["FPR-1", "FPR-2", "FPR-3"]);
    assert!(contexts.next().is_none(), "iterator is exhausted");

    let contexts: Vec<_> = document.body_contexts().collect();
    assert_eq!(contexts.len(), 3);
    for (offset, context) in contexts.iter().enumerate() {
        assert_eq!(context.index(), offset + 1);
        assert_eq!(context.path().to_string(), format!("Body[{}]", offset + 1));
    }

    assert_eq!(contexts[1].index(), 2);
    assert_eq!(
        contexts[1].child_path("DatiGenerali").to_string(),
        "Body[2]/DatiGenerali"
    );
    assert_eq!(
        contexts[1].indexed_path("DatiPagamento", 2).to_string(),
        "Body[2]/DatiPagamento[2]"
    );
    assert_eq!(
        std::ptr::from_ref(contexts[2].body()),
        std::ptr::from_ref(&document.bodies[2])
    );
}

#[test]
fn simplified_lotto_contexts_are_one_based_and_preserve_order() {
    let document = parse_semplificata(include_bytes!("data/fsm10/lotto_three_bodies.xml")).unwrap();
    assert_eq!(document.body_count(), 3);

    let contexts: Vec<_> = document.body_contexts().collect();
    assert_eq!(contexts.len(), 3);
    let descriptions: Vec<Vec<&str>> = contexts
        .iter()
        .map(|context| {
            context
                .body()
                .dati_beni_servizi
                .iter()
                .map(|block| block.descrizione.as_deref().unwrap())
                .collect()
        })
        .collect();
    assert_eq!(
        descriptions,
        vec![
            vec!["Primo corpo"],
            vec!["Secondo corpo A", "Secondo corpo B"],
            vec!["Terzo corpo A", "Terzo corpo B", "Terzo corpo C"],
        ]
    );
    for (offset, context) in contexts.iter().enumerate() {
        assert_eq!(context.index(), offset + 1);
        assert_eq!(context.path().to_string(), format!("Body[{}]", offset + 1));
    }
    assert_eq!(
        contexts[2].child_path("DatiGenerali").to_string(),
        "Body[3]/DatiGenerali"
    );
    assert_eq!(
        std::ptr::from_ref(contexts[0].body()),
        std::ptr::from_ref(&document.bodies[0])
    );
}

#[test]
fn documents_without_bodies_have_no_contexts() {
    let ordinary = parse(b"<FatturaElettronica versione=\"FPR12\"/>").unwrap();
    assert_eq!(ordinary.body_count(), 0);
    let mut ordinary_contexts = ordinary.body_contexts();
    assert_eq!(ordinary_contexts.len(), 0);
    assert!(ordinary_contexts.next().is_none());

    let simplified =
        parse_semplificata(b"<FatturaElettronicaSemplificata versione=\"FSM10\"/>").unwrap();
    assert_eq!(simplified.body_count(), 0);
    assert_eq!(simplified.body_contexts().count(), 0);
}

#[test]
fn rule_scopes_are_explicit() {
    assert_ne!(RuleScope::File, RuleScope::Body);
    let file = RuleScope::File;
    let body = RuleScope::Body;
    assert_eq!(format!("{file:?}"), "File");
    assert_eq!(format!("{body:?}"), "Body");
}
