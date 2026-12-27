// SPDX-License-Identifier: MPL-2.0
//! Intel 8253 and 8253-5 programmable interval timer.
//!
//! # Used in
//!
//! Fujitsu FM Towns Marty. This crate has no machine wiring yet.
//!
//! # Overview
//!
//! Three independent 16-bit down counters share an 8-bit programming bus.
//! Each has its own CLK, GATE and OUT. The interface advances whole input
//! pulses, with counter changes at the falling edge. \[1] pp. 6-214–6-217.
//!
//! # Register map
//!
//! ```text
//! A1:A0  Read            Write
//!  00    Counter 0 data  Counter 0 count
//!  01    Counter 1 data  Counter 1 count
//!  10    Counter 2 data  Counter 2 count
//!  11    Undefined       Control word
//!
//! Control  7:6 select     00/01/10 counter 0/1/2, 11 illegal
//!          5:4 read/load  00 latch, 01 low, 10 high, 11 low then high
//!          3:1 mode       000/001/010/011/100/101 modes 0–5
//!                         110 and 111 alias modes 2 and 3
//!            0 base       0 binary, 1 packed decimal
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Count writes take one or two bytes in the selected order. A zero
//!    reload means 65,536 in binary or 10,000 in BCD. Clearing an unwritten
//!    byte on single-byte programming is inferred from \[2] p. 4.
//!    \[1] pp. 6-215, 6-218.
//! 2. Mode 0 counts with GATE high and raises OUT at zero. A count write
//!    clears OUT. A two-byte write pauses counting after its first byte,
//!    which also clears OUT (inferred from \[2] p. 11). The completed count
//!    transfers on the next pulse, even with GATE low (inferred from the
//!    same page for the GATE-low transfer).
//!    The counter wraps after zero and OUT stays high. \[1] mode 0, Fig. 7.
//! 3. Mode 1 starts or restarts on a GATE rise. The next pulse transfers
//!    the latest complete count and takes OUT low for N pulses. Writes
//!    during the one-shot wait for a trigger. The idle high level is shown
//!    in the timing diagram. \[1] pp. 6-215–6-217.
//! 4. Mode 2 takes OUT low at count 1 and reloads at zero as OUT returns
//!    high. Writes replace the count at the next reload. GATE low forces
//!    OUT high at once and pauses decrementing. The next GATE rise
//!    schedules a load for the next pulse. \[1] Fig. 6 and pp. 6-216–6-217.
//! 5. Mode 3 shares the mode 2 GATE behaviour. Each OUT transition
//!    reloads the full count, including pending writes. Even counts
//!    decrement by two. With an odd reload the first decrement is one
//!    when high and three when low, then two thereafter. This gives
//!    (N+1)/2 high and (N-1)/2 low. The alternate printing's diagram
//!    labels elapsed pulse positions with a 4, 3, 2, 1 countdown. The
//!    live register follows the decrement-by-two prose (inferred reading
//!    of the diagram). \[1] order 231306-001 p. 2-18 and alternate p. 6-217.
//! 6. Mode 4 is armed by a completed write, including during counting.
//!    The next pulse loads the count and at zero OUT strobes low for one
//!    pulse. GATE pauses decrementing. On the first pulse after GATE
//!    rises, the paused count is held, as shown in the second mode 4
//!    trace on p. 6-217. Page 6-216 describes both keeping the current
//!    period and restarting after a rewrite. This model takes the next-CLK
//!    restart specified in order 231306-001 p. 2-18 (inferred resolution).
//!    Transfer with GATE low and strobe recovery on the next pulse
//!    regardless of GATE are inferred from \[2] pp. 15–16.
//!    \[1] mode 4 and pp. 6-216–6-217.
//! 7. Mode 5 transfers the latest complete count on the pulse after a
//!    GATE rise and strobes low for one pulse at zero. A new trigger
//!    restarts the delay. Deferring writes until a trigger and wrapping
//!    after terminal count in modes 1, 4 and 5 are inferred from \[2]
//!    pp. 16–17. \[1] pp. 6-216–6-217.
//! 8. Latching captures the live count without stopping CLK. Reads use
//!    the programmed byte order and consume the latch after the last byte.
//!    Bare reads sample each byte live, so a word can tear. Keeping an
//!    unread latch on a second latch command is inferred from \[2] p. 7.
//!    \[1] p. 6-219.
//! 9. Illegal and unspecified accesses have deterministic behaviour
//!    (inferred, \[1] pp. 6-215, 6-218–6-219; \[2] pp. 4, 17).
//!    Power-on is unprogrammed with GATE low and OUT high (OUT:
//!    `single-source (Geartowns)`, `system/i8253_inline.h`); control reads
//!    return 0xff and reserved selects and unprogrammed writes are ignored.
//!    For interleaved data accesses the read and write byte positions are
//!    independent, and a latch takes effect at the current read byte.
//!    A new mode control word clears the live count and drops an unread
//!    latch (inferred, \[1] p. 6-215; \[2] p. 4).
//!    Invalid BCD digits contribute their face value modulo 10,000.
//!    Mode 2 count 1 is treated as 2, and mode 3 count 1 has a
//!    zero-length low phase. An unarmed GATE trigger has
//!    no effect. A trigger pulse in modes 1, 2, 3 and 5 is remembered until
//!    CLK even if GATE falls in the meantime (inferred from \[2] p. 17).
//!    A periodic load can transfer with GATE low (inferred, \[1] p. 6-216).
//!
//! # Known unknowns
//!
//! - Actual 8253 behaviour for the inferred single-byte fill, GATE-low
//!   transfers, mode 0 first-byte OUT clearing, mode 4 strobe recovery,
//!   mode 5 active rewrites, and post-terminal wrapping in modes 1, 4
//!   and 5 needs hardware confirmation.
//! - Repeated latch commands, the power-on state, reserved bus operations,
//!   interleaved bus operations, control-word clearing of the live count
//!   and unread latch, malformed BCD, periodic count 1 and unarmed or
//!   sub-clock GATE pulses need hardware confirmation.
//! - The mode 3 figure labels and conflicting mode 4 rewrite text need
//!   hardware confirmation.
//! - Electrical setup/hold violations and propagation delays are outside
//!   the whole-pulse interface.
//!
//! # References
//!
//! - \[1] Intel, *8253/8253-5 Programmable Interval Timer*, Peripheral
//!   Components handbook, Volume II (1988), order 231306-001 (November
//!   1986), pp. 2-15–2-23. Alternate printing pp. 6-213–6-223, with
//!   timing diagrams on p. 6-217.
//! - \[2] Intel, *8254 Programmable Interval Timer*, order 231164,
//!   pp. 4, 7, 11–17. Used only where the 8253 sheet leaves a detail open.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::{pod_enum, pod_struct};

#[cfg(test)]
mod tests;

const ADDRESS_MASK: u8 = 0b11;
const CONTROL: u8 = 3;
const SELECT_SHIFT: u8 = 6;
const ACCESS_SHIFT: u8 = 4;
const ACCESS_MASK: u8 = 0b11;
const MODE_SHIFT: u8 = 1;
const MODE_MASK: u8 = 0b111;
const BCD_BIT: u8 = 1;
const DIGIT_MASK: u16 = 0xf;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Mode {
    Interrupt = 0,
    OneShot = 1,
    Rate = 2,
    Square = 3,
    SoftwareStrobe = 4,
    HardwareStrobe = 5,
}

pod_enum!(Mode: u8 {
    Interrupt = 0, OneShot = 1, Rate = 2, Square = 3,
    SoftwareStrobe = 4, HardwareStrobe = 5,
});

impl Mode {
    const fn decode(word: u8) -> Self {
        match (word >> MODE_SHIFT) & MODE_MASK {
            0 => Self::Interrupt,
            1 => Self::OneShot,
            2 | 6 => Self::Rate,
            3 | 7 => Self::Square,
            4 => Self::SoftwareStrobe,
            _ => Self::HardwareStrobe,
        }
    }

    const fn periodic(self) -> bool {
        matches!(self, Self::Rate | Self::Square)
    }

    const fn level_gated(self) -> bool {
        matches!(
            self,
            Self::Interrupt | Self::Rate | Self::Square | Self::SoftwareStrobe
        )
    }

    const fn software_started(self) -> bool {
        matches!(self, Self::Interrupt | Self::SoftwareStrobe)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Access {
    Latch = 0,
    Low = 1,
    High = 2,
    Word = 3,
}

pod_enum!(Access: u8 { Latch = 0, Low = 1, High = 2, Word = 3 });

impl Access {
    const fn decode(word: u8) -> Self {
        match (word >> ACCESS_SHIFT) & ACCESS_MASK {
            0 => Self::Latch,
            1 => Self::Low,
            2 => Self::High,
            _ => Self::Word,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Phase {
    Idle = 0,
    Counting = 1,
    Strobe = 2,
    Wrap = 3,
}

pod_enum!(Phase: u8 { Idle = 0, Counting = 1, Strobe = 2, Wrap = 3 });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Pending {
    None = 0,
    Load = 1,
    Resume = 2,
}

pod_enum!(Pending: u8 { None = 0, Load = 1, Resume = 2 });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Base {
    Binary = 0,
    Decimal = 1,
}

pod_enum!(Base: u8 { Binary = 0, Decimal = 1 });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Bus {
    access: Access,
    write_high: bool,
    low_byte: u8,
    read_high: bool,
    latched: bool,
    read_latch: u16,
}

pod_struct!(Bus {
    1 => access: Access,
    2 => write_high: bool,
    3 => low_byte: u8,
    4 => read_high: bool,
    5 => latched: bool,
    6 => read_latch: u16,
});

impl Bus {
    const RESET: Self = Self {
        access: Access::Latch,
        write_high: false,
        low_byte: 0,
        read_high: false,
        latched: false,
        read_latch: 0,
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Counter {
    mode: Mode,
    phase: Phase,
    base: Base,
    gate: bool,
    out: bool,
    reload: u32,
    count: u32,
    active_reload: u32,
    pending: Pending,
    bus: Bus,
}

pod_struct!(Counter {
    1 => mode: Mode,
    2 => phase: Phase,
    3 => base: Base,
    4 => gate: bool,
    5 => out: bool,
    6 => reload: u32 => 0..65537,
    7 => count: u32 => 0..65537,
    8 => active_reload: u32 => 0..65537,
    9 => pending: Pending,
    10 => bus: Bus,
});

impl Counter {
    const RESET: Self = Self {
        mode: Mode::Interrupt,
        phase: Phase::Idle,
        base: Base::Binary,
        gate: false,
        out: true,
        reload: 0,
        count: 0,
        active_reload: 0,
        pending: Pending::None,
        bus: Bus::RESET,
    };

    const fn modulus(self) -> u32 {
        match self.base {
            Base::Binary => 65_536,
            Base::Decimal => 10_000,
        }
    }

    fn valid(self) -> bool {
        let modulus = self.modulus();
        if self.count > modulus || self.reload > modulus || self.active_reload > modulus {
            return false;
        }
        if self.bus.access == Access::Latch {
            return self
                == Self {
                    gate: self.gate,
                    ..Self::RESET
                };
        }
        if self.bus.access != Access::Word
            && (self.bus.read_high || self.bus.write_high || self.bus.low_byte != 0)
        {
            return false;
        }
        if self.base == Base::Decimal
            && (0..4).any(|digit| (self.bus.read_latch >> (4 * digit)) & DIGIT_MASK > 9)
        {
            return false;
        }
        if self.mode == Mode::Rate && (self.reload == 1 || self.active_reload == 1) {
            return false;
        }
        let pending_valid = match self.pending {
            Pending::None => true,
            Pending::Load => self.reload != 0,
            Pending::Resume => {
                self.mode == Mode::SoftwareStrobe && self.phase == Phase::Counting && self.gate
            }
        };
        pending_valid
            && match self.phase {
                Phase::Idle => {
                    !self.mode.periodic() || self.reload == 0 || self.pending == Pending::Load
                }
                Phase::Counting => {
                    self.count != 0 && self.count <= self.active_reload && self.reload != 0
                }
                Phase::Strobe => {
                    matches!(self.mode, Mode::SoftwareStrobe | Mode::HardwareStrobe)
                        && self.count == 0
                        && !self.out
                        && self.reload != 0
                        && self.active_reload != 0
                }
                Phase::Wrap => {
                    !self.mode.periodic()
                        && (self.out
                            || (self.mode == Mode::Interrupt && self.pending == Pending::Load))
                        && self.reload != 0
                        && self.active_reload != 0
                        && self.count < modulus
                }
            }
    }

    fn program(&mut self, word: u8) {
        let access = Access::decode(word);
        if access == Access::Latch {
            if !self.bus.latched && self.bus.access != Access::Latch {
                self.bus.read_latch = self.raw_count();
                self.bus.latched = true;
            }
        } else {
            let mode = Mode::decode(word);
            *self = Self {
                bus: Bus {
                    access,
                    ..Bus::RESET
                },
                mode,
                gate: self.gate,
                out: mode != Mode::Interrupt,
                base: if word & BCD_BIT != 0 {
                    Base::Decimal
                } else {
                    Base::Binary
                },
                ..Self::RESET
            };
        }
    }

    fn write(&mut self, value: u8) {
        let raw = match self.bus.access {
            Access::Latch => return,
            Access::Low => u16::from(value),
            Access::High => u16::from_le_bytes([0, value]),
            Access::Word if self.bus.write_high => {
                self.bus.write_high = false;
                u16::from_le_bytes([self.bus.low_byte, value])
            }
            Access::Word => {
                self.bus.low_byte = value;
                self.bus.write_high = true;
                if self.mode == Mode::Interrupt {
                    self.out = false;
                    self.phase = Phase::Idle;
                    self.pending = Pending::None;
                }
                return;
            }
        };

        let value = if self.base == Base::Decimal {
            (0..4).rev().fold(0, |sum, digit| {
                sum * 10 + u32::from((raw >> (4 * digit)) & DIGIT_MASK)
            }) % self.modulus()
        } else {
            u32::from(raw)
        };
        self.reload = if value == 0 { self.modulus() } else { value };
        if self.mode == Mode::Rate {
            self.reload = self.reload.max(2);
        }
        if self.mode == Mode::Interrupt {
            self.out = false;
        }
        if self.mode.software_started() || (self.mode.periodic() && self.phase == Phase::Idle) {
            self.pending = Pending::Load;
        }
    }

    fn raw_count(self) -> u16 {
        let mut count = self.count % self.modulus();
        if self.base == Base::Decimal {
            let mut raw = 0;
            for digit in 0..4 {
                raw |= (count % 10) << (4 * digit);
                count /= 10;
            }
            count = raw;
        }
        let [lo, hi, ..] = count.to_le_bytes();
        u16::from_le_bytes([lo, hi])
    }

    fn peek(self) -> u8 {
        if self.bus.access == Access::Latch {
            return 0xff;
        }
        let raw = if self.bus.latched {
            self.bus.read_latch
        } else {
            self.raw_count()
        };
        let [low, high] = raw.to_le_bytes();
        if self.bus.access == Access::High || self.bus.read_high {
            high
        } else {
            low
        }
    }

    fn read(&mut self) -> u8 {
        let value = self.peek();
        self.bus.read_high = self.bus.access == Access::Word && !self.bus.read_high;
        if !self.bus.read_high {
            self.bus.latched = false;
        }
        value
    }

    fn set_gate(&mut self, level: bool) {
        if level && !self.gate && self.reload != 0 {
            match self.mode {
                Mode::OneShot | Mode::Rate | Mode::Square | Mode::HardwareStrobe => {
                    self.pending = Pending::Load;
                }
                Mode::SoftwareStrobe
                    if self.phase == Phase::Counting && self.pending == Pending::None =>
                {
                    self.pending = Pending::Resume;
                }
                Mode::Interrupt | Mode::SoftwareStrobe => (),
            }
        }
        if !level {
            if self.pending == Pending::Resume {
                self.pending = Pending::None;
            }
            if self.mode.periodic() {
                self.out = true;
            }
        }
        self.gate = level;
    }

    fn load(&mut self) {
        self.pending = Pending::None;
        self.count = self.reload;
        self.active_reload = self.reload;
        self.phase = Phase::Counting;
    }

    // Distance to the next load, terminal event, or end of a strobe.
    fn boundary(self) -> Option<u32> {
        // An invalid zero reload must never start an endless sequence of
        // periodic boundaries that cannot be skipped by whole periods.
        if self.mode.periodic() && self.reload == 0 {
            return None;
        }
        if self.pending != Pending::None || self.phase == Phase::Strobe {
            return Some(1);
        }
        if self.phase != Phase::Counting || (self.mode.level_gated() && !self.gate) {
            return None;
        }
        let count = self.count.max(1);
        match self.mode {
            Mode::Rate if self.out => Some(count.saturating_sub(1).max(1)),
            Mode::Rate => Some(1),
            Mode::Square
                if self.out && count == 1 && self.active_reload == 1 && self.reload == 1 =>
            {
                None
            }
            Mode::Square if self.out => Some(count.div_ceil(2)),
            Mode::Square => Some((count / 2).max(1)),
            Mode::Interrupt | Mode::OneShot | Mode::SoftwareStrobe | Mode::HardwareStrobe => {
                Some(count)
            }
        }
    }

    // Advance strictly before a boundary, or through a state with no
    // further boundaries. Wrapping counters can skip any number of wraps.
    fn between(&mut self, pulses: u64) {
        if pulses == 0 || (self.mode.level_gated() && !self.gate) {
            return;
        }
        match self.phase {
            Phase::Idle | Phase::Strobe => (),
            Phase::Wrap => {
                let modulus = self.modulus();
                let elapsed = u32::try_from(pulses % u64::from(modulus)).unwrap_or_default();
                self.count = (self.count % modulus + modulus - elapsed) % modulus;
            }
            Phase::Counting => {
                let elapsed = u32::try_from(pulses).unwrap_or(u32::MAX);
                let delta = if self.mode == Mode::Square {
                    let twice = elapsed.saturating_mul(2);
                    if self.count % 2 == 0 {
                        twice
                    } else if self.out {
                        twice - 1
                    } else {
                        twice.saturating_add(1)
                    }
                } else {
                    elapsed
                };
                if self.mode != Mode::Square || self.active_reload != 1 || self.reload != 1 {
                    self.count = self.count.saturating_sub(delta);
                }
            }
        }
    }

    // Consume a boundary, including the final pulse of the current run.
    fn cross(&mut self) {
        match self.pending {
            Pending::Load => {
                self.load();
                self.out = !matches!(self.mode, Mode::Interrupt | Mode::OneShot);
                return;
            }
            Pending::Resume => {
                self.pending = Pending::None;
                return;
            }
            Pending::None => (),
        }
        if self.phase == Phase::Strobe {
            self.out = true;
            self.phase = Phase::Wrap;
            if !self.mode.level_gated() || self.gate {
                self.count = self.modulus() - 1;
            }
            return;
        }
        match self.mode {
            Mode::Rate if self.out => {
                self.out = false;
                self.count = 1;
            }
            Mode::Rate => {
                self.out = true;
                self.load();
            }
            Mode::Square => {
                self.out = !self.out || self.reload == 1;
                self.load();
            }
            Mode::Interrupt | Mode::OneShot => {
                self.out = true;
                self.phase = Phase::Wrap;
                self.count = 0;
            }
            Mode::SoftwareStrobe | Mode::HardwareStrobe => {
                self.out = false;
                self.phase = Phase::Strobe;
                self.count = 0;
            }
        }
    }

    fn advance(&mut self, mut pulses: u64) {
        while pulses != 0 {
            // Once the active reload matches the programmed one, a whole
            // period returns OUT and the counting element to the same state.
            if self.mode.periodic()
                && self.gate
                && self.pending == Pending::None
                && self.phase == Phase::Counting
                && self.active_reload == self.reload
                && self.reload != 0
            {
                pulses %= u64::from(self.reload);
            }
            if let Some(distance) = self.boundary().map(u64::from).filter(|&n| n <= pulses) {
                self.cross();
                pulses -= distance;
            } else {
                self.between(pulses);
                break;
            }
        }
    }
}

/// One OUT transition caused by advancing a counter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Edge {
    /// One-based pulse offset within the call to [`I8253::clock`].
    pub offset: u64,
    /// The new OUT level.
    pub level: bool,
}

/// Lazy, allocation-free list of OUT transitions from one clock advance.
#[derive(Clone, Debug)]
pub struct Edges {
    counter: Counter,
    elapsed: u64,
    limit: u64,
}

impl Iterator for Edges {
    type Item = Edge;

    fn next(&mut self) -> Option<Edge> {
        let start = self.counter.out;
        while let Some(distance) = self.counter.boundary().map(u64::from) {
            if distance > self.limit - self.elapsed {
                return None;
            }
            self.elapsed += distance;
            self.counter.cross();
            if self.counter.out != start {
                return Some(Edge {
                    offset: self.elapsed,
                    level: self.counter.out,
                });
            }
        }
        None
    }
}

impl core::iter::FusedIterator for Edges {}

/// Three independent programmable down counters and their bus state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct I8253 {
    counters: [Counter; 3],
}

pod_struct!(I8253 { 1 => counters: [Counter; 3] });

/// One counter and its independent read and write sequences.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CounterSnapshot {
    /// Control bits 5–0 with mode aliases resolved. Zero before programming.
    pub control: u8,
    /// Numeric counts, with zero reloads expanded to the counter modulus.
    pub count: u32,
    pub reload: u32,
    pub active_reload: u32,
    pub output: bool,
    /// Unconsumed latch in bus encoding, including packed decimal.
    pub latch: Option<u16>,
    /// First half of an unfinished word write.
    pub low_byte: Option<u8>,
    /// The next word read will take the high byte.
    pub read_high: bool,
    pub next_byte: u8,
}

impl Default for I8253 {
    fn default() -> Self {
        Self::new()
    }
}

impl I8253 {
    /// Construct the deterministic unprogrammed state with all inputs low.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            counters: [Counter::RESET; 3],
        }
    }

    /// Check cross-field invariants after decoding a saved chip state.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.counters.iter().all(|counter| counter.valid())
    }

    /// Write to a counter data port or the control register, using A1:A0.
    pub fn write(&mut self, address: u8, value: u8) {
        let port = address & ADDRESS_MASK;
        if port == CONTROL {
            if let Some(counter) = self.counters.get_mut(usize::from(value >> SELECT_SHIFT)) {
                counter.program(value);
            }
        } else if let Some(counter) = self.counters.get_mut(usize::from(port)) {
            counter.write(value);
        }
    }

    /// Read the addressed counter byte and advance its read sequence.
    pub fn read(&mut self, address: u8) -> u8 {
        self.counters
            .get_mut(usize::from(address & ADDRESS_MASK))
            .map_or(0xff, Counter::read)
    }

    /// Inspect the byte the next read would return without consuming it.
    #[must_use]
    pub fn peek(&self, address: u8) -> u8 {
        self.counters
            .get(usize::from(address & ADDRESS_MASK))
            .map_or(0xff, |c| c.peek())
    }

    /// Inspect live counts even when a read would give a latched byte.
    #[must_use]
    pub fn counters(&self) -> [CounterSnapshot; 3] {
        self.counters.map(|c| CounterSnapshot {
            control: (c.bus.access as u8) << ACCESS_SHIFT
                | (c.mode as u8) << MODE_SHIFT
                | c.base as u8,
            count: c.count,
            reload: c.reload,
            active_reload: c.active_reload,
            output: c.out,
            latch: c.bus.latched.then_some(c.bus.read_latch),
            low_byte: c.bus.write_high.then_some(c.bus.low_byte),
            read_high: c.bus.read_high,
            next_byte: c.peek(),
        })
    }

    /// Set a GATE input. An index outside 0–2 is ignored.
    pub fn set_gate(&mut self, n: usize, level: bool) {
        if let Some(counter) = self.counters.get_mut(n) {
            counter.set_gate(level);
        }
    }

    /// Return the current OUT level, or low for an index outside 0–2.
    #[must_use]
    pub fn output(&self, n: usize) -> bool {
        self.counters.get(n).is_some_and(|counter| counter.out)
    }

    /// Advance one counter. State is updated in bounded time, regardless
    /// of the pulse count. Enumerating the returned edges costs one step
    /// per edge. An index outside 0–2 produces no edges.
    #[must_use]
    pub fn clock(&mut self, n: usize, pulses: u64) -> Edges {
        let mut edges = Edges {
            counter: Counter::RESET,
            elapsed: 0,
            limit: pulses,
        };
        if let Some(counter) = self.counters.get_mut(n) {
            edges.counter = *counter;
            counter.advance(pulses);
        }
        edges
    }

    /// Pulses until OUT next changes if no bus or GATE operation intervenes.
    #[must_use]
    pub fn next_edge(&self, n: usize) -> Option<u64> {
        Edges {
            counter: *self.counters.get(n)?,
            elapsed: 0,
            limit: u64::MAX,
        }
        .next()
        .map(|edge| edge.offset)
    }
}
