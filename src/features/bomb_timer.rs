//! Bomb countdown feature. Port of `Features/Hud/BombTimer` without Panorama.

use super::{BombTimerView, Feature, Frame};
use crate::config::Config;
use crate::game::Snapshot;

#[derive(Default)]
pub struct BombTimer;

impl Feature for BombTimer {
    fn name(&self) -> &'static str {
        "bomb_timer"
    }

    fn update(&mut self, config: &Config, world: &Snapshot, frame: &mut Frame) {
        if !config.bomb_timer_enabled {
            return;
        }

        let Some(bomb) = &world.bomb else {
            return;
        };
        if !bomb.ticking {
            return;
        }

        let seconds_left = bomb.blow_time - world.curtime;
        if !(seconds_left > 0.0) {
            return;
        }

        let defuse_seconds_left = if config.bomb_timer_show_defuse_countdown {
            bomb.defuse_end
                .map(|end| end - world.curtime)
                .filter(|left| *left > 0.0 && *left <= seconds_left)
        } else {
            None
        };

        frame.bomb_timer = Some(BombTimerView {
            seconds_left,
            bombsite: bomb.bombsite,
            defusing: bomb.defusing,
            defuse_seconds_left,
            can_be_defused: bomb.defuse_end.is_some_and(|end| end < bomb.blow_time),
        });
    }
}
