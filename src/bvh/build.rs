use crate::bvh::node::BvhNode;
use crate::geometry::aabb::Aabb;
use crate::geometry::aabb::Vec3;
use crate::geometry::mesh::Mesh;
use crate::geometry::triangle::Triangle;

const C_TRAV: f64 = 1.0;
const C_ISECT: f64 = 1.0;
const MAX_LEAF: usize = 4;
const BINS: usize = 12;

#[derive(Debug, Clone)]
pub struct BvhBuildConfig {
    pub max_leaf: usize,
    pub bins: usize,
}

impl Default for BvhBuildConfig {
    fn default() -> Self {
        Self {
            max_leaf: MAX_LEAF,
            bins: BINS,
        }
    }
}

pub struct BvhBuilder {
    pub config: BvhBuildConfig,
    triangles: Vec<Triangle>,
    indices: Vec<u32>,
}

impl BvhBuilder {
    pub fn new(mesh: &Mesh) -> Self {
        Self {
            config: BvhBuildConfig::default(),
            triangles: mesh.triangles.clone(),
            indices: (0..mesh.triangles.len() as u32).collect(),
        }
    }
    pub fn with_config(mut self, config: BvhBuildConfig) -> Self {
        self.config = config;
        self
    }
    pub fn build(&mut self) -> BvhNode {
        if self.indices.is_empty() {
            return BvhNode::Leaf {
                bounds: Aabb::point(Vec3::ZERO),
                tri_indices: Vec::new(),
            };
        }
        build_node(&self.triangles, &mut self.indices, &self.config)
    }
}

fn tri_aabb(tris: &[Triangle], idx: u32) -> Aabb {
    let t = &tris[idx as usize];
    Aabb::from_tri(t.v0, t.v1, t.v2)
}
fn tri_center_axis(tris: &[Triangle], idx: u32, axis: usize) -> f64 {
    let t = &tris[idx as usize];
    let c = t.center();
    match axis {
        0 => c.x,
        1 => c.y,
        _ => c.z,
    }
}

fn build_node(tris: &[Triangle], indices: &mut [u32], config: &BvhBuildConfig) -> BvhNode {
    let mut bounds = tri_aabb(tris, indices[0]);
    for &i in &indices[1..] {
        bounds = bounds.union(&tri_aabb(tris, i));
    }
    let count = indices.len();
    if count <= config.max_leaf {
        return BvhNode::Leaf {
            bounds,
            tri_indices: indices.to_vec(),
        };
    }
    let axis = bounds.longest_axis();
    let centroids: Vec<f64> = indices
        .iter()
        .map(|&i| tri_center_axis(tris, i, axis))
        .collect();
    let min_c = centroids.iter().cloned().fold(f64::INFINITY, f64::min);
    let max_c = centroids.iter().cloned().fold(f64::NEG_INFINITY, f64::max);

    if (max_c - min_c).abs() < 1e-12 {
        let mut order: Vec<usize> = (0..count).collect();
        order.sort_by(|&a, &b| {
            centroids[a]
                .partial_cmp(&centroids[b])
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut tmp = vec![0u32; count];
        for (k, &o) in order.iter().enumerate() {
            tmp[k] = indices[o];
        }
        indices.copy_from_slice(&tmp);
        let mid = count / 2;
        let (ls, rs) = indices.split_at_mut(mid);
        let left = build_node(tris, ls, config);
        let right = build_node(tris, rs, config);
        return BvhNode::Internal {
            bounds,
            left: Box::new(left),
            right: Box::new(right),
        };
    }

    let bin_size = (max_c - min_c) / config.bins as f64;
    let mut bin_counts = vec![0usize; config.bins];
    let mut bin_bounds = vec![None::<Aabb>; config.bins];
    for (k, &ci) in centroids.iter().enumerate() {
        let mut bin = ((ci - min_c) / bin_size) as usize;
        if bin >= config.bins {
            bin = config.bins - 1;
        }
        bin_counts[bin] += 1;
        let ab = tri_aabb(tris, indices[k]);
        bin_bounds[bin] = Some(match bin_bounds[bin] {
            Some(b) => b.union(&ab),
            None => ab,
        });
    }
    let sa_parent = bounds.surface_area();
    let mut best_cost = f64::INFINITY;
    let mut best_split = 1usize;
    let mut best_left_count = 0usize;
    for split in 1..config.bins {
        let mut lc = 0usize;
        let mut lb: Option<Aabb> = None;
        for b in 0..split {
            lc += bin_counts[b];
            if let Some(bb) = bin_bounds[b] {
                lb = Some(match lb {
                    Some(x) => x.union(&bb),
                    None => bb,
                });
            }
        }
        let mut rc = 0usize;
        let mut rb: Option<Aabb> = None;
        for b in split..config.bins {
            rc += bin_counts[b];
            if let Some(bb) = bin_bounds[b] {
                rb = Some(match rb {
                    Some(x) => x.union(&bb),
                    None => bb,
                });
            }
        }
        if lc == 0 || rc == 0 {
            continue;
        }
        let sa_l = lb.map(|b| b.surface_area()).unwrap_or(0.0);
        let sa_r = rb.map(|b| b.surface_area()).unwrap_or(0.0);
        let cost = C_TRAV
            + (sa_l / sa_parent) * (lc as f64) * C_ISECT
            + (sa_r / sa_parent) * (rc as f64) * C_ISECT;
        if cost < best_cost {
            best_cost = cost;
            best_split = split;
            best_left_count = lc;
        }
    }
    let leaf_cost = (count as f64) * C_ISECT;
    if best_cost >= leaf_cost || best_left_count == 0 || best_left_count == count {
        return BvhNode::Leaf {
            bounds,
            tri_indices: indices.to_vec(),
        };
    }
    let split_pos = min_c + best_split as f64 * bin_size;
    let mut left_idx: Vec<u32> = Vec::with_capacity(best_left_count);
    let mut right_idx: Vec<u32> = Vec::with_capacity(count - best_left_count);
    for (k, &ci) in centroids.iter().enumerate() {
        if ci <= split_pos && left_idx.len() < best_left_count {
            left_idx.push(indices[k]);
        } else {
            right_idx.push(indices[k]);
        }
    }
    if left_idx.is_empty() || right_idx.is_empty() {
        let mut order: Vec<usize> = (0..count).collect();
        order.sort_by(|&a, &b| {
            centroids[a]
                .partial_cmp(&centroids[b])
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut tmp = vec![0u32; count];
        for (k, &o) in order.iter().enumerate() {
            tmp[k] = indices[o];
        }
        indices.copy_from_slice(&tmp);
        let mid = count / 2;
        let (ls, rs) = indices.split_at_mut(mid);
        let left = build_node(tris, ls, config);
        let right = build_node(tris, rs, config);
        return BvhNode::Internal {
            bounds,
            left: Box::new(left),
            right: Box::new(right),
        };
    }
    let mut cursor = 0;
    for v in &left_idx {
        indices[cursor] = *v;
        cursor += 1;
    }
    for v in &right_idx {
        indices[cursor] = *v;
        cursor += 1;
    }
    let mid = left_idx.len();
    let (ls, rs) = indices.split_at_mut(mid);
    let left = build_node(tris, ls, config);
    let right = build_node(tris, rs, config);
    BvhNode::Internal {
        bounds,
        left: Box::new(left),
        right: Box::new(right),
    }
}

impl crate::geometry::mesh::Mesh {
    pub fn triangles_ref(&self) -> &[crate::geometry::triangle::Triangle] {
        &self.triangles
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::aabb::Vec3;
    use crate::geometry::mesh::Mesh;
    use crate::geometry::triangle::Triangle;
    #[test]
    fn builds_tree() {
        let mut mesh = Mesh::new();
        for i in 0..20 {
            let x = i as f64;
            mesh.push(Triangle::new(
                Vec3::new(x, 0.0, 0.0),
                Vec3::new(x + 1.0, 0.0, 0.0),
                Vec3::new(x, 1.0, 0.0),
            ));
        }
        let mut b = BvhBuilder::new(&mesh);
        let root = b.build();
        assert!(!root.is_leaf());
    }
    #[test]
    fn empty_mesh() {
        let mesh = Mesh::new();
        let mut b = BvhBuilder::new(&mesh);
        let root = b.build();
        assert!(root.is_leaf());
    }
}
