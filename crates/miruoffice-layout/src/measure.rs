use miruoffice_core::FontSpec;

/// Measures the advance width of `text` in the given font, in points.
pub trait TextMeasurer {
    fn measure(&self, text: &str, font: &FontSpec) -> f32;
}

/// Headless character-width estimate for tests and non-GUI hosts.
///
/// ASCII letters use 0.5 em, digits 0.56 em (near Excel's max-digit width),
/// and other scalars 1.0 em. Bold adds 5%.
#[derive(Debug, Default, Clone, Copy)]
pub struct ApproxMeasurer;

impl TextMeasurer for ApproxMeasurer {
    fn measure(&self, text: &str, font: &FontSpec) -> f32 {
        let bold = if font.bold { 1.05 } else { 1.0 };
        let mut width = 0.0;
        for ch in text.chars() {
            let em = if ch.is_ascii_digit() {
                0.56
            } else if ch.is_ascii() {
                0.50
            } else {
                1.0
            };
            width += font.size * em * bold;
        }
        width
    }
}

/// Excel max-digit width in pixels at 96 DPI, estimated from the default font.
pub fn max_digit_width_px(font_size_pt: f32, measurer: &dyn TextMeasurer, family: &str) -> f32 {
    let font = FontSpec::new(family, font_size_pt, false, false);
    let digit_pt = measurer.measure("0", &font);
    (digit_pt * 96.0 / 72.0).max(1.0)
}
