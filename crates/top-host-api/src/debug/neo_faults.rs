// SPDX-License-Identifier: MPL-2.0
//! The Neo Geo family guest-fault detectors' findings (T-NEO-DBG7).
//!
//! # Overview
//!
//! A detector is a passive check that tells a developer where a program leans on
//! behaviour the hardware does not promise. Opt-in: nothing is collected until
//! [`Probe::set_neo_faults`] turns the detectors on, and turning them on moves a
//! session from the play path to the observed path (the cost of a breakpoint).
//! Findings are host-only session metadata: never serialized, never part of a
//! savestate, a digest or the identity witness, and collecting them changes nothing the
//! machine does.
//!
//! Each detector keeps one [`NeoFinding`] per capture. Later occurrences raise its
//! [`NeoFinding::count`] and move its [`NeoFinding::worst`], so a program that breaks a
//! rule every field does not flood the view.
//!
//! # Detectors and their evidence
//!
//! | Kind | Rule | Evidence |
//! |---|---|---|
//! | [`NeoFaultKind::VramSpacing`] | Two 68000 accesses to the LSPC VRAM ports closer than the SNK minimum | LSPC §1.1, SNK Hardware pp. 7–8 (official) |
//! | [`NeoFaultKind::WatchdogNearExpiry`] | The armed watchdog went more than 7/8 of its period without a kick | S-NG-SYS quirk 14, U-2407 |
//! | [`NeoFaultKind::SpriteOverflow`] | More than 96 sprites eligible on a displayed line | LSPC §2.4, SNK Hardware pp. 4 and 18 (official) |
//! | [`NeoFaultKind::CommandNmiDisabled`] | A sound command posted while the Z80 had its NMI disabled | S-NG-SYS quirk 10, U-2405 |
//! | [`NeoFaultKind::LspcLowByteWrite`] | A 68000 byte write to the odd address of an LSPC register | S-NG-SYS quirk 8, LSPC §1 (consensus) |
//! | [`NeoFaultKind::PaletteInPicture`] | A 68000 palette access while the beam draws the picture | LSPC §4, visibility contract, U-0734 (single-source) |
//! | [`NeoFaultKind::OpenBusRead`] | A 68000 data read of an address that nothing drives | S-NG-SYS quirk 19, U-2401 (references differ) |
//!
//! Where the evidence leaves a point open the detector reports only what the evidence
//! supports and the point is an unknown: U-2438 (the measurement points of SNK's access
//! intervals) and U-2439 (the NMI gate after a reset).

use alloc::vec::Vec;

use crate::{SourceId, Time};

/// A guest-fault detector of the Neo Geo family.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum NeoFaultKind {
    /// Two 68000 accesses to the LSPC VRAM ports closer than SNK's minimum interval.
    VramSpacing,
    /// The armed watchdog went more than 7/8 of its period without a kick.
    WatchdogNearExpiry,
    /// More than 96 sprites are eligible on a displayed line.
    SpriteOverflow,
    /// A sound command was posted while the Z80 had its NMI disabled.
    CommandNmiDisabled,
    /// A 68000 byte write to the odd address of an LSPC register, which the chip ignores.
    LspcLowByteWrite,
    /// The 68000 used the palette RAM while the beam was drawing the picture.
    PaletteInPicture,
    /// The 68000 read an address that no device drives.
    OpenBusRead,
}

impl NeoFaultKind {
    /// Every detector, in the order the view lists them.
    pub const ALL: [Self; 7] = [
        Self::VramSpacing,
        Self::WatchdogNearExpiry,
        Self::SpriteOverflow,
        Self::CommandNmiDisabled,
        Self::LspcLowByteWrite,
        Self::PaletteInPicture,
        Self::OpenBusRead,
    ];

    /// A stable identifier for logs and settings.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::VramSpacing => "neo-vram-spacing",
            Self::WatchdogNearExpiry => "neo-watchdog-near-expiry",
            Self::SpriteOverflow => "neo-sprite-overflow",
            Self::CommandNmiDisabled => "neo-command-nmi-disabled",
            Self::LspcLowByteWrite => "neo-lspc-low-byte-write",
            Self::PaletteInPicture => "neo-palette-in-picture",
            Self::OpenBusRead => "neo-open-bus-read",
        }
    }

    /// A short title for the panel.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::VramSpacing => "VRAM access spacing below the SNK minimum",
            Self::WatchdogNearExpiry => "Watchdog about to expire",
            Self::SpriteOverflow => "More than 96 sprites on a line",
            Self::CommandNmiDisabled => "Z80 command posted with the NMI disabled",
            Self::LspcLowByteWrite => "Byte write to the low half of an LSPC register",
            Self::PaletteInPicture => "Palette access while the picture is drawn",
            Self::OpenBusRead => "Read of an address that nothing drives",
        }
    }

    /// The spec statement behind the rule, with its confidence.
    #[must_use]
    pub const fn evidence(self) -> &'static str {
        match self {
            Self::VramSpacing => {
                "LSPC spec 1.1: SNK recommends at least 16 CPU cycles from an address change \
                 to a data read and from a data write to an address write across the A15 zone, \
                 and 12 cycles from a data write to the next data write or same-zone address \
                 write (SNK Hardware pp. 7-8, official). The measurement points are U-2438."
            }
            Self::WatchdogNearExpiry => {
                "Board spec quirk 14: the watchdog expires 3,244,030 master clocks after the last \
                 kick and resets the machine (consensus of MAME and Geolith, U-2407). The 7/8 \
                 threshold is the debugger's policy, not a hardware figure."
            }
            Self::SpriteOverflow => {
                "LSPC spec 2.4: the chip assigns 96 slots per line and loses the higher-priority \
                 sprites at overflow (SNK Hardware pp. 4 and 18, official)."
            }
            Self::CommandNmiDisabled => {
                "Board spec quirk 10: a command raises the Z80 NMI only when the Z80 has enabled \
                 NMIs (consensus); whether the NMI is level or pulse differs between references \
                 (U-2405). The NMI gate after a reset is U-2439."
            }
            Self::LspcLowByteWrite => {
                "Board spec quirk 8: a byte write to the odd address of an LSPC register is \
                 ignored, and one to the even address is copied into both halves of the \
                 register (consensus of MAME and Geolith). Registers need word writes."
            }
            Self::PaletteInPicture => {
                "LSPC spec, visibility contract: a palette access during active display takes the \
                 colour output bus and shows the accessed colour for a moment (single source: \
                 the NeoGeo Development Wiki). TopEmu does not draw this. The exact window is \
                 U-0734."
            }
            Self::OpenBusRead => {
                "Board spec quirk 19: no device answers such a read, and the references return \
                 different values. MAME gives the next instruction word, Geolith and FBNeo give \
                 all ones. What a console returns is U-2401."
            }
        }
    }
}

/// Which SNK interval a [`NeoFaultKind::VramSpacing`] finding broke.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NeoSpacingRule {
    /// An address write followed by a data read.
    AddressToRead,
    /// A data write followed by an address write that crosses the A15 zone.
    DataToCrossingAddress,
    /// A data write followed by a data write or a same-zone address write.
    DataToNext,
}

/// One detector's finding since the capture started or was last cleared.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoFinding {
    pub kind: NeoFaultKind,
    /// When the first occurrence happened.
    pub first: Time,
    /// When the latest occurrence happened.
    pub last: Time,
    /// Occurrences since the capture started or was cleared.
    pub count: u64,
    /// The CPU that broke the rule, when one did.
    pub source: Option<SourceId>,
    /// The instruction that did, when known.
    pub pc: Option<u32>,
    /// The measured quantity of the first occurrence: CPU cycles between two accesses,
    /// ticks since the last kick, sprites on the line, the sound command, or the address of
    /// the ignored LSPC write, of the palette access or of the open-bus read.
    pub measured: u64,
    /// The bound the measurement crossed, in the same unit. Zero where there is none.
    pub bound: u64,
    /// The worst measurement seen: the smallest spacing, or the largest of the others.
    pub worst: u64,
    /// The displayed line, for [`NeoFaultKind::SpriteOverflow`] and
    /// [`NeoFaultKind::PaletteInPicture`].
    pub line: Option<u16>,
    /// The interval broken, for [`NeoFaultKind::VramSpacing`].
    pub rule: Option<NeoSpacingRule>,
}

/// What the detectors found.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NeoFaultsView {
    /// One finding per detector that fired, in [`NeoFaultKind::ALL`] order.
    pub found: Vec<NeoFinding>,
    /// Intervals the detectors could not see (a load, a rewind, unobserved execution, or a
    /// pass that overflowed its staging). State that spans one is forgotten, so a finding
    /// that needed it is not made.
    pub gaps: u64,
    /// Monotonic discontinuity epoch (clear, load, rewind, integrity).
    pub epoch: u64,
}
