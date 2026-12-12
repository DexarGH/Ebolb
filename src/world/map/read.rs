//! Reads the live collision BVH from the game's physics world.
//!
//! This mirrors deadlocked's `cs2/bvh.rs`: the engine already keeps every
//! collidable shape (brushes, displacements, prop physics) in `VPhysWorld`, so
//! walking it gives the real collision geometry instead of the visual `.bsp`
//! faces. Visual faces miss displacements, prop physics and use different
//! materials, which is exactly what let the aimbot shoot through walls.

use std::collections::HashSet;
use std::mem::size_of;

use glam::Vec3;

use crate::core::build::CLIENT_MODULE;
use crate::core::pattern::{self, PatternSpec, Resolved};
use crate::core::platform;
use crate::cs2::schema::{self, PhysicsOffsets};
use crate::world::bvh::{Bvh, SurfaceMaterial, Triangle};
use crate::world::geometry::aabb::Vec3 as GeoVec3;

const MAX_VECTOR_ITEMS: usize = 2_000_000;
const MAX_NODES: i32 = 0x100000;
const BODY_STRIDE: usize = 88;

/// `vphys_world` global: `lea r14, [rip+disp]; mov rdi, [r14]` (scan_ptr).
pub const VPHYS_WORLD: PatternSpec =
    PatternSpec::new("4C 8D 35 ? ? ? ? 49 8B 3E E8 ? ? ? ? 48 89 C2")
        .add(3)
        .abs(4)
        .get();

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct UtlVector {
    count: i32,
    _pad: i32,
    data: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct OuterNode {
    _pad1: [u8; 12],
    left: i32,
    _pad2: [u8; 12],
    right: i32,
    _pad3: [u8; 8],
    shape: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct HalfEdge {
    next: u8,
    _twin: u8,
    origin: u8,
    _face: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Tri {
    idx: [i32; 3],
}

/// Reads the physics world and builds a BVH. Returns `None` before the map is
/// loaded, when a signature no longer matches, or when the schema moved.
pub fn read_bvh() -> Option<Bvh> {
    let offsets = schema::resolve_physics_offsets();
    let Some(client) = platform::find_module(CLIENT_MODULE) else {
        crate::core::logging::debug("read_bvh: client module not found");
        return None;
    };
    let world = match pattern::resolve(&client, &VPHYS_WORLD) {
        Ok(Resolved::Address(address)) if address != 0 => address,
        _ => {
            crate::core::logging::debug("read_bvh: vphys_world signature did not resolve");
            return None;
        }
    };

    let reader = Reader::new();
    let Some(inner) = reader.pointer(world + 0x30) else {
        crate::core::logging::debug(format!("read_bvh: world {world:#x} has no +0x30 pointer"));
        return None;
    };
    let Some(bodies) = reader.pointer(inner + 0x118) else {
        crate::core::logging::debug(format!("read_bvh: inner {inner:#x} has no +0x118 pointer"));
        return None;
    };
    let Some(body_count) = reader.read::<i32>(bodies + 0x268) else {
        crate::core::logging::debug(format!("read_bvh: bodies {bodies:#x} has no +0x268 count"));
        return None;
    };
    if body_count <= 0 {
        crate::core::logging::debug(format!("read_bvh: body count is {body_count}"));
        return None;
    }

    let mut triangles = Vec::new();
    let mut seen_shapes = HashSet::new();
    let mut kept_bodies = 0usize;
    let mut shapes = 0usize;
    for body_index in 0..body_count as usize {
        let Some(body) = bodies.checked_add(body_index.checked_mul(BODY_STRIDE)?) else {
            break;
        };
        if reader.read::<u32>(body + 0x40).unwrap_or(0) != 2 {
            continue;
        }
        kept_bodies += 1;

        let root: i32 = match reader.read(body) {
            Some(root) => root,
            None => continue,
        };
        let Some(nodes_ptr) = reader.pointer(body + 0x18) else {
            continue;
        };
        let count_a: i32 = reader.read(body + 0x08).unwrap_or(0);
        let count_b: i32 = reader.read(body + 0x10).unwrap_or(0);
        let node_count = count_a.max(count_b);
        if node_count <= 0 || node_count > MAX_NODES || root < 0 || root >= node_count {
            continue;
        }

        let nodes: Vec<OuterNode> = match reader.vector_at(nodes_ptr, node_count as usize) {
            Some(nodes) => nodes,
            None => continue,
        };

        let mut leaves = Vec::with_capacity(256);
        let mut stack = Vec::with_capacity(128);
        stack.push(root);
        while let Some(index) = stack.pop() {
            if index < 0 || index >= node_count {
                continue;
            }
            let node = nodes[index as usize];
            if node.left == -1 && node.right == -1 && node.shape != 0 {
                leaves.push(node.shape);
            }
            if node.left != -1 {
                stack.push(node.left);
            }
            if node.right != -1 {
                stack.push(node.right);
            }
        }

        for shape in leaves {
            shapes += 1;
            if seen_shapes.insert(shape) {
                process_shape(&reader, shape, offsets, &mut triangles);
            }
        }
    }

    if triangles.is_empty() {
        crate::core::logging::debug(format!(
            "read_bvh: {body_count} bodies, {kept_bodies} collision bodies, {shapes} leaves, no triangles"
        ));
        return None;
    }

    crate::core::logging::debug(format!(
        "read_bvh: {body_count} bodies, {kept_bodies} collision bodies, {shapes} leaves, {} triangles, offsets {:?}",
        triangles.len(),
        offsets
    ));
    let mut bvh = Bvh::new();
    bvh.set(triangles, vec![SurfaceMaterial::default()]);
    bvh.build();
    Some(bvh)
}

fn process_shape(
    reader: &Reader,
    shape: usize,
    offsets: PhysicsOffsets,
    triangles: &mut Vec<Triangle>,
) {
    let interacts_as: u64 = reader.read(shape + 0x50).unwrap_or(0);
    if interacts_as & 0xffff == 0 || interacts_as == 0x40000008 || interacts_as == 0x40000030 {
        return;
    }

    let shape_id = triangles.len();
    match rtti_name(reader, shape).as_str() {
        "12CRnMeshShape" => process_mesh(reader, shape, offsets, shape_id, triangles),
        "12CRnHullShape" => process_hull(reader, shape, offsets, shape_id, triangles),
        _ => {}
    }
}

fn process_mesh(
    reader: &Reader,
    shape: usize,
    offsets: PhysicsOffsets,
    shape_id: usize,
    triangles: &mut Vec<Triangle>,
) {
    let Some(mesh) = reader.pointer(shape + 0xC0) else {
        return;
    };
    let Some(vertices) = reader.vector::<Vec3>(
        mesh.checked_add(offsets.mesh_vertices as usize)
            .unwrap_or(0),
    ) else {
        return;
    };
    let Some(indices) = reader.vector::<Tri>(
        mesh.checked_add(offsets.mesh_triangles as usize)
            .unwrap_or(0),
    ) else {
        return;
    };

    for triangle in indices {
        let [a, b, c] = triangle.idx;
        if a < 0 || b < 0 || c < 0 {
            continue;
        }
        let (Some(&v0), Some(&v1), Some(&v2)) = (
            vertices.get(a as usize),
            vertices.get(b as usize),
            vertices.get(c as usize),
        ) else {
            continue;
        };
        if (v1 - v0).cross(v2 - v0).length_squared() <= f32::EPSILON {
            continue;
        }
        triangles.push(Triangle::with_material(
            GeoVec3::new(v0.x as f64, v0.y as f64, v0.z as f64),
            GeoVec3::new(v1.x as f64, v1.y as f64, v1.z as f64),
            GeoVec3::new(v2.x as f64, v2.y as f64, v2.z as f64),
            0,
            shape_id,
        ));
    }
}

fn process_hull(
    reader: &Reader,
    shape: usize,
    offsets: PhysicsOffsets,
    shape_id: usize,
    triangles: &mut Vec<Triangle>,
) {
    let Some(hull) = reader.pointer(shape + 0xB8) else {
        return;
    };
    let raw_scale: f32 = reader.read(shape + 0xB4).unwrap_or(1.0);
    let scale = if raw_scale.is_finite() && raw_scale > 0.0 {
        raw_scale
    } else {
        1.0
    };

    let Some(vertices) = reader.vector::<Vec3>(
        hull.checked_add(offsets.hull_vertices as usize)
            .unwrap_or(0),
    ) else {
        return;
    };
    let Some(edges) =
        reader.vector::<HalfEdge>(hull.checked_add(offsets.hull_edges as usize).unwrap_or(0))
    else {
        return;
    };
    let Some(faces) =
        reader.vector::<u8>(hull.checked_add(offsets.hull_faces as usize).unwrap_or(0))
    else {
        return;
    };

    for &face_start in &faces {
        let start = face_start as usize;
        let mut current = start;
        let mut face_vertices = Vec::new();
        let mut closed = false;

        for _ in 0..edges.len().min(64) {
            if current >= edges.len() {
                break;
            }
            let edge = edges[current];
            let vertex = edge.origin as usize;
            if vertex >= vertices.len() {
                face_vertices.clear();
                break;
            }
            face_vertices.push(vertices[vertex] * scale);
            current = edge.next as usize;
            if current == start {
                closed = true;
                break;
            }
        }
        if !closed || face_vertices.len() < 3 {
            continue;
        }
        for index in 1..face_vertices.len() - 1 {
            let (v0, v1, v2) = (
                face_vertices[0],
                face_vertices[index],
                face_vertices[index + 1],
            );
            if (v1 - v0).cross(v2 - v0).length_squared() > f32::EPSILON {
                triangles.push(Triangle::with_material(
                    GeoVec3::new(v0.x as f64, v0.y as f64, v0.z as f64),
                    GeoVec3::new(v1.x as f64, v1.y as f64, v1.z as f64),
                    GeoVec3::new(v2.x as f64, v2.y as f64, v2.z as f64),
                    0,
                    shape_id,
                ));
            }
        }
    }
}

fn rtti_name(reader: &Reader, object: usize) -> String {
    let Some(vtable) = reader.pointer(object) else {
        return String::new();
    };
    let Some(rtti) = reader.pointer(vtable.wrapping_sub(0x08)) else {
        return String::new();
    };
    let Some(name) = reader.pointer(rtti + 0x08) else {
        return String::new();
    };
    reader.string(name).unwrap_or_default()
}

struct Reader {
    ranges: std::sync::Arc<Vec<(usize, usize)>>,
}

impl Reader {
    fn new() -> Self {
        Self {
            ranges: platform::readable_ranges(),
        }
    }

    fn read<T: Copy>(&self, address: usize) -> Option<T> {
        if address == 0 || !platform::contains_readable(&self.ranges, address, size_of::<T>()) {
            return None;
        }
        unsafe { platform::read::<T>(address) }
    }

    fn pointer(&self, address: usize) -> Option<usize> {
        self.read::<usize>(address).filter(|value| *value != 0)
    }

    fn vector<T: Copy>(&self, address: usize) -> Option<Vec<T>> {
        if address == 0 {
            return None;
        }
        let vector = self.read::<UtlVector>(address)?;
        if vector.count < 0 || vector.count as usize > MAX_VECTOR_ITEMS {
            return None;
        }
        let count = vector.count as usize;
        if count == 0 {
            return Some(Vec::new());
        }
        self.vector_at(vector.data, count)
    }

    fn vector_at<T: Copy>(&self, data: usize, count: usize) -> Option<Vec<T>> {
        if data == 0 || count > MAX_VECTOR_ITEMS {
            return None;
        }
        let bytes = count.checked_mul(size_of::<T>())?;
        if !platform::contains_readable(&self.ranges, data, bytes) {
            return None;
        }
        let mut values = Vec::with_capacity(count);
        for index in 0..count {
            let address = data.checked_add(index.checked_mul(size_of::<T>())?)?;
            values.push(unsafe { platform::read::<T>(address)? });
        }
        Some(values)
    }

    fn string(&self, address: usize) -> Option<String> {
        let mut bytes = Vec::with_capacity(32);
        for index in 0..256 {
            let current = address.checked_add(index)?;
            let byte = self.read::<u8>(current)?;
            if byte == 0 {
                break;
            }
            bytes.push(byte);
        }
        (!bytes.is_empty()).then(|| String::from_utf8_lossy(&bytes).into_owned())
    }
}
