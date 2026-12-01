//! Screen-space glow outlines.
//!
//! The engine's own model/outline glow requires scene-object pipeline calls
//! that are not safe from a foreign thread, so the selected [`GlowTarget`]s
//! are drawn as colored outlines around the players instead. Model glow is
//! drawn thicker than outline glow, matching the two passes.

use super::{esp, Feature, Frame, GlowStyle, ScreenGlow};
use crate::config::Config;
use crate::game::Snapshot;

/// Outline glow is translucent in the config; raise it enough to be visible
/// over the game while keeping the soft look.
const MIN_ALPHA: u8 = 140;

#[derive(Default)]
pub struct GlowBoxes;

impl Feature for GlowBoxes {
    fn name(&self) -> &'static str {
        "glow_boxes"
    }

    fn update(&mut self, config: &Config, world: &Snapshot, frame: &mut Frame) {
        let Some(matrix) = &world.view_matrix else {
            return;
        };
        let (width, height) = esp::projection_size(config);

        let targets: Vec<_> = frame
            .model_glow
            .iter()
            .chain(frame.outline_glow.iter())
            .copied()
            .collect();

        for target in targets {
            let Some(player) = world
                .players
                .iter()
                .find(|player| player.entity == target.entity)
            else {
                continue;
            };
            let Some(origin) = player.position else {
                continue;
            };
            let Some((x, y, box_width, box_height)) = esp::screen_box(matrix, origin, width, height)
            else {
                continue;
            };

            frame.screen_glow.push(ScreenGlow {
                x,
                y,
                width: box_width,
                height: box_height,
                color: [
                    target.color.r,
                    target.color.g,
                    target.color.b,
                    target.color.a.max(MIN_ALPHA),
                ],
                thickness: match target.style {
                    GlowStyle::Model => 4.0,
                    GlowStyle::Outline => 2.0,
                },
            });
        }
    }
}
