//! Real [`TextMeasurer`] backed by the GPUI text system.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use gpui::{Font, FontWeight, Hsla, TextRun, TextSystem, WindowTextSystem, font, px};
use miruoffice_core::FontSpec;
use miruoffice_layout::TextMeasurer;

/// Measures text with GPUI shaping and caches advance widths.
pub struct GpuiMeasurer {
    inner: MeasurerInner,
    cache: Mutex<HashMap<CacheKey, f32>>,
}

enum MeasurerInner {
    Window(std::rc::Rc<WindowTextSystem>),
    System(Arc<TextSystem>),
}

#[derive(Clone, Hash, PartialEq, Eq)]
struct CacheKey {
    text: String,
    family: String,
    size_bits: u32,
    bold: bool,
    italic: bool,
}

impl GpuiMeasurer {
    /// Shape lines with a window text system (preferred: kerning included).
    pub fn from_window(text_system: std::rc::Rc<WindowTextSystem>) -> Self {
        Self {
            inner: MeasurerInner::Window(text_system),
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// Measure with the app text system when no window is available yet.
    pub fn from_text_system(text_system: Arc<TextSystem>) -> Self {
        Self {
            inner: MeasurerInner::System(text_system),
            cache: Mutex::new(HashMap::new()),
        }
    }
}

impl TextMeasurer for GpuiMeasurer {
    fn measure(&self, text: &str, spec: &FontSpec) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let key = CacheKey {
            text: text.to_string(),
            family: spec.family.clone(),
            size_bits: spec.size.to_bits(),
            bold: spec.bold,
            italic: spec.italic,
        };
        if let Ok(cache) = self.cache.lock()
            && let Some(width) = cache.get(&key)
        {
            return *width;
        }
        let width = match &self.inner {
            MeasurerInner::Window(system) => {
                let run = text_run(text.len(), spec);
                system
                    .layout_line(text, px(spec.size), &[run], None)
                    .width
                    .as_f32()
            }
            MeasurerInner::System(system) => {
                let gpui_font = gpui_font(spec);
                let font_id = system.resolve_font(&gpui_font);
                let mut width = 0.0;
                for ch in text.chars() {
                    width += system.layout_width(font_id, px(spec.size), ch).as_f32();
                }
                width
            }
        };
        if let Ok(mut cache) = self.cache.lock() {
            cache.insert(key, width);
        }
        width
    }
}

pub(crate) fn gpui_font(spec: &FontSpec) -> Font {
    let mut font = font(spec.family.clone());
    if spec.bold {
        font.weight = FontWeight::BOLD;
    }
    if spec.italic {
        font = font.italic();
    }
    font
}

pub(crate) fn text_run(len: usize, spec: &FontSpec) -> TextRun {
    TextRun {
        len,
        font: gpui_font(spec),
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

pub(crate) fn text_run_styled(
    len: usize,
    family: &str,
    bold: bool,
    italic: bool,
    color: Hsla,
    underline: bool,
) -> TextRun {
    let spec = FontSpec::new(family, 12.0, bold, italic);
    TextRun {
        len,
        font: gpui_font(&spec),
        color,
        background_color: None,
        underline: underline.then_some(gpui::UnderlineStyle {
            thickness: px(1.0),
            color: Some(color),
            wavy: false,
        }),
        strikethrough: None,
    }
}
