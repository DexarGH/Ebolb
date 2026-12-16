//! Night mode: the feature publishes the configured scene description; the
//! runtime applies the material tint, lighting, sky/fog entities and optional
//! convars (DoF, weather, fullbright).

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
        let settings = &config.night_mode;
        if !settings.enabled {
            return;
        }

        frame.night_mode = Some(NightModeView {
            enabled: true,
            walls_hsv: settings.walls_hsv,
            overlay_transparency: settings.overlay_transparency,
            exposure: settings.exposure,
            skybox_map: settings.skybox_map.clone(),
            skybox_tint: settings.skybox_tint,
        });
    }
}
