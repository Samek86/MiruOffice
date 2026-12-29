//! Paragraph line breaking, justification, tabs, and run painting.
//!
//! Line-break policy is ported from the silurus TypeScript DOCX renderer
//! (`upstream-silurus/packages/docx/src/line-layout.ts` and the kinsoku
//! tables in `@silurus/ooxml-core`): greedy fill, CJK may break between
//! characters, and closing punctuation is kept off the start of a line.
//! MIT, already noticed in the MiruOffice design notes.

use docx_model::{BreakType, DocParagraph, DocRun, FieldRun, LineSpacing, TabStop, TextRun};
use miruoffice_core::{Color, DrawCmd, FontSpec, Point, Rect, TextRun as PaintRun};
use ooxml_common::math::MathNode;

use crate::color::parse_color;
use crate::measure::TextMeasurer;

const DEFAULT_FONT: &str = "Calibri";
const DEFAULT_SIZE: f32 = 11.0;
const DEFAULT_TAB: f32 = 36.0;
const LINK_BLUE: Color = Color::rgb(0x05, 0x63, 0xC1);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Vert {
    Baseline,
    Super,
    Sub,
}

#[derive(Clone)]
pub(crate) struct RunStyle {
    pub family: String,
    pub east_asia: Option<String>,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub color: Color,
    pub highlight: Option<Color>,
    vert: Vert,
    small_caps: bool,
    pub east_asian_vert: bool,
}

impl RunStyle {
    fn paint_size(&self) -> f32 {
        let mut size = self.size;
        if matches!(self.vert, Vert::Super | Vert::Sub) {
            size *= 0.65;
        }
        if self.small_caps {
            size *= 0.8;
        }
        size.max(1.0)
    }

    fn baseline_shift(&self) -> f32 {
        match self.vert {
            Vert::Super => -self.size * 0.35,
            Vert::Sub => self.size * 0.15,
            Vert::Baseline => 0.0,
        }
    }

    fn font_for(&self, text: &str) -> FontSpec {
        let family = if text.chars().any(is_cjk) {
            self.east_asia
                .clone()
                .unwrap_or_else(|| self.family.clone())
        } else {
            self.family.clone()
        };
        FontSpec::new(family, self.paint_size(), self.bold, self.italic)
    }
}

#[derive(Clone)]
enum Inline {
    Text {
        text: String,
        style: RunStyle,
    },
    Tab {
        style: RunStyle,
    },
    LineBreak,
    Image {
        path: String,
        width: f32,
        height: f32,
    },
    Shape {
        width: f32,
        height: f32,
        fill: Option<Color>,
        stroke: Option<Color>,
        stroke_width: f32,
        text: String,
        text_style: RunStyle,
    },
    Chart {
        width: f32,
        height: f32,
        cmds: Vec<DrawCmd>,
    },
}

#[derive(Clone)]
pub(crate) struct LaidPiece {
    pub x: f32,
    pub width: f32,
    pub kind: PieceKind,
}

#[derive(Clone)]
pub(crate) enum PieceKind {
    Text {
        text: String,
        style: RunStyle,
    },
    Image {
        path: String,
        width: f32,
        height: f32,
    },
    Shape {
        width: f32,
        height: f32,
        fill: Option<Color>,
        stroke: Option<Color>,
        stroke_width: f32,
        text: String,
        text_style: RunStyle,
    },
    Chart {
        width: f32,
        height: f32,
        cmds: Vec<DrawCmd>,
    },
    Leader {
        text: String,
        style: RunStyle,
    },
}

#[derive(Clone)]
pub(crate) struct LaidLine {
    pub height: f32,
    pub ascent: f32,
    pub pieces: Vec<LaidPiece>,
    pub width: f32,
    /// Extra vertical gap before this line so wrapTopAndBottom exclusions
    /// push the line below the float.
    pub gap_before: f32,
}

#[derive(Clone)]
pub(crate) struct LaidParagraph {
    pub lines: Vec<LaidLine>,
    pub space_before: f32,
    pub space_after: f32,
    pub keep_next: bool,
    pub keep_lines: bool,
    pub widow_control: bool,
    pub shading: Option<Color>,
    pub content_left: f32,
    pub content_width: f32,
    pub anchors: Vec<AnchorDraw>,
    pub borders: Option<docx_model::ParagraphBorders>,
}

#[derive(Clone)]
pub(crate) struct AnchorDraw {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub image: Option<String>,
    pub fill: Option<Color>,
    pub stroke: Option<Color>,
    pub stroke_width: f32,
    pub text: String,
    pub text_style: Option<RunStyle>,
    pub chart_cmds: Option<Vec<DrawCmd>>,
    pub y_from_para: bool,
    pub y_from_margin: bool,
    pub y_from_page: bool,
    pub wrap_mode: Option<String>,
    pub dist_left: f32,
    pub dist_right: f32,
    pub dist_top: f32,
    pub dist_bottom: f32,
    pub layout_in_cell: bool,
}

/// Axis-aligned wrap exclusion in page coordinates.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WrapBox {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub top_and_bottom: bool,
}

pub(crate) struct ParaLayoutCtx<'a> {
    pub measurer: &'a dyn TextMeasurer,
    pub content_left: f32,
    pub content_width: f32,
    pub default_tab: f32,
    pub page_number: u32,
    pub page_count: u32,
    pub footnote_seq: &'a mut dyn FnMut(&str, &str) -> String,
    pub wrap_boxes: &'a [WrapBox],
    pub line_origin_y: f32,
    pub margin_top: f32,
    pub margin_left: f32,
    pub margin_right: f32,
    pub margin_bottom: f32,
    pub page_width: f32,
    pub page_height: f32,
}

pub(crate) fn layout_paragraph(p: &DocParagraph, ctx: &mut ParaLayoutCtx<'_>) -> LaidParagraph {
    let mut inlines = flatten_runs(p, ctx);
    if let Some(num) = p.numbering.as_ref() {
        let marker = if num.text.is_empty() {
            fallback_marker(&num.format, 1)
        } else {
            num.text.clone()
        };
        let style = marker_style(p, num);
        inlines.insert(
            0,
            Inline::Text {
                text: marker,
                style: style.clone(),
            },
        );
        inlines.insert(1, Inline::Tab { style });
    }

    let indent_left = p.indent_left as f32;
    let indent_right = p.indent_right as f32;
    let indent_first = p.indent_first as f32;
    let usable = (ctx.content_width - indent_left - indent_right).max(12.0);
    let first_extra = indent_first;
    let mut tab_para = p.clone();
    if let Some(num) = p.numbering.as_ref()
        && tab_para.tab_stops.is_empty()
        && num.tab > 0.0
    {
        tab_para.tab_stops.push(TabStop {
            pos: num.tab,
            alignment: "left".into(),
            leader: "none".into(),
        });
    }
    let lines = break_lines(&inlines, usable, first_extra, &tab_para, ctx, indent_left);
    let align = if p.alignment.is_empty() {
        "left"
    } else {
        p.alignment.as_str()
    };
    let mut laid = Vec::new();
    let line_count = lines.len();
    let mut line_y = ctx.line_origin_y;
    for (i, mut line) in lines.into_iter().enumerate() {
        let first = i == 0;
        let last = i + 1 == line_count;
        let skipped = skip_top_and_bottom(line_y, line.height, ctx.wrap_boxes);
        line.gap_before = (skipped - line_y).max(0.0);
        line_y = skipped;
        // Positive first-line indent shifts the first line right; a hanging
        // indent (negative) shifts it left of the continuation indent.
        let shift = if first { first_extra } else { 0.0 };
        let split = wrap_split(
            ctx.wrap_boxes,
            line_y,
            line_y + line.height,
            ctx.content_left,
            ctx.content_width,
        );
        let (wrap_left, wrap_right) = if split.is_some() {
            (0.0, 0.0)
        } else {
            wrap_insets(
                ctx.wrap_boxes,
                line_y,
                line_y + line.height,
                ctx.content_left,
                ctx.content_width,
            )
        };
        let line_left = indent_left + shift + wrap_left;
        if split.is_none() {
            let line_width = (usable - shift - wrap_left - wrap_right).max(8.0);
            apply_align(&mut line, align, line_width, last);
        }
        for piece in &mut line.pieces {
            piece.x += line_left;
        }
        line_y += line.height;
        laid.push(line);
    }
    if laid.is_empty() {
        let size = p.default_font_size.unwrap_or(DEFAULT_SIZE as f64) as f32;
        let height = line_height(p, size);
        let skipped = skip_top_and_bottom(ctx.line_origin_y, height, ctx.wrap_boxes);
        laid.push(LaidLine {
            height,
            ascent: size * 0.8,
            pieces: Vec::new(),
            width: 0.0,
            gap_before: (skipped - ctx.line_origin_y).max(0.0),
        });
    }

    let mut anchors = Vec::new();
    collect_anchors(p, ctx, &mut anchors);

    LaidParagraph {
        lines: laid,
        space_before: p.space_before as f32,
        space_after: p.space_after as f32,
        keep_next: p.keep_next,
        keep_lines: p.keep_lines,
        widow_control: p.widow_control,
        shading: p.shading.as_deref().and_then(crate::color::parse_color_str),
        content_left: ctx.content_left,
        content_width: ctx.content_width,
        anchors,
        borders: p.borders.clone(),
    }
}

pub(crate) enum InlineVert {
    Text {
        text: String,
        style: RunStyle,
        tate_chu_yoko: bool,
    },
    Break,
}

pub(crate) fn flatten_runs_for_vertical(
    p: &DocParagraph,
    ctx: &mut ParaLayoutCtx<'_>,
) -> Vec<InlineVert> {
    let mut out = Vec::new();
    for inline in flatten_runs(p, ctx) {
        match inline {
            Inline::Text { text, style } => {
                let tcy = style.east_asian_vert;
                out.push(InlineVert::Text {
                    text,
                    style,
                    tate_chu_yoko: tcy,
                });
            }
            Inline::LineBreak => out.push(InlineVert::Break),
            _ => {}
        }
    }
    out
}

pub(crate) fn style_font(style: &RunStyle, text: &str) -> FontSpec {
    style.font_for(text)
}

fn flatten_runs(p: &DocParagraph, ctx: &mut ParaLayoutCtx<'_>) -> Vec<Inline> {
    let mut out = Vec::new();
    for run in &p.runs {
        match run {
            DocRun::Text(t) => {
                let mut text = t.text.clone();
                if let Some(note) = t.note_ref.as_ref() {
                    text = (ctx.footnote_seq)(&note.kind, &note.id);
                }
                if t.all_caps || t.small_caps {
                    text = text.to_uppercase();
                }
                if text.contains('\t') {
                    let style = style_from_text(t);
                    for (i, part) in text.split('\t').enumerate() {
                        if i > 0 {
                            out.push(Inline::Tab {
                                style: style.clone(),
                            });
                        }
                        if !part.is_empty() {
                            out.push(Inline::Text {
                                text: part.to_string(),
                                style: style.clone(),
                            });
                        }
                    }
                } else if !text.is_empty() {
                    out.push(Inline::Text {
                        text,
                        style: style_from_text(t),
                    });
                }
            }
            DocRun::Field(f) => {
                let text = field_text(f, ctx.page_number, ctx.page_count);
                if !text.is_empty() {
                    out.push(Inline::Text {
                        text,
                        style: style_from_field(f),
                    });
                }
            }
            DocRun::Break { break_type, .. } => {
                if matches!(break_type, BreakType::Line) {
                    out.push(Inline::LineBreak);
                }
            }
            DocRun::Image(img) if !img.anchor => {
                out.push(Inline::Image {
                    path: img.image_path.clone(),
                    width: img.width_pt as f32,
                    height: img.height_pt as f32,
                });
            }
            DocRun::Chart(chart) if !chart.anchor => {
                let width = chart.width_pt as f32;
                let height = chart.height_pt as f32;
                let mut cmds = Vec::new();
                crate::chart::paint_chart(
                    &mut cmds,
                    chart.chart.as_ref(),
                    miruoffice_core::Rect::new(0.0, 0.0, width, height),
                    ctx.measurer,
                );
                out.push(Inline::Chart {
                    width,
                    height,
                    cmds,
                });
            }
            DocRun::Shape(shape) if shape.inline => {
                let text = shape
                    .text_blocks
                    .iter()
                    .map(|b| b.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                out.push(Inline::Shape {
                    width: shape.width_pt as f32,
                    height: shape.height_pt as f32,
                    fill: shape_fill(shape.fill.as_ref()),
                    stroke: shape
                        .stroke
                        .as_deref()
                        .and_then(crate::color::parse_color_str),
                    stroke_width: shape.stroke_width as f32,
                    text,
                    text_style: default_style(p),
                });
            }
            DocRun::Math {
                nodes, font_size, ..
            } => {
                let text = math_plain(nodes);
                if !text.is_empty() {
                    let mut style = default_style(p);
                    style.size = *font_size as f32;
                    style.italic = true;
                    out.push(Inline::Text { text, style });
                }
            }
            DocRun::PTab {
                leader, font_size, ..
            } => {
                let mut style = default_style(p);
                style.size = *font_size as f32;
                out.push(Inline::Tab { style });
                let _ = leader;
            }
            _ => {}
        }
    }
    out
}

fn layout_in_cell(acq: Option<&docx_model::AnchorAcquisitionWire>) -> bool {
    acq.and_then(|a| a.behavior.layout_in_cell).unwrap_or(false)
}

fn resolve_anchor_x(
    offset: f32,
    width: f32,
    align: Option<&str>,
    from_margin: bool,
    relative_from: Option<&str>,
    ctx: &ParaLayoutCtx<'_>,
) -> f32 {
    if let Some(align) = align {
        let (band_left, band_width) = match relative_from {
            Some("page") => (0.0, ctx.page_width),
            Some("column") | Some("character") => (ctx.content_left, ctx.content_width),
            _ if from_margin || matches!(relative_from, Some("margin")) => (
                ctx.margin_left,
                (ctx.page_width - ctx.margin_left - ctx.margin_right).max(1.0),
            ),
            _ => (ctx.content_left, ctx.content_width),
        };
        return match align {
            "center" => band_left + ((band_width - width) * 0.5).max(0.0),
            "right" | "outside" => band_left + (band_width - width).max(0.0),
            _ => band_left,
        };
    }
    if from_margin {
        ctx.margin_left + offset
    } else {
        offset
    }
}

fn collect_anchors(p: &DocParagraph, ctx: &ParaLayoutCtx<'_>, out: &mut Vec<AnchorDraw>) {
    for run in &p.runs {
        match run {
            DocRun::Image(img) if img.anchor => {
                let width = img.width_pt as f32;
                let x = resolve_anchor_x(
                    img.anchor_x_pt as f32,
                    width,
                    img.anchor_x_align.as_deref(),
                    img.anchor_x_from_margin,
                    img.anchor_x_relative_from.as_deref(),
                    ctx,
                );
                let y_from_page = img.anchor_y_relative_from.as_deref() == Some("page");
                let y_from_margin = !y_from_page
                    && (img
                        .anchor_y_relative_from
                        .as_deref()
                        .is_some_and(|s| s == "margin" || s == "topMargin")
                        || (!img.anchor_y_from_para
                            && ctx.margin_top > 0.0
                            && img.anchor_y_pt > 0.0));
                let height = img.height_pt as f32;
                let y = aligned_anchor_y(
                    img.anchor_y_pt as f32,
                    height,
                    ctx,
                    img.anchor_y_align.as_deref(),
                    y_from_page,
                    y_from_margin,
                );
                out.push(AnchorDraw {
                    x,
                    y,
                    width,
                    height,
                    image: Some(img.image_path.clone()),
                    fill: None,
                    stroke: None,
                    stroke_width: 0.0,
                    text: String::new(),
                    text_style: None,
                    chart_cmds: None,
                    y_from_para: img.anchor_y_from_para,
                    y_from_margin,
                    y_from_page,
                    wrap_mode: img.wrap_mode.clone(),
                    dist_left: img.dist_left as f32,
                    dist_right: img.dist_right as f32,
                    dist_top: img.dist_top as f32,
                    dist_bottom: img.dist_bottom as f32,
                    layout_in_cell: layout_in_cell(img.anchor_acquisition.as_ref()),
                });
            }
            DocRun::Chart(chart) if chart.anchor => {
                let width = chart.width_pt as f32;
                let height = chart.height_pt as f32;
                let x = resolve_anchor_x(
                    chart.anchor_x_pt as f32,
                    width,
                    chart.anchor_x_align.as_deref(),
                    chart.anchor_x_from_margin,
                    chart.anchor_x_relative_from.as_deref(),
                    ctx,
                );
                let mut cmds = Vec::new();
                crate::chart::paint_chart(
                    &mut cmds,
                    chart.chart.as_ref(),
                    miruoffice_core::Rect::new(0.0, 0.0, width, height),
                    ctx.measurer,
                );
                let y_from_page = chart.anchor_y_relative_from.as_deref() == Some("page");
                let y_from_margin = !y_from_page
                    && chart
                        .anchor_y_relative_from
                        .as_deref()
                        .is_some_and(|s| s == "margin" || s == "topMargin");
                let y = aligned_anchor_y(
                    chart.anchor_y_pt as f32,
                    height,
                    ctx,
                    chart.anchor_y_align.as_deref(),
                    y_from_page,
                    y_from_margin,
                );
                out.push(AnchorDraw {
                    x,
                    y,
                    width,
                    height,
                    image: None,
                    fill: None,
                    stroke: None,
                    stroke_width: 0.0,
                    text: String::new(),
                    text_style: None,
                    chart_cmds: Some(cmds),
                    y_from_para: chart.anchor_y_from_para,
                    y_from_margin,
                    y_from_page,
                    wrap_mode: chart.wrap_mode.clone(),
                    dist_left: chart.dist_left as f32,
                    dist_right: chart.dist_right as f32,
                    dist_top: chart.dist_top as f32,
                    dist_bottom: chart.dist_bottom as f32,
                    layout_in_cell: layout_in_cell(chart.anchor_acquisition.as_ref()),
                });
            }
            DocRun::Shape(shape) if !shape.inline => {
                let width = shape.width_pt as f32;
                let x = resolve_anchor_x(
                    shape.anchor_x_pt as f32,
                    width,
                    shape.anchor_x_align.as_deref(),
                    shape.anchor_x_from_margin,
                    shape.anchor_x_relative_from.as_deref(),
                    ctx,
                );
                let text = shape
                    .text_blocks
                    .iter()
                    .map(|b| b.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                let y_from_page = shape.anchor_y_relative_from.as_deref() == Some("page");
                let y_from_margin = !y_from_page
                    && shape
                        .anchor_y_relative_from
                        .as_deref()
                        .is_some_and(|s| s == "margin" || s == "topMargin");
                let height = shape.height_pt as f32;
                let y = aligned_anchor_y(
                    shape.anchor_y_pt as f32,
                    height,
                    ctx,
                    shape.anchor_y_align.as_deref(),
                    y_from_page,
                    y_from_margin,
                );
                out.push(AnchorDraw {
                    x,
                    y,
                    width,
                    height,
                    image: None,
                    fill: shape_fill(shape.fill.as_ref()),
                    stroke: shape
                        .stroke
                        .as_deref()
                        .and_then(crate::color::parse_color_str),
                    stroke_width: shape.stroke_width as f32,
                    text,
                    text_style: Some(default_style(p)),
                    chart_cmds: None,
                    y_from_para: shape.anchor_y_from_para,
                    y_from_margin,
                    y_from_page,
                    wrap_mode: shape.wrap_mode.clone(),
                    dist_left: shape.dist_left as f32,
                    dist_right: shape.dist_right as f32,
                    dist_top: shape.dist_top as f32,
                    dist_bottom: shape.dist_bottom as f32,
                    layout_in_cell: layout_in_cell(shape.anchor_acquisition.as_ref()),
                });
            }
            _ => {}
        }
    }
}

fn break_lines(
    inlines: &[Inline],
    usable: f32,
    first_extra: f32,
    p: &DocParagraph,
    ctx: &ParaLayoutCtx<'_>,
    indent_left: f32,
) -> Vec<LaidLine> {
    let measurer = ctx.measurer;
    let tokens = tokenize(inlines, measurer);
    let mut lines = Vec::new();
    let mut i = 0;
    let mut first = true;
    let mut y = ctx.line_origin_y;
    while i < tokens.len() {
        let extra = if first { first_extra } else { 0.0 };
        y = skip_top_and_bottom(y, DEFAULT_SIZE * 1.4, ctx.wrap_boxes);
        let split = wrap_split(
            ctx.wrap_boxes,
            y,
            y + DEFAULT_SIZE * 1.4,
            ctx.content_left,
            ctx.content_width,
        );
        let (wrap_left, wrap_right) = if split.is_some() {
            (0.0, 0.0)
        } else {
            wrap_insets(
                ctx.wrap_boxes,
                y,
                y + DEFAULT_SIZE * 1.4,
                ctx.content_left,
                ctx.content_width,
            )
        };
        let line_usable = (usable - wrap_left - wrap_right).max(8.0);
        let mut line_width = (line_usable - extra).max(8.0);
        let mut slot_origin = 0.0_f32;
        if let Some((left_w, _, _)) = split {
            line_width = (left_w - extra).max(8.0);
        }
        let mut pieces: Vec<LaidPiece> = Vec::new();
        let mut x = 0.0;
        let mut max_size: f32 = DEFAULT_SIZE;
        let mut max_img: f32 = 0.0;
        let start = i;
        let mut hit_break = false;
        while i < tokens.len() {
            match &tokens[i] {
                Token::Break => {
                    i += 1;
                    hit_break = true;
                    break;
                }
                Token::Tab { style } => {
                    let origin = indent_left + extra + slot_origin;
                    let stop = next_tab_stop(origin + x, &p.tab_stops, ctx.default_tab);
                    let (follow_w, decimal_w) = measure_tab_follow(&tokens, i + 1, measurer);
                    let target_abs = match stop.alignment.as_str() {
                        "right" => stop.pos - follow_w,
                        "center" => stop.pos - follow_w / 2.0,
                        "decimal" => stop.pos - decimal_w,
                        _ => stop.pos,
                    };
                    let next = (target_abs - origin).max(x);
                    let tab_w = (next - x).max(0.0);
                    pieces.push(LaidPiece {
                        x: slot_origin + x,
                        width: tab_w,
                        kind: PieceKind::Leader {
                            text: String::new(),
                            style: style.clone(),
                        },
                    });
                    x += tab_w;
                    max_size = max_size.max(style.size);
                    i += 1;
                }
                Token::Image {
                    path,
                    width,
                    height,
                } => {
                    if x > 0.0 && x + width > line_width {
                        break;
                    }
                    pieces.push(LaidPiece {
                        x: slot_origin + x,
                        width: *width,
                        kind: PieceKind::Image {
                            path: path.clone(),
                            width: *width,
                            height: *height,
                        },
                    });
                    x += width;
                    max_img = max_img.max(*height);
                    i += 1;
                }
                Token::Shape {
                    width,
                    height,
                    fill,
                    stroke,
                    stroke_width,
                    text,
                    text_style,
                } => {
                    if x > 0.0 && x + width > line_width {
                        break;
                    }
                    pieces.push(LaidPiece {
                        x: slot_origin + x,
                        width: *width,
                        kind: PieceKind::Shape {
                            width: *width,
                            height: *height,
                            fill: *fill,
                            stroke: *stroke,
                            stroke_width: *stroke_width,
                            text: text.clone(),
                            text_style: text_style.clone(),
                        },
                    });
                    x += width;
                    max_img = max_img.max(*height);
                    i += 1;
                }
                Token::Chart {
                    width,
                    height,
                    cmds,
                } => {
                    if x > 0.0 && x + width > line_width {
                        break;
                    }
                    pieces.push(LaidPiece {
                        x: slot_origin + x,
                        width: *width,
                        kind: PieceKind::Chart {
                            width: *width,
                            height: *height,
                            cmds: cmds.clone(),
                        },
                    });
                    x += width;
                    max_img = max_img.max(*height);
                    i += 1;
                }
                Token::Word { text, style, width } => {
                    let w = *width;
                    let fits = x + w <= line_width + 0.01 || x == 0.0;
                    if !fits {
                        break;
                    }
                    // Kinsoku: do not start a line with closing punctuation.
                    if x == 0.0
                        && !first_or_empty_ok(&pieces)
                        && text.chars().next().is_some_and(is_closing_punct)
                        && let Some(prev) = lines.last_mut()
                    {
                        steal_from_previous(prev, text, style, measurer);
                    }
                    pieces.push(LaidPiece {
                        x: slot_origin + x,
                        width: w,
                        kind: PieceKind::Text {
                            text: text.clone(),
                            style: style.clone(),
                        },
                    });
                    x += w;
                    max_size = max_size.max(style.size);
                    i += 1;
                }
            }
        }
        if !hit_break
            && let Some((_, right_origin, right_w)) = split
            && slot_origin == 0.0
            && i < tokens.len()
        {
            slot_origin = right_origin;
            line_width = right_w.max(8.0);
            x = 0.0;
            while i < tokens.len() {
                match &tokens[i] {
                    Token::Break => {
                        i += 1;
                        break;
                    }
                    Token::Word { text, style, width } => {
                        let w = *width;
                        let fits = x + w <= line_width + 0.01 || x == 0.0;
                        if !fits {
                            break;
                        }
                        pieces.push(LaidPiece {
                            x: slot_origin + x,
                            width: w,
                            kind: PieceKind::Text {
                                text: text.clone(),
                                style: style.clone(),
                            },
                        });
                        x += w;
                        max_size = max_size.max(style.size);
                        i += 1;
                    }
                    Token::Tab { style } => {
                        pieces.push(LaidPiece {
                            x: slot_origin + x,
                            width: ctx.default_tab,
                            kind: PieceKind::Leader {
                                text: String::new(),
                                style: style.clone(),
                            },
                        });
                        x += ctx.default_tab;
                        i += 1;
                    }
                    _ => break,
                }
            }
        }
        if i == start {
            // Force progress on an oversized token.
            if let Some(Token::Word { text, style, width }) = tokens.get(i) {
                pieces.push(LaidPiece {
                    x: slot_origin,
                    width: *width,
                    kind: PieceKind::Text {
                        text: text.clone(),
                        style: style.clone(),
                    },
                });
                max_size = max_size.max(style.size);
                x += width;
                i += 1;
            } else {
                i += 1;
            }
        }
        // Kinsoku: closing punctuation stays on this line even if it overflows.
        while i < tokens.len() {
            if let Token::Word { text, style, width } = &tokens[i]
                && text.chars().all(is_closing_punct)
            {
                pieces.push(LaidPiece {
                    x: slot_origin + x,
                    width: *width,
                    kind: PieceKind::Text {
                        text: text.clone(),
                        style: style.clone(),
                    },
                });
                x += width;
                i += 1;
            } else {
                break;
            }
        }
        // If this new line would start with closing punctuation, move that
        // mark onto the previous line.
        if pieces.is_empty()
            && let Some(Token::Word { text, style, width }) = tokens.get(i)
            && text.chars().all(is_closing_punct)
            && let Some(prev) = lines.last_mut()
        {
            let px = prev.width;
            prev.pieces.push(LaidPiece {
                x: px,
                width: *width,
                kind: PieceKind::Text {
                    text: text.clone(),
                    style: style.clone(),
                },
            });
            prev.width += width;
            i += 1;
            first = false;
            continue;
        }
        let natural = (max_size * 1.15).max(max_img + 2.0);
        let height = line_height(p, natural);
        let used = pieces.iter().map(|pce| pce.x + pce.width).fold(x, f32::max);
        laid_push_line(&mut lines, pieces, used, height, max_size * 0.8);
        y += height;
        first = false;
    }
    lines
}

/// Ignore a 1 pt graze at a wrap edge. Word keeps the next line full-width
/// when it starts on the frame bottom; a sub-point overlap otherwise steals
/// a whole extra wrap line and pushes later floats down the page.
const WRAP_EDGE_SLOP: f32 = 1.0;

fn line_hits_wrap(line_top: f32, line_bottom: f32, w: &WrapBox) -> bool {
    line_bottom > w.top + WRAP_EDGE_SLOP && line_top < w.bottom - WRAP_EDGE_SLOP
}

fn wrap_insets(
    wraps: &[WrapBox],
    line_top: f32,
    line_bottom: f32,
    content_left: f32,
    content_width: f32,
) -> (f32, f32) {
    let content_right = content_left + content_width;
    let mut left = 0.0_f32;
    let mut right = 0.0_f32;
    for w in wraps {
        if w.top_and_bottom || !line_hits_wrap(line_top, line_bottom, w) {
            continue;
        }
        let mid = (content_left + content_right) * 0.5;
        if w.left >= mid {
            right = right.max((content_right - w.left).max(0.0));
        } else if w.right <= mid {
            left = left.max((w.right - content_left).max(0.0));
        } else {
            let left_space = (w.left - content_left).max(0.0);
            let right_space = (content_right - w.right).max(0.0);
            if left_space >= 36.0 && right_space >= 36.0 {
                // Both sides stay usable; wrap_split fills left then right.
                continue;
            }
            // One side is too narrow: keep the larger remaining side.
            if left_space >= right_space {
                right = right.max(content_width - left_space);
            } else {
                left = left.max(content_width - right_space);
            }
        }
    }
    (left, right)
}

/// When a float sits in the middle and both sides have room, return
/// `(left_width, right_origin, right_width)` in content-left coordinates.
fn wrap_split(
    wraps: &[WrapBox],
    line_top: f32,
    line_bottom: f32,
    content_left: f32,
    content_width: f32,
) -> Option<(f32, f32, f32)> {
    let content_right = content_left + content_width;
    let mid = (content_left + content_right) * 0.5;
    for w in wraps {
        if w.top_and_bottom || !line_hits_wrap(line_top, line_bottom, w) {
            continue;
        }
        if w.left < mid && w.right > mid {
            let left_space = (w.left - content_left).max(0.0);
            let right_space = (content_right - w.right).max(0.0);
            if left_space >= 36.0 && right_space >= 36.0 {
                return Some((left_space, w.right - content_left, right_space));
            }
        }
    }
    None
}

pub(crate) fn wrap_box_from_anchor(
    a: &AnchorDraw,
    para_top: f32,
    margin_top: f32,
) -> Option<WrapBox> {
    let mode = a.wrap_mode.as_deref().unwrap_or("none");
    if !matches!(mode, "square" | "tight" | "through" | "topAndBottom") {
        return None;
    }
    let y = resolve_anchor_y(a, para_top, margin_top);
    Some(WrapBox {
        left: a.x - a.dist_left,
        top: y - a.dist_top,
        right: a.x + a.width + a.dist_right,
        bottom: y + a.height + a.dist_bottom,
        top_and_bottom: mode == "topAndBottom",
    })
}

pub(crate) fn skip_top_and_bottom(y: f32, line_h: f32, wraps: &[WrapBox]) -> f32 {
    skip_top_and_bottom_if(y, line_h, wraps, |_| true)
}

/// Skip wraps that already started above `y`. A paragraph keeps its own
/// anchor line even when a top-and-bottom object begins on that line.
pub(crate) fn skip_wraps_started_above(y: f32, line_h: f32, wraps: &[WrapBox]) -> f32 {
    skip_top_and_bottom_if(y, line_h, wraps, |w| w.top < y - 0.01)
}

fn skip_top_and_bottom_if(
    y: f32,
    line_h: f32,
    wraps: &[WrapBox],
    pred: impl Fn(&WrapBox) -> bool,
) -> f32 {
    let mut y = y;
    for _ in 0..8 {
        let mut moved = false;
        for w in wraps {
            if !w.top_and_bottom || !pred(w) {
                continue;
            }
            if y + line_h > w.top + WRAP_EDGE_SLOP && y < w.bottom - WRAP_EDGE_SLOP {
                y = w.bottom;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    y
}

pub(crate) fn resolve_anchor_y(a: &AnchorDraw, para_top: f32, margin_top: f32) -> f32 {
    if a.y_from_para {
        para_top + a.y
    } else if a.y_from_margin {
        margin_top + a.y
    } else if a.y_from_page {
        a.y
    } else if a.y.abs() < 0.01 {
        para_top
    } else {
        a.y
    }
}

fn aligned_anchor_y(
    y: f32,
    height: f32,
    ctx: &ParaLayoutCtx<'_>,
    align: Option<&str>,
    y_from_page: bool,
    y_from_margin: bool,
) -> f32 {
    match align {
        Some("top") if y_from_page => 0.0,
        Some("top") if y_from_margin => ctx.margin_top,
        Some("center") if y_from_page => ((ctx.page_height - height) * 0.5).max(0.0),
        Some("center") if y_from_margin => {
            ctx.margin_top
                + ((ctx.page_height - ctx.margin_top - ctx.margin_bottom - height) * 0.5).max(0.0)
        }
        Some("bottom") if y_from_page => (ctx.page_height - height).max(0.0),
        Some("bottom") if y_from_margin => {
            (ctx.page_height - ctx.margin_bottom - height).max(ctx.margin_top)
        }
        _ => y,
    }
}

fn first_or_empty_ok(pieces: &[LaidPiece]) -> bool {
    pieces.is_empty()
}

fn steal_from_previous(
    _prev: &mut LaidLine,
    _text: &str,
    _style: &RunStyle,
    _measurer: &dyn TextMeasurer,
) {
}

fn laid_push_line(
    lines: &mut Vec<LaidLine>,
    pieces: Vec<LaidPiece>,
    width: f32,
    height: f32,
    ascent: f32,
) {
    lines.push(LaidLine {
        height,
        ascent,
        pieces,
        width,
        gap_before: 0.0,
    });
}

fn apply_align(line: &mut LaidLine, align: &str, line_width: f32, last: bool) {
    let used = line.width;
    match align {
        "center" => {
            let dx = ((line_width - used) / 2.0).max(0.0);
            for p in &mut line.pieces {
                p.x += dx;
            }
        }
        "right" => {
            let dx = (line_width - used).max(0.0);
            for p in &mut line.pieces {
                p.x += dx;
            }
        }
        "both" | "justify" if !last => {
            justify_line(line, line_width);
        }
        _ => {}
    }
}

fn justify_line(line: &mut LaidLine, line_width: f32) {
    let extra = line_width - line.width;
    if extra <= 0.5 {
        return;
    }
    let mut gaps = 0usize;
    for piece in &line.pieces {
        if let PieceKind::Text { text, .. } = &piece.kind {
            gaps += text.chars().filter(|c| *c == ' ').count();
        }
    }
    if gaps == 0 {
        return;
    }
    let add = extra / gaps as f32;
    let mut shift = 0.0;
    for piece in &mut line.pieces {
        piece.x += shift;
        if let PieceKind::Text { text, style } = &piece.kind {
            let spaces = text.chars().filter(|c| *c == ' ').count();
            if spaces > 0 {
                // Expand by rewriting as spaced pieces at paint time via extra width.
                piece.width += add * spaces as f32;
                shift += add * spaces as f32;
                let _ = style;
            }
        }
    }
    line.width = line_width;
}

#[derive(Clone)]
enum Token {
    Word {
        text: String,
        style: RunStyle,
        width: f32,
    },
    Tab {
        style: RunStyle,
    },
    Break,
    Image {
        path: String,
        width: f32,
        height: f32,
    },
    Shape {
        width: f32,
        height: f32,
        fill: Option<Color>,
        stroke: Option<Color>,
        stroke_width: f32,
        text: String,
        text_style: RunStyle,
    },
    Chart {
        width: f32,
        height: f32,
        cmds: Vec<DrawCmd>,
    },
}

fn tokenize(inlines: &[Inline], measurer: &dyn TextMeasurer) -> Vec<Token> {
    let mut tokens = Vec::new();
    for inline in inlines {
        match inline {
            Inline::LineBreak => tokens.push(Token::Break),
            Inline::Tab { style } => tokens.push(Token::Tab {
                style: style.clone(),
            }),
            Inline::Image {
                path,
                width,
                height,
            } => tokens.push(Token::Image {
                path: path.clone(),
                width: *width,
                height: *height,
            }),
            Inline::Shape {
                width,
                height,
                fill,
                stroke,
                stroke_width,
                text,
                text_style,
            } => tokens.push(Token::Shape {
                width: *width,
                height: *height,
                fill: *fill,
                stroke: *stroke,
                stroke_width: *stroke_width,
                text: text.clone(),
                text_style: text_style.clone(),
            }),
            Inline::Chart {
                width,
                height,
                cmds,
            } => tokens.push(Token::Chart {
                width: *width,
                height: *height,
                cmds: cmds.clone(),
            }),
            Inline::Text { text, style } => {
                for word in split_words(text) {
                    let font = style.font_for(&word);
                    let width = measurer.measure(&word, &font);
                    tokens.push(Token::Word {
                        text: word,
                        style: style.clone(),
                        width,
                    });
                }
            }
        }
    }
    tokens
}

fn split_words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == ' ' {
            if !buf.is_empty() {
                out.push(std::mem::take(&mut buf));
            }
            let mut spaces = String::from(' ');
            i += 1;
            while i < chars.len() && chars[i] == ' ' {
                spaces.push(' ');
                i += 1;
            }
            out.push(spaces);
            continue;
        }
        if is_cjk(ch) || is_closing_punct(ch) {
            if !buf.is_empty() {
                out.push(std::mem::take(&mut buf));
            }
            out.push(ch.to_string());
            i += 1;
            continue;
        }
        buf.push(ch);
        i += 1;
    }
    if !buf.is_empty() {
        out.push(buf);
    }
    out
}

struct TabTarget {
    pos: f32,
    alignment: String,
}

fn next_tab_stop(x: f32, stops: &[TabStop], default_tab: f32) -> TabTarget {
    let mut best: Option<TabTarget> = None;
    for stop in stops {
        if stop.alignment == "clear" {
            continue;
        }
        let pos = stop.pos as f32;
        if pos > x + 0.5 && best.as_ref().is_none_or(|b| pos < b.pos) {
            best = Some(TabTarget {
                pos,
                alignment: stop.alignment.clone(),
            });
        }
    }
    if let Some(stop) = best {
        return stop;
    }
    let step = if default_tab > 1.0 {
        default_tab
    } else {
        DEFAULT_TAB
    };
    TabTarget {
        pos: ((x / step).floor() + 1.0) * step,
        alignment: "left".into(),
    }
}

fn measure_tab_follow(tokens: &[Token], start: usize, measurer: &dyn TextMeasurer) -> (f32, f32) {
    let mut width = 0.0;
    let mut decimal = None;
    let mut before_decimal = 0.0;
    for token in tokens.iter().skip(start) {
        match token {
            Token::Tab { .. } | Token::Break => break,
            Token::Word {
                text,
                style,
                width: w,
            } => {
                if decimal.is_none() {
                    if let Some(idx) = text.find('.') {
                        let prefix = &text[..idx];
                        let prefix_w = if prefix.is_empty() {
                            0.0
                        } else {
                            measurer.measure(prefix, &style.font_for(prefix))
                        };
                        decimal = Some(before_decimal + prefix_w);
                    } else {
                        before_decimal += *w;
                    }
                }
                width += *w;
            }
            Token::Image { width: w, .. }
            | Token::Shape { width: w, .. }
            | Token::Chart { width: w, .. } => {
                width += *w;
                if decimal.is_none() {
                    before_decimal += *w;
                }
            }
        }
    }
    (width, decimal.unwrap_or(width))
}

fn line_height(p: &DocParagraph, natural: f32) -> f32 {
    match &p.line_spacing {
        None => natural,
        Some(LineSpacing { value, rule, .. }) => match rule.as_str() {
            "exact" => (*value as f32).max(1.0),
            "atLeast" => natural.max(*value as f32),
            _ => {
                // auto: value is a multiplier (1.0 = single, 1.15, 2.0, …)
                let mul = if *value > 10.0 {
                    // defensive: some producers store 240ths
                    (*value as f32) / 240.0
                } else {
                    *value as f32
                };
                (natural * mul.max(0.5)).max(1.0)
            }
        },
    }
}

pub(crate) fn paint_paragraph(para: &LaidParagraph, origin_y: f32, cmds: &mut Vec<DrawCmd>) {
    let mut y = origin_y + para.space_before;
    let border_pad = paragraph_border_pad(para);
    y += border_pad.0;
    if let Some(color) = para.shading {
        let h: f32 = para.lines.iter().map(|l| l.height).sum();
        cmds.push(DrawCmd::FillRect {
            rect: Rect::new(para.content_left, y, para.content_width, h),
            color,
        });
    }
    paint_paragraph_borders(para, y, cmds, true, true, false);
    for line in &para.lines {
        y += line.gap_before;
        let baseline = y + line.ascent;
        for piece in &line.pieces {
            let x = para.content_left + piece.x;
            match &piece.kind {
                PieceKind::Text { text, style } | PieceKind::Leader { text, style } => {
                    paint_text_piece(cmds, text, style, x, baseline, piece.width);
                }
                PieceKind::Image {
                    path,
                    width,
                    height,
                } => {
                    cmds.push(DrawCmd::ImagePath {
                        rect: Rect::new(x, y + line.height - height, *width, *height),
                        path: path.clone(),
                    });
                }
                PieceKind::Shape {
                    width,
                    height,
                    fill,
                    stroke,
                    stroke_width,
                    text,
                    text_style,
                } => {
                    let rect = Rect::new(x, y, *width, *height);
                    if let Some(color) = fill {
                        cmds.push(DrawCmd::FillRect {
                            rect,
                            color: *color,
                        });
                    }
                    if let Some(color) = stroke {
                        cmds.push(DrawCmd::StrokeRect {
                            rect,
                            color: *color,
                            width: stroke_width.max(0.5),
                        });
                    }
                    if !text.is_empty() {
                        paint_text_piece(
                            cmds,
                            text,
                            text_style,
                            x + 3.0,
                            y + text_style.size,
                            *width,
                        );
                    }
                }
                PieceKind::Chart {
                    width,
                    height,
                    cmds: chart_cmds,
                } => {
                    let mut painted = chart_cmds.clone();
                    let top = y + line.height - height;
                    crate::chart::offset_cmds(&mut painted, x, top);
                    cmds.push(DrawCmd::PushClip {
                        rect: Rect::new(x, top, *width, *height),
                    });
                    cmds.extend(painted);
                    cmds.push(DrawCmd::PopClip);
                }
            }
        }
        y += line.height;
    }
}

fn paint_text_piece(
    cmds: &mut Vec<DrawCmd>,
    text: &str,
    style: &RunStyle,
    x: f32,
    baseline: f32,
    width: f32,
) {
    if text.is_empty() {
        return;
    }
    let size = style.paint_size();
    let by = baseline + style.baseline_shift();
    if let Some(hl) = style.highlight {
        cmds.push(DrawCmd::FillRect {
            rect: Rect::new(x, by - size, width.max(size * 0.4), size * 1.2),
            color: hl,
        });
    }
    let font = style.font_for(text);
    cmds.push(DrawCmd::Text(PaintRun {
        text: text.to_string(),
        origin: Point { x, y: by },
        font_family: font.family,
        font_size: font.size,
        bold: style.bold,
        italic: style.italic,
        color: style.color,
        underline: style.underline,
        rotation_deg: 0.0,
    }));
    if style.strike {
        cmds.push(DrawCmd::Line {
            from: Point {
                x,
                y: by - size * 0.3,
            },
            to: Point {
                x: x + width,
                y: by - size * 0.3,
            },
            color: style.color,
            width: (size * 0.06).max(0.6),
        });
    }
}

pub(crate) fn paint_anchors(
    anchors: &[AnchorDraw],
    para_top: f32,
    margin_top: f32,
    cmds: &mut Vec<DrawCmd>,
) {
    for a in anchors {
        let y = resolve_anchor_y(a, para_top, margin_top);
        let rect = Rect::new(a.x, y, a.width, a.height);
        if let Some(chart_cmds) = &a.chart_cmds {
            let mut painted = chart_cmds.clone();
            crate::chart::offset_cmds(&mut painted, a.x, y);
            cmds.extend(painted);
        } else if let Some(path) = &a.image {
            cmds.push(DrawCmd::ImagePath {
                rect,
                path: path.clone(),
            });
        } else {
            if let Some(color) = a.fill {
                cmds.push(DrawCmd::FillRect { rect, color });
            }
            if let Some(color) = a.stroke {
                cmds.push(DrawCmd::StrokeRect {
                    rect,
                    color,
                    width: a.stroke_width.max(0.75),
                });
            } else if a.fill.is_none() {
                cmds.push(DrawCmd::StrokeRect {
                    rect,
                    color: Color::rgb(0x66, 0x66, 0x66),
                    width: 0.75,
                });
            }
            if let (false, Some(style)) = (a.text.is_empty(), a.text_style.as_ref()) {
                for (i, line) in a.text.split('\n').enumerate() {
                    paint_text_piece(
                        cmds,
                        line,
                        style,
                        a.x + 4.0,
                        y + style.size + 2.0 + i as f32 * style.size * 1.15,
                        a.width,
                    );
                }
            }
        }
    }
}

fn style_from_text(t: &TextRun) -> RunStyle {
    let mut color = parse_color(t.color.as_deref(), Color::BLACK);
    let underline = t.underline || t.is_link;
    if t.is_link && t.color.is_none() {
        color = LINK_BLUE;
    }
    RunStyle {
        family: t
            .font_family
            .clone()
            .unwrap_or_else(|| DEFAULT_FONT.to_string()),
        east_asia: t.font_family_east_asia.clone(),
        size: if t.font_size > 0.0 {
            t.font_size as f32
        } else {
            DEFAULT_SIZE
        },
        bold: t.bold,
        italic: t.italic,
        underline,
        strike: t.strikethrough || t.double_strikethrough,
        color,
        highlight: t
            .highlight
            .as_deref()
            .and_then(highlight_color)
            .or_else(|| {
                t.background
                    .as_deref()
                    .and_then(crate::color::parse_color_str)
            }),
        vert: match t.vert_align.as_deref() {
            Some("super") => Vert::Super,
            Some("sub") => Vert::Sub,
            _ => Vert::Baseline,
        },
        small_caps: t.small_caps,
        east_asian_vert: t.east_asian_vert == Some(true),
    }
}

fn style_from_field(f: &FieldRun) -> RunStyle {
    let mut color = parse_color(f.color.as_deref(), Color::BLACK);
    let underline = f.underline || f.is_link;
    if f.is_link && f.color.is_none() {
        color = LINK_BLUE;
    }
    RunStyle {
        family: f
            .font_family
            .clone()
            .unwrap_or_else(|| DEFAULT_FONT.to_string()),
        east_asia: f.font_family_east_asia.clone(),
        size: if f.font_size > 0.0 {
            f.font_size as f32
        } else {
            DEFAULT_SIZE
        },
        bold: f.bold,
        italic: f.italic,
        underline,
        strike: f.strikethrough,
        color,
        highlight: f
            .highlight
            .as_deref()
            .and_then(highlight_color)
            .or_else(|| {
                f.background
                    .as_deref()
                    .and_then(crate::color::parse_color_str)
            }),
        vert: match f.vert_align.as_deref() {
            Some("super") => Vert::Super,
            Some("sub") => Vert::Sub,
            _ => Vert::Baseline,
        },
        small_caps: f.small_caps,
        east_asian_vert: false,
    }
}

fn default_style(p: &DocParagraph) -> RunStyle {
    RunStyle {
        family: p
            .default_font_family
            .clone()
            .unwrap_or_else(|| DEFAULT_FONT.to_string()),
        east_asia: p.default_font_family_east_asia.clone(),
        size: p.default_font_size.unwrap_or(DEFAULT_SIZE as f64) as f32,
        bold: false,
        italic: false,
        underline: false,
        strike: false,
        color: Color::BLACK,
        highlight: None,
        vert: Vert::Baseline,
        small_caps: false,
        east_asian_vert: false,
    }
}

fn marker_style(p: &DocParagraph, num: &docx_model::NumberingInfo) -> RunStyle {
    let mut style = default_style(p);
    if let Some(family) = &num.font_family {
        style.family = family.clone();
    }
    if let Some(ea) = &num.font_family_east_asia {
        style.east_asia = Some(ea.clone());
    }
    if let Some(c) = num.color.as_deref().and_then(crate::color::parse_color_str) {
        style.color = c;
    } else if let Some(c) = p
        .paragraph_mark_color
        .as_deref()
        .and_then(crate::color::parse_color_str)
        && !num.color_auto
    {
        style.color = c;
    }
    style
}

fn field_text(f: &FieldRun, page: u32, pages: u32) -> String {
    match f.field_type.as_str() {
        "page" => page.to_string(),
        "numPages" => pages.to_string(),
        _ => {
            if f.fallback_text.is_empty() {
                String::new()
            } else {
                f.fallback_text.clone()
            }
        }
    }
}

fn fallback_marker(format: &str, n: u32) -> String {
    match format {
        "bullet" => "•".into(),
        "lowerLetter" => format!("{}.", alpha(n, false)),
        "upperLetter" => format!("{}.", alpha(n, true)),
        "lowerRoman" => format!("{}.", roman(n, false)),
        "upperRoman" => format!("{}.", roman(n, true)),
        _ => format!("{n}."),
    }
}

fn alpha(mut n: u32, upper: bool) -> String {
    if n == 0 {
        n = 1;
    }
    let mut s = String::new();
    while n > 0 {
        n -= 1;
        let c = (b'a' + (n % 26) as u8) as char;
        s.insert(0, if upper { c.to_ascii_uppercase() } else { c });
        n /= 26;
    }
    s
}

fn roman(mut n: u32, upper: bool) -> String {
    let table = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut s = String::new();
    for (v, g) in table {
        while n >= v {
            s.push_str(g);
            n -= v;
        }
    }
    if upper { s.to_uppercase() } else { s }
}

fn highlight_color(name: &str) -> Option<Color> {
    Some(match name {
        "yellow" => Color::rgb(255, 255, 0),
        "green" => Color::rgb(0, 255, 0),
        "cyan" => Color::rgb(0, 255, 255),
        "magenta" => Color::rgb(255, 0, 255),
        "blue" => Color::rgb(0, 0, 255),
        "red" => Color::rgb(255, 0, 0),
        "darkBlue" => Color::rgb(0, 0, 128),
        "darkCyan" => Color::rgb(0, 128, 128),
        "darkGreen" => Color::rgb(0, 128, 0),
        "darkMagenta" => Color::rgb(128, 0, 128),
        "darkRed" => Color::rgb(128, 0, 0),
        "darkYellow" => Color::rgb(128, 128, 0),
        "darkGray" => Color::rgb(128, 128, 128),
        "lightGray" => Color::rgb(192, 192, 192),
        "black" => Color::rgb(0, 0, 0),
        "white" => Color::rgb(255, 255, 255),
        other => return crate::color::parse_color_str(other),
    })
}

fn shape_fill(fill: Option<&docx_model::ShapeFill>) -> Option<Color> {
    match fill {
        Some(docx_model::ShapeFill::Solid { color }) => crate::color::parse_color_str(color),
        Some(docx_model::ShapeFill::Gradient { stops, .. }) => stops
            .first()
            .and_then(|s| crate::color::parse_color_str(&s.color)),
        Some(docx_model::ShapeFill::Pattern { fg, .. }) => crate::color::parse_color_str(fg),
        _ => None,
    }
}

fn math_plain(nodes: &[MathNode]) -> String {
    let mut s = String::new();
    for node in nodes {
        match node {
            MathNode::Run { text, .. } => s.push_str(text),
            MathNode::Fraction { num, den, .. } => {
                s.push_str(&math_plain(num));
                s.push('/');
                s.push_str(&math_plain(den));
            }
            MathNode::Sup { base, sup } => {
                s.push_str(&math_plain(base));
                s.push('^');
                s.push_str(&math_plain(sup));
            }
            MathNode::Sub { base, sub } => {
                s.push_str(&math_plain(base));
                s.push('_');
                s.push_str(&math_plain(sub));
            }
            MathNode::SubSup { base, sub, sup } => {
                s.push_str(&math_plain(base));
                s.push('_');
                s.push_str(&math_plain(sub));
                s.push('^');
                s.push_str(&math_plain(sup));
            }
            MathNode::Nary { op, body, .. } => {
                s.push_str(op);
                s.push_str(&math_plain(body));
            }
            MathNode::Delimiter {
                beg_char,
                end_char,
                items,
                ..
            } => {
                s.push_str(beg_char);
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        s.push(',');
                    }
                    s.push_str(&math_plain(item));
                }
                s.push_str(end_char);
            }
            MathNode::Radical { radicand, .. } => {
                s.push('√');
                s.push_str(&math_plain(radicand));
            }
            MathNode::Limit { base, .. } => s.push_str(&math_plain(base)),
            MathNode::Array { rows, .. } => {
                for row in rows {
                    for cell in row {
                        s.push_str(&math_plain(cell));
                        s.push(' ');
                    }
                }
            }
            MathNode::GroupChr { base, .. }
            | MathNode::Bar { base, .. }
            | MathNode::Accent { base, .. }
            | MathNode::Phant { base, .. }
            | MathNode::Box { base, .. } => s.push_str(&math_plain(base)),
            MathNode::Func { name, arg } => {
                s.push_str(&math_plain(name));
                s.push_str(&math_plain(arg));
            }
            MathNode::Group { items, .. } => s.push_str(&math_plain(items)),
            MathNode::SPre { sub, sup, base } => {
                s.push_str(&math_plain(sub));
                s.push_str(&math_plain(sup));
                s.push_str(&math_plain(base));
            }
            MathNode::BorderBox { base, .. } => s.push_str(&math_plain(base)),
        }
    }
    s
}

pub(crate) fn is_cjk(ch: char) -> bool {
    matches!(
        ch,
        '\u{1100}'..='\u{11FF}'
            | '\u{2E80}'..='\u{9FFF}'
            | '\u{A960}'..='\u{A97F}'
            | '\u{AC00}'..='\u{D7AF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{FE10}'..='\u{FE1F}'
            | '\u{FF00}'..='\u{FFEF}'
    )
}

pub(crate) fn is_closing_punct(ch: char) -> bool {
    matches!(
        ch,
        '、' | '。'
            | '，'
            | '．'
            | '・'
            | '：'
            | '；'
            | '？'
            | '！'
            | '）'
            | '〕'
            | '］'
            | '｝'
            | '〉'
            | '》'
            | '」'
            | '』'
            | '】'
            | '”'
            | '’'
            | ','
            | '.'
            | '!'
            | '?'
            | ':'
            | ';'
            | ')'
            | ']'
            | '}'
    )
}

pub(crate) fn paragraph_height(para: &LaidParagraph) -> f32 {
    let pad = paragraph_border_pad(para);
    para.space_before
        + pad.0
        + para
            .lines
            .iter()
            .map(|l| l.height + l.gap_before)
            .sum::<f32>()
        + pad.1
        + para.space_after
}

pub(crate) fn paragraph_border_pad(para: &LaidParagraph) -> (f32, f32) {
    let Some(borders) = para.borders.as_ref() else {
        return (0.0, 0.0);
    };
    let top = borders
        .top
        .as_ref()
        .map(|b| compound_band(b) + b.space as f32)
        .unwrap_or(0.0);
    let bottom = borders
        .bottom
        .as_ref()
        .map(|b| compound_band(b) + b.space as f32)
        .unwrap_or(0.0);
    (top, bottom)
}

fn compound_band(edge: &docx_model::ParaBorderEdge) -> f32 {
    compound_band_for(edge)
}

pub(crate) fn compound_band_for(edge: &docx_model::ParaBorderEdge) -> f32 {
    let w = edge.width.max(0.5) as f32;
    match edge.style.as_str() {
        "double" | "doubleWave" => w * 3.0,
        "triple" => w * 5.0,
        _ => w,
    }
}

pub(crate) fn paint_paragraph_borders(
    para: &LaidParagraph,
    text_top: f32,
    cmds: &mut Vec<DrawCmd>,
    paint_top: bool,
    paint_bottom: bool,
    paint_between: bool,
) {
    let Some(borders) = para.borders.as_ref() else {
        return;
    };
    let h: f32 = para.lines.iter().map(|l| l.height).sum();
    let left = para.content_left;
    let right = para.content_left + para.content_width;
    if paint_top && let Some(edge) = borders.top.as_ref() {
        let w = edge.width.max(0.5) as f32;
        let inner = text_top - edge.space as f32 - w * 0.5;
        paint_para_edge(cmds, left, inner, right, inner, edge, true, -1.0);
    }
    if paint_bottom && let Some(edge) = borders.bottom.as_ref() {
        let w = edge.width.max(0.5) as f32;
        let inner = text_top + h + edge.space as f32 + w * 0.5;
        paint_para_edge(cmds, left, inner, right, inner, edge, true, 1.0);
    }
    if paint_between && let Some(edge) = borders.between.as_ref() {
        let w = edge.width.max(0.5) as f32;
        let inner = text_top + h + edge.space as f32 + w * 0.5;
        paint_para_edge(cmds, left, inner, right, inner, edge, true, 1.0);
    }
    if let Some(edge) = borders.left.as_ref() {
        let w = edge.width.max(0.5) as f32;
        let inner = left - edge.space as f32 - w * 0.5;
        paint_para_edge(
            cmds,
            inner,
            text_top,
            inner,
            text_top + h,
            edge,
            false,
            -1.0,
        );
    }
    if let Some(edge) = borders.right.as_ref() {
        let w = edge.width.max(0.5) as f32;
        let inner = right + edge.space as f32 + w * 0.5;
        paint_para_edge(cmds, inner, text_top, inner, text_top + h, edge, false, 1.0);
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_para_edge(
    cmds: &mut Vec<DrawCmd>,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    edge: &docx_model::ParaBorderEdge,
    horizontal: bool,
    outward: f32,
) {
    if edge.style == "nil" || edge.style == "none" {
        return;
    }
    let color = parse_color(edge.color.as_deref(), Color::BLACK);
    let width = (edge.width as f32).max(0.5);
    let offsets: &[f32] = match edge.style.as_str() {
        "double" | "doubleWave" => &[0.0, 2.0],
        "triple" => &[0.0, 2.0, 4.0],
        _ => &[0.0],
    };
    for offset in offsets {
        let delta = *offset * width * outward;
        let (dx, dy) = if horizontal {
            (0.0, delta)
        } else {
            (delta, 0.0)
        };
        cmds.push(DrawCmd::Line {
            from: Point {
                x: x0 + dx,
                y: y0 + dy,
            },
            to: Point {
                x: x1 + dx,
                y: y1 + dy,
            },
            color,
            width,
        });
    }
}
