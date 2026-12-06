//! Input for the overlay: mouse position/buttons and keyboard state.
//!
//! SDL is preferred because CS2 runs natively on Wayland, where X11 pointer
//! queries only see events over XWayland surfaces. X11 remains as a fallback.

use std::sync::{Mutex, OnceLock};

/// How many keyboard keys the overlay tracks; the size of the per-key
/// pressed-state arrays the backends keep between frames.
pub const KEY_COUNT: usize = KEYS.len();

/// Gathers one frame of input.
///
/// SDL is preferred: CS2 runs natively on Wayland, where the X11 pointer query
/// only sees events over XWayland surfaces. SDL reads the game's own window
/// state, so the menu pointer and buttons work on both Wayland and X11.
pub(crate) fn gather(
    pw: f32,
    ph: f32,
    inv: f32,
    pointer_down: &mut [bool; 2],
    keys_down: &mut [bool; KEY_COUNT],
    last_pos: &mut Option<egui::Pos2>,
) -> egui::RawInput {
    if let Some(sdl) = Sdl::get() {
        return gather_sdl(sdl, pw, ph, pointer_down, keys_down, last_pos);
    }
    gather_x11(pw, ph, inv, pointer_down, keys_down, last_pos)
}

fn gather_x11(
    pw: f32,
    ph: f32,
    inv: f32,
    pointer_down: &mut [bool; 2],
    keys_down: &mut [bool; KEY_COUNT],
    last_pos: &mut Option<egui::Pos2>,
) -> egui::RawInput {
    let mut events = Vec::new();

    let xlib = Xlib::get();
    let (mx, my, buttons) = xlib.map(|x| x.query_pointer()).unwrap_or((0, 0, 0));
    // X11 coords are top-left origin in pixels. Scale to egui point space.
    let pos = egui::pos2(mx as f32 * inv, my as f32 * inv);
    // Only emit PointerMoved when the position actually changes. egui resets its
    // "last movement time" on EVERY PointerMoved event (even a same-position
    // one), so a constant per-frame stream keeps the pointer perpetually
    // "moving" and suppresses hover tooltips (which require the pointer to be
    // still for a delay).
    if *last_pos != Some(pos) {
        events.push(egui::Event::PointerMoved(pos));
        *last_pos = Some(pos);
    }

    let keymap = xlib.map(|x| x.query_keymap()).unwrap_or([0u8; 32]);

    let shift = keybit(&keymap, KEY_LSHIFT) || keybit(&keymap, KEY_RSHIFT);
    let ctrl = keybit(&keymap, KEY_LCTRL) || keybit(&keymap, KEY_RCTRL);
    let alt = keybit(&keymap, KEY_LALT) || keybit(&keymap, KEY_RALT);
    let modifiers = egui::Modifiers {
        alt,
        ctrl,
        shift,
        mac_cmd: false,
        command: ctrl,
    };

    // Mouse buttons: X11 button mask bit 8 = Button1, bit 9 = Button3
    for (i, (mask, egui_button)) in [
        (1 << 8, egui::PointerButton::Primary),
        (1 << 10, egui::PointerButton::Secondary),
    ]
    .into_iter()
    .enumerate()
    {
        let down = buttons & mask != 0;
        if down != pointer_down[i] {
            pointer_down[i] = down;
            events.push(egui::Event::PointerButton {
                pos,
                button: egui_button,
                pressed: down,
                modifiers,
            });
        }
    }

    // Scroll: Button4 (up) / Button5 (down)
    if buttons & (1 << 11) != 0 {
        events.push(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 1.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers,
        });
    }
    if buttons & (1 << 12) != 0 {
        events.push(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, -1.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers,
        });
    }

    // Keyboard
    for (i, &(keycode, key)) in KEYS.iter().enumerate() {
        let down = keybit(&keymap, keycode);
        if down != keys_down[i] {
            keys_down[i] = down;
            events.push(egui::Event::Key {
                key,
                physical_key: None,
                pressed: down,
                repeat: false,
                modifiers,
            });
            if down {
                if let Some(c) = key_to_char(key, shift) {
                    events.push(egui::Event::Text(c.to_string()));
                }
            }
        }
    }

    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(pw, ph),
        )),
        events,
        ..Default::default()
    }
}

fn key_to_char(key: egui::Key, shift: bool) -> Option<char> {
    let c = match key {
        egui::Key::A => 'a',
        egui::Key::B => 'b',
        egui::Key::C => 'c',
        egui::Key::D => 'd',
        egui::Key::E => 'e',
        egui::Key::F => 'f',
        egui::Key::G => 'g',
        egui::Key::H => 'h',
        egui::Key::I => 'i',
        egui::Key::J => 'j',
        egui::Key::K => 'k',
        egui::Key::L => 'l',
        egui::Key::M => 'm',
        egui::Key::N => 'n',
        egui::Key::O => 'o',
        egui::Key::P => 'p',
        egui::Key::Q => 'q',
        egui::Key::R => 'r',
        egui::Key::S => 's',
        egui::Key::T => 't',
        egui::Key::U => 'u',
        egui::Key::V => 'v',
        egui::Key::W => 'w',
        egui::Key::X => 'x',
        egui::Key::Y => 'y',
        egui::Key::Z => 'z',
        egui::Key::Num0 => '0',
        egui::Key::Num1 => '1',
        egui::Key::Num2 => '2',
        egui::Key::Num3 => '3',
        egui::Key::Num4 => '4',
        egui::Key::Num5 => '5',
        egui::Key::Num6 => '6',
        egui::Key::Num7 => '7',
        egui::Key::Num8 => '8',
        egui::Key::Num9 => '9',
        egui::Key::Space => return Some(' '),
        egui::Key::Minus => return Some(if shift { '_' } else { '-' }),
        egui::Key::Period => return Some(if shift { '>' } else { '.' }),
        egui::Key::Comma => return Some(if shift { '<' } else { ',' }),
        _ => return None,
    };
    Some(if shift { c.to_ascii_uppercase() } else { c })
}

fn keybit(keymap: &[u8; 32], keycode: u8) -> bool {
    keymap[keycode as usize / 8] & (1 << (keycode % 8)) != 0
}

// X11 keycodes (evdev)
const KEY_LSHIFT: u8 = 50;
const KEY_RSHIFT: u8 = 62;
const KEY_LCTRL: u8 = 37;
const KEY_RCTRL: u8 = 105;
const KEY_LALT: u8 = 64;
const KEY_RALT: u8 = 108;

const KEYS: &[(u8, egui::Key)] = &[
    // Letters
    (38, egui::Key::A),
    (56, egui::Key::B),
    (54, egui::Key::C),
    (40, egui::Key::D),
    (26, egui::Key::E),
    (41, egui::Key::F),
    (42, egui::Key::G),
    (43, egui::Key::H),
    (31, egui::Key::I),
    (44, egui::Key::J),
    (45, egui::Key::K),
    (46, egui::Key::L),
    (58, egui::Key::M),
    (57, egui::Key::N),
    (32, egui::Key::O),
    (33, egui::Key::P),
    (24, egui::Key::Q),
    (27, egui::Key::R),
    (39, egui::Key::S),
    (28, egui::Key::T),
    (30, egui::Key::U),
    (55, egui::Key::V),
    (25, egui::Key::W),
    (53, egui::Key::X),
    (29, egui::Key::Y),
    (52, egui::Key::Z),
    // Numbers
    (19, egui::Key::Num0),
    (10, egui::Key::Num1),
    (11, egui::Key::Num2),
    (12, egui::Key::Num3),
    (13, egui::Key::Num4),
    (14, egui::Key::Num5),
    (15, egui::Key::Num6),
    (16, egui::Key::Num7),
    (17, egui::Key::Num8),
    (18, egui::Key::Num9),
    // Navigation
    (22, egui::Key::Backspace),
    (119, egui::Key::Delete),
    (36, egui::Key::Enter),
    (23, egui::Key::Tab),
    (9, egui::Key::Escape),
    (113, egui::Key::ArrowLeft),
    (114, egui::Key::ArrowRight),
    (111, egui::Key::ArrowUp),
    (116, egui::Key::ArrowDown),
    (110, egui::Key::Home),
    (115, egui::Key::End),
    (112, egui::Key::PageUp),
    (117, egui::Key::PageDown),
    (65, egui::Key::Space),
    // Punctuation
    (20, egui::Key::Minus),
    (60, egui::Key::Period),
    (59, egui::Key::Comma),
    // F-keys (for toggle hotkey)
    (67, egui::Key::F1),
    (68, egui::Key::F2),
    (69, egui::Key::F3),
    (70, egui::Key::F4),
    (71, egui::Key::F5),
];

// --- SDL input (native Wayland and X11) ---

type SdlGetKeyboardState = unsafe extern "C" fn(*mut libc::c_int) -> *const u8;
type Sdl3GetMouseState = unsafe extern "C" fn(*mut f32, *mut f32) -> u32;
type Sdl2GetMouseState = unsafe extern "C" fn(*mut libc::c_int, *mut libc::c_int) -> u32;

#[derive(Clone, Copy)]
enum MouseState {
    Sdl3(Sdl3GetMouseState),
    Sdl2(Sdl2GetMouseState),
}

type Sdl3EventFilter = unsafe extern "C" fn(*mut libc::c_void, *mut SdlEventHeader) -> bool;
type Sdl2EventFilter = unsafe extern "C" fn(*mut libc::c_void, *mut SdlEventHeader) -> libc::c_int;
type Sdl3AddEventWatch = unsafe extern "C" fn(Sdl3EventFilter, *mut libc::c_void) -> bool;
type Sdl2AddEventWatch = unsafe extern "C" fn(Sdl2EventFilter, *mut libc::c_void);
type Sdl3DelEventWatch = unsafe extern "C" fn(Sdl3EventFilter, *mut libc::c_void);
type Sdl2DelEventWatch = unsafe extern "C" fn(Sdl2EventFilter, *mut libc::c_void);

/// The SDL event watch registered by [`Sdl::get`], with the matching remover.
///
/// SDL keeps the callback pointer in its global event-watch list, so it must
/// be removed before the library is unloaded; otherwise SDL's event pump
/// jumps into unmapped code on the next event.
#[derive(Clone, Copy)]
enum EventWatch {
    Sdl3(Sdl3DelEventWatch),
    Sdl2(Sdl2DelEventWatch),
}

#[repr(C)]
struct SdlEventHeader {
    event_type: u32,
}

#[repr(C)]
struct Sdl3MouseWheelEvent {
    event_type: u32,
    _reserved: u32,
    _timestamp: u64,
    _window_id: u32,
    _which: u32,
    x: f32,
    y: f32,
    _direction: u32,
    _mouse_x: f32,
    _mouse_y: f32,
    _integer_x: i32,
    _integer_y: i32,
}

#[repr(C)]
struct Sdl2MouseWheelEvent {
    event_type: u32,
    _timestamp: u32,
    _window_id: u32,
    _which: u32,
    x: i32,
    y: i32,
    _direction: u32,
    _precise_x: f32,
    _precise_y: f32,
    _mouse_x: i32,
    _mouse_y: i32,
}

// Both SDL2 and SDL3 use 0x403 for the wheel event.
const SDL_EVENT_MOUSE_WHEEL: u32 = 1027;

static WHEEL: Mutex<(f32, f32)> = Mutex::new((0.0, 0.0));

fn add_wheel(x: f32, y: f32) {
    if let Ok(mut wheel) = WHEEL.lock() {
        wheel.0 += x;
        wheel.1 += y;
    }
}

fn take_wheel() -> (f32, f32) {
    WHEEL
        .lock()
        .map(|mut wheel| std::mem::take(&mut *wheel))
        .unwrap_or((0.0, 0.0))
}

unsafe extern "C" fn watch_sdl3(_userdata: *mut libc::c_void, event: *mut SdlEventHeader) -> bool {
    if !event.is_null() && (*event).event_type == SDL_EVENT_MOUSE_WHEEL {
        let wheel = &*(event as *const Sdl3MouseWheelEvent);
        add_wheel(wheel.x, wheel.y);
    }
    true
}

unsafe extern "C" fn watch_sdl2(
    _userdata: *mut libc::c_void,
    event: *mut SdlEventHeader,
) -> libc::c_int {
    if !event.is_null() && (*event).event_type == SDL_EVENT_MOUSE_WHEEL {
        let wheel = &*(event as *const Sdl2MouseWheelEvent);
        add_wheel(wheel.x as f32, wheel.y as f32);
    }
    1
}
type SdlGetModState = unsafe extern "C" fn() -> u32;
type SdlGetMouseFocus = unsafe extern "C" fn() -> *mut libc::c_void;
type SdlGetWindowSize = unsafe extern "C" fn(*mut libc::c_void, *mut libc::c_int, *mut libc::c_int);

struct Sdl {
    get_keyboard_state: SdlGetKeyboardState,
    get_mouse_state: MouseState,
    get_mod_state: Option<SdlGetModState>,
    get_mouse_focus: Option<SdlGetMouseFocus>,
    get_window_size: Option<SdlGetWindowSize>,
    watch: Option<EventWatch>,
}

unsafe impl Send for Sdl {}
unsafe impl Sync for Sdl {}

static SDL: OnceLock<Option<Sdl>> = OnceLock::new();

impl Sdl {
    fn get() -> Option<&'static Sdl> {
        SDL.get_or_init(|| unsafe {
            for (library, is_sdl3) in [(c"libSDL3.so.0", true), (c"libSDL2-2.0.so.0", false)] {
                for flags in [libc::RTLD_NOLOAD | libc::RTLD_LAZY, libc::RTLD_LAZY] {
                    let lib = libc::dlopen(library.as_ptr() as _, flags);
                    if lib.is_null() {
                        continue;
                    }
                    let kb = libc::dlsym(lib, c"SDL_GetKeyboardState".as_ptr() as _);
                    let mouse = libc::dlsym(lib, c"SDL_GetMouseState".as_ptr() as _);
                    if kb.is_null() || mouse.is_null() {
                        continue;
                    }
                    let mod_state = libc::dlsym(lib, c"SDL_GetModState".as_ptr() as _);
                    let mouse_focus = libc::dlsym(lib, c"SDL_GetMouseFocus".as_ptr() as _);
                    let window_size = libc::dlsym(lib, c"SDL_GetWindowSize".as_ptr() as _);
                    let add_watch = libc::dlsym(lib, c"SDL_AddEventWatch".as_ptr() as _);
                    let del_watch = if is_sdl3 {
                        let remove = libc::dlsym(lib, c"SDL_RemoveEventWatch".as_ptr() as _);
                        if remove.is_null() {
                            libc::dlsym(lib, c"SDL_DelEventWatch".as_ptr() as _)
                        } else {
                            remove
                        }
                    } else {
                        libc::dlsym(lib, c"SDL_DelEventWatch".as_ptr() as _)
                    };
                    tracing::info!("hao-egui-overlay: SDL input ready");
                    let mouse_state = if is_sdl3 {
                        MouseState::Sdl3(std::mem::transmute(mouse))
                    } else {
                        MouseState::Sdl2(std::mem::transmute(mouse))
                    };
                    let mut watch = None;
                    if !add_watch.is_null() && !del_watch.is_null() {
                        if is_sdl3 {
                            let add: Sdl3AddEventWatch = std::mem::transmute(add_watch);
                            let _ = add(watch_sdl3, std::ptr::null_mut());
                            watch = Some(EventWatch::Sdl3(std::mem::transmute(del_watch)));
                        } else {
                            let add: Sdl2AddEventWatch = std::mem::transmute(add_watch);
                            add(watch_sdl2, std::ptr::null_mut());
                            watch = Some(EventWatch::Sdl2(std::mem::transmute(del_watch)));
                        }
                        tracing::info!("hao-egui-overlay: SDL wheel watch registered");
                    } else if !add_watch.is_null() {
                        // Without a remover the callback would dangle after
                        // unload, so leave wheel scrolling on the X11 path.
                        tracing::warn!(
                            "hao-egui-overlay: SDL has no event-watch remover; wheel watch skipped"
                        );
                    }
                    return Some(Sdl {
                        get_keyboard_state: std::mem::transmute(kb),
                        get_mouse_state: mouse_state,
                        get_mod_state: (!mod_state.is_null())
                            .then(|| std::mem::transmute(mod_state)),
                        get_mouse_focus: (!mouse_focus.is_null())
                            .then(|| std::mem::transmute(mouse_focus)),
                        get_window_size: (!window_size.is_null())
                            .then(|| std::mem::transmute(window_size)),
                        watch,
                    });
                }
            }
            tracing::debug!("hao-egui-overlay: SDL input unavailable; falling back to X11");
            None
        })
        .as_ref()
    }

    fn mouse_state(&self) -> (f32, f32, u32) {
        match self.get_mouse_state {
            MouseState::Sdl3(get) => {
                let (mut x, mut y) = (0.0, 0.0);
                let buttons = unsafe { get(&mut x, &mut y) };
                (x, y, buttons)
            }
            MouseState::Sdl2(get) => {
                let (mut x, mut y) = (0, 0);
                let buttons = unsafe { get(&mut x, &mut y) };
                (x as f32, y as f32, buttons)
            }
        }
    }

    fn window_size(&self) -> Option<(i32, i32)> {
        let focus = self.get_mouse_focus?;
        let size = self.get_window_size?;
        let window = unsafe { focus() };
        if window.is_null() {
            return None;
        }
        let (mut w, mut h) = (0, 0);
        unsafe { size(window, &mut w, &mut h) };
        (w > 0 && h > 0).then_some((w, h))
    }

    fn mods(&self) -> u32 {
        self.get_mod_state.map(|f| unsafe { f() }).unwrap_or(0)
    }

    fn key_down(&self, scancode: u16) -> bool {
        unsafe {
            let state = (self.get_keyboard_state)(std::ptr::null_mut());
            !state.is_null() && *state.add(scancode as usize) != 0
        }
    }
}

/// Remove the SDL event watch so SDL cannot call into an unloaded library.
pub(crate) fn uninstall() {
    let Some(Some(sdl)) = SDL.get() else {
        return;
    };
    let Some(watch) = sdl.watch else {
        return;
    };
    unsafe {
        match watch {
            EventWatch::Sdl3(del) => del(watch_sdl3, std::ptr::null_mut()),
            EventWatch::Sdl2(del) => del(watch_sdl2, std::ptr::null_mut()),
        }
    }
    tracing::info!("hao-egui-overlay: SDL wheel watch removed");
}

fn gather_sdl(
    sdl: &Sdl,
    pw: f32,
    ph: f32,
    pointer_down: &mut [bool; 2],
    keys_down: &mut [bool; KEY_COUNT],
    last_pos: &mut Option<egui::Pos2>,
) -> egui::RawInput {
    let mut events = Vec::new();
    let (mx, my, buttons) = sdl.mouse_state();
    let (sx, sy) = match sdl.window_size() {
        Some((w, h)) => (pw / w as f32, ph / h as f32),
        None => (1.0, 1.0),
    };
    let pos = egui::pos2(mx * sx, my * sy);
    if *last_pos != Some(pos) {
        events.push(egui::Event::PointerMoved(pos));
        *last_pos = Some(pos);
    }

    let mods = sdl.mods();
    let modifiers = egui::Modifiers {
        alt: mods & (0x0100 | 0x0200) != 0,
        ctrl: mods & (0x0040 | 0x0080) != 0,
        shift: mods & (0x0001 | 0x0002) != 0,
        mac_cmd: false,
        command: mods & (0x0040 | 0x0080) != 0,
    };

    let (wheel_x, wheel_y) = take_wheel();
    if wheel_x != 0.0 || wheel_y != 0.0 {
        events.push(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(wheel_x, wheel_y),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers,
        });
    }

    for (i, (mask, egui_button)) in [
        (1u32, egui::PointerButton::Primary),
        (4u32, egui::PointerButton::Secondary),
    ]
    .into_iter()
    .enumerate()
    {
        let down = buttons & mask != 0;
        if down != pointer_down[i] {
            pointer_down[i] = down;
            events.push(egui::Event::PointerButton {
                pos,
                button: egui_button,
                pressed: down,
                modifiers,
            });
        }
    }

    for (i, &(scancode, key)) in SDL_KEYS.iter().enumerate() {
        let down = sdl.key_down(scancode);
        if down != keys_down[i] {
            keys_down[i] = down;
            events.push(egui::Event::Key {
                key,
                physical_key: None,
                pressed: down,
                repeat: false,
                modifiers,
            });
            if down {
                if let Some(c) = key_to_char(key, modifiers.shift) {
                    events.push(egui::Event::Text(c.to_string()));
                }
            }
        }
    }

    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(pw, ph),
        )),
        events,
        ..Default::default()
    }
}

// SDL scancodes, same key set as the X11 table above so `keys_down` indices
// line up regardless of which backend is active.
const SDL_KEYS: &[(u16, egui::Key)] = &[
    (4, egui::Key::A),
    (5, egui::Key::B),
    (6, egui::Key::C),
    (7, egui::Key::D),
    (8, egui::Key::E),
    (9, egui::Key::F),
    (10, egui::Key::G),
    (11, egui::Key::H),
    (12, egui::Key::I),
    (13, egui::Key::J),
    (14, egui::Key::K),
    (15, egui::Key::L),
    (16, egui::Key::M),
    (17, egui::Key::N),
    (18, egui::Key::O),
    (19, egui::Key::P),
    (20, egui::Key::Q),
    (21, egui::Key::R),
    (22, egui::Key::S),
    (23, egui::Key::T),
    (24, egui::Key::U),
    (25, egui::Key::V),
    (26, egui::Key::W),
    (27, egui::Key::X),
    (28, egui::Key::Y),
    (29, egui::Key::Z),
    (30, egui::Key::Num1),
    (31, egui::Key::Num2),
    (32, egui::Key::Num3),
    (33, egui::Key::Num4),
    (34, egui::Key::Num5),
    (35, egui::Key::Num6),
    (36, egui::Key::Num7),
    (37, egui::Key::Num8),
    (38, egui::Key::Num9),
    (39, egui::Key::Num0),
    (42, egui::Key::Backspace),
    (76, egui::Key::Delete),
    (40, egui::Key::Enter),
    (43, egui::Key::Tab),
    (41, egui::Key::Escape),
    (80, egui::Key::ArrowLeft),
    (79, egui::Key::ArrowRight),
    (82, egui::Key::ArrowUp),
    (81, egui::Key::ArrowDown),
    (74, egui::Key::Home),
    (77, egui::Key::End),
    (75, egui::Key::PageUp),
    (78, egui::Key::PageDown),
    (44, egui::Key::Space),
    (45, egui::Key::Minus),
    (55, egui::Key::Period),
    (54, egui::Key::Comma),
    (58, egui::Key::F1),
    (59, egui::Key::F2),
    (60, egui::Key::F3),
    (61, egui::Key::F4),
    (62, egui::Key::F5),
];

const _: () = assert!(SDL_KEYS.len() == KEY_COUNT);

// --- Xlib FFI loaded at runtime via dlsym ---

type Display = libc::c_void;
type Window = libc::c_ulong;

type XOpenDisplayFn = unsafe extern "C" fn(*const libc::c_char) -> *mut Display;
type XDefaultRootWindowFn = unsafe extern "C" fn(*mut Display) -> Window;
type XQueryPointerFn = unsafe extern "C" fn(
    *mut Display,
    Window,
    *mut Window,
    *mut Window,
    *mut libc::c_int,
    *mut libc::c_int,
    *mut libc::c_int,
    *mut libc::c_int,
    *mut libc::c_uint,
) -> libc::c_int;
type XQueryKeymapFn = unsafe extern "C" fn(*mut Display, *mut [libc::c_char; 32]) -> libc::c_int;

struct Xlib {
    display: *mut Display,
    root: Window,
    query_pointer_fn: XQueryPointerFn,
    query_keymap_fn: XQueryKeymapFn,
}

unsafe impl Send for Xlib {}
unsafe impl Sync for Xlib {}

static XLIB: OnceLock<Option<Xlib>> = OnceLock::new();

impl Xlib {
    fn get() -> Option<&'static Xlib> {
        XLIB.get_or_init(|| unsafe {
            let lib = libc::dlopen(c"libX11.so.6".as_ptr() as _, libc::RTLD_LAZY);
            if lib.is_null() {
                let lib = libc::dlopen(c"libX11.so".as_ptr() as _, libc::RTLD_LAZY);
                if lib.is_null() {
                    tracing::warn!("hao-egui-overlay: failed to load libX11");
                    return None;
                }
                return Self::init_from(lib);
            }
            Self::init_from(lib)
        })
        .as_ref()
    }

    unsafe fn init_from(lib: *mut libc::c_void) -> Option<Xlib> {
        let open: XOpenDisplayFn =
            std::mem::transmute(libc::dlsym(lib, c"XOpenDisplay".as_ptr() as _));
        let root_fn: XDefaultRootWindowFn =
            std::mem::transmute(libc::dlsym(lib, c"XDefaultRootWindow".as_ptr() as _));
        let qp: XQueryPointerFn =
            std::mem::transmute(libc::dlsym(lib, c"XQueryPointer".as_ptr() as _));
        let qk: XQueryKeymapFn =
            std::mem::transmute(libc::dlsym(lib, c"XQueryKeymap".as_ptr() as _));

        let display = open(std::ptr::null());
        if display.is_null() {
            tracing::warn!("hao-egui-overlay: XOpenDisplay(NULL) failed");
            return None;
        }
        let root = root_fn(display);
        tracing::debug!("hao-egui-overlay: X11 input ready");
        Some(Xlib {
            display,
            root,
            query_pointer_fn: qp,
            query_keymap_fn: qk,
        })
    }

    fn query_pointer(&self) -> (i32, i32, u32) {
        unsafe {
            let (mut rx, mut ry, mut wx, mut wy) = (0, 0, 0, 0);
            let mut mask = 0u32;
            let mut child = 0;
            let mut root_ret = 0;
            (self.query_pointer_fn)(
                self.display,
                self.root,
                &mut root_ret,
                &mut child,
                &mut rx,
                &mut ry,
                &mut wx,
                &mut wy,
                &mut mask,
            );
            (rx, ry, mask)
        }
    }

    fn query_keymap(&self) -> [u8; 32] {
        unsafe {
            let mut keys = [0i8; 32];
            (self.query_keymap_fn)(self.display, &mut keys);
            std::mem::transmute(keys)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_event_layouts_match_sdl() {
        assert_eq!(std::mem::size_of::<Sdl3MouseWheelEvent>(), 56);
        assert_eq!(std::mem::size_of::<Sdl2MouseWheelEvent>(), 44);
        assert_eq!(std::mem::offset_of!(Sdl3MouseWheelEvent, x), 24);
        assert_eq!(std::mem::offset_of!(Sdl3MouseWheelEvent, y), 28);
        assert_eq!(std::mem::offset_of!(Sdl2MouseWheelEvent, x), 16);
        assert_eq!(std::mem::offset_of!(Sdl2MouseWheelEvent, y), 20);
    }

    #[test]
    fn sdl_key_table_matches_x11_count() {
        assert_eq!(SDL_KEYS.len(), KEY_COUNT);
    }

    #[test]
    fn sdl_watch_is_removed() {
        type InitSubSystem = unsafe extern "C" fn(u32) -> bool;
        type PushEvent = unsafe extern "C" fn(*mut libc::c_void) -> bool;

        unsafe {
            // Skip on hosts without SDL3 instead of failing the suite.
            let lib = libc::dlopen(c"libSDL3.so.0".as_ptr(), libc::RTLD_NOW);
            if lib.is_null() {
                return;
            }
            let init = libc::dlsym(lib, c"SDL_InitSubSystem".as_ptr());
            let push = libc::dlsym(lib, c"SDL_PushEvent".as_ptr());
            if init.is_null() || push.is_null() {
                libc::dlclose(lib);
                return;
            }
            let init: InitSubSystem = std::mem::transmute(init);
            let push: PushEvent = std::mem::transmute(push);
            if !init(0x4000) {
                libc::dlclose(lib);
                return;
            }

            let Some(sdl) = Sdl::get() else {
                libc::dlclose(lib);
                return;
            };
            assert!(
                sdl.watch.is_some(),
                "SDL3 must expose SDL_RemoveEventWatch"
            );

            let mut event = Sdl3MouseWheelEvent {
                event_type: SDL_EVENT_MOUSE_WHEEL,
                _reserved: 0,
                _timestamp: 0,
                _window_id: 0,
                _which: 0,
                x: 1.0,
                y: 2.0,
                _direction: 0,
                _mouse_x: 0.0,
                _mouse_y: 0.0,
                _integer_x: 0,
                _integer_y: 0,
            };
            let event_ptr = &mut event as *mut Sdl3MouseWheelEvent as *mut libc::c_void;
            let _ = take_wheel();
            let _ = push(event_ptr);
            // Some headless setups drop pushed events; only assert removal
            // when the watch demonstrably saw the first one.
            if take_wheel() != (1.0, 2.0) {
                libc::dlclose(lib);
                return;
            }

            uninstall();
            let _ = push(event_ptr);
            assert_eq!(take_wheel(), (0.0, 0.0));
            libc::dlclose(lib);
        }
    }
}
