use crate::geometry::aabb::{Aabb, Vec3};

pub struct RayBatch4 {
    pub origins: [Vec3; 4],
    pub dirs: [Vec3; 4],
}

pub fn ray_aabb_x4(aabb: &Aabb, batch: &RayBatch4, t_max: f64) -> [Option<(f64, f64)>; 4] {
    let mut out = [None; 4];
    for i in 0..4 {
        out[i] = aabb.intersect_ray(batch.origins[i], batch.dirs[i], t_max);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::aabb::Vec3;
    #[test]
    fn batch_hits() {
        let aabb = Aabb::new(Vec3::splat(-1.0), Vec3::splat(1.0));
        let batch = RayBatch4 {
            origins: [
                Vec3::new(-5.0, 0.0, 0.0),
                Vec3::new(0.0, 5.0, 0.0),
                Vec3::ZERO,
                Vec3::new(0.0, 0.0, -5.0),
            ],
            dirs: [
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, -1.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
            ],
        };
        let res = ray_aabb_x4(&aabb, &batch, 100.0);
        assert!(res[0].is_some() && res[1].is_some() && res[2].is_some() && res[3].is_some());
    }
}
