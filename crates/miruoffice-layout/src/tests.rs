use std::collections::BTreeMap;
use std::path::PathBuf;

use miruoffice_core::{DrawCmd, PathSeg};
use xlsx_model::{
    Cell, CellValue, CellXf, Font, MergeCell, Row, ShapeAnchor, ShapeGeom, ShapeInfo, Styles,
    Worksheet,
};

use super::*;
use crate::geometry::SheetGrid;
use crate::shapes::preset_path;

fn blank_sheet() -> Worksheet {
    Worksheet {
        name: "Sheet1".into(),
        is_chart_sheet: false,
        is_dialog_sheet: false,
        rows: Vec::new(),
        col_widths: BTreeMap::new(),
        col_width_ranges: Vec::new(),
        col_style_ranges: Vec::new(),
        row_heights: BTreeMap::new(),
        col_outline_levels: BTreeMap::new(),
        col_collapsed: BTreeMap::new(),
        col_hidden: BTreeMap::new(),
        default_col_width: 8.43,
        base_col_width: None,
        default_col_width_is_ui: false,
        default_row_height: 15.0,
        default_row_height_custom: false,
        merge_cells: Vec::new(),
        freeze_rows: 0,
        freeze_cols: 0,
        conditional_formats: Vec::new(),
        images: Vec::new(),
        charts: Vec::new(),
        shape_groups: Vec::new(),
        show_zeros: true,
        show_gridlines: true,
        right_to_left: false,
        outline_pr: None,
        tab_color: None,
        auto_filter: None,
        hyperlinks: Vec::new(),
        comment_refs: Vec::new(),
        comments: Vec::new(),
        data_validations: Vec::new(),
        defined_names: Vec::new(),
        tables: Vec::new(),
        slicers: Vec::new(),
        pivot_tables: Vec::new(),
        pivot_diagnostics: Vec::new(),
        sparkline_groups: Vec::new(),
        default_font_family: Some("Calibri".into()),
        default_font_size: Some(11.0),
        default_font_bold: None,
        default_font_italic: None,
        default_font_family_class: None,
        default_font_charset: None,
        default_font_scheme: None,
        normal_font_size: None,
        theme_japanese_major_font: None,
        theme_japanese_minor_font: None,
        date1904: false,
        parse_error: None,
    }
}

fn text_cell(row: u32, col: u32, text: &str) -> Cell {
    Cell {
        col,
        row,
        value: CellValue::Text {
            text: text.into(),
            runs: None,
            phonetic_runs: Vec::new(),
            phonetic_pr: None,
            explicit_breaks: false,
        },
        style_index: None,
        formula: None,
        show_phonetic: false,
    }
}

fn number_cell(row: u32, col: u32, number: f64) -> Cell {
    Cell {
        col,
        row,
        value: CellValue::Number { number },
        style_index: None,
        formula: None,
        show_phonetic: false,
    }
}

fn row_with(index: u32, cells: Vec<Cell>) -> Row {
    Row {
        index,
        height: None,
        custom_height: false,
        cells,
        outline_level: 0,
        collapsed: false,
        hidden: false,
    }
}

fn dummy_shape(preset: &str, connector: bool) -> ShapeInfo {
    ShapeInfo {
        z_order: 0,
        is_connector: connector,
        x: 0.0,
        y: 0.0,
        w: 1.0,
        h: 1.0,
        rot: 0.0,
        flip_h: false,
        flip_v: false,
        fill_color: Some("#4472C4".into()),
        fill: None,
        stroke_color: Some("#000000".into()),
        stroke_width: 12700,
        stroke_fill: None,
        stroke_dash_style: None,
        stroke_custom_dash: Vec::new(),
        stroke_line_cap: None,
        stroke_line_join: None,
        stroke_miter_limit: None,
        stroke_alignment: None,
        stroke_cmpd: None,
        stroke_head_end: None,
        stroke_tail_end: Some(xlsx_model::ShapeLineEnd {
            r#type: "triangle".into(),
            w: "med".into(),
            len: "med".into(),
        }),
        geom: ShapeGeom::Preset {
            name: preset.into(),
            adj: Vec::new(),
        },
        text: None,
    }
}

#[test]
fn column_and_row_geometry() {
    let mut ws = blank_sheet();
    ws.col_widths.insert(1, 10.0);
    ws.col_widths.insert(2, 20.0);
    ws.row_heights.insert(1, 20.0);
    ws.row_heights.insert(2, 30.0);
    ws.rows.push(row_with(1, vec![text_cell(1, 1, "A")]));
    ws.rows.push(row_with(2, vec![text_cell(2, 2, "B")]));
    let grid = SheetGrid::build(&ws, &ApproxMeasurer);
    assert!(grid.col_width(1) > 0.0);
    assert!(grid.col_width(2) > grid.col_width(1));
    assert!((grid.row_height(1) - 20.0).abs() < 0.01);
    assert!((grid.row_height(2) - 30.0).abs() < 0.01);
    assert!((grid.row_top(2) - 20.0).abs() < 0.01);
    let list = layout_sheet(&ws, &ApproxMeasurer);
    assert_eq!(list.pages.len(), 1);
    assert!(list.pages[0].width > grid.col_width(1));
    assert!(list.pages[0].height >= 50.0);
}

#[test]
fn hidden_columns_and_rows_collapse() {
    let mut ws = blank_sheet();
    ws.col_widths.insert(1, 10.0);
    ws.col_widths.insert(2, 10.0);
    ws.col_hidden.insert(2, true);
    ws.rows.push(row_with(1, vec![text_cell(1, 1, "A")]));
    ws.rows.push(Row {
        index: 2,
        height: Some(15.0),
        custom_height: true,
        cells: vec![text_cell(2, 1, "B")],
        outline_level: 0,
        collapsed: false,
        hidden: true,
    });
    ws.rows.push(row_with(3, vec![text_cell(3, 1, "C")]));
    let grid = SheetGrid::build(&ws, &ApproxMeasurer);
    assert_eq!(grid.col_width(2), 0.0);
    assert_eq!(grid.row_height(2), 0.0);
    assert!((grid.row_top(3) - grid.row_height(1)).abs() < 0.01);
}

#[test]
fn merge_rect_covers_span() {
    let mut ws = blank_sheet();
    ws.col_widths.insert(1, 10.0);
    ws.col_widths.insert(2, 10.0);
    ws.rows.push(row_with(
        1,
        vec![text_cell(1, 1, "Merged"), text_cell(1, 2, "")],
    ));
    ws.rows
        .push(row_with(2, vec![text_cell(2, 1, ""), text_cell(2, 2, "")]));
    ws.merge_cells.push(MergeCell {
        top: 1,
        left: 1,
        bottom: 2,
        right: 2,
    });
    let grid = SheetGrid::build(&ws, &ApproxMeasurer);
    let rect = grid.range_rect(1, 1, 2, 2);
    assert!((rect.width - (grid.col_width(1) + grid.col_width(2))).abs() < 0.01);
    assert!((rect.height - (grid.row_height(1) + grid.row_height(2))).abs() < 0.01);
    let list = layout_sheet(&ws, &ApproxMeasurer);
    let texts: Vec<_> = list.pages[0]
        .commands
        .iter()
        .filter_map(|c| match c {
            DrawCmd::Text(run) => Some(run.text.as_str()),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|t| t.contains("Merged")));
}

#[test]
fn alignment_positions() {
    let mut ws = blank_sheet();
    ws.col_widths.insert(1, 20.0);
    ws.rows.push(row_with(1, vec![text_cell(1, 1, "Hi")]));
    let mut cell = number_cell(1, 1, 12.0);
    // Use a second sheet row for the number so both can be inspected.
    ws.rows[0].cells = vec![text_cell(1, 1, "Hi")];
    ws.rows.push(row_with(2, vec![cell]));
    cell = number_cell(2, 1, 12.0);
    ws.rows[1].cells[0] = cell;

    let styles = Styles {
        fonts: vec![Font {
            size: 11.0,
            name: Some("Calibri".into()),
            ..Font::default()
        }],
        fills: vec![xlsx_model::Fill::default(), xlsx_model::Fill::default()],
        borders: vec![xlsx_model::Border::default()],
        cell_xfs: vec![
            CellXf::default(),
            CellXf {
                align_h: Some("center".into()),
                align_v: Some("center".into()),
                font_id: 0,
                fill_id: 0,
                border_id: 0,
                num_fmt_id: 0,
                wrap_text: false,
                indent: None,
                text_rotation: None,
                shrink_to_fit: false,
                reading_order: None,
                own_font_color: false,
            },
            CellXf {
                align_h: Some("right".into()),
                align_v: Some("bottom".into()),
                ..CellXf::default()
            },
        ],
        num_fmts: Vec::new(),
        dxfs: Vec::new(),
    };
    ws.rows[0].cells[0].style_index = Some(1);
    ws.rows[1].cells[0].style_index = Some(2);

    let (list, _) = layout_sheet_with(
        &ws,
        &ApproxMeasurer,
        LayoutContext {
            styles: Some(&styles),
            shared_strings: &[],
            other_sheets: &[],
        },
    );
    let grid = SheetGrid::build(&ws, &ApproxMeasurer);
    let runs: Vec<_> = list.pages[0]
        .commands
        .iter()
        .filter_map(|c| match c {
            DrawCmd::Text(run) => Some(run),
            _ => None,
        })
        .collect();
    let hi = runs.iter().find(|r| r.text == "Hi").expect("Hi run");
    let num = runs.iter().find(|r| r.text == "12").expect("number run");
    let cell1 = grid.cell_rect(1, 1);
    let cell2 = grid.cell_rect(2, 1);
    assert!(hi.origin.x > cell1.origin.x + 2.0);
    assert!(hi.origin.x < cell1.right() - 2.0);
    assert!(num.origin.x > cell2.origin.x + cell2.width * 0.4);
}

#[test]
fn wrap_line_count() {
    let mut ws = blank_sheet();
    ws.col_widths.insert(1, 8.0);
    ws.default_row_height = 45.0;
    let mut cell = text_cell(1, 1, "one two three four five six");
    cell.style_index = Some(1);
    ws.rows.push(row_with(1, vec![cell]));
    let styles = Styles {
        fonts: vec![Font {
            size: 11.0,
            name: Some("Calibri".into()),
            ..Font::default()
        }],
        fills: vec![xlsx_model::Fill::default()],
        borders: vec![xlsx_model::Border::default()],
        cell_xfs: vec![
            CellXf::default(),
            CellXf {
                wrap_text: true,
                font_id: 0,
                ..CellXf::default()
            },
        ],
        num_fmts: Vec::new(),
        dxfs: Vec::new(),
    };
    let (list, _) = layout_sheet_with(
        &ws,
        &ApproxMeasurer,
        LayoutContext {
            styles: Some(&styles),
            shared_strings: &[],
            other_sheets: &[],
        },
    );
    let lines = list.pages[0]
        .commands
        .iter()
        .filter(|c| matches!(c, DrawCmd::Text(_)))
        .count();
    assert!(lines >= 2, "expected wrapped lines, got {lines}");
}

#[test]
fn shape_preset_path_bounds() {
    let rect = miruoffice_core::Rect::new(10.0, 20.0, 100.0, 50.0);
    for name in [
        "rect",
        "ellipse",
        "triangle",
        "diamond",
        "rightArrow",
        "star5",
    ] {
        let segs = preset_path(name, rect, &[]);
        let bounds = path_bounds(&segs).expect(name);
        assert!(bounds.origin.x >= 9.0, "{name} left");
        assert!(bounds.origin.y >= 19.0, "{name} top");
        assert!(bounds.right() <= 111.0, "{name} right");
        assert!(bounds.bottom() <= 71.0, "{name} bottom");
        assert!(bounds.width > 10.0, "{name} width");
        assert!(bounds.height > 10.0, "{name} height");
    }
}

#[test]
fn connector_arrowhead_presence() {
    let mut ws = blank_sheet();
    ws.col_widths.insert(1, 20.0);
    ws.col_widths.insert(2, 20.0);
    ws.rows.push(row_with(1, vec![text_cell(1, 1, "")]));
    ws.rows.push(row_with(4, vec![text_cell(4, 2, "")]));
    ws.shape_groups.push(ShapeAnchor {
        from_col: 0,
        from_col_off: 0,
        from_row: 0,
        from_row_off: 0,
        to_col: 2,
        to_col_off: 0,
        to_row: 4,
        to_row_off: 0,
        edit_as: None,
        native_ext_cx: 0,
        native_ext_cy: 0,
        anchor_tag: None,
        anchor_ext_cx: None,
        anchor_ext_cy: None,
        shapes: vec![dummy_shape("straightConnector1", true)],
    });
    let list = layout_sheet(&ws, &ApproxMeasurer);
    let fills = list.pages[0]
        .commands
        .iter()
        .filter(|c| matches!(c, DrawCmd::FillPath { .. }))
        .count();
    let strokes = list.pages[0]
        .commands
        .iter()
        .filter(|c| matches!(c, DrawCmd::StrokePath { segs, .. } if segs.iter().any(|s| matches!(s, PathSeg::LineTo(_)))))
        .count();
    assert!(strokes >= 1, "connector stroke missing");
    assert!(fills >= 1, "arrowhead fill missing");
}

#[test]
fn corpus_merged_cells_widths() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "../../upstream-silurus/packages/xlsx/public/corpus/xlsx-003-merged-cells-widths.xlsx",
    );
    if !path.exists() {
        return;
    }
    let bytes = std::fs::read(&path).expect("read corpus");
    let workbook = xlsx_parser::parse_workbook_model_native(&bytes).expect("workbook");
    let name = workbook
        .sheets
        .first()
        .map(|s| s.name.as_str())
        .unwrap_or("Sheet1");
    let sheet = xlsx_parser::parse_sheet_model_native(&bytes, 0, name).expect("sheet");
    let list = layout_sheet(&sheet, &ApproxMeasurer);
    assert!(!list.pages.is_empty());
    assert!(!list.pages[0].commands.is_empty());
    assert!(list.pages[0].width > 10.0);
    assert!(list.pages[0].height > 10.0);
    assert!(list.pages[0].width < 20_000.0);
    assert!(list.pages[0].height < 50_000.0);
}

#[test]
fn overflow_text_extends_past_used_range() {
    let mut ws = blank_sheet();
    ws.col_widths.insert(1, 4.0);
    ws.rows.push(row_with(
        1,
        vec![text_cell(1, 1, "a very long label that cannot fit")],
    ));
    let grid = SheetGrid::build(&ws, &ApproxMeasurer);
    let list = layout_sheet(&ws, &ApproxMeasurer);
    assert!(
        list.pages[0].width > grid.sheet_size().0 + 1.0,
        "overflow should widen the sheet, got {} vs {}",
        list.pages[0].width,
        grid.sheet_size().0
    );
}

#[test]
fn merged_cells_hide_internal_gridlines() {
    let mut ws = blank_sheet();
    ws.col_widths.insert(1, 10.0);
    ws.col_widths.insert(2, 10.0);
    ws.rows.push(row_with(
        1,
        vec![text_cell(1, 1, "Merged"), text_cell(1, 2, "")],
    ));
    ws.merge_cells.push(MergeCell {
        top: 1,
        left: 1,
        bottom: 1,
        right: 2,
    });
    let grid = SheetGrid::build(&ws, &ApproxMeasurer);
    let list = layout_sheet(&ws, &ApproxMeasurer);
    let mid_x = grid.col_left(2);
    let internal = list.pages[0].commands.iter().any(|cmd| match cmd {
        DrawCmd::Line { from, to, .. } => {
            (from.x - mid_x).abs() < 0.01
                && (to.x - mid_x).abs() < 0.01
                && from.y < grid.row_height(1)
                && to.y > 0.0
        }
        _ => false,
    });
    assert!(
        !internal,
        "merge should hide the vertical gridline between columns 1 and 2"
    );
}

#[test]
fn merged_outline_uses_perimeter_cells() {
    // Excel stores a merged range's outline on the covered perimeter
    // cells: the origin carries left/top/bottom, the rightmost covered
    // cell carries the right edge. Drawing only the origin's border
    // dropped the right outline of the merged cell.
    let edge = || {
        Some(xlsx_model::BorderEdge {
            style: "thin".into(),
            color: Some("#808080".into()),
        })
    };
    let mut ws = blank_sheet();
    ws.show_gridlines = false;
    let mut cells = vec![
        text_cell(1, 1, "value"),
        text_cell(1, 2, ""),
        text_cell(1, 3, ""),
    ];
    for (cell, style) in cells.iter_mut().zip([1, 2, 3]) {
        cell.style_index = Some(style);
    }
    ws.rows.push(row_with(1, cells));
    ws.merge_cells.push(MergeCell {
        top: 1,
        left: 1,
        bottom: 1,
        right: 3,
    });
    let styles = Styles {
        fonts: vec![Font {
            size: 11.0,
            name: Some("Calibri".into()),
            ..Font::default()
        }],
        fills: vec![xlsx_model::Fill::default()],
        borders: vec![
            xlsx_model::Border::default(),
            xlsx_model::Border {
                left: edge(),
                top: edge(),
                bottom: edge(),
                ..xlsx_model::Border::default()
            },
            xlsx_model::Border {
                top: edge(),
                bottom: edge(),
                ..xlsx_model::Border::default()
            },
            xlsx_model::Border {
                right: edge(),
                top: edge(),
                bottom: edge(),
                ..xlsx_model::Border::default()
            },
        ],
        cell_xfs: (0..4)
            .map(|border_id| CellXf {
                border_id,
                font_id: 0,
                ..CellXf::default()
            })
            .collect(),
        num_fmts: Vec::new(),
        dxfs: Vec::new(),
    };
    let (list, _) = layout_sheet_with(
        &ws,
        &ApproxMeasurer,
        LayoutContext {
            styles: Some(&styles),
            shared_strings: &[],
            other_sheets: &[],
        },
    );
    let grid = SheetGrid::build(&ws, &ApproxMeasurer);
    let right_x = grid.col_left(3) + grid.col_width(3);
    let height = grid.row_height(1);
    let vertical_at = |x: f32| {
        list.pages[0].commands.iter().any(|cmd| match cmd {
            DrawCmd::Line { from, to, .. } => {
                (from.x - x).abs() < 0.01
                    && (to.x - x).abs() < 0.01
                    && from.y.abs() < 0.01
                    && (to.y - height).abs() < 0.01
            }
            _ => false,
        })
    };
    assert!(
        vertical_at(right_x),
        "merged right outline should be drawn at x={right_x}"
    );
    assert!(vertical_at(0.0), "merged left outline should be drawn");
    assert!(
        !vertical_at(grid.col_left(2)) && !vertical_at(grid.col_left(3)),
        "interior verticals of the merge should stay hidden"
    );
}

#[test]
fn double_border_draws_two_strokes() {
    let mut ws = blank_sheet();
    ws.rows.push(row_with(1, vec![text_cell(1, 1, "x")]));
    ws.rows[0].cells[0].style_index = Some(1);
    let styles = Styles {
        fonts: vec![Font {
            size: 11.0,
            name: Some("Calibri".into()),
            ..Font::default()
        }],
        fills: vec![xlsx_model::Fill::default()],
        borders: vec![
            xlsx_model::Border::default(),
            xlsx_model::Border {
                bottom: Some(xlsx_model::BorderEdge {
                    style: "double".into(),
                    color: Some("#000000".into()),
                }),
                ..xlsx_model::Border::default()
            },
        ],
        cell_xfs: vec![
            CellXf::default(),
            CellXf {
                border_id: 1,
                font_id: 0,
                ..CellXf::default()
            },
        ],
        num_fmts: Vec::new(),
        dxfs: Vec::new(),
    };
    let (list, _) = layout_sheet_with(
        &ws,
        &ApproxMeasurer,
        LayoutContext {
            styles: Some(&styles),
            shared_strings: &[],
            other_sheets: &[],
        },
    );
    let grid = SheetGrid::build(&ws, &ApproxMeasurer);
    let y = grid.row_height(1);
    let doubles = list.pages[0]
        .commands
        .iter()
        .filter(|cmd| match cmd {
            DrawCmd::Line { from, to, .. } => {
                (from.y - y).abs() < 1.5 && (to.y - y).abs() < 1.5 && (from.x - to.x).abs() > 1.0
            }
            _ => false,
        })
        .count();
    assert!(
        doubles >= 2,
        "double border should emit two lines, got {doubles}"
    );
    let mut ys: Vec<f32> = list.pages[0]
        .commands
        .iter()
        .filter_map(|cmd| match cmd {
            DrawCmd::Line { from, to, .. }
                if (from.y - y).abs() < 2.0
                    && (to.y - y).abs() < 2.0
                    && (from.x - to.x).abs() > 1.0 =>
            {
                Some(from.y)
            }
            _ => None,
        })
        .collect();
    ys.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    ys.dedup_by(|a, b| (*a - *b).abs() < 0.05);
    assert!(
        ys.len() >= 2 && (ys[ys.len() - 1] - ys[0]) >= 2.0,
        "double border strokes should have a visible gap, ys={ys:?}"
    );
}

#[test]
fn cf_top10_and_expression() {
    let mut ws = blank_sheet();
    ws.rows.push(row_with(
        1,
        vec![
            text_cell(1, 1, "A0"),
            number_cell(1, 2, 10.0),
            number_cell(1, 3, 9.0),
        ],
    ));
    ws.rows.push(row_with(
        2,
        vec![
            text_cell(2, 1, "A4"),
            number_cell(2, 2, 4.0),
            number_cell(2, 3, 3.0),
        ],
    ));
    ws.rows.push(row_with(
        3,
        vec![
            text_cell(3, 1, "A9"),
            number_cell(3, 2, 1.0),
            number_cell(3, 3, 1.0),
        ],
    ));
    ws.conditional_formats.push(xlsx_model::ConditionalFormat {
        sqref: vec![xlsx_model::CellRange {
            top: 1,
            left: 3,
            bottom: 3,
            right: 3,
        }],
        rules: vec![xlsx_model::CfRule::Top10 {
            top: true,
            percent: false,
            rank: 1,
            dxf_id: Some(0),
            priority: 1,
            stop_if_true: false,
        }],
        first_match: false,
    });
    ws.conditional_formats.push(xlsx_model::ConditionalFormat {
        sqref: vec![xlsx_model::CellRange {
            top: 1,
            left: 1,
            bottom: 3,
            right: 1,
        }],
        rules: vec![xlsx_model::CfRule::Expression {
            formula: "$B1=4".into(),
            dxf_id: Some(1),
            priority: 2,
            stop_if_true: false,
        }],
        first_match: false,
    });
    let styles = Styles {
        fonts: vec![Font {
            size: 11.0,
            name: Some("Calibri".into()),
            ..Font::default()
        }],
        fills: vec![xlsx_model::Fill::default()],
        borders: vec![xlsx_model::Border::default()],
        cell_xfs: vec![CellXf::default()],
        num_fmts: Vec::new(),
        dxfs: vec![
            xlsx_model::Dxf {
                font: Some(Font {
                    bold: true,
                    size: 11.0,
                    ..Font::default()
                }),
                fill: None,
                border: None,
                num_fmt: None,
                font_toggles: Some(xlsx_model::DxfFontToggles {
                    bold: Some(true),
                    italic: None,
                    underline: None,
                    strike: None,
                    automatic_color: None,
                }),
            },
            xlsx_model::Dxf {
                font: Some(Font {
                    color: Some("#12BFD8".into()),
                    size: 11.0,
                    ..Font::default()
                }),
                fill: None,
                border: None,
                num_fmt: None,
                font_toggles: None,
            },
        ],
    };
    let (list, _) = layout_sheet_with(
        &ws,
        &ApproxMeasurer,
        LayoutContext {
            styles: Some(&styles),
            shared_strings: &[],
            other_sheets: &[],
        },
    );
    let nine = list.pages[0].commands.iter().find_map(|c| match c {
        DrawCmd::Text(run) if run.text == "9" => Some(run),
        _ => None,
    });
    assert!(nine.is_some_and(|r| r.bold), "top1 height should be bold");
    let a4 = list.pages[0].commands.iter().find_map(|c| match c {
        DrawCmd::Text(run) if run.text == "A4" => Some(run),
        _ => None,
    });
    let cyan = miruoffice_core::Color::rgb(0x12, 0xBF, 0xD8);
    assert_eq!(a4.map(|r| r.color), Some(cyan));
}

#[test]
fn wrap_drops_leading_spaces_on_continued_lines() {
    let run = crate::text::StyledRun {
        text: "alpha beta gamma delta".into(),
        font: miruoffice_core::FontSpec::new("Calibri", 10.0, false, false),
        color: miruoffice_core::Color::BLACK,
        underline: false,
    };
    let lines = crate::text::wrap_runs(&[run], 40.0, true, &ApproxMeasurer);
    assert!(
        lines.len() >= 2,
        "expected wrapping, got {} lines",
        lines.len()
    );
    for line in &lines {
        let text: String = line.runs.iter().map(|r| r.text.as_str()).collect();
        assert!(
            !text.starts_with(' '),
            "wrapped line should not start with a space: {text:?}"
        );
    }
}

#[test]
fn corpus_015_shape_text_stays_inside_outline() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../upstream-silurus/packages/xlsx/public/corpus/xlsx-015-drawing-shapes.xlsx");
    if !path.exists() {
        return;
    }
    let bytes = std::fs::read(&path).expect("read corpus");
    let workbook = xlsx_parser::parse_workbook_model_native(&bytes).expect("workbook");
    let name = workbook
        .sheets
        .first()
        .map(|s| s.name.as_str())
        .unwrap_or("Sheet1");
    let sheet = xlsx_parser::parse_sheet_model_native(&bytes, 0, name).expect("sheet");
    let list = layout_sheet(&sheet, &ApproxMeasurer);
    let clip = list.pages[0].commands.iter().find_map(|cmd| match cmd {
        DrawCmd::PushClip { rect } if rect.origin.y > 80.0 => Some(*rect),
        _ => None,
    });
    let clip = clip.expect("shape text clip");
    let mut joined = String::new();
    for cmd in &list.pages[0].commands {
        if let DrawCmd::Text(run) = cmd
            && run.origin.y > 90.0
        {
            joined.push_str(&run.text);
            let top = run.origin.y - run.font_size;
            let bottom = run.origin.y + run.font_size * 0.3;
            assert!(
                run.origin.x >= clip.origin.x - 0.5
                    && top >= clip.origin.y - 0.5
                    && bottom <= clip.bottom() + 0.5,
                "shape text {:?} at ({:.1},{:.1}) outside outline {:?}",
                run.text,
                run.origin.x,
                run.origin.y,
                clip
            );
        }
    }
    assert!(
        joined.contains("one gutter"),
        "full shape label should be laid out, got {joined:?}"
    );
}

#[test]
fn corpus_column_chart_paints_bars() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../upstream-silurus/packages/xlsx/public/corpus/xlsx-009-chart.xlsx");
    if !path.exists() {
        return;
    }
    let bytes = std::fs::read(&path).expect("read corpus");
    let workbook = xlsx_parser::parse_workbook_model_native(&bytes).expect("workbook");
    let name = workbook
        .sheets
        .first()
        .map(|s| s.name.as_str())
        .unwrap_or("Sheet1");
    let sheet = xlsx_parser::parse_sheet_model_native(&bytes, 0, name).expect("sheet");
    assert!(!sheet.charts.is_empty(), "xlsx-009 should carry a chart");
    let list = layout_sheet(&sheet, &ApproxMeasurer);
    let fills: Vec<_> = list.pages[0]
        .commands
        .iter()
        .filter_map(|c| match c {
            DrawCmd::FillRect { rect, color } => Some((rect.width, rect.height, *color)),
            _ => None,
        })
        .collect();
    let bars = fills
        .iter()
        .filter(|(w, h, _)| *w > 2.0 && *w < 80.0 && *h > 4.0)
        .count();
    assert!(
        bars >= 7,
        "chart layout should paint seven series bars, got {bars} from {fills:?}"
    );
}

#[test]
fn stacked_rotation_255_places_one_glyph_per_line() {
    let mut ws = blank_sheet();
    ws.col_widths.insert(1, 12.0);
    ws.row_heights.insert(1, 72.0);
    ws.rows.push(row_with(1, vec![text_cell(1, 1, "stack")]));
    ws.rows[0].cells[0].style_index = Some(1);
    let styles = Styles {
        fonts: vec![Font {
            size: 11.0,
            name: Some("Calibri".into()),
            ..Font::default()
        }],
        fills: vec![xlsx_model::Fill::default(), xlsx_model::Fill::default()],
        borders: vec![xlsx_model::Border::default()],
        cell_xfs: vec![
            CellXf::default(),
            CellXf {
                font_id: 0,
                text_rotation: Some(255),
                align_h: Some("center".into()),
                align_v: Some("center".into()),
                ..CellXf::default()
            },
        ],
        num_fmts: Vec::new(),
        dxfs: Vec::new(),
    };
    let (list, _) = layout_sheet_with(
        &ws,
        &ApproxMeasurer,
        LayoutContext {
            styles: Some(&styles),
            shared_strings: &[],
            other_sheets: &[],
        },
    );
    let glyphs: Vec<_> = list.pages[0]
        .commands
        .iter()
        .filter_map(|c| match c {
            DrawCmd::Text(t) if t.text.chars().count() == 1 => Some(t),
            _ => None,
        })
        .collect();
    assert_eq!(
        glyphs.len(),
        5,
        "stacked text should emit one run per glyph, got {glyphs:?}"
    );
    let ys: Vec<f32> = glyphs.iter().map(|t| t.origin.y).collect();
    assert!(
        ys.windows(2).all(|w| w[1] > w[0] + 4.0),
        "stacked glyphs should sit on successive lines: {ys:?}"
    );
    let xs: Vec<f32> = glyphs.iter().map(|t| t.origin.x).collect();
    let xmin = xs.iter().copied().fold(f32::MAX, f32::min);
    let xmax = xs.iter().copied().fold(f32::MIN, f32::max);
    assert!(
        xmax - xmin < 8.0,
        "stacked glyphs should share a centered column: {xs:?}"
    );
}

#[test]
fn rotated_text_pivots_around_cell_center() {
    let mut ws = blank_sheet();
    ws.col_widths.insert(1, 18.0);
    ws.row_heights.insert(1, 72.0);
    ws.rows.push(row_with(1, vec![text_cell(1, 1, "up 90")]));
    ws.rows[0].cells[0].style_index = Some(1);
    let styles = Styles {
        fonts: vec![Font {
            size: 11.0,
            name: Some("Calibri".into()),
            ..Font::default()
        }],
        fills: vec![xlsx_model::Fill::default(), xlsx_model::Fill::default()],
        borders: vec![xlsx_model::Border::default()],
        cell_xfs: vec![
            CellXf::default(),
            CellXf {
                font_id: 0,
                text_rotation: Some(90),
                ..CellXf::default()
            },
        ],
        num_fmts: Vec::new(),
        dxfs: Vec::new(),
    };
    let (list, _) = layout_sheet_with(
        &ws,
        &ApproxMeasurer,
        LayoutContext {
            styles: Some(&styles),
            shared_strings: &[],
            other_sheets: &[],
        },
    );
    let run = list.pages[0]
        .commands
        .iter()
        .find_map(|c| match c {
            DrawCmd::Text(t) if t.text.contains("up") => Some(t),
            _ => None,
        })
        .expect("rotated run");
    assert!(
        (run.rotation_deg + 90.0).abs() < 0.1,
        "Excel 90 should paint as -90°, got {}",
        run.rotation_deg
    );
    let grid = SheetGrid::build(&ws, &ApproxMeasurer);
    let cell = grid.cell_rect(1, 1);
    let cx = cell.origin.x + cell.width * 0.5;
    let cy = cell.origin.y + cell.height * 0.5;
    let width = ApproxMeasurer.measure(
        &run.text,
        &miruoffice_core::FontSpec::new(
            run.font_family.clone(),
            run.font_size,
            run.bold,
            run.italic,
        ),
    );
    // After -90° around the centre, the left origin sits below the centre.
    assert!(
        (run.origin.x - cx).abs() < 2.0,
        "90° origin x should stay on the cell centre: origin={:?} cx={cx}",
        run.origin
    );
    assert!(
        run.origin.y > cy + width * 0.3,
        "90° origin should sit toward the bottom of the cell: origin={:?} cy={cy} width={width}",
        run.origin
    );
}

fn clip_rects(list: &miruoffice_core::DisplayList) -> Vec<miruoffice_core::Rect> {
    list.pages[0]
        .commands
        .iter()
        .filter_map(|cmd| match cmd {
            DrawCmd::PushClip { rect } => Some(*rect),
            _ => None,
        })
        .collect()
}

fn text_runs(list: &miruoffice_core::DisplayList) -> Vec<&miruoffice_core::TextRun> {
    list.pages[0]
        .commands
        .iter()
        .filter_map(|cmd| match cmd {
            DrawCmd::Text(run) => Some(run),
            _ => None,
        })
        .collect()
}

#[test]
fn overflow_left_spills_three_empty_cells() {
    let mut ws = blank_sheet();
    for col in 1..=4 {
        ws.col_widths.insert(col, 4.0);
    }
    ws.rows.push(row_with(
        1,
        vec![text_cell(1, 1, "LEFTSPILLTEXTTHATNEEDSTHREE")],
    ));
    let grid = SheetGrid::build(&ws, &ApproxMeasurer);
    let list = layout_sheet(&ws, &ApproxMeasurer);
    let clip = clip_rects(&list)
        .into_iter()
        .find(|r| (r.origin.y - grid.row_top(1)).abs() < 0.1)
        .expect("clip");
    let three = grid.col_width(1) + grid.col_width(2) + grid.col_width(3) + grid.col_width(4);
    assert!(
        clip.width + 0.5 >= three.min(clip.width + 20.0) && clip.width > grid.col_width(1) + 1.0,
        "left spill should cover neighbouring empty cells, clip={clip:?} col={}",
        grid.col_width(1)
    );
    assert!(
        clip.right() + 0.5 >= grid.col_left(4) + grid.col_width(4) - 0.5
            || clip.width > grid.col_width(1) * 2.5,
        "left spill should reach across about three neighbours, clip={clip:?}"
    );
    assert!(
        text_runs(&list)
            .iter()
            .any(|r| r.text.contains("LEFTSPILL")),
        "spilled text should be drawn"
    );
}

#[test]
fn overflow_stops_at_nonempty_blocker() {
    let mut ws = blank_sheet();
    for col in 1..=4 {
        ws.col_widths.insert(col, 6.0);
    }
    ws.rows.push(row_with(
        1,
        vec![
            text_cell(1, 1, "BLOCKEDSPILLTEXTLONG"),
            text_cell(1, 3, "STOP"),
        ],
    ));
    let grid = SheetGrid::build(&ws, &ApproxMeasurer);
    let list = layout_sheet(&ws, &ApproxMeasurer);
    let clip = clip_rects(&list)
        .into_iter()
        .find(|r| r.origin.x < 1.0 && (r.origin.y - grid.row_top(1)).abs() < 0.1)
        .expect("clip");
    let blocker = grid.col_left(3);
    assert!(
        (clip.right() - blocker).abs() < 1.0,
        "spill must clip at blocker edge {blocker}, clip={clip:?}"
    );
}

#[test]
fn overflow_right_aligned_spills_left() {
    let mut ws = blank_sheet();
    for col in 1..=4 {
        ws.col_widths.insert(col, 4.0);
    }
    let styles = Styles {
        fonts: vec![Font {
            size: 11.0,
            name: Some("Calibri".into()),
            ..Font::default()
        }],
        fills: vec![xlsx_model::Fill::default()],
        borders: vec![xlsx_model::Border::default()],
        cell_xfs: vec![
            CellXf::default(),
            CellXf {
                align_h: Some("right".into()),
                ..CellXf::default()
            },
        ],
        num_fmts: Vec::new(),
        dxfs: Vec::new(),
    };
    let mut cell = text_cell(1, 4, "RIGHTSPILLTEXTLONG");
    cell.style_index = Some(1);
    ws.rows.push(row_with(1, vec![cell]));
    let grid = SheetGrid::build(&ws, &ApproxMeasurer);
    let (list, _) = layout_sheet_with(
        &ws,
        &ApproxMeasurer,
        LayoutContext {
            styles: Some(&styles),
            shared_strings: &[],
            other_sheets: &[],
        },
    );
    let clip = clip_rects(&list)
        .into_iter()
        .find(|r| (r.origin.y - grid.row_top(1)).abs() < 0.1)
        .expect("clip");
    assert!(
        clip.origin.x + 0.5 < grid.col_left(4),
        "right-aligned text should spill left, clip={clip:?} col4={}",
        grid.col_left(4)
    );
    let run = text_runs(&list)
        .into_iter()
        .find(|r| r.text.contains("RIGHTSPILL"))
        .expect("right spill run");
    assert!(
        run.origin.x + 0.5 < grid.col_left(4),
        "right-aligned overflow must start left of the cell, origin={}",
        run.origin.x
    );
}

#[test]
fn overflow_center_spills_both_sides() {
    let mut ws = blank_sheet();
    for col in 1..=5 {
        ws.col_widths.insert(col, 4.0);
    }
    let styles = Styles {
        fonts: vec![Font {
            size: 11.0,
            name: Some("Calibri".into()),
            ..Font::default()
        }],
        fills: vec![xlsx_model::Fill::default()],
        borders: vec![xlsx_model::Border::default()],
        cell_xfs: vec![
            CellXf::default(),
            CellXf {
                align_h: Some("center".into()),
                ..CellXf::default()
            },
        ],
        num_fmts: Vec::new(),
        dxfs: Vec::new(),
    };
    let mut cell = text_cell(1, 3, "CENTERSPILLTEXTLONG");
    cell.style_index = Some(1);
    ws.rows.push(row_with(1, vec![cell]));
    let grid = SheetGrid::build(&ws, &ApproxMeasurer);
    let (list, _) = layout_sheet_with(
        &ws,
        &ApproxMeasurer,
        LayoutContext {
            styles: Some(&styles),
            shared_strings: &[],
            other_sheets: &[],
        },
    );
    let clip = clip_rects(&list)
        .into_iter()
        .find(|r| (r.origin.y - grid.row_top(1)).abs() < 0.1)
        .expect("clip");
    assert!(
        clip.origin.x + 0.5 < grid.col_left(3),
        "center spill should extend left, clip={clip:?}"
    );
    assert!(
        clip.right() > grid.col_left(3) + grid.col_width(3) + 0.5,
        "center spill should extend right, clip={clip:?}"
    );
    let run = text_runs(&list)
        .into_iter()
        .find(|r| r.text.contains("CENTERSPILL"))
        .expect("center spill run");
    assert!(
        run.origin.x + 0.5 < grid.col_left(3),
        "center overflow must start left of the cell, origin={}",
        run.origin.x
    );
}

#[test]
fn narrow_number_shows_hashes() {
    let mut ws = blank_sheet();
    ws.col_widths.insert(1, 2.0);
    ws.rows
        .push(row_with(1, vec![number_cell(1, 1, 123456789.0)]));
    let list = layout_sheet(&ws, &ApproxMeasurer);
    let texts: Vec<_> = text_runs(&list).iter().map(|r| r.text.clone()).collect();
    assert!(
        texts
            .iter()
            .any(|t| t.chars().all(|c| c == '#') && !t.is_empty()),
        "too-narrow number should render as ###, got {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t.contains("123")),
        "number digits must not spill, got {texts:?}"
    );
}

#[test]
fn formatted_empty_neighbour_does_not_block_spill() {
    let mut ws = blank_sheet();
    for col in 1..=4 {
        ws.col_widths.insert(col, 6.0);
    }
    let styles = Styles {
        fonts: vec![Font {
            size: 11.0,
            name: Some("Calibri".into()),
            ..Font::default()
        }],
        fills: vec![
            xlsx_model::Fill::default(),
            xlsx_model::Fill {
                pattern_type: "solid".into(),
                fg_color: Some("#FFFF00".into()),
                bg_color: None,
                gradient: None,
            },
        ],
        borders: vec![xlsx_model::Border::default()],
        cell_xfs: vec![
            CellXf::default(),
            CellXf {
                fill_id: 1,
                ..CellXf::default()
            },
        ],
        num_fmts: Vec::new(),
        dxfs: Vec::new(),
    };
    let mut blocker = text_cell(1, 3, "");
    blocker.style_index = Some(1);
    blocker.value = CellValue::Empty;
    ws.rows.push(row_with(
        1,
        vec![text_cell(1, 1, "FORMATBLOCKSPILLTEXT"), blocker],
    ));
    let grid = SheetGrid::build(&ws, &ApproxMeasurer);
    let (list, _) = layout_sheet_with(
        &ws,
        &ApproxMeasurer,
        LayoutContext {
            styles: Some(&styles),
            shared_strings: &[],
            other_sheets: &[],
        },
    );
    let clip = clip_rects(&list)
        .into_iter()
        .find(|r| r.origin.x < 1.0 && (r.origin.y - grid.row_top(1)).abs() < 0.1)
        .expect("clip");
    // Excel: formatting alone is not content, so the spill crosses the
    // styled-but-empty C1 (and the empty B1) instead of clipping at C1.
    let styled_x = grid.col_left(3);
    assert!(
        clip.right() > styled_x + grid.col_width(3) - 1.0,
        "formatted empty cell must not block spill at {styled_x}, clip={clip:?}"
    );
}

#[test]
fn invisible_content_neighbours_block_spill() {
    // A space, a formula returning "", and a zero hidden by show_zeros
    // all look empty but are content in Excel and clip the spill.
    for (label, blocker, show_zeros) in [
        ("space", text_cell(1, 2, " "), true),
        ("full-width space", text_cell(1, 2, "\u{3000}"), true),
        ("empty text", text_cell(1, 2, ""), true),
        ("hidden zero", number_cell(1, 2, 0.0), false),
    ] {
        let mut ws = blank_sheet();
        ws.show_zeros = show_zeros;
        for col in 1..=4 {
            ws.col_widths.insert(col, 6.0);
        }
        ws.rows.push(row_with(
            1,
            vec![text_cell(1, 1, "INVISIBLEBLOCKSPILL"), blocker],
        ));
        let grid = SheetGrid::build(&ws, &ApproxMeasurer);
        let list = layout_sheet(&ws, &ApproxMeasurer);
        let clip = clip_rects(&list)
            .into_iter()
            .find(|r| r.origin.x < 1.0 && (r.origin.y - grid.row_top(1)).abs() < 0.1)
            .expect("clip");
        assert!(
            (clip.right() - grid.col_left(2)).abs() < 1.0,
            "{label} neighbour must block spill, clip={clip:?}"
        );
    }

    // Formula with an empty cached result.
    let mut ws = blank_sheet();
    for col in 1..=4 {
        ws.col_widths.insert(col, 6.0);
    }
    let mut blocker = text_cell(1, 2, "");
    blocker.value = CellValue::Empty;
    blocker.formula = Some("\"\"".into());
    ws.rows.push(row_with(
        1,
        vec![text_cell(1, 1, "FORMULABLOCKSPILLTEXT"), blocker],
    ));
    let grid = SheetGrid::build(&ws, &ApproxMeasurer);
    let list = layout_sheet(&ws, &ApproxMeasurer);
    let clip = clip_rects(&list)
        .into_iter()
        .find(|r| r.origin.x < 1.0 && (r.origin.y - grid.row_top(1)).abs() < 0.1)
        .expect("clip");
    assert!(
        (clip.right() - grid.col_left(2)).abs() < 1.0,
        "formula returning empty string must block spill, clip={clip:?}"
    );
}

#[test]
fn style_only_neighbours_and_column_style_do_not_block_spill() {
    // Neighbours stored with only a style index (border/fill in the xf)
    // and a column style on a further column: all formatting, no content.
    let mut ws = blank_sheet();
    for col in 1..=5 {
        ws.col_widths.insert(col, 6.0);
    }
    ws.col_style_ranges.push(xlsx_model::ColumnStyleRange {
        min: 4,
        max: 4,
        style_index: 1,
    });
    let styles = Styles {
        fonts: vec![Font {
            size: 11.0,
            name: Some("Calibri".into()),
            ..Font::default()
        }],
        fills: vec![
            xlsx_model::Fill::default(),
            xlsx_model::Fill {
                pattern_type: "solid".into(),
                fg_color: Some("#FFFF00".into()),
                bg_color: None,
                gradient: None,
            },
        ],
        borders: vec![
            xlsx_model::Border::default(),
            xlsx_model::Border {
                left: Some(xlsx_model::BorderEdge {
                    style: "thin".into(),
                    color: None,
                }),
                ..xlsx_model::Border::default()
            },
        ],
        cell_xfs: vec![
            CellXf::default(),
            CellXf {
                fill_id: 1,
                border_id: 1,
                ..CellXf::default()
            },
        ],
        num_fmts: Vec::new(),
        dxfs: Vec::new(),
    };
    let styled = |col| {
        let mut c = text_cell(1, col, "");
        c.value = CellValue::Empty;
        c.style_index = Some(1);
        c
    };
    ws.rows.push(row_with(
        1,
        vec![
            text_cell(1, 1, "STYLEONLYSPILLTEXTLONG"),
            styled(2),
            styled(3),
        ],
    ));
    let grid = SheetGrid::build(&ws, &ApproxMeasurer);
    let (list, _) = layout_sheet_with(
        &ws,
        &ApproxMeasurer,
        LayoutContext {
            styles: Some(&styles),
            shared_strings: &[],
            other_sheets: &[],
        },
    );
    let clip = clip_rects(&list)
        .into_iter()
        .find(|r| r.origin.x < 1.0 && (r.origin.y - grid.row_top(1)).abs() < 0.1)
        .expect("clip");
    assert!(
        clip.right() > grid.col_left(4),
        "style-only neighbours must not block spill, clip={clip:?}"
    );
}

#[test]
fn overflow_narrow_column_clips_at_occupied_neighbour() {
    let mut ws = blank_sheet();
    ws.col_widths.insert(1, 3.0);
    ws.col_widths.insert(2, 8.0);
    ws.rows.push(row_with(
        1,
        vec![text_cell(1, 1, "見るオフィス"), number_cell(1, 2, 42.0)],
    ));
    let grid = SheetGrid::build(&ws, &ApproxMeasurer);
    let list = layout_sheet(&ws, &ApproxMeasurer);
    let clip = clip_rects(&list)
        .into_iter()
        .find(|r| r.origin.x < 1.0 && (r.origin.y - grid.row_top(1)).abs() < 0.1)
        .expect("clip");
    let blocker = grid.col_left(2);
    assert!(
        (clip.right() - blocker).abs() < 1.0,
        "narrow left spill must clip at occupied neighbour {blocker}, clip={clip:?}"
    );
    let neighbour = text_runs(&list)
        .into_iter()
        .find(|r| r.text.contains("42"))
        .expect("neighbour value");
    assert!(
        neighbour.origin.x + 0.5 >= blocker,
        "neighbour text must stay in its own cell, origin={}",
        neighbour.origin.x
    );
}

#[test]
fn overflow_right_spill_clips_at_occupied_left_neighbour() {
    let mut ws = blank_sheet();
    for col in 1..=4 {
        ws.col_widths.insert(col, 5.0);
    }
    let styles = Styles {
        fonts: vec![Font {
            size: 11.0,
            name: Some("Calibri".into()),
            ..Font::default()
        }],
        fills: vec![xlsx_model::Fill::default()],
        borders: vec![xlsx_model::Border::default()],
        cell_xfs: vec![
            CellXf::default(),
            CellXf {
                align_h: Some("right".into()),
                ..CellXf::default()
            },
        ],
        num_fmts: Vec::new(),
        dxfs: Vec::new(),
    };
    let mut cell = text_cell(1, 4, "RIGHTSPILLTEXTLONG");
    cell.style_index = Some(1);
    ws.rows
        .push(row_with(1, vec![text_cell(1, 2, "HOLD"), cell]));
    let grid = SheetGrid::build(&ws, &ApproxMeasurer);
    let (list, _) = layout_sheet_with(
        &ws,
        &ApproxMeasurer,
        LayoutContext {
            styles: Some(&styles),
            shared_strings: &[],
            other_sheets: &[],
        },
    );
    let clip = clip_rects(&list)
        .into_iter()
        .find(|r| (r.origin.y - grid.row_top(1)).abs() < 0.1 && r.origin.x > grid.col_left(3) - 1.0)
        .expect("right spill clip");
    let blocker_right = grid.col_left(2) + grid.col_width(2);
    assert!(
        (clip.origin.x - blocker_right).abs() < 1.0,
        "right-aligned spill must clip at occupied left neighbour {blocker_right}, clip={clip:?}"
    );
}

#[test]
fn generated_overflow_sample_narrow_collision_clips() {
    let path = PathBuf::from("/tmp/delta3/overflow.xlsx");
    if !path.exists() {
        return;
    }
    let bytes = std::fs::read(&path).expect("read overflow sample");
    let workbook = xlsx_parser::parse_workbook_model_native(&bytes).expect("workbook");
    let name = workbook
        .sheets
        .first()
        .map(|s| s.name.as_str())
        .unwrap_or("Sheet1");
    let sheet = xlsx_parser::parse_sheet_model_native(&bytes, 0, name).expect("sheet");
    let grid = SheetGrid::build(&sheet, &ApproxMeasurer);
    let list = layout_sheet(&sheet, &ApproxMeasurer);
    let clip = clip_rects(&list)
        .into_iter()
        .find(|r| r.origin.x < 1.0 && (r.origin.y - grid.row_top(1)).abs() < 0.1)
        .expect("A1 clip");
    let blocker = grid.col_left(2);
    assert!(
        clip.right() <= blocker + 1.0,
        "generated sample A1 must not spill over B1, clip={clip:?} blocker={blocker}"
    );
}

#[test]
fn uncached_formula_values_are_drawn() {
    let mut ws = blank_sheet();
    ws.rows.push(row_with(
        1,
        vec![
            number_cell(1, 1, 2.0),
            number_cell(1, 2, 3.0),
            Cell {
                col: 3,
                row: 1,
                value: CellValue::Empty,
                style_index: None,
                formula: Some("A1+B1".into()),
                show_phonetic: false,
            },
        ],
    ));
    let list = layout_sheet(&ws, &ApproxMeasurer);
    let texts: Vec<_> = text_runs(&list).iter().map(|r| r.text.clone()).collect();
    assert!(
        texts.iter().any(|t| t == "5"),
        "formula result should display, got {texts:?}"
    );
}

#[test]
fn cross_sheet_formula_values_are_drawn_when_siblings_are_passed() {
    let mut data = blank_sheet();
    data.name = "Data".into();
    data.rows.push(row_with(1, vec![number_cell(1, 1, 7.0)]));
    let mut ws = blank_sheet();
    ws.rows.push(row_with(
        1,
        vec![Cell {
            col: 1,
            row: 1,
            value: CellValue::Empty,
            style_index: None,
            formula: Some("Data!A1+1".into()),
            show_phonetic: false,
        }],
    ));

    let without = layout_sheet(&ws, &ApproxMeasurer);
    let without_texts: Vec<_> = text_runs(&without).iter().map(|r| r.text.clone()).collect();
    assert!(
        !without_texts.iter().any(|t| t == "8"),
        "without sibling sheets the cross-sheet result must stay unresolved, got {without_texts:?}"
    );

    let (with, _) = layout_sheet_with(
        &ws,
        &ApproxMeasurer,
        LayoutContext {
            styles: None,
            shared_strings: &[],
            other_sheets: &[&data],
        },
    );
    let with_texts: Vec<_> = text_runs(&with).iter().map(|r| r.text.clone()).collect();
    assert!(
        with_texts.iter().any(|t| t == "8"),
        "sibling sheets should resolve Data!A1+1 to 8, got {with_texts:?}"
    );
}

#[test]
fn corpus_conditional_formatting_criteria_does_not_panic() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "../../upstream-silurus/packages/xlsx/public/corpus/xlsx-031-conditional-formatting-criteria.xlsx",
    );
    if !path.exists() {
        return;
    }
    let bytes = std::fs::read(&path).expect("read corpus");
    let workbook = xlsx_parser::parse_workbook_model_native(&bytes).expect("workbook");
    let name = workbook
        .sheets
        .first()
        .map(|s| s.name.as_str())
        .unwrap_or("Sheet1");
    let sheet = xlsx_parser::parse_sheet_model_native(&bytes, 0, name).expect("sheet");
    let list = layout_sheet(&sheet, &ApproxMeasurer);
    assert!(!list.pages.is_empty());
    assert!(!list.pages[0].commands.is_empty());
}

#[test]
fn corpus_conditional_formatting_criteria_evaluates_countifs() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "../../upstream-silurus/packages/xlsx/public/corpus/xlsx-031-conditional-formatting-criteria.xlsx",
    );
    if !path.exists() {
        return;
    }
    let bytes = std::fs::read(&path).expect("read corpus");
    let workbook = xlsx_parser::parse_workbook_model_native(&bytes).expect("workbook");
    let name = workbook
        .sheets
        .first()
        .map(|s| s.name.as_str())
        .unwrap_or("Sheet1");
    let sheet = xlsx_parser::parse_sheet_model_native(&bytes, 0, name).expect("sheet");
    let grid = SheetGrid::build(&sheet, &ApproxMeasurer);
    let paints = crate::cf::evaluate_cf(&sheet, &grid, &[], &[]);
    let highlighted = paints
        .keys()
        .filter(|(row, col)| *row >= 7 && *col >= 5)
        .count();
    assert!(
        highlighted >= 6,
        "COUNTIFS/SUMIFS/MAXIFS/IFS/OR/COUNTIF rules should highlight cells, got {highlighted} keys={:?}",
        paints.keys().collect::<Vec<_>>()
    );
}

fn sheet_texts(path: &str, sheet_idx: u32) -> Vec<String> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path);
    if !path.exists() {
        return Vec::new();
    }
    let bytes = std::fs::read(&path).expect("read corpus");
    let workbook = xlsx_parser::parse_workbook_model_native(&bytes).expect("workbook");
    let name = workbook.sheets[sheet_idx as usize].name.clone();
    let sheet = xlsx_parser::parse_sheet_model_native(&bytes, sheet_idx, &name).expect("sheet");
    let list = layout_sheet(&sheet, &ApproxMeasurer);
    list.pages[0]
        .commands
        .iter()
        .filter_map(|cmd| match cmd {
            DrawCmd::Text(t) => Some(t.text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn date_axis_xlsx_040_uses_iso_dates_not_serials() {
    let texts = sheet_texts(
        "../../upstream-silurus/packages/xlsx/public/corpus/xlsx-040-dates-on-two-axis-pairs.xlsx",
        0,
    );
    if texts.is_empty() {
        return;
    }
    eprintln!("040 texts: {texts:?}");
    assert!(
        texts.iter().any(|t| t == "2024-01-01"),
        "xlsx-040 category axis should show dates, got {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t == "2024-01-19"),
        "xlsx-040 date axis should keep the 3-day major interval, got {texts:?}"
    );
}

#[test]
fn date_axis_xlsx_018_sheet6_dump() {
    let texts = sheet_texts(
        "../../upstream-silurus/packages/xlsx/public/corpus/xlsx-018-category-labels.xlsx",
        5,
    );
    eprintln!("s6 texts: {texts:?}");
}

#[test]
fn date_axis_xlsx_018_sheet7_uses_year_ticks() {
    let texts = sheet_texts(
        "../../upstream-silurus/packages/xlsx/public/corpus/xlsx-018-category-labels.xlsx",
        6,
    );
    if texts.is_empty() {
        return;
    }
    eprintln!("s7 texts: {texts:?}");
    assert!(
        texts
            .iter()
            .any(|t| t == "1/1/00" || t == "1/1/01" || t.contains("2000")),
        "xlsx-018 sheet 7 should tick by year, got {texts:?}"
    );
}

#[test]
fn histogram_xlsx_018_sheet9_uses_bin_brackets() {
    let texts = sheet_texts(
        "../../upstream-silurus/packages/xlsx/public/corpus/xlsx-018-category-labels.xlsx",
        8,
    );
    if texts.is_empty() {
        return;
    }
    assert!(
        texts.iter().any(|t| t.starts_with("[2.6,")),
        "xlsx-018 sheet 9 should label the first bin [lo, hi], got {texts:?}"
    );
}

#[test]
fn histogram_xlsx_018_sheet10_uses_formatted_bin_brackets() {
    let texts = sheet_texts(
        "../../upstream-silurus/packages/xlsx/public/corpus/xlsx-018-category-labels.xlsx",
        9,
    );
    if texts.is_empty() {
        return;
    }
    assert!(
        texts
            .iter()
            .any(|t| t.contains("[37.0,") && t.contains("287.0")),
        "xlsx-018 sheet 10 should label bins with #,##0.0 edges, got {texts:?}"
    );
}

#[test]
fn huge_formula_range_and_far_extent_stay_fast() {
    // Regression: SUM over a whole-column-sized range, a conditional
    // format over A2:Z100000, and a styled cell at row 100000 each used
    // to freeze the preview for minutes (area x linear scans).
    let mut ws = blank_sheet();
    for r in 1..=500u32 {
        ws.rows
            .push(row_with(r, vec![number_cell(r, 1, f64::from(r))]));
    }
    let mut formula = number_cell(1, 3, 0.0);
    formula.value = CellValue::Empty;
    formula.formula = Some("SUM(A1:A1048576)".into());
    ws.rows[0].cells.push(formula);
    ws.rows
        .push(row_with(100_000, vec![text_cell(100_000, 20, "far")]));
    ws.conditional_formats.push(xlsx_model::ConditionalFormat {
        sqref: vec![xlsx_model::CellRange {
            top: 2,
            left: 1,
            bottom: 100_000,
            right: 26,
        }],
        rules: vec![xlsx_model::CfRule::ColorScale {
            stops: vec![
                xlsx_model::CfStop {
                    kind: "min".into(),
                    value: None,
                    color: "#FF0000".into(),
                },
                xlsx_model::CfStop {
                    kind: "max".into(),
                    value: None,
                    color: "#00FF00".into(),
                },
            ],
            priority: 1,
            active_formula: None,
            stop_if_true: false,
        }],
        first_match: false,
    });
    let started = std::time::Instant::now();
    let (list, _) = layout_sheet_with(&ws, &ApproxMeasurer, LayoutContext::default());
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "layout took {:?}",
        started.elapsed()
    );
    let page = &list.pages[0];
    // Gridlines are per column/row, not per cell.
    let lines = page
        .commands
        .iter()
        .filter(|c| matches!(c, DrawCmd::Line { .. }))
        .count();
    assert!(lines < 110_000, "gridline commands: {lines}");
    let texts: Vec<&str> = page
        .commands
        .iter()
        .filter_map(|c| match c {
            DrawCmd::Text(run) => Some(run.text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        texts.contains(&"125250"),
        "SUM(A1:A1048576) over 1..=500 should draw 125250, got {texts:?}"
    );
}
