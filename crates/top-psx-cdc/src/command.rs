// SPDX-License-Identifier: MPL-2.0
//! The command numbers and response types of the controller. Names and
//! parameter lists follow the section titles of the hardware
//! specification (crate header, reference 1).

/// The response type in bits 2..0 of the interrupt flags
/// (crate header, note 2).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Interrupt {
    /// A sector or a position report is ready.
    DataReady = 1,
    /// Second response of a command.
    Complete = 2,
    /// First response of a command.
    Acknowledge = 3,
    /// End of an audio track or of the data.
    DataEnd = 4,
    /// The command failed.
    Error = 5,
}

/// A command the controller documents.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    /// `0x01`: returns the status byte.
    Nop,
    /// `0x02`: sets the target position (minute, second, sector).
    Setloc,
    /// `0x03`: plays audio, optionally from a track.
    Play,
    /// `0x04`.
    Forward,
    /// `0x05`.
    Backward,
    /// `0x06`: reads data sectors, with retry.
    ReadN,
    /// `0x07`.
    MotorOn,
    /// `0x08`.
    Stop,
    /// `0x09`.
    Pause,
    /// `0x0a`.
    Init,
    /// `0x0b`.
    Mute,
    /// `0x0c`.
    Demute,
    /// `0x0d`: sets the file and channel of the compressed audio filter.
    Setfilter,
    /// `0x0e`: writes the mode byte.
    Setmode,
    /// `0x0f`.
    Getparam,
    /// `0x10`: position from the last sector header read.
    GetlocL,
    /// `0x11`: position from the subchannel.
    GetlocP,
    /// `0x12`.
    SetSession,
    /// `0x13`: first and last track number.
    GetTn,
    /// `0x14`: start of a track.
    GetTd,
    /// `0x15`: seek in data mode.
    SeekL,
    /// `0x16`: seek in audio mode.
    SeekP,
    /// `0x19`: test commands, selected by the first parameter.
    Test,
    /// `0x1a`: disc identity.
    GetId,
    /// `0x1b`: reads sectors without retry.
    ReadS,
    /// `0x1c`.
    Reset,
    /// `0x1d`.
    GetQ,
    /// `0x1e`.
    ReadToc,
    /// `0x1f`.
    VideoCd,
    /// `0x50..=0x57`: the unlock sequence; the value is the low three
    /// bits of the number.
    Secret(u8),
}

impl Command {
    /// The command a number selects, or `None` for a number the
    /// documentation lists as unused; those answer with the unknown command
    /// error. Numbers `0x58..=0x5f` are
    /// documented as crashing the sub-CPU and are reported as undefined
    /// here.
    #[must_use]
    pub const fn from_number(number: u8) -> Option<Self> {
        Some(match number {
            0x01 => Self::Nop,
            0x02 => Self::Setloc,
            0x03 => Self::Play,
            0x04 => Self::Forward,
            0x05 => Self::Backward,
            0x06 => Self::ReadN,
            0x07 => Self::MotorOn,
            0x08 => Self::Stop,
            0x09 => Self::Pause,
            0x0a => Self::Init,
            0x0b => Self::Mute,
            0x0c => Self::Demute,
            0x0d => Self::Setfilter,
            0x0e => Self::Setmode,
            0x0f => Self::Getparam,
            0x10 => Self::GetlocL,
            0x11 => Self::GetlocP,
            0x12 => Self::SetSession,
            0x13 => Self::GetTn,
            0x14 => Self::GetTd,
            0x15 => Self::SeekL,
            0x16 => Self::SeekP,
            0x19 => Self::Test,
            0x1a => Self::GetId,
            0x1b => Self::ReadS,
            0x1c => Self::Reset,
            0x1d => Self::GetQ,
            0x1e => Self::ReadToc,
            0x1f => Self::VideoCd,
            0x50..=0x57 => Self::Secret(number & 7),
            _ => return None,
        })
    }

    /// The smallest and largest number of parameter bytes the command
    /// takes, as its documented parameter list reads. The test and
    /// unlock commands take a variable list, and the reset any number.
    #[must_use]
    pub const fn parameter_counts(self) -> (u8, u8) {
        match self {
            Self::Setloc => (3, 3),
            Self::Play => (0, 1),
            Self::Setfilter | Self::GetQ => (2, 2),
            Self::Setmode | Self::SetSession | Self::GetTd => (1, 1),
            Self::Test => (1, 16),
            Self::VideoCd => (6, 6),
            Self::Secret(_) | Self::Reset => (0, 16),
            _ => (0, 0),
        }
    }

    /// True for the commands documented with a second response.
    #[must_use]
    pub const fn has_second_response(self) -> bool {
        matches!(
            self,
            Self::MotorOn
                | Self::Stop
                | Self::Pause
                | Self::Init
                | Self::SetSession
                | Self::SeekL
                | Self::SeekP
                | Self::GetId
                | Self::GetQ
                | Self::ReadToc
        )
    }
}
