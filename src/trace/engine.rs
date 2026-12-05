use crate::bvh::{traverse, BvhBuilder, BvhNode};
use crate::geometry::aabb::Vec3;
use crate::geometry::mesh::Mesh;
use crate::geometry::ray::Ray;
use crate::trace::result::{TraceHit, TraceResult, Tracer};

pub struct TraceEngine {
    pub mesh: Mesh,
    pub bvh: Option<BvhNode>,
}

impl TraceEngine {
    pub fn new(mesh: Mesh) -> Self {
        Self { mesh, bvh: None }
    }
    pub fn with_bvh(mut self, bvh: BvhNode) -> Self {
        self.bvh = Some(bvh);
        self
    }
    pub fn build_bvh(&mut self) {
        let mut b = BvhBuilder::new(&self.mesh);
        self.bvh = Some(b.build());
    }
    pub fn trace(&self, origin: Vec3, dir: Vec3, t_min: f64, t_max: f64) -> TraceResult {
        let dir = dir.normalize_or_zero();
        if let Some(bvh) = &self.bvh {
            match traverse(bvh, &self.mesh, &Ray::new(origin, dir), t_min, t_max) {
                Some((tri, t)) => {
                    let tri_data = &self.mesh.triangles[tri as usize];
                    TraceResult::Hit(TraceHit {
                        tri_index: tri,
                        t,
                        position: origin.add(dir.mul(t)),
                        normal: tri_data.normal(),
                    })
                }
                None => TraceResult::Miss,
            }
        } else {
            match self.mesh.intersect_brute(origin, dir, t_min, t_max) {
                Some((i, t)) => {
                    let tri_data = &self.mesh.triangles[i];
                    TraceResult::Hit(TraceHit {
                        tri_index: i as u32,
                        t,
                        position: origin.add(dir.mul(t)),
                        normal: tri_data.normal(),
                    })
                }
                None => TraceResult::Miss,
            }
        }
    }
    /// Visibility (wall check): true если путь свободен.
    pub fn visible(&self, from: Vec3, to: Vec3) -> bool {
        let dir = to.sub(from);
        let dist = dir.length();
        if dist < 1e-9 {
            return true;
        }
        let dir = dir.mul(1.0 / dist);
        match self.trace(from, dir, 1e-6, dist - 1e-6) {
            TraceResult::Hit(_) => false,
            TraceResult::Miss => true,
        }
    }
}

impl Tracer for TraceEngine {
    fn trace(&self, origin: Vec3, dir: Vec3, t_min: f64, t_max: f64) -> TraceResult {
        self.trace(origin, dir, t_min, t_max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::aabb::Vec3;
    use crate::geometry::mesh::Mesh;
    use crate::geometry::triangle::Triangle;
    #[test]
    fn wall_blocks() {
        let mut mesh = Mesh::new();
        mesh.push(Triangle::new(
            Vec3::new(-1.0, -1.0, 5.0),
            Vec3::new(1.0, -1.0, 5.0),
            Vec3::new(0.0, 1.0, 5.0),
        ));
        let mut eng = TraceEngine::new(mesh);
        eng.build_bvh();
        assert!(!eng.visible(Vec3::ZERO, Vec3::new(0.0, 0.0, 10.0)));
        assert!(eng.visible(Vec3::ZERO, Vec3::new(0.0, 0.0, 4.0)));
    }
}
