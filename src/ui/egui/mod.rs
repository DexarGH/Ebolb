//! egui overlay: the settings menu and the in-world player ESP.
//!
//! [`hao_egui_overlay`] hooks the game's Vulkan/OpenGL swapchain and runs
//! [`draw`] on the render thread. The runtime publishes the latest [`Frame`]
//! and [`Config`] through [`publish_frame`]; the menu edits a private copy of
//! the config and hands it back through [`crate::ui::submit_config`], so the
//! runtime keeps owning persistence and the feature tick.

mod esp;
mod filter;
mod grenade;
mod i18n;
mod menu;
mod weapons;

use crate::ui::input::x11 as input;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Level, Metadata, Subscriber};

use crate::config::Config;
use crate::core::logging;
use crate::features::Frame;
use crate::ui::{self, UiStatus};

struct State {
    config: Config,
    frame: Frame,
    status: UiStatus,
    in_game: bool,
    menu_open: bool,
    menu_anim: f32,
    menu_pos: Option<egui::Pos2>,
    insert_down: bool,
    configs: Vec<String>,
    active_config: String,
}

impl State {
    fn new() -> Self {
        Self {
            config: Config::default(),
            frame: Frame::default(),
            status: UiStatus::default(),
            in_game: false,
            menu_open: false,
            menu_anim: 0.0,
            menu_pos: None,
            insert_down: false,
            configs: Vec::new(),
            active_config: String::new(),
        }
    }
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// Whether the overlay has anything to render. When it does not, hiding it
/// skips egui's per-frame UI pass and keeps the swapchain present path short.
fn needed(state: &State) -> bool {
    state.menu_open
        || state.menu_anim > 0.0
        || state.config.esp_enabled
        || state.config.grenade_predict_enabled
        || (state.in_game && state.config.night_mode.enabled)
}
/// CPU time of the last overlay draw, published for the debug HUD.
static DRAW_NANOS: AtomicU64 = AtomicU64::new(0);

/// Last overlay draw duration in milliseconds (0 before the first draw).
pub fn last_draw_millis() -> f32 {
    DRAW_NANOS.load(Ordering::Relaxed) as f32 / 1_000_000.0
}

struct DrawTimer(Instant);

impl Drop for DrawTimer {
    fn drop(&mut self) {
        DRAW_NANOS.store(self.0.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }
}

/// Installs the overlay hooks. Call once from the runtime thread.
pub fn start() {
    // `hao-egui-overlay` reports through `tracing`; forward it to the normal
    // ebolb log so hook failures are visible.
    match tracing::subscriber::set_global_default(LogSubscriber) {
        Ok(()) => logging::info("egui overlay: tracing subscriber installed"),
        Err(error) => logging::warn(format!(
            "egui overlay: tracing subscriber unavailable: {error}"
        )),
    }

    hao_egui_overlay::set_scale(1.0);
    hao_egui_overlay::on_frame(draw);
    hao_egui_overlay::init();
    logging::info(format!(
        "egui overlay: hooks installed (visible={})",
        hao_egui_overlay::is_visible()
    ));
}

struct LogSubscriber;

impl Subscriber for LogSubscriber {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let metadata = event.metadata();
        let mut visitor = MessageVisitor::default();
        event.record(&mut visitor);
        let message = if visitor.message.is_empty() {
            metadata.name().to_owned()
        } else {
            visitor.message
        };
        let text = format!("hao-egui-overlay: {message}");
        match *metadata.level() {
            Level::ERROR => logging::error(text),
            Level::WARN => logging::warn(text),
            Level::INFO => logging::info(text),
            _ => logging::debug(text),
        }
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

#[derive(Default)]
struct MessageVisitor {
    message: String,
}

impl Visit for MessageVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.message = format!("{value:?}");
        } else if self.message.is_empty() {
            self.message = format!("{}={value:?}", field.name());
        } else {
            self.message
                .push_str(&format!(" {}={value:?}", field.name()));
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message = value.to_owned();
        } else if self.message.is_empty() {
            self.message = format!("{}={value}", field.name());
        } else {
            self.message.push_str(&format!(" {}={value}", field.name()));
        }
    }
}

/// Publishes one tick's data for the render thread.
pub fn publish_frame(
    config: &Config,
    frame: &Frame,
    in_game: bool,
    status: UiStatus,
    configs: &[String],
    active_config: Option<&str>,
) {
    let Ok(mut guard) = STATE.lock() else {
        return;
    };
    let state = guard.get_or_insert_with(State::new);
    // While the menu is open its copy is authoritative: overwriting it here
    // would undo a click before the runtime applies the submitted config.
    if !state.menu_open {
        state.config = config.clone();
    }
    hao_egui_overlay::set_scale(config.ui_scale);
    state.frame = frame.clone();
    state.in_game = in_game;
    state.status = status;
    state.configs = configs.to_vec();
    state.active_config = active_config.unwrap_or("in memory").to_owned();
    let visible = needed(state);
    drop(guard);
    hao_egui_overlay::set_visible(visible);
}

/// Whether the menu is currently open. The runtime gates combat features on
/// this.
pub fn menu_open() -> bool {
    STATE
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|state| state.menu_open))
        .unwrap_or(false)
}

/// Toggles the menu, e.g. from a test or a future key binding.
pub fn toggle_menu() {
    let Ok(mut guard) = STATE.lock() else {
        return;
    };
    let state = guard.get_or_insert_with(State::new);
    state.menu_open = !state.menu_open;
    let open = state.menu_open;
    drop(guard);
    if open {
        hao_egui_overlay::set_visible(true);
    }
    input::maintain(open);
}

/// Hides the overlay and releases the menu input grab.
///
/// Used by the panic/unload path: after this the draw callback is never run,
/// so no menu or ESP is rendered and the swapchain stays untouched.
pub fn shutdown() {
    hao_egui_overlay::set_backdrop_enabled(false);
    hao_egui_overlay::set_visible(false);
    if let Ok(mut guard) = STATE.lock() {
        if let Some(state) = guard.as_mut() {
            state.menu_open = false;
            state.menu_anim = 0.0;
        }
    }
    input::maintain(false);
    logging::info("egui overlay: hidden");
}

/// Samples Insert and keeps the pointer grab / relative-mouse mode in sync.
/// Called every runtime tick so it also works before the render hook is up.
pub fn maintain_input() {
    let down = input::insert_key_down().unwrap_or(false);
    let open = {
        let Ok(mut guard) = STATE.lock() else {
            return;
        };
        let state = guard.get_or_insert_with(State::new);
        if down != state.insert_down {
            logging::info(format!("egui overlay: Insert={down}"));
        }
        if down && !state.insert_down {
            state.menu_open = !state.menu_open;
            logging::info(if state.menu_open {
                "egui menu opened"
            } else {
                "egui menu closed"
            });
        }
        state.insert_down = down;
        state.menu_open
    };
    if open {
        hao_egui_overlay::set_visible(true);
    }
    input::maintain(open);
}

fn draw(ctx: &egui::Context) {
    let _timer = DrawTimer(Instant::now());
    static DREW: AtomicBool = AtomicBool::new(false);
    if !DREW.swap(true, Ordering::Relaxed) {
        logging::info(format!(
            "egui overlay: first draw at {:?}",
            ctx.input(|input| input.viewport_rect())
        ));
    }

    menu::configure(ctx);

    let mut submitted = None;
    let mut disable = false;
    {
        let Ok(mut guard) = STATE.lock() else {
            return;
        };
        let state = guard.get_or_insert_with(State::new);
        hao_egui_overlay::set_scale(state.config.ui_scale);

        filter::draw(ctx, &state.config, state.in_game);
        esp::draw(ctx, &state.frame, &state.config);
        grenade::draw(ctx, &state.frame, &state.config);

        let dt = ctx.input(|input| input.stable_dt).clamp(0.0, 0.05);
        let target = if state.menu_open { 1.0 } else { 0.0 };
        let speed = 7.5;
        if state.menu_anim < target {
            state.menu_anim = (state.menu_anim + speed * dt).min(target);
        } else if state.menu_anim > target {
            state.menu_anim = (state.menu_anim - speed * dt).max(target);
        }
        if state.menu_anim != target {
            ctx.request_repaint();
        }

        let menu_visible = state.menu_open || state.menu_anim > 0.0;
        hao_egui_overlay::set_backdrop_enabled(menu_visible);
        if menu_visible {
            let action = menu::show(
                ctx,
                &mut state.config,
                state.menu_open,
                state.menu_anim,
                &mut state.menu_pos,
                &state.configs,
                &state.active_config,
            );
            if action.close {
                state.menu_open = false;
                input::maintain(false);
            }
            if action.disable {
                disable = true;
                state.menu_open = false;
            }
            if action.changed {
                submitted = Some(state.config.clone());
            }
            if let Some(name) = action.select_config {
                ui::submit_config_action(ui::ConfigAction::Select(name));
            }
            if let Some(name) = action.create_config {
                ui::submit_config_action(ui::ConfigAction::Create(name));
            }
        }
    }

    let visible = STATE
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(needed))
        .unwrap_or(true);
    hao_egui_overlay::set_visible(visible);

    if let Some(config) = submitted {
        ui::submit_config(&config);
    }
    if disable {
        crate::runtime::request_disable();
        shutdown();
    }
}
