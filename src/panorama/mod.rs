//! Minimal Panorama bridge for the HUD, ESP and settings menu.
//!
//! The game already owns a complete UI engine. This module only needs to run
//! JavaScript inside it and exchange a few strings through panel attributes.
//! Everything visual is built from Panorama panels in the injected scripts;
//! the Rust side only decides what the scripts should contain.

mod hud;
mod menu;
mod patterns;

pub use patterns::PanoramaOffsets;

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::mem::{size_of, transmute};
use std::time::{Duration, Instant};

use crate::config::Config;
use crate::features::Frame;
use crate::ingame_ui;
use crate::logging;
use crate::platform;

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

const CMD_ATTRIBUTE: &CStr = c"vk_cmd";
const READY_ATTRIBUTE: &CStr = c"vk_ready";
const HUD_READY_ATTRIBUTE: &CStr = c"vk_hud_ready";

/// Runtime state for the Panorama bridge.
pub struct Panorama {
    offsets: PanoramaOffsets,
    cmd_symbol: Option<i16>,
    ready_symbol: Option<i16>,
    hud_ready_symbol: Option<i16>,
    menu_ready: bool,
    menu_open: bool,
    pending_open_at: Option<Instant>,
    last_hud_update: Instant,
    available_logged: bool,
    hud_warned: bool,
    hud_was_ready: bool,
}

impl Panorama {
    pub fn new(offsets: PanoramaOffsets) -> Self {
        Self {
            offsets,
            cmd_symbol: None,
            ready_symbol: None,
            hud_ready_symbol: None,
            menu_ready: false,
            menu_open: false,
            pending_open_at: None,
            last_hud_update: Instant::now(),
            available_logged: false,
            hud_warned: false,
            hud_was_ready: false,
        }
    }

    /// Applies menu commands and handles the INSERT request.
    ///
    /// Returns config mutations as `(key, value)` pairs. The caller applies
    /// them before ticking the features so a settings change is visible in the
    /// same frame.
    pub fn poll_commands(&mut self, config: &Config) -> Vec<(String, String)> {
        let Some(engine) = self.engine() else {
            ingame_ui::set_panorama_available(false);
            return Vec::new();
        };
        if !self.ensure_symbols(engine) {
            return Vec::new();
        }
        let main = self.main_menu();
        let hud = self.hud_panel();
        if main.is_none() && hud.is_none() {
            ingame_ui::set_panorama_available(false);
            return Vec::new();
        }
        ingame_ui::set_panorama_available(true);
        if !self.available_logged {
            self.available_logged = true;
            if main.is_some() {
                logging::info("panorama: main menu panel found");
            } else {
                logging::info("panorama: HUD panel found; menu opens the game menu");
            }
        }

        let visible = main.map(|panel| self.panel_visible(panel)).unwrap_or(false);
        if !visible {
            self.menu_open = false;
        }

        let ready = main.is_some_and(|panel| {
            self.get_attribute(panel, self.ready_symbol, "")
                .is_some_and(|value| value == "1")
        });
        if let Some(main) = main {
            if !ready && visible {
                self.run_script(engine, main, &menu::create_script(config));
                self.menu_ready = self
                    .get_attribute(main, self.ready_symbol, "")
                    .is_some_and(|value| value == "1");
                if self.menu_ready {
                    logging::info("panorama: settings menu created");
                }
            } else {
                self.menu_ready = ready;
            }
        } else {
            self.menu_ready = false;
        }

        if ingame_ui::take_panorama_toggle() {
            if let Some(main) = main {
                if self.menu_open && visible {
                    self.run_script(
                        engine,
                        main,
                        "GameInterfaceAPI.ConsoleCommand('gameui_hide');",
                    );
                    self.menu_open = false;
                    self.pending_open_at = None;
                } else if visible {
                    self.open_menu(engine, main);
                } else if self.pending_open_at.is_none() {
                    let context = hud.unwrap_or(main);
                    self.run_script(
                        engine,
                        context,
                        "GameInterfaceAPI.ConsoleCommand('gameui_activate');",
                    );
                    self.pending_open_at = Some(Instant::now());
                    logging::info("panorama: requesting the game menu");
                }
            } else if let Some(context) = hud {
                if self.pending_open_at.is_none() {
                    self.run_script(
                        engine,
                        context,
                        "GameInterfaceAPI.ConsoleCommand('gameui_activate');",
                    );
                    self.pending_open_at = Some(Instant::now());
                    logging::info("panorama: requesting the game menu");
                }
            }
        }

        if let Some(started) = self.pending_open_at {
            if let Some(main) = main {
                if visible && self.menu_ready {
                    self.open_menu(engine, main);
                } else if started.elapsed() > Duration::from_secs(3) {
                    self.pending_open_at = None;
                    logging::warn("panorama: menu did not become ready after gameui_activate");
                }
            } else if started.elapsed() > Duration::from_secs(3) {
                self.pending_open_at = None;
                logging::warn("panorama: game menu did not appear after gameui_activate");
            }
        }

        let Some(main) = main else {
            return Vec::new();
        };

        let mut commands = Vec::new();
        if self.menu_ready {
            if let Some(raw) = self.get_attribute(main, self.cmd_symbol, "") {
                if !raw.is_empty() {
                    self.set_attribute(main, self.cmd_symbol, "");
                    for line in raw.lines() {
                        let Some((key, value)) = line.split_once('=') else {
                            continue;
                        };
                        let key = key.trim();
                        let value = value.trim();
                        if !key.is_empty() {
                            commands.push((key.to_owned(), value.to_owned()));
                        }
                    }
                }
            }
        }
        commands
    }

    /// Updates the Panorama HUD and ESP from the latest frame.
    pub fn update(&mut self, config: &Config, frame: &Frame, in_game: bool, debug_text: &str) {
        let now = Instant::now();
        if now.duration_since(self.last_hud_update) < Duration::from_millis(50) {
            return;
        }
        self.last_hud_update = now;

        let Some(engine) = self.engine() else {
            return;
        };
        if !self.ensure_symbols(engine) {
            return;
        }
        let Some(hud) = self.hud_panel() else {
            ingame_ui::set_panorama_hud_available(false);
            return;
        };
        let ready = self
            .get_attribute(hud, self.hud_ready_symbol, "")
            .is_some_and(|value| value == "1");
        if !ready {
            if self.hud_was_ready {
                self.hud_was_ready = false;
                logging::warn("panorama: HUD root disappeared; using the X11 overlay");
            }
            ingame_ui::set_panorama_hud_available(false);
            self.run_script(engine, hud, hud::CREATE_SCRIPT);
            if !self
                .get_attribute(hud, self.hud_ready_symbol, "")
                .is_some_and(|value| value == "1")
            {
                if !self.hud_warned {
                    self.hud_warned = true;
                    logging::warn("panorama: HUD create script did not mark the panel");
                }
                return;
            }
            self.hud_warned = false;
            self.hud_was_ready = true;
            logging::info("panorama: HUD panels created");
        } else {
            self.hud_was_ready = true;
        }
        ingame_ui::set_panorama_hud_available(true);

        let script = hud::update_script(
            frame,
            in_game,
            config.screen_width,
            config.screen_height,
            debug_text,
            config.debug_enabled,
        );
        self.run_script(engine, hud, &script);
    }

    fn open_menu(&mut self, engine: usize, main: usize) {
        if !self.menu_ready {
            self.pending_open_at = Some(Instant::now());
            return;
        }
        self.run_script(
            engine,
            main,
            "MainMenu.NavigateToTab('VibeKillMenuTab','');",
        );
        self.menu_open = true;
        self.pending_open_at = None;
    }

    fn ensure_symbols(&mut self, engine: usize) -> bool {
        if self.cmd_symbol.is_some()
            && self.ready_symbol.is_some()
            && self.hud_ready_symbol.is_some()
        {
            return true;
        }
        let make: MakeSymbolFn = unsafe { transmute(self.offsets.make_symbol) };
        unsafe {
            self.cmd_symbol = Some(make(0, CMD_ATTRIBUTE.as_ptr()));
            self.ready_symbol = Some(make(0, READY_ATTRIBUTE.as_ptr()));
            self.hud_ready_symbol = Some(make(0, HUD_READY_ATTRIBUTE.as_ptr()));
        }
        let _ = engine;
        true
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

    fn panel_visible(&self, panel: usize) -> bool {
        read_checked::<u8>(panel + self.offsets.panel_flags)
            .map(|flags| flags & 1 != 0)
            .unwrap_or(false)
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

    #[test]
    fn generated_scripts_use_the_same_attribute_names() {
        let config = Config::default();
        let menu = menu::create_script(&config);
        assert!(menu.contains(CMD_ATTRIBUTE.to_str().unwrap()));
        assert!(menu.contains(READY_ATTRIBUTE.to_str().unwrap()));
        assert!(hud::CREATE_SCRIPT.contains(HUD_READY_ATTRIBUTE.to_str().unwrap()));
    }
}
