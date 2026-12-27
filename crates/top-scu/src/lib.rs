// SPDX-License-Identifier: MPL-2.0
//! # Sega Saturn System Control Unit (SCU, Sega 315-5688)
//!
//! ## Used in
//!
//! Sega Saturn, all console models. One unit between the CPU bus of the two
//! SH-2 processors and the A-bus (cartridge, CD block) and B-bus (VDP1,
//! VDP2, SCSP).
//!
//! ## Overview
//!
//! The SCU has five functions. Official \[1] unless a note says otherwise.
//!
//! - **Interrupt controller.** Fourteen internal sources and sixteen
//!   external (A-bus) sources are masked, prioritised and presented to the
//!   master SH-2 as a level with an externally supplied vector.
//! - **DMA.** Three levels, level 2 the highest, direct or indirect.
//! - **Timers.** Timer 0 counts H-blank-in; timer 1 counts dots from
//!   H-blank-in.
//! - **DSP.** A fixed-point processor with its own program and data RAM;
//!   see the [`dsp`] module.
//! - **Bus bridge.** A-bus access timing and refresh settings.
//!
//! The chip is clocked by the system clock (28 MHz class). The DSP's operand
//! buses run at half of it (14 MHz class), \[1] p. 79: one instruction per two
//! system clocks is a reading of that figure.
//!
//! ## Register / port map
//!
//! Offsets from the SCU base (CPU address `05FE_0000h`). All registers are
//! 32 bits wide. Official \[1].
//!
//! ```text
//! 00 D0R   level-0 read address      04 D0W   level-0 write address
//! 08 D0C   level-0 byte count        0C D0AD  level-0 address add values
//! 10 D0EN  level-0 enable / start    14 D0MD  level-0 mode, update, factor
//! 20..34   the same six for level 1  40..54   the same six for level 2
//! 60 DSTP  DMA force stop            7C DSTA  DMA status (read)
//! 80 PPAF  DSP program control port  84 PPD   DSP program RAM data (write)
//! 88 PDA   DSP data RAM address      8C PDD   DSP data RAM data
//! 90 T0C   timer 0 compare           94 T1S   timer 1 set data
//! 98 T1MD  timer 1 mode              A0 IMS   interrupt mask
//! A4 IST   interrupt status          A8 AIACK A-bus interrupt acknowledge
//! B0 ASR0  A-bus set (CS0, CS1)      B4 ASR1  A-bus set (CS2, dummy)
//! B8 AREF  A-bus refresh             C4 RSEL  SDRAM select
//! C8 VER   version (read)
//!
//! DnAD  bit 8      read address add: 0 = none, 1 = 4 bytes
//!       bits 2..0  write address add: 0, 2, 4, 8, 16, 32, 64, 128 bytes
//! DnEN  bit 8      enable            bit 0  start (factor 7 only)
//! DnMD  bit 24     0 direct, 1 indirect
//!       bit 16     keep the updated read address
//!       bit 8      keep the updated write address
//!       bits 2..0  start factor, see `StartFactor`
//! T1MD  bit 8      0 every line, 1 only the line timer 0 matched
//!       bit 0      timers enabled
//! IMS   bit n      1 masks internal source n; bit 15 masks all A-bus sources
//! IST   bit n      internal source n pending; bits 31..16 A-bus sources
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Interrupt table.** Internal source `n` uses vector `40h + n`. The
//!    levels, in source order, are F, E, D, C, B, A, 9, 8, 8, 6, 6, 5, 3, 2:
//!    V-blank-in, V-blank-out, H-blank-in, timer 0, timer 1, DSP end, sound
//!    request, system manager, pad, level-2 DMA end, level-1 DMA end, level-0
//!    DMA end, DMA illegal, sprite draw end. External source `m` uses vector
//!    `50h + m`; sources 0..3 are level 7, 4..7 level 4, 8..15 level 1.
//!    Official \[1] p. 27, table 2.1.
//! 2. **External vectors.** The vectors do not follow the SH7604 automatic
//!    rule, so the master SH-2 must run in external vector mode and the SCU
//!    answers the acknowledge cycle. Derived from \[1] and \[3] §5.
//! 3. **Status and mask.** A pending source stays in IST until it goes to the
//!    pins or software clears it by writing 0 to its bit; writing 1 leaves it.
//!    \[1] p. 59, table 3.8. A request on the pins stays there until the
//!    acknowledge cycle. Neither the mask nor a source of a higher level
//!    changes it. The acknowledge masks every source, so a handler has to
//!    write IMS before the next interrupt. The manual gives none of this; it
//!    is a reading of the reference emulator (U-4833).
//! 4. **Reset values.** The address add registers reset to `101h`, the mode
//!    registers to 7 and the mask register to `BFFFh` (every source masked).
//!    Official \[1] pp. 42, 46 and 57.
//! 5. **DMA count.** In direct mode, level 0 counts 20 bits and levels 1 and 2
//!    count 12 bits; a count of zero means the maximum (`100000h` or `1000h`
//!    bytes). Official \[1]. In indirect mode, every level loads 20 bits from
//!    the table entry and expands zero to `100000h` bytes (consensus \[5]).
//! 6. **DMA legality.** \[2] forbids a write to the A-bus, a read from VDP2
//!    and any access to low work RAM (items 1, 2 and 4). The read add value
//!    may be 0 or 1 only in the A-bus input/output area and is 1 elsewhere
//!    (16, 17). The write add code is 2, except 0 or 2 in the A-bus
//!    input/output area and any code on the B-bus (18, 19). At most two
//!    levels run at once (20), level 2 must not start while level 1 runs
//!    (35), one trigger is held while a level runs (22), and an indirect
//!    table entry is three long words, count, write address and read address
//!    with an end flag in bit 31, in a table aligned to its size (25). Direct
//!    same-bus transfers or endpoints outside A (`0200_0000..=058F_FFFF`),
//!    B (`05A0_0000..=05FB_FFFF`) and C (`0600_0000..=07FF_FFFF`) reject the
//!    request and raise DMA illegal (vector `4Ch`, level 3, IST bit 12)
//!    without writing payload or updating address registers (consensus \[5]).
//!    Indirect execution does not raise DMA illegal (official \[2] item 24).
//!    Remaining forbidden adds and bad indirect entries are U-4830. The
//!    transfers are in the [`dma`] module.
//! 7. **Timer 0** is reset at V-blank-out and incremented at each
//!    H-blank-in; it interrupts when it equals T0C. **Timer 1** reloads T1S
//!    at H-blank-in and counts down at 7 MHz (the dot clock), interrupting at
//!    zero. Official \[1] p. 55; the dot at which each event lands is U-4802 (filed with
//!    the board).
//! 8. **DSP control port** (PPAF) and execution: see the [`dsp`] and
//!    [`exec`] modules. Signed overflow latches in V until cleared by reading
//!    PPAF, paused readback reports EX clear, and EP overrides PR while pause
//!    writes preserve execution state (R-07 M5/M8/Y3/Y6/F3/F4 consensus \[5]).
//!    Running PPD/PDD writes are ignored and running PDD reads return all ones
//!    while PDA still updates (official \[1] pp. 53..54, R-07 M8/Y6 \[5]).
//!    Remaining hardware questions: U-4832.
//! 9. **Write-only registers.** `DnAD`, `DnEN`, `DnMD`, DSTP, PPD, PDA, T0C, T1S,
//!    T1MD, IMS, ASR0, ASR1 and AREF are write only; the other registers can
//!    be read. Official \[1] §3.2 to §3.7. What a read of a write-only
//!    register returns is U-4801.
//!
//! 10. **Corrections in the final specifications** \[2]. The byte count
//!     registers are not guaranteed to read back (item 15); DSTP and part of
//!     DSTA are withdrawn (14, 13); software must not write IST (7); T0C = 0
//!     matches with V-blank-out and T0C = 1 at the H-blank-in before line 1
//!     (30); timer 1 loads only when stopped and T1S = 0 counts 512 (31).
//! 11. **A-bus acknowledge.** An accepted A-bus interrupt sets AIACK to 0,
//!     and no other one is delivered until software writes 1. Official \[1]
//!     p. 61. That a request made meanwhile stays pending in IST is derived.
//!
//! ## Known unknowns
//!
//! - U-4830: legal SCU DMA setups and the result of illegal ones.
//! - U-4831: the duration of a DMA; the board times each step.
//! - U-4832: SCU DSP flag rules, errata and control-port writes while running.
//! - U-4833: when an interrupt leaves the status register, and what holds it.
//!
//! ## References
//!
//! 1. Sega, *SCU User's Manual*, third version: register map, interrupt
//!    table, DMA, timers and DSP chapters. Document ST-097-R5-072694; page
//!    numbers are the printed ones.
//! 2. Sega, *SCU Final Specifications* technical bulletin: DMA restrictions
//!    and DSP corrections. Document ST-210-110194.
//! 3. Hitachi, *SH7604 Hardware Manual*, ADE-602-085C Rev. 4.0, §5
//!    (interrupt controller, external vector mode).
//! 4. Tower of Power, `docs/research/saturn/README.md` §5.
//! 5. Tower of Power, `docs/research/saturn/scu.md` (R-07): Mednafen 1.32.1,
//!    Ymir and Saturn MiSTer consensus notes on SCU DMA legality, indirect
//!    counts and DSP flags/ports.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

pub mod dma;
pub mod dsp;
pub mod exec;

use top_state::{MemBlock, StateError, Stateful, pod_struct};

/// Number of DMA levels.
pub const DMA_LEVELS: usize = 3;
/// Number of internal interrupt sources.
pub const INTERNAL_SOURCES: u32 = 14;
/// Number of external (A-bus) interrupt sources.
pub const EXTERNAL_SOURCES: u32 = 16;
/// Vector of internal source 0. Official \[1].
pub const INTERNAL_VECTOR_BASE: u8 = 0x40;
/// Vector of external source 0. Official \[1].
pub const EXTERNAL_VECTOR_BASE: u8 = 0x50;
/// Level of each internal source, indexed by source number. Official \[1].
pub const INTERNAL_LEVELS: [u8; 14] = [
    0xF, 0xE, 0xD, 0xC, 0xB, 0xA, 0x9, 0x8, 0x8, 0x6, 0x6, 0x5, 0x3, 0x2,
];
/// IMS bits that exist: the fourteen internal masks and the A-bus mask.
pub const IMS_MASK: u32 = 0xBFFF;
/// IMS bit that masks every A-bus source.
pub const IMS_EXTERNAL: u32 = 0x8000;
/// IST bits that exist.
pub const IST_MASK: u32 = 0xFFFF_3FFF;

/// Register offsets from the SCU base.
pub mod reg {
    /// Offset of the first register of DMA level `n` is `n * LEVEL_STRIDE`.
    pub const LEVEL_STRIDE: u32 = 0x20;
    pub const DNR: u32 = 0x00;
    pub const DNW: u32 = 0x04;
    pub const DNC: u32 = 0x08;
    pub const DNAD: u32 = 0x0C;
    pub const DNEN: u32 = 0x10;
    pub const DNMD: u32 = 0x14;
    pub const DSTP: u32 = 0x60;
    pub const DSTA: u32 = 0x7C;
    pub const PPAF: u32 = 0x80;
    pub const PPD: u32 = 0x84;
    pub const PDA: u32 = 0x88;
    pub const PDD: u32 = 0x8C;
    pub const T0C: u32 = 0x90;
    pub const T1S: u32 = 0x94;
    pub const T1MD: u32 = 0x98;
    pub const IMS: u32 = 0xA0;
    pub const IST: u32 = 0xA4;
    pub const AIACK: u32 = 0xA8;
    pub const ASR0: u32 = 0xB0;
    pub const ASR1: u32 = 0xB4;
    pub const AREF: u32 = 0xB8;
    pub const RSEL: u32 = 0xC4;
    pub const VER: u32 = 0xC8;
}

/// DSTA bits, \[1] pp. 48 to 50. Arrays are indexed by level.
pub mod dma_status {
    pub const DSP_OPERATING: u32 = 1;
    pub const OPERATING: [u32; 3] = [1 << 4, 1 << 8, 1 << 12];
    pub const WAITING: [u32; 3] = [1 << 5, 1 << 9, 1 << 13];
    /// Interrupted by a higher level. Nothing interrupts level 2.
    pub const INTERRUPTED: [u32; 3] = [1 << 16, 1 << 17, 0];
    pub const A_BUS: u32 = 1 << 20;
    pub const B_BUS: u32 = 1 << 21;
    pub const DSP_BUS: u32 = 1 << 22;
}

/// ASR0 bits that exist: waits, burst length, bus size, prefetch and
/// precharge for CS0 and CS1. Official \[1] p. 162.
pub const ASR0_MASK: u32 = 0xFFFD_FFFD;
/// ASR1 bits that exist: CS2 has no wait numbers. Official \[1] p. 162.
pub const ASR1_MASK: u32 = 0xF00D_FFFD;

/// T1MD bit 0: both timers run.
const T1MD_ENABLE: u32 = 1;
/// T1MD bit 8: timer 1 interrupts only on the line timer 0 matched.
const T1MD_MATCHED_LINE: u32 = 1 << 8;

/// Internal interrupt sources, numbered as their IMS and IST bits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Source {
    VBlankIn = 0,
    VBlankOut = 1,
    HBlankIn = 2,
    Timer0 = 3,
    Timer1 = 4,
    DspEnd = 5,
    SoundRequest = 6,
    SystemManager = 7,
    Pad = 8,
    Dma2End = 9,
    Dma1End = 10,
    Dma0End = 11,
    DmaIllegal = 12,
    SpriteDrawEnd = 13,
}

impl Source {
    /// The IST and IMS bit of this source.
    #[must_use]
    pub const fn bit(self) -> u32 {
        1 << (self as u32)
    }
}

/// What the SCU presents to the master SH-2: a level on the IRL pins and the
/// vector it supplies in the acknowledge cycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Request {
    pub level: u8,
    pub vector: u8,
    /// The IST bit that is cleared when the request goes to the pins.
    pub status_bit: u32,
}

/// Level of external source `m` (0..=15). Official \[1].
#[must_use]
pub const fn external_level(source: u32) -> u8 {
    match source {
        0..=3 => 7,
        4..=7 => 4,
        _ => 1,
    }
}

/// The highest-priority unmasked pending request, if any.
///
/// Among sources of equal level the lower vector wins; \[1] lists the
/// sources in that order and does not state a tie rule, so this ordering is
/// a reading (U-4833 covers the acknowledge side).
#[must_use]
pub fn highest_request(status: u32, mask: u32) -> Option<Request> {
    let mut best: Option<Request> = None;
    for source in 0..INTERNAL_SOURCES {
        let bit = 1 << source;
        if status & bit != 0 && mask & bit == 0 {
            let level = INTERNAL_LEVELS[source as usize];
            if best.is_none_or(|b| level > b.level) {
                best = Some(Request {
                    level,
                    vector: INTERNAL_VECTOR_BASE + low8(source),
                    status_bit: bit,
                });
            }
        }
    }
    if mask & IMS_EXTERNAL == 0 {
        for external in 0..EXTERNAL_SOURCES {
            let bit = 1 << (16 + external);
            let level = external_level(external);
            if status & bit != 0 && best.is_none_or(|b| level > b.level) {
                best = Some(Request {
                    level,
                    vector: EXTERNAL_VECTOR_BASE + low8(external),
                    status_bit: bit,
                });
            }
        }
    }
    best
}

/// The request with a given vector, or `None` if no source has it.
fn request_of(vector: u8) -> Option<Request> {
    let (first, count, shift) = if vector < EXTERNAL_VECTOR_BASE {
        (INTERNAL_VECTOR_BASE, INTERNAL_SOURCES, 0)
    } else {
        (EXTERNAL_VECTOR_BASE, EXTERNAL_SOURCES, 16)
    };
    let source = u32::from(vector.checked_sub(first)?);
    (source < count).then(|| Request {
        level: if shift == 0 {
            INTERNAL_LEVELS[source as usize]
        } else {
            external_level(source)
        },
        vector,
        status_bit: 1 << (source + shift),
    })
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "callers pass values below 256"
)]
const fn low8(value: u32) -> u8 {
    value as u8
}

/// DMA start factor, `DnMD` bits 2..0. Official \[1].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum StartFactor {
    VBlankIn = 0,
    VBlankOut = 1,
    HBlankIn = 2,
    Timer0 = 3,
    Timer1 = 4,
    SoundRequest = 5,
    SpriteDrawEnd = 6,
    /// The start bit of `DnEN`.
    #[default]
    Enable = 7,
}

/// The six registers of one DMA level, as written.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DmaLevel {
    /// `DnR`, 27 bits.
    pub read_address: u32,
    /// `DnW`, 27 bits.
    pub write_address: u32,
    /// `DnC`, 20 bits on level 0 and 12 bits on levels 1 and 2.
    pub count: u32,
    /// `DnAD`, bit 8 and bits 2..0.
    pub add: u32,
    /// `DnEN`, bit 8 and bit 0.
    pub enable: u32,
    /// `DnMD`, bits 24, 16, 8 and 2..0.
    pub mode: u32,
}

pod_struct!(DmaLevel {
    1 => read_address: u32,
    2 => write_address: u32,
    3 => count: u32,
    4 => add: u32,
    5 => enable: u32,
    6 => mode: u32,
});

/// Address mask of `DnR` and `DnW`.
pub const DMA_ADDRESS_MASK: u32 = 0x07FF_FFFF;
/// Bits of `DnAD` that exist.
pub const DMA_ADD_MASK: u32 = 0x0107;
/// Bits of `DnEN` that exist.
pub const DMA_ENABLE_MASK: u32 = 0x0101;
/// Bits of `DnMD` that exist.
pub const DMA_MODE_MASK: u32 = 0x0101_0107;

impl DmaLevel {
    /// Count mask of level `level`.
    #[must_use]
    pub const fn count_mask(level: usize) -> u32 {
        if level == 0 { 0x000F_FFFF } else { 0x0FFF }
    }

    /// Bytes one start moves: a stored zero means the maximum. Official \[1].
    #[must_use]
    pub const fn bytes(&self, level: usize) -> u32 {
        if self.count == 0 {
            Self::count_mask(level) + 1
        } else {
            self.count
        }
    }

    /// Bytes added to the read address per transfer unit: 0 or 4.
    #[must_use]
    pub const fn read_add(&self) -> u32 {
        if self.add & 0x100 == 0 { 0 } else { 4 }
    }

    /// Bytes added to the write address per transfer unit:
    /// 0, 2, 4, 8, 16, 32, 64 or 128.
    #[must_use]
    pub const fn write_add(&self) -> u32 {
        match self.add & 7 {
            0 => 0,
            n => 1 << n,
        }
    }

    #[must_use]
    pub const fn enabled(&self) -> bool {
        self.enable & 0x100 != 0
    }

    #[must_use]
    pub const fn indirect(&self) -> bool {
        self.mode & 0x0100_0000 != 0
    }

    #[must_use]
    pub const fn keeps_read_address(&self) -> bool {
        self.mode & 0x0001_0000 != 0
    }

    #[must_use]
    pub const fn keeps_write_address(&self) -> bool {
        self.mode & 0x0000_0100 != 0
    }

    #[must_use]
    pub const fn factor(&self) -> StartFactor {
        match self.mode & 7 {
            0 => StartFactor::VBlankIn,
            1 => StartFactor::VBlankOut,
            2 => StartFactor::HBlankIn,
            3 => StartFactor::Timer0,
            4 => StartFactor::Timer1,
            5 => StartFactor::SoundRequest,
            6 => StartFactor::SpriteDrawEnd,
            _ => StartFactor::Enable,
        }
    }
}

/// Board identity of the fitted SCU.
#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// Value of the version register. It differs between console revisions;
    /// the board profile supplies it.
    pub version: u8,
}

/// Registers, latches and the DSP.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScuState {
    pub dma: [DmaLevel; DMA_LEVELS],
    /// T0C, 10 bits.
    pub timer0_compare: u32,
    /// T1S, 9 bits.
    pub timer1_set: u32,
    /// T1MD, bits 8 and 0.
    pub timer1_mode: u32,
    /// Timer 0 line counter.
    pub timer0: u32,
    /// Timer 1 dot counter.
    pub timer1: u32,
    /// IMS. Power-on value masks every source.
    pub mask: u32,
    /// IST.
    pub status: u32,
    /// AIACK bit 0.
    pub abus_ack: u32,
    pub abus_set: [u32; 2],
    pub abus_refresh: u32,
    pub sdram_select: u32,
    pub dsp: dsp::DspState,
    /// Progress of each DMA level.
    pub runs: [dma::DmaRun; DMA_LEVELS],
    /// Vector of the request on the pins of the master, 0 for none (quirk 3).
    pub presented: u8,
}

pod_struct!(ScuState {
    1 => dma: [DmaLevel; DMA_LEVELS],
    3 => timer0_compare: u32,
    4 => timer1_set: u32,
    5 => timer1_mode: u32,
    6 => timer0: u32,
    7 => timer1: u32,
    8 => mask: u32,
    9 => status: u32,
    10 => abus_ack: u32,
    11 => abus_set: [u32; 2],
    12 => abus_refresh: u32,
    13 => sdram_select: u32,
    14 => dsp: dsp::DspState,
    15 => runs: [dma::DmaRun; DMA_LEVELS],
    16 => presented: u8,
});

impl ScuState {
    /// Registers after power-on: every interrupt masked, nothing pending.
    #[must_use]
    pub const fn power_on() -> Self {
        let level = DmaLevel {
            read_address: 0,
            write_address: 0,
            count: 0,
            add: 0x101,
            enable: 0,
            mode: 7,
        };
        Self {
            dma: [level; DMA_LEVELS],
            timer0_compare: 0,
            timer1_set: 0,
            timer1_mode: 0,
            timer0: 0,
            timer1: 0,
            mask: IMS_MASK,
            status: 0,
            abus_ack: 0,
            abus_set: [0; 2],
            // ARFEN is set at power-on, final specifications item 33.
            abus_refresh: 0x10,
            sdram_select: 0,
            dsp: dsp::DspState::power_on(),
            runs: [dma::DmaRun::IDLE; DMA_LEVELS],
            presented: 0,
        }
    }
}

impl ScuState {
    /// The request that goes to the pins when they are free. A-bus sources wait
    /// while AIACK is 0 (quirk 11).
    fn candidate(&self) -> Option<Request> {
        let status = if self.abus_ack == 0 {
            self.status & 0xFFFF
        } else {
            self.status
        };
        highest_request(status, self.mask)
    }

    /// Put the next request on the pins, unless one is there already.
    fn present(&mut self) {
        if self.presented == 0
            && let Some(request) = self.candidate()
        {
            self.presented = request.vector;
            self.status &= !request.status_bit;
        }
    }
}

/// What a register write asks the board to do next.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Effect {
    None,
    /// This DMA level started: the board calls [`Scu::step_dma`] until the
    /// level ends.
    DmaStart(usize),
    /// DSTP bit 0 was written and every DMA level stopped.
    DmaStop,
    /// The interrupt lines may have changed.
    Interrupts,
    /// A DSP port was written.
    Dsp,
}

/// The System Control Unit.
#[derive(Clone, Debug)]
pub struct Scu {
    config: Config,
    state: ScuState,
}

impl Scu {
    #[must_use]
    pub const fn new(config: Config) -> Self {
        Self {
            config,
            state: ScuState::power_on(),
        }
    }

    #[must_use]
    pub const fn state(&self) -> &ScuState {
        &self.state
    }

    /// Reset at power-on, by SYSRES or by a clock change: every register
    /// takes its initial value and transfers and programs stop. \[1] gives
    /// initial values only; that the three resets are equal is an assumption.
    pub fn reset(&mut self) {
        self.state = ScuState::power_on();
    }

    /// The request on the pins of the master SH-2.
    #[must_use]
    pub fn request(&self) -> Option<Request> {
        request_of(self.state.presented)
    }

    /// Raise an internal source and start the DMA levels that wait for it.
    pub fn raise(&mut self, source: Source) {
        self.state.status |= source.bit();
        self.state.present();
        self.state.trigger(source);
    }

    /// Raise external (A-bus) source `source` (0..=15).
    pub fn raise_external(&mut self, source: u32) {
        self.state.status |= 1 << (16 + (source & 15));
        self.state.present();
    }

    /// The acknowledge cycle of the master: the request leaves the pins and
    /// every source is masked (quirk 3). `None` when no request is there.
    pub fn acknowledge(&mut self) -> Option<Request> {
        let request = self.request()?;
        self.state.presented = 0;
        self.state.mask = IMS_MASK;
        if request.status_bit > 0xFFFF {
            self.state.abus_ack = 0;
        }
        Some(request)
    }

    /// The raster reached V-blank-out: raises the interrupt and clears
    /// timer 0, which matches here when T0C is 0 (quirk 10).
    pub fn v_blank_out(&mut self) {
        self.raise(Source::VBlankOut);
        self.state.timer0 = 0;
        self.compare_timer0();
    }

    /// The raster reached H-blank-in: raises the interrupt, advances timer 0
    /// and loads timer 1 when it is stopped and the timers are enabled.
    pub fn h_blank_in(&mut self) {
        self.raise(Source::HBlankIn);
        self.state.timer0 = (self.state.timer0 + 1) & 0x3FF;
        self.compare_timer0();
        let s = &mut self.state;
        if s.timer1 == 0 && s.timer1_mode & T1MD_ENABLE != 0 {
            s.timer1 = if s.timer1_set == 0 { 512 } else { s.timer1_set };
        }
    }

    /// Advance timer 1 by `counts` periods of its 7 MHz clock. It stops at
    /// zero and interrupts there, on every line or, with T1MD bit 8, only
    /// while timer 0 matches.
    pub fn advance_timer1(&mut self, counts: u32) {
        let s = &mut self.state;
        if s.timer1 == 0 {
            return;
        }
        s.timer1 = s.timer1.saturating_sub(counts);
        let selected = s.timer1_mode & T1MD_MATCHED_LINE == 0 || s.timer0 == s.timer0_compare;
        if s.timer1 == 0 && s.timer1_mode & T1MD_ENABLE != 0 && selected {
            self.raise(Source::Timer1);
        }
    }

    fn compare_timer0(&mut self) {
        let s = &self.state;
        if s.timer1_mode & T1MD_ENABLE != 0 && s.timer0 == s.timer0_compare {
            self.raise(Source::Timer0);
        }
    }

    /// Run one DSP instruction, if the DSP is executing or a single step was
    /// requested. Returns `true` when a DMA instruction started: the board
    /// then moves the data with [`Scu::dsp_mut`]. ENDI raises the DSP end
    /// interrupt here.
    pub fn step_dsp(&mut self) -> bool {
        match self.state.dsp.step() {
            exec::Event::EndInterrupt => {
                self.raise(Source::DspEnd);
                false
            }
            exec::Event::Transfer => true,
            exec::Event::None => false,
        }
    }

    /// The DSP, for the board's side of a DSP DMA instruction.
    pub fn dsp_mut(&mut self) -> &mut dsp::DspState {
        &mut self.state.dsp
    }

    /// Side-effect-free long read of the register at `offset` (a multiple of
    /// four below `D0h`). Matches [`Scu::read`] without clearing `PPAF` flags
    /// or advancing `PDA` on `PDD`.
    #[must_use]
    pub fn peek(&self, offset: u32) -> Option<u32> {
        let s = &self.state;
        match offset {
            0x00..=0x57 => {
                let level = (offset / reg::LEVEL_STRIDE) as usize;
                let d = &s.dma[level];
                match offset % reg::LEVEL_STRIDE {
                    reg::DNR => Some(d.read_address),
                    reg::DNW => Some(d.write_address),
                    reg::DNC => Some(d.count),
                    _ => None,
                }
            }
            reg::DSTA => Some(s.dma_status()),
            reg::PPAF => Some(s.dsp.control_peek()),
            reg::PDD => Some(s.dsp.data_port_peek()),
            reg::IST => Some(s.status),
            reg::AIACK => Some(s.abus_ack),
            reg::RSEL => Some(s.sdram_select),
            reg::VER => Some(u32::from(self.config.version & 0xF)),
            _ => None,
        }
    }

    /// Long read of the register at `offset` (a multiple of four below
    /// `D0h`). Registers that \[1] marks write-only, and offsets with no
    /// register, return `None`: the board decides the bus value (U-4801).
    /// Reading the DSP data port advances its address, so this is a bus
    /// read, never a debugger peek.
    pub fn read(&mut self, offset: u32) -> Option<u32> {
        let s = &mut self.state;
        match offset {
            0x00..=0x57 => {
                let level = (offset / reg::LEVEL_STRIDE) as usize;
                let d = &s.dma[level];
                match offset % reg::LEVEL_STRIDE {
                    reg::DNR => Some(d.read_address),
                    reg::DNW => Some(d.write_address),
                    reg::DNC => Some(d.count),
                    _ => None,
                }
            }
            reg::DSTA => Some(s.dma_status()),
            reg::PPAF => Some(s.dsp.control_read()),
            reg::PDD => Some(s.dsp.data_port_read()),
            reg::IST => Some(s.status),
            reg::AIACK => Some(s.abus_ack),
            reg::RSEL => Some(s.sdram_select),
            reg::VER => Some(u32::from(self.config.version & 0xF)),
            _ => None,
        }
    }

    /// Long write of the register at `offset`.
    pub fn write(&mut self, offset: u32, value: u32) -> Effect {
        let s = &mut self.state;
        match offset {
            0x00..=0x57 => {
                let effect = write_dma(&mut s.dma, offset, value);
                if let Effect::DmaStart(level) = effect {
                    return match s.start_level(level) {
                        dma::StartOutcome::Started => Effect::DmaStart(level),
                        dma::StartOutcome::Illegal => Effect::Interrupts,
                        dma::StartOutcome::Ignored => Effect::None,
                    };
                }
                effect
            }
            reg::DSTP => {
                if value & 1 == 0 {
                    Effect::None
                } else {
                    s.stop_dma();
                    Effect::DmaStop
                }
            }
            reg::PPAF => {
                s.dsp.control_write(value);
                Effect::Dsp
            }
            reg::PPD => {
                s.dsp.program_port_write(value);
                Effect::Dsp
            }
            reg::PDA => {
                s.dsp.data_address_write(value);
                Effect::Dsp
            }
            reg::PDD => {
                s.dsp.data_port_write(value);
                Effect::Dsp
            }
            reg::T0C => {
                s.timer0_compare = value & 0x3FF;
                Effect::None
            }
            reg::T1S => {
                s.timer1_set = value & 0x1FF;
                Effect::None
            }
            reg::T1MD => {
                s.timer1_mode = value & 0x101;
                Effect::None
            }
            reg::IMS => {
                s.mask = value & IMS_MASK;
                s.present();
                Effect::Interrupts
            }
            reg::IST => {
                // Writing 0 clears a pending bit, writing 1 keeps it (quirk 3).
                s.status &= value & IST_MASK;
                Effect::Interrupts
            }
            reg::AIACK => {
                s.abus_ack = value & 1;
                s.present();
                Effect::Interrupts
            }
            reg::ASR0 => {
                s.abus_set[0] = value & ASR0_MASK;
                Effect::None
            }
            reg::ASR1 => {
                s.abus_set[1] = value & ASR1_MASK;
                Effect::None
            }
            reg::AREF => {
                s.abus_refresh = value & 0x1F;
                Effect::None
            }
            reg::RSEL => {
                s.sdram_select = value & 1;
                Effect::None
            }
            _ => Effect::None,
        }
    }
}

/// Write to one of the eighteen DMA level registers.
fn write_dma(dma: &mut [DmaLevel; DMA_LEVELS], offset: u32, value: u32) -> Effect {
    let level = (offset / reg::LEVEL_STRIDE) as usize;
    let d = &mut dma[level];
    match offset % reg::LEVEL_STRIDE {
        reg::DNR => d.read_address = value & DMA_ADDRESS_MASK,
        reg::DNW => d.write_address = value & DMA_ADDRESS_MASK,
        reg::DNC => d.count = value & DmaLevel::count_mask(level),
        reg::DNAD => d.add = value & DMA_ADD_MASK,
        reg::DNEN => {
            d.enable = value & DMA_ENABLE_MASK;
            if d.enable == DMA_ENABLE_MASK && d.mode & 7 == 7 {
                return Effect::DmaStart(level);
            }
        }
        reg::DNMD => d.mode = value & DMA_MODE_MASK,
        _ => {}
    }
    Effect::None
}

impl Stateful for Scu {
    type Scalars = ScuState;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"SACU";
    const VERSION: u16 = 2;

    fn config(&self) -> &Self::Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.state;
    }

    fn load_scalars(&mut self, source: &Self::Scalars) {
        self.state = *source;
    }

    fn validate(st: &Self::Scalars, _: &Self::Config) -> Result<(), StateError> {
        let registers_fit = st.mask & !IMS_MASK == 0
            && st.status & !IST_MASK == 0
            && st.timer0_compare <= 0x3FF
            && st.timer1_set <= 0x1FF
            && st.timer1_mode & !0x101 == 0
            && st.abus_ack <= 1
            && st.abus_set[0] & !ASR0_MASK == 0
            && st.abus_set[1] & !ASR1_MASK == 0
            && st.timer0 <= 0x3FF
            && st.timer1 <= 512;
        let dma_fits = st.dma.iter().enumerate().all(|(level, d)| {
            d.read_address & !DMA_ADDRESS_MASK == 0
                && d.write_address & !DMA_ADDRESS_MASK == 0
                && d.count & !DmaLevel::count_mask(level) == 0
                && d.add & !DMA_ADD_MASK == 0
                && d.enable & !DMA_ENABLE_MASK == 0
                && d.mode & !DMA_MODE_MASK == 0
                && st.runs[level].fits(level)
        });
        // A source that can go to free pins is never left waiting.
        let pins_fit = if st.presented == 0 {
            st.candidate().is_none()
        } else {
            request_of(st.presented).is_some()
        };
        if registers_fit && pins_fit && dma_fits && st.dsp.fits() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}
}

#[cfg(test)]
mod dma_tests;
#[cfg(test)]
mod exec_tests;
#[cfg(test)]
mod tests;
