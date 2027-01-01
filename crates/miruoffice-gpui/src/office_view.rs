//! [`OfficeView`]: one entity a host embeds for Word, Excel, or PowerPoint.

use gpui::{
    App, AppContext, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled,
    Window, div, prelude::*, rgb,
};
use miruoffice_core::Format;
use miruoffice_layout::{LayoutContext, layout_document, layout_presentation, layout_sheet_with};
use xlsx_model::{SharedString as XlsxSharedString, Styles, Worksheet};

use crate::load::{self, Parsed, ParsedDeck, ParsedDocument, ParsedSheet, ParsedWorkbook};
use crate::measure::GpuiMeasurer;
use crate::page_view::PageView;
use crate::sheet_view::SheetView;
use crate::slide_view::SlideView;
use crate::tabs::{SheetTab, SheetTabBar};

/// Open `bytes` as a document named `file_name` and return an [`OfficeView`].
///
/// Format comes from the extension plus [`miruoffice_core::sniff_container`].
/// File-size and part-size caps run before parse. Parsing runs on the
/// background executor; layout runs on the UI thread once a window exists so
/// [`GpuiMeasurer`] can use real font metrics. Parse failures become an error
/// surface inside the view.
pub fn open_document(
    bytes: Vec<u8>,
    file_name: &str,
    cx: &mut impl AppContext,
) -> Result<Entity<OfficeView>, String> {
    open(bytes, file_name, false, cx)
}

/// Like [`open_document`], for a host's preview pane or Quick Look: the view
/// never takes the keyboard on its own (a slide view would trap the host
/// list's arrows and Space), and Word pages fit the pane's width instead of
/// running off its right edge. Clicking the view still focuses it, so slide
/// keys and text selection work once the user is in it.
pub fn open_document_embedded(
    bytes: Vec<u8>,
    file_name: &str,
    cx: &mut impl AppContext,
) -> Result<Entity<OfficeView>, String> {
    open(bytes, file_name, true, cx)
}

fn open(
    bytes: Vec<u8>,
    file_name: &str,
    embedded: bool,
    cx: &mut impl AppContext,
) -> Result<Entity<OfficeView>, String> {
    let format = load::detect_format(file_name, &bytes)?;
    let name = file_name.to_string();
    Ok(cx.new(|cx| OfficeView::start(bytes, name, format, embedded, cx)))
}

/// Host-facing viewer. Renders the matching sheet, page, or slide surface
/// internally, including zoom, scroll, sheet tabs, and slide navigation.
pub struct OfficeView {
    embedded: bool,
    file_name: SharedString,
    loading: bool,
    error: Option<SharedString>,
    pending: Option<Pending>,
    sheet: Option<SheetState>,
    page_view: Option<Entity<PageView>>,
    slide_view: Option<Entity<SlideView>>,
    sheet_request: u64,
}

struct SheetState {
    view: Entity<SheetView>,
    tabs: Entity<SheetTabBar>,
    bytes: Vec<u8>,
    styles: Styles,
    shared_strings: Vec<XlsxSharedString>,
    sheets: Vec<(u32, String, Option<String>)>,
}

enum Pending {
    Workbook(Box<ParsedWorkbook>),
    Sheet(Box<ParsedSheet>),
    Document(Box<ParsedDocument>),
    Deck(Box<ParsedDeck>),
}

impl OfficeView {
    fn start(
        bytes: Vec<u8>,
        file_name: String,
        format: Format,
        embedded: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            embedded,
            file_name: file_name.into(),
            loading: true,
            error: None,
            pending: None,
            sheet: None,
            page_view: None,
            slide_view: None,
            sheet_request: 0,
        };
        view.spawn_parse(bytes, format, cx);
        view
    }

    /// Current slide and slide count, for a presentation that has laid out;
    /// `None` while loading, on error, or for Word/Excel. A host whose own
    /// keys turn slides (Quick Look page keys) reads this and calls
    /// [`Self::go_to_slide`], since an embedded view does not take the
    /// keyboard until clicked.
    pub fn slide_position(&self, cx: &App) -> Option<(usize, usize)> {
        let view = self.slide_view.as_ref()?.read(cx);
        Some((view.slide_index(), view.slide_count()))
    }

    /// Current zoom of whichever surface is showing (1.0 while loading or
    /// on error). For Word this is the painted zoom, fit included.
    pub fn zoom(&self, cx: &App) -> f32 {
        if let Some(view) = &self.page_view {
            view.read(cx).zoom()
        } else if let Some(view) = &self.slide_view {
            view.read(cx).zoom()
        } else if let Some(state) = &self.sheet {
            state.view.read(cx).zoom()
        } else {
            1.0
        }
    }

    /// Keyboard zoom for a host whose keys reach it before the document
    /// (Quick Look): `Some(steps)` for Ctrl+= / Ctrl+-, `None` for Ctrl+0.
    /// Ctrl+wheel and pinch zoom inside the surface itself — wheel up
    /// zooms in, down zooms out, for Excel, PowerPoint, and Word alike.
    pub fn zoom_by_steps(&mut self, steps: Option<i32>, cx: &mut Context<Self>) {
        if let Some(view) = &self.page_view {
            view.update(cx, |view, cx| {
                view.zoom_by_steps(steps);
                cx.notify();
            });
        } else if let Some(view) = &self.slide_view {
            view.update(cx, |view, cx| {
                view.zoom_by_steps(steps);
                cx.notify();
            });
        } else if let Some(state) = &self.sheet {
            state.view.update(cx, |view, cx| {
                view.zoom_by_steps(steps);
                cx.notify();
            });
        }
        cx.notify();
    }

    /// Shows slide `index` (clamped). False when this is not a laid-out
    /// presentation.
    pub fn go_to_slide(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        let Some(view) = &self.slide_view else {
            return false;
        };
        view.update(cx, |view, cx| {
            view.go_to(index);
            cx.notify();
        });
        cx.notify();
        true
    }

    fn spawn_parse(&mut self, bytes: Vec<u8>, format: Format, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        cx.spawn(async move |this, cx| {
            let parsed = cx
                .background_executor()
                .spawn(async move { load::parse_document(bytes, format) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.finish_parse(parsed, cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn finish_parse(&mut self, parsed: Result<Parsed, String>, cx: &mut Context<Self>) {
        self.loading = false;
        match parsed {
            Ok(Parsed::Workbook(workbook)) => {
                self.pending = Some(Pending::Workbook(workbook));
                self.page_view = None;
                self.slide_view = None;
                self.error = None;
            }
            Ok(Parsed::Document(document)) => {
                self.pending = Some(Pending::Document(document));
                self.sheet = None;
                self.slide_view = None;
                self.error = None;
            }
            Ok(Parsed::Deck(deck)) => {
                self.pending = Some(Pending::Deck(deck));
                self.sheet = None;
                self.page_view = None;
                self.error = None;
            }
            Err(err) => {
                self.error = Some(err.into());
                self.pending = None;
                self.sheet = None;
                self.page_view = None;
                self.slide_view = None;
            }
        }
        cx.notify();
    }

    fn request_sheet(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(state) = self.sheet.as_ref() else {
            return;
        };
        let bytes = state.bytes.clone();
        let sheets = state.sheets.clone();
        self.sheet_request = self.sheet_request.wrapping_add(1);
        let request = self.sheet_request;
        self.loading = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let parsed = cx
                .background_executor()
                .spawn(async move { load::parse_sheet(&bytes, &sheets, index) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.sheet_request != request {
                    return;
                }
                this.loading = false;
                match parsed {
                    Ok(sheet) => {
                        this.pending = Some(Pending::Sheet(Box::new(sheet)));
                        this.error = None;
                    }
                    Err(err) => {
                        this.error = Some(err.into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn layout_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let Some(pending) = self.pending.take() else {
            return;
        };
        let measurer = GpuiMeasurer::from_window(window.text_system().clone());
        match pending {
            Pending::Document(pending) => {
                let list = layout_document(&pending.document, &measurer);
                let embedded = self.embedded;
                if let Some(view) = &self.page_view {
                    view.update(cx, |view, cx| {
                        view.set_display_list(list);
                        view.set_images(pending.images);
                        view.set_fit_width(embedded);
                        view.set_auto_focus(!embedded);
                        cx.notify();
                    });
                } else {
                    let view = cx.new(|cx| {
                        let mut view = PageView::new(list, cx);
                        view.set_images(pending.images);
                        view.set_fit_width(embedded);
                        view.set_auto_focus(!embedded);
                        view
                    });
                    self.page_view = Some(view);
                }
            }
            Pending::Deck(pending) => {
                let list = layout_presentation(&pending.presentation, &measurer);
                let embedded = self.embedded;
                if let Some(view) = &self.slide_view {
                    view.update(cx, |view, cx| {
                        view.set_display_list(list);
                        view.set_images(pending.images);
                        view.set_auto_focus(!embedded);
                        view.set_embedded(embedded);
                        cx.notify();
                    });
                } else {
                    let view = cx.new(|cx| {
                        let mut view = SlideView::new(list, cx);
                        view.set_images(pending.images);
                        view.set_auto_focus(!embedded);
                        view.set_embedded(embedded);
                        view
                    });
                    self.slide_view = Some(view);
                }
            }
            Pending::Workbook(workbook) => {
                if let Err(err) = self.show_workbook(*workbook, &measurer, cx) {
                    self.error = Some(err.into());
                    self.sheet = None;
                }
            }
            Pending::Sheet(sheet) => {
                if let Err(err) = self.show_sheet(*sheet, &measurer, cx) {
                    self.error = Some(err.into());
                }
            }
        }
    }

    fn show_workbook(
        &mut self,
        workbook: ParsedWorkbook,
        measurer: &GpuiMeasurer,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let sheet = ParsedSheet {
            index: workbook.active,
            worksheet: workbook.worksheet,
            images: workbook.images,
            siblings: workbook.siblings,
        };
        self.sheet = Some(SheetState {
            view: cx.new(|cx| {
                SheetView::new(
                    miruoffice_core::DisplayList {
                        kind: miruoffice_core::DocumentKind::Excel,
                        pages: Vec::new(),
                    },
                    cx,
                )
            }),
            tabs: cx.new(|_| SheetTabBar::new(Vec::new(), 0)),
            bytes: workbook.bytes,
            styles: workbook.styles,
            shared_strings: workbook.shared_strings,
            sheets: workbook.sheets,
        });
        self.page_view = None;
        self.slide_view = None;
        self.show_sheet(sheet, measurer, cx)
    }

    fn show_sheet(
        &mut self,
        pending: ParsedSheet,
        measurer: &GpuiMeasurer,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let state = self
            .sheet
            .as_mut()
            .ok_or_else(|| "workbook is not open".to_string())?;
        let other_refs: Vec<&Worksheet> = pending.siblings.iter().collect();
        let (list, _) = layout_sheet_with(
            &pending.worksheet,
            measurer,
            LayoutContext {
                styles: Some(&state.styles),
                shared_strings: &state.shared_strings,
                other_sheets: &other_refs,
            },
        );
        let embedded = self.embedded;
        state.view.update(cx, |view, cx| {
            view.set_auto_focus(!embedded);
            view.set_display_list(list);
            view.set_images(pending.images);
            cx.notify();
        });
        let tabs: Vec<SheetTab> = state
            .sheets
            .iter()
            .map(|(_, name, color)| SheetTab {
                name: name.clone(),
                color: color.clone(),
            })
            .collect();
        let entity = cx.entity().downgrade();
        state.tabs = cx.new(|_| {
            SheetTabBar::new(tabs, pending.index).on_select(move |i, _, cx| {
                let _ = entity.update(cx, |this, cx| {
                    this.request_sheet(i, cx);
                });
            })
        });
        Ok(())
    }
}

impl Render for OfficeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.layout_pending(window, cx);

        let mut root = div()
            .id("office-view")
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0xffffff))
            .text_color(rgb(0x222222));

        if let Some(error) = &self.error
            && self.sheet.is_none()
            && self.page_view.is_none()
            && self.slide_view.is_none()
        {
            return root.child(
                div()
                    .flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .px_4()
                    .child(error.clone()),
            );
        }

        if self.loading
            && self.sheet.is_none()
            && self.page_view.is_none()
            && self.slide_view.is_none()
        {
            return root.child(
                div()
                    .flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .child(SharedString::from(format!("Loading {}…", self.file_name))),
            );
        }

        if let Some(view) = &self.page_view {
            root = root.child(div().flex_1().child(view.clone()));
        }
        if let Some(view) = &self.slide_view {
            root = root.child(div().flex_1().child(view.clone()));
        }
        if let Some(state) = &self.sheet {
            root = root.child(div().flex_1().child(state.view.clone()));
            root = root.child(state.tabs.clone());
        }
        if self.loading {
            root = root.child(
                div()
                    .px_2()
                    .py_1()
                    .text_color(rgb(0x555555))
                    .child("Loading…"),
            );
        } else if let Some(error) = &self.error {
            root = root.child(
                div()
                    .px_2()
                    .py_1()
                    .text_color(rgb(0x8a1c1c))
                    .child(error.clone()),
            );
        }
        root
    }
}
