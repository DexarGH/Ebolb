//! Chams: player model colouring for the two engine passes.
//!
//! The feature intentionally has no drawing code. It publishes [`ChamsTarget`]s
//! through [`Frame`]; the runtime turns them into handle/colour maps and hands
//! those to the material hook in [`crate::game::chams_hook`]. The hook swaps each
//! player mesh's material during `DrawArray`, so the visible and through-wall
//! passes are both native scene draws.
//!
//! One settings block controls both passes. The four colour modes are
//! `player`, `team`, `custom`, `visibility`. `player`, `team` and `custom` use
//! one RGB for both passes; `visibility` has separate visible and through-wall
//! colours.

use crate::config::{ChamsColorMode, ChamsSettings, Config};
use crate::features::{Feature, Frame};
use crate::game::{Player, Snapshot};

/// The visible material is fully opaque.
const VISIBLE_ALPHA: u8 = 255;
/// The through-wall pass is translucent so stacked meshes stay readable.
const INVISIBLE_ALPHA: u8 = 102;
const FALLBACK: [u8; 3] = [191, 191, 191];

/// RGBA colour in the layout expected by CS2 glow code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChamsColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

/// Which engine effect produced a target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChamsPass {
    /// Tints the model surface; walls occlude it.
    Visible,
    /// Draws through walls.
    Invisible,
}

/// One entity that should be coloured, with its final colour and pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChamsTarget {
    pub entity: usize,
    pub team: u8,
    pub color: ChamsColor,
    pub pass: ChamsPass,
}

/// HSB → RGB, 1:1 with `color::HSBtoRGB` (including its 6-segment switch).
pub fn hsb_to_rgb(hue: f32, saturation: f32, brightness: f32, alpha: u8) -> ChamsColor {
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

    ChamsColor {
        r: (r * 255.0) as u8,
        g: (g * 255.0) as u8,
        b: (b * 255.0) as u8,
        a: alpha,
    }
}

/// Team colour: 2 = T, 3 = CT (upstream `TeamNumber`).
fn team_color(team: u8, settings: &ChamsSettings) -> Option<[u8; 3]> {
    match team {
        2 => Some(settings.team_t_color),
        3 => Some(settings.team_ct_color),
        _ => None,
    }
}

/// Colour for one player in the selected mode.
fn player_color(player: &Player, settings: &ChamsSettings, pass: ChamsPass) -> [u8; 3] {
    match settings.color_mode {
        ChamsColorMode::Player => player
            .player_color_index
            .and_then(|index| settings.player_colors.get(index as usize).copied())
            .or_else(|| team_color(player.team, settings))
            .unwrap_or(FALLBACK),
        ChamsColorMode::Team => team_color(player.team, settings).unwrap_or(FALLBACK),
        ChamsColorMode::Custom => settings.custom_color,
        ChamsColorMode::Visibility => match pass {
            ChamsPass::Visible => settings.visible_color,
            ChamsPass::Invisible => settings.invisible_color,
        },
    }
}

/// Whether a player should be coloured. The local player, dead players and
/// non-T/CT entities are skipped; `only_enemies` treats an unknown team
/// relation as an enemy (upstream uses `value_or(true)`).
fn should_color(player: &Player, only_enemies: bool) -> bool {
    !player.is_local
        && player.health > 0
        && (2..=3).contains(&player.team)
        && (!only_enemies || player.is_enemy != Some(false))
}

fn collect_targets(world: &Snapshot, settings: &ChamsSettings) -> Vec<ChamsTarget> {
    if !settings.enabled || !settings.players {
        return Vec::new();
    }

    let passes = [
        (settings.visible, ChamsPass::Visible, VISIBLE_ALPHA),
        (settings.invisible, ChamsPass::Invisible, INVISIBLE_ALPHA),
    ];
    let mut targets = Vec::new();
    for player in world
        .players
        .iter()
        .filter(|player| should_color(player, settings.only_enemies))
    {
        for (enabled, pass, alpha) in passes {
            if !enabled {
                continue;
            }
            let [r, g, b] = player_color(player, settings, pass);
            targets.push(ChamsTarget {
                entity: player.entity,
                team: player.team,
                color: ChamsColor { r, g, b, a: alpha },
                pass,
            });
        }
    }
    targets
}

/// Player chams. The runtime splits targets by [`ChamsPass`].
#[derive(Default)]
pub struct Chams;

impl Feature for Chams {
    fn name(&self) -> &'static str {
        "chams"
    }

    fn update(&mut self, config: &Config, world: &Snapshot, frame: &mut Frame) {
        frame.chams = collect_targets(world, &config.chams);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ChamsColorMode;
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
            spectators: Vec::new(),
            bomb: None,
            carried_c4: None,
            view_matrix: None,
            ..Default::default()
        }
    }

    fn config(settings: ChamsSettings) -> Config {
        Config {
            chams: settings,
            ..Config::default()
        }
    }

    #[test]
    fn hsb_matches_primary_colors() {
        assert_eq!(
            hsb_to_rgb(0.0, 1.0, 1.0, 255),
            ChamsColor {
                r: 255,
                g: 0,
                b: 0,
                a: 255
            }
        );
        assert_eq!(
            hsb_to_rgb(120.0 / 360.0, 1.0, 1.0, 255),
            ChamsColor {
                r: 0,
                g: 255,
                b: 0,
                a: 255
            }
        );
        assert_eq!(
            hsb_to_rgb(240.0 / 360.0, 1.0, 1.0, 255),
            ChamsColor {
                r: 0,
                g: 0,
                b: 255,
                a: 255
            }
        );
    }

    #[test]
    fn chams_is_disabled_by_default() {
        let mut frame = Frame::default();
        let world = world(vec![player(3, 100, false, Some(true))]);

        Chams.update(&Config::default(), &world, &mut frame);

        assert!(frame.chams.is_empty());
    }

    #[test]
    fn chams_skips_local_player_and_allies() {
        let world = world(vec![
            player(2, 100, true, Some(false)),
            player(2, 100, false, Some(false)),
            player(3, 100, false, Some(true)),
        ]);
        let cfg = config(ChamsSettings {
            enabled: true,
            only_enemies: true,
            ..ChamsSettings::default()
        });

        let mut frame = Frame::default();
        Chams.update(&cfg, &world, &mut frame);

        assert_eq!(frame.chams.len(), 1);
        let target = frame.chams[0];
        assert_eq!(target.team, 3);
        assert_eq!(target.entity, 0x1003);
        assert_eq!(target.pass, ChamsPass::Visible);

        frame.clear();
        let cfg = config(ChamsSettings {
            enabled: true,
            only_enemies: false,
            ..ChamsSettings::default()
        });
        Chams.update(&cfg, &world, &mut frame);
        assert_eq!(frame.chams.len(), 2);
    }

    #[test]
    fn team_mode_uses_team_colour() {
        let world = world(vec![player(3, 100, false, Some(true))]);
        let config = config(ChamsSettings {
            enabled: true,
            color_mode: ChamsColorMode::Team,
            team_ct_color: [1, 2, 3],
            ..ChamsSettings::default()
        });

        let mut frame = Frame::default();
        Chams.update(&config, &world, &mut frame);

        assert_eq!(
            frame.chams[0].color,
            ChamsColor {
                r: 1,
                g: 2,
                b: 3,
                a: VISIBLE_ALPHA
            }
        );
    }

    #[test]
    fn player_mode_uses_player_palette_with_team_fallback() {
        let mut colored = player(3, 100, false, Some(true));
        colored.player_color_index = Some(0);
        let world = world(vec![colored, player(3, 100, false, Some(true))]);
        let config = config(ChamsSettings {
            enabled: true,
            color_mode: ChamsColorMode::Player,
            player_colors: [[10, 20, 30], [0; 3], [0; 3], [0; 3], [0; 3]],
            team_ct_color: [40, 50, 60],
            ..ChamsSettings::default()
        });

        let mut frame = Frame::default();
        Chams.update(&config, &world, &mut frame);

        assert_eq!(frame.chams.len(), 2);
        assert_eq!(
            frame.chams[0].color,
            ChamsColor {
                r: 10,
                g: 20,
                b: 30,
                a: VISIBLE_ALPHA
            }
        );
        assert_eq!(
            frame.chams[1].color,
            ChamsColor {
                r: 40,
                g: 50,
                b: 60,
                a: VISIBLE_ALPHA
            }
        );
    }

    #[test]
    fn custom_mode_uses_one_colour_for_both_passes() {
        let world = world(vec![player(3, 100, false, Some(true))]);
        let config = config(ChamsSettings {
            enabled: true,
            visible: true,
            invisible: true,
            color_mode: ChamsColorMode::Custom,
            custom_color: [7, 8, 9],
            visible_color: [1, 2, 3],
            invisible_color: [4, 5, 6],
            ..ChamsSettings::default()
        });

        let mut frame = Frame::default();
        Chams.update(&config, &world, &mut frame);

        assert_eq!(frame.chams.len(), 2);
        assert_eq!(frame.chams[0].pass, ChamsPass::Visible);
        assert_eq!(
            frame.chams[0].color,
            ChamsColor {
                r: 7,
                g: 8,
                b: 9,
                a: VISIBLE_ALPHA
            }
        );
        assert_eq!(frame.chams[1].pass, ChamsPass::Invisible);
        assert_eq!(
            frame.chams[1].color,
            ChamsColor {
                r: 7,
                g: 8,
                b: 9,
                a: INVISIBLE_ALPHA
            }
        );
    }

    #[test]
    fn visibility_mode_has_a_colour_per_pass() {
        let world = world(vec![player(3, 100, false, Some(true))]);
        let config = config(ChamsSettings {
            enabled: true,
            visible: true,
            invisible: true,
            color_mode: ChamsColorMode::Visibility,
            custom_color: [7, 8, 9],
            visible_color: [1, 2, 3],
            invisible_color: [4, 5, 6],
            ..ChamsSettings::default()
        });

        let mut frame = Frame::default();
        Chams.update(&config, &world, &mut frame);

        assert_eq!(frame.chams.len(), 2);
        assert_eq!(frame.chams[0].pass, ChamsPass::Visible);
        assert_eq!(
            frame.chams[0].color,
            ChamsColor {
                r: 1,
                g: 2,
                b: 3,
                a: VISIBLE_ALPHA
            }
        );
        assert_eq!(frame.chams[1].pass, ChamsPass::Invisible);
        assert_eq!(
            frame.chams[1].color,
            ChamsColor {
                r: 4,
                g: 5,
                b: 6,
                a: INVISIBLE_ALPHA
            }
        );
    }

    #[test]
    fn passes_can_be_disabled_independently() {
        let world = world(vec![player(3, 100, false, Some(true))]);
        let visible_only = config(ChamsSettings {
            enabled: true,
            visible: true,
            invisible: false,
            ..ChamsSettings::default()
        });
        let invisible_only = config(ChamsSettings {
            enabled: true,
            visible: false,
            invisible: true,
            ..ChamsSettings::default()
        });

        let mut frame = Frame::default();
        Chams.update(&visible_only, &world, &mut frame);
        assert_eq!(frame.chams.len(), 1);
        assert_eq!(frame.chams[0].pass, ChamsPass::Visible);

        frame.clear();
        Chams.update(&invisible_only, &world, &mut frame);
        assert_eq!(frame.chams.len(), 1);
        assert_eq!(frame.chams[0].pass, ChamsPass::Invisible);
    }
}
