//! Headless sheet capture for fidelity testing.
//!
//! `miruoffice --capture <out.png> [--sheet N] [--zoom F] <file.xlsx>`
//! paints the laid-out sheet to a PNG. GPUI can render offscreen when a
//! headless wgpu adapter is available. If that path fails, the process
//! re-execs itself under `xvfb-run` (see `--help`).

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;

use std::collections::HashMap;

use gpui::{
    AnyWindowHandle, AppContext as _, Context, Entity, HeadlessAppContext, IntoElement,
    ParentElement, Render, Styled, Window, canvas, div, px, rgb, size,
};
use miruoffice_core::{DisplayList, Format};
use miruoffice_gpui::{
    GpuiMeasurer, PaintPage, Selection, SheetView, decode_image, paint_page, paint_selection,
};
use miruoffice_layout::{LayoutContext, layout_document, layout_presentation, layout_sheet_with};

use crate::{load_deck, load_document, load_workbook_sheet};

const MAX_CAPTURE_W: f32 = 2400.0;
const MAX_CAPTURE_H: f32 = 1800.0;
const XVFB_ENV: &str = "MIRUOFFICE_CAPTURE_XVFB";

pub struct CaptureArgs {
    pub out: PathBuf,
    pub sheet: Option<usize>,
    pub page: Option<usize>,
    pub zoom: f32,
    pub select_all: bool,
    pub file: PathBuf,
}

pub fn print_help() {
    println!(
        "\
MiruOffice viewer

Usage:
  miruoffice [file.docx|file.doc|file.xlsx|file.xls|file.pptx|file.ppt]
  miruoffice --capture <out.png> [--sheet N] [--page N] [--zoom F] <file>
  miruoffice --help

Capture mode paints one worksheet, Word page, or PowerPoint slide to a PNG
for fidelity testing.
  --capture PATH   write the PNG here
  --sheet N        1-based sheet index (default: first sheet)
  --page N         1-based Word page or PowerPoint slide index (default: first)
  --zoom F         paint zoom (default: 1)
  --select-all     paint with every text run selected (selection highlight)

The PNG is the sheet, page, or slide surface at the given zoom, capped at
2400x1800, on a white background.

Offscreen: GPUI HeadlessAppContext + wgpu, no window.
If offscreen rendering is unavailable, capture re-runs itself under
xvfb-run (a virtual X server). Set MIRUOFFICE_CAPTURE_XVFB=1 to skip
the re-exec when already inside xvfb-run."
    );
}

pub fn parse_args(args: &[String]) -> Result<Option<CaptureArgs>, String> {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_help();
        std::process::exit(0);
    }
    if !args.iter().any(|a| a == "--capture") {
        return Ok(None);
    }
    let mut out = None;
    let mut sheet = None;
    let mut page = None;
    let mut zoom = 1.0_f32;
    let mut select_all = false;
    let mut file = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--capture" => {
                i += 1;
                out = Some(PathBuf::from(
                    args.get(i).ok_or("--capture needs a PNG path")?,
                ));
            }
            "--sheet" => {
                i += 1;
                let n: usize = args
                    .get(i)
                    .ok_or("--sheet needs a 1-based index")?
                    .parse()
                    .map_err(|_| "--sheet must be a positive integer")?;
                if n == 0 {
                    return Err("--sheet is 1-based".into());
                }
                sheet = Some(n);
            }
            "--page" => {
                i += 1;
                let n: usize = args
                    .get(i)
                    .ok_or("--page needs a 1-based index")?
                    .parse()
                    .map_err(|_| "--page must be a positive integer")?;
                if n == 0 {
                    return Err("--page is 1-based".into());
                }
                page = Some(n);
            }
            "--zoom" => {
                i += 1;
                zoom = args
                    .get(i)
                    .ok_or("--zoom needs a number")?
                    .parse()
                    .map_err(|_| "--zoom must be a number")?;
                if !(zoom.is_finite() && zoom > 0.0) {
                    return Err("--zoom must be a positive number".into());
                }
            }
            "--select-all" => select_all = true,
            other if other.starts_with('-') => {
                return Err(format!("unknown flag {other}"));
            }
            other => {
                if file.is_some() {
                    return Err("capture takes a single workbook path".into());
                }
                file = Some(PathBuf::from(other));
            }
        }
        i += 1;
    }
    Ok(Some(CaptureArgs {
        out: out.ok_or("--capture needs a PNG path")?,
        sheet,
        page,
        zoom,
        select_all,
        file: file.ok_or("capture needs a document path")?,
    }))
}

pub fn run_capture(args: CaptureArgs) -> Result<(), String> {
    match capture_offscreen(&args) {
        Ok(()) => Ok(()),
        Err(offscreen_err) => {
            if std::env::var_os(XVFB_ENV).is_some() {
                return Err(format!(
                    "offscreen capture failed under xvfb-run: {offscreen_err}"
                ));
            }
            eprintln!("offscreen capture unavailable ({offscreen_err}); retrying under xvfb-run");
            reexec_under_xvfb()
        }
    }
}

fn reexec_under_xvfb() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let screen = ["-screen", "0", "2400x1800x24"].join(" ");
    let status = Command::new("xvfb-run")
        .arg("-a")
        .arg("-s")
        .arg(screen)
        .arg(exe)
        .args(std::env::args().skip(1))
        .env(XVFB_ENV, "1")
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .map_err(|e| format!("failed to start xvfb-run: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("xvfb-run capture exited with {status}"))
    }
}

fn capture_offscreen(args: &CaptureArgs) -> Result<(), String> {
    let ext = args
        .file
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_docx = matches!(
        Format::from_extension(&ext),
        Some(Format::Docx | Format::Docm | Format::Doc)
    );
    let is_pptx = matches!(
        Format::from_extension(&ext),
        Some(Format::Pptx | Format::Pptm | Format::Ppt)
    );

    let platform = gpui_platform::current_platform(true);
    let text_system = platform.text_system();
    let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), || {
        gpui_platform::current_headless_renderer()
    });
    let measurer = GpuiMeasurer::from_text_system(cx.text_system().clone());
    let zoom = args.zoom;

    let (window, width, height): (AnyWindowHandle, f32, f32) = if is_docx {
        let loaded = load_document(&args.file)?;
        let list = layout_document(&loaded.document, &measurer);
        let page_index = args.page.unwrap_or(1).saturating_sub(1);
        let page = list.pages.get(page_index).ok_or_else(|| {
            format!(
                "page {} is out of range ({} pages)",
                page_index + 1,
                list.pages.len()
            )
        })?;
        let width = (page.width * zoom).ceil().clamp(1.0, MAX_CAPTURE_W);
        let height = (page.height * zoom).ceil().clamp(1.0, MAX_CAPTURE_H);
        let mut page_list = list.clone();
        page_list.pages = vec![page.clone()];
        let images = loaded.images.clone();
        let window = cx
            .open_window(size(px(width), px(height)), |_, cx| {
                cx.new(|_| CapturePage {
                    list: page_list,
                    images,
                    zoom,
                    select_all: args.select_all,
                })
            })
            .map_err(|e| format!("open headless window: {e}"))?;
        (window.into(), width, height)
    } else if is_pptx {
        let loaded = load_deck(&args.file)?;
        let list = layout_presentation(&loaded.presentation, &measurer);
        let page_index = args.page.unwrap_or(1).saturating_sub(1);
        let page = list.pages.get(page_index).ok_or_else(|| {
            format!(
                "slide {} is out of range ({} slides)",
                page_index + 1,
                list.pages.len()
            )
        })?;
        let width = (page.width * zoom).ceil().clamp(1.0, MAX_CAPTURE_W);
        let height = (page.height * zoom).ceil().clamp(1.0, MAX_CAPTURE_H);
        let mut page_list = list.clone();
        page_list.pages = vec![page.clone()];
        let images = loaded.images.clone();
        let window = cx
            .open_window(size(px(width), px(height)), |_, cx| {
                cx.new(|_| CapturePage {
                    list: page_list,
                    images,
                    zoom,
                    select_all: args.select_all,
                })
            })
            .map_err(|e| format!("open headless window: {e}"))?;
        (window.into(), width, height)
    } else {
        let loaded = load_workbook_sheet(&args.file, args.sheet)?;
        let current = args.sheet.unwrap_or(1).saturating_sub(1);
        // Only sheets named by uncached cross-sheet formulas, as in the
        // embedded loader; parsing every sibling froze many-sheet books.
        let mut others = Vec::new();
        let mut wanted = miruoffice_gpui::referenced_sheets(&loaded.worksheet);
        let mut done: Vec<String> = loaded
            .sheets
            .get(current)
            .map(|(_, name, _)| vec![name.to_ascii_lowercase()])
            .unwrap_or_default();
        while let Some(next) = wanted.pop() {
            let key = next.to_ascii_lowercase();
            if done.contains(&key) {
                continue;
            }
            done.push(key);
            let Some((index, name, _)) = loaded
                .sheets
                .iter()
                .find(|(_, sheet_name, _)| sheet_name.eq_ignore_ascii_case(&next))
            else {
                continue;
            };
            if let Ok(sheet) = xlsx_parser::parse_sheet_model_native(&loaded.bytes, *index, name) {
                wanted.extend(miruoffice_gpui::referenced_sheets(&sheet));
                others.push(sheet);
            }
        }
        let other_refs: Vec<&xlsx_model::Worksheet> = others.iter().collect();
        let (list, _) = layout_sheet_with(
            &loaded.worksheet,
            &measurer,
            LayoutContext {
                styles: Some(&loaded.styles),
                shared_strings: &loaded.shared_strings,
                other_sheets: &other_refs,
            },
        );
        let page = list
            .pages
            .first()
            .ok_or_else(|| "layout produced no page".to_string())?;
        let width = (page.width * zoom).ceil().clamp(1.0, MAX_CAPTURE_W);
        let height = (page.height * zoom).ceil().clamp(1.0, MAX_CAPTURE_H);
        let images = loaded.images.clone();
        let window = cx
            .open_window(size(px(width), px(height)), |_, cx| {
                cx.new(|cx| {
                    let view = cx.new(|cx| {
                        let mut view = SheetView::new(list, cx);
                        view.set_zoom(zoom);
                        if args.select_all {
                            view.select_all();
                        }
                        view.set_images(images);
                        view
                    });
                    CaptureRoot { view }
                })
            })
            .map_err(|e| format!("open headless window: {e}"))?;
        (window.into(), width, height)
    };

    // Test windows default to 2x; force 1x so PNG pixels match the capture size.
    cx.simulate_window_scale_factor_change(window, 1.0);
    cx.run_until_parked();
    cx.update_window(window, |_, window, _| {
        window.refresh();
    })
    .map_err(|e| format!("refresh headless window: {e}"))?;
    cx.run_until_parked();

    let mut image = cx
        .capture_screenshot(window)
        .map_err(|e| format!("screenshot: {e}"))?;
    let want_w = width.round() as u32;
    let want_h = height.round() as u32;
    if image.width() != want_w || image.height() != want_h {
        image = image::imageops::resize(
            &image,
            want_w,
            want_h,
            image::imageops::FilterType::Triangle,
        );
    }
    if let Some(parent) = args.out.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    image
        .save(&args.out)
        .map_err(|e| format!("write {}: {e}", args.out.display()))?;
    let _ = platform;
    Ok(())
}

struct CaptureRoot {
    view: Entity<SheetView>,
}

impl Render for CaptureRoot {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(rgb(0xffffff)).child(self.view.clone())
    }
}

struct CapturePage {
    list: DisplayList,
    images: HashMap<String, Vec<u8>>,
    zoom: f32,
    select_all: bool,
}

impl Render for CapturePage {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let list = self.list.clone();
        let mut table = HashMap::new();
        for (path, bytes) in &self.images {
            if let Some(image) = decode_image(bytes) {
                table.insert(path.clone(), image);
            }
        }
        let zoom = self.zoom;
        let select_all = self.select_all;
        div().size_full().bg(rgb(0xffffff)).child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    if let Some(page) = list.pages.first() {
                        paint_page(
                            PaintPage {
                                page,
                                images: &table,
                                scroll_x: 0.0,
                                scroll_y: 0.0,
                                zoom,
                                canvas: bounds,
                            },
                            window,
                            cx,
                        );
                        if select_all && let Some(sel) = Selection::all(&list) {
                            paint_selection(
                                &list,
                                sel,
                                0,
                                (bounds.origin.x.as_f32(), bounds.origin.y.as_f32()),
                                zoom,
                                window,
                            );
                        }
                    }
                },
            )
            .size_full(),
        )
    }
}
