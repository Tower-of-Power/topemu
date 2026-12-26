// SPDX-License-Identifier: MPL-2.0
//! # Fujitsu MB86233 floating-point geometry DSP (TGP)
//!
//! ## Used in
//!
//! Sega Model 1 CPU boards have one coprocessor and four geometry processors,
//! two each of 315-5571 and 315-5572. The two 5572 positions have different
//! table connections. Only the coprocessor has a documented execution map.
//! Each instance needs its own bus view and clock input. Single-source \[1].
//!
//! ## Overview
//!
//! One 32-bit instruction can transfer one word or load two and run an ALU
//! operation on the previous operands. The results leave through word writes.
//! One execution cycle per three input clocks (40 MHz on the coprocessor).
//! The board schedules cycles, supplies GPIO0..3 and maps ports, including
//! any external FIFOs. Single-source \[1]\[2]\[3]. No command interpreter.
//!
//! ## Register / port map
//!
//! Hex word addresses and six-bit selectors, single-source \[2]\[3]\[4].
//! All words are little-endian. The interface passes assembled words.
//!
//! ```text
//! Program  0000..ffff  instruction fetch and program-data reads
//! Data     0000..00ff  256 local words
//!          0200..03ff  512 local words
//!          elsewhere   external reads/writes, including handshakes
//! I/O      0000..ffff  external reads/writes
//! RF          0..f     external register file, read/write
//!
//! 00,01  base 0,1       02,03  index 0,1       05,06  step 0,1 (all 16 bits)
//! 08     SP (16)        0a     size (3)        0c,0d  counters 0,1 (8)
//! 0f     discard write  10..12 A, exp, mant    13..15 B, exp, mant
//! 19..1b D, exp, mant   1c..1e P, exp, mant    1f     shift count (8)
//! 20..2f RF             34     repeat arg (8)  3c     mask (16)
//! Separate: PC (16), four saved PCs, mode (16), repeat count (8), status
//! Status: bit 1 D zero, 3 D negative, 30/31 counter 0/1 at one
//! ```
//!
//! The exponent is bits 30..23. The mantissa view sign-extends the
//! concatenation of bit 31 and bits 22..0. Each write preserves the other
//! field. Steps, SP, size and mask have only evidenced writes. \[3]\[4]
//!
//! ## Behaviour and quirks
//!
//! The following ISA contract is single-source (MAME) \[2]–\[6]. Timing
//! and exceptional values include provisional choices as noted below.
//!
//! 1. **Reset.** PC, saved PCs, address and arithmetic registers, shift,
//!    size and mask clear. Mode, repeat count, repeat argument and loop
//!    counters become one. Status is f8000003. Reset cancels in-flight work.
//!    GPIO is externally driven. RAM starts zeroed and survives a reset
//!    in this model. \[2]\[3]
//! 2. **Address generation.** The top two bits of a nine-bit operand
//!    select direct low seven bits (00), base + index + low seven (01),
//!    the latter followed by adding step to index (10), or base + index
//!    followed by adding a signed five-bit delta (11). In 11, bit 5 omits
//!    the base and bit 6 masks the address contribution of the index to
//!    3 + size bits. Index updates always wrap at 16 bits. The second RAM
//!    bank bias adds 0200 to the address and can reach external ports. \[3]\[4]
//! 3. **Transfers.** Major = bits 31..26. For 00/07 the ALU is 25..21,
//!    route 20..18, Y 17..9 and X 8..0. X uses generator 0, Y generator 1.
//!    00 reads X into A and Y into B. 07 moves X to Y. Routes below use
//!    D for data, H for data with bank bias, E for I/O and O for program.
//!    Route 7 of 07 takes selector 14..9 and uses X as shown. \[4]\[5]
//!
//!    ```text
//!    route        0,1   2    3    4    5
//!    00 or 07     D,E   E,D  D,H  H,D  O,D   (2 and 5 only for 07)
//!    07/7 bits 17..15  0    1    2    3    4    5    6
//!    source            reg  reg  H1   D1   E1   O0   reg(X)
//!    destination       D1   E1   reg  reg  reg  reg  reg
//!    ```
//!
//! 4. **ALU.** Hex operation codes, results to D unless indicated.
//!    Integer and conversion results precede the transfer destination.
//!    Floating writes follow it one cycle later (estimated). Both parts
//!    read the original register values. Only ALU operations affecting D
//!    or comparing update sign and zero. Either floating zero sets zero
//!    and clears sign. Negating either zero gives +0. \[3]\[5]
//!
//!    ```text
//!    00 idle     01 D&A     02 D|A      03 D^A        04 complement D
//!    05 D-A flags only      06 D+A      07 D-A        08 P=A*B
//!    09 D+P, P=A*B          0a D-P, P=A*B             0b abs(D)
//!    0c D+P                 0d old P, P=A*B
//!    0e signed to float     0f float to signed         10 D/A
//!    11 negate D            13 B+A      14 B-A
//!    16/17 logical R/L      18/19 arithmetic R/L       1a/1b integer D +/- A
//!    ```
//!
//!    Integer arithmetic wraps at 32 bits. 05..0d and 10..14 use binary32
//!    where defined. Product and sum round independently. Conversion 0f
//!    uses mode bits 2..1 (nearest with ties away, up, down, truncate).
//!    For U-5775 we use gradual underflow, nearest-even arithmetic,
//!    propagated NaNs and IEEE exception diagnostics from \[7]. Invalid
//!    signed conversions yield 80000000 and invalid. Exception diagnostics
//!    are separate from hardware status. No host floating point.
//! 5. **Immediate and control.** Subtype is 19..17. Major 0d subtype 5
//!    loads mode from the low half. Major 0e selects by 25..24 from P low
//!    24 bits, A, B, D. The last three and major 10..1f (register 29..24)
//!    sign-extend 24 bits. Major 0f has ALU 24..20. Subtype 0 clears A/B/D
//!    via bits 2/3/4 before integer writeback. Subtype 2 repeats the next
//!    word using the low byte, or a register's low byte if bit 15 is set.
//!    Zero means 256. Until the last iteration, PC stays at that word. \[5]\[6]
//! 6. **Flow.** Major 2f tests condition 24..20, 3f inverts it. Conditions
//!    00/01/02 mean zero/nonnegative/nonpositive, 0a..0c and 12 sample
//!    GPIO0..3, 10/11 mean counter **different** from one and 16 is true.
//!    Subtypes 0/1 branch, 2/3 call, 5 returns, 6 loads data via X into
//!    selector 14..9. Even branch/call targets are immediate low halves.
//!    Odd forms take the low half from data via X or, with bit 14 set,
//!    from a register. Only branches decrement nonterminal counters, even
//!    when inverted and untaken. Calls push PC+1, dropping the oldest
//!    return. Popping leaves the deepest slot unchanged. \[5]\[6]
//! 7. **Waits.** A refused request costs a cycle. The first accepted
//!    operand, fetched instruction and sampled pins survive a later wait.
//!    Accept all transfers before publishing register/index changes.
//!    Floating writeback then occupies one more cycle without bus traffic.
//!    This extends the read stalls in \[5] to backpressure in either
//!    direction without replaying FIFO effects (U-5771, U-5775).
//!
//! ## Known unknowns
//!
//! - U-5771 covers FIFO timing and queue ownership at the board interface.
//! - U-5774 covers clocks, direction and interconnect of the four geometry DSPs.
//! - U-5775 covers ALU timing, flags, exceptional values and control hazards.
//! - U-5776 covers fixed-point formats, interrupt controls and undocumented
//!   encodings. Unsupported words report PC, mode and instruction before
//!   performing any operand access.
//!
//! ## References
//!
//! MAME contributors, revision `163c0f30944484b8689670514e2d4e06ffbf1f40`.
//!
//! - \[1] Guru, PCB survey and machine configuration, `src/mame/sega/model1.cpp:193-215,1264-1285,1819-1828`
//!   <https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/sega/model1.cpp>
//! - \[2] `src/devices/cpu/mb86233/mb86233.h:26-58,63-67,76-107`
//!   <https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/cpu/mb86233/mb86233.h>
//! - \[3] Olivier Galibert, `src/devices/cpu/mb86233/mb86233.cpp:10-52,60-86,197-554`
//!   <https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/cpu/mb86233/mb86233.cpp>
//! - \[4] Same file, `mb86233.cpp:557-724`. Addressing and register widths.
//! - \[5] Same file, `mb86233.cpp:726-1231`. Instruction effects and sequencing.
//! - \[6] `src/devices/cpu/mb86233/mb86233d.cpp:8-86,97-118,216-254,300-306`
//!   <https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/cpu/mb86233/mb86233d.cpp>
//! - \[7] IEEE 754-1985 §§3–8 and the integer arithmetic contract in
//!   `crates/top-softfloat/src/lib.rs:3-39,60-125`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod alu;
mod decode;
mod registers;

#[cfg(test)]
mod tests;

pub use alu::Writeback;
use decode::{Plan, Sink, Source};
pub use registers::Registers;
use top_state::{MemBlock, StateError, Stateful, pod_struct};

/// Input clocks per call to [`Mb86233::cycle`].
pub const CLOCKS_PER_CYCLE: u8 = 3;

/// Word address in one of the four independent spaces.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Port {
    Program(u16),
    Data(u16),
    Io(u16),
    /// Only selectors 0..=15 appear on the pins.
    Register(u8),
}

impl Port {
    // Pack the two on-chip banks together, preserving the external gap.
    fn local(self) -> Option<usize> {
        match self {
            Self::Data(address @ 0..=0xff) => Some(usize::from(address)),
            Self::Data(address @ 0x200..=0x3ff) => Some(usize::from(address - 0x100)),
            _ => None,
        }
    }
}

/// Board connections. Each call offers exactly one transfer. Return `None`
/// or `false` on a wait, without consuming input or publishing output.
/// An accepted FIFO pop/push must take effect exactly once. The board saves
/// queue contents and any peripheral state alongside this chip.
pub trait Bus {
    fn read(&mut self, port: Port) -> Option<u32>;
    fn write(&mut self, port: Port, value: u32) -> bool;
    /// Side-effect-free view. Unavailable or write-only ports yield `None`.
    fn peek(&self, port: Port) -> Option<u32>;
}

/// One unaccepted bus request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Request {
    Read(Port),
    Write(Port, u32),
}

/// Outcome of one execution cycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cycle {
    Retired,
    /// Transfers completed. The next cycle publishes the floating result.
    WritebackPending,
    Wait(Request),
    /// Execution stops on this word until reset or restore.
    Unsupported {
        pc: u16,
        mode: u16,
        word: u32,
    },
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Issued {
    word: u32,
    pins: [bool; 4],
    // Retain a completed read across a wait on the second port.
    first: Option<u32>,
}

pod_struct!(Issued {
    1 => word: u32,
    2 => pins: [bool; 4],
    3 => first: Option<u32>,
});

/// Complete chip snapshot, including the 3 KiB of local data RAM.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    regs: Registers,
    ram: [u32; 768],
    pins: [bool; 4],
    issued: Option<Issued>,
    pending: Option<Writeback>,
}

pod_struct!(State {
    1 => regs: Registers,
    2 => ram: [u32; 768],
    3 => pins: [bool; 4],
    4 => issued: Option<Issued>,
    5 => pending: Option<Writeback>,
});

impl State {
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            regs: Registers::RESET,
            ram: [0; 768],
            pins: [false; 4],
            issued: None,
            pending: None,
        }
    }

    /// Check a snapshot embedded in a board before installing it.
    #[must_use]
    pub fn valid(&self) -> bool {
        if !self.regs.valid() {
            return false;
        }
        let Some(issued) = self.issued else {
            return self
                .pending
                .is_none_or(|result| self.regs.mode & 1 != 0 && result.valid());
        };
        if self.pending.is_some() {
            return false;
        }
        let Some(plan) = Plan::decode(&self.regs, issued.word, issued.pins) else {
            // Unsupported words stop before reading an operand.
            return issued.first.is_none();
        };
        match issued.first {
            None => matches!(plan.source, Source::Port(port) if port.local().is_none()),
            Some(first) => {
                let possible = match plan.source {
                    Source::Value(value) => value == first,
                    Source::Port(port) => port.local().is_none_or(|i| self.ram[i] == first),
                };
                possible
                    && matches!(plan.sink, Sink::Pair(port) | Sink::Port(port) if port.local().is_none())
            }
        }
    }
}

/// One independent DSP. No board storage, ROM or queue is shared implicitly.
pub struct Mb86233 {
    state: State,
}

impl Default for Mb86233 {
    fn default() -> Self {
        Self::new()
    }
}

impl Mb86233 {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: State::power_on(),
        }
    }

    /// Reset execution, retaining input levels and local RAM.
    pub fn reset(&mut self) {
        self.state.regs = Registers::RESET;
        self.state.issued = None;
        self.state.pending = None;
    }

    /// Drive GPIO0 through GPIO3, sampled when the instruction fetch succeeds.
    pub fn set_gpio(&mut self, pins: [bool; 4]) {
        self.state.pins = pins;
    }

    #[must_use]
    pub const fn gpio(&self) -> [bool; 4] {
        self.state.pins
    }

    #[must_use]
    pub const fn registers(&self) -> &Registers {
        &self.state.regs
    }

    /// Remaining execution cycles after all operands have transferred.
    /// A bus wait has no known duration and contributes no fixed debt.
    #[must_use]
    pub const fn cycle_debt(&self) -> u8 {
        self.state.pending.is_some() as u8
    }

    /// Result due on the next cycle, without advancing execution.
    #[must_use]
    pub const fn pending_writeback(&self) -> Option<Writeback> {
        self.state.pending
    }

    /// Fetched word held on a wait or unsupported encoding.
    #[must_use]
    pub fn held_word(&self) -> Option<u32> {
        self.state.issued.map(|issued| issued.word)
    }

    /// Inspect any word space without advancing a port or executing a cycle.
    #[must_use]
    pub fn peek(&self, bus: &impl Bus, port: Port) -> Option<u32> {
        match port {
            Port::Register(16..) => None,
            _ => port
                .local()
                .map_or_else(|| bus.peek(port), |i| Some(self.state.ram[i])),
        }
    }

    fn read(&self, bus: &mut impl Bus, port: Port) -> Result<u32, Request> {
        match port.local() {
            Some(i) => Ok(self.state.ram[i]),
            None => bus.read(port).ok_or(Request::Read(port)),
        }
    }

    /// Run one execution cycle. No access is made on a floating writeback
    /// cycle. A wait retries only the refused request on the next call.
    pub fn cycle(&mut self, bus: &mut impl Bus) -> Cycle {
        if let Some(result) = self.state.pending.take() {
            result.apply(&mut self.state.regs);
            self.state.regs.advance();
            return Cycle::Retired;
        }
        let pc = self.state.regs.pc;
        let mut issued = if let Some(issued) = self.state.issued {
            issued
        } else {
            let fetch = Port::Program(pc);
            let Some(word) = bus.read(fetch) else {
                return Cycle::Wait(Request::Read(fetch));
            };
            Issued {
                word,
                pins: self.state.pins,
                first: None,
            }
        };
        let Some(mut plan) = Plan::decode(&self.state.regs, issued.word, issued.pins) else {
            self.state.issued = Some(issued);
            return Cycle::Unsupported {
                pc,
                mode: self.state.regs.mode,
                word: issued.word,
            };
        };
        if let Err(request) = self.transfer(bus, &mut issued, &mut plan) {
            self.state.issued = Some(issued);
            return Cycle::Wait(request);
        }
        self.state.issued = None;
        self.state.regs = plan.next;
        self.state.pending = plan.late;
        if plan.late.is_some() {
            Cycle::WritebackPending
        } else {
            Cycle::Retired
        }
    }

    fn transfer(
        &mut self,
        bus: &mut impl Bus,
        issued: &mut Issued,
        plan: &mut Plan,
    ) -> Result<(), Request> {
        let value = match (issued.first, plan.source) {
            (Some(value), _) | (_, Source::Value(value)) => value,
            (None, Source::Port(port)) => self.read(bus, port)?,
        };
        issued.first = Some(value);
        let regs = &mut plan.next;
        match plan.sink {
            Sink::Pair(port) => {
                regs.a = value;
                regs.b = self.read(bus, port)?;
            }
            Sink::Port(port) => match port.local() {
                Some(i) => self.state.ram[i] = value,
                None if !bus.write(port, value) => return Err(Request::Write(port, value)),
                None => {}
            },
            Sink::Register(selector) => regs.write(selector, value),
            Sink::Target => regs.pc = low_half(value),
            Sink::Repeat => regs.repeat = value.to_le_bytes()[0],
            Sink::None => {}
        }
        Ok(())
    }
}

fn low_half(word: u32) -> u16 {
    let [lo, hi, ..] = word.to_le_bytes();
    u16::from_le_bytes([lo, hi])
}

impl Stateful for Mb86233 {
    type Scalars = State;
    type Config = ();
    const CHUNK: [u8; 4] = *b"MB86";
    const VERSION: u16 = 1;

    fn config(&self) -> &Self::Config {
        &()
    }
    fn save_scalars(&self, out: &mut State) {
        *out = self.state;
    }
    fn load_scalars(&mut self, source: &State) {
        self.state = *source;
    }

    fn validate(state: &State, (): &()) -> Result<(), StateError> {
        if state.valid() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}
