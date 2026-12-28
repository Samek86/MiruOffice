# MiruOffice design

## Purpose

A read-only Microsoft Office viewer in Rust + GPUI, developed standalone and
embedded into Tetra. Embedding budget: under 10 MB of added binary size.
Viewer first; editing is a later, separate decision.

Formats: `.docx`, `.xlsx`, `.pptx`, macro-enabled variants opened without
running macros, and legacy `.doc`, `.xls`, `.ppt`.

## Why not an existing suite

Surveyed 2026-12-28 (564 GitHub repositories). LibreOffice / ONLYOFFICE /
Collabora are the fidelity reference but hundreds of MB. ElyOffice is GPUI UI
over LibreOfficeKit. ibis-office is a full Rust+GPUI suite whose fidelity
claims are not yet verified against real files. No ready-made viewer fits the
size budget, so MiruOffice borrows a parser and builds its own renderer:

- Parser: silurus `office-open-xml-viewer` (MIT) — Rust parsers, read-only
  viewer scope, experimental legacy readers. Imported only after a source
  audit (the codebase is AI-generated) and real-file fidelity checks.
- Renderer: original GPUI implementation, porting the layout logic of
  silurus's TypeScript Canvas renderer.

## Crate layout

| Crate | Role | GPUI? |
|---|---|---|
| `miruoffice-core` | Document model, display list, format detection, safety caps | no |
| `miruoffice-docx` / `-xlsx` / `-pptx` / `-legacy` | Parsers (silurus-derived), one feature per format | no |
| `miruoffice-layout` | Pagination, line breaking, table/sheet/slide layout → display list | no |
| `miruoffice-gpui` | Paints a display list with GPUI; the only crate a host embeds | gpui only |
| `miruoffice` (app) | Standalone viewer; same gpui as Tetra | gpui |

No GPUI Kit anywhere: the app and the embeddable crates use the same gpui
as Tetra (its vendored, patched gpui-pre), so embedding never pulls in a
second gpui copy that would break both size and types.

## Rendering model

Parser → document model → layout → **display list** (rects, lines, text runs,
images, paths, in page coordinates) → GPUI paint. The display list is the
testable seam: layout tests compare display lists and rendered captures
against Microsoft Office PDF output for the same files.

Text is measured and drawn with system fonts. No font packs are embedded;
metric-compatible substitution follows the document's font names.

## Safety

Documents are untrusted input. Every parser enforces caps before allocation:
file size, decompressed part size, part count, element/text counts, nesting
depth. XML is read with a streaming parser that never expands DTD entities.
Macros are never executed. A malformed or oversized document yields a
truncated preview or a clean error, never unbounded memory or time.

## Roadmap

1. Audit silurus parsers; measure native parser size per format.
2. XLSX first (the embedding host's weakest preview): parser import, sheet
   layout, GPUI grid rendering, fidelity captures vs Excel.
3. DOCX pagination and PPTX slides.
4. Legacy DOC/XLS/PPT readers.
5. Standalone app polish; Tetra embedding behind its preview/Quick Look.
