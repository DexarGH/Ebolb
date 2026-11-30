//! In-process menu window.
//!
//! The menu used to be drawn through the game's Dear ImGui inside
//! `libscenesystem.so`. In the live build that path is dead: `ImGui::Render`
//! (`0x661b00`) exists and is referenced from `CImGuiWrapper`, but the game
//! never calls it — the render detour never entered a single frame, which is
//! why INSERT appeared to do nothing.
//!
//! The menu therefore opens its own X11 window from inside the game process
//! and rasterizes it with [`crate::ui::draw`]. INSERT is read from the passive
//! X11 grab and, as a fallback, from SDL's keyboard state, which the game
//! already maintains in this process.

use std::ffi::c_void;
use std::os::raw::{c_char, c_int};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime};

use crate::logging;
use crate::ui::{self, draw, menu};

/// `SDL_SCANCODE_INSERT`.
const SDL_SCANCODE_INSERT: usize = 73;

/// Height of the menu title bar; dragging there moves the window.
const TITLE_H: i32 = 36;

#[link(name = "c")]
extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

const RTLD_LAZY: c_int = 1;

type SdlGetKeyboardState = unsafe extern "C" fn(*mut c_int) -> *const u8;

/// SDL keyboard state. The game pumps SDL events on its own threads, so the
/// scancode array reflects the physical Insert key even when the game window
/// has focus and X11 never sees the key press.
struct SdlKeyboard {
    get_keyboard_state: SdlGetKeyboardState,
}

impl SdlKeyboard {
    /// Tries SDL3 first (CS2 ships SDL3), then SDL2.
    fn load() -> Option<Self> {
        unsafe {
            for library in [c"libSDL3.so.0", c"libSDL2-2.0.so.0"] {
                let handle = dlopen(library.as_ptr(), RTLD_LAZY);
                if handle.is_null() {
                    continue;
                }
                let address = dlsym(handle, c"SDL_GetKeyboardState".as_ptr());
                if address.is_null() {
                    continue;
                }
                let get_keyboard_state: SdlGetKeyboardState = std::mem::transmute(address);
                return Some(Self { get_keyboard_state });
            }
            None
        }
    }

    fn insert_down(&self) -> Option<bool> {
        let state = unsafe { (self.get_keyboard_state)(std::ptr::null_mut()) };
        if state.is_null() {
            return None;
        }
        Some(unsafe { *state.add(SDL_SCANCODE_INSERT) } != 0)
    }
}

/// Resolves SDL lazily, on first use. The library is already loaded by the
/// game, so this is not a blocking load.
fn sdl() -> Option<&'static SdlKeyboard> {
    static SDL: OnceLock<Option<SdlKeyboard>> = OnceLock::new();
    let loaded = SDL.get_or_init(|| {
        let loaded = SdlKeyboard::load();
        if loaded.is_none() {
            logging::warn("menu: SDL keyboard state unavailable; INSERT only through X11");
        }
        loaded
    });
    loaded.as_ref()
}

/// Edge-triggered Insert state for the menu toggle. `None` means SDL is not
/// available and only the X11 grab can toggle the menu.
struct Hotkey {
    last: bool,
}

impl Hotkey {
    fn new() -> Self {
        Self { last: false }
    }

    /// Keeps the edge detector in sync with a press X11 already reported, so
    /// the same press is not toggled twice.
    fn sync(&mut self, down: bool) {
        self.last = down;
    }

    /// True on the frame the key transitions to pressed.
    fn toggled(&mut self) -> Option<bool> {
        let down = sdl()?.insert_down()?;
        let edge = down && !self.last;
        self.last = down;
        Some(edge)
    }
}

/// Starts the menu window once. Safe to call repeatedly.
pub fn start(config_path: Option<PathBuf>) {
    if std::env::var_os("OSIRIS_NO_UI").is_some() {
        return;
    }
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }

    let spawned = std::thread::Builder::new()
        .name("osiris-menu".to_owned())
        .stack_size(1 << 20)
        .spawn(move || run(config_path));

    if let Err(error) = spawned {
        STARTED.store(false, Ordering::SeqCst);
        logging::error(format!("cannot start the menu thread: {error}"));
    }
}

static STARTED: AtomicBool = AtomicBool::new(false);

fn run(config_path: Option<PathBuf>) {
    let Some(mut window) = open_window() else {
        logging::warn("menu: X11 unavailable; menu disabled");
        return;
    };

    window.grab_hotkey();
    logging::info(format!(
        "menu window ready at {},{} (INSERT toggles it)",
        window.x(),
        window.y()
    ));

    let path = config_path.as_deref();
    let mut menu = menu::Menu::new(
        ui::read_config(path),
        window.insert_keycode(),
        window.x(),
        window.y(),
    );
    let mut pixels = vec![0u8; menu::WIDTH * menu::HEIGHT * 4];
    let mut visible = false;
    let mut hotkey = Hotkey::new();
    let mut last_check = Instant::now();
    let mut known_mtime = mtime(path);

    loop {
        let mut toggle = false;

        while window.pending() > 0 {
            let Some(event) = window.next_event() else {
                continue;
            };
            if event.kind == 34 {
                continue;
            }
            if event.kind == 2 && menu.is_hotkey(event.code) {
                toggle = true;
                hotkey.sync(true);
                continue;
            }
            if !visible {
                continue;
            }
            if event.kind == 4 && event.code == 1 && event.y <= TITLE_H {
                menu.begin_drag(window.x(), window.y(), event.root_x, event.root_y);
            }
            if event.kind == 5 && event.code == 1 {
                menu.end_drag();
            }
            if let Some((x, y)) = menu.handle_event(event) {
                window.move_to(x, y);
                menu.set_origin(x, y);
            }
        }

        // SDL sees Insert even when the game window holds the keyboard.
        if hotkey.toggled() == Some(true) {
            toggle = true;
        }

        if toggle {
            visible = !visible;
            if visible {
                window.grab_input();
                logging::info("menu opened (INSERT)");
            } else {
                window.release_input();
                menu.end_drag();
                logging::info("menu closed");
            }
        }

        if !visible {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }

        // Re-read the config when the file changed underneath us (the runtime
        // also writes it), unless the menu has unsaved edits of its own.
        if last_check.elapsed() >= Duration::from_secs(1) {
            let current = mtime(path);
            if current.is_some() && current != known_mtime && !menu.changed {
                menu.config = ui::read_config(path);
            }
            known_mtime = current;
            last_check = Instant::now();
        }

        let status = ui::current_status();
        {
            let mut canvas =
                draw::Canvas::new(&mut pixels, menu::WIDTH, menu::HEIGHT, window.pixel_masks());
            menu.draw(&mut canvas, &status);
        }
        window.present(&mut pixels);

        if menu.changed {
            if let Some(path) = path {
                if let Err(error) = menu.config.save(path) {
                    logging::warn(format!("cannot save menu config: {error}"));
                }
            }
            ui::submit_config(&menu.config);
        }
        if menu.close_requested {
            menu.close_requested = false;
            visible = false;
            window.release_input();
            menu.end_drag();
            logging::info("menu closed");
        }

        std::thread::sleep(Duration::from_millis(30));
    }
}

/// Waits for an X server. Under a Wayland session the game talks to
/// XWayland through the same `DISPLAY`, so the window still opens.
fn open_window() -> Option<ui::x11::Window> {
    for attempt in 0..30 {
        if let Some(window) = ui::x11::Window::open(menu::WIDTH, menu::HEIGHT) {
            return Some(window);
        }
        if attempt == 0 {
            logging::warn("menu: X11 display not available yet; retrying");
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    None
}

fn mtime(path: Option<&std::path::Path>) -> Option<SystemTime> {
    path.and_then(|path| std::fs::metadata(path).ok())
        .and_then(|metadata| metadata.modified().ok())
}
