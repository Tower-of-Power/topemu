// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Neo Geo family.

use crate::{DebugError, NeoBanksDebug, NeoSystemDebug, Probe, Time};

/// Instruction responsible for a retained Neo Geo observation. The PC
/// is logical. Only a sampled opcode can supply the mapping.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoGeoProducerPc {
    pub pc: u32,
    pub mapping: Option<crate::evidence::InstructionMapping>,
}

/// A transfer's initiating instruction and first observed destination.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NeoGeoTransfer {
    pub producer: Option<NeoGeoProducerPc>,
    pub destination: Option<crate::evidence::InstructionMapping>,
}

/// Passive initial mapping for one uninterrupted cycle history. The seed
/// describes the cut before the first effect, including a mid-run attach.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoGeoCycleSeed {
    pub cut: Time,
    pub latch_bits: u8,
    pub banks: NeoBanksDebug,
}

/// Side-effect-free snapshot of the LSPC auto-animation counters and mode
/// latches at the current cut. Reading it never strobes an MMIO port or
/// advances hardware state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoGeoLspcCounters {
    /// Auto-animation frame counter (`0..=7`), matching `LSPCMODE` bits `2..=0`.
    pub animation: u8,
    /// Frame divider countdown until the next auto-animation step.
    pub animation_divider: u8,
    /// Configured auto-animation speed reload (`LSPCMODE` bits `15..=8`).
    pub animation_speed: u8,
    /// Whether auto-animation tile substitution is disabled (`LSPCMODE` bit 3).
    pub substitution_disabled: bool,
    /// Passive value `LSPCMODE` (`$3C0006`) would return at this cut.
    pub mode_read: u16,
    /// Current raster line.
    pub beam_line: u16,
    /// Current horizontal dot.
    pub beam_dot: u16,
    /// Whether the beam is in vertical blanking.
    pub vblank: bool,
}

/// A physical video write at the board's effect edge. A missing bank
/// denotes VRAM. Palette indices are relative to the selected bank.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoGeoVideoWrite {
    pub at: Time,
    pub bank: Option<u8>,
    pub index: u16,
    /// Lane-aligned payload. Only bytes selected by `lanes` are significant.
    pub value: u16,
    pub lanes: u8,
    /// Word ordinal within an atomic CD DMA start, absent for CPU stores.
    pub dma_beat: Option<u64>,
    /// Start edge of the initiating instruction, when captured.
    pub instruction_edge: Option<u64>,
    /// For DMA, the instruction that started the transfer.
    pub producer: Option<NeoGeoProducerPc>,
}

/// Word indices in a half-open range. A bank selects just that palette.
#[derive(Clone, Debug)]
pub struct NeoGeoVideoQuery {
    pub region: Option<NeoGeoVideoRegion>,
    pub bank: Option<u8>,
    pub indices: core::ops::Range<u16>,
    pub offset: usize,
    pub limit: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NeoGeoVideoRegion {
    Vram,
    Palette,
}

/// Oldest first, filtered before paging. Loss counts cover the entire log.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NeoGeoVideoPage {
    pub from: Time,
    pub cut: Time,
    pub dropped: u64,
    pub matched: usize,
    pub writes: alloc::vec::Vec<NeoGeoVideoWrite>,
}

/// Observed transfers for the same retained prefix as the physical CDL.
#[derive(Clone, Debug)]
pub struct NeoGeoEdges {
    pub edges: alloc::vec::Vec<crate::evidence::ObservedEdge>,
    pub evicted: u64,
    pub lost: u64,
}

/// Debugger methods of the Neo Geo family. Cartridge-only operations
/// return [`DebugError::Unsupported`] on the CD board.
pub trait NeoGeoProbeExt: Probe {
    /// Start a fresh physical CDL with observed transfers on the selected CPUs.
    ///
    /// # Errors
    /// Refused under an integrity claim or invalid for an empty selection.
    fn neogeo_start_edges(&mut self, config: crate::CdlConfig) -> Result<(), DebugError>;

    /// Read committed transfers, or `None` if capture is disabled.
    ///
    /// # Errors
    /// Refused under an integrity claim.
    fn neogeo_edges(&self) -> Result<Option<NeoGeoEdges>, DebugError>;

    /// Current cartridge P and M1 windows, split at overlays and ROM wraps.
    ///
    /// # Errors
    /// Unsupported on CD. Refused under an integrity claim.
    fn neogeo_rom_windows(
        &self,
    ) -> Result<alloc::vec::Vec<crate::evidence::InstructionMapping>, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Current cartridge symbol windows, including canonical board and RAM
    /// apertures. The analysis ROM roots remain restricted to P and M1.
    ///
    /// # Errors
    /// Unsupported on CD. Refused under an integrity claim.
    fn neogeo_symbol_windows(
        &self,
    ) -> Result<alloc::vec::Vec<crate::evidence::InstructionMapping>, DebugError> {
        self.neogeo_rom_windows()
    }

    /// Read at most 256 writes retained by last-writer tracking.
    ///
    /// # Errors
    /// Refused under an integrity claim, unavailable before tracking runs,
    /// or invalid for an out-of-range filter or page size.
    fn lspc_writes(&self, query: &NeoGeoVideoQuery) -> Result<NeoGeoVideoPage, DebugError>;

    /// Attribution for a retained call history boundary at this CPU edge.
    ///
    /// # Errors
    /// Refused under an integrity claim or invalid for an unknown CPU.
    fn neogeo_transfer(
        &self,
        _source: crate::SourceId,
        _edge: u64,
    ) -> Result<Option<NeoGeoTransfer>, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Mapping of the instruction responsible for a retained writer record.
    ///
    /// # Errors
    /// Refused under an integrity claim.
    fn neogeo_writer_pc(
        &self,
        write: crate::AppliedWrite,
    ) -> Result<Option<NeoGeoProducerPc>, DebugError>;

    /// Producing instruction of a retained CPU effect in the current
    /// physical evidence view. Speculative fetches have no producer PC.
    ///
    /// # Errors
    /// Refused under an integrity claim, unavailable without capture.
    fn neogeo_evidence_pc(
        &self,
        _event: crate::evidence::EvidenceKey,
    ) -> Result<Option<NeoGeoProducerPc>, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Start a fresh bounded cycle history, or release it when disabled.
    /// Read retained fragments with [`Probe::physical_evidence`]. While
    /// both captures are active, read returns the raw prefix (up to 8192
    /// fragments) and freeze returns the separate CDL history. Enabling
    /// CDL counts any displaced raw suffix as dropped.
    ///
    /// # Errors
    /// Refused under an integrity claim or for an invalid store dictionary.
    fn set_neogeo_cycle_capture(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Instruction responsible for a fragment in the frozen CDL prefix.
    /// The index refers to the same cut, even with separate raw cycle capture.
    ///
    /// # Errors
    /// Refused under an integrity claim, unavailable without logging.
    fn neogeo_cdl_pc(&self, _index: usize) -> Result<Option<NeoGeoProducerPc>, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Read a physical CDL v2 plane or the union for one installed store.
    /// The dictionary is available through [`Probe::physical_evidence`].
    ///
    /// # Errors
    /// Refused under an integrity claim, unavailable while logging is off,
    /// or invalid for an undeclared plane or out-of-range request.
    fn neogeo_cdl_read(
        &self,
        _store: crate::evidence::StoreId,
        _producer: Option<crate::evidence::ProducerId>,
        _offset: u64,
        _out: &mut [crate::CdlFlags],
    ) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Mapping at attach or the most recent discontinuity.
    ///
    /// # Errors
    /// Refused under an integrity claim and unavailable while disabled.
    fn neogeo_cycle_seed(&self) -> Result<NeoGeoCycleSeed, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether an observed run anchors the call journal at the current cut.
    /// An anchored journal can be empty if there were no transfers.
    ///
    /// # Errors
    /// Returns [`DebugError::Refused`] under an integrity claim.
    fn call_history_anchored(&self) -> Result<bool, DebugError>;

    /// Passive cartridge banks, protection and board state at one cut.
    ///
    /// # Errors
    /// Returns [`DebugError::Refused`] under an integrity claim.
    fn neogeo_system_view(&self) -> Result<NeoSystemDebug, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Passive readback of the LSPC auto-animation counters and mode latches at
    /// the current cut. Returns `None` when the session debugger gate refuses
    /// access (for example, under an active integrity claim).
    fn neogeo_lspc_counters(&self) -> Option<NeoGeoLspcCounters>;
}

/// Debugger commands of the Neo Geo family.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NeoGeoCommand {}

impl NeoGeoCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn NeoGeoProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}

/// One contiguous installation in Neo Geo CD physical RAM. The bytes
/// belong only to this interval. A later write may leave several live pieces.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NgcdOverlay {
    /// Original executable window, including superseded bytes. Non-code
    /// stores have no CPU scope.
    pub scope: Option<crate::evidence::LocationScope>,
    pub generation: crate::evidence::ImageGeneration,
    pub span: crate::evidence::PhysicalSpan,
    pub bytes: alloc::vec::Vec<u8>,
    pub active: alloc::vec::Vec<crate::evidence::PhysicalSpan>,
    pub event: crate::evidence::EvidenceKey,
    /// Absent for a first observation without a captured writer.
    pub writer: Option<crate::provenance::TransferKind>,
    pub pc: Option<u64>,
    pub source: Option<crate::evidence::PhysicalSpan>,
    /// Reserved for an independently proven loader attribution.
    pub label: Option<alloc::string::String>,
}

/// Bounded, oldest-first image history at a retained cut.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NgcdOverlays {
    pub cut: Time,
    /// Segment for new installations. Retained images keep their original
    /// occurrence IDs across a transfer restart under continuous observation.
    pub segment: crate::evidence::ContinuitySegment,
    pub images: alloc::vec::Vec<NgcdOverlay>,
    pub evicted: u64,
    pub dropped: u64,
    pub lost_continuity: bool,
}
