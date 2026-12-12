//! World lighting control.
//!
//! The two well-known CS2 night-mode methods are combined here: the active
//! post-processing volume's exposure clamp (the map entity every guide writes)
//! and the tonemap controller's auto-exposure range (the final values the
//! renderer consumes). The feature only publishes the desired values; the
//! runtime writes them to the game and restores the originals on disable.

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
            brightness: config.night_mode.brightness,
            compensation: config.night_mode.compensation,
            post_processing: config.night_mode.post_processing,
            tonemap_controller: config.night_mode.tonemap_controller,
            sky: config.night_mode.sky,
            lights: config.night_mode.lights,
            world_light: config.night_mode.world_light,
        });
    }
}
