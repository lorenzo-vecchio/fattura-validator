//! Static schema model shared by the L2 facet and structural engines.
//!
//! `xtask codegen-schema` compiles the vendored XSDs into the tables in
//! `generated.rs`; this module defines their hand-written shape. The model is
//! deliberately data-only: no XSD parsing, no regex compilation, no DOM and no
//! allocations happen at validation time (`PLAN §2.2`–`§2.4`, `ADR 0002`).
//!
//! # Mapping from XSD
//!
//! * every named `xs:complexType` becomes a [`ComplexType`], with its ordered
//!   [`Particle`] tree, effective occurrence bounds, attributes and the
//!   namespace of its definition (`P1 §5.1`, `P1 §6`);
//! * every named `xs:simpleType` becomes a [`SimpleType`], carrying its base
//!   type, effective whitespace mode, length bounds, pattern id, inclusive
//!   bounds and enumerations (`P1 §7`);
//! * every `xs:element` and `xs:attribute` reaches the tables as an
//!   [`ElementDecl`], [`AttributeDecl`] or [`GlobalElement`]; the root element
//!   of each format is exposed in [`SchemaDescriptor::root`];
//! * patterns are interned once in [`SchemaCatalog::patterns`]; E3.3 maps each
//!   [`PatternId`] to a compiled matcher, so this module never compiles a regex.
//!
//! Duplicate type definitions across schemas (the vendored `FPA12` and `FPR12`
//! files are byte-identical) are shared by index, not duplicated.
//!
//! # Stability
//!
//! Internal crate API. The shape of the model may change with the generator
//! until E9.1 freezes the public API; consumers outside the crate must not
//! depend on it.

/// Index into [`SchemaCatalog::complex_types`].
pub type ComplexTypeId = u16;

/// Index into [`SchemaCatalog::simple_types`].
pub type SimpleTypeId = u16;

/// Index into [`SchemaCatalog::patterns`].
pub type PatternId = u16;

/// An XSD built-in type referenced by an element, attribute or restriction.
///
/// Only the built-ins used by the vendored schemas (and accepted by the
/// generator) are represented; an unknown built-in fails code generation
/// loudly instead of being silently skipped (`ADR 0002`, `P1 §7`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuiltinType {
    /// `xs:string` (whitespace: preserve).
    String,
    /// `xs:normalizedString` (whitespace: replace).
    NormalizedString,
    /// `xs:token` (whitespace: collapse).
    Token,
    /// `xs:decimal` (whitespace: collapse; lexical form constrained by facets).
    Decimal,
    /// `xs:integer` (whitespace: collapse).
    Integer,
    /// `xs:date` (whitespace: collapse).
    Date,
    /// `xs:dateTime` (whitespace: collapse).
    DateTime,
    /// `xs:base64Binary` (whitespace: collapse).
    Base64Binary,
    /// `xs:anyURI` (whitespace: collapse).
    AnyUri,
    /// `xs:ID` (whitespace: collapse).
    Id,
}

/// A reference to a complex, simple or built-in type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeRef {
    /// A named complex type, indexed into [`SchemaCatalog::complex_types`].
    Complex(ComplexTypeId),
    /// A named simple type, indexed into [`SchemaCatalog::simple_types`].
    Simple(SimpleTypeId),
    /// An XSD built-in type.
    Builtin(BuiltinType),
}

/// Effective `whiteSpace` facet of a simple type.
///
/// XSD defaults depend on the base type: `xs:string` preserves,
/// `xs:normalizedString` replaces, `xs:token` and all other built-ins collapse
/// (`P1 §7.3`, `P3 §8` plumbing item 5). An explicit `xs:whiteSpace` facet
/// overrides the base default; `TitoloType` sets `collapse` on a
/// `normalizedString` base.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhiteSpace {
    /// Keep all characters unchanged.
    Preserve,
    /// Replace `\t`, `\n` and `\r` with a space.
    Replace,
    /// Replace whitespace runs with one space and trim leading/trailing spaces.
    Collapse,
}

/// An exact, pre-parsed `xs:minInclusive` / `xs:maxInclusive` bound.
///
/// Values are parsed by the generator without floating point: decimals are
/// exact fixed-point, dates are calendar fields (`PLAN §2.3`, no floating point).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FacetValue {
    /// An `xs:integer` bound.
    Integer(i64),
    /// An `xs:decimal` bound as `mantissa × 10^-scale`.
    Decimal {
        /// Signed unscaled integer value.
        mantissa: i128,
        /// Number of fractional digits (`0..=38`).
        scale: u8,
    },
    /// An `xs:date` bound.
    Date {
        /// Gregorian year (positive in the vendored schemas).
        year: i16,
        /// Month, `1..=12`.
        month: u8,
        /// Day of month, `1..=31`.
        day: u8,
    },
}

/// Upper bound of an occurrence range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaxOccurs {
    /// A finite upper bound.
    Bounded(u32),
    /// `maxOccurs="unbounded"`.
    Unbounded,
}

/// An effective `minOccurs..maxOccurs` range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Occurrence {
    /// Minimum number of occurrences (default `1`).
    pub min: u32,
    /// Maximum occurrences (default `1`; `unbounded` maps to
    /// [`MaxOccurs::Unbounded`]).
    pub max: MaxOccurs,
}

impl Occurrence {
    /// Exactly one occurrence (`1..1`), the XSD default.
    pub const ONE: Self = Self {
        min: 1,
        max: MaxOccurs::Bounded(1),
    };
    /// Optional single occurrence (`0..1`).
    pub const OPTIONAL: Self = Self {
        min: 0,
        max: MaxOccurs::Bounded(1),
    };
    /// One or more occurrences (`1..unbounded`).
    pub const ONE_OR_MORE: Self = Self {
        min: 1,
        max: MaxOccurs::Unbounded,
    };
    /// Zero or more occurrences (`0..unbounded`).
    pub const ZERO_OR_MORE: Self = Self {
        min: 0,
        max: MaxOccurs::Unbounded,
    };
}

/// One `xs:element` particle in a content model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ElementDecl {
    /// Local element name (case-sensitive, matched namespace-agnostically by
    /// the L1 reader per `P1 §5.1`, `P3 §8` plumbing item 6).
    pub name: &'static str,
    /// Element namespace: `None` for an unqualified local declaration
    /// (`elementFormDefault` omitted, as in the invoice schemas), `Some(ns)`
    /// for a qualified or globally referenced element (`P1 §5.1`).
    pub namespace: Option<&'static str>,
    /// The element's declared type.
    pub type_ref: TypeRef,
    /// Effective occurrence range on this particle.
    pub occurs: Occurrence,
    /// XSD `default` value, when the declaration supplies one (`Nazione` has
    /// `default="IT"` in both invoice schemas).
    pub default_value: Option<&'static str>,
}

/// An `xs:attribute` declaration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttributeDecl {
    /// Attribute name as written in the schema.
    pub name: &'static str,
    /// Attribute namespace: `None` for an unqualified attribute, as in both
    /// the invoice and `XMLDSig` schemas.
    pub namespace: Option<&'static str>,
    /// The attribute's declared type.
    pub type_ref: TypeRef,
    /// Whether the attribute is required or optional.
    pub use_kind: AttributeUse,
}

/// Effective `use` facet of an attribute (`use="optional"` is the default).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttributeUse {
    /// Attribute may be absent.
    Optional,
    /// Attribute must be present.
    Required,
}

/// Namespace constraint of an `xs:any` wildcard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WildcardNamespace {
    /// `namespace="##any"` (also the XSD default).
    Any,
    /// `namespace="##other"` (any namespace except the target namespace).
    Other,
}

/// `processContents` validation mode of an `xs:any` wildcard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessContents {
    /// `strict` (the XSD default when `processContents` is omitted).
    Strict,
    /// `lax`.
    Lax,
    /// `skip`.
    Skip,
}

/// An `xs:any` wildcard particle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wildcard {
    /// Allowed namespace set.
    pub namespace: WildcardNamespace,
    /// How the validator treats the matched element.
    pub process_contents: ProcessContents,
    /// Effective occurrence range.
    pub occurs: Occurrence,
}

/// A `sequence` or `choice` group with its effective occurrence range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    /// Effective occurrence range of the group itself.
    pub occurs: Occurrence,
    /// Ordered child particles.
    pub items: &'static [Particle],
}

/// One node of an XSD content-model tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Particle {
    /// A single element particle.
    Element(ElementDecl),
    /// An ordered `xs:sequence` group.
    Sequence(Group),
    /// An exclusive `xs:choice` group.
    Choice(Group),
    /// An `xs:any` wildcard.
    Any(Wildcard),
}

/// Element content of a complex type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComplexContent {
    /// Element-only content, possibly mixed (`ComplexType::mixed`), described
    /// by an ordered particle tree.
    Particle(Particle),
    /// `xs:simpleContent` extension: text content of `base` plus attributes
    /// (`XMLDSig` `SignatureValueType`).
    Simple {
        /// Base type of the text content.
        base: TypeRef,
    },
}

/// A named `xs:complexType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ComplexType {
    /// Local type name as written in the schema.
    pub name: &'static str,
    /// Target namespace in which the type is defined.
    pub namespace: &'static str,
    /// Whether the complex type declares `mixed="true"` (`XMLDSig` only).
    pub mixed: bool,
    /// Ordered content model or simple-content base.
    pub content: ComplexContent,
    /// Declared attributes, in schema order.
    pub attributes: &'static [AttributeDecl],
}

/// A named `xs:simpleType` restricted from a built-in base.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SimpleType {
    /// Local type name as written in the schema.
    pub name: &'static str,
    /// Target namespace in which the type is defined.
    pub namespace: &'static str,
    /// Base type of the restriction (`P1 §7`).
    pub base: TypeRef,
    /// Effective whitespace handling.
    pub white_space: WhiteSpace,
    /// `xs:minLength`, with `xs:length="n"` normalized to `n..=n`.
    pub min_length: Option<u32>,
    /// `xs:maxLength`, with `xs:length="n"` normalized to `n..=n`.
    pub max_length: Option<u32>,
    /// Interned `xs:pattern` id, resolved through [`SchemaCatalog::pattern`].
    pub pattern: Option<PatternId>,
    /// Exact `xs:minInclusive` value, when present.
    pub min_inclusive: Option<FacetValue>,
    /// Exact `xs:maxInclusive` value, when present.
    pub max_inclusive: Option<FacetValue>,
    /// `xs:enumeration` values in schema order, if the type is enumerated.
    pub enumerations: &'static [&'static str],
}

/// A top-level (`global`) `xs:element` declaration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlobalElement {
    /// Local element name.
    pub name: &'static str,
    /// Target namespace of the global declaration.
    pub namespace: &'static str,
    /// Resolved type of the element.
    pub type_ref: TypeRef,
}

/// One compiled schema family (`FPA12`, `FPR12`, `FSM10` or `XMLDSig`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SchemaDescriptor {
    /// Manifest format family.
    pub format: &'static str,
    /// Manifest schema version label.
    pub version: &'static str,
    /// Vendored file name from `MANIFEST.tsv`.
    pub source_file: &'static str,
    /// SHA-256 of the vendored file bytes, from `MANIFEST.tsv`.
    pub source_sha256: &'static str,
    /// `targetNamespace` of the schema.
    pub target_namespace: &'static str,
    /// Whether local elements are namespace-qualified
    /// (`elementFormDefault="qualified"`; false for both invoice schemas,
    /// true for `XMLDSig`).
    pub element_form_qualified: bool,
    /// Whether local attributes are namespace-qualified
    /// (`attributeFormDefault="qualified"`; false for all vendored schemas).
    pub attribute_form_qualified: bool,
    /// Document root element for this format.
    pub root: GlobalElement,
    /// All top-level element declarations, in schema order.
    pub global_elements: &'static [GlobalElement],
}

/// Complete static schema model compiled from the vendored XSDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SchemaCatalog {
    /// SHA-256 of the `MANIFEST.tsv` the tables were generated from.
    pub manifest_sha256: &'static str,
    /// One descriptor per manifest entry, in manifest order.
    pub schemas: &'static [SchemaDescriptor],
    /// Unique complex types across all compiled schemas.
    pub complex_types: &'static [ComplexType],
    /// Unique simple types across all compiled schemas.
    pub simple_types: &'static [SimpleType],
    /// Interned XSD pattern source strings; position is the [`PatternId`].
    pub patterns: &'static [&'static str],
}

impl SchemaCatalog {
    /// Finds the schema descriptor for a format such as `"FPR12"` or `"FSM10"`.
    ///
    /// Returns `None` when the format is not compiled into this build.
    #[must_use]
    pub fn schema(&self, format: &str) -> Option<&'static SchemaDescriptor> {
        self.schemas.iter().find(|schema| schema.format == format)
    }

    /// Resolves a complex type id, or returns `None` when out of range.
    #[must_use]
    pub fn complex_type(&self, id: ComplexTypeId) -> Option<&'static ComplexType> {
        self.complex_types.get(usize::from(id))
    }

    /// Resolves a simple type id, or returns `None` when out of range.
    #[must_use]
    pub fn simple_type(&self, id: SimpleTypeId) -> Option<&'static SimpleType> {
        self.simple_types.get(usize::from(id))
    }

    /// Resolves a pattern id to its XSD regular-expression source string.
    ///
    /// Returns `None` when the id is out of range.
    #[must_use]
    pub fn pattern(&self, id: PatternId) -> Option<&'static str> {
        self.patterns.get(usize::from(id)).copied()
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )]

    use super::{
        AttributeDecl, AttributeUse, BuiltinType, ComplexContent, ComplexType, ElementDecl,
        FacetValue, GlobalElement, Group, MaxOccurs, Occurrence, Particle, ProcessContents,
        SchemaCatalog, SchemaDescriptor, SimpleType, TypeRef, WhiteSpace, Wildcard,
        WildcardNamespace,
    };

    const TEST_SCHEMA: SchemaDescriptor = SchemaDescriptor {
        format: "TEST",
        version: "1",
        source_file: "test.xsd",
        source_sha256: "00",
        target_namespace: "urn:test",
        element_form_qualified: false,
        attribute_form_qualified: false,
        root: GlobalElement {
            name: "Root",
            namespace: "urn:test",
            type_ref: TypeRef::Builtin(BuiltinType::String),
        },
        global_elements: &[],
    };
    const TEST_COMPLEX: ComplexType = ComplexType {
        name: "Empty",
        namespace: "urn:test",
        mixed: false,
        content: ComplexContent::Simple {
            base: TypeRef::Builtin(BuiltinType::String),
        },
        attributes: &[],
    };
    const TEST_SIMPLE: SimpleType = SimpleType {
        name: "Code",
        namespace: "urn:test",
        base: TypeRef::Builtin(BuiltinType::String),
        white_space: WhiteSpace::Collapse,
        min_length: None,
        max_length: None,
        pattern: None,
        min_inclusive: None,
        max_inclusive: None,
        enumerations: &["A"],
    };

    #[test]
    fn catalog_lookup_methods_return_none_outside_the_generated_slice() {
        let catalog = SchemaCatalog {
            manifest_sha256: "00",
            schemas: &[TEST_SCHEMA],
            complex_types: &[TEST_COMPLEX],
            simple_types: &[TEST_SIMPLE],
            patterns: &["[A-Z]+"],
        };

        assert_eq!(catalog.schema("TEST"), Some(&TEST_SCHEMA));
        assert!(catalog.schema("MISSING").is_none());
        assert_eq!(catalog.complex_type(0), Some(&TEST_COMPLEX));
        assert!(catalog.complex_type(1).is_none());
        assert_eq!(catalog.simple_type(0), Some(&TEST_SIMPLE));
        assert!(catalog.simple_type(1).is_none());
        assert_eq!(catalog.pattern(0), Some("[A-Z]+"));
        assert!(catalog.pattern(1).is_none());
    }

    #[test]
    fn model_data_shapes_cover_particles_attributes_and_facets() {
        let group = Group {
            occurs: Occurrence::ONE_OR_MORE,
            items: &[
                Particle::Element(ElementDecl {
                    name: "Child",
                    namespace: Some("urn:test"),
                    type_ref: TypeRef::Simple(0),
                    occurs: Occurrence::OPTIONAL,
                    default_value: Some("IT"),
                }),
                Particle::Sequence(Group {
                    occurs: Occurrence::ZERO_OR_MORE,
                    items: &[],
                }),
                Particle::Choice(Group {
                    occurs: Occurrence {
                        min: 0,
                        max: MaxOccurs::Bounded(2),
                    },
                    items: &[],
                }),
                Particle::Any(Wildcard {
                    namespace: WildcardNamespace::Other,
                    process_contents: ProcessContents::Lax,
                    occurs: Occurrence::ONE,
                }),
            ],
        };
        let copy = group;
        assert_eq!(group, copy);
        assert!(format!("{group:?}").contains("Sequence"));

        let attributes = [AttributeDecl {
            name: "code",
            namespace: None,
            type_ref: TypeRef::Complex(0),
            use_kind: AttributeUse::Required,
        }];
        assert_eq!(attributes[0].use_kind, AttributeUse::Required);
        assert_eq!(AttributeUse::Optional, TEST_ATTRIBUTE_USE_OPTIONAL);
        assert_eq!(
            FacetValue::Decimal {
                mantissa: 10_000,
                scale: 2,
            },
            FacetValue::Decimal {
                mantissa: 10_000,
                scale: 2,
            }
        );
        assert_eq!(
            FacetValue::Date {
                year: 1970,
                month: 1,
                day: 1,
            },
            FacetValue::Date {
                year: 1970,
                month: 1,
                day: 1,
            }
        );
        assert_eq!(FacetValue::Integer(1), FacetValue::Integer(1));
        assert_eq!(WhiteSpace::Preserve, TEST_WHITE_SPACE_PRESERVE);
        assert_eq!(WhiteSpace::Replace, TEST_WHITE_SPACE_REPLACE);
        assert_eq!(ProcessContents::Strict, TEST_PROCESS_STRICT);
        assert_eq!(ProcessContents::Skip, TEST_PROCESS_SKIP);
        assert_eq!(WildcardNamespace::Any, TEST_WILDCARD_ANY);
        assert_eq!(
            TypeRef::Builtin(BuiltinType::Date),
            TypeRef::Builtin(BuiltinType::Date)
        );
    }

    const TEST_ATTRIBUTE_USE_OPTIONAL: AttributeUse = AttributeUse::Optional;
    const TEST_WHITE_SPACE_PRESERVE: WhiteSpace = WhiteSpace::Preserve;
    const TEST_WHITE_SPACE_REPLACE: WhiteSpace = WhiteSpace::Replace;
    const TEST_PROCESS_STRICT: ProcessContents = ProcessContents::Strict;
    const TEST_PROCESS_SKIP: ProcessContents = ProcessContents::Skip;
    const TEST_WILDCARD_ANY: WildcardNamespace = WildcardNamespace::Any;
}
