//! The ebolb settings menu, drawn with egui.
//!
//! This is a 1:1 port of the old Panorama menu: the same tabs, modules, labels,
//! keys, ranges and defaults. Every widget edits the real [`Config`] through
//! [`Config::set_key`], so the rest of the runtime does not care which renderer
//! produced the change.

use std::sync::{Arc, OnceLock};

use egui::{
    pos2, vec2, Align, Align2, Area, Color32, CornerRadius, FontFamily, FontId, Frame, Layout,
    Margin, Mesh, Order, Pos2, Rect, RichText, ScrollArea, Sense, Shadow, Shape, Stroke,
    StrokeKind, TextStyle, Ui, Vec2,
};

use egui::ecolor::Hsva;

use crate::config::{AimHotkey, ChamsColorMode, Config, UiLanguage};
use crate::ui::input::PhysicalInput;

use super::i18n::{self, tr, tr_owned};

const KEY_MODES: &[(&str, &str)] = &[("hold", "Hold"), ("toggle", "Toggle")];
const ARROW_COLOR_MODES: &[(&str, &str)] = &[("player", "Player"), ("custom", "Custom")];
const CHOICE_WIDTH: f32 = 210.0;

const PICKER_SV: f32 = 176.0;
const PICKER_HUE_HEIGHT: f32 = 12.0;
const PICKER_FIELD_WIDTH: f32 = 44.0;
const PICKER_COLUMN_WIDTH: f32 = 58.0;
const PICKER_WIDTH: f32 = PICKER_SV + 10.0 + PICKER_COLUMN_WIDTH;
const PICKER_HEIGHT: f32 = PICKER_SV + 8.0 + PICKER_HUE_HEIGHT;
const TARGETING_MODES: &[(&str, &str)] = &[("fov", "FOV"), ("distance", "Distance")];
const HEAD_MODES: &[(&str, &str)] = &[("off", "Off"), ("on", "On"), ("smart", "Smart")];
const AFTER_SHOT_MODES: &[(&str, &str)] =
    &[("off", "Off"), ("constant", "Constant"), ("smart", "Smart")];
const COLOR_MODES: &[(&str, &str)] = &[
    ("player", "Player"),
    ("team", "Team"),
    ("custom", "Custom"),
    ("visibility", "Visible / Invisible"),
];
const CHAMS_STYLES: &[(&str, &str)] = &[
    ("flat", "Flat"),
    ("metallic", "Metallic"),
    ("glow", "Glow"),
    ("texture", "Texture"),
    ("othermodels", "r_drawothermodels 2"),
];
const PANEL: Color32 = Color32::from_rgba_premultiplied(14, 18, 22, 235);
const PANEL_TOP: Color32 = Color32::from_rgba_premultiplied(26, 32, 38, 235);
const PANEL_BOTTOM: Color32 = Color32::from_rgba_premultiplied(10, 13, 16, 235);
const TABS_BG: Color32 = Color32::from_rgba_premultiplied(9, 12, 15, 235);
const CARD: Color32 = Color32::from_rgba_premultiplied(18, 23, 28, 170);
const BORDER: Color32 = Color32::from_rgba_premultiplied(24, 24, 24, 24);
const SEPARATOR: Color32 = Color32::from_rgba_premultiplied(20, 20, 20, 20);
const TEXT: Color32 = Color32::from_rgb(232, 236, 240);
const MUTED: Color32 = Color32::from_rgb(138, 148, 158);
const ACCENT: Color32 = Color32::from_rgb(138, 208, 245);
const ACCENT_BG: Color32 = Color32::from_rgb(47, 79, 98);
const TAB_ACTIVE: Color32 = Color32::from_rgb(47, 79, 98);
const PRIMARY: Color32 = Color32::from_rgb(240, 242, 245);
const HEADER_HEIGHT: f32 = 100.0;
const TABS_WIDTH: f32 = 210.0;

pub struct Action {
    pub changed: bool,
    pub close: bool,
    pub disable: bool,
    pub select_config: Option<String>,
    pub create_config: Option<String>,
    drag: Vec2,
}

fn head_family() -> FontFamily {
    FontFamily::Name(Arc::from("vk_head"))
}

fn medium_family() -> FontFamily {
    FontFamily::Name(Arc::from("vk_medium"))
}

fn body_family() -> FontFamily {
    FontFamily::Name(Arc::from("vk_body"))
}

fn head_font(size: f32) -> FontId {
    FontId::new(size, head_family())
}

fn medium_font(size: f32) -> FontId {
    FontId::new(size, medium_family())
}

fn body_font(size: f32) -> FontId {
    FontId::new(size, body_family())
}

fn read_first_font(paths: &[String]) -> Option<Vec<u8>> {
    paths.iter().find_map(|path| std::fs::read(path).ok())
}

fn body_font_paths() -> Vec<String> {
    let mut paths = vec![
        "/usr/share/fonts/truetype/roboto/Roboto-Regular.ttf".to_owned(),
        "/usr/share/fonts/TTF/Roboto-Regular.ttf".to_owned(),
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf".to_owned(),
        "/usr/share/fonts/TTF/DejaVuSans.ttf".to_owned(),
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".to_owned(),
        "/usr/share/fonts/dejavu/DejaVuSans.ttf".to_owned(),
    ];
    if let Ok(home) = std::env::var("HOME") {
        paths.insert(0, format!("{home}/.fonts/Roboto-Regular.ttf"));
    }
    paths
}

fn head_font_paths() -> Vec<String> {
    let mut paths = vec![
        "/usr/share/fonts/TTF/DejaVuSansCondensed-Bold.ttf".to_owned(),
        "/usr/share/fonts/truetype/dejavu/DejaVuSansCondensed-Bold.ttf".to_owned(),
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf".to_owned(),
    ];
    if let Ok(home) = std::env::var("HOME") {
        paths.push(format!("{home}/.fonts/Roboto-Medium.ttf"));
    }
    paths
}

fn medium_font_paths() -> Vec<String> {
    let mut paths = vec![
        "/usr/share/fonts/truetype/roboto/Roboto-Medium.ttf".to_owned(),
        "/usr/share/fonts/TTF/Roboto-Medium.ttf".to_owned(),
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf".to_owned(),
    ];
    if let Ok(home) = std::env::var("HOME") {
        paths.insert(0, format!("{home}/.fonts/Roboto-Medium.ttf"));
    }
    paths
}

/// Applies the fonts and the few global style values the menu relies on.
/// Safe to call every frame; the expensive work happens once per egui context.
/// The overlay crate creates a fresh context whenever the swapchain is
/// recreated, so a process-global flag would leave the new context without the
/// Cyrillic-capable font (and every label would turn into tofu squares).
pub fn configure(ctx: &egui::Context) {
    let configured_id = egui::Id::unique("vk_menu_configured");
    if ctx.data_mut(|data| data.get_temp::<bool>(configured_id).unwrap_or(false)) {
        return;
    }

    let mut fonts = egui::FontDefinitions::default();
    let mut body_key = "Ubuntu-Light".to_owned();
    if let Some(bytes) = read_first_font(&body_font_paths()) {
        fonts.font_data.insert(
            "vk_body".to_owned(),
            Arc::new(egui::FontData::from_owned(bytes)),
        );
        body_key = "vk_body".to_owned();
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts
                .families
                .entry(family)
                .or_default()
                .insert(0, body_key.clone());
        }
    }

    let mut head_key = body_key.clone();
    if let Some(bytes) = read_first_font(&head_font_paths()) {
        fonts.font_data.insert(
            "vk_head".to_owned(),
            Arc::new(egui::FontData::from_owned(bytes)),
        );
        head_key = "vk_head".to_owned();
    }

    let mut medium_key = body_key.clone();
    if let Some(bytes) = read_first_font(&medium_font_paths()) {
        fonts.font_data.insert(
            "vk_medium".to_owned(),
            Arc::new(egui::FontData::from_owned(bytes)),
        );
        medium_key = "vk_medium".to_owned();
    }

    fonts.families.insert(body_family(), vec![body_key.clone()]);
    fonts
        .families
        .insert(head_family(), vec![head_key, body_key.clone()]);
    fonts
        .families
        .insert(medium_family(), vec![medium_key, body_key]);
    ctx.set_fonts(fonts);

    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, head_font(28.0)),
            (TextStyle::Body, body_font(14.0)),
            (
                TextStyle::Monospace,
                FontId::new(13.0, FontFamily::Monospace),
            ),
            (TextStyle::Button, body_font(14.0)),
            (TextStyle::Small, body_font(11.0)),
        ]
        .into();
        style.spacing.item_spacing = Vec2::new(10.0, 8.0);
        style.spacing.button_padding = Vec2::new(12.0, 6.0);
        style.spacing.slider_width = 220.0;
        style.spacing.interact_size.y = 24.0;
        style.spacing.scroll.floating = true;
        style.spacing.scroll.bar_width = 6.0;
        style.spacing.scroll.floating_width = 3.0;
        style.spacing.scroll.floating_allocated_width = 6.0;
        style.spacing.scroll.dormant_handle_opacity = 0.25;
        style.spacing.scroll.active_handle_opacity = 0.55;
        style.spacing.scroll.interact_handle_opacity = 0.8;
        style.spacing.scroll.dormant_background_opacity = 0.0;
        style.spacing.scroll.active_background_opacity = 0.08;
        style.spacing.scroll.interact_background_opacity = 0.12;

        style.visuals.dark_mode = true;
        style.visuals.override_text_color = Some(TEXT);
        style.visuals.window_fill = PANEL;
        style.visuals.panel_fill = PANEL;
        style.visuals.window_stroke = Stroke::new(1.0, BORDER);
        style.visuals.window_corner_radius = CornerRadius::from(2.0);
        style.visuals.menu_corner_radius = CornerRadius::from(2.0);
        style.visuals.window_shadow = Shadow {
            offset: [0, 8],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha(150),
        };
        style.visuals.popup_shadow = Shadow {
            offset: [0, 4],
            blur: 12,
            spread: 0,
            color: Color32::from_black_alpha(140),
        };
        style.visuals.widgets.noninteractive.bg_fill = PANEL;
        style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        style.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, MUTED);
        style.visuals.widgets.inactive.bg_fill = Color32::from_rgba_premultiplied(30, 38, 46, 200);
        style.visuals.widgets.inactive.weak_bg_fill =
            Color32::from_rgba_premultiplied(24, 30, 36, 180);
        style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
        style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
        style.visuals.widgets.hovered.bg_fill = Color32::from_rgba_premultiplied(45, 58, 68, 220);
        style.visuals.widgets.hovered.weak_bg_fill =
            Color32::from_rgba_premultiplied(38, 48, 58, 200);
        style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
        style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, PRIMARY);
        style.visuals.widgets.active.bg_fill = ACCENT_BG;
        style.visuals.widgets.active.weak_bg_fill = ACCENT_BG;
        style.visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
        style.visuals.widgets.active.fg_stroke = Stroke::new(1.0, PRIMARY);
        style.visuals.selection.bg_fill = ACCENT_BG;
        style.visuals.selection.stroke = Stroke::new(1.0, PRIMARY);
        style.visuals.hyperlink_color = ACCENT;
    });
    ctx.data_mut(|data| data.insert_temp(configured_id, true));
}

pub fn show(
    ctx: &egui::Context,
    config: &mut Config,
    open: bool,
    anim: f32,
    pos: &mut Option<Pos2>,
    configs: &[String],
    active_config: &str,
) -> Action {
    i18n::set_language(config.ui_language);

    if config.esp_arrow_color_mode != crate::config::ArrowColorMode::Custom {
        ctx.data_mut(|data| {
            data.remove::<bool>(egui::Id::unique("vk_color_popup"));
        });
    }

    let tabs = build(config);
    let mut action = Action {
        changed: false,
        close: false,
        disable: false,
        select_config: None,
        create_config: None,
        drag: Vec2::ZERO,
    };
    let progress = smoothstep(anim);

    if open && ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
        action.close = true;
    }

    let offset = vec2(0.0, (1.0 - progress) * 10.0);
    let frame = Frame::default()
        .fill(PANEL.gamma_multiply(progress))
        .stroke(Stroke::new(1.0, BORDER.gamma_multiply(progress)))
        .corner_radius(CornerRadius::from(2.0))
        .inner_margin(Margin::same(0))
        .shadow(Shadow {
            offset: [0, 8],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha((150.0 * progress) as u8),
        });

    let viewport = ctx.input(|input| input.viewport_rect());
    let size = Vec2::new(960.0, 620.0);
    let default_pos = viewport.center() - size * 0.5;
    let window_pos = pos.unwrap_or(default_pos);

    let response = egui::Window::new("ebolb")
        .title_bar(false)
        .resizable(false)
        .movable(false)
        .collapsible(false)
        .current_pos(window_pos + offset)
        .fixed_size(size)
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_min_size(size);
            ui.set_opacity(progress);
            paint_panel_background(ui);
            header(ui, &mut action, open);
            accent_line(ui);
            body(ui, &tabs, config, &mut action, open);
        });

    if let Some(inner) = response {
        let mut new_pos = inner.response.rect.min + action.drag - offset;
        let max = (viewport.max - size).max(viewport.min);
        new_pos = new_pos.clamp(viewport.min, max);
        *pos = Some(new_pos);
    }

    settings_window(ctx, config, &mut action, open, configs, active_config);

    action
}

fn settings_id() -> egui::Id {
    egui::Id::unique("vk_settings_open")
}

/// Gear button in the header. Clicking it toggles the separate settings window.
fn gear_button(ui: &mut Ui, open: bool) {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
    let hover = ui
        .ctx()
        .animate_bool_with_time(response.id, response.hovered(), 0.12);
    let shown = ui
        .ctx()
        .data(|data| data.get_temp::<bool>(settings_id()).unwrap_or(false));
    let fill = if shown {
        ACCENT_BG
    } else if hover > 0.5 {
        Color32::from_rgba_premultiplied(45, 58, 68, 220)
    } else {
        Color32::from_rgba_premultiplied(30, 38, 46, 200)
    };
    let border = if shown || hover > 0.5 { ACCENT } else { BORDER };
    ui.painter().rect(
        rect,
        CornerRadius::from(2.0),
        fill,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );

    let color = if shown { PRIMARY } else { TEXT };
    let center = rect.center();
    let outer = 9.0;
    ui.painter()
        .circle_stroke(center, outer * 0.55, Stroke::new(1.5, color));
    for tooth in 0..8 {
        let angle = tooth as f32 * std::f32::consts::TAU / 8.0;
        let dir = vec2(angle.cos(), angle.sin());
        ui.painter().line_segment(
            [center + dir * (outer * 0.72), center + dir * outer],
            Stroke::new(2.4, color),
        );
    }

    if open && response.clicked() {
        let shown = !shown;
        ui.ctx()
            .data_mut(|data| data.insert_temp(settings_id(), shown));
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

/// The separate settings window opened by the header gear.
fn settings_window(
    ctx: &egui::Context,
    config: &mut Config,
    action: &mut Action,
    open: bool,
    configs: &[String],
    active_config: &str,
) {
    let id = settings_id();
    let armed_id = id.with("armed");
    let mut shown = ctx.data(|data| data.get_temp::<bool>(id).unwrap_or(false));
    if !open {
        if shown {
            ctx.data_mut(|data| data.insert_temp(id, false));
        }
        ctx.data_mut(|data| data.insert_temp(armed_id, false));
        return;
    }
    if !shown {
        ctx.data_mut(|data| data.insert_temp(armed_id, false));
        return;
    }

    let viewport = ctx.input(|input| input.viewport_rect());
    let default_pos = pos2(
        (viewport.right() - 344.0 - 24.0).max(viewport.left() + 24.0),
        viewport.top() + 24.0,
    );
    let pos_id = id.with("pos");
    let pos = ctx
        .data(|data| data.get_temp::<Pos2>(pos_id))
        .unwrap_or(default_pos);

    let frame = Frame::default()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::from(2.0))
        .inner_margin(Margin::symmetric(16, 12))
        .shadow(Shadow {
            offset: [0, 8],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha(150),
        });

    let response = egui::Window::new(tr("Settings"))
        .id(id.with("window"))
        .order(Order::Tooltip)
        .open(&mut shown)
        .title_bar(true)
        .collapsible(false)
        .resizable(false)
        .default_pos(default_pos)
        .current_pos(pos)
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(312.0);

            ui.label(
                RichText::new(tr("Config"))
                    .font(medium_font(14.0))
                    .color(TEXT),
            );
            ui.add_space(6.0);
            config_selector(ui, configs, active_config, config, action, open);

            ui.add_space(8.0);
            let name_id = egui::Id::unique("vk_new_config_name");
            let mut new_name = ctx
                .data(|data| data.get_temp::<String>(name_id))
                .unwrap_or_default();
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut new_name)
                        .hint_text(tr("New config name"))
                        .desired_width(176.0),
                );
                let can_create = !new_name.trim().is_empty();
                let button = egui::Button::new(
                    RichText::new(tr("Create"))
                        .font(medium_font(13.0))
                        .color(if can_create { PRIMARY } else { MUTED }),
                )
                .fill(if can_create {
                    ACCENT_BG
                } else {
                    Color32::TRANSPARENT
                })
                .stroke(Stroke::new(1.0, if can_create { ACCENT } else { BORDER }));
                if ui.add_enabled(can_create, button).clicked() {
                    action.create_config = Some(new_name.trim().to_owned());
                    new_name.clear();
                }
            });
            ctx.data_mut(|data| data.insert_temp(name_id, new_name));

            ui.add_space(10.0);
            separator(ui);
            ui.add_space(10.0);

            ui.label(
                RichText::new(tr("Language"))
                    .font(medium_font(14.0))
                    .color(TEXT),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if language_button(ui, config.ui_language == UiLanguage::English, tr("English")) {
                    config_set(config, "ui.language", "en", action);
                }
                if language_button(ui, config.ui_language == UiLanguage::Russian, tr("Russian")) {
                    config_set(config, "ui.language", "ru", action);
                }
            });

            ui.add_space(10.0);
            separator(ui);
            ui.add_space(10.0);

            ui.label(
                RichText::new(tr("Menu scale"))
                    .font(medium_font(14.0))
                    .color(TEXT),
            );
            ui.add_space(4.0);
            let mut scale = config.ui_scale;
            let slider = egui::Slider::new(&mut scale, 0.75..=1.5)
                .step_by(0.05)
                .fixed_decimals(2)
                .suffix("x");
            if ui.add_sized([ui.available_width(), 24.0], slider).changed() {
                config_set(config, "ui.scale", format!("{scale:.2}"), action);
            }

            ui.add_space(10.0);
            separator(ui);
            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(tr("Version"))
                        .font(body_font(13.0))
                        .color(MUTED),
                );
                ui.label(
                    RichText::new(crate::core::build::VERSION)
                        .font(medium_font(13.0))
                        .color(ACCENT),
                );
            });

            ui.add_space(10.0);
            separator(ui);
            ui.add_space(10.0);

            let armed = ctx.data(|data| data.get_temp::<bool>(armed_id).unwrap_or(false));
            if !armed {
                let button = egui::Button::new(
                    RichText::new(tr("Disable cheat"))
                        .font(medium_font(13.0))
                        .color(Color32::from_rgb(255, 138, 138)),
                )
                .fill(Color32::from_rgb(58, 22, 26))
                .stroke(Stroke::new(1.0, Color32::from_rgb(120, 48, 54)));
                if ui.add_sized([ui.available_width(), 30.0], button).clicked() {
                    ctx.data_mut(|data| data.insert_temp(armed_id, true));
                }
            } else {
                ui.label(
                    RichText::new(tr("This removes the menu, HUD and hooks."))
                        .font(body_font(11.0))
                        .color(MUTED),
                );
                ui.add_space(6.0);
                let confirm = egui::Button::new(
                    RichText::new(tr("Click again to confirm"))
                        .font(medium_font(13.0))
                        .color(Color32::WHITE),
                )
                .fill(Color32::from_rgb(150, 40, 45))
                .stroke(Stroke::new(1.0, Color32::from_rgb(220, 90, 96)));
                if ui
                    .add_sized([ui.available_width(), 30.0], confirm)
                    .clicked()
                {
                    action.disable = true;
                }
                ui.add_space(4.0);
                if ui
                    .add_sized(
                        [ui.available_width(), 26.0],
                        egui::Button::new(
                            RichText::new(tr("Cancel"))
                                .font(body_font(12.0))
                                .color(MUTED),
                        )
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::new(1.0, BORDER)),
                    )
                    .clicked()
                {
                    ctx.data_mut(|data| data.insert_temp(armed_id, false));
                }
            }
        });

    if let Some(inner) = response {
        ctx.data_mut(|data| data.insert_temp(pos_id, inner.response.rect.min));
    }
    if !shown {
        ctx.data_mut(|data| data.insert_temp(id, false));
    }
}

fn load_config_profile(name: &str) -> Option<Config> {
    let path = crate::core::paths::config_dir()?.join(format!("{name}.cfg"));
    Config::load(&path).ok().map(|(config, _)| config)
}

fn config_selector(
    ui: &mut Ui,
    configs: &[String],
    active: &str,
    config: &mut Config,
    action: &mut Action,
    open: bool,
) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::hover());
    let response = ui.interact(rect, egui::Id::unique("vk_config_choice"), Sense::click());
    let hover = ui
        .ctx()
        .animate_bool_with_time(response.id, response.hovered(), 0.12);
    ui.painter().rect(
        rect,
        CornerRadius::from(2.0),
        Color32::from_rgba_premultiplied(22, 28, 34, (200.0 + 20.0 * hover) as u8),
        Stroke::new(1.0, if hover > 0.5 { ACCENT } else { BORDER }),
        StrokeKind::Inside,
    );
    ui.painter().text(
        pos2(rect.left() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        tr_owned(active),
        body_font(13.0),
        TEXT,
    );
    let c = pos2(rect.right() - 12.0, rect.center().y);
    let stroke = Stroke::new(1.0, MUTED);
    ui.painter()
        .line_segment([c + vec2(-3.0, -2.0), c + vec2(0.0, 1.0)], stroke);
    ui.painter()
        .line_segment([c + vec2(0.0, 1.0), c + vec2(3.0, -2.0)], stroke);

    if !open {
        return;
    }

    let frame = Frame::default()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::from(2.0))
        .inner_margin(Margin::symmetric(0, 4));
    egui::Popup::menu(&response)
        .id(egui::Id::unique("vk_config_choice_popup"))
        // The settings window itself uses `Order::Tooltip`; a normal menu
        // (`Order::Foreground`) would open underneath it and lose both the
        // drawing and the click to the window.
        .kind(egui::PopupKind::Tooltip)
        .width(width)
        .align(egui::RectAlign::BOTTOM_END)
        .gap(2.0)
        .frame(frame)
        .show(|ui| {
            ui.set_min_width(width);
            egui::ScrollArea::vertical()
                .max_height(240.0)
                .show(ui, |ui| {
                    for name in configs {
                        let selected = name == active;
                        let item_width = ui.available_width();
                        let (item, response) =
                            ui.allocate_exact_size(Vec2::new(item_width, 28.0), Sense::click());
                        let hover = ui.ctx().animate_bool_with_time(
                            response.id.with("hover"),
                            response.hovered(),
                            0.1,
                        );
                        let fill = if selected {
                            ACCENT_BG
                        } else if hover > 0.0 {
                            Color32::from_white_alpha((8.0 * hover) as u8)
                        } else {
                            Color32::TRANSPARENT
                        };
                        ui.painter().rect_filled(item, CornerRadius::ZERO, fill);
                        ui.painter().text(
                            item.center(),
                            Align2::CENTER_CENTER,
                            tr_owned(name),
                            body_font(13.0),
                            if selected { ACCENT } else { TEXT },
                        );
                        if response.clicked() {
                            action.select_config = Some(name.clone());
                            if let Some(loaded) = load_config_profile(name) {
                                *config = loaded;
                            }
                            ui.close();
                        }
                    }
                });
        });
}

fn language_button(ui: &mut Ui, selected: bool, label: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(148.0, 28.0), Sense::click());
    let hover = ui
        .ctx()
        .animate_bool_with_time(response.id, response.hovered(), 0.12);
    let fill = if selected {
        ACCENT_BG
    } else if hover > 0.5 {
        Color32::from_rgba_premultiplied(45, 58, 68, 220)
    } else {
        Color32::from_white_alpha(6)
    };
    ui.painter().rect(
        rect,
        CornerRadius::from(2.0),
        fill,
        Stroke::new(1.0, if selected { ACCENT } else { BORDER }),
        StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        body_font(13.0),
        if selected { PRIMARY } else { TEXT },
    );
    response.clicked()
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn paint_panel_background(ui: &Ui) {
    let rect = ui.max_rect();
    if hao_egui_overlay::backdrop_enabled() && hao_egui_overlay::backdrop_ready() {
        let viewport = ui.ctx().input(|input| input.viewport_rect());
        let uv = Rect::from_min_max(
            pos2(
                (rect.left() - viewport.left()) / viewport.width(),
                (rect.top() - viewport.top()) / viewport.height(),
            ),
            pos2(
                (rect.right() - viewport.left()) / viewport.width(),
                (rect.bottom() - viewport.top()) / viewport.height(),
            ),
        );
        ui.painter().image(
            hao_egui_overlay::backdrop_texture_id(),
            rect,
            uv,
            Color32::WHITE,
        );
        ui.painter().rect_filled(
            rect,
            CornerRadius::ZERO,
            Color32::from_rgba_unmultiplied(8, 11, 15, 205),
        );
    } else {
        let mut mesh = Mesh::default();
        let idx = mesh.vertices.len() as u32;
        mesh.colored_vertex(rect.left_top(), PANEL_TOP);
        mesh.colored_vertex(rect.right_top(), PANEL_TOP);
        mesh.colored_vertex(rect.right_bottom(), PANEL_BOTTOM);
        mesh.colored_vertex(rect.left_bottom(), PANEL_BOTTOM);
        mesh.add_triangle(idx, idx + 1, idx + 2);
        mesh.add_triangle(idx, idx + 2, idx + 3);
        ui.painter().add(Shape::mesh(mesh));
    }

    let scan = scanline_texture(ui.ctx());
    let uv = Rect::from_min_max(
        pos2(0.0, 0.0),
        pos2(rect.width() / 4.0, rect.height() / 4.0),
    );
    ui.painter().image(scan.id(), rect, uv, Color32::WHITE);

    let header = Rect::from_min_size(rect.min, Vec2::new(rect.width(), HEADER_HEIGHT));
    paint_topo(ui.painter(), header);
    paint_glitch_squares(ui.painter(), header);
}

fn scanline_texture(ctx: &egui::Context) -> egui::TextureHandle {
    let id = egui::Id::unique("vk_scanline_texture");
    if let Some(tex) = ctx.data_mut(|data| data.get_temp::<egui::TextureHandle>(id)) {
        return tex;
    }
    let mut pixels = vec![Color32::TRANSPARENT; 16];
    for y in 0..4 {
        for x in 0..4 {
            let alpha = if y == 0 {
                6
            } else if x == 0 {
                3
            } else {
                0
            };
            pixels[y * 4 + x] = Color32::from_white_alpha(alpha);
        }
    }
    let image = egui::ColorImage::new([4, 4], pixels);
    let tex = ctx.load_texture("vk_scanlines", image, egui::TextureOptions::NEAREST_REPEAT);
    ctx.data_mut(|data| data.insert_temp(id, tex.clone()));
    tex
}

fn paint_topo(painter: &egui::Painter, rect: Rect) {
    let stroke = Stroke::new(1.0, Color32::from_white_alpha(8));
    for k in 0..5 {
        let mut points = Vec::with_capacity(41);
        for i in 0..=40 {
            let t = i as f32 / 40.0;
            let x = rect.left() + t * rect.width();
            let y = rect.top() + 10.0 + k as f32 * 14.0 + (t * 12.0 + k as f32 * 0.9).sin() * 4.0;
            points.push(pos2(x, y));
        }
        painter.add(Shape::line(points, stroke));
    }
}

fn paint_glitch_squares(painter: &egui::Painter, rect: Rect) {
    let size = 8.0;
    let gap = 4.0;
    let cols = 7;
    let rows = 4;
    let start_x = rect.right() - 24.0 - cols as f32 * (size + gap);
    let start_y = rect.top() + 18.0;
    for gy in 0..rows {
        for gx in 0..cols {
            let n = (gx * 7 + gy * 13 + 3) % 7;
            let alpha = match n {
                0 => 10,
                1 => 6,
                2 => 3,
                _ => 0,
            };
            if alpha == 0 {
                continue;
            }
            let x = start_x + gx as f32 * (size + gap);
            let y = start_y + gy as f32 * (size + gap);
            let r = Rect::from_min_size(pos2(x, y), Vec2::splat(size));
            painter.rect_filled(r, 0, Color32::from_white_alpha(alpha));
        }
    }
}

fn header(ui: &mut Ui, action: &mut Action, open: bool) {
    let width = ui.available_width();
    ui.allocate_ui_with_layout(
        Vec2::new(width, HEADER_HEIGHT),
        Layout::top_down(Align::Min),
        |ui| {
            let drag = ui.interact(
                ui.max_rect(),
                egui::Id::unique("vk_menu_drag"),
                Sense::drag(),
            );
            if open && drag.dragged() {
                action.drag += drag.drag_delta();
            }
            if open && drag.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
            ui.horizontal(|ui| {
                ui.add_space(26.0);
                ui.vertical(|ui| {
                    ui.add_space(12.0);
                    logo(ui);
                    ui.add_space(1.0);
                    ui.label(
                        RichText::new("CS2 / INTERNAL")
                            .font(body_font(10.0))
                            .extra_letter_spacing(1.8)
                            .color(MUTED),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(18.0);
                    gear_button(ui, open);
                });
            });
        },
    );
}

/// Header brand image, baked from `logo/logo.png` by `logo/logo_rgba.bin`
/// (8-byte little-endian width/height header followed by RGBA pixels).
fn logo_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let id = egui::Id::unique("vk_logo_texture");
    if let Some(tex) = ctx.data_mut(|data| data.get_temp::<egui::TextureHandle>(id)) {
        return Some(tex);
    }

    const RAW: &[u8] = include_bytes!("../../../logo/logo_rgba.bin");
    if RAW.len() < 8 {
        return None;
    }
    let width = u32::from_le_bytes([RAW[0], RAW[1], RAW[2], RAW[3]]) as usize;
    let height = u32::from_le_bytes([RAW[4], RAW[5], RAW[6], RAW[7]]) as usize;
    let pixels: Vec<Color32> = RAW[8..]
        .chunks_exact(4)
        .take(width * height)
        .map(|px| Color32::from_rgba_unmultiplied(px[0], px[1], px[2], px[3]))
        .collect();
    if pixels.len() != width * height || width == 0 || height == 0 {
        return None;
    }

    let image = egui::ColorImage::new([width, height], pixels);
    let tex = ctx.load_texture("vk_logo", image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(id, tex.clone()));
    Some(tex)
}

fn logo(ui: &mut Ui) {
    let height = 60.0;
    match logo_texture(ui.ctx()) {
        Some(tex) => {
            let width = height * tex.size_vec2().x / tex.size_vec2().y;
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
            ui.painter().image(
                tex.id(),
                rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        None => {
            ui.label(
                RichText::new("ebolb")
                    .font(head_font(30.0))
                    .extra_letter_spacing(1.2)
                    .color(PRIMARY),
            );
        }
    }
}

fn gradient_hline(painter: &egui::Painter, rect: Rect, left: Color32, right: Color32) {
    let mut mesh = Mesh::default();
    let idx = mesh.vertices.len() as u32;
    mesh.colored_vertex(rect.left_top(), left);
    mesh.colored_vertex(rect.right_top(), right);
    mesh.colored_vertex(rect.right_bottom(), right);
    mesh.colored_vertex(rect.left_bottom(), left);
    mesh.add_triangle(idx, idx + 1, idx + 2);
    mesh.add_triangle(idx, idx + 2, idx + 3);
    painter.add(Shape::mesh(mesh));
}

fn gradient_vline(painter: &egui::Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = Mesh::default();
    let idx = mesh.vertices.len() as u32;
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(idx, idx + 1, idx + 2);
    mesh.add_triangle(idx, idx + 2, idx + 3);
    painter.add(Shape::mesh(mesh));
}

fn accent_line(ui: &mut Ui) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    let mid = rect.center().x;
    gradient_hline(
        ui.painter(),
        Rect::from_min_max(rect.left_top(), pos2(mid, rect.bottom())),
        Color32::TRANSPARENT,
        ACCENT,
    );
    gradient_hline(
        ui.painter(),
        Rect::from_min_max(pos2(mid, rect.top()), rect.right_bottom()),
        ACCENT,
        Color32::TRANSPARENT,
    );
}

fn accent_short(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(48.0, 2.0), Sense::hover());
    gradient_hline(ui.painter(), rect, ACCENT, Color32::TRANSPARENT);
}

fn body(ui: &mut Ui, tabs: &[Tab], config: &mut Config, action: &mut Action, open: bool) {
    let height = ui.available_height();
    let mut active =
        ui.data_mut(|data| *data.get_temp_mut_or_default::<usize>(egui::Id::unique("vk_menu_tab")));
    active = active.min(tabs.len().saturating_sub(1));
    let initial_active = active;

    let last_active = ui.data_mut(|data| {
        data.get_temp::<usize>(egui::Id::unique("vk_tab_last"))
            .unwrap_or(active)
    });
    let mut tab_anim = ui.data_mut(|data| {
        data.get_temp::<f32>(egui::Id::unique("vk_tab_anim"))
            .unwrap_or(1.0)
    });
    if last_active != active {
        tab_anim = 0.0;
        ui.data_mut(|data| data.insert_temp(egui::Id::unique("vk_tab_last"), active));
    }
    let dt = ui.ctx().input(|input| input.stable_dt).clamp(0.0, 0.05);
    if tab_anim < 1.0 {
        tab_anim = (tab_anim + dt * 8.0).min(1.0);
        ui.ctx().request_repaint();
    }
    let tab_progress = smoothstep(tab_anim);
    let mut content_progress = tab_progress;

    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(TABS_WIDTH, height),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_min_size(Vec2::new(TABS_WIDTH, height));
                    tabs_column(ui, tabs, &mut active, open);
                },
            );
            if active != initial_active {
                content_progress = 0.0;
            }
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), height),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_min_size(Vec2::new(ui.available_width(), height));
                    content_column(ui, &tabs[active], config, action, open, content_progress);
                },
            );
        });
    });

    if active != initial_active {
        tab_anim = 0.0;
        ui.data_mut(|data| data.insert_temp(egui::Id::unique("vk_tab_last"), active));
    }
    ui.data_mut(|data| data.insert_temp(egui::Id::unique("vk_tab_anim"), tab_anim));
    ui.data_mut(|data| data.insert_temp(egui::Id::unique("vk_menu_tab"), active));
}

fn tabs_column(ui: &mut Ui, tabs: &[Tab], active: &mut usize, open: bool) {
    let rect = Rect::from_min_size(
        ui.cursor().min,
        Vec2::new(TABS_WIDTH, ui.available_height()),
    );
    ui.painter().rect_filled(rect, 0, TABS_BG);

    let sep_rect = Rect::from_min_size(
        pos2(rect.right() - 1.0, rect.top()),
        Vec2::new(1.0, rect.height()),
    );
    let mid = sep_rect.center().y;
    gradient_vline(
        ui.painter(),
        Rect::from_min_max(sep_rect.left_top(), pos2(sep_rect.right(), mid)),
        Color32::TRANSPARENT,
        SEPARATOR,
    );
    gradient_vline(
        ui.painter(),
        Rect::from_min_max(pos2(sep_rect.left(), mid), sep_rect.right_bottom()),
        SEPARATOR,
        Color32::TRANSPARENT,
    );

    ui.add_space(18.0);
    ui.horizontal(|ui| {
        ui.add_space(16.0);
        ui.vertical(|ui| {
            ui.set_width(178.0);
            ui.label(
                RichText::new(tr("SECTIONS"))
                    .font(body_font(10.0))
                    .extra_letter_spacing(1.5)
                    .color(MUTED),
            );
            ui.add_space(10.0);
            for (index, tab) in tabs.iter().enumerate() {
                tab_button(ui, tab.label, index == *active, open, || *active = index);
                ui.add_space(4.0);
            }
        });
    });
}

fn tab_button(
    ui: &mut Ui,
    label: &'static str,
    active: bool,
    open: bool,
    mut activate: impl FnMut(),
) {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::click());
    let hover = ui
        .ctx()
        .animate_bool_with_time(response.id, response.hovered(), 0.12);
    let fill = if active {
        TAB_ACTIVE
    } else {
        Color32::from_white_alpha((6.0 * hover) as u8)
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::from(2.0), fill);
    if active {
        let bar = Rect::from_min_size(rect.min, Vec2::new(2.0, rect.height()));
        ui.painter().rect_filled(bar, 0, ACCENT);
    }

    let color = if active {
        ACCENT
    } else if hover > 0.5 {
        TEXT
    } else {
        MUTED
    };
    ui.painter().text(
        pos2(rect.left() + 18.0, rect.center().y),
        Align2::LEFT_CENTER,
        tr(label).to_uppercase(),
        head_font(15.0),
        color,
    );

    if open && response.clicked() {
        activate();
    }
}

fn content_column(
    ui: &mut Ui,
    tab: &Tab,
    config: &mut Config,
    action: &mut Action,
    open: bool,
    progress: f32,
) {
    Frame::default()
        .inner_margin(Margin::symmetric(26, 22))
        .show(ui, |ui| {
            ui.set_min_size(Vec2::new(ui.available_width(), ui.available_height()));
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.multiply_opacity(progress);
                    ui.add_space((1.0 - progress) * 10.0);
                    ui.label(
                        RichText::new(tr(tab.label).to_uppercase())
                            .font(head_font(30.0))
                            .extra_letter_spacing(1.0)
                            .color(PRIMARY),
                    );
                    ui.add_space(6.0);
                    accent_short(ui);
                    ui.add_space(18.0);
                    for module in &tab.modules {
                        module_card(ui, module, config, action, open);
                        ui.add_space(14.0);
                    }
                });
        });
}

fn module_card(ui: &mut Ui, module: &Module, config: &mut Config, action: &mut Action, open: bool) {
    Frame::default()
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::from(2.0))
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(tr(module.name).to_uppercase())
                            .font(medium_font(16.0))
                            .extra_letter_spacing(0.6)
                            .color(TEXT),
                    );
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(tr(module.desc))
                            .font(body_font(11.0))
                            .color(MUTED),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut on = module.on;
                    if toggle(ui, &mut on, open) {
                        module_set(config, &module.key, on, action);
                    }
                });
            });
            if !module.settings.is_empty() {
                separator(ui);
                for (index, setting) in module.settings.iter().enumerate() {
                    if index > 0 {
                        separator(ui);
                    }
                    setting_row(ui, setting, config, action, open);
                }
            }
        });
}

fn separator(ui: &mut Ui) {
    let y = ui.cursor().top();
    let rect = Rect::from_min_size(
        pos2(ui.max_rect().left() + 12.0, y),
        Vec2::new(ui.max_rect().width() - 24.0, 1.0),
    );
    let mid = rect.center().x;
    gradient_hline(
        ui.painter(),
        Rect::from_min_max(rect.left_top(), pos2(mid, rect.bottom())),
        Color32::TRANSPARENT,
        SEPARATOR,
    );
    gradient_hline(
        ui.painter(),
        Rect::from_min_max(pos2(mid, rect.top()), rect.right_bottom()),
        SEPARATOR,
        Color32::TRANSPARENT,
    );
    ui.add_space(6.0);
}

fn setting_key(setting: &Setting) -> &str {
    match setting {
        Setting::Flag { key, .. }
        | Setting::Choice { key, .. }
        | Setting::Keybind { key, .. }
        | Setting::Number { key, .. }
        | Setting::Color { key, .. }
        | Setting::Text { key, .. } => key,
    }
}

fn setting_row(
    ui: &mut Ui,
    setting: &Setting,
    config: &mut Config,
    action: &mut Action,
    open: bool,
) {
    let label = match setting {
        Setting::Flag { label, .. }
        | Setting::Choice { label, .. }
        | Setting::Keybind { label, .. }
        | Setting::Number { label, .. }
        | Setting::Color { label, .. }
        | Setting::Text { label, .. } => *label,
    };
    let row_height = 34.0;
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), row_height), Sense::hover());
    let hover = ui.ctx().animate_bool_with_time(
        egui::Id::unique(("vk_setting_row", setting_key(setting))),
        ui.rect_contains_pointer(rect),
        0.12,
    );
    if hover > 0.0 {
        ui.painter()
            .rect_filled(rect, 0, Color32::from_white_alpha((5.0 * hover) as u8));
    }
    ui.painter().text(
        pos2(rect.left() + 4.0 + 2.0 * hover, rect.center().y),
        Align2::LEFT_CENTER,
        tr(label),
        body_font(14.0),
        TEXT,
    );

    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::right_to_left(Align::Center)),
    );
    child.set_height(row_height);
    match setting {
        Setting::Flag { key, value, .. } => {
            let mut on = *value;
            if toggle(&mut child, &mut on, open) {
                config_set(config, key, if on { "1" } else { "0" }, action);
            }
        }
        Setting::Choice {
            key,
            value,
            options,
            ..
        } => {
            choice_value(&mut child, key, value, options, config, action, open);
        }
        Setting::Keybind { key, value, .. } => {
            keybind_value(&mut child, key, value, config, action, open);
        }
        Setting::Number {
            key,
            value,
            min,
            max,
            step,
            decimals,
            suffix,
            ..
        } => {
            let mut number = *value;
            child.add_sized(
                [72.0, 28.0],
                egui::Label::new(
                    RichText::new(format_number(number, *decimals, suffix))
                        .font(body_font(13.0))
                        .color(PRIMARY),
                ),
            );
            child.add_space(10.0);
            let slider = egui::Slider::new(&mut number, *min..=*max)
                .step_by(*step as f64)
                .show_value(false)
                .trailing_fill(true);
            let changed = child.add_sized([220.0, 24.0], slider).changed();
            if open && changed {
                let text = if *decimals == 0 {
                    format!("{}", number.round() as i64)
                } else {
                    format!("{:.*}", *decimals as usize, number)
                };
                let current = if *decimals == 0 {
                    format!("{}", value.round() as i64)
                } else {
                    format!("{:.*}", *decimals as usize, value)
                };
                // The slider snaps the value onto its step grid, which can add a
                // tiny floating-point error. Only report a change the user can
                // actually see, so switching tabs does not mark the config dirty.
                if text != current {
                    config_set(config, key, text, action);
                }
            }
        }
        Setting::Text { key, value, .. } => {
            let mut text = value.clone();
            let response = child.add_sized(
                [210.0, 28.0],
                egui::TextEdit::singleline(&mut text).hint_text("map name"),
            );
            if open && response.lost_focus() && text != *value {
                config_set(config, key, &text, action);
            }
        }
        Setting::Color { key, value, .. } => {
            let (swatch, _) = child.allocate_exact_size(Vec2::new(210.0, 28.0), Sense::hover());
            let swatch_id = egui::Id::unique(("vk_color_swatch", key));
            let response = child.interact(swatch, swatch_id, Sense::click());
            let hover = ui.ctx().animate_bool_with_time(
                response.id.with("hover"),
                response.hovered(),
                0.12,
            );
            ui.painter().rect(
                swatch,
                CornerRadius::from(2.0),
                Color32::from_rgb(value[0], value[1], value[2]),
                Stroke::new(1.0, if hover > 0.5 { ACCENT } else { BORDER }),
                StrokeKind::Inside,
            );

            let state_id = egui::Id::unique(("vk_color_popup", key));
            let mut popup_open = ui
                .ctx()
                .data_mut(|data| data.get_temp::<bool>(state_id).unwrap_or(false));
            if open && response.clicked() {
                popup_open = !popup_open;
            }
            if let Some(picked) = color_palette(ui, state_id, swatch, *value, &mut popup_open) {
                config_set(config, key, crate::config::format_hex_color(picked), action);
            }
            ui.ctx()
                .data_mut(|data| data.insert_temp(state_id, popup_open));
        }
    }
}

/// Color picker that floats right under the swatch.
///
/// Its right edge is pinned to the swatch's right edge, so it always opens
/// next to the control you clicked instead of drifting across the panel.
/// The animation runs both ways: it fades and slides in over ~0.12 s and keeps
/// drawing while it fades back out, so closing it is not a hard cut.
fn color_palette(
    ui: &mut Ui,
    id: egui::Id,
    anchor: Rect,
    current: [u8; 3],
    open: &mut bool,
) -> Option<[u8; 3]> {
    let ctx = ui.ctx().clone();
    let anim = ctx.animate_bool_with_time(id.with("anim"), *open, 0.12);
    if !*open && anim <= 0.0 {
        return None;
    }

    // Keep the hue while saturation or value drop to zero, when RGB alone can
    // no longer tell which hue the user was on.
    let cache_id = id.with("hsva");
    let mut hsva = ctx
        .data_mut(|data| data.get_temp::<Hsva>(cache_id))
        .unwrap_or_else(|| {
            Hsva::from_srgba_unmultiplied([current[0], current[1], current[2], 255])
        });
    let cached = hsva.to_srgba_unmultiplied();
    if [cached[0], cached[1], cached[2]] != current {
        hsva = Hsva::from_srgba_unmultiplied([current[0], current[1], current[2], 255]);
    }

    let mut rgb = current;
    let mut edited = false;
    let mut field_changed = false;
    let area = Area::new(id)
        .order(Order::Foreground)
        .pivot(Align2::LEFT_TOP)
        .fixed_pos(pos2(anchor.left(), anchor.bottom() + 6.0))
        .show(&ctx, |ui| {
            ui.multiply_opacity(anim);
            ui.add_space((1.0 - anim) * 6.0);
            Frame::default()
                .fill(PANEL)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(CornerRadius::from(2.0))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                    ui.spacing_mut().button_padding = Vec2::new(6.0, 3.0);
                    // Fixed size: the popup never grows or shrinks while the
                    // values change, and the fields always fit three digits.
                    ui.set_min_size(Vec2::new(PICKER_WIDTH, PICKER_HEIGHT));
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(
                            Vec2::new(PICKER_SV, PICKER_HEIGHT),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.set_min_size(Vec2::new(PICKER_SV, PICKER_HEIGHT));
                                sat_value_square(ui, &mut hsva, &mut edited);
                                ui.add_space(8.0);
                                hue_strip(ui, &mut hsva, &mut edited);
                            },
                        );
                        ui.add_space(4.0);
                        if edited {
                            let [r, g, b, _] = hsva.to_srgba_unmultiplied();
                            rgb = [r, g, b];
                        }
                        ui.allocate_ui_with_layout(
                            Vec2::new(PICKER_COLUMN_WIDTH, PICKER_HEIGHT),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.set_min_size(Vec2::new(PICKER_COLUMN_WIDTH, PICKER_HEIGHT));
                                for (label, index) in [("R", 0usize), ("G", 1), ("B", 2)] {
                                    let mut value = u32::from(rgb[index]);
                                    let field = ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(label).font(body_font(11.0)).color(MUTED),
                                        );
                                        ui.add_sized(
                                            [PICKER_FIELD_WIDTH, 20.0],
                                            egui::DragValue::new(&mut value)
                                                .range(0..=255)
                                                .speed(0.5)
                                                .fixed_decimals(0),
                                        )
                                    });
                                    if field.inner.changed() {
                                        rgb[index] = value.min(255) as u8;
                                        field_changed = true;
                                    }
                                    ui.add_space(4.0);
                                }
                            },
                        );
                    });
                });
        });

    if *open
        && !area.response.contains_pointer()
        && (ctx.input(|input| input.pointer.any_pressed())
            || ctx.input(|input| input.key_pressed(egui::Key::Escape)))
    {
        *open = false;
    }
    if anim > 0.0 && anim < 1.0 {
        ctx.request_repaint();
    }

    if field_changed {
        hsva = Hsva::from_srgba_unmultiplied([rgb[0], rgb[1], rgb[2], 255]);
        edited = true;
    }
    ctx.data_mut(|data| data.insert_temp(cache_id, hsva));

    (edited && rgb != current).then_some(rgb)
}

/// Saturation/value square for the current hue.
fn sat_value_square(ui: &mut Ui, hsva: &mut Hsva, edited: &mut bool) {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(PICKER_SV), Sense::click_and_drag());
    let hue = Color32::from(Hsva {
        h: hsva.h,
        s: 1.0,
        v: 1.0,
        a: 1.0,
    });
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), Color32::WHITE);
    mesh.colored_vertex(rect.right_top(), hue);
    mesh.colored_vertex(rect.right_bottom(), Color32::BLACK);
    mesh.colored_vertex(rect.left_bottom(), Color32::BLACK);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(Shape::mesh(mesh));

    if let Some(pos) = response.interact_pointer_pos() {
        if response.is_pointer_button_down_on() || response.clicked() {
            hsva.s = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            hsva.v = 1.0 - ((pos.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
            *edited = true;
        }
    }

    let marker = pos2(
        rect.left() + hsva.s * rect.width(),
        rect.top() + (1.0 - hsva.v) * rect.height(),
    );
    ui.painter()
        .circle_stroke(marker, 5.0, Stroke::new(1.5, Color32::WHITE));
    ui.painter().circle_stroke(
        marker,
        6.5,
        Stroke::new(1.0, Color32::from_black_alpha(140)),
    );
}

/// Hue strip under the saturation/value square.
fn hue_strip(ui: &mut Ui, hsva: &mut Hsva, edited: &mut bool) {
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(PICKER_SV, PICKER_HUE_HEIGHT),
        Sense::click_and_drag(),
    );
    let mut mesh = Mesh::default();
    for step in 0..=6 {
        let t = step as f32 / 6.0;
        let color = Color32::from(Hsva {
            h: t,
            s: 1.0,
            v: 1.0,
            a: 1.0,
        });
        let x = rect.left() + t * rect.width();
        mesh.colored_vertex(pos2(x, rect.top()), color);
        mesh.colored_vertex(pos2(x, rect.bottom()), color);
    }
    for step in 0..6u32 {
        let base = step * 2;
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base + 1, base + 2, base + 3);
    }
    ui.painter().add(Shape::mesh(mesh));

    if let Some(pos) = response.interact_pointer_pos() {
        if response.is_pointer_button_down_on() || response.clicked() {
            hsva.h = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            *edited = true;
        }
    }

    let x = rect.left() + hsva.h * rect.width();
    ui.painter().rect_stroke(
        Rect::from_min_max(pos2(x - 1.5, rect.top()), pos2(x + 1.5, rect.bottom())),
        CornerRadius::ZERO,
        Stroke::new(1.5, Color32::WHITE),
        StrokeKind::Inside,
    );
}

fn choice_value(
    ui: &mut Ui,
    key: &str,
    value: &str,
    options: &[(&'static str, &'static str)],
    config: &mut Config,
    action: &mut Action,
    open: bool,
) {
    let current = options
        .iter()
        .find(|(candidate, _)| *candidate == value)
        .map(|(_, label)| *label)
        .unwrap_or(value);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(CHOICE_WIDTH, 28.0), Sense::hover());
    let response = ui.interact(rect, egui::Id::unique(("vk_choice", key)), Sense::click());
    let hover = ui
        .ctx()
        .animate_bool_with_time(response.id, response.hovered(), 0.12);
    ui.painter().rect_filled(
        rect,
        CornerRadius::from(2.0),
        Color32::from_white_alpha((6.0 * hover) as u8),
    );
    ui.painter().text(
        pos2(rect.right() - 22.0, rect.center().y),
        Align2::RIGHT_CENTER,
        tr_owned(current),
        body_font(13.0),
        TEXT,
    );
    let c = pos2(rect.right() - 12.0, rect.center().y);
    let stroke = Stroke::new(1.0, MUTED);
    ui.painter()
        .line_segment([c + vec2(-3.0, -2.0), c + vec2(0.0, 1.0)], stroke);
    ui.painter()
        .line_segment([c + vec2(0.0, 1.0), c + vec2(3.0, -2.0)], stroke);

    if !open {
        return;
    }

    // Long lists (the skybox selector has every installed map) no longer fit on
    // a 1080p screen as one column, so spread them over three and keep the
    // popup inside the screen with a scroll area.
    let columns = if options.len() > 9 {
        3
    } else if options.len() > 4 {
        2
    } else {
        1
    };
    let item_width = if columns > 1 {
        (CHOICE_WIDTH * 0.8).floor()
    } else {
        CHOICE_WIDTH
    };
    let popup_width = item_width * columns as f32;
    let max_height = (ui.ctx().content_rect().height() * 0.6).max(140.0);
    let frame = Frame::default()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::from(2.0))
        .inner_margin(Margin::symmetric(0, 4));
    egui::Popup::menu(&response)
        .id(egui::Id::unique(("vk_choice_popup", key)))
        .width(popup_width)
        .align(egui::RectAlign::BOTTOM_END)
        .gap(2.0)
        .frame(frame)
        .show(|ui| {
            ui.set_min_width(popup_width);
            egui::ScrollArea::vertical()
                .max_height(max_height)
                .show(ui, |ui| {
                    for row in options.chunks(columns) {
                        ui.horizontal(|ui| {
                            for (candidate, label) in row {
                                let selected = *candidate == value;
                                let (item, response) = ui.allocate_exact_size(
                                    Vec2::new(item_width, 28.0),
                                    Sense::click(),
                                );
                                let hover = ui.ctx().animate_bool_with_time(
                                    response.id.with("hover"),
                                    response.hovered(),
                                    0.1,
                                );
                                let fill = if selected {
                                    ACCENT_BG
                                } else if hover > 0.0 {
                                    Color32::from_white_alpha((8.0 * hover) as u8)
                                } else {
                                    Color32::TRANSPARENT
                                };
                                ui.painter().rect_filled(item, CornerRadius::ZERO, fill);
                                ui.painter().text(
                                    item.center(),
                                    Align2::CENTER_CENTER,
                                    tr(*label),
                                    body_font(13.0),
                                    if selected { ACCENT } else { TEXT },
                                );
                                if response.clicked() {
                                    config_set(config, key, candidate, action);
                                    ui.close();
                                }
                            }
                        });
                    }
                });
        });
}

#[derive(Clone)]
struct KeybindCapture {
    key: String,
    baseline: Vec<PhysicalInput>,
}

fn capture_id() -> egui::Id {
    egui::Id::unique("vk_keybind_capture")
}

fn swallow_click_id() -> egui::Id {
    egui::Id::unique("vk_keybind_swallow_click")
}

fn pressed_inputs() -> Option<Vec<PhysicalInput>> {
    let mut inputs = crate::ui::input::pressed_inputs();
    if !crate::ui::input::is_wayland() {
        let x11 = super::input::pressed_scancodes();
        if inputs.is_none() && x11.is_empty() {
            return None;
        }
        let list = inputs.get_or_insert_with(Vec::new);
        for code in x11 {
            let input = PhysicalInput::Key(code);
            if !list.contains(&input) {
                list.push(input);
            }
        }
    }
    inputs
}

fn physical_to_hotkey(input: PhysicalInput) -> Option<AimHotkey> {
    match input {
        PhysicalInput::Key(code) => Some(AimHotkey::Key(code)),
        PhysicalInput::Mouse(1) => Some(AimHotkey::Mouse1),
        PhysicalInput::Mouse(2) => Some(AimHotkey::Mouse3),
        PhysicalInput::Mouse(3) => Some(AimHotkey::Mouse2),
        PhysicalInput::Mouse(4) => Some(AimHotkey::Mouse4),
        PhysicalInput::Mouse(5) => Some(AimHotkey::Mouse5),
        PhysicalInput::Mouse(_) => None,
    }
}

fn keybind_value(
    ui: &mut Ui,
    key: &str,
    value: &str,
    config: &mut Config,
    action: &mut Action,
    open: bool,
) {
    let id = capture_id();
    let mut capture: Option<KeybindCapture> = ui.ctx().data(|data| data.get_temp(id));
    let capturing = capture.as_ref().is_some_and(|state| state.key == key);
    let swallow_key: Option<String> = ui.ctx().data_mut(|data| data.get_temp(swallow_click_id()));
    let swallow_click = swallow_key.as_deref() == Some(key);
    if swallow_click {
        // Keep the guard while the bound button is still held; the click that
        // would otherwise restart capture arrives on release.
        let mouse_held = pressed_inputs().is_some_and(|inputs| {
            inputs
                .iter()
                .any(|input| matches!(input, PhysicalInput::Mouse(_)))
        });
        if !mouse_held {
            ui.ctx()
                .data_mut(|data| data.remove::<String>(swallow_click_id()));
        }
    }

    let has_bind = AimHotkey::parse(value).map_or(true, |hotkey| !hotkey.is_none());
    let mut clear_clicked = false;

    // The right-to-left layout places the first widget at the right edge, so
    // the cross is allocated before the bind to sit to its right. The slot is
    // reserved while capturing to keep the bind from jumping.
    if has_bind {
        let (clear_rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
        if !capturing {
            let clear_response = ui.interact(
                clear_rect,
                egui::Id::unique(("vk_keybind_clear", key)),
                Sense::click(),
            );
            let clear_hover =
                ui.ctx()
                    .animate_bool_with_time(clear_response.id, clear_response.hovered(), 0.12);
            if clear_hover > 0.0 {
                ui.painter().rect_filled(
                    clear_rect,
                    CornerRadius::from(2.0),
                    Color32::from_white_alpha((8.0 * clear_hover) as u8),
                );
            }
            let center = clear_rect.center();
            let arm = 4.0;
            let stroke = Stroke::new(1.4, if clear_hover > 0.5 { PRIMARY } else { MUTED });
            ui.painter()
                .line_segment([center + vec2(-arm, -arm), center + vec2(arm, arm)], stroke);
            ui.painter()
                .line_segment([center + vec2(-arm, arm), center + vec2(arm, -arm)], stroke);
            if open && clear_response.clicked() && !swallow_click {
                clear_clicked = true;
            }
        }
        ui.add_space(6.0);
    }

    let (rect, _) = ui.allocate_exact_size(Vec2::new(CHOICE_WIDTH, 28.0), Sense::hover());
    let response = ui.interact(rect, egui::Id::unique(("vk_keybind", key)), Sense::click());
    let hover = ui
        .ctx()
        .animate_bool_with_time(response.id, response.hovered(), 0.12);

    ui.painter().rect(
        rect,
        CornerRadius::from(2.0),
        if capturing {
            ACCENT_BG
        } else {
            Color32::from_white_alpha((6.0 * hover) as u8)
        },
        Stroke::new(
            1.0,
            if capturing {
                ACCENT
            } else {
                Color32::TRANSPARENT
            },
        ),
        StrokeKind::Inside,
    );

    let label = if capturing {
        tr("Press a key...").to_owned()
    } else {
        AimHotkey::parse(value)
            .map(AimHotkey::label)
            .map(|label| tr_owned(&label))
            .unwrap_or_else(|| value.to_owned())
    };
    ui.painter().text(
        pos2(rect.right() - 12.0, rect.center().y),
        Align2::RIGHT_CENTER,
        label,
        body_font(13.0),
        if capturing { PRIMARY } else { TEXT },
    );

    if !open {
        if capture.is_some() {
            ui.ctx().data_mut(|data| data.remove::<KeybindCapture>(id));
        }
        return;
    }

    if clear_clicked {
        config_set(config, key, "none", action);
        capture = None;
        ui.ctx().data_mut(|data| data.remove::<KeybindCapture>(id));
    } else if response.clicked() && !swallow_click {
        capture = if capturing {
            None
        } else {
            Some(KeybindCapture {
                key: key.to_owned(),
                baseline: pressed_inputs().unwrap_or_default(),
            })
        };
        ui.ctx().data_mut(|data| {
            if let Some(state) = &capture {
                data.insert_temp(id, state.clone());
            } else {
                data.remove::<KeybindCapture>(id);
            }
        });
    }

    let Some(state) = capture else {
        return;
    };
    if state.key != key {
        return;
    }

    ui.ctx().request_repaint();
    ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);

    let Some(inputs) = pressed_inputs() else {
        return;
    };
    let Some(&input) = inputs.iter().find(|input| !state.baseline.contains(input)) else {
        return;
    };

    match input {
        // Escape cancels the capture.
        PhysicalInput::Key(41) => {}
        // Backspace and Delete clear the binding instead of capturing them.
        PhysicalInput::Key(42) | PhysicalInput::Key(76) => {
            config_set(config, key, "none", action);
        }
        PhysicalInput::Mouse(_) => {
            if let Some(hotkey) = physical_to_hotkey(input) {
                config_set(config, key, hotkey.as_string(), action);
            }
            ui.ctx()
                .data_mut(|data| data.insert_temp(swallow_click_id(), key.to_owned()));
        }
        other => {
            if let Some(hotkey) = physical_to_hotkey(other) {
                config_set(config, key, hotkey.as_string(), action);
            }
        }
    }

    ui.ctx().data_mut(|data| data.remove::<KeybindCapture>(id));
}

fn toggle(ui: &mut Ui, on: &mut bool, open: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    let hover = ui
        .ctx()
        .animate_bool_with_time(response.id, response.hovered(), 0.12);
    let box_rect = Rect::from_center_size(rect.center(), Vec2::splat(18.0));
    let border = if *on {
        ACCENT
    } else if hover > 0.5 {
        MUTED
    } else {
        BORDER
    };
    ui.painter().rect(
        box_rect,
        CornerRadius::from(2.0),
        if *on { ACCENT_BG } else { Color32::TRANSPARENT },
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    if *on {
        let p1 = box_rect.left_top() + vec2(4.0, 9.0);
        let p2 = box_rect.left_top() + vec2(7.5, 12.5);
        let p3 = box_rect.left_top() + vec2(14.0, 5.5);
        ui.painter()
            .line_segment([p1, p2], Stroke::new(1.6, PRIMARY));
        ui.painter()
            .line_segment([p2, p3], Stroke::new(1.6, PRIMARY));
    }
    if open && response.clicked() {
        *on = !*on;
        true
    } else {
        false
    }
}

fn config_set(config: &mut Config, key: &str, value: impl AsRef<str>, action: &mut Action) {
    if config.set_key(key, value.as_ref()) {
        action.changed = true;
    }
}

fn module_set(config: &mut Config, key: &str, on: bool, action: &mut Action) {
    config_set(config, key, if on { "1" } else { "0" }, action);
}

fn format_number(value: f32, decimals: u32, suffix: &str) -> String {
    if decimals == 0 {
        format!("{}{}", value.round() as i64, suffix)
    } else {
        format!("{:.*}{}", decimals as usize, value, suffix)
    }
}

struct Tab {
    label: &'static str,
    modules: Vec<Module>,
}

struct Module {
    name: &'static str,
    desc: &'static str,
    key: String,
    on: bool,
    settings: Vec<Setting>,
}

enum Setting {
    Flag {
        label: &'static str,
        key: String,
        value: bool,
    },
    Choice {
        label: &'static str,
        key: String,
        value: String,
        options: &'static [(&'static str, &'static str)],
    },
    Keybind {
        label: &'static str,
        key: String,
        value: String,
    },
    Number {
        label: &'static str,
        key: String,
        value: f32,
        min: f32,
        max: f32,
        step: f32,
        decimals: u32,
        suffix: &'static str,
    },
    Color {
        label: &'static str,
        key: String,
        value: [u8; 3],
    },
    Text {
        label: &'static str,
        key: String,
        value: String,
    },
}

fn build(config: &Config) -> Vec<Tab> {
    vec![
        Tab {
            label: "ESP",
            modules: vec![
                module(
                    "Player ESP",
                    "Player boxes and health",
                    "esp.enabled",
                    config.esp_enabled,
                    esp_settings(config),
                ),
                chams_module(config),
            ],
        },
        Tab {
            label: "World",
            modules: vec![module(
                "Night Mode",
                "Dark world, dead sun, night sky",
                "night_mode.enabled",
                config.night_mode.enabled,
                vec![
                    number(
                        "Walls hue",
                        "night_mode.walls_hsv_h",
                        config.night_mode.walls_hsv[0],
                        0.0,
                        1.0,
                        0.01,
                        2,
                        "",
                    ),
                    number(
                        "Walls saturation",
                        "night_mode.walls_hsv_s",
                        config.night_mode.walls_hsv[1],
                        0.0,
                        1.0,
                        0.01,
                        2,
                        "",
                    ),
                    number(
                        "Walls value",
                        "night_mode.walls_hsv_v",
                        config.night_mode.walls_hsv[2],
                        0.0,
                        1.0,
                        0.01,
                        2,
                        "",
                    ),
                    number(
                        "Overlay transparency",
                        "night_mode.overlay_transparency",
                        config.night_mode.overlay_transparency,
                        0.0,
                        1.0,
                        0.01,
                        2,
                        "",
                    ),
                    number(
                        "Exposure",
                        "night_mode.exposure",
                        config.night_mode.exposure,
                        0.05,
                        8.0,
                        0.05,
                        2,
                        "x",
                    ),
                    choice(
                        "Skybox map",
                        "night_mode.skybox_map",
                        config.night_mode.skybox_map.clone(),
                        skybox_maps(),
                    ),
                    color_f(
                        "Skybox tint",
                        "night_mode.skybox_tint",
                        config.night_mode.skybox_tint,
                    ),
                ],
            )],
        },
        Tab {
            label: "HUD",
            modules: vec![
                module(
                    "Bomb HUD",
                    "Bomb timer and plant alert",
                    "bomb_timer.enabled",
                    config.bomb_timer_enabled,
                    vec![
                        flag(
                            "Plant Alert",
                            "bomb_plant_alert.enabled",
                            config.bomb_plant_alert_enabled,
                        ),
                        flag(
                            "Defuse Countdown",
                            "bomb_timer.show_defuse_countdown",
                            config.bomb_timer_show_defuse_countdown,
                        ),
                    ],
                ),
                module(
                    "Game Info",
                    "Ping, FPS, CPU, GPU and memory",
                    "game_info.enabled",
                    config.game_info_enabled,
                    Vec::new(),
                ),
                module(
                    "Spectator List",
                    "Players currently spectating you",
                    "spectator_list.enabled",
                    config.spectator_list_enabled,
                    Vec::new(),
                ),
                module(
                    "Killfeed Saver",
                    "Keep your kill notices visible across the round",
                    "killfeed_preserver.enabled",
                    config.killfeed_preserver_enabled,
                    Vec::new(),
                ),
                module(
                    "FOV Circle",
                    "Aimbot FOV circle",
                    "aimbot.fov_circle",
                    config.aimbot.fov_circle,
                    Vec::new(),
                ),
                module(
                    "Debug",
                    "On-screen debug info",
                    "debug.enabled",
                    config.debug_enabled,
                    Vec::new(),
                ),
            ],
        },
        Tab {
            label: "Misc",
            modules: vec![
                module(
                    "Auto Bhop",
                    "Hold Space to spam bunny hops",
                    "misc.auto_bhop",
                    config.auto_bhop_enabled,
                    vec![flag(
                        "Auto Strafe",
                        "misc.auto_strafe",
                        config.auto_strafe_enabled,
                    )],
                ),
                module(
                    "Grenade Predict",
                    "Grenade trajectory, landing icon and fuse timer",
                    "grenade_predict.enabled",
                    config.grenade_predict_enabled,
                    Vec::new(),
                ),
                module(
                    "Impact changer",
                    "Recolor shots, explosions, fire and smoke",
                    "impact_changer.enabled",
                    config.impact_changer.enabled,
                    vec![
                        flag("Shots", "impact_changer.shots", config.impact_changer.shots),
                        color_f(
                            "Shots color",
                            "impact_changer.shots_color",
                            config.impact_changer.shots_color,
                        ),
                        flag(
                            "Explosions",
                            "impact_changer.explosion",
                            config.impact_changer.explosion,
                        ),
                        color_f(
                            "Explosion color",
                            "impact_changer.explosion_color",
                            config.impact_changer.explosion_color,
                        ),
                        flag("Fire", "impact_changer.fire", config.impact_changer.fire),
                        color_f(
                            "Fire color",
                            "impact_changer.fire_color",
                            config.impact_changer.fire_color,
                        ),
                        flag("Smoke", "impact_changer.smoke", config.impact_changer.smoke),
                        color_f(
                            "Smoke color",
                            "impact_changer.smoke_color",
                            config.impact_changer.smoke_color,
                        ),
                    ],
                ),
            ],
        },
        Tab {
            label: "Combat",
            modules: vec![
                module(
                    "Aimbot",
                    "Aim by writing view angles directly",
                    "aimbot.enabled",
                    config.aimbot_enabled,
                    vec![
                        keybind("Keybind", "aimbot.hotkey", config.aimbot.hotkey.as_string()),
                        choice(
                            "Activation",
                            "aimbot.mode",
                            config.aimbot.mode.as_str(),
                            KEY_MODES,
                        ),
                        choice(
                            "Targeting",
                            "aimbot.targeting_mode",
                            config.aimbot.targeting_mode.as_str(),
                            TARGETING_MODES,
                        ),
                        flag(
                            "Friendlies",
                            "aimbot.target_friendlies",
                            config.aimbot.target_friendlies,
                        ),
                        flag(
                            "Flash Check",
                            "aimbot.flash_check",
                            config.aimbot.flash_check,
                        ),
                        flag(
                            "Wall Check",
                            "aimbot.visibility_check",
                            config.aimbot.visibility_check,
                        ),
                        number(
                            "FOV",
                            "aimbot.fov",
                            config.aimbot.fov,
                            0.0,
                            180.0,
                            0.1,
                            1,
                            "°",
                        ),
                        number(
                            "Smooth",
                            "aimbot.smooth",
                            config.aimbot.smooth,
                            0.0,
                            19.0,
                            0.1,
                            1,
                            "",
                        ),
                        number(
                            "Inertia",
                            "aimbot.inertia",
                            config.aimbot.inertia,
                            0.0,
                            1.0,
                            0.01,
                            2,
                            "",
                        ),
                        number(
                            "Pitch Scale",
                            "aimbot.pitch_scale",
                            config.aimbot.pitch_scale,
                            0.0,
                            2.0,
                            0.01,
                            2,
                            "x",
                        ),
                        number(
                            "Yaw Scale",
                            "aimbot.yaw_scale",
                            config.aimbot.yaw_scale,
                            0.0,
                            2.0,
                            0.01,
                            2,
                            "x",
                        ),
                        number(
                            "Prediction",
                            "aimbot.prediction_time",
                            config.aimbot.prediction_time,
                            0.0,
                            0.25,
                            0.001,
                            3,
                            "s",
                        ),
                        number(
                            "Start Bullet",
                            "aimbot.start_bullet",
                            config.aimbot.start_bullet as f32,
                            0.0,
                            20.0,
                            1.0,
                            0,
                            "",
                        ),
                    ],
                ),
                module(
                    "Triggerbot",
                    "Shoot the target under the crosshair",
                    "triggerbot.enabled",
                    config.triggerbot.enabled,
                    vec![
                        keybind(
                            "Keybind",
                            "triggerbot.hotkey",
                            config.triggerbot.hotkey.as_string(),
                        ),
                        choice(
                            "Activation",
                            "triggerbot.mode",
                            config.triggerbot.mode.as_str(),
                            KEY_MODES,
                        ),
                        choice(
                            "Head Mode",
                            "triggerbot.head_mode",
                            config.triggerbot.head_mode.as_str(),
                            HEAD_MODES,
                        ),
                        flag(
                            "Micro Adjust",
                            "triggerbot.micro_adjust",
                            config.triggerbot.micro_adjust,
                        ),
                        number(
                            "Micro Smooth",
                            "triggerbot.micro_adjust_smooth",
                            config.triggerbot.micro_adjust_smooth,
                            0.0,
                            19.0,
                            0.1,
                            2,
                            "",
                        ),
                        number(
                            "Micro FOV",
                            "triggerbot.micro_adjust_fov",
                            config.triggerbot.micro_adjust_fov,
                            0.0,
                            30.0,
                            0.1,
                            1,
                            "",
                        ),
                        flag(
                            "Friendlies",
                            "triggerbot.target_friendlies",
                            config.triggerbot.target_friendlies,
                        ),
                        flag(
                            "Flash Check",
                            "triggerbot.flash_check",
                            config.triggerbot.flash_check,
                        ),
                        flag(
                            "Scope Check",
                            "triggerbot.scope_check",
                            config.triggerbot.scope_check,
                        ),
                        flag(
                            "Velocity Check",
                            "triggerbot.velocity_check",
                            config.triggerbot.velocity_check,
                        ),
                        number(
                            "Delay Min",
                            "triggerbot.delay_min_ms",
                            config.triggerbot.delay_min_ms as f32,
                            0.0,
                            5000.0,
                            10.0,
                            0,
                            "ms",
                        ),
                        number(
                            "Delay Max",
                            "triggerbot.delay_max_ms",
                            config.triggerbot.delay_max_ms as f32,
                            0.0,
                            5000.0,
                            10.0,
                            0,
                            "ms",
                        ),
                        number(
                            "Shot Duration",
                            "triggerbot.shot_duration_ms",
                            config.triggerbot.shot_duration_ms as f32,
                            0.0,
                            5000.0,
                            10.0,
                            0,
                            "ms",
                        ),
                        choice(
                            "After Shot",
                            "triggerbot.after_shot_mode",
                            config.triggerbot.after_shot_mode.as_str(),
                            AFTER_SHOT_MODES,
                        ),
                        number(
                            "After Shot Delay",
                            "triggerbot.after_shot_delay_ms",
                            config.triggerbot.after_shot_delay_ms as f32,
                            0.0,
                            5000.0,
                            10.0,
                            0,
                            "ms",
                        ),
                    ],
                ),
                module(
                    "RCS",
                    "Recoil compensation by writing view angles",
                    "rcs.enabled",
                    config.rcs.enabled,
                    vec![
                        number(
                            "Pitch Strength",
                            "rcs.strength_pitch",
                            config.rcs.strength_pitch,
                            0.0,
                            1.0,
                            0.01,
                            2,
                            "",
                        ),
                        number(
                            "Yaw Strength",
                            "rcs.strength_yaw",
                            config.rcs.strength_yaw,
                            0.0,
                            1.0,
                            0.01,
                            2,
                            "",
                        ),
                        number(
                            "Acceleration",
                            "rcs.acceleration",
                            config.rcs.acceleration,
                            0.0,
                            2.0,
                            0.01,
                            2,
                            "x",
                        ),
                        number(
                            "Accel Pitch",
                            "rcs.accel_pitch",
                            config.rcs.accel_pitch,
                            0.05,
                            4.0,
                            0.05,
                            2,
                            "x",
                        ),
                        number(
                            "Accel Yaw",
                            "rcs.accel_yaw",
                            config.rcs.accel_yaw,
                            0.05,
                            4.0,
                            0.05,
                            2,
                            "x",
                        ),
                    ],
                ),
            ],
        },
    ]
}

fn module(
    name: &'static str,
    desc: &'static str,
    key: impl Into<String>,
    on: bool,
    settings: Vec<Setting>,
) -> Module {
    Module {
        name,
        desc,
        key: key.into(),
        on,
        settings,
    }
}

fn flag(label: &'static str, key: impl Into<String>, value: bool) -> Setting {
    Setting::Flag {
        label,
        key: key.into(),
        value,
    }
}

fn choice(
    label: &'static str,
    key: impl Into<String>,
    value: impl Into<String>,
    options: &'static [(&'static str, &'static str)],
) -> Setting {
    Setting::Choice {
        label,
        key: key.into(),
        value: value.into(),
        options,
    }
}

fn keybind(label: &'static str, key: impl Into<String>, value: impl Into<String>) -> Setting {
    Setting::Keybind {
        label,
        key: key.into(),
        value: value.into(),
    }
}

fn color(label: &'static str, key: impl Into<String>, value: [u8; 3]) -> Setting {
    Setting::Color {
        label,
        key: key.into(),
        value,
    }
}

/// Float colour (0..1 per channel) rendered with the byte-based colour widget.
fn color_f(label: &'static str, key: impl Into<String>, value: [f32; 3]) -> Setting {
    color(
        label,
        key,
        [
            (value[0].clamp(0.0, 1.0) * 255.0).round() as u8,
            (value[1].clamp(0.0, 1.0) * 255.0).round() as u8,
            (value[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        ],
    )
}

/// Map ids discovered from the installed `csgo/maps/*.vpk` files. Leaked once
/// so the egui choice control can keep the `&'static` options it expects.
fn skybox_maps() -> &'static [(&'static str, &'static str)] {
    static MAPS: OnceLock<Vec<(&'static str, &'static str)>> = OnceLock::new();
    MAPS.get_or_init(|| {
        let mut maps = vec![("", "Current map")];
        let root = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|p| p.to_path_buf()))
            .and_then(|bin| bin.parent().map(|p| p.to_path_buf()))
            .and_then(|game| game.parent().map(|p| p.to_path_buf()))
            .map(|game| game.join("csgo/maps"));
        if let Some(root) = root {
            if let Ok(entries) = std::fs::read_dir(root) {
                let mut names: Vec<String> = entries
                    .filter_map(Result::ok)
                    .filter_map(|entry| {
                        let name = entry.file_name().into_string().ok()?;
                        let stem = name.strip_suffix(".vpk")?;
                        let lower = stem.to_ascii_lowercase();
                        (lower.starts_with("de_")
                            || lower.starts_with("cs_")
                            || lower.starts_with("ar_")
                            || lower.starts_with("dz_")
                            || lower.starts_with("gd_"))
                        .then_some(stem.to_owned())
                    })
                    .collect();
                names.sort();
                names.dedup();
                for name in names {
                    maps.push((
                        Box::leak(name.clone().into_boxed_str()),
                        Box::leak(name.into_boxed_str()),
                    ));
                }
            }
        }
        maps
    })
}

fn text(label: &'static str, key: impl Into<String>, value: impl Into<String>) -> Setting {
    Setting::Text {
        label,
        key: key.into(),
        value: value.into(),
    }
}

#[allow(clippy::too_many_arguments)]
fn number(
    label: &'static str,
    key: impl Into<String>,
    value: f32,
    min: f32,
    max: f32,
    step: f32,
    decimals: u32,
    suffix: &'static str,
) -> Setting {
    Setting::Number {
        label,
        key: key.into(),
        value,
        min,
        max,
        step,
        decimals,
        suffix,
    }
}

fn esp_settings(config: &Config) -> Vec<Setting> {
    let mut settings = vec![
        number("Size", "esp.size", config.esp_size, 0.5, 2.0, 0.05, 2, "x"),
        flag(
            "Ignore Teammates",
            "esp.hide_teammates",
            config.esp_hide_teammates,
        ),
        choice(
            "Arrow Color",
            "esp.arrow_color_mode",
            config.esp_arrow_color_mode.as_str(),
            ARROW_COLOR_MODES,
        ),
    ];
    if config.esp_arrow_color_mode == crate::config::ArrowColorMode::Custom {
        settings.push(color(
            "Custom Color",
            "esp.arrow_color",
            config.esp_arrow_color,
        ));
    }
    settings
}

fn chams_module(config: &Config) -> Module {
    let settings = &config.chams;
    let mut rows = vec![
        flag("Only enemies", "chams.only_enemies", settings.only_enemies),
        flag("Visible model", "chams.visible", settings.visible),
        flag(
            "Invisible (through walls)",
            "chams.invisible",
            settings.invisible,
        ),
        choice(
            "Color mode",
            "chams.color_mode",
            settings.color_mode.as_str(),
            COLOR_MODES,
        ),
        choice(
            "Style",
            "chams.style",
            settings.style.as_str(),
            CHAMS_STYLES,
        ),
    ];

    // Player mode is automatic and intentionally has no color pickers.
    match settings.color_mode {
        ChamsColorMode::Player => {}
        ChamsColorMode::Team => {
            rows.push(color("T color", "chams.team_t", settings.team_t_color));
            rows.push(color("CT color", "chams.team_ct", settings.team_ct_color));
        }
        ChamsColorMode::Custom => {
            rows.push(color(
                "Custom color",
                "chams.custom_color",
                settings.custom_color,
            ));
        }
        ChamsColorMode::Visibility => {
            rows.push(color(
                "Visible color",
                "chams.visible_color",
                settings.visible_color,
            ));
            rows.push(color(
                "Invisible color",
                "chams.invisible_color",
                settings.invisible_color,
            ));
        }
    }

    module(
        "Chams",
        "Player model tint and outline through walls",
        "chams.enabled",
        settings.enabled,
        rows,
    )
}

#[cfg(test)]
fn show_menu(
    ctx: &egui::Context,
    config: &mut Config,
    open: bool,
    anim: f32,
    pos: &mut Option<Pos2>,
) -> Action {
    show(ctx, config, open, anim, pos, &[], "default")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_window_renders_config_profiles() {
        let ctx = egui::Context::default();
        let mut config = Config::default();
        ctx.data_mut(|data| data.insert_temp(settings_id(), true));
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1920.0, 1080.0),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_pass(input, |ctx| {
            configure(ctx);
            let mut pos = None;
            show(
                ctx,
                &mut config,
                true,
                1.0,
                &mut pos,
                &["default".to_owned(), "other".to_owned()],
                "default",
            );
        });
        output.textures_delta.clear();
    }

    #[test]
    fn config_popup_is_clickable_above_the_settings_window() {
        let ctx = egui::Context::default();
        let mut config = Config::default();
        ctx.data_mut(|data| data.insert_temp(settings_id(), true));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        let configs = vec!["default".to_owned(), "other".to_owned()];
        let mut run = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut result = None;
            let mut output = ctx.run_pass(input, |ctx| {
                configure(ctx);
                let mut pos = None;
                result = Some(show(
                    ctx,
                    &mut config,
                    true,
                    1.0,
                    &mut pos,
                    &configs,
                    "default",
                ));
            });
            output.textures_delta.clear();
            result.expect("menu action")
        };
        let press = |pos: egui::Pos2, pressed: bool| {
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            }]
        };

        run(Vec::new());
        let control = ctx
            .read_response(egui::Id::unique("vk_config_choice"))
            .expect("config selector")
            .rect;
        let center = control.center();
        run(vec![egui::Event::PointerMoved(center)]);
        run(press(center, true));
        run(press(center, false));
        // First popup pass only measures; the second one is interactive.
        run(Vec::new());

        let popup = ctx
            .read_response(egui::Id::unique("vk_config_choice_popup"))
            .expect("config popup")
            .rect;
        // Frame top padding is 4 px, items are 28 px tall, so this is the
        // center of the second profile ("other").
        let item = pos2(popup.center().x, popup.top() + 4.0 + 28.0 + 14.0);
        run(vec![egui::Event::PointerMoved(item)]);
        run(press(item, true));
        let action = run(press(item, false));

        assert_eq!(action.select_config.as_deref(), Some("other"));
    }

    #[test]
    fn every_menu_key_is_a_real_config_key() {
        let config = Config::default();
        let mut keys = Vec::new();
        for tab in build(&config) {
            for module in tab.modules {
                keys.push(module.key);
                for setting in module.settings {
                    match setting {
                        Setting::Flag { key, .. }
                        | Setting::Choice { key, .. }
                        | Setting::Keybind { key, .. }
                        | Setting::Number { key, .. }
                        | Setting::Color { key, .. }
                        | Setting::Text { key, .. } => keys.push(key),
                    }
                }
            }
        }
        assert!(!keys.is_empty());
        for key in keys {
            let mut copy = config.clone();
            assert!(
                copy.set_key(&key, "1"),
                "menu key {key} is not accepted by Config::set_key"
            );
        }
    }

    #[test]
    fn renders_every_tab_without_panicking() {
        let ctx = egui::Context::default();
        let mut config = Config::default();
        for tab in 0..build(&config).len() {
            ctx.data_mut(|data| data.insert_temp(egui::Id::unique("vk_menu_tab"), tab));
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1920.0, 1080.0),
                )),
                ..Default::default()
            };
            let mut output = ctx.run_pass(input, |ctx| {
                configure(ctx);
                let mut pos = None;
                let action = show_menu(ctx, &mut config, true, 1.0, &mut pos);
                assert!(!action.changed, "tab {tab} changed");
            });
            output.textures_delta.clear();
        }
    }

    #[test]
    fn custom_arrow_color_is_a_real_config_key() {
        let mut config = Config::default();
        config.esp_arrow_color_mode = crate::config::ArrowColorMode::Custom;
        let keys: Vec<String> = build(&config)
            .into_iter()
            .flat_map(|tab| tab.modules)
            .flat_map(|module| module.settings)
            .map(|setting| setting_key(&setting).to_owned())
            .collect();
        assert!(keys.iter().any(|key| key == "esp.hide_teammates"));
        assert!(keys.iter().any(|key| key == "esp.arrow_color"));

        let mut copy = config.clone();
        assert!(copy.set_key("esp.arrow_color", "#ff8800"));
        assert_eq!(copy.esp_arrow_color, [255, 136, 0]);
    }

    #[test]
    fn renders_the_color_palette_when_open() {
        let ctx = egui::Context::default();
        let mut config = Config::default();
        config.esp_arrow_color_mode = crate::config::ArrowColorMode::Custom;
        ctx.data_mut(|data| {
            data.insert_temp(egui::Id::unique("vk_menu_tab"), 0usize);
            data.insert_temp(
                egui::Id::unique(("vk_color_popup", "esp.arrow_color".to_owned())),
                true,
            );
        });
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1920.0, 1080.0),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_pass(input, |ctx| {
            configure(ctx);
            let mut pos = None;
            let action = show_menu(ctx, &mut config, true, 1.0, &mut pos);
            assert!(!action.changed);
        });
        output.textures_delta.clear();
    }

    #[test]
    fn color_popup_opens_right_under_the_swatch() {
        let ctx = egui::Context::default();
        let mut config = Config::default();
        config.esp_arrow_color_mode = crate::config::ArrowColorMode::Custom;
        ctx.data_mut(|data| {
            data.insert_temp(egui::Id::unique("vk_menu_tab"), 0usize);
            data.insert_temp(
                egui::Id::unique(("vk_color_popup", "esp.arrow_color".to_owned())),
                true,
            );
        });
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1920.0, 1080.0),
            )),
            ..Default::default()
        };
        for _ in 0..2 {
            let mut output = ctx.run_pass(input.clone(), |ctx| {
                configure(ctx);
                let mut pos = None;
                show_menu(ctx, &mut config, true, 1.0, &mut pos);
            });
            output.textures_delta.clear();
        }

        let swatch = ctx
            .read_response(egui::Id::unique((
                "vk_color_swatch",
                "esp.arrow_color".to_owned(),
            )))
            .expect("swatch response")
            .rect;
        let popup = ctx
            .memory(|memory| {
                memory.area_rect(egui::Id::unique((
                    "vk_color_popup",
                    "esp.arrow_color".to_owned(),
                )))
            })
            .expect("popup area");
        assert!(
            (popup.left() - swatch.left()).abs() < 8.0,
            "popup {popup:?} is not aligned with swatch {swatch:?}"
        );
        assert!(
            popup.top() >= swatch.bottom(),
            "popup {popup:?} overlaps swatch {swatch:?}"
        );
    }

    fn popup_rect_for(color: [u8; 3]) -> egui::Rect {
        let ctx = egui::Context::default();
        let mut config = Config::default();
        config.esp_arrow_color_mode = crate::config::ArrowColorMode::Custom;
        config.esp_arrow_color = color;
        ctx.data_mut(|data| {
            data.insert_temp(egui::Id::unique("vk_menu_tab"), 0usize);
            data.insert_temp(
                egui::Id::unique(("vk_color_popup", "esp.arrow_color".to_owned())),
                true,
            );
        });
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1920.0, 1080.0),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_pass(input, |ctx| {
            configure(ctx);
            let mut pos = None;
            show_menu(ctx, &mut config, true, 1.0, &mut pos);
        });
        output.textures_delta.clear();
        ctx.read_response(egui::Id::unique((
            "vk_color_popup",
            "esp.arrow_color".to_owned(),
        )))
        .expect("popup response")
        .rect
    }

    #[test]
    fn choice_popup_matches_the_control() {
        let ctx = egui::Context::default();
        let mut config = Config::default();
        ctx.data_mut(|data| data.insert_temp(egui::Id::unique("vk_menu_tab"), 0usize));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        let mut run = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_pass(input, |ctx| {
                configure(ctx);
                let mut pos = None;
                show_menu(ctx, &mut config, true, 1.0, &mut pos);
            });
            output.textures_delta.clear();
        };

        run(Vec::new());
        let control = ctx
            .read_response(egui::Id::unique(("vk_choice", "esp.arrow_color_mode")))
            .expect("choice control")
            .rect;
        let center = control.center();
        run(vec![egui::Event::PointerMoved(center)]);
        run(vec![egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        }]);
        run(vec![egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }]);
        run(Vec::new());

        let popup = ctx
            .read_response(egui::Id::unique((
                "vk_choice_popup",
                "esp.arrow_color_mode",
            )))
            .expect("choice popup")
            .rect;
        // The popup box adds its 1 px border on each side and egui keeps a
        // couple of points around the anchor, so allow a tiny difference.
        assert!(
            (popup.width() - control.width()).abs() <= 3.0,
            "popup {popup:?} is not as wide as control {control:?}"
        );
        assert!(
            (popup.right() - control.right()).abs() <= 5.0,
            "popup {popup:?} is not aligned with control {control:?}"
        );
    }

    #[test]
    fn color_popup_keeps_a_constant_size() {
        let white = popup_rect_for([255, 255, 255]).size();
        let dark = popup_rect_for([1, 2, 3]).size();
        assert!(
            (white.x - dark.x).abs() < 0.5 && (white.y - dark.y).abs() < 0.5,
            "popup resized between colors: {white:?} vs {dark:?}"
        );
    }

    #[test]
    fn all_tabs_are_present() {
        let labels: Vec<&str> = build(&Config::default())
            .iter()
            .map(|tab| tab.label)
            .collect();
        for expected in ["ESP", "World", "HUD", "Misc", "Combat"] {
            assert!(labels.contains(&expected), "missing tab {expected}");
        }
    }

    #[test]
    fn hud_tab_has_game_info() {
        let tabs = build(&Config::default());
        let hud = tabs.iter().find(|tab| tab.label == "HUD").unwrap();
        assert!(
            hud.modules
                .iter()
                .any(|module| module.key == "game_info.enabled"),
            "HUD tab is missing Game Info"
        );
        assert!(
            hud.modules
                .iter()
                .any(|module| module.key == "killfeed_preserver.enabled"),
            "HUD tab is missing Killfeed Saver"
        );
    }
}

#[cfg(test)]
mod keybind_tests {
    use super::*;

    #[test]
    fn clicking_the_bind_button_starts_capture() {
        let ctx = egui::Context::default();
        let mut config = Config::default();
        ctx.data_mut(|data| data.insert_temp(egui::Id::unique("vk_menu_tab"), 4usize));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        let mut run = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_pass(input, |ctx| {
                configure(ctx);
                let mut pos = None;
                show_menu(ctx, &mut config, true, 1.0, &mut pos);
            });
            output.textures_delta.clear();
        };
        run(Vec::new());
        let control = ctx
            .read_response(egui::Id::unique(("vk_keybind", "aimbot.hotkey")))
            .expect("keybind control")
            .rect;
        let center = control.center();
        run(vec![egui::Event::PointerMoved(center)]);
        run(vec![egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        }]);
        run(vec![egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }]);
        run(Vec::new());
        let capture = ctx.data(|data| data.get_temp::<KeybindCapture>(capture_id()));
        assert_eq!(
            capture.map(|capture| capture.key),
            Some("aimbot.hotkey".to_owned()),
            "capture did not start"
        );
    }
    #[test]
    fn clicking_the_cross_clears_the_bind() {
        let ctx = egui::Context::default();
        let mut config = Config::default();
        config.aimbot.hotkey = AimHotkey::Mouse5;
        ctx.data_mut(|data| data.insert_temp(egui::Id::unique("vk_menu_tab"), 4usize));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        let mut run = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_pass(input, |ctx| {
                configure(ctx);
                let mut pos = None;
                show_menu(ctx, &mut config, true, 1.0, &mut pos);
            });
            output.textures_delta.clear();
        };
        run(Vec::new());
        let clear = ctx
            .read_response(egui::Id::unique(("vk_keybind_clear", "aimbot.hotkey")))
            .expect("clear button")
            .rect;
        let center = clear.center();
        run(vec![egui::Event::PointerMoved(center)]);
        run(vec![egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        }]);
        run(vec![egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }]);
        run(Vec::new());
        assert_eq!(config.aimbot.hotkey, AimHotkey::None);
    }
}
