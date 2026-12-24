# Encoding fixtures (E2.5)

Synthetic invoice fixtures authored for E2.5 on 2026-12-24. All files encode
the same small FPR12 invoice (see `utf8.xml`) and are *not* official AdE files.

* `utf8.xml` — UTF-8 without a BOM, declaration `encoding="UTF-8"`.
* `utf8_bom.xml` — the same document with a leading UTF-8 BOM (`EF BB BF`).
* `utf16le.xml`, `utf16be.xml` — UTF-16 with BOM and declaration `UTF-16`.
* `utf16le_no_bom.xml`, `utf16be_no_bom.xml` — BOM-less UTF-16 inferred from
  the XML declaration byte pattern (XML 1.0 Appendix F).
* `windows1252.xml` — declared `windows-1252` with Latin-1 accented text
  (`Società è bella`, `Servizio è`, `Causale à`).
* `mismatch_utf8_bytes.xml` — declaration says UTF-8, bytes are windows-1252.
* `mismatch_utf16_bom_decl.xml` — UTF-16LE BOM, declaration says UTF-8.
* `mismatch_utf8_bom_decl16.xml` — UTF-8 BOM, declaration says UTF-16.

Do not edit these files to fit an implementation: a fixture change is a contract
decision and must be reviewed with the test that consumes it.
