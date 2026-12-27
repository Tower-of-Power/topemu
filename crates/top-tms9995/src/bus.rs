// SPDX-License-Identifier: MPL-2.0
//! One-clock pin protocol. The board sees both halves of a word and every
//! READY sample. Only the first clock of a byte or bit starts a bus effect.

use crate::peripherals::Peripherals;

/// Transfer size before decomposition onto D0..7.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Width {
    Byte,
    Word,
}

impl Width {
    pub(crate) fn address(self, address: u16) -> u16 {
        match self {
            Self::Byte => address,
            Self::Word => address & !1,
        }
    }

    pub(crate) fn bytes(self) -> u16 {
        match self {
            Self::Byte => 1,
            Self::Word => 2,
        }
    }
}

/// External instruction code on D0..2. D3..7 are zero.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum External {
    Idle = 2,
    Rset = 3,
    Ckon = 5,
    Ckof = 6,
    Lrex = 7,
}

/// Active requests, in increasing priority. RESET here is a qualified
/// request. A board modelling raw pins supplies the pulse qualification.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Control {
    #[default]
    Run,
    Hold,
    Reset,
}

/// Sampled inputs. True means asserted (electrically low).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Lines {
    pub control: Control,
    pub nmi: bool,
    pub int1: bool,
    pub int4: bool,
}

/// The first clock strobes a new transfer. Continue holds the same pins.
/// Provide read data until READY is accepted, even after a destructive read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    Start,
    Continue,
}

/// An internal strobe is observable but needs no data or READY from
/// the board. CRU bit indices are physical, in 0..=32767.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    Read {
        address: u16,
        iaq: bool,
    },
    Write {
        address: u16,
        data: u8,
    },
    Internal {
        address: u16,
        width: Width,
        write: bool,
        iaq: bool,
    },
    Cru {
        bit: u16,
        output: Option<bool>,
        internal: bool,
    },
    External(External),
}

/// CPU outputs for one CLKOUT.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cycle {
    Reset,
    /// Sample READY to choose automatic waits before vector acquisition.
    Release,
    Hold,
    Idle,
    Compute,
    Bus {
        access: Access,
        phase: Phase,
    },
}

/// Drive data on the accepting clock. CRUIN uses the low bit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Reply {
    pub ready: bool,
    pub data: u8,
}

impl Reply {
    /// A zero-valued bus with no dynamic wait.
    pub const READY: Self = Self {
        ready: true,
        data: 0,
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Request {
    Memory {
        address: u16,
        width: Width,
        data: Option<u16>,
        iaq: bool,
    },
    Cru {
        bit: u16,
        output: Option<bool>,
    },
    External(External),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Transfer {
    pub(crate) request: Request,
    pub(crate) high: Option<u8>,
    pub(crate) phase: Phase,
}

impl Transfer {
    pub fn new(request: Request) -> Self {
        Self {
            request,
            high: None,
            phase: Phase::Start,
        }
    }

    pub fn busy(self) -> bool {
        self.high.is_some() || self.phase == Phase::Continue
    }

    pub(crate) fn access(self) -> Access {
        match self.request {
            Request::External(code) => Access::External(code),
            Request::Cru { bit, output } => Access::Cru {
                bit,
                output,
                internal: Peripherals::internal_bit(bit),
            },
            Request::Memory {
                address,
                width,
                data,
                iaq,
            } => {
                if Peripherals::internal(address) {
                    return Access::Internal {
                        address,
                        width,
                        write: data.is_some(),
                        iaq,
                    };
                }
                let address = address | u16::from(self.high.is_some());
                if let Some(value) = data {
                    let [high, low] = value.to_be_bytes();
                    let data = if width == Width::Word && self.high.is_none() {
                        high
                    } else {
                        low
                    };
                    Access::Write { address, data }
                } else {
                    Access::Read { address, iaq }
                }
            }
        }
    }

    pub fn clock(
        &mut self,
        chip: &mut Peripherals,
        auto_wait: bool,
        bus: impl FnOnce(Cycle) -> Reply,
    ) -> Option<u16> {
        let access = self.access();
        let reply = bus(Cycle::Bus {
            access,
            phase: self.phase,
        });
        let start = self.phase == Phase::Start;
        self.phase = Phase::Continue;
        match access {
            Access::Internal { address, width, .. } => {
                if let Request::Memory {
                    data: Some(data), ..
                } = self.request
                {
                    chip.store(address, width, data);
                    Some(0)
                } else {
                    chip.load(address, width)
                }
            }
            Access::Cru { .. } | Access::External(_) if start => None,
            Access::Cru {
                bit,
                output,
                internal: true,
            } => Some(u16::from(chip.cru(bit, output))),
            Access::Cru { .. } | Access::External(_) => {
                reply.ready.then_some(u16::from(reply.data & 1))
            }
            Access::Read { .. } | Access::Write { .. } => {
                if !reply.ready || (auto_wait && start) {
                    return None;
                }
                if let Some(high) = self.high {
                    Some(u16::from_be_bytes([high, reply.data]))
                } else if matches!(
                    self.request,
                    Request::Memory {
                        width: Width::Word,
                        ..
                    }
                ) {
                    // The read pins are don't-care during a write. Keep
                    // only the fact that its first byte has completed.
                    self.high = Some(if matches!(access, Access::Read { .. }) {
                        reply.data
                    } else {
                        0
                    });
                    self.phase = Phase::Start;
                    None
                } else {
                    Some(u16::from(reply.data))
                }
            }
        }
    }
}
