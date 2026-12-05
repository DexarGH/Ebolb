use crate::geometry::aabb::Aabb;

#[derive(Debug, Clone)]
pub enum BvhNode {
    Leaf {
        bounds: Aabb,
        tri_indices: Vec<u32>,
    },
    Internal {
        bounds: Aabb,
        left: Box<BvhNode>,
        right: Box<BvhNode>,
    },
}

impl BvhNode {
    pub fn bounds(&self) -> &Aabb {
        match self {
            BvhNode::Leaf { bounds, .. } => bounds,
            BvhNode::Internal { bounds, .. } => bounds,
        }
    }
    pub fn is_leaf(&self) -> bool {
        matches!(self, BvhNode::Leaf { .. })
    }
}

#[derive(Debug, Default, Clone)]
pub struct BvhSoA {
    pub min_x: Vec<f64>,
    pub min_y: Vec<f64>,
    pub min_z: Vec<f64>,
    pub max_x: Vec<f64>,
    pub max_y: Vec<f64>,
    pub max_z: Vec<f64>,
    pub left: Vec<i32>,
    pub right: Vec<i32>,
    pub tri_first: Vec<u32>,
    pub tri_count: Vec<u32>,
    pub is_leaf: Vec<u8>,
}
impl BvhSoA {
    pub fn node_count(&self) -> usize {
        self.min_x.len()
    }
}
