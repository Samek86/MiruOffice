//! GPUI-free layout of a DOCX [`docx_model::Document`] into a [`DisplayList`].
//!
//! Pagination, headers/footers, and page-number fields follow the silurus
//! TypeScript document layout (`upstream-silurus/packages/docx/src/document-layout.ts`
//! and `layout/flow.ts`): body blocks flow down the content box, paragraphs
//! split by lines, tables split by rows. MIT, already noticed.

mod line;
mod table;
#[cfg(test)]
mod tests;
mod vertical;

use std::collections::HashMap;

use docx_model::{
    BodyElement, CellElement, ColumnsSpec, Document, DocxNote, HeaderFooter, HeadersFooters,
    PageNumType, SectionGeom, SectionProps, ShapeFill,
};
use miruoffice_core::{Color, DisplayList, DocumentKind, DrawCmd, Page, Point, Rect};

use crate::color::{lerp_color, parse_color_str};
use crate::measure::TextMeasurer;
use line::{
    ParaLayoutCtx, WrapBox, layout_paragraph, paint_anchors, paint_paragraph, paragraph_height,
    wrap_box_from_anchor,
};
use table::{LaidTable, layout_table, paint_row, table_height};

const LETTER_W: f32 = 612.0;
const LETTER_H: f32 = 792.0;
const DEFAULT_MARGIN: f32 = 72.0;

/// Lay out `doc` into real pages (section page size and margins).
pub fn layout_document(doc: &Document, m: &dyn TextMeasurer) -> DisplayList {
    if vertical::section_is_vertical(doc) {
        return vertical::layout_vertical_document(doc, m);
    }
    let mut engine = Engine::new(doc, m);
    engine.run();
    engine.finish()
}

struct PageGeom {
    width: f32,
    height: f32,
    margin_top: f32,
    margin_right: f32,
    margin_bottom: f32,
    margin_left: f32,
    header_distance: f32,
    footer_distance: f32,
}

impl PageGeom {
    fn from_section(section: &SectionProps) -> Self {
        Self {
            width: nonzero(section.page_width as f32, LETTER_W),
            height: nonzero(section.page_height as f32, LETTER_H),
            margin_top: margin(section.margin_top as f32),
            margin_right: margin(section.margin_right as f32),
            margin_bottom: margin(section.margin_bottom as f32),
            margin_left: margin(section.margin_left as f32),
            header_distance: nonzero(section.header_distance as f32, 36.0),
            footer_distance: nonzero(section.footer_distance as f32, 36.0),
        }
    }

    fn from_geom(geom: &SectionGeom, fallback: &PageGeom) -> Self {
        Self {
            width: nonzero(geom.page_width as f32, fallback.width),
            height: nonzero(geom.page_height as f32, fallback.height),
            margin_top: margin(geom.margin_top as f32),
            margin_right: margin(geom.margin_right as f32),
            margin_bottom: margin(geom.margin_bottom as f32),
            margin_left: margin(geom.margin_left as f32),
            header_distance: nonzero(geom.header_distance as f32, fallback.header_distance),
            footer_distance: nonzero(geom.footer_distance as f32, fallback.footer_distance),
        }
    }

    fn content_width(&self) -> f32 {
        (self.width - self.margin_left - self.margin_right).max(24.0)
    }

    fn content_bottom(&self) -> f32 {
        self.height - self.margin_bottom
    }
}

struct SectionState {
    geom: PageGeom,
    headers: HeadersFooters,
    footers: HeadersFooters,
    title_page: bool,
    even_odd: bool,
    page_num: Option<PageNumType>,
    columns: Option<ColumnsSpec>,
}

#[derive(Clone)]
struct ColPiece {
    col: usize,
    y: f32,
    height: f32,
    cmd_start: usize,
    cmd_end: usize,
}

struct PageBuf {
    width: f32,
    height: f32,
    commands: Vec<DrawCmd>,
    footnotes: Vec<String>,
}

struct Engine<'a> {
    doc: &'a Document,
    measurer: &'a dyn TextMeasurer,
    pages: Vec<PageBuf>,
    section: SectionState,
    page_number: u32,
    display_number: i64,
    y: f32,
    footnote_ids: Vec<(String, String)>,
    footnote_map: HashMap<String, usize>,
    endnote_map: HashMap<String, usize>,
    default_tab: f32,
    page_count_hint: u32,
    column: usize,
    col_top: f32,
    section_pieces: Vec<ColPiece>,
    had_column_break: bool,
    page_wraps: Vec<WrapBox>,
}

impl<'a> Engine<'a> {
    fn new(doc: &'a Document, measurer: &'a dyn TextMeasurer) -> Self {
        let geom = PageGeom::from_section(&doc.section);
        let default_tab = doc
            .settings
            .as_ref()
            .and_then(|s| s.default_tab_stop)
            .unwrap_or(36.0) as f32;
        let mut footnote_map = HashMap::new();
        for (i, note) in doc.footnotes.iter().enumerate() {
            footnote_map.insert(note.id.clone(), i + 1);
        }
        let mut endnote_map = HashMap::new();
        for (i, note) in doc.endnotes.iter().enumerate() {
            endnote_map.insert(note.id.clone(), i + 1);
        }
        Self {
            doc,
            measurer,
            pages: Vec::new(),
            section: SectionState {
                geom,
                headers: doc.headers.clone(),
                footers: doc.footers.clone(),
                title_page: doc.section.title_page,
                even_odd: doc.section.even_and_odd_headers,
                page_num: doc.section.page_num_type.clone(),
                columns: doc.section.columns.clone(),
            },
            page_number: 0,
            display_number: 1,
            y: 0.0,
            footnote_ids: Vec::new(),
            footnote_map,
            endnote_map,
            default_tab,
            page_count_hint: 1,
            column: 0,
            col_top: 0.0,
            section_pieces: Vec::new(),
            had_column_break: false,
            page_wraps: Vec::new(),
        }
    }

    fn run(&mut self) {
        // First pass counts pages so NUMPAGES fields resolve.
        self.page_count_hint = 1;
        self.layout_body();
        let counted = self.pages.len().max(1) as u32;
        if counted != self.page_count_hint {
            self.pages.clear();
            self.page_number = 0;
            self.display_number = 1;
            self.footnote_ids.clear();
            self.section = SectionState {
                geom: PageGeom::from_section(&self.doc.section),
                headers: self.doc.headers.clone(),
                footers: self.doc.footers.clone(),
                title_page: self.doc.section.title_page,
                even_odd: self.doc.section.even_and_odd_headers,
                page_num: self.doc.section.page_num_type.clone(),
                columns: self.doc.section.columns.clone(),
            };
            self.page_count_hint = counted;
            self.column = 0;
            self.section_pieces.clear();
            self.layout_body();
        }
        self.layout_endnotes();
    }

    fn layout_body(&mut self) {
        self.apply_first_section();
        self.start_page();
        let body = self.doc.body.clone();
        let mut i = 0;
        while i < body.len() {
            match &body[i] {
                BodyElement::Paragraph(p) => {
                    if p.keep_next && i + 1 < body.len() {
                        let laid = self.layout_para(p);
                        let mut need = paragraph_height(&laid);
                        if let BodyElement::Paragraph(next) = &body[i + 1] {
                            let next_laid = self.layout_para(next);
                            need += next_laid
                                .lines
                                .first()
                                .map(|l| l.height + next_laid.space_before)
                                .unwrap_or(12.0);
                        } else {
                            need += 12.0;
                        }
                        if need > self.remaining() && self.column_started() {
                            self.next_column_or_page();
                        }
                    }
                    self.flow_paragraph(p);
                    i += 1;
                }
                BodyElement::Table(t) => {
                    self.flow_table(t);
                    i += 1;
                }
                BodyElement::PageBreak { parity, .. } => {
                    self.start_page();
                    if let Some(p) = parity {
                        self.pad_parity(p);
                    }
                    i += 1;
                }
                BodyElement::ColumnBreak { .. } => {
                    self.had_column_break = true;
                    self.next_column_or_page();
                    i += 1;
                }
                BodyElement::SectionBreak {
                    kind,
                    geom,
                    headers,
                    footers,
                    title_page,
                    page_num_type,
                    ..
                } => {
                    let next_geom = geom
                        .as_ref()
                        .map(|g| PageGeom::from_geom(g, &self.section.geom))
                        .unwrap_or_else(|| PageGeom::from_section(&self.doc.section));
                    // The marker carries the ENDING section. Headers on the
                    // marker belong to the section that just finished; the
                    // following section uses the next marker or the body.
                    let _ = (kind, headers, footers, title_page, next_geom);
                    // `kind` is the ENDING section's start type. The following
                    // section's start type lives on the next marker, or on
                    // Document.section for the final section.
                    self.finish_section_columns();
                    let start_kind = upcoming_section_start(&body, i, self.doc);
                    match start_kind.as_str() {
                        "continuous" => {
                            self.column = 0;
                            self.col_top = self.y;
                            self.section_pieces.clear();
                        }
                        "nextColumn" => {
                            self.next_column_or_page();
                            self.col_top = self.y;
                            self.section_pieces.clear();
                        }
                        "oddPage" => {
                            self.start_page();
                            self.pad_parity("odd");
                        }
                        "evenPage" => {
                            self.start_page();
                            self.pad_parity("even");
                        }
                        _ => {
                            self.start_page();
                        }
                    }
                    if let Some(pn) = page_num_type {
                        if let Some(start) = pn.start {
                            self.display_number = start;
                        }
                        self.section.page_num = Some(pn.clone());
                    }
                    // After a non-final section, subsequent body content uses
                    // the next section's headers when we see the following
                    // marker; until then keep flowing. The final section's
                    // headers live on Document.
                    if i + 1 < body.len() {
                        self.apply_upcoming_section(&body, i);
                    }
                    i += 1;
                }
            }
        }
        self.finish_section_columns();
        self.flush_footnotes();
    }

    fn apply_first_section(&mut self) {
        for item in &self.doc.body {
            if let BodyElement::SectionBreak {
                headers,
                footers,
                title_page,
                geom,
                page_num_type,
                ..
            } = item
            {
                self.section.headers = (**headers).clone();
                self.section.footers = (**footers).clone();
                self.section.title_page = *title_page;
                if let Some(g) = geom {
                    self.section.geom = PageGeom::from_geom(g, &self.section.geom);
                }
                if let Some(pn) = page_num_type {
                    self.section.page_num = Some(pn.clone());
                    if let Some(start) = pn.start {
                        self.display_number = start;
                    }
                }
                if let BodyElement::SectionBreak { columns, .. } = item {
                    self.section.columns = columns.clone();
                }
                return;
            }
        }
        self.section.columns = self.doc.section.columns.clone();
    }

    fn apply_upcoming_section(&mut self, body: &[BodyElement], current: usize) {
        for item in body.iter().skip(current + 1) {
            if let BodyElement::SectionBreak {
                headers,
                footers,
                title_page,
                geom,
                page_num_type,
                ..
            } = item
            {
                self.section.headers = (**headers).clone();
                self.section.footers = (**footers).clone();
                self.section.title_page = *title_page;
                if let Some(g) = geom {
                    self.section.geom = PageGeom::from_geom(g, &self.section.geom);
                }
                if let Some(pn) = page_num_type {
                    self.section.page_num = Some(pn.clone());
                }
                if let BodyElement::SectionBreak { columns, .. } = item {
                    self.section.columns = columns.clone();
                }
                return;
            }
        }
        self.section.headers = self.doc.headers.clone();
        self.section.footers = self.doc.footers.clone();
        self.section.title_page = self.doc.section.title_page;
        self.section.even_odd = self.doc.section.even_and_odd_headers;
        self.section.page_num = self.doc.section.page_num_type.clone();
        self.section.geom = PageGeom::from_section(&self.doc.section);
        self.section.columns = self.doc.section.columns.clone();
    }

    fn start_page(&mut self) {
        if self.page_number > 0 {
            self.flush_footnotes();
        }
        self.page_number += 1;
        if self.page_number == 1 {
            if let Some(start) = self.section.page_num.as_ref().and_then(|p| p.start) {
                self.display_number = start;
            } else {
                self.display_number = 1;
            }
        } else {
            self.display_number += 1;
        }
        let geom = &self.section.geom;
        let mut commands = page_background_cmds(self.doc, geom.width, geom.height);
        self.page_wraps.clear();
        self.pages.push(PageBuf {
            width: geom.width,
            height: geom.height,
            commands: std::mem::take(&mut commands),
            footnotes: Vec::new(),
        });
        self.paint_header_footer();
        self.y = self.section.geom.margin_top;
        self.column = 0;
        self.col_top = self.y;
        self.section_pieces.clear();
    }

    fn pad_parity(&mut self, parity: &str) {
        let want_odd = parity == "odd";
        let is_odd = self.page_number % 2 == 1;
        if want_odd != is_odd {
            self.start_page();
        }
    }

    fn content_left(&self) -> f32 {
        self.column_geom(self.column).0
    }

    fn content_width(&self) -> f32 {
        self.column_geom(self.column).1
    }

    fn column_count(&self) -> usize {
        self.section
            .columns
            .as_ref()
            .map(|c| c.count.max(c.cols.len()).max(1))
            .unwrap_or(1)
    }

    fn column_geom(&self, index: usize) -> (f32, f32, f32) {
        let left = self.section.geom.margin_left;
        let width = self.section.geom.content_width();
        let Some(spec) = self.section.columns.as_ref() else {
            return (left, width, 0.0);
        };
        let n = spec.count.max(spec.cols.len()).max(1);
        if n <= 1 {
            return (left, width, 0.0);
        }
        if spec.equal_width || spec.cols.is_empty() {
            let gap = spec.space_pt as f32;
            let col_w = ((width - gap * (n as f32 - 1.0)) / n as f32).max(12.0);
            let i = index.min(n - 1);
            (left + i as f32 * (col_w + gap), col_w, gap)
        } else {
            let mut x = left;
            for (i, col) in spec.cols.iter().enumerate() {
                let w = (col.width_pt as f32).max(12.0);
                let gap = col.space_pt as f32;
                if i == index.min(spec.cols.len() - 1) {
                    return (x, w, gap);
                }
                x += w + gap;
            }
            (left, width, spec.space_pt as f32)
        }
    }

    fn column_started(&self) -> bool {
        self.y > self.col_top + 1.0 || self.column > 0
    }

    fn next_column_or_page(&mut self) {
        if self.column + 1 < self.column_count() {
            self.column += 1;
            self.y = self.col_top;
        } else {
            self.start_page();
        }
    }

    fn remaining(&self) -> f32 {
        let footnote_reserve = self.footnote_reserve();
        self.section.geom.content_bottom() - footnote_reserve - self.y
    }

    fn footnote_reserve(&self) -> f32 {
        if self.footnote_ids.is_empty() {
            0.0
        } else {
            36.0 + self.footnote_ids.len() as f32 * 14.0
        }
    }

    fn flow_paragraph(&mut self, p: &docx_model::DocParagraph) {
        if p.page_break_before {
            self.start_page();
        }
        let preview = self.layout_para(p);
        if preview.keep_next {
            let need = paragraph_height(&preview);
            if need > self.remaining() && self.column_started() {
                self.next_column_or_page();
            }
        }
        if preview.space_before > 0.0 {
            if preview.space_before > self.remaining() && self.column_started() {
                self.next_column_or_page();
            }
            self.y += preview.space_before;
        }
        let para_top = self.y;
        let mut wraps = self.page_wraps.clone();
        // Collect this paragraph's anchors first so its own float shortens lines.
        let preview_anchors = preview.anchors.clone();
        for a in &preview_anchors {
            if let Some(w) = wrap_box_from_anchor(a, para_top, self.section.geom.margin_top) {
                wraps.push(w);
            }
        }
        let laid = self.layout_para_at(p, para_top, &wraps);
        let mut line_i = 0;
        let lines = laid.lines.clone();
        while line_i < lines.len() {
            let line_h = lines[line_i].height;
            let mut need = line_h;
            // Widow/orphan (basic): keep at least two lines together when the
            // paragraph has widow control and more than one line remains.
            if laid.widow_control && lines.len() >= 2 {
                if line_i == 0 && lines.len() > 1 {
                    need = line_h + lines[1].height;
                } else if line_i + 2 == lines.len() {
                    need = line_h + lines[line_i + 1].height;
                }
            }
            if need > self.remaining() && self.column_started() {
                if laid.keep_lines && line_i > 0 {
                    self.next_column_or_page();
                    line_i = 0;
                    continue;
                }
                self.next_column_or_page();
            }
            let mut slice = laid.clone();
            slice.space_before = 0.0;
            slice.space_after = 0.0;
            slice.lines = vec![lines[line_i].clone()];
            slice.content_left = self.content_left();
            slice.content_width = self.content_width();
            let y = self.y;
            let col = self.column;
            if let Some(page) = self.pages.last_mut() {
                let start = page.commands.len();
                paint_paragraph(&slice, y, &mut page.commands);
                if line_i == 0 {
                    paint_anchors(
                        &laid.anchors,
                        para_top,
                        self.section.geom.margin_top,
                        &mut page.commands,
                    );
                }
                let end = page.commands.len();
                self.section_pieces.push(ColPiece {
                    col,
                    y,
                    height: line_h,
                    cmd_start: start,
                    cmd_end: end,
                });
            }
            self.collect_notes_from_para(p);
            self.y += line_h;
            line_i += 1;
        }
        for a in &laid.anchors {
            if let Some(w) = wrap_box_from_anchor(a, para_top, self.section.geom.margin_top) {
                self.page_wraps.push(w);
            }
        }
        self.y += laid.space_after;
    }

    fn layout_para(&mut self, p: &docx_model::DocParagraph) -> line::LaidParagraph {
        self.layout_para_at(p, self.y, &[])
    }

    fn layout_para_at(
        &mut self,
        p: &docx_model::DocParagraph,
        origin_y: f32,
        wraps: &[WrapBox],
    ) -> line::LaidParagraph {
        let footnote_map = self.footnote_map.clone();
        let endnote_map = self.endnote_map.clone();
        let mut seq = |kind: &str, id: &str| -> String {
            if kind == "endnote" {
                endnote_map.get(id).copied().unwrap_or(1).to_string()
            } else {
                footnote_map.get(id).copied().unwrap_or(1).to_string()
            }
        };
        let mut ctx = ParaLayoutCtx {
            measurer: self.measurer,
            content_left: self.content_left(),
            content_width: self.content_width(),
            default_tab: self.default_tab,
            page_number: self.display_number.max(1) as u32,
            page_count: self.page_count_hint,
            footnote_seq: &mut seq,
            wrap_boxes: wraps,
            line_origin_y: origin_y,
            margin_top: self.section.geom.margin_top,
            margin_left: self.section.geom.margin_left,
            page_height: self.section.geom.height,
        };
        layout_paragraph(p, &mut ctx)
    }

    fn collect_notes_from_para(&mut self, p: &docx_model::DocParagraph) {
        for run in &p.runs {
            if let docx_model::DocRun::Text(t) = run
                && let Some(note) = t.note_ref.as_ref()
                && note.kind == "footnote"
                && !note.id.is_empty()
                && !self
                    .footnote_ids
                    .iter()
                    .any(|(k, id)| k == "footnote" && id == &note.id)
            {
                self.footnote_ids.push(("footnote".into(), note.id.clone()));
                if let Some(page) = self.pages.last_mut() {
                    page.footnotes.push(note.id.clone());
                }
            }
        }
    }

    fn flow_table(&mut self, t: &docx_model::DocTable) {
        let laid = {
            let footnote_map = self.footnote_map.clone();
            let endnote_map = self.endnote_map.clone();
            let mut seq = |kind: &str, id: &str| -> String {
                if kind == "endnote" {
                    endnote_map.get(id).copied().unwrap_or(1).to_string()
                } else {
                    footnote_map.get(id).copied().unwrap_or(1).to_string()
                }
            };
            let mut ctx = ParaLayoutCtx {
                measurer: self.measurer,
                content_left: self.content_left(),
                content_width: self.content_width(),
                default_tab: self.default_tab,
                page_number: self.display_number.max(1) as u32,
                page_count: self.page_count_hint,
                footnote_seq: &mut seq,
                wrap_boxes: &[],
                line_origin_y: self.y,
                margin_top: self.section.geom.margin_top,
                margin_left: self.section.geom.margin_left,
                page_height: self.section.geom.height,
            };
            layout_table(t, &mut ctx, self.content_left())
        };
        self.place_table(&laid, t);
        self.collect_notes_from_table(t);
    }

    fn place_table(&mut self, laid: &LaidTable, _src: &docx_model::DocTable) {
        let header_rows: Vec<usize> = laid
            .rows
            .iter()
            .enumerate()
            .take_while(|(_, r)| r.is_header)
            .map(|(i, _)| i)
            .collect();
        let mut i = 0;
        while i < laid.rows.len() {
            let row = &laid.rows[i];
            if row.height > self.remaining() && self.column_started() {
                self.next_column_or_page();
                if !header_rows.is_empty() && i > 0 && !row.is_header {
                    for &h in &header_rows {
                        self.paint_table_row(laid, h);
                    }
                }
            }
            self.paint_table_row(laid, i);
            i += 1;
        }
        self.y += 6.0;
    }

    fn paint_table_row(&mut self, laid: &LaidTable, index: usize) {
        let row = &laid.rows[index];
        let y = self.y;
        let col = self.column;
        if let Some(page) = self.pages.last_mut() {
            let start = page.commands.len();
            paint_row(laid, index, y, &mut page.commands);
            let end = page.commands.len();
            self.section_pieces.push(ColPiece {
                col,
                y,
                height: row.height,
                cmd_start: start,
                cmd_end: end,
            });
        }
        self.y += row.height;
    }

    fn collect_notes_from_table(&mut self, t: &docx_model::DocTable) {
        for row in &t.rows {
            for cell in &row.cells {
                for item in &cell.content {
                    if let CellElement::Paragraph(p) = item {
                        self.collect_notes_from_para(p);
                    }
                }
            }
        }
    }

    fn paint_header_footer(&mut self) {
        let first = self.section.title_page
            && (self.page_number == 1 || self.pages.len().checked_sub(1).is_some_and(|i| i == 0));
        let even = self.page_number % 2 == 0;
        let header_body = pick_hf(
            &self.section.headers,
            first && self.section.title_page,
            even && self.section.even_odd,
        )
        .map(|hf| hf.body.clone());
        let footer_body = pick_hf(
            &self.section.footers,
            first && self.section.title_page,
            even && self.section.even_odd,
        )
        .map(|hf| hf.body.clone());
        if let Some(body) = header_body {
            let y = self.section.geom.header_distance;
            self.paint_story(&body, y, true);
        }
        if let Some(body) = footer_body {
            let y = self.section.geom.height
                - self.section.geom.footer_distance
                - self.section.geom.margin_bottom.min(36.0);
            self.paint_story(
                &body,
                y.max(self.section.geom.height - self.section.geom.margin_bottom),
                false,
            );
        }
    }

    fn paint_story(&mut self, body: &[BodyElement], mut y: f32, _header: bool) {
        let body = body.to_vec();
        for item in &body {
            match item {
                BodyElement::Paragraph(p) => {
                    let laid = self.layout_para_at(p, y, &[]);
                    let mut shifted = laid.clone();
                    shifted.content_left = self.content_left();
                    shifted.content_width = self.content_width();
                    if let Some(page) = self.pages.last_mut() {
                        paint_paragraph(&shifted, y, &mut page.commands);
                        paint_anchors(
                            &laid.anchors,
                            y,
                            self.section.geom.margin_top,
                            &mut page.commands,
                        );
                    }
                    y += paragraph_height(&laid);
                }
                BodyElement::Table(t) => {
                    let laid = {
                        let footnote_map = self.footnote_map.clone();
                        let mut seq = |_k: &str, id: &str| -> String {
                            footnote_map.get(id).copied().unwrap_or(1).to_string()
                        };
                        let mut ctx = ParaLayoutCtx {
                            measurer: self.measurer,
                            content_left: self.content_left(),
                            content_width: self.content_width(),
                            default_tab: self.default_tab,
                            page_number: self.display_number.max(1) as u32,
                            page_count: self.page_count_hint,
                            footnote_seq: &mut seq,
                            wrap_boxes: &[],
                            line_origin_y: y,
                            margin_top: self.section.geom.margin_top,
                            margin_left: self.section.geom.margin_left,
                            page_height: self.section.geom.height,
                        };
                        layout_table(t, &mut ctx, self.content_left())
                    };
                    if let Some(page) = self.pages.last_mut() {
                        let mut ty = y;
                        for (i, row) in laid.rows.iter().enumerate() {
                            paint_row(&laid, i, ty, &mut page.commands);
                            ty += row.height;
                        }
                    }
                    y += table_height(&laid);
                }
                _ => {}
            }
        }
    }

    fn flush_footnotes(&mut self) {
        let ids = self
            .pages
            .last()
            .map(|p| p.footnotes.clone())
            .unwrap_or_default();
        if ids.is_empty() {
            return;
        }
        let mut y = self.section.geom.content_bottom() - self.footnote_reserve() + 8.0;
        if let Some(page) = self.pages.last_mut() {
            page.commands.push(DrawCmd::Line {
                from: miruoffice_core::Point {
                    x: self.section.geom.margin_left,
                    y,
                },
                to: miruoffice_core::Point {
                    x: self.section.geom.margin_left + 144.0,
                    y,
                },
                color: Color::BLACK,
                width: 0.6,
            });
        }
        y += 6.0;
        let notes: Vec<DocxNote> = ids
            .iter()
            .filter_map(|id| self.doc.footnotes.iter().find(|n| n.id == *id).cloned())
            .collect();
        for note in notes {
            for item in &note.content {
                if let BodyElement::Paragraph(p) = item {
                    let laid = self.layout_para(p);
                    let mut shifted = laid.clone();
                    shifted.content_left = self.content_left();
                    if let Some(page) = self.pages.last_mut() {
                        paint_paragraph(&shifted, y, &mut page.commands);
                    }
                    y += paragraph_height(&laid);
                }
            }
        }
        self.footnote_ids.clear();
    }

    fn finish_section_columns(&mut self) {
        self.balance_columns();
        self.paint_column_separators();
        self.section_pieces.clear();
        self.had_column_break = false;
    }

    fn balance_columns(&mut self) {
        let n = self.column_count();
        if n <= 1 || self.section_pieces.is_empty() || self.had_column_break {
            return;
        }
        let pieces = self.section_pieces.clone();
        let total: f32 = pieces.iter().map(|p| p.height).sum();
        let target = (total / n as f32).max(pieces.iter().map(|p| p.height).fold(0.0, f32::max));
        let geoms: Vec<(f32, f32, f32)> = (0..n).map(|i| self.column_geom(i)).collect();
        let Some(page) = self.pages.last_mut() else {
            return;
        };
        let mut col = 0usize;
        let mut y = self.col_top;
        let mut max_y = self.col_top;
        for piece in &pieces {
            if col + 1 < n && y > self.col_top && y + piece.height > self.col_top + target + 0.5 {
                col += 1;
                y = self.col_top;
            }
            let old_left = geoms[piece.col.min(n - 1)].0;
            let new_left = geoms[col].0;
            let dx = new_left - old_left;
            let dy = y - piece.y;
            if dx.abs() > 0.01 || dy.abs() > 0.01 {
                let end = piece.cmd_end.min(page.commands.len());
                let start = piece.cmd_start.min(end);
                for cmd in &mut page.commands[start..end] {
                    shift_cmd(cmd, dx, dy);
                }
            }
            y += piece.height;
            max_y = max_y.max(y);
        }
        self.column = col;
        self.y = max_y;
    }

    fn paint_column_separators(&mut self) {
        let Some(spec) = self.section.columns.as_ref() else {
            return;
        };
        if !spec.sep || self.column_count() < 2 {
            return;
        }
        let n = self.column_count();
        let bottom = self.y.max(self.col_top + 8.0);
        let top = self.col_top;
        let xs: Vec<f32> = (0..n - 1)
            .map(|i| {
                let (left, width, gap) = self.column_geom(i);
                left + width + gap * 0.5
            })
            .collect();
        let Some(page) = self.pages.last_mut() else {
            return;
        };
        for x in xs {
            page.commands.push(DrawCmd::Line {
                from: Point { x, y: top },
                to: Point { x, y: bottom },
                color: Color::BLACK,
                width: 0.6,
            });
        }
    }

    fn layout_endnotes(&mut self) {
        if self.doc.endnotes.is_empty() {
            return;
        }
        if self.y > self.section.geom.margin_top + 12.0 {
            self.y += 12.0;
        }
        let notes = self.doc.endnotes.clone();
        for note in notes {
            for item in &note.content {
                if let BodyElement::Paragraph(p) = item {
                    self.flow_paragraph(p);
                }
            }
        }
    }

    fn finish(self) -> DisplayList {
        let pages = if self.pages.is_empty() {
            vec![Page {
                width: LETTER_W,
                height: LETTER_H,
                commands: page_background_cmds(self.doc, LETTER_W, LETTER_H),
            }]
        } else {
            self.pages
                .into_iter()
                .map(|p| Page {
                    width: p.width,
                    height: p.height,
                    commands: p.commands,
                })
                .collect()
        };
        DisplayList {
            kind: DocumentKind::Word,
            pages,
        }
    }
}

/// Paint `w:background` / VML page fills under every page, or white.
pub(crate) fn page_background_cmds(doc: &Document, width: f32, height: f32) -> Vec<DrawCmd> {
    let rect = Rect::new(0.0, 0.0, width, height);
    let mut cmds = Vec::new();
    let Some(bg) = doc.page_background.as_ref() else {
        cmds.push(DrawCmd::FillRect {
            rect,
            color: Color::WHITE,
        });
        return cmds;
    };
    let base = bg
        .color
        .as_deref()
        .and_then(parse_color_str)
        .unwrap_or(Color::WHITE);
    cmds.push(DrawCmd::FillRect { rect, color: base });
    for fill in &bg.fills {
        paint_page_fill(&mut cmds, fill, rect);
    }
    cmds
}

fn paint_page_fill(cmds: &mut Vec<DrawCmd>, fill: &ShapeFill, rect: Rect) {
    match fill {
        ShapeFill::Solid { color } => {
            if let Some(c) = parse_color_str(color) {
                cmds.push(DrawCmd::FillRect { rect, color: c });
            }
        }
        ShapeFill::Gradient { stops, angle, .. } => {
            paint_page_gradient(cmds, stops, *angle, rect);
        }
        ShapeFill::Pattern { bg, .. } => {
            if let Some(c) = parse_color_str(bg) {
                cmds.push(DrawCmd::FillRect { rect, color: c });
            }
        }
        ShapeFill::Image { .. } => {}
    }
}

fn paint_page_gradient(
    cmds: &mut Vec<DrawCmd>,
    stops: &[docx_model::GradientStop],
    angle_deg: f64,
    rect: Rect,
) {
    if stops.is_empty() {
        return;
    }
    let angle = angle_deg.rem_euclid(360.0);
    let vertical = (angle - 90.0).abs() < 45.0 || (angle - 270.0).abs() < 45.0;
    let reverse = if vertical {
        angle > 180.0
    } else {
        angle > 90.0 && angle < 270.0
    };
    // Word paints VML page gradients as a repeating brush with a fixed
    // physical period, not one ramp stretched across the sheet. Axial
    // presets use 46.08 pt; other angles use 92.28 pt. Adjacent tiles
    // reverse so neighbouring edges meet on the same colour.
    let axis_mod = angle.rem_euclid(90.0);
    let axis_aligned = axis_mod < 1.0 || (90.0 - axis_mod) < 1.0;
    let tile = if axis_aligned && stops.len() <= 4 {
        46.08
    } else {
        92.28
    };
    let axis_len = if vertical { rect.height } else { rect.width };
    let bands = ((axis_len / 1.5).ceil() as usize).max(1);
    for i in 0..bands {
        let pos = (i as f32 + 0.5) * axis_len / bands as f32;
        let tiled = pos / tile;
        let tile_i = tiled.floor();
        let mut local = tiled - tile_i;
        if reverse {
            local = 1.0 - local;
        }
        if (tile_i as i32).rem_euclid(2) != 0 {
            local = 1.0 - local;
        }
        let color = sample_page_stops(stops, local);
        let band = if vertical {
            let h = rect.height / bands as f32;
            Rect::new(
                rect.origin.x,
                rect.origin.y + i as f32 * h,
                rect.width,
                h + 0.4,
            )
        } else {
            let w = rect.width / bands as f32;
            Rect::new(
                rect.origin.x + i as f32 * w,
                rect.origin.y,
                w + 0.4,
                rect.height,
            )
        };
        cmds.push(DrawCmd::FillRect { rect: band, color });
    }
}

fn sample_page_stops(stops: &[docx_model::GradientStop], t: f32) -> Color {
    let t = t.clamp(0.0, 1.0) as f64;
    let mut ordered: Vec<&docx_model::GradientStop> = stops.iter().collect();
    ordered.sort_by(|a, b| {
        a.position
            .partial_cmp(&b.position)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    if t <= ordered[0].position {
        return parse_color_str(&ordered[0].color).unwrap_or(Color::WHITE);
    }
    for pair in ordered.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if t <= b.position {
            let span = (b.position - a.position).max(1e-6);
            let u = ((t - a.position) / span) as f32;
            let ca = parse_color_str(&a.color).unwrap_or(Color::WHITE);
            let cb = parse_color_str(&b.color).unwrap_or(Color::WHITE);
            return lerp_color(ca, cb, u);
        }
    }
    parse_color_str(&ordered[ordered.len() - 1].color).unwrap_or(Color::WHITE)
}

fn shift_cmd(cmd: &mut DrawCmd, dx: f32, dy: f32) {
    crate::chart::offset_cmds(std::slice::from_mut(cmd), dx, dy);
}

fn upcoming_section_start(body: &[BodyElement], current: usize, doc: &Document) -> String {
    for item in body.iter().skip(current + 1) {
        if let BodyElement::SectionBreak { kind, .. } = item {
            return kind.clone();
        }
    }
    doc.section
        .section_start
        .clone()
        .unwrap_or_else(|| "nextPage".into())
}

fn pick_hf(set: &HeadersFooters, first: bool, even: bool) -> Option<&HeaderFooter> {
    if first && set.first.is_some() {
        set.first.as_ref()
    } else if even && set.even.is_some() {
        set.even.as_ref()
    } else {
        set.default.as_ref()
    }
}

fn nonzero(v: f32, fallback: f32) -> f32 {
    if v > 1.0 { v } else { fallback }
}

fn margin(v: f32) -> f32 {
    if v.abs() < 0.01 { DEFAULT_MARGIN } else { v }
}
