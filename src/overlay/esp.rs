//! Player ESP drawn with egui.
//!
//! The Panorama version anchored a fixed 256 px row at the player's feet and
//! scaled it with the projected box height. egui has no access to the game's
//! SVG assets, so the arrow, heart, weapon silhouette and flash dot are drawn
//! with primitives in the same order and at the same place.
//!
//! The weapon silhouette doubles as the ammo gauge: the white part covers the
//! fraction of a full magazine still loaded, the rest stays black.

use egui::{Align2, Color32, FontId, Id, LayerId, Order, Painter, Pos2, Rect, Stroke, Vec2};

use super::weapons;
use crate::config::Config;
use crate::features::{Frame, PlayerBox};

pub fn draw(ctx: &egui::Context, frame: &Frame, config: &Config) {
    if frame.player_boxes.is_empty() {
        return;
    }

    let size = config.esp_size.clamp(0.2, 3.0);
    let painter = ctx.layer_painter(LayerId::new(Order::Background, Id::unique("vk_esp")));
    for player in &frame.player_boxes {
        if player.width <= 0.0 || player.height <= 0.0 {
            continue;
        }
        draw_player(&painter, player, size, config);
    }
}

fn draw_player(painter: &Painter, player: &PlayerBox, esp_size: f32, config: &Config) {
    let scale = (player.height / 150.0).clamp(0.4, 1.0) * esp_size;
    let center_x = player.x + player.width * 0.5;
    let feet = player.y + player.height;

    let arrow = match config.esp_arrow_color_mode {
        crate::config::ArrowColorMode::Custom => Color32::from_rgb(
            config.esp_arrow_color[0],
            config.esp_arrow_color[1],
            config.esp_arrow_color[2],
        ),
        crate::config::ArrowColorMode::Player => color(crate::panorama::hud::arrow_color(
            player.team,
            player.player_color,
        )),
    };
    let health = color(crate::panorama::hud::health_color(player.health));

    draw_arrow(painter, center_x, feet, scale, arrow);

    let health_y = feet + 37.0 * scale;
    draw_heart(
        painter,
        center_x - 20.0 * scale,
        health_y,
        18.0 * scale,
        health,
    );
    painter.text(
        Pos2::new(center_x - 7.0 * scale, health_y),
        Align2::LEFT_CENTER,
        player.health.clamp(0, 100).to_string(),
        FontId::proportional(22.0 * scale),
        health,
    );

    draw_weapon(painter, center_x, feet + 62.0 * scale, 34.0 * scale, player);

    if let Some(flash) = player.flash_seconds.filter(|seconds| *seconds > 1.0) {
        let opacity = if flash >= 3.0 {
            1.0
        } else {
            ((flash - 1.0) / 2.0).clamp(0.0, 1.0)
        };
        let center = Pos2::new(center_x, feet + 88.0 * scale);
        painter.circle_filled(
            center,
            7.0 * scale,
            Color32::from_rgba_unmultiplied(255, 235, 120, (opacity * 220.0) as u8),
        );
        painter.circle_stroke(
            center,
            7.0 * scale,
            Stroke::new(1.0, Color32::from_black_alpha(160)),
        );
    }
}

fn draw_arrow(painter: &Painter, center_x: f32, feet: f32, scale: f32, color: Color32) {
    let half_width = 9.0 * scale;
    let height = 18.0 * scale;
    let tip = Pos2::new(center_x, feet);
    let left = Pos2::new(center_x - half_width, feet + height);
    let right = Pos2::new(center_x + half_width, feet + height);
    painter.add(egui::Shape::convex_polygon(
        vec![tip, left, right],
        color,
        Stroke::new(1.0, Color32::from_black_alpha(120)),
    ));
}

/// Heart built from two lobes and a tapering point below them.
fn draw_heart(painter: &Painter, center_x: f32, center_y: f32, size: f32, color: Color32) {
    let radius = size * 0.5;
    let lobe = radius * 0.56;
    painter.circle_filled(
        Pos2::new(center_x - radius * 0.50, center_y - radius * 0.25),
        lobe,
        color,
    );
    painter.circle_filled(
        Pos2::new(center_x + radius * 0.50, center_y - radius * 0.25),
        lobe,
        color,
    );
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(center_x - radius * 1.02, center_y - radius * 0.08),
            Pos2::new(center_x + radius * 1.02, center_y - radius * 0.08),
            Pos2::new(center_x, center_y + radius * 0.95),
        ],
        color,
        Stroke::NONE,
    ));
}

/// Draws the weapon silhouette, filled white up to the loaded fraction.
fn draw_weapon(painter: &Painter, center_x: f32, center_y: f32, width: f32, player: &PlayerBox) {
    let Some(icon) = player.weapon_id.and_then(weapons::icon) else {
        return;
    };
    let rect = Rect::from_center_size(
        Pos2::new(center_x, center_y),
        Vec2::new(width, width / icon.aspect),
    );

    let loaded = match (player.weapon_id, player.ammo) {
        (Some(id), Some(ammo)) if ammo >= 0 => {
            weapons::magazine(id).map(|capacity| (ammo as f32 / capacity).clamp(0.0, 1.0))
        }
        _ => None,
    };

    draw_parts(painter, rect, icon, Color32::BLACK);

    let Some(loaded) = loaded else {
        draw_parts(painter, rect, icon, Color32::WHITE);
        return;
    };
    if loaded <= 0.0 {
        return;
    }
    let lit = Rect::from_min_size(rect.min, Vec2::new(rect.width() * loaded, rect.height()));
    draw_parts(&painter.with_clip_rect(lit), rect, icon, Color32::WHITE);
}

fn draw_parts(painter: &Painter, rect: Rect, icon: &weapons::Icon, color: Color32) {
    for part in icon.parts {
        let points: Vec<Pos2> = part
            .iter()
            .map(|[x, y]| {
                Pos2::new(
                    rect.left() + x * rect.width(),
                    rect.top() + y * rect.height(),
                )
            })
            .collect();
        painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
    }
}

fn color(rgba: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3])
}
