//! [`SlideView`] entity: one PowerPoint slide fit to the window.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{
    App, Context, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, ParentElement, Pixels, Render, RenderImage, ScrollEvent, Styled,
    Window, canvas, div, fill, point, px, rgb, size,
};
use miruoffice_core::DisplayList;

use crate::paint::{ImageTable, decode_image, paint_page};

const BACKDROP: u32 = 0x2b2b2b;
const COUNTER: u32 = 0xf0f0f0;

/// Interactive slide surface. Shows one slide fitted to the window, with
/// keyboard / click navigation and optional Ctrl+wheel zoom.
pub struct SlideView {
    display_list: DisplayList,
    images: ImageTable,
    index: usize,
    zoom: f32,
    focus: FocusHandle,
}

impl SlideView {
    pub fn new(display_list: DisplayList, cx: &mut Context<Self>) -> Self {
        Self {
            display_list,
            images: HashMap::new(),
            index: 0,
            zoom: 1.0,
            focus: cx.focus_handle(),
        }
    }

    pub fn set_display_list(&mut self, display_list: DisplayList) {
        self.display_list = display_list;
        self.index = 0;
        self.zoom = 1.0;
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
        self.zoom = zoom.clamp(0.25, 8.0);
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
        }
    }

    fn prev_slide(&mut self) {
        self.index = self.index.saturating_sub(1);
    }
}

impl Focusable for SlideView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SlideView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }
        let list = self.display_list.clone();
        let images = self.images.clone();
        let index = self.index.min(list.pages.len().saturating_sub(1));
        let zoom = self.zoom;
        let count = list.pages.len().max(1);
        let counter = format!("{} / {}", index + 1, count);
        div()
            .id("slide-view")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .bg(rgb(BACKDROP))
            .overflow_hidden()
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                if event.modifiers.control {
                    let delta = event.delta.pixel_delta(px(16.0));
                    if delta.y < Pixels::ZERO {
                        this.zoom = (this.zoom * 1.1).min(8.0);
                    } else if delta.y > Pixels::ZERO {
                        this.zoom = (this.zoom / 1.1).max(0.25);
                    }
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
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
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.next_slide();
                    cx.notify();
                }),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        window.paint_quad(fill(bounds, rgb(BACKDROP)));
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
                    .text_color(rgb(COUNTER))
                    .child(counter),
            )
    }
}
