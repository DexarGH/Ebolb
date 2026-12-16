//! Every byte-signature and hardcoded layout value the project resolves.
//!
//! `ebolb-diag` and `ebolb-dumper` used to know only about
//! [`super::SPECS`] (client signatures) and [`super::imgui::SPECS`]
//! (`libscenesystem.so`). The runtime also resolves patterns from
//! `libpanorama.so`, `libschemasystem.so`, the physics world and the input
//! module, plus a set of schema/layout fallbacks. This module is the single
//! registry for all of them so a game update can be triaged in one run:
//!
//! * [`entries`] lists every signature with the module it belongs to;
//! * [`ModuleId`] tells the tools which loaded library to scan;
//! * [`fallback_offsets`] lists the hardcoded values that still have to be
//!   updated by hand when the schema fallback moves.

use super::{imgui, is_optional, patterns, schema, SPECS};
use crate::core::pattern::PatternSpec;
use crate::ui::panorama::patterns as panorama;
use crate::world::map::read as map_read;

/// The loaded module a signature is resolved against.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ModuleId {
    Client,
    Scenesystem,
    Panorama,
    SchemaSystem,
    Particles,
}

impl ModuleId {
    pub const ALL: [ModuleId; 5] = [
        ModuleId::Client,
        ModuleId::Scenesystem,
        ModuleId::Panorama,
        ModuleId::SchemaSystem,
        ModuleId::Particles,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            ModuleId::Client => "libclient.so",
            ModuleId::Scenesystem => "libscenesystem.so",
            ModuleId::Panorama => "libpanorama.so",
            ModuleId::SchemaSystem => "libschemasystem.so",
            ModuleId::Particles => "libparticles.so",
        }
    }

    /// Parses a module file name back into an id (used by `--module`).
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|module| module.name() == name)
    }
}

/// One signature in the project.
#[derive(Clone, Copy, Debug)]
pub struct CatalogEntry {
    pub name: &'static str,
    pub module: ModuleId,
    pub spec: PatternSpec,
    /// The runtime needs this signature for a core feature. Optional entries
    /// are reported by the tools but do not fail the strict exit code.
    pub required: bool,
}

impl CatalogEntry {
    pub fn as_spec_entry(&self) -> super::SpecEntry {
        super::SpecEntry {
            name: self.name,
            spec: self.spec,
        }
    }
}

/// A hardcoded value that is not derived from a signature.
#[derive(Clone, Copy, Debug)]
pub struct FallbackOffset {
    pub group: &'static str,
    pub name: &'static str,
    pub value: i64,
}

/// Builds the full signature catalog.
///
/// This allocates, but it is only used by the CLI tools and diagnostics, never
/// on a per-frame path.
pub fn entries() -> Vec<CatalogEntry> {
    let mut entries = Vec::new();

    for entry in SPECS {
        entries.push(CatalogEntry {
            name: entry.name,
            module: ModuleId::Client,
            spec: entry.spec,
            required: !is_optional(entry.name),
        });
    }

    for entry in imgui::SPECS {
        entries.push(CatalogEntry {
            name: entry.name,
            module: ModuleId::Scenesystem,
            spec: entry.spec,
            required: false,
        });
    }

    entries.push(CatalogEntry {
        name: "scene_draw_array",
        module: ModuleId::Scenesystem,
        spec: patterns::SCENE_DRAW_ARRAY,
        required: false,
    });

    entries.push(CatalogEntry {
        name: "particle_render_call",
        module: ModuleId::Particles,
        spec: patterns::PARTICLE_RENDER_CALL,
        required: false,
    });

    for &(name, spec) in panorama::CLIENT_SPECS {
        entries.push(CatalogEntry {
            name,
            module: ModuleId::Client,
            spec,
            required: false,
        });
    }

    for &(name, spec) in panorama::PANORAMA_SPECS {
        entries.push(CatalogEntry {
            name,
            module: ModuleId::Panorama,
            spec,
            required: false,
        });
    }

    for &(name, spec) in INPUT_SPECS {
        entries.push(CatalogEntry {
            name,
            module: ModuleId::Client,
            spec,
            required: false,
        });
    }

    entries.push(CatalogEntry {
        name: "vphys_world",
        module: ModuleId::Client,
        spec: map_read::VPHYS_WORLD,
        required: false,
    });

    entries.push(CatalogEntry {
        name: "schema_system",
        module: ModuleId::SchemaSystem,
        spec: schema::SCHEMA_SYSTEM,
        required: false,
    });

    entries
}

/// Entries for one module, in catalog order.
pub fn entries_for(module: ModuleId) -> Vec<CatalogEntry> {
    entries()
        .into_iter()
        .filter(|entry| entry.module == module)
        .collect()
}

/// `CCSGOInput` / `CreateMove` signatures used by the triggerbot and bhop.
const INPUT_SPECS: &[(&str, PatternSpec)] = &[
    ("ccsgo_input_create_move", patterns::CCSGO_INPUT_CREATE_MOVE),
    ("get_current_sequence", patterns::GET_CURRENT_SEQUENCE),
    ("get_cuser_cmd", patterns::GET_CUSER_CMD),
];

/// Hardcoded schema/layout values that move with a game update.
///
/// The live schema is preferred at runtime; these are the fallbacks that have
/// to be re-dumped when `libschemasystem.so` is unavailable. They are printed
/// by `ebolb-diag --list` so a stale fallback is easy to spot.
pub fn fallback_offsets() -> Vec<FallbackOffset> {
    let mut offsets = Vec::new();
    let mut push = |group: &'static str, name: &'static str, value: i64| {
        offsets.push(FallbackOffset { group, name, value });
    };

    push(
        "globals",
        "GlobalVars::curtime",
        super::GLOBAL_VARS_CURTIME as i64,
    );
    push(
        "globals",
        "GlobalVars::map_name",
        super::GLOBAL_VARS_MAP_NAME as i64,
    );
    push(
        "globals",
        "CEntityIdentity::size",
        super::ENTITY_IDENTITY_SIZE as i64,
    );
    push(
        "globals",
        "CEntityIdentity::entity",
        super::IDENTITY_ENTITY as i64,
    );
    push(
        "globals",
        "CEntityIdentity::handle",
        super::IDENTITY_HANDLE as i64,
    );
    push(
        "input",
        "CCSGOInput::m_angViewAngles",
        super::input::VIEW_ANGLES as i64,
    );

    let aim = schema::fallback_aim_offsets();
    for (name, value) in [
        ("v_angle", aim.view_angles),
        ("m_angEyeAngles", aim.eye_angles),
        ("m_vecViewOffset", aim.eye_offset),
        ("m_iShotsFired", aim.shots_fired),
        ("m_flFlashDuration", aim.flash_duration),
        ("m_pGameSceneNode", aim.game_scene_node),
        ("m_vecVelocity", aim.velocity),
        ("m_modelState", aim.model_state),
        ("m_skeletonInstance", aim.skeleton_instance),
        ("m_pAimPunchServices", aim.aim_punch_services),
        ("m_entitySpottedState", aim.entity_spotted_state),
        ("m_bSpotted", aim.spotted),
        ("m_bSpottedByMask", aim.spotted_mask),
        ("aim_punch_cache", aim.aim_punch_cache),
        ("m_AttributeManager", aim.weapon_attribute_manager),
        ("m_Item", aim.weapon_item),
        ("m_iItemDefinitionIndex", aim.weapon_item_definition_index),
        ("m_iIDEntIndex", aim.crosshair_entity),
        ("m_bIsScoped", aim.is_scoped),
        ("m_iClip1", aim.clip1),
        ("m_flFOVSensitivityAdjust", aim.fov_sensitivity_adjust),
        ("m_flMouseSensitivity", aim.mouse_sensitivity),
    ] {
        push("aim", name, value as i64);
    }

    let world = schema::fallback_world_offsets();
    for (name, value) in [
        ("m_pCameraServices", world.camera_services),
        ("m_hActivePostProcessingVolume", world.active_pp_volume),
        ("m_hTonemapController", world.tonemap_controller),
        ("m_flMinExposure", world.pp_min_exposure),
        ("m_flMaxExposure", world.pp_max_exposure),
        ("m_flExposureCompensation", world.pp_compensation),
        ("m_flExposureFadeSpeedUp", world.pp_fade_up),
        ("m_flExposureFadeSpeedDown", world.pp_fade_down),
        ("m_flTonemapEVSmoothingRange", world.pp_smoothing),
        ("m_bExposureControl", world.pp_exposure_control),
        ("tm m_flAutoExposureMin", world.tm_min_exposure),
        ("tm m_flAutoExposureMax", world.tm_max_exposure),
        ("tm m_flExposureAdaptationSpeedUp", world.tm_adapt_up),
        ("tm m_flExposureAdaptationSpeedDown", world.tm_adapt_down),
        ("tm m_flTonemapEVSmoothingRange", world.tm_smoothing),
    ] {
        push("world", name, value as i64);
    }

    let physics = schema::PhysicsOffsets::fallback();
    for (name, value) in [
        ("RnMesh_t::m_Vertices", physics.mesh_vertices),
        ("RnMesh_t::m_Triangles", physics.mesh_triangles),
        ("RnHull_t::m_VertexPositions", physics.hull_vertices),
        ("RnHull_t::m_Edges", physics.hull_edges),
        ("RnHull_t::m_Faces", physics.hull_faces),
    ] {
        push("physics", name, value as i64);
    }

    let lighting = schema::LightingOffsets::fallback();
    for (name, value) in [
        ("C_EnvSky::m_vTintColor", lighting.sky.tint),
        (
            "C_EnvSky::m_vTintColorLightingOnly",
            lighting.sky.tint_lighting,
        ),
        ("C_EnvSky::m_flBrightnessScale", lighting.sky.brightness),
        ("C_EnvSky::m_bStartDisabled", lighting.sky.start_disabled),
        ("C_EnvSky::m_bEnabled", lighting.sky.enabled),
        (
            "C_GlobalLight::m_SpotLightAngles",
            lighting.global_light.angles,
        ),
        (
            "C_GlobalLight::m_LightColor",
            lighting.global_light.light_color,
        ),
        (
            "C_GlobalLight::m_AmbientColor1",
            lighting.global_light.ambient1,
        ),
        (
            "C_GlobalLight::m_AmbientColor2",
            lighting.global_light.ambient2,
        ),
        (
            "C_GlobalLight::m_AmbientColor3",
            lighting.global_light.ambient3,
        ),
        (
            "C_GlobalLight::m_flAmbientScale1",
            lighting.global_light.ambient_scale1,
        ),
        (
            "C_GlobalLight::m_flAmbientScale2",
            lighting.global_light.ambient_scale2,
        ),
        (
            "C_GlobalLight::m_flGroundScale",
            lighting.global_light.ground_scale,
        ),
        (
            "C_GlobalLight::m_flLightScale",
            lighting.global_light.light_scale,
        ),
        (
            "C_GlobalLight::m_flCloudScale",
            lighting.global_light.cloud_scale,
        ),
        (
            "C_GlobalLight::m_flCloud1Speed",
            lighting.global_light.cloud1_speed,
        ),
        (
            "C_GlobalLight::m_flCloud2Speed",
            lighting.global_light.cloud2_speed,
        ),
        ("C_GradientFog::m_fogColor", lighting.fog.color),
        ("C_GradientFog::m_flFogStrength", lighting.fog.strength),
        (
            "C_GradientFog::m_bStartDisabled",
            lighting.fog.start_disabled,
        ),
        ("C_GradientFog::m_bIsEnabled", lighting.fog.enabled),
        (
            "C_GradientFog::m_flFogStartDistance",
            lighting.fog.start_distance,
        ),
        (
            "C_GradientFog::m_flFogEndDistance",
            lighting.fog.end_distance,
        ),
        (
            "C_GradientFog::m_bHeightFogEnabled",
            lighting.fog.height_fog_enabled,
        ),
        (
            "C_GradientFog::m_flFogStartHeight",
            lighting.fog.start_height,
        ),
        ("C_GradientFog::m_flFogEndHeight", lighting.fog.end_height),
        ("C_GradientFog::m_flFogMaxOpacity", lighting.fog.max_opacity),
        (
            "C_GradientFog::m_flFogFalloffExponent",
            lighting.fog.falloff,
        ),
        (
            "C_GradientFog::m_flFogVerticalExponent",
            lighting.fog.vertical_exponent,
        ),
        ("C_GradientFog::m_flFadeTime", lighting.fog.fade_time),
        (
            "C_EnvCubemapFog::m_flStartDistance",
            lighting.cubemap_fog.start_distance,
        ),
        (
            "C_EnvCubemapFog::m_flEndDistance",
            lighting.cubemap_fog.end_distance,
        ),
        (
            "C_EnvCubemapFog::m_flFogFalloffExponent",
            lighting.cubemap_fog.falloff,
        ),
        (
            "C_EnvCubemapFog::m_bHeightFogEnabled",
            lighting.cubemap_fog.height_fog_enabled,
        ),
        (
            "C_EnvCubemapFog::m_flFogHeightEnd",
            lighting.cubemap_fog.height_end,
        ),
        (
            "C_EnvCubemapFog::m_flFogHeightExponent",
            lighting.cubemap_fog.height_exponent,
        ),
        (
            "C_EnvCubemapFog::m_flLODBias",
            lighting.cubemap_fog.lod_bias,
        ),
        ("C_EnvCubemapFog::m_bActive", lighting.cubemap_fog.active),
        (
            "C_EnvCubemapFog::m_flFogMaxOpacity",
            lighting.cubemap_fog.max_opacity,
        ),
        ("C_BarnLight::m_bEnabled", lighting.barn_light.enabled),
        (
            "C_BarnLight::m_flBrightness",
            lighting.barn_light.brightness,
        ),
        (
            "C_BarnLight::m_flBrightnessScale",
            lighting.barn_light.brightness_scale,
        ),
        (
            "C_BarnLight::m_nDirectLight",
            lighting.barn_light.direct_light,
        ),
        (
            "C_BarnLight::m_flFogStrength",
            lighting.barn_light.fog_strength,
        ),
        (
            "C_EnvCombinedLightProbeVolume::m_Entity_Color",
            lighting.probe.color,
        ),
        (
            "C_EnvCombinedLightProbeVolume::m_Entity_flBrightness",
            lighting.probe.brightness,
        ),
        (
            "C_EnvCombinedLightProbeVolume::m_Entity_bStartDisabled",
            lighting.probe.start_disabled,
        ),
        (
            "C_EnvCombinedLightProbeVolume::m_Entity_bEnabled",
            lighting.probe.enabled,
        ),
    ] {
        push("lighting", name, value as i64);
    }

    offsets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalog_entry_has_a_valid_pattern() {
        for entry in entries() {
            assert!(
                crate::core::pattern::Pattern::parse(entry.spec.text).is_ok(),
                "invalid pattern for {}",
                entry.name
            );
        }
    }

    #[test]
    fn every_module_has_entries() {
        for module in ModuleId::ALL {
            assert!(
                !entries_for(module).is_empty(),
                "no catalog entries for {}",
                module.name()
            );
        }
    }

    #[test]
    fn fallback_offsets_are_non_empty_and_positive() {
        let offsets = fallback_offsets();
        assert!(offsets.len() > 50);
        for offset in &offsets {
            assert!(
                offset.value >= 0,
                "{}::{} = {}",
                offset.group,
                offset.name,
                offset.value
            );
        }
    }
}
