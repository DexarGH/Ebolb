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

use crate::build::CLIENT_MODULE;
use crate::pattern::{self, PatternSpec, Resolved};
use crate::platform;

/// Module that owns the schema type system.
pub const SCHEMA_MODULE: &str = "libschemasystem.so";
/// Module whose schema scope holds the physics mesh/hull layouts.
pub const PHYSICS_MODULE: &str = "libvphysics2.so";

/// `mov rax, [rip+disp32]; lea rdx, [rip+disp32]; mov r9, r13` — the global
/// `SchemaSystem*` loader.
const SCHEMA_SYSTEM: PatternSpec = PatternSpec::new("48 8B 05 ? ? ? ? 48 8D 15 ? ? ? ? 4C 89 E9")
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
            model_state: 0x140,
            skeleton_instance: 0x80,
            aim_punch_services: 0x1520,
            entity_spotted_state: 0x2d18,
            spotted: 0x8,
            spotted_mask: 0xc,
            aim_punch_cache: 0x88,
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
            model_state: field("CSkeletonInstance", "m_modelState"),
            skeleton_instance: field("CBodyComponentSkeletonInstance", "m_skeletonInstance"),
            aim_punch_services: field("C_CSPlayerPawn", "m_pAimPunchServices"),
            entity_spotted_state: field("C_CSPlayerPawn", "m_entitySpottedState"),
            spotted: field("EntitySpottedState_t", "m_bSpotted"),
            spotted_mask: field("EntitySpottedState_t", "m_bSpottedByMask"),
            aim_punch_cache,
            weapon_attribute_manager: field("C_EconEntity", "m_AttributeManager"),
            weapon_item: field("C_AttributeContainer", "m_Item"),
            weapon_item_definition_index: field("C_EconItemView", "m_iItemDefinitionIndex"),
            crosshair_entity: field("C_CSPlayerPawn", "m_iIDEntIndex"),
            is_scoped: field("C_CSPlayerPawn", "m_bIsScoped"),
            clip1: field("C_BasePlayerWeapon", "m_iClip1"),
            fov_sensitivity_adjust: field("C_BasePlayerPawn", "m_flFOVSensitivityAdjust"),
            mouse_sensitivity: field("C_BasePlayerPawn", "m_flMouseSensitivity"),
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

/// Read-only access to schema memory. Every address is checked against the
/// process mappings before it is dereferenced, so a wrong pattern cannot fault
/// the game process.
struct Reader {
    ranges: Vec<(usize, usize)>,
}

impl Reader {
    fn new() -> Self {
        Self {
            ranges: platform::readable_ranges(),
        }
    }

    fn read<T: Copy>(&self, address: usize) -> Option<T> {
        if address == 0
            || !platform::contains_readable(&self.ranges, address, std::mem::size_of::<T>())
        {
            return None;
        }
        unsafe { platform::read::<T>(address) }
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
            let byte = unsafe { platform::read::<u8>(current)? };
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
}
