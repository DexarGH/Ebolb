//! Single owner of input control: view angles, `CreateMove` and buttons.

pub mod angles;
pub mod create_move;
pub use create_move::{install, set_fire, set_jump, uninstall};
