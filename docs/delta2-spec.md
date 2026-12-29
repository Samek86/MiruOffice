# Fidelity delta batch 2 (bounded task)

Repo: ~/workspace/miruoffice. Read docs/sweep-report.md remaining
deltas. Do NOT commit or push. Assistant: grok2.0 grok-4.7 high only.

Fix in priority order, capture + VIEW vs .win.pdf each:
1. Date axis time scale (xlsx-018 s6/s7, xlsx-040): serial dates ->
   date labels with Excel tick interval (day/month/year), not serials.
2. Smooth gradients: replace banding with many thin bands or per-pixel
   rows so pptx-009/024/033 and shape gradients look continuous;
   radial likewise. Keep display-list size sane (<2000 cmds/chart).
3. DOCX nested tables (docx-021, docx-065 cell spacing): cell order,
   nested table width, cell spacing (tblCellSpacing).
4. DOCX frames/floating tables wrap (docx-049, docx-062, docx-043):
   body text wraps around frame rects like anchored pictures.
5. Table border conflicts (docx-040) + compound borders (docx-082):
   conflict resolution by weight/style priority, double/triple rules.
6. Histogram bin labels (xlsx-018 s9/s10): [lo, hi] labels.
Skip: 3-D charts, WMF/EMF, region maps (note only).

Tests per fix where practical. cargo test layout+core, clippy/fmt
own crates clean. Captures in captures/ for Muse.
PATH=$HOME/.cargo/bin:$PATH, CARGO_TARGET_DIR=$HOME/workspace/miruoffice/target
Final message: per-item verdict, files, remaining, tests.
