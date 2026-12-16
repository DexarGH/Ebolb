//! Finds the sky `.vmat` path inside a map VPK.
//!
//! The map archive stores the compiled world resource, and the sky material
//! path is embedded as a plain string in it. Scanning the archive is much
//! cheaper than unpacking the world resource, and once the path is known the
//! material system can load it with `FindOrCreateFromResource`.

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const NEEDLE: &[u8] = b"materials/skybox/";
const CHUNK: usize = 1 << 20;
const MAX_PATH: usize = 160;

/// Returns the `.vmat` path for `map`, or `None` when the map archive is not
/// installed or does not contain a skybox material string.
pub fn material_for_map(map: &str) -> Option<String> {
    if !safe_map_id(map) {
        return None;
    }
    let cache = cache();
    if let Some(cached) = cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(map)
    {
        return cached.clone();
    }

    let material = map_vpk(map).as_deref().and_then(scan_vpk);
    cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(map.to_owned(), material.clone());
    material
}

fn safe_map_id(map: &str) -> bool {
    !map.is_empty()
        && !map.contains('/')
        && !map.contains('\\')
        && !map.contains("..")
        && map
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

fn cache() -> &'static Mutex<HashMap<String, Option<String>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Absolute path of the installed `<map>.vpk`, if present.
pub fn archive_path(map: &str) -> Option<PathBuf> {
    maps_dir().map(|dir| dir.join(format!("{map}.vpk")))
}

/// Finds the `.vtex` texture referenced by a sky material in the base game
/// archive directory (`pak01_dir.vpk`).
pub fn texture_for_material(material: &str) -> Option<String> {
    let material = material.trim_end_matches("_c").trim_end_matches(".vmat");
    let slash = material.rfind('/')?;
    let directory = material[..slash].to_ascii_lowercase();
    let stem = material[slash + 1..].to_ascii_lowercase();
    let maps = maps_dir()?;
    let csgo = maps.parent()?;
    let mut bytes = Vec::new();
    File::open(csgo.join("pak01_dir.vpk"))
        .ok()?
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() < 28 || u32::from_le_bytes(bytes[0..4].try_into().ok()?) != 0x55aa_1234 {
        return None;
    }
    let tree_size = u32::from_le_bytes(bytes[8..12].try_into().ok()?) as usize;
    let tree = bytes.get(28..28 + tree_size)?;
    let mut pos = 0usize;
    let cstr = |pos: &mut usize| -> Option<String> {
        let end = tree[*pos..].iter().position(|&byte| byte == 0)? + *pos;
        let value = String::from_utf8_lossy(&tree[*pos..end]).into_owned();
        *pos = end + 1;
        Some(value)
    };
    let mut fallback = None;
    while pos < tree.len() {
        let ext = cstr(&mut pos)?;
        while pos < tree.len() && tree[pos] != 0 {
            let path = cstr(&mut pos)?;
            while pos < tree.len() && tree[pos] != 0 {
                let name = cstr(&mut pos)?;
                let entry = tree.get(pos..pos + 18)?;
                let preload = u16::from_le_bytes([entry[4], entry[5]]) as usize;
                pos += 18 + preload;
                if ext.eq_ignore_ascii_case("vtex_c")
                    && path.eq_ignore_ascii_case(&directory)
                    && name.to_ascii_lowercase().starts_with(&stem)
                {
                    let lower = name.to_ascii_lowercase();
                    // Resource paths in material KV3 use the uncompiled `.vtex`
                    // name; the resource system appends `_c` when it loads it.
                    let full = format!("{path}/{name}.vtex");
                    if lower.contains("_exr") || lower.contains("skybox") {
                        return Some(full);
                    }
                    fallback.get_or_insert(full);
                }
            }
            if pos < tree.len() {
                pos += 1;
            }
        }
        if pos < tree.len() {
            pos += 1;
        }
    }
    fallback
}

fn map_vpk(map: &str) -> Option<PathBuf> {
    archive_path(map)
}

fn maps_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    // .../game/bin/linuxsteamrt64/cs2
    let game = exe.parent()?.parent()?.parent()?;
    let maps = game.join("csgo/maps");
    maps.is_dir().then_some(maps)
}

fn scan_vpk(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let mut buffer = vec![0u8; CHUNK + NEEDLE.len()];
    let mut carry = 0usize;
    loop {
        let read = file.read(&mut buffer[carry..]).ok()?;
        if read == 0 {
            break;
        }
        let total = carry + read;
        if let Some(material) = scan_chunk(&buffer[..total]) {
            return Some(material);
        }
        // Keep the tail so a path split across two chunks is still found.
        carry = NEEDLE.len().saturating_sub(1).min(total);
        buffer.copy_within(total - carry..total, 0);
    }
    None
}

fn scan_chunk(bytes: &[u8]) -> Option<String> {
    let mut best = None;
    let mut start = 0;
    while let Some(offset) = bytes[start..]
        .windows(NEEDLE.len())
        .position(|window| window == NEEDLE)
    {
        let offset = start + offset;
        if let Some(material) = extract_path(bytes, offset) {
            if !material.ends_with("_lighting.vmat") {
                return Some(material);
            }
            best = Some(material);
        }
        start = offset + NEEDLE.len();
    }
    best
}

fn extract_path(bytes: &[u8], start: usize) -> Option<String> {
    let tail = &bytes[start..bytes.len().min(start + MAX_PATH)];
    let end = tail
        .iter()
        .position(|byte| !(0x20..=0x7e).contains(byte))
        .unwrap_or(tail.len());
    if end == 0 {
        return None;
    }
    let path = std::str::from_utf8(&tail[..end]).ok()?;
    (path.starts_with("materials/skybox/") && path.ends_with(".vmat")).then(|| path.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_a_null_terminated_material_path() {
        let bytes = b"\0\0materials/skybox/sky_rain_night_01.vmat\0rest";
        assert_eq!(
            scan_chunk(bytes).as_deref(),
            Some("materials/skybox/sky_rain_night_01.vmat")
        );
    }

    #[test]
    fn prefers_the_sky_material_over_its_lighting_variant() {
        let bytes = b"materials/skybox/sky_aztec_lighting.vmat\0\
materials/skybox/sky_aztec_v1.vmat\0";
        assert_eq!(
            scan_chunk(bytes).as_deref(),
            Some("materials/skybox/sky_aztec_v1.vmat")
        );
    }

    #[test]
    fn rejects_path_traversal_in_map_ids() {
        assert!(safe_map_id("de_ancient_night"));
        assert!(!safe_map_id("../de_ancient"));
        assert!(!safe_map_id("de/ancient"));
        assert!(!safe_map_id(""));
    }
}
