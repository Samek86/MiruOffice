//! [`PageView`] entity: a vertical stack of Word pages.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, Context, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, PinchEvent, Render,
    RenderImage, ScrollEvent, Styled, Window, canvas, div, fill, point, px, rgb, size,
};
use miruoffice_core::DisplayList;

use crate::paint::{ImageTable, decode_image, paint_page};
use crate::selection::{
    Selection, handle_key, hit_test, paint_selection, run_selection, word_selection,
};
use crate::zoom::{ctrl_wheel_zoom, pinch_zoom, stepped_zoom, zoom_key};

const PAGE_GAP: f32 = 24.0;
const BACKDROP: u32 = 0x6b6b6b;
const SHADOW: u32 = 0x3a3a3a;

/// Interactive page stack. Owns the display list, scroll offset in points,
/// and paint-time zoom.
/// Last painted bounds (x, y, width, height), for mouse hit-testing.
type BoundsCell = Rc<Cell<Option<(f32, f32, f32, f32)>>>;

pub struct PageView {
    display_list: DisplayList,
    images: ImageTable,
    scroll_x: f32,
    scroll_y: f32,
    zoom: f32,
    fit_width: bool,
    user_zoomed: bool,
    drag: Option<(f32, f32, f32, f32)>,
    selection: Option<Selection>,
    selecting: bool,
    auto_focus: bool,
    bounds: BoundsCell,
    focus: FocusHandle,
}

impl PageView {
    pub fn new(display_list: DisplayList, cx: &mut Context<Self>) -> Self {
        Self {
            display_list,
            images: HashMap::new(),
            scroll_x: 0.0,
            scroll_y: 0.0,
            zoom: 1.0,
            fit_width: false,
            user_zoomed: false,
            drag: None,
            selection: None,
            selecting: false,
            auto_focus: true,
            bounds: Rc::new(Cell::new(None)),
            focus: cx.focus_handle(),
        }
    }

    pub fn set_display_list(&mut self, display_list: DisplayList) {
        self.display_list = display_list;
        self.scroll_x = 0.0;
        self.scroll_y = 0.0;
        self.user_zoomed = false;
        self.selection = None;
        self.selecting = false;
    }

    pub fn set_image_bytes(&mut self, path: impl Into<String>, bytes: &[u8]) {
        if let Some(image) = decode_image(bytes) {
            self.images.insert(path.into(), image);
        }
    }

    pub fn set_images(&mut self, images: HashMap<String, Vec<u8>>) {
        self.images.clear();
        for (path, bytes) in images {
            self.set_image_bytes(path, &bytes);
        }
    }

    pub fn insert_image(&mut self, path: impl Into<String>, image: Arc<RenderImage>) {
        self.images.insert(path.into(), image);
    }

    /// Select every text run (the Ctrl+A selection).
    pub fn select_all(&mut self) {
        self.selection = Selection::all(&self.display_list);
    }

    /// The currently selected text, if any.
    pub fn selected_text(&self) -> Option<String> {
        self.selection
            .filter(|sel| !sel.is_empty())
            .map(|sel| sel.text(&self.display_list, false))
    }

    /// The zoom actually painted (the fit while fitting, else the set zoom).
    pub fn zoom(&self) -> f32 {
        self.effective_zoom()
    }

    pub fn set_zoom(&mut self, zoom: f32) {
        self.zoom = zoom.clamp(0.1, 8.0);
        self.user_zoomed = true;
    }

    /// Keyboard zoom: `Some(steps)` for Ctrl+= / Ctrl+-, `None` for Ctrl+0
    /// (back to fitting the pane, or 100% when not fitting).
    pub fn zoom_by_steps(&mut self, steps: Option<i32>) {
        match steps {
            Some(steps) => {
                self.zoom = stepped_zoom(self.effective_zoom(), steps, 0.1);
                self.user_zoomed = true;
            }
            None => {
                self.zoom = 1.0;
                self.user_zoomed = false;
            }
        }
        self.clamp_scroll();
    }

    /// Whether rendering takes the keyboard (off when embedded in a preview pane).
    pub fn set_auto_focus(&mut self, auto_focus: bool) {
        self.auto_focus = auto_focus;
    }

    /// Fit the widest page to the view's width (a host's preview pane, where
    /// a page at 100% is wider than the pane and its right side is cut off).
    /// Ctrl+wheel still zooms from the fitted size, and the next document
    /// fits again.
    pub fn set_fit_width(&mut self, fit_width: bool) {
        self.fit_width = fit_width;
    }

    /// The zoom actually painted at `viewport_width`: the fit when fitting
    /// and the user hasn't zoomed, else the set zoom.
    fn zoom_at(&self, viewport_width: f32) -> f32 {
        if self.fit_width && !self.user_zoomed {
            fit_zoom(viewport_width, self.stack_size().0)
        } else {
            self.zoom
        }
    }

    fn effective_zoom(&self) -> f32 {
        match self.bounds.get() {
            Some((_, _, w, _)) => self.zoom_at(w),
            None => self.zoom,
        }
    }

    /// Pixels the stack is shifted right so a stack narrower than the view
    /// sits centered instead of against the left edge.
    fn center_offset(&self, viewport_width: f32, zoom: f32) -> f32 {
        ((viewport_width - self.stack_size().0 * zoom) * 0.5).max(0.0)
    }

    /// Mouse position to (page index, page x, page y). Points in the gap
    /// between pages clamp to the nearest page.
    fn page_point(&self, pos_x: f32, pos_y: f32) -> Option<(usize, f32, f32)> {
        let (ox, oy, w, _) = self.bounds.get()?;
        let zoom = self.zoom_at(w);
        let stack_x = self.scroll_x + (pos_x - ox - self.center_offset(w, zoom)) / zoom;
        let stack_y = self.scroll_y + (pos_y - oy) / zoom;
        let max_w = self
            .display_list
            .pages
            .iter()
            .map(|p| p.width)
            .fold(0.0_f32, f32::max);
        let mut y = PAGE_GAP;
        let mut best: Option<(f32, usize, f32, f32)> = None;
        for (i, page) in self.display_list.pages.iter().enumerate() {
            let x = PAGE_GAP + ((max_w - page.width) / 2.0).max(0.0);
            let dy = if stack_y < y {
                y - stack_y
            } else if stack_y > y + page.height {
                stack_y - (y + page.height)
            } else {
                0.0
            };
            if best.is_none_or(|(d, _, _, _)| dy < d) {
                best = Some((dy, i, stack_x - x, stack_y - y));
            }
            y += page.height + PAGE_GAP;
        }
        best.map(|(_, i, x, y)| (i, x, y))
    }

    fn stack_size(&self) -> (f32, f32) {
        let mut width: f32 = 0.0;
        let mut height: f32 = PAGE_GAP;
        for page in &self.display_list.pages {
            width = width.max(page.width);
            height += page.height + PAGE_GAP;
        }
        (width + PAGE_GAP * 2.0, height.max(PAGE_GAP))
    }

    fn clamp_scroll(&mut self) {
        let (width, height) = self.stack_size();
        let (max_x, max_y) = match self.bounds.get() {
            Some((_, _, w, h)) => {
                let zoom = self.zoom_at(w);
                ((width - w / zoom).max(0.0), (height - h / zoom).max(0.0))
            }
            None => (width.max(0.0), height.max(0.0)),
        };
        self.scroll_x = self.scroll_x.clamp(0.0, max_x);
        self.scroll_y = self.scroll_y.clamp(0.0, max_y);
    }
}

impl Focusable for PageView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for PageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.auto_focus && !self.focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }
        let list = self.display_list.clone();
        let images = self.images.clone();
        let scroll_x = self.scroll_x;
        let scroll_y = self.scroll_y;
        let set_zoom = self.zoom;
        let fitting = self.fit_width && !self.user_zoomed;
        let stack_width = self.stack_size().0;
        let selection = self.selection;
        let bounds_cell = self.bounds.clone();
        div()
            .id("page-view")
            .track_focus(&self.focus)
            .size_full()
            .bg(rgb(BACKDROP))
            .overflow_hidden()
            .cursor_text()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let control =
                    event.keystroke.modifiers.control || event.keystroke.modifiers.platform;
                if control && let Some(steps) = zoom_key(event.keystroke.key.as_str()) {
                    this.zoom_by_steps(steps);
                    cx.notify();
                    return;
                }
                if handle_key(
                    &mut this.selection,
                    &this.display_list,
                    false,
                    event.keystroke.key.as_str(),
                    control,
                    cx,
                ) {
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                let delta = event.delta.pixel_delta(px(16.0));
                if event.modifiers.control {
                    // Ctrl+wheel up zooms in, down zooms out (zoom.rs).
                    if let Some(zoom) =
                        ctrl_wheel_zoom(this.effective_zoom(), delta.y.as_f32(), 0.1)
                    {
                        this.zoom = zoom;
                        this.user_zoomed = true;
                    }
                    this.clamp_scroll();
                } else {
                    let zoom = this.effective_zoom();
                    this.scroll_x -= delta.x.as_f32() / zoom;
                    this.scroll_y -= delta.y.as_f32() / zoom;
                    this.clamp_scroll();
                }
                cx.notify();
            }))
            .on_pinch(cx.listener(|this, event: &PinchEvent, _, cx| {
                this.zoom = pinch_zoom(this.effective_zoom(), event.delta, 0.1);
                this.user_zoomed = true;
                this.clamp_scroll();
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    let Some((page, x, y)) =
                        this.page_point(event.position.x.as_f32(), event.position.y.as_f32())
                    else {
                        return;
                    };
                    let Some(pos) = hit_test(&this.display_list, page, x, y, window) else {
                        this.selection = None;
                        cx.notify();
                        return;
                    };
                    if event.modifiers.shift && this.selection.is_some() {
                        if let Some(sel) = &mut this.selection {
                            sel.head = pos;
                        }
                    } else if event.click_count >= 3 {
                        this.selection = Some(run_selection(&this.display_list, pos));
                    } else if event.click_count == 2 {
                        this.selection = Some(word_selection(&this.display_list, pos));
                    } else {
                        this.selection = Some(Selection {
                            anchor: pos,
                            head: pos,
                        });
                    }
                    this.selecting = true;
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, event: &MouseDownEvent, _, _| {
                    this.drag = Some((
                        event.position.x.as_f32(),
                        event.position.y.as_f32(),
                        this.scroll_x,
                        this.scroll_y,
                    ));
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| {
                    this.selecting = false;
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, _: &MouseUpEvent, _, _| {
                    this.drag = None;
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                if event.pressed_button != Some(MouseButton::Left) {
                    // Released outside the element: no ghost selection follows the
                    // pointer around afterwards.
                    this.selecting = false;
                    this.drag = None;
                    return;
                }
                if let Some((x, y, sx, sy)) = this.drag {
                    let zoom = this.effective_zoom();
                    this.scroll_x = sx - (event.position.x.as_f32() - x) / zoom;
                    this.scroll_y = sy - (event.position.y.as_f32() - y) / zoom;
                    this.clamp_scroll();
                    cx.notify();
                } else if this.selecting {
                    let Some((page, x, y)) =
                        this.page_point(event.position.x.as_f32(), event.position.y.as_f32())
                    else {
                        return;
                    };
                    if let Some(pos) = hit_test(&this.display_list, page, x, y, window)
                        && let Some(sel) = &mut this.selection
                    {
                        sel.head = pos;
                        cx.notify();
                    }
                }
            }))
            .child(
                canvas(
                    move |bounds, _, _| {
                        bounds_cell.set(Some((
                            bounds.origin.x.as_f32(),
                            bounds.origin.y.as_f32(),
                            bounds.size.width.as_f32(),
                            bounds.size.height.as_f32(),
                        )));
                    },
                    move |bounds, _, window, cx| {
                        window.paint_quad(fill(bounds, rgb(BACKDROP)));
                        let zoom = if fitting {
                            fit_zoom(bounds.size.width.as_f32(), stack_width)
                        } else {
                            set_zoom
                        };
                        let center =
                            ((bounds.size.width.as_f32() - stack_width * zoom) * 0.5).max(0.0);
                        let mut y = PAGE_GAP;
                        let max_w = list.pages.iter().map(|p| p.width).fold(0.0_f32, f32::max);
                        for (page_index, page) in list.pages.iter().enumerate() {
                            let x = PAGE_GAP + ((max_w - page.width) / 2.0).max(0.0);
                            let shadow = gpui::Bounds {
                                origin: point(
                                    bounds.origin.x + px(center + (x - scroll_x + 3.0) * zoom),
                                    bounds.origin.y + px((y - scroll_y + 3.0) * zoom),
                                ),
                                size: size(px(page.width * zoom), px(page.height * zoom)),
                            };
                            window.paint_quad(fill(shadow, rgb(SHADOW)));
                            let page_canvas = gpui::Bounds {
                                origin: point(
                                    bounds.origin.x + px(center + (x - scroll_x) * zoom),
                                    bounds.origin.y + px((y - scroll_y) * zoom),
                                ),
                                size: size(px(page.width * zoom), px(page.height * zoom)),
                            };
                            paint_page(
                                crate::paint::PaintPage {
                                    page,
                                    images: &images,
                                    scroll_x: 0.0,
                                    scroll_y: 0.0,
                                    zoom,
                                    canvas: page_canvas,
                                },
                                window,
                                cx,
                            );
                            if let Some(sel) = selection {
                                paint_selection(
                                    &list,
                                    sel,
                                    page_index,
                                    (page_canvas.origin.x.as_f32(), page_canvas.origin.y.as_f32()),
                                    zoom,
                                    window,
                                );
                            }
                            y += page.height + PAGE_GAP;
                        }
                    },
                )
                .size_full(),
            )
    }
}

/// Zoom that fits a stack `stack_width` points wide into `viewport_width`
/// pixels, kept in the same range as a hand-set zoom.
fn fit_zoom(viewport_width: f32, stack_width: f32) -> f32 {
    if viewport_width <= 0.0 || stack_width <= 0.0 {
        return 1.0;
    }
    (viewport_width / stack_width).clamp(0.1, 8.0)
}

#[cfg(test)]
mod tests {
    use super::fit_zoom;

    #[test]
    fn fit_zoom_shrinks_a_page_into_a_narrow_pane() {
        // A 612pt page plus gaps in a 350px preview pane.
        let zoom = fit_zoom(350.0, 660.0);
        assert!((zoom - 350.0 / 660.0).abs() < 1e-6);
        assert!(660.0 * zoom <= 350.0);
    }

    #[test]
    fn fit_zoom_of_nothing_is_one() {
        assert_eq!(fit_zoom(0.0, 660.0), 1.0);
        assert_eq!(fit_zoom(350.0, 0.0), 1.0);
    }
}
