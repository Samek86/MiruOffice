# Chart engine + DOCX columns spec (bounded task)

Repo: ~/workspace/miruoffice. Do NOT commit or push.
Assistant: grok2.0 grok-4.7 high only, never fast.
Reference: upstream-silurus chart renderers (MIT, noticed; attribution
comments where logic is ported).

## 1. Charts (miruoffice-layout, shared by xlsx + pptx + docx)
Replace placeholder/bars-only rendering with a real chart layout:
- Types: column, bar, line, area, scatter, pie, doughnut, combo
  (bar+line), stacked / percent-stacked variants.
- Axes: value axis nice ticks + labels (number format), category axis
  labels (rotate when crowded), secondary value axis, axis titles,
  gridlines major/minor, log scale if model carries.
- Series: fills from theme/accent palette order, markers, data labels
  (value/category/percent where model asks), smooth line approx,
  trendline approx if model carries, error bars skip (note).
- Legend position, chart title, plot area layout, gap width/overlap.
Use whatever the xlsx/pptx models already parse; list model gaps.
Corpus: xlsx-009,016,017,018,020,027,028 chart files + pptx-010.
Capture each, VIEW, compare .win.pdf, fix largest deltas, verdicts.

## 2. DOCX multi-column
Section columns: equal + unequal widths, column gap, column break,
balancing on last page/continuous section end approx, separator line.
Corpus docx-004,005,006 capture + verdict vs .win.pdf.

## Verify
cargo test layout+core (add chart tick/stacked/pie tests, column flow
test), clippy/fmt own crates. Captures gitignored, delete after? No:
leave captures/ for Muse review; Muse cleans.
PATH=$HOME/.cargo/bin:$PATH, CARGO_TARGET_DIR=$HOME/workspace/miruoffice/target

## Final message
Files, model gaps, per-file verdicts, fixes, remaining deltas ranked,
test/clippy/fmt, limitations.
