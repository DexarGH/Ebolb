//! Misc features: grenade prediction, auto bhop and effect recolouring.

pub mod auto_bhop;
mod grenade_predict;
mod impact_changer;

pub use grenade_predict::GrenadePredict;
pub use impact_changer::ImpactChanger;
