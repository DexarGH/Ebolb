//! Signatures used by the runtime.
//!
//! These are direct translations of the C++ `MemoryPatterns/<Platform>/*` and
//! `MemoryPatterns/PatternTypes/*` files. If the game updates and a pattern
//! breaks, compare with the upstream repository and update the strings
//! and offsets below. Every missing pattern is reported by name at startup.

use crate::core::pattern::PatternSpec;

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
    /// `C_CSPlayerPawn::sceneObjectUpdaterHandle` (pointer to the handle whose
    /// `updaterFunction` is swapped by model glow).
    pub const PLAYER_SCENE_OBJECT_UPDATER_HANDLE: PatternSpec =
        PatternSpec::new("89 83 ? ? ? ? 48 8B BB ? ? ? ? 48 8B")
            .add(2)
            .read();

    // Particles
    /// The single `call` to the `CParticleCollection` submit routine inside
    /// `libparticles.so`'s recursive render walk.
    ///
    /// `mov -0x34(%rbp),%ecx; mov %r15,%rdx; mov %r13,%rsi; mov %r12,%rdi;
    /// call rel32`. The call site is patched, not the callee prologue, so the
    /// original body stays intact and no instruction needs relocating. `add`
    /// points at the `E8` opcode.
    pub const PARTICLE_RENDER_CALL: PatternSpec =
        PatternSpec::new("8B 4D CC 4C 89 FA 4C 89 EE 4C 89 E7 E8 ? ? ? ? 41 80 7D 3C").add(12);

    // Scene objects (chams)
    /// `CAggregateSceneObjectDesc::DrawArray` in `libscenesystem.so`.
    pub const SCENE_DRAW_ARRAY: PatternSpec = PatternSpec::new(
        "55 48 89 E5 41 57 41 56 41 55 41 54 4C 63 E1 53 48 81 EC ? ? ? ? 48 89 BD ? ? ? ? 48 8B 45 10 48 89 B5 ? ? ? ? 4C 89 85 ? ? ? ? 4C 89 8D ? ? ? ? 45 85 E4",
    );
    /// `C_BaseEntity::m_pRenderComponent`.
    pub const ENTITY_RENDER_COMPONENT: PatternSpec =
        PatternSpec::new("49 8B BC 24 ? ? ? ? 48 85 FF 74 ? 8B 47")
            .add(4)
            .read();
    /// `CRenderComponent::sceneObjectUpdaters` (`CUtlVector` size field).
    ///
    /// The vector starts at `CRenderComponent + disp8`: its size is at +0x00,
    /// its data pointer at +0x08, so the pattern must read the first byte of
    /// `cmp disp8(%rdi), %esi`, not the following `mov`.
    pub const SCENE_OBJECT_UPDATERS: PatternSpec =
        PatternSpec::new("3B 77 ? 7D ? 48 8B 47 ? 48 63 F6 48 8B 34")
            .add(2)
            .read_i8();
    /// `SceneObjectUpdaterHandle_t::sceneObject` (`mov rax, [rsi+disp8]`).
    pub const SCENE_OBJECT_UPDATER: PatternSpec =
        PatternSpec::new("74 ? 48 8B 46 ? C3").add(5).read_i8();
    /// `CSceneObject::attributes` (`mov rcx, [r14+disp32]`).
    pub const SCENE_OBJECT_ATTRIBUTES: PatternSpec =
        PatternSpec::new("49 8B 8E ? ? ? ? 48 85 C9 0F 84")
            .add(3)
            .read();
    /// `CSceneObject::m_nRenderableFlags` (`mov rax, [rax+disp8]` + `bt`).
    pub const SCENE_OBJECT_RENDERABLE_FLAGS: PatternSpec =
        PatternSpec::new("48 8B 40 ? 48 0F BA E0 32")
            .add(3)
            .read_i8();
    /// Global `CSceneSystem*` (RIP-relative `lea` before the vtable call).
    pub const SCENE_SYSTEM: PatternSpec =
        PatternSpec::new("48 8D 05 ? ? ? ? 4C 89 F6 48 8B 38 48 8B 07 FF 90 E8 03 00 00")
            .add(3)
            .abs(4);
    /// `SetSceneObjectAttributeFloat4` (Linux ABI: two packed `double`s).
    pub const SET_SCENE_OBJECT_ATTRIBUTE: PatternSpec =
        PatternSpec::new("55 66 0F 6E D6 48 89 E5 53 48");

    // Carried C4
    pub const C4_IS_PLANTING: PatternSpec =
        PatternSpec::new("? ? ? ? 00 75 ? 48 63 87 ? ? ? ? 48").read();
    pub const C4_ARMING_END: PatternSpec =
        PatternSpec::new("? ? ? ? 00 00 00 00 66 89 ? ? ? ? ? 48 89 83 ? ? ? ? C6").read();

    // Bomb info (round timer / plant alert). Ported from Osiris' Linux
    // `GameRulesPatternsLinux.h` and `PlayerResourcePatternsLinux.h`.
    pub const GAME_RULES: PatternSpec = PatternSpec::new("FF 53 ? 48 83 3D ? ? ? ? 00 74")
        .add(6)
        .abs(5);
    pub const ROUND_START_TIME: PatternSpec = PatternSpec::new("44 8B 67 ? 44 89 E0 F7 D0")
        .add(3)
        .read_i8();
    pub const ROUND_RESTART_TIME: PatternSpec = PatternSpec::new("F3 0F 10 50 ? 0F 2F C8 44")
        .add(4)
        .read_i8();
    pub const ROUND_LENGTH: PatternSpec = PatternSpec::new("0F 2A 43 ? 48 8B 5D").add(3).read_i8();
    pub const ROUND_WIN_STATUS: PatternSpec = PatternSpec::new("B8 ? ? ? ? 00 0F 85 ? ? ? ? BA")
        .add(1)
        .read();
    pub const PLAYER_RESOURCE: PatternSpec = PatternSpec::new("C5 48 8D 05 ? ? ? ? 48 83 38 00 0F")
        .add(4)
        .abs(4);
    pub const BOMBSITE_A_CENTER: PatternSpec =
        PatternSpec::new("E8 ? ? ? ? 66 0F D6 45 ? F3 0F 11 4D ? 4C 8D 6D")
            .add(1)
            .abs(4);
    pub const BOMBSITE_B_CENTER: PatternSpec =
        PatternSpec::new("01 4C 89 EF E8 ? ? ? ? 66").add(5).abs(4);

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
    /// Loose variant of [`NIGHT_SKYBOX_UPDATE`]: a game update can change the
    /// pushed registers or the stack size, but the material-handle check on
    /// `0x1020(%rdi)` stays. Without this fallback the sky tint and the sky
    /// material selection silently do nothing after such an update.
    pub const NIGHT_SKYBOX_UPDATE_FALLBACK: PatternSpec = PatternSpec::new(
        "55 48 89 E5 41 ? 41 ? 41 ? 41 ? 53 48 89 FB 48 81 EC ? ? ? ? 48 83 BF 20 10 00 00 00",
    );
}
