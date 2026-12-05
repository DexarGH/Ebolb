//! Signatures used by the runtime.
//!
//! These are direct translations of the C++ `MemoryPatterns/<Platform>/*` and
//! `MemoryPatterns/PatternTypes/*` files. If the game updates and a pattern
//! breaks, compare with the upstream repository and update the strings
//! and offsets below. Every missing pattern is reported by name at startup.

use crate::pattern::PatternSpec;

pub use linux::*;

mod linux {
    use super::PatternSpec;

    // client.so
    pub const GLOBAL_VARS: PatternSpec =
        PatternSpec::new("8D ? ? ? ? ? 48 89 35 ? ? ? ? 48 89 ? ? C3")
            .add(9)
            .abs(4);
    pub const LOCAL_PLAYER_CONTROLLER: PatternSpec =
        PatternSpec::new("48 83 3D ? ? ? ? ? 0F 95 C0 C3")
            .add(3)
            .abs(5);
    pub const PLANTED_C4: PatternSpec =
        PatternSpec::new("80 BF ? ? ? ? 00 0F 84 ? ? ? ? 48 8B 05 ? ? ? ? 48")
            .add(16)
            .abs(4);
    pub const ENTITY_SYSTEM: PatternSpec = PatternSpec::new("4C 63 ? ? ? ? ? 48 89 1D ? ? ? ?")
        .add(10)
        .abs(4);
    pub const WORLD_TO_PROJECTION: PatternSpec = PatternSpec::new("01 4C 8D 05 ? ? ? ? 4C 89 EE")
        .add(4)
        .abs(4);
    /// Global variable holding the `CViewRender*` instance.
    pub const VIEW_RENDER: PatternSpec = PatternSpec::new("48 8D 05 ? ? ? ? 48 89 38 48 85")
        .add(3)
        .abs(4);

    // Input / CreateMove. The offsets file lists the Windows RVAs; these
    // signatures are extracted from the Linux `libclient.so` instead.
    /// `CCSGOInput::CreateMove`.
    pub const CCSGO_INPUT_CREATE_MOVE: PatternSpec = PatternSpec::new(
        "55 48 89 E5 41 57 41 56 41 55 41 54 53 48 81 EC 38 01 00 00 89 95 C4 FE FF FF 85 F6 74 12",
    );
    /// `GetCurrentSequence(controller)`.
    pub const GET_CURRENT_SEQUENCE: PatternSpec = PatternSpec::new(
        "55 48 89 E5 53 48 83 EC 08 48 8B 1D ? ? ? ? E8 ? ? ? ? 89 C6 31 C0 83 FE FF 0F 95 C0 48 89 DF 29 C6 E8",
    );
    /// `GetCUserCmdBySequenceNumber(controller, sequence)`.
    pub const GET_CUSER_CMD: PatternSpec = PatternSpec::new(
        "55 48 89 E5 41 54 4C 8B 25 ? ? ? ? 53 89 F3 E8 ? ? ? ? 83 F8 FF 89 C6 0F 95 C0 4C 89 E7 0F B6 C0 29 C6 E8",
    );

    // Entity system
    pub const ENTITY_LIST: PatternSpec =
        PatternSpec::new("4C 8D 6F ? 41 54 53 48 89 FB 48 83 EC ? 48 89 07 48")
            .add(3)
            .read_i8();
    pub const ENTITY_HEALTH: PatternSpec = PatternSpec::new("EC ? 8B ? ? ? ? ? 85 ? 7F ? 48")
        .add(4)
        .read();
    pub const ENTITY_LIFE_STATE: PatternSpec =
        PatternSpec::new("0F B6 97 ? ? ? ? 39 F2").add(3).read();
    pub const ENTITY_TEAM: PatternSpec =
        PatternSpec::new("? ? ? ? 02 48 8D 05 ? ? ? ? 74 ? 48").read();
    pub const ENTITY_ABS_ORIGIN: PatternSpec = PatternSpec::new("4C 8B ? E8 ? ? ? ? F3 0F 10 05")
        .add(4)
        .abs(4);

    // Player pawn / weapons
    pub const PLAYER_WEAPON_SERVICES: PatternSpec =
        PatternSpec::new("48 8B BE ? ? ? ? 48 8D 35 ? ? ? ? E8 ? ? ? ? 48 89 C2")
            .add(3)
            .read();
    pub const WEAPON_SERVICES_ACTIVE_WEAPON: PatternSpec =
        PatternSpec::new("09 D0 89 43 ? 48 85").add(4).read_i8();
    pub const PLAYER_CONTROLLER_PAWN_HANDLE: PatternSpec =
        PatternSpec::new("84 C0 75 ? 8B 8F ? ? ? ?").add(6).read();
    pub const PLAYER_CONTROLLER_HANDLE: PatternSpec =
        PatternSpec::new("D0 89 87 ? ? ? ? 48 8B 07").add(3).read();
    pub const PLAYER_COLOR_INDEX: PatternSpec =
        PatternSpec::new("E8 ? ? ? ? 84 C0 74 ? 8B 83 ? ? ? ? 48 8B")
            .add(11)
            .read();

    // Scene objects (model glow)
    /// `C_BaseEntity::m_pRenderComponent`.
    pub const ENTITY_RENDER_COMPONENT: PatternSpec =
        PatternSpec::new("49 8B BC 24 ? ? ? ? 48 85 FF 74 ? 8B 47")
            .add(4)
            .read();
    /// `CRenderComponent::sceneObjectUpdaters` (`mov rax, [rdi+disp8]`).
    pub const SCENE_OBJECT_UPDATERS: PatternSpec =
        PatternSpec::new("? ? ? 48 8B 47 ? 48 63 F6 48 8B 34")
            .add(6)
            .read_i8();
    /// `SceneObjectUpdaterHandle_t::sceneObject` (`mov rax, [rsi+disp8]`).
    pub const SCENE_OBJECT_UPDATER: PatternSpec =
        PatternSpec::new("74 ? 48 8B 46 ? C3").add(5).read_i8();
    /// `CSceneObject::attributes` (`mov r10, [r14+disp32]`).
    pub const SCENE_OBJECT_ATTRIBUTES: PatternSpec =
        PatternSpec::new("74 ? 4D 8B A6 ? ? ? ? 4D").add(5).read();
    /// `CSceneObject::m_nRenderableFlags` (`mov rdx, [r12+disp8]`).
    pub const SCENE_OBJECT_RENDERABLE_FLAGS: PatternSpec =
        PatternSpec::new("49 8B 54 24 ? 48 89 D0").add(4).read_i8();
    /// Global `CSceneSystem*` (RIP-relative displacement before the test).
    pub const SCENE_SYSTEM: PatternSpec =
        PatternSpec::new("? ? ? ? F6 84 02 ? ? ? ? ? 75 ? 66").abs(4);
    /// `CSceneSystem::AllocateAttributeList`.
    pub const ALLOCATE_ATTRIBUTE_LIST: PatternSpec =
        PatternSpec::new("55 BF ? ? ? ? 48 89 E5 41 55 41 54 49");
    /// `SetSceneObjectAttributeFloat4` (Linux ABI: two packed `double`s).
    pub const SET_SCENE_OBJECT_ATTRIBUTE: PatternSpec =
        PatternSpec::new("55 66 0F 6E D6 48 89 E5 53 48");

    // Carried C4
    pub const C4_IS_PLANTING: PatternSpec =
        PatternSpec::new("? ? ? ? 00 75 ? 48 63 87 ? ? ? ? 48").read();
    pub const C4_ARMING_END: PatternSpec =
        PatternSpec::new("? ? ? ? 00 00 00 00 66 89 ? ? ? ? ? 48 89 83 ? ? ? ? C6").read();

    // Planted C4
    pub const BOMB_SITE: PatternSpec =
        PatternSpec::new("? ? ? ? 41 B9 FF FF FF FF 66 0F EF C0 4C").read();
    pub const BOMB_TICKING: PatternSpec =
        PatternSpec::new("EC ? ? ? ? 80 BF ? ? ? ? 00 0F 84 ? ? ? ? 80 BF")
            .add(7)
            .read();
    pub const BOMB_BLOW_TIME: PatternSpec =
        PatternSpec::new("? ? ? ? F3 0F 5C C1 0F 2F E0 0F 87 ? ? ? ? ? 8B").read();
    pub const BOMB_DEFUSER: PatternSpec = PatternSpec::new("41 8B BE ? ? ? ? 45 8B").add(3).read();
    pub const BOMB_DEFUSE_END: PatternSpec = PatternSpec::new("74 ? F3 0F 10 80 ? ? ? ? 4C")
        .add(6)
        .read();

    // Night mode
    /// `C_EnvSky::ForceUpdateSkybox` — the client method that rebuilds the
    /// cached skybox render state from the entity's material, tint and
    /// brightness.
    ///
    /// A raw write to `m_vTintColor`/`m_flBrightnessScale` only changes the
    /// entity's datatable; the renderer keeps drawing the cached state until
    /// this runs (advancedfx's `mirv_sky` calls it, cs2-internal calls the
    /// equivalent by signature). Bytes are the head of the Linux client
    /// function: `push rbp; mov rbp, rsp; push r15..rbx; mov rbx, rdi;
    /// sub rsp, 0xd8; cmpq $0, 0x1020(rdi)` (the material handle check).
    pub const NIGHT_SKYBOX_UPDATE: PatternSpec = PatternSpec::new(
        "55 48 89 E5 41 57 41 56 41 55 41 54 53 48 89 FB 48 81 EC D8 00 00 00 48 83 BF 20 10 00 00 00",
    );
}
