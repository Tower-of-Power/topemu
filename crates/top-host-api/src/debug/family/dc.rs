// SPDX-License-Identifier: MPL-2.0
//! Dreamcast processor, sound, graphics and peripheral inspection at the session's current cut.
//! Display lists use the 32-bit texture memory path, textures the 64-bit
//! path. Addresses are byte offsets before mirroring unless given in words.

use alloc::{boxed::Box, string::String, vec::Vec};

use crate::{AddressSpace, DebugError, Probe, SourceId, Time, TraceEntry};

/// Main processor.
pub const DC_SH4: SourceId = SourceId(0x4443_0000);
/// ARM7DI in the AICA.
pub const DC_ARM: SourceId = SourceId(0x4443_0001);
/// Logical SH-4 data addresses, including on-chip and board registers.
/// A data translation fault reads as zero in the debugger.
pub const DC_SH4_BUS: AddressSpace = AddressSpace(0x4443_0000);
/// Logical ARM7DI byte addresses, including AICA register readback.
pub const DC_ARM_BUS: AddressSpace = AddressSpace(0x4443_0001);
/// Physical wave RAM, before address mirroring and bus inhibits.
pub const DC_WAVE_RAM: AddressSpace = AddressSpace(0x4443_0002);
/// Physical main RAM, before mirroring.
pub const DC_MAIN_RAM: AddressSpace = AddressSpace(0x4443_0003);
/// Physical texture RAM in 64-bit path order.
pub const DC_TEXTURE_RAM: AddressSpace = AddressSpace(0x4443_0004);
/// Slots numbered 0 through 63.
pub const DC_AICA_SLOTS: usize = 64;
/// SH-4 instruction TLB entry count.
pub const DC_ITLB_ENTRIES: usize = 4;
/// SH-4 unified TLB entry count.
pub const DC_UTLB_ENTRIES: usize = 64;

/// SH-4 register banks, control and system registers, dual FPU banks and
/// execution state at the session's current cut.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DcSh4View {
    /// Live R0–R15 as instructions see them now.
    pub r: [u32; 16],
    /// Physical R0–R7 banks (`[R0_BANK0..R7_BANK0, R0_BANK1..R7_BANK1]`).
    /// Instructions see bank 1 only when `SR.MD` and `SR.RB` are both set.
    pub r_bank: [[u32; 8]; 2],
    pub sr: u32,
    pub gbr: u32,
    pub vbr: u32,
    pub ssr: u32,
    pub spc: u32,
    pub sgr: u32,
    pub dbr: u32,
    pub mach: u32,
    pub macl: u32,
    pub pr: u32,
    pub pc: u32,
    pub fpul: u32,
    pub fpscr: u32,
    /// Live FPU bank FR0–FR15 (raw IEEE 754 binary32 bits, selected by `FPSCR.FR`).
    pub fr: [u32; 16],
    /// Alternate FPU bank XF0–XF15 (raw IEEE 754 binary32 bits).
    pub xf: [u32; 16],
    /// Exception and interrupt cause registers (`TEA`, `TRA`, `EXPEVT`, `INTEVT`).
    pub tea: u32,
    pub tra: u32,
    pub expevt: u32,
    pub intevt: u32,
    /// True between `SLEEP` and an accepted interrupt or reset.
    pub asleep: bool,
    /// True when the cut sits between bus accesses of a multi-part step.
    /// Visible registers hold the values from before the step started.
    pub mid_step: bool,
}

impl DcSh4View {
    /// `SR.MD`: true in privileged mode.
    #[must_use]
    pub const fn privileged(&self) -> bool {
        self.sr & (1 << 30) != 0
    }

    /// True when instructions currently see `R0_BANK1..R7_BANK1` (`SR.MD && SR.RB`).
    #[must_use]
    pub const fn bank1_active(&self) -> bool {
        const MASK: u32 = (1 << 30) | (1 << 29);
        self.sr & MASK == MASK
    }

    /// `FPSCR.FR`: true when FPU bank 1 is currently mapped as `FR0..FR15`.
    #[must_use]
    pub const fn fpu_bank1_active(&self) -> bool {
        self.fpscr & (1 << 21) != 0
    }

    /// `FPSCR.PR`: true when FPU arithmetic instructions use double precision.
    #[must_use]
    pub const fn fpu_double(&self) -> bool {
        self.fpscr & (1 << 19) != 0
    }

    /// `FPSCR.SZ`: true when `FMOV` transfers 64-bit pairs.
    #[must_use]
    pub const fn fpu_pair_transfer(&self) -> bool {
        self.fpscr & (1 << 20) != 0
    }

    /// Physical FPU banks in `[FPR_BANK0, FPR_BANK1]` order, independent of `FPSCR.FR`.
    #[must_use]
    pub const fn fpr_bank(&self) -> [[u32; 16]; 2] {
        if self.fpu_bank1_active() {
            [self.xf, self.fr]
        } else {
            [self.fr, self.xf]
        }
    }

    /// `DR0..DR7` paired from `FR0..FR15` (even register holds the high word).
    #[must_use]
    pub fn dr(&self) -> [u64; 8] {
        core::array::from_fn(|n| (u64::from(self.fr[2 * n]) << 32) | u64::from(self.fr[2 * n + 1]))
    }

    /// `XD0..XD7` paired from `XF0..XF15` (even register holds the high word).
    #[must_use]
    pub fn xd(&self) -> [u64; 8] {
        core::array::from_fn(|n| (u64::from(self.xf[2 * n]) << 32) | u64::from(self.xf[2 * n + 1]))
    }
}

/// Page size encoded by `PTEL.SZ` (bits 7 and 4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DcPageSize {
    Size1K,
    Size4K,
    Size64K,
    Size1M,
}

impl DcPageSize {
    /// Page size in bytes.
    #[must_use]
    pub const fn bytes(self) -> u32 {
        match self {
            Self::Size1K => 1024,
            Self::Size4K => 4 * 1024,
            Self::Size64K => 64 * 1024,
            Self::Size1M => 1024 * 1024,
        }
    }
}

/// One instruction or unified TLB entry at the session's current cut.
/// Instruction TLB entries omit the dirty, write-through and write-protection
/// bits (`PTEL.D`, `PTEL.WT` and `PTEL.PR[0]` are always clear).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DcTlbEntry {
    /// Raw `PTEH` tag word (`VPN` in bits 31:10, `ASID` in bits 7:0).
    pub pteh: u32,
    /// Raw `PTEL` data word.
    pub ptel: u32,
    /// Raw `PTEA` assistance word (`TC` in bit 3, `SA` in bits 2:0).
    pub ptea: u32,
    /// Effective virtual page base (`PTEH.VPN` aligned to `size`).
    pub vpn: u32,
    /// Effective physical page base (`PTEL.PPN` aligned to `size`).
    pub ppn: u32,
    /// Address space identifier (`PTEH[7:0]`).
    pub asid: u8,
    /// Page size (`PTEL.SZ`).
    pub size: DcPageSize,
    /// Protection key (`PTEL.PR`, 2 bits: bit 1 allows user access, bit 0 allows writes).
    pub protection: u8,
    /// Valid bit (`PTEL.V`).
    pub valid: bool,
    /// Dirty bit (`PTEL.D`; always false for ITLB entries).
    pub dirty: bool,
    /// Shared across address spaces (`PTEL.SH`).
    pub shared: bool,
}

impl DcTlbEntry {
    /// `PTEL.C`: cacheable page.
    #[must_use]
    pub const fn cacheable(&self) -> bool {
        self.ptel & (1 << 3) != 0
    }

    /// `PTEL.WT`: write-through cache policy (always false for ITLB entries).
    #[must_use]
    pub const fn write_through(&self) -> bool {
        self.ptel & 1 != 0
    }

    /// `PTEL.PR[1]`: user mode may access the page.
    #[must_use]
    pub const fn user_accessible(&self) -> bool {
        self.protection & 0b10 != 0
    }

    /// `PTEL.PR[0]`: writes are permitted (always false for ITLB entries).
    #[must_use]
    pub const fn writable(&self) -> bool {
        self.protection & 0b01 != 0
    }
}

/// SH-4 MMU control registers and both TLB arrays at the session's current cut.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DcMmuView {
    pub pteh: u32,
    pub ptel: u32,
    pub ptea: u32,
    pub ttb: u32,
    pub mmucr: u32,
    /// `MMUCR.AT`: address translation enabled.
    pub enabled: bool,
    /// `MMUCR.SV`: single virtual memory mode.
    pub single_virtual: bool,
    /// `MMUCR.SQMD`: store queues restricted to privileged mode.
    pub store_queues_privileged: bool,
    /// Active address space identifier (`PTEH[7:0]`).
    pub asid: u8,
    /// `MMUCR.URC`: UTLB replacement counter (`0..64`).
    pub urc: u8,
    /// `MMUCR.URB`: UTLB replacement boundary (`0..64`).
    pub urb: u8,
    /// `MMUCR.LRUI`: ITLB least-recently-used bits (6 bits).
    pub lrui: u8,
    /// Four instruction TLB entries (`0..DC_ITLB_ENTRIES`).
    pub itlb: [DcTlbEntry; DC_ITLB_ENTRIES],
    /// Sixty-four unified TLB entries (`0..DC_UTLB_ENTRIES`).
    pub utlb: [DcTlbEntry; DC_UTLB_ENTRIES],
}

/// ARM7DI register banks, instruction pipeline and input lines.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DcArmView {
    /// Live R0–R15. R15 is the fetch address. The generic
    /// [`Probe::registers`] view reports the instruction address when known.
    pub r: [u32; 16],
    pub cpsr: u32,
    /// Saved status in FIQ, SVC, ABT, IRQ, UND order.
    pub spsr: [u32; 5],
    /// R8–R12, first the shared registers and then the FIQ bank.
    pub r8_r12: [[u32; 5]; 2],
    /// R13 and R14 in USR, FIQ, IRQ, SVC, ABT, UND order.
    pub sp_lr: [[u32; 2]; 6],
    /// Instruction address, absent while the processor is held in reset.
    pub pc: Option<u32>,
    /// Prefetched instruction at a boundary, absent during reset or refill.
    pub opcode: Option<u32>,
    pub reset: bool,
    /// Latched AICA request level driving FIQ, zero when inactive.
    pub fiq_level: u8,
}

/// Sample coding selected by a slot's format bits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DcSampleFormat {
    Pcm16,
    Pcm8,
    Adpcm,
    AdpcmStream,
}

/// Programmed sample source. The key bit can differ from live playback
/// before a key execute, during release or after the sample ends.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DcSampleSource {
    pub key_on: bool,
    pub noise: bool,
    pub format: DcSampleFormat,
    /// Byte address in wave memory.
    pub address: u32,
    pub looping: bool,
    /// Loop points in samples.
    pub loop_start: u16,
    pub loop_end: u16,
}

/// AICA amplitude or filter envelope at the last synthesised sample.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DcEnvelope {
    /// Attack, decay 1, decay 2 or release (0 through 3).
    pub stage: u8,
    /// Ten-bit attenuation for amplitude, 13-bit cutoff for the filter.
    pub level: u16,
}

/// The registers and live voice of one AICA slot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DcAicaSlotView {
    /// All 18 stored register words, indexed by byte offset divided by four.
    pub raw: [u16; 18],
    pub source: DcSampleSource,
    pub octave: i8,
    pub frequency_number: u16,
    pub pan: u16,
    pub direct_level: u16,
    pub dsp_input: u16,
    pub dsp_level: u16,
    pub total_level: u16,
    pub active: bool,
    /// Current sample index relative to the source address.
    pub position: u32,
    /// Latched until the guest reads the selected envelope.
    pub loop_end_seen: bool,
    pub amplitude: DcEnvelope,
    pub filter: DcEnvelope,
    /// Effective bypass, including the pass-through coefficient settings.
    pub filter_bypassed: bool,
}

/// In the order of the region pointers and the TA completion bits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum DcList {
    Opaque,
    OpaqueVolume,
    Translucent,
    TranslucentVolume,
    PunchThrough,
}

impl DcList {
    pub const ALL: [Self; 5] = [
        Self::Opaque,
        Self::OpaqueVolume,
        Self::Translucent,
        Self::TranslucentVolume,
        Self::PunchThrough,
    ];
}

/// Input in flight and the programmed output areas of the tile accelerator.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DcTaView {
    pub open: Option<DcList>,
    pub lists_done: u8,
    /// Last polygon or sprite parameter control word.
    pub global_pcw: u32,
    /// First eight words while a two-unit parameter awaits its second half.
    pub pending: Option<[u32; 8]>,
    /// Inclusive `[left, top, right, bottom]` in tiles.
    pub user_clip: [u32; 4],
    pub global_tile_clip: u32,
    pub allocation_control: u32,
    pub list_base: u32,
    pub list_limit: u32,
    /// `TA_NEXT_OPB` counts words.
    pub next_block_words: u32,
    pub isp_base: u32,
    pub isp_limit: u32,
    pub isp_current: u32,
    /// Render inputs can differ from the TA write pointers.
    pub param_base: u32,
    pub region_base: u32,
    pub type_two: bool,
    pub two_volumes: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DcTranslucentOrder {
    List,
    Depth,
}

/// One pass over a 32 by 32 tile, in region array order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DcRegionView {
    pub address: u32,
    pub control: u32,
    /// Column and row in tiles.
    pub tile: [u32; 2],
    pub last: bool,
    pub keep_z: bool,
    pub no_flush: bool,
    /// Effective order, including the global setting for five-word entries.
    pub translucent: DcTranslucentOrder,
    /// First block by [`DcList`]. Empty lists and absent pointers give `None`.
    pub lists: [Option<u32>; 5],
}

/// One object pointer block word, including words skipped when drawing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DcListWord {
    pub address: u32,
    pub raw: u32,
    pub entry: DcObject,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DcObject {
    Polygons {
        shape: DcShape,
        /// Word offset from the parameter base.
        offset: u32,
        skip: u32,
        shadow: bool,
    },
    Link(u32),
    End,
    Undocumented,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DcShape {
    /// Bit 5 selects the first triangle, bit 0 the sixth.
    Strip {
        mask: u32,
    },
    Triangles {
        count: u32,
    },
    Quads {
        count: u32,
    },
}

/// Zero-based positions in the current cut's region, list and object.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DcPolygonId {
    pub region: usize,
    pub list: DcList,
    /// Includes links and undocumented words.
    pub word: usize,
    /// Drawing order within the word, counting only enabled strip triangles.
    pub polygon: usize,
}

/// Decoded position and the two modifier areas. Floating-point values
/// are renderer binary32 bits. A single set of attributes appears twice.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DcVertex {
    pub position: [u32; 3],
    pub uv: [[u32; 2]; 2],
    pub base: [u32; 2],
    pub offset: [u32; 2],
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DcPolygonView {
    /// Parameter tag in the renderer's background-tag layout.
    pub tag: u32,
    pub quad: bool,
    pub odd: bool,
    pub shadow: bool,
    pub isp: u32,
    pub tsp: [u32; 2],
    pub texture: [u32; 2],
    /// The fourth vertex is zero for a triangle.
    pub vertices: [DcVertex; 4],
}

/// One nonempty part of a polygon highlight in render target pixels.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DcTileMask {
    /// Top left pixel `[x, y]` before scaling or scan-out.
    pub origin: [u32; 2],
    /// One word per row, bit 0 at the left.
    pub rows: [u32; 32],
}

/// Inspect a submitted material or interpret memory without a display list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DcTextureSource {
    /// Area 0 or 1, as in [`DcPolygonView`]. A single material appears twice.
    Polygon { id: DcPolygonId, area: usize },
    /// Raw TSP and texture control words from a parameter block.
    Words { tsp: u32, control: u32 },
}

/// Format of the selected level. Banks have 16 or 256 entries respectively.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DcTextureFormat {
    Argb1555,
    Rgb565,
    Argb4444,
    Yuv422,
    BumpMap,
    Palette4 {
        bank: u32,
    },
    Palette8 {
        bank: u32,
    },
    /// Format code 7, interpreted as ARGB1555.
    Reserved,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DcTextureLayout {
    Twiddled,
    /// Twiddled indices following a 2048-byte code book.
    VectorQuantised,
    /// Distance between rows in texels, which can differ from the width.
    Raster {
        stride: u32,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DcTexel {
    /// Unpacked texel after code book lookup, before palette lookup, or
    /// the complete palette RAM word when viewing the palette itself.
    pub raw: u32,
    /// Alpha, red, green, blue before filtering or shading. Bump maps keep
    /// S and R in the high and low bytes of `raw` and show the model's white.
    pub argb: [u8; 4],
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DcTextureView {
    /// Base of the entire texture on the 64-bit path, including any code book.
    pub address: u32,
    pub format: DcTextureFormat,
    pub layout: DcTextureLayout,
    /// Number of stored levels, including the full resolution.
    pub levels: u32,
    /// Width and height of this level, at most 1024 each.
    pub size: [u32; 2],
    /// One entry per texel, left to right then top to bottom.
    pub texels: Vec<DcTexel>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DcPaletteFormat {
    Argb1555,
    Rgb565,
    Argb4444,
    Argb8888,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DcPaletteView {
    pub format: DcPaletteFormat,
    /// All 1024 entries in palette RAM order.
    pub entries: Vec<DcTexel>,
}

/// Maximum record count per device or processor log.
pub const DC_MAX_LOG_ENTRIES: usize = 4096;

/// Retained events in bus order, oldest first. A successful load or power
/// cycle clears all histories and preserves the recording settings.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DcLog<T> {
    pub capacity: usize,
    /// Records evicted since the last start or clear.
    pub dropped: u64,
    pub entries: Vec<T>,
}

/// Header fields in wire order, including unknown command bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DcMapleHeader {
    pub command: u8,
    pub recipient: u8,
    pub sender: u8,
    /// Payload count declared by the header.
    pub words: u8,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DcMapleTransfer {
    Request {
        header: DcMapleHeader,
        /// DMA descriptor length including the header.
        words: u32,
        /// Words in SH-4 order. Absent if routing or length checks
        /// rejected the header before fetching the payload.
        payload: Option<Vec<u32>>,
    },
    Reply {
        header: DcMapleHeader,
        payload: Vec<u32>,
    },
    /// The transport timed out and supplied its no-response word.
    Timeout,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DcMapleEvent {
    /// Request end, reply generation (same tick), or timeout.
    pub at: Time,
    /// Physical port 0–3, independent of the addresses in the header.
    pub port: u8,
    /// Physical address of the request header.
    pub address: u32,
    /// Receive buffer, absent when DMA protection inhibits storage.
    pub reply: Option<u32>,
    pub transfer: DcMapleTransfer,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DcGdCommand {
    /// Admission by the task file. An accepted opcode can still fail later.
    Ata { opcode: u8, accepted: bool },
    /// Complete packet in byte order, including the opcode at index zero.
    Packet([u8; 12]),
}

/// Task file just before a command write or the last packet word.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DcGdEvent {
    pub at: Time,
    pub command: DcGdCommand,
    pub status: u8,
    pub features: u8,
    pub sector_count: u8,
    pub byte_count: u16,
}

/// Whether the host code backend of the SH-4 blocks works.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DcNativeState {
    /// The host could not make a backend, for this reason. The cached
    /// interpreter runs every block.
    Refused(String),
    Active,
    /// The backend gave up in the middle of the session, for this reason. The
    /// cached interpreter runs every block since then.
    Failed(String),
}

/// SH-4 blocks that run as host code. It says how the emulator works and
/// nothing about the console: no value here changes a result or enters a state.
/// The counters start when the block engine does.
///
/// No page of the debugger shows this yet. `run.status` over MCP does. The
/// `dc-windows` tool has no session and asks the block engine itself.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DcNativeView {
    pub state: DcNativeState,
    /// Blocks that got host code.
    pub compiled: u64,
    /// Blocks with nothing that pays off as host code.
    pub refused: u64,
    /// Block runs that went through the backend.
    pub runs: u64,
    /// SH-4 instructions that ran as host code.
    pub native_instructions: u64,
    /// SH-4 instructions that ran in blocks, host code included.
    pub block_instructions: u64,
    /// SH-4 instructions that the reference interpreter ran one step at a time,
    /// where no block can. They are not in `block_instructions`.
    pub exact_instructions: u64,
    /// SH-4 instructions of idle loops that were skipped. They are in neither of
    /// the two others.
    pub idle_instructions: u64,
    /// Blocks whose host code was freed alone.
    pub released: u64,
    /// Times that all host code was freed at once.
    pub clears: u64,
}

/// Passive views of the Dreamcast hardware and controls for debugger storage.
/// Use [`Probe::peek`] with [`DC_SH4_BUS`] or [`DC_ARM_BUS`] for logical memory,
/// or [`DC_MAIN_RAM`], [`DC_TEXTURE_RAM`] and [`DC_WAVE_RAM`] for physical bytes.
pub trait DcProbeExt: Probe {
    /// SH-4 registers, both R0–R7 banks, dual FPU banks and core status.
    fn dc_sh4(&self) -> DcSh4View;

    /// SH-4 MMU control registers, ITLB (4 entries) and UTLB (64 entries).
    fn dc_mmu(&self) -> DcMmuView;

    /// How SH-4 blocks run as host code. `None` if the host did not ask for it
    /// or the session runs without the block engine.
    fn dc_native(&self) -> Option<DcNativeView>;

    /// Issued instructions in order since the last start or clear, or
    /// `None` while disabled. Sequence numbers start at zero per processor.
    /// An SH-4 delay slot has its own entry. ARM instructions in the same
    /// sample share a tick. The bytes are the actual little-endian opcodes.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] for an unknown processor.
    fn dc_trace_log(&self, source: SourceId) -> Result<Option<DcLog<TraceEntry>>, DebugError>;

    /// Start a fresh trace for [`DC_SH4`] or [`DC_ARM`], or disable it with `None`.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] for an unknown processor or a
    /// capacity outside `1..=DC_MAX_LOG_ENTRIES`.
    fn set_dc_trace_log(
        &mut self,
        source: SourceId,
        capacity: Option<usize>,
    ) -> Result<(), DebugError>;

    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] for an unknown processor and
    /// [`DebugError::Unavailable`] while its trace is disabled.
    fn clear_dc_trace_log(&mut self, source: SourceId) -> Result<(), DebugError>;

    fn dc_arm(&self) -> DcArmView;

    /// Inspect any voice without switching the hardware monitor.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] outside `0..DC_AICA_SLOTS`.
    fn dc_aica_slot(&self, slot: usize) -> Result<DcAicaSlotView, DebugError>;

    fn dc_ta(&self) -> DcTaView;

    /// Walk live render inputs, including the last region. An unterminated
    /// array stops after at most one texture memory's worth of words.
    fn dc_regions(&self) -> Box<dyn Iterator<Item = DcRegionView> + '_>;

    /// Follow a region's list, including links and the end word. An empty
    /// pointer gives an empty iterator. The same walk limit applies.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] for an absent region.
    fn dc_objects(
        &self,
        region: usize,
        list: DcList,
    ) -> Result<Box<dyn Iterator<Item = DcListWord> + '_>, DebugError>;

    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] for a missing polygon.
    fn dc_polygon(&self, id: DcPolygonId) -> Result<DcPolygonView, DebugError>;

    /// Highlight matching submissions in the same list across all tiles.
    /// Includes occluded geometry. Culling and sampling follow the renderer,
    /// before depth, alpha and blending. Repeated passes share one mask.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] for a missing polygon and
    /// [`DebugError::Unavailable`] for an invalid floating-point environment,
    /// an unterminated array or a search exceeding 2²¹ list words in total.
    fn dc_highlight(&self, id: DcPolygonId) -> Result<Vec<DcTileMask>, DebugError>;

    /// Decode one stored level at the current cut. Level zero is the
    /// largest. Each successive level halves both dimensions down to 1×1.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] for an absent polygon, a
    /// modifier volume, an untextured polygon or an invalid area or level.
    fn dc_texture(&self, source: DcTextureSource, level: u32) -> Result<DcTextureView, DebugError>;

    /// Inspect raw and decoded entries under the current `PAL_RAM_CTRL`.
    fn dc_palette(&self) -> DcPaletteView;

    /// Requests, replies and timeouts, or `None` while disabled.
    fn dc_maple_log(&self) -> Option<DcLog<DcMapleEvent>>;

    /// Start a fresh Maple log or disable it with `None`.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] outside `1..=DC_MAX_LOG_ENTRIES`.
    fn set_dc_maple_log(&mut self, capacity: Option<usize>) -> Result<(), DebugError>;

    /// # Errors
    /// Returns [`DebugError::Unavailable`] while disabled.
    fn clear_dc_maple_log(&mut self) -> Result<(), DebugError>;

    /// ATA writes and submitted packets, or `None` while disabled.
    fn dc_gdrom_log(&self) -> Option<DcLog<DcGdEvent>>;

    /// Start a fresh drive log or disable it with `None`.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] outside `1..=DC_MAX_LOG_ENTRIES`.
    fn set_dc_gdrom_log(&mut self, capacity: Option<usize>) -> Result<(), DebugError>;

    /// # Errors
    /// Returns [`DebugError::Unavailable`] while disabled.
    fn clear_dc_gdrom_log(&mut self) -> Result<(), DebugError>;
}

/// These commands affect only debugger storage.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DcCommand {
    TraceLog {
        source: SourceId,
        capacity: Option<usize>,
    },
    ClearTraceLog(SourceId),
    MapleLog(Option<usize>),
    ClearMapleLog,
    GdRomLog(Option<usize>),
    ClearGdRomLog,
}

impl DcCommand {
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        false
    }

    /// Apply a Dreamcast debugger command.
    ///
    /// # Errors
    /// Forwards the session's admission errors.
    pub fn apply(self, probe: &mut dyn DcProbeExt) -> Result<(), DebugError> {
        match self {
            Self::TraceLog { source, capacity } => probe.set_dc_trace_log(source, capacity),
            Self::ClearTraceLog(source) => probe.clear_dc_trace_log(source),
            Self::MapleLog(capacity) => probe.set_dc_maple_log(capacity),
            Self::ClearMapleLog => probe.clear_dc_maple_log(),
            Self::GdRomLog(capacity) => probe.set_dc_gdrom_log(capacity),
            Self::ClearGdRomLog => probe.clear_dc_gdrom_log(),
        }
    }
}
