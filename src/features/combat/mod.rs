//! Combat features: aimbot, recoil control and triggerbot.

pub mod aimbot;
pub mod aimbot_math;
pub mod rcs;
pub mod triggerbot;

pub use aimbot::AimbotState;
pub use rcs::RcsState;
pub use triggerbot::TriggerbotState;
