//! Typed failures of the model parser.
//!
//! The parser stops on a structural failure it cannot interpret (malformed XML,
//! an element inside a text leaf, an undefined entity, invalid UTF-8). It does
//! **not** stop for lexical problems in a value: a malformed amount becomes
//! `None` and is reported by the schema layer, so one bad number never hides the
//! rest of the document.

use core::fmt;

use crate::xml::{EncodingError, ReadError, RootKind};

/// A failure while building the typed model.
#[derive(Debug)]
pub enum ModelError {
    /// The XML reader rejected the input (well-formedness, limits, DTD).
    Xml(ReadError),
    /// The input ended before the current element was closed.
    UnexpectedEof,
    /// No root element was found.
    MissingRoot,
    /// The root element is neither `FatturaElettronica` nor
    /// `FatturaElettronicaSemplificata`.
    UnsupportedRoot,
    /// The root belongs to the other invoice schema.
    ///
    /// The two formats are distinct schemas (`P1 §2.1`, `P1 §6.1`): the
    /// ordinary parser expects `FatturaElettronica` (FPA12/FPR12) and the
    /// simplified parser expects `FatturaElettronicaSemplificata` (FSM10).
    /// Mixing them is a cross-format error, not a generic malformed-XML
    /// failure.
    FormatMismatch {
        /// The root the parser expected.
        expected: RootKind,
        /// The root found in the input.
        found: RootKind,
    },
    /// An element appeared inside a text leaf.
    UnexpectedElement,
    /// An entity reference names no predefined entity and no character.
    UndefinedEntity,
    /// A text node or attribute value is not valid UTF-8.
    InvalidUtf8,
    /// Encoding detection or conversion failed (unknown declared encoding,
    /// declaration/BOM contradiction, invalid UTF-16 or windows-1252 byte).
    Encoding(EncodingError),
}

impl fmt::Display for ModelError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Xml(error) => write!(formatter, "malformed XML: {error}"),
            Self::UnexpectedEof => {
                formatter.write_str("unexpected end of input in the invoice tree")
            }
            Self::MissingRoot => formatter.write_str("no invoice root element"),
            Self::UnsupportedRoot => formatter.write_str(
                "unsupported root element (expected FatturaElettronica or FatturaElettronicaSemplificata)",
            ),
            Self::FormatMismatch { expected, found } => write!(
                formatter,
                "cross-format input: expected {} but found {}",
                root_label(*expected),
                root_label(*found)
            ),
            Self::UnexpectedElement => formatter.write_str("element inside a text-only field"),
            Self::UndefinedEntity => formatter.write_str("undefined XML entity reference"),
            Self::InvalidUtf8 => formatter.write_str("text is not valid UTF-8"),
            Self::Encoding(error) => write!(formatter, "encoding error: {error}"),
        }
    }
}

impl std::error::Error for ModelError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Xml(error) => Some(error),
            Self::Encoding(error) => Some(error),
            _ => None,
        }
    }
}

/// Human label for a root element kind, used in cross-format errors.
fn root_label(kind: RootKind) -> &'static str {
    match kind {
        RootKind::Invoice => "FatturaElettronica (FPA12/FPR12)",
        RootKind::Simplified => "FatturaElettronicaSemplificata (FSM10)",
    }
}
