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
    if run.rotation_deg.abs() < 0.05 {
        let top = baseline - shaped.ascent;
        let _ = shaped.paint(
            point(x, top),
            px(font_size * 1.2),
            gpui::TextAlign::Left,
            None,
            window,
            cx,
        );
        return;
    }
    // gpui-pre 0.3.14 cannot rotate glyphs: `ShapedLine::paint` has no
    // transform, `Window::paint_glyph` hardcodes `TransformationMatrix::unit()`,
    // and `paint_quad` / `paint_path` / `with_content_mask` are axis-aligned.
    // Fallback: place each shaped glyph upright along the rotated baseline.
    // Quarter-turns use one-em spacing so upright glyphs stay readable.
    paint_text_rotated(
        &shaped,
        point(x, baseline),
        run.rotation_deg,
        px(font_size),
        color,
        run.underline,
        window,
    );
}

fn paint_text_rotated(
    shaped: &gpui::ShapedLine,
    origin: GpuiPoint<Pixels>,
    rotation_deg: f32,
    font_size: Pixels,
    color: gpui::Hsla,
    underline: bool,
    window: &mut Window,
) {
    let rad = rotation_deg.to_radians();
    let (sin, cos) = rad.sin_cos();
    let rotate = |dx: f32, dy: f32| (dx * cos - dy * sin, dx * sin + dy * cos);
    // Upright glyphs overlap on a ±90° baseline whose advances are the
    // horizontal widths. Space those quarter-turns by one em so the fallback
    // stays readable.
    let quarter = {
        let a = rotation_deg.rem_euclid(180.0);
        (a - 90.0).abs() < 20.0
    };
    let em = font_size.as_f32();
    let mut prev_shaped = 0.0_f32;
    let mut paint_along = 0.0_f32;
    let mut first = true;
    for shaped_run in shaped.runs.iter() {
        for glyph in &shaped_run.glyphs {
            let shaped_x = glyph.position.x.as_f32();
            if first {
                first = false;
            } else {
                let delta = (shaped_x - prev_shaped).max(0.0);
                paint_along += if quarter { delta.max(em) } else { delta };
            }
            prev_shaped = shaped_x;
            let (rx, ry) = rotate(paint_along, glyph.position.y.as_f32());
            let glyph_origin = point(origin.x + px(rx), origin.y + px(ry));
            if glyph.is_emoji {
                let _ = window.paint_emoji(glyph_origin, shaped_run.font_id, glyph.id, font_size);
            } else {
                let _ = window.paint_glyph(
                    glyph_origin,
                    shaped_run.font_id,
                    glyph.id,
                    font_size,
                    color,
                );
            }
        }
    }
    let underline_len = if quarter {
        paint_along + em
    } else {
        shaped.width().as_f32()
    };
    if underline && underline_len > 0.0 {
        let uy = (shaped.descent.as_f32() * 0.35).max(1.0);
        let (x0, y0) = rotate(0.0, uy);
        let (x1, y1) = rotate(underline_len, uy);
        let mut builder = PathBuilder::stroke(px((font_size.as_f32() * 0.06).max(0.6)));
        builder.move_to(point(origin.x + px(x0), origin.y + px(y0)));
        builder.line_to(point(origin.x + px(x1), origin.y + px(y1)));
        if let Ok(path) = builder.build() {
            window.paint_path(path, color);
        }
    }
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
            let h = run.font_size * 1.4;
            if run.rotation_deg.abs() < 0.05 {
                Some(Rect::new(
                    run.origin.x,
                    run.origin.y - run.font_size,
                    w.max(run.font_size),
                    h,
                ))
            } else {
                let extent = w.max(h);
                Some(Rect::new(
                    run.origin.x - extent,
                    run.origin.y - extent,
                    extent * 2.0,
                    extent * 2.0,
                ))
            }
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
/// WMF/EMF pictures that fail raster decode still paint extracted text.
pub fn decode_image(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    if let Ok(format) = image::guess_format(bytes) {
        let decoded = match format {
            image::ImageFormat::Gif => decode_gif(bytes),
            image::ImageFormat::Png | image::ImageFormat::Jpeg => decode_static(bytes, format),
            _ => decode_static(bytes, format).or_else(|| decode_gif(bytes)),
        };
        if decoded.is_some() {
            return decoded;
        }
    }
    miruoffice_layout::extract_metafile_text(bytes).map(|text| raster_metafile_text(&text))
}

fn raster_metafile_text(text: &str) -> Arc<RenderImage> {
    let scale = 2u32;
    let glyph_w = 6 * scale;
    let glyph_h = 8 * scale;
    let pad = 6 * scale;
    let chars: Vec<char> = text.chars().take(48).collect();
    let width = pad * 2 + glyph_w * chars.len().max(1) as u32;
    let height = pad * 2 + glyph_h;
    let mut img = image::RgbaImage::from_pixel(width, height, image::Rgba([255, 255, 255, 255]));
    for (i, ch) in chars.iter().enumerate() {
        blit_glyph(&mut img, *ch, pad + i as u32 * glyph_w, pad, scale);
    }
    for pixel in img.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(img)]))
}

fn blit_glyph(img: &mut image::RgbaImage, ch: char, x: u32, y: u32, scale: u32) {
    let bits = glyph_bits(ch);
    for row in 0..7u32 {
        let row_bits = bits[row as usize];
        for col in 0..5u32 {
            if row_bits & (1 << (4 - col)) != 0 {
                for dy in 0..scale {
                    for dx in 0..scale {
                        let px = x + col * scale + dx;
                        let py = y + row * scale + dy;
                        if px < img.width() && py < img.height() {
                            img.put_pixel(px, py, image::Rgba([20, 20, 20, 255]));
                        }
                    }
                }
            }
        }
    }
}

fn glyph_bits(ch: char) -> [u8; 7] {
    match ch {
        ' ' => [0, 0, 0, 0, 0, 0, 0],
        '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        '=' => [0x00, 0x00, 0x1F, 0x00, 0x1F, 0x00, 0x00],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'e' => [0x00, 0x00, 0x0E, 0x1F, 0x10, 0x0E, 0x00],
        'x' => [0x00, 0x00, 0x11, 0x0A, 0x04, 0x0A, 0x11],
        't' => [0x04, 0x04, 0x1F, 0x04, 0x04, 0x04, 0x02],
        'a' => [0x00, 0x00, 0x0E, 0x01, 0x0F, 0x11, 0x0F],
        'b' => [0x10, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x1E],
        'g' => [0x00, 0x00, 0x0F, 0x11, 0x0F, 0x01, 0x0E],
        'α' => [0x00, 0x00, 0x0D, 0x12, 0x12, 0x12, 0x0D],
        'β' => [0x0C, 0x12, 0x12, 0x1C, 0x12, 0x12, 0x1C],
        'γ' => [0x00, 0x11, 0x11, 0x0A, 0x04, 0x04, 0x04],
        other if other.is_ascii_alphanumeric() => [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F],
        _ => [0x00, 0x00, 0x0E, 0x11, 0x11, 0x0E, 0x00],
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
