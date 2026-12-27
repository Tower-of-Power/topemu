// SPDX-License-Identifier: MPL-2.0
use core::marker::PhantomData;

use top_state::{MemBlock, Pod, StateError, Stateful};

use crate::{
    AccessKind, Direction, Lines, Proposal,
    alu::{D, I, LIVE, V},
    bus::Receipt,
    decode::{CMOS_65SC02, CMOS_65SC02_BITOPS, Mode, NMOS, Op, RICOH, Tail},
};

pub(crate) mod sealed {
    use crate::decode::{Mode, Op};

    pub trait Sealed {
        const OPCODES: [(Op, Mode); 256];
        const CMOS: bool = false;
        const NMI: bool = true;
        const HOLD_CHANGES_UNSTABLE_STORE: bool = true;
        const KEEP_STATUS_PUSH_NMI: bool = true;
    }
}

/// A static CPU profile with its own address, pin and instruction behavior.
///
/// The NMOS profiles use the §10 rules for line sampling and interrupt
/// acceptance during a hold. The Lynx `65SC02` profiles (`M65sc02` and
/// `M65sc02BitOps`) allow pre-grant holds on both reads and writes and select
/// level `IRQ` at the completed opcode fetch. SALLY accepts holds on every
/// cycle and applies the interrupt and unstable-store rules in §1.
pub trait Profile: sealed::Sealed {
    /// Stable profile identity stored and checked in CPU snapshots.
    const ID: u8;
    /// Mask applied to the address driven on the board pins.
    const ADDRESS_MASK: u16;
    /// Whether the D flag selects decimal arithmetic.
    const DECIMAL: bool;
    /// Whether IRQ (and, when enabled, NMI) inputs are connected.
    const INTERRUPTS: bool;
    /// Whether the SO input is connected.
    const SO: bool;
    /// Whether the CPU drives a physical SYNC output.
    const SYNC: bool;
    /// Whether write proposals are eligible for a pre-grant hold.
    const HOLD_WRITES: bool;
    /// Profile constant for the unstable ANE and LXA instructions.
    const UNSTABLE_MAGIC: u8;
}

macro_rules! profile {
    ($name:ident, $id:literal, $table:ident, $mask:literal, $decimal:literal, $interrupts:literal, $so:literal, $sync:literal) => {
        pub struct $name;
        impl sealed::Sealed for $name {
            const OPCODES: [(Op, Mode); 256] = $table;
        }
        impl Profile for $name {
            const ID: u8 = $id;
            const ADDRESS_MASK: u16 = $mask;
            const DECIMAL: bool = $decimal;
            const INTERRUPTS: bool = $interrupts;
            const SO: bool = $so;
            const SYNC: bool = $sync;
            const HOLD_WRITES: bool = false;
            const UNSTABLE_MAGIC: u8 = 0xee;
        }
    };
}

macro_rules! cmos_profile {
    ($name:ident, $id:literal, $table:ident) => {
        pub struct $name;
        impl sealed::Sealed for $name {
            const OPCODES: [(Op, Mode); 256] = $table;
            const CMOS: bool = true;
            const NMI: bool = false;
        }
        impl Profile for $name {
            const ID: u8 = $id;
            const ADDRESS_MASK: u16 = 0xffff;
            const DECIMAL: bool = true;
            const INTERRUPTS: bool = true;
            const SO: bool = false;
            const SYNC: bool = false;
            const HOLD_WRITES: bool = true;
            const UNSTABLE_MAGIC: u8 = 0xee;
        }
    };
}

profile!(M6502, 1, NMOS, 0xffff, true, true, true, true);
profile!(M6507, 2, NMOS, 0x1fff, true, false, false, false);
profile!(Rp2a03, 3, RICOH, 0xffff, false, true, false, false);
profile!(Rp2a07, 4, RICOH, 0xffff, false, true, false, false);
cmos_profile!(M65sc02, 5, CMOS_65SC02);
cmos_profile!(M65sc02BitOps, 6, CMOS_65SC02_BITOPS);

/// Atari 6502C SALLY, an NMOS 6502 with whole-cycle `/HALT` support.
pub struct Sally;

impl sealed::Sealed for Sally {
    const OPCODES: [(Op, Mode); 256] = NMOS;
    const HOLD_CHANGES_UNSTABLE_STORE: bool = false;
    const KEEP_STATUS_PUSH_NMI: bool = false;
}

impl Profile for Sally {
    const ID: u8 = 7;
    const ADDRESS_MASK: u16 = 0xffff;
    const DECIMAL: bool = true;
    const INTERRUPTS: bool = true;
    const SO: bool = false;
    const SYNC: bool = true;
    const HOLD_WRITES: bool = true;
    const UNSTABLE_MAGIC: u8 = 0xee;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Pod)]
pub struct Registers {
    #[id(1)]
    pub pc: u16,
    #[id(2)]
    pub a: u8,
    #[id(3)]
    pub x: u8,
    #[id(4)]
    pub y: u8,
    #[id(5)]
    pub s: u8,
    /// The six live flags. Bits 4 and 5 are only synthesized on a push.
    #[id(6)]
    pub p: u8,
}

impl Registers {
    /// An explicit zero seed for synthetic tests or a board whose power-on
    /// profile specifies these values. The board supplies its initial PC.
    pub const ZERO: Self = Self {
        pc: 0,
        a: 0,
        x: 0,
        y: 0,
        s: 0,
        p: 0,
    };
}

/// A register a debugger can write between instructions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugRegister {
    Pc,
    A,
    X,
    Y,
    S,
    P,
}

impl DebugRegister {
    /// The value a poke stores, after the masking the register applies.
    ///
    /// # Errors
    /// `InvalidTarget` when `value` does not fit the register.
    pub fn masked(self, value: u32) -> Result<u16, DebugPokeError> {
        let wide = u16::try_from(value).map_err(|_| DebugPokeError::InvalidTarget)?;
        match self {
            Self::Pc => Ok(wide),
            Self::P => u8::try_from(wide)
                .map(|p| u16::from(p & LIVE))
                .map_err(|_| DebugPokeError::InvalidTarget),
            _ => u8::try_from(wide)
                .map(u16::from)
                .map_err(|_| DebugPokeError::InvalidTarget),
        }
    }
}

/// Why a register poke was refused. A refusal changes nothing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugPokeError {
    /// The CPU is not between two instructions.
    Unavailable,
    /// The value does not fit the register.
    InvalidTarget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Pod)]
#[repr(u8)]
enum Phase {
    Fetch = 0,
    Operand = 1,
    ZpIndex = 2,
    AbsoluteHigh = 3,
    PointerLow = 4,
    PointerHigh = 5,
    IndexDummy = 6,
    Data = 7,
    OldWrite = 8,
    NewWrite = 9,
    Store = 10,
    Implied = 11,
    BranchDummy = 12,
    BranchFix = 13,
    IndirectLow = 14,
    IndirectHigh = 15,
    StackDummy = 16,
    PushHigh = 17,
    PushLow = 18,
    PushStatus = 19,
    PushValue = 20,
    PullStatus = 21,
    PullLow = 22,
    PullHigh = 23,
    PullValue = 24,
    RtsDummy = 25,
    EntryDummy = 26,
    ResetStack = 27,
    VectorLow = 28,
    VectorHigh = 29,
    JamPc = 30,
    JamFirst = 31,
    JamLowFirst = 32,
    JamLowSecond = 33,
    Jammed = 34,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Pod)]
#[repr(u8)]
enum Entry {
    None = 0,
    Irq = 1,
    Nmi = 2,
    Brk = 3,
    Reset = 4,
}

impl Entry {
    fn merge_polls(self, next: Self) -> Self {
        match (self, next) {
            (Self::Nmi, _) | (_, Self::Nmi) => Self::Nmi,
            (Self::Irq, _) | (_, Self::Irq) => Self::Irq,
            _ => Self::None,
        }
    }
}

/// CPU half of the canonical cut. A board saves its clock, arbitration
/// state and any published ready marker alongside these scalars.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Pod)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent pin and continuation latches"
)]
pub struct Snapshot {
    #[id(1)]
    profile: u8,
    #[id(2)]
    registers: Registers,
    #[id(3)]
    phase: Phase,
    #[id(4)]
    entry: Entry,
    #[id(5)]
    pub(crate) id: u64,
    #[id(6)]
    opcode: u8,
    #[id(7)]
    zp: u8,
    #[id(8)]
    base: u16,
    #[id(9)]
    effective: u16,
    #[id(10)]
    low: u8,
    #[id(11)]
    data: u8,
    #[id(12)]
    rmw_result: u8,
    #[id(13)]
    vector: u16,
    #[id(14)]
    reset_reads: u8,
    #[id(15)]
    previous_poll: Entry,
    #[id(16)]
    branch_poll: Entry,
    #[id(17)]
    nmi_low: bool,
    #[id(18)]
    nmi_pending: bool,
    #[id(19)]
    so_low: bool,
    #[id(20)]
    indexed_dummy_held: bool,
    #[id(21)]
    reset_low: bool,
    #[id(22)]
    reset_pending: bool,
    #[id(23)]
    pub(crate) receipt: Option<Receipt>,
    #[id(24)]
    held: bool,
}

impl Snapshot {
    fn fresh(profile: u8, registers: Registers) -> Self {
        Self {
            profile,
            registers,
            phase: Phase::Fetch,
            entry: Entry::None,
            id: 0,
            opcode: 0,
            zp: 0,
            base: 0,
            effective: 0,
            low: 0,
            data: 0,
            rmw_result: 0,
            vector: 0,
            reset_reads: 0,
            previous_poll: Entry::None,
            branch_poll: Entry::None,
            nmi_low: false,
            nmi_pending: false,
            so_low: false,
            indexed_dummy_held: false,
            reset_low: false,
            reset_pending: false,
            receipt: None,
            held: false,
        }
    }

    fn valid_entry_phase<P: Profile>(&self) -> bool {
        #[allow(clippy::enum_glob_use)]
        use Phase::*;
        let has_nmi = P::INTERRUPTS && P::NMI;
        match self.entry {
            Entry::Reset => match self.phase {
                Fetch | EntryDummy => true,
                ResetStack => self.reset_reads < 3 && self.vector == 0xfffc,
                VectorLow | VectorHigh => self.vector == 0xfffc,
                _ => false,
            },
            Entry::Irq | Entry::Nmi | Entry::Brk => {
                if !has_nmi && self.entry == Entry::Nmi {
                    return false;
                }
                match self.phase {
                    Fetch => self.entry != Entry::Brk,
                    EntryDummy | PushHigh | PushLow => true,
                    PushStatus | VectorLow | VectorHigh => {
                        if has_nmi {
                            matches!(self.vector, 0xfffa | 0xfffe)
                        } else {
                            self.vector == 0xfffe
                        }
                    }
                    _ => false,
                }
            }
            Entry::None => false,
        }
    }

    fn valid_phase<P: Profile>(&self) -> bool {
        #[allow(clippy::enum_glob_use)]
        use Phase::*;
        if self.entry != Entry::None {
            return self.valid_entry_phase::<P>();
        }
        let (op, mode) = P::OPCODES[usize::from(self.opcode)];
        let memory = matches!(
            mode,
            Mode::Zero
                | Mode::ZeroX
                | Mode::ZeroY
                | Mode::Absolute
                | Mode::AbsoluteX
                | Mode::AbsoluteY
                | Mode::IndirectX
                | Mode::IndirectY
                | Mode::ZeroIndirect
        ) && !matches!(op, Op::Jmp | Op::Jsr);
        match self.phase {
            Fetch => true,
            Operand => !matches!(mode, Mode::Implied | Mode::Accumulator),
            AbsoluteHigh => matches!(
                mode,
                Mode::Absolute
                    | Mode::AbsoluteX
                    | Mode::AbsoluteY
                    | Mode::Indirect
                    | Mode::IndirectAbsoluteX
                    | Mode::ZeroRelative
            ),
            ZpIndex => matches!(
                mode,
                Mode::ZeroX | Mode::ZeroY | Mode::IndirectX | Mode::ZeroRelative
            ),
            PointerLow | PointerHigh => {
                matches!(mode, Mode::IndirectX | Mode::IndirectY | Mode::ZeroIndirect)
            }
            IndexDummy => self.valid_index_dummy::<P>(op, mode),
            Data => (memory && op.tail() != Tail::Store) || mode == Mode::ZeroRelative,
            OldWrite | NewWrite => memory && op.tail() == Tail::Modify,
            Store => {
                memory
                    && op.tail() == Tail::Store
                    && (!self.indexed_dummy_held || op.unstable_store())
            }
            Implied => {
                matches!(mode, Mode::Implied | Mode::Accumulator)
                    && !matches!(op, Op::Brk | Op::Jam | Op::Nop1)
            }
            BranchDummy | BranchFix => matches!(mode, Mode::Relative | Mode::ZeroRelative),
            IndirectLow | IndirectHigh => matches!(mode, Mode::Indirect | Mode::IndirectAbsoluteX),
            StackDummy => matches!(
                op,
                Op::Jsr | Op::Pla | Op::Plp | Op::Plx | Op::Ply | Op::Rti | Op::Rts
            ),
            PushHigh | PushLow => op == Op::Jsr,
            PushValue => matches!(op, Op::Pha | Op::Php | Op::Phx | Op::Phy),
            PullStatus => op == Op::Rti,
            PullLow | PullHigh => matches!(op, Op::Rti | Op::Rts),
            PullValue => matches!(op, Op::Pla | Op::Plp | Op::Plx | Op::Ply),
            RtsDummy => {
                op == Op::Rts
                    || (P::CMOS
                        && op == Op::Nop5c
                        && self.reset_reads < 4
                        && self.effective == 0xffff)
                    || (P::CMOS
                        && matches!(op, Op::Adc | Op::Sbc)
                        && P::DECIMAL
                        && self.registers.test(D))
            }
            JamPc | JamFirst | JamLowFirst | JamLowSecond | Jammed => op == Op::Jam,
            PushStatus | EntryDummy | ResetStack | VectorLow | VectorHigh => false,
        }
    }

    fn valid_index_dummy<P: Profile>(&self, op: Op, mode: Mode) -> bool {
        if P::CMOS {
            !self.indexed_dummy_held
                && ((matches!(mode, Mode::AbsoluteX | Mode::AbsoluteY | Mode::IndirectY)
                    && (op.tail() == Tail::Store || matches!(op, Op::Inc | Op::Dec)))
                    || (op == Op::Jmp && matches!(mode, Mode::Indirect | Mode::IndirectAbsoluteX))
                    || (op == Op::Nop && mode == Mode::Absolute))
        } else {
            matches!(mode, Mode::AbsoluteX | Mode::AbsoluteY | Mode::IndirectY)
                && (!self.indexed_dummy_held || op.unstable_store())
        }
    }
}

/// A cycle-resumable CPU with a statically selected chip profile.
///
/// # Board protocol
///
/// 1. Call [`Cpu::proposal`] to inspect the pending access before arbitration.
/// 2. Call [`Cpu::hold`] for each denied attempt of a hold-eligible proposal.
///    Arbitration can also grant immediately. A hold can change the driven
///    pins while preserving the proposal identity.
/// 3. Call [`Cpu::grant`] at the winning board edge with that request identity.
///    If an edge is open, call [`Cpu::reissue`] when its timing becomes known.
/// 4. Call [`Cpu::sample`] and [`Cpu::effect`] in board-time order at their
///    scheduled edges. Call [`Cpu::complete`] at the end edge, then return to
///    [`Cpu::proposal`] for the next access.
///
/// For SALLY, deny any proposal when `/HALT` is low at the cycle boundary.
/// Otherwise deny for RDY only when [`Proposal::would_read_now`] is true.
/// During `/HALT` the board releases the CPU bus pins and generates no CPU
/// strobe. Pass the line sample to `hold` on each denied cycle.
///
/// [`Cpu::reset`] may be called at any time. After reset acceptance, finish
/// any occupied cycle and advance board time until the CPU can propose the
/// reset fetch.
pub struct Cpu<P: Profile> {
    pub(crate) state: Snapshot,
    profile: PhantomData<P>,
}

impl Cpu<Sally> {
    /// Request identity and driven pins for a board that needs no access
    /// classification. Every SALLY read is eligible for an RDY hold.
    #[inline]
    #[must_use]
    pub fn proposed_pins(&self) -> Option<(u64, u16, Direction)> {
        let s = &self.state;
        if !self.offers(s.id) {
            return None;
        }
        // These phases always read PC, even on a discarded opcode fetch.
        // SALLY drives all sixteen bits and only IndexDummy can redirect pins.
        if matches!(
            s.phase,
            Phase::Fetch
                | Phase::Operand
                | Phase::AbsoluteHigh
                | Phase::Implied
                | Phase::BranchDummy
        ) {
            return Some((s.id, s.registers.pc, Direction::Read));
        }
        let (address, direction, _) = self.request_access();
        Some((s.id, self.driven_address(address), direction))
    }
}

impl<P: Profile> Cpu<P> {
    /// Start at an instruction boundary with inactive input lines.
    /// For cold entry supply board-selected power-on values, then assert reset.
    #[must_use]
    pub fn new(mut registers: Registers) -> Self {
        registers.p &= LIVE;
        Self {
            state: Snapshot::fresh(P::ID, registers),
            profile: PhantomData,
        }
    }

    #[must_use]
    pub fn registers(&self) -> Registers {
        self.state.registers
    }

    #[must_use]
    pub fn at_instruction_boundary(&self) -> bool {
        self.state.phase == Phase::Fetch
            && self.state.receipt.is_none()
            && !self.state.reset_low
            && self.state.entry == Entry::None
    }

    /// Whether a completion is part of an instruction rather than reset or
    /// hardware interrupt entry. BRK, including its vector, is an instruction.
    #[must_use]
    pub fn debug_completing_instruction(&self) -> bool {
        matches!(self.state.entry, Entry::None | Entry::Brk)
    }

    /// Whether the next cycle completion is the return of an RTS or RTI.
    #[must_use]
    pub fn debug_completing_return(&self) -> bool {
        matches!(
            (self.state.phase, self.instruction().0),
            (Phase::RtsDummy, Op::Rts) | (Phase::PullHigh, Op::Rti)
        )
    }

    /// Whether completing this cycle retires RTI, rather than RTS.
    #[must_use]
    pub fn debug_completing_rti(&self) -> bool {
        self.state.phase == Phase::PullHigh && self.instruction().0 == Op::Rti
    }

    /// Whether the current data strobe uses an indexed effective address.
    #[must_use]
    pub fn debug_indexed_data(&self) -> bool {
        matches!(
            self.state.phase,
            Phase::Data | Phase::OldWrite | Phase::NewWrite | Phase::Store
        ) && matches!(
            self.instruction().1,
            Mode::ZeroX
                | Mode::ZeroY
                | Mode::AbsoluteX
                | Mode::AbsoluteY
                | Mode::IndirectX
                | Mode::IndirectY
        )
    }

    /// Whether the microsequence is at the next opcode or interrupt dispatch.
    #[must_use]
    pub fn debug_at_dispatch(&self) -> bool {
        self.state.phase == Phase::Fetch
    }

    /// Whether an NMI edge is already waiting for a poll or vector decision.
    #[must_use]
    pub const fn debug_nmi_pending(&self) -> bool {
        self.state.nmi_pending
    }

    /// Whether this continuation has selected the NMI entry or vector.
    #[must_use]
    pub fn debug_nmi_selected(&self) -> bool {
        self.state.entry == Entry::Nmi
            || matches!(self.state.phase, Phase::VectorLow | Phase::VectorHigh)
                && self.state.vector == 0xfffa
    }

    /// The hardware interrupt vector due to finish at the next completion.
    /// This includes an NMI that redirected an IRQ or BRK.
    #[must_use]
    pub fn debug_interrupt_vector(&self) -> Option<u16> {
        (self.state.phase == Phase::VectorHigh
            && (self.state.vector == 0xfffa || self.state.entry == Entry::Irq))
            .then_some(self.state.vector)
    }

    /// Whether the CPU stands between two instructions: the next opcode fetch is
    /// proposed, or granted and not yet strobed. A debugger may poke the registers
    /// here. An instruction in flight, an interrupt or reset sequence and a jam are
    /// outside this state, because their latches derive from the registers.
    #[must_use]
    pub fn debug_between_instructions(&self) -> bool {
        self.state.phase == Phase::Fetch
            && self.state.entry == Entry::None
            && !self.state.reset_low
            && !self.state.reset_pending
    }

    /// The value of one register as a debugger sees it.
    #[must_use]
    pub fn debug_register(&self, register: DebugRegister) -> u16 {
        let r = self.state.registers;
        match register {
            DebugRegister::Pc => r.pc,
            DebugRegister::A => u16::from(r.a),
            DebugRegister::X => u16::from(r.x),
            DebugRegister::Y => u16::from(r.y),
            DebugRegister::S => u16::from(r.s),
            DebugRegister::P => u16::from(r.p),
        }
    }

    /// Write one register between instructions. `P` keeps only the six live
    /// flags, as a pull from the stack does. The opcode fetch, proposed or
    /// granted, reads its address from `PC` when it strobes, so a `PC` poke
    /// redirects it. A board that already announced a granted fetch to an
    /// observer cannot take the announcement back: the observer saw the old
    /// address.
    ///
    /// # Errors
    /// `Unavailable` unless [`Self::debug_between_instructions`], and
    /// `InvalidTarget` for a value wider than the register. Nothing changes on error.
    pub fn debug_poke(
        &mut self,
        register: DebugRegister,
        value: u32,
    ) -> Result<(), DebugPokeError> {
        let wide = u16::try_from(value).map_err(|_| DebugPokeError::InvalidTarget)?;
        let narrow = || u8::try_from(wide).map_err(|_| DebugPokeError::InvalidTarget);
        if !self.debug_between_instructions() {
            return Err(DebugPokeError::Unavailable);
        }
        let r = &mut self.state.registers;
        match register {
            DebugRegister::Pc => r.pc = wide,
            DebugRegister::A => r.a = narrow()?,
            DebugRegister::X => r.x = narrow()?,
            DebugRegister::Y => r.y = narrow()?,
            DebugRegister::S => r.s = narrow()?,
            DebugRegister::P => r.p = narrow()? & LIVE,
        }
        Ok(())
    }

    #[must_use]
    pub fn jammed(&self) -> bool {
        matches!(
            self.state.phase,
            Phase::JamPc
                | Phase::JamFirst
                | Phase::JamLowFirst
                | Phase::JamLowSecond
                | Phase::Jammed
        )
    }

    /// Whether this proposal had a denied arbitration attempt.
    #[must_use]
    pub fn was_held(&self) -> bool {
        self.state.held
    }

    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        self.state
    }

    /// # Errors
    /// The snapshot must describe this exact chip profile and a valid cut.
    pub fn restore(&mut self, snapshot: &Snapshot) -> Result<(), StateError> {
        Self::validate(snapshot, &())?;
        self.load_scalars(snapshot);
        Ok(())
    }

    /// Drive RES. An occupied transaction drains before the CPU issues the
    /// reset fetch. The board advances time while RES remains asserted.
    pub fn reset(&mut self, asserted: bool) {
        if asserted && !self.state.reset_low {
            // U-1404: preserve an occupied cycle and block new proposals through RES.
            self.state.reset_pending = true;
            if self.state.receipt.is_none() {
                self.begin_reset();
            }
        }
        self.state.reset_low = asserted;
    }

    #[must_use]
    pub fn proposal(&self) -> Option<Proposal> {
        (!self.state.reset_low && self.state.receipt.is_none()).then(|| self.current_request())
    }

    /// Whether [`Self::proposal`] would offer request `id`, without building it.
    pub(crate) fn offers(&self, id: u64) -> bool {
        !self.state.reset_low && self.state.receipt.is_none() && self.state.id == id
    }

    fn instruction(&self) -> (Op, Mode) {
        P::OPCODES[usize::from(self.state.opcode)]
    }

    fn stack(&self) -> u16 {
        0x100 | u16::from(self.state.registers.s)
    }

    fn store(&self, op: Op) -> (u16, u8) {
        let r = self.state.registers;
        let mut address = self.state.effective;
        let raw = match op {
            Op::Sta => r.a,
            Op::Stx | Op::Shx => r.x,
            Op::Sty | Op::Shy => r.y,
            Op::Stz => 0,
            Op::Sax | Op::Sha | Op::Tas => r.a & r.x,
            _ => unreachable!("store operation"),
        };
        if !op.unstable_store() {
            return (address, raw);
        }
        let masked = raw & ((self.state.base >> 8) as u8).wrapping_add(1);
        if crosses(self.state.base, address) {
            address = word(address.to_le_bytes()[0], masked);
        }
        (
            address,
            if self.state.indexed_dummy_held {
                raw
            } else {
                masked
            },
        )
    }

    fn index_dummy_address(&self, op: Op, mode: Mode) -> u16 {
        let s = &self.state;
        if P::CMOS {
            match (op, mode) {
                (Op::Jmp, Mode::Indirect) => wrong_page(s.base, s.base.wrapping_add(1)),
                (Op::Jmp, Mode::IndirectAbsoluteX) => s.registers.pc.wrapping_sub(2),
                _ => s.registers.pc.wrapping_sub(1),
            }
        } else {
            wrong_page(s.base, s.effective)
        }
    }

    fn indirect_address(&self, mode: Mode, high: bool) -> u16 {
        let s = &self.state;
        match (mode, high) {
            (Mode::IndirectAbsoluteX, false) => s.effective,
            (Mode::IndirectAbsoluteX, true) => s.effective.wrapping_add(1),
            (_, false) => s.base,
            (_, true) if P::CMOS => s.base.wrapping_add(1),
            (_, true) => wrong_page(s.base, s.base.wrapping_add(1)),
        }
    }

    fn push_value(&self, op: Op) -> u8 {
        let r = self.state.registers;
        match op {
            Op::Pha => r.a,
            Op::Phx => r.x,
            Op::Phy => r.y,
            _ => r.p | 0x30,
        }
    }

    #[inline]
    pub(crate) fn request_access(&self) -> (u16, Direction, AccessKind) {
        use AccessKind as K;
        #[allow(clippy::enum_glob_use)]
        use Phase::*;
        let s = &self.state;
        let pc = s.registers.pc;
        let (op, mode) = self.instruction();
        let k = self.stack();
        let read = Direction::Read;
        let nop_kind = |normal| {
            if P::CMOS && matches!(op, Op::Nop | Op::Nop5c) {
                K::DummyRead
            } else {
                normal
            }
        };
        match s.phase {
            Fetch => (
                pc,
                read,
                if s.entry == Entry::None {
                    K::Opcode
                } else {
                    K::DiscardedOpcode
                },
            ),
            Operand | AbsoluteHigh => (pc, read, nop_kind(K::Operand)),
            ZpIndex => (u16::from(s.zp), read, K::DummyRead),
            PointerLow => (u16::from(s.zp), read, K::DataRead),
            PointerHigh => (u16::from(s.zp.wrapping_add(1)), read, K::DataRead),
            IndexDummy => (self.index_dummy_address(op, mode), read, K::DummyRead),
            Data => (s.effective, read, nop_kind(K::DataRead)),
            OldWrite if P::CMOS => (s.effective, read, K::DummyRead),
            OldWrite => (s.effective, Direction::Write(s.data), K::DummyWrite),
            NewWrite => (s.effective, Direction::Write(s.rmw_result), K::DataWrite),
            Store => {
                let (address, data) = self.store(op);
                (address, Direction::Write(data), K::DataWrite)
            }
            Implied | BranchDummy | EntryDummy | JamPc => (pc, read, K::DummyRead),
            BranchFix => (
                if mode == Mode::ZeroRelative {
                    pc
                } else {
                    wrong_page(pc, s.effective)
                },
                read,
                K::DummyRead,
            ),
            IndirectLow => (self.indirect_address(mode, false), read, K::DataRead),
            IndirectHigh => (self.indirect_address(mode, true), read, K::DataRead),
            StackDummy | ResetStack => (k, read, K::DummyRead),
            PushHigh => (k, Direction::Write((pc >> 8) as u8), K::StackPush),
            PushLow => (k, Direction::Write(pc.to_le_bytes()[0]), K::StackPush),
            PushStatus => (
                k,
                Direction::Write(s.registers.p | if s.entry == Entry::Brk { 0x30 } else { 0x20 }),
                K::StackPush,
            ),
            PushValue => (k, Direction::Write(self.push_value(op)), K::StackPush),
            PullStatus | PullLow | PullHigh | PullValue => (k, read, K::StackPull),
            RtsDummy => (s.effective, read, K::DummyRead),
            VectorLow => (s.vector, read, K::Vector),
            VectorHigh => (s.vector + 1, read, K::Vector),
            JamFirst | Jammed => (0xffff, read, K::DummyRead),
            JamLowFirst | JamLowSecond => (0xfffe, read, K::DummyRead),
        }
    }

    #[inline]
    pub(crate) fn driven_address(&self, logical_address: u16) -> u16 {
        let s = &self.state;
        let pins = if s.phase == Phase::IndexDummy && s.indexed_dummy_held {
            self.store(self.instruction().0).0
        } else {
            logical_address
        };
        pins & P::ADDRESS_MASK
    }

    pub(crate) fn current_request(&self) -> Proposal {
        let s = &self.state;
        let (logical_address, direction, kind) = self.request_access();
        let logical_sync = matches!(kind, AccessKind::Opcode | AccessKind::DiscardedOpcode);
        Proposal {
            id: s.id,
            logical_address,
            pin_address: self.driven_address(logical_address),
            direction,
            kind,
            logical_sync,
            pin_sync: P::SYNC.then_some(logical_sync),
            hold_eligible: P::HOLD_WRITES || direction == Direction::Read,
        }
    }

    fn begin_reset(&mut self) {
        let s = &mut self.state;
        *s = Snapshot {
            entry: Entry::Reset,
            id: s.id.wrapping_add(1),
            reset_low: s.reset_low,
            nmi_low: s.nmi_low,
            so_low: s.so_low,
            ..Snapshot::fresh(P::ID, s.registers)
        };
    }

    fn sample_lines(&mut self, lines: Lines) {
        let s = &mut self.state;
        if P::INTERRUPTS && P::NMI {
            s.nmi_pending |= !s.nmi_low && lines.nmi_low;
            s.nmi_low = lines.nmi_low;
        }
        if P::SO {
            // U-1405: apply the edge at completion or hold before any instruction update to V.
            if !s.so_low && lines.so_low {
                s.registers.set(V, true);
            }
            s.so_low = lines.so_low;
        }
    }

    pub(crate) fn on_hold(&mut self, lines: Lines) {
        self.state.held = true;
        if P::HOLD_CHANGES_UNSTABLE_STORE
            && self.state.phase == Phase::IndexDummy
            && self.instruction().0.unstable_store()
        {
            self.state.indexed_dummy_held = true;
        }
        // Latch NMI edges without advancing the poll pipeline. The next
        // completed cycle sees the pending edge and samples the live IRQ.
        self.sample_lines(lines);
    }

    fn poll(&self, lines: Lines) -> Entry {
        if P::INTERRUPTS && P::NMI && self.state.nmi_pending {
            Entry::Nmi
        } else if P::INTERRUPTS && lines.irq_low && !self.state.registers.test(I) {
            Entry::Irq
        } else {
            Entry::None
        }
    }

    fn finish(s: &mut Snapshot, poll: Entry) -> Phase {
        s.entry = poll;
        if poll == Entry::Nmi {
            s.nmi_pending = false;
        }
        if P::CMOS {
            s.previous_poll = Entry::None;
        }
        s.indexed_dummy_held = false;
        s.branch_poll = Entry::None;
        Phase::Fetch
    }

    fn tail(op: Op) -> Phase {
        match op.tail() {
            Tail::Store => Phase::Store,
            Tail::Read | Tail::Modify => Phase::Data,
        }
    }

    fn indexed(s: &mut Snapshot, op: Op, index: u8) -> Phase {
        s.effective = s.base.wrapping_add(u16::from(index));
        if P::CMOS {
            if op.tail() == Tail::Store || matches!(op, Op::Inc | Op::Dec) {
                Phase::IndexDummy
            } else {
                Self::tail(op)
            }
        } else if op.tail() != Tail::Read || crosses(s.base, s.effective) {
            Phase::IndexDummy
        } else {
            Phase::Data
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "keep the phase transition table in one match"
    )]
    #[allow(clippy::inline_always)] // Called per bus cycle by `complete`, which every board loop inlines.
    #[inline(always)]
    pub(crate) fn advance(&mut self, data: u8, lines: Lines) {
        #[allow(clippy::enum_glob_use)]
        use Phase::*;
        self.sample_lines(lines);
        // Keep the sample from the preceding cycle on NMOS, or from the
        // completed opcode fetch on CMOS 65SC02. Both keep old I for CLI,
        // SEI and PLP, which update P in their final cycle.
        let poll = self.poll(lines);
        let previous = self.state.previous_poll;
        let (op, mode) = self.instruction();
        let s = &mut self.state;
        let r = &mut s.registers;
        s.id = s.id.wrapping_add(1);
        s.held = false;
        if !P::CMOS {
            s.previous_poll = poll;
        }
        s.phase = match s.phase {
            Fetch if s.entry != Entry::None => EntryDummy,
            Fetch => {
                s.opcode = data;
                r.pc = r.pc.wrapping_add(1);
                match P::OPCODES[usize::from(data)] {
                    (Op::Nop1, _) => Self::finish(s, Entry::None),
                    (Op::Brk, _) => {
                        if P::CMOS {
                            s.previous_poll = poll;
                        }
                        s.entry = Entry::Brk;
                        EntryDummy
                    }
                    (Op::Jam, _) => JamPc,
                    (_, Mode::Implied | Mode::Accumulator) => {
                        if P::CMOS {
                            s.previous_poll = poll;
                        }
                        Implied
                    }
                    _ => {
                        if P::CMOS {
                            s.previous_poll = poll;
                        }
                        Operand
                    }
                }
            }
            Operand => {
                r.pc = r.pc.wrapping_add(1);
                match (op, mode) {
                    (_, Mode::Immediate) => {
                        if P::CMOS && matches!(op, Op::Adc | Op::Sbc) && P::DECIMAL && r.test(D) {
                            s.data = data;
                            s.effective = if op == Op::Adc { 0x007f } else { 0x0000 };
                            RtsDummy
                        } else {
                            r.read(op, data, P::DECIMAL, P::CMOS, P::UNSTABLE_MAGIC);
                            Self::finish(s, previous)
                        }
                    }
                    (_, Mode::Relative) => {
                        if r.branch(op) {
                            if !P::CMOS {
                                s.branch_poll = previous;
                            }
                            s.effective =
                                r.pc.wrapping_add_signed(i16::from(i8::from_ne_bytes([data])));
                            BranchDummy
                        } else {
                            Self::finish(s, previous)
                        }
                    }
                    (Op::Jsr, _) => {
                        s.low = data;
                        StackDummy
                    }
                    (_, Mode::Zero) => {
                        s.effective = u16::from(data);
                        Self::tail(op)
                    }
                    (_, Mode::ZeroRelative) => {
                        s.zp = data;
                        s.effective = u16::from(data);
                        Data
                    }
                    (_, Mode::ZeroX | Mode::ZeroY | Mode::IndirectX) => {
                        s.zp = data;
                        ZpIndex
                    }
                    (_, Mode::IndirectY | Mode::ZeroIndirect) => {
                        s.zp = data;
                        PointerLow
                    }
                    _ => {
                        s.low = data;
                        AbsoluteHigh
                    }
                }
            }
            ZpIndex if mode == Mode::ZeroRelative => AbsoluteHigh,
            ZpIndex => {
                let index = if mode == Mode::ZeroY { r.y } else { r.x };
                s.zp = s.zp.wrapping_add(index);
                if mode == Mode::IndirectX {
                    PointerLow
                } else {
                    s.effective = u16::from(s.zp);
                    Self::tail(op)
                }
            }
            PointerLow => {
                s.low = data;
                PointerHigh
            }
            AbsoluteHigh if mode == Mode::ZeroRelative => {
                r.pc = r.pc.wrapping_add(1);
                if Registers::bit_branch(op, s.data) {
                    s.effective =
                        r.pc.wrapping_add_signed(i16::from(i8::from_ne_bytes([data])));
                    BranchDummy
                } else {
                    Self::finish(s, previous)
                }
            }
            PointerHigh | AbsoluteHigh => {
                s.base = word(s.low, data);
                if s.phase == AbsoluteHigh {
                    r.pc = r.pc.wrapping_add(1);
                }
                match (op, mode) {
                    (Op::Jmp, Mode::Indirect) => IndirectLow,
                    (Op::Jmp, Mode::IndirectAbsoluteX) => {
                        s.effective = s.base.wrapping_add(u16::from(r.x));
                        IndexDummy
                    }
                    (Op::Jmp | Op::Jsr, _) => {
                        r.pc = s.base;
                        Self::finish(s, previous)
                    }
                    (Op::Nop, Mode::Absolute) if P::CMOS => IndexDummy,
                    (Op::Nop5c, _) => {
                        s.effective = 0xff00 | u16::from(s.low);
                        s.reset_reads = 0;
                        Data
                    }
                    (_, Mode::AbsoluteX) => {
                        let index = r.x;
                        Self::indexed(s, op, index)
                    }
                    (_, Mode::AbsoluteY | Mode::IndirectY) => {
                        let index = r.y;
                        Self::indexed(s, op, index)
                    }
                    _ => {
                        s.effective = s.base;
                        Self::tail(op)
                    }
                }
            }
            IndexDummy if P::CMOS => match (op, mode) {
                (Op::Nop, Mode::Absolute) => Self::finish(s, previous),
                (Op::Jmp, Mode::Indirect) => IndirectHigh,
                (Op::Jmp, Mode::IndirectAbsoluteX) => IndirectLow,
                _ => Self::tail(op),
            },
            IndexDummy => Self::tail(op),
            Data if mode == Mode::ZeroRelative => {
                s.data = data;
                ZpIndex
            }
            Data if op == Op::Nop5c => {
                s.effective = 0xffff;
                s.reset_reads = 0;
                RtsDummy
            }
            Data if op.tail() == Tail::Modify => {
                s.data = data;
                OldWrite
            }
            Data if P::CMOS && matches!(op, Op::Adc | Op::Sbc) && P::DECIMAL && r.test(D) => {
                s.data = data;
                RtsDummy
            }
            Data => {
                r.read(op, data, P::DECIMAL, P::CMOS, P::UNSTABLE_MAGIC);
                Self::finish(s, previous)
            }
            OldWrite => {
                s.rmw_result = r.modified(op, s.data);
                NewWrite
            }
            NewWrite => {
                r.modify(op, s.data, s.rmw_result, P::DECIMAL, P::CMOS);
                Self::finish(s, previous)
            }
            Store => {
                if op == Op::Tas {
                    r.s = r.a & r.x;
                }
                Self::finish(s, previous)
            }
            Implied => match op {
                Op::Pha | Op::Php | Op::Phx | Op::Phy => PushValue,
                Op::Pla | Op::Plp | Op::Plx | Op::Ply | Op::Rti | Op::Rts => StackDummy,
                _ => {
                    if mode == Mode::Accumulator {
                        let old = r.a;
                        r.a = r.modified(op, old);
                        r.modify(op, old, r.a, P::DECIMAL, P::CMOS);
                    } else {
                        r.implied(op);
                    }
                    Self::finish(s, previous)
                }
            },
            BranchDummy if crosses(r.pc, s.effective) => {
                if !P::CMOS {
                    s.branch_poll = s.branch_poll.merge_polls(poll);
                }
                BranchFix
            }
            BranchDummy | BranchFix => {
                r.pc = s.effective;
                Self::finish(s, if P::CMOS { previous } else { s.branch_poll })
            }
            IndirectLow => {
                s.low = data;
                if P::CMOS && mode == Mode::Indirect {
                    IndexDummy
                } else {
                    IndirectHigh
                }
            }
            IndirectHigh => {
                r.pc = word(s.low, data);
                Self::finish(s, previous)
            }
            StackDummy if op == Op::Jsr => PushHigh,
            StackDummy => {
                r.s = r.s.wrapping_add(1);
                match op {
                    Op::Rti => PullStatus,
                    Op::Rts => PullLow,
                    _ => PullValue,
                }
            }
            PushHigh | PushLow | PushStatus | PushValue => {
                r.s = r.s.wrapping_sub(1);
                match s.phase {
                    PushHigh => PushLow,
                    PushLow if s.entry == Entry::None => AbsoluteHigh,
                    PushLow => {
                        if P::INTERRUPTS && P::NMI && s.entry != Entry::Nmi && s.nmi_pending {
                            s.vector = 0xfffa;
                            s.nmi_pending = false;
                        } else {
                            s.vector = if s.entry == Entry::Nmi {
                                0xfffa
                            } else {
                                0xfffe
                            };
                        }
                        PushStatus
                    }
                    PushStatus => {
                        if !P::KEEP_STATUS_PUSH_NMI && s.vector == 0xfffe {
                            // Cycle 4 left IRQ/BRK selected. An edge first
                            // sampled on the status push is lost (U-1902).
                            s.nmi_pending = false;
                        }
                        if P::CMOS {
                            r.set(D, false);
                            r.set(I, true);
                        }
                        VectorLow
                    }
                    _ => Self::finish(s, previous),
                }
            }
            PullStatus => {
                r.p = data & LIVE;
                r.s = r.s.wrapping_add(1);
                PullLow
            }
            PullLow => {
                s.low = data;
                r.s = r.s.wrapping_add(1);
                PullHigh
            }
            PullHigh if op == Op::Rts => {
                s.effective = word(s.low, data);
                RtsDummy
            }
            PullHigh => {
                r.pc = word(s.low, data);
                let next = if P::CMOS && P::INTERRUPTS && lines.irq_low && !r.test(I) {
                    Entry::Irq
                } else {
                    previous
                };
                Self::finish(s, next)
            }
            RtsDummy => {
                if P::CMOS && op == Op::Nop5c {
                    s.reset_reads += 1;
                    if s.reset_reads == 4 {
                        s.reset_reads = 0;
                        Self::finish(s, previous)
                    } else {
                        RtsDummy
                    }
                } else if P::CMOS && matches!(op, Op::Adc | Op::Sbc) {
                    r.read(op, s.data, P::DECIMAL, P::CMOS, P::UNSTABLE_MAGIC);
                    Self::finish(s, previous)
                } else {
                    r.pc = s.effective.wrapping_add(1);
                    Self::finish(s, previous)
                }
            }
            PullValue => {
                if op == Op::Plp {
                    r.p = data & LIVE;
                } else {
                    r.read(op, data, P::DECIMAL, P::CMOS, P::UNSTABLE_MAGIC);
                }
                Self::finish(s, previous)
            }
            EntryDummy => {
                if s.entry == Entry::Reset {
                    s.reset_reads = 0;
                    s.vector = 0xfffc;
                    ResetStack
                } else {
                    if s.entry == Entry::Brk {
                        r.pc = r.pc.wrapping_add(1);
                    }
                    PushHigh
                }
            }
            ResetStack => {
                r.s = r.s.wrapping_sub(1);
                s.reset_reads += 1;
                if s.reset_reads == 3 {
                    if P::CMOS {
                        r.set(D, false);
                        r.set(I, true);
                    }
                    VectorLow
                } else {
                    ResetStack
                }
            }
            VectorLow => {
                r.set(I, true);
                s.low = data;
                VectorHigh
            }
            VectorHigh => {
                r.pc = word(s.low, data);
                let next = if P::CMOS && s.entry == Entry::Brk {
                    previous
                } else {
                    Entry::None
                };
                Self::finish(s, next)
            }
            JamPc => JamFirst,
            JamFirst => JamLowFirst,
            JamLowFirst => JamLowSecond,
            JamLowSecond | Jammed => Jammed,
        };
        if self.state.reset_pending {
            // U-1404: keep this cycle's register updates and its once-applied effect.
            self.begin_reset();
        }
    }
}

fn word(low: u8, high: u8) -> u16 {
    u16::from_le_bytes([low, high])
}

fn wrong_page(base: u16, effective: u16) -> u16 {
    (base & 0xff00) | (effective & 0xff)
}

fn crosses(base: u16, effective: u16) -> bool {
    (base ^ effective) & 0xff00 != 0
}

impl<P: Profile> Stateful for Cpu<P> {
    type Scalars = Snapshot;
    type Config = ();
    const CHUNK: [u8; 4] = *b"6502";
    const VERSION: u16 = 1;

    fn config(&self) -> &() {
        &()
    }
    fn save_scalars(&self, out: &mut Snapshot) {
        *out = self.state;
    }
    fn load_scalars(&mut self, src: &Snapshot) {
        self.state = *src;
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}

    fn validate(s: &Snapshot, _config: &()) -> Result<(), StateError> {
        if s.profile != P::ID {
            return Err(StateError::Identity);
        }
        let has_nmi = P::INTERRUPTS && P::NMI;
        if s.registers.p & !LIVE != 0
            || !P::INTERRUPTS && (s.previous_poll != Entry::None || s.branch_poll != Entry::None)
            || !has_nmi
                && (s.nmi_low
                    || s.nmi_pending
                    || s.entry == Entry::Nmi
                    || s.previous_poll == Entry::Nmi
                    || s.branch_poll == Entry::Nmi)
            || !P::SO && s.so_low
            || s.reset_pending && s.receipt.is_none()
            || s.reset_low && s.receipt.is_none() && s.entry != Entry::Reset
            || s.reset_low && s.receipt.is_some() && !s.reset_pending
            || !s.valid_phase::<P>()
            || matches!(s.previous_poll, Entry::Brk | Entry::Reset)
            || matches!(s.branch_poll, Entry::Brk | Entry::Reset)
            || s.branch_poll != Entry::None
                && (P::CMOS || !matches!(s.phase, Phase::BranchDummy | Phase::BranchFix))
            || s.indexed_dummy_held
                && (!P::HOLD_CHANGES_UNSTABLE_STORE
                    || !matches!(s.phase, Phase::IndexDummy | Phase::Store))
            || s.receipt.is_some_and(|receipt| {
                !receipt.timing.valid(receipt.grant)
                    || receipt.data.is_some() && receipt.timing.effect.is_none()
                    || receipt.lines.is_some() && receipt.timing.sample.is_none()
            })
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_rejects_idle_asserted_reset_outside_reset_entry() {
        let mut cpu = Cpu::<M6502>::new(Registers::ZERO);
        let mut snapshot = cpu.snapshot();
        snapshot.reset_low = true;
        assert_eq!(cpu.restore(&snapshot), Err(StateError::InvalidScalar));
    }

    #[test]
    fn snapshot_rejects_asserted_reset_with_an_unmarked_receipt() {
        let mut cpu = Cpu::<M6502>::new(Registers::ZERO);
        let id = cpu.proposal().unwrap().id;
        cpu.grant(id, 0, crate::Timing::timed(0, 0, 1)).unwrap();
        let mut snapshot = cpu.snapshot();
        snapshot.reset_low = true;
        assert_eq!(cpu.restore(&snapshot), Err(StateError::InvalidScalar));
    }

    #[test]
    fn snapshot_rejects_both_interrupt_poll_latches_on_the_6507() {
        let mut cpu = Cpu::<M6507>::new(Registers::ZERO);
        let mut snapshot = cpu.snapshot();
        snapshot.opcode = 0xd0;
        snapshot.phase = Phase::BranchDummy;
        snapshot.previous_poll = Entry::Irq;
        assert_eq!(cpu.restore(&snapshot), Err(StateError::InvalidScalar));
        snapshot.previous_poll = Entry::None;
        snapshot.branch_poll = Entry::Nmi;
        assert_eq!(cpu.restore(&snapshot), Err(StateError::InvalidScalar));
    }

    #[test]
    fn snapshot_rejects_branch_poll_outside_branch_dummy_or_fix() {
        let mut cpu = Cpu::<M6502>::new(Registers::ZERO);
        let mut snapshot = cpu.snapshot();
        snapshot.branch_poll = Entry::Irq;
        assert_eq!(cpu.restore(&snapshot), Err(StateError::InvalidScalar));
    }
}
