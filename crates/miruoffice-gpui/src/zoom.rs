//! The one zoom rule every Office surface obeys (user instruction,
//! repeated 2027-01-01): Excel, PowerPoint, and Word — in a host's preview
//! pane, Quick Look, and the full "open in Tetra" window alike — must zoom,
//! and Ctrl+wheel **up zooms in, down zooms out**. GPUI reports wheel-up as
//! a positive delta. Every view goes through these helpers so the sign can
//! never drift per format; the tests below pin it.

/// Zoom after one Ctrl+wheel event, or `None` when the wheel did not move
/// vertically. `delta_y` is GPUI's pixel delta: positive is wheel up.
pub(crate) fn ctrl_wheel_zoom(current: f32, delta_y: f32, min: f32) -> Option<f32> {
    if delta_y > 0.0 {
        Some((current * 1.1).min(8.0))
    } else if delta_y < 0.0 {
        Some((current / 1.1).max(min))
    } else {
        None
    }
}

/// Zoom after a touchpad pinch: spreading the fingers (positive delta)
/// zooms in, closing them zooms out.
pub(crate) fn pinch_zoom(current: f32, delta: f32, min: f32) -> f32 {
    (current * (1.0 + delta)).clamp(min, 8.0)
}

/// Zoom after `steps` keyboard steps (Ctrl+= is +1, Ctrl+- is -1), at the
/// same pace as one wheel notch per step.
pub(crate) fn stepped_zoom(current: f32, steps: i32, min: f32) -> f32 {
    (current * 1.1f32.powi(steps)).clamp(min, 8.0)
}

/// What a Ctrl key press asks of the zoom: `Some(Some(steps))` for
/// Ctrl+= / Ctrl++ / Ctrl+-, `Some(None)` for Ctrl+0 (back to fit / 100%),
/// `None` for any other key.
pub(crate) fn zoom_key(key: &str) -> Option<Option<i32>> {
    match key {
        "=" | "+" => Some(Some(1)),
        "-" => Some(Some(-1)),
        "0" => Some(None),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The direction the user has instructed repeatedly: Ctrl+wheel up
    /// (positive GPUI delta) zooms in, down zooms out — never the reverse.
    #[test]
    fn ctrl_wheel_up_zooms_in_and_down_zooms_out() {
        assert!(ctrl_wheel_zoom(1.0, 48.0, 0.25).unwrap() > 1.0);
        assert!(ctrl_wheel_zoom(1.0, -48.0, 0.25).unwrap() < 1.0);
        assert_eq!(ctrl_wheel_zoom(1.0, 0.0, 0.25), None);
        // The bounds hold at both ends.
        assert_eq!(ctrl_wheel_zoom(8.0, 48.0, 0.25), Some(8.0));
        assert_eq!(ctrl_wheel_zoom(0.25, -48.0, 0.25), Some(0.25));
    }

    #[test]
    fn pinch_spread_zooms_in_and_close_zooms_out() {
        assert!(pinch_zoom(1.0, 0.2, 0.25) > 1.0);
        assert!(pinch_zoom(1.0, -0.2, 0.25) < 1.0);
    }

    #[test]
    fn zoom_keys_step_and_reset() {
        assert_eq!(zoom_key("="), Some(Some(1)));
        assert_eq!(zoom_key("+"), Some(Some(1)));
        assert_eq!(zoom_key("-"), Some(Some(-1)));
        assert_eq!(zoom_key("0"), Some(None));
        assert_eq!(zoom_key("c"), None);
        assert!(stepped_zoom(1.0, 1, 0.25) > 1.0);
        assert!(stepped_zoom(1.0, -1, 0.25) < 1.0);
    }
}
