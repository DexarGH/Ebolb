//! Night mode: three colours and an optional sky material from another map.
//!
//! The feature only publishes what the scene should look like; the runtime
//! writes the light data, world mesh tint and sky/fog entities.

use crate::config::Config;
use crate::features::{Feature, Frame, NightModeView};
use crate::game::Snapshot;

#[derive(Default)]
pub struct NightMode;

impl Feature for NightMode {
    fn name(&self) -> &'static str {
        "night_mode"
    }

    fn update(&mut self, config: &Config, _world: &Snapshot, frame: &mut Frame) {
        if !config.night_mode.enabled {
            return;
        }

        frame.night_mode = Some(NightModeView {
            walls_color: config.night_mode.walls_color,
            light_color: config.night_mode.light_color,
            skybox_color: config.night_mode.skybox_color,
            skybox_map: config.night_mode.skybox_map.clone(),
        });
    }
}
