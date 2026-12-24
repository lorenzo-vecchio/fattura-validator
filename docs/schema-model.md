# Static schema model (E3.2)

The L2 conformance layer does not interpret the official XSDs at runtime and
does not compile regular expressions (`PLAN §2.2`–`§2.4`, `ADR 0002`). Instead,
`cargo xtask codegen-schema` compiles the vendored schemas into committed static
Rust tables in `crates/fattura-core/src/schema/generated.rs`; validation walks
those tables.

## Generated model

The hand-written data contract lives in
`crates/fattura-core/src/schema/model.rs` and is re-exported from
`fattura_core::schema` together with `SCHEMA_CATALOG`.

| Type | Contents | Official source |
| --- | --- | --- |
| `SchemaCatalog` | `manifest_sha256`, schema descriptors, complex types, simple types, interned patterns | `MANIFEST.tsv` (E3.1) |
| `SchemaDescriptor` | format, version, source file/SHA-256, target namespace, element/attribute form defaults, root element, all global elements | `P1 §5.1` |
| `ComplexType` | namespace, `mixed`, ordered `Particle` tree (`Element`, `Sequence`, `Choice`, `Any`), attributes, or `simpleContent` base | `P1 §6` |
| `ElementDecl` | local name, namespace (`None` = unqualified local element), `TypeRef`, effective `Occurrence` (`min..max`), `default_value` | `P1 §5.1`, `P1 §6` |
| `AttributeDecl` | name, namespace, `TypeRef`, `optional`/`required` | `P1 §5.1`, `P1 §6` |
| `SimpleType` | base built-in type, effective `whiteSpace`, `min_length`/`max_length`, `pattern` id, exact `minInclusive`/`maxInclusive`, enumerations | `P1 §7` |
| `FacetValue` | exact integer, fixed-point decimal (`mantissa`, `scale`) or calendar date | no `f64` (`PLAN §2.3`) |

Type references are `u16` indices into the catalog (`Complex`, `Simple`) or an
XSD built-in (`Builtin`). Duplicate definitions across schemas are shared by
index: the vendored `Schema_VFPA12_V1.2.3.xsd` and
`Schema_VFPR12_v1.2.3.xsd` files are byte-identical (same SHA-256, see
`data/xsd/SOURCES.md`), so `FPA12` and `FPR12` descriptors point at the same
ordinary type tree. The imported XMLDSig schema is compiled as well, so
`ref="ds:Signature"` resolves statically to `SignatureType` instead of a runtime
lookup. Every element and attribute declaration of the three invoice XSDs and
the imported XMLDSig schema is represented; `tests/schema_model.rs` checks the
source element/attribute counts and name sets against the generated tables.

Patterns are interned once in `SchemaCatalog::patterns`; a `SimpleType` carries a
`PatternId`. E3.3 maps each id to a compiled matcher, so the core never sees a
runtime regex compiler. Numeric and date inclusive bounds are parsed by the
generator into exact `FacetValue` constants.

## Why `xsd-parser` was rejected

`xsd-parser` 1.8.0 (evaluated 2026-12-24) was tried on the vendored
`Schema_VFSM10v_1.0.2.xsd`. The evaluation found:

* its import resolver fails offline on the absolute
  `http://www.w3.org/TR/2002/REC-xmldsig-core-20020212/xmldsig-core-schema.xsd`
  `schemaLocation` (and on the ordinary schemas' equivalent import) without a
  custom resolver override;
* its product is an XSD → Rust **data-type** generator for `serde`/`quick-xml`
  structs (requiring `xsd-parser-types` and, for large schemas, a higher
  recursion limit), not a validator: schema-based validation is listed as a
  planned feature, not implemented;
* it does not emit the compact ordered-particle/facet descriptor this crate
  needs — effective whitespace defaults, normalized exact bounds, pattern ids
  for a separate facet engine, `u16` type references and the "fail loudly on
  unsupported constructs" contract.

The fallback of `ADR 0002` is therefore used: a small XSD reader inside `xtask`
(`xtask/src/schema_codegen.rs`) on top of the already-present pure-Rust
`quick-xml` dependency. `fattura-core` still contains no XSD parser; the reader
lives only in the offline generator.

## Generator contract

```sh
cargo run -p xtask -- codegen-schema          # rewrite generated.rs
cargo run -p xtask -- codegen-schema --check  # CI drift check, no writes
```

The generator reads `MANIFEST.tsv`, parses every listed XSD (UTF-8 with BOM
handling and the XMLDSig DTD are accepted; comments, annotations, DTD and text
are ignored), resolves QNames using the root `xmlns` declarations, builds the
deduplicated type/global tables, resolves all `ref=` references, interns
patterns and renders deterministic Rust. Both `cargo test -p xtask` and CI run
the check mode; a schema update must land the XSD, its manifest row, the
regenerated table and any snapshot changes in one commit.

Unsupported constructs fail code generation loudly instead of being skipped:
unknown XSD attributes/facets/top-level elements, non-built-in restriction
bases, multiple `xs:pattern` facets on one type, `xs:any` namespaces other than
`##any`/`##other`, `xs:group`/`xs:attributeGroup`/`complexContent`, unions/lists,
and unresolvable type or element references. This follows `ADR 0002`: a schema
that needs one of them requires an explicit generator extension, not silent
relaxation.

## Reproducibility and verification

* `SCHEMA_CATALOG.manifest_sha256` equals the manifest hash embedded by
  `build.rs`; each descriptor carries its manifest version, file and SHA-256.
* `tests/schema_model.rs` verifies:
  * all three invoice XSDs (PA 1.2.3, ordinary 1.2.3, simplified 1.0.2) cover
    every `xs:complexType`, `xs:simpleType`, `xs:element` and `xs:attribute`
    declaration by name and occurrence count;
  * the imported XMLDSig schema is fully covered, including 24 global elements,
    qualified local elements, `mixed`, wildcards and `simpleContent`;
  * structural landmarks (`AnagraficaType` choice, `Natura` repetition, root
    `versione`/`SistemaEmittente`, `Nazione` default `IT`, FSM roots and
    shapes) and facets (`TitoloType` collapse, `RateType` max `100.00`,
    `DataFatturaType` min `1970-01-01`, FSM vs ordinary enumerations/patterns);
  * every type reference, pattern id and table index resolves.
* `cargo llvm-cov -p fattura-core --all-features` stays at 100%
  lines/regions/functions; the generated static table has no executable regions.

## Build time and size impact

Measured on 2026-12-24 on the development machine, before → after (`crates`
built against cached dependencies, `cargo clean -p fattura-core` between runs):

| Metric | Before | After | Delta |
| --- | --- | --- | --- |
| Native release crate compile | 5.06 s | 5.27 s | +0.21 s (+4.1%) |
| WASM release crate compile | 5.12 s | 5.79 s | +0.67 s (+13%) |
| `libfattura_core.rlib` (native) | 2,712,840 B | 3,188,982 B | +476,142 B |
| Linked wasm consumer rodata | 1,452 B manifest probe | 41,474 B with catalog | +40,022 B (+39.1 KiB) |

The linked wasm delta is the real datum for the size budget: the rlib growth is
bitcode/metadata and does not reach a linked consumer. The +39.1 KiB of static
rodata is the explicit cost of replacing a runtime XSD engine for L2 and is
justified as required schema data; it will be tracked against the future WASM
package budget in E10.2. Starting from a larger consumer that also links the
parser code, the relative percentage is correspondingly smaller.

## Follow-ups

* E3.3 compiles each `PatternId` to a hand-written matcher and evaluates the
  simple-type descriptors (whitespace, lengths, patterns, inclusive bounds,
  enumerations).
* E3.4 walks the `ComplexType` particles to check order, cardinality and
  `choice`, using `ElementDecl::namespace`/`default_value` and wildcard rules.
* E3.5 checks L2 verdicts differentially against `xmllint --schema`; the XSD
  reader stays generator-only and is never a runtime dependency.
