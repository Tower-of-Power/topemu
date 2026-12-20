// SPDX-License-Identifier: MPL-2.0
use top_state::Pod;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Fetch,
    Read,
    Write,
    Internal,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    Opcode,
    Operand,
    Data,
    Stack,
    Dispatch,
    Dummy,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Idu {
    None,
    Inc,
    Dec,
    Pass,
}

/// An address-drive event before model, address-window and PPU gating.
/// A memory row yields one event, even when it also carries IDU information.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BusEvent {
    pub kind: Kind,
    pub addr: u16,
    pub idu: Idu,
}

/// Stable through arbitration, effect, and retirement. Only writes drive
/// `data`. On an internal row, `driven` distinguishes I[x] from I.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Proposal {
    pub seq: u32,
    pub kind: Kind,
    pub addr: u16,
    pub driven: bool,
    pub idu: Idu,
    pub data: u8,
    pub role: Role,
    // R-SM83 §10 places the dispatch SP-side corruption in D1.
    pub(crate) extra_oam: Option<u16>,
    pub(crate) suppress_oam: bool,
}

impl Proposal {
    /// Up to two ordered events at the board's selected OAM sampling phase.
    /// The PPU uses only FE00–FEFF drives. The board may use this stream to
    /// observe other drives as well. Fetch events have read semantics.
    #[must_use]
    pub fn bus_events(self) -> [Option<BusEvent>; 2] {
        let kind = if self.kind == Kind::Fetch {
            Kind::Read
        } else {
            self.kind
        };
        let primary = (!self.suppress_oam && (self.kind != Kind::Internal || self.driven))
            .then_some(BusEvent {
                kind,
                addr: self.addr,
                idu: self.idu,
            });
        let extra = self.extra_oam.map(|addr| BusEvent {
            kind: Kind::Internal,
            addr,
            idu: Idu::Dec,
        });
        [primary, extra]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Dormant {
    Halted,
    Stopped,
    Locked,
}

/// Board-selected absolute edges. An internal row has no memory strobe.
/// The board can schedule OAM observations independently of memory strobes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub struct Timing {
    #[id(1)]
    pub start: u64,
    #[id(2)]
    pub effect: Option<u64>,
    #[id(3)]
    pub end: u64,
}

impl Timing {
    pub(crate) fn valid(self, kind: Kind) -> bool {
        self.start < self.end
            && match (kind, self.effect) {
                (Kind::Internal, None) => true,
                (Kind::Internal, Some(_)) | (_, None) => false,
                (_, Some(edge)) => (self.start..self.end).contains(&edge),
            }
    }
}

/// Board response at the memory strobe. The pre-write IF value is used
/// only on the dispatch low-byte write to FF0F.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub struct Effect {
    #[id(1)]
    pub data: u8,
    #[id(2)]
    pub if_before_write: u8,
}

/// Levels at a cycle boundary, or at the dormant sample edge.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Inputs {
    pub ie: u8,
    pub interrupt_flags: u8,
    /// At least one selected P1 input line is low.
    pub joypad_wake: bool,
    /// KEY1 bit 0. Ignored for monochrome models.
    pub speed_armed: bool,
}

impl Inputs {
    pub(crate) const fn pending(self) -> u8 {
        self.ie & self.interrupt_flags & 0x1f
    }
}

/// One-shot board outputs. Apply these at retirement (or on a successful
/// dormant wake) before stepping the next proposal.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Completion {
    #[default]
    None,
    /// Clear this IF bit. The CPU has already selected its vector.
    Acknowledge(u8),
    /// Reset and hold DIV, and suspend the STOP clock domain.
    StopEnter,
    /// Release the STOP clock domain before the two wake cycles.
    StopLeave,
    /// Reset DIV, clear KEY1's request and schedule the new speed and hold
    /// per §9. The delay of the rate change is a board clock service.
    SpeedSwitch { pause_cpu_ticks: u32 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CycleError {
    NoProposal,
    Sequence,
    AlreadyGranted,
    NoGrant,
    Timing,
    EffectAlreadyTaken,
    EffectPending,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub(crate) struct Receipt {
    #[id(1)]
    pub timing: Timing,
    #[id(2)]
    pub effect: Option<Effect>,
}
