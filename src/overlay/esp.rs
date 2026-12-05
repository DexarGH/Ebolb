//! Player ESP drawn with egui.
//!
//! The Panorama version anchored a fixed 256 px row at the player's feet and
//! scaled it with the projected box height. egui has no access to the game's
//! SVG icons, so the arrow, health cross and weapon/ammo are drawn with
//! primitives and text in the same order and at the same place.

use egui::{Align2, Color32, FontId, Id, LayerId, Order, Painter, Pos2, Rect, Stroke, Vec2};

use crate::features::{Frame, PlayerBox};

pub fn draw(ctx: &egui::Context, frame: &Frame) {
    if frame.player_boxes.is_empty() {
        return;
    }

    let painter = ctx.layer_painter(LayerId::new(Order::Background, Id::unique("vk_esp")));
    for player in &frame.player_boxes {
        if player.width <= 0.0 || player.height <= 0.0 {
            continue;
        }
        draw_player(&painter, player);
    }
}

fn draw_player(painter: &Painter, player: &PlayerBox) {
    let scale = (player.height / 150.0).clamp(0.4, 1.0);
    let center_x = player.x + player.width * 0.5;
    let feet = player.y + player.height;

    let arrow = color(crate::panorama::hud::arrow_color(
        player.team,
        player.player_color,
    ));
    let health = color(crate::panorama::hud::health_color(player.health));

    draw_arrow(painter, center_x, feet, scale, arrow);

    let health_y = feet + 37.0 * scale;
    draw_health_cross(painter, center_x - 18.0 * scale, health_y, scale, health);
    painter.text(
        Pos2::new(center_x - 8.0 * scale, health_y),
        Align2::LEFT_CENTER,
        player.health.clamp(0, 100).to_string(),
        FontId::proportional(22.0 * scale),
        health,
    );

    let weapon_y = feet + 62.0 * scale;
    if let Some(weapon) = player.weapon_id.and_then(crate::panorama::hud::weapon_icon) {
        let label = weapon.replace('_', " ").to_uppercase();
        painter.text(
            Pos2::new(center_x, weapon_y),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(18.0 * scale),
            Color32::WHITE,
        );
    }
    if let Some(ammo) = player.ammo.filter(|ammo| *ammo >= 0) {
        painter.text(
            Pos2::new(center_x, weapon_y + 22.0 * scale),
            Align2::CENTER_CENTER,
            ammo.to_string(),
            FontId::proportional(20.0 * scale),
            Color32::WHITE,
        );
    }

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

fn draw_health_cross(painter: &Painter, center_x: f32, center_y: f32, scale: f32, color: Color32) {
    let arm = 8.0 * scale;
    let thickness = 3.0 * scale;
    let center = Pos2::new(center_x, center_y);
    painter.rect_filled(
        Rect::from_center_size(center, Vec2::new(arm * 2.0, thickness)),
        0,
        color,
    );
    painter.rect_filled(
        Rect::from_center_size(center, Vec2::new(thickness, arm * 2.0)),
        0,
        color,
    );
}

fn color(rgba: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3])
}
