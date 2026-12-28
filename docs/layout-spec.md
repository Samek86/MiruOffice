# Layout spec: XLSX worksheet -> display list (bounded task)

Repo: ~/workspace/miruoffice. Read docs/design.md and docs/renderer-spec.md.
Do NOT commit or push. Do NOT touch vendored parser crates
(crates/ooxml-common, *-model, *-parser) or upstream-silurus/.

## Build
New crate `crates/miruoffice-layout`, added to workspace members.
Dependencies: miruoffice-core, xlsx-model, ooxml-common (path deps only).
No gpui, no image decoding crates.

First read crates/miruoffice-core/src/lib.rs (DisplayList/DrawCmd types) and
crates/xlsx-model/src/lib.rs (Worksheet/Row/Cell/style types). Extend core
DrawCmd only if needed (e.g. path commands for shapes, image reference,
text alignment/rotation on runs); keep core GPUI-free and keep its tests
passing. Document any core extension in your final message.

## API
```rust
pub trait TextMeasurer { fn measure(&self, text: &str, font: &FontSpec) -> f32; }
pub fn layout_sheet(ws: &xlsx_model::Worksheet, m: &dyn TextMeasurer) -> DisplayList;
```
FontSpec lives in core or layout (family, size pt, bold, italic).
Also provide `ApproxMeasurer` (char-width estimate) for tests/headless use.

## Required v1 behavior (points, origin top-left, y down)
- Column x positions from col_widths/col_width_ranges/default_col_width,
  Excel width-unit conversion using default font size; hidden cols = 0.
- Row y positions from row_heights/default_row_height; hidden rows = 0.
  Rows present in model only; gaps use default height.
- Sheet surface size = extent of used range + shapes/images anchors.
- Gridlines when show_gridlines (light gray, 0.5pt) under everything.
- Cell fills (solid; pattern/gradient if model carries them), borders
  per edge (style -> width/dash, color), diagonal borders.
- Cell text: formatted value from model; horizontal/vertical alignment,
  wrap text (break by measurer), shrink-to-fit (scale font), rotation,
  indent, rich-text runs if model carries them, overflow into empty
  neighboring cells for left-aligned text, clip otherwise.
- Merged cells: fill/border/text over merge rect, text from top-left.
- Conditional formats: cellIs/formula dxf fills+fonts, color scales,
  data bars, icon sets (draw simple glyphs/shapes; note approximations).
  If the model already resolved CF into cell styles, use that and say so.
- Images: ImageAnchor -> draw cmd with anchor rect + zip path reference.
- Shapes: ShapeAnchor/ShapeInfo -> path draw cmds. Preset geometry:
  implement the common presets (rect, roundRect, ellipse, triangle,
  rightArrow and other block arrows, diamond, parallelogram, trapezoid,
  pentagon/hexagon, star4/5/6, line/straightConnector1, bentConnector,
  curvedConnector, callouts as rect+tail approx, flowchart basics).
  Unknown preset -> bounding rect outline + note in final message list.
  Fill (solid/gradient approx as solid first stop if needed, pattern),
  stroke (width, dash, color, arrowheads as filled triangles), rotation
  and flips applied to path points, shape text laid out inside inset rect
  with alignment. Connectors: line path with arrowheads.
- Charts: placeholder rect with chart title text if model carries it
  (chart rendering is phase 2).
- Comments/hyperlinks: hyperlink underline+color if model marks it;
  comment indicator triangle top-right of cell.

## Tests (must add, must pass)
- Unit tests with hand-built Worksheet values: column/row geometry,
  hidden collapse, merge rect, alignment positions, wrap line count,
  shape preset path bounds, connector arrowhead presence.
- Integration test parsing upstream corpus file if present at
  upstream-silurus/packages/xlsx/public/corpus/xlsx-003-merged-cells-widths.xlsx
  via xlsx-parser (dev-dependency) — skip gracefully if file absent
  (CI has no upstream clone). Assert display list non-empty and surface
  size sane.
- cargo test -p miruoffice-layout -p miruoffice-core
  (PATH=$HOME/.cargo/bin:$PATH, CARGO_TARGET_DIR=$HOME/workspace/miruoffice/target)
- cargo clippy -p miruoffice-layout -- -D warnings; cargo fmt --check
  on the new/changed crates only (vendored crates are not fmt-clean upstream;
  do not reformat them).

## Final message must contain
Files created/changed, core extensions, preset list implemented vs
approximated vs missing, CF handling route, test/clippy/fmt results,
known limitations.
