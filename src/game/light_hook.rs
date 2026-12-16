use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::core::{logging, platform};

const LIGHT_QUEUE_OFFSET: usize = 0x24E8;
const LIGHT_QUEUE_BASE_OFFSET: usize = 0x18;
const LIGHT_ENTRY_STRIDE: usize = 0x20;
const LIGHT_COUNT: usize = 8192;
const LIGHT_DATA_SIZE: usize = LIGHT_COUNT * LIGHT_ENTRY_STRIDE;
const LIGHT_ENTRY_WORDS: usize = LIGHT_ENTRY_STRIDE / std::mem::size_of::<u32>();
const MAX_BASES: usize = 8;

#[derive(Clone, Copy, Default)]
struct CacheEntry {
    before: u32,
    after: u32,
    valid: bool,
}

struct LightCache {
    bases: HashMap<usize, Vec<CacheEntry>>,
}

static SCENE_SYSTEM_GLOBAL: AtomicUsize = AtomicUsize::new(0);
static ENABLED: AtomicBool = AtomicBool::new(false);
static FACTOR: AtomicU32 = AtomicU32::new(0);
/// Per-channel tint packed as `0x00RRGGBB` (`0..=255` each).
static TINT: AtomicU32 = AtomicU32::new(0x00ff_ffff);
static LAST_GLOBAL: AtomicUsize = AtomicUsize::new(0);
static LAST_ENABLED: AtomicBool = AtomicBool::new(false);
static RESTORE: AtomicBool = AtomicBool::new(false);
static RESET_CACHE: AtomicBool = AtomicBool::new(true);
static CACHE: OnceLock<Mutex<LightCache>> = OnceLock::new();
static LOGGED: AtomicBool = AtomicBool::new(false);

pub fn configure(scene_system_global: usize, enabled: bool, factor: f32, tint: [f32; 3]) {
    SCENE_SYSTEM_GLOBAL.store(scene_system_global, Ordering::Release);
    let factor = factor.clamp(0.0, 1.0);
    let factor = (factor * 255.0).round() as u32;
    FACTOR.store(factor, Ordering::Release);
    // The runtime already normalises each picker hue and combines the wall
    // and light hues, so the multiplier is kept as is.
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    let tint_packed = (channel(tint[0]) << 16) | (channel(tint[1]) << 8) | channel(tint[2]);
    TINT.store(tint_packed, Ordering::Release);
    ENABLED.store(enabled, Ordering::Release);
    if LAST_ENABLED.swap(enabled, Ordering::AcqRel) != enabled && !enabled {
        RESTORE.store(true, Ordering::Release);
    }
    if LAST_GLOBAL.swap(scene_system_global, Ordering::AcqRel) != scene_system_global {
        RESET_CACHE.store(true, Ordering::Release);
    }
}

/// Normalises a picker colour to a hue-only multiplier.
///
/// The light queue holds the map's baked lighting. Multiplying it by a dark
/// pick turns the lit surfaces black while unlit faces keep their daylight
/// value, which is the harsh half-dark/half-bright look. Scaling the brightest
/// channel back to full strength keeps the brightness and only shifts the hue,
/// so the colour reads as a tint instead of a contrast change.
pub(crate) fn hue_tint(tint: [f32; 3]) -> [f32; 3] {
    let raw = [
        tint[0].clamp(0.0, 1.0),
        tint[1].clamp(0.0, 1.0),
        tint[2].clamp(0.0, 1.0),
    ];
    let max = raw[0].max(raw[1]).max(raw[2]);
    if max <= 0.05 {
        return [1.0; 3];
    }
    [raw[0] / max, raw[1] / max, raw[2] / max]
}

/// Full scene multiplier for a light pick: hue tint times the softened
/// luminance. Baked world lighting lives in the surface colour, so applying
/// this to the static aggregate tint makes `light_color` reach the shadowed
/// half of the map too instead of only the direct-light queue.
pub(crate) fn light_multiplier(tint: [f32; 3]) -> [f32; 3] {
    let hue = hue_tint(tint);
    let luminance = (0.2126 * tint[0].clamp(0.0, 1.0)
        + 0.7152 * tint[1].clamp(0.0, 1.0)
        + 0.0722 * tint[2].clamp(0.0, 1.0))
    .clamp(0.0, 1.0);
    let factor = luminance.sqrt().clamp(0.2, 1.0);
    [hue[0] * factor, hue[1] * factor, hue[2] * factor]
}

pub unsafe fn apply() {
    apply_for(true);
}

/// Applies the queue scaling. The tint is kept on every draw pass because the
/// renderer reads the light queue asynchronously: toggling it between passes
/// made the wall hue flicker for single frames.
pub unsafe fn apply_for(_allow_tint: bool) {
    let enabled = ENABLED.load(Ordering::Acquire);
    let restoring = !enabled && RESTORE.load(Ordering::Acquire);
    if !enabled && !restoring {
        return;
    }
    let Some(global) = non_zero(SCENE_SYSTEM_GLOBAL.load(Ordering::Acquire)) else {
        return;
    };
    let Some(scene) = platform::read_ptr(global) else {
        return;
    };
    let Some(queue) = platform::read::<usize>(scene + LIGHT_QUEUE_OFFSET) else {
        return;
    };
    if queue == 0 {
        return;
    }
    let Some(base) = platform::read::<usize>(queue + LIGHT_QUEUE_BASE_OFFSET) else {
        return;
    };
    if base == 0 {
        return;
    }
    let ranges = platform::readable_ranges();
    if !platform::contains_readable(&ranges, base, LIGHT_DATA_SIZE) {
        return;
    }

    let factor = if enabled {
        FACTOR.load(Ordering::Acquire).min(255)
    } else {
        255
    };
    let tint = if enabled {
        TINT.load(Ordering::Acquire)
    } else {
        0x00ff_ffff
    };
    let cache = CACHE.get_or_init(|| {
        Mutex::new(LightCache {
            bases: HashMap::new(),
        })
    });
    let mut cache = cache.lock().unwrap_or_else(|error| error.into_inner());
    if RESET_CACHE.swap(false, Ordering::AcqRel) {
        cache.bases.clear();
    }
    if !cache.bases.contains_key(&base) {
        if cache.bases.len() >= MAX_BASES {
            cache.bases.clear();
        }
        cache
            .bases
            .insert(base, vec![CacheEntry::default(); LIGHT_COUNT]);
    }

    let tint_channel = |shift: u32| (tint >> shift) & 0xff;
    let mut scale = [[0u8; 256]; 3];
    for (channel, channel_scale) in scale.iter_mut().enumerate() {
        let tint = tint_channel(16 - channel as u32 * 8);
        for (value, out) in channel_scale.iter_mut().enumerate() {
            *out = (value as u32 * factor / 255 * tint / 255) as u8;
        }
    }

    let colors = base as *mut u32;
    let entries = cache.bases.get_mut(&base).expect("base cache");
    for (index, entry) in entries.iter_mut().enumerate() {
        let color = colors.add(index * LIGHT_ENTRY_WORDS);
        let value = std::ptr::read_volatile(color);
        if entry.valid {
            let expected = dim(entry.before, &scale);
            if value == expected {
                continue;
            }
            if value == entry.after {
                if expected != value {
                    std::ptr::write_volatile(color, expected);
                }
                entry.after = expected;
                continue;
            }
        }
        let dimmed = dim(value, &scale);
        if dimmed != value {
            std::ptr::write_volatile(color, dimmed);
        }
        entry.before = value;
        entry.after = dimmed;
        entry.valid = true;
    }

    if restoring {
        RESTORE.store(false, Ordering::Release);
    }
    if !LOGGED.swap(true, Ordering::Relaxed) {
        logging::info(format!(
            "light hook: dimmed {LIGHT_COUNT} entries at {base:#x} factor={factor}/255 tint={tint:06x}"
        ));
    }
}

/// The scene light entries store the colour as `0xAABBGGRR` (R in the low
/// byte), the same order mesh colours use. Reading red from the high byte made
/// a red pick tint the blue channel and vice versa.
fn dim(value: u32, scale: &[[u8; 256]; 3]) -> u32 {
    let alpha = value & 0xff00_0000;
    let red = u32::from(scale[0][(value & 0xff) as usize]);
    let green = u32::from(scale[1][((value >> 8) & 0xff) as usize]);
    let blue = u32::from(scale[2][((value >> 16) & 0xff) as usize]);
    alpha | red | (green << 8) | (blue << 16)
}

fn non_zero(value: usize) -> Option<usize> {
    (value != 0).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hue_tint_keeps_the_brightest_channel() {
        let tint = hue_tint([0.55, 0.65, 0.9]);
        assert!((tint[2] - 1.0).abs() < 1e-6);
        assert!(tint[0] < tint[1] && tint[1] < tint[2]);
    }

    #[test]
    fn hue_tint_does_not_darken() {
        // A dark pick still keeps full strength on its brightest channel, so
        // baked lighting does not turn black.
        let tint = hue_tint([0.1, 0.05, 0.02]);
        assert!((tint[0] - 1.0).abs() < 1e-6);
        assert!(tint.iter().all(|channel| *channel <= 1.0));
    }

    #[test]
    fn hue_tint_falls_back_to_white() {
        assert_eq!(hue_tint([0.0, 0.0, 0.0]), [1.0; 3]);
    }

    #[test]
    fn dim_keeps_red_in_the_low_byte() {
        let mut scale = [[0u8; 256]; 3];
        for channel in 0..3 {
            for value in 0..256 {
                scale[channel][value] = value as u8;
            }
        }
        scale[0] = [0; 256]; // kill red only
                             // 0xAABBGGRR: red 255, green 128, blue 64, alpha 255.
        let value = 0xff40_80ff;
        let out = dim(value, &scale);
        assert_eq!(out & 0xff, 0);
        assert_eq!((out >> 8) & 0xff, 128);
        assert_eq!((out >> 16) & 0xff, 64);
        assert_eq!(out & 0xff00_0000, 0xff00_0000);
    }
}
