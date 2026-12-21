//! Lotto scope for rule evaluation: file-wide once, body-scoped per body.
//!
//! A `FatturaElettronicaBody` is `1..unbounded` (`P1 §6`); processing only the
//! first body is the most frequent implementation defect (`P3 §4.7`). This
//! module supplies the per-body evaluation context rules iterate over and the
//! documented file/body scope classification:
//!
//! * [`RuleScope::File`] — evaluated once for the whole document: file name
//!   (`00001`), size (`00003`), encoding and well-formedness (`00106`, `00200`),
//!   root/header transmission coherence (`00426`–`00428`, `00313`, `00330`),
//!   signature (`E8`), and intra-batch duplication (`00409`, which compares all
//!   bodies against each other).
//! * [`RuleScope::Body`] — evaluated once for every body, with the shared
//!   header as read-only context: `00400`/`00401`, `00403`, `00411`,
//!   `00413`–`00415`, `00417`–`00425`, `00429`/`00430`, `00437`/`00438`,
//!   `00443`–`00445`, `00460`, and `00471`–`00476` (`P3 §3`).
//!
//! Body-scoped findings use [`BodyContext::path`] (or its helpers) so every
//! path starts at `Body[n]` (`P1 §6`, `PLAN §4`). The full table lives in
//! `docs/lotto-scoping.md`.

use crate::diag::ElementPath;
use crate::model::{Body, Document, SemplificataBody, SemplificataDocument};

/// Whether a rule is evaluated once for the file or once per invoice body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RuleScope {
    /// The rule applies once to the whole file or shared header.
    File,
    /// The rule applies independently to each `FatturaElettronicaBody`.
    Body,
}

/// A `FatturaElettronicaBody` paired with its 1-based lotto position.
///
/// Contexts are produced by [`LottoDocument::body_contexts`], which guarantees
/// that `index` starts at `1` and follows document order.
#[derive(Debug)]
pub struct BodyContext<'a, B> {
    index: usize,
    body: &'a B,
}

impl<'a, B> BodyContext<'a, B> {
    const fn new(index: usize, body: &'a B) -> Self {
        Self { index, body }
    }

    /// Returns the 1-based body index.
    #[must_use]
    pub const fn index(&self) -> usize {
        self.index
    }

    /// Returns the typed body model.
    #[must_use]
    pub const fn body(&self) -> &'a B {
        self.body
    }

    /// Returns the root path of this body: `Body[index]`.
    #[must_use]
    pub fn path(&self) -> ElementPath {
        ElementPath::for_body(self.index)
    }

    /// Returns the path of an unindexed direct child of this body, for example
    /// `Body[2]/DatiGenerali`.
    #[must_use]
    pub fn child_path(&self, name: &'static str) -> ElementPath {
        self.path().with_name(name)
    }

    /// Returns the path of a repeated element inside this body, for example
    /// `Body[2]/DatiBeniServizi/DettaglioLinee[3]`.
    #[must_use]
    pub fn indexed_path(&self, name: &'static str, index: usize) -> ElementPath {
        self.path().with_index(name, index)
    }
}

/// Iterator over each body of a lotto with its 1-based [`BodyContext`].
#[derive(Debug)]
pub struct BodyContexts<'a, B> {
    bodies: core::slice::Iter<'a, B>,
    next_index: usize,
}

impl<'a, B> BodyContexts<'a, B> {
    fn new(bodies: &'a [B]) -> Self {
        Self {
            bodies: bodies.iter(),
            next_index: 1,
        }
    }
}

impl<'a, B> Iterator for BodyContexts<'a, B> {
    type Item = BodyContext<'a, B>;

    fn next(&mut self) -> Option<Self::Item> {
        let body = self.bodies.next()?;
        let index = self.next_index;
        self.next_index = self.next_index.saturating_add(1);
        Some(BodyContext::new(index, body))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.bodies.size_hint()
    }
}

impl<B> ExactSizeIterator for BodyContexts<'_, B> {}

/// A document that carries one or more invoice bodies in a lotto.
///
/// Implemented for both the ordinary FPA12/FPR12 [`Document`] and the
/// simplified FSM10 [`SemplificataDocument`], so body-scoped rule code can be
/// written once over the shared header/body contract.
pub trait LottoDocument {
    /// The typed body model of this invoice format.
    type Body;

    /// Returns the number of `FatturaElettronicaBody` elements.
    fn body_count(&self) -> usize;

    /// Iterates over every body with its 1-based context, in document order.
    fn body_contexts(&self) -> BodyContexts<'_, Self::Body>;
}

impl<'a> LottoDocument for Document<'a> {
    type Body = Body<'a>;

    fn body_count(&self) -> usize {
        self.bodies.len()
    }

    fn body_contexts(&self) -> BodyContexts<'_, Self::Body> {
        BodyContexts::new(self.bodies.as_slice())
    }
}

impl<'a> LottoDocument for SemplificataDocument<'a> {
    type Body = SemplificataBody<'a>;

    fn body_count(&self) -> usize {
        self.bodies.len()
    }

    fn body_contexts(&self) -> BodyContexts<'_, Self::Body> {
        BodyContexts::new(self.bodies.as_slice())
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

    use super::RuleScope;

    #[test]
    fn rule_scope_variants_are_distinct() {
        assert_ne!(RuleScope::File, RuleScope::Body);
        assert_eq!(RuleScope::File, RuleScope::File);
        assert_eq!(RuleScope::Body, RuleScope::Body);
    }
}
