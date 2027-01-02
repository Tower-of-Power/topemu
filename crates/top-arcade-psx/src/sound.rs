// SPDX-License-Identifier: MPL-2.0
//! Sound section of the Capcom ZN game board: Z80, DL-1425 and samples.
//!
//! # Overview
//! The game board carries its own sound processor. The main processor sends
//! it one byte at a time and never reads anything back. The DL-1425 is a WE
//! DSP16A with Capcom's external logic, the same device as on CPS-2. The Z80
//! runs at 8 MHz and the DSP at 30 million machine cycles a second, so
//! [`SOUND_HZ`] is 120 MHz: 15 ticks for a Z80 clock and four for a DSP
//! cycle. A machine converts the time of each command to this grid, advances
//! the section to it and then sends the command. Gallop Racer leaves the ROM
//! sockets empty. Its section is [`Profile::Empty`].
//!
//! # Register map
//! ```text
//! Z80 memory                          Z80 input and output, A7..0
//! 0000-7fff R  program                00 R  command, and release NMI
//! 8000-bfff R  program bank
//! d000/1    W  sample value hi/lo     program image
//! d002      W  submit its address     bank n starts at 8000 + n * 4000
//! d003      W  program bank, D3..0
//! d007      R  ready in D7
//! f000-ffff RW private RAM
//! ```
//!
//! # Behaviour and quirks
//! 1. A command waits in one byte and raises NMI. Reading port 0 takes the
//!    byte and releases the line. Single-source \[1].
//! 2. A second command before that read replaces the byte. The line is
//!    already high, so it makes no new edge. Choice, U-6002.
//! 3. INT rises 250 times a second and stays until the processor accepts it.
//!    The rate was measured on CPS-2 and assumed here. Single-source \[1].
//! 4. The image has room for 14 banks. Banks 14 and 15, an empty second
//!    socket and every address without a device read FF. Choice.
//! 5. At the same tick the DSP goes first, then INT rises, then the Z80
//!    takes its clock. The order follows the CPS-2 section \[2].
//! 6. With empty ROM sockets the comparison keeps the Z80 in reset \[3].
//!    Nobody then talks to the DSP, so that this model keeps the whole
//!    section in reset. Its output is silence, and it drops the commands.
//!    Choice.
//!
//! # Known unknowns
//! U-6002 the interrupt source and a lost command, U-5660 and U-5661 the
//! handshake and the serial pins of the DL-1425.
//!
//! # References
//! - \[1] `docs/research/psx-arcade/README.md` §5 and its source Z: MAME
//!   7713cf7196a5f412c206117ce2c0d01320e5379f, src/mame/sony/zn.cpp:585-663.
//! - \[2] `crates/top-arcade-cps2/src/audio.rs` for the DSP pins and its
//!   references, `crates/top-qsound/src/lib.rs` for the external logic.
//! - \[3] Source Z, `:673–685`.

mod bus;
mod state;
#[cfg(test)]
mod tests;

pub use state::{Config, Registers, Scalars};

use alloc::boxed::Box;
use sha1::{Digest, Sha1};
use top_bus::CycleKind;
use top_dsp16::{Dsp16, Fault, Program};
use top_qsound::{Port, QSound};
use top_state::MemBlock;
use top_z80::Z80;

/// The sound grid. Both processors start their clocks on it.
pub const SOUND_HZ: u32 = 120_000_000;
/// Two 128 KiB program sockets, one after the other.
pub const PROGRAM_LEN: usize = 0x4_0000;
/// Dump of the program inside the DL-1425. The DSP sees its first third.
pub const DEVICE_LEN: usize = 0x6000;
/// The same device as on CPS-2.
pub const DEVICE_SHA1: [u8; 20] = [
    0x55, 0x5f, 0x50, 0xfe, 0x5c, 0xdf, 0x12, 0x76, 0x19, 0xda, 0x7d, 0x85, 0x4c, 0x03, 0xf4, 0xa2,
    0x44, 0xa0, 0xc5, 0x01,
];

const Z80_TICKS: u64 = 15;
const DSP_TICKS: u64 = 4;
const INT_TICKS: u64 = 480_000;

/// What runs inside the DL-1425.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Profile {
    /// A program of our own for tests. Never a fallback for missing media.
    Synthetic = 1,
    /// The dump of the device, checked by its hash.
    Original,
    /// No ROM in the sockets. The section stays in reset (quirk 6).
    Empty,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegionError {
    /// Not [`PROGRAM_LEN`] bytes.
    Program,
    Samples,
    DeviceLength,
    DeviceSignature,
}

/// Assembled memories. Fill an empty program socket with FF.
pub struct Regions {
    pub program: Box<[u8]>,
    pub samples: Box<[u8]>,
    pub device: Box<[u8]>,
}

struct Media {
    program: Box<[u8]>,
    samples: Box<[u8]>,
    dsp: Box<Program>,
}

impl Regions {
    fn prepare(self, profile: Profile) -> Result<(Media, [u64; 3]), RegionError> {
        if self.program.len() != PROGRAM_LEN {
            return Err(RegionError::Program);
        }
        if self.samples.is_empty() {
            return Err(RegionError::Samples);
        }
        if self.device.len() != DEVICE_LEN {
            return Err(RegionError::DeviceLength);
        }
        if profile == Profile::Original && Sha1::digest(&self.device)[..] != DEVICE_SHA1 {
            return Err(RegionError::DeviceSignature);
        }
        let hashes =
            [&self.program, &self.samples, &self.device].map(|bytes| top_state::xxh64(0, bytes));
        let mut dsp = Box::new([0; 4096]);
        for (slot, word) in dsp.iter_mut().zip(self.device.chunks_exact(2)) {
            *slot = u16::from_le_bytes([word[0], word[1]]);
        }
        let media = Media {
            program: self.program,
            samples: self.samples,
            dsp,
        };
        Ok((media, hashes))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    /// A Z80 cycle took effect.
    Bus {
        kind: CycleKind,
        address: u16,
        data: u8,
    },
    /// The periodic interrupt rose.
    Interrupt,
    /// The DL-1425 accepts the next value.
    Ready,
    Sample {
        address: u32,
        value: u8,
    },
    /// A new pair, left and right, reached the converter.
    Dac([i16; 2]),
    /// The DSP met something it does not model, and stopped.
    DspFault(Fault),
}

/// The fitted section.
pub struct Sound {
    config: Config,
    media: Media,
    regs: Registers,
    z80: Z80,
    dsp: Dsp16,
    qsound: QSound,
    ram: MemBlock,
}

struct Pins<'a, F> {
    chip: &'a mut QSound,
    samples: &'a [u8],
    emit: F,
}

impl<F: FnMut(Event)> top_dsp16::Bus for Pins<'_, F> {
    fn interrupt(&self) -> bool {
        self.chip.interrupt()
    }

    fn parallel_read(&mut self, _: bool) -> u16 {
        self.chip.parallel_read()
    }

    fn parallel_write(&mut self, psel: bool, data: u16, drive_mask: u16) {
        self.chip.parallel_write(psel, data | !drive_mask);
    }

    fn external_read(&mut self, address: u16) -> u16 {
        self.chip.sample_read(address, |at| {
            let value = self.samples.get(at as usize).copied().unwrap_or(0xff);
            (self.emit)(Event::Sample { address: at, value });
            value
        })
    }

    fn serial_rising(&mut self, old_high: bool, data: Option<bool>, psel: bool) {
        if let Some(pair) = self.chip.serial_rising(old_high, data, psel) {
            (self.emit)(Event::Dac(pair));
        }
    }
}

impl Sound {
    /// Time on the sound grid. Everything before it has happened.
    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.regs.tick
    }

    /// What the converter holds, left and right.
    #[must_use]
    pub const fn samples(&self) -> [i16; 2] {
        self.qsound.samples()
    }

    /// Whether the last command still waits for the Z80.
    #[must_use]
    pub const fn waiting(&self) -> bool {
        self.regs.pending
    }

    #[must_use]
    pub const fn dsp_stopped(&self) -> bool {
        self.regs.dsp_stopped
    }

    /// The main processor writes its sound port at the current tick.
    pub fn command(&mut self, byte: u8) {
        if self.config.empty() {
            return;
        }
        self.regs.latch = byte;
        if !self.regs.pending {
            self.regs.pending = true;
            self.regs.nmi_edges += 1;
        }
    }

    /// Run for `ticks` of the sound grid. Event times are absolute. The
    /// target is exclusive and saturates at the last cut.
    pub fn advance(&mut self, ticks: u64, mut emit: impl FnMut(u64, Event)) {
        let end = self.regs.tick.saturating_add(ticks);
        if self.config.empty() {
            self.regs.tick = end;
            return;
        }
        let next = |step| self.regs.tick.div_ceil(step).saturating_mul(step);
        let mut z80 = next(Z80_TICKS);
        let mut dsp = next(DSP_TICKS);
        loop {
            let tick = z80.min(dsp);
            if tick >= end {
                break;
            }
            self.regs.tick = tick;
            if tick == dsp {
                self.clock_dsp(&mut emit);
                dsp = dsp.saturating_add(DSP_TICKS);
            }
            if tick == z80 {
                if tick != 0 && tick % INT_TICKS == 0 {
                    self.regs.interrupt = true;
                    emit(tick, Event::Interrupt);
                }
                self.clock_z80(&mut emit);
                z80 = z80.saturating_add(Z80_TICKS);
            }
        }
        self.regs.tick = end;
    }

    fn clock_dsp(&mut self, emit: &mut impl FnMut(u64, Event)) {
        if self.regs.dsp_stopped {
            return;
        }
        let tick = self.regs.tick;
        let busy = self.qsound.interrupt();
        let mut pins = Pins {
            chip: &mut self.qsound,
            samples: &self.media.samples,
            emit: |event| emit(tick, event),
        };
        if let Err(fault) = self.dsp.cycle(&self.media.dsp, &mut pins) {
            self.regs.dsp_stopped = true;
            emit(tick, Event::DspFault(fault));
        }
        self.qsound.synchronize();
        if busy && !self.qsound.interrupt() {
            emit(tick, Event::Ready);
        }
    }

    fn read(&self, address: usize) -> u8 {
        match address {
            0..=0x7fff => self.media.program[address],
            0x8000..=0xbfff => {
                let at = 0x8000 + usize::from(self.regs.bank) * 0x4000 + (address & 0x3fff);
                self.media.program.get(at).copied().unwrap_or(0xff)
            }
            0xd007 => self.qsound.status(),
            0xf000..=0xffff => self.ram.bytes()[address & 0xfff],
            _ => 0xff,
        }
    }

    fn write(&mut self, address: usize, value: u8) {
        match address {
            0xd000 => self.qsound.write(Port::High, value),
            0xd001 => self.qsound.write(Port::Low, value),
            0xd002 => self.qsound.write(Port::Address, value),
            0xd003 => self.regs.bank = value & 15,
            0xf000..=0xffff => assert!(self.ram.set(address & 0xfff, value)),
            _ => {}
        }
    }

    /// Input port 0 takes the command. The other ports are empty.
    fn input(&mut self, port: usize) -> u8 {
        match port & 0xff {
            0 => {
                self.regs.pending = false;
                self.regs.latch
            }
            _ => 0xff,
        }
    }
}
