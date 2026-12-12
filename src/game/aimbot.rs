//! Internal aimbot, ported from deadlocked's `cs2/features/aimbot.rs`.
//!
//! The external cheat converts the angle difference into relative mouse
//! deltas. ebolb lives inside CS2, so the same angle step is written
//! directly to the local pawn's `v_angle` (and `m_angEyeAngles`) once per game
//! tick. There is no mouse loop and no sensitivity scaling: both belong to the
//! uinput path that cannot exist in-process.

use std::mem::size_of;

use crate::config::{AimSettings, AimTargetingMode};
use crate::cs2::schema::AimOffsets;
use crate::features::aimbot::{angle_delta, angles_from_vector, angles_to_fov, vec2_clamp};
use crate::game::rcs::RcsState;
use crate::game::{Game, Snapshot, Vec2, Vec3};
use crate::platform;

/// `MESH_SKELETON_BONE_COUNT`; transforms are 32 bytes each.
const MAX_BONES: u8 = 96;

/// Smoothed angle step kept between ticks, mirroring the external `inertia`
/// field. Reset whenever the aimbot is inactive so it does not snap back.
#[derive(Clone, Debug, Default)]
pub struct AimbotState {
    step: Vec2,
    pub target: Option<usize>,
    /// Last aim punch (sniper zeroed, recoil doubled) used by the aimbot. Some
    /// builds briefly return a zero punch cache right after the first shot;
    /// keeping the previous value avoids aiming high for that tick, matching
    /// deadlocked's `Target::previous_aim_punch`.
    previous_aim_punch: Vec2,
}

impl AimbotState {
    pub fn reset(&mut self) {
        self.step = Vec2::ZERO;
        self.target = None;
        self.previous_aim_punch = Vec2::ZERO;
    }

    /// Clears only the per-tick aiming state, keeping the punch baseline so a
    /// frame without a target does not lose the stale-punch fallback.
    fn clear_target(&mut self) {
        self.step = Vec2::ZERO;
        self.target = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WeaponClass {
    Unknown,
    Knife,
    Pistol,
    Smg,
    Heavy,
    Shotgun,
    Rifle,
    Sniper,
    Grenade,
    Utility,
}

impl WeaponClass {
    pub(crate) fn from_index(index: i32) -> Self {
        match index {
            1 | 2 | 3 | 4 | 30 | 32 | 36 | 61 | 63 | 64 => Self::Pistol,
            17 | 19 | 23 | 24 | 26 | 33 | 34 => Self::Smg,
            25 | 27 | 29 | 35 => Self::Shotgun,
            14 | 28 => Self::Heavy,
            7 | 8 | 10 | 13 | 16 | 39 | 60 => Self::Rifle,
            9 | 11 | 38 | 40 => Self::Sniper,
            41 | 42 | 59 | 500..=526 => Self::Knife,
            43..=48 => Self::Grenade,
            31 | 49 | 57 => Self::Utility,
            _ => Self::Unknown,
        }
    }

    pub(crate) fn disallowed(self) -> bool {
        matches!(self, Self::Unknown | Self::Knife | Self::Grenade)
    }
}

impl Game<'_> {
    /// Selects the best target and writes a smoothed step towards it.
    ///
    /// Returns `false` when nothing was written. Only runs on the game thread:
    /// writing view angles from the polling thread would race the input system,
    /// and the bone reads would touch pointers the game may be updating.
    pub unsafe fn aimbot(
        &self,
        settings: &AimSettings,
        world: &Snapshot,
        state: &mut AimbotState,
        recoil: &mut RcsState,
    ) -> bool {
        if !self.game_thread {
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
        let Some(local_team) = world.local_team else {
            state.reset();
            return false;
        };
        let Some(view_angles) = self.read_angles(local_pawn, aim.view_angles) else {
            state.reset();
            return false;
        };
        let Some(eye_position) = self.eye_position(local_pawn, world, aim) else {
            state.reset();
            return false;
        };

        // A failed read is treated as "no shots fired yet"; a negative or
        // absurdly large value is almost certainly a stale/wrong offset and
        // must not disable aiming.
        let shots_fired = if aim.shots_fired > 0 {
            self.read_field::<i32>(local_pawn, aim.shots_fired)
                .unwrap_or(0)
                .max(0)
        } else {
            0
        };
        if shots_fired < settings.start_bullet && settings.start_bullet > 0 {
            state.reset();
            return false;
        }

        if settings.flash_check && aim.flash_duration > 0 {
            let flashed = self
                .read_field::<f32>(local_pawn, aim.flash_duration)
                .unwrap_or(0.0);
            // Treat clearly invalid reads (NaN, negative, or impossibly large)
            // as "not flashed" so a wrong offset cannot silence the aimbot.
            if flashed.is_finite() && flashed > 0.2 && flashed < 10.0 {
                state.reset();
                return false;
            }
        }

        // A failed weapon read must not disable aiming: the item chain is
        // optional and a knife/grenade filter is a nicety. Unknown items are
        // treated as ordinary guns, which still only changes view angles.
        let weapon_class = match self.weapon_item_index(local_pawn, aim) {
            Some(index) if index > 0 => WeaponClass::from_index(index),
            // A failed weapon read means we could not identify the weapon; treat
            // it as Unknown so it is filtered out rather than silently allowed.
            _ => WeaponClass::Unknown,
        };
        if weapon_class.disallowed() {
            state.reset();
            return false;
        }

        // Recoil punch used to compensate the angle. Snipers expose no usable
        // punch. If the cache transiently reads zero after the first shot, keep
        // the previous sample instead of dropping the compensation, exactly like
        // deadlocked's `previous_aim_punch` fallback.
        let raw_punch = self.aim_punch(local_pawn, aim);
        let aim_punch = if weapon_class == WeaponClass::Sniper {
            Vec2::ZERO
        } else {
            let punch = raw_punch * 2.0;
            if punch.length() == 0.0 && shots_fired > 1 {
                state.previous_aim_punch
            } else {
                punch
            }
        };
        state.previous_aim_punch = aim_punch;

        state.target = None;
        let prediction_time = settings.prediction_time.clamp(0.0, 0.25);
        let mut best: Option<(Vec2, f32, f32)> = None;
        // Only consider teammates when the user explicitly enabled it. Do not
        // silently fall back to friendlies when no enemy is in FOV, otherwise
        // the aimbot would lock onto allies (and through walls, because the
        // game's spotted flag is often set for teammates).
        let include_friendlies = settings.target_friendlies;

        for player in &world.players {
            if player.is_local {
                continue;
            }
            if !include_friendlies && player.team == local_team {
                continue;
            }
            let lead = if aim.velocity > 0 {
                self.read_field::<Vec3>(player.entity, aim.velocity)
                    .unwrap_or_default()
                    * prediction_time
            } else {
                Vec3::ZERO
            };

            // Try the configured bones first. If none of them resolves (stale
            // skeleton offsets, a model without the expected skeleton, ...),
            // fall back to the player's origin so the aimbot still acquires a
            // target instead of silently doing nothing.
            let mut bone_positions: Vec<Vec3> = Vec::new();
            for bone in &settings.bones {
                if let Some(bone_position) = self.bone_position(player.entity, *bone, aim) {
                    bone_positions.push(bone_position);
                }
            }
            if bone_positions.is_empty() {
                if let Some(position) = player.position {
                    bone_positions.push(position);
                }
            }

            // Without a BVH the spotted flag is the only visibility signal, so
            // it gates the whole player. With a BVH each bone is checked
            // individually below, like deadlocked: one visible bone must not
            // let the aimbot pick an occluded bone with a smaller FOV.
            if settings.visibility_check
                && self.collision_bvh.is_none()
                && !self.is_spotted(player.entity, aim)
            {
                continue;
            }

            let from = glam::Vec3::new(eye_position.x, eye_position.y, eye_position.z);
            for bone_position in &bone_positions {
                if settings.visibility_check {
                    if let Some(bvh) = self.collision_bvh.as_deref() {
                        let to = glam::Vec3::new(bone_position.x, bone_position.y, bone_position.z);
                        if !bvh.has_line_of_sight(from, to) {
                            continue;
                        }
                    }
                }

                let point = *bone_position + lead;
                if !point.is_finite() {
                    continue;
                }

                let distance = eye_position.distance(point);
                if !distance.is_finite() || distance <= 1.0 {
                    continue;
                }

                let target_angle = self.angle_to_target(eye_position, point, aim_punch);
                let fov = angles_to_fov(view_angles, target_angle);
                let fov_limit = settings.fov;
                if !fov.is_finite() || fov > fov_limit {
                    continue;
                }

                let better = match best {
                    None => true,
                    Some((_, best_fov, best_distance)) => match settings.targeting_mode {
                        AimTargetingMode::Fov => fov < best_fov,
                        AimTargetingMode::Distance => distance < best_distance,
                    },
                };
                if better {
                    best = Some((target_angle, fov, distance));
                    state.target = Some(player.entity);
                }
            }
        }

        let Some((target_angle, _fov, _distance)) = best else {
            state.clear_target();
            return false;
        };

        let delta = angle_delta(view_angles, target_angle);
        let smooth = (settings.smooth + 1.0).clamp(1.0, 20.0);
        // Per-axis angle tuning: pitch and yaw can be scaled separately, so a
        // vertical-only flick can be slowed down without changing horizontal
        // tracking.
        let desired = Vec2::new(
            delta.x / smooth * settings.pitch_scale.clamp(0.0, 2.0),
            delta.y / smooth * settings.yaw_scale.clamp(0.0, 2.0),
        );
        let alpha = 1.0 - settings.inertia.clamp(0.0, 1.0) * 0.5;
        state.step = state.step + (desired - state.step) * alpha;

        let mut next = view_angles + state.step;
        vec2_clamp(&mut next);
        if !next.x.is_finite() || !next.y.is_finite() {
            state.reset();
            return false;
        }

        let wrote = self.write_angles(local_pawn, aim, next);
        if wrote {
            // The aimbot and RCS write the same view-angle fields. Hand the
            // recoil controller the punch the aimbot just compensated so its
            // next tick does not see a stale baseline and apply a large jump.
            recoil.sync_punch(raw_punch, weapon_class, shots_fired);
        }
        wrote
    }

    pub(crate) unsafe fn angle_to_target(&self, eye: Vec3, point: Vec3, aim_punch: Vec2) -> Vec2 {
        let forward = point - eye;
        let length = forward.length();
        if !length.is_finite() || length <= f32::EPSILON {
            return Vec2::ZERO;
        }

        let mut angles = angles_from_vector(forward * (1.0 / length)) - aim_punch;
        vec2_clamp(&mut angles);
        angles
    }

    pub(crate) unsafe fn eye_position(
        &self,
        entity: usize,
        world: &Snapshot,
        aim: &AimOffsets,
    ) -> Option<Vec3> {
        let origin = world
            .players
            .iter()
            .find(|player| player.is_local)
            .and_then(|player| player.position)
            .or_else(|| self.origin(entity))?;

        let offset = self.read_field::<Vec3>(entity, aim.eye_offset)?;
        let eye = origin + offset;
        eye.is_finite().then_some(eye)
    }

    pub(crate) unsafe fn bone_position(
        &self,
        entity: usize,
        bone: u8,
        aim: &AimOffsets,
    ) -> Option<Vec3> {
        if bone >= MAX_BONES {
            return None;
        }

        let scene_node = platform::read_ptr(super::add(entity, aim.game_scene_node)?)?;
        let model_state = super::add(scene_node, aim.model_state)?;
        let skeleton = super::add(model_state, aim.skeleton_instance)?;
        if !self.readable(skeleton, size_of::<usize>()) {
            return None;
        }
        let bones = platform::read_ptr(skeleton)?;

        let address = bones.checked_add(bone as usize * 32)?;
        if !self.readable(address, size_of::<Vec3>()) {
            return None;
        }

        let position = platform::read::<Vec3>(address)?;
        position.is_finite().then_some(position)
    }

    pub(crate) unsafe fn weapon_item_index(&self, pawn: usize, aim: &AimOffsets) -> Option<i32> {
        let weapon_services = platform::read_ptr(super::add(pawn, self.offsets.weapon_services)?)?;
        let handle =
            platform::read::<u32>(super::add(weapon_services, self.offsets.active_weapon)?)?;
        let weapon = self.entity_from_handle(handle)?;

        // `m_AttributeManager` and `m_Item` are embedded structs in CS2, not
        // pointers (deadlocked reads them without dereferencing). Summing the
        // offsets lands directly on `m_iItemDefinitionIndex`. The field is a
        // 2-byte int, so reading 4 bytes would fold in `m_iEntityQuality`
        // and produce a bogus value.
        if aim.weapon_attribute_manager <= 0
            || aim.weapon_item <= 0
            || aim.weapon_item_definition_index <= 0
        {
            return None;
        }
        let index_address = super::add(
            weapon,
            aim.weapon_attribute_manager + aim.weapon_item + aim.weapon_item_definition_index,
        )?;
        if !self.readable(index_address, size_of::<u16>()) {
            return None;
        }
        Some(platform::read::<u16>(index_address)? as i32)
    }

    /// Uses the game's own spotted flag as a visibility approximation. A
    /// missing or unreadable field counts as visible so a schema change cannot
    /// silently disable the whole aimbot.
    pub(crate) unsafe fn is_spotted(&self, entity: usize, aim: &AimOffsets) -> bool {
        if aim.entity_spotted_state <= 0 {
            return true;
        }
        let state_off = aim.entity_spotted_state as usize;
        let base = match entity.checked_add(state_off) {
            Some(v) => v,
            None => return true,
        };

        // `m_entitySpottedState` is an embedded `EntitySpottedState_t`; both
        // child offsets come from the live schema, with fixed fallbacks.
        let spotted_off = if aim.spotted >= 0 {
            aim.spotted as usize
        } else {
            0x8
        };
        let mask_off = if aim.spotted_mask >= 0 {
            aim.spotted_mask as usize
        } else {
            0xc
        };

        let spotted = if self.readable(base + spotted_off, 1) {
            platform::read::<u8>(base + spotted_off).unwrap_or(0) != 0
        } else {
            true
        };
        let mask = if self.readable(base + mask_off, size_of::<u64>()) {
            platform::read::<u64>(base + mask_off).unwrap_or(0)
        } else {
            0
        };
        spotted || mask != 0
    }

    pub(crate) unsafe fn aim_punch(&self, pawn: usize, aim: &AimOffsets) -> Vec2 {
        if aim.aim_punch_services <= 0 {
            return Vec2::ZERO;
        }
        let Some(services_address) = super::add(pawn, aim.aim_punch_services) else {
            return Vec2::ZERO;
        };
        let Some(services) = platform::read_ptr(services_address) else {
            return Vec2::ZERO;
        };

        // The cache vector holds the accumulated per-shot punch the camera
        // uses. `m_predictableBaseAngle` is only the predictable component (and
        // is not a punch at all), so it must not drive compensation on its own;
        // keep it only as a fallback when the cache is unavailable.
        let predicted = self.read_angle_at(services, aim.predictable_base_angle);
        let cached = self.read_cached_punch(services, aim);
        cached.or(predicted).unwrap_or_default()
    }

    unsafe fn read_angle_at(&self, base: usize, offset: i32) -> Option<Vec2> {
        if offset <= 0 {
            return None;
        }
        let address = base.checked_add(offset as usize)?;
        if !self.readable(address, size_of::<Vec2>()) {
            return None;
        }
        let angle = platform::read::<Vec2>(address)?;
        if !angle.x.is_finite() || !angle.y.is_finite() {
            return None;
        }
        Some(angle)
    }

    unsafe fn read_cached_punch(&self, services: usize, aim: &AimOffsets) -> Option<Vec2> {
        if aim.aim_punch_cache <= 0 {
            return None;
        }
        let cache = services.checked_add(aim.aim_punch_cache as usize)?;
        if !self.readable(cache, 0x10) {
            return None;
        }

        let length = platform::read::<i32>(cache).unwrap_or(0);
        if length < 1 {
            return None;
        }

        let data = platform::read_ptr(cache + 0x08).unwrap_or(0);
        if data == 0 || data > usize::MAX - 50_000 {
            return None;
        }
        let address = data + (length as usize - 1) * 12;
        if !self.readable(address, size_of::<Vec2>()) {
            return None;
        }
        platform::read::<Vec2>(address)
    }

    unsafe fn read_angles(&self, entity: usize, offset: i32) -> Option<Vec2> {
        self.read_field::<Vec2>(entity, offset)
    }

    /// Reads the live `CCSGOInput::m_angViewAngles`.
    ///
    /// This is the angle the player is aiming at *now*, including mouse input
    /// processed since the last command. The pawn's `v_angle` is the
    /// server-reconciled copy, which lags behind by the network latency on
    /// official servers. Incremental features (RCS) must use this live angle as
    /// the base or every write drags the aim back to the delayed value.
    pub(crate) unsafe fn input_view_angles(&self) -> Option<Vec2> {
        let input = self.offsets.input?;
        let address = input.instance.checked_add(input.view_angles as usize)?;
        if !self.readable(address, size_of::<Vec2>()) {
            return None;
        }
        let angles = platform::read::<Vec2>(address)?;
        (angles.x.is_finite() && angles.y.is_finite()).then_some(angles)
    }

    pub(crate) unsafe fn read_field<T: Copy>(&self, entity: usize, offset: i32) -> Option<T> {
        let address = super::add(entity, offset)?;
        if !self.readable(address, size_of::<T>()) {
            return None;
        }
        platform::read::<T>(address)
    }

    pub(crate) unsafe fn write_angles(&self, pawn: usize, aim: &AimOffsets, angles: Vec2) -> bool {
        let mut wrote = false;
        for offset in [aim.view_angles, aim.eye_angles] {
            if offset <= 0 {
                continue;
            }
            let Some(address) = super::add(pawn, offset) else {
                continue;
            };
            if !self.readable(address, size_of::<Vec2>()) {
                continue;
            }
            if platform::write::<Vec2>(address, angles) {
                wrote = true;
            }
        }

        // The input system can rebuild `v_angle` from its own copy before the
        // next `CreateMove`, so update `CCSGOInput::m_angViewAngles` as well.
        if let Some(input) = self.offsets.input {
            if let Some(address) = input.instance.checked_add(input.view_angles as usize) {
                if self.readable(address, size_of::<Vec2>())
                    && platform::write::<Vec2>(address, angles)
                {
                    wrote = true;
                }
            }
        }

        wrote
    }
}

#[cfg(test)]
mod tests {
    use super::WeaponClass;

    #[test]
    fn classifies_weapon_indices() {
        assert_eq!(WeaponClass::from_index(-1), WeaponClass::Unknown);
        assert_eq!(WeaponClass::from_index(0), WeaponClass::Unknown);
        assert_eq!(WeaponClass::from_index(7), WeaponClass::Rifle);
        assert_eq!(WeaponClass::from_index(9), WeaponClass::Sniper);
        assert_eq!(WeaponClass::from_index(42), WeaponClass::Knife);
        assert_eq!(WeaponClass::from_index(500), WeaponClass::Knife);
        assert_eq!(WeaponClass::from_index(43), WeaponClass::Grenade);
        assert_eq!(WeaponClass::from_index(48), WeaponClass::Grenade);
    }

    #[test]
    fn disallows_non_shooting_weapons() {
        assert!(WeaponClass::Unknown.disallowed());
        assert!(WeaponClass::Knife.disallowed());
        assert!(WeaponClass::Grenade.disallowed());
        assert!(!WeaponClass::Sniper.disallowed());
        assert!(!WeaponClass::Rifle.disallowed());
    }
}
