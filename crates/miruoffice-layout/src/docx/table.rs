//! Table grid, merges, borders, and row measurement.
//!
//! Grid placement and merge handling follow the silurus TypeScript table
//! layout (`upstream-silurus/packages/docx/src/layout/table.ts`): columns
//! come from `tblGrid`, `gridSpan` widens a cell, and `vMerge` continues a
//! cell down the grid. MIT, already noticed.

use docx_model::{
    BorderSpec, CellElement, DocTable, DocTableCell, DocTableRow, TableWidthAcquisitionWire,
};
use miruoffice_core::{Color, DrawCmd, Point, Rect};

use super::line::{
    LaidParagraph, ParaLayoutCtx, layout_paragraph, paint_anchors, paint_paragraph,
    paragraph_height,
};
use crate::color::parse_color;

#[derive(Clone)]
pub(crate) struct LaidCell {
    pub col: usize,
    pub span: usize,
    pub v_merge: Option<bool>,
    pub paragraphs: Vec<LaidCellBlock>,
    pub background: Option<Color>,
    pub v_align: String,
    pub borders: CellPaintBorders,
    pub margin: [f32; 4],
    pub raw_top: Option<BorderSpec>,
    pub raw_bottom: Option<BorderSpec>,
    pub raw_left: Option<BorderSpec>,
    pub raw_right: Option<BorderSpec>,
}

#[derive(Clone)]
pub(crate) enum LaidCellBlock {
    Paragraph(LaidParagraph),
    Nested(LaidTable),
}

#[derive(Clone)]
pub(crate) struct CellPaintBorders {
    pub top: Option<BorderPaint>,
    pub bottom: Option<BorderPaint>,
    pub left: Option<BorderPaint>,
    pub right: Option<BorderPaint>,
}

#[derive(Clone)]
pub(crate) struct BorderPaint {
    pub width: f32,
    pub color: Color,
    pub style: String,
}

#[derive(Clone)]
pub(crate) struct LaidRow {
    pub cells: Vec<LaidCell>,
    pub height: f32,
    pub is_header: bool,
}

#[derive(Clone)]
pub(crate) struct LaidTable {
    pub col_widths: Vec<f32>,
    pub rows: Vec<LaidRow>,
    pub x: f32,
    pub spacing: f32,
    pub outer: CellPaintBorders,
    pub margin_top: f32,
}

pub(crate) fn layout_table(table: &DocTable, ctx: &mut ParaLayoutCtx<'_>, x: f32) -> LaidTable {
    let mut col_widths: Vec<f32> = table.col_widths.iter().map(|w| *w as f32).collect();
    if col_widths.is_empty() {
        let cols = table
            .rows
            .iter()
            .map(|r| {
                r.grid_before as usize
                    + r.cells
                        .iter()
                        .map(|c| c.col_span.max(1) as usize)
                        .sum::<usize>()
                    + r.grid_after as usize
            })
            .max()
            .unwrap_or(1)
            .max(1);
        let each = (ctx.content_width / cols as f32).max(12.0);
        col_widths = vec![each; cols];
    }
    let spacing = table_spacing_pt(table);
    let mut width: f32 = col_widths.iter().sum();
    if spacing > 0.0 {
        width += spacing * (col_widths.len() as f32 + 1.0);
    }
    if width > ctx.content_width + 0.5 && width > 1.0 {
        let scale = (ctx.content_width / width).min(1.0);
        for w in &mut col_widths {
            *w *= scale;
        }
        width = col_widths.iter().sum::<f32>()
            + if spacing > 0.0 {
                spacing * (col_widths.len() as f32 + 1.0)
            } else {
                0.0
            };
    }
    let table_x = match table.jc.as_str() {
        "center" => x + ((ctx.content_width - width) / 2.0).max(0.0),
        "right" => x + (ctx.content_width - width).max(0.0),
        _ => x + table.tbl_ind.unwrap_or(0.0) as f32,
    };

    let default_margin = [
        table.cell_margin_top as f32,
        table.cell_margin_right as f32,
        table.cell_margin_bottom as f32,
        table.cell_margin_left as f32,
    ];

    let mut rows = Vec::new();
    for row in &table.rows {
        rows.push(layout_row(table, row, &col_widths, default_margin, ctx));
    }
    resolve_vmerge_heights(&mut rows);
    resolve_border_conflicts(table, &mut rows);
    LaidTable {
        col_widths,
        rows,
        x: table_x,
        spacing,
        outer: CellPaintBorders {
            top: border_paint(table.borders.top.as_ref()),
            bottom: border_paint(table.borders.bottom.as_ref()),
            left: border_paint(table.borders.left.as_ref()),
            right: border_paint(table.borders.right.as_ref()),
        },
        margin_top: ctx.margin_top,
    }
}

fn layout_row(
    table: &DocTable,
    row: &DocTableRow,
    col_widths: &[f32],
    default_margin: [f32; 4],
    ctx: &mut ParaLayoutCtx<'_>,
) -> LaidRow {
    let mut col = row.grid_before as usize;
    let mut cells = Vec::new();
    let mut max_h: f32 = 0.0;
    for cell in &row.cells {
        let span = cell.col_span.max(1) as usize;
        let cell_w: f32 = col_widths.iter().skip(col).take(span).sum();
        let margin = [
            cell.margin_top.unwrap_or(default_margin[0] as f64) as f32,
            cell.margin_right.unwrap_or(default_margin[1] as f64) as f32,
            cell.margin_bottom.unwrap_or(default_margin[2] as f64) as f32,
            cell.margin_left.unwrap_or(default_margin[3] as f64) as f32,
        ];
        let spacing = table_spacing_pt(table);
        let inner_w = (cell_w - margin[1] - margin[3]).max(8.0);
        let _ = spacing;
        let saved_left = ctx.content_left;
        let saved_width = ctx.content_width;
        ctx.content_left = 0.0;
        ctx.content_width = inner_w;
        let mut blocks = Vec::new();
        let mut content_h = 0.0;
        if cell.v_merge != Some(false) {
            for item in &cell.content {
                match item {
                    CellElement::Paragraph(p) => {
                        let laid = layout_paragraph(p, ctx);
                        content_h += paragraph_height(&laid);
                        blocks.push(LaidCellBlock::Paragraph(laid));
                    }
                    CellElement::Table(nested) => {
                        let mut laid = layout_table(nested, ctx, 0.0);
                        fit_nested_table(&mut laid, inner_w);
                        content_h += table_height(&laid);
                        blocks.push(LaidCellBlock::Nested(laid));
                    }
                }
            }
        }
        ctx.content_left = saved_left;
        ctx.content_width = saved_width;
        let mut height = content_h + margin[0] + margin[2];
        if let Some(rh) = row.row_height {
            match row.row_height_rule.as_str() {
                "exact" => height = rh as f32,
                "atLeast" => height = height.max(rh as f32),
                _ => {}
            }
        }
        max_h = max_h.max(height);
        cells.push(LaidCell {
            col,
            span,
            v_merge: cell.v_merge,
            paragraphs: blocks,
            background: cell
                .background
                .as_deref()
                .and_then(crate::color::parse_color_str),
            v_align: if cell.v_align.is_empty() {
                "top".into()
            } else {
                cell.v_align.clone()
            },
            borders: cell_borders(table, cell),
            margin,
            raw_top: cell.borders.top.clone(),
            raw_bottom: cell.borders.bottom.clone(),
            raw_left: cell.borders.left.clone(),
            raw_right: cell.borders.right.clone(),
        });
        col += span;
    }
    if let Some(rh) = row.row_height
        && row.row_height_rule == "exact"
    {
        max_h = rh as f32;
    } else if let Some(rh) = row.row_height
        && row.row_height_rule == "atLeast"
    {
        max_h = max_h.max(rh as f32);
    }
    let spacing = table_spacing_pt(table);
    LaidRow {
        cells,
        height: max_h.max(8.0) + if spacing > 0.0 { spacing } else { 0.0 },
        is_header: row.is_header,
    }
}

fn resolve_vmerge_heights(rows: &mut [LaidRow]) {
    // Continuation cells contribute no extra height; the start cell's visual
    // height is the sum of spanned rows, applied at paint time.
    let _ = rows;
}

fn cell_borders(table: &DocTable, cell: &DocTableCell) -> CellPaintBorders {
    CellPaintBorders {
        top: border_paint(
            cell.borders
                .top
                .as_ref()
                .or(table.borders.top.as_ref())
                .or(table.borders.inside_h.as_ref()),
        ),
        bottom: border_paint(
            cell.borders
                .bottom
                .as_ref()
                .or(table.borders.bottom.as_ref())
                .or(table.borders.inside_h.as_ref()),
        ),
        left: border_paint(
            cell.borders
                .left
                .as_ref()
                .or(table.borders.left.as_ref())
                .or(table.borders.inside_v.as_ref()),
        ),
        right: border_paint(
            cell.borders
                .right
                .as_ref()
                .or(table.borders.right.as_ref())
                .or(table.borders.inside_v.as_ref()),
        ),
    }
}

fn border_paint(spec: Option<&BorderSpec>) -> Option<BorderPaint> {
    let spec = spec?;
    if spec.style == "nil" || spec.style == "none" || spec.width <= 0.0 {
        return None;
    }
    Some(BorderPaint {
        width: spec.width as f32,
        color: parse_color(spec.color.as_deref(), Color::BLACK),
        style: spec.style.clone(),
    })
}

pub(crate) fn table_height(table: &LaidTable) -> f32 {
    let rows: f32 = table.rows.iter().map(|r| r.height).sum();
    if table.spacing > 0.0 {
        rows + table.spacing
    } else {
        rows
    }
}

pub(crate) fn table_width(table: &LaidTable) -> f32 {
    let cols: f32 = table.col_widths.iter().sum();
    if table.spacing > 0.0 {
        cols + table.spacing * (table.col_widths.len() as f32 + 1.0)
    } else {
        cols
    }
}

fn fit_nested_table(table: &mut LaidTable, max_w: f32) {
    let width = table_width(table);
    if width <= max_w + 0.5 || width <= 1.0 {
        return;
    }
    let scale = max_w / width;
    for w in &mut table.col_widths {
        *w *= scale;
    }
}

fn table_spacing_pt(table: &DocTable) -> f32 {
    table
        .table_layout
        .cell_spacing
        .as_ref()
        .map(width_wire_pt)
        .unwrap_or(0.0)
        .max(0.0)
}

fn width_wire_pt(wire: &TableWidthAcquisitionWire) -> f32 {
    let Some(raw) = wire.value.as_deref() else {
        return 0.0;
    };
    let n: f64 = raw.parse().unwrap_or(0.0);
    match wire.kind.as_deref() {
        Some("dxa") | None => (n / 20.0) as f32,
        Some("pt") => n as f32,
        _ => (n / 20.0) as f32,
    }
}

pub(crate) fn paint_row(table: &LaidTable, row_index: usize, y: f32, cmds: &mut Vec<DrawCmd>) {
    let Some(row) = table.rows.get(row_index) else {
        return;
    };
    let spacing = table.spacing;
    let y = if spacing > 0.0 { y + spacing } else { y };
    if spacing > 0.0 && row_index == 0 {
        let h = table_height(table);
        let w = table_width(table);
        paint_cell_borders(cmds, Rect::new(table.x, y - spacing, w, h), &table.outer);
    }
    for cell in &row.cells {
        if cell.v_merge == Some(false) {
            continue;
        }
        let mut x = table.x + table.col_widths.iter().take(cell.col).sum::<f32>();
        if spacing > 0.0 {
            x += spacing * (cell.col as f32 + 1.0);
        }
        let w: f32 = table.col_widths.iter().skip(cell.col).take(cell.span).sum();
        let mut h = row.height + vmerge_span_extra(table, row_index, cell.col);
        if spacing > 0.0 {
            h = (h - spacing).max(4.0);
        }
        let rect = Rect::new(x, y, w, h);
        if let Some(bg) = cell.background {
            cmds.push(DrawCmd::FillRect { rect, color: bg });
        }
        paint_cell_borders(cmds, rect, &cell.borders);
        let inner_x = x + cell.margin[3];
        let inner_w = (w - cell.margin[1] - cell.margin[3]).max(4.0);
        let content_h: f32 = cell
            .paragraphs
            .iter()
            .map(|b| match b {
                LaidCellBlock::Paragraph(p) => paragraph_height(p),
                LaidCellBlock::Nested(t) => table_height(t),
            })
            .sum();
        let mut cy = y + cell.margin[0];
        match cell.v_align.as_str() {
            "center" => cy += ((h - cell.margin[0] - cell.margin[2] - content_h) / 2.0).max(0.0),
            "bottom" => cy += (h - cell.margin[0] - cell.margin[2] - content_h).max(0.0),
            _ => {}
        }
        for block in &cell.paragraphs {
            match block {
                LaidCellBlock::Paragraph(p) => {
                    let mut shifted = p.clone();
                    shifted.content_left = inner_x;
                    shifted.content_width = inner_w;
                    paint_paragraph(&shifted, cy, cmds);
                    let mut anchors = p.anchors.clone();
                    for a in &mut anchors {
                        if a.layout_in_cell {
                            a.x = (x + w - a.width).max(x);
                            a.y = y;
                            a.y_from_para = false;
                            a.y_from_margin = false;
                            a.y_from_page = true;
                        }
                    }
                    paint_anchors(&anchors, cy, table.margin_top, cmds);
                    cy += paragraph_height(p);
                }
                LaidCellBlock::Nested(t) => {
                    let mut nested = t.clone();
                    nested.x += inner_x;
                    nested.margin_top = table.margin_top;
                    let mut ty = cy;
                    for (i, nrow) in nested.rows.iter().enumerate() {
                        paint_row(&nested, i, ty, cmds);
                        ty += nrow.height;
                    }
                    cy += table_height(&nested);
                }
            }
        }
    }
}

fn paint_cell_borders(cmds: &mut Vec<DrawCmd>, rect: Rect, borders: &CellPaintBorders) {
    if let Some(b) = &borders.top {
        paint_border_edge(
            cmds,
            Point {
                x: rect.origin.x,
                y: rect.origin.y,
            },
            Point {
                x: rect.right(),
                y: rect.origin.y,
            },
            b,
            true,
        );
    }
    if let Some(b) = &borders.bottom {
        paint_border_edge(
            cmds,
            Point {
                x: rect.origin.x,
                y: rect.bottom(),
            },
            Point {
                x: rect.right(),
                y: rect.bottom(),
            },
            b,
            true,
        );
    }
    if let Some(b) = &borders.left {
        paint_border_edge(
            cmds,
            Point {
                x: rect.origin.x,
                y: rect.origin.y,
            },
            Point {
                x: rect.origin.x,
                y: rect.bottom(),
            },
            b,
            false,
        );
    }
    if let Some(b) = &borders.right {
        paint_border_edge(
            cmds,
            Point {
                x: rect.right(),
                y: rect.origin.y,
            },
            Point {
                x: rect.right(),
                y: rect.bottom(),
            },
            b,
            false,
        );
    }
}

fn paint_border_edge(
    cmds: &mut Vec<DrawCmd>,
    from: Point,
    to: Point,
    border: &BorderPaint,
    horizontal: bool,
) {
    let rails = compound_rail_offsets(&border.style, border.width.max(0.5));
    for offset in rails {
        let (dx, dy) = if horizontal {
            (0.0, offset)
        } else {
            (offset, 0.0)
        };
        cmds.push(DrawCmd::Line {
            from: Point {
                x: from.x + dx,
                y: from.y + dy,
            },
            to: Point {
                x: to.x + dx,
                y: to.y + dy,
            },
            color: border.color,
            width: (border.width / compound_rail_count(&border.style) as f32).max(0.5),
        });
    }
}

fn compound_rail_count(style: &str) -> usize {
    match style {
        "double" | "doubleWave" => 2,
        "triple" => 3,
        "thinThickSmallGap" | "thickThinSmallGap" | "thinThickThinSmallGap" => 2,
        _ => 1,
    }
}

fn compound_rail_offsets(style: &str, width: f32) -> Vec<f32> {
    match compound_rail_count(style) {
        2 => vec![-width * 0.6, width * 0.6],
        3 => vec![-width * 0.8, 0.0, width * 0.8],
        _ => vec![0.0],
    }
}

#[derive(Clone)]
enum EdgeKind {
    Omitted,
    Inherited(BorderSpec),
    Nil,
    Explicit(BorderSpec),
}

fn classify_edge(raw: Option<&BorderSpec>, fallback: Option<&BorderSpec>) -> EdgeKind {
    if let Some(spec) = raw {
        if spec.style == "nil" {
            return EdgeKind::Nil;
        }
        if spec.style == "none" {
            return EdgeKind::Omitted;
        }
        return EdgeKind::Explicit(spec.clone());
    }
    if let Some(spec) = fallback
        && spec.style != "nil"
        && spec.style != "none"
        && spec.width > 0.0
    {
        return EdgeKind::Inherited(spec.clone());
    }
    EdgeKind::Omitted
}

fn style_rank(style: &str) -> i32 {
    match style {
        "triple" => 8,
        "double" | "doubleWave" => 7,
        "thick" => 6,
        "single" => 5,
        "dashed" | "dashSmallGap" | "dotDash" | "dotDotDash" => 3,
        "dotted" => 2,
        _ => 4,
    }
}

fn pick_border(a: &BorderSpec, b: &BorderSpec) -> BorderSpec {
    if (a.width - b.width).abs() > 0.05 {
        if a.width >= b.width {
            a.clone()
        } else {
            b.clone()
        }
    } else if style_rank(&a.style) >= style_rank(&b.style) {
        a.clone()
    } else {
        b.clone()
    }
}

fn resolve_conflict(a: EdgeKind, b: EdgeKind) -> Option<BorderPaint> {
    match (a, b) {
        (EdgeKind::Explicit(x), EdgeKind::Explicit(y)) => border_paint(Some(&pick_border(&x, &y))),
        (EdgeKind::Explicit(x), _) | (_, EdgeKind::Explicit(x)) => border_paint(Some(&x)),
        (EdgeKind::Inherited(x), EdgeKind::Inherited(y)) => {
            border_paint(Some(&pick_border(&x, &y)))
        }
        (EdgeKind::Inherited(x), EdgeKind::Omitted)
        | (EdgeKind::Omitted, EdgeKind::Inherited(x)) => border_paint(Some(&x)),
        (EdgeKind::Nil, _) | (_, EdgeKind::Nil) => None,
        _ => None,
    }
}

fn resolve_border_conflicts(table: &DocTable, rows: &mut [LaidRow]) {
    let row_count = rows.len();
    for r in 0..row_count {
        let cell_count = rows[r].cells.len();
        for c in 0..cell_count {
            let col = rows[r].cells[c].col;
            let span = rows[r].cells[c].span;
            let first_row = r == 0;
            let last_row = r + 1 == row_count;
            let first_col = col == 0;
            let last_col = col + span >= table.col_widths.len().max(1)
                || rows[r]
                    .cells
                    .last()
                    .is_some_and(|last| last.col == col && c + 1 == cell_count);

            let top_fb = if first_row {
                table.borders.top.as_ref()
            } else {
                table.borders.inside_h.as_ref()
            };
            let bottom_fb = if last_row {
                table.borders.bottom.as_ref()
            } else {
                table.borders.inside_h.as_ref()
            };
            let left_fb = if first_col {
                table.borders.left.as_ref()
            } else {
                table.borders.inside_v.as_ref()
            };
            let right_fb = if last_col {
                table.borders.right.as_ref()
            } else {
                table.borders.inside_v.as_ref()
            };

            let top = classify_edge(rows[r].cells[c].raw_top.as_ref(), top_fb);
            let bottom = classify_edge(rows[r].cells[c].raw_bottom.as_ref(), bottom_fb);
            let left = classify_edge(rows[r].cells[c].raw_left.as_ref(), left_fb);
            let right = classify_edge(rows[r].cells[c].raw_right.as_ref(), right_fb);

            let top_resolved = if first_row {
                resolve_conflict(top, EdgeKind::Omitted)
            } else {
                let neighbor = rows[r - 1]
                    .cells
                    .iter()
                    .find(|n| n.col <= col && col < n.col + n.span)
                    .map(|n| classify_edge(n.raw_bottom.as_ref(), table.borders.inside_h.as_ref()))
                    .unwrap_or(EdgeKind::Omitted);
                resolve_conflict(top, neighbor)
            };
            let bottom_resolved = if last_row {
                resolve_conflict(bottom, EdgeKind::Omitted)
            } else {
                let neighbor = rows[r + 1]
                    .cells
                    .iter()
                    .find(|n| n.col <= col && col < n.col + n.span)
                    .map(|n| classify_edge(n.raw_top.as_ref(), table.borders.inside_h.as_ref()))
                    .unwrap_or(EdgeKind::Omitted);
                resolve_conflict(bottom, neighbor)
            };
            let left_resolved = if first_col {
                resolve_conflict(left, EdgeKind::Omitted)
            } else {
                let neighbor = rows[r]
                    .cells
                    .iter()
                    .find(|n| n.col + n.span == col)
                    .map(|n| classify_edge(n.raw_right.as_ref(), table.borders.inside_v.as_ref()))
                    .unwrap_or(EdgeKind::Omitted);
                resolve_conflict(left, neighbor)
            };
            let right_resolved = if last_col {
                resolve_conflict(right, EdgeKind::Omitted)
            } else {
                let neighbor = rows[r]
                    .cells
                    .iter()
                    .find(|n| n.col == col + span)
                    .map(|n| classify_edge(n.raw_left.as_ref(), table.borders.inside_v.as_ref()))
                    .unwrap_or(EdgeKind::Omitted);
                resolve_conflict(right, neighbor)
            };

            rows[r].cells[c].borders = CellPaintBorders {
                top: top_resolved,
                bottom: bottom_resolved,
                left: left_resolved,
                right: right_resolved,
            };
        }
    }
}

pub(crate) fn vmerge_span_extra(table: &LaidTable, row_index: usize, col: usize) -> f32 {
    let Some(row) = table.rows.get(row_index) else {
        return 0.0;
    };
    let Some(cell) = row.cells.iter().find(|c| c.col == col) else {
        return 0.0;
    };
    if cell.v_merge != Some(true) {
        return 0.0;
    }
    let mut extra = 0.0;
    for next in table.rows.iter().skip(row_index + 1) {
        let cont = next
            .cells
            .iter()
            .any(|c| c.col == col && c.v_merge == Some(false));
        if !cont {
            break;
        }
        extra += next.height;
    }
    extra
}
