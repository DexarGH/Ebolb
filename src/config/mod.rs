//! Config storage.
//!
//! The C++ project used a generated binary-ish text schema tied to Panorama
//! widgets. Since the UI is gone, settings are a small flat key/value file:
//!
//! ```text
//! # ebolb configuration
//! bomb_timer.enabled = true
//! bomb_timer.show_defuse_countdown = true
//! ```
//!
//! Unknown keys are ignored (and reported once) so an old config keeps
//! working. Saving is atomic: write `*.new`, then rename over the target.

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Menu language.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UiLanguage {
    #[default]
    English,
    Russian,
}

impl UiLanguage {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Russian => "ru",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "en" | "english" | "eng" => Some(Self::English),
            "ru" | "russian" | "rus" => Some(Self::Russian),
            _ => None,
        }
    }
}

/// Chams colour selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChamsColorMode {
    /// The player's own competitive colour, falling back to the team colour.
    #[default]
    Player,
    /// Team colour only.
    Team,
    /// One custom colour for both passes.
    Custom,
    /// Separate colours for the visible model and the through-wall outline.
    Visibility,
}

impl ChamsColorMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Player => "player",
            Self::Team => "team",
            Self::Custom => "custom",
            Self::Visibility => "visibility",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "player" | "player_color" | "player_or_team" | "player_or_team_color" => {
                Some(Self::Player)
            }
            "team" | "team_color" => Some(Self::Team),
            "visibility" | "visible" | "visible_invisible" => Some(Self::Visibility),
            "custom" | "color" | "colour" => Some(Self::Custom),
            _ => None,
        }
    }
}

/// Chams material style.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChamsStyle {
    #[default]
    Flat,
    Metallic,
    Glow,
    Texture,
    /// Wireframe models visible through walls, in the spirit of the old
    /// `r_drawothermodels 2` command.
    OtherModels,
}

impl ChamsStyle {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Flat => "flat",
            Self::Metallic => "metallic",
            Self::Glow => "glow",
            Self::Texture => "texture",
            Self::OtherModels => "othermodels",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "flat" | "float" => Some(Self::Flat),
            "metallic" | "metalic" | "metal" => Some(Self::Metallic),
            "glow" | "glowing" => Some(Self::Glow),
            "texture" | "textured" | "glass" => Some(Self::Texture),
            "othermodels" | "other_models" | "r_drawothermodels" | "drawothermodels"
            | "wireframe" => Some(Self::OtherModels),
            _ => None,
        }
    }
}

/// Settings shared by the visible (model) and invisible (outline) chams passes.
#[derive(Clone, Debug, PartialEq)]
pub struct ChamsSettings {
    pub enabled: bool,
    pub players: bool,
    pub only_enemies: bool,
    /// Tint the model only where the player is actually visible.
    pub visible: bool,
    /// Draw the through-wall pass.
    pub invisible: bool,
    pub style: ChamsStyle,
    pub color_mode: ChamsColorMode,
    /// Competitive player-colour palette (`0..5`).
    pub player_colors: [[u8; 3]; 5],
    pub team_t_color: [u8; 3],
    pub team_ct_color: [u8; 3],
    /// Used in [`ChamsColorMode::Custom`] for both passes.
    pub custom_color: [u8; 3],
    /// Used in [`ChamsColorMode::Visibility`] for the visible model.
    pub visible_color: [u8; 3],
    /// Used in [`ChamsColorMode::Visibility`] for the through-wall outline.
    pub invisible_color: [u8; 3],
}

impl Default for ChamsSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            players: true,
            only_enemies: true,
            visible: true,
            invisible: false,
            style: ChamsStyle::Flat,
            color_mode: ChamsColorMode::Player,
            player_colors: [
                [64, 156, 255],
                [64, 220, 64],
                [255, 220, 64],
                [255, 145, 64],
                [180, 100, 255],
            ],
            team_t_color: [255, 165, 0],
            team_ct_color: [90, 170, 255],
            custom_color: [255, 80, 80],
            visible_color: [80, 255, 120],
            invisible_color: [80, 255, 120],
        }
    }
}

/// Night mode: world HSV material tint, exposure and skybox.
#[derive(Clone, Debug, PartialEq)]
pub struct NightModeSettings {
    pub enabled: bool,
    /// World wall colour as HSV (`hue` wraps, `saturation`/`value` in `0..1`).
    pub walls_hsv: [f32; 3],
    /// `0` leaves the original textures, `1` applies the full HSV colour.
    pub overlay_transparency: f32,
    /// Exposure multiplier applied on top of the night-mode EV trim.
    pub exposure: f32,
    /// Map id whose `.vmat` sky material is loaded from the game VPKs.
    pub skybox_map: String,
    /// Sky tint.
    pub skybox_tint: [f32; 3],
}

impl Default for NightModeSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            walls_hsv: rgb_to_hsv([0.55, 0.65, 0.9]),
            overlay_transparency: 1.0,
            exposure: 1.0,
            skybox_map: String::new(),
            skybox_tint: [0.1, 0.16, 0.32],
        }
    }
}

impl NightModeSettings {
    fn parse(&mut self, name: &str, value: &str) -> bool {
        match name {
            "enabled" => self.enabled = parse_bool(value),
            "walls_hsv" => {
                if let Some(hsv) = parse_hsv(value) {
                    self.walls_hsv = hsv;
                }
            }
            "walls_hsv_h" => {
                let hue = parse_f32(value, self.walls_hsv[0]);
                let hue = if hue > 1.0 && hue <= 360.0 {
                    hue / 360.0
                } else {
                    hue
                };
                self.walls_hsv[0] = hue.rem_euclid(1.0);
            }
            "walls_hsv_s" => {
                self.walls_hsv[1] = parse_f32(value, self.walls_hsv[1]).clamp(0.0, 1.0)
            }
            "walls_hsv_v" => {
                self.walls_hsv[2] = parse_f32(value, self.walls_hsv[2]).clamp(0.0, 1.0)
            }
            "overlay_transparency" => {
                self.overlay_transparency =
                    parse_f32(value, self.overlay_transparency).clamp(0.0, 1.0)
            }
            "exposure" => {
                self.exposure = parse_f32(value, self.exposure).clamp(0.05, 8.0);
            }
            "skybox_map" => self.skybox_map = value.trim().to_owned(),
            "skybox_tint" | "skybox_color" => {
                if let Some(color) = parse_color(value) {
                    self.skybox_tint = color;
                }
            }
            "skybox_preset" => {
                self.skybox_tint = sky_preset_color(value).unwrap_or(self.skybox_tint);
            }
            // Legacy RGB wall colour: convert so old configs keep their look.
            "walls_color" => {
                if let Some(color) = parse_color(value) {
                    self.walls_hsv = rgb_to_hsv(color);
                }
            }
            "walls_color_r" => {
                let mut rgb = hsv_to_rgb(self.walls_hsv);
                rgb[0] = parse_f32(value, rgb[0]).clamp(0.0, 1.0);
                self.walls_hsv = rgb_to_hsv(rgb);
            }
            "walls_color_g" => {
                let mut rgb = hsv_to_rgb(self.walls_hsv);
                rgb[1] = parse_f32(value, rgb[1]).clamp(0.0, 1.0);
                self.walls_hsv = rgb_to_hsv(rgb);
            }
            "walls_color_b" => {
                let mut rgb = hsv_to_rgb(self.walls_hsv);
                rgb[2] = parse_f32(value, rgb[2]).clamp(0.0, 1.0);
                self.walls_hsv = rgb_to_hsv(rgb);
            }
            // Removed settings. Old configs still load.
            "light_color"
            | "light_color_r"
            | "light_color_g"
            | "light_color_b"
            | "ambient_color"
            | "ambient_color_r"
            | "ambient_color_g"
            | "ambient_color_b"
            | "sunlight_mode"
            | "skybox_material"
            | "clouds_color"
            | "fog_enabled"
            | "fog_density"
            | "fog_color"
            | "dof_enabled"
            | "depth_of_field_enabled"
            | "weather"
            | "fullbright"
            | "walls_enabled"
            | "walls_brightness"
            | "ambient_enabled"
            | "ambient_intensity"
            | "skybox_enabled"
            | "skybox_3d_enabled"
            | "bloom_enabled"
            | "bloom_intensity"
            | "brightness"
            | "compensation"
            | "post_processing"
            | "tonemap_controller"
            | "lightning_enabled"
            | "lightning_intensity"
            | "colorize_impacts"
            | "colorize_impacts_color"
            | "colorize_explosion"
            | "colorize_explosion_color"
            | "colorize_fire"
            | "colorize_fire_color"
            | "colorize_smoke"
            | "colorize_smoke_color"
            | "sky"
            | "lights"
            | "world_light"
            | "light_intensity" => {
                let _ = value;
            }
            _ => return false,
        }
        true
    }

    fn serialize_into(&self, output: &mut String) {
        use std::fmt::Write as _;
        let _ = writeln!(output, "night_mode.enabled = {}", self.enabled);
        let _ = writeln!(
            output,
            "night_mode.walls_hsv = {}",
            format_color(self.walls_hsv)
        );
        let _ = writeln!(
            output,
            "night_mode.overlay_transparency = {}",
            self.overlay_transparency
        );
        let _ = writeln!(output, "night_mode.exposure = {}", self.exposure);
        if !self.skybox_map.is_empty() {
            let _ = writeln!(output, "night_mode.skybox_map = {}", self.skybox_map);
        }
        let _ = writeln!(
            output,
            "night_mode.skybox_tint = {}",
            format_color(self.skybox_tint)
        );
    }
}

/// Parses three HSV floats (hue may be `0..1` or `0..360` degrees).
fn parse_hsv(value: &str) -> Option<[f32; 3]> {
    let parts: Vec<&str> = value
        .split([',', ' ', '\t'])
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() != 3 {
        return None;
    }
    let hue = parse_f32(parts[0], f32::NAN);
    if !hue.is_finite() {
        return None;
    }
    let hue = if hue > 1.0 && hue <= 360.0 {
        hue / 360.0
    } else {
        hue
    };
    Some([
        hue.rem_euclid(1.0),
        parse_f32(parts[1], 0.0).clamp(0.0, 1.0),
        parse_f32(parts[2], 0.0).clamp(0.0, 1.0),
    ])
}

/// Converts RGB (`0..1` per channel) to HSV (`hue` in `0..1`).
pub fn rgb_to_hsv(rgb: [f32; 3]) -> [f32; 3] {
    let r = rgb[0].clamp(0.0, 1.0);
    let g = rgb[1].clamp(0.0, 1.0);
    let b = rgb[2].clamp(0.0, 1.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let hue = if delta <= f32::EPSILON {
        0.0
    } else if max == r {
        ((g - b) / delta).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / delta + 2.0) / 6.0
    } else {
        ((r - g) / delta + 4.0) / 6.0
    };
    let saturation = if max <= f32::EPSILON { 0.0 } else { delta / max };
    [hue.rem_euclid(1.0), saturation.clamp(0.0, 1.0), max]
}

/// Converts HSV (`hue` wraps, `saturation`/`value` in `0..1`) to RGB.
pub fn hsv_to_rgb(hsv: [f32; 3]) -> [f32; 3] {
    let h = hsv[0].rem_euclid(1.0) * 6.0;
    let s = hsv[1].clamp(0.0, 1.0);
    let v = hsv[2].clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r + m, g + m, b + m]
}

fn sky_preset_color(name: &str) -> Option<[f32; 3]> {
    match name.trim().to_ascii_lowercase().as_str() {
        "night" => Some([0.16, 0.25, 0.48]),
        "deep_night" | "deep-night" | "deepnight" => Some([0.07, 0.11, 0.24]),
        "dusk" => Some([0.48, 0.33, 0.36]),
        "dawn" => Some([0.61, 0.47, 0.38]),
        "default" | "day" => Some([1.0, 1.0, 1.0]),
        _ => None,
    }
}

/// Impact/effect recolouring. Kept separate from night mode because it is a
/// different visual feature and stays active with night mode off.
#[derive(Clone, Debug, PartialEq)]
pub struct ImpactChangerSettings {
    pub enabled: bool,
    pub shots: bool,
    pub shots_color: [f32; 3],
    pub explosion: bool,
    pub explosion_color: [f32; 3],
    pub fire: bool,
    pub fire_color: [f32; 3],
    pub smoke: bool,
    pub smoke_color: [f32; 3],
}

impl Default for ImpactChangerSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            shots: false,
            shots_color: [0.6, 0.2, 1.0],
            explosion: false,
            explosion_color: [0.2, 0.8, 1.0],
            fire: false,
            fire_color: [0.2, 1.0, 0.8],
            smoke: false,
            smoke_color: [0.6, 0.2, 1.0],
        }
    }
}

impl ImpactChangerSettings {
    fn parse(&mut self, name: &str, value: &str) -> bool {
        match name {
            "enabled" => self.enabled = parse_bool(value),
            "shots" | "impact" => self.shots = parse_bool(value),
            "shots_color" | "impact_color" => {
                if let Some(color) = parse_color(value) {
                    self.shots_color = color;
                }
            }
            "explosion" => self.explosion = parse_bool(value),
            "explosion_color" => {
                if let Some(color) = parse_color(value) {
                    self.explosion_color = color;
                }
            }
            "fire" => self.fire = parse_bool(value),
            "fire_color" => {
                if let Some(color) = parse_color(value) {
                    self.fire_color = color;
                }
            }
            "smoke" => self.smoke = parse_bool(value),
            "smoke_color" => {
                if let Some(color) = parse_color(value) {
                    self.smoke_color = color;
                }
            }
            _ => return false,
        }
        true
    }

    fn serialize_into(&self, output: &mut String) {
        use std::fmt::Write as _;
        let _ = writeln!(output, "impact_changer.enabled = {}", self.enabled);
        let _ = writeln!(output, "impact_changer.shots = {}", self.shots);
        let _ = writeln!(
            output,
            "impact_changer.shots_color = {}",
            format_color(self.shots_color)
        );
        let _ = writeln!(output, "impact_changer.explosion = {}", self.explosion);
        let _ = writeln!(
            output,
            "impact_changer.explosion_color = {}",
            format_color(self.explosion_color)
        );
        let _ = writeln!(output, "impact_changer.fire = {}", self.fire);
        let _ = writeln!(
            output,
            "impact_changer.fire_color = {}",
            format_color(self.fire_color)
        );
        let _ = writeln!(output, "impact_changer.smoke = {}", self.smoke);
        let _ = writeln!(
            output,
            "impact_changer.smoke_color = {}",
            format_color(self.smoke_color)
        );
    }
}

/// Parses a night-mode colour: either `#rrggbb`, `rrggbb`, or three
/// comma/space separated floats in `0.0..=1.0`.
fn parse_color(value: &str) -> Option<[f32; 3]> {
    if let Some(hex) = parse_hex_color(value) {
        return Some([
            f32::from(hex[0]) / 255.0,
            f32::from(hex[1]) / 255.0,
            f32::from(hex[2]) / 255.0,
        ]);
    }
    let parts: Vec<&str> = value
        .split([',', ' ', '\t'])
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() != 3 {
        return None;
    }
    let mut color = [0.0f32; 3];
    for (channel, part) in color.iter_mut().zip(parts) {
        *channel = parse_f32(part, 0.0).clamp(0.0, 1.0);
    }
    Some(color)
}

fn format_color(color: [f32; 3]) -> String {
    format!("{},{},{}", color[0], color[1], color[2])
}

/// World lighting dumper (`world_dump.*`).
///
/// Pressing `bind` in game writes a full snapshot of every lighting entity to
/// `$HOME/ebolb/dumps/`, so a map that already ships a reference night
/// lighting can be diffed against a day map field by field.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldDumpSettings {
    pub enabled: bool,
    pub bind: AimHotkey,
}

impl Default for WorldDumpSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            // SDL scancode 66 is F9.
            bind: AimHotkey::Key(66),
        }
    }
}

impl WorldDumpSettings {
    fn parse(&mut self, name: &str, value: &str) -> bool {
        match name {
            "enabled" => self.enabled = parse_bool(value),
            "bind" => {
                if let Some(hotkey) = AimHotkey::parse(value) {
                    self.bind = hotkey;
                }
            }
            _ => return false,
        }
        true
    }

    fn serialize_into(&self, output: &mut String) {
        use std::fmt::Write as _;
        let _ = writeln!(output, "world_dump.enabled = {}", self.enabled);
        let _ = writeln!(output, "world_dump.bind = {}", self.bind.as_string());
    }
}

/// How the aimbot picks between multiple valid bones/targets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AimTargetingMode {
    #[default]
    Fov,
    Distance,
}

impl AimTargetingMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fov => "fov",
            Self::Distance => "distance",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "fov" | "angle" | "crosshair" => Some(Self::Fov),
            "distance" | "dist" => Some(Self::Distance),
            _ => None,
        }
    }
}

/// Bone names accepted in `aimbot.bones`, with their CS2 skeleton indices
/// (same table as deadlocked's `shared::Bones`).
pub const AIM_BONES: &[(&str, u8)] = &[
    ("hip", 1),
    ("spine1", 2),
    ("spine2", 3),
    ("spine3", 4),
    ("spine4", 5),
    ("neck", 6),
    ("head", 7),
    ("left_shoulder", 9),
    ("left_elbow", 10),
    ("left_hand", 11),
    ("right_shoulder", 13),
    ("right_elbow", 14),
    ("right_hand", 15),
    ("left_hip", 17),
    ("left_knee", 18),
    ("left_foot", 19),
    ("right_hip", 20),
    ("right_knee", 21),
    ("right_foot", 22),
];

/// How the aim hotkey behaves, matching deadlocked's `KeyMode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AimKeyMode {
    #[default]
    Hold,
    Toggle,
}

impl AimKeyMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hold => "hold",
            Self::Toggle => "toggle",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "hold" => Some(Self::Hold),
            "toggle" => Some(Self::Toggle),
            _ => None,
        }
    }
}

/// Optional hotkey. `None` means the master switch alone enables the aimbot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AimHotkey {
    #[default]
    None,
    Mouse1,
    Mouse2,
    Mouse3,
    Mouse4,
    Mouse5,
    Key(u16),
}

impl AimHotkey {
    pub const fn is_none(self) -> bool {
        matches!(self, Self::None)
    }

    pub const fn mouse_button(self) -> Option<u8> {
        // SDL numbers buttons left, middle, right, X1, X2.
        match self {
            Self::Mouse1 => Some(1),
            Self::Mouse2 => Some(3),
            Self::Mouse3 => Some(2),
            Self::Mouse4 => Some(4),
            Self::Mouse5 => Some(5),
            _ => None,
        }
    }

    pub const fn scancode(self) -> Option<u16> {
        match self {
            Self::Key(code) => Some(code),
            _ => None,
        }
    }

    pub fn as_string(self) -> String {
        match self {
            Self::None => "none".to_owned(),
            Self::Mouse1 => "mouse1".to_owned(),
            Self::Mouse2 => "mouse2".to_owned(),
            Self::Mouse3 => "mouse3".to_owned(),
            Self::Mouse4 => "mouse4".to_owned(),
            Self::Mouse5 => "mouse5".to_owned(),
            Self::Key(code) => format!("key:{code}"),
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim().to_ascii_lowercase();
        match value.as_str() {
            "none" | "always" | "off" => Some(Self::None),
            "mouse1" | "left" => Some(Self::Mouse1),
            "mouse2" | "right" => Some(Self::Mouse2),
            "mouse3" | "middle" => Some(Self::Mouse3),
            "mouse4" | "x1" => Some(Self::Mouse4),
            "mouse5" | "x2" => Some(Self::Mouse5),
            "alt" | "lalt" => Some(Self::Key(226)),
            "ctrl" | "lctrl" => Some(Self::Key(224)),
            "shift" | "lshift" => Some(Self::Key(225)),
            "space" => Some(Self::Key(44)),
            "tab" => Some(Self::Key(43)),
            "capslock" => Some(Self::Key(57)),
            _ => value
                .strip_prefix("key:")
                .and_then(|code| code.parse::<u16>().ok())
                .map(Self::Key),
        }
    }

    /// Human-readable name for the menu's bind button.
    pub fn label(self) -> String {
        match self {
            Self::None => "None".to_owned(),
            Self::Mouse1 => "Mouse 1".to_owned(),
            Self::Mouse2 => "Mouse 2".to_owned(),
            Self::Mouse3 => "Mouse 3".to_owned(),
            Self::Mouse4 => "Mouse 4".to_owned(),
            Self::Mouse5 => "Mouse 5".to_owned(),
            Self::Key(code) => key_label(code),
        }
    }
}

fn key_label(code: u16) -> String {
    let name = match code {
        4..=29 => Some(char::from(b'A' + (code - 4) as u8).to_string()),
        30 => Some("1".to_owned()),
        31 => Some("2".to_owned()),
        32 => Some("3".to_owned()),
        33 => Some("4".to_owned()),
        34 => Some("5".to_owned()),
        35 => Some("6".to_owned()),
        36 => Some("7".to_owned()),
        37 => Some("8".to_owned()),
        38 => Some("9".to_owned()),
        39 => Some("0".to_owned()),
        40 => Some("Enter".to_owned()),
        41 => Some("Esc".to_owned()),
        42 => Some("Backspace".to_owned()),
        43 => Some("Tab".to_owned()),
        44 => Some("Space".to_owned()),
        45 => Some("-".to_owned()),
        46 => Some("=".to_owned()),
        47 => Some("[".to_owned()),
        48 => Some("]".to_owned()),
        49 => Some("\\".to_owned()),
        51 => Some(";".to_owned()),
        52 => Some("'".to_owned()),
        53 => Some("`".to_owned()),
        54 => Some(",".to_owned()),
        55 => Some(".".to_owned()),
        56 => Some("/".to_owned()),
        57 => Some("Caps Lock".to_owned()),
        58..=69 => Some(format!("F{}", code - 57)),
        70 => Some("Print Screen".to_owned()),
        71 => Some("Scroll Lock".to_owned()),
        72 => Some("Pause".to_owned()),
        73 => Some("Insert".to_owned()),
        74 => Some("Home".to_owned()),
        75 => Some("Page Up".to_owned()),
        76 => Some("Delete".to_owned()),
        77 => Some("End".to_owned()),
        78 => Some("Page Down".to_owned()),
        79 => Some("Right".to_owned()),
        80 => Some("Left".to_owned()),
        81 => Some("Down".to_owned()),
        82 => Some("Up".to_owned()),
        224 => Some("Left Ctrl".to_owned()),
        225 => Some("Left Shift".to_owned()),
        226 => Some("Left Alt".to_owned()),
        227 => Some("Left Super".to_owned()),
        228 => Some("Right Ctrl".to_owned()),
        229 => Some("Right Shift".to_owned()),
        230 => Some("Right Alt".to_owned()),
        231 => Some("Right Super".to_owned()),
        _ => None,
    };
    name.unwrap_or_else(|| format!("Key {code}"))
}

/// Aim settings ported from deadlocked's `AimbotConfig`. Sensitivity and
/// penetration checks are absent because ebolb writes view angles in-process
/// and the map BVH is only used for the geometry-based wall check.
#[derive(Clone, Debug, PartialEq)]
pub struct AimSettings {
    /// Ignore the hotkey and keep the aimbot active while the master switch is
    /// on, matching deadlocked's `enable_override`.
    pub enable_override: bool,
    pub mode: AimKeyMode,
    pub hotkey: AimHotkey,
    pub target_friendlies: bool,
    pub start_bullet: i32,
    /// Only aim at players the game has marked as spotted.
    pub visibility_check: bool,
    pub flash_check: bool,
    pub fov: f32,
    pub smooth: f32,
    pub inertia: f32,
    /// Per-axis multipliers for the angle step written each tick.
    pub pitch_scale: f32,
    pub yaw_scale: f32,
    /// Seconds of target motion to lead when aiming.
    pub prediction_time: f32,
    pub targeting_mode: AimTargetingMode,
    pub bones: Vec<u8>,
    /// Draw an aimbot FOV circle on the overlay.
    pub fov_circle: bool,
    /// Path to a collision mesh file (OBJ or Source 1 BSP) used by the
    /// geometry-based wall check. Empty disables it (falls back to spotted).
    pub collision_mesh_path: String,
}

impl Default for AimSettings {
    fn default() -> Self {
        Self {
            enable_override: false,
            mode: AimKeyMode::Hold,
            hotkey: AimHotkey::None,
            target_friendlies: false,
            start_bullet: 0,
            visibility_check: true,
            flash_check: true,
            fov: 2.5,
            smooth: 5.0,
            inertia: 1.0,
            pitch_scale: 1.0,
            yaw_scale: 1.0,
            prediction_time: 0.05,
            targeting_mode: AimTargetingMode::Fov,
            bones: vec![7, 6, 5, 4, 3, 2, 1],
            fov_circle: true,
            collision_mesh_path: String::new(),
        }
    }
}

impl AimSettings {
    fn serialize_into(&self, output: &mut String) {
        use std::fmt::Write as _;

        let _ = writeln!(output, "aimbot.enable_override = {}", self.enable_override);
        let _ = writeln!(output, "aimbot.mode = {}", self.mode.as_str());
        let _ = writeln!(output, "aimbot.hotkey = {}", self.hotkey.as_string());
        let _ = writeln!(
            output,
            "aimbot.target_friendlies = {}",
            self.target_friendlies
        );
        let _ = writeln!(output, "aimbot.start_bullet = {}", self.start_bullet);
        let _ = writeln!(
            output,
            "aimbot.visibility_check = {}",
            self.visibility_check
        );
        let _ = writeln!(output, "aimbot.flash_check = {}", self.flash_check);
        let _ = writeln!(output, "aimbot.fov = {}", self.fov);
        let _ = writeln!(output, "aimbot.smooth = {}", self.smooth);
        let _ = writeln!(output, "aimbot.inertia = {}", self.inertia);
        let _ = writeln!(output, "aimbot.pitch_scale = {}", self.pitch_scale);
        let _ = writeln!(output, "aimbot.yaw_scale = {}", self.yaw_scale);
        let _ = writeln!(output, "aimbot.prediction_time = {}", self.prediction_time);
        let _ = writeln!(
            output,
            "aimbot.targeting_mode = {}",
            self.targeting_mode.as_str()
        );
        let _ = writeln!(output, "aimbot.bones = {}", serialize_bones(&self.bones));
        let _ = writeln!(output, "aimbot.fov_circle = {}", self.fov_circle);
        let _ = writeln!(
            output,
            "aimbot.collision_mesh_path = {}",
            self.collision_mesh_path
        );
    }

    fn parse(&mut self, name: &str, value: &str) -> bool {
        match name {
            "enable_override" => self.enable_override = parse_bool(value),
            "mode" => {
                if let Some(mode) = AimKeyMode::parse(value) {
                    self.mode = mode;
                }
            }
            "hotkey" => {
                if let Some(hotkey) = AimHotkey::parse(value) {
                    self.hotkey = hotkey;
                }
            }
            "target_friendlies" => self.target_friendlies = parse_bool(value),
            "start_bullet" => {
                if let Ok(start) = value.trim().parse::<i32>() {
                    self.start_bullet = start.max(0);
                }
            }
            "visibility_check" => self.visibility_check = parse_bool(value),
            "flash_check" => self.flash_check = parse_bool(value),
            "fov" => self.fov = parse_f32(value, self.fov).clamp(0.0, 180.0),
            "smooth" => self.smooth = parse_f32(value, self.smooth).clamp(0.0, 19.0),
            "inertia" => self.inertia = parse_f32(value, self.inertia).clamp(0.0, 1.0),
            "pitch_scale" => self.pitch_scale = parse_f32(value, self.pitch_scale).clamp(0.0, 2.0),
            "yaw_scale" => self.yaw_scale = parse_f32(value, self.yaw_scale).clamp(0.0, 2.0),
            "prediction_time" => {
                self.prediction_time = parse_f32(value, self.prediction_time).clamp(0.0, 0.25)
            }
            "targeting_mode" => {
                if let Some(mode) = AimTargetingMode::parse(value) {
                    self.targeting_mode = mode;
                }
            }
            "fov_circle" => self.fov_circle = parse_bool(value),
            "collision_mesh_path" => self.collision_mesh_path = value.to_string(),
            "bones" => self.bones = parse_bones(value),
            _ => return false,
        }
        true
    }
}

fn serialize_bones(bones: &[u8]) -> String {
    bones
        .iter()
        .map(|bone| {
            AIM_BONES
                .iter()
                .find(|(_, index)| index == bone)
                .map(|(name, _)| (*name).to_owned())
                .unwrap_or_else(|| bone.to_string())
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn parse_bones(value: &str) -> Vec<u8> {
    let mut bones = Vec::new();
    for part in value.split(',') {
        let part = part.trim().to_ascii_lowercase();
        if part.is_empty() {
            continue;
        }
        let bone = AIM_BONES
            .iter()
            .find(|(name, _)| *name == part)
            .map(|(_, index)| *index)
            .or_else(|| part.parse::<u8>().ok());
        if let Some(bone) = bone.filter(|bone| *bone < 96) {
            if !bones.contains(&bone) {
                bones.push(bone);
            }
        }
    }
    bones
}

fn parse_f32(value: &str, fallback: f32) -> f32 {
    value
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|value| value.is_finite())
        .unwrap_or(fallback)
}

/// How the triggerbot treats headshots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TriggerbotHeadMode {
    /// Fire regardless of where the crosshair is on the enemy.
    #[default]
    Off,
    /// Only fire when the crosshair is on the head.
    On,
    /// Prefer the head when it is realistically reachable; otherwise fall back
    /// to the body (and always finish with a body shot that kills in one hit).
    Smart,
}

impl TriggerbotHeadMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
            Self::Smart => "smart",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "off" | "no" | "false" | "0" | "disabled" => Some(Self::Off),
            "on" | "yes" | "true" | "1" | "enabled" | "only" => Some(Self::On),
            "smart" | "auto" | "prediction" => Some(Self::Smart),
            _ => None,
        }
    }
}

/// What the triggerbot does in the gap between two shots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TriggerbotAfterShotMode {
    /// No extra wait: fire again as soon as the shot/reaction delay allows.
    #[default]
    Off,
    /// Block firing for a fixed delay after every shot.
    Constant,
    /// Block firing until the recoil from the previous shot has settled, so
    /// high-recoil pistols are not sprayed while the punch still kicks.
    Smart,
}

impl TriggerbotAfterShotMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Constant => "constant",
            Self::Smart => "smart",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "off" | "no" | "false" | "0" | "disabled" | "spam" => Some(Self::Off),
            "constant" | "fixed" | "delay" | "static" => Some(Self::Constant),
            "smart" | "auto" | "recoil" | "reset" => Some(Self::Smart),
            _ => None,
        }
    }
}

/// Internal triggerbot ported from deadlocked. Instead of pressing an evdev
/// mouse button it asks the `CreateMove` hook to set `IN_ATTACK` on the current
/// `CUserCmd`.
#[derive(Clone, Debug, PartialEq)]
pub struct TriggerbotSettings {
    pub enabled: bool,
    pub mode: AimKeyMode,
    pub hotkey: AimHotkey,
    pub target_friendlies: bool,
    pub flash_check: bool,
    pub scope_check: bool,
    pub velocity_check: bool,
    pub velocity_threshold: f32,
    pub head_mode: TriggerbotHeadMode,
    /// Small, sharp correction towards the head when the crosshair is only a
    /// few pixels away from it.
    pub micro_adjust: bool,
    /// Approach speed of the micro adjustment. `0` snaps in one tick; larger
    /// values spread the correction over several ticks.
    pub micro_adjust_smooth: f32,
    /// Maximum angular distance, in degrees, that the micro adjustment may
    /// cover.
    pub micro_adjust_fov: f32,
    /// Minimum and maximum delay before the first shot, in milliseconds.
    pub delay_min_ms: u64,
    pub delay_max_ms: u64,
    /// How long `IN_ATTACK` stays down, in milliseconds.
    pub shot_duration_ms: u64,
    /// Extra wait applied after each shot before the next one may start.
    pub after_shot_mode: TriggerbotAfterShotMode,
    /// Fixed after-shot delay used by [`TriggerbotAfterShotMode::Constant`],
    /// in milliseconds.
    pub after_shot_delay_ms: u64,
}

impl Default for TriggerbotSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: AimKeyMode::Hold,
            hotkey: AimHotkey::None,
            target_friendlies: false,
            flash_check: true,
            scope_check: true,
            velocity_check: true,
            velocity_threshold: 100.0,
            head_mode: TriggerbotHeadMode::Off,
            micro_adjust: false,
            micro_adjust_smooth: 0.0,
            micro_adjust_fov: 3.0,
            delay_min_ms: 100,
            delay_max_ms: 200,
            shot_duration_ms: 200,
            after_shot_mode: TriggerbotAfterShotMode::Off,
            after_shot_delay_ms: 250,
        }
    }
}

impl TriggerbotSettings {
    fn serialize_into(&self, output: &mut String) {
        use std::fmt::Write as _;

        let _ = writeln!(output, "triggerbot.enabled = {}", self.enabled);
        let _ = writeln!(output, "triggerbot.mode = {}", self.mode.as_str());
        let _ = writeln!(output, "triggerbot.hotkey = {}", self.hotkey.as_string());
        let _ = writeln!(
            output,
            "triggerbot.target_friendlies = {}",
            self.target_friendlies
        );
        let _ = writeln!(output, "triggerbot.flash_check = {}", self.flash_check);
        let _ = writeln!(output, "triggerbot.scope_check = {}", self.scope_check);
        let _ = writeln!(
            output,
            "triggerbot.velocity_check = {}",
            self.velocity_check
        );
        let _ = writeln!(
            output,
            "triggerbot.velocity_threshold = {}",
            self.velocity_threshold
        );
        let _ = writeln!(output, "triggerbot.head_mode = {}", self.head_mode.as_str());
        let _ = writeln!(output, "triggerbot.micro_adjust = {}", self.micro_adjust);
        let _ = writeln!(
            output,
            "triggerbot.micro_adjust_smooth = {}",
            self.micro_adjust_smooth
        );
        let _ = writeln!(
            output,
            "triggerbot.micro_adjust_fov = {}",
            self.micro_adjust_fov
        );
        let _ = writeln!(output, "triggerbot.delay_min_ms = {}", self.delay_min_ms);
        let _ = writeln!(output, "triggerbot.delay_max_ms = {}", self.delay_max_ms);
        let _ = writeln!(
            output,
            "triggerbot.shot_duration_ms = {}",
            self.shot_duration_ms
        );
        let _ = writeln!(
            output,
            "triggerbot.after_shot_mode = {}",
            self.after_shot_mode.as_str()
        );
        let _ = writeln!(
            output,
            "triggerbot.after_shot_delay_ms = {}",
            self.after_shot_delay_ms
        );
    }

    fn parse(&mut self, name: &str, value: &str) -> bool {
        match name {
            "enabled" => self.enabled = parse_bool(value),
            "mode" => {
                if let Some(mode) = AimKeyMode::parse(value) {
                    self.mode = mode;
                }
            }
            "hotkey" => {
                if let Some(hotkey) = AimHotkey::parse(value) {
                    self.hotkey = hotkey;
                }
            }
            "target_friendlies" => self.target_friendlies = parse_bool(value),
            "flash_check" => self.flash_check = parse_bool(value),
            "scope_check" => self.scope_check = parse_bool(value),
            "velocity_check" => self.velocity_check = parse_bool(value),
            "velocity_threshold" => {
                self.velocity_threshold =
                    parse_f32(value, self.velocity_threshold).clamp(0.0, 10_000.0)
            }
            "head_mode" => {
                if let Some(mode) = TriggerbotHeadMode::parse(value) {
                    self.head_mode = mode;
                }
            }
            // Legacy boolean key.
            "head_only" => {
                self.head_mode = if parse_bool(value) {
                    TriggerbotHeadMode::On
                } else {
                    TriggerbotHeadMode::Off
                };
            }
            "micro_adjust" => self.micro_adjust = parse_bool(value),
            "micro_adjust_smooth" => {
                self.micro_adjust_smooth =
                    parse_f32(value, self.micro_adjust_smooth).clamp(0.0, 19.0)
            }
            "micro_adjust_fov" => {
                self.micro_adjust_fov = parse_f32(value, self.micro_adjust_fov).clamp(0.0, 30.0)
            }
            "delay_min_ms" => {
                if let Ok(delay) = value.trim().parse::<u64>() {
                    self.delay_min_ms = delay.min(5_000);
                }
            }
            "delay_max_ms" => {
                if let Ok(delay) = value.trim().parse::<u64>() {
                    self.delay_max_ms = delay.min(5_000);
                }
            }
            "shot_duration_ms" => {
                if let Ok(duration) = value.trim().parse::<u64>() {
                    self.shot_duration_ms = duration.min(5_000);
                }
            }
            "after_shot_mode" => {
                if let Some(mode) = TriggerbotAfterShotMode::parse(value) {
                    self.after_shot_mode = mode;
                }
            }
            "after_shot_delay_ms" => {
                if let Ok(duration) = value.trim().parse::<u64>() {
                    self.after_shot_delay_ms = duration.min(5_000);
                }
            }
            _ => return false,
        }
        true
    }
}

/// Internal recoil control. The view angles are corrected by the change in
/// `m_pAimPunchServices` instead of moving an evdev mouse.
#[derive(Clone, Debug, PartialEq)]
pub struct RcsSettings {
    pub enabled: bool,
    /// `0..=1` multiplier for the pitch/yaw correction.
    pub strength_pitch: f32,
    pub strength_yaw: f32,
    /// Scale for the per-axis acceleration limits (deadlocked's
    /// `AccelTuning`). `0` disables the acceleration model and writes the
    /// whole correction in one tick.
    pub acceleration: f32,
    /// Per-axis multipliers for the acceleration limits.
    pub accel_pitch: f32,
    pub accel_yaw: f32,
}

impl Default for RcsSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            strength_pitch: 0.5,
            strength_yaw: 0.5,
            acceleration: 1.0,
            accel_pitch: 1.0,
            accel_yaw: 1.0,
        }
    }
}

impl RcsSettings {
    fn serialize_into(&self, output: &mut String) {
        use std::fmt::Write as _;

        let _ = writeln!(output, "rcs.enabled = {}", self.enabled);
        let _ = writeln!(output, "rcs.strength_pitch = {}", self.strength_pitch);
        let _ = writeln!(output, "rcs.strength_yaw = {}", self.strength_yaw);
        let _ = writeln!(output, "rcs.acceleration = {}", self.acceleration);
        let _ = writeln!(output, "rcs.accel_pitch = {}", self.accel_pitch);
        let _ = writeln!(output, "rcs.accel_yaw = {}", self.accel_yaw);
    }

    fn parse(&mut self, name: &str, value: &str) -> bool {
        match name {
            "enabled" => self.enabled = parse_bool(value),
            "strength_pitch" => {
                self.strength_pitch = parse_f32(value, self.strength_pitch).clamp(0.0, 1.0)
            }
            "strength_yaw" => {
                self.strength_yaw = parse_f32(value, self.strength_yaw).clamp(0.0, 1.0)
            }
            "acceleration" => {
                self.acceleration = parse_f32(value, self.acceleration).clamp(0.0, 2.0)
            }
            "accel_pitch" => self.accel_pitch = parse_f32(value, self.accel_pitch).clamp(0.05, 4.0),
            "accel_yaw" => self.accel_yaw = parse_f32(value, self.accel_yaw).clamp(0.05, 4.0),
            _ => return false,
        }
        true
    }
}

/// How the ESP arrow is colored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArrowColorMode {
    /// The color CS2 assigns to the player at spawn.
    #[default]
    Player,
    /// A fixed color picked in the settings.
    Custom,
}

impl ArrowColorMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Player => "player",
            Self::Custom => "custom",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "player" | "cs2" => Some(Self::Player),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }
}

/// Parses `#rrggbb`; the leading `#` is optional.
pub fn parse_hex_color(value: &str) -> Option<[u8; 3]> {
    let hex = value.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return None;
    }
    let channel = |range: std::ops::Range<usize>| u8::from_str_radix(&hex[range], 16).ok();
    Some([channel(0..2)?, channel(2..4)?, channel(4..6)?])
}

pub fn format_hex_color(color: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2])
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub bomb_timer_enabled: bool,
    pub bomb_timer_show_defuse_countdown: bool,
    pub bomb_plant_alert_enabled: bool,
    /// HUD list of players spectating the local player.
    pub spectator_list_enabled: bool,
    /// HUD panel with ping, FPS, CPU, GPU and memory.
    pub game_info_enabled: bool,
    /// Keep the local player's own kill notices in the HUD killfeed.
    pub killfeed_preserver_enabled: bool,
    pub esp_enabled: bool,
    /// Size multiplier for the player ESP (1.0 keeps the default scale).
    pub esp_size: f32,
    /// Skip players on the local player's team.
    pub esp_hide_teammates: bool,
    /// `player` uses the CS2 player color, `custom` uses [`Config::esp_arrow_color`].
    pub esp_arrow_color_mode: ArrowColorMode,
    /// RGB of the arrow when [`Config::esp_arrow_color_mode`] is custom.
    pub esp_arrow_color: [u8; 3],
    /// Show the in-game debug HUD (positions, ticks, weapon, enemies, aim/RCS).
    pub debug_enabled: bool,
    /// Viewport used by the ESP until the future overlay supplies the real
    /// ImGui display size.
    pub screen_width: u32,
    pub screen_height: u32,
    /// Language used by the egui menu.
    pub ui_language: UiLanguage,
    /// Scale of the egui menu (`0.75..=1.5`).
    pub ui_scale: f32,
    pub chams: ChamsSettings,
    pub night_mode: NightModeSettings,
    pub impact_changer: ImpactChangerSettings,
    pub world_dump: WorldDumpSettings,
    /// Combat: aimbot master switch.
    pub aimbot_enabled: bool,
    pub aimbot: AimSettings,
    pub triggerbot: TriggerbotSettings,
    pub rcs: RcsSettings,
    /// Spam the jump button to bunny hop.
    pub auto_bhop_enabled: bool,
    /// Rotate the movement input while airborne to gain speed in bhop.
    pub auto_strafe_enabled: bool,
    /// Draw the predicted grenade trajectory, landing icon and fuse timer.
    pub grenade_predict_enabled: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bomb_timer_enabled: false,
            bomb_timer_show_defuse_countdown: true,
            bomb_plant_alert_enabled: false,
            spectator_list_enabled: false,
            game_info_enabled: false,
            killfeed_preserver_enabled: false,
            esp_enabled: false,
            esp_size: 1.0,
            esp_hide_teammates: false,
            esp_arrow_color_mode: ArrowColorMode::Player,
            esp_arrow_color: [255, 255, 255],
            debug_enabled: false,
            screen_width: 1920,
            screen_height: 1080,
            ui_language: UiLanguage::English,
            ui_scale: 1.0,
            chams: ChamsSettings::default(),
            night_mode: NightModeSettings::default(),
            impact_changer: ImpactChangerSettings::default(),
            world_dump: WorldDumpSettings::default(),
            aimbot_enabled: true,
            aimbot: AimSettings::default(),
            triggerbot: TriggerbotSettings::default(),
            rcs: RcsSettings::default(),
            auto_bhop_enabled: false,
            auto_strafe_enabled: false,
            grenade_predict_enabled: false,
        }
    }
}

impl Config {
    pub fn serialize(&self) -> String {
        use std::fmt::Write as _;

        let mut output = String::new();
        let _ = writeln!(output, "# ebolb configuration");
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
        let _ = writeln!(
            output,
            "spectator_list.enabled = {}",
            self.spectator_list_enabled
        );
        let _ = writeln!(output, "game_info.enabled = {}", self.game_info_enabled);
        let _ = writeln!(
            output,
            "killfeed_preserver.enabled = {}",
            self.killfeed_preserver_enabled
        );
        let _ = writeln!(output, "esp.enabled = {}", self.esp_enabled);
        let _ = writeln!(output, "esp.size = {:.2}", self.esp_size);
        let _ = writeln!(output, "esp.hide_teammates = {}", self.esp_hide_teammates);
        let _ = writeln!(
            output,
            "esp.arrow_color_mode = {}",
            self.esp_arrow_color_mode.as_str()
        );
        let _ = writeln!(
            output,
            "esp.arrow_color = {}",
            format_hex_color(self.esp_arrow_color)
        );
        let _ = writeln!(output, "debug.enabled = {}", self.debug_enabled);
        let _ = writeln!(output, "esp.screen_width = {}", self.screen_width);
        let _ = writeln!(output, "esp.screen_height = {}", self.screen_height);
        let _ = writeln!(output, "ui.language = {}", self.ui_language.as_str());
        let _ = writeln!(output, "ui.scale = {:.2}", self.ui_scale);
        let _ = writeln!(output, "aimbot.enabled = {}", self.aimbot_enabled);
        self.aimbot.serialize_into(&mut output);
        self.triggerbot.serialize_into(&mut output);
        self.rcs.serialize_into(&mut output);
        let _ = writeln!(output, "misc.auto_bhop = {}", self.auto_bhop_enabled);
        let _ = writeln!(output, "misc.auto_strafe = {}", self.auto_strafe_enabled);
        let _ = writeln!(
            output,
            "grenade_predict.enabled = {}",
            self.grenade_predict_enabled
        );
        self.night_mode.serialize_into(&mut output);
        self.impact_changer.serialize_into(&mut output);
        self.world_dump.serialize_into(&mut output);

        let chams = &self.chams;
        let _ = writeln!(output, "chams.enabled = {}", chams.enabled);
        let _ = writeln!(output, "chams.players = {}", chams.players);
        let _ = writeln!(output, "chams.only_enemies = {}", chams.only_enemies);
        let _ = writeln!(output, "chams.visible = {}", chams.visible);
        let _ = writeln!(output, "chams.invisible = {}", chams.invisible);
        let _ = writeln!(output, "chams.style = {}", chams.style.as_str());
        let _ = writeln!(output, "chams.color_mode = {}", chams.color_mode.as_str());
        for (name, color) in [
            ("player_blue", chams.player_colors[0]),
            ("player_green", chams.player_colors[1]),
            ("player_yellow", chams.player_colors[2]),
            ("player_orange", chams.player_colors[3]),
            ("player_purple", chams.player_colors[4]),
            ("team_t", chams.team_t_color),
            ("team_ct", chams.team_ct_color),
            ("custom_color", chams.custom_color),
            ("visible_color", chams.visible_color),
            ("invisible_color", chams.invisible_color),
        ] {
            let _ = writeln!(output, "chams.{name} = {}", format_hex_color(color));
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

            if let Some(name) = key.strip_prefix("chams.") {
                if !parse_chams_setting(name, value, &mut config.chams) {
                    unknown.push(key.to_owned());
                }
                continue;
            }
            if let Some(name) = key.strip_prefix("night_mode.") {
                if !config.night_mode.parse(name, value) {
                    unknown.push(key.to_owned());
                }
                continue;
            }
            if let Some(name) = key.strip_prefix("impact_changer.") {
                if !config.impact_changer.parse(name, value) {
                    unknown.push(key.to_owned());
                }
                continue;
            }
            if let Some(name) = key.strip_prefix("world_dump.") {
                if !config.world_dump.parse(name, value) {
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
                "spectator_list.enabled" => config.spectator_list_enabled = parse_bool(value),
                "game_info.enabled" => config.game_info_enabled = parse_bool(value),
                "killfeed_preserver.enabled" => {
                    config.killfeed_preserver_enabled = parse_bool(value)
                }
                "esp.enabled" => config.esp_enabled = parse_bool(value),
                "esp.size" => {
                    if let Ok(size) = value.parse::<f32>() {
                        config.esp_size = size.clamp(0.2, 3.0);
                    }
                }
                "esp.hide_teammates" => config.esp_hide_teammates = parse_bool(value),
                "esp.arrow_color_mode" => {
                    if let Some(mode) = ArrowColorMode::parse(value) {
                        config.esp_arrow_color_mode = mode;
                    }
                }
                "esp.arrow_color" => {
                    if let Some(color) = parse_hex_color(value) {
                        config.esp_arrow_color = color;
                    }
                }
                "debug.enabled" => config.debug_enabled = parse_bool(value),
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
                "ui.language" => {
                    if let Some(language) = UiLanguage::parse(value) {
                        config.ui_language = language;
                    }
                }
                "ui.scale" => {
                    if let Ok(scale) = value.parse::<f32>() {
                        config.ui_scale = scale.clamp(0.75, 1.5);
                    }
                }
                "aimbot.enabled" => config.aimbot_enabled = parse_bool(value),
                "misc.auto_bhop" => config.auto_bhop_enabled = parse_bool(value),
                "misc.auto_strafe" => config.auto_strafe_enabled = parse_bool(value),
                "grenade_predict.enabled" => config.grenade_predict_enabled = parse_bool(value),
                _ => {
                    if let Some(name) = key.strip_prefix("aimbot.") {
                        if !config.aimbot.parse(name, value) {
                            unknown.push(key.to_owned());
                        }
                    } else if let Some(name) = key.strip_prefix("triggerbot.") {
                        if !config.triggerbot.parse(name, value) {
                            unknown.push(key.to_owned());
                        }
                    } else if let Some(name) = key.strip_prefix("rcs.") {
                        if !config.rcs.parse(name, value) {
                            unknown.push(key.to_owned());
                        }
                    } else {
                        unknown.push(key.to_owned());
                    }
                }
            }
        }

        (config, unknown)
    }

    /// Applies one `key = value` pair from the Panorama menu.
    ///
    /// Unknown keys return `false`; a known key returns `true` even when the
    /// value is invalid (it is ignored/clamped like the file parser does).
    pub fn set_key(&mut self, key: &str, value: &str) -> bool {
        let key = key.trim();
        let value = value.trim();

        if let Some(name) = key.strip_prefix("chams.") {
            return parse_chams_setting(name, value, &mut self.chams);
        }
        if let Some(name) = key.strip_prefix("night_mode.") {
            return self.night_mode.parse(name, value);
        }
        if let Some(name) = key.strip_prefix("impact_changer.") {
            return self.impact_changer.parse(name, value);
        }

        match key {
            "bomb_timer.enabled" => self.bomb_timer_enabled = parse_bool(value),
            "bomb_timer.show_defuse_countdown" => {
                self.bomb_timer_show_defuse_countdown = parse_bool(value)
            }
            "bomb_plant_alert.enabled" => self.bomb_plant_alert_enabled = parse_bool(value),
            "spectator_list.enabled" => self.spectator_list_enabled = parse_bool(value),
            "game_info.enabled" => self.game_info_enabled = parse_bool(value),
            "killfeed_preserver.enabled" => self.killfeed_preserver_enabled = parse_bool(value),
            "esp.enabled" => self.esp_enabled = parse_bool(value),
            "esp.size" => {
                if let Ok(size) = value.parse::<f32>() {
                    self.esp_size = size.clamp(0.2, 3.0);
                }
            }
            "esp.hide_teammates" => self.esp_hide_teammates = parse_bool(value),
            "esp.arrow_color_mode" => {
                if let Some(mode) = ArrowColorMode::parse(value) {
                    self.esp_arrow_color_mode = mode;
                }
            }
            "esp.arrow_color" => {
                if let Some(color) = parse_hex_color(value) {
                    self.esp_arrow_color = color;
                }
            }
            "debug.enabled" => self.debug_enabled = parse_bool(value),
            "esp.screen_width" => {
                if let Ok(width) = value.parse::<u32>() {
                    self.screen_width = width.max(1);
                }
            }
            "esp.screen_height" => {
                if let Ok(height) = value.parse::<u32>() {
                    self.screen_height = height.max(1);
                }
            }
            "ui.language" => {
                if let Some(language) = UiLanguage::parse(value) {
                    self.ui_language = language;
                }
            }
            "ui.scale" => {
                if let Ok(scale) = value.parse::<f32>() {
                    self.ui_scale = scale.clamp(0.75, 1.5);
                }
            }
            "aimbot.enabled" => self.aimbot_enabled = parse_bool(value),
            "misc.auto_bhop" => self.auto_bhop_enabled = parse_bool(value),
            "misc.auto_strafe" => self.auto_strafe_enabled = parse_bool(value),
            "grenade_predict.enabled" => self.grenade_predict_enabled = parse_bool(value),
            _ => {
                if let Some(name) = key.strip_prefix("aimbot.") {
                    return self.aimbot.parse(name, value);
                }
                if let Some(name) = key.strip_prefix("triggerbot.") {
                    return self.triggerbot.parse(name, value);
                }
                if let Some(name) = key.strip_prefix("rcs.") {
                    return self.rcs.parse(name, value);
                }
                return false;
            }
        }
        true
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

fn parse_chams_setting(name: &str, value: &str, settings: &mut ChamsSettings) -> bool {
    match name {
        "enabled" => settings.enabled = parse_bool(value),
        "players" => settings.players = parse_bool(value),
        "only_enemies" => settings.only_enemies = parse_bool(value),
        "visible" => settings.visible = parse_bool(value),
        "invisible" => settings.invisible = parse_bool(value),
        "style" => {
            if let Some(style) = ChamsStyle::parse(value) {
                settings.style = style;
            }
        }
        "color_mode" => {
            if let Some(mode) = ChamsColorMode::parse(value) {
                settings.color_mode = mode;
            }
        }
        "player_blue" => set_color(&mut settings.player_colors[0], value),
        "player_green" => set_color(&mut settings.player_colors[1], value),
        "player_yellow" => set_color(&mut settings.player_colors[2], value),
        "player_orange" => set_color(&mut settings.player_colors[3], value),
        "player_purple" => set_color(&mut settings.player_colors[4], value),
        "team_t" => set_color(&mut settings.team_t_color, value),
        "team_ct" => set_color(&mut settings.team_ct_color, value),
        "custom_color" => set_color(&mut settings.custom_color, value),
        "visible_color" => set_color(&mut settings.visible_color, value),
        "invisible_color" => set_color(&mut settings.invisible_color, value),
        _ => return false,
    }
    true
}

fn set_color(target: &mut [u8; 3], value: &str) {
    if let Some(color) = parse_hex_color(value) {
        *target = color;
    }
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
    dir: Option<PathBuf>,
    config: Config,
    modified: Option<SystemTime>,
    names: Vec<String>,
}

impl ConfigStore {
    /// Loads `path`, or writes a default file when it does not exist yet.
    pub fn open(path: Option<PathBuf>) -> Self {
        let Some(path) = path else {
            crate::core::logging::warn("no home directory found; using in-memory config");
            return Self {
                path: None,
                dir: None,
                config: Config::default(),
                modified: None,
                names: Vec::new(),
            };
        };

        let (config, modified) = match Config::load(&path) {
            Ok((config, unknown)) => {
                if !unknown.is_empty() {
                    crate::core::logging::warn(format!(
                        "ignoring unknown config keys: {}",
                        unknown.join(", ")
                    ));
                }
                (config, mtime(&path))
            }
            Err(error) => {
                crate::core::logging::warn(format!("{error}; writing defaults"));
                let config = Config::default();
                match config.save(&path) {
                    Ok(()) => crate::core::logging::info(format!("created {}", path.display())),
                    Err(error) => crate::core::logging::warn(format!(
                        "cannot write {}: {error}",
                        path.display()
                    )),
                }
                (config, mtime(&path))
            }
        };

        let mut store = Self {
            dir: path.parent().map(Path::to_path_buf),
            path: Some(path),
            config,
            modified,
            names: Vec::new(),
        };
        store.refresh_names();
        store
    }

    pub fn get(&self) -> Config {
        self.config.clone()
    }

    /// Config profiles found next to the active file, without the extension.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// Re-reads the profile directory. Cheap enough to call occasionally.
    pub fn refresh_names(&mut self) {
        self.names = self
            .dir
            .as_deref()
            .map(scan_config_names)
            .unwrap_or_default();
    }

    /// Name of the active config file without the extension.
    pub fn active_name(&self) -> Option<String> {
        self.path
            .as_ref()
            .and_then(|path| path.file_stem())
            .and_then(|name| name.to_str())
            .map(str::to_owned)
    }

    /// Loads `name` and makes it the active config. Returns false when the
    /// name is invalid or the file cannot be loaded.
    pub fn select(&mut self, name: &str) -> bool {
        let Some(name) = config_name(name) else {
            return false;
        };
        let Some(dir) = self.dir.clone() else {
            return false;
        };
        let path = dir.join(format!("{name}.cfg"));
        match Config::load(&path) {
            Ok((config, unknown)) => {
                if !unknown.is_empty() {
                    crate::core::logging::warn(format!(
                        "ignoring unknown config keys: {}",
                        unknown.join(", ")
                    ));
                }
                self.config = config;
                self.modified = mtime(&path);
                self.path = Some(path);
                true
            }
            Err(error) => {
                crate::core::logging::warn(format!("cannot load config {name}: {error}"));
                false
            }
        }
    }

    /// Saves the current settings as a new config and makes it active.
    pub fn create(&mut self, name: &str) -> bool {
        let Some(name) = config_name(name) else {
            return false;
        };
        let Some(dir) = self.dir.clone() else {
            return false;
        };
        let path = dir.join(format!("{name}.cfg"));
        if path.exists() {
            return false;
        }
        match self.config.save(&path) {
            Ok(()) => {
                crate::core::logging::info(format!("created config {name}"));
                self.path = Some(path.clone());
                self.modified = mtime(&path);
                self.refresh_names();
                true
            }
            Err(error) => {
                crate::core::logging::warn(format!("cannot create config {name}: {error}"));
                false
            }
        }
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
                }
                Err(error) => {
                    crate::core::logging::warn(format!("cannot save menu settings: {error}"));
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
                    crate::core::logging::warn(format!(
                        "ignoring unknown config keys: {}",
                        unknown.join(", ")
                    ));
                }
                self.config = config;
                self.modified = current;
                true
            }
            Err(error) => {
                crate::core::logging::warn(format!("config reload failed: {error}"));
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

/// Config profile names are plain file stems: no path separators so a menu
/// value can never escape the config directory.
fn config_name(raw: &str) -> Option<String> {
    let name = raw.trim();
    let name = name.strip_suffix(".cfg").unwrap_or(name).trim();
    if name.is_empty() || name.len() > 64 || name == "." || name == ".." {
        return None;
    }
    if name
        .chars()
        .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
    {
        return None;
    }
    Some(name.to_owned())
}

fn scan_config_names(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().extension().and_then(|ext| ext.to_str()) == Some("cfg"))
        .filter_map(|entry| {
            entry
                .path()
                .file_stem()
                .and_then(|name| name.to_str())
                .map(str::to_owned)
        })
        .collect();
    names.sort();
    names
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
            spectator_list_enabled: true,
            game_info_enabled: true,
            killfeed_preserver_enabled: true,
            esp_enabled: true,
            esp_size: 1.25,
            esp_hide_teammates: true,
            esp_arrow_color_mode: ArrowColorMode::Custom,
            esp_arrow_color: [10, 20, 30],
            debug_enabled: true,
            screen_width: 2560,
            screen_height: 1440,
            ui_language: UiLanguage::Russian,
            ui_scale: 1.25,
            aimbot_enabled: true,
            aimbot: AimSettings {
                enable_override: true,
                mode: AimKeyMode::Toggle,
                hotkey: AimHotkey::Mouse5,
                target_friendlies: true,
                visibility_check: true,
                fov: 3.5,
                smooth: 2.0,
                bones: vec![7, 6, 1],
                targeting_mode: AimTargetingMode::Distance,
                ..AimSettings::default()
            },
            chams: ChamsSettings {
                enabled: true,
                only_enemies: false,
                visible: true,
                invisible: true,
                style: ChamsStyle::Metallic,
                color_mode: ChamsColorMode::Custom,
                player_colors: [[1, 2, 3], [4, 5, 6], [7, 8, 9], [10, 11, 12], [13, 14, 15]],
                team_t_color: [20, 21, 22],
                team_ct_color: [23, 24, 25],
                custom_color: [38, 39, 40],
                visible_color: [32, 33, 34],
                invisible_color: [35, 36, 37],
                ..ChamsSettings::default()
            },
            night_mode: NightModeSettings {
                enabled: true,
                walls_hsv: [0.55, 0.7, 0.8],
                overlay_transparency: 0.75,
                exposure: 1.5,
                skybox_map: "de_ancient".to_owned(),
                skybox_tint: [0.7, 0.8, 0.9],
            },
            impact_changer: ImpactChangerSettings {
                enabled: true,
                shots: true,
                shots_color: [0.1, 0.2, 0.3],
                explosion: true,
                explosion_color: [0.2, 0.3, 0.4],
                fire: true,
                fire_color: [0.3, 0.4, 0.5],
                smoke: true,
                smoke_color: [0.4, 0.5, 0.6],
            },
            world_dump: WorldDumpSettings {
                enabled: false,
                bind: AimHotkey::Key(67),
            },
            triggerbot: TriggerbotSettings {
                enabled: true,
                mode: AimKeyMode::Toggle,
                hotkey: AimHotkey::Mouse4,
                delay_min_ms: 50,
                delay_max_ms: 120,
                shot_duration_ms: 300,
                ..TriggerbotSettings::default()
            },
            rcs: RcsSettings {
                enabled: true,
                strength_pitch: 0.75,
                strength_yaw: 0.6,
                acceleration: 0.5,
                accel_pitch: 1.5,
                accel_yaw: 0.8,
            },
            auto_bhop_enabled: true,
            auto_strafe_enabled: true,
            grenade_predict_enabled: true,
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
    fn set_key_applies_menu_values_and_rejects_unknown_keys() {
        let mut config = Config::default();
        assert!(config.set_key("aimbot.fov", "42.5"));
        assert_eq!(config.aimbot.fov, 42.5);
        assert!(config.set_key("chams.enabled", "1"));
        assert!(config.chams.enabled);
        assert!(config.set_key("chams.color_mode", "custom"));
        assert_eq!(config.chams.color_mode, ChamsColorMode::Custom);
        assert!(config.set_key("chams.style", "metallic"));
        assert_eq!(config.chams.style, ChamsStyle::Metallic);
        assert!(config.set_key("chams.invisible", "1"));
        assert!(config.chams.invisible);
        assert!(config.set_key("chams.color_mode", "visibility"));
        assert_eq!(config.chams.color_mode, ChamsColorMode::Visibility);
        assert!(config.set_key("chams.custom_color", "#070809"));
        assert_eq!(config.chams.custom_color, [7, 8, 9]);
        assert!(config.set_key("chams.visible_color", "#010203"));
        assert_eq!(config.chams.visible_color, [1, 2, 3]);
        assert!(config.set_key("chams.invisible_color", "#040506"));
        assert_eq!(config.chams.invisible_color, [4, 5, 6]);
        assert!(config.set_key("bomb_timer.show_defuse_countdown", "false"));
        assert!(!config.bomb_timer_show_defuse_countdown);
        assert!(config.set_key("spectator_list.enabled", "1"));
        assert!(config.spectator_list_enabled);
        assert!(config.set_key("game_info.enabled", "1"));
        assert!(config.game_info_enabled);
        assert!(config.set_key("killfeed_preserver.enabled", "1"));
        assert!(config.killfeed_preserver_enabled);
        assert!(config.set_key("night_mode.enabled", "1"));
        assert!(config.night_mode.enabled);
        assert!(config.set_key("night_mode.walls_hsv", "0.25,0.5,0.75"));
        assert_eq!(config.night_mode.walls_hsv, [0.25, 0.5, 0.75]);
        assert!(config.set_key("night_mode.walls_hsv_h", "90"));
        assert_eq!(config.night_mode.walls_hsv[0], 0.25);
        assert!(config.set_key("night_mode.walls_hsv_s", "0.8"));
        assert_eq!(config.night_mode.walls_hsv[1], 0.8);
        assert!(config.set_key("night_mode.overlay_transparency", "0.6"));
        assert_eq!(config.night_mode.overlay_transparency, 0.6);
        assert!(config.set_key("night_mode.walls_color", "#102030"));
        let legacy = crate::config::hsv_to_rgb(config.night_mode.walls_hsv);
        assert!((legacy[0] - 16.0 / 255.0).abs() < 1e-4);
        assert!(config.set_key("night_mode.exposure", "1.5"));
        assert_eq!(config.night_mode.exposure, 1.5);
        assert!(config.set_key("night_mode.skybox_tint", "#708090"));
        assert_eq!(config.night_mode.skybox_tint[2], 144.0 / 255.0);
        assert!(config.set_key("night_mode.skybox_color", "#708090"));
        assert_eq!(config.night_mode.skybox_tint[2], 144.0 / 255.0);
        assert!(config.set_key("night_mode.skybox_map", "de_mirage"));
        assert_eq!(config.night_mode.skybox_map, "de_mirage");
        assert!(config.set_key("night_mode.skybox_preset", "dusk"));
        // Removed settings are accepted from old configs but ignored.
        assert!(config.set_key("night_mode.light_color", "#405060"));
        assert!(config.set_key("night_mode.sunlight_mode", "override"));
        assert!(config.set_key("night_mode.skybox_material", "materials/skybox/sky_night.vmat_c"));
        assert!(config.set_key("night_mode.clouds_color", "#203040"));
        assert!(config.set_key("night_mode.fog_enabled", "0"));
        assert!(config.set_key("night_mode.dof_enabled", "1"));
        assert!(config.set_key("night_mode.weather", "snow"));
        assert!(config.set_key("night_mode.fullbright", "1"));
        assert!(config.set_key("night_mode.walls_enabled", "0"));
        assert!(config.set_key("night_mode.bloom_enabled", "1"));
        assert!(config.set_key("night_mode.colorize_smoke", "1"));
        assert!(config.set_key("night_mode.lightning_intensity", "0.4"));
        assert!(config.set_key("night_mode.ambient_color", "#112233"));
        assert!(config.set_key("impact_changer.enabled", "1"));
        assert!(config.impact_changer.enabled);
        assert!(config.set_key("impact_changer.shots", "1"));
        assert!(config.impact_changer.shots);
        assert!(config.set_key("impact_changer.shots_color", "#010203"));
        assert_eq!(
            config.impact_changer.shots_color,
            [1.0 / 255.0, 2.0 / 255.0, 3.0 / 255.0]
        );
        assert!(config.set_key("impact_changer.explosion", "1"));
        assert!(config.set_key("impact_changer.fire_color", "#040506"));
        assert!(config.set_key("impact_changer.smoke", "1"));
        assert!(config.set_key("misc.auto_bhop", "1"));
        assert!(config.auto_bhop_enabled);
        assert!(config.set_key("misc.auto_strafe", "1"));
        assert!(config.auto_strafe_enabled);
        assert!(config.set_key("grenade_predict.enabled", "1"));
        assert!(config.grenade_predict_enabled);
        assert!(!config.set_key("does.not.exist", "1"));
    }

    #[test]
    fn parses_chams_settings_and_colours() {
        let text = "chams.enabled = true\n\
                    chams.players = false\n\
                    chams.color_mode = custom\n\
                    chams.visible = false\n\
                    chams.invisible = yes\n\
                    chams.style = glow\n\
                    chams.player_blue = #0a0b0c\n\
                    chams.team_t = 112233\n\
                    chams.custom_color = #101112\n\
                    chams.visible_color = #445566\n\
                    chams.invisible_color = #778899\n";
        let (config, unknown) = Config::parse(text);

        assert!(unknown.is_empty());
        assert!(config.chams.enabled);
        assert!(!config.chams.players);
        assert_eq!(config.chams.color_mode, ChamsColorMode::Custom);
        assert!(!config.chams.visible);
        assert!(config.chams.invisible);
        assert_eq!(config.chams.style, ChamsStyle::Glow);
        assert_eq!(config.chams.player_colors[0], [10, 11, 12]);
        assert_eq!(config.chams.team_t_color, [0x11, 0x22, 0x33]);
        assert_eq!(config.chams.custom_color, [0x10, 0x11, 0x12]);
        assert_eq!(config.chams.visible_color, [0x44, 0x55, 0x66]);
        assert_eq!(config.chams.invisible_color, [0x77, 0x88, 0x99]);
    }

    #[test]
    fn parses_aim_settings_and_clamps_values() {
        let text = "aimbot.enabled = yes\n\
                    aimbot.enable_override = yes\n\
                    aimbot.mode = toggle\n\
                    aimbot.hotkey = mouse5\n\
                    aimbot.target_friendlies = true\n\
                    aimbot.visibility_check = yes\n\
                    aimbot.fov = 999\n\
                    aimbot.smooth = -5\n\
                    aimbot.inertia = 4\n\
                    aimbot.prediction_time = 1\n\
                    aimbot.start_bullet = -3\n\
                    aimbot.targeting_mode = distance\n\
                    aimbot.bones = head, neck, 999\n";
        let (config, unknown) = Config::parse(text);

        assert!(unknown.is_empty());
        assert!(config.aimbot_enabled);
        assert!(config.aimbot.enable_override);
        assert_eq!(config.aimbot.mode, AimKeyMode::Toggle);
        assert_eq!(config.aimbot.hotkey, AimHotkey::Mouse5);
        assert!(config.aimbot.target_friendlies);
        assert!(config.aimbot.visibility_check);
        assert_eq!(config.aimbot.fov, 180.0);
        assert_eq!(config.aimbot.smooth, 0.0);
        assert_eq!(config.aimbot.inertia, 1.0);
        assert_eq!(config.aimbot.prediction_time, 0.25);
        assert_eq!(config.aimbot.start_bullet, 0);
        assert_eq!(config.aimbot.targeting_mode, AimTargetingMode::Distance);
        assert_eq!(config.aimbot.bones, vec![7, 6]);
    }

    #[test]
    fn aim_hotkey_and_key_mode_names_roundtrip() {
        for mode in [AimKeyMode::Hold, AimKeyMode::Toggle] {
            assert_eq!(AimKeyMode::parse(mode.as_str()), Some(mode));
        }
        for hotkey in [
            AimHotkey::None,
            AimHotkey::Mouse1,
            AimHotkey::Mouse2,
            AimHotkey::Mouse3,
            AimHotkey::Mouse4,
            AimHotkey::Mouse5,
            AimHotkey::Key(44),
        ] {
            assert_eq!(AimHotkey::parse(&hotkey.as_string()), Some(hotkey));
        }
        assert_eq!(AimHotkey::parse("mouse5"), Some(AimHotkey::Mouse5));
        assert_eq!(AimHotkey::parse("key:226"), Some(AimHotkey::Key(226)));
        assert_eq!(AimHotkey::parse("bogus"), None);
    }

    #[test]
    fn triggerbot_head_mode_and_legacy_flag_parse() {
        for mode in [
            TriggerbotHeadMode::Off,
            TriggerbotHeadMode::On,
            TriggerbotHeadMode::Smart,
        ] {
            assert_eq!(TriggerbotHeadMode::parse(mode.as_str()), Some(mode));
        }
        assert_eq!(
            TriggerbotHeadMode::parse("yes"),
            Some(TriggerbotHeadMode::On)
        );
        assert_eq!(
            TriggerbotHeadMode::parse("false"),
            Some(TriggerbotHeadMode::Off)
        );

        let (config, unknown) = Config::parse(
            "triggerbot.head_mode = smart\n\
             triggerbot.micro_adjust = yes\n\
             triggerbot.micro_adjust_smooth = 4.5\n\
             triggerbot.micro_adjust_fov = 2.5\n",
        );
        assert!(unknown.is_empty());
        assert_eq!(config.triggerbot.head_mode, TriggerbotHeadMode::Smart);
        assert!(config.triggerbot.micro_adjust);
        assert_eq!(config.triggerbot.micro_adjust_smooth, 4.5);
        assert_eq!(config.triggerbot.micro_adjust_fov, 2.5);

        // The old boolean key keeps working.
        let (config, unknown) = Config::parse("triggerbot.head_only = yes\n");
        assert!(unknown.is_empty());
        assert_eq!(config.triggerbot.head_mode, TriggerbotHeadMode::On);
    }

    #[test]
    fn triggerbot_after_shot_mode_roundtrip() {
        for mode in [
            TriggerbotAfterShotMode::Off,
            TriggerbotAfterShotMode::Constant,
            TriggerbotAfterShotMode::Smart,
        ] {
            assert_eq!(TriggerbotAfterShotMode::parse(mode.as_str()), Some(mode));
        }
        assert_eq!(
            TriggerbotAfterShotMode::parse("spam"),
            Some(TriggerbotAfterShotMode::Off)
        );
        assert_eq!(
            TriggerbotAfterShotMode::parse("recoil"),
            Some(TriggerbotAfterShotMode::Smart)
        );
        assert_eq!(TriggerbotAfterShotMode::parse("bogus"), None);

        let (config, unknown) = Config::parse(
            "triggerbot.after_shot_mode = constant\n\
             triggerbot.after_shot_delay_ms = 400\n",
        );
        assert!(unknown.is_empty());
        assert_eq!(
            config.triggerbot.after_shot_mode,
            TriggerbotAfterShotMode::Constant
        );
        assert_eq!(config.triggerbot.after_shot_delay_ms, 400);
    }

    #[test]
    fn chams_color_mode_names_roundtrip() {
        for mode in [
            ChamsColorMode::Player,
            ChamsColorMode::Team,
            ChamsColorMode::Custom,
            ChamsColorMode::Visibility,
        ] {
            assert_eq!(ChamsColorMode::parse(mode.as_str()), Some(mode));
        }
        assert_eq!(
            ChamsColorMode::parse("player_or_team"),
            Some(ChamsColorMode::Player)
        );
        assert_eq!(
            ChamsColorMode::parse("visibility"),
            Some(ChamsColorMode::Visibility)
        );
        assert_eq!(ChamsColorMode::parse("bogus"), None);
    }

    #[test]
    fn chams_style_names_roundtrip() {
        for style in [
            ChamsStyle::Flat,
            ChamsStyle::Metallic,
            ChamsStyle::Glow,
            ChamsStyle::Texture,
            ChamsStyle::OtherModels,
        ] {
            assert_eq!(ChamsStyle::parse(style.as_str()), Some(style));
        }
        assert_eq!(ChamsStyle::parse("float"), Some(ChamsStyle::Flat));
        assert_eq!(ChamsStyle::parse("metalic"), Some(ChamsStyle::Metallic));
        assert_eq!(
            ChamsStyle::parse("r_drawothermodels"),
            Some(ChamsStyle::OtherModels)
        );
        assert_eq!(ChamsStyle::parse("bogus"), None);
    }

    #[test]
    fn saves_atomically_to_disk() {
        let mut path = std::env::temp_dir();
        path.push(format!(
            "ebolb-config-test-{}-{}.cfg",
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

    #[test]
    fn selects_and_creates_config_profiles() {
        let dir = std::env::temp_dir().join(format!(
            "ebolb-config-profiles-{}-{}",
            std::process::id(),
            mtime_key()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let default = Config {
            esp_enabled: true,
            ..Config::default()
        };
        default.save(&dir.join("default.cfg")).unwrap();
        let other = Config {
            aimbot: AimSettings {
                fov: 7.5,
                ..AimSettings::default()
            },
            ..Config::default()
        };
        other.save(&dir.join("other.cfg")).unwrap();

        let mut store = ConfigStore::open(Some(dir.join("default.cfg")));
        assert_eq!(store.names(), &["default".to_owned(), "other".to_owned()]);
        assert_eq!(store.active_name().as_deref(), Some("default"));
        assert!(store.get().esp_enabled);

        assert!(store.select("other"));
        assert_eq!(store.active_name().as_deref(), Some("other"));
        assert_eq!(store.get().aimbot.fov, 7.5);

        assert!(!store.select("../escape"));
        assert!(!store.select("missing"));

        assert!(store.create("new"));
        assert_eq!(store.active_name().as_deref(), Some("new"));
        assert!(store.names().iter().any(|name| name == "new"));
        let (created, unknown) = Config::load(&dir.join("new.cfg")).unwrap();
        assert!(unknown.is_empty());
        assert_eq!(created.aimbot.fov, 7.5);
        assert!(!store.create("new"));

        let _ = std::fs::remove_dir_all(dir);
    }
}
