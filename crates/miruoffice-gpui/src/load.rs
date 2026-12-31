//! Format detection, safety caps, and background-safe document parsing.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use miruoffice_core::{
    Container, DrawCmd, Format, MAX_FILE_BYTES, MAX_PART_BYTES, sniff_container,
};
use miruoffice_layout::{ApproxMeasurer, layout_document, layout_presentation};
use xlsx_model::{CellValue, SharedString, SheetVisibility, Styles, Worksheet};

/// Detect a supported format from the file name and the leading bytes.
pub fn detect_format(file_name: &str, bytes: &[u8]) -> Result<Format, String> {
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err("file exceeds the size cap".into());
    }
    let ext = Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    let format =
        Format::from_extension(ext).ok_or_else(|| "unsupported file format".to_string())?;
    if matches!(format, Format::Xlsb) {
        return Err("xlsb workbooks are not supported".into());
    }
    if format.is_legacy() {
        #[cfg(not(feature = "legacy"))]
        {
            return Err("legacy Office files are not enabled in this build".into());
        }
    }
    match (format.is_legacy(), sniff_container(bytes)) {
        (false, Container::Zip) => Ok(format),
        (true, Container::Ole) => Ok(format),
        (false, Container::Ole) => {
            Err("encrypted or OLE-wrapped Office Open XML is not supported".into())
        }
        (true, Container::Zip) => Err("file contents do not match the legacy extension".into()),
        (_, Container::Unknown) => {
            Err("file contents are not a recognized Office container".into())
        }
    }
}

pub enum Parsed {
    Workbook(Box<ParsedWorkbook>),
    Document(Box<ParsedDocument>),
    Deck(Box<ParsedDeck>),
}

pub struct ParsedWorkbook {
    pub bytes: Vec<u8>,
    pub styles: Styles,
    pub shared_strings: Vec<SharedString>,
    pub sheets: Vec<(u32, String, Option<String>)>,
    pub active: usize,
    pub worksheet: Worksheet,
    pub images: HashMap<String, Vec<u8>>,
    pub siblings: Vec<Worksheet>,
}

pub struct ParsedDocument {
    pub document: docx_model::Document,
    pub images: HashMap<String, Vec<u8>>,
}

pub struct ParsedDeck {
    pub presentation: pptx_model::Presentation,
    pub images: HashMap<String, Vec<u8>>,
}

pub struct ParsedSheet {
    pub index: usize,
    pub worksheet: Worksheet,
    pub images: HashMap<String, Vec<u8>>,
    pub siblings: Vec<Worksheet>,
}

/// Parse `bytes` as `format`. Parser panics become `Err`.
pub fn parse_document(bytes: Vec<u8>, format: Format) -> Result<Parsed, String> {
    match catch_unwind(AssertUnwindSafe(|| parse_document_inner(bytes, format))) {
        Ok(result) => result,
        Err(payload) => Err(panic_message(payload)),
    }
}

pub fn parse_sheet(
    bytes: &[u8],
    sheets: &[(u32, String, Option<String>)],
    index: usize,
) -> Result<ParsedSheet, String> {
    match catch_unwind(AssertUnwindSafe(|| parse_sheet_inner(bytes, sheets, index))) {
        Ok(result) => result,
        Err(payload) => Err(panic_message(payload)),
    }
}

fn parse_document_inner(bytes: Vec<u8>, format: Format) -> Result<Parsed, String> {
    match format.kind() {
        miruoffice_core::DocumentKind::Excel => {
            parse_workbook(bytes, format).map(|wb| Parsed::Workbook(Box::new(wb)))
        }
        miruoffice_core::DocumentKind::Word => {
            parse_word(bytes, format).map(|doc| Parsed::Document(Box::new(doc)))
        }
        miruoffice_core::DocumentKind::PowerPoint => {
            parse_deck(bytes, format).map(|deck| Parsed::Deck(Box::new(deck)))
        }
    }
}

fn parse_workbook(bytes: Vec<u8>, format: Format) -> Result<ParsedWorkbook, String> {
    let (workbook, styles, shared_strings) = if format.is_legacy() {
        parse_legacy_workbook(&bytes)?
    } else {
        let parsed = xlsx_parser::parse_workbook_full_native(&bytes, Some(MAX_PART_BYTES))?;
        (parsed.workbook, parsed.styles, parsed.shared_strings)
    };
    let mut sheets = Vec::new();
    let mut first_visible = 0;
    let mut found_visible = false;
    for (i, sheet_info) in workbook.sheets.iter().enumerate() {
        sheets.push((
            i as u32,
            sheet_info.name.clone(),
            sheet_info.tab_color.clone(),
        ));
        if !found_visible && sheet_info.visibility == SheetVisibility::Visible {
            first_visible = i;
            found_visible = true;
        }
    }
    if sheets.is_empty() {
        return Err("workbook has no sheets".into());
    }
    let parsed = parse_sheet_inner(&bytes, &sheets, first_visible)?;
    Ok(ParsedWorkbook {
        bytes,
        styles,
        shared_strings,
        sheets,
        active: parsed.index,
        worksheet: parsed.worksheet,
        images: parsed.images,
        siblings: parsed.siblings,
    })
}

fn parse_sheet_inner(
    bytes: &[u8],
    sheets: &[(u32, String, Option<String>)],
    index: usize,
) -> Result<ParsedSheet, String> {
    let (sheet_index, name, _) = sheets
        .get(index)
        .cloned()
        .ok_or_else(|| "sheet missing".to_string())?;
    let (worksheet, images) = parse_sheet_with_images(bytes, sheet_index, &name)?;
    // Sibling sheets exist only so cross-sheet formulas without a cached
    // value can resolve. Parsing every sheet up front made a many-sheet
    // workbook take minutes to preview (each sibling parse reopens the
    // package and reloads styles/shared strings), so parse only the
    // sheets those formulas actually name, following references
    // transitively.
    let mut siblings: Vec<Worksheet> = Vec::new();
    let mut wanted: Vec<String> = referenced_sheets(&worksheet);
    let mut done: Vec<String> = vec![name.to_ascii_lowercase()];
    while let Some(next) = wanted.pop() {
        let key = next.to_ascii_lowercase();
        if done.contains(&key) {
            continue;
        }
        done.push(key);
        let Some((other_index, other_name, _)) = sheets
            .iter()
            .find(|(_, sheet_name, _)| sheet_name.eq_ignore_ascii_case(&next))
        else {
            continue;
        };
        if let Ok((sheet, _)) = parse_sheet_with_images(bytes, *other_index, other_name) {
            wanted.extend(referenced_sheets(&sheet));
            siblings.push(sheet);
        }
    }
    Ok(ParsedSheet {
        index,
        worksheet,
        images,
        siblings,
    })
}

/// Sheet names named by formulas that layout will have to evaluate
/// (a formula whose cached value is empty). Cached formulas never reach
/// the formula engine, so their references need no sibling sheet.
pub fn referenced_sheets(ws: &Worksheet) -> Vec<String> {
    let mut names = Vec::new();
    for row in &ws.rows {
        for cell in &row.cells {
            if !matches!(cell.value, CellValue::Empty) {
                continue;
            }
            let Some(formula) = cell.formula.as_deref() else {
                continue;
            };
            let chars: Vec<char> = formula.chars().collect();
            let mut i = 0;
            while i < chars.len() {
                if chars[i] == '"' {
                    i += 1;
                    while i < chars.len() && chars[i] != '"' {
                        i += 1;
                    }
                    i += 1;
                    continue;
                }
                if chars[i] == '\'' {
                    let mut name = String::new();
                    i += 1;
                    while i < chars.len() {
                        if chars[i] == '\'' {
                            if chars.get(i + 1) == Some(&'\'') {
                                name.push('\'');
                                i += 2;
                                continue;
                            }
                            i += 1;
                            break;
                        }
                        name.push(chars[i]);
                        i += 1;
                    }
                    if chars.get(i) == Some(&'!') && !name.is_empty() {
                        names.push(name);
                    }
                    continue;
                }
                if chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '.' {
                    let start = i;
                    while i < chars.len()
                        && (chars[i].is_alphanumeric() || matches!(chars[i], '_' | '.' | '$'))
                    {
                        i += 1;
                    }
                    if chars.get(i) == Some(&'!') {
                        let name: String = chars[start..i].iter().collect();
                        // A1-style refs and function names are not sheets;
                        // a sheet name here is whatever precedes '!'.
                        if !name.is_empty() {
                            names.push(name);
                        }
                    }
                    continue;
                }
                i += 1;
            }
        }
    }
    names
}

fn parse_sheet_with_images(
    bytes: &[u8],
    sheet_index: u32,
    name: &str,
) -> Result<(Worksheet, HashMap<String, Vec<u8>>), String> {
    let worksheet = if sniff_container(bytes) == Container::Ole {
        parse_legacy_sheet(bytes, sheet_index, name)?
    } else {
        xlsx_parser::parse_sheet_model_native(bytes, sheet_index, name)?
    };
    let mut images = HashMap::new();
    for image in &worksheet.images {
        if let Ok(data) = extract_sheet_image(bytes, &image.image_path) {
            images.insert(image.image_path.clone(), data);
        }
    }
    Ok((worksheet, images))
}

fn parse_word(bytes: Vec<u8>, format: Format) -> Result<ParsedDocument, String> {
    let legacy = format.is_legacy();
    let document = if legacy {
        parse_legacy_doc(&bytes)?
    } else {
        docx_parser::parse_docx_model_native(&bytes)?
    };
    let list = layout_document(&document, &ApproxMeasurer);
    let mut images = HashMap::new();
    for page in &list.pages {
        for cmd in &page.commands {
            if let DrawCmd::ImagePath { path, .. } = cmd
                && !images.contains_key(path)
                && let Ok(data) = extract_document_image(&bytes, path, legacy)
            {
                images.insert(path.clone(), data);
            }
        }
    }
    Ok(ParsedDocument { document, images })
}

fn parse_deck(bytes: Vec<u8>, format: Format) -> Result<ParsedDeck, String> {
    let legacy = format.is_legacy();
    let presentation = if legacy {
        parse_legacy_ppt(&bytes)?
    } else {
        pptx_parser::parse_pptx_model_native(&bytes)?
    };
    let list = layout_presentation(&presentation, &ApproxMeasurer);
    let mut images = HashMap::new();
    for page in &list.pages {
        for cmd in &page.commands {
            if let DrawCmd::ImagePath { path, .. } = cmd
                && !images.contains_key(path)
                && let Ok(data) = extract_deck_image(&bytes, path, legacy)
            {
                images.insert(path.clone(), data);
            }
        }
    }
    Ok(ParsedDeck {
        presentation,
        images,
    })
}

fn parse_legacy_workbook(
    bytes: &[u8],
) -> Result<(xlsx_model::Workbook, Styles, Vec<SharedString>), String> {
    #[cfg(feature = "legacy")]
    {
        let parsed = legacy_office_parser::parse_xls_workbook_native(bytes)?;
        Ok((parsed.workbook, parsed.styles, parsed.shared_strings))
    }
    #[cfg(not(feature = "legacy"))]
    {
        let _ = bytes;
        Err("legacy Excel files are not enabled in this build".into())
    }
}

fn parse_legacy_sheet(bytes: &[u8], sheet_index: u32, name: &str) -> Result<Worksheet, String> {
    #[cfg(feature = "legacy")]
    {
        legacy_office_parser::parse_xls_sheet_native(bytes, sheet_index, name)
    }
    #[cfg(not(feature = "legacy"))]
    {
        let _ = (bytes, sheet_index, name);
        Err("legacy Excel files are not enabled in this build".into())
    }
}

fn parse_legacy_doc(bytes: &[u8]) -> Result<docx_model::Document, String> {
    #[cfg(feature = "legacy")]
    {
        legacy_office_parser::parse_doc_model_native(bytes)
    }
    #[cfg(not(feature = "legacy"))]
    {
        let _ = bytes;
        Err("legacy Word files are not enabled in this build".into())
    }
}

fn parse_legacy_ppt(bytes: &[u8]) -> Result<pptx_model::Presentation, String> {
    #[cfg(feature = "legacy")]
    {
        legacy_office_parser::parse_ppt_model_native(bytes)
    }
    #[cfg(not(feature = "legacy"))]
    {
        let _ = bytes;
        Err("legacy PowerPoint files are not enabled in this build".into())
    }
}

fn extract_sheet_image(bytes: &[u8], path: &str) -> Result<Vec<u8>, String> {
    if sniff_container(bytes) == Container::Ole {
        #[cfg(feature = "legacy")]
        {
            return legacy_office_parser::extract_xls_image_native(bytes, path);
        }
        #[cfg(not(feature = "legacy"))]
        {
            let _ = path;
            return Err("legacy Excel files are not enabled in this build".into());
        }
    }
    xlsx_parser::extract_image(bytes, path, Some(MAX_PART_BYTES), None)
}

fn extract_document_image(bytes: &[u8], path: &str, legacy: bool) -> Result<Vec<u8>, String> {
    if legacy {
        #[cfg(feature = "legacy")]
        {
            return legacy_office_parser::extract_doc_image_native(bytes, path);
        }
        #[cfg(not(feature = "legacy"))]
        {
            let _ = (bytes, path);
            return Err("legacy Word files are not enabled in this build".into());
        }
    }
    docx_parser::extract_image(bytes, path, Some(MAX_PART_BYTES), None)
}

fn extract_deck_image(bytes: &[u8], path: &str, legacy: bool) -> Result<Vec<u8>, String> {
    if legacy {
        #[cfg(feature = "legacy")]
        {
            return legacy_office_parser::extract_ppt_image_native(bytes, path);
        }
        #[cfg(not(feature = "legacy"))]
        {
            let _ = (bytes, path);
            return Err("legacy PowerPoint files are not enabled in this build".into());
        }
    }
    pptx_parser::extract_image(bytes, path, Some(MAX_PART_BYTES), None)
}

fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        format!("parser panicked: {message}")
    } else if let Some(message) = payload.downcast_ref::<String>() {
        format!("parser panicked: {message}")
    } else {
        "parser panicked".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use miruoffice_core::OLE_MAGIC;

    #[test]
    fn rejects_unknown_and_mismatch() {
        assert!(detect_format("a.pdf", b"PK\x03\x04").is_err());
        assert!(detect_format("a.xlsx", b"%PDF-").is_err());
        assert!(detect_format("a.xlsx", b"PK\x03\x04").is_ok());
    }

    #[test]
    fn matches_extension_and_magic() {
        assert_eq!(
            detect_format("book.xlsx", b"PK\x03\x04rest").unwrap(),
            Format::Xlsx
        );
        assert_eq!(
            detect_format("deck.pptx", b"PK\x03\x04rest").unwrap(),
            Format::Pptx
        );
        assert_eq!(
            detect_format("note.docx", b"PK\x03\x04rest").unwrap(),
            Format::Docx
        );
        assert!(detect_format("book.xlsx", &OLE_MAGIC).is_err());
        assert!(detect_format("book.xlsb", b"PK\x03\x04rest").is_err());
    }

    #[test]
    fn parser_panic_becomes_error() {
        let err = match parse_document(b"not-a-zip".to_vec(), Format::Xlsx) {
            Ok(_) => panic!("garbage xlsx must fail"),
            Err(err) => err,
        };
        assert!(!err.is_empty());
    }
}
