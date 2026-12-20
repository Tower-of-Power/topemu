// SPDX-License-Identifier: MPL-2.0
//! Optional 3DO debugger observations at the modeled hardware edge.

use crate::CycleKind;

/// Live CLIO raster counters at an event, including diagnostic retiming.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TdoRasterStamp {
    pub tick: u64,
    pub field: u64,
    pub line: u16,
    pub dot: u16,
}

/// Bus client responsible for an observed transfer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TdoTransferSource {
    Pbus,
    Xbus,
    Audio,
    Vdl,
    Sport,
}

/// A status packet or command in wire order, with unused bytes zeroed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TdoMeiPacket {
    pub bytes: [u8; 32],
    pub len: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TdoSystemEvent {
    FieldStart,
    VBlank(bool),
    /// Change to the effective CLIO `INT0`/`INT1` pending words.
    Interrupts {
        before: [u32; 2],
        after: [u32; 2],
    },
    /// A comparator pulse, even if its pending bit was already set.
    Vint(u8),
    Fiq {
        asserted: bool,
        visible_at: u64,
    },
    CelBusy(bool),
    Transfer {
        source: TdoTransferSource,
        kind: CycleKind,
        address: u32,
        data: u32,
    },
    MeiCommand(TdoMeiPacket),
    MeiResponse(TdoMeiPacket),
    MeiSector {
        frame: u32,
        double_speed: bool,
        media: [u8; 32],
    },
}
