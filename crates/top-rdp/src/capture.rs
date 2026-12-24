// SPDX-License-Identifier: MPL-2.0
//! Capture format: commands together with the memory that they use.
//!
//! The format is ours. It serves tests, which replay a capture without a
//! machine, and the debugger. All numbers are big-endian.
//!
//! 1. A capture starts with the four bytes `TRDP` and the version, one byte.
//! 2. Records follow until the end. A record starts with its kind, one byte:
//!    - 1, texture memory: 4096 bytes.
//!    - 2, memory block: an address that is a multiple of eight (four bytes),
//!      eight bytes, and one byte with the hidden bits of its four halfwords,
//!      the first one in the upper two bits.
//!    - 3, command: the words of one command, eight bytes each. The first
//!      word tells their number.
//!    - 4, noise: the three registers of [`Noise`], four bytes each.
//! 3. The capture starts with the texture memory and with commands that set
//!    the attribute registers. The pipeline's leftovers of the pixel before
//!    are not kept: the first pixel after the start can differ in a mode that
//!    reads them.
//! 4. A block is recorded when a command touches it for the first time in a
//!    list, with the contents from before that command. So it stands in front
//!    of the command. Processors can change memory between two lists; that is
//!    why a new list records all its blocks again.
//! 5. The noise is recorded in front of a command when it is not what the
//!    command before left: at the start, and when a machine has added the
//!    clocks in between.

use crate::command::{MAX_WORDS, Opcode};
use crate::framebuffer::Dram;
use crate::load::TextureSource;
use crate::noise::Noise;
use crate::pipeline::Pipeline;
use crate::state::{Attributes, TMEM_BYTES};
use alloc::vec;
use alloc::vec::Vec;

const MAGIC: [u8; 4] = *b"TRDP";
/// Version of the format.
pub const CAPTURE_VERSION: u8 = 2;

const TEXTURE_MEMORY: u8 = 1;
const BLOCK: u8 = 2;
const COMMAND: u8 = 3;
const NOISE: u8 = 4;

/// Blocks of eight bytes in the address space of the chip.
const BLOCKS: usize = 0x100_0000 / 8;

/// Records commands and the memory they use.
#[derive(Clone, Debug)]
pub struct Capture {
    bytes: Vec<u8>,
    /// One bit for each block recorded in this list.
    seen: Vec<u64>,
    /// The noise after the last command (rule 5).
    noise: Option<Noise>,
}

/// The attribute registers as commands (rule 3).
fn registers(attributes: &Attributes) -> impl Iterator<Item = u64> + '_ {
    let color = |opcode: Opcode, value: u32| (opcode as u64) << 56 | u64::from(value);
    let set = [
        attributes.other_modes,
        attributes.combine,
        attributes.scissor,
        attributes.prim_depth,
        attributes.key_gb,
        attributes.key_r,
        attributes.convert,
        attributes.prim_color,
        attributes.color_image,
        attributes.mask_image,
        attributes.texture_image,
        color(Opcode::SetFillColor, attributes.fill_color),
        color(Opcode::SetFogColor, attributes.fog_color),
        color(Opcode::SetBlendColor, attributes.blend_color),
        color(Opcode::SetEnvColor, attributes.env_color),
    ];
    // A size word can be that of a load; only its fields matter.
    let size = |word: u64| word & !(0xff << 56) | (Opcode::SetTileSize as u64) << 56;
    let tiles = attributes.tiles.iter().flat_map(move |tile| {
        let sized = if tile.size == 0 { 0 } else { size(tile.size) };
        [tile.descriptor, sized]
    });
    // A register that was never set is zero, which is no command.
    set.into_iter().chain(tiles).filter(|word| *word != 0)
}

impl Capture {
    /// Starts a capture with the registers and the texture memory.
    #[must_use]
    pub fn new(pipeline: &Pipeline) -> Self {
        let mut out = Self {
            bytes: Vec::new(),
            seen: vec![0; BLOCKS / 64],
            noise: None,
        };
        out.bytes.extend_from_slice(&MAGIC);
        out.bytes
            .extend_from_slice(&[CAPTURE_VERSION, TEXTURE_MEMORY]);
        out.bytes.extend_from_slice(&pipeline.tmem.bytes);
        for word in registers(&pipeline.attributes) {
            out.command(&[word]);
        }
        out
    }

    /// Starts a new list (rule 4).
    pub fn new_list(&mut self) {
        self.seen.fill(0);
    }

    fn command(&mut self, words: &[u64]) {
        self.bytes.push(COMMAND);
        for word in words {
            self.bytes.extend_from_slice(&word.to_be_bytes());
        }
    }

    /// Runs a command, given with all its words, and records it. Returns its
    /// cost.
    pub fn execute(
        &mut self,
        pipeline: &mut Pipeline,
        words: &[u64],
        memory: &mut impl Dram,
    ) -> u32 {
        let noise = pipeline.rasterizer.noise;
        if self.noise != Some(noise) {
            self.bytes.push(NOISE);
            for register in noise.registers() {
                self.bytes.extend_from_slice(&register.to_be_bytes());
            }
        }
        let mut watch = Watch {
            capture: self,
            memory,
        };
        let clocks = pipeline.execute(words, &mut watch);
        self.command(words);
        self.noise = Some(pipeline.rasterizer.noise);
        clocks
    }

    /// The finished capture.
    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

/// Memory whose use is recorded.
struct Watch<'a, M> {
    capture: &'a mut Capture,
    memory: &'a mut M,
}

impl<M: Dram> Watch<'_, M> {
    fn touch(&mut self, address: u32) {
        let block = address as usize / 8 % BLOCKS;
        let (word, bit) = (block / 64, 1 << (block % 64));
        if self.capture.seen[word] & bit != 0 {
            return;
        }
        self.capture.seen[word] |= bit;
        let address = 8 * block as u32;
        let bytes = &mut self.capture.bytes;
        bytes.push(BLOCK);
        bytes.extend_from_slice(&address.to_be_bytes());
        let mut hidden = 0;
        for half in 0..4 {
            let (value, bits) = self.memory.read_half(address + 2 * half);
            bytes.extend_from_slice(&value.to_be_bytes());
            hidden = hidden << 2 | bits & 3;
        }
        bytes.push(hidden);
    }
}

impl<M: Dram> TextureSource for Watch<'_, M> {
    fn read(&mut self, address: u32) -> [u8; 8] {
        self.touch(address);
        self.touch(address.wrapping_add(7));
        self.memory.read(address)
    }
}

impl<M: Dram> Dram for Watch<'_, M> {
    fn read_half(&mut self, address: u32) -> (u16, u8) {
        self.touch(address);
        self.memory.read_half(address)
    }

    fn write_half(&mut self, address: u32, value: u16, hidden: u8) {
        self.touch(address);
        self.memory.write_half(address, value, hidden);
    }

    fn write_byte(&mut self, address: u32, value: u8, hidden: bool) {
        self.touch(address);
        self.memory.write_byte(address, value, hidden);
    }
}

/// One record of a capture.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Record<'a> {
    TextureMemory(&'a [u8; TMEM_BYTES]),
    Block {
        address: u32,
        /// Each halfword with its two hidden bits.
        halves: [(u16, u8); 4],
    },
    Command {
        words: [u64; MAX_WORDS],
        length: usize,
    },
    Noise(Noise),
}

/// Why a capture cannot be read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaptureError {
    /// The first bytes are not those of a capture.
    NotACapture,
    /// The capture has another version.
    Version(u8),
    /// A record has an unknown kind.
    Kind(u8),
    /// The bytes end inside a record.
    Short,
}

/// Reads the records of a capture in order.
#[derive(Clone, Debug)]
pub struct Records<'a> {
    rest: &'a [u8],
}

impl<'a> Records<'a> {
    /// Checks the start of a capture.
    ///
    /// # Errors
    ///
    /// Fails if the bytes are not a capture of this version.
    pub fn new(bytes: &'a [u8]) -> Result<Self, CaptureError> {
        let rest = bytes
            .strip_prefix(&MAGIC)
            .ok_or(CaptureError::NotACapture)?;
        match rest.split_first() {
            Some((&CAPTURE_VERSION, rest)) => Ok(Self { rest }),
            Some((&version, _)) => Err(CaptureError::Version(version)),
            None => Err(CaptureError::Short),
        }
    }

    fn take<const N: usize>(&mut self) -> Result<&'a [u8; N], CaptureError> {
        let (head, rest) = self
            .rest
            .split_first_chunk::<N>()
            .ok_or(CaptureError::Short)?;
        self.rest = rest;
        Ok(head)
    }

    fn record(&mut self) -> Result<Record<'a>, CaptureError> {
        let [kind] = *self.take()?;
        match kind {
            TEXTURE_MEMORY => Ok(Record::TextureMemory(self.take()?)),
            BLOCK => {
                let address = u32::from_be_bytes(*self.take()?);
                let value = u64::from_be_bytes(*self.take()?);
                let [hidden] = *self.take()?;
                let halves = core::array::from_fn(|half| {
                    let after = 3 - half;
                    ((value >> (16 * after)) as u16, hidden >> (2 * after) & 3)
                });
                Ok(Record::Block { address, halves })
            }
            COMMAND => {
                let mut words = [0; MAX_WORDS];
                words[0] = u64::from_be_bytes(*self.take()?);
                let length = Opcode::decode(words[0]).words();
                for word in &mut words[1..length] {
                    *word = u64::from_be_bytes(*self.take()?);
                }
                Ok(Record::Command { words, length })
            }
            NOISE => {
                let mut registers = [0; 3];
                for register in &mut registers {
                    *register = u32::from_be_bytes(*self.take()?);
                }
                Ok(Record::Noise(Noise::from_registers(registers)))
            }
            other => Err(CaptureError::Kind(other)),
        }
    }
}

impl<'a> Iterator for Records<'a> {
    type Item = Result<Record<'a>, CaptureError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.rest.is_empty() {
            return None;
        }
        let record = self.record();
        if record.is_err() {
            self.rest = &[];
        }
        Some(record)
    }
}

/// Replays a capture. Returns the cost of its commands, with those that set
/// the registers at the start.
///
/// # Errors
///
/// Fails at the first record that cannot be read; the records before it have
/// been replayed.
pub fn replay(
    bytes: &[u8],
    pipeline: &mut Pipeline,
    memory: &mut impl Dram,
) -> Result<u32, CaptureError> {
    let mut clocks = 0;
    for record in Records::new(bytes)? {
        match record? {
            Record::TextureMemory(bytes) => pipeline.tmem.bytes = *bytes,
            Record::Block { address, halves } => {
                for (index, (value, hidden)) in halves.into_iter().enumerate() {
                    memory.write_half(address + 2 * index as u32, value, hidden);
                }
            }
            Record::Command { words, length } => {
                clocks += pipeline.execute(&words[..length], memory);
            }
            Record::Noise(noise) => pipeline.rasterizer.noise = noise,
        }
    }
    Ok(clocks)
}
