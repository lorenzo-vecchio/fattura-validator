//! Shared model primitives: borrowed text, index-preserving lists and the
//! record of elements the model does not recognise.
//!
//! Strings borrow from the input unless an XML entity reference forces a
//! decoded copy; a healthy invoice therefore builds no `String` for its text.
//! Repeated elements use [`List`], a `SmallVec` with one inline slot: a body
//! with a single line pays no heap allocation, while large lots spill to the
//! heap without changing the order of the elements.

use std::borrow::Cow;

use smallvec::SmallVec;

use crate::xml::Name;

/// A text leaf borrowed from the input, or owned when decoded.
///
/// A `Cow::Owned` value appears when the input contained an entity such as
/// `&amp;` or a character reference, when a `normalizedString`/`TitoloType`
/// leaf actually contains XML whitespace that changes, or when the input was
/// transcoded from UTF-16 or windows-1252. A plain UTF-8 leaf stays borrowed.
pub type Text<'a> = Cow<'a, str>;

/// An ordered, index-preserving collection of repeated elements.
///
/// The 1-based occurrence index used by [`ElementPath`](crate::diag::ElementPath)
/// is the element's position in this list plus one. The inline capacity is one:
/// the common single child stays on the stack, and a lotto body with many lines
/// spills to the heap exactly once.
pub type List<T> = SmallVec<[T; 1]>;

/// An element that is not part of the invoice tree for its position.
///
/// Unknown elements are kept, in document order, so the XSD layer can report
/// them with their byte offset instead of silently discarding evidence
/// (`PLAN §2.2`). The name is copied because the model may outlive a decoded
/// UTF-16/windows-1252 buffer; a valid invoice creates no unknown elements, so
/// this allocation never touches the hot path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownElement {
    name: Vec<u8>,
    offset: u64,
    depth: usize,
}

impl UnknownElement {
    /// Records an unrecognised element.
    pub fn new(name: Name<'_>, offset: u64, depth: usize) -> Self {
        Self {
            name: name.raw().to_vec(),
            offset,
            depth,
        }
    }

    /// Returns the qualified name as written in the input.
    #[must_use]
    pub fn name(&self) -> Name<'_> {
        Name::new(&self.name)
    }

    /// Returns the byte offset of the opening `<`.
    #[must_use]
    pub const fn offset(&self) -> u64 {
        self.offset
    }

    /// Returns the 1-based element depth at which the element appeared.
    #[must_use]
    pub const fn depth(&self) -> usize {
        self.depth
    }
}
