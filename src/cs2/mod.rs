//! Knowledge about the CS2 module layout.
//!
//! Only the subset needed by the ported features lives here: global vars,
//! entity system / entity list, player pawn fields, carried C4 and planted C4.
//! See `patterns.rs` for the signatures and `.ai.readme` for how to add more.

use std::fmt;

use crate::core::pattern::{self, MemSegment, Pattern, PatternSpec, Resolved};
use crate::core::platform::Module;

pub mod catalog;
pub mod cvar;
pub mod imgui;
pub mod input;
pub mod patterns;
pub mod schema;

pub use crate::core::build::CLIENT_MODULE;

/// Offsets embedded at build time from the dumper output.
///
/// `build.rs` parses `dumper/offsets.txt` (or `$EBOLB_OFFSETS`) and writes
/// this module into `OUT_DIR`. `DUMPED` holds `(name, value, is_address)`:
/// addresses are relative to the module base, offsets are raw struct fields.
mod dump {
    include!(concat!(env!("OUT_DIR"), "/offsets.rs"));
}

pub use dump::{DUMPED, DUMP_SOURCE, IMGUI_DUMPED};

/// `GlobalVars::curtime` (after 48 bytes of padding in the original struct).
pub const GLOBAL_VARS_CURTIME: usize = 0x30;
/// `GlobalVars::m_szMapName` (pointer to the current map's VPK name).
pub const GLOBAL_VARS_MAP_NAME: usize = 0x198;

/// `sizeof(cs2::CEntityIdentity)`.
pub const ENTITY_IDENTITY_SIZE: usize = 112;
/// `CEntityIdentity::entity`.
pub const IDENTITY_ENTITY: usize = 0;
/// `CEntityIdentity::handle`.
pub const IDENTITY_HANDLE: usize = 16;

/// The game indexes the chunk table with `(handle >> 9) & 0x3F`, i.e. 64
/// chunks of 512 identities (`1 << 15` entity slots).
pub const ENTITY_CHUNKS: usize = 64;
pub const IDENTITIES_PER_CHUNK: usize = 512;

/// `INVALID_EHANDLE_INDEX`.
pub const INVALID_ENTITY_HANDLE: u32 = u32::MAX;

/// Number of competitive teammate colors (`cs2::kPlayerColorIndexCount`).
pub const PLAYER_COLOR_COUNT: u8 = 5;

/// Signatures the runtime can start without. They refine a feature (render
/// hook, player hue, scene-object diagnostics, bomb info, skybox rebuild) but
/// a missing match must not keep the cheat from loading.
pub fn is_optional(name: &str) -> bool {
    matches!(
        name,
        "view_render"
            | "active_weapon"
            | "player_controller_handle"
            | "player_color_index"
            | "player_scene_object_updater_handle"
            | "render_component"
            | "scene_object_updaters"
            | "scene_object_updater"
            | "scene_object_attributes"
            | "scene_object_renderable_flags"
            | "scene_system"
            | "set_scene_object_attribute"
            | "night_skybox_update"
            | "game_rules"
            | "round_start_time"
            | "round_restart_time"
            | "round_length"
            | "round_win_status"
            | "player_resource"
            | "bombsite_a_center"
            | "bombsite_b_center"
            | "vphys_world"
    )
}

/// Maximum plausible struct-field offset; guards against a broken signature
/// silently producing garbage.
const MAX_FIELD_OFFSET: i32 = 0x4000;

/// One signature plus the name used in logs and diagnostics.
#[derive(Clone, Copy, Debug)]
pub struct SpecEntry {
    pub name: &'static str,
    pub spec: PatternSpec,
}

/// Every signature the runtime needs, in resolution order.
///
/// Keep this in sync with [`Offsets::resolve`]; `ebolb-diag` and the startup
/// diagnostics iterate this table.
pub const SPECS: &[SpecEntry] = &[
    SpecEntry {
        name: "global_vars",
        spec: patterns::GLOBAL_VARS,
    },
    SpecEntry {
        name: "local_player_controller",
        spec: patterns::LOCAL_PLAYER_CONTROLLER,
    },
    SpecEntry {
        name: "planted_c4",
        spec: patterns::PLANTED_C4,
    },
    SpecEntry {
        name: "entity_system",
        spec: patterns::ENTITY_SYSTEM,
    },
    SpecEntry {
        name: "world_to_projection",
        spec: patterns::WORLD_TO_PROJECTION,
    },
    SpecEntry {
        name: "view_render",
        spec: patterns::VIEW_RENDER,
    },
    SpecEntry {
        name: "abs_origin",
        spec: patterns::ENTITY_ABS_ORIGIN,
    },
    SpecEntry {
        name: "entity_list",
        spec: patterns::ENTITY_LIST,
    },
    SpecEntry {
        name: "health",
        spec: patterns::ENTITY_HEALTH,
    },
    SpecEntry {
        name: "life_state",
        spec: patterns::ENTITY_LIFE_STATE,
    },
    SpecEntry {
        name: "team",
        spec: patterns::ENTITY_TEAM,
    },
    SpecEntry {
        name: "weapon_services",
        spec: patterns::PLAYER_WEAPON_SERVICES,
    },
    SpecEntry {
        name: "active_weapon",
        spec: patterns::WEAPON_SERVICES_ACTIVE_WEAPON,
    },
    SpecEntry {
        name: "pawn_handle",
        spec: patterns::PLAYER_CONTROLLER_PAWN_HANDLE,
    },
    SpecEntry {
        name: "player_controller_handle",
        spec: patterns::PLAYER_CONTROLLER_HANDLE,
    },
    SpecEntry {
        name: "player_color_index",
        spec: patterns::PLAYER_COLOR_INDEX,
    },
    SpecEntry {
        name: "player_scene_object_updater_handle",
        spec: patterns::PLAYER_SCENE_OBJECT_UPDATER_HANDLE,
    },
    SpecEntry {
        name: "render_component",
        spec: patterns::ENTITY_RENDER_COMPONENT,
    },
    SpecEntry {
        name: "scene_object_updaters",
        spec: patterns::SCENE_OBJECT_UPDATERS,
    },
    SpecEntry {
        name: "scene_object_updater",
        spec: patterns::SCENE_OBJECT_UPDATER,
    },
    SpecEntry {
        name: "scene_object_attributes",
        spec: patterns::SCENE_OBJECT_ATTRIBUTES,
    },
    SpecEntry {
        name: "scene_object_renderable_flags",
        spec: patterns::SCENE_OBJECT_RENDERABLE_FLAGS,
    },
    SpecEntry {
        name: "scene_system",
        spec: patterns::SCENE_SYSTEM,
    },
    SpecEntry {
        name: "set_scene_object_attribute",
        spec: patterns::SET_SCENE_OBJECT_ATTRIBUTE,
    },
    SpecEntry {
        name: "c4_planting",
        spec: patterns::C4_IS_PLANTING,
    },
    SpecEntry {
        name: "c4_arming_end",
        spec: patterns::C4_ARMING_END,
    },
    SpecEntry {
        name: "bomb_site",
        spec: patterns::BOMB_SITE,
    },
    SpecEntry {
        name: "bomb_ticking",
        spec: patterns::BOMB_TICKING,
    },
    SpecEntry {
        name: "bomb_blow_time",
        spec: patterns::BOMB_BLOW_TIME,
    },
    SpecEntry {
        name: "bomb_defuser",
        spec: patterns::BOMB_DEFUSER,
    },
    SpecEntry {
        name: "bomb_defuse_end",
        spec: patterns::BOMB_DEFUSE_END,
    },
    SpecEntry {
        name: "game_rules",
        spec: patterns::GAME_RULES,
    },
    SpecEntry {
        name: "round_start_time",
        spec: patterns::ROUND_START_TIME,
    },
    SpecEntry {
        name: "round_restart_time",
        spec: patterns::ROUND_RESTART_TIME,
    },
    SpecEntry {
        name: "round_length",
        spec: patterns::ROUND_LENGTH,
    },
    SpecEntry {
        name: "round_win_status",
        spec: patterns::ROUND_WIN_STATUS,
    },
    SpecEntry {
        name: "player_resource",
        spec: patterns::PLAYER_RESOURCE,
    },
    SpecEntry {
        name: "bombsite_a_center",
        spec: patterns::BOMBSITE_A_CENTER,
    },
    SpecEntry {
        name: "bombsite_b_center",
        spec: patterns::BOMBSITE_B_CENTER,
    },
    SpecEntry {
        name: "night_skybox_update",
        spec: patterns::NIGHT_SKYBOX_UPDATE,
    },
];

/// Field and pointer offsets resolved from the game's code section.
#[derive(Clone, Debug)]
pub struct Offsets {
    // Addresses of global variables (read the pointer at the address).
    pub global_vars: usize,
    pub local_player_controller: usize,
    pub planted_c4: usize,
    pub entity_system: usize,
    pub world_to_projection: usize,
    /// Global variable holding the `CViewRender*` used for the render hook.
    pub view_render: usize,

    // Function pointers.
    pub abs_origin: usize,
    /// `SetSceneObjectAttributeFloat4`, used by model glow. Zero when the
    /// signature is missing; model glow is then disabled.
    pub set_scene_object_attribute: usize,
    /// Global `CSceneSystem*`, used to allocate a missing attribute list.
    pub scene_system: usize,
    /// `C_EnvSky::ForceUpdateSkybox`, used to rebuild the cached skybox after
    /// night mode rewrites the sky tint. Zero when the signature is missing;
    /// the sky tint then stays invisible.
    pub night_skybox_update: usize,

    // Struct field offsets.
    pub entity_list: i32,
    pub health: i32,
    pub life_state: i32,
    pub team: i32,
    pub weapon_services: i32,
    pub active_weapon: i32,
    pub pawn_handle: i32,
    pub player_controller_handle: i32,
    pub player_color_index: i32,
    // Legacy scene-object offsets kept for diagnostics. Chams uses the
    // `DrawArray` vtable hook instead of these fields.
    /// `C_CSPlayerPawn::sceneObjectUpdaterHandle`.
    pub player_scene_object_updater_handle: i32,
    /// `C_BaseEntity::m_pRenderComponent`.
    pub render_component: i32,
    /// `CRenderComponent::sceneObjectUpdaters` (`CUtlVector`).
    pub scene_object_updaters: i32,
    /// `SceneObjectUpdaterHandle_t::sceneObject`.
    pub scene_object_updater: i32,
    /// `CSceneObject::attributes`.
    pub scene_object_attributes: i32,
    /// `CSceneObject::m_nRenderableFlags`.
    pub scene_object_renderable_flags: i32,
    pub c4_planting: i32,
    pub c4_arming_end: i32,
    pub bomb_site: i32,
    pub bomb_ticking: i32,
    pub bomb_blow_time: i32,
    pub bomb_defuser: i32,
    pub bomb_defuse_end: i32,

    // Bomb info extras. These are not part of the build-time dump; they are
    // resolved from the live client module when the dump path is used.
    /// Global `C_CSGameRules*` (round start, length and win status).
    pub game_rules: usize,
    pub round_start_time: i32,
    pub round_restart_time: i32,
    pub round_length: i32,
    pub round_win_status: i32,
    /// Global `C_CSPlayerResource*`, used for the nearest-bombsite check.
    pub player_resource: usize,
    /// `C_CSPlayerResource::GetBombsiteACenter`.
    pub bombsite_a_center: usize,
    /// `C_CSPlayerResource::GetBombsiteBCenter`.
    pub bombsite_b_center: usize,

    /// Schema-derived fields the aimbot needs. Resolved separately at startup
    /// because the build-time dump only stores signature values; it stays
    /// `None` when `libschemasystem.so` could not be inspected.
    pub aim: Option<schema::AimOffsets>,
    /// Schema-derived fields night mode needs (camera services, active
    /// post-processing volume, tonemap controller). Resolved separately from
    /// the signature dump and `None` while the schema is unavailable.
    pub world: Option<schema::WorldOffsets>,
    /// Schema-derived observer/name fields for the spectator list.
    pub spectators: Option<schema::SpectatorOffsets>,
    /// Schema-derived controller fields for the game-info HUD.
    pub game_info: Option<schema::GameInfoOffsets>,
    /// Schema-derived entity fields for the actual day/night transition.
    pub lighting: Option<schema::LightingOffsets>,
    /// Live `CCSGOInput` object, found through RTTI. `None` means the aimbot
    /// can only write `v_angle`; the input system may then overwrite it.
    pub input: Option<input::InputOffsets>,
}

/// Names of the signatures that could not be resolved.
#[derive(Debug, Clone, Default)]
pub struct MissingPatterns {
    pub names: Vec<&'static str>,
}

impl MissingPatterns {
    fn push(&mut self, name: &'static str) {
        self.names.push(name);
    }

    fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}

impl fmt::Display for MissingPatterns {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "missing patterns: {}", self.names.join(", "))
    }
}

impl std::error::Error for MissingPatterns {}

struct Resolver<'module> {
    module: &'module Module,
    missing: MissingPatterns,
}

impl<'module> Resolver<'module> {
    fn address(&mut self, name: &'static str, spec: &PatternSpec) -> Option<usize> {
        match pattern::resolve(self.module, spec) {
            Ok(Resolved::Address(address)) if address != 0 => Some(address),
            _ => {
                self.missing.push(name);
                None
            }
        }
    }

    fn offset(&mut self, name: &'static str, spec: &PatternSpec) -> Option<i32> {
        match pattern::resolve(self.module, spec) {
            Ok(Resolved::Offset(value)) if value > 0 && value < MAX_FIELD_OFFSET => Some(value),
            _ => {
                self.missing.push(name);
                None
            }
        }
    }

    fn offset_i8(&mut self, name: &'static str, spec: &PatternSpec) -> Option<i32> {
        let parsed = Pattern::parse(spec.text).ok()?;
        let result = pattern::scan(self.module, &parsed)?.add(spec.add);
        match result.byte() {
            Some(value) if value > 0 => Some(value as i32),
            _ => {
                self.missing.push(name);
                None
            }
        }
    }
}

impl Offsets {
    /// Builds offsets from the values embedded at build time.
    ///
    /// Returns `None` when no dump was present or the dump is incomplete, so
    /// the caller can fall back to [`Self::scan`]. `base` is the client
    /// module's load base; dumped addresses are stored relative to it.
    pub fn from_dump(base: usize) -> Option<Self> {
        if DUMPED.is_empty() {
            return None;
        }
        Self::from_entries(DUMPED, base)
    }

    fn from_entries(entries: &[(&'static str, i64, bool)], base: usize) -> Option<Self> {
        let lookup = |name: &str| {
            entries
                .iter()
                .find(|(entry, _, _)| *entry == name)
                .map(|(_, value, is_address)| (*value, *is_address))
        };

        let address = |name: &str| -> Option<usize> {
            match lookup(name)? {
                (value, true) if value > 0 => base.checked_add(value as usize),
                _ => None,
            }
        };

        let offset = |name: &str| -> Option<i32> {
            match lookup(name)? {
                (value, false) => {
                    let value = i32::try_from(value).ok()?;
                    if value > 0 && value < MAX_FIELD_OFFSET {
                        Some(value)
                    } else {
                        None
                    }
                }
                _ => None,
            }
        };

        Some(Self {
            global_vars: address("global_vars")?,
            local_player_controller: address("local_player_controller")?,
            planted_c4: address("planted_c4")?,
            entity_system: address("entity_system")?,
            world_to_projection: address("world_to_projection")?,
            view_render: address("view_render").unwrap_or(0),
            abs_origin: address("abs_origin")?,
            entity_list: offset("entity_list")?,
            health: offset("health")?,
            life_state: offset("life_state")?,
            team: offset("team")?,
            weapon_services: offset("weapon_services")?,
            active_weapon: offset("active_weapon").unwrap_or(0),
            pawn_handle: offset("pawn_handle")?,
            player_controller_handle: offset("player_controller_handle").unwrap_or(0),
            player_color_index: offset("player_color_index").unwrap_or(0),
            player_scene_object_updater_handle: offset("player_scene_object_updater_handle")
                .unwrap_or(0),
            render_component: offset("render_component").unwrap_or(0),
            scene_object_updaters: offset("scene_object_updaters").unwrap_or(0),
            scene_object_updater: offset("scene_object_updater").unwrap_or(0),
            scene_object_attributes: offset("scene_object_attributes").unwrap_or(0),
            scene_object_renderable_flags: offset("scene_object_renderable_flags").unwrap_or(0),
            set_scene_object_attribute: address("set_scene_object_attribute").unwrap_or(0),
            scene_system: address("scene_system").unwrap_or(0),
            night_skybox_update: address("night_skybox_update").unwrap_or(0),
            c4_planting: offset("c4_planting")?,
            c4_arming_end: offset("c4_arming_end")?,
            bomb_site: offset("bomb_site")?,
            bomb_ticking: offset("bomb_ticking")?,
            bomb_blow_time: offset("bomb_blow_time")?,
            bomb_defuser: offset("bomb_defuser")?,
            bomb_defuse_end: offset("bomb_defuse_end")?,
            game_rules: address("game_rules").unwrap_or(0),
            round_start_time: offset("round_start_time").unwrap_or(0),
            round_restart_time: offset("round_restart_time").unwrap_or(0),
            round_length: offset("round_length").unwrap_or(0),
            round_win_status: offset("round_win_status").unwrap_or(0),
            player_resource: address("player_resource").unwrap_or(0),
            bombsite_a_center: address("bombsite_a_center").unwrap_or(0),
            bombsite_b_center: address("bombsite_b_center").unwrap_or(0),
            aim: None,
            world: None,
            spectators: None,
            game_info: None,
            lighting: None,
            input: None,
        })
    }

    /// Uses the build-time dump when it is complete, otherwise scans the
    /// client module for every signature.
    pub fn resolve(client: &Module) -> Result<Self, MissingPatterns> {
        if let Some(mut offsets) = Self::from_dump(client.base()) {
            offsets.resolve_scene_offsets(client);
            offsets.resolve_night_skybox(client);
            offsets.resolve_bomb_info(client);
            return Ok(offsets);
        }
        Self::scan(client)
    }

    /// Resolves the skybox rebuild signature when it is still unknown.
    ///
    /// `dumper/offsets.txt` was written before `NIGHT_SKYBOX_UPDATE` existed,
    /// so [`Self::from_dump`] leaves the field at zero. Without the function
    /// the sky tint never reaches the renderer. Resolving it here keeps the
    /// dump-based start (the common one) fully working.
    pub fn resolve_night_skybox(&mut self, client: &Module) {
        if self.night_skybox_update != 0 {
            return;
        }
        let mut resolver = Resolver {
            module: client,
            missing: MissingPatterns::default(),
        };
        self.night_skybox_update = resolver
            .address("night_skybox_update", &patterns::NIGHT_SKYBOX_UPDATE)
            .or_else(|| {
                resolver.address(
                    "night_skybox_update_fallback",
                    &patterns::NIGHT_SKYBOX_UPDATE_FALLBACK,
                )
            })
            .unwrap_or(0);
    }

    /// Resolves the extra signatures bomb info needs (game rules and player
    /// resource). Older `dumper/offsets.txt` files lack them, so the dump-based
    /// startup scans for the missing ones once. All of them are optional: when
    /// a lookup fails the plant alert simply loses its round-end colour or its
    /// bombsite icon.
    pub(crate) fn resolve_bomb_info(&mut self, client: &Module) {
        if self.game_rules != 0
            && self.round_start_time != 0
            && self.round_restart_time != 0
            && self.round_length != 0
            && self.round_win_status != 0
            && self.player_resource != 0
            && self.bombsite_a_center != 0
            && self.bombsite_b_center != 0
        {
            return;
        }
        let mut resolver = Resolver {
            module: client,
            missing: MissingPatterns::default(),
        };
        if self.game_rules == 0 {
            self.game_rules = resolver
                .address("game_rules", &patterns::GAME_RULES)
                .unwrap_or(0);
        }
        if self.round_start_time == 0 {
            self.round_start_time = resolver
                .offset_i8("round_start_time", &patterns::ROUND_START_TIME)
                .unwrap_or(0);
        }
        if self.round_restart_time == 0 {
            self.round_restart_time = resolver
                .offset_i8("round_restart_time", &patterns::ROUND_RESTART_TIME)
                .unwrap_or(0);
        }
        if self.round_length == 0 {
            self.round_length = resolver
                .offset_i8("round_length", &patterns::ROUND_LENGTH)
                .unwrap_or(0);
        }
        if self.round_win_status == 0 {
            self.round_win_status = resolver
                .offset("round_win_status", &patterns::ROUND_WIN_STATUS)
                .unwrap_or(0);
        }
        if self.player_resource == 0 {
            self.player_resource = resolver
                .address("player_resource", &patterns::PLAYER_RESOURCE)
                .unwrap_or(0);
        }
        if self.bombsite_a_center == 0 {
            self.bombsite_a_center = resolver
                .address("bombsite_a_center", &patterns::BOMBSITE_A_CENTER)
                .unwrap_or(0);
        }
        if self.bombsite_b_center == 0 {
            self.bombsite_b_center = resolver
                .address("bombsite_b_center", &patterns::BOMBSITE_B_CENTER)
                .unwrap_or(0);
        }
    }

    /// Resolves the legacy scene-object offsets directly from the live client
    /// module.
    ///
    /// Chams no longer uses these offsets, but the values stay available for
    /// diagnostics and for a future scene-object feature. The patterns remain
    /// optional, so a missing one never blocks startup.
    pub(crate) fn resolve_scene_offsets(&mut self, client: &Module) {
        let mut resolver = Resolver {
            module: client,
            missing: MissingPatterns::default(),
        };
        if let Some(value) = resolver.offset("render_component", &patterns::ENTITY_RENDER_COMPONENT)
        {
            self.render_component = value;
        }
        if let Some(value) = resolver.offset(
            "player_scene_object_updater_handle",
            &patterns::PLAYER_SCENE_OBJECT_UPDATER_HANDLE,
        ) {
            self.player_scene_object_updater_handle = value;
        }
        if let Some(value) =
            resolver.offset_i8("scene_object_updaters", &patterns::SCENE_OBJECT_UPDATERS)
        {
            self.scene_object_updaters = value;
        }
        if let Some(value) =
            resolver.offset_i8("scene_object_updater", &patterns::SCENE_OBJECT_UPDATER)
        {
            self.scene_object_updater = value;
        }
        if let Some(value) = resolver.offset(
            "scene_object_attributes",
            &patterns::SCENE_OBJECT_ATTRIBUTES,
        ) {
            self.scene_object_attributes = value;
        }
        if let Some(value) = resolver.offset_i8(
            "scene_object_renderable_flags",
            &patterns::SCENE_OBJECT_RENDERABLE_FLAGS,
        ) {
            self.scene_object_renderable_flags = value;
        }
        if let Some(value) = resolver.address("scene_system", &patterns::SCENE_SYSTEM) {
            self.scene_system = value;
        }
        if let Some(value) = resolver.address(
            "set_scene_object_attribute",
            &patterns::SET_SCENE_OBJECT_ATTRIBUTE,
        ) {
            self.set_scene_object_attribute = value;
        }
    }

    /// Scans the client module and resolves every required signature.
    ///
    /// Returns all missing pattern names so the caller can log them at once
    /// and retry after the game finishes loading.
    pub fn scan(client: &Module) -> Result<Self, MissingPatterns> {
        let mut resolver = Resolver {
            module: client,
            missing: MissingPatterns::default(),
        };

        let global_vars = resolver.address("global_vars", &patterns::GLOBAL_VARS);
        let local_player_controller = resolver.address(
            "local_player_controller",
            &patterns::LOCAL_PLAYER_CONTROLLER,
        );
        let planted_c4 = resolver.address("planted_c4", &patterns::PLANTED_C4);
        let entity_system = resolver.address("entity_system", &patterns::ENTITY_SYSTEM);
        let world_to_projection =
            resolver.address("world_to_projection", &patterns::WORLD_TO_PROJECTION);
        let view_render = resolver.address("view_render", &patterns::VIEW_RENDER);
        let abs_origin = resolver.address("abs_origin", &patterns::ENTITY_ABS_ORIGIN);

        let entity_list = resolver.offset_i8("entity_list", &patterns::ENTITY_LIST);
        let health = resolver.offset("health", &patterns::ENTITY_HEALTH);
        let life_state = resolver.offset("life_state", &patterns::ENTITY_LIFE_STATE);
        let team = resolver.offset("team", &patterns::ENTITY_TEAM);

        // Fixed offsets from the CS2 schema dump; the pattern-based resolver
        // was returning stale/wrong values for these fields.
        let weapon_services = Some(0x1278);
        let active_weapon = Some(0x60);
        let pawn_handle = resolver.offset("pawn_handle", &patterns::PLAYER_CONTROLLER_PAWN_HANDLE);
        let player_controller_handle = resolver.offset(
            "player_controller_handle",
            &patterns::PLAYER_CONTROLLER_HANDLE,
        );
        let player_color_index =
            resolver.offset("player_color_index", &patterns::PLAYER_COLOR_INDEX);
        let player_scene_object_updater_handle = resolver.offset(
            "player_scene_object_updater_handle",
            &patterns::PLAYER_SCENE_OBJECT_UPDATER_HANDLE,
        );

        let render_component =
            resolver.offset("render_component", &patterns::ENTITY_RENDER_COMPONENT);
        let scene_object_updaters =
            resolver.offset_i8("scene_object_updaters", &patterns::SCENE_OBJECT_UPDATERS);
        let scene_object_updater =
            resolver.offset_i8("scene_object_updater", &patterns::SCENE_OBJECT_UPDATER);
        let scene_object_attributes = resolver.offset(
            "scene_object_attributes",
            &patterns::SCENE_OBJECT_ATTRIBUTES,
        );
        let scene_object_renderable_flags = resolver.offset_i8(
            "scene_object_renderable_flags",
            &patterns::SCENE_OBJECT_RENDERABLE_FLAGS,
        );
        let scene_system = resolver.address("scene_system", &patterns::SCENE_SYSTEM);
        let set_scene_object_attribute = resolver.address(
            "set_scene_object_attribute",
            &patterns::SET_SCENE_OBJECT_ATTRIBUTE,
        );

        let c4_planting = resolver.offset("c4_planting", &patterns::C4_IS_PLANTING);
        let c4_arming_end = resolver.offset("c4_arming_end", &patterns::C4_ARMING_END);

        let bomb_site = resolver.offset("bomb_site", &patterns::BOMB_SITE);
        let bomb_ticking = resolver.offset("bomb_ticking", &patterns::BOMB_TICKING);
        let bomb_blow_time = resolver.offset("bomb_blow_time", &patterns::BOMB_BLOW_TIME);
        let bomb_defuser = resolver.offset("bomb_defuser", &patterns::BOMB_DEFUSER);
        let bomb_defuse_end = resolver.offset("bomb_defuse_end", &patterns::BOMB_DEFUSE_END);

        let game_rules = resolver.address("game_rules", &patterns::GAME_RULES);
        let round_start_time = resolver.offset_i8("round_start_time", &patterns::ROUND_START_TIME);
        let round_restart_time =
            resolver.offset_i8("round_restart_time", &patterns::ROUND_RESTART_TIME);
        let round_length = resolver.offset_i8("round_length", &patterns::ROUND_LENGTH);
        let round_win_status = resolver.offset("round_win_status", &patterns::ROUND_WIN_STATUS);
        let player_resource = resolver.address("player_resource", &patterns::PLAYER_RESOURCE);
        let bombsite_a_center = resolver.address("bombsite_a_center", &patterns::BOMBSITE_A_CENTER);
        let bombsite_b_center = resolver.address("bombsite_b_center", &patterns::BOMBSITE_B_CENTER);

        let night_skybox_update =
            resolver.address("night_skybox_update", &patterns::NIGHT_SKYBOX_UPDATE);

        // `view_render` only enables the game-thread hook; the player-color
        // pair only refines `player_or_team`. Without them the runtime still
        // runs, falling back to polling and team colors respectively.
        resolver.missing.names.retain(|name| !is_optional(name));

        if !resolver.missing.is_empty() {
            return Err(resolver.missing);
        }

        Ok(Self {
            global_vars: global_vars.unwrap(),
            local_player_controller: local_player_controller.unwrap(),
            planted_c4: planted_c4.unwrap(),
            entity_system: entity_system.unwrap(),
            world_to_projection: world_to_projection.unwrap(),
            view_render: view_render.unwrap_or(0),
            abs_origin: abs_origin.unwrap(),
            entity_list: entity_list.unwrap(),
            health: health.unwrap(),
            life_state: life_state.unwrap(),
            team: team.unwrap(),
            weapon_services: weapon_services.unwrap_or(0x1278),
            active_weapon: active_weapon.unwrap_or(0x60),
            pawn_handle: pawn_handle.unwrap(),
            player_controller_handle: player_controller_handle.unwrap_or(0),
            player_color_index: player_color_index.unwrap_or(0),
            player_scene_object_updater_handle: player_scene_object_updater_handle.unwrap_or(0),
            render_component: render_component.unwrap_or(0),
            scene_object_updaters: scene_object_updaters.unwrap_or(0),
            scene_object_updater: scene_object_updater.unwrap_or(0),
            scene_object_attributes: scene_object_attributes.unwrap_or(0),
            scene_object_renderable_flags: scene_object_renderable_flags.unwrap_or(0),
            set_scene_object_attribute: set_scene_object_attribute.unwrap_or(0),
            scene_system: scene_system.unwrap_or(0),
            night_skybox_update: night_skybox_update.unwrap_or(0),
            c4_planting: c4_planting.unwrap(),
            c4_arming_end: c4_arming_end.unwrap(),
            bomb_site: bomb_site.unwrap(),
            bomb_ticking: bomb_ticking.unwrap(),
            bomb_blow_time: bomb_blow_time.unwrap(),
            bomb_defuser: bomb_defuser.unwrap(),
            bomb_defuse_end: bomb_defuse_end.unwrap(),
            game_rules: game_rules.unwrap_or(0),
            round_start_time: round_start_time.unwrap_or(0),
            round_restart_time: round_restart_time.unwrap_or(0),
            round_length: round_length.unwrap_or(0),
            round_win_status: round_win_status.unwrap_or(0),
            player_resource: player_resource.unwrap_or(0),
            bombsite_a_center: bombsite_a_center.unwrap_or(0),
            bombsite_b_center: bombsite_b_center.unwrap_or(0),
            aim: None,
            world: None,
            spectators: None,
            game_info: None,
            lighting: None,
            input: None,
        })
    }

    /// Current map name from `GlobalVars`, empty while the map is loading.
    pub fn current_map(&self) -> Option<String> {
        let global_vars = unsafe { crate::core::platform::read_ptr(self.global_vars) }?;
        let name_address = global_vars.checked_add(GLOBAL_VARS_MAP_NAME)?;
        let name = unsafe { crate::core::platform::read_ptr(name_address) }?;
        crate::core::platform::read_cstring(name, 128)
    }

    pub fn summary(&self) -> String {
        format!(
            "global_vars={:#x} local_player={:#x} planted_c4={:#x} entity_system={:#x} \
             view_render={:#x} entity_list=+{:#x} health=+{:#x} team=+{:#x} \
             weapon_services=+{:#x}",
            self.global_vars,
            self.local_player_controller,
            self.planted_c4,
            self.entity_system,
            self.view_render,
            self.entity_list,
            self.health,
            self.team,
            self.weapon_services
        )
    }
}

/// One signature's diagnostic result.
#[derive(Clone, Debug)]
pub struct PatternReport {
    pub name: &'static str,
    pub text: &'static str,
    pub matches: usize,
    pub resolved: Option<Resolved>,
    pub error: Option<String>,
}

/// Signature report for a module image.
///
/// The runtime logs this once at startup and `ebolb-diag` prints it for a
/// running game process. A signature matching more than once is ambiguous:
/// the first match is used, but after a game update it may be the wrong one.
#[derive(Clone, Debug)]
pub struct Diagnostics {
    pub module: String,
    pub base: usize,
    pub reports: Vec<PatternReport>,
}

impl Diagnostics {
    /// Scans every entry of [`SPECS`] against `segments`.
    /// `read_ptr` resolves pointers for [`pattern::Op::Get`].
    pub fn collect(
        module: &str,
        base: usize,
        segments: &[MemSegment<'_>],
        read_ptr: impl Fn(usize) -> Option<usize>,
    ) -> Self {
        Self::collect_with(module, base, segments, SPECS, read_ptr)
    }

    /// Same as [`Diagnostics::collect`], for an arbitrary signature table.
    ///
    /// The dumper uses this for [`imgui::SPECS`], which lives in
    /// `libscenesystem.so` instead of the client module.
    pub fn collect_with(
        module: &str,
        base: usize,
        segments: &[MemSegment<'_>],
        specs: &[SpecEntry],
        read_ptr: impl Fn(usize) -> Option<usize>,
    ) -> Self {
        let reports = specs
            .iter()
            .map(|entry| {
                let scan =
                    pattern::scan_segments(segments, &entry.spec, |address| read_ptr(address));
                PatternReport {
                    name: entry.name,
                    text: entry.spec.text,
                    matches: scan.matches,
                    resolved: scan.resolved,
                    error: scan.error,
                }
            })
            .collect();

        Self {
            module: module.to_owned(),
            base,
            reports,
        }
    }

    pub fn resolved_count(&self) -> usize {
        self.reports
            .iter()
            .filter(|report| report.resolved.is_some())
            .count()
    }

    pub fn is_complete(&self) -> bool {
        self.reports.iter().all(|report| report.resolved.is_some())
    }

    /// Names of signatures that did not resolve.
    pub fn missing(&self) -> Vec<&'static str> {
        self.reports
            .iter()
            .filter(|report| report.resolved.is_none())
            .map(|report| report.name)
            .collect()
    }

    /// Names of signatures that matched more than once.
    pub fn duplicates(&self) -> Vec<&'static str> {
        self.reports
            .iter()
            .filter(|report| report.matches > 1)
            .map(|report| report.name)
            .collect()
    }

    /// Human-readable table for the log and the CLI.
    pub fn table(&self) -> String {
        let mut output = format!(
            "module {} (base {:#x}, {} signature(s), {} resolved)\n",
            self.module,
            self.base,
            self.reports.len(),
            self.resolved_count()
        );
        output.push_str(&format!(
            "{:<24} {:>7}  {:<18} {}\n",
            "name", "matches", "result", "status"
        ));

        for report in &self.reports {
            let result = match report.resolved {
                Some(Resolved::Address(address)) => format!("{address:#x}"),
                Some(Resolved::Offset(offset)) => format!("+{offset:#x}"),
                None => "-".to_owned(),
            };
            let status = if let Some(error) = &report.error {
                error.clone()
            } else if report.matches > 1 {
                "ambiguous (multiple matches)".to_owned()
            } else if report.resolved.is_some() {
                "ok".to_owned()
            } else {
                "not found".to_owned()
            };

            output.push_str(&format!(
                "{:<24} {:>7}  {:<18} {}\n",
                report.name, report.matches, result, status
            ));
        }
        output
    }

    /// Machine-readable report used by `ebolb-diag --json`.
    pub fn json(&self) -> String {
        let mut output = format!(
            "{{\"module\":\"{}\",\"base\":{},\"resolved\":{},\"total\":{},\"patterns\":[",
            json_escape(&self.module),
            self.base,
            self.resolved_count(),
            self.reports.len()
        );

        for (index, report) in self.reports.iter().enumerate() {
            if index > 0 {
                output.push(',');
            }
            let resolved = match report.resolved {
                Some(Resolved::Address(address)) => format!("\"{address:#x}\""),
                Some(Resolved::Offset(offset)) => format!("\"+{offset:#x}\""),
                None => "null".to_owned(),
            };
            let error = report
                .error
                .as_deref()
                .map(|error| format!("\"{}\"", json_escape(error)))
                .unwrap_or_else(|| "null".to_owned());

            output.push_str(&format!(
                "{{\"name\":\"{}\",\"pattern\":\"{}\",\"matches\":{},\"result\":{},\"error\":{}}}",
                report.name, report.text, report.matches, resolved, error
            ));
        }

        output.push_str("]}");
        output
    }
}

fn json_escape(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            character if character.is_control() => {
                output.push_str(&format!("\\u{:04x}", character as u32));
            }
            character => output.push(character),
        }
    }
    output
}

#[cfg(test)]
mod diagnostics_tests {
    use super::*;

    fn report(name: &'static str, matches: usize, resolved: Option<Resolved>) -> PatternReport {
        PatternReport {
            name,
            text: "AA BB",
            matches,
            resolved,
            error: None,
        }
    }

    #[test]
    fn classifies_missing_and_duplicates() {
        let diagnostics = Diagnostics {
            module: "libclient.so".to_owned(),
            base: 0x1000,
            reports: vec![
                report("global_vars", 1, Some(Resolved::Address(0x1010))),
                report("health", 2, Some(Resolved::Offset(0x1A8))),
                report("team", 0, None),
            ],
        };

        assert_eq!(diagnostics.resolved_count(), 2);
        assert_eq!(diagnostics.missing(), vec!["team"]);
        assert_eq!(diagnostics.duplicates(), vec!["health"]);
        assert!(!diagnostics.is_complete());

        let table = diagnostics.table();
        assert!(table.contains("health"));
        assert!(table.contains("+0x1a8"));
        assert!(table.contains("ambiguous"));
        assert!(table.contains("not found"));
    }

    fn dump_entries() -> Vec<(&'static str, i64, bool)> {
        vec![
            ("global_vars", 0x100, true),
            ("local_player_controller", 0x200, true),
            ("planted_c4", 0x300, true),
            ("entity_system", 0x400, true),
            ("world_to_projection", 0x500, true),
            ("abs_origin", 0x600, true),
            ("entity_list", 0x10, false),
            ("health", 0x1a8, false),
            ("life_state", 0x1b0, false),
            ("team", 0x1c0, false),
            ("weapon_services", 0x1d0, false),
            ("pawn_handle", 0x1e0, false),
            ("c4_planting", 0x1f0, false),
            ("c4_arming_end", 0x200, false),
            ("bomb_site", 0x210, false),
            ("bomb_ticking", 0x220, false),
            ("bomb_blow_time", 0x230, false),
            ("bomb_defuser", 0x240, false),
            ("bomb_defuse_end", 0x250, false),
        ]
    }

    #[test]
    fn builds_offsets_from_dump_entries() {
        let entries = dump_entries();
        let offsets = Offsets::from_entries(&entries, 0x1000).expect("complete dump");

        assert_eq!(offsets.global_vars, 0x1100);
        assert_eq!(offsets.abs_origin, 0x1600);
        assert_eq!(offsets.health, 0x1a8);
        assert_eq!(offsets.entity_list, 0x10);
        // Optional entries are absent and fall back to zero.
        assert_eq!(offsets.view_render, 0);
        assert_eq!(offsets.active_weapon, 0);
        assert_eq!(offsets.player_color_index, 0);
    }

    #[test]
    fn rejects_incomplete_or_invalid_dump_entries() {
        let mut entries = dump_entries();
        entries.retain(|(name, _, _)| *name != "health");
        assert!(Offsets::from_entries(&entries, 0x1000).is_none());

        let mut entries = dump_entries();
        entries.retain(|(name, _, _)| *name != "global_vars");
        assert!(Offsets::from_entries(&entries, 0x1000).is_none());

        let mut entries = dump_entries();
        for entry in &mut entries {
            if entry.0 == "health" {
                entry.1 = MAX_FIELD_OFFSET as i64;
            }
        }
        assert!(Offsets::from_entries(&entries, 0x1000).is_none());
    }

    #[test]
    fn embedded_dump_is_complete_when_present() {
        // The dumper can write a partial file while the game is still loading;
        // such a file must not be embedded by the build.
        if DUMPED.is_empty() {
            return;
        }
        assert!(
            Offsets::from_dump(0x1000).is_some(),
            "embedded dump is incomplete; rerun ebolb-dumper"
        );
    }

    #[test]
    fn json_report_is_escaped() {
        let diagnostics = Diagnostics {
            module: "/home/user/ebolb \"CS2\"/libclient.so".to_owned(),
            base: 16,
            reports: vec![PatternReport {
                name: "global_vars",
                text: "48 8B ? ?",
                matches: 1,
                resolved: Some(Resolved::Address(0x20)),
                error: Some("quote \" here".to_owned()),
            }],
        };

        let json = diagnostics.json();
        assert!(json.contains("/home/user/ebolb \\\"CS2\\\"/libclient.so"));
        assert!(json.contains("\"result\":\"0x20\""));
        assert!(json.contains("quote \\\" here"));
        assert!(json.starts_with('{') && json.ends_with('}'));
    }
}
