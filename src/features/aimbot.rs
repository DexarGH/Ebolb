//! Pure aiming math, ported from deadlocked's `cs2/features/aimbot.rs`,
//! `cs2/target.rs` and `math.rs`.
//!
//! The external cheat turns the angle difference into relative mouse deltas.
//! Here the same delta is applied straight to the game's view-angle field, so
//! no mouse loop or sensitivity conversion is involved.

use std::collections::VecDeque;

use crate::game::{Vec2, Vec3};

/// Converts a direction into CS2 view angles: `x` is pitch (positive down),
/// `y` is yaw.
pub fn angles_from_vector(forward: Vec3) -> Vec2 {
    let yaw = forward.y.atan2(forward.x).to_degrees();
    let horizontal = Vec2::new(forward.x, forward.y).length();
    let pitch = (-forward.z).atan2(horizontal).to_degrees();

    Vec2::new(pitch, yaw)
}

/// Angle between two view angles in degrees, wrapping across ±180.
pub fn angles_to_fov(view_angles: Vec2, aim_angles: Vec2) -> f32 {
    let delta = view_angles - aim_angles;
    let pitch = (delta.x + 180.0).rem_euclid(360.0) - 180.0;
    let yaw = (delta.y + 180.0).rem_euclid(360.0) - 180.0;

    Vec2::new(pitch.abs(), yaw.abs()).length()
}

/// Clamps pitch to the reachable range and wraps yaw into `-180..180`.
pub fn vec2_clamp(angles: &mut Vec2) {
    if angles.x > 89.0 && angles.x <= 180.0 {
        angles.x = 89.0;
    }
    if angles.x > 180.0 {
        angles.x -= 360.0;
    }
    if angles.x < -89.0 {
        angles.x = -89.0;
    }
    angles.y = (angles.y + 180.0).rem_euclid(360.0) - 180.0;
}

/// Shortest signed delta from `view` to `target` (yaw wrapped).
pub fn angle_delta(view: Vec2, target: Vec2) -> Vec2 {
    let mut delta = target - view;
    delta.y = (delta.y + 180.0).rem_euclid(360.0) - 180.0;
    delta
}

/// Per-axis acceleration limits, ported from deadlocked's `AccelTuning`.
///
/// The upstream values are in mouse counts; VibeKill works in degrees, so the
/// limits are supplied by the module that uses them (`game::rcs`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AccelTuning {
    pub multiplier: f32,
    pub min: f32,
    pub max: f32,
    pub fallback: f32,
    pub decay: f32,
}

impl AccelTuning {
    /// Multiplies the limits by `scale`, keeping the history weighting as is.
    pub fn scaled(self, scale: f32) -> Self {
        let scale = if scale.is_finite() {
            scale.max(0.0)
        } else {
            1.0
        };
        Self {
            min: self.min * scale,
            max: self.max * scale,
            fallback: self.fallback * scale,
            ..self
        }
    }
}

/// Weighted average of one component of the recent acceleration history.
/// Newer entries weigh more, matching deadlocked's `weighted_average_component`.
pub fn weighted_average_component(
    history: &VecDeque<Vec2>,
    component: impl Fn(&Vec2) -> f32,
) -> f32 {
    if history.is_empty() {
        return 0.0;
    }

    let (sum, weight_sum) =
        history
            .iter()
            .enumerate()
            .fold((0.0, 0.0), |(sum, weight_sum), (index, value)| {
                let weight = 1.0 + index as f32 * 0.15;
                (sum + component(value) * weight, weight_sum + weight)
            });
    sum / weight_sum
}

/// Derives the acceleration limit for one axis from the recent history. Until
/// three samples exist the fallback is used, exactly like deadlocked.
pub fn compute_max_acceleration_component(
    history: &VecDeque<Vec2>,
    component: impl Fn(&Vec2) -> f32,
    multiplier: f32,
    range: (f32, f32),
    fallback: f32,
) -> f32 {
    if history.len() < 3 {
        return fallback;
    }
    let (min, max) = if range.0 <= range.1 {
        range
    } else {
        (range.1, range.0)
    };
    (weighted_average_component(history, component) * multiplier).clamp(min, max)
}

/// Limits one acceleration component with a soft exponential ceiling instead of
/// a hard clamp, so large corrections ease off rather than stopping abruptly.
pub fn soft_clamp_acceleration(accel: f32, max_accel: f32, decay_rate: f32) -> f32 {
    let max_accel = if max_accel.is_finite() {
        max_accel.max(0.0)
    } else {
        0.0
    };
    if accel.abs() <= max_accel {
        return accel;
    }

    let decay = if decay_rate.is_finite() {
        decay_rate.max(0.0)
    } else {
        0.0
    };
    let excess = accel.abs() - max_accel;
    accel.signum() * (max_accel + excess * (-excess * decay).exp())
}

/// Pushes one acceleration sample into the bounded history. Samples with a
/// large component are rejected (deadlocked does the same) because they are
/// usually a target switch rather than steady recoil.
pub fn record_acceleration(history: &mut VecDeque<Vec2>, value: Vec2, max_size: usize) {
    if max_size == 0 || !value.x.is_finite() || !value.y.is_finite() {
        return;
    }
    if value.x.abs() < 25.0 && value.y.abs() < 25.0 {
        history.push_front(Vec2::new(value.x.abs(), value.y.abs()));
        if history.len() > max_size {
            history.pop_back();
        }
    }
}

/// Distance-adjusted FOV scale from the original `distance_scale`.
pub fn distance_scale(distance: f32) -> f32 {
    if distance > 500.0 {
        1.0
    } else {
        5.0 - (distance / 125.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f32, expected: f32) {
        assert!((actual - expected).abs() < 1e-3, "{actual} != {expected}");
    }

    #[test]
    fn angles_follow_axis_directions() {
        let forward = angles_from_vector(Vec3::new(1.0, 0.0, 0.0));
        assert_close(forward.x, 0.0);
        assert_close(forward.y, 0.0);

        let up = angles_from_vector(Vec3::new(0.0, 0.0, 1.0));
        assert_close(up.x, -90.0);

        let right = angles_from_vector(Vec3::new(0.0, 1.0, 0.0));
        assert_close(right.y, 90.0);
    }

    #[test]
    fn fov_wraps_across_180() {
        let view = Vec2::new(0.0, 179.0);
        let aim = Vec2::new(0.0, -179.0);
        assert_close(angles_to_fov(view, aim), 2.0);
    }

    #[test]
    fn clamp_keeps_pitch_and_wraps_yaw() {
        let mut angles = Vec2::new(120.0, 200.0);
        vec2_clamp(&mut angles);
        assert_close(angles.x, 89.0);
        assert_close(angles.y, -160.0);

        let mut angles = Vec2::new(-120.0, -200.0);
        vec2_clamp(&mut angles);
        assert_close(angles.x, -89.0);
        assert_close(angles.y, 160.0);
    }

    #[test]
    fn delta_takes_the_short_way() {
        let delta = angle_delta(Vec2::new(0.0, 179.0), Vec2::new(0.0, -179.0));
        assert_close(delta.y, 2.0);

        let delta = angle_delta(Vec2::new(10.0, -179.0), Vec2::new(4.0, 179.0));
        assert_close(delta.x, -6.0);
        assert_close(delta.y, -2.0);
    }

    #[test]
    fn acceleration_limit_uses_fallback_until_history_fills() {
        let mut history = VecDeque::new();
        let limit = compute_max_acceleration_component(&history, |v| v.x, 3.0, (0.1, 0.5), 0.2);
        assert_close(limit, 0.2);

        history.push_front(Vec2::new(0.1, 0.0));
        history.push_front(Vec2::new(0.1, 0.0));
        let limit = compute_max_acceleration_component(&history, |v| v.x, 3.0, (0.1, 0.5), 0.2);
        assert_close(limit, 0.2);
    }

    #[test]
    fn acceleration_limit_grows_with_history_and_clamps() {
        let mut history = VecDeque::new();
        for _ in 0..12 {
            history.push_front(Vec2::new(0.3, 0.05));
        }
        let pitch = compute_max_acceleration_component(&history, |v| v.x, 3.0, (0.1, 0.5), 0.2);
        assert_close(pitch, 0.5);
        let yaw = compute_max_acceleration_component(&history, |v| v.y, 2.5, (0.05, 0.3), 0.1);
        assert_close(yaw, 0.125);
    }

    #[test]
    fn soft_clamp_passes_small_values_and_bounds_large_ones() {
        assert_close(soft_clamp_acceleration(0.1, 0.3, 0.15), 0.1);
        assert_close(soft_clamp_acceleration(-0.1, 0.3, 0.15), -0.1);

        let clamped = soft_clamp_acceleration(10.0, 0.3, 0.15);
        assert!(clamped > 0.3 && clamped < 10.0, "{clamped}");
        let clamped = soft_clamp_acceleration(-10.0, 0.3, 0.15);
        assert!(clamped < -0.3 && clamped > -10.0, "{clamped}");
    }

    #[test]
    fn acceleration_history_rejects_spikes_and_stays_bounded() {
        let mut history = VecDeque::new();
        record_acceleration(&mut history, Vec2::new(30.0, 1.0), 3);
        assert!(history.is_empty());

        for _ in 0..10 {
            record_acceleration(&mut history, Vec2::new(-0.2, 0.1), 3);
        }
        assert_eq!(history.len(), 3);
        assert!(history.iter().all(|sample| sample.x == 0.2));
    }

    #[test]
    fn tuning_scales_limits() {
        let tuning = AccelTuning {
            multiplier: 3.0,
            min: 0.1,
            max: 0.5,
            fallback: 0.2,
            decay: 0.15,
        };
        let scaled = tuning.scaled(0.5);
        assert_close(scaled.max, 0.25);
        assert_close(scaled.fallback, 0.1);
        assert_close(scaled.multiplier, 3.0);
    }

    #[test]
    fn distance_scale_matches_upstream() {
        assert_close(distance_scale(600.0), 1.0);
        assert_close(distance_scale(250.0), 3.0);
        assert_close(distance_scale(0.0), 5.0);
    }
}
