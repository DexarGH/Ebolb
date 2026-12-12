//! Publishes the aimbot FOV circle for the Panorama HUD.

use crate::config::Config;
use crate::features::esp::projection_size;
use crate::features::{Feature, FovCircleView, Frame};
use crate::game::Snapshot;

#[derive(Default)]
pub struct FovCircle;

impl Feature for FovCircle {
    fn name(&self) -> &'static str {
        "fov_circle"
    }

    fn update(&mut self, config: &Config, _world: &Snapshot, frame: &mut Frame) {
        if !config.aimbot_enabled || !config.aimbot.fov_circle {
            return;
        }
        let (width, height) = projection_size(config);
        let fov = config.aimbot.fov.clamp(0.1, 180.0);
        let screen_fov = 90.0_f32;
        let radius =
            (height * 0.5) * (fov.to_radians().tan() / (screen_fov * 0.5).to_radians().tan()).abs();
        let radius = radius.min(width.min(height) * 0.5);
        if radius <= 0.0 {
            return;
        }
        frame.fov_circle = Some(FovCircleView {
            x: width * 0.5,
            y: height * 0.5,
            radius,
        });
    }
}
