use std::io::{self, Read};

pub const VPK_SIGNATURE: u32 = 0x55AA1234;
pub const VPK_VERSION: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VpkHeader {
    pub signature: u32,
    pub version: u32,
    pub tree_size: u32,
    pub file_data_section_size: u32,
    pub archive_md5_section_size: u32,
    pub other_md5_section_size: u32,
    pub signature_section_size: u32,
}

impl VpkHeader {
    pub const SIZE: usize = 7 * 4;
    pub fn read<R: Read>(r: &mut R) -> io::Result<Self> {
        let mut buf = [0u8; Self::SIZE];
        r.read_exact(&mut buf)?;
        let u32le = |off: usize| u32::from_le_bytes(buf[off..off + 4].try_into().unwrap());
        let h = Self {
            signature: u32le(0),
            version: u32le(4),
            tree_size: u32le(8),
            file_data_section_size: u32le(12),
            archive_md5_section_size: u32le(16),
            other_md5_section_size: u32le(20),
            signature_section_size: u32le(24),
        };
        if h.signature != VPK_SIGNATURE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "bad VPK signature",
            ));
        }
        if h.version != VPK_VERSION {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unsupported VPK version",
            ));
        }
        Ok(h)
    }
    pub fn validate(&self) -> bool {
        self.signature == VPK_SIGNATURE && self.version == VPK_VERSION
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    #[test]
    fn roundtrip() {
        let mut v = Vec::new();
        for x in [VPK_SIGNATURE, VPK_VERSION, 100u32, 200, 32, 32, 128] {
            v.extend_from_slice(&x.to_le_bytes());
        }
        let h = VpkHeader::read(&mut Cursor::new(&v)).unwrap();
        assert_eq!(h.tree_size, 100);
        assert!(h.validate());
    }
    #[test]
    fn bad_sig() {
        let mut v = Vec::new();
        for x in [VPK_SIGNATURE, VPK_VERSION, 100u32, 200, 32, 32, 128] {
            v.extend_from_slice(&x.to_le_bytes());
        }
        v[0] = 0;
        assert!(VpkHeader::read(&mut Cursor::new(&v)).is_err());
    }
}
