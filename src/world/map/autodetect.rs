use std::fs;
use std::path::{Path, PathBuf};

use crate::world::geometry::mesh::Mesh;
use crate::world::map::load;

/// Read /proc/self/maps and find the currently loaded map file (.bsp or .vpk).
pub fn current_map_path() -> Option<PathBuf> {
    let maps = fs::read_to_string("/proc/self/maps").ok()?;
    for line in maps.lines() {
        // format: address perms offset dev inode pathname
        let parts = line.split_whitespace();
        let path = match parts.last() {
            Some(p) => p,
            None => continue,
        };
        if path.ends_with(".bsp") || path.ends_with(".vpk") {
            let p = PathBuf::from(path);
            // Only map files: `pak01_dir.vpk` and other content archives are
            // also `.vpk`, and scanning them as a map is pointless and slow.
            let in_maps_dir = p
                .parent()
                .and_then(|dir| dir.file_name())
                .is_some_and(|name| name == "maps");
            if in_maps_dir && p.exists() {
                crate::core::logging::info(format!(
                    "current map from /proc/self/maps: {}",
                    p.display()
                ));
                return Some(p);
            }
        }
    }
    None
}

/// Derive the game install directory from our own executable path.
pub fn game_install_from_self() -> Option<PathBuf> {
    let exe = fs::read_link("/proc/self/exe").ok()?;
    // Walk up until we find a "maps" or "game" directory.
    let mut cur = exe.as_path();
    for _ in 0..12 {
        cur = cur.parent()?;
        // CS2 layout: .../game/bin/linuxsteamrt64/cs2 -> install root has game/csgo/maps
        if cur.join("game/csgo/maps").is_dir() || cur.join("csgo/maps").is_dir() {
            return Some(cur.to_path_buf());
        }
    }
    None
}

fn map_name_from_cmdline() -> Option<String> {
    let raw = std::fs::read("/proc/self/cmdline").ok()?;
    let args: Vec<String> = raw
        .split(|b| *b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).to_string())
        .collect();
    for i in 0..args.len() {
        if args[i] == "+map" && i + 1 < args.len() {
            return Some(args[i + 1].clone());
        }
        if let Some(rest) = args[i].strip_prefix("+map") {
            if !rest.is_empty() {
                return Some(rest.to_string());
            }
        }
    }
    None
}

pub fn find_maps_dir(install: &Path) -> Option<PathBuf> {
    for rel in ["game/csgo/maps", "csgo/maps", "maps"] {
        let p = install.join(rel);
        if p.is_dir() {
            return Some(p);
        }
    }
    None
}

/// Automatic mesh loading. `current_map` is the engine's map name when it is
/// already known; it is preferred over heuristics so a map change cannot pick
/// a stale VPK from `/proc/self/maps` or the newest file in the maps folder.
pub fn auto_load_mesh_for(current_map: Option<&str>) -> Option<Mesh> {
    let hint = current_map.filter(|name| !name.is_empty());
    // A real map name is authoritative: never substitute another map's
    // geometry when its file is missing.
    let explicit_map = hint.is_some();
    // 1. The engine has the current map memory-mapped.
    if let Some(p) = current_map_path() {
        let matches_hint = hint.is_none_or(|name| {
            p.file_stem()
                .and_then(|stem| stem.to_str())
                .is_some_and(|stem| stem.eq_ignore_ascii_case(name))
        });
        if matches_hint {
            if let Some(m) = load::load_mesh(p.to_str()?) {
                return Some(m);
            }
        }
    }
    // 2. Load the map named by the engine (or the command line).
    let name = hint.map(str::to_owned).or_else(map_name_from_cmdline);
    if let Some(name) = name {
        if let Some(install) = game_install_from_self() {
            if let Some(maps_dir) = find_maps_dir(&install) {
                for ext in ["vpk", "bsp"] {
                    let p = maps_dir.join(format!("{}.{}", name, ext));
                    if p.exists() {
                        if let Some(m) = load::load_mesh(p.to_str()?) {
                            crate::core::logging::info(format!(
                                "loaded map {name}: {}",
                                p.display()
                            ));
                            return Some(m);
                        }
                    }
                }
            }
        }
    }
    if explicit_map {
        return None;
    }
    if let Some(install) = game_install_from_self() {
        if let Some(maps_dir) = find_maps_dir(&install) {
            // pick newest map file
            let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
            if let Ok(entries) = fs::read_dir(&maps_dir) {
                for e in entries.flatten() {
                    let p = e.path();
                    let ext = p
                        .extension()
                        .and_then(|x| x.to_str())
                        .unwrap_or("")
                        .to_lowercase();
                    if ext != "bsp" && ext != "vpk" {
                        continue;
                    }
                    if let Ok(meta) = e.metadata() {
                        if let Ok(mtime) = meta.modified() {
                            if newest.as_ref().map_or(true, |(t, _)| mtime > *t) {
                                newest = Some((mtime, p));
                            }
                        }
                    }
                }
            }
            if let Some((_, p)) = newest {
                if let Some(m) = load::load_mesh(p.to_str()?) {
                    return Some(m);
                }
            }
        }
    }
    None
}

/// Startup fallback when the engine map name is not readable yet.
pub fn auto_load_mesh() -> Option<Mesh> {
    auto_load_mesh_for(None)
}
