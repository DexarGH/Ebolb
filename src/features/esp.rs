//! Screen-space player boxes (ESP foundation).
//!
//! Box dimensions are an approximation: only the entity origin is known, so
//! the head is assumed to be [`PLAYER_HEIGHT`] units above the feet.

use super::{Feature, Frame, PlayerBox};
use crate::config::Config;
use crate::game::{w2s, Snapshot, Vec3};

/// Approximate standing player height in world units.
const PLAYER_HEIGHT: f32 = 72.0;
/// Box width relative to box height.
const BOX_ASPECT: f32 = 0.45;

#[derive(Default)]
pub struct Esp;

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

        let width = config.screen_width as f32;
        let height = config.screen_height as f32;

        for player in &world.players {
            let Some(origin) = player.position else {
                continue;
            };

            let feet = w2s::world_to_screen(matrix, origin, width, height);
            let head = w2s::world_to_screen(
                matrix,
                Vec3 {
                    x: origin.x,
                    y: origin.y,
                    z: origin.z + PLAYER_HEIGHT,
                },
                width,
                height,
            );
            let (Some((feet_x, feet_y)), Some((head_x, head_y))) = (feet, head) else {
                continue;
            };

            let box_height = feet_y - head_y;
            if box_height <= 1.0 {
                continue;
            }
            let box_width = box_height * BOX_ASPECT;

            frame.player_boxes.push(PlayerBox {
                x: (feet_x + head_x) * 0.5 - box_width * 0.5,
                y: head_y,
                width: box_width,
                height: box_height,
                health: player.health,
                team: player.team,
                is_local: player.is_local,
            });
        }
    }
}
