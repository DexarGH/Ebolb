//! Native port of Osiris' bomb HUD panels.
//!
//! The JS bridge can create panels and write attributes, but its styling is
//! limited to CSS strings and it cannot reproduce the exact `CStyleProperty*`
//! objects the game builds internally. Osiris creates these panels from C++,
//! so this module does the same from Rust: it calls the panel constructors,
//! writes the same style-property structs, and uses the game's own label/image
//! setters.

use std::ffi::{c_char, CStr, CString};
use std::mem::{align_of, size_of, transmute};
use std::time::Instant;

use crate::core::logging;
use crate::core::platform;
use crate::features::{Frame, PlantAlertView};

use super::hud::countdown_text;
use super::patterns::{
    NativeOffsets, STYLE_ALIGN, STYLE_BACKGROUND_COLOR, STYLE_BORDER_RADIUS, STYLE_COUNT,
    STYLE_FLOW_CHILDREN, STYLE_FONT, STYLE_FOREGROUND_COLOR, STYLE_HEIGHT, STYLE_MARGIN,
    STYLE_MIX_BLEND_MODE, STYLE_OPACITY, STYLE_POSITION, STYLE_SYMBOL_NAMES, STYLE_TEXT_ALIGN,
    STYLE_WIDTH,
};

const FLOW_RIGHT: u8 = 3;
const ALIGN_VERTICAL_CENTER: u8 = 2;
const TEXT_ALIGN_CENTER: u8 = 1;
const MIX_BLEND_ADDITIVE: u8 = 3;
const FONT_STYLE_UNSET: i8 = -1;
const FONT_STRETCH_UNSET: i8 = -1;

const LENGTH_PIXELS: i32 = 1;
const LENGTH_PERCENT: i32 = 2;
const LENGTH_FILL_PARENT_FLOW: i32 = 4;

const FRAME_FLAG_VISIBLE: u8 = 0x01;
const FRAME_FLAG_HAS_OWN_LAYOUT_FILE: u8 = 0x40;

const FONT_FAMILY: &[u8] = b"Stratum2 Bold TF, 'Arial Unicode MS'";

const BOMB_SITE_A: &CStr = c"s2r://panorama/images/icons/ui/map_bombzone_a.vsvg";
const BOMB_SITE_B: &CStr = c"s2r://panorama/images/icons/ui/map_bombzone_b.vsvg";
const PLANT_SITE_A: &CStr = c"s2r://panorama/images/icons/ui/chatwheel_sitea.vsvg";
const PLANT_SITE_B: &CStr = c"s2r://panorama/images/icons/ui/chatwheel_siteb.vsvg";
const DEFUSER_ICON: &CStr = c"s2r://panorama/images/icons/equipment/defuser.vsvg";

const DEFUSE_KIT_COLOR: [u8; 4] = [119, 221, 255, 255];
const DEFUSE_GREEN: [u8; 4] = [0, 180, 0, 255];
const DEFUSE_RED: [u8; 4] = [255, 0, 0, 255];

const WHITE: [u8; 4] = [255, 255, 255, 255];

const DEFUSE_STYLE_SCRIPT: &str = r#"(function(){
  var p=$.GetContextPanel();
  p.style.borderRadius='3px';
  p.style.worldBlur='hudWorldBlur';
  p.style.backgroundImage='url("s2r://panorama/images/backgrounds/bluedots_large_png.vtex")';
  p.style.backgroundSize='auto 390px';
  p.style.backgroundImgOpacity='0.04';
  p.style.backgroundColor='#0000007f';
  p.style.zIndex='1000';
})();"#;

type CreatePanelFn = unsafe extern "C" fn(id: *const c_char, parent: usize) -> usize;
type LabelConstructorFn = unsafe extern "C" fn(thisptr: usize, parent: usize, id: *const c_char);
type ImageConstructorFn = unsafe extern "C" fn(thisptr: usize, parent: usize, id: *const c_char);
type SetLabelTextFn = unsafe extern "C" fn(
    thisptr: usize,
    value: *const c_char,
    kind: i32,
    trusted: bool,
    unknown: bool,
);
type SetImageFn = unsafe extern "C" fn(
    thisptr: usize,
    url: *const c_char,
    fallback: *const c_char,
    properties: usize,
);
type SetStylePropertyFn =
    unsafe extern "C" fn(style: usize, property: *mut RawProperty, transition: bool);
type GetPanelFromHandleFn =
    unsafe extern "C" fn(engine: usize, handle: *const PanelHandle) -> usize;
type SetVisibleFn = unsafe extern "C" fn(thisptr: usize, visible: bool);
type SetParentFn = unsafe extern "C" fn(thisptr: usize, parent: usize);
type AllocFn = unsafe extern "C" fn(thisptr: usize, size: usize) -> usize;
type StyleSymbolCtor = unsafe extern "C" fn(out: *mut u8, name: *const c_char, create: bool);
type DeletePanelFn = unsafe extern "C" fn(engine: usize, client_panel: usize);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PanelHandle {
    pub index: i32,
    pub serial: u32,
}

impl PanelHandle {
    fn is_valid(self) -> bool {
        self.index != -1
    }
}

#[derive(Clone, Copy)]
struct Allocator {
    thisptr: usize,
    allocate: usize,
}

impl Allocator {
    fn load(offsets: &NativeOffsets) -> Option<Self> {
        let mut handle =
            unsafe { libc::dlopen(c"libtier0.so".as_ptr(), libc::RTLD_LAZY | libc::RTLD_NOLOAD) };
        if handle.is_null() {
            if let Some(module) = platform::find_module("libtier0.so") {
                if let Ok(path) = CString::new(module.path().to_string_lossy().as_bytes()) {
                    handle =
                        unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_LAZY | libc::RTLD_NOLOAD) };
                }
            }
        }

        let mut symbol = if handle.is_null() {
            std::ptr::null_mut()
        } else {
            unsafe { libc::dlsym(handle, c"g_pMemAlloc".as_ptr()) }
        };
        if symbol.is_null() {
            symbol = unsafe { libc::dlsym(std::ptr::null_mut(), c"g_pMemAlloc".as_ptr()) };
        }
        if symbol.is_null() {
            return None;
        }

        let global = symbol as usize;
        let thisptr = read_usize(global)?;
        let vmt = read_usize(thisptr)?;
        let allocate = read_usize(vmt.checked_add(offsets.mem_alloc_offset)?)?;
        Some(Self { thisptr, allocate })
    }

    fn allocate(&self, size: usize) -> Option<usize> {
        if self.thisptr == 0 || self.allocate == 0 {
            return None;
        }
        let function: AllocFn = unsafe { transmute(self.allocate) };
        let pointer = unsafe { function(self.thisptr, size) };
        (pointer != 0).then_some(pointer)
    }
}

/// A style property is just a vtable pointer, a symbol id and a payload. The
/// payload offsets come from Osiris' `static_assert`s for the Linux ABI.
#[repr(C, align(8))]
struct RawProperty {
    bytes: [u8; 128],
}

impl RawProperty {
    fn new(vmt: usize, symbol: u8) -> Self {
        let mut property = Self { bytes: [0; 128] };
        property.put_usize(0, vmt);
        property.bytes[8] = symbol;
        property.bytes[9] = 0;
        property
    }

    fn put_usize(&mut self, offset: usize, value: usize) {
        self.bytes[offset..offset + 8].copy_from_slice(&(value as u64).to_le_bytes());
    }

    fn put_f32(&mut self, offset: usize, value: f32) {
        self.bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put_i32(&mut self, offset: usize, value: i32) {
        self.bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put_i8(&mut self, offset: usize, value: i8) {
        self.bytes[offset] = value as u8;
    }

    fn put_u8(&mut self, offset: usize, value: u8) {
        self.bytes[offset] = value;
    }

    fn put_length(&mut self, offset: usize, value: f32, kind: i32) {
        self.put_f32(offset, value);
        self.put_i32(offset + 4, kind);
    }

    fn put_pixels(&mut self, offset: usize, value: f32) {
        self.put_length(offset, value, LENGTH_PIXELS);
    }

    fn put_percent(&mut self, offset: usize, value: f32) {
        self.put_length(offset, value, LENGTH_PERCENT);
    }

    fn put_fill(&mut self, offset: usize, value: f32) {
        self.put_length(offset, value, LENGTH_FILL_PARENT_FLOW);
    }

    fn put_brush_color(&mut self, offset: usize, color: [u8; 4]) {
        self.put_i32(offset, 0); // k_EStrokeTypeFillColor
        self.bytes[offset + 8..offset + 12].copy_from_slice(&color);
        self.put_f32(offset + 16, 1.0);
    }

    fn as_ptr(&mut self) -> *mut RawProperty {
        self as *mut RawProperty
    }
}

#[derive(Clone, Copy)]
struct BombPanels {
    container: PanelHandle,
    icon: PanelHandle,
    label: PanelHandle,
}

#[derive(Clone, Copy)]
struct PlantPanels {
    container: PanelHandle,
    icon_a: PanelHandle,
    icon_b: PanelHandle,
    label: PanelHandle,
}

#[derive(Clone, Copy)]
struct DefusePanels {
    container: PanelHandle,
    icon: PanelHandle,
    label: PanelHandle,
}

/// State for the native bomb timer, plant alert and defusing alert.
pub struct NativeHud {
    offsets: NativeOffsets,
    symbols: Option<[u8; STYLE_COUNT]>,
    symbols_error: Option<String>,
    allocator: Option<Allocator>,
    bomb: Option<BombPanels>,
    plant: Option<PlantPanels>,
    defuse: Option<DefusePanels>,
    bomb_status: Option<PanelHandle>,
    bomb_status_parent: Option<usize>,
    invisible_panel: Option<PanelHandle>,
    bomb_status_hidden: bool,
    defuse_alpha: f32,
    plant_alpha: f32,
    last_update: Option<Instant>,
    plant_logged: bool,
    warned: bool,
    active_logged: bool,
}

impl NativeHud {
    pub fn new(offsets: NativeOffsets) -> Self {
        Self {
            offsets,
            symbols: None,
            symbols_error: None,
            allocator: None,
            bomb: None,
            plant: None,
            defuse: None,
            bomb_status: None,
            bomb_status_parent: None,
            invisible_panel: None,
            bomb_status_hidden: false,
            defuse_alpha: 0.0,
            plant_alpha: 0.0,
            last_update: None,
            plant_logged: false,
            warned: false,
            active_logged: false,
        }
    }

    /// Updates the native panels. Returns `false` while the native path is not
    /// usable, so the caller can keep the JS panels as a fallback.
    pub fn update(&mut self, engine: usize, hud: usize, frame: &Frame, in_game: bool) -> bool {
        if !self.ensure_symbols() {
            let message = self
                .symbols_error
                .clone()
                .unwrap_or_else(|| "style symbols are not ready".to_owned());
            self.warn_once(&message);
            return false;
        }
        if self.allocator.is_none() {
            self.allocator = Allocator::load(&self.offsets);
        }
        if self.allocator.is_none() {
            self.warn_once("game allocator is not ready");
            return false;
        }

        let now = Instant::now();
        let dt = self
            .last_update
            .map(|last| now.saturating_duration_since(last).as_secs_f32().min(0.1))
            .unwrap_or(1.0 / 60.0);
        self.last_update = Some(now);

        let Some((score, status, planted)) = self.hud_chain(hud) else {
            self.hide_all(engine);
            return false;
        };

        if !in_game {
            self.hide_all(engine);
            self.restore_bomb_status(engine, score, Some(status));
            return true;
        }

        if !self.active_logged {
            self.active_logged = true;
            logging::info("panorama: native bomb HUD active");
        }

        let mut ok = true;
        let mut bomb_active = false;

        if let Some(timer) = &frame.bomb_timer {
            let visible = planted
                .and_then(|panel| self.visible(panel))
                .unwrap_or(true);
            if !visible {
                self.hide_bomb(engine);
            } else if self.ensure_bomb(engine, score) {
                self.update_bomb(engine, timer.bombsite, timer.seconds_left);
                bomb_active = true;
            } else {
                ok = false;
            }
        } else {
            self.hide_bomb(engine);
        }

        if bomb_active {
            self.hide_bomb_status(engine, score, status);
        } else {
            self.restore_bomb_status(engine, score, Some(status));
        }

        if let Some(alert) = &frame.plant_alert {
            if self.ensure_plant(engine, score) {
                self.update_plant(engine, alert, dt);
            } else {
                ok = false;
            }
        } else {
            self.hide_plant(engine);
        }

        if let Some(timer) = &frame.bomb_timer {
            if let Some(seconds) = timer.defuse_seconds_left {
                if self.ensure_defuse(engine, score) {
                    self.update_defuse(engine, seconds, timer.can_be_defused, dt);
                } else {
                    ok = false;
                }
            } else {
                self.hide_defuse(engine);
            }
        } else {
            self.hide_defuse(engine);
        }

        ok
    }

    /// Deletes every native panel (used by the disable path).
    pub fn remove(&mut self, engine: usize) {
        if self.bomb_status_hidden {
            if let (Some(status), Some(parent)) = (self.bomb_status, self.bomb_status_parent) {
                if let Some(status) = self.get_panel(engine, status) {
                    self.set_parent(status, parent);
                }
            }
        }
        self.bomb_status_hidden = false;
        if let Some(panels) = self.bomb.take() {
            self.delete_panel(engine, panels.container);
        }
        if let Some(panels) = self.plant.take() {
            self.delete_panel(engine, panels.container);
        }
        if let Some(panels) = self.defuse.take() {
            self.delete_panel(engine, panels.container);
        }
        if let Some(handle) = self.invisible_panel.take() {
            self.delete_panel(engine, handle);
        }
    }

    fn delete_panel(&self, engine: usize, handle: PanelHandle) {
        let Some(ui) = self.get_panel(engine, handle) else {
            return;
        };
        let Some(client) = self.client_panel(ui) else {
            return;
        };
        let function: DeletePanelFn = unsafe { transmute(self.offsets.on_delete_panel) };
        unsafe { function(engine, client) };
    }

    fn warn_once(&mut self, message: &str) {
        if !self.warned {
            self.warned = true;
            logging::warn(format!("panorama: native HUD inactive: {message}"));
        }
    }

    fn ensure_symbols(&mut self) -> bool {
        if self.symbols.is_some() {
            return true;
        }
        match self.make_style_symbols() {
            Ok(symbols) => {
                self.symbols = Some(symbols);
                self.symbols_error = None;
                return true;
            }
            Err(ctor_error) => match read_style_symbols(self.offsets.style_symbols_map) {
                Ok(symbols) => {
                    self.symbols = Some(symbols);
                    self.symbols_error = None;
                    return true;
                }
                Err(map_error) => {
                    self.symbols_error = Some(format!(
                        "style symbols are not ready ({ctor_error}; {map_error})"
                    ));
                }
            },
        }
        false
    }

    fn make_style_symbols(&self) -> Result<[u8; STYLE_COUNT], String> {
        let constructor: StyleSymbolCtor =
            unsafe { transmute(self.offsets.style_symbol_constructor) };
        let mut symbols = [0xFFu8; STYLE_COUNT];
        for (index, name) in STYLE_SYMBOL_NAMES.iter().enumerate() {
            let name_c =
                CString::new(*name).map_err(|_| format!("{name} is not a valid C string"))?;
            let mut symbol = 0xFFu8;
            unsafe { constructor(&mut symbol, name_c.as_ptr(), true) };
            if symbol == 0xFF {
                return Err(format!("constructor returned invalid id for {name}"));
            }
            symbols[index] = symbol;
        }
        Ok(symbols)
    }

    fn hud_chain(&self, hud: usize) -> Option<(usize, usize, Option<usize>)> {
        let team = self.child(hud, "HudTeamCounter")?;
        let score = self.child(team, "ScoreAndTimeAndBomb")?;
        let status = self.child(score, "BombStatus")?;
        let planted = self.child(status, "BombPlanted");
        Some((score, status, planted))
    }

    fn ensure_bomb(&mut self, engine: usize, score: usize) -> bool {
        if let Some(panels) = self.bomb {
            if self.get_panel(engine, panels.container).is_some() {
                return true;
            }
        }
        self.bomb = None;

        let Some(parent) = self.client_panel(score) else {
            return false;
        };
        let Some(container) = self.create_panel(parent, c"") else {
            return false;
        };
        let Some(container_handle) = self.panel_handle(container) else {
            return false;
        };

        self.set_flow(container, FLOW_RIGHT);
        self.set_width_percent(container, 100.0);
        self.set_height_pixels(container, 32.0);
        self.set_visible(container, false);

        let Some(icon) = self.create_image(container, c"") else {
            return false;
        };
        self.set_width_pixels(icon, 26.0);
        self.set_height_pixels(icon, 26.0);
        self.set_align(icon, 0, ALIGN_VERTICAL_CENTER);
        self.set_margin(icon, 5.0, 0.0, 0.0, 0.0);

        let Some(label) = self.create_label(container, c"") else {
            return false;
        };
        self.set_fill_width(label, 1.0);
        self.set_font(label, 22.0, -1);
        self.set_mix_blend_mode(label, MIX_BLEND_ADDITIVE);
        self.set_color(label, WHITE);
        self.set_align(label, 0, ALIGN_VERTICAL_CENTER);
        self.set_text_align(label, TEXT_ALIGN_CENTER);

        let Some(icon_handle) = self.panel_handle(icon) else {
            return false;
        };
        let Some(label_handle) = self.panel_handle(label) else {
            return false;
        };

        self.bomb = Some(BombPanels {
            container: container_handle,
            icon: icon_handle,
            label: label_handle,
        });
        true
    }

    fn update_bomb(&mut self, engine: usize, bombsite: i32, seconds: f32) {
        let Some(panels) = self.bomb else {
            return;
        };
        let Some(container) = self.get_panel(engine, panels.container) else {
            return;
        };
        self.set_visible(container, true);

        if let Some(url) = bombsite_icon(bombsite) {
            if let Some(icon) = self.get_panel(engine, panels.icon) {
                self.set_image_svg(icon, url, -1);
            }
        }

        if let Some(label) = self.get_panel(engine, panels.label) {
            self.set_label_text(label, &countdown_text(seconds));
        }
    }

    fn hide_bomb(&mut self, engine: usize) {
        let Some(panels) = self.bomb else {
            return;
        };
        if let Some(container) = self.get_panel(engine, panels.container) {
            self.set_visible(container, false);
        }
    }

    fn hide_bomb_status(&mut self, engine: usize, score: usize, status: usize) {
        let Some(status_handle) = self.panel_handle(status) else {
            return;
        };
        if self.bomb_status_hidden && self.bomb_status == Some(status_handle) {
            return;
        }
        let Some(invisible) = self.ensure_invisible_panel(engine, score) else {
            return;
        };
        let Some(invisible) = self.get_panel(engine, invisible) else {
            return;
        };
        self.set_parent(status, invisible);
        self.bomb_status = Some(status_handle);
        self.bomb_status_parent = Some(score);
        self.bomb_status_hidden = true;
    }

    fn restore_bomb_status(&mut self, engine: usize, score: usize, status: Option<usize>) {
        if !self.bomb_status_hidden {
            return;
        }
        let status = status.or_else(|| {
            self.bomb_status
                .and_then(|handle| self.get_panel(engine, handle))
        });
        if let Some(status) = status {
            self.set_parent(status, score);
        }
        self.bomb_status_hidden = false;
    }

    fn ensure_invisible_panel(&mut self, engine: usize, score: usize) -> Option<PanelHandle> {
        if let Some(handle) = self.invisible_panel {
            if self.get_panel(engine, handle).is_some() {
                return Some(handle);
            }
        }
        self.invisible_panel = None;
        let parent = self.client_panel(score)?;
        let panel = self.create_panel(parent, c"")?;
        let handle = self.panel_handle(panel)?;
        self.set_visible(panel, false);
        self.invisible_panel = Some(handle);
        Some(handle)
    }

    fn ensure_plant(&mut self, engine: usize, score: usize) -> bool {
        if let Some(panels) = self.plant {
            if self.get_panel(engine, panels.container).is_some() {
                return true;
            }
        }
        self.plant = None;

        let Some(parent) = self.client_panel(score) else {
            return false;
        };
        let Some(container) = self.create_panel(parent, c"BombPlantAlert") else {
            return false;
        };
        let Some(container_handle) = self.panel_handle(container) else {
            return false;
        };

        self.set_flow(container, FLOW_RIGHT);
        self.set_width_percent(container, 100.0);
        self.set_height_pixels(container, 40.0);
        self.set_position(container, 0.0, 100.0);
        self.set_border_radius(container, 5.0);
        self.set_visible(container, false);

        self.run_script(
            engine,
            score,
            "(function(){var p=$.GetContextPanel().FindChildInLayoutFile('BombPlantAlert');if(!p)return;p.style.worldBlur='gaussian(2, 2, 2)';p.style.backgroundImage='url(\"s2r://panorama/images/backgrounds/bluedots_large_png.vtex\")';p.style.backgroundSize='auto 390px';p.style.backgroundImgOpacity='0.04';p.style.zIndex='1000';})();",
        );

        let Some(icon_a) = self.create_image(container, c"") else {
            return false;
        };
        self.set_image_svg_colored(icon_a, PLANT_SITE_A, 32, WHITE);
        self.set_align(icon_a, 0, ALIGN_VERTICAL_CENTER);
        self.set_margin(icon_a, 5.0, 0.0, 0.0, 0.0);

        let Some(icon_b) = self.create_image(container, c"") else {
            return false;
        };
        self.set_image_svg_colored(icon_b, PLANT_SITE_B, 32, WHITE);
        self.set_align(icon_b, 0, ALIGN_VERTICAL_CENTER);
        self.set_margin(icon_b, 5.0, 0.0, 0.0, 0.0);

        let Some(label) = self.create_label(container, c"") else {
            return false;
        };
        self.set_fill_width(label, 1.0);
        self.set_font(label, 26.0, -1);
        self.set_align(label, 0, ALIGN_VERTICAL_CENTER);
        self.set_margin(label, 0.0, 0.0, 5.0, 0.0);
        self.set_text_align(label, TEXT_ALIGN_CENTER);

        let Some(icon_a_handle) = self.panel_handle(icon_a) else {
            return false;
        };
        let Some(icon_b_handle) = self.panel_handle(icon_b) else {
            return false;
        };
        let Some(label_handle) = self.panel_handle(label) else {
            return false;
        };

        self.plant_logged = false;
        self.plant_alpha = 0.0;
        self.plant = Some(PlantPanels {
            container: container_handle,
            icon_a: icon_a_handle,
            icon_b: icon_b_handle,
            label: label_handle,
        });
        true
    }

    fn update_plant(&mut self, engine: usize, alert: &PlantAlertView, dt: f32) {
        let Some(panels) = self.plant else {
            return;
        };
        let Some(container) = self.get_panel(engine, panels.container) else {
            return;
        };
        self.set_visible(container, true);
        self.plant_alpha = (self.plant_alpha + dt / 0.18).min(1.0);
        self.set_opacity(container, self.plant_alpha);
        if !self.plant_logged {
            self.plant_logged = true;
            logging::info(format!(
                "panorama: native plant alert visible {:.2}s site={:?}",
                alert.seconds_to_arming_end, alert.bombsite
            ));
        }
        let (background, timer) = plant_colors(alert.can_finish_arming_before_round_end);
        self.set_background_color(container, background);

        if let Some(icon) = self.get_panel(engine, panels.icon_a) {
            self.set_visible(icon, alert.bombsite == Some(0));
        }
        if let Some(icon) = self.get_panel(engine, panels.icon_b) {
            self.set_visible(icon, alert.bombsite == Some(1));
        }

        if let Some(label) = self.get_panel(engine, panels.label) {
            self.set_label_text(label, &countdown_text(alert.seconds_to_arming_end));
            self.set_color(label, timer);
        }
    }

    fn hide_plant(&mut self, engine: usize) {
        let Some(panels) = self.plant else {
            return;
        };
        if let Some(container) = self.get_panel(engine, panels.container) {
            if self.plant_alpha > 0.0 {
                self.set_opacity(container, 0.0);
                self.plant_alpha = 0.0;
            }
            self.set_visible(container, false);
        }
        self.plant_logged = false;
    }

    fn ensure_defuse(&mut self, engine: usize, score: usize) -> bool {
        if let Some(panels) = self.defuse {
            if self.get_panel(engine, panels.container).is_some() {
                return true;
            }
        }
        self.defuse = None;

        let Some(parent) = self.client_panel(score) else {
            return false;
        };
        let Some(container) = self.create_panel(parent, c"DefusingAlertContainer") else {
            return false;
        };
        let Some(container_handle) = self.panel_handle(container) else {
            return false;
        };

        self.set_flow(container, FLOW_RIGHT);
        self.set_width_percent(container, 100.0);
        self.set_height_pixels(container, 35.0);
        self.set_position(container, 0.0, 100.0);
        self.set_margin(container, 1.0, 0.0, 1.0, 0.0);
        self.set_border_radius(container, 3.0);
        self.set_background_color(container, [0, 0, 0, 0x7f]);
        self.run_script(engine, container, DEFUSE_STYLE_SCRIPT);
        self.defuse_alpha = 0.0;
        self.set_opacity(container, 0.0);
        self.set_visible(container, false);

        let Some(icon) = self.create_image(container, c"") else {
            return false;
        };
        self.set_image_svg_colored(icon, DEFUSER_ICON, 25, DEFUSE_KIT_COLOR);
        self.set_align(icon, 0, ALIGN_VERTICAL_CENTER);
        self.set_margin(icon, 5.0, 0.0, 0.0, 0.0);

        let Some(label) = self.create_label(container, c"") else {
            return false;
        };
        self.set_fill_width(label, 1.0);
        self.set_font(label, 24.0, -1);
        self.set_mix_blend_mode(label, MIX_BLEND_ADDITIVE);
        self.set_color(label, WHITE);
        self.set_align(label, 0, ALIGN_VERTICAL_CENTER);
        self.set_text_align(label, TEXT_ALIGN_CENTER);

        let Some(icon_handle) = self.panel_handle(icon) else {
            return false;
        };
        let Some(label_handle) = self.panel_handle(label) else {
            return false;
        };

        self.defuse = Some(DefusePanels {
            container: container_handle,
            icon: icon_handle,
            label: label_handle,
        });
        true
    }

    fn update_defuse(&mut self, engine: usize, seconds: f32, can_be_defused: bool, dt: f32) {
        let Some(panels) = self.defuse else {
            return;
        };
        let Some(container) = self.get_panel(engine, panels.container) else {
            return;
        };
        self.set_visible(container, true);
        self.defuse_alpha = (self.defuse_alpha + dt / 0.18).min(1.0);
        self.set_opacity(container, self.defuse_alpha);
        if let Some(label) = self.get_panel(engine, panels.label) {
            self.set_label_text(label, &countdown_text(seconds));
            self.set_color(
                label,
                if can_be_defused {
                    DEFUSE_GREEN
                } else {
                    DEFUSE_RED
                },
            );
        }
    }

    fn hide_defuse(&mut self, engine: usize) {
        let Some(panels) = self.defuse else {
            return;
        };
        if let Some(container) = self.get_panel(engine, panels.container) {
            if self.defuse_alpha > 0.0 {
                self.set_opacity(container, 0.0);
                self.defuse_alpha = 0.0;
            }
            self.set_visible(container, false);
        }
    }

    fn hide_all(&mut self, engine: usize) {
        self.hide_bomb(engine);
        self.hide_plant(engine);
        self.hide_defuse(engine);
    }

    fn get_panel(&self, engine: usize, handle: PanelHandle) -> Option<usize> {
        if !handle.is_valid() || engine == 0 {
            return None;
        }
        let function: GetPanelFromHandleFn =
            unsafe { transmute(self.offsets.get_panel_from_handle) };
        let panel = unsafe { function(engine, &handle) };
        (panel != 0).then_some(panel)
    }

    fn panel_handle(&self, panel: usize) -> Option<PanelHandle> {
        read_value::<PanelHandle>(panel.checked_add(self.offsets.panel_handle)?)
            .filter(|handle| handle.is_valid())
    }

    fn client_panel(&self, panel: usize) -> Option<usize> {
        read_usize(panel.checked_add(8)?)
    }

    fn create_panel(&self, parent: usize, id: &CStr) -> Option<usize> {
        let function: CreatePanelFn = unsafe { transmute(self.offsets.panel_constructor) };
        let client = unsafe { function(id.as_ptr(), parent) };
        self.client_panel(client)
    }

    fn create_image(&self, parent: usize, id: &CStr) -> Option<usize> {
        let allocator = self.allocator?;
        let memory = allocator.allocate(self.offsets.image_size)?;
        let function: ImageConstructorFn = unsafe { transmute(self.offsets.image_constructor) };
        let parent = self.client_panel(parent)?;
        unsafe { function(memory, parent, id.as_ptr()) };
        self.client_panel(memory)
    }

    fn create_label(&self, parent: usize, id: &CStr) -> Option<usize> {
        let allocator = self.allocator?;
        let memory = allocator.allocate(self.offsets.label_size)?;
        let function: LabelConstructorFn = unsafe { transmute(self.offsets.label_constructor) };
        let parent = self.client_panel(parent)?;
        unsafe { function(memory, parent, id.as_ptr()) };
        self.client_panel(memory)
    }

    fn child(&self, panel: usize, id: &str) -> Option<usize> {
        self.find_child(panel, id, 0)
    }

    fn find_child(&self, panel: usize, id: &str, depth: usize) -> Option<usize> {
        if depth > 32 {
            return None;
        }
        let vector = panel.checked_add(self.offsets.child_panels)?;
        let count = read_i32(vector)?;
        let memory = read_usize(vector.checked_add(8)?)?;
        if count <= 0 || count > 4096 {
            return None;
        }

        for index in 0..count as usize {
            let child = read_usize(memory.checked_add(index * size_of::<usize>())?)?;
            if self.panel_id(child).as_deref() == Some(id) {
                return Some(child);
            }
        }

        for index in 0..count as usize {
            let child = read_usize(memory.checked_add(index * size_of::<usize>())?)?;
            if !self.has_own_layout(child) {
                if let Some(found) = self.find_child(child, id, depth + 1) {
                    return Some(found);
                }
            }
        }
        None
    }

    fn panel_id(&self, panel: usize) -> Option<String> {
        let string = read_usize(panel.checked_add(self.offsets.panel_id)?)?;
        platform::read_cstring(string, 256)
    }

    fn flags(&self, panel: usize) -> Option<u8> {
        read_value::<u8>(panel.checked_add(self.offsets.panel_flags)?)
    }

    fn has_own_layout(&self, panel: usize) -> bool {
        self.flags(panel)
            .map(|flags| flags & FRAME_FLAG_HAS_OWN_LAYOUT_FILE != 0)
            .unwrap_or(true)
    }

    fn visible(&self, panel: usize) -> Option<bool> {
        self.flags(panel)
            .map(|flags| flags & FRAME_FLAG_VISIBLE != 0)
    }

    fn set_visible(&self, panel: usize, visible: bool) {
        let Some(vmt) = read_usize(panel) else {
            return;
        };
        let Some(slot) = vmt.checked_add(self.offsets.set_visible) else {
            return;
        };
        let Some(address) = read_usize(slot) else {
            return;
        };
        let function: SetVisibleFn = unsafe { transmute(address) };
        unsafe { function(panel, visible) };
    }

    fn set_parent(&self, panel: usize, parent: usize) {
        let Some(vmt) = read_usize(panel) else {
            return;
        };
        let Some(slot) = vmt.checked_add(self.offsets.set_parent) else {
            return;
        };
        let Some(address) = read_usize(slot) else {
            return;
        };
        let function: SetParentFn = unsafe { transmute(address) };
        unsafe { function(panel, parent) };
    }

    fn set_image_svg(&self, panel: usize, url: &CStr, texture_height: i32) {
        self.set_image_svg_impl(panel, url, texture_height, None);
    }

    fn set_image_svg_colored(&self, panel: usize, url: &CStr, texture_height: i32, fill: [u8; 4]) {
        self.set_image_svg_impl(panel, url, texture_height, Some(fill));
    }

    fn set_image_svg_impl(
        &self,
        panel: usize,
        url: &CStr,
        texture_height: i32,
        fill: Option<[u8; 4]>,
    ) {
        let Some(client) = self.client_panel(panel) else {
            return;
        };
        let Some(properties) = client.checked_add(self.offsets.image_properties) else {
            return;
        };
        let scale = self.ui_scale(panel);
        unsafe {
            platform::write::<f32>(properties + 24, scale);
            platform::write::<i32>(properties + 20, texture_height);
        }
        if let Some(fill) = fill {
            unsafe {
                platform::write::<[u8; 4]>(properties + 28, fill);
                let present = platform::read::<u32>(properties + 72).unwrap_or(0) | 1;
                platform::write::<u32>(properties + 72, present);
            }
        }
        let function: SetImageFn = unsafe { transmute(self.offsets.set_image) };
        unsafe { function(client, url.as_ptr(), std::ptr::null(), properties) };
    }

    fn set_label_text(&self, panel: usize, text: &str) {
        let Some(client) = self.client_panel(panel) else {
            return;
        };
        let Ok(text) = CString::new(text) else {
            return;
        };
        let function: SetLabelTextFn = unsafe { transmute(self.offsets.set_label_text) };
        unsafe { function(client, text.as_ptr(), 0, true, false) };
    }

    fn ui_scale(&self, panel: usize) -> f32 {
        let window = panel
            .checked_add(self.offsets.parent_window)
            .and_then(read_usize);
        let scale = window
            .and_then(|window| window.checked_add(self.offsets.ui_scale_factor))
            .and_then(|address| unsafe { platform::read::<f32>(address) })
            .unwrap_or(1.0);
        scale.clamp(0.1, 10.0)
    }

    fn set_property(&self, panel: usize, mut property: RawProperty) {
        let Some(style) = panel.checked_add(self.offsets.panel_style) else {
            return;
        };
        let function: SetStylePropertyFn = unsafe { transmute(self.offsets.set_style_property) };
        unsafe { function(style, property.as_ptr(), true) };
    }

    fn property(&self, index: usize) -> Option<RawProperty> {
        let symbols = self.symbols.as_ref()?;
        Some(RawProperty::new(
            self.offsets.style_vmts[index],
            symbols[index],
        ))
    }

    fn set_width_percent(&self, panel: usize, value: f32) {
        if let Some(mut property) = self.property(STYLE_WIDTH) {
            property.put_percent(12, value);
            self.set_property(panel, property);
        }
    }

    fn set_width_pixels(&self, panel: usize, value: f32) {
        if let Some(mut property) = self.property(STYLE_WIDTH) {
            property.put_pixels(12, value);
            self.set_property(panel, property);
        }
    }

    fn set_fill_width(&self, panel: usize, value: f32) {
        if let Some(mut property) = self.property(STYLE_WIDTH) {
            property.put_fill(12, value);
            self.set_property(panel, property);
        }
    }

    fn set_height_pixels(&self, panel: usize, value: f32) {
        if let Some(mut property) = self.property(STYLE_HEIGHT) {
            property.put_pixels(12, value);
            self.set_property(panel, property);
        }
    }

    fn set_position(&self, panel: usize, x: f32, y: f32) {
        if let Some(mut property) = self.property(STYLE_POSITION) {
            property.put_pixels(12, x);
            property.put_pixels(20, y);
            property.put_pixels(28, 0.0);
            self.set_property(panel, property);
        }
    }

    fn set_align(&self, panel: usize, horizontal: u8, vertical: u8) {
        if let Some(mut property) = self.property(STYLE_ALIGN) {
            property.put_u8(10, horizontal);
            property.put_u8(11, vertical);
            self.set_property(panel, property);
        }
    }

    fn set_flow(&self, panel: usize, direction: u8) {
        if let Some(mut property) = self.property(STYLE_FLOW_CHILDREN) {
            property.put_u8(10, direction);
            self.set_property(panel, property);
        }
    }

    fn set_font(&self, panel: usize, size: f32, weight: i8) {
        let Some(allocator) = self.allocator else {
            return;
        };
        let Some(family) = allocator.allocate(FONT_FAMILY.len() + 1) else {
            return;
        };
        unsafe {
            std::ptr::copy_nonoverlapping(
                FONT_FAMILY.as_ptr(),
                family as *mut u8,
                FONT_FAMILY.len(),
            );
            std::ptr::write((family + FONT_FAMILY.len()) as *mut u8, 0);
        }

        if let Some(mut property) = self.property(STYLE_FONT) {
            property.put_usize(16, family);
            property.put_f32(24, size);
            property.put_i8(28, FONT_STYLE_UNSET);
            property.put_i8(29, weight);
            property.put_i8(30, FONT_STRETCH_UNSET);
            self.set_property(panel, property);
        }
    }

    fn set_mix_blend_mode(&self, panel: usize, mode: u8) {
        if let Some(mut property) = self.property(STYLE_MIX_BLEND_MODE) {
            property.put_u8(10, mode);
            property.put_u8(11, 1);
            self.set_property(panel, property);
        }
    }

    fn set_text_align(&self, panel: usize, align: u8) {
        if let Some(mut property) = self.property(STYLE_TEXT_ALIGN) {
            property.put_i8(10, align as i8);
            self.set_property(panel, property);
        }
    }

    fn set_color(&self, panel: usize, color: [u8; 4]) {
        if let Some(mut property) = self.property(STYLE_FOREGROUND_COLOR) {
            property.put_i32(16, 1);
            property.put_i32(20, 1);
            property.put_brush_color(24, color);
            self.set_property(panel, property);
        }
    }

    fn set_background_color(&self, panel: usize, color: [u8; 4]) {
        if let Some(mut property) = self.property(STYLE_BACKGROUND_COLOR) {
            property.put_i32(16, 1);
            property.put_i32(20, 1);
            property.put_brush_color(24, color);
            property.put_f32(48, -1.0);
            self.set_property(panel, property);
        }
    }

    fn set_margin(&self, panel: usize, left: f32, top: f32, right: f32, bottom: f32) {
        if let Some(mut property) = self.property(STYLE_MARGIN) {
            property.put_pixels(12, left);
            property.put_pixels(20, top);
            property.put_pixels(28, right);
            property.put_pixels(36, bottom);
            self.set_property(panel, property);
        }
    }

    fn set_opacity(&self, panel: usize, value: f32) {
        if let Some(mut property) = self.property(STYLE_OPACITY) {
            property.put_f32(12, value.clamp(0.0, 1.0));
            self.set_property(panel, property);
        }
    }

    fn set_border_radius(&self, panel: usize, radius: f32) {
        if let Some(mut property) = self.property(STYLE_BORDER_RADIUS) {
            for corner in 0..4 {
                let offset = 12 + corner * 16;
                property.put_pixels(offset, radius);
                property.put_pixels(offset + 8, radius);
            }
            self.set_property(panel, property);
        }
    }

    fn run_script(&self, engine: usize, context: usize, script: &str) {
        let Ok(script) = CString::new(script) else {
            return;
        };
        type RunScriptFn = unsafe extern "C" fn(
            engine: usize,
            context: usize,
            script: *const c_char,
            origin_file: *const c_char,
            line: u64,
        );
        let function: RunScriptFn = unsafe { transmute(self.offsets.run_script) };
        unsafe {
            function(engine, context, script.as_ptr(), c"".as_ptr(), 1);
        }
    }
}

fn bombsite_icon(site: i32) -> Option<&'static CStr> {
    match site {
        0 => Some(BOMB_SITE_A),
        1 => Some(BOMB_SITE_B),
        _ => None,
    }
}

fn plant_colors(can_finish: Option<bool>) -> ([u8; 4], [u8; 4]) {
    match can_finish {
        Some(true) => ([0, 77, 0, 127], [0, 180, 0, 255]),
        Some(false) => ([77, 0, 0, 127], [255, 0, 0, 255]),
        None => ([0, 0, 0, 127], [255, 255, 255, 255]),
    }
}

fn read_style_symbols(map: usize) -> Result<[u8; STYLE_COUNT], String> {
    if map == 0 {
        return Err("symbol map address is null".to_owned());
    }
    let count = read_i32(map + 20).ok_or_else(|| format!("cannot read count at {map:#x}"))?;
    let memory = read_usize(map + 8).ok_or_else(|| format!("cannot read memory at {map:#x}"))?;
    if count < 0 || count > 4096 {
        return Err(format!("invalid symbol count {count} at {map:#x}"));
    }
    if count == 0 {
        return Err(format!("symbol map at {map:#x} is empty"));
    }

    let mut symbols = [0xFFu8; STYLE_COUNT];
    for index in 0..count as usize {
        let node = memory + index * 32;
        let key = read_usize(node + 16).ok_or_else(|| format!("cannot read key at {node:#x}"))?;
        let Some(name) = platform::read_cstring(key, 256) else {
            continue;
        };
        if let Some(target) = STYLE_SYMBOL_NAMES
            .iter()
            .position(|candidate| *candidate == name)
        {
            symbols[target] = read_value::<u8>(node + 24)
                .ok_or_else(|| format!("cannot read value at {node:#x}"))?;
        }
    }

    let missing: Vec<_> = STYLE_SYMBOL_NAMES
        .iter()
        .zip(symbols)
        .filter(|(_, symbol)| *symbol == 0xFF)
        .map(|(name, _)| *name)
        .collect();
    if missing.is_empty() {
        Ok(symbols)
    } else {
        Err(format!("missing from symbol map: {}", missing.join(", ")))
    }
}

fn read_value<T: Copy>(address: usize) -> Option<T> {
    let ranges = platform::readable_ranges();
    if !platform::contains_readable(&ranges, address, size_of::<T>()) {
        return None;
    }
    unsafe { platform::read::<T>(address) }
}

fn read_usize(address: usize) -> Option<usize> {
    read_value::<usize>(address).filter(|value| *value != 0)
}

fn read_i32(address: usize) -> Option<i32> {
    read_value::<i32>(address)
}

const _: () = assert!(align_of::<RawProperty>() == 8);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plant_colours_match_osiris() {
        assert_eq!(
            plant_colors(Some(true)),
            ([0, 77, 0, 127], [0, 180, 0, 255])
        );
        assert_eq!(
            plant_colors(Some(false)),
            ([77, 0, 0, 127], [255, 0, 0, 255])
        );
        assert_eq!(plant_colors(None), ([0, 0, 0, 127], [255, 255, 255, 255]));
    }

    #[test]
    fn bomb_icons_match_osiris() {
        assert_eq!(
            bombsite_icon(0).unwrap().to_bytes(),
            b"s2r://panorama/images/icons/ui/map_bombzone_a.vsvg"
        );
        assert_eq!(
            bombsite_icon(1).unwrap().to_bytes(),
            b"s2r://panorama/images/icons/ui/map_bombzone_b.vsvg"
        );
        assert!(bombsite_icon(2).is_none());
    }
}
