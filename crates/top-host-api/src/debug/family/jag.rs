// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Atari Jaguar and Jaguar CD.

use alloc::{string::String, vec::Vec};

use crate::{DebugError, JagDsaWord, JagHistory, JagSector, Probe};

/// Debugger methods of the Atari Jaguar and Jaguar CD.
pub trait JagProbeExt: Probe {
    /// The retained CD BIOS calls, while
    /// [`JagDeviceCapture::CdBios`](crate::JagDeviceCapture::CdBios) is on.
    fn jag_cd_bios_view(&self) -> Option<JagCdBiosView>;

    /// Copy the virtual files only when the player requests an export.
    fn jag_host_view(&self, export: bool) -> Option<JagHostView>;

    /// Submit one line at the next Jaguar input cut.
    ///
    /// # Errors
    /// Refuses playback, a missing or full keyboard queue, or an invalid line.
    fn jag_skunkboard_line(&mut self, line: &str) -> Result<(), DebugError>;
}

/// Development cartridge controls in the text console.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct JagHostView {
    /// Free input slots, absent on GameDrive and during movie playback.
    pub input_space: Option<usize>,
    /// A snapshot for explicit export. Paths are relative to the virtual card.
    pub files: Option<Vec<(String, Vec<u8>)>>,
}

/// A CD BIOS call, in jump table order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JagCdBiosCall {
    Init,
    Mode,
    Ack,
    Jeri,
    Spin,
    Stop,
    Mute,
    Unmute,
    Pause,
    Unpause,
    Read,
    StopRead,
    Setup,
    Pointer,
    Oversample,
    ReadToc,
    InitMarker,
    InitFast,
    SwitchDisc,
}

impl JagCdBiosCall {
    pub const ALL: [Self; 19] = [
        Self::Init,
        Self::Mode,
        Self::Ack,
        Self::Jeri,
        Self::Spin,
        Self::Stop,
        Self::Mute,
        Self::Unmute,
        Self::Pause,
        Self::Unpause,
        Self::Read,
        Self::StopRead,
        Self::Setup,
        Self::Pointer,
        Self::Oversample,
        Self::ReadToc,
        Self::InitMarker,
        Self::InitFast,
        Self::SwitchDisc,
    ];

    /// The name in Atari's documentation.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Init => "CD_init",
            Self::Mode => "CD_mode",
            Self::Ack => "CD_ack",
            Self::Jeri => "CD_jeri",
            Self::Spin => "CD_spin",
            Self::Stop => "CD_stop",
            Self::Mute => "CD_mute",
            Self::Unmute => "CD_umute",
            Self::Pause => "CD_paus",
            Self::Unpause => "CD_upaus",
            Self::Read => "CD_read",
            Self::StopRead => "CD_uread",
            Self::Setup => "CD_setup",
            Self::Pointer => "CD_ptr",
            Self::Oversample => "CD_osamp",
            Self::ReadToc => "CD_getoc",
            Self::InitMarker => "CD_initm",
            Self::InitFast => "CD_initf",
            Self::SwitchDisc => "CD_switch",
        }
    }

    /// Whether the call is documented to set `err_flag`.
    #[must_use]
    pub const fn sets_err_flag(self) -> bool {
        !matches!(
            self,
            Self::Init
                | Self::Jeri
                | Self::Setup
                | Self::Pointer
                | Self::ReadToc
                | Self::InitMarker
                | Self::InitFast
                | Self::SwitchDisc
        )
    }
}

/// What a returned call left behind, limited to what it documents.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JagCdBiosResult {
    None,
    /// The raw longword at `$3E00`. Its meaning depends on the revision.
    ErrFlag(u32),
    /// A0 and A1.
    Pointers([u32; 2]),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JagCdBiosEnd {
    Running,
    Returned {
        at: u64,
        result: JagCdBiosResult,
    },
    /// The console was reset during the call.
    Reset {
        at: u64,
    },
    /// Another call reused its stack position, so it can no longer return.
    Abandoned {
        at: u64,
    },
}

impl JagCdBiosEnd {
    /// The tick the call ended at.
    #[must_use]
    pub const fn at(self) -> Option<u64> {
        match self {
            Self::Running => None,
            Self::Returned { at, .. } | Self::Reset { at } | Self::Abandoned { at } => Some(at),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct JagCdBiosRow {
    pub start: u64,
    pub call: JagCdBiosCall,
    pub return_pc: Option<u32>,
    /// D0 to D2 at entry, raw.
    pub data: [u32; 3],
    /// A0 and A1 at entry, raw.
    pub address: [u32; 2],
    /// The raw version word at `$3004`.
    pub version: Option<u16>,
    pub end: JagCdBiosEnd,
}

#[derive(Clone, Debug, Default)]
pub struct JagCdBiosView {
    pub calls: JagHistory<JagCdBiosRow>,
    pub dsa: JagHistory<(u64, JagDsaWord)>,
    pub sectors: JagHistory<JagSector>,
}

/// Debugger commands of the Atari Jaguar and Jaguar CD.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum JagCommand {
    SkunkboardLine(String),
}

impl JagCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match self {
            Self::SkunkboardLine(_) => false,
        }
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, probe: &mut dyn JagProbeExt) -> Result<(), DebugError> {
        match self {
            Self::SkunkboardLine(line) => probe.jag_skunkboard_line(&line),
        }
    }
}
