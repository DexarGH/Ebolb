use super::aabb::Vec3;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Triangle {
    pub v0: Vec3,
    pub v1: Vec3,
    pub v2: Vec3,
}

impl Triangle {
    pub fn new(v0: Vec3, v1: Vec3, v2: Vec3) -> Self {
        Self { v0, v1, v2 }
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
