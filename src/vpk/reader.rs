use crate::vpk::header::VpkHeader;
use crate::vpk::tree::VpkTree;
use std::fs;
use std::io;

pub struct VpkReader {
    data: Vec<u8>,
    header: VpkHeader,
    tree: VpkTree,
}

impl VpkReader {
    pub fn open(path: &str) -> io::Result<Self> {
        let data = fs::read(path)?;
        let mut cursor = io::Cursor::new(&data);
        let header = VpkHeader::read(&mut cursor)?;
        let tree_offset = VpkHeader::SIZE;
        let tree_end = tree_offset + header.tree_size as usize;
        if tree_end > data.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "tree out of bounds",
            ));
        }
        let tree = VpkTree::parse(&data[tree_offset..tree_end])?;
        Ok(Self { data, header, tree })
    }
    pub fn header(&self) -> &VpkHeader {
        &self.header
    }
    pub fn tree(&self) -> &VpkTree {
        &self.tree
    }
    pub fn read_entry(&self, entry_offset: u32, entry_length: u32) -> io::Result<&[u8]> {
        let start = entry_offset as usize;
        let len = entry_length as usize;
        if start.saturating_add(len) > self.data.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "entry out of bounds",
            ));
        }
        Ok(&self.data[start..start + len])
    }
    pub fn len(&self) -> usize {
        self.data.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounds_arithmetic() {
        let total: usize = 100;
        let start: usize = 90;
        let len: usize = 20;
        assert!(start.saturating_add(len) > total);
    }
}
