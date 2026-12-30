// SPDX-License-Identifier: MPL-2.0
//! Mega CD disc-to-memory history: the sectors the CDC stored in its 16 KiB
//! ring, and the transfers that took them out again.
//!
//! Addresses are physical. A transfer names its disc source as an LBA and a
//! raw byte offset (0..2352, sync pattern included), so a file extent of
//! 2048-byte user data starts 16 bytes in (Mode 1) or 24 (Mode 2 form 1).
//! [`MdDiscFiles`](super::MdDiscFiles) translates it to files of that disc.
//! Every transfer carries its own LBA and survives the eviction of its
//! sector row.

use crate::Time;
use crate::evidence::{ContinuitySegment, OccurrenceId, PhysicalSpan, StoreId};
use alloc::vec::Vec;
use core::ops::Range;

/// Bytes of the CDC ring.
pub const MD_CDC_RING_BYTES: u32 = 0x4000;

/// Decoder registers when it finished a stored block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdCdcBlock {
    pub at: Time,
    /// HEAD0-3: minute, second and frame in BCD, then the mode.
    pub header: [u8; 4],
    pub subheader: [u8; 4],
    /// STAT0-3.
    pub status: [u8; 4],
    /// CTRL0-1.
    pub control: [u8; 2],
}

/// Data layout the sector header declares.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MdCdcFormat {
    Mode0,
    Mode1,
    Mode2Form1,
    Mode2Form2,
    /// The header holds no CD-ROM mode.
    Unknown,
}

impl MdCdcBlock {
    /// Read from the header alone. The decoder can be set up for another
    /// format, which `error_free` then reports.
    #[must_use]
    pub const fn format(&self) -> MdCdcFormat {
        match self.header[3] {
            0 => MdCdcFormat::Mode0,
            1 => MdCdcFormat::Mode1,
            2 if self.subheader[2] & 0x20 != 0 => MdCdcFormat::Mode2Form2,
            2 => MdCdcFormat::Mode2Form1,
            _ => MdCdcFormat::Unknown,
        }
    }

    /// CRCOK: the error detection code matched.
    #[must_use]
    pub const fn error_free(&self) -> bool {
        self.status[0] & 0x80 != 0
    }

    /// UCEBLK: correction was on and the block still fails.
    #[must_use]
    pub const fn uncorrectable(&self) -> bool {
        self.status[0] & 1 != 0
    }

    /// CBLK: P/Q correction changed the block.
    #[must_use]
    pub const fn corrected(&self) -> bool {
        self.status[3] & 0x20 != 0
    }
}

/// One pass of a disc sector into the ring. A repeated read of the same LBA
/// is another row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdCdcSector {
    pub seq: u64,
    /// Position in the mounted set of the disc the sector came from.
    pub disc: Option<u32>,
    pub lba: i32,
    /// Raw offset of the 2,048 bytes of user data, from the sector on the
    /// disc: 16 in Mode 1, 24 in Mode 2 form 1. `None` in any other format.
    pub user: Option<u16>,
    /// Drive edges of the first and last stored byte.
    pub first: Time,
    pub last: Time,
    /// Ring address of the first stored byte. The span can wrap.
    pub ring: u16,
    /// Raw offset of the first stored byte, nonzero when the decoder started
    /// inside the sector.
    pub start: u16,
    pub bytes: u16,
    /// Absent while the decoder still works on the block, or when it never
    /// finished it.
    pub block: Option<MdCdcBlock>,
}

/// Which strobe took the bytes out of the CDC.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum MdCdcTransferKind {
    /// Main CPU reads of the host data port ($A12008).
    MainHost,
    /// Sub CPU reads of the host data port ($FF8008).
    SubHost,
    PcmDma,
    PrgDma,
    WordDma,
}

impl MdCdcTransferKind {
    pub const ALL: [Self; 5] = [
        Self::MainHost,
        Self::SubHost,
        Self::PcmDma,
        Self::PrgDma,
        Self::WordDma,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::MainHost => "main_host",
            Self::SubHost => "sub_host",
            Self::PcmDma => "pcm_dma",
            Self::PrgDma => "prg_dma",
            Self::WordDma => "word_dma",
        }
    }
}

/// DTTRG write that armed a transfer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdCdcRequest {
    /// Counts from one in each segment.
    pub id: u64,
    pub at: Time,
    pub ring: u16,
    /// DBC + 1. The program can abort earlier.
    pub length: u32,
}

/// Disc position of the first byte of a transfer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdCdcSource {
    /// [`MdCdcSector::seq`], valid even after that row was evicted.
    pub sector: u64,
    /// As in [`MdCdcSector::disc`]. A later disc change does not alter it.
    pub disc: Option<u32>,
    pub lba: i32,
    /// As in [`MdCdcSector::user`].
    pub user: Option<u16>,
    pub offset: u16,
}

/// Physical destination. Split (1M) Word RAM interleaves its two banks, so
/// successive words of one bank are four bytes apart.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdCdcDestination {
    pub store: StoreId,
    pub start: u32,
    pub interleaved: bool,
}

impl MdCdcDestination {
    const fn packed(offset: u32) -> u32 {
        (offset >> 2 << 1) | (offset & 1)
    }

    /// Physical offset of byte `index` of the transfer.
    #[must_use]
    pub const fn offset(&self, index: u32) -> u32 {
        if !self.interleaved {
            return self.start + index;
        }
        let packed = Self::packed(self.start) + index;
        (packed >> 1 << 2) | (self.start & 2) | (packed & 1)
    }

    /// The byte of an unbounded transfer that lands on `offset`.
    #[must_use]
    pub const fn index(&self, offset: u32) -> Option<u32> {
        if !self.interleaved {
            return offset.checked_sub(self.start);
        }
        if (offset ^ self.start) & 2 != 0 {
            return None;
        }
        Self::packed(offset).checked_sub(Self::packed(self.start))
    }
}

/// Successive bytes of one request with one source sector, a contiguous ring
/// span that does not wrap, and one destination layout.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdCdcTransfer {
    pub seq: u64,
    pub kind: MdCdcTransferKind,
    /// Absent when the request predates this segment or a loss.
    pub request: Option<MdCdcRequest>,
    /// When the first and last byte reached the destination.
    pub first: Time,
    pub last: Time,
    pub bytes: u32,
    /// Absent when the bytes were already in the gate as recording began.
    pub ring: Option<u16>,
    /// Absent when the bytes entered the ring outside this segment, or the
    /// program never filled that part of the ring.
    pub source: Option<MdCdcSource>,
    /// Absent for host reads. The CPU decides where that data goes.
    pub destination: Option<MdCdcDestination>,
}

impl MdCdcTransfer {
    /// Whether any byte landed inside `range` of `store`.
    #[must_use]
    pub fn touches(&self, store: StoreId, range: &Range<u64>) -> bool {
        self.destination.is_some_and(|to| {
            to.store == store
                && self.bytes != 0
                && if to.interleaved {
                    (0..self.bytes).any(|i| range.contains(&u64::from(to.offset(i))))
                } else {
                    let start = u64::from(to.start);
                    start < range.end && range.start < start + u64::from(self.bytes)
                }
        })
    }
}

/// Bytes of a transfer that installed (part of) an executable RAM generation,
/// as listed by [`MdOverlays`](super::MdOverlays).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdCdcGeneration {
    pub transfer: u64,
    pub generation: OccurrenceId,
    /// First byte within the transfer.
    pub offset: u32,
    pub span: PhysicalSpan,
    /// Bytes of `span` known to be current: no later write replaced them and
    /// the overlay capture lost nothing since.
    pub active: u32,
}

/// Bounded CDC history, oldest first.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MdCdcProvenance {
    pub segment: ContinuitySegment,
    /// The cut the history reaches. A stopped capture keeps its last one.
    pub cut: Time,
    pub running: bool,
    pub sectors: Vec<MdCdcSector>,
    pub transfers: Vec<MdCdcTransfer>,
    pub sectors_evicted: u64,
    pub transfers_evicted: u64,
    /// Observations over the per-run limit.
    pub dropped: u64,
    /// Losses after which the ring contents had to be treated as unknown.
    pub gaps: u64,
    /// Overlay segment of `generations`. `None` without an active physical
    /// CDL at this cut. A stopped capture keeps both as they were at the stop.
    pub overlays: Option<ContinuitySegment>,
    /// Ordered by transfer, then by the generation's ordinal.
    pub generations: Vec<MdCdcGeneration>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_word_ram_offsets_stay_in_their_bank() {
        let to = MdCdcDestination {
            store: StoreId(14),
            start: 0x102,
            interleaved: true,
        };
        let offsets: Vec<_> = (0..6).map(|i| to.offset(i)).collect();
        assert_eq!(offsets, [0x102, 0x103, 0x106, 0x107, 0x10a, 0x10b]);
        for (i, &offset) in offsets.iter().enumerate() {
            assert_eq!(to.index(offset), u32::try_from(i).ok());
        }
        assert_eq!(to.index(0x104), None);
        assert_eq!(to.index(0xfe), None);
        let odd = MdCdcDestination { start: 0x103, ..to };
        assert_eq!([odd.offset(0), odd.offset(1)], [0x103, 0x106]);
    }

    #[test]
    fn format_and_validity_come_from_the_header_and_status() {
        let mut block = MdCdcBlock {
            at: Time::drive(0),
            header: [0, 2, 0, 1],
            subheader: [0; 4],
            status: [0x80, 0, 0, 0],
            control: [0; 2],
        };
        assert_eq!(block.format(), MdCdcFormat::Mode1);
        assert!(block.error_free() && !block.uncorrectable() && !block.corrected());
        block.header[3] = 2;
        assert_eq!(block.format(), MdCdcFormat::Mode2Form1);
        block.subheader[2] = 0x20;
        assert_eq!(block.format(), MdCdcFormat::Mode2Form2);
    }
}
