//! The single `CCSGOInput::CreateMove` hook.
//!
//! It owns every injected command bit and the command-angle reassert. Features
//! only publish an "hold fire" / "jump" flag and a desired view angle; this
//! module is the only place that patches the vtable or writes `CUserCmd`.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::core::build::CLIENT_MODULE;
use crate::core::pattern::{self, Resolved};
use crate::core::platform;
use crate::cs2::input::InputOffsets;
use crate::cs2::patterns;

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
