//! Features and the per-frame data they publish.
//!
//! There is deliberately no drawing code here. Every feature writes into
//! [`Frame`]: [`crate::ui::egui`] draws the player ESP with egui, and
//! [`crate::ui::panorama`] draws the remaining HUD panels with the game's own UI.

pub mod combat;
pub mod esp;
pub mod hud;
pub mod misc;
pub mod world;

pub use combat::aimbot_math::{
    angle_delta, angles_from_vector, angles_to_fov, distance_scale, vec2_clamp,
};
pub use esp::{hsb_to_rgb, Chams, ChamsColor, ChamsPass, ChamsTarget, Esp};
pub use hud::{BombPlantAlert, BombTimer, FovCircle, GameInfo, KillfeedPreserver, SpectatorList};
pub use misc::{GrenadePredict, ImpactChanger};
pub use world::NightMode;

use crate::config::Config;
use crate::core::profile::ProfileRow;
use crate::game::{GrenadeKind, Snapshot};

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
    /// Nearest bombsite (`0` = A, `1` = B); `None` hides both icons.
    pub bombsite: Option<i32>,
    /// `Some(true)` = arming fits before the round ends (green),
    /// `Some(false)` = it does not (red), `None` = unknown (fallback colours).
    pub can_finish_arming_before_round_end: Option<bool>,
}

/// Night-mode scene description. The feature only publishes it; the runtime
/// writes the world material tint, lighting and sky entity.
#[derive(Clone, Debug, PartialEq)]
pub struct NightModeView {
    pub enabled: bool,
    pub walls_hsv: [f32; 3],
    pub overlay_transparency: f32,
    pub exposure: f32,
    pub skybox_map: String,
    pub skybox_tint: [f32; 3],
}

impl NightModeView {
    /// Final RGB multiplied into the world meshes: the HSV pick mixed from
    /// neutral white by `overlay_transparency` (0 keeps the textures).
    pub fn walls_rgb(&self) -> [f32; 3] {
        let rgb = crate::config::hsv_to_rgb(self.walls_hsv);
        let alpha = self.overlay_transparency.clamp(0.0, 1.0);
        [
            1.0 - alpha + rgb[0] * alpha,
            1.0 - alpha + rgb[1] * alpha,
            1.0 - alpha + rgb[2] * alpha,
        ]
    }
}

/// Particle/smoke colours for the Impact changer module.
#[derive(Clone, Debug, PartialEq)]
pub struct ImpactChangerView {
    pub shots: Option<[f32; 3]>,
    pub explosion: Option<[f32; 3]>,
    pub fire: Option<[f32; 3]>,
    pub smoke: Option<[f32; 3]>,
}

/// One player observing the local player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpectatorView {
    /// Empty when the controller/name could not be resolved; the HUD paints
    /// such rows red instead of inventing a nickname.
    pub name: String,
    pub steam_id: Option<u64>,
}

/// Screen-space circle showing the aimbot FOV.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FovCircleView {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
}

/// Local-player kill notices to keep alive in the HUD killfeed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KillfeedPreserverView {
    pub curtime: f32,
    pub round_start_time: f32,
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

/// One predicted grenade path in screen space.
#[derive(Clone, Debug, PartialEq)]
pub struct GrenadePredictionView {
    pub kind: GrenadeKind,
    /// Projected path samples; `None` is a point behind the camera.
    pub points: Vec<Option<[f32; 2]>>,
    pub landing: Option<[f32; 2]>,
    /// Seconds until the projectile detonates from now.
    pub seconds_left: f32,
    /// Lifetime used for the ring: elapsed time plus `seconds_left`.
    pub total_seconds: f32,
}

/// Everything a renderer needs for one frame.
#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub bomb_timer: Option<BombTimerView>,
    pub plant_alert: Option<PlantAlertView>,
    pub player_boxes: Vec<PlayerBox>,
    pub spectators: Vec<SpectatorView>,
    pub killfeed_preserver: Option<KillfeedPreserverView>,
    pub chams: Vec<ChamsTarget>,
    pub night_mode: Option<NightModeView>,
    pub impact_changer: Option<ImpactChangerView>,
    pub fov_circle: Option<FovCircleView>,
    pub grenade_predictions: Vec<GrenadePredictionView>,
    pub game_info: Option<GameInfoView>,
    pub debug: Option<DebugView>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GameInfoView {
    pub ping_ms: Option<u32>,
    pub loss_percent: Option<f32>,
    pub fps: f32,
    pub cpu_percent: f32,
    pub gpu_percent: Option<f32>,
    pub memory_mb: f32,
}

/// One combat module in the expanded debug HUD.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DebugCombatRow {
    pub name: String,
    /// Bind and key mode, e.g. `Mouse 5 hold` or `always`.
    pub bind: String,
    /// `ACTIVE`, `IDLE` or `OFF`.
    pub state: String,
    /// Target description, e.g. `#7 enemy 87hp`.
    pub target: String,
    pub active: bool,
}

/// Expanded debug HUD: local player data, active modules and the slowest
/// stages of the current tick.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DebugView {
    pub weapon: String,
    pub speed: Option<f32>,
    pub players: usize,
    pub enemies: usize,
    /// Enabled modules, comma separated.
    pub enabled: String,
    pub combat: Vec<DebugCombatRow>,
    /// Already truncated to the hottest entries by the runtime.
    pub hot: Vec<ProfileRow>,
}

impl Frame {
    pub fn clear(&mut self) {
        self.bomb_timer = None;
        self.plant_alert = None;
        self.player_boxes.clear();
        self.spectators.clear();
        self.killfeed_preserver = None;
        self.chams.clear();
        self.night_mode = None;
        self.impact_changer = None;
        self.fov_circle = None;
        self.grenade_predictions.clear();
        self.game_info = None;
        self.debug = None;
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
        Box::new(SpectatorList::default()),
        Box::new(KillfeedPreserver::default()),
        Box::new(Esp::default()),
        Box::new(Chams::default()),
        Box::new(NightMode::default()),
        Box::new(ImpactChanger::default()),
        Box::new(FovCircle::default()),
        Box::new(GrenadePredict::default()),
        Box::new(GameInfo::default()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{Bomb, Player, Spectator, Vec3};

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
            spectators: Vec::new(),
            bomb: Some(Bomb {
                ticking: true,
                blow_time: 45.0,
                defuse_end: Some(20.0),
                defusing: true,
                bombsite: 0,
            }),
            carried_c4: None,
            view_matrix: None,
            ..Default::default()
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
    fn defuse_alert_stays_visible_when_the_bomb_would_explode_first() {
        let mut world = world();
        world.bomb.as_mut().unwrap().defuse_end = Some(46.0);

        let mut frame = Frame::default();
        let mut feature = BombTimer::default();
        let mut config = Config::default();
        config.bomb_timer_enabled = true;

        feature.update(&config, &world, &mut frame);
        let timer = frame.bomb_timer.as_ref().unwrap();
        assert_eq!(timer.defuse_seconds_left, Some(36.0));
        assert!(!timer.can_be_defused);
    }

    #[test]
    fn plant_alert_requires_arming_window() {
        let mut world = world();
        world.carried_c4 = Some(crate::game::CarriedC4 {
            is_being_planted: true,
            arming_end: 12.5,
            time_to_arming_end: 2.5,
            bombsite: Some(0),
            can_finish_arming_before_round_end: Some(true),
        });

        let mut config = Config::default();
        config.bomb_plant_alert_enabled = true;

        let mut frame = Frame::default();
        BombPlantAlert::default().update(&config, &world, &mut frame);
        assert_eq!(
            frame.plant_alert,
            Some(PlantAlertView {
                seconds_to_arming_end: 2.5,
                bombsite: Some(0),
                can_finish_arming_before_round_end: Some(true),
            })
        );

        world.carried_c4.as_mut().unwrap().is_being_planted = false;
        frame.plant_alert = None;
        BombPlantAlert::default().update(&config, &world, &mut frame);
        assert!(frame.plant_alert.is_none(), "only while planting");

        world.carried_c4.as_mut().unwrap().is_being_planted = true;
        world.carried_c4.as_mut().unwrap().time_to_arming_end = 0.0;
        BombPlantAlert::default().update(&config, &world, &mut frame);
        assert!(frame.plant_alert.is_none(), "arming must still be running");
    }

    #[test]
    fn spectator_list_follows_config_and_copies_names() {
        let mut world = world();
        world.spectators = vec![Spectator {
            name: "observer".to_owned(),
            steam_id: Some(76561198000000000),
        }];

        let mut config = Config::default();
        let mut frame = Frame::default();
        SpectatorList::default().update(&config, &world, &mut frame);
        assert!(frame.spectators.is_empty(), "disabled by default");

        config.spectator_list_enabled = true;
        SpectatorList::default().update(&config, &world, &mut frame);
        assert_eq!(
            frame.spectators,
            vec![crate::features::SpectatorView {
                name: "observer".to_owned(),
                steam_id: Some(76561198000000000),
            }]
        );
    }

    #[test]
    fn killfeed_preserver_requires_enabled_and_round_start() {
        let mut world = world();
        world.round_start_time = Some(5.0);
        world.curtime = 12.0;

        let mut config = Config::default();
        let mut frame = Frame::default();
        KillfeedPreserver::default().update(&config, &world, &mut frame);
        assert!(frame.killfeed_preserver.is_none(), "disabled by default");

        config.killfeed_preserver_enabled = true;
        KillfeedPreserver::default().update(&config, &world, &mut frame);
        assert_eq!(
            frame.killfeed_preserver,
            Some(KillfeedPreserverView {
                curtime: 12.0,
                round_start_time: 5.0,
            })
        );

        world.round_start_time = None;
        frame.killfeed_preserver = None;
        KillfeedPreserver::default().update(&config, &world, &mut frame);
        assert!(frame.killfeed_preserver.is_none(), "needs a round start");
    }

    #[test]
    fn plant_alert_falls_back_when_arming_end_is_missing() {
        let mut world = world();
        world.carried_c4 = Some(crate::game::CarriedC4 {
            is_being_planted: true,
            arming_end: 0.0,
            time_to_arming_end: -10.0,
            bombsite: Some(1),
            can_finish_arming_before_round_end: None,
        });

        let mut config = Config::default();
        config.bomb_plant_alert_enabled = true;

        let mut frame = Frame::default();
        let mut feature = BombPlantAlert::default();

        feature.update(&config, &world, &mut frame);
        assert_eq!(
            frame.plant_alert.as_ref().unwrap().seconds_to_arming_end,
            3.0
        );

        world.curtime += 1.0;
        feature.update(&config, &world, &mut frame);
        assert_eq!(
            frame.plant_alert.as_ref().unwrap().seconds_to_arming_end,
            2.0
        );
    }

    #[test]
    fn night_mode_is_off_by_default_and_publishes_when_enabled() {
        let mut frame = Frame::default();
        NightMode::default().update(&Config::default(), &world(), &mut frame);
        assert!(frame.night_mode.is_none());

        let mut config = Config::default();
        config.night_mode.enabled = true;
        config.night_mode.walls_hsv = [0.1, 0.2, 0.3];
        config.night_mode.overlay_transparency = 0.5;
        config.night_mode.exposure = 1.5;
        config.night_mode.skybox_map = "de_mirage".to_owned();
        config.night_mode.skybox_tint = [0.7, 0.8, 0.9];
        NightMode::default().update(&config, &world(), &mut frame);
        let view = frame.night_mode.as_ref().unwrap();
        assert!(view.enabled);
        assert_eq!(view.walls_hsv, [0.1, 0.2, 0.3]);
        assert_eq!(view.overlay_transparency, 0.5);
        assert_eq!(view.exposure, 1.5);
        assert_eq!(view.skybox_map, "de_mirage");
        assert_eq!(view.skybox_tint, [0.7, 0.8, 0.9]);
        let expected = crate::config::hsv_to_rgb([0.1, 0.2, 0.3]);
        let walls = view.walls_rgb();
        for index in 0..3 {
            assert!((walls[index] - (0.5 + expected[index] * 0.5)).abs() < 1e-5);
        }
    }

    #[test]
    fn impact_changer_publishes_selected_colours() {
        let mut frame = Frame::default();
        ImpactChanger::default().update(&Config::default(), &world(), &mut frame);
        assert!(frame.impact_changer.is_none());

        let mut config = Config::default();
        config.impact_changer.enabled = true;
        config.impact_changer.shots = true;
        config.impact_changer.shots_color = [1.0, 0.0, 0.0];
        config.impact_changer.fire = true;
        config.impact_changer.fire_color = [0.0, 1.0, 0.0];
        ImpactChanger::default().update(&config, &world(), &mut frame);
        let view = frame.impact_changer.as_ref().unwrap();
        assert_eq!(view.shots, Some([1.0, 0.0, 0.0]));
        assert_eq!(view.fire, Some([0.0, 1.0, 0.0]));
        assert!(view.explosion.is_none());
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
