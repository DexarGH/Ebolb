pub use crate::world::geometry::aabb::Aabb;
use crate::world::geometry::aabb::Vec3;
pub use crate::world::geometry::triangle::Triangle;

const MAX_LEAF_COUNT: usize = 8;
const MAX_PENETRATION_DISTANCE: f64 = 90.0;
const MIN_PENETRATION_MODIFIER: f64 = 0.1;
const MIN_DAMAGE_LOSS_MODIFIER: f64 = 0.16;
const THIN_GLASS_DAMAGE_LOSS_MODIFIER: f64 = 0.05;
const THIN_GLASS_MAX_THICKNESS: f64 = 6.0;
const THICKNESS_LOSS_FACTOR: f64 = 0.3;
const THIN_SURFACE_THICKNESS: f64 = 3.0;
const HIT_MERGE_EPSILON: f64 = 0.1;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SurfaceMaterial {
    pub penetration_modifier: f64,
    pub damage_modifier: f64,
    pub surface_type: u16,
}

impl Default for SurfaceMaterial {
    fn default() -> Self {
        Self {
            penetration_modifier: 1.0,
            damage_modifier: 0.5,
            surface_type: 0,
        }
    }
}

#[repr(C)]
enum BvhNode {
    Branch {
        left: usize,
        right: usize,
        aabb: Aabb,
    },
    Leaf {
        primitives: Vec<usize>,
        aabb: Aabb,
    },
}

#[derive(Clone, Copy)]
struct MaterialHit {
    distance: f64,
    material: SurfaceMaterial,
    shape: usize,
}

fn append_shape_walls(crossings: &[MaterialHit], walls: &mut Vec<[MaterialHit; 2]>) {
    let (pairs, remainder) = crossings.as_chunks::<2>();
    walls.extend_from_slice(pairs);
    for &entry in remainder {
        walls.push([
            entry,
            MaterialHit {
                distance: entry.distance + THIN_SURFACE_THICKNESS,
                material: entry.material,
                shape: entry.shape,
            },
        ]);
    }
}

#[repr(C)]
pub struct Bvh {
    nodes: Vec<BvhNode>,
    triangles: Vec<Triangle>,
    materials: Vec<SurfaceMaterial>,
    root: Option<usize>,
}

impl Bvh {
    pub fn new() -> Self {
        Self {
            nodes: Vec::new(),
            triangles: Vec::new(),
            materials: Vec::new(),
            root: None,
        }
    }

    pub fn set(&mut self, triangles: Vec<Triangle>, materials: Vec<SurfaceMaterial>) {
        self.triangles = triangles;
        self.materials = materials;
    }

    /// Builds a BVH from the collision mesh produced by the map loader.
    ///
    /// The loader only carries geometry, so every triangle uses the default
    /// surface material.
    pub fn from_mesh(mesh: &crate::world::geometry::mesh::Mesh) -> Self {
        let triangles = mesh
            .triangles
            .iter()
            .map(|triangle| Triangle::with_material(triangle.v0, triangle.v1, triangle.v2, 0, 0))
            .collect();
        let mut bvh = Self::new();
        bvh.set(triangles, vec![SurfaceMaterial::default()]);
        bvh.build();
        bvh
    }

    pub fn all_triangles(&self) -> &[Triangle] {
        &self.triangles
    }

    pub fn surface_materials(&self) -> &[SurfaceMaterial] {
        &self.materials
    }

    pub fn material(&self, triangle: &Triangle) -> Option<&SurfaceMaterial> {
        self.materials.get(triangle.material)
    }

    #[allow(unused)]
    pub fn triangles(&self, position: &Vec3) -> Vec<&Triangle> {
        self.triangles
            .iter()
            .filter(|tri| (tri.centroid() - *position).length() < 1000.0)
            .collect()
    }

    #[allow(unused)]
    pub fn aabbs(&self, position: &Vec3) -> Vec<&Aabb> {
        self.nodes
            .iter()
            .filter_map(|node| {
                let aabb = node.aabb();
                if (aabb.centroid() - *position).length() < 1000.0 {
                    Some(aabb)
                } else {
                    None
                }
            })
            .collect()
    }

    pub fn build(&mut self) {
        if self.triangles.is_empty() {
            self.root = None;
            return;
        }

        let mut primitives: Vec<usize> = (0..self.triangles.len()).collect();
        self.nodes.clear();
        self.root = Some(self.build_recursive(&mut primitives));
    }

    fn build_recursive(&mut self, primitives: &mut [usize]) -> usize {
        if primitives.len() <= MAX_LEAF_COUNT {
            let aabb = primitives.iter().fold(Aabb::empty(), |acc, &idx| {
                acc.merge(&self.triangles[idx].aabb())
            });
            return self.create_leaf(primitives, aabb);
        }

        let centroid_bounds = primitives.iter().fold(Aabb::empty(), |mut acc, &idx| {
            acc.expand(self.triangles[idx].centroid());
            acc
        });

        let extent = centroid_bounds.max - centroid_bounds.min;
        let axis = if extent.x > extent.y && extent.x > extent.z {
            0
        } else if extent.y > extent.z {
            1
        } else {
            2
        };

        primitives.sort_by(|&a_idx, &b_idx| {
            let a_cent = self.triangles[a_idx].centroid();
            let b_cent = self.triangles[b_idx].centroid();
            a_cent[axis].partial_cmp(&b_cent[axis]).unwrap()
        });

        let mid = primitives.len() / 2;
        let (left_prims, right_prims) = primitives.split_at_mut(mid);

        let left = self.build_recursive(left_prims);
        let right = self.build_recursive(right_prims);

        let left_aabb = self.nodes[left].aabb();
        let right_aabb = self.nodes[right].aabb();
        let aabb = left_aabb.merge(right_aabb);

        self.create_internal(left, right, aabb)
    }

    fn create_leaf(&mut self, primitives: &[usize], aabb: Aabb) -> usize {
        let node = BvhNode::Leaf {
            primitives: primitives.to_vec(),
            aabb,
        };
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    fn create_internal(&mut self, left: usize, right: usize, aabb: Aabb) -> usize {
        let node = BvhNode::Branch { left, right, aabb };
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    /// Nearest triangle hit by a ray, with the unit surface normal.
    ///
    /// `direction` is normalized by the caller; `max_t` is the maximum ray
    /// distance. Used by grenade prediction, which needs the exact bounce
    /// point and plane normal rather than the boolean visibility test.
    pub fn ray_cast(&self, origin: Vec3, direction: Vec3, max_t: f64) -> Option<(f64, Vec3)> {
        if !max_t.is_finite() || max_t <= 0.0 {
            return None;
        }
        let root = self.root?;
        let mut best: Option<(f64, Vec3)> = None;
        self.nearest_hit(root, origin, direction, max_t, &mut best);
        best
    }

    fn nearest_hit(
        &self,
        node_idx: usize,
        origin: Vec3,
        direction: Vec3,
        max_t: f64,
        best: &mut Option<(f64, Vec3)>,
    ) {
        let limit = best.map_or(max_t, |(distance, _)| distance.min(max_t));
        let node = &self.nodes[node_idx];
        if !node.aabb().ray_intersect(origin, direction, limit) {
            return;
        }
        match node {
            BvhNode::Leaf { primitives, .. } => {
                for &index in primitives {
                    let triangle = &self.triangles[index];
                    let Some((distance, _, _)) = triangle.ray_intersect(origin, direction) else {
                        continue;
                    };
                    if distance > limit {
                        continue;
                    }
                    let normal = (triangle.v1 - triangle.v0)
                        .cross(triangle.v2 - triangle.v0)
                        .normalize_or_zero();
                    if normal == Vec3::ZERO {
                        continue;
                    }
                    if best.is_none_or(|(current, _)| distance < current) {
                        *best = Some((distance, normal));
                    }
                }
            }
            BvhNode::Branch { left, right, .. } => {
                self.nearest_hit(*left, origin, direction, max_t, best);
                self.nearest_hit(*right, origin, direction, max_t, best);
            }
        }
    }

    pub fn has_line_of_sight(&self, start: Vec3, end: Vec3) -> bool {
        let ray = end - start;
        let distance = ray.length();
        if !distance.is_finite() || distance <= f64::EPSILON {
            return true;
        }
        let direction = ray / distance;
        match self.root {
            None => true,
            Some(root) => !self.segment_intersect_node(root, start, direction, distance),
        }
    }

    pub fn estimate_penetration_damage(
        &self,
        start: Vec3,
        end: Vec3,
        weapon_damage: f64,
        weapon_penetration: f64,
        weapon_range: f64,
        range_modifier: f64,
    ) -> Option<f64> {
        let ray = end - start;
        let distance = ray.length();
        if !distance.is_finite() || distance <= f64::EPSILON || distance > weapon_range {
            return None;
        }
        let root = self.root?;
        let direction = ray / distance;
        let mut hits = Vec::new();
        self.collect_material_hits(root, start, direction, distance, &mut hits);

        hits.sort_by(|a, b| {
            a.shape
                .cmp(&b.shape)
                .then_with(|| a.distance.total_cmp(&b.distance))
        });

        let mut walls = Vec::<[MaterialHit; 2]>::new();
        let mut shape_crossings = Vec::<MaterialHit>::new();
        let mut current_shape = None;
        for hit in hits {
            if current_shape.is_some_and(|shape| shape != hit.shape) {
                append_shape_walls(&shape_crossings, &mut walls);
                shape_crossings.clear();
            }
            current_shape = Some(hit.shape);

            let merged = if let Some(last) = shape_crossings.last_mut() {
                if (last.distance - hit.distance).abs() <= HIT_MERGE_EPSILON {
                    last.material.penetration_modifier = last
                        .material
                        .penetration_modifier
                        .min(hit.material.penetration_modifier);
                    last.material.damage_modifier = last
                        .material
                        .damage_modifier
                        .max(hit.material.damage_modifier);
                    if last.material.surface_type != hit.material.surface_type {
                        last.material.surface_type = 0;
                    }
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if !merged {
                shape_crossings.push(hit);
            }
        }
        append_shape_walls(&shape_crossings, &mut walls);
        walls.sort_by(|a, b| a[0].distance.total_cmp(&b[0].distance));

        const WALL_MERGE_GAP: f64 = 4.0;
        let mut merged_walls = Vec::<[MaterialHit; 2]>::new();
        for wall in walls {
            let merge = if let Some(last) = merged_walls.last_mut() {
                wall[0].distance <= last[1].distance + WALL_MERGE_GAP
            } else {
                false
            };
            if merge {
                let last = merged_walls.last_mut().unwrap();
                if wall[1].distance > last[1].distance {
                    last[1] = wall[1];
                }
                if wall[0].material.penetration_modifier < MIN_PENETRATION_MODIFIER
                    || wall[1].material.penetration_modifier < MIN_PENETRATION_MODIFIER
                {
                    last[0].material.penetration_modifier = 0.0;
                    last[1].material.penetration_modifier = 0.0;
                }
                continue;
            }
            merged_walls.push(wall);
        }
        let walls = merged_walls;

        if weapon_damage <= 0.0 || weapon_penetration <= 0.0 || range_modifier <= 0.0 {
            return None;
        }
        if walls.is_empty() && !self.has_line_of_sight(start, end) {
            return None;
        }

        let mut damage = weapon_damage;
        let mut previous_distance = 0.0;
        for (wall_index, wall) in walls.iter().enumerate() {
            if wall_index >= 5 {
                return None;
            }
            let entry = wall[0];
            let exit = wall[1];
            let thickness = (exit.distance - entry.distance).max(0.0);

            if thickness > MAX_PENETRATION_DISTANCE {
                return None;
            }

            let surface_type = entry.material.surface_type;
            let same_surface_type = surface_type == exit.material.surface_type;
            let mut penetration_modifier =
                (entry.material.penetration_modifier + exit.material.penetration_modifier) * 0.5;
            let mut damage_loss_modifier =
                ((entry.material.damage_modifier + exit.material.damage_modifier) * 0.5)
                    .max(MIN_DAMAGE_LOSS_MODIFIER);
            if same_surface_type {
                match surface_type as u8 {
                    b'U' | b'W' => penetration_modifier = 3.0,
                    b'L' => penetration_modifier = 2.0,
                    b'G' | b'Y' if thickness < THIN_GLASS_MAX_THICKNESS => {
                        penetration_modifier = 3.0;
                        damage_loss_modifier = THIN_GLASS_DAMAGE_LOSS_MODIFIER;
                    }
                    _ => {}
                }
            }
            if entry.material.penetration_modifier < MIN_PENETRATION_MODIFIER
                || exit.material.penetration_modifier < MIN_PENETRATION_MODIFIER
                || penetration_modifier < MIN_PENETRATION_MODIFIER
                || !penetration_modifier.is_finite()
            {
                return None;
            }

            damage *= range_modifier.powf((entry.distance - previous_distance) / 500.0);
            let inverse_penetration_modifier = 1.0 / penetration_modifier;
            let penetration_loss =
                (3.0 / weapon_penetration * 1.25) * (inverse_penetration_modifier * 3.0);
            let thickness_loss = thickness * inverse_penetration_modifier * THICKNESS_LOSS_FACTOR;
            let damage_loss =
                (damage * damage_loss_modifier + penetration_loss + thickness_loss).max(0.0);
            damage -= damage_loss;
            if damage <= 0.0 {
                return None;
            }
            damage *= range_modifier.powf(thickness / 500.0);
            previous_distance = exit.distance;
        }

        damage *= range_modifier.powf((distance - previous_distance) / 500.0);
        (damage > 0.0).then_some(damage)
    }

    fn collect_material_hits(
        &self,
        node_idx: usize,
        origin: Vec3,
        direction: Vec3,
        max_t: f64,
        hits: &mut Vec<MaterialHit>,
    ) {
        let node = &self.nodes[node_idx];
        if !node.aabb().ray_intersect(origin, direction, max_t) {
            return;
        }
        match node {
            BvhNode::Leaf { primitives, .. } => {
                for &index in primitives {
                    let triangle = &self.triangles[index];
                    if let Some((distance, _, _)) = triangle.ray_intersect(origin, direction) {
                        if distance <= max_t {
                            hits.push(MaterialHit {
                                distance,
                                material: self
                                    .materials
                                    .get(triangle.material)
                                    .copied()
                                    .unwrap_or_default(),
                                shape: triangle.shape,
                            });
                        }
                    }
                }
            }
            BvhNode::Branch { left, right, .. } => {
                self.collect_material_hits(*left, origin, direction, max_t, hits);
                self.collect_material_hits(*right, origin, direction, max_t, hits);
            }
        }
    }

    fn segment_intersect_node(
        &self,
        node_idx: usize,
        origin: Vec3,
        direction: Vec3,
        max_t: f64,
    ) -> bool {
        let node = &self.nodes[node_idx];
        if !node.aabb().ray_intersect(origin, direction, max_t) {
            return false;
        }
        match node {
            BvhNode::Leaf { primitives, .. } => {
                for &idx in primitives {
                    if let Some((t, _, _)) = self.triangles[idx].ray_intersect(origin, direction) {
                        if t >= 0.0 && t <= max_t {
                            return true;
                        }
                    }
                }
                false
            }
            BvhNode::Branch { left, right, .. } => {
                self.segment_intersect_node(*left, origin, direction, max_t)
                    || self.segment_intersect_node(*right, origin, direction, max_t)
            }
        }
    }

    #[allow(unused)]
    pub fn triangles_near(&self, position: Vec3, radius: f64) -> Vec<&Triangle> {
        let mut result = Vec::new();
        if let Some(root) = self.root {
            self.collect_triangles_near(root, position, radius, &mut result);
        }
        result
    }

    #[allow(unused)]
    pub fn aabbs_near(&self, position: Vec3, radius: f64) -> Vec<&Aabb> {
        let mut result = Vec::new();
        if let Some(root) = self.root {
            self.collect_aabbs_near(root, position, radius, &mut result);
        }
        result
    }

    #[allow(unused)]
    fn collect_triangles_near<'a>(
        &'a self,
        node_idx: usize,
        position: Vec3,
        radius: f64,
        result: &mut Vec<&'a Triangle>,
    ) {
        let node = &self.nodes[node_idx];
        let aabb = node.aabb();

        if !self.sphere_aabb_intersect(position, radius, aabb) {
            return;
        }

        match node {
            BvhNode::Leaf { primitives, .. } => {
                for &idx in primitives {
                    let tri = &self.triangles[idx];
                    if (tri.centroid() - position).length() <= radius {
                        result.push(tri);
                    }
                }
            }
            BvhNode::Branch { left, right, .. } => {
                self.collect_triangles_near(*left, position, radius, result);
                self.collect_triangles_near(*right, position, radius, result);
            }
        }
    }

    #[allow(unused)]
    fn collect_aabbs_near<'a>(
        &'a self,
        node_idx: usize,
        position: Vec3,
        radius: f64,
        result: &mut Vec<&'a Aabb>,
    ) {
        let node = &self.nodes[node_idx];
        let aabb = node.aabb();

        if !self.sphere_aabb_intersect(position, radius, aabb) {
            return;
        }

        if (aabb.centroid() - position).length() <= radius {
            result.push(aabb);
        }

        if let BvhNode::Branch { left, right, .. } = node {
            self.collect_aabbs_near(*left, position, radius, result);
            self.collect_aabbs_near(*right, position, radius, result);
        }
    }

    #[allow(unused)]
    fn sphere_aabb_intersect(&self, sphere_center: Vec3, sphere_radius: f64, aabb: &Aabb) -> bool {
        let closest_point = sphere_center.clamp(aabb.min, aabb.max);
        let distance_sq = (sphere_center - closest_point).length_squared();
        distance_sq <= sphere_radius * sphere_radius
    }
}

impl BvhNode {
    fn aabb(&self) -> &Aabb {
        match self {
            BvhNode::Branch { aabb, .. } => aabb,
            BvhNode::Leaf { aabb, .. } => aabb,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::geometry::{
        aabb::Vec3 as GeoVec3, mesh::Mesh, triangle::Triangle as GeoTriangle,
    };

    #[test]
    fn mesh_conversion_blocks_walls() {
        let mut mesh = Mesh::new();
        mesh.push(GeoTriangle::new(
            GeoVec3::new(-1.0, -1.0, 5.0),
            GeoVec3::new(1.0, -1.0, 5.0),
            GeoVec3::new(0.0, 1.0, 5.0),
        ));

        let bvh = Bvh::from_mesh(&mesh);
        assert!(!bvh.has_line_of_sight(Vec3::ZERO, Vec3::new(0.0, 0.0, 10.0)));
        assert!(bvh.has_line_of_sight(Vec3::ZERO, Vec3::new(0.0, 0.0, 4.0)));
    }
}
