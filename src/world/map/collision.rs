use crate::world::geometry::aabb::{Aabb, Vec3};
use crate::world::geometry::mesh::Mesh;
use crate::world::geometry::triangle::Triangle;

#[derive(Debug, Clone)]
pub struct CollisionHull {
    pub triangles: Vec<Triangle>,
    pub bounds: Aabb,
}

impl CollisionHull {
    pub fn new(tris: Vec<Triangle>) -> Self {
        let mut bounds = if tris.is_empty() {
            Aabb::point(Vec3::ZERO)
        } else {
            Aabb::from_tri(tris[0].v0, tris[0].v1, tris[0].v2)
        };
        for t in &tris[1..] {
            bounds = bounds.union(&Aabb::from_tri(t.v0, t.v1, t.v2));
        }
        Self {
            triangles: tris,
            bounds,
        }
    }
    pub fn to_mesh(&self) -> Mesh {
        let mut m = Mesh::new();
        for t in &self.triangles {
            m.push(*t);
        }
        m
    }
}

#[derive(Debug, Default)]
pub struct CollisionModel {
    pub hulls: Vec<CollisionHull>,
}

impl CollisionModel {
    pub fn bounds(&self) -> Option<Aabb> {
        let mut it = self.hulls.iter();
        let first = it.next()?;
        let mut b = first.bounds;
        for h in it {
            b = b.union(&h.bounds);
        }
        Some(b)
    }
    pub fn to_mesh(&self) -> Mesh {
        let mut m = Mesh::new();
        for h in &self.hulls {
            for t in &h.triangles {
                m.push(*t);
            }
        }
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::geometry::aabb::Vec3;
    use crate::world::geometry::triangle::Triangle;
    #[test]
    fn hull_bounds() {
        let h = CollisionHull::new(vec![Triangle::new(
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        )]);
        assert!(h.bounds.surface_area() > 0.0);
    }
}
