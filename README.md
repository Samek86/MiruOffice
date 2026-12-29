# MiruOffice

A read-only Microsoft Office viewer written in Rust and painted with GPUI.

MiruOffice opens Word, Excel, and PowerPoint documents, including the legacy
`.doc`, `.xls`, and `.ppt` formats. The parser, layout, and GPUI layers are
separate crates. A host such as Tetra can embed the viewer through one GPUI
entity and stay inside a 10 MB added-binary budget.

The name comes from the Japanese 見る (*miru*, "to see").

## Features

- Read-only viewing of `.docx`, `.xlsx`, `.pptx`, and the macro-enabled
  `.docm` / `.xlsm` / `.pptm` variants. Macros are never executed.
- Legacy `.doc`, `.xls`, and `.ppt` (and `.dot` / `.xlt` / `.pot`) through the
  optional `legacy` feature, which is on by default.
- Layout, display list, and GPUI paint. Zoom, scroll, Excel sheet tabs, and
  PowerPoint slide navigation live inside the embedded view.
- System fonts only. No bundled office engine and no font packs.
- Hard caps on file size and decompressed part size. A crafted document
  becomes a truncated preview or a clean error.

## Formats

| Format | Extensions | Surface |
| --- | --- | --- |
| Word OOXML | `.docx`, `.docm` | page stack |
| Excel OOXML | `.xlsx`, `.xlsm` | sheet grid and tabs |
| PowerPoint OOXML | `.pptx`, `.pptm`, `.ppsx`, `.ppsm`, `.potx`, `.potm` | slide view |
| Word 97–2003 | `.doc`, `.dot` | page stack (`legacy`) |
| Excel 97–2003 | `.xls`, `.xlt` | sheet grid and tabs (`legacy`) |
| PowerPoint 97–2003 | `.ppt`, `.pps`, `.pot` | slide view (`legacy`) |

`.xlsb` is recognized and rejected. Password-protected packages (OLE wrapping
around OOXML) are rejected. `.dotx`, `.dotm`, `.xltx`, and `.xltm` are not in
the current extension table.

## Embedding

Link `miruoffice-gpui` and pin the same `gpui-pre` snapshot the host already
uses (`=0.3.14`). The host embeds one entity:

```rust,no_run
use gpui::{prelude::*, Context, IntoElement, ParentElement, Render, Styled, Window, div};
use miruoffice_gpui::open_document;

struct Preview {
    office: gpui::Entity<miruoffice_gpui::OfficeView>,
}

impl Preview {
    fn open(bytes: Vec<u8>, name: &str, cx: &mut Context<Self>) -> Result<Self, String> {
        Ok(Self {
            office: open_document(bytes, name, cx)?,
        })
    }
}

impl Render for Preview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.office.clone())
    }
}
```

`open_document` detects the format from the extension and container magic,
enforces the core size caps, parses on the background executor, and shows
loading or error text inside the view. `SheetView`, `PageView`, and
`SlideView` remain public for hosts that already own a display list.

Disable legacy readers with `default-features = false`.

## Size

Measured on Linux x86_64 as the added size of a release GPUI binary that
already links `gpui-pre` 0.3.14. Profile: `opt-level = "s"`, `lto = "fat"`,
`codegen-units = 1`, `panic = "abort"`, strip. Budget: under 10 MB
(10,485,760 bytes).

| Variant | Binary bytes | Delta vs empty GPUI window |
| --- | ---: | ---: |
| Baseline (empty GPUI window) | 14,188,376 | 0 |
| Full embed (OOXML + legacy) | 21,406,424 | 7,218,048 |
| OOXML only (`legacy` off) | 18,991,960 | 4,803,584 |
| XLSX only | 16,293,576 | 2,105,200 |
| DOCX only | 16,982,984 | 2,794,608 |
| PPTX only | 16,334,168 | 2,145,792 |
| Legacy only | 17,742,688 | 3,554,312 |

The confirmed full-embed delta is **7,218,048 bytes** (about 6.9 MB), under
the 10 MB budget. Tetra's own release profile uses `opt-level = 3` and
`strip = "debuginfo"`; those sizes were not remeasured here.

## Status and limitations

Early development. Fidelity is measured against Microsoft Office output.
The first-page corpus sweep of 273 OOXML files completed without remaining
panics; visual gaps remain.

Known limitations, ranked by how often they break a preview:

1. 3-D Excel charts are drawn as 2-D columns, bars, or pies.
2. WMF/EMF pictures become grey placeholders.
3. Nested tables, floating frames, and some picture wraps do not match Word.
4. DrawingML gradients are banded; some clips and group shapes stay rectangular.
5. GPUI 0.3.14 cannot rotate shaped text, so rotated runs stay upright.
6. Image decode covers PNG, JPEG, and GIF. Other encodings paint a placeholder.
7. `.xlsb`, encrypted packages, and `.dotx` / `.xltx` templates are not opened.
8. Legacy `.doc` / `.xls` / `.ppt` readers are experimental projections.
9. Conditional formatting expressions beyond simple rules are incomplete.
10. Japanese vertical text is incomplete: Latin titles stack instead of rotating.
11. Editing, macros, and print layout beyond the viewer surface are out of scope.

See [docs/design.md](docs/design.md) for architecture,
[docs/tetra-handoff.md](docs/tetra-handoff.md) for Tetra wiring, and
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for borrowed code.

## License

AGPL-3.0-only.

Parser crates are imported from
[office-open-xml-viewer](https://github.com/yukiyokotani/office-open-xml-viewer)
by silurus (Yuki Yokotani), MIT, commit
`e68412edb3e58dc0422136a2fcc03f864507d3bf`. Layout follows that project's
Canvas renderer. Borrowed third-party code keeps its own license; see
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
