//! Minimal Panorama bridge for the in-game HUD.
//!
//! The game already owns a complete UI engine. This module only needs to run
//! JavaScript inside it and exchange a few strings through panel attributes.
//! Everything visual is built from Panorama panels in the injected scripts;
//! the Rust side only decides what the scripts should contain.

pub(crate) mod hud;
mod native;
pub(crate) mod patterns;

pub use patterns::PanoramaOffsets;

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::mem::{size_of, transmute};
use std::time::{Duration, Instant};

use crate::config::Config;
use crate::core::logging;
use crate::core::platform;
use crate::features::{Frame, KillfeedPreserverView};
use native::NativeHud;

type RunScriptFn = unsafe extern "C" fn(
    engine: *mut c_void,
    context: *mut c_void,
    script: *const c_char,
    origin_file: *const c_char,
    line: u64,
);
type MakeSymbolFn = unsafe extern "C" fn(symbol_type: c_int, text: *const c_char) -> i16;
type GetAttributeFn =
    unsafe extern "C" fn(panel: *mut c_void, symbol: i16, default: *const c_char) -> *const c_char;
type SetAttributeFn = unsafe extern "C" fn(panel: *mut c_void, symbol: i16, value: *const c_char);

const HUD_READY_ATTRIBUTE: &CStr = c"vk_hud_ready";
const HUD_DIAG_ATTRIBUTE: &CStr = c"vk_hud_diag";
const KILLFEED_KILLER_CLASS: &CStr = c"DeathNotice_Killer";
const KILLFEED_SPAWN_TIME: &CStr = c"SpawnTime";
const FRAME_FLAG_HAS_OWN_LAYOUT_FILE: u8 = 0x40;
/// The HUD is a DOM/JS layer; rewriting it every rendered frame makes Panorama
/// relayout and repaint at 300+ Hz. 30 Hz is indistinguishable in game and
/// takes the UI cost off the render thread's critical path.
const HUD_UPDATE_INTERVAL: Duration = Duration::from_millis(33);

/// Deletes every panel this cheat created. Runs against both the HUD and the
/// main-menu context so it works no matter which one is alive.
const REMOVE_SCRIPT: &str = r##"(function(){
  var find=function(p,n){if(!p)return null;var v=p.FindChildTraverse(n);if(!v&&p.FindChildInLayoutFile)v=p.FindChildInLayoutFile(n);if(!v){try{v=$('#'+n);}catch(e){}}return v;};
  var ids=['VK_HUD_ROOT','VK_MENU_ROOT','VK_BombTimer','VK_PlantAlert'];
  var ctx=$.GetContextPanel();
  var hosts=[ctx, ctx&&ctx.GetParent?ctx.GetParent():null];
  for(var i=0;i<hosts.length;i++){
    var host=hosts[i];
    if(!host)continue;
    for(var j=0;j<ids.length;j++){
      var el=find(host,ids[j]);
      if(el)el.DeleteAsync(0);
    }
  }
})();"##;

/// Runtime state for the Panorama bridge.
pub struct Panorama {
    offsets: PanoramaOffsets,
    native: Option<NativeHud>,
    hud_ready_symbol: Option<i16>,
    hud_diag_symbol: Option<i16>,
    killfeed_killer_symbol: Option<i16>,
    killfeed_spawn_time_symbol: Option<i16>,
    available_logged: bool,
    hud_warned: bool,
    hud_was_ready: bool,
    next_update: Option<Instant>,
}

impl Panorama {
    pub fn new(offsets: PanoramaOffsets) -> Self {
        let native = offsets.native.as_ref().cloned().map(NativeHud::new);
        Self {
            offsets,
            native,
            hud_ready_symbol: None,
            hud_diag_symbol: None,
            killfeed_killer_symbol: None,
            killfeed_spawn_time_symbol: None,
            available_logged: false,
            hud_warned: false,
            hud_was_ready: false,
            next_update: None,
        }
    }

    /// Updates the Panorama HUD from the latest frame.
    pub fn update(&mut self, config: &Config, frame: &Frame, in_game: bool) {
        let now = Instant::now();
        if self.next_update.is_some_and(|next| now < next) {
            return;
        }
        self.next_update = Some(now + HUD_UPDATE_INTERVAL);

        let Some(engine) = self.engine() else {
            return;
        };
        if !self.ensure_symbols(engine) {
            return;
        }
        let Some(hud) = self.hud_panel() else {
            return;
        };
        let ready = self
            .get_attribute(hud, self.hud_ready_symbol, "")
            .is_some_and(|value| value == "1");
        if !ready {
            if self.hud_was_ready {
                self.hud_was_ready = false;
                logging::warn("panorama: HUD root disappeared; recreating HUD panels");
            }
            self.run_script(engine, hud, hud::CREATE_SCRIPT);
            if !self
                .get_attribute(hud, self.hud_ready_symbol, "")
                .is_some_and(|value| value == "1")
            {
                if !self.hud_warned {
                    self.hud_warned = true;
                    let diag = self.hud_diag().unwrap_or_default();
                    logging::warn(format!(
                        "panorama: HUD create script did not mark the panel ({diag})"
                    ));
                }
                return;
            }
            self.hud_warned = false;
            self.hud_was_ready = true;
            logging::info("panorama: HUD panels created");
            if let Some(diag) = self.hud_diag() {
                logging::info(format!("panorama: HUD panels {diag}"));
            }
        } else {
            self.hud_was_ready = true;
        }
        let native_bombs = self
            .native
            .as_mut()
            .map(|native| native.update(engine, hud, frame, in_game))
            .unwrap_or(false);
        self.update_killfeed(hud, frame.killfeed_preserver.as_ref());
        let script = hud::update_script(
            frame,
            in_game,
            config.screen_width,
            config.screen_height,
            config.debug_enabled,
            native_bombs,
        );
        self.run_script(engine, hud, &script);
    }

    fn ensure_symbols(&mut self, engine: usize) -> bool {
        if self.hud_ready_symbol.is_some()
            && self.hud_diag_symbol.is_some()
            && self.killfeed_killer_symbol.is_some()
            && self.killfeed_spawn_time_symbol.is_some()
        {
            return true;
        }
        let make: MakeSymbolFn = unsafe { transmute(self.offsets.make_symbol) };
        unsafe {
            self.hud_ready_symbol = Some(make(0, HUD_READY_ATTRIBUTE.as_ptr()));
            self.hud_diag_symbol = Some(make(0, HUD_DIAG_ATTRIBUTE.as_ptr()));
            self.killfeed_killer_symbol = Some(make(0, KILLFEED_KILLER_CLASS.as_ptr()));
            self.killfeed_spawn_time_symbol = Some(make(0, KILLFEED_SPAWN_TIME.as_ptr()));
        }
        let _ = engine;
        true
    }

    fn update_killfeed(&self, hud: usize, view: Option<&KillfeedPreserverView>) {
        let Some(view) = view else {
            return;
        };
        let (Some(killer), Some(spawn_time)) =
            (self.killfeed_killer_symbol, self.killfeed_spawn_time_symbol)
        else {
            return;
        };
        if self.offsets.child_panels == 0
            || self.offsets.panel_id == 0
            || self.offsets.panel_classes == 0
        {
            return;
        }
        let Some(notice) = self.find_child(hud, "HudDeathNotice", 0) else {
            return;
        };
        let Some(visible) = self.find_child(notice, "VisibleNotices", 0) else {
            return;
        };
        let Some(vector) = visible.checked_add(self.offsets.child_panels) else {
            return;
        };
        let Some(count) = read_checked::<i32>(vector) else {
            return;
        };
        if count <= 0 || count > 4096 {
            return;
        }
        let Some(memory) = read_checked::<usize>(vector + 8) else {
            return;
        };
        let value = format!("{}.0", view.curtime.max(0.0) as u64);
        for index in 0..count as usize {
            let Some(child) = read_checked::<usize>(memory + index * size_of::<usize>()) else {
                continue;
            };
            if child == 0 || !self.has_class(child, killer) {
                continue;
            }
            let spawn = self
                .get_attribute(child, Some(spawn_time), "0")
                .and_then(|value| value.parse::<f32>().ok())
                .unwrap_or(0.0);
            if view.round_start_time <= spawn {
                self.set_attribute(child, Some(spawn_time), &value);
            }
        }
    }

    fn find_child(&self, panel: usize, id: &str, depth: usize) -> Option<usize> {
        if depth > 32 {
            return None;
        }
        let vector = panel.checked_add(self.offsets.child_panels)?;
        let count = read_checked::<i32>(vector)?;
        if count <= 0 || count > 4096 {
            return None;
        }
        let memory = read_checked::<usize>(vector + 8)?;

        for index in 0..count as usize {
            let child = read_checked::<usize>(memory + index * size_of::<usize>())?;
            if self.panel_id(child).as_deref() == Some(id) {
                return Some(child);
            }
        }

        for index in 0..count as usize {
            let child = read_checked::<usize>(memory + index * size_of::<usize>())?;
            if !self.has_own_layout(child) {
                if let Some(found) = self.find_child(child, id, depth + 1) {
                    return Some(found);
                }
            }
        }
        None
    }

    fn panel_id(&self, panel: usize) -> Option<String> {
        let string = read_checked::<usize>(panel.checked_add(self.offsets.panel_id)?)?;
        platform::read_cstring(string, 256)
    }

    fn has_own_layout(&self, panel: usize) -> bool {
        let Some(address) = panel.checked_add(self.offsets.panel_flags) else {
            return true;
        };
        read_checked::<u8>(address)
            .map(|flags| flags & FRAME_FLAG_HAS_OWN_LAYOUT_FILE != 0)
            .unwrap_or(true)
    }

    fn has_class(&self, panel: usize, class: i16) -> bool {
        let Some(vector) = panel.checked_add(self.offsets.panel_classes) else {
            return false;
        };
        let Some(count) = read_checked::<i32>(vector) else {
            return false;
        };
        if count <= 0 || count > 4096 {
            return false;
        }
        let Some(memory) = read_checked::<usize>(vector + 8) else {
            return false;
        };
        (0..count as usize)
            .any(|index| read_checked::<i16>(memory + index * size_of::<i16>()) == Some(class))
    }

    /// Deletes the injected HUD and menu roots from the game UI.
    ///
    /// Called from the disable path. The bridge keeps no panel handles of its
    /// own, so the script finds the roots by id under both contexts.
    pub fn remove(&mut self) {
        let Some(engine) = self.engine() else {
            return;
        };
        if !self.ensure_symbols(engine) {
            return;
        }
        if let Some(native) = self.native.as_mut() {
            native.remove(engine);
        }
        let mut ran = false;
        for panel in [self.hud_panel(), self.main_menu()].into_iter().flatten() {
            self.run_script(engine, panel, REMOVE_SCRIPT);
            ran = true;
        }
        if ran {
            logging::info("panorama: removed injected panels");
        }
        self.hud_was_ready = false;
    }

    /// Returns the latest HUD layout diagnostic emitted by the update script.
    pub fn hud_diag(&mut self) -> Option<String> {
        let engine = self.engine()?;
        if !self.ensure_symbols(engine) {
            return None;
        }
        let hud = self.hud_panel()?;
        self.get_attribute(hud, self.hud_diag_symbol, "")
    }

    fn engine(&self) -> Option<usize> {
        read_checked::<usize>(self.offsets.ui_engine_global).filter(|engine| *engine != 0)
    }

    fn main_menu(&self) -> Option<usize> {
        panel_from_global(self.offsets.main_menu_global)
    }

    fn hud_panel(&self) -> Option<usize> {
        panel_from_global(self.offsets.hud_global)
    }

    fn get_attribute(&self, panel: usize, symbol: Option<i16>, default: &str) -> Option<String> {
        let symbol = symbol?;
        let vmt = read_checked::<usize>(panel)?;
        if vmt == 0 {
            return None;
        }
        let address = read_checked::<usize>(vmt + self.offsets.get_attribute_string)?;
        if address == 0 {
            return None;
        }
        let default = CString::new(default).ok()?;
        let function: GetAttributeFn = unsafe { transmute(address) };
        let value = unsafe { function(panel as *mut c_void, symbol, default.as_ptr()) };
        if value.is_null() {
            return None;
        }
        unsafe { CStr::from_ptr(value) }
            .to_str()
            .ok()
            .map(str::to_owned)
    }

    fn set_attribute(&self, panel: usize, symbol: Option<i16>, value: &str) {
        let Some(symbol) = symbol else {
            return;
        };
        let Some(vmt) = read_checked::<usize>(panel) else {
            return;
        };
        if vmt == 0 {
            return;
        }
        let Some(address) = read_checked::<usize>(vmt + self.offsets.set_attribute_string) else {
            return;
        };
        if address == 0 {
            return;
        }
        let Ok(value) = CString::new(value) else {
            return;
        };
        let function: SetAttributeFn = unsafe { transmute(address) };
        unsafe { function(panel as *mut c_void, symbol, value.as_ptr()) };
    }

    fn run_script(&self, engine: usize, context: usize, script: &str) {
        let Ok(script) = CString::new(script) else {
            logging::warn("panorama: script contains a NUL byte");
            return;
        };
        let function: RunScriptFn = unsafe { transmute(self.offsets.run_script) };
        unsafe {
            function(
                engine as *mut c_void,
                context as *mut c_void,
                script.as_ptr(),
                c"".as_ptr(),
                1,
            );
        }
    }
}

fn panel_from_global(global: usize) -> Option<usize> {
    let client_panel = read_checked::<usize>(global)?;
    if client_panel == 0 {
        return None;
    }
    let ui_panel = read_checked::<usize>(client_panel + 8)?;
    (ui_panel != 0).then_some(ui_panel)
}

fn read_checked<T: Copy>(address: usize) -> Option<T> {
    if address == 0 {
        return None;
    }
    let ranges = platform::readable_ranges();
    if !platform::contains_readable(&ranges, address, size_of::<T>()) {
        return None;
    }
    unsafe { platform::read::<T>(address) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unreadable_addresses() {
        assert!(read_checked::<usize>(0).is_none());
        assert!(read_checked::<usize>(1).is_none());
    }
}
