use std::path::PathBuf;

use miruoffice_core::{DrawCmd, PathSeg};
use pptx_model::{SlideElement, TextBody};

use super::{autofit_scale, layout_presentation};
use crate::geometry::emu_to_pt;
use crate::measure::ApproxMeasurer;

fn corpus(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../upstream-silurus/packages/pptx/public/corpus")
        .join(name)
}

fn parse(name: &str) -> pptx_model::Presentation {
    let path = corpus(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    pptx_parser::parse_pptx_model_native(&bytes).expect("parse pptx")
}

#[test]
fn slide_size_matches_widescreen_emu() {
    if !corpus("pptx-001-paragraph-levels.pptx").exists() {
        return;
    }
    let pres = parse("pptx-001-paragraph-levels.pptx");
    let list = layout_presentation(&pres, &ApproxMeasurer);
    assert_eq!(list.pages.len(), pres.slides.len().max(1));
    let page = &list.pages[0];
    assert!((page.width - emu_to_pt(pres.slide_width)).abs() < 0.05);
    assert!((page.height - emu_to_pt(pres.slide_height)).abs() < 0.05);
    // 12192000 x 6858000 EMU = 13.333" x 7.5" = 960 x 540 pt
    assert!((page.width - 960.0).abs() < 0.1, "width {}", page.width);
    assert!((page.height - 540.0).abs() < 0.1, "height {}", page.height);
}

#[test]
fn shape_transform_rotation_moves_path_points() {
    if !corpus("pptx-002-preset-shapes.pptx").exists() {
        return;
    }
    let mut pres = parse("pptx-002-preset-shapes.pptx");
    let slide = pres.slides.first_mut().expect("slide");
    let shape = filled_preset_mut(slide).expect("a filled preset shape");
    shape.rotation = 0.0;
    shape.flip_h = false;
    shape.flip_v = false;
    let upright = layout_presentation(&pres, &ApproxMeasurer);
    let upright_pts = path_points(&upright);

    let slide = pres.slides.first_mut().unwrap();
    let shape = filled_preset_mut(slide).unwrap();
    shape.rotation = 90.0;
    let rotated = layout_presentation(&pres, &ApproxMeasurer);
    let rotated_pts = path_points(&rotated);
    assert!(
        !upright_pts.is_empty() && !rotated_pts.is_empty(),
        "expected shape paths"
    );
    let moved = upright_pts
        .iter()
        .zip(rotated_pts.iter())
        .any(|(a, b)| (a.0 - b.0).abs() > 0.5 || (a.1 - b.1).abs() > 0.5);
    assert!(moved, "90° rotation should move path points");
}

#[test]
fn group_transform_places_children_in_group_frame() {
    if !corpus("pptx-007-group-connectors.pptx").exists() {
        return;
    }
    let pres = parse("pptx-007-group-connectors.pptx");
    let list = layout_presentation(&pres, &ApproxMeasurer);
    let page = &list.pages[0];
    // Group: off 457200, 1981200 EMU; child size halved by chExt twice as large.
    let group_x = emu_to_pt(457_200);
    let group_y = emu_to_pt(1_981_200);
    let mut found = false;
    for cmd in &page.commands {
        if let DrawCmd::FillPath { segs, .. } | DrawCmd::StrokePath { segs, .. } = cmd {
            if let Some((min_x, min_y, max_x, max_y)) = seg_bounds(segs) {
                if min_x + 1.0 >= group_x - 2.0
                    && min_y + 1.0 >= group_y - 2.0
                    && max_x <= group_x + emu_to_pt(5_562_600) + 4.0
                    && max_y <= group_y + emu_to_pt(1_371_600) + 4.0
                    && (max_x - min_x) > 20.0
                {
                    found = true;
                    break;
                }
            }
        }
    }
    assert!(
        found,
        "expected a grouped rectangle inside the flattened group frame"
    );
}

#[test]
fn text_autofit_shrinks_overflowing_norm_body() {
    if !corpus("pptx-001-paragraph-levels.pptx").exists() {
        return;
    }
    let mut pres = parse("pptx-001-paragraph-levels.pptx");
    let body = first_text_body(&mut pres).expect("text body");
    body.auto_fit = "norm".into();
    body.font_scale = None;
    body.shrink_on_overflow = true;
    for para in &mut body.paragraphs {
        for run in &mut para.runs {
            if let pptx_model::TextRun::Text(data) = run {
                data.font_size = Some(72.0);
                data.text = "overflow ".repeat(40);
            }
        }
    }
    let frame = miruoffice_core::Rect::new(0.0, 0.0, 200.0, 40.0);
    let scale = autofit_scale(body, frame, &ApproxMeasurer);
    assert!(
        scale < 0.99,
        "autofit should shrink overflowing text, got {scale}"
    );

    let list = layout_presentation(&pres, &ApproxMeasurer);
    let sizes: Vec<f32> = list.pages[0]
        .commands
        .iter()
        .filter_map(|c| match c {
            DrawCmd::Text(t) if t.text.contains("overflow") => Some(t.font_size),
            _ => None,
        })
        .collect();
    assert!(!sizes.is_empty(), "expected autofit text runs");
    assert!(
        sizes.iter().all(|s| *s < 72.0),
        "painted size should shrink: {sizes:?}"
    );
}

#[test]
fn bent_connector3_elbows_through_mid_width() {
    if !corpus("pptx-007-group-connectors.pptx").exists() {
        return;
    }
    let pres = parse("pptx-007-group-connectors.pptx");
    let list = layout_presentation(&pres, &ApproxMeasurer);
    let elbow = pres.slides[0].elements.iter().find_map(|el| match el {
        SlideElement::Shape(s) if s.geometry == "bentConnector3" => Some(s),
        _ => None,
    });
    let elbow = elbow.expect("bentConnector3");
    let x0 = emu_to_pt(elbow.x);
    let y0 = emu_to_pt(elbow.y);
    let x1 = emu_to_pt(elbow.x + elbow.width);
    let y1 = emu_to_pt(elbow.y + elbow.height);
    let mid_x = (x0 + x1) * 0.5;
    let mut found = false;
    for cmd in &list.pages[0].commands {
        let DrawCmd::StrokePath { segs, .. } = cmd else {
            continue;
        };
        let pts: Vec<(f32, f32)> = segs
            .iter()
            .filter_map(|s| match s {
                PathSeg::MoveTo(p) | PathSeg::LineTo(p) => Some((p.x, p.y)),
                _ => None,
            })
            .collect();
        if pts.len() >= 4
            && (pts[0].0 - x0).abs() < 1.5
            && (pts[0].1 - y0).abs() < 1.5
            && (pts[pts.len() - 1].0 - x1).abs() < 1.5
            && (pts[pts.len() - 1].1 - y1).abs() < 1.5
            && pts
                .iter()
                .any(|(x, y)| (x - mid_x).abs() < 1.5 && (y - y1).abs() < 1.5)
        {
            found = true;
            break;
        }
    }
    assert!(found, "bentConnector3 should run right, down, then right");
}

fn filled_preset_mut(slide: &mut pptx_model::Slide) -> Option<&mut pptx_model::ShapeElement> {
    slide.elements.iter_mut().find_map(|el| match el {
        SlideElement::Shape(s)
            if (s.geometry == "ellipse" || s.geometry == "rect")
                && matches!(s.fill, Some(pptx_model::Fill::Solid { .. }))
                && s.width > 0
                && s.height > 0
                && s.width != s.height =>
        {
            Some(s)
        }
        _ => None,
    })
}

fn first_text_body(pres: &mut pptx_model::Presentation) -> Option<&mut TextBody> {
    for slide in &mut pres.slides {
        for el in &mut slide.elements {
            if let SlideElement::Shape(shape) = el
                && let Some(body) = shape.text_body.as_mut()
                && body.paragraphs.iter().any(|p| {
                    p.runs.iter().any(|r| match r {
                        pptx_model::TextRun::Text(t) => !t.text.is_empty(),
                        _ => false,
                    })
                })
            {
                return Some(body);
            }
        }
    }
    None
}

fn path_points(list: &miruoffice_core::DisplayList) -> Vec<(f32, f32)> {
    let mut pts = Vec::new();
    for cmd in &list.pages[0].commands {
        let segs = match cmd {
            DrawCmd::FillPath { segs, .. } | DrawCmd::StrokePath { segs, .. } => segs,
            _ => continue,
        };
        for seg in segs {
            match seg {
                PathSeg::MoveTo(p) | PathSeg::LineTo(p) => pts.push((p.x, p.y)),
                PathSeg::CubicTo { to, .. } | PathSeg::QuadTo { to, .. } => pts.push((to.x, to.y)),
                PathSeg::Close => {}
            }
        }
    }
    pts
}

fn seg_bounds(segs: &[PathSeg]) -> Option<(f32, f32, f32, f32)> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for seg in segs {
        let p = match seg {
            PathSeg::MoveTo(p) | PathSeg::LineTo(p) => *p,
            PathSeg::CubicTo { to, .. } | PathSeg::QuadTo { to, .. } => *to,
            PathSeg::Close => continue,
        };
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }
    min_x.is_finite().then_some((min_x, min_y, max_x, max_y))
}

#[test]
fn ea_vert_columns_run_right_to_left() {
    let path = corpus("pptx-005-japanese-text.pptx");
    if !path.exists() {
        return;
    }
    let pres = parse("pptx-005-japanese-text.pptx");
    let list = layout_presentation(&pres, &ApproxMeasurer);
    let texts: Vec<_> = list.pages[0]
        .commands
        .iter()
        .filter_map(|c| match c {
            DrawCmd::Text(t) => Some(t),
            _ => None,
        })
        .collect();
    let vert: Vec<_> = texts
        .iter()
        .filter(|t| t.text.contains('縦') || t.text.contains('書') || t.origin.x > 700.0)
        .collect();
    assert!(
        !vert.is_empty(),
        "pptx-005 should paint the eaVert text box"
    );
    let rotated = texts.iter().any(|t| t.rotation_deg.abs() > 1.0);
    let punct = texts
        .iter()
        .any(|t| t.text.contains('︑') || t.text.contains('︒'));
    assert!(
        rotated || punct,
        "eaVert polish should rotate Latin or substitute vertical punctuation"
    );
    let first = texts
        .iter()
        .find(|t| t.text.contains('縦'))
        .expect("first eaVert paragraph");
    let second = texts
        .iter()
        .find(|t| t.text.contains('句') && t.origin.x > 600.0)
        .expect("second eaVert paragraph");
    assert!(
        second.origin.x < first.origin.x - 4.0,
        "eaVert paragraphs should occupy successive RTL columns: first_x={} second_x={}",
        first.origin.x,
        second.origin.x
    );
    let end = texts
        .iter()
        .find(|t| t.text.contains('む') && t.origin.x > 600.0)
        .expect("end of first eaVert paragraph");
    assert!(
        (end.origin.x - first.origin.x).abs() < 8.0,
        "pptx-005 first eaVert paragraph should fit in one column: start_x={} end_x={}",
        first.origin.x,
        end.origin.x
    );
}

#[test]
fn custom_geometry_arcto_quarter_ellipse_stays_in_field() {
    if !corpus("pptx-016-custom-geometry.pptx").exists() {
        return;
    }
    let pres = parse("pptx-016-custom-geometry.pptx");
    let list = layout_presentation(&pres, &ApproxMeasurer);
    let page = &list.pages[0];
    let mut cyan_bounds: Option<(f32, f32, f32, f32)> = None;
    for cmd in &page.commands {
        if let DrawCmd::FillPath { segs, color } = cmd
            && color.g > 150
            && color.b > 150
            && color.r < 80
        {
            let mut min_x = f32::MAX;
            let mut min_y = f32::MAX;
            let mut max_x = f32::MIN;
            let mut max_y = f32::MIN;
            for seg in segs {
                let pts: Vec<(f32, f32)> = match seg {
                    PathSeg::MoveTo(p) | PathSeg::LineTo(p) => vec![(p.x, p.y)],
                    PathSeg::CubicTo { to, .. } | PathSeg::QuadTo { to, .. } => {
                        vec![(to.x, to.y)]
                    }
                    PathSeg::Close => vec![],
                };
                for (x, y) in pts {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
            cyan_bounds = Some((min_x, min_y, max_x, max_y));
        }
    }
    let (min_x, min_y, max_x, max_y) = cyan_bounds.expect("cyan quarter ellipse");
    let w = max_x - min_x;
    let h = max_y - min_y;
    assert!(
        w > 40.0 && h > 40.0,
        "quarter ellipse should have visible size, got {w}x{h}"
    );
    assert!(
        w < 280.0 && h < 280.0,
        "arcTo must not explode into a slide-sized triangle, got {w}x{h}"
    );
    assert!(
        (w - h).abs() < 40.0,
        "quarter ellipse field should be roughly square, got {w}x{h}"
    );
}
