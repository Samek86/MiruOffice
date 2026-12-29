use std::path::PathBuf;

use docx_model::{
    BodyElement, CellElement, DocParagraph, DocRun, DocTable, DocTableCell, DocTableRow, Document,
    NumberingInfo, SectionProps, TabStop, TextRun,
};
use miruoffice_core::DrawCmd;

use super::layout_document;
use crate::measure::ApproxMeasurer;

fn section() -> SectionProps {
    SectionProps {
        page_width: 612.0,
        page_height: 792.0,
        margin_top: 72.0,
        margin_right: 72.0,
        margin_bottom: 72.0,
        margin_left: 72.0,
        header_distance: 36.0,
        footer_distance: 36.0,
        ..SectionProps::default()
    }
}

fn run(text: &str) -> DocRun {
    DocRun::Text(Box::new(TextRun {
        text: text.into(),
        font_size: 12.0,
        font_family: Some("Calibri".into()),
        ..TextRun::default()
    }))
}

fn para(text: &str) -> DocParagraph {
    DocParagraph {
        alignment: "left".into(),
        widow_control: true,
        runs: vec![run(text)],
        default_font_size: Some(12.0),
        default_font_family: Some("Calibri".into()),
        ..DocParagraph::default()
    }
}

fn doc_with(body: Vec<BodyElement>) -> Document {
    Document {
        section: section(),
        body,
        ..Document::default()
    }
}

fn text_cmds(list: &miruoffice_core::DisplayList) -> Vec<(String, f32, f32)> {
    list.pages
        .iter()
        .flat_map(|p| p.commands.iter())
        .filter_map(|c| match c {
            DrawCmd::Text(t) => Some((t.text.clone(), t.origin.x, t.origin.y)),
            _ => None,
        })
        .collect()
}

fn find_text<'a>(texts: &'a [(String, f32, f32)], needle: &str) -> Option<&'a (String, f32, f32)> {
    texts.iter().find(|t| t.0.contains(needle))
}

#[test]
fn line_break_wraps_long_paragraph() {
    let long =
        "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen";
    let doc = doc_with(vec![BodyElement::Paragraph(Box::new(para(long)))]);
    let list = layout_document(&doc, &ApproxMeasurer);
    let texts = text_cmds(&list);
    assert!(
        texts.len() >= 2,
        "expected the long paragraph to wrap, got {texts:?}"
    );
    let ys: Vec<f32> = texts.iter().map(|t| t.2).collect();
    assert!(
        ys.windows(2).any(|w| (w[1] - w[0]).abs() > 4.0),
        "wrapped lines should sit on different baselines: {ys:?}"
    );
}

#[test]
fn justify_spreads_words_on_a_full_line() {
    let mut p = para("alpha beta gamma delta epsilon zeta eta theta iota kappa");
    p.alignment = "both".into();
    let doc = doc_with(vec![BodyElement::Paragraph(Box::new(p))]);
    let list = layout_document(&doc, &ApproxMeasurer);
    let texts = text_cmds(&list);
    assert!(!texts.is_empty());
    // A justified first line should push later words farther right than a
    // packed left-aligned line of the same text.
    let mut left = para("alpha beta gamma delta epsilon zeta eta theta iota kappa");
    left.alignment = "left".into();
    let left_list = layout_document(
        &doc_with(vec![BodyElement::Paragraph(Box::new(left))]),
        &ApproxMeasurer,
    );
    let just_max = texts.iter().map(|t| t.1).fold(0.0_f32, f32::max);
    let left_max = text_cmds(&left_list)
        .iter()
        .map(|t| t.1)
        .fold(0.0_f32, f32::max);
    assert!(
        just_max + 0.5 >= left_max,
        "justify should not shrink the line (just {just_max}, left {left_max})"
    );
}

#[test]
fn table_merge_grid_span_widens_cell() {
    let cell = |text: &str, span: u32| DocTableCell {
        content: vec![CellElement::Paragraph(Box::new(para(text)))],
        col_span: span,
        v_align: "top".into(),
        ..DocTableCell::default()
    };
    let table = DocTable {
        col_widths: vec![100.0, 100.0, 100.0],
        rows: vec![
            DocTableRow {
                cells: vec![cell("merged", 2), cell("c", 1)],
                row_height_rule: "auto".into(),
                ..DocTableRow::default()
            },
            DocTableRow {
                cells: vec![cell("a", 1), cell("b", 1), cell("c2", 1)],
                row_height_rule: "auto".into(),
                ..DocTableRow::default()
            },
        ],
        cell_margin_left: 4.0,
        cell_margin_right: 4.0,
        cell_margin_top: 2.0,
        cell_margin_bottom: 2.0,
        jc: "left".into(),
        ..DocTable::default()
    };
    let doc = doc_with(vec![BodyElement::Table(Box::new(table))]);
    let list = layout_document(&doc, &ApproxMeasurer);
    let texts = text_cmds(&list);
    let merged = texts
        .iter()
        .find(|t| t.0.contains("merged"))
        .expect("merged");
    let c = texts.iter().find(|t| t.0 == "c").expect("c");
    assert!(
        c.1 > merged.1 + 150.0,
        "gridSpan=2 cell should occupy two columns; merged x={}, c x={}",
        merged.1,
        c.1
    );
}

#[test]
fn pagination_splits_long_paragraph_across_pages() {
    let mut body = Vec::new();
    for i in 0..80 {
        body.push(BodyElement::Paragraph(Box::new(para(&format!(
            "Paragraph {i} with enough text to occupy a line on the page."
        )))));
    }
    let doc = doc_with(body);
    let list = layout_document(&doc, &ApproxMeasurer);
    assert!(
        list.pages.len() >= 2,
        "80 paragraphs should paginate, got {} pages",
        list.pages.len()
    );
    assert_eq!(list.pages[0].width, 612.0);
    assert_eq!(list.pages[0].height, 792.0);
}

#[test]
fn list_numbering_emits_resolved_marker() {
    let mut p = para("Item text");
    p.indent_left = 36.0;
    p.indent_first = -18.0;
    p.numbering = Some(Box::new(NumberingInfo {
        num_id: 1,
        level: 0,
        format: "decimal".into(),
        text: "1.".into(),
        indent_left: 36.0,
        tab: 36.0,
        suff: "tab".into(),
        jc: "left".into(),
        font_family: None,
        font_family_east_asia: None,
        font_facts: None,
        color: None,
        color_auto: false,
        pic_bullet_image_path: None,
        pic_bullet_mime_type: None,
        pic_bullet_width_pt: None,
        pic_bullet_height_pt: None,
        pic_bullet_transform: None,
        abstract_num_id: None,
        reference_numbers: Vec::new(),
    }));
    let doc = doc_with(vec![BodyElement::Paragraph(Box::new(p))]);
    let list = layout_document(&doc, &ApproxMeasurer);
    let texts = text_cmds(&list);
    assert!(
        texts.iter().any(|t| t.0.contains('1')),
        "numbered list should paint the marker, got {texts:?}"
    );
    assert!(texts.iter().any(|t| t.0.contains("Item")));
}

#[test]
fn cjk_and_kinsoku_keep_closing_punct_off_line_start() {
    let doc = doc_with(vec![BodyElement::Paragraph(Box::new(para(
        "日本語の文章です。これは禁則の確認です。",
    )))]);
    let list = layout_document(&doc, &ApproxMeasurer);
    let texts = text_cmds(&list);
    assert!(!texts.is_empty());
    let mut by_line: Vec<(i32, f32, String)> = Vec::new();
    for (text, x, y) in &texts {
        let key = (*y * 10.0).round() as i32;
        if let Some(slot) = by_line.iter_mut().find(|s| s.0 == key) {
            if *x < slot.1 {
                slot.1 = *x;
                slot.2 = text.clone();
            }
        } else {
            by_line.push((key, *x, text.clone()));
        }
    }
    for (_, _, text) in &by_line {
        let first = text.chars().next().unwrap_or(' ');
        assert_ne!(
            first, '。',
            "closing punctuation started a line: {by_line:?}"
        );
    }
}

#[test]
fn right_tab_places_following_text_at_the_stop() {
    let mut p = para("Left");
    p.runs.push(DocRun::Text(Box::new(TextRun {
        text: "\tRight".into(),
        font_size: 12.0,
        font_family: Some("Calibri".into()),
        ..TextRun::default()
    })));
    p.tab_stops.push(TabStop {
        pos: 200.0,
        alignment: "right".into(),
        leader: "none".into(),
    });
    let doc = doc_with(vec![BodyElement::Paragraph(Box::new(p))]);
    let list = layout_document(&doc, &ApproxMeasurer);
    let texts = text_cmds(&list);
    let right = texts.iter().find(|t| t.0.contains("Right")).expect("Right");
    // Content left is 72; a right tab at 200 pt should push "Right" well past
    // a left-tab placement at the same stop.
    assert!(
        right.1 > 72.0 + 120.0,
        "right tab should shift following text toward the stop, x={}",
        right.1
    );
}

#[test]
fn table_right_align_moves_cell_text() {
    let mut right = para("99");
    right.alignment = "right".into();
    let cell = |p: DocParagraph| DocTableCell {
        content: vec![CellElement::Paragraph(Box::new(p))],
        col_span: 1,
        v_align: "top".into(),
        ..DocTableCell::default()
    };
    let table = DocTable {
        col_widths: vec![120.0, 120.0],
        rows: vec![DocTableRow {
            cells: vec![cell(para("99")), cell(right)],
            row_height_rule: "auto".into(),
            ..DocTableRow::default()
        }],
        cell_margin_left: 4.0,
        cell_margin_right: 4.0,
        jc: "left".into(),
        ..DocTable::default()
    };
    let doc = doc_with(vec![BodyElement::Table(Box::new(table))]);
    let list = layout_document(&doc, &ApproxMeasurer);
    let texts = text_cmds(&list);
    let xs: Vec<f32> = texts
        .iter()
        .filter(|t| t.0.contains("99"))
        .map(|t| t.1)
        .collect();
    assert_eq!(xs.len(), 2, "expected two 99 cells, got {texts:?}");
    assert!(
        xs[1] > xs[0] + 40.0,
        "right-aligned cell text should sit farther right: {xs:?}"
    );
}

#[test]
fn continuous_section_break_stays_on_the_same_page() {
    let doc = Document {
        section: SectionProps {
            section_start: Some("continuous".into()),
            ..section()
        },
        body: vec![
            BodyElement::Paragraph(Box::new(para("before"))),
            BodyElement::SectionBreak {
                kind: "nextPage".into(),
                columns: None,
                headers: Box::new(docx_model::HeadersFooters::default()),
                footers: Box::new(docx_model::HeadersFooters::default()),
                title_page: false,
                geom: None,
                page_num_type: None,
                text_direction: None,
                section_placement: Box::new(docx_model::SectionPlacementWire {
                    section_id: "s0".into(),
                    origin: 0,
                    section_bidi: false,
                    v_align: None,
                    line_numbering: None,
                    doc_grid_type: None,
                    doc_grid_line_pitch: None,
                    doc_grid_char_space: None,
                    gutter_pt: None,
                    rtl_gutter: None,
                    section_flow: None,
                    page_borders_authored: None,
                    page_borders: None,
                    page_geometry: None,
                    page_orient: None,
                    ending_mark_alone: false,
                }),
                break_line: None,
            },
            BodyElement::Paragraph(Box::new(para("after"))),
        ],
        ..Document::default()
    };
    let list = layout_document(&doc, &ApproxMeasurer);
    assert_eq!(
        list.pages.len(),
        1,
        "continuous start of the next section must not page-break"
    );
}

#[test]
fn two_column_flow_and_column_break() {
    let long = "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima mike november oscar papa quebec romeo sierra tango uniform victor whiskey xray yankee zulu ".repeat(8);
    let mut doc = doc_with(vec![
        BodyElement::Paragraph(Box::new(para("left note"))),
        BodyElement::ColumnBreak { leading_line: None },
        BodyElement::Paragraph(Box::new(para(&long))),
    ]);
    doc.section.columns = Some(docx_model::ColumnsSpec {
        count: 2,
        space_pt: 18.0,
        equal_width: true,
        sep: true,
        cols: Vec::new(),
    });
    let list = layout_document(&doc, &ApproxMeasurer);
    let texts = text_cmds(&list);
    let left = texts
        .iter()
        .find(|t| t.0.contains("left"))
        .map(|t| t.1)
        .expect("left note");
    let right = texts
        .iter()
        .filter(|t| t.0.contains("alpha") || t.0.contains("zulu"))
        .map(|t| t.1)
        .fold(0.0_f32, f32::max);
    assert!(
        right > left + 80.0,
        "column break should move text into the second column: left={left} right={right}"
    );
    let seps = list.pages[0]
        .commands
        .iter()
        .filter(|c| matches!(c, DrawCmd::Line { .. }))
        .count();
    assert!(seps >= 1, "separator line should be drawn, got {seps}");
}

#[test]
fn vertical_columns_advance_right_to_left() {
    let mut first = para("あいうえおかきくけこさしすせそたちつてとなにぬねの");
    first.default_font_size = Some(12.0);
    let mut second = para("はひふへほまみむめもやゆよらりるれろわをん");
    second.default_font_size = Some(12.0);
    let doc = Document {
        section: SectionProps {
            text_direction: Some("tbRl".into()),
            page_width: 400.0,
            page_height: 220.0,
            margin_top: 20.0,
            margin_right: 20.0,
            margin_bottom: 20.0,
            margin_left: 20.0,
            ..section()
        },
        body: vec![
            BodyElement::Paragraph(Box::new(first)),
            BodyElement::Paragraph(Box::new(second)),
        ],
        ..Document::default()
    };
    let list = layout_document(&doc, &ApproxMeasurer);
    let texts = text_cmds(&list);
    let first_x = texts
        .iter()
        .find(|t| t.0.contains('あ'))
        .map(|t| t.1)
        .expect("first paragraph glyph");
    let second_x = texts
        .iter()
        .find(|t| t.0.contains('は'))
        .map(|t| t.1)
        .expect("second paragraph glyph");
    assert!(
        second_x < first_x - 4.0,
        "tbRl columns should advance right-to-left: first_x={first_x} second_x={second_x} texts={texts:?}"
    );
}

#[test]
fn tate_chu_yoko_keeps_short_digits_horizontal() {
    let p = DocParagraph {
        alignment: "left".into(),
        widow_control: true,
        runs: vec![
            run("令和"),
            DocRun::Text(Box::new(TextRun {
                text: "12".into(),
                font_size: 12.0,
                font_family: Some("Calibri".into()),
                east_asian_vert: Some(true),
                ..TextRun::default()
            })),
            run("月"),
        ],
        default_font_size: Some(12.0),
        default_font_family: Some("Calibri".into()),
        ..DocParagraph::default()
    };
    let doc = Document {
        section: SectionProps {
            text_direction: Some("tbRl".into()),
            ..section()
        },
        body: vec![BodyElement::Paragraph(Box::new(p))],
        ..Document::default()
    };
    let list = layout_document(&doc, &ApproxMeasurer);
    let texts = text_cmds(&list);
    let twelve = texts
        .iter()
        .find(|t| t.0 == "12")
        .expect("tate-chu-yoko should emit the digit pair as one run");
    let rei = texts.iter().find(|t| t.0 == "令").expect("令");
    let wa = texts.iter().find(|t| t.0 == "和").expect("和");
    assert!(
        (twelve.2 - rei.2).abs() > 4.0 || (twelve.1 - rei.1).abs() < 8.0,
        "12 should occupy one vertical cell, not two stacked digits: {texts:?}"
    );
    assert!(
        wa.2 > rei.2 + 4.0,
        "upright kana should stack downward: {texts:?}"
    );
    assert!(
        texts.iter().all(|t| t.0 != "1" && t.0 != "2"),
        "digits must not be split when eastAsianLayout vert is set: {texts:?}"
    );
}

#[test]
fn square_wrap_shortens_lines_beside_anchor() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../upstream-silurus/packages/docx/public/corpus/docx-010-pictures.docx");
    if !path.exists() {
        return;
    }
    let bytes = std::fs::read(&path).expect("read docx-010");
    let doc = docx_parser::parse_docx_model_native(&bytes).expect("parse docx-010");
    let list = layout_document(&doc, &ApproxMeasurer);
    let page = &list.pages[0];
    let images: Vec<_> = page
        .commands
        .iter()
        .filter_map(|c| match c {
            DrawCmd::ImagePath { rect, .. } => Some(*rect),
            _ => None,
        })
        .collect();
    assert!(
        !images.is_empty(),
        "docx-010 should paint anchored/inline pictures"
    );
    let wrap_pic = images
        .iter()
        .max_by(|a, b| a.origin.x.partial_cmp(&b.origin.x).unwrap())
        .copied()
        .expect("picture");
    let overlapping: Vec<_> = page
        .commands
        .iter()
        .filter_map(|c| match c {
            DrawCmd::Text(t)
                if t.origin.y > wrap_pic.origin.y
                    && t.origin.y < wrap_pic.origin.y + wrap_pic.height
                    && t.origin.x < wrap_pic.origin.x =>
            {
                Some(t)
            }
            _ => None,
        })
        .collect();
    assert!(
        !overlapping.is_empty(),
        "expected body text beside the square-wrapped picture"
    );
    let max_right = overlapping
        .iter()
        .map(|t| t.origin.x + t.font_size * t.text.chars().count() as f32 * 0.55)
        .fold(0.0_f32, f32::max);
    assert!(
        max_right <= wrap_pic.origin.x + 2.0,
        "wrapped lines should stop before the picture: text_right={max_right} pic_left={}",
        wrap_pic.origin.x
    );
    let below: Vec<_> = page
        .commands
        .iter()
        .filter_map(|c| match c {
            DrawCmd::Text(t) if t.origin.y > wrap_pic.origin.y + wrap_pic.height + 8.0 => Some(t),
            _ => None,
        })
        .collect();
    if let Some(wide) = below.iter().max_by(|a, b| {
        let wa = a.font_size * a.text.chars().count() as f32;
        let wb = b.font_size * b.text.chars().count() as f32;
        wa.partial_cmp(&wb).unwrap()
    }) {
        let wide_right = wide.origin.x + wide.font_size * wide.text.chars().count() as f32 * 0.5;
        assert!(
            wide_right > max_right - 4.0 || wide.origin.x + 40.0 > wrap_pic.origin.x,
            "lines below the picture should be free to use the full measure"
        );
    }
}

#[test]
fn page_background_theme_tint_paints_cyan() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "../../upstream-silurus/packages/docx/public/corpus/docx-091-background-theme-tint.docx",
    );
    if !path.exists() {
        return;
    }
    let bytes = std::fs::read(&path).expect("read docx-091");
    let doc = docx_parser::parse_docx_model_native(&bytes).expect("parse docx-091");
    assert!(
        doc.page_background.is_some(),
        "docx-091 should carry a page background"
    );
    let list = layout_document(&doc, &ApproxMeasurer);
    let fill = list.pages[0].commands.iter().find_map(|c| match c {
        DrawCmd::FillRect { color, .. } => Some(*color),
        _ => None,
    });
    let color = fill.expect("page fill");
    assert!(
        color.g > 180 && color.b > 180 && color.r < 180,
        "theme accent background should be cyan, got {color:?}"
    );
}

#[test]
fn header_footer_page_bands_are_painted() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "../../upstream-silurus/packages/docx/public/corpus/docx-047-background-pictures.docx",
    );
    if !path.exists() {
        return;
    }
    let bytes = std::fs::read(&path).expect("read docx-047");
    let doc = docx_parser::parse_docx_model_native(&bytes).expect("parse docx-047");
    let list = layout_document(&doc, &ApproxMeasurer);
    let page = &list.pages[0];
    let bands: Vec<_> = page
        .commands
        .iter()
        .filter_map(|c| match c {
            DrawCmd::ImagePath { rect, path } if path.contains("image1.png") => Some(*rect),
            _ => None,
        })
        .collect();
    assert!(
        bands.iter().any(|r| r.origin.y < 1.0 && r.height > 20.0),
        "header band should sit on the page top, got {bands:?}"
    );
    assert!(
        bands
            .iter()
            .any(|r| r.origin.y + r.height > page.height - 1.0 && r.height > 20.0),
        "footer band should sit on the page bottom, got {bands:?}"
    );
}

#[test]
fn vml_page_gradient_repeats_down_the_page() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "../../upstream-silurus/packages/docx/public/corpus/docx-092-background-vml-gradient.docx",
    );
    if !path.exists() {
        return;
    }
    let bytes = std::fs::read(&path).expect("read docx-092");
    let doc = docx_parser::parse_docx_model_native(&bytes).expect("parse docx-092");
    let list = layout_document(&doc, &ApproxMeasurer);
    let fills: Vec<_> = list.pages[0]
        .commands
        .iter()
        .filter_map(|c| match c {
            DrawCmd::FillRect { rect, color } if rect.width > 500.0 && rect.height < 4.0 => {
                Some((rect.origin.y, *color))
            }
            _ => None,
        })
        .collect();
    assert!(
        fills.len() > 40,
        "tiled page gradient should emit many bands, got {}",
        fills.len()
    );
    let cyan = |c: miruoffice_core::Color| c.g > 180 && c.b > 180 && c.r < 80;
    let pale = |c: miruoffice_core::Color| c.r > 230 && c.g > 230 && c.b > 230;
    let mut cyan_runs = 0;
    let mut pale_runs = 0;
    let mut prev_cyan = false;
    let mut prev_pale = false;
    for (_, color) in &fills {
        let is_cyan = cyan(*color);
        let is_pale = pale(*color);
        if is_cyan && !prev_cyan {
            cyan_runs += 1;
        }
        if is_pale && !prev_pale {
            pale_runs += 1;
        }
        prev_cyan = is_cyan;
        prev_pale = is_pale;
    }
    assert!(
        cyan_runs >= 4 && pale_runs >= 4,
        "Word repeats the VML page brush; cyan_runs={cyan_runs} pale_runs={pale_runs}"
    );
}

fn corpus_docx(name: &str) -> Option<Document> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../upstream-silurus/packages/docx/public/corpus")
        .join(name);
    if !path.exists() {
        return None;
    }
    let bytes = std::fs::read(&path).expect("read corpus");
    Some(docx_parser::parse_docx_model_native(&bytes).expect("parse corpus"))
}

#[test]
fn nested_table_inner_cells_stay_inside_host() {
    let Some(doc) = corpus_docx("docx-021-table-layout.docx") else {
        return;
    };
    let list = layout_document(&doc, &ApproxMeasurer);
    let texts = text_cmds(&list);
    let inners: Vec<_> = texts.iter().filter(|t| t.0 == "Inner").collect();
    assert!(inners.len() >= 2, "nested table should paint Inner labels");
    let host = find_text(&texts, "holds").expect("host cell");
    assert!(
        inners[0].1 > host.1 + 40.0,
        "Inner should sit to the right of the host text, inner={} host={}",
        inners[0].1,
        host.1
    );
    assert!(
        inners[1].1 > inners[0].1,
        "second Inner cell should follow the first, got {} then {}",
        inners[0].1,
        inners[1].1
    );
}

#[test]
fn cell_spacing_separates_adjacent_cells() {
    let Some(doc) = corpus_docx("docx-065-cell-spacing.docx") else {
        return;
    };
    let list = layout_document(&doc, &ApproxMeasurer);
    let texts = text_cmds(&list);
    let cells: Vec<_> = texts
        .iter()
        .filter(|t| t.0 == "cell" && (t.2 - 199.5).abs() < 1.0)
        .collect();
    assert!(
        cells.len() >= 2,
        "A row should paint two cells, got {texts:?}"
    );
    assert!(
        cells[1].1 - cells[0].1 > 40.0,
        "tblCellSpacing should leave a gap between A cells, dx={}",
        cells[1].1 - cells[0].1
    );
}

#[test]
fn compound_paragraph_borders_paint_double_rules() {
    let Some(doc) = corpus_docx("docx-082-compound-borders.docx") else {
        return;
    };
    let list = layout_document(&doc, &ApproxMeasurer);
    let lines = list.pages[0]
        .commands
        .iter()
        .filter(|c| matches!(c, DrawCmd::Line { .. }))
        .count();
    assert!(
        lines >= 24,
        "double/triple paragraph borders should emit many rules, got {lines}"
    );
    let texts = text_cmds(&list);
    let first = texts
        .iter()
        .find(|t| t.0 == "first" && (t.2 - 203.0).abs() < 1.0)
        .expect("first double paragraph");
    let second = texts
        .iter()
        .find(|t| t.0 == "second" && t.2 > first.2 && t.2 < first.2 + 40.0)
        .expect("second double paragraph");
    assert!(
        second.2 > first.2 + 8.0,
        "compound border paragraphs should not overlap, y {} then {}",
        first.2,
        second.2
    );
}

#[test]
fn dump_delta2_docx_layout() {
    if let Some(doc) = corpus_docx("docx-043-floating-placement.docx") {
        for (i, item) in doc.body.iter().enumerate() {
            if let BodyElement::Paragraph(p) = item {
                for run in &p.runs {
                    if let DocRun::Shape(s) = run {
                        eprintln!(
                            "043 shape i={i} y={} ypara={} yrel={:?} x={} xrel={:?} wrap={:?} h={}",
                            s.anchor_y_pt,
                            s.anchor_y_from_para,
                            s.anchor_y_relative_from,
                            s.anchor_x_pt,
                            s.anchor_x_relative_from,
                            s.wrap_mode,
                            s.height_pt
                        );
                    }
                }
            }
        }
    }
    for name in [
        "docx-049-frames-floating-table.docx",
        "docx-062-anchor-line-cycle.docx",
        "docx-043-floating-placement.docx",
        "docx-082-compound-borders.docx",
        "docx-040-border-conflicts.docx",
    ] {
        let Some(doc) = corpus_docx(name) else {
            continue;
        };
        let list = layout_document(&doc, &ApproxMeasurer);
        eprintln!("=== {name} pages={} ===", list.pages.len());
        let pages_to_dump = if name.contains("062") || name.contains("049") {
            2
        } else {
            1
        };
        for (pi, page) in list.pages.iter().enumerate().take(pages_to_dump) {
            for c in &page.commands {
                match c {
                    DrawCmd::Text(t) => {
                        eprintln!("p{} {:.1},{:.1} {}", pi + 1, t.origin.x, t.origin.y, t.text);
                    }
                    DrawCmd::FillRect { rect, color } => {
                        eprintln!(
                            "R{} {:.1},{:.1} {:.1}x{:.1} {:?}",
                            pi + 1,
                            rect.origin.x,
                            rect.origin.y,
                            rect.width,
                            rect.height,
                            color
                        );
                    }
                    _ => {}
                }
            }
        }
    }
}

#[test]
fn frames_wrap_body_text_beside_left_frame() {
    let Some(doc) = corpus_docx("docx-049-frames-floating-table.docx") else {
        return;
    };
    let list = layout_document(&doc, &ApproxMeasurer);
    let texts = text_cmds(&list);
    let f1 = find_text(&texts, "F1").expect("F1");
    let beside = texts
        .iter()
        .find(|t| t.0 == "Ordinary" && t.1 > 200.0)
        .expect("wrap paragraph beside F1");
    assert!(
        beside.1 > f1.1 + 20.0,
        "body text should wrap to the right of F1, f1.x={} text.x={}",
        f1.1,
        beside.1
    );
    let f3 = find_text(&texts, "F3").expect("F3");
    let after_f3 = texts
        .iter()
        .find(|t| t.0 == "Ordinary" && t.2 > f3.2 + 8.0)
        .expect("paragraph after F3");
    assert!(
        after_f3.2 > f3.2 + 8.0 && after_f3.1 < f3.1,
        "notBeside should keep following text from running beside F3, f3=({}, {}) after=({}, {})",
        f3.1,
        f3.2,
        after_f3.1,
        after_f3.2
    );
}

#[test]
fn top_and_bottom_picture_keeps_page1_paragraphs() {
    let Some(doc) = corpus_docx("docx-062-anchor-line-cycle.docx") else {
        return;
    };
    let list = layout_document(&doc, &ApproxMeasurer);
    let texts = text_cmds(&list);
    assert!(
        texts.iter().any(|t| t.0.starts_with("P000")),
        "P000 should stay on page 1, got {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.0.starts_with("P009")),
        "P009 should stay on page 1 below the 300 pt picture, got {texts:?}"
    );
    let p000 = texts.iter().find(|t| t.0.starts_with("P000")).unwrap();
    assert!(
        p000.2 > 300.0,
        "P000 should sit below the 300 pt top-and-bottom picture, y={}",
        p000.2
    );
}

#[test]
fn floating_table_clears_page_anchored_frame() {
    let Some(doc) = corpus_docx("docx-049-frames-floating-table.docx") else {
        return;
    };
    let list = layout_document(&doc, &ApproxMeasurer);
    let page0: Vec<_> = list.pages[0]
        .commands
        .iter()
        .filter_map(|c| match c {
            DrawCmd::Text(t) => Some((t.text.clone(), t.origin.x, t.origin.y)),
            _ => None,
        })
        .collect();
    let row16 = page0
        .iter()
        .find(|t| t.0 == "116-0006")
        .expect("row 16 should stay on page 1");
    let f4 = page0
        .iter()
        .find(|t| t.0 == "F4" && t.1 > 100.0)
        .expect("F4 frame text");
    assert!(
        row16.2 + 8.0 < f4.2,
        "floating table row 16 should sit above the page-anchored F4 frame, row16.y={} f4.y={}",
        row16.2,
        f4.2
    );
    let after_f3 = page0
        .iter()
        .find(|t| t.0 == "Ordinary" && t.2 > 300.0)
        .expect("paragraph after F3");
    let row1 = page0.iter().find(|t| t.0 == "101-0001").expect("row 1");
    assert!(
        after_f3.2 + 4.0 < row1.2,
        "F3 story should stay above the floating table, after_f3.y={} row1.y={}",
        after_f3.2,
        row1.2
    );
    assert!(
        row1.2 < after_f3.2 + 36.0,
        "floating table should start just after the F3 story, not below a frame-height gap, after_f3.y={} row1.y={}",
        after_f3.2,
        row1.2
    );
    assert!(
        page0.iter().any(|t| t.0 == "B" && t.2 > 700.0),
        "B heading should stay on page 1 under the floating table, texts={:?}",
        page0
            .iter()
            .filter(|t| t.2 > 680.0)
            .take(16)
            .collect::<Vec<_>>()
    );
    let f4_fill = list.pages[0].commands.iter().find_map(|c| match c {
        DrawCmd::FillRect { rect, color }
            if color.g > 150 && color.b > 150 && rect.origin.y > 600.0 =>
        {
            Some(*rect)
        }
        _ => None,
    });
    let f4_fill = f4_fill.expect("F4 cyan frame");
    let left = page0
        .iter()
        .find(|t| t.0 == "The" && (t.2 - f4.2).abs() < 16.0)
        .expect("F4 paragraph should start on the left of the centred frame");
    let right = page0
        .iter()
        .find(|t| t.0 == "anchors" && t.1 > f4_fill.origin.x + f4_fill.width - 4.0)
        .expect("F4 paragraph should continue on the right of the centred frame");
    assert!(
        left.1 + 8.0 < f4_fill.origin.x,
        "left wrap should stay left of F4, text.x={} frame.x={}",
        left.1,
        f4_fill.origin.x
    );
    assert!(
        (left.2 - right.2).abs() < 4.0,
        "both-sides wrap should keep left and right on the same line, left.y={} right.y={}",
        left.2,
        right.2
    );
    assert!(
        list.pages.len() >= 2,
        "docx-049 should continue onto page 2"
    );
    let page1: Vec<_> = list.pages[1]
        .commands
        .iter()
        .filter_map(|c| match c {
            DrawCmd::Text(t) => Some((t.text.clone(), t.origin.x, t.origin.y)),
            _ => None,
        })
        .collect();
    let c_head = page1
        .iter()
        .find(|t| t.0 == "C")
        .expect("page 2 should start with the in-flow table heading");
    assert!(
        c_head.2 < 90.0 && !page1.iter().any(|t| t.0 == "floating"),
        "page 2 should start with the in-flow table, C.y={} texts={:?}",
        c_head.2,
        page1.iter().take(12).collect::<Vec<_>>()
    );
    assert!(
        page0.iter().any(|t| t.0 == "After" && t.2 > 740.0),
        "After the floating table should stay on page 1, texts={:?}",
        page0
            .iter()
            .filter(|t| t.2 > 740.0)
            .take(12)
            .collect::<Vec<_>>()
    );
}
