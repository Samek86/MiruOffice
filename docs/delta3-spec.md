# Fidelity delta batch 3 (bounded task)

Repo: ~/workspace/miruoffice main 561a45a. Do NOT commit or push.
Assistant: grok2.0 grok-4.7 high only, never fast.
Read docs/sweep-report.md remaining deltas.

Fix in priority order, capture + VIEW vs .win.pdf each:
1. Narrow-column overflow collision (Windows capture finding): left
   spill must clip exactly at occupied neighbour, never draw under/
   over its text; verify with generated sample like overflow.png.
2. DOCX frames/floating tables wrap (docx-049, 062, 043): body text
   wraps around frame/float rects, displaced paragraphs below float.
3. 3-D column/bar charts (xlsx-035, xlsx-018 s3): simple extrusion
   (depth offset, top/side faces darker) approximating Excel.
4. WMF/EMF placeholders (docx-182/032/120/151): at minimum extract
   embedded text records if easy; else keep placeholder, note.
5. CF expression evaluation gaps (xlsx-031): COUNTIFS etc. via the
   formula engine for conditional formatting rules.
Tests per fix where practical. cargo test layout+core, clippy/fmt
own crates. Captures in captures/ for Muse.
PATH=$HOME/.cargo/bin:$PATH, CARGO_TARGET_DIR=$HOME/workspace/miruoffice/target
Final message: per-item verdict, files, remaining, tests.
