//! GPUI-free layout of a PPTX [`pptx_model::Presentation`] into a [`DisplayList`].
//!
//! One page per slide. Slide size is EMU converted to points. Master and
//! layout placeholders are painted as far as the parser already resolved them
//! onto [`pptx_model::Slide::elements`]. Group child transforms are applied by
//! the parser (`apply_group_transform_to_element`) before layout sees the
//! flattened element list.
//!
//! Layout choices follow the silurus TypeScript PPTX renderer
//! (`upstream-silurus/packages/pptx/src/renderer.ts`, `render/shape.ts`,
//! `render/text-body.ts`, `render/table.ts`): EMU→point frames, preset
//! geometry, text-body insets / wrap / anchor / autofit, table grids.
//! MIT, already noticed in the MiruOffice design notes.
//!
//! Notes slides (`Slide::notes`) are ignored in v1.

use miruoffice_core::{
    Color, DisplayList, DocumentKind, DrawCmd, FontSpec, Page, PathSeg, Point, Rect, TextRun,
};
use ooxml_common::bullet::Bullet;
use ooxml_common::text::SpaceLine;
use pptx_model::{
    ChartElement, Fill, MediaElement, Paragraph, PathCmd, PictureElement, Presentation,
    ShapeElement, Slide, SlideElement, Stroke, TableElement, TextBody, TextRun as ModelRun,
};

use crate::color::{parse_color, parse_color_str};
use crate::geometry::emu_to_pt;
use crate::measure::TextMeasurer;
use crate::shapes::{is_known_preset, preset_path, transform_path};
use crate::vertical::{cluster_advance, cluster_run, paint_cluster};

const DEFAULT_SLIDE_W: f32 = 960.0;
const DEFAULT_SLIDE_H: f32 = 540.0;
const DEFAULT_FONT: &str = "Calibri";
const DEFAULT_SIZE: f32 = 18.0;
const DEFAULT_LINE: f32 = 1.0;
const GRADIENT_BANDS: usize = 24;
const MAX_GRADIENT_BANDS: usize = 240;

/// Lay out every slide of `p` as one display-list page.
pub fn layout_presentation(p: &Presentation, m: &dyn TextMeasurer) -> DisplayList {
    let width = nonzero_pt(p.slide_width, DEFAULT_SLIDE_W);
    let height = nonzero_pt(p.slide_height, DEFAULT_SLIDE_H);
    let pages = if p.slides.is_empty() {
        vec![blank_page(width, height)]
    } else {
        p.slides
            .iter()
            .map(|slide| layout_slide(p, slide, width, height, m))
            .collect()
    };
    DisplayList {
        kind: DocumentKind::PowerPoint,
        pages,
    }
}

fn blank_page(width: f32, height: f32) -> Page {
    Page {
        width,
        height,
        commands: vec![DrawCmd::FillRect {
            rect: Rect::new(0.0, 0.0, width, height),
            color: Color::WHITE,
        }],
    }
}

fn layout_slide(
    pres: &Presentation,
    slide: &Slide,
    width: f32,
    height: f32,
    measurer: &dyn TextMeasurer,
) -> Page {
    let mut commands = vec![DrawCmd::FillRect {
        rect: Rect::new(0.0, 0.0, width, height),
        color: Color::WHITE,
    }];
    paint_background(
        &mut commands,
        slide.background.as_ref(),
        Rect::new(0.0, 0.0, width, height),
    );

    if let Some(err) = &slide.parse_error {
        paint_error_placeholder(&mut commands, width, height, err, measurer);
        return Page {
            width,
            height,
            commands,
        };
    }

    let ctx = SlideCtx {
        default_color: parse_color(
            slide
                .theme
                .as_ref()
                .and_then(|t| t.default_text_color.as_deref())
                .or(pres.default_text_color.as_deref()),
            Color::BLACK,
        ),
        minor_font: slide
            .theme
            .as_ref()
            .and_then(|t| t.minor_font.clone())
            .or_else(|| pres.minor_font.clone())
            .unwrap_or_else(|| DEFAULT_FONT.to_string()),
        hlink: parse_color(
            slide
                .theme
                .as_ref()
                .and_then(|t| t.hlink_color.as_deref())
                .or(pres.hlink_color.as_deref()),
            Color::rgb(0x05, 0x63, 0xC1),
        ),
        slide_number: slide.slide_number.max(1),
    };

    for element in &slide.elements {
        paint_element(&mut commands, element, &ctx, measurer);
    }

    Page {
        width,
        height,
        commands,
    }
}

struct SlideCtx {
    default_color: Color,
    minor_font: String,
    hlink: Color,
    slide_number: usize,
}

fn paint_error_placeholder(
    cmds: &mut Vec<DrawCmd>,
    width: f32,
    height: f32,
    err: &str,
    measurer: &dyn TextMeasurer,
) {
    let rect = Rect::new(36.0, 36.0, (width - 72.0).max(24.0), 48.0);
    cmds.push(DrawCmd::FillRect {
        rect,
        color: Color::rgb(0xFD, 0xE8, 0xE8),
    });
    cmds.push(DrawCmd::StrokeRect {
        rect,
        color: Color::rgb(0xC0, 0x00, 0x00),
        width: 1.0,
    });
    let font = FontSpec::new(DEFAULT_FONT, 14.0, false, false);
    let _ = measurer.measure(err, &font);
    cmds.push(DrawCmd::Text(TextRun {
        text: err.to_string(),
        origin: Point {
            x: rect.origin.x + 8.0,
            y: rect.origin.y + 28.0,
        },
        font_family: font.family,
        font_size: font.size,
        bold: false,
        italic: false,
        color: Color::rgb(0xC0, 0x00, 0x00),
        underline: false,
        rotation_deg: 0.0,
    }));
    let _ = height;
}

fn paint_background(cmds: &mut Vec<DrawCmd>, fill: Option<&Fill>, rect: Rect) {
    let Some(fill) = fill else {
        return;
    };
    paint_fill(cmds, fill, rect, None);
}

fn paint_element(
    cmds: &mut Vec<DrawCmd>,
    element: &SlideElement,
    ctx: &SlideCtx,
    measurer: &dyn TextMeasurer,
) {
    match element {
        SlideElement::Shape(shape) => paint_shape(cmds, shape, ctx, measurer),
        SlideElement::Picture(pic) => paint_picture(cmds, pic, ctx, measurer),
        SlideElement::Table(table) => paint_table(cmds, table, ctx, measurer),
        SlideElement::Chart(chart) => paint_chart(cmds, chart, measurer),
        SlideElement::Media(media) => paint_media(cmds, media),
    }
}

fn frame_rect(x: i64, y: i64, w: i64, h: i64) -> Rect {
    Rect::new(
        emu_to_pt(x),
        emu_to_pt(y),
        emu_to_pt(w).max(0.0),
        emu_to_pt(h).max(0.0),
    )
}

fn paint_shape(
    cmds: &mut Vec<DrawCmd>,
    shape: &ShapeElement,
    ctx: &SlideCtx,
    measurer: &dyn TextMeasurer,
) {
    let rect = frame_rect(shape.x, shape.y, shape.width, shape.height);
    if rect.width <= 0.0 && rect.height <= 0.0 {
        return;
    }
    let line = is_line_geom(&shape.geometry);
    let adj = [
        shape.adj, shape.adj2, shape.adj3, shape.adj4, shape.adj5, shape.adj6, shape.adj7,
        shape.adj8,
    ];

    if let Some(paths) = &shape.cust_geom {
        for (i, path) in paths.iter().enumerate() {
            let mut segs = custom_path(path, rect);
            transform_path(&mut segs, rect, shape.rotation, shape.flip_h, shape.flip_v);
            let paint = shape.cust_geom_paint.as_ref().and_then(|p| p.get(i));
            let do_fill = paint.and_then(|p| p.fill.as_deref()) != Some("none");
            let do_stroke = paint.map(|p| p.stroke).unwrap_or(true);
            paint_shape_path(
                cmds,
                &segs,
                rect,
                shape.fill.as_ref(),
                shape.stroke.as_ref(),
                !line && do_fill,
                do_stroke || line,
            );
        }
    } else {
        if !is_known_preset(&shape.geometry) && shape.geometry != "custGeom" {
            // Unknown presets fall back to the bounding rect inside preset_path.
        }
        let mut segs = preset_path(&shape.geometry, rect, &adj);
        transform_path(&mut segs, rect, shape.rotation, shape.flip_h, shape.flip_v);
        paint_shape_path(
            cmds,
            &segs,
            rect,
            shape.fill.as_ref(),
            shape.stroke.as_ref(),
            !line,
            true,
        );
        if line {
            paint_arrowheads(cmds, &segs, shape.stroke.as_ref());
        } else if let Some(stroke) = &shape.stroke {
            paint_arrowheads(cmds, &segs, Some(stroke));
        }
    }

    if let Some(body) = &shape.text_body {
        let text_rect = text_frame_rect(shape, rect);
        let default_color = parse_color(shape.default_text_color.as_deref(), ctx.default_color);
        paint_text_body(
            cmds,
            body,
            text_rect,
            default_color,
            ctx,
            measurer,
            shape.rotation as f32,
        );
    }
}

fn text_frame_rect(shape: &ShapeElement, rect: Rect) -> Rect {
    if let Some(tr) = &shape.text_rect {
        return frame_rect(tr.x, tr.y, tr.width, tr.height);
    }
    if let Some([l, t, r, b]) = shape.cust_geom_text_rect {
        return Rect::new(
            rect.origin.x + rect.width * l as f32,
            rect.origin.y + rect.height * t as f32,
            (rect.width * (r - l) as f32).max(0.0),
            (rect.height * (b - t) as f32).max(0.0),
        );
    }
    rect
}

fn paint_shape_path(
    cmds: &mut Vec<DrawCmd>,
    segs: &[PathSeg],
    rect: Rect,
    fill: Option<&Fill>,
    stroke: Option<&Stroke>,
    do_fill: bool,
    do_stroke: bool,
) {
    if do_fill {
        if let Some(fill) = fill {
            match fill {
                Fill::None => {}
                Fill::Solid { color } => {
                    if let Some(c) = parse_color_str(color) {
                        cmds.push(DrawCmd::FillPath {
                            segs: segs.to_vec(),
                            color: c,
                        });
                    }
                }
                Fill::Gradient { .. } | Fill::Pattern { .. } | Fill::Image { .. } => {
                    cmds.push(DrawCmd::PushClip { rect });
                    paint_fill(cmds, fill, rect, Some(segs));
                    cmds.push(DrawCmd::PopClip);
                }
            }
        }
    }
    if do_stroke {
        if let Some(stroke) = stroke {
            let width = stroke_width_pt(stroke);
            if width > 0.0 {
                if let Some(Fill::Gradient { stops, angle, .. }) = stroke.fill.as_ref() {
                    paint_gradient_stroke(cmds, segs, stops, *angle, width);
                } else if let Some(color) = parse_color_str(&stroke.color) {
                    cmds.push(DrawCmd::StrokePath {
                        segs: segs.to_vec(),
                        color,
                        width,
                        dash: dash_pattern(stroke, width),
                    });
                }
            }
        } else if !do_fill {
            cmds.push(DrawCmd::StrokePath {
                segs: segs.to_vec(),
                color: Color::BLACK,
                width: 1.0,
                dash: Vec::new(),
            });
        }
    }
}

fn paint_fill(cmds: &mut Vec<DrawCmd>, fill: &Fill, rect: Rect, clip_path: Option<&[PathSeg]>) {
    match fill {
        Fill::None => {}
        Fill::Solid { color } => {
            if let Some(c) = parse_color_str(color) {
                if let Some(segs) = clip_path {
                    cmds.push(DrawCmd::FillPath {
                        segs: segs.to_vec(),
                        color: c,
                    });
                } else {
                    cmds.push(DrawCmd::FillRect { rect, color: c });
                }
            }
        }
        Fill::Gradient {
            stops,
            angle,
            grad_type,
            path,
            scaled,
            fill_to_rect,
            ..
        } => {
            if grad_type == "radial"
                || path.as_deref() == Some("circle")
                || path.as_deref() == Some("shape")
            {
                paint_radial_approx(
                    cmds,
                    stops,
                    rect,
                    path.as_deref() == Some("circle"),
                    fill_to_rect.as_ref(),
                    clip_path,
                );
            } else {
                paint_gradient_approx(cmds, stops, *angle, rect, scaled.unwrap_or(true), clip_path);
            }
        }
        Fill::Pattern { fg, bg, preset } => {
            paint_pattern_approx(cmds, fg, bg, preset, rect);
        }
        Fill::Image { image_path, .. } => {
            cmds.push(DrawCmd::ImagePath {
                rect,
                path: image_path.clone(),
            });
        }
    }
}

/// Approximate a linear gradient with many thin bands or scanline rows so
/// the ramp looks continuous. Axis-aligned fills use one band per ~0.75 pt;
/// diagonal fills paint scanlines subdivided along x. MIT silurus idea.
fn paint_gradient_approx(
    cmds: &mut Vec<DrawCmd>,
    stops: &[pptx_model::GradStop],
    angle_deg: f64,
    rect: Rect,
    scaled: bool,
    clip_path: Option<&[PathSeg]>,
) {
    if stops.is_empty() || rect.width <= 0.0 || rect.height <= 0.0 {
        return;
    }
    let angle = effective_gradient_angle(angle_deg, rect, scaled);
    let rad = angle.to_radians();
    let dir_x = rad.cos() as f32;
    let dir_y = rad.sin() as f32;
    let corners = [
        (rect.origin.x, rect.origin.y),
        (rect.right(), rect.origin.y),
        (rect.origin.x, rect.bottom()),
        (rect.right(), rect.bottom()),
    ];
    let mut min_p = f32::INFINITY;
    let mut max_p = f32::NEG_INFINITY;
    for (x, y) in corners {
        let p = x * dir_x + y * dir_y;
        min_p = min_p.min(p);
        max_p = max_p.max(p);
    }
    let span = (max_p - min_p).max(1e-3);
    let axis_aligned = dir_x.abs() < 0.02 || dir_y.abs() < 0.02;
    if axis_aligned && dir_y.abs() < 0.02 {
        let bands = gradient_band_count(rect.width);
        for i in 0..bands {
            let x0 = rect.origin.x + rect.width * i as f32 / bands as f32;
            let x1 = rect.origin.x + rect.width * (i + 1) as f32 / bands as f32;
            let sample_x = (x0 + x1) * 0.5;
            let t = ((sample_x * dir_x + rect.origin.y * dir_y) - min_p) / span;
            let color = sample_stops(stops, t);
            cmds.push(DrawCmd::FillRect {
                rect: Rect::new(x0, rect.origin.y, (x1 - x0) + 0.35, rect.height),
                color,
            });
        }
        return;
    }
    let rows = gradient_band_count(rect.height);
    let cols = if axis_aligned {
        1
    } else {
        gradient_band_count(rect.width).min(64)
    };
    let ellipse = clip_path.is_some_and(path_looks_like_ellipse);
    for r in 0..rows {
        let y0 = rect.origin.y + rect.height * r as f32 / rows as f32;
        let y1 = rect.origin.y + rect.height * (r + 1) as f32 / rows as f32;
        let cy = (y0 + y1) * 0.5;
        let (mut x_left, mut x_right) = (rect.origin.x, rect.right());
        if ellipse {
            if let Some((xl, xr)) = ellipse_span(rect, cy) {
                x_left = xl;
                x_right = xr;
            } else {
                continue;
            }
        }
        let row_w = (x_right - x_left).max(0.0);
        if row_w <= 0.0 {
            continue;
        }
        for c in 0..cols {
            let x0 = x_left + row_w * c as f32 / cols as f32;
            let x1 = x_left + row_w * (c + 1) as f32 / cols as f32;
            let cx = (x0 + x1) * 0.5;
            let t = ((cx * dir_x + cy * dir_y) - min_p) / span;
            let color = sample_stops(stops, t);
            cmds.push(DrawCmd::FillRect {
                rect: Rect::new(x0, y0, (x1 - x0) + 0.35, (y1 - y0) + 0.35),
                color,
            });
        }
    }
}

fn gradient_band_count(extent: f32) -> usize {
    ((extent / 0.75).ceil() as usize).clamp(GRADIENT_BANDS, MAX_GRADIENT_BANDS)
}

fn effective_gradient_angle(angle_deg: f64, rect: Rect, scaled: bool) -> f64 {
    let angle = angle_deg.rem_euclid(360.0);
    if !scaled || rect.width <= 0.0 || rect.height <= 0.0 {
        return angle;
    }
    let rad = angle.to_radians();
    let sx = rad.cos() * (rect.height as f64 / rect.width as f64);
    let sy = rad.sin();
    sy.atan2(sx).to_degrees().rem_euclid(360.0)
}

fn path_looks_like_ellipse(segs: &[PathSeg]) -> bool {
    let cubics = segs
        .iter()
        .filter(|s| matches!(s, PathSeg::CubicTo { .. }))
        .count();
    cubics >= 4 && segs.len() <= 8
}

fn ellipse_span(rect: Rect, y: f32) -> Option<(f32, f32)> {
    let cy = rect.origin.y + rect.height * 0.5;
    let ry = (rect.height * 0.5).max(0.1);
    let dy = (y - cy) / ry;
    if dy.abs() > 1.0 {
        return None;
    }
    let dx = (rect.width * 0.5) * (1.0 - dy * dy).max(0.0).sqrt();
    let cx = rect.origin.x + rect.width * 0.5;
    Some((cx - dx, cx + dx))
}

fn sample_stops(stops: &[pptx_model::GradStop], t: f32) -> Color {
    let t = t.clamp(0.0, 1.0) as f64;
    if stops.len() == 1 {
        return parse_color_str(&stops[0].color).unwrap_or(Color::BLACK);
    }
    let mut prev = &stops[0];
    for stop in stops.iter().skip(1) {
        if t <= stop.position || std::ptr::eq(stop, stops.last().unwrap()) {
            let span = (stop.position - prev.position).max(1e-6);
            let local = ((t - prev.position) / span).clamp(0.0, 1.0) as f32;
            let a = parse_color_str(&prev.color).unwrap_or(Color::BLACK);
            let b = parse_color_str(&stop.color).unwrap_or(Color::BLACK);
            return crate::color::lerp_color(a, b, local);
        }
        prev = stop;
    }
    parse_color_str(&stops.last().unwrap().color).unwrap_or(Color::BLACK)
}

/// Radial gradient approximation: concentric ellipses from the outer stop
/// inward. `circle` uses a radius that reaches the farthest corner so the
/// last stop lands on the corners, matching DrawingML `path="circle"`.
fn paint_radial_approx(
    cmds: &mut Vec<DrawCmd>,
    stops: &[pptx_model::GradStop],
    rect: Rect,
    circle: bool,
    fill_to: Option<&ooxml_common::fill::FillRect>,
    clip_path: Option<&[PathSeg]>,
) {
    if stops.is_empty() {
        return;
    }
    cmds.push(DrawCmd::PushClip { rect });
    let outer = sample_stops(stops, 1.0);
    cmds.push(DrawCmd::FillRect { rect, color: outer });
    let (cx, cy) = fill_to_center(rect, fill_to);
    let (rx, ry) = if circle {
        let r = 0.5 * (rect.width * rect.width + rect.height * rect.height).sqrt();
        (r, r)
    } else {
        (rect.width * 0.5, rect.height * 0.5)
    };
    let rings = gradient_band_count(rx.max(ry) * 2.0).max(48);
    let ellipse = clip_path.is_some_and(path_looks_like_ellipse);
    if ellipse {
        // Scanline fill clipped to the ellipse so a path-circle gradient is
        // not painted as a rectangle.
        let rows = gradient_band_count(rect.height);
        for r in 0..rows {
            let y0 = rect.origin.y + rect.height * r as f32 / rows as f32;
            let y1 = rect.origin.y + rect.height * (r + 1) as f32 / rows as f32;
            let y = (y0 + y1) * 0.5;
            let Some((xl, xr)) = ellipse_span(rect, y) else {
                continue;
            };
            let cols = gradient_band_count(xr - xl).min(64);
            let row_w = (xr - xl).max(0.0);
            for c in 0..cols {
                let x0 = xl + row_w * c as f32 / cols as f32;
                let x1 = xl + row_w * (c + 1) as f32 / cols as f32;
                let x = (x0 + x1) * 0.5;
                let nx = (x - cx) / rx.max(0.1);
                let ny = (y - cy) / ry.max(0.1);
                let t = (nx * nx + ny * ny).sqrt().clamp(0.0, 1.0);
                cmds.push(DrawCmd::FillRect {
                    rect: Rect::new(x0, y0, (x1 - x0) + 0.3, (y1 - y0) + 0.3),
                    color: sample_stops(stops, t),
                });
            }
        }
    } else {
        for i in (0..rings).rev() {
            let t = i as f32 / rings as f32;
            let color = sample_stops(stops, t);
            let erx = (rx * t).max(0.4);
            let ery = (ry * t).max(0.4);
            cmds.push(DrawCmd::FillPath {
                segs: ellipse_segs(cx, cy, erx, ery),
                color,
            });
        }
    }
    cmds.push(DrawCmd::PopClip);
}

fn fill_to_center(rect: Rect, fill_to: Option<&ooxml_common::fill::FillRect>) -> (f32, f32) {
    let Some(ft) = fill_to else {
        return (
            rect.origin.x + rect.width * 0.5,
            rect.origin.y + rect.height * 0.5,
        );
    };
    // fillToRect insets are percentages of the shape box (0..100 or 0..1).
    let norm = |v: f64| {
        if v.abs() > 1.5 {
            (v / 100.0) as f32
        } else {
            v as f32
        }
    };
    let left = norm(ft.l);
    let top = norm(ft.t);
    let right = 1.0 - norm(ft.r);
    let bottom = 1.0 - norm(ft.b);
    (
        rect.origin.x + rect.width * (left + right) * 0.5,
        rect.origin.y + rect.height * (top + bottom) * 0.5,
    )
}

fn ellipse_segs(cx: f32, cy: f32, rx: f32, ry: f32) -> Vec<PathSeg> {
    let kx = 0.552_284_8 * rx;
    let ky = 0.552_284_8 * ry;
    vec![
        PathSeg::MoveTo(Point { x: cx + rx, y: cy }),
        PathSeg::CubicTo {
            c1: Point {
                x: cx + rx,
                y: cy + ky,
            },
            c2: Point {
                x: cx + kx,
                y: cy + ry,
            },
            to: Point { x: cx, y: cy + ry },
        },
        PathSeg::CubicTo {
            c1: Point {
                x: cx - kx,
                y: cy + ry,
            },
            c2: Point {
                x: cx - rx,
                y: cy + ky,
            },
            to: Point { x: cx - rx, y: cy },
        },
        PathSeg::CubicTo {
            c1: Point {
                x: cx - rx,
                y: cy - ky,
            },
            c2: Point {
                x: cx - kx,
                y: cy - ry,
            },
            to: Point { x: cx, y: cy - ry },
        },
        PathSeg::CubicTo {
            c1: Point {
                x: cx + kx,
                y: cy - ry,
            },
            c2: Point {
                x: cx + rx,
                y: cy - ky,
            },
            to: Point { x: cx + rx, y: cy },
        },
        PathSeg::Close,
    ]
}

/// Preset pattern approximation. Bitmap rows follow the silurus
/// `pattern-bitmaps.ts` measurements of PowerPoint PDF exports. MIT.
fn paint_pattern_approx(cmds: &mut Vec<DrawCmd>, fg: &str, bg: &str, preset: &str, rect: Rect) {
    if let Some(c) = parse_color_str(bg) {
        cmds.push(DrawCmd::FillRect { rect, color: c });
    }
    let Some(color) = parse_color_str(fg) else {
        return;
    };
    cmds.push(DrawCmd::PushClip { rect });
    let kind = preset;
    let horz = matches!(
        kind,
        "horz"
            | "ltHorz"
            | "dkHorz"
            | "narHorz"
            | "dashHorz"
            | "cross"
            | "lgGrid"
            | "smGrid"
            | "diagCross"
    ) || kind.ends_with("Horz");
    let vert = matches!(
        kind,
        "vert"
            | "ltVert"
            | "dkVert"
            | "narVert"
            | "dashVert"
            | "cross"
            | "lgGrid"
            | "smGrid"
            | "diagCross"
    ) || kind.ends_with("Vert");
    let (step, width) = match kind {
        "dkHorz" | "dkVert" => (4.0, 2.0),
        "narHorz" | "narVert" => (2.0, 0.7),
        "ltHorz" | "ltVert" => (8.0, 1.0),
        _ => (6.0, 0.8),
    };
    if horz || (!horz && !vert) {
        let mut y = rect.origin.y;
        while y < rect.bottom() {
            cmds.push(DrawCmd::Line {
                from: Point {
                    x: rect.origin.x,
                    y,
                },
                to: Point { x: rect.right(), y },
                color,
                width,
            });
            y += step;
        }
    }
    if vert {
        let mut x = rect.origin.x;
        while x < rect.right() {
            cmds.push(DrawCmd::Line {
                from: Point {
                    x,
                    y: rect.origin.y,
                },
                to: Point {
                    x,
                    y: rect.bottom(),
                },
                color,
                width,
            });
            x += step;
        }
    }
    cmds.push(DrawCmd::PopClip);
}

fn paint_picture(
    cmds: &mut Vec<DrawCmd>,
    pic: &PictureElement,
    ctx: &SlideCtx,
    measurer: &dyn TextMeasurer,
) {
    let rect = frame_rect(pic.x, pic.y, pic.width, pic.height);
    if rect.width <= 0.0 || rect.height <= 0.0 {
        return;
    }
    if let Some(fill) = &pic.fill {
        paint_fill(cmds, fill, rect, None);
    }
    paint_cropped_image(cmds, rect, &pic.image_path, pic.src_rect);
    if let Some(stroke) = &pic.stroke {
        let width = stroke_width_pt(stroke);
        if width > 0.0
            && let Some(color) = parse_color_str(&stroke.color)
        {
            cmds.push(DrawCmd::StrokeRect { rect, color, width });
        }
    }
    if let Some(text) = &pic.text_shape {
        paint_shape(cmds, text, ctx, measurer);
    }
}

/// Crop approximation: clip to the destination frame and scale the image so
/// the uncropped source maps the `srcRect` window onto that frame.
/// Matches silurus `drawImageCropped` destination mapping. MIT.
fn paint_cropped_image(
    cmds: &mut Vec<DrawCmd>,
    dest: Rect,
    path: &str,
    src: Option<ooxml_common::blip::SrcRect>,
) {
    if path.is_empty() {
        cmds.push(DrawCmd::FillRect {
            rect: dest,
            color: Color::rgb(0xEE, 0xEE, 0xEE),
        });
        return;
    }
    let (l, t, r, b) = src
        .map(|s| (s.l as f32, s.t as f32, s.r as f32, s.b as f32))
        .unwrap_or((0.0, 0.0, 0.0, 0.0));
    let vis_w = (1.0 - l - r).max(0.01);
    let vis_h = (1.0 - t - b).max(0.01);
    if (l.abs() + t.abs() + r.abs() + b.abs()) < 1e-4 {
        cmds.push(DrawCmd::ImagePath {
            rect: dest,
            path: path.to_string(),
        });
        return;
    }
    let full_w = dest.width / vis_w;
    let full_h = dest.height / vis_h;
    let image_rect = Rect::new(
        dest.origin.x - l * full_w,
        dest.origin.y - t * full_h,
        full_w,
        full_h,
    );
    cmds.push(DrawCmd::PushClip { rect: dest });
    cmds.push(DrawCmd::ImagePath {
        rect: image_rect,
        path: path.to_string(),
    });
    cmds.push(DrawCmd::PopClip);
}

fn paint_media(cmds: &mut Vec<DrawCmd>, media: &MediaElement) {
    let rect = frame_rect(media.x, media.y, media.width, media.height);
    if !media.poster_path.is_empty() {
        cmds.push(DrawCmd::ImagePath {
            rect,
            path: media.poster_path.clone(),
        });
    } else {
        cmds.push(DrawCmd::FillRect {
            rect,
            color: Color::rgb(0x22, 0x22, 0x22),
        });
        cmds.push(DrawCmd::StrokeRect {
            rect,
            color: Color::rgb(0x88, 0x88, 0x88),
            width: 1.0,
        });
    }
}

fn paint_chart(cmds: &mut Vec<DrawCmd>, chart: &ChartElement, measurer: &dyn TextMeasurer) {
    let rect = frame_rect(chart.x, chart.y, chart.width, chart.height);
    crate::chart::paint_chart(cmds, &chart.chart, rect, measurer);
}

fn paint_table(
    cmds: &mut Vec<DrawCmd>,
    table: &TableElement,
    ctx: &SlideCtx,
    measurer: &dyn TextMeasurer,
) {
    let origin = frame_rect(table.x, table.y, table.width, table.height);
    if table.rows.is_empty() {
        return;
    }
    if let Some(fill) = &table.background {
        paint_fill(cmds, fill, origin, None);
    }
    let cols: Vec<f32> = if table.cols.is_empty() {
        let n = table
            .rows
            .iter()
            .map(|r| r.cells.len())
            .max()
            .unwrap_or(1)
            .max(1);
        vec![origin.width / n as f32; n]
    } else {
        table.cols.iter().map(|c| emu_to_pt(*c)).collect()
    };
    let mut row_heights: Vec<f32> = table.rows.iter().map(|r| emu_to_pt(r.height)).collect();
    grow_table_rows(table, &cols, &mut row_heights, ctx, measurer);

    let mut col_left = Vec::with_capacity(cols.len() + 1);
    let mut x = origin.origin.x;
    col_left.push(x);
    for w in &cols {
        x += *w;
        col_left.push(x);
    }
    if table.rtl {
        let right = origin.origin.x + cols.iter().sum::<f32>();
        col_left = col_left
            .iter()
            .map(|lx| right - (*lx - origin.origin.x))
            .collect();
    }

    let mut row_top = Vec::with_capacity(row_heights.len() + 1);
    let mut y = origin.origin.y;
    row_top.push(y);
    for h in &row_heights {
        y += *h;
        row_top.push(y);
    }

    for (ri, row) in table.rows.iter().enumerate() {
        let mut ci = 0usize;
        for cell in &row.cells {
            if cell.h_merge || cell.v_merge {
                ci += 1;
                continue;
            }
            let span_c = cell.grid_span.max(1) as usize;
            let span_r = cell.row_span.max(1) as usize;
            let x0 = *col_left.get(ci).unwrap_or(&origin.origin.x);
            let x1 = *col_left
                .get((ci + span_c).min(col_left.len() - 1))
                .unwrap_or(&origin.right());
            let y0 = *row_top.get(ri).unwrap_or(&origin.origin.y);
            let y1 = *row_top
                .get((ri + span_r).min(row_top.len() - 1))
                .unwrap_or(&origin.bottom());
            let cell_rect = Rect::new(x0.min(x1), y0, (x1 - x0).abs(), (y1 - y0).max(0.0));
            if let Some(fill) = &cell.fill {
                paint_fill(cmds, fill, cell_rect, None);
            }
            paint_cell_border(cmds, cell_rect, cell.border_l.as_ref(), Edge::Left);
            paint_cell_border(cmds, cell_rect, cell.border_r.as_ref(), Edge::Right);
            paint_cell_border(cmds, cell_rect, cell.border_t.as_ref(), Edge::Top);
            paint_cell_border(cmds, cell_rect, cell.border_b.as_ref(), Edge::Bottom);
            if let Some(body) = &cell.text_body {
                let default_color = parse_color(cell.text_color.as_deref(), ctx.default_color);
                paint_text_body(
                    cmds,
                    body,
                    cell_rect,
                    default_color,
                    ctx,
                    measurer,
                    table.rotation as f32,
                );
            }
            ci += span_c;
        }
    }
}

enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

fn paint_cell_border(cmds: &mut Vec<DrawCmd>, rect: Rect, stroke: Option<&Stroke>, edge: Edge) {
    let Some(stroke) = stroke else {
        return;
    };
    let width = stroke_width_pt(stroke).max(0.5);
    let Some(color) = parse_color_str(&stroke.color) else {
        return;
    };
    let (from, to) = match edge {
        Edge::Left => (
            Point {
                x: rect.origin.x,
                y: rect.origin.y,
            },
            Point {
                x: rect.origin.x,
                y: rect.bottom(),
            },
        ),
        Edge::Right => (
            Point {
                x: rect.right(),
                y: rect.origin.y,
            },
            Point {
                x: rect.right(),
                y: rect.bottom(),
            },
        ),
        Edge::Top => (
            Point {
                x: rect.origin.x,
                y: rect.origin.y,
            },
            Point {
                x: rect.right(),
                y: rect.origin.y,
            },
        ),
        Edge::Bottom => (
            Point {
                x: rect.origin.x,
                y: rect.bottom(),
            },
            Point {
                x: rect.right(),
                y: rect.bottom(),
            },
        ),
    };
    cmds.push(DrawCmd::Line {
        from,
        to,
        color,
        width,
    });
}

fn grow_table_rows(
    table: &TableElement,
    cols: &[f32],
    row_heights: &mut [f32],
    ctx: &SlideCtx,
    measurer: &dyn TextMeasurer,
) {
    for (ri, row) in table.rows.iter().enumerate() {
        let mut ci = 0usize;
        let mut need: f32 = row_heights.get(ri).copied().unwrap_or(0.0);
        for cell in &row.cells {
            if cell.h_merge || cell.v_merge {
                ci += 1;
                continue;
            }
            let span = cell.grid_span.max(1) as usize;
            let width: f32 = cols.iter().skip(ci).take(span).sum();
            if let Some(body) = &cell.text_body {
                let inner = Rect::new(0.0, 0.0, width.max(4.0), 10_000.0);
                let laid = layout_text_body(
                    body,
                    inner,
                    parse_color(cell.text_color.as_deref(), ctx.default_color),
                    ctx,
                    measurer,
                    1.0,
                );
                need =
                    need.max(laid.content_height + emu_to_pt(body.t_ins) + emu_to_pt(body.b_ins));
            }
            ci += span;
        }
        if let Some(h) = row_heights.get_mut(ri) {
            *h = (*h).max(need).max(8.0);
        }
    }
}

struct LaidBody {
    lines: Vec<LaidLine>,
    content_height: f32,
    #[cfg_attr(not(test), allow(dead_code))]
    scale: f32,
}

#[derive(Clone)]
struct LaidLine {
    runs: Vec<LaidRun>,
    width: f32,
    height: f32,
    align: String,
    bullet: Option<LaidRun>,
    bullet_x: f32,
    text_x: f32,
    space_before: f32,
}

#[derive(Clone)]
struct LaidRun {
    text: String,
    font: FontSpec,
    color: Color,
    underline: bool,
}

fn paint_text_body(
    cmds: &mut Vec<DrawCmd>,
    body: &TextBody,
    frame: Rect,
    default_color: Color,
    ctx: &SlideCtx,
    measurer: &dyn TextMeasurer,
    rotation_deg: f32,
) {
    if frame.width <= 0.0 || frame.height <= 0.0 {
        return;
    }
    if is_stacked_vert(&body.vert) {
        paint_stacked_vertical(cmds, body, frame, default_color, ctx, measurer);
        return;
    }
    let laid = layout_text_body(body, frame, default_color, ctx, measurer, 1.0);
    let inner = inset_body(frame, body);
    cmds.push(DrawCmd::PushClip { rect: frame });
    let cx = frame.origin.x + frame.width * 0.5;
    let cy = frame.origin.y + frame.height * 0.5;
    let cols = body.num_col.max(1) as usize;
    if cols > 1 {
        paint_column_lines(
            cmds,
            &laid.lines,
            inner,
            body,
            measurer,
            TextXform {
                rotation_deg,
                cx,
                cy,
            },
        );
    } else {
        let mut y = match body.vertical_anchor.as_str() {
            "ctr" => inner.origin.y + ((inner.height - laid.content_height) * 0.5).max(0.0),
            "b" => inner.origin.y + (inner.height - laid.content_height).max(0.0),
            _ => inner.origin.y,
        };
        paint_stacked_lines(
            cmds,
            &laid.lines,
            inner.origin.x,
            inner.width,
            &mut y,
            measurer,
            TextXform {
                rotation_deg,
                cx,
                cy,
            },
        );
    }
    cmds.push(DrawCmd::PopClip);
}

#[derive(Clone, Copy)]
struct TextXform {
    rotation_deg: f32,
    cx: f32,
    cy: f32,
}

fn paint_column_lines(
    cmds: &mut Vec<DrawCmd>,
    lines: &[LaidLine],
    inner: Rect,
    body: &TextBody,
    measurer: &dyn TextMeasurer,
    xform: TextXform,
) {
    let cols = body.num_col.max(1) as usize;
    let gap = emu_to_pt(body.spc_col);
    let col_w = ((inner.width - gap * (cols as f32 - 1.0)) / cols as f32).max(4.0);
    let mut col = 0usize;
    let mut y = inner.origin.y;
    for line in lines {
        let need = line.space_before + line.height;
        if y + need > inner.bottom() && col + 1 < cols && y > inner.origin.y {
            col += 1;
            y = inner.origin.y;
        }
        let col_index = if body.rtl_col { cols - 1 - col } else { col };
        let x0 = inner.origin.x + col_index as f32 * (col_w + gap);
        let mut line_y = y;
        paint_stacked_lines(
            cmds,
            std::slice::from_ref(line),
            x0,
            col_w,
            &mut line_y,
            measurer,
            xform,
        );
        y = line_y;
    }
}

fn paint_stacked_lines(
    cmds: &mut Vec<DrawCmd>,
    lines: &[LaidLine],
    origin_x: f32,
    width: f32,
    y: &mut f32,
    measurer: &dyn TextMeasurer,
    xform: TextXform,
) {
    for line in lines {
        *y += line.space_before;
        let baseline = *y + line.height * 0.8;
        if let Some(bullet) = &line.bullet {
            let mut origin = Point {
                x: origin_x + line.bullet_x,
                y: baseline,
            };
            if xform.rotation_deg.abs() > 0.01 {
                origin = rotate_point(origin, xform.cx, xform.cy, xform.rotation_deg);
            }
            cmds.push(DrawCmd::Text(TextRun {
                text: bullet.text.clone(),
                origin,
                font_family: bullet.font.family.clone(),
                font_size: bullet.font.size,
                bold: bullet.font.bold,
                italic: bullet.font.italic,
                color: bullet.color,
                underline: false,
                rotation_deg: xform.rotation_deg,
            }));
        }
        let mut x = origin_x + line.text_x;
        let free = (width - line.text_x - line.width).max(0.0);
        match line.align.as_str() {
            "ctr" => x += free * 0.5,
            "r" => x += free,
            _ => {}
        }
        for run in &line.runs {
            let mut origin = Point { x, y: baseline };
            if xform.rotation_deg.abs() > 0.01 {
                origin = rotate_point(origin, xform.cx, xform.cy, xform.rotation_deg);
            }
            cmds.push(DrawCmd::Text(TextRun {
                text: run.text.clone(),
                origin,
                font_family: run.font.family.clone(),
                font_size: run.font.size,
                bold: run.font.bold,
                italic: run.font.italic,
                color: run.color,
                underline: run.underline,
                rotation_deg: xform.rotation_deg,
            }));
            x += measurer.measure(&run.text, &run.font);
        }
        *y += line.height;
    }
}

fn layout_text_body(
    body: &TextBody,
    frame: Rect,
    default_color: Color,
    ctx: &SlideCtx,
    measurer: &dyn TextMeasurer,
    initial_scale: f32,
) -> LaidBody {
    let mut scale = body
        .font_scale
        .map(|s| s as f32)
        .unwrap_or(initial_scale)
        .clamp(0.1, 1.0);
    if (body.auto_fit == "norm" && body.font_scale.is_none()) || body.shrink_on_overflow {
        scale = fit_font_scale(body, frame, default_color, ctx, measurer);
    }
    layout_text_body_scaled(body, frame, default_color, ctx, measurer, scale)
}

fn fit_font_scale(
    body: &TextBody,
    frame: Rect,
    default_color: Color,
    ctx: &SlideCtx,
    measurer: &dyn TextMeasurer,
) -> f32 {
    let inner = inset_body(frame, body);
    let mut lo = 0.25_f32;
    let mut hi = 1.0_f32;
    let full = layout_text_body_scaled(body, frame, default_color, ctx, measurer, 1.0);
    if full.content_height <= inner.height + 0.5 {
        return 1.0;
    }
    for _ in 0..8 {
        let mid = (lo + hi) * 0.5;
        let laid = layout_text_body_scaled(body, frame, default_color, ctx, measurer, mid);
        if laid.content_height <= inner.height + 0.5 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

fn layout_text_body_scaled(
    body: &TextBody,
    frame: Rect,
    default_color: Color,
    ctx: &SlideCtx,
    measurer: &dyn TextMeasurer,
    scale: f32,
) -> LaidBody {
    let inner = inset_body(frame, body);
    let wrap = body.wrap != "none";
    let cols = body.num_col.max(1) as usize;
    let gap = emu_to_pt(body.spc_col);
    let col_w = if cols > 1 {
        ((inner.width - gap * (cols as f32 - 1.0)) / cols as f32).max(4.0)
    } else {
        inner.width
    };
    let ln_reduce = body.ln_spc_reduction.unwrap_or(0.0) as f32;

    let mut lines = Vec::new();
    let mut counters = [0u32; 9];
    let para_count = body.paragraphs.len();
    for (pi, para) in body.paragraphs.iter().enumerate() {
        let laid_para = layout_paragraph(
            para,
            body,
            ParagraphLayout {
                max_width: col_w,
                wrap,
                default_color,
                ctx,
                measurer,
                scale,
                ln_reduce,
                first: pi == 0,
                last: pi + 1 == para_count,
            },
            &mut counters,
        );
        lines.extend(laid_para);
    }

    let _ = (cols, gap, col_w);

    let content_height = if body.num_col > 1 {
        inner.height
    } else {
        lines.iter().map(|l| l.space_before + l.height).sum::<f32>()
    };
    LaidBody {
        lines,
        content_height,
        scale,
    }
}

struct ParagraphLayout<'a> {
    max_width: f32,
    wrap: bool,
    default_color: Color,
    ctx: &'a SlideCtx,
    measurer: &'a dyn TextMeasurer,
    scale: f32,
    ln_reduce: f32,
    first: bool,
    last: bool,
}

fn layout_paragraph(
    para: &Paragraph,
    body: &TextBody,
    layout: ParagraphLayout<'_>,
    counters: &mut [u32; 9],
) -> Vec<LaidLine> {
    let ParagraphLayout {
        max_width,
        wrap,
        default_color,
        ctx,
        measurer,
        scale,
        ln_reduce,
        first,
        last,
    } = layout;
    let mar_l = emu_to_pt(para.mar_l);
    let indent = emu_to_pt(para.indent);
    let mar_r = emu_to_pt(para.mar_r);
    let text_x = mar_l.max(0.0);
    let bullet_x = (mar_l + indent).max(0.0);
    let avail = (max_width - text_x - mar_r).max(4.0);

    let mut runs = Vec::new();
    for run in &para.runs {
        match run {
            ModelRun::Text(data) => {
                let mut text = data.text.clone();
                if data.field_type.as_deref() == Some("slidenum") {
                    text = ctx.slide_number.to_string();
                }
                if let Some(caps) = data.caps.as_deref() {
                    if caps == "all" {
                        text = text.to_uppercase();
                    }
                }
                let size = data
                    .font_size
                    .or(para.def_font_size)
                    .or(body.default_font_size)
                    .unwrap_or(DEFAULT_SIZE as f64) as f32
                    * scale;
                let family = data
                    .font_family
                    .clone()
                    .or_else(|| para.def_font_family.clone())
                    .unwrap_or_else(|| ctx.minor_font.clone());
                let bold = data
                    .bold
                    .or(para.def_bold)
                    .or(body.default_bold)
                    .unwrap_or(false);
                let italic = data
                    .italic
                    .or(para.def_italic)
                    .or(body.default_italic)
                    .unwrap_or(false);
                let mut color = parse_color(
                    data.color.as_deref().or(para.def_color.as_deref()),
                    default_color,
                );
                let mut underline = data.underline;
                if data.hyperlink.is_some() && !data.hyperlink_uses_text_fill {
                    color = ctx.hlink;
                    underline = true;
                }
                if data.no_fill {
                    color.a = 0;
                }
                runs.push(LaidRun {
                    text,
                    font: FontSpec::new(family, size.max(1.0), bold, italic),
                    color,
                    underline,
                });
            }
            ModelRun::Break { font_size, .. } => {
                runs.push(LaidRun {
                    text: "\n".into(),
                    font: FontSpec::new(
                        ctx.minor_font.clone(),
                        font_size.unwrap_or(DEFAULT_SIZE as f64) as f32 * scale,
                        false,
                        false,
                    ),
                    color: default_color,
                    underline: false,
                });
            }
            ModelRun::Math { fallback_text, .. } => {
                if let Some(text) = fallback_text {
                    runs.push(LaidRun {
                        text: text.clone(),
                        font: FontSpec::new(ctx.minor_font.clone(), 12.0 * scale, false, true),
                        color: default_color,
                        underline: false,
                    });
                }
            }
        }
    }

    let bullet = bullet_marker(para, &runs, counters, scale, default_color);
    let wrapped = wrap_laid_runs(&runs, avail, wrap, measurer);
    let mut out = Vec::new();
    let space_before = para_space(para, true, first, body, scale);
    let space_after = para_space(para, false, last, body, scale);
    for (i, mut line) in wrapped.into_iter().enumerate() {
        line.align = para.alignment.clone();
        line.text_x = text_x;
        line.bullet_x = bullet_x;
        if i == 0 {
            line.bullet = bullet.clone();
            line.space_before = space_before;
        }
        apply_line_spacing(&mut line, para, ln_reduce);
        out.push(line);
    }
    if out.is_empty() {
        let size = para
            .def_font_size
            .or(body.default_font_size)
            .unwrap_or(DEFAULT_SIZE as f64) as f32
            * scale;
        out.push(LaidLine {
            runs: Vec::new(),
            width: 0.0,
            height: size * DEFAULT_LINE,
            align: para.alignment.clone(),
            bullet: bullet.clone(),
            bullet_x,
            text_x,
            space_before,
        });
    }
    if let Some(last_line) = out.last_mut() {
        last_line.height += space_after;
    }
    out
}

fn para_space(para: &Paragraph, before: bool, edge: bool, body: &TextBody, scale: f32) -> f32 {
    if edge && !body.spc_first_last_para {
        return 0.0;
    }
    if before {
        if let Some(pts) = para.space_before {
            return pts as f32 / 100.0 * scale;
        }
        if let Some(pct) = para.space_before_pct {
            let size = para.def_font_size.unwrap_or(DEFAULT_SIZE as f64) as f32 * scale;
            return size * (pct as f32 / 100_000.0);
        }
    } else {
        if let Some(pts) = para.space_after {
            return pts as f32 / 100.0 * scale;
        }
        if let Some(pct) = para.space_after_pct {
            let size = para.def_font_size.unwrap_or(DEFAULT_SIZE as f64) as f32 * scale;
            return size * (pct as f32 / 100_000.0);
        }
    }
    0.0
}

fn apply_line_spacing(line: &mut LaidLine, para: &Paragraph, ln_reduce: f32) {
    let natural = line
        .runs
        .iter()
        .map(|r| r.font.size)
        .fold(DEFAULT_SIZE * 0.6, f32::max)
        * DEFAULT_LINE;
    line.height = match &para.space_line {
        Some(SpaceLine::Pct { val }) => natural * (*val as f32 / 100_000.0),
        Some(SpaceLine::Pts { val }) => *val as f32,
        None => natural.max(line.height),
    };
    if ln_reduce > 0.0 {
        line.height *= (1.0 - ln_reduce).max(0.2);
    }
    line.height = line.height.max(1.0);
}

fn bullet_marker(
    para: &Paragraph,
    runs: &[LaidRun],
    counters: &mut [u32; 9],
    scale: f32,
    default_color: Color,
) -> Option<LaidRun> {
    let lvl = (para.lvl as usize).min(8);
    let first = runs.first();
    let size = first.map(|r| r.font.size).unwrap_or(DEFAULT_SIZE * scale);
    match &para.bullet {
        Bullet::None | Bullet::Inherit => {
            counters[lvl] = 0;
            None
        }
        Bullet::Char {
            ch,
            color,
            size_pct,
            size_pts,
            font_family,
        } => {
            counters[lvl] = 0;
            let marker_size = size_pts
                .map(|p| p as f32)
                .unwrap_or(size * (size_pct.unwrap_or(100.0) as f32 / 100.0));
            Some(LaidRun {
                text: ch.clone(),
                font: FontSpec::new(
                    font_family
                        .clone()
                        .or_else(|| first.map(|r| r.font.family.clone()))
                        .unwrap_or_else(|| DEFAULT_FONT.to_string()),
                    marker_size.max(1.0),
                    false,
                    false,
                ),
                color: parse_color(
                    color.as_deref(),
                    first.map(|r| r.color).unwrap_or(default_color),
                ),
                underline: false,
            })
        }
        Bullet::AutoNum {
            num_type,
            start_at,
            color,
            size_pct,
            size_pts,
            font_family,
        } => {
            if counters[lvl] == 0 {
                counters[lvl] = start_at.unwrap_or(1);
            } else {
                counters[lvl] += 1;
            }
            for slot in counters.iter_mut().skip(lvl + 1) {
                *slot = 0;
            }
            let n = counters[lvl];
            let marker_size = size_pts
                .map(|p| p as f32)
                .unwrap_or(size * (size_pct.unwrap_or(100.0) as f32 / 100.0));
            Some(LaidRun {
                text: format_autonum(num_type, n),
                font: FontSpec::new(
                    font_family
                        .clone()
                        .or_else(|| first.map(|r| r.font.family.clone()))
                        .unwrap_or_else(|| DEFAULT_FONT.to_string()),
                    marker_size.max(1.0),
                    false,
                    false,
                ),
                color: parse_color(
                    color.as_deref(),
                    first.map(|r| r.color).unwrap_or(default_color),
                ),
                underline: false,
            })
        }
        Bullet::Blip {
            size_pts, size_pct, ..
        } => {
            let marker_size = size_pts
                .map(|p| p as f32)
                .unwrap_or(size * (size_pct.unwrap_or(100.0) as f32 / 100.0));
            Some(LaidRun {
                text: "•".into(),
                font: FontSpec::new(DEFAULT_FONT, marker_size.max(1.0), false, false),
                color: default_color,
                underline: false,
            })
        }
    }
}

fn format_autonum(num_type: &str, n: u32) -> String {
    match num_type {
        "arabicPeriod" => format!("{n}."),
        "arabicParenR" => format!("{n})"),
        "arabicParenBoth" => format!("({n})"),
        "arabicPlain" => format!("{n}"),
        "alphaLcPeriod" => format!("{}.", alpha(n, false)),
        "alphaUcPeriod" => format!("{}.", alpha(n, true)),
        "alphaLcParenR" => format!("{})", alpha(n, false)),
        "alphaUcParenR" => format!("{})", alpha(n, true)),
        "romanLcPeriod" => format!("{}.", roman(n, false)),
        "romanUcPeriod" => format!("{}.", roman(n, true)),
        _ => format!("{n}."),
    }
}

fn alpha(n: u32, upper: bool) -> String {
    let mut n = n.max(1);
    let mut s = String::new();
    while n > 0 {
        n -= 1;
        let c = (b'a' + (n % 26) as u8) as char;
        s.insert(0, if upper { c.to_ascii_uppercase() } else { c });
        n /= 26;
    }
    s
}

fn roman(n: u32, upper: bool) -> String {
    let mut n = n.max(1);
    let vals = [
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
    for (v, sym) in vals {
        while n >= v {
            s.push_str(sym);
            n -= v;
        }
    }
    if upper { s.to_uppercase() } else { s }
}

fn wrap_laid_runs(
    runs: &[LaidRun],
    max_width: f32,
    wrap: bool,
    measurer: &dyn TextMeasurer,
) -> Vec<LaidLine> {
    let mut lines = Vec::new();
    let mut current = empty_laid_line();
    for run in runs {
        let parts: Vec<&str> = run.text.split('\n').collect();
        for (pi, part) in parts.iter().enumerate() {
            if pi > 0 {
                finish_laid_line(&mut lines, &mut current, measurer);
            }
            if !wrap {
                if !part.is_empty() {
                    current.runs.push(LaidRun {
                        text: (*part).to_string(),
                        font: run.font.clone(),
                        color: run.color,
                        underline: run.underline,
                    });
                }
                continue;
            }
            wrap_part(part, run, max_width, measurer, &mut lines, &mut current);
        }
    }
    if !current.runs.is_empty() || lines.is_empty() {
        finish_laid_line(&mut lines, &mut current, measurer);
    }
    lines
}

fn wrap_part(
    part: &str,
    run: &LaidRun,
    max_width: f32,
    measurer: &dyn TextMeasurer,
    lines: &mut Vec<LaidLine>,
    current: &mut LaidLine,
) {
    let mut token = String::new();
    for ch in part.chars() {
        if ch == ' ' {
            flush_token(&mut token, run, max_width, measurer, lines, current);
            push_text(" ", run, max_width, measurer, lines, current);
        } else if is_cjk(ch) {
            flush_token(&mut token, run, max_width, measurer, lines, current);
            let s = ch.to_string();
            if is_close_punct(ch) && current.runs.is_empty() && !lines.is_empty() {
                if let Some(prev) = lines.last_mut() {
                    prev.runs.push(LaidRun {
                        text: s,
                        font: run.font.clone(),
                        color: run.color,
                        underline: run.underline,
                    });
                    prev.width = laid_width(&prev.runs, measurer);
                    continue;
                }
            }
            push_text(&s, run, max_width, measurer, lines, current);
        } else {
            token.push(ch);
        }
    }
    flush_token(&mut token, run, max_width, measurer, lines, current);
}

fn flush_token(
    token: &mut String,
    run: &LaidRun,
    max_width: f32,
    measurer: &dyn TextMeasurer,
    lines: &mut Vec<LaidLine>,
    current: &mut LaidLine,
) {
    if token.is_empty() {
        return;
    }
    push_text(token, run, max_width, measurer, lines, current);
    token.clear();
}

fn push_text(
    text: &str,
    run: &LaidRun,
    max_width: f32,
    measurer: &dyn TextMeasurer,
    lines: &mut Vec<LaidLine>,
    current: &mut LaidLine,
) {
    let w = measurer.measure(text, &run.font);
    let cur_w = laid_width(&current.runs, measurer);
    if cur_w + w > max_width && !current.runs.is_empty() {
        finish_laid_line(lines, current, measurer);
    }
    current.runs.push(LaidRun {
        text: text.to_string(),
        font: run.font.clone(),
        color: run.color,
        underline: run.underline,
    });
}

fn empty_laid_line() -> LaidLine {
    LaidLine {
        runs: Vec::new(),
        width: 0.0,
        height: 0.0,
        align: "l".into(),
        bullet: None,
        bullet_x: 0.0,
        text_x: 0.0,
        space_before: 0.0,
    }
}

fn finish_laid_line(
    lines: &mut Vec<LaidLine>,
    current: &mut LaidLine,
    measurer: &dyn TextMeasurer,
) {
    current.width = laid_width(&current.runs, measurer);
    current.height = current
        .runs
        .iter()
        .map(|r| r.font.size * DEFAULT_LINE)
        .fold(DEFAULT_SIZE * 0.6, f32::max);
    lines.push(current.clone());
    *current = empty_laid_line();
}

fn laid_width(runs: &[LaidRun], measurer: &dyn TextMeasurer) -> f32 {
    runs.iter()
        .map(|r| measurer.measure(&r.text, &r.font))
        .sum()
}

fn is_stacked_vert(vert: &str) -> bool {
    matches!(
        vert,
        "eaVert" | "wordArtVert" | "wordArtVertRtl" | "mongolianVert"
    )
}

fn stacked_rtl(vert: &str) -> bool {
    matches!(vert, "eaVert" | "wordArtVertRtl" | "mongolianVert")
}

/// Stacked East-Asian vertical text: glyphs run top-to-bottom, columns
/// right-to-left for `eaVert`. Punctuation uses vertical forms; Latin and
/// digits rotate as a run along the column.
fn paint_stacked_vertical(
    cmds: &mut Vec<DrawCmd>,
    body: &TextBody,
    frame: Rect,
    default_color: Color,
    ctx: &SlideCtx,
    measurer: &dyn TextMeasurer,
) {
    let inner = inset_body(frame, body);
    if inner.width <= 0.0 || inner.height <= 0.0 {
        return;
    }
    let paragraphs = collect_stacked_paragraphs(body, default_color, ctx);
    if paragraphs.iter().all(|p| p.is_empty()) {
        return;
    }
    cmds.push(DrawCmd::PushClip { rect: frame });
    let rtl = stacked_rtl(&body.vert);
    let mut col = 0usize;
    let mut col_w = paragraphs
        .iter()
        .flatten()
        .map(|g| g.font.size)
        .fold(8.0_f32, f32::max);
    for glyphs in &paragraphs {
        let mut clusters = Vec::new();
        for glyph in glyphs {
            clusters.extend(cluster_run(
                &glyph.text,
                &glyph.font,
                glyph.color,
                glyph.underline,
                false,
                false,
            ));
        }
        if clusters.is_empty() {
            continue;
        }
        for cluster in &clusters {
            col_w = col_w.max(cluster.font.size);
        }
        let mut y = inner.origin.y;
        for cluster in &clusters {
            let cell_h = cluster_advance(cluster, measurer);
            if y + cell_h > inner.bottom() + 0.5 && y > inner.origin.y {
                col += 1;
                y = inner.origin.y;
            }
            let x = if rtl {
                inner.right() - (col as f32 + 1.0) * col_w
            } else {
                inner.origin.x + col as f32 * col_w
            };
            if x + col_w < inner.origin.x - 0.5 || x > inner.right() + 0.5 {
                cmds.push(DrawCmd::PopClip);
                return;
            }
            paint_cluster(cmds, cluster, x, y, col_w, measurer);
            y += cell_h;
        }
        // PowerPoint eaVert starts the next paragraph in a new column.
        col += 1;
    }
    cmds.push(DrawCmd::PopClip);
}

fn collect_stacked_paragraphs(
    body: &TextBody,
    default_color: Color,
    ctx: &SlideCtx,
) -> Vec<Vec<LaidRun>> {
    let mut paragraphs = Vec::new();
    for para in &body.paragraphs {
        let mut glyphs = Vec::new();
        for run in &para.runs {
            match run {
                ModelRun::Text(data) => {
                    let mut text = data.text.clone();
                    if data.field_type.as_deref() == Some("slidenum") {
                        text = ctx.slide_number.to_string();
                    }
                    let size = data
                        .font_size
                        .or(para.def_font_size)
                        .or(body.default_font_size)
                        .unwrap_or(DEFAULT_SIZE as f64) as f32;
                    let family = data
                        .font_family
                        .clone()
                        .or_else(|| para.def_font_family.clone())
                        .unwrap_or_else(|| ctx.minor_font.clone());
                    let bold = data
                        .bold
                        .or(para.def_bold)
                        .or(body.default_bold)
                        .unwrap_or(false);
                    let italic = data
                        .italic
                        .or(para.def_italic)
                        .or(body.default_italic)
                        .unwrap_or(false);
                    let mut color = parse_color(
                        data.color.as_deref().or(para.def_color.as_deref()),
                        default_color,
                    );
                    if data.hyperlink.is_some() && !data.hyperlink_uses_text_fill {
                        color = ctx.hlink;
                    }
                    if data.no_fill {
                        color.a = 0;
                    }
                    let font = FontSpec::new(family, size.max(1.0), bold, italic);
                    let cleaned: String = text
                        .chars()
                        .filter(|ch| *ch != '\n' && *ch != '\r')
                        .collect();
                    if !cleaned.is_empty() {
                        glyphs.push(LaidRun {
                            text: cleaned,
                            font,
                            color,
                            underline: data.underline,
                        });
                    }
                }
                ModelRun::Break { .. } => {}
                ModelRun::Math { fallback_text, .. } => {
                    if let Some(text) = fallback_text {
                        let font = FontSpec::new(ctx.minor_font.clone(), 12.0, false, true);
                        glyphs.push(LaidRun {
                            text: text.clone(),
                            font,
                            color: default_color,
                            underline: false,
                        });
                    }
                }
            }
        }
        paragraphs.push(glyphs);
    }
    paragraphs
}

fn inset_body(frame: Rect, body: &TextBody) -> Rect {
    let l = emu_to_pt(body.l_ins);
    let r = emu_to_pt(body.r_ins);
    let t = emu_to_pt(body.t_ins);
    let b = emu_to_pt(body.b_ins);
    Rect::new(
        frame.origin.x + l,
        frame.origin.y + t,
        (frame.width - l - r).max(0.0),
        (frame.height - t - b).max(0.0),
    )
}

fn custom_path(path: &[PathCmd], rect: Rect) -> Vec<PathSeg> {
    let map = |x: f64, y: f64| Point {
        x: rect.origin.x + x as f32 * rect.width,
        y: rect.origin.y + y as f32 * rect.height,
    };
    let mut segs = Vec::new();
    let mut cx = 0.0;
    let mut cy = 0.0;
    for cmd in path {
        match cmd {
            PathCmd::MoveTo { x, y } => {
                segs.push(PathSeg::MoveTo(map(*x, *y)));
                cx = *x;
                cy = *y;
            }
            PathCmd::LineTo { x, y } => {
                segs.push(PathSeg::LineTo(map(*x, *y)));
                cx = *x;
                cy = *y;
            }
            PathCmd::CubicBezTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => {
                segs.push(PathSeg::CubicTo {
                    c1: map(*x1, *y1),
                    c2: map(*x2, *y2),
                    to: map(*x, *y),
                });
                cx = *x;
                cy = *y;
            }
            PathCmd::QuadBezTo { x1, y1, x, y } => {
                segs.push(PathSeg::QuadTo {
                    ctrl: map(*x1, *y1),
                    to: map(*x, *y),
                });
                cx = *x;
                cy = *y;
            }
            PathCmd::ArcTo {
                wr,
                hr,
                st_ang,
                sw_ang,
            } => {
                // ECMA-376 §20.1.9.3: the pen lies on the ellipse at stAng.
                // Derive the centre from the pen, then sweep swAng.
                if *wr <= 0.0 || *hr <= 0.0 {
                    continue;
                }
                let st = st_ang.to_radians();
                let sw = sw_ang.to_radians();
                let ecx = cx - st.cos() * wr;
                let ecy = cy - st.sin() * hr;
                let steps = 16;
                for i in 1..=steps {
                    let a = st + sw * (i as f64) / steps as f64;
                    let x = ecx + wr * a.cos();
                    let y = ecy + hr * a.sin();
                    segs.push(PathSeg::LineTo(map(x, y)));
                    cx = x;
                    cy = y;
                }
            }
            PathCmd::Close => segs.push(PathSeg::Close),
        }
    }
    segs
}

fn paint_arrowheads(cmds: &mut Vec<DrawCmd>, segs: &[PathSeg], stroke: Option<&Stroke>) {
    let Some(stroke) = stroke else {
        return;
    };
    let points = flatten_points(segs);
    if points.len() < 2 {
        return;
    }
    let width = stroke_width_pt(stroke).max(1.0);
    let color = parse_color_str(&stroke.color).unwrap_or(Color::BLACK);
    if let Some(end) = &stroke.tail_end
        && end.kind != "none"
    {
        let tip = points[points.len() - 1];
        let prev = points[points.len() - 2];
        cmds.push(DrawCmd::FillPath {
            segs: arrow_triangle(prev, tip, width, end),
            color,
        });
    }
    if let Some(end) = &stroke.head_end
        && end.kind != "none"
    {
        let tip = points[0];
        let next = points[1];
        cmds.push(DrawCmd::FillPath {
            segs: arrow_triangle(next, tip, width, end),
            color,
        });
    }
}

fn arrow_triangle(from: Point, tip: Point, width: f32, end: &pptx_model::ArrowEnd) -> Vec<PathSeg> {
    let dx = tip.x - from.x;
    let dy = tip.y - from.y;
    let len = (dx * dx + dy * dy).sqrt().max(0.001);
    let ux = dx / len;
    let uy = dy / len;
    let len_mul = match end.len.as_str() {
        "sm" => 3.0,
        "lg" => 6.0,
        _ => 4.5,
    };
    let w_mul = match end.w.as_str() {
        "sm" => 0.35,
        "lg" => 0.7,
        _ => 0.5,
    };
    let size = (width * len_mul).max(6.0);
    let bx = tip.x - ux * size;
    let by = tip.y - uy * size;
    let px = -uy * size * w_mul;
    let py = ux * size * w_mul;
    vec![
        PathSeg::MoveTo(tip),
        PathSeg::LineTo(Point {
            x: bx + px,
            y: by + py,
        }),
        PathSeg::LineTo(Point {
            x: bx - px,
            y: by - py,
        }),
        PathSeg::Close,
    ]
}

fn flatten_points(segs: &[PathSeg]) -> Vec<Point> {
    let mut pts = Vec::new();
    for seg in segs {
        match seg {
            PathSeg::MoveTo(p) | PathSeg::LineTo(p) => pts.push(*p),
            PathSeg::CubicTo { to, .. } | PathSeg::QuadTo { to, .. } => pts.push(*to),
            PathSeg::Close => {}
        }
    }
    pts
}

fn is_line_geom(name: &str) -> bool {
    matches!(
        name,
        "line"
            | "straightConnector1"
            | "bentConnector2"
            | "bentConnector3"
            | "bentConnector4"
            | "bentConnector5"
            | "curvedConnector2"
            | "curvedConnector3"
            | "curvedConnector4"
            | "curvedConnector5"
    )
}

fn paint_gradient_stroke(
    cmds: &mut Vec<DrawCmd>,
    segs: &[PathSeg],
    stops: &[pptx_model::GradStop],
    angle_deg: f64,
    width: f32,
) {
    let mut pts = Vec::new();
    for seg in segs {
        match seg {
            PathSeg::MoveTo(p) | PathSeg::LineTo(p) => pts.push(*p),
            PathSeg::CubicTo { to, .. } | PathSeg::QuadTo { to, .. } => pts.push(*to),
            PathSeg::Close => {}
        }
    }
    if pts.len() < 2 {
        return;
    }
    let min_x = pts.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
    let max_x = pts.iter().map(|p| p.x).fold(f32::NEG_INFINITY, f32::max);
    let min_y = pts.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
    let max_y = pts.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max);
    let rect = Rect::new(
        min_x,
        min_y,
        (max_x - min_x).max(1.0),
        (max_y - min_y).max(1.0),
    );
    let angle = effective_gradient_angle(angle_deg, rect, true);
    let rad = angle.to_radians();
    let dir_x = rad.cos() as f32;
    let dir_y = rad.sin() as f32;
    let corners = [
        (rect.origin.x, rect.origin.y),
        (rect.right(), rect.origin.y),
        (rect.origin.x, rect.bottom()),
        (rect.right(), rect.bottom()),
    ];
    let mut min_p = f32::INFINITY;
    let mut max_p = f32::NEG_INFINITY;
    for (x, y) in corners {
        let p = x * dir_x + y * dir_y;
        min_p = min_p.min(p);
        max_p = max_p.max(p);
    }
    let span = (max_p - min_p).max(1e-3);
    for pair in pts.windows(2) {
        let a = pair[0];
        let b = pair[1];
        let steps = (((b.x - a.x).hypot(b.y - a.y) / 1.5).ceil() as usize).clamp(1, 80);
        for i in 0..steps {
            let t0 = i as f32 / steps as f32;
            let t1 = (i + 1) as f32 / steps as f32;
            let p0 = Point {
                x: a.x + (b.x - a.x) * t0,
                y: a.y + (b.y - a.y) * t0,
            };
            let p1 = Point {
                x: a.x + (b.x - a.x) * t1,
                y: a.y + (b.y - a.y) * t1,
            };
            let mid_x = (p0.x + p1.x) * 0.5;
            let mid_y = (p0.y + p1.y) * 0.5;
            let t = ((mid_x * dir_x + mid_y * dir_y) - min_p) / span;
            cmds.push(DrawCmd::Line {
                from: p0,
                to: p1,
                color: sample_stops(stops, t),
                width,
            });
        }
    }
}

fn stroke_width_pt(stroke: &Stroke) -> f32 {
    if stroke.width > 0 {
        emu_to_pt(stroke.width)
    } else {
        1.0
    }
}

fn dash_pattern(stroke: &Stroke, width: f32) -> Vec<f32> {
    if !stroke.custom_dash.is_empty() {
        let mut dash = Vec::new();
        for seg in &stroke.custom_dash {
            dash.push((seg.dash as f32) * width);
            dash.push((seg.space as f32) * width);
        }
        return dash;
    }
    match stroke.dash_style.as_deref() {
        Some("dash" | "sysDash") => vec![width * 3.0, width * 2.0],
        Some("dot" | "sysDot") => vec![width, width],
        Some("lgDash") => vec![width * 6.0, width * 2.0],
        Some("dashDot") => vec![width * 3.0, width * 2.0, width, width * 2.0],
        _ => Vec::new(),
    }
}

fn rotate_point(p: Point, cx: f32, cy: f32, deg: f32) -> Point {
    let rad = deg.to_radians();
    let dx = p.x - cx;
    let dy = p.y - cy;
    Point {
        x: cx + dx * rad.cos() - dy * rad.sin(),
        y: cy + dx * rad.sin() + dy * rad.cos(),
    }
}

fn nonzero_pt(emu: i64, fallback: f32) -> f32 {
    let pt = emu_to_pt(emu);
    if pt > 1.0 { pt } else { fallback }
}

fn is_cjk(ch: char) -> bool {
    matches!(
        ch,
        '\u{3040}'..='\u{30FF}'
            | '\u{3400}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{FF66}'..='\u{FF9D}'
    )
}

fn is_close_punct(ch: char) -> bool {
    matches!(
        ch,
        '、' | '。' | '」' | '』' | '）' | '〕' | '〉' | '》' | '，' | '．' | 'ー' | '々'
    )
}

/// Font scale chosen by autofit for `body` inside `frame`. Exposed for tests.
#[cfg(test)]
pub(crate) fn autofit_scale(body: &TextBody, frame: Rect, measurer: &dyn TextMeasurer) -> f32 {
    let ctx = SlideCtx {
        default_color: Color::BLACK,
        minor_font: DEFAULT_FONT.into(),
        hlink: Color::rgb(0x05, 0x63, 0xC1),
        slide_number: 1,
    };
    layout_text_body(body, frame, Color::BLACK, &ctx, measurer, 1.0).scale
}

#[cfg(test)]
mod tests;
