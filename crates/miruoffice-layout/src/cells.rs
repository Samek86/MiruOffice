use miruoffice_core::{Color, DrawCmd, FontSpec, Point, Rect};
use xlsx_model::{Border, BorderEdge, Cell, CellXf, Fill, Font, SharedString, Styles, Worksheet};

use crate::cf::{CfPaint, find_cell};
use crate::color::{GRIDLINE, parse_color, parse_color_str};
use crate::formula::{FormulaCache, FormulaValue};
use crate::geometry::SheetGrid;
use crate::measure::TextMeasurer;
use crate::text::{
    cell_display_text_formatted, emit_lines, emit_stacked, rotation_degrees, runs_from_cell,
    shrink_to_fit, wrap_runs,
};

const PAD: f32 = 2.0;

pub struct StyleLookup<'a> {
    pub styles: Option<&'a Styles>,
    pub shared: &'a [SharedString],
}

pub fn draw_gridlines(cmds: &mut Vec<DrawCmd>, ws: &Worksheet, grid: &SheetGrid) {
    draw_gridlines_extent(cmds, ws, grid, grid.max_col, grid.max_row);
}

/// Draw gridlines over `max_col`/`max_row`, skipping edges that fall inside a merge.
pub fn draw_gridlines_extent(
    cmds: &mut Vec<DrawCmd>,
    ws: &Worksheet,
    grid: &SheetGrid,
    max_col: u32,
    max_row: u32,
) {
    if !ws.show_gridlines {
        return;
    }
    let width = grid.col_left_or_default(max_col) + grid.col_width_or_default(max_col);
    let height = grid.sheet_size().1;

    for col in 1..=max_col {
        let x = grid.col_left_or_default(col);
        for row in 1..=max_row.min(grid.max_row) {
            if merge_covers_vertical_edge(ws, row, col) {
                continue;
            }
            let y0 = grid.row_top(row);
            let y1 = y0 + grid.row_height(row);
            if y1 <= y0 {
                continue;
            }
            cmds.push(DrawCmd::Line {
                from: Point { x, y: y0 },
                to: Point { x, y: y1 },
                color: GRIDLINE,
                width: 0.5,
            });
        }
    }
    let right = width;
    cmds.push(DrawCmd::Line {
        from: Point { x: right, y: 0.0 },
        to: Point {
            x: right,
            y: height,
        },
        color: GRIDLINE,
        width: 0.5,
    });
    for row in 1..=max_row.min(grid.max_row) {
        let y = grid.row_top(row);
        for col in 1..=max_col {
            if merge_covers_horizontal_edge(ws, row, col) {
                continue;
            }
            let x0 = grid.col_left_or_default(col);
            let x1 = x0 + grid.col_width_or_default(col);
            if x1 <= x0 {
                continue;
            }
            cmds.push(DrawCmd::Line {
                from: Point { x: x0, y },
                to: Point { x: x1, y },
                color: GRIDLINE,
                width: 0.5,
            });
        }
    }
    cmds.push(DrawCmd::Line {
        from: Point { x: 0.0, y: height },
        to: Point {
            x: width,
            y: height,
        },
        color: GRIDLINE,
        width: 0.5,
    });
}

fn merge_covers_vertical_edge(ws: &Worksheet, row: u32, col: u32) -> bool {
    // Vertical line on the left of `col` is internal when a merge spans col-1 and col.
    if col <= 1 {
        return false;
    }
    ws.merge_cells
        .iter()
        .any(|m| row >= m.top && row <= m.bottom && m.left < col && m.right >= col)
}

fn merge_covers_horizontal_edge(ws: &Worksheet, row: u32, col: u32) -> bool {
    // Horizontal line on the top of `row` is internal when a merge spans row-1 and row.
    if row <= 1 {
        return false;
    }
    ws.merge_cells
        .iter()
        .any(|m| col >= m.left && col <= m.right && m.top < row && m.bottom >= row)
}

pub fn draw_fills(
    cmds: &mut Vec<DrawCmd>,
    ws: &Worksheet,
    grid: &SheetGrid,
    lookup: &StyleLookup<'_>,
    cf: &std::collections::BTreeMap<(u32, u32), CfPaint>,
) {
    for_each_origin_cell(ws, |row, col, rect_rows| {
        let rect = grid.range_rect(rect_rows.0, rect_rows.1, rect_rows.2, rect_rows.3);
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        let cell = find_cell(ws, row, col);
        if let Some(fill) = cell.and_then(|c| resolved_fill(ws, lookup, c)) {
            paint_fill(cmds, rect, fill);
        }
        if let Some(paint) = cf.get(&(row, col)) {
            if let Some(color) = paint.fill {
                cmds.push(DrawCmd::FillRect { rect, color });
            }
            cmds.extend(paint.extra.iter().cloned());
        }
    });
}

pub fn draw_borders(
    cmds: &mut Vec<DrawCmd>,
    ws: &Worksheet,
    grid: &SheetGrid,
    lookup: &StyleLookup<'_>,
) {
    for_each_origin_cell(ws, |row, col, rect_rows| {
        let rect = grid.range_rect(rect_rows.0, rect_rows.1, rect_rows.2, rect_rows.3);
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        let Some(cell) = find_cell(ws, row, col) else {
            return;
        };
        let Some(border) = resolved_border(ws, lookup, cell) else {
            return;
        };
        stroke_edge(
            cmds,
            border.left.as_ref(),
            rect.origin,
            Point {
                x: rect.origin.x,
                y: rect.bottom(),
            },
        );
        stroke_edge(
            cmds,
            border.right.as_ref(),
            Point {
                x: rect.right(),
                y: rect.origin.y,
            },
            Point {
                x: rect.right(),
                y: rect.bottom(),
            },
        );
        stroke_edge(
            cmds,
            border.top.as_ref(),
            rect.origin,
            Point {
                x: rect.right(),
                y: rect.origin.y,
            },
        );
        stroke_edge(
            cmds,
            border.bottom.as_ref(),
            Point {
                x: rect.origin.x,
                y: rect.bottom(),
            },
            Point {
                x: rect.right(),
                y: rect.bottom(),
            },
        );
        if let Some(edge) = border.diagonal_up.as_ref() {
            stroke_edge(
                cmds,
                Some(edge),
                Point {
                    x: rect.origin.x,
                    y: rect.bottom(),
                },
                Point {
                    x: rect.right(),
                    y: rect.origin.y,
                },
            );
        }
        if let Some(edge) = border.diagonal_down.as_ref() {
            stroke_edge(
                cmds,
                Some(edge),
                rect.origin,
                Point {
                    x: rect.right(),
                    y: rect.bottom(),
                },
            );
        }
    });
}

pub fn draw_text(
    cmds: &mut Vec<DrawCmd>,
    ws: &Worksheet,
    grid: &SheetGrid,
    lookup: &StyleLookup<'_>,
    cf: &std::collections::BTreeMap<(u32, u32), CfPaint>,
    formulas: &FormulaCache,
    measurer: &dyn TextMeasurer,
) {
    let hyperlinks: std::collections::BTreeSet<(u32, u32)> =
        ws.hyperlinks.iter().map(|h| (h.row, h.col)).collect();

    for_each_origin_cell(ws, |row, col, span| {
        let rect = grid.range_rect(span.0, span.1, span.2, span.3);
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        if cf.get(&(row, col)).is_some_and(|p| p.hide_value) {
            return;
        }
        let Some(cell) = find_cell(ws, row, col) else {
            return;
        };
        let (mut text, rich) = formatted_cell_text(ws, lookup, cell, formulas);
        if text.is_empty() {
            return;
        }
        let xf = resolved_xf(ws, lookup, cell);
        let font_rec = resolved_font(lookup, xf);
        let mut font = FontSpec {
            family: font_rec
                .and_then(|f| f.name.clone())
                .or_else(|| ws.default_font_family.clone())
                .unwrap_or_else(|| "Calibri".to_string()),
            size: font_rec
                .map(|f| f.size as f32)
                .or(ws.default_font_size.map(|s| s as f32))
                .unwrap_or(11.0),
            bold: font_rec.is_some_and(|f| f.bold),
            italic: font_rec.is_some_and(|f| f.italic),
        };
        if let Some(paint) = cf.get(&(row, col)) {
            if let Some(b) = paint.bold {
                font.bold = b;
            }
            if let Some(i) = paint.italic {
                font.italic = i;
            }
        }
        let mut color = parse_color(font_rec.and_then(|f| f.color.as_deref()), Color::BLACK);
        if let Some(paint) = cf.get(&(row, col))
            && let Some(c) = paint.font_color
        {
            color = c;
        }
        let is_link = hyperlinks.contains(&(row, col));
        if is_link {
            color = crate::color::HYPERLINK;
        }
        let underline = is_link || font_rec.is_some_and(|f| f.underline);
        let numeric = is_number(cell, formulas);
        let align_h = horizontal_align(xf, numeric);
        let align_v = xf.and_then(|x| x.align_v.as_deref()).unwrap_or("bottom");
        let wrap = xf.is_some_and(|x| x.wrap_text);
        let shrink = xf.is_some_and(|x| x.shrink_to_fit);
        let indent = xf.and_then(|x| x.indent).unwrap_or(0);
        let indent_pt = indent as f32 * measurer.measure("0", &font) * 3.0;
        let rotation = rotation_degrees(xf.and_then(|x| x.text_rotation));

        let box_rect = Rect::new(
            rect.origin.x
                + PAD
                + if align_h == "left" || align_h == "general" && !numeric {
                    indent_pt
                } else {
                    0.0
                },
            rect.origin.y + 1.0,
            (rect.width - PAD * 2.0 - indent_pt).max(0.0),
            (rect.height - 2.0).max(0.0),
        );

        let stacked = xf.and_then(|x| x.text_rotation) == Some(255);
        let rotated = rotation.abs() > 0.05;
        let needed = measurer.measure(&text, &font);
        // Numbers and dates never spill; a too-narrow cell shows ### instead.
        if numeric && !wrap && !shrink && needed > box_rect.width {
            text = hash_fill(box_rect.width, &font, measurer);
        }
        let mut runs = runs_from_cell(&text, rich.as_deref(), &font, color, underline);
        if shrink {
            shrink_to_fit(&mut runs, box_rect.width, measurer);
        }

        let can_spill = !wrap
            && !shrink
            && !stacked
            && !rotated
            && !numeric
            && span.1 == span.3
            && needed > box_rect.width;
        let clip_rect = if can_spill {
            spill_clip_rect(
                &SpillCtx {
                    ws,
                    grid,
                    lookup,
                    formulas,
                },
                row,
                col,
                rect,
                align_h,
                needed,
            )
        } else {
            rect
        };
        cmds.push(DrawCmd::PushClip { rect: clip_rect });

        if stacked {
            emit_stacked(cmds, &runs, box_rect, align_h, align_v, measurer);
        } else {
            let lines = wrap_runs(&runs, box_rect.width, wrap && !rotated, measurer);
            emit_lines(cmds, &lines, box_rect, align_h, align_v, rotation, measurer);
        }

        cmds.push(DrawCmd::PopClip);
    });
}

pub fn draw_comments_and_links(cmds: &mut Vec<DrawCmd>, ws: &Worksheet, grid: &SheetGrid) {
    for cref in &ws.comment_refs {
        if let Some((row, col)) = parse_a1(cref) {
            let rect = merge_or_cell_rect(ws, grid, row, col);
            if rect.width <= 0.0 || rect.height <= 0.0 {
                continue;
            }
            let size = 6.0_f32.min(rect.width).min(rect.height);
            cmds.push(DrawCmd::FillPath {
                segs: vec![
                    miruoffice_core::PathSeg::MoveTo(Point {
                        x: rect.right() - size,
                        y: rect.origin.y,
                    }),
                    miruoffice_core::PathSeg::LineTo(Point {
                        x: rect.right(),
                        y: rect.origin.y,
                    }),
                    miruoffice_core::PathSeg::LineTo(Point {
                        x: rect.right(),
                        y: rect.origin.y + size,
                    }),
                    miruoffice_core::PathSeg::Close,
                ],
                color: crate::color::COMMENT,
            });
        }
    }
}

fn hash_fill(width: f32, font: &FontSpec, measurer: &dyn TextMeasurer) -> String {
    let hash_w = measurer.measure("#", font).max(0.1);
    let count = ((width / hash_w).floor() as usize).max(1);
    "#".repeat(count)
}

struct SpillCtx<'a> {
    ws: &'a Worksheet,
    grid: &'a SheetGrid,
    lookup: &'a StyleLookup<'a>,
    formulas: &'a FormulaCache,
}

fn spill_clip_rect(
    ctx: &SpillCtx<'_>,
    row: u32,
    col: u32,
    cell_rect: Rect,
    align_h: &str,
    needed: f32,
) -> Rect {
    let extra_needed = (needed - (cell_rect.width - PAD * 2.0)).max(0.0);
    let (left_extra, right_extra) = match align_h {
        "right" => (spill_extent(ctx, row, col, extra_needed, false), 0.0),
        "center" => center_spill(ctx, row, col, extra_needed),
        _ => (0.0, spill_extent(ctx, row, col, extra_needed, true)),
    };
    Rect::new(
        cell_rect.origin.x - left_extra,
        cell_rect.origin.y,
        cell_rect.width + left_extra + right_extra,
        cell_rect.height,
    )
}

fn center_spill(ctx: &SpillCtx<'_>, row: u32, col: u32, needed: f32) -> (f32, f32) {
    let left_cols = collect_spill_cols(ctx, row, col, false);
    let right_cols = collect_spill_cols(ctx, row, col, true);
    let mut left = 0.0;
    let mut right = 0.0;
    let mut li = 0usize;
    let mut ri = 0usize;
    while left + right < needed {
        let can_l = li < left_cols.len();
        let can_r = ri < right_cols.len();
        if !can_l && !can_r {
            break;
        }
        if can_l && (!can_r || left <= right) {
            left += left_cols[li];
            li += 1;
        } else {
            right += right_cols[ri];
            ri += 1;
        }
    }
    (left, right)
}

fn spill_extent(ctx: &SpillCtx<'_>, row: u32, col: u32, needed: f32, to_right: bool) -> f32 {
    if needed <= 0.0 {
        return 0.0;
    }
    collect_spill_cols(ctx, row, col, to_right)
        .into_iter()
        .scan(0.0, |extra, width| {
            if *extra >= needed {
                None
            } else {
                *extra += width;
                Some(width)
            }
        })
        .sum()
}

fn collect_spill_cols(ctx: &SpillCtx<'_>, row: u32, col: u32, to_right: bool) -> Vec<f32> {
    let mut widths = Vec::new();
    let mut c = col;
    loop {
        if to_right {
            if c >= crate::geometry::MAX_COL {
                break;
            }
            c += 1;
        } else {
            if c <= 1 {
                break;
            }
            c -= 1;
        }
        let width = ctx.grid.col_width_or_default(c);
        // Hidden columns have zero width and are skipped, not treated as blockers.
        if width <= 0.0 {
            continue;
        }
        if neighbour_blocks_spill(ctx, row, c) {
            break;
        }
        widths.push(width);
        if widths.iter().sum::<f32>() > 10_000.0 {
            break;
        }
    }
    widths
}

fn neighbour_blocks_spill(ctx: &SpillCtx<'_>, row: u32, col: u32) -> bool {
    if merge_span(ctx.ws, row, col).is_some() {
        return true;
    }
    if let Some(cell) = find_cell(ctx.ws, row, col) {
        let (text, _) = formatted_cell_text(ctx.ws, ctx.lookup, cell, ctx.formulas);
        if !text.is_empty() {
            return true;
        }
        if cell_is_formatted_empty(ctx.ws, ctx.lookup, cell) {
            return true;
        }
    } else if column_style_blocks(ctx.ws, ctx.lookup, col) {
        return true;
    }
    false
}

fn cell_is_formatted_empty(ws: &Worksheet, lookup: &StyleLookup<'_>, cell: &Cell) -> bool {
    if cell.style_index.is_some() {
        return true;
    }
    fill_or_border_present(ws, lookup, cell)
}

fn column_style_blocks(ws: &Worksheet, lookup: &StyleLookup<'_>, col: u32) -> bool {
    let Some(styles) = lookup.styles else {
        return false;
    };
    let Some(idx) = column_style(ws, col) else {
        return false;
    };
    let Some(xf) = styles.cell_xfs.get(idx as usize) else {
        return false;
    };
    fill_visible(styles.fills.get(xf.fill_id as usize))
        || border_visible(styles.borders.get(xf.border_id as usize))
}

fn fill_or_border_present(ws: &Worksheet, lookup: &StyleLookup<'_>, cell: &Cell) -> bool {
    let Some(styles) = lookup.styles else {
        return false;
    };
    fill_visible(resolved_fill(ws, lookup, cell).or_else(|| {
        resolved_xf(ws, lookup, cell).and_then(|xf| styles.fills.get(xf.fill_id as usize))
    })) || border_visible(resolved_border(ws, lookup, cell))
}

fn fill_visible(fill: Option<&Fill>) -> bool {
    let Some(fill) = fill else {
        return false;
    };
    if fill.gradient.is_some() {
        return true;
    }
    !matches!(fill.pattern_type.as_str(), "none" | "")
}

fn border_visible(border: Option<&Border>) -> bool {
    let Some(border) = border else {
        return false;
    };
    [
        border.left.as_ref(),
        border.right.as_ref(),
        border.top.as_ref(),
        border.bottom.as_ref(),
        border.diagonal_up.as_ref(),
        border.diagonal_down.as_ref(),
    ]
    .into_iter()
    .flatten()
    .any(|edge| edge.style != "none" && !edge.style.is_empty())
}

fn for_each_origin_cell(ws: &Worksheet, mut f: impl FnMut(u32, u32, (u32, u32, u32, u32))) {
    let covered = merge_cover(ws);
    for row in &ws.rows {
        for cell in &row.cells {
            if covered.contains(&(cell.row, cell.col)) {
                continue;
            }
            let span = merge_span(ws, cell.row, cell.col)
                .unwrap_or((cell.row, cell.col, cell.row, cell.col));
            f(cell.row, cell.col, span);
        }
    }
    // Merged origins that have no stored cell still need fill/border from the origin.
    for merge in &ws.merge_cells {
        if find_cell(ws, merge.top, merge.left).is_none() {
            f(
                merge.top,
                merge.left,
                (merge.top, merge.left, merge.bottom, merge.right),
            );
        }
    }
}

fn merge_cover(ws: &Worksheet) -> std::collections::BTreeSet<(u32, u32)> {
    let mut set = std::collections::BTreeSet::new();
    for merge in &ws.merge_cells {
        for row in merge.top..=merge.bottom {
            for col in merge.left..=merge.right {
                if row != merge.top || col != merge.left {
                    set.insert((row, col));
                }
            }
        }
    }
    set
}

pub fn merge_span(ws: &Worksheet, row: u32, col: u32) -> Option<(u32, u32, u32, u32)> {
    ws.merge_cells.iter().find_map(|m| {
        if row >= m.top && row <= m.bottom && col >= m.left && col <= m.right {
            Some((m.top, m.left, m.bottom, m.right))
        } else {
            None
        }
    })
}

pub fn merge_or_cell_rect(ws: &Worksheet, grid: &SheetGrid, row: u32, col: u32) -> Rect {
    if let Some((t, l, b, r)) = merge_span(ws, row, col) {
        grid.range_rect(t, l, b, r)
    } else {
        grid.cell_rect(row, col)
    }
}

fn formatted_cell_text(
    ws: &Worksheet,
    lookup: &StyleLookup<'_>,
    cell: &Cell,
    formulas: &FormulaCache,
) -> (String, Option<Vec<xlsx_model::Run>>) {
    let xf = resolved_xf(ws, lookup, cell);
    let num_fmt_id = xf.map(|x| x.num_fmt_id).unwrap_or(0);
    let custom = lookup.styles.and_then(|styles| {
        styles
            .num_fmts
            .iter()
            .find(|fmt| fmt.num_fmt_id == num_fmt_id)
            .map(|fmt| fmt.format_code.as_str())
    });
    if matches!(cell.value, xlsx_model::CellValue::Empty)
        && let Some(value) = formulas.get(cell.row, cell.col)
    {
        return (formula_display(value, ws, custom, num_fmt_id), None);
    }
    cell_display_text_formatted(
        &cell.value,
        lookup.shared,
        ws.show_zeros,
        custom,
        num_fmt_id,
        ws.date1904,
    )
}

fn formula_display(
    value: &FormulaValue,
    ws: &Worksheet,
    custom: Option<&str>,
    num_fmt_id: u32,
) -> String {
    let code = crate::numfmt::resolve_format_code(num_fmt_id, custom);
    match value {
        FormulaValue::Empty => String::new(),
        FormulaValue::Number(n) => {
            if !ws.show_zeros && *n == 0.0 {
                String::new()
            } else {
                crate::numfmt::format_number(*n, &code, ws.date1904)
            }
        }
        FormulaValue::Text(s) => crate::numfmt::format_text(s, &code),
        FormulaValue::Bool(true) => "TRUE".into(),
        FormulaValue::Bool(false) => "FALSE".into(),
        FormulaValue::Error(e) => e.clone(),
    }
}

fn resolved_xf<'a>(ws: &Worksheet, lookup: &'a StyleLookup<'a>, cell: &Cell) -> Option<&'a CellXf> {
    let styles = lookup.styles?;
    let idx = cell
        .style_index
        .or_else(|| column_style(ws, cell.col))
        .unwrap_or(0);
    styles.cell_xfs.get(idx as usize)
}

fn column_style(ws: &Worksheet, col: u32) -> Option<u32> {
    ws.col_style_ranges
        .iter()
        .rev()
        .find(|r| col >= r.min && col <= r.max)
        .map(|r| r.style_index)
}

fn resolved_font<'a>(lookup: &'a StyleLookup<'a>, xf: Option<&CellXf>) -> Option<&'a Font> {
    let styles = lookup.styles?;
    let id = xf.map(|x| x.font_id).unwrap_or(0);
    styles.fonts.get(id as usize)
}

fn resolved_fill<'a>(ws: &Worksheet, lookup: &'a StyleLookup<'a>, cell: &Cell) -> Option<&'a Fill> {
    let styles = lookup.styles?;
    let xf = resolved_xf(ws, lookup, cell)?;
    styles.fills.get(xf.fill_id as usize)
}

fn resolved_border<'a>(
    ws: &Worksheet,
    lookup: &'a StyleLookup<'a>,
    cell: &Cell,
) -> Option<&'a Border> {
    let styles = lookup.styles?;
    let xf = resolved_xf(ws, lookup, cell)?;
    styles.borders.get(xf.border_id as usize)
}

fn paint_fill(cmds: &mut Vec<DrawCmd>, rect: Rect, fill: &Fill) {
    if let Some(gradient) = &fill.gradient {
        if let Some(stop) = gradient.stops.first()
            && let Some(color) = parse_color_str(&stop.color)
        {
            cmds.push(DrawCmd::FillRect { rect, color });
        }
        return;
    }
    match fill.pattern_type.as_str() {
        "none" | "" => {}
        "solid" => {
            if let Some(color) = fill.fg_color.as_deref().and_then(parse_color_str) {
                cmds.push(DrawCmd::FillRect { rect, color });
            }
        }
        _ => {
            if let Some(bg) = fill.bg_color.as_deref().and_then(parse_color_str) {
                cmds.push(DrawCmd::FillRect { rect, color: bg });
            }
            if let Some(fg) = fill.fg_color.as_deref().and_then(parse_color_str) {
                // Pattern approximation: light hatch of fg over bg.
                let step = 4.0;
                let mut x = rect.origin.x;
                while x < rect.right() {
                    cmds.push(DrawCmd::Line {
                        from: Point {
                            x,
                            y: rect.origin.y,
                        },
                        to: Point {
                            x: (x + rect.height).min(rect.right()),
                            y: rect.bottom(),
                        },
                        color: fg,
                        width: 0.4,
                    });
                    x += step;
                }
            }
        }
    }
}

fn stroke_edge(cmds: &mut Vec<DrawCmd>, edge: Option<&BorderEdge>, from: Point, to: Point) {
    let Some(edge) = edge else {
        return;
    };
    if edge.style == "none" || edge.style.is_empty() {
        return;
    }
    let (width, dash) = border_style(&edge.style);
    let color = parse_color(edge.color.as_deref(), Color::BLACK);
    if edge.style == "double" {
        stroke_double(cmds, from, to, color);
    } else if dash.is_empty() {
        cmds.push(DrawCmd::Line {
            from,
            to,
            color,
            width,
        });
    } else {
        cmds.push(DrawCmd::StrokePath {
            segs: vec![
                miruoffice_core::PathSeg::MoveTo(from),
                miruoffice_core::PathSeg::LineTo(to),
            ],
            color,
            width,
            dash,
        });
    }
}

fn stroke_double(cmds: &mut Vec<DrawCmd>, from: Point, to: Point, color: Color) {
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let len = (dx * dx + dy * dy).sqrt().max(0.001);
    // Two hairlines with a visible gap, matching Excel's double rule.
    // 1.35 pt offset keeps the strokes from merging into one thick band
    // at 1x capture zoom.
    let ox = -dy / len * 1.35;
    let oy = dx / len * 1.35;
    for sign in [-1.0_f32, 1.0] {
        cmds.push(DrawCmd::Line {
            from: Point {
                x: from.x + ox * sign,
                y: from.y + oy * sign,
            },
            to: Point {
                x: to.x + ox * sign,
                y: to.y + oy * sign,
            },
            color,
            width: 0.7,
        });
    }
}

fn border_style(style: &str) -> (f32, Vec<f32>) {
    match style {
        "hair" => (0.25, Vec::new()),
        "thin" => (0.5, Vec::new()),
        "medium" => (1.25, Vec::new()),
        "thick" => (2.0, Vec::new()),
        "double" => (1.5, Vec::new()),
        "dashed" | "mediumDashed" => (0.75, vec![3.0, 2.0]),
        "dotted" => (0.75, vec![1.0, 1.0]),
        "dashDot" | "mediumDashDot" => (0.75, vec![3.0, 2.0, 1.0, 2.0]),
        "dashDotDot" | "mediumDashDotDot" => (0.75, vec![3.0, 2.0, 1.0, 2.0, 1.0, 2.0]),
        "slantDashDot" => (1.0, vec![3.0, 2.0, 1.0, 2.0]),
        _ => (0.5, Vec::new()),
    }
}

fn horizontal_align(xf: Option<&CellXf>, numeric: bool) -> &'static str {
    match xf.and_then(|x| x.align_h.as_deref()) {
        Some("center") => "center",
        Some("right") => "right",
        Some("left") => "left",
        Some("justify") | Some("distributed") | Some("centerContinuous") => "center",
        Some("fill") => "left",
        _ => {
            if numeric {
                "right"
            } else {
                "left"
            }
        }
    }
}

fn is_number(cell: &Cell, formulas: &FormulaCache) -> bool {
    if matches!(cell.value, xlsx_model::CellValue::Number { .. }) {
        return true;
    }
    matches!(
        formulas.get(cell.row, cell.col),
        Some(FormulaValue::Number(_))
    )
}

fn parse_a1(cref: &str) -> Option<(u32, u32)> {
    let cref = cref.split('!').next_back().unwrap_or(cref);
    let mut col = 0u32;
    let mut i = 0;
    let bytes = cref.as_bytes();
    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
        if i >= 3 {
            return None;
        }
        col = col
            .checked_mul(26)?
            .checked_add(u32::from(bytes[i].to_ascii_uppercase() - b'A' + 1))?;
        i += 1;
    }
    let row: u32 = cref[i..].parse().ok()?;
    if col == 0 || col > 16_384 || row == 0 {
        None
    } else {
        Some((row, col))
    }
}
