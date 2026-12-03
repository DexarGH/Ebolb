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

/// Alpha of the backdrop behind the menu. The menu is a floating window, so
/// the rest of the screen stays fully transparent.
const DIM_ALPHA: u8 = 0;

// The menu window covers the whole screen while it is open and takes input over
// the whole screen. Only the menu rectangle is painted; the rest stays
// transparent. A margin around the menu was not enough: as soon as the pointer
// left it, the window under the crosshair was CS2's, a focus-follows-mouse
// window manager activated the game, and in a match the game never handed the
// pointer back. A screen-sized input window keeps every pointer position on the
// menu while it is open.

#[link(name = "c")]
extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

const RTLD_LAZY: c_int = 1;
const RTLD_NOLOAD: c_int = 0x00004;

type SdlGetKeyboardState = unsafe extern "C" fn(*mut c_int) -> *const u8;
type SdlGetMouseState = unsafe extern "C" fn(*mut c_int, *mut c_int) -> u32;
type SdlGetScancodeFromKey = unsafe extern "C" fn(u32, *mut c_void) -> u32;
type SdlPumpEvents = unsafe extern "C" fn();

/// SDL keyboard state. The game pumps SDL events on its own threads, so the
/// scancode array reflects the physical Insert key even when the game window
/// has focus and X11 never sees the key press.
struct SdlKeyboard {
    get_keyboard_state: SdlGetKeyboardState,
    get_mouse_state: SdlGetMouseState,
    get_scancode_from_key: SdlGetScancodeFromKey,
    pump_events: SdlPumpEvents,
}

impl SdlKeyboard {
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
                    let scancode = dlsym(handle, c"SDL_GetScancodeFromKey".as_ptr());
                    let pump = dlsym(handle, c"SDL_PumpEvents".as_ptr());
                    if kb.is_null() || mouse.is_null() || scancode.is_null() || pump.is_null() {
                        continue;
                    }
                    return Some(Self {
                        get_keyboard_state: std::mem::transmute(kb),
                        get_mouse_state: std::mem::transmute(mouse),
                        get_scancode_from_key: std::mem::transmute(scancode),
                        pump_events: std::mem::transmute(pump),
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

    pub fn scancode_from_keysym(&self, keysym: u64) -> Option<u16> {
        let scancode = unsafe { (self.get_scancode_from_key)(keysym as u32, std::ptr::null_mut()) };
        if scancode == 0 {
            None
        } else {
            Some(scancode as u16)
        }
    }

    pub fn pump(&self) {
        unsafe { (self.pump_events)() };
    }
}

/// Resolves SDL lazily, on first use. The library is already loaded by the
/// game, so this is not a blocking load.
fn sdl() -> Option<&'static SdlKeyboard> {
    static SDL: OnceLock<Option<SdlKeyboard>> = OnceLock::new();
    let loaded = SDL.get_or_init(|| {
        let loaded = SdlKeyboard::load();
        if loaded.is_none() {
            logging::warn("menu: SDL keyboard state unavailable; INSERT hotkey disabled");
        }
        loaded
    });
    loaded.as_ref()
}

/// Reads a physical keyboard key through SDL. `None` means SDL is not loaded
/// yet or the scancode is out of range.
pub fn sdl_available() -> bool {
    sdl().is_some()
}

pub fn sdl_scancode_from_keysym(keysym: u64) -> Option<u16> {
    sdl()?.scancode_from_keysym(keysym)
}

pub fn sdl_pump_events() {
    if let Some(sdl) = sdl() {
        sdl.pump();
    }
}

pub fn keyboard_key_down(scancode: u16) -> Option<bool> {
    sdl()?.key_down(scancode)
}

/// Reads the physical INSERT key from SDL. The menu toggle is driven from the
/// game thread, so it works even when the HUD panel does not own keyboard
/// focus.
pub fn insert_key_down() -> Option<bool> {
    sdl()?.insert_down()
}

/// Reads a mouse button (1 = left, 2 = middle, 3 = right, 4/5 = side buttons).
pub fn mouse_button_down(button: u8) -> Option<bool> {
    sdl()?.mouse_down(button)
}

/// Returns the raw SDL keyboard state array and its length.
pub fn sdl_keyboard_state() -> Option<(*const u8, usize)> {
    let sdl = sdl()?;
    let mut numkeys = 0;
    let state = unsafe { (sdl.get_keyboard_state)(&mut numkeys) };
    if state.is_null() {
        None
    } else if numkeys <= 0 {
        Some((state, 512))
    } else {
        Some((state, numkeys as usize))
    }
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
    if std::env::var_os("VIBEKILL_NO_UI").is_some() {
        return;
    }
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }

    let spawned = std::thread::Builder::new()
        .name("vibekill-menu".to_owned())
        .stack_size(1 << 20)
        .spawn(move || run(config_path));

    if let Err(error) = spawned {
        STARTED.store(false, Ordering::SeqCst);
        logging::error(format!("cannot start the menu thread: {error}"));
    }
}

static STARTED: AtomicBool = AtomicBool::new(false);
static PANEL_WARNED: AtomicBool = AtomicBool::new(false);

/// Set once the Panorama engine and main menu panel are reachable.
static PANORAMA_AVAILABLE: AtomicBool = AtomicBool::new(false);
/// Set once the Panorama HUD panels are actually created.
static PANORAMA_HUD_AVAILABLE: AtomicBool = AtomicBool::new(false);
/// INSERT press relayed from the X11/SDL hotkey path to the Panorama poller.
static PANORAMA_TOGGLE: AtomicBool = AtomicBool::new(false);

pub fn set_panorama_available(available: bool) {
    PANORAMA_AVAILABLE.store(available, Ordering::SeqCst);
}

pub fn panorama_available() -> bool {
    PANORAMA_AVAILABLE.load(Ordering::SeqCst)
}

pub fn set_panorama_hud_available(available: bool) {
    PANORAMA_HUD_AVAILABLE.store(available, Ordering::SeqCst);
}

pub fn panorama_hud_available() -> bool {
    PANORAMA_HUD_AVAILABLE.load(Ordering::SeqCst)
}

/// Requests one Panorama menu toggle. The game thread consumes it.
pub fn request_panorama_toggle() {
    PANORAMA_TOGGLE.store(true, Ordering::SeqCst);
}

pub fn take_panorama_toggle() -> bool {
    PANORAMA_TOGGLE.swap(false, Ordering::SeqCst)
}

/// A settings panel drawn into its own X11 window.
///
/// Panels used to be painted inside the menu window and were clipped by it.
/// Each one now owns a window with a real input region, so it can be dragged
/// anywhere on the screen and it keeps the pointer itself instead of letting it
/// fall through to CS2 (which used to activate the game as soon as the player
/// aimed at one of its sliders). Its widgets are laid out in menu coordinates,
/// so the panel's own events are translated by `(x, y)` and fed to the same
/// menu state.
struct PanelWindow {
    id: &'static str,
    window: ui::x11::Window,
    pixels: Vec<u8>,
    height: usize,
    /// Position of the panel in menu coordinates; kept in sync with the window
    /// position on every frame.
    x: i32,
    y: i32,
}

impl PanelWindow {
    /// True when the pointer at root coordinates `(x, y)` is over the panel.
    fn contains(&self, x: i32, y: i32) -> bool {
        let (width, height) = self.window.size();
        x >= self.window.x()
            && y >= self.window.y()
            && x < self.window.x() + width as i32
            && y < self.window.y() + height as i32
    }

    fn open(id: &'static str, height: usize) -> Option<Self> {
        let width = menu::DETACHED_W as usize;
        let Some(window) = ui::x11::Window::open_panel(width, height) else {
            if !PANEL_WARNED.swap(true, Ordering::SeqCst) {
                logging::warn("menu: cannot create settings panel windows (libXext unavailable?)");
            }
            return None;
        };
        window.round_corners(menu::PANEL_RADIUS);
        window.set_visible(false);
        Some(Self {
            id,
            window,
            pixels: vec![0u8; width * height * 4],
            height,
            x: 0,
            y: 0,
        })
    }
}

/// Creates, moves, draws and removes the settings panel windows.
fn sync_panels(
    panels: &mut Vec<PanelWindow>,
    menu: &mut menu::Menu,
    origin: (i32, i32),
    visible: bool,
) {
    let rects = menu.panel_rects();
    panels.retain(|panel| rects.iter().any(|(id, ..)| *id == panel.id));

    for (id, x, y, _width, height) in rects {
        let height = height as usize;
        let index = match panels.iter().position(|panel| panel.id == id) {
            Some(index) if panels[index].height == height => index,
            Some(index) => {
                panels.remove(index);
                match PanelWindow::open(id, height) {
                    Some(panel) => {
                        panels.push(panel);
                        panels.len() - 1
                    }
                    None => continue,
                }
            }
            None => match PanelWindow::open(id, height) {
                Some(panel) => {
                    panels.push(panel);
                    panels.len() - 1
                }
                None => continue,
            },
        };

        let panel = &mut panels[index];
        panel.x = x;
        panel.y = y;
        panel.window.move_to(origin.0 + x, origin.1 + y);
        if !visible {
            panel.window.set_visible(false);
            continue;
        }
        let masks = panel.window.pixel_masks();
        {
            let mut canvas = draw::Canvas::new(
                &mut panel.pixels,
                menu::DETACHED_W as usize,
                panel.height,
                masks,
            );
            menu.draw_panel(id, &mut canvas);
        }
        // Draw before mapping so the panel never flashes its raw background.
        panel.window.present(&mut panel.pixels);
        panel.window.set_visible(true);
    }
}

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
    let (window_width, window_height) = window.size();
    // The window covers the whole screen and stays at the root origin, so
    // `origin` *is* the menu rectangle in root coordinates. Dragging the menu
    // moves this rectangle and the bounding shape, never the window: shrinking
    // the window would hand the rest of the screen back to the game.
    let mut origin = (
        window_width.saturating_sub(menu::WIDTH) as i32 / 2,
        window_height.saturating_sub(menu::HEIGHT) as i32 / 3,
    );
    let mut menu = menu::Menu::new(
        ui::read_config(path),
        window.insert_keycode(),
        origin.0,
        origin.1,
    );
    let mut pixels = vec![0u8; window_width * window_height * 4];
    let alpha_offset = window.alpha_offset();
    let mut dim = [0u8; 4];
    dim[alpha_offset] = DIM_ALPHA;
    let mut last_origin: Option<(i32, i32)> = None;
    let mut fade_start: Option<Instant> = None;
    let mut closing = false;
    let mut close_start: Option<Instant> = None;
    let mut panels: Vec<PanelWindow> = Vec::new();
    // Menu requested by INSERT; the window itself is shown only while the
    // game is focused.
    let mut open = false;
    let mut visible = false;
    // Set when the game window definitely lost focus; `process_focused` can
    // return `None` after the menu released its grab, and that must not make
    // the menu pop back up on its own.
    let mut lost_focus = false;
    let mut hotkey = Hotkey::new();
    let mut last_check = Instant::now();
    let mut focus_check = Instant::now();
    let mut known_mtime = mtime(path);
    let mut was_binding = false;

    loop {
        let mut toggle = false;

        while window.pending() > 0 {
            let Some(event) = window.next_event() else {
                continue;
            };
            // While binding, capture the next X11 key/button directly from the
            // menu window instead of relying on SDL state, which the game does
            // not update while the menu holds the keyboard grab.
            if visible && menu.is_binding_hotkey() {
                match event.kind {
                    2 => {
                        let keysym = window.keycode_to_keysym(event.code);
                        if keysym == 0x001b || keysym == 0xff1b {
                            menu.cancel_binding_hotkey();
                        } else if let Some(scancode) =
                            crate::ingame_ui::sdl_scancode_from_keysym(keysym)
                        {
                            logging::info(format!("bind: key {}", scancode));
                            crate::ui::submit_bound_hotkey(crate::config::AimHotkey::Key(
                                scancode,
                            ));
                        } else {
                            logging::warn(format!("bind: unmapped key keysym={:#x}", keysym));
                        }
                        continue;
                    }
                    4 => {
                        let hotkey = match event.code {
                            1 => Some(crate::config::AimHotkey::Mouse1),
                            2 => Some(crate::config::AimHotkey::Mouse2),
                            8 => Some(crate::config::AimHotkey::Mouse4),
                            9 => Some(crate::config::AimHotkey::Mouse5),
                            _ => None,
                        };
                        if let Some(hotkey) = hotkey {
                            logging::info(format!("bind: mouse {}", event.code));
                            crate::ui::submit_bound_hotkey(hotkey);
                        }
                        continue;
                    }
                    _ => {}
                }
            }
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
            // The window starts at the root origin, so the event coordinates
            // are root coordinates and only the menu origin is removed here.
            let mut local = event;
            local.x -= origin.0;
            local.y -= origin.1;
            let in_title =
                local.x >= 0 && local.x < menu::WIDTH as i32 && local.y >= 0 && local.y <= TITLE_H;
            if event.kind == 4 && event.code == 1 && in_title {
                menu.begin_drag(origin.0, origin.1, event.root_x, event.root_y);
            }
            if event.kind == 5 && event.code == 1 {
                menu.end_drag();
            }
            if let Some((x, y)) = menu.handle_event(local) {
                move_menu(&window, &mut menu, &mut origin, x, y);
            }
        }

        // Panels own their windows, so their pointer events arrive on their
        // own connections instead of the menu window's queue. Forward them
        // through the same handler after shifting them from panel-local to
        // menu coordinates; the root coordinates keep window dragging intact.
        if visible {
            drain_panel_events(&mut panels, &mut menu, &mut window, &mut origin);
        }

        // Track bind mode transitions for logging only; actual capture happens
        // from X11 key/button events above.
        if visible && menu.is_binding_hotkey() {
            if !was_binding {
                was_binding = true;
                logging::info(format!("bind: started (x11, sdl={})", crate::ingame_ui::sdl_available()));
            }
        } else {
            was_binding = false;
        }

        // SDL sees Insert even when the game window holds the keyboard.
        if hotkey.toggled() == Some(true) {
            toggle = true;
        }

        // The X11 window is the in-game menu. Panorama's HUD does not receive
        // input while a match has the cursor, so routing INSERT there would
        // leave the menu unreachable outside the pause menu.
        if toggle {
            if open && !closing {
                // User-initiated close: keep the window mapped for the fade-out.
                closing = true;
                close_start = Some(Instant::now());
                window.release_grabs(true);
                window.reject_input();
            } else if !open {
                open = true;
            }
        }

        // The menu belongs to the game: it is hidden while another application
        // is focused and appears again automatically when the game gets the
        // focus back. While it is visible the input grabs are kept alive so
        // the game cannot take the pointer or keyboard mid-interaction.
        if focus_check.elapsed() >= Duration::from_millis(200) {
            focus_check = Instant::now();
            match window.process_focused() {
                Some(false) => lost_focus = true,
                Some(true) => lost_focus = false,
                None => {}
            }
            let wanted = open && !lost_focus;
            if wanted != visible {
                visible = wanted;
                if visible {
                    window.set_visible(true);
                    window.accept_input_everywhere();
                    window.grab_input(false);
                    window.focus();
                    fade_start = Some(Instant::now());
                    // The backdrop is painted over the whole screen once; the
                    // per-frame paint only covers the moving menu rectangle.
                    dim[alpha_offset] = 0;
                    fill_dim(
                        &mut pixels,
                        window_width,
                        window_height,
                        (0, 0, window_width as i32, window_height as i32),
                        &dim,
                    );
                    window.present(&mut pixels);
                    last_origin = None;
                    let (pointer, keyboard) = window.grabs();
                    logging::info(format!(
                        "menu shown (pointer grab={pointer}, keyboard grab={keyboard})"
                    ));
                    menu.restart_transition();
                } else {
                    // Focus goes back to the game only when the player closed
                    // the menu; hiding because another application was
                    // activated must not steal it back.
                    window.release_input(!open);
                    fade_start = None;
                    menu.end_drag();
                    logging::info(if open {
                        "menu hidden: game window lost focus"
                    } else {
                        "menu closed"
                    });
                }
            }
        }

        if !visible {
            sync_panels(&mut panels, &mut menu, origin, false);
            menu.end_frame();
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }

        // The game keeps the focus as long as the pointer is over its window
        // (many window managers use focus-follows-mouse) and CS2 grabs the
        // pointer itself for mouse-look, so the grab above is best-effort. The
        // menu therefore re-asserts the focus and the grabs every tick and
        // pulls the pointer back inside its own windows.
        window.maintain_input(false);
        // A managed window (the game's) can be raised over this override-
        // redirect one when CS2 is activated; then the pointer belongs to the
        // game again. Keep the backdrop on top every tick.
        window.raise();

        // Re-read the config when the file changed underneath us (the runtime
        // also writes it), unless the menu has unsaved edits of its own.
        if last_check.elapsed() >= Duration::from_secs(1) {
            // The game process is gone: stop the menu thread so its window is
            // unmapped instead of outliving CS2. Only trust a successful read
            // of /proc/self/maps: a transient read failure must not be treated
            // as "module unloaded" (that used to kill the menu thread and
            // leave INSERT dead after a workspace switch).
            let maps_ok = std::fs::read_to_string("/proc/self/maps")
                .map(|maps| {
                    maps.lines().any(|line| {
                        line.split_whitespace()
                            .last()
                            .map(|p| {
                                std::path::Path::new(p).file_name().and_then(|n| n.to_str())
                                    == Some(crate::build::CLIENT_MODULE)
                            })
                            .unwrap_or(false)
                    })
                })
                .unwrap_or(true);
            if !maps_ok {
                break;
            }
            let current = mtime(path);
            if current.is_some() && current != known_mtime && !menu.changed {
                menu.config = ui::read_config(path);
            }
            known_mtime = current;
            // Re-establish the passive Insert grab: workspace switches and WM
            // focus changes can drop it, which would leave the menu deaf to
            // INSERT afterwards.
            window.grab_hotkey();
            last_check = Instant::now();
        }

        // Smooth fade-out on user-initiated close: keep the window mapped and
        // fade alpha to zero, then unmap.
        if closing {
            let t = close_start
                .map(|s| s.elapsed().as_secs_f32() / 0.16)
                .unwrap_or(1.0)
                .clamp(0.0, 1.0);
            if t >= 1.0 {
                closing = false;
                close_start = None;
                open = false;
                fade_start = None;
                last_origin = None;
                window.set_visible(false);
                visible = false;
                sync_panels(&mut panels, &mut menu, origin, false);
                menu.end_frame();
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            let backdrop_alpha = (DIM_ALPHA as f32 * (1.0 - t)) as u8;
            let menu_alpha = (255.0 * (1.0 - t)) as u8;
            dim[alpha_offset] = backdrop_alpha;
            fill_dim(
                &mut pixels,
                window_width,
                window_height,
                (0, 0, window_width as i32, window_height as i32),
                &dim,
            );
            let status = ui::current_status();
            {
                let mut canvas = draw::Canvas::new(
                    &mut pixels,
                    window_width,
                    window_height,
                    window.pixel_masks(),
                )
                .with_origin(origin.0, origin.1, menu::WIDTH, menu::HEIGHT);
                menu.draw(&mut canvas, &status);
            }
            mark_opaque(
                &mut pixels,
                window_width,
                window_height,
                (origin.0, origin.1, menu::WIDTH as i32, menu::HEIGHT as i32),
                alpha_offset,
                menu_alpha,
            );
            window.present(&mut pixels);
            sync_panels(&mut panels, &mut menu, origin, true);
            menu.end_frame();
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }

        // Smooth fade-in of the backdrop: alpha ramps 0 -> DIM_ALPHA over ~160ms.
        let fade_t = fade_start
            .map(|start| {
                (Instant::now().duration_since(start).as_secs_f32() / 0.16).clamp(0.0, 1.0)
            })
            .unwrap_or(1.0);
        let current_alpha = (DIM_ALPHA as f32 * fade_t) as u8;
        dim[alpha_offset] = current_alpha;
        let fading = current_alpha < DIM_ALPHA;

        if fading {
            // Repaint everything at the current alpha so the fade is uniform.
            fill_dim(
                &mut pixels,
                window_width,
                window_height,
                (0, 0, window_width as i32, window_height as i32),
                &dim,
            );
        } else if let Some(previous) = last_origin {
            if previous != origin {
                fill_dim(
                    &mut pixels,
                    window_width,
                    window_height,
                    (
                        previous.0,
                        previous.1,
                        menu::WIDTH as i32,
                        menu::HEIGHT as i32,
                    ),
                    &dim,
                );
            }
        }
        let status = ui::current_status();
        {
            let mut canvas = draw::Canvas::new(
                &mut pixels,
                window_width,
                window_height,
                window.pixel_masks(),
            )
            .with_origin(origin.0, origin.1, menu::WIDTH, menu::HEIGHT);
            menu.draw(&mut canvas, &status);
        }
        // The rasterizer writes the colour channels only, leaving the alpha
        // byte at zero. The menu is opaque even though the backdrop is not,
        // so every pixel it covers gets alpha 255 afterwards.
        mark_opaque(
            &mut pixels,
            window_width,
            window_height,
            (origin.0, origin.1, menu::WIDTH as i32, menu::HEIGHT as i32),
            alpha_offset,
            255,
        );
        let previous_origin = last_origin;
        last_origin = Some(origin);
        if fading {
            window.present(&mut pixels);
        } else {
            let dirty = match previous_origin {
                Some(previous) if previous != origin => union(
                    (
                        previous.0,
                        previous.1,
                        menu::WIDTH as i32,
                        menu::HEIGHT as i32,
                    ),
                    (origin.0, origin.1, menu::WIDTH as i32, menu::HEIGHT as i32),
                ),
                _ => (origin.0, origin.1, menu::WIDTH as i32, menu::HEIGHT as i32),
            };
            window.present_region(
                &mut pixels,
                dirty.0.max(0) as usize,
                dirty.1.max(0) as usize,
                dirty.2 as usize,
                dirty.3 as usize,
            );
        }

        // Panels are drawn after the menu so they consume the same input
        // frame; only then are the one-frame press/release edges cleared.
        if let Some(id) = menu.take_closed_panel() {
            menu.remove_panel(id);
        }
        sync_panels(&mut panels, &mut menu, origin, true);
        menu.end_frame();

        if menu.changed {
            if let Some(path) = path {
                if let Err(error) = menu.config.save(path) {
                    logging::warn(format!("cannot save menu config: {error}"));
                }
            }
            ui::submit_config(&menu.config);
            menu.changed = false;
        }
        if menu.close_requested {
            menu.close_requested = false;
            if !closing {
                closing = true;
                close_start = Some(Instant::now());
                window.release_grabs(true);
                window.reject_input();
            }
        }

        // A short tick keeps the menu responsive while it is open: the grabs
        // are re-asserted, the backdrop fades in and the pointer stays on the
        // menu window. 5 ms is smooth enough for dragging without burning CPU.
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Moves the menu rectangle inside the fixed, screen-sized window.
///
/// The window is never moved or resized: it has to keep covering the screen so
/// the game cannot receive the pointer while the menu is open. Only the drawn
/// rectangle follows the drag.
fn move_menu(
    window: &ui::x11::Window,
    menu: &mut menu::Menu,
    origin: &mut (i32, i32),
    x: i32,
    y: i32,
) {
    // The window cannot move, so the rectangle is clamped instead: the menu is
    // never drawn partially off-screen (that would also offset the presented
    // region from the buffer).
    let (width, height) = window.size();
    let x = x.clamp(0, (width as i32 - menu::WIDTH as i32).max(0));
    let y = y.clamp(0, (height as i32 - menu::HEIGHT as i32).max(0));
    *origin = (x, y);
    menu.set_origin(x, y);
}

/// Paints the translucent backdrop over `rect` (in window coordinates).
///
/// The colour channels are zero (black) and only the alpha byte is set, so
/// the result is a dark, see-through layer over the game.
fn fill_dim(
    pixels: &mut [u8],
    window_width: usize,
    window_height: usize,
    rect: (i32, i32, i32, i32),
    dim: &[u8; 4],
) {
    let (left, top, width, height) = rect;
    let x0 = left.max(0) as usize;
    let y0 = top.max(0) as usize;
    let x1 = ((left + width).max(0) as usize).min(window_width);
    let y1 = ((top + height).max(0) as usize).min(window_height);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    for row in y0..y1 {
        let start = (row * window_width + x0) * 4;
        let end = (row * window_width + x1) * 4;
        for chunk in pixels[start..end].chunks_exact_mut(4) {
            chunk.copy_from_slice(dim);
        }
    }
}

/// Sets the alpha byte of every pixel in `rect` to 255.
///
/// The software rasterizer only writes the colour channels, so an opaque
/// menu has to have its alpha filled in afterwards; the backdrop keeps its
/// translucent alpha.
fn mark_opaque(
    pixels: &mut [u8],
    window_width: usize,
    window_height: usize,
    rect: (i32, i32, i32, i32),
    alpha_offset: usize,
    alpha: u8,
) {
    let (left, top, width, height) = rect;
    let x0 = left.max(0) as usize;
    let y0 = top.max(0) as usize;
    let x1 = ((left + width).max(0) as usize).min(window_width);
    let y1 = ((top + height).max(0) as usize).min(window_height);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    for row in y0..y1 {
        let start = (row * window_width + x0) * 4;
        let end = (row * window_width + x1) * 4;
        for chunk in pixels[start..end].chunks_exact_mut(4) {
            chunk[alpha_offset] = alpha;
        }
    }
}

/// Axis-aligned union of two rectangles (x, y, width, height).
fn union(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    let x0 = a.0.min(b.0);
    let y0 = a.1.min(b.1);
    let x1 = (a.0 + a.2).max(b.0 + b.2);
    let y1 = (a.1 + a.3).max(b.1 + b.3);
    (x0, y0, x1 - x0, y1 - y0)
}

/// Feeds the pointer events that landed on a settings panel into the menu.
///
/// Each panel is a separate X11 window with its own event queue, while its
/// widgets are hit-tested in menu coordinates (`Detached` offset + local
/// position, see `menu::Menu::draw_panel`). Translating the event position by
/// the panel offset therefore makes the panel handle exactly like the menu
/// window would have if it were larger.
fn drain_panel_events(
    panels: &mut [PanelWindow],
    menu: &mut menu::Menu,
    window: &ui::x11::Window,
    origin: &mut (i32, i32),
) {
    for panel in panels.iter_mut() {
        while panel.window.pending() > 0 {
            let Some(event) = panel.window.next_event() else {
                continue;
            };
            if event.kind == 34 {
                continue;
            }
            let mut local = event;
            local.x += panel.x;
            local.y += panel.y;
            if let Some((x, y)) = menu.handle_event(local) {
                move_menu(window, menu, origin, x, y);
            }
        }
    }
}

/// Waits for an X server. Under a Wayland session the game talks to
/// XWayland through the same `DISPLAY`, so the window still opens.
fn open_window() -> Option<ui::x11::Window> {
    // Screen-sized: while the menu is open, every pointer position on the
    // screen has to belong to this window (see the note at the top of the
    // module). The screen size is cached by the ESP overlay thread; the X
    // server is asked directly when that has not happened yet.
    let (width, height) = ui::x11::screen_size()
        .or_else(|| ui::screen_size().map(|(w, h)| (w as usize, h as usize)))
        .unwrap_or((menu::WIDTH, menu::HEIGHT));
    for attempt in 0..30 {
        if let Some(mut window) = ui::x11::Window::open_menu(width, height) {
            // `open` centres the window; the menu coordinates are root
            // coordinates only when the window sits at the root origin.
            window.move_to(0, 0);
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
