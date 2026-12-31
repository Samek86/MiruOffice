use miruoffice_core::{Color, DrawCmd, Point, Rect};
use xlsx_model::{
    Cell, CellRange, CellValue, CfRule, CfStop, CfValue, Dxf, SharedString, Worksheet,
};

use crate::color::{lerp_color, parse_color, parse_color_str};
use crate::geometry::SheetGrid;

#[derive(Clone, Default)]
pub struct CfPaint {
    pub fill: Option<Color>,
    pub font_color: Option<Color>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub hide_value: bool,
    pub extra: Vec<DrawCmd>,
}

pub fn evaluate_cf(
    ws: &Worksheet,
    grid: &SheetGrid,
    dxfs: &[Dxf],
    shared: &[SharedString],
) -> std::collections::BTreeMap<(u32, u32), CfPaint> {
    let mut out: std::collections::BTreeMap<(u32, u32), CfPaint> =
        std::collections::BTreeMap::new();
    let mut rules: Vec<(&CfRule, &CellRange, bool)> = Vec::new();
    for block in &ws.conditional_formats {
        for rule in &block.rules {
            for range in &block.sqref {
                rules.push((rule, range, block.first_match));
            }
        }
    }
    rules.sort_by_key(|(rule, _, _)| std::cmp::Reverse(rule_priority(rule)));

    let mut stopped: std::collections::BTreeSet<(u32, u32)> = std::collections::BTreeSet::new();

    for (rule, range, first_match) in rules {
        // Range statistics once per rule, not once per cell: recomputing
        // min/max (or re-sorting for Top10) for every cell in a large
        // sqref froze the preview.
        let stats = RuleStats::compute(ws, shared, rule, range);
        // A sqref can cover far more cells than the sheet stores
        // (A2:Z100000 on a template). Walking the whole rectangle with a
        // linear find_cell per coordinate is quadratic; past a modest
        // area only stored cells can paint visibly anyway.
        let area = u64::from(range.bottom.saturating_sub(range.top) + 1)
            * u64::from(range.right.saturating_sub(range.left) + 1);
        let mut targets: Vec<(u32, u32, Option<&Cell>)> = Vec::new();
        if area <= 200_000 {
            for row in range.top..=range.bottom {
                for col in range.left..=range.right {
                    targets.push((row, col, find_cell(ws, row, col)));
                }
            }
        } else {
            for row in &ws.rows {
                if row.index < range.top || row.index > range.bottom {
                    continue;
                }
                for cell in &row.cells {
                    if cell.col >= range.left && cell.col <= range.right {
                        targets.push((cell.row, cell.col, Some(cell)));
                    }
                }
            }
        }
        for (row, col, cell) in targets {
            if stopped.contains(&(row, col)) {
                continue;
            }
            if first_match && out.contains_key(&(row, col)) {
                continue;
            }
            if let Some(paint) = apply_rule(
                &CfCtx {
                    ws,
                    grid,
                    dxfs,
                    shared,
                },
                rule,
                range,
                &stats,
                row,
                col,
                cell,
            ) {
                let entry = out.entry((row, col)).or_default();
                merge_paint(entry, paint);
                if rule_stop(rule) {
                    stopped.insert((row, col));
                }
            }
        }
    }
    out
}

fn merge_paint(dst: &mut CfPaint, src: CfPaint) {
    if src.fill.is_some() {
        dst.fill = src.fill;
    }
    if src.font_color.is_some() {
        dst.font_color = src.font_color;
    }
    if src.bold.is_some() {
        dst.bold = src.bold;
    }
    if src.italic.is_some() {
        dst.italic = src.italic;
    }
    dst.hide_value |= src.hide_value;
    dst.extra.extend(src.extra);
}

#[derive(Clone, Copy)]
struct CfCtx<'a> {
    ws: &'a Worksheet,
    grid: &'a SheetGrid,
    dxfs: &'a [Dxf],
    shared: &'a [SharedString],
}

struct RuleStats {
    minmax: (f64, f64),
    top10_threshold: Option<(bool, f64)>,
}

impl RuleStats {
    fn compute(ws: &Worksheet, shared: &[SharedString], rule: &CfRule, range: &CellRange) -> Self {
        let minmax = range_minmax(ws, shared, range);
        let top10_threshold = match rule {
            CfRule::Top10 {
                top, percent, rank, ..
            } => {
                let mut vals = Vec::new();
                for row in &ws.rows {
                    if row.index < range.top || row.index > range.bottom {
                        continue;
                    }
                    for cell in &row.cells {
                        if cell.col < range.left || cell.col > range.right {
                            continue;
                        }
                        if let Some(v) = numeric_cell(Some(cell), shared) {
                            vals.push(v);
                        }
                    }
                }
                if vals.is_empty() {
                    None
                } else {
                    vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                    let mut n = if *percent {
                        ((vals.len() as f64) * f64::from(*rank) / 100.0).ceil() as usize
                    } else {
                        *rank as usize
                    };
                    n = n.clamp(1, vals.len());
                    Some((
                        *top,
                        if *top {
                            vals[vals.len() - n]
                        } else {
                            vals[n - 1]
                        },
                    ))
                }
            }
            _ => None,
        };
        Self {
            minmax,
            top10_threshold,
        }
    }
}

fn apply_rule(
    ctx: &CfCtx<'_>,
    rule: &CfRule,
    range: &CellRange,
    stats: &RuleStats,
    row: u32,
    col: u32,
    cell: Option<&Cell>,
) -> Option<CfPaint> {
    let CfCtx {
        ws,
        grid,
        dxfs,
        shared,
    } = *ctx;
    match rule {
        CfRule::CellIs {
            operator,
            formulas,
            dxf_id,
            ..
        } => {
            if cell_is_match(cell, shared, operator, formulas) {
                Some(dxf_paint(dxfs, *dxf_id))
            } else {
                None
            }
        }
        CfRule::Expression {
            formula, dxf_id, ..
        } => {
            if expression_match(ws, shared, formula, range, row, col) {
                Some(dxf_paint(dxfs, *dxf_id))
            } else {
                None
            }
        }
        CfRule::ColorScale { stops, .. } => {
            let value = numeric_cell(cell, shared)?;
            let (min, max) = stats.minmax;
            let t = if (max - min).abs() < f64::EPSILON {
                0.5
            } else {
                ((value - min) / (max - min)) as f32
            };
            Some(CfPaint {
                fill: Some(scale_color(stops, t)),
                ..CfPaint::default()
            })
        }
        CfRule::DataBar {
            color,
            min,
            max,
            lengths,
            hide_value,
            ..
        } => {
            let value = numeric_cell(cell, shared)?;
            let (rmin, rmax) = stats.minmax;
            let lo = cf_bound(min, rmin, rmax);
            let hi = cf_bound(max, rmin, rmax);
            let t = if (hi - lo).abs() < f64::EPSILON {
                0.0
            } else {
                ((value - lo) / (hi - lo)).clamp(0.0, 1.0) as f32
            };
            let (min_len, max_len) = lengths.unwrap_or((0, 100));
            let frac =
                (f32::from(min_len) + t * f32::from(max_len.saturating_sub(min_len))) / 100.0;
            let rect = grid.cell_rect(row, col);
            let bar = Rect::new(
                rect.origin.x + 1.0,
                rect.origin.y + rect.height * 0.2,
                (rect.width - 2.0).max(0.0) * frac,
                rect.height * 0.6,
            );
            let fill = parse_color(Some(color), Color::rgb(0x63, 0x8E, 0xC6));
            Some(CfPaint {
                hide_value: *hide_value,
                extra: vec![DrawCmd::FillRect {
                    rect: bar,
                    color: fill,
                }],
                ..CfPaint::default()
            })
        }
        CfRule::IconSet {
            cfvos,
            reverse,
            hide_value,
            ..
        } => {
            let value = numeric_cell(cell, shared)?;
            let (rmin, rmax) = stats.minmax;
            let idx = icon_index(value, cfvos, rmin, rmax, *reverse);
            let rect = grid.cell_rect(row, col);
            let size = (rect.height * 0.6).min(10.0);
            let cx = rect.origin.x + 2.0 + size * 0.5;
            let cy = rect.origin.y + rect.height * 0.5;
            let color = match idx {
                0 => Color::rgb(0xC0, 0x00, 0x00),
                1 => Color::rgb(0xE3, 0xB5, 0x05),
                _ => Color::rgb(0x2E, 0x8B, 0x57),
            };
            Some(CfPaint {
                hide_value: *hide_value,
                extra: vec![DrawCmd::FillPath {
                    segs: circle_path(cx, cy, size * 0.5),
                    color,
                }],
                ..CfPaint::default()
            })
        }
        CfRule::Top10 {
            top,
            percent,
            rank,
            dxf_id,
            ..
        } => {
            let value = numeric_cell(cell, shared)?;
            let _ = (top, percent, rank);
            let matched = stats.top10_threshold.is_some_and(|(is_top, threshold)| {
                if is_top {
                    value >= threshold
                } else {
                    value <= threshold
                }
            });
            if matched {
                Some(dxf_paint(dxfs, *dxf_id))
            } else {
                None
            }
        }
        CfRule::AboveAverage { .. } | CfRule::Other { .. } => None,
    }
}

fn dxf_paint(dxfs: &[Dxf], dxf_id: Option<u32>) -> CfPaint {
    let Some(id) = dxf_id else {
        return CfPaint::default();
    };
    let Some(dxf) = dxfs.get(id as usize) else {
        return CfPaint::default();
    };
    let fill = dxf.fill.as_ref().and_then(|fill| {
        if fill.pattern_type == "none" && fill.gradient.is_none() {
            None
        } else if let Some(gradient) = &fill.gradient {
            gradient
                .stops
                .first()
                .and_then(|s| parse_color_str(&s.color))
        } else {
            fill.fg_color.as_deref().and_then(parse_color_str)
        }
    });
    let font_color = dxf
        .font
        .as_ref()
        .and_then(|f| f.color.as_deref())
        .and_then(parse_color_str);
    let bold = dxf
        .font_toggles
        .as_ref()
        .and_then(|t| t.bold)
        .or_else(|| dxf.font.as_ref().map(|f| f.bold));
    let italic = dxf
        .font_toggles
        .as_ref()
        .and_then(|t| t.italic)
        .or_else(|| dxf.font.as_ref().map(|f| f.italic));
    CfPaint {
        fill,
        font_color,
        bold,
        italic,
        ..CfPaint::default()
    }
}

fn cell_is_match(
    cell: Option<&Cell>,
    shared: &[SharedString],
    operator: &str,
    formulas: &[String],
) -> bool {
    let left_num = numeric_cell(cell, shared);
    let left_text = cell_text(cell, shared);
    let right = formulas
        .first()
        .map(|s| s.trim().trim_matches('"').to_string());
    let right_num = right.as_ref().and_then(|s| s.parse::<f64>().ok());
    match operator {
        "equal" => match (left_num, right_num) {
            (Some(a), Some(b)) => (a - b).abs() < 1e-9,
            _ => left_text == right.unwrap_or_default(),
        },
        "notEqual" => match (left_num, right_num) {
            (Some(a), Some(b)) => (a - b).abs() >= 1e-9,
            _ => left_text != right.unwrap_or_default(),
        },
        "greaterThan" => left_num.zip(right_num).is_some_and(|(a, b)| a > b),
        "greaterThanOrEqual" => left_num.zip(right_num).is_some_and(|(a, b)| a >= b),
        "lessThan" => left_num.zip(right_num).is_some_and(|(a, b)| a < b),
        "lessThanOrEqual" => left_num.zip(right_num).is_some_and(|(a, b)| a <= b),
        "between" => {
            let hi = formulas
                .get(1)
                .and_then(|s| s.trim().trim_matches('"').parse::<f64>().ok());
            match (left_num, right_num, hi) {
                (Some(v), Some(lo), Some(hi)) => v >= lo && v <= hi,
                _ => false,
            }
        }
        "notBetween" => {
            let hi = formulas
                .get(1)
                .and_then(|s| s.trim().trim_matches('"').parse::<f64>().ok());
            match (left_num, right_num, hi) {
                (Some(v), Some(lo), Some(hi)) => v < lo || v > hi,
                _ => false,
            }
        }
        "containsText" => right.is_some_and(|r| left_text.contains(&r)),
        "notContains" => right.is_some_and(|r| !left_text.contains(&r)),
        "beginsWith" => right.is_some_and(|r| left_text.starts_with(&r)),
        "endsWith" => right.is_some_and(|r| left_text.ends_with(&r)),
        _ => false,
    }
}

fn expression_match(
    ws: &Worksheet,
    shared: &[SharedString],
    formula: &str,
    range: &CellRange,
    row: u32,
    col: u32,
) -> bool {
    let f = formula.trim().trim_start_matches('=');
    if let Ok(n) = f.parse::<f64>() {
        return n != 0.0;
    }
    if f.eq_ignore_ascii_case("TRUE") {
        return true;
    }
    if f.eq_ignore_ascii_case("FALSE") {
        return false;
    }
    let shifted = shift_cf_formula(
        f,
        row as i32 - range.top as i32,
        col as i32 - range.left as i32,
    );
    match crate::formula::evaluate_formula(&shifted, ws, &[], shared, row, col) {
        crate::formula::FormulaValue::Bool(b) => b,
        crate::formula::FormulaValue::Number(n) => n != 0.0,
        crate::formula::FormulaValue::Text(s) => s.eq_ignore_ascii_case("TRUE"),
        _ => {
            if let Some(rest) = f.strip_prefix("LEN(") {
                let _ = rest;
                return !cell_text(find_cell(ws, row, col), shared).is_empty();
            }
            eval_simple_compare(ws, shared, f, range, row, col).unwrap_or(false)
        }
    }
}

fn shift_cf_formula(formula: &str, drow: i32, dcol: i32) -> String {
    if drow == 0 && dcol == 0 {
        return formula.to_string();
    }
    let chars: Vec<char> = formula.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '"' {
            out.push('"');
            i += 1;
            while i < chars.len() {
                out.push(chars[i]);
                if chars[i] == '"' {
                    if chars.get(i + 1) == Some(&'"') {
                        out.push('"');
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if let Some((consumed, shifted)) = shift_ref_at(&chars, i, drow, dcol) {
            out.push_str(&shifted);
            i += consumed;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn shift_ref_at(chars: &[char], start: usize, drow: i32, dcol: i32) -> Option<(usize, String)> {
    let mut i = start;
    let abs_col = chars.get(i) == Some(&'$');
    if abs_col {
        i += 1;
    }
    let col_start = i;
    while i < chars.len() && chars[i].is_ascii_alphabetic() {
        i += 1;
    }
    if i == col_start || i - col_start > 3 {
        return None;
    }
    let abs_row = chars.get(i) == Some(&'$');
    if abs_row {
        i += 1;
    }
    let row_start = i;
    while i < chars.len() && chars[i].is_ascii_digit() {
        i += 1;
    }
    if i == row_start {
        return None;
    }
    if i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '(') {
        return None;
    }
    if start > 0 {
        let prev = chars[start - 1];
        if prev.is_ascii_alphanumeric() || prev == '_' {
            return None;
        }
    }
    let mut col_letters_end = col_start;
    while col_letters_end < chars.len() && chars[col_letters_end].is_ascii_alphabetic() {
        col_letters_end += 1;
    }
    let col_str: String = chars[col_start..col_letters_end].iter().collect();
    let mut col = 0u32;
    for b in col_str.chars() {
        col = col * 26 + (b.to_ascii_uppercase() as u32 - 'A' as u32 + 1);
    }
    let row: u32 = chars[row_start..i]
        .iter()
        .collect::<String>()
        .parse()
        .ok()?;
    let new_col = if abs_col {
        col
    } else {
        (col as i32 + dcol).max(1) as u32
    };
    let new_row = if abs_row {
        row
    } else {
        (row as i32 + drow).max(1) as u32
    };
    let mut shifted = String::new();
    if abs_col {
        shifted.push('$');
    }
    shifted.push_str(&col_index_letters(new_col));
    if abs_row {
        shifted.push('$');
    }
    shifted.push_str(&new_row.to_string());
    Some((i - start, shifted))
}

fn col_index_letters(mut col: u32) -> String {
    let mut out = String::new();
    while col > 0 {
        let rem = ((col - 1) % 26) as u8;
        out.insert(0, (b'A' + rem) as char);
        col = (col - 1) / 26;
    }
    out
}

fn eval_simple_compare(
    ws: &Worksheet,
    shared: &[SharedString],
    formula: &str,
    range: &CellRange,
    row: u32,
    col: u32,
) -> Option<bool> {
    let ops = [">=", "<=", "<>", "=", ">", "<"];
    let (left, op, right) = ops.iter().find_map(|op| {
        formula
            .split_once(op)
            .map(|(l, r)| (l.trim(), *op, r.trim()))
    })?;
    let lv = eval_atom(ws, shared, left, range, row, col)?;
    let rv = eval_atom(ws, shared, right, range, row, col)?;
    Some(match op {
        "=" => (lv - rv).abs() < 1e-9,
        "<>" => (lv - rv).abs() >= 1e-9,
        ">" => lv > rv,
        "<" => lv < rv,
        ">=" => lv >= rv,
        "<=" => lv <= rv,
        _ => false,
    })
}

fn eval_atom(
    ws: &Worksheet,
    shared: &[SharedString],
    atom: &str,
    range: &CellRange,
    row: u32,
    col: u32,
) -> Option<f64> {
    if let Ok(n) = atom.parse::<f64>() {
        return Some(n);
    }
    let (ref_col, ref_row) = parse_shifted_ref(atom, range, row, col)?;
    numeric_cell(find_cell(ws, ref_row, ref_col), shared)
}

fn parse_shifted_ref(atom: &str, range: &CellRange, row: u32, col: u32) -> Option<(u32, u32)> {
    let bytes = atom.as_bytes();
    let mut i = 0;
    let abs_col = bytes.first() == Some(&b'$');
    if abs_col {
        i += 1;
    }
    let col_start = i;
    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
        i += 1;
    }
    if i == col_start {
        return None;
    }
    // Excel columns stop at XFD (3 letters). Longer letter runs are function
    // names such as COUNTIFS, not A1 references, and used to overflow u32.
    if i - col_start > 3 {
        return None;
    }
    let mut ref_col = 0u32;
    for b in &bytes[col_start..i] {
        ref_col = ref_col
            .checked_mul(26)?
            .checked_add(u32::from(b.to_ascii_uppercase() - b'A' + 1))?;
    }
    if ref_col == 0 || ref_col > 16_384 {
        return None;
    }
    let abs_row = bytes.get(i) == Some(&b'$');
    if abs_row {
        i += 1;
    }
    let row_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == row_start || i != bytes.len() {
        return None;
    }
    let mut ref_row: u32 = atom[row_start..i].parse().ok()?;
    if !abs_col {
        let delta = col as i32 - range.left as i32;
        ref_col = (ref_col as i32 + delta).max(1) as u32;
    }
    if !abs_row {
        let delta = row as i32 - range.top as i32;
        ref_row = (ref_row as i32 + delta).max(1) as u32;
    }
    Some((ref_col, ref_row))
}

fn scale_color(stops: &[CfStop], t: f32) -> Color {
    if stops.is_empty() {
        return Color::rgb(255, 255, 255);
    }
    if stops.len() == 1 {
        return parse_color(Some(&stops[0].color), Color::WHITE);
    }
    let t = t.clamp(0.0, 1.0);
    if stops.len() == 2 {
        let a = parse_color(Some(&stops[0].color), Color::WHITE);
        let b = parse_color(Some(&stops[1].color), Color::WHITE);
        return lerp_color(a, b, t);
    }
    let a = parse_color(Some(&stops[0].color), Color::WHITE);
    let mid = parse_color(Some(&stops[1].color), Color::WHITE);
    let b = parse_color(Some(&stops[stops.len() - 1].color), Color::WHITE);
    if t < 0.5 {
        lerp_color(a, mid, t * 2.0)
    } else {
        lerp_color(mid, b, (t - 0.5) * 2.0)
    }
}

fn cf_bound(value: &CfValue, rmin: f64, rmax: f64) -> f64 {
    match value.kind.as_str() {
        "min" => rmin,
        "max" => rmax,
        "num" | "percent" | "percentile" => value
            .value
            .as_deref()
            .and_then(|s| s.parse().ok())
            .unwrap_or(rmin),
        _ => value
            .value
            .as_deref()
            .and_then(|s| s.parse().ok())
            .unwrap_or(rmin),
    }
}

fn icon_index(value: f64, cfvos: &[CfValue], rmin: f64, rmax: f64, reverse: bool) -> usize {
    let n = cfvos.len().max(3);
    let t = if (rmax - rmin).abs() < f64::EPSILON {
        0.5
    } else {
        ((value - rmin) / (rmax - rmin)).clamp(0.0, 1.0)
    };
    let mut idx = ((t * n as f64).floor() as usize).min(n - 1);
    if reverse {
        idx = n - 1 - idx;
    }
    idx.min(2)
}

fn range_minmax(ws: &Worksheet, shared: &[SharedString], range: &CellRange) -> (f64, f64) {
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    for row in &ws.rows {
        if row.index < range.top || row.index > range.bottom {
            continue;
        }
        for cell in &row.cells {
            if cell.col < range.left || cell.col > range.right {
                continue;
            }
            if let Some(v) = numeric_cell(Some(cell), shared) {
                min = min.min(v);
                max = max.max(v);
            }
        }
    }
    if !min.is_finite() {
        (0.0, 0.0)
    } else {
        (min, max)
    }
}

pub fn find_cell(ws: &Worksheet, row: u32, col: u32) -> Option<&Cell> {
    ws.rows
        .iter()
        .find(|r| r.index == row)
        .and_then(|r| r.cells.iter().find(|c| c.col == col))
}

pub fn numeric_cell(cell: Option<&Cell>, shared: &[SharedString]) -> Option<f64> {
    let cell = cell?;
    match &cell.value {
        CellValue::Number { number } => Some(*number),
        CellValue::Bool { bool } => Some(if *bool { 1.0 } else { 0.0 }),
        CellValue::Text { text, .. } => text.parse().ok(),
        CellValue::Shared { si } => shared.get(*si).and_then(|s| s.text.parse().ok()),
        _ => None,
    }
}

fn cell_text(cell: Option<&Cell>, shared: &[SharedString]) -> String {
    let Some(cell) = cell else {
        return String::new();
    };
    match &cell.value {
        CellValue::Text { text, .. } => text.clone(),
        CellValue::Number { number } => crate::text::format_general(*number),
        CellValue::Bool { bool } => if *bool { "TRUE" } else { "FALSE" }.to_string(),
        CellValue::Error { error } => error.clone(),
        CellValue::Shared { si } => shared.get(*si).map(|s| s.text.clone()).unwrap_or_default(),
        CellValue::Empty => String::new(),
    }
}

fn rule_priority(rule: &CfRule) -> i32 {
    match rule {
        CfRule::CellIs { priority, .. }
        | CfRule::Expression { priority, .. }
        | CfRule::ColorScale { priority, .. }
        | CfRule::DataBar { priority, .. }
        | CfRule::Top10 { priority, .. }
        | CfRule::AboveAverage { priority, .. }
        | CfRule::IconSet { priority, .. }
        | CfRule::Other { priority, .. } => *priority,
    }
}

fn rule_stop(rule: &CfRule) -> bool {
    match rule {
        CfRule::CellIs { stop_if_true, .. }
        | CfRule::Expression { stop_if_true, .. }
        | CfRule::ColorScale { stop_if_true, .. }
        | CfRule::DataBar { stop_if_true, .. }
        | CfRule::Top10 { stop_if_true, .. }
        | CfRule::AboveAverage { stop_if_true, .. }
        | CfRule::IconSet { stop_if_true, .. }
        | CfRule::Other { stop_if_true, .. } => *stop_if_true,
    }
}

fn circle_path(cx: f32, cy: f32, r: f32) -> Vec<miruoffice_core::PathSeg> {
    use miruoffice_core::PathSeg;
    let k = 0.552_284_8 * r;
    vec![
        PathSeg::MoveTo(Point { x: cx + r, y: cy }),
        PathSeg::CubicTo {
            c1: Point {
                x: cx + r,
                y: cy + k,
            },
            c2: Point {
                x: cx + k,
                y: cy + r,
            },
            to: Point { x: cx, y: cy + r },
        },
        PathSeg::CubicTo {
            c1: Point {
                x: cx - k,
                y: cy + r,
            },
            c2: Point {
                x: cx - r,
                y: cy + k,
            },
            to: Point { x: cx - r, y: cy },
        },
        PathSeg::CubicTo {
            c1: Point {
                x: cx - r,
                y: cy - k,
            },
            c2: Point {
                x: cx - k,
                y: cy - r,
            },
            to: Point { x: cx, y: cy - r },
        },
        PathSeg::CubicTo {
            c1: Point {
                x: cx + k,
                y: cy - r,
            },
            c2: Point {
                x: cx + r,
                y: cy - k,
            },
            to: Point { x: cx + r, y: cy },
        },
        PathSeg::Close,
    ]
}
