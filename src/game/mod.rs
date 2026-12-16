//! Reads the CS2 world through the offsets resolved from signatures.
//!
//! Everything here runs inside the game process, so addresses are dereferenced
//! directly. Global pointers are null-checked, and every pointer read out of
//! game data (chunks, identities, entities, the C4) is first checked against
//! [`platform::readable_ranges`]: a stale pointer or a layout change after a
//! game update used to raise SIGSEGV and make the game dump core for minutes.

pub mod chams_hook;
pub mod control;
pub mod dump;
pub mod light_hook;
pub mod particle_hook;
pub mod skybox;
pub mod w2s;

use std::ffi::c_void;
use std::ops::{Add, Div, Mul, Sub};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::core::{logging, platform};
use crate::cs2::{self, Offsets};

pub type Matrix = [[f32; 4]; 4];

/// Upper bound for a "sane" pawn health value. Public servers (and health
/// boosts) routinely push a player well past the vanilla 100 HP, so the old
/// `1..=100` filter dropped every such player as if it were not a pawn. Source
/// keeps health in a 16-bit range, so anything above this is a stale/garbage
/// read rather than a real player.
pub const MAX_HEALTH: i32 = 65_535;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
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

/// Display name for a CS2 item definition index.
///
/// Only the weapon ids the debug HUD can encounter are mapped; an unknown id
/// stays `None` so the caller can show the raw number.
pub fn weapon_name(index: u16) -> Option<&'static str> {
    Some(match index {
        1 => "Desert Eagle",
        2 => "Dual Berettas",
        3 => "Five-SeveN",
        4 => "Glock-18",
        7 => "AK-47",
        8 => "AUG",
        9 => "AWP",
        10 => "FAMAS",
        11 => "G3SG1",
        13 => "Galil AR",
        14 => "M249",
        16 => "M4A4",
        17 => "MAC-10",
        19 => "P90",
        23 => "MP5-SD",
        24 => "UMP-45",
        25 => "XM1014",
        26 => "PP-Bizon",
        27 => "MAG-7",
        28 => "Negev",
        29 => "Sawed-Off",
        30 => "Tec-9",
        31 => "Zeus x27",
        32 => "P2000",
        33 => "MP7",
        34 => "MP9",
        35 => "Nova",
        36 => "P250",
        38 => "SCAR-20",
        39 => "SG 553",
        40 => "SSG 08",
        42 | 59 | 500..=526 => "Knife",
        43 => "Flashbang",
        44 => "HE Grenade",
        45 => "Smoke Grenade",
        46 => "Molotov",
        47 => "Decoy Grenade",
        48 => "Incendiary Grenade",
        49 => "C4",
        57 => "Health Shot",
        60 => "M4A1-S",
        61 => "USP-S",
        63 => "CZ75-Auto",
        64 => "R8 Revolver",
        _ => return None,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spectator {
    /// Controller name. Empty when the controller could not be resolved.
    pub name: String,
    /// SteamID64 used by `CSGOAvatarImage::PopulateFromSteamID`; `None` for
    /// bots and unresolved controllers.
    pub steam_id: Option<u64>,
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
    pub is_being_planted: bool,
    pub arming_end: f32,
    pub time_to_arming_end: f32,
    /// Nearest bombsite to the C4 (`0` = A, `1` = B). `None` when the player
    /// resource or its bombsite-center getters are unavailable.
    pub bombsite: Option<i32>,
    /// Whether arming finishes before the round ends. `None` when the game
    /// rules layout could not be read (Osiris then uses fallback colours).
    pub can_finish_arming_before_round_end: Option<bool>,
}

/// Grenade type, shared by the prediction and the live projectile scanner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrenadeKind {
    He,
    Flash,
    Smoke,
    Molotov,
    Decoy,
}

/// Persistent `class_info -> grenade kind` cache.
///
/// The entity walk used to resolve the schema name (and allocate a `String`)
/// for every live entity on every tick. Class-info pointers are shared and
/// stable for the process, so one lookup per class is enough.
fn grenade_class_cache(
) -> &'static std::sync::Mutex<std::collections::HashMap<usize, Option<GrenadeKind>>> {
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<usize, Option<GrenadeKind>>>,
    > = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Drops the cached class pointers when the map changes, because the engine
/// may reuse class-info addresses for a different set of entities.
pub(crate) fn clear_grenade_class_cache() {
    grenade_class_cache()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clear();
}

impl GrenadeKind {
    /// Maps a `m_iItemDefinitionIndex` to a grenade type.
    pub fn from_item_index(index: u16) -> Option<Self> {
        match index {
            43 => Some(Self::Flash),
            44 => Some(Self::He),
            45 => Some(Self::Smoke),
            46 | 48 => Some(Self::Molotov),
            47 => Some(Self::Decoy),
            _ => None,
        }
    }

    /// Maps a client schema class name to a grenade type.
    pub fn from_class_name(name: &str) -> Option<Self> {
        match name {
            "C_HEGrenadeProjectile" => Some(Self::He),
            "C_FlashbangProjectile" => Some(Self::Flash),
            "C_SmokeGrenadeProjectile" => Some(Self::Smoke),
            "C_MolotovProjectile" => Some(Self::Molotov),
            "C_DecoyProjectile" => Some(Self::Decoy),
            _ => None,
        }
    }

    /// Item definition index used to pick the grenade icon in the overlay.
    pub fn item_index(self) -> u16 {
        match self {
            Self::Flash => 43,
            Self::He => 44,
            Self::Smoke => 45,
            Self::Molotov => 46,
            Self::Decoy => 47,
        }
    }
}

/// A live grenade projectile read from the entity list.
#[derive(Clone, Debug)]
pub struct GrenadeProjectile {
    /// Entity address; stable while the projectile is alive.
    pub entity: usize,
    pub kind: GrenadeKind,
    pub position: Vec3,
    pub velocity: Vec3,
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub curtime: f32,
    pub in_game: bool,
    /// Start time of the current round, used by the killfeed preserver.
    pub round_start_time: Option<f32>,
    pub local_pawn: Option<usize>,
    pub local_team: Option<u8>,
    /// True when the server runs a free-for-all mode (`mp_teammates_are_enemies
    /// 1`), where every other player is a valid target regardless of team.
    pub is_ffa: bool,
    pub local_ping: Option<u32>,
    pub players: Vec<Player>,
    pub spectators: Vec<Spectator>,
    pub bomb: Option<Bomb>,
    pub carried_c4: Option<CarriedC4>,
    pub view_matrix: Option<Matrix>,
    /// Local pawn eye position, view angles and velocity, used to predict a
    /// thrown grenade.
    pub local_eye_position: Option<Vec3>,
    pub local_view_angles: Option<Vec2>,
    pub local_velocity: Option<Vec3>,
    /// `C_BaseEntity::m_fFlags` of the local pawn (`FL_ONGROUND` is bit 0).
    pub local_flags: Option<u32>,
    pub local_weapon_id: Option<u16>,
    /// Live grenade projectiles; empty unless the prediction feature is on.
    pub grenades: Vec<GrenadeProjectile>,
    /// Map collision geometry for the bounce simulation.
    pub collision: Option<std::sync::Arc<crate::world::bvh::Bvh>>,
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
    pub collision_bvh: Option<std::sync::Arc<crate::world::bvh::Bvh>>,
}

/// Largest span of an entity we touch, starting at its `C_BaseEntity`
/// pointer. Every dereference below is checked against the process mapping
/// first: game pointers can be stale or follow a layout that changed with an
/// update, and a bad one must be skipped instead of faulting the game.
const ENTITY_READ_SPAN: usize = 0x1800;

static NIGHT_REFRESH_LOGGED: AtomicBool = AtomicBool::new(false);
static NIGHT_SKY_LOGGED: AtomicBool = AtomicBool::new(false);
static NIGHT_SUN_LOGGED: AtomicBool = AtomicBool::new(false);
static NIGHT_LAMP_LOGGED: AtomicBool = AtomicBool::new(false);
static NIGHT_VTABLE_REJECTED: AtomicBool = AtomicBool::new(false);
static NIGHT_ENTRY_REJECTED: AtomicBool = AtomicBool::new(false);
static NIGHT_GLOBAL_LAYOUT_WARNED: AtomicBool = AtomicBool::new(false);
static NIGHT_FOG_LAYOUT_WARNED: AtomicBool = AtomicBool::new(false);
static NIGHT_EXPOSURE_LOGGED: AtomicBool = AtomicBool::new(false);
static NIGHT_BLOOM_LOGGED: AtomicBool = AtomicBool::new(false);
static NIGHT_BLOOM_LAYOUT_WARNED: AtomicBool = AtomicBool::new(false);
static NIGHT_FOG_LOGGED: AtomicBool = AtomicBool::new(false);
static C4_PLANT_LOGGED_AT_MS: AtomicU64 = AtomicU64::new(0);
static LOCAL_PAWN_PRESENT: AtomicBool = AtomicBool::new(false);

const C4_ITEM_INDEX: u16 = 49;

/// Named sky looks used by `night_mode.skybox_preset`.
#[derive(Clone, Copy, Debug)]
struct SkyPreset {
    tint: [u8; 4],
    brightness: f32,
    fog: [u8; 4],
}

impl SkyPreset {
    fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "deep_night" | "deep-night" | "deepnight" => Self {
                tint: [18, 28, 60, 255],
                brightness: 0.3,
                fog: [12, 18, 40, 255],
            },
            "dusk" => Self {
                tint: [122, 84, 92, 255],
                brightness: 0.7,
                fog: [88, 62, 74, 255],
            },
            "dawn" => Self {
                tint: [156, 120, 96, 255],
                brightness: 0.8,
                fog: [110, 88, 78, 255],
            },
            "default" | "day" => Self {
                tint: [255, 255, 255, 255],
                brightness: 1.0,
                fog: [197, 204, 217, 255],
            },
            // `night` and any unknown preset.
            _ => Self {
                tint: [40, 64, 122, 255],
                brightness: 0.5,
                fog: [30, 42, 70, 255],
            },
        }
    }
}
/// Entity discovery is only needed when the map (and therefore its lighting
/// entities) changes. A periodic scan is kept as a safety net so a missed map
/// transition still recovers, but it is far apart because the walk is not free.
const NIGHT_SCAN_INTERVAL: Duration = Duration::from_secs(10);
static NIGHT_CUBEMAP_FOG_LOGGED: AtomicBool = AtomicBool::new(false);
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

/// Original bloom fields of the `PostProcessingResource_t` the active volume
/// points at. Bloom is stored in the resource, not in the volume, so the
/// resource pointer is remembered to detect a map/resource swap.
#[derive(Clone, Copy, Debug)]
struct BloomOriginal {
    resource: usize,
    /// Base of the embedded `PostProcessingResource_t` inside the resource
    /// object. `0` when the layout could not be identified; no write is made
    /// in that case.
    base: usize,
    has_params: Option<u8>,
    /// The whole `PostProcessingBloomParameters_t` (0x88 bytes = 34 floats).
    /// Snapshotting it lets `m_bHasBloomParams = false` be replaced by a real
    /// parameter set and restored byte for byte afterwards.
    params: Option<[f32; BLOOM_PARAMS_LEN]>,
    strength: Option<f32>,
}

/// `m_flBloomStrength` is float index 1 in `PostProcessingBloomParameters_t`.
const BLOOM_STRENGTH_INDEX: usize = 1;
/// `0xcc - 0x44` on the current build.
const BLOOM_PARAMS_LEN: usize = 34;

/// KV3 defaults of `PostProcessingBloomParameters_t`. Used only when the map
/// reports `m_bHasBloomParams = false`: writing the strength alone leaves the
/// rest zeroed, which the renderer then treats as bloom-off.
fn default_bloom_params() -> [f32; BLOOM_PARAMS_LEN] {
    let mut params = [0.0; BLOOM_PARAMS_LEN];
    params[0] = 0.0; // m_blendMode = BLOOM_BLEND_ADD
    params[1] = 2.0; // m_flBloomStrength
    params[2] = 1.0; // m_flScreenBloomStrength
    params[3] = 1.0; // m_flBlurBloomStrength
    params[4] = 0.0; // m_flBloomThreshold
    params[5] = 1.0; // m_flBloomThresholdWidth
    params[6] = 1.0; // m_flSkyboxBloomStrength
    params[7] = 1.0; // m_flBloomStartValue
    params[8] = 0.03; // m_flComputeBloomStrength
    params[9] = 1.0; // m_flComputeBloomThreshold
    params[10] = 0.6; // m_flComputeBloomRadius
    params[11] = 1.0; // m_flComputeBloomEffectsScale
    params[12] = 0.0; // m_flComputeBloomLensDirtStrength
    params[13] = 0.1; // m_flComputeBloomLensDirtBlackLevel
    for weight in &mut params[14..19] {
        *weight = 0.2; // m_flBlurWeight[5]
    }
    for tint in &mut params[19..34] {
        *tint = 1.0; // m_vBlurTint[5]
    }
    params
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
    bloom: Option<BloomOriginal>,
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
    material: Option<usize>,
    material_lighting: Option<usize>,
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

#[derive(Default)]
struct SkyTarget {
    handle: u32,
    entity: usize,
    original: Option<SkyOriginal>,
    applied_material: Option<usize>,
    applied_material_lighting: Option<usize>,
    applied_tint: Option<[u8; 4]>,
    applied_lighting_tint: Option<[u8; 4]>,
    applied_brightness: Option<f32>,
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
struct CubemapFogTarget {
    handle: u32,
    entity: usize,
    original: Option<CubemapFogOriginal>,
    last_refresh: Option<Instant>,
}

#[derive(Default)]
struct SmokeTarget {
    handle: u32,
    entity: usize,
}

/// A dynamic light entity (`C_BarnLight`): the lamps that emit light into the
/// world. `light_color` recolours their `m_Color`, so the change is visible on
/// the lamp and on everything it lights, not on the baked wall lightmaps.
#[derive(Default)]
struct LightTarget {
    handle: u32,
    entity: usize,
    original: Option<[u8; 4]>,
    last_refresh: Option<Instant>,
}

#[derive(Clone, Copy, Default)]
struct ProbeOriginal {
    color: [u8; 4],
    brightness: f32,
}

#[derive(Default)]
struct ProbeTarget {
    handle: u32,
    entity: usize,
    original: Option<ProbeOriginal>,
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
    sky_material: Option<(String, usize)>,
    /// When the selected map's material last failed to load; retried after a
    /// short delay instead of caching the failure forever.
    sky_material_retry: Option<Instant>,
    global_light: Option<GlobalLightTarget>,
    fog: Option<FogTarget>,
    cubemap_fog: Vec<CubemapFogTarget>,
    lights: Vec<LightTarget>,
    probes: Vec<ProbeTarget>,
    smoke: Vec<SmokeTarget>,
    tonemap_target: Option<(u32, usize)>,
    /// First scanned `C_PostProcessingVolume`, used when the camera's
    /// `m_hActivePostProcessingVolume` is null (it is on many maps, just like
    /// the tonemap controller handle).
    post_process_target: Option<(u32, usize)>,
    last_scan: Option<Instant>,
    last_scan_counts: Option<(usize, bool, bool, usize, usize, bool, usize, usize, usize)>,
}

impl NightModeState {
    /// Drops every cached map entity without touching it.
    ///
    /// Called when the map changes: the old addresses may already belong to
    /// new entities, and restoring the old night values would write into
    /// unrelated memory. The next apply scans the new map from scratch.
    pub fn invalidate(&mut self) {
        self.unmount_sky();
        self.post_process.clear();
        self.tonemap = None;
        self.sky.clear();
        self.global_light = None;
        self.fog = None;
        self.cubemap_fog.clear();
        self.lights.clear();
        self.probes.clear();
        self.smoke.clear();
        self.tonemap_target = None;
        self.post_process_target = None;
        self.last_scan = None;
        self.last_scan_counts = None;
    }

    /// Drops the cached sky material binding.
    fn unmount_sky(&mut self) {
        self.sky_material = None;
        self.sky_material_retry = None;
    }
}

/// `C_BarnLight` — the dynamic lamp entity. Only this class is written: its
/// `m_Color` offset comes from the schema, and the other `light_*` classes have
/// a different layout that would corrupt the entity.
fn is_light_class(class: &str) -> bool {
    matches!(class, "C_BarnLight")
}

/// `env_sky`. Matched by suffix so a renamed or prefixed class still works.
fn is_sky_class(class: &str) -> bool {
    class == "C_EnvSky" || class.ends_with("EnvSky")
}

/// `env_global_light` — the map's sun/moon and ambient light. Because it is
/// the entity that drives world lighting, this is matched by substring: the
/// class has been spelled `C_GlobalLight` and `CGlobalLight` in client builds.
fn is_global_light_class(class: &str) -> bool {
    class.contains("GlobalLight") || class.contains("LightEnvironment")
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

/// A live smoke cloud. Its `m_vSmokeColor` drives the rendered smoke, so
/// writing it recolours the cloud in place.
fn is_smoke_class(class: &str) -> bool {
    class.contains("SmokeGrenadeProjectile")
}

/// Result of classifying one entity class during the night-mode scan.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LightingClass {
    Sky,
    Probe,
    Tonemap,
    PostProcess,
    CubemapFog,
    GlobalLight,
    Fog,
    Light,
    Smoke,
    /// A class name that looks light-related but is not one we write.
    OtherLight,
    Ignore,
}

/// Whether a tracked entity is due to be re-written and refreshed.
///
/// A map ships dozens of probe volumes and hundreds of lamps, so touching them
/// all every frame dominated the night-mode tick. The period is spread over
/// eight buckets by handle, which keeps the write/`PostDataUpdate` rate at
/// roughly one per second per entity without a burst. Values are constants, so
/// skipping the untouched frames does not change the final lighting.
fn refresh_due(last: Option<Instant>, handle: u32) -> bool {
    let period = Duration::from_millis(1000 + (handle as u64 % 8) * 125);
    last.map_or(true, |at| at.elapsed() >= period)
}

/// Exposure trim. `exposure` is an EV offset; negative values darken. The base
/// `0.9` sits close to the map's own exposure, so an EV of `0.0` keeps the
/// scene as it is while a negative value darkens it smoothly.
fn color_rgba(color: [f32; 3], scale: f32) -> [u8; 4] {
    [
        (color[0].clamp(0.0, 1.0) * scale * 255.0).round() as u8,
        (color[1].clamp(0.0, 1.0) * scale * 255.0).round() as u8,
        (color[2].clamp(0.0, 1.0) * scale * 255.0).round() as u8,
        255,
    ]
}

fn night_exposure(exposure: f32) -> f32 {
    // Keep the EV range moderate: a hard clamp over a very dark pick pinned the
    // auto-exposure to a tiny window, which blew the lit faces to white while
    // the shadows stayed black.
    let ev = exposure.clamp(-1.0, 1.0);
    (0.9 * 2f32.powf(ev)).clamp(0.05, 8.0)
}

/// Exposure window around the target. A window that is too wide lets the auto
/// exposure cancel the pick (light color looked dead); one that is too narrow
/// clips the image. These bounds keep the pick visible and the contrast sane.
fn exposure_window(exposure: f32) -> (f32, f32) {
    (exposure * 0.75, exposure * 1.2)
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

    pub unsafe fn round_start_time(&self) -> Option<f32> {
        if self.offsets.game_rules == 0 || self.offsets.round_start_time == 0 {
            return None;
        }
        let game_rules = platform::read_ptr(self.offsets.game_rules)?;
        if game_rules == 0 {
            return None;
        }
        let address = add(game_rules, self.offsets.round_start_time)?;
        if !self.readable(address, std::mem::size_of::<f32>()) {
            return None;
        }
        platform::read::<f32>(address).filter(|value| value.is_finite() && *value > 0.0)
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
        self.schema_name_from_class_info(class_info)
    }

    /// Resolves a schema class name from the cached `class_info` pointer.
    ///
    /// The night-mode scan sees the same class pointer thousands of times, so
    /// callers can cache the classification per pointer and skip this chain.
    unsafe fn schema_name_from_class_info(&self, class_info: usize) -> Option<String> {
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
    pub(crate) unsafe fn origin(&self, entity: usize) -> Option<Vec3> {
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
        let bomb_site = platform::read::<i32>(add(c4, self.offsets.bomb_site)?)?;
        // Osiris derives the icon from the nearest bombsite center; keep the
        // field as a fallback for the polling thread, where game functions
        // must not be called.
        let bombsite = self
            .body_origin(c4)
            .and_then(|origin| self.nearest_bombsite(origin))
            .unwrap_or(bomb_site);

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
        if let Some(aim) = self.offsets.aim.as_ref() {
            if let Some(index) = self.weapon_item_index(pawn, aim) {
                if index != C4_ITEM_INDEX as i32 {
                    return None;
                }
            }
        }
        let weapon_services = platform::read_ptr(add(pawn, self.offsets.weapon_services)?)?;
        let handle = platform::read::<u32>(add(weapon_services, self.offsets.active_weapon)?)?;
        let weapon = self.entity_from_handle(handle)?;

        let is_being_planted = platform::read::<u8>(add(weapon, self.offsets.c4_planting)?)? != 0;
        let arming_end = platform::read::<f32>(add(weapon, self.offsets.c4_arming_end)?)?;
        let time_to_arming_end = arming_end - curtime;

        if is_being_planted {
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_millis() as u64)
                .unwrap_or(0);
            let last_ms = C4_PLANT_LOGGED_AT_MS.load(std::sync::atomic::Ordering::Relaxed);
            if now_ms.saturating_sub(last_ms) >= 500 {
                C4_PLANT_LOGGED_AT_MS.store(now_ms, std::sync::atomic::Ordering::Relaxed);
                logging::info(format!(
                    "carried c4: arming_end={arming_end:.3} curtime={curtime:.3} time={time_to_arming_end:.3}"
                ));
            }
        }

        if !is_being_planted {
            return None;
        }

        let origin = self.body_origin(weapon);
        Some(CarriedC4 {
            is_being_planted,
            arming_end,
            time_to_arming_end,
            bombsite: origin.and_then(|origin| self.nearest_bombsite(origin)),
            can_finish_arming_before_round_end: if arming_end > 0.0 {
                self.can_finish_arming(arming_end)
            } else {
                None
            },
        })
    }

    /// Nearest bombsite (`0` = A, `1` = B) for a world position, using the
    /// game's own `C_CSPlayerResource` bombsite-center getters. Only called on
    /// the game thread; game functions must never run elsewhere.
    unsafe fn nearest_bombsite(&self, position: Vec3) -> Option<i32> {
        if !self.game_thread
            || self.offsets.player_resource == 0
            || self.offsets.bombsite_a_center == 0
            || self.offsets.bombsite_b_center == 0
        {
            return None;
        }
        let player_resource = platform::read_ptr(self.offsets.player_resource)?;
        if player_resource == 0
            || !platform::contains_readable(&platform::readable_ranges(), player_resource, 0x10)
        {
            return None;
        }
        let get_a: unsafe extern "C" fn(usize) -> Vec3 =
            std::mem::transmute(self.offsets.bombsite_a_center);
        let get_b: unsafe extern "C" fn(usize) -> Vec3 =
            std::mem::transmute(self.offsets.bombsite_b_center);
        let a = get_a(player_resource);
        let b = get_b(player_resource);
        if !a.is_finite() || !b.is_finite() {
            return None;
        }
        Some(if position.distance(a) < position.distance(b) {
            0
        } else {
            1
        })
    }

    /// Whether `arming_end` happens before the current round ends. Returns
    /// `None` when the round-end time cannot be read, matching the upstream
    /// feature's optional handling (fallback colours).
    unsafe fn can_finish_arming(&self, arming_end: f32) -> Option<bool> {
        if self.offsets.game_rules == 0
            || self.offsets.round_start_time == 0
            || self.offsets.round_length == 0
            || self.offsets.round_win_status == 0
        {
            return None;
        }
        let game_rules = platform::read_ptr(self.offsets.game_rules)?;
        if game_rules == 0 {
            return None;
        }
        let round_start_address = add(game_rules, self.offsets.round_start_time)?;
        let round_length_address = add(game_rules, self.offsets.round_length)?;
        let win_status_address = add(game_rules, self.offsets.round_win_status)?;
        if !self.readable(round_start_address, std::mem::size_of::<f32>())
            || !self.readable(round_length_address, std::mem::size_of::<i32>())
            || !self.readable(win_status_address, std::mem::size_of::<i32>())
        {
            return None;
        }
        let round_start = platform::read::<f32>(round_start_address)?;
        let round_length = platform::read::<i32>(round_length_address)?;
        let win_status = platform::read::<i32>(win_status_address)?;
        if !round_start.is_finite() || !(1..=3600).contains(&round_length) {
            return None;
        }
        if win_status != 0 {
            return Some(false);
        }
        Some(arming_end < round_start + round_length as f32)
    }

    /// Diagnostic walk over the entity chunks.
    ///
    /// Logged at debug level while no player can be found, so a broken chain
    /// (null entity system, unreadable chunks, offsets that no longer match the
    /// class layout) shows up in `ebolb.log` instead of an empty snapshot with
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
                    if (1..=MAX_HEALTH).contains(&health) && life == 0 && (2..=3).contains(&team) {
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

    unsafe fn players(
        &self,
        local_pawn: Option<usize>,
        is_ffa: bool,
        scan_grenades: bool,
    ) -> (Vec<Player>, Vec<Spectator>, Vec<GrenadeProjectile>) {
        let mut players = Vec::with_capacity(16);
        let mut spectators = Vec::new();
        let mut spectator_controllers = Vec::new();
        let mut grenades = Vec::with_capacity(4);
        let grenade_velocity = if scan_grenades {
            self.offsets.aim.as_ref().map(|aim| aim.velocity)
        } else {
            None
        };
        let mut grenade_cache = grenade_velocity
            .is_some_and(|velocity| velocity > 0)
            .then(|| {
                grenade_class_cache()
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
            });
        let local_team =
            local_pawn.and_then(|pawn| platform::read::<u8>(add(pawn, self.offsets.team)?));
        let spectator_offsets = self.offsets.spectators.as_ref();
        let Some(list) = self.entity_list() else {
            return (players, spectators, grenades);
        };
        let readable = platform::readable_ranges();
        if !platform::contains_readable(
            &readable,
            list,
            cs2::ENTITY_CHUNKS * std::mem::size_of::<usize>(),
        ) {
            return (players, spectators, grenades);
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

                if let (Some(velocity_offset), Some(cache)) = (
                    grenade_velocity.filter(|offset| *offset > 0),
                    grenade_cache.as_mut(),
                ) {
                    if let Some(class_info) = platform::read_ptr(identity + 0x8) {
                        let kind = match cache.get(&class_info) {
                            Some(kind) => *kind,
                            None => {
                                let kind = self
                                    .schema_name_from_class_info(class_info)
                                    .and_then(|name| GrenadeKind::from_class_name(&name));
                                cache.insert(class_info, kind);
                                kind
                            }
                        };
                        if let Some(kind) = kind {
                            if let Some(position) = self.body_origin(entity) {
                                if let Some(velocity) =
                                    self.read_field::<Vec3>(entity, velocity_offset)
                                {
                                    if position.is_finite()
                                        && velocity.is_finite()
                                        && velocity.length() <= 20_000.0
                                    {
                                        grenades.push(GrenadeProjectile {
                                            entity,
                                            kind,
                                            position,
                                            velocity,
                                        });
                                    }
                                }
                            }
                        }
                    }
                }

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

                if let (Some(local_pawn), Some(offsets)) = (local_pawn, spectator_offsets) {
                    if entity != local_pawn {
                        if let Some((spectator, controller)) =
                            self.spectator(entity, local_pawn, offsets)
                        {
                            if !spectator_controllers.contains(&controller) {
                                spectator_controllers.push(controller);
                                spectators.push(spectator);
                            }
                        }
                    }
                }

                // Heuristic player filter: alive, on T/CT, with sane health.
                if !(1..=MAX_HEALTH).contains(&health)
                    || life_state != 0
                    || !(2..=3).contains(&team)
                {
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
                    is_enemy: local_team.map(|local_team| is_ffa || local_team != team),
                    player_color_index: self.player_color_index(entity),
                    weapon_id,
                    ammo,
                    flash_seconds: self.flash_seconds(entity),
                });
            }
        }

        (players, spectators, grenades)
    }

    /// Checks whether a pawn is actively observing `local_pawn` and resolves
    /// the observer's controller name/SteamID.
    unsafe fn spectator(
        &self,
        pawn: usize,
        local_pawn: usize,
        offsets: &crate::cs2::schema::SpectatorOffsets,
    ) -> Option<(Spectator, u32)> {
        let services = platform::read_ptr(add(pawn, offsets.observer_services)?)?;
        let mode = add(services, offsets.observer_mode)
            .filter(|address| self.readable(*address, std::mem::size_of::<u8>()))
            .and_then(|address| platform::read::<u8>(address))?;
        if mode == 0 {
            return None;
        }

        let target_address = add(services, offsets.observer_target)?;
        if !self.readable(target_address, std::mem::size_of::<u32>()) {
            return None;
        }
        let target = platform::read::<u32>(target_address)?;
        if target == 0 || target == cs2::INVALID_ENTITY_HANDLE {
            return None;
        }
        if self.entity_from_handle(target)? != local_pawn {
            return None;
        }

        let mut controller_handle = if self.offsets.player_controller_handle > 0 {
            add(pawn, self.offsets.player_controller_handle)
                .filter(|address| self.readable(*address, std::mem::size_of::<u32>()))
                .and_then(|address| platform::read::<u32>(address))
                .filter(|handle| *handle != 0 && *handle != cs2::INVALID_ENTITY_HANDLE)
        } else {
            None
        };
        if controller_handle.is_none() && offsets.observer_original_controller > 0 {
            controller_handle = add(pawn, offsets.observer_original_controller)
                .filter(|address| self.readable(*address, std::mem::size_of::<u32>()))
                .and_then(|address| platform::read::<u32>(address))
                .filter(|handle| *handle != 0 && *handle != cs2::INVALID_ENTITY_HANDLE);
        }

        let controller_handle = controller_handle?;
        let controller = self.entity_from_handle(controller_handle)?;

        // A controller can outlive the observer pawn it owned in the previous
        // round. Only accept the pawn when the controller still points at it.
        if offsets.pawn_is_alive > 0 {
            let alive = add(controller, offsets.pawn_is_alive)
                .filter(|address| self.readable(*address, std::mem::size_of::<u8>()))
                .and_then(|address| platform::read::<u8>(address))
                .unwrap_or(0);
            if alive != 0 {
                return None;
            }
        }
        if !self.current_observer_pawn(controller, pawn, offsets) {
            return None;
        }

        let name = add(controller, offsets.player_name)
            .and_then(|address| platform::read_cstring(address, 128))
            .unwrap_or_default();
        let steam_id = add(controller, offsets.steam_id)
            .filter(|address| self.readable(*address, std::mem::size_of::<u64>()))
            .and_then(|address| platform::read::<u64>(address))
            .filter(|steam_id| *steam_id != 0);

        Some((Spectator { name, steam_id }, controller_handle))
    }

    unsafe fn current_observer_pawn(
        &self,
        controller: usize,
        pawn: usize,
        offsets: &crate::cs2::schema::SpectatorOffsets,
    ) -> bool {
        let matches = |offset: i32| {
            offset > 0
                && add(controller, offset)
                    .filter(|address| self.readable(*address, std::mem::size_of::<u32>()))
                    .and_then(|address| platform::read::<u32>(address))
                    .filter(|handle| *handle != 0 && *handle != cs2::INVALID_ENTITY_HANDLE)
                    .and_then(|handle| self.entity_from_handle(handle))
                    == Some(pawn)
        };
        let has_observer_pawn = offsets.observer_pawn > 0;
        let has_current_pawn = self.offsets.pawn_handle > 0;
        if !has_observer_pawn && !has_current_pawn {
            return true;
        }
        (has_observer_pawn && matches(offsets.observer_pawn))
            || (has_current_pawn && matches(self.offsets.pawn_handle))
    }

    /// Applies night mode to the live world.
    ///
    /// Exposure is driven through the active `C_PostProcessingVolume` and the
    /// `C_TonemapController2` entity. On top of that the map entities are
    /// changed in place: the `env_sky` tint/brightness and material, the sun
    /// colour, angle and intensity, the colour of every `C_BarnLight` lamp, the
    /// gradient fog colour, and the per-frame scene light data through the draw
    /// hook. `walls_color` tints and dims the map surfaces; `light_color`
    /// colours the light the sun and the lamps emit.
    pub unsafe fn apply_night_mode(
        &self,
        view: Option<&crate::features::NightModeView>,
        state: &mut NightModeState,
    ) {
        let scan_start = Instant::now();
        self.refresh_night_entities(state, false);
        crate::core::profile::record("night_mode", "scan", scan_start.elapsed());

        let Some(lighting) = self.offsets.lighting.as_ref() else {
            return;
        };

        let Some(view) = view else {
            self.restore_night_sky(lighting, state);
            self.restore_night_global_light(lighting, state);
            self.restore_night_lamps(lighting, state);
            self.restore_night_probes(lighting, state);
            self.restore_night_fog(lighting, state);
            self.restore_night_cubemap_fog(lighting, state);
            state.unmount_sky();
            if let Some(world) = self.offsets.world.as_ref().filter(|world| world.is_ready()) {
                self.restore_post_process(world, state);
                self.restore_tonemap(world, None, state);
            }
            return;
        };

        let sky_start = Instant::now();
        self.apply_night_sky(
            lighting,
            state,
            color_rgba(view.skybox_color, 1.0),
            color_rgba(view.light_color, 1.0),
            &view.skybox_map,
        );
        crate::core::profile::record("night_mode", "sky", sky_start.elapsed());

        let global_start = Instant::now();
        self.apply_night_global_light(lighting, state, view.light_color);
        self.apply_night_lamps(lighting, state, view.light_color);
        self.apply_night_probes(lighting, state, view.light_color);
        crate::core::profile::record("night_mode", "global_light", global_start.elapsed());

        let fog_start = Instant::now();
        self.apply_night_fog(lighting, state, color_rgba(view.skybox_color, 0.6));
        self.apply_night_cubemap_fog(lighting, state);
        crate::core::profile::record("night_mode", "fog", fog_start.elapsed());

        let exposure_start = Instant::now();
        if let Some(world) = self.offsets.world.as_ref().filter(|world| world.is_ready()) {
            let camera = self.camera_services(world);
            // Many maps never set the camera's handles; the scanned first
            // volume/controller is the only exposure lever then.
            let volume = camera
                .and_then(|camera| self.live_handle(camera, world.active_pp_volume))
                .or_else(|| state.post_process_target.map(|(_, entity)| entity));
            let tonemap = camera
                .and_then(|camera| self.live_handle(camera, world.tonemap_controller))
                .or_else(|| state.tonemap_target.map(|(_, entity)| entity));
            self.apply_post_process(world, view, state, volume);
            if let Some(controller) = tonemap {
                self.apply_tonemap(controller, world, view, state);
            } else {
                self.restore_tonemap(world, None, state);
            }
        }
        crate::core::profile::record("night_mode", "exposure", exposure_start.elapsed());
    }

    /// Pointer to the local pawn's `CPlayer_CameraServices`, which owns the
    /// active post-processing volume and tonemap handles.
    unsafe fn camera_services(&self, world: &crate::cs2::schema::WorldOffsets) -> Option<usize> {
        if world.camera_services <= 0 {
            return None;
        }
        let pawn = self.local_pawn()?;
        let address = add(pawn, world.camera_services)?;
        if !self.readable(address, std::mem::size_of::<usize>()) {
            return None;
        }
        platform::read_ptr(address)
    }

    /// Applies the Impact changer. Smoke is an entity write, so it stays on the
    /// game thread; the particle hook is configured separately with atomics.
    pub unsafe fn apply_impact_changer(
        &self,
        view: Option<&crate::features::ImpactChangerView>,
        state: &mut NightModeState,
    ) {
        let Some(color) = view.and_then(|view| view.smoke) else {
            return;
        };
        let Some(world) = self.offsets.world.as_ref().filter(|world| world.is_ready()) else {
            return;
        };
        self.refresh_night_entities(state, true);
        self.apply_night_smoke(world, state, color);
    }

    /// Walks the entity list and records the handles of the world-lighting
    /// entities. Handles are used instead of raw addresses so a map/round
    /// transition can never make the restore path write into reused memory.
    unsafe fn refresh_night_entities(&self, state: &mut NightModeState, colorize_smoke: bool) {
        // Smoke clouds are short-lived, so they cannot wait for the normal
        // ten-second world rescan; use a tighter period while they are being
        // recoloured.
        let scan_interval = if colorize_smoke {
            Duration::from_secs(2)
        } else {
            NIGHT_SCAN_INTERVAL
        };
        if state
            .last_scan
            .is_some_and(|at| at.elapsed() < scan_interval)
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
        let mut smoke = Vec::new();
        // Class names that look like lights but are none of the entities the
        // feature writes. Logged with the counts so a map that spells its sun
        // entity differently can be diagnosed from ebolb.log.
        let mut other_light_classes: Vec<String> = Vec::new();
        // Class info pointers are shared by every instance of a class. A single
        // map has a few hundred unique classes but thousands of entities, so
        // resolving the name once per pointer removes the string allocations
        // that made the scan visible in the frame time.
        let mut class_cache: std::collections::HashMap<usize, LightingClass> =
            std::collections::HashMap::new();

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
                let Some(class_info) = platform::read_ptr(identity + 0x8) else {
                    continue;
                };
                let kind = match class_cache.get(&class_info) {
                    Some(kind) => *kind,
                    None => {
                        let Some(class) = self.schema_name_from_class_info(class_info) else {
                            continue;
                        };
                        let kind = if is_sky_class(&class) {
                            LightingClass::Sky
                        } else if is_probe_class(&class) {
                            LightingClass::Probe
                        } else if is_tonemap_class(&class) {
                            LightingClass::Tonemap
                        } else if is_post_process_class(&class) {
                            LightingClass::PostProcess
                        } else if is_cubemap_fog_class(&class) {
                            LightingClass::CubemapFog
                        } else if is_global_light_class(&class) {
                            LightingClass::GlobalLight
                        } else if is_fog_class(&class) {
                            LightingClass::Fog
                        } else if is_light_class(&class) {
                            LightingClass::Light
                        } else if is_smoke_class(&class) {
                            LightingClass::Smoke
                        } else if class.contains("light") || class.contains("Light") {
                            LightingClass::OtherLight
                        } else {
                            LightingClass::Ignore
                        };
                        if kind == LightingClass::OtherLight
                            && other_light_classes.len() < 8
                            && !other_light_classes.iter().any(|known| known == &class)
                        {
                            other_light_classes.push(class);
                        }
                        class_cache.insert(class_info, kind);
                        kind
                    }
                };

                match kind {
                    LightingClass::Sky => skies.push((handle, entity)),
                    LightingClass::Probe => probes.push((handle, entity)),
                    LightingClass::Tonemap => tonemap = Some((handle, entity)),
                    LightingClass::PostProcess => post_process.push((handle, entity)),
                    LightingClass::CubemapFog => cubemap_fogs.push((handle, entity)),
                    LightingClass::GlobalLight => global_light = Some((handle, entity)),
                    LightingClass::Fog => fog = Some((handle, entity)),
                    LightingClass::Light => lights.push((handle, entity)),
                    LightingClass::Smoke => smoke.push((handle, entity)),
                    LightingClass::OtherLight | LightingClass::Ignore => {}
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
            smoke.len(),
        );
        if state.last_scan_counts != Some(counts) {
            state.last_scan_counts = Some(counts);
            logging::info(format!(
                "night mode: entities sky={} global_light={} fog={} lights={} probe={} tonemap={} cubemap_fog={} post_process={} smoke={} other_lights={:?}",
                counts.0,
                counts.1,
                counts.2,
                counts.3,
                counts.4,
                counts.5,
                counts.6,
                counts.7,
                counts.8,
                other_light_classes
            ));
        }
        state.tonemap_target = tonemap;
        state.post_process_target = post_process.first().copied();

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
                    applied_material: previous.and_then(|target| target.applied_material),
                    applied_material_lighting: previous
                        .and_then(|target| target.applied_material_lighting),
                    applied_tint: previous.and_then(|target| target.applied_tint),
                    applied_lighting_tint: previous.and_then(|target| target.applied_lighting_tint),
                    applied_brightness: previous.and_then(|target| target.applied_brightness),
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

        let old_lights = std::mem::take(&mut state.lights);
        state.lights = lights
            .into_iter()
            .map(|(handle, entity)| {
                let previous = old_lights
                    .iter()
                    .find(|target| target.handle == handle && target.entity == entity);
                LightTarget {
                    handle,
                    entity,
                    original: previous.and_then(|target| target.original),
                    last_refresh: previous.and_then(|target| target.last_refresh),
                }
            })
            .collect();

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
        // Probe volumes colour the ambient light that reaches dynamic objects
        // (players, props, reflections); the static baked light is tinted
        // through the aggregate per-instance colour instead.
        let old_probes = std::mem::take(&mut state.probes);
        state.probes = probes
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

        state.smoke = smoke
            .into_iter()
            .map(|(handle, entity)| SmokeTarget { handle, entity })
            .collect();

        let elapsed = scan_start.elapsed();
        if elapsed >= Duration::from_millis(10) {
            logging::warn(format!(
                "night mode: entity scan took {} ms ({} lights, {} probes)",
                elapsed.as_millis(),
                counts.3,
                counts.4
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
        color: [u8; 4],
        lighting_color: [u8; 4],
        skybox_map: &str,
    ) {
        let sky_material = if !skybox_map.is_empty() && lighting.sky.sky_material > 0 {
            self.night_sky_material(skybox_map, state)
        } else {
            state.unmount_sky();
            None
        };

        // A dim blue tint turns the daytime sky into a moonlit night.
        // `m_vTintColor` colours the visible sky (`skybox_color`), while
        // `m_vTintColorLightingOnly` is the colour the sky casts on the map,
        // so it follows `light_color`: that is the only sun/ambient light
        // lever left on maps that ship no `env_global_light` entity. The sky
        // brightness follows `skybox_color` so a dark pick visibly dims a
        // white sky material.
        let brightness = (0.2126 * f32::from(color[0])
            + 0.7152 * f32::from(color[1])
            + 0.0722 * f32::from(color[2]))
            / 255.0;
        let brightness = brightness.clamp(0.02, 1.0);

        for target in &mut state.sky {
            // A menu edit is applied the same tick it happens; the periodic
            // pass still re-applies about once a second so a stale cached
            // skybox recovers.
            let changed = target.applied_tint != Some(color)
                || target.applied_lighting_tint != Some(lighting_color)
                || target.applied_brightness != Some(brightness);
            if !changed && !refresh_due(target.last_refresh, target.handle) {
                continue;
            }
            let Some(entity) = self.night_entity(target.handle, target.entity) else {
                continue;
            };
            target.last_refresh = Some(Instant::now());
            let first = target.original.is_none();
            if first {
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

            self.write_field::<bool>(entity, lighting.sky.start_disabled, false);
            self.write_field::<bool>(entity, lighting.sky.enabled, true);
            self.write_field::<[u8; 4]>(entity, lighting.sky.tint, color);
            self.write_field::<[u8; 4]>(entity, lighting.sky.tint_lighting, lighting_color);
            self.write_field::<f32>(entity, lighting.sky.brightness, brightness);

            // The renderer caches tint and material in a client-only render
            // state, so the cached skybox has to be rebuilt after every write.
            // This loop already runs about once per second per entity; always
            // rebuilding here also recovers from a stale cache after a level
            // transition or a menu edit.
            target.applied_tint = Some(color);
            target.applied_lighting_tint = Some(lighting_color);
            target.applied_brightness = Some(brightness);
            match sky_material {
                Some(binding) => {
                    target.applied_material = Some(binding);
                    self.write_field::<usize>(entity, lighting.sky.sky_material, binding);
                    // The renderer keeps a second handle for the light the sky
                    // casts on the map. It is read on its own, so a skybox
                    // swap that writes only the first one keeps the old sky
                    // light and looks half-applied.
                    if lighting.sky.sky_material_lighting > 0 {
                        target.applied_material_lighting = Some(binding);
                        self.write_field::<usize>(
                            entity,
                            lighting.sky.sky_material_lighting,
                            binding,
                        );
                    }
                }
                None if skybox_map.is_empty() => {
                    if let (Some(material), Some(_applied)) =
                        (original.material, target.applied_material.take())
                    {
                        self.write_field::<usize>(entity, lighting.sky.sky_material, material);
                    }
                    if let (Some(material), Some(_applied)) = (
                        original.material_lighting,
                        target.applied_material_lighting.take(),
                    ) {
                        if lighting.sky.sky_material_lighting > 0 {
                            self.write_field::<usize>(
                                entity,
                                lighting.sky.sky_material_lighting,
                                material,
                            );
                        }
                    }
                }
                None => {}
            }

            if !NIGHT_SKY_LOGGED.swap(true, Ordering::Relaxed) {
                let readback = self.field::<[u8; 4]>(entity, lighting.sky.tint);
                logging::info(format!(
                    "night mode: C_EnvSky entity={entity:#x} tint@{:#x} brightness@{:#x} enabled@{:#x} original={original:?} readback={readback:?}",
                    lighting.sky.tint,
                    lighting.sky.brightness,
                    lighting.sky.enabled,
                ));
            }
            self.refresh_entity_state(entity, "C_EnvSky");
            self.refresh_skybox(entity);
        }
    }

    /// Resolves and caches the material binding for the selected map.
    ///
    /// The VPK scan and `FindOrCreateFromResource` run once per selected map.
    /// A zero binding is cached so a missing material does not re-scan the
    /// archive every tick.
    fn night_sky_material(&self, map: &str, state: &mut NightModeState) -> Option<usize> {
        if let Some((cached, binding)) = state.sky_material.as_ref() {
            if cached == map {
                if *binding != 0 {
                    return Some(*binding);
                }
                // A failed load is retried periodically: the resource system
                // can refuse a material right after a map change, and a
                // permanent zero cache made the skybox selection look dead.
                if state
                    .sky_material_retry
                    .is_some_and(|at| at.elapsed() < Duration::from_secs(10))
                {
                    return None;
                }
            }
        }
        // The selected map's material may not be mounted while another map is
        // running. `find_material` rejects the engine's error material and
        // returns None in that case, so the original sky material stays.
        let binding = crate::game::skybox::material_for_map(map)
            .and_then(|material| {
                let try_load = || {
                    crate::game::chams_hook::find_material(&material).or_else(|| {
                        if crate::game::chams_hook::precache_material(&material) {
                            logging::info(format!("skybox: precached {material}"));
                            crate::game::chams_hook::find_material(&material)
                        } else {
                            None
                        }
                    })
                };
                try_load().or_else(|| {
                    let texture = crate::game::skybox::texture_for_material(&material)?;
                    let binding =
                        crate::game::chams_hook::create_sky_material(&material, &texture)?;
                    logging::info(format!(
                        "skybox: created material for {material} texture={texture} binding={binding:#x}"
                    ));
                    Some(binding)
                })
            })
            .unwrap_or(0);
        if binding == 0 {
            logging::warn(format!("night mode: no sky material for map {map}"));
            state.sky_material_retry = Some(Instant::now());
        } else {
            state.sky_material_retry = None;
        }
        state.sky_material = Some((map.to_owned(), binding));
        (binding != 0).then_some(binding)
    }

    unsafe fn apply_night_global_light(
        &self,
        lighting: &crate::cs2::schema::LightingOffsets,
        state: &mut NightModeState,
        light_color: [f32; 3],
    ) {
        let Some(target) = state.global_light.as_mut() else {
            return;
        };
        if !refresh_due(target.last_refresh, target.handle) {
            return;
        }
        let Some(entity) = self.night_entity(target.handle, target.entity) else {
            return;
        };
        target.last_refresh = Some(Instant::now());
        // `C_LightEnvironmentEntity` (the client class of `env_global_light`)
        // does not always expose the same layout as `C_GlobalLight`. Use the
        // live/schema offsets when they read like a light, otherwise locate
        // the embedded light block in the entity before writing anything.
        let light = if self.global_light_layout_ok(entity, &lighting.global_light) {
            lighting.global_light
        } else {
            self.detect_global_light_offsets(entity, &lighting.global_light)
                .unwrap_or(lighting.global_light)
        };
        let first = target.original.is_none();
        if first {
            target.original = self.read_global_light_original_with(entity, &light);
        }
        let Some(original) = target.original else {
            return;
        };

        // Refuse to write when the read values do not look like a light: a
        // stale layout would otherwise scramble the entity.
        let plausible = original.light_scale.is_finite()
            && (0.0..=1000.0).contains(&original.light_scale)
            && original.ambient_scale1.is_finite()
            && original.light_color[3] >= 128;
        if !plausible {
            if !NIGHT_GLOBAL_LAYOUT_WARNED.swap(true, Ordering::Relaxed) {
                logging::warn(format!(
                    "night mode: C_LightEnvironmentEntity layout looks wrong (color@{:#x}={:?} scale@{:#x}={}), skipping the sun",
                    light.light_color, original.light_color, light.light_scale, original.light_scale
                ));
            }
            return;
        }

        // `light_color` is the colour of the light itself. The sun keeps its
        // colour and a fraction of its intensity, so the pick shows up in the
        // sun rays and on every surface they hit. The wall lightmaps are
        // tinted separately through `walls_color`.
        let color = color_rgba(light_color, 1.0);
        let luminance = (0.2126 * light_color[0] + 0.7152 * light_color[1] + 0.0722 * light_color[2])
            .clamp(0.02, 1.0);
        let scale = (original.light_scale * luminance.sqrt() * 0.5).clamp(0.0, 1000.0);
        // The three ambient colours are the light the map keeps in shadow.
        // Tinting them with the same hue is what extends the pick past the
        // directionally lit half; without it the shadowed geometry keeps the
        // baked daytime ambient. The brightest channel stays full, so the
        // ambient keeps its brightness while only its hue shifts.
        let hue = crate::game::light_hook::hue_tint(light_color);
        let ambient = |value: [u8; 4]| -> [u8; 4] {
            [
                (f32::from(value[0]) * hue[0]).round().clamp(0.0, 255.0) as u8,
                (f32::from(value[1]) * hue[1]).round().clamp(0.0, 255.0) as u8,
                (f32::from(value[2]) * hue[2]).round().clamp(0.0, 255.0) as u8,
                value[3],
            ]
        };
        let light = &light;
        self.write_field::<[f32; 3]>(entity, light.angles, [28.0, 140.0, 0.0]);
        self.write_field::<[u8; 4]>(entity, light.light_color, color);
        self.write_field::<[u8; 4]>(entity, light.ambient1, ambient(original.ambient1));
        self.write_field::<[u8; 4]>(entity, light.ambient2, ambient(original.ambient2));
        self.write_field::<[u8; 4]>(entity, light.ambient3, ambient(original.ambient3));
        self.write_field::<f32>(entity, light.light_scale, scale);
        self.write_field::<f32>(entity, light.cloud_scale, 0.0);
        self.write_field::<f32>(entity, light.cloud1_speed, 0.0);
        self.write_field::<f32>(entity, light.cloud2_speed, 0.0);

        if !NIGHT_SUN_LOGGED.swap(true, Ordering::Relaxed) {
            logging::info(format!(
                "night mode: env_global_light entity={entity:#x} color@{:#x} scale@{:#x} original_scale={} color={color:?} scale={scale} ambient={:?}/{:?}/{:?}",
                light.light_color,
                light.light_scale,
                original.light_scale,
                original.ambient1,
                original.ambient2,
                original.ambient3
            ));
        }
        // The sun fields are cached in the same render state as the sky, so a
        // rebuild is needed for the moon to appear.
        if first {
            self.refresh_entity_state(entity, "C_LightEnvironmentEntity");
        }
    }

    /// Recolours the dynamic lamps with `light_color`.
    ///
    /// `C_BarnLight::m_Color` is the colour the lamp emits, so the lamp, the
    /// light it casts and its bloom change, while the baked wall lightmaps stay
    /// with `walls_color`.
    unsafe fn apply_night_lamps(
        &self,
        lighting: &crate::cs2::schema::LightingOffsets,
        state: &mut NightModeState,
        light_color: [f32; 3],
    ) {
        let offset = lighting.barn_light.color;
        if offset <= 0 || state.lights.is_empty() {
            return;
        }
        let color = color_rgba(light_color, 1.0);
        for target in &mut state.lights {
            if !refresh_due(target.last_refresh, target.handle) {
                continue;
            }
            let Some(entity) = self.night_entity(target.handle, target.entity) else {
                continue;
            };
            target.last_refresh = Some(Instant::now());
            let Some(mut current) = self.field::<[u8; 4]>(entity, offset) else {
                continue;
            };
            if target.original.is_none() {
                // A wrong layout reads a low alpha; refuse to write it.
                if current[3] < 16 {
                    continue;
                }
                target.original = Some(current);
            }
            if current[..3] == color[..3] {
                continue;
            }
            current[0] = color[0];
            current[1] = color[1];
            current[2] = color[2];
            if !self.write_field::<[u8; 4]>(entity, offset, current) {
                continue;
            }
            self.refresh_entity_state(entity, "C_BarnLight");
            if !NIGHT_LAMP_LOGGED.swap(true, Ordering::Relaxed) {
                logging::info(format!(
                    "night mode: C_BarnLight entity={entity:#x} color@{offset:#x} written={current:?}"
                ));
            }
        }
    }

    unsafe fn restore_night_lamps(
        &self,
        lighting: &crate::cs2::schema::LightingOffsets,
        state: &mut NightModeState,
    ) {
        let offset = lighting.barn_light.color;
        for target in &mut state.lights {
            if offset > 0 {
                if let (Some(original), Some(entity)) = (
                    target.original,
                    self.night_entity(target.handle, target.entity),
                ) {
                    if self.write_field::<[u8; 4]>(entity, offset, original) {
                        self.refresh_entity_state(entity, "C_BarnLight");
                    }
                }
            }
            target.original = None;
            target.last_refresh = None;
        }
    }

    /// Tints the ambient light probe volumes that light dynamic objects.
    ///
    /// Static baked lighting is reached through the aggregate per-instance
    /// colour; the probe colour is the matching lever for players, props and
    /// reflections, which are lit by the probe ambient instead of the lightmap.
    unsafe fn apply_night_probes(
        &self,
        lighting: &crate::cs2::schema::LightingOffsets,
        state: &mut NightModeState,
        light_color: [f32; 3],
    ) {
        let color_offset = lighting.probe.color;
        let brightness_offset = lighting.probe.brightness;
        if color_offset <= 0 || state.probes.is_empty() {
            return;
        }
        let hue = crate::game::light_hook::hue_tint(light_color);
        let multiplier = crate::game::light_hook::light_multiplier(light_color);
        let factor = multiplier[0].max(multiplier[1]).max(multiplier[2]);
        for target in &mut state.probes {
            if !refresh_due(target.last_refresh, target.handle) {
                continue;
            }
            let Some(entity) = self.night_entity(target.handle, target.entity) else {
                continue;
            };
            target.last_refresh = Some(Instant::now());
            let Some(current_color) = self.field::<[u8; 4]>(entity, color_offset) else {
                continue;
            };
            let current_brightness = if brightness_offset > 0 {
                self.field::<f32>(entity, brightness_offset)
            } else {
                None
            };
            if target.original.is_none() {
                // A wrong layout reads a low alpha or a non-finite scale;
                // refuse to write it.
                if current_color[3] < 16 {
                    continue;
                }
                if let Some(brightness) = current_brightness {
                    if !brightness.is_finite() || !(0.0..=1000.0).contains(&brightness) {
                        continue;
                    }
                }
                target.original = Some(ProbeOriginal {
                    color: current_color,
                    brightness: current_brightness.unwrap_or(1.0),
                });
            }
            let Some(original) = target.original else {
                continue;
            };
            let mut color = original.color;
            for (channel, tint) in hue.iter().enumerate() {
                color[channel] = (f32::from(original.color[channel]) * tint)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
            if color != current_color {
                self.write_field::<[u8; 4]>(entity, color_offset, color);
            }
            if brightness_offset > 0 {
                let brightness = (original.brightness * factor).clamp(0.0, 1000.0);
                if current_brightness != Some(brightness) {
                    self.write_field::<f32>(entity, brightness_offset, brightness);
                }
            }
        }
    }

    unsafe fn restore_night_probes(
        &self,
        lighting: &crate::cs2::schema::LightingOffsets,
        state: &mut NightModeState,
    ) {
        let color_offset = lighting.probe.color;
        let brightness_offset = lighting.probe.brightness;
        for target in &mut state.probes {
            if let (Some(original), Some(entity)) = (
                target.original,
                self.night_entity(target.handle, target.entity),
            ) {
                if color_offset > 0 {
                    self.write_field::<[u8; 4]>(entity, color_offset, original.color);
                }
                if brightness_offset > 0 {
                    self.write_field::<f32>(entity, brightness_offset, original.brightness);
                }
            }
            target.original = None;
            target.last_refresh = None;
        }
    }

    unsafe fn apply_night_fog(
        &self,
        lighting: &crate::cs2::schema::LightingOffsets,
        state: &mut NightModeState,
        color: [u8; 4],
    ) {
        let Some(target) = state.fog.as_mut() else {
            return;
        };
        if !refresh_due(target.last_refresh, target.handle) {
            return;
        }
        let Some(entity) = self.night_entity(target.handle, target.entity) else {
            return;
        };
        target.last_refresh = Some(Instant::now());
        let first = target.original.is_none();
        if first {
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
        self.write_field::<[u8; 4]>(entity, lighting.fog.color, color);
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

        if first {
            self.refresh_entity_state(entity, "C_GradientFog");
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
                if let Some(material) = original.material {
                    self.write_field::<usize>(entity, lighting.sky.sky_material, material);
                }
                if let (Some(material), true) =
                    (original.material_lighting, lighting.sky.sky_material_lighting > 0)
                {
                    self.write_field::<usize>(
                        entity,
                        lighting.sky.sky_material_lighting,
                        material,
                    );
                }
                self.refresh_entity_state(entity, "C_EnvSky");
                self.refresh_skybox(entity);
            }
            target.original = None;
            target.applied_material = None;
            target.applied_material_lighting = None;
            target.applied_tint = None;
            target.applied_lighting_tint = None;
            target.applied_brightness = None;
            target.last_refresh = None;
        }
    }

    /// Re-writes `m_vSmokeColor` on every live smoke cloud. The colour is
    /// replicated state, so it is re-applied each tick while the cloud exists.
    unsafe fn apply_night_smoke(
        &self,
        world: &crate::cs2::schema::WorldOffsets,
        state: &NightModeState,
        color: [f32; 3],
    ) {
        if world.smoke_color <= 0 {
            return;
        }
        // The picker stores 0..1 channels, while `m_vSmokeColor` is in 0..255.
        let color = [
            color[0].clamp(0.0, 1.0) * 255.0,
            color[1].clamp(0.0, 1.0) * 255.0,
            color[2].clamp(0.0, 1.0) * 255.0,
        ];
        for target in &state.smoke {
            let Some(entity) = self.night_entity(target.handle, target.entity) else {
                continue;
            };
            self.write_field::<[f32; 3]>(entity, world.smoke_color, color);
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
            if !refresh_due(target.last_refresh, target.handle) {
                continue;
            }
            let Some(entity) = self.night_entity(target.handle, target.entity) else {
                continue;
            };
            target.last_refresh = Some(Instant::now());
            let first = target.original.is_none();
            if first {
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
            if first {
                self.refresh_entity_state(entity, "C_EnvCubemapFog");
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
            material: (lighting.sky.sky_material > 0)
                .then(|| self.field::<usize>(entity, lighting.sky.sky_material))
                .flatten(),
            material_lighting: (lighting.sky.sky_material_lighting > 0)
                .then(|| self.field::<usize>(entity, lighting.sky.sky_material_lighting))
                .flatten(),
        })
    }

    unsafe fn global_light_layout_ok(
        &self,
        entity: usize,
        light: &crate::cs2::schema::GlobalLightOffsets,
    ) -> bool {
        let Some(color) = self.field::<[u8; 4]>(entity, light.light_color) else {
            return false;
        };
        let Some(scale) = self.field::<f32>(entity, light.light_scale) else {
            return false;
        };
        let Some(ambient) = self.field::<f32>(entity, light.ambient_scale1) else {
            return false;
        };
        color[3] >= 128
            && color[..3].iter().any(|channel| *channel > 0)
            && scale.is_finite()
            && (0.01..=1000.0).contains(&scale)
            && ambient.is_finite()
            && (0.0..=1000.0).contains(&ambient)
    }

    /// Finds the `CGlobalLightBase`-shaped block inside a sun entity when the
    /// schema offsets do not match its client class layout. Candidate offsets
    /// keep the relative spacing of the known fields, so scanning one base
    /// offset covers the whole structure.
    unsafe fn detect_global_light_offsets(
        &self,
        entity: usize,
        template: &crate::cs2::schema::GlobalLightOffsets,
    ) -> Option<crate::cs2::schema::GlobalLightOffsets> {
        if template.light_color <= 0 {
            return None;
        }
        let mut offset = 0x100i32;
        while offset < 0x1700 {
            let shift = offset - template.light_color;
            let shifted = crate::cs2::schema::GlobalLightOffsets {
                angles: template.angles + shift,
                light_color: template.light_color + shift,
                ambient1: template.ambient1 + shift,
                ambient2: template.ambient2 + shift,
                ambient3: template.ambient3 + shift,
                ambient_scale1: template.ambient_scale1 + shift,
                ambient_scale2: template.ambient_scale2 + shift,
                ground_scale: template.ground_scale + shift,
                light_scale: template.light_scale + shift,
                cloud_scale: template.cloud_scale + shift,
                cloud1_speed: template.cloud1_speed + shift,
                cloud2_speed: template.cloud2_speed + shift,
            };
            if shifted.angles > 0
                && self.global_light_layout_ok(entity, &shifted)
                && self
                    .field::<[u8; 4]>(entity, shifted.ambient1)
                    .is_some_and(|color| color[3] >= 128)
                && self
                    .field::<[u8; 4]>(entity, shifted.ambient2)
                    .is_some_and(|color| color[3] >= 128)
                && self
                    .field::<[u8; 4]>(entity, shifted.ambient3)
                    .is_some_and(|color| color[3] >= 128)
                && self
                    .field::<f32>(entity, shifted.ambient_scale2)
                    .is_some_and(|value| value.is_finite() && (0.0..=1000.0).contains(&value))
                && self
                    .field::<f32>(entity, shifted.ground_scale)
                    .is_some_and(|value| value.is_finite() && (0.0..=1000.0).contains(&value))
                && self
                    .field::<[f32; 3]>(entity, shifted.angles)
                    .is_some_and(|angles| angles.iter().all(|value| value.is_finite() && value.abs() <= 1000.0))
            {
                if !NIGHT_GLOBAL_LAYOUT_WARNED.swap(true, Ordering::Relaxed) {
                    logging::warn(format!(
                        "night mode: C_LightEnvironmentEntity layout shifted by {shift:+#x} (color@{:#x} scale@{:#x}); using the detected block",
                        shifted.light_color, shifted.light_scale
                    ));
                }
                return Some(shifted);
            }
            offset += 4;
        }
        None
    }

    unsafe fn read_global_light_original_with(
        &self,
        entity: usize,
        light: &crate::cs2::schema::GlobalLightOffsets,
    ) -> Option<GlobalLightOriginal> {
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

        // The night itself comes from the scene light-data hook and the
        // sky/fog pass, so exposure is the last trim. Pinning min and max to
        // the same low value killed the auto-exposure and looked like a
        // translucent black overlay; keeping a range restores the contrast of
        // a real night.
        // `walls_color` owns the baked world: its luminance maps to an EV
        // offset so a dark pick dims the complete scene. `light_color` is
        // folded in as a scene-wide hue/brightness multiplier so the same
        // pick dims the baked surfaces, not just the direct-light queue.
        let light = crate::game::light_hook::light_multiplier(view.light_color);
        let walls = [
            view.walls_color[0] * light[0],
            view.walls_color[1] * light[1],
            view.walls_color[2] * light[2],
        ];
        let luminance = (0.2126 * walls[0] + 0.7152 * walls[1] + 0.0722 * walls[2])
            .clamp(0.02, 1.0);
        let exposure = night_exposure(luminance.log2());
        if target.original.is_none() {
            target.original = self.read_post_process(volume, world);
        }
        // The post-processing resource may not be loaded yet on the first
        // frame; retry the bloom snapshot until it appears.
        if target
            .original
            .is_some_and(|original| original.bloom.is_none())
        {
            let bloom = self.read_bloom(volume, world);
            if let Some(original) = target.original.as_mut() {
                original.bloom = bloom;
            }
        }
        let Some(original) = target.original else {
            return;
        };
        // Only the exposure window is moved; the fade, smoothing and
        // compensation values stay as the map shipped them so the auto
        // exposure keeps working instead of snapping to one fixed level.
        let (min, max) = exposure_window(exposure);
        self.write_field::<u8>(volume, world.pp_exposure_control, 1);
        self.write_field::<f32>(volume, world.pp_min_exposure, min);
        self.write_field::<f32>(volume, world.pp_max_exposure, max);

        // Bloom is stored in the post-processing resource the volume points at,
        // not in the volume itself. Missing schema fields simply skip the write.
        self.apply_bloom(volume, world, view, original.bloom);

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

    /// Resolves the `PostProcessingResource_t` behind `m_hPostSettings`.
    ///
    /// `CStrongHandle` holds a `ResourceBinding_t*`; the actual resource lives
    /// at `binding->pData` (`+0`).
    unsafe fn bloom_resource(
        &self,
        volume: usize,
        world: &crate::cs2::schema::WorldOffsets,
    ) -> Option<usize> {
        let binding = self.field::<usize>(volume, world.post_settings)?;
        if binding == 0 {
            return None;
        }
        let resource = platform::read_ptr(binding)?;
        (resource != 0).then_some(resource)
    }

    /// Finds the embedded `PostProcessingResource_t` inside the resource object.
    ///
    /// `CStrongHandle` only exposes the runtime `CPostProcessingResource`, which
    /// has its own header/vtable; the schema struct does not start at the raw
    /// pointer. Writing at the raw pointer corrupts the object (the live log
    /// showed `m_bHasBloomParams = 80`) and eventually crashes the game on map
    /// load. Locate the struct by validating the boolean flags and float blocks
    /// around the documented offsets.
    unsafe fn bloom_base(&self, resource: usize) -> Option<usize> {
        if self.bloom_struct_at(resource) {
            return Some(resource);
        }
        for delta in (8..=0x4000).step_by(8) {
            let Some(base) = add(resource, delta) else {
                return None;
            };
            if self.bloom_struct_at(base) {
                logging::info(format!(
                    "night mode: bloom struct located at resource+{delta:#x} ({base:#x})"
                ));
                return Some(base);
            }
        }
        None
    }

    /// Strong signature for a live `PostProcessingResource_t`: every has-flag is
    /// a boolean and the tonemap/bloom parameter blocks decode to finite floats.
    unsafe fn bloom_struct_at(&self, base: usize) -> bool {
        if !self.readable(base, 0x158) {
            return false;
        }
        for offset in [0x00usize, 0x40, 0xCC, 0x120] {
            let Some(flag) = platform::read::<u8>(base + offset) else {
                return false;
            };
            if flag > 1 {
                return false;
            }
        }
        let Some(dim) = platform::read::<i32>(base + 0x10C) else {
            return false;
        };
        if !(0..=64).contains(&dim) {
            return false;
        }
        for i in 0..15 {
            let Some(value) = platform::read::<f32>(base + 0x04 + i * 4) else {
                return false;
            };
            if !value.is_finite() || value.abs() > 1.0e6 {
                return false;
            }
        }
        for i in 0..BLOOM_PARAMS_LEN {
            let Some(value) = platform::read::<f32>(base + 0x44 + i * 4) else {
                return false;
            };
            if !value.is_finite() || value.abs() > 1.0e6 {
                return false;
            }
        }
        true
    }

    unsafe fn read_bloom(
        &self,
        volume: usize,
        world: &crate::cs2::schema::WorldOffsets,
    ) -> Option<BloomOriginal> {
        if world.resource_has_bloom <= 0 || world.resource_bloom_params <= 0 {
            return None;
        }
        let resource = self.bloom_resource(volume, world)?;
        let base = self.bloom_base(resource).unwrap_or_else(|| {
            if !NIGHT_BLOOM_LAYOUT_WARNED.swap(true, Ordering::Relaxed) {
                logging::warn(format!(
                    "night mode: bloom layout not found in resource {resource:#x}; bloom writes skipped"
                ));
            }
            0
        });
        if base == 0 {
            return Some(BloomOriginal {
                resource,
                base,
                has_params: None,
                params: None,
                strength: None,
            });
        }
        let params = if world.resource_bloom_params > 0 {
            self.field::<[f32; BLOOM_PARAMS_LEN]>(base, world.resource_bloom_params)
        } else {
            None
        };
        let strength = params
            .as_ref()
            .map(|params| params[BLOOM_STRENGTH_INDEX])
            .or_else(|| {
                (world.bloom_strength > 0)
                    .then(|| {
                        self.field::<f32>(base, world.resource_bloom_params + world.bloom_strength)
                    })
                    .flatten()
            });
        Some(BloomOriginal {
            resource,
            base,
            has_params: self.field::<u8>(base, world.resource_has_bloom),
            params,
            strength,
        })
    }

    unsafe fn apply_bloom(
        &self,
        volume: usize,
        world: &crate::cs2::schema::WorldOffsets,
        _view: &crate::features::NightModeView,
        original: Option<BloomOriginal>,
    ) {
        if world.resource_has_bloom <= 0 || world.resource_bloom_params <= 0 {
            return;
        }
        let Some(resource) = self.bloom_resource(volume, world) else {
            return;
        };
        let Some(snapshot) = original.filter(|original| original.resource == resource) else {
            return;
        };
        let base = snapshot.base;
        if base == 0 {
            return;
        }
        if false {
            let strength = 0.0f32;
            self.write_field::<u8>(base, world.resource_has_bloom, 1);
            // A map-specific parameter set is kept; when the map reports
            // `m_bHasBloomParams = false` its bloom struct is zeroed, so a
            // strength write alone would leave a bloom configured with a zero
            // threshold and zero weights (invisible). Swap in the defaults.
            if let Some(params) = snapshot.params {
                let mut params = if snapshot.has_params == Some(1) {
                    params
                } else {
                    default_bloom_params()
                };
                params[BLOOM_STRENGTH_INDEX] = strength;
                self.write_field::<[f32; BLOOM_PARAMS_LEN]>(
                    base,
                    world.resource_bloom_params,
                    params,
                );
            } else if world.bloom_strength > 0 {
                self.write_field::<f32>(
                    base,
                    world.resource_bloom_params + world.bloom_strength,
                    strength,
                );
            }
            if !NIGHT_BLOOM_LOGGED.swap(true, Ordering::Relaxed) {
                let has = self.field::<u8>(base, world.resource_has_bloom);
                let readback =
                    self.field::<[f32; BLOOM_PARAMS_LEN]>(base, world.resource_bloom_params);
                logging::info(format!(
                    "night mode: bloom resource={resource:#x} base={base:#x} volume={volume:#x} settings@{:#x} has@{:#x} params@{:#x} original_has={:?} strength={strength:.2} readback_has={has:?} readback_strength={:?}",
                    world.post_settings,
                    world.resource_has_bloom,
                    world.resource_bloom_params,
                    snapshot.has_params,
                    readback.map(|params| params[BLOOM_STRENGTH_INDEX])
                ));
            }
            return;
        }
        if let Some(has_params) = snapshot.has_params {
            self.write_field::<u8>(base, world.resource_has_bloom, has_params);
        }
        if let Some(params) = snapshot.params {
            self.write_field::<[f32; BLOOM_PARAMS_LEN]>(base, world.resource_bloom_params, params);
        } else if let Some(strength) = snapshot.strength {
            self.write_field::<f32>(
                base,
                world.resource_bloom_params + world.bloom_strength,
                strength,
            );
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
        if state.tonemap.map(|(address, _)| address) != Some(controller) {
            let Some(original) = self.read_tonemap(controller, world) else {
                return;
            };
            state.tonemap = Some((controller, original));
        }

        let light = crate::game::light_hook::light_multiplier(view.light_color);
        let walls = [
            view.walls_color[0] * light[0],
            view.walls_color[1] * light[1],
            view.walls_color[2] * light[2],
        ];
        let luminance = (0.2126 * walls[0] + 0.7152 * walls[1] + 0.0722 * walls[2])
            .clamp(0.02, 1.0);
        let exposure = night_exposure(luminance.log2());
        // A wide window keeps the contrast: the renderer can still adapt up in
        // dark rooms and down on bright surfaces, so the map does not split
        // into black and blown-out halves.
        let (min, max) = exposure_window(exposure);
        self.write_field::<f32>(controller, world.tm_min_exposure, min);
        self.write_field::<f32>(controller, world.tm_max_exposure, max);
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
            bloom: self.read_bloom(volume, world),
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
            if let Some(bloom) = original.bloom.filter(|bloom| bloom.base != 0) {
                if let (Some(has_params), true) = (bloom.has_params, world.resource_has_bloom > 0) {
                    self.write_field::<u8>(bloom.base, world.resource_has_bloom, has_params);
                }
                if let (Some(params), true) = (bloom.params, world.resource_bloom_params > 0) {
                    self.write_field::<[f32; BLOOM_PARAMS_LEN]>(
                        bloom.base,
                        world.resource_bloom_params,
                        params,
                    );
                } else if let (Some(strength), true) = (
                    bloom.strength,
                    world.resource_bloom_params > 0 && world.bloom_strength > 0,
                ) {
                    self.write_field::<f32>(
                        bloom.base,
                        world.resource_bloom_params + world.bloom_strength,
                        strength,
                    );
                }
            }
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
        if current.is_some() && current != Some(controller) {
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

    pub unsafe fn snapshot(&self, scan_grenades: bool) -> Snapshot {
        let snapshot_start = Instant::now();
        let curtime = self.curtime().unwrap_or(0.0);
        let local_pawn = self.local_pawn();
        let local_team =
            local_pawn.and_then(|pawn| platform::read::<u8>(add(pawn, self.offsets.team)?));
        // Deathmatch and other free-for-all modes set `mp_teammates_are_enemies`
        // while still assigning T/CT teams, so the team check alone would drop
        // every opponent. `None` means the convar is not resolved yet.
        let is_ffa = crate::cs2::cvar::is_ffa().unwrap_or(false);
        let local_ping = self.offsets.game_info.as_ref().and_then(|game_info| {
            let controller = self.local_controller()?;
            let address = add(controller, game_info.ping)?;
            platform::read::<u32>(address)
        });
        let players_start = Instant::now();
        let (players, spectators, grenades) = self.players(local_pawn, is_ffa, scan_grenades);
        crate::core::profile::record("game", "snapshot.players", players_start.elapsed());
        let aim = self.offsets.aim.as_ref();
        let local_origin = local_pawn.and_then(|pawn| self.origin(pawn));
        let local_eye_position = local_pawn.and_then(|pawn| {
            let origin = local_origin?;
            let offset = self.read_field::<Vec3>(pawn, aim?.eye_offset)?;
            let eye = origin + offset;
            eye.is_finite().then_some(eye)
        });
        let local_view_angles = local_pawn
            .and_then(|pawn| self.read_field::<Vec2>(pawn, aim?.view_angles))
            .filter(|angles| angles.x.is_finite() && angles.y.is_finite());
        let local_velocity =
            local_pawn.and_then(|pawn| self.read_field::<Vec3>(pawn, aim?.velocity));
        let local_flags = local_pawn.and_then(|pawn| {
            let offset = aim?.flags;
            (offset > 0)
                .then(|| self.read_field::<u32>(pawn, offset))
                .flatten()
        });
        let local_weapon_id = players
            .iter()
            .find(|player| player.is_local)
            .and_then(|player| player.weapon_id);
        let carried_start = Instant::now();
        let carried_c4 = local_pawn
            .and_then(|pawn| self.carried_c4(pawn, curtime))
            .or_else(|| {
                players
                    .iter()
                    .filter(|player| player.weapon_id == Some(C4_ITEM_INDEX))
                    .find_map(|player| self.carried_c4(player.entity, curtime))
            });
        crate::core::profile::record("game", "snapshot.carried_c4", carried_start.elapsed());

        let local_pawn_present = local_pawn.is_some();
        if local_pawn_present
            != LOCAL_PAWN_PRESENT.swap(local_pawn_present, std::sync::atomic::Ordering::Relaxed)
        {
            if let Some(pawn) = local_pawn {
                logging::info(format!("local pawn resolved: {pawn:#x}"));
            } else if !players.is_empty() {
                logging::warn(
                    "local pawn lost while players exist; using player scan for plant alert",
                );
            }
        }

        let rules_start = Instant::now();
        let round_start_time = self.round_start_time();
        crate::core::profile::record("game", "snapshot.rules", rules_start.elapsed());
        let bomb_start = Instant::now();
        let bomb = self.bomb();
        crate::core::profile::record("game", "snapshot.bomb", bomb_start.elapsed());
        let matrix_start = Instant::now();
        let view_matrix = self.view_matrix();
        crate::core::profile::record("game", "snapshot.view_matrix", matrix_start.elapsed());
        crate::core::profile::record("game", "snapshot.total", snapshot_start.elapsed());
        Snapshot {
            curtime,
            in_game: curtime > 0.0 && (local_pawn.is_some() || !players.is_empty()),
            round_start_time,
            local_pawn,
            local_team,
            is_ffa,
            local_ping,
            players,
            spectators,
            bomb,
            carried_c4,
            view_matrix,
            local_eye_position,
            local_view_angles,
            local_velocity,
            local_flags,
            local_weapon_id,
            grenades,
            collision: self.collision_bvh.clone(),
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

    #[test]
    fn exposure_maps_ev_onto_the_neutral_base() {
        assert!((night_exposure(0.0) - 0.9).abs() < 1e-6);
        assert!((night_exposure(-1.0) - 0.45).abs() < 1e-6);
        assert!((night_exposure(1.0) - 1.8).abs() < 1e-6);
        // The EV clamp keeps a runaway pick from collapsing the exposure
        // window; the result is finite and brighter than the neutral base.
        let clamped = night_exposure(4.0);
        assert!(clamped > 0.9 && clamped.is_finite());
    }

    #[test]
    fn smoke_is_the_only_recolourable_effect_class() {
        assert!(is_smoke_class("C_SmokeGrenadeProjectile"));
        assert!(!is_smoke_class("C_HEGrenadeProjectile"));
    }
}
