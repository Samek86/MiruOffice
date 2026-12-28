//! GPUI-free layout of Office documents into a [`DisplayList`].
//!
//! Coordinates are points, origin at the top-left of the page or sheet, y down.
//! Text measurement is injected so tests can run headless.

mod cells;
mod cf;
mod color;
mod docx;
mod geometry;
mod measure;
mod numfmt;
mod pptx;
mod shapes;
mod text;

pub use docx::layout_document;
pub use pptx::layout_presentation;

use miruoffice_core::{Color, DisplayList, DocumentKind, DrawCmd, FontSpec, Page, Point, Rect};
use xlsx_model::{SharedString, Styles, Worksheet};

pub use geometry::{AnchorBox, SheetGrid};
pub use measure::{ApproxMeasurer, TextMeasurer};
pub use miruoffice_core::FontSpec as LayoutFontSpec;
pub use numfmt::{format_number, format_text, resolve_format_code};
pub use shapes::{APPROXIMATED_PRESETS, IMPLEMENTED_PRESETS, path_bounds, preset_path};
pub use text::cell_display_text;

use cells::{
    StyleLookup, draw_borders, draw_comments_and_links, draw_fills, draw_gridlines,
    draw_gridlines_extent, draw_text,
};
use cf::evaluate_cf;
use color::{CHART_FILL, CHART_STROKE, parse_color};
use geometry::SheetGrid as Grid;
use shapes::draw_shape;

/// Optional workbook tables that [`layout_sheet`] does not receive.
///
/// The parser stores styles and shared strings on [`xlsx_model::ParsedWorkbook`],
/// not on [`Worksheet`]. Passing them here lets layout resolve fills, borders,
/// fonts, alignment, dxfs, and shared-string cells.
#[derive(Clone, Copy, Default)]
pub struct LayoutContext<'a> {
    pub styles: Option<&'a Styles>,
    pub shared_strings: &'a [SharedString],
}

/// Lay out `ws` with default styles (geometry, gridlines, values, drawings).
pub fn layout_sheet(ws: &Worksheet, m: &dyn TextMeasurer) -> DisplayList {
    layout_sheet_with(ws, m, LayoutContext::default()).0
}

/// Same as [`layout_sheet`], with styles and shared strings, plus any unknown
/// shape preset names encountered (unknown presets draw as a bounding rect).
pub fn layout_sheet_with(
    ws: &Worksheet,
    m: &dyn TextMeasurer,
    ctx: LayoutContext<'_>,
) -> (DisplayList, Vec<String>) {
    let grid = Grid::build(ws, m);
    let mut cmds = Vec::new();
    let mut unknown = Vec::new();

    cmds.push(DrawCmd::FillRect {
        rect: Rect::new(0.0, 0.0, grid.sheet_size().0, grid.sheet_size().1),
        color: Color::WHITE,
    });
    draw_gridlines(&mut cmds, ws, &grid);

    let lookup = StyleLookup {
        styles: ctx.styles,
        shared: ctx.shared_strings,
    };
    let dxfs = ctx.styles.map(|s| s.dxfs.as_slice()).unwrap_or(&[]);
    let cf = evaluate_cf(ws, &grid, dxfs, ctx.shared_strings);

    draw_fills(&mut cmds, ws, &grid, &lookup, &cf);
    draw_borders(&mut cmds, ws, &grid, &lookup);
    draw_text(&mut cmds, ws, &grid, &lookup, &cf, m);
    draw_images(&mut cmds, ws, &grid);
    draw_shapes(&mut cmds, ws, &grid, m, &mut unknown);
    draw_charts(&mut cmds, ws, &grid, m);
    draw_comments_and_links(&mut cmds, ws, &grid);

    let (mut width, mut height) = grid.sheet_size();
    expand_for_drawings(ws, &grid, &mut width, &mut height);
    expand_for_overflow_text(&cmds, m, &mut width);
    width = width.min(grid.sheet_size().0 + grid.default_col_width_pt * 24.0);
    if width > grid.sheet_size().0 + 0.5 {
        if let Some(DrawCmd::FillRect { rect, .. }) = cmds.first_mut() {
            rect.width = width;
            rect.height = height;
        }
        let extra_cols = extra_columns_for_width(&grid, width);
        if extra_cols > grid.max_col {
            // Gridlines for the original used range are already in `cmds`.
            // Add only the overflow columns so labels can spill past the last
            // authored cell the way Excel does.
            let mut extra = Vec::new();
            draw_gridlines_extent(&mut extra, ws, &grid, extra_cols, grid.max_row);
            // Keep only lines that sit past the original sheet width.
            let origin_w = grid.sheet_size().0;
            extra.retain(|cmd| match cmd {
                DrawCmd::Line { from, to, .. } => from.x > origin_w - 0.1 || to.x > origin_w - 0.1,
                _ => false,
            });
            cmds.extend(extra);
        }
    } else if let Some(DrawCmd::FillRect { rect, .. }) = cmds.first_mut() {
        rect.width = width;
        rect.height = height;
    }

    let page = Page {
        width,
        height,
        commands: cmds,
    };
    (
        DisplayList {
            kind: DocumentKind::Excel,
            pages: vec![page],
        },
        unknown,
    )
}

fn draw_images(cmds: &mut Vec<DrawCmd>, ws: &Worksheet, grid: &SheetGrid) {
    let mut images: Vec<_> = ws.images.iter().collect();
    images.sort_by_key(|img| img.z_order);
    for image in images {
        let rect = grid.anchor_rect(AnchorBox {
            from_col: image.from_col,
            from_col_off: image.from_col_off,
            from_row: image.from_row,
            from_row_off: image.from_row_off,
            to_col: image.to_col,
            to_col_off: image.to_col_off,
            to_row: image.to_row,
            to_row_off: image.to_row_off,
        });
        cmds.push(DrawCmd::ImagePath {
            rect,
            path: image.image_path.clone(),
        });
    }
}

fn draw_shapes(
    cmds: &mut Vec<DrawCmd>,
    ws: &Worksheet,
    grid: &SheetGrid,
    measurer: &dyn TextMeasurer,
    unknown: &mut Vec<String>,
) {
    let mut groups: Vec<_> = ws.shape_groups.iter().collect();
    groups.sort_by_key(|g| g.shapes.first().map(|s| s.z_order).unwrap_or(0));
    for group in groups {
        let anchor = group_anchor_rect(grid, group);
        let mut shapes: Vec<_> = group.shapes.iter().collect();
        shapes.sort_by_key(|s| s.z_order);
        for shape in shapes {
            let rect = Rect::new(
                anchor.origin.x + shape.x as f32 * anchor.width,
                anchor.origin.y + shape.y as f32 * anchor.height,
                (shape.w as f32 * anchor.width).max(0.0),
                (shape.h as f32 * anchor.height).max(0.0),
            );
            draw_shape(cmds, unknown, shape, rect, measurer);
        }
    }
}

fn group_anchor_rect(grid: &SheetGrid, group: &xlsx_model::ShapeAnchor) -> Rect {
    let mut rect = grid.anchor_rect(AnchorBox {
        from_col: group.from_col,
        from_col_off: group.from_col_off,
        from_row: group.from_row,
        from_row_off: group.from_row_off,
        to_col: group.to_col,
        to_col_off: group.to_col_off,
        to_row: group.to_row,
        to_row_off: group.to_row_off,
    });
    if rect.width <= 0.0
        && let Some(cx) = group.anchor_ext_cx.or(if group.native_ext_cx > 0 {
            Some(group.native_ext_cx)
        } else {
            None
        })
    {
        rect.width = geometry::emu_to_pt(cx);
    }
    if rect.height <= 0.0
        && let Some(cy) = group.anchor_ext_cy.or(if group.native_ext_cy > 0 {
            Some(group.native_ext_cy)
        } else {
            None
        })
    {
        rect.height = geometry::emu_to_pt(cy);
    }
    rect
}

fn draw_charts(
    cmds: &mut Vec<DrawCmd>,
    ws: &Worksheet,
    grid: &SheetGrid,
    measurer: &dyn TextMeasurer,
) {
    for chart in &ws.charts {
        let rect = grid.anchor_rect(AnchorBox {
            from_col: chart.from_col,
            from_col_off: chart.from_col_off,
            from_row: chart.from_row,
            from_row_off: chart.from_row_off,
            to_col: chart.to_col,
            to_col_off: chart.to_col_off,
            to_row: chart.to_row,
            to_row_off: chart.to_row_off,
        });
        cmds.push(DrawCmd::FillRect {
            rect,
            color: CHART_FILL,
        });
        cmds.push(DrawCmd::StrokeRect {
            rect,
            color: CHART_STROKE,
            width: 0.75,
        });
        if let Some(title) = chart.chart.title.as_deref()
            && !title.is_empty()
        {
            let font = FontSpec::new("Calibri", 12.0, true, false);
            let _ = measurer.measure(title, &font);
            cmds.push(DrawCmd::Text(miruoffice_core::TextRun {
                text: title.to_string(),
                origin: Point {
                    x: rect.origin.x + 6.0,
                    y: rect.origin.y + 16.0,
                },
                font_family: font.family,
                font_size: font.size,
                bold: true,
                italic: false,
                color: parse_color(chart.chart.title_font_color.as_deref(), Color::BLACK),
                underline: false,
                rotation_deg: 0.0,
            }));
        }
    }
}

fn expand_for_overflow_text(cmds: &[DrawCmd], measurer: &dyn TextMeasurer, width: &mut f32) {
    for cmd in cmds {
        if let DrawCmd::Text(run) = cmd {
            let spec = FontSpec::new(&run.font_family, run.font_size, run.bold, run.italic);
            let text_w = measurer.measure(&run.text, &spec);
            *width = width.max(run.origin.x + text_w + 2.0);
        }
    }
}

fn extra_columns_for_width(grid: &SheetGrid, width: f32) -> u32 {
    let mut col = grid.max_col;
    let mut right = grid.sheet_size().0;
    while right < width && col < geometry::MAX_COL {
        col += 1;
        right += grid.col_width_or_default(col);
    }
    col
}

fn expand_for_drawings(ws: &Worksheet, grid: &SheetGrid, width: &mut f32, height: &mut f32) {
    let mut consider = |rect: Rect| {
        *width = width.max(rect.right());
        *height = height.max(rect.bottom());
    };
    for image in &ws.images {
        consider(grid.anchor_rect(AnchorBox {
            from_col: image.from_col,
            from_col_off: image.from_col_off,
            from_row: image.from_row,
            from_row_off: image.from_row_off,
            to_col: image.to_col,
            to_col_off: image.to_col_off,
            to_row: image.to_row,
            to_row_off: image.to_row_off,
        }));
    }
    for chart in &ws.charts {
        consider(grid.anchor_rect(AnchorBox {
            from_col: chart.from_col,
            from_col_off: chart.from_col_off,
            from_row: chart.from_row,
            from_row_off: chart.from_row_off,
            to_col: chart.to_col,
            to_col_off: chart.to_col_off,
            to_row: chart.to_row,
            to_row_off: chart.to_row_off,
        }));
    }
    for group in &ws.shape_groups {
        consider(group_anchor_rect(grid, group));
    }
}

#[cfg(test)]
mod tests;
