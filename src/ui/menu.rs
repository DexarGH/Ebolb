//! Immediate-mode menu layout ported from `overlay_menu.html`.

use super::draw::{Surface, ACCENT, BORDER, SURFACE, SURFACE_HOVER, SURFACE_ACTIVE, TEXT, MUTED, TITLE_BG, WINDOW_BG};
use super::font;
use super::UiStatus;
use crate::config::Config;

pub const WIDTH: usize = 780;
pub const HEIGHT: usize = 700;

const HEADER_H: i32 = 54;
const PAD: i32 = 14;
const GAP: i32 = 10;
const CARD_H: i32 = 110;
const COLS: usize = 3;
const DETACHED_W: i32 = 268;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingKind {
    Slider,
    Select,
    Color,
}

#[derive(Clone)]
struct Setting {
    kind: SettingKind,
    label: String,
    // slider
    min: f32,
    max: f32,
    step: f32,
    fval: f32,
    unit: String,
    // select
    options: Vec<String>,
    sval: String,
    // color
    color: [u8; 3],
}

#[derive(Clone)]
struct Module {
    id: String,
    name: String,
    desc: String,
    key: String,
    enabled: bool,
    settings: Vec<Setting>,
}

#[derive(Clone)]
struct Detached {
    id: String,
    x: i32,
    y: i32,
    side: i32,
}

#[derive(Clone, Copy)]
enum Kind {
    Button,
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
    pub changed: bool,
    pub close_requested: bool,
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
            changed: false,
            close_requested: false,
        }
    }

    pub fn hotkey(&self) -> u32 { self.hotkey }
    pub fn is_hotkey(&self, code: u32) -> bool { self.hotkey != 0 && code == self.hotkey }

    pub fn handle_event(&mut self, event: super::x11::InputEvent) -> Option<(i32, i32)> {
        match event.kind {
            2 => {
                if event.code == 1 {
                    self.pressed = true;
                    self.mouse_down = true;
                    for (i, d) in self.detached.iter().enumerate() {
                        if self.mouse_x >= d.x && self.mouse_x < d.x + DETACHED_W
                            && self.mouse_y >= d.y && self.mouse_y < d.y + 34 {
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
            4 => {
                if event.code == 1 {
                    self.pressed = true;
                    self.mouse_down = true;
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
                    if let Some(d) = self.detached.get_mut(i) {
                        d.x = self.mouse_x - ox;
                        d.y = self.mouse_y - oy;
                    }
                }
            }
            _ => {}
        }
        self.dragging.map(|(dx, dy)| (event.root_x - dx, event.root_y - dy))
    }

    pub fn begin_drag(&mut self, x: i32, y: i32, root_x: i32, root_y: i32) {
        if self.mouse_y >= HEADER_H { return; }
        self.dragging = Some((root_x - x, root_y - y));
    }
    pub fn end_drag(&mut self) { self.dragging = None; self.detached_drag = None; }
    pub fn set_origin(&mut self, x: i32, y: i32) { self.window_x = x; self.window_y = y; }
    pub fn origin(&self) -> (i32, i32) { (self.window_x, self.window_y) }

    pub fn set_input(&mut self, mouse_x: i32, mouse_y: i32, down: bool, pressed: bool, released: bool) {
        self.mouse_x = mouse_x;
        self.mouse_y = mouse_y;
        self.mouse_down = down;
        self.pressed = pressed;
        self.released = released;
    }

    pub fn draw(&mut self, canvas: &mut dyn Surface, _status: &UiStatus) {
        self.widgets.clear();
        self.next_id = 1;

        canvas.clear(WINDOW_BG);
        canvas.rect(0, 0, WIDTH as i32, HEIGHT as i32, 16, SURFACE, BORDER);

        // header
        canvas.rect_filled(1, 1, WIDTH as i32 - 2, HEADER_H - 1, 16, TITLE_BG);
        canvas.line(0, HEADER_H, WIDTH as i32, 1, BORDER);

        // brand dot
        canvas.rect_filled(PAD, (HEADER_H - 10) / 2, 10, 10, 5, ACCENT);
        canvas.text(PAD + 16, 12, "VOID.RS", TEXT);
        let badge_x = PAD + 16 + font::text_width("VOID.RS") as i32 + 8;
        canvas.rect(badge_x, 13, 62, 16, 6, SURFACE, BORDER);
        canvas.text(badge_x + 6, 15, "imgui-rs", MUTED);

        // tabs
        let mut tab_x = badge_x + 62 + 12;
        for (i, name) in self.tabs.clone().iter().enumerate() {
            let w = font::text_width(name) as i32 + 24;
            let active = self.active_tab == i;
            if active {
                canvas.rect_filled(tab_x, 10, w, HEADER_H - 20, 7, SURFACE_ACTIVE);
            } else if self.hovered(tab_x, 10, w, HEADER_H - 20) {
                canvas.rect_filled(tab_x, 10, w, HEADER_H - 20, 7, SURFACE_HOVER);
            }
            canvas.text(tab_x + 12, 17, name, TEXT);
            if self.button(canvas, "", tab_x, 10, w, HEADER_H - 20) {
                self.active_tab = i;
            }
            tab_x += w + 4;
        }

        // INS toggle
        let ins_x = WIDTH as i32 - PAD - 40;
        canvas.rect(ins_x, 13, 40, 26, 7, SURFACE, BORDER);
        canvas.text(ins_x + 10, 19, "INS", MUTED);
        if self.button(canvas, "", ins_x, 13, 40, 26) {
            self.close_requested = true;
        }

        // grid
        let grid_top = HEADER_H + PAD;
        let card_w = (WIDTH as i32 - PAD * 2 - (COLS as i32 - 1) * GAP) / COLS as i32;

        // handle right click detach
        if self.right_click_pending {
            self.right_click_pending = false;
            let rx = self.right_click_x;
            let ry = self.right_click_y;
            let tab_modules = &self.modules[self.active_tab];
            for (idx, m) in tab_modules.iter().enumerate() {
                let col = idx % COLS;
                let row = idx / COLS;
                let cx = PAD + col as i32 * (card_w + GAP);
                let cy = grid_top + row as i32 * (CARD_H + GAP);
                if rx >= cx && rx < cx + card_w && ry >= cy && ry < cy + CARD_H {
                    let id = m.id.clone();
                    if let Some(pos) = self.detached.iter().position(|d| d.id == id) {
                        self.detached.remove(pos);
                    } else {
                        let col_idx = idx % COLS;
                        let side = if col_idx == 0 { -1 } else { 1 };
                        let offset_index = self.detached.len() as i32 * 28;
                        let x = if side == -1 { 16 } else { WIDTH as i32 - DETACHED_W - 16 };
                        let y = (grid_top + 20 + offset_index).min(HEIGHT as i32 - 240);
                        self.detached.push(Detached { id, x, y, side });
                    }
                    break;
                }
            }
        }

        // draw cards
        for (idx, m) in self.modules[self.active_tab].clone().iter().enumerate() {
            let col = idx % COLS;
            let row = idx / COLS;
            let cx = PAD + col as i32 * (card_w + GAP);
            let cy = grid_top + row as i32 * (CARD_H + GAP);
            let enabled = m.enabled;
            let detached = self.detached.iter().any(|d| d.id == m.id);
            let fill = if enabled { SURFACE_ACTIVE } else { SURFACE };
            canvas.rect(cx, cy, card_w, CARD_H, 12, fill, BORDER);
            canvas.text(cx + 14, cy + 12, &m.name, TEXT);
            canvas.text_muted(cx + 14, cy + 30, &m.desc);

            // switch pill
            let pill_x = cx + card_w - 42;
            let pill_y = cy + 12;
            if enabled {
                canvas.rect_filled(pill_x, pill_y, 32, 18, 9, ACCENT);
                canvas.rect_filled(pill_x + 16, pill_y + 3, 12, 12, 6, [255, 255, 255]);
            } else {
                canvas.rect_filled(pill_x, pill_y, 32, 18, 9, SURFACE_HOVER);
                canvas.rect_filled(pill_x + 3, pill_y + 3, 12, 12, 6, MUTED);
            }

            // key tag
            canvas.rect(cx + 14, cy + CARD_H - 26, 60, 18, 5, SURFACE_HOVER, BORDER);
            canvas.text(cx + 18, cy + CARD_H - 23, &m.key, MUTED);

            // pin indicator
            let pin_text = if detached {
                let side = self.detached.iter().find(|d| d.id == m.id).map(|d| d.side).unwrap_or(1);
                if side == -1 { "<- detached" } else { "detached ->" }
            } else {
                "RMB: settings"
            };
            let ptw = font::text_width(pin_text) as i32;
            canvas.text(cx + card_w - ptw - 14, cy + CARD_H - 23, pin_text, ACCENT);

            // toggle interaction
            let id = self.reserve_id();
            let widget = Widget { id, x: cx, y: cy, w: card_w, h: CARD_H, kind: Kind::Button };
            if self.interact(widget).clicked {
                let tab = self.active_tab;
                if let Some(mm) = self.modules[tab].iter_mut().find(|mm| mm.id == m.id) {
                    mm.enabled = !mm.enabled;
                }
            }
        }

        // detached windows
        let detached_ids: Vec<String> = self.detached.iter().map(|d| d.id.clone()).collect();
        for d in self.detached.clone() {
            let mod_ref = find_module(&self.modules, &d.id);
            let (mx, my) = (d.x, d.y);
            let nset = mod_ref.as_ref().map(|m| m.settings.len()).unwrap_or(0) as i32;
            let body_h = 13 + nset * 46 + 4;
            let win_h = body_h + 34;
            canvas.rect(mx, my, DETACHED_W, win_h, 14, [15, 15, 22], [168, 85, 247]);
            // header (purple)
            canvas.rect_filled(mx + 1, my + 1, DETACHED_W - 2, 32, 14, [168, 85, 247]);
            canvas.rect_filled(mx + 13, my + 14, 7, 7, 4, [255, 255, 255]);
            if let Some(m) = &mod_ref {
                canvas.text(mx + 24, my + 10, &m.name, [255, 255, 255]);
            }
            // close btn
            let cbx = mx + DETACHED_W - 26;
            let cby = my + 8;
            canvas.rect(cbx, cby, 18, 18, 5, [255, 255, 255], BORDER);
            canvas.text(cbx + 5, cby + 1, "x", [15, 15, 22]);
            let id = self.reserve_id();
            let w = Widget { id, x: cbx, y: cby, w: 18, h: 18, kind: Kind::Button };
            if self.interact(w).clicked {
                self.detached.retain(|dd| dd.id != d.id);
            }

            // body
            let mut by = my + 40;
            if let Some(m) = &mod_ref {
                for s in &m.settings {
                    match s.kind {
                        SettingKind::Slider => {
                            canvas.text_muted(mx + 13, by, &s.label);
                            let valstr = format!("{}{}", s.fval, s.unit);
                            let vw = font::text_width(&valstr) as i32;
                            canvas.text(mx + DETACHED_W - 13 - vw, by, &valstr, ACCENT);
                            let tx = mx + 13;
                            let tw = DETACHED_W - 26;
                            canvas.rect_filled(tx, by + 18, tw, 5, 3, SURFACE_HOVER);
                            let frac = ((s.fval - s.min) / (s.max - s.min)).clamp(0.0, 1.0);
                            let filled = (tw as f32 * frac) as i32;
                            if filled > 0 {
                                canvas.rect_filled(tx, by + 18, filled, 5, 3, ACCENT);
                            }
                            canvas.rect_filled(tx + filled - 3, by + 14, 6, 13, 3, TEXT);
                            // slider interaction
                            let id = self.reserve_id();
                            let w = Widget { id, x: tx - 4, y: by + 12, w: tw + 8, h: 24, kind: Kind::Slider { value: (s.fval) as i32, min: s.min as i32, max: s.max as i32 } };
                            let inter = self.interact(w);
                            if let Some(v) = inter.drag_value {
                                // update
                                for tab in self.modules.iter_mut() {
                                    for mm in tab.iter_mut() {
                                        if mm.id == d.id {
                                            for ss in mm.settings.iter_mut() {
                                                if ss.label == s.label {
                                                    ss.fval = v as f32;
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            by += 42;
                        }
                        SettingKind::Select => {
                            canvas.text_muted(mx + 13, by + 4, &s.label);
                            let vx = mx + 13;
                            let vy = by + 20;
                            let vw = DETACHED_W - 26;
                            canvas.rect(vx, vy, vw, 22, 7, SURFACE, BORDER);
                            canvas.text(vx + 8, vy + 4, &s.sval, TEXT);
                            canvas.text_muted(vx + vw - 18, vy + 4, ">");
                            let id = self.reserve_id();
                            let w = Widget { id, x: vx, y: vy, w: vw, h: 22, kind: Kind::Button };
                            if self.interact(w).clicked {
                                for tab in self.modules.iter_mut() {
                                    for mm in tab.iter_mut() {
                                        if mm.id == d.id {
                                            for ss in mm.settings.iter_mut() {
                                                if ss.label == s.label {
                                                    if let Some(pos) = ss.options.iter().position(|o| *o == ss.sval) {
                                                        let next = (pos + 1) % ss.options.len().max(1);
                                                        if !ss.options.is_empty() {
                                                            ss.sval = ss.options[next].clone();
                                                        }
                                                    } else if !ss.options.is_empty() {
                                                        ss.sval = ss.options[0].clone();
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            by += 46;
                        }
                        SettingKind::Color => {
                            canvas.text_muted(mx + 13, by + 4, &s.label);
                            let swx = mx + DETACHED_W - 39;
                            let swy = by + 2;
                            canvas.rect_filled(swx, swy, 26, 20, 6, s.color);
                            canvas.rect(swx, swy, 26, 20, 6, [255, 255, 255], BORDER);
                            by += 30;
                        }
                    }
                }
            }
        }

        // footer hint
        let hy = HEIGHT as i32 - 26;
        canvas.text_muted(PAD, hy, "LKM Вкл/Выкл");
        let t2 = "PKM Открепить окно настроек";
        canvas.text_muted(WIDTH as i32 / 2 - font::text_width(t2) as i32 / 2, hy, t2);
        let t3 = "INSERT Скрыть Main Menu";
        canvas.text(WIDTH as i32 - font::text_width(t3) as i32 - PAD, hy, t3, MUTED);

        // detached drag handled in handle_event; nothing else
        let _ = detached_ids;

        self.pressed = false;
        self.released = false;
    }

    fn button(&mut self, canvas: &mut dyn Surface, label: &str, x: i32, y: i32, w: i32, h: i32) -> bool {
        if !label.is_empty() {
            let tx = x + (w - font::text_width(label) as i32) / 2;
            canvas.text(tx, y + (h - font::GLYPH_H as i32) / 2, label, TEXT);
        }
        let id = self.reserve_id();
        self.interact(Widget { id, x, y, w, h, kind: Kind::Button }).clicked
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
                let value = min as f32 + fraction.clamp(0.0, 1.0) * (max - min) as f32;
                drag_value = Some(value.round() as i32);
            }
        }
        let clicked = self.released && active && hovered;
        if self.released && active {
            self.active = None;
        }
        self.widgets.push(widget);
        Interaction { clicked, drag_value }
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

struct Interaction {
    clicked: bool,
    drag_value: Option<i32>,
}

fn find_module(modules: &[Vec<Module>], id: &str) -> Option<Module> {
    for tab in modules {
        for m in tab {
            if m.id == id {
                return Some(m.clone());
            }
        }
    }
    None
}

fn sl(label: &str, min: f32, max: f32, step: f32, val: f32, unit: &str) -> Setting {
    Setting {
        kind: SettingKind::Slider,
        label: label.to_owned(),
        min,
        max,
        step,
        fval: val,
        unit: unit.to_owned(),
        options: Vec::new(),
        sval: String::new(),
        color: [0, 0, 0],
    }
}
fn se(label: &str, options: &[&str], val: &str) -> Setting {
    Setting {
        kind: SettingKind::Select,
        label: label.to_owned(),
        min: 0.0,
        max: 0.0,
        step: 0.0,
        fval: 0.0,
        unit: String::new(),
        options: options.iter().map(|s| s.to_string()).collect(),
        sval: val.to_owned(),
        color: [0, 0, 0],
    }
}
fn co(label: &str, val: &str) -> Setting {
    let c = hex_color(val);
    Setting {
        kind: SettingKind::Color,
        label: label.to_owned(),
        min: 0.0,
        max: 0.0,
        step: 0.0,
        fval: 0.0,
        unit: String::new(),
        options: Vec::new(),
        sval: String::new(),
        color: c,
    }
}
fn hex_color(s: &str) -> [u8; 3] {
    let s = s.trim_start_matches('#');
    if s.len() >= 6 {
        let r = u8::from_str_radix(&s[0..2], 16).unwrap_or(0);
        let g = u8::from_str_radix(&s[2..4], 16).unwrap_or(0);
        let b = u8::from_str_radix(&s[4..6], 16).unwrap_or(0);
        [r, g, b]
    } else {
        [168, 85, 247]
    }
}
fn m(id: &str, name: &str, desc: &str, key: &str, enabled: bool, settings: Vec<Setting>) -> Module {
    Module { id: id.to_owned(), name: name.to_owned(), desc: desc.to_owned(), key: key.to_owned(), enabled, settings }
}

fn build_modules() -> (Vec<String>, Vec<Vec<Module>>) {
    let combat = vec![
        m("aimbot", "Aim Assist", "Плавная доводка до цели", "MOUSE5", true, vec![
            sl("FOV Радиус", 1.0, 30.0, 0.5, 6.5, "°"),
            sl("Плавность (Smooth)", 1.0, 20.0, 0.5, 7.5, ""),
            se("Приоритет кости", &["Голова", "Шея", "Грудь", "Ближайшая"], "Голова"),
        ]),
        m("rcs", "Recoil Control", "Компенсация паттерна отдачи", "AUTO", true, vec![
            sl("Контроль X", 0.0, 100.0, 1.0, 85.0, "%"),
            sl("Контроль Y", 0.0, 100.0, 1.0, 92.0, "%"),
            sl("Старт с пули", 1.0, 5.0, 1.0, 2.0, ""),
        ]),
        m("trigger", "Triggerbot", "Автовыстрел при наведении", "ALT", false, vec![
            sl("Задержка (Delay)", 0.0, 150.0, 5.0, 25.0, "ms"),
            se("Хитбокс", &["Только голова", "Тело + Голова"], "Только голова"),
        ]),
        m("backtrack", "Backtrack", "Откат хитбоксов по тикам", "PASSIVE", false, vec![
            sl("Окно времени", 10.0, 200.0, 10.0, 80.0, "ms"),
        ]),
        m("autostop", "Quick Stop", "Мгновенная остановка перед выстрелом", "SHIFT", true, vec![
            se("Режим", &["Ранний", "При выстреле"], "Ранний"),
        ]),
        m("nade", "Nade Helper", "Траектория и точки раскидок", "V", false, vec![
            co("Цвет линии", "#a855f7"),
        ]),
    ];
    let visuals = vec![
        m("esp_box", "Player ESP", "Боксы, скелет и полоска HP", "F1", true, vec![
            se("Стиль бокса", &["Углы (Corner)", "Полный", "Скруглённый"], "Скруглённый"),
            co("Цвет видимых", "#a855f7"),
            co("Цвет за стеной", "#6366f1"),
        ]),
        m("chams", "Model Chams", "Шейдерная заливка моделей", "F2", true, vec![
            se("Материал", &["Flat", "Glow Pulse", "Glass"], "Glow Pulse"),
            co("Акцент", "#c084fc"),
        ]),
        m("sound_esp", "Sound Radar", "Волны от шагов и выстрелов", "PASSIVE", false, vec![
            sl("Радиус волны", 10.0, 60.0, 2.0, 32.0, "px"),
            co("Цвет волн", "#8b5cf6"),
        ]),
        m("world", "World Tint", "Ночной режим и тон освещения", "PASSIVE", true, vec![
            sl("Яркость мира", 20.0, 100.0, 5.0, 55.0, "%"),
            co("Оттенок неба", "#4c1d95"),
        ]),
        m("fov_circle", "FOV Indicator", "Отображение радиуса захвата", "PASSIVE", true, vec![
            sl("Толщина линии", 1.0, 4.0, 0.5, 1.5, "px"),
            co("Цвет круга", "#a855f7"),
        ]),
        m("spectators", "Spectator List", "Список наблюдающих игроков", "HUD", true, vec![
            sl("Прозрачность фона", 10.0, 100.0, 5.0, 80.0, "%"),
        ]),
    ];
    let misc = vec![
        m("bhop", "Auto Bhop", "Идеальный тайминг распрыжки", "SPACE", true, vec![
            sl("Шанс попадания", 50.0, 100.0, 5.0, 90.0, "%"),
        ]),
        m("strafer", "Auto Strafer", "Ускорение в воздухе по вектору", "PASSIVE", false, vec![
            sl("Плавность поворота", 1.0, 10.0, 1.0, 6.0, ""),
        ]),
        m("hit_sound", "Hit Marker", "Звук и крестик при попадании", "PASSIVE", true, vec![
            se("Звук", &["Bell", "Skeet", "Soft Click"], "Soft Click"),
            sl("Громкость", 0.0, 100.0, 5.0, 65.0, "%"),
        ]),
        m("radar", "External Radar", "Отдельный радар поверх экрана", "TAB", false, vec![
            sl("Масштаб", 0.5, 2.0, 0.1, 1.1, "x"),
        ]),
    ];
    let config = vec![
        m("cfg_legit", "Legit Profile", "Мягкие настройки для ММ/Premier", "SLOT 1", true, vec![
            se("Автозагрузка", &["Включена", "Выключена"], "Включена"),
        ]),
        m("cfg_semi", "Semi-Rage", "Агрессивный пресет под пистолеты", "SLOT 2", false, vec![
            se("Автозагрузка", &["Включена", "Выключена"], "Выключена"),
        ]),
        m("stream_proof", "Stream Proof", "Скрытие оверлея от OBS и записи", "F9", true, vec![
            se("Режим захвата", &["WDA_EXCLUDEFROMCAPTURE", "Soft Hide"], "WDA_EXCLUDEFROMCAPTURE"),
        ]),
    ];

    let tabs = vec!["Combat".to_owned(), "Visuals".to_owned(), "Misc".to_owned(), "Config".to_owned()];
    let modules = vec![combat, visuals, misc, config];
    (tabs, modules)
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
        let mut c = Canvas::new(&mut pixels, WIDTH, HEIGHT, [0xff0000, 0xff00, 0xff]);
        menu.draw(&mut c, &UiStatus::default());
        assert!(!menu.widgets.is_empty());
        assert!(menu.active.is_none());
    }

    #[test]
    fn card_toggle_changes_enabled() {
        let mut menu = menu();
        // click first card
        let grid_top = HEADER_H + PAD;
        menu.mouse_x = PAD + 5;
        menu.mouse_y = grid_top + 5;
        menu.pressed = true;
        menu.mouse_down = true;
        let mut pixels = canvas();
        let mut c = Canvas::new(&mut pixels, WIDTH, HEIGHT, [0xff0000, 0xff00, 0xff]);
        menu.draw(&mut c, &UiStatus::default());
        menu.released = true;
        menu.mouse_down = false;
        let mut c = Canvas::new(&mut pixels, WIDTH, HEIGHT, [0xff0000, 0xff00, 0xff]);
        menu.draw(&mut c, &UiStatus::default());
        assert!(!menu.modules[0][0].enabled); // was true, toggled to false
    }
}
