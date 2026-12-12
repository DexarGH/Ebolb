//! World lighting hook (not implemented yet).
//!
//! The reference-night dumps (`de_ancient` vs `de_ancient_night`) showed that
//! the darkness of a night map lives in its baked lightmaps: the sky is
//! untinted, the probe volumes sit at full white brightness and no global
//! light entity exists. Entity fields therefore cannot darken an arbitrary map.
//!
//! `r_directlighting` and `r_indirectlighting` turned out to be **integer
//! toggles** (value `1`), not float scales, so they cannot dim the baked
//! lighting smoothly. Their live `ConVar` objects also sit on the heap, and
//! resolving them from inside the game previously walked whole module images on
//! the polling thread and froze the process. `ebolb-diag --cvars` now finds
//! those nodes read-only, outside the game.
//!
//! The real lever is the reference cheat's scene-object light data (the
//! `draw_scene_object_array` hook). Until that hook exists the client does
//! nothing here: no scans, no writes, and the baked world light stays as-is.

use crate::core::logging;

#[derive(Default)]
pub struct WorldLight {
    warned: bool,
}

impl WorldLight {
    /// Keeps the night-mode interface stable while the scene hook is missing.
    pub fn apply(&mut self, _scale: f32) {
        if !self.warned {
            self.warned = true;
            logging::warn(
                "night mode: world light hook is not implemented; baked lighting is unchanged",
            );
        }
    }

    pub fn restore(&mut self) {}
}
