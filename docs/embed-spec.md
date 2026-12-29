# Tetra embedding API + handoff (bounded task)

Repo: ~/workspace/miruoffice. Do NOT commit or push.
Assistant: grok2.0 grok-4.7 high only, never fast.
User confirmed Tetra embedding (size delta measured 7,218,048 bytes).

## 1. Unified embed API (miruoffice-gpui)
One entry a host (Tetra) calls:
- `pub fn open_document(bytes: Vec<u8>, file_name: &str, cx) -> Result<Entity<OfficeView>, String>`
  detecting format by extension + magic (core sniffing), parsing on
  background executor, showing loading/error states inside the view.
- OfficeView renders Sheet/Page/Slide internally; host only embeds
  the entity. Zoom/scroll/sheet tabs/slide nav internal.
- Feature flags: `legacy` default on; host can disable.
- Safety: enforce core caps (file/part sizes) before parse; parse
  errors -> error state, never panic (catch_unwind around parsers).
- Docs: lib.rs rustdoc with a minimal Tetra-style usage example.
Keep existing SheetView/PageView/SlideView public.

## 2. README update
English README: features, formats, embedding example, size numbers,
license + silurus attribution, status/limitations honest list.
Japanese README.ja.md + Korean README.ko.md same content.

## 3. Handoff doc docs/tetra-handoff.md
For Tetra room: dependency wiring (git/path, gpui-pre =0.3.14 match),
API, size delta table, format matrix, known limitations ranked,
suggested preview integration points (do not edit Tetra here).

## Verify
cargo test layout+core, clippy/fmt own crates, doc build
(cargo doc -p miruoffice-gpui --no-deps) clean-ish.
Final message: API surface, files, verification, limitations.
