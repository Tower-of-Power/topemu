// SPDX-License-Identifier: MPL-2.0
//! Canonical, board-independent continuation state.

use crate::{
    BEHAVIOUR_REV, BusState, Class, Core, ExceptionKind, Halt, InterruptLines, Op, Path, Profile,
    RESET_VECTOR, Space, Width,
    bus::{Transfer, Use},
    cache::{Cache, IMAGE_WORDS},
    decode_as,
    profile::Own,
    psw,
    string::StringWork,
};
use top_state::{StateError, pod_enum, pod_struct};

/// Stable CPU phase identities. The containing board owns the time of the
/// next phase and any matching arbitration record.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Phase {
    #[default]
    Boundary,
    First,
    Tail,
    Prepare,
    Execute,
    Data,
    StringStart,
    String,
    StringSearch,
    StringBoundary,
    Maintenance,
    Fatal,
    Retire,
    DataCommit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Frame {
    pub first: u16,
    pub tail: u16,
    pub form: u16,
    pub graph: u64,
    pub a: u32,
    pub b: u32,
    pub aux: u32,
    pub next_pc: u32,
    pub address: u32,
    pub result: u32,
}

impl Frame {
    /// No instruction in progress. This is the canonical form of an idle frame,
    /// which `Snapshot::valid` checks: fetch and decode write each field before
    /// an execution phase reads it, so no program sees these zeros.
    pub const EMPTY: Self = Self {
        first: 0,
        tail: 0,
        form: 0,
        graph: 0,
        a: 0,
        b: 0,
        aux: 0,
        next_pc: 0,
        address: 0,
        result: 0,
    };
}

/// Stable description of the in-progress instruction and clock countdown.
/// No decoded form exists while either required halfword is outstanding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Continuation {
    pub revision: u16,
    pub phase: Phase,
    pub form: Option<u16>,
    pub graph_digest: Option<u64>,
    pub clocks: u8,
}

/// Canonical scalar state for board snapshots. Its `top_state::Pod`
/// encoding carries no domain, machine timestamp, or board memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent cache, reset, NMI and retirement latches"
)]
pub struct Snapshot {
    pub(crate) revision: u16,
    pub(crate) gpr: [u32; 32],
    pub(crate) pc: u32,
    pub(crate) psw: u32,
    pub(crate) eipc: u32,
    pub(crate) eipsw: u32,
    pub(crate) fepc: u32,
    pub(crate) fepsw: u32,
    pub(crate) ecr: u32,
    pub(crate) adtre: u32,
    pub(crate) ice: bool,
    pub(crate) cache: Cache,
    pub(crate) phase: Phase,
    pub(crate) previous: Class,
    pub(crate) halt: Halt,
    pub(crate) frame: Frame,
    pub(crate) clocks: u8,
    pub(crate) transfer: Option<Transfer>,
    pub(crate) sequence: u64,
    pub(crate) lines: InterruptLines,
    pub(crate) nmi_pending: bool,
    pub(crate) held_irq: Option<u8>,
    pub(crate) reset_pending: bool,
    pub(crate) string: StringWork,
    pub(crate) index: u16,
    pub(crate) fault_code: u16,
    pub(crate) fault_pc: u32,
    pub(crate) fault_retires: bool,
}

impl Snapshot {
    /// Whether a reset has been requested and is waiting for its CPU phase.
    #[must_use]
    pub const fn reset_pending(&self) -> bool {
        self.reset_pending
    }

    /// Whether a granted `CAXI` still holds the board bus. The final write
    /// releases the lock on its effect edge, even if the core has not retired.
    #[must_use]
    pub const fn caxi_bus_locked(&self) -> bool {
        let Some(transfer) = self.transfer else {
            return false;
        };
        match transfer.use_ {
            Use::CaxiRead => transfer.high || transfer.grant.is_some(),
            Use::CaxiWrite => (transfer.split && !transfer.high) || transfer.delivered.is_none(),
            _ => false,
        }
    }

    pub(crate) const RESET: Self = Self {
        revision: BEHAVIOUR_REV,
        gpr: [0; 32],
        pc: RESET_VECTOR,
        psw: psw::NP,
        eipc: 0,
        eipsw: 0,
        fepc: 0,
        fepsw: 0,
        ecr: 0x0000_fff0,
        adtre: 0,
        ice: false,
        cache: Cache::EMPTY,
        phase: Phase::Boundary,
        previous: Class::Other,
        halt: Halt::Running,
        frame: Frame::EMPTY,
        clocks: 0,
        transfer: None,
        sequence: 0,
        lines: InterruptLines::INACTIVE,
        nmi_pending: false,
        held_irq: None,
        reset_pending: false,
        string: StringWork::EMPTY,
        index: 0,
        fault_code: 0,
        fault_pc: 0,
        fault_retires: false,
    };

    #[must_use]
    pub fn bus_state(&self) -> Option<BusState> {
        self.transfer.and_then(|t| t.state(self.pc))
    }

    /// Whether a core of profile `P` can continue from this state. A step in
    /// the middle of an instruction that `P` does not have is refused here.
    fn valid<P: Profile>(&self, board_receipt: Option<BusState>) -> bool {
        if self.revision != BEHAVIOUR_REV
            || self.gpr[0] != 0
            || (self.pc | self.eipc | self.fepc | self.adtre | self.fault_pc | self.frame.next_pc)
                & 1
                != 0
            || (self.psw | self.eipsw | self.fepsw) & !psw::MASK != 0
            || self.lines.irq.is_some_and(|level| level >= 16)
            || self.held_irq.is_some_and(|level| level >= 16)
            || self.bus_state() != board_receipt
            || (self.halt != Halt::Running
                && !matches!(self.phase, Phase::Boundary | Phase::Retire))
        {
            return false;
        }
        let i = decode_as::<P>(self.frame.first, self.frame.tail);
        let phase = self.phase;
        let transfer = self.transfer;
        if matches!(phase, Phase::Boundary | Phase::First | Phase::Tail)
            || (phase == Phase::Fatal && !self.fault_retires)
        {
            let frame = if phase == Phase::Tail {
                Frame {
                    first: self.frame.first,
                    ..Frame::EMPTY
                }
            } else {
                Frame::EMPTY
            };
            if self.frame != frame || (phase == Phase::Tail && i.byte_len() != 4) {
                return false;
            }
        } else if self.frame.form != i.op as u16
            || self.frame.graph != i.op.continuation_digest()
            || (i.byte_len() == 2 && self.frame.tail != 0)
        {
            return false;
        }
        self.valid_phase(i)
            && transfer.is_none_or(|t| self.valid_transfer(t))
            && (matches!(
                phase,
                Phase::String | Phase::StringBoundary | Phase::StringSearch
            ) || self.string == StringWork::EMPTY)
            && (matches!(phase, Phase::Boundary | Phase::Maintenance | Phase::Retire)
                || self.held_irq.is_none())
            && (matches!(phase, Phase::Maintenance | Phase::Fatal | Phase::Retire)
                || self.index == 0)
    }

    fn valid_phase(&self, i: crate::Instruction) -> bool {
        let phase = self.phase;
        let transfer = self.transfer;
        let form = i.op.form();
        match phase {
            Phase::Boundary | Phase::Retire => transfer.is_none() && self.clocks == 0,
            Phase::First => {
                transfer.is_none_or(|t| matches!(t.use_, Use::First | Use::FillFirst))
                    && self.clocks == 0
            }
            Phase::Tail => {
                transfer.is_some_and(|t| matches!(t.use_, Use::Tail | Use::FillTail))
                    && self.clocks == 0
            }
            // Only a debugger edit leaves this phase at a cut.
            Phase::Prepare => {
                transfer.is_none()
                    && self.clocks == 0
                    && self.frame
                        == Frame {
                            first: self.frame.first,
                            tail: self.frame.tail,
                            form: self.frame.form,
                            graph: self.frame.graph,
                            ..Frame::EMPTY
                        }
            }
            Phase::Execute => {
                let max = if matches!(form.path, Path::Branch | Path::Redirect) {
                    4
                } else {
                    form.clocks
                };
                transfer.is_none()
                    && matches!(
                        form.path,
                        Path::Branch
                            | Path::Redirect
                            | Path::Cache
                            | Path::Simple
                            | Path::Abortable
                    )
                    && self.clocks < max
            }
            Phase::Data => transfer.is_some() && self.valid_data(i, transfer),
            Phase::DataCommit => transfer.is_none() && self.valid_data(i, None),
            Phase::StringStart => {
                transfer.is_none()
                    && self.clocks == 0
                    && matches!(form.path, Path::Search | Path::String)
            }
            Phase::String | Phase::StringBoundary | Phase::StringSearch => {
                self.string.valid(phase, transfer, form.path) && self.clocks == 0
            }
            Phase::Maintenance => {
                i.op == Op::Ldsr
                    && i.x() == 24
                    && self.frame.address.trailing_zeros() >= 8
                    && self.index < IMAGE_WORDS
                    && self.clocks == 0
                    && self.frame.result <= 1
                    && transfer.is_some_and(|t| {
                        t.use_
                            == if self.frame.result == 0 {
                                Use::CacheWrite
                            } else {
                                Use::CacheRead
                            }
                            && t.address
                                == self.frame.address.wrapping_add(u32::from(self.index) * 4)
                    })
            }
            Phase::Fatal => {
                self.psw & psw::NP != 0
                    && self.index < 3
                    && self.clocks == 0
                    && self.fault_code != 0
                    && transfer.is_some_and(|t| {
                        t.use_ == Use::Fatal && t.address == u32::from(self.index) * 4
                    })
            }
        }
    }

    fn valid_data(&self, i: crate::Instruction, transfer: Option<Transfer>) -> bool {
        let path = i.op.form().path;
        let (use_, space) = match path {
            Path::Load => (Use::Load, Space::Memory),
            Path::Store => (Use::Store, Space::Memory),
            Path::Input => (Use::Load, Space::Io),
            Path::Output => (Use::Store, Space::Io),
            Path::Interlocked => (Use::CaxiRead, Space::Memory),
            _ => return false,
        };
        let width = crate::execute::width(i.op);
        let address = self.frame.b.wrapping_add_signed(i.imm16());
        let aligned = address & !(width.bytes() - 1);
        let misaligned_input = path == Path::Input && address != aligned;
        self.frame.address == aligned
            && self.clocks
                <= match path {
                    Path::Load => 4,
                    Path::Store | Path::Output => 3,
                    Path::Input if misaligned_input => 2,
                    _ => 0,
                }
            && transfer.is_none_or(|t| {
                !misaligned_input
                    && t.address == aligned
                    && t.space == space
                    && t.width == width
                    && (t.use_ == use_ || (use_ == Use::CaxiRead && t.use_ == Use::CaxiWrite))
            })
    }

    fn valid_transfer(&self, t: Transfer) -> bool {
        let logical_half = matches!(t.use_, Use::First | Use::Tail);
        let data = matches!(t.use_, Use::Load | Use::Store);
        let tail = matches!(t.use_, Use::Tail | Use::FillTail);
        let maintenance_or_string = matches!(
            t.use_,
            Use::StringSource
                | Use::StringDestination
                | Use::StringWrite
                | Use::CacheRead
                | Use::CacheWrite
        );
        let fetch_address = self.pc.wrapping_add(if tail { 2 } else { 0 });
        let beat = t.beat(self.pc);
        (data
            || (t.space == t.use_.space()
                && t.width
                    == if logical_half {
                        Width::Half
                    } else {
                        Width::Word
                    }))
            && t.address & (t.width.bytes() - 1) == 0
            && (!t.split || t.width == Width::Word)
            && (t.split || !t.high)
            && (t.high || t.low == 0)
            && t.next_clocks == if maintenance_or_string { 2 } else { 0 }
            && t.clocks <= if t.high { t.next_clocks } else { 25 }
            && (!t.announced || t.clocks == 0)
            && (t.announced || t.grant.is_none())
            && t.delivered.is_none_or(|value| {
                t.grant.is_some()
                    && if t.use_.write() {
                        value == 0
                    } else {
                        value & !beat.width.mask() == 0
                    }
            })
            && (t.use_.write() || t.payload == 0)
            && self.sequence == t.sequence.wrapping_add(1)
            && (t.space != Space::Fetch
                || t.address
                    == if logical_half {
                        fetch_address
                    } else {
                        fetch_address & !3
                    })
    }
}

impl Default for Snapshot {
    fn default() -> Self {
        Self::RESET
    }
}

impl<P: Profile> Core<P> {
    #[must_use]
    pub const fn snapshot(&self) -> Snapshot {
        self.s
    }

    /// Restore a decoded snapshot after checking the matching board receipt
    /// and the phase/operand keys against this core's profile. On error the live CPU is untouched.
    /// Registers the snapshot does not hold ([`crate::NvcRegisters`]) are cleared.
    ///
    /// # Errors
    /// Returns `InvalidScalar` if the revision, continuation or matching
    /// board receipt cannot be restored.
    pub fn restore(
        &mut self,
        snapshot: Snapshot,
        board_receipt: Option<BusState>,
    ) -> Result<(), StateError> {
        if !snapshot.valid::<P>(board_receipt) {
            return Err(StateError::InvalidScalar);
        }
        self.s = snapshot;
        self.own = P::Own::RESET;
        Ok(())
    }

    #[must_use]
    pub fn continuation(&self) -> Continuation {
        let phase = self.s.phase;
        let decoded = !matches!(phase, Phase::Boundary | Phase::First | Phase::Tail)
            && (phase != Phase::Fatal || self.s.fault_retires);
        Continuation {
            revision: self.s.revision,
            phase,
            form: decoded.then_some(self.s.frame.form),
            graph_digest: decoded.then_some(self.s.frame.graph),
            clocks: self.s.transfer.map_or(self.s.clocks, |t| t.clocks),
        }
    }
}

pod_enum!(Phase: u8 {
    Boundary = 0, First = 1, Tail = 2, Prepare = 3, Execute = 4, Data = 5, StringStart = 6,
    String = 7, StringSearch = 8, StringBoundary = 9, Maintenance = 10, Fatal = 11, Retire = 12, DataCommit = 13,
});
pod_enum!(Class: u8 { Other = 0, Load = 1, Store = 2, Out = 3, Long = 4 });
pod_enum!(Halt: u8 { Running = 0, Normal = 1, Fatal = 2 });
pod_enum!(ExceptionKind: u8 { Regular = 0, Duplex = 1, Fatal = 2, Interrupt = 3, Nmi = 4, Reset = 5 });
pod_enum!(Space: u8 { Fetch = 0, Memory = 1, Io = 2 });
pod_enum!(Width: u8 { Byte = 1, Half = 2, Word = 4 });
pod_enum!(crate::Lock: u8 { None = 0, Held = 1, Release = 2 });
pod_struct!(crate::Beat {
    1 => sequence: u64, 2 => instruction_pc: u32, 3 => space: Space, 4 => address: u32,
    5 => width: Width, 6 => logical_address: u32, 7 => logical_width: Width,
    8 => write: Option<u32>, 9 => lock: crate::Lock,
});
pod_enum!(Use: u8 {
    First = 0, Tail = 1, FillFirst = 2, FillTail = 3, Load = 4, Store = 5,
    CaxiRead = 6, CaxiWrite = 7, StringSource = 8, StringDestination = 9,
    StringWrite = 10, CacheRead = 11, CacheWrite = 12, Fatal = 13,
});
pod_struct!(InterruptLines { 1 => irq: Option<u8>, 2 => nmi: bool });
pod_struct!(Transfer {
    1 => use_: Use, 2 => address: u32, 3 => space: Space, 4 => width: Width, 5 => split: bool,
    6 => high: bool, 7 => clocks: u8, 8 => next_clocks: u8, 9 => sequence: u64,
    10 => payload: u32, 11 => low: u16, 12 => announced: bool, 13 => grant: Option<u64>,
    14 => delivered: Option<u32>,
});
pod_struct!(Frame {
    1 => first: u16, 2 => tail: u16, 3 => form: u16, 4 => a: u32, 5 => b: u32, 6 => aux: u32,
    7 => next_pc: u32, 8 => address: u32, 9 => result: u32, 10 => graph: u64,
});
pod_struct!(Snapshot {
    1 => revision: u16, 2 => gpr: [u32; 32], 3 => pc: u32, 4 => psw: u32,
    5 => eipc: u32, 6 => eipsw: u32, 7 => fepc: u32, 8 => fepsw: u32, 9 => ecr: u32,
    10 => adtre: u32, 11 => ice: bool, 12 => cache: Cache, 13 => phase: Phase,
    14 => previous: Class, 15 => halt: Halt, 16 => frame: Frame, 17 => clocks: u8,
    18 => transfer: Option<Transfer>, 19 => sequence: u64, 20 => lines: InterruptLines,
    21 => nmi_pending: bool, 22 => held_irq: Option<u8>, 23 => reset_pending: bool,
    24 => string: StringWork, 25 => index: u16, 26 => fault_code: u16, 27 => fault_pc: u32,
    28 => fault_retires: bool,
});
