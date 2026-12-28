//! Headless sheet capture for fidelity testing.
//!
//! `miruoffice --capture <out.png> [--sheet N] [--zoom F] <file.xlsx>`
//! paints the laid-out sheet to a PNG. GPUI can render offscreen when a
//! headless wgpu adapter is available. If that path fails, the process
//! re-execs itself under `xvfb-run` (see `--help`).

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;

use gpui::{
    AppContext as _, Context, Entity, HeadlessAppContext, IntoElement, ParentElement, Render,
    Styled, Window, div, px, rgb, size,
};
use miruoffice_gpui::{GpuiMeasurer, SheetView};
use miruoffice_layout::{LayoutContext, layout_sheet_with};

use crate::load_workbook_sheet;

const MAX_CAPTURE_W: f32 = 2400.0;
const MAX_CAPTURE_H: f32 = 1800.0;
const XVFB_ENV: &str = "MIRUOFFICE_CAPTURE_XVFB";

pub struct CaptureArgs {
    pub out: PathBuf,
    pub sheet: Option<usize>,
    pub zoom: f32,
    pub file: PathBuf,
}

pub fn print_help() {
    println!(
        "\
MiruOffice viewer

Usage:
  miruoffice [file.xlsx]
  miruoffice --capture <out.png> [--sheet N] [--zoom F] <file.xlsx>
  miruoffice --help

Capture mode paints one worksheet to a PNG for fidelity testing.
  --capture PATH   write the sheet PNG here
  --sheet N        1-based sheet index (default: first sheet)
  --zoom F         paint zoom (default: 1)

The PNG is the sheet surface at the given zoom, capped at 2400x1800,
on a white background.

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
    let mut zoom = 1.0_f32;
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
        zoom,
        file: file.ok_or("capture needs a workbook path")?,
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
    let loaded = load_workbook_sheet(&args.file, args.sheet)?;
    let platform = gpui_platform::current_platform(true);
    let text_system = platform.text_system();
    let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), || {
        gpui_platform::current_headless_renderer()
    });

    let measurer = GpuiMeasurer::from_text_system(cx.text_system().clone());
    let (list, _) = layout_sheet_with(
        &loaded.worksheet,
        &measurer,
        LayoutContext {
            styles: Some(&loaded.styles),
            shared_strings: &loaded.shared_strings,
        },
    );
    let page = list
        .pages
        .first()
        .ok_or_else(|| "layout produced no page".to_string())?;
    let zoom = args.zoom;
    let width = (page.width * zoom).ceil().clamp(1.0, MAX_CAPTURE_W);
    let height = (page.height * zoom).ceil().clamp(1.0, MAX_CAPTURE_H);

    let images = loaded.images.clone();
    let window = cx
        .open_window(size(px(width), px(height)), |_, cx| {
            cx.new(|cx| {
                let view = cx.new(|cx| {
                    let mut view = SheetView::new(list, cx);
                    view.set_zoom(zoom);
                    view.set_images(images);
                    view
                });
                CaptureRoot { view }
            })
        })
        .map_err(|e| format!("open headless window: {e}"))?;

    // Test windows default to 2x; force 1x so PNG pixels match the capture size.
    cx.simulate_window_scale_factor_change(window.into(), 1.0);
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, _| {
        window.refresh();
    })
    .map_err(|e| format!("refresh headless window: {e}"))?;
    cx.run_until_parked();

    let mut image = cx
        .capture_screenshot(window.into())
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
