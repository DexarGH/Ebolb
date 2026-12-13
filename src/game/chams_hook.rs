use std::collections::HashMap;
use std::ffi::{c_char, c_void, CString};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::config::ChamsStyle;
use crate::core::pattern::{self, Resolved};
use crate::core::{logging, platform};
use crate::cs2::{self, patterns, Offsets};

const MESH_STRIDE: usize = 0x70;
const MESH_SCENE_ANIMATABLE: usize = 0x18;
const MESH_MATERIAL: usize = 0x20;
const MESH_MATERIAL2: usize = 0x28;
const MESH_COLOR: usize = 0x50;
const SCENE_OWNERS: [usize; 2] = [0xB8, 0xC0];
const SCENE_FLAGS: usize = 0x78;
const SCENE_FLAG_PVS: u32 = 1 << 3;
const PVS_TYPE_NAME: &str = "CEnginePVSManager";
const PVS_SET_STATE_SLOT: usize = 6;
const PVS_ENABLED_OFFSET: usize = 0x2C;
const ENGINE_PVS_MANAGER: usize = 0xA90200;
const ANIMATABLE_TYPE_NAME: &str = "CAnimatableSceneObjectDesc";
const ANIMATABLE_RENDER_SLOT: usize = 1;
/// `GeneratePrimitives` produces the primitive list the engine later draws;
/// hooking it lets both passes share one sorted buffer instead of interleaving
/// per part like `DrawArray` does.
const GENERATE_PRIMITIVES_SLOT: usize = 4;
const ENTITY_OWNER: usize = 0x698;
const ENTITY_READ_SPAN: usize = 0x1800;
const UTIL_VECTOR_SIZE: usize = 0x00;
const UTIL_VECTOR_MEMORY: usize = 0x08;
const UTIL_VECTOR_MIN_LEN: usize = 0x10;
const ENTITY_IDENTITY: usize = 0x10;
const MAX_MESHES: i32 = 4096;
/// The SceneSystem sorts primitives by material pointer, so the visible
/// material must sort *after* the hidden one. Retry allocations until it does.
const MATERIAL_ORDER_ATTEMPTS: usize = 16;
const VTABLE_TYPE_NAME: &str = "CAggregateSceneObjectDesc";
const MATERIAL_SYSTEM_INTERFACE: &[u8] = b"VMaterialSystem2_001\0";
const KV3_UNK0: u64 = 0x4698_06E9_7412_167C;
const KV3_UNK1: u64 = 0xE737_90B5_3EE6_F2AF;

const FLAT_VISIBLE: &str = r#"<!-- kv3 encoding:text:version{e21c7f3c-8a33-41c5-9977-a76d3a32aa0d} format:generic:version{7412167c-06e9-4698-aff2-e63eb59037e7} -->
{
    shader = "csgo_unlitgeneric.vfx"
    F_PAINT_VERTEX_COLORS = 1
    F_TRANSLUCENT = 1
    F_RENDER_BACKFACES = 1
    F_BLEND_MODE = 1
    g_vColorTint = [1, 1, 1, 1]
    g_tColor = resource:"materials/default/default_mask_tga_fde710a5.vtex"
    g_tNormal = resource:"materials/default/default_mask_tga_fde710a5.vtex"
}"#;

const FLAT_HIDDEN: &str = r#"<!-- kv3 encoding:text:version{e21c7f3c-8a33-41c5-9977-a76d3a32aa0d} format:generic:version{7412167c-06e9-4698-aff2-e63eb59037e7} -->
 {
    shader = "csgo_unlitgeneric.vfx"
    F_PAINT_VERTEX_COLORS = 1
    F_TRANSLUCENT = 1
    F_RENDER_BACKFACES = 1
    F_BLEND_MODE = 1
    F_DISABLE_Z_PREPASS = 1
    F_DISABLE_Z_WRITE = 1
    F_DISABLE_Z_BUFFERING = 1
    g_vColorTint = [1, 1, 1, 1]
    g_tColor = resource:"materials/default/default_mask_tga_fde710a5.vtex"
    g_tNormal = resource:"materials/default/default_mask_tga_b3f4ec4c.vtex"
}"#;

const METALLIC_VISIBLE: &str = r#"<!-- kv3 encoding:text:version{e21c7f3c-8a33-41c5-9977-a76d3a32aa0d} format:generic:version{7412167c-06e9-4698-aff2-e63eb59037e7} -->
 {
    shader = "csgo_complex.vfx"
    F_PAINT_VERTEX_COLORS = 1
    F_METALNESS_TEXTURE = 0
    F_ROUGHNESS_TEXTURE = 0
    F_DISABLE_Z_PREPASS = 1
    F_DISABLE_Z_WRITE = 1
    g_vColorTint = [1, 1, 1, 1]
    g_flMetalness = 1.0
    g_flRoughness = 0.18
    g_tColor = resource:"materials/default/default_mask_tga_fde710a5.vtex"
    g_tNormal = resource:"materials/default/default_normal_tga_b3f4ec4c.vtex"
    g_tAmbientOcclusion = resource:"materials/default/default_mask_tga_fde710a5.vtex"
}"#;

const METALLIC_HIDDEN: &str = r#"<!-- kv3 encoding:text:version{e21c7f3c-8a33-41c5-9977-a76d3a32aa0d} format:generic:version{7412167c-06e9-4698-aff2-e63eb59037e7} -->
{
    shader = "csgo_complex.vfx"
    F_PAINT_VERTEX_COLORS = 1
    F_METALNESS_TEXTURE = 0
    F_ROUGHNESS_TEXTURE = 0
    F_RENDER_BACKFACES = 1
    F_IGNOREZ = 1
    F_DISABLE_Z_PREPASS = 1
    F_DISABLE_Z_WRITE = 1
    F_DISABLE_Z_BUFFERING = 1
    g_vColorTint = [1, 1, 1, 1]
    g_flMetalness = 1.0
    g_flRoughness = 0.18
    g_tColor = resource:"materials/default/default_mask_tga_fde710a5.vtex"
    g_tNormal = resource:"materials/default/default_normal_tga_b3f4ec4c.vtex"
    g_tAmbientOcclusion = resource:"materials/default/default_mask_tga_fde710a5.vtex"
}"#;

const GLOW_VISIBLE: &str = r#"<!-- kv3 encoding:text:version{e21c7f3c-8a33-41c5-9977-a76d3a32aa0d} format:generic:version{7412167c-06e9-4698-aff2-e63eb59037e7} -->
 {
    shader = "csgo_complex.vfx"
    F_SELF_ILLUM = 1
    F_PAINT_VERTEX_COLORS = 1
    F_DISABLE_Z_PREPASS = 1
    F_DISABLE_Z_WRITE = 1
    g_vColorTint = [1, 1, 1, 1]
    g_tColor = resource:"materials/default/default_mask_tga_fde710a5.vtex"
    g_tNormal = resource:"materials/default/default_normal_tga_b3f4ec4c.vtex"
    g_tSelfIllumMask = resource:"materials/default/default_mask_tga_fde710a5.vtex"
    TextureAmbientOcclusion = resource:"materials/debug/particleerror.vtex"
    g_tAmbientOcclusion = resource:"materials/debug/particleerror.vtex"
    g_flSelfIllumScale = [3, 3, 3, 3]
    g_flSelfIllumBrightness = [3, 3, 3, 3]
    g_vSelfIllumTint = [10, 10, 10, 10]
}"#;

const GLOW_HIDDEN: &str = r#"<!-- kv3 encoding:text:version{e21c7f3c-8a33-41c5-9977-a76d3a32aa0d} format:generic:version{7412167c-06e9-4698-aff2-e63eb59037e7} -->
{
    shader = "csgo_complex.vfx"
    F_PAINT_VERTEX_COLORS = 1
    F_RENDER_BACKFACES = 1
    F_IGNOREZ = 1
    F_DISABLE_Z_PREPASS = 1
    F_DISABLE_Z_WRITE = 1
    F_DISABLE_Z_BUFFERING = 1
    g_vColorTint = [1, 1, 1, 1]
    g_tColor = resource:"materials/default/default_mask_tga_fde710a5.vtex"
    g_tNormal = resource:"materials/default/default_normal_tga_b3f4ec4c.vtex"
    g_tSelfIllumMask = resource:"materials/default/default_mask_tga_fde710a5.vtex"
    TextureAmbientOcclusion = resource:"materials/debug/particleerror.vtex"
    g_tAmbientOcclusion = resource:"materials/debug/particleerror.vtex"
    g_flSelfIllumScale = [3, 3, 3, 3]
    g_flSelfIllumBrightness = [3, 3, 3, 3]
    g_vSelfIllumTint = [10, 10, 10, 10]
}"#;

const TEXTURE_VISIBLE: &str = r#"<!-- kv3 encoding:text:version{e21c7f3c-8a33-41c5-9977-a76d3a32aa0d} format:generic:version{7412167c-06e9-4698-aff2-e63eb59037e7} -->
 {
    shader = "csgo_complex.vfx"
    F_PAINT_VERTEX_COLORS = 1
    F_SPECULAR = 1
    F_DISABLE_Z_PREPASS = 1
    F_DISABLE_Z_WRITE = 1
    g_vColorTint = [1, 1, 1, 1]
    g_flMetalness = 0.0
    g_flRoughness = 0.55
    g_tColor = resource:"materials/default/default_color_tga_72dcfbfd.vtex"
    g_tNormal = resource:"materials/default/default_normal_tga_7be61377.vtex"
    g_tAmbientOcclusion = resource:"materials/default/default_ao_tga_559f1ac6.vtex"
}"#;

const TEXTURE_HIDDEN: &str = r#"<!-- kv3 encoding:text:version{e21c7f3c-8a33-41c5-9977-a76d3a32aa0d} format:generic:version{7412167c-06e9-4698-aff2-e63eb59037e7} -->
{
    shader = "csgo_complex.vfx"
    F_PAINT_VERTEX_COLORS = 1
    F_RENDER_BACKFACES = 1
    F_SPECULAR = 1
    F_IGNOREZ = 1
    F_DISABLE_Z_PREPASS = 1
    F_DISABLE_Z_WRITE = 1
    F_DISABLE_Z_BUFFERING = 1
    g_vColorTint = [1, 1, 1, 1]
    g_flMetalness = 0.0
    g_flRoughness = 0.55
    g_tColor = resource:"materials/default/default_color_tga_72dcfbfd.vtex"
    g_tNormal = resource:"materials/default/default_normal_tga_7be61377.vtex"
    g_tAmbientOcclusion = resource:"materials/default/default_ao_tga_559f1ac6.vtex"
}"#;

/// Light-blue wireframe, like the legacy `r_drawothermodels 2` command.
const OTHERMODELS_VISIBLE: &str = r#"<!-- kv3 encoding:text:version{e21c7f3c-8a33-41c5-9977-a76d3a32aa0d} format:generic:version{7412167c-06e9-4698-aff2-e63eb59037e7} -->
{
    shader = "tools_wireframe.vfx"
    F_UNLIT = 1
    F_WIREFRAME = 1
    F_RENDER_BACKFACES = 1
    F_NO_CULLING = 1
    F_DISABLE_Z_WRITE = 1
    g_DepthBiasAmount = 0.0
    g_LineThickness = 0.2
    g_OverrideColorFactor = 1.0
    g_vOverrideColor = [0.9, 0.96, 1.0, 1.0]
}"#;

const OTHERMODELS_HIDDEN: &str = r#"<!-- kv3 encoding:text:version{e21c7f3c-8a33-41c5-9977-a76d3a32aa0d} format:generic:version{7412167c-06e9-4698-aff2-e63eb59037e7} -->
{
    shader = "tools_wireframe.vfx"
    F_UNLIT = 1
    F_WIREFRAME = 1
    F_IGNOREZ = 1
    F_NO_ZTEST = 1
    F_RENDER_BACKFACES = 1
    F_NO_CULLING = 1
    F_DISABLE_Z_BUFFERING = 1
    F_DISABLE_Z_PREPASS = 1
    F_DISABLE_Z_WRITE = 1
    g_DepthBiasAmount = 0.0
    g_LineThickness = 0.7
    g_OverrideColorFactor = 1.0
    g_vOverrideColor = [0.9, 0.96, 1.0, 1.0]
}"#;

type DrawArray = unsafe extern "C" fn(
    *mut c_void,
    *mut c_void,
    *mut c_void,
    i32,
    *mut c_void,
    *mut c_void,
    *mut c_void,
    *mut c_void,
);
type GeneratePrimitives =
    unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *mut c_void) -> bool;
type CreateInterface = unsafe extern "C" fn(*const c_char, *mut i32) -> *mut c_void;
type LoadKv3 = unsafe extern "C" fn(
    *mut c_void,
    *mut c_void,
    *const c_char,
    *const Kv3Id,
    *const c_char,
    u32,
) -> bool;
type CreateMaterial =
    unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_void, u32, u32) -> *mut *mut c_void;

#[repr(C)]
struct Kv3Id {
    name: *const c_char,
    unk0: u64,
    unk1: u64,
}

#[repr(C, align(16))]
struct Kv3Storage([u8; 0x200]);

#[derive(Clone, Copy, Default)]
struct MaterialPair {
    visible: usize,
    hidden: usize,
}

#[derive(Clone, Copy)]
struct MaterialFactory {
    system: usize,
    create: CreateMaterial,
    load: LoadKv3,
}

#[derive(Default)]
struct Targets {
    visible: HashMap<u32, [u8; 4]>,
    invisible: HashMap<u32, [u8; 4]>,
    scenes: HashMap<usize, (Option<[u8; 4]>, Option<[u8; 4]>)>,
    entities: HashMap<usize, (Option<[u8; 4]>, Option<[u8; 4]>)>,
    /// Per-colour wireframe materials for [`ChamsStyle::OtherModels`].
    wireframe: HashMap<[u8; 3], MaterialPair>,
    entity_system: usize,
    entity_list: i32,
    style: ChamsStyle,
}

struct State {
    targets: Mutex<Targets>,
    materials: [MaterialPair; 5],
    factory: MaterialFactory,
    /// `(rgb, hidden)` -> material created for that colour.
    wireframe: Mutex<HashMap<([u8; 3], bool), usize>>,
}

struct Backup {
    mesh: usize,
    material: usize,
    material2: Option<usize>,
    color: u32,
    visible: Option<[u8; 4]>,
    invisible: Option<[u8; 4]>,
}

static STATE: OnceLock<State> = OnceLock::new();
static ORIGINAL_DRAW: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_ANIMATABLE: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_GENERATE: AtomicUsize = AtomicUsize::new(0);
static GENERATE_ACTIVE: AtomicBool = AtomicBool::new(false);
static GENERATE_HOOK_CALLED: AtomicBool = AtomicBool::new(false);
static INSTALLED: AtomicBool = AtomicBool::new(false);
static INSTALL_LOCK: Mutex<()> = Mutex::new(());
/// `(vtable entry, original function)` for every slot `install` patched.
static PATCHED: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
static DRAW_HOOK_CALLED: AtomicBool = AtomicBool::new(false);
static ANIMATABLE_HOOK_CALLED: AtomicBool = AtomicBool::new(false);
static TARGETS_LOGGED: AtomicBool = AtomicBool::new(false);
static TARGETS_ACTIVE: AtomicBool = AtomicBool::new(false);
static PVS_DISABLED: AtomicBool = AtomicBool::new(false);
static MATCH_LOGGED: AtomicBool = AtomicBool::new(false);
static ANIMATABLE_MATCH_LOGGED: AtomicBool = AtomicBool::new(false);
static NO_MATCH_LOGGED: AtomicBool = AtomicBool::new(false);
static WIREFRAME_LOGGED: AtomicBool = AtomicBool::new(false);
static HOOK_WITH_TARGETS: AtomicUsize = AtomicUsize::new(0);
static PARTS_LOGGED: AtomicBool = AtomicBool::new(false);
static SCENE_MATCH_LOGGED: AtomicBool = AtomicBool::new(false);
static SCENE_PVS_LOGGED: AtomicBool = AtomicBool::new(false);
static GLOBAL_PVS_LOGGED: AtomicBool = AtomicBool::new(false);
static PVS_MANAGER: AtomicUsize = AtomicUsize::new(0);
static SCENE_OFFSETS_LOGGED: AtomicBool = AtomicBool::new(false);
static OWNER_SLOTS_LOGGED: AtomicBool = AtomicBool::new(false);
static ANIMATABLE_OWNER_SLOTS_LOGGED: AtomicBool = AtomicBool::new(false);

/// Dumps the first slots of every hooked vtable so the depth-only prepass slot
/// can be identified from the logged module offsets.
fn log_vtable_slots(module: &platform::Module, entries: &[(usize, usize, bool)]) {
    let word = std::mem::size_of::<usize>();
    for (entry, slot, animatable) in entries {
        let Some(vtable) = entry.checked_sub(slot * word) else {
            continue;
        };
        for index in 0..12usize {
            let Some(address) = vtable.checked_add(index * word) else {
                continue;
            };
            let function = unsafe { platform::read::<usize>(address) }.unwrap_or(0);
            logging::info(format!(
                "chams: vtable {} slot {index} func={function:#x} off={:#x}",
                if *animatable {
                    "animatable"
                } else {
                    "aggregate"
                },
                function.wrapping_sub(module.base()),
            ));
        }
    }
}

pub fn install() -> bool {
    if INSTALLED.load(Ordering::Acquire) {
        return true;
    }
    let _guard = INSTALL_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if INSTALLED.load(Ordering::Acquire) {
        return true;
    }

    let Some(scenesystem) = platform::find_module("libscenesystem.so") else {
        logging::warn("chams: libscenesystem.so is not loaded");
        return false;
    };
    let Some(draw_array) = resolve_draw_array(&scenesystem) else {
        logging::warn("chams: DrawArray signature not found");
        return false;
    };
    let animatable_entry =
        find_vtable_entry_for_type(&scenesystem, ANIMATABLE_TYPE_NAME, ANIMATABLE_RENDER_SLOT);
    if animatable_entry.is_none() {
        logging::warn("chams: CAnimatableSceneObjectDesc vtable entry not found");
    }
    let mut entries: Vec<(usize, usize, bool)> = find_vtable_entries(&scenesystem, draw_array)
        .into_iter()
        .map(|(entry, slot)| (entry, slot, false))
        .collect();
    if let Some(entry) = animatable_entry {
        if let Some(existing) = entries.iter_mut().find(|(known, _, _)| *known == entry) {
            existing.2 = true;
        } else {
            entries.push((entry, ANIMATABLE_RENDER_SLOT, true));
        }
    }
    if entries.is_empty() {
        logging::warn("chams: DrawArray vtable entry not found");
        return false;
    }
    log_vtable_slots(&scenesystem, &entries);
    let Some(factory) = material_factory() else {
        logging::warn("chams: could not resolve material system");
        return false;
    };
    let Some(materials) = create_materials(&factory) else {
        logging::warn("chams: could not create materials");
        return false;
    };

    let _ = STATE.set(State {
        targets: Mutex::new(Targets::default()),
        materials,
        factory,
        wireframe: Mutex::new(HashMap::new()),
    });

    let mut patched = 0;
    for (entry, slot, animatable) in entries {
        let Some(original) = (unsafe { platform::read::<usize>(entry) }) else {
            logging::warn(format!("chams: vtable entry {entry:#x} is unreadable"));
            continue;
        };
        if original == 0 {
            continue;
        }
        let replacement = if animatable {
            animatable_hook as *const () as usize
        } else {
            draw_array_hook as *const () as usize
        };
        if patch_vtable_entry(entry, replacement) {
            if animatable {
                ORIGINAL_ANIMATABLE.store(original, Ordering::Release);
            } else {
                ORIGINAL_DRAW.store(original, Ordering::Release);
            }
            PATCHED
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push((entry, original));
            patched += 1;
            logging::info(format!(
                "chams: patched {} vtable entry {entry:#x} (slot {slot}) func={original:#x}",
                if animatable { "animatable" } else { "draw" }
            ));
        }
    }
    let word = std::mem::size_of::<usize>();
    if let Some(entry) = animatable_entry {
        let generate_entry = entry
            .checked_sub(ANIMATABLE_RENDER_SLOT * word)
            .and_then(|base| base.checked_add(GENERATE_PRIMITIVES_SLOT * word));
        if let Some(generate_entry) = generate_entry {
            if let Some(original) = unsafe { platform::read::<usize>(generate_entry) } {
                if original != 0
                    && patch_vtable_entry(generate_entry, generate_hook as *const () as usize)
                {
                    ORIGINAL_GENERATE.store(original, Ordering::Release);
                    PATCHED
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .push((generate_entry, original));
                    patched += 1;
                    logging::info(format!(
                        "chams: patched generate primitives entry {generate_entry:#x} (slot {GENERATE_PRIMITIVES_SLOT}) func={original:#x}"
                    ));
                }
            }
        }
    }
    if patched == 0 {
        logging::warn("chams: could not patch DrawArray vtable entry");
        return false;
    }

    INSTALLED.store(true, Ordering::Release);
    logging::info(format!(
        "chams: DrawArray hooked at {draw_array:#x}, {patched} vtable entry(s)"
    ));
    true
}

/// Restores every vtable slot `install` patched and stops the hooks from
/// drawing. The original pointers stay in the atomics on purpose: a hook that
/// is already in flight still needs them.
pub fn uninstall() {
    let _guard = INSTALL_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let mut patched = PATCHED.lock().unwrap_or_else(|error| error.into_inner());
    for (entry, original) in patched.drain(..) {
        if original != 0 && patch_vtable_entry(entry, original) {
            logging::info(format!("chams: restored vtable entry {entry:#x}"));
        }
    }
    drop(patched);
    INSTALLED.store(false, Ordering::Release);
    TARGETS_ACTIVE.store(false, Ordering::Release);
    if let Some(state) = STATE.get() {
        if let Ok(mut targets) = state.targets.lock() {
            *targets = Targets::default();
        }
    }
}

pub fn update_targets(
    visible: &[(usize, [u8; 4])],
    invisible: &[(usize, [u8; 4])],
    style: ChamsStyle,
    offsets: &Offsets,
    game_thread: bool,
) {
    let Some(state) = STATE.get() else {
        return;
    };
    let has_targets = !visible.is_empty() || !invisible.is_empty();
    if game_thread {
        if has_targets {
            if ensure_pvs_disabled() {
                PVS_DISABLED.store(true, Ordering::Relaxed);
            }
        } else if PVS_DISABLED.swap(false, Ordering::Relaxed) {
            ensure_pvs_enabled();
        }
    }
    let mut targets = Targets {
        entity_list: offsets.entity_list,
        entity_system: unsafe { platform::read_ptr(offsets.entity_system) }.unwrap_or(0),
        style,
        ..Targets::default()
    };

    if !SCENE_OFFSETS_LOGGED.swap(true, Ordering::Relaxed) {
        logging::info(format!(
            "chams: scene offsets render_component={:#x} updaters={:#x} updater={:#x} handle={:#x}",
            offsets.render_component,
            offsets.scene_object_updaters,
            offsets.scene_object_updater,
            offsets.player_scene_object_updater_handle,
        ));
    }

    let ranges = platform::readable_ranges();
    for &(entity, color) in visible {
        if let Some(handle) = entity_handle(entity, &ranges) {
            targets.visible.insert(handle, color);
        }
        insert_entity(&mut targets.entities, entity, color, true);
        insert_scenes(&mut targets.scenes, entity, color, true, offsets, &ranges);
    }
    for &(entity, color) in invisible {
        if let Some(handle) = entity_handle(entity, &ranges) {
            targets.invisible.insert(handle, color);
        }
        insert_entity(&mut targets.entities, entity, color, false);
        insert_scenes(&mut targets.scenes, entity, color, false, offsets, &ranges);
    }

    if (!visible.is_empty() || !invisible.is_empty())
        && !TARGETS_LOGGED.swap(true, Ordering::Relaxed)
    {
        let handles: Vec<u32> = targets
            .visible
            .keys()
            .chain(targets.invisible.keys())
            .take(8)
            .copied()
            .collect();
        let scenes: Vec<usize> = targets.scenes.keys().take(8).copied().collect();
        logging::info(format!(
            "chams: targets entities visible={} invisible={}, handles={}/{}, scenes={}, entities={}, handle_sample={handles:x?} scene_sample={scenes:x?}",
            visible.len(),
            invisible.len(),
            targets.visible.len(),
            targets.invisible.len(),
            targets.scenes.len(),
            targets.entities.len(),
        ));
    }

    let scene_list: Vec<usize> = targets.scenes.keys().copied().collect();
    for scene in scene_list {
        disable_scene_pvs(scene, &ranges);
    }

    if style == ChamsStyle::OtherModels {
        if game_thread {
            ensure_wireframe_materials(state, visible, invisible);
        }
        targets.wireframe = wireframe_snapshot(state, visible, invisible);
    }

    let mut current = state
        .targets
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    TARGETS_ACTIVE.store(
        !targets.visible.is_empty() || !targets.invisible.is_empty(),
        Ordering::Release,
    );
    *current = targets;
}

fn ensure_pvs_disabled() -> bool {
    let mut manager = PVS_MANAGER.load(Ordering::Acquire);
    if manager == 0 {
        let Some(found) = resolve_pvs_manager() else {
            if !GLOBAL_PVS_LOGGED.swap(true, Ordering::Relaxed) {
                logging::warn("chams: CEnginePVSManager instance not found");
            }
            return false;
        };
        manager = found;
        PVS_MANAGER.store(manager, Ordering::Release);
        logging::info(format!("chams: CEnginePVSManager at {manager:#x}"));
    }

    let Some(enabled) = (unsafe { platform::read::<u8>(manager + PVS_ENABLED_OFFSET) }) else {
        return false;
    };
    if enabled == 0 {
        return true;
    }
    let Some(set_state) = pvs_set_state(manager) else {
        return false;
    };
    logging::info(format!(
        "chams: calling SetPvsEnabled(false) manager={manager:#x} enabled={enabled}"
    ));
    unsafe { set_state(manager as *mut c_void, false) };
    if !GLOBAL_PVS_LOGGED.swap(true, Ordering::Relaxed) {
        let now = unsafe { platform::read::<u8>(manager + PVS_ENABLED_OFFSET) }.unwrap_or(enabled);
        logging::info(format!(
            "chams: global PVS disabled manager={manager:#x} enabled={enabled}->{now}"
        ));
    }
    true
}

fn ensure_pvs_enabled() {
    let manager = PVS_MANAGER.load(Ordering::Acquire);
    if manager == 0 {
        return;
    }
    let Some(enabled) = (unsafe { platform::read::<u8>(manager + PVS_ENABLED_OFFSET) }) else {
        return;
    };
    if enabled != 0 {
        return;
    }
    let Some(set_state) = pvs_set_state(manager) else {
        return;
    };
    logging::info(format!(
        "chams: restoring SetPvsEnabled(true) manager={manager:#x}"
    ));
    unsafe { set_state(manager as *mut c_void, true) };
}

fn pvs_set_state(manager: usize) -> Option<unsafe extern "C" fn(*mut c_void, bool)> {
    let vtable = (unsafe { platform::read::<usize>(manager) })?;
    let slot = vtable.checked_add(PVS_SET_STATE_SLOT * std::mem::size_of::<usize>())?;
    let function = (unsafe { platform::read::<usize>(slot) })?;
    if function == 0 {
        return None;
    }
    Some(unsafe { std::mem::transmute::<usize, unsafe extern "C" fn(*mut c_void, bool)>(function) })
}

fn resolve_pvs_manager() -> Option<usize> {
    let engine2 = platform::find_module("libengine2.so")?;
    let entry = find_vtable_entry_for_type(&engine2, PVS_TYPE_NAME, PVS_SET_STATE_SLOT)?;
    let vtable = entry.checked_sub(PVS_SET_STATE_SLOT * std::mem::size_of::<usize>())?;
    let manager = engine2.base().checked_add(ENGINE_PVS_MANAGER)?;
    if platform::is_readable(manager, std::mem::size_of::<usize>())
        && unsafe { platform::read::<usize>(manager) } == Some(vtable)
    {
        return Some(manager);
    }

    for segment in engine2
        .segments()
        .iter()
        .filter(|segment| segment.writable && !segment.file_backed)
    {
        if !platform::is_readable(segment.start, segment.len()) {
            continue;
        }
        let bytes = unsafe { engine2.segment_bytes(segment) };
        if bytes.len() < std::mem::size_of::<usize>() {
            continue;
        }
        let last = bytes.len() - std::mem::size_of::<usize>();
        for offset in (0..=last).step_by(std::mem::size_of::<usize>()) {
            let mut word = [0u8; std::mem::size_of::<usize>()];
            word.copy_from_slice(&bytes[offset..offset + std::mem::size_of::<usize>()]);
            if usize::from_le_bytes(word) == vtable {
                return Some(segment.start + offset);
            }
        }
    }
    None
}

fn disable_scene_pvs(scene: usize, ranges: &[(usize, usize)]) {
    let Some(address) = scene.checked_add(SCENE_FLAGS) else {
        return;
    };
    if !platform::contains_readable(ranges, address, std::mem::size_of::<u32>()) {
        return;
    }
    let Some(flags) = (unsafe { platform::read::<u32>(address) }) else {
        return;
    };
    if flags & SCENE_FLAG_PVS == 0 {
        return;
    }
    let updated = flags & !SCENE_FLAG_PVS;
    let _ = unsafe { platform::write::<u32>(address, updated) };
    if !SCENE_PVS_LOGGED.swap(true, Ordering::Relaxed) {
        logging::info(format!(
            "chams: cleared scene PVS scene={scene:#x} flags={flags:#x}->{updated:#x}"
        ));
    }
}

fn insert_entity(
    entities: &mut HashMap<usize, (Option<[u8; 4]>, Option<[u8; 4]>)>,
    entity: usize,
    color: [u8; 4],
    visible: bool,
) {
    if entity == 0 {
        return;
    }
    let entry = entities.entry(entity).or_insert((None, None));
    if visible {
        entry.0 = Some(color);
    } else {
        entry.1 = Some(color);
    }
}

fn insert_scenes(
    scenes: &mut HashMap<usize, (Option<[u8; 4]>, Option<[u8; 4]>)>,
    entity: usize,
    color: [u8; 4],
    visible: bool,
    offsets: &Offsets,
    ranges: &[(usize, usize)],
) {
    for scene in entity_scenes(entity, offsets, ranges) {
        let entry = scenes.entry(scene).or_insert((None, None));
        if visible {
            entry.0 = Some(color);
        } else {
            entry.1 = Some(color);
        }
    }
}

fn entity_scenes(entity: usize, offsets: &Offsets, ranges: &[(usize, usize)]) -> Vec<usize> {
    let mut scenes = Vec::new();
    if offsets.scene_object_updater > 0 {
        if offsets.player_scene_object_updater_handle > 0 {
            if let Some(handle) =
                field_ptr(entity, offsets.player_scene_object_updater_handle, ranges)
                    .and_then(|address| unsafe { platform::read_ptr(address) })
            {
                if let Some(scene) = scene_from_handle(handle, offsets.scene_object_updater, ranges)
                {
                    push_scene(&mut scenes, scene);
                }
            }
        }

        if offsets.render_component > 0 && offsets.scene_object_updaters > 0 {
            if let Some(render_component) = field_ptr(entity, offsets.render_component, ranges)
                .and_then(|address| unsafe { platform::read_ptr(address) })
            {
                if let Some(base) = offset_address(render_component, offsets.scene_object_updaters)
                {
                    if let Some((memory, size)) = scene_objects(base, ranges) {
                        for index in 0..size {
                            let Some(handle_address) = memory.checked_add(index * 8) else {
                                break;
                            };
                            if !platform::contains_readable(
                                ranges,
                                handle_address,
                                std::mem::size_of::<usize>(),
                            ) {
                                break;
                            }
                            let Some(handle) = (unsafe { platform::read_ptr(handle_address) })
                            else {
                                continue;
                            };
                            if let Some(scene) =
                                scene_from_handle(handle, offsets.scene_object_updater, ranges)
                            {
                                push_scene(&mut scenes, scene);
                            }
                        }
                    }
                }
            }
        }
    }
    scenes
}

fn scene_objects(base: usize, ranges: &[(usize, usize)]) -> Option<(usize, usize)> {
    if !platform::contains_readable(ranges, base, UTIL_VECTOR_MIN_LEN) {
        return None;
    }
    let size = unsafe { platform::read::<i32>(base + UTIL_VECTOR_SIZE) }?;
    let memory = unsafe { platform::read_ptr(base + UTIL_VECTOR_MEMORY) }?;
    if memory == 0 || !(1..=64).contains(&size) {
        return None;
    }
    if !platform::contains_readable(ranges, memory, size as usize * std::mem::size_of::<usize>()) {
        return None;
    }
    Some((memory, size as usize))
}

fn scene_from_handle(
    handle: usize,
    scene_object_updater: i32,
    ranges: &[(usize, usize)],
) -> Option<usize> {
    let address = offset_address(handle, scene_object_updater)?;
    if !platform::contains_readable(ranges, address, std::mem::size_of::<usize>()) {
        return None;
    }
    unsafe { platform::read_ptr(address) }
}

fn field_ptr(base: usize, offset: i32, ranges: &[(usize, usize)]) -> Option<usize> {
    let address = offset_address(base, offset)?;
    platform::contains_readable(ranges, address, std::mem::size_of::<usize>()).then_some(address)
}

fn offset_address(base: usize, offset: i32) -> Option<usize> {
    if offset <= 0 {
        return None;
    }
    base.checked_add(offset as usize)
}

fn push_scene(scenes: &mut Vec<usize>, scene: usize) {
    if scene != 0 && !scenes.contains(&scene) {
        scenes.push(scene);
    }
}

fn resolve_draw_array(module: &platform::Module) -> Option<usize> {
    match pattern::resolve(module, &patterns::SCENE_DRAW_ARRAY) {
        Ok(Resolved::Address(address)) if address != 0 => Some(address),
        _ => None,
    }
}

fn find_vtable_entries(module: &platform::Module, draw_array: usize) -> Vec<(usize, usize)> {
    let ranges = platform::readable_ranges();
    let mut entries = Vec::new();
    for segment in module
        .segments()
        .iter()
        .filter(|segment| segment.file_backed)
    {
        if segment.contains(draw_array) {
            continue;
        }
        let bytes = unsafe { module.segment_bytes(segment) };
        if bytes.len() < std::mem::size_of::<usize>() {
            continue;
        }
        let last = bytes.len() - std::mem::size_of::<usize>();
        for offset in (0..=last).step_by(std::mem::size_of::<usize>()) {
            let mut word = [0u8; std::mem::size_of::<usize>()];
            word.copy_from_slice(&bytes[offset..offset + std::mem::size_of::<usize>()]);
            if usize::from_le_bytes(word) != draw_array {
                continue;
            }
            let entry = segment.start + offset;
            if !platform::contains_readable(&ranges, entry, std::mem::size_of::<usize>()) {
                continue;
            }
            if let Some(slot) = vtable_slot(entry, &ranges, VTABLE_TYPE_NAME) {
                if !entries.iter().any(|(known, _)| *known == entry) {
                    entries.push((entry, slot));
                }
            }
        }
    }
    entries
}

fn find_vtable_entry_for_type(
    module: &platform::Module,
    type_name: &str,
    slot: usize,
) -> Option<usize> {
    let ranges = platform::readable_ranges();
    let needle = type_name.as_bytes();
    let mut names = Vec::new();
    for segment in module
        .segments()
        .iter()
        .filter(|segment| segment.file_backed)
    {
        let bytes = unsafe { module.segment_bytes(segment) };
        let mut start = 0;
        while let Some(offset) = bytes[start..]
            .windows(needle.len())
            .position(|window| window == needle)
        {
            names.push(segment.start + start + offset);
            start += offset + 1;
        }
    }

    for name in names {
        for prefix in 0..=4 {
            let Some(name) = name.checked_sub(prefix) else {
                continue;
            };
            for segment in module
                .segments()
                .iter()
                .filter(|segment| segment.file_backed)
            {
                let bytes = unsafe { module.segment_bytes(segment) };
                if bytes.len() < std::mem::size_of::<usize>() {
                    continue;
                }
                let last = bytes.len() - std::mem::size_of::<usize>();
                for offset in (0..=last).step_by(std::mem::size_of::<usize>()) {
                    let mut word = [0u8; std::mem::size_of::<usize>()];
                    word.copy_from_slice(&bytes[offset..offset + std::mem::size_of::<usize>()]);
                    if usize::from_le_bytes(word) != name {
                        continue;
                    }
                    let Some(typeinfo) =
                        (segment.start + offset).checked_sub(std::mem::size_of::<usize>())
                    else {
                        continue;
                    };
                    for data in module
                        .segments()
                        .iter()
                        .filter(|segment| segment.file_backed)
                    {
                        let data_bytes = unsafe { module.segment_bytes(data) };
                        if data_bytes.len() < std::mem::size_of::<usize>() {
                            continue;
                        }
                        let data_last = data_bytes.len() - std::mem::size_of::<usize>();
                        for data_offset in (0..=data_last).step_by(std::mem::size_of::<usize>()) {
                            let mut data_word = [0u8; std::mem::size_of::<usize>()];
                            data_word.copy_from_slice(
                                &data_bytes
                                    [data_offset..data_offset + std::mem::size_of::<usize>()],
                            );
                            if usize::from_le_bytes(data_word) != typeinfo {
                                continue;
                            }
                            let Some(entry) = (data.start + data_offset)
                                .checked_add(8 + slot * std::mem::size_of::<usize>())
                            else {
                                continue;
                            };
                            if vtable_slot(entry, &ranges, type_name) == Some(slot) {
                                return Some(entry);
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

fn vtable_slot(entry: usize, ranges: &[(usize, usize)], type_name: &str) -> Option<usize> {
    for slot in 0..64usize {
        let vtable = entry.checked_sub(slot.checked_mul(std::mem::size_of::<usize>())?)?;
        let typeinfo_address = vtable.checked_sub(std::mem::size_of::<usize>())?;
        let offset_to_top = vtable.checked_sub(2 * std::mem::size_of::<usize>())?;
        if !platform::contains_readable(ranges, typeinfo_address, std::mem::size_of::<usize>())
            || !platform::contains_readable(ranges, offset_to_top, std::mem::size_of::<usize>())
        {
            continue;
        }
        if unsafe { platform::read::<usize>(offset_to_top) } != Some(0) {
            continue;
        }
        let typeinfo = unsafe { platform::read::<usize>(typeinfo_address) }?;
        if typeinfo == 0 || !platform::contains_readable(ranges, typeinfo + 8, 8) {
            continue;
        }
        let name = unsafe { platform::read::<usize>(typeinfo + 8) }?;
        let Some(name) = platform::read_cstring(name, 128) else {
            continue;
        };
        if name.contains(type_name) {
            return Some(slot);
        }
    }
    None
}

fn patch_vtable_entry(entry: usize, replacement: usize) -> bool {
    if !unsafe {
        platform::protect(
            entry,
            std::mem::size_of::<usize>(),
            platform::Protection::ReadWrite,
        )
    } {
        return false;
    }
    let written = unsafe { platform::write::<usize>(entry, replacement) };
    let _ = unsafe {
        platform::protect(
            entry,
            std::mem::size_of::<usize>(),
            platform::Protection::ReadOnly,
        )
    };
    written
}

fn material_factory() -> Option<MaterialFactory> {
    let materialsystem = platform::find_module("libmaterialsystem2.so")?;
    let tier0 = platform::find_module("libtier0.so")?;
    let system = create_interface(&materialsystem)?;
    let create = create_material_fn(system)?;
    let load = load_kv3_fn(&tier0)?;
    Some(MaterialFactory {
        system,
        create,
        load,
    })
}

fn create_materials(factory: &MaterialFactory) -> Option<[MaterialPair; 5]> {
    let flat = create_pair(factory, ChamsStyle::Flat)?;
    let mut result = [flat; 5];
    result[style_index(ChamsStyle::Metallic)] =
        create_pair(factory, ChamsStyle::Metallic).unwrap_or(flat);
    result[style_index(ChamsStyle::Glow)] = create_pair(factory, ChamsStyle::Glow).unwrap_or(flat);
    result[style_index(ChamsStyle::Texture)] =
        create_pair(factory, ChamsStyle::Texture).unwrap_or(flat);
    result[style_index(ChamsStyle::OtherModels)] =
        create_pair(factory, ChamsStyle::OtherModels).unwrap_or(flat);
    Some(result)
}

fn create_interface(module: &platform::Module) -> Option<usize> {
    let symbol = symbol(module, c"CreateInterface")?;
    let create: CreateInterface = unsafe { std::mem::transmute(symbol) };
    let mut return_code = 0;
    let interface = unsafe {
        create(
            MATERIAL_SYSTEM_INTERFACE.as_ptr() as *const c_char,
            &mut return_code,
        )
    };
    if interface.is_null() || return_code != 0 {
        None
    } else {
        Some(interface as usize)
    }
}

fn create_material_fn(system: usize) -> Option<CreateMaterial> {
    let ranges = platform::readable_ranges();
    if !platform::contains_readable(&ranges, system, std::mem::size_of::<usize>()) {
        return None;
    }
    let vtable = unsafe { platform::read::<usize>(system) }?;
    let slot = vtable.checked_add(28 * std::mem::size_of::<usize>())?;
    if !platform::contains_readable(&ranges, slot, std::mem::size_of::<usize>()) {
        return None;
    }
    let function = unsafe { platform::read::<usize>(slot) }?;
    if function == 0 {
        return None;
    }
    Some(unsafe { std::mem::transmute(function) })
}

fn load_kv3_fn(module: &platform::Module) -> Option<LoadKv3> {
    let symbol = symbol(
        module,
        c"_Z7LoadKV3P10KeyValues3P10CUtlStringPKcRK7KV3ID_tS4_j",
    )
    .or_else(|| {
        let address = module.base().checked_add(0x206ac0)?;
        module.contains(address).then_some(address)
    })?;
    Some(unsafe { std::mem::transmute(symbol) })
}

fn symbol(module: &platform::Module, name: &std::ffi::CStr) -> Option<usize> {
    let path = CString::new(module.path().to_string_lossy().as_bytes()).ok()?;
    let handle = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW) };
    if handle.is_null() {
        return None;
    }
    let symbol = unsafe { libc::dlsym(handle, name.as_ptr()) };
    (!symbol.is_null()).then_some(symbol as usize)
}

fn create_pair(factory: &MaterialFactory, style: ChamsStyle) -> Option<MaterialPair> {
    let base = format!("chams_{}", style.as_str());
    let (visible_text, hidden_text) = match style {
        ChamsStyle::Flat => (FLAT_VISIBLE, FLAT_HIDDEN),
        ChamsStyle::Metallic => (METALLIC_VISIBLE, METALLIC_HIDDEN),
        ChamsStyle::Glow => (GLOW_VISIBLE, GLOW_HIDDEN),
        ChamsStyle::Texture => (TEXTURE_VISIBLE, TEXTURE_HIDDEN),
        ChamsStyle::OtherModels => (OTHERMODELS_VISIBLE, OTHERMODELS_HIDDEN),
    };
    create_text_pair(factory, &base, visible_text, hidden_text)
}

fn create_text_pair(
    factory: &MaterialFactory,
    base: &str,
    visible_text: &str,
    hidden_text: &str,
) -> Option<MaterialPair> {
    let hidden_name = format!("materials/ebolb/{base}_hidden.vmat");
    let hidden = create_material(factory, &hidden_name, hidden_text)?;
    let visible_name = format!("materials/ebolb/{base}_visible.vmat");
    let mut visible = create_material(factory, &visible_name, visible_text)?;
    let mut attempt = 0;
    while visible <= hidden && attempt < MATERIAL_ORDER_ATTEMPTS {
        attempt += 1;
        let name = format!("materials/ebolb/{base}_visible{attempt}.vmat");
        let Some(candidate) = create_material(factory, &name, visible_text) else {
            break;
        };
        visible = candidate;
    }
    if visible <= hidden {
        logging::warn(format!(
            "chams: {base} visible material {visible:#x} sorts before hidden {hidden:#x}"
        ));
    }
    Some(MaterialPair { visible, hidden })
}

fn create_material(factory: &MaterialFactory, name: &str, text: &str) -> Option<usize> {
    let system = factory.system;
    let create = factory.create;
    let load = factory.load;
    let name = CString::new(name).ok()?;
    let text = CString::new(text).ok()?;
    let mut storage = Kv3Storage([0; 0x200]);
    let kv3 = unsafe { storage.0.as_mut_ptr().add(0x100) as *mut c_void };
    let mut id = Kv3Id {
        name: c"generic".as_ptr(),
        unk0: KV3_UNK0,
        unk1: KV3_UNK1,
    };

    let mut loaded = unsafe {
        load(
            kv3,
            std::ptr::null_mut(),
            text.as_ptr(),
            &id,
            std::ptr::null(),
            0,
        )
    };
    if !loaded {
        storage.0.fill(0);
        id.name = name.as_ptr();
        loaded = unsafe {
            load(
                kv3,
                std::ptr::null_mut(),
                text.as_ptr(),
                &id,
                std::ptr::null(),
                0,
            )
        };
    }
    if !loaded {
        logging::warn(format!(
            "chams: LoadKV3 failed for {}",
            name.to_string_lossy()
        ));
        return None;
    }

    let binding = unsafe { create(system as *mut c_void, name.as_ptr(), kv3, 0, 1) };
    if binding.is_null() {
        logging::warn(format!(
            "chams: CreateMaterial failed for {}",
            name.to_string_lossy()
        ));
        return None;
    }
    let material = unsafe { *binding } as usize;
    (material != 0).then_some(material)
}

fn wireframe_text(rgb: [u8; 3], hidden: bool) -> String {
    let [r, g, b] = rgb.map(|channel| channel as f32 / 255.0);
    let depth = if hidden {
        "    F_IGNOREZ = 1\n    F_NO_ZTEST = 1\n    F_DISABLE_Z_BUFFERING = 1\n    F_DISABLE_Z_PREPASS = 1\n    F_DISABLE_Z_WRITE = 1\n    g_DepthBiasAmount = 0.0\n"
    } else {
        "    F_DISABLE_Z_WRITE = 1\n    g_DepthBiasAmount = 0.0\n"
    };
    format!(
        r#"<!-- kv3 encoding:text:version{{e21c7f3c-8a33-41c5-9977-a76d3a32aa0d}} format:generic:version{{7412167c-06e9-4698-aff2-e63eb59037e7}} -->
{{
    shader = "tools_wireframe.vfx"
    F_UNLIT = 1
    F_WIREFRAME = 1
    F_RENDER_BACKFACES = 1
    F_NO_CULLING = 1
{depth}    g_LineThickness = 0.7
    g_OverrideColorFactor = 1.0
    g_vOverrideColor = [{r:.4}, {g:.4}, {b:.4}, 1.0]
}}"#
    )
}

fn ensure_wireframe_materials(
    state: &State,
    visible: &[(usize, [u8; 4])],
    invisible: &[(usize, [u8; 4])],
) {
    let mut colors: Vec<[u8; 3]> = Vec::new();
    for &(_, color) in visible.iter().chain(invisible.iter()) {
        let key = [color[0], color[1], color[2]];
        if !colors.contains(&key) {
            colors.push(key);
        }
    }
    if colors.is_empty() {
        return;
    }

    let mut cache = state
        .wireframe
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    for key in colors {
        if cache.contains_key(&(key, false)) && cache.contains_key(&(key, true)) {
            continue;
        }
        let base = format!(
            "chams_othermodels_{:02x}{:02x}{:02x}",
            key[0], key[1], key[2]
        );
        let visible_text = wireframe_text(key, false);
        let hidden_text = wireframe_text(key, true);
        match create_text_pair(&state.factory, &base, &visible_text, &hidden_text) {
            Some(pair) => {
                cache.insert((key, false), pair.visible);
                cache.insert((key, true), pair.hidden);
            }
            None => {
                if !WIREFRAME_LOGGED.swap(true, Ordering::Relaxed) {
                    logging::warn(format!("chams: could not create wireframe material {base}"));
                }
            }
        }
    }
}

fn wireframe_snapshot(
    state: &State,
    visible: &[(usize, [u8; 4])],
    invisible: &[(usize, [u8; 4])],
) -> HashMap<[u8; 3], MaterialPair> {
    let cache = state
        .wireframe
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let mut materials = HashMap::new();
    for &(_, color) in visible.iter().chain(invisible.iter()) {
        let key = [color[0], color[1], color[2]];
        if materials.contains_key(&key) {
            continue;
        }
        materials.insert(
            key,
            MaterialPair {
                visible: cache.get(&(key, false)).copied().unwrap_or(0),
                hidden: cache.get(&(key, true)).copied().unwrap_or(0),
            },
        );
    }
    materials
}

unsafe fn render_hook(
    original: usize,
    animatable: bool,
    descriptor: *mut c_void,
    render_context: *mut c_void,
    mesh_array: *mut c_void,
    count: i32,
    scene_view: *mut c_void,
    scene_layer: *mut c_void,
    draw_context: *mut c_void,
    frame_stats: *mut c_void,
) {
    if original == 0 {
        return;
    }
    let original: DrawArray = std::mem::transmute(original);
    if mesh_array.is_null() || count <= 0 {
        original(
            descriptor,
            render_context,
            mesh_array,
            count,
            scene_view,
            scene_layer,
            draw_context,
            frame_stats,
        );
        return;
    }
    if !TARGETS_ACTIVE.load(Ordering::Acquire) {
        original(
            descriptor,
            render_context,
            mesh_array,
            count,
            scene_view,
            scene_layer,
            draw_context,
            frame_stats,
        );
        return;
    }

    let Some(state) = STATE.get() else {
        original(
            descriptor,
            render_context,
            mesh_array,
            count,
            scene_view,
            scene_layer,
            draw_context,
            frame_stats,
        );
        return;
    };
    let targets = state
        .targets
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if targets.visible.is_empty() && targets.invisible.is_empty() {
        original(
            descriptor,
            render_context,
            mesh_array,
            count,
            scene_view,
            scene_layer,
            draw_context,
            frame_stats,
        );
        return;
    }

    let count = count.min(MAX_MESHES) as usize;
    let Some(span) = count.checked_mul(MESH_STRIDE) else {
        original(
            descriptor,
            render_context,
            mesh_array,
            count as i32,
            scene_view,
            scene_layer,
            draw_context,
            frame_stats,
        );
        return;
    };
    let ranges = platform::readable_ranges();
    if !platform::contains_readable(&ranges, mesh_array as usize, span) {
        original(
            descriptor,
            render_context,
            mesh_array,
            count as i32,
            scene_view,
            scene_layer,
            draw_context,
            frame_stats,
        );
        return;
    }

    let mut backups = Vec::with_capacity(count);
    for index in 0..count {
        let mesh = mesh_array as usize + index * MESH_STRIDE;
        let Some((visible, invisible)) = mesh_colors(mesh, &targets, &ranges, animatable) else {
            continue;
        };
        let Some(material) = (unsafe { platform::read::<usize>(mesh + MESH_MATERIAL) }) else {
            continue;
        };
        let Some(color) = (unsafe { platform::read::<u32>(mesh + MESH_COLOR) }) else {
            continue;
        };
        let material2 = unsafe { platform::read::<usize>(mesh + MESH_MATERIAL2) };
        backups.push(Backup {
            mesh,
            material,
            material2,
            color,
            visible,
            invisible,
        });
    }

    if backups.is_empty() {
        let calls = HOOK_WITH_TARGETS.fetch_add(1, Ordering::Relaxed);
        if calls == 500 && !NO_MATCH_LOGGED.swap(true, Ordering::Relaxed) {
            logging::warn(format!(
                "chams: hook ran {calls} times with targets but matched no meshes (visible={} invisible={})",
                targets.visible.len(),
                targets.invisible.len(),
            ));
        }
        original(
            descriptor,
            render_context,
            mesh_array,
            count as i32,
            scene_view,
            scene_layer,
            draw_context,
            frame_stats,
        );
        return;
    }

    let pair = state.materials[style_index(targets.style)];
    if !PARTS_LOGGED.swap(true, Ordering::Relaxed) {
        let hidden_only = backups
            .iter()
            .filter(|backup| backup.visible.is_none() && backup.invisible.is_some())
            .count();
        logging::info(format!(
            "chams: meshes={} hidden_only={hidden_only}",
            backups.len()
        ));
        for backup in backups.iter().take(24) {
            logging::info(format!(
                "  mesh={:#x} scene={:#x} mat={:#x} vis={} inv={}",
                backup.mesh,
                unsafe { platform::read::<usize>(backup.mesh + MESH_SCENE_ANIMATABLE) }
                    .unwrap_or(0),
                backup.material,
                backup.visible.is_some(),
                backup.invisible.is_some()
            ));
        }
    }
    if backups.iter().any(|backup| backup.invisible.is_some()) {
        for backup in &backups {
            let (color, hidden) = match (backup.invisible, backup.visible) {
                (Some(color), _) => (color, true),
                (None, Some(color)) => (color, false),
                (None, None) => continue,
            };
            let material = material_for(&targets, pair, color, hidden);
            let material = if material != 0 {
                material
            } else {
                backup.material
            };
            unsafe {
                platform::write::<usize>(backup.mesh + MESH_MATERIAL, material);
                if backup.material2.is_some() {
                    platform::write::<usize>(backup.mesh + MESH_MATERIAL2, material);
                }
                platform::write::<[u8; 4]>(backup.mesh + MESH_COLOR, color);
            }
        }
        original(
            descriptor,
            render_context,
            mesh_array,
            count as i32,
            scene_view,
            scene_layer,
            draw_context,
            frame_stats,
        );
    }

    if backups.iter().any(|backup| backup.visible.is_some()) {
        for backup in &backups {
            match backup.visible {
                Some(color) => {
                    let material = material_for(&targets, pair, color, false);
                    let material = if material != 0 {
                        material
                    } else {
                        backup.material
                    };
                    unsafe {
                        platform::write::<usize>(backup.mesh + MESH_MATERIAL, material);
                        if backup.material2.is_some() {
                            platform::write::<usize>(backup.mesh + MESH_MATERIAL2, material);
                        }
                        platform::write::<[u8; 4]>(backup.mesh + MESH_COLOR, color);
                    }
                }
                None => unsafe {
                    platform::write::<usize>(backup.mesh + MESH_MATERIAL, backup.material);
                    if let Some(material2) = backup.material2 {
                        platform::write::<usize>(backup.mesh + MESH_MATERIAL2, material2);
                    }
                    platform::write::<u32>(backup.mesh + MESH_COLOR, backup.color);
                },
            }
        }
        original(
            descriptor,
            render_context,
            mesh_array,
            count as i32,
            scene_view,
            scene_layer,
            draw_context,
            frame_stats,
        );
    }

    for backup in &backups {
        unsafe {
            platform::write::<usize>(backup.mesh + MESH_MATERIAL, backup.material);
            if let Some(material2) = backup.material2 {
                platform::write::<usize>(backup.mesh + MESH_MATERIAL2, material2);
            }
            platform::write::<u32>(backup.mesh + MESH_COLOR, backup.color);
        }
    }
}

unsafe extern "C" fn draw_array_hook(
    descriptor: *mut c_void,
    render_context: *mut c_void,
    mesh_array: *mut c_void,
    count: i32,
    scene_view: *mut c_void,
    scene_layer: *mut c_void,
    draw_context: *mut c_void,
    frame_stats: *mut c_void,
) {
    let _hook = crate::runtime::HookCall::new();
    if !DRAW_HOOK_CALLED.swap(true, Ordering::Relaxed) {
        logging::info(format!(
            "chams: draw hook fired mesh_array={:#x} count={count}",
            mesh_array as usize
        ));
    }
    render_hook(
        ORIGINAL_DRAW.load(Ordering::Relaxed),
        false,
        descriptor,
        render_context,
        mesh_array,
        count,
        scene_view,
        scene_layer,
        draw_context,
        frame_stats,
    );
}

unsafe extern "C" fn animatable_hook(
    descriptor: *mut c_void,
    render_context: *mut c_void,
    mesh_array: *mut c_void,
    count: i32,
    scene_view: *mut c_void,
    scene_layer: *mut c_void,
    draw_context: *mut c_void,
    frame_stats: *mut c_void,
) {
    if !ANIMATABLE_HOOK_CALLED.swap(true, Ordering::Relaxed) {
        logging::info(format!(
            "chams: animatable hook fired mesh_array={:#x} count={count}",
            mesh_array as usize
        ));
    }
    if GENERATE_ACTIVE.load(Ordering::Acquire) {
        let original = ORIGINAL_ANIMATABLE.load(Ordering::Relaxed);
        if original == 0 {
            return;
        }
        let original: DrawArray = std::mem::transmute(original);
        original(
            descriptor,
            render_context,
            mesh_array,
            count,
            scene_view,
            scene_layer,
            draw_context,
            frame_stats,
        );
        return;
    }
    render_hook(
        ORIGINAL_ANIMATABLE.load(Ordering::Relaxed),
        true,
        descriptor,
        render_context,
        mesh_array,
        count,
        scene_view,
        scene_layer,
        draw_context,
        frame_stats,
    );
}

/// Rewrites the primitives appended by one `GeneratePrimitives` call.
unsafe fn rewrite_primitives(
    output: usize,
    start: i32,
    end: i32,
    max: i32,
    material: usize,
    color: [u8; 4],
    ranges: &[(usize, usize)],
) {
    if material == 0 || start < 0 || end <= start || end > max {
        return;
    }
    for index in start..end {
        let Some(mesh) = output.checked_add(index as usize * MESH_STRIDE) else {
            continue;
        };
        if !platform::contains_readable(ranges, mesh, MESH_STRIDE) {
            continue;
        }
        platform::write::<usize>(mesh + MESH_MATERIAL, material);
        if let Some(material2) = platform::read::<usize>(mesh + MESH_MATERIAL2) {
            if material2 != 0 {
                platform::write::<usize>(mesh + MESH_MATERIAL2, material);
            }
        }
        platform::write::<[u8; 4]>(mesh + MESH_COLOR, color);
    }
}

/// Hooks `GeneratePrimitives` (vtable slot 4). The engine appends the object's
/// primitives to a shared buffer and draws that buffer sorted by material, so
/// emitting the hidden pass first and the visible pass second keeps every
/// visible primitive on top of the hidden ones instead of interleaving passes
/// per body part like `DrawArray` does.
unsafe extern "C" fn generate_hook(
    this: *mut c_void,
    object: *mut c_void,
    a3: *mut c_void,
    buffer: *mut c_void,
) -> bool {
    let _hook = crate::runtime::HookCall::new();
    let original: GeneratePrimitives =
        std::mem::transmute(ORIGINAL_GENERATE.load(Ordering::Relaxed));
    if original as usize == 0 {
        return false;
    }
    if object.is_null() || buffer.is_null() {
        return original(this, object, a3, buffer);
    }
    if !TARGETS_ACTIVE.load(Ordering::Acquire) {
        return original(this, object, a3, buffer);
    }

    let ranges = platform::readable_ranges();
    let buffer_address = buffer as usize;
    if !platform::contains_readable(&ranges, buffer_address, 0x10) {
        return original(this, object, a3, buffer);
    }
    let Some(output) = (unsafe { platform::read::<usize>(buffer_address) }) else {
        return original(this, object, a3, buffer);
    };
    let Some(max) = (unsafe { platform::read::<i32>(buffer_address + 8) }) else {
        return original(this, object, a3, buffer);
    };
    if output == 0 || max <= 0 {
        return original(this, object, a3, buffer);
    }

    let Some(state) = STATE.get() else {
        return original(this, object, a3, buffer);
    };
    let targets = state
        .targets
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if targets.visible.is_empty() && targets.invisible.is_empty() {
        return original(this, object, a3, buffer);
    }

    let object_address = object as usize;
    let Some((visible, invisible)) =
        scene_colors(object_address, object_address, &targets, &ranges, true)
    else {
        return original(this, object, a3, buffer);
    };
    if visible.is_none() && invisible.is_none() {
        return original(this, object, a3, buffer);
    }

    GENERATE_ACTIVE.store(true, Ordering::Release);
    if !GENERATE_HOOK_CALLED.swap(true, Ordering::Relaxed) {
        logging::info(format!(
            "chams: generate hook fired object={object_address:#x} out={output:#x} max={max}"
        ));
    }

    let pair = state.materials[style_index(targets.style)];
    let Some(mut start) = (unsafe { platform::read::<i32>(buffer_address + 0xC) }) else {
        return original(this, object, a3, buffer);
    };
    if start < 0 || start >= max {
        return original(this, object, a3, buffer);
    }

    let mut handled = false;
    if let Some(color) = invisible {
        let before = start;
        if !original(this, object, a3, buffer) {
            return handled;
        }
        let after = (unsafe { platform::read::<i32>(buffer_address + 0xC) }).unwrap_or(before);
        let material = material_for(&targets, pair, color, true);
        unsafe { rewrite_primitives(output, before, after, max, material, color, &ranges) };
        start = after;
        handled = true;
    }
    if let Some(color) = visible {
        let before = start;
        if !original(this, object, a3, buffer) {
            return handled;
        }
        let after = (unsafe { platform::read::<i32>(buffer_address + 0xC) }).unwrap_or(before);
        let material = material_for(&targets, pair, color, false);
        unsafe { rewrite_primitives(output, before, after, max, material, color, &ranges) };
        handled = true;
    }
    if !handled {
        return original(this, object, a3, buffer);
    }
    true
}

fn mesh_colors(
    mesh: usize,
    targets: &Targets,
    ranges: &[(usize, usize)],
    animatable: bool,
) -> Option<(Option<[u8; 4]>, Option<[u8; 4]>)> {
    let scene_address = mesh.checked_add(MESH_SCENE_ANIMATABLE)?;
    if !platform::contains_readable(ranges, scene_address, std::mem::size_of::<usize>()) {
        return None;
    }
    let scene = unsafe { platform::read::<usize>(scene_address) }?;
    if scene == 0 {
        return None;
    }
    scene_colors(scene, mesh, targets, ranges, animatable)
}

fn scene_colors(
    scene: usize,
    mesh: usize,
    targets: &Targets,
    ranges: &[(usize, usize)],
    animatable: bool,
) -> Option<(Option<[u8; 4]>, Option<[u8; 4]>)> {
    let cached = targets.scenes.get(&scene).copied();
    let mut colors = cached.unwrap_or((None, None));
    if cached.is_some() && !SCENE_MATCH_LOGGED.swap(true, Ordering::Relaxed) {
        logging::info(format!(
            "chams: matched scene mesh={mesh:#x} scene={scene:#x} visible={} invisible={}",
            colors.0.is_some(),
            colors.1.is_some()
        ));
    }

    if colors.0.is_none() || colors.1.is_none() {
        let mut slots = [0u32; SCENE_OWNERS.len()];
        let mut resolved = [None; SCENE_OWNERS.len()];
        for (slot, offset) in SCENE_OWNERS.iter().copied().enumerate() {
            let Some(owner_address) = scene.checked_add(offset) else {
                continue;
            };
            if !platform::contains_readable(ranges, owner_address, std::mem::size_of::<u32>()) {
                continue;
            }
            let Some(handle) = (unsafe { platform::read::<u32>(owner_address) }) else {
                continue;
            };
            slots[slot] = handle;
            let entity = entity_from_handle(targets, handle, ranges);
            resolved[slot] = entity;

            let mut found = false;
            if let Some(found_colors) = handle_colors(targets, handle) {
                merge_colors(&mut colors, found_colors);
                found = true;
            }
            if let Some(found_colors) =
                entity.and_then(|entity| targets.entities.get(&entity).copied())
            {
                merge_colors(&mut colors, found_colors);
                found = true;
            }
            if offset == 0xB8 {
                if let Some(found_colors) = owner_colors(targets, handle, ranges) {
                    merge_colors(&mut colors, found_colors);
                    found = true;
                }
            }
            if found {
                let logged = if animatable {
                    ANIMATABLE_MATCH_LOGGED.swap(true, Ordering::Relaxed)
                } else {
                    MATCH_LOGGED.swap(true, Ordering::Relaxed)
                };
                if !logged {
                    logging::info(format!(
                        "chams: matched handle [{}] mesh={mesh:#x} scene={scene:#x} offset={offset:#x} owner={handle:#x} visible={} invisible={}",
                        if animatable { "animatable" } else { "draw" },
                        colors.0.is_some(),
                        colors.1.is_some()
                    ));
                }
            }
            if colors.0.is_some() && colors.1.is_some() {
                break;
            }
        }
        if colors.0.is_none() && colors.1.is_none() {
            let logged = if animatable {
                ANIMATABLE_OWNER_SLOTS_LOGGED.swap(true, Ordering::Relaxed)
            } else {
                OWNER_SLOTS_LOGGED.swap(true, Ordering::Relaxed)
            };
            if !logged {
                let samples: Vec<usize> = targets.entities.keys().take(4).copied().collect();
                logging::info(format!(
                    "chams: owner slots [{}] mesh={mesh:#x} scene={scene:#x} raw={slots:x?} resolved={resolved:x?} targets={samples:x?} entity_system={:#x} entity_list={:#x}",
                    if animatable { "animatable" } else { "draw" },
                    targets.entity_system,
                    targets.entity_list
                ));
            }
            return None;
        }
    }
    Some(colors)
}

fn merge_colors(
    colors: &mut (Option<[u8; 4]>, Option<[u8; 4]>),
    extra: (Option<[u8; 4]>, Option<[u8; 4]>),
) {
    if colors.0.is_none() {
        colors.0 = extra.0;
    }
    if colors.1.is_none() {
        colors.1 = extra.1;
    }
}

fn handle_colors(targets: &Targets, handle: u32) -> Option<(Option<[u8; 4]>, Option<[u8; 4]>)> {
    let visible = targets.visible.get(&handle).copied();
    let invisible = targets.invisible.get(&handle).copied();
    (visible.is_some() || invisible.is_some()).then_some((visible, invisible))
}

fn owner_colors(
    targets: &Targets,
    handle: u32,
    ranges: &[(usize, usize)],
) -> Option<(Option<[u8; 4]>, Option<[u8; 4]>)> {
    let mut entity = entity_from_handle(targets, handle, ranges)?;
    for _ in 0..4 {
        if let Some(colors) = targets.entities.get(&entity).copied() {
            return Some(colors);
        }
        let owner_address = entity.checked_add(ENTITY_OWNER)?;
        if !platform::contains_readable(ranges, owner_address, std::mem::size_of::<u32>()) {
            return None;
        }
        let owner_handle = unsafe { platform::read::<u32>(owner_address) }?;
        let owner = entity_from_handle(targets, owner_handle, ranges)?;
        if owner == entity {
            return None;
        }
        entity = owner;
    }
    None
}

fn entity_from_handle(targets: &Targets, handle: u32, ranges: &[(usize, usize)]) -> Option<usize> {
    let index = (handle & 0x7FFF) as usize;
    if index == 0 || index >= 0x7FFF || targets.entity_system == 0 || targets.entity_list <= 0 {
        return None;
    }
    let chunk_index = index / cs2::IDENTITIES_PER_CHUNK;
    if chunk_index >= cs2::ENTITY_CHUNKS {
        return None;
    }
    let list = targets
        .entity_system
        .checked_add(targets.entity_list as usize)?;
    if !platform::contains_readable(
        ranges,
        list,
        cs2::ENTITY_CHUNKS * std::mem::size_of::<usize>(),
    ) {
        return None;
    }
    let chunk = unsafe { platform::read_ptr(list + chunk_index * std::mem::size_of::<usize>()) }?;
    if !platform::contains_readable(
        ranges,
        chunk,
        cs2::IDENTITIES_PER_CHUNK * cs2::ENTITY_IDENTITY_SIZE,
    ) {
        return None;
    }
    let identity = chunk + (index % cs2::IDENTITIES_PER_CHUNK) * cs2::ENTITY_IDENTITY_SIZE;
    let entity = unsafe { platform::read_ptr(identity + cs2::IDENTITY_ENTITY) }?;
    platform::contains_readable(ranges, entity, ENTITY_READ_SPAN).then_some(entity)
}

fn entity_handle(entity: usize, ranges: &[(usize, usize)]) -> Option<u32> {
    let identity_address = entity.checked_add(ENTITY_IDENTITY)?;
    if !platform::contains_readable(ranges, identity_address, std::mem::size_of::<usize>()) {
        return None;
    }
    let identity = unsafe { platform::read::<usize>(identity_address) }?;
    if identity == 0 {
        return None;
    }
    let handle_address = identity.checked_add(cs2::IDENTITY_HANDLE)?;
    if !platform::contains_readable(ranges, handle_address, std::mem::size_of::<u32>()) {
        return None;
    }
    let handle = unsafe { platform::read::<u32>(handle_address) }?;
    if handle == cs2::INVALID_ENTITY_HANDLE || handle & 0x7FFF == 0 {
        return None;
    }
    Some(handle)
}

fn material_for(targets: &Targets, fallback: MaterialPair, color: [u8; 4], hidden: bool) -> usize {
    if targets.style == ChamsStyle::OtherModels {
        let key = [color[0], color[1], color[2]];
        if let Some(pair) = targets.wireframe.get(&key) {
            let material = if hidden { pair.hidden } else { pair.visible };
            if material != 0 {
                return material;
            }
        }
    }
    if hidden {
        fallback.hidden
    } else {
        fallback.visible
    }
}

fn style_index(style: ChamsStyle) -> usize {
    match style {
        ChamsStyle::Flat => 0,
        ChamsStyle::Metallic => 1,
        ChamsStyle::Glow => 2,
        ChamsStyle::Texture => 3,
        ChamsStyle::OtherModels => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wireframe_text_uses_colour_and_depth_flags() {
        let visible = wireframe_text([0x11, 0x22, 0x33], false);
        assert!(visible.starts_with("<!-- kv3 encoding:text"));
        assert!(visible.contains("g_vOverrideColor = [0.0667, 0.1333, 0.2000, 1.0]"));
        assert!(!visible.contains("F_NO_ZTEST"));
        assert!(visible.trim_end().ends_with('}'));

        let hidden = wireframe_text([255, 0, 0], true);
        assert!(hidden.contains("g_vOverrideColor = [1.0000, 0.0000, 0.0000, 1.0]"));
        assert!(hidden.contains("F_NO_ZTEST = 1"));
        assert!(hidden.contains("F_DISABLE_Z_BUFFERING = 1"));
    }
}
