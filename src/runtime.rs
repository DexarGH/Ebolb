//! Background runtime.
//!
//! The upstream C++ project initializes from the game thread through SDL hooks. This
//! rewrite has two modes:
//!
//! * **game-thread mode** — after startup, `CViewRender::OnRenderStart` is
//!   hooked ([`crate::render_hook`]) and [`on_game_frame`] runs the features
//!   from the render thread, like upstream. This is the safe mode: pointers
//!   are read while the game is using them.
//! * **polling fallback** — if the hook cannot be installed, a 60 Hz thread
//!   reads the world instead. Pointers may go stale between reads; see
//!   `.ai.readme`.
//!
//! Startup is always done from the injected thread: wait for the client
//! module, resolve signatures, then hand the state to the hook.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::build;
use crate::config::{AimKeyMode, ConfigStore};
use crate::cs2::{Diagnostics, Offsets};
use crate::features::{default_features, Feature, Frame};
use crate::game::aimbot::AimbotState;
use crate::game::rcs::RcsState;
use crate::game::triggerbot::{self, TriggerbotState};
use crate::game::Game;
use crate::game::NightModeState;
use crate::logging;
use crate::panorama::{Panorama, PanoramaOffsets};
use crate::paths;
use crate::pattern::MemSegment;
use crate::platform::{self, Module};
use crate::render_hook;
use crate::ui::{self, UiStatus};

static STARTED: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);

/// State shared between the startup/polling thread and the render hook.
/// `None` before startup completes and after shutdown, so a hook that fires
/// during either window is a no-op.
static SHARED: Mutex<Option<Shared>> = Mutex::new(None);

struct Shared {
    offsets: Offsets,
    config: ConfigStore,
    features: Vec<Box<dyn Feature>>,
    frame: Frame,
    /// Entities whose glow outline was last written, so it can be cleared when
    /// a player stops being a glow target.
    outline_glow_applied: Vec<usize>,
    /// Entities whose model glow was last applied, see [`Self::outline_glow_applied`].
    model_glow_applied: Vec<usize>,
    /// Night mode's saved exposure values, restored when it is disabled.
    night_mode: NightModeState,
    aimbot: AimbotState,
    triggerbot: TriggerbotState,
    rcs: RcsState,
    /// Collision BVH used by the geometry-based wall check (optional).
    collision_bvh: Option<Arc<crate::parser::bvh::Bvh>>,
    /// Path of the mesh currently loaded into `collision_bvh`.
    loaded_mesh_path: String,
    /// Map whose physics the current BVH belongs to; used to detect a map change.
    map_name: String,
    /// Earliest time to sample the current map name again.
    map_check_at: Instant,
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
    last_status_log: Instant,
    last_entity_log: Instant,
    /// True once the game-thread hook is responsible for ticking.
    hooked: bool,
    /// When the current hook went in. The stall check needs it: the polling
    /// tick does not touch `last_tick`, so without this the hook was marked
    /// stalled on the very iteration that installed it and never ticked at all.
    hook_installed_at: Instant,
    ticks: u64,
    /// One-shot: logs the first tick that ran on the game thread.
    logged_game_tick: bool,
    /// Panorama signatures, resolved off the game thread once both modules load.
    panorama_offsets: Option<PanoramaOffsets>,
    panorama: Option<Panorama>,
    /// Avoids spamming the log while `libpanorama.so` is still loading.
    panorama_warned: bool,
}

impl Shared {
    /// One feature tick.
    ///
    /// `game_thread` is false for the polling fallback: that thread must not
    /// call game functions (see [`Game::game_thread`]); positions are read
    /// straight from memory there.
    fn tick(&mut self, game_thread: bool) {
        if let Some(config) = ui::take_pending_config() {
            self.config.replace(config);
        }
        self.config.reload_if_changed();
        let mut settings = self.config.get();

        // Panorama menu commands arrive through a panel attribute and are
        // consumed before the features run, so a settings change is visible in
        // the same frame.
        if game_thread {
            if let Some(panorama) = self.panorama.as_mut() {
                let commands = panorama.poll_commands(&settings);
                if !commands.is_empty() {
                    let mut config = settings.clone();
                    let mut changed = false;
                    for (key, value) in commands {
                        if config.set_key(&key, &value) {
                            changed = true;
                        } else {
                            logging::warn(format!("panorama: unknown config key {key}"));
                        }
                    }
                    if changed {
                        self.config.replace(config);
                        settings = self.config.get();
                    }
                }
            }
        }

        // Collision geometry: prefer the live physics world (real collision,
        // like deadlocked) and fall back to a mesh file. Retry until the live
        // BVH is available, so a file fallback gets upgraded once in-game.
        // Building the BVH is CPU-heavy, so only do it on the polling thread.
        let now = Instant::now();
        if now >= self.map_check_at {
            self.map_check_at = now + Duration::from_secs(1);
            if let Some(map) = self.offsets.current_map() {
                if !map.is_empty() && map != self.map_name {
                    if !self.map_name.is_empty() {
                        logging::info(format!("map changed to {map}; rebuilding collision BVH"));
                        self.collision_bvh = None;
                        self.loaded_mesh_path.clear();
                        self.mesh_retry_at = now;
                    }
                    self.map_name = map;
                }
            }
        }
        if !game_thread && self.loaded_mesh_path != "<live>" && now >= self.mesh_retry_at {
            self.mesh_retry_at = now + Duration::from_secs(5);
            if let Some(bvh) = crate::map::read::read_bvh() {
                logging::info(format!(
                    "built collision BVH from game physics: {} triangles",
                    bvh.all_triangles().len()
                ));
                self.collision_bvh = Some(Arc::new(bvh));
                self.loaded_mesh_path = "<live>".to_string();
            } else if self.collision_bvh.is_none() {
                let configured_path = settings.aimbot.collision_mesh_path.clone();
                if !configured_path.is_empty() && configured_path != self.loaded_mesh_path {
                    match crate::map::load::load_mesh(&configured_path) {
                        Some(mesh) => {
                            logging::info(format!(
                                "loaded collision mesh: {} triangles",
                                mesh.len()
                            ));
                            self.collision_bvh =
                                Some(Arc::new(crate::parser::bvh::Bvh::from_mesh(&mesh)));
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
        let snapshot = unsafe { game.snapshot() };

        self.frame.clear();
        for feature in &mut self.features {
            feature.update(&settings, &snapshot, &mut self.frame);
        }

        // The world dumper is a diagnostic, not a feature: on the rising edge of
        // its bind it writes a file with every lighting entity of the current
        // map, so a reference night map can be diffed against a day map. It
        // walks the entity list, so it only runs on the game thread.
        let dump = &settings.world_dump;
        let dump_down = if dump.enabled {
            dump.bind
                .mouse_button()
                .and_then(crate::ingame_ui::mouse_button_down)
                .or_else(|| {
                    dump.bind
                        .scancode()
                        .and_then(crate::ingame_ui::keyboard_key_down)
                })
                .unwrap_or(false)
        } else {
            false
        };
        let dump_pressed = dump_down && !self.world_dump_key_down;
        self.world_dump_key_down = dump_down;
        if dump_pressed && game_thread {
            match unsafe { game.dump_world() } {
                Some(path) => logging::info(format!(
                    "world dump written to {} (bind again on the other map to compare)",
                    path.display()
                )),
                None => logging::warn("world dump failed: no entity list or no dump directory"),
            }
        } else if dump_pressed {
            // The entity list walk races with the engine off the game thread;
            // refuse rather than risk a crash in the game.
            logging::warn("world dump needs the game-thread hook, which is not installed");
        }

        // Writing view angles is engine state, like the glows below. It only
        // happens on the game thread; the polling tick is a no-op.
        let aim = &settings.aimbot;
        let hotkey_down = if aim.hotkey.is_none() {
            true
        } else {
            aim.hotkey
                .mouse_button()
                .and_then(crate::ingame_ui::mouse_button_down)
                .or_else(|| {
                    aim.hotkey
                        .scancode()
                        .and_then(crate::ingame_ui::keyboard_key_down)
                })
                .unwrap_or(true)
        };
        let aim_active = if !settings.aimbot_enabled {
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
        let aim_wrote = if !game_thread {
            false
        } else if !settings.aimbot_enabled {
            self.aimbot.reset();
            false
        } else if aim_active {
            unsafe { game.aimbot(aim, &snapshot, &mut self.aimbot) }
        } else {
            self.aimbot.reset();
            false
        };
        if game_thread {
            self.last_aim_wrote = aim_wrote;
        }

        // Recoil control and the triggerbot both touch state that only makes
        // sense on the game thread. The polling tick must not reset them (it
        // would wipe the RCS smoothing history) and must not clear the fire
        // flag between game ticks.
        let rcs_wrote = if !game_thread {
            false
        } else if settings.rcs.enabled {
            // Recoil control writes the same angle fields as the aimbot, so it
            // only runs while the aimbot is idle. Do not call into it (and thus
            // write angles) when the aimbot already wrote this tick.
            if aim_wrote && settings.rcs.only_when_aimbot_inactive {
                logging::debug("rcs: skipped (aimbot wrote this tick)");
                false
            } else {
                unsafe { game.rcs(&settings.rcs, &snapshot, aim_wrote, &mut self.rcs) }
            }
        } else {
            self.rcs.reset();
            false
        };
        if game_thread {
            self.last_rcs_wrote = rcs_wrote;

            // Triggerbot only publishes the fire flag; the CreateMove hook
            // turns it into `IN_ATTACK` on the game thread.
            let trigger = &settings.triggerbot;
            let trigger_hotkey_down = if trigger.hotkey.is_none() {
                true
            } else {
                trigger
                    .hotkey
                    .mouse_button()
                    .and_then(crate::ingame_ui::mouse_button_down)
                    .or_else(|| {
                        trigger
                            .hotkey
                            .scancode()
                            .and_then(crate::ingame_ui::keyboard_key_down)
                    })
                    .unwrap_or(true)
            };
            let trigger_active = if !trigger.enabled {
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

            let fire = if trigger_active {
                unsafe { game.triggerbot(trigger, &snapshot, &mut self.triggerbot) }
            } else {
                self.triggerbot.reset();
                false
            };
            triggerbot::set_fire(fire);
        } else {
            // Polling tick must not clear the fire flag between game ticks.
        }

        // Use cached wrote flags for HUD so polling ticks don't flicker.
        let hud_aim_wrote = if game_thread {
            aim_wrote
        } else {
            self.last_aim_wrote
        };
        let hud_rcs_wrote = if game_thread {
            rcs_wrote
        } else {
            self.last_rcs_wrote
        };

        // Both glows are engine state, not draw commands: write them every
        // tick for the current targets. They are different effects, though:
        // the outline is the `CGlowProperty` shell, model glow is the game's
        // spawn-protection effect on the entity's scene objects.
        let collect = |targets: &[crate::features::GlowTarget]| {
            let mut colors: Vec<(usize, [u8; 4])> = Vec::new();
            for target in targets {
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
        let outline = collect(&self.frame.outline_glow);
        let model = collect(&self.frame.model_glow);
        unsafe {
            game.apply_outline_glow(&outline, &mut self.outline_glow_applied);
            game.apply_model_glow(&model, &mut self.model_glow_applied);
            // Night mode writes entity fields and periodically scans the entity
            // list. The polling fallback holds the shared lock while it ticks,
            // so doing that there stalls the game thread's `try_lock`; keep it
            // on the render hook.
            if game_thread {
                game.apply_night_mode(self.frame.night_mode.as_ref(), &mut self.night_mode);
            }
        }

        // Publish a small debug HUD for diagnosing aimbot/RCS.
        let local_pos = snapshot
            .players
            .iter()
            .find(|p| p.is_local)
            .and_then(|p| p.position)
            .map(|p| format!("{:.0},{:.0},{:.0}", p.x, p.y, p.z))
            .unwrap_or_else(|| "n/a".to_string());
        let enemies = snapshot
            .players
            .iter()
            .filter(|p| !p.is_local && p.team != snapshot.local_team.unwrap_or(0))
            .count();
        let weapon_idx = snapshot
            .local_pawn
            .and_then(|pawn| unsafe { game.weapon_item_index(pawn, self.offsets.aim.as_ref()?) })
            .map(|i| i.to_string())
            .unwrap_or_else(|| "none".to_string());
        let aim_target = self
            .aimbot
            .target
            .map(|e| format!("{:#x}", e))
            .unwrap_or_else(|| "none".to_string());
        let debug_text = format!(
            "pos: {}\ntick: {}\nweapon: {}\nenemies: {}\naimbot: {} (wrote: {}) target: {}\nrcs: wrote: {}",
            local_pos,
            self.ticks,
            weapon_idx,
            enemies,
            if aim_active { "ON" } else { "OFF" },
            hud_aim_wrote,
            aim_target,
            hud_rcs_wrote,
        );
        if game_thread {
            if let Some(panorama) = self.panorama.as_mut() {
                panorama.update(&settings, &self.frame, snapshot.in_game, &debug_text);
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

        ui::publish_status(UiStatus {
            hooked: self.hooked,
            in_game: snapshot.in_game,
            players: snapshot.players.len(),
            player_boxes: self.frame.player_boxes.len(),
            model_glow: self.frame.model_glow.len(),
            outline_glow: self.frame.outline_glow.len(),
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
        });

        if snapshot.players.is_empty()
            && logging::enabled(logging::Level::Debug)
            && self.last_entity_log.elapsed() >= Duration::from_secs(5)
        {
            self.last_entity_log = Instant::now();
            logging::debug(format!("entity walk: {}", unsafe {
                game.entity_walk_report()
            }));
        }

        if self.last_status_log.elapsed() >= Duration::from_secs(10) {
            let first_box = self
                .frame
                .player_boxes
                .first()
                .map(|b| format!("{:.0},{:.0} {:.0}x{:.0}", b.x, b.y, b.width, b.height))
                .unwrap_or_default();
            let hud_diag = self
                .panorama
                .as_mut()
                .and_then(Panorama::hud_diag)
                .unwrap_or_default();
            logging::debug(format!(
                "in_game={} players={} boxes={} matrix={} first='{}' bomb={} model_glow={} outline_glow={} hud='{}'",
                snapshot.in_game,
                snapshot.players.len(),
                self.frame.player_boxes.len(),
                snapshot.view_matrix.is_some(),
                first_box,
                self.frame.bomb_timer.is_some(),
                self.frame.model_glow.len(),
                self.frame.outline_glow.len(),
                hud_diag
            ));
            self.last_status_log = Instant::now();
        }
    }
}

/// Starts the runtime once. Subsequent calls are ignored.
pub fn start() {
    if STARTED.swap(true, Ordering::SeqCst) {
        logging::debug("runtime already started");
        return;
    }
    STOP.store(false, Ordering::SeqCst);

    let spawned = std::thread::Builder::new()
        .name("vibekill".to_owned())
        .stack_size(1 << 20)
        .spawn(run);

    if let Err(error) = spawned {
        STARTED.store(false, Ordering::SeqCst);
        logging::error(format!("cannot spawn runtime thread: {error}"));
    }
}

/// Signals the runtime thread to stop. It is **not** joined; there is no clean
/// unload, the game process restarts.
pub fn stop() {
    STOP.store(true, Ordering::SeqCst);
}

/// Called from the `OnRenderStart` hook on the game thread. Runs on every
/// rendered frame so the Panorama HUD/ESP follow the game instead of a fixed
/// timer; the polling fallback still uses [`build::TICK_HZ`].
pub fn on_game_frame() {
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
    if logging::enabled(logging::Level::Debug) {
        logging::debug(format!("\n{}", diagnostics.table()));
    }
}

fn shutdown(message: &str) {
    logging::info(message);
    *SHARED.lock().unwrap_or_else(|error| error.into_inner()) = None;
}

fn run() {
    logging::init();
    logging::info(format!(
        "VibeKill {} starting ({})",
        build::VERSION,
        std::env::consts::OS
    ));

    let Some(client) = wait_for_module(build::CLIENT_MODULE, Duration::from_secs(120)) else {
        logging::error(format!(
            "{} not found after 120s; giving up",
            build::CLIENT_MODULE
        ));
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
    // The skybox rebuild signature postdates the build-time dump, so a
    // dump-based start leaves it at zero and night mode never rebuilds the
    // cached skybox (the tint is written but the screen keeps the day sky).
    offsets.resolve_night_skybox(&client);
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
            "night mode offsets: camera=+{:#x} volume=+{:#x} pp_exposure=+{:#x} tonemap=+{:#x}",
            world.camera_services,
            world.active_pp_volume,
            world.pp_min_exposure,
            world.tonemap_controller
        )),
        None => {
            logging::warn("night mode offsets: game schema unavailable, using built-in fallback");
            offsets.world = Some(crate::cs2::schema::fallback_world_offsets());
        }
    }

    // The day/night transition also writes map entities (`env_sky`,
    // `light_environment`, gradient fog and dynamic lights). These are pure
    // schema fields, so always keep a usable layout.
    offsets.lighting = Some(crate::cs2::schema::resolve_lighting_offsets());
    if let Some(lighting) = &offsets.lighting {
        logging::info(format!(
            "night sky offsets: tint=+{:#x} sun=+{:#x} fog=+{:#x} lights=+{:#x} probe=+{:#x} skybox={:#x}",
            lighting.sky.tint,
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
    if offsets.view_render == 0 {
        logging::warn("view_render not available; using the polling thread");
    }
    if from_dump {
        logging::info("signature scan skipped; rerun vibekill-dumper after a game update");
    } else {
        log_diagnostics(&client);
    }

    let config = ConfigStore::open(paths::config_file());
    let configured_mesh_path = config.get().aimbot.collision_mesh_path.clone();
    let (collision_bvh, loaded_mesh_path) = if let Some(bvh) = crate::map::read::read_bvh() {
        logging::info(format!(
            "built collision BVH from game physics: {} triangles",
            bvh.all_triangles().len()
        ));
        (Some(Arc::new(bvh)), "<live>".to_string())
    } else if let Some(mesh) = crate::map::autodetect::auto_load_mesh() {
        logging::info(format!(
            "auto-loaded collision mesh: {} triangles",
            mesh.len()
        ));
        (
            Some(Arc::new(crate::parser::bvh::Bvh::from_mesh(&mesh))),
            "<auto>".to_string(),
        )
    } else if !configured_mesh_path.is_empty() {
        match crate::map::load::load_mesh(&configured_mesh_path) {
            Some(mesh) => {
                logging::info(format!(
                    "loaded collision mesh for geometry wall check: {} triangles",
                    mesh.len()
                ));
                (
                    Some(Arc::new(crate::parser::bvh::Bvh::from_mesh(&mesh))),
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
        outline_glow_applied: Vec::new(),
        model_glow_applied: Vec::new(),
        night_mode: NightModeState::default(),
        aimbot: AimbotState::default(),
        triggerbot: TriggerbotState::default(),
        rcs: RcsState::default(),
        collision_bvh,
        loaded_mesh_path,
        map_name: String::new(),
        map_check_at: Instant::now(),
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
        last_status_log: Instant::now(),
        last_entity_log: Instant::now(),
        hooked: false,
        hook_installed_at: Instant::now(),
        ticks: 0,
        logged_game_tick: false,
        panorama_offsets: None,
        panorama: None,
        panorama_warned: false,
    };

    *SHARED.lock().unwrap_or_else(|error| error.into_inner()) = Some(shared);

    let tick = Duration::from_millis(1000 / build::TICK_HZ);
    let mut last_status_log = Instant::now();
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

    logging::info(format!(
        "runtime started: {feature_count} feature(s), {} Hz",
        build::TICK_HZ
    ));
    logging::info(
        "polling fallback is read-only (no C_BaseEntity calls); positions are read from memory",
    );

    loop {
        if stopping() {
            shutdown("runtime stopped");
            return;
        }

        // The game unloads the client module on shutdown; stop scanning then.
        // `/proc/self/maps` parsing is not free, so check every 5 seconds.
        if last_module_check.elapsed() >= Duration::from_secs(5) {
            if platform::find_module(build::CLIENT_MODULE).is_none() {
                shutdown("client module unloaded; stopping runtime");
                return;
            }
            last_module_check = Instant::now();
        }

        // Install the game-thread hook, or re-install it when the
        // `CViewRender` instance changed (new map / reconnect).
        if last_hook_attempt.elapsed() >= Duration::from_secs(2) {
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
                        if unsafe { triggerbot::install(input, offsets.local_player_controller) } {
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
        if last_panorama_check.elapsed() >= Duration::from_secs(2) {
            last_panorama_check = Instant::now();
            let mut resolved = None;
            with_shared(|shared| {
                if shared.panorama.is_none() {
                    match PanoramaOffsets::resolve() {
                        Ok(offsets) => {
                            shared.panorama_offsets = Some(offsets);
                            shared.panorama = Some(Panorama::new(offsets));
                            resolved = Some(offsets);
                        }
                        Err(error) => {
                            if !shared.panorama_warned {
                                shared.panorama_warned = true;
                                logging::debug(format!(
                                    "panorama: waiting for signatures: {error}"
                                ));
                            }
                        }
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

        let mut hooked = false;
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
                hooked = shared.hooked;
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

        if last_status_log.elapsed() >= Duration::from_secs(10) {
            logging::debug(format!(
                "runtime mode: {}",
                if hooked {
                    "game thread"
                } else {
                    "polling thread"
                }
            ));
            last_status_log = Instant::now();
        }

        if !sleep(tick) {
            shutdown("runtime stopped");
            return;
        }
    }
}
