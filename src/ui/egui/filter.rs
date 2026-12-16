//! Full-screen night-mode colour filter.
//!
//! `light_color` is applied as one translucent rectangle over the whole frame
//! instead of rewriting the map's baked light. The overlay composites with
//! premultiplied alpha, so the rectangle mixes the scene toward the picked
//! colour; the darker the pick, the stronger the filter. A bright pick (for
//! example white) is a no-op.

use egui::{Color32, Id, Order};

use crate::config::Config;

/// Alpha of the tint for a `light_color`, `None` when it would be invisible.
fn filter_alpha(color: [f32; 3]) -> Option<u8> {
    let luminance =
        (0.2126 * color[0] + 0.7152 * color[1] + 0.0722 * color[2]).clamp(0.0, 1.0);
    let alpha = ((1.0 - luminance) * 0.5).clamp(0.0, 0.65);
    let alpha = (alpha * 255.0).round() as u8;
    (alpha > 0).then_some(alpha)
}

/// Mixes the scene toward `light_color`. Painted on its own background layer
/// before the ESP so the ESP and the menu stay on top and readable.
pub fn draw(ctx: &egui::Context, config: &Config, in_game: bool) {
    if !in_game || !config.night_mode.enabled {
        return;
    }
    let color = config.night_mode.light_color;
    let Some(alpha) = filter_alpha(color) else {
        return;
    };
    let to_byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    let tint = Color32::from_rgba_unmultiplied(
        to_byte(color[0]),
        to_byte(color[1]),
        to_byte(color[2]),
        alpha,
    );
    // A registered `Area` is drawn before the ESP's plain background layer
    // (which is not an area), keeping the ESP and the menu above the filter.
    egui::Area::new(Id::unique("vk_night_filter"))
        .order(Order::Background)
        .fixed_pos(egui::Pos2::ZERO)
        .interactable(false)
        .show(ctx, |ui| {
            ui.painter().rect_filled(ctx.viewport_rect(), 0.0, tint);
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bright_light_color_is_a_no_op() {
        assert_eq!(filter_alpha([1.0, 1.0, 1.0]), None);
    }

    #[test]
    fn darker_light_color_tints_more() {
        let dim = filter_alpha([0.6, 0.6, 0.6]).unwrap();
        let dark = filter_alpha([0.1, 0.1, 0.1]).unwrap();
        assert!(dark > dim);
    }

    #[test]
    fn black_is_half_strength() {
        let alpha = filter_alpha([0.0, 0.0, 0.0]).unwrap();
        assert_eq!(alpha, 128);
    }
}
