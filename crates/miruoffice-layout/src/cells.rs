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
    // One line per column/row, split only where a merge interior crosses
    // it. Emitting a segment per cell (and scanning every merge per cell)
    // made a sheet whose used extent reaches far rows/columns produce
    // millions of commands and freeze the preview.
    let width = grid.col_left_or_default(max_col) + grid.col_width_or_default(max_col);
    let height = grid.sheet_size().1;
    let rows = max_row.min(grid.max_row);

    // Vertical edges crossed by a merge interior: col -> row intervals.
    let mut v_gaps: std::collections::BTreeMap<u32, Vec<(u32, u32)>> =
        std::collections::BTreeMap::new();
    let mut h_gaps: std::collections::BTreeMap<u32, Vec<(u32, u32)>> =
        std::collections::BTreeMap::new();
    for m in &ws.merge_cells {
        for col in (m.left + 1)..=m.right.min(max_col) {
            v_gaps.entry(col).or_default().push((m.top, m.bottom));
        }
        for row in (m.top + 1)..=m.bottom.min(rows) {
            h_gaps.entry(row).or_default().push((m.left, m.right));
        }
    }

    for col in 1..=max_col {
        let x = grid.col_left_or_default(col);
        for (y0, y1) in segments(1, rows, v_gaps.get(&col), |r| {
            (grid.row_top(r), grid.row_top(r) + grid.row_height(r))
        }) {
            cmds.push(DrawCmd::Line {
                from: Point { x, y: y0 },
                to: Point { x, y: y1 },
                color: GRIDLINE,
                width: 0.5,
            });
        }
    }
    cmds.push(DrawCmd::Line {
        from: Point { x: width, y: 0.0 },
        to: Point {
            x: width,
            y: height,
        },
        color: GRIDLINE,
        width: 0.5,
    });
    for row in 1..=rows {
        let y = grid.row_top(row);
        for (x0, x1) in segments(1, max_col, h_gaps.get(&row), |c| {
            (
                grid.col_left_or_default(c),
                grid.col_left_or_default(c) + grid.col_width_or_default(c),
            )
        }) {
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

/// Visible spans of `[first, last]` (in cell units, mapped to points by
/// `span`) with the gap intervals removed. Adjacent cells merge into one
/// segment; zero-height/width cells contribute nothing.
fn segments(
    first: u32,
    last: u32,
    gaps: Option<&Vec<(u32, u32)>>,
    span: impl Fn(u32) -> (f32, f32),
) -> Vec<(f32, f32)> {
    if last < first {
        return Vec::new();
    }
    let mut blocked: Vec<(u32, u32)> = gaps.cloned().unwrap_or_default();
    blocked.sort_unstable();
    let mut out: Vec<(f32, f32)> = Vec::new();
    let mut cursor = first;
    let push_run = |from: u32, to: u32, out: &mut Vec<(f32, f32)>| {
        if from > to {
            return;
        }
        let (a, _) = span(from);
        let (_, b) = span(to);
        if b > a {
            out.push((a, b));
        }
    };
    for (gap_top, gap_bottom) in blocked {
        if gap_bottom < cursor {
            continue;
        }
        if gap_top > last {
            break;
        }
        if gap_top > cursor {
            push_run(cursor, (gap_top - 1).min(last), &mut out);
        }
        cursor = cursor.max(gap_bottom.saturating_add(1));
        if cursor > last {
            return out;
        }
    }
    push_run(cursor, last, &mut out);
    out
}

pub fn draw_fills(
    cmds: &mut Vec<DrawCmd>,
    ws: &Worksheet,
    grid: &SheetGrid,
    lookup: &StyleLookup<'_>,
    cf: &std::collections::BTreeMap<(u32, u32), CfPaint>,
) {
    for_each_origin_cell(ws, |row, col, cell, rect_rows| {
        let rect = grid.range_rect(rect_rows.0, rect_rows.1, rect_rows.2, rect_rows.3);
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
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
    // A merged range's outline is stored per covered cell, not on the
    // origin: Excel writes the right edge on the rightmost covered cell,
    // the bottom edge on the bottom row, and so on, while the origin
    // typically carries only its left/top (and, for a one-row merge,
    // bottom) edges. Drawing only the origin's border over the merged
    // rect therefore dropped the right (and multi-row bottom) outline.
    // Draw each stored cell's edges that lie on its merge's perimeter,
    // segment by segment; interior edges of covered cells stay hidden.
    // Stored-cell counts per merge side, for the origin-only fallback
    // below: [left, right, top, bottom].
    let mut side_cells = vec![[0u32; 4]; ws.merge_cells.len()];
    for row in &ws.rows {
        for cell in &row.cells {
            let merge_idx = ws.merge_cells.iter().position(|m| {
                cell.row >= m.top
                    && cell.row <= m.bottom
                    && cell.col >= m.left
                    && cell.col <= m.right
            });
            let (rect, sides) = match merge_idx {
                Some(idx) => {
                    let m = &ws.merge_cells[idx];
                    let sides = [
                        cell.col == m.left,
                        cell.col == m.right,
                        cell.row == m.top,
                        cell.row == m.bottom,
                    ];
                    for (count, on_side) in side_cells[idx].iter_mut().zip(sides) {
                        if on_side {
                            *count += 1;
                        }
                    }
                    (grid.cell_rect(cell.row, cell.col), sides)
                }
                None => (grid.cell_rect(cell.row, cell.col), [true; 4]),
            };
            if rect.width <= 0.0 || rect.height <= 0.0 {
                continue;
            }
            let Some(border) = resolved_border(ws, lookup, cell) else {
                continue;
            };
            if sides[0] {
                stroke_edge(
                    cmds,
                    border.left.as_ref(),
                    rect.origin,
                    Point {
                        x: rect.origin.x,
                        y: rect.bottom(),
                    },
                );
            }
            if sides[1] {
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
            }
            if sides[2] {
                stroke_edge(
                    cmds,
                    border.top.as_ref(),
                    rect.origin,
                    Point {
                        x: rect.right(),
                        y: rect.origin.y,
                    },
                );
            }
            if sides[3] {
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
            }
            // Diagonals belong to the origin (or the single cell) and span
            // the whole merged rect.
            let is_origin = merge_idx.is_none_or(|idx| {
                let m = &ws.merge_cells[idx];
                cell.row == m.top && cell.col == m.left
            });
            if is_origin {
                let rect = match merge_idx {
                    Some(idx) => {
                        let m = &ws.merge_cells[idx];
                        grid.range_rect(m.top, m.left, m.bottom, m.right)
                    }
                    None => rect,
                };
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
            }
        }
    }
    // Some producers store only the origin cell, with the full outline on
    // it and no covered cells at all. When a side has no stored cells
    // beyond the origin, fall back to the origin's edge for that side so
    // those files keep their outline.
    for (idx, m) in ws.merge_cells.iter().enumerate() {
        let Some(origin) = find_cell(ws, m.top, m.left) else {
            continue;
        };
        let Some(border) = resolved_border(ws, lookup, origin) else {
            continue;
        };
        let rect = grid.range_rect(m.top, m.left, m.bottom, m.right);
        if rect.width <= 0.0 || rect.height <= 0.0 {
            continue;
        }
        let counts = side_cells[idx];
        if counts[0] <= 1 && m.bottom > m.top {
            stroke_edge(
                cmds,
                border.left.as_ref(),
                rect.origin,
                Point {
                    x: rect.origin.x,
                    y: rect.bottom(),
                },
            );
        }
        if counts[1] == 0 || (counts[1] <= 1 && m.bottom > m.top) {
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
        }
        if counts[2] <= 1 && m.right > m.left {
            stroke_edge(
                cmds,
                border.top.as_ref(),
                rect.origin,
                Point {
                    x: rect.right(),
                    y: rect.origin.y,
                },
            );
        }
        if counts[3] == 0 || (counts[3] <= 1 && m.right > m.left) {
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
        }
    }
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

    for_each_origin_cell(ws, |row, col, cell, span| {
        let rect = grid.range_rect(span.0, span.1, span.2, span.3);
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        if cf.get(&(row, col)).is_some_and(|p| p.hide_value) {
            return;
        }
        let Some(cell) = cell else {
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

        // Fill/justify/distributed handle the text inside the cell in
        // Excel; they never spill into neighbours.
        let align_spills = !matches!(
            xf.and_then(|x| x.align_h.as_deref()),
            Some("fill" | "justify" | "distributed")
        );
        let can_spill = align_spills
            && !wrap
            && !shrink
            && !stacked
            && !rotated
            && !numeric
            && span.1 == span.3
            && needed > box_rect.width;
        let clip_rect = if can_spill {
            spill_clip_rect(
                &SpillCtx { ws, grid, formulas },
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
    // Excel spills over a neighbour that holds no content, whatever
    // formatting it carries: a stored cell with only a style index, fill,
    // border, font or number format (the usual shape of an "empty" cell in
    // a formatted range, and of a column style) does not block. What does
    // block is content that merely looks empty: a space or other invisible
    // text, a formula (including one returning ""), and a value hidden by
    // the number format or by show_zeros being off. Those all leave a
    // non-Empty value or a formula on the cell, so test that, not the
    // formatted display text.
    match find_cell(ctx.ws, row, col) {
        Some(cell) => {
            cell.formula.is_some()
                || !matches!(cell.value, xlsx_model::CellValue::Empty)
                || ctx.formulas.get(row, col).is_some()
        }
        None => false,
    }
}

fn for_each_origin_cell(
    ws: &Worksheet,
    mut f: impl FnMut(u32, u32, Option<&Cell>, (u32, u32, u32, u32)),
) {
    // No merge-area expansion: a merge spanning a huge rectangle used to
    // materialise every covered coordinate, three times per layout.
    for row in &ws.rows {
        for cell in &row.cells {
            let span = merge_span(ws, cell.row, cell.col)
                .unwrap_or((cell.row, cell.col, cell.row, cell.col));
            if span.0 != cell.row || span.1 != cell.col {
                continue;
            }
            f(cell.row, cell.col, Some(cell), span);
        }
    }
    // Merged origins that have no stored cell still need fill/border from the origin.
    for merge in &ws.merge_cells {
        if find_cell(ws, merge.top, merge.left).is_none() {
            f(
                merge.top,
                merge.left,
                None,
                (merge.top, merge.left, merge.bottom, merge.right),
            );
        }
    }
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
