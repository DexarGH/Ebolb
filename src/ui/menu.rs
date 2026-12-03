//! Immediate-mode menu for the features that actually exist.
//!
//! Every card is bound to a real [`Config`] field: the switch writes the same
//! key the runtime reads, sliders edit the real hue values and the colour-mode
//! picker cycles the real enum. There are no placeholder modules. Changes go
//! through [`Menu::changed`], which the window thread saves and hands to the
//! runtime on the next tick.
//!
//! Layout is drawn on the [`Surface`] trait so the same code rasterizes into
//! the menu window. Transitions (tab switch, switch knob) are animated from the
//! frame delta; the window thread redraws at ~30 Hz while the menu is open.

use std::time::Instant;

use super::draw::{
    ease_out, lerp, Surface, ACCENT, BORDER, MUTED, SURFACE, SURFACE_HOVER, TEXT, TITLE_BG,
    WINDOW_BG,
};
use super::font;
use super::UiStatus;
use crate::config::{AimHotkey, AimKeyMode, AimTargetingMode, Config, GlowColorMode, GlowSettings};

pub const WIDTH: usize = 780;
pub const HEIGHT: usize = 700;

const HEADER_H: i32 = 56;
const PAD: i32 = 16;
const GAP: i32 = 12;
const CARD_H: i32 = 104;
const COLS: usize = 3;
pub const DETACHED_W: i32 = 288;
pub const PANEL_RADIUS: i32 = 12;
pub const RADIUS: i32 = 14;
const SWITCH_W: i32 = 38;
const SWITCH_H: i32 = 20;

/// Card background while a module is on: a quiet tint, not a solid accent fill.
const CARD_ON: [u8; 3] = [31, 26, 47];
const CARD_ON_BORDER: [u8; 3] = [88, 62, 130];
const TAB_ON: [u8; 3] = [42, 32, 62];
const PANEL_BG: [u8; 3] = [17, 17, 25];
const PANEL_HEADER: [u8; 3] = [36, 28, 54];
const HINT: [u8; 3] = [92, 97, 112];

/// Which real config value a control edits.
#[derive(Clone, Copy)]
enum Target {
    BombTimerEnabled,
    BombTimerShowDefuse,
    PlantAlertEnabled,
    EspEnabled,
    DebugEnabled,
    AimbotEnabled,
    AimbotFriendlies,
    AimbotFlashCheck,
    AimbotVisibility,
    AimbotFov,
    AimbotSmooth,
    AimbotInertia,
    AimbotPitchScale,
    AimbotYawScale,
    AimbotPrediction,
    AimbotStartBullet,
    AimbotTargeting,
    AimbotKeyMode,
    AimbotHotkey,
    AimbotFovCircle,
    TriggerbotEnabled,
    TriggerbotFriendlies,
    TriggerbotHeadOnly,
    TriggerbotFlashCheck,
    TriggerbotScopeCheck,
    TriggerbotVelocityCheck,
    TriggerbotDelayMin,
    TriggerbotDelayMax,
    TriggerbotShotDuration,
    TriggerbotKeyMode,
    TriggerbotHotkey,
    RcsEnabled,
    RcsPitch,
    RcsYaw,
    RcsSmooth,
    RcsAcceleration,
    RcsAccelPitch,
    RcsAccelYaw,
    Glow { outline: bool, field: GlowField },
}

/// Fields of one [`GlowSettings`] block.
#[derive(Clone, Copy, PartialEq, Eq)]
enum GlowField {
    Enabled,
    OnlyEnemies,
    ColorMode,
    PlayerBlue,
    PlayerGreen,
    PlayerYellow,
    PlayerOrange,
    PlayerPurple,
    TeamT,
    TeamCt,
    LowHealth,
    HighHealth,
    Ally,
    Enemy,
}

impl Target {
    fn glow(&self) -> Option<(bool, GlowField)> {
        match *self {
            Target::Glow { outline, field } => Some((outline, field)),
            _ => None,
        }
    }

    fn glow_ref<'a>(&self, config: &'a Config) -> Option<(&'a GlowSettings, GlowField)> {
        let (outline, field) = self.glow()?;
        let settings = if outline {
            &config.outline_glow
        } else {
            &config.model_glow
        };
        Some((settings, field))
    }

    fn flag(&self, config: &Config) -> Option<bool> {
        match *self {
            Target::BombTimerEnabled => Some(config.bomb_timer_enabled),
            Target::BombTimerShowDefuse => Some(config.bomb_timer_show_defuse_countdown),
            Target::PlantAlertEnabled => Some(config.bomb_plant_alert_enabled),
            Target::EspEnabled => Some(config.esp_enabled),
            Target::DebugEnabled => Some(config.debug_enabled),
            Target::AimbotEnabled => Some(config.aimbot_enabled),
            Target::AimbotFriendlies => Some(config.aimbot.target_friendlies),
            Target::AimbotFlashCheck => Some(config.aimbot.flash_check),
            Target::AimbotVisibility => Some(config.aimbot.visibility_check),
            Target::AimbotFovCircle => Some(config.aimbot.fov_circle),
            Target::TriggerbotEnabled => Some(config.triggerbot.enabled),
            Target::TriggerbotFriendlies => Some(config.triggerbot.target_friendlies),
            Target::TriggerbotHeadOnly => Some(config.triggerbot.head_only),
            Target::TriggerbotFlashCheck => Some(config.triggerbot.flash_check),
            Target::TriggerbotScopeCheck => Some(config.triggerbot.scope_check),
            Target::TriggerbotVelocityCheck => Some(config.triggerbot.velocity_check),
            Target::RcsEnabled => Some(config.rcs.enabled),
            Target::AimbotFov
            | Target::AimbotSmooth
            | Target::AimbotInertia
            | Target::AimbotPitchScale
            | Target::AimbotYawScale
            | Target::AimbotPrediction
            | Target::AimbotStartBullet
            | Target::AimbotTargeting
            | Target::AimbotKeyMode
            | Target::AimbotHotkey
            | Target::TriggerbotDelayMin
            | Target::TriggerbotDelayMax
            | Target::TriggerbotShotDuration
            | Target::TriggerbotKeyMode
            | Target::TriggerbotHotkey
            | Target::RcsPitch
            | Target::RcsYaw
            | Target::RcsSmooth
            | Target::RcsAcceleration
            | Target::RcsAccelPitch
            | Target::RcsAccelYaw => None,
            Target::Glow { .. } => {
                let (settings, field) = self.glow_ref(config)?;
                match field {
                    GlowField::Enabled => Some(settings.enabled),
                    GlowField::OnlyEnemies => Some(settings.only_enemies),
                    _ => None,
                }
            }
        }
    }

    fn set_flag(&self, config: &mut Config, value: bool) {
        match *self {
            Target::BombTimerEnabled => config.bomb_timer_enabled = value,
            Target::BombTimerShowDefuse => config.bomb_timer_show_defuse_countdown = value,
            Target::PlantAlertEnabled => config.bomb_plant_alert_enabled = value,
            Target::EspEnabled => config.esp_enabled = value,
            Target::DebugEnabled => config.debug_enabled = value,
            Target::AimbotEnabled => config.aimbot_enabled = value,
            Target::AimbotFriendlies => config.aimbot.target_friendlies = value,
            Target::AimbotFlashCheck => config.aimbot.flash_check = value,
            Target::AimbotVisibility => config.aimbot.visibility_check = value,
            Target::AimbotFovCircle => config.aimbot.fov_circle = value,
            Target::TriggerbotEnabled => config.triggerbot.enabled = value,
            Target::TriggerbotFriendlies => config.triggerbot.target_friendlies = value,
            Target::TriggerbotHeadOnly => config.triggerbot.head_only = value,
            Target::TriggerbotFlashCheck => config.triggerbot.flash_check = value,
            Target::TriggerbotScopeCheck => config.triggerbot.scope_check = value,
            Target::TriggerbotVelocityCheck => config.triggerbot.velocity_check = value,
            Target::RcsEnabled => config.rcs.enabled = value,
            Target::AimbotFov
            | Target::AimbotSmooth
            | Target::AimbotInertia
            | Target::AimbotPitchScale
            | Target::AimbotYawScale
            | Target::AimbotPrediction
            | Target::AimbotStartBullet
            | Target::AimbotTargeting
            | Target::AimbotKeyMode
            | Target::AimbotHotkey
            | Target::TriggerbotDelayMin
            | Target::TriggerbotDelayMax
            | Target::TriggerbotShotDuration
            | Target::TriggerbotKeyMode
            | Target::TriggerbotHotkey
            | Target::RcsPitch
            | Target::RcsYaw
            | Target::RcsSmooth
            | Target::RcsAcceleration
            | Target::RcsAccelPitch
            | Target::RcsAccelYaw => {}
            Target::Glow { outline, field } => {
                let settings = if outline {
                    &mut config.outline_glow
                } else {
                    &mut config.model_glow
                };
                match field {
                    GlowField::Enabled => settings.enabled = value,
                    GlowField::OnlyEnemies => settings.only_enemies = value,
                    _ => {}
                }
            }
        }
    }

    fn number(&self, config: &Config) -> Option<f32> {
        match *self {
            Target::AimbotFov => Some(config.aimbot.fov),
            Target::AimbotSmooth => Some(config.aimbot.smooth),
            Target::AimbotInertia => Some(config.aimbot.inertia),
            Target::AimbotPitchScale => Some(config.aimbot.pitch_scale),
            Target::AimbotYawScale => Some(config.aimbot.yaw_scale),
            Target::AimbotPrediction => Some(config.aimbot.prediction_time),
            Target::AimbotStartBullet => Some(config.aimbot.start_bullet as f32),
            Target::TriggerbotDelayMin => Some(config.triggerbot.delay_min_ms as f32),
            Target::TriggerbotDelayMax => Some(config.triggerbot.delay_max_ms as f32),
            Target::TriggerbotShotDuration => Some(config.triggerbot.shot_duration_ms as f32),
            Target::RcsPitch => Some(config.rcs.strength_pitch),
            Target::RcsYaw => Some(config.rcs.strength_yaw),
            Target::RcsSmooth => Some(config.rcs.smooth),
            Target::RcsAcceleration => Some(config.rcs.acceleration),
            Target::RcsAccelPitch => Some(config.rcs.accel_pitch),
            Target::RcsAccelYaw => Some(config.rcs.accel_yaw),
            _ => None,
        }
    }

    fn set_number(&self, config: &mut Config, value: f32) {
        match *self {
            Target::AimbotFov => config.aimbot.fov = value.clamp(0.0, 180.0),
            Target::AimbotSmooth => config.aimbot.smooth = value.clamp(0.0, 19.0),
            Target::AimbotInertia => config.aimbot.inertia = value.clamp(0.0, 1.0),
            Target::AimbotPitchScale => config.aimbot.pitch_scale = value.clamp(0.0, 2.0),
            Target::AimbotYawScale => config.aimbot.yaw_scale = value.clamp(0.0, 2.0),
            Target::AimbotPrediction => config.aimbot.prediction_time = value.clamp(0.0, 0.25),
            Target::AimbotStartBullet => config.aimbot.start_bullet = value.max(0.0) as i32,
            Target::TriggerbotDelayMin => {
                config.triggerbot.delay_min_ms = value.clamp(0.0, 5_000.0) as u64
            }
            Target::TriggerbotDelayMax => {
                config.triggerbot.delay_max_ms = value.clamp(0.0, 5_000.0) as u64
            }
            Target::TriggerbotShotDuration => {
                config.triggerbot.shot_duration_ms = value.clamp(0.0, 5_000.0) as u64
            }
            Target::RcsPitch => config.rcs.strength_pitch = value.clamp(0.0, 1.0),
            Target::RcsYaw => config.rcs.strength_yaw = value.clamp(0.0, 1.0),
            Target::RcsSmooth => config.rcs.smooth = value.clamp(1.0, 20.0),
            Target::RcsAcceleration => config.rcs.acceleration = value.clamp(0.0, 2.0),
            Target::RcsAccelPitch => config.rcs.accel_pitch = value.clamp(0.05, 4.0),
            Target::RcsAccelYaw => config.rcs.accel_yaw = value.clamp(0.05, 4.0),
            _ => {}
        }
    }

    fn aim_targeting(&self, config: &Config) -> Option<AimTargetingMode> {
        matches!(*self, Target::AimbotTargeting).then_some(config.aimbot.targeting_mode)
    }

    fn set_aim_targeting(&self, config: &mut Config, value: AimTargetingMode) {
        if matches!(*self, Target::AimbotTargeting) {
            config.aimbot.targeting_mode = value;
        }
    }

    fn aim_key_mode(&self, config: &Config) -> Option<AimKeyMode> {
        match *self {
            Target::AimbotKeyMode => Some(config.aimbot.mode),
            Target::TriggerbotKeyMode => Some(config.triggerbot.mode),
            _ => None,
        }
    }

    fn set_aim_key_mode(&self, config: &mut Config, value: AimKeyMode) {
        match *self {
            Target::AimbotKeyMode => config.aimbot.mode = value,
            Target::TriggerbotKeyMode => config.triggerbot.mode = value,
            _ => {}
        }
    }

    fn aim_hotkey(&self, config: &Config) -> Option<AimHotkey> {
        match *self {
            Target::AimbotHotkey => Some(config.aimbot.hotkey),
            Target::TriggerbotHotkey => Some(config.triggerbot.hotkey),
            _ => None,
        }
    }

    fn set_aim_hotkey(&self, config: &mut Config, value: AimHotkey) {
        match *self {
            Target::AimbotHotkey => config.aimbot.hotkey = value,
            Target::TriggerbotHotkey => config.triggerbot.hotkey = value,
            _ => {}
        }
    }

    fn hue(&self, config: &Config) -> Option<u16> {
        let (settings, field) = self.glow_ref(config)?;
        match field {
            GlowField::PlayerBlue => Some(settings.player_blue_hue),
            GlowField::PlayerGreen => Some(settings.player_green_hue),
            GlowField::PlayerYellow => Some(settings.player_yellow_hue),
            GlowField::PlayerOrange => Some(settings.player_orange_hue),
            GlowField::PlayerPurple => Some(settings.player_purple_hue),
            GlowField::TeamT => Some(settings.team_t_hue),
            GlowField::TeamCt => Some(settings.team_ct_hue),
            GlowField::LowHealth => Some(settings.low_health_hue),
            GlowField::HighHealth => Some(settings.high_health_hue),
            GlowField::Ally => Some(settings.ally_hue),
            GlowField::Enemy => Some(settings.enemy_hue),
            _ => None,
        }
    }

    fn set_hue(&self, config: &mut Config, value: u16) {
        let Some((outline, field)) = self.glow() else {
            return;
        };
        let settings = if outline {
            &mut config.outline_glow
        } else {
            &mut config.model_glow
        };
        let value = value % 360;
        match field {
            GlowField::PlayerBlue => settings.player_blue_hue = value,
            GlowField::PlayerGreen => settings.player_green_hue = value,
            GlowField::PlayerYellow => settings.player_yellow_hue = value,
            GlowField::PlayerOrange => settings.player_orange_hue = value,
            GlowField::PlayerPurple => settings.player_purple_hue = value,
            GlowField::TeamT => settings.team_t_hue = value,
            GlowField::TeamCt => settings.team_ct_hue = value,
            GlowField::LowHealth => settings.low_health_hue = value,
            GlowField::HighHealth => settings.high_health_hue = value,
            GlowField::Ally => settings.ally_hue = value,
            GlowField::Enemy => settings.enemy_hue = value,
            _ => {}
        }
    }

    fn mode(&self, config: &Config) -> Option<GlowColorMode> {
        let (settings, field) = self.glow_ref(config)?;
        (field == GlowField::ColorMode).then_some(settings.color_mode)
    }

    fn set_mode(&self, config: &mut Config, value: GlowColorMode) {
        let Some((outline, field)) = self.glow() else {
            return;
        };
        if field != GlowField::ColorMode {
            return;
        }
        let settings = if outline {
            &mut config.outline_glow
        } else {
            &mut config.model_glow
        };
        settings.color_mode = value;
    }
}

const COLOR_MODES: [(GlowColorMode, &str); 4] = [
    (GlowColorMode::PlayerOrTeamColor, "Цвет игрока / команды"),
    (GlowColorMode::TeamColor, "Цвет команды"),
    (GlowColorMode::HealthBased, "По здоровью"),
    (GlowColorMode::EnemyAlly, "Свой / Враг"),
];

#[derive(Clone, Copy)]
enum SettingKind {
    Flag,
    Hue,
    Mode,
    Number {
        min: i32,
        max: i32,
        scale: f32,
        decimals: usize,
        suffix: &'static str,
    },
    AimTargeting,
    AimKeyMode,
    AimHotkey,
}

#[derive(Clone, Copy)]
struct Setting {
    label: &'static str,
    kind: SettingKind,
    target: Target,
}

#[derive(Clone)]
struct Module {
    id: &'static str,
    name: &'static str,
    desc: &'static str,
    /// Config keys the card edits, shown so it is obvious what it touches.
    keys: &'static str,
    toggle: Target,
    settings: Vec<Setting>,
}

impl Module {
    fn enabled(&self, config: &Config) -> bool {
        self.toggle.flag(config).unwrap_or(false)
    }
}

#[derive(Clone)]
struct Detached {
    id: &'static str,
    /// Position in the menu window's coordinate space. Panels are separate
    /// windows, so these may point outside the menu rectangle.
    x: i32,
    y: i32,
}

#[derive(Clone, Copy)]
enum Kind {
    Button,
    Slider { min: i32, max: i32 },
}

#[derive(Clone, Copy)]
struct Widget {
    id: u64,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    kind: Kind,
}

struct Interaction {
    clicked: bool,
    drag_value: Option<i32>,
}

pub struct Menu {
    pub config: Config,
    tabs: Vec<String>,
    active_tab: usize,
    modules: Vec<Vec<Module>>,
    detached: Vec<Detached>,
    mouse_x: i32,
    mouse_y: i32,
    mouse_down: bool,
    pressed: bool,
    released: bool,
    right_click_pending: bool,
    right_click_x: i32,
    right_click_y: i32,
    active: Option<u64>,
    widgets: Vec<Widget>,
    next_id: u64,
    hotkey: u32,
    window_x: i32,
    window_y: i32,
    dragging: Option<(i32, i32)>,
    detached_drag: Option<(usize, i32, i32)>,
    /// 0..1 transition after changing the tab; drives the slide + fade.
    content_t: f32,
    /// 0..1 animation per module switch, keyed by module id.
    switch_anim: Vec<(&'static str, f32)>,
    last_frame: Instant,
    pub changed: bool,
    pub close_requested: bool,
    /// Settings panel whose close button was clicked this frame.
    closed_panel: Option<&'static str>,
    /// Multi-option setting currently expanded in a detached panel.
    open_choice: Option<String>,
    /// True while waiting for the user to press a key/mouse button for the aimbot bind.
    binding_hotkey: bool,
    /// Which target's hotkey is currently being bound.
    binding_target: Option<Target>,
}

impl Menu {
    pub fn new(config: Config, hotkey: u32, window_x: i32, window_y: i32) -> Self {
        let (tabs, modules) = build_modules();
        Self {
            config,
            tabs,
            active_tab: 0,
            modules,
            detached: Vec::new(),
            mouse_x: -1,
            mouse_y: -1,
            mouse_down: false,
            pressed: false,
            released: false,
            right_click_pending: false,
            right_click_x: 0,
            right_click_y: 0,
            active: None,
            widgets: Vec::new(),
            next_id: 1,
            hotkey,
            window_x,
            window_y,
            dragging: None,
            detached_drag: None,
            content_t: 0.0,
            switch_anim: Vec::new(),
            last_frame: Instant::now(),
            changed: false,
            close_requested: false,
            closed_panel: None,
            open_choice: None,
            binding_hotkey: false,
            binding_target: None,
        }
    }

    /// Restarts the enter transition, used when the window becomes visible.
    pub fn restart_transition(&mut self) {
        self.content_t = 0.0;
        self.last_frame = Instant::now();
    }

    pub fn hotkey(&self) -> u32 {
        self.hotkey
    }

    pub fn is_hotkey(&self, code: u32) -> bool {
        self.hotkey != 0 && code == self.hotkey
    }

    pub fn is_binding_hotkey(&self) -> bool {
        self.binding_hotkey
    }

    pub fn cancel_binding_hotkey(&mut self) {
        self.binding_hotkey = false;
        self.binding_target = None;
    }

    pub fn handle_event(&mut self, event: super::x11::InputEvent) -> Option<(i32, i32)> {
        match event.kind {
            // Key presses are not handled here: INSERT is read from SDL / the
            // root grab, and a KeyPress carries no usable pointer position.
            2 => {}
            4 => {
                self.mouse_x = event.x;
                self.mouse_y = event.y;
                if event.code == 1 {
                    self.pressed = true;
                    self.mouse_down = true;
                    // A press on a panel header drags that panel. The panel is
                    // its own window, but its press is translated into menu
                    // coordinates before it gets here (see `drain_panel_events`).
                    for (i, d) in self.detached.iter().enumerate() {
                        if self.mouse_x >= d.x
                            && self.mouse_x < d.x + DETACHED_W
                            && self.mouse_y >= d.y
                            && self.mouse_y < d.y + 36
                        {
                            self.detached_drag = Some((i, self.mouse_x - d.x, self.mouse_y - d.y));
                            break;
                        }
                    }
                }
                if event.code == 3 {
                    self.right_click_pending = true;
                    self.right_click_x = self.mouse_x;
                    self.right_click_y = self.mouse_y;
                }
            }
            5 => {
                if event.code == 1 {
                    self.released = true;
                    self.mouse_down = false;
                    self.detached_drag = None;
                }
            }
            6 => {
                self.mouse_x = event.x;
                self.mouse_y = event.y;
                if let Some((i, ox, oy)) = self.detached_drag {
                    // Panels may be dragged anywhere on the screen: their
                    // position is relative to the menu window, so the bounds
                    // are the screen, not the menu rectangle.
                    let (screen_w, screen_h) = super::screen_size().unwrap_or((1920, 1080));
                    let min_x = 8 - self.window_x;
                    let max_x = (screen_w as i32 - DETACHED_W - 8 - self.window_x).max(min_x);
                    let min_y = 8 - self.window_y;
                    let max_y = (screen_h as i32 - 80 - self.window_y).max(min_y);
                    if let Some(d) = self.detached.get_mut(i) {
                        d.x = (self.mouse_x - ox).clamp(min_x, max_x);
                        d.y = (self.mouse_y - oy).clamp(min_y, max_y);
                    }
                }
            }
            _ => {}
        }
        self.dragging
            .map(|(dx, dy)| (event.root_x - dx, event.root_y - dy))
    }

    pub fn begin_drag(&mut self, x: i32, y: i32, root_x: i32, root_y: i32) {
        if self.mouse_y >= HEADER_H {
            return;
        }
        self.dragging = Some((root_x - x, root_y - y));
    }

    pub fn end_drag(&mut self) {
        self.dragging = None;
        self.detached_drag = None;
    }

    pub fn set_origin(&mut self, x: i32, y: i32) {
        self.window_x = x;
        self.window_y = y;
    }

    pub fn origin(&self) -> (i32, i32) {
        (self.window_x, self.window_y)
    }

    pub fn set_input(
        &mut self,
        mouse_x: i32,
        mouse_y: i32,
        down: bool,
        pressed: bool,
        released: bool,
    ) {
        self.mouse_x = mouse_x;
        self.mouse_y = mouse_y;
        self.mouse_down = down;
        self.pressed = pressed;
        self.released = released;
    }

    pub fn draw(&mut self, canvas: &mut dyn Surface, _status: &UiStatus) {
        self.widgets.clear();
        self.next_id = 1;
        if let Some(hotkey) = super::take_bound_hotkey() {
            if let Some(target) = self.binding_target {
                target.set_aim_hotkey(&mut self.config, hotkey);
            } else {
                self.config.aimbot.hotkey = hotkey;
            }
            self.changed = true;
            self.binding_hotkey = false;
            self.binding_target = None;
        }

        let now = Instant::now();
        let dt = now
            .duration_since(self.last_frame)
            .as_secs_f32()
            .clamp(0.0, 0.1);
        self.last_frame = now;
        self.content_t = (self.content_t + dt / 0.16).min(1.0);

        let states: Vec<(&'static str, f32)> = self
            .modules
            .iter()
            .flatten()
            .map(|m| (m.id, if m.enabled(&self.config) { 1.0 } else { 0.0 }))
            .collect();
        for (id, target) in states {
            if !self.switch_anim.iter().any(|(key, _)| *key == id) {
                self.switch_anim.push((id, target));
            }
            if let Some((_, value)) = self.switch_anim.iter_mut().find(|(key, _)| *key == id) {
                let step = dt / 0.12;
                if *value < target {
                    *value = (*value + step).min(target);
                } else if *value > target {
                    *value = (*value - step).max(target);
                }
            }
        }

        let ease = ease_out(self.content_t);
        let content_off = ((1.0 - ease) * 14.0).round() as i32;
        let fade = |color: [u8; 3]| lerp(WINDOW_BG, color, ease);

        canvas.clear(WINDOW_BG);
        canvas.rect(0, 0, WIDTH as i32, HEIGHT as i32, RADIUS, WINDOW_BG, BORDER);

        // Header: rounded on top, square along the divider.
        let header_round = RADIUS - 1;
        canvas.rect_filled(1, 1, WIDTH as i32 - 2, HEADER_H - 1, header_round, TITLE_BG);
        canvas.rect_filled(
            1,
            HEADER_H - header_round,
            WIDTH as i32 - 2,
            header_round,
            0,
            TITLE_BG,
        );
        canvas.line(0, HEADER_H, WIDTH as i32, 1, BORDER);

        // Brand.
        let brand_y = text_y(0, HEADER_H);
        canvas.rect_filled(PAD, brand_y + 5, 8, 8, 4, ACCENT);
        canvas.text(PAD + 16, brand_y, "VOID.RS", TEXT);
        let badge_x = PAD + 16 + font::text_width("VOID.RS") as i32 + 10;
        canvas.rect(badge_x, (HEADER_H - 18) / 2, 64, 18, 5, SURFACE, BORDER);
        canvas.text(
            badge_x + 7,
            text_y((HEADER_H - 18) / 2, 18),
            "imgui-rs",
            MUTED,
        );

        // Tabs.
        let mut tab_x = badge_x + 64 + 14;
        for index in 0..self.tabs.len() {
            let name = self.tabs[index].clone();
            let width = font::text_width(&name) as i32 + 26;
            let tab_y = 12;
            let tab_h = HEADER_H - 24;
            let active = self.active_tab == index;
            let hovered = self.hovered(tab_x, tab_y, width, tab_h);
            if active {
                canvas.rect_filled(tab_x, tab_y, width, tab_h, 7, TAB_ON);
            } else if hovered {
                canvas.rect_filled(tab_x, tab_y, width, tab_h, 7, SURFACE_HOVER);
            }
            canvas.text(
                tab_x + 13,
                text_y(tab_y, tab_h),
                &name,
                if active { TEXT } else { MUTED },
            );
            if active {
                canvas.rect_filled(tab_x + 13, tab_y + tab_h - 3, width - 26, 2, 1, ACCENT);
            }
            if self.button_at(tab_x, tab_y, width, tab_h) && !active {
                self.active_tab = index;
                self.content_t = 0.0;
            }
            tab_x += width + 4;
        }

        // INS toggle.
        let ins_w = 46;
        let ins_h = 26;
        let ins_x = WIDTH as i32 - PAD - ins_w;
        let ins_y = (HEADER_H - ins_h) / 2;
        canvas.rect(ins_x, ins_y, ins_w, ins_h, 6, SURFACE, BORDER);
        canvas.text(
            ins_x + (ins_w - font::text_width("INS") as i32) / 2,
            text_y(ins_y, ins_h),
            "INS",
            MUTED,
        );
        if self.button_at(ins_x, ins_y, ins_w, ins_h) {
            self.close_requested = true;
        }

        let grid_top = HEADER_H + PAD + content_off;
        let card_w = (WIDTH as i32 - PAD * 2 - (COLS as i32 - 1) * GAP) / COLS as i32;

        // Right click toggles a detached settings panel for cards that have
        // settings (there is nothing to detach otherwise).
        if self.right_click_pending {
            self.right_click_pending = false;
            let (rx, ry) = (self.right_click_x, self.right_click_y);
            let mut hit: Option<(usize, &'static str)> = None;
            for (index, module) in self.modules[self.active_tab].iter().enumerate() {
                if module.settings.is_empty() {
                    continue;
                }
                let cx = PAD + (index % COLS) as i32 * (card_w + GAP);
                let cy = grid_top + (index / COLS) as i32 * (CARD_H + GAP);
                if rx >= cx && rx < cx + card_w && ry >= cy && ry < cy + CARD_H {
                    hit = Some((index, module.id));
                    break;
                }
            }
            if let Some((index, id)) = hit {
                if let Some(pos) = self.detached.iter().position(|d| d.id == id) {
                    self.detached.remove(pos);
                } else {
                    // Place the panel beside the menu; it is a separate window
                    // and can then be dragged anywhere on the screen.
                    let (screen_w, screen_h) = super::screen_size().unwrap_or((1920, 1080));
                    let offset = (self.detached.len() as i32 * 28).min(200);
                    let wanted = if index % COLS == 0 {
                        -(DETACHED_W + 8)
                    } else {
                        WIDTH as i32 + 8
                    };
                    let min_x = 8 - self.window_x;
                    let max_x = (screen_w as i32 - DETACHED_W - 8 - self.window_x).max(min_x);
                    let x = wanted.clamp(min_x, max_x);
                    let min_y = 8 - self.window_y;
                    let panel_h = self.panel_height(id).unwrap_or(460);
                    let max_y = (screen_h as i32 - panel_h - 8 - self.window_y).max(min_y);
                    let y = (HEADER_H + 24 + offset).clamp(min_y, max_y);
                    self.detached.push(Detached { id, x, y });
                }
            }
        }

        let modules = self.modules[self.active_tab].clone();
        for (index, module) in modules.iter().enumerate() {
            let cx = PAD + (index % COLS) as i32 * (card_w + GAP);
            let cy = grid_top + (index / COLS) as i32 * (CARD_H + GAP);
            let on = module.enabled(&self.config);
            let anim = self
                .switch_anim
                .iter()
                .find(|(id, _)| *id == module.id)
                .map(|(_, value)| *value)
                .unwrap_or(if on { 1.0 } else { 0.0 });
            let hovered = self.hovered(cx, cy, card_w, CARD_H);

            let mut fill = lerp(SURFACE, CARD_ON, anim);
            if hovered {
                fill = lerp(fill, SURFACE_HOVER, 0.35);
            }
            let border = lerp(BORDER, CARD_ON_BORDER, anim);
            canvas.rect(cx, cy, card_w, CARD_H, 12, fade(fill), fade(border));

            let text_w = card_w - 32 - SWITCH_W - 10;
            canvas.text_fit(cx + 16, cy + 18, text_w, module.name, fade(TEXT));
            canvas.text_fit(cx + 16, cy + 40, card_w - 32, module.desc, fade(MUTED));

            // Bottom line: the config keys the card touches, or the right
            // click hint while the card is hovered.
            let hint = if module.settings.is_empty() {
                ""
            } else if self.detached.iter().any(|d| d.id == module.id) {
                "ПКМ: открыто"
            } else {
                "ПКМ: настройки"
            };
            if hovered && !hint.is_empty() {
                canvas.text(cx + 16, cy + CARD_H - 26, hint, fade(ACCENT));
            } else {
                canvas.text_fit(
                    cx + 16,
                    cy + CARD_H - 26,
                    card_w - 32,
                    module.keys,
                    fade(HINT),
                );
            }

            // Switch.
            let switch_x = cx + card_w - 16 - SWITCH_W;
            let switch_y = cy + 16;
            canvas.rect_filled(
                switch_x,
                switch_y,
                SWITCH_W,
                SWITCH_H,
                SWITCH_H / 2,
                fade(lerp(SURFACE_HOVER, ACCENT, anim)),
            );
            let travel = SWITCH_W - 6 - 14;
            let knob_x = switch_x + 3 + (travel as f32 * anim).round() as i32;
            canvas.rect_filled(
                knob_x,
                switch_y + 3,
                14,
                SWITCH_H - 6,
                7,
                fade(lerp(MUTED, [255, 255, 255], anim)),
            );

            let id = self.reserve_id();
            let widget = Widget {
                id,
                x: cx,
                y: cy,
                w: card_w,
                h: CARD_H,
                kind: Kind::Button,
            };
            if self.interact(widget).clicked {
                let value = module.enabled(&self.config);
                module.toggle.set_flag(&mut self.config, !value);
                self.changed = true;
            }
        }

        // Footer hints.
        let hint_y = HEIGHT as i32 - 30;
        canvas.text_muted(PAD, hint_y, "ЛКМ: вкл/выкл");
        let middle = "ПКМ: настройки карточки";
        canvas.text_muted(
            WIDTH as i32 / 2 - font::text_width(middle) as i32 / 2,
            hint_y,
            middle,
        );
        let right = "INSERT: скрыть меню";
        canvas.text(
            WIDTH as i32 - font::text_width(right) as i32 - PAD,
            hint_y,
            right,
            MUTED,
        );
    }

    /// Clears the one-frame input edges. Called after the panels were drawn,
    /// because they interact after the menu itself has been rasterized.
    pub fn end_frame(&mut self) {
        self.pressed = false;
        self.released = false;
    }

    /// Geometry `(id, x, y, width, height)` of every detached panel, in
    /// menu-window coordinates. Panels are separate X11 windows so they can be
    /// dragged anywhere, which is why these coordinates may lie outside the
    /// menu rectangle.
    pub fn panel_rects(&self) -> Vec<(&'static str, i32, i32, i32, i32)> {
        self.detached
            .iter()
            .filter_map(|panel| {
                self.panel_height(panel.id)
                    .map(|height| (panel.id, panel.x, panel.y, DETACHED_W, height))
            })
            .collect()
    }

    /// Height of a settings panel, derived from the rows it shows.
    pub fn panel_height(&self, id: &str) -> Option<i32> {
        let module = self
            .modules
            .iter()
            .flatten()
            .find(|module| module.id == id)?;
        let rows: i32 = module.settings.iter().map(|s| setting_height(s.kind)).sum();
        let extra = if let Some(open) = &self.open_choice {
            module
                .settings
                .iter()
                .find_map(|setting| {
                    if format!("{}::{}", module.id, setting.label) != *open {
                        return None;
                    }
                    let count = match setting.kind {
                        SettingKind::AimTargeting | SettingKind::AimKeyMode => 2,
                        SettingKind::Mode => COLOR_MODES.len(),
                        _ => 0,
                    };
                    Some(count as i32 * 24)
                })
                .unwrap_or(0)
        } else {
            0
        };
        Some(rows + 24 + 40 + extra)
    }

    pub fn take_closed_panel(&mut self) -> Option<&'static str> {
        self.closed_panel.take()
    }

    pub fn remove_panel(&mut self, id: &str) {
        self.detached.retain(|panel| panel.id != id);
        if self.open_choice.as_ref().map(|key| key.starts_with(id)).unwrap_or(false) {
            self.open_choice = None;
        }
        self.binding_hotkey = false;
        self.binding_target = None;
    }

    /// Draws one detached settings panel into its own window.
    ///
    /// The surface is local to the panel window, while widget hit boxes stay in
    /// menu coordinates (`ox`/`oy`), so the shared input handling works for a
    /// panel floating anywhere on the screen.
    pub fn draw_panel(&mut self, id: &str, canvas: &mut dyn Surface) {
        let Some(module) = self
            .modules
            .iter()
            .flatten()
            .find(|module| module.id == id)
            .cloned()
        else {
            return;
        };
        let Some(height) = self.panel_height(id) else {
            return;
        };
        let Some((ox, oy)) = self
            .detached
            .iter()
            .find(|panel| panel.id == id)
            .map(|panel| (panel.x, panel.y))
        else {
            return;
        };

        canvas.clear(PANEL_BG);
        canvas.rect(0, 0, DETACHED_W, height, PANEL_RADIUS, PANEL_BG, BORDER);
        let head_round = PANEL_RADIUS - 1;
        canvas.rect_filled(1, 1, DETACHED_W - 2, 36, head_round, PANEL_HEADER);
        canvas.rect_filled(
            1,
            36 - head_round,
            DETACHED_W - 2,
            head_round,
            0,
            PANEL_HEADER,
        );
        canvas.rect_filled(15, 15, 7, 7, 4, ACCENT);
        canvas.text_fit(28, 9, DETACHED_W - 64, module.name, TEXT);

        let close_x = DETACHED_W - 30;
        let close_hover = self.hovered(ox + close_x, oy + 9, 20, 18);
        canvas.rect_filled(
            close_x,
            9,
            20,
            18,
            5,
            if close_hover {
                SURFACE_HOVER
            } else {
                PANEL_HEADER
            },
        );
        canvas.text(close_x + 6, 10, "x", MUTED);
        let close_id = self.reserve_id();
        if self
            .interact(Widget {
                id: close_id,
                x: ox + close_x,
                y: oy + 9,
                w: 20,
                h: 18,
                kind: Kind::Button,
            })
            .clicked
        {
            self.closed_panel = Some(module.id);
        }

        let mut by = 46;
        for setting in &module.settings {
            let choice_key = format!("{}::{}", module.id, setting.label);
            match setting.kind {
                SettingKind::Flag => {
                    let value = setting.target.flag(&self.config).unwrap_or(false);
                    let anim = if value { 1.0 } else { 0.0 };
                    let row_w = DETACHED_W - 28;
                    let row_h = 26;
                    let hovered = self.hovered(ox + 14, oy + by, row_w, row_h);
                    if hovered {
                        canvas.rect_filled(14, by, row_w, row_h, 6, SURFACE);
                    }
                    canvas.text_fit(
                        20,
                        text_y(by, row_h),
                        row_w - 30 - SWITCH_W,
                        setting.label,
                        if hovered { TEXT } else { MUTED },
                    );
                    let sx = 14 + row_w - 6 - SWITCH_W;
                    let sy = by + (row_h - SWITCH_H) / 2;
                    canvas.rect_filled(
                        sx,
                        sy,
                        SWITCH_W,
                        SWITCH_H,
                        SWITCH_H / 2,
                        lerp(SURFACE_HOVER, ACCENT, anim),
                    );
                    let travel = SWITCH_W - 6 - 14;
                    canvas.rect_filled(
                        sx + 3 + (travel as f32 * anim).round() as i32,
                        sy + 3,
                        14,
                        SWITCH_H - 6,
                        7,
                        lerp(MUTED, [255, 255, 255], anim),
                    );
                    let widget = self.reserve_id();
                    if self
                        .interact(Widget {
                            id: widget,
                            x: ox + 14,
                            y: oy + by,
                            w: row_w,
                            h: row_h,
                            kind: Kind::Button,
                        })
                        .clicked
                    {
                        setting.target.set_flag(&mut self.config, !value);
                        self.changed = true;
                    }
                    by += setting_height(SettingKind::Flag);
                }
                SettingKind::Hue => {
                    let hue = setting.target.hue(&self.config).unwrap_or(0);
                    canvas.text_fit(14, by, DETACHED_W - 90, setting.label, MUTED);
                    let value = format!("{hue}");
                    let value_w = font::text_width(&value) as i32;
                    canvas.text(DETACHED_W - 14 - value_w, by, &value, TEXT);

                    let track_x = 14;
                    let track_w = DETACHED_W - 28;
                    let track_y = by + 22;
                    canvas.rect_filled(track_x, track_y, track_w, 4, 2, SURFACE_HOVER);
                    let fraction = hue as f32 / 359.0;
                    let filled = (track_w as f32 * fraction).round() as i32;
                    if filled > 0 {
                        canvas.rect_filled(track_x, track_y, filled, 4, 2, hue_color(hue));
                    }
                    let knob_x = track_x + filled;
                    canvas.rect_filled(knob_x - 3, track_y - 5, 7, 14, 3, hue_color(hue));

                    let widget = self.reserve_id();
                    let interaction = self.interact(Widget {
                        id: widget,
                        x: ox + track_x - 4,
                        y: oy + track_y - 10,
                        w: track_w + 8,
                        h: 20,
                        kind: Kind::Slider { min: 0, max: 359 },
                    });
                    if let Some(value) = interaction.drag_value {
                        setting.target.set_hue(&mut self.config, value as u16);
                        self.changed = true;
                    }
                    by += setting_height(SettingKind::Hue);
                }
                SettingKind::Number {
                    min,
                    max,
                    scale,
                    decimals,
                    suffix,
                } => {
                    let value = setting.target.number(&self.config).unwrap_or(0.0);
                    canvas.text_fit(14, by, DETACHED_W - 90, setting.label, MUTED);
                    let display = format!("{value:.decimals$}{suffix}");
                    let value_w = font::text_width(&display) as i32;
                    canvas.text(DETACHED_W - 14 - value_w, by, &display, TEXT);

                    let track_x = 14;
                    let track_w = DETACHED_W - 28;
                    let track_y = by + 22;
                    canvas.rect_filled(track_x, track_y, track_w, 4, 2, SURFACE_HOVER);
                    let units = (value / scale).round().clamp(min as f32, max as f32) as i32;
                    let fraction = (units - min) as f32 / (max - min).max(1) as f32;
                    let filled = (track_w as f32 * fraction).round() as i32;
                    if filled > 0 {
                        canvas.rect_filled(track_x, track_y, filled, 4, 2, ACCENT);
                    }
                    canvas.rect_filled(track_x + filled - 3, track_y - 5, 7, 14, 3, ACCENT);

                    let widget = self.reserve_id();
                    let interaction = self.interact(Widget {
                        id: widget,
                        x: ox + track_x - 4,
                        y: oy + track_y - 10,
                        w: track_w + 8,
                        h: 20,
                        kind: Kind::Slider { min, max },
                    });
                    if let Some(value) = interaction.drag_value {
                        setting
                            .target
                            .set_number(&mut self.config, value as f32 * scale);
                        self.changed = true;
                    }
                    by += setting_height(setting.kind);
                }
                SettingKind::AimTargeting => {
                    let mode = setting
                        .target
                        .aim_targeting(&self.config)
                        .unwrap_or(AimTargetingMode::Fov);
                    canvas.text_fit(14, by, DETACHED_W - 28, setting.label, MUTED);
                    let select_y = by + 20;
                    let select_w = DETACHED_W - 28;
                    let hovered = self.hovered(ox + 14, oy + select_y, select_w, 22);
                    canvas.rect(
                        14,
                        select_y,
                        select_w,
                        22,
                        6,
                        if hovered { SURFACE_HOVER } else { SURFACE },
                        BORDER,
                    );
                    canvas.text_fit(
                        20,
                        text_y(select_y, 22),
                        select_w - 40,
                        aim_targeting_label(mode),
                        TEXT,
                    );
                    canvas.text(14 + select_w - 18, text_y(select_y, 22), ">", MUTED);
                    let widget = self.reserve_id();
                    if self
                        .interact(Widget {
                            id: widget,
                            x: ox + 14,
                            y: oy + select_y,
                            w: select_w,
                            h: 22,
                            kind: Kind::Button,
                        })
                        .clicked
                    {
                        if self.open_choice.as_deref() == Some(choice_key.as_str()) {
                            self.open_choice = None;
                        } else {
                            self.open_choice = Some(choice_key.clone());
                        }
                    }
                    let mut row_y = select_y + 24;
                    if self.open_choice.as_deref() == Some(choice_key.as_str()) {
                        for option in [AimTargetingMode::Fov, AimTargetingMode::Distance] {
                            let option_hovered =
                                self.hovered(ox + 14, oy + row_y, select_w, 22);
                            if option_hovered {
                                canvas.rect_filled(14, row_y, select_w, 22, 6, SURFACE_HOVER);
                            }
                            canvas.text_fit(
                                20,
                                text_y(row_y, 22),
                                select_w - 16,
                                aim_targeting_label(option),
                                if option == mode { ACCENT } else { TEXT },
                            );
                            let option_widget = self.reserve_id();
                            if self
                                .interact(Widget {
                                    id: option_widget,
                                    x: ox + 14,
                                    y: oy + row_y,
                                    w: select_w,
                                    h: 22,
                                    kind: Kind::Button,
                                })
                                .clicked
                            {
                                setting.target.set_aim_targeting(&mut self.config, option);
                                self.changed = true;
                                self.open_choice = None;
                            }
                            row_y += 24;
                        }
                    }
                    by += setting_height(setting.kind);
                    if self.open_choice.as_deref() == Some(choice_key.as_str()) {
                        by += 48;
                    }
                }
                SettingKind::AimKeyMode => {
                    let mode = setting
                        .target
                        .aim_key_mode(&self.config)
                        .unwrap_or(AimKeyMode::Hold);
                    canvas.text_fit(14, by, DETACHED_W - 28, setting.label, MUTED);
                    let select_y = by + 20;
                    let select_w = DETACHED_W - 28;
                    let hovered = self.hovered(ox + 14, oy + select_y, select_w, 22);
                    canvas.rect(
                        14,
                        select_y,
                        select_w,
                        22,
                        6,
                        if hovered { SURFACE_HOVER } else { SURFACE },
                        BORDER,
                    );
                    canvas.text_fit(
                        20,
                        text_y(select_y, 22),
                        select_w - 40,
                        aim_key_mode_label(mode),
                        TEXT,
                    );
                    canvas.text(14 + select_w - 18, text_y(select_y, 22), ">", MUTED);
                    let widget = self.reserve_id();
                    if self
                        .interact(Widget {
                            id: widget,
                            x: ox + 14,
                            y: oy + select_y,
                            w: select_w,
                            h: 22,
                            kind: Kind::Button,
                        })
                        .clicked
                    {
                        if self.open_choice.as_deref() == Some(choice_key.as_str()) {
                            self.open_choice = None;
                        } else {
                            self.open_choice = Some(choice_key.clone());
                        }
                    }
                    let mut row_y = select_y + 24;
                    if self.open_choice.as_deref() == Some(choice_key.as_str()) {
                        for option in [AimKeyMode::Hold, AimKeyMode::Toggle] {
                            let option_hovered =
                                self.hovered(ox + 14, oy + row_y, select_w, 22);
                            if option_hovered {
                                canvas.rect_filled(14, row_y, select_w, 22, 6, SURFACE_HOVER);
                            }
                            canvas.text_fit(
                                20,
                                text_y(row_y, 22),
                                select_w - 16,
                                aim_key_mode_label(option),
                                if option == mode { ACCENT } else { TEXT },
                            );
                            let option_widget = self.reserve_id();
                            if self
                                .interact(Widget {
                                    id: option_widget,
                                    x: ox + 14,
                                    y: oy + row_y,
                                    w: select_w,
                                    h: 22,
                                    kind: Kind::Button,
                                })
                                .clicked
                            {
                                setting.target.set_aim_key_mode(&mut self.config, option);
                                self.changed = true;
                                self.open_choice = None;
                            }
                            row_y += 24;
                        }
                    }
                    by += setting_height(setting.kind);
                    if self.open_choice.as_deref() == Some(choice_key.as_str()) {
                        by += 48;
                    }
                }
                SettingKind::AimHotkey => {
                    let hotkey = setting
                        .target
                        .aim_hotkey(&self.config)
                        .unwrap_or(AimHotkey::None);
                    canvas.text_fit(14, by, DETACHED_W - 28, setting.label, MUTED);
                    let select_y = by + 20;
                    let select_w = DETACHED_W - 28;
                    let box_w = if hotkey.is_none() {
                        select_w
                    } else {
                        select_w - 26
                    };
                    let hovered = self.hovered(ox + 14, oy + select_y, box_w, 22);
                    canvas.rect(
                        14,
                        select_y,
                        box_w,
                        22,
                        6,
                        if self.binding_hotkey {
                            SURFACE_HOVER
                        } else if hovered {
                            SURFACE_HOVER
                        } else {
                            SURFACE
                        },
                        BORDER,
                    );
                    let display = if self.binding_hotkey {
                        "Press a key...".to_owned()
                    } else {
                        aim_hotkey_display(hotkey)
                    };
                    canvas.text_fit(
                        20,
                        text_y(select_y, 22),
                        box_w - 16,
                        &display,
                        if self.binding_hotkey { ACCENT } else { TEXT },
                    );
                    let widget = self.reserve_id();
                    if self
                        .interact(Widget {
                            id: widget,
                            x: ox + 14,
                            y: oy + select_y,
                            w: box_w,
                            h: 22,
                            kind: Kind::Button,
                        })
                        .clicked
                    {
                        self.binding_hotkey = true;
                        self.binding_target = Some(setting.target);
                        crate::logging::info("menu: bind box clicked");
                    }
                    if !hotkey.is_none() {
                        let clear_x = 14 + box_w + 4;
                        let clear_hovered =
                            self.hovered(ox + clear_x, oy + select_y, 22, 22);
                        if clear_hovered {
                            canvas.rect_filled(clear_x, select_y, 22, 22, 6, SURFACE_HOVER);
                        }
                        canvas.text(
                            clear_x + 7,
                            text_y(select_y, 22),
                            "x",
                            MUTED,
                        );
                        let clear_widget = self.reserve_id();
                        if self
                            .interact(Widget {
                                id: clear_widget,
                                x: ox + clear_x,
                                y: oy + select_y,
                                w: 22,
                                h: 22,
                                kind: Kind::Button,
                            })
                            .clicked
                        {
                            setting.target.set_aim_hotkey(&mut self.config, AimHotkey::None);
                            self.changed = true;
                            self.binding_hotkey = false;
                            self.binding_target = None;
                        }
                    }
                    by += setting_height(setting.kind);
                }
                SettingKind::Mode => {
                    let mode = setting
                        .target
                        .mode(&self.config)
                        .unwrap_or(GlowColorMode::PlayerOrTeamColor);
                    canvas.text_fit(14, by, DETACHED_W - 28, setting.label, MUTED);
                    let select_y = by + 20;
                    let select_w = DETACHED_W - 28;
                    let hovered = self.hovered(ox + 14, oy + select_y, select_w, 22);
                    canvas.rect(
                        14,
                        select_y,
                        select_w,
                        22,
                        6,
                        if hovered { SURFACE_HOVER } else { SURFACE },
                        BORDER,
                    );
                    canvas.text_fit(
                        20,
                        text_y(select_y, 22),
                        select_w - 40,
                        mode_label(mode),
                        TEXT,
                    );
                    canvas.text(14 + select_w - 18, text_y(select_y, 22), ">", MUTED);
                    let widget = self.reserve_id();
                    if self
                        .interact(Widget {
                            id: widget,
                            x: ox + 14,
                            y: oy + select_y,
                            w: select_w,
                            h: 22,
                            kind: Kind::Button,
                        })
                        .clicked
                    {
                        if self.open_choice.as_deref() == Some(choice_key.as_str()) {
                            self.open_choice = None;
                        } else {
                            self.open_choice = Some(choice_key.clone());
                        }
                    }
                    let mut row_y = select_y + 24;
                    if self.open_choice.as_deref() == Some(choice_key.as_str()) {
                        for (candidate, _) in COLOR_MODES {
                            let option_hovered =
                                self.hovered(ox + 14, oy + row_y, select_w, 22);
                            if option_hovered {
                                canvas.rect_filled(14, row_y, select_w, 22, 6, SURFACE_HOVER);
                            }
                            canvas.text_fit(
                                20,
                                text_y(row_y, 22),
                                select_w - 16,
                                mode_label(candidate),
                                if candidate == mode { ACCENT } else { TEXT },
                            );
                            let option_widget = self.reserve_id();
                            if self
                                .interact(Widget {
                                    id: option_widget,
                                    x: ox + 14,
                                    y: oy + row_y,
                                    w: select_w,
                                    h: 22,
                                    kind: Kind::Button,
                                })
                                .clicked
                            {
                                setting.target.set_mode(&mut self.config, candidate);
                                self.changed = true;
                                self.open_choice = None;
                            }
                            row_y += 24;
                        }
                    }
                    by += setting_height(setting.kind);
                    if self.open_choice.as_deref() == Some(choice_key.as_str()) {
                        by += 24 * COLOR_MODES.len() as i32;
                    }
                }
            }
        }
    }

    fn button_at(&mut self, x: i32, y: i32, w: i32, h: i32) -> bool {
        let id = self.reserve_id();
        self.interact(Widget {
            id,
            x,
            y,
            w,
            h,
            kind: Kind::Button,
        })
        .clicked
    }

    fn interact(&mut self, widget: Widget) -> Interaction {
        let hovered = self.hovered(widget.x, widget.y, widget.w, widget.h);
        let mut active = self.active == Some(widget.id);
        if self.pressed && hovered && self.active.is_none() {
            self.active = Some(widget.id);
            active = true;
        }
        let mut drag_value = None;
        if active && self.mouse_down {
            if let Kind::Slider { min, max } = widget.kind {
                let fraction = (self.mouse_x - widget.x) as f32 / widget.w.max(1) as f32;
                let value = min as f32 + fraction.clamp(0.0, 1.0) * (max - min) as f32;
                drag_value = Some(value.round() as i32);
            }
        }
        let clicked = self.released && active && hovered;
        if self.released && active {
            self.active = None;
        }
        self.widgets.push(widget);
        Interaction {
            clicked,
            drag_value,
        }
    }

    fn hovered(&self, x: i32, y: i32, w: i32, h: i32) -> bool {
        self.mouse_x >= x && self.mouse_x < x + w && self.mouse_y >= y && self.mouse_y < y + h
    }

    fn reserve_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
}

fn text_y(top: i32, height: i32) -> i32 {
    top + (height - font::GLYPH_H as i32) / 2
}

fn setting_height(kind: SettingKind) -> i32 {
    match kind {
        SettingKind::Flag => 30,
        SettingKind::Hue | SettingKind::Number { .. } => 38,
        SettingKind::Mode
        | SettingKind::AimTargeting
        | SettingKind::AimKeyMode
        | SettingKind::AimHotkey => 44,
    }
}

fn hue_color(hue: u16) -> [u8; 3] {
    let color = crate::features::hsb_to_rgb(hue as f32 / 360.0, 0.65, 0.95, 255);
    [color.r, color.g, color.b]
}

fn aim_targeting_label(mode: AimTargetingMode) -> &'static str {
    match mode {
        AimTargetingMode::Fov => "Ближе к прицелу (FOV)",
        AimTargetingMode::Distance => "Ближе по дистанции",
    }
}

fn aim_key_mode_label(mode: AimKeyMode) -> &'static str {
    match mode {
        AimKeyMode::Hold => "Удерживать",
        AimKeyMode::Toggle => "Переключение",
    }
}

fn aim_hotkey_label(hotkey: AimHotkey) -> &'static str {
    match hotkey {
        AimHotkey::None => "Нет (всегда)",
        AimHotkey::Mouse1 => "Mouse1",
        AimHotkey::Mouse2 => "Mouse2",
        AimHotkey::Mouse4 => "Mouse4",
        AimHotkey::Mouse5 => "Mouse5",
        AimHotkey::Key(_) => "Клавиша",
    }
}

fn aim_hotkey_display(hotkey: AimHotkey) -> String {
    match hotkey {
        AimHotkey::None => "None (always)".to_owned(),
        AimHotkey::Mouse1 => "Mouse1".to_owned(),
        AimHotkey::Mouse2 => "Mouse2".to_owned(),
        AimHotkey::Mouse4 => "Mouse4".to_owned(),
        AimHotkey::Mouse5 => "Mouse5".to_owned(),
        AimHotkey::Key(code) => scancode_label(code),
    }
}

fn scancode_label(code: u16) -> String {
    match code {
        4..=29 => {
            let letter = (b'A' + (code - 4) as u8) as char;
            letter.to_string()
        }
        30 => "1".to_owned(),
        31 => "2".to_owned(),
        32 => "3".to_owned(),
        33 => "4".to_owned(),
        34 => "5".to_owned(),
        35 => "6".to_owned(),
        36 => "7".to_owned(),
        37 => "8".to_owned(),
        38 => "9".to_owned(),
        39 => "0".to_owned(),
        40 => "Enter".to_owned(),
        41 => "Escape".to_owned(),
        42 => "Backspace".to_owned(),
        43 => "Tab".to_owned(),
        44 => "Space".to_owned(),
        45 => "-".to_owned(),
        46 => "=".to_owned(),
        47 => "[".to_owned(),
        48 => "]".to_owned(),
        49 => "\\".to_owned(),
        51 => ";".to_owned(),
        52 => "'".to_owned(),
        53 => "`".to_owned(),
        54 => ",".to_owned(),
        55 => ".".to_owned(),
        56 => "/".to_owned(),
        57 => "CapsLock".to_owned(),
        58..=69 => format!("F{}", code - 57),
        224 => "Ctrl".to_owned(),
        225 => "Shift".to_owned(),
        226 => "Alt".to_owned(),
        227 => "Super".to_owned(),
        _ => format!("Key {}", code),
    }
}

fn next_hotkey(hotkey: AimHotkey) -> AimHotkey {
    match hotkey {
        AimHotkey::None => AimHotkey::Mouse5,
        AimHotkey::Mouse5 => AimHotkey::Mouse4,
        AimHotkey::Mouse4 => AimHotkey::Mouse1,
        AimHotkey::Mouse1 => AimHotkey::Mouse2,
        _ => AimHotkey::None,
    }
}

fn draw_choice(
    menu: &Menu,
    canvas: &mut dyn Surface,
    ox: i32,
    oy: i32,
    by: i32,
    label: &str,
    value: &str,
) {
    canvas.text_fit(14, by, DETACHED_W - 28, label, MUTED);
    let select_y = by + 20;
    let select_w = DETACHED_W - 28;
    let hovered = menu.hovered(ox + 14, oy + select_y, select_w, 22);
    canvas.rect(
        14,
        select_y,
        select_w,
        22,
        6,
        if hovered { SURFACE_HOVER } else { SURFACE },
        BORDER,
    );
    canvas.text_fit(20, text_y(select_y, 22), select_w - 40, value, TEXT);
    canvas.text(14 + select_w - 18, text_y(select_y, 22), ">", MUTED);
}

fn mode_label(mode: GlowColorMode) -> &'static str {
    COLOR_MODES
        .iter()
        .find(|(candidate, _)| *candidate == mode)
        .map(|(_, label)| *label)
        .unwrap_or("Цвет команды")
}

fn next_mode(mode: GlowColorMode) -> GlowColorMode {
    let index = COLOR_MODES
        .iter()
        .position(|(candidate, _)| *candidate == mode)
        .unwrap_or(0);
    COLOR_MODES[(index + 1) % COLOR_MODES.len()].0
}

fn glow_setting(
    label: &'static str,
    kind: SettingKind,
    outline: bool,
    field: GlowField,
) -> Setting {
    Setting {
        label,
        kind,
        target: Target::Glow { outline, field },
    }
}

fn glow_module(
    id: &'static str,
    name: &'static str,
    desc: &'static str,
    keys: &'static str,
    outline: bool,
) -> Module {
    Module {
        id,
        name,
        desc,
        keys,
        toggle: Target::Glow {
            outline,
            field: GlowField::Enabled,
        },
        settings: vec![
            glow_setting(
                "Только враги",
                SettingKind::Flag,
                outline,
                GlowField::OnlyEnemies,
            ),
            glow_setting(
                "Режим цвета",
                SettingKind::Mode,
                outline,
                GlowField::ColorMode,
            ),
            glow_setting(
                "Свой цвет: синий",
                SettingKind::Hue,
                outline,
                GlowField::PlayerBlue,
            ),
            glow_setting(
                "Свой цвет: зелёный",
                SettingKind::Hue,
                outline,
                GlowField::PlayerGreen,
            ),
            glow_setting(
                "Свой цвет: жёлтый",
                SettingKind::Hue,
                outline,
                GlowField::PlayerYellow,
            ),
            glow_setting(
                "Свой цвет: оранжевый",
                SettingKind::Hue,
                outline,
                GlowField::PlayerOrange,
            ),
            glow_setting(
                "Свой цвет: фиолетовый",
                SettingKind::Hue,
                outline,
                GlowField::PlayerPurple,
            ),
            glow_setting(
                "T (террористы)",
                SettingKind::Hue,
                outline,
                GlowField::TeamT,
            ),
            glow_setting("CT (спецназ)", SettingKind::Hue, outline, GlowField::TeamCt),
            glow_setting(
                "Ниже 50 HP",
                SettingKind::Hue,
                outline,
                GlowField::LowHealth,
            ),
            glow_setting(
                "Выше 50 HP",
                SettingKind::Hue,
                outline,
                GlowField::HighHealth,
            ),
            glow_setting("Свой", SettingKind::Hue, outline, GlowField::Ally),
            glow_setting("Враг", SettingKind::Hue, outline, GlowField::Enemy),
        ],
    }
}

/// The menu mirrors `Config` one-to-one: every card and control edits a key the
/// runtime actually reads.
fn build_modules() -> (Vec<String>, Vec<Vec<Module>>) {
    let bomb = vec![
        Module {
            id: "bomb_timer",
            name: "Bomb Timer",
            desc: "Обратный отсчёт до взрыва",
            keys: "bomb_timer.*",
            toggle: Target::BombTimerEnabled,
            settings: vec![Setting {
                label: "Defuse Countdown",
                kind: SettingKind::Flag,
                target: Target::BombTimerShowDefuse,
            }],
        },
        Module {
            id: "plant_alert",
            name: "Plant Alert",
            desc: "Таймер постановки бомбы",
            keys: "bomb_plant_alert.*",
            toggle: Target::PlantAlertEnabled,
            settings: Vec::new(),
        },
    ];

    let esp = vec![
        Module {
            id: "esp",
            name: "Player ESP",
            desc: "Боксы игроков на экране",
            keys: "esp.enabled",
            toggle: Target::EspEnabled,
            settings: Vec::new(),
        },
        glow_module(
            "model_glow",
            "Model Glow",
            "Подсветка моделей игроков",
            "glow.model.*",
            false,
        ),
        glow_module(
            "outline_glow",
            "Outline Glow",
            "Контур игроков через стены",
            "glow.outline.*",
            true,
        ),
    ];

    let hud = vec![
        Module {
            id: "fov_circle",
            name: "FOV Circle",
            desc: "Круг FOV аимбота на экране",
            keys: "aimbot.fov_circle",
            toggle: Target::AimbotFovCircle,
            settings: Vec::new(),
        },
        Module {
            id: "debug",
            name: "Debug",
            desc: "Отладочная информация на экране",
            keys: "debug.enabled",
            toggle: Target::DebugEnabled,
            settings: Vec::new(),
        },
    ];

    let combat = vec![Module {
        id: "aimbot",
        name: "Aimbot",
        desc: "Автонаведение по прямой записи углов",
        keys: "aimbot.*",
        toggle: Target::AimbotEnabled,
        settings: vec![
            Setting {
                label: "Keybind",
                kind: SettingKind::AimHotkey,
                target: Target::AimbotHotkey,
            },
            Setting {
                label: "Activation",
                kind: SettingKind::AimKeyMode,
                target: Target::AimbotKeyMode,
            },
            Setting {
                label: "Targeting",
                kind: SettingKind::AimTargeting,
                target: Target::AimbotTargeting,
            },
            Setting {
                label: "Flash Check",
                kind: SettingKind::Flag,
                target: Target::AimbotFlashCheck,
            },
            Setting {
                label: "Wall Check",
                kind: SettingKind::Flag,
                target: Target::AimbotVisibility,
            },
            Setting {
                label: "FOV",
                kind: SettingKind::Number {
                    min: 0,
                    max: 1800,
                    scale: 0.1,
                    decimals: 1,
                    suffix: "°",
                },
                target: Target::AimbotFov,
            },
            Setting {
                label: "Smooth",
                kind: SettingKind::Number {
                    min: 0,
                    max: 190,
                    scale: 0.1,
                    decimals: 1,
                    suffix: "",
                },
                target: Target::AimbotSmooth,
            },
            Setting {
                label: "Inertia",
                kind: SettingKind::Number {
                    min: 0,
                    max: 100,
                    scale: 0.01,
                    decimals: 2,
                    suffix: "",
                },
                target: Target::AimbotInertia,
            },
            Setting {
                label: "Pitch Scale",
                kind: SettingKind::Number {
                    min: 0,
                    max: 200,
                    scale: 0.01,
                    decimals: 2,
                    suffix: "x",
                },
                target: Target::AimbotPitchScale,
            },
            Setting {
                label: "Yaw Scale",
                kind: SettingKind::Number {
                    min: 0,
                    max: 200,
                    scale: 0.01,
                    decimals: 2,
                    suffix: "x",
                },
                target: Target::AimbotYawScale,
            },
            Setting {
                label: "Prediction",
                kind: SettingKind::Number {
                    min: 0,
                    max: 250,
                    scale: 0.001,
                    decimals: 3,
                    suffix: "s",
                },
                target: Target::AimbotPrediction,
            },
            Setting {
                label: "Start Bullet",
                kind: SettingKind::Number {
                    min: 0,
                    max: 20,
                    scale: 1.0,
                    decimals: 0,
                    suffix: "",
                },
                target: Target::AimbotStartBullet,
            },
        ],
    }, Module {
        id: "triggerbot",
        name: "Triggerbot",
        desc: "Стрельба по цели под прицелом",
        keys: "triggerbot.*",
        toggle: Target::TriggerbotEnabled,
        settings: vec![
            Setting {
                label: "Keybind",
                kind: SettingKind::AimHotkey,
                target: Target::TriggerbotHotkey,
            },
            Setting {
                label: "Activation",
                kind: SettingKind::AimKeyMode,
                target: Target::TriggerbotKeyMode,
            },
            Setting {
                label: "Head Only",
                kind: SettingKind::Flag,
                target: Target::TriggerbotHeadOnly,
            },
            Setting {
                label: "Friendlies",
                kind: SettingKind::Flag,
                target: Target::TriggerbotFriendlies,
            },
            Setting {
                label: "Flash Check",
                kind: SettingKind::Flag,
                target: Target::TriggerbotFlashCheck,
            },
            Setting {
                label: "Scope Check",
                kind: SettingKind::Flag,
                target: Target::TriggerbotScopeCheck,
            },
            Setting {
                label: "Velocity Check",
                kind: SettingKind::Flag,
                target: Target::TriggerbotVelocityCheck,
            },
            Setting {
                label: "Delay Min",
                kind: SettingKind::Number {
                    min: 0,
                    max: 5000,
                    scale: 1.0,
                    decimals: 0,
                    suffix: "ms",
                },
                target: Target::TriggerbotDelayMin,
            },
            Setting {
                label: "Delay Max",
                kind: SettingKind::Number {
                    min: 0,
                    max: 5000,
                    scale: 1.0,
                    decimals: 0,
                    suffix: "ms",
                },
                target: Target::TriggerbotDelayMax,
            },
            Setting {
                label: "Shot Duration",
                kind: SettingKind::Number {
                    min: 0,
                    max: 5000,
                    scale: 1.0,
                    decimals: 0,
                    suffix: "ms",
                },
                target: Target::TriggerbotShotDuration,
            },
        ],
    }, Module {
        id: "rcs",
        name: "RCS",
        desc: "Компенсация отдачи записью углов",
        keys: "rcs.*",
        toggle: Target::RcsEnabled,
        settings: vec![
            Setting {
                label: "Pitch Strength",
                kind: SettingKind::Number {
                    min: 0,
                    max: 100,
                    scale: 0.01,
                    decimals: 2,
                    suffix: "",
                },
                target: Target::RcsPitch,
            },
            Setting {
                label: "Yaw Strength",
                kind: SettingKind::Number {
                    min: 0,
                    max: 100,
                    scale: 0.01,
                    decimals: 2,
                    suffix: "",
                },
                target: Target::RcsYaw,
            },
            Setting {
                label: "Smooth",
                kind: SettingKind::Number {
                    min: 100,
                    max: 2000,
                    scale: 0.01,
                    decimals: 2,
                    suffix: "x",
                },
                target: Target::RcsSmooth,
            },
            Setting {
                label: "Acceleration",
                kind: SettingKind::Number {
                    min: 0,
                    max: 200,
                    scale: 0.01,
                    decimals: 2,
                    suffix: "x",
                },
                target: Target::RcsAcceleration,
            },
            Setting {
                label: "Accel Pitch",
                kind: SettingKind::Number {
                    min: 5,
                    max: 400,
                    scale: 0.01,
                    decimals: 2,
                    suffix: "x",
                },
                target: Target::RcsAccelPitch,
            },
            Setting {
                label: "Accel Yaw",
                kind: SettingKind::Number {
                    min: 5,
                    max: 400,
                    scale: 0.01,
                    decimals: 2,
                    suffix: "x",
                },
                target: Target::RcsAccelYaw,
            },
        ],
    }];

    let tabs = vec![
        "Bomb".to_owned(),
        "ESP".to_owned(),
        "HUD".to_owned(),
        "Combat".to_owned(),
    ];
    let modules = vec![bomb, esp, hud, combat];
    (tabs, modules)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::draw::Canvas;

    fn menu() -> Menu {
        let mut menu = Menu::new(Config::default(), 118, 100, 100);
        menu.content_t = 1.0;
        menu
    }

    fn canvas(pixels: &mut [u8]) -> Canvas<'_> {
        Canvas::new(pixels, WIDTH, HEIGHT, [0xff0000, 0xff00, 0xff])
    }

    fn card_center(index: usize) -> (i32, i32) {
        let card_w = (WIDTH as i32 - PAD * 2 - (COLS as i32 - 1) * GAP) / COLS as i32;
        (
            PAD + (index % COLS) as i32 * (card_w + GAP) + 20,
            HEADER_H + PAD + (index / COLS) as i32 * (CARD_H + GAP) + 20,
        )
    }

    #[test]
    fn first_frame_draws_and_registers_widgets() {
        let mut menu = menu();
        let mut pixels = vec![0u8; WIDTH * HEIGHT * 4];
        menu.draw(&mut canvas(&mut pixels), &UiStatus::default());
        assert!(!menu.widgets.is_empty());
        assert!(menu.active.is_none());
    }

    #[test]
    fn card_toggles_the_real_config_key() {
        let mut menu = menu();
        assert!(!menu.config.bomb_timer_enabled);
        let (x, y) = card_center(0);
        let mut pixels = vec![0u8; WIDTH * HEIGHT * 4];

        menu.set_input(x, y, true, true, false);
        menu.draw(&mut canvas(&mut pixels), &UiStatus::default());
        menu.set_input(x, y, false, false, true);
        menu.draw(&mut canvas(&mut pixels), &UiStatus::default());

        assert!(menu.config.bomb_timer_enabled);
        assert!(menu.changed);
    }

    #[test]
    fn every_card_edits_a_config_field() {
        let menu = menu();
        let mut toggles = 0;
        for module in menu.modules.iter().flatten() {
            assert!(
                module.toggle.flag(&menu.config).is_some(),
                "module {} is not bound to the config",
                module.id
            );
            toggles += 1;
            for setting in &module.settings {
                let bound = match setting.kind {
                    SettingKind::Flag => setting.target.flag(&menu.config).is_some(),
                    SettingKind::Hue => setting.target.hue(&menu.config).is_some(),
                    SettingKind::Mode => setting.target.mode(&menu.config).is_some(),
                    SettingKind::Number { .. } => setting.target.number(&menu.config).is_some(),
                    SettingKind::AimTargeting => {
                        setting.target.aim_targeting(&menu.config).is_some()
                    }
                    SettingKind::AimKeyMode => setting.target.aim_key_mode(&menu.config).is_some(),
                    SettingKind::AimHotkey => setting.target.aim_hotkey(&menu.config).is_some(),
                };
                assert!(bound, "setting {} is not bound", setting.label);
            }
        }
        assert_eq!(toggles, 10);
    }

    #[test]
    fn tabs_animate_in_after_a_switch() {
        let mut menu = menu();
        menu.content_t = 0.0;
        std::thread::sleep(std::time::Duration::from_millis(20));
        let mut pixels = vec![0u8; WIDTH * HEIGHT * 4];
        menu.draw(&mut canvas(&mut pixels), &UiStatus::default());
        assert!(menu.content_t > 0.0, "transition did not advance");
        assert!(menu.content_t < 1.0, "transition should be animated");
    }
}
