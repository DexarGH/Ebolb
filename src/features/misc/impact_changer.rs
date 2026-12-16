use crate::config::Config;
use crate::features::{Feature, Frame, ImpactChangerView};
use crate::game::Snapshot;

/// Publishes the effect colours for the particle/smoke hooks.
///
/// The hooks themselves run on engine worker threads and only read atomics;
/// this feature just decides which categories are active and with what colour.
#[derive(Default)]
pub struct ImpactChanger;

impl Feature for ImpactChanger {
    fn name(&self) -> &'static str {
        "impact_changer"
    }

    fn update(&mut self, config: &Config, _world: &Snapshot, frame: &mut Frame) {
        let settings = &config.impact_changer;
        if !settings.enabled {
            return;
        }
        frame.impact_changer = Some(ImpactChangerView {
            shots: settings.shots.then_some(settings.shots_color),
            explosion: settings.explosion.then_some(settings.explosion_color),
            fire: settings.fire.then_some(settings.fire_color),
            smoke: settings.smoke.then_some(settings.smoke_color),
        });
    }
}
