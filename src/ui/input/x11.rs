//! Menu input handling for the egui overlay.
//!
//! The overlay crate reads pointer/keyboard state through SDL (with X11 as a
//! fallback). While the menu is open this module disables SDL's relative-mouse
//! mode so the cursor can move over the menu, and filters keyboard/mouse
//! events out of SDL's queue so CS2 neither clicks its own menu nor moves the
//! camera. The filter is in-process, so it also works under native Wayland. If
//! SDL's event filter is unavailable, X11 pointer/keyboard grabs are used as a
//! fallback (skipped under native Wayland, where they only affect XWayland
//! clients). Insert is read from SDL and X11 so the toggle keeps working in
//! both cases.

use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void, CStr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::core::logging;

type Display = c_void;
type Window = c_ulong;
type Bool = c_int;
type Time = c_ulong;

type OpenDisplay = unsafe extern "C" fn(*const c_char) -> *mut Display;
type DefaultRootWindow = unsafe extern "C" fn(*mut Display) -> Window;
type GrabPointer = unsafe extern "C" fn(
    *mut Display,
    Window,
    Bool,
    c_uint,
    c_int,
    c_int,
    Window,
    c_ulong,
    Time,
) -> c_int;
type GrabKeyboard = unsafe extern "C" fn(*mut Display, Window, Bool, c_int, c_int, Time) -> c_int;
type UngrabPointer = unsafe extern "C" fn(*mut Display, Time) -> c_int;
type UngrabKeyboard = unsafe extern "C" fn(*mut Display, Time) -> c_int;
type SyncFn = unsafe extern "C" fn(*mut Display, Bool) -> c_int;
type QueryKeymap = unsafe extern "C" fn(*mut Display, *mut [c_char; 32]) -> c_int;

/// `SDL_SCANCODE_INSERT` / X11 evdev keycode for Insert.
const INSERT_KEYCODE: u8 = 118;

const GRAB_MODE_ASYNC: c_int = 1;
const CURRENT_TIME: Time = 0;
const BUTTON_PRESS_MASK: c_uint = 1 << 2;
const BUTTON_RELEASE_MASK: c_uint = 1 << 3;
const POINTER_MOTION_MASK: c_uint = 1 << 6;

struct X11 {
    display: *mut Display,
    root: Window,
    grab_pointer: GrabPointer,
    grab_keyboard: GrabKeyboard,
    ungrab_pointer: UngrabPointer,
    ungrab_keyboard: UngrabKeyboard,
    sync: SyncFn,
    query_keymap: QueryKeymap,
    grabbed: AtomicBool,
}

unsafe impl Send for X11 {}
unsafe impl Sync for X11 {}

impl X11 {
    fn load() -> Option<Self> {
        unsafe {
            let handle = libc::dlopen(c"libX11.so.6".as_ptr(), libc::RTLD_LAZY);
            let handle = if handle.is_null() {
                libc::dlopen(c"libX11.so".as_ptr(), libc::RTLD_LAZY)
            } else {
                handle
            };
            if handle.is_null() {
                return None;
            }

            let symbol = |name: &CStr| libc::dlsym(handle, name.as_ptr());
            let open: OpenDisplay = std::mem::transmute(symbol(c"XOpenDisplay"));
            let root_fn: DefaultRootWindow = std::mem::transmute(symbol(c"XDefaultRootWindow"));
            let grab_pointer: GrabPointer = std::mem::transmute(symbol(c"XGrabPointer"));
            let grab_keyboard: GrabKeyboard = std::mem::transmute(symbol(c"XGrabKeyboard"));
            let ungrab_pointer: UngrabPointer = std::mem::transmute(symbol(c"XUngrabPointer"));
            let ungrab_keyboard: UngrabKeyboard = std::mem::transmute(symbol(c"XUngrabKeyboard"));
            let sync: SyncFn = std::mem::transmute(symbol(c"XSync"));
            let query_keymap: QueryKeymap = std::mem::transmute(symbol(c"XQueryKeymap"));

            if open as *const () as usize == 0
                || root_fn as *const () as usize == 0
                || grab_pointer as *const () as usize == 0
                || query_keymap as *const () as usize == 0
            {
                return None;
            }

            let display = open(std::ptr::null());
            if display.is_null() {
                return None;
            }
            let root = root_fn(display);
            Some(Self {
                display,
                root,
                grab_pointer,
                grab_keyboard,
                ungrab_pointer,
                ungrab_keyboard,
                sync,
                query_keymap,
                grabbed: AtomicBool::new(false),
            })
        }
    }

    fn key_down(&self, keycode: u8) -> bool {
        unsafe {
            let mut keys = [0 as c_char; 32];
            (self.query_keymap)(self.display, &mut keys);
            let index = keycode as usize / 8;
            let bit = 1u8 << (keycode % 8);
            (keys[index] as u8) & bit != 0
        }
    }

    fn grab(&self) {
        if self.grabbed.load(Ordering::SeqCst) {
            return;
        }
        unsafe {
            let pointer = (self.grab_pointer)(
                self.display,
                self.root,
                0,
                BUTTON_PRESS_MASK | BUTTON_RELEASE_MASK | POINTER_MOTION_MASK,
                GRAB_MODE_ASYNC,
                GRAB_MODE_ASYNC,
                0,
                0,
                CURRENT_TIME,
            );
            if pointer != 0 {
                // The game keeps its own grab for mouse-look; retry next tick.
                return;
            }
            let keyboard = (self.grab_keyboard)(
                self.display,
                self.root,
                0,
                GRAB_MODE_ASYNC,
                GRAB_MODE_ASYNC,
                CURRENT_TIME,
            );
            let _ = keyboard;
            (self.sync)(self.display, 0);
            self.grabbed.store(true, Ordering::SeqCst);
            logging::info("egui menu: input grabbed");
        }
    }

    fn ungrab(&self) {
        if !self.grabbed.swap(false, Ordering::SeqCst) {
            return;
        }
        unsafe {
            (self.ungrab_keyboard)(self.display, CURRENT_TIME);
            (self.ungrab_pointer)(self.display, CURRENT_TIME);
            (self.sync)(self.display, 0);
        }
        logging::info("egui menu: input released");
    }
}

fn x11() -> Option<&'static X11> {
    static X11: OnceLock<Option<X11>> = OnceLock::new();
    X11.get_or_init(|| {
        let loaded = X11::load();
        if loaded.is_none() {
            logging::warn("egui menu: X11 input unavailable; menu input is best effort");
        }
        loaded
    })
    .as_ref()
}

static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Relative-mouse mode the game had before the menu opened. Restored on close
/// so CS2's own menu keeps its cursor while in-game mouse-look still resumes.
static RESTORE_RELATIVE: Mutex<Option<bool>> = Mutex::new(None);

/// The overlay runs `maintain` from both the polling thread and the render
/// thread; serialize the Xlib connection between them.
static X11_LOCK: Mutex<()> = Mutex::new(());

/// Keeps the menu's input state in sync with `open`.
///
/// Called every tick while the menu is open, so a grab the game stole or a
/// relative-mouse mode it re-enabled is corrected.
pub fn maintain(open: bool) {
    // Drop the game's queued input in-process. This covers native Wayland,
    // where X11 grabs cannot reach the game. X11 remains a fallback for builds
    // whose SDL has no event filter.
    let filter_active = crate::ui::input::set_game_input_blocked(open);
    // X11 grabs only affect XWayland clients. On a native Wayland game they can
    // steal pointer input from the game and freeze the overlay's SDL mouse
    // state, so they are skipped there; the SDL state is read directly instead.
    let grab_with_x11 = !filter_active && !crate::ui::input::is_wayland();
    if open {
        if !ACTIVE.swap(true, Ordering::SeqCst) {
            if let Ok(mut restore) = RESTORE_RELATIVE.lock() {
                *restore = crate::ui::input::relative_mouse();
            }
            crate::ui::input::set_relative_mouse(false);
        }
        // CS2 re-asserts relative mode when it regains focus.
        crate::ui::input::set_relative_mouse(false);
        if let Some(x11) = x11() {
            if let Ok(_guard) = X11_LOCK.lock() {
                if grab_with_x11 {
                    x11.grab();
                } else {
                    x11.ungrab();
                }
            }
        }
    } else if ACTIVE.swap(false, Ordering::SeqCst) {
        if let Some(x11) = x11() {
            if let Ok(_guard) = X11_LOCK.lock() {
                x11.ungrab();
            }
        }
        let restore = RESTORE_RELATIVE
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        // If the getter was unavailable, keep the old in-game behaviour.
        crate::ui::input::set_relative_mouse(restore.unwrap_or(true));
    }
}

/// Every pressed key, as SDL scancodes, read straight from X11.
///
/// The menu holds an X11 keyboard grab on X11 sessions, so the game's SDL
/// state can miss keys that the bind capture needs to see.
pub fn pressed_scancodes() -> Vec<u16> {
    let Some(x11) = x11() else {
        return Vec::new();
    };
    let Ok(_guard) = X11_LOCK.lock() else {
        return Vec::new();
    };
    let mut keys = [0 as c_char; 32];
    unsafe {
        (x11.query_keymap)(x11.display, &mut keys);
    }
    let mut codes = Vec::new();
    // X11 keycodes are evdev codes, which are SDL scancodes plus 8.
    for keycode in 8..=255u16 {
        let index = keycode as usize / 8;
        let bit = 1u8 << (keycode % 8);
        if (keys[index] as u8) & bit != 0 {
            codes.push(keycode - 8);
        }
    }
    codes
}

/// Physical Insert key.
///
/// X11 is used first because it still sees the key while the menu holds the
/// keyboard grab. SDL is OR-ed in as a fallback: under native Wayland the
/// XWayland connection can exist but not report keys for the focused window.
pub fn insert_key_down() -> Option<bool> {
    let sdl = crate::ui::input::insert_key_down();
    match x11() {
        Some(x11) => {
            let Ok(_guard) = X11_LOCK.lock() else {
                return sdl;
            };
            Some(x11.key_down(INSERT_KEYCODE) || sdl.unwrap_or(false))
        }
        None => sdl,
    }
}
