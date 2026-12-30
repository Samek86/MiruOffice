//! [`SheetView`] entity: display list, scroll offset, and zoom.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{
    App, Context, FocusHandle, Focusable, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Render, RenderImage,
    ScrollEvent, Styled, Window, canvas, div, px, rgb,
};
use miruoffice_core::DisplayList;

use crate::paint::{ImageTable, PaintFrame, decode_image, paint_display_list};

/// Interactive sheet surface. Owns the display list, scroll offset in points,
/// and paint-time zoom.
pub struct SheetView {
    display_list: DisplayList,
    images: ImageTable,
    scroll_x: f32,
    scroll_y: f32,
    zoom: f32,
    drag: Option<(f32, f32, f32, f32)>,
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
            focus: cx.focus_handle(),
        }
    }

    pub fn set_display_list(&mut self, display_list: DisplayList) {
        self.display_list = display_list;
        self.scroll_x = 0.0;
        self.scroll_y = 0.0;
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

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn set_zoom(&mut self, zoom: f32) {
        self.zoom = zoom.clamp(0.1, 8.0);
    }

    pub fn scroll(&self) -> (f32, f32) {
        (self.scroll_x, self.scroll_y)
    }

    fn clamp_scroll(&mut self) {
        let (width, height) = self
            .display_list
            .pages
            .first()
            .map(|p| (p.width, p.height))
            .unwrap_or((0.0, 0.0));
        self.scroll_x = self.scroll_x.clamp(0.0, width.max(0.0));
        // Slack below the last row (50 screen px), so it can scroll clear of
        // a host scrollbar or the sheet tab bar at the bottom edge.
        let bottom_margin = 50.0 / self.zoom.max(f32::EPSILON);
        self.scroll_y = self.scroll_y.clamp(0.0, (height + bottom_margin).max(0.0));
    }
}

impl Focusable for SheetView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SheetView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = self.display_list.clone();
        let images = self.images.clone();
        let scroll_x = self.scroll_x;
        let scroll_y = self.scroll_y;
        let zoom = self.zoom;
        div()
            .id("sheet-view")
            .track_focus(&self.focus)
            .size_full()
            .bg(rgb(0xffffff))
            .overflow_hidden()
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                let delta = event.delta.pixel_delta(px(16.0));
                if event.modifiers.control {
                    // Wheel up (negative y in GPUI) zooms in.
                    if delta.y < Pixels::ZERO {
                        this.zoom = (this.zoom * 1.1).min(8.0);
                    } else if delta.y > Pixels::ZERO {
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
                    this.drag = None;
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if let Some((x, y, sx, sy)) = this.drag {
                    this.scroll_x = sx - (event.position.x.as_f32() - x) / this.zoom;
                    this.scroll_y = sy - (event.position.y.as_f32() - y) / this.zoom;
                    this.clamp_scroll();
                    cx.notify();
                }
            }))
            .child(
                canvas(
                    |_, _, _| (),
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
                    },
                )
                .size_full(),
            )
    }
}
