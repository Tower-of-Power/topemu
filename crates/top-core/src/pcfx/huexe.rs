// SPDX-License-Identifier: MPL-2.0
//! Deterministic PC-FXGA `HuEXE001` startup (Aurora spec quirk 28, U-1754).
//!
//! At cold cut zero, copy segments in table and file order, zero-fill
//! unbacked bytes, then start the final image at `__start`, `main`, or
//! 0x8000, with r3 = 0xE00. This handoff uses the board's cold state and
//! opens no host communication channel. A power cycle repeats the handoff.

use alloc::{boxed::Box, sync::Arc, vec::Vec};
use sha2::{Digest, Sha256};
use top_state::MemBlock;
use top_v810::Cpu;

use super::board::PCFX_RAM_SIZE;

const HEADER: usize = 0x40;
const SEGMENT: usize = 0x30;
const COLD_STACK: u32 = 0xe00;
const DEFAULT_ENTRY: u32 = 0x8000;
const START_POLICY: &[u8] = b"huexe001/cold-cut-0/ordered/last-entry/v1";

/// Why a direct-loader image or launch was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HuExeError {
    Empty,
    Header,
    SegmentTable,
    SegmentFileOffset,
    SegmentRamRange,
    SymbolTable,
    EntryOutsideRam,
}

impl core::fmt::Display for HuExeError {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let reason = match self {
            Self::Empty => "no program images",
            Self::Header => "invalid HuEXE001 header",
            Self::SegmentTable => "invalid segment table",
            Self::SegmentFileOffset => "segment file offset is out of range",
            Self::SegmentRamRange => "segment extends outside main RAM",
            Self::SymbolTable => "invalid symbol or string table",
            Self::EntryOutsideRam => "entry point is outside main RAM",
        };
        write!(out, "PC-FXGA direct loader: {reason}")
    }
}

impl core::error::Error for HuExeError {}

struct Segment {
    address: usize,
    size: usize,
    bytes: Box<[u8]>,
}

/// Validated images in upload order. The final image supplies the entry PC.
#[derive(Clone)]
pub struct HuExeProgram {
    segments: Arc<[Segment]>,
    entry: u32,
    pub(super) identity: [u8; 32],
    /// SHA-256 and length of each file.
    files: Arc<[([u8; 32], u64)]>,
}

impl HuExeProgram {
    /// Parse one or more images. The final image is the executable.
    /// Later segments take precedence over earlier ones in an overlap.
    ///
    /// # Errors
    /// Refuses an empty list, invalid tables, and file or RAM ranges outside
    /// the supported format. Unbacked and short segments are zero-filled.
    pub fn parse<I: AsRef<[u8]>>(images: impl IntoIterator<Item = I>) -> Result<Self, HuExeError> {
        let mut segments = Vec::new();
        let mut entry = None;
        let mut files = Vec::new();
        let mut identity = Sha256::new();
        identity.update(START_POLICY);
        identity.update(COLD_STACK.to_le_bytes());
        for image in images {
            let image = image.as_ref();
            if image.len() < HEADER || !image.starts_with(b"HuEXE001") {
                return Err(HuExeError::Header);
            }
            read_segments(image, &mut segments)?;
            entry = Some(read_entry(image)?);
            let digest: [u8; 32] = Sha256::digest(image).into();
            let len = image.len() as u64;
            identity.update(len.to_le_bytes());
            identity.update(digest);
            files.push((digest, len));
        }
        let entry = entry.ok_or(HuExeError::Empty)?;
        if entry as usize >= PCFX_RAM_SIZE {
            return Err(HuExeError::EntryOutsideRam);
        }
        identity.update(entry.to_le_bytes());
        Ok(Self {
            segments: segments.into(),
            entry,
            identity: identity.finalize().into(),
            files: files.into(),
        })
    }

    /// SHA-256 and length of each uploaded file, in upload order.
    #[must_use]
    pub fn files(&self) -> &[([u8; 32], u64)] {
        &self.files
    }

    /// Aligned initial V810 program counter.
    #[must_use]
    pub const fn entry(&self) -> u32 {
        self.entry
    }

    pub(super) fn load(&self, ram: &mut MemBlock, cpu: &mut Cpu) {
        for segment in self.segments.iter() {
            assert!(ram.write(segment.address, &segment.bytes));
            let tail = segment.bytes.len();
            assert!(ram.fill(segment.address + tail, segment.size - tail, 0));
        }
        assert!(cpu.set_register(3, COLD_STACK));
        assert!(cpu.set_pc(self.entry));
    }
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(bytes[at..at + 4].try_into().expect("checked table"))
}

fn read_segments(image: &[u8], out: &mut Vec<Segment>) -> Result<(), HuExeError> {
    let count = word(image, 0x0c) as usize;
    if count > (image.len() - HEADER) / SEGMENT {
        return Err(HuExeError::SegmentTable);
    }
    for record in image[HEADER..HEADER + count * SEGMENT].chunks_exact(SEGMENT) {
        let offset = word(record, 0x10) as usize;
        let size = word(record, 0x14) as usize;
        let address = word(record, 0x24) as usize;
        if address > PCFX_RAM_SIZE || size > PCFX_RAM_SIZE - address {
            return Err(HuExeError::SegmentRamRange);
        }
        let bytes = if offset == 0 {
            &[][..]
        } else {
            let backing = image.get(offset..).ok_or(HuExeError::SegmentFileOffset)?;
            &backing[..backing.len().min(size)]
        };
        out.push(Segment {
            address,
            size,
            bytes: bytes.into(),
        });
    }
    Ok(())
}

fn read_entry(image: &[u8]) -> Result<u32, HuExeError> {
    let offset = word(image, 0x14) as usize;
    let size = word(image, 0x18) as usize;
    let strings = word(image, 0x1c) as usize;
    let tail = image.get(offset..).ok_or(HuExeError::SymbolTable)?;
    if size % 4 != 0 || size > tail.len() || strings > tail.len() - size {
        return Err(HuExeError::SymbolTable);
    }
    let mut names = &tail[size..size + strings];
    let mut start = None;
    let mut main = None;
    for record in tail[..size].chunks_exact(4) {
        let end = names
            .iter()
            .position(|&byte| byte == 0)
            .ok_or(HuExeError::SymbolTable)?;
        let name = &names[..end];
        names = &names[end + 1..];
        let address = word(record, 0) & 0x00ff_fffe;
        match name {
            b"__start" => {
                start.get_or_insert(address);
            }
            b"main" => {
                main.get_or_insert(address);
            }
            _ => {}
        }
    }
    Ok(start.or(main).unwrap_or(DEFAULT_ENTRY))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn symbols_prefer_aligned_start_and_validate_the_string_table() {
        let mut bytes = vec![0; HEADER];
        bytes[..8].copy_from_slice(b"HuEXE001");
        for (at, word) in [(0x14, 0x40u32), (0x18, 8), (0x1c, 13)] {
            bytes[at..at + 4].copy_from_slice(&word.to_be_bytes());
        }
        bytes.extend_from_slice(&0xff00_8020u32.to_be_bytes());
        bytes.extend_from_slice(&0xab00_8011u32.to_be_bytes());
        bytes.extend_from_slice(b"main\0__start\0");
        assert_eq!(HuExeProgram::parse([&bytes]).unwrap().entry(), 0x8010);
        bytes.pop();
        assert_eq!(
            HuExeProgram::parse([&bytes]).err(),
            Some(HuExeError::SymbolTable)
        );
    }
}
