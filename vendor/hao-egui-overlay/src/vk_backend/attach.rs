//! Attach-time Vulkan overlay.
//!
//! When the stub is injected into an already-running game (not `LD_PRELOAD`),
//! the game has already resolved its Vulkan entry points, so the parent
//! module's `dlsym` interception never fires. Instead we inline-hook the live
//! `vkCreateSwapchainKHR` / `vkDestroySwapchainKHR` / `vkQueuePresentKHR`.
//!
//! `vkCreateInstance`/`vkCreateDevice` already ran (and nothing per-frame
//! carries the `VkInstance`/`VkPhysicalDevice`), so we recover them — needed for
//! memory-type selection when allocating egui's buffers — by creating our own
//! throwaway instance and enumerating the GPU. Memory-type indices are a GPU
//! property, so they are valid for the game's device. The game's `VkDevice` is
//! captured from the swapchain hook and the queue derived from it. The first
//! present returns `VK_ERROR_OUT_OF_DATE_KHR` to force the game to recreate its
//! swapchain so the swapchain hook fires.

use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

use ash::vk;
use ash::vk::Handle;

use super::{DeviceState, VkOverlay, DEVICE_MAP, STATE};

// The relocated original of each hooked function, captured at install time via
// `Hook::original_function`. We store these rather than calling the thread-local
// `hooking::original_function_ptr()` inside the detour: that accessor reads the
// trampoline's r10/r11 and must run before anything else touches those
// registers, which a Rust detour (logging, prologue) cannot guarantee.
static REAL_PRESENT: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static REAL_CREATE_SWAPCHAIN: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static REAL_DESTROY_SWAPCHAIN: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static REAL_ACQUIRE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// Set once the attach-time inline hooks are live. Only this path can be
/// removed again: the load-time `dlsym` path hands out detour pointers that
/// the game may keep, so it must never be unloaded.
static ATTACH_ACTIVE: AtomicBool = AtomicBool::new(false);
/// Number of detours currently executing. The unload path waits for this to
/// hit zero before restoring the patched bytes.
static INFLIGHT: AtomicUsize = AtomicUsize::new(0);

/// Owned hook handles, kept so [`uninstall`] can restore the original bytes.
/// The `hooking` arena is leaked (the trampolines stay mapped) but the
/// functions themselves are no longer patched.
struct HookSlot(hooking::Hook<'static>);
// The hook data is immutable after creation; the arena is process-global.
unsafe impl Send for HookSlot {}
static HOOKS: Mutex<Vec<HookSlot>> = Mutex::new(Vec::new());

pub(crate) fn is_active() -> bool {
    ATTACH_ACTIVE.load(Ordering::Acquire)
}

pub(crate) fn in_flight() -> usize {
    INFLIGHT.load(Ordering::Acquire)
}

/// Restore the patched Vulkan functions. Safe to call from the render thread
/// while no detour is running (the caller waits for [`in_flight`]).
pub(crate) fn uninstall() {
    ATTACH_ACTIVE.store(false, Ordering::Release);
    let mut hooks = HOOKS.lock().unwrap();
    for mut slot in hooks.drain(..) {
        // SAFETY: the target functions were patched by this hook and nothing
        // else patched them in between; the game is still running.
        unsafe {
            let _ = slot.0.remove_hook();
        }
    }
}

struct InFlight;

impl InFlight {
    fn new() -> Self {
        INFLIGHT.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        INFLIGHT.fetch_sub(1, Ordering::AcqRel);
    }
}

/// The swapchain currently backing [`STATE`]. The game may create the new
/// swapchain before destroying the old one; without this check the destroy hook
/// would tear down the freshly-created overlay.
static CURRENT_SWAPCHAIN: AtomicU64 = AtomicU64::new(0);
/// Set once the first swapchain was seen. Until then [`swapchain_state`] reports
/// "unknown" instead of "gone" (the game simply has not created one yet).
static SWAPCHAIN_SEEN: AtomicBool = AtomicBool::new(false);
static LOGGED_PRESENT: AtomicBool = AtomicBool::new(false);
static LOGGED_NULL_PRESENT: AtomicBool = AtomicBool::new(false);

/// Whether the game currently owns a live swapchain.
///
/// `None` means the attach path never saw a swapchain (or is not active), so
/// callers must not interpret it as "the game stopped presenting". `Some(false)`
/// after a swapchain was seen is the shutdown signal: the engine destroyed its
/// last swapchain and has not created a new one.
pub(super) fn swapchain_state() -> Option<bool> {
    SWAPCHAIN_SEEN
        .load(Ordering::Acquire)
        .then(|| CURRENT_SWAPCHAIN.load(Ordering::Acquire) != 0)
}

/// Overlays detached by `vkDestroySwapchainKHR`. They are destroyed on the
/// next swapchain creation instead of inside the destroy hook: on Alt+F4 the
/// game destroys its device immediately afterwards, and waiting for GPU fences
/// there can leave the process stuck in an uninterruptible driver call.
static PENDING_DESTROY: Mutex<Option<VkOverlay>> = Mutex::new(None);

/// Our throwaway instance + the enumerated GPU, held until the swapchain hook
/// moves the instance into the captured [`DeviceState`]. The `*_addr` fields are
/// the live ICD/layer addresses of the hooked functions (resolved via a probe
/// device in [`setup_own`]), shared process-wide with the game's device.
struct OwnVk {
    instance: ash::Instance,
    physical_device: vk::PhysicalDevice,
    queue_family: u32,
    present_addr: *mut u8,
    create_swapchain_addr: *mut u8,
    destroy_swapchain_addr: *mut u8,
    acquire_addr: *mut u8,
}
unsafe impl Send for OwnVk {}

static OWN: Mutex<Option<OwnVk>> = Mutex::new(None);

/// If Vulkan is already loaded, set up attach-time inline hooks and return
/// `true`; otherwise return `false` so the caller falls back to load-time
/// `dlsym` interception.
pub(crate) fn try_init() -> bool {
    if !vulkan_loaded() {
        return false;
    }
    let own = match setup_own() {
        Ok(own) => own,
        Err(e) => {
            tracing::error!("hao-egui-overlay: vk attach setup failed: {e}");
            return false;
        }
    };
    // Publish the Vulkan state BEFORE the detours go live. The render thread
    // may call vkAcquireNextImageKHR / vkCreateSwapchainKHR the instant the
    // hook is applied, and ensure_device_state() needs OWN to be populated;
    // installing first panicked with "own vk set in try_init" (panic = abort,
    // which killed CS2 and left a multi-GB core dump behind).
    *OWN.lock().unwrap() = Some(own);
    {
        let guard = OWN.lock().unwrap();
        if let Some(own) = guard.as_ref() {
            install_hooks(own);
        }
    }
    ATTACH_ACTIVE.store(true, Ordering::Release);
    tracing::info!("hao-egui-overlay: Vulkan already loaded — inline attach hooks installed");
    true
}

fn vulkan_loaded() -> bool {
    for name in [c"libvulkan.so.1", c"libvulkan.so"] {
        let handle = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOLOAD | libc::RTLD_NOW) };
        if !handle.is_null() {
            return true;
        }
    }
    false
}

fn setup_own() -> Result<OwnVk, String> {
    let entry = unsafe { ash::Entry::load() }.map_err(|e| format!("load libvulkan: {e}"))?;
    let app = vk::ApplicationInfo::default().api_version(vk::make_api_version(0, 1, 1, 0));
    // VK_KHR_surface is required at instance level before a device may enable
    // VK_KHR_swapchain (which we need so vkGetDeviceProcAddr yields the WSI
    // functions below).
    let inst_exts = [ash::khr::surface::NAME.as_ptr()];
    let ci = vk::InstanceCreateInfo::default()
        .application_info(&app)
        .enabled_extension_names(&inst_exts);
    let instance =
        unsafe { entry.create_instance(&ci, None) }.map_err(|e| format!("create_instance: {e}"))?;
    // The game keeps libvulkan mapped; keep our loader handle too (never
    // dlclose) so the instance's function pointers stay valid.
    std::mem::forget(entry);

    let devices = unsafe { instance.enumerate_physical_devices() }
        .map_err(|e| format!("enumerate_physical_devices: {e}"))?;
    // Prefer a discrete GPU, else the first device. Single-GPU systems are
    // unambiguous; multi-GPU would need to match the game's chosen device.
    let physical_device = devices
        .iter()
        .copied()
        .find(|&pd| {
            unsafe { instance.get_physical_device_properties(pd) }.device_type
                == vk::PhysicalDeviceType::DISCRETE_GPU
        })
        .or_else(|| devices.first().copied())
        .ok_or("no Vulkan physical device")?;

    let qprops = unsafe { instance.get_physical_device_queue_family_properties(physical_device) };
    let queue_family = qprops
        .iter()
        .position(|p| p.queue_flags.contains(vk::QueueFlags::GRAPHICS))
        .unwrap_or(0) as u32;

    // A throwaway logical device purely so vkGetDeviceProcAddr yields the live
    // (ICD/layer) addresses of the WSI functions — which are NOT exported
    // symbols, so a name lookup can't find them. The addresses are shared
    // process-wide, so hooking them catches the game's device's calls too.
    let priorities = [1.0f32];
    let queue_ci = [vk::DeviceQueueCreateInfo::default()
        .queue_family_index(queue_family)
        .queue_priorities(&priorities)];
    let dev_exts = [ash::khr::swapchain::NAME.as_ptr()];
    let device_ci = vk::DeviceCreateInfo::default()
        .queue_create_infos(&queue_ci)
        .enabled_extension_names(&dev_exts);
    let probe = unsafe { instance.create_device(physical_device, &device_ci, None) }
        .map_err(|e| format!("create_device (probe): {e}"))?;

    let get_dev_proc = instance.fp_v1_0().get_device_proc_addr;
    let resolve = |name: &CStr| -> Result<*mut u8, String> {
        match unsafe { get_dev_proc(probe.handle(), name.as_ptr()) } {
            Some(f) => Ok(f as usize as *mut u8),
            None => Err(format!("vkGetDeviceProcAddr null for {name:?}")),
        }
    };
    let present_addr = resolve(c"vkQueuePresentKHR")?;
    let create_swapchain_addr = resolve(c"vkCreateSwapchainKHR")?;
    let destroy_swapchain_addr = resolve(c"vkDestroySwapchainKHR")?;
    let acquire_addr = resolve(c"vkAcquireNextImageKHR")?;
    // `probe` falls out of scope here but is intentionally never destroyed
    // (ash::Device has no Drop): the resolved code addresses stay valid.

    Ok(OwnVk {
        instance,
        physical_device,
        queue_family,
        present_addr,
        create_swapchain_addr,
        destroy_swapchain_addr,
        acquire_addr,
    })
}

fn install_hooks(own: &OwnVk) {
    unsafe {
        if let Some(orig) = hook(
            "vkCreateSwapchainKHR",
            own.create_swapchain_addr,
            attach_create_swapchain as *mut u8,
        ) {
            REAL_CREATE_SWAPCHAIN.store(orig, Ordering::Release);
        }
        if let Some(orig) = hook(
            "vkDestroySwapchainKHR",
            own.destroy_swapchain_addr,
            attach_destroy_swapchain as *mut u8,
        ) {
            REAL_DESTROY_SWAPCHAIN.store(orig, Ordering::Release);
        }
        if let Some(orig) = hook(
            "vkQueuePresentKHR",
            own.present_addr,
            attach_present as *mut u8,
        ) {
            REAL_PRESENT.store(orig, Ordering::Release);
        }
        if let Some(orig) = hook(
            "vkAcquireNextImageKHR",
            own.acquire_addr,
            attach_acquire as *mut u8,
        ) {
            REAL_ACQUIRE.store(orig, Ordering::Release);
        }
    }
}

/// Apply an inline hook and return its relocated original (to call through).
unsafe fn hook(label: &str, addr: *mut u8, detour: *mut u8) -> Option<*mut c_void> {
    match hooking::Hook::create(addr, detour) {
        Ok(mut h) => {
            if let Err(e) = h.apply_hook() {
                tracing::error!("hao-egui-overlay: applying {label} hook failed: {e:?}");
                return None;
            }
            let original = h.original_function().as_ptr();
            // Keep the hook handle (and its trampoline) alive so `uninstall`
            // can restore the target bytes.
            HOOKS.lock().unwrap().push(HookSlot(h));
            Some(original)
        }
        Err(e) => {
            tracing::error!("hao-egui-overlay: hooking {label} failed: {e:?}");
            None
        }
    }
}

/// Capture the game's `VkDevice` into [`DEVICE_MAP`] on the first swapchain
/// creation, paired with our enumerated physical device.
unsafe fn ensure_device_state(game_device: vk::Device) {
    let mut map = DEVICE_MAP.lock().unwrap();
    if map.is_some() {
        return;
    }
    // Another thread may already have consumed OWN (or try_init never stored
    // it). Never panic from a render-thread detour: the overlay is optional.
    let Some(own) = OWN.lock().unwrap().take() else {
        tracing::warn!("hao-egui-overlay: device capture raced; overlay disabled");
        return;
    };

    let get_dev_proc = own.instance.fp_v1_0().get_device_proc_addr;
    let ash_device = ash::Device::load_with(
        |name| std::mem::transmute(get_dev_proc(game_device, name.as_ptr())),
        game_device,
    );
    let queue = ash_device.get_device_queue(own.queue_family, 0);
    let swapchain_fn = ash::khr::swapchain::Device::new(&own.instance, &ash_device);

    // The attach detours forward via hooking's trampoline, not these fields, but
    // the struct requires them — fill with the device's real functions.
    let real_queue_present: vk::PFN_vkQueuePresentKHR =
        std::mem::transmute(get_dev_proc(game_device, c"vkQueuePresentKHR".as_ptr()));
    let real_create_swapchain: vk::PFN_vkCreateSwapchainKHR =
        std::mem::transmute(get_dev_proc(game_device, c"vkCreateSwapchainKHR".as_ptr()));
    let real_destroy_swapchain: vk::PFN_vkDestroySwapchainKHR =
        std::mem::transmute(get_dev_proc(game_device, c"vkDestroySwapchainKHR".as_ptr()));

    *map = Some(DeviceState {
        instance: own.instance,
        device: ash_device,
        physical_device: own.physical_device,
        queue,
        queue_family: own.queue_family,
        swapchain_fn,
        real_queue_present,
        real_create_swapchain,
        real_destroy_swapchain,
    });
    tracing::info!("hao-egui-overlay: captured game VkDevice at attach-time");
}

unsafe extern "C" fn attach_create_swapchain(
    device: vk::Device,
    create_info: *const vk::SwapchainCreateInfoKHR,
    allocator: *const vk::AllocationCallbacks,
    swapchain: *mut vk::SwapchainKHR,
) -> vk::Result {
    let _inflight = InFlight::new();
    let original: vk::PFN_vkCreateSwapchainKHR =
        std::mem::transmute(REAL_CREATE_SWAPCHAIN.load(Ordering::Acquire));
    // The backdrop pass copies the presented image into our own texture, so
    // the swapchain must have been created with TRANSFER_SRC usage.
    let mut modified = *create_info;
    modified.image_usage |= vk::ImageUsageFlags::TRANSFER_SRC;
    let result = original(device, &modified, allocator, swapchain);
    if result != vk::Result::SUCCESS {
        return result;
    }

    ensure_device_state(device);

    let info = &modified;
    let map = DEVICE_MAP.lock().unwrap();
    let Some(ds) = map.as_ref() else {
        // The device could not be captured (setup failed or raced). Let the
        // game keep its swapchain instead of forcing another recreate.
        tracing::error!(
            "hao-egui-overlay: no captured device; skipping overlay for this swapchain"
        );
        return result;
    };
    let images = match ds.swapchain_fn.get_swapchain_images(*swapchain) {
        Ok(images) => images,
        Err(error) => {
            // Panicking here would abort the game (panic = abort).
            tracing::error!("hao-egui-overlay: get_swapchain_images failed: {error:?}");
            return result;
        }
    };
    let mut state = STATE.lock().unwrap();
    if let Some(mut old) = state.take() {
        old.destroy(&ds.device);
    }
    *state = Some(VkOverlay::new(
        ds,
        &images,
        info.image_format,
        info.image_extent,
    ));
    drop(state);
    CURRENT_SWAPCHAIN.store((*swapchain).as_raw(), Ordering::Release);
    SWAPCHAIN_SEEN.store(true, Ordering::Release);

    // Destroy an overlay that was detached by the previous swapchain destroy.
    // This is the safe place: the new swapchain is already live and the game
    // is not in its shutdown path.
    if let Some(mut old) = PENDING_DESTROY.lock().unwrap().take() {
        old.destroy(&ds.device);
    }

    tracing::info!(
        ?info.image_format,
        w = info.image_extent.width,
        h = info.image_extent.height,
        "hao-egui-overlay: attach swapchain created"
    );
    result
}

unsafe extern "C" fn attach_destroy_swapchain(
    device: vk::Device,
    swapchain: vk::SwapchainKHR,
    allocator: *const vk::AllocationCallbacks,
) {
    let _inflight = InFlight::new();
    let original: vk::PFN_vkDestroySwapchainKHR =
        std::mem::transmute(REAL_DESTROY_SWAPCHAIN.load(Ordering::Acquire));
    let raw = swapchain.as_raw();
    if CURRENT_SWAPCHAIN.load(Ordering::Acquire) == raw {
        CURRENT_SWAPCHAIN.store(0, Ordering::Release);
        let mut state = STATE.lock().unwrap();
        let mut pending = PENDING_DESTROY.lock().unwrap();
        *pending = state.take();
        tracing::info!("hao-egui-overlay: detached overlay; destroy deferred");
    } else {
        tracing::info!(
            old = raw,
            current = CURRENT_SWAPCHAIN.load(Ordering::Acquire),
            "hao-egui-overlay: attach destroyed an old swapchain; keeping the new overlay"
        );
    }
    original(device, swapchain, allocator);
}

unsafe extern "C" fn attach_present(
    queue: vk::Queue,
    present_info: *const vk::PresentInfoKHR,
) -> vk::Result {
    let _inflight = InFlight::new();
    let original: vk::PFN_vkQueuePresentKHR =
        std::mem::transmute(REAL_PRESENT.load(Ordering::Acquire));

    let map = DEVICE_MAP.lock().unwrap();
    // Not captured yet: forward unchanged. The acquire hook drives the swapchain
    // recreation that fires attach_create_swapchain and captures the device.
    let Some(ds) = map.as_ref() else {
        drop(map);
        return original(queue, present_info);
    };

    let info = &*present_info;
    let wait_sems = if info.wait_semaphore_count > 0 {
        std::slice::from_raw_parts(info.p_wait_semaphores, info.wait_semaphore_count as usize)
    } else {
        &[]
    };
    let image_indices =
        std::slice::from_raw_parts(info.p_image_indices, info.swapchain_count as usize);

    let mut our_sem = vk::Semaphore::null();
    {
        let mut state = STATE.lock().unwrap();
        if !LOGGED_PRESENT.swap(true, Ordering::Relaxed) {
            tracing::info!(
                has_state = state.is_some(),
                count = info.swapchain_count,
                "hao-egui-overlay: first attach present"
            );
        }
        if let Some(overlay) = state.as_mut() {
            if info.swapchain_count > 0 {
                our_sem = overlay.render_frame(ds, image_indices[0], wait_sems);
            }
        }
    }
    if our_sem == vk::Semaphore::null() && !LOGGED_NULL_PRESENT.swap(true, Ordering::Relaxed) {
        tracing::info!("hao-egui-overlay: attach present produced no overlay semaphore");
    }

    if our_sem != vk::Semaphore::null() {
        let mut modified = *info;
        modified.wait_semaphore_count = 1;
        modified.p_wait_semaphores = &our_sem;
        return original(queue, &modified);
    }
    original(queue, present_info)
}

/// The auto-trigger: until the device is captured, report the surface out of
/// date so the game rebuilds its swapchain (which fires attach_create_swapchain).
/// Returning it from acquire — before any image/semaphore work — is the standard
/// "recreate" signal and leaves nothing dangling. Once captured, forward.
unsafe extern "C" fn attach_acquire(
    device: vk::Device,
    swapchain: vk::SwapchainKHR,
    timeout: u64,
    semaphore: vk::Semaphore,
    fence: vk::Fence,
    image_index: *mut u32,
) -> vk::Result {
    let _inflight = InFlight::new();
    let original: vk::PFN_vkAcquireNextImageKHR =
        std::mem::transmute(REAL_ACQUIRE.load(Ordering::Acquire));
    if DEVICE_MAP.lock().unwrap().is_none() {
        static LOGGED: AtomicBool = AtomicBool::new(false);
        static ATTEMPTS: AtomicUsize = AtomicUsize::new(0);
        // Force a couple of recreates to fire attach_create_swapchain, then
        // give up and forward normally: repeatedly returning OUT_OF_DATE to a
        // game whose device never got captured would spin its swapchain
        // forever and look like a frozen renderer.
        if ATTEMPTS.fetch_add(1, Ordering::Relaxed) < 3 {
            if !LOGGED.swap(true, Ordering::Relaxed) {
                tracing::info!("hao-egui-overlay: forcing swapchain recreate via acquire");
            }
            return vk::Result::ERROR_OUT_OF_DATE_KHR;
        }
        tracing::error!("hao-egui-overlay: device not captured; acquire forwarding normally");
    }
    original(device, swapchain, timeout, semaphore, fence, image_index)
}
