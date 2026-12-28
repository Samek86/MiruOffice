# MiruOffice

A Microsoft Office viewer written in Rust, rendered with GPUI.

MiruOffice opens Word, Excel and PowerPoint documents — including the legacy
`.doc`, `.xls` and `.ppt` formats — as a read-only viewer first. It is built
to be embedded: the parser, layout and GPUI rendering layers are separate
crates, so a host application can take only the viewer and stay within a
small size budget (the embedding target is under 10 MB of added binary size).

The name comes from the Japanese 見る (*miru*, "to see").

## Status

Early development. The workspace currently contains the core document model
and display list. Parsers are being ported from
[office-open-xml-viewer](https://github.com/yukiyokotani/office-open-xml-viewer)
(MIT) after a source audit; the renderer is an original GPUI implementation
informed by that project's Canvas renderer. See
[docs/design.md](docs/design.md) for the architecture and roadmap, and
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for borrowed code and
licenses.

## Design goals

- Read-only viewing first; editing is out of scope until viewing is faithful.
- `.docx` / `.xlsx` / `.pptx` plus legacy `.doc` / `.xls` / `.ppt`, and the
  macro-enabled variants (`.docm` / `.xlsm` / `.pptm`) opened without running
  macros.
- Layout fidelity measured against Microsoft Office output, not eyeballed.
- System fonts only; no embedded font packs, no bundled office engine.
- Hard caps on file size, decompressed parts and element counts, so a crafted
  document degrades to a truncated preview instead of unbounded memory or time.

## License

AGPL-3.0-only. Borrowed third-party code keeps its own license; see
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
