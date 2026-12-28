# DOCX renderer spec v1 (bounded task)

Repo: ~/workspace/miruoffice. Read docs/design.md, docs/renderer-spec.md,
crates/miruoffice-core/src/lib.rs, crates/miruoffice-layout/src/lib.rs,
crates/docx-model/src/lib.rs (Document/blocks/runs/styles/sections).
Do NOT commit or push. Do NOT touch vendored parser crates.
Assistant rule: grok2.0 grok-4.7 high only, never fast.
Reference logic: upstream-silurus/packages/docx/src (TS layout, MIT,
already noticed; add attribution comments where logic is ported).

## Layout (extend miruoffice-layout, new module docx.rs)
`pub fn layout_document(doc: &docx_model::Document, m: &dyn TextMeasurer) -> DisplayList`
Pages = real pages (section page size/margins, default A4/Letter from model).
Required v1:
- Paragraphs: style cascade (doc defaults -> paragraph style -> direct),
  runs (font family/size/bold/italic/underline/strike/color/highlight/
  superscript/subscript/small caps approx), line breaking with measurer
  (greedy + CJK break anywhere, kinsoku basic: no line-start closing
  punctuation), alignment left/center/right/justify (justify by word
  spacing), first-line/hanging indent, space before/after, line spacing
  (single/multiple/exact/atLeast), keep-with-next / widow control basic.
- Headings via styles; numbered/bulleted lists (numbering.xml model:
  decimal/bullet/roman/alpha, levels, indent) — if model lacks numbering
  definitions, say so and render bullet/number from paragraph props.
- Tables: grid cols, cell margins, borders, shading, vertical align,
  merged cells (gridSpan/vMerge), header row repeat across pages,
  row keep / break across pages.
- Images inline (anchor floating approx as inline or absolute rect),
  shapes/textboxes basic rect+text.
- Headers/footers per section (default/first/even if model carries),
  page numbers field -> actual number.
- Section breaks (nextPage/continuous), columns approx single.
- Footnotes/endnotes: collect at page bottom / document end if model has.
- Hyperlinks underline+color. Tabs (tab stops from paragraph props).
Pagination: flow blocks, split paragraphs by lines, tables by rows.

## GPUI + app
- Generalize SheetView painting into a shared display-list painter if
  easy; else add PageView (vertical page stack, gray backdrop, page
  shadow, scroll, Ctrl+wheel zoom). Reuse paint.rs.
- App: open .docx/.docm, parse_docx_model_native on background thread,
  layout, show pages. Capture mode works for docx (first page, --page N).
- Real measurer reuse.

## Fidelity
Capture corpus docx-001..010 from
upstream-silurus/packages/docx/public/corpus/ to captures/ (gitignored),
VIEW each, compare with .win.pdf references where present, fix largest
deltas, re-capture. Per-file verdicts in final message.

## Verify
cargo test -p miruoffice-layout -p miruoffice-core (add docx layout tests:
line break, justify, table merge, pagination split, list numbering)
clippy/fmt own crates clean. PATH/CARGO_TARGET_DIR as before.

## Final message must contain
Files, model gaps found, per-file corpus verdicts, fixes, remaining
deltas ranked, test/clippy/fmt results, limitations.
