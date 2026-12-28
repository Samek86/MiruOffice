# Legacy doc/xls/ppt spec (bounded task)

Repo: ~/workspace/miruoffice. Do NOT commit or push.
Assistant: grok2.0 grok-4.7 high only, never fast.
Upstream: upstream-silurus/packages/legacy-office/parser (MIT, commit
e68412edb3e58dc0422136a2fcc03f864507d3bf). It projects Office 97-2003
into the same docx/xlsx/pptx models our layouts already consume.

## Import
Vendor into crates/legacy-office-parser (Cargo.toml + src/** only),
same rules as docs/import-spec.md: remove wasm-bindgen/js-sys/
console_error_panic_hook, keep parsing logic byte-identical otherwise,
path deps to crates/, explicit dep versions, drop examples.
Features direct-doc/direct-xls/direct-ppt stay, minus js-sys.
Update THIRD_PARTY_NOTICES.md (add crate to vendored list).
Add to workspace members.

## Native API (additive, in the vendored crate or a thin module)
Expose plain native functions returning models:
- parse_doc_model_native(&[u8]) -> Result<docx_model::Document, String>
- parse_xls_workbook_native / parse_xls_sheet_native mirroring
  xlsx-parser's native API shape (workbook meta + sheet by index/name,
  styles/shared strings context the layout needs)
- parse_ppt_model_native(&[u8]) -> Result<pptx_model::Presentation, String>
If upstream only exposes wasm/JSON entry points, wrap the internal
projection functions; do not rewrite parsers. Document what you wrapped.

## App wiring
Open .doc/.xls/.ppt (and .dot/.xlt/.pot) through the legacy parser into
the existing PageView/SheetView/SlideView + capture mode. Encrypted or
unsupported files -> error surface, no panic, macros never executed.

## Test files
Find legacy corpus files in upstream-silurus (search *.doc/*.xls/*.ppt);
capture at least one of each format that exists, VIEW captures, verdicts.
If a format has no corpus file, generate one only if a tool is already
available (libreoffice?) — do not install large packages; report instead.
Unit tests: native API rejects garbage bytes without panic (3 formats).

## Size
Build release app binary, report stripped size; also build a variant
without legacy features if easy (feature flag in app) and report delta.
PATH=$HOME/.cargo/bin:$PATH, CARGO_TARGET_DIR=$HOME/workspace/miruoffice/target

## Verify / final message
cargo test layout+core+legacy (own tests), clippy/fmt own crates,
files changed, upstream diff summary (wasm-only?), captures verdicts,
binary sizes, limitations (unsupported versions, encryption).
