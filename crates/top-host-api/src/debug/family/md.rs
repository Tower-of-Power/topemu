// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Mega Drive, Mega-CD and 32X.

use crate::{DebugError, Probe, SourceId, Time, observe::Sh2TraceEvent};
use alloc::{collections::VecDeque, vec::Vec};

/// Source byte of one physical DMA commit fragment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MdDmaLane {
    High,
    Low,
    Byte,
}

/// One retained destination byte. Word commits share an event key and have
/// separate high and low rows so even split cartridge mappings stay exact.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdDmaRecord {
    pub transfer: crate::provenance::TransferRecord,
    pub kind: crate::DmaKind,
    pub target: crate::DmaDestSpace,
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

/// Physical 32X writer and the controller state sampled for this beat.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdMarsWriter {
    pub transfer: crate::provenance::TransferRecord,
    /// Latched CHCR. Absent for CPU writes and abandoned units.
    pub control: Option<u16>,
    /// Low two bits of the latched request selector (DRCR).
    pub request: Option<u8>,
    pub sampled_at: Option<Time>,
    /// Big-endian data in the low bits, restricted to accepted bytes.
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

/// Raw SSP1601 latches at a cut, including an instruction in flight.
/// ST is the stored value. Reading the snapshot never acknowledges a port.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdSvpRegisters {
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

/// Debugger methods of the Mega Drive, Mega-CD and 32X.
pub trait MdProbeExt: Probe {
    /// Read cartridge 32X FIFO drains and physical writer history.
    ///
    /// # Errors
    /// Unsupported on other boards, unavailable while disabled or across
    /// an unobserved gap, refused under integrity restrictions.
    fn md_mars_provenance(&self) -> Result<MdMarsProvenance, DebugError> {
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

    /// Inspect an attached SVP without granting execution or stop authority.
    ///
    /// # Errors
    /// Unsupported without the cartridge, refused under integrity restrictions.
    fn md_svp(&self) -> Result<MdSvp<'_>, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Read native cartridge coverage, optionally for one producing CPU.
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
pub enum MdCommand {}

impl MdCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn MdProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
