# Import spec: silurus parsers into MiruOffice (bounded task)

Repo: ~/workspace/miruoffice (git, main). Upstream clone: upstream-silurus/
(commit e68412edb3e58dc0422136a2fcc03f864507d3bf, MIT, Yuki Yokotani).
Do NOT commit or push. Do NOT touch upstream-silurus/, spike/, target-spike/.
Add `upstream-silurus/`, `spike/`, `target-spike/` to .gitignore if missing.

## Task
Vendor these upstream crates into `crates/` keeping their crate names:
- packages/ooxml-common        -> crates/ooxml-common
- packages/xlsx/model          -> crates/xlsx-model
- packages/xlsx/parser         -> crates/xlsx-parser
- packages/docx/model          -> crates/docx-model
- packages/docx/parser         -> crates/docx-parser
- packages/pptx/model          -> crates/pptx-model
- packages/pptx/parser         -> crates/pptx-parser

Copy only Cargo.toml and src/**. No examples, no public/, no tests outside src.
Keep all source files byte-identical EXCEPT the wasm removal below.

## wasm removal (only allowed source change)
- Remove `wasm-bindgen` and `console_error_panic_hook` from dependencies.
- Remove `#[wasm_bindgen]` functions and `use wasm_bindgen::prelude::*;`
  and panic-hook setup calls. Keep every `*_native` function and all parsing
  logic untouched. If a wasm entry point contains logic not in a native
  function, keep the logic as a plain pub fn without the attribute.
- Fix Cargo.toml path dependencies to the new crates/ layout; replace
  workspace-inherited deps with explicit versions from upstream root
  Cargo.toml [workspace.dependencies].
- Drop optional features that need missing crates (schemars example,
  comrak gfm-check) only if they break the build; prefer keeping features
  that compile.

## Workspace
- Add the seven crates to root Cargo.toml members.
- Root profile.release already set; do not change miruoffice-core.

## Verify (must pass, paste results in your final message)
- cargo build --release -p xlsx-parser -p docx-parser -p pptx-parser
  (PATH=$HOME/.cargo/bin:$PATH, CARGO_TARGET_DIR=$HOME/workspace/miruoffice/target)
- cargo test -p miruoffice-core
- Report: files copied per crate, lines removed for wasm, any source change
  beyond wasm removal (must be none; if unavoidable, list file+reason).

## Notices
- Update THIRD_PARTY_NOTICES.md: silurus entry becomes "Imported" with repo
  URL, commit e68412edb3e58dc0422136a2fcc03f864507d3bf, MIT license text
  copied from upstream LICENSE, list of vendored crates, and the wasm-removal
  modification note.
