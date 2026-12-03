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
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::build::CLIENT_MODULE;
use crate::config::TriggerbotSettings;
use crate::cs2::input::InputOffsets;
use crate::logging;
use crate::cs2::{patterns, schema::AimOffsets};
use crate::features::aimbot::angles_to_fov;
use crate::game::{add, Game, Snapshot, Vec2, Vec3};
use crate::pattern::{self, Resolved};
use crate::platform;

/// `CUserCmd::m_nButtons`.
const BUTTONS: usize = 0x60;
/// `CUserCmd::m_nButtonsChanged`.
const BUTTONS_CHANGED: usize = 0x68;
/// `IN_ATTACK`.
const IN_ATTACK: u64 = 1;
/// Fallback vtable slot for `CCSGOInput::CreateMove` on the current build.
const CREATE_MOVE_INDEX: usize = 6;
/// Skeleton index of the head bone (same table as deadlocked).
const HEAD_BONE: u8 = 7;

type CreateMove = unsafe extern "C" fn(*mut c_void, i32, bool) -> bool;
type GetCurrentSequence = unsafe extern "C" fn(usize) -> i32;
type GetCUserCmd = unsafe extern "C" fn(usize, i32) -> usize;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static GET_CURRENT_SEQUENCE: AtomicUsize = AtomicUsize::new(0);
static GET_CUSER_CMD: AtomicUsize = AtomicUsize::new(0);
static CONTROLLER_GLOBAL: AtomicUsize = AtomicUsize::new(0);
static FIRE: AtomicBool = AtomicBool::new(false);
static INSTALLED: AtomicBool = AtomicBool::new(false);

/// Per-tick triggerbot state, mirroring deadlocked's `Triggerbot`.
#[derive(Clone, Debug)]
pub struct TriggerbotState {
    shot_start: Option<Instant>,
    shot_end: Option<Instant>,
    target: Option<usize>,
    mouse_down: bool,
    shot_duration: Duration,
}

impl Default for TriggerbotState {
    fn default() -> Self {
        Self {
            shot_start: None,
            shot_end: None,
            target: None,
            mouse_down: false,
            shot_duration: Duration::ZERO,
        }
    }
}

impl TriggerbotState {
    pub fn reset(&mut self) {
        self.shot_start = None;
        self.shot_end = None;
        self.target = None;
        self.mouse_down = false;
        self.shot_duration = Duration::ZERO;
    }

    /// True while the hook should keep `IN_ATTACK` down.
    pub fn is_firing(&self) -> bool {
        self.mouse_down
    }
}

/// Publishes whether the next `CreateMove` should hold `IN_ATTACK`.
pub fn set_fire(fire: bool) {
    FIRE.store(fire, Ordering::SeqCst);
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
    GET_CURRENT_SEQUENCE.store(get_sequence, Ordering::SeqCst);
    GET_CUSER_CMD.store(get_cmd, Ordering::SeqCst);
    CONTROLLER_GLOBAL.store(controller_global, Ordering::SeqCst);
    INSTALLED.store(true, Ordering::SeqCst);
    true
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

unsafe extern "C" fn create_move_hook(this: *mut c_void, slot: i32, active: bool) -> bool {
    let original = ORIGINAL.load(Ordering::SeqCst);
    if original == 0 {
        return false;
    }
    let original: CreateMove = std::mem::transmute(original);
    let result = original(this, slot, active);

    // Set IN_ATTACK *after* the original CreateMove: the original rebuilds the
    // command from the input state and would otherwise overwrite our bits.
    if FIRE.load(Ordering::SeqCst) {
        set_attack_button();
    }
    result
}

/// Sets `IN_ATTACK` on the command that the original `CreateMove` is about to
/// copy into the base command. Every step is checked because the command ring
/// can be transiently empty during a level load.
unsafe fn set_attack_button() {
    let controller_global = CONTROLLER_GLOBAL.load(Ordering::SeqCst);
    let get_sequence = GET_CURRENT_SEQUENCE.load(Ordering::SeqCst);
    let get_cmd = GET_CUSER_CMD.load(Ordering::SeqCst);
    if controller_global == 0 || get_sequence == 0 || get_cmd == 0 {
        return;
    }

    let Some(controller) = platform::read_ptr(controller_global) else {
        logging::debug("triggerbot hook: controller ptr unreadable");
        return;
    };
    let get_sequence: GetCurrentSequence = std::mem::transmute(get_sequence);
    let sequence = get_sequence(controller);
    if sequence < 0 {
        logging::debug(format!("triggerbot hook: sequence={} (<0)", sequence));
        return;
    }

    let get_cmd: GetCUserCmd = std::mem::transmute(get_cmd);
    let command = get_cmd(controller, sequence);
    if command == 0 {
        logging::debug(format!("triggerbot hook: command=0 for seq={}", sequence));
        return;
    }

    for offset in [BUTTONS, BUTTONS_CHANGED] {
        let Some(address) = command.checked_add(offset) else {
            continue;
        };
        if let Some(buttons) = platform::read::<u64>(address) {
            let new_buttons = buttons | IN_ATTACK;
            let ok = platform::write::<u64>(address, new_buttons);
            if logging::enabled(logging::Level::Debug) {
                logging::debug(format!(
                    "triggerbot hook: seq={} cmd={:#x} off={:#x} before={:#x} after={:#x} write_ok={}",
                    sequence, command, offset, buttons, new_buttons, ok
                ));
            }
        } else {
            logging::debug(format!(
                "triggerbot hook: cannot read buttons at cmd={:#x}+{:#x}",
                command, offset
            ));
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
        if state
            .shot_start
            .is_some_and(|shot_start| now >= shot_start)
        {
            state.mouse_down = true;
            state.shot_start = None;
            state.shot_end = Some(now + state.shot_duration);
            logging::info("triggerbot: firing (IN_ATTACK down)");
        }
        if state.shot_end.is_some_and(|shot_end| now >= shot_end) {
            state.mouse_down = false;
            state.shot_end = None;
        }
        let shot_in_progress = state.shot_start.is_some() || state.shot_end.is_some();

        let Some(aim) = self.offsets.aim.as_ref().filter(|aim| aim.is_ready()) else {
            logging::debug("triggerbot: aim offsets missing/not ready");
            state.reset();
            return false;
        };
        let Some(local_pawn) = world.local_pawn else {
            state.reset();
            return false;
        };
        let Some(local_team) = world.local_team else {
            state.reset();
            return false;
        };

        if !self.trigger_checks(settings, local_pawn, local_team, aim) {
            logging::debug("triggerbot: trigger_checks failed");
            state.reset();
            return false;
        }

        let Some(target) = self.crosshair_target(local_pawn, aim) else {
            logging::debug("triggerbot: no crosshair target");
            state.reset();
            return false;
        };
        if !self.trigger_target_valid(settings, target, local_team, aim) {
            logging::debug(format!("triggerbot: target {:x} invalid", target));
            state.reset();
            return false;
        }
        if settings.head_only && !self.crosshair_on_head(local_pawn, target, world, aim) {
            logging::debug("triggerbot: not on head");
            state.reset();
            return false;
        }

        if state.target.is_some_and(|previous| previous != target) {
            state.reset();
        }
        state.target = Some(target);

        if shot_in_progress {
            return state.mouse_down;
        }

        state.shot_duration = Duration::from_millis(settings.shot_duration_ms);
        state.shot_start = Some(now + sample_delay(settings.delay_min_ms, settings.delay_max_ms));
        logging::info(format!("triggerbot: scheduled shot on target {:x}", target));
        false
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
            .map(crate::game::aimbot::WeaponClass::from_index)
            .unwrap_or(crate::game::aimbot::WeaponClass::Other);

        if settings.scope_check
            && weapon_class == crate::game::aimbot::WeaponClass::Sniper
            && aim.is_scoped > 0
        {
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
        let handle =
            platform::read::<u32>(add(weapon_services, self.offsets.active_weapon)?)?;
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
        if !(1..=100).contains(&health) || life != 0 || !(2..=3).contains(&team) {
            return false;
        }
        settings.target_friendlies || team != local_team
    }

    unsafe fn crosshair_on_head(
        &self,
        local_pawn: usize,
        target: usize,
        world: &Snapshot,
        aim: &AimOffsets,
    ) -> bool {
        let Some(eye) = self.eye_position(local_pawn, world, aim) else {
            return false;
        };
        let Some(head) = self.bone_position(target, HEAD_BONE, aim) else {
            return false;
        };
        let Some(view_angles) = self.read_field::<Vec2>(local_pawn, aim.view_angles) else {
            return false;
        };
        let target_angle = self.angle_to_target(eye, head, Vec2::ZERO);
        let fov = angles_to_fov(view_angles, target_angle);
        let distance = eye.distance(head);
        if !distance.is_finite() || distance <= 1.0 {
            return false;
        }
        let head_radius_fov = 3.5 / distance * 100.0;
        fov <= head_radius_fov
    }

    unsafe fn trigger_visible(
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
        let point = self
            .bone_position(target, HEAD_BONE, aim)
            .or_else(|| world.players.iter().find(|p| p.entity == target).and_then(|p| p.position));
        let Some(point) = point else {
            return false;
        };
        let from = glam::Vec3::new(eye.x, eye.y, eye.z);
        let to = glam::Vec3::new(point.x, point.y, point.z);
        bvh.has_line_of_sight(from, to)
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
            ..TriggerbotState::default()
        };
        state.reset();
        assert!(!state.is_firing());
        assert!(state.shot_start.is_none());
        assert!(state.shot_end.is_none());
        assert!(state.target.is_none());
    }
}
