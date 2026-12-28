# GPUI renderer + standalone app spec (bounded task)

Repo: ~/workspace/miruoffice. Read docs/design.md, docs/renderer-spec.md,
crates/miruoffice-core/src/lib.rs, crates/miruoffice-layout/src/lib.rs.
Do NOT commit or push. Do NOT touch vendored parser crates or upstream-silurus/.
Assistant rule: grok2.0 grok-4.7 high only, never fast (already satisfied by
how you were launched; do not spawn other assistants).

## Dependencies (exact, same as Tetra)
gpui = { package = "gpui-pre", version = "=0.3.14" }
gpui_platform = { package = "gpui-pre-platform", version = "=0.3.14" }
No GPUI Kit. If the Linux build needs system libs that are missing, report
exactly which and still make `cargo check` pass as far as possible; do not
vendor gpui.

## crates/miruoffice-gpui
- `SheetView` entity: owns DisplayList, scroll offset (points), zoom f32.
- Paint via canvas element: rects -> paint_quad(fill/border), paths ->
  paint_path (fill + stroke, dash approximated if API lacks it: say so),
  text runs -> shaped lines via window text system (font family/size/
  bold/italic/underline; rotation via transform if available, else
  upright + note), images -> decode bytes (png/jpeg/gif via gpui image
  support if present) and paint_image; missing decode -> placeholder rect.
- Viewport culling: skip commands fully outside visible rect.
- Real TextMeasurer implementation using gpui text system, usable by
  layout (measure before paint; cache shaped widths).
- Mouse wheel scroll, Ctrl+wheel zoom (up = zoom in), drag scroll optional.
- Sheet tab bar element: sheet names, active highlight, click to switch
  (callback to app), tab color dot if model has it.
- Public API documented in lib.rs: how a host (Tetra) embeds SheetView.

## crates/miruoffice-app (bin: miruoffice)
- Args: optional file path. No arg -> empty state text (Japanese).
- Open .xlsx/.xlsm: parse workbook + first visible sheet on background
  thread (gpui background executor), layout with real measurer, show
  SheetView + tab bar; switching tabs re-parses that sheet.
- Other extensions / parse errors: error surface text, no panic.
- Window title: MiruOffice — <file name>. Size 1280x800 default.
- Keep app code thin; all painting in miruoffice-gpui.

## Number formats (layout addition, same task)
Port Excel number formatting into miruoffice-layout (new module numfmt.rs),
referencing upstream-silurus/packages/core/src/excel-number-format.ts logic
(MIT, already noticed; add file-level attribution comment). Cover: General,
0 / 0.00 / #,##0 / #,##0.00, percent, scientific, fractions approx,
date/time codes (yyyy/mm/dd, hh:mm:ss, Japanese era skip), text section @,
color sections ignored, condition sections basic, quoted literals,
escaped chars. Wire into cell text where style num_fmt is present.
Unit tests: at least 15 cases incl. date serial, percent, thousands,
negative section, quoted literal.

## Verify
- cargo test -p miruoffice-layout -p miruoffice-core
- cargo check -p miruoffice-gpui -p miruoffice-app (Linux)
- cargo clippy on new crates -- -D warnings (report if gpui API forces allows)
- cargo fmt --check on new/changed own crates only
- If a display is available (check $DISPLAY / xvfb-run), run the app on
  upstream corpus xlsx-005-fills-font-colour.xlsx and screenshot; if not,
  say capture was not possible here. Do not fake a capture.
PATH=$HOME/.cargo/bin:$PATH, CARGO_TARGET_DIR=$HOME/workspace/miruoffice/target

## Final message must contain
Files created/changed, gpui API gaps hit (dash/rotation/image decode),
numfmt coverage + tests, check/test/clippy/fmt results, capture result or
why not, known limitations.
