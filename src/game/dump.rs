//! World lighting dump.
//!
//! Night mode is otherwise tuned by eye. A map that already ships a real night
//! lighting (or a day one) is a reference: if its entities are read field by
//! field, the same values can be reproduced on other maps instead of guessing.
//!
//! One dump contains everything that takes part in lighting:
//!
//! * the lighting offsets this build uses, so a field can be mapped to a name;
//! * the live schema field tables of every lighting-related class;
//! * the local pawn/camera services chain and its post-processing/tonemap
//!   handles;
//! * for every lighting-related world entity: class, handle, index, every
//!   schema field with its value, and the raw entity memory as hex.
//!
//! Dumps are written to `$HOME/ebolb/dumps/world-<map>-<unix>.txt` from a
//! bind (`world_dump.bind`), on the game thread only.

use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::core::{paths, platform};
use crate::cs2::{self, schema};

use super::{add, Game};

/// Bytes of each entity dumped as hex.
///
/// `ENTITY_READ_SPAN` is 0x1800, but every lighting field of the known classes
/// sits below 0x1200; dumping the tail only adds pointers and handles that
/// differ on every run and turn a diff into noise.
const RAW_SPAN: usize = 0x1300;

/// Class-name fragments that select the entities to dump. Deliberately broad:
/// maps spell their lighting classes differently, and the dump must catch a
/// class the feature does not handle yet.
const CLASS_MARKERS: [&str; 9] = [
    "light",
    "sky",
    "fog",
    "probe",
    "tonemap",
    "postprocess",
    "barn",
    "cubemap",
    "sun",
];

/// True when a class name belongs in the dump.
pub(crate) fn is_lighting_class(class: &str) -> bool {
    let lower = class.to_ascii_lowercase();
    CLASS_MARKERS.iter().any(|marker| lower.contains(marker))
}

struct Found {
    class: String,
    handle: u32,
    index: usize,
    entity: usize,
}

impl Game<'_> {
    /// Dumps the world lighting to a new file and returns its path.
    ///
    /// # Safety
    ///
    /// Must run on the game thread: it walks the entity list and reads entity
    /// memory, which races with the engine on any other thread.
    pub unsafe fn dump_world(&self) -> Option<PathBuf> {
        let list = self.entity_list()?;
        let readable = platform::readable_ranges();
        if !platform::contains_readable(
            &readable,
            list,
            cs2::ENTITY_CHUNKS * std::mem::size_of::<usize>(),
        ) {
            return None;
        }

        let mut found = Vec::new();
        let mut histogram: Vec<(String, usize)> = Vec::new();

        for chunk_index in 0..cs2::ENTITY_CHUNKS {
            let chunk =
                match platform::read::<usize>(list + chunk_index * std::mem::size_of::<usize>()) {
                    Some(chunk)
                        if platform::contains_readable(
                            &readable,
                            chunk,
                            cs2::IDENTITIES_PER_CHUNK * cs2::ENTITY_IDENTITY_SIZE,
                        ) =>
                    {
                        chunk
                    }
                    _ => continue,
                };

            for index_in_chunk in 0..cs2::IDENTITIES_PER_CHUNK {
                let identity = chunk + index_in_chunk * cs2::ENTITY_IDENTITY_SIZE;
                let Some(entity) = platform::read_ptr(identity + cs2::IDENTITY_ENTITY) else {
                    continue;
                };
                if !platform::contains_readable(&readable, entity, super::ENTITY_READ_SPAN) {
                    continue;
                }
                let Some(handle) = platform::read::<u32>(identity + cs2::IDENTITY_HANDLE) else {
                    continue;
                };
                let Some(class) = self.entity_schema_name(entity) else {
                    continue;
                };

                match histogram.iter_mut().find(|(name, _)| *name == class) {
                    Some((_, count)) => *count += 1,
                    None => histogram.push((class.clone(), 1)),
                }

                if is_lighting_class(&class) {
                    found.push(Found {
                        class,
                        handle,
                        index: chunk_index * cs2::IDENTITIES_PER_CHUNK + index_in_chunk,
                        entity,
                    });
                }
            }
        }

        let map = self
            .offsets
            .current_map()
            .unwrap_or_else(|| "unknown".to_string());
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs())
            .unwrap_or(0);
        let dir = paths::dump_dir()?;
        if fs::create_dir_all(&dir).is_err() {
            return None;
        }
        let path = dir.join(format!("world-{}-{stamp}.txt", sanitize(&map)));

        let mut out = String::with_capacity(1 << 20);
        let _ = writeln!(out, "# ebolb world lighting dump");
        let _ = writeln!(out, "# map: {map}");
        let _ = writeln!(out, "# captured_at: {stamp} (unix seconds)");
        let _ = writeln!(
            out,
            "# thread: {}",
            if self.game_thread { "game" } else { "polling" }
        );
        let _ = writeln!(out, "# lighting entities: {}", found.len());

        let _ = writeln!(out, "\n## offsets");
        let _ = writeln!(
            out,
            "skybox_update = {:#x}",
            self.offsets.night_skybox_update
        );
        if let Some(lighting) = self.offsets.lighting.as_ref() {
            let sky = &lighting.sky;
            let _ = writeln!(out, "sky.tint = {:#x}", sky.tint);
            let _ = writeln!(out, "sky.tint_lighting = {:#x}", sky.tint_lighting);
            let _ = writeln!(out, "sky.brightness = {:#x}", sky.brightness);
            let _ = writeln!(out, "sky.start_disabled = {:#x}", sky.start_disabled);
            let _ = writeln!(out, "sky.enabled = {:#x}", sky.enabled);
            let light = &lighting.global_light;
            let _ = writeln!(out, "global_light.angles = {:#x}", light.angles);
            let _ = writeln!(out, "global_light.light_color = {:#x}", light.light_color);
            let _ = writeln!(out, "global_light.ambient1 = {:#x}", light.ambient1);
            let _ = writeln!(out, "global_light.ambient2 = {:#x}", light.ambient2);
            let _ = writeln!(out, "global_light.ambient3 = {:#x}", light.ambient3);
            let _ = writeln!(
                out,
                "global_light.ambient_scale1 = {:#x}",
                light.ambient_scale1
            );
            let _ = writeln!(
                out,
                "global_light.ambient_scale2 = {:#x}",
                light.ambient_scale2
            );
            let _ = writeln!(out, "global_light.ground_scale = {:#x}", light.ground_scale);
            let _ = writeln!(out, "global_light.light_scale = {:#x}", light.light_scale);
            let _ = writeln!(out, "global_light.cloud_scale = {:#x}", light.cloud_scale);
            let _ = writeln!(out, "global_light.cloud1_speed = {:#x}", light.cloud1_speed);
            let _ = writeln!(out, "global_light.cloud2_speed = {:#x}", light.cloud2_speed);
            let fog = &lighting.fog;
            let _ = writeln!(out, "fog.color = {:#x}", fog.color);
            let _ = writeln!(out, "fog.strength = {:#x}", fog.strength);
            let _ = writeln!(out, "fog.start_disabled = {:#x}", fog.start_disabled);
            let _ = writeln!(out, "fog.enabled = {:#x}", fog.enabled);
            let barn = &lighting.barn_light;
            let _ = writeln!(out, "barn_light.enabled = {:#x}", barn.enabled);
            let _ = writeln!(out, "barn_light.brightness = {:#x}", barn.brightness);
            let _ = writeln!(
                out,
                "barn_light.brightness_scale = {:#x}",
                barn.brightness_scale
            );
            let _ = writeln!(out, "barn_light.direct_light = {:#x}", barn.direct_light);
            let _ = writeln!(out, "barn_light.fog_strength = {:#x}", barn.fog_strength);
            let _ = writeln!(out, "barn_light.color = {:#x}", barn.color);
            let probe = &lighting.probe;
            let _ = writeln!(out, "probe.color = {:#x}", probe.color);
            let _ = writeln!(out, "probe.brightness = {:#x}", probe.brightness);
            let _ = writeln!(out, "probe.start_disabled = {:#x}", probe.start_disabled);
            let _ = writeln!(out, "probe.enabled = {:#x}", probe.enabled);
        }
        if let Some(world) = self.offsets.world.as_ref() {
            let _ = writeln!(out, "world.camera_services = {:#x}", world.camera_services);
            let _ = writeln!(
                out,
                "world.active_pp_volume = {:#x}",
                world.active_pp_volume
            );
            let _ = writeln!(
                out,
                "world.tonemap_controller = {:#x}",
                world.tonemap_controller
            );
            let _ = writeln!(out, "world.pp_min_exposure = {:#x}", world.pp_min_exposure);
            let _ = writeln!(out, "world.pp_max_exposure = {:#x}", world.pp_max_exposure);
            let _ = writeln!(out, "world.pp_compensation = {:#x}", world.pp_compensation);
            let _ = writeln!(
                out,
                "world.pp_exposure_control = {:#x}",
                world.pp_exposure_control
            );
            let _ = writeln!(out, "world.tm_min_exposure = {:#x}", world.tm_min_exposure);
            let _ = writeln!(out, "world.tm_max_exposure = {:#x}", world.tm_max_exposure);
        }

        // Schema tables first: they turn every raw offset below into a name.
        let classes = schema::lighting_classes();
        let _ = writeln!(out, "\n## schema classes ({})", classes.len());
        for (class, fields) in &classes {
            let _ = writeln!(out, "\n[{class}]");
            for (field, offset) in fields {
                let _ = writeln!(out, "  {field} = {offset:#x}");
            }
        }

        // The entity histogram answers "does this map even have a sun entity?"
        // without guessing from the feature's log.
        histogram.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let _ = writeln!(out, "\n## entity classes ({})", histogram.len());
        for (class, count) in &histogram {
            let _ = writeln!(out, "{count:>4}  {class}");
        }

        if let Some(world) = self.offsets.world.as_ref() {
            if let Some(pawn) = self.local_pawn() {
                let _ = writeln!(out, "\n## local player");
                let _ = writeln!(out, "pawn = {pawn:#x}");
                let camera = add(pawn, world.camera_services)
                    .filter(|address| self.readable(*address, std::mem::size_of::<usize>()))
                    .and_then(|address| platform::read_ptr(address));
                if let Some(camera) = camera {
                    let _ = writeln!(out, "camera_services = {camera:#x}");
                    let volume = add(camera, world.active_pp_volume)
                        .and_then(|address| platform::read::<u32>(address));
                    let tonemap = add(camera, world.tonemap_controller)
                        .and_then(|address| platform::read::<u32>(address));
                    let _ = writeln!(
                        out,
                        "m_hActivePostProcessingVolume = {}",
                        volume.map_or("?".to_string(), |handle| format!("{handle:#x}"))
                    );
                    let _ = writeln!(
                        out,
                        "m_hTonemapController = {}",
                        tonemap.map_or("?".to_string(), |handle| format!("{handle:#x}"))
                    );
                    for (label, handle) in [("pp_volume", volume), ("tonemap_controller", tonemap)]
                    {
                        let Some(handle) = handle.filter(|handle| *handle != 0) else {
                            continue;
                        };
                        let Some(entity) = self.entity_from_handle(handle) else {
                            continue;
                        };
                        let class = self
                            .entity_schema_name(entity)
                            .unwrap_or_else(|| "<unknown>".to_string());
                        let _ = writeln!(
                            out,
                            "\n# {label}: {class} handle={handle:#x} entity={entity:#x}"
                        );
                        self.dump_fields(&mut out, &classes, &class, entity);
                        self.dump_raw(&mut out, entity);
                    }
                }
            }
        }

        let _ = writeln!(out, "\n## lighting entities ({})", found.len());
        for (number, target) in found.iter().enumerate() {
            let _ = writeln!(
                out,
                "\n## entity {number}: {} handle={:#x} index={} address={:#x}",
                target.class, target.handle, target.index, target.entity
            );
            self.dump_fields(&mut out, &classes, &target.class, target.entity);
            self.dump_raw(&mut out, target.entity);
        }

        if fs::write(&path, out).is_err() {
            return None;
        }
        Some(path)
    }

    /// Writes every schema field of `class` with the value at `entity`.
    unsafe fn dump_fields(
        &self,
        out: &mut String,
        classes: &[(String, Vec<(String, i32)>)],
        class: &str,
        entity: usize,
    ) {
        let fields = classes
            .iter()
            .find(|(name, _)| name == class)
            .map(|(_, fields)| fields);
        let Some(fields) = fields else {
            let _ = writeln!(out, "# no schema entry for {class}");
            return;
        };
        let _ = writeln!(out, "## fields");
        for (field, offset) in fields {
            let _ = write!(out, "  {field} @{offset:#06x}");
            match self.field_sample(entity, *offset) {
                Some((address, raw)) => {
                    let _ = write!(
                        out,
                        " = f32:{:.6} i32:{} u8:[{}, {}, {}, {}] raw:{:02x}{:02x}{:02x}{:02x}",
                        f32::from_le_bytes(raw),
                        i32::from_le_bytes(raw),
                        raw[0],
                        raw[1],
                        raw[2],
                        raw[3],
                        raw[0],
                        raw[1],
                        raw[2],
                        raw[3]
                    );
                    let _ = writeln!(out, " addr:{address:#x}");
                }
                None => {
                    let _ = writeln!(out, " = <unreadable>");
                }
            }
        }
    }

    /// Four bytes at `entity + offset`, when both the offset and the address
    /// are usable.
    unsafe fn field_sample(&self, entity: usize, offset: i32) -> Option<(usize, [u8; 4])> {
        let address = add(entity, offset)?;
        if !self.readable(address, 4) {
            return None;
        }
        let raw = platform::read::<[u8; 4]>(address)?;
        Some((address, raw))
    }

    /// Hex dump of the entity's data region, skipping unreadable pages.
    unsafe fn dump_raw(&self, out: &mut String, entity: usize) {
        let _ = writeln!(out, "## raw 0x0..{RAW_SPAN:#x}");
        for base in (0..RAW_SPAN).step_by(16) {
            let Some(line) = add(entity, base as i32) else {
                continue;
            };
            if !self.readable(line, 16) {
                let _ = writeln!(out, "{base:06x}  <unreadable>");
                continue;
            }
            let _ = write!(out, "{base:06x} ");
            for index in 0..16 {
                match platform::read::<u8>(line + index) {
                    Some(byte) => {
                        let _ = write!(out, " {byte:02x}");
                    }
                    None => {
                        let _ = write!(out, " ??");
                    }
                }
            }
            let _ = writeln!(out);
        }
    }
}

/// Keeps a map name usable as a file name.
fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                character
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "unknown".to_string()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::{is_lighting_class, sanitize};

    #[test]
    fn lighting_classes_are_matched_by_shape() {
        assert!(is_lighting_class("C_EnvSky"));
        assert!(is_lighting_class("C_EnvCombinedLightProbeVolume"));
        assert!(is_lighting_class("C_LightEnvironmentEntity"));
        assert!(is_lighting_class("C_BarnLight"));
        assert!(is_lighting_class("C_TonemapController2"));
        assert!(is_lighting_class("C_GradientFog"));
        assert!(!is_lighting_class("C_CSPlayerPawn"));
        assert!(!is_lighting_class("C_BaseTrigger"));
    }

    #[test]
    fn map_names_become_file_names() {
        assert_eq!(sanitize("de_dust2"), "de_dust2");
        assert_eq!(sanitize("workshop/123 night"), "workshop_123_night");
        assert_eq!(sanitize(""), "unknown");
    }
}
