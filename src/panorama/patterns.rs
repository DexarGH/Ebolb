//! Panorama signatures for the live CS2 client.
//!
//! Only the small surface the Rust UI needs is resolved here: the global
//! `CUIEngine`, the main-menu/HUD panel globals, `RunScript`/`MakeSymbol`, and
//! the `CUIPanel` attribute vtable slots. Panels themselves are created and
//! styled by injected Panorama JavaScript, so no style-property VMTs, object
//! constructors or allocators are needed.

use crate::pattern::{self, PatternSpec, Resolved};
use crate::platform::{self, Module};

const UI_ENGINE_POINTER: PatternSpec =
    PatternSpec::new("48 89 3D ? ? ? ? E8 ? ? ? ? 48 8B 3D ? ? ? ? E8 ? ? ? ? 48")
        .add(3)
        .abs(4);
const MAIN_MENU_PANEL_POINTER: PatternSpec =
    PatternSpec::new("E5 53 48 83 EC ? 48 8D 1D ? ? ? ? 48 8B 03 48 8B 78 ? 48 8B")
        .add(9)
        .abs(4);
const HUD_PANEL_POINTER: PatternSpec = PatternSpec::new("05 ? ? ? ? 48 85 C0 0F 84 ? ? ? ? 40")
    .add(1)
    .abs(4);

const RUN_SCRIPT: PatternSpec =
    PatternSpec::new("55 48 8D 05 ? ? ? ? 48 89 E5 41 57 49 89 ? 41 56 48 8D 3D ? ? ? ? 4D 89 C6");
const MAKE_SYMBOL: PatternSpec =
    PatternSpec::new("48 85 ? 0F 84 ? ? ? ? 55 48 89 E5 41 57 41 56 41 55 41 54 53 48 89 F3 48 83");

const GET_ATTRIBUTE_STRING: PatternSpec =
    PatternSpec::new("FF 90 ? ? ? ? 48 8D BD ? ? ? ? 48 89 85")
        .add(2)
        .read();
const SET_ATTRIBUTE_STRING: PatternSpec =
    PatternSpec::new("FF 90 ? ? ? ? 44 8B ? ? ? ? ? 4D 8B 3C 24 45 85")
        .add(2)
        .read();
const PANEL_FLAGS: PatternSpec = PatternSpec::new("3E 41 F6 87 ? ? ? ?").add(4).read();

/// Addresses and table offsets resolved once before the game-thread hook runs.
#[derive(Clone, Copy, Debug)]
pub struct PanoramaOffsets {
    /// `CUIEngine**`: the global variable that stores the UI engine pointer.
    pub ui_engine_global: usize,
    /// `CPanel2D**` for the main menu root.
    pub main_menu_global: usize,
    /// `CPanel2D**` for the in-game HUD root.
    pub hud_global: usize,
    pub run_script: usize,
    pub make_symbol: usize,
    /// Vtable byte offset of `CUIPanel::getAttributeString`.
    pub get_attribute_string: usize,
    /// Vtable byte offset of `CUIPanel::setAttributeString`.
    pub set_attribute_string: usize,
    /// Byte offset of the `CUIPanel` flags field.
    pub panel_flags: usize,
}

impl PanoramaOffsets {
    /// Resolves every signature against the currently loaded modules.
    ///
    /// This is cheap enough to retry while the game is still loading, and it
    /// is deliberately done off the game thread by the runtime.
    pub fn resolve() -> Result<Self, String> {
        let client = platform::find_module("libclient.so")
            .ok_or_else(|| "libclient.so is not loaded".to_owned())?;
        let panorama = platform::find_module("libpanorama.so")
            .ok_or_else(|| "libpanorama.so is not loaded".to_owned())?;

        Ok(Self {
            ui_engine_global: address(&client, &UI_ENGINE_POINTER, "UiEnginePointer")?,
            main_menu_global: address(&client, &MAIN_MENU_PANEL_POINTER, "MainMenuPanelPointer")?,
            hud_global: address(&client, &HUD_PANEL_POINTER, "HudPanelPointer")?,
            run_script: address(&panorama, &RUN_SCRIPT, "RunScript")?,
            make_symbol: address(&panorama, &MAKE_SYMBOL, "MakeSymbol")?,
            get_attribute_string: offset(&client, &GET_ATTRIBUTE_STRING, "GetAttributeString")?,
            set_attribute_string: offset(&client, &SET_ATTRIBUTE_STRING, "SetAttributeString")?,
            panel_flags: offset(&panorama, &PANEL_FLAGS, "OffsetToPanelFlags")?,
        })
    }
}

fn address(module: &Module, spec: &PatternSpec, name: &str) -> Result<usize, String> {
    match pattern::resolve(module, spec) {
        Ok(Resolved::Address(address)) if address != 0 => Ok(address),
        Ok(other) => Err(format!("{name}: unexpected result {other:?}")),
        Err(error) => Err(format!("{name}: {error}")),
    }
}

fn offset(module: &Module, spec: &PatternSpec, name: &str) -> Result<usize, String> {
    match pattern::resolve(module, spec) {
        Ok(Resolved::Offset(value)) if value > 0 => Ok(value as usize),
        Ok(other) => Err(format!("{name}: unexpected result {other:?}")),
        Err(error) => Err(format!("{name}: {error}")),
    }
}
