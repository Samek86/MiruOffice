//! [`PageView`] entity: a vertical stack of Word pages.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{
    App, Context, FocusHandle, Focusable, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Render, RenderImage,
    ScrollEvent, Styled, Window, canvas, div, fill, point, px, rgb, size,
};
use miruoffice_core::DisplayList;

use crate::paint::{ImageTable, decode_image, paint_page};

const PAGE_GAP: f32 = 24.0;
const BACKDROP: u32 = 0x6b6b6b;
const SHADOW: u32 = 0x3a3a3a;

/// Interactive page stack. Owns the display list, scroll offset in points,
/// and paint-time zoom.
pub struct PageView {
    display_list: DisplayList,
    images: ImageTable,
    scroll_x: f32,
    scroll_y: f32,
    zoom: f32,
    drag: Option<(f32, f32, f32, f32)>,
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
        self.scroll_x = self.scroll_x.clamp(0.0, width.max(0.0));
        self.scroll_y = self.scroll_y.clamp(0.0, height.max(0.0));
    }
}

impl Focusable for PageView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for PageView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = self.display_list.clone();
        let images = self.images.clone();
        let scroll_x = self.scroll_x;
        let scroll_y = self.scroll_y;
        let zoom = self.zoom;
        div()
            .id("page-view")
            .track_focus(&self.focus)
            .size_full()
            .bg(rgb(BACKDROP))
            .overflow_hidden()
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                let delta = event.delta.pixel_delta(px(16.0));
                if event.modifiers.control {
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
                        window.paint_quad(fill(bounds, rgb(BACKDROP)));
                        let mut y = PAGE_GAP;
                        let max_w = list.pages.iter().map(|p| p.width).fold(0.0_f32, f32::max);
                        for page in &list.pages {
                            let x = PAGE_GAP + ((max_w - page.width) / 2.0).max(0.0);
                            let shadow = gpui::Bounds {
                                origin: point(
                                    bounds.origin.x + px((x - scroll_x + 3.0) * zoom),
                                    bounds.origin.y + px((y - scroll_y + 3.0) * zoom),
                                ),
                                size: size(px(page.width * zoom), px(page.height * zoom)),
                            };
                            window.paint_quad(fill(shadow, rgb(SHADOW)));
                            let page_canvas = gpui::Bounds {
                                origin: point(
                                    bounds.origin.x + px((x - scroll_x) * zoom),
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
                            y += page.height + PAGE_GAP;
                        }
                    },
                )
                .size_full(),
            )
    }
}
