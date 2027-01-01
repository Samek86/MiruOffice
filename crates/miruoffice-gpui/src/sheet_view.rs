//! [`SheetView`] entity: display list, scroll offset, and zoom.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, BorderStyle, Context, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement,
    PinchEvent, Render, RenderImage, ScrollEvent, Styled, Window, canvas, div, fill, point, px,
    quad, rgb, size,
};
use miruoffice_core::DisplayList;

use crate::paint::{ImageTable, PaintFrame, decode_image, paint_display_list};
use crate::selection::{
    Selection, handle_key, hit_test, paint_selection, run_selection, word_selection,
};
use crate::zoom::{ctrl_wheel_zoom, pinch_zoom, stepped_zoom, zoom_key};

/// Scrollbar track thickness, in screen pixels. A sheet wider or taller than
/// the view gets a bar on that edge: without one the clipped columns look
/// unreachable, however the wheel scrolls.
const BAR: f32 = 12.0;
const BAR_TRACK: u32 = 0xf0f0f0;
const BAR_THUMB: u32 = 0xb8b8b8;
const BAR_THUMB_ACTIVE: u32 = 0x8f8f8f;

/// One scrollbar thumb: `(offset, length, track)` in screen pixels.
type Thumb = Option<(f32, f32, f32)>;

/// A scrollbar thumb within its track: `(offset, length)` in screen pixels,
/// or `None` when the content fits the view on that axis. `view`, `content`,
/// `scroll` and `max_scroll` are in page points; `track` in screen pixels.
fn bar_thumb(
    track: f32,
    view: f32,
    content: f32,
    scroll: f32,
    max_scroll: f32,
) -> Option<(f32, f32)> {
    if track <= 0.0 || view <= 0.0 || content <= view {
        return None;
    }
    let len = (track * view / content).clamp(24.0_f32.min(track), track);
    let travel = track - len;
    let offset = if max_scroll > 0.0 {
        travel * (scroll / max_scroll).clamp(0.0, 1.0)
    } else {
        0.0
    };
    Some((offset, len))
}

/// Both thumbs for a view of `w` × `h` screen pixels showing a sheet of
/// `content_w` × `content_h` points at `zoom`, scrolled to
/// (`scroll_x`, `scroll_y`): `(horizontal, vertical)`, each
/// `(offset, length, track)` in screen pixels from the view's origin.
/// A track stops short of the other bar's corner.
fn thumbs_for(
    w: f32,
    h: f32,
    content_w: f32,
    content_h: f32,
    scroll_x: f32,
    scroll_y: f32,
    zoom: f32,
) -> (Thumb, Thumb) {
    let zoom = zoom.max(f32::EPSILON);
    let (view_w, view_h) = (w / zoom, h / zoom);
    let slack = 50.0 / zoom;
    let max_x = (content_w - view_w + slack).max(0.0);
    let max_y = (content_h - view_h + slack).max(0.0);
    let has_h = content_w > view_w && view_w > 0.0;
    let has_v = content_h > view_h && view_h > 0.0;
    let track_w = if has_v { w - BAR } else { w };
    let track_h = if has_h { h - BAR } else { h };
    (
        bar_thumb(track_w, view_w, content_w, scroll_x, max_x)
            .map(|(offset, len)| (offset, len, track_w)),
        bar_thumb(track_h, view_h, content_h, scroll_y, max_y)
            .map(|(offset, len)| (offset, len, track_h)),
    )
}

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
    /// A scrollbar thumb being dragged: horizontal, the pointer position and
    /// the scroll offset where the drag started.
    bar_drag: Option<(bool, f32, f32)>,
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
            bar_drag: None,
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

    /// Keyboard zoom: `Some(steps)` for Ctrl+= / Ctrl+-, `None` for Ctrl+0.
    pub fn zoom_by_steps(&mut self, steps: Option<i32>) {
        self.zoom = match steps {
            Some(steps) => stepped_zoom(self.zoom, steps, 0.25),
            None => 1.0,
        };
        self.clamp_scroll();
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

    /// The sheet's size in page points.
    fn content_size(&self) -> (f32, f32) {
        self.display_list
            .pages
            .first()
            .map(|p| (p.width, p.height))
            .unwrap_or((0.0, 0.0))
    }

    /// The view's size in page points, once it has been painted.
    fn view_size(&self) -> (f32, f32) {
        let zoom = self.zoom.max(f32::EPSILON);
        self.bounds
            .get()
            .map(|(_, _, w, h)| (w / zoom, h / zoom))
            .unwrap_or((0.0, 0.0))
    }

    /// How far each axis can scroll, in page points.
    fn max_scroll(&self) -> (f32, f32) {
        let (width, height) = self.content_size();
        // 50 screen px of slack past the last row/column, so it can scroll clear
        // of a host scrollbar or the sheet tab bar -- measured from the viewport,
        // so the sheet itself never scrolls away into a blank screen.
        let zoom = self.zoom.max(f32::EPSILON);
        let (view_w, view_h) = self.view_size();
        let slack = 50.0 / zoom;
        (
            (width - view_w + slack).max(0.0),
            (height - view_h + slack).max(0.0),
        )
    }

    fn clamp_scroll(&mut self) {
        let (max_x, max_y) = self.max_scroll();
        self.scroll_x = self.scroll_x.clamp(0.0, max_x);
        self.scroll_y = self.scroll_y.clamp(0.0, max_y);
    }

    /// The two scrollbar thumbs in screen pixels, relative to the view's
    /// origin: `(horizontal, vertical)`, each `(offset, length, track)`.
    /// A track stops short of the other bar's corner.
    fn bar_thumbs(&self) -> (Thumb, Thumb) {
        let Some((_, _, w, h)) = self.bounds.get() else {
            return (None, None);
        };
        let (content_w, content_h) = self.content_size();
        thumbs_for(
            w,
            h,
            content_w,
            content_h,
            self.scroll_x,
            self.scroll_y,
            self.zoom,
        )
    }

    /// A press on a scrollbar: starts dragging its thumb (a press on the
    /// track first jumps the thumb to the pointer). True when the press
    /// landed on a bar, so it doesn't also start a text selection.
    fn press_bar(&mut self, pos_x: f32, pos_y: f32) -> bool {
        let Some((ox, oy, w, h)) = self.bounds.get() else {
            return false;
        };
        let (thumb_h, thumb_v) = self.bar_thumbs();
        let (max_x, max_y) = self.max_scroll();
        if let Some((offset, len, track)) = thumb_h
            && pos_y >= oy + h - BAR
            && pos_x >= ox
            && pos_x < ox + track
        {
            let at = pos_x - ox;
            if at < offset || at >= offset + len {
                let travel = (track - len).max(f32::EPSILON);
                self.scroll_x = max_x * ((at - len * 0.5) / travel).clamp(0.0, 1.0);
                self.clamp_scroll();
            }
            self.bar_drag = Some((true, pos_x, self.scroll_x));
            return true;
        }
        if let Some((offset, len, track)) = thumb_v
            && pos_x >= ox + w - BAR
            && pos_y >= oy
            && pos_y < oy + track
        {
            let at = pos_y - oy;
            if at < offset || at >= offset + len {
                let travel = (track - len).max(f32::EPSILON);
                self.scroll_y = max_y * ((at - len * 0.5) / travel).clamp(0.0, 1.0);
                self.clamp_scroll();
            }
            self.bar_drag = Some((false, pos_y, self.scroll_y));
            return true;
        }
        false
    }

    /// Dragging a scrollbar thumb: the pointer's travel over the thumb's
    /// travel is the scroll's travel over its range.
    fn drag_bar(&mut self, pos_x: f32, pos_y: f32) {
        let Some((horizontal, start, start_scroll)) = self.bar_drag else {
            return;
        };
        let (thumb_h, thumb_v) = self.bar_thumbs();
        let (max_x, max_y) = self.max_scroll();
        if horizontal {
            if let Some((_, len, track)) = thumb_h {
                let travel = (track - len).max(f32::EPSILON);
                self.scroll_x = start_scroll + (pos_x - start) / travel * max_x;
            }
        } else if let Some((_, len, track)) = thumb_v {
            let travel = (track - len).max(f32::EPSILON);
            self.scroll_y = start_scroll + (pos_y - start) / travel * max_y;
        }
        self.clamp_scroll();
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
        let content = self.content_size();
        let bar_active = self.bar_drag.is_some();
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
                if control && let Some(steps) = zoom_key(event.keystroke.key.as_str()) {
                    this.zoom_by_steps(steps);
                    cx.notify();
                    return;
                }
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
                    // Ctrl+wheel up zooms in, down zooms out (zoom.rs).
                    if let Some(zoom) = ctrl_wheel_zoom(this.zoom, delta.y.as_f32(), 0.25) {
                        this.zoom = zoom;
                        this.clamp_scroll();
                    }
                } else {
                    this.scroll_x -= delta.x.as_f32() / this.zoom;
                    this.scroll_y -= delta.y.as_f32() / this.zoom;
                    this.clamp_scroll();
                }
                cx.notify();
            }))
            .on_pinch(cx.listener(|this, event: &PinchEvent, _, cx| {
                this.zoom = pinch_zoom(this.zoom, event.delta, 0.25);
                this.clamp_scroll();
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    if this.press_bar(event.position.x.as_f32(), event.position.y.as_f32()) {
                        cx.notify();
                        return;
                    }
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
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.selecting = false;
                    if this.bar_drag.take().is_some() {
                        cx.notify();
                    }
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
                    this.bar_drag = None;
                    return;
                }
                if this.bar_drag.is_some() {
                    this.drag_bar(event.position.x.as_f32(), event.position.y.as_f32());
                    cx.notify();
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
                        // The scrollbars, over the sheet's clipped edges.
                        let (thumb_h, thumb_v) = thumbs_for(
                            bounds.size.width.as_f32(),
                            bounds.size.height.as_f32(),
                            content.0,
                            content.1,
                            scroll_x,
                            scroll_y,
                            zoom,
                        );
                        let thumb_color = if bar_active {
                            BAR_THUMB_ACTIVE
                        } else {
                            BAR_THUMB
                        };
                        if let Some((offset, len, track)) = thumb_h {
                            let y = bounds.origin.y + bounds.size.height - px(BAR);
                            window.paint_quad(fill(
                                gpui::Bounds {
                                    origin: point(bounds.origin.x, y),
                                    size: size(px(track), px(BAR)),
                                },
                                rgb(BAR_TRACK),
                            ));
                            window.paint_quad(quad(
                                gpui::Bounds {
                                    origin: point(bounds.origin.x + px(offset + 2.0), y + px(2.0)),
                                    size: size(px((len - 4.0).max(0.0)), px(BAR - 4.0)),
                                },
                                px((BAR - 4.0) * 0.5),
                                rgb(thumb_color),
                                px(0.0),
                                rgb(thumb_color),
                                BorderStyle::Solid,
                            ));
                        }
                        if let Some((offset, len, track)) = thumb_v {
                            let x = bounds.origin.x + bounds.size.width - px(BAR);
                            window.paint_quad(fill(
                                gpui::Bounds {
                                    origin: point(x, bounds.origin.y),
                                    size: size(px(BAR), px(track)),
                                },
                                rgb(BAR_TRACK),
                            ));
                            window.paint_quad(quad(
                                gpui::Bounds {
                                    origin: point(x + px(2.0), bounds.origin.y + px(offset + 2.0)),
                                    size: size(px(BAR - 4.0), px((len - 4.0).max(0.0))),
                                },
                                px((BAR - 4.0) * 0.5),
                                rgb(thumb_color),
                                px(0.0),
                                rgb(thumb_color),
                                BorderStyle::Solid,
                            ));
                        }
                    },
                )
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sheet_wider_than_the_view_gets_a_horizontal_thumb() {
        // 300px view, 900pt sheet at zoom 1: the thumb is a third of the
        // track (less the vertical bar's corner), at its start unscrolled.
        let (h, v) = thumbs_for(300.0, 400.0, 900.0, 400.0, 0.0, 0.0, 1.0);
        let (offset, len, track) = h.expect("horizontal thumb");
        assert_eq!(track, 300.0);
        assert!((len - 100.0).abs() < 0.01, "len {len}");
        assert_eq!(offset, 0.0);
        assert!(v.is_none(), "the sheet fits vertically");
    }

    #[test]
    fn the_thumb_reaches_the_track_end_at_full_scroll() {
        // max scroll = 900 - 300 + 50 slack = 650.
        let (h, _) = thumbs_for(300.0, 400.0, 900.0, 400.0, 650.0, 0.0, 1.0);
        let (offset, len, track) = h.expect("horizontal thumb");
        assert!(
            (offset + len - track).abs() < 0.01,
            "{offset}+{len} vs {track}"
        );
    }

    #[test]
    fn a_sheet_that_fits_gets_no_bars() {
        let (h, v) = thumbs_for(300.0, 400.0, 300.0, 200.0, 0.0, 0.0, 1.0);
        assert!(h.is_none() && v.is_none());
    }
}
