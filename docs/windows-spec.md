# Windows real-machine verification (bounded task)

Repo: ~/workspace/miruoffice (main 6b91749). Do NOT commit or push.
Assistant: grok2.0 grok-4.7 high only, never fast.

Home PC: muse-agent HTTP via ~/workspace/home-agent.sh <path> <json> [outfile]
(POST /run, /launch, /capture; token handled by script, never print it).
Check /run payload format by trying a harmless command first
(e.g. {"command":"echo hi"}); adapt to errors.

## Task
1. On home PC: clone or fetch https://github.com/Samek86/MiruOffice
   into C:\WORK\MiruOffice (ONE canonical folder; if exists, git pull).
   Set CARGO_TARGET_DIR=C:\WORK\CARGO_TARGET (shared cache rule).
2. cargo build -p miruoffice-app --release. Report exe size.
3. Generate sample files on the PC or copy corpus samples? Corpus is
   not in repo. Create small samples with PowerShell/python if present,
   else use capture mode on files already on PC if any office files
   exist in Documents (list names only). Prefer: write a tiny xlsx/docx
   via python if available; else report and capture empty-state window.
4. Launch miruoffice.exe with a sample, /capture screenshot, save PNG
   to ~/workspace/miruoffice/captures/windows-*.png, VIEW it: Japanese
   text with real Windows fonts, layout sane, no missing glyphs.
5. Clean up: close app, delete sample files created, report what was
   created/removed on home PC. Keep C:\WORK\MiruOffice clone.

## Final message
Build result + exe size, capture verdicts with file names, cleanup
report, limitations.
