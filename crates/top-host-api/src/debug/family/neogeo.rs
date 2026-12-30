// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Neo Geo AES and MVS.

use crate::{DebugError, NeoBanksDebug, NeoSystemDebug, Probe, Time};

/// Instruction responsible for a retained cartridge observation. The PC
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

/// Debugger methods of the Neo Geo AES and MVS.
pub trait NeoGeoProbeExt: Probe {
    /// Attribution for a retained call history boundary at this CPU edge.
    ///
    /// # Errors
    /// Refused under an integrity claim or invalid for an unknown CPU.
    fn neogeo_transfer(
        &self,
        source: crate::SourceId,
        edge: u64,
    ) -> Result<Option<NeoGeoTransfer>, DebugError>;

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
        event: crate::evidence::EvidenceKey,
    ) -> Result<Option<NeoGeoProducerPc>, DebugError>;

    /// Start a fresh bounded cycle history, or release it when disabled.
    /// Read retained fragments with [`Probe::physical_evidence`]. While
    /// both captures are active, read returns the raw prefix (up to 8192
    /// fragments) and freeze returns the separate CDL history. Enabling
    /// CDL counts any displaced raw suffix as dropped.
    ///
    /// # Errors
    /// Refused under an integrity claim or for an invalid store dictionary.
    fn set_neogeo_cycle_capture(&mut self, enabled: bool) -> Result<(), DebugError>;

    /// Read a physical CDL v2 plane or the union for one installed store.
    /// The dictionary is available through [`Probe::physical_evidence`].
    ///
    /// # Errors
    /// Refused under an integrity claim, unavailable while logging is off,
    /// or invalid for an undeclared plane or out-of-range request.
    fn neogeo_cdl_read(
        &self,
        store: crate::evidence::StoreId,
        producer: Option<crate::evidence::ProducerId>,
        offset: u64,
        out: &mut [crate::CdlFlags],
    ) -> Result<(), DebugError>;

    /// Mapping at attach or the most recent discontinuity.
    ///
    /// # Errors
    /// Refused under an integrity claim and unavailable while disabled.
    fn neogeo_cycle_seed(&self) -> Result<NeoGeoCycleSeed, DebugError>;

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
    fn neogeo_system_view(&self) -> Result<NeoSystemDebug, DebugError>;

    /// Passive readback of the LSPC auto-animation counters and mode latches at
    /// the current cut. Returns `None` when the session debugger gate refuses
    /// access (for example, under an active integrity claim).
    fn neogeo_lspc_counters(&self) -> Option<NeoGeoLspcCounters>;
}

/// Debugger commands of the Neo Geo AES and MVS.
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
    pub segment: crate::evidence::ContinuitySegment,
    pub images: alloc::vec::Vec<NgcdOverlay>,
    pub evicted: u64,
    pub dropped: u64,
    pub lost_continuity: bool,
}
