use miruoffice_core::{Color, DrawCmd, FontSpec, Point, Rect, TextRun};
use xlsx_model::{CellValue, Run, SharedString};

use crate::color::parse_color;
use crate::measure::TextMeasurer;

#[derive(Clone)]
pub struct LaidOutLine {
    pub runs: Vec<StyledRun>,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone)]
pub struct StyledRun {
    pub text: String,
    pub font: FontSpec,
    pub color: Color,
    pub underline: bool,
}

pub fn cell_display_text(
    value: &CellValue,
    shared: &[SharedString],
    show_zeros: bool,
) -> (String, Option<Vec<Run>>) {
    cell_display_text_formatted(value, shared, show_zeros, None, 0, false)
}

/// Same as [`cell_display_text`], applying an Excel number format when present.
pub fn cell_display_text_formatted(
    value: &CellValue,
    shared: &[SharedString],
    show_zeros: bool,
    format_code: Option<&str>,
    num_fmt_id: u32,
    date1904: bool,
) -> (String, Option<Vec<Run>>) {
    let code = crate::numfmt::resolve_format_code(num_fmt_id, format_code);
    match value {
        CellValue::Empty => (String::new(), None),
        CellValue::Text { text, runs, .. } => {
            (crate::numfmt::format_text(text, &code), runs.clone())
        }
        CellValue::Number { number } => {
            if !show_zeros && *number == 0.0 {
                (String::new(), None)
            } else {
                (crate::numfmt::format_number(*number, &code, date1904), None)
            }
        }
        CellValue::Bool { bool } => {
            let text = if *bool { "TRUE" } else { "FALSE" };
            (crate::numfmt::format_text(text, &code), None)
        }
        CellValue::Error { error } => (error.clone(), None),
        CellValue::Shared { si } => shared
            .get(*si)
            .map(|s| (crate::numfmt::format_text(&s.text, &code), s.runs.clone()))
            .unwrap_or_default(),
    }
}

pub fn format_general(number: f64) -> String {
    if !number.is_finite() {
        return number.to_string();
    }
    if number == 0.0 {
        return "0".to_string();
    }
    if number.fract() == 0.0 && number.abs() < 1e15 {
        return format!("{}", number as i64);
    }
    let mut s = format!("{number:.10}");
    while s.contains('.') && s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    s
}

pub fn wrap_runs(
    runs: &[StyledRun],
    max_width: f32,
    wrap: bool,
    measurer: &dyn TextMeasurer,
) -> Vec<LaidOutLine> {
    if runs.is_empty() {
        return Vec::new();
    }
    if !wrap {
        let mut line = LaidOutLine {
            runs: Vec::new(),
            width: 0.0,
            height: 0.0,
        };
        for run in runs {
            for (i, part) in run.text.split('\n').enumerate() {
                if i > 0 {
                    // Unwrapped SpreadsheetML still keeps explicit breaks as
                    // separate visual lines only when wrap is on; join otherwise.
                    line.runs.push(StyledRun {
                        text: " ".to_string(),
                        font: run.font.clone(),
                        color: run.color,
                        underline: run.underline,
                    });
                }
                if !part.is_empty() {
                    line.runs.push(StyledRun {
                        text: part.to_string(),
                        font: run.font.clone(),
                        color: run.color,
                        underline: run.underline,
                    });
                }
            }
        }
        line.width = line_width(&line.runs, measurer);
        line.height = line_height(&line.runs);
        return vec![line];
    }

    let mut lines = Vec::new();
    let mut current = empty_line();
    for run in runs {
        let paragraphs: Vec<&str> = run.text.split('\n').collect();
        for (pi, para) in paragraphs.iter().enumerate() {
            if pi > 0 {
                finish_line(&mut lines, &mut current, measurer);
            }
            wrap_paragraph(para, run, max_width, measurer, &mut lines, &mut current);
        }
    }
    if !current.runs.is_empty() || lines.is_empty() {
        finish_line(&mut lines, &mut current, measurer);
    }
    lines
}

fn wrap_paragraph(
    para: &str,
    run: &StyledRun,
    max_width: f32,
    measurer: &dyn TextMeasurer,
    lines: &mut Vec<LaidOutLine>,
    current: &mut LaidOutLine,
) {
    if para.is_empty() {
        return;
    }
    let mut word = String::new();
    for ch in para.chars() {
        if ch == ' ' {
            flush_word(&mut word, run, max_width, measurer, lines, current);
            push_chunk(" ", run, max_width, measurer, lines, current);
        } else {
            word.push(ch);
        }
    }
    flush_word(&mut word, run, max_width, measurer, lines, current);
}

fn flush_word(
    word: &mut String,
    run: &StyledRun,
    max_width: f32,
    measurer: &dyn TextMeasurer,
    lines: &mut Vec<LaidOutLine>,
    current: &mut LaidOutLine,
) {
    if word.is_empty() {
        return;
    }
    push_chunk(word, run, max_width, measurer, lines, current);
    word.clear();
}

fn push_chunk(
    chunk: &str,
    run: &StyledRun,
    max_width: f32,
    measurer: &dyn TextMeasurer,
    lines: &mut Vec<LaidOutLine>,
    current: &mut LaidOutLine,
) {
    let chunk_w = measurer.measure(chunk, &run.font);
    // Wrapped lines should not start with a space; that wastes width and
    // pushes extra lines that then clip inside shapes.
    if current.runs.is_empty() && chunk.chars().all(char::is_whitespace) {
        return;
    }
    if current.width + chunk_w <= max_width || current.runs.is_empty() && chunk_w <= max_width {
        append_run(current, chunk, run, measurer);
        return;
    }
    if !current.runs.is_empty() {
        finish_line(lines, current, measurer);
    }
    if measurer.measure(chunk, &run.font) <= max_width || max_width <= 0.0 {
        append_run(current, chunk, run, measurer);
        return;
    }
    // Break a long token by character.
    let mut buf = String::new();
    for ch in chunk.chars() {
        buf.push(ch);
        if measurer.measure(&buf, &run.font) > max_width && buf.chars().count() > 1 {
            buf.pop();
            append_run(current, &buf, run, measurer);
            finish_line(lines, current, measurer);
            buf.clear();
            buf.push(ch);
        }
    }
    if !buf.is_empty() {
        append_run(current, &buf, run, measurer);
    }
}

fn append_run(line: &mut LaidOutLine, text: &str, run: &StyledRun, measurer: &dyn TextMeasurer) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = line.runs.last_mut()
        && last.font == run.font
        && last.color == run.color
        && last.underline == run.underline
    {
        last.text.push_str(text);
    } else {
        line.runs.push(StyledRun {
            text: text.to_string(),
            font: run.font.clone(),
            color: run.color,
            underline: run.underline,
        });
    }
    line.width = line_width(&line.runs, measurer);
    line.height = line_height(&line.runs);
}

fn finish_line(
    lines: &mut Vec<LaidOutLine>,
    current: &mut LaidOutLine,
    measurer: &dyn TextMeasurer,
) {
    current.width = line_width(&current.runs, measurer);
    current.height = line_height(&current.runs).max(1.0);
    lines.push(current.clone());
    *current = empty_line();
}

fn empty_line() -> LaidOutLine {
    LaidOutLine {
        runs: Vec::new(),
        width: 0.0,
        height: 0.0,
    }
}

pub fn line_width(runs: &[StyledRun], measurer: &dyn TextMeasurer) -> f32 {
    runs.iter()
        .map(|run| measurer.measure(&run.text, &run.font))
        .sum()
}

pub fn line_height(runs: &[StyledRun]) -> f32 {
    runs.iter()
        .map(|run| run.font.size * 1.2)
        .fold(0.0_f32, f32::max)
        .max(1.0)
}

pub fn shrink_to_fit(runs: &mut [StyledRun], max_width: f32, measurer: &dyn TextMeasurer) {
    let width = line_width(runs, measurer);
    if width <= max_width || width <= 0.0 {
        return;
    }
    let scale = (max_width / width).clamp(0.1, 1.0);
    for run in runs {
        run.font.size *= scale;
    }
}

pub fn emit_lines(
    cmds: &mut Vec<DrawCmd>,
    lines: &[LaidOutLine],
    box_rect: Rect,
    align_h: &str,
    align_v: &str,
    rotation_deg: f32,
    measurer: &dyn TextMeasurer,
) {
    if lines.is_empty() {
        return;
    }
    let total_h: f32 = lines.iter().map(|l| l.height).sum();
    let mut y = match align_v {
        "center" | "ctr" => box_rect.origin.y + ((box_rect.height - total_h) * 0.5).max(0.0),
        "top" | "t" => box_rect.origin.y,
        _ => box_rect.origin.y + (box_rect.height - total_h).max(0.0),
    };
    let rotated = rotation_deg.abs() > 0.05;
    let cx = box_rect.origin.x + box_rect.width * 0.5;
    let cy = box_rect.origin.y + box_rect.height * 0.5;
    for line in lines {
        // Excel rotates around the cell centre. Place the unrotated run so its
        // midpoint sits on that centre, then rotate each origin around it.
        let mut x = if rotated {
            cx - line.width * 0.5
        } else {
            match align_h {
                // Allow a negative offset so right/center overflow can start
                // left of the cell; the spill clip keeps it inside empty neighbours.
                "center" | "ctr" => box_rect.origin.x + (box_rect.width - line.width) * 0.5,
                "right" | "r" => box_rect.origin.x + box_rect.width - line.width,
                _ => box_rect.origin.x,
            }
        };
        let baseline = if rotated { cy } else { y + line.height * 0.8 };
        for run in &line.runs {
            let mut origin = Point { x, y: baseline };
            if rotated {
                origin = rotate_around(origin, cx, cy, rotation_deg);
            }
            cmds.push(DrawCmd::Text(TextRun {
                text: run.text.clone(),
                origin,
                font_family: run.font.family.clone(),
                font_size: run.font.size,
                bold: run.font.bold,
                italic: run.font.italic,
                color: run.color,
                underline: run.underline,
                rotation_deg,
            }));
            x += measurer.measure(&run.text, &run.font);
        }
        y += line.height;
    }
}

fn rotate_around(p: Point, cx: f32, cy: f32, deg: f32) -> Point {
    let rad = deg.to_radians();
    let (sin, cos) = rad.sin_cos();
    let dx = p.x - cx;
    let dy = p.y - cy;
    Point {
        x: cx + dx * cos - dy * sin,
        y: cy + dx * sin + dy * cos,
    }
}

/// Excel textRotation 255: one glyph per line, centered in the cell.
pub fn emit_stacked(
    cmds: &mut Vec<DrawCmd>,
    runs: &[StyledRun],
    box_rect: Rect,
    align_h: &str,
    align_v: &str,
    measurer: &dyn TextMeasurer,
) {
    let mut glyphs: Vec<(String, &StyledRun)> = Vec::new();
    for run in runs {
        for ch in run.text.chars() {
            if ch == '\n' || ch == '\r' {
                continue;
            }
            glyphs.push((ch.to_string(), run));
        }
    }
    if glyphs.is_empty() {
        return;
    }
    let line_h = glyphs
        .iter()
        .map(|(_, run)| run.font.size * 1.15)
        .fold(1.0_f32, f32::max);
    let total_h = line_h * glyphs.len() as f32;
    let mut y = match align_v {
        "center" | "ctr" => box_rect.origin.y + ((box_rect.height - total_h) * 0.5).max(0.0),
        "top" | "t" => box_rect.origin.y,
        _ => box_rect.origin.y + (box_rect.height - total_h).max(0.0),
    };
    for (text, run) in glyphs {
        let tw = measurer.measure(&text, &run.font);
        let x = match align_h {
            "right" | "r" => box_rect.origin.x + (box_rect.width - tw).max(0.0),
            "left" => box_rect.origin.x,
            _ => box_rect.origin.x + ((box_rect.width - tw) * 0.5).max(0.0),
        };
        cmds.push(DrawCmd::Text(TextRun {
            text,
            origin: Point {
                x,
                y: y + run.font.size,
            },
            font_family: run.font.family.clone(),
            font_size: run.font.size,
            bold: run.font.bold,
            italic: run.font.italic,
            color: run.color,
            underline: run.underline,
            rotation_deg: 0.0,
        }));
        y += line_h;
    }
}

pub fn runs_from_cell(
    text: &str,
    rich: Option<&[Run]>,
    base_font: &FontSpec,
    base_color: Color,
    underline: bool,
) -> Vec<StyledRun> {
    if let Some(rich) = rich
        && !rich.is_empty()
    {
        return rich
            .iter()
            .map(|run| {
                let font = if let Some(rf) = &run.font {
                    FontSpec {
                        family: rf.name.clone().unwrap_or_else(|| base_font.family.clone()),
                        size: rf.size.unwrap_or(f64::from(base_font.size)) as f32,
                        bold: rf.bold,
                        italic: rf.italic,
                    }
                } else {
                    base_font.clone()
                };
                let color = run
                    .font
                    .as_ref()
                    .and_then(|f| f.color.as_deref())
                    .map(|c| parse_color(Some(c), base_color))
                    .unwrap_or(base_color);
                let under = underline || run.font.as_ref().is_some_and(|f| f.underline);
                StyledRun {
                    text: run.text.clone(),
                    font,
                    color,
                    underline: under,
                }
            })
            .collect();
    }
    vec![StyledRun {
        text: text.to_string(),
        font: base_font.clone(),
        color: base_color,
        underline,
    }]
}

pub fn rotation_degrees(text_rotation: Option<u32>) -> f32 {
    match text_rotation.unwrap_or(0) {
        0 => 0.0,
        255 => 255.0, // stacked: one glyph per line, handled by emit_stacked
        n if n <= 90 => -(n as f32),
        n if n <= 180 => (n - 90) as f32,
        _ => 0.0,
    }
}
