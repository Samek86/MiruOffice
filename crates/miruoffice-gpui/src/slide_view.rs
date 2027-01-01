//! [`SlideView`] entity: one PowerPoint slide fit to the window.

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

const BACKDROP: u32 = 0x2b2b2b;
const COUNTER: u32 = 0xf0f0f0;
/// Embedded in a host's preview pane or Quick Look the letterbox is a light
/// page backdrop, not black bars: the frame there is rarely the slide's
/// shape, and a dark band above and below a white slide reads as a defect.
const EMBEDDED_BACKDROP: u32 = 0xededed;
const EMBEDDED_COUNTER: u32 = 0x555555;
const SLIDE_EDGE: u32 = 0xc9c9c9;

/// Interactive slide surface. Shows one slide fitted to the window, with
/// keyboard / click navigation and optional Ctrl+wheel zoom.
/// Last painted bounds (x, y, width, height), for mouse hit-testing.
type BoundsCell = Rc<Cell<Option<(f32, f32, f32, f32)>>>;

pub struct SlideView {
    display_list: DisplayList,
    images: ImageTable,
    index: usize,
    zoom: f32,
    selection: Option<Selection>,
    selecting: bool,
    auto_focus: bool,
    embedded: bool,
    wheel_accum: f32,
    press: Option<(f32, f32)>,
    /// The press landed off any text, so a plain click there may advance.
    press_missed_text: bool,
    bounds: BoundsCell,
    focus: FocusHandle,
}

impl SlideView {
    pub fn new(display_list: DisplayList, cx: &mut Context<Self>) -> Self {
        Self {
            display_list,
            images: HashMap::new(),
            index: 0,
            zoom: 1.0,
            selection: None,
            selecting: false,
            auto_focus: true,
            embedded: false,
            wheel_accum: 0.0,
            press: None,
            press_missed_text: false,
            bounds: Rc::new(Cell::new(None)),
            focus: cx.focus_handle(),
        }
    }

    pub fn set_display_list(&mut self, display_list: DisplayList) {
        self.display_list = display_list;
        self.index = 0;
        self.zoom = 1.0;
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

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn set_zoom(&mut self, zoom: f32) {
        self.zoom = zoom.clamp(0.25, 8.0);
    }

    /// Keyboard zoom: `Some(steps)` for Ctrl+= / Ctrl+-, `None` for Ctrl+0
    /// (back to fitting the slide).
    pub fn zoom_by_steps(&mut self, steps: Option<i32>) {
        self.zoom = match steps {
            Some(steps) => stepped_zoom(self.zoom, steps, 0.25),
            None => 1.0,
        };
    }

    /// Whether rendering takes the keyboard. A host embedding the view in a
    /// preview pane turns this off, so the pane never traps the host list's
    /// arrows and Space; clicking the slide still focuses it.
    pub fn set_auto_focus(&mut self, auto_focus: bool) {
        self.auto_focus = auto_focus;
    }

    /// Embedded in a host's preview: the letterbox around the slide is a
    /// light page backdrop with an edge on the slide, instead of the
    /// standalone viewer's dark stage.
    pub fn set_embedded(&mut self, embedded: bool) {
        self.embedded = embedded;
    }

    pub fn slide_index(&self) -> usize {
        self.index
    }

    pub fn slide_count(&self) -> usize {
        self.display_list.pages.len()
    }

    pub fn go_to(&mut self, index: usize) {
        let last = self.display_list.pages.len().saturating_sub(1);
        self.index = index.min(last);
    }

    fn next_slide(&mut self) {
        if self.index + 1 < self.display_list.pages.len() {
            self.index += 1;
            self.selection = None;
        }
    }

    /// Mouse position to page coordinates on the current slide.
    fn page_point(&self, pos_x: f32, pos_y: f32) -> Option<(f32, f32)> {
        let (ox, oy, w, h) = self.bounds.get()?;
        let page = self.display_list.pages.get(self.index)?;
        let fit = (w / page.width.max(1.0)).min(h / page.height.max(1.0)) * self.zoom;
        let origin_x = ox + (w - page.width * fit) * 0.5;
        let origin_y = oy + (h - page.height * fit) * 0.5;
        Some(((pos_x - origin_x) / fit, (pos_y - origin_y) / fit))
    }

    fn prev_slide(&mut self) {
        self.index = self.index.saturating_sub(1);
        self.selection = None;
    }
}

impl Focusable for SlideView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SlideView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.auto_focus && !self.focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }
        let list = self.display_list.clone();
        let images = self.images.clone();
        let index = self.index.min(list.pages.len().saturating_sub(1));
        let zoom = self.zoom;
        let selection = self.selection;
        let bounds_cell = self.bounds.clone();
        let count = list.pages.len().max(1);
        let counter = format!("{} / {}", index + 1, count);
        let embedded = self.embedded;
        let backdrop = if embedded {
            EMBEDDED_BACKDROP
        } else {
            BACKDROP
        };
        div()
            .id("slide-view")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .bg(rgb(backdrop))
            .overflow_hidden()
            .cursor_text()
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                let delta = event.delta.pixel_delta(px(16.0));
                if event.modifiers.control {
                    // Ctrl+wheel up zooms in, down zooms out (zoom.rs).
                    if let Some(zoom) = ctrl_wheel_zoom(this.zoom, delta.y.as_f32(), 0.25) {
                        this.zoom = zoom;
                    }
                    cx.notify();
                } else {
                    // Plain wheel steps slides (down = next), accumulated so
                    // a trackpad's small deltas don't skip several at once.
                    this.wheel_accum += delta.y.as_f32();
                    if this.wheel_accum <= -50.0 {
                        this.wheel_accum = 0.0;
                        this.next_slide();
                        cx.notify();
                    } else if this.wheel_accum >= 50.0 {
                        this.wheel_accum = 0.0;
                        this.prev_slide();
                        cx.notify();
                    }
                }
            }))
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
                    return;
                }
                if control {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "pagedown" | "down" | "right" | "space" | "enter" => this.next_slide(),
                    "pageup" | "up" | "left" | "backspace" => this.prev_slide(),
                    "home" => this.index = 0,
                    "end" => {
                        this.index = this.display_list.pages.len().saturating_sub(1);
                    }
                    _ => return,
                }
                cx.notify();
            }))
            .on_pinch(cx.listener(|this, event: &PinchEvent, _, cx| {
                this.zoom = pinch_zoom(this.zoom, event.delta, 0.25);
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.press = Some((event.position.x.as_f32(), event.position.y.as_f32()));
                    let Some((x, y)) =
                        this.page_point(event.position.x.as_f32(), event.position.y.as_f32())
                    else {
                        return;
                    };
                    let Some(pos) = hit_test(&this.display_list, this.index, x, y, window) else {
                        this.press_missed_text = true;
                        this.selection = None;
                        cx.notify();
                        return;
                    };
                    this.press_missed_text = false;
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
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                if event.pressed_button != Some(MouseButton::Left) {
                    this.selecting = false;
                    return;
                }
                if !this.selecting {
                    return;
                }
                let Some((x, y)) =
                    this.page_point(event.position.x.as_f32(), event.position.y.as_f32())
                else {
                    return;
                };
                if let Some(pos) = hit_test(&this.display_list, this.index, x, y, window)
                    && let Some(sel) = &mut this.selection
                {
                    sel.head = pos;
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, _, cx| {
                    this.selecting = false;
                    // A plain click (no drag, no selection) still advances,
                    // as before; a drag that selected text does not.
                    let clicked = this.press.take().is_some_and(|(x, y)| {
                        (event.position.x.as_f32() - x).abs() < 4.0
                            && (event.position.y.as_f32() - y).abs() < 4.0
                    });
                    // Only a click off the text advances, and only standalone: the
                    // first click of a double-click on a word must not turn the
                    // slide, and an embedded click is just taking focus.
                    if clicked
                        && this.auto_focus
                        && this.press_missed_text
                        && this.selection.is_none_or(|sel| sel.is_empty())
                    {
                        this.selection = None;
                        this.next_slide();
                    }
                    cx.notify();
                }),
            )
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
                        window.paint_quad(fill(bounds, rgb(backdrop)));
                        let Some(page) = list.pages.get(index) else {
                            return;
                        };
                        let fit = (bounds.size.width.as_f32() / page.width.max(1.0))
                            .min(bounds.size.height.as_f32() / page.height.max(1.0))
                            * zoom;
                        let draw_w = page.width * fit;
                        let draw_h = page.height * fit;
                        let x = bounds.origin.x + px((bounds.size.width.as_f32() - draw_w) * 0.5);
                        let y = bounds.origin.y + px((bounds.size.height.as_f32() - draw_h) * 0.5);
                        let page_canvas = gpui::Bounds {
                            origin: point(x, y),
                            size: size(px(draw_w), px(draw_h)),
                        };
                        if embedded {
                            // The slide's edge against the light backdrop, so a
                            // white slide still reads as one page.
                            window.paint_quad(fill(
                                gpui::Bounds {
                                    origin: point(x - px(1.0), y - px(1.0)),
                                    size: size(px(draw_w + 2.0), px(draw_h + 2.0)),
                                },
                                rgb(SLIDE_EDGE),
                            ));
                        }
                        paint_page(
                            crate::paint::PaintPage {
                                page,
                                images: &images,
                                scroll_x: 0.0,
                                scroll_y: 0.0,
                                zoom: fit,
                                canvas: page_canvas,
                            },
                            window,
                            cx,
                        );
                        if let Some(sel) = selection {
                            paint_selection(
                                &list,
                                sel,
                                index,
                                (page_canvas.origin.x.as_f32(), page_canvas.origin.y.as_f32()),
                                fit,
                                window,
                            );
                        }
                    },
                )
                .size_full(),
            )
            .child(
                div()
                    .absolute()
                    .bottom_2()
                    .right_2()
                    .px_2()
                    .py_1()
                    .text_color(rgb(if embedded { EMBEDDED_COUNTER } else { COUNTER }))
                    .child(counter),
            )
    }
}
