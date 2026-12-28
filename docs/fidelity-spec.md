# Fidelity loop spec: XLSX corpus captures (bounded task)

Repo: ~/workspace/miruoffice. Do NOT commit or push. Do NOT touch vendored
parser crates. Assistant rule: grok2.0 grok-4.7 high only, never fast.

## 1. Headless capture mode in miruoffice-app
`miruoffice --capture <out.png> [--sheet N] [--zoom F] <file.xlsx>`
renders the sheet display list to a PNG without a window if GPUI allows
(offscreen), otherwise via xvfb-run internally documented in --help.
Deterministic size: sheet surface at zoom, capped 2400x1800, white bg.
This mode is for fidelity testing; keep it small.

## 2. Corpus captures
For upstream-silurus/packages/xlsx/public/corpus/xlsx-001..015*.xlsx,
capture each first sheet to captures/ (gitignored) and VIEW each PNG
yourself. Where a .win.pdf reference exists, render its first page to PNG
(pdftoppm if available) and compare side by side; where none exists,
judge against the sheet's own labels (corpus sheets describe expected
rendering in cell text).
Record per file: OK / delta list (concrete: what is wrong, where).

## 3. Fix the largest deltas
Fix layout/paint bugs found, largest first, within miruoffice-layout,
miruoffice-gpui, miruoffice-app, miruoffice-core only. Re-capture fixed
files and view again. Add a regression unit test per layout fix where
practical. Charts remain placeholders (phase 2) — note, don't implement.
Rotated text upright is a known GPUI gap — note occurrences, don't hack.

## Verify
- cargo test -p miruoffice-layout -p miruoffice-core
- cargo clippy on own crates -- -D warnings; fmt --check own crates
- captures/ stays gitignored; list final capture files
PATH=$HOME/.cargo/bin:$PATH, CARGO_TARGET_DIR=$HOME/workspace/miruoffice/target

## Final message must contain
Per-file verdict table (001-015), fixes made with before/after description,
remaining deltas ranked, test/clippy/fmt results, capture mode usage.
