//! Panorama signatures for the live CS2 client.
//!
//! The bridge creates the overlay menu and simple HUD elements from injected
//! Panorama JavaScript, and it also builds the bomb HUD panels natively, like
//! Osiris does. This module resolves the native surface: panel constructors,
//! the CUIPanel vtable slots, style-property symbols and their vtables, and the
//! game allocator used to place `CLabel`/`CImagePanel` objects.

use std::fs;

use crate::core::logging;
use crate::core::pattern::{self, PatternSpec, Resolved};
use crate::core::platform::{self, Module};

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

const PANEL_CONSTRUCTOR: PatternSpec = PatternSpec::new(
    "55 48 89 E5 41 55 49 89 FD BF ? ? ? ? 41 54 49 89 F4 53 48 83 EC ? E8 ? ? ? ? 4C 89 E9",
);
const SET_VISIBLE: PatternSpec = PatternSpec::new("48 8B 07 FF 90 ? ? ? ? 4C 89 F6 48 89 DF E8")
    .add(5)
    .read();
const SET_PARENT: PatternSpec = PatternSpec::new("48 8B 90 ? ? ? ? 48 85 F6 74 16")
    .add(3)
    .read();
const CHILD_PANELS_VECTOR: PatternSpec = PatternSpec::new("A8 ? 0F 85 ? ? ? ? 8B ? ? 85 D2")
    .add(10)
    .read_i8();
const PANEL_CLASSES_VECTOR: PatternSpec = PatternSpec::new("97 ? ? ? ? 85 D2 7E ? 48 8B 87")
    .add(1)
    .read();
const PANEL_STYLE: PatternSpec = PatternSpec::new("67 ? 53 48 83").add(1).read_i8();
const PARENT_WINDOW: PatternSpec = PatternSpec::new("? 48 85 D2 74 ? 48 89 53").read_i8();
const PANEL_ID: PatternSpec = PatternSpec::new("50 ? ? 83 ? ? 00 0F 84 ? ? ? ? ? 8D")
    .add(5)
    .read_i8();
const PANEL_HANDLE: PatternSpec = PatternSpec::new("48 8B 86 ? ? ? ? C3").add(3).read();

const SET_LABEL_TEXT: PatternSpec = PatternSpec::new("0F 85 ? ? ? ? 45 31 C0 31 C9 E8 ? ? ? ?")
    .add(12)
    .abs(4);
const LABEL_CONSTRUCTOR: PatternSpec =
    PatternSpec::new("EC ? E8 ? ? ? ? 48 8D 15 ? ? ? ? 48 89 DE 48 89 C7 49 89 C4 E8 ? ? ? ?")
        .add(24)
        .abs(4);
const LABEL_SIZE: PatternSpec =
    PatternSpec::new("? ? ? ? 48 83 EC ? E8 ? ? ? ? 48 8D 15 ? ? ? ? 48 89 DE").read();

const SET_IMAGE: PatternSpec = PatternSpec::new(
    "55 48 89 E5 41 57 49 89 F7 41 56 49 89 D6 41 55 41 54 49 89 CC 53 48 89 FB 48 83",
);
const IMAGE_CONSTRUCTOR: PatternSpec =
    PatternSpec::new("D2 48 89 C7 48 89 85 ? ? ? ? E8 ? ? ? ? ? 8B ? ? ? ? ? ? 8D BD")
        .add(12)
        .abs(4);
const IMAGE_SIZE: PatternSpec =
    PatternSpec::new("E9 ? ? ? ? BF ? ? ? ? ? 89 ? ? ? ? ? E8 ? ? ? ? 48 8B B5 ? ? ? ? 31")
        .add(6)
        .read();
const IMAGE_PROPERTIES: PatternSpec =
    PatternSpec::new("? 48 85 D2 48 0F 44 D0 48 85 F6 48 0F 44 F0 E8 ? ? ? ? E9").read_i8();

const SET_STYLE_PROPERTY: PatternSpec = PatternSpec::new("DF 31 D2 E8 ? ? ? ? 48 8B").add(4).abs(4);
const STYLE_SYMBOLS: PatternSpec = PatternSpec::new("4C 8D 3D ? ? ? ? 44 0F").add(3).abs(4);
const STYLE_SYMBOL_CONSTRUCTOR: PatternSpec = PatternSpec::new(
    "55 48 89 E5 41 57 41 56 41 55 41 89 D5 41 54 49 89 FC 53 48 89 F3 48 83 EC 48 C6 07 FF",
);
const GET_PANEL_FROM_HANDLE: PatternSpec = PatternSpec::new("8B 16 31 C9");
const UI_SCALE_FACTOR: PatternSpec = PatternSpec::new("F3 0F 11 47 ? 66 83").add(4).read_i8();
const MEM_ALLOC_OFFSET: PatternSpec = PatternSpec::new("04 00 00 00 49 8B 3C 24 48 8B 07 FF 50 ?")
    .add(13)
    .read_i8();
const ON_DELETE_PANEL: PatternSpec =
    PatternSpec::new("48 85 F6 0F 84 ? ? ? ? 55 48 89 E5 41 56 41 55 41 54 49 89 FC");

/// Signatures resolved in `libclient.so`.
pub const CLIENT_SPECS: &[(&str, PatternSpec)] = &[
    ("ui_engine_pointer", UI_ENGINE_POINTER),
    ("main_menu_panel_pointer", MAIN_MENU_PANEL_POINTER),
    ("hud_panel_pointer", HUD_PANEL_POINTER),
    ("get_attribute_string", GET_ATTRIBUTE_STRING),
    ("set_attribute_string", SET_ATTRIBUTE_STRING),
    ("panel_constructor", PANEL_CONSTRUCTOR),
    ("set_visible", SET_VISIBLE),
    ("set_parent", SET_PARENT),
    ("set_label_text", SET_LABEL_TEXT),
    ("label_constructor", LABEL_CONSTRUCTOR),
    ("label_size", LABEL_SIZE),
    ("set_image", SET_IMAGE),
    ("image_constructor", IMAGE_CONSTRUCTOR),
    ("image_size", IMAGE_SIZE),
    ("image_properties", IMAGE_PROPERTIES),
    ("mem_alloc_offset", MEM_ALLOC_OFFSET),
];

/// Signatures resolved in `libpanorama.so`.
pub const PANORAMA_SPECS: &[(&str, PatternSpec)] = &[
    ("run_script", RUN_SCRIPT),
    ("make_symbol", MAKE_SYMBOL),
    ("panel_flags", PANEL_FLAGS),
    ("child_panels_vector", CHILD_PANELS_VECTOR),
    ("panel_classes_vector", PANEL_CLASSES_VECTOR),
    ("panel_style", PANEL_STYLE),
    ("parent_window", PARENT_WINDOW),
    ("panel_id", PANEL_ID),
    ("panel_handle", PANEL_HANDLE),
    ("set_style_property", SET_STYLE_PROPERTY),
    ("style_symbols", STYLE_SYMBOLS),
    ("style_symbol_constructor", STYLE_SYMBOL_CONSTRUCTOR),
    ("get_panel_from_handle", GET_PANEL_FROM_HANDLE),
    ("ui_scale_factor", UI_SCALE_FACTOR),
    ("on_delete_panel", ON_DELETE_PANEL),
];

/// Style-property indices. The order matches [`STYLE_TYPE_NAMES`].
pub const STYLE_WIDTH: usize = 0;
pub const STYLE_HEIGHT: usize = 1;
pub const STYLE_POSITION: usize = 2;
pub const STYLE_ALIGN: usize = 3;
pub const STYLE_FLOW_CHILDREN: usize = 4;
pub const STYLE_FONT: usize = 5;
pub const STYLE_MIX_BLEND_MODE: usize = 6;
pub const STYLE_TEXT_ALIGN: usize = 7;
pub const STYLE_FOREGROUND_COLOR: usize = 8;
pub const STYLE_BACKGROUND_COLOR: usize = 9;
pub const STYLE_BORDER_RADIUS: usize = 10;
pub const STYLE_MARGIN: usize = 11;
pub const STYLE_OPACITY: usize = 12;
pub const STYLE_COUNT: usize = 13;

pub const STYLE_TYPE_NAMES: [&str; STYLE_COUNT] = [
    "N8panorama19CStylePropertyWidthE",
    "N8panorama20CStylePropertyHeightE",
    "N8panorama22CStylePropertyPositionE",
    "N8panorama19CStylePropertyAlignE",
    "N8panorama26CStylePropertyFlowChildrenE",
    "N8panorama18CStylePropertyFontE",
    "N8panorama26CStylePropertyMixBlendModeE",
    "N8panorama23CStylePropertyTextAlignE",
    "N8panorama29CStylePropertyForegroundColorE",
    "N8panorama29CStylePropertyBackgroundColorE",
    "N8panorama26CStylePropertyBorderRadiusE",
    "N8panorama20CStylePropertyMarginE",
    "N8panorama21CStylePropertyOpacityE",
];

pub const STYLE_SYMBOL_NAMES: [&str; STYLE_COUNT] = [
    "width",
    "height",
    "position",
    "align",
    "flow-children",
    "font",
    "-s2-mix-blend-mode",
    "text-align",
    "color",
    "background-color",
    "border-radius",
    "margin",
    "opacity",
];

/// Addresses and table offsets resolved once before the game-thread hook runs.
#[derive(Clone, Debug)]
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
    /// Byte offset of the `CUIPanel` child-panel vector.
    pub child_panels: usize,
    /// Byte offset of the `CUIPanel` id string.
    pub panel_id: usize,
    /// Byte offset of the `CUIPanel` classes vector.
    pub panel_classes: usize,
    /// Native panel surface, when every signature resolved.
    pub native: Option<NativeOffsets>,
}

/// Native panel API addresses and offsets (Osiris `PanelFactory` surface).
#[derive(Clone, Debug)]
pub struct NativeOffsets {
    pub panel_constructor: usize,
    pub label_constructor: usize,
    pub label_size: usize,
    pub image_constructor: usize,
    pub image_size: usize,
    pub set_label_text: usize,
    pub set_image: usize,
    pub set_style_property: usize,
    pub style_symbols_map: usize,
    pub style_symbol_constructor: usize,
    pub style_vmts: [usize; STYLE_COUNT],
    pub child_panels: usize,
    pub panel_style: usize,
    pub parent_window: usize,
    pub ui_scale_factor: usize,
    pub panel_id: usize,
    pub panel_handle: usize,
    pub set_visible: usize,
    pub set_parent: usize,
    pub get_panel_from_handle: usize,
    pub image_properties: usize,
    pub mem_alloc_offset: usize,
    pub run_script: usize,
    pub panel_flags: usize,
    pub on_delete_panel: usize,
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

        let native = match NativeOffsets::resolve(&client, &panorama) {
            Ok(native) => Some(native),
            Err(error) => {
                logging::warn(format!("panorama: native HUD unavailable: {error}"));
                None
            }
        };

        Ok(Self {
            ui_engine_global: address(&client, &UI_ENGINE_POINTER, "UiEnginePointer")?,
            main_menu_global: address(&client, &MAIN_MENU_PANEL_POINTER, "MainMenuPanelPointer")?,
            hud_global: address(&client, &HUD_PANEL_POINTER, "HudPanelPointer")?,
            run_script: address(&panorama, &RUN_SCRIPT, "RunScript")?,
            make_symbol: address(&panorama, &MAKE_SYMBOL, "MakeSymbol")?,
            get_attribute_string: offset(&client, &GET_ATTRIBUTE_STRING, "GetAttributeString")?,
            set_attribute_string: offset(&client, &SET_ATTRIBUTE_STRING, "SetAttributeString")?,
            panel_flags: offset(&panorama, &PANEL_FLAGS, "OffsetToPanelFlags")?,
            child_panels: optional_offset(
                &panorama,
                &CHILD_PANELS_VECTOR,
                "ChildPanelsVectorOffset",
            ),
            panel_id: optional_offset(&panorama, &PANEL_ID, "OffsetToPanelId"),
            panel_classes: optional_offset(
                &panorama,
                &PANEL_CLASSES_VECTOR,
                "PanelClassesVectorOffset",
            ),
            native,
        })
    }
}

impl NativeOffsets {
    fn resolve(client: &Module, panorama: &Module) -> Result<Self, String> {
        let mut style_vmts = [0usize; STYLE_COUNT];
        for (index, name) in STYLE_TYPE_NAMES.iter().enumerate() {
            style_vmts[index] =
                find_vmt(panorama, name).ok_or_else(|| format!("VMT for {name} not found"))?;
        }

        Ok(Self {
            panel_constructor: address(client, &PANEL_CONSTRUCTOR, "PanelConstructorPointer")?,
            label_constructor: address(client, &LABEL_CONSTRUCTOR, "LabelPanelConstructorPointer")?,
            label_size: offset(client, &LABEL_SIZE, "LabelPanelObjectSize")?,
            image_constructor: address(client, &IMAGE_CONSTRUCTOR, "ImagePanelConstructorPointer")?,
            image_size: offset(client, &IMAGE_SIZE, "ImagePanelClassSize")?,
            set_label_text: address(client, &SET_LABEL_TEXT, "SetLabelTextFunctionPointer")?,
            set_image: address(client, &SET_IMAGE, "SetImageFunctionPointer")?,
            set_style_property: address(
                panorama,
                &SET_STYLE_PROPERTY,
                "SetPanelStylePropertyFunctionPointer",
            )?,
            style_symbols_map: address(panorama, &STYLE_SYMBOLS, "PointerToStylePropertySymbols")?,
            style_symbol_constructor: address(
                panorama,
                &STYLE_SYMBOL_CONSTRUCTOR,
                "StyleSymbolConstructor",
            )?,
            style_vmts,
            child_panels: offset_i8(panorama, &CHILD_PANELS_VECTOR, "ChildPanelsVectorOffset")?,
            panel_style: offset_i8(panorama, &PANEL_STYLE, "PanelStyleOffset")?,
            parent_window: offset_i8(panorama, &PARENT_WINDOW, "ParentWindowOffset")?,
            ui_scale_factor: offset_i8(panorama, &UI_SCALE_FACTOR, "UiScaleFactorOffset")?,
            panel_id: offset_i8(panorama, &PANEL_ID, "OffsetToPanelId")?,
            panel_handle: offset(panorama, &PANEL_HANDLE, "OffsetToPanelHandle")?,
            set_visible: offset(client, &SET_VISIBLE, "SetVisibleFunctionOffset")?,
            set_parent: offset(client, &SET_PARENT, "SetParentFunctionOffset")?,
            get_panel_from_handle: address(
                panorama,
                &GET_PANEL_FROM_HANDLE,
                "GetPanelPointerFunctionPointer",
            )?,
            image_properties: offset_i8(client, &IMAGE_PROPERTIES, "ImagePropertiesOffset")?,
            mem_alloc_offset: offset_i8(client, &MEM_ALLOC_OFFSET, "OffsetAllocVirtualMethod")?,
            run_script: address(panorama, &RUN_SCRIPT, "RunScript")?,
            panel_flags: offset(panorama, &PANEL_FLAGS, "OffsetToPanelFlags")?,
            on_delete_panel: address(panorama, &ON_DELETE_PANEL, "OnDeletePanelFunctionPointer")?,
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

fn offset_i8(module: &Module, spec: &PatternSpec, name: &str) -> Result<usize, String> {
    match pattern::resolve(module, spec) {
        Ok(Resolved::Offset(value)) if value > 0 => Ok(value as usize),
        Ok(other) => Err(format!("{name}: unexpected result {other:?}")),
        Err(error) => Err(format!("{name}: {error}")),
    }
}

fn optional_offset(module: &Module, spec: &PatternSpec, name: &str) -> usize {
    match offset_i8(module, spec, name) {
        Ok(value) => value,
        Err(error) => {
            logging::warn(format!("panorama: {error}"));
            0
        }
    }
}

/// Finds a C++ vtable in `libpanorama.so` from its Itanium RTTI type name.
///
/// The ELF file is parsed only once per lookup: `libpanorama` may not have been
/// mapped when the cheat starts, so reading the on-disk image is more robust
/// than relying on load alignment. Pointers inside an ET_DYN image are stored
/// relative to the load base, which lets us search the file and add
/// [`Module::base`] only at the end.
fn find_vmt(module: &Module, type_name: &str) -> Option<usize> {
    let bytes = fs::read(module.path()).ok()?;
    let sections = elf_sections(&bytes)?;
    let rodata = sections.rodata;
    let data_rel_ro = sections.data_rel_ro;
    let base = module.base();

    let name = type_name.as_bytes();
    let ro = bytes.get(rodata.offset..rodata.offset.checked_add(rodata.size)?)?;
    let dr = bytes.get(data_rel_ro.offset..data_rel_ro.offset.checked_add(data_rel_ro.size)?)?;

    for name_offset in find_all(ro, name) {
        let name_rva = rodata.addr.checked_add(name_offset as u64)?;
        let name_pointer = u64::to_le_bytes(name_rva);

        for reference in find_all(dr, &name_pointer) {
            if reference % std::mem::align_of::<usize>() != 0 || reference < 8 {
                continue;
            }
            let descriptor_rva = data_rel_ro
                .addr
                .checked_add(reference as u64)?
                .checked_sub(8)?;
            let descriptor_pointer = u64::to_le_bytes(descriptor_rva);

            for candidate in find_all(dr, &descriptor_pointer) {
                if candidate < 8 {
                    continue;
                }
                let offset_from_top = read_u64(dr, candidate - 8)?;
                if offset_from_top == 0 {
                    let vmt_rva = data_rel_ro
                        .addr
                        .checked_add(candidate as u64)?
                        .checked_add(8)?;
                    return usize::try_from(base as u64 + vmt_rva).ok();
                }
            }
        }
    }
    None
}

struct Section {
    addr: u64,
    offset: usize,
    size: usize,
}

struct Sections {
    rodata: Section,
    data_rel_ro: Section,
}

fn elf_sections(bytes: &[u8]) -> Option<Sections> {
    if bytes.get(..4)? != b"\x7fELF" || *bytes.get(4)? != 2 {
        return None;
    }
    let shoff = read_u64(bytes, 0x28)? as usize;
    let shentsize = read_u16(bytes, 0x3A)? as usize;
    let shnum = read_u16(bytes, 0x3C)? as usize;
    let shstrndx = read_u16(bytes, 0x3E)? as usize;

    let section = |index: usize| -> Option<(u32, u64, usize, usize)> {
        let offset = shoff.checked_add(index.checked_mul(shentsize)?)?;
        Some((
            read_u32(bytes, offset)?,
            read_u64(bytes, offset + 16)?,
            read_u64(bytes, offset + 24)? as usize,
            read_u64(bytes, offset + 32)? as usize,
        ))
    };
    let (_, _, names_offset, names_size) = section(shstrndx)?;
    let names = bytes.get(names_offset..names_offset.checked_add(names_size)?)?;
    let name = |offset: u32| -> Option<&[u8]> {
        let start = offset as usize;
        let end = start.checked_add(names.get(start..)?.iter().position(|byte| *byte == 0)?)?;
        names.get(start..end)
    };

    let mut rodata = None;
    let mut data_rel_ro = None;
    for index in 0..shnum {
        let (name_offset, addr, offset, size) = section(index)?;
        match name(name_offset)? {
            b".rodata" => rodata = Some(Section { addr, offset, size }),
            b".data.rel.ro" => data_rel_ro = Some(Section { addr, offset, size }),
            _ => {}
        }
    }

    Some(Sections {
        rodata: rodata?,
        data_rel_ro: data_rel_ro?,
    })
}

fn find_all(haystack: &[u8], needle: &[u8]) -> Vec<usize> {
    let mut found = Vec::new();
    if needle.is_empty() || haystack.len() < needle.len() {
        return found;
    }
    let mut start = 0usize;
    while let Some(relative) = haystack[start..]
        .windows(needle.len())
        .position(|window| window == needle)
    {
        let index = start + relative;
        found.push(index);
        start = index + 1;
        if start + needle.len() > haystack.len() {
            break;
        }
    }
    found
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        bytes.get(offset..offset + 8)?.try_into().ok()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_style_vmts_from_the_installed_panorama() {
        let Ok(path) = std::env::var("EBOLB_PANORAMA_SO") else {
            return;
        };
        let module = Module::new("libpanorama.so".to_owned(), path.into(), Vec::new());
        for name in STYLE_TYPE_NAMES {
            assert!(find_vmt(&module, name).is_some(), "missing VMT for {name}");
        }
    }
}

#[cfg(test)]
mod native_tests {
    use super::*;
    use crate::core::platform::Segment;

    fn fake_module(name: &str, path: String, bytes: &[u8]) -> Module {
        Module::new(
            name.to_owned(),
            path.into(),
            vec![Segment {
                start: bytes.as_ptr() as usize,
                end: bytes.as_ptr() as usize + bytes.len(),
                writable: false,
                file_backed: true,
            }],
        )
    }

    #[test]
    fn resolves_every_native_signature_from_the_installed_libraries() {
        let (Ok(client_path), Ok(panorama_path)) = (
            std::env::var("EBOLB_CLIENT_SO"),
            std::env::var("EBOLB_PANORAMA_SO"),
        ) else {
            return;
        };
        let client_bytes = fs::read(&client_path).unwrap();
        let panorama_bytes = fs::read(&panorama_path).unwrap();
        let client = fake_module("libclient.so", client_path, &client_bytes);
        let panorama = fake_module("libpanorama.so", panorama_path, &panorama_bytes);

        let offsets = NativeOffsets::resolve(&client, &panorama).expect("native signatures");
        assert!(offsets.label_size > 0);
        assert!(offsets.image_size > 0);
        assert!(offsets.style_vmts.iter().all(|vmt| *vmt != 0));
    }
}
