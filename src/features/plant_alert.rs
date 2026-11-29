//! "Bomb is being planted" alert.
//!
//! The original feature lives in `Features/Hud/BombPlantAlert` and draws
//! Panorama panels; here only the game-state part is ported.

use super::{Feature, Frame, PlantAlertView};
use crate::config::Config;
use crate::game::Snapshot;

#[derive(Default)]
pub struct BombPlantAlert;

impl Feature for BombPlantAlert {
    fn name(&self) -> &'static str {
        "bomb_plant_alert"
    }

    fn update(&mut self, config: &Config, world: &Snapshot, frame: &mut Frame) {
        if !config.bomb_plant_alert_enabled {
            return;
        }

        let Some(c4) = &world.carried_c4 else {
            return;
        };

        frame.plant_alert = Some(PlantAlertView {
            seconds_to_arming_end: c4.time_to_arming_end,
        });
    }
}
