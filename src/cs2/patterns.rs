//! Signatures used by the runtime.
//!
//! These are direct translations of the C++ `MemoryPatterns/<Platform>/*` and
//! `MemoryPatterns/PatternTypes/*` files. If the game updates and a pattern
//! breaks, compare with the upstream Osiris repository and update the strings
//! and offsets below. Every missing pattern is reported by name at startup.

use crate::pattern::PatternSpec;

#[cfg(target_os = "linux")]
pub use linux::*;

#[cfg(windows)]
pub use windows::*;

#[cfg(target_os = "linux")]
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

    // Entity system
    pub const ENTITY_LIST: PatternSpec =
        PatternSpec::new("4C 8D 6F ? 41 54 53 48 89 FB 48 83 EC ? 48 89 07 48")
            .add(3)
            .read();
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
        PatternSpec::new("09 D0 89 43 ? 48 85").add(4).read();
    pub const PLAYER_CONTROLLER_PAWN_HANDLE: PatternSpec =
        PatternSpec::new("84 C0 75 ? 8B 8F ? ? ? ?").add(6).read();
    pub const PLAYER_CONTROLLER_HANDLE: PatternSpec =
        PatternSpec::new("D0 89 87 ? ? ? ? 48 8B 07").add(3).read();
    pub const PLAYER_COLOR_INDEX: PatternSpec =
        PatternSpec::new("E8 ? ? ? ? 84 C0 74 ? 8B 83 ? ? ? ? 48 8B")
            .add(11)
            .read();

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
}

#[cfg(windows)]
mod windows {
    use super::PatternSpec;

    // client.dll
    pub const GLOBAL_VARS: PatternSpec = PatternSpec::new("48 8B 05 ? ? ? ? 0F 57 C0 8B 48")
        .add(3)
        .abs(4);
    pub const LOCAL_PLAYER_CONTROLLER: PatternSpec =
        PatternSpec::new("48 83 3D ? ? ? ? 00 0F 95").add(3).abs(5);
    pub const PLANTED_C4: PatternSpec = PatternSpec::new("8B 0E 48 8B 1D ? ? ? ?").add(5).abs(4);
    pub const ENTITY_SYSTEM: PatternSpec =
        PatternSpec::new("48 89 ? ? ? ? ? 4C 63 ? ? ? ? ? 44 3B ? ? ? ? ? 0F")
            .add(3)
            .abs(4);
    pub const WORLD_TO_PROJECTION: PatternSpec = PatternSpec::new("48 8D 0D ? ? ? ? 48 C1 E0 06")
        .add(3)
        .abs(4);
    /// Global variable holding the `CViewRender*` instance.
    pub const VIEW_RENDER: PatternSpec = PatternSpec::new("48 89 05 ? ? ? ? 48 8B C8 48 85 C0")
        .add(3)
        .abs(4);

    pub const ENTITY_LIST: PatternSpec =
        PatternSpec::new("48 8D ? ? E8 ? ? ? ? 8D 85").add(3).read();
    pub const ENTITY_HEALTH: PatternSpec = PatternSpec::new("01 48 8B D9 ? ? C7 81 ? ? ? ?")
        .add(8)
        .read();
    pub const ENTITY_LIFE_STATE: PatternSpec =
        PatternSpec::new("0F B6 81 ? ? ? ? 3B C2").add(3).read();
    pub const ENTITY_TEAM: PatternSpec =
        PatternSpec::new("44 0F B6 89 ? ? ? ? 41 3B").add(4).read();
    pub const ENTITY_ABS_ORIGIN: PatternSpec =
        PatternSpec::new("F8 ? 75 ? E8 ? ? ? ? F3").add(5).abs(4);

    pub const PLAYER_WEAPON_SERVICES: PatternSpec =
        PatternSpec::new("48 8B 88 ? ? ? ? 48 8D 15 ? ? ? ? E8 ? ? ? ? 48")
            .add(3)
            .read();
    pub const WEAPON_SERVICES_ACTIVE_WEAPON: PatternSpec =
        PatternSpec::new("C0 0F 85 ? ? ? ? 8B 4F ? 83")
            .add(9)
            .read();
    pub const PLAYER_CONTROLLER_PAWN_HANDLE: PatternSpec =
        PatternSpec::new("0F B6 81 ? ? ? ? 84 C0 75 ? 8B ? ? ? ? ?")
            .add(13)
            .read();
    pub const PLAYER_CONTROLLER_HANDLE: PatternSpec =
        PatternSpec::new("8B 8B ? ? ? ? 44 88 7C").add(2).read();
    pub const PLAYER_COLOR_INDEX: PatternSpec =
        PatternSpec::new("74 08 8B ? ? ? ? ? EB 05").add(4).read();

    pub const C4_IS_PLANTING: PatternSpec =
        PatternSpec::new("? ? ? ? 00 74 ? F3 0F 10 05 ? ? ? ? C3").read();
    pub const C4_ARMING_END: PatternSpec = PatternSpec::new("05 ? ? ? ? F3 0F 11 87 ? ? ? ? 44 38")
        .add(9)
        .read();

    pub const BOMB_SITE: PatternSpec = PatternSpec::new("41 0F 2F C2 0F 86 ? ? ? ? 8B ? ? ? ? ?")
        .add(12)
        .read();
    pub const BOMB_TICKING: PatternSpec =
        PatternSpec::new("44 38 ? ? ? ? ? 74 ? 49 8B ? E8 ? ? ? ? 83")
            .add(3)
            .read();
    pub const BOMB_BLOW_TIME: PatternSpec = PatternSpec::new("F3 0F 10 87 ? ? ? ? F3 0F 11 06")
        .add(4)
        .read();
    pub const BOMB_DEFUSER: PatternSpec =
        PatternSpec::new("EC ? ? ? ? 48 8B ? E8 ? ? ? ? 8B ? ? ? ? ? 45 33 ? 4C")
            .add(15)
            .read();
    pub const BOMB_DEFUSE_END: PatternSpec = PatternSpec::new("8D 3D ? ? ? ? 48 8D 8B ? ? ? ?")
        .add(9)
        .read();
}
