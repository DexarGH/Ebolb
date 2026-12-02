//! Screen-space player bounds for the in-world player info.
//!
//! The upstream `PlayerInfoInWorld` anchors its panel at the player's feet, so the
//! overlay only needs the projected feet point and the bounds the renderer
//! uses to place the arrow and the health number under the model. Dimensions
//! are an approximation: only the entity origin is known, so the head is
//! assumed to be [`PLAYER_HEIGHT`] units above the feet.

use super::{Feature, Frame, FovCircleView, PlayerBox};
use crate::config::Config;
use crate::game::{w2s, Matrix, Snapshot, Vec3};

/// Approximate standing player height in world units.
const PLAYER_HEIGHT: f32 = 72.0;
/// Box width relative to box height.
const BOX_ASPECT: f32 = 0.45;

#[derive(Default)]
pub struct Esp;

/// Resolution used for projection: the real screen size published by the
/// overlay window, falling back to the config values before it is open.
pub(crate) fn projection_size(config: &Config) -> (f32, f32) {
    match crate::ui::screen_size() {
        Some((width, height)) => (width as f32, height as f32),
        None => (config.screen_width as f32, config.screen_height as f32),
    }
}

/// Projects a player origin into `(x, y, width, height)` on screen.
pub(crate) fn screen_box(
    matrix: &Matrix,
    origin: Vec3,
    width: f32,
    height: f32,
) -> Option<(f32, f32, f32, f32)> {
    let feet = w2s::world_to_screen(matrix, origin, width, height);
    let head = w2s::world_to_screen(
        matrix,
        Vec3 {
            z: origin.z + PLAYER_HEIGHT,
            ..origin
        },
        width,
        height,
    );
    let (Some((feet_x, feet_y)), Some((head_x, head_y))) = (feet, head) else {
        return None;
    };

    let box_height = feet_y - head_y;
    if box_height <= 1.0 {
        return None;
    }
    let box_width = box_height * BOX_ASPECT;

    Some((
        (feet_x + head_x) * 0.5 - box_width * 0.5,
        head_y,
        box_width,
        box_height,
    ))
}

/// Draws the aimbot FOV circle on the overlay.
#[derive(Default)]
pub struct FovCircle;

impl Feature for FovCircle {
    fn name(&self) -> &'static str {
        "fov_circle"
    }

    fn update(&mut self, config: &Config, _world: &Snapshot, frame: &mut Frame) {
        if !config.aimbot_enabled || !config.aimbot.fov_circle {
            return;
        }
        let (width, height) = projection_size(config);
        let fov = config.aimbot.fov.clamp(0.1, 180.0);
        let screen_fov = 90.0_f32;
        let radius = (height * 0.5)
            * (fov.to_radians().tan()
                / (screen_fov * 0.5).to_radians().tan())
                .abs();
        let radius = radius.min(width.min(height) * 0.5);
        if radius <= 0.0 {
            return;
        }
        frame.fov_circle = Some(FovCircleView {
            x: width * 0.5,
            y: height * 0.5,
            radius,
        });
    }
}

impl Feature for Esp {
    fn name(&self) -> &'static str {
        "esp"
    }

    fn update(&mut self, config: &Config, world: &Snapshot, frame: &mut Frame) {
        if !config.esp_enabled {
            return;
        }
        let Some(matrix) = &world.view_matrix else {
            return;
        };

        let (width, height) = projection_size(config);

        for player in &world.players {
            // The upstream project never draws a box on the local player.
            if player.is_local {
                continue;
            }
            let Some(origin) = player.position else {
                continue;
            };
            let Some((x, y, box_width, box_height)) =
                screen_box(matrix, origin, width, height)
            else {
                continue;
            };

            frame.player_boxes.push(PlayerBox {
                x,
                y,
                width: box_width,
                height: box_height,
                health: player.health,
                team: player.team,
                is_local: player.is_local,
            });
        }
    }
}
