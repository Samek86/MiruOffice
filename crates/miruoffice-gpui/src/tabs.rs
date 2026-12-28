//! Sheet tab bar: names, active highlight, optional tab-color dots.

use gpui::{
    App, Context, InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

/// One sheet tab as shown in the bar.
#[derive(Clone, Debug)]
pub struct SheetTab {
    pub name: String,
    /// `#RRGGBB` when the workbook stores a tab color.
    pub color: Option<String>,
}

type SelectCallback = Box<dyn Fn(usize, &mut Window, &mut App) + 'static>;

/// Tab strip the host places under or above [`crate::SheetView`].
pub struct SheetTabBar {
    tabs: Vec<SheetTab>,
    active: usize,
    on_select: Option<SelectCallback>,
}

impl SheetTabBar {
    pub fn new(tabs: Vec<SheetTab>, active: usize) -> Self {
        Self {
            tabs,
            active,
            on_select: None,
        }
    }

    pub fn on_select(mut self, callback: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Box::new(callback));
        self
    }
}

impl Render for SheetTabBar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.active;
        let mut row = div()
            .flex()
            .flex_row()
            .gap_1()
            .px_2()
            .py_1()
            .bg(rgb(0xf3f3f3))
            .border_t_1()
            .border_color(rgb(0xd0d0d0));
        for (index, tab) in self.tabs.iter().enumerate() {
            let is_active = index == active;
            let mut chip = div()
                .id(("sheet-tab", index))
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .rounded_sm()
                .cursor_pointer()
                .bg(if is_active {
                    rgb(0xffffff)
                } else {
                    rgb(0xe8e8e8)
                })
                .text_color(rgb(0x222222))
                .child(SharedString::from(tab.name.clone()));
            if let Some(color) = tab.color.as_deref().and_then(parse_hex) {
                chip = chip.child(div().w(px(8.0)).h(px(8.0)).rounded_full().bg(color));
            }
            chip = chip.on_click(cx.listener(move |this, _, window, cx| {
                this.active = index;
                if let Some(cb) = this.on_select.as_ref() {
                    cb(index, window, cx);
                }
                cx.notify();
            }));
            row = row.child(chip);
        }
        row
    }
}

fn parse_hex(value: &str) -> Option<gpui::Rgba> {
    let hex = value.trim().trim_start_matches('#');
    if hex.len() < 6 {
        return None;
    }
    let n = u32::from_str_radix(&hex[..6], 16).ok()?;
    Some(rgb(n))
}
