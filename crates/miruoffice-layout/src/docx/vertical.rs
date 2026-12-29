//! Vertical (`tbRl`) section layout: columns run right-to-left, glyphs top-to-bottom.

use docx_model::{BodyElement, DocParagraph, Document};
use miruoffice_core::{DisplayList, DocumentKind, Page};

use super::line::{ParaLayoutCtx, flatten_runs_for_vertical, style_font};
use crate::measure::TextMeasurer;
use crate::vertical::{
    VertCluster, cluster_advance, cluster_run, columns_rtl, is_vertical_direction, paint_cluster,
};

pub(crate) fn section_is_vertical(doc: &Document) -> bool {
    if is_vertical_direction(doc.section.text_direction.as_deref()) {
        return true;
    }
    doc.body.iter().any(|item| {
        matches!(
            item,
            BodyElement::SectionBreak {
                text_direction: Some(dir),
                ..
            } if is_vertical_direction(Some(dir.as_str()))
        )
    })
}

pub(crate) fn layout_vertical_document(doc: &Document, measurer: &dyn TextMeasurer) -> DisplayList {
    let page_w = nonzero(doc.section.page_width as f32, 595.3);
    let page_h = nonzero(doc.section.page_height as f32, 841.9);
    let margin_top = margin(doc.section.margin_top as f32);
    let margin_right = margin(doc.section.margin_right as f32);
    let margin_bottom = margin(doc.section.margin_bottom as f32);
    let margin_left = margin(doc.section.margin_left as f32);
    let content_top = margin_top;
    let content_bottom = page_h - margin_bottom;
    let content_left = margin_left;
    let content_right = page_w - margin_right;
    let rtl = columns_rtl(doc.section.text_direction.as_deref());

    let mut pages: Vec<Page> = vec![blank_page(doc, page_w, page_h)];
    let grid_pitch = doc
        .section
        .doc_grid_line_pitch
        .map(|p| p as f32)
        .filter(|p| *p > 1.0)
        .unwrap_or(0.0);
    // RTL columns grow left from the right margin; LTR grow right from the left.
    let mut cursor = if rtl { content_right } else { content_left };

    let mut dummy_seq = |_k: &str, _id: &str| String::new();

    for item in &doc.body {
        let BodyElement::Paragraph(p) = item else {
            continue;
        };
        let mut ctx = ParaLayoutCtx {
            measurer,
            content_left,
            content_width: (content_right - content_left).max(24.0),
            default_tab: 36.0,
            page_number: 1,
            page_count: 1,
            footnote_seq: &mut dummy_seq,
            wrap_boxes: &[],
            line_origin_y: content_top,
            margin_top,
            margin_left,
            margin_right,
            margin_bottom,
            page_width: page_w,
            page_height: page_h,
        };
        let clusters = paragraph_clusters(p, &mut ctx);
        if clusters.is_empty() {
            continue;
        }
        let col_w = clusters
            .iter()
            .map(|c| c.font.size * 1.25)
            .fold(grid_pitch.max(12.0), f32::max);
        let mut x = if rtl { cursor - col_w } else { cursor };
        let mut y = content_top + p.space_before as f32;
        for cluster in &clusters {
            let adv = cluster_advance(cluster, measurer);
            if y + adv > content_bottom + 0.5 && y > content_top + 0.5 {
                if rtl {
                    cursor -= col_w;
                    x = cursor - col_w;
                } else {
                    cursor += col_w;
                    x = cursor;
                }
                y = content_top;
                let overflow = if rtl {
                    x < content_left - 0.5
                } else {
                    x + col_w > content_right + 0.5
                };
                if overflow {
                    pages.push(blank_page(doc, page_w, page_h));
                    cursor = if rtl { content_right } else { content_left };
                    x = if rtl { cursor - col_w } else { cursor };
                }
            }
            if let Some(page) = pages.last_mut() {
                paint_cluster(&mut page.commands, cluster, x, y, col_w, measurer);
            }
            y += adv;
        }
        // Word starts a new vertical line for the next paragraph.
        if rtl {
            cursor -= col_w;
        } else {
            cursor += col_w;
        }
        let overflow = if rtl {
            cursor < content_left - 0.5
        } else {
            cursor > content_right + 0.5
        };
        if overflow {
            pages.push(blank_page(doc, page_w, page_h));
            cursor = if rtl { content_right } else { content_left };
        }
    }

    if pages.last().is_some_and(|p| p.commands.is_empty()) && pages.len() > 1 {
        pages.pop();
    }

    DisplayList {
        kind: DocumentKind::Word,
        pages,
    }
}

fn paragraph_clusters(p: &DocParagraph, ctx: &mut ParaLayoutCtx<'_>) -> Vec<VertCluster> {
    let inlines = flatten_runs_for_vertical(p, ctx);
    let mut clusters = Vec::new();
    for inline in inlines {
        match inline {
            super::line::InlineVert::Text {
                text,
                style,
                tate_chu_yoko,
            } => {
                let font = style_font(&style, &text);
                clusters.extend(cluster_run(
                    &text,
                    &font,
                    style.color,
                    style.underline,
                    tate_chu_yoko,
                    true,
                ));
            }
            super::line::InlineVert::Break => {}
        }
    }
    clusters
}

fn blank_page(doc: &Document, width: f32, height: f32) -> Page {
    Page {
        width,
        height,
        commands: super::page_background_cmds(doc, width, height),
    }
}

fn nonzero(v: f32, fallback: f32) -> f32 {
    if v > 1.0 { v } else { fallback }
}

fn margin(v: f32) -> f32 {
    if v > 0.0 { v } else { 72.0 }
}
