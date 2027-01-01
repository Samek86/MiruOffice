//! Paint a MiruOffice [`DisplayList`] with GPUI.
//!
//! # Embedding in a host (Tetra)
//!
//! `miruoffice-gpui` is the crate a host links. Call [`open_document`] with
//! the file bytes and name; the returned [`OfficeView`] entity detects the
//! format, parses on a background executor, and paints Word pages, Excel
//! sheets, or PowerPoint slides internally. Zoom, scroll, sheet tabs, slide
//! navigation, and text selection (drag, Ctrl+C / Ctrl+A) stay inside.
//!
//! Zoom rule (user instruction, repeated): every format zooms in the
//! preview pane, Quick Look, and the full viewer window alike, and
//! Ctrl+wheel up zooms in while Ctrl+wheel down zooms out. Pinch and
//! Ctrl+= / Ctrl+- / Ctrl+0 zoom the same way. See `zoom.rs`; do not
//! reimplement the sign per view.
//!
//! ```rust,no_run
//! use gpui::{prelude::*, Context, IntoElement, ParentElement, Render, Styled, Window, div};
//! use miruoffice_gpui::open_document;
//!
//! struct Preview {
//!     office: gpui::Entity<miruoffice_gpui::OfficeView>,
//! }
//!
//! impl Preview {
//!     fn open(bytes: Vec<u8>, name: &str, cx: &mut Context<Self>) -> Result<Self, String> {
//!         Ok(Self {
//!             office: open_document(bytes, name, cx)?,
//!         })
//!     }
//! }
//!
//! impl Render for Preview {
//!     fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
//!         div().size_full().child(self.office.clone())
//!     }
//! }
//! ```
//!
//! In a preview pane, call [`open_document_embedded`] instead: it never
//! takes the keyboard on its own and fits Word pages to the pane's width.
//!
//! Disable legacy `.doc` / `.xls` / `.ppt` with
//! `default-features = false` on this crate. The `legacy` feature is on by
//! default.
//!
//! Hosts that already produce a display list can still construct
//! [`SheetView`], [`PageView`], or [`SlideView`] directly.
//!
//! Typical lower-level host flow:
//!
//! 1. Parse the workbook and lay out the active sheet with a
//!    [`GpuiMeasurer`] so column widths and wrapping use real font metrics
//!    *before* paint. Construct the measurer from
//!    `window.text_system().clone()` once a window exists.
//! 2. Create a [`SheetView`] entity with that display list:
//!    `cx.new(|cx| SheetView::new(list, cx))`.
//! 3. Feed embedded pictures with [`SheetView::set_image_bytes`] keyed by
//!    the package path layout stored on [`miruoffice_core::DrawCmd::ImagePath`].
//!    Failed decode paints a placeholder rectangle.
//! 4. Place the `SheetView` entity in the host tree. It handles wheel
//!    scroll, Ctrl+wheel zoom (wheel up zooms in), and drag text selection.
//! 5. Optionally add a [`SheetTabBar`] and switch sheets in the click
//!    callback by laying out the newly selected sheet and calling
//!    [`SheetView::set_display_list`].
//!
//! The crate depends on `gpui` (`gpui-pre` 0.3.14) only — no GPUI Kit.
//!
//! # Paint mapping
//!
//! | Display list | GPUI |
//! |---|---|
//! | filled / stroked rects | `paint_quad` |
//! | lines and paths | `paint_path` (`PathBuilder` fill or stroke) |
//! | dashed strokes | `PathBuilder::dash_array` |
//! | text runs | `WindowTextSystem::shape_line` + `ShapedLine::paint` |
//! | images | decode PNG/JPEG/GIF, then `paint_image` |
//!
//! Viewport culling skips commands whose bounds lie fully outside the
//! visible page rectangle.
//!
//! # API gaps
//!
//! - **Rotation:** `ShapedLine::paint` has no transform argument
//!   (`text_system/line.rs` lines 107–115). `Window::paint_glyph` writes
//!   `TransformationMatrix::unit()` onto every sprite (`window.rs` lines
//!   5351–5363). `paint_quad` / `paint_path` take no matrix (`window.rs`
//!   5112, 5224). `with_content_mask` only intersects axis-aligned bounds
//!   (`window.rs` 4591–4604). `paint_svg` is the only paint path that
//!   accepts a `TransformationMatrix`, and it draws SVG, not shaped text.
//!   Rotated runs therefore place each shaped glyph upright along the
//!   rotated baseline (`paint_glyph` per glyph). Quarter-turns space those
//!   upright glyphs by one em so they do not overlap.
//! - **Image decode:** GPUI's own decoders are crate-private; this crate
//!   decodes bytes with the `image` crate (PNG, JPEG, GIF). Other formats
//!   fall back to a placeholder.
//! - **Dash:** supported through `PathBuilder::dash_array`.

mod load;
mod measure;
mod office_view;
mod page_view;
mod paint;
mod selection;
mod sheet_view;
mod slide_view;
mod tabs;
mod zoom;

pub use load::referenced_sheets;
pub use measure::GpuiMeasurer;
pub use office_view::{OfficeView, open_document, open_document_embedded};
pub use page_view::PageView;
pub use paint::{
    ImageTable, PaintFrame, PaintPage, decode_image, paint_display_list, paint_page, to_hsla,
};
pub use selection::{Selection, TextPos, paint_selection};
pub use sheet_view::SheetView;
pub use slide_view::SlideView;
pub use tabs::{SheetTab, SheetTabBar};

pub use miruoffice_core::{DisplayList, DrawCmd};
pub use miruoffice_layout::TextMeasurer;
