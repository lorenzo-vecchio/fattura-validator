//! `codegen-schema`: compile the vendored XSDs into the static schema model.
//!
//! The generator uses a small XSD reader built on `quick-xml` (`ADR 0002`) and
//! emits `crates/fattura-core/src/schema/generated.rs`. The output is committed;
//! `codegen-schema --check` regenerates it in memory and fails on drift, so CI
//! catches a schema or generator change that was not committed together
//! (`PLAN §6 E3.2`).
//!
//! Constructs that the generator does not implement fail loudly instead of
//! being silently skipped (`ADR 0002`). `xsd-parser` 1.8 was evaluated and
//! rejected; see `docs/schema-model.md` for the rationale.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use quick_xml::events::Event;
use quick_xml::{Decoder, Reader, XmlVersion};
use sha2::{Digest, Sha256};

const XSD_NS: &str = "http://www.w3.org/2001/XMLSchema";
const MANIFEST_FILE: &str = "MANIFEST.tsv";
const GENERATED_RELATIVE: &str = "crates/fattura-core/src/schema/generated.rs";

/// A minimal XML element tree used only by the offline generator.
#[derive(Clone, Debug)]
struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Node>,
}

impl Node {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    fn required_attr(&self, name: &str, context: &str) -> Result<&str, String> {
        match self.attr(name) {
            Some(value) if !value.is_empty() => Ok(value),
            Some(_) => Err(format!("{context}: empty {name:?} attribute")),
            None => Err(format!("{context}: missing {name:?} attribute")),
        }
    }

    fn check_attrs(&self, allowed: &[&str], context: &str) -> Result<(), String> {
        for (key, _) in &self.attrs {
            if !allowed.contains(&key.as_str()) {
                return Err(format!(
                    "{context}: unsupported attribute {key:?} on <{}>",
                    self.name
                ));
            }
        }
        Ok(())
    }
}

/// A `QName` resolved against the in-scope namespace declarations.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RawQName {
    namespace: String,
    local: String,
}

/// In-scope namespace declarations of the schema root.
#[derive(Clone, Debug)]
struct NamespaceContext {
    default: Option<String>,
    prefixes: Vec<(String, String)>,
}

impl NamespaceContext {
    fn from_root(root: &Node) -> Result<Self, String> {
        let mut context = Self {
            default: None,
            prefixes: Vec::new(),
        };
        for (key, value) in &root.attrs {
            if key == "xmlns" {
                context.default = Some(value.clone());
            } else if let Some(prefix) = key.strip_prefix("xmlns:") {
                if prefix.is_empty() {
                    return Err("schema: empty xmlns prefix".to_owned());
                }
                context.prefixes.push((prefix.to_owned(), value.clone()));
            }
        }
        Ok(context)
    }

    fn resolve(&self, qname: &str, context: &str) -> Result<RawQName, String> {
        if let Some((prefix, local)) = qname.split_once(':') {
            if local.is_empty() || local.contains(':') {
                return Err(format!("{context}: malformed QName {qname:?}"));
            }
            let namespace = self
                .prefixes
                .iter()
                .find(|(candidate, _)| candidate == prefix)
                .map(|(_, uri)| uri.clone())
                .ok_or_else(|| {
                    format!("{context}: unknown namespace prefix {prefix:?} in QName {qname:?}")
                })?;
            Ok(RawQName {
                namespace,
                local: local.to_owned(),
            })
        } else {
            if qname.is_empty() {
                return Err(format!("{context}: empty QName"));
            }
            Ok(RawQName {
                namespace: self.default.clone().unwrap_or_default(),
                local: qname.to_owned(),
            })
        }
    }
}

/// Effective occurrence parsed from `minOccurs` / `maxOccurs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RawOccurrence {
    min: u32,
    /// `None` represents `unbounded`.
    max: Option<u32>,
}

/// An element particle before type resolution.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RawElement {
    Local {
        name: String,
        namespace: Option<String>,
        type_name: RawQName,
        occurs: RawOccurrence,
        default_value: Option<String>,
    },
    GlobalRef {
        target: RawQName,
        occurs: RawOccurrence,
    },
}

/// A particle tree before type resolution.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RawParticle {
    Element(RawElement),
    Sequence {
        occurs: RawOccurrence,
        items: Vec<RawParticle>,
    },
    Choice {
        occurs: RawOccurrence,
        items: Vec<RawParticle>,
    },
    Any {
        namespace: String,
        process_contents: String,
        occurs: RawOccurrence,
    },
}

/// An attribute declaration before type resolution.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RawAttribute {
    name: String,
    namespace: Option<String>,
    type_name: RawQName,
    required: bool,
}

/// Complex-type content before type resolution.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RawComplexContent {
    Particle(RawParticle),
    SimpleContent { base: RawQName },
}

/// A named complex type read from one XSD.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RawComplexType {
    name: String,
    namespace: String,
    mixed: bool,
    content: RawComplexContent,
    attributes: Vec<RawAttribute>,
}

/// A named simple type read from one XSD.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RawSimpleType {
    name: String,
    namespace: String,
    base: RawQName,
    white_space: Option<String>,
    length: Option<u32>,
    min_length: Option<u32>,
    max_length: Option<u32>,
    pattern: Option<String>,
    min_inclusive: Option<String>,
    max_inclusive: Option<String>,
    enumerations: Vec<String>,
}

/// A top-level `xs:element` declaration read from one XSD.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RawGlobalElement {
    name: String,
    type_name: RawQName,
}

/// One manifest row needed by the schema model.
#[derive(Clone, Debug)]
struct ManifestEntry {
    file: String,
    format: String,
    version: String,
    sha256: String,
}

/// Parsed contents of one vendored XSD.
#[derive(Clone, Debug)]
struct RawSchema {
    entry: ManifestEntry,
    target_namespace: String,
    element_form_qualified: bool,
    attribute_form_qualified: bool,
    global_elements: Vec<RawGlobalElement>,
    complex_types: Vec<RawComplexType>,
    simple_types: Vec<RawSimpleType>,
}

/// Built-in XSD types understood by the generator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Builtin {
    String,
    NormalizedString,
    Token,
    Decimal,
    Integer,
    Date,
    DateTime,
    Base64Binary,
    AnyUri,
    Id,
}

impl Builtin {
    fn from_qname(qname: &RawQName) -> Result<Self, String> {
        if qname.namespace != XSD_NS {
            return Err(format!(
                "unsupported restriction base {{{}}}{}; expected an XSD built-in type",
                qname.namespace, qname.local
            ));
        }
        match qname.local.as_str() {
            "string" => Ok(Self::String),
            "normalizedString" => Ok(Self::NormalizedString),
            "token" => Ok(Self::Token),
            "decimal" => Ok(Self::Decimal),
            "integer" => Ok(Self::Integer),
            "date" => Ok(Self::Date),
            "dateTime" => Ok(Self::DateTime),
            "base64Binary" => Ok(Self::Base64Binary),
            "anyURI" => Ok(Self::AnyUri),
            "ID" => Ok(Self::Id),
            other => Err(format!("unsupported XSD built-in type {other:?}")),
        }
    }

    fn variant(self) -> &'static str {
        match self {
            Self::String => "String",
            Self::NormalizedString => "NormalizedString",
            Self::Token => "Token",
            Self::Decimal => "Decimal",
            Self::Integer => "Integer",
            Self::Date => "Date",
            Self::DateTime => "DateTime",
            Self::Base64Binary => "Base64Binary",
            Self::AnyUri => "AnyUri",
            Self::Id => "Id",
        }
    }

    /// Default `whiteSpace` facet for this built-in (`P1 §7.3`).
    fn default_white_space(self) -> &'static str {
        match self {
            Self::String => "WhiteSpace::Preserve",
            Self::NormalizedString => "WhiteSpace::Replace",
            Self::Token
            | Self::Decimal
            | Self::Integer
            | Self::Date
            | Self::DateTime
            | Self::Base64Binary
            | Self::AnyUri
            | Self::Id => "WhiteSpace::Collapse",
        }
    }
}

/// A resolved global element used to resolve `ref="ds:Signature"`.
#[derive(Clone, Debug)]
struct ResolvedGlobal {
    name: String,
    namespace: String,
    type_ref: String,
}

/// Resolved simple-type fields ready for emission.
#[derive(Clone, Debug)]
struct ResolvedSimple {
    name: String,
    namespace: String,
    base_ref: String,
    white_space: String,
    min_length: Option<u32>,
    max_length: Option<u32>,
    pattern: Option<u16>,
    min_inclusive: Option<String>,
    max_inclusive: Option<String>,
    enumerations: Vec<String>,
}

/// Shared lookup tables while rendering complex types.
struct RenderContext<'a> {
    complex: &'a [RawComplexType],
    simple: &'a [RawSimpleType],
    globals: &'a [ResolvedGlobal],
}

/// Entry point for `cargo xtask codegen-schema [--check]`.
pub fn codegen_schema(check: bool) -> Result<String, String> {
    let generated = generate()?;
    let output_path = repo_root().join(GENERATED_RELATIVE);
    let digest = sha256_hex(generated.as_bytes());
    if check {
        let existing = fs::read_to_string(&output_path).map_err(|error| {
            format!(
                "cannot read {}: {error}; run `cargo xtask codegen-schema`",
                output_path.display()
            )
        })?;
        if existing != generated {
            return Err(format!(
                "{} is out of date; run `cargo xtask codegen-schema`",
                output_path.display()
            ));
        }
        return Ok(format!(
            "ok: static schema model matches generated.rs {digest}"
        ));
    }
    fs::write(&output_path, &generated)
        .map_err(|error| format!("cannot write {}: {error}", output_path.display()))?;
    Ok(format!("ok: wrote {} ({digest})", output_path.display()))
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn data_dir() -> PathBuf {
    repo_root().join("crates/fattura-core/data/xsd")
}

/// Reads the manifest, parses every schema and renders the generated file.
fn generate() -> Result<String, String> {
    let manifest_path = data_dir().join(MANIFEST_FILE);
    let manifest_bytes = fs::read(&manifest_path)
        .map_err(|error| format!("cannot read {}: {error}", manifest_path.display()))?;
    let manifest_text = std::str::from_utf8(&manifest_bytes)
        .map_err(|error| format!("{} is not UTF-8: {error}", manifest_path.display()))?;
    let entries = parse_manifest(manifest_text)?;
    let mut raw_schemas = Vec::new();
    for entry in &entries {
        raw_schemas.push(parse_schema(entry)?);
    }

    let registry = build_registry(&raw_schemas)?;
    let globals = build_globals(&raw_schemas, &registry)?;
    let (patterns, simple_types) = resolve_simple_types(&registry.simple)?;
    let render_context = RenderContext {
        complex: &registry.complex,
        simple: &registry.simple,
        globals: &globals,
    };
    let complex_types = render_complex_types(&render_context)?;

    let manifest_sha = sha256_hex(&manifest_bytes);
    render_file(
        &manifest_sha,
        &raw_schemas,
        &globals,
        &patterns,
        &simple_types,
        &complex_types,
    )
}

fn parse_manifest(text: &str) -> Result<Vec<ManifestEntry>, String> {
    let mut entries = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line_number = index.saturating_add(1);
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() != 7 {
            return Err(format!(
                "MANIFEST.tsv line {line_number}: expected 7 columns, got {}",
                fields.len()
            ));
        }
        let file = manifest_field(&fields, 0, line_number, "file")?;
        let format = manifest_field(&fields, 1, line_number, "format")?;
        let version = manifest_field(&fields, 2, line_number, "version")?;
        let sha256 = manifest_field(&fields, 6, line_number, "sha256")?;
        entries.push(ManifestEntry {
            file,
            format,
            version,
            sha256,
        });
    }
    if entries.is_empty() {
        return Err("MANIFEST.tsv contains no entries".to_owned());
    }
    Ok(entries)
}

fn manifest_field(
    fields: &[&str],
    index: usize,
    line_number: usize,
    name: &str,
) -> Result<String, String> {
    fields
        .get(index)
        .filter(|value| !value.is_empty())
        .map(|value| (*value).to_owned())
        .ok_or_else(|| format!("MANIFEST.tsv line {line_number}: missing {name}"))
}

/// Parses one vendored XSD into the raw generator model.
fn parse_schema(entry: &ManifestEntry) -> Result<RawSchema, String> {
    let path = data_dir().join(&entry.file);
    let bytes =
        fs::read(&path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let root = parse_xml(&bytes, &entry.file)?;
    if root.name != "schema" {
        return Err(format!(
            "{}: expected <schema> root, found <{}>",
            entry.file, root.name
        ));
    }
    validate_root_attrs(&root, &entry.file)?;
    let namespaces = NamespaceContext::from_root(&root)?;
    let target_namespace = root
        .required_attr("targetNamespace", &entry.file)?
        .to_owned();
    let element_form_qualified = parse_form_flag(
        root.attr("elementFormDefault"),
        "elementFormDefault",
        &entry.file,
    )?;
    let attribute_form_qualified = parse_form_flag(
        root.attr("attributeFormDefault"),
        "attributeFormDefault",
        &entry.file,
    )?;
    let parse_ctx = ParseContext {
        namespaces: &namespaces,
        file: &entry.file,
        target_namespace: &target_namespace,
        element_form_qualified,
        attribute_form_qualified,
    };
    let mut schema = RawSchema {
        entry: entry.clone(),
        target_namespace: target_namespace.clone(),
        element_form_qualified,
        attribute_form_qualified,
        global_elements: Vec::new(),
        complex_types: Vec::new(),
        simple_types: Vec::new(),
    };
    for child in &root.children {
        match child.name.as_str() {
            "annotation" | "import" => {}
            "element" => {
                schema
                    .global_elements
                    .push(parse_global_element(child, parse_ctx)?);
            }
            "complexType" => {
                schema
                    .complex_types
                    .push(parse_complex_type(child, parse_ctx)?);
            }
            "simpleType" => {
                schema
                    .simple_types
                    .push(parse_simple_type(child, parse_ctx)?);
            }
            other => {
                return Err(format!(
                    "{}: unsupported top-level schema element <{other}>",
                    entry.file
                ));
            }
        }
    }
    if schema.global_elements.is_empty() {
        return Err(format!("{}: schema declares no global element", entry.file));
    }
    Ok(schema)
}

fn validate_root_attrs(root: &Node, file: &str) -> Result<(), String> {
    for (key, _) in &root.attrs {
        if key == "xmlns" || key.starts_with("xmlns:") {
            continue;
        }
        if !matches!(
            key.as_str(),
            "targetNamespace" | "version" | "elementFormDefault" | "attributeFormDefault"
        ) {
            return Err(format!("{file}: unsupported <schema> attribute {key:?}"));
        }
    }
    Ok(())
}

fn parse_form_flag(value: Option<&str>, name: &str, file: &str) -> Result<bool, String> {
    match value {
        None | Some("unqualified") => Ok(false),
        Some("qualified") => Ok(true),
        Some(other) => Err(format!(
            "{file}: unsupported {name}={other:?}; expected qualified or unqualified"
        )),
    }
}

/// Per-schema context threaded through the parser.
#[derive(Clone, Copy)]
struct ParseContext<'a> {
    namespaces: &'a NamespaceContext,
    file: &'a str,
    target_namespace: &'a str,
    element_form_qualified: bool,
    attribute_form_qualified: bool,
}

impl ParseContext<'_> {
    fn resolve(&self, value: &str, field: &str) -> Result<RawQName, String> {
        self.namespaces
            .resolve(value, &format!("{}: {field}", self.file))
    }

    fn local_namespace(&self) -> Option<String> {
        if self.element_form_qualified {
            Some(self.target_namespace.to_owned())
        } else {
            None
        }
    }

    fn attribute_namespace(&self) -> Option<String> {
        if self.attribute_form_qualified {
            Some(self.target_namespace.to_owned())
        } else {
            None
        }
    }
}

fn parse_global_element(node: &Node, ctx: ParseContext<'_>) -> Result<RawGlobalElement, String> {
    node.check_attrs(&["name", "type"], ctx.file)?;
    let name = node.required_attr("name", ctx.file)?.to_owned();
    let type_value = node.required_attr("type", ctx.file)?;
    let type_name = ctx.resolve(type_value, "top-level element type")?;
    Ok(RawGlobalElement { name, type_name })
}

fn parse_complex_type(node: &Node, ctx: ParseContext<'_>) -> Result<RawComplexType, String> {
    node.check_attrs(&["name", "mixed"], ctx.file)?;
    let name = node.required_attr("name", ctx.file)?.to_owned();
    let mixed = match node.attr("mixed") {
        None | Some("false") => false,
        Some("true") => true,
        Some(other) => {
            return Err(format!(
                "{}: complexType {name}: unsupported mixed={other:?}",
                ctx.file
            ));
        }
    };
    let mut content = None;
    let mut attributes = Vec::new();
    for child in &node.children {
        match child.name.as_str() {
            "annotation" => {}
            "sequence" | "choice" => {
                if content.is_some() {
                    return Err(format!(
                        "{}: complexType {name}: multiple content particles",
                        ctx.file
                    ));
                }
                content = Some(RawComplexContent::Particle(parse_particle(child, ctx)?));
            }
            "simpleContent" => {
                if content.is_some() {
                    return Err(format!(
                        "{}: complexType {name}: multiple content particles",
                        ctx.file
                    ));
                }
                let (base, mut simple_attrs) = parse_simple_content(child, ctx, &name)?;
                content = Some(RawComplexContent::SimpleContent { base });
                attributes.append(&mut simple_attrs);
            }
            "attribute" => attributes.push(parse_attribute(child, ctx)?),
            other => {
                return Err(format!(
                    "{}: unsupported child <{other}> of complexType {name}",
                    ctx.file
                ));
            }
        }
    }
    let content = content.ok_or_else(|| {
        format!(
            "{}: complexType {name}: empty content models are not supported",
            ctx.file
        )
    })?;
    Ok(RawComplexType {
        name,
        namespace: ctx.target_namespace.to_owned(),
        mixed,
        content,
        attributes,
    })
}

fn parse_simple_content(
    node: &Node,
    ctx: ParseContext<'_>,
    type_name: &str,
) -> Result<(RawQName, Vec<RawAttribute>), String> {
    node.check_attrs(&[], ctx.file)?;
    let mut extension = None;
    for child in &node.children {
        match child.name.as_str() {
            "annotation" => {}
            "extension" => {
                if extension.is_some() {
                    return Err(format!(
                        "{}: complexType {type_name}: multiple simpleContent extensions",
                        ctx.file
                    ));
                }
                extension = Some(child);
            }
            other => {
                return Err(format!(
                    "{}: unsupported child <{other}> of simpleContent",
                    ctx.file
                ));
            }
        }
    }
    let extension = extension.ok_or_else(|| {
        format!(
            "{}: complexType {type_name}: simpleContent without extension",
            ctx.file
        )
    })?;
    extension.check_attrs(&["base"], ctx.file)?;
    let base_value = extension.required_attr("base", ctx.file)?;
    let base = ctx.resolve(base_value, "simpleContent extension base")?;
    let mut attributes = Vec::new();
    for child in &extension.children {
        match child.name.as_str() {
            "annotation" => {}
            "attribute" => attributes.push(parse_attribute(child, ctx)?),
            other => {
                return Err(format!(
                    "{}: unsupported child <{other}> of simpleContent extension",
                    ctx.file
                ));
            }
        }
    }
    Ok((base, attributes))
}

fn parse_attribute(node: &Node, ctx: ParseContext<'_>) -> Result<RawAttribute, String> {
    node.check_attrs(&["name", "type", "use"], ctx.file)?;
    let name = node.required_attr("name", ctx.file)?.to_owned();
    let type_value = node.required_attr("type", ctx.file)?;
    let type_name = ctx.resolve(type_value, "attribute type")?;
    let required = match node.attr("use") {
        None | Some("optional") => false,
        Some("required") => true,
        Some(other) => {
            return Err(format!(
                "{}: attribute {name}: unsupported use={other:?}",
                ctx.file
            ));
        }
    };
    Ok(RawAttribute {
        name,
        namespace: ctx.attribute_namespace(),
        type_name,
        required,
    })
}

fn parse_particle(node: &Node, ctx: ParseContext<'_>) -> Result<RawParticle, String> {
    match node.name.as_str() {
        "sequence" | "choice" => parse_group(node, ctx),
        "element" => Ok(RawParticle::Element(parse_element(node, ctx)?)),
        "any" => parse_any(node, ctx),
        other => Err(format!("{}: unsupported particle <{other}>", ctx.file)),
    }
}

fn parse_group(node: &Node, ctx: ParseContext<'_>) -> Result<RawParticle, String> {
    node.check_attrs(&["minOccurs", "maxOccurs"], ctx.file)?;
    let occurs = parse_occurrence(node, ctx)?;
    let mut items = Vec::new();
    for child in &node.children {
        match child.name.as_str() {
            "annotation" => {}
            "element" | "sequence" | "choice" | "any" => {
                items.push(parse_particle(child, ctx)?);
            }
            other => {
                return Err(format!(
                    "{}: unsupported child <{other}> of <{}>",
                    ctx.file, node.name
                ));
            }
        }
    }
    if node.name == "sequence" {
        Ok(RawParticle::Sequence { occurs, items })
    } else {
        Ok(RawParticle::Choice { occurs, items })
    }
}

fn parse_element(node: &Node, ctx: ParseContext<'_>) -> Result<RawElement, String> {
    node.check_attrs(
        &["name", "type", "ref", "minOccurs", "maxOccurs", "default"],
        ctx.file,
    )?;
    let occurs = parse_occurrence(node, ctx)?;
    match (node.attr("name"), node.attr("type"), node.attr("ref")) {
        (Some(name), Some(type_value), None) => {
            if name.is_empty() {
                return Err(format!("{}: element with empty name", ctx.file));
            }
            let type_name = ctx.resolve(type_value, "element type")?;
            Ok(RawElement::Local {
                name: name.to_owned(),
                namespace: ctx.local_namespace(),
                type_name,
                occurs,
                default_value: node.attr("default").map(str::to_owned),
            })
        }
        (None, None, Some(ref_value)) => {
            let target = ctx.resolve(ref_value, "element ref")?;
            Ok(RawElement::GlobalRef { target, occurs })
        }
        _ => Err(format!(
            "{}: element must declare name+type or ref (attrs: {:?})",
            ctx.file, node.attrs
        )),
    }
}

fn parse_any(node: &Node, ctx: ParseContext<'_>) -> Result<RawParticle, String> {
    node.check_attrs(
        &["namespace", "processContents", "minOccurs", "maxOccurs"],
        ctx.file,
    )?;
    let namespace = match node.attr("namespace") {
        None | Some("##any") => "##any",
        Some("##other") => "##other",
        Some(other) => {
            return Err(format!(
                "{}: unsupported xs:any namespace={other:?}",
                ctx.file
            ));
        }
    };
    let process_contents = match node.attr("processContents") {
        None | Some("strict") => "strict",
        Some("lax") => "lax",
        Some("skip") => "skip",
        Some(other) => {
            return Err(format!(
                "{}: unsupported xs:any processContents={other:?}",
                ctx.file
            ));
        }
    };
    Ok(RawParticle::Any {
        namespace: namespace.to_owned(),
        process_contents: process_contents.to_owned(),
        occurs: parse_occurrence(node, ctx)?,
    })
}

fn parse_occurrence(node: &Node, ctx: ParseContext<'_>) -> Result<RawOccurrence, String> {
    let min = match node.attr("minOccurs") {
        Some(value) => parse_u32(value, "minOccurs", ctx.file)?,
        None => 1,
    };
    let max = match node.attr("maxOccurs") {
        None => Some(1),
        Some("unbounded") => None,
        Some(value) => Some(parse_u32(value, "maxOccurs", ctx.file)?),
    };
    if let Some(max) = max {
        if max < min {
            return Err(format!(
                "{}: invalid occurrence range {min}..{max}",
                ctx.file
            ));
        }
    }
    Ok(RawOccurrence { min, max })
}

fn parse_u32(value: &str, field: &str, file: &str) -> Result<u32, String> {
    value
        .parse::<u32>()
        .map_err(|_| format!("{file}: invalid {field} value {value:?}"))
}

fn parse_simple_type(node: &Node, ctx: ParseContext<'_>) -> Result<RawSimpleType, String> {
    node.check_attrs(&["name"], ctx.file)?;
    let name = node.required_attr("name", ctx.file)?.to_owned();
    let mut restriction = None;
    for child in &node.children {
        match child.name.as_str() {
            "annotation" => {}
            "restriction" => {
                if restriction.is_some() {
                    return Err(format!(
                        "{}: simpleType {name}: multiple restrictions",
                        ctx.file
                    ));
                }
                restriction = Some(child);
            }
            other => {
                return Err(format!(
                    "{}: unsupported child <{other}> of simpleType {name}",
                    ctx.file
                ));
            }
        }
    }
    let restriction = restriction.ok_or_else(|| {
        format!(
            "{}: simpleType {name}: only restriction simpleTypes are supported",
            ctx.file
        )
    })?;
    restriction.check_attrs(&["base"], ctx.file)?;
    let base_value = restriction.required_attr("base", ctx.file)?;
    let base = ctx.resolve(base_value, "simpleType restriction base")?;
    let mut simple = RawSimpleType {
        name,
        namespace: ctx.target_namespace.to_owned(),
        base,
        white_space: None,
        length: None,
        min_length: None,
        max_length: None,
        pattern: None,
        min_inclusive: None,
        max_inclusive: None,
        enumerations: Vec::new(),
    };
    for facet in &restriction.children {
        parse_facet(facet, ctx, &mut simple)?;
    }
    Ok(simple)
}

fn parse_facet(
    node: &Node,
    ctx: ParseContext<'_>,
    simple: &mut RawSimpleType,
) -> Result<(), String> {
    let name = simple.name.clone();
    match node.name.as_str() {
        "annotation" => Ok(()),
        "enumeration" => {
            node.check_attrs(&["value"], ctx.file)?;
            simple
                .enumerations
                .push(node.required_attr("value", ctx.file)?.to_owned());
            Ok(())
        }
        "pattern" => {
            node.check_attrs(&["value"], ctx.file)?;
            if simple.pattern.is_some() {
                return Err(format!(
                    "{}: simpleType {name}: multiple xs:pattern facets are not supported",
                    ctx.file
                ));
            }
            simple.pattern = Some(node.required_attr("value", ctx.file)?.to_owned());
            Ok(())
        }
        "length" => {
            node.check_attrs(&["value"], ctx.file)?;
            let value = parse_u32(node.required_attr("value", ctx.file)?, "length", ctx.file)?;
            set_once(&mut simple.length, value, "length", &name, ctx.file)
        }
        "minLength" => {
            node.check_attrs(&["value"], ctx.file)?;
            let value = parse_u32(
                node.required_attr("value", ctx.file)?,
                "minLength",
                ctx.file,
            )?;
            set_once(&mut simple.min_length, value, "minLength", &name, ctx.file)
        }
        "maxLength" => {
            node.check_attrs(&["value"], ctx.file)?;
            let value = parse_u32(
                node.required_attr("value", ctx.file)?,
                "maxLength",
                ctx.file,
            )?;
            set_once(&mut simple.max_length, value, "maxLength", &name, ctx.file)
        }
        "whiteSpace" => {
            node.check_attrs(&["value"], ctx.file)?;
            let value = node.required_attr("value", ctx.file)?;
            if !matches!(value, "preserve" | "replace" | "collapse") {
                return Err(format!(
                    "{}: simpleType {name}: unsupported whiteSpace {value:?}",
                    ctx.file
                ));
            }
            if simple.white_space.is_some() {
                return Err(format!(
                    "{}: simpleType {name}: duplicate whiteSpace facet",
                    ctx.file
                ));
            }
            simple.white_space = Some(value.to_owned());
            Ok(())
        }
        "minInclusive" => {
            node.check_attrs(&["value"], ctx.file)?;
            let value = node.required_attr("value", ctx.file)?.to_owned();
            set_once(
                &mut simple.min_inclusive,
                value,
                "minInclusive",
                &name,
                ctx.file,
            )
        }
        "maxInclusive" => {
            node.check_attrs(&["value"], ctx.file)?;
            let value = node.required_attr("value", ctx.file)?.to_owned();
            set_once(
                &mut simple.max_inclusive,
                value,
                "maxInclusive",
                &name,
                ctx.file,
            )
        }
        other => Err(format!(
            "{}: simpleType {name}: unsupported facet <{other}>",
            ctx.file
        )),
    }
}

fn set_once<T>(
    slot: &mut Option<T>,
    value: T,
    facet: &str,
    type_name: &str,
    file: &str,
) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!(
            "{file}: simpleType {type_name}: duplicate {facet} facet"
        ));
    }
    *slot = Some(value);
    Ok(())
}

/// The unique type tables shared by all schemas.
struct TypeRegistry {
    complex: Vec<RawComplexType>,
    simple: Vec<RawSimpleType>,
}

fn build_registry(schemas: &[RawSchema]) -> Result<TypeRegistry, String> {
    let mut complex = Vec::new();
    let mut simple = Vec::new();
    for schema in schemas {
        for ct in &schema.complex_types {
            if simple
                .iter()
                .any(|st: &RawSimpleType| st.namespace == ct.namespace && st.name == ct.name)
            {
                return Err(format!(
                    "{}: type name {:?} is both complex and simple",
                    schema.entry.file, ct.name
                ));
            }
            if let Some(position) = complex.iter().position(|existing: &RawComplexType| {
                existing.namespace == ct.namespace && existing.name == ct.name
            }) {
                if complex.get(position) != Some(ct) {
                    return Err(format!(
                        "conflicting duplicate complexType {:?} in {}",
                        ct.name, schema.entry.file
                    ));
                }
            } else {
                complex.push(ct.clone());
            }
        }
        for st in &schema.simple_types {
            if complex
                .iter()
                .any(|ct: &RawComplexType| ct.namespace == st.namespace && ct.name == st.name)
            {
                return Err(format!(
                    "{}: type name {:?} is both complex and simple",
                    schema.entry.file, st.name
                ));
            }
            if let Some(position) = simple.iter().position(|existing: &RawSimpleType| {
                existing.namespace == st.namespace && existing.name == st.name
            }) {
                if simple.get(position) != Some(st) {
                    return Err(format!(
                        "conflicting duplicate simpleType {:?} in {}",
                        st.name, schema.entry.file
                    ));
                }
            } else {
                simple.push(st.clone());
            }
        }
    }
    Ok(TypeRegistry { complex, simple })
}

fn build_globals(
    schemas: &[RawSchema],
    registry: &TypeRegistry,
) -> Result<Vec<ResolvedGlobal>, String> {
    let mut globals: Vec<ResolvedGlobal> = Vec::new();
    for schema in schemas {
        for element in &schema.global_elements {
            let type_ref = resolve_type_ref(
                &element.type_name,
                &registry.complex,
                &registry.simple,
                &format!("{}: global element {}", schema.entry.file, element.name),
            )?;
            if let Some(existing) = globals.iter().find(|global| {
                global.namespace == schema.target_namespace && global.name == element.name
            }) {
                if existing.type_ref != type_ref {
                    return Err(format!(
                        "conflicting duplicate global element {} in {}",
                        element.name, schema.entry.file
                    ));
                }
            } else {
                globals.push(ResolvedGlobal {
                    name: element.name.clone(),
                    namespace: schema.target_namespace.clone(),
                    type_ref,
                });
            }
        }
    }
    Ok(globals)
}

fn resolve_type_ref(
    qname: &RawQName,
    complex: &[RawComplexType],
    simple: &[RawSimpleType],
    context: &str,
) -> Result<String, String> {
    if qname.namespace == XSD_NS {
        let builtin = Builtin::from_qname(qname)?;
        return Ok(format!(
            "TypeRef::Builtin(BuiltinType::{})",
            builtin.variant()
        ));
    }
    if let Some(position) = complex.iter().position(|candidate| {
        candidate.namespace == qname.namespace && candidate.name == qname.local
    }) {
        let id = to_id(position, "complex type")?;
        return Ok(format!("TypeRef::Complex({id})"));
    }
    if let Some(position) = simple.iter().position(|candidate| {
        candidate.namespace == qname.namespace && candidate.name == qname.local
    }) {
        let id = to_id(position, "simple type")?;
        return Ok(format!("TypeRef::Simple({id})"));
    }
    Err(format!(
        "{context}: unresolved type QName {{{}}}{}",
        qname.namespace, qname.local
    ))
}

fn to_id(value: usize, what: &str) -> Result<u16, String> {
    u16::try_from(value).map_err(|_| format!("{what} table exceeds u16 index range"))
}

fn resolve_simple_types(
    simple: &[RawSimpleType],
) -> Result<(Vec<String>, Vec<ResolvedSimple>), String> {
    let mut patterns: Vec<String> = Vec::new();
    let mut resolved = Vec::new();
    for raw in simple {
        let builtin = Builtin::from_qname(&raw.base)?;
        let white_space = match raw.white_space.as_deref() {
            None => builtin.default_white_space().to_owned(),
            Some("preserve") => "WhiteSpace::Preserve".to_owned(),
            Some("replace") => "WhiteSpace::Replace".to_owned(),
            Some("collapse") => "WhiteSpace::Collapse".to_owned(),
            Some(other) => {
                return Err(format!(
                    "simpleType {}: unsupported whiteSpace {other:?}",
                    raw.name
                ));
            }
        };
        let (min_length, max_length) = length_bounds(raw)?;
        let pattern = match raw.pattern.as_deref() {
            Some(source) => Some(intern_pattern(&mut patterns, source)?),
            None => None,
        };
        let min_inclusive = match raw.min_inclusive.as_deref() {
            Some(value) => Some(render_bound(value, builtin, &raw.name, "minInclusive")?),
            None => None,
        };
        let max_inclusive = match raw.max_inclusive.as_deref() {
            Some(value) => Some(render_bound(value, builtin, &raw.name, "maxInclusive")?),
            None => None,
        };
        resolved.push(ResolvedSimple {
            name: raw.name.clone(),
            namespace: raw.namespace.clone(),
            base_ref: format!("TypeRef::Builtin(BuiltinType::{})", builtin.variant()),
            white_space,
            min_length,
            max_length,
            pattern,
            min_inclusive,
            max_inclusive,
            enumerations: raw.enumerations.clone(),
        });
    }
    Ok((patterns, resolved))
}

fn length_bounds(raw: &RawSimpleType) -> Result<(Option<u32>, Option<u32>), String> {
    match (raw.length, raw.min_length, raw.max_length) {
        (Some(length), None, None) => Ok((Some(length), Some(length))),
        (Some(_), _, _) => Err(format!(
            "simpleType {}: xs:length cannot coexist with minLength/maxLength",
            raw.name
        )),
        (None, min, max) => {
            if let (Some(min), Some(max)) = (min, max) {
                if min > max {
                    return Err(format!(
                        "simpleType {}: minLength {min} exceeds maxLength {max}",
                        raw.name
                    ));
                }
            }
            Ok((min, max))
        }
    }
}

fn intern_pattern(patterns: &mut Vec<String>, source: &str) -> Result<u16, String> {
    if let Some(position) = patterns.iter().position(|candidate| candidate == source) {
        return to_id(position, "pattern");
    }
    patterns.push(source.to_owned());
    to_id(patterns.len().saturating_sub(1), "pattern")
}

fn render_bound(
    value: &str,
    base: Builtin,
    type_name: &str,
    facet: &str,
) -> Result<String, String> {
    match base {
        Builtin::Integer => {
            let parsed = parse_i64(value).map_err(|_| {
                format!("simpleType {type_name}: invalid {facet} integer {value:?}")
            })?;
            Ok(format!("FacetValue::Integer({parsed})"))
        }
        Builtin::Decimal => {
            let (mantissa, scale) = parse_decimal(value).map_err(|error| {
                format!("simpleType {type_name}: invalid {facet} decimal {value:?}: {error}")
            })?;
            Ok(format!(
                "FacetValue::Decimal {{ mantissa: {mantissa}, scale: {scale} }}"
            ))
        }
        Builtin::Date => {
            let (year, month, day) = parse_date(value).map_err(|error| {
                format!("simpleType {type_name}: invalid {facet} date {value:?}: {error}")
            })?;
            Ok(format!(
                "FacetValue::Date {{ year: {year}, month: {month}, day: {day} }}"
            ))
        }
        other => Err(format!(
            "simpleType {type_name}: {facet} is not supported on base xs:{}",
            other.variant()
        )),
    }
}

fn parse_i64(value: &str) -> Result<i64, String> {
    value
        .parse::<i64>()
        .map_err(|_| "not a signed 64-bit integer".to_owned())
}

/// Parses an exact XSD decimal lexical value into `(mantissa, scale)`.
fn parse_decimal(value: &str) -> Result<(i128, u8), String> {
    let (negative, digits) = match value.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, value.strip_prefix('+').unwrap_or(value)),
    };
    if digits.is_empty() {
        return Err("empty decimal".to_owned());
    }
    let (integer_part, fraction_part) = match digits.split_once('.') {
        Some((integer, fraction)) => (integer, fraction),
        None => (digits, ""),
    };
    if integer_part.is_empty() && fraction_part.is_empty() {
        return Err("decimal has no digits".to_owned());
    }
    if fraction_part.contains('.') {
        return Err("multiple decimal points".to_owned());
    }
    let scale =
        u8::try_from(fraction_part.len()).map_err(|_| "decimal scale exceeds 255".to_owned())?;
    if scale > 38 {
        return Err("decimal scale exceeds i128 precision".to_owned());
    }
    let mut mantissa: i128 = 0;
    for byte in integer_part.bytes().chain(fraction_part.bytes()) {
        if !byte.is_ascii_digit() {
            return Err(format!("invalid decimal digit {:?}", char::from(byte)));
        }
        let digit = i128::from(byte.saturating_sub(b'0'));
        mantissa = mantissa
            .checked_mul(10)
            .and_then(|value| value.checked_add(digit))
            .ok_or_else(|| "decimal overflows i128".to_owned())?;
    }
    if negative {
        mantissa = mantissa
            .checked_neg()
            .ok_or_else(|| "decimal negation overflows i128".to_owned())?;
    }
    Ok((mantissa, scale))
}

/// Parses an XSD `YYYY-MM-DD` date into calendar fields.
fn parse_date(value: &str) -> Result<(i16, u8, u8), String> {
    let mut parts = value.split('-');
    let year_text = parts.next().ok_or_else(|| "missing year".to_owned())?;
    let month_text = parts.next().ok_or_else(|| "missing month".to_owned())?;
    let day_text = parts.next().ok_or_else(|| "missing day".to_owned())?;
    if parts.next().is_some()
        || year_text.len() != 4
        || month_text.len() != 2
        || day_text.len() != 2
    {
        return Err("expected YYYY-MM-DD".to_owned());
    }
    let year = year_text
        .parse::<i16>()
        .map_err(|_| "invalid year".to_owned())?;
    let month = month_text
        .parse::<u8>()
        .map_err(|_| "invalid month".to_owned())?;
    let day = day_text
        .parse::<u8>()
        .map_err(|_| "invalid day".to_owned())?;
    if !(1..=12).contains(&month) {
        return Err("month out of range".to_owned());
    }
    let max_day = days_in_month(year, month);
    if day == 0 || day > max_day {
        return Err("day out of range".to_owned());
    }
    Ok((year, month, day))
}

fn days_in_month(year: i16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn render_complex_types(context: &RenderContext<'_>) -> Result<Vec<String>, String> {
    let mut rendered = Vec::new();
    for complex in context.complex {
        rendered.push(render_complex_type(complex, context)?);
    }
    Ok(rendered)
}

fn render_complex_type(
    complex: &RawComplexType,
    context: &RenderContext<'_>,
) -> Result<String, String> {
    let mut out = String::new();
    out.push_str("ComplexType {\n");
    let _ = writeln!(out, "    name: {:?},", complex.name);
    let _ = writeln!(out, "    namespace: {:?},", complex.namespace);
    let _ = writeln!(out, "    mixed: {},", complex.mixed);
    match &complex.content {
        RawComplexContent::Particle(particle) => {
            out.push_str("    content: ComplexContent::Particle(\n");
            render_particle(particle, context, &mut out, 2)?;
            out.push_str("    ),\n");
        }
        RawComplexContent::SimpleContent { base } => {
            let base_ref = resolve_type_ref(
                base,
                context.complex,
                context.simple,
                &format!("simpleContent base in {}", complex.name),
            )?;
            let _ = writeln!(
                out,
                "    content: ComplexContent::Simple {{ base: {base_ref} }},"
            );
        }
    }
    render_attributes(&complex.attributes, context, &mut out)?;
    out.push_str("},\n");
    Ok(out)
}

fn render_attributes(
    attributes: &[RawAttribute],
    context: &RenderContext<'_>,
    out: &mut String,
) -> Result<(), String> {
    if attributes.is_empty() {
        out.push_str("    attributes: &[],\n");
        return Ok(());
    }
    out.push_str("    attributes: &[\n");
    for attribute in attributes {
        let type_ref = resolve_type_ref(
            &attribute.type_name,
            context.complex,
            context.simple,
            &format!("attribute {}", attribute.name),
        )?;
        out.push_str("        AttributeDecl {\n");
        let _ = writeln!(out, "            name: {:?},", attribute.name);
        let _ = writeln!(
            out,
            "            namespace: {},",
            option_string(attribute.namespace.as_deref())
        );
        let _ = writeln!(out, "            type_ref: {type_ref},");
        let _ = writeln!(
            out,
            "            use_kind: AttributeUse::{},",
            if attribute.required {
                "Required"
            } else {
                "Optional"
            }
        );
        out.push_str("        },\n");
    }
    out.push_str("    ],\n");
    Ok(())
}

fn render_particle(
    particle: &RawParticle,
    context: &RenderContext<'_>,
    out: &mut String,
    indent: usize,
) -> Result<(), String> {
    match particle {
        RawParticle::Element(element) => render_element_particle(element, context, out, indent),
        RawParticle::Sequence { occurs, items } => {
            render_group("Sequence", *occurs, items, context, out, indent)
        }
        RawParticle::Choice { occurs, items } => {
            render_group("Choice", *occurs, items, context, out, indent)
        }
        RawParticle::Any {
            namespace,
            process_contents,
            occurs,
        } => {
            push_indent(out, indent);
            out.push_str("Particle::Any(Wildcard {\n");
            push_indent(out, indent.saturating_add(1));
            let _ = writeln!(
                out,
                "namespace: WildcardNamespace::{},",
                if namespace == "##other" {
                    "Other"
                } else {
                    "Any"
                }
            );
            push_indent(out, indent.saturating_add(1));
            let _ = writeln!(
                out,
                "process_contents: ProcessContents::{},",
                match process_contents.as_str() {
                    "lax" => "Lax",
                    "skip" => "Skip",
                    _ => "Strict",
                }
            );
            push_indent(out, indent.saturating_add(1));
            let _ = writeln!(out, "occurs: {},", render_occurrence(*occurs));
            push_indent(out, indent);
            out.push_str("}),\n");
            Ok(())
        }
    }
}

fn render_group(
    kind: &str,
    occurs: RawOccurrence,
    items: &[RawParticle],
    context: &RenderContext<'_>,
    out: &mut String,
    indent: usize,
) -> Result<(), String> {
    push_indent(out, indent);
    let _ = writeln!(out, "Particle::{kind}(Group {{");
    push_indent(out, indent.saturating_add(1));
    let _ = writeln!(out, "occurs: {},", render_occurrence(occurs));
    if items.is_empty() {
        push_indent(out, indent.saturating_add(1));
        out.push_str("items: &[],\n");
    } else {
        push_indent(out, indent.saturating_add(1));
        out.push_str("items: &[\n");
        for item in items {
            render_particle(item, context, out, indent.saturating_add(2))?;
        }
        push_indent(out, indent.saturating_add(1));
        out.push_str("],\n");
    }
    push_indent(out, indent);
    out.push_str("}),\n");
    Ok(())
}

fn render_element_particle(
    element: &RawElement,
    context: &RenderContext<'_>,
    out: &mut String,
    indent: usize,
) -> Result<(), String> {
    match element {
        RawElement::Local {
            name,
            namespace,
            type_name,
            occurs,
            default_value,
        } => {
            let type_ref = resolve_type_ref(
                type_name,
                context.complex,
                context.simple,
                &format!("element {name}"),
            )?;
            render_element_decl(
                name,
                namespace.as_deref(),
                &type_ref,
                *occurs,
                default_value.as_deref(),
                out,
                indent,
            );
            Ok(())
        }
        RawElement::GlobalRef { target, occurs } => {
            let global = context
                .globals
                .iter()
                .find(|global| global.namespace == target.namespace && global.name == target.local)
                .ok_or_else(|| {
                    format!(
                        "unresolved global element ref {{{}}}{}",
                        target.namespace, target.local
                    )
                })?;
            render_element_decl(
                &global.name,
                Some(&global.namespace),
                &global.type_ref,
                *occurs,
                None,
                out,
                indent,
            );
            Ok(())
        }
    }
}

fn render_element_decl(
    name: &str,
    namespace: Option<&str>,
    type_ref: &str,
    occurs: RawOccurrence,
    default_value: Option<&str>,
    out: &mut String,
    indent: usize,
) {
    push_indent(out, indent);
    out.push_str("Particle::Element(ElementDecl {\n");
    push_indent(out, indent.saturating_add(1));
    let _ = writeln!(out, "name: {name:?},");
    push_indent(out, indent.saturating_add(1));
    let _ = writeln!(out, "namespace: {},", option_string(namespace));
    push_indent(out, indent.saturating_add(1));
    let _ = writeln!(out, "type_ref: {type_ref},");
    push_indent(out, indent.saturating_add(1));
    let _ = writeln!(out, "occurs: {},", render_occurrence(occurs));
    push_indent(out, indent.saturating_add(1));
    let _ = writeln!(out, "default_value: {},", option_string(default_value));
    push_indent(out, indent);
    out.push_str("}),\n");
}

fn render_occurrence(occurs: RawOccurrence) -> String {
    match (occurs.min, occurs.max) {
        (1, Some(1)) => "Occurrence::ONE".to_owned(),
        (0, Some(1)) => "Occurrence::OPTIONAL".to_owned(),
        (1, None) => "Occurrence::ONE_OR_MORE".to_owned(),
        (0, None) => "Occurrence::ZERO_OR_MORE".to_owned(),
        (min, Some(max)) => {
            format!("Occurrence {{ min: {min}, max: MaxOccurs::Bounded({max}) }}")
        }
        (min, None) => format!("Occurrence {{ min: {min}, max: MaxOccurs::Unbounded }}"),
    }
}

fn option_string(value: Option<&str>) -> String {
    match value {
        Some(text) => format!("Some({text:?})"),
        None => "None".to_owned(),
    }
}

fn push_indent(out: &mut String, indent: usize) {
    for _ in 0..indent {
        out.push_str("    ");
    }
}

fn render_file(
    manifest_sha: &str,
    schemas: &[RawSchema],
    globals: &[ResolvedGlobal],
    patterns: &[String],
    simple_types: &[ResolvedSimple],
    complex_types: &[String],
) -> Result<String, String> {
    let mut out = String::new();
    out.push_str("// @generated by `cargo xtask codegen-schema` from crates/fattura-core/data/xsd/MANIFEST.tsv.\n");
    out.push_str("// Do not edit by hand; run the generator and commit the result.\n\n");
    out.push_str("use super::model::{\n");
    out.push_str(
        "    AttributeDecl, AttributeUse, BuiltinType, ComplexContent, ComplexType, ElementDecl, FacetValue,\n",
    );
    out.push_str(
        "    GlobalElement, Group, Occurrence, Particle, ProcessContents, SchemaCatalog, SchemaDescriptor,\n",
    );
    out.push_str("    SimpleType, TypeRef, WhiteSpace, Wildcard, WildcardNamespace,\n");
    out.push_str("};\n\n");
    out.push_str("/// Static schema model compiled from the vendored XSDs (E3.2, `ADR 0002`).\n");
    out.push_str("///\n");
    out.push_str("/// Generated by `cargo xtask codegen-schema`; do not edit by hand.\n");
    out.push_str("#[rustfmt::skip]\n");
    out.push_str("pub static SCHEMA_CATALOG: SchemaCatalog = SchemaCatalog {\n");
    let _ = writeln!(out, "    manifest_sha256: {manifest_sha:?},");
    out.push_str("    schemas: &[\n");
    for schema in schemas {
        render_schema_descriptor(schema, globals, &mut out)?;
    }
    out.push_str("    ],\n");
    out.push_str("    complex_types: &[\n");
    for complex in complex_types {
        for line in complex.lines() {
            out.push_str("        ");
            out.push_str(line);
            out.push('\n');
        }
    }
    out.push_str("    ],\n");
    render_simple_types(simple_types, &mut out);
    out.push_str("    patterns: &[\n");
    for pattern in patterns {
        let _ = writeln!(out, "        {pattern:?},");
    }
    out.push_str("    ],\n");
    out.push_str("};\n");
    Ok(out)
}

fn render_schema_descriptor(
    schema: &RawSchema,
    globals: &[ResolvedGlobal],
    out: &mut String,
) -> Result<(), String> {
    let mut rendered_globals = Vec::new();
    for element in &schema.global_elements {
        let global = globals
            .iter()
            .find(|global| {
                global.namespace == schema.target_namespace && global.name == element.name
            })
            .ok_or_else(|| format!("missing resolved global element {}", element.name))?;
        rendered_globals.push(global.clone());
    }
    let root = rendered_globals
        .first()
        .ok_or_else(|| format!("{}: no global element", schema.entry.file))?
        .clone();
    out.push_str("        SchemaDescriptor {\n");
    let _ = writeln!(out, "            format: {:?},", schema.entry.format);
    let _ = writeln!(out, "            version: {:?},", schema.entry.version);
    let _ = writeln!(out, "            source_file: {:?},", schema.entry.file);
    let _ = writeln!(out, "            source_sha256: {:?},", schema.entry.sha256);
    let _ = writeln!(
        out,
        "            target_namespace: {:?},",
        schema.target_namespace
    );
    let _ = writeln!(
        out,
        "            element_form_qualified: {},",
        schema.element_form_qualified
    );
    let _ = writeln!(
        out,
        "            attribute_form_qualified: {},",
        schema.attribute_form_qualified
    );
    render_global_element("            root: ", &root, out);
    out.push_str("            global_elements: &[\n");
    for global in &rendered_globals {
        render_global_element("                ", global, out);
    }
    out.push_str("            ],\n");
    out.push_str("        },\n");
    Ok(())
}

fn render_global_element(prefix: &str, global: &ResolvedGlobal, out: &mut String) {
    let _ = writeln!(
        out,
        "{prefix}GlobalElement {{ name: {:?}, namespace: {:?}, type_ref: {} }},",
        global.name, global.namespace, global.type_ref
    );
}

fn render_simple_types(simple_types: &[ResolvedSimple], out: &mut String) {
    out.push_str("    simple_types: &[\n");
    for simple in simple_types {
        out.push_str("        SimpleType {\n");
        let _ = writeln!(out, "            name: {:?},", simple.name);
        let _ = writeln!(out, "            namespace: {:?},", simple.namespace);
        let _ = writeln!(out, "            base: {},", simple.base_ref);
        let _ = writeln!(out, "            white_space: {},", simple.white_space);
        let _ = writeln!(
            out,
            "            min_length: {},",
            option_u32(simple.min_length)
        );
        let _ = writeln!(
            out,
            "            max_length: {},",
            option_u32(simple.max_length)
        );
        let _ = writeln!(
            out,
            "            pattern: {},",
            simple
                .pattern
                .map_or_else(|| "None".to_owned(), |id| format!("Some({id})"))
        );
        let _ = writeln!(
            out,
            "            min_inclusive: {},",
            optional_facet(simple.min_inclusive.as_deref())
        );
        let _ = writeln!(
            out,
            "            max_inclusive: {},",
            optional_facet(simple.max_inclusive.as_deref())
        );
        if simple.enumerations.is_empty() {
            out.push_str("            enumerations: &[],\n");
        } else {
            out.push_str("            enumerations: &[\n");
            for value in &simple.enumerations {
                let _ = writeln!(out, "                {value:?},");
            }
            out.push_str("            ],\n");
        }
        out.push_str("        },\n");
    }
    out.push_str("    ],\n");
}

fn option_u32(value: Option<u32>) -> String {
    value.map_or_else(|| "None".to_owned(), |number| format!("Some({number})"))
}

fn optional_facet(value: Option<&str>) -> String {
    value.map_or_else(|| "None".to_owned(), |facet| format!("Some({facet})"))
}

/// Parses a small UTF-8 XML document into a `Node` tree.
fn parse_xml(bytes: &[u8], file: &str) -> Result<Node, String> {
    let input = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let mut reader = Reader::from_reader(input);
    reader.config_mut().trim_text(false);
    let mut stack: Vec<Node> = Vec::new();
    let mut root: Option<Node> = None;
    loop {
        let decoder = reader.decoder();
        let event = reader
            .read_event()
            .map_err(|error| format!("{file}: XML error: {error}"))?;
        match event {
            Event::Start(start) => {
                stack.push(node_from_start(&start, decoder, file)?);
            }
            Event::Empty(empty) => {
                let node = node_from_start(&empty, decoder, file)?;
                attach_node(node, &mut stack, &mut root, file)?;
            }
            Event::End(_) => {
                let node = stack
                    .pop()
                    .ok_or_else(|| format!("{file}: unexpected closing tag"))?;
                attach_node(node, &mut stack, &mut root, file)?;
            }
            Event::Eof => break,
            Event::Comment(_)
            | Event::Decl(_)
            | Event::PI(_)
            | Event::DocType(_)
            | Event::Text(_)
            | Event::CData(_)
            | Event::GeneralRef(_) => {}
        }
    }
    if !stack.is_empty() {
        return Err(format!("{file}: unclosed element in schema"));
    }
    root.ok_or_else(|| format!("{file}: schema document has no root element"))
}

fn node_from_start(
    start: &quick_xml::events::BytesStart<'_>,
    decoder: Decoder,
    file: &str,
) -> Result<Node, String> {
    let name = std::str::from_utf8(start.local_name().as_ref())
        .map_err(|error| format!("{file}: non-UTF-8 schema element name: {error}"))?
        .to_owned();
    let mut attrs = Vec::new();
    for attribute in start.attributes() {
        let attribute =
            attribute.map_err(|error| format!("{file}: invalid schema attribute: {error}"))?;
        let key = std::str::from_utf8(attribute.key.as_ref())
            .map_err(|error| format!("{file}: non-UTF-8 attribute name: {error}"))?
            .to_owned();
        let value = attribute
            .decoded_and_normalized_value(XmlVersion::Implicit1_0, decoder)
            .map_err(|error| format!("{file}: invalid attribute value for {key}: {error}"))?
            .into_owned();
        attrs.push((key, value));
    }
    Ok(Node {
        name,
        attrs,
        children: Vec::new(),
    })
}

fn attach_node(
    node: Node,
    stack: &mut [Node],
    root: &mut Option<Node>,
    file: &str,
) -> Result<(), String> {
    if let Some(parent) = stack.last_mut() {
        parent.children.push(node);
        Ok(())
    } else if root.is_some() {
        Err(format!("{file}: multiple root elements"))
    } else {
        *root = Some(node);
        Ok(())
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        let high = byte >> 4;
        let low = byte & 0x0f;
        out.push(hex_digit(high));
        out.push(hex_digit(low));
    }
    out
}

fn hex_digit(nibble: u8) -> char {
    match nibble {
        0..=9 => char::from(b'0'.wrapping_add(nibble)),
        _ => char::from(b'a'.wrapping_add(nibble.wrapping_sub(10))),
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
        Builtin, ManifestEntry, NamespaceContext, Node, ParseContext, RawComplexContent,
        RawComplexType, RawGlobalElement, RawOccurrence, RawQName, RawSchema, RawSimpleType,
        XSD_NS, build_globals, build_registry, codegen_schema, parse_date, parse_decimal,
        render_occurrence, sha256_hex, validate_root_attrs,
    };

    #[test]
    fn decimal_parsing_is_exact_and_rejects_malformed_values() {
        assert_eq!(parse_decimal("100.00").unwrap(), (10_000, 2));
        assert_eq!(parse_decimal("-0.50").unwrap(), (-50, 2));
        assert_eq!(parse_decimal("+12").unwrap(), (12, 0));
        assert_eq!(parse_decimal(".5").unwrap(), (5, 1));
        assert_eq!(parse_decimal("5.").unwrap(), (5, 0));
        assert!(parse_decimal("").is_err());
        assert!(parse_decimal("-").is_err());
        assert!(parse_decimal(".").is_err());
        assert!(parse_decimal("1.2.3").is_err());
        assert!(parse_decimal("12,50").is_err());
        assert!(parse_decimal("1e2").is_err());
        assert!(parse_decimal(&format!("1.{}", "0".repeat(39))).is_err());
        assert!(parse_decimal(&"9".repeat(39)).is_err());
    }

    #[test]
    fn date_parsing_validates_calendar_dates() {
        assert_eq!(parse_date("1970-01-01").unwrap(), (1970, 1, 1));
        assert_eq!(parse_date("2000-02-29").unwrap(), (2000, 2, 29));
        assert!(parse_date("2100-02-29").is_err());
        assert!(parse_date("2024-04-31").is_err());
        assert!(parse_date("2024-00-10").is_err());
        assert!(parse_date("2024-13-10").is_err());
        assert!(parse_date("2024-01-00").is_err());
        assert!(parse_date("24-01-01").is_err());
        assert!(parse_date("2024-1-01").is_err());
        assert!(parse_date("2024-01-01-01").is_err());
        assert!(parse_date("2024-01").is_err());
        assert!(parse_date("abcd-01-01").is_err());
        assert!(parse_date("2024-xx-01").is_err());
        assert!(parse_date("2024-01-xx").is_err());
    }

    #[test]
    fn occurrence_rendering_prefers_named_constants() {
        assert_eq!(
            render_occurrence(RawOccurrence {
                min: 1,
                max: Some(1)
            }),
            "Occurrence::ONE"
        );
        assert_eq!(
            render_occurrence(RawOccurrence {
                min: 0,
                max: Some(1)
            }),
            "Occurrence::OPTIONAL"
        );
        assert_eq!(
            render_occurrence(RawOccurrence { min: 1, max: None }),
            "Occurrence::ONE_OR_MORE"
        );
        assert_eq!(
            render_occurrence(RawOccurrence { min: 0, max: None }),
            "Occurrence::ZERO_OR_MORE"
        );
        assert_eq!(
            render_occurrence(RawOccurrence {
                min: 2,
                max: Some(3)
            }),
            "Occurrence { min: 2, max: MaxOccurs::Bounded(3) }"
        );
        assert_eq!(
            render_occurrence(RawOccurrence { min: 2, max: None }),
            "Occurrence { min: 2, max: MaxOccurs::Unbounded }"
        );
    }

    #[test]
    fn builtin_default_white_space_matches_xsd_defaults() {
        assert_eq!(
            Builtin::String.default_white_space(),
            "WhiteSpace::Preserve"
        );
        assert_eq!(
            Builtin::NormalizedString.default_white_space(),
            "WhiteSpace::Replace"
        );
        assert_eq!(Builtin::Token.default_white_space(), "WhiteSpace::Collapse");
        assert_eq!(
            Builtin::Decimal.default_white_space(),
            "WhiteSpace::Collapse"
        );
        assert_eq!(
            Builtin::Integer.default_white_space(),
            "WhiteSpace::Collapse"
        );
        assert_eq!(Builtin::Date.default_white_space(), "WhiteSpace::Collapse");
        assert_eq!(
            Builtin::DateTime.default_white_space(),
            "WhiteSpace::Collapse"
        );
        assert_eq!(
            Builtin::Base64Binary.default_white_space(),
            "WhiteSpace::Collapse"
        );
        assert_eq!(
            Builtin::AnyUri.default_white_space(),
            "WhiteSpace::Collapse"
        );
        assert_eq!(Builtin::Id.default_white_space(), "WhiteSpace::Collapse");
    }

    #[test]
    fn generation_is_deterministic_and_committed_file_is_current() {
        let first = super::generate().unwrap();
        let second = super::generate().unwrap();
        assert_eq!(first, second);
        let committed = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../crates/fattura-core/src/schema/generated.rs"),
        )
        .unwrap();
        assert_eq!(committed, first);
        assert_eq!(sha256_hex(b"").len(), 64);
    }

    #[test]
    fn check_mode_reports_success_on_current_output() {
        assert!(codegen_schema(true).unwrap().starts_with("ok:"));
    }

    fn manifest_entry(file: &str) -> ManifestEntry {
        ManifestEntry {
            file: file.to_owned(),
            format: "TEST".to_owned(),
            version: "1".to_owned(),
            sha256: "00".to_owned(),
        }
    }

    fn qname(namespace: &str, local: &str) -> RawQName {
        RawQName {
            namespace: namespace.to_owned(),
            local: local.to_owned(),
        }
    }

    fn raw_complex(name: &str, namespace: &str) -> RawComplexType {
        RawComplexType {
            name: name.to_owned(),
            namespace: namespace.to_owned(),
            mixed: false,
            content: RawComplexContent::SimpleContent {
                base: qname(XSD_NS, "string"),
            },
            attributes: Vec::new(),
        }
    }

    fn raw_simple(name: &str, namespace: &str) -> RawSimpleType {
        RawSimpleType {
            name: name.to_owned(),
            namespace: namespace.to_owned(),
            base: qname(XSD_NS, "string"),
            white_space: None,
            length: None,
            min_length: None,
            max_length: None,
            pattern: None,
            min_inclusive: None,
            max_inclusive: None,
            enumerations: Vec::new(),
        }
    }

    fn raw_schema(
        file: &str,
        namespace: &str,
        complex: Vec<RawComplexType>,
        simple: Vec<RawSimpleType>,
        globals: Vec<RawGlobalElement>,
    ) -> RawSchema {
        RawSchema {
            entry: manifest_entry(file),
            target_namespace: namespace.to_owned(),
            element_form_qualified: false,
            attribute_form_qualified: false,
            global_elements: globals,
            complex_types: complex,
            simple_types: simple,
        }
    }

    fn global(name: &str, local_type: &str) -> RawGlobalElement {
        RawGlobalElement {
            name: name.to_owned(),
            type_name: qname(XSD_NS, local_type),
        }
    }

    #[test]
    fn node_attribute_helpers_reject_missing_empty_and_unknown_attributes() {
        let node = Node {
            name: "schema".to_owned(),
            attrs: vec![("name".to_owned(), String::new())],
            children: Vec::new(),
        };
        assert!(node.required_attr("name", "ctx").is_err());
        assert!(node.required_attr("missing", "ctx").is_err());
        assert!(node.check_attrs(&["other"], "ctx").is_err());
        assert_eq!(node.attr("name"), Some(""));

        let good = Node {
            name: "schema".to_owned(),
            attrs: vec![("name".to_owned(), "value".to_owned())],
            children: Vec::new(),
        };
        assert_eq!(good.required_attr("name", "ctx").unwrap(), "value");
        assert!(good.check_attrs(&["name"], "ctx").is_ok());
        assert_eq!(good.attr("missing"), None);
    }

    #[test]
    fn namespace_resolution_handles_prefixes_default_and_malformed_qnames() {
        let context = NamespaceContext {
            default: Some("urn:default".to_owned()),
            prefixes: vec![("p".to_owned(), "urn:prefixed".to_owned())],
        };
        assert_eq!(
            context.resolve("p:Type", "ctx").unwrap(),
            qname("urn:prefixed", "Type")
        );
        assert_eq!(
            context.resolve("Type", "ctx").unwrap(),
            qname("urn:default", "Type")
        );
        assert!(context.resolve("missing:Type", "ctx").is_err());
        assert!(context.resolve("p:", "ctx").is_err());
        assert!(context.resolve("p:a:b", "ctx").is_err());
        assert!(context.resolve(":Type", "ctx").is_err());
        assert!(context.resolve("", "ctx").is_err());

        let empty_prefix = Node {
            name: "schema".to_owned(),
            attrs: vec![("xmlns:".to_owned(), "urn:x".to_owned())],
            children: Vec::new(),
        };
        assert!(NamespaceContext::from_root(&empty_prefix).is_err());
    }

    #[test]
    fn schema_root_validation_rejects_unknown_attributes() {
        let bad = Node {
            name: "schema".to_owned(),
            attrs: vec![("bogus".to_owned(), "1".to_owned())],
            children: Vec::new(),
        };
        assert!(validate_root_attrs(&bad, "test.xsd").is_err());
        let good = Node {
            name: "schema".to_owned(),
            attrs: vec![
                ("xmlns".to_owned(), "urn:x".to_owned()),
                ("targetNamespace".to_owned(), "urn:x".to_owned()),
                ("version".to_owned(), "1".to_owned()),
            ],
            children: Vec::new(),
        };
        assert!(validate_root_attrs(&good, "test.xsd").is_ok());
    }

    #[test]
    fn parse_context_respects_qualified_form_flags() {
        let namespaces = NamespaceContext {
            default: None,
            prefixes: Vec::new(),
        };
        let qualified = ParseContext {
            namespaces: &namespaces,
            file: "test.xsd",
            target_namespace: "urn:x",
            element_form_qualified: true,
            attribute_form_qualified: true,
        };
        assert_eq!(qualified.local_namespace(), Some("urn:x".to_owned()));
        assert_eq!(qualified.attribute_namespace(), Some("urn:x".to_owned()));
        let unqualified = ParseContext {
            element_form_qualified: false,
            attribute_form_qualified: false,
            ..qualified
        };
        assert_eq!(unqualified.local_namespace(), None);
        assert_eq!(unqualified.attribute_namespace(), None);
    }

    #[test]
    fn registry_deduplicates_identical_types_and_rejects_conflicts() {
        let first = raw_schema(
            "a.xsd",
            "urn:a",
            vec![raw_complex("T", "urn:a")],
            Vec::new(),
            Vec::new(),
        );
        let duplicate = raw_schema(
            "b.xsd",
            "urn:a",
            vec![raw_complex("T", "urn:a")],
            Vec::new(),
            Vec::new(),
        );
        let registry = build_registry(&[first.clone(), duplicate]).unwrap();
        assert_eq!(registry.complex.len(), 1);

        let conflicting = raw_schema(
            "c.xsd",
            "urn:a",
            vec![{
                let mut changed = raw_complex("T", "urn:a");
                changed.mixed = true;
                changed
            }],
            Vec::new(),
            Vec::new(),
        );
        assert!(build_registry(&[first.clone(), conflicting]).is_err());

        let cross_namespace = raw_schema(
            "d.xsd",
            "urn:a",
            vec![raw_complex("Same", "urn:a")],
            vec![raw_simple("Same", "urn:b")],
            Vec::new(),
        );
        assert!(build_registry(&[cross_namespace]).is_ok());

        // The same name in different namespaces is also allowed when the
        // simple type is registered before a later complex type.
        let simple_ns_b = raw_schema(
            "d1.xsd",
            "urn:b",
            Vec::new(),
            vec![raw_simple("Shared", "urn:b")],
            Vec::new(),
        );
        let complex_ns_a = raw_schema(
            "d2.xsd",
            "urn:a",
            vec![raw_complex("Shared", "urn:a")],
            Vec::new(),
            Vec::new(),
        );
        assert!(build_registry(&[simple_ns_b, complex_ns_a]).is_ok());

        let same_name_same_namespace = raw_schema(
            "e.xsd",
            "urn:a",
            vec![raw_complex("Clash", "urn:a")],
            vec![raw_simple("Clash", "urn:a")],
            Vec::new(),
        );
        assert!(build_registry(&[same_name_same_namespace]).is_err());

        let simple_a = raw_schema(
            "f.xsd",
            "urn:a",
            Vec::new(),
            vec![raw_simple("S", "urn:a")],
            Vec::new(),
        );
        let simple_dup = raw_schema(
            "g.xsd",
            "urn:a",
            Vec::new(),
            vec![raw_simple("S", "urn:a")],
            Vec::new(),
        );
        assert_eq!(
            build_registry(&[simple_a.clone(), simple_dup])
                .unwrap()
                .simple
                .len(),
            1
        );
        let simple_conflict = raw_schema(
            "h.xsd",
            "urn:a",
            Vec::new(),
            vec![{
                let mut changed = raw_simple("S", "urn:a");
                changed.min_length = Some(1);
                changed
            }],
            Vec::new(),
        );
        assert!(build_registry(&[simple_a, simple_conflict]).is_err());
    }

    #[test]
    fn global_elements_are_deduplicated_by_namespace_and_name_only() {
        let schema_a = raw_schema(
            "a.xsd",
            "urn:a",
            Vec::new(),
            Vec::new(),
            vec![global("Root", "string")],
        );
        let schema_b = raw_schema(
            "b.xsd",
            "urn:b",
            Vec::new(),
            Vec::new(),
            vec![global("Root", "string")],
        );
        let registry = build_registry(&[schema_a.clone(), schema_b.clone()]).unwrap();
        assert_eq!(
            build_globals(&[schema_a.clone(), schema_b.clone()], &registry)
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            build_globals(&[schema_a.clone(), schema_a.clone()], &registry)
                .unwrap()
                .len(),
            1
        );
        let conflict = raw_schema(
            "c.xsd",
            "urn:a",
            Vec::new(),
            Vec::new(),
            vec![global("Root", "integer")],
        );
        assert!(build_globals(&[schema_a, conflict], &registry).is_err());
    }

    #[test]
    fn decimal_and_date_boundaries_are_checked() {
        assert!(parse_decimal(&format!("0.{}", "0".repeat(38))).is_ok());
        assert!(parse_decimal(&format!("0.{}", "0".repeat(39))).is_err());
        for (month, last_day) in [
            (1, 31),
            (2, 29),
            (3, 31),
            (4, 30),
            (5, 31),
            (6, 30),
            (7, 31),
            (8, 31),
            (9, 30),
            (10, 31),
            (11, 30),
            (12, 31),
        ] {
            let value = format!("2024-{month:02}-{last_day:02}");
            assert!(parse_date(&value).is_ok(), "{value}");
            if matches!(month, 4 | 6 | 9 | 11) {
                let invalid = format!("2024-{month:02}-31");
                assert!(parse_date(&invalid).is_err(), "{invalid}");
            }
        }
    }
}
