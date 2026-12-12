use std::io;

pub const BSP_IDENT: i32 = 0x50534256; // "VBSP" (Source/Source 2)
pub const LUMP_ENTITIES: usize = 0;
pub const LUMP_PLANES: usize = 1;
pub const LUMP_TEXDATA: usize = 2;
pub const LUMP_VERTEXES: usize = 3;
pub const LUMP_VISIBILITY: usize = 4;
pub const LUMP_NODES: usize = 5;
pub const LUMP_TEXINFO: usize = 6;
pub const LUMP_FACES: usize = 7;
pub const LUMP_LIGHTING: usize = 8;
pub const LUMP_LEAFS: usize = 10;
pub const LUMP_EDGES: usize = 12;
pub const LUMP_SURFEDGES: usize = 13;
pub const LUMP_MODELS: usize = 14;
pub const LUMP_LEAFFACES: usize = 16;
pub const LUMP_BRUSHES: usize = 18;
pub const LUMP_BRUSHSIDES: usize = 19;
pub const LUMP_AREAS: usize = 20;
pub const LUMP_PHYSCOLLIDE: usize = 29;

pub const HEADER_LUMPS: usize = 64;

#[derive(Debug, Clone, Copy)]
pub struct Lump {
    pub offset: i32,
    pub length: i32,
    pub version: i32,
    pub four_cc: i32,
}
impl Lump {
    pub fn is_empty(&self) -> bool {
        self.length <= 0
    }
}

#[derive(Debug, Clone)]
pub struct BspHeader {
    pub ident: i32,
    pub version: i32,
    pub lumps: [Lump; HEADER_LUMPS],
    pub map_revision: i32,
}

impl BspHeader {
    pub const SIZE: usize = 4 + 4 + HEADER_LUMPS * 16 + 4;
    pub fn read(data: &[u8]) -> io::Result<Self> {
        if data.len() < Self::SIZE {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "bsp header truncated",
            ));
        }
        let i32le = |off: usize| i32::from_le_bytes(data[off..off + 4].try_into().unwrap());
        let ident = i32le(0);
        let version = i32le(4);
        if ident != BSP_IDENT {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "bad BSP ident"));
        }
        let mut lumps = [Lump {
            offset: 0,
            length: 0,
            version: 0,
            four_cc: 0,
        }; HEADER_LUMPS];
        let mut off = 8;
        for l in lumps.iter_mut() {
            l.offset = i32le(off);
            l.length = i32le(off + 4);
            l.version = i32le(off + 8);
            l.four_cc = i32le(off + 12);
            off += 16;
        }
        let map_revision = i32le(off);
        Ok(Self {
            ident,
            version,
            lumps,
            map_revision,
        })
    }
    pub fn lump_slice<'a>(&self, data: &'a [u8], idx: usize) -> io::Result<&'a [u8]> {
        if idx >= HEADER_LUMPS {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "lump index oob",
            ));
        }
        let l = &self.lumps[idx];
        if l.is_empty() {
            return Ok(&[]);
        }
        let start = l.offset as usize;
        let end = start + l.length as usize;
        if end > data.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "lump out of bounds",
            ));
        }
        Ok(&data[start..end])
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BspPlane {
    pub normal: [f32; 3],
    pub dist: f32,
    pub plane_type: i32,
}
pub fn parse_planes(data: &[u8]) -> Vec<BspPlane> {
    const SIZE: usize = 20;
    let mut out = Vec::new();
    let mut off = 0;
    while off + SIZE <= data.len() {
        let f32le = |o: usize| f32::from_le_bytes(data[o..o + 4].try_into().unwrap());
        let i32le = |o: usize| i32::from_le_bytes(data[o..o + 4].try_into().unwrap());
        out.push(BspPlane {
            normal: [f32le(off), f32le(off + 4), f32le(off + 8)],
            dist: f32le(off + 12),
            plane_type: i32le(off + 16),
        });
        off += SIZE;
    }
    out
}

#[derive(Debug, Clone, Copy)]
pub struct BspVertex {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}
pub fn parse_vertices(data: &[u8]) -> Vec<BspVertex> {
    const SIZE: usize = 12;
    let mut out = Vec::new();
    let mut off = 0;
    while off + SIZE <= data.len() {
        let f32le = |o: usize| f32::from_le_bytes(data[o..o + 4].try_into().unwrap());
        out.push(BspVertex {
            x: f32le(off),
            y: f32le(off + 4),
            z: f32le(off + 8),
        });
        off += SIZE;
    }
    out
}

#[derive(Debug, Clone, Copy)]
pub struct BspEdge {
    pub v0: u16,
    pub v1: u16,
}
pub fn parse_edges(data: &[u8]) -> Vec<BspEdge> {
    const SIZE: usize = 4;
    let mut out = Vec::new();
    let mut off = 0;
    while off + SIZE <= data.len() {
        let u16le = |o: usize| u16::from_le_bytes(data[o..o + 2].try_into().unwrap());
        out.push(BspEdge {
            v0: u16le(off),
            v1: u16le(off + 2),
        });
        off += SIZE;
    }
    out
}

#[derive(Debug, Clone, Copy)]
pub struct BspNode {
    pub plane: i32,
    pub children: [i32; 2],
    pub mins: [i16; 3],
    pub maxs: [i16; 3],
    pub first_face: u16,
    pub num_faces: u16,
    pub area: i16,
}
pub fn parse_nodes(data: &[u8]) -> Vec<BspNode> {
    const SIZE: usize = 32;
    let mut out = Vec::new();
    let mut off = 0;
    while off + SIZE <= data.len() {
        let i32le = |o: usize| i32::from_le_bytes(data[o..o + 4].try_into().unwrap());
        let i16le = |o: usize| i16::from_le_bytes(data[o..o + 2].try_into().unwrap());
        let u16le = |o: usize| u16::from_le_bytes(data[o..o + 2].try_into().unwrap());
        out.push(BspNode {
            plane: i32le(off),
            children: [i32le(off + 4), i32le(off + 8)],
            mins: [i16le(off + 12), i16le(off + 14), i16le(off + 16)],
            maxs: [i16le(off + 18), i16le(off + 20), i16le(off + 22)],
            first_face: u16le(off + 24),
            num_faces: u16le(off + 26),
            area: i16le(off + 28),
        });
        off += SIZE;
    }
    out
}

#[derive(Debug, Clone, Copy)]
pub struct BspLeaf {
    pub contents: i32,
    pub cluster: i16,
    pub area: i16,
    pub mins: [i16; 3],
    pub maxs: [i16; 3],
    pub first_leafface: u16,
    pub num_leaffaces: u16,
    pub first_leafbrush: u16,
    pub num_leafbrushes: u16,
}
pub fn parse_leaves(data: &[u8]) -> Vec<BspLeaf> {
    const SIZE: usize = 56;
    let mut out = Vec::new();
    let mut off = 0;
    while off + SIZE <= data.len() {
        let i32le = |o: usize| i32::from_le_bytes(data[o..o + 4].try_into().unwrap());
        let i16le = |o: usize| i16::from_le_bytes(data[o..o + 2].try_into().unwrap());
        let u16le = |o: usize| u16::from_le_bytes(data[o..o + 2].try_into().unwrap());
        out.push(BspLeaf {
            contents: i32le(off),
            cluster: i16le(off + 4),
            area: i16le(off + 6),
            mins: [i16le(off + 8), i16le(off + 10), i16le(off + 12)],
            maxs: [i16le(off + 14), i16le(off + 16), i16le(off + 18)],
            first_leafface: u16le(off + 20),
            num_leaffaces: u16le(off + 22),
            first_leafbrush: u16le(off + 24),
            num_leafbrushes: u16le(off + 26),
        });
        off += SIZE;
    }
    out
}

#[derive(Debug, Clone, Copy)]
pub struct BspFace {
    pub plane: u16,
    pub side: u8,
    pub on_node: u8,
    pub first_edge: i32,
    pub num_edges: i16,
    pub texinfo: i16,
}
pub fn parse_faces(data: &[u8]) -> Vec<BspFace> {
    const SIZE: usize = 56;
    let mut out = Vec::new();
    let mut off = 0;
    while off + SIZE <= data.len() {
        let u16le = |o: usize| u16::from_le_bytes(data[o..o + 2].try_into().unwrap());
        let i32le = |o: usize| i32::from_le_bytes(data[o..o + 4].try_into().unwrap());
        let i16le = |o: usize| i16::from_le_bytes(data[o..o + 2].try_into().unwrap());
        out.push(BspFace {
            plane: u16le(off),
            side: data[off + 2],
            on_node: data[off + 3],
            first_edge: i32le(off + 4),
            num_edges: i16le(off + 8),
            texinfo: i16le(off + 10),
        });
        off += SIZE;
    }
    out
}

#[derive(Debug, Clone)]
pub struct BspTexInfo {
    pub texture_vecs: [[f32; 4]; 2],
    pub lightmap_vecs: [[f32; 4]; 2],
    pub flags: i32,
    pub texdata: i32,
}
pub fn parse_texinfo(data: &[u8]) -> Vec<BspTexInfo> {
    const SIZE: usize = 72;
    let mut out = Vec::new();
    let mut off = 0;
    while off + SIZE <= data.len() {
        let f32le = |o: usize| f32::from_le_bytes(data[o..o + 4].try_into().unwrap());
        let i32le = |o: usize| i32::from_le_bytes(data[o..o + 4].try_into().unwrap());
        let mut ti = BspTexInfo {
            texture_vecs: [[0.0; 4]; 2],
            lightmap_vecs: [[0.0; 4]; 2],
            flags: 0,
            texdata: 0,
        };
        for i in 0..2 {
            for j in 0..4 {
                ti.texture_vecs[i][j] = f32le(off + (i * 4 + j) * 4);
            }
        }
        let base = off + 32;
        for i in 0..2 {
            for j in 0..4 {
                ti.lightmap_vecs[i][j] = f32le(base + (i * 4 + j) * 4);
            }
        }
        ti.flags = i32le(off + 64);
        ti.texdata = i32le(off + 68);
        out.push(ti);
        off += SIZE;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn header_size() {
        assert_eq!(BspHeader::SIZE, 4 + 4 + 64 * 16 + 4);
    }
    #[test]
    fn parse_empty() {
        assert!(parse_planes(&[]).is_empty());
        assert!(parse_vertices(&[]).is_empty());
    }
}
