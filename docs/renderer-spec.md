# Renderer spec v1: XLSX sheet -> display list -> GPUI

Decisions (Muse, 2026-12-29):
- gpui = gpui-pre 0.3.14 (same as Tetra), gpui_platform for the app.
  No GPUI Kit anywhere.
- Layout is GPUI-free and unit-testable: model -> DisplayList (core crate).
  Text measurement is injected via a `TextMeasurer` trait so layout tests
  run headless; the GPUI crate provides the real measurer (window text system).
- Coordinates: points (1/72"), origin top-left of sheet content, y down.
  Zoom is a paint-time scale in the GPUI crate, never in layout.

## crates/miruoffice-layout (no gpui)
Input: xlsx_model::Worksheet + styles resolved by parser model.
Output: DisplayList { pages: [Page] } — one page = whole sheet surface
(width/height in points), draw commands in z-order:
  1. sheet background, gridlines (if show_gridlines)
  2. cell fills, conditional-format fills/data bars/color scales/icon sets
  3. cell borders (per-edge style/width/color, diagonal)
  4. cell text runs (formatted value, alignment, wrap, shrink, rotation,
     rich-text runs, overflow into empty neighbors)
  5. merged-cell handling (text/fill/border across merge rect)
  6. images (anchor rect + image bytes reference)
  7. shapes (preset geometry -> path commands, fill/stroke, text),
     connectors, chart placeholders (chart rendering phase 2)
  8. comments/hyperlink underlines, freeze-pane lines are app chrome, not here
Column widths: model width units -> points via default font metrics
(Excel formula: width_chars * MDW + padding). Row heights: points as stored.
Hidden rows/cols collapse to 0. Outline levels: no gutter in v1.

Number formatting: model carries formatted text where parser resolved it;
verify against corpus. Date/number formats not resolved by parser are
layout's job using ooxml-common excel-number-format logic if present.

## crates/miruoffice-gpui (gpui only)
- `SheetView` entity: owns DisplayList + scroll offset + zoom; paints via
  canvas element: paint_quad for rects, paint_path for shape paths,
  shaped text lines for runs, paint_image for images.
- Virtualization: skip commands outside viewport bounds.
- Sheet tab bar + status (zoom %) as plain gpui elements, Tetra-like styling
  tokens copied as constants (no Tetra dependency).

## app (crates/miruoffice-app, bin `miruoffice`)
- Open file arg / drag-drop; parse on background thread; error surface.
- xlsx first; docx/pptx show "not yet" until their renderers land.
- Windows target primary; Linux build must compile for CI/captures.

## Fidelity loop
- Corpus: upstream-silurus/packages/xlsx/public/corpus/*.xlsx with reference
  PDFs. Render capture vs PDF page, side by side, fix largest deltas first.
- Capture on home PC (Windows, real fonts: Yu Gothic / Meiryo / Calibri
  fallback) once app builds for Windows; Linux captures for layout only.
