pub fn crc32(data: &[u8]) -> u32 {
    // IEEE 802.3 CRC-32 (same as crc32fast)
    let mut crc: u32 = 0xFFFFFFFF;
    for &b in data {
        let mut c = crc ^ (b as u32);
        for _ in 0..8 {
            if c & 1 == 1 {
                c = (c >> 1) ^ 0xEDB88320;
            } else {
                c >>= 1;
            }
        }
        crc = c;
    }
    !crc
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VpkEntry {
    pub crc32: u32,
    pub preload_bytes: u32,
    pub archive_index: u16,
    pub entry_offset: u32,
    pub entry_length: u32,
}

impl VpkEntry {
    pub const SIZE: usize = 4 + 4 + 2 + 4 + 4;
    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        if b.len() < Self::SIZE {
            return None;
        }
        let u32le = |off: usize| -> u32 {
            u32::from_le_bytes(b[off..off + 4].try_into().unwrap_or([0; 4]))
        };
        let u16le = |off: usize| -> u16 {
            u16::from_le_bytes(b[off..off + 2].try_into().unwrap_or([0; 2]))
        };
        Some(Self {
            crc32: u32le(0),
            preload_bytes: u32le(4),
            archive_index: u16le(8),
            entry_offset: u32le(10),
            entry_length: u32le(14),
        })
    }
    pub fn verify_crc(&self, data: &[u8]) -> bool {
        crc32(data) == self.crc32
    }
}

pub const VPK_TERMINATOR: u16 = 0xFFFF;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse_entry() {
        let mut b = vec![0u8; VpkEntry::SIZE];
        b[0..4].copy_from_slice(&0x12345678u32.to_le_bytes());
        let e = VpkEntry::from_bytes(&b).unwrap();
        assert_eq!(e.crc32, 0x12345678);
    }
    #[test]
    fn crc_check() {
        let data = b"hello";
        let e = VpkEntry {
            crc32: crc32(data),
            preload_bytes: 0,
            archive_index: 0,
            entry_offset: 0,
            entry_length: data.len() as u32,
        };
        assert!(e.verify_crc(data));
    }
    #[test]
    fn crc_known() {
        // crc32 of empty = 0
        assert_eq!(crc32(b""), 0);
    }
}
