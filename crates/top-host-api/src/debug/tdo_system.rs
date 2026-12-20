// SPDX-License-Identifier: MPL-2.0
//! Passive 3DO system debugger data.

use alloc::{string::String, vec::Vec};

use top_time::Time;

pub use top_bus::tdo_observe::{TdoMeiPacket, TdoRasterStamp, TdoSystemEvent, TdoTransferSource};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TdoTimelineEvent {
    pub stamp: TdoRasterStamp,
    pub event: TdoSystemEvent,
}

/// A CEL busy interval clipped to the retained history or the current cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TdoCelBusySpan {
    pub start: Option<TdoRasterStamp>,
    pub end: Option<TdoRasterStamp>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TdoTimelineView {
    pub cut: Time,
    pub field: u64,
    pub oldest_field: u64,
    pub latest_field: u64,
    pub events: Vec<TdoTimelineEvent>,
    pub cel_busy: Vec<TdoCelBusySpan>,
    pub dropped: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TdoOperaRole {
    Volume,
    Directory,
    File,
    Padding,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TdoOperaMatch {
    pub path: String,
    pub role: TdoOperaRole,
    pub avatar: usize,
    pub logical_offset: u64,
    pub bytes: u32,
    pub interleaved: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TdoCdRecord {
    Command(TdoMeiPacket),
    Response(TdoMeiPacket),
    Sector {
        lba: Option<u32>,
        msf: (u8, u8, u8),
        speed: u8,
        /// Empty for unmapped sectors and media without a coherent Opera volume.
        paths: Vec<TdoOperaMatch>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TdoCdEntry {
    pub stamp: TdoRasterStamp,
    pub record: TdoCdRecord,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TdoCdView {
    pub cut: Time,
    pub entries: Vec<TdoCdEntry>,
    pub dropped: u64,
    pub opera_truncated: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TdoPbusDevice {
    #[default]
    Empty,
    Pad,
    Mouse,
    LightGun,
    Flightstick,
    ArcadeStick,
    ArcadePod,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TdoPbusPacket {
    pub device: TdoPbusDevice,
    pub len: usize,
    pub bytes: [u8; 9],
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TdoPbusSlot {
    pub live: TdoPbusPacket,
    pub latched: TdoPbusPacket,
    pub command: Option<u32>,
    pub gun_target: Option<u32>,
    pub gun_armed: Option<u32>,
    pub gun_hit: Option<u32>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TdoPbusView {
    pub cut: Time,
    pub slots: [TdoPbusSlot; 8],
    pub next_edge: Option<u64>,
    pub load_pending: bool,
    pub bits_shifted: u8,
    pub incoming_bit: u16,
    pub shift_word: u32,
    pub outgoing: [u32; 6],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TdoNvramStatus {
    Valid,
    Unformatted,
    Corrupt,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TdoNvramBlock {
    pub offset: usize,
    pub bytes: usize,
    pub next: usize,
    pub previous: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TdoNvramFile {
    pub block: TdoNvramBlock,
    pub name: String,
    pub byte_len: usize,
    pub data_offset: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TdoNvramView {
    pub status: TdoNvramStatus,
    pub label: String,
    /// Allocatable bytes in free blocks, excluding the existing free headers.
    pub free_bytes: Option<usize>,
    /// All remaining bytes, including filesystem metadata.
    pub used_bytes: Option<usize>,
    pub anchor: Option<TdoNvramBlock>,
    pub free: Vec<TdoNvramBlock>,
    pub files: Vec<TdoNvramFile>,
}
