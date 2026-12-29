//! Standalone MiruOffice viewer. Painting lives in `miruoffice-gpui`.

mod capture;
mod styles_json;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gpui::{
    App, Bounds, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled, Window,
    WindowBounds, WindowOptions, div, prelude::*, px, rgb, size,
};
use gpui_platform::application;
use miruoffice_core::DrawCmd;
use miruoffice_core::Format;
use miruoffice_gpui::{GpuiMeasurer, PageView, SheetTab, SheetTabBar, SheetView, SlideView};
use miruoffice_layout::{LayoutContext, layout_document, layout_presentation, layout_sheet_with};
use xlsx_model::{SharedString as XlsxSharedString, SheetVisibility, Styles, Worksheet};

use styles_json::{shared_strings_from_json, styles_from_json};

struct PendingSheet {
    index: usize,
    worksheet: Worksheet,
    images: HashMap<String, Vec<u8>>,
}

struct PendingDoc {
    document: docx_model::Document,
    images: HashMap<String, Vec<u8>>,
}

struct PendingDeck {
    presentation: pptx_model::Presentation,
    images: HashMap<String, Vec<u8>>,
}

struct Viewer {
    path: Option<PathBuf>,
    status: SharedString,
    error: Option<SharedString>,
    loading: bool,
    sheet_view: Option<Entity<SheetView>>,
    page_view: Option<Entity<PageView>>,
    slide_view: Option<Entity<SlideView>>,
    tab_bar: Option<Entity<SheetTabBar>>,
    workbook_bytes: Option<Vec<u8>>,
    styles: Option<Styles>,
    shared_strings: Vec<XlsxSharedString>,
    sheets: Vec<(u32, String, Option<String>)>,
    active: usize,
    pending_sheet: Option<PendingSheet>,
    pending_doc: Option<PendingDoc>,
    pending_deck: Option<PendingDeck>,
    sheet_request: u64,
}

impl Viewer {
    fn new(path: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let mut viewer = Self {
            path: path.clone(),
            status: "ファイルが指定されていません。docx / docm / doc / xlsx / xlsm / xls / pptx / pptm / ppt を開いてください。"
                .into(),
            error: None,
            loading: false,
            sheet_view: None,
            page_view: None,
            slide_view: None,
            tab_bar: None,
            workbook_bytes: None,
            styles: None,
            shared_strings: Vec::new(),
            sheets: Vec::new(),
            active: 0,
            pending_sheet: None,
            pending_doc: None,
            pending_deck: None,
            sheet_request: 0,
        };
        if let Some(path) = path {
            viewer.begin_open(path, cx);
        }
        viewer
    }

    fn begin_open(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.path = Some(path.clone());
        self.loading = true;
        self.error = None;
        self.status = "読み込み中…".into();
        cx.notify();

        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_string();
        cx.spawn(async move |this, cx| {
            let parsed = cx
                .background_executor()
                .spawn(async move { load_any(&path) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.finish_open(ext, parsed, cx);
            });
        })
        .detach();
    }

    fn finish_open(
        &mut self,
        ext: String,
        parsed: Result<LoadedFile, String>,
        cx: &mut Context<Self>,
    ) {
        self.loading = false;
        match Format::from_extension(&ext) {
            Some(
                Format::Xlsx
                | Format::Xlsm
                | Format::Docx
                | Format::Docm
                | Format::Pptx
                | Format::Pptm,
            ) => {}
            Some(Format::Doc | Format::Xls | Format::Ppt) => {
                #[cfg(not(feature = "legacy"))]
                {
                    self.error = Some("この形式はまだ表示できません。".into());
                    self.status = self.error.clone().unwrap();
                    cx.notify();
                    return;
                }
            }
            Some(_) => {
                self.error = Some("この形式はまだ表示できません。".into());
                self.status = self.error.clone().unwrap();
                cx.notify();
                return;
            }
            None => {
                self.error = Some("このファイル形式は開けません。".into());
                self.status = self.error.clone().unwrap();
                cx.notify();
                return;
            }
        }
        match parsed {
            Ok(LoadedFile::Workbook(loaded)) => {
                let loaded = *loaded;
                self.workbook_bytes = Some(loaded.bytes);
                self.styles = Some(loaded.styles);
                self.shared_strings = loaded.shared_strings;
                self.sheets = loaded.sheets;
                self.active = loaded.first_visible;
                self.pending_sheet = Some(PendingSheet {
                    index: loaded.first_visible,
                    worksheet: loaded.worksheet,
                    images: loaded.images,
                });
                self.pending_doc = None;
                self.pending_deck = None;
                self.page_view = None;
                self.slide_view = None;
                self.error = None;
                self.status = "".into();
            }
            Ok(LoadedFile::Document(loaded)) => {
                let loaded = *loaded;
                self.pending_doc = Some(PendingDoc {
                    document: loaded.document,
                    images: loaded.images,
                });
                self.pending_sheet = None;
                self.pending_deck = None;
                self.sheet_view = None;
                self.slide_view = None;
                self.tab_bar = None;
                self.workbook_bytes = None;
                self.error = None;
                self.status = "".into();
            }
            Ok(LoadedFile::Deck(loaded)) => {
                let loaded = *loaded;
                self.pending_deck = Some(PendingDeck {
                    presentation: loaded.presentation,
                    images: loaded.images,
                });
                self.pending_sheet = None;
                self.pending_doc = None;
                self.sheet_view = None;
                self.page_view = None;
                self.tab_bar = None;
                self.workbook_bytes = None;
                self.error = None;
                self.status = "".into();
            }
            Err(err) => {
                self.error = Some(format!("ファイルを開けませんでした: {err}").into());
                self.status = self.error.clone().unwrap();
                self.sheet_view = None;
                self.page_view = None;
                self.slide_view = None;
                self.tab_bar = None;
                self.pending_sheet = None;
                self.pending_doc = None;
                self.pending_deck = None;
            }
        }
        cx.notify();
    }

    fn ensure_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading || self.error.is_some() {
            return;
        }
        if let Some(pending) = self.pending_doc.take() {
            if let Err(err) = self.show_parsed_doc(pending, window, cx) {
                self.error = Some(format!("文書を表示できませんでした: {err}").into());
                self.status = self.error.clone().unwrap();
            }
            return;
        }
        if let Some(pending) = self.pending_deck.take() {
            if let Err(err) = self.show_parsed_deck(pending, window, cx) {
                self.error = Some(format!("スライドを表示できませんでした: {err}").into());
                self.status = self.error.clone().unwrap();
            }
            return;
        }
        let Some(pending) = self.pending_sheet.take() else {
            return;
        };
        if let Err(err) = self.show_parsed_sheet(pending, window, cx) {
            self.error = Some(format!("シートを表示できませんでした: {err}").into());
            self.status = self.error.clone().unwrap();
        }
    }

    fn request_sheet(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(bytes) = self.workbook_bytes.clone() else {
            return;
        };
        let Some((sheet_index, name, _)) = self.sheets.get(index).cloned() else {
            return;
        };
        self.sheet_request = self.sheet_request.wrapping_add(1);
        let request = self.sheet_request;
        self.loading = true;
        self.status = "読み込み中…".into();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let parsed = cx
                .background_executor()
                .spawn(async move { parse_sheet_with_images(&bytes, sheet_index, &name) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.sheet_request != request {
                    return;
                }
                this.loading = false;
                match parsed {
                    Ok((worksheet, images)) => {
                        this.pending_sheet = Some(PendingSheet {
                            index,
                            worksheet,
                            images,
                        });
                        this.error = None;
                        this.status = "".into();
                    }
                    Err(err) => {
                        this.error = Some(format!("シートを表示できませんでした: {err}").into());
                        this.status = this.error.clone().unwrap();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn show_parsed_sheet(
        &mut self,
        pending: PendingSheet,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let measurer = GpuiMeasurer::from_window(window.text_system().clone());
        let styles = self.styles.as_ref();
        let others = if let Some(bytes) = self.workbook_bytes.as_deref() {
            parse_sibling_sheets(bytes, &self.sheets, pending.index)
        } else {
            Vec::new()
        };
        let other_refs: Vec<&Worksheet> = others.iter().collect();
        let (list, _) = layout_sheet_with(
            &pending.worksheet,
            &measurer,
            LayoutContext {
                styles,
                shared_strings: &self.shared_strings,
                other_sheets: &other_refs,
            },
        );
        if let Some(view) = &self.sheet_view {
            view.update(cx, |view, cx| {
                view.set_display_list(list);
                view.set_images(pending.images);
                cx.notify();
            });
        } else {
            let view = cx.new(|cx| {
                let mut view = SheetView::new(list, cx);
                view.set_images(pending.images);
                view
            });
            self.sheet_view = Some(view);
        }
        self.active = pending.index;
        let tabs: Vec<SheetTab> = self
            .sheets
            .iter()
            .map(|(_, name, color)| SheetTab {
                name: name.clone(),
                color: color.clone(),
            })
            .collect();
        let entity = cx.entity().downgrade();
        let bar = cx.new(|_| {
            SheetTabBar::new(tabs, pending.index).on_select(move |i, _, cx| {
                let _ = entity.update(cx, |this, cx| {
                    this.request_sheet(i, cx);
                });
            })
        });
        self.tab_bar = Some(bar);
        Ok(())
    }

    fn show_parsed_doc(
        &mut self,
        pending: PendingDoc,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let measurer = GpuiMeasurer::from_window(window.text_system().clone());
        let list = layout_document(&pending.document, &measurer);
        if let Some(view) = &self.page_view {
            view.update(cx, |view, cx| {
                view.set_display_list(list);
                view.set_images(pending.images);
                cx.notify();
            });
        } else {
            let view = cx.new(|cx| {
                let mut view = PageView::new(list, cx);
                view.set_images(pending.images);
                view
            });
            self.page_view = Some(view);
        }
        Ok(())
    }

    fn show_parsed_deck(
        &mut self,
        pending: PendingDeck,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let measurer = GpuiMeasurer::from_window(window.text_system().clone());
        let list = layout_presentation(&pending.presentation, &measurer);
        if let Some(view) = &self.slide_view {
            view.update(cx, |view, cx| {
                view.set_display_list(list);
                view.set_images(pending.images);
                cx.notify();
            });
        } else {
            let view = cx.new(|cx| {
                let mut view = SlideView::new(list, cx);
                view.set_images(pending.images);
                view
            });
            self.slide_view = Some(view);
        }
        Ok(())
    }
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(path) = &self.path {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("MiruOffice");
            window.set_window_title(&format!("MiruOffice — {name}"));
        } else {
            window.set_window_title("MiruOffice");
        }
        self.ensure_sheet(window, cx);

        let mut root = div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0xffffff))
            .text_color(rgb(0x222222));

        if self.loading
            || (self.sheet_view.is_none()
                && self.page_view.is_none()
                && self.slide_view.is_none()
                && self.pending_sheet.is_none()
                && self.pending_doc.is_none()
                && self.pending_deck.is_none())
        {
            let message = self.error.clone().unwrap_or_else(|| self.status.clone());
            root = root.child(
                div()
                    .flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .child(message),
            );
        } else {
            if let Some(view) = &self.page_view {
                root = root.child(div().flex_1().child(view.clone()));
            }
            if let Some(view) = &self.slide_view {
                root = root.child(div().flex_1().child(view.clone()));
            }
            if let Some(view) = &self.sheet_view {
                root = root.child(div().flex_1().child(view.clone()));
            }
            if let Some(bar) = &self.tab_bar {
                root = root.child(bar.clone());
            }
            let zoom = self
                .page_view
                .as_ref()
                .map(|v| v.read(cx).zoom())
                .or_else(|| self.slide_view.as_ref().map(|v| v.read(cx).zoom()))
                .or_else(|| self.sheet_view.as_ref().map(|v| v.read(cx).zoom()))
                .unwrap_or(1.0);
            let slide_counter = self.slide_view.as_ref().map(|v| {
                let view = v.read(cx);
                format!("{} / {}", view.slide_index() + 1, view.slide_count().max(1))
            });
            root = root.child(div().px_2().py_1().text_color(rgb(0x555555)).child(
                match slide_counter {
                    Some(counter) => format!("{counter}   {:.0}%", zoom * 100.0),
                    None => format!("{:.0}%", zoom * 100.0),
                },
            ));
        }
        root
    }
}

pub(crate) struct LoadedWorkbook {
    bytes: Vec<u8>,
    styles: Styles,
    shared_strings: Vec<XlsxSharedString>,
    sheets: Vec<(u32, String, Option<String>)>,
    first_visible: usize,
    worksheet: Worksheet,
    images: HashMap<String, Vec<u8>>,
}

/// Parse every sheet except `current` so layout can resolve `Sheet2!A1` formulas.
///
/// Capture does the same with `xlsx_parser::parse_sheet_model_native`. The
/// viewer uses `parse_sheet_with_images` so legacy `.xls` siblings parse too.
fn parse_sibling_sheets(
    bytes: &[u8],
    sheets: &[(u32, String, Option<String>)],
    current: usize,
) -> Vec<Worksheet> {
    let mut others = Vec::new();
    for (index, (sheet_index, name, _)) in sheets.iter().enumerate() {
        if index == current {
            continue;
        }
        if let Ok((sheet, _)) = parse_sheet_with_images(bytes, *sheet_index, name) {
            others.push(sheet);
        }
    }
    others
}

fn parse_sheet_with_images(
    bytes: &[u8],
    sheet_index: u32,
    name: &str,
) -> Result<(Worksheet, HashMap<String, Vec<u8>>), String> {
    let worksheet = if miruoffice_core::sniff_container(bytes) == miruoffice_core::Container::Ole {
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

fn extract_sheet_image(bytes: &[u8], path: &str) -> Result<Vec<u8>, String> {
    if miruoffice_core::sniff_container(bytes) == miruoffice_core::Container::Ole {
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
    xlsx_parser::extract_image(bytes, path, None, None)
}

enum LoadedFile {
    Workbook(Box<LoadedWorkbook>),
    Document(Box<LoadedDocument>),
    Deck(Box<LoadedDeck>),
}

pub(crate) struct LoadedDeck {
    pub presentation: pptx_model::Presentation,
    pub images: HashMap<String, Vec<u8>>,
}

pub(crate) struct LoadedDocument {
    pub document: docx_model::Document,
    pub images: HashMap<String, Vec<u8>>,
}

fn load_any(path: &Path) -> Result<LoadedFile, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match Format::from_extension(&ext) {
        Some(Format::Docx | Format::Docm | Format::Doc) => {
            load_document(path).map(|doc| LoadedFile::Document(Box::new(doc)))
        }
        Some(Format::Pptx | Format::Pptm | Format::Ppt) => {
            load_deck(path).map(|deck| LoadedFile::Deck(Box::new(deck)))
        }
        Some(Format::Xlsx | Format::Xlsm | Format::Xlsb | Format::Xls) => {
            load_workbook(path).map(|wb| LoadedFile::Workbook(Box::new(wb)))
        }
        None => Err("unsupported file format".into()),
    }
}

pub(crate) fn load_document(path: &Path) -> Result<LoadedDocument, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > miruoffice_core::MAX_FILE_BYTES {
        return Err("file exceeds the size cap".into());
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let legacy = matches!(Format::from_extension(&ext), Some(Format::Doc));
    let document = if legacy {
        parse_legacy_doc(&bytes)?
    } else {
        docx_parser::parse_docx_model_native(&bytes)?
    };
    let measurer = miruoffice_layout::ApproxMeasurer;
    let list = layout_document(&document, &measurer);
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
    Ok(LoadedDocument { document, images })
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
    docx_parser::extract_image(bytes, path, None, None)
}

pub(crate) fn load_deck(path: &Path) -> Result<LoadedDeck, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > miruoffice_core::MAX_FILE_BYTES {
        return Err("file exceeds the size cap".into());
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let legacy = matches!(Format::from_extension(&ext), Some(Format::Ppt));
    let presentation = if legacy {
        parse_legacy_ppt(&bytes)?
    } else {
        pptx_parser::parse_pptx_model_native(&bytes)?
    };
    let measurer = miruoffice_layout::ApproxMeasurer;
    let list = layout_presentation(&presentation, &measurer);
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
    Ok(LoadedDeck {
        presentation,
        images,
    })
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
    pptx_parser::extract_image(bytes, path, None, None)
}

fn load_workbook(path: &Path) -> Result<LoadedWorkbook, String> {
    load_workbook_inner(path, None, true)
}

/// Load a workbook and one sheet. `sheet` is 1-based; `None` means the first
/// sheet when `prefer_visible` is false, otherwise the first visible sheet.
pub(crate) fn load_workbook_sheet(
    path: &Path,
    sheet: Option<usize>,
) -> Result<LoadedWorkbook, String> {
    load_workbook_inner(path, sheet, false)
}

fn load_workbook_inner(
    path: &Path,
    sheet: Option<usize>,
    prefer_visible: bool,
) -> Result<LoadedWorkbook, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > miruoffice_core::MAX_FILE_BYTES {
        return Err("file exceeds the size cap".into());
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let (workbook, styles, shared_strings) =
        if matches!(Format::from_extension(&ext), Some(Format::Xls)) {
            parse_legacy_workbook(&bytes)?
        } else {
            let json = xlsx_parser::parse_xlsx(&bytes, None, None)?;
            let value: serde_json::Value =
                serde_json::from_slice(&json).map_err(|e| e.to_string())?;
            let workbook = xlsx_parser::parse_workbook_model_native(&bytes)?;
            let styles = styles_from_json(value.get("styles").unwrap_or(&serde_json::Value::Null));
            let shared_strings = shared_strings_from_json(
                value
                    .get("sharedStrings")
                    .unwrap_or(&serde_json::Value::Null),
            );
            (workbook, styles, shared_strings)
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
    let active = if let Some(n) = sheet {
        let index = n.saturating_sub(1);
        if index >= sheets.len() {
            return Err(format!(
                "sheet {n} is out of range ({} sheets)",
                sheets.len()
            ));
        }
        index
    } else if prefer_visible {
        first_visible
    } else {
        0
    };
    let (sheet_index, name, _) = sheets
        .get(active)
        .cloned()
        .ok_or_else(|| "sheet missing".to_string())?;
    let (worksheet, images) = parse_sheet_with_images(&bytes, sheet_index, &name)?;
    Ok(LoadedWorkbook {
        bytes,
        styles,
        shared_strings,
        sheets,
        first_visible: active,
        worksheet,
        images,
    })
}

fn parse_legacy_workbook(
    bytes: &[u8],
) -> Result<(xlsx_model::Workbook, Styles, Vec<XlsxSharedString>), String> {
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

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    match capture::parse_args(&raw) {
        Ok(Some(args)) => {
            if let Err(err) = capture::run_capture(args) {
                eprintln!("{err}");
                std::process::exit(1);
            }
            return;
        }
        Ok(None) => {}
        Err(err) => {
            eprintln!("{err}");
            capture::print_help();
            std::process::exit(2);
        }
    }
    let path = raw.first().map(PathBuf::from);
    application().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1280.0), px(800.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("MiruOffice".into()),
                    appears_transparent: false,
                    traffic_light_position: None,
                }),
                ..Default::default()
            },
            |_, cx| cx.new(|cx| Viewer::new(path.clone(), cx)),
        )
        .expect("open MiruOffice window");
        cx.activate(true);
    });
}
