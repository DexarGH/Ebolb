//! Immediate-mode menu layout.
//!
//! Widgets register their rectangles while drawing; the next frame resolves
//! hover/click/drag against those rectangles. This keeps the UI code free of
//! retained widget objects and makes every control bind directly to a config
//! field.

use super::draw::{self, Surface, ACCENT, BORDER, SURFACE, SURFACE_ACTIVE, SURFACE_HOVER, TEXT};
use super::font;
use super::UiStatus;
use crate::config::{Config, GlowColorMode, GlowSettings};
use crate::features::hsb_to_rgb;

pub const WIDTH: usize = 780;
pub const HEIGHT: usize = 700;

const TITLE_H: i32 = 36;
const TABS_H: i32 = 34;
const PAD: i32 = 16;
const ROW: i32 = 28;
const LABEL_W: i32 = 210;
const CONTENT_X: i32 = PAD;
const CONTROL_X: i32 = PAD + LABEL_W;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Features,
    Glow,
    Status,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GlowTab {
    Model,
    Outline,
}

#[derive(Clone, Copy)]
enum Kind {
    Button,
    Checkbox,
    Combo,
    Slider { value: i32, min: i32, max: i32 },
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

pub struct Menu {
    pub config: Config,
    tab: Tab,
    glow_tab: GlowTab,
    mouse_x: i32,
    mouse_y: i32,
    mouse_down: bool,
    pressed: bool,
    released: bool,
    active: Option<u64>,
    widgets: Vec<Widget>,
    next_id: u64,
    hotkey: u32,
    window_x: i32,
    window_y: i32,
    dragging: Option<(i32, i32)>,
    pub changed: bool,
    pub close_requested: bool,
}

impl Menu {
    pub fn new(config: Config, hotkey: u32, window_x: i32, window_y: i32) -> Self {
        Self {
            config,
            tab: Tab::Features,
            glow_tab: GlowTab::Model,
            mouse_x: -1,
            mouse_y: -1,
            mouse_down: false,
            pressed: false,
            released: false,
            active: None,
            widgets: Vec::new(),
            next_id: 1,
            hotkey,
            window_x,
            window_y,
            dragging: None,
            changed: false,
            close_requested: false,
        }
    }

    pub fn hotkey(&self) -> u32 {
        self.hotkey
    }

    pub fn is_hotkey(&self, code: u32) -> bool {
        self.hotkey != 0 && code == self.hotkey
    }

    pub fn handle_event(&mut self, event: super::x11::InputEvent) -> Option<(i32, i32)> {
        match event.kind {
            2 => {
                if event.code == 1 {
                    self.pressed = true;
                    self.mouse_down = true;
                }
            }
            4 => {
                if event.code == 1 {
                    self.pressed = true;
                    self.mouse_down = true;
                }
            }
            5 => {
                if event.code == 1 {
                    self.released = true;
                    self.mouse_down = false;
                }
            }
            6 => {
                self.mouse_x = event.x;
                self.mouse_y = event.y;
            }
            _ => {}
        }
        self.dragging
            .map(|(dx, dy)| (event.root_x - dx, event.root_y - dy))
    }

    pub fn begin_drag(&mut self, x: i32, y: i32, root_x: i32, root_y: i32) {
        if self.mouse_y >= TITLE_H {
            return;
        }
        self.dragging = Some((root_x - x, root_y - y));
    }

    pub fn end_drag(&mut self) {
        self.dragging = None;
    }

    pub fn set_origin(&mut self, x: i32, y: i32) {
        self.window_x = x;
        self.window_y = y;
    }

    pub fn origin(&self) -> (i32, i32) {
        (self.window_x, self.window_y)
    }

    /// Feeds one frame of pointer state from the in-game backend.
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

    pub fn draw(&mut self, canvas: &mut dyn Surface, status: &UiStatus) {
        self.widgets.clear();
        self.next_id = 1;
        self.changed = false;

        canvas.clear(draw::WINDOW_BG);
        canvas.rect(
            0,
            0,
            WIDTH as i32,
            HEIGHT as i32,
            8,
            draw::WINDOW_BG,
            BORDER,
        );
        canvas.rect_filled(1, 1, WIDTH as i32 - 2, TITLE_H - 1, 0, draw::TITLE_BG);
        canvas.line(0, TITLE_H, WIDTH as i32, 1, BORDER);
        canvas.text(PAD, 11, "Osiris", TEXT);
        canvas.text_muted(
            PAD + font::text_width("Osiris") as i32 + 12,
            11,
            "CS2  /  menu",
        );
        if self.close_button(canvas, WIDTH as i32 - 38, 8) {
            self.close_requested = true;
        }

        let tabs = [
            ("Features", Tab::Features),
            ("Glow", Tab::Glow),
            ("Status", Tab::Status),
        ];
        let mut tab_x = PAD;
        for (label, tab) in tabs {
            let width = font::text_width(label) as i32 + 24;
            let selected = self.tab == tab;
            if selected {
                canvas.rect_filled(tab_x, TITLE_H + 5, width, TABS_H - 8, 6, SURFACE_ACTIVE);
                canvas.line(tab_x, TITLE_H + TABS_H - 3, width, 2, ACCENT);
            }
            if self.button(
                canvas,
                label,
                tab_x + 4,
                TITLE_H + 6,
                width - 8,
                TABS_H - 10,
            ) {
                self.tab = tab;
                self.active = None;
            }
            tab_x += width + 8;
        }
        canvas.line(0, TITLE_H + TABS_H, WIDTH as i32, 1, BORDER);

        let top = TITLE_H + TABS_H + PAD;
        match self.tab {
            Tab::Features => self.features(canvas, top),
            Tab::Glow => self.glow(canvas, top),
            Tab::Status => self.status(canvas, status, top),
        }

        canvas.line(0, HEIGHT as i32 - 32, WIDTH as i32, 1, BORDER);
        canvas.text_muted(PAD, HEIGHT as i32 - 24, "INSERT  show / hide");
        canvas.text_muted(
            WIDTH as i32 - font::text_width("changes apply immediately") as i32 - PAD,
            HEIGHT as i32 - 24,
            "changes apply immediately",
        );

        self.pressed = false;
        self.released = false;
    }

    fn features(&mut self, canvas: &mut dyn Surface, mut y: i32) {
        self.section(canvas, &mut y, "Bomb timer");
        if self.checkbox(canvas, "Enabled", y, self.config.bomb_timer_enabled) {
            self.config.bomb_timer_enabled = !self.config.bomb_timer_enabled;
            self.changed = true;
        }
        y += ROW;
        if self.checkbox(
            canvas,
            "Show defuse countdown",
            y,
            self.config.bomb_timer_show_defuse_countdown,
        ) {
            self.config.bomb_timer_show_defuse_countdown =
                !self.config.bomb_timer_show_defuse_countdown;
            self.changed = true;
        }
        y += ROW;

        self.section(canvas, &mut y, "Bomb plant alert");
        if self.checkbox(canvas, "Enabled", y, self.config.bomb_plant_alert_enabled) {
            self.config.bomb_plant_alert_enabled = !self.config.bomb_plant_alert_enabled;
            self.changed = true;
        }
        y += ROW;

        self.section(canvas, &mut y, "ESP");
        if self.checkbox(canvas, "Enabled", y, self.config.esp_enabled) {
            self.config.esp_enabled = !self.config.esp_enabled;
            self.changed = true;
        }
        y += ROW;
        if let Some(value) = self.slider(
            canvas,
            "Screen width",
            y,
            self.config.screen_width as i32,
            640,
            3840,
            "px",
        ) {
            self.config.screen_width = value as u32;
            self.changed = true;
        }
        y += ROW;
        if let Some(value) = self.slider(
            canvas,
            "Screen height",
            y,
            self.config.screen_height as i32,
            480,
            2160,
            "px",
        ) {
            self.config.screen_height = value as u32;
            self.changed = true;
        }
    }

    fn glow(&mut self, canvas: &mut dyn Surface, mut y: i32) {
        let model = self.button(canvas, "Model", CONTENT_X, y, 100, 26);
        let outline = self.button(canvas, "Outline", CONTENT_X + 108, y, 100, 26);
        if model {
            self.glow_tab = GlowTab::Model;
        }
        if outline {
            self.glow_tab = GlowTab::Outline;
        }
        let selected_x = if self.glow_tab == GlowTab::Model {
            CONTENT_X
        } else {
            CONTENT_X + 108
        };
        canvas.line(selected_x, y + 24, 100, 2, ACCENT);
        y += 38;

        let settings = match self.glow_tab {
            GlowTab::Model => &self.config.model_glow,
            GlowTab::Outline => &self.config.outline_glow,
        };
        let enabled = settings.enabled;
        let players = settings.players;
        let only_enemies = settings.only_enemies;
        let mode = settings.color_mode;
        let hues = [
            settings.player_blue_hue,
            settings.player_green_hue,
            settings.player_yellow_hue,
            settings.player_orange_hue,
            settings.player_purple_hue,
            settings.team_t_hue,
            settings.team_ct_hue,
            settings.low_health_hue,
            settings.high_health_hue,
            settings.ally_hue,
            settings.enemy_hue,
        ];
        let saturation = if self.glow_tab == GlowTab::Model {
            1.0
        } else {
            0.5
        };

        if self.checkbox(canvas, "Enabled", y, enabled) {
            self.glow_settings_mut().enabled = !enabled;
            self.changed = true;
        }
        y += ROW;
        if self.checkbox(canvas, "Players", y, players) {
            self.glow_settings_mut().players = !players;
            self.changed = true;
        }
        y += ROW;
        if self.checkbox(canvas, "Only enemies", y, only_enemies) {
            self.glow_settings_mut().only_enemies = !only_enemies;
            self.changed = true;
        }
        y += ROW;
        if self.combo(canvas, "Color mode", y, mode_label(mode)) {
            self.glow_settings_mut().color_mode = next_mode(mode);
            self.changed = true;
        }
        y += 8;

        self.section(canvas, &mut y, "Player colors");
        let player_labels = [
            "Blue teammate",
            "Green teammate",
            "Yellow teammate",
            "Orange teammate",
            "Purple teammate",
        ];
        for (index, label) in player_labels.iter().enumerate() {
            y = self.hue_row(canvas, y, label, hues[index], saturation);
        }

        self.section(canvas, &mut y, "Team colors");
        y = self.hue_row(canvas, y, "Terrorists", hues[5], saturation);
        y = self.hue_row(canvas, y, "Counter-terrorists", hues[6], saturation);

        self.section(canvas, &mut y, "Health colors");
        y = self.hue_row(canvas, y, "Low health", hues[7], saturation);
        y = self.hue_row(canvas, y, "High health", hues[8], saturation);

        self.section(canvas, &mut y, "Relation colors");
        y = self.hue_row(canvas, y, "Ally", hues[9], saturation);
        self.hue_row(canvas, y, "Enemy", hues[10], saturation);
    }

    fn hue_row(
        &mut self,
        canvas: &mut dyn Surface,
        y: i32,
        label: &str,
        hue: u16,
        saturation: f32,
    ) -> i32 {
        let swatch = hsb_to_rgb(hue as f32 / 360.0, saturation, 1.0, 255);
        let x = CONTROL_X as i32;
        canvas.rect_filled(x, y + 4, 18, 18, 4, [swatch.r, swatch.g, swatch.b]);
        if let Some(value) = self.slider(canvas, label, y, hue as i32, 0, 359, "deg") {
            self.glow_settings_mut().set_hue(label, value as u16);
            self.changed = true;
        }
        y + ROW
    }

    fn status(&mut self, canvas: &mut dyn Surface, status: &UiStatus, mut y: i32) {
        self.section(canvas, &mut y, "Runtime");
        self.row(
            canvas,
            &mut y,
            "Mode",
            if status.hooked {
                "game thread"
            } else {
                "polling"
            },
        );
        self.row(canvas, &mut y, "Ticks", status.ticks.to_string());
        self.row(canvas, &mut y, "In game", yes_no(status.in_game));
        self.row(canvas, &mut y, "Players", status.players.to_string());

        self.section(canvas, &mut y, "Current frame");
        self.row(
            canvas,
            &mut y,
            "Bomb",
            status
                .bomb_seconds
                .map(|seconds| format!("{seconds:.1} s"))
                .unwrap_or_else(|| "-".to_owned()),
        );
        self.row(
            canvas,
            &mut y,
            "Plant alert",
            status
                .plant_seconds
                .map(|seconds| format!("{seconds:.1} s"))
                .unwrap_or_else(|| "-".to_owned()),
        );
        self.row(canvas, &mut y, "ESP boxes", status.player_boxes.to_string());
        self.row(
            canvas,
            &mut y,
            "Glow targets",
            (status.model_glow + status.outline_glow).to_string(),
        );

        self.section(canvas, &mut y, "Files");
        self.row(canvas, &mut y, "Config", super::config_display());
        self.row(canvas, &mut y, "Log", super::log_display());
    }

    fn section(&self, canvas: &mut dyn Surface, y: &mut i32, title: &str) {
        canvas.text(CONTENT_X, *y, title, TEXT);
        *y += 21;
        canvas.line(CONTENT_X, *y, WIDTH as i32 - PAD * 2, 1, BORDER);
        *y += 12;
    }

    fn row(&self, canvas: &mut dyn Surface, y: &mut i32, label: &str, value: impl AsRef<str>) {
        canvas.text_muted(CONTENT_X, *y, label);
        canvas.text(CONTROL_X, *y, value.as_ref(), TEXT);
        *y += ROW;
    }

    fn close_button(&mut self, canvas: &mut dyn Surface, x: i32, y: i32) -> bool {
        self.button(canvas, "x", x, y, 26, 22)
    }

    fn checkbox(&mut self, canvas: &mut dyn Surface, label: &str, y: i32, checked: bool) -> bool {
        let box_x = CONTROL_X;
        let fill = if checked { ACCENT } else { SURFACE };
        canvas.rect(box_x, y + 1, 16, 16, 3, fill, BORDER);
        if checked {
            canvas.line(box_x + 5, y + 6, 6, 6, draw::TITLE_BG);
        }
        canvas.text(box_x + 26, y, label, TEXT);
        self.widget(box_x, y, 250, 20, Kind::Checkbox)
    }

    fn slider(
        &mut self,
        canvas: &mut dyn Surface,
        label: &str,
        y: i32,
        value: i32,
        min: i32,
        max: i32,
        unit: &str,
    ) -> Option<i32> {
        canvas.text_muted(CONTENT_X, y, label);
        let track_x = CONTROL_X;
        let track_w = WIDTH as i32 - PAD - CONTROL_X - 90;
        canvas.rect_filled(track_x, y + 8, track_w, 6, 3, SURFACE);
        let fraction = (value - min) as f32 / (max - min) as f32;
        let filled = (track_w as f32 * fraction.clamp(0.0, 1.0)) as i32;
        if filled > 0 {
            canvas.rect_filled(track_x, y + 8, filled, 6, 3, ACCENT);
        }
        let handle_x = track_x + filled - 2;
        canvas.rect(handle_x, y + 3, 4, 16, 2, TEXT, BORDER);
        canvas.text(WIDTH as i32 - PAD - 80, y, &format!("{value} {unit}"), TEXT);

        let id = self.reserve_id();
        let widget = Widget {
            id,
            x: track_x - 4,
            y: y - 2,
            w: track_w + 8,
            h: 24,
            kind: Kind::Slider { value, min, max },
        };
        let interaction = self.interact(widget);
        if interaction.clicked {
            Some(interaction.drag_value.unwrap_or(value))
        } else {
            interaction.drag_value
        }
    }

    fn combo(&mut self, canvas: &mut dyn Surface, label: &str, y: i32, value: &str) -> bool {
        canvas.text_muted(CONTENT_X, y, label);
        let x = CONTROL_X;
        let w = WIDTH as i32 - PAD - CONTROL_X;
        canvas.rect(x, y, w, 22, 6, SURFACE, BORDER);
        canvas.text(x + 10, y + 4, value, TEXT);
        canvas.text_muted(x + w - 24, y + 4, ">");
        self.widget(x, y, w, 22, Kind::Combo)
    }

    fn button(
        &mut self,
        canvas: &mut dyn Surface,
        label: &str,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    ) -> bool {
        let fill = if self.hovered(x, y, w, h) {
            SURFACE_HOVER
        } else {
            SURFACE
        };
        canvas.rect(x, y, w, h, 5, fill, BORDER);
        let text_x = x + (w - font::text_width(label) as i32) / 2;
        canvas.text(text_x, y + (h - font::GLYPH_H as i32) / 2, label, TEXT);
        self.widget(x, y, w, h, Kind::Button)
    }

    fn widget(&mut self, x: i32, y: i32, w: i32, h: i32, kind: Kind) -> bool {
        let id = self.reserve_id();
        self.interact(Widget {
            id,
            x,
            y,
            w,
            h,
            kind,
        })
        .clicked
    }

    fn reserve_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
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
            if let Kind::Slider { min, max, .. } = widget.kind {
                let fraction = (self.mouse_x - widget.x) as f32 / widget.w.max(1) as f32;
                let value = min + (fraction.clamp(0.0, 1.0) * (max - min) as f32).round() as i32;
                drag_value = Some(value.clamp(min, max));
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

    fn glow_settings_mut(&mut self) -> &mut GlowSettings {
        match self.glow_tab {
            GlowTab::Model => &mut self.config.model_glow,
            GlowTab::Outline => &mut self.config.outline_glow,
        }
    }
}

struct Interaction {
    clicked: bool,
    drag_value: Option<i32>,
}

impl GlowSettings {
    fn set_hue(&mut self, label: &str, value: u16) {
        match label {
            "Blue teammate" => self.player_blue_hue = value,
            "Green teammate" => self.player_green_hue = value,
            "Yellow teammate" => self.player_yellow_hue = value,
            "Orange teammate" => self.player_orange_hue = value,
            "Purple teammate" => self.player_purple_hue = value,
            "Terrorists" => self.team_t_hue = value,
            "Counter-terrorists" => self.team_ct_hue = value,
            "Low health" => self.low_health_hue = value,
            "High health" => self.high_health_hue = value,
            "Ally" => self.ally_hue = value,
            "Enemy" => self.enemy_hue = value,
            _ => {}
        }
    }
}

fn mode_label(mode: GlowColorMode) -> &'static str {
    match mode {
        GlowColorMode::PlayerOrTeamColor => "Player or team",
        GlowColorMode::TeamColor => "Team",
        GlowColorMode::HealthBased => "Health",
        GlowColorMode::EnemyAlly => "Enemy / ally",
    }
}

fn next_mode(mode: GlowColorMode) -> GlowColorMode {
    match mode {
        GlowColorMode::PlayerOrTeamColor => GlowColorMode::TeamColor,
        GlowColorMode::TeamColor => GlowColorMode::HealthBased,
        GlowColorMode::HealthBased => GlowColorMode::EnemyAlly,
        GlowColorMode::EnemyAlly => GlowColorMode::PlayerOrTeamColor,
    }
}

fn yes_no(value: bool) -> &'static str {
    if value {
        "yes"
    } else {
        "no"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::draw::Canvas;

    fn menu() -> Menu {
        Menu::new(Config::default(), 118, 100, 100)
    }

    fn canvas() -> Vec<u8> {
        vec![0u8; WIDTH * HEIGHT * 4]
    }

    #[test]
    fn first_frame_draws_and_registers_widgets() {
        let mut menu = menu();
        let mut pixels = canvas();
        let mut canvas = Canvas::new(&mut pixels, WIDTH, HEIGHT, [0xff0000, 0xff00, 0xff]);
        menu.draw(&mut canvas, &UiStatus::default());
        assert!(!menu.widgets.is_empty());
        assert!(menu.active.is_none());
    }

    #[test]
    fn clicking_a_checkbox_changes_config() {
        let mut menu = menu();
        menu.mouse_x = CONTROL_X + 8;
        menu.mouse_y = TITLE_H + TABS_H + PAD + 41;
        menu.pressed = true;
        menu.mouse_down = true;
        let mut pixels = canvas();
        let mut canvas = Canvas::new(&mut pixels, WIDTH, HEIGHT, [0xff0000, 0xff00, 0xff]);
        menu.draw(&mut canvas, &UiStatus::default());

        menu.released = true;
        menu.mouse_down = false;
        let mut canvas = Canvas::new(&mut pixels, WIDTH, HEIGHT, [0xff0000, 0xff00, 0xff]);
        menu.draw(&mut canvas, &UiStatus::default());

        assert!(menu.config.bomb_timer_enabled);
        assert!(menu.changed);
    }

    #[test]
    fn slider_drag_clamps_to_range() {
        let mut menu = menu();
        menu.mouse_x = CONTROL_X + 300;
        menu.mouse_y = 200;
        menu.pressed = true;
        menu.mouse_down = true;
        menu.active = Some(2);

        let widget = Widget {
            id: 2,
            x: CONTROL_X,
            y: 190,
            w: 400,
            h: 24,
            kind: Kind::Slider {
                value: 1920,
                min: 640,
                max: 3840,
            },
        };
        assert!(menu.interact(widget).drag_value.is_some());
    }
}
