//! Spectator list feature. Only publishes the observers' names and SteamIDs;
//! the Panorama HUD renders them under the radar.

use crate::config::Config;
use crate::features::{Feature, Frame, SpectatorView};
use crate::game::Snapshot;

#[derive(Default)]
pub struct SpectatorList;

impl Feature for SpectatorList {
    fn name(&self) -> &'static str {
        "spectator_list"
    }

    fn update(&mut self, config: &Config, world: &Snapshot, frame: &mut Frame) {
        if !config.spectator_list_enabled {
            return;
        }

        frame.spectators = world
            .spectators
            .iter()
            .map(|spectator| SpectatorView {
                name: spectator.name.clone(),
                steam_id: spectator.steam_id,
            })
            .collect();
    }
}
