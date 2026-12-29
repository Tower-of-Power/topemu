// SPDX-License-Identifier: MPL-2.0
//! Register file, mode banking, exceptions and the instruction step of the ARM7TDMI core.
//!
//! Implemented from the `armv4t` header (ISA classes, cycle table, quirks 1-17). The
//! pipeline is explicit: [`State::pipe`] holds the two prefetched opcodes and `r[15]` is the
//! address of the next fetch, so R15 read by an instruction is the instruction address plus
//! 8 (ARM) or 4 (Thumb) with no adjustment, and self-modifying code sees real prefetch
//! behaviour (note 1).

use top_state::Pod;

use core::marker::PhantomData;

use crate::bus::{Bus, CostClass, Cycle, Dir, Kind, Size};
use crate::level::{Arch, Level, V4T, V6};
use crate::trap::TrapKind;
use crate::v6::psr;

pub(crate) const FLAG_N: u32 = 1 << 31;
pub(crate) const FLAG_Z: u32 = 1 << 30;
pub(crate) const FLAG_C: u32 = 1 << 29;
pub(crate) const FLAG_V: u32 = 1 << 28;
pub(crate) const BIT_I: u32 = 1 << 7;
pub(crate) const BIT_F: u32 = 1 << 6;
pub(crate) const BIT_T: u32 = 1 << 5;

/// Processor mode (CPSR bits 4:0).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    User = 0x10,
    Fiq = 0x11,
    Irq = 0x12,
    Supervisor = 0x13,
    Abort = 0x17,
    Undefined = 0x1B,
    System = 0x1F,
}

impl Mode {
    #[must_use]
    pub const fn from_bits(bits: u32) -> Option<Self> {
        Some(match bits & 0x1F {
            0x10 => Self::User,
            0x11 => Self::Fiq,
            0x12 => Self::Irq,
            0x13 => Self::Supervisor,
            0x17 => Self::Abort,
            0x1B => Self::Undefined,
            0x1F => Self::System,
            _ => return None,
        })
    }

    /// Index into [`State::bank`]: user and system share slot 0.
    #[must_use]
    pub(crate) const fn slot(self) -> usize {
        match self {
            Self::User | Self::System => 0,
            Self::Fiq => 1,
            Self::Irq => 2,
            Self::Supervisor => 3,
            Self::Abort => 4,
            Self::Undefined => 5,
        }
    }

    /// Index into [`State::spsr`] (order: FIQ, SVC, ABT, IRQ, UND), `None` in user and system.
    #[must_use]
    const fn spsr_slot(self) -> Option<usize> {
        match self {
            Self::User | Self::System => None,
            Self::Fiq => Some(0),
            Self::Supervisor => Some(1),
            Self::Abort => Some(2),
            Self::Irq => Some(3),
            Self::Undefined => Some(4),
        }
    }
}

/// Exception kinds the core can take (`armv4t` header, note 13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Exception {
    Undefined,
    Swi,
    Irq,
    Fiq,
}

/// Level-sensitive input pins, sampled at instruction boundaries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Lines {
    pub irq: bool,
    pub fiq: bool,
}

/// Complete architectural state (the savestate scalars of the core).
///
/// `bank` holds the R13/R14 pair of every mode that is **not** the current one; the slot of the
/// current mode is stale. `fiq_hi` swaps with R8-R12 when FIQ mode is entered or left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Pod)]
pub struct State {
    /// Visible registers R0-R15. `r[15]` is the address of the next instruction fetch.
    #[id(1)]
    pub r: [u32; 16],
    #[id(2)]
    pub cpsr: u32,
    /// SPSR of FIQ, SVC, ABT, IRQ, UND, in that order.
    #[id(3)]
    pub spsr: [u32; 5],
    /// R13, R14 per bank slot: user/system, FIQ, IRQ, SVC, ABT, UND.
    #[id(4)]
    pub bank: [[u32; 2]; 6],
    /// The other R8-R12 set: user's while in FIQ mode, FIQ's otherwise.
    #[id(5)]
    pub fiq_hi: [u32; 5],
    /// Prefetched opcodes: `pipe[0]` executes next, `pipe[1]` follows it.
    #[id(6)]
    pub pipe: [u32; 2],
    /// Bank slot of the live R13/R14 (and R8-R12 when 1): 0 user/system, 1 FIQ, 2 IRQ, 3 SVC,
    /// 4 ABT, 5 UND. An unrecognised mode pattern written to the CPSR leaves it unchanged.
    #[id(7)]
    pub slot: u8,
}

impl State {
    /// Reset state (`armv4t` header, overview): SVC mode, ARM state, I and F set, PC 0 with the
    /// pipeline empty. [`Cpu::reset`] performs the refill.
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            r: [0; 16],
            cpsr: BIT_I | BIT_F | Mode::Supervisor as u32,
            spsr: [0; 5],
            bank: [[0; 2]; 6],
            fiq_hi: [0; 5],
            pipe: [0; 2],
            slot: 3,
        }
    }
}

/// The core of `ARMv4T` and later. `step` runs one instruction on a [`Bus`]. It is compiled
/// once for each bus and each architecture level (ADR-0072 §2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArmCore<L: Level> {
    pub state: State,
    pub(crate) extra: L::Extra,
    level: PhantomData<L>,
}

/// The ARM7TDMI core.
pub type Cpu = ArmCore<V4T>;

impl<L: Level> Default for ArmCore<L> {
    fn default() -> Self {
        Self::new()
    }
}

impl<L: Level> ArmCore<L> {
    #[must_use]
    pub const fn new() -> Self {
        Self::from_state(State::reset())
    }

    /// A core that goes on from `state`. `slot` must belong to the mode in `cpsr`.
    #[must_use]
    #[inline]
    pub const fn from_state(state: State) -> Self {
        Self {
            state,
            extra: L::EMPTY_EXTRA,
            level: PhantomData,
        }
    }

    #[must_use]
    pub fn mode(&self) -> Option<Mode> {
        Mode::from_bits(self.state.cpsr)
    }

    #[must_use]
    pub const fn thumb(&self) -> bool {
        self.state.cpsr & BIT_T != 0
    }

    /// Read a register as seen by `mode` regardless of the current mode (used by `STM ^`,
    /// `LDM ^` and by tests).
    #[must_use]
    pub fn reg_in(&self, mode: Mode, n: usize) -> u32 {
        let cur = usize::from(self.state.slot);
        let s = &self.state;
        match n {
            0..=7 | 15 => s.r[n],
            8..=12 => {
                if (cur == 1) == (mode == Mode::Fiq) {
                    s.r[n]
                } else {
                    s.fiq_hi[n - 8]
                }
            }
            _ => {
                if mode.slot() == cur {
                    s.r[n]
                } else {
                    s.bank[mode.slot()][n - 13]
                }
            }
        }
    }

    pub(crate) fn set_reg_in(&mut self, mode: Mode, n: usize, v: u32) {
        let cur = usize::from(self.state.slot);
        let s = &mut self.state;
        match n {
            0..=7 | 15 => s.r[n] = v,
            8..=12 => {
                if (cur == 1) == (mode == Mode::Fiq) {
                    s.r[n] = v;
                } else {
                    s.fiq_hi[n - 8] = v;
                }
            }
            _ => {
                if mode.slot() == cur {
                    s.r[n] = v;
                } else {
                    s.bank[mode.slot()][n - 13] = v;
                }
            }
        }
    }

    /// Change the CPSR mode field and bank registers accordingly. An unrecognised mode
    /// pattern keeps the current register bank (unpredictable on `ARMv4T`, note 18).
    pub(crate) fn switch_mode(&mut self, new_bits: u32) {
        if let Some(new) = Mode::from_bits(new_bits) {
            let old = usize::from(self.state.slot);
            if old != new.slot() {
                let s = &mut self.state;
                s.bank[old] = [s.r[13], s.r[14]];
                [s.r[13], s.r[14]] = s.bank[new.slot()];
                if old == 1 || new.slot() == 1 {
                    for i in 0..5 {
                        core::mem::swap(&mut s.r[8 + i], &mut s.fiq_hi[i]);
                    }
                }
                s.slot = new.slot() as u8;
            }
        }
        self.state.cpsr = (self.state.cpsr & !0x1F) | (new_bits & 0x1F);
    }

    /// Replace the whole CPSR (mode switch included).
    pub(crate) fn set_cpsr(&mut self, value: u32) {
        // Mode bit 4 is hard-wired to 1 in 32-bit-only cores (note 18).
        let value = value | 0x10;
        self.switch_mode(value & 0x1F);
        self.state.cpsr = value;
    }

    pub(crate) fn spsr(&self) -> Option<u32> {
        let slot = self.mode()?.spsr_slot()?;
        Some(self.state.spsr[slot])
    }

    pub(crate) fn set_spsr(&mut self, value: u32) {
        if let Some(slot) = self.mode().and_then(Mode::spsr_slot) {
            self.state.spsr[slot] = value;
        }
    }

    /// Restore CPSR from SPSR (exception return forms). Returns `false`, changing nothing, in
    /// user and system mode where there is no SPSR.
    pub(crate) fn restore_cpsr(&mut self) -> bool {
        if let Some(spsr) = self.spsr() {
            self.set_cpsr(spsr);
            true
        } else {
            false
        }
    }

    pub(crate) const fn flag(&self, mask: u32) -> bool {
        self.state.cpsr & mask != 0
    }

    pub(crate) fn set_flag(&mut self, mask: u32, on: bool) {
        if on {
            self.state.cpsr |= mask;
        } else {
            self.state.cpsr &= !mask;
        }
    }

    pub(crate) fn set_nz(&mut self, v: u32) {
        self.set_flag(FLAG_N, v >> 31 != 0);
        self.set_flag(FLAG_Z, v == 0);
    }

    /// Condition field test (`armv4t` header, note 15).
    pub(crate) fn condition(&self, cond: u32) -> bool {
        let (n, z, c, v) = (
            self.flag(FLAG_N),
            self.flag(FLAG_Z),
            self.flag(FLAG_C),
            self.flag(FLAG_V),
        );
        match cond & 0xF {
            0x0 => z,
            0x1 => !z,
            0x2 => c,
            0x3 => !c,
            0x4 => n,
            0x5 => !n,
            0x6 => v,
            0x7 => !v,
            0x8 => c && !z,
            0x9 => !c || z,
            0xA => n == v,
            0xB => n != v,
            0xC => !z && n == v,
            0xD => z || n != v,
            0xE => true,
            _ => false,
        }
    }

    // --- bus helpers ---

    pub(crate) const fn width(&self) -> u32 {
        if self.thumb() { 2 } else { 4 }
    }

    /// Fetch an instruction at `address` (no state change) and say whether it aborted.
    pub(crate) fn fetch<B: Bus>(&self, bus: &mut B, address: u32, kind: Kind) -> (u32, bool) {
        let (size, address) = if self.thumb() {
            (Size::Half, address & !1)
        } else {
            (Size::Word, address & !3)
        };
        Self::transfer(
            bus,
            Cycle {
                kind,
                address,
                size,
                dir: Dir::Read,
                fetch: true,
                lock: false,
            },
            0,
        )
    }

    /// The fetch every instruction performs: shift the pipeline and read the next opcode.
    pub(crate) fn advance<B: Bus>(&mut self, bus: &mut B, kind: Kind) {
        let (next, fault) = self.fetch(bus, self.state.r[15], kind);
        self.state.pipe = [self.state.pipe[1], next];
        if let Some(faults) = L::faults_mut(&mut self.extra) {
            faults.fetch = [faults.fetch[1], fault];
        }
        self.state.r[15] = self.state.r[15].wrapping_add(self.width());
    }

    /// Discard the pipeline and refill it from `target` (note 2): an N fetch then an S fetch.
    /// The low bits of `target` stay in R15 (a branch to an unaligned target keeps them); only
    /// the bus drops them (note 18).
    pub(crate) fn refill<B: Bus>(&mut self, bus: &mut B, target: u32) {
        // A refill inside a step catches even a branch to the sequential address.
        // Loads into PC keep their transfer cost. Host refills have no pending cost.
        if let Some((class, _)) = L::v6_mut(&mut self.extra).and_then(|v| v.cost.as_mut()) {
            if matches!(class, CostClass::Alu | CostClass::AluRegisterShift) {
                *class = CostClass::TakenBranch;
            }
        }
        let w = self.width();
        // Thumb state drops bit 0 of a branch target; ARM state keeps all bits (note 18).
        let target = if self.thumb() { target & !1 } else { target };
        let (a, first) = self.fetch(bus, target, Kind::N);
        let (b, second) = self.fetch(bus, target.wrapping_add(w), Kind::S);
        self.state.pipe = [a, b];
        if let Some(faults) = L::faults_mut(&mut self.extra) {
            faults.fetch = [first, second];
        }
        self.state.r[15] = target.wrapping_add(2 * w);
    }

    /// An internal cycle. The address is the one the core would broadcast next.
    #[allow(
        clippy::unused_self,
        reason = "bus helpers keep the method form for a later micro-op core"
    )]
    pub(crate) fn internal<B: Bus>(&self, bus: &mut B, address: u32) {
        if L::ARCH >= Arch::V6 {
            return;
        }
        bus.cycle(
            Cycle {
                kind: Kind::I,
                address,
                size: Size::Word,
                dir: Dir::Read,
                fetch: false,
                lock: false,
            },
            0,
        );
    }

    pub(crate) fn read<B: Bus>(
        &mut self,
        bus: &mut B,
        kind: Kind,
        address: u32,
        size: Size,
        lock: bool,
    ) -> u32 {
        self.data_transfer(
            bus,
            Cycle {
                kind,
                address,
                size,
                dir: Dir::Read,
                fetch: false,
                lock,
            },
            0,
        )
    }

    pub(crate) fn write<B: Bus>(
        &mut self,
        bus: &mut B,
        kind: Kind,
        address: u32,
        size: Size,
        value: u32,
        lock: bool,
    ) {
        // All bus writes touch at most one aligned word. An unaligned store
        // with U set comes through here once per byte, possibly in two words.
        if let Some(v6) = L::v6_mut(&mut self.extra) {
            if v6.monitor.is_some_and(|m| m.address == address & !3) {
                v6.monitor = None;
            }
        }
        self.data_transfer(
            bus,
            Cycle {
                kind,
                address,
                size,
                dir: Dir::Write,
                fetch: false,
                lock,
            },
            value,
        );
    }

    /// Whether data accesses use big-endian byte order (`ARMv6` `CPSR.E`, set by `SETEND`).
    #[inline]
    pub(crate) const fn big_endian(&self) -> bool {
        matches!(L::ARCH, Arch::V6 | Arch::V6K) && self.state.cpsr & psr::E != 0
    }

    /// Whether single-register word and halfword accesses support unaligned addresses
    /// (`ARMv6` `CP15 c1` bit `U`).
    #[inline]
    pub(crate) fn unaligned_data(&self) -> bool {
        L::ARCH >= Arch::V6 && L::unaligned(&self.extra)
    }

    /// Read a word respecting `ARMv6` data endianness (`CPSR.E`).
    #[inline]
    pub(crate) fn read_word_data<B: Bus>(&mut self, bus: &mut B, kind: Kind, address: u32) -> u32 {
        let value = self.read(bus, kind, address, Size::Word, false);
        if self.big_endian() {
            value.swap_bytes()
        } else {
            value
        }
    }

    /// Write a word respecting `ARMv6` data endianness (`CPSR.E`).
    #[inline]
    pub(crate) fn write_word_data<B: Bus>(
        &mut self,
        bus: &mut B,
        kind: Kind,
        address: u32,
        value: u32,
    ) {
        let value = if self.big_endian() {
            value.swap_bytes()
        } else {
            value
        };
        self.write(bus, kind, address, Size::Word, value, false);
    }

    /// Load a word for `LDR`: uses byte accesses when `ARMv6` unaligned support (`U`) is
    /// enabled and `address` is misaligned; otherwise rotates the aligned word (`BE-8`
    /// byte-swapped when `CPSR.E` is set).
    #[inline]
    pub(crate) fn load_single_word<B: Bus>(
        &mut self,
        bus: &mut B,
        kind: Kind,
        address: u32,
    ) -> u32 {
        if self.unaligned_data() && address & 3 != 0 {
            let bytes = [
                self.read(bus, kind, address, Size::Byte, false) as u8,
                self.read(bus, Kind::S, address.wrapping_add(1), Size::Byte, false) as u8,
                self.read(bus, Kind::S, address.wrapping_add(2), Size::Byte, false) as u8,
                self.read(bus, Kind::S, address.wrapping_add(3), Size::Byte, false) as u8,
            ];
            if self.big_endian() {
                u32::from_be_bytes(bytes)
            } else {
                u32::from_le_bytes(bytes)
            }
        } else {
            self.read_word_data(bus, kind, address)
                .rotate_right(8 * (address & 3))
        }
    }

    /// Store a word for `STR`: uses byte accesses when `ARMv6` unaligned support (`U`) is
    /// enabled and `address` is misaligned; otherwise writes the aligned word (`BE-8`
    /// byte-swapped when `CPSR.E` is set).
    #[inline]
    pub(crate) fn store_single_word<B: Bus>(
        &mut self,
        bus: &mut B,
        kind: Kind,
        address: u32,
        value: u32,
    ) {
        if self.unaligned_data() && address & 3 != 0 {
            let bytes = if self.big_endian() {
                value.to_be_bytes()
            } else {
                value.to_le_bytes()
            };
            self.write(bus, kind, address, Size::Byte, u32::from(bytes[0]), false);
            self.write(
                bus,
                Kind::S,
                address.wrapping_add(1),
                Size::Byte,
                u32::from(bytes[1]),
                false,
            );
            self.write(
                bus,
                Kind::S,
                address.wrapping_add(2),
                Size::Byte,
                u32::from(bytes[2]),
                false,
            );
            self.write(
                bus,
                Kind::S,
                address.wrapping_add(3),
                Size::Byte,
                u32::from(bytes[3]),
                false,
            );
        } else {
            self.write_word_data(bus, kind, address, value);
        }
    }

    /// Load a halfword for `LDRH` / `LDRSH`, respecting `ARMv6` `U` and `CPSR.E`.
    #[inline]
    pub(crate) fn load_single_half<B: Bus>(
        &mut self,
        bus: &mut B,
        kind: Kind,
        address: u32,
        signed: bool,
    ) -> u32 {
        if self.unaligned_data() && address & 1 != 0 {
            let bytes = [
                self.read(bus, kind, address, Size::Byte, false) as u8,
                self.read(bus, Kind::S, address.wrapping_add(1), Size::Byte, false) as u8,
            ];
            let half = if self.big_endian() {
                u16::from_be_bytes(bytes)
            } else {
                u16::from_le_bytes(bytes)
            };
            if signed {
                i32::from(half as i16) as u32
            } else {
                u32::from(half)
            }
        } else {
            let mut half = self.read(bus, kind, address, Size::Half, false);
            if self.big_endian() {
                half = u32::from((half as u16).swap_bytes());
            }
            if signed {
                if address & 1 != 0 {
                    // Misaligned legacy LDRSH returns the sign-extended byte at `address`.
                    let byte = if self.big_endian() {
                        half as u8
                    } else {
                        (half >> 8) as u8
                    };
                    i32::from(byte as i8) as u32
                } else {
                    i32::from(half as u16 as i16) as u32
                }
            } else {
                half.rotate_right(8 * (address & 1))
            }
        }
    }

    /// Store a halfword for `STRH`, respecting `ARMv6` `U` and `CPSR.E`.
    #[inline]
    pub(crate) fn store_single_half<B: Bus>(
        &mut self,
        bus: &mut B,
        kind: Kind,
        address: u32,
        value: u32,
    ) {
        if self.unaligned_data() && address & 1 != 0 {
            let bytes = if self.big_endian() {
                (value as u16).to_be_bytes()
            } else {
                (value as u16).to_le_bytes()
            };
            self.write(bus, kind, address, Size::Byte, u32::from(bytes[0]), false);
            self.write(
                bus,
                Kind::S,
                address.wrapping_add(1),
                Size::Byte,
                u32::from(bytes[1]),
                false,
            );
        } else {
            let value = if self.big_endian() {
                u32::from((value as u16).swap_bytes())
            } else {
                value & 0xFFFF
            };
            self.write(bus, kind, address, Size::Half, value, false);
        }
    }

    /// Write to R15 as a branch: refill from `target` in the current instruction set.
    pub(crate) fn branch<B: Bus>(&mut self, bus: &mut B, target: u32) {
        self.refill(bus, target);
    }

    /// Start or redirect execution at `target` in the current instruction set: discard the
    /// pipeline and refill it (an N fetch then an S fetch, note 2). A host that launches code
    /// without the reset vector, such as a cartridge board entering a routine, sets the mode
    /// and `T` bit in `state.cpsr` first and calls this.
    pub fn jump_to<B: Bus>(&mut self, bus: &mut B, target: u32) {
        self.refill(bus, target);
    }

    /// The address of the instruction that runs next.
    ///
    /// Between two instructions this is all a machine needs to leave the interpreter: it
    /// compares the address with a range of its own (a gate, ADR-0072 §4) before it calls
    /// [`Self::step`]. The branch has happened by then, with its two fetches from the range.
    #[must_use]
    pub const fn next_address(&self) -> u32 {
        self.state.r[15].wrapping_sub(2 * self.width())
    }

    /// Go on at `target` as `BX` does: bit 0 set means Thumb state, and it is not part of
    /// the address. With the link register as `target` it returns from a gate to its caller.
    pub fn branch_exchange<B: Bus>(&mut self, bus: &mut B, target: u32) {
        self.set_flag(BIT_T, target & 1 != 0);
        self.refill(bus, target & !1);
    }

    // --- exceptions ---

    /// Take an exception. `lr` is the value stored in the new mode's R14. Costs the wasted
    /// fetch (S) plus the refill at the vector (N, S): 2S+1N.
    pub(crate) fn enter<B: Bus>(&mut self, bus: &mut B, exception: Exception, lr: u32) {
        let (mode, vector, fiq_mask) = match exception {
            Exception::Undefined => (Mode::Undefined, 0x04, false),
            Exception::Swi => (Mode::Supervisor, 0x08, false),
            Exception::Irq => (Mode::Irq, 0x18, false),
            Exception::Fiq => (Mode::Fiq, 0x1C, true),
        };
        self.enter_at(bus, mode, vector, fiq_mask, lr);
        if L::ARCH >= Arch::V6 && matches!(exception, Exception::Irq | Exception::Fiq) {
            self.state.cpsr |= psr::A;
        }
    }

    /// The part of an exception entry that all of them share.
    pub(crate) fn enter_at<B: Bus>(
        &mut self,
        bus: &mut B,
        mode: Mode,
        vector: u32,
        fiq_mask: bool,
        lr: u32,
    ) {
        let old = self.state.cpsr;
        // The wasted fetch of the sequential instruction after the faulting one.
        let _ = self.fetch(bus, self.state.r[15], Kind::S);
        self.switch_mode(mode as u32);
        if let Some(slot) = mode.spsr_slot() {
            self.state.spsr[slot] = old;
        }
        self.state.r[14] = lr;
        self.state.cpsr &= !BIT_T;
        self.state.cpsr |= BIT_I;
        if fiq_mask {
            self.state.cpsr |= BIT_F;
        }
        if L::ARCH >= Arch::V6 {
            // Data is little-endian in a handler: the setting that says otherwise (EE) is 0.
            self.state.cpsr &= !(psr::J | psr::E);
            self.clear_monitor();
            self.record_cost(CostClass::TakenBranch);
        }
        self.refill(bus, vector);
    }

    /// Power-on or RES: enter SVC with interrupts masked and fetch from address 0.
    pub fn reset<B: Bus>(&mut self, bus: &mut B) {
        // Registers other than PC are undefined after reset; keep what the board set. The
        // mode switch parks the live bank so a reset from any mode leaves banking consistent.
        self.switch_mode(Mode::Supervisor as u32);
        self.state.cpsr = BIT_I | BIT_F | Mode::Supervisor as u32;
        if L::ARCH >= Arch::V6 {
            self.state.cpsr |= psr::A;
            self.clear_monitor();
        }
        self.refill(bus, 0);
    }

    /// Run one instruction, or take a pending interrupt. On `ARMv6` report its cost once,
    /// after all transfers and refills, including when a condition failed.
    /// On ARM920T a [`Leave`](crate::TrapAnswer::Leave) answer returns at the same
    /// instruction, with the caller's registers and both prefetched words intact.
    pub fn step<B: Bus>(&mut self, bus: &mut B, lines: Lines) {
        self.record_cost(CostClass::Alu);
        if lines.fiq && !self.flag(BIT_F) {
            let lr = self.state.r[15].wrapping_sub(if self.thumb() { 0 } else { 4 });
            self.enter(bus, Exception::Fiq, lr);
        } else if lines.irq && !self.flag(BIT_I) {
            let lr = self.state.r[15].wrapping_sub(if self.thumb() { 0 } else { 4 });
            self.enter(bus, Exception::Irq, lr);
        } else if self.fetch_aborted() {
            self.prefetch_abort(bus);
        } else if self.thumb() {
            let op = self.state.pipe[0];
            self.exec_thumb(bus, op & 0xFFFF);
            self.finish_data_abort(bus, op);
        } else {
            let op = self.state.pipe[0];
            self.exec_arm(bus, op);
            self.finish_data_abort(bus, op);
        }
        if let Some((class, beats)) = L::v6_mut(&mut self.extra).and_then(|v| v.cost.take()) {
            bus.cost(class, beats);
        }
    }

    #[inline]
    pub(crate) fn record_cost(&mut self, class: CostClass) {
        if let Some(v6) = L::v6_mut(&mut self.extra) {
            v6.cost = Some((class, 1));
        }
    }

    #[inline]
    pub(crate) fn record_block_cost(&mut self, beats: u32) {
        if let Some(v6) = L::v6_mut(&mut self.extra) {
            v6.cost = Some((CostClass::BlockTransfer, beats));
        }
    }

    #[inline]
    pub(crate) fn clear_monitor(&mut self) {
        if let Some(v6) = L::v6_mut(&mut self.extra) {
            v6.monitor = None;
        }
    }

    // Undefined-instruction entry from an instruction handler: R15 holds the next fetch
    // address (A+8 or A+4), so the next instruction is one step behind it.
    pub(crate) fn undefined<B: Bus>(&mut self, bus: &mut B) {
        if L::TRAPS && self.leave_trap(bus, TrapKind::Undefined) {
            return;
        }
        let lr = self.state.r[15].wrapping_sub(if self.thumb() { 2 } else { 4 });
        self.enter(bus, Exception::Undefined, lr);
    }

    pub(crate) fn swi<B: Bus>(&mut self, bus: &mut B) {
        if L::TRAPS && self.leave_trap(bus, TrapKind::SoftwareInterrupt) {
            return;
        }
        let lr = self.state.r[15].wrapping_sub(if self.thumb() { 2 } else { 4 });
        self.enter(bus, Exception::Swi, lr);
    }

    /// Visible register for use as `mode`-independent user bank (STM/LDM with the S bit).
    pub(crate) fn user_reg(&self, n: usize) -> u32 {
        self.reg_in(Mode::User, n)
    }

    pub(crate) fn set_user_reg(&mut self, n: usize, v: u32) {
        self.set_reg_in(Mode::User, n, v);
    }
}

impl ArmCore<V6> {
    /// Return a core with `ARMv6` unaligned word and halfword accesses (`CP15 c1` bit `U`)
    /// enabled or disabled (ADR-0072 §2.4, U-5404).
    #[must_use]
    pub const fn with_unaligned(mut self, unaligned: bool) -> Self {
        self.extra.unaligned = unaligned;
        self
    }

    /// Enable or disable `ARMv6` unaligned word and halfword accesses (`CP15 c1` bit `U`).
    pub const fn set_unaligned(&mut self, unaligned: bool) {
        self.extra.unaligned = unaligned;
    }

    /// Whether `ARMv6` unaligned word and halfword accesses (`CP15 c1` bit `U`) are enabled.
    #[must_use]
    pub const fn unaligned(&self) -> bool {
        self.extra.unaligned
    }
}
