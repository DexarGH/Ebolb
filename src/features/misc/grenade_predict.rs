//! Grenade trajectory prediction.
//!
//! The physics follows the CS2 projectile rules: 320 u/s² gravity, a 0.45
//! restitution on every surface and a 20 u/s rest threshold. The path is
//! simulated against the map collision BVH, so it can bounce like the real
//! grenade does. Live projectiles are predicted from their current position and
//! velocity; the grenade currently held by the local player is predicted from
//! the eye position, view angles and movement speed before it is thrown.

use std::collections::HashMap;

use glam::Vec3 as GVec3;

use crate::config::Config;
use crate::features::{Feature, Frame, GrenadePredictionView};
use crate::game::{w2s, GrenadeKind, Snapshot, Vec3};
use crate::world::bvh::Bvh;

/// Simulation tick used by the game (`1 / 64`).
const TICK: f32 = 1.0 / 64.0;
/// Integration substep; CS2 runs two of these per tick.
const SUBTICK: f32 = 1.0 / 128.0;
/// Grenade gravity (`sv_gravity * 0.4`).
const GRAVITY: f32 = 320.0;
/// Bounce restitution, identical on every surface.
const BOUNCE: f32 = 0.45;
/// Below this speed a grenade that touched the ground comes to rest.
const STOP_SPEED: f32 = 20.0;
/// Hard cap for the simulation (a grenade never lives longer than this).
const MAX_SECONDS: f32 = 20.0;
/// One path sample every two ticks keeps the polyline smooth and bounded.
const SAMPLE_TICKS: usize = 2;
const MAX_POINTS: usize = 512;
/// Authored throw velocity (`m_flThrowVelocity`) times the native 0.9 factor.
const THROW_SPEED: f32 = 675.0;
/// `cos(weapon_molotov_maxdetonateslope)` (10 degrees).
const MOLOTOV_SLOPE_COS: f32 = 0.9848;
/// Entity scan is sampled at the game tick; keyed by entity address.
#[derive(Default)]
pub struct GrenadePredict {
    /// First time each live projectile was seen, used as its spawn timer.
    seen: HashMap<usize, f32>,
}

struct Prediction {
    time: f32,
    landing: GVec3,
    points: Vec<GVec3>,
}

impl Feature for GrenadePredict {
    fn name(&self) -> &'static str {
        "grenade_predict"
    }

    fn update(&mut self, config: &Config, world: &Snapshot, frame: &mut Frame) {
        if !config.grenade_predict_enabled || !world.in_game {
            self.seen.clear();
            return;
        }
        let Some(matrix) = &world.view_matrix else {
            self.seen.clear();
            return;
        };
        let (width, height) = projection_size(config);
        let collision = world.collision.as_deref();

        self.seen.retain(|entity, _| {
            world
                .grenades
                .iter()
                .any(|grenade| grenade.entity == *entity)
        });

        for grenade in &world.grenades {
            let first = *self.seen.entry(grenade.entity).or_insert(world.curtime);
            let elapsed = (world.curtime - first).max(0.0);
            let Some(limit) = remaining_limit(grenade.kind, elapsed) else {
                continue;
            };
            if limit <= 0.0 {
                continue;
            }
            let start = GVec3::new(grenade.position.x, grenade.position.y, grenade.position.z);
            let velocity = GVec3::new(grenade.velocity.x, grenade.velocity.y, grenade.velocity.z);
            let Some(prediction) = simulate(grenade.kind, start, velocity, collision, limit) else {
                continue;
            };
            push_view(
                frame,
                grenade.kind,
                matrix,
                width,
                height,
                prediction,
                elapsed,
            );
        }

        if let Some((kind, start, velocity, limit)) = held_throw(world, collision) {
            if let Some(prediction) = simulate(kind, start, velocity, collision, limit) {
                push_view(frame, kind, matrix, width, height, prediction, 0.0);
            }
        }
    }
}

/// Seconds left before detonation for a live projectile, or `None` once its
/// fuse has already elapsed.
fn remaining_limit(kind: GrenadeKind, elapsed: f32) -> Option<f32> {
    let limit = match kind {
        GrenadeKind::He | GrenadeKind::Flash => 1.5 - elapsed,
        GrenadeKind::Molotov => 2.0 - elapsed,
        GrenadeKind::Smoke | GrenadeKind::Decoy => MAX_SECONDS,
    };
    (limit > 0.0).then_some(limit.min(MAX_SECONDS))
}

/// Builds the initial position/velocity of the grenade the local player is
/// holding. Returns `None` when the local player does not hold a grenade.
fn held_throw(
    world: &Snapshot,
    collision: Option<&Bvh>,
) -> Option<(GrenadeKind, GVec3, GVec3, f32)> {
    let kind = GrenadeKind::from_item_index(world.local_weapon_id?)?;
    let eye = world.local_eye_position?;
    let angles = world.local_view_angles?;
    let player_velocity = world.local_velocity.unwrap_or(Vec3::ZERO);
    if !eye.is_finite() || !angles.x.is_finite() || !angles.y.is_finite() {
        return None;
    }

    let strength = throw_strength();
    // Native throw pitch bias: +10 degrees at level aim, tapering to zero at
    // straight up/down.
    let pitch = angles.x - (90.0 - angles.x.abs()) * 10.0 / 90.0;
    let pitch = pitch.to_radians();
    let yaw = angles.y.to_radians();
    let forward = GVec3::new(
        pitch.cos() * yaw.cos(),
        pitch.cos() * yaw.sin(),
        -pitch.sin(),
    )
    .normalize_or_zero();
    if forward == GVec3::ZERO {
        return None;
    }

    let mut source = GVec3::new(eye.x, eye.y, eye.z);
    source.z -= 12.0 * (1.0 - strength);
    let spawn = match collision {
        // Native: trace 22 u forward with a 2 u hull, spawn 6 u before the hit.
        Some(bvh) => match bvh.ray_cast(source.into(), forward.into(), 22.0) {
            Some((distance, _)) => source + forward * (distance as f32 - 6.0).max(0.0),
            None => source + forward * 16.0,
        },
        None => source + forward * 16.0,
    };

    let factor = if (strength - 0.5).abs() <= 0.1 {
        0.65
    } else {
        0.3 + 0.7 * strength
    };
    let speed = THROW_SPEED * factor;
    let inherited = GVec3::new(player_velocity.x, player_velocity.y, player_velocity.z) * 1.25;
    let limit = match kind {
        GrenadeKind::He | GrenadeKind::Flash => 1.5,
        GrenadeKind::Molotov => 2.0,
        GrenadeKind::Smoke | GrenadeKind::Decoy => MAX_SECONDS,
    };
    Some((kind, spawn, forward * speed + inherited, limit))
}

/// Throw strength from the physical mouse buttons: both = medium, right only =
/// underhand, otherwise full strength.
fn throw_strength() -> f32 {
    let left = crate::ui::input::mouse_button_down(1).unwrap_or(false);
    let right = crate::ui::input::mouse_button_down(3).unwrap_or(false);
    if left && right {
        0.5
    } else if right {
        0.0
    } else {
        1.0
    }
}

fn simulate(
    kind: GrenadeKind,
    start: GVec3,
    mut velocity: GVec3,
    collision: Option<&Bvh>,
    limit: f32,
) -> Option<Prediction> {
    if !start.is_finite() || !velocity.is_finite() {
        return None;
    }
    let limit = limit.clamp(TICK, MAX_SECONDS);
    let mut position = start;
    let mut points = vec![start];
    let mut time = 0.0f32;
    let mut tick = 0usize;
    let mut settled = false;

    while time < limit + 1e-4 && points.len() < MAX_POINTS {
        let mut impact = false;
        for _ in 0..2 {
            let new_z = velocity.z - GRAVITY * SUBTICK;
            let movement = GVec3::new(
                velocity.x * SUBTICK,
                velocity.y * SUBTICK,
                (velocity.z + new_z) * 0.5 * SUBTICK,
            );
            velocity.z = new_z;

            let distance = movement.length();
            if distance <= 1e-6 {
                continue;
            }
            let direction = movement / distance;
            if let Some(bvh) = collision {
                if let Some((hit, normal)) =
                    bvh.ray_cast(position.into(), direction.into(), distance as f64)
                {
                    let hit = hit as f32;
                    let mut normal: GVec3 = normal.into();
                    let point = position + direction * hit;
                    if normal.z < 0.0 {
                        normal = -normal;
                    }
                    // Keep the projectile on the side of the surface it came
                    // from instead of pushing it through the wall.
                    position = point - direction * 0.03125;
                    if kind == GrenadeKind::Molotov && normal.z >= MOLOTOV_SLOPE_COS {
                        impact = true;
                        break;
                    }
                    let normal_speed = velocity.dot(normal);
                    let mut bounced = (velocity - normal * (normal_speed * 2.0)) * BOUNCE;
                    if bounced.length() < STOP_SPEED {
                        bounced = GVec3::ZERO;
                        settled = true;
                    } else {
                        settled = false;
                    }
                    velocity = bounced;
                    continue;
                }
            }
            position += movement;
        }

        time += TICK;
        tick += 1;
        if tick.is_multiple_of(SAMPLE_TICKS) {
            points.push(position);
        }
        if impact {
            points.push(position);
            return Some(Prediction {
                time,
                landing: position,
                points,
            });
        }

        let detonate = match kind {
            GrenadeKind::He | GrenadeKind::Flash | GrenadeKind::Molotov => time >= limit - 1e-4,
            GrenadeKind::Smoke | GrenadeKind::Decoy => settled && tick.is_multiple_of(13),
        };
        if detonate {
            points.push(position);
            return Some(Prediction {
                time,
                landing: position,
                points,
            });
        }
    }

    points.push(position);
    Some(Prediction {
        time: time.min(limit),
        landing: position,
        points,
    })
}

fn push_view(
    frame: &mut Frame,
    kind: GrenadeKind,
    matrix: &crate::game::Matrix,
    width: f32,
    height: f32,
    prediction: Prediction,
    elapsed: f32,
) {
    let points = prediction
        .points
        .iter()
        .map(|point| {
            w2s::world_to_screen(
                matrix,
                Vec3 {
                    x: point.x,
                    y: point.y,
                    z: point.z,
                },
                width,
                height,
            )
            .map(|(x, y)| [x, y])
        })
        .collect();
    let landing = w2s::world_to_screen(
        matrix,
        Vec3 {
            x: prediction.landing.x,
            y: prediction.landing.y,
            z: prediction.landing.z,
        },
        width,
        height,
    )
    .map(|(x, y)| [x, y]);

    frame.grenade_predictions.push(GrenadePredictionView {
        kind,
        points,
        landing,
        seconds_left: prediction.time,
        total_seconds: elapsed + prediction.time,
    });
}

fn projection_size(config: &Config) -> (f32, f32) {
    match crate::ui::input::screen_size() {
        Some((width, height)) => (width as f32, height as f32),
        None => (config.screen_width as f32, config.screen_height as f32),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::geometry::aabb::Vec3 as GeometryVec3;
    use crate::world::geometry::mesh::Mesh;
    use crate::world::geometry::triangle::Triangle;

    fn floor_bvh() -> Bvh {
        let mut mesh = Mesh::new();
        mesh.push(Triangle::new(
            GeometryVec3::new(-5000.0, -5000.0, 0.0),
            GeometryVec3::new(5000.0, -5000.0, 0.0),
            GeometryVec3::new(0.0, 5000.0, 0.0),
        ));
        Bvh::from_mesh(&mesh)
    }

    #[test]
    fn grenade_kinds_map_both_ways() {
        for (index, kind) in [
            (43, GrenadeKind::Flash),
            (44, GrenadeKind::He),
            (45, GrenadeKind::Smoke),
            (46, GrenadeKind::Molotov),
            (48, GrenadeKind::Molotov),
            (47, GrenadeKind::Decoy),
        ] {
            assert_eq!(GrenadeKind::from_item_index(index), Some(kind));
            assert_eq!(kind.item_index(), if index == 48 { 46 } else { index });
        }
        assert_eq!(GrenadeKind::from_item_index(1), None);
    }

    fn wall_bvh() -> Bvh {
        let mut mesh = Mesh::new();
        mesh.push(Triangle::new(
            GeometryVec3::new(50.0, -500.0, 0.0),
            GeometryVec3::new(50.0, 500.0, 0.0),
            GeometryVec3::new(50.0, 500.0, 500.0),
        ));
        mesh.push(Triangle::new(
            GeometryVec3::new(50.0, -500.0, 0.0),
            GeometryVec3::new(50.0, 500.0, 500.0),
            GeometryVec3::new(50.0, -500.0, 500.0),
        ));
        Bvh::from_mesh(&mesh)
    }

    #[test]
    fn wall_stops_the_trajectory() {
        let bvh = wall_bvh();
        let prediction = simulate(
            GrenadeKind::He,
            GVec3::new(0.0, 0.0, 64.0),
            GVec3::new(600.0, 0.0, 120.0),
            Some(&bvh),
            1.5,
        )
        .unwrap();
        assert!(
            prediction.points.iter().all(|point| point.x < 50.1),
            "path passed the wall: {:?}",
            prediction
                .points
                .iter()
                .map(|p| p.x)
                .fold(f32::MIN, f32::max)
        );
    }

    #[test]
    fn he_detonates_at_its_fuse() {
        let prediction = simulate(
            GrenadeKind::He,
            GVec3::new(0.0, 0.0, 128.0),
            GVec3::new(0.0, 0.0, 0.0),
            None,
            1.5,
        )
        .unwrap();
        assert!((prediction.time - 1.5).abs() <= TICK + 1e-4);
        assert!(prediction.landing.z < 128.0);
        assert!(prediction.points.len() > 2);
    }

    #[test]
    fn floor_stops_a_smoke_and_it_detonates_at_rest() {
        let prediction = simulate(
            GrenadeKind::Smoke,
            GVec3::new(0.0, 0.0, 64.0),
            GVec3::new(0.0, 0.0, 0.0),
            Some(&floor_bvh()),
            5.0,
        )
        .unwrap();
        assert!(prediction.landing.z.abs() < 2.0);
        assert!(prediction.time > 0.0 && prediction.time < 5.0);
    }

    #[test]
    fn molotov_detonates_on_the_floor_immediately() {
        let prediction = simulate(
            GrenadeKind::Molotov,
            GVec3::new(0.0, 0.0, 64.0),
            GVec3::new(0.0, 0.0, -100.0),
            Some(&floor_bvh()),
            2.0,
        )
        .unwrap();
        assert!(prediction.landing.z.abs() < 2.0);
        assert!(prediction.time < 1.0);
    }
}
