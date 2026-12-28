use miruoffice_core::{Color, DrawCmd, PathSeg, Point, Rect};
use xlsx_model::{ShapeFill, ShapeGeom, ShapeInfo, ShapeStrokeFill, ShapeText};

use crate::color::{parse_color, parse_color_str};
use crate::geometry::emu_to_pt;
use crate::measure::TextMeasurer;
use crate::text::{StyledRun, emit_lines, wrap_runs};
use miruoffice_core::FontSpec;

/// Presets drawn as dedicated paths.
pub const IMPLEMENTED_PRESETS: &[&str] = &[
    "rect",
    "roundRect",
    "ellipse",
    "triangle",
    "rtTriangle",
    "diamond",
    "parallelogram",
    "trapezoid",
    "pentagon",
    "hexagon",
    "star4",
    "star5",
    "star6",
    "rightArrow",
    "leftArrow",
    "upArrow",
    "downArrow",
    "leftRightArrow",
    "upDownArrow",
    "chevron",
    "homePlate",
    "line",
    "straightConnector1",
    "bentConnector2",
    "bentConnector3",
    "bentConnector4",
    "bentConnector5",
    "curvedConnector2",
    "curvedConnector3",
    "curvedConnector4",
    "curvedConnector5",
    "flowchartProcess",
    "flowchartDecision",
    "flowchartTerminator",
    "flowchartData",
    "flowchartDocument",
    "flowchartPreparation",
    "flowchartManualInput",
    "flowchartConnector",
    "plus",
    "mathPlus",
];

/// Presets drawn with a documented approximation.
pub const APPROXIMATED_PRESETS: &[&str] = &[
    "wedgeRectCallout",
    "wedgeRoundRectCallout",
    "wedgeEllipseCallout",
    "cloudCallout",
    "borderCallout1",
    "borderCallout2",
    "borderCallout3",
    "accentCallout1",
    "accentCallout2",
    "accentCallout3",
    "callout1",
    "callout2",
    "callout3",
    "accentBorderCallout1",
    "accentBorderCallout2",
    "accentBorderCallout3",
];

pub fn is_known_preset(name: &str) -> bool {
    IMPLEMENTED_PRESETS.contains(&name) || APPROXIMATED_PRESETS.contains(&name)
}

pub fn draw_shape(
    cmds: &mut Vec<DrawCmd>,
    unknown: &mut Vec<String>,
    shape: &ShapeInfo,
    rect: Rect,
    measurer: &dyn TextMeasurer,
) {
    if rect.width <= 0.0 && rect.height <= 0.0 {
        return;
    }
    match &shape.geom {
        ShapeGeom::Preset { name, adj } => {
            if !is_known_preset(name) && !unknown.iter().any(|n| n == name) {
                unknown.push(name.clone());
            }
            let mut segs = preset_path(name, rect, adj);
            transform_path(&mut segs, rect, shape.rot, shape.flip_h, shape.flip_v);
            paint_path(
                cmds,
                shape,
                &segs,
                is_line_preset(name) || shape.is_connector,
            );
            if let Some(text) = &shape.text {
                draw_shape_text(cmds, text, rect, inset_rect(rect, text), measurer);
            }
        }
        ShapeGeom::Custom { paths } => {
            for path in paths {
                let mut segs = custom_path(path, rect);
                transform_path(&mut segs, rect, shape.rot, shape.flip_h, shape.flip_v);
                paint_path(cmds, shape, &segs, shape.is_connector);
            }
            if let Some(text) = &shape.text {
                draw_shape_text(cmds, text, rect, inset_rect(rect, text), measurer);
            }
        }
        ShapeGeom::Image { image_path, .. } => {
            cmds.push(DrawCmd::ImagePath {
                rect,
                path: image_path.clone(),
            });
        }
    }
}

fn paint_path(cmds: &mut Vec<DrawCmd>, shape: &ShapeInfo, segs: &[PathSeg], stroke_only: bool) {
    if !stroke_only && let Some(color) = fill_color(shape) {
        cmds.push(DrawCmd::FillPath {
            segs: segs.to_vec(),
            color,
        });
    }
    let width = stroke_width_pt(shape);
    if width > 0.0
        && let Some(color) = stroke_color(shape)
    {
        cmds.push(DrawCmd::StrokePath {
            segs: segs.to_vec(),
            color,
            width,
            dash: dash_pattern(shape, width),
        });
        draw_arrowheads(cmds, shape, segs, color, width);
    } else if stroke_only {
        cmds.push(DrawCmd::StrokePath {
            segs: segs.to_vec(),
            color: Color::BLACK,
            width: 1.0,
            dash: Vec::new(),
        });
        draw_arrowheads(cmds, shape, segs, Color::BLACK, 1.0);
    }
}

fn fill_color(shape: &ShapeInfo) -> Option<Color> {
    if let Some(fill) = &shape.fill {
        return match fill {
            ShapeFill::Solid { color } => parse_color_str(color),
            ShapeFill::Gradient { stops, .. } => stops.first().and_then(|s| {
                parse_color_str(&s.color).or_else(|| parse_color_str(&format!("#{}", s.color)))
            }),
            ShapeFill::Pattern { fg, .. } => parse_color_str(fg),
            ShapeFill::Hatch { color, .. } => parse_color_str(color),
            ShapeFill::Image { .. } => None,
        };
    }
    shape.fill_color.as_deref().and_then(parse_color_str)
}

fn stroke_color(shape: &ShapeInfo) -> Option<Color> {
    if let Some(fill) = &shape.stroke_fill {
        match fill {
            ShapeStrokeFill::Gradient { stops, .. } => {
                return stops.first().and_then(|s| {
                    parse_color_str(&s.color).or_else(|| parse_color_str(&format!("#{}", s.color)))
                });
            }
            ShapeStrokeFill::Pattern { fg, .. } => return parse_color_str(fg),
        }
    }
    shape.stroke_color.as_deref().and_then(parse_color_str)
}

fn stroke_width_pt(shape: &ShapeInfo) -> f32 {
    if shape.stroke_width > 0 {
        emu_to_pt(shape.stroke_width)
    } else if shape.stroke_color.is_some() || shape.stroke_fill.is_some() {
        1.0
    } else {
        0.0
    }
}

fn dash_pattern(shape: &ShapeInfo, width: f32) -> Vec<f32> {
    match shape.stroke_dash_style.as_deref() {
        Some("dash" | "sysDash") => vec![width * 3.0, width * 2.0],
        Some("dot" | "sysDot") => vec![width, width],
        Some("lgDash") => vec![width * 6.0, width * 2.0],
        Some("dashDot") => vec![width * 3.0, width * 2.0, width, width * 2.0],
        _ => Vec::new(),
    }
}

fn is_line_preset(name: &str) -> bool {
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

fn adj_frac(adj: &[Option<f64>], index: usize, default: f64) -> f32 {
    (adj.get(index).and_then(|v| *v).unwrap_or(default) as f32 / 100000.0).clamp(0.0, 1.0)
}

pub fn preset_path(name: &str, rect: Rect, adj: &[Option<f64>]) -> Vec<PathSeg> {
    let x = rect.origin.x;
    let y = rect.origin.y;
    let w = rect.width.max(0.1);
    let h = rect.height.max(0.1);
    let r = |px: f32, py: f32| Point {
        x: x + px * w,
        y: y + py * h,
    };
    match name {
        "rect" | "flowchartProcess" => {
            polygon(&[r(0.0, 0.0), r(1.0, 0.0), r(1.0, 1.0), r(0.0, 1.0)])
        }
        "roundRect" | "flowchartTerminator" => {
            let a = adj.first().and_then(|v| *v).unwrap_or(16667.0) as f32 / 100000.0;
            round_rect(rect, (w.min(h) * a).max(1.0))
        }
        "ellipse" | "flowchartConnector" => ellipse_path(rect),
        "triangle" => polygon(&[r(0.5, 0.0), r(1.0, 1.0), r(0.0, 1.0)]),
        "rtTriangle" => polygon(&[r(0.0, 0.0), r(1.0, 1.0), r(0.0, 1.0)]),
        "diamond" | "flowchartDecision" => {
            polygon(&[r(0.5, 0.0), r(1.0, 0.5), r(0.5, 1.0), r(0.0, 0.5)])
        }
        "parallelogram" | "flowchartData" => {
            polygon(&[r(0.25, 0.0), r(1.0, 0.0), r(0.75, 1.0), r(0.0, 1.0)])
        }
        "trapezoid" => polygon(&[r(0.2, 0.0), r(0.8, 0.0), r(1.0, 1.0), r(0.0, 1.0)]),
        "pentagon" | "flowchartPreparation" => polygon(&[
            r(0.5, 0.0),
            r(1.0, 0.38),
            r(0.81, 1.0),
            r(0.19, 1.0),
            r(0.0, 0.38),
        ]),
        "hexagon" => polygon(&[
            r(0.25, 0.0),
            r(0.75, 0.0),
            r(1.0, 0.5),
            r(0.75, 1.0),
            r(0.25, 1.0),
            r(0.0, 0.5),
        ]),
        "star4" => star_path(rect, 4),
        "star5" => star_path(rect, 5),
        "star6" => star_path(rect, 6),
        "rightArrow" => polygon(&[
            r(0.0, 0.25),
            r(0.7, 0.25),
            r(0.7, 0.0),
            r(1.0, 0.5),
            r(0.7, 1.0),
            r(0.7, 0.75),
            r(0.0, 0.75),
        ]),
        "leftArrow" => polygon(&[
            r(1.0, 0.25),
            r(0.3, 0.25),
            r(0.3, 0.0),
            r(0.0, 0.5),
            r(0.3, 1.0),
            r(0.3, 0.75),
            r(1.0, 0.75),
        ]),
        "upArrow" => polygon(&[
            r(0.25, 1.0),
            r(0.25, 0.3),
            r(0.0, 0.3),
            r(0.5, 0.0),
            r(1.0, 0.3),
            r(0.75, 0.3),
            r(0.75, 1.0),
        ]),
        "downArrow" => polygon(&[
            r(0.25, 0.0),
            r(0.25, 0.7),
            r(0.0, 0.7),
            r(0.5, 1.0),
            r(1.0, 0.7),
            r(0.75, 0.7),
            r(0.75, 0.0),
        ]),
        "leftRightArrow" => polygon(&[
            r(0.0, 0.5),
            r(0.25, 0.0),
            r(0.25, 0.25),
            r(0.75, 0.25),
            r(0.75, 0.0),
            r(1.0, 0.5),
            r(0.75, 1.0),
            r(0.75, 0.75),
            r(0.25, 0.75),
            r(0.25, 1.0),
        ]),
        "upDownArrow" => polygon(&[
            r(0.5, 0.0),
            r(1.0, 0.25),
            r(0.75, 0.25),
            r(0.75, 0.75),
            r(1.0, 0.75),
            r(0.5, 1.0),
            r(0.0, 0.75),
            r(0.25, 0.75),
            r(0.25, 0.25),
            r(0.0, 0.25),
        ]),
        "chevron" => polygon(&[
            r(0.0, 0.0),
            r(0.75, 0.0),
            r(1.0, 0.5),
            r(0.75, 1.0),
            r(0.0, 1.0),
            r(0.25, 0.5),
        ]),
        "homePlate" => polygon(&[
            r(0.0, 0.0),
            r(0.75, 0.0),
            r(1.0, 0.5),
            r(0.75, 1.0),
            r(0.0, 1.0),
        ]),
        "plus" | "mathPlus" => polygon(&[
            r(0.35, 0.0),
            r(0.65, 0.0),
            r(0.65, 0.35),
            r(1.0, 0.35),
            r(1.0, 0.65),
            r(0.65, 0.65),
            r(0.65, 1.0),
            r(0.35, 1.0),
            r(0.35, 0.65),
            r(0.0, 0.65),
            r(0.0, 0.35),
            r(0.35, 0.35),
        ]),
        "flowchartDocument" => polygon(&[
            r(0.0, 0.0),
            r(1.0, 0.0),
            r(1.0, 0.8),
            r(0.75, 1.0),
            r(0.5, 0.85),
            r(0.25, 1.0),
            r(0.0, 0.8),
        ]),
        "flowchartManualInput" => polygon(&[r(0.0, 0.2), r(1.0, 0.0), r(1.0, 1.0), r(0.0, 1.0)]),
        "line" | "straightConnector1" => {
            vec![PathSeg::MoveTo(r(0.0, 0.0)), PathSeg::LineTo(r(1.0, 1.0))]
        }
        // OOXML preset bent connectors. Path geometry from ECMA-376 preset
        // definitions (also in silurus presets.json). MIT, already noticed.
        "bentConnector2" => vec![
            PathSeg::MoveTo(r(0.0, 0.0)),
            PathSeg::LineTo(r(1.0, 0.0)),
            PathSeg::LineTo(r(1.0, 1.0)),
        ],
        "bentConnector3" => {
            let a = adj_frac(adj, 0, 50000.0);
            vec![
                PathSeg::MoveTo(r(0.0, 0.0)),
                PathSeg::LineTo(r(a, 0.0)),
                PathSeg::LineTo(r(a, 1.0)),
                PathSeg::LineTo(r(1.0, 1.0)),
            ]
        }
        "bentConnector4" => {
            let a1 = adj_frac(adj, 0, 50000.0);
            let a2 = adj_frac(adj, 1, 50000.0);
            vec![
                PathSeg::MoveTo(r(0.0, 0.0)),
                PathSeg::LineTo(r(a1, 0.0)),
                PathSeg::LineTo(r(a1, a2)),
                PathSeg::LineTo(r(1.0, a2)),
                PathSeg::LineTo(r(1.0, 1.0)),
            ]
        }
        "bentConnector5" => {
            let a1 = adj_frac(adj, 0, 50000.0);
            let a2 = adj_frac(adj, 1, 50000.0);
            let a3 = adj_frac(adj, 2, 50000.0);
            vec![
                PathSeg::MoveTo(r(0.0, 0.0)),
                PathSeg::LineTo(r(a1, 0.0)),
                PathSeg::LineTo(r(a1, a2)),
                PathSeg::LineTo(r(a3, a2)),
                PathSeg::LineTo(r(a3, 1.0)),
                PathSeg::LineTo(r(1.0, 1.0)),
            ]
        }
        "curvedConnector2" | "curvedConnector3" | "curvedConnector4" | "curvedConnector5" => vec![
            PathSeg::MoveTo(r(0.0, 0.0)),
            PathSeg::CubicTo {
                c1: r(0.5, 0.0),
                c2: r(0.5, 1.0),
                to: r(1.0, 1.0),
            },
        ],
        name if APPROXIMATED_PRESETS.contains(&name) => {
            // Rectangle body plus a triangular tail toward the lower-left.
            let mut segs = polygon(&[r(0.0, 0.0), r(1.0, 0.0), r(1.0, 0.75), r(0.0, 0.75)]);
            segs.pop(); // drop Close so the tail can join
            segs.push(PathSeg::LineTo(r(0.2, 0.75)));
            segs.push(PathSeg::LineTo(r(0.1, 1.0)));
            segs.push(PathSeg::LineTo(r(0.35, 0.75)));
            segs.push(PathSeg::LineTo(r(0.0, 0.75)));
            segs.push(PathSeg::Close);
            segs
        }
        _ => polygon(&[r(0.0, 0.0), r(1.0, 0.0), r(1.0, 1.0), r(0.0, 1.0)]),
    }
}

fn polygon(points: &[Point]) -> Vec<PathSeg> {
    let mut segs = Vec::with_capacity(points.len() + 2);
    if let Some(first) = points.first() {
        segs.push(PathSeg::MoveTo(*first));
        for p in points.iter().skip(1) {
            segs.push(PathSeg::LineTo(*p));
        }
        segs.push(PathSeg::Close);
    }
    segs
}

fn ellipse_path(rect: Rect) -> Vec<PathSeg> {
    let cx = rect.origin.x + rect.width * 0.5;
    let cy = rect.origin.y + rect.height * 0.5;
    let rx = rect.width * 0.5;
    let ry = rect.height * 0.5;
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

fn round_rect(rect: Rect, radius: f32) -> Vec<PathSeg> {
    let x = rect.origin.x;
    let y = rect.origin.y;
    let w = rect.width;
    let h = rect.height;
    let r = radius.min(w * 0.5).min(h * 0.5);
    let k = 0.552_284_8 * r;
    vec![
        PathSeg::MoveTo(Point { x: x + r, y }),
        PathSeg::LineTo(Point { x: x + w - r, y }),
        PathSeg::CubicTo {
            c1: Point {
                x: x + w - r + k,
                y,
            },
            c2: Point {
                x: x + w,
                y: y + r - k,
            },
            to: Point { x: x + w, y: y + r },
        },
        PathSeg::LineTo(Point {
            x: x + w,
            y: y + h - r,
        }),
        PathSeg::CubicTo {
            c1: Point {
                x: x + w,
                y: y + h - r + k,
            },
            c2: Point {
                x: x + w - r + k,
                y: y + h,
            },
            to: Point {
                x: x + w - r,
                y: y + h,
            },
        },
        PathSeg::LineTo(Point { x: x + r, y: y + h }),
        PathSeg::CubicTo {
            c1: Point {
                x: x + r - k,
                y: y + h,
            },
            c2: Point {
                x,
                y: y + h - r + k,
            },
            to: Point { x, y: y + h - r },
        },
        PathSeg::LineTo(Point { x, y: y + r }),
        PathSeg::CubicTo {
            c1: Point { x, y: y + r - k },
            c2: Point { x: x + r - k, y },
            to: Point { x: x + r, y },
        },
        PathSeg::Close,
    ]
}

fn star_path(rect: Rect, points: usize) -> Vec<PathSeg> {
    let cx = rect.origin.x + rect.width * 0.5;
    let cy = rect.origin.y + rect.height * 0.5;
    let rx = rect.width * 0.5;
    let ry = rect.height * 0.5;
    let n = points * 2;
    let mut verts = Vec::with_capacity(n);
    for i in 0..n {
        let angle =
            -std::f32::consts::FRAC_PI_2 + (i as f32) * std::f32::consts::PI / points as f32;
        let scale = if i % 2 == 0 { 1.0 } else { 0.4 };
        verts.push(Point {
            x: cx + angle.cos() * rx * scale,
            y: cy + angle.sin() * ry * scale,
        });
    }
    polygon(&verts)
}

fn custom_path(path: &xlsx_model::PathInfo, rect: Rect) -> Vec<PathSeg> {
    let sx = if path.w.abs() > f64::EPSILON {
        rect.width / path.w as f32
    } else {
        1.0
    };
    let sy = if path.h.abs() > f64::EPSILON {
        rect.height / path.h as f32
    } else {
        1.0
    };
    let map = |x: f64, y: f64| Point {
        x: rect.origin.x + x as f32 * sx,
        y: rect.origin.y + y as f32 * sy,
    };
    let mut segs = Vec::new();
    for cmd in &path.commands {
        match cmd {
            xlsx_model::PathCmd::MoveTo { x, y } => segs.push(PathSeg::MoveTo(map(*x, *y))),
            xlsx_model::PathCmd::LineTo { x, y } => segs.push(PathSeg::LineTo(map(*x, *y))),
            xlsx_model::PathCmd::CubicBezTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => segs.push(PathSeg::CubicTo {
                c1: map(*x1, *y1),
                c2: map(*x2, *y2),
                to: map(*x3, *y3),
            }),
            xlsx_model::PathCmd::QuadBezTo { x1, y1, x2, y2 } => segs.push(PathSeg::QuadTo {
                ctrl: map(*x1, *y1),
                to: map(*x2, *y2),
            }),
            xlsx_model::PathCmd::ArcTo { .. } => {
                // Arc approximation: line to the implied end is unavailable
                // without the current pen; skip the arc body in v1.
            }
            xlsx_model::PathCmd::Close => segs.push(PathSeg::Close),
        }
    }
    segs
}

pub fn transform_path(segs: &mut [PathSeg], rect: Rect, rot: f64, flip_h: bool, flip_v: bool) {
    let cx = rect.origin.x + rect.width * 0.5;
    let cy = rect.origin.y + rect.height * 0.5;
    let map = |p: Point| {
        let mut x = p.x;
        let mut y = p.y;
        if flip_h {
            x = 2.0 * cx - x;
        }
        if flip_v {
            y = 2.0 * cy - y;
        }
        if rot.abs() > f64::EPSILON {
            let rad = (rot as f32).to_radians();
            let dx = x - cx;
            let dy = y - cy;
            x = cx + dx * rad.cos() - dy * rad.sin();
            y = cy + dx * rad.sin() + dy * rad.cos();
        }
        Point { x, y }
    };
    for seg in segs {
        match seg {
            PathSeg::MoveTo(p) | PathSeg::LineTo(p) => *p = map(*p),
            PathSeg::CubicTo { c1, c2, to } => {
                *c1 = map(*c1);
                *c2 = map(*c2);
                *to = map(*to);
            }
            PathSeg::QuadTo { ctrl, to } => {
                *ctrl = map(*ctrl);
                *to = map(*to);
            }
            PathSeg::Close => {}
        }
    }
}

fn draw_arrowheads(
    cmds: &mut Vec<DrawCmd>,
    shape: &ShapeInfo,
    segs: &[PathSeg],
    color: Color,
    width: f32,
) {
    let points = flatten_points(segs);
    if points.len() < 2 {
        return;
    }
    if let Some(end) = &shape.stroke_tail_end
        && end.r#type != "none"
    {
        let tip = points[points.len() - 1];
        let prev = points[points.len() - 2];
        cmds.push(DrawCmd::FillPath {
            segs: arrow_triangle(prev, tip, width),
            color,
        });
    }
    if let Some(end) = &shape.stroke_head_end
        && end.r#type != "none"
    {
        let tip = points[0];
        let next = points[1];
        cmds.push(DrawCmd::FillPath {
            segs: arrow_triangle(next, tip, width),
            color,
        });
    }
}

fn arrow_triangle(from: Point, tip: Point, width: f32) -> Vec<PathSeg> {
    let dx = tip.x - from.x;
    let dy = tip.y - from.y;
    let len = (dx * dx + dy * dy).sqrt().max(0.001);
    let ux = dx / len;
    let uy = dy / len;
    let size = (width * 4.0).max(6.0);
    let bx = tip.x - ux * size;
    let by = tip.y - uy * size;
    let px = -uy * size * 0.5;
    let py = ux * size * 0.5;
    polygon(&[
        tip,
        Point {
            x: bx + px,
            y: by + py,
        },
        Point {
            x: bx - px,
            y: by - py,
        },
    ])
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

fn inset_rect(rect: Rect, text: &ShapeText) -> Rect {
    let l = emu_to_pt(text.l_ins);
    let t = emu_to_pt(text.t_ins);
    let r = emu_to_pt(text.r_ins);
    let b = emu_to_pt(text.b_ins);
    Rect::new(
        rect.origin.x + l,
        rect.origin.y + t,
        (rect.width - l - r).max(0.0),
        (rect.height - t - b).max(0.0),
    )
}

fn draw_shape_text(
    cmds: &mut Vec<DrawCmd>,
    text: &ShapeText,
    outer: Rect,
    inner: Rect,
    measurer: &dyn TextMeasurer,
) {
    let wrap = text.wrap != "none";
    let mut all_lines = Vec::new();
    for para in &text.paragraphs {
        let mut runs = Vec::new();
        for run in &para.runs {
            if let xlsx_model::ShapeTextRun::Text {
                text,
                bold,
                italic,
                size,
                color,
                font_face,
                ..
            } = run
            {
                runs.push(StyledRun {
                    text: text.clone(),
                    font: FontSpec {
                        family: font_face.clone().unwrap_or_else(|| "Calibri".to_string()),
                        size: if *size > 0.0 { *size as f32 } else { 11.0 },
                        bold: *bold,
                        italic: *italic,
                    },
                    color: parse_color(color.as_deref(), Color::BLACK),
                    underline: false,
                });
            }
        }
        all_lines.extend(wrap_runs(&runs, inner.width, wrap, measurer));
        let align = para.align.as_str();
        let _ = align;
    }
    fit_shape_lines(&mut all_lines, inner, outer);
    let align_h = text
        .paragraphs
        .first()
        .map(|p| p.align.as_str())
        .unwrap_or("l");
    let align_v = text.anchor.as_str();
    // Clip to the outline, not the inset: a last line that sits in the
    // bottom gutter is still inside the shape.
    cmds.push(DrawCmd::PushClip { rect: outer });
    emit_lines(cmds, &all_lines, inner, align_h, align_v, 0.0, measurer);
    cmds.push(DrawCmd::PopClip);
}

/// If wrapped lines would paint past the outline, tighten line height so the
/// block stays inside the shape.
fn fit_shape_lines(lines: &mut [crate::text::LaidOutLine], inner: Rect, outer: Rect) {
    if lines.is_empty() {
        return;
    }
    let total: f32 = lines.iter().map(|line| line.height).sum();
    let available = (outer.bottom() - inner.origin.y - 1.0).max(inner.height);
    if total <= available {
        return;
    }
    let scale = (available / total).clamp(0.75, 1.0);
    for line in lines {
        line.height = (line.height * scale).max(1.0);
    }
}

pub fn path_bounds(segs: &[PathSeg]) -> Option<Rect> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut consider = |p: Point| {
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
    if min_x.is_finite() {
        Some(Rect::new(min_x, min_y, max_x - min_x, max_y - min_y))
    } else {
        None
    }
}
