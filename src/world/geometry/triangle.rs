use super::aabb::{Aabb, Vec3};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Triangle {
    pub v0: Vec3,
    pub v1: Vec3,
    pub v2: Vec3,
    pub material: usize,
    pub shape: usize,
}

impl Triangle {
    pub fn new(v0: Vec3, v1: Vec3, v2: Vec3) -> Self {
        Self::with_material(v0, v1, v2, 0, 0)
    }
    pub fn with_material(v0: Vec3, v1: Vec3, v2: Vec3, material: usize, shape: usize) -> Self {
        Self {
            v0,
            v1,
            v2,
            material,
            shape,
        }
    }
    pub fn normal_unnormalized(&self) -> Vec3 {
        let e1 = Vec3 {
            x: self.v1.x - self.v0.x,
            y: self.v1.y - self.v0.y,
            z: self.v1.z - self.v0.z,
        };
        let e2 = Vec3 {
            x: self.v2.x - self.v0.x,
            y: self.v2.y - self.v0.y,
            z: self.v2.z - self.v0.z,
        };
        e1.cross(e2)
    }
    pub fn normal(&self) -> Vec3 {
        self.normal_unnormalized().normalize_or_zero()
    }
    pub fn aabb(&self) -> Aabb {
        Aabb::from_tri(self.v0, self.v1, self.v2)
    }
    pub fn centroid(&self) -> Vec3 {
        self.center()
    }
    pub fn ray_intersect(&self, origin: Vec3, dir: Vec3) -> Option<(f64, f64, f64)> {
        const EPSILON: f64 = 1e-6;
        let edge1 = self.v1.sub(self.v0);
        let edge2 = self.v2.sub(self.v0);
        let h = dir.cross(edge2);
        let a = edge1.dot(h);
        if a > -EPSILON && a < EPSILON {
            return None;
        }
        let f = 1.0 / a;
        let s = origin.sub(self.v0);
        let u = f * s.dot(h);
        if !(0.0..=1.0).contains(&u) {
            return None;
        }
        let q = s.cross(edge1);
        let v = f * dir.dot(q);
        if v < 0.0 || u + v > 1.0 {
            return None;
        }
        let t = f * edge2.dot(q);
        (t > EPSILON).then_some((t, u, v))
    }
    pub fn area(&self) -> f64 {
        self.normal_unnormalized().length() * 0.5
    }
    pub fn center(&self) -> Vec3 {
        Vec3 {
            x: (self.v0.x + self.v1.x + self.v2.x) / 3.0,
            y: (self.v0.y + self.v1.y + self.v2.y) / 3.0,
            z: (self.v0.z + self.v1.z + self.v2.z) / 3.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normal_unit() {
        let t = Triangle::new(
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        let n = t.normal();
        assert!((n.z - 1.0).abs() < 1e-9);
    }
}
