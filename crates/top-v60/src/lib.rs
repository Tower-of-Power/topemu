// SPDX-License-Identifier: MPL-2.0
//! NEC V60 (`µPD70615`, `µPD70616`) and V70 (`µPD70632`).
//!
//! # Used in
//!
//! Sega Model 1 (70615, 32 MHz / 2), System 32 (70616, 32.2159 MHz / 2)
//! and Multi 32 (70632, 40 MHz / 2). The board supplies clocks and any
//! further decoding of address pins. Single-source \[1]\[2].
//!
//! # Overview
//!
//! Native little-endian, byte-addressed, variable-length CISC. Each call to
//! [`V60::step`] offers at most one external transfer. These are observable
//! bus boundaries, **not** an estimate of core clocks or a prefetch model.
//! The evidence below is single-source unless labelled otherwise. The
//! package information is the NEC guide as reported by \[3].
//!
//! # Register / port map
//!
//! ```text
//! r0..31    32 bits each, r26 fill/stop, r27/r28 string work, r29 AP,
//!           r30 FP, r31 SP. Byte and half writes preserve upper bits.
//! PC        32 bits, reset FFFF FFF0 on all three parts
//! PSW       reset 1000 0000, low bits 0 Z, 1 S, 2 OV, 3 CY
//!           16 TE, 17 AE, 18 IE, 25:24 EL, 27 TP, 28 IS, 29 EM, 31 ASA
//! PR 0..4   interrupt SP and level 0..3 SP backing registers
//! PR 5..9   SBR, TR, SYCW, TKCW, PIR (6000 or 7000)
//! PR 15     PSW2. PR 16..28 translation and trace registers
//! Memory    16 data/24 address pins (V60), 32/32 (V70)
//! I/O       separate 16/24 space on both in the reference
//! ACK       external source byte on lane zero
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Pins and reset** \[3]. Only the external address wraps at the pin
//!    width. Reset selects ISP and clears SBR. SYCW, TKCW and PSW2 start
//!    at 70, E000 and F002 hex. Use zero for unspecified startup storage.
//!    The 70615 lacks the other parts' simulation and redundancy modes.
//!    This core models native physical execution. The bus contract \[1]\[2]
//!    groups adjacent requested bytes up to each aligned bus boundary,
//!    low address first. Only enabled lanes carry data. Wait accepts none.
//!    Instruction fields are fetched on demand. A saved transfer carries the
//!    original address, accepted byte count and partially assembled data.
//! 2. **Operands** \[4]\[5]. For a two-address opcode, bit 7 of the next
//!    byte selects two descriptors with independent M bits 6 and 5.
//!    Otherwise bits 4:0 name a register (bit 5 selects destination) and
//!    bit 6 selects M for the other operand. Unary opcodes take M from
//!    bit 0. Extended instructions use bits 4:0 for a suboperation and
//!    always have two descriptors. Resolve source before destination.
//!    With M clear the high three descriptor bits select signed byte,
//!    half or word displacement (0..2), register deferred (3), a pointer
//!    at base plus displacement (4..6), or an escape (7). E0..EF encode
//!    small literals, F0..F2 PC displacements, F3 absolute, F4 immediate,
//!    F8..FB deferred PC or absolute and FC..FE double PC displacement.
//!    M set selects double displacement (0..2), register (3), postincrement
//!    (4), predecrement (5), or index plus an M-clear base (6). Double
//!    displacement dereferences after adding the first displacement.
//!    Scale the index by operand size **after** any pointer read. Auto
//!    updates occur once per operand, including read-modify-write.
//! 3. **Data path** \[4]\[6]. The second operand is the accumulator. Size
//!    codes 0/1/2 mean 8/16/32 bits. MOV, extensions, exchange, address
//!    generation, IN and OUT leave flags alone. Truncation checks signed
//!    fit. Arithmetic reports unsigned carry or borrow, signed overflow,
//!    result sign and zero. Logic preserves carry and clears overflow.
//!    Positive signed byte counts shift or rotate left, negative right.
//!    Bit operations report the previous bit in CY and its complement in
//!    Z. Doublewords use the low register first. UPDPSW merges selected
//!    bits in the low 24 (word) or 16 (half) bits. LDPR takes the first
//!    effective address or register contents, STPR reads by register ID.
//!    Both access PSW2 at ID 15. IDs 10–14 are reserved. Integer DIV and
//!    REM with a zero divisor stop before writeback pending evidence for
//!    the fault frame (U-5724). Vector 21 here belongs to BRKV (C9) \[7].
//! 4. **Control** \[6]\[7]. Relative targets use the opcode PC. Conditions
//!    in even/odd pairs test OV, CY, Z, CY|Z, S, true, S xor OV, and
//!    (S xor OV)|Z, then their inverses. DB decrements before testing.
//!    BSR and JSR push the next PC. CALL saves AP below the original SP,
//!    then the return PC. RET restores both and skips the argument area.
//!    PREPARE saves FP and reserves locals. DISPOSE discards them. Stack
//!    masks use bit 31 for PSW, restored only in its low half.
//! 5. **Exceptions** \[3]\[7]. Sample latched NMI (vector 2) before level
//!    INT at instruction boundaries. INT needs IE and an acknowledge,
//!    vector 40 hex plus the response. Enter level zero, set IS and ASA,
//!    clear IE/TE/AE/TP/EM, exchange stack banks and push old PSW then PC.
//!    Fetch the handler at the SBR page plus four times the vector. TRAP
//!    tests the upper nibble and uses vector 30 hex plus the lower nibble,
//!    pushing a code/size word before PSW without forcing IS. RETIU and
//!    RETIS pop PC then PSW and discard extra bytes before switching stacks.
//! 6. **Strings and fields** \[4]\[5]\[8]. A length after an operand is a
//!    literal or, with bit 7 set, a register selected by the low five bits.
//!    Move at most the shorter length, from high indices for descending
//!    moves. Fill uses r26. Bit-field displacement or index counts bits, low bit
//!    first. The pointer displacement still counts bytes.
//!    Opcodes 58/5A implement compare (00/02), move (08–0C), search
//!    (18/19, stop on equal) and skip (1A/1B, stop on unequal).
//!    Fill-compare remains unsupported.
//!    **Character scans** (single-source \[8], U-5724). Resolve the
//!    comparison value once. Forward scans cover indices 0 through
//!    length minus one. Descending byte scans include index length,
//!    while descending halfword scans begin at length minus one.
//!    The descending index is signed and stops before a negative read.
//!    Return the final index in r27 and its address in r28, even if the
//!    scan ran past the end. Only Z changes. It tests r27 against the
//!    supplied length for equality in both directions. Thus a descending
//!    byte scan sets Z on an immediate hit and clears it on exhaustion.
//!    This asymmetry follows the reference execution, pending pin tests.
//! 7. **Floating point** \[9]. 5C operates on binary32, 5F converts to and
//!    from signed words. Compare orders destination against source. Use
//!    5C subcodes 00 for compare, 08–0A for move/negate/absolute and
//!    18–1B for add/subtract/multiply/divide. Scale (10) is unsupported
//!    pending evidence for large exponents and exceptional results. Use
//!    integer IEEE arithmetic via `top-softfloat`. TKCW bits 2:0 select
//!    nearest (ties away), floor, ceiling, otherwise truncation for CVT.SW.
//!    Exceptional results and timing remain open. Unsupported instructions
//!    stop with [`Step::Unsupported`] and retain their PC.
//! 8. **Decimal** (single-source \[4]\[10]). Opcode 59 uses two descriptors
//!    followed by one pattern field encoded like a string length. Subcodes
//!    00/01/02 add, subtract or reverse-subtract two packed decimal bytes
//!    with pattern zero. CY enters at the units digit and leaves as carry
//!    or borrow from the tens digit. Write the low two digits to operand
//!    two. A nonzero result or outgoing CY clears Z. Otherwise Z holds
//!    its previous value, so a chain can accumulate a zero test. S and OV
//!    are unchanged. CVTD.PZ (10) puts tens in the low byte and units in
//!    the high byte, each with the specified zone in its upper nibble.
//!    CVTD.ZP (18) packs that pair. Conversions clear Z only for nonzero
//!    digits and preserve CY. Stop before writeback on invalid digits,
//!    mismatched zones and unsupported patterns pending U-5725.
//!
//! # Known unknowns
//!
//! - U-5721 and U-5761 — board waits and interrupt sampling relative to clocks.
//! - U-5724 — native bus phasing, package differences and ISA edge cases.
//! - U-5725 — decimal patterns and data exceptions.
//!
//! # References
//!
//! 1. `TopEmu` at `5d041a182`, `docs/research/system32/README.md:42-76`
//!    and `docs/research/system32/plan.md:72-83`.
//! 2. Same revision, `docs/research/model1/README.md:78-122` and
//!    `docs/research/model1/plan.md:60-68`.
//!
//! References 3–10 are one lineage, the MAME project, Farfetch'd and R. Belmont,
//! [pinned V60 sources](https://github.com/mamedev/mame/tree/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/cpu/v60).
//!
//! 3. `v60.cpp:12-112,137-190,219-259,271-347,542-630`, including NEC's
//!    Semiconductor Selection Guide (October 1995).
//! 4. `v60d.cpp:178-454,474-552,619-842,844-1154,1206-1464`.
//! 5. `am2.hxx:28-167,203-235,447-526,741-808,861-901`.
//! 6. `op12.hxx:269-409,446-747,790-1221,1222-1665,1710-2332`.
//! 7. `op3.hxx:3-349,397-573`, `op4.hxx:7-354`, `op5.hxx:7-87`,
//!    `op6.hxx:7-254`.
//! 8. `op7a.hxx:9-14,31-159,162-227,296-547,568-612,660-699,1104-1167`
//!    and `v60d.cpp:802-805,816-819,870-873,942-945`.
//! 9. `op2.hxx:19-262,275-359`.
//! 10. `v60d.cpp:531-551,880-914` and
//!     `op7a.hxx:110-135,805-965,992-1026,1202-1207`.

#![no_std]
#![forbid(unsafe_code)]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "instruction fields and signed operands reinterpret or select low hardware bits"
)]

mod alu;
mod bus;
mod control;
mod decimal;
mod decode;
mod direct;
mod execute;
mod state;
mod string;
#[cfg(test)]
mod tests;

pub use bus::{Bus, Cycle, Kind, Reply};
pub use direct::{Direct, Turn};
use state::{Flight, Phase};
pub use state::{Registers, State};
use top_state::pod_enum;

const SP: usize = 31;
const FP: usize = 30;
const AP: usize = 29;
const IE: u32 = 1 << 18;
const IS: u32 = 1 << 28;
const Z: u32 = 1;
const S: u32 = 2;
const OV: u32 = 4;
const CY: u32 = 8;

/// Part fitted to the board. The part is also part of snapshot identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Variant {
    Upd70615,
    Upd70616,
    Upd70632,
}

pod_enum!(Variant: u8 { Upd70615 = 0, Upd70616 = 1, Upd70632 = 2 });

impl Variant {
    /// Widths in bits of the external memory data and address buses.
    #[must_use]
    pub const fn memory_bus(self) -> (u8, u8) {
        match self {
            Self::Upd70615 | Self::Upd70616 => (16, 24),
            Self::Upd70632 => (32, 32),
        }
    }

    /// The program-visible processor ID, with reserved bits zero.
    #[must_use]
    pub const fn pir(self) -> u32 {
        match self {
            Self::Upd70615 | Self::Upd70616 => 0x6000,
            Self::Upd70632 => 0x7000,
        }
    }

    /// Silicon capability. Only native execution is implemented.
    #[must_use]
    pub const fn has_simulation_mode(self) -> bool {
        !matches!(self, Self::Upd70615)
    }
}

/// Outcome at the end of one bus attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step {
    Progress,
    Wait,
    Retired,
    Exception {
        vector: u16,
    },
    Halted,
    /// Execution cannot continue until reset. PC still identifies the instruction.
    Unsupported {
        opcode: u8,
        format: u8,
    },
}

/// The board retains ownership of external devices and the time base.
pub struct V60 {
    variant: Variant,
    state: State,
    /// A hint for the board, never saved.
    turns: direct::Turns,
}

impl V60 {
    #[must_use]
    pub fn new(variant: Variant) -> Self {
        Self {
            variant,
            state: State::reset(variant),
            turns: direct::Turns::default(),
        }
    }

    /// Discard in-flight CPU work. Already accepted external writes stand.
    /// The board should drive the inputs again after reset.
    pub fn reset(&mut self) {
        self.state = State::reset(self.variant);
    }

    pub fn set_int(&mut self, level: bool) {
        self.state.inputs.int = level;
    }

    pub fn set_nmi(&mut self, level: bool) {
        self.state.inputs.edge |= level && !self.state.inputs.nmi;
        self.state.inputs.nmi = level;
    }

    /// Passive view, including register updates during an open instruction.
    #[must_use]
    pub fn registers(&self) -> &Registers {
        &self.state.regs
    }

    /// Copy the complete continuation without accessing the bus.
    #[must_use]
    pub fn snapshot(&self) -> State {
        self.state
    }

    /// Inspect the next strobe without accepting a pending interrupt or
    /// consuming a device read. Input changes can alter a boundary decision.
    #[must_use]
    pub fn pending(&self) -> Option<Cycle> {
        let mut state = self.state;
        state.begin();
        state.cycle()
    }

    /// Attempt exactly one strobe unless halted or stopped. A wait leaves
    /// the request asserted, including the selected interrupt acknowledge.
    pub fn step(&mut self, bus: &mut impl Bus) -> Step {
        let state = &mut self.state;
        state.begin();
        if let Some(cycle) = state.cycle() {
            let Reply::Ready(data) = bus.cycle(cycle) else {
                return Step::Wait;
            };
            if !state.accept(cycle, data) {
                return Step::Progress;
            }
            let phase = state.flight.phase;
            state.advance(phase);
            if state.flight.phase == Phase::Idle {
                let vector = state.flight.vector;
                state.flight = Flight::IDLE;
                return if phase == Phase::Vector {
                    Step::Exception { vector }
                } else {
                    Step::Retired
                };
            }
        }
        match state.flight.phase {
            Phase::Stopped => Step::Unsupported {
                opcode: state.flight.op,
                format: state.flight.format,
            },
            Phase::Idle => Step::Halted,
            _ => Step::Progress,
        }
    }
}

impl State {
    fn begin(&mut self) {
        let irq = self.inputs.int && self.regs.psw & IE != 0;
        if self.flight.phase != Phase::Idle || (self.halted && !self.inputs.edge && !irq) {
            return;
        }
        self.flight.next = self.regs.pc;
        if self.inputs.edge {
            self.inputs.edge = false;
            self.halted = false;
            self.enter(2, 0, 0);
        } else if irq {
            self.halted = false;
            self.request(Phase::Ack, 0, 1, 0);
        } else {
            self.fetch(Phase::Opcode, 1);
        }
    }

    fn advance(&mut self, phase: Phase) {
        let data = self.flight.bus.data;
        match phase {
            Phase::Idle | Phase::Stopped => {}
            Phase::Opcode
            | Phase::Format
            | Phase::Branch
            | Phase::LoopReg
            | Phase::Mode
            | Phase::Indexed
            | Phase::Literal
            | Phase::Disp
            | Phase::Indirect
            | Phase::Double
            | Phase::Outer
            | Phase::Pointer
            | Phase::Load
            | Phase::Length => self.decode(phase, data),
            Phase::Write => self.finish(),
            Phase::Swap => self.write_result(self.flight.args[0].value),
            Phase::StringRead | Phase::StringWrite | Phase::StringCompare | Phase::Field => {
                self.string_resume(phase, data as u32);
            }
            _ => self.control_resume(phase, data as u32),
        }
    }

    fn finish(&mut self) {
        self.regs.pc = self.flight.next;
        self.flight.phase = Phase::Idle;
    }

    fn stop(&mut self) {
        self.flight.phase = Phase::Stopped;
        self.flight.bus = bus::Transfer::IDLE;
    }
}
