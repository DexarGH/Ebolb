//! Internal triggerbot and the `CreateMove` firing hook.
//!
//! Deadlocked presses a physical mouse button through evdev. An in-process
//! cheat cannot do that, so this port sets `IN_ATTACK` on the current
//! `CUserCmd` instead. `CCSGOInput::CreateMove` copies `CUserCmd::m_nButtons`
//! (`+0x60`) and the changed mask (`+0x68`) into the base command before the
//! game consumes them, so the button is written before the original runs.
//!
//! The hook is installed in place on the `CCSGOInput` vtable (index 6 on the
//! current Linux build, found again through a signature). The triggerbot state
//! machine runs on the normal tick and publishes a single atomic "hold fire"
//! flag; the hook only reads that flag, so it never takes the `SHARED` mutex.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::config::{TriggerbotAfterShotMode, TriggerbotHeadMode, TriggerbotSettings};
use crate::core::platform;
use crate::cs2::schema::AimOffsets;
use crate::features::combat::aimbot::WeaponClass;
use crate::features::combat::aimbot_math::{angle_delta, angles_to_fov, vec2_clamp};
use crate::game::{add, Game, Snapshot, Vec2, Vec3, MAX_HEALTH};

/// Skeleton index of the head bone (same table as deadlocked).
const HEAD_BONE: u8 = 7;
/// Angular window, in degrees, in which the head counts as realistically
/// reachable for the `smart` mode. Beyond it the body is accepted instead.
const SMART_HEAD_WINDOW: f32 = 1.5;
/// Punch magnitude, in degrees, at or below which the recoil is considered to
/// have settled for the `smart` after-shot mode.
const RECOIL_RESET_EPSILON: f32 = 0.02;
/// Safety cap so `smart` never blocks forever when the punch read is stale or
/// the weapon exposes no recoil at all.
const RECOIL_RESET_TIMEOUT: Duration = Duration::from_millis(1_000);

/// Approximate hitbox radii in game units. They translate a world distance into
/// the angular cone that still counts as "on the model", shared by the target
/// resolver, the head check and micro adjust.
const HEAD_HITBOX_RADIUS: f32 = 4.0;
const NECK_HITBOX_RADIUS: f32 = 5.0;
const BODY_HITBOX_RADIUS: f32 = 8.0;

// TRIGGER DEBUG (remove): set `EBOLB_TRIGGER_DEBUG=1` to log the gate that
// blocks firing and the geometry-vs-engine target disagreement. The whole
// function and its call sites are isolated so they can be deleted cleanly.
fn trigger_debug(message: impl AsRef<str>) {
    use std::sync::{Mutex, OnceLock};

    static ENABLED: OnceLock<bool> = OnceLock::new();
    let enabled = *ENABLED
        .get_or_init(|| std::env::var_os("EBOLB_TRIGGER_DEBUG").is_some_and(|value| value != "0"));
    if !enabled {
        return;
    }

    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let now = Instant::now();
    let Ok(mut last) = LAST.lock() else {
        return;
    };
    if last.is_some_and(|previous| now.saturating_duration_since(previous) < Duration::from_secs(1))
    {
        return;
    }
    *last = Some(now);
    crate::core::logging::info(format!("triggerbot: {}", message.as_ref()));
}

/// A target resolved under the crosshair. Geometry is the primary source; the
/// game's `m_iIDEntIndex` is only a fallback when geometry finds nothing.
#[derive(Clone, Copy, Debug)]
struct TargetHit {
    entity: usize,
    fov: f32,
    distance: f32,
    bone: u8,
    /// True when the resolved bone is the head, so head mode can trust it.
    head: bool,
}

/// Gate that blocks the next shot after a fired one. Kept separate from the
/// per-shot fields so losing the target (which calls `reset_shot`) does not
/// restart the recoil recovery from scratch.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum AfterShotGate {
    /// No wait: the next shot may start immediately.
    #[default]
    Ready,
    /// `constant` mode: blocked until this instant.
    Until(Instant),
    /// `smart` mode: blocked until the recoil punch settles. `seen` becomes
    /// true once the punch is observed rising, so a stale zero read right after
    /// the shot does not immediately unblock firing. `fired_at` bounds the wait.
    Recoil { fired_at: Instant, seen: bool },
}

/// Per-tick triggerbot state, mirroring deadlocked's `Triggerbot`.
#[derive(Clone, Debug)]
pub struct TriggerbotState {
    shot_start: Option<Instant>,
    shot_end: Option<Instant>,
    target: Option<usize>,
    mouse_down: bool,
    shot_duration: Duration,
    /// Entity whose visibility is currently being tracked. This can outlive the
    /// crosshair target: the delay is measured from the moment the enemy became
    /// visible, not from the moment the crosshair landed on them.
    visible_target: Option<usize>,
    /// When `visible_target` first became visible. Cleared while occluded, so a
    /// fresh peek restarts the delay.
    visible_since: Option<Instant>,
    /// Whether the first shot of the current visibility window already used the
    /// visibility onset as its delay origin. Later shots fall back to a fresh
    /// delay so a visible target is not sprayed continuously.
    reaction_delay_consumed: bool,
    /// After-shot gate (see [`AfterShotGate`]).
    after_shot: AfterShotGate,
}

impl Default for TriggerbotState {
    fn default() -> Self {
        Self {
            shot_start: None,
            shot_end: None,
            target: None,
            mouse_down: false,
            shot_duration: Duration::ZERO,
            visible_target: None,
            visible_since: None,
            reaction_delay_consumed: false,
            after_shot: AfterShotGate::Ready,
        }
    }
}

impl TriggerbotState {
    pub fn reset(&mut self) {
        self.reset_shot();
        self.clear_visibility();
        self.after_shot = AfterShotGate::Ready;
    }

    /// Entity currently under the crosshair, or the last one whose visibility
    /// is being tracked. Used by the debug HUD.
    pub fn target(&self) -> Option<usize> {
        self.target.or(self.visible_target)
    }

    /// Clears the firing state but keeps the visibility tracking, so the delay
    /// still reflects how long the enemy has been visible after the crosshair
    /// briefly leaves them.
    pub(crate) fn reset_shot(&mut self) {
        self.shot_start = None;
        self.shot_end = None;
        self.target = None;
        self.mouse_down = false;
        self.shot_duration = Duration::ZERO;
        self.reaction_delay_consumed = false;
    }

    /// Drops the visibility tracking entirely (feature disabled, menu open, or
    /// there is no local pawn to check line of sight from).
    pub fn clear_visibility(&mut self) {
        self.visible_target = None;
        self.visible_since = None;
        self.reaction_delay_consumed = false;
    }

    /// True while the hook should keep `IN_ATTACK` down.
    pub fn is_firing(&self) -> bool {
        self.mouse_down
    }

    /// Arms the after-shot gate when a shot is fired. `fired_at` is when
    /// `IN_ATTACK` went down and `shot_end` is when it will be released.
    fn begin_after_shot(
        &mut self,
        settings: &TriggerbotSettings,
        fired_at: Instant,
        shot_end: Instant,
    ) {
        self.after_shot = match settings.after_shot_mode {
            TriggerbotAfterShotMode::Off => AfterShotGate::Ready,
            TriggerbotAfterShotMode::Constant => {
                AfterShotGate::Until(shot_end + Duration::from_millis(settings.after_shot_delay_ms))
            }
            TriggerbotAfterShotMode::Smart => AfterShotGate::Recoil {
                fired_at,
                seen: false,
            },
        };
    }

    /// Returns whether the after-shot gate permits starting a new shot, and
    /// advances the gate as timers expire and the recoil settles.
    fn after_shot_ready(&mut self, now: Instant, punch: f32) -> bool {
        match self.after_shot {
            AfterShotGate::Ready => true,
            AfterShotGate::Until(until) => {
                if now >= until {
                    self.after_shot = AfterShotGate::Ready;
                    true
                } else {
                    false
                }
            }
            AfterShotGate::Recoil { fired_at, seen } => {
                // Require the punch to rise first: the cache can briefly read
                // zero right after the shot, and that must not open the gate.
                let seen = seen || punch > RECOIL_RESET_EPSILON;
                let settled = seen && punch <= RECOIL_RESET_EPSILON;
                let timed_out = now.saturating_duration_since(fired_at) >= RECOIL_RESET_TIMEOUT;
                if settled || timed_out {
                    self.after_shot = AfterShotGate::Ready;
                    true
                } else {
                    self.after_shot = AfterShotGate::Recoil { fired_at, seen };
                    false
                }
            }
        }
    }

    /// Holds `IN_ATTACK` for one shot and arms the after-shot gate.
    fn start_shot(&mut self, settings: &TriggerbotSettings, now: Instant) {
        self.shot_duration = Duration::from_millis(settings.shot_duration_ms);
        self.mouse_down = true;
        self.shot_start = None;
        let shot_end = now + self.shot_duration;
        self.shot_end = Some(shot_end);
        self.begin_after_shot(settings, now, shot_end);
    }
}

impl Game<'_> {
    /// Runs the triggerbot state machine and returns whether `IN_ATTACK`
    /// should be held on the next command.
    pub unsafe fn triggerbot(
        &self,
        settings: &TriggerbotSettings,
        world: &Snapshot,
        state: &mut TriggerbotState,
    ) -> bool {
        if !self.game_thread {
            state.reset();
            return false;
        }

        let now = Instant::now();
        // Advance the previous shot before looking for a target, so a held
        // button is released even when the crosshair leaves the enemy.
        if state.shot_start.is_some_and(|shot_start| now >= shot_start) {
            state.start_shot(settings, now);
        }
        if state.shot_end.is_some_and(|shot_end| now >= shot_end) {
            state.mouse_down = false;
            state.shot_end = None;
        }

        let Some(aim) = self.offsets.aim.as_ref().filter(|aim| aim.is_ready()) else {
            state.reset_shot();
            return false;
        };
        let Some(local_pawn) = world.local_pawn else {
            state.reset_shot();
            return false;
        };
        let Some(local_team) = world.local_team else {
            state.reset_shot();
            return false;
        };

        if !self.trigger_checks(settings, local_pawn, local_team, aim) {
            trigger_debug("blocked: trigger_checks (flash/scope/velocity/clip)");
            state.reset_shot();
            return false;
        }

        // Advance the after-shot gate every tick, including while the shot is
        // still held, so `smart` can observe the recoil rise and settle even
        // when it recovers before `IN_ATTACK` is released.
        let after_shot_ready =
            state.after_shot_ready(now, self.aim_punch(local_pawn, aim).length());

        let Some(hit) = self.resolve_crosshair_target(settings, local_pawn, local_team, world, aim)
        else {
            trigger_debug("blocked: no target under crosshair (geometry + m_iIDEntIndex)");
            state.reset_shot();
            return false;
        };
        let target = hit.entity;

        if settings.micro_adjust {
            let adjusted = self.micro_adjust_to_head(settings, local_pawn, target, world, aim);
            trigger_debug(format!(
                "micro_adjust target={target:#x} bone={} fov={:.2} adjusted={adjusted}",
                hit.bone, hit.fov
            ));
        }
        if !self.head_mode_allows(settings, local_pawn, target, world, aim) {
            trigger_debug(format!(
                "blocked: head_mode={} target={target:#x} head={} fov={:.2}",
                settings.head_mode.as_str(),
                hit.head,
                hit.fov
            ));
            state.reset_shot();
            return false;
        }

        if state.target.is_some_and(|previous| previous != target) {
            state.reset_shot();
        }
        state.target = Some(target);

        // The visibility tracker normally points at the crosshair target, but
        // keep this consistent if the state was reset between polls.
        if state.visible_target != Some(target) {
            state.visible_target = Some(target);
            state.visible_since = None;
            state.reaction_delay_consumed = false;
        }

        // The enemy is under the crosshair but occluded: the delay has not
        // started yet, so cancel any pending shot and wait for them to peek.
        let Some(visible_since) = state.visible_since else {
            trigger_debug(format!("blocked: target={target:#x} is not visible"));
            state.shot_start = None;
            state.shot_end = None;
            state.mouse_down = false;
            return false;
        };

        if state.shot_start.is_none() && state.shot_end.is_none() {
            // Wait out the after-shot window before scheduling the next shot.
            // `smart` keeps returning false here until the punch settles.
            if !after_shot_ready {
                trigger_debug("blocked: after-shot gate");
                return false;
            }
            state.shot_duration = Duration::from_millis(settings.shot_duration_ms);
            // The first shot of this visibility window is measured from the
            // moment the enemy became visible, so it can fire immediately if
            // the delay already elapsed while the crosshair was elsewhere.
            // Later shots use a fresh delay so a visible target is not sprayed.
            let origin = if state.reaction_delay_consumed {
                now
            } else {
                visible_since
            };
            let fire_at = origin + sample_delay(settings.delay_min_ms, settings.delay_max_ms);
            state.reaction_delay_consumed = true;
            if now >= fire_at {
                state.start_shot(settings, now);
            } else {
                state.shot_start = Some(fire_at);
            }
        }

        state.mouse_down
    }

    /// Samples target visibility on every tick, including the polling tick.
    ///
    /// The delay is measured from the moment the enemy became visible, so the
    /// check cannot only run when the crosshair is already on them. This keeps
    /// tracking the last target while the crosshair moves off and resumes the
    /// same timestamp when it returns.
    pub unsafe fn triggerbot_visibility(
        &self,
        settings: &TriggerbotSettings,
        world: &Snapshot,
        state: &mut TriggerbotState,
    ) {
        let now = Instant::now();
        let Some(aim) = self.offsets.aim.as_ref().filter(|aim| aim.is_ready()) else {
            state.clear_visibility();
            return;
        };
        let Some(local_pawn) = world.local_pawn else {
            state.clear_visibility();
            return;
        };
        let Some(local_team) = world.local_team else {
            state.clear_visibility();
            return;
        };

        if let Some(entity) = state.visible_target {
            if self.trigger_target_valid(settings, entity, local_team, world.is_ffa, aim) {
                if self.trigger_target_visible(local_pawn, entity, world, aim) {
                    if state.visible_since.is_none() {
                        state.visible_since = Some(now);
                        state.reaction_delay_consumed = false;
                    }
                } else {
                    state.visible_since = None;
                }
            } else {
                state.visible_target = None;
                state.visible_since = None;
                state.reaction_delay_consumed = false;
            }
        }

        let Some(hit) = self.resolve_crosshair_target(settings, local_pawn, local_team, world, aim)
        else {
            return;
        };
        let target = hit.entity;
        if state.visible_target != Some(target) {
            state.visible_target = Some(target);
            state.visible_since = self
                .trigger_target_visible(local_pawn, target, world, aim)
                .then_some(now);
            state.reaction_delay_consumed = false;
        }
    }

    /// Checks whether line of sight to the target's skeleton is clear. Uses the
    /// map BVH when available and falls back to the game's spotted flag.
    unsafe fn trigger_target_visible(
        &self,
        local_pawn: usize,
        target: usize,
        world: &Snapshot,
        aim: &AimOffsets,
    ) -> bool {
        let Some(bvh) = self.collision_bvh.as_deref() else {
            return self.is_spotted(target, aim);
        };
        let Some(eye) = self.eye_position(local_pawn, world, aim) else {
            return self.is_spotted(target, aim);
        };
        let from = glam::Vec3::new(eye.x, eye.y, eye.z);

        // Head, neck and chest: any one of them is enough to call the enemy
        // visible, so a body peek is not delayed until the head clears cover.
        let mut resolved = false;
        for bone in [HEAD_BONE, 6, 5] {
            let Some(position) = self.bone_position(target, bone, aim) else {
                continue;
            };
            resolved = true;
            let to = glam::Vec3::new(position.x, position.y, position.z);
            if bvh.has_line_of_sight(from.into(), to.into()) {
                return true;
            }
        }

        if resolved {
            false
        } else {
            self.is_spotted(target, aim)
        }
    }

    unsafe fn trigger_checks(
        &self,
        settings: &TriggerbotSettings,
        local_pawn: usize,
        _local_team: u8,
        aim: &AimOffsets,
    ) -> bool {
        if settings.flash_check && aim.flash_duration > 0 {
            let flashed = self
                .read_field::<f32>(local_pawn, aim.flash_duration)
                .unwrap_or(0.0);
            if flashed.is_finite() && flashed > 0.2 && flashed < 10.0 {
                return false;
            }
        }

        let weapon_class = self
            .weapon_item_index(local_pawn, aim)
            .map(WeaponClass::from_index)
            .unwrap_or(WeaponClass::Unknown);

        if settings.scope_check && weapon_class == WeaponClass::Sniper && aim.is_scoped > 0 {
            let scoped = self
                .read_field::<u8>(local_pawn, aim.is_scoped)
                .unwrap_or(0);
            if scoped == 0 {
                return false;
            }
        }

        if settings.velocity_check && aim.velocity > 0 {
            let velocity = self
                .read_field::<Vec3>(local_pawn, aim.velocity)
                .unwrap_or_default();
            if velocity.length() > settings.velocity_threshold {
                return false;
            }
        }

        if aim.clip1 > 0 {
            if let Some(weapon) = self.active_weapon(local_pawn) {
                let clip = self.read_field::<i32>(weapon, aim.clip1).unwrap_or(1);
                if clip <= 0 {
                    return false;
                }
            }
        }

        true
    }

    unsafe fn active_weapon(&self, pawn: usize) -> Option<usize> {
        let weapon_services = platform::read_ptr(add(pawn, self.offsets.weapon_services)?)?;
        let handle = platform::read::<u32>(add(weapon_services, self.offsets.active_weapon)?)?;
        self.entity_from_handle(handle)
    }

    unsafe fn crosshair_target(&self, local_pawn: usize, aim: &AimOffsets) -> Option<usize> {
        if aim.crosshair_entity <= 0 {
            return None;
        }
        let index = self.read_field::<i32>(local_pawn, aim.crosshair_entity)?;
        if index <= 0 {
            return None;
        }
        // `m_iIDEntIndex` is an entity index, not a handle: resolve it through
        // the entity chunks directly instead of the handle validation path.
        self.entity_from_index(index)
    }

    /// Live view angle: the input angle is fresher than the pawn's delayed
    /// `v_angle`, which is what the engine traces with when it fills
    /// `m_iIDEntIndex`.
    unsafe fn aim_view_angles(
        &self,
        local_pawn: usize,
        world: &Snapshot,
        aim: &AimOffsets,
    ) -> Option<Vec2> {
        self.input_view_angles()
            .or(world.local_view_angles)
            .or_else(|| self.read_field::<Vec2>(local_pawn, aim.view_angles))
    }

    /// Resolves the player under the crosshair from geometry first, then falls
    /// back to the game's `m_iIDEntIndex`.
    ///
    /// Geometry is the source of truth so micro adjust and the firing gate use
    /// the same math: the engine field can lag a frame behind a freshly written
    /// angle, which previously made the triggerbot refuse to fire after the
    /// crosshair had already snapped onto the head.
    unsafe fn resolve_crosshair_target(
        &self,
        settings: &TriggerbotSettings,
        local_pawn: usize,
        local_team: u8,
        world: &Snapshot,
        aim: &AimOffsets,
    ) -> Option<TargetHit> {
        let view_angles = self.aim_view_angles(local_pawn, world, aim)?;
        let eye = self.eye_position(local_pawn, world, aim)?;
        let include_friendlies = settings.target_friendlies || world.is_ffa;

        let mut candidates: Vec<TargetHit> = Vec::new();
        for player in &world.players {
            if player.is_local {
                continue;
            }
            if !include_friendlies && player.team == local_team {
                continue;
            }
            if !self.trigger_target_valid(settings, player.entity, local_team, world.is_ffa, aim) {
                continue;
            }

            // Head, neck, chest, mirroring the visibility check's bone set.
            // Every bone the crosshair is inside becomes a candidate so an
            // occluded head can still fall through to a visible chest.
            for (bone, radius) in [
                (HEAD_BONE, HEAD_HITBOX_RADIUS),
                (6, NECK_HITBOX_RADIUS),
                (5, BODY_HITBOX_RADIUS),
            ] {
                let Some(position) = self.bone_position(player.entity, bone, aim) else {
                    continue;
                };
                let distance = eye.distance(position);
                if !distance.is_finite() || distance <= 1.0 {
                    continue;
                }
                let target_angle = self.angle_to_target(eye, position, Vec2::ZERO);
                let fov = angles_to_fov(view_angles, target_angle);
                if !within_hitbox(fov, distance, radius) {
                    continue;
                }
                candidates.push(TargetHit {
                    entity: player.entity,
                    fov,
                    distance,
                    bone,
                    head: bone == HEAD_BONE,
                });
            }
        }

        candidates.sort_by(|a, b| a.fov.total_cmp(&b.fov));
        for hit in &candidates {
            if self.bone_visible(local_pawn, hit.entity, hit.bone, world, aim) {
                trigger_debug(format!(
                    "geometry target={:#x} bone={} fov={:.2} dist={:.0}",
                    hit.entity, hit.bone, hit.fov, hit.distance
                ));
                return Some(*hit);
            }
        }

        // Geometry found nothing (or everything was occluded). Keep the game
        // field as a safety net so behaviour only improves when it is missing.
        let target = self.crosshair_target(local_pawn, aim)?;
        if !self.trigger_target_valid(settings, target, local_team, world.is_ffa, aim) {
            return None;
        }
        trigger_debug(format!(
            "geometry empty; falling back to m_iIDEntIndex={target:#x}"
        ));
        let (fov, distance) = self
            .head_aim(local_pawn, target, world, aim)
            .map(|(_, fov, distance)| (fov, distance))
            .unwrap_or((0.0, 0.0));
        Some(TargetHit {
            entity: target,
            fov,
            distance,
            bone: HEAD_BONE,
            head: true,
        })
    }

    /// Line of sight from the local eye to a specific bone.
    unsafe fn bone_visible(
        &self,
        local_pawn: usize,
        target: usize,
        bone: u8,
        world: &Snapshot,
        aim: &AimOffsets,
    ) -> bool {
        let Some(bvh) = self.collision_bvh.as_deref() else {
            return self.is_spotted(target, aim);
        };
        let Some(eye) = self.eye_position(local_pawn, world, aim) else {
            return self.is_spotted(target, aim);
        };
        let Some(position) = self.bone_position(target, bone, aim) else {
            return self.is_spotted(target, aim);
        };
        bvh.has_line_of_sight(
            glam::Vec3::new(eye.x, eye.y, eye.z).into(),
            glam::Vec3::new(position.x, position.y, position.z).into(),
        )
    }

    unsafe fn entity_from_index(&self, index: i32) -> Option<usize> {
        if index <= 0 {
            return None;
        }
        let index = index as usize;
        let chunk_index = index / crate::cs2::IDENTITIES_PER_CHUNK;
        if chunk_index >= crate::cs2::ENTITY_CHUNKS {
            return None;
        }
        let list = self.entity_list()?;
        let readable = platform::readable_ranges();
        if !platform::contains_readable(
            &readable,
            list,
            crate::cs2::ENTITY_CHUNKS * std::mem::size_of::<usize>(),
        ) {
            return None;
        }
        let chunk = platform::read::<usize>(list + chunk_index * std::mem::size_of::<usize>())?;
        if !platform::contains_readable(
            &readable,
            chunk,
            crate::cs2::IDENTITIES_PER_CHUNK * crate::cs2::ENTITY_IDENTITY_SIZE,
        ) {
            return None;
        }
        let identity =
            chunk + (index % crate::cs2::IDENTITIES_PER_CHUNK) * crate::cs2::ENTITY_IDENTITY_SIZE;
        let entity = platform::read_ptr(identity + crate::cs2::IDENTITY_ENTITY)?;
        if !platform::contains_readable(&readable, entity, 1) {
            return None;
        }
        Some(entity)
    }

    unsafe fn trigger_target_valid(
        &self,
        settings: &TriggerbotSettings,
        target: usize,
        local_team: u8,
        is_ffa: bool,
        _aim: &AimOffsets,
    ) -> bool {
        let Some(health) = self.read_field::<i32>(target, self.offsets.health) else {
            return false;
        };
        let Some(team) = self.read_field::<u8>(target, self.offsets.team) else {
            return false;
        };
        let Some(life) = self.read_field::<u8>(target, self.offsets.life_state) else {
            return false;
        };
        if !(1..=MAX_HEALTH).contains(&health) || life != 0 || !(2..=3).contains(&team) {
            return false;
        }
        settings.target_friendlies || is_ffa || team != local_team
    }

    /// Angle to the head, the current FOV distance to it and the distance
    /// between the eye and the head.
    unsafe fn head_aim(
        &self,
        local_pawn: usize,
        target: usize,
        world: &Snapshot,
        aim: &AimOffsets,
    ) -> Option<(Vec2, f32, f32)> {
        let eye = self.eye_position(local_pawn, world, aim)?;
        let head = self.bone_position(target, HEAD_BONE, aim)?;
        let view_angles = self.aim_view_angles(local_pawn, world, aim)?;
        let target_angle = self.angle_to_target(eye, head, Vec2::ZERO);
        let fov = angles_to_fov(view_angles, target_angle);
        let distance = eye.distance(head);
        if !distance.is_finite() || distance <= 1.0 {
            return None;
        }
        Some((target_angle, fov, distance))
    }

    unsafe fn crosshair_on_head(
        &self,
        local_pawn: usize,
        target: usize,
        world: &Snapshot,
        aim: &AimOffsets,
    ) -> bool {
        let Some((_, fov, distance)) = self.head_aim(local_pawn, target, world, aim) else {
            return false;
        };
        within_hitbox(fov, distance, HEAD_HITBOX_RADIUS)
    }

    /// Line of sight to the head specifically. The generic visibility check
    /// accepts any of head/neck/chest, which is too loose for snapping the
    /// crosshair onto the head.
    unsafe fn head_visible(
        &self,
        local_pawn: usize,
        target: usize,
        world: &Snapshot,
        aim: &AimOffsets,
    ) -> bool {
        self.bone_visible(local_pawn, target, HEAD_BONE, world, aim)
    }

    /// Snaps the view angles onto the head when the crosshair is only a few
    /// pixels away. The correction is limited by `micro_adjust_fov` and stepped
    /// over several ticks according to `micro_adjust_smooth`. Returns whether
    /// angles were written.
    unsafe fn micro_adjust_to_head(
        &self,
        settings: &TriggerbotSettings,
        local_pawn: usize,
        target: usize,
        world: &Snapshot,
        aim: &AimOffsets,
    ) -> bool {
        if !self.game_thread {
            return false;
        }
        let Some((target_angle, fov, _distance)) = self.head_aim(local_pawn, target, world, aim)
        else {
            return false;
        };
        if !(0.0..=settings.micro_adjust_fov).contains(&fov)
            || !self.head_visible(local_pawn, target, world, aim)
        {
            return false;
        }

        let smooth = (settings.micro_adjust_smooth + 1.0).clamp(1.0, 20.0);
        let next = if smooth <= 1.0 {
            target_angle
        } else {
            match self.aim_view_angles(local_pawn, world, aim) {
                Some(view_angles) => {
                    let delta = angle_delta(view_angles, target_angle);
                    let mut next = view_angles + delta / smooth;
                    vec2_clamp(&mut next);
                    if !next.x.is_finite() || !next.y.is_finite() {
                        return false;
                    }
                    next
                }
                None => target_angle,
            }
        };
        // Publish the command angle too, so the firing `CreateMove` carries the
        // corrected angle in the same tick instead of firing along the old one.
        crate::game::control::angles::commit_angles(
            self,
            local_pawn,
            aim,
            next,
            crate::game::control::angles::CommitMode::Command {
                preserve_mouse: false,
            },
        )
    }

    /// Whether the head mode permits firing on the target under the crosshair.
    /// `micro_adjust_to_head` runs first, so a successful adjustment makes the
    /// crosshair read as being on the head.
    unsafe fn head_mode_allows(
        &self,
        settings: &TriggerbotSettings,
        local_pawn: usize,
        target: usize,
        world: &Snapshot,
        aim: &AimOffsets,
    ) -> bool {
        match settings.head_mode {
            TriggerbotHeadMode::Off => true,
            TriggerbotHeadMode::On => self.crosshair_on_head(local_pawn, target, world, aim),
            TriggerbotHeadMode::Smart => {
                if self.crosshair_on_head(local_pawn, target, world, aim) {
                    return true;
                }
                // A body shot that finishes the target is always acceptable.
                if self.body_shot_lethal(local_pawn, target, aim) {
                    return true;
                }
                // Otherwise prefer waiting for the head when it is visible and
                // close enough to reach; fall back to the body when it is not.
                let Some((_, fov, distance)) = self.head_aim(local_pawn, target, world, aim) else {
                    return true;
                };
                let head_radius_fov = hitbox_fov_radius(HEAD_HITBOX_RADIUS, distance);
                let reachable = self.head_visible(local_pawn, target, world, aim)
                    && fov <= head_radius_fov + SMART_HEAD_WINDOW;
                !reachable
            }
        }
    }

    /// Approximate whether one body shot with the current weapon kills the
    /// target. Values are conservative on purpose: `smart` only falls back to
    /// the body for shots that are very likely to finish the kill.
    unsafe fn body_shot_lethal(&self, local_pawn: usize, target: usize, aim: &AimOffsets) -> bool {
        let Some(health) = self.read_field::<i32>(target, self.offsets.health) else {
            return false;
        };
        if health <= 0 {
            return false;
        }
        let class = self
            .weapon_item_index(local_pawn, aim)
            .map(WeaponClass::from_index)
            .unwrap_or(WeaponClass::Unknown);
        let body_damage = match class {
            WeaponClass::Sniper => 100,
            WeaponClass::Rifle | WeaponClass::Heavy => 30,
            WeaponClass::Shotgun => 25,
            WeaponClass::Smg | WeaponClass::Pistol => 22,
            _ => 0,
        };
        health <= body_damage
    }
}

/// Angular radius, in degrees, of a hitbox of `radius_units` at `distance`.
fn hitbox_fov_radius(radius_units: f32, distance: f32) -> f32 {
    if !distance.is_finite() || distance <= 1.0 {
        return 0.0;
    }
    (radius_units / distance).atan().to_degrees()
}

/// Whether an angular error `fov` still falls on a hitbox of `radius_units`
/// seen from `distance`.
fn within_hitbox(fov: f32, distance: f32, radius_units: f32) -> bool {
    distance > 1.0 && fov.is_finite() && fov <= hitbox_fov_radius(radius_units, distance)
}

fn sample_delay(min_ms: u64, max_ms: u64) -> Duration {
    let min = min_ms.min(max_ms);
    let max = min_ms.max(max_ms);
    if max == min {
        return Duration::from_millis(min);
    }
    let span = max - min + 1;
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.subsec_nanos() as u64)
        .unwrap_or(0);
    // xorshift keeps the delay from being identical on every shot without
    // pulling in a random-number crate.
    let mut value = seed | 1;
    value ^= value << 13;
    value ^= value >> 7;
    value ^= value << 17;
    Duration::from_millis(min + value % span)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delay_stays_in_range() {
        for _ in 0..100 {
            let delay = sample_delay(100, 200);
            assert!(delay >= Duration::from_millis(100));
            assert!(delay <= Duration::from_millis(200));
        }
        assert_eq!(sample_delay(50, 50), Duration::from_millis(50));
        let reversed = sample_delay(200, 100);
        assert!(reversed >= Duration::from_millis(100));
        assert!(reversed <= Duration::from_millis(200));
    }

    #[test]
    fn hitbox_radius_shrinks_with_distance() {
        let near = hitbox_fov_radius(HEAD_HITBOX_RADIUS, 100.0);
        let far = hitbox_fov_radius(HEAD_HITBOX_RADIUS, 400.0);
        assert!(near > far);
        assert!((1.5..3.0).contains(&near), "{near}");
        assert!(within_hitbox(near * 0.5, 100.0, HEAD_HITBOX_RADIUS));
        assert!(!within_hitbox(near * 2.0, 100.0, HEAD_HITBOX_RADIUS));
    }

    #[test]
    fn hitbox_rejects_invalid_reads() {
        assert!(!within_hitbox(f32::NAN, 100.0, HEAD_HITBOX_RADIUS));
        assert!(!within_hitbox(0.0, 0.0, HEAD_HITBOX_RADIUS));
        assert_eq!(hitbox_fov_radius(4.0, 0.0), 0.0);
    }

    #[test]
    fn state_reset_clears_fire() {
        let mut state = TriggerbotState {
            mouse_down: true,
            visible_target: Some(0x1000),
            visible_since: Some(Instant::now()),
            reaction_delay_consumed: true,
            ..TriggerbotState::default()
        };
        state.reset();
        assert!(!state.is_firing());
        assert!(state.shot_start.is_none());
        assert!(state.shot_end.is_none());
        assert!(state.target.is_none());
        assert!(state.visible_target.is_none());
        assert!(state.visible_since.is_none());
        assert!(!state.reaction_delay_consumed);
    }

    #[test]
    fn constant_after_shot_blocks_until_delay() {
        let settings = TriggerbotSettings {
            after_shot_mode: TriggerbotAfterShotMode::Constant,
            after_shot_delay_ms: 300,
            ..TriggerbotSettings::default()
        };
        let mut state = TriggerbotState::default();
        let now = Instant::now();
        let shot_end = now + Duration::from_millis(100);
        state.begin_after_shot(&settings, now, shot_end);
        assert!(!state.after_shot_ready(shot_end, 0.0));
        assert!(!state.after_shot_ready(shot_end + Duration::from_millis(200), 0.0));
        assert!(state.after_shot_ready(shot_end + Duration::from_millis(300), 0.0));
    }

    #[test]
    fn smart_after_shot_waits_for_recoil_to_settle() {
        let settings = TriggerbotSettings {
            after_shot_mode: TriggerbotAfterShotMode::Smart,
            ..TriggerbotSettings::default()
        };
        let mut state = TriggerbotState::default();
        let now = Instant::now();
        state.begin_after_shot(&settings, now, now);
        // A stale zero right after the shot must not open the gate.
        assert!(!state.after_shot_ready(now, 0.0));
        assert!(!state.after_shot_ready(now, 1.5));
        assert!(!state.after_shot_ready(now, 0.5));
        assert!(state.after_shot_ready(now, 0.0));
    }

    #[test]
    fn off_after_shot_never_blocks() {
        let mut state = TriggerbotState::default();
        let now = Instant::now();
        state.begin_after_shot(&TriggerbotSettings::default(), now, now);
        assert!(state.after_shot_ready(now, 0.0));
    }
}
