#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaterialKind {
    Opaque,
    Transparent,
    Door,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Material {
    pub name: String,
    pub kind: MaterialKind,
    pub flags: u32,
}

impl Material {
    pub fn from_name(name: &str, flags: u32) -> Self {
        let lower = name.to_lowercase();
        let kind = if lower.contains("glass") || lower.contains("window") || lower.contains("grate")
        {
            MaterialKind::Transparent
        } else if lower.contains("door") {
            MaterialKind::Door
        } else if lower.contains("concrete")
            || lower.contains("metal")
            || lower.contains("brick")
            || lower.contains("wood")
            || lower.contains("tile")
            || lower.contains("plaster")
        {
            MaterialKind::Opaque
        } else {
            MaterialKind::Unknown
        };
        Self {
            name: name.to_string(),
            kind,
            flags,
        }
    }
    pub fn is_transparent(&self) -> bool {
        matches!(self.kind, MaterialKind::Transparent)
    }
    pub fn blocks_visibility(&self) -> bool {
        match self.kind {
            MaterialKind::Transparent => false,
            MaterialKind::Door => true,
            MaterialKind::Opaque => true,
            MaterialKind::Unknown => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn glass_transparent() {
        let m = Material::from_name("glass_window", 0);
        assert!(m.is_transparent());
        assert!(!m.blocks_visibility());
    }
    #[test]
    fn concrete_opaque() {
        let m = Material::from_name("concrete_wall", 0);
        assert!(!m.is_transparent());
        assert!(m.blocks_visibility());
    }
}
