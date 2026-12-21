//! L3 — offline `SdI` content rules (`004xx`).
//!
//! One module per rule group (`amounts`, `natura`, `riepilogo`, `document`,
//! `withholding`, `transmission`, `duplicates`, `recommended`). Every rule cites
//! its official code and source section in rustdoc.
//!
//! Findings marked `[?]` in the research are warnings, never errors.
//!
//! # Stability
//!
//! Internal crate API. Rule ids (`ade.00423`, `rec.e3`) are stable once released.

#![deny(clippy::float_arithmetic)]
#![deny(clippy::float_cmp)]

pub mod scope;

// Rule groups are filled in by E5.1–E5.9; `scope` (E2.4) is shared
// infrastructure for file-wide versus per-body evaluation.
