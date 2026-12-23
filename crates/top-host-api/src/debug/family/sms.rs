// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Master System, Game Gear and SG-1000.

use alloc::vec::Vec;

use crate::{DebugError, Probe, Time};

/// A guest-fault rule of the Master System and Game Gear.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SmsFaultKind {
    /// Two data-port accesses closer than Sega's minimum while the VDP draws
    /// the picture.
    VdpSpacing,
    /// A Game Gear palette write while the beam draws the picture.
    PaletteInPicture,
    /// A read of an I/O port that no device of this console drives.
    UnclaimedPortRead,
}

impl SmsFaultKind {
    /// A stable identifier for logs and prompts.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::VdpSpacing => "sms-vdp-spacing",
            Self::PaletteInPicture => "gg-palette-in-picture",
            Self::UnclaimedPortRead => "sms-unclaimed-port-read",
        }
    }

    /// The spec statement behind the rule, with its confidence.
    #[must_use]
    pub const fn evidence(self) -> &'static str {
        match self {
            Self::VdpSpacing => {
                "SMS/GG VDP spec, VRAM and CRAM service time: Sega's programming limit in \
                 active video is 29 Z80 T-states between VDP accesses on the Master System \
                 and 28 on the Game Gear (official). What an overrun does to the pending \
                 access is unknown (U-0400)."
            }
            Self::PaletteInPicture => {
                "SMS/GG VDP spec, visible palette writes: Sega's Game Gear manual reports \
                 flicker when CRAM is written in the scanned area, even with the display \
                 disabled (official). The colour is stored."
            }
            Self::UnclaimedPortRead => {
                "SMS/GG port decode: no device answers this port on this console. A read of \
                 it returned the last fetched byte on the first Master System (measured for \
                 IN A,(n)) and $FF on the second (single-source). Which ports mirror the \
                 pads also differs between consoles. Other instructions are U-0440."
            }
        }
    }
}

/// One rule's finding since the detectors started or were last cleared.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SmsFinding {
    pub kind: SmsFaultKind,
    pub first: Time,
    pub last: Time,
    pub count: u64,
    /// The instruction of the first occurrence, when known.
    pub pc: Option<u16>,
    /// The picture line of the first occurrence. Zero for an unclaimed port.
    pub line: u16,
    /// T-states between the two accesses of the first occurrence. For a palette write,
    /// the source pixel column of the first occurrence. For an unclaimed port, its number.
    pub measured: u64,
    /// The documented minimum. Zero for the other rules.
    pub bound: u64,
    /// The shortest interval seen. Zero for the other rules.
    pub worst: u64,
}

/// What the detectors found.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SmsFaultsView {
    pub found: Vec<SmsFinding>,
}

/// Debugger methods of the Master System, Game Gear and SG-1000.
pub trait SmsProbeExt: Probe {
    /// Whether the guest-fault detectors run. `None` on a machine without them:
    /// the SG-1000 family, or a session in integrity mode.
    fn sms_faults_tracking(&self) -> Option<bool>;

    /// Start or stop the detectors. Stopping drops the findings.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    fn set_sms_faults(&mut self, enabled: bool) -> Result<(), DebugError>;

    /// The findings so far.
    ///
    /// # Errors
    /// Returns `Unavailable` when the detectors are off.
    fn sms_faults_view(&self) -> Result<SmsFaultsView, DebugError>;

    /// Drop the findings and keep the detectors running.
    ///
    /// # Errors
    /// Returns `Unavailable` when the detectors are off.
    fn clear_sms_faults(&mut self) -> Result<(), DebugError>;
}

/// Debugger commands of the Master System, Game Gear and SG-1000.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SmsCommand {
    /// Start or stop the guest-fault detectors.
    Faults(bool),
    ClearFaults,
}

impl SmsCommand {
    /// Whether the command is admitted only at a stable pause. Neither
    /// command needs one.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match self {
            Self::Faults(_) | Self::ClearFaults => false,
        }
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, probe: &mut dyn SmsProbeExt) -> Result<(), DebugError> {
        match self {
            Self::Faults(enabled) => probe.set_sms_faults(enabled),
            Self::ClearFaults => probe.clear_sms_faults(),
        }
    }
}
