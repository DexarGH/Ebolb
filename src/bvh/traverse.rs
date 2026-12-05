use crate::bvh::node::BvhNode;
use crate::geometry::aabb::Vec3;
use crate::geometry::mesh::{ray_triangle, Mesh};
use crate::geometry::ray::Ray;

pub fn traverse(
    root: &BvhNode,
    mesh: &Mesh,
    ray: &Ray,
    t_min: f64,
    t_max: f64,
) -> Option<(u32, f64)> {
    let mut best_t = t_max;
    let mut best_tri: Option<u32> = None;
    traverse_rec(
        root,
        mesh,
        ray.origin,
        ray.dir,
        t_min,
        &mut best_t,
        &mut best_tri,
    );
    best_tri.map(|i| (i, best_t))
}

fn traverse_rec(
    node: &BvhNode,
    mesh: &Mesh,
    origin: Vec3,
    dir: Vec3,
    t_min: f64,
    best_t: &mut f64,
    best_tri: &mut Option<u32>,
) {
    let ab = node.bounds();
    match ab.intersect_ray(origin, dir, *best_t) {
        Some((tmin, _)) => {
            if tmin > *best_t {
                return;
            }
        }
        None => return,
    }
    match node {
        BvhNode::Leaf { tri_indices, .. } => {
            for &ti in tri_indices {
                let tri = &mesh.triangles[ti as usize];
                if let Some(t) = ray_triangle(origin, dir, tri, t_min, *best_t) {
                    if t < *best_t {
                        *best_t = t;
                        *best_tri = Some(ti);
                    }
                }
            }
        }
        BvhNode::Internal { left, right, .. } => {
            let left_tmin = left
                .bounds()
                .intersect_ray(origin, dir, *best_t)
                .map(|(t, _)| t)
                .unwrap_or(f64::INFINITY);
            let right_tmin = right
                .bounds()
                .intersect_ray(origin, dir, *best_t)
                .map(|(t, _)| t)
                .unwrap_or(f64::INFINITY);
            if left_tmin <= right_tmin {
                traverse_rec(left, mesh, origin, dir, t_min, best_t, best_tri);
                traverse_rec(right, mesh, origin, dir, t_min, best_t, best_tri);
            } else {
                traverse_rec(right, mesh, origin, dir, t_min, best_t, best_tri);
                traverse_rec(left, mesh, origin, dir, t_min, best_t, best_tri);
            }
        }
    }
}

pub fn verify_against_brute(root: &BvhNode, mesh: &Mesh, rays: &[(Vec3, Vec3)]) -> bool {
    for (o, d) in rays {
        let r = Ray::new(*o, *d);
        let a = traverse(root, mesh, &r, 0.0, f64::INFINITY);
        let b = mesh.intersect_brute(*o, *d, 0.0, f64::INFINITY);
        let ta = a.map(|x| x.1);
        let tb = b.map(|x| x.1);
        match (ta, tb) {
            (Some(x), Some(y)) => {
                if (x - y).abs() > 1e-6 {
                    return false;
                }
            }
            (None, None) => {}
            _ => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bvh::build::BvhBuilder;
    use crate::geometry::aabb::Vec3;
    use crate::geometry::mesh::Mesh;
    use crate::geometry::triangle::Triangle;
    #[test]
    fn traverse_matches_brute() {
        let mut mesh = Mesh::new();
        for i in 0..50 {
            let x = (i as f64) * 0.7;
            mesh.push(Triangle::new(
                Vec3::new(x, 0.0, 5.0),
                Vec3::new(x + 1.0, 0.0, 5.0),
                Vec3::new(x, 1.0, 5.0),
            ));
        }
        let mut b = BvhBuilder::new(&mesh);
        let root = b.build();
        let rays = vec![
            (Vec3::new(0.5, 0.5, 0.0), Vec3::new(0.0, 0.0, 1.0)),
            (Vec3::new(100.0, 100.0, 0.0), Vec3::new(0.0, 0.0, 1.0)),
            (Vec3::new(2.5, 0.5, 0.0), Vec3::new(0.0, 0.0, 1.0)),
        ];
        assert!(verify_against_brute(&root, &mesh, &rays));
    }
}
