// SPDX-License-Identifier: MPL-2.0
//! # AT&T WE DSP16A
//!
//! ## Overview and use
//!
//! One step advances a machine cycle (two CKI periods). The DL-1425 uses a
//! 60 MHz input. The board supplies 4 K × 16 internal program words and the
//! external bus (1000–FFFF, or all addresses with EXM). Data RAM is a
//! separate 2 K × 16 array. Instructions can issue RAM, program data,
//! multiply and ALU work together. No program image is attached to state.
//! Unless marked otherwise, the ISA and pin behaviour below are official
//! \[1,2]. Machine-cycle phasing between pins is single-source \[3,4].
//!
//! ## Register map
//!
//! Hex codes R in bits 9:4. Read narrow signed registers sign-extended.
//!
//! ```text
//! 00..03  r0..r3     16-bit RAM pointers (11 pins)
//! 04..07  j k rb re  strides, circular start and end
//! 08..0B  pt pr pi i program table pointer, return, IRQ return, signed stride (12)
//! 10..12  x y yl     signed multiplier input, upper and lower halves of Y
//! 13..14  auc psw    arithmetic control (7), flags and accumulator extension
//! 15..17  c0 c1 c2   signed 8-bit counters
//! 18..1B  sioc srta sdx tdms   serial mode, addressing, data, time slots
//! 1C..1E  pioc pdx0 pdx1       parallel control, shared data with PSEL=0/1
//! ```
//!
//! AUC 6:4 inhibit clearing the low half on loading Y, A1, A0 high.
//! 3:2 bypass signed 32-bit saturation for A1,A0 on the data bus. 1:0 align
//! P unchanged, arithmetic right two, left two, reserved. PSW 15:12 are
//! minus (bit 35), zero (all 36 bits), signed overflow beyond 36 bits and
//! failure of bits 35:31 to agree. Each group 9:5 and 4:0 holds an overflow
//! bit and four guards for A1 and A0. PSW writes restore guards too.
//!
//! ## Instruction map
//!
//! Hex major = bits 15:11. D=10, S=9 select accumulator indices, T=1−D.
//! F=8:5. Bit 4 selects high (1) or low (0) transfer or PT stride I (1)
//! versus one (0). Y denotes RAM, Z read then write. Times are cycles.
//!
//! ```text
//! 00/01  jump within page      2       10/11  call within page           2
//! 02/03  short literal         1       12/13  ifc / if condition F2      1
//! 04/1C  Y <- A1/A0            2       14/15  Y <- Yreg / Z swap Yreg    2
//! 05     Z swap AT             2       16/17  X / Yreg <- Y              1
//! 06/07  read Y / AT <- Y      1       18     indirect control           2
//! 08     AT high <- R          2       19/1B  Yreg <- A0/A1, X <- PT     2/1
//! 09/0B  R <- A0/A1 high       2       1A     branch qualifier / icall   1/3
//! 0A     R <- following word   2       1D     Z swap Yreg high, X <- PT  2
//! 0C/0D  Y <- R / Z swap R     2       1E     reserved
//! 0E     do / redo             1/2     1F     Yreg high <- Y, X <- PT    2/1
//! 0F     R <- Y                2
//! ```
//!
//! 04–07, 14–17, 19, 1B–1D and 1F include F1. F1 codes in order:
//! P, S+P, hold, S−P (these four also launch a multiply), then repeat
//! without multiply, S OR Y, S XOR Y, test S AND Y, compare S−Y, Y, S+Y,
//! S AND Y, S−Y. Hold leaves flags alone. Tests set only flags.
//! F2 codes 0..7 shift S right/left by 1,4,8,16 (right is arithmetic,
//! left sign-extends bit 31). Then P, increment high and clear low,
//! reserved, round high, Y, increment, copy, negate. Results go to D.
//!
//! Conditions 4:0 in pairs, even true and odd inverse: minus, zero,
//! 36-bit overflow, 32-bit overflow, heads, C0 ≥ 0, C1 ≥ 0, always,
//! positive. Counter tests postincrement. IFC increments C1 before
//! testing and on success copies C1 to C2. 1A bit 10 selects ICALL,
//! otherwise qualify the next branch. 18 bits 10:8 select return,
//! interrupt return, jump PT, call PT. Direct branches take bits 11:0.
//!
//! ## Behaviour and quirks
//!
//! 1. **Parallel issue.** Multiply signed X by signed Y high. Accumulate
//!    the previous product, then transfer new operands. Keep 36 bits until
//!    bus extraction. Follow \[1] §§3.4.2, 3.7 over \[3,5] for loading only
//!    Y high from an accumulator, AUC low-half clearing and sign extension
//!    of short J/K. Short bits 11:9 select J,K,RB,RE,R0..R3.
//! 2. **Addresses.** PC and PT additions wrap within a 4 K page. RAM
//!    bits 3:2 choose the pointer, bits 1:0 apply 0,+1,−1,J after access.
//!    Z adds a second step +1,0,+2,K after writing the old operand. Only
//!    the +1 mode wraps nonzero RE to RB. Writes occupy cycle two.
//! 3. **Fetch.** Reset and branches refill the instruction latch. DO caches
//!    the next 1..15 words (10:7), repeating the block 2..127 times (6:0).
//!    Zero length replays the retained block. First pass uses ROM timings
//!    with a two-cycle tail. Cached PT loads without stores overlap the
//!    preceding cycle, except the final instruction resumes ROM timing.
//! 4. **Interrupts.** PIOC 9:5 enable serial full/empty, passive input/output
//!    and INT, effective after one more instruction. Status in 4:0, bit 4
//!    duplicated in 15. Branches and cache execution defer service. PI
//!    shadows PC until vector 1 (hardware) or 2 (ICALL). IRETURN resumes
//!    via PI and clears INT status. Shadow active input across the handler.
//!    Restore it after the last strobe edge of IRETURN (the edge order
//!    within that cycle is provisional, U-5662).
//! 5. **Parallel pins.** PIOC 12:11 drive output/input strobes for 1..4
//!    cycles (14:13). PDX reads return the previous latch. Sample on
//!    strobe release. Passive transfers raise status until PDX access.
//!    Bit 10 makes the high byte input only. PSEL follows the last access.
//! 6. **Serial pins.** SIOC 9 chooses ICK/OCK for load timing, 8:7 divide
//!    CKI by 4,12,16,20, 6 selects MSB first, 5:2 drive OLD,ILD,OCK,ICK,
//!    1:0 shorten output/input to eight bits. Falling load sampled on a
//!    rising clock starts a word. Launch DO then, sample DI from the next
//!    edge. SDX feeds separate buffers. Reads clear IBF, writes clear OBE.
//!    TDMS 9 selects 128/256-clock sync, 8 enables multiprocessor mode,
//!    7:0 select transmit slots. SRTA holds receive/transmit masks.
//! 7. **Reset.** Resume at zero with RB, RE, SIOC and TDMS cleared,
//!    PIOC = 8. SRTA, arithmetic flags and AUC survive (official \[1],
//!    table 7-6 RSTB and §5.6, \[2] table 15). Preserve RAM, PT, PR, I,
//!    R0–R3, J, K and the arithmetic datapath across warm reset following
//!    \[3] (single-source, U-5662). Use zero for unspecified cold data.
//!
//! ## Fast path
//!
//! [`Dsp16::cycle`] counts the port clocks in which nothing but a divider or
//! a strobe counter moves, and applies them together at the next event, at
//! an access to a port register and in a saved state. Class: proved. The
//! guard and the reasons are in `io.rs`, and the tests compare every cycle
//! with the model, [`Dsp16::cycle_by_clock`].
//!
//! ## Known unknowns
//!
//! U-5662 tracks tie rounding, overflow latches, HEADS sequence, pin phase
//! and unsupported multiprocessor wiring. Invalid encodings and unsupported
//! modes are reported to the board. No substitute command processor runs.
//!
//! ## References
//!
//! - \[1] AT&T, *WE DSP16 Digital Signal Processor Information Manual*,
//!   January 1989, §§2.4–2.8, 3.2–3.8, instruction summary pp. 3-19 ff.,
//!   §§4.2.3–4.2.7, 5.1–5.6, 6.1–6.4, table 7-6 and appendices A,C,D.
//! - \[2] AT&T, *WE DSP16A Digital Signal Processor*, 1988 advance data
//!   sheet, tables 1–13 and instruction formats pp. 14–19. Scans of \[1,2]:
//!   <https://github.com/jotego/jtdsp16/tree/71fa564ae143527001868b6fb6fb3e41df6a1eb1/doc>.
//! - \[3–5] MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/devices/cpu/dsp16/, single-source comparison:
//!   \[3] dsp16.cpp:29–74,305–355,639–754,994–1125,1351–1403,1481–1589,
//!   1806–1857,1880–1950,1988–2050,2089–2117.
//!   \[4] dsp16.h:209–251. \[5] dsp16core.ipp:104–180,193–228.
//! - \[6] Same revision, src/devices/sound/qsound.cpp:24–54,196–213
//!   (device use and clock, single-source).

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod arithmetic;
mod io;
mod pipeline;

#[cfg(test)]
mod tests;

use arithmetic::{Arithmetic, signed};
use io::Ports;
use pipeline::Pipeline;
use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, pod_struct};

/// Internal ROM in DSP word order. The board owns the image and EXM pin.
pub type Program = [u16; 4096];

/// Input levels sampled by the DSP. Passive load pins are active low.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SerialInput {
    pub data: bool,
    /// External rising ICK and OCK strobes for this cycle, respectively.
    pub rising: [bool; 2],
    /// External ILD and OLD assertions, respectively.
    pub load: [bool; 2],
}

/// Pins at the board boundary. Positive logic for requests and enables.
/// Strobe callbacks occur on release. The board owns all external latches.
pub trait Bus {
    fn external_read(&mut self, address: u16) -> u16;

    fn exm(&self) -> bool {
        false
    }
    fn interrupt(&self) -> bool {
        false
    }
    fn parallel_read(&mut self, _psel: bool) -> u16 {
        0xffff
    }
    fn parallel_write(&mut self, _psel: bool, _data: u16, _drive_mask: u16) {}
    fn serial_input(&self) -> SerialInput {
        SerialInput::default()
    }

    /// Data just before the edge. None denotes OSE high.
    fn serial_rising(&mut self, _old_high: bool, _data: Option<bool>, _psel: bool) {}
}

/// Execution stops on a non-executable encoding or unsupported pin mode.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fault {
    Encoding(u16),
    Cache(u16),
    Multiprocessor,
}

/// Architectural registers and in-flight work. The memory block is separate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    pc: u16,
    pt: u16,
    pr: u16,
    pi: u16,
    stride: u16,
    pointers: [u16; 8],
    arithmetic: Arithmetic,
    ports: Ports,
    pipe: Pipeline,
    servicing: bool,
    interrupt_mask: u16,
    predicate: Option<bool>,
}

pod_struct!(State {
    1 => pc: u16,
    2 => pt: u16,
    3 => pr: u16,
    4 => pi: u16,
    5 => stride: u16,
    6 => pointers: [u16; 8],
    7 => arithmetic: Arithmetic,
    8 => ports: Ports,
    9 => pipe: Pipeline,
    10 => servicing: bool,
    11 => interrupt_mask: u16 => 0..32,
    12 => predicate: Option<bool>,
});

fn extend(value: u16, bits: u32) -> u16 {
    let shift = 16 - bits;
    u16::from_ne_bytes((signed(value << shift) >> shift).to_ne_bytes())
}

impl State {
    #[must_use]
    pub fn power_on() -> Self {
        Self {
            pc: 0,
            pt: 0,
            pr: 0,
            pi: 0,
            stride: 0,
            pointers: [0; 8],
            arithmetic: Arithmetic::default(),
            ports: Ports::default(),
            pipe: Pipeline::empty(),
            servicing: false,
            interrupt_mask: 0,
            predicate: None,
        }
    }
    fn valid(&self) -> bool {
        self.stride == extend(self.stride, 12)
            && (self.servicing || self.pc == self.pi)
            && self.interrupt_mask < 32
            && self.ports.valid(self.servicing)
            && self.arithmetic.valid()
            && self.pipe.valid()
    }

    fn set_pc(&mut self, pc: u16) {
        self.pc = pc;
        if !self.servicing {
            self.pi = pc;
        }
    }

    fn register(&mut self, reg: u16) -> u16 {
        match reg {
            0..=7 => self.pointers[usize::from(reg)],
            8 => self.pt,
            9 => self.pr,
            10 => self.pi,
            11 => self.stride,
            16..=23 => self.arithmetic.read(reg),
            _ => self.ports.read(reg),
        }
    }

    fn assign(&mut self, reg: u16, value: u16) -> Result<(), Fault> {
        match reg {
            0..=7 => self.pointers[usize::from(reg)] = value,
            8 => self.pt = value,
            9 => self.pr = value,
            10 if self.servicing => self.pi = value,
            10 => self.arithmetic.reset_sequence(),
            11 => self.stride = extend(value, 12),
            16..=23 => self.arithmetic.write(reg, value),
            _ => self.ports.write(reg, value)?,
        }
        Ok(())
    }

    /// Return the address on the bus before applying this half of Y or Z.
    fn address(&mut self, op: u16, second: bool) -> usize {
        let index = usize::from((op >> 2) & 3);
        let old = self.pointers[index];
        let mode = op & 3;
        let delta = match (second, mode) {
            (false, 0) | (true, 1) => 0,
            (false, 1) | (true, 0) => 1,
            (false, 2) => u16::MAX,
            (true, 2) => 2,
            _ => self.pointers[4 + usize::from(second)],
        };
        self.pointers[index] = if mode == u16::from(!second) && old != 0 && old == self.pointers[7]
        {
            self.pointers[6]
        } else {
            old.wrapping_add(delta)
        };
        usize::from(old & 0x7ff)
    }
}

/// Port clocks that only count ([`io`]), and how many of them still come.
#[derive(Clone, Copy, Debug, Default)]
struct Countdown {
    length: u8,
    left: u8,
}

/// A DSP16A with board-assigned RAM identity.
pub struct Dsp16 {
    /// The ports in it are behind by the passed part of the countdown.
    state: State,
    ram: MemBlock,
    countdown: Countdown,
}

impl Dsp16 {
    #[must_use]
    pub fn new(id: MemId) -> Self {
        Self {
            state: State::power_on(),
            ram: MemBlock::new(id, MemClass::Volatile, 4096),
            countdown: Countdown::default(),
        }
    }

    /// Warm reset preserves RAM and registers without a reset input.
    pub fn reset(&mut self) {
        self.state = State {
            pointers: {
                let mut pointers = self.state.pointers;
                pointers[6..].fill(0);
                pointers
            },
            pt: self.state.pt,
            pr: self.state.pr,
            stride: self.state.stride,
            arithmetic: self.state.arithmetic,
            ports: self.state.ports.reset(),
            ..State::power_on()
        };
        self.countdown = Countdown::default();
    }

    /// Bring the ports up to date. The next clock is the model again.
    fn settle(&mut self) {
        let Countdown { length, left } = core::mem::take(&mut self.countdown);
        self.state.ports.pass(length - left);
    }

    fn clock_ports(&mut self, bus: &mut impl Bus) {
        if self.countdown.left != 0 && bus.serial_input().rising == [false; 2] {
            self.countdown.left -= 1;
            return;
        }
        self.settle();
        self.state.ports.clock(bus);
        let length = self.state.ports.quiet();
        self.countdown = Countdown {
            length,
            left: length,
        };
    }

    fn register(&mut self, reg: u16) -> u16 {
        if reg >= 24 {
            self.settle();
        }
        self.state.register(reg)
    }

    fn assign(&mut self, reg: u16, value: u16) -> Result<(), Fault> {
        if reg >= 24 {
            self.settle();
        }
        self.state.assign(reg, value)
    }

    #[must_use]
    pub const fn pc(&self) -> u16 {
        self.state.pc
    }

    #[must_use]
    pub const fn interrupt_acknowledged(&self) -> bool {
        self.state.servicing
    }

    /// Sign-extended 36-bit accumulators, in A0, A1 order.
    #[must_use]
    pub const fn accumulators(&self) -> [i64; 2] {
        self.state.arithmetic.acc
    }

    /// Non-destructive RAM inspection, using the same address pins as execution.
    #[must_use]
    pub fn data(&self, address: u16) -> u16 {
        self.word(usize::from(address & 0x7ff))
    }

    fn word(&self, index: usize) -> u16 {
        let bytes = self.ram.bytes();
        u16::from_be_bytes([bytes[2 * index], bytes[2 * index + 1]])
    }

    fn load(&mut self, op: u16) -> u16 {
        let index = self.state.address(op, false);
        self.word(index)
    }

    fn store(&mut self, op: u16, second: bool, value: u16) {
        let index = self.state.address(op, second);
        let written = self.ram.set16w(index, value);
        debug_assert!(written);
    }

    /// Passive PIDS release from the host.
    pub fn parallel_input(&mut self, word: u16) {
        self.state.ports.input(word);
    }

    /// Passive PODS release. Returns the data and driven bit mask.
    pub fn parallel_output(&mut self) -> Option<(u16, u16)> {
        self.state.ports.output()
    }
}

impl Stateful for Dsp16 {
    type Scalars = State;
    type Config = ();
    const CHUNK: [u8; 4] = *b"DS16";
    const VERSION: u16 = 1;

    fn config(&self) -> &() {
        &()
    }
    fn save_scalars(&self, out: &mut State) {
        *out = self.state;
        out.ports.pass(self.countdown.length - self.countdown.left);
    }
    fn load_scalars(&mut self, state: &State) {
        self.state = *state;
        self.countdown = Countdown::default();
    }

    fn validate(state: &State, (): &()) -> Result<(), StateError> {
        if state.valid() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut visit: F) {
        visit(&self.ram);
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut visit: F) {
        visit(&mut self.ram);
    }
}
