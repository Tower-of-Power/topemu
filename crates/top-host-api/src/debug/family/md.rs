// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Mega Drive, Mega-CD and 32X.

use crate::evidence::{EvidenceCut, EvidenceImage, EvidenceOrigin, EvidenceView, ObservedEdge};
use crate::{DebugError, Probe, SourceId, Time, observe::Sh2TraceEvent};
use alloc::{
    collections::VecDeque,
    string::String,
    sync::{Arc, Weak},
    vec::Vec,
};

mod cdc;
mod chains;
mod files;
pub use cdc::*;
pub use chains::*;
pub use files::*;

/// MD family capture, pinned before detaching the observer. The view
/// borrows only the retained journal. Images and edge aggregates are owned.
pub struct MdEdgeCut<'a> {
    pub view: EvidenceView<'a>,
    pub cut: Time,
    /// Expansion boards retain their physical adapter’s mapping revision.
    pub expansion_revision: Option<u64>,
    pub origins: Vec<EvidenceOrigin>,
    pub images: Vec<EvidenceImage>,
    pub edges: Vec<ObservedEdge>,
    pub evicted: u64,
    pub lost: u64,
    pub unavailable: u64,
    pub access: Weak<()>,
}

impl MdEdgeCut<'_> {
    /// Identify the sampled translation of an alias within its producer and
    /// store. A remap of the same PC to another physical bank changes it.
    #[must_use]
    pub const fn translation(logical: u64, physical: u64) -> u64 {
        logical.wrapping_sub(physical)
    }

    /// Lend the same frozen inputs as the shared physical evidence adapter.
    #[must_use]
    pub fn evidence(&self) -> EvidenceCut<'_> {
        EvidenceCut {
            view: self.view,
            cut: self.cut,
            mapping_revision: self.expansion_revision.unwrap_or(self.cut.edge),
            symbol_revision: 0,
            origins: &self.origins,
            images: &self.images,
            access: self.access.clone(),
        }
    }
}

/// Source byte of one physical DMA commit fragment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MdDmaLane {
    High,
    Low,
    Byte,
}

/// Register-selected layout of a committed byte. Indices start at zero.
/// Table membership does not prove that the renderer fetched the byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MdVdpAsset {
    Palette {
        entry: u32,
    },
    VerticalScroll {
        word: u32,
    },
    /// Each matching table has its own entry index. Any addressable pattern
    /// is a candidate, including bytes shared with tables.
    Vram {
        plane_a: Option<u32>,
        plane_b: Option<u32>,
        window: Option<u32>,
        sprite: Option<u32>,
        hscroll_word: Option<u32>,
        tile: Option<u32>,
        tile_bytes: u32,
        wide: bool,
        h40: bool,
        planes_known: bool,
    },
    /// No Mode 5 VRAM interpretation at this slot.
    Unclassified,
}

/// Work RAM byte sampled by bus DMA. The source span and logical alias
/// are in `transfer.source`. A missing sequence means no writer survives
/// before the sample in this segment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdWorkRamStage {
    pub writer_seq: Option<u64>,
}

/// One retained destination byte. Word commits share an event key and have
/// separate high and low rows so even split cartridge mappings stay exact.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdDmaRecord {
    pub transfer: crate::provenance::TransferRecord,
    pub kind: crate::DmaKind,
    pub target: crate::DmaDestSpace,
    pub asset: MdVdpAsset,
    pub staging: Option<MdWorkRamStage>,
    /// Edge of the control write arming this transfer, shared across beats.
    pub started_at: Time,
    pub source_start: Option<u32>,
    pub destination_start: u32,
    pub increment: u8,
    /// Bus words or internal fill/copy beats. Zero in R19:R20 means 65,536.
    pub length_beats: u32,
    pub beat: u32,
    /// Actual bus word or copy byte address, before physical mapping.
    pub source_address: Option<u32>,
    pub bank: Option<u16>,
    pub bus_time: Option<Time>,
    pub lane: MdDmaLane,
    /// Destination mask of the hardware commit (1 byte or 3 for both lanes).
    pub lanes: u8,
    /// The source counter crosses the indicated boundary after this beat.
    pub rollover_64k: bool,
    pub rollover_128k: bool,
}

/// DMA subset of the shared ordered writer ring, oldest first.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MdDmaProvenance {
    pub segment: crate::evidence::ContinuitySegment,
    pub cut: Time,
    pub counters: crate::provenance::ProvenanceCounters,
    pub records: Vec<MdDmaRecord>,
}

/// One structural observation. The PC identifies the instruction to inspect.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdCompressionSignal {
    pub name: &'static str,
    pub pc: u32,
}

/// A sampled DMA source whose retained 68000 writer PC matches the output.
/// The writer journal has no code-bank identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdCompressionStage {
    pub segment: u64,
    pub writer_seq: u64,
    pub dma_seq: u64,
    pub work_ram_offset: u64,
    pub target: crate::DmaDestSpace,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MdCompressionCandidate {
    /// Start of the observed instruction run, possibly inside a routine.
    pub entry_pc: u32,
    pub store: crate::evidence::StoreId,
    pub generation: u64,
    pub offset: u64,
    pub family: &'static str,
    pub confidence: &'static str,
    pub signals: Vec<MdCompressionSignal>,
    pub output_pc: u32,
    pub output_target: &'static str,
    pub staging: Option<MdCompressionStage>,
    pub caveats: Vec<&'static str>,
}

/// Passive inspection at one retained native MD cut.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MdCompressionReport {
    pub cut: Time,
    pub instructions: usize,
    /// Byte-journal loss is independent of the call edges used to split runs.
    pub dropped: u64,
    pub edge_evictions: u64,
    pub edge_losses: u64,
    pub unavailable_edges: u64,
    pub dma_available: bool,
    pub truncated: bool,
    pub candidates: Vec<MdCompressionCandidate>,
}

/// Physical 32X writer and the controller state sampled for this beat.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdMarsWriter {
    pub transfer: crate::provenance::TransferRecord,
    /// Latched CHCR. Absent for CPU writes and abandoned units.
    pub control: Option<u16>,
    /// Low two bits of the latched request selector (DRCR).
    pub request: Option<u8>,
    pub sampled_at: Option<Time>,
    /// Big-endian accepted bytes in the low bits, or the repeated autofill word.
    pub data: u32,
}

/// A successful FIFO read, including CPU reads and drains still awaiting
/// a DMA destination. Reading a slot does not overwrite its writer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdMarsDrain {
    pub edge: u64,
    pub producer: crate::evidence::ProducerId,
    pub channel: Option<u8>,
    pub offset: u8,
    pub word: u16,
}

/// Bounded cartridge 32X transfer history at the retained cut.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MdMarsProvenance {
    pub segment: crate::evidence::ContinuitySegment,
    pub cut: Time,
    pub counters: crate::provenance::ProvenanceCounters,
    pub records: Vec<MdMarsWriter>,
    pub drains: Vec<MdMarsDrain>,
    pub drains_evicted: u64,
}

/// Execution and logical operands in MD ticks, oldest first. Master IDs 3
/// and 4 identify the master and slave on both 32X boards. The configured
/// trace capacity counts events here, up to 16,384. The instruction log
/// retains its independent instruction capacity.
pub struct MdSh2Trace<'a> {
    pub events: &'a VecDeque<Sh2TraceEvent>,
    /// Events evicted or lost since clear, load or reconfiguration.
    pub dropped: u64,
}

/// A linear run of one store in an SH-2 address space, in bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdSh2Window {
    pub store: crate::evidence::StoreId,
    pub address: u32,
    pub offset: u32,
    pub len: u32,
}

/// Code storage one SH-2 can reach at the cut, and its live vector base.
/// Every window has a cached and a cache-through entry. SDRAM mirrors, the
/// cache data array and the frame buffers are omitted. The bytes are those of
/// the store, which a dirty or stale cache line can hide from the CPU.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MdSh2Map {
    pub producer: crate::evidence::ProducerId,
    pub vbr: u32,
    pub windows: Vec<MdSh2Window>,
}

/// Most segments of one processor. A map that needs more counts the rest.
pub const MAX_MD_SEGMENTS: usize = 512;

/// One range of a processor's address space over one physical store.
/// Every segment is readable.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MdSegment {
    /// `[A-Z0-9_]`, unique within the map.
    pub name: String,
    pub store: crate::evidence::StoreId,
    pub address: u32,
    /// Physical offset of the first byte.
    pub offset: u32,
    pub len: u32,
    pub write: bool,
    pub execute: bool,
    /// Value that selects an overlay, where the hardware numbers them.
    pub bank: Option<u16>,
    /// A selectable view. Default segments are the mapping at the cut.
    pub overlay: bool,
    /// Physical offset behind each address when the view does not advance
    /// linearly, `u32::MAX` for an undriven lane. Empty for a linear segment.
    pub lanes: Vec<u32>,
}

impl MdSegment {
    /// The stored byte this segment puts at a CPU address.
    #[must_use]
    pub fn physical(&self, address: u32) -> Option<u32> {
        let at = address.checked_sub(self.address)?;
        if at >= self.len {
            return None;
        }
        if self.lanes.is_empty() {
            return self.offset.checked_add(at);
        }
        self.lanes
            .get(at as usize)
            .copied()
            .filter(|&lane| lane != u32::MAX)
    }
}

/// Segments one processor can reach. Device ports are not storage and have
/// no segment. Mirrors inside one aperture are left out.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MdSegments {
    pub producer: crate::evidence::ProducerId,
    pub segments: Vec<MdSegment>,
    /// Views left out by [`MAX_MD_SEGMENTS`].
    pub omitted: u32,
}

/// MD-family trace and physical CDL selection, distinct from the sub 68000.
pub const MD_SSP1601_TRACE: crate::TraceCpuMask = crate::TraceCpuMask::from_bits(1 << 5);

/// Word-addressed program counter. Advertised only with an attached SVP.
/// The program view is read-only. Physical bytes are available via `md_svp`.
pub const MD_SSP1601: crate::DebugCpu = crate::DebugCpu {
    source: SourceId(7),
    name: "SSP1601",
    address_digits: 4,
    space: crate::AddressSpace(13),
    ram_start: 0,
};

/// Raw SSP1601 latches at a cut, including an instruction in flight.
/// ST is the stored value. Reading the snapshot never acknowledges a port.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdSvpRegisters {
    /// Instruction start when recoverable, distinct from the raw PC cursor.
    pub instruction_pc: Option<u16>,
    pub pc: u16,
    pub x: u16,
    pub y: u16,
    pub a: u32,
    pub p: u32,
    pub st: u16,
    pub pointers: [u8; 8],
    pub stack: [u16; 6],
    pub depth: u8,
    pub pipeline: &'static str,
    pub opcode: u16,
    /// PM0–4 and EXT5, indexed by selector. Each pair is a word cursor and mode.
    pub reads: [(u32, u16); 6],
    pub writes: [(u32, u16); 6],
    pub pmc_phase: &'static str,
    pub pmc_address: u16,
    pub pmc_mode: u16,
    pub displacement: i16,
    pub xst: u16,
    pub status: u16,
    pub halted: bool,
    pub inputs: u8,
    pub pending: u8,
}

/// Physical storage, in big-endian byte order, borrowed at the same cut.
pub struct MdSvp<'a> {
    pub cut: Time,
    pub registers: MdSvpRegisters,
    /// RAM0 followed by RAM1, 512 bytes each.
    pub data: &'a [u8],
    pub iram: &'a [u8],
    pub dram: &'a [u8],
    pub irom: Option<&'a [u8]>,
    /// External-port ROM window, including bytes hidden by program overlays.
    pub cart: &'a [u8],
}

impl MdSvp<'_> {
    /// Resolve a program word from backed bytes alone. Never substitute
    /// cartridge-boot emulation for missing internal ROM.
    #[must_use]
    pub fn program_word(&self, pc: u16) -> Option<u16> {
        let (bytes, word) = match pc {
            0..=0x03ff => (self.iram, pc),
            0x0400..=0xfbff => (self.cart, pc),
            0xfc00..=0xffff => (self.irom?, pc - 0xfc00),
        };
        let offset = usize::from(word) * 2;
        Some(u16::from_be_bytes([
            *bytes.get(offset)?,
            *bytes.get(offset + 1)?,
        ]))
    }
}

/// Parallel save aperture. Physical byte i is at start + i * stride.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdSaveWindow {
    pub start: u32,
    pub end_inclusive: u32,
    pub stride: u8,
}

/// One populated page or dense RAM plane, before the two CPUs are united.
pub struct MdCdlPlane<'a> {
    pub producer: crate::evidence::ProducerId,
    pub store: crate::evidence::StoreId,
    pub start: u64,
    pub flags: &'a [crate::CdlFlags],
}

/// Standalone MD has a cartridge journal and dense RAM coverage. No
/// instruction bytes or mapping generations are implied by these flags.
pub struct MdCdlCut<'a> {
    /// First eligible MD edge in the independent DMA ring.
    pub since: u64,
    /// Cartridge history resets since the start of the current RAM coverage.
    pub cartridge_discontinuities: u64,
    pub cut: Time,
    pub cartridge: crate::evidence::EvidenceView<'a>,
    pub planes: Vec<MdCdlPlane<'a>>,
    pub access: alloc::sync::Weak<()>,
}

pub use top_bus::observe::mcd::WordView as MdWordView;

/// Last accepted write to a physical Mega CD Word RAM pixel. The value
/// is the resulting packed byte. Device addresses are physical offsets.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdWordWriter {
    pub write: crate::AppliedWrite,
    pub logical: u32,
    pub offset: u32,
    pub mask: u8,
    pub view: MdWordView,
    pub bank: Option<u8>,
    pub priority: u8,
}

/// Retained installations across all executable RAM planes at one CDL cut.
/// The event on each installation is the original sample or committed beat.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MdOverlays {
    pub cut: Time,
    pub segment: crate::evidence::ContinuitySegment,
    pub stores: Vec<crate::evidence::StoreId>,
    pub images: Vec<crate::evidence::OverlayInstallation>,
    pub evicted: u64,
    pub dropped: u64,
    pub lost_continuity: bool,
}

/// First opcode byte at fetch. Linear and split Word RAM can select the
/// same byte at the same PC, so retain the observed view as well.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdTraceByte {
    pub store: crate::evidence::StoreId,
    pub offset: u32,
    pub word_view: Option<MdWordView>,
}

/// Debugger methods of the Mega Drive, Mega-CD and 32X.
pub trait MdProbeExt: Probe {
    /// Oldest-first executable RAM history for an active physical CDL.
    ///
    /// # Errors
    /// Unsupported on views without physical evidence, unavailable outside
    /// capture or across a gap, refused under integrity restrictions.
    fn md_overlays(&self) -> Result<MdOverlays, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Current contiguous symbol window for this CPU instance.
    ///
    /// # Errors
    /// Unsupported CPU, unavailable mapping or restricted debugger.
    fn md_symbol_scope(
        &self,
        _source: SourceId,
        _pc: u32,
    ) -> Result<crate::evidence::LocationScope, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Retained opcode lane. Never consult a later bank for a historic PC.
    fn md_trace_byte(&self, _seq: u64) -> Option<MdTraceByte> {
        None
    }

    /// Last writers of the high and low nibbles, in that order. A missing
    /// entry predates the current contiguous observation history.
    ///
    /// # Errors
    /// Unsupported on other boards, refused under integrity restrictions,
    /// or an invalid physical Word RAM address.
    fn md_word_writers(
        &self,
        _space: crate::AddressSpace,
        _offset: u64,
    ) -> Result<[Option<MdWordWriter>; 2], DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Read cartridge 32X FIFO drains and physical writer history.
    ///
    /// # Errors
    /// Unsupported on other boards, unavailable while disabled or across
    /// an unobserved gap, refused under integrity restrictions.
    fn md_mars_provenance(&self) -> Result<MdMarsProvenance, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Begin a fresh native MD CDL and observed transfer history together.
    ///
    /// # Errors
    /// Unsupported on boards without physical capture. Refused under integrity restrictions.
    fn md_start_edges(&mut self, _config: crate::CdlConfig) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Pin native MD observations or SVP cartridge coverage at one retained cut.
    ///
    /// # Errors
    /// Requires edge capture or an SVP cartridge log. Refused under integrity restrictions.
    fn md_edge_cut(&self) -> Result<MdEdgeCut<'_>, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Map a physical store in the board's dictionary to its MLB label key.
    fn md_label_key(&self, store: crate::evidence::StoreId) -> Option<crate::evidence::StoreId> {
        Some(store)
    }

    /// Length of an installed physical store for label interchange.
    fn md_store_len(&self, _store: crate::evidence::StoreId) -> Option<u64> {
        None
    }

    /// Save aperture when the board declares parallel storage.
    fn md_save_window(&self) -> Option<MdSaveWindow> {
        None
    }

    /// Borrow the standalone MD coverage planes at one retained cut.
    ///
    /// # Errors
    /// Unsupported on other boards, unavailable while disabled or refused by integrity policy.
    fn md_cdl_cut(&self) -> Result<MdCdlCut<'_>, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Read the bounded DMA history without enabling capture or advancing time.
    ///
    /// # Errors
    /// Unsupported outside native MD, unavailable while disabled, refused
    /// under integrity restrictions.
    fn md_dma_provenance(&self) -> Result<MdDmaProvenance, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Start a fresh CDC ring and transfer history, or freeze the current one.
    /// A frozen history stays readable until the next start or timeline change.
    ///
    /// # Errors
    /// Unsupported without a Mega CD. Refused under integrity restrictions.
    fn md_set_cdc_provenance(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Read the CDC history without starting it or advancing time.
    ///
    /// # Errors
    /// Unsupported without a Mega CD, unavailable before the first start or
    /// across an unobserved gap, refused under integrity restrictions.
    fn md_cdc_provenance(&self) -> Result<MdCdcProvenance, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Start a fresh multi-hop transfer history, or freeze the current one.
    /// A frozen history stays readable until the next start or timeline change.
    ///
    /// # Errors
    /// Unsupported outside the MD family. Refused under integrity restrictions.
    fn md_set_transfer_chains(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Trace bytes back through the transfers that brought them, without
    /// starting the capture or advancing time.
    ///
    /// # Errors
    /// Unsupported outside the MD family, unavailable before the first start
    /// or across an unobserved gap, an invalid target for a query without
    /// tracked bytes, refused under integrity restrictions.
    fn md_transfer_chains(&self, _query: &MdChainQuery) -> Result<MdTransferChains, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Files of a disc of the mounted set, as [`MdCdcSource::disc`] counts
    /// them, whichever disc is in the tray. The first call reads the image and
    /// can block on host I/O. The drive and the machine take no part in it.
    ///
    /// # Errors
    /// Unsupported without a Mega CD, `InvalidTarget` for a disc outside the
    /// set, refused under integrity restrictions. A disc whose files cannot be
    /// listed is no error: see [`MdDiscFiles::status`].
    fn md_disc_files(&self, _disc: u32) -> Result<Arc<MdDiscFiles>, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Identify possible decompression routines in the active edge capture.
    ///
    /// # Errors
    /// Unsupported without native MD edge capture. Refused in integrity mode.
    fn md_detect_compression(&self) -> Result<MdCompressionReport, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Inspect an attached SVP without granting execution or stop authority.
    ///
    /// # Errors
    /// Unsupported without the cartridge, refused under integrity restrictions.
    fn md_svp(&self) -> Result<MdSvp<'_>, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Read native cartridge or Mega CD physical coverage, optionally for one producer.
    /// Store and producer IDs come from the physical evidence dictionary.
    ///
    /// # Errors
    /// Returns an admission error, or `InvalidTarget` for an invalid range or plane.
    fn md_cartridge_cdl(
        &self,
        _store: crate::evidence::StoreId,
        _producer: Option<crate::evidence::ProducerId>,
        _offset: u64,
        _out: &mut [crate::CdlFlags],
    ) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Code windows and vector bases of the master and slave SH-2, in that order.
    ///
    /// # Errors
    /// Unsupported without a 32X, refused in integrity mode.
    fn md_sh2_maps(&self) -> Result<[MdSh2Map; 2], DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Default segments and selectable views of one processor at the cut.
    ///
    /// # Errors
    /// Unsupported processor or board, refused in integrity mode.
    fn md_segments(&self, _source: SourceId) -> Result<MdSegments, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Retained logical SH-2 events at the current cut.
    ///
    /// # Errors
    /// Unavailable without an active SH-2 trace, refused in integrity mode.
    fn md_sh2_trace(&self) -> Result<MdSh2Trace<'_>, DebugError> {
        Err(DebugError::Unavailable)
    }

    /// Accepted cut and the single physical 8 KiB Sound RAM image. The
    /// Z80's mirrored window, bus grant and reset state do not affect it.
    ///
    /// # Errors
    /// Refused under integrity restrictions. Unsupported on probes without
    /// live MD storage, including the Power Base Converter.
    fn md_sound_ram(&self) -> Result<(Time, &[u8]), DebugError>;

    /// The VDP's internal line counter at the current cut. `None` where the
    /// session cannot answer, as in integrity mode.
    ///
    /// This is not [`Probe::beam`]: no run stops at a beam position here.
    fn md_raster_line(&self) -> Option<u16>;

    /// What a read watch on this processor does not see. Show it where the user
    /// sets the watch. `None` when the watch reports every read.
    fn md_read_watch_note(&self, source: SourceId) -> Option<&'static str>;
}

/// Debugger commands of the Mega Drive, Mega-CD and 32X.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MdCommand {
    /// Start a fresh Mega CD CDC history, or freeze it.
    CdcProvenance(bool),
    /// Start a fresh multi-hop transfer history, or freeze it.
    TransferChains(bool),
}

impl MdCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match self {
            Self::CdcProvenance(_) | Self::TransferChains(_) => false,
        }
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, probe: &mut dyn MdProbeExt) -> Result<(), DebugError> {
        match self {
            Self::CdcProvenance(enabled) => probe.md_set_cdc_provenance(enabled),
            Self::TransferChains(enabled) => probe.md_set_transfer_chains(enabled),
        }
    }
}
