//! SDL input helpers shared by the runtime and the Panorama bridge.
//!
//! The game already loads SDL and pumps its events, so the shared library only
//! resolves the few entry points it needs and reads the live keyboard/mouse
//! state. No extra window or display connection is created.

use std::ffi::c_void;
use std::os::raw::{c_char, c_int};
use std::sync::OnceLock;

use crate::logging;

/// `SDL_SCANCODE_INSERT`.
const SDL_SCANCODE_INSERT: usize = 73;

#[link(name = "c")]
extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

const RTLD_LAZY: c_int = 1;
const RTLD_NOLOAD: c_int = 0x00004;

type SdlGetKeyboardState = unsafe extern "C" fn(*mut c_int) -> *const u8;
type SdlGetMouseState = unsafe extern "C" fn(*mut c_int, *mut c_int) -> u32;
type SdlGetKeyboardFocus = unsafe extern "C" fn() -> *mut c_void;
type SdlGetMouseFocus = unsafe extern "C" fn() -> *mut c_void;
type SdlGetWindowSize = unsafe extern "C" fn(*mut c_void, *mut c_int, *mut c_int);

/// SDL keyboard, mouse and window state.
struct Sdl {
    get_keyboard_state: SdlGetKeyboardState,
    get_mouse_state: SdlGetMouseState,
    get_keyboard_focus: Option<SdlGetKeyboardFocus>,
    get_mouse_focus: Option<SdlGetMouseFocus>,
    get_window_size: Option<SdlGetWindowSize>,
}

impl Sdl {
    /// Tries SDL3 first (CS2 ships SDL3), then SDL2.
    /// Prefers an already-loaded copy (RTLD_NOLOAD) so we share the game's
    /// state instead of creating a second, always-empty SDL instance.
    fn load() -> Option<Self> {
        unsafe {
            for library in [c"libSDL3.so.0", c"libSDL2-2.0.so.0"] {
                for flags in [RTLD_NOLOAD | RTLD_LAZY, RTLD_LAZY] {
                    let handle = dlopen(library.as_ptr(), flags);
                    if handle.is_null() {
                        continue;
                    }
                    let kb = dlsym(handle, c"SDL_GetKeyboardState".as_ptr());
                    let mouse = dlsym(handle, c"SDL_GetMouseState".as_ptr());
                    if kb.is_null() || mouse.is_null() {
                        continue;
                    }
                    let keyboard_focus = dlsym(handle, c"SDL_GetKeyboardFocus".as_ptr());
                    let mouse_focus = dlsym(handle, c"SDL_GetMouseFocus".as_ptr());
                    let window_size = dlsym(handle, c"SDL_GetWindowSize".as_ptr());
                    return Some(Self {
                        get_keyboard_state: std::mem::transmute(kb),
                        get_mouse_state: std::mem::transmute(mouse),
                        get_keyboard_focus: (!keyboard_focus.is_null())
                            .then(|| std::mem::transmute(keyboard_focus)),
                        get_mouse_focus: (!mouse_focus.is_null())
                            .then(|| std::mem::transmute(mouse_focus)),
                        get_window_size: (!window_size.is_null())
                            .then(|| std::mem::transmute(window_size)),
                    });
                }
            }
            None
        }
    }

    fn insert_down(&self) -> Option<bool> {
        self.key_down(SDL_SCANCODE_INSERT as u16)
    }

    fn key_down(&self, scancode: u16) -> Option<bool> {
        let state = unsafe { (self.get_keyboard_state)(std::ptr::null_mut()) };
        if state.is_null() {
            return None;
        }
        Some(unsafe { *state.add(scancode as usize) } != 0)
    }

    fn mouse_down(&self, button: u8) -> Option<bool> {
        if !(1..=32).contains(&button) {
            return None;
        }
        let state = unsafe { (self.get_mouse_state)(std::ptr::null_mut(), std::ptr::null_mut()) };
        Some(state & (1u32 << (button - 1)) != 0)
    }

    fn screen_size(&self) -> Option<(u32, u32)> {
        let window = self
            .get_keyboard_focus
            .and_then(|focus| {
                let window = unsafe { focus() };
                (!window.is_null()).then_some(window)
            })
            .or_else(|| {
                self.get_mouse_focus.and_then(|focus| {
                    let window = unsafe { focus() };
                    (!window.is_null()).then_some(window)
                })
            })?;
        let get_window_size = self.get_window_size?;
        let (mut width, mut height) = (0, 0);
        unsafe { get_window_size(window, &mut width, &mut height) };
        (width > 0 && height > 0).then_some((width as u32, height as u32))
    }
}

/// Resolves SDL lazily, on first use. The library is already loaded by the
/// game, so this is not a blocking load.
fn sdl() -> Option<&'static Sdl> {
    static SDL: OnceLock<Option<Sdl>> = OnceLock::new();
    let loaded = SDL.get_or_init(|| {
        let loaded = Sdl::load();
        if loaded.is_none() {
            logging::warn("SDL input unavailable; INSERT hotkey and mouse bindings are disabled");
        }
        loaded
    });
    loaded.as_ref()
}

pub fn keyboard_key_down(scancode: u16) -> Option<bool> {
    sdl()?.key_down(scancode)
}

/// Reads the physical INSERT key from SDL. The menu toggle is driven from the
/// game thread, so it works even when no Panorama panel owns keyboard focus.
pub fn insert_key_down() -> Option<bool> {
    sdl()?.insert_down()
}

/// Reads a mouse button (1 = left, 2 = middle, 3 = right, 4/5 = side buttons).
pub fn mouse_button_down(button: u8) -> Option<bool> {
    sdl()?.mouse_down(button)
}

/// Current game window size, used for world-to-screen projection.
pub fn screen_size() -> Option<(u32, u32)> {
    sdl()?.screen_size()
}
