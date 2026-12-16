//! Background runtime.
//!
//! The upstream C++ project initializes from the game thread through SDL hooks. This
//! rewrite has two modes:
//!
//! * **game-thread mode** — after startup, `CViewRender::OnRenderStart` is
//!   hooked ([`crate::core::render_hook`]) and [`on_game_frame`] runs the features
//!   from the render thread, like upstream. This is the safe mode: pointers
//!   are read while the game is using them.
//! * **polling fallback** — if the hook cannot be installed, a 60 Hz thread
//!   reads the world instead. Pointers may go stale between reads; see
//!   `.ai.readme`.
//!
//! Startup is always done from the injected thread: wait for the client
//! module, resolve signatures, then hand the state to the hook.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::config::{AimHotkey, AimKeyMode, Config, ConfigStore};
use crate::core::build;
use crate::core::logging;
use crate::core::paths;
use crate::core::pattern::MemSegment;
use crate::core::platform::{self, Module};
use crate::core::profile;
use crate::core::render_hook;
use crate::cs2::{Diagnostics, Offsets};
use crate::features::combat::aimbot::AimbotState;
use crate::features::combat::rcs::RcsState;
use crate::features::combat::triggerbot::TriggerbotState;
use crate::features::{default_features, DebugCombatRow, DebugView, Feature, Frame};
use crate::game::control::create_move as control_create_move;
use crate::game::{Game, NightModeState, Snapshot};
use crate::ui::panorama::{Panorama, PanoramaOffsets};
use crate::ui::{self, UiStatus};

static STARTED: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
/// Set by the menu's "Disable cheat" action. The next game-thread tick restores
/// the game state, removes every hook and deletes the injected UI.
static DISABLE: AtomicBool = AtomicBool::new(false);
/// Set while the library is being unloaded. Our helper threads check it and
/// exit, so the unload thread can wait for them before calling `dlclose`.
static UNLOADING: AtomicBool = AtomicBool::new(false);
static UNLOAD_SPAWNED: AtomicBool = AtomicBool::new(false);
/// Number of our own threads still executing library code.
static LIVE_THREADS: AtomicUsize = AtomicUsize::new(0);
/// Number of `on_game_frame` calls currently on the stack.
static IN_HOOK: AtomicUsize = AtomicUsize::new(0);

pub(crate) struct LiveThread;

impl LiveThread {
    pub(crate) fn new() -> Self {
        LIVE_THREADS.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for LiveThread {
    fn drop(&mut self) {
        LIVE_THREADS.fetch_sub(1, Ordering::SeqCst);
    }
}

pub(crate) struct HookCall;

impl HookCall {
    pub(crate) fn new() -> Self {
        IN_HOOK.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for HookCall {
    fn drop(&mut self) {
        IN_HOOK.fetch_sub(1, Ordering::SeqCst);
    }
}

/// State shared between the startup/polling thread and the render hook.
/// `None` before startup completes and after shutdown, so a hook that fires
/// during either window is a no-op.
static SHARED: Mutex<Option<Shared>> = Mutex::new(None);

struct Shared {
    offsets: Offsets,
    config: ConfigStore,
    features: Vec<Box<dyn Feature>>,
    frame: Frame,
    /// Night mode's saved exposure values, restored when it is disabled.
    night_mode: NightModeState,
    aimbot: AimbotState,
    triggerbot: TriggerbotState,
    rcs: RcsState,
    /// Collision BVH used by the geometry-based wall check (optional).
    collision_bvh: Option<Arc<crate::world::bvh::Bvh>>,
    /// Path of the mesh currently loaded into `collision_bvh`.
    loaded_mesh_path: String,
    /// Map whose physics the current BVH belongs to; used to detect a map change.
    map_name: String,
    /// Earliest time to sample the current map name again.
    map_check_at: Instant,
    /// Earliest time to re-read the config profile directory.
    config_list_at: Instant,
    /// Earliest time to retry automatic mesh detection.
    mesh_retry_at: Instant,
    /// Last values written on the game thread, kept so the polling tick's HUD
    /// update does not make them flicker between true and false.
    last_aim_wrote: bool,
    last_rcs_wrote: bool,
    /// Last sampled state of the configured aim hotkey, for edge-triggered
    /// `toggle` mode.
    aimbot_hotkey_down: bool,
    /// Latched state for `toggle` mode.
    aimbot_hotkey_active: bool,
    triggerbot_hotkey_down: bool,
    triggerbot_hotkey_active: bool,
    /// Last sampled state of the world-dump bind, for its rising edge.
    world_dump_key_down: bool,
    trigger_hook_installed: bool,
    last_tick: Instant,
    /// True once the game-thread hook is responsible for ticking.
    hooked: bool,
    /// When the current hook went in. The stall check needs it: the polling
    /// tick does not touch `last_tick`, so without this the hook was marked
    /// stalled on the very iteration that installed it and never ticked at all.
    hook_installed_at: Instant,
    ticks: u64,
    /// One-shot: logs the first tick that ran on the game thread.
    logged_game_tick: bool,
    /// Set after the disable cleanup ran; the tick then does nothing.
    disable_done: bool,
    /// Panorama signatures, resolved off the game thread once both modules load.
    panorama_offsets: Option<PanoramaOffsets>,
    panorama: Option<Panorama>,
}

impl Shared {
    /// One feature tick.
    ///
    /// `game_thread` is false for the polling fallback: that thread must not
    /// call game functions (see [`Game::game_thread`]); positions are read
    /// straight from memory there.
    fn tick(&mut self, game_thread: bool) {
        if DISABLE.load(Ordering::SeqCst) {
            if !self.disable_done && (game_thread || !self.hooked) {
                self.disable(game_thread);
            }
            return;
        }
        let tick_start = Instant::now();
        // Resolve a profile switch before applying the menu's edited copy, so a
        // click and an edit in the same frame land in the newly selected file.
        if let Some(action) = ui::take_config_action() {
            match action {
                ui::ConfigAction::Select(name) => {
                    if self.config.select(&name) {
                        crate::core::logging::info(format!("active config: {name}"));
                    } else {
                        crate::core::logging::warn(format!("cannot select config {name}"));
                    }
                }
                ui::ConfigAction::Create(name) => {
                    if self.config.create(&name) {
                        crate::core::logging::info(format!("active config: {name}"));
                    } else {
                        crate::core::logging::warn(format!("cannot create config {name}"));
                    }
                }
            }
        }
        if let Some(config) = ui::take_pending_config() {
            self.config.replace(config);
        }
        self.config.reload_if_changed();
        let settings = self.config.get();

        // The egui menu owns Insert now. Sample it before the features run so
        // opening the menu stops combat in the same tick, and keep the pointer
        // grab in sync even before the render hook is installed.
        let input_start = Instant::now();
        crate::ui::egui::maintain_input();
        profile::record("runtime", "input.menu", input_start.elapsed());
        let ui_open = crate::ui::egui::menu_open();

        // Collision geometry: prefer the live physics world (real collision,
        // like deadlocked) and fall back to a mesh file. Retry until the live
        // BVH is available, so a file fallback gets upgraded once in-game.
        // Building the BVH is CPU-heavy, so only do it on the polling thread.
        let now = Instant::now();
        if now >= self.config_list_at {
            self.config_list_at = now + Duration::from_secs(2);
            self.config.refresh_names();
        }
        if now >= self.map_check_at {
            self.map_check_at = now + Duration::from_secs(1);
            if let Some(map) = self.offsets.current_map() {
                if !map.is_empty() && map != self.map_name {
                    let first_map = self.map_name.is_empty();
                    // The startup fallback may have guessed a map before the
                    // engine exposed its name. Once the real name is known,
                    // drop that guess and load the requested map instead.
                    if !first_map || self.loaded_mesh_path == "<auto>" {
                        if !first_map {
                            logging::info(format!(
                                "map changed to {map}; rebuilding collision BVH"
                            ));
                        }
                        self.collision_bvh = None;
                        self.loaded_mesh_path.clear();
                        self.mesh_retry_at = now;
                    }
                    // Lighting entities belong to the previous map; clear the
                    // cached addresses so the next night-mode apply scans the
                    // new map instead of writing into reused memory.
                    self.night_mode.invalidate();
                    crate::game::chams_hook::reset_world_tint_cache();
                    crate::game::clear_grenade_class_cache();
                    // Server convars are registered when the map loads, which
                    // can be later than the first startup attempt.
                    crate::cs2::cvar::retry_grenade_camera();
                    self.map_name = map;
                }
            }
            // The server resets replicated practice convars on map load;
            // keep the PiP preview enabled while it is found.
            crate::cs2::cvar::enable_grenade_camera();
        }
        if !game_thread && self.loaded_mesh_path != "<live>" && now >= self.mesh_retry_at {
            self.mesh_retry_at = now + Duration::from_secs(5);
            if let Some(bvh) = crate::world::map::read::read_bvh() {
                logging::info(format!(
                    "built collision BVH from game physics: {} triangles",
                    bvh.all_triangles().len()
                ));
                self.collision_bvh = Some(Arc::new(bvh));
                self.loaded_mesh_path = "<live>".to_string();
            } else if self.collision_bvh.is_none() {
                let configured_path = settings.aimbot.collision_mesh_path.clone();
                if !configured_path.is_empty() && configured_path != self.loaded_mesh_path {
                    match crate::world::map::load::load_mesh(&configured_path) {
                        Some(mesh) => {
                            logging::info(format!(
                                "loaded collision mesh: {} triangles",
                                mesh.len()
                            ));
                            self.collision_bvh =
                                Some(Arc::new(crate::world::bvh::Bvh::from_mesh(&mesh)));
                        }
                        None => {
                            logging::warn(format!(
                                "failed to load collision mesh from {}",
                                configured_path
                            ));
                            self.collision_bvh = None;
                        }
                    }
                    self.loaded_mesh_path = configured_path;
                }
                // The live physics world can be unavailable (new game build,
                // signature drift) and the configured mesh may be missing.
                // Retry the map file fallback as well, otherwise grenade
                // prediction has no walls at all.
                if self.collision_bvh.is_none() {
                    if let Some(mesh) =
                        crate::world::map::autodetect::auto_load_mesh_for(Some(&self.map_name))
                    {
                        logging::info(format!(
                            "auto-loaded collision mesh fallback: {} triangles",
                            mesh.len()
                        ));
                        self.collision_bvh =
                            Some(Arc::new(crate::world::bvh::Bvh::from_mesh(&mesh)));
                        self.loaded_mesh_path = "<auto>".to_string();
                    }
                }
            }
        }

        // Disjoint field borrows: the game only borrows the offsets, while
        // features and the frame are mutated below.
        let collision_bvh = self.collision_bvh.clone();
        let game = Game {
            offsets: &self.offsets,
            game_thread,
            collision_bvh,
        };
        let snapshot = unsafe { game.snapshot(settings.grenade_predict_enabled) };

        self.frame.clear();
        for feature in &mut self.features {
            let feature_start = Instant::now();
            feature.update(&settings, &snapshot, &mut self.frame);
            profile::record(feature.name(), "update", feature_start.elapsed());
        }

        // The world dumper is a diagnostic, not a feature: on the rising edge of
        // its bind it writes a file with every lighting entity of the current
        // map, so a reference night map can be diffed against a day map. It
        // walks the entity list, so it only runs on the game thread.
        let dump = &settings.world_dump;
        let dump_down = if dump.enabled {
            dump.bind
                .mouse_button()
                .and_then(crate::ui::input::mouse_button_down)
                .or_else(|| {
                    dump.bind
                        .scancode()
                        .and_then(crate::ui::input::keyboard_key_down)
                })
                .unwrap_or(false)
        } else {
            false
        };
        let dump_pressed = dump_down && !self.world_dump_key_down;
        self.world_dump_key_down = dump_down;
        if dump_pressed && game_thread && !ui_open {
            match unsafe { game.dump_world() } {
                Some(path) => logging::info(format!(
                    "world dump written to {} (bind again on the other map to compare)",
                    path.display()
                )),
                None => logging::warn("world dump failed: no entity list or no dump directory"),
            }
        } else if dump_pressed && !ui_open {
            // The entity list walk races with the engine off the game thread;
            // refuse rather than risk a crash in the game.
            logging::warn("world dump needs the game-thread hook, which is not installed");
        }

        // Writing view angles is engine state, like the chams target update
        // below. It only happens on the game thread; the polling tick is a no-op.
        let aim = &settings.aimbot;
        let hotkey_down = if aim.hotkey.is_none() {
            true
        } else {
            aim.hotkey
                .mouse_button()
                .and_then(crate::ui::input::mouse_button_down)
                .or_else(|| {
                    aim.hotkey
                        .scancode()
                        .and_then(crate::ui::input::keyboard_key_down)
                })
                .unwrap_or(true)
        };
        let aim_active = if !settings.aimbot_enabled || ui_open {
            false
        } else if aim.enable_override || aim.hotkey.is_none() {
            true
        } else {
            match aim.mode {
                AimKeyMode::Hold => hotkey_down,
                AimKeyMode::Toggle => {
                    if hotkey_down && !self.aimbot_hotkey_down {
                        self.aimbot_hotkey_active = !self.aimbot_hotkey_active;
                    }
                    self.aimbot_hotkey_active
                }
            }
        };
        self.aimbot_hotkey_down = hotkey_down;
        if !settings.aimbot_enabled {
            self.aimbot_hotkey_active = false;
        }

        // The polling tick must not touch aimbot/RCS state: calling them there
        // (or resetting) wipes the smoothing/target between game-thread ticks and
        // makes the aimbot flicker. Only the game thread may drive them.
        let aim_start = Instant::now();
        let aim_wrote = if !game_thread {
            false
        } else if !settings.aimbot_enabled {
            self.aimbot.reset();
            false
        } else if aim_active {
            unsafe { game.aimbot(aim, &snapshot, &mut self.aimbot, &mut self.rcs) }
        } else {
            self.aimbot.reset();
            false
        };
        profile::record("combat.aimbot", "update", aim_start.elapsed());
        if game_thread {
            self.last_aim_wrote = aim_wrote;
        }

        // Recoil control and the triggerbot both touch state that only makes
        // sense on the game thread. The polling tick must not reset them (it
        // would wipe the RCS smoothing history) and must not clear the fire
        // flag between game ticks.
        let rcs_start = Instant::now();
        let rcs_wrote = if !game_thread {
            crate::game::control::angles::clear_command_angles();
            false
        } else if settings.rcs.enabled && !ui_open {
            unsafe { game.rcs(&settings.rcs, &snapshot, &mut self.rcs) }
        } else {
            self.rcs.reset();
            crate::game::control::angles::clear_command_angles();
            false
        };
        profile::record("combat.rcs", "update", rcs_start.elapsed());
        // Poll triggerbot target visibility on every tick, including the
        // polling tick, so the delay is measured from when the enemy became
        // visible and the check is sampled at the full polling rate.
        let trigger = &settings.triggerbot;
        let trigger_visibility_start = Instant::now();
        if trigger.enabled && !ui_open {
            unsafe { game.triggerbot_visibility(trigger, &snapshot, &mut self.triggerbot) };
        } else {
            self.triggerbot.clear_visibility();
            self.triggerbot.reset_shot();
        }
        profile::record(
            "combat.triggerbot",
            "visibility",
            trigger_visibility_start.elapsed(),
        );

        let mut trigger_active = false;
        if game_thread {
            self.last_rcs_wrote = rcs_wrote;

            // Triggerbot only publishes the fire flag; the CreateMove hook
            // turns it into `IN_ATTACK` on the game thread.
            let trigger_hotkey_down = if trigger.hotkey.is_none() {
                true
            } else {
                trigger
                    .hotkey
                    .mouse_button()
                    .and_then(crate::ui::input::mouse_button_down)
                    .or_else(|| {
                        trigger
                            .hotkey
                            .scancode()
                            .and_then(crate::ui::input::keyboard_key_down)
                    })
                    .unwrap_or(true)
            };
            trigger_active = if !trigger.enabled || ui_open {
                false
            } else if trigger.hotkey.is_none() {
                true
            } else {
                match trigger.mode {
                    AimKeyMode::Hold => trigger_hotkey_down,
                    AimKeyMode::Toggle => {
                        if trigger_hotkey_down && !self.triggerbot_hotkey_down {
                            self.triggerbot_hotkey_active = !self.triggerbot_hotkey_active;
                        }
                        self.triggerbot_hotkey_active
                    }
                }
            };
            self.triggerbot_hotkey_down = trigger_hotkey_down;
            if !trigger.enabled {
                self.triggerbot_hotkey_active = false;
            }

            let trigger_start = Instant::now();
            let fire = if trigger_active {
                unsafe { game.triggerbot(trigger, &snapshot, &mut self.triggerbot) }
            } else {
                // Keep the visibility timestamp: a held hotkey should not reset
                // how long the enemy has already been visible.
                self.triggerbot.reset_shot();
                false
            };
            profile::record("combat.triggerbot", "update", trigger_start.elapsed());
            control_create_move::set_fire(fire);
        } else {
            // Polling tick must not clear the fire flag between game ticks.
        }

        // The feature only publishes the flags; the CreateMove hook injects the
        // alternating `IN_JUMP` taps and the strafe movement itself.
        let bhop_start = Instant::now();
        crate::features::misc::auto_bhop::tick(
            settings.auto_bhop_enabled,
            settings.auto_strafe_enabled,
            ui_open,
            snapshot.local_flags,
            snapshot.local_velocity,
        );
        profile::record("misc.auto_bhop", "tick", bhop_start.elapsed());

        let collect = |pass: crate::features::ChamsPass| {
            let mut colors: Vec<(usize, [u8; 4])> = Vec::new();
            for target in &self.frame.chams {
                if target.pass != pass {
                    continue;
                }
                if !colors.iter().any(|(entity, _)| *entity == target.entity) {
                    colors.push((
                        target.entity,
                        [
                            target.color.r,
                            target.color.g,
                            target.color.b,
                            target.color.a,
                        ],
                    ));
                }
            }
            colors
        };
        let invisible = collect(crate::features::ChamsPass::Invisible);
        let visible = collect(crate::features::ChamsPass::Visible);
        let chams_start = Instant::now();
        crate::game::chams_hook::update_targets(
            &visible,
            &invisible,
            settings.chams.style,
            game.offsets,
            game_thread,
        );
        profile::record("chams", "update_targets", chams_start.elapsed());

        unsafe {
            // Night mode writes entity fields and periodically scans the entity
            // list. The polling fallback holds the shared lock while it ticks,
            // so doing that there stalls the game thread's `try_lock`; keep it
            // on the render hook.
            if game_thread {
                let night_start = Instant::now();
                // `light_color` is now a screen filter (egui overlay), so the
                // world entities are written with a neutral light colour: the
                // sun keeps its dimming and the clouds stop, but probes, lamps
                // and the sky light are not tinted twice on top of the filter.
                let neutral_night = self.frame.night_mode.as_ref().map(|view| {
                    let mut view = view.clone();
                    view.light_color = [1.0; 3];
                    view
                });
                game.apply_night_mode(neutral_night.as_ref(), &mut self.night_mode);
                profile::record("world.night_mode", "apply", night_start.elapsed());
                game.apply_impact_changer(self.frame.impact_changer.as_ref(), &mut self.night_mode);
                // The baked scene light-data queue is shared by static and
                // dynamic objects and is read asynchronously by the renderer,
                // so it is kept neutral. The static baked half is tinted
                // through the aggregate per-instance colour and the slot-8
                // light-data hook; `light_color` is only the screen filter.
                crate::game::light_hook::configure(
                    game.offsets.scene_system,
                    false,
                    1.0,
                    [1.0; 3],
                );
                // `walls_color` is the per-instance colour of the static
                // aggregate objects (the only colour world shaders read):
                // animatable objects and sky/sun materials are skipped, so it
                // cannot bleed onto players, chickens or the sun. `light_color`
                // no longer multiplies it: it is a separate screen filter.
                crate::game::chams_hook::set_world_tint(
                    self.frame
                        .night_mode
                        .as_ref()
                        .map(|view| view.walls_color),
                );
            }
        }

        // Particle tinting runs on the engine's particle worker threads, so it
        // only reads lock-free atomics; this tick publishes the menu values.
        let (shots, explosion, fire) = self
            .frame
            .impact_changer
            .as_ref()
            .map_or((None, None, None), |view| {
                (view.shots, view.explosion, view.fire)
            });
        crate::game::particle_hook::configure(shots, explosion, fire);

        if settings.debug_enabled {
            let debug = self.debug_view(&settings, &snapshot, aim_active, trigger_active, ui_open);
            self.frame.debug = Some(debug);
        }

        if game_thread {
            if let Some(panorama) = self.panorama.as_mut() {
                let panorama_start = Instant::now();
                panorama.update(&settings, &self.frame, snapshot.in_game);
                profile::record("ui.panorama", "update", panorama_start.elapsed());
            }
        }

        self.ticks = self.ticks.wrapping_add(1);

        if game_thread && !self.logged_game_tick {
            self.logged_game_tick = true;
            logging::info(format!(
                "game-thread tick ok: players={} boxes={} hooked={}",
                snapshot.players.len(),
                self.frame.player_boxes.len(),
                self.hooked
            ));
        }

        let status = UiStatus {
            hooked: self.hooked,
            in_game: snapshot.in_game,
            players: snapshot.players.len(),
            player_boxes: self.frame.player_boxes.len(),
            chams: self.frame.chams.len(),
            bomb_seconds: self
                .frame
                .bomb_timer
                .as_ref()
                .map(|timer| timer.seconds_left),
            plant_seconds: self
                .frame
                .plant_alert
                .as_ref()
                .map(|alert| alert.seconds_to_arming_end),
            ticks: self.ticks,
        };
        let active_config = self.config.active_name();
        let egui_start = Instant::now();
        crate::ui::egui::publish_frame(
            &settings,
            &self.frame,
            snapshot.in_game,
            status.clone(),
            self.config.names(),
            active_config.as_deref(),
        );
        profile::record("ui.egui", "publish_frame", egui_start.elapsed());
        ui::publish_status(status);
        profile::record("runtime", "tick.total", tick_start.elapsed());
        profile::end_tick();
    }

    fn debug_view(
        &self,
        settings: &Config,
        snapshot: &Snapshot,
        aim_active: bool,
        trigger_active: bool,
        ui_open: bool,
    ) -> DebugView {
        let weapon = snapshot
            .local_weapon_id
            .map(|id| {
                crate::game::weapon_name(id)
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("Item #{id}"))
            })
            .unwrap_or_else(|| "--".to_owned());
        let speed = snapshot
            .local_velocity
            .filter(|velocity| velocity.is_finite())
            .map(|velocity| velocity.length())
            .filter(|speed| speed.is_finite());
        let enemies = snapshot
            .players
            .iter()
            .filter(|player| {
                !player.is_local
                    && (snapshot.is_ffa || player.team != snapshot.local_team.unwrap_or(0))
            })
            .count();

        let mut enabled = Vec::new();
        if settings.aimbot_enabled {
            enabled.push("aim");
        }
        if settings.triggerbot.enabled {
            enabled.push("trigger");
        }
        if settings.rcs.enabled {
            enabled.push("rcs");
        }
        if settings.esp_enabled {
            enabled.push("esp");
        }
        if settings.chams.enabled {
            enabled.push("chams");
        }
        if settings.night_mode.enabled {
            enabled.push("night");
        }
        if settings.impact_changer.enabled {
            enabled.push("effects");
        }
        if settings.auto_bhop_enabled {
            enabled.push(if settings.auto_strafe_enabled {
                "bhop+strafe"
            } else {
                "bhop"
            });
        }
        if settings.grenade_predict_enabled {
            enabled.push("nades");
        }
        if settings.bomb_timer_enabled {
            enabled.push("bomb");
        }
        if settings.bomb_plant_alert_enabled {
            enabled.push("plant");
        }
        if settings.spectator_list_enabled {
            enabled.push("spec");
        }
        if settings.killfeed_preserver_enabled {
            enabled.push("killfeed");
        }
        if settings.game_info_enabled {
            enabled.push("info");
        }
        if settings.debug_enabled {
            enabled.push("debug");
        }
        let enabled = if enabled.is_empty() {
            "none".to_owned()
        } else {
            enabled.join(" · ")
        };

        let aim_state = if !settings.aimbot_enabled {
            "OFF"
        } else if aim_active {
            "ACTIVE"
        } else {
            "IDLE"
        };
        let trigger_state = if !settings.triggerbot.enabled {
            "OFF"
        } else if trigger_active {
            "ACTIVE"
        } else {
            "IDLE"
        };
        let rcs_state = if settings.rcs.enabled && !ui_open {
            "ACTIVE"
        } else {
            "OFF"
        };

        let mut hot = profile::top(5);
        let draw_millis = crate::ui::egui::last_draw_millis();
        if draw_millis.is_finite() && draw_millis > 0.001 {
            hot.push(crate::core::profile::ProfileRow {
                module: "ui.egui".to_owned(),
                function: "draw".to_owned(),
                millis: draw_millis,
            });
            hot.sort_by(|a, b| {
                b.millis
                    .partial_cmp(&a.millis)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            hot.truncate(5);
        }

        DebugView {
            weapon,
            speed,
            players: snapshot.players.len(),
            enemies,
            enabled,
            combat: vec![
                DebugCombatRow {
                    name: "AIMBOT".to_owned(),
                    bind: combat_bind(settings.aimbot.hotkey, settings.aimbot.mode),
                    state: aim_state.to_owned(),
                    target: target_label(snapshot, self.aimbot.target),
                    active: aim_state == "ACTIVE",
                },
                DebugCombatRow {
                    name: "TRIGGER".to_owned(),
                    bind: combat_bind(settings.triggerbot.hotkey, settings.triggerbot.mode),
                    state: trigger_state.to_owned(),
                    target: target_label(snapshot, self.triggerbot.target()),
                    active: trigger_state == "ACTIVE",
                },
                DebugCombatRow {
                    name: "RCS".to_owned(),
                    bind: "always".to_owned(),
                    state: rcs_state.to_owned(),
                    target: "self".to_owned(),
                    active: rcs_state == "ACTIVE",
                },
            ],
            hot,
        }
    }

    /// Panic path: undo every game-side change, remove the renderer hooks and
    /// schedule the library unload.
    ///
    /// The actual `dlclose` runs on a dedicated raw thread after every other
    /// library thread has exited and the current hook has returned. If the
    /// overlay used its `dlsym` interception path (unsafe to unload) the
    /// library stays mapped but inert.
    fn disable(&mut self, game_thread: bool) {
        logging::info("runtime: disabling cheat");
        // Night mode only ever ran on the game thread (see `tick`), so the
        // restore has to happen there too. In the polling fallback nothing was
        // written and there is nothing to undo.
        if game_thread {
            unsafe {
                let game = Game {
                    offsets: &self.offsets,
                    game_thread,
                    collision_bvh: None,
                };
                game.apply_night_mode(None, &mut self.night_mode);
                game.apply_impact_changer(None, &mut self.night_mode);
                crate::game::light_hook::configure(self.offsets.scene_system, false, 1.0, [1.0; 3]);
                crate::game::chams_hook::set_world_tint(None);
                crate::game::particle_hook::configure(None, None, None);
            }
        }

        control_create_move::set_fire(false);
        control_create_move::set_jump(false);
        control_create_move::set_strafe(false, 0.0, 0.0);
        self.triggerbot.reset();

        crate::game::chams_hook::update_targets(
            &[],
            &[],
            crate::config::ChamsStyle::Flat,
            &self.offsets,
            game_thread,
        );
        crate::game::chams_hook::uninstall();
        crate::game::particle_hook::uninstall();
        control_create_move::uninstall();
        render_hook::uninstall();

        // Panorama calls engine/UI functions, so they are only safe on the game
        // thread. In the polling fallback the HUD was never created.
        if game_thread {
            if let Some(panorama) = self.panorama.as_mut() {
                panorama.remove();
            }
        }

        crate::ui::egui::shutdown();
        restore_termination_handlers();

        let removable = hao_egui_overlay::uninstall();
        self.disable_done = true;
        if removable {
            logging::info("runtime: cheat disabled; unloading library");
            spawn_unload();
        } else {
            logging::warn("runtime: cheat disabled; renderer hooks cannot be removed");
        }
    }
}

/// Starts the runtime once. Subsequent calls are ignored.
pub fn start() {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    STOP.store(false, Ordering::SeqCst);

    // Spawn with a raw pthread, not `std::thread`: the constructor runs on the
    // game's main thread, and Rust's thread spawn registers a TLS destructor
    // on the caller. That thread never exits, which makes `dlclose` refuse to
    // unmap us later. A raw thread also keeps our own TLS off the game thread.
    let mut thread: libc::pthread_t = 0;
    let result = unsafe {
        libc::pthread_create(
            &mut thread,
            std::ptr::null(),
            runtime_thread,
            std::ptr::null_mut(),
        )
    };
    if result != 0 {
        STARTED.store(false, Ordering::SeqCst);
        logging::error(format!("cannot spawn runtime thread ({result})"));
    }
}

extern "C" fn runtime_thread(_: *mut libc::c_void) -> *mut libc::c_void {
    run();
    std::ptr::null_mut()
}

/// Signals the runtime thread to stop. It is **not** joined; the unload path
/// waits for the library's own thread counters before calling `dlclose`.
pub fn stop() {
    STOP.store(true, Ordering::SeqCst);
}

/// Asks the runtime to remove the cheat from the game.
///
/// This is the menu's panic path: the next game-thread tick restores the
/// lighting, clears chams targets, uninstalls the render/CreateMove/DrawArray
/// hooks, deletes the Panorama panels, hides the egui overlay, removes the
/// Vulkan hooks and then unloads the `.so`. If the overlay used its `dlsym`
/// interception path the unload is unsafe, so the library stays mapped but
/// inert instead.
pub fn request_disable() {
    DISABLE.store(true, Ordering::SeqCst);
    logging::info("disable requested from menu");
}

pub fn is_disabled() -> bool {
    DISABLE.load(Ordering::SeqCst)
}

/// Stops the runtime threads and spawns the thread that unloads the library.
///
/// The thread is a raw `pthread` on purpose: a Rust thread registers a TLS
/// destructor for its thread info, and `dlclose` refuses to unmap a library
/// with pending TLS destructors when the thread is terminated with `SYS_exit`.
fn spawn_unload() {
    if UNLOAD_SPAWNED.swap(true, Ordering::SeqCst) {
        return;
    }
    UNLOADING.store(true, Ordering::SeqCst);
    stop();

    let mut thread: libc::pthread_t = 0;
    let result = unsafe {
        libc::pthread_create(
            &mut thread,
            std::ptr::null(),
            unload_thread,
            std::ptr::null_mut(),
        )
    };
    if result != 0 {
        logging::warn(format!(
            "runtime: cannot spawn unload thread ({result}); library stays mapped"
        ));
    }
}

fn sleep_ms(milliseconds: u64) {
    let request = libc::timespec {
        tv_sec: 0,
        tv_nsec: (milliseconds * 1_000_000) as libc::c_long,
    };
    unsafe {
        libc::nanosleep(&request, std::ptr::null_mut());
    }
}

extern "C" fn unload_thread(_: *mut libc::c_void) -> *mut libc::c_void {
    while LIVE_THREADS.load(Ordering::SeqCst) != 0
        || IN_HOOK.load(Ordering::SeqCst) != 0
        || hao_egui_overlay::detours_in_flight() != 0
    {
        sleep_ms(20);
    }
    // Give a detour that just decremented its counter time to return, and let
    // the runtime thread's normal exit run its TLS destructors.
    sleep_ms(300);
    unload_self()
}

/// `dlclose` our own library without returning into the unmapped mapping.
///
/// `RTLD_NOLOAD` adds one reference (the injector's original `dlopen` holds
/// the other), so two `dlclose` calls remove the library. They are executed
/// from a tiny anonymous-code stub that then ends the thread with `SYS_exit`,
/// so the CPU never fetches an instruction from the unmapped file.
fn unload_self() -> ! {
    let mut info: libc::Dl_info = unsafe { std::mem::zeroed() };
    let address = unload_self as *const () as *mut libc::c_void;
    let resolved = unsafe { libc::dladdr(address, &mut info) } != 0 && !info.dli_fname.is_null();
    if !resolved {
        logging::warn("runtime: cannot resolve own path; library stays mapped");
        loop {
            sleep_ms(1000);
        }
    }

    let handle = unsafe { libc::dlopen(info.dli_fname, libc::RTLD_NOLOAD | libc::RTLD_NOW) };
    if handle.is_null() {
        logging::warn("runtime: cannot get own handle; library stays mapped");
        loop {
            sleep_ms(1000);
        }
    }

    let page = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            4096,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if page == libc::MAP_FAILED {
        logging::warn("runtime: cannot allocate unload stub; library stays mapped");
        loop {
            sleep_ms(1000);
        }
    }

    let dlclose = libc::dlclose as *const () as usize;
    let mut code = Vec::with_capacity(64);
    code.extend_from_slice(&[0x48, 0x83, 0xEC, 0x08]); // sub rsp, 8
    for _ in 0..2 {
        code.extend_from_slice(&[0x48, 0xBF]); // mov rdi, imm64
        code.extend_from_slice(&(handle as usize as u64).to_le_bytes());
        code.extend_from_slice(&[0x48, 0xB8]); // mov rax, imm64
        code.extend_from_slice(&(dlclose as u64).to_le_bytes());
        code.extend_from_slice(&[0xFF, 0xD0]); // call rax
    }
    code.extend_from_slice(&[0xB8, 60, 0, 0, 0]); // mov eax, SYS_exit
    code.extend_from_slice(&[0x31, 0xFF]); // xor edi, edi
    code.extend_from_slice(&[0x0F, 0x05]); // syscall
    code.push(0xCC); // int3, never reached

    unsafe {
        std::ptr::copy_nonoverlapping(code.as_ptr(), page as *mut u8, code.len());
        let _ = libc::mprotect(page, 4096, libc::PROT_READ | libc::PROT_EXEC);
    }

    let stub: extern "C" fn() -> ! = unsafe { std::mem::transmute(page) };
    stub()
}

/// Disables core dumps for the host process.
///
/// A crash during teardown would otherwise make the kernel pipe a multi-GB
/// core dump to `core_pattern`; if that helper does not drain the pipe the
/// process wedges in `do_exit` forever. With dumps disabled the crash signal
/// simply terminates CS2.
fn disable_core_dumps() {
    unsafe {
        let limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        libc::setrlimit(libc::RLIMIT_CORE, &limit);
        libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0);
    }
}

/// Hard-exits the host process.
///
/// Use this when the game is gone (or is being terminated) but detached
/// library threads or a stuck engine teardown would keep the CS2 process alive.
/// `_exit` skips Rust/atexit destructors, so the overlay's Vulkan teardown
/// cannot block in an uninterruptible driver wait.
fn force_exit(reason: &'static str) -> ! {
    logging::emergency_bytes(&[b"FATAL forced exit: ", reason.as_bytes(), b"\n"]);
    // A fatal signal takes the kernel's signal path; `_exit`/`exit_group` from
    // a detached thread can otherwise wedge the group in `do_exit`.
    unsafe {
        libc::kill(libc::getpid(), libc::SIGKILL);
        libc::_exit(0)
    }
}

/// The game terminates us with SIGTERM/SIGQUIT (Steam, `kill`, session end).
/// Force the process down immediately instead of letting a hooked shutdown
/// hang; this also skips a potential multi-GB core dump on SIGQUIT. Only
/// async-signal-safe work happens here (`_exit`), so nothing can block.
extern "C" fn on_termination_signal(_signal: libc::c_int) {
    unsafe { libc::_exit(0) }
}

/// Previous handlers, restored before the library is unloaded so the kernel
/// never calls back into unmapped code.
static OLD_SIGNALS: Mutex<Vec<(libc::c_int, libc::sighandler_t)>> = Mutex::new(Vec::new());

fn install_termination_handlers() {
    let mut saved = OLD_SIGNALS
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    saved.clear();
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGQUIT, libc::SIGHUP] {
        let previous = unsafe {
            libc::signal(
                signal,
                on_termination_signal as *const () as libc::sighandler_t,
            )
        };
        if previous != libc::SIG_ERR {
            saved.push((signal, previous));
        }
    }
}

fn restore_termination_handlers() {
    let mut saved = OLD_SIGNALS
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    for (signal, previous) in saved.drain(..) {
        unsafe {
            libc::signal(signal, previous);
        }
    }
}

/// Set once the client is up, so the watchdog only consults the cached window
/// snapshot after the game thread has had a chance to populate it.
static WINDOW_WATCH_READY: AtomicBool = AtomicBool::new(false);

/// Watches the game's main thread and window. When the main thread exits
/// (TID == PID disappears) or the game window is destroyed and stays gone, the
/// host process has no reason to stay alive, even if the detached runtime and
/// overlay threads do. Without this, closing CS2 could leave the process
/// lingering and holding its memory.
fn spawn_exit_watchdog() {
    let spawned = std::thread::Builder::new()
        .name("ebolb-exit".to_owned())
        .spawn(|| {
            let _live = LiveThread::new();
            let mut window_gone_since: Option<Instant> = None;
            loop {
                if UNLOADING.load(Ordering::SeqCst) {
                    break;
                }
                if WINDOW_WATCH_READY.load(Ordering::SeqCst) {
                    // SDL is refreshed from the game thread so the watchdog can
                    // never block in SDL while the game tears down.
                    let (window_id, window_alive, _) = crate::ui::input::window_snapshot();
                    if window_id != 0 {
                        match window_alive {
                            Some(true) => window_gone_since = None,
                            Some(false) => {
                                let since = *window_gone_since.get_or_insert_with(Instant::now);
                                if since.elapsed() >= Duration::from_secs(8) {
                                    force_exit("game window destroyed; game is closing");
                                }
                            }
                            None => {}
                        }
                    }
                }

                if !platform::main_thread_alive() {
                    force_exit("game main thread exited");
                }

                std::thread::sleep(Duration::from_millis(250));
            }
        });
    if let Err(error) = spawned {
        logging::warn(format!("cannot spawn exit watchdog: {error}"));
    } else {
        logging::info("exit watchdog running");
    }
}

/// Separate, allocation-free watchdog for the swapchain shutdown signal.
///
/// It only reads atomics, sleeps and calls `_exit`, so a blocked `/proc` read,
/// allocator or logger lock in the main watchdog cannot keep the process alive
/// after CS2 destroys its swapchain.
fn spawn_swapchain_watchdog() {
    let spawned = std::thread::Builder::new()
        .name("ebolb-sc-exit".to_owned())
        .spawn(|| {
            let _live = LiveThread::new();
            let mut swapchain_seen = false;
            let mut gone_since: Option<Instant> = None;
            let mut grace: Option<Duration> = None;
            loop {
                if UNLOADING.load(Ordering::SeqCst) {
                    break;
                }
                if WINDOW_WATCH_READY.load(Ordering::SeqCst) {
                    match hao_egui_overlay::swapchain_alive() {
                        Some(true) => {
                            swapchain_seen = true;
                            gone_since = None;
                            grace = None;
                        }
                        Some(false) if swapchain_seen => {
                            let since = *gone_since.get_or_insert_with(Instant::now);
                            // Latch the grace when the swapchain first goes away:
                            // a later MINIMIZED flag during teardown must not
                            // stretch a 3 s exit into two minutes.
                            let grace = *grace.get_or_insert_with(|| {
                                let (_, window_alive, window_flags) =
                                    crate::ui::input::window_snapshot();
                                let minimized =
                                    window_flags & crate::ui::input::SDL_WINDOW_MINIMIZED != 0;
                                if minimized && window_alive != Some(false) {
                                    Duration::from_secs(120)
                                } else {
                                    Duration::from_secs(3)
                                }
                            });
                            if since.elapsed() >= grace {
                                unsafe {
                                    libc::kill(libc::getpid(), libc::SIGKILL);
                                    libc::_exit(0);
                                }
                            }
                        }
                        _ => {}
                    }
                }

                std::thread::sleep(Duration::from_millis(250));
            }
        });
    if let Err(error) = spawned {
        logging::warn(format!("cannot spawn swapchain watchdog: {error}"));
    }
}

/// Called from the `OnRenderStart` hook on the game thread. Runs on every
/// rendered frame so the Panorama HUD/ESP follow the game instead of a fixed
/// timer; the polling fallback still uses [`build::TICK_HZ`].
pub fn on_game_frame() {
    let _hook = HookCall::new();
    let input_start = Instant::now();
    crate::ui::input::refresh_window_state();
    profile::record("runtime", "input.window", input_start.elapsed());
    let Ok(mut guard) = SHARED.try_lock() else {
        return;
    };
    let Some(shared) = guard.as_mut() else {
        return;
    };
    if !shared.hooked {
        return;
    }

    shared.last_tick = Instant::now();
    shared.tick(true);
}

fn stopping() -> bool {
    STOP.load(Ordering::SeqCst)
}

/// Sleeps while remaining responsive to [`stop`]. Returns false if stopping.
fn sleep(duration: Duration) -> bool {
    let deadline = Instant::now() + duration;
    loop {
        if stopping() {
            return false;
        }
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        std::thread::sleep((deadline - now).min(Duration::from_millis(50)));
    }
}

fn wait_for_module(name: &str, timeout: Duration) -> Option<Module> {
    let start = Instant::now();
    let mut warned = false;

    while start.elapsed() < timeout {
        if stopping() {
            return None;
        }
        if let Some(module) = platform::find_module(name) {
            return Some(module);
        }
        if !warned {
            logging::info(format!("waiting for {name} to be loaded"));
            warned = true;
        }
        if !sleep(Duration::from_millis(250)) {
            return None;
        }
    }

    None
}

fn with_shared(mut update: impl FnMut(&mut Shared)) {
    let mut guard = SHARED.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(shared) = guard.as_mut() {
        update(shared);
    }
}

/// Scans every signature a second time to report duplicates and log the
/// resolved table. Runs once at startup.
fn log_diagnostics(client: &Module) {
    let segments: Vec<MemSegment<'_>> = client
        .segments()
        .iter()
        .map(|segment| MemSegment {
            start: segment.start,
            bytes: unsafe { client.segment_bytes(segment) },
        })
        .collect();

    let diagnostics =
        Diagnostics::collect(client.name(), client.base(), &segments, |address| unsafe {
            platform::read_ptr(address)
        });

    let duplicates = diagnostics.duplicates();
    if !duplicates.is_empty() {
        logging::warn(format!(
            "ambiguous signatures (first match is used): {}",
            duplicates.join(", ")
        ));
    }

    logging::info(format!(
        "signatures: {}/{} resolved",
        diagnostics.resolved_count(),
        diagnostics.reports.len()
    ));
}

fn shutdown(message: &str) {
    logging::info(message);
    *SHARED.lock().unwrap_or_else(|error| error.into_inner()) = None;
}

fn run() {
    let _live = LiveThread::new();
    disable_core_dumps();
    logging::init();
    install_termination_handlers();
    spawn_exit_watchdog();
    spawn_swapchain_watchdog();
    crate::ui::egui::start();
    logging::info(format!(
        "ebolb {} starting ({})",
        build::VERSION,
        std::env::consts::OS
    ));

    let Some(client) = wait_for_module(build::CLIENT_MODULE, Duration::from_secs(120)) else {
        if stopping() {
            logging::info("runtime stopped before the client module was found");
        } else {
            logging::error(format!(
                "{} not found after 120s; giving up",
                build::CLIENT_MODULE
            ));
        }
        return;
    };
    logging::info(format!(
        "{} loaded at {:#x} ({} readable segment(s))",
        client.name(),
        client.base(),
        client.segments().len()
    ));

    let (mut offsets, from_dump) = match Offsets::from_dump(client.base()) {
        Some(offsets) => {
            logging::info(format!(
                "offsets loaded from build-time dump ({})",
                crate::cs2::DUMP_SOURCE
            ));
            (offsets, true)
        }
        None => {
            let offsets = loop {
                if stopping() {
                    return;
                }
                match Offsets::resolve(&client) {
                    Ok(offsets) => break offsets,
                    Err(missing) => {
                        logging::warn(format!("{missing}; retrying in 5s"));
                        if !sleep(Duration::from_secs(5)) {
                            return;
                        }
                    }
                }
            };
            (offsets, false)
        }
    };
    // The build-time dump predates the scene-object signatures, and this path
    // bypasses `Offsets::resolve`, so fill them in here. Chams needs the
    // render-component chain to map player entities to drawn scene objects.
    offsets.resolve_scene_offsets(&client);

    // The skybox rebuild signature postdates the build-time dump, so a
    // dump-based start leaves it at zero and night mode never rebuilds the
    // cached skybox (the tint is written but the screen keeps the day sky).
    offsets.resolve_night_skybox(&client);
    // The dump also predates the round/game-rules and player-resource
    // signatures, which the plant alert needs for the bombsite icon.
    offsets.resolve_bomb_info(&client);
    if offsets.player_resource == 0
        || offsets.bombsite_a_center == 0
        || offsets.bombsite_b_center == 0
    {
        logging::warn(
            "bomb info: player-resource/bombsite signatures missing; plant site icon unavailable",
        );
    } else {
        logging::info("bomb info: bombsite centers resolved");
    }
    if offsets.night_skybox_update == 0 {
        logging::warn(
            "night mode: skybox update signature not found; the sky tint will not be visible",
        );
    }

    // The dump stores signature offsets only; aimbot fields live in the
    // schema. Resolve them after the client is up and retry briefly in case
    // `libschemasystem.so` is still being mapped.
    offsets.aim = crate::cs2::schema::resolve_aim_offsets();
    if offsets.aim.is_none() {
        for _ in 0..10 {
            if !sleep(Duration::from_millis(200)) {
                return;
            }
            if let Some(aim) = crate::cs2::schema::resolve_aim_offsets() {
                offsets.aim = Some(aim);
                break;
            }
        }
    }
    match &offsets.aim {
        Some(aim) => logging::info(format!(
            "aimbot offsets: v_angle=+{:#x} bones=+{:#x} view_offset=+{:#x}",
            aim.view_angles, aim.game_scene_node, aim.eye_offset
        )),
        None => {
            logging::warn("aimbot offsets: game schema unavailable, using built-in fallback");
            offsets.aim = Some(crate::cs2::schema::fallback_aim_offsets());
        }
    }

    // Night mode needs the camera-services chain and the exposure fields. Like
    // the aim offsets they live in the schema, so resolve them separately and
    // keep a known-build fallback for a closed schema.
    offsets.world = crate::cs2::schema::resolve_world_offsets();
    match &offsets.world {
        Some(world) => logging::info(format!(
            "night mode offsets: camera=+{:#x} volume=+{:#x} pp_exposure=+{:#x} tonemap=+{:#x} post_settings=+{:#x} bloom=has{:#x}/params{:#x}/strength{:#x} smoke=+{:#x}",
            world.camera_services,
            world.active_pp_volume,
            world.pp_min_exposure,
            world.tonemap_controller,
            world.post_settings,
            world.resource_has_bloom,
            world.resource_bloom_params,
            world.bloom_strength,
            world.smoke_color
        )),
        None => {
            logging::warn("night mode offsets: game schema unavailable, using built-in fallback");
            offsets.world = Some(crate::cs2::schema::fallback_world_offsets());
        }
    }

    // The spectator list reads the observer services and the controller
    // name/SteamID. These are pure schema fields and there is no safe fallback
    // for a different platform layout.
    offsets.spectators = crate::cs2::schema::resolve_spectator_offsets();
    match &offsets.spectators {
        Some(spectators) => logging::info(format!(
            "spectator offsets: observers=+{:#x} mode=+{:#x} target=+{:#x} name=+{:#x} steamid=+{:#x} observer_pawn=+{:#x} alive=+{:#x}",
            spectators.observer_services,
            spectators.observer_mode,
            spectators.observer_target,
            spectators.player_name,
            spectators.steam_id,
            spectators.observer_pawn,
            spectators.pawn_is_alive
        )),
        None => {
            logging::warn("spectator offsets: game schema unavailable; spectator list disabled")
        }
    }

    offsets.game_info = crate::cs2::schema::resolve_game_info_offsets();
    match &offsets.game_info {
        Some(game_info) => logging::info(format!("game info offsets: ping=+{:#x}", game_info.ping)),
        None => logging::warn("game info offsets: ping schema unavailable; showing --"),
    }

    // The day/night transition also writes map entities (`env_sky`,
    // `light_environment`, gradient fog and dynamic lights). These are pure
    // schema fields, so always keep a usable layout.
    offsets.lighting = Some(crate::cs2::schema::resolve_lighting_offsets());
    if let Some(lighting) = &offsets.lighting {
        logging::info(format!(
            "night sky offsets: tint=+{:#x} material=+{:#x} sun=+{:#x} fog=+{:#x} lights=+{:#x} probe=+{:#x} skybox={:#x}",
            lighting.sky.tint,
            lighting.sky.sky_material,
            lighting.global_light.light_color,
            lighting.fog.color,
            lighting.barn_light.brightness,
            lighting.probe.color,
            offsets.night_skybox_update
        ));
    }

    // Writing `v_angle` alone is not enough once the input system rebuilds the
    // user command. Locate `CCSGOInput` too so both copies get the new angles.
    offsets.input = crate::cs2::input::resolve();
    match offsets.input {
        Some(input) => logging::info(format!(
            "CCSGOInput found at {:#x} (view angles +{:#x})",
            input.instance, input.view_angles
        )),
        None => logging::warn(
            "CCSGOInput not found; aimbot writes v_angle only (input may overwrite it)",
        ),
    }

    logging::info(format!("offsets ready: {}", offsets.summary()));
    crate::cs2::cvar::enable_grenade_camera();

    let scenesystem_ready = wait_for_module("libscenesystem.so", Duration::from_secs(20)).is_some();
    let materialsystem_ready =
        wait_for_module("libmaterialsystem2.so", Duration::from_secs(20)).is_some();
    if scenesystem_ready && materialsystem_ready {
        if !crate::game::chams_hook::install() {
            logging::warn("chams: material hook not installed");
        }
    } else {
        logging::warn("chams: scene/material modules not loaded; chams disabled");
    }

    if wait_for_module("libparticles.so", Duration::from_secs(20)).is_some() {
        crate::game::particle_hook::install();
    } else {
        logging::warn("particles: libparticles.so not loaded; particle recolour disabled");
    }

    if offsets.view_render == 0 {
        logging::warn("view_render not available; using the polling thread");
    }
    if from_dump {
        logging::info("signature scan skipped; rerun ebolb-dumper after a game update");
    } else {
        log_diagnostics(&client);
    }

    let config = ConfigStore::open(paths::config_file());
    let configured_mesh_path = config.get().aimbot.collision_mesh_path.clone();
    let (collision_bvh, loaded_mesh_path) = if let Some(bvh) = crate::world::map::read::read_bvh() {
        logging::info(format!(
            "built collision BVH from game physics: {} triangles",
            bvh.all_triangles().len()
        ));
        (Some(Arc::new(bvh)), "<live>".to_string())
    } else if let Some(mesh) = crate::world::map::autodetect::auto_load_mesh() {
        logging::info(format!(
            "auto-loaded collision mesh: {} triangles",
            mesh.len()
        ));
        (
            Some(Arc::new(crate::world::bvh::Bvh::from_mesh(&mesh))),
            "<auto>".to_string(),
        )
    } else if !configured_mesh_path.is_empty() {
        match crate::world::map::load::load_mesh(&configured_mesh_path) {
            Some(mesh) => {
                logging::info(format!(
                    "loaded collision mesh for geometry wall check: {} triangles",
                    mesh.len()
                ));
                (
                    Some(Arc::new(crate::world::bvh::Bvh::from_mesh(&mesh))),
                    configured_mesh_path.clone(),
                )
            }
            None => {
                logging::warn(format!(
                    "failed to load collision mesh from {configured_mesh_path}"
                ));
                (None, configured_mesh_path.clone())
            }
        }
    } else {
        (None, configured_mesh_path.clone())
    };
    if collision_bvh.is_none() {
        logging::warn("no collision BVH yet; wall check falls back to spotted flag");
    }
    let features = default_features();
    let feature_count = features.len();
    let shared = Shared {
        offsets: offsets.clone(),
        config,
        features,
        frame: Frame::default(),
        night_mode: NightModeState::default(),
        aimbot: AimbotState::default(),
        triggerbot: TriggerbotState::default(),
        rcs: RcsState::default(),
        collision_bvh,
        loaded_mesh_path,
        map_name: String::new(),
        map_check_at: Instant::now(),
        config_list_at: Instant::now(),
        mesh_retry_at: Instant::now(),
        last_aim_wrote: false,
        last_rcs_wrote: false,
        aimbot_hotkey_down: false,
        aimbot_hotkey_active: false,
        triggerbot_hotkey_down: false,
        triggerbot_hotkey_active: false,
        world_dump_key_down: false,
        trigger_hook_installed: false,
        last_tick: Instant::now(),
        hooked: false,
        hook_installed_at: Instant::now(),
        ticks: 0,
        logged_game_tick: false,
        disable_done: false,
        panorama_offsets: None,
        panorama: None,
    };

    *SHARED.lock().unwrap_or_else(|error| error.into_inner()) = Some(shared);

    let tick = Duration::from_millis(1000 / build::TICK_HZ);
    let mut last_module_check = Instant::now();
    // Try the game-thread hook right away: the polling tick must not call
    // game code, so in-game positions only appear once the hook is in.
    let mut last_hook_attempt = Instant::now()
        .checked_sub(Duration::from_secs(5))
        .unwrap_or_else(Instant::now);
    let mut last_panorama_check = Instant::now()
        .checked_sub(Duration::from_secs(5))
        .unwrap_or_else(Instant::now);
    let mut hook_instance = 0usize;
    let mut module_missing = 0u32;

    logging::info(format!(
        "runtime started: {feature_count} feature(s), {} Hz",
        build::TICK_HZ
    ));
    logging::info(
        "polling fallback is read-only (no C_BaseEntity calls); positions are read from memory",
    );

    // From here on SDL is loaded by the game, so the watchdog may query the
    // main window without racing the module load.
    WINDOW_WATCH_READY.store(true, Ordering::SeqCst);

    loop {
        if stopping() {
            shutdown("runtime stopped");
            return;
        }

        // The game unloads the client module on shutdown; stop scanning then.
        // `/proc/self/maps` parsing is not free, so check every 5 seconds.
        // Require two consecutive misses so a transient read error cannot kill
        // the game. The main-thread watchdog handles the common case much
        // faster; this covers a stuck engine teardown that already unloaded us.
        if last_module_check.elapsed() >= Duration::from_secs(5) {
            if platform::find_module(build::CLIENT_MODULE).is_none() {
                module_missing += 1;
                if module_missing >= 2 {
                    force_exit("client module unloaded; game is closing");
                }
                logging::warn("client module missing; confirming game shutdown");
            } else {
                module_missing = 0;
            }
            last_module_check = Instant::now();
        }

        // Install the game-thread hook, or re-install it when the
        // `CViewRender` instance changed (new map / reconnect).
        if !is_disabled() && last_hook_attempt.elapsed() >= Duration::from_secs(2) {
            if let Some(instance) = render_hook::instance(offsets.view_render) {
                if instance != hook_instance && unsafe { render_hook::install(offsets.view_render) }
                {
                    hook_instance = instance;
                    with_shared(|shared| {
                        shared.hooked = true;
                        shared.hook_installed_at = Instant::now();
                        shared.last_tick = Instant::now();
                    });
                    logging::info(format!(
                        "render hook installed at {instance:#x}; ticking on the game thread"
                    ));
                }
            }
            if let Some(input) = offsets.input {
                let mut installed_now = false;
                let mut install_failed = false;
                with_shared(|shared| {
                    if !shared.trigger_hook_installed {
                        if unsafe {
                            control_create_move::install(input, offsets.local_player_controller)
                        } {
                            shared.trigger_hook_installed = true;
                            installed_now = true;
                        } else {
                            install_failed = true;
                        }
                    }
                });
                if installed_now {
                    logging::info("CCSGOInput::CreateMove hook installed; triggerbot can fire");
                }
                if install_failed {
                    logging::warn("triggerbot: CreateMove hook install FAILED");
                }
            } else {
                logging::warn(
                    "triggerbot: offsets.input is None (RTTI lookup failed); hook not installed",
                );
            }
            last_hook_attempt = Instant::now();
        }

        // `libpanorama.so` may load after `libclient.so`; retry until both are
        // mapped. Resolution walks module segments, so keep it off the game
        // thread.
        if !is_disabled() && last_panorama_check.elapsed() >= Duration::from_secs(2) {
            last_panorama_check = Instant::now();
            let mut resolved = None;
            with_shared(|shared| {
                if shared.panorama.is_none() {
                    if let Ok(offsets) = PanoramaOffsets::resolve() {
                        shared.panorama_offsets = Some(offsets.clone());
                        shared.panorama = Some(Panorama::new(offsets.clone()));
                        resolved = Some(offsets);
                    }
                }
            });
            if let Some(offsets) = resolved {
                logging::info(format!(
                    "panorama: ready (engine={:#x} main_menu={:#x} hud={:#x})",
                    offsets.ui_engine_global, offsets.main_menu_global, offsets.hud_global
                ));
            }
        }

        let mut stalled = false;
        {
            let mut guard = SHARED.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(shared) = guard.as_mut() {
                // Only consider the hook stalled once it has had a chance to
                // run: the polling tick does not advance `last_tick`.
                if shared.hooked
                    && shared.hook_installed_at.elapsed() > Duration::from_secs(2)
                    && shared.last_tick.elapsed() > Duration::from_secs(2)
                {
                    shared.hooked = false;
                    stalled = true;
                }
                // Tick on every iteration even while the hook is installed:
                // the polling tick only reads memory now, and a hook that never
                // fires must not freeze the features for the stall window
                // (that left the ESP/glow drawing a 2 s old frame every cycle).
                shared.tick(false);
            }
        }
        if stalled {
            hook_instance = 0;
            logging::warn("render hook stalled; falling back to polling");
        }

        if !sleep(tick) {
            shutdown("runtime stopped");
            return;
        }
    }
}

fn combat_bind(hotkey: AimHotkey, mode: AimKeyMode) -> String {
    if hotkey.is_none() {
        "always".to_owned()
    } else {
        format!("{} {}", hotkey.label(), mode.as_str())
    }
}

fn target_label(snapshot: &crate::game::Snapshot, target: Option<usize>) -> String {
    let Some(entity) = target else {
        return "--".to_owned();
    };
    if let Some(player) = snapshot
        .players
        .iter()
        .find(|player| player.entity == entity)
    {
        let relation = if player.is_local {
            "self"
        } else if player.is_enemy.unwrap_or(false) {
            "enemy"
        } else {
            "team"
        };
        format!("#{} {} {}hp", player.entity_index, relation, player.health)
    } else {
        format!("{entity:#x}")
    }
}
