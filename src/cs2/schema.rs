//! Minimal runtime schema reader.
//!
//! CS2 stores most struct-field offsets in `libschemasystem.so` instead of
//! encoding them in the client code. The build-time dumper only scans code
//! signatures, so the aimbot fields (`v_angle`, bone transform pointer,
//! `m_vecViewOffset`, ...) are resolved here instead of being hardcoded: field
//! layouts move with every game update.
//!
//! The layout is the one used by other internal CS2 cheats:
//!
//! * `CTypeScope*` array at `SchemaSystem + 0x1F0` (count) / `+0x1F8` (data);
//! * each scope has 256 hash buckets of `0x48` bytes at `+0x600` and a free
//!   list at `+0x580`;
//! * a class has its name pointer at `+0x08`, size at `+0x20`, field count at
//!   `+0x24` and its field array at `+0x30`; fields are `0x20` bytes with the
//!   name pointer first and a little-endian `i32` offset at `+0x10`.

use std::collections::{HashMap, HashSet};

use crate::core::build::CLIENT_MODULE;
use crate::core::pattern::{self, PatternSpec, Resolved};
use crate::core::platform;

/// Module that owns the schema type system.
pub const SCHEMA_MODULE: &str = "libschemasystem.so";
/// Module whose schema scope holds the physics mesh/hull layouts.
pub const PHYSICS_MODULE: &str = "libvphysics2.so";
/// Materialsystem schema scope, which holds the post-processing resource
/// classes (`PostProcessingResource_t` and its bloom parameters).
pub const MATERIALS_MODULE: &str = "libmaterialsystem2.so";

/// `mov rax, [rip+disp32]; lea rdx, [rip+disp32]; mov r9, r13` — the global
/// `SchemaSystem*` loader.
pub const SCHEMA_SYSTEM: PatternSpec =
    PatternSpec::new("48 8B 05 ? ? ? ? 48 8D 15 ? ? ? ? 4C 89 E9")
        .add(3)
        .abs(4)
        .get();

const MAX_SCOPES: i32 = 4096;
const MAX_CLASSES: usize = 0x10000;
const MAX_FIELDS: i16 = 20_000;
const MAX_STRING: usize = 256;

/// Pawn/skeleton field offsets resolved from the game's schema.
///
/// Only [`Self::view_angles`], [`Self::eye_offset`], [`Self::game_scene_node`],
/// [`Self::model_state`] and [`Self::skeleton_instance`] are required to aim;
/// the rest are optional so a single renamed schema field does not disable the
/// whole feature.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AimOffsets {
    /// `C_BasePlayerPawn::v_angle`.
    pub view_angles: i32,
    /// `C_CSPlayerPawn::m_angEyeAngles` (written together with `v_angle`).
    pub eye_angles: i32,
    /// `C_BaseModelEntity::m_vecViewOffset`.
    pub eye_offset: i32,
    /// `C_CSPlayerPawn::m_iShotsFired`.
    pub shots_fired: i32,
    /// `C_CSPlayerPawnBase::m_flFlashDuration`.
    pub flash_duration: i32,
    /// `C_BaseEntity::m_pGameSceneNode`.
    pub game_scene_node: i32,
    /// `C_BaseEntity::m_vecVelocity`.
    pub velocity: i32,
    /// `C_BaseEntity::m_fFlags` (`FL_ONGROUND` is bit 0), used by auto strafe.
    pub flags: i32,
    /// `CSkeletonInstance::m_modelState`.
    pub model_state: i32,
    /// `CBodyComponentSkeletonInstance::m_skeletonInstance`.
    pub skeleton_instance: i32,
    /// `C_CSPlayerPawn::m_pAimPunchServices`.
    pub aim_punch_services: i32,
    /// `C_CSPlayerPawn::m_entitySpottedState`.
    pub entity_spotted_state: i32,
    /// `EntitySpottedState_t::m_bSpotted` (relative to the struct above).
    pub spotted: i32,
    /// `EntitySpottedState_t::m_bSpottedByMask` (relative to the struct above).
    pub spotted_mask: i32,
    /// `CCSPlayer_AimPunchServices` cache vector (derived from the schema).
    pub aim_punch_cache: i32,
    /// `CCSPlayer_AimPunchServices::m_predictableBaseAngle` (QAngle).
    ///
    /// The client predicts recoil locally and applies this angle to the
    /// camera, so it is in sync with what the player sees. The networked
    /// values (`m_unpredictableBaseAngle`, the cache vector) lag behind on
    /// official servers.
    pub predictable_base_angle: i32,
    /// `CCSPlayer_AimPunchServices::m_predictableBaseTick`.
    pub predictable_base_tick: i32,
    /// `CCSPlayer_AimPunchServices::m_predictableBaseTickInterpAmount`.
    pub predictable_base_tick_interp: i32,
    /// `CCSPlayer_AimPunchServices::m_predictableBaseAngleVel`.
    pub predictable_base_angle_vel: i32,
    /// `CCSPlayer_AimPunchServices::m_unpredictableBaseAngle`.
    pub unpredictable_base_angle: i32,
    /// `C_EconEntity::m_AttributeManager`.
    pub weapon_attribute_manager: i32,
    /// `C_AttributeContainer::m_Item`.
    pub weapon_item: i32,
    /// `C_EconItemView::m_iItemDefinitionIndex`.
    pub weapon_item_definition_index: i32,
    /// `C_CSPlayerPawn::m_iIDEntIndex` (entity under the crosshair).
    pub crosshair_entity: i32,
    /// `C_CSPlayerPawn::m_bIsScoped`.
    pub is_scoped: i32,
    /// `C_BasePlayerWeapon::m_iClip1` (relative to the active weapon).
    pub clip1: i32,
    /// `C_BasePlayerPawn::m_flFOVSensitivityAdjust`.
    pub fov_sensitivity_adjust: i32,
    /// `C_BasePlayerPawn::m_flMouseSensitivity`.
    pub mouse_sensitivity: i32,
}

impl AimOffsets {
    /// Field offsets captured from a CS2 client schema dump. They are only a
    /// fallback for when `libschemasystem.so` cannot be inspected (main menu,
    /// schema signature moved, restricted process); the live schema is always
    /// preferred because these values move with every game update.
    pub const fn fallback() -> Self {
        Self {
            view_angles: 0x1330,
            eye_angles: 0x44a0,
            eye_offset: 0xee0,
            shots_fired: 0x2d48,
            flash_duration: 0x1498,
            game_scene_node: 0x4a0,
            velocity: 0x5a0,
            flags: 0,
            model_state: 0x140,
            skeleton_instance: 0x80,
            aim_punch_services: 0x1520,
            entity_spotted_state: 0x2d18,
            spotted: 0x8,
            spotted_mask: 0xc,
            aim_punch_cache: 0x88,
            predictable_base_angle: 0x50,
            predictable_base_tick: 0x48,
            predictable_base_tick_interp: 0x4c,
            predictable_base_angle_vel: 0x5c,
            unpredictable_base_angle: 0xa4,
            weapon_attribute_manager: 0x1218,
            weapon_item: 0x50,
            weapon_item_definition_index: 0x10c2,
            crosshair_entity: 0x4584,
            is_scoped: 0x2d30,
            clip1: 0x27b8,
            fov_sensitivity_adjust: 0x1424,
            mouse_sensitivity: 0x1428,
        }
    }

    /// True when the fields needed to select and write a target are present.
    pub fn is_ready(&self) -> bool {
        self.view_angles > 0
            && self.eye_offset > 0
            && self.game_scene_node > 0
            && self.model_state > 0
            && self.skeleton_instance > 0
    }

    /// Copies any field the live schema did not expose from the fallback.
    /// Required fields are merged too, so a partially resolved schema still
    /// leaves the aimbot usable.
    fn fill_missing(&mut self, fallback: &Self) {
        let merge = |value: &mut i32, fallback: i32| {
            if *value <= 0 {
                *value = fallback;
            }
        };
        merge(&mut self.view_angles, fallback.view_angles);
        merge(&mut self.eye_angles, fallback.eye_angles);
        merge(&mut self.eye_offset, fallback.eye_offset);
        merge(&mut self.shots_fired, fallback.shots_fired);
        merge(&mut self.flash_duration, fallback.flash_duration);
        merge(&mut self.game_scene_node, fallback.game_scene_node);
        merge(&mut self.velocity, fallback.velocity);
        merge(&mut self.flags, fallback.flags);
        merge(&mut self.model_state, fallback.model_state);
        merge(&mut self.skeleton_instance, fallback.skeleton_instance);
        merge(&mut self.aim_punch_services, fallback.aim_punch_services);
        merge(
            &mut self.entity_spotted_state,
            fallback.entity_spotted_state,
        );
        merge(&mut self.spotted, fallback.spotted);
        merge(&mut self.spotted_mask, fallback.spotted_mask);
        merge(&mut self.aim_punch_cache, fallback.aim_punch_cache);
        merge(
            &mut self.weapon_attribute_manager,
            fallback.weapon_attribute_manager,
        );
        merge(&mut self.weapon_item, fallback.weapon_item);
        merge(
            &mut self.weapon_item_definition_index,
            fallback.weapon_item_definition_index,
        );
        merge(&mut self.crosshair_entity, fallback.crosshair_entity);
        merge(&mut self.is_scoped, fallback.is_scoped);
        merge(&mut self.clip1, fallback.clip1);
        merge(
            &mut self.fov_sensitivity_adjust,
            fallback.fov_sensitivity_adjust,
        );
        merge(&mut self.mouse_sensitivity, fallback.mouse_sensitivity);
        merge(
            &mut self.predictable_base_angle,
            fallback.predictable_base_angle,
        );
        merge(
            &mut self.predictable_base_tick,
            fallback.predictable_base_tick,
        );
        merge(
            &mut self.predictable_base_tick_interp,
            fallback.predictable_base_tick_interp,
        );
        merge(
            &mut self.predictable_base_angle_vel,
            fallback.predictable_base_angle_vel,
        );
        merge(
            &mut self.unpredictable_base_angle,
            fallback.unpredictable_base_angle,
        );
    }

    fn from_scope(scope: &ModuleScope) -> Self {
        let field = |class: &str, name: &str| scope.offset(class, name).unwrap_or(0);
        let aim_punch_cache = field("CCSPlayer_AimPunchServices", "m_unpredictableBaseTick") - 0x18;

        Self {
            view_angles: field("C_BasePlayerPawn", "v_angle"),
            eye_angles: field("C_CSPlayerPawn", "m_angEyeAngles"),
            eye_offset: field("C_BaseModelEntity", "m_vecViewOffset"),
            shots_fired: field("C_CSPlayerPawn", "m_iShotsFired"),
            flash_duration: field("C_CSPlayerPawnBase", "m_flFlashDuration"),
            game_scene_node: field("C_BaseEntity", "m_pGameSceneNode"),
            velocity: field("C_BaseEntity", "m_vecVelocity"),
            flags: field("C_BaseEntity", "m_fFlags"),
            model_state: field("CSkeletonInstance", "m_modelState"),
            skeleton_instance: field("CBodyComponentSkeletonInstance", "m_skeletonInstance"),
            aim_punch_services: field("C_CSPlayerPawn", "m_pAimPunchServices"),
            entity_spotted_state: field("C_CSPlayerPawn", "m_entitySpottedState"),
            spotted: field("EntitySpottedState_t", "m_bSpotted"),
            spotted_mask: field("EntitySpottedState_t", "m_bSpottedByMask"),
            aim_punch_cache,
            predictable_base_angle: field("CCSPlayer_AimPunchServices", "m_predictableBaseAngle"),
            predictable_base_tick: field("CCSPlayer_AimPunchServices", "m_predictableBaseTick"),
            predictable_base_tick_interp: field(
                "CCSPlayer_AimPunchServices",
                "m_predictableBaseTickInterpAmount",
            ),
            predictable_base_angle_vel: field(
                "CCSPlayer_AimPunchServices",
                "m_predictableBaseAngleVel",
            ),
            unpredictable_base_angle: field(
                "CCSPlayer_AimPunchServices",
                "m_unpredictableBaseAngle",
            ),
            weapon_attribute_manager: field("C_EconEntity", "m_AttributeManager"),
            weapon_item: field("C_AttributeContainer", "m_Item"),
            weapon_item_definition_index: 0x10c2,
            crosshair_entity: field("C_CSPlayerPawn", "m_iIDEntIndex"),
            is_scoped: field("C_CSPlayerPawn", "m_bIsScoped"),
            clip1: field("C_BasePlayerWeapon", "m_iClip1"),
            fov_sensitivity_adjust: field("C_BasePlayerPawn", "m_flFOVSensitivityAdjust"),
            mouse_sensitivity: field("C_BasePlayerPawn", "m_flMouseSensitivity"),
        }
    }
}

/// Field offsets for the spectator list.
///
/// Only the observer chain and the owning controller's name/SteamID are
/// needed: a pawn with observer services whose target is the local pawn is a
/// spectator, and `m_hController` (already resolved for player colours) gives
/// us the controller. There is no fallback because the known offsets in this
/// repository were dumped from a different platform layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpectatorOffsets {
    /// `C_BasePlayerPawn::m_pObserverServices`.
    pub observer_services: i32,
    /// `CPlayer_ObserverServices::m_iObserverMode`. Zero means the observer
    /// services exist but the player is not actually spectating; stale targets
    /// can otherwise survive a round transition.
    pub observer_mode: i32,
    /// `CPlayer_ObserverServices::m_hObserverTarget`.
    pub observer_target: i32,
    /// `CBasePlayerController::m_iszPlayerName` (`char[128]`).
    pub player_name: i32,
    /// `CBasePlayerController::m_steamID`.
    pub steam_id: i32,
    /// `C_CSObserverPawn::m_hOriginalController`, a fallback for observer
    /// pawns whose inherited `C_BasePlayerPawn::m_hController` is not set.
    pub observer_original_controller: i32,
    /// `CCSPlayerController::m_hObserverPawn`. Used to reject orphaned
    /// observer pawns that still point at a previous round's target.
    pub observer_pawn: i32,
    /// `CCSPlayerController::m_bPawnIsAlive`. Alive players cannot be
    /// spectators; this also drops observer components left on a respawned
    /// pawn.
    pub pawn_is_alive: i32,
}

impl SpectatorOffsets {
    pub fn is_ready(&self) -> bool {
        self.observer_services > 0
            && self.observer_mode > 0
            && self.observer_target > 0
            && self.player_name > 0
            && self.steam_id > 0
    }

    fn from_scope(scope: &ModuleScope) -> Self {
        let field = |class: &str, name: &str| scope.offset(class, name).unwrap_or(0);
        Self {
            observer_services: field("C_BasePlayerPawn", "m_pObserverServices"),
            observer_mode: field("CPlayer_ObserverServices", "m_iObserverMode"),
            observer_target: field("CPlayer_ObserverServices", "m_hObserverTarget"),
            player_name: field("CBasePlayerController", "m_iszPlayerName"),
            steam_id: field("CBasePlayerController", "m_steamID"),
            observer_original_controller: field("C_CSObserverPawn", "m_hOriginalController"),
            observer_pawn: field("CCSPlayerController", "m_hObserverPawn"),
            pawn_is_alive: field("CCSPlayerController", "m_bPawnIsAlive"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GameInfoOffsets {
    pub ping: i32,
}

impl GameInfoOffsets {
    fn is_ready(&self) -> bool {
        self.ping > 0
    }

    fn from_scope(scope: &ModuleScope) -> Self {
        Self {
            ping: scope.offset("CCSPlayerController", "m_iPing").unwrap_or(0),
        }
    }
}

/// Field offsets of the physics mesh and hull structs, used to read the live
/// collision BVH from the game's `VPhysWorld`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhysicsOffsets {
    /// `RnMesh_t::m_Vertices`.
    pub mesh_vertices: i32,
    /// `RnMesh_t::m_Triangles`.
    pub mesh_triangles: i32,
    /// `RnHull_t::m_VertexPositions`.
    pub hull_vertices: i32,
    /// `RnHull_t::m_Edges`.
    pub hull_edges: i32,
    /// `RnHull_t::m_Faces`.
    pub hull_faces: i32,
}

impl PhysicsOffsets {
    /// Field offsets from a known CS2 build, used when the physics schema
    /// scope is unavailable. These layouts are stable across builds unlike
    /// the client offsets, but the live schema is still preferred.
    pub const fn fallback() -> Self {
        Self {
            mesh_vertices: 0x30,
            mesh_triangles: 0x48,
            hull_vertices: 0x70,
            hull_edges: 0xc8,
            hull_faces: 0xe0,
        }
    }

    fn is_ready(&self) -> bool {
        self.mesh_vertices > 0
            && self.mesh_triangles > 0
            && self.hull_vertices > 0
            && self.hull_edges > 0
            && self.hull_faces > 0
    }

    fn fill_missing(&mut self, fallback: &Self) {
        let merge = |value: &mut i32, fallback: i32| {
            if *value <= 0 {
                *value = fallback;
            }
        };
        merge(&mut self.mesh_vertices, fallback.mesh_vertices);
        merge(&mut self.mesh_triangles, fallback.mesh_triangles);
        merge(&mut self.hull_vertices, fallback.hull_vertices);
        merge(&mut self.hull_edges, fallback.hull_edges);
        merge(&mut self.hull_faces, fallback.hull_faces);
    }
}

/// Field offsets for world lighting control (night mode).
///
/// `CPlayer_CameraServices` exposes the active post-processing volume and the
/// tonemap controller as entity handles. Writing both sources gives the same
/// result as the two common night-mode approaches: the map's post-processing
/// volume clamp and the final auto-exposure range. The live schema is always
/// preferred; the fallback values are a known client build.
///
/// The day/night entity set (`LightingOffsets`) is separate: those values are
/// read from the map's `env_sky`, `env_global_light`, `env_gradient_fog` and
/// light entities.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorldOffsets {
    /// `C_BasePlayerPawn::m_pCameraServices`.
    pub camera_services: i32,
    /// `CPlayer_CameraServices::m_hActivePostProcessingVolume`.
    pub active_pp_volume: i32,
    /// `CPlayer_CameraServices::m_hTonemapController`.
    pub tonemap_controller: i32,
    /// `C_PostProcessingVolume::m_flMinExposure`.
    pub pp_min_exposure: i32,
    /// `C_PostProcessingVolume::m_flMaxExposure`.
    pub pp_max_exposure: i32,
    /// `C_PostProcessingVolume::m_flExposureCompensation`.
    pub pp_compensation: i32,
    /// `C_PostProcessingVolume::m_flExposureFadeSpeedUp`.
    pub pp_fade_up: i32,
    /// `C_PostProcessingVolume::m_flExposureFadeSpeedDown`.
    pub pp_fade_down: i32,
    /// `C_PostProcessingVolume::m_flTonemapEVSmoothingRange`.
    pub pp_smoothing: i32,
    /// `C_PostProcessingVolume::m_bExposureControl`.
    pub pp_exposure_control: i32,
    /// `C_PostProcessingVolume::m_hPostSettings` (a `CStrongHandle` to the
    /// map's `PostProcessingResource_t`).
    pub post_settings: i32,
    /// `PostProcessingResource_t::m_bHasBloomParams`.
    pub resource_has_bloom: i32,
    /// `PostProcessingResource_t::m_bloomParams` (the embedded bloom struct).
    pub resource_bloom_params: i32,
    /// `PostProcessingBloomParameters_t::m_flBloomStrength`.
    pub bloom_strength: i32,
    /// `C_SmokeGrenadeProjectile::m_vSmokeColor` (a `Vector` used by the smoke
    /// renderer, so writing it recolours a live smoke cloud).
    pub smoke_color: i32,
    /// `C_TonemapController2::m_flAutoExposureMin`.
    pub tm_min_exposure: i32,
    /// `C_TonemapController2::m_flAutoExposureMax`.
    pub tm_max_exposure: i32,
    /// `C_TonemapController2::m_flExposureAdaptationSpeedUp`.
    pub tm_adapt_up: i32,
    /// `C_TonemapController2::m_flExposureAdaptationSpeedDown`.
    pub tm_adapt_down: i32,
    /// `C_TonemapController2::m_flTonemapEVSmoothingRange`.
    pub tm_smoothing: i32,
}

impl WorldOffsets {
    /// Fallback values from a known CS2 client build. Post-processing and
    /// tonemap fields move with game updates, so the live schema is preferred.
    pub const fn fallback() -> Self {
        Self {
            camera_services: 0x1328,
            active_pp_volume: 0x200,
            tonemap_controller: 0xa8,
            pp_min_exposure: 0x11a4,
            pp_max_exposure: 0x11a8,
            pp_compensation: 0x11ac,
            pp_fade_up: 0x11b0,
            pp_fade_down: 0x11b4,
            pp_smoothing: 0x11b8,
            pp_exposure_control: 0x11bd,
            // Bloom lives in the post-processing resource, not in the volume.
            // The live materialsystem2 schema is preferred; these are the
            // known Windows/Linux layout values for the current build.
            post_settings: 0x1190,
            resource_has_bloom: 0x40,
            resource_bloom_params: 0x44,
            // Offset is relative to `m_bloomParams`, so the absolute field is
            // `0x44 + 0x4 = 0x48` in the resource.
            bloom_strength: 0x4,
            // Resolved from the live client schema (absent in the 0 fallback).
            smoke_color: 0,
            // Linux `C_TonemapController2` layout (the old 0x6xx values were
            // the Windows one and landed outside the entity).
            tm_min_exposure: 0x77c,
            tm_max_exposure: 0x780,
            tm_adapt_up: 0x784,
            tm_adapt_down: 0x788,
            tm_smoothing: 0x78c,
        }
    }

    pub fn is_ready(&self) -> bool {
        self.camera_services > 0
            && self.active_pp_volume > 0
            && self.pp_min_exposure > 0
            && self.pp_max_exposure > 0
            && self.pp_exposure_control > 0
    }

    fn fill_missing(&mut self, fallback: &Self) {
        let merge = |value: &mut i32, fallback: i32| {
            if *value <= 0 {
                *value = fallback;
            }
        };
        merge(&mut self.camera_services, fallback.camera_services);
        merge(&mut self.active_pp_volume, fallback.active_pp_volume);
        merge(&mut self.tonemap_controller, fallback.tonemap_controller);
        merge(&mut self.pp_min_exposure, fallback.pp_min_exposure);
        merge(&mut self.pp_max_exposure, fallback.pp_max_exposure);
        merge(&mut self.pp_compensation, fallback.pp_compensation);
        merge(&mut self.pp_fade_up, fallback.pp_fade_up);
        merge(&mut self.pp_fade_down, fallback.pp_fade_down);
        merge(&mut self.pp_smoothing, fallback.pp_smoothing);
        merge(&mut self.pp_exposure_control, fallback.pp_exposure_control);
        merge(&mut self.post_settings, fallback.post_settings);
        merge(&mut self.resource_has_bloom, fallback.resource_has_bloom);
        merge(
            &mut self.resource_bloom_params,
            fallback.resource_bloom_params,
        );
        merge(&mut self.bloom_strength, fallback.bloom_strength);
        merge(&mut self.smoke_color, fallback.smoke_color);
        merge(&mut self.tm_min_exposure, fallback.tm_min_exposure);
        merge(&mut self.tm_max_exposure, fallback.tm_max_exposure);
        merge(&mut self.tm_adapt_up, fallback.tm_adapt_up);
        merge(&mut self.tm_adapt_down, fallback.tm_adapt_down);
        merge(&mut self.tm_smoothing, fallback.tm_smoothing);
    }

    fn from_scope(scope: &ModuleScope, materials: Option<&ModuleScope>) -> Self {
        let field = |class: &str, name: &str| scope.offset(class, name).unwrap_or(0);
        let material_field = |class: &str, name: &str| {
            materials
                .and_then(|scope| scope.offset(class, name))
                .unwrap_or(0)
        };
        Self {
            camera_services: field("C_BasePlayerPawn", "m_pCameraServices"),
            active_pp_volume: field("CPlayer_CameraServices", "m_hActivePostProcessingVolume"),
            tonemap_controller: field("CPlayer_CameraServices", "m_hTonemapController"),
            pp_min_exposure: field("C_PostProcessingVolume", "m_flMinExposure"),
            pp_max_exposure: field("C_PostProcessingVolume", "m_flMaxExposure"),
            pp_compensation: field("C_PostProcessingVolume", "m_flExposureCompensation"),
            pp_fade_up: field("C_PostProcessingVolume", "m_flExposureFadeSpeedUp"),
            pp_fade_down: field("C_PostProcessingVolume", "m_flExposureFadeSpeedDown"),
            pp_smoothing: field("C_PostProcessingVolume", "m_flTonemapEVSmoothingRange"),
            pp_exposure_control: field("C_PostProcessingVolume", "m_bExposureControl"),
            post_settings: field("C_PostProcessingVolume", "m_hPostSettings"),
            resource_has_bloom: material_field("PostProcessingResource_t", "m_bHasBloomParams"),
            resource_bloom_params: material_field("PostProcessingResource_t", "m_bloomParams"),
            bloom_strength: material_field("PostProcessingBloomParameters_t", "m_flBloomStrength"),
            smoke_color: field("C_SmokeGrenadeProjectile", "m_vSmokeColor"),
            tm_min_exposure: field("C_TonemapController2", "m_flAutoExposureMin"),
            tm_max_exposure: field("C_TonemapController2", "m_flAutoExposureMax"),
            tm_adapt_up: field("C_TonemapController2", "m_flExposureAdaptationSpeedUp"),
            tm_adapt_down: field("C_TonemapController2", "m_flExposureAdaptationSpeedDown"),
            tm_smoothing: field("C_TonemapController2", "m_flTonemapEVSmoothingRange"),
        }
    }
}

/// Field offsets for the map entities that make up an actual day/night
/// transition: the environment sky tint, the global light (sun/moon), the
/// gradient fog and the dynamic light entities.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LightingOffsets {
    pub sky: SkyOffsets,
    /// Absolute field offsets for a `C_GlobalLight` entity (the embedded
    /// `CGlobalLightBase` already included).
    pub global_light: GlobalLightOffsets,
    pub fog: FogOffsets,
    pub cubemap_fog: CubemapFogOffsets,
    pub barn_light: BarnLightOffsets,
    /// `C_EnvCombinedLightProbeVolume` — the map's baked light probe volume.
    ///
    /// Modern CS2 maps no longer ship `env_global_light`; their sun and
    /// ambient light are baked into this volume, whose colour and brightness
    /// still scale that light at render time. On such maps this is the only
    /// live lever for the world lighting.
    pub probe: ProbeOffsets,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SkyOffsets {
    /// `C_EnvSky::m_vTintColor` (Color/RGBA bytes).
    pub tint: i32,
    /// `C_EnvSky::m_vTintColorLightingOnly`.
    pub tint_lighting: i32,
    /// `C_EnvSky::m_flBrightnessScale`.
    pub brightness: i32,
    /// `C_EnvSky::m_bStartDisabled` (a map can ship the sky disabled).
    pub start_disabled: i32,
    /// `C_EnvSky::m_bEnabled`.
    pub enabled: i32,
    /// `C_EnvSky::m_hSkyMaterial` (`CStrongHandle<InfoForResourceTypeIMaterial2>`).
    /// Zero when the runtime schema does not expose the field.
    pub sky_material: i32,
    /// `C_EnvSky::m_hSkyMaterialLightingOnly` — the material the sky uses for
    /// the light it casts on the map. The renderer reads it separately from
    /// `m_hSkyMaterial`, so a skybox swap has to write both. Zero when the
    /// runtime schema does not expose the field.
    pub sky_material_lighting: i32,
}

/// Offset of the embedded `CGlobalLightBase` inside `C_GlobalLight`.
///
/// The base class fields are not repeated in `C_GlobalLight`'s own schema
/// entry, so a schema lookup only yields the base-relative offset. Writing
/// those values without the shift lands in unrelated entity data.
///
/// The base sits right after the inherited `C_BaseEntity` and ends at the
/// entity's first own field: `C_GlobalLight::m_WindClothForceHandle` (+0xC40 in
/// the current Linux build) directly follows the base, whose last field
/// `m_hEnvSky` is at +0x4BC, i.e. `CGlobalLightBase` is 0x4C0 bytes and starts
/// at 0xC40 - 0x4C0 = 0x780. The old 0x600 value came from a Windows build
/// with a smaller `C_BaseEntity`; with it every sun write landed 0x180 bytes
/// too early, in unrelated entity data.
pub const GLOBAL_LIGHT_BASE_OFFSET: i32 = 0x780;

/// `sizeof(CGlobalLightBase)`: its last field `m_hEnvSky` is at +0x4BC.
pub const GLOBAL_LIGHT_BASE_SIZE: i32 = 0x4c0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GlobalLightOffsets {
    /// `CGlobalLightBase::m_SpotLightAngles` (QAngle: pitch/yaw/roll).
    pub angles: i32,
    /// `CGlobalLightBase::m_LightColor`.
    pub light_color: i32,
    pub ambient1: i32,
    pub ambient2: i32,
    pub ambient3: i32,
    pub ambient_scale1: i32,
    pub ambient_scale2: i32,
    pub ground_scale: i32,
    /// `CGlobalLightBase::m_flLightScale` (sun/moon intensity).
    pub light_scale: i32,
    /// `CGlobalLightBase::m_flCloudScale`.
    pub cloud_scale: i32,
    pub cloud1_speed: i32,
    pub cloud2_speed: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FogOffsets {
    /// `C_GradientFog::m_fogColor`.
    pub color: i32,
    /// `C_GradientFog::m_flFogStrength`.
    pub strength: i32,
    /// `C_GradientFog::m_bStartDisabled`.
    pub start_disabled: i32,
    /// `C_GradientFog::m_bIsEnabled`.
    pub enabled: i32,
    /// `C_GradientFog::m_flFogStartDistance`.
    pub start_distance: i32,
    /// `C_GradientFog::m_flFogEndDistance`.
    pub end_distance: i32,
    /// `C_GradientFog::m_bHeightFogEnabled`.
    pub height_fog_enabled: i32,
    /// `C_GradientFog::m_flFogStartHeight`.
    pub start_height: i32,
    /// `C_GradientFog::m_flFogEndHeight`.
    pub end_height: i32,
    /// `C_GradientFog::m_flFogMaxOpacity`.
    pub max_opacity: i32,
    /// `C_GradientFog::m_flFogFalloffExponent`.
    pub falloff: i32,
    /// `C_GradientFog::m_flFogVerticalExponent`.
    pub vertical_exponent: i32,
    /// `C_GradientFog::m_flFadeTime`.
    pub fade_time: i32,
}

/// `C_EnvCubemapFog` — the distance/height fog the sky cubemap is drawn with.
/// A reference night map raises its opacity and lowers the LOD bias, which is
/// what gives the horizon its haze; it is not baked into the lightmaps, so it
/// can be reproduced on any map.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CubemapFogOffsets {
    pub start_distance: i32,
    pub end_distance: i32,
    pub falloff: i32,
    pub height_fog_enabled: i32,
    pub height_end: i32,
    pub height_exponent: i32,
    pub lod_bias: i32,
    pub active: i32,
    pub max_opacity: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProbeOffsets {
    /// `C_EnvCombinedLightProbeVolume::m_Entity_Color`.
    pub color: i32,
    /// `m_Entity_flBrightness`.
    pub brightness: i32,
    /// `m_Entity_bStartDisabled`.
    pub start_disabled: i32,
    /// `m_Entity_bEnabled`.
    pub enabled: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BarnLightOffsets {
    /// `C_BarnLight::m_bEnabled`.
    pub enabled: i32,
    /// `C_BarnLight::m_flBrightness`.
    pub brightness: i32,
    /// `C_BarnLight::m_flBrightnessScale`.
    pub brightness_scale: i32,
    /// `C_BarnLight::m_nDirectLight` — the flag that makes the light
    /// contribute to direct lighting.
    pub direct_light: i32,
    /// `C_BarnLight::m_flFogStrength` — the volumetric halo around the light.
    pub fog_strength: i32,
    /// `C_BarnLight::m_Color` — the emitted light colour (RGBA bytes). Zero
    /// when the runtime schema does not expose the field.
    pub color: i32,
}

impl LightingOffsets {
    pub const fn fallback() -> Self {
        Self {
            // Linux client layout (the old 0x10xx values were the Windows
            // one; on Linux they point past the entity's sky fields).
            sky: SkyOffsets {
                tint: 0x1034,
                tint_lighting: 0x1038,
                brightness: 0x103c,
                start_disabled: 0x1030,
                enabled: 0x1054,
                // `ForceUpdateSkybox` checks this handle at +0x1020.
                sky_material: 0x1020,
                sky_material_lighting: 0,
            },
            global_light: GlobalLightOffsets {
                angles: GLOBAL_LIGHT_BASE_OFFSET + 0x20,
                light_color: GLOBAL_LIGHT_BASE_OFFSET + 0x6c,
                ambient1: GLOBAL_LIGHT_BASE_OFFSET + 0x70,
                ambient2: GLOBAL_LIGHT_BASE_OFFSET + 0x74,
                ambient3: GLOBAL_LIGHT_BASE_OFFSET + 0x78,
                ambient_scale1: GLOBAL_LIGHT_BASE_OFFSET + 0xb0,
                ambient_scale2: GLOBAL_LIGHT_BASE_OFFSET + 0xb4,
                ground_scale: GLOBAL_LIGHT_BASE_OFFSET + 0xb8,
                light_scale: GLOBAL_LIGHT_BASE_OFFSET + 0xbc,
                cloud_scale: GLOBAL_LIGHT_BASE_OFFSET + 0x90,
                cloud1_speed: GLOBAL_LIGHT_BASE_OFFSET + 0x94,
                cloud2_speed: GLOBAL_LIGHT_BASE_OFFSET + 0x9c,
            },
            fog: FogOffsets {
                color: 0x7ac,
                strength: 0x7b0,
                start_disabled: 0x7b8,
                enabled: 0x7b9,
                start_distance: 0x788,
                end_distance: 0x78c,
                height_fog_enabled: 0x790,
                start_height: 0x794,
                end_height: 0x798,
                max_opacity: 0x7a0,
                falloff: 0x7a4,
                vertical_exponent: 0x7a8,
                fade_time: 0x7b4,
            },
            cubemap_fog: CubemapFogOffsets {
                start_distance: 0x780,
                end_distance: 0x77c,
                falloff: 0x784,
                height_fog_enabled: 0x788,
                height_end: 0x790,
                height_exponent: 0x798,
                lod_bias: 0x79c,
                active: 0x7a0,
                max_opacity: 0x7a4,
            },
            barn_light: BarnLightOffsets {
                enabled: 0x1020,
                brightness: 0x1030,
                brightness_scale: 0x1034,
                direct_light: 0x1038,
                fog_strength: 0x118c,
                color: 0,
            },
            probe: ProbeOffsets {
                color: 0x898,
                brightness: 0x89c,
                start_disabled: 0x910,
                enabled: 0x951,
            },
        }
    }

    fn fill_missing(&mut self, fallback: &Self) {
        let merge = |value: &mut i32, fallback: i32| {
            if *value <= 0 {
                *value = fallback;
            }
        };
        merge(&mut self.sky.tint, fallback.sky.tint);
        merge(&mut self.sky.tint_lighting, fallback.sky.tint_lighting);
        merge(&mut self.sky.brightness, fallback.sky.brightness);
        merge(&mut self.sky.start_disabled, fallback.sky.start_disabled);
        merge(&mut self.sky.enabled, fallback.sky.enabled);
        merge(&mut self.sky.sky_material, fallback.sky.sky_material);
        merge(
            &mut self.sky.sky_material_lighting,
            fallback.sky.sky_material_lighting,
        );

        merge(&mut self.global_light.angles, fallback.global_light.angles);
        merge(
            &mut self.global_light.light_color,
            fallback.global_light.light_color,
        );
        merge(
            &mut self.global_light.ambient1,
            fallback.global_light.ambient1,
        );
        merge(
            &mut self.global_light.ambient2,
            fallback.global_light.ambient2,
        );
        merge(
            &mut self.global_light.ambient3,
            fallback.global_light.ambient3,
        );
        merge(
            &mut self.global_light.ambient_scale1,
            fallback.global_light.ambient_scale1,
        );
        merge(
            &mut self.global_light.ambient_scale2,
            fallback.global_light.ambient_scale2,
        );
        merge(
            &mut self.global_light.ground_scale,
            fallback.global_light.ground_scale,
        );
        merge(
            &mut self.global_light.light_scale,
            fallback.global_light.light_scale,
        );
        merge(
            &mut self.global_light.cloud_scale,
            fallback.global_light.cloud_scale,
        );
        merge(
            &mut self.global_light.cloud1_speed,
            fallback.global_light.cloud1_speed,
        );
        merge(
            &mut self.global_light.cloud2_speed,
            fallback.global_light.cloud2_speed,
        );

        merge(&mut self.fog.color, fallback.fog.color);
        merge(&mut self.fog.strength, fallback.fog.strength);
        merge(&mut self.fog.start_disabled, fallback.fog.start_disabled);
        merge(&mut self.fog.enabled, fallback.fog.enabled);
        merge(&mut self.fog.start_distance, fallback.fog.start_distance);
        merge(&mut self.fog.end_distance, fallback.fog.end_distance);
        merge(
            &mut self.fog.height_fog_enabled,
            fallback.fog.height_fog_enabled,
        );
        merge(&mut self.fog.start_height, fallback.fog.start_height);
        merge(&mut self.fog.end_height, fallback.fog.end_height);
        merge(&mut self.fog.max_opacity, fallback.fog.max_opacity);
        merge(&mut self.fog.falloff, fallback.fog.falloff);
        merge(
            &mut self.fog.vertical_exponent,
            fallback.fog.vertical_exponent,
        );
        merge(&mut self.fog.fade_time, fallback.fog.fade_time);

        merge(
            &mut self.cubemap_fog.start_distance,
            fallback.cubemap_fog.start_distance,
        );
        merge(
            &mut self.cubemap_fog.end_distance,
            fallback.cubemap_fog.end_distance,
        );
        merge(&mut self.cubemap_fog.falloff, fallback.cubemap_fog.falloff);
        merge(
            &mut self.cubemap_fog.height_fog_enabled,
            fallback.cubemap_fog.height_fog_enabled,
        );
        merge(
            &mut self.cubemap_fog.height_end,
            fallback.cubemap_fog.height_end,
        );
        merge(
            &mut self.cubemap_fog.height_exponent,
            fallback.cubemap_fog.height_exponent,
        );
        merge(
            &mut self.cubemap_fog.lod_bias,
            fallback.cubemap_fog.lod_bias,
        );
        merge(&mut self.cubemap_fog.active, fallback.cubemap_fog.active);
        merge(
            &mut self.cubemap_fog.max_opacity,
            fallback.cubemap_fog.max_opacity,
        );

        merge(&mut self.barn_light.enabled, fallback.barn_light.enabled);
        merge(
            &mut self.barn_light.brightness,
            fallback.barn_light.brightness,
        );
        merge(
            &mut self.barn_light.brightness_scale,
            fallback.barn_light.brightness_scale,
        );
        merge(
            &mut self.barn_light.direct_light,
            fallback.barn_light.direct_light,
        );
        merge(
            &mut self.barn_light.fog_strength,
            fallback.barn_light.fog_strength,
        );
        merge(&mut self.barn_light.color, fallback.barn_light.color);

        merge(&mut self.probe.color, fallback.probe.color);
        merge(&mut self.probe.brightness, fallback.probe.brightness);
        merge(
            &mut self.probe.start_disabled,
            fallback.probe.start_disabled,
        );
        merge(&mut self.probe.enabled, fallback.probe.enabled);
    }

    fn from_scope(scope: &ModuleScope) -> Self {
        let sky = |name: &str| scope.offset("C_EnvSky", name).unwrap_or(0);
        // `C_GlobalLight` embeds `CGlobalLightBase`; the schema only lists the
        // base fields under `CGlobalLightBase`, so a field the game repeats on
        // the entity itself is already absolute; everything else has to be
        // shifted by the embedded base offset. Derive that offset from the
        // entity's first own field (`m_WindClothForceHandle`) minus the base
        // size instead of trusting a build-specific constant.
        let base = scope
            .offset("C_GlobalLight", "m_WindClothForceHandle")
            .filter(|offset| *offset > GLOBAL_LIGHT_BASE_SIZE)
            .map(|offset| offset - GLOBAL_LIGHT_BASE_SIZE)
            .unwrap_or(GLOBAL_LIGHT_BASE_OFFSET);
        let light = |name: &str| {
            if let Some(absolute) = scope
                .offset("C_LightEnvironmentEntity", name)
                .or_else(|| scope.offset("C_GlobalLight", name))
                .or_else(|| scope.offset("CEnvGlobalLight", name))
            {
                return absolute;
            }
            scope
                .offset("CGlobalLightBase", name)
                .filter(|offset| *offset > 0)
                .map(|offset| offset + base)
                .unwrap_or(0)
        };
        let fog = |name: &str| scope.offset("C_GradientFog", name).unwrap_or(0);
        let cubemap_fog = |name: &str| scope.offset("C_EnvCubemapFog", name).unwrap_or(0);
        let probe = |name: &str| {
            scope
                .offset("C_EnvCombinedLightProbeVolume", name)
                .unwrap_or(0)
        };
        let barn = |name: &str| scope.offset("C_BarnLight", name).unwrap_or(0);

        Self {
            sky: SkyOffsets {
                tint: sky("m_vTintColor"),
                tint_lighting: sky("m_vTintColorLightingOnly"),
                brightness: sky("m_flBrightnessScale"),
                start_disabled: sky("m_bStartDisabled"),
                enabled: sky("m_bEnabled"),
                sky_material: sky("m_hSkyMaterial"),
                sky_material_lighting: sky("m_hSkyMaterialLightingOnly"),
            },
            global_light: GlobalLightOffsets {
                angles: light("m_SpotLightAngles"),
                light_color: light("m_LightColor"),
                ambient1: light("m_AmbientColor1"),
                ambient2: light("m_AmbientColor2"),
                ambient3: light("m_AmbientColor3"),
                ambient_scale1: light("m_flAmbientScale1"),
                ambient_scale2: light("m_flAmbientScale2"),
                ground_scale: light("m_flGroundScale"),
                light_scale: light("m_flLightScale"),
                cloud_scale: light("m_flCloudScale"),
                cloud1_speed: light("m_flCloud1Speed"),
                cloud2_speed: light("m_flCloud2Speed"),
            },
            fog: FogOffsets {
                color: fog("m_fogColor"),
                strength: fog("m_flFogStrength"),
                start_disabled: fog("m_bStartDisabled"),
                enabled: fog("m_bIsEnabled"),
                start_distance: fog("m_flFogStartDistance"),
                end_distance: fog("m_flFogEndDistance"),
                height_fog_enabled: fog("m_bHeightFogEnabled"),
                start_height: fog("m_flFogStartHeight"),
                end_height: fog("m_flFogEndHeight"),
                max_opacity: fog("m_flFogMaxOpacity"),
                falloff: fog("m_flFogFalloffExponent"),
                vertical_exponent: fog("m_flFogVerticalExponent"),
                fade_time: fog("m_flFadeTime"),
            },
            cubemap_fog: CubemapFogOffsets {
                start_distance: cubemap_fog("m_flStartDistance"),
                end_distance: cubemap_fog("m_flEndDistance"),
                falloff: cubemap_fog("m_flFogFalloffExponent"),
                height_fog_enabled: cubemap_fog("m_bHeightFogEnabled"),
                height_end: cubemap_fog("m_flFogHeightEnd"),
                height_exponent: cubemap_fog("m_flFogHeightExponent"),
                lod_bias: cubemap_fog("m_flLODBias"),
                active: cubemap_fog("m_bActive"),
                max_opacity: cubemap_fog("m_flFogMaxOpacity"),
            },
            barn_light: BarnLightOffsets {
                enabled: barn("m_bEnabled"),
                brightness: barn("m_flBrightness"),
                brightness_scale: barn("m_flBrightnessScale"),
                direct_light: barn("m_nDirectLight"),
                fog_strength: barn("m_flFogStrength"),
                color: barn("m_Color"),
            },
            probe: ProbeOffsets {
                color: probe("m_Entity_Color"),
                brightness: probe("m_Entity_flBrightness"),
                start_disabled: probe("m_Entity_bStartDisabled"),
                enabled: probe("m_Entity_bEnabled"),
            },
        }
    }
}

/// Resolves the day/night entity fields from the live schema, keeping the
/// known-build layout for any field the schema does not expose.
pub fn resolve_lighting_offsets() -> LightingOffsets {
    let mut offsets = live_lighting_offsets().unwrap_or_default();
    offsets.fill_missing(&LightingOffsets::fallback());
    offsets
}

fn live_lighting_offsets() -> Option<LightingOffsets> {
    let module = platform::find_module(SCHEMA_MODULE)?;
    let schema_system = match pattern::resolve(&module, &SCHEMA_SYSTEM) {
        Ok(Resolved::Address(address)) if address != 0 => address,
        _ => return None,
    };

    let schema = Schema::new(&Reader::new(), schema_system)?;
    let client = schema.library(CLIENT_MODULE)?;
    Some(LightingOffsets::from_scope(client))
}

/// Resolves the world lighting offsets from the live schema, falling back to a
/// known client layout when `libschemasystem.so` cannot be inspected.
pub fn resolve_world_offsets() -> Option<WorldOffsets> {
    let module = platform::find_module(SCHEMA_MODULE)?;
    let schema_system = match pattern::resolve(&module, &SCHEMA_SYSTEM) {
        Ok(Resolved::Address(address)) if address != 0 => address,
        _ => return None,
    };

    let schema = Schema::new(&Reader::new(), schema_system)?;
    let client = schema.library(CLIENT_MODULE)?;
    let materials = schema.library(MATERIALS_MODULE);
    let mut offsets = WorldOffsets::from_scope(client, materials);
    offsets.fill_missing(&WorldOffsets::fallback());
    offsets.is_ready().then_some(offsets)
}

/// Built-in world lighting offsets used when the live schema is unavailable.
pub fn fallback_world_offsets() -> WorldOffsets {
    WorldOffsets::fallback()
}

/// Field tables of every lighting-related class in the live client schema,
/// with the fields sorted by offset.
///
/// The in-game world dump uses these to turn raw entity bytes into named
/// values. Returns an empty list when the schema module cannot be inspected.
pub fn lighting_classes() -> Vec<(String, Vec<(String, i32)>)> {
    let Some(module) = platform::find_module(SCHEMA_MODULE) else {
        return Vec::new();
    };
    let schema_system = match pattern::resolve(&module, &SCHEMA_SYSTEM) {
        Ok(Resolved::Address(address)) if address != 0 => address,
        _ => return Vec::new(),
    };

    let reader = Reader::new();
    let Some(schema) = Schema::new(&reader, schema_system) else {
        return Vec::new();
    };
    let Some(client) = schema.library(CLIENT_MODULE) else {
        return Vec::new();
    };

    let mut classes: Vec<(String, Vec<(String, i32)>)> = client
        .classes
        .iter()
        .filter(|(name, _)| is_lighting_class_name(name))
        .map(|(name, class)| {
            let mut fields: Vec<(String, i32)> = class
                .fields
                .iter()
                .map(|(field, offset)| (field.clone(), *offset))
                .collect();
            fields.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
            (name.clone(), fields)
        })
        .collect();
    classes.sort_by(|a, b| a.0.cmp(&b.0));
    classes
}

/// Class-name shape the world dump treats as lighting-related. Mirrors
/// `game::dump::is_lighting_class`, kept here so the schema module does not
/// depend on the game module.
fn is_lighting_class_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        "light",
        "sky",
        "fog",
        "probe",
        "tonemap",
        "postprocess",
        "barn",
        "cubemap",
        "sun",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

/// Resolves the physics mesh/hull field offsets from the live schema, falling
/// back to known layouts when `libvphysics2.so` is missing from the schema.
pub fn resolve_physics_offsets() -> PhysicsOffsets {
    let mut offsets = live_physics_offsets().unwrap_or_default();
    offsets.fill_missing(&PhysicsOffsets::fallback());
    offsets
}

fn live_physics_offsets() -> Option<PhysicsOffsets> {
    let module = platform::find_module(SCHEMA_MODULE)?;
    let schema_system = match pattern::resolve(&module, &SCHEMA_SYSTEM) {
        Ok(Resolved::Address(address)) if address != 0 => address,
        _ => return None,
    };

    let schema = Schema::new(&Reader::new(), schema_system)?;
    let physics = schema.library(PHYSICS_MODULE)?;
    let field = |class: &str, name: &str| physics.offset_allow_zero(class, name);
    let offsets = PhysicsOffsets {
        mesh_vertices: field("RnMesh_t", "m_Vertices")?,
        mesh_triangles: field("RnMesh_t", "m_Triangles")?,
        hull_vertices: field("RnHull_t", "m_VertexPositions")?,
        hull_edges: field("RnHull_t", "m_Edges")?,
        hull_faces: field("RnHull_t", "m_Faces")?,
    };
    offsets.is_ready().then_some(offsets)
}

/// Field tables of every punch-related client class, read from another
/// process's live schema.
///
/// `schema_system` is the resolved `SchemaSystem` address in the target
/// process (the same value [`resolve_aim_offsets`] computes in-process). Used
/// by the offset dumper so the recoil layout can be inspected without
/// injecting the cheat. Returns an empty list when the schema cannot be walked.
pub fn punch_classes_remote(
    process: std::sync::Arc<platform::Process>,
    schema_system: usize,
) -> Vec<(String, Vec<(String, i32)>)> {
    classes_remote(process, schema_system, |name| {
        name.to_ascii_lowercase().contains("punch")
    })
}

/// Field tables of every lighting-related client class in another process.
///
/// The filter also includes scene-system classes so the offset dumper can show
/// the light-data layout next to the entity fields.
pub fn lighting_classes_remote(
    process: std::sync::Arc<platform::Process>,
    schema_system: usize,
) -> Vec<(String, Vec<(String, i32)>)> {
    classes_remote(process, schema_system, |name| {
        is_lighting_class_name(name)
            || name.to_ascii_lowercase().contains("scene")
            || name.to_ascii_lowercase().contains("envsky")
    })
}

/// Every client class whose name matches `filter`, with fields sorted by
/// offset. Used by the read-only CLI tools to inspect the live schema without
/// injecting the runtime.
pub fn classes_remote(
    process: std::sync::Arc<platform::Process>,
    schema_system: usize,
    filter: impl Fn(&str) -> bool,
) -> Vec<(String, Vec<(String, i32)>)> {
    let reader = Reader::remote(process);
    let Some(schema) = Schema::new(&reader, schema_system) else {
        return Vec::new();
    };
    let Some(client) = schema.library(CLIENT_MODULE) else {
        return Vec::new();
    };

    let mut classes: Vec<(String, Vec<(String, i32)>)> = client
        .classes
        .iter()
        .filter(|(name, _)| filter(name))
        .map(|(name, class)| {
            let mut fields: Vec<(String, i32)> = class
                .fields
                .iter()
                .map(|(field, offset)| (field.clone(), *offset))
                .collect();
            fields.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
            (name.clone(), fields)
        })
        .collect();
    classes.sort_by(|a, b| a.0.cmp(&b.0));
    classes
}

/// Resolves the aimbot offsets from the live schema. Returns `None` when the
/// schema module is missing, the pattern no longer matches, or the client scope
/// cannot be found. Callers can retry and then use [`fallback_aim_offsets`].
pub fn resolve_aim_offsets() -> Option<AimOffsets> {
    let module = platform::find_module(SCHEMA_MODULE)?;
    let schema_system = match pattern::resolve(&module, &SCHEMA_SYSTEM) {
        Ok(Resolved::Address(address)) if address != 0 => address,
        _ => return None,
    };

    let schema = Schema::new(&Reader::new(), schema_system)?;
    let client = schema.library(CLIENT_MODULE)?;
    let mut offsets = AimOffsets::from_scope(client);
    offsets.fill_missing(&AimOffsets::fallback());
    offsets.is_ready().then_some(offsets)
}

/// Field offsets captured from a known CS2 build, for when the live schema is
/// unavailable. Kept separately so the runtime can retry the schema first.
pub fn fallback_aim_offsets() -> AimOffsets {
    AimOffsets::fallback()
}

/// Resolves the spectator-list fields from the live client schema.
///
/// Unlike the aim fields there is no hardcoded fallback: the offsets in this
/// repository come from a different platform build, so a stale layout would
/// read unrelated memory instead of failing cleanly.
pub fn resolve_spectator_offsets() -> Option<SpectatorOffsets> {
    let module = platform::find_module(SCHEMA_MODULE)?;
    let schema_system = match pattern::resolve(&module, &SCHEMA_SYSTEM) {
        Ok(Resolved::Address(address)) if address != 0 => address,
        _ => return None,
    };

    let schema = Schema::new(&Reader::new(), schema_system)?;
    let client = schema.library(CLIENT_MODULE)?;
    let offsets = SpectatorOffsets::from_scope(client);
    offsets.is_ready().then_some(offsets)
}

pub fn resolve_game_info_offsets() -> Option<GameInfoOffsets> {
    let module = platform::find_module(SCHEMA_MODULE)?;
    let schema_system = match pattern::resolve(&module, &SCHEMA_SYSTEM) {
        Ok(Resolved::Address(address)) if address != 0 => address,
        _ => return None,
    };

    let schema = Schema::new(&Reader::new(), schema_system)?;
    let client = schema.library(CLIENT_MODULE)?;
    let offsets = GameInfoOffsets::from_scope(client);
    offsets.is_ready().then_some(offsets)
}

/// Read-only access to schema memory. Every address is checked against the
/// process mappings before it is dereferenced, so a wrong pattern cannot fault
/// the game process.
struct Reader {
    ranges: std::sync::Arc<Vec<(usize, usize)>>,
    /// `None` reads the current process; `Some` reads another process (used by
    /// the offset dumper to walk the target's live schema).
    process: Option<std::sync::Arc<platform::Process>>,
}

impl Reader {
    fn new() -> Self {
        Self {
            ranges: platform::readable_ranges(),
            process: None,
        }
    }

    fn remote(process: std::sync::Arc<platform::Process>) -> Self {
        let ranges = std::sync::Arc::new(process.readable_ranges());
        Self {
            ranges,
            process: Some(process),
        }
    }

    fn read<T: Copy>(&self, address: usize) -> Option<T> {
        if address == 0
            || !platform::contains_readable(&self.ranges, address, std::mem::size_of::<T>())
        {
            return None;
        }
        match &self.process {
            None => unsafe { platform::read::<T>(address) },
            Some(process) => {
                let mut value = std::mem::MaybeUninit::<T>::uninit();
                let bytes = unsafe {
                    std::slice::from_raw_parts_mut(
                        value.as_mut_ptr() as *mut u8,
                        std::mem::size_of::<T>(),
                    )
                };
                process
                    .read(address, bytes)
                    .then(|| unsafe { value.assume_init() })
            }
        }
    }

    fn pointer(&self, address: usize) -> Option<usize> {
        self.read::<usize>(address).filter(|value| *value != 0)
    }

    fn string(&self, address: usize) -> Option<String> {
        if address == 0 {
            return None;
        }

        let mut bytes = Vec::with_capacity(32);
        for index in 0..MAX_STRING {
            let current = address.checked_add(index)?;
            if !platform::contains_readable(&self.ranges, current, 1) {
                return None;
            }
            let byte = self.read::<u8>(current)?;
            if byte == 0 {
                break;
            }
            bytes.push(byte);
        }

        (!bytes.is_empty()).then(|| String::from_utf8_lossy(&bytes).into_owned())
    }
}

struct Schema {
    scopes: HashMap<String, ModuleScope>,
}

impl Schema {
    fn new(reader: &Reader, address: usize) -> Option<Self> {
        let count = reader.read::<i32>(address + 0x1F0)?;
        let data = reader.pointer(address + 0x1F8)?;
        if !(0..=MAX_SCOPES).contains(&count) {
            return None;
        }

        let mut scopes = HashMap::new();
        for index in 0..count as usize {
            let Some(scope_address) = reader.pointer(data + index * 8) else {
                continue;
            };
            let Some(scope) = ModuleScope::new(reader, scope_address) else {
                continue;
            };
            if !scope.name.is_empty() {
                scopes.insert(scope.name.clone(), scope);
            }
        }

        Some(Self { scopes })
    }

    fn library(&self, name: &str) -> Option<&ModuleScope> {
        self.scopes.get(name)
    }
}

struct ModuleScope {
    name: String,
    classes: HashMap<String, Class>,
}

impl ModuleScope {
    fn new(reader: &Reader, address: usize) -> Option<Self> {
        // The scope name is stored inline at `+0x08`, unlike class and field
        // names, which are pointers.
        let name = reader.string(address + 0x08)?;
        let mut classes = HashMap::new();

        // The scope's hash table: 256 buckets of 0x48 bytes at +0x600.
        for bucket in 0..256 {
            let mut current = reader.pointer(address + 0x600 + bucket * 0x48).unwrap_or(0);
            let mut guard = 0usize;
            while current != 0 && guard < MAX_CLASSES {
                guard += 1;
                if let Some(class) = reader
                    .pointer(current + 0x10)
                    .and_then(|data| Class::new(reader, data))
                {
                    classes.insert(class.name.clone(), class);
                }
                current = reader.pointer(current + 0x08).unwrap_or(0);
            }
        }

        // Classes that are only reachable through the scope's free list.
        let mut current = reader.pointer(address + 0x580).unwrap_or(0);
        let mut visited = HashSet::new();
        while current != 0 && visited.insert(current) && visited.len() <= MAX_CLASSES {
            if let Some(class) = reader
                .pointer(current + 0x10)
                .and_then(|data| Class::new(reader, data))
            {
                classes.insert(class.name.clone(), class);
            }
            current = reader.pointer(current).unwrap_or(0);
        }

        Some(Self { name, classes })
    }

    fn offset(&self, class: &str, field: &str) -> Option<i32> {
        self.classes.get(class)?.offset(field)
    }

    /// Like [`Self::offset`], but accepts a field that lives at offset zero.
    fn offset_allow_zero(&self, class: &str, field: &str) -> Option<i32> {
        self.classes.get(class)?.offset_allow_zero(field)
    }
}

struct Class {
    name: String,
    fields: HashMap<String, i32>,
}

impl Class {
    fn new(reader: &Reader, address: usize) -> Option<Self> {
        if address == 0 {
            return None;
        }

        let name = reader
            .pointer(address + 0x08)
            .and_then(|pointer| reader.string(pointer))
            .unwrap_or_default();
        let field_count = reader.read::<i16>(address + 0x24).unwrap_or(0);
        let mut fields = HashMap::new();

        if (0..=MAX_FIELDS).contains(&field_count) {
            let fields_data = reader.pointer(address + 0x30).unwrap_or(0);
            for index in 0..field_count as usize {
                let Some(entry) = fields_data.checked_add(index * 0x20) else {
                    break;
                };
                let Some(field_name) = reader
                    .pointer(entry)
                    .and_then(|pointer| reader.string(pointer))
                else {
                    continue;
                };
                let Some(offset) = reader.read::<i32>(entry + 0x10) else {
                    continue;
                };
                fields.insert(field_name, offset);
            }
        }

        Some(Self { name, fields })
    }

    fn offset(&self, field: &str) -> Option<i32> {
        self.fields.get(field).copied().filter(|offset| *offset > 0)
    }

    fn offset_allow_zero(&self, field: &str) -> Option<i32> {
        self.fields.get(field).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::{AimOffsets, PhysicsOffsets};

    #[test]
    fn world_fallback_has_every_required_field() {
        let fallback = super::WorldOffsets::fallback();
        assert!(fallback.is_ready());
        assert_eq!(fallback.camera_services, 0x1328);
        assert_eq!(fallback.active_pp_volume, 0x200);
        assert_eq!(fallback.tonemap_controller, 0xa8);
        assert!(fallback.pp_min_exposure > 0);
        assert!(fallback.pp_max_exposure > 0);
    }

    #[test]
    fn lighting_fallback_has_every_required_field() {
        let fallback = super::LightingOffsets::fallback();
        // Linux `C_EnvSky` layout.
        assert_eq!(fallback.sky.tint, 0x1034);
        assert_eq!(fallback.sky.tint_lighting, 0x1038);
        assert_eq!(fallback.sky.brightness, 0x103c);
        assert_eq!(fallback.sky.start_disabled, 0x1030);
        assert_eq!(fallback.sky.enabled, 0x1054);
        // `C_GlobalLight` embeds `CGlobalLightBase` right after `C_BaseEntity`:
        // the base is 0x4C0 bytes and `m_WindClothForceHandle` follows it at
        // +0xC40, so the base starts at 0x780.
        assert_eq!(super::GLOBAL_LIGHT_BASE_OFFSET, 0x780);
        assert_eq!(
            fallback.global_light.light_color,
            super::GLOBAL_LIGHT_BASE_OFFSET + 0x6c
        );
        assert_eq!(
            fallback.global_light.light_scale,
            super::GLOBAL_LIGHT_BASE_OFFSET + 0xbc
        );
        assert_eq!(
            fallback.global_light.angles,
            super::GLOBAL_LIGHT_BASE_OFFSET + 0x20
        );
        assert_eq!(fallback.fog.color, 0x7ac);
        assert_eq!(fallback.fog.end_distance, 0x78c);
        assert_eq!(fallback.fog.max_opacity, 0x7a0);
        assert_eq!(fallback.cubemap_fog.end_distance, 0x77c);
        assert_eq!(fallback.cubemap_fog.max_opacity, 0x7a4);
        assert_eq!(fallback.barn_light.brightness, 0x1030);
        assert_eq!(fallback.barn_light.direct_light, 0x1038);
        assert_eq!(fallback.barn_light.fog_strength, 0x118c);
        assert_eq!(fallback.probe.color, 0x898);
        assert_eq!(fallback.probe.brightness, 0x89c);
    }

    #[test]
    fn lighting_fill_missing_keeps_live_values() {
        let fallback = super::LightingOffsets::fallback();
        let mut offsets = super::LightingOffsets {
            sky: super::SkyOffsets {
                tint: 0x2222,
                ..super::SkyOffsets::default()
            },
            ..super::LightingOffsets::default()
        };
        offsets.fill_missing(&fallback);

        assert_eq!(offsets.sky.tint, 0x2222);
        assert_eq!(offsets.sky.brightness, fallback.sky.brightness);
        assert_eq!(
            offsets.barn_light.brightness,
            fallback.barn_light.brightness
        );
        assert_eq!(
            offsets.global_light.light_scale,
            fallback.global_light.light_scale
        );
    }

    #[test]
    fn world_fill_missing_keeps_live_values() {
        let fallback = super::WorldOffsets::fallback();
        let mut offsets = super::WorldOffsets {
            pp_min_exposure: 0x2222,
            ..super::WorldOffsets::default()
        };
        offsets.fill_missing(&fallback);

        assert_eq!(offsets.pp_min_exposure, 0x2222);
        assert_eq!(offsets.active_pp_volume, fallback.active_pp_volume);
        assert!(offsets.is_ready());
    }

    #[test]
    fn physics_fallback_has_every_required_field() {
        let fallback = PhysicsOffsets::fallback();
        assert!(fallback.is_ready());
        assert_eq!(fallback.mesh_vertices, 0x30);
        assert_eq!(fallback.mesh_triangles, 0x48);
        assert_eq!(fallback.hull_vertices, 0x70);
        assert_eq!(fallback.hull_edges, 0xc8);
        assert_eq!(fallback.hull_faces, 0xe0);
    }

    #[test]
    fn fallback_has_every_required_field() {
        let fallback = AimOffsets::fallback();
        assert!(fallback.is_ready());
        assert!(fallback.eye_angles > 0);
        assert!(fallback.shots_fired > 0);
        assert!(fallback.aim_punch_services > 0);
        assert!(fallback.entity_spotted_state > 0);
        assert!(fallback.weapon_item_definition_index > 0);
        assert_eq!(fallback.crosshair_entity, 0x4584);
        assert_eq!(fallback.is_scoped, 0x2d30);
        assert_eq!(fallback.clip1, 0x27b8);
        assert_eq!(fallback.fov_sensitivity_adjust, 0x1424);
        assert_eq!(fallback.mouse_sensitivity, 0x1428);
    }

    #[test]
    fn fill_missing_keeps_live_values_and_fills_the_rest() {
        let fallback = AimOffsets::fallback();
        let mut offsets = AimOffsets {
            view_angles: 0x1234,
            ..AimOffsets::default()
        };
        offsets.fill_missing(&fallback);

        assert_eq!(offsets.view_angles, 0x1234);
        assert_eq!(offsets.eye_offset, fallback.eye_offset);
        assert!(offsets.is_ready());
    }

    #[test]
    fn spectator_offsets_require_observer_mode() {
        let mut offsets = super::SpectatorOffsets {
            observer_services: 0x10,
            observer_mode: 0,
            observer_target: 0x20,
            player_name: 0x30,
            steam_id: 0x40,
            ..super::SpectatorOffsets::default()
        };
        assert!(!offsets.is_ready());

        offsets.observer_mode = 0x18;
        assert!(offsets.is_ready());
    }
}
