use crate::world::vpk::entry::{VpkEntry, VPK_TERMINATOR};
use std::io;

#[derive(Debug, Clone)]
pub struct VpkFile {
    pub name: String,
    pub dir: String,
    pub entry: VpkEntry,
}

#[derive(Debug, Clone, Default)]
pub struct VpkTree {
    pub files: Vec<VpkFile>,
}

impl VpkTree {
    pub fn parse(data: &[u8]) -> io::Result<Self> {
        let mut pos = 0usize;
        let mut tree = VpkTree::default();
        loop {
            if pos >= data.len() {
                break;
            }
            if pos + 1 < data.len() && data[pos] == 0xFF && data[pos + 1] == 0xFF {
                break;
            }
            let dir = read_cstr(data, &mut pos)?;
            if dir.is_empty() {
                break;
            }
            loop {
                if pos >= data.len() {
                    break;
                }
                if pos + 1 < data.len() && data[pos] == 0xFF && data[pos + 1] == 0xFF {
                    pos += 2;
                    break;
                }
                let fname = read_cstr(data, &mut pos)?;
                if fname.is_empty() {
                    if pos + 1 < data.len() && data[pos] == 0xFF && data[pos + 1] == 0xFF {
                        pos += 2;
                    }
                    break;
                }
                if pos + VpkEntry::SIZE > data.len() {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "entry truncated",
                    ));
                }
                let entry = VpkEntry::from_bytes(&data[pos..pos + VpkEntry::SIZE])
                    .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "bad entry"))?;
                pos += VpkEntry::SIZE;
                tree.files.push(VpkFile {
                    name: fname,
                    dir: dir.clone(),
                    entry,
                });
            }
        }
        let _ = VPK_TERMINATOR;
        Ok(tree)
    }
    pub fn find(&self, path: &str) -> Option<&VpkFile> {
        self.files.iter().find(|f| {
            let full = if f.dir.is_empty() || f.dir == "." {
                f.name.clone()
            } else {
                format!("{}/{}", f.dir, f.name)
            };
            full == path
        })
    }
}

fn read_cstr(data: &[u8], pos: &mut usize) -> io::Result<String> {
    let start = *pos;
    while *pos < data.len() && data[*pos] != 0 {
        *pos += 1;
    }
    if *pos >= data.len() {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "unterminated string",
        ));
    }
    let s = String::from_utf8_lossy(&data[start..*pos]).to_string();
    *pos += 1;
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::vpk::entry::VpkEntry;
    fn make_tree() -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(b"materials\0");
        v.extend_from_slice(b"a.vtf\0");
        let mut e = vec![0u8; VpkEntry::SIZE];
        e[0..4].copy_from_slice(&0xDEADBEEFu32.to_le_bytes());
        v.extend_from_slice(&e);
        v.extend_from_slice(&0xFFFFu16.to_le_bytes());
        v.push(0);
        v
    }
    #[test]
    fn parse_one() {
        let data = make_tree();
        let t = VpkTree::parse(&data).unwrap();
        assert_eq!(t.files.len(), 1);
        assert_eq!(t.files[0].name, "a.vtf");
        assert_eq!(t.files[0].dir, "materials");
    }
}
