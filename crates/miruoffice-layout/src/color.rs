use miruoffice_core::Color;

pub fn parse_color(value: Option<&str>, fallback: Color) -> Color {
    value.and_then(parse_color_str).unwrap_or(fallback)
}

pub fn parse_color_str(value: &str) -> Option<Color> {
    let hex = value.trim().trim_start_matches('#');
    match hex.len() {
        6 => {
            let n = u32::from_str_radix(hex, 16).ok()?;
            Some(Color::rgb(
                ((n >> 16) & 0xff) as u8,
                ((n >> 8) & 0xff) as u8,
                (n & 0xff) as u8,
            ))
        }
        8 => {
            let n = u32::from_str_radix(hex, 16).ok()?;
            Some(Color {
                r: ((n >> 24) & 0xff) as u8,
                g: ((n >> 16) & 0xff) as u8,
                b: ((n >> 8) & 0xff) as u8,
                a: (n & 0xff) as u8,
            })
        }
        _ => None,
    }
}

pub fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let mix =
        |x: u8, y: u8| -> u8 { (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8 };
    Color {
        r: mix(a.r, b.r),
        g: mix(a.g, b.g),
        b: mix(a.b, b.b),
        a: mix(a.a, b.a),
    }
}

pub const GRIDLINE: Color = Color::rgb(0xD0, 0xD0, 0xD0);
pub const HYPERLINK: Color = Color::rgb(0x05, 0x63, 0xC1);
pub const COMMENT: Color = Color::rgb(0xC0, 0x00, 0x00);
pub const CHART_FILL: Color = Color::rgb(0xF5, 0xF5, 0xF5);
pub const CHART_STROKE: Color = Color::rgb(0x80, 0x80, 0x80);
