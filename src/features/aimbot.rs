//! Pure aiming math, ported from deadlocked's `cs2/features/aimbot.rs`,
//! `cs2/target.rs` and `math.rs`.
//!
//! The external cheat turns the angle difference into relative mouse deltas.
//! Here the same delta is applied straight to the game's view-angle field, so
//! no mouse loop or sensitivity conversion is involved.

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
    fn distance_scale_matches_upstream() {
        assert_close(distance_scale(600.0), 1.0);
        assert_close(distance_scale(250.0), 3.0);
        assert_close(distance_scale(0.0), 5.0);
    }
}
