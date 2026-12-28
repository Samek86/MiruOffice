# PPTX renderer spec v1 (bounded task)

Repo: ~/workspace/miruoffice. Read docs/design.md, crates/miruoffice-core,
crates/miruoffice-layout (sheet shapes.rs preset paths are reusable),
crates/pptx-model/src/lib.rs. Do NOT commit or push. Do NOT touch vendored
parser crates. Assistant: grok2.0 grok-4.7 high only, never fast.
Reference: upstream-silurus/packages/pptx/src + core/src/shape (MIT,
noticed; attribution comments where logic is ported).

## Layout (miruoffice-layout, new module pptx.rs)
`pub fn layout_presentation(p: &pptx_model::Presentation, m: &dyn TextMeasurer) -> DisplayList`
One page per slide, slide size from model (EMU -> points).
Required v1:
- Slide background (solid/gradient approx/picture), master/layout
  placeholders resolved as far as model carries them.
- Shapes: reuse preset geometry from sheet shapes; fill/stroke/gradient
  approx, rotation/flips, group shapes with child transform.
- Text frames: paragraphs/runs (size/bold/italic/color/underline),
  alignment, bullets/numbering levels, line spacing, space before/after,
  autofit shrink approx, vertical anchor, insets, wrap.
- Pictures (crop approx), tables (grid, fills, borders, text),
  charts placeholder with title, SmartArt fallback shapes if model has,
  connectors with arrowheads, lines.
- Notes slides ignored in v1 (note it).

## GPUI + app
- SlideView: one slide fit-to-window, PgUp/PgDn/arrow/space navigation,
  click next, slide counter, Ctrl+wheel zoom optional. Reuse paint_page.
- App opens .pptx/.pptm via parse_pptx_model_native background thread.
- Capture mode: --page N = slide N.

## Fidelity
Capture corpus pptx-001..010 (upstream-silurus/packages/pptx/public/corpus)
to captures/ (gitignored), VIEW each, compare .win.pdf refs, fix largest
deltas, re-capture, per-file verdicts.

## Verify
cargo test layout+core (add pptx tests: slide size, shape transform,
group transform, text autofit), clippy/fmt own crates clean.

## Final message
Files, model gaps, per-file verdicts, fixes, remaining deltas ranked,
test/clippy/fmt, limitations.
