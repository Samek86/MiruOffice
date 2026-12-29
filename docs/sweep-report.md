# Corpus full sweep report

Date: 2026-12-29. First page, sheet, or slide of every corpus file.
Captures: `captures/sweep/<format>-<name>.png`. Refs: first page of each
`.win.pdf`, rendered at 96 dpi into `captures/sweep/refs/`.
Nothing in this sweep was committed.

## Counts

| Format | Files | First-pass ok | Panic | Error | Timeout | After fixes ok | Win PDF refs |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| xlsx | 41 | 40 | 1 | 0 | 0 | 41 | 12 |
| docx | 191 | 191 | 0 | 0 | 0 | 191 | 191 |
| pptx | 41 | 41 | 0 | 0 | 0 | 41 | 41 |
| **Total** | **273** | **272** | **1** | **0** | **0** | **273** | **244** |

First pass: 273 files, 519.3 s, timeout 90 s per file.
After the panic fix, `xlsx-031-conditional-formatting-criteria.xlsx` captured.
After layout fixes, all 191 docx files were recaptured (191 ok, 288.1 s).
`pptx-016-custom-geometry.pptx` and `pptx-026-custom-geometry-text-rect.pptx`
were recaptured after the DrawingML `arcTo` fix.

29 xlsx files have no `.win.pdf`. Those captures were triaged from contact
sheets only.

Coarse mean absolute difference (MAD) vs ref, after recapture, 244 files:
median 5.12, mean 6.50. Capture pages are typically 596×842; refs are
794×1123. MAD is a ranking aid. Sparse pages can hide a large layout miss
(see `docx-007`, `docx-085`).

## Errors and panics

Clean errors: none. Timeouts: none.

Panic (fixed):

- `xlsx-031-conditional-formatting-criteria.xlsx`, exit 101.
  `attempt to multiply with overflow` in
  `miruoffice_layout::cf::parse_shifted_ref` (`cf.rs`).
  Conditional-formatting formula
  `COUNTIFS($B$7:$B$12,$B7,$D$7:$D$12,"<=10")>0` was split on `<=` inside
  the quoted string. The left atom started with letters `COUNTIFS`. An
  8-letter column parse overflowed `u32` before leftover `(` was rejected.

After the fix the file captures. Current panics: 0.

## GUI cross-sheet formulas

The interactive viewer previously passed `other_sheets: &[]` into layout.
`show_parsed_sheet` now parses sibling sheets with `parse_sibling_sheets`
and passes them as `other_sheets`, matching capture. Uncached cross-sheet
formulas can resolve in the viewer. Capture already parsed siblings, so
this change does not alter sweep PNGs.

## Fixes

1. **xlsx-031 panic.** `parse_shifted_ref` and both `parse_a1` helpers
   reject column letters longer than 3, use checked arithmetic, and cap
   columns at 16384. Regression:
   `corpus_conditional_formatting_criteria_does_not_panic`.

2. **DOCX page background colour.** Layout painted every page white.
   `Document.page_background` is now filled (theme tint included).
   `docx-091-background-theme-tint`: cyan page, MAD 1.81.
   Regression: `page_background_theme_tint_paints_cyan`.

3. **DOCX header/footer anchored drawings.** Header and footer stories
   painted text only. Page-relative anchors with `align=top/bottom` and
   `y=0` were treated as paragraph-relative. Header/footer drawings are
   painted; page-relative Y and align are applied.
   `docx-047-background-pictures`: cyan fill plus black top and foot
   bands, MAD 3.04 (was 117.43).
   `docx-084-header-footer-line-grid`: header H4 box present, MAD 2.31.
   `docx-175-drawing-lines`: header box `D. Pages in all: 1` now painted
   (ref says 2). MAD 3.64.
   Regression: `header_footer_page_bands_are_painted`.

4. **DOCX VML page gradient tiling.** Word tiles a repeating page brush
   (axial period 46.08 pt). Layout now repeats the gradient down the page.
   `docx-092-background-vml-gradient`: cyan/white bands present, MAD 14.41
   (was 46.64). Residual MAD is raster/size and band phase, not missing
   bands. Regression: `vml_page_gradient_repeats_down_the_page`.

5. **PPTX DrawingML `arcTo`.** The pen lies on the ellipse at `stAng`.
   Old code treated the pen as the centre, so the quarter ellipse left
   the field. Centre is now `pen - (wr·cos(st), hr·sin(st))`.
   `pptx-016-custom-geometry`: quarter ellipse matches the ref, MAD 2.57.
   `pptx-026-custom-geometry-text-rect`: close to the ref, MAD 5.72.
   Regression: `custom_geometry_arcto_quarter_ellipse_stays_in_field`.

6. **Cross-sheet formula draw test.**
   `cross_sheet_formula_values_are_drawn_when_siblings_are_passed`.

## Triage

Every capture was viewed on 24 contact sheets (12 thumbnails each):
4 xlsx, 16 docx, 4 pptx. Files whose names or thumbnails suggested layout
risk, plus high-MAD files, were opened at full size against the ref.

### Flagged files and verdicts

| File | MAD | Verdict |
| --- | ---: | --- |
| xlsx-035-three-d-charts | 41.55 | Broken. 3-D charts drawn as 2-D columns, bars, and pie. |
| xlsx-040-dates-on-two-axis-pairs | 34.30 | Broken axis labels. Category axis shows Excel serials (`45292`) instead of dates. Chart data otherwise present. |
| pptx-009-gradient-pattern-fills | 23.69 | Wrong fill quality. Linear and path gradients are banded; ref is smooth. Pattern fill is present. |
| docx-021-table-layout | 20.07 | Broken nested table. Inner 2×2 sits in document order; ref places `Inner 1`–`Inner 4` in a 2×2 to the right of the host cell text. Long-table notes wrap more tightly than the ref. |
| xlsx-027-shared-category-secondary-value | 19.61 | Chart present. Secondary axis, series labels, and plot placement differ from the ref. |
| docx-040-border-conflicts | 19.24 | Table content present. Thick cyan conflict edges are missing or thinner than the ref; Word’s resolved borders are not matched. |
| docx-157-paragraph-box-gaps | 18.91 | Shaded pairs present. Box fills are shorter, borders on C–E are missing, and gaps differ from the ref. |
| docx-182-wmf-records-from-emf | 18.15 | Missing content. Eight grey placeholders; ref draws the WMF/EMF records (cross, cyan squares, checker, pattern). |
| docx-062-anchor-line-cycle | 18.10 | Broken wrap. Picture is stretched; body text overlaps the frame. Ref wraps P000–P009 beside a square picture. |
| docx-052-inline-object-position | 17.70 | Broken inline rotation. The 90° picture stays landscape, so following lines do not move down as in the ref. 180° and flip rows are closer. |
| docx-032-metafile-clipping | 17.55 | Missing content. Nine grey placeholders; ref draws clipped cyan EMF figures. |
| docx-049-frames-floating-table | 17.33 | Broken wrap. Frames do not sit beside body text; “Postal code” labels spill into the left margin; F4 cyan frame is a full-width bar. |
| docx-065-cell-spacing | 17.29 | Cell spacing gaps missing (tables look collapsed). Nested table D overflows left. More of table F fits on page 1 than in the ref. |
| xlsx-020-line-secondary-category-axis | 17.10 | Chart present. Secondary category axis labels and trendline placement differ from the ref. |
| pptx-039-picture-stretch-outline | 16.86 | Picture stretch mostly present. Ellipse clip draws as a rectangle; triangle and roundRect outlines stay rectangular; bevel dots missing. |
| docx-043-floating-placement | 16.62 | Cyan floats present. Wrap, cell-anchor, and two-column offset differ from the ref. |
| docx-019-mixed-columns | 16.27 | Two-column body present. Full-width table text wraps earlier than the ref; later paragraphs shift. |
| pptx-033-gradient-lines-paths | 15.23 | Gradients banded. Path circle is a rectangle. Line gradients and spacing samples differ from the ref. |
| docx-048-group-geometry | 15.08 | Cards present. Group child triangle is a rectangle. Page-wide band in the table cell is missing. |
| xlsx-034-automatic-chart-titles | 14.92 | Chart present. Title/legend/axis layout differs from the ref. |
| pptx-027-area-column-line-chart | 14.77 | Chart present. Series geometry and axes differ from the ref. |
| docx-092-background-vml-gradient | 14.41 | Fixed enough to show repeating bands. Residual MAD from raster size and band phase. |
| docx-082-compound-borders | 13.20 | Missing content. Double/triple paragraph rules from the ref are absent. |
| docx-007-vertical-japanese | 3.71 | Broken despite low MAD. Latin “Vertical writing” is stacked letters; Japanese body is upright columns. Ref rotates the Latin title and keeps ruby/tate-chu-yoko. |
| docx-085-cell-float-taller-than-page | 4.55 | Missing content despite low MAD. 10-line float and cyan box absent; table row stays one line. |
| docx-175-drawing-lines | 3.64 | Header page box now painted (`1` vs ref `2`). Cyan group fills in B still missing. |
| docx-120-wmf-default-charset | 6.44 | Grey WMF placeholders; ref shows `α+β=γ` / `a+b=g`. |
| docx-151-metafile-text-advances | 7.41 | Grey metafile placeholders on the contact sheet. |
| xlsx-031-conditional-formatting-criteria | — | Captures after the panic fix. Most CF highlights still missing (`COUNTIFS`/`SUMIFS`/`MAXIFS`/`IFS`/`OR`/`COUNTIF`). R6 shows one cyan cell. No Win PDF. |
| xlsx-006, xlsx-021 | — | CF present on contact sheets for simpler rules. No Win PDF. |
| docx-010-pictures | — | Empty picture boxes match the ref. |
| docx-060-book-fold, docx-061-two-pages-per-sheet | — | Sparse first page matches the ref. |
| docx-086-story-breaks, docx-087-tables-no-rows | — | Close to the ref. |
| xlsx-019-zoom-connectors-line-ends | — | Full size looks intact. No Win PDF. |
| xlsx-033-conditional-icons-hidden-values | — | Icons present. No Win PDF. |
| pptx-016-custom-geometry | 2.57 | Fixed. Quarter ellipse matches the ref. |
| pptx-026-custom-geometry-text-rect | 5.72 | Close to the ref after the arc/path work. |
| pptx-035-smartart-lines | — | Close to the ref. |
| docx-047-background-pictures | 3.04 | Fixed. Cyan page and black bands match the ref. |
| docx-091-background-theme-tint | 1.81 | Fixed. Cyan page matches the ref. |
| docx-084-header-footer-line-grid | 2.31 | Header box present. |

Other contact-sheet pages looked structurally intact at thumbnail size:
titles, tables, and body text were present. They were not opened at full
size unless MAD or the name suggested layout risk.

## Remaining deltas, ranked

Ranked by visual severity first, then MAD. MAD alone under-ranks sparse
pages.

1. xlsx-035-three-d-charts — 3-D charts drawn as 2-D (MAD 41.55).
2. xlsx-040-dates-on-two-axis-pairs — date serials on the category axis (34.30).
3. pptx-009-gradient-pattern-fills — banded gradients (23.69). Same class: pptx-024 (13.82), pptx-033 (15.23).
4. docx-021-table-layout — nested table cell order (20.07).
5. docx-182 / docx-032 / docx-120 / docx-151 — WMF/EMF drawn as grey placeholders (18.15 / 17.55 / 6.44 / 7.41).
6. docx-062-anchor-line-cycle — picture wrap and overlap (18.10).
7. docx-052-inline-object-position — 90° inline picture line box (17.70).
8. docx-049-frames-floating-table — frame wrap (17.33).
9. docx-065-cell-spacing — missing cell spacing, nested overflow (17.29).
10. xlsx-027 / xlsx-020 — secondary axes and chart labels (19.61 / 17.10).
11. docx-040-border-conflicts — unresolved thick conflict borders (19.24).
12. docx-157-paragraph-box-gaps — paragraph box fill height and borders (18.91).
13. pptx-039-picture-stretch-outline — ellipse/triangle/roundRect clips and bevel (16.86).
14. docx-048-group-geometry — group triangle and page-wide cell band (15.08).
15. docx-043-floating-placement — wrap and offsets (16.62).
16. docx-082-compound-borders — missing double/triple rules (13.20).
17. docx-007-vertical-japanese — Latin vertical title stacked, not rotated (MAD 3.71).
18. docx-085-cell-float-taller-than-page — missing 10-line float and cyan box (MAD 4.55).
19. xlsx-031-conditional-formatting-criteria — CF expressions still unevaluated.
20. docx-175-drawing-lines — cyan group fills missing; `NUMPAGES` shows 1 vs ref 2 (MAD 3.64).
21. docx-092-background-vml-gradient — bands present; residual phase/raster delta (14.41).

## Verify

- `cargo test -p miruoffice-layout -p miruoffice-core`: miruoffice-core 3 passed; miruoffice-layout 76 passed.
- `cargo fmt -p miruoffice-core -p miruoffice-layout -p miruoffice-gpui -p miruoffice-app -- --check`: clean.
- `cargo clippy -p miruoffice-core -p miruoffice-layout -p miruoffice-gpui -p miruoffice-app --all-targets --no-deps -- -D warnings`: clean.

## Limitations

- Sweep is first page/sheet/slide only.
- 29 xlsx files have no `.win.pdf`.
- Capture raster size differs from the 96 dpi PDF refs, so MAD mixes layout error with resampling.
- Contact-sheet triage cannot inspect every glyph. Full-size review covered flagged and high-MAD files.
- Conditional formatting still uses a naive expression matcher.
- WMF/EMF painting, 3-D charts, nested-table layout, and frame wrap were outside this fix batch.
- Interactive GUI cross-sheet formulas were not exercised in a live window; capture already passed sibling sheets.
