//! Signatures for the Dear ImGui copy statically linked into
//! `libscenesystem.so`.
//!
//! The in-game menu (`crate::ui::input`) calls five ImGui entry points and
//! reads the `GImGui` context pointer. All six addresses used to be hardcoded;
//! they now come from `dumper/offsets.txt` (kind `imgui_address`) and are
//! embedded by `build.rs`. The constants in `ingame_ui` stay as a fallback for
//! builds without an ImGui section in the dump.
//!
//! Every pattern below matches exactly once in the current Linux build
//! (verified against libscenesystem.so of the 2026-11-16 game build).

use crate::core::pattern::PatternSpec;

use super::{SpecEntry, IMGUI_DUMPED};

pub const MODULE: &str = "libscenesystem.so";

/// Every ImGui lookup the runtime needs, in resolution order.
pub const SPECS: &[SpecEntry] = &[
    SpecEntry {
        name: "gimgu",
        spec: GIMGUI,
    },
    SpecEntry {
        name: "render",
        spec: RENDER,
    },
    SpecEntry {
        name: "foreground_draw_list",
        spec: FOREGROUND_DRAW_LIST,
    },
    SpecEntry {
        name: "add_rect",
        spec: ADD_RECT,
    },
    SpecEntry {
        name: "add_text",
        spec: ADD_TEXT,
    },
    SpecEntry {
        name: "is_key_pressed",
        spec: IS_KEY_PRESSED,
    },
];

/// `ImGuiContext* GImGui`.
///
/// Anchored on the load in `ImGui::Render`; resolves the RIP-relative global.
pub const GIMGUI: PatternSpec = PatternSpec::new("4C 8B 2D ? ? ? ? 41 8B 45 04")
    .add(3)
    .abs(4);

/// `ImGui::Render()`, the function the render hook detours.
pub const RENDER: PatternSpec =
    PatternSpec::new("55 48 89 E5 41 57 41 56 41 55 41 54 53 48 83 EC 48 4C 8B 2D ? ? ? ?");

/// `ImGui::GetForegroundDrawList(ImGuiContext*)`.
///
/// `GetBackgroundDrawList` has an identical prologue; the `0xB8` draw-list
/// offset (vs `0xB0`) makes this signature unique.
pub const FOREGROUND_DRAW_LIST: PatternSpec = PatternSpec::new(
    "55 48 89 E5 41 55 41 54 53 48 89 FB 48 83 EC 18 4C 8B 2D ? ? ? ? 48 85 FF 0F 84 ? ? ? ? \
     4C 8B A3 B8 00 00 00",
);

/// `ImDrawList::AddRect(p_min, p_max, col, rounding, flags, thickness)`.
///
/// The alpha early-out, the saved thickness in `xmm1` and the two `PathRect`
/// constants (0.5/1.0) identify it; `0x6b2dd0` (used before) was the middle of
/// an unrelated vector helper.
pub const ADD_RECT: PatternSpec = PatternSpec::new(
    "81 F9 FF FF FF 00 0F 86 ? ? ? ? 55 48 89 E5 41 56 66 41 0F 7E CE 41 54 41 89 CC 53 48 89 \
     FB 48 83 EC 18",
);

/// `ImDrawList::AddText(font, font_size, pos, col, begin, end, wrap, clip)`.
pub const ADD_TEXT: PatternSpec =
    PatternSpec::new("55 48 89 F8 48 89 F7 48 89 D6 48 89 E5 48 83 EC 10 48 8B 55 10 4D 39 C8");

/// `ImGui::IsKeyPressed(ImGuiKey, bool repeat)`.
pub const IS_KEY_PRESSED: PatternSpec = PatternSpec::new("48 8B 0D ? ? ? ? F7 C7 00 F0 00 00 74");

/// A resolved ImGui address embedded at build time, relative to the module
/// base of [`MODULE`].
pub fn dumped(name: &str) -> Option<usize> {
    IMGUI_DUMPED
        .iter()
        .find(|(entry, value)| *entry == name && *value > 0)
        .map(|(_, value)| *value as usize)
}

/// Dumped address relative to the module base, or `fallback`.
pub fn rva(name: &str, fallback: usize) -> usize {
    dumped(name).unwrap_or(fallback)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_imgui_signature_is_listed_once() {
        let mut names: Vec<&str> = SPECS.iter().map(|entry| entry.name).collect();
        names.sort_unstable();
        let count = names.len();
        names.dedup();
        assert_eq!(names.len(), count);
        assert!(count > 0);
    }

    #[test]
    fn embedded_imgui_dump_is_complete_when_present() {
        // A dump without the ImGui section is fine (the constants in
        // `ingame_ui` are used); a partial section must not be.
        if IMGUI_DUMPED.is_empty() {
            return;
        }
        for entry in SPECS {
            assert!(
                dumped(entry.name).is_some(),
                "missing imgui address '{}' in the dump",
                entry.name
            );
        }
    }
}
