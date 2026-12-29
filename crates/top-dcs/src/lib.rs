// SPDX-License-Identifier: MPL-2.0
//! Midway Digital Compression System, DCS 2K, 8K and ROM DCS2.
//!
//! ## Used in
//! T-Unit MKII and Killer Instinct use 2K, Wolf Unit MK3 and UMK3 use 8K.
//! Zeus DCS2 has different paging, explicit ACK and stereo routing. The
//! family connects the host controls, DSP bus and serial sink separately.
//!
//! ## Overview
//! The mono 10 MHz DSP owns internal RAM, bootstrap, clock dividers and SPORT1.
//! This chip supplies external words and receives completed signed mono
//! frames (320 clocks at divider 9, 31,250 samples/s). The family drains
//! samples before resampling. ROM is an immutable little-endian word image
//! with sockets on the low lane, including any reloads and erased holes.
//!
//! ## Register / port map (hex word addresses)
//! ```text
//! space       2K                         8K
//! PM 0800–1fff 3 views of 2048 x 24       6144 x 24
//! PM 3000–3003 open                       command / reply
//! DM 0000–07ff shared bits 23:8           private 2048 x 16
//! DM 0800–1fff shared bits 23:8 x 3       shared bits 23:8
//! DM 2000–2fff ROM bank (4096 words)      same
//! DM 3000–33ff bank select D10:0          3000 only
//! DM 3400–37ff command / reply            3400–3403 only
//! host status  bit 11 input empty, bit 10 output empty
//! ```
//!
//! ROM DCS2 at 16 MHz has a separate map (single-source \[3]). The
//! family receives alternating SPORT1 words directly for its two lanes.
//! DM 0400 command read / ACK write, 0401 reply, 0402 output control,
//! 0403 status, 0480–0483 SDRC. Bit 11 of 0480 enables PM 0800–3fff
//! and DM 0800–37ff. Bit 12 removes the first 4K DM window and switches
//! the second to another 4K. Bit 5 enables ROM, bits 1:0 select the base,
//! bit 4 selects 1K instead of 4K. 0482 selects the extended page.
//! Unpopulated bytes read high. U-6360 covers overlay and ACK timing.
//!
//! ## Behaviour and quirks
//! 1. On mono boards PM and DM see the same three byte lanes. A DM store changes only
//!    the upper pair. Neither private DM nor internal DSP PM aliases this
//!    array. \[1]\[2] (single-source)
//! 2. A posted command replaces the pending word and holds IRQ2 until
//!    acknowledged (by a read on mono, a write on DCS2). The reply latch has its own read acknowledgement. Host
//!    strobes belong to the family. \[1] (single-source)
//! 3. External reset clears the bank, both full flags and DAC queue.
//!    A software reboot takes bytes from the selected bank. \[1] (single-source)
//!
//! ## Known unknowns
//! * U-6473 — Wolf PM latch wiring.
//! * U-6474 / U-6331 — serial phase at the DAC.
//! * U-6330 — socket holes, driven lanes and host collisions.
//!
//! ## References
//! 1. Killer Instinct study §5, docs/research/killer-instinct/README.md:239–326.
//!    MAME 7713cf7196a5f412c206117ce2c0d01320e5379f,
//!    src/mame/shared/dcs.cpp:174–217,273–323,476–496,755–790,909–939,
//!    1456–1596,1866–1887,1960–2094.
//! 2. Midway MK study §4.4, docs/research/midway-mk/README.md:297–323.
//!    Zeus comparison, docs/research/midway-zeus/README.md:562–595.
//! 3. docs/research/midway-zeus/README.md:562–631, MAME
//!    163c0f30944484b8689670514e2d4e06ffbf1f40,
//!    src/mame/shared/dcs.cpp:954–1044,1456–1658.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;
mod stereo;
use alloc::sync::Arc;
use top_state::{MemBlock, MemClass, MemId, Pod, StateError, Stateful};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Dcs2K,
    Dcs8K,
    Dcs2Rom,
}

pub const INPUT_EMPTY: u16 = 1 << 11;
pub const OUTPUT_EMPTY: u16 = 1 << 10;
pub const CLOCK_HZ: u32 = 10_000_000;
pub const SAMPLE_HZ: u32 = 31_250;
const FIFO: u16 = 1024;

#[derive(Clone, Copy, Pod, Debug, PartialEq, Eq)]
pub struct State {
    #[id(1)]
    bank: u16,
    #[id(2)]
    command: Option<u16>,
    #[id(3)]
    reply: Option<u16>,
    #[id(4)]
    reset: bool,
    #[id(5)]
    head: u16,
    #[id(6)]
    count: u16,
    #[id(7)]
    overrun: bool,
    #[id(8)]
    serial: u16,
}

impl State {
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            bank: 0,
            command: None,
            reply: None,
            reset: false,
            head: 0,
            count: 0,
            overrun: false,
            serial: 0,
        }
    }
}

pub struct DcsBoard {
    variant: Variant,
    rom: Arc<[u8]>,
    state: State,
    // Shared triples, then private pairs if fitted, then queued DAC words.
    storage: MemBlock,
}

impl Variant {
    const fn ram_bytes(self) -> usize {
        match self {
            Self::Dcs2Rom => stereo::BYTES,
            Self::Dcs2K => 2048 * 3,
            Self::Dcs8K => 6144 * 3 + 2048 * 2,
        }
    }
}

impl DcsBoard {
    #[must_use]
    pub fn new(variant: Variant, id: MemId, rom: Arc<[u8]>) -> Self {
        Self {
            variant,
            rom,
            state: State::power_on(),
            storage: MemBlock::new(
                id,
                MemClass::Volatile,
                variant.ram_bytes() + usize::from(FIFO) * 2,
            ),
        }
    }

    /// Drive the same asserted level on the DSP. Release starts its boot sequencer.
    pub fn reset_line(&mut self, asserted: bool) {
        if asserted {
            self.state = State::power_on();
            if self.variant == Variant::Dcs2Rom {
                self.clear_controls();
            }
        }
        self.state.reset = asserted;
    }

    #[must_use]
    pub const fn reset_asserted(&self) -> bool {
        self.state.reset
    }

    pub fn post_command(&mut self, word: u16) {
        if !self.state.reset {
            self.state.command = Some(word);
        }
    }

    #[must_use]
    pub const fn input_empty(&self) -> bool {
        self.state.command.is_none()
    }
    #[must_use]
    pub const fn irq2(&self) -> bool {
        self.state.command.is_some()
    }
    #[must_use]
    pub const fn output_full(&self) -> bool {
        self.state.reply.is_some()
    }
    #[must_use]
    pub const fn status(&self) -> u16 {
        let input = if self.irq2() { 0 } else { INPUT_EMPTY };
        let output = if self.output_full() { 0 } else { OUTPUT_EMPTY };
        input | output
    }
    #[must_use]
    pub const fn peek_reply(&self) -> Option<u16> {
        self.state.reply
    }
    pub fn take_reply(&mut self) -> Option<u16> {
        self.state.reply.take()
    }

    #[must_use]
    pub const fn bank(&self) -> u16 {
        self.state.bank
    }

    fn rom_word(&self, offset: u16) -> u16 {
        let i = (usize::from(self.state.bank) * 4096 + usize::from(offset & 0xfff)) * 2;
        u16::from_le_bytes([
            self.rom.get(i).copied().unwrap_or(0xff),
            self.rom.get(i + 1).copied().unwrap_or(0xff),
        ])
    }
    #[must_use]
    pub fn boot_rom_read(&self, offset: u16) -> u8 {
        if self.variant == Variant::Dcs2Rom {
            return self.stereo_rom(4096, offset & 0xfff).to_le_bytes()[0];
        }
        self.rom_word(offset).to_le_bytes()[0]
    }

    fn ram_offset(&self, address: u16) -> usize {
        let a = usize::from(address);
        match self.variant {
            Variant::Dcs2Rom => unreachable!(),
            Variant::Dcs2K => (a & 0x7ff) * 3,
            Variant::Dcs8K if a < 0x800 => 6144 * 3 + a * 2,
            Variant::Dcs8K => (a - 0x800) * 3,
        }
    }

    fn pair(&self, i: usize) -> u16 {
        let bytes = self.storage.bytes();
        u16::from_be_bytes([bytes[i], bytes[i + 1]])
    }
    fn store(&mut self, i: usize, data: &[u8]) {
        let ok = self.storage.write(i, data);
        debug_assert!(ok);
    }

    fn latch(&self, a: u16) -> bool {
        match self.variant {
            Variant::Dcs2Rom => false,
            Variant::Dcs2K => (0x3400..=0x37ff).contains(&a),
            Variant::Dcs8K => (0x3400..=0x3403).contains(&a),
        }
    }
    fn pm_latch(&self, a: u16) -> bool {
        self.variant == Variant::Dcs8K && (0x3000..=0x3003).contains(&a)
    }
    /// Inspect a bus word without acknowledging a command.
    #[must_use]
    pub fn peek_dm(&self, address: u16) -> u16 {
        if self.variant == Variant::Dcs2Rom {
            return self.stereo_dm(address & 0x3fff);
        }
        match address & 0x3fff {
            a @ 0..=0x1fff => self.pair(self.ram_offset(a)),
            a @ 0x2000..=0x2fff => self.rom_word(a),
            a if self.latch(a) => self.state.command.unwrap_or(0xffff),
            _ => 0xffff,
        }
    }
    pub fn read_dm(&mut self, address: u16) -> u16 {
        let value = self.peek_dm(address);
        if self.latch(address & 0x3fff) {
            self.state.command = None;
        }
        value
    }
    pub fn write_dm(&mut self, address: u16, value: u16) {
        if self.state.reset {
            return;
        }
        let a = address & 0x3fff;
        if self.variant == Variant::Dcs2Rom {
            self.stereo_write_dm(a, value);
            return;
        }
        if a < 0x2000 {
            self.store(self.ram_offset(a), &value.to_be_bytes());
        } else if a == 0x3000 || (self.variant == Variant::Dcs2K && (0x3000..=0x33ff).contains(&a))
        {
            self.state.bank = value & 0x7ff;
        } else if self.latch(a) {
            self.state.reply = Some(value);
        }
    }

    #[must_use]
    pub fn peek_pm(&self, address: u16) -> u32 {
        if self.variant == Variant::Dcs2Rom {
            return self.stereo_pm(address & 0x3fff);
        }
        let a = address & 0x3fff;
        if (0x800..=0x1fff).contains(&a) {
            let i = self.ram_offset(a);
            (u32::from(self.pair(i)) << 8) | u32::from(self.storage.bytes()[i + 2])
        } else if self.pm_latch(a) {
            u32::from(self.state.command.unwrap_or(0xffff)) << 8
        } else {
            0xff_ffff
        }
    }
    pub fn read_pm(&mut self, address: u16) -> u32 {
        let value = self.peek_pm(address);
        if self.pm_latch(address & 0x3fff) {
            self.state.command = None;
        }
        value
    }
    pub fn write_pm(&mut self, address: u16, value: u32) {
        if self.state.reset {
            return;
        }
        let a = address & 0x3fff;
        if self.variant == Variant::Dcs2Rom {
            self.stereo_write_pm(a, value);
            return;
        }
        let [_, hi, lo, px] = value.to_be_bytes();
        if (0x800..=0x1fff).contains(&a) {
            self.store(self.ram_offset(a), &[hi, lo, px]);
        } else if self.pm_latch(a) {
            self.state.reply = Some(u16::from_be_bytes([hi, lo]));
        }
    }

    /// Clock the AD1851 serial register. The board supplies a latch edge
    /// with the last bit of the word (phase under U-6474).
    pub fn clock_dac_bit(&mut self, data: bool, latch: bool) {
        if self.state.reset {
            return;
        }
        self.state.serial = (self.state.serial << 1) | u16::from(data);
        if latch {
            self.push_dac_sample(i16::from_be_bytes(self.state.serial.to_be_bytes()));
        }
    }
    /// The mixer must drain within 1024 frames. Overrun drops the oldest
    /// unread sample without stalling the serial clock.
    pub fn push_dac_sample(&mut self, sample: i16) {
        if self.state.reset {
            return;
        }
        self.state.serial = u16::from_be_bytes(sample.to_be_bytes());
        if self.state.count == FIFO {
            self.state.overrun = true;
            self.state.head = (self.state.head + 1) % FIFO;
            self.state.count -= 1;
        }
        let tail = (self.state.head + self.state.count) % FIFO;
        self.store(
            self.variant.ram_bytes() + 2 * usize::from(tail),
            &sample.to_be_bytes(),
        );
        self.state.count += 1;
    }
    #[must_use]
    pub const fn overrun(&self) -> bool {
        self.state.overrun
    }
    pub fn pop_sample(&mut self) -> Option<i16> {
        if self.state.count == 0 {
            return None;
        }
        let pos = self.variant.ram_bytes() + usize::from(self.state.head) * 2;
        self.state.head = (self.state.head + 1) % FIFO;
        self.state.count -= 1;
        Some(i16::from_be_bytes(self.pair(pos).to_be_bytes()))
    }
}

impl Stateful for DcsBoard {
    type Scalars = State;
    type Config = Variant;
    const CHUNK: [u8; 4] = *b"DCS0";
    const VERSION: u16 = 1;
    fn config(&self) -> &Variant {
        &self.variant
    }
    fn save_scalars(&self, out: &mut State) {
        *out = self.state;
    }
    fn load_scalars(&mut self, src: &State) {
        self.state = *src;
    }
    fn validate(s: &State, variant: &Variant) -> Result<(), StateError> {
        let last_bank = if *variant == Variant::Dcs2Rom {
            0x1fff
        } else {
            0x7ff
        };
        if s.bank > last_bank
            || s.head >= FIFO
            || s.count > FIFO
            || (s.reset
                && (s.command.is_some() || s.reply.is_some() || s.count != 0 || s.bank != 0))
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, mut visit: F) {
        visit(&self.storage);
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut visit: F) {
        visit(&mut self.storage);
    }
}
