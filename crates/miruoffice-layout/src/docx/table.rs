//! Table grid, merges, borders, and row measurement.
//!
//! Grid placement and merge handling follow the silurus TypeScript table
//! layout (`upstream-silurus/packages/docx/src/layout/table.ts`): columns
//! come from `tblGrid`, `gridSpan` widens a cell, and `vMerge` continues a
//! cell down the grid. MIT, already noticed.

use docx_model::{BorderSpec, CellElement, DocTable, DocTableCell, DocTableRow};
use miruoffice_core::{Color, DrawCmd, Point, Rect};

use super::line::{
    LaidParagraph, ParaLayoutCtx, layout_paragraph, paint_paragraph, paragraph_height,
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

#[derive(Clone, Copy)]
pub(crate) struct BorderPaint {
    pub width: f32,
    pub color: Color,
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
    let width: f32 = col_widths.iter().sum();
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
    LaidTable {
        col_widths,
        rows,
        x: table_x,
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
        let inner_w = (cell_w - margin[1] - margin[3]).max(8.0);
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
                        let laid = layout_table(nested, ctx, 0.0);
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
    LaidRow {
        cells,
        height: max_h.max(8.0),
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
    })
}

pub(crate) fn table_height(table: &LaidTable) -> f32 {
    table.rows.iter().map(|r| r.height).sum()
}

pub(crate) fn paint_row(table: &LaidTable, row_index: usize, y: f32, cmds: &mut Vec<DrawCmd>) {
    let Some(row) = table.rows.get(row_index) else {
        return;
    };
    for cell in &row.cells {
        if cell.v_merge == Some(false) {
            continue;
        }
        let x = table.x + table.col_widths.iter().take(cell.col).sum::<f32>();
        let w: f32 = table.col_widths.iter().skip(cell.col).take(cell.span).sum();
        let h = row.height + vmerge_span_extra(table, row_index, cell.col);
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
                    cy += paragraph_height(p);
                }
                LaidCellBlock::Nested(t) => {
                    let mut ty = cy;
                    for (i, nrow) in t.rows.iter().enumerate() {
                        paint_row(t, i, ty, cmds);
                        ty += nrow.height;
                    }
                    cy += table_height(t);
                }
            }
        }
    }
}

fn paint_cell_borders(cmds: &mut Vec<DrawCmd>, rect: Rect, borders: &CellPaintBorders) {
    if let Some(b) = borders.top {
        cmds.push(DrawCmd::Line {
            from: Point {
                x: rect.origin.x,
                y: rect.origin.y,
            },
            to: Point {
                x: rect.right(),
                y: rect.origin.y,
            },
            color: b.color,
            width: b.width.max(0.5),
        });
    }
    if let Some(b) = borders.bottom {
        cmds.push(DrawCmd::Line {
            from: Point {
                x: rect.origin.x,
                y: rect.bottom(),
            },
            to: Point {
                x: rect.right(),
                y: rect.bottom(),
            },
            color: b.color,
            width: b.width.max(0.5),
        });
    }
    if let Some(b) = borders.left {
        cmds.push(DrawCmd::Line {
            from: Point {
                x: rect.origin.x,
                y: rect.origin.y,
            },
            to: Point {
                x: rect.origin.x,
                y: rect.bottom(),
            },
            color: b.color,
            width: b.width.max(0.5),
        });
    }
    if let Some(b) = borders.right {
        cmds.push(DrawCmd::Line {
            from: Point {
                x: rect.right(),
                y: rect.origin.y,
            },
            to: Point {
                x: rect.right(),
                y: rect.bottom(),
            },
            color: b.color,
            width: b.width.max(0.5),
        });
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
