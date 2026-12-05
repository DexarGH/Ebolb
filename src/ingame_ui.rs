//! SDL input helpers shared by the runtime and the Panorama bridge.
//!
//! The game already loads SDL and pumps its events, so the shared library only
//! resolves the few entry points it needs and reads the live keyboard/mouse
//! state. No extra window or display connection is created.

use std::ffi::c_void;
use std::os::raw::{c_char, c_int};
use std::sync::atomic::{AtomicU32, AtomicU8, Ordering};
use std::sync::OnceLock;

use crate::logging;

/// `SDL_SCANCODE_INSERT`.
const SDL_SCANCODE_INSERT: usize = 73;

/// `SDL_WINDOW_MINIMIZED`. Same bit in SDL2 and SDL3.
pub const SDL_WINDOW_MINIMIZED: u32 = 0x40;

/// Size of the array returned by `SDL_GetKeyboardState`.
const SDL_NUM_SCANCODES: usize = 512;

/// A currently held physical input, used by the menu's bind capture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhysicalInput {
    /// SDL scancode.
    Key(u16),
    /// SDL mouse button number (1 = left, 2 = middle, 3 = right, ...).
    Mouse(u8),
}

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
type SdlGetWindowID = unsafe extern "C" fn(*mut c_void) -> u32;
type SdlGetWindowFromID = unsafe extern "C" fn(u32) -> *mut c_void;
type SdlGetWindowFlags = unsafe extern "C" fn(*mut c_void) -> u32;
type SdlGetCurrentVideoDriver = unsafe extern "C" fn() -> *const c_char;
type Sdl3SetRelative = unsafe extern "C" fn(*mut c_void, bool) -> bool;
type Sdl2SetRelative = unsafe extern "C" fn(c_int) -> c_int;
type Sdl3GetRelative = unsafe extern "C" fn(*mut c_void) -> bool;
type Sdl2GetRelative = unsafe extern "C" fn() -> c_int;

enum RelativeMode {
    Sdl3 {
        set: Sdl3SetRelative,
        get: Option<Sdl3GetRelative>,
    },
    Sdl2 {
        set: Sdl2SetRelative,
        get: Option<Sdl2GetRelative>,
    },
}

/// SDL keyboard, mouse and window state.
struct Sdl {
    get_keyboard_state: SdlGetKeyboardState,
    get_mouse_state: SdlGetMouseState,
    get_keyboard_focus: Option<SdlGetKeyboardFocus>,
    get_mouse_focus: Option<SdlGetMouseFocus>,
    get_window_size: Option<SdlGetWindowSize>,
    get_window_id: Option<SdlGetWindowID>,
    get_window_from_id: Option<SdlGetWindowFromID>,
    get_window_flags: Option<SdlGetWindowFlags>,
    get_video_driver: Option<SdlGetCurrentVideoDriver>,
    relative_mode: Option<RelativeMode>,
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
                    let window_id = dlsym(handle, c"SDL_GetWindowID".as_ptr());
                    let window_from_id = dlsym(handle, c"SDL_GetWindowFromID".as_ptr());
                    let window_flags = dlsym(handle, c"SDL_GetWindowFlags".as_ptr());
                    let video_driver = dlsym(handle, c"SDL_GetCurrentVideoDriver".as_ptr());
                    let set_relative3 = dlsym(handle, c"SDL_SetWindowRelativeMouseMode".as_ptr());
                    let set_relative2 = dlsym(handle, c"SDL_SetRelativeMouseMode".as_ptr());
                    let get_relative3 = dlsym(handle, c"SDL_GetWindowRelativeMouseMode".as_ptr());
                    let get_relative2 = dlsym(handle, c"SDL_GetRelativeMouseMode".as_ptr());
                    let relative_mode = if !set_relative3.is_null() {
                        Some(RelativeMode::Sdl3 {
                            set: std::mem::transmute(set_relative3),
                            get: (!get_relative3.is_null())
                                .then(|| std::mem::transmute(get_relative3)),
                        })
                    } else if !set_relative2.is_null() {
                        Some(RelativeMode::Sdl2 {
                            set: std::mem::transmute(set_relative2),
                            get: (!get_relative2.is_null())
                                .then(|| std::mem::transmute(get_relative2)),
                        })
                    } else {
                        None
                    };
                    return Some(Self {
                        get_keyboard_state: std::mem::transmute(kb),
                        get_mouse_state: std::mem::transmute(mouse),
                        get_keyboard_focus: (!keyboard_focus.is_null())
                            .then(|| std::mem::transmute(keyboard_focus)),
                        get_mouse_focus: (!mouse_focus.is_null())
                            .then(|| std::mem::transmute(mouse_focus)),
                        get_window_size: (!window_size.is_null())
                            .then(|| std::mem::transmute(window_size)),
                        get_window_id: (!window_id.is_null())
                            .then(|| std::mem::transmute(window_id)),
                        get_window_from_id: (!window_from_id.is_null())
                            .then(|| std::mem::transmute(window_from_id)),
                        get_window_flags: (!window_flags.is_null())
                            .then(|| std::mem::transmute(window_flags)),
                        get_video_driver: (!video_driver.is_null())
                            .then(|| std::mem::transmute(video_driver)),
                        relative_mode,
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

    fn pressed_inputs(&self) -> Option<Vec<PhysicalInput>> {
        let keys = unsafe { (self.get_keyboard_state)(std::ptr::null_mut()) };
        if keys.is_null() {
            return None;
        }
        let mut inputs = Vec::new();
        for code in 0..SDL_NUM_SCANCODES {
            if unsafe { *keys.add(code) } != 0 {
                inputs.push(PhysicalInput::Key(code as u16));
            }
        }
        let buttons = unsafe { (self.get_mouse_state)(std::ptr::null_mut(), std::ptr::null_mut()) };
        for button in 1..=32u8 {
            if buttons & (1u32 << (button - 1)) != 0 {
                inputs.push(PhysicalInput::Mouse(button));
            }
        }
        Some(inputs)
    }

    fn focus_window(&self) -> Option<*mut c_void> {
        self.get_keyboard_focus
            .and_then(|focus| {
                let window = unsafe { focus() };
                (!window.is_null()).then_some(window)
            })
            .or_else(|| {
                self.get_mouse_focus.and_then(|focus| {
                    let window = unsafe { focus() };
                    (!window.is_null()).then_some(window)
                })
            })
    }

    fn screen_size(&self) -> Option<(u32, u32)> {
        let window = self.focus_window()?;
        let get_window_size = self.get_window_size?;
        let (mut width, mut height) = (0, 0);
        unsafe { get_window_size(window, &mut width, &mut height) };
        (width > 0 && height > 0).then_some((width as u32, height as u32))
    }

    fn focused_window_id(&self) -> Option<u32> {
        let window = self.focus_window()?;
        let get_window_id = self.get_window_id?;
        Some(unsafe { get_window_id(window) })
    }

    fn window_alive(&self, id: u32) -> Option<bool> {
        let get_window_from_id = self.get_window_from_id?;
        if id == 0 {
            return None;
        }
        Some(!unsafe { get_window_from_id(id) }.is_null())
    }

    fn window_flags(&self, id: u32) -> Option<u32> {
        let get_window_from_id = self.get_window_from_id?;
        let get_window_flags = self.get_window_flags?;
        if id == 0 {
            return None;
        }
        let window = unsafe { get_window_from_id(id) };
        if window.is_null() {
            return None;
        }
        Some(unsafe { get_window_flags(window) })
    }

    fn is_wayland(&self) -> bool {
        let Some(get_driver) = self.get_video_driver else {
            return false;
        };
        let ptr = unsafe { get_driver() };
        if ptr.is_null() {
            return false;
        }
        unsafe { std::ffi::CStr::from_ptr(ptr) }
            .to_bytes()
            .eq_ignore_ascii_case(b"wayland")
    }

    fn relative_mouse(&self) -> Option<bool> {
        match &self.relative_mode {
            Some(RelativeMode::Sdl3 { get: Some(get), .. }) => {
                let window = self.focus_window()?;
                Some(unsafe { get(window) })
            }
            Some(RelativeMode::Sdl2 { get: Some(get), .. }) => Some(unsafe { get() } != 0),
            _ => None,
        }
    }

    fn set_relative_mouse(&self, enabled: bool) {
        match &self.relative_mode {
            Some(RelativeMode::Sdl3 { set, .. }) => {
                if let Some(window) = self.focus_window() {
                    unsafe { set(window, enabled) };
                }
            }
            Some(RelativeMode::Sdl2 { set, .. }) => {
                unsafe { set(if enabled { 1 } else { 0 }) };
            }
            None => {}
        }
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

/// Every keyboard key and mouse button currently held down.
pub fn pressed_inputs() -> Option<Vec<PhysicalInput>> {
    sdl()?.pressed_inputs()
}

/// Current game window size, used for world-to-screen projection.
pub fn screen_size() -> Option<(u32, u32)> {
    sdl()?.screen_size()
}

/// Window id observed on the game thread (`0` = not captured yet).
static WINDOW_ID: AtomicU32 = AtomicU32::new(0);
/// `0` = unknown, `1` = alive, `2` = destroyed.
static WINDOW_ALIVE: AtomicU8 = AtomicU8::new(0);
/// Last known `SDL_WindowFlags`.
static WINDOW_FLAGS: AtomicU32 = AtomicU32::new(0);

/// Refreshes the cached window state. Must run on the game thread: SDL can
/// block on its own lock or the loader lock during teardown, so the exit
/// watchdog must never call into it directly.
pub fn refresh_window_state() {
    let Some(sdl) = sdl() else {
        return;
    };
    let mut id = WINDOW_ID.load(Ordering::Relaxed);
    if id == 0 {
        match sdl.focused_window_id() {
            Some(focused) if focused != 0 => {
                id = focused;
                WINDOW_ID.store(id, Ordering::Relaxed);
            }
            _ => return,
        }
    }
    match sdl.window_alive(id) {
        Some(true) => {
            WINDOW_ALIVE.store(1, Ordering::Relaxed);
            if let Some(flags) = sdl.window_flags(id) {
                WINDOW_FLAGS.store(flags, Ordering::Relaxed);
            }
        }
        Some(false) => WINDOW_ALIVE.store(2, Ordering::Relaxed),
        None => {}
    }
}

/// Lock-free window snapshot for the exit watchdog: `(id, alive, flags)`.
/// `alive` is `None` when SDL could not tell, `Some(false)` once the window was
/// seen destroyed. `flags` is the last raw `SDL_WindowFlags` (0 if unknown).
pub fn window_snapshot() -> (u32, Option<bool>, u32) {
    let id = WINDOW_ID.load(Ordering::Relaxed);
    let alive = match WINDOW_ALIVE.load(Ordering::Relaxed) {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    };
    (id, alive, WINDOW_FLAGS.load(Ordering::Relaxed))
}

/// True when the game's SDL video driver is native Wayland.
///
/// X11 pointer/keyboard grabs only affect XWayland clients. Under native
/// Wayland they can steal input from the game and leave the overlay without
/// pointer updates, so the menu skips them there and reads SDL state instead.
pub fn is_wayland() -> bool {
    sdl().map(|sdl| sdl.is_wayland()).unwrap_or_else(|| {
        std::env::var_os("WAYLAND_DISPLAY").is_some()
            && std::env::var("XDG_SESSION_TYPE")
                .map(|kind| kind == "wayland")
                .unwrap_or(false)
    })
}

/// Current SDL relative-mouse mode, if the getter is available.
pub fn relative_mouse() -> Option<bool> {
    sdl()?.relative_mouse()
}

/// Enables or disables SDL's relative-mouse mode.
///
/// The egui menu turns it off so the cursor can move over the menu; the
/// previous value is restored when the menu closes, so the game's own menu
/// keeps its cursor and in-game mouse-look still resumes.
pub fn set_relative_mouse(enabled: bool) {
    if let Some(sdl) = sdl() {
        sdl.set_relative_mouse(enabled);
    }
}
