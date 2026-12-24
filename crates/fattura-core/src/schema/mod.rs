//! L2 — static XSD conformance.
//!
//! The official XSDs are vendored under `data/xsd/` with a checksummed
//! provenance manifest (`data/xsd/MANIFEST.tsv`, `data/xsd/SOURCES.md`) and are
//! compiled ahead of time into static tables: element order, cardinality,
//! sequence/choice, enumerations and simple-type facets. There is no runtime XSD
//! engine and no libxml2 (`ADR-0002`).
//!
//! The manifest below is embedded at build time by `build.rs`. A report can
//! carry it through [`XsdManifest`] so the exact schema files used for a
//! validation are reproducible years later (`PLAN §3`, E3.1).
//!
//! # Stability
//!
//! Internal crate API. Generated data is versioned with the vendored XSDs.

use serde::Serialize;

/// One vendored XSD file listed in the provenance manifest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct XsdEntry {
    /// File name inside `crates/fattura-core/data/xsd/`.
    pub file: &'static str,
    /// Schema family (`FPA12`, `FPR12`, `FSM10`, `XMLDSig`).
    pub format: &'static str,
    /// Schema version recorded in the manifest.
    pub version: &'static str,
    /// Official source URL at retrieval time.
    pub url: &'static str,
    /// Retrieval date in UTC, `YYYY-MM-DD`.
    pub retrieved: &'static str,
    /// Byte size of the vendored file.
    pub bytes: u64,
    /// SHA-256 of the vendored bytes, lowercase hexadecimal.
    pub sha256: &'static str,
}

/// Provenance manifest of the XSDs compiled into this build.
///
/// The [`manifest_sha256`](Self::manifest_sha256) is the SHA-256 of the
/// committed `data/xsd/MANIFEST.tsv` file, embedded at build time by
/// `build.rs`. It identifies the exact set of schemas, URLs and checksums; the
/// `entries` carry the per-file metadata.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct XsdManifest {
    /// SHA-256 of the committed `data/xsd/MANIFEST.tsv`.
    pub manifest_sha256: &'static str,
    /// One entry per vendored schema, in manifest order.
    pub entries: &'static [XsdEntry],
}

impl XsdManifest {
    /// Returns the entry for a schema family such as `"FPR12"` or `"FSM10"`.
    ///
    /// Returns `None` when the family is not part of this build.
    #[must_use]
    pub fn entry(&self, format: &str) -> Option<&'static XsdEntry> {
        self.entries.iter().find(|entry| entry.format == format)
    }
}

include!(concat!(env!("OUT_DIR"), "/xsd_manifest.rs"));

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )]

    use super::{XSD_MANIFEST, XSD_MANIFEST_SHA256};

    #[test]
    fn embedded_manifest_matches_constant_and_lists_every_schema() {
        assert_eq!(XSD_MANIFEST.manifest_sha256, XSD_MANIFEST_SHA256);
        assert_eq!(XSD_MANIFEST.manifest_sha256.len(), 64);
        assert!(
            XSD_MANIFEST
                .manifest_sha256
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
        );
        assert_eq!(XSD_MANIFEST.entries.len(), 4);

        for (format, version, file, bytes) in [
            ("FPA12", "1.2.3", "Schema_VFPA12_V1.2.3.xsd", 68_619),
            ("FPR12", "1.2.3", "Schema_VFPR12_v1.2.3.xsd", 68_619),
            ("FSM10", "1.0.2", "Schema_VFSM10v_1.0.2.xsd", 23_759),
            (
                "XMLDSig",
                "REC-2002-02-12",
                "xmldsig-core-schema.xsd",
                10_293,
            ),
        ] {
            let entry = XSD_MANIFEST.entry(format).expect("schema entry");
            assert_eq!(entry.version, version);
            assert_eq!(entry.file, file);
            assert_eq!(entry.bytes, bytes);
            assert_eq!(entry.sha256.len(), 64);
            assert!(entry.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()));
            assert!(entry.url.starts_with("https://"));
            assert_eq!(entry.retrieved.len(), 10);
        }

        assert!(XSD_MANIFEST.entry("UNKNOWN").is_none());
    }

    #[test]
    fn embedded_manifest_json_exposes_hash_and_provenance() {
        let json = serde_json::to_value(XSD_MANIFEST).unwrap();
        assert_eq!(
            json.get("manifest_sha256")
                .and_then(serde_json::Value::as_str),
            Some(XSD_MANIFEST_SHA256)
        );
        let entries = json
            .get("entries")
            .and_then(serde_json::Value::as_array)
            .expect("entries array");
        assert_eq!(entries.len(), 4);
        let first = entries.first().expect("first entry");
        assert_eq!(
            first.get("file").and_then(serde_json::Value::as_str),
            Some("Schema_VFPA12_V1.2.3.xsd")
        );
        assert_eq!(
            first.get("format").and_then(serde_json::Value::as_str),
            Some("FPA12")
        );
        assert_eq!(
            first.get("version").and_then(serde_json::Value::as_str),
            Some("1.2.3")
        );
        assert_eq!(
            first.get("bytes").and_then(serde_json::Value::as_u64),
            Some(68_619)
        );
    }
}
