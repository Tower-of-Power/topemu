// SPDX-License-Identifier: MPL-2.0
//! Sunplus S+core 7, fixed-MMU, little-endian configuration.
//!
//! # Used in
//!
//! SPG290A in the Mattel `HyperScan` K4386 (board identification in \[3]).
//!
//! # Overview
//!
//! Single-issue 32-bit RISC with seven pipeline stages and mixed-width
//! instructions. The parent supplies the processor clock, encoded IRQ and
//! AHB responses. [`Score7::clock`] advances one restartable phase, with
//! at most one external beat. Fetch, execution, data and commitment are
//! serialized here. Phase counts do not predict silicon latency. Clone
//! chip and bus together, including any held request. Official \[1] pp. 11–14,
//! 27, 40–42 unless qualified.
//!
//! # Register / port map
//!
//! \[1] pp. 14–26, 75–85, 95, 119–124. Opcode numbers are hexadecimal.
//!
//! ```text
//! r0..31    writable, BP r2 and link r3       CEH:CEL product or rem:quot
//! sr0..2    CNT, load and store combine       PC byte address
//! cr0 PSR   CU 31:29 CRA 28 IM 23:16 UM/IE backup:saved:live 5:0
//! cr1       TNZCV backup:saved:live 14:0     cr2 cause 4:0 CE 7:6 IP 23:16
//! cr3       vector base 31:16 VO 0           cr4 cache control WB 0
//! cr5       exception PC 31:1 compact 0      cr6 fault address
//! cr29..31  debug control, debug PC, scratch
//! long      29:25 primary, d 24:20 a 19:15 b 14:10, update/link 0
//! 00        register ALU, control flow, CE, combine, atomics (function 6:1)
//! 01/05     low/high immediate   02/04 jump/branch   03/07 pre/post index
//! 06        control    08/0C/0D add/and/or immediate  10..17 memory 18 cache
//! compact   14:12 primary, d 11:8 a 7:4, function 3:0 or immediate
//! 0/2       register forms   3/4 jump/branch   5 literal   6 bit/shift   7 BP
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Reset fetches at 9F000000 in kernel mode with IRQ and write buffer
//!    disabled. Zero unspecified registers deterministically. Fetch the
//!    aligned word. With P31:P15 = 00, execute a half at PC bit 1. With
//!    11, concatenate high and low 15-bit payloads, rejecting entry at +2.
//!    For 10, T selects the first (low) half, !T the second. Advance past
//!    both. Reject 01. Table 8-1 gives the opposite asymmetric bit order,
//!    but Fig. 8-4 labels the first half P1. GNU as interchanges halves
//!    for little-endian pairs (single-source encoding evidence \[4]).
//!    \[1] pp. 33–35, 70–77, \[2] pp. 5–6.
//! 2. Branch displacements count halfwords from the instruction PC. Jumps
//!    retain the high 7 or 20 PC bits. Link only on a taken transfer. Only
//!    taken CNZ branches decrement CNT. Subtraction carries on no borrow.
//!    Bit operations set Z from the old bit and N from the result, per
//!    \[2] pp. 21–24, 145–148 over \[1] p. 96. Shifts update NZC, rotates
//!    NC, extensions N. Preserve C for distance zero. CE division puts
//!    the quotient in CEL, traps on zero. \[1] pp. 19, 80–83, 95–97,
//!    104–112, 121–126, \[2] pp. 8–20, 30–34, 91–107, 114–119.
//! 3. Check privilege and alignment before issuing a bus operation. The
//!    80000000 and A0000000 segments map the same 512 MiB, the former
//!    uncached. Combine instructions use the little-endian diagrams in
//!    \[2] pp. 46, 109, with the pointer at the most significant byte.
//!    Offset three needs no final beat (conflicts with p. 48 prose).
//!    Advance by four on success. \[1] pp. 33–34, 83–84, 100–103, \[5] p. 54.
//! 4. Each cache has 128 sets, two ways and four words per line. Read
//!    misses allocate, stores write through. Lock in way zero. DMA leaves
//!    stale copies until maintenance. Drain posted writes in issue order,
//!    retaining the originating request even on an imprecise error.
//!    \[1] pp. 40–47, 113.
//! 5. Push UM/IE and TNZCV on exception. EPC is a single register whose
//!    bit zero marks compact execution. Return pops both stacks and ignores
//!    that bit. Vector offset is 200 hex plus IRQ times 4 or 16. The debug
//!    breakpoint uses DEPC and offset 1FC instead. \[1] pp. 20–38, 114.
//!
//! 6. Decode the unit before checking access. Disabled coprocessors
//!    identify themselves in ECR bits 7:6. An enabled absent unit raises
//!    reserved instruction. Only unit zero uses CRA. CACHE prefetch faults
//!    are data bus errors even when filling instructions. \[1] pp. 22, 36,
//!    47, 84–86, \[2] pp. 28, 35, 71, 76.
//! 7. Bit 14 of EC/BC is ignored. CNZ is valid for T and branches,
//!    reserved for conditional move and trap. \[1] pp. 82, 94–95.
//!
//! # Known unknowns
//!
//! No ledger range yet. Q1 in \[3] needs hardware traces of asymmetric
//! pairs, halfword entry, interrupt sampling, hazards and multiply latency.
//! Use the selected half for PCE faults, sample IRQ between instructions,
//! and wrap signed division overflow. Q2 covers aliasing, write-buffer
//! service and local stores. Provisionally suppress uncached prefetch
//! after access checks and validate ASW addresses before testing the
//! reservation. Defer buffer toggles until drain succeeds.
//! This slice models fixed translation and
//! write-through mode only. No TLB, local stores, optional coprocessors,
//! speculative prefetch, JTAG or external debug pins. Unsupported opcodes
//! raise reserved-instruction or unusable-unit exceptions.
//!
//! # References
//!
//! 1. Sunplus, *S+core 7 Processor Core Technical Reference Manual*,
//!    fixed-MMU v1.0, 22 Feb 2005, PDF pages cited above.
//! 2. Sunplus, *S+core7 Programming Guide*, v1.0, 5 July 2005.
//! 3. Board and open questions, `docs/research/hyperscan/README.md:36–89,129–149`.
//! 4. FSF, GNU binutils 2.35, `2cb5c79dad39dd438fb0f7372ac04cf5aa2a7db7`,
//!    [SCORE7 assembler](https://github.com/RTEMS/sourceware-mirror-binutils-gdb/blob/2cb5c79dad39dd438fb0f7372ac04cf5aa2a7db7/gas/config/tc-score7.c),
//!    `gas/config/tc-score7.c:651–1064,2374–2380,2621–2659,2678–2691,2730`.
//! 5. Sunplus, *SPG290 Register Guide* v1.0, 15 Dec 2005. [Manual archive
//!    for 1, 2 and 5](https://github.com/ppcasm/score-sdk/tree/c382097edc0888a44f22c3116db9c153142a31cd/documentation/score7).

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod alu;
mod bus;
mod execute;
mod memory;
mod state;
#[cfg(test)]
mod tests;

pub use bus::{Bus, Kind, Reply, Request};
use memory::{Access, Cache, Phase, WriteBuffer};
pub use state::{CACHE_BYTES, RequestState, Snapshot};

pub const RESET: u32 = 0x9f00_0000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Width {
    Compact,
    Long,
    /// True for the first route, false for the second.
    Parallel(bool),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Site {
    pub pc: u32,
    /// Unknown before decode, including on an instruction bus fault.
    pub width: Option<Width>,
}

impl Site {
    fn epc(self) -> u32 {
        match self.width {
            Some(Width::Compact) => self.pc | 1,
            Some(Width::Parallel(first)) => (self.pc & !3) | if first { 1 } else { 3 },
            _ => self.pc & !1,
        }
    }

    fn next(self) -> u32 {
        if self.width == Some(Width::Compact) {
            self.pc.wrapping_add(2)
        } else {
            (self.pc & !3).wrapping_add(4)
        }
    }
}

/// Normal mode ECR exception codes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Cause {
    Nmi = 1,
    FetchAddress = 2,
    FetchBus = 5,
    Parity = 6,
    Syscall = 7,
    Unusable = 8,
    Reserved = 9,
    Trap = 10,
    LoadAddress = 11,
    StoreAddress = 12,
    Engine = 16,
    DataBus = 18,
    Software = 19,
    Interrupt = 20,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boundary {
    Retired(Site),
    Breakpoint(Site),
    Exception {
        site: Site,
        cause: Cause,
        /// Faulting external beat. Absent for pre-bus faults.
        beat: Option<Request>,
        /// Origin of a posted write whose error arrived after retirement.
        posted: Option<Site>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Registers {
    pub pc: u32,
    pub gpr: [u32; 32],
    pub cr: [u32; 32],
    pub sr: [u32; 3],
    pub ceh: u32,
    pub cel: u32,
}

impl Default for Registers {
    fn default() -> Self {
        let mut cr = [0; 32];
        cr[3] = RESET;
        Self {
            pc: RESET,
            gpr: [0; 32],
            cr,
            sr: [0; 3],
            ceh: 0,
            cel: 0,
        }
    }
}

impl Registers {
    fn debug(&self) -> bool {
        self.cr[29] & (1 << 26) != 0
    }

    fn user(&self) -> bool {
        self.cr[0] & 2 != 0 && !self.debug()
    }

    fn protected(&self, address: u32) -> bool {
        (self.user() && address >= 0x8000_0000) || (!self.debug() && address >= 0xff00_0000)
    }

    fn restore(&mut self) {
        self.cr[0] = (self.cr[0] & !15) | ((self.cr[0] >> 2) & 15);
        self.cr[1] = (self.cr[1] & 0x7c00) | (self.cr[1] >> 5);
    }
}

/// A checkpoint includes partial fills, posted stores and latched replies.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Score7 {
    regs: Registers,
    phase: Phase,
    width: Option<Width>,
    instruction: Cache,
    data: Cache,
    writes: WriteBuffer,
    atomic: bool,
    sleeping: bool,
    nmi: bool,
}

impl Score7 {
    #[must_use]
    pub fn registers(&self) -> &Registers {
        &self.regs
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Latch a falling edge, including while a beat is held.
    pub fn request_nmi(&mut self) {
        self.nmi = true;
    }

    #[must_use]
    pub fn site(&self) -> Site {
        Site {
            pc: self.regs.pc,
            width: self.width,
        }
    }

    /// Advance one phase. Supply the active vector (1..63), or zero.
    /// A boundary reports the original PC even after a jump or exception.
    pub fn clock(&mut self, bus: &mut impl Bus, irq: u8) -> Option<Boundary> {
        match self.phase {
            Phase::Start => {
                if let Some(cause) = self.interrupt(u32::from(irq & 63)) {
                    return Some(self.raise(cause));
                }
                if self.sleeping {
                    return None;
                }
                let pc = self.regs.pc;
                if pc & 1 != 0 || self.regs.protected(pc) {
                    self.regs.cr[6] = pc;
                    return Some(self.raise(Cause::FetchAddress));
                }
                self.phase = Phase::Access(Access::fetch(pc));
                None
            }
            Phase::Access(access) => self.access(bus, access),
            Phase::Fill(fill) => self.refill(bus, fill),
            Phase::Commit(access, value) => self.commit(access, value),
            Phase::Drain(_) => self.drain(bus),
        }
    }

    fn interrupt(&mut self, irq: u32) -> Option<Cause> {
        let cr = &mut self.regs.cr;
        cr[2] = (cr[2] & !0x00fc_0000) | (irq << 18);
        if self.regs.debug() {
            return None;
        }
        let cr = &self.regs.cr;
        if core::mem::take(&mut self.nmi) {
            Some(Cause::Nmi)
        } else if cr[0] & 1 == 0 {
            None
        } else if irq > (cr[0] >> 18) & 63 {
            Some(Cause::Interrupt)
        } else if cr[2] & !cr[0] & 0x0003_0000 != 0 {
            Some(Cause::Software)
        } else {
            None
        }
    }

    fn raise(&mut self, cause: Cause) -> Boundary {
        self.fault(cause, None, None)
    }

    fn fault(&mut self, cause: Cause, beat: Option<Request>, posted: Option<Site>) -> Boundary {
        let site = self.site();
        let cr = &mut self.regs.cr;
        cr[0] = (cr[0] & !63) | ((cr[0] << 2) & 63);
        cr[1] = (cr[1] << 5) & 0x7fff;
        cr[2] = (cr[2] & 0x00ff_0000) | cause as u32;
        cr[5] = site.epc();
        let offset = if cause == Cause::Interrupt {
            (cr[2] >> 18) * if cr[3] & 1 == 0 { 4 } else { 16 }
        } else {
            0
        };
        self.sleeping = false;
        self.atomic = false;
        let target = (cr[3] & 0xffff_0000) + 0x200 + offset;
        self.restart(target);
        Boundary::Exception {
            site,
            cause,
            beat,
            posted,
        }
    }

    fn restart(&mut self, pc: u32) {
        self.regs.pc = pc;
        self.width = None;
        self.phase = Phase::Start;
    }

    fn retire(&mut self, pc: u32) -> Boundary {
        let site = self.site();
        self.restart(pc);
        self.writes.age();
        Boundary::Retired(site)
    }

    fn advance(&mut self) -> Boundary {
        self.retire(self.site().next())
    }
}
