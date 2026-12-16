//! The single `CCSGOInput::CreateMove` hook.
//!
//! It owns every injected command bit and the command-angle reassert. Features
//! only publish an "hold fire" / "jump" flag and a desired view angle; this
//! module is the only place that patches the vtable or writes `CUserCmd`.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use crate::core::build::CLIENT_MODULE;
use crate::core::pattern::{self, Resolved};
use crate::core::platform;
use crate::cs2::input::InputOffsets;
use crate::cs2::patterns;

/// `CUserCmd::m_nButtons`.
const BUTTONS: usize = 0x60;
/// `CUserCmd::m_nButtonsChanged`.
const BUTTONS_CHANGED: usize = 0x68;
/// `CBaseUserCmdPB::m_flForwardMove`.
const BASE_CMD_FORWARD_MOVE: usize = 0x50;
/// `CBaseUserCmdPB::m_flSideMove`.
const BASE_CMD_SIDE_MOVE: usize = 0x54;
/// `CBasePB::m_nHasBits`.
const BASE_CMD_HAS_BITS: usize = 0x08;
/// `EBaseCmdBits::BASE_BITS_FORWARDMOVE`.
const BASE_BITS_FORWARDMOVE: u32 = 0x20;
/// `EBaseCmdBits::BASE_BITS_LEFTMOVE`.
const BASE_BITS_LEFTMOVE: u32 = 0x40;
/// `IN_ATTACK`.
const IN_ATTACK: u64 = 1;
/// `IN_JUMP`.
const IN_JUMP: u64 = 1 << 1;
/// Command movement field clamp (`cl_forwardspeed`/`cl_sidespeed` max).
const STRAFE_SPEED: f32 = 450.0;
/// Below this horizontal speed the strafe direction is meaningless.
const MIN_STRAFE_SPEED: f32 = 10.0;
/// Fallback vtable slot for `CCSGOInput::CreateMove` on the current build.
const CREATE_MOVE_INDEX: usize = 6;

type CreateMove = unsafe extern "C" fn(*mut c_void, i32, bool) -> bool;
type GetCurrentSequence = unsafe extern "C" fn(usize) -> i32;
type GetCUserCmd = unsafe extern "C" fn(usize, i32) -> usize;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static ENTRY: AtomicUsize = AtomicUsize::new(0);
static GET_CURRENT_SEQUENCE: AtomicUsize = AtomicUsize::new(0);
static GET_CUSER_CMD: AtomicUsize = AtomicUsize::new(0);
static CONTROLLER_GLOBAL: AtomicUsize = AtomicUsize::new(0);
static FIRE: AtomicBool = AtomicBool::new(false);
static JUMP: AtomicBool = AtomicBool::new(false);
/// Alternates between press and release so the jump is re-triggered every
/// other command instead of being held down.
static JUMP_PRESS: AtomicBool = AtomicBool::new(false);
static STRAFE_ACTIVE: AtomicBool = AtomicBool::new(false);
/// Horizontal velocity packed as two `f32` bit patterns (x low, y high).
static STRAFE_VELOCITY: AtomicU64 = AtomicU64::new(0);
static INSTALLED: AtomicBool = AtomicBool::new(false);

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

/// Publishes whether the next `CreateMove` should apply air strafing, together
/// with the current horizontal velocity it should strafe perpendicular to.
pub fn set_strafe(active: bool, velocity_x: f32, velocity_y: f32) {
    if active
        && velocity_x.is_finite()
        && velocity_y.is_finite()
        && velocity_x * velocity_x + velocity_y * velocity_y
            >= MIN_STRAFE_SPEED * MIN_STRAFE_SPEED
    {
        let packed = (velocity_x.to_bits() as u64) | ((velocity_y.to_bits() as u64) << 32);
        STRAFE_VELOCITY.store(packed, Ordering::Release);
        STRAFE_ACTIVE.store(true, Ordering::Release);
    } else {
        STRAFE_ACTIVE.store(false, Ordering::Release);
    }
}

/// Installs the `CCSGOInput::CreateMove` hook.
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
    super::angles::set_input_offsets(input.instance, input.view_angles);
    INSTALLED.store(true, Ordering::SeqCst);
    true
}

/// Restores the `CreateMove` vtable slot.
pub fn uninstall() {
    if !INSTALLED.swap(false, Ordering::SeqCst) {
        return;
    }
    FIRE.store(false, Ordering::SeqCst);
    JUMP.store(false, Ordering::SeqCst);
    JUMP_PRESS.store(false, Ordering::SeqCst);
    STRAFE_ACTIVE.store(false, Ordering::SeqCst);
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
    crate::core::logging::info(format!("control: restored CreateMove entry {entry:#x}"));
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
    let _hook = crate::runtime::HookCall::new();
    let original = ORIGINAL.load(Ordering::SeqCst);
    if original == 0 {
        return false;
    }
    let original: CreateMove = std::mem::transmute(original);
    super::angles::begin_input_angle();
    let result = original(this, slot, active);

    let mut press = 0;
    let mut release = 0;
    if FIRE.load(Ordering::SeqCst) {
        press |= IN_ATTACK;
    }
    if JUMP.load(Ordering::SeqCst) {
        release |= IN_JUMP;
        if !JUMP_PRESS.fetch_xor(true, Ordering::SeqCst) {
            press |= IN_JUMP;
        }
    }
    if press != 0 || release != 0 {
        set_buttons(press, release);
    }
    if STRAFE_ACTIVE.load(Ordering::Acquire) {
        apply_strafe();
    }
    super::angles::commit_input_angle();
    super::angles::apply_command_angles();
    result
}

/// Resolves the current `CUserCmd*`, or `0` when the ring is empty.
pub(crate) unsafe fn current_command() -> usize {
    let controller_global = CONTROLLER_GLOBAL.load(Ordering::SeqCst);
    let get_sequence = GET_CURRENT_SEQUENCE.load(Ordering::SeqCst);
    let get_cmd = GET_CUSER_CMD.load(Ordering::SeqCst);
    if controller_global == 0 || get_sequence == 0 || get_cmd == 0 {
        return 0;
    }

    let controller = match platform::read_ptr(controller_global) {
        Some(controller) => controller,
        None => return 0,
    };
    let get_sequence: GetCurrentSequence = std::mem::transmute(get_sequence);
    let sequence = get_sequence(controller);
    if sequence < 0 {
        return 0;
    }

    let get_cmd: GetCUserCmd = std::mem::transmute(get_cmd);
    get_cmd(controller, sequence)
}

/// Computes the movement fields that point perpendicular to the horizontal
/// velocity, expressed in the view frame. Returns `None` when the speed is too
/// low to define a direction.
///
/// Choosing the side whose direction is closest to the view forward makes the
/// trajectory track the crosshair: with a velocity left of the view it picks
/// the right-hand strafe and vice versa, alternating around the view heading.
fn strafe_move(velocity_x: f32, velocity_y: f32, view_yaw_deg: f32) -> Option<(f32, f32)> {
    let speed = (velocity_x * velocity_x + velocity_y * velocity_y).sqrt();
    if !speed.is_finite() || speed < MIN_STRAFE_SPEED || !view_yaw_deg.is_finite() {
        return None;
    }
    let yaw = view_yaw_deg.to_radians();
    let (sin_yaw, cos_yaw) = yaw.sin_cos();
    // Source view basis on the XY plane: forward = (cos, sin), left = (-sin, cos).
    // `flSideMove` is positive to the left (matching `IN_MOVELEFT`).
    let forward_x = cos_yaw;
    let forward_y = sin_yaw;
    let view_left_x = -sin_yaw;
    let view_left_y = cos_yaw;

    let left_x = -velocity_y / speed;
    let left_y = velocity_x / speed;
    let right_strafe_x = velocity_y / speed;
    let right_strafe_y = -velocity_x / speed;
    let dot_left = left_x * forward_x + left_y * forward_y;
    let dot_right = right_strafe_x * forward_x + right_strafe_y * forward_y;
    let (wish_x, wish_y) = if dot_left > dot_right {
        (left_x, left_y)
    } else {
        (right_strafe_x, right_strafe_y)
    };

    let forward = wish_x * forward_x + wish_y * forward_y;
    let side = wish_x * view_left_x + wish_y * view_left_y;
    Some((forward * STRAFE_SPEED, side * STRAFE_SPEED))
}

/// Writes the strafe wish direction into `CBaseUserCmdPB`.
unsafe fn apply_strafe() {
    let command = current_command();
    if command == 0 {
        return;
    }
    let Some(view) = super::angles::read_command_view() else {
        return;
    };
    let packed = STRAFE_VELOCITY.load(Ordering::Acquire);
    let velocity_x = f32::from_bits(packed as u32);
    let velocity_y = f32::from_bits((packed >> 32) as u32);
    let Some((forward, side)) = strafe_move(velocity_x, velocity_y, view.y) else {
        return;
    };

    let ranges = platform::readable_ranges();
    let Some(base_address) = command.checked_add(super::angles::CMD_BASE_CMD) else {
        return;
    };
    if !platform::contains_readable(&ranges, base_address, std::mem::size_of::<usize>()) {
        return;
    }
    let Some(base) = platform::read::<usize>(base_address) else {
        return;
    };
    if base == 0 {
        return;
    }
    let Some(forward_address) = base.checked_add(BASE_CMD_FORWARD_MOVE) else {
        return;
    };
    let Some(side_address) = base.checked_add(BASE_CMD_SIDE_MOVE) else {
        return;
    };
    if !platform::contains_readable(&ranges, forward_address, std::mem::size_of::<f32>())
        || !platform::contains_readable(&ranges, side_address, std::mem::size_of::<f32>())
    {
        return;
    }
    let _ = platform::write::<f32>(forward_address, forward);
    let _ = platform::write::<f32>(side_address, side);

    if let Some(bits_address) = base.checked_add(BASE_CMD_HAS_BITS) {
        if platform::contains_readable(&ranges, bits_address, std::mem::size_of::<u32>()) {
            if let Some(mut has_bits) = platform::read::<u32>(bits_address) {
                has_bits |= BASE_BITS_FORWARDMOVE | BASE_BITS_LEFTMOVE;
                let _ = platform::write::<u32>(bits_address, has_bits);
            }
        }
    }
}

/// Applies `(current & !release) | press` to the current command.
unsafe fn set_buttons(press: u64, release: u64) {
    let command = current_command();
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

#[cfg(test)]
mod tests {
    use super::strafe_move;
    use super::STRAFE_SPEED;

    #[test]
    fn strafe_is_perpendicular_to_velocity_with_full_speed() {
        let (forward, side) = strafe_move(250.0, 0.0, 0.0).expect("moving");
        // yaw 0: forward = +x, left = +y -> world wish = (forward, side)
        assert!(forward.abs() < 1e-3);
        let length = (forward * forward + side * side).sqrt();
        assert!((length - STRAFE_SPEED).abs() < 0.01);
        assert!(side.abs() >= STRAFE_SPEED - 0.01);
    }

    #[test]
    fn strafe_curves_velocity_toward_the_view() {
        let (forward, side) = strafe_move(250.0, 250.0, 0.0).expect("moving");
        assert!(forward > 0.0, "wish direction should have a forward component");
        assert!(side < 0.0, "velocity left of view -> strafe right");
    }

    #[test]
    fn strafe_skips_stationary_or_invalid_velocity() {
        assert!(strafe_move(0.0, 0.0, 0.0).is_none());
        assert!(strafe_move(5.0, 0.0, 0.0).is_none());
        assert!(strafe_move(f32::NAN, 100.0, 0.0).is_none());
    }
}
