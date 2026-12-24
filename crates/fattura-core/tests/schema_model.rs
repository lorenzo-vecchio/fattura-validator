//! Integration tests for the generated static schema model (E3.2).
//!
//! The tests verify that every element and attribute declared by the three
//! vendored invoice XSDs (plus the imported `XMLDSig` schema) is represented in
//! `SCHEMA_CATALOG`, that the model matches the vendored manifest, and that the
//! key structural and facet facts of `P1 §6` and `P1 §7` survived codegen.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::assert_is_empty
)]

use std::collections::BTreeSet;

use fattura_core::schema::{
    AttributeUse, BuiltinType, ComplexContent, ComplexType, ElementDecl, FacetValue, Occurrence,
    Particle, SCHEMA_CATALOG, SchemaDescriptor, SimpleType, TypeRef, WhiteSpace, XSD_MANIFEST,
};

const FPA12_XSD: &str = include_str!("../data/xsd/Schema_VFPA12_V1.2.3.xsd");
const FPR12_XSD: &str = include_str!("../data/xsd/Schema_VFPR12_v1.2.3.xsd");
const FSM10_XSD: &str = include_str!("../data/xsd/Schema_VFSM10v_1.0.2.xsd");
const XMLDSIG_XSD: &str = include_str!("../data/xsd/xmldsig-core-schema.xsd");

const ORDINARY_NS: &str = "http://ivaservizi.agenziaentrate.gov.it/docs/xsd/fatture/v1.2";
const SIMPLIFIED_NS: &str = "http://ivaservizi.agenziaentrate.gov.it/docs/xsd/fatture/v1.0";
const XMLDSIG_NS: &str = "http://www.w3.org/2000/09/xmldsig#";

/// Extracts the `name="..."` values of `<tag ...>` occurrences in source text.
fn source_names<'a>(source: &'a str, tag: &'a str) -> BTreeSet<&'a str> {
    let marker = format!("<{tag}");
    let mut names = BTreeSet::new();
    let mut rest = source;
    while let Some(position) = rest.find(&marker) {
        let after_tag = &rest[position + marker.len()..];
        let tag_end = after_tag.find('>').unwrap_or(after_tag.len());
        let tag_body = &after_tag[..tag_end];
        if let Some(name_pos) = tag_body.find("name=\"") {
            let after_name = &tag_body[name_pos + "name=\"".len()..];
            if let Some(end) = after_name.find('"') {
                names.insert(&after_name[..end]);
            }
        }
        rest = after_tag;
    }
    names
}

fn count_tag(source: &str, tag: &str) -> usize {
    let marker = format!("<{tag}");
    source.matches(&marker).count()
}

fn schema(format: &str) -> &'static SchemaDescriptor {
    SCHEMA_CATALOG
        .schema(format)
        .expect("schema format present")
}

fn types_for(namespace: &str) -> (Vec<&'static ComplexType>, Vec<&'static SimpleType>) {
    let complex = SCHEMA_CATALOG
        .complex_types
        .iter()
        .filter(|item| item.namespace == namespace)
        .collect();
    let simple = SCHEMA_CATALOG
        .simple_types
        .iter()
        .filter(|item| item.namespace == namespace)
        .collect();
    (complex, simple)
}

fn collect_element_names(particle: &Particle, names: &mut Vec<&'static str>) {
    match particle {
        Particle::Element(element) => names.push(element.name),
        Particle::Sequence(group) | Particle::Choice(group) => {
            for item in group.items {
                collect_element_names(item, names);
            }
        }
        Particle::Any(_) => {}
    }
}

fn model_element_names(namespace: &str) -> Vec<&'static str> {
    let (complex, _) = types_for(namespace);
    let mut names = Vec::new();
    for item in complex {
        if let ComplexContent::Particle(particle) = &item.content {
            collect_element_names(particle, &mut names);
        }
    }
    names
}

fn model_attribute_names(namespace: &str) -> Vec<&'static str> {
    let (complex, _) = types_for(namespace);
    let mut names = Vec::new();
    for item in complex {
        for attribute in item.attributes {
            names.push(attribute.name);
        }
    }
    names
}

fn find_complex(namespace: &str, name: &str) -> &'static ComplexType {
    SCHEMA_CATALOG
        .complex_types
        .iter()
        .find(|item| item.namespace == namespace && item.name == name)
        .expect("complex type present")
}

fn find_simple(namespace: &str, name: &str) -> &'static SimpleType {
    SCHEMA_CATALOG
        .simple_types
        .iter()
        .find(|item| item.namespace == namespace && item.name == name)
        .expect("simple type present")
}

#[test]
fn catalog_matches_the_provenance_manifest() {
    assert_eq!(SCHEMA_CATALOG.manifest_sha256, XSD_MANIFEST.manifest_sha256);
    assert_eq!(SCHEMA_CATALOG.schemas.len(), 4);
    assert_eq!(
        SCHEMA_CATALOG
            .schemas
            .iter()
            .map(|descriptor| descriptor.format)
            .collect::<Vec<_>>(),
        vec!["FPA12", "FPR12", "FSM10", "XMLDSig"]
    );
    for descriptor in SCHEMA_CATALOG.schemas {
        let entry = XSD_MANIFEST
            .entry(descriptor.format)
            .expect("manifest entry");
        assert_eq!(descriptor.version, entry.version);
        assert_eq!(descriptor.source_file, entry.file);
        assert_eq!(descriptor.source_sha256, entry.sha256);
        assert_ne!(descriptor.target_namespace, "");
        assert!(!descriptor.global_elements.is_empty());
    }
}

#[test]
fn every_element_and_attribute_of_the_three_invoice_xsds_is_in_the_model() {
    for (file, xsd, namespace, format) in [
        ("Schema_VFPA12_V1.2.3.xsd", FPA12_XSD, ORDINARY_NS, "FPA12"),
        ("Schema_VFPR12_v1.2.3.xsd", FPR12_XSD, ORDINARY_NS, "FPR12"),
        (
            "Schema_VFSM10v_1.0.2.xsd",
            FSM10_XSD,
            SIMPLIFIED_NS,
            "FSM10",
        ),
    ] {
        let descriptor = schema(format);
        assert_eq!(descriptor.target_namespace, namespace, "{file}");
        assert!(!descriptor.element_form_qualified, "{file}");
        assert!(!descriptor.attribute_form_qualified, "{file}");

        let (complex, simple) = types_for(namespace);
        assert_eq!(
            complex.len(),
            count_tag(xsd, "xs:complexType"),
            "{file}: complex types"
        );
        assert_eq!(
            simple.len(),
            count_tag(xsd, "xs:simpleType"),
            "{file}: simple types"
        );

        let mut model_elements: Vec<&str> = model_element_names(namespace);
        model_elements.extend(
            descriptor
                .global_elements
                .iter()
                .map(|element| element.name),
        );
        let mut source_elements = source_names(xsd, "xs:element");
        // `ref="ds:Signature"` has no `name`, but resolves to the global element.
        source_elements.insert("Signature");
        let model_set: BTreeSet<_> = model_elements.iter().copied().collect();
        assert_eq!(model_set, source_elements, "{file}: element names");
        assert_eq!(
            model_elements.len(),
            count_tag(xsd, "xs:element"),
            "{file}: element occurrence count"
        );

        let model_attributes = model_attribute_names(namespace);
        let model_attribute_set: BTreeSet<_> = model_attributes.iter().copied().collect();
        assert_eq!(
            model_attribute_set,
            source_names(xsd, "xs:attribute"),
            "{file}: attribute names"
        );
        assert_eq!(
            model_attributes.len(),
            count_tag(xsd, "xs:attribute"),
            "{file}: attribute occurrence count"
        );
    }
}

#[test]
fn xmldsig_is_covered_including_globals_wildcards_and_simple_content() {
    let descriptor = schema("XMLDSig");
    assert_eq!(descriptor.target_namespace, XMLDSIG_NS);
    assert!(descriptor.element_form_qualified);
    assert!(!descriptor.attribute_form_qualified);
    assert_eq!(descriptor.global_elements.len(), 24);
    assert_eq!(descriptor.root.name, "Signature");
    let root_type = match descriptor.root.type_ref {
        TypeRef::Complex(id) => SCHEMA_CATALOG.complex_type(id).expect("root type"),
        other => panic!("unexpected root type {other:?}"),
    };
    assert_eq!(root_type.name, "SignatureType");

    let (complex, simple) = types_for(XMLDSIG_NS);
    assert_eq!(complex.len(), count_tag(XMLDSIG_XSD, "complexType"));
    assert_eq!(simple.len(), count_tag(XMLDSIG_XSD, "simpleType"));

    let mut model_elements = model_element_names(XMLDSIG_NS);
    model_elements.extend(descriptor.global_elements.iter().map(|item| item.name));
    assert_eq!(
        model_elements.len(),
        count_tag(XMLDSIG_XSD, "element"),
        "element occurrence count"
    );
    let model_attributes = model_attribute_names(XMLDSIG_NS);
    assert_eq!(model_attributes.len(), count_tag(XMLDSIG_XSD, "attribute"));

    let signature_value = find_complex(XMLDSIG_NS, "SignatureValueType");
    assert!(!signature_value.mixed);
    assert_eq!(
        signature_value.content,
        ComplexContent::Simple {
            base: TypeRef::Builtin(BuiltinType::Base64Binary)
        }
    );
    assert_eq!(signature_value.attributes.len(), 1);
    assert_eq!(signature_value.attributes[0].name, "Id");
    assert_eq!(
        signature_value.attributes[0].use_kind,
        AttributeUse::Optional
    );
    assert_eq!(
        signature_value.attributes[0].type_ref,
        TypeRef::Builtin(BuiltinType::Id)
    );

    let transform = find_complex(XMLDSIG_NS, "TransformType");
    assert!(transform.mixed);
    let ComplexContent::Particle(Particle::Choice(group)) = transform.content else {
        panic!("TransformType must be a choice");
    };
    assert_eq!(group.occurs, Occurrence::ZERO_OR_MORE);
    let wildcard = group
        .items
        .iter()
        .find_map(|item| match item {
            Particle::Any(wildcard) => Some(wildcard),
            _ => None,
        })
        .expect("wildcard");
    assert_eq!(
        wildcard.process_contents,
        fattura_core::schema::ProcessContents::Lax
    );
    assert_eq!(
        wildcard.namespace,
        fattura_core::schema::WildcardNamespace::Other
    );
}

#[test]
fn roots_and_structural_shapes_match_the_official_trees() {
    let ordinary = schema("FPR12");
    assert_eq!(ordinary.root.name, "FatturaElettronica");
    assert_eq!(ordinary.root.namespace, ORDINARY_NS);
    let ordinary_type = match ordinary.root.type_ref {
        TypeRef::Complex(id) => SCHEMA_CATALOG.complex_type(id).expect("ordinary root type"),
        other => panic!("unexpected ordinary root type {other:?}"),
    };
    assert_eq!(ordinary_type.name, "FatturaElettronicaType");
    assert_eq!(ordinary_type.attributes.len(), 2);
    assert_eq!(ordinary_type.attributes[0].name, "versione");
    assert_eq!(ordinary_type.attributes[0].use_kind, AttributeUse::Required);
    assert_eq!(ordinary_type.attributes[1].name, "SistemaEmittente");
    assert_eq!(ordinary_type.attributes[1].use_kind, AttributeUse::Optional);

    let ComplexContent::Particle(Particle::Sequence(root_group)) = ordinary_type.content else {
        panic!("ordinary root must be a sequence");
    };
    let root_items: Vec<&ElementDecl> = root_group
        .items
        .iter()
        .filter_map(|item| match item {
            Particle::Element(element) => Some(element),
            _ => None,
        })
        .collect();
    assert_eq!(root_items.len(), 3);
    assert_eq!(root_items[0].name, "FatturaElettronicaHeader");
    assert_eq!(root_items[0].occurs, Occurrence::ONE);
    assert_eq!(root_items[1].name, "FatturaElettronicaBody");
    assert_eq!(root_items[1].occurs, Occurrence::ONE_OR_MORE);
    assert_eq!(root_items[2].name, "Signature");
    assert_eq!(root_items[2].occurs, Occurrence::OPTIONAL);
    assert_eq!(root_items[2].namespace, Some(XMLDSIG_NS));
    assert!(root_items[0].namespace.is_none());

    let simplified = schema("FSM10");
    assert_eq!(simplified.root.name, "FatturaElettronicaSemplificata");
    assert_eq!(simplified.target_namespace, SIMPLIFIED_NS);
    let simplified_type = match simplified.root.type_ref {
        TypeRef::Complex(id) => SCHEMA_CATALOG.complex_type(id).expect("FSM root type"),
        other => panic!("unexpected FSM root type {other:?}"),
    };
    assert_eq!(simplified_type.name, "FatturaElettronicaType");
    assert_ne!(simplified_type.namespace, ORDINARY_NS);

    let anagrafica = find_complex(ORDINARY_NS, "AnagraficaType");
    let ComplexContent::Particle(Particle::Sequence(sequence)) = anagrafica.content else {
        panic!("AnagraficaType must be a sequence");
    };
    assert_eq!(sequence.items.len(), 3);
    let Particle::Choice(choice) = &sequence.items[0] else {
        panic!("first item must be a choice");
    };
    assert_eq!(choice.occurs, Occurrence::ONE);
    assert_eq!(choice.items.len(), 2);
    let Particle::Sequence(denominazione_arm) = &choice.items[0] else {
        panic!("first choice arm must be a sequence");
    };
    let Particle::Element(denominazione) = &denominazione_arm.items[0] else {
        panic!("first choice arm must hold Denominazione");
    };
    assert_eq!(denominazione.name, "Denominazione");
    assert_eq!(denominazione.occurs, Occurrence::ONE);
    assert_eq!(denominazione.namespace, None);
    let denominazione_type = match denominazione.type_ref {
        TypeRef::Simple(id) => SCHEMA_CATALOG.simple_type(id).expect("simple type"),
        other => panic!("unexpected type {other:?}"),
    };
    assert_eq!(denominazione_type.name, "String80LatinType");
    let Particle::Sequence(name_arm) = &choice.items[1] else {
        panic!("second choice arm must be a sequence");
    };
    assert_eq!(name_arm.items.len(), 2);

    let address = find_complex(ORDINARY_NS, "IndirizzoType");
    let ComplexContent::Particle(Particle::Sequence(address_group)) = address.content else {
        panic!("IndirizzoType must be a sequence");
    };
    let nazione = address_group
        .items
        .iter()
        .find_map(|item| match item {
            Particle::Element(element) if element.name == "Nazione" => Some(element),
            _ => None,
        })
        .expect("Nazione element");
    assert_eq!(nazione.default_value, Some("IT"));

    let fsm_beni = find_complex(SIMPLIFIED_NS, "DatiBeniServiziType");
    let ComplexContent::Particle(Particle::Sequence(fsm_group)) = fsm_beni.content else {
        panic!("FSM DatiBeniServiziType must be a sequence");
    };
    assert_eq!(fsm_group.items.len(), 5);
    let Particle::Element(first) = fsm_group.items[0] else {
        panic!("expected Descrizione element");
    };
    assert_eq!(first.name, "Descrizione");
    assert_eq!(first.occurs, Occurrence::ONE);
}

#[test]
fn simple_type_facets_and_patterns_survive_codegen() {
    let titolo = find_simple(ORDINARY_NS, "TitoloType");
    assert_eq!(titolo.white_space, WhiteSpace::Collapse);
    assert_eq!(
        SCHEMA_CATALOG.pattern(titolo.pattern.expect("pattern id")),
        Some("(\\p{IsBasicLatin}{2,10})")
    );

    let string10 = find_simple(ORDINARY_NS, "String10Type");
    assert_eq!(string10.white_space, WhiteSpace::Replace);
    assert_eq!(
        string10.base,
        TypeRef::Builtin(BuiltinType::NormalizedString)
    );

    let string35_ext = find_simple(ORDINARY_NS, "String35LatinExtType");
    assert_eq!(string35_ext.min_length, Some(1));
    assert_eq!(string35_ext.max_length, Some(35));
    assert_eq!(string35_ext.pattern, None);

    let email = find_simple(ORDINARY_NS, "EmailType");
    assert_eq!(email.base, TypeRef::Builtin(BuiltinType::Token));
    assert_eq!(email.white_space, WhiteSpace::Collapse);
    assert_eq!(email.max_length, Some(256));
    assert!(
        SCHEMA_CATALOG
            .pattern(email.pattern.expect("email pattern"))
            .expect("email pattern source")
            .contains('@')
    );

    let rate = find_simple(ORDINARY_NS, "RateType");
    assert_eq!(
        rate.max_inclusive,
        Some(FacetValue::Decimal {
            mantissa: 10_000,
            scale: 2
        })
    );
    assert_eq!(rate.min_inclusive, None);
    assert_eq!(
        SCHEMA_CATALOG.pattern(rate.pattern.expect("rate pattern")),
        Some("[0-9]{1,3}\\.[0-9]{2}")
    );

    let date = find_simple(ORDINARY_NS, "DataFatturaType");
    assert_eq!(
        date.min_inclusive,
        Some(FacetValue::Date {
            year: 1970,
            month: 1,
            day: 1
        })
    );
    assert_eq!(date.max_inclusive, None);

    let fase = find_simple(ORDINARY_NS, "RiferimentoFaseType");
    assert_eq!(fase.min_inclusive, Some(FacetValue::Integer(1)));
    assert_eq!(fase.max_inclusive, Some(FacetValue::Integer(999)));
    assert_eq!(fase.base, TypeRef::Builtin(BuiltinType::Integer));

    let giorni = find_simple(ORDINARY_NS, "GiorniTerminePagamentoType");
    assert_eq!(giorni.min_inclusive, Some(FacetValue::Integer(0)));
    assert_eq!(giorni.max_inclusive, Some(FacetValue::Integer(999)));

    let formatted_esigibilita = find_simple(ORDINARY_NS, "EsigibilitaIVAType");
    assert_eq!(formatted_esigibilita.min_length, Some(1));
    assert_eq!(formatted_esigibilita.max_length, Some(1));
    assert_eq!(formatted_esigibilita.enumerations, &["D", "I", "S"]);

    let ordinary_natura = find_simple(ORDINARY_NS, "NaturaType");
    assert_eq!(ordinary_natura.enumerations.len(), 24);
    assert!(ordinary_natura.enumerations.contains(&"N6.9"));
    assert!(ordinary_natura.enumerations.contains(&"N7"));

    let fsm_natura = find_simple(SIMPLIFIED_NS, "NaturaType");
    assert_eq!(fsm_natura.enumerations.len(), 13);
    assert!(fsm_natura.enumerations.contains(&"N5"));
    assert!(!fsm_natura.enumerations.contains(&"N6"));
    assert!(!fsm_natura.enumerations.contains(&"N7"));

    let ordinary_dest = find_simple(ORDINARY_NS, "CodiceDestinatarioType");
    let fsm_dest = find_simple(SIMPLIFIED_NS, "CodiceDestinatarioType");
    assert_eq!(
        SCHEMA_CATALOG.pattern(ordinary_dest.pattern.expect("ordinary dest pattern")),
        Some("[A-Z0-9]{6,7}")
    );
    assert_eq!(
        SCHEMA_CATALOG.pattern(fsm_dest.pattern.expect("fsm dest pattern")),
        Some("[A-Z0-9]{7}")
    );

    let ordinary_format = find_simple(ORDINARY_NS, "FormatoTrasmissioneType");
    assert_eq!(ordinary_format.enumerations, &["FPA12", "FPR12"]);
    let fsm_format = find_simple(SIMPLIFIED_NS, "FormatoTrasmissioneType");
    assert_eq!(fsm_format.enumerations, &["FSM10"]);
}

#[test]
fn every_type_reference_pattern_and_id_resolves() {
    let mut pattern_ids = BTreeSet::new();
    for simple in SCHEMA_CATALOG.simple_types {
        assert!(matches!(simple.base, TypeRef::Builtin(_)));
        if let Some(pattern) = simple.pattern {
            assert!(SCHEMA_CATALOG.pattern(pattern).is_some());
            pattern_ids.insert(pattern);
        }
        assert!(matches!(
            simple.white_space,
            WhiteSpace::Preserve | WhiteSpace::Replace | WhiteSpace::Collapse
        ));
    }
    let distinct_patterns: BTreeSet<_> = SCHEMA_CATALOG.patterns.iter().copied().collect();
    assert_eq!(distinct_patterns.len(), SCHEMA_CATALOG.patterns.len());
    assert_eq!(pattern_ids.len(), SCHEMA_CATALOG.patterns.len());

    for complex in SCHEMA_CATALOG.complex_types {
        for attribute in complex.attributes {
            assert_resolves(attribute.type_ref);
        }
        match &complex.content {
            ComplexContent::Simple { base } => assert_resolves(*base),
            ComplexContent::Particle(particle) => assert_particles_resolve(particle),
        }
    }
    for descriptor in SCHEMA_CATALOG.schemas {
        assert_resolves(descriptor.root.type_ref);
        for element in descriptor.global_elements {
            assert_resolves(element.type_ref);
        }
    }
    assert!(SCHEMA_CATALOG.complex_type(u16::MAX).is_none());
    assert!(SCHEMA_CATALOG.simple_type(u16::MAX).is_none());
    assert!(SCHEMA_CATALOG.pattern(u16::MAX).is_none());
    assert!(SCHEMA_CATALOG.schema("UNKNOWN").is_none());
}

fn assert_resolves(type_ref: TypeRef) {
    match type_ref {
        TypeRef::Complex(id) => assert!(SCHEMA_CATALOG.complex_type(id).is_some()),
        TypeRef::Simple(id) => assert!(SCHEMA_CATALOG.simple_type(id).is_some()),
        TypeRef::Builtin(_) => {}
    }
}

fn assert_particles_resolve(particle: &Particle) {
    match particle {
        Particle::Element(element) => assert_resolves(element.type_ref),
        Particle::Sequence(group) | Particle::Choice(group) => {
            for item in group.items {
                assert_particles_resolve(item);
            }
        }
        Particle::Any(_) => {}
    }
}
