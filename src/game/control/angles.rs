//! View-angle I/O shared by every combat feature.
//!
//! All writes to `v_angle`, `m_angEyeAngles` and `CCSGOInput::m_angViewAngles`
//! go through this module. The `CreateMove` hook also re-asserts the published
//! command angle from here.

use std::mem::size_of;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use crate::core::platform;
use crate::cs2::schema::AimOffsets;
use crate::game::{Game, Vec2};

/// `CUserCmd::csgoUserCmd.m_baseCmd` (`CBaseUserCmdPB*`).
pub(crate) const CMD_BASE_CMD: usize = 0x40;
/// `CBaseUserCmdPB::m_pViewAngles` (`CMsgQAngle*`).
const BASE_CMD_VIEW_ANGLES: usize = 0x40;
/// `CMsgQAngle::m_angValue` (a `QAngle`).
const MSG_ANGLE_VALUE: usize = 0x18;
/// `CUserCmd::csgoUserCmd.inputHistoryField.nCurrentSize`.
const CMD_HISTORY_CURRENT: usize = 0x30;
/// `CUserCmd::csgoUserCmd.inputHistoryField.pRep`.
const CMD_HISTORY_REP: usize = 0x38;
/// `RepeatedPtrField_t::pRep->tElements`.
const REP_ELEMENTS: usize = 0x08;
/// `CCSGOInputHistoryEntryPB::m_pViewAngles` (`CMsgQAngle*`).
const HISTORY_ENTRY_VIEW: usize = 0x18;

/// View angle the next command should carry, packed as two `f32` bit patterns.
static COMMAND_ANGLES: AtomicU64 = AtomicU64::new(0);
/// Whether the hook should fold in the mouse delta the original `CreateMove`
/// applied, so re-asserting the compensated angle does not throw away the look.
static COMMAND_FOLD: AtomicBool = AtomicBool::new(false);
static COMMAND_ANGLES_VALID: AtomicBool = AtomicBool::new(false);
/// The view angle captured right before the original `CreateMove` ran. The
/// delta between the command the original built and this value is the mouse
/// movement of the tick.
static PRE_INPUT_ANGLES: AtomicU64 = AtomicU64::new(0);
static PRE_INPUT_VALID: AtomicBool = AtomicBool::new(false);
/// Absolute angle prepared for the current `CreateMove` (command angle plus the
/// tick's mouse movement). Re-used after the original call so the hook does not
/// read a clobbered input again.
static PREPARED_ANGLES: AtomicU64 = AtomicU64::new(0);
static PREPARED_VALID: AtomicBool = AtomicBool::new(false);
/// `CCSGOInput` singleton and its `m_angViewAngles` offset.
static INPUT_INSTANCE: AtomicUsize = AtomicUsize::new(0);
static INPUT_VIEW_ANGLES: AtomicUsize = AtomicUsize::new(0);

/// How a feature commits its next angle.
#[derive(Clone, Copy, Debug)]
pub enum CommitMode {
    /// Write the game fields only. The next `CreateMove` may rebuild them.
    Direct,
    /// Write the fields and make the `CreateMove` hook re-assert them.
    ///
    /// When `preserve_mouse` is set, the hook adds the mouse movement the
    /// original `CreateMove` applied so an active correction never blocks the
    /// player's aim.
    Command { preserve_mouse: bool },
}

fn pack(angles: Vec2) -> u64 {
    (angles.x.to_bits() as u64) | ((angles.y.to_bits() as u64) << 32)
}

fn unpack(bits: u64) -> Vec2 {
    Vec2::new(
        f32::from_bits(bits as u32),
        f32::from_bits((bits >> 32) as u32),
    )
}

impl Game<'_> {
    /// Reads `v_angle` from the pawn.
    pub(crate) unsafe fn read_angles(&self, entity: usize, offset: i32) -> Option<Vec2> {
        self.read_angle_at(entity, offset)
    }

    /// Reads the live input angle, which already includes mouse movement that
    /// the pawn's delayed `v_angle` has not seen yet.
    pub(crate) unsafe fn input_view_angles(&self) -> Option<Vec2> {
        let input = self.offsets.input?;
        let address = input.instance.checked_add(input.view_angles as usize)?;
        if !self.readable(address, size_of::<Vec2>()) {
            return None;
        }
        let angles = platform::read::<Vec2>(address)?;
        (angles.x.is_finite() && angles.y.is_finite()).then_some(angles)
    }

    /// Writes the angle to the pawn, the eye angles and the input object.
    pub(crate) unsafe fn write_angles(&self, pawn: usize, aim: &AimOffsets, angles: Vec2) -> bool {
        let mut wrote = false;
        for offset in [aim.view_angles, aim.eye_angles] {
            if offset <= 0 {
                continue;
            }
            let Some(address) = crate::game::add(pawn, offset) else {
                continue;
            };
            if !self.readable(address, size_of::<Vec2>()) {
                continue;
            }
            if platform::write::<Vec2>(address, angles) {
                wrote = true;
            }
        }

        if let Some(input) = self.offsets.input {
            if let Some(address) = input.instance.checked_add(input.view_angles as usize) {
                if self.readable(address, size_of::<Vec2>())
                    && platform::write::<Vec2>(address, angles)
                {
                    wrote = true;
                }
            }
        }

        wrote
    }

    pub(crate) unsafe fn read_angle_at(&self, base: usize, offset: i32) -> Option<Vec2> {
        if offset <= 0 {
            return None;
        }
        let address = crate::game::add(base, offset)?;
        if !self.readable(address, size_of::<Vec2>()) {
            return None;
        }
        let angle = platform::read::<Vec2>(address)?;
        if !angle.x.is_finite() || !angle.y.is_finite() {
            return None;
        }
        Some(angle)
    }
}

/// Commits a feature's next view angle through the single control path.
pub(crate) unsafe fn commit_angles(
    game: &Game<'_>,
    pawn: usize,
    aim: &AimOffsets,
    angles: Vec2,
    mode: CommitMode,
) -> bool {
    let wrote = game.write_angles(pawn, aim, angles);
    match mode {
        CommitMode::Direct => {}
        CommitMode::Command { preserve_mouse } => publish_command_angles(angles, preserve_mouse),
    }
    wrote
}

/// Stores the input singleton/offset the `CreateMove` hook writes to.
pub(crate) fn set_input_offsets(instance: usize, view_angles: i32) {
    INPUT_INSTANCE.store(instance, Ordering::SeqCst);
    INPUT_VIEW_ANGLES.store(view_angles.max(0) as usize, Ordering::SeqCst);
}

/// Publishes the absolute view angle the next command should use.
///
/// When `preserve_mouse` is set, the hook folds the tick's mouse delta into the
/// angle before writing it.
pub(crate) fn publish_command_angles(angles: Vec2, preserve_mouse: bool) {
    COMMAND_ANGLES.store(pack(angles), Ordering::Release);
    COMMAND_FOLD.store(preserve_mouse, Ordering::Release);
    COMMAND_ANGLES_VALID.store(true, Ordering::Release);
}

/// Stops re-asserting a stale angle when no feature has an active correction.
pub(crate) fn clear_command_angles() {
    COMMAND_ANGLES_VALID.store(false, Ordering::Release);
    PREPARED_VALID.store(false, Ordering::Release);
}

/// Reads `CCSGOInput::m_angViewAngles` from the hook.
unsafe fn read_input_angle() -> Option<Vec2> {
    let input = INPUT_INSTANCE.load(Ordering::SeqCst);
    let offset = INPUT_VIEW_ANGLES.load(Ordering::SeqCst);
    if input == 0 || offset == 0 {
        return None;
    }
    let address = input.checked_add(offset)?;
    let ranges = platform::readable_ranges();
    if !platform::contains_readable(&ranges, address, 2 * size_of::<f32>()) {
        return None;
    }
    let angles = Vec2::new(
        platform::read::<f32>(address)?,
        platform::read::<f32>(address + size_of::<f32>())?,
    );
    (angles.x.is_finite() && angles.y.is_finite()).then_some(angles)
}

unsafe fn write_input_angle(angles: Vec2) {
    let input = INPUT_INSTANCE.load(Ordering::SeqCst);
    let offset = INPUT_VIEW_ANGLES.load(Ordering::SeqCst);
    if input == 0 || offset == 0 {
        return;
    }
    let Some(address) = input.checked_add(offset) else {
        return;
    };
    let ranges = platform::readable_ranges();
    if !platform::contains_readable(&ranges, address, 2 * size_of::<f32>()) {
        return;
    }
    let _ = platform::write::<f32>(address, angles.x);
    let _ = platform::write::<f32>(address + size_of::<f32>(), angles.y);
}

/// Reads the view angle the original `CreateMove` wrote into the command.
///
/// The engine adds the player's mouse delta while building the command, so this
/// is the only place that reliably contains this tick's look movement. Falls
/// back to the live input angle when the command cannot be read.
pub(crate) unsafe fn read_command_view() -> Option<Vec2> {
    let command = super::create_move::current_command();
    if command != 0 {
        let ranges = platform::readable_ranges();
        let readable = |address: usize, len: usize| {
            address != 0 && platform::contains_readable(&ranges, address, len)
        };
        if let Some(base) = read_usize_checked(command + CMD_BASE_CMD, &readable) {
            if let Some(view) = read_usize_checked(base + BASE_CMD_VIEW_ANGLES, &readable) {
                if let Some(angles) = view.checked_add(MSG_ANGLE_VALUE) {
                    if readable(angles, 2 * size_of::<f32>()) {
                        if let (Some(pitch), Some(yaw)) = (
                            platform::read::<f32>(angles),
                            platform::read::<f32>(angles + size_of::<f32>()),
                        ) {
                            if pitch.is_finite() && yaw.is_finite() {
                                return Some(Vec2::new(pitch, yaw));
                            }
                        }
                    }
                }
            }
        }
    }
    read_input_angle()
}

/// Captures the input angle right before the original `CreateMove` runs.
pub(crate) unsafe fn begin_input_angle() {
    match read_input_angle() {
        Some(angles) => {
            PRE_INPUT_ANGLES.store(pack(angles), Ordering::Release);
            PRE_INPUT_VALID.store(true, Ordering::Release);
        }
        None => PRE_INPUT_VALID.store(false, Ordering::Release),
    }
}

/// Builds the mouse-aware absolute angle for this `CreateMove` and writes it to
/// `m_angViewAngles`.
///
/// The engine applies mouse deltas while the original `CreateMove` runs, so the
/// published angle must be folded with the command's view *after* the original.
/// Writing a stale absolute angle before the original (and re-asserting it
/// afterwards) was what discarded the player's mouse movement for as long as
/// RCS kept correcting after a spray.
pub(crate) unsafe fn commit_input_angle() {
    PREPARED_VALID.store(false, Ordering::Release);
    if !COMMAND_ANGLES_VALID.load(Ordering::Acquire) {
        return;
    }
    let target = unpack(COMMAND_ANGLES.load(Ordering::Acquire));
    let mut out = target;
    if COMMAND_FOLD.load(Ordering::Acquire) && PRE_INPUT_VALID.load(Ordering::Acquire) {
        let pre = unpack(PRE_INPUT_ANGLES.load(Ordering::Acquire));
        if let Some(current) = read_command_view() {
            let delta = current - pre;
            // Ignore absurd jumps (a respawn or a server reconciliation) but
            // keep normal and fast flicks.
            if delta.x.is_finite()
                && delta.y.is_finite()
                && delta.x.abs() <= 90.0
                && delta.y.abs() <= 180.0
            {
                out = target + delta;
            }
        }
    }
    if !out.x.is_finite() || !out.y.is_finite() {
        return;
    }
    PREPARED_ANGLES.store(pack(out), Ordering::Release);
    PREPARED_VALID.store(true, Ordering::Release);
    write_input_angle(out);
}

/// Re-asserts the prepared angle on the outgoing command and its newest
/// subtick history entry.
pub(crate) unsafe fn apply_command_angles() {
    let Some((pitch, yaw)) = prepared_angle().or_else(published_angle) else {
        return;
    };
    let command = super::create_move::current_command();
    if command == 0 {
        return;
    }
    let ranges = platform::readable_ranges();
    let readable = |address: usize, len: usize| {
        address != 0 && platform::contains_readable(&ranges, address, len)
    };

    if let Some(base) = read_usize_checked(command + CMD_BASE_CMD, &readable) {
        if let Some(view) = read_usize_checked(base + BASE_CMD_VIEW_ANGLES, &readable) {
            write_angle(view, pitch, yaw, &readable);
        }
    }

    if let Some(count) = read_i32_checked(command + CMD_HISTORY_CURRENT, &readable) {
        if count > 0 {
            if let Some(rep) = read_usize_checked(command + CMD_HISTORY_REP, &readable) {
                if readable(rep, REP_ELEMENTS) {
                    let entries = rep + REP_ELEMENTS;
                    let index = (count as usize - 1).min(255);
                    if readable(entries, (index + 1) * size_of::<usize>()) {
                        if let Some(entry) =
                            read_usize_checked(entries + index * size_of::<usize>(), &readable)
                        {
                            if let Some(view) =
                                read_usize_checked(entry + HISTORY_ENTRY_VIEW, &readable)
                            {
                                write_angle(view, pitch, yaw, &readable);
                            }
                        }
                    }
                }
            }
        }
    }
}

fn angle_tuple(bits: u64) -> Option<(f32, f32)> {
    let pitch = f32::from_bits(bits as u32);
    let yaw = f32::from_bits((bits >> 32) as u32);
    if !pitch.is_finite() || !yaw.is_finite() || pitch.abs() > 90.0 || yaw.abs() > 360.0 {
        return None;
    }
    Some((pitch, yaw))
}

fn published_angle() -> Option<(f32, f32)> {
    if !COMMAND_ANGLES_VALID.load(Ordering::Acquire) {
        return None;
    }
    angle_tuple(COMMAND_ANGLES.load(Ordering::Acquire))
}

fn prepared_angle() -> Option<(f32, f32)> {
    if !PREPARED_VALID.load(Ordering::Acquire) {
        return None;
    }
    angle_tuple(PREPARED_ANGLES.load(Ordering::Acquire))
}

unsafe fn read_usize_checked(
    address: usize,
    readable: &impl Fn(usize, usize) -> bool,
) -> Option<usize> {
    if !readable(address, size_of::<usize>()) {
        return None;
    }
    platform::read::<usize>(address)
}

unsafe fn read_i32_checked(
    address: usize,
    readable: &impl Fn(usize, usize) -> bool,
) -> Option<i32> {
    if !readable(address, size_of::<i32>()) {
        return None;
    }
    platform::read::<i32>(address)
}

unsafe fn write_angle(
    msg_angle: usize,
    pitch: f32,
    yaw: f32,
    readable: &impl Fn(usize, usize) -> bool,
) {
    let Some(angles) = msg_angle.checked_add(MSG_ANGLE_VALUE) else {
        return;
    };
    if !readable(angles, 2 * size_of::<f32>()) {
        return;
    }
    let _ = platform::write::<f32>(angles, pitch);
    let _ = platform::write::<f32>(angles + size_of::<f32>(), yaw);
}
