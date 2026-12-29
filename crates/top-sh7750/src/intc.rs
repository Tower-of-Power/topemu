// SPDX-License-Identifier: MPL-2.0
//! SH7750 interrupt controller (INTC).
//!
//! # Overview
//!
//! **Official · \[5] chapter 3; high unless stated.** The controller compares
//! the levels of all pending requests, picks one, and offers it to the core
//! between two instructions. It has three groups of sources: the NMI pin, the
//! four IRL pins, and the on-chip modules.
//!
//! All requests except the NMI are levels: a source that stops requesting is
//! forgotten, and one that keeps requesting is accepted again. The owner calls
//! [`Intc::set_source`] and [`Intc::set_irl`] when a line changes, and
//! [`Intc::offer`] between two steps.
//!
//! # Register map
//!
//! | Register | Bits | Meaning |
//! |---|---|---|
//! | ICR (`FFD00000`) | 15 | NMIL: level of the NMI pin, read only |
//! | | 14 | MAI: no maskable interrupt while the NMI pin is low |
//! | | 9 | NMIB: the NMI ignores SR.BL; cleared when an NMI is accepted |
//! | | 8 | NMIE: NMI on the rising (1) or falling (0) edge |
//! | | 7 | IRLM: the IRL pins are four separate requests |
//! | IPRA (`FFD00004`) | 15:0 | levels of TMU0, TMU1, TMU2, RTC |
//! | IPRB (`FFD00008`) | 15:0 | levels of WDT, REF, SCI, none |
//! | IPRC (`FFD0000C`) | 15:0 | levels of GPIO, DMAC, SCIF, H-UDI |
//!
//! A reset clears all of them; NMIL keeps showing the pin.
//!
//! # Behaviour and quirks
//!
//! 1. **IRL pins, encoded.** The pins carry one level. The SH7750 pins are
//!    active low, so value v asks for level 15 − v and 15 means no request
//!    (\[2]; the pins of \[5] have the opposite polarity).
//! 2. **IRL pins, separate** (IRLM set). Each low pin is a request with a fixed
//!    level and code: IRL0 13 and `240`, IRL1 10 and `2A0`, IRL2 7 and `300`,
//!    IRL3 4 and `360`. Later family members set these levels in a register
//!    IPRD, whose reset value gives the same numbers.
//! 3. **Equal levels** resolve in a fixed order: IRL, H-UDI, GPIO, DMAC, TMU0,
//!    TMU1, TMU2, RTC, SCI, SCIF, WDT, REF; inside a module in the order of the
//!    codes (\[2] table 19.5).
//! 4. **NMI.** An edge sets it pending until it is accepted. It comes before
//!    every maskable request, and MAI does not stop it.
//! 5. **Flags cleared too late.** On the chip a request that a program withdraws
//!    with interrupts enabled can still reach the core with code 0. This model
//!    drops the request at once and never produces code 0.
//!
//! # Known unknowns
//!
//! - Delays are not modelled: the IRL pins need three equal samples on the bus
//!   clock, a change of NMIE blinds the NMI for up to six bus clocks, and the
//!   priority decision takes time.
//!
//! # References
//!
//! See the crate root header: \[2] INTC chapter, \[5] chapter 3.
use top_state::pod_struct;

use crate::cpu::Cpu;
use crate::exception::{IRL_SEPARATE_TABLE, Interrupt, IrlEntry, irl_code, irl_level};
use crate::peripherals::intc::{
    ICR, ICR_IRLM, ICR_MAI, ICR_NMIB, ICR_NMIE, ICR_NMIL, IPRA, IPRB, IPRC,
};

/// Writable bits of ICR.
const ICR_WRITABLE: u16 = ICR_MAI | ICR_NMIB | ICR_NMIE | ICR_IRLM;
/// Pin value of the IRL pins without a request.
const IRL_IDLE: u32 = 0xF;
/// Level and code of the pins IRL0 to IRL3 as separate requests, from
/// [`IRL_SEPARATE_TABLE`].
const IRL_SEPARATE: [Request; 4] = [
    Request::from_irl(&IRL_SEPARATE_TABLE[0]),
    Request::from_irl(&IRL_SEPARATE_TABLE[1]),
    Request::from_irl(&IRL_SEPARATE_TABLE[2]),
    Request::from_irl(&IRL_SEPARATE_TABLE[3]),
];

/// One group of sources that share a level: the priority register, the shift
/// of its field and the sources, first one wins.
type Group = (usize, u32, &'static [Interrupt]);

/// The groups in the order that resolves equal levels.
const GROUPS: [Group; 11] = [
    (2, 0, &[Interrupt::Hudi]),
    (2, 12, &[Interrupt::Gpio]),
    (
        2,
        8,
        &[
            Interrupt::Dmte0,
            Interrupt::Dmte1,
            Interrupt::Dmte2,
            Interrupt::Dmte3,
            Interrupt::Dmae,
        ],
    ),
    (0, 12, &[Interrupt::Tuni0]),
    (0, 8, &[Interrupt::Tuni1]),
    (0, 4, &[Interrupt::Tuni2, Interrupt::Ticpi2]),
    (
        0,
        0,
        &[Interrupt::RtcAti, Interrupt::RtcPri, Interrupt::RtcCui],
    ),
    (
        1,
        4,
        &[
            Interrupt::SciEri,
            Interrupt::SciRxi,
            Interrupt::SciTxi,
            Interrupt::SciTei,
        ],
    ),
    (
        2,
        4,
        &[
            Interrupt::ScifEri,
            Interrupt::ScifRxi,
            Interrupt::ScifBri,
            Interrupt::ScifTxi,
        ],
    ),
    (1, 12, &[Interrupt::WdtIti]),
    (1, 8, &[Interrupt::RefRcmi, Interrupt::RefRovi]),
];

/// A maskable request as the core sees it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Request {
    /// INTEVT code.
    pub code: u32,
    /// Priority level, 1 to 15.
    pub level: u32,
}

impl Request {
    const fn new(code: u32, level: u32) -> Self {
        Self { code, level }
    }

    const fn from_irl(entry: &IrlEntry) -> Self {
        Self {
            code: entry.code,
            level: entry.irq_priority as u32,
        }
    }
}

/// The interrupt controller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Intc {
    /// ICR without NMIL.
    icr: u32,
    /// IPRA, IPRB and IPRC.
    ipr: [u32; 3],
    /// Requesting on-chip sources, one bit per [`Interrupt`].
    sources: u32,
    /// Value on the IRL pins.
    irl: u32,
    /// Level of the NMI pin.
    nmi_pin: u32,
    /// 1 from the NMI edge to its acceptance.
    nmi_pending: u32,
}
pod_struct!(Intc {
    1 => icr: u32,
    2 => ipr: [u32; 3],
    3 => sources: u32,
    4 => irl: u32 => 0..16,
    5 => nmi_pin: u32,
    6 => nmi_pending: u32,
});

impl Intc {
    /// State after a power-on reset with no request on any pin.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            icr: 0,
            ipr: [0; 3],
            sources: 0,
            irl: IRL_IDLE,
            nmi_pin: 1,
            nmi_pending: 0,
        }
    }

    /// Clears the registers, for either kind of reset. The pins and the
    /// request lines belong to others and keep their level.
    pub const fn reset(&mut self) {
        self.icr = 0;
        self.ipr = [0; 3];
        self.nmi_pending = 0;
    }

    /// Reads a register at its P4 address; `None` when there is none.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)] // Registers hold 16 bits.
    pub const fn read(&self, address: u32) -> Option<u16> {
        Some(match address {
            ICR if self.nmi_pin != 0 => self.icr as u16 | ICR_NMIL,
            ICR => self.icr as u16,
            IPRA => self.ipr[0] as u16,
            IPRB => self.ipr[1] as u16,
            IPRC => self.ipr[2] as u16,
            _ => return None,
        })
    }

    /// Writes a register at its P4 address. False when there is none.
    pub const fn write(&mut self, address: u32, value: u16) -> bool {
        match address {
            ICR => self.icr = (value & ICR_WRITABLE) as u32,
            IPRA => self.ipr[0] = value as u32,
            // The lowest field has no source and reads zero.
            IPRB => self.ipr[1] = (value & 0xFFF0) as u32,
            IPRC => self.ipr[2] = value as u32,
            _ => return false,
        }
        true
    }

    /// Sets or clears the request line of an on-chip source. The NMI has its
    /// own pin and is ignored here.
    pub const fn set_source(&mut self, source: Interrupt, requests: bool) {
        if matches!(source, Interrupt::Nmi) {
            return;
        }
        let bit = 1 << source as u32;
        if requests {
            self.sources |= bit;
        } else {
            self.sources &= !bit;
        }
    }

    /// Sets the value on the IRL pins; 15 is no request.
    pub const fn set_irl(&mut self, pins: u32) {
        self.irl = pins & IRL_IDLE;
    }

    /// Sets the level of the NMI pin. The edge that ICR.NMIE selects makes an
    /// NMI pending.
    pub const fn set_nmi_pin(&mut self, high: bool) {
        let rising = self.icr & ICR_NMIE as u32 != 0;
        if high != (self.nmi_pin != 0) && high == rising {
            self.nmi_pending = 1;
        }
        self.nmi_pin = high as u32;
    }

    /// True between the NMI edge and its acceptance.
    #[must_use]
    pub const fn nmi_pending(&self) -> bool {
        self.nmi_pending != 0
    }

    /// The maskable request the controller picks now. A level of zero never
    /// requests.
    #[must_use]
    pub fn request(&self) -> Option<Request> {
        if self.icr & u32::from(ICR_MAI) != 0 && self.nmi_pin == 0 {
            return None;
        }
        let mut best = self.irl_request();
        // The pins are independent of the on-chip request lines. With all
        // lines low no group can improve on the pin request.
        if self.sources == 0 {
            return best;
        }
        for &(register, shift, sources) in &GROUPS {
            let level = (self.ipr[register] >> shift) & 0xF;
            if level <= best.map_or(0, |b| b.level) {
                continue;
            }
            if let Some(source) = sources
                .iter()
                .find(|&&s| self.sources & (1 << s as u32) != 0)
            {
                best = Some(Request::new(source.code(), level));
            }
        }
        best
    }

    fn irl_request(&self) -> Option<Request> {
        if self.icr & u32::from(ICR_IRLM) == 0 {
            return irl_code(self.irl).map(|code| Request::new(code, irl_level(self.irl)));
        }
        (0..4)
            .find(|pin| self.irl & (1 << pin) == 0)
            .map(|pin| IRL_SEPARATE[pin])
    }

    /// Returns `true` if [`Self::offer`] would accept an NMI or maskable
    /// interrupt for `cpu` right now, without mutating either controller or
    /// core.
    #[must_use]
    pub fn would_accept(&self, cpu: &Cpu) -> bool {
        if cpu.mid_step() {
            return false;
        }
        let through_block = self.icr & u32::from(ICR_NMIB) != 0;
        if self.nmi_pending()
            && (through_block || cpu.asleep() || cpu.regs.sr & crate::regs::sr::BL == 0)
        {
            return true;
        }
        let Some(request) = self.request() else {
            return false;
        };
        let sr = if cpu.asleep() {
            cpu.regs.sr & !crate::regs::sr::BL
        } else {
            cpu.regs.sr
        };
        crate::exception::accepts(sr, request.level)
    }

    /// Offers the NMI, then the picked request, to the core between two steps.
    /// Returns the INTEVT code of what it accepted.
    pub fn offer(&mut self, cpu: &mut Cpu) -> Option<u32> {
        if self.nmi_pending() && cpu.nmi(self.icr & u32::from(ICR_NMIB) != 0) {
            self.nmi_pending = 0;
            self.icr &= !u32::from(ICR_NMIB);
            return Some(Interrupt::Nmi.code());
        }
        self.request()
            .filter(|request| cpu.interrupt(request.code, request.level))
            .map(|request| request.code)
    }
}

impl Default for Intc {
    fn default() -> Self {
        Self::new()
    }
}
