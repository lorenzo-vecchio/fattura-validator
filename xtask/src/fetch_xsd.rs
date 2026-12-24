//! `fetch-xsd` and `check-xsd`: verify and update the vendored XSD manifest.
//!
//! The vendored schemas under `crates/fattura-core/data/xsd/` are the trusted
//! offline inputs to schema codegen (`ADR 0002`). `check-xsd` verifies the
//! committed files against `MANIFEST.tsv` without touching the network, and is
//! run in CI. `fetch-xsd` downloads the official URLs and compares them with the
//! manifest; only `fetch-xsd --write` may change files, and an unchanged
//! re-fetch leaves the working tree byte-identical (E3.1).

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

/// Directory containing the vendored XSDs and their manifest.
fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/fattura-core/data/xsd")
}

/// Official source catalogue. Filenames and URLs are pinned deliberately; a
/// schema upgrade edits this list, updates the manifest with `--write`, and
/// lands in the same commit as regenerated tables (`ADR 0002`).
struct SourceSpec {
    file: &'static str,
    format: &'static str,
    version: &'static str,
    url: &'static str,
}

/// The four schemas required by the validator (`PLAN §6 E3.1`).
const SOURCES: &[SourceSpec] = &[
    SourceSpec {
        file: "Schema_VFPA12_V1.2.3.xsd",
        format: "FPA12",
        version: "1.2.3",
        url: "https://www.fatturapa.gov.it/export/documenti/fatturapa/v1.4/Schema_VFPA12_V1.2.3.xsd",
    },
    SourceSpec {
        file: "Schema_VFPR12_v1.2.3.xsd",
        format: "FPR12",
        version: "1.2.3",
        url: "https://www.fatturapa.gov.it/export/documenti/fatturapa/v1.4/Schema_VFPR12_v1.2.3.xsd",
    },
    SourceSpec {
        file: "Schema_VFSM10v_1.0.2.xsd",
        format: "FSM10",
        version: "1.0.2",
        url: "https://www.fatturapa.gov.it/export/documenti/fatturapa/v1.4/Schema_VFSM10v_1.0.2.xsd",
    },
    SourceSpec {
        file: "xmldsig-core-schema.xsd",
        format: "XMLDSig",
        version: "REC-2002-02-12",
        url: "https://www.w3.org/TR/2002/REC-xmldsig-core-20020212/xmldsig-core-schema.xsd",
    },
];

const MANIFEST_FILE: &str = "MANIFEST.tsv";
const SOURCES_FILE: &str = "SOURCES.md";
const TABLE_START: &str = "<!-- manifest-table:start -->";
const TABLE_END: &str = "<!-- manifest-table:end -->";

/// One row of `MANIFEST.tsv`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    file: String,
    format: String,
    version: String,
    url: String,
    retrieved: String,
    bytes: u64,
    sha256: String,
}

/// The committed machine-readable manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Manifest {
    entries: Vec<Entry>,
}

impl Manifest {
    /// Parses the tab-separated manifest, rejecting malformed or duplicate rows.
    fn parse(text: &str) -> Result<Self, String> {
        let mut entries = Vec::new();
        for (index, line) in text.lines().enumerate() {
            let line_number = index.saturating_add(1);
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut fields = line.split('\t');
            let file = required_field(&mut fields, line_number, "file")?;
            let format = required_field(&mut fields, line_number, "format")?;
            let version = required_field(&mut fields, line_number, "version")?;
            let url = required_field(&mut fields, line_number, "url")?;
            let retrieved = required_field(&mut fields, line_number, "retrieved")?;
            let bytes_text = required_field(&mut fields, line_number, "bytes")?;
            let sha256 = required_field(&mut fields, line_number, "sha256")?;
            if fields.next().is_some() {
                return Err(format!("line {line_number}: unexpected extra column"));
            }
            if entries.iter().any(|entry: &Entry| entry.file == file) {
                return Err(format!("line {line_number}: duplicate file {file:?}"));
            }
            let bytes = bytes_text
                .parse::<u64>()
                .map_err(|_| format!("line {line_number}: invalid byte count {bytes_text:?}"))?;
            validate_sha256(&sha256, line_number)?;
            entries.push(Entry {
                file,
                format,
                version,
                url,
                retrieved,
                bytes,
                sha256,
            });
        }
        if entries.is_empty() {
            return Err("manifest contains no entries".to_owned());
        }
        Ok(Self { entries })
    }

    /// Renders the canonical tab-separated manifest bytes.
    fn render(&self) -> String {
        let mut out = String::new();
        out.push_str("# fattura-core vendored XSD manifest\n");
        out.push_str("# file<TAB>format<TAB>version<TAB>url<TAB>retrieved<TAB>bytes<TAB>sha256\n");
        for entry in &self.entries {
            let _ = writeln!(
                out,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                entry.file,
                entry.format,
                entry.version,
                entry.url,
                entry.retrieved,
                entry.bytes,
                entry.sha256
            );
        }
        out
    }

    /// Finds a row by file name.
    fn get(&self, file: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.file == file)
    }
}

/// Downloads the catalogue and verifies it against the committed manifest.
///
/// Without `write`, any mismatch is an error and nothing is modified. With
/// `write`, changed/new schemas, `MANIFEST.tsv` and the `SOURCES.md` table are
/// updated; unchanged files keep their original retrieval date, so a re-fetch
/// produces no diff.
pub fn fetch_xsd(write: bool) -> Result<String, String> {
    let dir = data_dir();
    let manifest_path = dir.join(MANIFEST_FILE);
    let manifest_text = read_file(&manifest_path)?;
    let manifest = Manifest::parse(&manifest_text)
        .map_err(|error| format!("{}: {error}", manifest_path.display()))?;
    if write {
        fetch_and_write(&dir, &manifest, &manifest_text)
    } else {
        fetch_and_verify(&dir, &manifest, &manifest_text)
    }
}

/// Download-only verification path (no file is modified).
fn fetch_and_verify(
    dir: &Path,
    manifest: &Manifest,
    manifest_text: &str,
) -> Result<String, String> {
    verify_catalog(manifest)?;
    verify_local_files(dir, manifest)?;
    let mut fetched = Vec::new();
    for spec in SOURCES {
        let bytes = download(spec)?;
        fetched.push((spec, bytes));
    }
    verify_downloads(manifest, &fetched)?;
    let digest = sha256_hex(manifest_text.as_bytes());
    Ok(format!(
        "ok: {} fetched XSD files match manifest {digest}",
        SOURCES.len()
    ))
}

/// Download, update changed files, the manifest and the SOURCES.md table.
fn fetch_and_write(dir: &Path, manifest: &Manifest, manifest_text: &str) -> Result<String, String> {
    let today = utc_date_from_unix_seconds(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_secs()),
    );
    let mut new_entries = Vec::new();
    let mut changes = Vec::new();

    for spec in SOURCES {
        let bytes = download(spec)?;
        let digest = sha256_hex(&bytes);
        let byte_len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        let fetched_path = dir.join(spec.file);
        let local_matches = fs::read(&fetched_path).is_ok_and(|local| local == bytes);
        if !local_matches {
            fs::write(&fetched_path, &bytes)
                .map_err(|error| format!("cannot write {}: {error}", fetched_path.display()))?;
            changes.push(format!("wrote {}", spec.file));
        }

        let entry = updated_entry(manifest, spec, &digest, byte_len, &today, &mut changes);
        new_entries.push(entry);
    }

    let updated = Manifest {
        entries: new_entries,
    };
    let rendered = updated.render();
    if rendered != manifest_text {
        let manifest_path = dir.join(MANIFEST_FILE);
        fs::write(&manifest_path, &rendered)
            .map_err(|error| format!("cannot write {}: {error}", manifest_path.display()))?;
        changes.push(format!("updated {MANIFEST_FILE}"));
    }

    let sources_path = dir.join(SOURCES_FILE);
    let sources_text = read_file(&sources_path)?;
    let synced = sync_sources_md(&sources_text, &updated)?;
    if synced != sources_text {
        fs::write(&sources_path, &synced)
            .map_err(|error| format!("cannot write {}: {error}", sources_path.display()))?;
        changes.push(format!("updated {SOURCES_FILE}"));
    }

    let digest = sha256_hex(rendered.as_bytes());
    if changes.is_empty() {
        Ok(format!(
            "ok: all {} XSD files unchanged; manifest {digest}",
            SOURCES.len()
        ))
    } else {
        Ok(format!(
            "ok: {} change(s): {}; manifest {digest}",
            changes.len(),
            changes.join(", ")
        ))
    }
}

/// Builds the manifest row for `spec`, preserving an unchanged entry.
fn updated_entry(
    manifest: &Manifest,
    spec: &SourceSpec,
    digest: &str,
    byte_len: u64,
    today: &str,
    changes: &mut Vec<String>,
) -> Entry {
    let existing = manifest.get(spec.file);
    let metadata_matches = existing.is_some_and(|entry| {
        entry.format == spec.format && entry.version == spec.version && entry.url == spec.url
    });
    let bytes_match =
        existing.is_some_and(|entry| entry.bytes == byte_len && entry.sha256 == digest);
    match existing {
        Some(entry) if metadata_matches && bytes_match => entry.clone(),
        Some(entry) => {
            changes.push(format!(
                "updated {}: {} -> {digest}",
                spec.file, entry.sha256
            ));
            new_entry(spec, byte_len, digest, today)
        }
        None => {
            changes.push(format!("added {}", spec.file));
            new_entry(spec, byte_len, digest, today)
        }
    }
}

/// Creates a fresh manifest row stamped with `today`.
fn new_entry(spec: &SourceSpec, byte_len: u64, digest: &str, today: &str) -> Entry {
    Entry {
        file: spec.file.to_owned(),
        format: spec.format.to_owned(),
        version: spec.version.to_owned(),
        url: spec.url.to_owned(),
        retrieved: today.to_owned(),
        bytes: byte_len,
        sha256: digest.to_owned(),
    }
}

/// Reads a UTF-8 file with a helpful error message.
fn read_file(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|error| format!("cannot read {}: {error}", path.display()))
}

/// Offline CI check: vendored files, manifest, catalogue and `SOURCES.md` table
/// must agree and no unlisted `.xsd` may be committed.
pub fn check_xsd() -> Result<String, String> {
    let dir = data_dir();
    let manifest_path = dir.join(MANIFEST_FILE);
    let manifest_text = fs::read_to_string(&manifest_path)
        .map_err(|error| format!("cannot read {}: {error}", manifest_path.display()))?;
    let manifest = Manifest::parse(&manifest_text)
        .map_err(|error| format!("{}: {error}", manifest_path.display()))?;
    verify_catalog(&manifest)?;
    verify_local_files(&dir, &manifest)?;

    let sources_path = dir.join(SOURCES_FILE);
    let sources_text = fs::read_to_string(&sources_path)
        .map_err(|error| format!("cannot read {}: {error}", sources_path.display()))?;
    let expected = sync_sources_md(&sources_text, &manifest)?;
    if expected != sources_text {
        return Err(format!(
            "{} table is out of date; run `cargo xtask fetch-xsd --write`",
            sources_path.display()
        ));
    }

    let digest = sha256_hex(manifest_text.as_bytes());
    Ok(format!(
        "ok: {} vendored XSD files match manifest {digest}",
        manifest.entries.len()
    ))
}

/// Ensures the manifest lists exactly the catalogue, in catalogue order.
fn verify_catalog(manifest: &Manifest) -> Result<(), String> {
    if manifest.entries.len() != SOURCES.len() {
        return Err(format!(
            "manifest lists {} entries but catalogue has {}",
            manifest.entries.len(),
            SOURCES.len()
        ));
    }
    for (entry, spec) in manifest.entries.iter().zip(SOURCES) {
        if entry.file != spec.file {
            return Err(format!(
                "manifest entry {:?} does not match catalogue entry {:?}",
                entry.file, spec.file
            ));
        }
        if entry.format != spec.format || entry.version != spec.version || entry.url != spec.url {
            return Err(format!(
                "manifest metadata for {} does not match the catalogue",
                entry.file
            ));
        }
    }
    Ok(())
}

/// Reads every manifest file from `dir` and verifies size and SHA-256.
fn verify_local_files(dir: &Path, manifest: &Manifest) -> Result<(), String> {
    for entry in &manifest.entries {
        let path = dir.join(&entry.file);
        let bytes =
            fs::read(&path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        verify_entry_bytes(entry, &bytes)?;
    }
    let read_dir =
        fs::read_dir(dir).map_err(|error| format!("cannot read {}: {error}", dir.display()))?;
    for item in read_dir {
        let item = item.map_err(|error| format!("cannot list {}: {error}", dir.display()))?;
        let path = item.path();
        let is_xsd = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension == "xsd");
        if !is_xsd {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| format!("non-UTF-8 XSD file name under {}", dir.display()))?;
        if manifest.get(name).is_none() {
            return Err(format!("unlisted XSD file under data/xsd: {name}"));
        }
    }
    Ok(())
}

/// Verifies one manifest row against the actual bytes.
fn verify_entry_bytes(entry: &Entry, bytes: &[u8]) -> Result<(), String> {
    let actual_len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if actual_len != entry.bytes {
        return Err(format!(
            "size mismatch for {}: manifest {} bytes, actual {actual_len}",
            entry.file, entry.bytes
        ));
    }
    let actual_sha = sha256_hex(bytes);
    if actual_sha != entry.sha256 {
        return Err(format!(
            "SHA-256 mismatch for {}: manifest {}, actual {actual_sha}",
            entry.file, entry.sha256
        ));
    }
    Ok(())
}

/// Verifies downloaded bytes against the manifest.
fn verify_downloads(manifest: &Manifest, fetched: &[(&SourceSpec, Vec<u8>)]) -> Result<(), String> {
    if fetched.len() != manifest.entries.len() {
        return Err(format!(
            "fetched {} files but manifest lists {}",
            fetched.len(),
            manifest.entries.len()
        ));
    }
    for (spec, bytes) in fetched {
        let entry = manifest
            .get(spec.file)
            .ok_or_else(|| format!("{} is missing from the manifest", spec.file))?;
        verify_entry_bytes(entry, bytes)?;
    }
    Ok(())
}

/// Downloads one schema using `curl`, rejecting non-HTTPS and HTTP errors.
fn download(spec: &SourceSpec) -> Result<Vec<u8>, String> {
    let output = Command::new("curl")
        .args([
            "--proto",
            "=https",
            "--tlsv1.2",
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--max-time",
            "60",
            spec.url,
        ])
        .output()
        .map_err(|error| format!("failed to run curl for {}: {error}", spec.url))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "download failed for {}: {}",
            spec.url,
            detail.trim()
        ));
    }
    Ok(output.stdout)
}

/// Updates the generated table between the markers in `SOURCES.md`.
fn sync_sources_md(text: &str, manifest: &Manifest) -> Result<String, String> {
    let start = text
        .find(TABLE_START)
        .ok_or_else(|| format!("{SOURCES_FILE} is missing {TABLE_START}"))?;
    let after_start = start
        .checked_add(TABLE_START.len())
        .ok_or_else(|| "table start offset overflow".to_owned())?;
    let tail = text
        .get(after_start..)
        .ok_or_else(|| "table start is not on a UTF-8 boundary".to_owned())?;
    let relative_end = tail
        .find(TABLE_END)
        .ok_or_else(|| format!("{SOURCES_FILE} is missing {TABLE_END}"))?;
    let end = after_start
        .checked_add(relative_end)
        .ok_or_else(|| "table end offset overflow".to_owned())?;

    let mut out = String::with_capacity(text.len());
    out.push_str(
        text.get(..after_start)
            .ok_or_else(|| "table start is not on a UTF-8 boundary".to_owned())?,
    );
    out.push('\n');
    out.push_str(&render_sources_table(manifest));
    out.push_str(
        text.get(end..)
            .ok_or_else(|| "table end is not on a UTF-8 boundary".to_owned())?,
    );
    Ok(out)
}

/// Renders the markdown provenance table shown in `SOURCES.md`.
fn render_sources_table(manifest: &Manifest) -> String {
    let mut out = String::new();
    out.push_str("| File | Format | Version | Source URL | Retrieved (UTC) | Bytes | SHA-256 |\n");
    out.push_str("| --- | --- | --- | --- | --- | --- | --- |\n");
    for entry in &manifest.entries {
        let _ = writeln!(
            out,
            "| `{}` | {} | {} | <{}> | {} | {} | `{}` |",
            entry.file,
            entry.format,
            entry.version,
            entry.url,
            entry.retrieved,
            entry.bytes,
            entry.sha256
        );
    }
    out
}

/// Reads the next column, rejecting missing or empty values.
fn required_field<'a>(
    fields: &mut impl Iterator<Item = &'a str>,
    line_number: usize,
    name: &str,
) -> Result<String, String> {
    match fields.next() {
        Some(value) if !value.is_empty() => Ok(value.to_owned()),
        _ => Err(format!("line {line_number}: missing {name}")),
    }
}

/// Rejects a SHA-256 value that is not 64 hexadecimal characters.
fn validate_sha256(value: &str, line_number: usize) -> Result<(), String> {
    if value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(format!(
            "line {line_number}: sha256 must be 64 hexadecimal digits"
        ))
    }
}

/// Computes the lowercase hexadecimal SHA-256 of `bytes`.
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

/// Maps a nibble to its lowercase hexadecimal digit.
fn hex_digit(nibble: u8) -> char {
    match nibble {
        0..=9 => char::from(b'0'.wrapping_add(nibble)),
        _ => char::from(b'a'.wrapping_add(nibble.wrapping_sub(10))),
    }
}

/// Formats a UTC date from Unix seconds as `YYYY-MM-DD`.
fn utc_date_from_unix_seconds(seconds: u64) -> String {
    let days = seconds.checked_div(86_400).unwrap_or(0);
    let mut remaining = i64::try_from(days).unwrap_or(i64::MAX);
    let mut year: i64 = 1970;
    while remaining >= 0 {
        let year_days = if is_leap_year(year) { 366 } else { 365 };
        if remaining < year_days || year >= 9999 {
            break;
        }
        remaining = remaining.saturating_sub(year_days);
        year = year.saturating_add(1);
    }
    let mut month: i64 = 1;
    while month <= 12 {
        let month_days = days_in_month(year, month);
        if remaining < month_days {
            break;
        }
        remaining = remaining.saturating_sub(month_days);
        month = month.saturating_add(1);
    }
    let day = remaining.saturating_add(1);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Returns whether `year` is a Gregorian leap year.
fn is_leap_year(year: i64) -> bool {
    year.rem_euclid(4) == 0 && (year.rem_euclid(100) != 0 || year.rem_euclid(400) == 0)
}

/// Returns the number of days in a Gregorian month (1-based).
fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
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
        Entry, Manifest, SOURCES, sha256_hex, sync_sources_md, utc_date_from_unix_seconds,
        verify_downloads,
    };

    fn sample_entry(file: &str, bytes: u64, sha256: &str) -> Entry {
        Entry {
            file: file.to_owned(),
            format: "FPR12".to_owned(),
            version: "1.2.3".to_owned(),
            url: "https://example.test/schema.xsd".to_owned(),
            retrieved: "2026-12-24".to_owned(),
            bytes,
            sha256: sha256.to_owned(),
        }
    }

    #[test]
    fn sha256_matches_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn utc_date_handles_epoch_leap_day_and_end_of_year() {
        assert_eq!(utc_date_from_unix_seconds(0), "1970-01-01");
        assert_eq!(utc_date_from_unix_seconds(86_399), "1970-01-01");
        assert_eq!(utc_date_from_unix_seconds(86_400), "1970-01-02");
        // 2000-02-29T00:00:00Z and 2000-03-01T00:00:00Z
        assert_eq!(utc_date_from_unix_seconds(951_782_400), "2000-02-29");
        assert_eq!(utc_date_from_unix_seconds(951_868_800), "2000-03-01");
        // 2024-12-31T23:59:59Z and 2025-01-01T00:00:00Z
        assert_eq!(utc_date_from_unix_seconds(1_735_689_599), "2024-12-31");
        assert_eq!(utc_date_from_unix_seconds(1_735_689_600), "2025-01-01");
    }

    #[test]
    fn manifest_roundtrips_and_rejects_malformed_rows() {
        let hash = "152944f6eef9f5d69ef6e955ee173b32142b00a8c1c5222fc97dfab5910e8a8c";
        let manifest = Manifest {
            entries: vec![sample_entry("a.xsd", 12, hash)],
        };
        let rendered = manifest.render();
        assert_eq!(Manifest::parse(&rendered).unwrap(), manifest);

        assert!(Manifest::parse("# comments only\n").is_err());
        assert!(
            Manifest::parse("a.xsd\tonly\tfive\tfields\n").is_err(),
            "too few columns"
        );
        assert!(
            Manifest::parse(&format!("{}\textra\n", rendered.lines().nth(2).unwrap())).is_err(),
            "too many columns"
        );
        assert!(
            Manifest::parse(&rendered.replace("\t12\t", "\tnot-a-number\t")).is_err(),
            "invalid byte count"
        );
        assert!(
            Manifest::parse(&rendered.replace(hash, "zzzz")).is_err(),
            "invalid sha256"
        );
        assert!(
            Manifest::parse(&format!("{rendered}{}", rendered.lines().nth(2).unwrap())).is_err(),
            "duplicate file"
        );
    }

    #[test]
    fn re_fetching_unchanged_bytes_passes_and_changed_bytes_fail() {
        let bytes = b"schema";
        let manifest = Manifest {
            entries: SOURCES
                .iter()
                .map(|spec| Entry {
                    file: spec.file.to_owned(),
                    format: spec.format.to_owned(),
                    version: spec.version.to_owned(),
                    url: spec.url.to_owned(),
                    retrieved: "2026-12-24".to_owned(),
                    bytes: bytes.len() as u64,
                    sha256: sha256_hex(bytes),
                })
                .collect(),
        };
        let fetched: Vec<(&super::SourceSpec, Vec<u8>)> =
            SOURCES.iter().map(|spec| (spec, bytes.to_vec())).collect();
        verify_downloads(&manifest, &fetched).unwrap();

        let mut tampered = fetched.clone();
        tampered[0].1 = b"changed".to_vec();
        let error = verify_downloads(&manifest, &tampered).unwrap_err();
        assert!(error.contains("size mismatch") || error.contains("SHA-256 mismatch"));

        let short = &fetched[..1];
        assert!(verify_downloads(&manifest, short).is_err());
    }

    #[test]
    fn sources_table_sync_is_idempotent_and_requires_markers() {
        let hash = "152944f6eef9f5d69ef6e955ee173b32142b00a8c1c5222fc97dfab5910e8a8c";
        let manifest = Manifest {
            entries: vec![sample_entry("a.xsd", 12, hash)],
        };
        let doc =
            "Before\n<!-- manifest-table:start -->\nold\n<!-- manifest-table:end -->\nAfter\n";
        let synced = sync_sources_md(doc, &manifest).unwrap();
        assert!(synced.contains("| `a.xsd` | FPR12 | 1.2.3 |"));
        assert!(!synced.contains("old"));
        assert_eq!(sync_sources_md(&synced, &manifest).unwrap(), synced);
        assert!(sync_sources_md("no markers", &manifest).is_err());
        assert!(sync_sources_md("<!-- manifest-table:start -->", &manifest).is_err());
    }
}
