// SPDX-License-Identifier: MPL-2.0
//! Dreamcast processor, sound, graphics and peripheral inspection at the session's current cut.
//! Display lists use the 32-bit texture memory path, textures the 64-bit
//! path. Addresses are byte offsets before mirroring unless given in words.

use alloc::{boxed::Box, vec::Vec};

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

/// Passive views of the Dreamcast hardware and controls for debugger storage.
/// Use [`Probe::peek`] with [`DC_SH4_BUS`] or [`DC_ARM_BUS`] for logical memory,
/// or [`DC_MAIN_RAM`], [`DC_TEXTURE_RAM`] and [`DC_WAVE_RAM`] for physical bytes.
pub trait DcProbeExt: Probe {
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
