# Corpus full sweep spec (bounded task)

Repo: ~/workspace/miruoffice. Do NOT commit or push.
Assistant: grok2.0 grok-4.7 high only, never fast.

## 0. GUI cross-sheet formulas
App interactive path passes other_sheets: &[]; parse sibling sheets
like capture does so cross-sheet formulas work in the viewer.

## 1. Sweep
Capture EVERY corpus file first page/sheet/slide:
- upstream-silurus/packages/xlsx/public/corpus/*.xlsx (41)
- upstream-silurus/packages/docx/public/corpus/*.docx (191)
- upstream-silurus/packages/pptx/public/corpus/*.pptx (41)
Script it (capture mode in a loop), captures/sweep/<format>-<name>.png.
Record crashes/errors/timeouts per file (must be zero panics; a file
that errors cleanly is a finding, a panic is a bug to fix).
Compare against .win.pdf first page where present: render refs and
do a coarse visual diff yourself on files whose names suggest layout
risk; you cannot eyeball 273 files in depth - triage: view every
capture at thumbnail level in contact sheets (montage 12 per sheet),
flag broken ones, view flagged at full size vs ref.

## 2. Fix
Fix panics first, then largest visual deltas (broken layout, missing
content, wrong colors) up to a reasonable batch. Re-capture fixed.
Add regression tests where practical.

## 3. Report file
Write docs/sweep-report.md: counts per format, error/panic list,
flagged files with verdict, fixes, remaining deltas ranked.
This file IS committed by Muse later; keep it factual.

## Verify
cargo test layout+core, clippy/fmt own crates clean.
Captures left in captures/ for Muse (Muse deletes).
PATH=$HOME/.cargo/bin:$PATH, CARGO_TARGET_DIR=$HOME/workspace/miruoffice/target

## Final message
Counts, panics/errors, top fixes, remaining deltas ranked,
test/clippy/fmt, limitations.
