//! Player glow selection and coloring.
//!
//! This is the data layer of upstream `ModelGlow` / `OutlineGlow`: which
//! players glow, which hue every color mode produces, and the HSB → RGB
//! conversion. The two passes are different game effects: model glow applies
//! the game's spawn-protection attributes to the entity's scene objects, while
//! outline glow writes `CGlowProperty`. Which
//! players glow, which hue every color mode produces, and the HSB → RGB
//! conversion (ported from `Utils/ColorUtils.h`). It publishes
//! [`GlowTarget`]s through [`Frame`]; attaching them to the game is the
//! runtime's job (`Game::apply_model_glow` / `Game::apply_outline_glow`), which
//! writes engine state instead of draw commands.
//!
//! `PlayerOrTeamColor` uses the controller's competitive teammate color and
//! falls back to the team hue when the optional player-color signatures are
//! unavailable.

use super::{Feature, Frame};
use crate::config::{Config, GlowColorMode, GlowSettings};
use crate::game::{Player, Snapshot};

/// Model glow uses fully saturated, opaque colors (`model_glow_params`).
const MODEL_SATURATION: f32 = 1.0;
const MODEL_ALPHA: u8 = 255;
const MODEL_FALLBACK: GlowColor = GlowColor {
    r: 255,
    g: 255,
    b: 255,
    a: MODEL_ALPHA,
};

/// Outline glow is desaturated and translucent (`outline_glow_params`).
const OUTLINE_SATURATION: f32 = 0.5;
const OUTLINE_ALPHA: u8 = 102;
const OUTLINE_FALLBACK: GlowColor = GlowColor {
    r: 191,
    g: 191,
    b: 191,
    a: OUTLINE_ALPHA,
};

/// RGBA color in the layout expected by CS2 glow code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlowColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

/// Which glow pass produced a target. Model glow and outline glow are
/// separate game effects with different config sections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlowStyle {
    Model,
    Outline,
}

/// One entity that should glow, with its final color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlowTarget {
    pub entity: usize,
    pub team: u8,
    pub color: GlowColor,
    pub style: GlowStyle,
}

/// HSB → RGB, 1:1 with `color::HSBtoRGB` (including its 6-segment switch).
pub fn hsb_to_rgb(hue: f32, saturation: f32, brightness: f32, alpha: u8) -> GlowColor {
    let hue_position = hue * 6.0;
    let hue_segment = hue_position as i32;
    let hue_fraction = hue_position - hue_segment as f32;
    let chroma = brightness * saturation;
    let max = brightness;
    let min = max - chroma;
    let mid_descending = max - chroma * hue_fraction;
    let mid_ascending = min + chroma * hue_fraction;

    let (r, g, b) = match hue_segment {
        0 => (max, mid_ascending, min),
        1 => (mid_descending, max, min),
        2 => (min, max, mid_ascending),
        3 => (min, mid_descending, max),
        4 => (mid_ascending, min, max),
        _ => (max, min, mid_descending),
    };

    GlowColor {
        r: (r * 255.0) as u8,
        g: (g * 255.0) as u8,
        b: (b * 255.0) as u8,
        a: alpha,
    }
}

fn hue_color(hue_degrees: f32, saturation: f32, alpha: u8) -> GlowColor {
    hsb_to_rgb(hue_degrees / 360.0, saturation, 1.0, alpha)
}

/// Team hue: 2 = T, 3 = CT (upstream `TeamNumber`).
pub fn team_hue(team: u8, settings: &GlowSettings) -> Option<u16> {
    match team {
        2 => Some(settings.team_t_hue),
        3 => Some(settings.team_ct_hue),
        _ => None,
    }
}

/// Competitive teammate color hue (`cs2::PlayerColorIndex`).
pub fn player_hue(index: u8, settings: &GlowSettings) -> Option<u16> {
    match index {
        0 => Some(settings.player_blue_hue),
        1 => Some(settings.player_green_hue),
        2 => Some(settings.player_yellow_hue),
        3 => Some(settings.player_orange_hue),
        4 => Some(settings.player_purple_hue),
        _ => None,
    }
}

/// Health-based hue, matching upstream `healthFraction` and the
/// low/high interpolation used by both glow features.
pub fn health_hue(health: i32, settings: &GlowSettings) -> f32 {
    let health = health.clamp(1, 100);
    let fraction = (health - 1) as f32 / 99.0;
    let low = settings.low_health_hue as f32;
    let high = settings.high_health_hue as f32;

    if low < high {
        low + (high - low) * fraction
    } else {
        low - (low - high) * fraction
    }
}

/// Computes the glow color for a player. `None` hue (unknown enemy/ally
/// status) yields the upstream fallback color.
fn player_color(
    player: &Player,
    settings: &GlowSettings,
    saturation: f32,
    alpha: u8,
    fallback: GlowColor,
) -> GlowColor {
    let hue = match settings.color_mode {
        GlowColorMode::PlayerOrTeamColor => player
            .player_color_index
            .and_then(|index| player_hue(index, settings))
            .or_else(|| team_hue(player.team, settings))
            .map(|hue| hue as f32),
        GlowColorMode::TeamColor => team_hue(player.team, settings).map(|hue| hue as f32),
        GlowColorMode::HealthBased => Some(health_hue(player.health, settings)),
        GlowColorMode::EnemyAlly => player
            .is_enemy
            .map(|enemy| {
                if enemy {
                    settings.enemy_hue
                } else {
                    settings.ally_hue
                }
            })
            .map(|hue| hue as f32),
    };

    match hue {
        Some(hue) => hue_color(hue, saturation, alpha),
        None => fallback,
    }
}

/// Whether a player should glow. Local player, dead players and non-T/CT
/// entities are skipped; `only_enemies` treats an unknown team relation as an
/// enemy (upstream uses `value_or(true)`).
fn should_glow(player: &Player, only_enemies: bool) -> bool {
    !player.is_local
        && player.health > 0
        && (2..=3).contains(&player.team)
        && (!only_enemies || player.is_enemy != Some(false))
}

fn collect_targets(
    world: &Snapshot,
    settings: &GlowSettings,
    style: GlowStyle,
    saturation: f32,
    alpha: u8,
    fallback: GlowColor,
) -> Vec<GlowTarget> {
    if !settings.enabled || !settings.players {
        return Vec::new();
    }

    world
        .players
        .iter()
        .filter(|player| should_glow(player, settings.only_enemies))
        .map(|player| GlowTarget {
            entity: player.entity,
            team: player.team,
            color: player_color(player, settings, saturation, alpha, fallback),
            style,
        })
        .collect()
}

/// Glow that replaces the model surface (upstream `ModelGlow`).
#[derive(Default)]
pub struct ModelGlow;

impl Feature for ModelGlow {
    fn name(&self) -> &'static str {
        "model_glow"
    }

    fn update(&mut self, config: &Config, world: &Snapshot, frame: &mut Frame) {
        frame.model_glow = collect_targets(
            world,
            &config.model_glow,
            GlowStyle::Model,
            MODEL_SATURATION,
            MODEL_ALPHA,
            MODEL_FALLBACK,
        );
    }
}

/// Translucent outline glow (upstream `OutlineGlow`).
#[derive(Default)]
pub struct OutlineGlow;

impl Feature for OutlineGlow {
    fn name(&self) -> &'static str {
        "outline_glow"
    }

    fn update(&mut self, config: &Config, world: &Snapshot, frame: &mut Frame) {
        frame.outline_glow = collect_targets(
            world,
            &config.outline_glow,
            GlowStyle::Outline,
            OUTLINE_SATURATION,
            OUTLINE_ALPHA,
            OUTLINE_FALLBACK,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::GlowColorMode;
    use crate::game::{Snapshot, Vec3};

    fn player(team: u8, health: i32, is_local: bool, is_enemy: Option<bool>) -> Player {
        Player {
            entity_index: 1,
            entity: 0x1000 + team as usize,
            health,
            team,
            position: Some(Vec3::default()),
            is_local,
            is_enemy,
            player_color_index: None,
            weapon_id: None,
            ammo: None,
            flash_seconds: None,
        }
    }

    fn world(players: Vec<Player>) -> Snapshot {
        Snapshot {
            curtime: 10.0,
            in_game: true,
            local_pawn: Some(0x1000),
            local_team: Some(2),
            players,
            bomb: None,
            carried_c4: None,
            view_matrix: None,
        }
    }

    fn enabled(settings: GlowSettings) -> Config {
        Config {
            model_glow: settings.clone(),
            outline_glow: settings,
            ..Config::default()
        }
    }

    #[test]
    fn hsb_matches_primary_colors() {
        assert_eq!(
            hsb_to_rgb(0.0, 1.0, 1.0, 255),
            GlowColor {
                r: 255,
                g: 0,
                b: 0,
                a: 255
            }
        );
        assert_eq!(
            hsb_to_rgb(120.0 / 360.0, 1.0, 1.0, 255),
            GlowColor {
                r: 0,
                g: 255,
                b: 0,
                a: 255
            }
        );
        assert_eq!(
            hsb_to_rgb(240.0 / 360.0, 1.0, 1.0, 255),
            GlowColor {
                r: 0,
                g: 0,
                b: 255,
                a: 255
            }
        );
    }

    #[test]
    fn health_hue_interpolates_between_endpoints() {
        let settings = GlowSettings {
            low_health_hue: 0,
            high_health_hue: 120,
            ..GlowSettings::default()
        };
        assert_eq!(health_hue(1, &settings), 0.0);
        assert_eq!(health_hue(100, &settings), 120.0);
        assert!((health_hue(50, &settings) - 59.39).abs() < 0.5);

        let reversed = GlowSettings {
            low_health_hue: 120,
            high_health_hue: 0,
            ..GlowSettings::default()
        };
        assert_eq!(health_hue(1, &reversed), 120.0);
        assert_eq!(health_hue(100, &reversed), 0.0);
    }

    #[test]
    fn model_and_outline_are_disabled_by_default() {
        let mut frame = Frame::default();
        let world = world(vec![player(3, 100, false, Some(true))]);

        ModelGlow.update(&Config::default(), &world, &mut frame);
        OutlineGlow.update(&Config::default(), &world, &mut frame);

        assert!(frame.model_glow.is_empty());
        assert!(frame.outline_glow.is_empty());
    }

    #[test]
    fn glow_skips_local_player_and_allies() {
        let world = world(vec![
            player(2, 100, true, Some(false)),
            player(2, 100, false, Some(false)),
            player(3, 100, false, Some(true)),
        ]);
        let config = enabled(GlowSettings {
            enabled: true,
            only_enemies: true,
            ..GlowSettings::default()
        });

        let mut frame = Frame::default();
        ModelGlow.update(&config, &world, &mut frame);

        assert_eq!(frame.model_glow.len(), 1);
        let target = frame.model_glow[0];
        assert_eq!(target.team, 3);
        assert_eq!(target.entity, 0x1003);
        assert_eq!(target.style, GlowStyle::Model);

        frame.clear();
        config_only_enemies_off(&world, &mut frame);
        assert_eq!(frame.model_glow.len(), 2);
    }

    fn config_only_enemies_off(world: &Snapshot, frame: &mut Frame) {
        let config = enabled(GlowSettings {
            enabled: true,
            only_enemies: false,
            ..GlowSettings::default()
        });
        ModelGlow.update(&config, world, frame);
    }

    #[test]
    fn team_and_health_modes_pick_expected_colors() {
        let world = world(vec![player(3, 100, false, Some(true))]);

        let team_config = enabled(GlowSettings {
            enabled: true,
            color_mode: GlowColorMode::TeamColor,
            team_ct_hue: 0,
            ..GlowSettings::default()
        });
        let mut frame = Frame::default();
        ModelGlow.update(&team_config, &world, &mut frame);
        assert_eq!(
            frame.model_glow[0].color,
            GlowColor {
                r: 255,
                g: 0,
                b: 0,
                a: 255
            }
        );

        let health_config = enabled(GlowSettings {
            enabled: true,
            color_mode: GlowColorMode::HealthBased,
            low_health_hue: 240,
            high_health_hue: 240,
            ..GlowSettings::default()
        });
        ModelGlow.update(&health_config, &world, &mut frame);
        assert_eq!(
            frame.model_glow[0].color,
            GlowColor {
                r: 0,
                g: 0,
                b: 255,
                a: 255
            }
        );
    }

    #[test]
    fn player_or_team_uses_player_color_with_team_fallback() {
        let mut colored = player(3, 100, false, Some(true));
        colored.player_color_index = Some(0);
        let world = world(vec![colored, player(3, 100, false, Some(true))]);
        let config = enabled(GlowSettings {
            enabled: true,
            color_mode: GlowColorMode::PlayerOrTeamColor,
            player_blue_hue: 0,
            team_ct_hue: 120,
            ..GlowSettings::default()
        });

        let mut frame = Frame::default();
        ModelGlow.update(&config, &world, &mut frame);

        assert_eq!(frame.model_glow.len(), 2);
        assert_eq!(
            frame.model_glow[0].color,
            GlowColor {
                r: 255,
                g: 0,
                b: 0,
                a: 255
            }
        );
        assert_eq!(
            frame.model_glow[1].color,
            GlowColor {
                r: 0,
                g: 255,
                b: 0,
                a: 255
            }
        );
    }

    #[test]
    fn enemy_ally_mode_uses_fallback_for_unknown_relation() {
        let world = world(vec![player(3, 100, false, None)]);
        let config = enabled(GlowSettings {
            enabled: true,
            color_mode: GlowColorMode::EnemyAlly,
            ..GlowSettings::default()
        });

        let mut frame = Frame::default();
        OutlineGlow.update(&config, &world, &mut frame);

        assert_eq!(frame.outline_glow.len(), 1);
        assert_eq!(frame.outline_glow[0].color, OUTLINE_FALLBACK);
    }

    #[test]
    fn outline_is_desaturated_and_translucent() {
        let world = world(vec![player(3, 100, false, Some(true))]);
        let config = enabled(GlowSettings {
            enabled: true,
            color_mode: GlowColorMode::TeamColor,
            team_ct_hue: 0,
            ..GlowSettings::default()
        });

        let mut frame = Frame::default();
        OutlineGlow.update(&config, &world, &mut frame);

        // saturation 0.5: hue 0 becomes (255, 127, 127), alpha is 102
        assert_eq!(
            frame.outline_glow[0].color,
            GlowColor {
                r: 255,
                g: 127,
                b: 127,
                a: 102
            }
        );
    }
}
