//! Auto bhop: publishes the jump flag while the physical space key is held.
//!
//! The `CreateMove` hook owns the actual `IN_JUMP` taps and alternates press
//! and release, so this module never touches the command itself.

use crate::game::control::create_move;
use crate::ui::input;

/// Updates the jump flag for the current tick.
pub fn tick(enabled: bool, ui_open: bool) {
    let space = input::space_key_down().unwrap_or(false);
    create_move::set_jump(should_jump(enabled, space, ui_open));
}

fn should_jump(enabled: bool, space_held: bool, ui_open: bool) -> bool {
    enabled && space_held && !ui_open
}

#[cfg(test)]
mod tests {
    use super::should_jump;

    #[test]
    fn jumps_only_when_enabled_and_space_is_held_outside_the_menu() {
        assert!(should_jump(true, true, false));
        assert!(!should_jump(false, true, false));
        assert!(!should_jump(true, false, false));
        assert!(!should_jump(true, true, true));
    }
}
