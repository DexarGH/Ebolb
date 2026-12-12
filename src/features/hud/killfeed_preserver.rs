use crate::config::Config;
use crate::features::{Feature, Frame, KillfeedPreserverView};
use crate::game::Snapshot;

#[derive(Default)]
pub struct KillfeedPreserver;

impl Feature for KillfeedPreserver {
    fn name(&self) -> &'static str {
        "killfeed_preserver"
    }

    fn update(&mut self, config: &Config, world: &Snapshot, frame: &mut Frame) {
        if !config.killfeed_preserver_enabled || !world.in_game {
            return;
        }
        let Some(round_start_time) = world.round_start_time else {
            return;
        };
        frame.killfeed_preserver = Some(KillfeedPreserverView {
            curtime: world.curtime,
            round_start_time,
        });
    }
}
