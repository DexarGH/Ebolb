//! Grenade prediction overlay: path, landing icon and fuse ring.
//!
//! The feature already projects the world points, so this module only paints
//! screen-space primitives. The colour follows the grenade type and the ring
//! drains as the fuse burns down.

use std::f32::consts::{FRAC_PI_2, TAU};

use egui::{Align2, Color32, FontId, Id, LayerId, Order, Pos2, Rect, Shape, Stroke, Vec2};

use super::weapons;
use crate::config::Config;
use crate::features::{Frame, GrenadePredictionView};
use crate::game::GrenadeKind;

pub fn draw(ctx: &egui::Context, frame: &Frame, config: &Config) {
    if frame.grenade_predictions.is_empty() {
        return;
    }
    let painter = ctx.layer_painter(LayerId::new(Order::Background, Id::unique("vk_grenade")));
    let scale = config.ui_scale.clamp(0.75, 1.5);
    for prediction in &frame.grenade_predictions {
        draw_prediction(&painter, prediction, scale);
    }
}

fn draw_prediction(painter: &egui::Painter, prediction: &GrenadePredictionView, scale: f32) {
    let color = kind_color(prediction.kind);
    draw_path(painter, prediction, color, scale);

    let Some([x, y]) = prediction.landing else {
        return;
    };
    let center = Pos2::new(x, y);
    let radius = 18.0 * scale;

    painter.circle_filled(center, radius * 0.72, Color32::from_black_alpha(160));
    draw_icon(painter, center, radius, prediction.kind);

    let total = prediction.total_seconds.max(0.001);
    let fraction = (prediction.seconds_left / total).clamp(0.0, 1.0);
    draw_ring(painter, center, radius, fraction, color, scale);

    painter.text(
        Pos2::new(center.x, center.y + radius + 9.0 * scale),
        Align2::CENTER_CENTER,
        format!("{:.1}", prediction.seconds_left.max(0.0)),
        FontId::proportional(12.0 * scale),
        color,
    );
}

fn draw_path(
    painter: &egui::Painter,
    prediction: &GrenadePredictionView,
    color: Color32,
    scale: f32,
) {
    for outline in [true, false] {
        let stroke = if outline {
            Stroke::new(2.5 * scale, Color32::from_black_alpha(90))
        } else {
            Stroke::new(1.3 * scale, color)
        };
        let mut previous: Option<Pos2> = None;
        for point in &prediction.points {
            match point {
                Some([x, y]) => {
                    let current = Pos2::new(*x, *y);
                    if let Some(prev) = previous {
                        if prev.distance(current) < 2000.0 {
                            painter.line_segment([prev, current], stroke);
                        }
                    }
                    previous = Some(current);
                }
                None => previous = None,
            }
        }
    }
}

fn draw_icon(painter: &egui::Painter, center: Pos2, radius: f32, kind: GrenadeKind) {
    let Some(icon) = weapons::icon(kind.item_index()) else {
        return;
    };
    let size = radius * 1.05;
    let rect = Rect::from_center_size(center, Vec2::new(size, size / icon.aspect));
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
        painter.add(Shape::convex_polygon(points, Color32::WHITE, Stroke::NONE));
    }
}

fn draw_ring(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    fraction: f32,
    color: Color32,
    scale: f32,
) {
    painter.circle_stroke(
        center,
        radius,
        Stroke::new(3.0 * scale, Color32::from_black_alpha(150)),
    );
    if fraction <= 0.0 {
        return;
    }
    let stroke = Stroke::new(3.0 * scale, color);
    if fraction >= 0.999 {
        painter.circle_stroke(center, radius, stroke);
        return;
    }
    let steps = ((fraction * 64.0).ceil() as usize).max(1);
    let end = -FRAC_PI_2 + fraction * TAU;
    let points: Vec<Pos2> = (0..=steps)
        .map(|index| {
            let angle = -FRAC_PI_2 + (end + FRAC_PI_2) * index as f32 / steps as f32;
            Pos2::new(
                center.x + angle.cos() * radius,
                center.y + angle.sin() * radius,
            )
        })
        .collect();
    painter.add(Shape::line(points, stroke));
}

fn kind_color(kind: GrenadeKind) -> Color32 {
    match kind {
        GrenadeKind::He => Color32::from_rgb(238, 122, 66),
        GrenadeKind::Flash => Color32::from_rgb(255, 240, 158),
        GrenadeKind::Smoke => Color32::from_rgb(198, 202, 214),
        GrenadeKind::Molotov => Color32::from_rgb(255, 142, 54),
        GrenadeKind::Decoy => Color32::from_rgb(182, 124, 255),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_has_a_distinct_colour() {
        let colors = [
            kind_color(GrenadeKind::He),
            kind_color(GrenadeKind::Flash),
            kind_color(GrenadeKind::Smoke),
            kind_color(GrenadeKind::Molotov),
            kind_color(GrenadeKind::Decoy),
        ];
        for (index, color) in colors.iter().enumerate() {
            assert!(
                !colors[..index].contains(color),
                "duplicate grenade colour at {index}"
            );
        }
    }
}
