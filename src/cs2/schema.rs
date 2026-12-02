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
    /// `CCSPlayer_AimPunchServices` cache vector (derived from the schema).
    pub aim_punch_cache: i32,
    /// `C_EconEntity::m_AttributeManager`.
    pub weapon_attribute_manager: i32,
    /// `C_AttributeContainer::m_Item`.
    pub weapon_item: i32,
    /// `C_EconItemView::m_iItemDefinitionIndex`.
    pub weapon_item_definition_index: i32,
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
            aim_punch_cache: 0x88,
            weapon_attribute_manager: 0x1218,
            weapon_item: 0x50,
            weapon_item_definition_index: 0x10c2,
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
            aim_punch_cache,
            weapon_attribute_manager: field("C_EconEntity", "m_AttributeManager"),
            weapon_item: field("C_AttributeContainer", "m_Item"),
            weapon_item_definition_index: field("C_EconItemView", "m_iItemDefinitionIndex"),
        }
    }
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
}

#[cfg(test)]
mod tests {
    use super::AimOffsets;

    #[test]
    fn fallback_has_every_required_field() {
        let fallback = AimOffsets::fallback();
        assert!(fallback.is_ready());
        assert!(fallback.eye_angles > 0);
        assert!(fallback.shots_fired > 0);
        assert!(fallback.aim_punch_services > 0);
        assert!(fallback.entity_spotted_state > 0);
        assert!(fallback.weapon_item_definition_index > 0);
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
