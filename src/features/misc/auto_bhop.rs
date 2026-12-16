//! Auto bhop and auto strafe.
//!
//! Auto bhop publishes the jump flag while the physical space key is held. The
//! `CreateMove` hook owns the actual `IN_JUMP` taps and alternates press and
//! release, so this module never touches the command itself.
//!
//! Auto strafe is layered on top and only runs while the bhop key is held and
//! the local pawn is airborne. It publishes the horizontal velocity; the
//! `CreateMove` hook turns it into `flForwardMove`/`flSideMove` pointing
//! perpendicular to the velocity, expressed in the current view frame. That
//! keeps the view angles (aimbot/RCS/mouse) untouched while still gaining air
//! speed.

use crate::game::control::create_move;
use crate::game::Vec3;
use crate::ui::input;

/// `C_BaseEntity::m_fFlags` bit for standing on ground.
const FL_ONGROUND: u32 = 1;
/// Do not strafe when barely moving.
const MIN_STRAFE_SPEED: f32 = 10.0;

/// Updates the jump and strafe flags for the current tick.
pub fn tick(
    enabled: bool,
    auto_strafe: bool,
    ui_open: bool,
    flags: Option<u32>,
    velocity: Option<Vec3>,
) {
    let space = input::space_key_down().unwrap_or(false);
    let jumping = should_jump(enabled, space, ui_open);
    create_move::set_jump(jumping);

    match velocity {
        Some(velocity) if jumping && should_strafe(auto_strafe, flags, velocity) => {
            create_move::set_strafe(true, velocity.x, velocity.y);
        }
        _ => create_move::set_strafe(false, 0.0, 0.0),
    }
}

fn should_jump(enabled: bool, space_held: bool, ui_open: bool) -> bool {
    enabled && space_held && !ui_open
}

fn should_strafe(auto_strafe: bool, flags: Option<u32>, velocity: Vec3) -> bool {
    if !auto_strafe {
        return false;
    }
    let Some(flags) = flags else {
        return false;
    };
    if flags & FL_ONGROUND != 0 {
        return false;
    }
    if !velocity.x.is_finite() || !velocity.y.is_finite() {
        return false;
    }
    velocity.x * velocity.x + velocity.y * velocity.y >= MIN_STRAFE_SPEED * MIN_STRAFE_SPEED
}

#[cfg(test)]
mod tests {
    use super::should_jump;
    use super::should_strafe;
    use crate::game::Vec3;

    #[test]
    fn jumps_only_when_enabled_and_space_is_held_outside_the_menu() {
        assert!(should_jump(true, true, false));
        assert!(!should_jump(false, true, false));
        assert!(!should_jump(true, false, false));
        assert!(!should_jump(true, true, true));
    }

    #[test]
    fn strafes_only_airborne_moving_and_enabled() {
        let moving = Vec3::new(250.0, 0.0, 0.0);
        assert!(should_strafe(true, Some(0), moving));
        assert!(!should_strafe(false, Some(0), moving));
        assert!(!should_strafe(true, Some(1), moving), "on ground");
        assert!(!should_strafe(true, None, moving), "flags unknown");
        assert!(!should_strafe(true, Some(0), Vec3::new(5.0, 5.0, 0.0)));
        assert!(!should_strafe(true, Some(0), Vec3::new(f32::NAN, 0.0, 0.0)));
    }
}
