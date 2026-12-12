//! "Bomb is being planted" alert.
//!
//! The original feature lives in `Features/Hud/BombPlantAlert` and draws
//! Panorama panels; here only the game-state part is ported.

use crate::config::Config;
use crate::core::logging;
use crate::features::{Feature, Frame, PlantAlertView};
use crate::game::Snapshot;

#[derive(Default)]
pub struct BombPlantAlert {
    active: bool,
    fallback_started_at: Option<f32>,
}

impl Feature for BombPlantAlert {
    fn name(&self) -> &'static str {
        "bomb_plant_alert"
    }

    fn update(&mut self, config: &Config, world: &Snapshot, frame: &mut Frame) {
        let was_active = self.active;
        self.active = false;
        if !config.bomb_plant_alert_enabled {
            self.fallback_started_at = None;
            return;
        }

        let Some(c4) = &world.carried_c4 else {
            self.fallback_started_at = None;
            return;
        };
        if !c4.is_being_planted {
            self.fallback_started_at = None;
            return;
        }

        let seconds = if c4.time_to_arming_end > 0.0 {
            self.fallback_started_at = None;
            c4.time_to_arming_end
        } else if c4.arming_end <= 0.0 {
            let start = *self.fallback_started_at.get_or_insert(world.curtime);
            (3.0 - (world.curtime - start)).max(0.0)
        } else {
            self.fallback_started_at = None;
            return;
        };

        frame.plant_alert = Some(PlantAlertView {
            seconds_to_arming_end: seconds,
            bombsite: c4.bombsite,
            can_finish_arming_before_round_end: c4.can_finish_arming_before_round_end,
        });
        if !was_active {
            self.active = true;
            logging::info(format!(
                "plant alert: {:.2}s bombsite={:?} fits_round={:?}",
                seconds, c4.bombsite, c4.can_finish_arming_before_round_end
            ));
        }
    }
}
