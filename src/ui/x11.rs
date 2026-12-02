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
type KeycodeToKeysym = unsafe extern "C" fn(*mut c_void, c_uint, c_int) -> c_ulong;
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
type GetVisualInfo =
    unsafe extern "C" fn(*mut c_void, c_long, *mut VisualInfo, *mut c_int) -> *mut VisualInfo;
type Free = unsafe extern "C" fn(*mut c_void) -> c_int;
type CreateColormap =
    unsafe extern "C" fn(*mut c_void, c_ulong, *mut c_void, c_int) -> c_ulong;
type CreateWindowEx = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    c_int,
    c_int,
    c_uint,
    c_uint,
    c_uint,
    c_int,
    c_uint,
    *mut c_void,
    c_ulong,
    *mut c_void,
) -> c_ulong;
type RaiseWindow = unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int;
type GetInputFocus = unsafe extern "C" fn(*mut c_void, *mut c_ulong, *mut c_int) -> c_int;
type QueryTree = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    *mut c_ulong,
    *mut c_ulong,
    *mut *mut c_ulong,
    *mut c_uint,
) -> c_int;
type QueryPointerFn = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    *mut c_ulong,
    *mut c_ulong,
    *mut c_int,
    *mut c_int,
    *mut c_int,
    *mut c_int,
    *mut c_uint,
) -> c_int;
type GetWindowProperty = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    c_ulong,
    c_long,
    c_long,
    c_int,
    c_ulong,
    *mut c_ulong,
    *mut c_int,
    *mut c_ulong,
    *mut c_ulong,
    *mut *mut u8,
) -> c_int;
type ShapeCombineRectangles = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    c_int,
    c_int,
    c_int,
    *mut c_void,
    c_int,
    c_int,
    c_int,
) -> c_int;

/// `XVisualInfo`. Only the fields this module reads.
#[repr(C)]
pub struct VisualInfo {
    visual: *mut c_void,
    visualid: c_ulong,
    screen: c_int,
    depth: c_int,
    class: c_int,
    red_mask: c_ulong,
    green_mask: c_ulong,
    blue_mask: c_ulong,
    colormap_size: c_int,
    bits_per_rgb: c_int,
}

impl Default for VisualInfo {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

/// `libXext` shape extension: masks the window so it never receives input.
struct Shape {
    handle: *mut c_void,
    combine_rectangles: ShapeCombineRectangles,
}

impl Shape {
    fn load() -> Option<Self> {
        unsafe {
            let handle = dlopen(c"libXext.so.6".as_ptr(), RTLD_LAZY);
            if handle.is_null() {
                return None;
            }
            let address = dlsym(handle, c"XShapeCombineRectangles".as_ptr());
            if address.is_null() {
                dlclose(handle);
                return None;
            }
            Some(Self {
                handle,
                combine_rectangles: transmute_copy::<*mut c_void, ShapeCombineRectangles>(&address),
            })
        }
    }
}

// The dlopen handle and the resolved function pointer are plain addresses;
// Xlib itself is thread-safe for the calls made here, and the library stays
// loaded for the process lifetime.
unsafe impl Send for Shape {}
unsafe impl Sync for Shape {}

impl Drop for Shape {
    fn drop(&mut self) {
        unsafe {
            dlclose(self.handle);
        }
    }
}

/// The shape library is loaded once and kept for the process lifetime, so the
/// resolved function pointer stays valid for as long as the window exists.
fn shape_library() -> Option<&'static Shape> {
    static SHAPE: std::sync::OnceLock<Option<Shape>> = std::sync::OnceLock::new();
    SHAPE.get_or_init(Shape::load).as_ref()
}

/// Size of the X screen, used to project ESP boxes at the real resolution.
pub fn screen_size() -> Option<(usize, usize)> {
    let lib = Xlib::load()?;
    unsafe {
        let display = (lib.open_display)(std::ptr::null());
        if display.is_null() {
            return None;
        }
        let screen = (lib.default_screen)(display);
        let width = (lib.display_width)(display, screen);
        let height = (lib.display_height)(display, screen);
        (lib.close_display)(display);
        if width > 0 && height > 0 {
            Some((width as usize, height as usize))
        } else {
            None
        }
    }
}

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
    keycode_to_keysym: KeycodeToKeysym,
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
    get_visual_info: GetVisualInfo,
    free: Free,
    create_colormap: CreateColormap,
    create_window_ex: CreateWindowEx,
    raise_window: RaiseWindow,
    get_input_focus: GetInputFocus,
    query_tree: QueryTree,
    get_window_property: GetWindowProperty,
    query_pointer: QueryPointerFn,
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
                keycode_to_keysym: symbol!("XKeycodeToKeysym", KeycodeToKeysym),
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
                get_visual_info: symbol!("XGetVisualInfo", GetVisualInfo),
                free: symbol!("XFree", Free),
                create_colormap: symbol!("XCreateColormap", CreateColormap),
                create_window_ex: symbol!("XCreateWindow", CreateWindowEx),
                raise_window: symbol!("XRaiseWindow", RaiseWindow),
                get_input_focus: symbol!("XGetInputFocus", GetInputFocus),
                query_tree: symbol!("XQueryTree", QueryTree),
                get_window_property: symbol!("XGetWindowProperty", GetWindowProperty),
                query_pointer: symbol!("XQueryPointer", QueryPointerFn),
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

const CW_BACK_PIXEL: c_ulong = 1 << 1;
const CW_BORDER_PIXEL: c_ulong = 1 << 3;
const CW_OVERRIDE_REDIRECT: c_ulong = 1 << 9;
const CW_EVENT_MASK: c_ulong = 1 << 11;
const CW_COLORMAP: c_ulong = 1 << 13;
const INPUT_OUTPUT: c_uint = 1;
const TRUE_COLOR: c_int = 4;
const VISUAL_MASK_SCREEN_DEPTH_CLASS: c_long = (1 << 1) | (1 << 2) | (1 << 3);
const ALLOC_NONE: c_int = 0;
const SHAPE_BOUNDING: c_int = 0;
const SHAPE_INPUT: c_int = 2;
const SHAPE_SET: c_int = 0;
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
const PROP_MODE_APPEND: c_int = 1;
const ATOM: c_ulong = 4;
const XC_LEFT_PTR: c_uint = 68;

/// `XRectangle`, used by the shape extension.
#[repr(C)]
struct XRectangle {
    x: i16,
    y: i16,
    width: u16,
    height: u16,
}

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
    visual: *mut c_void,
    colormap: c_ulong,
    insert_keycode: u32,
    grabbed: bool,
    pointer_grabbed: bool,
    keyboard_grabbed: bool,
    /// Window the pointer is confined to while grabbed (0 = no confinement).
    /// Only used when the menu has no floating panels to reach.
    confine: c_ulong,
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
            let window_type_value =
                (lib.intern_atom)(display, c"_NET_WM_WINDOW_TYPE_POPUP_MENU".as_ptr(), 0);
            let state = (lib.intern_atom)(display, c"_NET_WM_STATE".as_ptr(), 0);
            let above = (lib.intern_atom)(display, c"_NET_WM_STATE_ABOVE".as_ptr(), 0);
            if window_type != 0 && window_type_value != 0 {
                let values = [window_type_value];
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
            for name in [c"_NET_WM_STATE_SKIP_TASKBAR", c"_NET_WM_STATE_SKIP_PAGER"] {
                let atom = (lib.intern_atom)(display, name.as_ptr(), 0);
                if state == 0 || atom == 0 {
                    continue;
                }
                let values = [atom];
                (lib.change_property)(
                    display,
                    window,
                    state,
                    ATOM,
                    32,
                    PROP_MODE_APPEND,
                    values.as_ptr() as *const u8,
                    1,
                );
            }

            let gc = (lib.create_gc)(display, window, 0, std::ptr::null_mut());
            let insert_keysym = (lib.string_to_keysym)(c"Insert".as_ptr());
            let insert_keycode = (lib.keysym_to_keycode)(display, insert_keysym) as u32;
            let cursor = (lib.create_font_cursor)(display, XC_LEFT_PTR);

            let window = Self {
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
                visual,
                colormap: 0,
                insert_keycode,
                grabbed: false,
                pointer_grabbed: false,
                keyboard_grabbed: false,
                confine: 0,
                x: initial_x,
                y: initial_y,
            };
            // The input region must stay the whole window even after
            // [`Self::clip_to`] shrinks the bounding shape. Otherwise the menu
            // would only eat the pointer inside its drawn rectangle and hand
            // the rest of the screen to the game.
            window.accept_input_everywhere();
            Some(window)
        }
    }

    /// Full-screen 32-bit ARGB window for the ESP/glow overlay.
    ///
    /// It is override-redirect, always on top and gets an **empty input
    /// shape**: every click and key press passes straight to the game. Without
    /// a 32-bit TrueColor visual (or without libXext for the input shape) the
    /// overlay is not created, because either one would hide the game or eat
    /// the player's input.
    pub fn open_overlay(width: usize, height: usize) -> Option<Self> {
        // Without the shape extension the window would not be click-through and
        // would eat the player's input, so no overlay is created at all.
        shape_library()?;
        let window = Self::open_argb(width, height)?;
        window.reject_input();
        window.set_visible(true);
        Some(window)
    }

    /// Full-screen ARGB window for the menu.
    ///
    /// The menu is drawn over a translucent backdrop, so the game stays visible
    /// behind it and the game's pixels show through where the backdrop is the
    /// top layer. Unlike [`Self::open_overlay`] the window keeps its input
    /// region: every pointer position on the screen belongs to it while the
    /// menu is open, which is what stops CS2 from being activated.
    pub fn open_menu(width: usize, height: usize) -> Option<Self> {
        let window = Self::open_argb(width, height)?;
        window.accept_input_everywhere();
        Some(window)
    }

    /// 32-bit TrueColor window with per-pixel alpha, invisible until mapped.
    ///
    /// It carries no input shape of its own: the overlay makes it click-through
    /// and the menu makes it take the whole window.
    fn open_argb(width: usize, height: usize) -> Option<Self> {
        let lib = Xlib::load()?;
        unsafe {
            let display = (lib.open_display)(std::ptr::null());
            if display.is_null() {
                return None;
            }
            let screen = (lib.default_screen)(display);
            let root = (lib.root_window)(display);

            let mut template = VisualInfo::default();
            template.screen = screen;
            template.depth = 32;
            template.class = TRUE_COLOR;
            let mut count: c_int = 0;
            let info = (lib.get_visual_info)(
                display,
                VISUAL_MASK_SCREEN_DEPTH_CLASS,
                &mut template,
                &mut count,
            );
            if info.is_null() || count == 0 {
                (lib.close_display)(display);
                return None;
            }
            let visual = (*info).visual;
            let masks = [
                (*info).red_mask as u32,
                (*info).green_mask as u32,
                (*info).blue_mask as u32,
            ];
            (lib.free)(info as *mut c_void);

            let colormap = (lib.create_colormap)(display, root, visual, ALLOC_NONE);
            if colormap == 0 {
                (lib.close_display)(display);
                return None;
            }

            let mut attributes = SetWindowAttributes::default();
            attributes.override_redirect = 1;
            attributes.colormap = colormap;
            attributes.background_pixel = 0;
            attributes.border_pixel = 0;
            let mask = CW_BACK_PIXEL | CW_BORDER_PIXEL | CW_COLORMAP | CW_OVERRIDE_REDIRECT;
            let window = (lib.create_window_ex)(
                display,
                root,
                0,
                0,
                width as c_uint,
                height as c_uint,
                0,
                32,
                INPUT_OUTPUT,
                visual,
                mask,
                &mut attributes as *mut _ as *mut c_void,
            );

            let window_type = (lib.intern_atom)(display, c"_NET_WM_WINDOW_TYPE".as_ptr(), 0);
            let overlay_type =
                (lib.intern_atom)(display, c"_NET_WM_WINDOW_TYPE_OVERLAY".as_ptr(), 0);
            if window_type != 0 && overlay_type != 0 {
                let values = [overlay_type];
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

            let gc = (lib.create_gc)(display, window, 0, std::ptr::null_mut());
            let cursor = (lib.create_font_cursor)(display, XC_LEFT_PTR);
            let insert_keysym = (lib.string_to_keysym)(c"Insert".as_ptr());
            let insert_keycode = (lib.keysym_to_keycode)(display, insert_keysym) as u32;
            (lib.flush)(display);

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
                depth: 32,
                visual,
                colormap,
                insert_keycode,
                grabbed: false,
                pointer_grabbed: false,
                keyboard_grabbed: false,
                confine: 0,
                x: 0,
                y: 0,
            })
        }
    }

    /// Small override-redirect window for a floating settings panel.
    ///
    /// Unlike [`Self::open_overlay`] it uses the default visual (the panel is
    /// opaque) and keeps the whole window as its input region. That region is
    /// what makes a panel usable: while the pointer is over it the X server
    /// delivers motion and clicks to this process instead of letting them fall
    /// through to CS2's window, which is what used to give the game the focus
    /// as soon as the player aimed at a slider (a focus-follows-mouse window
    /// manager activates the game on the `EnterNotify` the pointer generated
    /// underneath the click-through panel). Keyboard focus stays with the menu
    /// window; the menu thread polls the panel's own event queue and handles
    /// those events in menu coordinates.
    pub fn open_panel(width: usize, height: usize) -> Option<Self> {
        Self::open(width, height)
    }

    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    /// Empties the input region: the pointer passes through the window.
    pub fn reject_input(&self) {
        let Some(shape) = shape_library() else {
            return;
        };
        unsafe {
            (shape.combine_rectangles)(
                self.display,
                self.window,
                SHAPE_INPUT,
                0,
                0,
                std::ptr::null_mut(),
                0,
                SHAPE_SET,
                0,
            );
            (self.lib.flush)(self.display);
        }
    }

    /// Byte offset of the alpha channel inside one pixel of this window.
    pub fn alpha_offset(&self) -> usize {
        let used = self.masks[0] | self.masks[1] | self.masks[2];
        let unused = !used;
        if unused == 0 {
            3
        } else {
            unused.trailing_zeros() as usize / 8
        }
    }

    /// Makes the whole window receive pointer input, independently of its
    /// bounding shape.
    ///
    /// A window's input region follows the bounding shape unless an input shape
    /// is set, and [`Self::clip_to`] shrinks the bounding shape to the menu
    /// rectangle. Setting the input shape to the full window keeps the pointer
    /// on the menu's window everywhere over it, so the game window underneath
    /// never gets an `EnterNotify` and cannot be activated while the menu is
    /// open.
    pub fn accept_input_everywhere(&self) {
        let Some(shape) = shape_library() else {
            return;
        };
        let mut rectangle = XRectangle {
            x: 0,
            y: 0,
            width: self.width.min(u16::MAX as usize) as u16,
            height: self.height.min(u16::MAX as usize) as u16,
        };
        unsafe {
            (shape.combine_rectangles)(
                self.display,
                self.window,
                SHAPE_INPUT,
                0,
                0,
                &mut rectangle as *mut _ as *mut c_void,
                1,
                SHAPE_SET,
                0,
            );
            (self.lib.flush)(self.display);
        }
    }

    /// Clips the window to a rounded rectangle, so the corners are really
    /// transparent instead of paint over the game.
    pub fn round_corners(&self, radius: i32) {
        self.clip_to(0, 0, self.width, self.height, radius);
    }

    /// Clips **drawing** (the bounding shape) to a rounded rectangle at
    /// `(left, top)`. The input shape is not touched, so the window can be much
    /// larger than the part it draws.
    ///
    /// The menu relies on exactly that: its window is screen-sized and eats
    /// every pointer event ([`Self::accept_input_everywhere`]), while the
    /// bounding shape clips it to the menu rectangle. Without the separate
    /// input region the area around the menu belonged to CS2's window, and a
    /// focus-follows-mouse window manager activated the game as soon as the
    /// crosshair left the menu.
    pub fn clip_to(&self, left: i32, top: i32, width: usize, height: usize, radius: i32) {
        let Some(shape) = shape_library() else {
            return;
        };
        let width = width as i32;
        let height = height as i32;
        if width <= 0 || height <= 0 {
            return;
        }
        let radius = radius.clamp(0, (width.min(height) / 2).max(0));
        let mut rectangles: Vec<XRectangle> = Vec::with_capacity(radius as usize * 2 + 1);
        for row in 0..radius {
            let dy = (radius - row) as f32;
            let inside = ((radius * radius) as f32 - dy * dy).max(0.0).sqrt();
            let inset = (radius as f32 - inside).ceil() as i32;
            let row_width = (width - inset * 2).max(1) as u16;
            rectangles.push(XRectangle {
                x: (left + inset) as i16,
                y: (top + row) as i16,
                width: row_width,
                height: 1,
            });
            rectangles.push(XRectangle {
                x: (left + inset) as i16,
                y: (top + height - 1 - row) as i16,
                width: row_width,
                height: 1,
            });
        }
        if height - radius * 2 > 0 {
            rectangles.push(XRectangle {
                x: left as i16,
                y: (top + radius) as i16,
                width: width as u16,
                height: (height - radius * 2) as u16,
            });
        }
        unsafe {
            (shape.combine_rectangles)(
                self.display,
                self.window,
                SHAPE_BOUNDING,
                0,
                0,
                rectangles.as_mut_ptr() as *mut c_void,
                rectangles.len() as c_int,
                SHAPE_SET,
                0,
            );
            (self.lib.flush)(self.display);
        }
    }

    /// True when the window that the window manager (or, without one, the
    /// input focus) considers active belongs to this process, i.e. the game.
    /// `None` means the information is unavailable.
    pub fn process_focused(&self) -> Option<bool> {
        let own_pid = std::process::id();
        let pid_atom = unsafe { (self.lib.intern_atom)(self.display, c"_NET_WM_PID".as_ptr(), 0) };
        let active_atom =
            unsafe { (self.lib.intern_atom)(self.display, c"_NET_ACTIVE_WINDOW".as_ptr(), 0) };

        if active_atom != 0 {
            if let Some(active) = self.property_u32(self.root, active_atom) {
                let active = active as c_ulong;
                if active == self.window {
                    return Some(true);
                }
                if active != 0 {
                    return self.window_process(active, pid_atom, own_pid);
                }
            }
        }

        unsafe {
            let mut focus: c_ulong = 0;
            let mut revert: c_int = 0;
            (self.lib.get_input_focus)(self.display, &mut focus, &mut revert);
            // 0 is `None`, 1 is `PointerRoot`.
            if focus <= 1 {
                return None;
            }
            if focus == self.window {
                return Some(true);
            }
            self.window_process(focus, pid_atom, own_pid)
        }
    }

    /// Walks `window` and its parents looking for `_NET_WM_PID`.
    fn window_process(&self, window: c_ulong, pid_atom: c_ulong, own_pid: u32) -> Option<bool> {
        if pid_atom == 0 {
            return None;
        }
        let mut current = window;
        for _ in 0..8 {
            if let Some(pid) = self.property_u32(current, pid_atom) {
                return Some(pid == own_pid);
            }
            match self.parent_of(current) {
                Some((root, parent)) if parent != 0 && parent != root => current = parent,
                _ => break,
            }
        }
        None
    }

    fn parent_of(&self, window: c_ulong) -> Option<(c_ulong, c_ulong)> {
        unsafe {
            let mut root: c_ulong = 0;
            let mut parent: c_ulong = 0;
            let mut children: *mut c_ulong = std::ptr::null_mut();
            let mut count: c_uint = 0;
            let status = (self.lib.query_tree)(
                self.display,
                window,
                &mut root,
                &mut parent,
                &mut children,
                &mut count,
            );
            if !children.is_null() {
                (self.lib.free)(children as *mut c_void);
            }
            (status != 0).then_some((root, parent))
        }
    }

    /// First 32-bit item of a window property.
    fn property_u32(&self, window: c_ulong, atom: c_ulong) -> Option<u32> {
        unsafe {
            let mut actual_type: c_ulong = 0;
            let mut actual_format: c_int = 0;
            let mut items: c_ulong = 0;
            let mut bytes_after: c_ulong = 0;
            let mut data: *mut u8 = std::ptr::null_mut();
            let status = (self.lib.get_window_property)(
                self.display,
                window,
                atom,
                0,
                1,
                0,
                0,
                &mut actual_type,
                &mut actual_format,
                &mut items,
                &mut bytes_after,
                &mut data,
            );
            if status != 0 || data.is_null() {
                return None;
            }
            let value = (actual_format == 32 && items > 0).then(|| *(data as *const c_ulong) as u32);
            (self.lib.free)(data as *mut c_void);
            value
        }
    }

    pub fn raise(&self) {
        unsafe {
            (self.lib.raise_window)(self.display, self.window);
            (self.lib.flush)(self.display);
        }
    }

    pub fn insert_keycode(&self) -> u32 {
        self.insert_keycode
    }

    /// True while the menu owns the pointer and keyboard grabs.
    pub fn grabbed(&self) -> bool {
        self.grabbed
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

    /// Starts owning the input. With `confine` the pointer stays inside the
    /// menu window (used when there are no floating panels to reach).
    ///
    /// The grab is best-effort: CS2 keeps its own pointer grab for mouse-look
    /// while it has the focus, so this can be refused until the focus is ours.
    /// It is retried by [`Self::maintain_input`]; the menu does not depend on
    /// it, because the pointer is also pulled back into the menu.
    pub fn grab_input(&mut self, confine: bool) {
        if self.grabbed {
            return;
        }
        unsafe {
            (self.lib.map_window)(self.display, self.window);
            (self.lib.flush)(self.display);
        }
        self.confine = if confine { self.window } else { 0 };
        self.pointer_grabbed = self.grab_pointer_now() == 0;
        self.keyboard_grabbed = unsafe {
            (self.lib.grab_keyboard)(
                self.display,
                self.window,
                0,
                GRAB_MODE_ASYNC,
                GRAB_MODE_ASYNC,
                CURRENT_TIME,
            ) == 0
        };
        if !self.pointer_grabbed {
            crate::logging::warn(
                "menu: another client holds the pointer grab; retrying while open",
            );
        }
        unsafe {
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

    fn grab_pointer_now(&self) -> c_int {
        unsafe {
            (self.lib.grab_pointer)(
                self.display,
                self.window,
                0,
                (1 << 2) | (1 << 3) | (1 << 6),
                GRAB_MODE_ASYNC,
                GRAB_MODE_ASYNC,
                self.confine,
                self.cursor,
                CURRENT_TIME,
            )
        }
    }

    /// Root coordinates of the pointer, or `None` when X cannot report it.
    pub fn pointer(&self) -> Option<(i32, i32)> {
        unsafe {
            let (mut root, mut child) = (0 as c_ulong, 0 as c_ulong);
            let (mut root_x, mut root_y) = (0, 0);
            let (mut window_x, mut window_y) = (0, 0);
            let mut mask = 0 as c_uint;
            let status = (self.lib.query_pointer)(
                self.display,
                self.window,
                &mut root,
                &mut child,
                &mut root_x,
                &mut root_y,
                &mut window_x,
                &mut window_y,
                &mut mask,
            );
            (status != 0).then_some((root_x, root_y))
        }
    }

    /// Moves the pointer to root coordinates `(x, y)`.
    pub fn warp(&self, x: i32, y: i32) {
        unsafe {
            (self.lib.warp_pointer)(
                self.display,
                0,
                self.window,
                0,
                0,
                0,
                0,
                x,
                y,
            );
            (self.lib.flush)(self.display);
        }
    }

    /// Keeps the menu in control while it is open.
    ///
    /// The game keeps running its own input handling (SDL re-centres the
    /// pointer and raw input bypasses X grabs), so the pointer or keyboard
    /// grabs can be dropped or the focus stolen while the player moves the
    /// crosshair. This re-asserts focus and re-acquires whichever grab was
    /// lost. Called on every tick while the menu is open.
    pub fn maintain_input(&mut self, confine: bool) {
        if !self.grabbed {
            return;
        }
        let wanted = if confine { self.window } else { 0 };
        if wanted != self.confine {
            self.confine = wanted;
            self.pointer_grabbed = false;
            unsafe {
                (self.lib.ungrab_pointer)(self.display, CURRENT_TIME);
            }
        }
        unsafe {
            let mut focus: c_ulong = 0;
            let mut revert: c_int = 0;
            (self.lib.get_input_focus)(self.display, &mut focus, &mut revert);
            if focus != self.window {
                (self.lib.set_input_focus)(
                    self.display,
                    self.window,
                    REVERT_TO_PARENT,
                    CURRENT_TIME,
                );
                // A window that lost the focus can end up below the game.
                (self.lib.raise_window)(self.display, self.window);
            }
            if !self.pointer_grabbed {
                self.pointer_grabbed = self.grab_pointer_now() == 0;
            }
            if !self.keyboard_grabbed {
                self.keyboard_grabbed = (self.lib.grab_keyboard)(
                    self.display,
                    self.window,
                    0,
                    GRAB_MODE_ASYNC,
                    GRAB_MODE_ASYNC,
                    CURRENT_TIME,
                ) == 0;
            }
            (self.lib.flush)(self.display);
        }
    }

    /// Focuses the game's own window, so CS2 gets its mouse-look back after the
    /// menu closes.
    pub fn focus_game_window(&self) {
        let Some(window) = self.game_window() else {
            return;
        };
        unsafe {
            (self.lib.set_input_focus)(self.display, window, REVERT_TO_PARENT, CURRENT_TIME);
            (self.lib.flush)(self.display);
        }
    }

    /// Top-level window of this process other than the menu itself.
    fn game_window(&self) -> Option<c_ulong> {
        let pid_atom =
            unsafe { (self.lib.intern_atom)(self.display, c"_NET_WM_PID".as_ptr(), 0) };
        if pid_atom == 0 {
            return None;
        }
        let own_pid = std::process::id();
        for child in self.child_windows(self.root) {
            if child == self.window {
                continue;
            }
            if self.property_u32(child, pid_atom) == Some(own_pid) {
                return Some(child);
            }
            // The window manager reparents clients into a frame that has no
            // `_NET_WM_PID`, so the client itself is one level down.
            for nested in self.child_windows(child) {
                if nested != self.window && self.property_u32(nested, pid_atom) == Some(own_pid) {
                    return Some(nested);
                }
            }
        }
        None
    }

    fn child_windows(&self, window: c_ulong) -> Vec<c_ulong> {
        unsafe {
            let mut root: c_ulong = 0;
            let mut parent: c_ulong = 0;
            let mut children: *mut c_ulong = std::ptr::null_mut();
            let mut count: c_uint = 0;
            let status = (self.lib.query_tree)(
                self.display,
                window,
                &mut root,
                &mut parent,
                &mut children,
                &mut count,
            );
            if status == 0 || children.is_null() {
                return Vec::new();
            }
            let values = std::slice::from_raw_parts(children, count as usize).to_vec();
            (self.lib.free)(children as *mut c_void);
            values
        }
    }

    /// Gives the window the keyboard focus.
    pub fn focus(&self) {
        unsafe {
            (self.lib.set_input_focus)(self.display, self.window, REVERT_TO_PARENT, CURRENT_TIME);
            (self.lib.flush)(self.display);
        }
    }

    /// `(pointer, keyboard)` grab state, for the menu's startup log.
    pub fn grabs(&self) -> (bool, bool) {
        (self.pointer_grabbed, self.keyboard_grabbed)
    }

    pub fn keycode_to_keysym(&self, keycode: u32) -> u64 {
        unsafe { (self.lib.keycode_to_keysym)(self.display, keycode, 0) as u64 }
    }

    /// Shows or hides the window without destroying it (used for panels and
    /// for the menu losing focus).
    pub fn set_visible(&self, visible: bool) {
        unsafe {
            if visible {
                (self.lib.map_window)(self.display, self.window);
                (self.lib.raise_window)(self.display, self.window);
            } else {
                (self.lib.unmap_window)(self.display, self.window);
            }
            (self.lib.flush)(self.display);
        }
    }

    /// Ungrabs the pointer and keyboard (and optionally focuses the game) but
    /// leaves the window mapped, so a fade-out can still be painted.
    pub fn release_grabs(&mut self, restore_game_focus: bool) {
        if !self.grabbed {
            return;
        }
        unsafe {
            (self.lib.ungrab_keyboard)(self.display, CURRENT_TIME);
            (self.lib.ungrab_pointer)(self.display, CURRENT_TIME);
            (self.lib.flush)(self.display);
        }
        self.pointer_grabbed = false;
        self.keyboard_grabbed = false;
        if restore_game_focus {
            self.focus_game_window();
        }
    }

    /// Releases the input and hides the window. With `restore_game_focus` the
    /// game window is focused again, so mouse-look resumes without a click.
    pub fn release_input(&mut self, restore_game_focus: bool) {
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
        self.pointer_grabbed = false;
        self.keyboard_grabbed = false;
        self.confine = 0;
        if restore_game_focus {
            self.focus_game_window();
        }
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
        self.present_region(pixels, 0, 0, self.width, self.height);
    }

    /// Shows a `width` x `height` region of the buffer at its own position.
    ///
    /// The menu window is screen-sized while only the menu rectangle is drawn,
    /// so only that region needs to be sent to the server every frame; the rest
    /// is clipped by the bounding shape.
    pub fn present_region(
        &mut self,
        pixels: &mut [u8],
        x: usize,
        y: usize,
        width: usize,
        height: usize,
    ) {
        if pixels.len() != self.width * self.height * 4 {
            return;
        }
        let x = x.min(self.width);
        let y = y.min(self.height);
        let width = width.min(self.width - x);
        let height = height.min(self.height - y);
        if width == 0 || height == 0 {
            return;
        }
        unsafe {
            if self.image.is_null() {
                self.image = (self.lib.create_image)(
                    self.display,
                    self.visual,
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
                x as c_int,
                y as c_int,
                x as c_int,
                y as c_int,
                width as c_uint,
                height as c_uint,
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
