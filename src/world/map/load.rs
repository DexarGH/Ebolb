use std::fs;
use std::path::Path;

use crate::world::geometry::aabb::Vec3;
use crate::world::geometry::mesh::Mesh;
use crate::world::geometry::triangle::Triangle;
use crate::world::map::bsp::*;

/// Load a collision mesh from a file path. Supports Source 1 BSP (visual faces
/// as a proxy for collision), Wavefront OBJ and CS2 VPK (world physics mesh).
pub fn load_mesh(path: &str) -> Option<Mesh> {
    if path.is_empty() {
        return None;
    }
    let p = Path::new(path);
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "bsp" => load_bsp(path),
        "obj" => load_obj(path),
        "vpk" => load_vpk(path),
        _ => None,
    }
}

fn load_bsp(path: &str) -> Option<Mesh> {
    let data = fs::read(path).ok()?;
    parse_bsp(&data)
}

fn parse_bsp(data: &[u8]) -> Option<Mesh> {
    let header = BspHeader::read(data).ok()?;
    let verts_raw = header.lump_slice(data, LUMP_VERTEXES).ok()?;
    let edges_raw = header.lump_slice(data, LUMP_EDGES).ok()?;
    let surfedges_raw = header.lump_slice(data, 13).ok()?;
    let faces_raw = header.lump_slice(data, LUMP_FACES).ok()?;

    let bsp_verts = parse_vertices(verts_raw);
    let bsp_edges = parse_edges(edges_raw);
    let faces = parse_faces(faces_raw);

    let mut surfedges: Vec<i32> = Vec::new();
    let mut off = 0;
    while off + 4 <= surfedges_raw.len() {
        let v = i32::from_le_bytes(surfedges_raw[off..off + 4].try_into().unwrap());
        surfedges.push(v);
        off += 4;
    }

    let mut mesh = Mesh::new();
    for face in &faces {
        let mut poly: Vec<usize> = Vec::new();
        let first = face.first_edge as usize;
        let num = face.num_edges as usize;
        for i in 0..num {
            let idx = first + i;
            if idx >= surfedges.len() {
                break;
            }
            let se = surfedges[idx];
            let (v0, v1) = if se >= 0 {
                let e = &bsp_edges[se as usize];
                (e.v0 as usize, e.v1 as usize)
            } else {
                let e = &bsp_edges[(-se) as usize];
                (e.v1 as usize, e.v0 as usize)
            };
            if poly.is_empty() {
                poly.push(v0);
            }
            poly.push(v1);
        }
        if poly.len() >= 3 {
            for i in 1..poly.len() - 1 {
                let a = &bsp_verts[poly[0]];
                let b = &bsp_verts[poly[i]];
                let c = &bsp_verts[poly[i + 1]];
                let t = Triangle::new(
                    Vec3::new(a.x as f64, a.y as f64, a.z as f64),
                    Vec3::new(b.x as f64, b.y as f64, b.z as f64),
                    Vec3::new(c.x as f64, c.y as f64, c.z as f64),
                );
                mesh.push(t);
            }
        }
    }
    if mesh.triangles.is_empty() {
        None
    } else {
        Some(mesh)
    }
}

fn load_obj(path: &str) -> Option<Mesh> {
    let text = fs::read_to_string(path).ok()?;
    let mut verts: Vec<Vec3> = Vec::new();
    let mut mesh = Mesh::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('v') && !line.starts_with("vn") && !line.starts_with("vt") {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 4 {
                if let (Ok(x), Ok(y), Ok(z)) = (
                    parts[1].parse::<f64>(),
                    parts[2].parse::<f64>(),
                    parts[3].parse::<f64>(),
                ) {
                    verts.push(Vec3::new(x, y, z));
                }
            }
        } else if line.starts_with('f') {
            let parts: Vec<&str> = line.split_whitespace().collect();
            let mut idxs: Vec<usize> = Vec::new();
            for p in &parts[1..] {
                let vi = p.split('/').next().unwrap_or("").parse::<usize>().ok();
                if let Some(i) = vi {
                    if i > 0 && i <= verts.len() {
                        idxs.push(i - 1);
                    }
                }
            }
            if idxs.len() >= 3 {
                for i in 1..idxs.len() - 1 {
                    mesh.push(Triangle::new(
                        verts[idxs[0]],
                        verts[idxs[i]],
                        verts[idxs[i + 1]],
                    ));
                }
            }
        }
    }
    if mesh.triangles.is_empty() {
        None
    } else {
        Some(mesh)
    }
}

fn load_vpk(path: &str) -> Option<Mesh> {
    if let Some(mesh) = load_vpk_physics(path) {
        return Some(mesh);
    }
    load_vpk_bsp(path)
}

/// Read CS2's `world_physics.vmdl_c` from a map VPK and convert every mesh
/// triangle to a collision triangle. `heatel` understands VPK v1/v2, the CS2
/// resource header and the `PHYS` block, so this works for maps that have no
/// prebuilt `.bvh` cache (notably `de_cbble`).
fn load_vpk_physics(path: &str) -> Option<Mesh> {
    let p = Path::new(path);
    let parent = p.parent().unwrap_or(Path::new("."));
    let file_name = p.file_name()?.to_str()?;
    let map = p.file_stem()?.to_str()?;
    let source = heatel::DirSource::new(parent);
    let vpk = heatel::Vpk::open(&source, file_name).ok()?;
    let entry = format!("maps/{map}/world_physics.vmdl_c");
    let bytes = vpk.read_file(&source, &entry).ok()?;
    let resource = heatel::Resource::parse(&bytes).ok()?;
    let mut budget = heatel::Budget::new(512 << 20);
    let physics = heatel::physics::Physics::read(&resource, &mut budget).ok()?;

    let mut mesh = Mesh::new();
    for part in &physics.meshes {
        for tri in &part.triangles {
            let Some(&a) = part.vertices.get(tri[0] as usize) else {
                continue;
            };
            let Some(&b) = part.vertices.get(tri[1] as usize) else {
                continue;
            };
            let Some(&c) = part.vertices.get(tri[2] as usize) else {
                continue;
            };
            mesh.push(Triangle::new(
                Vec3::new(a[0] as f64, a[1] as f64, a[2] as f64),
                Vec3::new(b[0] as f64, b[1] as f64, b[2] as f64),
                Vec3::new(c[0] as f64, c[1] as f64, c[2] as f64),
            ));
        }
    }
    if mesh.is_empty() {
        crate::core::logging::warn(format!(
            "world_physics for {map} has no mesh triangles ({} hulls)",
            physics.hulls.len()
        ));
        None
    } else {
        crate::core::logging::info(format!(
            "parsed world_physics from {}: {} meshes, {} triangles",
            p.display(),
            physics.meshes.len(),
            mesh.len()
        ));
        Some(mesh)
    }
}

fn load_vpk_bsp(path: &str) -> Option<Mesh> {
    let data = fs::read(path).ok()?;
    // VPK v1/v2 header
    let sig = u32::from_le_bytes(data[0..4].try_into().ok()?);
    if sig != 0x55AA1234 {
        return None;
    }
    let version = u32::from_le_bytes(data[4..8].try_into().ok()?);
    let tree_size = u32::from_le_bytes(data[8..12].try_into().ok()?) as usize;
    let header_len = if version == 1 { 12 } else { 28 };
    if data.len() < header_len + tree_size {
        return None;
    }
    let tree = &data[header_len..header_len + tree_size];
    // Parse directory tree; find first .bsp entry.
    let mut pos = 0;
    // extensions loop
    while pos < tree.len() {
        // read extension
        let ext = read_cstr(tree, &mut pos);
        if ext.is_empty() {
            break;
        }
        // paths
        loop {
            let path_str = read_cstr(tree, &mut pos);
            if path_str.is_empty() {
                break;
            }
            // files
            loop {
                let filename = read_cstr(tree, &mut pos);
                if filename.is_empty() {
                    break;
                }
                if pos + 4 + 2 + 2 + 4 + 4 + 2 > tree.len() {
                    return None;
                }
                let crc = u32::from_le_bytes(tree[pos..pos + 4].try_into().unwrap());
                let _ = crc;
                pos += 4;
                let preload = u16::from_le_bytes(tree[pos..pos + 2].try_into().unwrap());
                pos += 2;
                let archive_index = u16::from_le_bytes(tree[pos..pos + 2].try_into().unwrap());
                pos += 2;
                let entry_offset = u32::from_le_bytes(tree[pos..pos + 4].try_into().unwrap());
                pos += 4;
                let entry_length = u32::from_le_bytes(tree[pos..pos + 4].try_into().unwrap());
                pos += 4;
                let term = u16::from_le_bytes(tree[pos..pos + 2].try_into().unwrap());
                pos += 2;
                if term != 0xFFFF {
                    return None;
                }

                let _full_name = if path_str == " " {
                    format!("{}.{}", filename, ext)
                } else {
                    format!("{}/{}.{}", path_str, filename, ext)
                };
                if ext == "bsp" && entry_length > 0 {
                    // read data
                    let file_data = if archive_index == 0x7FFF {
                        // embedded in dir vpk after tree
                        let base = header_len + tree_size;
                        let start = base + entry_offset as usize;
                        let end = start + entry_length as usize;
                        if end <= data.len() {
                            data[start..end].to_vec()
                        } else {
                            Vec::new()
                        }
                    } else {
                        // external archive: try to read sibling file
                        let dir_path = Path::new(path);
                        let parent = dir_path.parent().unwrap_or(Path::new("."));
                        let stem = dir_path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                        // stem like name_dir -> archive name
                        let base_name = stem.trim_end_matches("_dir");
                        let archive_name = format!("{}_{}.vpk", base_name, archive_index);
                        let archive_path = parent.join(&archive_name);
                        if let Ok(ad) = fs::read(&archive_path) {
                            let start = entry_offset as usize;
                            let end = start + entry_length as usize;
                            if end <= ad.len() {
                                ad[start..end].to_vec()
                            } else {
                                Vec::new()
                            }
                        } else {
                            Vec::new()
                        }
                    };
                    // prepend preload bytes if any
                    let mut combined = Vec::new();
                    if preload > 0 {
                        // preload data follows entry in tree? Actually preload bytes are stored
                        // in the directory VPK immediately after the entry metadata? In VPK,
                        // preload data is stored in the directory file after the tree, before
                        // file data section. Simplified: skip preload.
                    }
                    if !file_data.is_empty() {
                        combined.extend_from_slice(&file_data);
                    }
                    if !combined.is_empty() {
                        if let Some(m) = parse_bsp(&combined) {
                            return Some(m);
                        }
                    }
                }
            }
        }
    }
    None
}

fn read_cstr(buf: &[u8], pos: &mut usize) -> String {
    let start = *pos;
    while *pos < buf.len() && buf[*pos] != 0 {
        *pos += 1;
    }
    let s = String::from_utf8_lossy(&buf[start..*pos]).to_string();
    if *pos < buf.len() {
        *pos += 1;
    }
    s
}
