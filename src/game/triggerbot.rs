//! Internal triggerbot and the `CreateMove` firing hook.
//!
//! Deadlocked presses a physical mouse button through evdev. An in-process
//! cheat cannot do that, so this port sets `IN_ATTACK` on the current
//! `CUserCmd` instead. `CCSGOInput::CreateMove` copies `CUserCmd::m_nButtons`
//! (`+0x60`) and the changed mask (`+0x68`) into the base command before the
//! game consumes them, so the button is written before the original runs.
//!
//! The hook is installed in place on the `CCSGOInput` vtable (index 6 on the
//! current Linux build, found again through a signature). The triggerbot state
//! machine runs on the normal tick and publishes a single atomic "hold fire"
//! flag; the hook only reads that flag, so it never takes the `SHARED` mutex.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::build::CLIENT_MODULE;
use crate::config::{TriggerbotAfterShotMode, TriggerbotHeadMode, TriggerbotSettings};
use crate::cs2::input::InputOffsets;
use crate::cs2::{patterns, schema::AimOffsets};
use crate::features::aimbot::{angle_delta, angles_to_fov, vec2_clamp};
use crate::game::aimbot::WeaponClass;
use crate::game::{add, Game, Snapshot, Vec2, Vec3, MAX_HEALTH};
use crate::pattern::{self, Resolved};
use crate::platform;

/// `CUserCmd::m_nButtons`.
const BUTTONS: usize = 0x60;
/// `CUserCmd::m_nButtonsChanged`.
const BUTTONS_CHANGED: usize = 0x68;
/// `IN_ATTACK`.
const IN_ATTACK: u64 = 1;
/// `IN_JUMP`.
const IN_JUMP: u64 = 1 << 1;
/// Fallback vtable slot for `CCSGOInput::CreateMove` on the current build.
const CREATE_MOVE_INDEX: usize = 6;
/// Skeleton index of the head bone (same table as deadlocked).
const HEAD_BONE: u8 = 7;
/// Angular window, in degrees, in which the head counts as realistically
/// reachable for the `smart` mode. Beyond it the body is accepted instead.
const SMART_HEAD_WINDOW: f32 = 1.5;
/// Punch magnitude, in degrees, at or below which the recoil is considered to
/// have settled for the `smart` after-shot mode.
const RECOIL_RESET_EPSILON: f32 = 0.02;
/// Safety cap so `smart` never blocks forever when the punch read is stale or
/// the weapon exposes no recoil at all.
const RECOIL_RESET_TIMEOUT: Duration = Duration::from_millis(1_000);

type CreateMove = unsafe extern "C" fn(*mut c_void, i32, bool) -> bool;
type GetCurrentSequence = unsafe extern "C" fn(usize) -> i32;
type GetCUserCmd = unsafe extern "C" fn(usize, i32) -> usize;

/// Gate that blocks the next shot after a fired one. Kept separate from the
/// per-shot fields so losing the target (which calls `reset_shot`) does not
/// restart the recoil recovery from scratch.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum AfterShotGate {
    /// No wait: the next shot may start immediately.
    #[default]
    Ready,
    /// `constant` mode: blocked until this instant.
    Until(Instant),
    /// `smart` mode: blocked until the recoil punch settles. `seen` becomes
    /// true once the punch is observed rising, so a stale zero read right after
    /// the shot does not immediately unblock firing. `fired_at` bounds the wait.
    Recoil { fired_at: Instant, seen: bool },
}

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// Vtable slot that `install` patched, kept so `uninstall` can restore it.
static ENTRY: AtomicUsize = AtomicUsize::new(0);
static GET_CURRENT_SEQUENCE: AtomicUsize = AtomicUsize::new(0);
static GET_CUSER_CMD: AtomicUsize = AtomicUsize::new(0);
static CONTROLLER_GLOBAL: AtomicUsize = AtomicUsize::new(0);
static FIRE: AtomicBool = AtomicBool::new(false);
static JUMP: AtomicBool = AtomicBool::new(false);
/// Alternates between press and release so the jump is re-triggered every
/// other command instead of being held down.
static JUMP_PRESS: AtomicBool = AtomicBool::new(false);
static INSTALLED: AtomicBool = AtomicBool::new(false);
/// `CCSGOInput` instance and the byte offset of its `m_angViewAngles`.
static INPUT_INSTANCE: AtomicUsize = AtomicUsize::new(0);
static INPUT_VIEW_OFFSET: AtomicUsize = AtomicUsize::new(0);
/// The angle RCS last computed, re-applied to the input immediately before the
/// original `CreateMove` so the command is rebuilt from the compensated angle
/// instead of the engine's reset value.
static RCS_ANGLES_X: AtomicU32 = AtomicU32::new(0);
static RCS_ANGLES_Y: AtomicU32 = AtomicU32::new(0);
static RCS_ANGLES_VALID: AtomicBool = AtomicBool::new(false);

/// Per-tick triggerbot state, mirroring deadlocked's `Triggerbot`.
#[derive(Clone, Debug)]
pub struct TriggerbotState {
    shot_start: Option<Instant>,
    shot_end: Option<Instant>,
    target: Option<usize>,
    mouse_down: bool,
    shot_duration: Duration,
    /// Entity whose visibility is currently being tracked. This can outlive the
    /// crosshair target: the delay is measured from the moment the enemy became
    /// visible, not from the moment the crosshair landed on them.
    visible_target: Option<usize>,
    /// When `visible_target` first became visible. Cleared while occluded, so a
    /// fresh peek restarts the delay.
    visible_since: Option<Instant>,
    /// Whether the first shot of the current visibility window already used the
    /// visibility onset as its delay origin. Later shots fall back to a fresh
    /// delay so a visible target is not sprayed continuously.
    reaction_delay_consumed: bool,
    /// After-shot gate (see [`AfterShotGate`]).
    after_shot: AfterShotGate,
}

impl Default for TriggerbotState {
    fn default() -> Self {
        Self {
            shot_start: None,
            shot_end: None,
            target: None,
            mouse_down: false,
            shot_duration: Duration::ZERO,
            visible_target: None,
            visible_since: None,
            reaction_delay_consumed: false,
            after_shot: AfterShotGate::Ready,
        }
    }
}

impl TriggerbotState {
    pub fn reset(&mut self) {
        self.reset_shot();
        self.clear_visibility();
        self.after_shot = AfterShotGate::Ready;
    }

    /// Clears the firing state but keeps the visibility tracking, so the delay
    /// still reflects how long the enemy has been visible after the crosshair
    /// briefly leaves them.
    pub(crate) fn reset_shot(&mut self) {
        self.shot_start = None;
        self.shot_end = None;
        self.target = None;
        self.mouse_down = false;
        self.shot_duration = Duration::ZERO;
        self.reaction_delay_consumed = false;
    }

    /// Drops the visibility tracking entirely (feature disabled, menu open, or
    /// there is no local pawn to check line of sight from).
    pub fn clear_visibility(&mut self) {
        self.visible_target = None;
        self.visible_since = None;
        self.reaction_delay_consumed = false;
    }

    /// True while the hook should keep `IN_ATTACK` down.
    pub fn is_firing(&self) -> bool {
        self.mouse_down
    }

    /// Arms the after-shot gate when a shot is fired. `fired_at` is when
    /// `IN_ATTACK` went down and `shot_end` is when it will be released.
    fn begin_after_shot(
        &mut self,
        settings: &TriggerbotSettings,
        fired_at: Instant,
        shot_end: Instant,
    ) {
        self.after_shot = match settings.after_shot_mode {
            TriggerbotAfterShotMode::Off => AfterShotGate::Ready,
            TriggerbotAfterShotMode::Constant => {
                AfterShotGate::Until(shot_end + Duration::from_millis(settings.after_shot_delay_ms))
            }
            TriggerbotAfterShotMode::Smart => AfterShotGate::Recoil {
                fired_at,
                seen: false,
            },
        };
    }

    /// Returns whether the after-shot gate permits starting a new shot, and
    /// advances the gate as timers expire and the recoil settles.
    fn after_shot_ready(&mut self, now: Instant, punch: f32) -> bool {
        match self.after_shot {
            AfterShotGate::Ready => true,
            AfterShotGate::Until(until) => {
                if now >= until {
                    self.after_shot = AfterShotGate::Ready;
                    true
                } else {
                    false
                }
            }
            AfterShotGate::Recoil { fired_at, seen } => {
                // Require the punch to rise first: the cache can briefly read
                // zero right after the shot, and that must not open the gate.
                let seen = seen || punch > RECOIL_RESET_EPSILON;
                let settled = seen && punch <= RECOIL_RESET_EPSILON;
                let timed_out = now.saturating_duration_since(fired_at) >= RECOIL_RESET_TIMEOUT;
                if settled || timed_out {
                    self.after_shot = AfterShotGate::Ready;
                    true
                } else {
                    self.after_shot = AfterShotGate::Recoil { fired_at, seen };
                    false
                }
            }
        }
    }

    /// Holds `IN_ATTACK` for one shot and arms the after-shot gate.
    fn start_shot(&mut self, settings: &TriggerbotSettings, now: Instant) {
        self.shot_duration = Duration::from_millis(settings.shot_duration_ms);
        self.mouse_down = true;
        self.shot_start = None;
        let shot_end = now + self.shot_duration;
        self.shot_end = Some(shot_end);
        self.begin_after_shot(settings, now, shot_end);
    }
}

/// Publishes whether the next `CreateMove` should hold `IN_ATTACK`.
pub fn set_fire(fire: bool) {
    FIRE.store(fire, Ordering::SeqCst);
}

/// Publishes whether the next `CreateMove` should spam `IN_JUMP`.
pub fn set_jump(jump: bool) {
    JUMP.store(jump, Ordering::SeqCst);
    if !jump {
        JUMP_PRESS.store(false, Ordering::SeqCst);
    }
}

/// Installs the `CCSGOInput::CreateMove` hook.
///
/// Returns false when the client module, the helper signatures, or the vtable
/// cannot be read. The runtime retries, so a missing signature at startup (for
/// example while the menu is still loading) is not fatal.
pub unsafe fn install(input: InputOffsets, controller_global: usize) -> bool {
    if INSTALLED.load(Ordering::SeqCst) {
        return true;
    }

    let Some(module) = platform::find_module(CLIENT_MODULE) else {
        return false;
    };
    let get_sequence = match pattern::resolve(&module, &patterns::GET_CURRENT_SEQUENCE) {
        Ok(Resolved::Address(address)) if address != 0 => address,
        _ => return false,
    };
    let get_cmd = match pattern::resolve(&module, &patterns::GET_CUSER_CMD) {
        Ok(Resolved::Address(address)) if address != 0 => address,
        _ => return false,
    };
    let create_move = match pattern::resolve(&module, &patterns::CCSGO_INPUT_CREATE_MOVE) {
        Ok(Resolved::Address(address)) if address != 0 => address,
        _ => 0,
    };

    let Some(vtable) = platform::read::<usize>(input.instance) else {
        return false;
    };
    if vtable == 0 {
        return false;
    }
    let index = if create_move != 0 {
        vtable_index(vtable, create_move).unwrap_or(CREATE_MOVE_INDEX)
    } else {
        CREATE_MOVE_INDEX
    };

    let Some(entry) = vtable.checked_add(index * std::mem::size_of::<usize>()) else {
        return false;
    };
    let Some(original) = platform::read::<usize>(entry) else {
        return false;
    };
    if original == 0 {
        return false;
    }

    let replacement = create_move_hook as *const () as usize;
    if original == replacement {
        // Another call already patched this table; the original pointer and
        // helper addresses are still in the atomics from that install.
        ENTRY.store(entry, Ordering::SeqCst);
        INSTALLED.store(true, Ordering::SeqCst);
        return true;
    }
    if !platform::protect(
        entry,
        std::mem::size_of::<usize>(),
        platform::Protection::ReadWrite,
    ) {
        return false;
    }
    std::ptr::write(entry as *mut usize, replacement);
    let _ = platform::protect(
        entry,
        std::mem::size_of::<usize>(),
        platform::Protection::ReadOnly,
    );

    ORIGINAL.store(original, Ordering::SeqCst);
    ENTRY.store(entry, Ordering::SeqCst);
    GET_CURRENT_SEQUENCE.store(get_sequence, Ordering::SeqCst);
    GET_CUSER_CMD.store(get_cmd, Ordering::SeqCst);
    CONTROLLER_GLOBAL.store(controller_global, Ordering::SeqCst);
    INPUT_INSTANCE.store(input.instance, Ordering::SeqCst);
    INPUT_VIEW_OFFSET.store(input.view_angles.max(0) as usize, Ordering::SeqCst);
    INSTALLED.store(true, Ordering::SeqCst);
    true
}

/// Restores the `CreateMove` vtable slot. `ORIGINAL` is left intact because a
/// hook that is already running still calls through it.
pub fn uninstall() {
    if !INSTALLED.swap(false, Ordering::SeqCst) {
        return;
    }
    FIRE.store(false, Ordering::SeqCst);
    JUMP.store(false, Ordering::SeqCst);
    JUMP_PRESS.store(false, Ordering::SeqCst);
    let entry = ENTRY.swap(0, Ordering::SeqCst);
    let original = ORIGINAL.load(Ordering::SeqCst);
    if entry == 0 || original == 0 {
        return;
    }
    if !unsafe {
        platform::protect(
            entry,
            std::mem::size_of::<usize>(),
            platform::Protection::ReadWrite,
        )
    } {
        return;
    }
    unsafe { std::ptr::write(entry as *mut usize, original) };
    let _ = unsafe {
        platform::protect(
            entry,
            std::mem::size_of::<usize>(),
            platform::Protection::ReadOnly,
        )
    };
    crate::logging::info(format!("triggerbot: restored CreateMove entry {entry:#x}"));
}

fn vtable_index(vtable: usize, function: usize) -> Option<usize> {
    let ranges = platform::readable_ranges();
    for index in 0..256 {
        let address = vtable.checked_add(index * std::mem::size_of::<usize>())?;
        if !platform::contains_readable(&ranges, address, std::mem::size_of::<usize>()) {
            break;
        }
        if unsafe { platform::read::<usize>(address) } == Some(function) {
            return Some(index);
        }
    }
    None
}

/// Publishes the compensated view angle the next `CreateMove` should keep.
pub(crate) fn publish_rcs_angles(angles: Vec2) {
    if !angles.x.is_finite() || !angles.y.is_finite() {
        return;
    }
    RCS_ANGLES_X.store(angles.x.to_bits(), Ordering::SeqCst);
    RCS_ANGLES_Y.store(angles.y.to_bits(), Ordering::SeqCst);
    RCS_ANGLES_VALID.store(true, Ordering::SeqCst);
}

/// Drops the pending angle so a stale write is not re-applied after RCS stops.
pub(crate) fn clear_rcs_angles() {
    RCS_ANGLES_VALID.store(false, Ordering::SeqCst);
}

fn pending_rcs_angles() -> Option<Vec2> {
    if !RCS_ANGLES_VALID.load(Ordering::SeqCst) {
        return None;
    }
    let angles = Vec2 {
        x: f32::from_bits(RCS_ANGLES_X.load(Ordering::SeqCst)),
        y: f32::from_bits(RCS_ANGLES_Y.load(Ordering::SeqCst)),
    };
    if !angles.x.is_finite() || !angles.y.is_finite() {
        return None;
    }
    Some(angles)
}

/// Writes the pending RCS angle into `CCSGOInput::m_angViewAngles`.
///
/// The render-time write is overwritten by the input processing that runs
/// before the next `CreateMove`, so the angle is restored right before the
/// original builds the command.
unsafe fn apply_input_angles() {
    let Some(angles) = pending_rcs_angles() else {
        return;
    };
    let instance = INPUT_INSTANCE.load(Ordering::SeqCst);
    let offset = INPUT_VIEW_OFFSET.load(Ordering::SeqCst);
    if instance == 0 || offset == 0 {
        return;
    }
    let Some(address) = instance.checked_add(offset) else {
        return;
    };
    if !platform::contains_readable(
        &platform::readable_ranges(),
        address,
        std::mem::size_of::<Vec2>(),
    ) {
        return;
    }
    std::ptr::write(address as *mut Vec2, angles);
}

unsafe extern "C" fn create_move_hook(this: *mut c_void, slot: i32, active: bool) -> bool {
    let _hook = crate::runtime::HookCall::new();
    let original = ORIGINAL.load(Ordering::SeqCst);
    if original == 0 {
        return false;
    }
    let original: CreateMove = std::mem::transmute(original);
    apply_input_angles();
    let result = original(this, slot, active);

    // Set the buttons *after* the original CreateMove: the original rebuilds
    // the command from the input state and would otherwise overwrite our bits.
    let mut press = 0;
    let mut release = 0;
    if FIRE.load(Ordering::SeqCst) {
        press |= IN_ATTACK;
    }
    if JUMP.load(Ordering::SeqCst) {
        // The physical space press is swallowed: drop IN_JUMP from the command
        // and inject our own alternating press instead, so the game only sees
        // the cheat's jump taps while the key is held.
        release |= IN_JUMP;
        if !JUMP_PRESS.fetch_xor(true, Ordering::SeqCst) {
            press |= IN_JUMP;
        }
    }
    if press != 0 || release != 0 {
        set_buttons(press, release);
    }
    result
}

/// Applies `(current & !release) | press` to the command that the original
/// `CreateMove` is about to copy into the base command. Every step is checked
/// because the command ring can be transiently empty during a level load.
unsafe fn set_buttons(press: u64, release: u64) {
    let controller_global = CONTROLLER_GLOBAL.load(Ordering::SeqCst);
    let get_sequence = GET_CURRENT_SEQUENCE.load(Ordering::SeqCst);
    let get_cmd = GET_CUSER_CMD.load(Ordering::SeqCst);
    if controller_global == 0 || get_sequence == 0 || get_cmd == 0 {
        return;
    }

    let Some(controller) = platform::read_ptr(controller_global) else {
        return;
    };
    let get_sequence: GetCurrentSequence = std::mem::transmute(get_sequence);
    let sequence = get_sequence(controller);
    if sequence < 0 {
        return;
    }

    let get_cmd: GetCUserCmd = std::mem::transmute(get_cmd);
    let command = get_cmd(controller, sequence);
    if command == 0 {
        return;
    }

    for offset in [BUTTONS, BUTTONS_CHANGED] {
        let Some(address) = command.checked_add(offset) else {
            continue;
        };
        if let Some(current) = platform::read::<u64>(address) {
            let new_buttons = (current & !release) | press;
            let _ = platform::write::<u64>(address, new_buttons);
        }
    }
}

impl Game<'_> {
    /// Runs the triggerbot state machine and returns whether `IN_ATTACK`
    /// should be held on the next command.
    pub unsafe fn triggerbot(
        &self,
        settings: &TriggerbotSettings,
        world: &Snapshot,
        state: &mut TriggerbotState,
    ) -> bool {
        if !self.game_thread {
            state.reset();
            return false;
        }

        let now = Instant::now();
        // Advance the previous shot before looking for a target, so a held
        // button is released even when the crosshair leaves the enemy.
        if state.shot_start.is_some_and(|shot_start| now >= shot_start) {
            state.start_shot(settings, now);
        }
        if state.shot_end.is_some_and(|shot_end| now >= shot_end) {
            state.mouse_down = false;
            state.shot_end = None;
        }

        let Some(aim) = self.offsets.aim.as_ref().filter(|aim| aim.is_ready()) else {
            state.reset_shot();
            return false;
        };
        let Some(local_pawn) = world.local_pawn else {
            state.reset_shot();
            return false;
        };
        let Some(local_team) = world.local_team else {
            state.reset_shot();
            return false;
        };

        if !self.trigger_checks(settings, local_pawn, local_team, aim) {
            state.reset_shot();
            return false;
        }

        // Advance the after-shot gate every tick, including while the shot is
        // still held, so `smart` can observe the recoil rise and settle even
        // when it recovers before `IN_ATTACK` is released.
        let after_shot_ready =
            state.after_shot_ready(now, self.aim_punch(local_pawn, aim).length());

        let Some(target) = self.crosshair_target(local_pawn, aim) else {
            state.reset_shot();
            return false;
        };
        if !self.trigger_target_valid(settings, target, local_team, aim) {
            state.reset_shot();
            return false;
        }
        if settings.micro_adjust {
            self.micro_adjust_to_head(settings, local_pawn, target, world, aim);
        }
        if !self.head_mode_allows(settings, local_pawn, target, world, aim) {
            state.reset_shot();
            return false;
        }

        if state.target.is_some_and(|previous| previous != target) {
            state.reset_shot();
        }
        state.target = Some(target);

        // The visibility tracker normally points at the crosshair target, but
        // keep this consistent if the state was reset between polls.
        if state.visible_target != Some(target) {
            state.visible_target = Some(target);
            state.visible_since = None;
            state.reaction_delay_consumed = false;
        }

        // The enemy is under the crosshair but occluded: the delay has not
        // started yet, so cancel any pending shot and wait for them to peek.
        let Some(visible_since) = state.visible_since else {
            state.shot_start = None;
            state.shot_end = None;
            state.mouse_down = false;
            return false;
        };

        if state.shot_start.is_none() && state.shot_end.is_none() {
            // Wait out the after-shot window before scheduling the next shot.
            // `smart` keeps returning false here until the punch settles.
            if !after_shot_ready {
                return false;
            }
            state.shot_duration = Duration::from_millis(settings.shot_duration_ms);
            // The first shot of this visibility window is measured from the
            // moment the enemy became visible, so it can fire immediately if
            // the delay already elapsed while the crosshair was elsewhere.
            // Later shots use a fresh delay so a visible target is not sprayed.
            let origin = if state.reaction_delay_consumed {
                now
            } else {
                visible_since
            };
            let fire_at = origin + sample_delay(settings.delay_min_ms, settings.delay_max_ms);
            state.reaction_delay_consumed = true;
            if now >= fire_at {
                state.start_shot(settings, now);
            } else {
                state.shot_start = Some(fire_at);
            }
        }

        state.mouse_down
    }

    /// Samples target visibility on every tick, including the polling tick.
    ///
    /// The delay is measured from the moment the enemy became visible, so the
    /// check cannot only run when the crosshair is already on them. This keeps
    /// tracking the last target while the crosshair moves off and resumes the
    /// same timestamp when it returns.
    pub unsafe fn triggerbot_visibility(
        &self,
        settings: &TriggerbotSettings,
        world: &Snapshot,
        state: &mut TriggerbotState,
    ) {
        let now = Instant::now();
        let Some(aim) = self.offsets.aim.as_ref().filter(|aim| aim.is_ready()) else {
            state.clear_visibility();
            return;
        };
        let Some(local_pawn) = world.local_pawn else {
            state.clear_visibility();
            return;
        };
        let Some(local_team) = world.local_team else {
            state.clear_visibility();
            return;
        };

        if let Some(entity) = state.visible_target {
            if self.trigger_target_valid(settings, entity, local_team, aim) {
                if self.trigger_target_visible(local_pawn, entity, world, aim) {
                    if state.visible_since.is_none() {
                        state.visible_since = Some(now);
                        state.reaction_delay_consumed = false;
                    }
                } else {
                    state.visible_since = None;
                }
            } else {
                state.visible_target = None;
                state.visible_since = None;
                state.reaction_delay_consumed = false;
            }
        }

        let Some(target) = self.crosshair_target(local_pawn, aim) else {
            return;
        };
        if !self.trigger_target_valid(settings, target, local_team, aim) {
            return;
        }
        if state.visible_target != Some(target) {
            state.visible_target = Some(target);
            state.visible_since = self
                .trigger_target_visible(local_pawn, target, world, aim)
                .then_some(now);
            state.reaction_delay_consumed = false;
        }
    }

    /// Checks whether line of sight to the target's skeleton is clear. Uses the
    /// map BVH when available and falls back to the game's spotted flag.
    unsafe fn trigger_target_visible(
        &self,
        local_pawn: usize,
        target: usize,
        world: &Snapshot,
        aim: &AimOffsets,
    ) -> bool {
        let Some(bvh) = self.collision_bvh.as_deref() else {
            return self.is_spotted(target, aim);
        };
        let Some(eye) = self.eye_position(local_pawn, world, aim) else {
            return self.is_spotted(target, aim);
        };
        let from = glam::Vec3::new(eye.x, eye.y, eye.z);

        // Head, neck and chest: any one of them is enough to call the enemy
        // visible, so a body peek is not delayed until the head clears cover.
        let mut resolved = false;
        for bone in [HEAD_BONE, 6, 5] {
            let Some(position) = self.bone_position(target, bone, aim) else {
                continue;
            };
            resolved = true;
            let to = glam::Vec3::new(position.x, position.y, position.z);
            if bvh.has_line_of_sight(from, to) {
                return true;
            }
        }

        if resolved {
            false
        } else {
            self.is_spotted(target, aim)
        }
    }

    unsafe fn trigger_checks(
        &self,
        settings: &TriggerbotSettings,
        local_pawn: usize,
        _local_team: u8,
        aim: &AimOffsets,
    ) -> bool {
        if settings.flash_check && aim.flash_duration > 0 {
            let flashed = self
                .read_field::<f32>(local_pawn, aim.flash_duration)
                .unwrap_or(0.0);
            if flashed.is_finite() && flashed > 0.2 && flashed < 10.0 {
                return false;
            }
        }

        let weapon_class = self
            .weapon_item_index(local_pawn, aim)
            .map(WeaponClass::from_index)
            .unwrap_or(WeaponClass::Unknown);

        if settings.scope_check && weapon_class == WeaponClass::Sniper && aim.is_scoped > 0 {
            let scoped = self
                .read_field::<u8>(local_pawn, aim.is_scoped)
                .unwrap_or(0);
            if scoped == 0 {
                return false;
            }
        }

        if settings.velocity_check && aim.velocity > 0 {
            let velocity = self
                .read_field::<Vec3>(local_pawn, aim.velocity)
                .unwrap_or_default();
            if velocity.length() > settings.velocity_threshold {
                return false;
            }
        }

        if aim.clip1 > 0 {
            if let Some(weapon) = self.active_weapon(local_pawn) {
                let clip = self.read_field::<i32>(weapon, aim.clip1).unwrap_or(1);
                if clip <= 0 {
                    return false;
                }
            }
        }

        true
    }

    unsafe fn active_weapon(&self, pawn: usize) -> Option<usize> {
        let weapon_services = platform::read_ptr(add(pawn, self.offsets.weapon_services)?)?;
        let handle = platform::read::<u32>(add(weapon_services, self.offsets.active_weapon)?)?;
        self.entity_from_handle(handle)
    }

    unsafe fn crosshair_target(&self, local_pawn: usize, aim: &AimOffsets) -> Option<usize> {
        if aim.crosshair_entity <= 0 {
            return None;
        }
        let index = self.read_field::<i32>(local_pawn, aim.crosshair_entity)?;
        if index <= 0 {
            return None;
        }
        // `m_iIDEntIndex` is an entity index, not a handle: resolve it through
        // the entity chunks directly instead of the handle validation path.
        self.entity_from_index(index)
    }

    unsafe fn entity_from_index(&self, index: i32) -> Option<usize> {
        if index <= 0 {
            return None;
        }
        let index = index as usize;
        let chunk_index = index / crate::cs2::IDENTITIES_PER_CHUNK;
        if chunk_index >= crate::cs2::ENTITY_CHUNKS {
            return None;
        }
        let list = self.entity_list()?;
        let readable = platform::readable_ranges();
        if !platform::contains_readable(
            &readable,
            list,
            crate::cs2::ENTITY_CHUNKS * std::mem::size_of::<usize>(),
        ) {
            return None;
        }
        let chunk = platform::read::<usize>(list + chunk_index * std::mem::size_of::<usize>())?;
        if !platform::contains_readable(
            &readable,
            chunk,
            crate::cs2::IDENTITIES_PER_CHUNK * crate::cs2::ENTITY_IDENTITY_SIZE,
        ) {
            return None;
        }
        let identity =
            chunk + (index % crate::cs2::IDENTITIES_PER_CHUNK) * crate::cs2::ENTITY_IDENTITY_SIZE;
        let entity = platform::read_ptr(identity + crate::cs2::IDENTITY_ENTITY)?;
        if !platform::contains_readable(&readable, entity, 1) {
            return None;
        }
        Some(entity)
    }

    unsafe fn trigger_target_valid(
        &self,
        settings: &TriggerbotSettings,
        target: usize,
        local_team: u8,
        _aim: &AimOffsets,
    ) -> bool {
        let Some(health) = self.read_field::<i32>(target, self.offsets.health) else {
            return false;
        };
        let Some(team) = self.read_field::<u8>(target, self.offsets.team) else {
            return false;
        };
        let Some(life) = self.read_field::<u8>(target, self.offsets.life_state) else {
            return false;
        };
        if !(1..=MAX_HEALTH).contains(&health) || life != 0 || !(2..=3).contains(&team) {
            return false;
        }
        settings.target_friendlies || team != local_team
    }

    /// Angle to the head, the current FOV distance to it and the distance
    /// between the eye and the head.
    unsafe fn head_aim(
        &self,
        local_pawn: usize,
        target: usize,
        world: &Snapshot,
        aim: &AimOffsets,
    ) -> Option<(Vec2, f32, f32)> {
        let eye = self.eye_position(local_pawn, world, aim)?;
        let head = self.bone_position(target, HEAD_BONE, aim)?;
        let view_angles = self.read_field::<Vec2>(local_pawn, aim.view_angles)?;
        let target_angle = self.angle_to_target(eye, head, Vec2::ZERO);
        let fov = angles_to_fov(view_angles, target_angle);
        let distance = eye.distance(head);
        if !distance.is_finite() || distance <= 1.0 {
            return None;
        }
        Some((target_angle, fov, distance))
    }

    unsafe fn crosshair_on_head(
        &self,
        local_pawn: usize,
        target: usize,
        world: &Snapshot,
        aim: &AimOffsets,
    ) -> bool {
        let Some((_, fov, distance)) = self.head_aim(local_pawn, target, world, aim) else {
            return false;
        };
        let head_radius_fov = 3.5 / distance * 100.0;
        fov <= head_radius_fov
    }

    /// Line of sight to the head specifically. The generic visibility check
    /// accepts any of head/neck/chest, which is too loose for snapping the
    /// crosshair onto the head.
    unsafe fn head_visible(
        &self,
        local_pawn: usize,
        target: usize,
        world: &Snapshot,
        aim: &AimOffsets,
    ) -> bool {
        let Some(bvh) = self.collision_bvh.as_deref() else {
            return self.is_spotted(target, aim);
        };
        let Some(eye) = self.eye_position(local_pawn, world, aim) else {
            return false;
        };
        let Some(head) = self.bone_position(target, HEAD_BONE, aim) else {
            return false;
        };
        bvh.has_line_of_sight(
            glam::Vec3::new(eye.x, eye.y, eye.z),
            glam::Vec3::new(head.x, head.y, head.z),
        )
    }

    /// Snaps the view angles onto the head when the crosshair is only a few
    /// pixels away. The correction is limited by `micro_adjust_fov` and stepped
    /// over several ticks according to `micro_adjust_smooth`. Returns whether
    /// angles were written.
    unsafe fn micro_adjust_to_head(
        &self,
        settings: &TriggerbotSettings,
        local_pawn: usize,
        target: usize,
        world: &Snapshot,
        aim: &AimOffsets,
    ) -> bool {
        if !self.game_thread {
            return false;
        }
        let Some((target_angle, fov, _distance)) = self.head_aim(local_pawn, target, world, aim)
        else {
            return false;
        };
        if !(0.0..=settings.micro_adjust_fov).contains(&fov)
            || !self.head_visible(local_pawn, target, world, aim)
        {
            return false;
        }

        let smooth = (settings.micro_adjust_smooth + 1.0).clamp(1.0, 20.0);
        let next = if smooth <= 1.0 {
            target_angle
        } else {
            let Some(view_angles) = self.read_field::<Vec2>(local_pawn, aim.view_angles) else {
                return self.write_angles(local_pawn, aim, target_angle);
            };
            let delta = angle_delta(view_angles, target_angle);
            let mut next = view_angles + delta / smooth;
            vec2_clamp(&mut next);
            if !next.x.is_finite() || !next.y.is_finite() {
                return false;
            }
            next
        };
        self.write_angles(local_pawn, aim, next)
    }

    /// Whether the head mode permits firing on the target under the crosshair.
    /// `micro_adjust_to_head` runs first, so a successful adjustment makes the
    /// crosshair read as being on the head.
    unsafe fn head_mode_allows(
        &self,
        settings: &TriggerbotSettings,
        local_pawn: usize,
        target: usize,
        world: &Snapshot,
        aim: &AimOffsets,
    ) -> bool {
        match settings.head_mode {
            TriggerbotHeadMode::Off => true,
            TriggerbotHeadMode::On => self.crosshair_on_head(local_pawn, target, world, aim),
            TriggerbotHeadMode::Smart => {
                if self.crosshair_on_head(local_pawn, target, world, aim) {
                    return true;
                }
                // A body shot that finishes the target is always acceptable.
                if self.body_shot_lethal(local_pawn, target, aim) {
                    return true;
                }
                // Otherwise prefer waiting for the head when it is visible and
                // close enough to reach; fall back to the body when it is not.
                let Some((_, fov, distance)) = self.head_aim(local_pawn, target, world, aim) else {
                    return true;
                };
                let head_radius_fov = 3.5 / distance * 100.0;
                let reachable = self.head_visible(local_pawn, target, world, aim)
                    && fov <= head_radius_fov + SMART_HEAD_WINDOW;
                !reachable
            }
        }
    }

    /// Approximate whether one body shot with the current weapon kills the
    /// target. Values are conservative on purpose: `smart` only falls back to
    /// the body for shots that are very likely to finish the kill.
    unsafe fn body_shot_lethal(&self, local_pawn: usize, target: usize, aim: &AimOffsets) -> bool {
        let Some(health) = self.read_field::<i32>(target, self.offsets.health) else {
            return false;
        };
        if health <= 0 {
            return false;
        }
        let class = self
            .weapon_item_index(local_pawn, aim)
            .map(WeaponClass::from_index)
            .unwrap_or(WeaponClass::Unknown);
        let body_damage = match class {
            WeaponClass::Sniper => 100,
            WeaponClass::Rifle | WeaponClass::Heavy => 30,
            WeaponClass::Shotgun => 25,
            WeaponClass::Smg | WeaponClass::Pistol => 22,
            _ => 0,
        };
        health <= body_damage
    }
}

fn sample_delay(min_ms: u64, max_ms: u64) -> Duration {
    let min = min_ms.min(max_ms);
    let max = min_ms.max(max_ms);
    if max == min {
        return Duration::from_millis(min);
    }
    let span = max - min + 1;
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.subsec_nanos() as u64)
        .unwrap_or(0);
    // xorshift keeps the delay from being identical on every shot without
    // pulling in a random-number crate.
    let mut value = seed | 1;
    value ^= value << 13;
    value ^= value >> 7;
    value ^= value << 17;
    Duration::from_millis(min + value % span)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delay_stays_in_range() {
        for _ in 0..100 {
            let delay = sample_delay(100, 200);
            assert!(delay >= Duration::from_millis(100));
            assert!(delay <= Duration::from_millis(200));
        }
        assert_eq!(sample_delay(50, 50), Duration::from_millis(50));
        let reversed = sample_delay(200, 100);
        assert!(reversed >= Duration::from_millis(100));
        assert!(reversed <= Duration::from_millis(200));
    }

    #[test]
    fn state_reset_clears_fire() {
        let mut state = TriggerbotState {
            mouse_down: true,
            visible_target: Some(0x1000),
            visible_since: Some(Instant::now()),
            reaction_delay_consumed: true,
            ..TriggerbotState::default()
        };
        state.reset();
        assert!(!state.is_firing());
        assert!(state.shot_start.is_none());
        assert!(state.shot_end.is_none());
        assert!(state.target.is_none());
        assert!(state.visible_target.is_none());
        assert!(state.visible_since.is_none());
        assert!(!state.reaction_delay_consumed);
    }

    #[test]
    fn constant_after_shot_blocks_until_delay() {
        let settings = TriggerbotSettings {
            after_shot_mode: TriggerbotAfterShotMode::Constant,
            after_shot_delay_ms: 300,
            ..TriggerbotSettings::default()
        };
        let mut state = TriggerbotState::default();
        let now = Instant::now();
        let shot_end = now + Duration::from_millis(100);
        state.begin_after_shot(&settings, now, shot_end);
        assert!(!state.after_shot_ready(shot_end, 0.0));
        assert!(!state.after_shot_ready(shot_end + Duration::from_millis(200), 0.0));
        assert!(state.after_shot_ready(shot_end + Duration::from_millis(300), 0.0));
    }

    #[test]
    fn smart_after_shot_waits_for_recoil_to_settle() {
        let settings = TriggerbotSettings {
            after_shot_mode: TriggerbotAfterShotMode::Smart,
            ..TriggerbotSettings::default()
        };
        let mut state = TriggerbotState::default();
        let now = Instant::now();
        state.begin_after_shot(&settings, now, now);
        // A stale zero right after the shot must not open the gate.
        assert!(!state.after_shot_ready(now, 0.0));
        assert!(!state.after_shot_ready(now, 1.5));
        assert!(!state.after_shot_ready(now, 0.5));
        assert!(state.after_shot_ready(now, 0.0));
    }

    #[test]
    fn off_after_shot_never_blocks() {
        let mut state = TriggerbotState::default();
        let now = Instant::now();
        state.begin_after_shot(&TriggerbotSettings::default(), now, now);
        assert!(state.after_shot_ready(now, 0.0));
    }
}
