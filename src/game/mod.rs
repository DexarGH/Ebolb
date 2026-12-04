//! Reads the CS2 world through the offsets resolved from signatures.
//!
//! Everything here runs inside the game process, so addresses are dereferenced
//! directly. Global pointers are null-checked, and every pointer read out of
//! game data (chunks, identities, entities, the C4) is first checked against
//! [`platform::readable_ranges`]: a stale pointer or a layout change after a
//! game update used to raise SIGSEGV and make the game dump core for minutes.

pub mod aimbot;
pub mod dump;
pub mod rcs;
pub mod triggerbot;
pub mod w2s;
pub mod world_light;

use std::ffi::c_void;
use std::ops::{Add, Div, Mul, Sub};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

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
static NIGHT_REFRESH_LOGGED: AtomicBool = AtomicBool::new(false);
static NIGHT_SKY_LOGGED: AtomicBool = AtomicBool::new(false);
static NIGHT_SUN_LOGGED: AtomicBool = AtomicBool::new(false);
static NIGHT_VTABLE_REJECTED: AtomicBool = AtomicBool::new(false);
static NIGHT_ENTRY_REJECTED: AtomicBool = AtomicBool::new(false);
static NIGHT_GLOBAL_LAYOUT_WARNED: AtomicBool = AtomicBool::new(false);
static NIGHT_FOG_LAYOUT_WARNED: AtomicBool = AtomicBool::new(false);
static NIGHT_PROBE_LOGGED: AtomicBool = AtomicBool::new(false);
static NIGHT_EXPOSURE_LOGGED: AtomicBool = AtomicBool::new(false);
static NIGHT_LIGHTS_LOGGED: AtomicBool = AtomicBool::new(false);
static NIGHT_FOG_LOGGED: AtomicBool = AtomicBool::new(false);

/// How much of a dynamic light's brightness a night look keeps. The reference
/// night map runs its lamps at full brightness, but its lightmaps are dark; on
/// a day-built map the lamps have to come down with the world.
const LIGHT_DIM: f32 = 0.25;

/// Moonlit tint written into every baked light probe volume, and how much of
/// the baked brightness survives. A modern CS2 map ships one combined light
/// probe volume per region, so all of them have to be written.
const PROBE_TINT: [u8; 4] = [64, 80, 132, 255];
const PROBE_DIM: f32 = 0.35;
static NIGHT_CUBEMAP_FOG_LOGGED: AtomicBool = AtomicBool::new(false);
static NIGHT_PROBE_LAYOUT_WARNED: AtomicBool = AtomicBool::new(false);
static NIGHT_SKYBOX_LOGGED: AtomicBool = AtomicBool::new(false);
static NIGHT_SKYBOX_WARNED: AtomicBool = AtomicBool::new(false);

/// Segments of `libclient.so`, cached once so the sky-state vtable check does
/// not re-read the process map on every tick.
fn client_code_range_contains(address: usize) -> bool {
    static SEGMENTS: std::sync::OnceLock<Vec<(usize, usize)>> = std::sync::OnceLock::new();
    SEGMENTS
        .get_or_init(|| {
            platform::find_module("libclient.so")
                .map(|module| {
                    module
                        .segments()
                        .iter()
                        .map(|segment| (segment.start, segment.end))
                        .collect()
                })
                .unwrap_or_default()
        })
        .iter()
        .any(|&(start, end)| address >= start && address < end)
}

/// Original exposure fields saved before night mode touches a volume, so
/// disabling the feature restores the map's own lighting.
#[derive(Clone, Copy, Debug)]
struct PostProcessOriginal {
    min: f32,
    max: f32,
    compensation: f32,
    fade_up: f32,
    fade_down: f32,
    smoothing: f32,
    exposure_control: u8,
}

#[derive(Clone, Copy, Debug)]
struct TonemapOriginal {
    min: f32,
    max: f32,
    adapt_up: f32,
    adapt_down: f32,
    smoothing: f32,
}

#[derive(Clone, Copy, Debug)]
struct SkyOriginal {
    tint: [u8; 4],
    tint_lighting: [u8; 4],
    brightness: f32,
    start_disabled: bool,
    enabled: bool,
}

#[derive(Clone, Copy, Debug)]
struct GlobalLightOriginal {
    angles: [f32; 3],
    light_color: [u8; 4],
    ambient1: [u8; 4],
    ambient2: [u8; 4],
    ambient3: [u8; 4],
    ambient_scale1: f32,
    ambient_scale2: f32,
    ground_scale: f32,
    light_scale: f32,
    cloud_scale: f32,
    cloud1_speed: f32,
    cloud2_speed: f32,
}

#[derive(Clone, Copy, Debug)]
struct FogOriginal {
    color: [u8; 4],
    strength: f32,
    start_disabled: u8,
    enabled: u8,
    start_distance: f32,
    end_distance: f32,
    height_fog_enabled: u8,
    start_height: f32,
    end_height: f32,
    max_opacity: f32,
    falloff: f32,
    vertical_exponent: f32,
    fade_time: f32,
}

#[derive(Clone, Copy, Debug)]
struct CubemapFogOriginal {
    start_distance: f32,
    end_distance: f32,
    falloff: f32,
    height_fog_enabled: u8,
    height_end: f32,
    height_exponent: f32,
    lod_bias: f32,
    active: u8,
    max_opacity: f32,
}

#[derive(Clone, Copy, Debug)]
struct ProbeOriginal {
    color: [u8; 4],
    brightness: f32,
    start_disabled: u8,
    enabled: u8,
}

#[derive(Clone, Copy, Debug)]
struct BarnLightOriginal {
    enabled: u8,
    brightness: f32,
    brightness_scale: f32,
    direct_light: i32,
    fog_strength: f32,
}

#[derive(Default)]
struct SkyTarget {
    handle: u32,
    entity: usize,
    original: Option<SkyOriginal>,
    last_refresh: Option<Instant>,
}

#[derive(Default)]
struct GlobalLightTarget {
    handle: u32,
    entity: usize,
    original: Option<GlobalLightOriginal>,
    last_refresh: Option<Instant>,
}

#[derive(Default)]
struct FogTarget {
    handle: u32,
    entity: usize,
    original: Option<FogOriginal>,
    last_refresh: Option<Instant>,
}

#[derive(Default)]
struct PostProcessTarget {
    /// The camera's active volume, resolved from its handle each tick.
    entity: usize,
    original: Option<PostProcessOriginal>,
}

#[derive(Default)]
struct ProbeTarget {
    handle: u32,
    entity: usize,
    original: Option<ProbeOriginal>,
    last_refresh: Option<Instant>,
}

#[derive(Default)]
struct CubemapFogTarget {
    handle: u32,
    entity: usize,
    original: Option<CubemapFogOriginal>,
    last_refresh: Option<Instant>,
}

#[derive(Default)]
struct BarnLightTarget {
    handle: u32,
    entity: usize,
    original: Option<BarnLightOriginal>,
    last_refresh: Option<Instant>,
}

/// Night mode's per-session restoration state. Only the entity the feature is
/// currently writing is tracked: at a round transition the old handle can point
/// into reused memory, so the old target is dropped instead of written.
#[derive(Default)]
pub struct NightModeState {
    /// The single `C_PostProcessingVolume` the camera is currently inside, as
    /// resolved from `m_hActivePostProcessingVolume`.
    post_process: Vec<PostProcessTarget>,
    tonemap: Option<(usize, TonemapOriginal)>,
    sky: Vec<SkyTarget>,
    global_light: Option<GlobalLightTarget>,
    fog: Option<FogTarget>,
    cubemap_fog: Vec<CubemapFogTarget>,
    probe: Vec<ProbeTarget>,
    lights: Vec<BarnLightTarget>,
    /// Engine light cvars, the only lever that scales the baked world light.
    world_light: world_light::WorldLight,
    tonemap_target: Option<(u32, usize)>,
    last_scan: Option<Instant>,
    last_scan_counts: Option<(usize, bool, bool, usize, usize, bool, usize, usize)>,
}

fn is_light_class(class: &str) -> bool {
    matches!(
        class,
        "C_BarnLight" | "C_OmniLight" | "C_RectLight" | "C_SpotLight"
    )
}

/// `env_sky`. Matched by suffix so a renamed or prefixed class still works.
fn is_sky_class(class: &str) -> bool {
    class == "C_EnvSky" || class.ends_with("EnvSky")
}

/// `env_global_light` — the map's sun/moon and ambient light. Because it is
/// the entity that drives world lighting, this is matched by substring: the
/// class has been spelled `C_GlobalLight` and `CGlobalLight` in client builds.
fn is_global_light_class(class: &str) -> bool {
    class.contains("GlobalLight")
}

/// `post_processing` / `env_post_processing_volume`.
fn is_post_process_class(class: &str) -> bool {
    class.contains("PostProcessingVolume")
}

/// `env_gradient_fog`.
/// `env_combined_light_probe_volume` — the baked light probe volume that
/// supplies a modern CS2 map's sun and ambient light (those maps have no
/// `env_global_light`).
fn is_probe_class(class: &str) -> bool {
    class.contains("CombinedLightProbeVolume")
}

/// `env_tonemap_controller2` — the world's tonemap controller. It is a world
/// entity, not a child of the player's camera services: the camera's
/// `m_hTonemapController` handle is null on most maps, so the exposure range
/// was never written.
fn is_tonemap_class(class: &str) -> bool {
    class.contains("TonemapController")
}

/// `env_gradient_fog`.
fn is_fog_class(class: &str) -> bool {
    class == "C_GradientFog" || class.ends_with("GradientFog")
}

/// `env_cubemap_fog` — the distance/height fog drawn over the sky cubemap.
fn is_cubemap_fog_class(class: &str) -> bool {
    class.contains("EnvCubemapFog")
}

/// Whether a tracked entity is due for its `PostDataUpdate` refresh.
///
/// A map ships dozens of probe volumes and hundreds of lamps, so refreshing
/// them all in one frame would be a visible hitch once per second. The period
/// is spread over eight buckets by handle, which keeps the refresh rate at
/// roughly one per second per entity without a burst.
fn refresh_due(last: Option<Instant>, handle: u32) -> bool {
    let period = Duration::from_millis(1000 + (handle as u64 % 8) * 125);
    last.map_or(true, |at| at.elapsed() >= period)
}

/// Maps the configured night level to the exposure trim written to the
/// post-processing volume and the tonemap controller.
///
/// `0.0`..`1.0` now means "a little darker".."unchanged" (70%..100%). The old
/// direct mapping turned `brightness = 0.15` into a 0.15x exposure clamp that
/// flattened the image into a grey overlay; the map's own sky, probe and fog
/// provide the night now, so exposure only needs a gentle trim.
fn night_exposure(brightness: f32) -> f32 {
    0.45 + 0.4 * brightness.clamp(0.0, 1.0)
}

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

    /// Schema class name of an entity (`C_EnvSky`, `C_GlobalLight`, ...).
    ///
    /// The chain is the one the game itself uses: `CEntityInstance::m_pEntity`
    /// → class info → name container → string. Reading the class name is more
    /// reliable than `m_designerName`, which stores the Hammer class string.
    pub unsafe fn entity_schema_name(&self, entity: usize) -> Option<String> {
        let identity = platform::read_ptr(add(entity, 0x10)?)?;
        if !self.readable(identity, cs2::ENTITY_IDENTITY_SIZE) {
            return None;
        }
        let class_info = platform::read_ptr(identity + 0x8)?;
        if !self.readable(class_info, std::mem::size_of::<usize>() * 2) {
            return None;
        }
        let name_container = platform::read_ptr(class_info + 0x8)?;
        if !self.readable(name_container, std::mem::size_of::<usize>() * 2) {
            return None;
        }
        let name_ptr = platform::read_ptr(name_container + 0x8)?;
        if !self.readable(name_ptr, 1) {
            return None;
        }
        platform::read_cstring(name_ptr, 64)
    }

    /// Forces a lighting entity to rebuild its render state after its fields
    /// were written.
    ///
    /// Raw writes change the datatable but the renderer keeps its cached state;
    /// the game re-reads the fields when `CEntityInstance::PostDataUpdate`
    /// (virtual index 7) arrives. The same call is what the upstream cheats
    /// make after touching `m_vTintColor`.
    unsafe fn refresh_entity_state(&self, entity: usize, class: &str) {
        if !self.game_thread {
            return;
        }
        let Some(vtable) = platform::read::<usize>(entity) else {
            return;
        };
        if vtable == 0 {
            if !NIGHT_VTABLE_REJECTED.swap(true, Ordering::Relaxed) {
                logging::warn(format!("night mode: {class} has no vtable"));
            }
            return;
        }
        let Some(slot) = vtable.checked_add(7 * std::mem::size_of::<usize>()) else {
            return;
        };
        if !platform::is_readable(slot, std::mem::size_of::<usize>()) {
            if !NIGHT_VTABLE_REJECTED.swap(true, Ordering::Relaxed) {
                logging::warn(format!(
                    "night mode: {class} vtable {vtable:#x} is not readable"
                ));
            }
            return;
        }
        let Some(entry) = platform::read::<usize>(slot) else {
            return;
        };
        if entry == 0 || !client_code_range_contains(entry) {
            if !NIGHT_ENTRY_REJECTED.swap(true, Ordering::Relaxed) {
                logging::warn(format!(
                    "night mode: {class} vfunc 7 entry {entry:#x} rejected"
                ));
            }
            return;
        }
        let post_data_update: unsafe extern "C" fn(*mut c_void, i32) = std::mem::transmute(entry);
        post_data_update(entity as *mut c_void, 1);
        if !NIGHT_REFRESH_LOGGED.swap(true, Ordering::Relaxed) {
            logging::info(format!("night mode: forced {class} state refresh"));
        }
    }

    /// Rebuilds the cached skybox the renderer draws from.
    ///
    /// `C_EnvSky`'s tint and brightness are copied into a client-only render
    /// state, and the game only rebuilds it from the entity's change callback
    /// (`C_EnvSky::ForceUpdateSkybox`, which loads the material at `+0x1020`
    /// and the tint at `+0x1034`). A raw memory write never runs that callback,
    /// so without this call the sky keeps its daylight material while the log
    /// reports the new tint.
    unsafe fn refresh_skybox(&self, entity: usize) {
        if !self.game_thread {
            return;
        }
        let entry = self.offsets.night_skybox_update;
        if entry == 0 || !client_code_range_contains(entry) {
            if !NIGHT_SKYBOX_WARNED.swap(true, Ordering::Relaxed) {
                logging::warn(
                    "night mode: skybox update signature missing; the sky tint will not be visible",
                );
            }
            return;
        }
        let update: unsafe extern "C" fn(*mut c_void) -> *mut c_void = std::mem::transmute(entry);
        update(entity as *mut c_void);
        if !NIGHT_SKYBOX_LOGGED.swap(true, Ordering::Relaxed) {
            logging::info(format!("night mode: forced skybox rebuild at {entry:#x}"));
        }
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
                logging::warn(
                    "model glow: scene-object offsets unavailable; rerun vibekill-dumper",
                );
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

    /// Applies night mode to the live world.
    ///
    /// Exposure is driven through the active `C_PostProcessingVolume` and the
    /// `C_TonemapController2` entity. On top of that the map entities are
    /// changed in place: the `env_sky` tint/brightness, the `light_environment`
    /// sun/moon colour, angle and intensity, the gradient fog colour, and every
    /// dynamic `light_*` entity is disabled. That makes it a real lighting
    /// change instead of a screen overlay.
    pub unsafe fn apply_night_mode(
        &self,
        view: Option<&crate::features::NightModeView>,
        state: &mut NightModeState,
    ) {
        let use_sky = view.is_some_and(|view| view.sky);
        let use_lights = view.is_some_and(|view| view.lights);
        let use_post_process = view.is_some_and(|view| view.post_processing);

        if use_sky || use_lights || use_post_process {
            self.refresh_night_entities(state);
        }

        if let Some(world) = self.offsets.world.as_ref().filter(|world| world.is_ready()) {
            let mut camera_pp = None;
            let mut camera_tonemap = None;
            if let Some(pawn) = self.local_pawn() {
                if let Some(camera) = add(pawn, world.camera_services)
                    .filter(|address| self.readable(*address, std::mem::size_of::<usize>()))
                    .and_then(|address| platform::read_ptr(address))
                {
                    camera_pp = self.live_handle(camera, world.active_pp_volume);
                    camera_tonemap = self.live_handle(camera, world.tonemap_controller);
                }
            }

            if use_post_process {
                if let Some(view) = view {
                    self.apply_post_process(world, view, state, camera_pp);
                }
            } else {
                self.restore_post_process(world, state);
            }

            // `env_tonemap_controller2` is a world entity and the camera's
            // `m_hTonemapController` handle is null on most maps, which is why
            // the auto-exposure range never changed. Prefer the scanned entity
            // and keep the camera handle only as a fallback.
            let tonemap = state
                .tonemap_target
                .and_then(|(handle, entity)| self.night_entity(handle, entity))
                .or(camera_tonemap);
            let use_tonemap = view.is_some_and(|view| view.tonemap_controller);
            if use_tonemap {
                if let (Some(view), Some(controller)) = (view, tonemap) {
                    self.apply_tonemap(controller, world, view, state);
                }
            } else {
                self.restore_tonemap(world, tonemap, state);
            }
        }

        let Some(lighting) = self.offsets.lighting.as_ref() else {
            return;
        };

        if use_sky {
            self.apply_night_sky(lighting, state);
            self.apply_night_probe(lighting, state);
            self.apply_night_global_light(lighting, state);
            self.apply_night_fog(lighting, state);
            self.apply_night_cubemap_fog(lighting, state);
        } else {
            self.restore_night_sky(lighting, state);
            self.restore_night_probe(lighting, state);
            self.restore_night_global_light(lighting, state);
            self.restore_night_fog(lighting, state);
            self.restore_night_cubemap_fog(lighting, state);
        }

        if use_lights {
            self.apply_night_lights(lighting, state);
        } else {
            self.restore_night_lights(lighting, state);
        }

        // Baked lighting is not an entity field, so the world itself is dimmed
        // through the renderer's own light scales (see `world_light`).
        match view {
            Some(view) if view.world_light => {
                state
                    .world_light
                    .apply(0.2 + 0.6 * view.brightness.clamp(0.0, 1.0));
            }
            _ => state.world_light.restore(),
        }
    }

    /// Walks the entity list and records the handles of the world-lighting
    /// entities. Handles are used instead of raw addresses so a map/round
    /// transition can never make the restore path write into reused memory.
    unsafe fn refresh_night_entities(&self, state: &mut NightModeState) {
        if state
            .last_scan
            .is_some_and(|at| at.elapsed() < Duration::from_secs(2))
        {
            return;
        }
        let scan_start = Instant::now();
        state.last_scan = Some(scan_start);

        let Some(list) = self.entity_list() else {
            return;
        };
        let readable = platform::readable_ranges();
        if !platform::contains_readable(
            &readable,
            list,
            cs2::ENTITY_CHUNKS * std::mem::size_of::<usize>(),
        ) {
            return;
        }

        let mut skies = Vec::new();
        let mut probes = Vec::new();
        let mut global_light = None;
        let mut fog = None;
        let mut cubemap_fogs = Vec::new();
        let mut tonemap = None;
        let mut post_process = Vec::new();
        let mut lights = Vec::new();
        // Class names that look like lights but are none of the entities the
        // feature writes. Logged with the counts so a map that spells its sun
        // entity differently can be diagnosed from vibekill.log.
        let mut other_light_classes: Vec<String> = Vec::new();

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
                let Some(class) = self.entity_schema_name(entity) else {
                    continue;
                };

                if is_sky_class(&class) {
                    skies.push((handle, entity));
                } else if is_probe_class(&class) {
                    probes.push((handle, entity));
                } else if is_tonemap_class(&class) {
                    tonemap = Some((handle, entity));
                } else if is_post_process_class(&class) {
                    post_process.push(handle);
                } else if is_cubemap_fog_class(&class) {
                    cubemap_fogs.push((handle, entity));
                } else if is_global_light_class(&class) {
                    global_light = Some((handle, entity));
                } else if is_fog_class(&class) {
                    fog = Some((handle, entity));
                } else if is_light_class(&class) {
                    lights.push((handle, entity));
                } else if (class.contains("light") || class.contains("Light"))
                    && other_light_classes.len() < 8
                    && !other_light_classes.iter().any(|known| known == &class)
                {
                    other_light_classes.push(class);
                }
            }
        }

        let counts = (
            skies.len(),
            global_light.is_some(),
            fog.is_some(),
            lights.len(),
            probes.len(),
            tonemap.is_some(),
            cubemap_fogs.len(),
            post_process.len(),
        );
        if state.last_scan_counts != Some(counts) {
            state.last_scan_counts = Some(counts);
            logging::info(format!(
                "night mode: entities sky={} global_light={} fog={} lights={} probe={} tonemap={} cubemap_fog={} post_process={} other_lights={:?}",
                counts.0,
                counts.1,
                counts.2,
                counts.3,
                counts.4,
                counts.5,
                counts.6,
                counts.7,
                other_light_classes
            ));
        }
        state.tonemap_target = tonemap;

        let old_skies = std::mem::take(&mut state.sky);
        state.sky = skies
            .into_iter()
            .map(|(handle, entity)| {
                let previous = old_skies
                    .iter()
                    .find(|target| target.handle == handle && target.entity == entity);
                SkyTarget {
                    handle,
                    entity,
                    original: previous.and_then(|target| target.original),
                    last_refresh: previous.and_then(|target| target.last_refresh),
                }
            })
            .collect();

        let old_light = state.global_light.take();
        let (light_original, light_refresh) = old_light
            .filter(|target| Some((target.handle, target.entity)) == global_light)
            .map(|target| (target.original, target.last_refresh))
            .unwrap_or((None, None));
        state.global_light = global_light.map(|(handle, entity)| GlobalLightTarget {
            handle,
            entity,
            original: light_original,
            last_refresh: light_refresh,
        });

        let old_fog = state.fog.take();
        let (fog_original, fog_refresh) = old_fog
            .filter(|target| Some((target.handle, target.entity)) == fog)
            .map(|target| (target.original, target.last_refresh))
            .unwrap_or((None, None));
        state.fog = fog.map(|(handle, entity)| FogTarget {
            handle,
            entity,
            original: fog_original,
            last_refresh: fog_refresh,
        });

        let old_cubemap_fogs = std::mem::take(&mut state.cubemap_fog);
        state.cubemap_fog = cubemap_fogs
            .into_iter()
            .map(|(handle, entity)| {
                let previous = old_cubemap_fogs
                    .iter()
                    .find(|target| target.handle == handle && target.entity == entity);
                CubemapFogTarget {
                    handle,
                    entity,
                    original: previous.and_then(|target| target.original),
                    last_refresh: previous.and_then(|target| target.last_refresh),
                }
            })
            .collect();

        // The post-processing pass tracks only the camera's active volume, so
        // the scanned handles are used for the log count and nothing else.

        let old_probes = std::mem::take(&mut state.probe);
        state.probe = probes
            .into_iter()
            .map(|(handle, entity)| {
                let previous = old_probes
                    .iter()
                    .find(|target| target.handle == handle && target.entity == entity);
                ProbeTarget {
                    handle,
                    entity,
                    original: previous.and_then(|target| target.original),
                    last_refresh: previous.and_then(|target| target.last_refresh),
                }
            })
            .collect();

        let old_lights = std::mem::take(&mut state.lights);
        state.lights = lights
            .into_iter()
            .map(|(handle, entity)| {
                let previous = old_lights
                    .iter()
                    .find(|target| target.handle == handle && target.entity == entity);
                BarnLightTarget {
                    handle,
                    entity,
                    original: previous.and_then(|target| target.original),
                    last_refresh: previous.and_then(|target| target.last_refresh),
                }
            })
            .collect();

        let elapsed = scan_start.elapsed();
        if elapsed >= Duration::from_millis(10) {
            logging::warn(format!(
                "night mode: entity scan took {} ms ({} lights, {} probes)",
                elapsed.as_millis(),
                state.lights.len(),
                state.probe.len()
            ));
        }
    }

    /// Re-validates a cached entity address against its handle.
    ///
    /// The 2 s entity scan resolves the class once; every tick only needs to
    /// prove that the cached pointer still belongs to the same handle. Walking
    /// the handle table and reading the schema name again for each of the 200+
    /// lights was the night-mode frame cost.
    unsafe fn night_entity(&self, handle: u32, entity: usize) -> Option<usize> {
        if entity == 0 || !self.readable(entity, ENTITY_READ_SPAN) {
            return None;
        }
        let identity = platform::read_ptr(add(entity, 0x10)?)?;
        if !self.readable(identity, cs2::ENTITY_IDENTITY_SIZE) {
            return None;
        }
        (platform::read::<u32>(identity + cs2::IDENTITY_HANDLE)? == handle).then_some(entity)
    }

    unsafe fn apply_night_sky(
        &self,
        lighting: &crate::cs2::schema::LightingOffsets,
        state: &mut NightModeState,
    ) {
        for target in &mut state.sky {
            let Some(entity) = self.night_entity(target.handle, target.entity) else {
                continue;
            };
            if target.original.is_none() {
                target.original = self.read_sky_original(entity, lighting);
            }
            let Some(original) = target.original else {
                continue;
            };
            if !original.brightness.is_finite() || !(0.0..=1000.0).contains(&original.brightness) {
                // The field layout does not look like a `C_EnvSky`; writing
                // would corrupt unrelated entity data.
                continue;
            }

            // A dim blue tint turns the daytime sky into a moonlit night and,
            // through `m_vTintColorLightingOnly`, also colours the light the
            // sky casts on the map.
            self.write_field::<bool>(entity, lighting.sky.start_disabled, false);
            self.write_field::<bool>(entity, lighting.sky.enabled, true);
            self.write_field::<[u8; 4]>(entity, lighting.sky.tint, [40, 64, 122, 255]);
            self.write_field::<[u8; 4]>(entity, lighting.sky.tint_lighting, [40, 64, 122, 255]);
            self.write_field::<f32>(entity, lighting.sky.brightness, 0.5);
            if !NIGHT_SKY_LOGGED.swap(true, Ordering::Relaxed) {
                let readback = self.field::<[u8; 4]>(entity, lighting.sky.tint);
                logging::info(format!(
                    "night mode: C_EnvSky entity={entity:#x} tint@{:#x} brightness@{:#x} enabled@{:#x} original={original:?} readback={readback:?}",
                    lighting.sky.tint,
                    lighting.sky.brightness,
                    lighting.sky.enabled,
                ));
            }
            let refresh = target
                .last_refresh
                .map_or(true, |last| last.elapsed() >= Duration::from_secs(1));
            if refresh {
                self.refresh_entity_state(entity, "C_EnvSky");
                self.refresh_skybox(entity);
                target.last_refresh = Some(Instant::now());
            }
        }
    }

    /// Dims the map's baked light probe volume.
    ///
    /// Maps built after the CS2 lighting rework ship no `env_global_light`:
    /// their sun and ambient light live in `env_combined_light_probe_volume`,
    /// and its colour/brightness scale that baked light when it is drawn.
    /// Writing those two fields is what actually darkens the world on those
    /// maps; the `env_sky` tint alone only changes the skybox.
    unsafe fn apply_night_probe(
        &self,
        lighting: &crate::cs2::schema::LightingOffsets,
        state: &mut NightModeState,
    ) {
        let volume_count = state.probe.len();
        for target in &mut state.probe {
            let Some(entity) = self.night_entity(target.handle, target.entity) else {
                continue;
            };
            if target.original.is_none() {
                target.original = self.read_probe_original(entity, lighting);
            }
            let Some(original) = target.original else {
                continue;
            };
            if !original.brightness.is_finite() || !(0.0..=1000.0).contains(&original.brightness) {
                if !NIGHT_PROBE_LAYOUT_WARNED.swap(true, Ordering::Relaxed) {
                    logging::warn(format!(
                        "night mode: C_EnvCombinedLightProbeVolume layout looks wrong (brightness={}), skipping the probe volume",
                        original.brightness
                    ));
                }
                continue;
            }

            // Moonlit ambient: a cold blue tint at a third of the baked
            // brightness. Every volume of the map is written (a modern CS2
            // map ships dozens, one per region), otherwise the untouched
            // volumes keep the world bright.
            self.write_field::<[u8; 4]>(entity, lighting.probe.color, PROBE_TINT);
            self.write_field::<f32>(
                entity,
                lighting.probe.brightness,
                original.brightness.clamp(0.0, 1000.0) * PROBE_DIM,
            );
            self.write_field::<u8>(entity, lighting.probe.start_disabled, 0);
            self.write_field::<u8>(entity, lighting.probe.enabled, 1);
            if !NIGHT_PROBE_LOGGED.swap(true, Ordering::Relaxed) {
                let color = self.field::<[u8; 4]>(entity, lighting.probe.color);
                let brightness = self.field::<f32>(entity, lighting.probe.brightness);
                logging::info(format!(
                    "night mode: C_EnvCombinedLightProbeVolume entity={entity:#x} color@{:#x} brightness@{:#x} original={original:?} readback={color:?}/{brightness:?} volumes={}",
                    lighting.probe.color,
                    lighting.probe.brightness,
                    volume_count
                ));
            }

            // A raw field write does not reach the renderer: the light probe
            // volume's render state is rebuilt from its change callback
            // (`PostDataUpdate`), exactly like the sky. Without this call the
            // readback shows the new brightness while the world stays lit.
            if refresh_due(target.last_refresh, target.handle) {
                self.refresh_entity_state(entity, "C_EnvCombinedLightProbeVolume");
                target.last_refresh = Some(Instant::now());
            }
        }
    }

    unsafe fn apply_night_global_light(
        &self,
        lighting: &crate::cs2::schema::LightingOffsets,
        state: &mut NightModeState,
    ) {
        let Some(target) = state.global_light.as_mut() else {
            return;
        };
        let Some(entity) = self.night_entity(target.handle, target.entity) else {
            return;
        };
        if target.original.is_none() {
            target.original = self.read_global_light_original(entity, lighting);
        }
        let Some(original) = target.original else {
            return;
        };

        // The sun entity's fields sit in the embedded `CGlobalLightBase`.
        // Refuse to write when the read values do not look like a light: a
        // stale layout would otherwise scramble the entity.
        let plausible = original.light_scale.is_finite()
            && (0.0..=1000.0).contains(&original.light_scale)
            && original.ambient_scale1.is_finite()
            && original.light_color[3] >= 128;
        if !plausible {
            if !NIGHT_GLOBAL_LAYOUT_WARNED.swap(true, Ordering::Relaxed) {
                logging::warn(format!(
                    "night mode: C_GlobalLight layout looks wrong (color={:?} scale={}), skipping the sun",
                    original.light_color, original.light_scale
                ));
            }
            return;
        }

        let light = &lighting.global_light;
        // Moonlight: low sun angle, pale blue disc, dim blue ambient. The
        // sun disc becomes the moon and the map is lit by ambient/fog only.
        self.write_field::<[f32; 3]>(entity, light.angles, [28.0, 140.0, 0.0]);
        self.write_field::<[u8; 4]>(entity, light.light_color, [170, 195, 255, 255]);
        self.write_field::<[u8; 4]>(entity, light.ambient1, [26, 36, 72, 255]);
        self.write_field::<[u8; 4]>(entity, light.ambient2, [18, 26, 54, 255]);
        self.write_field::<[u8; 4]>(entity, light.ambient3, [12, 18, 38, 255]);
        self.write_field::<f32>(entity, light.ambient_scale1, 0.3);
        self.write_field::<f32>(entity, light.ambient_scale2, 0.2);
        self.write_field::<f32>(entity, light.ground_scale, 0.3);
        self.write_field::<f32>(entity, light.light_scale, 0.2);
        self.write_field::<f32>(entity, light.cloud_scale, 0.15);
        self.write_field::<f32>(entity, light.cloud1_speed, 0.0);
        self.write_field::<f32>(entity, light.cloud2_speed, 0.0);

        if !NIGHT_SUN_LOGGED.swap(true, Ordering::Relaxed) {
            logging::info(format!(
                "night mode: env_global_light entity={entity:#x} color@{:#x} scale@{:#x} original_scale={}",
                light.light_color, light.light_scale, original.light_scale
            ));
        }
        let refresh = target
            .last_refresh
            .map_or(true, |last| last.elapsed() >= Duration::from_secs(1));
        if refresh {
            self.refresh_entity_state(entity, "C_GlobalLight");
            target.last_refresh = Some(Instant::now());
        }
    }

    unsafe fn apply_night_fog(
        &self,
        lighting: &crate::cs2::schema::LightingOffsets,
        state: &mut NightModeState,
    ) {
        let Some(target) = state.fog.as_mut() else {
            return;
        };
        let Some(entity) = self.night_entity(target.handle, target.entity) else {
            return;
        };
        if target.original.is_none() {
            target.original = self.read_fog_original(entity, lighting);
        }
        let Some(original) = target.original else {
            return;
        };
        if !original.strength.is_finite() || !(0.0..=1000.0).contains(&original.strength) {
            if !NIGHT_FOG_LAYOUT_WARNED.swap(true, Ordering::Relaxed) {
                logging::warn(format!(
                    "night mode: C_GradientFog layout looks wrong (strength={}), skipping the fog",
                    original.strength
                ));
            }
            return;
        }

        // The geometry comes from the reference night map (`de_ancient_night`,
        // see the world dumps): short range, strong height fog and the opacity
        // that makes the horizon read as night haze. Only the colour is ours —
        // it matches the moonlight sky tint instead of the reference's lighter
        // blue, which only works over a baked night lightmap.
        self.write_field::<[u8; 4]>(entity, lighting.fog.color, [30, 42, 70, 255]);
        self.write_field::<f32>(entity, lighting.fog.strength, 1.0);
        self.write_field::<f32>(entity, lighting.fog.start_distance, 1.0);
        self.write_field::<f32>(entity, lighting.fog.end_distance, 3000.0);
        self.write_field::<u8>(entity, lighting.fog.height_fog_enabled, 1);
        self.write_field::<f32>(entity, lighting.fog.start_height, -200.0);
        self.write_field::<f32>(entity, lighting.fog.end_height, 400.0);
        self.write_field::<f32>(entity, lighting.fog.max_opacity, 0.7);
        self.write_field::<f32>(entity, lighting.fog.falloff, 2.0);
        self.write_field::<f32>(entity, lighting.fog.vertical_exponent, 1.5);
        self.write_field::<f32>(entity, lighting.fog.fade_time, 1.0);
        self.write_field::<u8>(entity, lighting.fog.start_disabled, 0);
        self.write_field::<u8>(entity, lighting.fog.enabled, 1);
        if !NIGHT_FOG_LOGGED.swap(true, Ordering::Relaxed) {
            let color = self.field::<[u8; 4]>(entity, lighting.fog.color);
            let opacity = self.field::<f32>(entity, lighting.fog.max_opacity);
            logging::info(format!(
                "night mode: C_GradientFog entity={entity:#x} color@{:#x} opacity@{:#x} readback={color:?}/{opacity:?} original={original:?}",
                lighting.fog.color, lighting.fog.max_opacity
            ));
        }

        let refresh = target
            .last_refresh
            .map_or(true, |last| last.elapsed() >= Duration::from_secs(1));
        if refresh {
            self.refresh_entity_state(entity, "C_GradientFog");
            target.last_refresh = Some(Instant::now());
        }
    }

    unsafe fn apply_night_lights(
        &self,
        lighting: &crate::cs2::schema::LightingOffsets,
        state: &mut NightModeState,
    ) {
        let light_count = state.lights.len();
        for target in &mut state.lights {
            let Some(entity) = self.night_entity(target.handle, target.entity) else {
                continue;
            };
            if target.original.is_none() {
                let original = self.read_barn_light_original(entity, lighting);
                // A wrong layout would read garbage; do not write it back.
                if original.is_some_and(|original| {
                    original.brightness.is_finite() && (0.0..=1.0e6).contains(&original.brightness)
                }) {
                    target.original = original;
                }
            }
            if target.original.is_none() {
                continue;
            }

            // A reference night map keeps every lamp enabled and just sits
            // in the dark around them, so the lights are scaled rather than
            // switched off. Scaling the stored original each frame keeps the
            // write idempotent; disabling night mode writes it back whole.
            let Some(original) = target.original else {
                continue;
            };
            self.write_field::<u8>(entity, lighting.barn_light.enabled, original.enabled);
            self.write_field::<f32>(
                entity,
                lighting.barn_light.brightness,
                original.brightness * LIGHT_DIM,
            );
            self.write_field::<f32>(
                entity,
                lighting.barn_light.brightness_scale,
                original.brightness_scale * LIGHT_DIM,
            );
            self.write_field::<i32>(
                entity,
                lighting.barn_light.direct_light,
                original.direct_light,
            );
            self.write_field::<f32>(
                entity,
                lighting.barn_light.fog_strength,
                original.fog_strength * LIGHT_DIM,
            );
            if !NIGHT_LIGHTS_LOGGED.swap(true, Ordering::Relaxed) {
                let brightness = self.field::<f32>(entity, lighting.barn_light.brightness);
                logging::info(format!(
                    "night mode: C_BarnLight entity={entity:#x} brightness@{:#x} readback={brightness:?} original={:?} lights={}",
                    lighting.barn_light.brightness,
                    target.original,
                    light_count
                ));
            }
        }
    }

    unsafe fn restore_night_sky(
        &self,
        lighting: &crate::cs2::schema::LightingOffsets,
        state: &mut NightModeState,
    ) {
        for target in &mut state.sky {
            if let (Some(original), Some(entity)) = (
                target.original,
                self.night_entity(target.handle, target.entity),
            ) {
                self.write_field::<[u8; 4]>(entity, lighting.sky.tint, original.tint);
                self.write_field::<[u8; 4]>(
                    entity,
                    lighting.sky.tint_lighting,
                    original.tint_lighting,
                );
                self.write_field::<f32>(entity, lighting.sky.brightness, original.brightness);
                self.write_field::<bool>(
                    entity,
                    lighting.sky.start_disabled,
                    original.start_disabled,
                );
                self.write_field::<bool>(entity, lighting.sky.enabled, original.enabled);
                self.refresh_entity_state(entity, "C_EnvSky");
                self.refresh_skybox(entity);
                target.last_refresh = None;
            }
            target.original = None;
        }
    }

    unsafe fn restore_night_probe(
        &self,
        lighting: &crate::cs2::schema::LightingOffsets,
        state: &mut NightModeState,
    ) {
        for target in &mut state.probe {
            if let (Some(original), Some(entity)) = (
                target.original,
                self.night_entity(target.handle, target.entity),
            ) {
                self.write_field::<[u8; 4]>(entity, lighting.probe.color, original.color);
                self.write_field::<f32>(entity, lighting.probe.brightness, original.brightness);
                self.write_field::<u8>(
                    entity,
                    lighting.probe.start_disabled,
                    original.start_disabled,
                );
                self.write_field::<u8>(entity, lighting.probe.enabled, original.enabled);
                self.refresh_entity_state(entity, "C_EnvCombinedLightProbeVolume");
            }
            target.original = None;
            target.last_refresh = None;
        }
    }

    unsafe fn restore_night_global_light(
        &self,
        lighting: &crate::cs2::schema::LightingOffsets,
        state: &mut NightModeState,
    ) {
        if let Some(target) = state.global_light.as_mut() {
            if let (Some(original), Some(entity)) = (
                target.original,
                self.night_entity(target.handle, target.entity),
            ) {
                let light = &lighting.global_light;
                self.write_field::<[f32; 3]>(entity, light.angles, original.angles);
                self.write_field::<[u8; 4]>(entity, light.light_color, original.light_color);
                self.write_field::<[u8; 4]>(entity, light.ambient1, original.ambient1);
                self.write_field::<[u8; 4]>(entity, light.ambient2, original.ambient2);
                self.write_field::<[u8; 4]>(entity, light.ambient3, original.ambient3);
                self.write_field::<f32>(entity, light.ambient_scale1, original.ambient_scale1);
                self.write_field::<f32>(entity, light.ambient_scale2, original.ambient_scale2);
                self.write_field::<f32>(entity, light.ground_scale, original.ground_scale);
                self.write_field::<f32>(entity, light.light_scale, original.light_scale);
                self.write_field::<f32>(entity, light.cloud_scale, original.cloud_scale);
                self.write_field::<f32>(entity, light.cloud1_speed, original.cloud1_speed);
                self.write_field::<f32>(entity, light.cloud2_speed, original.cloud2_speed);
                self.refresh_entity_state(entity, "C_GlobalLight");
            }
            target.original = None;
            target.last_refresh = None;
        }
    }

    unsafe fn restore_night_fog(
        &self,
        lighting: &crate::cs2::schema::LightingOffsets,
        state: &mut NightModeState,
    ) {
        if let Some(target) = state.fog.as_mut() {
            if let (Some(original), Some(entity)) = (
                target.original,
                self.night_entity(target.handle, target.entity),
            ) {
                self.write_field::<[u8; 4]>(entity, lighting.fog.color, original.color);
                self.write_field::<f32>(entity, lighting.fog.strength, original.strength);
                self.write_field::<f32>(
                    entity,
                    lighting.fog.start_distance,
                    original.start_distance,
                );
                self.write_field::<f32>(entity, lighting.fog.end_distance, original.end_distance);
                self.write_field::<u8>(
                    entity,
                    lighting.fog.height_fog_enabled,
                    original.height_fog_enabled,
                );
                self.write_field::<f32>(entity, lighting.fog.start_height, original.start_height);
                self.write_field::<f32>(entity, lighting.fog.end_height, original.end_height);
                self.write_field::<f32>(entity, lighting.fog.max_opacity, original.max_opacity);
                self.write_field::<f32>(entity, lighting.fog.falloff, original.falloff);
                self.write_field::<f32>(
                    entity,
                    lighting.fog.vertical_exponent,
                    original.vertical_exponent,
                );
                self.write_field::<f32>(entity, lighting.fog.fade_time, original.fade_time);
                self.write_field::<u8>(
                    entity,
                    lighting.fog.start_disabled,
                    original.start_disabled,
                );
                self.write_field::<u8>(entity, lighting.fog.enabled, original.enabled);
                self.refresh_entity_state(entity, "C_GradientFog");
            }
            target.original = None;
            target.last_refresh = None;
        }
    }

    /// Night haze over the sky cubemap.
    ///
    /// `C_EnvCubemapFog` is not baked into the lightmaps, so unlike the sun it
    /// can be changed on any map. The reference night map moves the start
    /// distance to 0 and raises the opacity to 0.9, which fades distant
    /// geometry into the sky instead of into the day horizon; the altitude
    /// values below are adapted to our own (baked, higher) world so the haze
    /// starts at the same place the gradient fog does.
    unsafe fn apply_night_cubemap_fog(
        &self,
        lighting: &crate::cs2::schema::LightingOffsets,
        state: &mut NightModeState,
    ) {
        for target in &mut state.cubemap_fog {
            let Some(entity) = self.night_entity(target.handle, target.entity) else {
                continue;
            };
            if target.original.is_none() {
                target.original = self.read_cubemap_fog_original(entity, lighting);
            }
            let Some(original) = target.original else {
                continue;
            };
            // A wrong layout reads garbage here; refuse to write it.
            if !original.end_distance.is_finite()
                || !(1.0..=100_000.0).contains(&original.end_distance)
            {
                continue;
            }

            let fog = &lighting.cubemap_fog;
            self.write_field::<f32>(entity, fog.start_distance, 0.0);
            self.write_field::<f32>(entity, fog.end_distance, 3000.0);
            self.write_field::<u8>(entity, fog.height_fog_enabled, 1);
            self.write_field::<f32>(entity, fog.height_end, 400.0);
            self.write_field::<f32>(entity, fog.height_exponent, 1.0);
            self.write_field::<f32>(entity, fog.lod_bias, 0.5);
            self.write_field::<f32>(entity, fog.max_opacity, 0.85);
            self.write_field::<u8>(entity, fog.active, 1);
            if !NIGHT_CUBEMAP_FOG_LOGGED.swap(true, Ordering::Relaxed) {
                let opacity = self.field::<f32>(entity, fog.max_opacity);
                logging::info(format!(
                    "night mode: C_EnvCubemapFog entity={entity:#x} opacity@{:#x} readback={opacity:?} original={original:?}",
                    fog.max_opacity
                ));
            }
            let refresh = target
                .last_refresh
                .map_or(true, |last| last.elapsed() >= Duration::from_secs(1));
            if refresh {
                self.refresh_entity_state(entity, "C_EnvCubemapFog");
                target.last_refresh = Some(Instant::now());
            }
        }
    }

    unsafe fn restore_night_cubemap_fog(
        &self,
        lighting: &crate::cs2::schema::LightingOffsets,
        state: &mut NightModeState,
    ) {
        for target in &mut state.cubemap_fog {
            if let (Some(original), Some(entity)) = (
                target.original,
                self.night_entity(target.handle, target.entity),
            ) {
                let fog = &lighting.cubemap_fog;
                self.write_field::<f32>(entity, fog.start_distance, original.start_distance);
                self.write_field::<f32>(entity, fog.end_distance, original.end_distance);
                self.write_field::<f32>(entity, fog.falloff, original.falloff);
                self.write_field::<u8>(entity, fog.height_fog_enabled, original.height_fog_enabled);
                self.write_field::<f32>(entity, fog.height_end, original.height_end);
                self.write_field::<f32>(entity, fog.height_exponent, original.height_exponent);
                self.write_field::<f32>(entity, fog.lod_bias, original.lod_bias);
                self.write_field::<f32>(entity, fog.max_opacity, original.max_opacity);
                self.write_field::<u8>(entity, fog.active, original.active);
                self.refresh_entity_state(entity, "C_EnvCubemapFog");
            }
            target.original = None;
            target.last_refresh = None;
        }
    }

    unsafe fn read_cubemap_fog_original(
        &self,
        entity: usize,
        lighting: &crate::cs2::schema::LightingOffsets,
    ) -> Option<CubemapFogOriginal> {
        let fog = &lighting.cubemap_fog;
        Some(CubemapFogOriginal {
            start_distance: self.field::<f32>(entity, fog.start_distance)?,
            end_distance: self.field::<f32>(entity, fog.end_distance)?,
            falloff: self.field::<f32>(entity, fog.falloff)?,
            height_fog_enabled: self.field::<u8>(entity, fog.height_fog_enabled)?,
            height_end: self.field::<f32>(entity, fog.height_end)?,
            height_exponent: self.field::<f32>(entity, fog.height_exponent)?,
            lod_bias: self.field::<f32>(entity, fog.lod_bias)?,
            active: self.field::<u8>(entity, fog.active)?,
            max_opacity: self.field::<f32>(entity, fog.max_opacity)?,
        })
    }

    unsafe fn restore_night_lights(
        &self,
        lighting: &crate::cs2::schema::LightingOffsets,
        state: &mut NightModeState,
    ) {
        for target in &mut state.lights {
            if let Some(original) = target.original.take() {
                let Some(entity) = self.entity_from_handle(target.handle) else {
                    continue;
                };
                if !self
                    .entity_schema_name(entity)
                    .is_some_and(|class| is_light_class(&class))
                {
                    continue;
                }
                self.write_field::<u8>(entity, lighting.barn_light.enabled, original.enabled);
                self.write_field::<f32>(
                    entity,
                    lighting.barn_light.brightness,
                    original.brightness,
                );
                self.write_field::<f32>(
                    entity,
                    lighting.barn_light.brightness_scale,
                    original.brightness_scale,
                );
                self.write_field::<i32>(
                    entity,
                    lighting.barn_light.direct_light,
                    original.direct_light,
                );
                self.write_field::<f32>(
                    entity,
                    lighting.barn_light.fog_strength,
                    original.fog_strength,
                );
                self.refresh_entity_state(entity, "C_BarnLight");
            }
            target.last_refresh = None;
        }
    }

    unsafe fn read_sky_original(
        &self,
        entity: usize,
        lighting: &crate::cs2::schema::LightingOffsets,
    ) -> Option<SkyOriginal> {
        Some(SkyOriginal {
            tint: self.field::<[u8; 4]>(entity, lighting.sky.tint)?,
            tint_lighting: self.field::<[u8; 4]>(entity, lighting.sky.tint_lighting)?,
            brightness: self.field::<f32>(entity, lighting.sky.brightness)?,
            start_disabled: self.field::<bool>(entity, lighting.sky.start_disabled)?,
            enabled: self.field::<bool>(entity, lighting.sky.enabled)?,
        })
    }

    unsafe fn read_global_light_original(
        &self,
        entity: usize,
        lighting: &crate::cs2::schema::LightingOffsets,
    ) -> Option<GlobalLightOriginal> {
        let light = &lighting.global_light;
        Some(GlobalLightOriginal {
            angles: self.field::<[f32; 3]>(entity, light.angles)?,
            light_color: self.field::<[u8; 4]>(entity, light.light_color)?,
            ambient1: self.field::<[u8; 4]>(entity, light.ambient1)?,
            ambient2: self.field::<[u8; 4]>(entity, light.ambient2)?,
            ambient3: self.field::<[u8; 4]>(entity, light.ambient3)?,
            ambient_scale1: self.field::<f32>(entity, light.ambient_scale1)?,
            ambient_scale2: self.field::<f32>(entity, light.ambient_scale2)?,
            ground_scale: self.field::<f32>(entity, light.ground_scale)?,
            light_scale: self.field::<f32>(entity, light.light_scale)?,
            cloud_scale: self.field::<f32>(entity, light.cloud_scale)?,
            cloud1_speed: self.field::<f32>(entity, light.cloud1_speed)?,
            cloud2_speed: self.field::<f32>(entity, light.cloud2_speed)?,
        })
    }

    unsafe fn read_fog_original(
        &self,
        entity: usize,
        lighting: &crate::cs2::schema::LightingOffsets,
    ) -> Option<FogOriginal> {
        Some(FogOriginal {
            color: self.field::<[u8; 4]>(entity, lighting.fog.color)?,
            strength: self.field::<f32>(entity, lighting.fog.strength)?,
            start_disabled: self.field::<u8>(entity, lighting.fog.start_disabled)?,
            enabled: self.field::<u8>(entity, lighting.fog.enabled)?,
            start_distance: self.field::<f32>(entity, lighting.fog.start_distance)?,
            end_distance: self.field::<f32>(entity, lighting.fog.end_distance)?,
            height_fog_enabled: self.field::<u8>(entity, lighting.fog.height_fog_enabled)?,
            start_height: self.field::<f32>(entity, lighting.fog.start_height)?,
            end_height: self.field::<f32>(entity, lighting.fog.end_height)?,
            max_opacity: self.field::<f32>(entity, lighting.fog.max_opacity)?,
            falloff: self.field::<f32>(entity, lighting.fog.falloff)?,
            vertical_exponent: self.field::<f32>(entity, lighting.fog.vertical_exponent)?,
            fade_time: self.field::<f32>(entity, lighting.fog.fade_time)?,
        })
    }

    unsafe fn read_probe_original(
        &self,
        entity: usize,
        lighting: &crate::cs2::schema::LightingOffsets,
    ) -> Option<ProbeOriginal> {
        Some(ProbeOriginal {
            color: self.field::<[u8; 4]>(entity, lighting.probe.color)?,
            brightness: self.field::<f32>(entity, lighting.probe.brightness)?,
            start_disabled: self.field::<u8>(entity, lighting.probe.start_disabled)?,
            enabled: self.field::<u8>(entity, lighting.probe.enabled)?,
        })
    }

    unsafe fn read_barn_light_original(
        &self,
        entity: usize,
        lighting: &crate::cs2::schema::LightingOffsets,
    ) -> Option<BarnLightOriginal> {
        Some(BarnLightOriginal {
            enabled: self.field::<u8>(entity, lighting.barn_light.enabled)?,
            brightness: self.field::<f32>(entity, lighting.barn_light.brightness)?,
            brightness_scale: self.field::<f32>(entity, lighting.barn_light.brightness_scale)?,
            direct_light: self.field::<i32>(entity, lighting.barn_light.direct_light)?,
            fog_strength: self.field::<f32>(entity, lighting.barn_light.fog_strength)?,
        })
    }

    unsafe fn live_handle(&self, camera: usize, offset: i32) -> Option<usize> {
        if offset <= 0 {
            return None;
        }
        let address = add(camera, offset)?;
        if !self.readable(address, std::mem::size_of::<u32>()) {
            return None;
        }
        let handle = platform::read::<u32>(address)?;
        if handle == 0 || handle == cs2::INVALID_ENTITY_HANDLE {
            return None;
        }
        self.entity_from_handle(handle)
    }

    unsafe fn apply_post_process(
        &self,
        world: &crate::cs2::schema::WorldOffsets,
        view: &crate::features::NightModeView,
        state: &mut NightModeState,
        camera_volume: Option<usize>,
    ) {
        // Only the volume the camera is actually inside may be written. Maps
        // ship several volumes (de_ancient has five); writing all of them was
        // both unnecessary and a source of unstable behaviour after a map
        // change. When the camera leaves its volume, restore what was written.
        let Some(volume) = camera_volume else {
            self.restore_post_process(world, state);
            return;
        };

        // Track exactly one active volume. On a change the old target is
        // dropped without writing: its memory may already be reused.
        let current = state
            .post_process
            .first()
            .and_then(|target| self.post_process_entity(target));
        if current != Some(volume) {
            state.post_process.clear();
            state.post_process.push(PostProcessTarget {
                entity: volume,
                original: None,
            });
        }
        let Some(target) = state.post_process.first_mut() else {
            return;
        };

        // The night itself comes from the world light scale and the sky/fog
        // pass, so exposure is the last trim. Pinning min and max to the same
        // low value killed the auto-exposure and looked like a translucent
        // black overlay; keeping a range restores the contrast of a real night.
        let exposure = night_exposure(view.brightness);
        if target.original.is_none() {
            target.original = self.read_post_process(volume, world);
        }
        if target.original.is_none() {
            return;
        }
        self.write_field::<u8>(volume, world.pp_exposure_control, 1);
        self.write_field::<f32>(volume, world.pp_fade_up, 0.0);
        self.write_field::<f32>(volume, world.pp_fade_down, 0.0);
        self.write_field::<f32>(volume, world.pp_smoothing, 0.0);
        self.write_field::<f32>(volume, world.pp_compensation, view.compensation);
        self.write_field::<f32>(volume, world.pp_min_exposure, exposure * 0.45);
        self.write_field::<f32>(volume, world.pp_max_exposure, exposure);

        if !NIGHT_EXPOSURE_LOGGED.swap(true, Ordering::Relaxed) {
            let readback = (
                self.field::<f32>(volume, world.pp_min_exposure),
                self.field::<f32>(volume, world.pp_max_exposure),
            );
            logging::info(format!(
                "night mode: post-processing written to the active volume min/max={readback:?} target_exposure={exposure:.2}"
            ));
        }
    }

    /// Entity of the tracked post-processing volume.
    unsafe fn post_process_entity(&self, target: &PostProcessTarget) -> Option<usize> {
        if target.entity == 0 {
            return None;
        }
        // Cached from the camera chain, so re-check the class: after a map
        // change the address can belong to a different entity.
        let class = self.entity_schema_name(target.entity)?;
        is_post_process_class(&class).then_some(target.entity)
    }

    unsafe fn apply_tonemap(
        &self,
        controller: usize,
        world: &crate::cs2::schema::WorldOffsets,
        view: &crate::features::NightModeView,
        state: &mut NightModeState,
    ) {
        let Some(original) = self.read_tonemap(controller, world) else {
            return;
        };
        if state.tonemap.map(|(address, _)| address) != Some(controller) {
            state.tonemap = Some((controller, original));
        }

        let exposure = night_exposure(view.brightness);
        self.write_field::<f32>(controller, world.tm_min_exposure, exposure * 0.45);
        self.write_field::<f32>(controller, world.tm_max_exposure, exposure);
        self.write_field::<f32>(controller, world.tm_adapt_up, 0.0);
        self.write_field::<f32>(controller, world.tm_adapt_down, 0.0);
        self.write_field::<f32>(controller, world.tm_smoothing, 0.0);
    }

    unsafe fn read_post_process(
        &self,
        volume: usize,
        world: &crate::cs2::schema::WorldOffsets,
    ) -> Option<PostProcessOriginal> {
        Some(PostProcessOriginal {
            min: self.field::<f32>(volume, world.pp_min_exposure)?,
            max: self.field::<f32>(volume, world.pp_max_exposure)?,
            compensation: self.field::<f32>(volume, world.pp_compensation)?,
            fade_up: self.field::<f32>(volume, world.pp_fade_up)?,
            fade_down: self.field::<f32>(volume, world.pp_fade_down)?,
            smoothing: self.field::<f32>(volume, world.pp_smoothing)?,
            exposure_control: self.field::<u8>(volume, world.pp_exposure_control)?,
        })
    }

    unsafe fn read_tonemap(
        &self,
        controller: usize,
        world: &crate::cs2::schema::WorldOffsets,
    ) -> Option<TonemapOriginal> {
        Some(TonemapOriginal {
            min: self.field::<f32>(controller, world.tm_min_exposure)?,
            max: self.field::<f32>(controller, world.tm_max_exposure)?,
            adapt_up: self.field::<f32>(controller, world.tm_adapt_up)?,
            adapt_down: self.field::<f32>(controller, world.tm_adapt_down)?,
            smoothing: self.field::<f32>(controller, world.tm_smoothing)?,
        })
    }

    unsafe fn restore_post_process(
        &self,
        world: &crate::cs2::schema::WorldOffsets,
        state: &mut NightModeState,
    ) {
        for target in std::mem::take(&mut state.post_process) {
            let Some(original) = target.original else {
                continue;
            };
            let Some(volume) = self.post_process_entity(&target) else {
                continue;
            };
            self.write_field::<f32>(volume, world.pp_min_exposure, original.min);
            self.write_field::<f32>(volume, world.pp_max_exposure, original.max);
            self.write_field::<f32>(volume, world.pp_compensation, original.compensation);
            self.write_field::<f32>(volume, world.pp_fade_up, original.fade_up);
            self.write_field::<f32>(volume, world.pp_fade_down, original.fade_down);
            self.write_field::<f32>(volume, world.pp_smoothing, original.smoothing);
            self.write_field::<u8>(volume, world.pp_exposure_control, original.exposure_control);
        }
    }

    unsafe fn restore_tonemap(
        &self,
        world: &crate::cs2::schema::WorldOffsets,
        current: Option<usize>,
        state: &mut NightModeState,
    ) {
        let Some((controller, original)) = state.tonemap.take() else {
            return;
        };
        if current != Some(controller) {
            return;
        }
        self.write_field::<f32>(controller, world.tm_min_exposure, original.min);
        self.write_field::<f32>(controller, world.tm_max_exposure, original.max);
        self.write_field::<f32>(controller, world.tm_adapt_up, original.adapt_up);
        self.write_field::<f32>(controller, world.tm_adapt_down, original.adapt_down);
        self.write_field::<f32>(controller, world.tm_smoothing, original.smoothing);
    }

    unsafe fn field<T: Copy>(&self, base: usize, offset: i32) -> Option<T> {
        if offset <= 0 {
            return None;
        }
        let address = add(base, offset)?;
        if !self.readable(address, std::mem::size_of::<T>()) {
            return None;
        }
        platform::read::<T>(address)
    }

    unsafe fn write_field<T: Copy>(&self, base: usize, offset: i32, value: T) -> bool {
        if offset <= 0 {
            return false;
        }
        let Some(address) = add(base, offset) else {
            return false;
        };
        if !self.writable(address, std::mem::size_of::<T>()) {
            return false;
        }
        platform::write::<T>(address, value)
    }

    fn writable(&self, address: usize, len: usize) -> bool {
        platform::contains_readable(&platform::writable_ranges(), address, len)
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
