//! Paint a [`DisplayList`] page into a GPUI canvas.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{
    App, BorderStyle, Bounds, ContentMask, Hsla, PathBuilder, Pixels, Point as GpuiPoint,
    RenderImage, Window, fill, point, px, quad, rgb, size,
};
use miruoffice_core::{Color, DisplayList, DrawCmd, PathSeg, Rect, TextRun};

use crate::measure::text_run_styled;

/// Decoded images keyed by package path (`xl/media/image1.png`).
pub type ImageTable = HashMap<String, Arc<RenderImage>>;

pub fn to_hsla(color: Color) -> Hsla {
    let hex = (u32::from(color.r) << 24)
        | (u32::from(color.g) << 16)
        | (u32::from(color.b) << 8)
        | u32::from(color.a);
    gpui::rgba(hex).into()
}

/// Scroll, zoom, and canvas placement for one paint pass.
#[derive(Clone, Copy)]
struct ViewXform {
    scroll_x: f32,
    scroll_y: f32,
    zoom: f32,
    origin: GpuiPoint<Pixels>,
}

/// Inputs for [`paint_display_list`].
pub struct PaintFrame<'a> {
    pub list: &'a DisplayList,
    pub images: &'a ImageTable,
    pub scroll_x: f32,
    pub scroll_y: f32,
    pub zoom: f32,
    pub canvas: Bounds<Pixels>,
}

pub fn paint_display_list(frame: PaintFrame<'_>, window: &mut Window, cx: &mut App) {
    let Some(page) = frame.list.pages.first() else {
        return;
    };
    paint_page(
        PaintPage {
            page,
            images: frame.images,
            scroll_x: frame.scroll_x,
            scroll_y: frame.scroll_y,
            zoom: frame.zoom,
            canvas: frame.canvas,
        },
        window,
        cx,
    );
}

/// Inputs for [`paint_page`].
pub struct PaintPage<'a> {
    pub page: &'a miruoffice_core::Page,
    pub images: &'a ImageTable,
    pub scroll_x: f32,
    pub scroll_y: f32,
    pub zoom: f32,
    pub canvas: Bounds<Pixels>,
}

/// Paint one display-list page. `scroll_*` are in page points.
pub fn paint_page(frame: PaintPage<'_>, window: &mut Window, cx: &mut App) {
    let zoom = frame.zoom.max(0.05);
    let xform = ViewXform {
        scroll_x: frame.scroll_x,
        scroll_y: frame.scroll_y,
        zoom,
        origin: frame.canvas.origin,
    };
    let visible = Rect::new(
        frame.scroll_x,
        frame.scroll_y,
        frame.canvas.size.width.as_f32() / zoom,
        frame.canvas.size.height.as_f32() / zoom,
    );
    let page = frame.page;
    let images = frame.images;
    let canvas = frame.canvas;
    window.with_content_mask(Some(ContentMask { bounds: canvas }), |window| {
        let mut clip_stack: Vec<Rect> = Vec::new();
        for cmd in &page.commands {
            if let Some(bounds) = command_bounds(cmd)
                && !intersects(&bounds, &visible)
                && !matches!(cmd, DrawCmd::PushClip { .. } | DrawCmd::PopClip)
            {
                continue;
            }
            paint_cmd(cmd, images, xform, &mut clip_stack, canvas, window, cx);
        }
    });
}

fn paint_cmd(
    cmd: &DrawCmd,
    images: &ImageTable,
    xform: ViewXform,
    clip_stack: &mut Vec<Rect>,
    canvas: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    match cmd {
        DrawCmd::PushClip { rect } => {
            clip_stack.push(*rect);
            return;
        }
        DrawCmd::PopClip => {
            clip_stack.pop();
            return;
        }
        _ => {}
    }
    let clip = clip_stack
        .iter()
        .copied()
        .reduce(intersect_rect)
        .map(|rect| map_rect(rect, xform));
    let paint_inner = |window: &mut Window, cx: &mut App| match cmd {
        DrawCmd::FillRect { rect, color } => {
            let bounds = map_rect(*rect, xform);
            window.paint_quad(fill(bounds, to_hsla(*color)));
        }
        DrawCmd::StrokeRect { rect, color, width } => {
            let bounds = map_rect(*rect, xform);
            window.paint_quad(quad(
                bounds,
                0.0,
                gpui::transparent_black(),
                px((*width * xform.zoom).max(0.5)),
                to_hsla(*color),
                BorderStyle::Solid,
            ));
        }
        DrawCmd::Line {
            from,
            to,
            color,
            width,
        } => {
            paint_polyline(
                &[PathSeg::MoveTo(*from), PathSeg::LineTo(*to)],
                *color,
                *width,
                &[],
                false,
                xform,
                window,
            );
        }
        DrawCmd::Text(run) => {
            paint_text(run, xform, window, cx);
        }
        DrawCmd::Image { rect, .. } | DrawCmd::ImagePath { rect, .. } => {
            let path = match cmd {
                DrawCmd::ImagePath { path, .. } => Some(path.as_str()),
                _ => None,
            };
            paint_image(*rect, path, images, xform, window);
        }
        DrawCmd::FillPath { segs, color } => {
            paint_polyline(segs, *color, 1.0, &[], true, xform, window);
        }
        DrawCmd::StrokePath {
            segs,
            color,
            width,
            dash,
        } => {
            paint_polyline(segs, *color, *width, dash, false, xform, window);
        }
        DrawCmd::PushClip { .. } | DrawCmd::PopClip => {}
    };
    if let Some(bounds) = clip {
        let masked = intersect_bounds(bounds, canvas);
        window.with_content_mask(Some(ContentMask { bounds: masked }), |window| {
            paint_inner(window, cx);
        });
    } else {
        paint_inner(window, cx);
    }
}

fn intersect_rect(a: Rect, b: Rect) -> Rect {
    let x0 = a.origin.x.max(b.origin.x);
    let y0 = a.origin.y.max(b.origin.y);
    let x1 = a.right().min(b.right());
    let y1 = a.bottom().min(b.bottom());
    Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

fn intersect_bounds(a: Bounds<Pixels>, b: Bounds<Pixels>) -> Bounds<Pixels> {
    let x0 = a.origin.x.max(b.origin.x);
    let y0 = a.origin.y.max(b.origin.y);
    let x1 = (a.origin.x + a.size.width).min(b.origin.x + b.size.width);
    let y1 = (a.origin.y + a.size.height).min(b.origin.y + b.size.height);
    Bounds {
        origin: point(x0, y0),
        size: size((x1 - x0).max(px(0.0)), (y1 - y0).max(px(0.0))),
    }
}

fn paint_text(run: &TextRun, xform: ViewXform, window: &mut Window, cx: &mut App) {
    if run.text.is_empty() {
        return;
    }
    // GPUI's public shaped-line paint has no transform, so rotated runs stay
    // upright. Callers that need rotation should note this API gap.
    let _ = run.rotation_deg;
    let text = run.text.replace('\n', " ");
    let font_size = (run.font_size * xform.zoom).max(1.0);
    let color = to_hsla(run.color);
    let gpui_run = text_run_styled(
        text.len(),
        &run.font_family,
        run.bold,
        run.italic,
        color,
        run.underline,
    );
    let shaped = window
        .text_system()
        .shape_line(text.into(), px(font_size), &[gpui_run], None);
    let x = xform.origin.x + px((run.origin.x - xform.scroll_x) * xform.zoom);
    let baseline = xform.origin.y + px((run.origin.y - xform.scroll_y) * xform.zoom);
    let top = baseline - shaped.ascent;
    let _ = shaped.paint(
        point(x, top),
        px(font_size * 1.2),
        gpui::TextAlign::Left,
        None,
        window,
        cx,
    );
}

fn paint_image(
    rect: Rect,
    path: Option<&str>,
    images: &ImageTable,
    xform: ViewXform,
    window: &mut Window,
) {
    let bounds = map_rect(rect, xform);
    if let Some(path) = path
        && let Some(image) = images.get(path)
    {
        let _ = window.paint_image(bounds, bounds, Default::default(), image.clone(), 0, false);
        return;
    }
    window.paint_quad(fill(bounds, rgb(0xd0d0d0)));
    window.paint_quad(quad(
        bounds,
        0.0,
        gpui::transparent_black(),
        px(1.0),
        rgb(0x808080),
        BorderStyle::Solid,
    ));
}

fn paint_polyline(
    segs: &[PathSeg],
    color: Color,
    width: f32,
    dash: &[f32],
    filled: bool,
    xform: ViewXform,
    window: &mut Window,
) {
    let mut builder = if filled {
        PathBuilder::fill()
    } else {
        PathBuilder::stroke(px((width * xform.zoom).max(0.5)))
    };
    if !filled && !dash.is_empty() {
        let dashes: Vec<_> = dash.iter().map(|d| px(*d * xform.zoom)).collect();
        builder = builder.dash_array(&dashes);
    }
    for seg in segs {
        match seg {
            PathSeg::MoveTo(p) => builder.move_to(map_point(*p, xform)),
            PathSeg::LineTo(p) => builder.line_to(map_point(*p, xform)),
            PathSeg::CubicTo { c1, c2, to } => builder.cubic_bezier_to(
                map_point(*to, xform),
                map_point(*c1, xform),
                map_point(*c2, xform),
            ),
            PathSeg::QuadTo { ctrl, to } => {
                builder.curve_to(map_point(*to, xform), map_point(*ctrl, xform))
            }
            PathSeg::Close => builder.close(),
        }
    }
    if let Ok(path) = builder.build() {
        window.paint_path(path, to_hsla(color));
    }
}

fn map_point(p: miruoffice_core::Point, xform: ViewXform) -> GpuiPoint<Pixels> {
    point(
        xform.origin.x + px((p.x - xform.scroll_x) * xform.zoom),
        xform.origin.y + px((p.y - xform.scroll_y) * xform.zoom),
    )
}

fn map_rect(rect: Rect, xform: ViewXform) -> Bounds<Pixels> {
    Bounds {
        origin: map_point(rect.origin, xform),
        size: size(px(rect.width * xform.zoom), px(rect.height * xform.zoom)),
    }
}

fn command_bounds(cmd: &DrawCmd) -> Option<Rect> {
    match cmd {
        DrawCmd::FillRect { rect, .. }
        | DrawCmd::StrokeRect { rect, .. }
        | DrawCmd::Image { rect, .. }
        | DrawCmd::ImagePath { rect, .. }
        | DrawCmd::PushClip { rect } => Some(*rect),
        DrawCmd::Line {
            from, to, width, ..
        } => Some(line_bounds(*from, *to, *width)),
        DrawCmd::Text(run) => {
            let w = run.font_size * run.text.chars().count() as f32 * 0.6;
            Some(Rect::new(
                run.origin.x,
                run.origin.y - run.font_size,
                w.max(run.font_size),
                run.font_size * 1.4,
            ))
        }
        DrawCmd::FillPath { segs, .. } => path_bounds(segs, 1.0),
        DrawCmd::StrokePath { segs, width, .. } => path_bounds(segs, *width),
        DrawCmd::PopClip => None,
    }
}

fn line_bounds(from: miruoffice_core::Point, to: miruoffice_core::Point, width: f32) -> Rect {
    let pad = width.max(1.0);
    let x = from.x.min(to.x) - pad;
    let y = from.y.min(to.y) - pad;
    Rect::new(
        x,
        y,
        (from.x - to.x).abs() + pad * 2.0,
        (from.y - to.y).abs() + pad * 2.0,
    )
}

fn path_bounds(segs: &[PathSeg], pad: f32) -> Option<Rect> {
    let mut min_x = f32::MAX;
    let mut min_y = f32::MAX;
    let mut max_x = f32::MIN;
    let mut max_y = f32::MIN;
    let mut any = false;
    let mut consider = |p: miruoffice_core::Point| {
        any = true;
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    };
    for seg in segs {
        match seg {
            PathSeg::MoveTo(p) | PathSeg::LineTo(p) => consider(*p),
            PathSeg::CubicTo { c1, c2, to } => {
                consider(*c1);
                consider(*c2);
                consider(*to);
            }
            PathSeg::QuadTo { ctrl, to } => {
                consider(*ctrl);
                consider(*to);
            }
            PathSeg::Close => {}
        }
    }
    any.then_some(Rect::new(
        min_x - pad,
        min_y - pad,
        (max_x - min_x) + pad * 2.0,
        (max_y - min_y) + pad * 2.0,
    ))
}

fn intersects(a: &Rect, b: &Rect) -> bool {
    a.origin.x < b.right()
        && a.right() > b.origin.x
        && a.origin.y < b.bottom()
        && a.bottom() > b.origin.y
}

/// Decode PNG/JPEG/GIF bytes into a GPUI [`RenderImage`].
pub fn decode_image(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let format = image::guess_format(bytes).ok()?;
    match format {
        image::ImageFormat::Gif => decode_gif(bytes),
        image::ImageFormat::Png | image::ImageFormat::Jpeg => decode_static(bytes, format),
        _ => decode_static(bytes, format).or_else(|| decode_gif(bytes)),
    }
}

fn decode_static(bytes: &[u8], format: image::ImageFormat) -> Option<Arc<RenderImage>> {
    let reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    let mut img = reader.decode().ok()?.into_rgba8();
    for pixel in img.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(img)])))
}

fn decode_gif(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    use image::AnimationDecoder;
    let decoder = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes)).ok()?;
    let mut frames = Vec::new();
    for frame in decoder.into_frames().flatten() {
        let mut buf = frame.into_buffer();
        for pixel in buf.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        frames.push(image::Frame::new(buf));
    }
    if frames.is_empty() {
        None
    } else {
        Some(Arc::new(RenderImage::new(frames)))
    }
}
