//! [`SheetView`] entity: display list, scroll offset, and zoom.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, Context, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Render,
    RenderImage, ScrollEvent, Styled, Window, canvas, div, px, rgb,
};
use miruoffice_core::DisplayList;

use crate::paint::{ImageTable, PaintFrame, decode_image, paint_display_list};
use crate::selection::{
    Selection, handle_key, hit_test, paint_selection, run_selection, word_selection,
};

/// Interactive sheet surface. Owns the display list, scroll offset in points,
/// and paint-time zoom.
/// Last painted bounds (x, y, width, height), for mouse hit-testing.
type BoundsCell = Rc<Cell<Option<(f32, f32, f32, f32)>>>;

pub struct SheetView {
    display_list: DisplayList,
    images: ImageTable,
    scroll_x: f32,
    scroll_y: f32,
    zoom: f32,
    drag: Option<(f32, f32, f32, f32)>,
    selection: Option<Selection>,
    selecting: bool,
    auto_focus: bool,
    bounds: BoundsCell,
    focus: FocusHandle,
}

impl SheetView {
    pub fn new(display_list: DisplayList, cx: &mut Context<Self>) -> Self {
        Self {
            display_list,
            images: HashMap::new(),
            scroll_x: 0.0,
            scroll_y: 0.0,
            zoom: 1.0,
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
            .map(|sel| sel.text(&self.display_list, true))
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// Whether rendering takes the keyboard (off when embedded in a preview pane).
    pub fn set_auto_focus(&mut self, auto_focus: bool) {
        self.auto_focus = auto_focus;
    }

    pub fn set_zoom(&mut self, zoom: f32) {
        self.zoom = zoom.clamp(0.1, 8.0);
    }

    pub fn scroll(&self) -> (f32, f32) {
        (self.scroll_x, self.scroll_y)
    }

    fn page_point(&self, pos_x: f32, pos_y: f32) -> Option<(f32, f32)> {
        let (ox, oy, _, _) = self.bounds.get()?;
        Some((
            self.scroll_x + (pos_x - ox) / self.zoom,
            self.scroll_y + (pos_y - oy) / self.zoom,
        ))
    }

    fn clamp_scroll(&mut self) {
        let (width, height) = self
            .display_list
            .pages
            .first()
            .map(|p| (p.width, p.height))
            .unwrap_or((0.0, 0.0));
        // 50 screen px of slack past the last row/column, so it can scroll clear
        // of a host scrollbar or the sheet tab bar -- measured from the viewport,
        // so the sheet itself never scrolls away into a blank screen.
        let zoom = self.zoom.max(f32::EPSILON);
        let (view_w, view_h) = self
            .bounds
            .get()
            .map(|(_, _, w, h)| (w / zoom, h / zoom))
            .unwrap_or((0.0, 0.0));
        let slack = 50.0 / zoom;
        self.scroll_x = self.scroll_x.clamp(0.0, (width - view_w + slack).max(0.0));
        self.scroll_y = self.scroll_y.clamp(0.0, (height - view_h + slack).max(0.0));
    }
}

impl Focusable for SheetView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SheetView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.auto_focus && !self.focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }
        let list = self.display_list.clone();
        let images = self.images.clone();
        let scroll_x = self.scroll_x;
        let scroll_y = self.scroll_y;
        let zoom = self.zoom;
        let selection = self.selection;
        let bounds_cell = self.bounds.clone();
        div()
            .id("sheet-view")
            .track_focus(&self.focus)
            .size_full()
            .bg(rgb(0xffffff))
            .overflow_hidden()
            .cursor_text()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let control =
                    event.keystroke.modifiers.control || event.keystroke.modifiers.platform;
                if handle_key(
                    &mut this.selection,
                    &this.display_list,
                    true,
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
                    // Wheel up (positive y) zooms in, down zooms out.
                    if delta.y > Pixels::ZERO {
                        this.zoom = (this.zoom * 1.1).min(8.0);
                    } else if delta.y < Pixels::ZERO {
                        this.zoom = (this.zoom / 1.1).max(0.25);
                    }
                } else {
                    this.scroll_x -= delta.x.as_f32() / this.zoom;
                    this.scroll_y -= delta.y.as_f32() / this.zoom;
                    this.clamp_scroll();
                }
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    let Some((x, y)) =
                        this.page_point(event.position.x.as_f32(), event.position.y.as_f32())
                    else {
                        return;
                    };
                    let Some(pos) = hit_test(&this.display_list, 0, x, y, window) else {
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
                    this.scroll_x = sx - (event.position.x.as_f32() - x) / this.zoom;
                    this.scroll_y = sy - (event.position.y.as_f32() - y) / this.zoom;
                    this.clamp_scroll();
                    cx.notify();
                } else if this.selecting {
                    let Some((x, y)) =
                        this.page_point(event.position.x.as_f32(), event.position.y.as_f32())
                    else {
                        return;
                    };
                    if let Some(pos) = hit_test(&this.display_list, 0, x, y, window)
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
                        paint_display_list(
                            PaintFrame {
                                list: &list,
                                images: &images,
                                scroll_x,
                                scroll_y,
                                zoom,
                                canvas: bounds,
                            },
                            window,
                            cx,
                        );
                        if let Some(sel) = selection {
                            paint_selection(
                                &list,
                                sel,
                                0,
                                (
                                    bounds.origin.x.as_f32() - scroll_x * zoom,
                                    bounds.origin.y.as_f32() - scroll_y * zoom,
                                ),
                                zoom,
                                window,
                            );
                        }
                    },
                )
                .size_full(),
            )
    }
}
