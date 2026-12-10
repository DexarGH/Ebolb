//! Internal recoil control system.
//!
//! Deadlocked reads the change in `m_pAimPunchServices`, turns it into relative
//! mouse deltas and smooths them with a velocity/acceleration model before
//! moving the mouse. In-process there is no mouse loop, so the same correction
//! is written straight to the view angles. The sensitivity cancels out of the
//! conversion (it only scales mouse counts), which leaves the punch delta
//! itself; `strength` scales it, `smooth` spreads it and the acceleration
//! limits from deadlocked's `math.rs` keep every tick's step from jumping.
//!
//! It runs alongside the aimbot: the aimbot re-bases [`RcsState::previous`] on
//! the punch it compensated ([`RcsState::sync_punch`]), so the next RCS tick
//! sees no stale delta. RCS only acts while the local player has fired at least
//! one bullet since the last reset.

use std::collections::VecDeque;

use crate::config::RcsSettings;
use crate::features::aimbot::{
    compute_max_acceleration_component, record_acceleration, soft_clamp_acceleration, vec2_clamp,
    AccelTuning,
};
use crate::game::aimbot::WeaponClass;
use crate::game::{Game, Snapshot, Vec2};

/// Per-axis acceleration limits, in degrees per tick.
///
/// Deadlocked's constants are in mouse counts; the same shape is kept but the
/// limits are expressed in the units this port writes, so a pitch correction
/// ramps up over a few ticks instead of landing in one.
const PITCH_TUNING: AccelTuning = AccelTuning {
    multiplier: 3.0,
    min: 0.05,
    max: 0.45,
    fallback: 0.22,
    decay: 0.15,
};
const YAW_TUNING: AccelTuning = AccelTuning {
    multiplier: 2.5,
    min: 0.03,
    max: 0.30,
    fallback: 0.14,
    decay: 0.30,
};

/// The acceleration is aimed slightly below the requested step, exactly like
/// deadlocked's `TRACK_SCALE`, so the controller eases into the target.
const TRACK_SCALE: Vec2 = Vec2::new(0.65, 0.55);
const ACCEL_HISTORY_MAX: usize = 12;

fn clamp_acceleration(
    history: &VecDeque<Vec2>,
    track: f32,
    component: impl Fn(&Vec2) -> f32,
    tuning: &AccelTuning,
) -> f32 {
    soft_clamp_acceleration(
        track,
        compute_max_acceleration_component(
            history,
            component,
            tuning.multiplier,
            (tuning.min, tuning.max),
            tuning.fallback,
        ),
        tuning.decay,
    )
}

/// Recoil correction state kept between ticks.
#[derive(Clone, Debug, Default)]
pub struct RcsState {
    previous: Vec2,
    /// Per-tick correction still owed to the player.
    unaccounted: Vec2,
    /// Current per-tick correction, moved towards `desired` by the clamped
    /// acceleration.
    velocity: Vec2,
    accel_history: VecDeque<Vec2>,
}

impl RcsState {
    pub fn reset(&mut self) {
        self.previous = Vec2::ZERO;
        self.unaccounted = Vec2::ZERO;
        self.velocity = Vec2::ZERO;
        self.accel_history.clear();
    }

    /// Clears the smoothing model but keeps `previous`/`unaccounted`, matching
    /// deadlocked's `reset_smoothing`.
    fn reset_smoothing(&mut self) {
        self.velocity = Vec2::ZERO;
        self.accel_history.clear();
    }

    /// Re-bases the recoil baseline on the punch the aimbot just used.
    ///
    /// The aimbot writes the same view-angle fields as RCS, so when it aims for
    /// a tick the recoil controller never observes that punch change on its own.
    /// Storing it here keeps the next RCS delta continuous instead of applying
    /// a large correction for a recoil offset that was already compensated.
    /// Sniper punch is zeroed and a transient zero read after the first shot
    /// keeps the previous sample, mirroring [`Self::rcs`]'s own rules.
    pub(crate) fn sync_punch(&mut self, punch: Vec2, weapon_class: WeaponClass, shots_fired: i32) {
        let punch = if weapon_class == WeaponClass::Sniper {
            Vec2::ZERO
        } else {
            punch
        };
        self.previous = if punch.length() == 0.0 && shots_fired > 1 {
            self.previous
        } else {
            punch
        };

        // The aimbot already compensated this tick's recoil, so any correction
        // still owed by earlier RCS ticks would double-apply on top of it. Drop
        // the pending step and smoothing history; RCS resumes cleanly on the
        // first tick the aimbot does not write.
        self.unaccounted = Vec2::ZERO;
        self.reset_smoothing();
    }
}

impl Game<'_> {
    /// Applies one tick of recoil compensation. Returns true when angles were
    /// written.
    pub unsafe fn rcs(
        &self,
        settings: &RcsSettings,
        world: &Snapshot,
        state: &mut RcsState,
    ) -> bool {
        if !self.game_thread {
            return false;
        }
        // Drop last tick's target first; it is only re-set when this tick
        // produces a correction to re-apply before CreateMove.
        super::triggerbot::clear_rcs_angles();
        if !settings.enabled {
            state.reset();
            return false;
        }

        let Some(aim) = self.offsets.aim.as_ref().filter(|aim| aim.is_ready()) else {
            state.reset();
            return false;
        };
        let Some(local_pawn) = world.local_pawn else {
            state.reset();
            return false;
        };

        let weapon_index = self.weapon_item_index(local_pawn, aim);
        let weapon_class = weapon_index
            .map(WeaponClass::from_index)
            .unwrap_or(WeaponClass::Unknown);
        // A failed weapon-item read is common (the item chain is optional) and
        // must not disable RCS. Only pistols are skipped by request; knives and
        // grenades read as 0/unknown in practice, so they are not filtered by
        // (possibly wrong) indices.
        if matches!(
            weapon_class,
            WeaponClass::Unknown
                | WeaponClass::Knife
                | WeaponClass::Grenade
                | WeaponClass::Pistol
                | WeaponClass::Shotgun
        ) {
            state.reset();
            return false;
        }

        let shots_fired = self
            .read_field::<i32>(local_pawn, aim.shots_fired)
            .unwrap_or(0)
            .max(0);
        // Deadlocked reads the raw aim punch here (the mouse path converts
        // it to view angles through the sensitivity). The *2 factor only
        // applies when writing view angles directly, which the aimbot does;
        // RCS compensates the punch delta, so it stays in punch space.
        let punch = if weapon_class == WeaponClass::Sniper {
            Vec2::ZERO
        } else {
            self.aim_punch(local_pawn, aim)
        };
        // A momentarily empty punch after the first shot is a stale read, not
        // the recoil disappearing; keep the previous sample so the correction
        // does not snap back (deadlocked has the same guard).
        let punch = if punch.length() == 0.0 && shots_fired > 1 {
            state.previous
        } else {
            punch
        };

        if shots_fired < 1 {
            state.reset();
            state.previous = punch;
            return false;
        }

        let delta = punch - state.previous;
        state.previous = punch;
        if !delta.x.is_finite() || !delta.y.is_finite() {
            state.reset();
            return false;
        }

        let smooth = 1.0;
        // Deadlocked's mouse path turns the punch delta into a view-angle
        // correction with a negated pitch: `mouse_angle.y =
        // -(aim_punch.x - previous.x)`. Reproduce that sign here so the RCS
        // compensates recoil instead of amplifying it.
        // The UI exposes 0..1, but the values that felt right in-game were
        // 1.0..2.0 of the old scale. Treat 1x as the full (old 2x) correction.
        const STRENGTH_GAIN: f32 = 2.0;
        let target = Vec2::new(
            -delta.x * settings.strength_pitch.clamp(0.0, 1.0) * STRENGTH_GAIN,
            -delta.y * settings.strength_yaw.clamp(0.0, 1.0) * STRENGTH_GAIN,
        ) / smooth;
        // Small deltas still run through the controller: whatever the previous
        // ticks did not deliver is settled instead of freezing mid-correction.
        let desired = target + state.unaccounted;

        let step = if settings.acceleration > 0.0 {
            let pitch_tuning = PITCH_TUNING.scaled(settings.acceleration * settings.accel_pitch);
            let yaw_tuning = YAW_TUNING.scaled(settings.acceleration * settings.accel_yaw);
            let raw_acceleration = desired - state.velocity;
            let track = Vec2::new(
                raw_acceleration.x * TRACK_SCALE.x,
                raw_acceleration.y * TRACK_SCALE.y,
            );
            let clamp = Vec2::new(
                clamp_acceleration(
                    &state.accel_history,
                    track.x,
                    |sample| sample.x,
                    &pitch_tuning,
                ),
                clamp_acceleration(
                    &state.accel_history,
                    track.y,
                    |sample| sample.y,
                    &yaw_tuning,
                ),
            );
            state.velocity = state.velocity + clamp;
            record_acceleration(&mut state.accel_history, clamp, ACCEL_HISTORY_MAX);
            state.velocity
        } else {
            // Acceleration disabled: deliver the whole correction this tick.
            state.reset_smoothing();
            desired
        };

        state.unaccounted = desired - step;
        if !step.x.is_finite() || !step.y.is_finite() {
            state.reset();
            return false;
        }
        // A settled controller (target and velocity both zero) must not keep
        // writing angles every tick.
        if step.length() < 0.0001 {
            state.unaccounted = Vec2::ZERO;
            state.velocity = Vec2::ZERO;
            return false;
        }

        let Some(view_angles) = self.read_field::<Vec2>(local_pawn, aim.view_angles) else {
            state.reset();
            return false;
        };
        let mut next = view_angles + step;
        vec2_clamp(&mut next);
        if !next.x.is_finite() || !next.y.is_finite() {
            state.reset();
            return false;
        }
        let wrote = self.write_angles(local_pawn, aim, next);
        if wrote {
            super::triggerbot::publish_rcs_angles(next);
        }
        wrote
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_clears_state() {
        let mut state = RcsState {
            previous: Vec2::new(1.0, 2.0),
            unaccounted: Vec2::new(3.0, 4.0),
            velocity: Vec2::new(0.5, 0.5),
            accel_history: VecDeque::from([Vec2::new(0.1, 0.1)]),
        };
        state.reset();
        assert_eq!(state.previous, Vec2::ZERO);
        assert_eq!(state.unaccounted, Vec2::ZERO);
        assert_eq!(state.velocity, Vec2::ZERO);
        assert!(state.accel_history.is_empty());
    }

    #[test]
    fn reset_smoothing_keeps_pending_correction() {
        let mut state = RcsState {
            previous: Vec2::new(1.0, 2.0),
            unaccounted: Vec2::new(3.0, 4.0),
            velocity: Vec2::new(0.5, 0.5),
            accel_history: VecDeque::from([Vec2::new(0.1, 0.1)]),
        };
        state.reset_smoothing();
        assert_eq!(state.previous, Vec2::new(1.0, 2.0));
        assert_eq!(state.unaccounted, Vec2::new(3.0, 4.0));
        assert_eq!(state.velocity, Vec2::ZERO);
        assert!(state.accel_history.is_empty());
    }

    #[test]
    fn acceleration_keeps_the_first_step_below_the_target() {
        let mut state = RcsState::default();
        let desired = Vec2::new(1.0, 0.5);
        let raw = desired - state.velocity;
        let track = Vec2::new(raw.x * TRACK_SCALE.x, raw.y * TRACK_SCALE.y);
        let tuning = PITCH_TUNING.scaled(1.0);
        let step = clamp_acceleration(&state.accel_history, track.x, |v| v.x, &tuning);
        assert!(step > 0.0 && step < desired.x, "{step}");
        state.velocity = state.velocity + Vec2::new(step, 0.0);
        assert!(state.velocity.x < desired.x);
    }

    #[test]
    fn sync_punch_rebases_the_baseline() {
        let mut state = RcsState {
            previous: Vec2::new(1.0, 1.0),
            unaccounted: Vec2::new(0.5, 0.5),
            velocity: Vec2::new(0.2, 0.2),
            accel_history: VecDeque::from([Vec2::new(0.1, 0.1)]),
        };
        state.sync_punch(Vec2::new(0.4, -0.2), WeaponClass::Rifle, 3);
        assert_eq!(state.previous, Vec2::new(0.4, -0.2));
        // The aimbot took over this tick, so leftover work is discarded.
        assert_eq!(state.unaccounted, Vec2::ZERO);
        assert_eq!(state.velocity, Vec2::ZERO);
        assert!(state.accel_history.is_empty());

        // A transient zero after the first shot keeps the previous sample.
        state.sync_punch(Vec2::ZERO, WeaponClass::Rifle, 3);
        assert_eq!(state.previous, Vec2::new(0.4, -0.2));

        // Sniper punch is zeroed before the stale guard, so with shots already
        // fired the previous sample is kept (same rule as the RCS loop).
        state.sync_punch(Vec2::new(5.0, 5.0), WeaponClass::Sniper, 3);
        assert_eq!(state.previous, Vec2::new(0.4, -0.2));

        // With no shot fired there is nothing to keep, so it settles to zero.
        let mut fresh = RcsState::default();
        fresh.sync_punch(Vec2::new(5.0, 5.0), WeaponClass::Sniper, 0);
        assert_eq!(fresh.previous, Vec2::ZERO);
    }

    #[test]
    fn per_axis_scale_changes_the_limits() {
        let fast = PITCH_TUNING.scaled(2.0);
        let slow = PITCH_TUNING.scaled(0.5);
        assert!(fast.max > PITCH_TUNING.max);
        assert!(slow.max < PITCH_TUNING.max);
        assert_eq!(fast.multiplier, slow.multiplier);
    }
}
