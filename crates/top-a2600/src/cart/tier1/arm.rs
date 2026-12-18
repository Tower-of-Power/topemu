// SPDX-License-Identifier: MPL-2.0
//! ARM-assisted cartridges on a Harmony or Melody board: DPC+, CDF, CDFJ and CDFJ+ (issue
//! #420, the board half of phase 6). The chip protocols are specified in
//! [`top_arm::drivers`], the entry, exit and time contract in [`top_arm::harmony`], the memory
//! system in [`top_arm::lpc2103`] and the core in [`top_arm::armv4t`]. This header records
//! what the code does where those leave a choice.
//!
//! # Used in
//!
//! Harmony and Melody cartridges (NXP LPC2103 at 70 MHz) and, for images above 32 KiB, a
//! larger-flash LPC213x-class part. Retail and homebrew titles in the four formats.
//!
//! # Overview
//!
//! The 6507 sees a 4 KiB window with registers and bank hotspots. The cartridge answers it
//! **natively**, as the references do, and interprets only the custom Thumb code that the
//! 6507 starts with a write to the CALLFUNCTION hotspot. The resident driver is never
//! executed (U-1461). Each cycle the cartridge sees updates three kinds of state, all of it
//! in [`ArmState`] (one `A26C` scalar block) plus the 8 or 32 KiB SRAM block:
//!
//! ```text
//! bank and registers   latches.rom[0] is the bank, DpcPlus / Cdf hold the chip registers
//! music                three counters advanced by the exact 20,000 Hz rule of ADR-0020
//! ARM time             balance (stall debt), stall phase, T1TC bias, debugger snapshot
//! ```
//!
//! # Contract and readings
//!
//! 1. **Run at the strobe.** The ARM program runs to its end inside the cycle of the write
//!    that starts it, on [`top_arm::Cpu`] over the LPC2103 cost model. Registers start at
//!    zero except SP, LR and PC (`harmony` header, entry table). The run ends on a `BX` to
//!    an even address that is not a driver helper, on an exception, on an unmapped access
//!    (a program fault, U-1462), or after 500,000 instructions (U-1482).
//! 2. **Stall protocol (Model S, U-1480).** The run costs A core clocks. The cartridge owes
//!    `A x H` units, H being the ticks per second of the console, and one 6507 cycle repays
//!    `70,000,000 x 135` units, so the arithmetic is exact with no per-call rounding. From
//!    the next read the 6507 is fed `NOP` pairs ($EA, then a $00 dummy) while it owes.
//!    One more pair follows the last payment, then `JMP` to the address after the write
//!    (the last program-stream read plus one). Overpayment stays on the account (a negative
//!    balance) and settles the next call. Bank hotspots, register writes and a second
//!    CALLFUNCTION are ignored during the stall (`harmony` note 2 and 3).
//! 3. **Walking the window (new, U-1496).** The 6507 walks forward through the address
//!    space while it executes `NOP`. Past $1FF0 the cartridge stops feeding `NOP` and
//!    feeds `JMP` to its own address instead, so the stall cannot leave the window and read
//!    TIA registers as opcodes.
//! 4. **Timer.** T1TC and T0TC read the elapsed time since power-on at 70 MHz, from the
//!    cycle time of the call, plus the clocks of the run so far and a bias that records
//!    writes to the counter (`lpc2103` note 11). T1TCR and T0TCR read 1.
//! 5. **Overrun detector.** A single call that owes more than one nominal field of 6507
//!    time (262 or 312 lines of 76 cycles) is a guest fault. It is counted and reported by
//!    [`ArmDebug`]; execution continues.
//! 6. **Music.** DPC+ and CDF keep three 32-bit counters that advance by their frequency
//!    word for every 20 kHz tick since the last access. Tick counts come from the exact
//!    rational of ADR-0020, never from the 59-cycle rounding.
//! 7. **Banks.** DPC+ starts in bank 5, CDF and CDFJ in bank 6, CDFJ+ in bank 0. Banks are
//!    4 KiB at flash offset `0xC00 + 4 KiB x bank` (DPC+) or `0x1000 + 4 KiB x bank` (the
//!    CDF family). A CDFJ+ image larger than 32 KiB has only seven banks reachable from the
//!    6507; the rest is data for the ARM (U-1498).
//! 8. **Stream index base (new, U-1497).** A CDF data stream index addresses the 4 KiB data
//!    area of the SRAM that starts at `0x4000_0800` (the CDFJ+ index is 16 bits and wraps
//!    in the SRAM).
//! 9. **DPC+ readings.** Fractional-low writes clear the fraction (the "stable" driver, the
//!    other variants cannot be told apart without their digests, U-1486). Reads of
//!    `$1028-$107F` return bank bytes (Stella, U-1487). The parameter queue holds 8 bytes,
//!    and functions 1 and 2 need at least 4. Function 1 reads flash by absolute offset and
//!    drops a copy that leaves the image (U-1489). Counters are not moved by functions 1
//!    and 2.
//! 10. **CDF readings.** SETMODE follows Stella: fast fetch when the low nibble is 0, sample
//!     audio when the high nibble is 0 (U-1491). Only `LDA #` fast-fetches a stream; `LDX #`
//!     and `LDY #` are not enabled (U-1493). Both fast paths need the operand to be the
//!     very next bus cycle.
//!     A call with function $FE runs like $FF: no extra cost and no per-sample audio writes
//!     (U-1483). A DPC+ image shorter than 32 KiB must be exactly 29 KiB, the only short
//!     size the references load; any other length is refused.
//!
//! 11. **Review items of #420 (the board half), closed.** The timer registers are served
//!     (note 4: T0TC and T1TC count, both control registers read 1, a write moves the base),
//!     so a program that tells the TV standards apart by the count sees time pass. An access
//!     outside flash, SRAM and the peripheral windows, read or write, ends the run with
//!     [`ArmExit::Fault`] (U-1462's current choice) instead of returning backing data. The
//!     order in which the core emits the I and S cycles of one instruction is not
//!     observable here: the bus costs an I cycle at one clock without touching the memory
//!     accelerator, so the sum depends only on how many of each kind there are.
//!
//! # Known unknowns
//!
//! - U-1480 to U-1483: stall protocol, calibration, granularity, IRQ audio.
//! - U-1486 to U-1489: DPC+ driver variants, fast fetch window, music clock, CALLFUNCTION.
//! - U-1490 to U-1494: CDF bank hotspot, SETMODE, entry stack, fast triggers, audio.
//! - U-1496 to U-1498: the stall walking past the window, the CDF stream index base, the
//!   CDFJ+ flash layout.
//!
//! # References
//!
//! See [`top_arm::harmony`] and [`top_arm::drivers`] for the evidence and citations. This
//! module was written from those headers and ADR-0020. It opened no emulator source.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "register words and clock counts are reduced to their stored width on purpose"
)]

use alloc::boxed::Box;
use top_6502::{AccessKind, Direction, Proposal};
use top_arm::{
    Bus, Cpu, Cycle, Dir, Kind as CycleKind, Lines, Mode,
    disasm::Thumb,
    lpc2103::{FLASH_END, MAMCR, Timing},
};
use top_state::{MemBlock, Pod};

use super::{BankWindow, Mapper, Scheme, rom_window};

mod cdf;
mod dpcplus;
#[cfg(test)]
mod tests;

/// Start of the SRAM in the ARM address space.
const SRAM_BASE: u32 = 0x4000_0000;
/// Flash offset of the custom code of DPC+ and of the CDF family.
const DPCP_CUSTOM: u32 = 0xC00;
const CDF_CUSTOM: u32 = 0x800;
/// ARM clock in Hz and the ticks of one 6507 cycle: one cycle repays this many units of a
/// debt counted in clocks times ticks per second.
const ARM_HZ: i64 = 70_000_000;
const CYCLE_UNITS: i64 = ARM_HZ * 135;
/// Instructions one call may run (U-1482).
const BUDGET: u32 = 500_000;
/// 20 kHz music clock of DPC+ and CDF.
const OSC_HZ: u64 = 20_000;
/// Largest ticks per second of any console; bounds a restored oscillator remainder.
const MAX_TICKS_PER_SECOND: u64 = 161_079_525;
/// Largest debt a restored balance may hold, and the smallest credit: a call is bounded by
/// its instruction budget at a few clocks each, and the last pair, the extra pair and the
/// jump overpay by at most seven cycles.
const MAX_DEBT: i64 = 20_000_000_000_000_000;
const MIN_CREDIT: i64 = -8 * CYCLE_UNITS;
/// Past this address the stall stops walking the window (note 3).
const WALK_LIMIT: u16 = 0x1ff0;
/// Cycles of one nominal field times 76: NTSC 262 lines, the others 312.
const NTSC_FIELD_CYCLES: i64 = 262 * 76;
const OTHER_FIELD_CYCLES: i64 = 312 * 76;
const NTSC_TICKS: u64 = 161_079_525;

const IDLE: u8 = 0;
const BOUNDARY: u8 = 1;
const NOP_DUMMY: u8 = 2;
const JMP_LO: u8 = 3;
const JMP_HI: u8 = 4;
const WAIT_LO: u8 = 5;
const WAIT_HI: u8 = 6;

/// Why the last call stopped.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum ArmExit {
    /// No call has run yet.
    None = 0,
    /// A `BX` to an ARM-state address ended the program.
    Returned = 1,
    /// An exception vector was entered (undefined instruction or `SWI`).
    Exception = 2,
    /// The instruction budget ran out.
    Budget = 3,
    /// An access outside flash, SRAM and the peripherals.
    Fault = 4,
    /// A driver helper was called with a voice of 3 or more.
    BadVoice = 5,
}

impl ArmExit {
    const fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Returned,
            2 => Self::Exception,
            3 => Self::Budget,
            4 => Self::Fault,
            5 => Self::BadVoice,
            _ => Self::None,
        }
    }
}

/// What a debugger can see of the ARM side after the last call.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ArmDebug {
    /// R0 to R15 when the last call ended.
    pub registers: [u32; 16],
    /// CPSR when the last call ended.
    pub cpsr: u32,
    pub exit: ArmExit,
    /// Core clocks of the last call.
    pub clocks: u32,
    /// Calls since power-on, wrapping.
    pub calls: u32,
    /// Calls that owed more than one field of 6507 time (note 5).
    pub overruns: u32,
    /// Whether the 6507 is being stalled now.
    pub stalled: bool,
    /// MAM mode as the program left it.
    pub mam_mode: u8,
}

/// The family a scheme runs, without looking at the image.
pub(super) const fn class(scheme: Scheme) -> Option<Family> {
    match scheme {
        Scheme::DpcPlus => Some(Family::DpcPlus),
        Scheme::Cdf => Some(Family::Cdf1),
        Scheme::CdfJ => Some(Family::CdfJ),
        Scheme::CdfJPlus => Some(Family::CdfJPlus),
        Scheme::Elf => Some(Family::Elf),
        _ => None,
    }
}

/// The driver family a board runs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Family {
    DpcPlus,
    Cdf0,
    Cdf1,
    CdfJ,
    CdfJPlus,
    /// An ELF cartridge: the Cortex-M board of `cart::elf`, which rides the same dispatch.
    Elf,
}

/// Where the CDF family keeps its tables in the driver SRAM (`drivers` header).
#[derive(Clone, Copy)]
struct Layout {
    pointers: usize,
    increments: usize,
    waves: usize,
    /// Number of the amplitude stream.
    amplitude: u8,
    /// Bit position of the stream index in a pointer word.
    index_shift: u32,
    /// Mask of the bits of the index field in a shifted pointer word.
    keep: u32,
    /// Shift of the sample address, and of the nibble select bit.
    sample_shift: u32,
    /// Helper entry addresses in the order `SetNote`, `ResetWave`, `GetWavePtr`, `SetWaveSize`.
    helpers: [u32; 4],
}

impl Family {
    pub(super) fn of(scheme: Scheme, flash: &[u8]) -> Option<Self> {
        match scheme {
            Scheme::DpcPlus => Some(Self::DpcPlus),
            Scheme::CdfJ => Some(Self::CdfJ),
            Scheme::CdfJPlus => Some(Self::CdfJPlus),
            Scheme::Elf => Some(Self::Elf),
            Scheme::Cdf => {
                // The byte after the first `CDF` tag selects the driver (`drivers` header).
                let version = flash[..flash.len().min(2048)]
                    .windows(4)
                    .find(|w| w[..3] == *b"CDF")
                    .map(|w| w[3]);
                Some(match version {
                    Some(0) => Self::Cdf0,
                    Some(b'J') => Self::CdfJ,
                    _ => Self::Cdf1,
                })
            }
            _ => None,
        }
    }

    pub(super) const fn banks(self) -> u16 {
        match self {
            Self::Elf => 1,
            Self::DpcPlus => 6,
            _ => 7,
        }
    }

    pub(super) const fn start_bank(self) -> u8 {
        match self {
            Self::DpcPlus => 5,
            Self::CdfJPlus | Self::Elf => 0,
            _ => 6,
        }
    }

    const fn cdf(self) -> bool {
        !matches!(self, Self::DpcPlus)
    }

    /// Flash offset of bank 0.
    const fn bank_base(self) -> usize {
        if matches!(self, Self::DpcPlus) {
            0xc00
        } else {
            0x1000
        }
    }

    const fn layout(self) -> Layout {
        let (pointers, increments, waves, amplitude) = match self {
            Self::DpcPlus | Self::Cdf0 | Self::Elf => (0x6e0, 0x768, 0x7f0, 0x22),
            Self::Cdf1 => (0xa0, 0x128, 0x1b0, 0x22),
            Self::CdfJ | Self::CdfJPlus => (0x98, 0x124, 0x1b0, 0x23),
        };
        let plus = matches!(self, Self::CdfJPlus);
        let cdf0 = matches!(self, Self::Cdf0 | Self::DpcPlus);
        Layout {
            pointers,
            increments,
            waves,
            amplitude,
            index_shift: if plus { 16 } else { 20 },
            keep: if plus { 0xff00_0000 } else { 0xf000_0000 },
            sample_shift: if plus { 13 } else { 21 },
            helpers: if cdf0 {
                [0x6e2, 0x6e6, 0x6ea, 0x6ee]
            } else {
                [0x752, 0x756, 0x75a, 0x75e]
            },
        }
    }
}

/// Mutable board facts that are not scalars: the family and the cycle in progress.
#[derive(Clone, Copy)]
pub(super) struct Board {
    pub(super) family: Family,
    /// Role of the bus cycle in progress, from [`Cartridge::address`].
    access: AccessKind,
}

impl Board {
    pub(super) const fn new(family: Family) -> Self {
        Self {
            family,
            access: AccessKind::DummyRead,
        }
    }
}

/// Three music counters, advanced lazily by exact rational 20 kHz ticks.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(super) struct Music {
    #[id(1)]
    counter: [u32; 3],
    #[id(2)]
    freq: [u32; 3],
    /// DPC+: waveform number. CDF: counter shift.
    #[id(3)]
    wave: [u8; 3],
    #[id(4)]
    at: u64,
    /// Remainder, in ticks times oscillator Hz below one tick rate.
    #[id(5)]
    phase: u64,
}

impl Music {
    const ABSENT: Self = Self {
        counter: [0; 3],
        freq: [0; 3],
        wave: [0; 3],
        at: 0,
        phase: 0,
    };

    /// Run the counters up to `now`.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the product is taken modulo 2^32, as the counters wrap"
    )]
    fn catch_up(&mut self, now: u64, ticks_per_second: u64) {
        if ticks_per_second == 0 {
            return;
        }
        let elapsed = now.saturating_sub(self.at);
        self.at = now.max(self.at);
        let total = u128::from(self.phase) + u128::from(elapsed) * u128::from(OSC_HZ);
        let rate = u128::from(ticks_per_second);
        let clocks = (total / rate) as u64;
        self.phase = u64::try_from(total % rate).expect("below the tick rate");
        for (counter, freq) in self.counter.iter_mut().zip(self.freq) {
            *counter = counter.wrapping_add(freq.wrapping_mul(clocks as u32));
        }
    }
}

/// DPC+ chip registers (`drivers` header, DPC+ sections).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(super) struct DpcPlus {
    #[id(1)]
    top: [u8; 8],
    #[id(2)]
    bottom: [u8; 8],
    /// 12-bit counters into the display data.
    #[id(3)]
    counter: [u16; 8],
    /// 20-bit fractional counters.
    #[id(4)]
    frac: [u32; 8],
    #[id(5)]
    inc: [u8; 8],
    #[id(6)]
    fast: bool,
    /// The previous cycle read an `LDA #` opcode from the bank.
    #[id(7)]
    pending: bool,
    #[id(8)]
    params: [u8; 8],
    #[id(9)]
    queued: u8,
    #[id(10)]
    rng: u32,
}

impl DpcPlus {
    const ABSENT: Self = Self {
        top: [0; 8],
        bottom: [0; 8],
        counter: [0; 8],
        frac: [0; 8],
        inc: [0; 8],
        fast: false,
        pending: false,
        params: [0; 8],
        queued: 0,
        rng: 0,
    };
    const COLD: Self = Self {
        rng: 0x2b43_5044,
        ..Self::ABSENT
    };

    fn valid(self, board: bool) -> bool {
        if !board {
            return self == Self::ABSENT;
        }
        self.counter.iter().all(|&c| c <= 0xfff)
            && self.frac.iter().all(|&f| f <= 0xf_ffff)
            && self.queued <= 8
    }
}

/// CDF family registers (`drivers` header, CDF sections).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(super) struct Cdf {
    /// SETMODE: stream and jump fast paths on.
    #[id(1)]
    fast: bool,
    /// SETMODE: the amplitude stream plays the packed sample.
    #[id(2)]
    sample: bool,
    /// Opcode read from the bank on the previous cycle: $A9, $4C or 0.
    #[id(3)]
    prev: u8,
    /// A fast jump has fed its first operand byte and owes the second.
    #[id(4)]
    jump_owed: bool,
    /// Jump stream of the fast jump in progress.
    #[id(5)]
    jump_stream: u8,
}

impl Cdf {
    const ABSENT: Self = Self {
        fast: false,
        sample: false,
        prev: 0,
        jump_owed: false,
        jump_stream: 0,
    };

    fn valid(self, board: bool) -> bool {
        if !board {
            return self == Self::ABSENT;
        }
        matches!(self.prev, 0 | 0xa9 | 0x4c) && self.jump_stream <= 1
    }
}

/// Everything about the ARM side of a board that changes while it runs.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(in crate::cart) struct ArmState {
    /// MAM mode and buffer contents, kept across calls (`harmony` note 7).
    #[id(1)]
    timing: Timing,
    /// Units still owed, positive, or credit carried to the next call, negative.
    #[id(2)]
    balance: i64,
    #[id(3)]
    phase: u8,
    /// One more unit is being fed after the last payment.
    #[id(4)]
    settling: bool,
    /// Address the stall resumes at.
    #[id(5)]
    resume: u16,
    /// Address of the wait loop, when the stall runs out of window.
    #[id(6)]
    wait: u16,
    /// Pin address of the last program-stream read with A12 high.
    #[id(7)]
    last_fetch: u16,
    /// Value added to the time-derived T1TC.
    #[id(8)]
    bias: u32,
    #[id(9)]
    regs: [u32; 16],
    #[id(10)]
    cpsr: u32,
    #[id(11)]
    clocks: u32,
    #[id(12)]
    exit: u8,
    #[id(13)]
    calls: u32,
    #[id(14)]
    overruns: u32,
    #[id(15)]
    music: Music,
    #[id(16)]
    dpc: DpcPlus,
    #[id(17)]
    cdf: Cdf,
}

impl ArmState {
    /// Every board without an ARM carries this.
    pub(super) const ABSENT: Self = Self {
        timing: Timing::harmony(),
        balance: 0,
        phase: IDLE,
        settling: false,
        resume: 0,
        wait: 0,
        last_fetch: 0,
        bias: 0,
        regs: [0; 16],
        cpsr: 0,
        clocks: 0,
        exit: 0,
        calls: 0,
        overruns: 0,
        music: Music::ABSENT,
        dpc: DpcPlus::ABSENT,
        cdf: Cdf::ABSENT,
    };

    pub(super) const fn cold(family: Family) -> Self {
        Self {
            dpc: if family.cdf() {
                DpcPlus::ABSENT
            } else {
                DpcPlus::COLD
            },
            ..Self::ABSENT
        }
    }

    pub(super) fn valid(self, family: Option<Family>) -> bool {
        let Some(family) = family else {
            return self == Self::ABSENT;
        };
        self.timing.mode <= 2
            && self.timing.fc <= 16
            && self.timing.flash_end == FLASH_END
            && self.phase <= WAIT_HI
            && (self.phase != IDLE || (!self.settling && self.wait == 0))
            && (MIN_CREDIT..=MAX_DEBT).contains(&self.balance)
            && self.resume < 0x2000
            && self.wait < 0x2000
            && self.last_fetch < 0x2000
            && self.exit <= ArmExit::BadVoice as u8
            && self.music.phase < MAX_TICKS_PER_SECOND
            && self.dpc.valid(!family.cdf())
            && self.cdf.valid(family.cdf())
            && (self.cdf.jump_stream == 0 || matches!(family, Family::CdfJ | Family::CdfJPlus))
            && (!family.cdf() || self.music.wave.iter().all(|&shift| shift < 64))
            && (family.cdf() || self.music.wave.iter().all(|&wave| wave < 0x80))
    }
}

/// The ARM-facing bus: LPC2103 flash, SRAM and the few peripherals cartridge code reads.
struct ArmBus<'a> {
    flash: &'a [u8],
    sram: &'a mut MemBlock,
    timing: Timing,
    clocks: u64,
    /// T1TC at the start of the call, including the bias and any write.
    t1: u32,
    fault: bool,
}

fn le(bytes: &[u8], offset: usize, size: usize) -> u32 {
    bytes.get(offset..offset + size).map_or(0, |b| {
        b.iter().rev().fold(0, |v, &x| (v << 8) | u32::from(x))
    })
}

const T0TCR: u32 = 0xe000_4004;
const T0TC: u32 = 0xe000_4008;
const T1TCR: u32 = 0xe000_8004;
const T1TC: u32 = 0xe000_8008;

impl ArmBus<'_> {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the timer is a 32-bit register"
    )]
    fn timer(&self) -> u32 {
        self.t1.wrapping_add(self.clocks as u32)
    }

    fn sram_offset(&self, address: u32, size: usize) -> Option<usize> {
        let offset = usize::try_from(address.checked_sub(SRAM_BASE)?).ok()?;
        (offset + size <= self.sram.len()).then_some(offset)
    }

    fn read(&mut self, address: u32, size: usize) -> u32 {
        if let Some(offset) = self.sram_offset(address, size) {
            return le(self.sram.bytes(), offset, size);
        }
        if (address as usize) < self.flash.len() && address < SRAM_BASE {
            return le(self.flash, address as usize, size);
        }
        match address {
            T1TC | T0TC => self.timer(),
            T0TCR | T1TCR => 1,
            // Peripherals, the fast GPIO block and the vectored interrupt controller read
            // zero. The cartridge bus pins are not modelled (U-1461).
            0x3fff_c000..=0x3fff_ffff | 0xe000_0000..=0xffff_ffff => 0,
            _ => {
                self.fault = true;
                0
            }
        }
    }

    fn write(&mut self, address: u32, size: usize, value: u32) {
        if let Some(offset) = self.sram_offset(address, size) {
            let bytes = value.to_le_bytes();
            assert!(self.sram.write(offset, &bytes[..size]));
            return;
        }
        match address {
            T1TC | T0TC => self.t1 = value.wrapping_sub(self.clocks as u32),
            0x3fff_c000..=0x3fff_ffff | 0xe000_0000..=0xffff_ffff => {}
            _ if (address as usize) < self.flash.len() && address < SRAM_BASE => {}
            _ => self.fault = true,
        }
    }
}

impl Bus for ArmBus<'_> {
    fn cycle(&mut self, cycle: Cycle, value: u32) -> u32 {
        self.clocks += u64::from(self.timing.cost(&cycle));
        if cycle.kind == CycleKind::I {
            return 0;
        }
        let size = cycle.size as usize;
        let address = cycle.address & !(cycle.size as u32 - 1);
        match cycle.dir {
            Dir::Read if address == MAMCR => u32::from(self.timing.mode),
            Dir::Read => self.read(address, size),
            Dir::Write if address == MAMCR => {
                self.timing.set_mode(value);
                0
            }
            Dir::Write => {
                self.write(address, size, value);
                0
            }
        }
    }
}

/// Entry address, LR and SP of custom code (`harmony` header, entry table).
fn entry(family: Family, flash: &[u8]) -> (u32, u32, u32) {
    let word = |offset: usize| le(flash, offset, 4);
    match family {
        Family::DpcPlus => (DPCP_CUSTOM + 8, DPCP_CUSTOM, SRAM_BASE + 0x1ffc),
        Family::Cdf0 | Family::Cdf1 | Family::CdfJ => {
            (CDF_CUSTOM + 8, CDF_CUSTOM, SRAM_BASE + 0x1ffc)
        }
        Family::CdfJPlus => {
            let base = word(0x17f8) & !1;
            (base, base, word(0x17f4))
        }
        // The ELF cartridge starts its own core.
        Family::Elf => (0, 0, 0),
    }
}

/// Clocks the driver spends on helper `which` (`harmony` note 6, Stella's formulas).
fn helper_cost(which: usize, fc: u64) -> u64 {
    let body = match which {
        0 => 6,
        1 | 2 => 6 + fc + 2,
        _ => 18 + 3 * fc + 2,
    };
    fc + 1 + body + 2 + fc + 2
}

/// T1TC at `now` for a 70 MHz chip started with the console.
#[allow(
    clippy::cast_possible_truncation,
    reason = "the timer is a 32-bit register and wraps"
)]
fn time_value(now: u64, ticks_per_second: u64) -> u32 {
    if ticks_per_second == 0 {
        return 0;
    }
    (u128::from(now) * ARM_HZ as u128 / u128::from(ticks_per_second)) as u32
}

impl Mapper {
    /// SRAM bytes, empty on other boards.
    fn arm_sram(&self) -> &[u8] {
        self.ram.as_ref().map_or(&[], MemBlock::bytes)
    }

    fn arm_set(&mut self, offset: usize, byte: u8) {
        if let Some(ram) = self.ram.as_mut() {
            let offset = offset & (ram.len().max(1) - 1);
            assert!(ram.set(offset, byte));
        }
    }

    fn arm_byte(&self, offset: usize) -> u8 {
        let sram = self.arm_sram();
        sram.get(offset & (sram.len().max(1) - 1))
            .copied()
            .unwrap_or(0)
    }

    fn arm_word(&self, offset: usize) -> u32 {
        let sram = self.arm_sram();
        le(sram, offset & (sram.len().max(1) - 1) & !3, 4)
    }

    fn arm_set_word(&mut self, offset: usize, word: u32) {
        if let Some(ram) = self.ram.as_mut() {
            let offset = offset & (ram.len().max(1) - 1) & !3;
            assert!(ram.write(offset, &word.to_le_bytes()));
        }
    }

    /// Flash byte at `offset` of the mapped bank, zero past the image.
    fn arm_bank_byte(&self, family: Family, offset: usize) -> u8 {
        let bank = usize::from(self.latches.rom[0]);
        let at = family.bank_base() + bank * 4096 + (offset & 0xfff);
        self.rom.get(at).copied().unwrap_or(0)
    }

    /// Fill the SRAM as the driver would at start (`drivers` header, image layouts).
    pub(super) fn arm_init_sram(&mut self, family: Family) {
        let flash = &self.rom;
        let Some(ram) = self.ram.as_mut() else { return };
        let len = ram.len();
        assert!(ram.fill(0, len, 0));
        let copy = |ram: &mut MemBlock, to: usize, from: usize, size: usize| {
            if let Some(src) = flash.get(from..from + size) {
                assert!(ram.write(to, src));
            }
        };
        if family == Family::DpcPlus {
            copy(ram, 0, 0, 0xc00);
            copy(ram, 0xc00, 0x6c00, 0x1000);
            copy(ram, 0x1c00, 0x7c00, 0x400);
        } else {
            copy(ram, 0, 0, 0x800);
        }
    }

    /// Cycle time and rate of the bus cycle about to run.
    pub(super) fn arm_time(&mut self, at: u64, ticks_per_second: u64) {
        if self.elf.is_some() {
            self.elf_time(at, ticks_per_second);
            return;
        }
        self.bus_time = (at, ticks_per_second);
    }

    /// Snoop one cycle: bank hotspots and the program stream.
    pub(super) fn arm_address(&mut self, cycle: Proposal) {
        let Some(board) = self.arm.as_mut() else {
            return;
        };
        board.access = cycle.kind;
        let family = board.family;
        if family == Family::Elf {
            self.elf_address(cycle);
            return;
        }
        if self.latches.arm.phase != IDLE {
            return;
        }
        let addr = cycle.pin_address;
        if addr & 0x1000 != 0
            && cycle.direction == Direction::Read
            && matches!(cycle.kind, AccessKind::Opcode | AccessKind::Operand)
        {
            self.latches.arm.last_fetch = addr;
        }
        let bank = match family {
            Family::DpcPlus => match addr {
                0x1ff6..=0x1ffb => addr - 0x1ff6,
                _ => return,
            },
            Family::CdfJPlus => match addr {
                0x1ff4..=0x1ffa => addr - 0x1ff4,
                0x1ffb => 0,
                _ => return,
            },
            _ => match addr {
                0x1ff4 | 0x1ffb => 6,
                0x1ff5..=0x1ffa => addr - 0x1ff5,
                _ => return,
            },
        };
        self.select_rom(cycle, 0, bank.to_le_bytes()[0]);
    }

    /// A read with A12 high.
    pub(super) fn arm_read(&mut self, address: u16, residue: u8) -> u8 {
        let Some(board) = self.arm else {
            return residue;
        };
        if board.family == Family::Elf {
            return self.elf_read(residue);
        }
        if self.latches.arm.phase != IDLE {
            return self.arm_stall(address);
        }
        if board.family == Family::DpcPlus {
            self.dpcp_read(address, board.access)
        } else {
            self.cdf_read(board.family, address, board.access)
        }
    }

    /// The read as a debugger would see it, with no effect.
    pub(super) fn arm_peek(&self, address: u16, residue: u8) -> u8 {
        let Some(board) = self.arm else {
            return residue;
        };
        if address & 0x1000 == 0 || (board.family == Family::DpcPlus && address & 0xfff < 0x28) {
            return residue;
        }
        if board.family == Family::Elf {
            return self.elf_read(residue);
        }
        self.arm_bank_byte(board.family, usize::from(address))
    }

    /// The resolved byte of a finished cycle: writes to the chip, and the opcode memory.
    pub(super) fn arm_data(&mut self, cycle: Proposal, byte: u8) {
        let Some(board) = self.arm else { return };
        if board.family == Family::Elf {
            self.elf_data(cycle, byte);
            return;
        }
        if self.latches.arm.phase != IDLE {
            return;
        }
        let high = cycle.pin_address & 0x1000 != 0;
        let opcode = high && cycle.direction == Direction::Read && cycle.kind == AccessKind::Opcode;
        if board.family == Family::DpcPlus {
            self.latches.arm.dpc.pending = opcode && byte == 0xa9;
        } else {
            self.latches.arm.cdf.prev = if opcode && matches!(byte, 0xa9 | 0x4c) {
                byte
            } else {
                0
            };
        }
        if let (true, Direction::Write(value)) = (high, cycle.direction) {
            let offset = usize::from(cycle.pin_address & 0xfff);
            if board.family == Family::DpcPlus {
                self.dpcp_write(offset, value);
            } else {
                self.cdf_write(board.family, offset, value);
            }
        }
    }

    /// The next byte of the stall protocol (note 2 and 3), one 6507 cycle.
    fn arm_stall(&mut self, address: u16) -> u8 {
        let st = &mut self.latches.arm;
        let byte = match st.phase {
            BOUNDARY if st.balance <= 0 && st.settling => {
                st.phase = JMP_LO;
                0x4c
            }
            BOUNDARY => {
                st.settling = st.balance <= 0;
                if address >= WALK_LIMIT {
                    st.wait = address;
                    st.phase = WAIT_LO;
                    0x4c
                } else {
                    st.phase = NOP_DUMMY;
                    0xea
                }
            }
            NOP_DUMMY => {
                st.phase = BOUNDARY;
                0
            }
            JMP_LO => {
                st.phase = JMP_HI;
                st.resume.to_le_bytes()[0]
            }
            JMP_HI => {
                st.phase = IDLE;
                st.settling = false;
                st.wait = 0;
                st.resume.to_le_bytes()[1]
            }
            WAIT_LO => {
                st.phase = WAIT_HI;
                st.wait.to_le_bytes()[0]
            }
            _ => {
                st.phase = BOUNDARY;
                st.wait.to_le_bytes()[1]
            }
        };
        st.balance -= CYCLE_UNITS;
        byte
    }

    /// Run the custom ARM code that a CALLFUNCTION write started, and begin the stall.
    pub(super) fn arm_call(&mut self, family: Family) {
        let (now, tps) = self.bus_time;
        let Some(ram) = self.ram.as_mut() else { return };
        let flash: &[u8] = &self.rom;
        let st = &mut self.latches.arm;
        st.music.catch_up(now, tps);
        let time = time_value(now, tps);
        let mut bus = ArmBus {
            flash,
            sram: ram,
            timing: st.timing,
            clocks: 0,
            t1: time.wrapping_add(st.bias),
            fault: false,
        };
        let flash_end = u32::try_from(flash.len() - 1).unwrap_or(u32::MAX);
        bus.timing.flash_end = flash_end.max(FLASH_END);
        let (start, lr, sp) = entry(family, flash);
        let mut cpu = Cpu::new();
        cpu.state.cpsr = Mode::System as u32 | 0x20;
        cpu.state.slot = 0;
        cpu.state.r = [0; 16];
        cpu.state.r[13] = sp;
        cpu.state.r[14] = lr;
        cpu.jump_to(&mut bus, start);
        let helpers = family.layout().helpers;
        let mut exit = ArmExit::Returned;
        let mut count = 0;
        loop {
            if count >= BUDGET {
                exit = ArmExit::Budget;
                break;
            }
            count += 1;
            cpu.step(&mut bus, Lines::default());
            if bus.fault {
                exit = ArmExit::Fault;
                break;
            }
            if cpu.thumb() {
                continue;
            }
            let target = cpu.state.r[15].wrapping_sub(8);
            let Some(which) = helpers.iter().position(|&h| h == target && family.cdf()) else {
                if target < 0x20 {
                    exit = ArmExit::Exception;
                }
                break;
            };
            let voice = cpu.state.r[2] as usize;
            if voice >= 3 {
                exit = ArmExit::BadVoice;
                break;
            }
            let m = &mut st.music;
            m.catch_up(now, tps);
            match which {
                0 => m.freq[voice] = cpu.state.r[3],
                1 => m.counter[voice] = 0,
                2 => cpu.state.r[2] = m.counter[voice],
                _ => m.wave[voice] = cpu.state.r[3].to_le_bytes()[0] & 63,
            }
            bus.clocks += helper_cost(which, u64::from(bus.timing.fc));
            cpu.state.cpsr |= 0x20;
            let lr = cpu.state.r[14];
            cpu.jump_to(&mut bus, lr);
        }
        let clocks = bus.clocks;
        st.timing = bus.timing;
        st.timing.flash_end = FLASH_END;
        st.bias = bus.t1.wrapping_sub(time);
        st.regs = cpu.state.r;
        st.cpsr = cpu.state.cpsr;
        st.clocks = u32::try_from(clocks).unwrap_or(u32::MAX);
        st.exit = exit as u8;
        st.calls = st.calls.wrapping_add(1);
        let owed = i128::from(clocks) * i128::from(tps);
        let field = if tps == NTSC_TICKS {
            NTSC_FIELD_CYCLES
        } else {
            OTHER_FIELD_CYCLES
        };
        if owed > i128::from(field) * i128::from(CYCLE_UNITS) {
            st.overruns = st.overruns.wrapping_add(1);
        }
        let balance = i128::from(st.balance) + owed;
        st.balance = i64::try_from(balance.min(i128::from(MAX_DEBT))).unwrap_or(MAX_DEBT);
        st.phase = BOUNDARY;
        st.settling = false;
        let next = st.last_fetch.wrapping_add(1) & 0xfff;
        st.resume = 0x1000 | next;
    }

    /// The ARM side of the board for a debugger, `None` on other boards.
    #[must_use]
    pub fn arm_debug(&self) -> Option<ArmDebug> {
        if self.arm.is_none_or(|board| board.family == Family::Elf) {
            return None;
        }
        let st = &self.latches.arm;
        Some(ArmDebug {
            registers: st.regs,
            cpsr: st.cpsr,
            exit: ArmExit::from_u8(st.exit),
            clocks: st.clocks,
            calls: st.calls,
            overruns: st.overruns,
            stalled: st.phase != IDLE,
            mam_mode: st.timing.mode,
        })
    }

    /// The Thumb instruction at `address` of the flash, for a disassembly view.
    #[must_use]
    pub fn arm_thumb(&self, address: u32) -> Option<Thumb> {
        if self.arm.is_none_or(|board| board.family == Family::Elf) {
            return None;
        }
        let at = usize::try_from(address & !1).ok()?;
        let bytes = self.rom.get(at..at + 2)?;
        Some(Thumb {
            opcode: u16::from_le_bytes([bytes[0], bytes[1]]),
            address: address & !1,
        })
    }

    /// One byte of the ARM address space (flash or SRAM), for a memory view.
    #[must_use]
    pub fn arm_memory(&self, address: u32) -> Option<u8> {
        if self.arm.is_none_or(|board| board.family == Family::Elf) {
            return None;
        }
        if let Some(offset) = address.checked_sub(SRAM_BASE) {
            return self.arm_sram().get(usize::try_from(offset).ok()?).copied();
        }
        self.rom.get(usize::try_from(address).ok()?).copied()
    }

    /// Windows of the mapped bank for [`Cartridge::banks`].
    pub(super) fn arm_banks(&self, visit: &mut impl FnMut(BankWindow)) -> bool {
        let Some(board) = self.arm else { return false };
        if board.family == Family::Elf {
            // No banks: the program is the cartridge.
            return true;
        }
        let start = if board.family == Family::DpcPlus {
            0x1080
        } else {
            0x1000
        };
        visit(rom_window(start, 0x1fff, self.latches.rom[0]));
        true
    }

    /// Build the SRAM block and board record for an ARM scheme.
    pub(super) fn arm_normalize(family: Family, rom: Box<[u8]>) -> Box<[u8]> {
        if family == Family::DpcPlus && rom.len() < 32 * 1024 {
            // A short image sits at the end of the 32 KiB flash (`drivers` header).
            let mut image = alloc::vec![0; 32 * 1024 - rom.len()];
            image.extend_from_slice(&rom);
            image.into_boxed_slice()
        } else {
            rom
        }
    }
}
