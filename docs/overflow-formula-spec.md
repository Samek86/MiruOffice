# Cell overflow + formula engine spec (bounded task)

Repo: ~/workspace/miruoffice. Do NOT commit or push.
Assistant: grok2.0 grok-4.7 high only, never fast.
User asked explicitly: long text overflowing into empty right cells
must display like Excel, and formula results must match Excel.
Verify and fix definitively, with captures.

## 1. Overflow completeness (miruoffice-layout cells.rs)
Current: left/general text spills right into empty neighbours.
Add/fix to Excel behavior:
- Right-aligned text spills LEFT into empty cells.
- Center-aligned spills both sides equally until blocked.
- Numbers/dates too narrow -> ### (fill cell width), never spill.
- A neighbour with fill/border/style only (formatted empty) does NOT block spill (Excel: formatting is not content; corrected 2027-01-01). Space, formula (incl. =""), and hidden values do block.
- Hidden columns skipped; merged neighbour blocks; wrap/shrink cells
  never spill (already); spill stops at first non-empty (already).
- Spilled text clipped exactly at blocker edge.
Test file: generate an xlsx (python openpyxl if available, else zip
by hand) covering: left spill 3 cells, blocked spill, right spill,
center spill, ### number, formatted-empty blocker. Capture + VIEW.
Unit tests per case on display list.

## 2. Formula engine (new module miruoffice-layout/src/formula.rs
or miruoffice-core; layout is fine)
Problem: files without cached results (library-generated) show blank.
Check first whether xlsx-model Cell carries formula text; if not,
extend vendored model minimally? NO - vendored crates stay untouched
unless unavoidable; if formula text is dropped by parser, report and
add the smallest additive field to xlsx-model + parser fill, clearly
marked as MiruOffice modification in THIRD_PARTY_NOTICES.
Engine: evaluate only when cached value missing/empty.
- Parser: numbers, strings, booleans, cell refs A1/$A$1, ranges,
  sheet refs Sheet1!A1, operators + - * / ^ & comparisons, percent,
  parentheses, array constants basic.
- Functions: SUM AVERAGE MIN MAX COUNT COUNTA COUNTIF SUMIF AVERAGEIF
  IF IFERROR AND OR NOT VLOOKUP HLOOKUP INDEX MATCH ROUND ROUNDUP
  ROUNDDOWN ABS INT MOD POWER SQRT CONCAT TEXT LEFT RIGHT MID LEN
  UPPER LOWER TRIM TODAY NOW DATE YEAR MONTH DAY (TODAY/NOW = system
  date; note volatility), TRUE FALSE, ISBLANK ISNUMBER ISTEXT.
- Errors: #DIV/0! #VALUE! #REF! #NAME? #N/A as Excel strings.
- Dependency order: iterate until stable, cycle -> 0 + note.
- Shared formulas / array formulas if model carries them.
Test: generate xlsx with formulas and NO cached values (openpyxl
writes formulas without cache), capture + VIEW, values must show.
Unit tests: each function group, error cases, cross-sheet, cycle.

## Verify
cargo test layout+core, clippy/fmt own crates clean.
Captures left in captures/ for Muse.
PATH=$HOME/.cargo/bin:$PATH, CARGO_TARGET_DIR=$HOME/workspace/miruoffice/target

## Final message
Files, model finding (formula text present?), per-case verdicts with
capture names, fixes, remaining gaps, test/clippy/fmt, limitations.
