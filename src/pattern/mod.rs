//! Byte-pattern parsing and scanning.
//!
//! The original project expresses every signature as a `CodePattern` with an
//! optional offset (`add`) and an operation performed on the found bytes
//! (`read`, `abs`, pointer dereference). The same model is reproduced here:
//!
//! ```ignore
//! PatternSpec::new("48 8B 05 ? ? ? ? 0F 57 C0").add(3).abs(4)
//! ```
//!
//! `?` matches any byte. Everything else is a hex byte (`48`, `8B`, ...).

use std::fmt;

use crate::platform::{self, Module};

/// A parsed signature.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    tokens: Vec<Option<u8>>,
}

impl Pattern {
    pub fn parse(text: &str) -> Result<Self, PatternError> {
        let mut tokens = Vec::new();

        for token in text.split_whitespace() {
            if token == "?" || token == "??" {
                tokens.push(None);
            } else if token.len() <= 2 {
                let byte = u8::from_str_radix(token, 16)
                    .map_err(|_| PatternError::InvalidByte(token.to_owned()))?;
                tokens.push(Some(byte));
            } else {
                return Err(PatternError::InvalidByte(token.to_owned()));
            }
        }

        if tokens.is_empty() {
            return Err(PatternError::Empty);
        }

        Ok(Self { tokens })
    }

    pub fn len(&self) -> usize {
        self.tokens.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }

    /// Returns true when the pattern matches `bytes` at offset 0.
    pub fn matches(&self, bytes: &[u8]) -> bool {
        bytes.len() >= self.tokens.len()
            && self
                .tokens
                .iter()
                .zip(bytes)
                .all(|(token, byte)| token.map_or(true, |token| token == *byte))
    }
}

impl fmt::Display for Pattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, token) in self.tokens.iter().enumerate() {
            if index > 0 {
                f.write_str(" ")?;
            }
            match token {
                Some(byte) => write!(f, "{byte:02X}")?,
                None => f.write_str("?")?,
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatternError {
    Empty,
    InvalidByte(String),
}

impl fmt::Display for PatternError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PatternError::Empty => f.write_str("empty pattern"),
            PatternError::InvalidByte(token) => write!(f, "invalid pattern byte '{token}'"),
        }
    }
}

impl std::error::Error for PatternError {}

/// Finds the first occurrence of `pattern` in `haystack`.
///
/// The first concrete byte of the pattern is used as an anchor so a full scan
/// of a ~30 MiB `.text` section stays fast enough for startup.
pub fn find(haystack: &[u8], pattern: &Pattern) -> Option<usize> {
    let pattern_len = pattern.len();
    if pattern_len == 0 || haystack.len() < pattern_len {
        return None;
    }

    let anchor = pattern.tokens.iter().position(|token| token.is_some());
    let Some(anchor) = anchor else {
        return Some(0);
    };
    let needle = pattern.tokens[anchor].unwrap();

    let last_start = haystack.len() - pattern_len;
    let mut start = 0usize;

    while start <= last_start {
        // Candidate starts may not exceed `last_start`, otherwise the full
        // pattern would read past the end of the haystack.
        let search_end = last_start + anchor + 1;
        let Some(relative) = haystack[start + anchor..search_end]
            .iter()
            .position(|byte| *byte == needle)
        else {
            return None;
        };
        let candidate = start + relative;

        if pattern.matches(&haystack[candidate..candidate + pattern_len]) {
            return Some(candidate);
        }

        start = candidate + 1;
    }

    None
}

/// Counts matches, useful for diagnostics when a pattern is expected to be
/// unique.
pub fn count(haystack: &[u8], pattern: &Pattern) -> usize {
    let mut found = 0;
    let mut offset = 0;
    while let Some(position) = find(&haystack[offset..], pattern) {
        found += 1;
        offset += position + 1;
        if offset >= haystack.len() {
            break;
        }
    }
    found
}

/// Operation applied to the located bytes. Mirrors `CodePatternOperation` in
/// the C++ project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// The address itself is the result.
    None,
    /// The result is the little-endian `i32` stored at the located bytes
    /// (used for struct field offsets).
    Read,
    /// The result is the single byte stored at the located bytes (used for
    /// `disp8` field offsets).
    ReadI8,
    /// Resolve a RIP-relative `i32` displacement. The argument is the distance
    /// from the displacement to the next instruction.
    Abs(usize),
    /// Dereference the pointer stored at the located address.
    Get,
    /// Resolve a RIP-relative displacement and then dereference the pointer it
    /// points at (deadlocked's `scan_ptr`: `get_relative_address` followed by
    /// `read`).
    AbsGet(usize),
}

/// A signature plus the transformation applied to the match.
#[derive(Clone, Copy, Debug)]
pub struct PatternSpec {
    pub text: &'static str,
    pub add: usize,
    pub op: Op,
}

impl PatternSpec {
    pub const fn new(text: &'static str) -> Self {
        Self {
            text,
            add: 0,
            op: Op::None,
        }
    }

    pub const fn add(mut self, add: usize) -> Self {
        self.add = add;
        self
    }

    pub const fn read(mut self) -> Self {
        self.op = Op::Read;
        self
    }

    pub const fn read_i8(mut self) -> Self {
        self.op = Op::ReadI8;
        self
    }

    pub const fn abs(mut self, next_instruction: usize) -> Self {
        self.op = Op::Abs(next_instruction);
        self
    }

    /// Dereferences the result. Combined with [`Self::abs`] this becomes a
    /// `scan_ptr` (`get_relative_address(...)` then `read`), which is what
    /// globals such as `vphys_world` and `SchemaSystem` need.
    pub const fn get(mut self) -> Self {
        self.op = match self.op {
            Op::Abs(next_instruction) => Op::AbsGet(next_instruction),
            _ => Op::Get,
        };
        self
    }
}

/// Result of resolving a [`PatternSpec`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolved {
    /// An absolute address (pointer variable, function, resolved RIP-relative).
    Address(usize),
    /// A field offset read from the instructions.
    Offset(i32),
}

/// A readable chunk of memory together with its absolute address.
///
/// Used to run the same scanning logic over in-process module segments and
/// over buffers copied out of another process (`vibekill-diag`).
#[derive(Clone, Copy)]
pub struct MemSegment<'a> {
    pub start: usize,
    pub bytes: &'a [u8],
}

/// Outcome of scanning one [`PatternSpec`], including how many times the
/// signature matched. A well-formed signature should match exactly once;
/// `matches > 1` means the signature is ambiguous after a game update.
#[derive(Clone, Debug, Default)]
pub struct SpecScan {
    pub matches: usize,
    pub resolved: Option<Resolved>,
    pub error: Option<String>,
}

/// A single pattern match inside a module segment.
#[derive(Clone, Copy)]
pub struct ScanResult<'module> {
    address: usize,
    found: &'module [u8],
    extra: usize,
}

impl<'module> ScanResult<'module> {
    /// Advances the result by `bytes` bytes, like `CodePattern::add`.
    pub fn add(mut self, bytes: usize) -> Self {
        self.extra = self.extra.saturating_add(bytes);
        self
    }

    /// Address of the (possibly advanced) result.
    pub fn address(&self) -> usize {
        self.address + self.extra
    }

    fn remaining(&self) -> &[u8] {
        let start = self.extra.min(self.found.len());
        &self.found[start..]
    }

    /// Single byte at the result position (used for `int8_t` offsets).
    pub fn byte(&self) -> Option<u8> {
        self.remaining().first().copied()
    }

    /// Little-endian `i32` at the result position.
    pub fn offset(&self) -> Option<i32> {
        let bytes = self.remaining();
        let bytes: [u8; 4] = bytes.get(..4)?.try_into().ok()?;
        Some(i32::from_le_bytes(bytes))
    }

    /// Resolves a RIP-relative displacement located at the result.
    pub fn abs(&self, next_instruction: usize) -> Option<usize> {
        let displacement = self.offset()? as i64;
        Some((self.address() as i64 + next_instruction as i64 + displacement) as usize)
    }

    /// Reads the pointer stored at the result address.
    pub fn pointer(&self) -> Option<usize> {
        unsafe { platform::read_ptr(self.address()) }
    }

    /// `object + offset`, where the offset is read from the pattern.
    pub fn offset_of(&self, object: usize) -> Option<usize> {
        let offset = self.offset()? as i64;
        let address = object as i64 + offset;
        if address <= 0 {
            None
        } else {
            Some(address as usize)
        }
    }
}

/// Scans all readable segments of `module`.
pub fn scan<'module>(module: &'module Module, pattern: &Pattern) -> Option<ScanResult<'module>> {
    for segment in module.segments() {
        let bytes = unsafe { module.segment_bytes(segment) };
        if let Some(index) = find(bytes, pattern) {
            return Some(ScanResult {
                address: segment.start + index,
                found: &bytes[index..],
                extra: 0,
            });
        }
    }
    None
}

impl SpecScan {
    pub fn is_resolved(&self) -> bool {
        self.resolved.is_some()
    }
}

/// Scans a list of memory segments for one signature, counting every match
/// and resolving the first one.
///
/// `read_ptr` is used for [`Op::Get`]; pass a reader for the memory the
/// segments came from (in-process pointer reads, a remote process reader, or
/// a closure returning `None` when dereferencing is not needed).
pub fn scan_segments(
    segments: &[MemSegment<'_>],
    spec: &PatternSpec,
    read_ptr: impl Fn(usize) -> Option<usize>,
) -> SpecScan {
    let mut scan = SpecScan::default();
    let pattern = match Pattern::parse(spec.text) {
        Ok(pattern) => pattern,
        Err(error) => {
            scan.error = Some(error.to_string());
            return scan;
        }
    };

    let mut first = None;
    for segment in segments {
        scan.matches += count(segment.bytes, &pattern);
        if first.is_none() {
            if let Some(index) = find(segment.bytes, &pattern) {
                first = Some(ScanResult {
                    address: segment.start + index,
                    found: &segment.bytes[index..],
                    extra: 0,
                });
            }
        }
    }

    let Some(first) = first else {
        return scan;
    };

    let result = first.add(spec.add);
    let resolved = match spec.op {
        Op::None => Ok(Resolved::Address(result.address())),
        Op::Read => result
            .offset()
            .map(Resolved::Offset)
            .ok_or_else(|| "pattern result is too short for a read".to_owned()),
        Op::ReadI8 => result
            .byte()
            .map(|value| Resolved::Offset(value as i32))
            .ok_or_else(|| "pattern result is too short for a byte read".to_owned()),
        Op::Abs(next_instruction) => result
            .abs(next_instruction)
            .map(Resolved::Address)
            .ok_or_else(|| "pattern result is too short for an abs".to_owned()),
        Op::Get => read_ptr(result.address())
            .map(Resolved::Address)
            .ok_or_else(|| "pattern result points to null".to_owned()),
        Op::AbsGet(next_instruction) => result
            .abs(next_instruction)
            .and_then(&read_ptr)
            .map(Resolved::Address)
            .ok_or_else(|| "pattern result points to null".to_owned()),
    };

    match resolved {
        Ok(resolved) => scan.resolved = Some(resolved),
        Err(error) => scan.error = Some(error),
    }
    scan
}

/// Resolves a [`PatternSpec`] against a module.
pub fn resolve(module: &Module, spec: &PatternSpec) -> Result<Resolved, String> {
    let pattern = Pattern::parse(spec.text).map_err(|error| error.to_string())?;
    let segments: Vec<MemSegment<'_>> = module
        .segments()
        .iter()
        .map(|segment| MemSegment {
            start: segment.start,
            bytes: unsafe { module.segment_bytes(segment) },
        })
        .collect();

    let scan = scan_segments(&segments, spec, |address| unsafe {
        platform::read_ptr(address)
    });

    if let Some(resolved) = scan.resolved {
        return Ok(resolved);
    }
    match scan.error {
        Some(error) => Err(format!("{error} (pattern: {pattern})")),
        None => Err(format!(
            "pattern not found in {}: {}",
            module.name(),
            pattern
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_matches() {
        let pattern = Pattern::parse("48 8B ? ? C3").unwrap();
        assert_eq!(pattern.len(), 5);
        assert!(pattern.matches(&[0x48, 0x8B, 0x00, 0xFF, 0xC3]));
        assert!(!pattern.matches(&[0x48, 0x8B, 0x00, 0xFF, 0xC4]));
    }

    #[test]
    fn rejects_bad_bytes() {
        assert_eq!(Pattern::parse(""), Err(PatternError::Empty));
        assert_eq!(
            Pattern::parse("GG"),
            Err(PatternError::InvalidByte("GG".to_owned()))
        );
    }

    #[test]
    fn finds_first_match_and_never_overlaps_past_end() {
        let pattern = Pattern::parse("DE AD ? ? BE EF").unwrap();
        let haystack = [0u8, 1, 2, 0xDE, 0xAD, 7, 8, 0xBE, 0xEF, 3];
        assert_eq!(find(&haystack, &pattern), Some(3));

        let missing = Pattern::parse("DE AD ? ? BE EE").unwrap();
        assert_eq!(find(&haystack, &missing), None);

        let larger = Pattern::parse("01 02 03 04 05 06 07 08 09 0A 0B").unwrap();
        assert_eq!(find(&haystack, &larger), None);
    }

    #[test]
    fn counts_matches() {
        let pattern = Pattern::parse("AA BB").unwrap();
        let haystack = [0xAA, 0xBB, 0xAA, 0xBB, 0xAA];
        assert_eq!(count(&haystack, &pattern), 2);
    }

    #[test]
    fn scan_segments_counts_and_resolves() {
        let bytes = [0xAA, 0xBB, 0x10, 0x00, 0x00, 0x00, 0xAA, 0xBB];
        let segments = [MemSegment {
            start: 0x1000,
            bytes: &bytes,
        }];

        let address_spec = PatternSpec::new("AA BB");
        let scan = scan_segments(&segments, &address_spec, |_| None);
        assert_eq!(scan.matches, 2);
        assert_eq!(scan.resolved, Some(Resolved::Address(0x1000)));
        assert!(scan.error.is_none());

        let offset_spec = PatternSpec::new("AA BB 10 00 00 00").add(2).read();
        let scan = scan_segments(&segments, &offset_spec, |_| None);
        assert_eq!(scan.matches, 1);
        assert_eq!(scan.resolved, Some(Resolved::Offset(0x10)));

        // Byte reads may point past the end of the signature itself.
        let byte_spec = PatternSpec::new("AA BB").add(2).read_i8();
        let scan = scan_segments(&segments, &byte_spec, |_| None);
        assert_eq!(scan.resolved, Some(Resolved::Offset(0x10)));

        let missing = PatternSpec::new("CC DD");
        let scan = scan_segments(&segments, &missing, |_| None);
        assert_eq!(scan.matches, 0);
        assert!(scan.resolved.is_none());
        assert!(scan.error.is_none());
    }

    #[test]
    fn abs_then_get_dereferences_the_relative_pointer() {
        // `48 8B 05 10 00 00 00 C3` at 0x1001: displacement at 0x1004, next
        // instruction is 4 bytes later, so the pointer lives at 0x1018.
        let bytes = [0x90, 0x48, 0x8B, 0x05, 0x10, 0x00, 0x00, 0x00, 0xC3];
        let segments = [MemSegment {
            start: 0x1000,
            bytes: &bytes,
        }];
        let spec = PatternSpec::new("48 8B 05 ? ? ? ? C3")
            .add(3)
            .abs(4)
            .get();

        let scan = scan_segments(&segments, &spec, |address| {
            (address == 0x1018).then_some(0xBEEF)
        });
        assert_eq!(scan.resolved, Some(Resolved::Address(0xBEEF)));
        assert!(scan.error.is_none());
    }

    #[test]
    fn scan_result_offsets_and_absolute() {
        // 0x1000 (segment start) + 2 is the match.
        // bytes at match: i32 displacement = 0x10 followed by enough bytes.
        let module_bytes: &[u8] = &[0x90, 0x90, 0x10, 0x00, 0x00, 0x00, 0xC3];
        let pattern = Pattern::parse("10 00 00 00 C3").unwrap();
        let index = find(module_bytes, &pattern).unwrap();
        assert_eq!(index, 2);

        let result = ScanResult {
            address: 0x1000 + index,
            found: &module_bytes[index..index + pattern.len()],
            extra: 0,
        };
        assert_eq!(result.offset(), Some(0x10));
        assert_eq!(result.address(), 0x1002);
        assert_eq!(result.abs(4), Some(0x1002 + 4 + 0x10));
        assert_eq!(result.add(1).address(), 0x1003);
    }
}
