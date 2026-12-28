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
