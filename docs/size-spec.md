# Tetra embedding size audit (bounded task)

Repo: ~/workspace/miruoffice. Do NOT commit or push.
Assistant: grok2.0 grok-4.7 high only, never fast.

Question: if Tetra (already links gpui-pre 0.3.14) embeds MiruOffice,
how many bytes does its exe grow? Budget: under 10MB.

Method (throwaway crate under /tmp, deleted after; do not add to repo):
1. Baseline bin: gpui app opening an empty window (same gpui-pre
   =0.3.14 + platform features as miruoffice-app), release, opt-level=s,
   lto=fat, codegen-units=1, panic=abort, strip.
2. Full bin: same + depend on miruoffice-gpui, miruoffice-layout,
   miruoffice-core, xlsx/docx/pptx parsers, legacy-office-parser;
   reference SheetView/PageView/SlideView constructors and all parse
   entry points so nothing is dead-stripped (black_box results).
3. Variants: (a) no legacy, (b) xlsx only, (c) docx only, (d) pptx only,
   (e) legacy only. Same profile.
Report exact byte sizes and deltas vs baseline in a table.
Note: Tetra profile may differ (check ~/workspace/tetra-readme/Cargo.toml
release profile and state it; if Tetra uses opt-level 3, also build
baseline+full with Tetra's profile and report both).
PATH=$HOME/.cargo/bin:$PATH. Use a /tmp target dir, delete after.
Final message: table, method, profile notes, verdict vs 10MB budget,
which crate dominates (cargo bloat if available, else nm --size-sort
top symbols grouped by crate prefix).
