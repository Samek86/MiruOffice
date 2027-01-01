# Tetra handoff: MiruOffice embedding

This note is for the Tetra room. It does not change Tetra. MiruOffice stays a
separate workspace at `~/workspace/miruoffice` /
[Samek86/MiruOffice](https://github.com/Samek86/MiruOffice).

## Dependency wiring

Tetra already pins:

```toml
gpui = { package = "gpui-pre", version = "=0.3.14" }
gpui_platform = { package = "gpui-pre-platform", version = "=0.3.14" }
```

and patches `gpui-pre` to `third_party/gpui-pre` (same snapshot: zed@f126950).
MiruOffice uses the same pin:

```toml
gpui = { package = "gpui-pre", version = "=0.3.14" }
```

Keep one gpui copy. Do not introduce GPUI Kit. When MiruOffice is a path or
git dependency of the Tetra workspace, Tetra's `[patch.crates-io] gpui-pre`
applies to that graph, so both sides share the patched types.

Development (path):

```toml
# Tetra workspace Cargo.toml
[workspace.dependencies]
miruoffice-gpui = { path = "../miruoffice/crates/miruoffice-gpui" }

# crates/app/Cargo.toml
miruoffice-gpui.workspace = true
```

Pinned git:

```toml
miruoffice-gpui = { git = "https://github.com/Samek86/MiruOffice", rev = "<commit>" }
```

`legacy` is a default feature of `miruoffice-gpui`. OOXML-only builds:

```toml
miruoffice-gpui = { path = "../miruoffice/crates/miruoffice-gpui", default-features = false }
```

Host code needs `gpui` with the same package rename Tetra already uses. The
standalone MiruOffice app is not required for embedding.

## API

One entry:

```rust
pub fn open_document(
    bytes: Vec<u8>,
    file_name: &str,
    cx: &mut impl AppContext,
) -> Result<Entity<OfficeView>, String>
```

- Format: extension (`Format::from_extension`) plus
  `miruoffice_core::sniff_container` (ZIP vs OLE).
- Caps: `MAX_FILE_BYTES` (100 MiB) before parse; `MAX_PART_BYTES` (32 MiB)
  passed into OOXML image extraction and `parse_xlsx`.
- Parse runs on the GPUI background executor. Parser panics are caught and
  become an error string.
- `Ok(entity)` means the view was created. Loading and parse errors paint
  inside `OfficeView`. `Err` is reserved for cap, format, magic, `.xlsb`,
  encryption, and disabled-legacy failures so the host can fall back.
- `OfficeView` owns `SheetView` / `PageView` / `SlideView`. Zoom, scroll,
  sheet tabs, and slide keys/clicks stay inside the entity.
- **Zoom rule (user instruction, repeated 2027-01-01):** Excel, PowerPoint,
  and Word must zoom in the preview pane, Quick Look, and the full
  "open in Tetra" window alike. **Ctrl+wheel up zooms in, Ctrl+wheel down
  zooms out** (GPUI delta is positive upward); pinch spread and Ctrl+= zoom
  in, pinch close and Ctrl+- zoom out, Ctrl+0 resets. All three views go
  through `crates/miruoffice-gpui/src/zoom.rs` — never reimplement the sign
  per view. A host that intercepts Ctrl+= / Ctrl+- / Ctrl+0 before the
  document (Quick Look) must forward them to `OfficeView::zoom_by_steps`;
  Ctrl+wheel and pinch must be let through to the entity, not swallowed.
- `SheetView`, `PageView`, and `SlideView` stay public.

Minimal host usage is in `crates/miruoffice-gpui/src/lib.rs` rustdoc and in
the README embedding section.

## Size delta

Linux x86_64, release GPUI binary that already links `gpui-pre` 0.3.14.
Measurement profile: `opt-level = "s"`, `lto = "fat"`, `codegen-units = 1`,
`panic = "abort"`, strip. Confirmed full-embed delta: **7,218,048 bytes**.

| Variant | Binary bytes | Delta vs baseline |
| --- | ---: | ---: |
| Baseline (empty GPUI window) | 14,188,376 | 0 |
| Full embed (OOXML + legacy) | 21,406,424 | 7,218,048 |
| OOXML only (`legacy` off) | 18,991,960 | 4,803,584 |
| XLSX only | 16,293,576 | 2,105,200 |
| DOCX only | 16,982,984 | 2,794,608 |
| PPTX only | 16,334,168 | 2,145,792 |
| Legacy only | 17,742,688 | 3,554,312 |

Budget is under 10 MB (10,485,760 bytes). 7,218,048 is under that budget.

Tetra release profile (`~/workspace/tetra-readme/Cargo.toml`): `lto = "fat"`,
`codegen-units = 1`, `opt-level = 3`, `strip = "debuginfo"`, panic unwind.
That profile was not remeasured; the size audit stopped at the Tetra-profile
baseline build.

## Format matrix

| Extension | Container | MiruOffice | Tetra today (`office_kind`) |
| --- | --- | --- | --- |
| `.docx`, `.docm` | ZIP | page stack | Word text preview |
| `.xlsx`, `.xlsm` | ZIP | sheet + tabs | grid preview |
| `.pptx`, `.pptm`, `.ppsx`, `.ppsm`, `.potx`, `.potm` | ZIP | slide view | text cards / thumbnail |
| `.doc`, `.dot` | OLE | page stack if `legacy` | kind icon only |
| `.xls`, `.xlt` | OLE | sheet + tabs if `legacy` | kind icon only |
| `.ppt`, `.pps`, `.pot` | OLE | slide view if `legacy` | kind icon only |
| `.xlsb` | ZIP | rejected | not in `office_kind` |
| `.dotx`, `.dotm` | ZIP | rejected (unknown extension) | Word text preview |
| `.xltx`, `.xltm` | ZIP | rejected (unknown extension) | grid preview |
| encrypted OOXML | OLE | rejected | password-protected error |

Macros are never executed.

## Known limitations, ranked

1. 3-D Excel charts render as 2-D (`xlsx-035`, MAD 41.55).
2. Date serials on a two-axis chart category axis (`xlsx-040`, MAD 34.30).
3. WMF/EMF pictures are grey placeholders (`docx-182`, `docx-032`, `docx-120`, `docx-151`).
4. Nested tables, frame wrap, and picture wrap miss Word layout (`docx-021`, `docx-062`, `docx-049`).
5. DrawingML gradients are banded; some shape clips stay rectangular (`pptx-009`, `pptx-039`).
6. GPUI 0.3.14 cannot rotate shaped glyphs; rotated text stays upright.
7. Image paint decodes PNG/JPEG/GIF only.
8. `.xlsb`, encrypted packages, `.dotx` / `.xltx` are not opened.
9. Legacy readers are experimental silurus projections, not a full Office 97–2003 implementation.
10. Conditional formatting beyond simple rules is incomplete (`xlsx-031`).
11. Japanese vertical text: Latin titles stack instead of rotating (`docx-007`).
12. Layout after parse runs on the UI thread because it needs the window text system.
13. Size numbers above use the size-audit profile, not Tetra `opt-level = 3`.

## Suggested preview integration points

Do not edit Tetra in this change. Suggested later work:

1. **Preview pane body.** In `crates/app/src/explorer/preview/pane.rs`, the
   `PreviewBody::Document` / `Workbook` / `Slides` arms currently call
   `office::document_body`, `office::sheet_grid`, and `office::slides_pane`.
   For a local file whose bytes are already loaded, construct `OfficeView`
   with `open_document` and place that entity in the pane.
2. **Quick Look stage.** In `preview/quick_look.rs`, Word/Excel/PowerPoint
   currently reuse the text/grid/card renderers (`document_at`, sheet bars,
   slide page keys). The same `OfficeView` entity can fill the card stage;
   sheet tabs and slide navigation are already internal.
3. **Load path.** `preview/load.rs` already treats `office_kind` as in-memory
   preview data. Keep reading bytes on the preview thread; call
   `open_document` on the UI thread with those bytes and the entry name.
4. **Fallback.** If `open_document` returns `Err` (encrypted, `.xlsb`,
   oversize, unknown extension), keep the current Arke text/grid/card preview
   or the kind icon.
5. **Legacy.** Tetra currently leaves `.doc` / `.xls` / `.ppt` as kind icons.
   Enabling MiruOffice `legacy` would add those previews at about 2.4 MB extra
   versus OOXML-only (4,803,584 vs 7,218,048).
6. **Templates.** Map `.dotx` / `.xltx` in Tetra only after MiruOffice's
   extension table grows, or pass a rewritten file name with `.docx` / `.xlsx`
   if the package is ordinary OOXML.
7. **Do not** keep a second office renderer in the same pane once
   `OfficeView` is shown; two layouts will fight for scroll and keys.
