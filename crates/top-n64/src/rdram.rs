// SPDX-License-Identifier: MPL-2.0
//! RDRAM: the modules, their registers, and the ninth bit of each byte
//! (`doc-verified` \[12] unless a rule says otherwise).
//!
//! 1. Memory comes in modules of 2 MiB here: two on the board, two more in
//!    the Expansion Pak. A board with one chip of 4 MiB has the same map.
//! 2. A module answers memory requests when it is enabled and its identity
//!    register holds the upper bits of the address. After a reset all are
//!    disabled with identity 0. The boot code places and enables them.
//! 3. Module registers are at `0x03F0_0000`, 1 KiB for each identity, and at
//!    `0x03F8_0000` for a write to all modules. The registers repeat every
//!    64 bytes, numbers 10 to 15 read zero, and in the upper 512 bytes the
//!    row register takes the place of number 0.
//! 4. A read needs an enabled module. A write also reaches the first module
//!    of the chain that is not enabled.
//! 5. After a reset a module takes write data three memory cycles late. A
//!    register write then works only as part of a repeated write of 16 bytes
//!    or more (see [`crate::mi::Mi::take_repeat`]), and with the two halves
//!    of the word exchanged. The delay register changes that.
//! 6. The mode register holds the output current. A read inverts the
//!    current field and the multiplier bit. A module that drives too little
//!    current cannot be read. The boot code searches the limit; its value
//!    differs between consoles and is [`NEEDED_CURRENT`] here (`reference`
//!    \[10], U-5159).
//! 7. A request without a module that answers reads zero, is lost as a
//!    write, and sets the missing-acknowledge error. From 8 MiB on it also
//!    sets the over-range error (`doc-verified` \[11]). On a console some
//!    words there show a module register; that has no model (U-5159).
//! 8. The processor and the transfers write the ninth bits too: both bits of
//!    a halfword take its lowest bit. A single byte at an even address
//!    clears its ninth bit (`reference` \[10], U-5160).
//! 9. In the `EBus` mode of the MIPS interface the processor sees the ninth
//!    bits: a word holds those of its four bytes in bits 3 to 0. A write
//!    stores the word as well (`reference` \[10], U-5160).
//! 10. In the repeat mode one write covers up to 128 bytes with a pattern of
//!     8 bytes. A narrow write gives the whole word on the bus, twice
//!     (`hardware-verified` \[7], `mi/repeat.rs`).
//!
//! The address swap register is stored but does nothing: the interface
//! cannot follow open rows with it, and no known program sets it.

#![allow(
    clippy::cast_possible_truncation,
    reason = "sizes and offsets are below 8 MiB, and fields are fixed-width bit patterns"
)]

use top_rdp::{BandMemory, Dram, TextureSource};
use top_state::{MemBlock, MemClass, MemId, pod_struct};

use crate::map::{RDRAM_BYTES, RDRAM_EXPANDED_BYTES};
use crate::mi::{Mi, state};
use crate::ram::{Ram, bus_word};
use crate::ri::{self, Ri};

/// Bytes of a module.
pub const MODULE_BYTES: usize = 2 * 1024 * 1024;

/// Most modules of a console.
pub const MODULES: usize = RDRAM_EXPANDED_BYTES / MODULE_BYTES;

/// Current, 0 to 63, from which on a module can be read (rule 6).
pub const NEEDED_CURRENT: u32 = 14;

/// Device type of the modules: 2 KiB rows with nine bits for each byte, two
/// banks of 512 rows. It is the value that the page shows.
pub const DEVICE_TYPE: u32 = 0xb419_0010;

/// Manufacturer register: the code of NEC, with a zero code of its own.
pub const MANUFACTURER: u32 = 0x0000_0500;

/// Bytes that a repeated write needs to reach a module after a reset.
const LATE_WRITE_BYTES: u32 = 16;

const DELAY_FIELDS: u32 = 0x3838_1838;
/// Sizes of the fields of the delay register, which it shows on a read.
const DELAY_SIZES: u32 = 0x0303_0203;
const MODE_ENABLE: u32 = 1 << 25;
/// The current field and the multiplier bit.
const MODE_INVERTED: u32 = 0x40c0_c0c0;

/// Registers of a module.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Module {
    /// Registers 0 to 9 as written.
    registers: [u32; 10],
    row: u32,
}

impl Default for Module {
    fn default() -> Self {
        let mut registers = [0; 10];
        registers[0] = DEVICE_TYPE;
        // Write data four cycles after the request.
        registers[2] = 4 << 3;
        registers[9] = MANUFACTURER;
        Self { registers, row: 0 }
    }
}

impl Module {
    /// A module that the boot code placed at an index.
    const fn booted(index: u32) -> Self {
        let registers = [
            DEVICE_TYPE,
            index << 27,
            0x2838_1808,
            0xc400_0000 | MODE_ENABLE,
            0,
            0,
            0,
            0,
            0,
            MANUFACTURER,
        ];
        Self { registers, row: 0 }
    }

    const fn enabled(&self) -> bool {
        self.registers[3] & MODE_ENABLE != 0
    }

    /// Address bits 35 to 20 that the module compares; it ignores bit 20.
    const fn identity(&self) -> u32 {
        let value = self.registers[1];
        value >> 26 & 0x3f
            | (value >> 23 & 1) << 6
            | (value >> 8 & 0xff) << 7
            | (value >> 7 & 1) << 15
    }

    const fn is_at(&self, upper: u32) -> bool {
        self.identity() >> 1 == upper >> 1
    }

    /// Output current, 0 to 63.
    const fn current(&self) -> u32 {
        let value = !self.registers[3];
        value >> 6 & 1
            | (value >> 14 & 1) << 1
            | (value >> 22 & 1) << 2
            | (value >> 7 & 1) << 3
            | (value >> 15 & 1) << 4
            | (value >> 23 & 1) << 5
    }

    const fn readable(&self) -> bool {
        self.current() >= NEEDED_CURRENT
    }

    /// Register at an offset in the 1 KiB of the module, `None` for the row.
    const fn number(offset: u32) -> Option<usize> {
        let number = (offset >> 2 & 15) as usize;
        if offset & 0x200 != 0 && number == 0 {
            None
        } else {
            Some(number)
        }
    }

    fn read(&self, offset: u32) -> u32 {
        let Some(number) = Self::number(offset) else {
            return self.row;
        };
        let value = self.registers.get(number).copied().unwrap_or(0);
        match number {
            2 => value | DELAY_SIZES,
            3 => value ^ MODE_INVERTED,
            _ => value,
        }
    }

    fn write(&mut self, offset: u32, value: u32, repeated: u32) {
        let on_time = self.registers[2] >> 3 & 7 == 1;
        let value = match (on_time, repeated >= LATE_WRITE_BYTES) {
            (true, _) => value,
            (false, true) => value.rotate_left(16),
            (false, false) => return,
        };
        match Self::number(offset) {
            None => self.row = value,
            Some(2) => self.registers[2] = value & DELAY_FIELDS,
            Some(number @ (1 | 3..=8)) => self.registers[number] = value,
            Some(_) => {}
        }
    }
}

/// Registers of the interface and of all modules, for a saved state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Channel {
    pub ri: Ri,
    pub modules: [Module; MODULES],
}

impl Default for Channel {
    fn default() -> Self {
        Self::blank()
    }
}

impl Channel {
    /// The value before anything has happened.
    fn blank() -> Self {
        Self {
            ri: Ri::default(),
            modules: [Module::default(); MODULES],
        }
    }
}

/// The two stores in a saved state (ADR-0059 §3).
const BYTES: MemId = MemId {
    path: [0; 4],
    key: 1,
};
const NINTH: MemId = MemId {
    path: [0; 4],
    key: 2,
};

/// Main memory with its controller.
pub struct Rdram {
    bytes: MemBlock,
    /// Ninth bits, one byte for eight; bit 7 belongs to the first byte.
    ninth: MemBlock,
    channel: Channel,
    /// Every module is at its place and readable, so an address is an index.
    /// Follows from `channel`.
    direct: bool,
}

impl core::fmt::Debug for Rdram {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Rdram")
            .field("fitted", &self.fitted())
            .field("channel", &self.channel)
            .finish_non_exhaustive()
    }
}

impl Rdram {
    /// Memory after power-up, filled with zeroes.
    #[must_use]
    pub fn new(expansion_pak: bool) -> Self {
        let bytes = if expansion_pak {
            RDRAM_EXPANDED_BYTES
        } else {
            RDRAM_BYTES
        };
        Self {
            bytes: MemBlock::new(BYTES, MemClass::Volatile, bytes),
            ninth: MemBlock::new(NINTH, MemClass::Volatile, bytes / 8),
            channel: Channel::default(),
            direct: false,
        }
    }

    /// Puts the registers in the state that the boot code leaves.
    pub fn boot(&mut self) {
        let mut modules = [Module::default(); MODULES];
        for (index, module) in (0..).zip(&mut modules[..self.fitted()]) {
            *module = Module::booted(index);
        }
        self.set_channel(Channel {
            ri: Ri::booted(self.fitted() as u32),
            modules,
        });
    }

    /// Number of modules.
    #[must_use]
    pub fn fitted(&self) -> usize {
        self.bytes.len() / MODULE_BYTES
    }

    /// All bytes, in the order of the modules.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        self.bytes.bytes()
    }

    /// All ninth bits, one byte for eight; bit 7 belongs to the first byte.
    #[must_use]
    pub fn ninth(&self) -> &[u8] {
        self.ninth.bytes()
    }

    /// Both stores: the bytes and the ninth bits.
    #[must_use]
    pub const fn blocks(&self) -> [&MemBlock; 2] {
        [&self.bytes, &self.ninth]
    }

    pub const fn blocks_mut(&mut self) -> [&mut MemBlock; 2] {
        [&mut self.bytes, &mut self.ninth]
    }

    /// Writes bytes that [`Rdram::request`] has found.
    fn put(&mut self, index: usize, bytes: &[u8]) {
        let written = self.bytes.write(index, bytes);
        debug_assert!(written, "a found address is inside the store");
    }

    #[must_use]
    pub const fn channel(&self) -> &Channel {
        &self.channel
    }

    pub fn set_channel(&mut self, channel: Channel) {
        self.channel = channel;
        self.direct = channel.ri.active()
            && (0..)
                .zip(&channel.modules[..self.fitted()])
                .all(|(index, module)| {
                    module.enabled() && module.readable() && module.is_at(2 * index)
                });
    }

    /// Reads a register of the interface.
    #[must_use]
    pub const fn read_interface(&self, address: u32) -> u32 {
        self.channel.ri.read(address)
    }

    /// Writes a register of the interface.
    pub fn write_interface(&mut self, address: u32, value: u32) {
        let mut channel = self.channel;
        channel.ri.write(address, value);
        self.set_channel(channel);
    }

    /// Reads a module register (rules 3 and 4).
    #[must_use]
    pub fn read_register(&self, address: u32) -> u32 {
        if address & 0x8_0000 != 0 || !self.channel.ri.active() {
            return 0;
        }
        self.channel.modules[..self.fitted()]
            .iter()
            .find(|module| module.enabled() && module.is_at(address >> 10 & 0x1ff))
            .map_or(0, |module| module.read(address & 0x3ff))
    }

    /// Writes a module register, as a repeated write of `repeated` bytes or
    /// as a plain one, which is 0 (rules 3 to 5).
    pub fn write_register(&mut self, address: u32, value: u32, repeated: u32) {
        if !self.channel.ri.active() {
            return;
        }
        let mut channel = self.channel;
        let all = address & 0x8_0000 != 0;
        let mut chain_goes_on = true;
        for module in &mut channel.modules[..self.fitted()] {
            let reached = chain_goes_on && module.is_at(address >> 10 & 0x1ff);
            chain_goes_on &= module.enabled();
            if all || reached {
                module.write(address & 0x3ff, value, repeated);
                if !all {
                    break;
                }
            }
        }
        self.set_channel(channel);
    }

    /// Index in the store of an address, and whether the module can be read.
    fn find(&self, address: u32) -> Option<(usize, bool)> {
        let address = address as usize;
        if self.direct {
            return (address < self.bytes.len()).then_some((address, true));
        }
        if !self.channel.ri.active() {
            return None;
        }
        let upper = (address / MODULE_BYTES * 2) as u32;
        self.channel.modules[..self.fitted()]
            .iter()
            .position(|module| module.enabled() && module.is_at(upper))
            .map(|index| {
                let readable = self.channel.modules[index].readable();
                (index * MODULE_BYTES + address % MODULE_BYTES, readable)
            })
    }

    /// Finds an address and reports the errors of rule 7.
    fn request(&mut self, address: u32) -> Option<(usize, bool)> {
        // No error can come from an address inside the fitted modules.
        const { assert!(RDRAM_EXPANDED_BYTES <= ri::OVER_RANGE as usize) };
        if self.direct && (address as usize) < self.bytes.len() {
            return Some((address as usize, true));
        }
        self.request_mapped(address)
    }

    /// The same with the places of the modules and the errors.
    #[cold]
    fn request_mapped(&mut self, address: u32) -> Option<(usize, bool)> {
        let found = self.find(address);
        if address >= ri::OVER_RANGE {
            self.channel.ri.report(ri::error::OVER_RANGE);
        }
        if found.is_none() {
            self.channel.ri.report(ri::error::MISSING_ACK);
        }
        found
    }

    /// Ninth bits of the 8 bytes around an index, moved so that the bit of
    /// the byte at the index is bit 7.
    fn ninth_from(&self, index: usize) -> u32 {
        u32::from(self.ninth.bytes()[index / 8]) << (index % 8) & 0xff
    }

    fn set_ninth(&mut self, index: usize, bit: bool) {
        let mask = 0x80 >> (index % 8);
        let byte = self.ninth.bytes()[index / 8];
        let value = byte & !mask | if bit { mask } else { 0 };
        let written = value == byte || self.ninth.set(index / 8, value);
        debug_assert!(written, "a found address is inside the store");
    }

    /// Sets the ninth bits of a halfword, bit 1 for its first byte.
    fn set_ninths(&mut self, index: usize, bits: u8) {
        let shift = 6 - ((index % 8) & 6);
        let byte = self.ninth.bytes()[index / 8];
        let value = byte & !(3 << shift) | (bits & 3) << shift;
        let written = value == byte || self.ninth.set(index / 8, value);
        debug_assert!(written, "a found address is inside the store");
    }

    /// Stores bytes with the ninth bits of rule 8.
    fn store(&mut self, start: usize, bytes: &[u8]) {
        self.put(start, bytes);
        if start % 8 == 0 && bytes.len() % 8 == 0 {
            // Whole halfwords: both bits are the lowest bit of the second byte.
            for (index, bytes) in (start / 8..).zip(bytes.chunks_exact(8)) {
                let value = [1, 3, 5, 7]
                    .into_iter()
                    .fold(0, |value, at| (value << 2) | (3 * (bytes[at] & 1)));
                let written = value == self.ninth.bytes()[index] || self.ninth.set(index, value);
                debug_assert!(written, "a found address is inside the store");
            }
            return;
        }
        for (index, value) in (start..).zip(bytes) {
            let bit = value & 1 != 0;
            if index % 2 == 0 {
                self.set_ninth(index, false);
            } else {
                self.set_ninth(index, bit);
                if index > start {
                    self.set_ninth(index - 1, bit);
                }
            }
        }
    }

    /// A read by the processor of 1, 2, 4 or 8 bytes at an aligned address.
    pub fn processor_read(&mut self, mi: &Mi, address: u32, bytes: u32) -> u64 {
        let mut value = [0; 8];
        let used = &mut value[8 - bytes as usize..];
        if mi.mode & state::EBUS == 0 {
            Ram::read(self, address, used);
        } else if let Some((index, true)) = self.request(address) {
            for (offset, byte) in (index..).zip(used) {
                if offset % 4 == 3 {
                    *byte = (self.ninth_from(offset & !3) >> 4) as u8;
                }
            }
        }
        u64::from_be_bytes(value)
    }

    /// A write by the processor of the low `bytes` bytes of a register, 1 to
    /// 8, that does not cross a multiple of 8.
    pub fn processor_write(&mut self, mi: &mut Mi, address: u32, bytes: u32, register: u64) {
        if let Some(covered) = mi.take_repeat(address) {
            self.fill(address, bytes, register, covered);
            return;
        }
        let value = register.to_be_bytes();
        let value = &value[8 - bytes as usize..];
        let Some((index, _)) = self.request(address) else {
            return;
        };
        if mi.mode & state::EBUS == 0 {
            self.store(index, value);
            return;
        }
        self.put(index, value);
        for at in index..index + value.len() {
            // The byte with the ninth bits of its word, if it was written.
            let bits = value.get((at | 3) - index).copied().unwrap_or(0);
            self.set_ninth(at, bits >> (3 - at % 4) & 1 != 0);
        }
    }

    /// The repeated write of rule 10.
    fn fill(&mut self, address: u32, bytes: u32, register: u64, covered: u32) {
        let pattern = if bytes > 4 {
            register.to_be_bytes()
        } else {
            let word = bus_word(address, register as u32, bytes);
            (u64::from(word) << 32 | u64::from(word)).to_be_bytes()
        };
        let mut block = [0; 128];
        let block = &mut block[..covered as usize];
        for (at, byte) in (address..).zip(block.iter_mut()) {
            *byte = pattern[(at & 7) as usize];
        }
        let page_end = 0x800 - (address & 0x7ff);
        let (first, wrapped) = block.split_at(covered.min(page_end) as usize);
        Ram::write(self, address, first);
        if !wrapped.is_empty() {
            Ram::write(self, address & !0x7ff, wrapped);
        }
    }

    /// Bytes from an address to the end of its module.
    const fn left(address: u32) -> usize {
        MODULE_BYTES - address as usize % MODULE_BYTES
    }
}

impl Ram for Rdram {
    fn read(&mut self, address: u32, bytes: &mut [u8]) {
        let (first, rest) = bytes.split_at_mut(bytes.len().min(Self::left(address)));
        match self.request(address) {
            Some((index, true)) => {
                first.copy_from_slice(&self.bytes.bytes()[index..index + first.len()]);
            }
            _ => first.fill(0),
        }
        if !rest.is_empty() {
            let next = address.wrapping_add(first.len() as u32);
            Ram::read(self, next, rest);
        }
    }

    fn write(&mut self, address: u32, bytes: &[u8]) {
        let (first, rest) = bytes.split_at(bytes.len().min(Self::left(address)));
        if let Some((index, _)) = self.request(address) {
            self.store(index, first);
        }
        if !rest.is_empty() {
            Ram::write(self, address.wrapping_add(first.len() as u32), rest);
        }
    }
}

impl TextureSource for Rdram {
    fn read(&mut self, address: u32) -> [u8; 8] {
        if self.direct {
            let from = self.bytes.bytes().get(address as usize..);
            if let Some(bytes) = from.and_then(|bytes| bytes.first_chunk()) {
                return *bytes;
            }
        }
        let mut bytes = [0; 8];
        Ram::read(self, address, &mut bytes);
        bytes
    }
}

impl top_rsp::Ram for Rdram {
    fn read(&mut self, address: u32) -> [u8; 8] {
        TextureSource::read(self, address)
    }

    fn write(&mut self, address: u32, value: [u8; 8]) {
        Ram::write(self, address, &value);
    }
}

impl Dram for Rdram {
    fn read_half(&mut self, address: u32) -> (u16, u8) {
        let Some((index, true)) = self.request(address & !1) else {
            return (0, 0);
        };
        let value = u16::from_be_bytes([self.bytes.bytes()[index], self.bytes.bytes()[index + 1]]);
        (value, (self.ninth_from(index) >> 6) as u8)
    }

    fn read_halves(&mut self, address: u32, halves: &mut [(u16, u8)]) -> bool {
        let address = address & !1;
        let length = 2 * halves.len();
        // The addresses of one module follow each other in the store, and so
        // do all that are below its end while the channel is direct.
        let there = address < ri::OVER_RANGE && (self.direct || length <= Self::left(address));
        let Some((index, true)) = self.find(address).filter(|_| there) else {
            return false;
        };
        let Some(bytes) = self.bytes.bytes().get(index..index + length) else {
            return false;
        };
        for ((half, bytes), at) in halves
            .iter_mut()
            .zip(bytes.chunks_exact(2))
            .zip((index..).step_by(2))
        {
            let value = u16::from_be_bytes([bytes[0], bytes[1]]);
            *half = (value, (self.ninth_from(at) >> 6) as u8);
        }
        true
    }

    fn write_half(&mut self, address: u32, value: u16, hidden: u8) {
        if let Some((index, _)) = self.request(address & !1) {
            self.put(index, &value.to_be_bytes());
            self.set_ninths(index, hidden);
        }
    }

    fn write_byte(&mut self, address: u32, value: u8, hidden: bool) {
        if let Some((index, _)) = self.request(address) {
            self.put(index, &[value]);
            self.set_ninth(index, hidden);
        }
    }
}

impl BandMemory for Rdram {
    fn can_slice(&self, start: u32, end: u32) -> bool {
        self.direct
            && start <= end
            && (end as usize) <= self.bytes.len()
            && start & 1 == 0
            && end & 1 == 0
    }

    fn read_band(&self, start: u32, bytes: &mut [u8], ninth: &mut [u8]) {
        let start = start as usize;
        bytes.copy_from_slice(&self.bytes.bytes()[start..start + bytes.len()]);
        let raw = self.ninth.bytes();
        for (offset, dst) in ninth.iter_mut().enumerate() {
            let byte_idx = start + 2 * offset;
            let shift = 6 - ((byte_idx & 7) & 6);
            *dst = (raw[byte_idx >> 3] >> shift) & 3;
        }
    }

    fn write_band(&mut self, start: u32, bytes: &[u8], ninth: &[u8]) {
        let start = start as usize;
        self.put(start, bytes);
        let mut i = 0;
        while i < ninth.len() && (start + 2 * i) % 8 != 0 {
            self.set_ninths(start + 2 * i, ninth[i]);
            i += 1;
        }
        while i + 4 <= ninth.len() {
            let packed = ((ninth[i] & 3) << 6)
                | ((ninth[i + 1] & 3) << 4)
                | ((ninth[i + 2] & 3) << 2)
                | (ninth[i + 3] & 3);
            let idx = (start + 2 * i) >> 3;
            if packed != self.ninth.bytes()[idx] {
                let written = self.ninth.set(idx, packed);
                debug_assert!(written, "a sliced address is inside the store");
            }
            i += 4;
        }
        while i < ninth.len() {
            self.set_ninths(start + 2 * i, ninth[i]);
            i += 1;
        }
    }
}

pod_struct!(Module { 1 => registers: [u32; 10], 2 => row: u32 });
pod_struct!(Channel { 1 => ri: Ri, 2 => modules: [Module; MODULES] });
