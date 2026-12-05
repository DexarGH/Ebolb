//! Features and the per-frame data they publish.
//!
//! There is deliberately no drawing code here. Every feature writes into
//! [`Frame`]: [`crate::overlay`] draws the player ESP with egui, and
//! [`crate::panorama`] draws the remaining HUD panels with the game's own UI.

pub mod aimbot;
mod bomb_timer;
mod esp;
mod glow;
mod night_mode;
mod plant_alert;

pub use aimbot::{angle_delta, angles_from_vector, angles_to_fov, distance_scale, vec2_clamp};
pub use bomb_timer::BombTimer;
pub use esp::{Esp, FovCircle};
pub use glow::{hsb_to_rgb, GlowColor, GlowStyle, GlowTarget, ModelGlow, OutlineGlow};
pub use night_mode::NightMode;
pub use plant_alert::BombPlantAlert;

use crate::config::Config;
use crate::game::Snapshot;

/// Data for the bomb countdown (original `BombTimerPanel`).
#[derive(Clone, Debug, PartialEq)]
pub struct BombTimerView {
    pub seconds_left: f32,
    pub bombsite: i32,
    pub defusing: bool,
    pub defuse_seconds_left: Option<f32>,
    pub can_be_defused: bool,
}

/// Data for the "bomb is being planted" alert (original `BombPlantAlert`).
#[derive(Clone, Debug, PartialEq)]
pub struct PlantAlertView {
    pub seconds_to_arming_end: f32,
}

/// Desired world exposure for one frame. The runtime writes it to the live
/// post-processing volume and tonemap controller.
#[derive(Clone, Debug, PartialEq)]
pub struct NightModeView {
    pub brightness: f32,
    pub compensation: f32,
    pub post_processing: bool,
    pub tonemap_controller: bool,
    pub sky: bool,
    pub lights: bool,
    /// Scale the engine's baked world lighting.
    pub world_light: bool,
}

/// Screen-space circle showing the aimbot FOV.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FovCircleView {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
}

/// Screen-space box for a player (foundation for an ESP overlay).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerBox {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub health: i32,
    pub team: u8,
    pub player_color: Option<u8>,
    pub weapon_id: Option<u16>,
    pub ammo: Option<i32>,
    pub flash_seconds: Option<f32>,
    pub is_local: bool,
}

/// Everything a renderer needs for one frame.
#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub bomb_timer: Option<BombTimerView>,
    pub plant_alert: Option<PlantAlertView>,
    pub player_boxes: Vec<PlayerBox>,
    pub model_glow: Vec<GlowTarget>,
    pub outline_glow: Vec<GlowTarget>,
    pub night_mode: Option<NightModeView>,
    pub fov_circle: Option<FovCircleView>,
}

impl Frame {
    pub fn clear(&mut self) {
        self.bomb_timer = None;
        self.plant_alert = None;
        self.player_boxes.clear();
        self.model_glow.clear();
        self.outline_glow.clear();
        self.night_mode = None;
        self.fov_circle = None;
    }
}

pub trait Feature: Send {
    fn name(&self) -> &'static str;
    fn update(&mut self, config: &Config, world: &Snapshot, frame: &mut Frame);
}

/// The feature list used by the runtime, in execution order.
pub fn default_features() -> Vec<Box<dyn Feature>> {
    vec![
        Box::new(BombTimer::default()),
        Box::new(BombPlantAlert::default()),
        Box::new(Esp::default()),
        Box::new(ModelGlow::default()),
        Box::new(OutlineGlow::default()),
        Box::new(NightMode::default()),
        Box::new(FovCircle::default()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{Bomb, Player, Vec3};

    fn world() -> Snapshot {
        Snapshot {
            curtime: 10.0,
            in_game: true,
            local_pawn: Some(0x1000),
            local_team: Some(2),
            players: vec![Player {
                entity_index: 1,
                entity: 0x1000,
                health: 100,
                team: 2,
                position: Some(Vec3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                }),
                is_local: true,
                is_enemy: Some(false),
                player_color_index: None,
                weapon_id: None,
                ammo: None,
                flash_seconds: None,
            }],
            bomb: Some(Bomb {
                ticking: true,
                blow_time: 45.0,
                defuse_end: Some(20.0),
                defusing: true,
                bombsite: 0,
            }),
            carried_c4: None,
            view_matrix: None,
        }
    }

    #[test]
    fn bomb_timer_respects_config_and_computes_defuse() {
        let world = world();
        let mut frame = Frame::default();
        let mut feature = BombTimer::default();

        let mut config = Config::default();
        feature.update(&config, &world, &mut frame);
        assert!(frame.bomb_timer.is_none(), "disabled by default");

        config.bomb_timer_enabled = true;
        feature.update(&config, &world, &mut frame);
        let timer = frame.bomb_timer.as_ref().unwrap();
        assert_eq!(timer.seconds_left, 35.0);
        assert_eq!(timer.defuse_seconds_left, Some(10.0));
        assert!(timer.can_be_defused);

        config.bomb_timer_show_defuse_countdown = false;
        feature.update(&config, &world, &mut frame);
        assert_eq!(frame.bomb_timer.as_ref().unwrap().defuse_seconds_left, None);
    }

    #[test]
    fn plant_alert_requires_arming_window() {
        let mut world = world();
        world.carried_c4 = Some(crate::game::CarriedC4 {
            arming_end: 12.5,
            time_to_arming_end: 2.5,
        });

        let mut config = Config::default();
        config.bomb_plant_alert_enabled = true;

        let mut frame = Frame::default();
        BombPlantAlert::default().update(&config, &world, &mut frame);
        assert_eq!(
            frame.plant_alert,
            Some(PlantAlertView {
                seconds_to_arming_end: 2.5
            })
        );
    }

    #[test]
    fn night_mode_is_off_by_default_and_publishes_when_enabled() {
        let mut frame = Frame::default();
        NightMode::default().update(&Config::default(), &world(), &mut frame);
        assert!(frame.night_mode.is_none());

        let mut config = Config::default();
        config.night_mode.enabled = true;
        config.night_mode.brightness = 0.2;
        NightMode::default().update(&config, &world(), &mut frame);
        let view = frame.night_mode.as_ref().unwrap();
        assert_eq!(view.brightness, 0.2);
        assert!(view.post_processing);
        assert!(view.tonemap_controller);
        assert!(view.sky);
        assert!(view.lights);
        assert!(view.world_light);
    }

    #[test]
    fn esp_is_off_by_default() {
        let mut frame = Frame::default();
        Esp::default().update(&Config::default(), &world(), &mut frame);
        assert!(frame.player_boxes.is_empty());

        let config = Config {
            esp_enabled: true,
            ..Config::default()
        };
        // No view matrix -> nothing to draw.
        Esp::default().update(&config, &world(), &mut frame);
        assert!(frame.player_boxes.is_empty());
    }
}
