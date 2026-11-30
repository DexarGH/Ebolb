//! Minimal X11 binding loaded at runtime.
//!
//! The crate stays dependency-free: `libX11.so.6` is opened with `dlopen` and
//! only a small set of functions is resolved. If X11 is unavailable, the menu
//! simply does not start; the game runtime is unaffected.

use std::ffi::c_void;
use std::ffi::CStr;
use std::mem::transmute_copy;
use std::os::raw::{c_char, c_int, c_long, c_uint, c_ulong};

#[link(name = "c")]
extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
}

const RTLD_LAZY: c_int = 1;

type OpenDisplay = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type CloseDisplay = unsafe extern "C" fn(*mut c_void) -> c_int;
type RootWindow = unsafe extern "C" fn(*mut c_void) -> c_ulong;
type DefaultScreen = unsafe extern "C" fn(*mut c_void) -> c_int;
type DisplaySize = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type DefaultDepth = unsafe extern "C" fn(*mut c_void, c_int) -> c_uint;
type DefaultVisual = unsafe extern "C" fn(*mut c_void, c_int) -> *mut c_void;
type CreateWindow = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    c_int,
    c_int,
    c_uint,
    c_uint,
    c_uint,
    c_ulong,
    c_ulong,
) -> c_ulong;
type ChangeAttributes = unsafe extern "C" fn(*mut c_void, c_ulong, c_ulong, *mut c_void) -> c_int;
type SelectInput = unsafe extern "C" fn(*mut c_void, c_ulong, c_long) -> c_int;
type MapWindow = unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int;
type UnmapWindow = unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int;
type DestroyWindow = unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int;
type MoveWindow = unsafe extern "C" fn(*mut c_void, c_ulong, c_int, c_int) -> c_int;
type CreateGc = unsafe extern "C" fn(*mut c_void, c_ulong, c_ulong, *mut c_void) -> *mut c_void;
type FreeGc = unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int;
type SetForeground = unsafe extern "C" fn(*mut c_void, *mut c_void, c_ulong) -> c_int;
type CreateImage = unsafe extern "C" fn(
    *mut c_void,
    *mut c_void,
    c_uint,
    c_int,
    c_int,
    *mut c_char,
    c_uint,
    c_uint,
    c_int,
    c_int,
) -> *mut c_void;
type PutImage = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    *mut c_void,
    *mut c_void,
    c_int,
    c_int,
    c_int,
    c_int,
    c_uint,
    c_uint,
) -> c_int;
type Flush = unsafe extern "C" fn(*mut c_void) -> c_int;
type Pending = unsafe extern "C" fn(*mut c_void) -> c_int;
type NextEvent = unsafe extern "C" fn(*mut c_void, *mut u64) -> c_int;
type StringToKeysym = unsafe extern "C" fn(*const c_char) -> c_ulong;
type KeysymToKeycode = unsafe extern "C" fn(*mut c_void, c_ulong) -> c_uint;
type GrabKey =
    unsafe extern "C" fn(*mut c_void, c_int, c_uint, c_ulong, c_int, c_int, c_int) -> c_int;
type UngrabKey = unsafe extern "C" fn(*mut c_void, c_int, c_uint, c_ulong) -> c_int;
type GrabPointer = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    c_int,
    c_uint,
    c_int,
    c_int,
    c_ulong,
    c_ulong,
    c_ulong,
) -> c_int;
type UngrabPointer = unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int;
type GrabKeyboard =
    unsafe extern "C" fn(*mut c_void, c_ulong, c_int, c_int, c_int, c_ulong) -> c_int;
type UngrabKeyboard = unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int;
type CreateFontCursor = unsafe extern "C" fn(*mut c_void, c_uint) -> c_ulong;
type FreeCursor = unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int;
type WarpPointer = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    c_ulong,
    c_int,
    c_int,
    c_uint,
    c_uint,
    c_int,
    c_int,
) -> c_int;
type InternAtom = unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> c_ulong;
type ChangeProperty = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    c_ulong,
    c_ulong,
    c_int,
    c_int,
    *const u8,
    c_int,
) -> c_int;
type SetInputFocus = unsafe extern "C" fn(*mut c_void, c_ulong, c_int, c_ulong) -> c_int;

struct Xlib {
    handle: *mut c_void,
    open_display: OpenDisplay,
    close_display: CloseDisplay,
    root_window: RootWindow,
    default_screen: DefaultScreen,
    display_width: DisplaySize,
    display_height: DisplaySize,
    default_depth: DefaultDepth,
    default_visual: DefaultVisual,
    create_window: CreateWindow,
    change_attributes: ChangeAttributes,
    select_input: SelectInput,
    map_window: MapWindow,
    unmap_window: UnmapWindow,
    destroy_window: DestroyWindow,
    move_window: MoveWindow,
    create_gc: CreateGc,
    free_gc: FreeGc,
    set_foreground: SetForeground,
    create_image: CreateImage,
    put_image: PutImage,
    flush: Flush,
    pending: Pending,
    next_event: NextEvent,
    string_to_keysym: StringToKeysym,
    keysym_to_keycode: KeysymToKeycode,
    grab_key: GrabKey,
    ungrab_key: UngrabKey,
    grab_pointer: GrabPointer,
    ungrab_pointer: UngrabPointer,
    grab_keyboard: GrabKeyboard,
    ungrab_keyboard: UngrabKeyboard,
    create_font_cursor: CreateFontCursor,
    free_cursor: FreeCursor,
    warp_pointer: WarpPointer,
    intern_atom: InternAtom,
    change_property: ChangeProperty,
    set_input_focus: SetInputFocus,
}

impl Xlib {
    fn load() -> Option<Self> {
        unsafe {
            let handle = dlopen(c"libX11.so.6".as_ptr(), RTLD_LAZY);
            if handle.is_null() {
                return None;
            }

            macro_rules! symbol {
                ($name:literal, $ty:ty) => {{
                    let name = cstring($name);
                    let address = dlsym(handle, name.as_ptr());
                    if address.is_null() {
                        dlclose(handle);
                        return None;
                    }
                    transmute_copy::<*mut c_void, $ty>(&address)
                }};
            }

            Some(Self {
                handle,
                open_display: symbol!("XOpenDisplay", OpenDisplay),
                close_display: symbol!("XCloseDisplay", CloseDisplay),
                root_window: symbol!("XDefaultRootWindow", RootWindow),
                default_screen: symbol!("XDefaultScreen", DefaultScreen),
                display_width: symbol!("XDisplayWidth", DisplaySize),
                display_height: symbol!("XDisplayHeight", DisplaySize),
                default_depth: symbol!("XDefaultDepth", DefaultDepth),
                default_visual: symbol!("XDefaultVisual", DefaultVisual),
                create_window: symbol!("XCreateSimpleWindow", CreateWindow),
                change_attributes: symbol!("XChangeWindowAttributes", ChangeAttributes),
                select_input: symbol!("XSelectInput", SelectInput),
                map_window: symbol!("XMapRaised", MapWindow),
                unmap_window: symbol!("XUnmapWindow", UnmapWindow),
                destroy_window: symbol!("XDestroyWindow", DestroyWindow),
                move_window: symbol!("XMoveWindow", MoveWindow),
                create_gc: symbol!("XCreateGC", CreateGc),
                free_gc: symbol!("XFreeGC", FreeGc),
                set_foreground: symbol!("XSetForeground", SetForeground),
                create_image: symbol!("XCreateImage", CreateImage),
                put_image: symbol!("XPutImage", PutImage),
                flush: symbol!("XFlush", Flush),
                pending: symbol!("XPending", Pending),
                next_event: symbol!("XNextEvent", NextEvent),
                string_to_keysym: symbol!("XStringToKeysym", StringToKeysym),
                keysym_to_keycode: symbol!("XKeysymToKeycode", KeysymToKeycode),
                grab_key: symbol!("XGrabKey", GrabKey),
                ungrab_key: symbol!("XUngrabKey", UngrabKey),
                grab_pointer: symbol!("XGrabPointer", GrabPointer),
                ungrab_pointer: symbol!("XUngrabPointer", UngrabPointer),
                grab_keyboard: symbol!("XGrabKeyboard", GrabKeyboard),
                ungrab_keyboard: symbol!("XUngrabKeyboard", UngrabKeyboard),
                create_font_cursor: symbol!("XCreateFontCursor", CreateFontCursor),
                free_cursor: symbol!("XFreeCursor", FreeCursor),
                warp_pointer: symbol!("XWarpPointer", WarpPointer),
                intern_atom: symbol!("XInternAtom", InternAtom),
                change_property: symbol!("XChangeProperty", ChangeProperty),
                set_input_focus: symbol!("XSetInputFocus", SetInputFocus),
            })
        }
    }
}

impl Drop for Xlib {
    fn drop(&mut self) {
        unsafe {
            dlclose(self.handle);
        }
    }
}

fn cstring(text: &str) -> std::ffi::CString {
    CStr::from_bytes_with_nul(format!("{text}\0").as_bytes())
        .unwrap()
        .to_owned()
}

const CW_OVERRIDE_REDIRECT: c_ulong = 1 << 9;
const CW_EVENT_MASK: c_ulong = 1 << 11;
const EVENT_MASK: c_long = (1 << 0) | (1 << 1) | (1 << 2) | (1 << 3) | (1 << 6) | (1 << 14);
const KEY_PRESS: u32 = 2;
const BUTTON_PRESS: u32 = 4;
const BUTTON_RELEASE: u32 = 5;
const MOTION_NOTIFY: u32 = 6;
const EXPOSE: u32 = 12;
const MAPPING_NOTIFY: u32 = 34;
const GRAB_MODE_ASYNC: c_int = 1;
const CURRENT_TIME: c_ulong = 0;
const REVERT_TO_PARENT: c_int = 2;
const Z_PIXMAP: c_int = 2;
const PROP_MODE_REPLACE: c_int = 0;
const ATOM: c_ulong = 4;
const XC_LEFT_PTR: c_uint = 68;

#[repr(C)]
struct SetWindowAttributes {
    background_pixmap: c_ulong,
    background_pixel: c_ulong,
    border_pixmap: c_ulong,
    border_pixel: c_ulong,
    bit_gravity: c_int,
    win_gravity: c_int,
    backing_store: c_int,
    backing_planes: c_ulong,
    backing_pixel: c_ulong,
    save_under: c_int,
    event_mask: c_long,
    do_not_propagate_mask: c_long,
    override_redirect: c_int,
    colormap: c_ulong,
    cursor: c_ulong,
}

impl Default for SetWindowAttributes {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

/// A pointer/keyboard event. Xlib puts all of these at the same offsets.
#[derive(Clone, Copy, Debug, Default)]
pub struct InputEvent {
    pub kind: u32,
    pub x: i32,
    pub y: i32,
    pub root_x: i32,
    pub root_y: i32,
    pub code: u32,
    pub state: u32,
}

/// Overlay window plus its X connection.
pub struct Window {
    lib: Xlib,
    display: *mut c_void,
    root: c_ulong,
    window: c_ulong,
    gc: *mut c_void,
    image: *mut c_void,
    cursor: c_ulong,
    width: usize,
    height: usize,
    masks: [u32; 3],
    depth: c_uint,
    insert_keycode: u32,
    grabbed: bool,
    x: i32,
    y: i32,
}

impl Window {
    pub fn open(width: usize, height: usize) -> Option<Self> {
        let lib = Xlib::load()?;
        unsafe {
            let display = (lib.open_display)(std::ptr::null());
            if display.is_null() {
                return None;
            }

            let screen = (lib.default_screen)(display);
            let root = (lib.root_window)(display);
            let screen_width = (lib.display_width)(display, screen).max(1) as usize;
            let screen_height = (lib.display_height)(display, screen).max(1) as usize;
            let depth = (lib.default_depth)(display, screen);
            let visual = (lib.default_visual)(display, screen);
            let masks = [
                *(visual as *const u64).add(3) as u32,
                *(visual as *const u64).add(4) as u32,
                *(visual as *const u64).add(5) as u32,
            ];

            let initial_x = (screen_width.saturating_sub(width) / 2) as c_int;
            let initial_y = (screen_height.saturating_sub(height) / 3) as c_int;

            let mut attributes = SetWindowAttributes::default();
            attributes.override_redirect = 1;
            attributes.event_mask = EVENT_MASK;
            let window = (lib.create_window)(
                display,
                root,
                initial_x,
                initial_y,
                width as c_uint,
                height as c_uint,
                0,
                0,
                0,
            );
            (lib.change_attributes)(
                display,
                window,
                CW_OVERRIDE_REDIRECT | CW_EVENT_MASK,
                &mut attributes as *mut _ as *mut c_void,
            );
            (lib.select_input)(display, window, EVENT_MASK);

            let window_type = (lib.intern_atom)(display, c"_NET_WM_WINDOW_TYPE".as_ptr(), 0);
            let popup_menu =
                (lib.intern_atom)(display, c"_NET_WM_WINDOW_TYPE_POPUP_MENU".as_ptr(), 0);
            let state = (lib.intern_atom)(display, c"_NET_WM_STATE".as_ptr(), 0);
            let above = (lib.intern_atom)(display, c"_NET_WM_STATE_ABOVE".as_ptr(), 0);
            if window_type != 0 && popup_menu != 0 {
                let values = [popup_menu];
                (lib.change_property)(
                    display,
                    window,
                    window_type,
                    ATOM,
                    32,
                    PROP_MODE_REPLACE,
                    values.as_ptr() as *const u8,
                    1,
                );
            }
            if state != 0 && above != 0 {
                let values = [above];
                (lib.change_property)(
                    display,
                    window,
                    state,
                    ATOM,
                    32,
                    PROP_MODE_REPLACE,
                    values.as_ptr() as *const u8,
                    1,
                );
            }

            let gc = (lib.create_gc)(display, window, 0, std::ptr::null_mut());
            let insert_keysym = (lib.string_to_keysym)(c"Insert".as_ptr());
            let insert_keycode = (lib.keysym_to_keycode)(display, insert_keysym) as u32;
            let cursor = (lib.create_font_cursor)(display, XC_LEFT_PTR);

            Some(Self {
                lib,
                display,
                root,
                window,
                gc,
                image: std::ptr::null_mut(),
                cursor,
                width,
                height,
                masks,
                depth,
                insert_keycode,
                grabbed: false,
                x: initial_x,
                y: initial_y,
            })
        }
    }

    pub fn insert_keycode(&self) -> u32 {
        self.insert_keycode
    }

    pub fn x(&self) -> i32 {
        self.x
    }

    pub fn y(&self) -> i32 {
        self.y
    }

    pub fn grab_hotkey(&self) {
        if self.insert_keycode == 0 {
            return;
        }
        for modifiers in [0u32, 1 << 4] {
            unsafe {
                (self.lib.grab_key)(
                    self.display,
                    self.insert_keycode as c_int,
                    modifiers,
                    self.root,
                    0,
                    GRAB_MODE_ASYNC,
                    GRAB_MODE_ASYNC,
                );
            }
        }
        unsafe {
            (self.lib.select_input)(self.display, self.root, 1 << 0);
            (self.lib.flush)(self.display);
        }
    }

    pub fn grab_input(&mut self) {
        if self.grabbed {
            return;
        }
        unsafe {
            (self.lib.map_window)(self.display, self.window);
            (self.lib.flush)(self.display);
            (self.lib.grab_pointer)(
                self.display,
                self.window,
                0,
                (1 << 2) | (1 << 3) | (1 << 6),
                GRAB_MODE_ASYNC,
                GRAB_MODE_ASYNC,
                0,
                self.cursor,
                CURRENT_TIME,
            );
            (self.lib.grab_keyboard)(
                self.display,
                self.window,
                0,
                GRAB_MODE_ASYNC,
                GRAB_MODE_ASYNC,
                CURRENT_TIME,
            );
            (self.lib.set_input_focus)(self.display, self.window, REVERT_TO_PARENT, CURRENT_TIME);
            (self.lib.warp_pointer)(
                self.display,
                0,
                self.window,
                0,
                0,
                0,
                0,
                self.width as c_int / 2,
                self.height as c_int / 2,
            );
            (self.lib.flush)(self.display);
        }
        self.grabbed = true;
    }

    pub fn release_input(&mut self) {
        if !self.grabbed {
            return;
        }
        unsafe {
            (self.lib.ungrab_keyboard)(self.display, CURRENT_TIME);
            (self.lib.ungrab_pointer)(self.display, CURRENT_TIME);
            (self.lib.unmap_window)(self.display, self.window);
            (self.lib.flush)(self.display);
        }
        self.grabbed = false;
    }

    pub fn move_to(&mut self, x: i32, y: i32) {
        self.x = x;
        self.y = y;
        unsafe {
            (self.lib.move_window)(self.display, self.window, x, y);
            (self.lib.flush)(self.display);
        }
    }

    pub fn pending(&self) -> usize {
        unsafe { (self.lib.pending)(self.display).max(0) as usize }
    }

    pub fn next_event(&self) -> Option<InputEvent> {
        let mut storage = [0u64; 32];
        unsafe {
            if (self.lib.next_event)(self.display, storage.as_mut_ptr()) != 0 {
                return None;
            }
            let bytes = storage.as_ptr() as *const u8;
            let kind = *(bytes as *const u32) & 0x7fff_ffff;
            if kind == MAPPING_NOTIFY {
                return Some(InputEvent {
                    kind,
                    ..InputEvent::default()
                });
            }
            if !matches!(
                kind,
                KEY_PRESS | BUTTON_PRESS | BUTTON_RELEASE | MOTION_NOTIFY | EXPOSE
            ) {
                return None;
            }
            let event = InputEvent {
                kind,
                x: *(bytes.add(64) as *const i32),
                y: *(bytes.add(68) as *const i32),
                root_x: *(bytes.add(72) as *const i32),
                root_y: *(bytes.add(76) as *const i32),
                state: *(bytes.add(80) as *const u32),
                code: *(bytes.add(84) as *const u32),
            };
            Some(event)
        }
    }

    pub fn present(&mut self, pixels: &mut [u8]) {
        if !self.grabbed || pixels.len() != self.width * self.height * 4 {
            return;
        }
        unsafe {
            if self.image.is_null() {
                self.image = (self.lib.create_image)(
                    self.display,
                    (self.lib.default_visual)(
                        self.display,
                        (self.lib.default_screen)(self.display),
                    ),
                    self.depth,
                    Z_PIXMAP,
                    0,
                    pixels.as_mut_ptr() as *mut c_char,
                    self.width as c_uint,
                    self.height as c_uint,
                    32,
                    (self.width * 4) as c_int,
                );
            }
            if self.image.is_null() {
                return;
            }
            (self.lib.set_foreground)(self.display, self.gc, 0);
            (self.lib.put_image)(
                self.display,
                self.window,
                self.gc,
                self.image,
                0,
                0,
                0,
                0,
                self.width as c_uint,
                self.height as c_uint,
            );
            (self.lib.flush)(self.display);
        }
    }

    /// Colour masks of the screen visual, used by the software rasterizer.
    pub fn pixel_masks(&self) -> [u32; 3] {
        self.masks
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            if self.grabbed {
                (self.lib.ungrab_keyboard)(self.display, CURRENT_TIME);
                (self.lib.ungrab_pointer)(self.display, CURRENT_TIME);
            }
            if self.insert_keycode != 0 {
                for modifiers in [0u32, 1 << 4] {
                    (self.lib.ungrab_key)(
                        self.display,
                        self.insert_keycode as c_int,
                        modifiers,
                        self.root,
                    );
                }
            }
            if self.cursor != 0 {
                (self.lib.free_cursor)(self.display, self.cursor);
            }
            if !self.gc.is_null() {
                (self.lib.free_gc)(self.display, self.gc);
            }
            (self.lib.destroy_window)(self.display, self.window);
            (self.lib.close_display)(self.display);
        }
    }
}
