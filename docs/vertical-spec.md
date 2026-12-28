# Vertical + rotated text spec (bounded task)

Repo: ~/workspace/miruoffice. Do NOT commit or push.
Assistant: grok2.0 grok-4.7 high only, never fast.

## 1. Rotated text painting (GPUI)
TextRun.rotation_deg is recorded but painted upright. Investigate
gpui-pre 0.3.14 paint APIs (TransformationMatrix on paint_quad/path?
ShapedLine paint with transform? with_content_mask?). Implement rotated
text paint if any supported path exists; if truly impossible, document
the exact API gap with file/line evidence and implement the best
fallback (per-glyph placement along the rotated baseline).
Targets: xlsx-004 alignment (up 90, up 45, stack), xlsx-019 zoom
connectors, pptx rotated shapes text.

## 2. Vertical Japanese (DOCX tbRl + PPTX eaVert)
- DOCX section text direction tbRl: columns right-to-left, glyphs
  top-to-bottom, tate-chu-yoko for short digit/Latin runs, rotated
  long Latin, punctuation placement (、。 top-right), prolonged sound
  mark vertical, brackets rotated. Corpus docx-007 vs .win.pdf.
- PPTX eaVert polish: same punctuation rules. Corpus pptx-005.
- XLSX stacked text (rotation 255): one glyph per line centered.

## 3. DOCX floating picture wrap
Square/tight wrap: text lines shorten around anchored pictures.
Corpus docx-010 vs .win.pdf.

## Fidelity
Capture xlsx-004, xlsx-019, docx-007, docx-010, pptx-005, VIEW each,
compare refs, fix largest deltas, verdicts.
Tests: vertical column order, tate-chu-yoko, wrap shortening.
clippy/fmt own crates clean. Captures left in captures/ for Muse.
PATH=$HOME/.cargo/bin:$PATH, CARGO_TARGET_DIR=$HOME/workspace/miruoffice/target

## Final message
Files, GPUI rotation finding, per-file verdicts, fixes, remaining
deltas, test/clippy/fmt, limitations.
