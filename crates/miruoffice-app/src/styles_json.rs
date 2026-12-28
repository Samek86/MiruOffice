//! Reconstruct [`xlsx_model::Styles`] and shared strings from `parse_xlsx` JSON.
//!
//! The vendored model types serialize to camelCase JSON but do not implement
//! `Deserialize`, and this crate must not modify those parser crates.

use serde_json::Value;
use xlsx_model::{
    Border, BorderEdge, CellXf, Dxf, DxfFontToggles, Fill, Font, GradientFillSpec,
    GradientStopSpec, NumFmt, Run, RunFont, SharedString, Styles,
};

pub fn styles_from_json(value: &Value) -> Styles {
    Styles {
        fonts: array(value, "fonts").iter().map(font_from).collect(),
        fills: array(value, "fills").iter().map(fill_from).collect(),
        borders: array(value, "borders").iter().map(border_from).collect(),
        cell_xfs: array(value, "cellXfs").iter().map(xf_from).collect(),
        num_fmts: array(value, "numFmts").iter().map(num_fmt_from).collect(),
        dxfs: array(value, "dxfs").iter().map(dxf_from).collect(),
    }
}

pub fn shared_strings_from_json(value: &Value) -> Vec<SharedString> {
    value
        .as_array()
        .map(|items| items.iter().map(shared_from).collect())
        .unwrap_or_default()
}

fn shared_from(value: &Value) -> SharedString {
    SharedString {
        text: string(value, "text").unwrap_or_default(),
        runs: value.get("runs").and_then(|v| v.as_array()).map(|runs| {
            runs.iter()
                .map(|run| Run {
                    text: string(run, "text").unwrap_or_default(),
                    font: run.get("font").map(run_font_from),
                })
                .collect()
        }),
        phonetic_runs: Vec::new(),
        phonetic_pr: None,
    }
}

fn font_from(value: &Value) -> Font {
    Font {
        bold: bool_field(value, "bold"),
        italic: bool_field(value, "italic"),
        underline: bool_field(value, "underline"),
        strike: bool_field(value, "strike"),
        size: number(value, "size").unwrap_or(11.0),
        color: string(value, "color"),
        name: string(value, "name"),
        scheme: string(value, "scheme"),
        charset: number(value, "charset").map(|n| n as u8),
        family: number(value, "family").map(|n| n as u8),
        underline_style: string(value, "underlineStyle"),
        vert_align: string(value, "vertAlign"),
    }
}

fn run_font_from(value: &Value) -> RunFont {
    RunFont {
        bold: bool_field(value, "bold"),
        italic: bool_field(value, "italic"),
        underline: bool_field(value, "underline"),
        strike: bool_field(value, "strike"),
        size: number(value, "size"),
        color: string(value, "color"),
        name: string(value, "name"),
        underline_style: string(value, "underlineStyle"),
        ..RunFont::default()
    }
}

fn fill_from(value: &Value) -> Fill {
    Fill {
        pattern_type: string(value, "patternType").unwrap_or_else(|| "none".into()),
        fg_color: string(value, "fgColor"),
        bg_color: string(value, "bgColor"),
        gradient: value.get("gradient").map(|g| GradientFillSpec {
            gradient_type: string(g, "gradientType").unwrap_or_else(|| "linear".into()),
            degree: number(g, "degree").unwrap_or(0.0),
            left: number(g, "left").unwrap_or(0.0),
            right: number(g, "right").unwrap_or(0.0),
            top: number(g, "top").unwrap_or(0.0),
            bottom: number(g, "bottom").unwrap_or(0.0),
            stops: array(g, "stops")
                .iter()
                .map(|s| GradientStopSpec {
                    position: number(s, "position").unwrap_or(0.0),
                    color: string(s, "color").unwrap_or_default(),
                })
                .collect(),
        }),
    }
}

fn border_from(value: &Value) -> Border {
    Border {
        left: value.get("left").map(edge_from),
        right: value.get("right").map(edge_from),
        top: value.get("top").map(edge_from),
        bottom: value.get("bottom").map(edge_from),
        diagonal_up: value.get("diagonalUp").map(edge_from),
        diagonal_down: value.get("diagonalDown").map(edge_from),
        horizontal: value.get("horizontal").map(edge_from),
        vertical: value.get("vertical").map(edge_from),
    }
}

fn edge_from(value: &Value) -> BorderEdge {
    BorderEdge {
        style: string(value, "style").unwrap_or_else(|| "none".into()),
        color: string(value, "color"),
    }
}

fn xf_from(value: &Value) -> CellXf {
    CellXf {
        font_id: u32_field(value, "fontId"),
        fill_id: u32_field(value, "fillId"),
        border_id: u32_field(value, "borderId"),
        num_fmt_id: u32_field(value, "numFmtId"),
        align_h: string(value, "alignH"),
        align_v: string(value, "alignV"),
        wrap_text: bool_field(value, "wrapText"),
        indent: number(value, "indent").map(|n| n as u32),
        text_rotation: number(value, "textRotation").map(|n| n as u32),
        shrink_to_fit: bool_field(value, "shrinkToFit"),
        reading_order: number(value, "readingOrder").map(|n| n as u32),
        own_font_color: bool_field(value, "ownFontColor"),
    }
}

fn num_fmt_from(value: &Value) -> NumFmt {
    NumFmt {
        num_fmt_id: u32_field(value, "numFmtId"),
        format_code: string(value, "formatCode").unwrap_or_default(),
        section_divisors: Vec::new(),
        section_locales: Vec::new(),
    }
}

fn dxf_from(value: &Value) -> Dxf {
    Dxf {
        font: value.get("font").map(font_from),
        fill: value.get("fill").map(fill_from),
        border: value.get("border").map(border_from),
        num_fmt: value.get("numFmt").map(num_fmt_from),
        font_toggles: value.get("fontToggles").map(|t| DxfFontToggles {
            bold: t.get("bold").and_then(|v| v.as_bool()),
            italic: t.get("italic").and_then(|v| v.as_bool()),
            underline: t.get("underline").and_then(|v| v.as_bool()),
            strike: t.get("strike").and_then(|v| v.as_bool()),
            automatic_color: t.get("automaticColor").and_then(|v| v.as_bool()),
        }),
    }
}

fn array<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn string(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(|v| v.as_str()).map(str::to_string)
}

fn number(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(|v| v.as_f64())
}

fn bool_field(value: &Value, key: &str) -> bool {
    value.get(key).and_then(|v| v.as_bool()).unwrap_or(false)
}

fn u32_field(value: &Value, key: &str) -> u32 {
    value.get(key).and_then(|v| v.as_u64()).unwrap_or(0) as u32
}
