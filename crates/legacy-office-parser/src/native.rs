//! Native (non-WASM) entry points over the internal direct projection sessions.
//!
//! Upstream exposes DOC/XLS/PPT only through `wasm_bindgen` constructors and
//! JSON pull cursors (`LegacyDocDocument`, `LegacyXlsWorkbook`,
//! `LegacyPptPresentation`). Those wrappers copy JS bytes, then call:
//! - DOC: `doc::direct_model` → `docx_model::Document`
//! - XLS: `xls::direct::DirectSession` bootstrap / `projected_sheet`
//! - PPT: `ppt::direct_session::DirectSession::slide`
//!
//! This module keeps that projection path and returns the typed models the
//! MiruOffice layouts already consume. Parsing logic is unchanged.

use crate::cfb::CompoundFile;

/// Implementation heap-retention policy used by the former WASM DOC constructor.
#[cfg(feature = "direct-doc")]
const MAX_DIRECT_DOC_MODEL_BYTES: usize = 256 * 1024 * 1024;

/// Approximate Normal-font maximum digit width used when drawings need a host
/// measurement. Marked approximate so unplaceable anchors are omitted with a
/// warning instead of rejecting the workbook.
#[cfg(feature = "direct-xls")]
const APPROXIMATE_MAX_DIGIT_WIDTH: f64 = 7.0;

/// Project a Word 97-2003 `.doc` into the shared DOCX document model.
#[cfg(feature = "direct-doc")]
pub fn parse_doc_model_native(data: &[u8]) -> Result<docx_model::Document, String> {
    let cfb = CompoundFile::open(data).map_err(crate::rejection::unsupported)?;
    let result = crate::doc::direct_model(&cfb, MAX_DIRECT_DOC_MODEL_BYTES)?;
    Ok(result.document)
}

/// Extract one DOC picture by the `legacy-doc/image/N` key stored on the model.
#[cfg(feature = "direct-doc")]
pub fn extract_doc_image_native(data: &[u8], key: &str) -> Result<Vec<u8>, String> {
    let cfb = CompoundFile::open(data).map_err(crate::rejection::unsupported)?;
    let result = crate::doc::direct_model(&cfb, MAX_DIRECT_DOC_MODEL_BYTES)?;
    result
        .resources
        .into_iter()
        .find(|resource| resource.key == key)
        .map(|resource| resource.bytes)
        .ok_or_else(|| "unknown DOC direct resource key".to_string())
}

/// Workbook overview plus the styles and shared strings layout needs.
#[cfg(feature = "direct-xls")]
pub fn parse_xls_workbook_native(data: &[u8]) -> Result<xlsx_model::ParsedWorkbook, String> {
    let mut session = open_xls_session(data)?;
    session.bootstrap()
}

/// Project one BIFF8 worksheet by 0-based index and expected sheet name.
#[cfg(feature = "direct-xls")]
pub fn parse_xls_sheet_native(
    data: &[u8],
    sheet_index: u32,
    name: &str,
) -> Result<xlsx_model::Worksheet, String> {
    let mut session = open_xls_session(data)?;
    session.bootstrap()?;
    session.take_projected_sheet(sheet_index as usize, name)
}

/// Extract one XLS picture by the `legacy-xls/image/N` key stored on the sheet.
#[cfg(feature = "direct-xls")]
pub fn extract_xls_image_native(data: &[u8], key: &str) -> Result<Vec<u8>, String> {
    let mut session = open_xls_session(data)?;
    session.bootstrap()?;
    session.resource(key).map(|bytes| bytes.to_vec())
}

#[cfg(feature = "direct-xls")]
fn open_xls_session(data: &[u8]) -> Result<crate::xls::direct::DirectSession, String> {
    let cfb = CompoundFile::open(data).map_err(crate::rejection::unsupported)?;
    let mut session = crate::xls::direct::DirectSession::new(&cfb)?;
    if session.requires_measurement_decision() {
        session.configure_host_layout(Some(APPROXIMATE_MAX_DIGIT_WIDTH), true)?;
    }
    Ok(session)
}

/// Project a PowerPoint 97-2003 `.ppt` into the shared PPTX presentation model.
#[cfg(feature = "direct-ppt")]
pub fn parse_ppt_model_native(data: &[u8]) -> Result<pptx_model::Presentation, String> {
    let mut session = open_ppt_session(data)?;
    let (slide_width, slide_height) = session.size();
    let slide_count = session.slide_count();
    let mut slides = Vec::new();
    slides
        .try_reserve_exact(slide_count)
        .map_err(|_| "PowerPoint slide allocation failed".to_string())?;
    for index in 0..slide_count {
        slides.push(session.slide(index)?);
    }
    let link_colors = session.hyperlink_colors();
    Ok(pptx_model::Presentation {
        slide_width: i64::from(slide_width),
        slide_height: i64::from(slide_height),
        slides,
        default_text_color: None,
        major_font: None,
        minor_font: None,
        hlink_color: link_colors.as_ref().map(|colors| colors.0.clone()),
        fol_hlink_color: link_colors.map(|colors| colors.1),
    })
}

/// Extract one PPT picture by the `legacy-ppt/image/N` key stored on the model.
#[cfg(feature = "direct-ppt")]
pub fn extract_ppt_image_native(data: &[u8], key: &str) -> Result<Vec<u8>, String> {
    let mut session = open_ppt_session(data)?;
    // Media admission happens while slides are projected.
    for index in 0..session.slide_count() {
        let _ = session.slide(index)?;
    }
    session
        .resource(key)
        .map(|resource| resource.bytes.to_vec())
}

#[cfg(feature = "direct-ppt")]
fn open_ppt_session(data: &[u8]) -> Result<crate::ppt::direct_session::DirectSession, String> {
    let cfb = CompoundFile::open(data).map_err(crate::rejection::unsupported)?;
    crate::ppt::direct_session::DirectSession::new(&cfb)
}

#[cfg(test)]
mod tests {
    use std::panic::{catch_unwind, AssertUnwindSafe};

    fn rejects_without_panic(parse: impl FnOnce() + std::panic::UnwindSafe) {
        let result = catch_unwind(AssertUnwindSafe(parse));
        assert!(result.is_ok(), "parser panicked on garbage bytes");
    }

    #[cfg(feature = "direct-doc")]
    #[test]
    fn parse_doc_rejects_garbage_without_panic() {
        rejects_without_panic(|| {
            let err = super::parse_doc_model_native(b"not a doc").unwrap_err();
            assert!(!err.is_empty());
        });
        rejects_without_panic(|| {
            let err = super::parse_doc_model_native(&[0u8; 64]).unwrap_err();
            assert!(!err.is_empty());
        });
    }

    #[cfg(feature = "direct-xls")]
    #[test]
    fn parse_xls_rejects_garbage_without_panic() {
        rejects_without_panic(|| {
            let err = super::parse_xls_workbook_native(b"not an xls").unwrap_err();
            assert!(!err.is_empty());
        });
        rejects_without_panic(|| {
            let err = super::parse_xls_sheet_native(&[0u8; 64], 0, "Sheet1").unwrap_err();
            assert!(!err.is_empty());
        });
    }

    #[cfg(feature = "direct-ppt")]
    #[test]
    fn parse_ppt_rejects_garbage_without_panic() {
        rejects_without_panic(|| {
            let err = super::parse_ppt_model_native(b"not a ppt").unwrap_err();
            assert!(!err.is_empty());
        });
        rejects_without_panic(|| {
            let err = super::parse_ppt_model_native(&[0u8; 64]).unwrap_err();
            assert!(!err.is_empty());
        });
    }
}
