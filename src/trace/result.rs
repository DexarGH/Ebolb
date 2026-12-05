use crate::geometry::aabb::Aabb;
use crate::geometry::aabb::Vec3;

#[derive(Debug, Clone, Copy)]
pub struct TraceHit {
    pub tri_index: u32,
    pub t: f64,
    pub position: Vec3,
    pub normal: Vec3,
}

#[derive(Debug, Clone, Copy)]
pub enum TraceResult {
    Hit(TraceHit),
    Miss,
}

impl TraceResult {
    pub fn is_hit(&self) -> bool {
        matches!(self, TraceResult::Hit(_))
    }
    pub fn t(&self) -> Option<f64> {
        match self {
            TraceResult::Hit(h) => Some(h.t),
            TraceResult::Miss => None,
        }
    }
}

pub trait Tracer {
    fn trace(&self, origin: Vec3, dir: Vec3, t_min: f64, t_max: f64) -> TraceResult;
}

impl Tracer for Aabb {
    fn trace(&self, origin: Vec3, dir: Vec3, t_min: f64, t_max: f64) -> TraceResult {
        match self.intersect_ray(origin, dir, t_max) {
            Some((t, _)) if t >= t_min => TraceResult::Hit(TraceHit {
                tri_index: 0,
                t,
                position: origin.add(dir.mul(t)),
                normal: Vec3::ZERO,
            }),
            _ => TraceResult::Miss,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::aabb::{Aabb, Vec3};
    #[test]
    fn miss() {
        let a = Aabb::new(Vec3::splat(-1.0), Vec3::splat(1.0));
        let r = a.trace(
            Vec3::new(5.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            0.0,
            100.0,
        );
        assert!(!r.is_hit());
    }
}
