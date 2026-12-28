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
