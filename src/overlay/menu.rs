//! The VibeKill settings menu, drawn with egui.
//!
//! This is a 1:1 port of the Panorama menu that used to live in
//! `src/panorama/menu.rs`: the same tabs, modules, labels, keys, ranges and
//! defaults. Every widget edits the real [`Config`] through [`Config::set_key`],
//! so the rest of the runtime does not care which renderer produced the change.

use std::sync::Arc;

use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontFamily, FontId, Frame, Layout, Margin,
    Mesh, Pos2, Rect, RichText, ScrollArea, Sense, Shadow, Shape, Stroke, StrokeKind, TextStyle,
    Ui, Vec2,
};

use crate::config::{Config, GlowSettings};

const KEY_MODES: &[(&str, &str)] = &[("hold", "Hold"), ("toggle", "Toggle")];
const TARGETING_MODES: &[(&str, &str)] = &[("fov", "FOV"), ("distance", "Distance")];
const COLOR_MODES: &[(&str, &str)] = &[
    ("player_or_team", "Player / Team"),
    ("team", "Team"),
    ("health", "Health"),
    ("enemy_ally", "Enemy / Ally"),
];
const HOTKEYS: &[(&str, &str)] = &[
    ("none", "None"),
    ("mouse1", "Mouse 1"),
    ("mouse2", "Mouse 2"),
    ("mouse4", "Mouse 4"),
    ("mouse5", "Mouse 5"),
    ("alt", "Alt"),
    ("ctrl", "Ctrl"),
    ("shift", "Shift"),
    ("space", "Space"),
    ("key:8", "E"),
    ("key:20", "Q"),
    ("key:9", "F"),
    ("key:7", "D"),
    ("key:22", "S"),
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
const HEADER_HEIGHT: f32 = 84.0;
const TABS_WIDTH: f32 = 210.0;

pub struct Action {
    pub changed: bool,
    pub close: bool,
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
) -> Action {
    let tabs = build(config);
    let mut action = Action {
        changed: false,
        close: false,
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

    let response = egui::Window::new("VIBEKILL")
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

    action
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
                    ui.add_space(16.0);
                    ui.label(
                        RichText::new("VIBEKILL")
                            .font(head_font(30.0))
                            .extra_letter_spacing(1.2)
                            .color(PRIMARY),
                    );
                    ui.add_space(1.0);
                    ui.label(
                        RichText::new("CS2 / INTERNAL")
                            .font(body_font(10.0))
                            .extra_letter_spacing(1.8)
                            .color(MUTED),
                    );
                });
            });
        },
    );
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
                RichText::new("РАЗДЕЛЫ")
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

fn tab_button(ui: &mut Ui, label: &str, active: bool, open: bool, mut activate: impl FnMut()) {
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
        label.to_uppercase(),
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
                        RichText::new(tab.label.to_uppercase())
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
                        RichText::new(module.name.to_uppercase())
                            .font(medium_font(16.0))
                            .extra_letter_spacing(0.6)
                            .color(TEXT),
                    );
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(module.desc)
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
        Setting::Flag { key, .. } | Setting::Choice { key, .. } | Setting::Number { key, .. } => {
            key
        }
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
        | Setting::Number { label, .. } => *label,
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
        label,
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
                config_set(config, key, text, action);
            }
        }
    }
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
    let (rect, response) = ui.allocate_exact_size(Vec2::new(210.0, 28.0), Sense::click());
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
        current,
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
        .inner_margin(Margin::symmetric(4, 4));
    egui::Popup::menu(&response)
        .width(210.0)
        .frame(frame)
        .show(|ui| {
            for (candidate, label) in options {
                let selected = *candidate == value;
                let width = ui.available_width();
                if ui
                    .add_sized(
                        [width, 28.0],
                        egui::Button::new(
                            RichText::new(*label)
                                .font(body_font(13.0))
                                .color(if selected { ACCENT } else { TEXT }),
                        )
                        .fill(if selected {
                            ACCENT_BG
                        } else {
                            Color32::TRANSPARENT
                        })
                        .stroke(Stroke::NONE)
                        .corner_radius(0),
                    )
                    .clicked()
                {
                    config_set(config, key, candidate, action);
                    ui.close();
                }
            }
        });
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
}

fn build(config: &Config) -> Vec<Tab> {
    vec![
        Tab {
            label: "ESP",
            modules: vec![
                module(
                    "Player ESP",
                    "Метка и здоровье игроков",
                    "esp.enabled",
                    config.esp_enabled,
                    Vec::new(),
                ),
                glow_module(
                    "Model Glow",
                    "Подсветка моделей игроков",
                    "glow.model",
                    &config.model_glow,
                ),
                glow_module(
                    "Outline Glow",
                    "Контур игроков через стены",
                    "glow.outline",
                    &config.outline_glow,
                ),
            ],
        },
        Tab {
            label: "World",
            modules: vec![module(
                "Night Mode",
                "Ночное небо, солнце, туман и источники света карты",
                "night_mode.enabled",
                config.night_mode.enabled,
                vec![
                    number(
                        "Яркость",
                        "night_mode.brightness",
                        config.night_mode.brightness,
                        0.01,
                        1.0,
                        0.01,
                        2,
                        "",
                    ),
                    number(
                        "Компенсация",
                        "night_mode.compensation",
                        config.night_mode.compensation,
                        -2.0,
                        2.0,
                        0.05,
                        2,
                        "",
                    ),
                    flag(
                        "Post-processing (экспозиция)",
                        "night_mode.post_processing",
                        config.night_mode.post_processing,
                    ),
                    flag("Ночное небо", "night_mode.sky", config.night_mode.sky),
                    flag(
                        "Приглушить источники света",
                        "night_mode.lights",
                        config.night_mode.lights,
                    ),
                    flag(
                        "Приглушить освещение мира",
                        "night_mode.world_light",
                        config.night_mode.world_light,
                    ),
                ],
            )],
        },
        Tab {
            label: "HUD",
            modules: vec![
                module(
                    "Bomb HUD",
                    "Таймер бомбы и постановки",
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
                    "FOV Circle",
                    "Круг FOV аимбота на экране",
                    "aimbot.fov_circle",
                    config.aimbot.fov_circle,
                    Vec::new(),
                ),
                module(
                    "Debug",
                    "Отладочная информация на экране",
                    "debug.enabled",
                    config.debug_enabled,
                    Vec::new(),
                ),
            ],
        },
        Tab {
            label: "Combat",
            modules: vec![
                module(
                    "Aimbot",
                    "Автонаведение по прямой записи углов",
                    "aimbot.enabled",
                    config.aimbot_enabled,
                    vec![
                        choice(
                            "Keybind",
                            "aimbot.hotkey",
                            config.aimbot.hotkey.as_string(),
                            HOTKEYS,
                        ),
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
                    "Стрельба по цели под прицелом",
                    "triggerbot.enabled",
                    config.triggerbot.enabled,
                    vec![
                        choice(
                            "Keybind",
                            "triggerbot.hotkey",
                            config.triggerbot.hotkey.as_string(),
                            HOTKEYS,
                        ),
                        choice(
                            "Activation",
                            "triggerbot.mode",
                            config.triggerbot.mode.as_str(),
                            KEY_MODES,
                        ),
                        flag(
                            "Head Only",
                            "triggerbot.head_only",
                            config.triggerbot.head_only,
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
                    ],
                ),
                module(
                    "RCS",
                    "Компенсация отдачи записью углов",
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
                            "Smooth",
                            "rcs.smooth",
                            config.rcs.smooth,
                            1.0,
                            20.0,
                            0.1,
                            2,
                            "x",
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

fn glow_module(
    name: &'static str,
    desc: &'static str,
    prefix: &'static str,
    settings: &GlowSettings,
) -> Module {
    let mut rows = Vec::new();
    rows.push(flag(
        "Только враги",
        format!("{prefix}.only_enemies"),
        settings.only_enemies,
    ));
    rows.push(choice(
        "Режим цвета",
        format!("{prefix}.player_color_mode"),
        settings.color_mode.as_str(),
        COLOR_MODES,
    ));
    for (label, key, value) in [
        (
            "Свой цвет: синий",
            "player_blue_hue",
            settings.player_blue_hue,
        ),
        (
            "Свой цвет: зелёный",
            "player_green_hue",
            settings.player_green_hue,
        ),
        (
            "Свой цвет: жёлтый",
            "player_yellow_hue",
            settings.player_yellow_hue,
        ),
        (
            "Свой цвет: оранжевый",
            "player_orange_hue",
            settings.player_orange_hue,
        ),
        (
            "Свой цвет: фиолетовый",
            "player_purple_hue",
            settings.player_purple_hue,
        ),
        ("T (террористы)", "team_t_hue", settings.team_t_hue),
        ("CT (спецназ)", "team_ct_hue", settings.team_ct_hue),
        ("Ниже 50 HP", "low_health_hue", settings.low_health_hue),
        ("Выше 50 HP", "high_health_hue", settings.high_health_hue),
        ("Свой", "ally_hue", settings.ally_hue),
        ("Враг", "enemy_hue", settings.enemy_hue),
    ] {
        rows.push(number(
            label,
            format!("{prefix}.{key}"),
            value as f32,
            0.0,
            359.0,
            1.0,
            0,
            "°",
        ));
    }

    module(
        name,
        desc,
        format!("{prefix}.enabled"),
        settings.enabled,
        rows,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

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
                        | Setting::Number { key, .. } => keys.push(key),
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
        for tab in 0..4 {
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
                let action = show(ctx, &mut config, true, 1.0, &mut pos);
                assert!(!action.changed);
            });
            output.textures_delta.clear();
        }
    }

    #[test]
    fn all_tabs_are_present() {
        let labels: Vec<&str> = build(&Config::default())
            .iter()
            .map(|tab| tab.label)
            .collect();
        for expected in ["ESP", "World", "HUD", "Combat"] {
            assert!(labels.contains(&expected), "missing tab {expected}");
        }
    }
}
