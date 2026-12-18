// SPDX-License-Identifier: MPL-2.0
//! The Atari 2600 event viewer's data: chip accesses on the beam grid and the
//! cycle budget of each line.
//!
//! Positions are emulated counters, never pixels. `line` counts the lines of the
//! field from zero and `clock` counts colour clocks from the start of the line
//! (228 on an ordinary line). The position of an access is the colour clock on
//! which the chip sees it: a TIA write takes effect on the first colour clock
//! after its CPU cycle, so a write issued in the last cycle of a line lands on
//! clock 0 of the next one.

use alloc::vec::Vec;

use crate::Time;

/// Hard record limit per finalized or partial field. A busy kernel makes about
/// 20 000 chip accesses in a field; the limit leaves room for forced fields.
pub const MAX_A2600_FIELD_EVENTS: usize = 65_536;

/// The chip or board that took the access.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum A2600EventTarget {
    Tia,
    /// The RIOT's I/O ports and timer. Its RAM is not an event.
    Riot,
    /// A cycle outside the chips that changed the cartridge's bank map: a bank
    /// switch on a cartridge address, or on the stack page (see the session's
    /// module header).
    Cartridge,
}

/// One bus cycle that reached a chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A2600Event {
    /// The tick of the cycle's bus effect.
    pub tick: u64,
    pub line: u16,
    pub clock: u16,
    /// The instruction that issued the cycle, as fetched.
    pub pc: u32,
    pub target: A2600EventTarget,
    /// The address on the 13-bit bus.
    pub address: u16,
    pub write: bool,
    /// The byte written, or the byte the CPU read.
    pub value: u8,
    /// The cartridge changed which banks it maps on this cycle. A hotspot that
    /// decodes to a chip (3F, UA, 0840 are TIA addresses) carries it on that
    /// chip's event.
    pub bank_switch: bool,
}

impl A2600Event {
    /// The register this access names, when it names one.
    #[must_use]
    pub fn register(&self) -> Option<&'static str> {
        register_name(self.target, self.write, self.address)
    }
}

/// What a line is spent on.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum A2600Region {
    /// VSYNC is on.
    Vsync,
    /// Blanking before the picture.
    Vblank,
    /// The picture kernel.
    Kernel,
    /// Blanking after the picture.
    Overscan,
}

impl A2600Region {
    pub const ALL: [Self; 4] = [Self::Vsync, Self::Vblank, Self::Kernel, Self::Overscan];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Vsync => "VSYNC",
            Self::Vblank => "VBLANK",
            Self::Kernel => "Kernel",
            Self::Overscan => "Overscan",
        }
    }
}

/// The CPU time of one line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A2600LineBudget {
    pub line: u16,
    /// The region in force when the line began.
    pub region: A2600Region,
    /// Colour clocks in the line once it has ended (228, or fewer or more after
    /// an RSYNC strobe). `None` while the line is open.
    pub clocks: Option<u16>,
    /// CPU cycles that ran in the line.
    pub cycles: u16,
    /// A WSYNC strobe was written in the line.
    pub wsync: bool,
}

impl A2600LineBudget {
    /// The CPU cycles the line holds, three colour clocks each.
    #[must_use]
    pub fn capacity(&self) -> Option<u16> {
        self.clocks.map(|clocks| clocks / 3)
    }

    /// The cycles the CPU waited for the line to end, which WSYNC causes.
    #[must_use]
    pub fn held(&self) -> Option<u16> {
        self.capacity().map(|c| c.saturating_sub(self.cycles))
    }
}

/// The totals of a region over the lines that have ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A2600RegionBudget {
    pub region: A2600Region,
    pub lines: u32,
    pub cycles: u32,
    pub capacity: u32,
}

/// Owned observations from a retained interval of a field.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct A2600EventField {
    /// Set when the session finalizes the field.
    pub field_index: Option<u64>,
    pub start: Time,
    /// Exclusive retained cut for this interval.
    pub end: Time,
    /// The interval spans the whole field.
    pub complete: bool,
    /// Tick order, stable in observation order at ties.
    pub events: Vec<A2600Event>,
    /// One entry per line, in line order. The last may be open.
    pub lines: Vec<A2600LineBudget>,
    /// Events lost to the field record limit.
    pub lost: u64,
}

impl A2600EventField {
    /// Cycle totals by region over the lines that have ended, in region order.
    /// Regions with no line are left out.
    #[must_use]
    pub fn regions(&self) -> Vec<A2600RegionBudget> {
        A2600Region::ALL
            .into_iter()
            .filter_map(|region| {
                let mut total = A2600RegionBudget {
                    region,
                    lines: 0,
                    cycles: 0,
                    capacity: 0,
                };
                for line in self.lines.iter().filter(|line| line.region == region) {
                    if let Some(capacity) = line.capacity() {
                        total.lines += 1;
                        total.cycles += u32::from(line.cycles);
                        total.capacity += u32::from(capacity);
                    }
                }
                (total.lines != 0).then_some(total)
            })
            .collect()
    }
}

/// Owned snapshot of the event capture.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct A2600EventsView {
    /// Changes on clear, load, rewind or disable and re-enable.
    pub epoch: u64,
    /// The machine's cut now.
    pub cut: Time,
    /// Up to two finalized fields, oldest first, and one open interval.
    pub fields: Vec<A2600EventField>,
    /// Finalized fields evicted by the history limit.
    pub evicted_fields: u64,
    /// Forward gaps in the capture. Each gap drops the open interval, whose
    /// continuation was not observed.
    pub gaps: u64,
}

/// The TIA or RIOT register an access names. TIA addresses mirror every 64
/// bytes below $80 and RIOT ports every 32 bytes from $280.
#[must_use]
pub fn register_name(target: A2600EventTarget, write: bool, address: u16) -> Option<&'static str> {
    match target {
        A2600EventTarget::Tia => {
            let register = usize::from(address & 0x3f);
            if write {
                TIA_WRITE.get(register).copied()
            } else {
                TIA_READ.get(register & 0x0f).copied()
            }
        }
        A2600EventTarget::Riot => {
            let register = address & 0x1f;
            if write {
                match register {
                    0 => Some("SWCHA"),
                    1 => Some("SWACNT"),
                    2 => Some("SWCHB"),
                    3 => Some("SWBCNT"),
                    0x14 => Some("TIM1T"),
                    0x15 => Some("TIM8T"),
                    0x16 => Some("TIM64T"),
                    0x17 => Some("T1024T"),
                    _ => None,
                }
            } else {
                match register & 7 {
                    0 => Some("SWCHA"),
                    1 => Some("SWACNT"),
                    2 => Some("SWCHB"),
                    3 => Some("SWBCNT"),
                    4 | 6 => Some("INTIM"),
                    _ => Some("INSTAT"),
                }
            }
        }
        A2600EventTarget::Cartridge => None,
    }
}

const TIA_WRITE: [&str; 45] = [
    "VSYNC", "VBLANK", "WSYNC", "RSYNC", "NUSIZ0", "NUSIZ1", "COLUP0", "COLUP1", "COLUPF",
    "COLUBK", "CTRLPF", "REFP0", "REFP1", "PF0", "PF1", "PF2", "RESP0", "RESP1", "RESM0", "RESM1",
    "RESBL", "AUDC0", "AUDC1", "AUDF0", "AUDF1", "AUDV0", "AUDV1", "GRP0", "GRP1", "ENAM0",
    "ENAM1", "ENABL", "HMP0", "HMP1", "HMM0", "HMM1", "HMBL", "VDELP0", "VDELP1", "VDELBL",
    "RESMP0", "RESMP1", "HMOVE", "HMCLR", "CXCLR",
];

const TIA_READ: [&str; 14] = [
    "CXM0P", "CXM1P", "CXP0FB", "CXP1FB", "CXM0FB", "CXM1FB", "CXBLPF", "CXPPMM", "INPT0", "INPT1",
    "INPT2", "INPT3", "INPT4", "INPT5",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_decode_through_their_mirrors() {
        use A2600EventTarget::{Riot, Tia};
        assert_eq!(register_name(Tia, true, 0x02), Some("WSYNC"));
        assert_eq!(register_name(Tia, true, 0x42), Some("WSYNC"));
        assert_eq!(register_name(Tia, true, 0x2d), None);
        assert_eq!(register_name(Tia, false, 0x0c), Some("INPT4"));
        assert_eq!(register_name(Tia, false, 0x0f), None);
        assert_eq!(register_name(Riot, true, 0x296), Some("TIM64T"));
        assert_eq!(register_name(Riot, false, 0x284), Some("INTIM"));
        assert_eq!(register_name(Riot, false, 0x285), Some("INSTAT"));
    }

    #[test]
    fn budget_follows_the_line_length() {
        let line = A2600LineBudget {
            line: 3,
            region: A2600Region::Kernel,
            clocks: Some(228),
            cycles: 61,
            wsync: true,
        };
        assert_eq!((line.capacity(), line.held()), (Some(76), Some(15)));
        let open = A2600LineBudget {
            clocks: None,
            ..line
        };
        assert_eq!((open.capacity(), open.held()), (None, None));
    }
}

/// The guest-fault detectors' findings since capture started or was last cleared.
///
/// Each detector reports at most once per capture. The same findings reach the
/// frontend as guest notices with a prompt to copy (`guest`).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct A2600FaultsView {
    pub found: Vec<crate::guest::GuestDiagnostic>,
    /// Whether the RAM read-before-write detector is armed. It needs a power-on
    /// seen by the detectors, so a capture that starts mid-session waits for the
    /// next power cycle.
    pub ram_armed: bool,
}
