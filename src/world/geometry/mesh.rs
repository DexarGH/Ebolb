use super::aabb::{Aabb, Vec3};
use super::triangle::Triangle;

#[derive(Debug, Clone, Default)]
pub struct Mesh {
    pub triangles: Vec<Triangle>,
}

impl Mesh {
    pub fn new() -> Self {
        Self {
            triangles: Vec::new(),
        }
    }
    pub fn push(&mut self, t: Triangle) {
        self.triangles.push(t);
    }
    pub fn len(&self) -> usize {
        self.triangles.len()
    }
    pub fn is_empty(&self) -> bool {
        self.triangles.is_empty()
    }
    pub fn bounds(&self) -> Option<Aabb> {
        if self.triangles.is_empty() {
            return None;
        }
        let mut a = Aabb::from_tri(
            self.triangles[0].v0,
            self.triangles[0].v1,
            self.triangles[0].v2,
        );
        for t in &self.triangles[1..] {
            a = a.union(&Aabb::from_tri(t.v0, t.v1, t.v2));
        }
        Some(a)
    }
    pub fn intersect_brute(
        &self,
        origin: Vec3,
        dir: Vec3,
        t_min: f64,
        t_max: f64,
    ) -> Option<(usize, f64)> {
        let mut best: Option<(usize, f64)> = None;
        for (i, t) in self.triangles.iter().enumerate() {
            if let Some(hit_t) = ray_triangle(origin, dir, t, t_min, t_max) {
                if best.map_or(true, |(_, bt)| hit_t < bt) {
                    best = Some((i, hit_t));
                }
            }
        }
        best.filter(|(_, t)| *t <= t_max && *t >= t_min)
    }
}

pub fn ray_triangle(
    origin: Vec3,
    dir: Vec3,
    tri: &Triangle,
    t_min: f64,
    t_max: f64,
) -> Option<f64> {
    let eps = 1e-9;
    let e1 = Vec3 {
        x: tri.v1.x - tri.v0.x,
        y: tri.v1.y - tri.v0.y,
        z: tri.v1.z - tri.v0.z,
    };
    let e2 = Vec3 {
        x: tri.v2.x - tri.v0.x,
        y: tri.v2.y - tri.v0.y,
        z: tri.v2.z - tri.v0.z,
    };
    let p = dir.cross(e2);
    let det = e1.dot(p);
    if det.abs() < eps {
        return None;
    }
    let inv_det = 1.0 / det;
    let t_vec = origin.sub(tri.v0);
    let u = t_vec.dot(p) * inv_det;
    if u < 0.0 || u > 1.0 {
        return None;
    }
    let q = t_vec.cross(e1);
    let v = dir.dot(q) * inv_det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(q) * inv_det;
    if t >= t_min && t <= t_max {
        Some(t)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hit_front() {
        let tri = Triangle::new(
            Vec3::new(0.0, 0.0, 5.0),
            Vec3::new(1.0, 0.0, 5.0),
            Vec3::new(0.0, 1.0, 5.0),
        );
        let t = ray_triangle(Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0), &tri, 0.0, 100.0);
        assert!(t.is_some());
        assert!((t.unwrap() - 5.0).abs() < 1e-9);
    }
    #[test]
    fn miss_parallel() {
        let tri = Triangle::new(
            Vec3::new(0.0, 0.0, 5.0),
            Vec3::new(1.0, 0.0, 5.0),
            Vec3::new(0.0, 1.0, 5.0),
        );
        let t = ray_triangle(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), &tri, 0.0, 100.0);
        assert!(t.is_none());
    }
}
