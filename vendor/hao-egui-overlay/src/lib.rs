//! Engine-agnostic egui overlay via OpenGL/Vulkan swapchain hooks.
//!
//! Both backends are hooked at init; whichever the game activates first is
//! used. The draw callback runs on the render thread each frame.
//!
//! ```no_run
//! hao_egui_overlay::on_frame(|ctx| {
//!     egui::Window::new("My Overlay").show(ctx, |ui| {
//!         ui.label("Hello from the overlay!");
//!     });
//! });
//! hao_egui_overlay::init();
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]

pub use egui;

#[cfg(feature = "opengl")]
pub mod gl_backend;
#[cfg(feature = "hooking")]
mod hook;
pub mod input;
#[cfg(feature = "vulkan")]
pub mod vk_backend;

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

static UI_SCALE: AtomicU32 = AtomicU32::new(0);
static BACKDROP_ENABLED: AtomicBool = AtomicBool::new(false);
static BACKDROP_READY: AtomicBool = AtomicBool::new(false);

/// Texture ID of the blurred game scene sampled behind the menu.
pub fn backdrop_texture_id() -> egui::TextureId {
    egui::TextureId::User(1)
}

/// Enable or disable capturing the swapchain into the backdrop texture.
pub fn set_backdrop_enabled(enabled: bool) {
    if BACKDROP_ENABLED.swap(enabled, Ordering::Relaxed) != enabled {
        tracing::info!(enabled, "hao-egui-overlay: backdrop capture toggled");
    }
}

/// Whether the backdrop capture is currently enabled.
pub fn backdrop_enabled() -> bool {
    BACKDROP_ENABLED.load(Ordering::Relaxed)
}

/// Whether the backdrop texture contains a valid captured frame.
pub fn backdrop_ready() -> bool {
    BACKDROP_READY.load(Ordering::Relaxed)
}

/// Mark the backdrop texture as valid or invalid.
pub fn set_backdrop_ready(ready: bool) {
    BACKDROP_READY.store(ready, Ordering::Relaxed);
}

/// Scale the overlay UI. Values below 1.0 shrink it; above 1.0 enlarge it.
/// Pass 0.0 to reset to the default (1.0).
pub fn set_scale(scale: f32) {
    if scale <= 0.0 {
        UI_SCALE.store(0, Ordering::Relaxed);
    } else {
        UI_SCALE.store(scale.to_bits(), Ordering::Relaxed);
    }
}

/// The current overlay scale set by [`set_scale`]; 1.0 when unset.
pub fn ui_scale() -> f32 {
    let bits = UI_SCALE.load(Ordering::Relaxed);
    if bits == 0 {
        1.0
    } else {
        f32::from_bits(bits)
    }
}

type DrawFn = dyn Fn(&egui::Context) + Send + Sync + 'static;

struct Bridge {
    draw: Arc<DrawFn>,
    visible: AtomicBool,
}

static BRIDGE: Mutex<Option<Bridge>> = Mutex::new(None);

/// Register a draw callback that runs on the render thread each frame.
pub fn on_frame(draw: impl Fn(&egui::Context) + Send + Sync + 'static) {
    *BRIDGE.lock().unwrap() = Some(Bridge {
        draw: Arc::new(draw),
        visible: AtomicBool::new(true),
    });
}

/// Show or hide the overlay. While hidden, the [`on_frame`] callback is not
/// run. Does nothing before a callback is registered.
pub fn set_visible(visible: bool) {
    if let Some(b) = BRIDGE.lock().unwrap().as_ref() {
        b.visible.store(visible, Ordering::Relaxed);
    }
}

/// Whether the overlay is drawing: a callback is registered and it hasn't been
/// hidden with [`set_visible`].
pub fn is_visible() -> bool {
    BRIDGE
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|b| b.visible.load(Ordering::Relaxed))
}

/// Whether the game currently owns a live Vulkan swapchain.
///
/// `None` when the attach-time path is not active, so callers must not treat it
/// as a shutdown. `Some(false)` after a swapchain was seen means the game
/// destroyed its last swapchain and stopped presenting.
#[cfg(all(feature = "vulkan", feature = "hooking"))]
pub fn swapchain_alive() -> Option<bool> {
    vk_backend::attach_swapchain_state()
}

/// Whether the game currently owns a live Vulkan swapchain (`None` when that
/// cannot be determined).
#[cfg(not(all(feature = "vulkan", feature = "hooking")))]
pub fn swapchain_alive() -> Option<bool> {
    None
}

/// Install OpenGL and Vulkan hooks. The first renderer the game activates wins.
pub fn init() {
    tracing::info!("hao-egui-overlay: installing hooks");
    // Attach-time injection: the game may already have Vulkan loaded and its
    // entry points resolved, so dlsym interception (below) would never fire.
    // Inline-hook the live swapchain/present functions instead, and skip the
    // load-time hooks entirely when that succeeds.
    #[cfg(all(feature = "vulkan", feature = "hooking"))]
    if vk_backend::attach::try_init() {
        return;
    }
    #[cfg(feature = "hooking")]
    hook::install();
    #[cfg(feature = "opengl")]
    gl_backend::install();
    #[cfg(feature = "vulkan")]
    vk_backend::install();
}

/// Remove the renderer hooks so the host can unload this library.
///
/// Only the attach-time Vulkan path is safe to unload: the load-time `dlsym`
/// path returns detour pointers to the game, which would dangle. Returns
/// `false` in that case, and the caller must keep the library mapped.
pub fn uninstall() -> bool {
    #[cfg(all(feature = "vulkan", feature = "hooking"))]
    {
        if hook::installed() {
            tracing::warn!("hao-egui-overlay: dlsym path in use; refusing to unload");
            return false;
        }
        if vk_backend::attach::is_active() {
            // Drop the draw callback first so no frame can run while the
            // hooks are being restored.
            *BRIDGE.lock().unwrap() = None;
            input::uninstall();
            vk_backend::attach::uninstall();
            return true;
        }
    }
    tracing::warn!("hao-egui-overlay: no removable hook path; refusing to unload");
    false
}

/// Number of renderer detours currently executing.
pub fn detours_in_flight() -> usize {
    #[cfg(all(feature = "vulkan", feature = "hooking"))]
    {
        vk_backend::attach::in_flight()
    }
    #[cfg(not(all(feature = "vulkan", feature = "hooking")))]
    {
        0
    }
}

pub(crate) fn get_draw() -> Option<Arc<DrawFn>> {
    let guard = BRIDGE.lock().unwrap();
    let bridge = guard.as_ref()?;
    if !bridge.visible.load(Ordering::Relaxed) {
        return None;
    }
    Some(Arc::clone(&bridge.draw))
}
