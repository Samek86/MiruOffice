//! Paint a MiruOffice [`DisplayList`] with GPUI.
//!
//! # Embedding in a host (Tetra)
//!
//! `miruoffice-gpui` is the only crate a host needs to link for painting.
//! Layout stays GPUI-free: the host (or `miruoffice-layout`) produces a
//! [`miruoffice_core::DisplayList`] in page coordinates (points, origin at
//! the top-left of the sheet, y down). Zoom is applied only at paint time.
//!
//! Typical host flow:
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
//!    scroll, Ctrl+wheel zoom (wheel up zooms in), and drag-to-scroll.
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

mod measure;
mod page_view;
mod paint;
mod sheet_view;
mod slide_view;
mod tabs;

pub use measure::GpuiMeasurer;
pub use page_view::PageView;
pub use paint::{
    ImageTable, PaintFrame, PaintPage, decode_image, paint_display_list, paint_page, to_hsla,
};
pub use sheet_view::SheetView;
pub use slide_view::SlideView;
pub use tabs::{SheetTab, SheetTabBar};

pub use miruoffice_core::{DisplayList, DrawCmd};
pub use miruoffice_layout::TextMeasurer;
