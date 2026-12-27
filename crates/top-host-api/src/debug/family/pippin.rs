// SPDX-License-Identifier: MPL-2.0
//! Pippin processor, board, trace and Macintosh-aware views (P-6 through P-9).
//! All three address spaces span 32 bits.
//! The program counter and listing use the instruction space. Data loads
//! and stores have their own translation enable, BAT pairs and TLB.

use alloc::vec::Vec;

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

/// Registers written together on data storage and alignment exceptions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinDataFault {
    pub dar: u32,
    pub dsisr: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PippinTraceKind {
    Exception {
        /// Vector offset, independent of `MSR[IP]`.
        vector: u32,
        /// Effective entry address including the vector prefix.
        handler: u32,
        srr0: u32,
        srr1: u32,
        /// Absent when entry left DAR and DSISR untouched.
        data: Option<PippinDataFault>,
    },
    /// Physical input edge, including masked pulses. The source is the
    /// bit number in LEVELS. True asserts the line, false deasserts it.
    Level { source: u8, active: bool },
    /// Changed source bits are `before ^ after`. Bit 31 selects the mode.
    Mask { before: u32, after: u32 },
    /// A guest CLEAR write, before any resulting DMA lines fall.
    Clear { value: u32 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinTraceEvent {
    /// Device edge or start of the processor part taking the exception.
    pub at: Time,
    pub kind: PippinTraceKind,
}

/// Retained events at the published cut, oldest first. Equal ticks keep
/// observation order. Reset and successful state loads start a new history.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PippinTrace {
    pub cut: Time,
    pub capacity: usize,
    /// Events evicted since the history was last cleared.
    pub dropped: u64,
    pub entries: Vec<PippinTraceEvent>,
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

/// Hard cap on blocks returned by one Macintosh heap-zone walk.
pub const PIPPIN_MAC_MAX_ZONE_BLOCKS: usize = 4096;
/// Default block cap used when [`PippinProbeExt::pippin_mac`] summarizes
/// the low-memory heap zones.
pub const PIPPIN_MAC_SUMMARY_BLOCKS: usize = 512;
/// Hard cap on nodes visited when walking a zone's `hFstFree` list.
pub const PIPPIN_MAC_MAX_FREE_MP_WALK: usize = 256;

/// Classic Mac OS `Str31` Pascal string read passively from guest memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinMacPascalString {
    /// Raw length byte read from guest memory (may exceed 31 if malformed).
    pub raw_len: u8,
    /// Clamped length (`raw_len.min(31)`).
    pub len: u8,
    /// Raw `MacRoman` payload bytes; only `bytes[..usize::from(len)]` apply.
    pub bytes: [u8; 31],
}

impl PippinMacPascalString {
    /// Active byte slice of the Pascal string, clamped to the 31-byte buffer.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        let end = usize::from(self.len).min(self.bytes.len());
        &self.bytes[..end]
    }

    /// Whether `raw_len` exceeded the 31-byte `Str31` capacity.
    #[must_use]
    pub const fn truncated(&self) -> bool {
        self.raw_len > 31
    }
}

/// Header of the `ExpandMemRec` block referenced by `ExpandMem` (`0x02B6`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinMacExpandMem {
    pub address: u32,
    pub version: u16,
    pub size: u32,
}

/// Documented Classic Mac OS low-memory globals read passively through
/// [`PIPPIN_DATA`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinMacLowMemory {
    /// `MemTop` (`0x0108`): top of physical RAM.
    pub mem_top: u32,
    /// `BufPtr` (`0x010C`): top of usable application memory.
    pub buf_ptr: u32,
    /// `HeapEnd` (`0x0114`): end of the current application heap.
    pub heap_end: u32,
    /// `TheZone` (`0x0118`): current heap zone pointer (`THz`).
    pub the_zone: u32,
    /// `CPUFlag` (`0x012F`): 68k processor model code.
    pub cpu_flag: u8,
    /// `ApplLimit` (`0x0130`): application heap growth limit.
    pub appl_limit: u32,
    /// `Ticks` (`0x016A`): 1/60 s ticks elapsed since startup.
    pub ticks: u32,
    /// `Time` (`0x020C`): seconds since 1904-01-01 00:00:00.
    pub time: u32,
    /// `BootDrive` (`0x0210`): startup volume working directory or drive ref.
    pub boot_drive: i16,
    /// `MemErr` (`0x0220`): most recent Memory Manager `OSErr`.
    pub mem_err: i16,
    /// `ROM85` (`0x028E`): ROM version word.
    pub rom85: u16,
    /// `SysZone` (`0x02A6`): system heap zone pointer (`THz`).
    pub sys_zone: u32,
    /// `ApplZone` (`0x02AA`): application heap zone pointer (`THz`).
    pub appl_zone: u32,
    /// `ROMBase` (`0x02AE`): Toolbox ROM base address.
    pub rom_base: u32,
    /// `RAMBase` (`0x02B2`): trap-patch RAM base address.
    pub ram_base: u32,
    /// `ExpandMem` (`0x02B6`): pointer to `ExpandMemRec`.
    pub expand_mem: u32,
    /// `CurApRefNum` (`0x0900`): current application resource file refnum.
    pub cur_ap_ref_num: i16,
    /// `CurrentA5` (`0x0904`): 68k A5 world pointer.
    pub current_a5: u32,
    /// `CurStackBase` (`0x0908`): current application stack base.
    pub cur_stack_base: u32,
    /// `CurApName` (`0x0910`): current application name (`Str31`).
    pub cur_ap_name: PippinMacPascalString,
    /// `DSErrCode` (`0x0AF0`): last `SysError` code (`SysErr`).
    pub sys_err: i16,
    /// `MMU32Bit` (`0x0CB2`): non-zero in 32-bit addressing mode.
    pub mmu_32bit: u8,
}

/// Documented 68k exception vectors and `PowerPC` supervisor context pointers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinMacEmulatorContext {
    /// 68k vector 10 (`0x0028`): A-line trap dispatcher address.
    pub a_line_vector: Option<u32>,
    /// 68k vector 11 (`0x002C`): F-line / Mixed Mode vector address.
    pub f_line_vector: Option<u32>,
    /// `ExpandMemRec` header when `ExpandMem` is non-zero and readable.
    pub expand_mem: Option<PippinMacExpandMem>,
    /// `PowerPC` `SPRG0..SPRG3` supervisor scratch registers at the current cut.
    pub sprg: [u32; 4],
}

/// Which Classic Mac OS trap dispatch table an A-line word indexes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PippinMacTrapKind {
    /// Operating System trap (`$A000..$A7FF`, bit 11 clear), `OSTable` at `0x0400`.
    Os,
    /// Toolbox trap (`$A800..$AFFF`, bit 11 set), `ToolTable` at `0x0E00`.
    Toolbox,
}

/// One decoded A-line trap dispatch table entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinMacTrap {
    pub trap_word: u16,
    pub kind: PippinMacTrapKind,
    /// Entry index within `OSTable` (`0..256`) or `ToolTable` (`0..1024`).
    pub index: u16,
    /// Effective address of the 32-bit entry inside the dispatch table.
    pub table_address: u32,
    /// 32-bit routine address stored in the dispatch table.
    pub target: u32,
    /// True when `target` is zero or matches `_Unimplemented` (`$A89F`).
    pub unimplemented: bool,
    /// True when `ROMBase` is non-zero and `target` lies inside the 4 MiB ROM window.
    pub in_rom: bool,
}

/// Passive summary of the Classic Mac OS trap dispatch tables (`OSTable` and `ToolTable`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinMacTrapTables {
    /// Effective base address of `OSTable` (`0x0400`).
    pub os_table_base: u32,
    /// Number of 32-bit entries in `OSTable` (`256`).
    pub os_table_entries: u16,
    /// Non-zero entries in `OSTable` that differ from `unimplemented_trap`.
    pub os_implemented: u16,
    /// Effective base address of `ToolTable` (`0x0E00`).
    pub tool_table_base: u32,
    /// Number of 32-bit entries in `ToolTable` (`1024`).
    pub tool_table_entries: u16,
    /// Non-zero entries in `ToolTable` that differ from `unimplemented_trap`.
    pub toolbox_implemented: u16,
    /// Target address stored at `_Unimplemented` (`$A89F`, `0x107C`).
    pub unimplemented_trap: u32,
}

/// Memory Manager heap zone format deduced from `Zone::heapType`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PippinMacHeapFormat {
    /// Classic 24-bit heap zone (8-byte block headers).
    Bit24,
    /// Classic 32-bit heap zone (12-byte block headers, `k32BitHeap`).
    Bit32,
    /// Modern Memory Manager heap (`kNewStyleHeap`); classic block walk is skipped.
    Modern,
}

/// Documented 52-byte Classic Mac OS `Zone` header (`MacMemory.h`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinMacZoneHeader {
    pub bk_lim: u32,
    pub purge_ptr: u32,
    pub h_fst_free: u32,
    pub zcb_free: u32,
    pub gz_proc: u32,
    pub more_mast: i16,
    pub flags: u16,
    pub cnt_rel: u16,
    pub max_rel: u16,
    pub cnt_nrel: u16,
    pub heap_type: u8,
    pub unused: u8,
    pub cnt_empty: u16,
    pub cnt_handles: u16,
    pub min_cb_free: u32,
    pub purge_proc: u32,
    pub spare_ptr: u32,
    pub alloc_ptr: u32,
}

/// Classic Mac OS heap block kind encoded in bits 7..6 of the tag byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PippinMacBlockKind {
    Free,
    NonRelocatable,
    Relocatable,
}

/// One heap block decoded during a bounded walk of a classic heap zone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinMacBlock {
    /// Start address of the block header.
    pub address: u32,
    /// Start address of the payload (`address + header_size`).
    pub data_address: u32,
    pub kind: PippinMacBlockKind,
    /// Total bytes occupied in the zone, including header and alignment padding.
    pub physical_size: u32,
    /// Usable payload bytes (`physical_size - header_size - size_correction`).
    pub logical_size: u32,
    pub size_correction: u8,
    /// Master-pointer attribute flags (byte 1 of 32-bit header; `0` in 24-bit zones).
    pub flags: u8,
    /// Relative handle (relocatable), zone pointer (non-relocatable), or raw free word.
    pub tag_word: u32,
}

/// Why a bounded linked-list walk stopped.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PippinMacChainStop {
    Complete,
    Cycle,
    LimitReached,
    OutOfBounds,
    Unreadable,
}

/// Bounded walk of a heap zone's `hFstFree` free master-pointer list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinMacFreeMasterPointers {
    pub head: u32,
    pub count: usize,
    pub stop: PippinMacChainStop,
}

/// Why a bounded heap-zone inspection stopped.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PippinMacZoneStop {
    Complete,
    Truncated,
    InvalidAddress,
    Unreadable,
    InvalidHeader,
    UnsupportedFormat,
    MalformedBlock,
}

/// Passive inspection of one Classic Mac OS heap zone.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PippinMacZone {
    pub address: u32,
    pub header: Option<PippinMacZoneHeader>,
    pub format: Option<PippinMacHeapFormat>,
    pub blocks: Vec<PippinMacBlock>,
    /// Physical bytes summed across walked free blocks.
    pub free_bytes: u64,
    /// Physical bytes summed across walked allocated blocks.
    pub allocated_bytes: u64,
    /// Bounded walk of `Zone::h_fst_free`, when the classic header is valid.
    pub free_master_pointers: Option<PippinMacFreeMasterPointers>,
    pub stop: PippinMacZoneStop,
}

/// Passive Macintosh-aware OS snapshot at one published cut (P-9).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PippinMac {
    pub cut: Time,
    pub low_memory: Option<PippinMacLowMemory>,
    pub emulator: PippinMacEmulatorContext,
    pub traps: Option<PippinMacTrapTables>,
    /// Deduplicated bounded inspections of non-zero `SysZone`, `ApplZone` and `TheZone`.
    pub zones: Vec<PippinMacZone>,
}

pub trait PippinProbeExt: Probe {
    /// Inspect an instruction fetch, load or store at the current privilege.
    /// No bus access, exception entry or change of TLB replacement state.
    fn pippin_translation(&self, effective: u32, access: AccessKind) -> PippinTranslation;

    /// Inspect the board without advancing time or issuing any bus access.
    fn pippin_devices(&self) -> PippinDevices<'_>;

    /// Snapshot exception entries and interrupt controller activity without
    /// consuming any event or acknowledging an interrupt.
    fn pippin_trace(&self) -> PippinTrace;

    /// Forget debugger history only. Leaves the controller and CPU untouched.
    fn clear_pippin_trace(&mut self);

    /// Passively inspect documented Classic Mac OS low-memory globals,
    /// trap dispatch tables, emulator context pointers and low-memory heap zones.
    fn pippin_mac(&self) -> PippinMac;

    /// Passively look up one Classic Mac OS A-line trap (`0xA000..=0xAFFF`)
    /// from `OSTable` (`0x0400`) or `ToolTable` (`0x0E00`).
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] when `trap_word` is not an A-line
    /// instruction (`0xA000..=0xAFFF`), or [`DebugError::Unavailable`] when the
    /// table entry is not readable in [`PIPPIN_DATA`].
    fn pippin_mac_trap(&self, trap_word: u16) -> Result<PippinMacTrap, DebugError>;

    /// Passively inspect one Classic Mac OS heap zone at `address`, walking at
    /// most `max_blocks.min(PIPPIN_MAC_MAX_ZONE_BLOCKS)` blocks.
    fn pippin_mac_zone(&self, address: u32, max_blocks: usize) -> PippinMacZone;
}

/// CPU rules use the shared probe. No command edits the machine.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PippinCommand {
    ClearTrace,
}

impl PippinCommand {
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        false
    }

    /// # Errors
    /// Clearing debugger history always succeeds.
    pub fn apply(self, probe: &mut dyn PippinProbeExt) -> Result<(), DebugError> {
        match self {
            Self::ClearTrace => probe.clear_pippin_trace(),
        }
        Ok(())
    }
}
