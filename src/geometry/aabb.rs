//! AABB — ось-выровненный ограничивающий параллелепипед (std only).

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vec3 {
    pub const ZERO: Vec3 = Vec3 {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };
    pub fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }
    pub fn min(self, o: Vec3) -> Vec3 {
        Vec3 {
            x: self.x.min(o.x),
            y: self.y.min(o.y),
            z: self.z.min(o.z),
        }
    }
    pub fn max(self, o: Vec3) -> Vec3 {
        Vec3 {
            x: self.x.max(o.x),
            y: self.y.max(o.y),
            z: self.z.max(o.z),
        }
    }
    pub fn add(self, o: Vec3) -> Vec3 {
        Vec3 {
            x: self.x + o.x,
            y: self.y + o.y,
            z: self.z + o.z,
        }
    }
    pub fn sub(self, o: Vec3) -> Vec3 {
        Vec3 {
            x: self.x - o.x,
            y: self.y - o.y,
            z: self.z - o.z,
        }
    }
    pub fn mul(self, s: f64) -> Vec3 {
        Vec3 {
            x: self.x * s,
            y: self.y * s,
            z: self.z * s,
        }
    }
    pub fn div(self, s: f64) -> Vec3 {
        Vec3 {
            x: self.x / s,
            y: self.y / s,
            z: self.z / s,
        }
    }
    pub fn dot(self, o: Vec3) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    pub fn cross(self, o: Vec3) -> Vec3 {
        Vec3 {
            x: self.y * o.z - self.z * o.y,
            y: self.z * o.x - self.x * o.z,
            z: self.x * o.y - self.y * o.x,
        }
    }
    pub fn length(self) -> f64 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }
    pub fn normalize(self) -> Vec3 {
        let l = self.length();
        if l == 0.0 {
            self
        } else {
            self.mul(1.0 / l)
        }
    }
    pub fn normalize_or_zero(self) -> Vec3 {
        let l = self.length();
        if l == 0.0 {
            Vec3::ZERO
        } else {
            self.mul(1.0 / l)
        }
    }
    pub fn splat(v: f64) -> Vec3 {
        Vec3 { x: v, y: v, z: v }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub fn new(min: Vec3, max: Vec3) -> Self {
        Self { min, max }
    }
    pub fn point(p: Vec3) -> Self {
        Self { min: p, max: p }
    }
    pub fn from_tri(a: Vec3, b: Vec3, c: Vec3) -> Self {
        Self {
            min: a.min(b).min(c),
            max: a.max(b).max(c),
        }
    }
    pub fn union(&self, other: &Aabb) -> Aabb {
        Aabb {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }
    pub fn center(&self) -> Vec3 {
        self.min.add(self.max).mul(0.5)
    }
    pub fn extent(&self) -> Vec3 {
        self.max.sub(self.min)
    }
    pub fn longest_axis(&self) -> usize {
        let e = self.extent();
        if e.x >= e.y && e.x >= e.z {
            0
        } else if e.y >= e.z {
            1
        } else {
            2
        }
    }
    pub fn surface_area(&self) -> f64 {
        let e = self.extent();
        2.0 * (e.x * e.y + e.x * e.z + e.y * e.z)
    }
    pub fn volume(&self) -> f64 {
        let e = self.extent();
        e.x * e.y * e.z
    }
    pub fn intersect_ray(&self, origin: Vec3, dir: Vec3, t_max: f64) -> Option<(f64, f64)> {
        let inv = Vec3 {
            x: if dir.x == 0.0 {
                f64::INFINITY.copysign(dir.x)
            } else {
                1.0 / dir.x
            },
            y: if dir.y == 0.0 {
                f64::INFINITY.copysign(dir.y)
            } else {
                1.0 / dir.y
            },
            z: if dir.z == 0.0 {
                f64::INFINITY.copysign(dir.z)
            } else {
                1.0 / dir.z
            },
        };
        let t1 = Vec3 {
            x: (self.min.x - origin.x) * inv.x,
            y: (self.min.y - origin.y) * inv.y,
            z: (self.min.z - origin.z) * inv.z,
        };
        let t2 = Vec3 {
            x: (self.max.x - origin.x) * inv.x,
            y: (self.max.y - origin.y) * inv.y,
            z: (self.max.z - origin.z) * inv.z,
        };
        let tmin_axis = Vec3 {
            x: t1.x.min(t2.x),
            y: t1.y.min(t2.y),
            z: t1.z.min(t2.z),
        };
        let tmax_axis = Vec3 {
            x: t1.x.max(t2.x),
            y: t1.y.max(t2.y),
            z: t1.z.max(t2.z),
        };
        let mut tmin = tmin_axis.x.max(tmin_axis.y).max(tmin_axis.z);
        let mut tmax = tmax_axis.x.min(tmax_axis.y).min(tmax_axis.z);
        if tmax < tmin.max(0.0) {
            return None;
        }
        if tmin > t_max {
            return None;
        }
        if tmax < 0.0 {
            return None;
        }
        if tmin < 0.0 {
            tmin = 0.0;
        }
        if tmax > t_max {
            tmax = t_max;
        }
        Some((tmin, tmax))
    }
    pub fn contains_point(&self, p: Vec3) -> bool {
        p.x >= self.min.x
            && p.x <= self.max.x
            && p.y >= self.min.y
            && p.y <= self.max.y
            && p.z >= self.min.z
            && p.z <= self.max.z
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ray_hits_center() {
        let aabb = Aabb::new(Vec3::new(-1.0, -1.0, -1.0), Vec3::new(1.0, 1.0, 1.0));
        let r = aabb.intersect_ray(Vec3::new(-5.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), 100.0);
        assert!(r.is_some());
        let (tmin, tmax) = r.unwrap();
        assert!((tmin - 4.0).abs() < 1e-9);
        assert!((tmax - 6.0).abs() < 1e-9);
    }
    #[test]
    fn ray_misses() {
        let aabb = Aabb::new(Vec3::new(-1.0, -1.0, -1.0), Vec3::new(1.0, 1.0, 1.0));
        let r = aabb.intersect_ray(Vec3::new(0.0, 5.0, 0.0), Vec3::new(1.0, 0.0, 0.0), 100.0);
        assert!(r.is_none());
    }
    #[test]
    fn surface_area_cube() {
        let aabb = Aabb::new(Vec3::ZERO, Vec3::splat(2.0));
        assert!((aabb.surface_area() - 24.0).abs() < 1e-9);
    }
}
