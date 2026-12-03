//! Reads the CS2 world through the offsets resolved from signatures.
//!
//! Everything here runs inside the game process, so addresses are dereferenced
//! directly. Global pointers are null-checked, and every pointer read out of
//! game data (chunks, identities, entities, the C4) is first checked against
//! [`platform::readable_ranges`]: a stale pointer or a layout change after a
//! game update used to raise SIGSEGV and make the game dump core for minutes.

pub mod aimbot;
pub mod rcs;
pub mod triggerbot;
pub mod w2s;

use std::ffi::c_void;
use std::ops::{Add, Div, Mul, Sub};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::cs2::{self, Offsets};
use crate::{logging, platform};

pub type Matrix = [[f32; 4]; 4];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };

    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    pub fn length(self) -> f32 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }

    pub fn distance(self, other: Self) -> f32 {
        (self - other).length()
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
}

impl Add for Vec3 {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }
}

impl Sub for Vec3 {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }
}

impl Mul<f32> for Vec3 {
    type Output = Self;

    fn mul(self, scalar: f32) -> Self {
        Self::new(self.x * scalar, self.y * scalar, self.z * scalar)
    }
}

/// View angles: `x` is pitch, `y` is yaw (degrees), matching the game's
/// `QAngle` layout.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn length(self) -> f32 {
        (self.x * self.x + self.y * self.y).sqrt()
    }
}

impl Add for Vec2 {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y)
    }
}

impl Sub for Vec2 {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y)
    }
}

impl Mul<f32> for Vec2 {
    type Output = Self;

    fn mul(self, scalar: f32) -> Self {
        Self::new(self.x * scalar, self.y * scalar)
    }
}

impl Div<f32> for Vec2 {
    type Output = Self;

    fn div(self, scalar: f32) -> Self {
        Self::new(self.x / scalar, self.y / scalar)
    }
}

#[derive(Clone, Debug)]
pub struct Player {
    pub entity_index: u32,
    /// Address of the player's `C_BaseEntity` (used by glow consumers).
    pub entity: usize,
    pub health: i32,
    pub team: u8,
    pub position: Option<Vec3>,
    pub is_local: bool,
    /// `None` when the local player's team could not be read.
    pub is_enemy: Option<bool>,
    /// Competitive teammate color (`0..5`) of the owning controller.
    /// `None` when the optional signatures are missing or the value is invalid.
    pub player_color_index: Option<u8>,
    /// Active weapon item definition index (`m_iItemDefinitionIndex`).
    pub weapon_id: Option<u16>,
    /// Rounds left in the active weapon's clip.
    pub ammo: Option<i32>,
    /// Remaining flash duration in seconds (`m_flFlashDuration`).
    pub flash_seconds: Option<f32>,
}

#[derive(Clone, Debug)]
pub struct Bomb {
    pub ticking: bool,
    pub blow_time: f32,
    pub defuse_end: Option<f32>,
    pub defusing: bool,
    pub bombsite: i32,
}

#[derive(Clone, Debug)]
pub struct CarriedC4 {
    pub arming_end: f32,
    pub time_to_arming_end: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub curtime: f32,
    pub in_game: bool,
    pub local_pawn: Option<usize>,
    pub local_team: Option<u8>,
    pub players: Vec<Player>,
    pub bomb: Option<Bomb>,
    pub carried_c4: Option<CarriedC4>,
    pub view_matrix: Option<Matrix>,
}

pub struct Game<'offsets> {
    pub offsets: &'offsets Offsets,
    /// True when this runs on the game's own thread (the `CViewRender` hook).
    ///
    /// `C_BaseEntity` helpers such as
    /// `GetAbsOrigin` may only be called there: from a foreign thread they race
    /// with the engine while it updates the same scene node, which locks the
    /// game up (the polling thread froze CS2 on its first tick).
    pub game_thread: bool,
    /// Optional collision BVH of the current map, used by the geometry-based
    /// wall check. `None` falls back to the game's spotted flag (engine API).
    pub collision_bvh: Option<std::sync::Arc<crate::parser::bvh::Bvh>>,
}

/// Largest span of an entity we touch, starting at its `C_BaseEntity`
/// pointer. Every dereference below is checked against the process mapping
/// first: game pointers can be stale or follow a layout that changed with an
/// update, and a bad one must be skipped instead of faulting the game.
const ENTITY_READ_SPAN: usize = 0x1800;

/// `void SetSceneObjectAttributeFloat4(attributes, hash, value[4])` on Linux:
/// the four floats arrive as two `double`s.
type SetSceneObjectAttribute = unsafe extern "C" fn(*mut c_void, u32, f64, f64);

/// `CSceneSystem::AllocateAttributeList`, used when a scene object has no
/// attribute list yet.
type AllocateAttributeList = unsafe extern "C" fn(*mut c_void, *mut c_void);

/// `CSceneObject::m_nRenderableFlags` bits of scene objects model glow must
/// leave alone: the upstream cheat skips the viewmodel and objects culled from the
/// first-person view.
const SCENEOBJECTFLAG_VIEWMODEL_LAYER: u64 = 1 << 8;
const SCENEOBJECTFLAG_PIPELINE_SPECIFIC_2: u64 = 1 << 50;

static MODEL_GLOW_WARNED: AtomicBool = AtomicBool::new(false);

/// Packs four floats the way the game's attribute setter expects them: two
/// `double`s holding the same 16 bytes.
fn pack_attribute(values: [f32; 4]) -> (f64, f64) {
    let mut bytes = [0u8; 16];
    for (index, value) in values.iter().enumerate() {
        bytes[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    let mut low = [0u8; 8];
    low.copy_from_slice(&bytes[..8]);
    let mut high = [0u8; 8];
    high.copy_from_slice(&bytes[8..]);
    (f64::from_le_bytes(low), f64::from_le_bytes(high))
}

pub(crate) fn add(base: usize, offset: i32) -> Option<usize> {
    let address = base as i64 + offset as i64;
    if address <= 0 {
        None
    } else {
        Some(address as usize)
    }
}

impl<'offsets> Game<'offsets> {
    /// True when `[address, address + len)` is mapped readable.
    pub(crate) fn readable(&self, address: usize, len: usize) -> bool {
        platform::contains_readable(&platform::readable_ranges(), address, len)
    }

    pub unsafe fn curtime(&self) -> Option<f32> {
        let global_vars = platform::read_ptr(self.offsets.global_vars)?;
        let address = global_vars + cs2::GLOBAL_VARS_CURTIME;
        if !self.readable(address, std::mem::size_of::<f32>()) {
            return None;
        }
        platform::read::<f32>(address)
    }

    /// Current world-to-projection matrix.
    ///
    /// The scanned global holds the `Matrix` **inline**: the engine's own
    /// world-to-screen reads `m[0][0..3]`, `m[1][0..3]`, ... straight from that
    /// address, and a getter simply returns `&global`. Dereferencing it as a
    /// pointer (the previous code) produced an unreadable address, so the
    /// matrix was always `None` and nothing could be projected.
    pub unsafe fn view_matrix(&self) -> Option<Matrix> {
        let address = self.offsets.world_to_projection;
        if !self.readable(address, std::mem::size_of::<Matrix>()) {
            return None;
        }
        platform::read::<Matrix>(address)
    }

    pub unsafe fn local_controller(&self) -> Option<usize> {
        platform::read_ptr(self.offsets.local_player_controller)
    }

    pub unsafe fn entity_system(&self) -> Option<usize> {
        platform::read_ptr(self.offsets.entity_system)
    }

    /// Address of the chunk table (`CEntityIdentity* chunks[64]`).
    ///
    /// `CGameEntitySystem` keeps the table **inline** at `entity_list` (the
    /// constructor stores its vtable at `+0` and zeroes 64 chunk pointers
    /// starting at `+0x10` with `rep stos`), so this is `system + offset` and
    /// not a pointer dereference. Treating the field as a pointer read
    /// `chunks[0]` as if it were the list object and made every lookup fail.
    pub unsafe fn entity_list(&self) -> Option<usize> {
        let system = self.entity_system()?;
        add(system, self.offsets.entity_list)
    }

    /// Resolves an entity handle (`CEntityHandle::value & 0x7FFF`) through
    /// the entity chunks.
    pub unsafe fn entity_from_handle(&self, handle: u32) -> Option<usize> {
        let index = (handle & 0x7FFF) as usize;
        if index == 0 || index >= 0x7FFF {
            return None;
        }

        let chunk_index = index / cs2::IDENTITIES_PER_CHUNK;
        if chunk_index >= cs2::ENTITY_CHUNKS {
            return None;
        }

        let list = self.entity_list()?;
        let readable = platform::readable_ranges();
        if !platform::contains_readable(
            &readable,
            list,
            cs2::ENTITY_CHUNKS * std::mem::size_of::<usize>(),
        ) {
            return None;
        }

        let chunk = platform::read::<usize>(list + chunk_index * std::mem::size_of::<usize>())?;
        if !platform::contains_readable(
            &readable,
            chunk,
            cs2::IDENTITIES_PER_CHUNK * cs2::ENTITY_IDENTITY_SIZE,
        ) {
            return None;
        }

        let identity = chunk + (index % cs2::IDENTITIES_PER_CHUNK) * cs2::ENTITY_IDENTITY_SIZE;
        let found_handle = platform::read::<u32>(identity + cs2::IDENTITY_HANDLE)?;
        if found_handle != handle {
            return None;
        }

        let entity = platform::read_ptr(identity + cs2::IDENTITY_ENTITY)?;
        if !platform::contains_readable(&readable, entity, ENTITY_READ_SPAN) {
            return None;
        }
        Some(entity)
    }

    pub unsafe fn local_pawn(&self) -> Option<usize> {
        let controller = self.local_controller()?;
        let handle = platform::read::<u32>(add(controller, self.offsets.pawn_handle)?)?;
        self.entity_from_handle(handle)
    }

    /// `C_BaseEntity::m_CBodyComponent` (disassembled from the scanned
    /// `abs_origin`: `mov 0x4a0(%rdi), %rbx`).
    const BODY_COMPONENT_OFFSET: i32 = 0x4a0;
    /// `CBodyComponent` field the same function returns a pointer to
    /// (`lea 0xc8(%rbx), %rax`), i.e. the absolute origin `Vec3`.
    const BODY_ORIGIN_OFFSET: i32 = 0xc8;

    /// Player position: the engine helper on the game thread, a plain memory
    /// read elsewhere.
    ///
    /// The polling thread must not call game code, but `GetAbsOrigin` only
    /// dereferences `entity + 0x4a0` and returns `body + 0xc8` (confirmed by
    /// disassembling it), so the same bytes can be read directly. That keeps
    /// ESP/glow working even when the render hook is not installed.
    unsafe fn origin(&self, entity: usize) -> Option<Vec3> {
        if self.game_thread {
            if let Some(origin) = self.abs_origin(entity) {
                return Some(origin);
            }
        }
        self.body_origin(entity)
    }

    unsafe fn body_origin(&self, entity: usize) -> Option<Vec3> {
        let body = platform::read_ptr(add(entity, Self::BODY_COMPONENT_OFFSET)?)?;
        let address = add(body, Self::BODY_ORIGIN_OFFSET)?;
        if !self.readable(address, std::mem::size_of::<Vec3>()) {
            return None;
        }
        let origin = platform::read::<Vec3>(address)?;
        let sane = origin.x.is_finite()
            && origin.y.is_finite()
            && origin.z.is_finite()
            && origin.x.abs() < 65_536.0
            && origin.y.abs() < 65_536.0
            && origin.z.abs() < 65_536.0;
        sane.then_some(origin)
    }

    unsafe fn abs_origin(&self, entity: usize) -> Option<Vec3> {
        if self.offsets.abs_origin == 0 || !self.game_thread {
            return None;
        }
        let get_abs_origin: unsafe extern "C" fn(usize) -> *const Vec3 =
            std::mem::transmute(self.offsets.abs_origin);
        let position = get_abs_origin(entity) as usize;
        // The helper returns `&scene_node->m_vecAbsOrigin`; validate it before
        // dereferencing, a stale entity would otherwise fault the game.
        if !platform::contains_readable(
            &platform::readable_ranges(),
            position,
            std::mem::size_of::<Vec3>(),
        ) {
            return None;
        }
        Some(std::ptr::read_unaligned(position as *const Vec3))
    }

    unsafe fn player_color_index(&self, pawn: usize) -> Option<u8> {
        if self.offsets.player_controller_handle == 0 || self.offsets.player_color_index == 0 {
            return None;
        }

        let handle = platform::read::<u32>(add(pawn, self.offsets.player_controller_handle)?)?;
        let controller = self.entity_from_handle(handle)?;
        let index = platform::read::<i32>(add(controller, self.offsets.player_color_index)?)?;
        if (0..cs2::PLAYER_COLOR_COUNT as i32).contains(&index) {
            Some(index as u8)
        } else {
            None
        }
    }

    unsafe fn bomb(&self) -> Option<Bomb> {
        let c4 = platform::read_ptr(self.offsets.planted_c4)?;
        if !platform::contains_readable(&platform::readable_ranges(), c4, ENTITY_READ_SPAN) {
            return None;
        }

        let ticking = platform::read::<u8>(add(c4, self.offsets.bomb_ticking)?)? != 0;
        let blow_time = platform::read::<f32>(add(c4, self.offsets.bomb_blow_time)?)?;
        let defuser = platform::read::<u32>(add(c4, self.offsets.bomb_defuser)?)?;
        let defuse_end = platform::read::<f32>(add(c4, self.offsets.bomb_defuse_end)?)?;
        let bombsite = platform::read::<i32>(add(c4, self.offsets.bomb_site)?)?;

        let defusing = defuser != 0 && defuser != cs2::INVALID_ENTITY_HANDLE;
        let defuse_end =
            (defusing && defuse_end > 0.0 && defuse_end.is_finite()).then_some(defuse_end);

        Some(Bomb {
            ticking,
            blow_time,
            defuse_end,
            defusing,
            bombsite,
        })
    }

    unsafe fn carried_c4(&self, pawn: usize, curtime: f32) -> Option<CarriedC4> {
        if self.offsets.active_weapon == 0 {
            return None;
        }
        let weapon_services = platform::read_ptr(add(pawn, self.offsets.weapon_services)?)?;
        let handle = platform::read::<u32>(add(weapon_services, self.offsets.active_weapon)?)?;
        let weapon = self.entity_from_handle(handle)?;

        let _is_planting = platform::read::<u8>(add(weapon, self.offsets.c4_planting)?)? != 0;
        let arming_end = platform::read::<f32>(add(weapon, self.offsets.c4_arming_end)?)?;
        let time_to_arming_end = arming_end - curtime;

        // Planting takes ~3.4 s; a value outside this window means the active
        // weapon is not a C4 or the fields moved.
        if (0.0..10.0).contains(&time_to_arming_end) {
            Some(CarriedC4 {
                arming_end,
                time_to_arming_end,
            })
        } else {
            None
        }
    }

    /// Diagnostic walk over the entity chunks.
    ///
    /// Logged at debug level while no player can be found, so a broken chain
    /// (null entity system, unreadable chunks, offsets that no longer match the
    /// class layout) shows up in `vibekill.log` instead of an empty snapshot with
    /// no explanation.
    pub unsafe fn entity_walk_report(&self) -> String {
        let Some(system) = self.entity_system() else {
            return "entity_system: null".to_owned();
        };
        let Some(list) = self.entity_list() else {
            return format!("entity_system={system:#x} list: null");
        };
        let readable = platform::readable_ranges();
        let mut chunks = 0usize;
        let mut identities = 0usize;
        let mut readable_entities = 0usize;
        let mut player_like = 0usize;
        let mut samples: Vec<String> = Vec::new();

        for chunk_index in 0..cs2::ENTITY_CHUNKS {
            let Some(chunk) =
                platform::read::<usize>(list + chunk_index * std::mem::size_of::<usize>())
            else {
                continue;
            };
            if !platform::contains_readable(
                &readable,
                chunk,
                cs2::IDENTITIES_PER_CHUNK * cs2::ENTITY_IDENTITY_SIZE,
            ) {
                continue;
            }
            chunks += 1;

            for index_in_chunk in 0..cs2::IDENTITIES_PER_CHUNK {
                let identity = chunk + index_in_chunk * cs2::ENTITY_IDENTITY_SIZE;
                let Some(entity) = platform::read_ptr(identity + cs2::IDENTITY_ENTITY) else {
                    continue;
                };
                identities += 1;
                if !platform::contains_readable(&readable, entity, ENTITY_READ_SPAN) {
                    continue;
                }
                readable_entities += 1;

                let handle = platform::read::<u32>(identity + cs2::IDENTITY_HANDLE).unwrap_or(0);
                let health = platform::read::<i32>(entity + self.offsets.health as usize);
                let team = platform::read::<u8>(entity + self.offsets.team as usize);
                let life = platform::read::<u8>(entity + self.offsets.life_state as usize);
                if let (Some(health), Some(team), Some(life)) = (health, team, life) {
                    if (1..=100).contains(&health) && life == 0 && (2..=3).contains(&team) {
                        player_like += 1;
                    }
                    if samples.len() < 6 {
                        samples.push(format!("{handle:#x}: hp={health} team={team} life={life}"));
                    }
                }
            }
        }

        format!(
            "entity_system={system:#x} list={list:#x} chunks={chunks} identities={identities} \
             readable={readable_entities} player_like={player_like} samples=[{}]",
            samples.join("; ")
        )
    }

    unsafe fn players(&self, local_pawn: Option<usize>) -> Vec<Player> {
        let mut players = Vec::with_capacity(16);
        let local_team =
            local_pawn.and_then(|pawn| platform::read::<u8>(add(pawn, self.offsets.team)?));
        let Some(list) = self.entity_list() else {
            return players;
        };
        let readable = platform::readable_ranges();
        if !platform::contains_readable(
            &readable,
            list,
            cs2::ENTITY_CHUNKS * std::mem::size_of::<usize>(),
        ) {
            return players;
        }

        for chunk_index in 0..cs2::ENTITY_CHUNKS {
            let chunk =
                match platform::read::<usize>(list + chunk_index * std::mem::size_of::<usize>()) {
                    Some(chunk)
                        if platform::contains_readable(
                            &readable,
                            chunk,
                            cs2::IDENTITIES_PER_CHUNK * cs2::ENTITY_IDENTITY_SIZE,
                        ) =>
                    {
                        chunk
                    }
                    _ => continue,
                };

            for index_in_chunk in 0..cs2::IDENTITIES_PER_CHUNK {
                let identity = chunk + index_in_chunk * cs2::ENTITY_IDENTITY_SIZE;
                let Some(entity) = platform::read_ptr(identity + cs2::IDENTITY_ENTITY) else {
                    continue;
                };
                if !platform::contains_readable(&readable, entity, ENTITY_READ_SPAN) {
                    continue;
                }
                let Some(handle) = platform::read::<u32>(identity + cs2::IDENTITY_HANDLE) else {
                    continue;
                };

                let Some(health_address) = add(entity, self.offsets.health) else {
                    continue;
                };
                let Some(team_address) = add(entity, self.offsets.team) else {
                    continue;
                };
                let Some(life_state_address) = add(entity, self.offsets.life_state) else {
                    continue;
                };

                let Some(health) = platform::read::<i32>(health_address) else {
                    continue;
                };
                let Some(team) = platform::read::<u8>(team_address) else {
                    continue;
                };
                let Some(life_state) = platform::read::<u8>(life_state_address) else {
                    continue;
                };

                // Heuristic player filter: alive, on T/CT, with sane health.
                if !(1..=100).contains(&health) || life_state != 0 || !(2..=3).contains(&team) {
                    continue;
                }

                let (weapon_id, ammo) = self.player_weapon(entity);
                players.push(Player {
                    entity_index: handle & 0x7FFF,
                    entity,
                    health,
                    team,
                    position: self.origin(entity),
                    is_local: local_pawn == Some(entity),
                    is_enemy: local_team.map(|local_team| local_team != team),
                    player_color_index: self.player_color_index(entity),
                    weapon_id,
                    ammo,
                    flash_seconds: self.flash_seconds(entity),
                });
            }
        }

        players
    }

    /// Turns the engine's glow outline on for every target and off for every
    /// entity that stopped being a target.
    ///
    /// CS2 renders a custom glow when `CGlowProperty::m_iGlowType` is 3 and
    /// `m_bGlowing` is set; `m_glowColorOverride` supplies the colour. This is
    /// the same property the game uses for its own highlight effects, so it is
    /// written every tick (the client resets it between frames). `applied`
    /// remembers what was written so disabling a feature clears the glow
    /// instead of leaving players lit. This is the upstream *outline* glow; model
    /// glow uses [`Self::apply_model_glow`].
    pub unsafe fn apply_outline_glow(
        &self,
        targets: &[(usize, [u8; 4])],
        applied: &mut Vec<usize>,
    ) {
        for &(entity, color) in targets {
            self.set_glow(entity, Some(color));
        }
        for &entity in applied.iter() {
            if !targets.iter().any(|(target, _)| *target == entity) {
                self.set_glow(entity, None);
            }
        }
        applied.clear();
        applied.extend(targets.iter().map(|(entity, _)| *entity));
    }

    unsafe fn set_glow(&self, entity: usize, color: Option<[u8; 4]>) -> bool {
        let Some(glow) = add(entity, cs2::ENTITY_GLOW as i32) else {
            return false;
        };
        if !self.readable(glow, 0x58) {
            return false;
        }
        match color {
            Some([r, g, b, a]) => {
                let packed = r as u32 | (g as u32) << 8 | (b as u32) << 16 | (a as u32) << 24;
                platform::write::<i32>(glow + cs2::GLOW_TYPE, cs2::GLOW_TYPE_CUSTOM);
                platform::write::<u32>(glow + cs2::GLOW_COLOR_OVERRIDE, packed);
                platform::write::<[f32; 3]>(
                    glow + cs2::GLOW_COLOR,
                    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0],
                );
                platform::write::<u8>(glow + cs2::GLOW_SCREEN_HIGHLIGHT, 0);
                platform::write::<u8>(glow + cs2::GLOW_ACTIVE, 1);
                true
            }
            None => {
                platform::write::<u8>(glow + cs2::GLOW_ACTIVE, 0);
                platform::write::<i32>(glow + cs2::GLOW_TYPE, 0);
                true
            }
        }
    }

    /// Address of the entity's `CRenderComponent`.
    unsafe fn render_component(&self, entity: usize) -> Option<usize> {
        if self.offsets.render_component == 0 {
            return None;
        }
        platform::read_ptr(add(entity, self.offsets.render_component)?)
    }

    /// Scene object handles of a render component: `(memory, count)`.
    ///
    /// `CRenderComponent` holds a `CUtlVector<SceneObjectUpdaterHandle_t*>`:
    /// a data pointer, an `i32` size and an `i32` capacity.
    unsafe fn scene_objects(&self, render_component: usize) -> Option<(usize, usize)> {
        let base = add(render_component, self.offsets.scene_object_updaters)?;
        let memory = platform::read_ptr(base)?;
        let size = platform::read::<i32>(base + cs2::UTIL_VECTOR_SIZE)?;
        let capacity = platform::read::<i32>(base + cs2::UTIL_VECTOR_SIZE + 4)?;
        if memory == 0 || !(1..=64).contains(&size) || capacity < size {
            return None;
        }
        if !self.readable(memory, size as usize * std::mem::size_of::<usize>()) {
            return None;
        }
        Some((memory, size as usize))
    }

    /// Applies the game's spawn-protection model glow, exactly like the upstream
    /// `ModelGlow`.
    ///
    /// `CGlowProperty` only produces an outline, so model glow goes through the
    /// entity's scene objects: `C_BaseEntity::applySpawnProtectionEffect` walks
    /// the `CRenderComponent` updaters and writes the two attributes the game
    /// itself writes while a player is spawn-protected —
    /// `SpawnInvulnerability` and `InvulnerabilityColor` — which tint and bloom
    /// the whole model.
    pub unsafe fn apply_model_glow(&self, targets: &[(usize, [u8; 4])], applied: &mut Vec<usize>) {
        if targets.is_empty() && applied.is_empty() {
            return;
        }
        if !self.model_glow_ready() {
            if !MODEL_GLOW_WARNED.swap(true, Ordering::SeqCst) {
                logging::warn("model glow: scene-object offsets unavailable; rerun vibekill-dumper");
            }
            return;
        }

        for &(entity, color) in targets {
            self.set_model_glow(entity, Some(color));
        }
        for &entity in applied.iter() {
            if !targets.iter().any(|(target, _)| *target == entity) {
                self.set_model_glow(entity, None);
            }
        }
        applied.clear();
        applied.extend(targets.iter().map(|(entity, _)| *entity));
    }

    /// True when the signatures model glow needs were resolved.
    fn model_glow_ready(&self) -> bool {
        self.offsets.render_component > 0
            && self.offsets.scene_object_updaters > 0
            && self.offsets.scene_object_updater > 0
            && self.offsets.scene_object_attributes > 0
            && self.offsets.set_scene_object_attribute != 0
    }

    unsafe fn set_model_glow(&self, entity: usize, color: Option<[u8; 4]>) -> bool {
        let setter = self.offsets.set_scene_object_attribute;
        if setter == 0 {
            return false;
        }
        let Some(render_component) = self.render_component(entity) else {
            return false;
        };
        let Some((memory, size)) = self.scene_objects(render_component) else {
            return false;
        };
        let set_attribute: SetSceneObjectAttribute = std::mem::transmute(setter);

        let mut touched = false;
        for index in 0..size {
            let Some(handle) = platform::read_ptr(memory + index * 8) else {
                continue;
            };
            let Some(scene) = add(handle, self.offsets.scene_object_updater)
                .filter(|address| self.readable(*address, 8))
                .and_then(|address| platform::read_ptr(address))
            else {
                continue;
            };
            if scene == 0 || !self.readable(scene, 0x40) {
                continue;
            }

            // The upstream cheat skips the viewmodel and objects culled from the
            // first-person view, otherwise the player's own weapon glows. The
            // offset is optional: without it every scene object is treated as
            // part of the world.
            let flags_offset = self.offsets.scene_object_renderable_flags;
            if flags_offset > 0 {
                let flags = platform::read::<u64>(scene + flags_offset as usize).unwrap_or(0);
                if flags & (SCENEOBJECTFLAG_VIEWMODEL_LAYER | SCENEOBJECTFLAG_PIPELINE_SPECIFIC_2)
                    != 0
                {
                    continue;
                }
            }

            let Some(attributes_address) = add(scene, self.offsets.scene_object_attributes) else {
                continue;
            };
            let Some(attributes) = self.attributes(attributes_address, scene) else {
                continue;
            };

            let strength = if color.is_some() { 1.0 } else { 0.0 };
            let (low, high) = pack_attribute([strength; 4]);
            set_attribute(
                attributes as *mut c_void,
                cs2::GLOW_SPAWN_INVULNERABILITY,
                low,
                high,
            );
            if let Some([red, green, blue, _]) = color {
                let (low, high) = pack_attribute([
                    red as f32 / 255.0,
                    green as f32 / 255.0,
                    blue as f32 / 255.0,
                    0.0,
                ]);
                set_attribute(
                    attributes as *mut c_void,
                    cs2::GLOW_INVULNERABILITY_COLOR,
                    low,
                    high,
                );
            }
            touched = true;
        }
        touched
    }

    /// Attribute list of a scene object, allocated through the scene system
    /// when the object has none yet (the upstream `SceneObject::attributes`).
    unsafe fn attributes(&self, attributes_address: usize, scene: usize) -> Option<usize> {
        if let Some(attributes) = platform::read_ptr(attributes_address) {
            if attributes != 0 && self.readable(attributes, 16) {
                return Some(attributes);
            }
        }

        let scene_system = self.offsets.scene_system;
        let allocate = self.offsets.allocate_attribute_list;
        if scene_system == 0 || allocate == 0 || !self.readable(allocate, 8) {
            return None;
        }
        let system = platform::read_ptr(scene_system)?;
        if system == 0 {
            return None;
        }
        let allocate: AllocateAttributeList = std::mem::transmute(allocate);
        allocate(system as *mut c_void, scene as *mut c_void);
        platform::read_ptr(attributes_address)
            .filter(|attributes| *attributes != 0 && self.readable(*attributes, 16))
    }

    unsafe fn player_active_weapon(&self, pawn: usize) -> Option<usize> {
        if self.offsets.active_weapon == 0 {
            return None;
        }
        let weapon_services = platform::read_ptr(add(pawn, self.offsets.weapon_services)?)?;
        let handle = platform::read::<u32>(add(weapon_services, self.offsets.active_weapon)?)?;
        self.entity_from_handle(handle)
    }

    unsafe fn player_weapon(&self, pawn: usize) -> (Option<u16>, Option<i32>) {
        let Some(aim) = self.offsets.aim.as_ref() else {
            return (None, None);
        };
        let weapon_id = self
            .weapon_item_index(pawn, aim)
            .and_then(|index| u16::try_from(index).ok());
        let ammo = if aim.clip1 > 0 {
            self.player_active_weapon(pawn)
                .and_then(|weapon| add(weapon, aim.clip1))
                .filter(|address| self.readable(*address, std::mem::size_of::<i32>()))
                .and_then(|address| platform::read::<i32>(address))
        } else {
            None
        };
        (weapon_id, ammo)
    }

    unsafe fn flash_seconds(&self, entity: usize) -> Option<f32> {
        let aim = self.offsets.aim.as_ref()?;
        if aim.flash_duration <= 0 {
            return None;
        }
        let address = add(entity, aim.flash_duration)?;
        if !self.readable(address, std::mem::size_of::<f32>()) {
            return None;
        }
        platform::read::<f32>(address).filter(|value| value.is_finite())
    }

    pub unsafe fn snapshot(&self) -> Snapshot {
        let curtime = self.curtime().unwrap_or(0.0);
        let local_pawn = self.local_pawn();
        let local_team =
            local_pawn.and_then(|pawn| platform::read::<u8>(add(pawn, self.offsets.team)?));
        let players = self.players(local_pawn);

        Snapshot {
            curtime,
            in_game: curtime > 0.0 && (local_pawn.is_some() || !players.is_empty()),
            local_pawn,
            local_team,
            players,
            bomb: self.bomb(),
            carried_c4: local_pawn.and_then(|pawn| self.carried_c4(pawn, curtime)),
            view_matrix: self.view_matrix(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_handles_offsets() {
        assert_eq!(add(0x1000, 0x20), Some(0x1020));
        assert_eq!(add(10, -20), None);
    }

    #[test]
    fn attribute_values_are_packed_as_two_doubles() {
        let values = [1.0f32, 0.5, 0.0, 0.0];
        let (low, high) = pack_attribute(values);

        let mut expected = [0u8; 16];
        for (index, value) in values.iter().enumerate() {
            expected[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        assert_eq!(low.to_le_bytes(), expected[..8]);
        assert_eq!(high.to_le_bytes(), expected[8..]);
    }
}
