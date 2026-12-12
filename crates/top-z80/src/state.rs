// SPDX-License-Identifier: MPL-2.0
use core::num::NonZeroU32;

use top_bus::{AsyncIn, CycleReq, CycleStatus, MasterId, Received, Sampled};
use top_state::{MemBlock, StateError, Stateful, pod_enum, pod_struct};
use top_time::DomainId;

use crate::{Cond, ENTRIES, MICRO_OPS, Segment, Space};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Silicon {
    /// Baseline Zilog NMOS behavior.
    Nmos,
    Cmos,
    /// Reported NEC NMOS SCF/CCF variant (z80.md §3.3 and D-1).
    NecNmos,
}

/// Identity and wiring supplied by the composition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Z80Config {
    pub master: MasterId,
    pub domain: DomainId,
    /// Board-local ticks per T-state. The bus and receivers use this same
    /// period, including on the independent PAL SC-3000 grid.
    pub period: NonZeroU32,
    pub silicon: Silicon,
    /// Enable when HALT reads in $0000–$3FFF have no effects or added
    /// clocks and the composition does not need to observe the dummy reads.
    pub private_ram_halt: bool,
}

/// Active-low pins are normalized by the composition: nonzero means asserted.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Z80Inputs {
    pub busreq: Received,
    pub int: Received,
    pub nmi: Received,
    pub reset: AsyncIn,
}

pod_struct!(Z80Inputs {
    1 => busreq: Received, 2 => int: Received, 3 => nmi: Received, 4 => reset: AsyncIn,
});

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct SampleInputs {
    pub busreq: Received,
    pub int: Received,
    pub nmi: Received,
}

pod_struct!(SampleInputs { 1 => busreq: Received, 2 => int: Received, 3 => nmi: Received });

impl Z80Inputs {
    pub(crate) const fn sampled(self) -> SampleInputs {
        SampleInputs {
            busreq: self.busreq,
            int: self.int,
            nmi: self.nmi,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent hardware latches.
pub struct Registers {
    pub a: u8,
    pub f: u8,
    pub bc: u16,
    pub de: u16,
    pub hl: u16,
    pub af_alt: u16,
    pub bc_alt: u16,
    pub de_alt: u16,
    pub hl_alt: u16,
    pub ix: u16,
    pub iy: u16,
    pub pc: u16,
    pub sp: u16,
    pub wz: u16,
    pub i: u8,
    pub r: u8,
    pub iff1: bool,
    pub iff2: bool,
    pub im: u8,
    pub ei: bool,
    pub p: bool,
    pub q: u8,
}

impl Registers {
    #[must_use]
    pub const fn sample(&self) -> top_bus::observe::RegisterSample {
        top_bus::observe::RegisterSample::Z80(top_bus::observe::Z80Sample {
            pairs: [
                u16::from_be_bytes([self.a, self.f]),
                self.bc,
                self.de,
                self.hl,
            ],
            alternate: [self.af_alt, self.bc_alt, self.de_alt, self.hl_alt],
            ix: self.ix,
            iy: self.iy,
            pc: self.pc,
            sp: self.sp,
            i: self.i,
            r: self.r,
            iff1: self.iff1,
            iff2: self.iff2,
            im: self.im,
        })
    }

    /// The deterministic power-on fill of z80.md §1.2.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            a: 0xff,
            f: 0xff,
            bc: 0,
            de: 0,
            hl: 0,
            af_alt: 0,
            bc_alt: 0,
            de_alt: 0,
            hl_alt: 0,
            ix: 0,
            iy: 0,
            pc: 0,
            sp: 0xffff,
            wz: 0,
            i: 0,
            r: 0,
            iff1: false,
            iff2: false,
            im: 0,
            ei: false,
            p: false,
            q: 0,
        }
    }
}

pod_struct!(Registers {
    1 => a: u8, 2 => f: u8, 3 => bc: u16, 4 => de: u16, 5 => hl: u16,
    6 => af_alt: u16, 7 => bc_alt: u16, 8 => de_alt: u16, 9 => hl_alt: u16,
    10 => ix: u16, 11 => iy: u16, 12 => pc: u16, 13 => sp: u16, 14 => wz: u16,
    15 => i: u8, 16 => r: u8, 17 => iff1: bool, 18 => iff2: bool, 19 => im: u8 => 0..3,
    20 => ei: bool, 21 => p: bool, 22 => q: u8,
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Pos {
    Boundary,
    Pre,
    Start,
    Open,
    InCycle,
    Finish,
    Reset,
    HaltSample,
    EndBoundary,
}

pod_enum!(Pos: u8 {
    Boundary = 0, Pre = 1, Start = 2, Open = 3, InCycle = 4,
    Finish = 5, Reset = 6, HaltSample = 7, EndBoundary = 8,
});
pod_enum!(Space: u8 { Base = 0, Cb = 1, Ed = 2, Dd = 3, Fd = 4, Ddcb = 5, Fdcb = 6 });
pod_enum!(Segment: u8 { Normal = 0, Im0 = 1 });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Decode {
    None,
    M1,
    Indexed,
    Im0,
}

pod_enum!(Decode: u8 { None = 0, M1 = 1, Indexed = 2, Im0 = 3 });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum ResetFetch {
    None,
    HaltOpcode,
    Dummy,
}

pod_enum!(ResetFetch: u8 { None = 0, HaltOpcode = 1, Dummy = 2 });

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct ResultLatch {
    pub effect: u64,
    pub data: u8,
    pub status: CycleStatus,
}

pod_struct!(ResultLatch { 1 => effect: u64, 2 => data: u8, 3 => status: CycleStatus });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent lines and continuation latches.
pub struct Z80State {
    pub regs: Registers,
    pub(crate) now: u64,
    pub(crate) seq: u32,
    pub(crate) pos: Pos,
    pub(crate) space: Space,
    pub(crate) decode: Decode,
    pub(crate) opcode: u8,
    pub(crate) entry: u16,
    pub(crate) segment: Segment,
    pub(crate) upc: u16,
    pub(crate) cond: u8,
    pub(crate) req: CycleReq,
    pub(crate) before_probed: bool,
    pub(crate) next_edge: u64,
    pub(crate) grant_at: u64,
    pub(crate) effect_at: Option<u64>,
    pub(crate) sample: Sampled<SampleInputs>,
    pub(crate) result: Option<ResultLatch>,
    pub(crate) word: u16,
    pub(crate) byte: u8,
    pub(crate) addr: u16,
    pub(crate) write: u8,
    pub(crate) nmi_accepted: u64,
    pub(crate) reset_seen: u64,
    pub(crate) halt: bool,
    pub(crate) busack: bool,
    pub(crate) boundary_owed: bool,
    pub(crate) m1_t2: Option<u64>,
    pub(crate) special_reset_pending: bool,
    pub(crate) reset_fetch: ResetFetch,
    pub(crate) instruction_active: bool,
    // One store on the fetch path. The out-of-range value denotes an
    // unknown start in a migrated mid-instruction state.
    pub(crate) instruction_pc: u32,
}

const UNKNOWN_PC: u32 = 1 << 16;

const ENTRIES_END: u16 = 1799;
const MICRO_OPS_END: u16 = 514;
const _: () = assert!(ENTRIES_END as usize == ENTRIES.len());
const _: () = assert!(MICRO_OPS_END as usize == MICRO_OPS.len());

// Keep the v3 File decoder tied to its original typed fields. Older files
// have no start PC for an instruction already in progress.
macro_rules! state_codec {
    ($($id:literal => $field:ident : $ty:ty $(; index($table:path))?),+ $(,)?) => {
        #[derive(Clone, Copy)]
        pub(crate) struct StateV3 { $($field: $ty),+ }
        pod_struct!(StateV3 { $($id => $field: $ty $(; index($table))?),+ });
        pod_struct!(Z80State { $($id => $field: $ty $(; index($table))?),+, 33 => instruction_pc: u32 => 0..65537 });
        impl From<Z80State> for StateV3 {
            fn from(s: Z80State) -> Self { Self { $($field: s.$field),+ } }
        }
        impl From<StateV3> for Z80State {
            fn from(s: StateV3) -> Self { Self { $($field: s.$field),+, instruction_pc: UNKNOWN_PC } }
        }
    };
}
state_codec! {
    1 => regs: Registers, 2 => now: u64, 3 => seq: u32, 4 => pos: Pos,
    5 => space: Space, 6 => decode: Decode, 7 => opcode: u8,
    8 => entry: u16; index(ENTRIES), 9 => segment: Segment,
    10 => upc: u16; index(MICRO_OPS), 11 => cond: u8, 12 => req: CycleReq,
    13 => before_probed: bool, 14 => next_edge: u64, 15 => sample: Sampled<SampleInputs>,
    16 => result: Option<ResultLatch>, 17 => word: u16, 18 => byte: u8,
    19 => addr: u16, 20 => write: u8, 21 => nmi_accepted: u64, 22 => reset_seen: u64,
    24 => halt: bool, 25 => busack: bool, 26 => boundary_owed: bool,
    27 => m1_t2: Option<u64>, 28 => special_reset_pending: bool, 29 => reset_fetch: ResetFetch,
    30 => instruction_active: bool, 31 => grant_at: u64, 32 => effect_at: Option<u64>,
}

pub struct Z80 {
    pub(crate) st: Z80State,
    pub(crate) cfg: Z80Config,
}

impl Z80 {
    #[must_use]
    pub fn debug_location(&self, retirement_owed: bool) -> Option<u16> {
        if self.st.instruction_active || retirement_owed {
            u16::try_from(self.st.instruction_pc).ok()
        } else {
            Some(self.st.regs.pc)
        }
    }

    /// Start at an instruction boundary with an explicit register image.
    #[must_use]
    pub const fn new(cfg: Z80Config, regs: Registers, edge: u64) -> Self {
        use top_bus::{CycleKind, SampleState, Size};
        use top_time::Time;

        const INACTIVE: Received = Received {
            level: 0,
            since: 0,
            edge_id: 0,
        };
        Self {
            cfg,
            st: Z80State {
                regs,
                now: edge,
                seq: 0,
                pos: Pos::Boundary,
                space: Space::Base,
                decode: Decode::None,
                opcode: 0,
                entry: 0,
                segment: Segment::Normal,
                upc: 0,
                cond: Cond::Next.raw(),
                req: CycleReq {
                    master: cfg.master,
                    seq: 0,
                    kind: CycleKind::Read,
                    addr: 0,
                    size: Size::Byte,
                    data: 0,
                    request: Time {
                        domain: cfg.domain,
                        edge,
                    },
                    fc: 0,
                    refresh: None,
                    extra_clocks: 0,
                },
                before_probed: false,
                next_edge: 0,
                grant_at: 0,
                effect_at: None,
                sample: Sampled {
                    state: SampleState::None,
                    edge: 0,
                    seen: SampleInputs {
                        busreq: INACTIVE,
                        int: INACTIVE,
                        nmi: INACTIVE,
                    },
                },
                result: None,
                word: 0,
                byte: 0,
                addr: 0,
                write: 0,
                nmi_accepted: 0,
                reset_seen: 0,
                halt: false,
                busack: false,
                boundary_owed: false,
                m1_t2: None,
                special_reset_pending: false,
                reset_fetch: ResetFetch::None,
                instruction_active: false,
                instruction_pc: UNKNOWN_PC,
            },
        }
    }

    /// Start with the deterministic register fill while RESET is held.
    #[must_use]
    pub const fn power_on(cfg: Z80Config, edge: u64) -> Self {
        let mut cpu = Self::new(cfg, Registers::power_on(), edge);
        cpu.st.pos = Pos::Reset;
        cpu
    }

    #[must_use]
    pub const fn state(&self) -> &Z80State {
        &self.st
    }

    #[must_use]
    pub const fn busack(&self) -> bool {
        self.st.busack
    }

    #[must_use]
    pub const fn held_in_reset(&self) -> bool {
        matches!(self.st.pos, Pos::Reset)
    }

    #[must_use]
    pub const fn halted(&self) -> bool {
        self.st.halt
    }
}

const INACTIVE_COND: u8 = Cond::Next.raw();

impl Z80State {
    /// Effect edge of a retired receipt whose CPU sample is still pending.
    /// Compositions use this to validate a future effect's bus witness.
    #[must_use]
    pub const fn retained_effect(&self) -> Option<u64> {
        match self.result {
            Some(result) => Some(result.effect),
            None => None,
        }
    }

    /// The CPU's own bus acknowledge, which the board drives onto its line.
    #[must_use]
    pub const fn busack(&self) -> bool {
        self.busack
    }

    /// Whether the CPU is held in reset, waiting for the release.
    #[must_use]
    pub const fn in_reset(&self) -> bool {
        matches!(self.pos, Pos::Reset)
    }

    /// Whether the CPU can stand here as a dormant master: sampling between
    /// HALT dummy cycles, held in reset, or holding the bus acknowledge.
    /// Only these positions move a dormant clock forward.
    #[must_use]
    pub const fn dormant_position(&self) -> bool {
        matches!(self.pos, Pos::HaltSample | Pos::Reset) || self.busack
    }

    /// Whether a dormant CPU stays stopped with these received bus request
    /// and INT levels until something wakes it. Held in reset it waits for
    /// the release. Sampling between HALT dummy cycles it stops only while
    /// no bus request and no interrupt it can take is present. Holding the
    /// bus, it stops only while the request stays asserted.
    #[must_use]
    pub const fn stays_dormant(&self, busreq: bool, int: bool) -> bool {
        match self.pos {
            Pos::Reset => true,
            Pos::HaltSample => {
                let interrupt = int && self.regs.iff1 && !self.regs.ei;
                !(busreq || interrupt || self.special_reset_pending)
            }
            _ => self.busack && busreq,
        }
    }

    /// The bus request, INT and NMI inputs the CPU last sampled, and the
    /// NMI edge count it has accepted.
    #[must_use]
    pub const fn sampled_inputs(&self) -> ([top_bus::Received; 3], u64) {
        let seen = self.sample.seen;
        ([seen.busreq, seen.int, seen.nmi], self.nmi_accepted)
    }

    pub(crate) fn has_selected_form(&self) -> bool {
        match self.pos {
            Pos::Boundary | Pos::EndBoundary | Pos::Reset | Pos::HaltSample => false,
            // A data-timed fetch selects its form only once the byte arrives.
            Pos::Pre | Pos::Start | Pos::Open | Pos::InCycle | Pos::Finish => {
                self.decode == Decode::None || self.result.is_some()
            }
        }
    }

    fn clear_inactive_form(&mut self) {
        self.restore_file_indices(0, 0);
        self.segment = Segment::Normal;
        self.cond = INACTIVE_COND;
    }
}

impl Stateful for Z80 {
    type Scalars = Z80State;
    type Config = Z80Config;
    const CHUNK: [u8; 4] = *b"Z80 ";
    const VERSION: u16 = 4;

    fn config(&self) -> &Self::Config {
        &self.cfg
    }
    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.st;
        if !out.has_selected_form() {
            out.clear_inactive_form();
        }
    }
    fn load_scalars(&mut self, src: &Self::Scalars) {
        self.st = *src;
    }

    fn validate(s: &Self::Scalars, cfg: &Self::Config) -> Result<(), StateError> {
        use top_bus::{SampleState, Size};
        // The decode kind selects a generated table row from `space`
        // (ADR-0004 §10: an index loaded from a state is range-checked).
        if s.upc >= MICRO_OPS_END
            || s.entry >= ENTRIES_END
            || (s.decode == Decode::Im0 && s.space != Space::Base)
            || (s.decode == Decode::Indexed && !matches!(s.space, Space::Ddcb | Space::Fdcb))
        {
            return Err(StateError::InvalidScalar);
        }
        let has_form = s.has_selected_form();
        if has_form {
            let span = ENTRIES
                .get(usize::from(s.entry))
                .and_then(|entry| entry.code(s.segment))
                .ok_or(StateError::InvalidScalar)?;
            if !(span.start..span.start + span.len).contains(&s.upc) {
                return Err(StateError::InvalidScalar);
            }
        } else if (s.entry, s.upc, s.segment as u8, s.cond) != (0, 0, 0, INACTIVE_COND) {
            return Err(StateError::InvalidScalar);
        }
        // A data-timed fetch selects its form from the byte that arrived,
        // and nothing moves the micro-op before that cycle commits. A
        // continuation further into the form has no edge for the outcome
        // the commit then prepares.
        if s.decode != Decode::None
            && let Some(result) = s.result
        {
            let entry = crate::DECODE[s.space as usize][usize::from(result.data)];
            let form = &ENTRIES[usize::from(entry)];
            let (segment, start) = if s.decode == Decode::Im0 {
                (Segment::Im0, form.im0_start)
            } else {
                (Segment::Normal, Some(form.start))
            };
            if (s.entry, s.segment, Some(s.upc), s.opcode) != (entry, segment, start, result.data) {
                return Err(StateError::InvalidScalar);
            }
        }
        let cond = Cond::from_raw(s.cond).ok_or(StateError::InvalidScalar)?;
        if has_form && matches!(s.pos, Pos::Start | Pos::Open | Pos::InCycle | Pos::Finish) {
            let act = crate::actions::Action::from(MICRO_OPS[usize::from(s.upc)].act);
            // Conditional return chooses its outcome during commit. A
            // data-timed fetch starts with Next even after its byte arrives.
            let valid = if s.decode != Decode::None || act.1.selects_at_commit() {
                cond.is_next()
            } else {
                crate::engine::edge_for(s.upc, cond).is_some()
            };
            if !valid {
                return Err(StateError::InvalidScalar);
            }
        }
        let sample_valid = match s.pos {
            Pos::Open => s.effect_at.is_none() && s.result.is_none(),
            Pos::InCycle => {
                s.sample.state == SampleState::Due
                    && s.sample.edge == s.now
                    && (s.result.is_none() || s.next_edge >= s.now)
            }
            Pos::Finish => {
                s.result.is_none()
                    && s.now == s.effect_at.unwrap_or(s.grant_at)
                    && (s.sample.state == SampleState::Taken || s.effect_at.is_some())
            }
            Pos::EndBoundary => s.sample.state == SampleState::Taken && s.sample.edge <= s.now,
            _ => s.sample.state == SampleState::None,
        };
        let bus_retry = matches!(s.pos, Pos::Start | Pos::Open)
            || (matches!(s.pos, Pos::InCycle | Pos::Finish)
                && (s.decode != Decode::None || !MICRO_OPS[usize::from(s.upc)].kind.is_internal()));
        if !sample_valid
            || (bus_retry && (s.req.seq != s.seq || s.req.request.edge > s.now))
            || s.req.size != Size::Byte
            || s.regs.im >= 3
            || s.req.master != cfg.master
            || s.req.request.domain != cfg.domain
            || (s.result.is_some() && s.pos != Pos::InCycle)
            || (s.pos == Pos::HaltSample && !s.halt)
            // An internal cycle is sampled one clock before its end.
            || (s.pos == Pos::InCycle
                && s.decode == Decode::None
                && crate::engine::bus_kind(MICRO_OPS[usize::from(s.upc)].kind).is_none()
                && s.next_edge != s.sample.edge.saturating_add(u64::from(cfg.period.get())))
            // The inputs are read when the sample is taken, and a sample
            // that is not due holds nothing.
            || (s.sample.state != SampleState::Taken
                && s.sample.seen != crate::state::SampleInputs::default())
            || (s.sample.state == SampleState::None && s.sample.edge != 0)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}
}
