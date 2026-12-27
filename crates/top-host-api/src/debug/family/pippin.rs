// SPDX-License-Identifier: MPL-2.0
//! Pippin processor and board views (P-6 and P-7). All three address spaces span 32 bits.
//! The program counter and listing use the instruction space. Data loads
//! and stores have their own translation enable, BAT pairs and TLB.

use crate::{AccessKind, AddressSpace, DebugError, Probe, SourceId, Time};

pub const PIPPIN_CPU: SourceId = SourceId(0);
/// Effective instruction addresses, including execute protection.
pub const PIPPIN_INSTRUCTION: AddressSpace = AddressSpace(0);
/// Effective addresses as seen by a load.
pub const PIPPIN_DATA: AddressSpace = AddressSpace(1);
/// Physical bus addresses after translation.
pub const PIPPIN_PHYSICAL: AddressSpace = AddressSpace(2);

/// How the processor looked up this address, even on a fault.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PippinPath {
    Real,
    /// A valid block matched before the segment lookup.
    Block,
    /// Raw segment register, including the protection keys and VSID.
    Segment(u32),
}

/// Why an effective address has no usable physical translation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PippinFault {
    Protection,
    NoExecute,
    DirectStore,
    /// The software refill handler's vector offset, replacement way,
    /// comparison word and primary and secondary page table addresses.
    Miss {
        vector: u32,
        way: bool,
        compare: u32,
        hashes: [u32; 2],
    },
}

/// The result of translation alone. A mapped address can still be a hole
/// or a device for which the probe has no safe memory view.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinTranslation {
    pub effective: u32,
    pub access: AccessKind,
    pub path: PippinPath,
    pub physical: Result<u32, PippinFault>,
}

/// The interrupt controller before the 603 samples its external input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinInterrupts {
    /// Includes events hidden by the mask and pulses that have ended.
    pub latched: u32,
    /// Guest-visible events after masking.
    pub events: u32,
    pub mask: u32,
    pub levels: u32,
    pub output: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PippinDmaDirection {
    ToMemory,
    ToDevice,
}

/// An input or output descriptor, including while paused or awaiting writeback.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinTransfer {
    pub direction: PippinDmaDirection,
    pub next_address: u32,
    pub residual: u32,
}

/// DBDMA registers in device byte order, without fetching a descriptor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinDma {
    pub status: u32,
    pub command_pointer: u32,
    pub interrupt_select: u32,
    pub branch_select: u32,
    pub wait_select: u32,
    pub transfer: Option<PippinTransfer>,
}

/// MESH and the internal CD-ROM target. No FIFO or sector reads.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinScsi {
    /// Target phase lines MSG, C/D and I/O in bits 2..0, or 8 for bus free.
    pub phase: u8,
    /// MESH interrupt register before masking, and its output.
    pub pending: u8,
    pub interrupt: bool,
    pub dma_request: Option<PippinDmaDirection>,
    /// Only the first `cdb_len` bytes belong to the current command.
    pub cdb: [u8; 12],
    pub cdb_len: u8,
    pub status: u8,
    pub sense: [u8; 3],
    pub next_block: u32,
    pub blocks_left: u32,
    pub buffered_bytes: u32,
    pub tray_open: bool,
    pub locked: bool,
    /// Zero-based index on the tray, including when open.
    pub disc: Option<u8>,
}

/// Live register 3 and service state of a plugged device.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinAdbPort {
    /// The ID from [`PortSet::device`](crate::PortSet::device).
    pub device: u32,
    pub address: u8,
    pub handler: u8,
    pub service_enabled: bool,
    pub wants_service: bool,
    pub collided: bool,
}

/// One transaction at the instant Cuda dispatched it on the desktop bus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinAdbTransaction<'a> {
    pub at: Time,
    pub command: u8,
    /// Talk reply or Listen payload in wire order. Empty for no data.
    pub data: &'a [u8],
    pub service_request: bool,
}

/// VIA and Cuda at the same cut as the two ADB ports.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinCuda<'a> {
    /// VIA registers in RS3..RS0 select order, including IFR and IER.
    pub via: [u8; 16],
    /// Host TIP level on VIA PB5.
    pub tip: bool,
    /// Host BYTEACK level on VIA PB4.
    pub byteack: bool,
    /// Cuda's TREQ output to PB3, independent of the VIA port direction.
    pub treq: bool,
    pub ports: [Option<PippinAdbPort>; 2],
    /// Observation only. Cleared on reset and state restoration.
    pub last_adb: Option<PippinAdbTransaction<'a>>,
    /// Battery clock in seconds since 1904.
    pub seconds: u32,
    pub parameter_ram: &'a [u8; 256],
}

/// Pixels and lines including blanking, with half-open active bounds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinTiming {
    pub pixels: u16,
    pub lines: u16,
    pub left: u16,
    pub right: u16,
    pub top: u16,
    pub bottom: u16,
}

/// Timing latched by the running raster.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinRaster {
    pub timing: PippinTiming,
    pub line: u16,
    pub vertical_blank: bool,
}

/// Taos scan-out, clock generator and RGB colour table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinVideo<'a> {
    /// Byte offset in frame-buffer memory.
    pub first_pixel: usize,
    pub row_bytes: usize,
    /// One for indexed colour, two for direct RGB555.
    pub bytes_per_pixel: usize,
    pub scan_mode: u32,
    pub control: u32,
    pub pins: u32,
    pub levels: u32,
    pub enables: u32,
    pub interrupt: bool,
    /// Pixel rate in Hz as numerator and denominator.
    pub pixel_clock: (u64, u64),
    pub fields: u64,
    /// Live timing fields, possibly incomplete until the next control write.
    pub programmed: PippinTiming,
    /// Absent while the output is off.
    pub raster: Option<PippinRaster>,
    pub colours: &'a [[u8; 3]; 256],
}

/// AWACS register block and the eight registers inside the codec.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinAwacs {
    pub control: u32,
    pub command: u32,
    pub status: u32,
    pub clip_count: u32,
    pub byte_swap: bool,
    pub registers: [u16; 8],
    pub clocks_per_sample: u32,
}

/// Board panels at one published cut. Register values are in the device's
/// own order, before any 603 bus lane conversion.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinDevices<'a> {
    pub cut: Time,
    /// Physical base while PCI memory decoding is enabled.
    pub io_base: Option<u32>,
    /// Programmed memory-controller bank sizes.
    pub bank_sizes: u8,
    pub interrupts: PippinInterrupts,
    /// In channel number order. Audio uses 8 and 9, MESH uses 10.
    pub dma: [PippinDma; 11],
    pub scsi: PippinScsi,
    pub cuda: PippinCuda<'a>,
    pub video: PippinVideo<'a>,
    pub awacs: PippinAwacs,
    /// Raw chip array in save-image order, including during programming.
    pub flash: &'a [u8],
    /// Next autonomous change, if scheduled. This is not a ready flag.
    pub flash_next_change: Option<Time>,
}

pub trait PippinProbeExt: Probe {
    /// Inspect an instruction fetch, load or store at the current privilege.
    /// No bus access, exception entry or change of TLB replacement state.
    fn pippin_translation(&self, effective: u32, access: AccessKind) -> PippinTranslation;

    /// Inspect the board without advancing time or issuing any bus access.
    fn pippin_devices(&self) -> PippinDevices<'_>;
}

/// Family views are read-only. CPU rules use the shared probe.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PippinCommand {}

impl PippinCommand {
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// # Errors
    /// No family-specific commands are defined.
    pub fn apply(self, _probe: &mut dyn PippinProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
