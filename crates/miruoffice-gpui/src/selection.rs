//! Text selection over a [`DisplayList`]: hit-testing mouse positions
//! against text runs, extracting the selected text, and painting the
//! highlight. Shared by the page, sheet, and slide views.
//!
//! A selection is a pair of positions in display-list order (page, then
//! command index, then byte offset inside the run). Layout emits runs in
//! reading order, so a range in that order is what the user dragged over.

use gpui::{Bounds, Pixels, Window, fill, point, px, size};
use miruoffice_core::{DisplayList, DrawCmd, TextRun};

use crate::measure::text_run_styled;

/// One end of a selection: a byte offset inside one text run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextPos {
    pub page: usize,
    pub cmd: usize,
    pub offset: usize,
}

/// A dragged text selection. `anchor` is where the drag started, `head`
/// follows the mouse; either may come first in reading order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: TextPos,
    pub head: TextPos,
}

impl Selection {
    pub fn ordered(&self) -> (TextPos, TextPos) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// Selection covering every text run in the document.
    pub fn all(list: &DisplayList) -> Option<Selection> {
        let mut first = None;
        let mut last = None;
        for (page, p) in list.pages.iter().enumerate() {
            for (cmd, c) in p.commands.iter().enumerate() {
                if let DrawCmd::Text(run) = c
                    && !run.text.is_empty()
                {
                    first.get_or_insert(TextPos {
                        page,
                        cmd,
                        offset: 0,
                    });
                    last = Some(TextPos {
                        page,
                        cmd,
                        offset: run.text.len(),
                    });
                }
            }
        }
        Some(Selection {
            anchor: first?,
            head: last?,
        })
    }

    /// The selected text. Runs on a new baseline (or a new page) start a
    /// new line; runs on the same line separated by a visible gap get a
    /// space, or a tab when `tab_separated` (spreadsheet cells, so the
    /// copy pastes back into a grid).
    pub fn text(&self, list: &DisplayList, tab_separated: bool) -> String {
        let (start, end) = self.ordered();
        let mut out = String::new();
        let mut prev: Option<(usize, f32, f32, f32)> = None; // page, baseline, right edge, font size
        for (page, p) in list.pages.iter().enumerate() {
            if page < start.page || page > end.page {
                continue;
            }
            for (cmd, c) in p.commands.iter().enumerate() {
                let DrawCmd::Text(run) = c else { continue };
                let pos = TextPos {
                    page,
                    cmd,
                    offset: 0,
                };
                if pos < start && !(page == start.page && cmd == start.cmd) {
                    continue;
                }
                if page == end.page && cmd > end.cmd {
                    break;
                }
                let from = if page == start.page && cmd == start.cmd {
                    floor_boundary(&run.text, start.offset)
                } else {
                    0
                };
                let to = if page == end.page && cmd == end.cmd {
                    floor_boundary(&run.text, end.offset)
                } else {
                    run.text.len()
                };
                if from >= to {
                    continue;
                }
                let piece = &run.text[from..to];
                if let Some((prev_page, prev_baseline, prev_right, prev_font)) = prev {
                    let line_break = page != prev_page
                        || (run.origin.y - prev_baseline).abs()
                            > prev_font.max(run.font_size) * 0.6;
                    if line_break {
                        out.push('\n');
                    } else if !out.ends_with([' ', '\t', '\n'])
                        && !piece.starts_with([' ', '\t'])
                        && run.origin.x - prev_right > run.font_size * 0.3
                    {
                        out.push(if tab_separated { '\t' } else { ' ' });
                    }
                }
                if tab_separated {
                    out.push_str(&piece.replace(['\n', '\r'], " "));
                } else {
                    out.push_str(piece);
                }
                prev = Some((
                    page,
                    run.origin.y,
                    run.origin.x + estimated_width(&run.text[..to], run.font_size),
                    run.font_size,
                ));
            }
        }
        out.trim_end().to_string()
    }
}

fn floor_boundary(text: &str, mut offset: usize) -> usize {
    offset = offset.min(text.len());
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

/// Rough advance width without shaping: full-width glyphs take an em,
/// others about half. Only used to decide whether two runs on a line
/// need a separator between them when copied.
fn estimated_width(text: &str, font_size: f32) -> f32 {
    text.chars()
        .map(|ch| {
            if ('\u{1100}'..='\u{11ff}').contains(&ch)
                || ('\u{2e80}'..='\u{9fff}').contains(&ch)
                || ('\u{ac00}'..='\u{d7a3}').contains(&ch)
                || ('\u{f900}'..='\u{faff}').contains(&ch)
                || ('\u{fe30}'..='\u{fe6f}').contains(&ch)
                || ('\u{ff00}'..='\u{ff60}').contains(&ch)
            {
                font_size
            } else {
                font_size * 0.52
            }
        })
        .sum()
}

fn run_at(list: &DisplayList, pos: TextPos) -> Option<&TextRun> {
    match list.pages.get(pos.page)?.commands.get(pos.cmd)? {
        DrawCmd::Text(run) => Some(run),
        _ => None,
    }
}

/// Word selection for a double click: expand `pos` to the surrounding
/// word (alphanumeric run) inside its text run.
pub fn word_selection(list: &DisplayList, pos: TextPos) -> Selection {
    let Some(run) = run_at(list, pos) else {
        return Selection {
            anchor: pos,
            head: pos,
        };
    };
    let text = &run.text;
    let at = floor_boundary(text, pos.offset.min(text.len().saturating_sub(1)));
    let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
    let mut start = at;
    while start > 0 {
        let prev = text[..start].chars().next_back().unwrap();
        if !is_word(prev) {
            break;
        }
        start -= prev.len_utf8();
    }
    let mut end = at;
    while end < text.len() {
        let next = text[end..].chars().next().unwrap();
        if !is_word(next) {
            break;
        }
        end += next.len_utf8();
    }
    if start == end {
        // Clicked on punctuation/space: select that one character.
        end = (at + text[at..].chars().next().map_or(0, char::len_utf8)).min(text.len());
        start = at;
    }
    Selection {
        anchor: TextPos {
            offset: start,
            ..pos
        },
        head: TextPos { offset: end, ..pos },
    }
}

/// Whole-run selection for a triple click.
pub fn run_selection(list: &DisplayList, pos: TextPos) -> Selection {
    let len = run_at(list, pos).map_or(0, |run| run.text.len());
    Selection {
        anchor: TextPos { offset: 0, ..pos },
        head: TextPos { offset: len, ..pos },
    }
}

/// Nearest text position to a point in page coordinates on `page`.
/// Shaping runs only for the candidates on the closest baseline, so a
/// sheet with thousands of cells stays cheap while dragging.
pub fn hit_test(
    list: &DisplayList,
    page: usize,
    x: f32,
    y: f32,
    window: &Window,
) -> Option<TextPos> {
    let page_data = list.pages.get(page)?;
    let mut best_dy = f32::INFINITY;
    for cmd in &page_data.commands {
        let DrawCmd::Text(run) = cmd else { continue };
        if run.text.is_empty() || run.rotation_deg.abs() >= 0.05 {
            continue;
        }
        let top = run.origin.y - run.font_size;
        let bottom = run.origin.y + run.font_size * 0.35;
        let dy = if y < top {
            top - y
        } else if y > bottom {
            y - bottom
        } else {
            0.0
        };
        best_dy = best_dy.min(dy);
    }
    if !best_dy.is_finite() {
        return None;
    }
    let mut best: Option<(f32, TextPos)> = None;
    for (cmd, c) in page_data.commands.iter().enumerate() {
        let DrawCmd::Text(run) = c else { continue };
        if run.text.is_empty() || run.rotation_deg.abs() >= 0.05 {
            continue;
        }
        let top = run.origin.y - run.font_size;
        let bottom = run.origin.y + run.font_size * 0.35;
        let dy = if y < top {
            top - y
        } else if y > bottom {
            y - bottom
        } else {
            0.0
        };
        if dy > best_dy + 2.0 {
            continue;
        }
        let shaped = shape(run, run.text.len(), run.font_size, window);
        let width = shaped.width().as_f32();
        let dx = if x < run.origin.x {
            run.origin.x - x
        } else if x > run.origin.x + width {
            x - (run.origin.x + width)
        } else {
            0.0
        };
        let score = dy * 4.0 + dx;
        if best.is_none_or(|(s, _)| score < s) {
            let local = (x - run.origin.x).clamp(0.0, width);
            let offset = floor_boundary(
                &run.text,
                shaped.closest_index_for_x(px(local)).min(run.text.len()),
            );
            best = Some((score, TextPos { page, cmd, offset }));
        }
    }
    best.map(|(_, pos)| pos)
}

fn shape(run: &TextRun, len: usize, font_size: f32, window: &Window) -> gpui::ShapedLine {
    let text = run.text.replace('\n', " ");
    let gpui_run = text_run_styled(
        len.min(text.len()),
        &run.font_family,
        run.bold,
        run.italic,
        gpui::black(),
        false,
    );
    window
        .text_system()
        .shape_line(text.into(), px(font_size.max(1.0)), &[gpui_run], None)
}

fn shaped_width(run: &TextRun, text: &str, font_size: f32, window: &Window) -> (f32, f32) {
    if text.is_empty() {
        return (0.0, font_size * 0.8);
    }
    let replaced = text.replace('\n', " ");
    let gpui_run = text_run_styled(
        replaced.len(),
        &run.font_family,
        run.bold,
        run.italic,
        gpui::black(),
        false,
    );
    let shaped =
        window
            .text_system()
            .shape_line(replaced.into(), px(font_size.max(1.0)), &[gpui_run], None);
    (shaped.width().as_f32(), shaped.ascent.as_f32())
}

/// Paint the highlight for the part of `selection` on `page`.
/// `origin` is the screen position of the page's (0, 0) point and
/// `zoom` maps page points to screen pixels.
pub fn paint_selection(
    list: &DisplayList,
    selection: Selection,
    page: usize,
    origin: (f32, f32),
    zoom: f32,
    window: &mut Window,
) {
    let (start, end) = selection.ordered();
    if page < start.page || page > end.page {
        return;
    }
    let Some(page_data) = list.pages.get(page) else {
        return;
    };
    let color = gpui::rgba(0x2f7cf659);
    for (cmd, c) in page_data.commands.iter().enumerate() {
        let DrawCmd::Text(run) = c else { continue };
        if run.rotation_deg.abs() >= 0.05 {
            continue;
        }
        if page == start.page && cmd < start.cmd {
            continue;
        }
        if page == end.page && cmd > end.cmd {
            break;
        }
        let from = if page == start.page && cmd == start.cmd {
            floor_boundary(&run.text, start.offset)
        } else {
            0
        };
        let to = if page == end.page && cmd == end.cmd {
            floor_boundary(&run.text, end.offset)
        } else {
            run.text.len()
        };
        if from >= to {
            continue;
        }
        let font_px = (run.font_size * zoom).max(1.0);
        let (prefix_w, _) = shaped_width(run, &run.text[..from], font_px, window);
        let (segment_w, _) = shaped_width(run, &run.text[from..to], font_px, window);
        let bounds: Bounds<Pixels> = Bounds {
            origin: point(
                px(origin.0 + run.origin.x * zoom + prefix_w),
                px(origin.1 + run.origin.y * zoom - font_px * 0.85),
            ),
            size: size(px(segment_w.max(2.0)), px(font_px * 1.15)),
        };
        window.paint_quad(fill(bounds, color));
    }
}

/// Handle a copy / select-all / clear keystroke. Returns true when the
/// key was consumed. `tab_separated` matches [`Selection::text`].
pub fn handle_key(
    selection: &mut Option<Selection>,
    list: &DisplayList,
    tab_separated: bool,
    key: &str,
    control: bool,
    cx: &mut gpui::App,
) -> bool {
    if key == "escape" {
        let had = selection.take().is_some();
        return had;
    }
    if !control {
        return false;
    }
    match key {
        "c" => {
            if let Some(sel) = selection
                && !sel.is_empty()
            {
                let text = sel.text(list, tab_separated);
                if !text.is_empty() {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                }
            }
            true
        }
        "a" => {
            *selection = Selection::all(list);
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use miruoffice_core::{Color, DocumentKind, Page, Point};

    fn run(text: &str, x: f32, y: f32) -> DrawCmd {
        DrawCmd::Text(TextRun {
            text: text.to_string(),
            origin: Point { x, y },
            font_family: "Test".to_string(),
            font_size: 12.0,
            bold: false,
            italic: false,
            color: Color::BLACK,
            underline: false,
            rotation_deg: 0.0,
        })
    }

    fn list() -> DisplayList {
        DisplayList {
            kind: DocumentKind::Word,
            pages: vec![Page {
                width: 600.0,
                height: 800.0,
                commands: vec![
                    run("Hello", 50.0, 100.0),
                    run("world", 95.0, 100.0),
                    run("Second line", 50.0, 120.0),
                    run("Cell", 300.0, 120.0),
                ],
            }],
        }
    }

    #[test]
    fn extract_joins_lines_and_gaps() {
        let list = list();
        let sel = Selection::all(&list).unwrap();
        assert_eq!(sel.text(&list, false), "Hello world\nSecond line Cell");
        assert_eq!(sel.text(&list, true), "Hello\tworld\nSecond line\tCell");
    }

    #[test]
    fn extract_partial_and_reversed() {
        let list = list();
        let sel = Selection {
            anchor: TextPos {
                page: 0,
                cmd: 1,
                offset: 3,
            },
            head: TextPos {
                page: 0,
                cmd: 0,
                offset: 2,
            },
        };
        assert_eq!(sel.text(&list, false), "llo wor");
    }

    #[test]
    fn word_selection_expands() {
        let list = list();
        let sel = word_selection(
            &list,
            TextPos {
                page: 0,
                cmd: 2,
                offset: 8,
            },
        );
        assert_eq!(sel.text(&list, false), "line");
    }
}
