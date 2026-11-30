//! Config storage.
//!
//! The C++ project used a generated binary-ish text schema tied to Panorama
//! widgets. Since the UI is gone, settings are a small flat key/value file:
//!
//! ```text
//! # Osiris configuration
//! bomb_timer.enabled = true
//! bomb_timer.show_defuse_countdown = true
//! ```
//!
//! Unknown keys are ignored (and reported once) so an old config keeps
//! working. Saving is atomic: write `*.new`, then rename over the target.

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Player glow color selection, ported from `PlayerModelGlowColorType` and
/// `PlayerOutlineGlowColorType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlowColorMode {
    /// Player's own color, falling back to the team color. The CS2 player
    /// color index is not read yet, so this currently equals [`Self::TeamColor`].
    PlayerOrTeamColor,
    TeamColor,
    HealthBased,
    EnemyAlly,
}

impl GlowColorMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PlayerOrTeamColor => "player_or_team",
            Self::TeamColor => "team",
            Self::HealthBased => "health",
            Self::EnemyAlly => "enemy_ally",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "player_or_team" | "player" | "player_or_team_color" => Some(Self::PlayerOrTeamColor),
            "team" | "team_color" => Some(Self::TeamColor),
            "health" | "health_based" => Some(Self::HealthBased),
            "enemy_ally" | "enemy" | "enemyally" => Some(Self::EnemyAlly),
            _ => None,
        }
    }
}

impl Default for GlowColorMode {
    fn default() -> Self {
        Self::PlayerOrTeamColor
    }
}

/// Settings shared by model glow and outline glow. Hues are in degrees
/// (`0..=359`), matching the upstream `HueInteger` config variables.
#[derive(Clone, Debug, PartialEq)]
pub struct GlowSettings {
    pub enabled: bool,
    pub players: bool,
    pub only_enemies: bool,
    pub color_mode: GlowColorMode,
    pub player_blue_hue: u16,
    pub player_green_hue: u16,
    pub player_yellow_hue: u16,
    pub player_orange_hue: u16,
    pub player_purple_hue: u16,
    pub team_t_hue: u16,
    pub team_ct_hue: u16,
    pub low_health_hue: u16,
    pub high_health_hue: u16,
    pub ally_hue: u16,
    pub enemy_hue: u16,
}

impl Default for GlowSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            players: true,
            only_enemies: true,
            color_mode: GlowColorMode::PlayerOrTeamColor,
            player_blue_hue: 215,
            player_green_hue: 125,
            player_yellow_hue: 53,
            player_orange_hue: 15,
            player_purple_hue: 265,
            team_t_hue: 35,
            team_ct_hue: 220,
            low_health_hue: 0,
            high_health_hue: 120,
            ally_hue: 120,
            enemy_hue: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub bomb_timer_enabled: bool,
    pub bomb_timer_show_defuse_countdown: bool,
    pub bomb_plant_alert_enabled: bool,
    pub esp_enabled: bool,
    /// Viewport used by the ESP until the future overlay supplies the real
    /// ImGui display size.
    pub screen_width: u32,
    pub screen_height: u32,
    pub model_glow: GlowSettings,
    pub outline_glow: GlowSettings,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bomb_timer_enabled: false,
            bomb_timer_show_defuse_countdown: true,
            bomb_plant_alert_enabled: false,
            esp_enabled: false,
            screen_width: 1920,
            screen_height: 1080,
            model_glow: GlowSettings::default(),
            outline_glow: GlowSettings::default(),
        }
    }
}

impl Config {
    pub fn serialize(&self) -> String {
        use std::fmt::Write as _;

        let mut output = String::new();
        let _ = writeln!(output, "# Osiris configuration");
        let _ = writeln!(
            output,
            "# Generated automatically; edit and save to reload at runtime."
        );
        let _ = writeln!(output, "bomb_timer.enabled = {}", self.bomb_timer_enabled);
        let _ = writeln!(
            output,
            "bomb_timer.show_defuse_countdown = {}",
            self.bomb_timer_show_defuse_countdown
        );
        let _ = writeln!(
            output,
            "bomb_plant_alert.enabled = {}",
            self.bomb_plant_alert_enabled
        );
        let _ = writeln!(output, "esp.enabled = {}", self.esp_enabled);
        let _ = writeln!(output, "esp.screen_width = {}", self.screen_width);
        let _ = writeln!(output, "esp.screen_height = {}", self.screen_height);

        for (prefix, glow) in [("model", &self.model_glow), ("outline", &self.outline_glow)] {
            let _ = writeln!(output, "glow.{prefix}.enabled = {}", glow.enabled);
            let _ = writeln!(output, "glow.{prefix}.players = {}", glow.players);
            let _ = writeln!(output, "glow.{prefix}.only_enemies = {}", glow.only_enemies);
            let _ = writeln!(
                output,
                "glow.{prefix}.player_color_mode = {}",
                glow.color_mode.as_str()
            );
            let _ = writeln!(
                output,
                "glow.{prefix}.player_blue_hue = {}",
                glow.player_blue_hue
            );
            let _ = writeln!(
                output,
                "glow.{prefix}.player_green_hue = {}",
                glow.player_green_hue
            );
            let _ = writeln!(
                output,
                "glow.{prefix}.player_yellow_hue = {}",
                glow.player_yellow_hue
            );
            let _ = writeln!(
                output,
                "glow.{prefix}.player_orange_hue = {}",
                glow.player_orange_hue
            );
            let _ = writeln!(
                output,
                "glow.{prefix}.player_purple_hue = {}",
                glow.player_purple_hue
            );
            let _ = writeln!(output, "glow.{prefix}.team_t_hue = {}", glow.team_t_hue);
            let _ = writeln!(output, "glow.{prefix}.team_ct_hue = {}", glow.team_ct_hue);
            let _ = writeln!(
                output,
                "glow.{prefix}.low_health_hue = {}",
                glow.low_health_hue
            );
            let _ = writeln!(
                output,
                "glow.{prefix}.high_health_hue = {}",
                glow.high_health_hue
            );
            let _ = writeln!(output, "glow.{prefix}.ally_hue = {}", glow.ally_hue);
            let _ = writeln!(output, "glow.{prefix}.enemy_hue = {}", glow.enemy_hue);
        }

        output
    }

    /// Parses a config, returning the config and unknown keys.
    pub fn parse(text: &str) -> (Self, Vec<String>) {
        let mut config = Self::default();
        let mut unknown = Vec::new();

        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                unknown.push(line.to_owned());
                continue;
            };
            let key = key.trim();
            let value = value.trim();

            if let Some(name) = key.strip_prefix("glow.model.") {
                if !parse_glow_setting(name, value, &mut config.model_glow) {
                    unknown.push(key.to_owned());
                }
                continue;
            }
            if let Some(name) = key.strip_prefix("glow.outline.") {
                if !parse_glow_setting(name, value, &mut config.outline_glow) {
                    unknown.push(key.to_owned());
                }
                continue;
            }

            match key {
                "bomb_timer.enabled" => config.bomb_timer_enabled = parse_bool(value),
                "bomb_timer.show_defuse_countdown" => {
                    config.bomb_timer_show_defuse_countdown = parse_bool(value)
                }
                "bomb_plant_alert.enabled" => config.bomb_plant_alert_enabled = parse_bool(value),
                "esp.enabled" => config.esp_enabled = parse_bool(value),
                "esp.screen_width" => {
                    if let Ok(width) = value.parse::<u32>() {
                        config.screen_width = width.max(1);
                    }
                }
                "esp.screen_height" => {
                    if let Ok(height) = value.parse::<u32>() {
                        config.screen_height = height.max(1);
                    }
                }
                _ => unknown.push(key.to_owned()),
            }
        }

        (config, unknown)
    }

    pub fn load(path: &Path) -> Result<(Self, Vec<String>), ConfigError> {
        let text = std::fs::read_to_string(path).map_err(ConfigError::Io)?;
        Ok(Self::parse(&text))
    }

    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(ConfigError::Io)?;
        }

        let temporary = path.with_extension("new");
        std::fs::write(&temporary, self.serialize()).map_err(ConfigError::Io)?;
        std::fs::rename(&temporary, path).map_err(ConfigError::Io)
    }
}

fn parse_glow_setting(name: &str, value: &str, settings: &mut GlowSettings) -> bool {
    match name {
        "enabled" => settings.enabled = parse_bool(value),
        "players" => settings.players = parse_bool(value),
        "only_enemies" => settings.only_enemies = parse_bool(value),
        "player_color_mode" => {
            if let Some(mode) = GlowColorMode::parse(value) {
                settings.color_mode = mode;
            }
        }
        "player_blue_hue" => settings.player_blue_hue = parse_hue(value, settings.player_blue_hue),
        "player_green_hue" => {
            settings.player_green_hue = parse_hue(value, settings.player_green_hue)
        }
        "player_yellow_hue" => {
            settings.player_yellow_hue = parse_hue(value, settings.player_yellow_hue)
        }
        "player_orange_hue" => {
            settings.player_orange_hue = parse_hue(value, settings.player_orange_hue)
        }
        "player_purple_hue" => {
            settings.player_purple_hue = parse_hue(value, settings.player_purple_hue)
        }
        "team_t_hue" => settings.team_t_hue = parse_hue(value, settings.team_t_hue),
        "team_ct_hue" => settings.team_ct_hue = parse_hue(value, settings.team_ct_hue),
        "low_health_hue" => settings.low_health_hue = parse_hue(value, settings.low_health_hue),
        "high_health_hue" => settings.high_health_hue = parse_hue(value, settings.high_health_hue),
        "ally_hue" => settings.ally_hue = parse_hue(value, settings.ally_hue),
        "enemy_hue" => settings.enemy_hue = parse_hue(value, settings.enemy_hue),
        _ => return false,
    }
    true
}

fn parse_hue(value: &str, fallback: u16) -> u16 {
    value
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|hue| *hue <= 359)
        .unwrap_or(fallback)
}

fn parse_bool(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

#[derive(Debug)]
pub enum ConfigError {
    Io(std::io::Error),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Io(error) => write!(f, "config io error: {error}"),
        }
    }
}

impl std::error::Error for ConfigError {}

/// Keeps the config in memory and reloads it when the file's mtime changes.
pub struct ConfigStore {
    path: Option<PathBuf>,
    config: Config,
    modified: Option<SystemTime>,
}

impl ConfigStore {
    /// Loads `path`, or writes a default file when it does not exist yet.
    pub fn open(path: Option<PathBuf>) -> Self {
        let Some(path) = path else {
            crate::logging::warn("no home directory found; using in-memory config");
            return Self {
                path: None,
                config: Config::default(),
                modified: None,
            };
        };

        let (config, modified) = match Config::load(&path) {
            Ok((config, unknown)) => {
                if !unknown.is_empty() {
                    crate::logging::warn(format!(
                        "ignoring unknown config keys: {}",
                        unknown.join(", ")
                    ));
                }
                (config, mtime(&path))
            }
            Err(error) => {
                crate::logging::warn(format!("{error}; writing defaults"));
                let config = Config::default();
                match config.save(&path) {
                    Ok(()) => crate::logging::info(format!("created {}", path.display())),
                    Err(error) => {
                        crate::logging::warn(format!("cannot write {}: {error}", path.display()))
                    }
                }
                (config, mtime(&path))
            }
        };

        Self {
            path: Some(path),
            config,
            modified,
        }
    }

    pub fn get(&self) -> Config {
        self.config.clone()
    }

    /// Applies a config from the menu and writes it to disk atomically.
    pub fn replace(&mut self, config: Config) {
        if self.config == config {
            return;
        }
        self.config = config;
        if let Some(path) = &self.path {
            match self.config.save(path) {
                Ok(()) => {
                    self.modified = mtime(path);
                    crate::logging::info("menu settings saved");
                }
                Err(error) => {
                    crate::logging::warn(format!("cannot save menu settings: {error}"));
                }
            }
        }
    }

    /// Reloads if the file was changed on disk. Returns true when reloaded.
    pub fn reload_if_changed(&mut self) -> bool {
        let Some(path) = &self.path else {
            return false;
        };
        let current = mtime(path);
        if current.is_none() || current == self.modified {
            return false;
        }

        match Config::load(path) {
            Ok((config, unknown)) => {
                if !unknown.is_empty() {
                    crate::logging::warn(format!(
                        "ignoring unknown config keys: {}",
                        unknown.join(", ")
                    ));
                }
                self.config = config;
                self.modified = current;
                crate::logging::info("config reloaded");
                true
            }
            Err(error) => {
                crate::logging::warn(format!("config reload failed: {error}"));
                false
            }
        }
    }
}

fn mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path)
        .ok()
        .and_then(|meta| meta.modified().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips() {
        let config = Config {
            bomb_timer_enabled: true,
            bomb_timer_show_defuse_countdown: false,
            bomb_plant_alert_enabled: true,
            esp_enabled: true,
            screen_width: 2560,
            screen_height: 1440,
            model_glow: GlowSettings {
                enabled: true,
                only_enemies: false,
                color_mode: GlowColorMode::HealthBased,
                player_blue_hue: 200,
                player_green_hue: 130,
                player_yellow_hue: 55,
                player_orange_hue: 12,
                player_purple_hue: 260,
                ..GlowSettings::default()
            },
            outline_glow: GlowSettings {
                enabled: true,
                ..GlowSettings::default()
            },
        };

        let (parsed, unknown) = Config::parse(&config.serialize());
        assert!(unknown.is_empty());
        assert_eq!(parsed, config);
    }

    #[test]
    fn ignores_comments_and_unknown_keys() {
        let text = "# hi\n\n; also a comment\nbomb_timer.enabled = yes\nnope = 1\n";
        let (config, unknown) = Config::parse(text);
        assert!(config.bomb_timer_enabled);
        assert_eq!(unknown, vec!["nope".to_owned()]);
        assert!(!config.esp_enabled);
    }

    #[test]
    fn parses_glow_settings_and_clamps_hues() {
        let text = "glow.model.enabled = true\n\
                    glow.model.players = false\n\
                    glow.model.player_color_mode = health\n\
                    glow.model.player_blue_hue = 999\n\
                    glow.model.team_t_hue = 999\n\
                    glow.outline.only_enemies = no\n\
                    glow.outline.player_purple_hue = 42\n\
                    glow.outline.enemy_hue = 42\n";
        let (config, unknown) = Config::parse(text);

        assert!(unknown.is_empty());
        assert!(config.model_glow.enabled);
        assert!(!config.model_glow.players);
        assert_eq!(config.model_glow.color_mode, GlowColorMode::HealthBased);
        // Out-of-range hue keeps the previous value.
        assert_eq!(config.model_glow.player_blue_hue, 215);
        assert_eq!(config.model_glow.team_t_hue, 35);
        assert!(!config.outline_glow.only_enemies);
        assert_eq!(config.outline_glow.player_purple_hue, 42);
        assert_eq!(config.outline_glow.enemy_hue, 42);
        assert!(!config.outline_glow.enabled);
    }

    #[test]
    fn glow_color_mode_names_roundtrip() {
        for mode in [
            GlowColorMode::PlayerOrTeamColor,
            GlowColorMode::TeamColor,
            GlowColorMode::HealthBased,
            GlowColorMode::EnemyAlly,
        ] {
            assert_eq!(GlowColorMode::parse(mode.as_str()), Some(mode));
        }
        assert_eq!(GlowColorMode::parse("bogus"), None);
    }

    #[test]
    fn saves_atomically_to_disk() {
        let mut path = std::env::temp_dir();
        path.push(format!(
            "osiris-config-test-{}-{}.cfg",
            std::process::id(),
            mtime_key()
        ));

        let config = Config {
            esp_enabled: true,
            screen_width: 800,
            ..Config::default()
        };
        config.save(&path).unwrap();
        let (loaded, _) = Config::load(&path).unwrap();
        assert_eq!(loaded, config);
        assert!(!path.with_extension("new").exists());

        let _ = std::fs::remove_file(path);
    }

    fn mtime_key() -> u128 {
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0)
    }
}
