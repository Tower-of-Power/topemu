// SPDX-License-Identifier: MPL-2.0
//! Multi-hop transfer history of the Mega Drive, Mega-CD and 32X: where the
//! bytes now in one memory came from, one transfer after another, back to a
//! disc sector, cartridge ROM or the CPU instruction that made them.
//!
//! Every hop names the row that was in the source memory when the transfer
//! read it, never the one that is there now. A chain covers only bytes for
//! which that holds at every hop, so an overwrite between two hops ends or
//! splits it.

use super::MdCdcSource;
use crate::Time;
use crate::evidence::ContinuitySegment;
use alloc::vec::Vec;
use core::ops::Range;

/// Physical memories a chain can pass through.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum MdChainStore {
    /// Cartridge ROM. Never written, so a chain ends there.
    Program,
    /// Mega-CD BIOS ROM. Never written.
    Bios,
    /// Cartridge save memory. Reads name it, but its writers are not kept.
    Sram,
    /// Mega-CD backup RAM cartridge. Its writers are not kept.
    Backup,
    WorkRam,
    SoundRam,
    PrgRam,
    WordRam,
    PcmRam,
    Vram,
    Cram,
    Vsram,
    Sdram,
    Frame0,
    Frame1,
    Palette,
    /// The eight word slots of the 32X DREQ FIFO.
    DreqFifo,
}

impl MdChainStore {
    pub const ALL: [Self; 17] = [
        Self::Program,
        Self::Bios,
        Self::Sram,
        Self::Backup,
        Self::WorkRam,
        Self::SoundRam,
        Self::PrgRam,
        Self::WordRam,
        Self::PcmRam,
        Self::Vram,
        Self::Cram,
        Self::Vsram,
        Self::Sdram,
        Self::Frame0,
        Self::Frame1,
        Self::Palette,
        Self::DreqFifo,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Program => "program",
            Self::Bios => "bios",
            Self::Sram => "sram",
            Self::Backup => "backup",
            Self::WorkRam => "work_ram",
            Self::SoundRam => "sound_ram",
            Self::PrgRam => "prg_ram",
            Self::WordRam => "word_ram",
            Self::PcmRam => "pcm_ram",
            Self::Vram => "vram",
            Self::Cram => "cram",
            Self::Vsram => "vsram",
            Self::Sdram => "sdram",
            Self::Frame0 => "frame0",
            Self::Frame1 => "frame1",
            Self::Palette => "palette",
            Self::DreqFifo => "dreq_fifo",
        }
    }

    /// Bytes whose writers are kept, which are the ones a query can select.
    /// `None` for a memory that only appears as a source.
    #[must_use]
    pub const fn tracked_bytes(self) -> Option<u32> {
        Some(match self {
            Self::Program | Self::Bios | Self::Sram | Self::Backup => return None,
            Self::WorkRam | Self::PcmRam | Self::Vram => 0x1_0000,
            Self::SoundRam => 0x2000,
            Self::PrgRam => 0x8_0000,
            Self::WordRam | Self::Sdram => 0x4_0000,
            Self::Frame0 | Self::Frame1 => 0x2_0000,
            Self::Cram => 0x80,
            Self::Vsram => 0x50,
            Self::Palette => 0x200,
            Self::DreqFifo => 16,
        })
    }
}

/// How successive bytes of a transfer lie in physical memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MdChainLayout {
    Linear,
    /// One bank of split (1M) Word RAM: successive words are four bytes apart.
    Interleaved,
    /// VRAM of an even word address: the two bytes of each word trade places.
    Swapped,
    /// The 16-byte DREQ FIFO.
    Ring,
}

impl MdChainLayout {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::Interleaved => "interleaved",
            Self::Swapped => "swapped",
            Self::Ring => "ring",
        }
    }
}

const fn packed(offset: u32) -> u32 {
    (offset >> 2 << 1) | (offset & 1)
}

/// Physical bytes in transfer order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdChainSpan {
    pub store: MdChainStore,
    /// Physical offset of the first byte, not necessarily the lowest.
    pub start: u32,
    pub layout: MdChainLayout,
}

impl MdChainSpan {
    /// Physical offset of byte `index`.
    #[must_use]
    pub const fn offset(&self, index: u32) -> u32 {
        match self.layout {
            MdChainLayout::Linear => self.start.wrapping_add(index),
            MdChainLayout::Interleaved => {
                let packed = packed(self.start).wrapping_add(index);
                (packed >> 1 << 2) | (self.start & 2) | (packed & 1)
            }
            MdChainLayout::Swapped => (self.start ^ 1).wrapping_add(index) ^ 1,
            MdChainLayout::Ring => self.start.wrapping_add(index) & 15,
        }
    }

    /// The first byte of an unbounded span that lies on `offset`.
    #[must_use]
    pub const fn index(&self, offset: u32) -> Option<u32> {
        match self.layout {
            MdChainLayout::Linear => offset.checked_sub(self.start),
            MdChainLayout::Interleaved => {
                if (offset ^ self.start) & 2 != 0 {
                    return None;
                }
                packed(offset).checked_sub(packed(self.start))
            }
            MdChainLayout::Swapped => (offset ^ 1).checked_sub(self.start ^ 1),
            MdChainLayout::Ring => Some(offset.wrapping_sub(self.start) & 15),
        }
    }

    /// The same span without its first `index` bytes.
    #[must_use]
    pub const fn skip(self, index: u32) -> Self {
        Self {
            start: self.offset(index),
            ..self
        }
    }
}

/// Processor behind a write or a copy loop.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MdChainCpu {
    Main,
    Z80,
    Sub,
    MasterSh2,
    SlaveSh2,
}

impl MdChainCpu {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Main => "main_68k",
            Self::Z80 => "z80",
            Self::Sub => "sub_68k",
            Self::MasterSh2 => "master_sh2",
            Self::SlaveSh2 => "slave_sh2",
        }
    }
}

/// Hardware that writes data it was not handed by another memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MdChainDevice {
    /// VDP DMA fill.
    VdpFill,
    /// 32X VDP autofill.
    MarsFill,
    /// Mega-CD stamp (rotation and scaling) engine.
    Stamp,
}

impl MdChainDevice {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::VdpFill => "vdp_fill",
            Self::MarsFill => "mars_fill",
            Self::Stamp => "stamp",
        }
    }
}

/// What moved the bytes of one hop.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MdChainHopKind {
    /// Mega-CD gate DMA from the CDC.
    CdcDma,
    /// VDP DMA from the 68000 bus.
    VdpDma,
    /// VDP DMA from VRAM to VRAM.
    VdpCopy,
    /// 68000 `MOVE` from memory to memory, or to a data port.
    CpuCopy(MdChainCpu),
    /// SH-2 DMA controller. Chip 0 is the master.
    Sh2Dma { chip: u8, channel: u8 },
}

impl MdChainHopKind {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::CdcDma => "cdc_dma",
            Self::VdpDma => "vdp_dma",
            Self::VdpCopy => "vdp_copy",
            Self::CpuCopy(_) => "cpu_copy",
            Self::Sh2Dma { .. } => "sh2_dma",
        }
    }
}

/// One transfer of a chain, clipped to the chain's bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdChainHop {
    /// Counts transfers within a segment. It strictly decreases along
    /// [`MdTransferChain::hops`].
    pub transfer: u64,
    pub kind: MdChainHopKind,
    /// Copying instruction, or the one that started a VDP DMA. For a copy
    /// loop, the instruction of the transfer's first byte.
    pub pc: Option<u32>,
    /// Absent when the memory it read is not known.
    pub source: Option<MdChainSpan>,
    pub destination: MdChainSpan,
    /// Position of the chain's first byte in the whole transfer.
    pub offset: u32,
    /// Bytes of the whole transfer.
    pub length: u32,
    /// First source read. Absent for the CDC, whose bytes left its ring
    /// earlier.
    pub sampled: Option<Time>,
    /// First and last commit of the whole transfer.
    pub first: Time,
    pub last: Time,
}

/// Where a chain ends, looking backward.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MdChainEnd {
    /// Disc position of the chain's first byte. Its `sector` counts decoded
    /// blocks within this history, not within a CDC capture.
    Disc(MdCdcSource),
    /// Read-only memory.
    Origin(MdChainSpan),
    /// A processor wrote the value. `at` is the latest write of the run that
    /// was recorded together, which can reach past this chain.
    CpuWrite {
        cpu: MdChainCpu,
        pc: Option<u32>,
        at: Time,
    },
    /// `at` as for `CpuWrite`.
    Generated { by: MdChainDevice, at: Time },
    /// The bytes were there when recording began, or came from somewhere this
    /// history does not follow.
    Unresolved,
    /// Observations were lost since, so an older writer cannot be named.
    Loss,
    /// The next transfer left the bounded history.
    Evicted,
    /// The query's depth left out further known transfers.
    Depth,
}

impl MdChainEnd {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Disc(_) => "disc",
            Self::Origin(_) => "origin",
            Self::CpuWrite { .. } => "cpu_write",
            Self::Generated { .. } => "generated",
            Self::Unresolved => "unresolved",
            Self::Loss => "loss",
            Self::Evicted => "evicted",
            Self::Depth => "depth",
        }
    }
}

/// Successive bytes with one history at every hop.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MdTransferChain {
    pub destination: MdChainSpan,
    pub bytes: u32,
    /// Newest first: the hop that wrote `destination`, then the one that
    /// wrote its source.
    pub hops: Vec<MdChainHop>,
    pub end: MdChainEnd,
}

/// Most hops one chain can list.
pub const MD_CHAIN_DEPTH: u32 = 64;

/// Which chains to list.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MdChainQuery {
    /// Destination memory, or all of them.
    pub store: Option<MdChainStore>,
    /// Physical bytes of `store`. Chains are clipped to it.
    pub range: Option<Range<u32>>,
    /// Known hops of the whole chain, whatever `depth` lists of them. A chain
    /// of more than [`MD_CHAIN_DEPTH`] counts as one of that many.
    pub min_hops: u32,
    pub max_hops: u32,
    /// Hops to list. A longer chain ends with [`MdChainEnd::Depth`].
    pub depth: u32,
    pub limit: usize,
    /// Resume at [`MdTransferChains::next`] of an earlier page. Only valid
    /// for the same segment and revision.
    pub from: Option<(MdChainStore, u32)>,
}

impl Default for MdChainQuery {
    fn default() -> Self {
        Self {
            store: None,
            range: None,
            min_hops: 1,
            max_hops: MD_CHAIN_DEPTH,
            depth: 16,
            limit: 256,
            from: None,
        }
    }
}

impl MdChainQuery {
    /// Whether the bounds select something that can exist.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let bytes = |store: MdChainStore| store.tracked_bytes().unwrap_or(0);
        let range = match (self.store, &self.range) {
            (None, None) => true,
            (None, Some(_)) => false,
            (Some(store), None) => bytes(store) != 0,
            (Some(store), Some(range)) => range.start < range.end && range.end <= bytes(store),
        };
        let from = self
            .from
            .is_none_or(|(store, offset)| offset < bytes(store));
        range
            && from
            && self.limit != 0
            && self.min_hops <= self.max_hops
            && (1..=MD_CHAIN_DEPTH).contains(&self.depth)
    }
}

/// One page of chains, ordered by destination store and physical offset.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MdTransferChains {
    pub segment: ContinuitySegment,
    /// Changes whenever the history does. A stopped capture keeps its last.
    pub revision: u64,
    /// The cut the history reaches. A stopped capture keeps its last one.
    pub cut: Time,
    pub running: bool,
    pub chains: Vec<MdTransferChain>,
    /// Where the next page starts.
    pub next: Option<(MdChainStore, u32)>,
    /// Transfers seen in this segment, and those no longer kept.
    pub transfers: u64,
    pub transfers_evicted: u64,
    /// Observations over the per-run limit.
    pub dropped: u64,
    /// Losses, each of which forgot every writer known until then.
    pub gaps: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offsets(store: MdChainStore, start: u32, layout: MdChainLayout) -> [u32; 6] {
        let span = MdChainSpan {
            store,
            start,
            layout,
        };
        let offsets = core::array::from_fn(|i| span.offset(u32::try_from(i).unwrap()));
        for (i, &offset) in offsets.iter().enumerate() {
            let i = u32::try_from(i).unwrap();
            assert_eq!(span.index(offset), Some(i));
            assert_eq!(span.skip(i).offset(0), offset);
            assert_eq!(span.skip(1).offset(i), span.offset(i + 1));
        }
        offsets
    }

    #[test]
    fn spans_follow_their_physical_layout() {
        use MdChainLayout::{Interleaved, Linear, Ring, Swapped};
        use MdChainStore::{DreqFifo, Vram, WordRam, WorkRam};
        assert_eq!(offsets(WorkRam, 7, Linear), [7, 8, 9, 10, 11, 12]);
        assert_eq!(
            offsets(WordRam, 0x102, Interleaved),
            [0x102, 0x103, 0x106, 0x107, 0x10a, 0x10b]
        );
        assert_eq!(
            offsets(Vram, 0x101, Swapped),
            [0x101, 0x100, 0x103, 0x102, 0x105, 0x104]
        );
        assert_eq!(offsets(DreqFifo, 13, Ring), [13, 14, 15, 0, 1, 2]);
    }

    #[test]
    fn queries_need_a_tracked_range() {
        let query = MdChainQuery::default();
        assert!(query.is_valid());
        let of = |store, range| MdChainQuery {
            store: Some(store),
            range,
            ..query.clone()
        };
        assert!(of(MdChainStore::Cram, Some(0..0x80)).is_valid());
        assert!(!of(MdChainStore::Cram, Some(0..0x81)).is_valid());
        // The VDP has 64 KiB of VRAM and 40 words of VSRAM.
        assert!(of(MdChainStore::Vram, Some(0..0x1_0000)).is_valid());
        assert!(!of(MdChainStore::Vram, Some(0..0x1_0001)).is_valid());
        assert!(of(MdChainStore::Vsram, Some(0..0x50)).is_valid());
        assert!(!of(MdChainStore::Vsram, Some(0..0x51)).is_valid());
        assert!(!of(MdChainStore::Cram, Some(4..4)).is_valid());
        assert!(!of(MdChainStore::Program, None).is_valid());
        let bare = MdChainQuery {
            range: Some(0..4),
            ..query.clone()
        };
        assert!(!bare.is_valid());
        let deep = MdChainQuery {
            depth: MD_CHAIN_DEPTH + 1,
            ..query
        };
        assert!(!deep.is_valid());
    }
}
