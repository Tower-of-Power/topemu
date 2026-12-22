//! Chip-local continuation, port strobes, and pre-transition VRAM arbitration.

mod inspect;
mod raster;
mod render;
mod span;

use alloc::{boxed::Box, vec};
use top_state::{MemBlock, MemClass, MemId};

use crate::state::{Wire, wire_fields};
use crate::{PCE_VRAM_WORDS, SATB_WORDS, StateError};
use raster::Raster;
use render::Render;

const MAWR: usize = 0x00;
const MARR: usize = 0x01;
const VWR: usize = 0x02;
const CR: usize = 0x05;
const RCR: usize = 0x06;
const BXR: usize = 0x07;
const BYR: usize = 0x08;
const MWR: usize = 0x09;
const HSR: usize = 0x0a;
const HDR: usize = 0x0b;
const VPR: usize = 0x0c;
const VDW: usize = 0x0d;
const VCR: usize = 0x0e;
const DCR: usize = 0x0f;
const SOUR: usize = 0x10;
const DESR: usize = 0x11;
const LENR: usize = 0x12;
const DVSSR: usize = 0x13;

const REGISTER_MASKS: [u16; 32] = [
    0xffff, 0xffff, 0xffff, 0, 0, 0x1fff, 0x03ff, 0x03ff, 0x01ff, 0x00ff, 0x7f1f, 0x7f7f, 0xff1f,
    0x01ff, 0x00ff, 0x001f, 0xffff, 0xffff, 0xffff, 0xffff, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

/// Populated word addresses on the chip's 16-bit VRAM bus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum VramGeometry {
    /// 32 Kiwords. The unpopulated upper half returns the last fetched word.
    Pce,
    /// All 64 Kiwords are populated.
    PcFx,
}

impl VramGeometry {
    const fn words(self) -> usize {
        match self {
            Self::Pce => PCE_VRAM_WORDS,
            Self::PcFx => 0x10000,
        }
    }
}

/// Chip-relative strobe. The host chooses CPU aperture, stride, and mirrors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Port {
    /// Byte offset zero, status or register select.
    ControlLow,
    /// Byte offset one, zero on reads and ignored on writes.
    ControlHigh,
    /// Byte offset two, low data lane.
    DataLow,
    /// Byte offset three, high data lane.
    DataHigh,
    /// Word-mode status or register select.
    ControlWord,
    /// Word-mode data, with one high-lane effect.
    DataWord,
}

impl Port {
    /// Decode the low two bits of a byte-mode aperture address.
    #[must_use]
    pub const fn byte(offset: u16) -> Self {
        match offset & 3 {
            0 => Self::ControlLow,
            1 => Self::ControlHigh,
            2 => Self::DataLow,
            _ => Self::DataHigh,
        }
    }

    const fn data(self) -> bool {
        matches!(self, Self::DataLow | Self::DataHigh | Self::DataWord)
    }
}

/// Direction of a pending CPU strobe, for an effect-free readiness check.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    /// CPU read strobe.
    Read,
    /// CPU write strobe.
    Write,
}

/// The host must continue clocking devices before retrying the same strobe.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Wait;

/// External timing inputs for one master-clock edge. Feed consecutive edges
/// in increasing order and perform CPU accesses after [`Vdc::clock`]. A host
/// may use [`crate::vce::Vce::advance`] or supply its own sync and dot clock.
/// External clocks must have nonzero frame and line lengths, with `h` in
/// the line and no later than `master`. A service edge accounts for three
/// master clocks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Independent sync and clock inputs can be asserted on the same edge"
)]
pub struct RasterTick {
    /// Master clock timestamp, starting at zero.
    pub master: u64,
    /// Master clocks since the current external line origin.
    pub h: u16,
    /// Current external line, starting at zero.
    pub line: u16,
    /// Master clocks in the external line.
    pub line_clocks: u16,
    /// Current frame length in lines.
    pub frame_lines: u16,
    /// Current dot period in master clocks. The supported range is 2–4.
    pub divider: u8,
    /// External VDC HSW length in dots at line start (0 uses programmed HSW).
    pub sync_dots: u8,
    /// VCE line zero, also the point where burst is sampled.
    pub frame_start: bool,
    /// External vertical sync forcing VSW at this line origin.
    pub vertical_sync: bool,
    /// External fallback `VBlank` request at this line origin.
    pub fallback_vblank: bool,
    /// Eligible service-quantum boundary.
    pub service: bool,
    /// A new output dot starts at this edge.
    pub dot: bool,
}

/// Source of a VDC's nine-bit output, before any external mixing or palette lookup.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Layer {
    /// Electrical blank.
    Blank,
    /// Driven border, including burst mode.
    #[default]
    Border,
    /// Active picture with no opaque background or sprite pixel.
    Backdrop,
    /// Active timing with both display layers disabled outside burst.
    Disabled,
    /// Opaque background.
    Background,
    /// Opaque sprite. The flag is the sprite's priority over its own BG.
    Sprite {
        /// The SATB attribute selects foreground priority.
        foreground: bool,
    },
}

/// Indexed video output for one VDC dot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pixel {
    pub(crate) index: u16,
    pub(crate) layer: Layer,
}

impl Pixel {
    /// Electrical blank output.
    pub const BLANK: Self = Self {
        index: 0,
        layer: Layer::Blank,
    };
    /// Driven border output.
    pub const BORDER: Self = Self {
        index: 0x100,
        layer: Layer::Border,
    };
    /// Active fallback with both layers disabled, without active-path monochrome.
    pub const DISABLED: Self = Self {
        index: 0,
        layer: Layer::Disabled,
    };
    /// Empty active picture output.
    pub const BACKDROP: Self = Self {
        index: 0,
        layer: Layer::Backdrop,
    };

    /// Nine-bit palette index on the video bus.
    #[must_use]
    pub const fn index(self) -> u16 {
        self.index
    }

    /// Source, including blanking and the winning sprite's BG priority.
    #[must_use]
    pub const fn layer(self) -> Layer {
        self.layer
    }
}

/// Current raster position for debugger snapshots.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Beam {
    /// Last completed master edge, if the chip has synchronized.
    pub master: Option<u64>,
    /// Master clocks since external line origin.
    pub h: u16,
    /// External line number.
    pub line: u16,
    /// Horizontal position in the programmed display window.
    pub picture_x: Option<u16>,
    /// VDC raster counter prior to adding the comparator's $40 bias.
    pub relative_line: u16,
    /// Vertical display phase is active.
    pub vertical_display: bool,
}

#[derive(Clone, Copy, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "SATB, VRAM and CPU transfer latches can be pending concurrently"
)]
struct Transfers {
    vram_running: bool,
    vram_writing: bool,
    vram_credit: u8,
    vram_word: u16,
    sat_armed: bool,
    sat_running: bool,
    sat_offset: u16,
    sat_credit: u8,
    cpu_read: bool,
    cpu_write: bool,
    cpu_read_delay: u8,
    cpu_write_delay: u8,
    cpu_word: u16,
}

wire_fields!(Transfers {
    vram_running: bool,
    vram_writing: bool,
    vram_credit: u8,
    vram_word: u16,
    sat_armed: bool,
    sat_running: bool,
    sat_offset: u16,
    sat_credit: u8,
    cpu_read: bool,
    cpu_write: bool,
    cpu_read_delay: u8,
    cpu_write_delay: u8,
    cpu_word: u16,
});

impl Transfers {
    const fn busy(self) -> bool {
        self.cpu_read || self.cpu_write
    }

    const fn dma(self) -> bool {
        self.sat_running || self.vram_running
    }

    const fn cpu_delay(self) -> u8 {
        if self.cpu_read {
            self.cpu_read_delay
        } else {
            self.cpu_write_delay
        }
    }

    fn valid(self) -> bool {
        self.vram_credit <= 7
            && self.sat_credit <= 15
            && self.sat_offset <= 256
            && (!self.sat_running || self.sat_offset < 256)
            && (self.vram_running || (!self.vram_writing && self.vram_credit == 0))
            && (self.sat_running || (self.sat_credit == 0 && matches!(self.sat_offset, 0 | 256)))
            && self.cpu_read_delay <= 8
            && self.cpu_write_delay <= 7
            && (self.cpu_read || self.cpu_read_delay == 0)
            && (self.cpu_write || self.cpu_write_delay == 0)
    }
}

struct Scalar {
    geometry: u8,
    regs: [u16; 32],
    selected: u8,
    status: u8,
    vrr: u16,
    vram_bus: u16,
    transfer: Transfers,
    raster: Raster,
    render: Render,
}

wire_fields!(Scalar {
    geometry: u8,
    regs: [u16; 32],
    selected: u8,
    status: u8,
    vrr: u16,
    vram_bus: u16,
    transfer: Transfers,
    raster: Raster,
    render: Render,
});

/// Owner of a transfer on the local video memory bus.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BusOwner {
    /// Pattern or attribute fetch for the display pipeline.
    #[default]
    Display,
    /// CPU data-port transaction.
    Cpu,
    /// VRAM-to-VRAM DMA.
    VramDma,
    /// VRAM-to-SATB DMA.
    SatbDma,
}

/// One completed local bus transfer in hardware order.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BusTransfer {
    /// Circuit that initiated the transfer.
    pub owner: BusOwner,
    /// Word index in the addressed memory.
    pub address: u16,
    /// Word on the bus.
    pub word: u16,
    /// True on a write strobe.
    pub write: bool,
    /// True for the on-chip SATB destination.
    pub satb: bool,
    /// False for an unpopulated VRAM address.
    pub populated: bool,
}

// A search step can finish 16 four-plane cells, one BG fetch and two
// DMA beats on one edge. Leave room for the CPU transaction as well.
const EDGE_TRANSFERS: usize = 72;

/// An independent `HuC6270` with word-addressed VRAM and on-chip SATB.
pub struct Vdc {
    s: Scalar,
    vram: Words,
    satb: Words,
    transfers: [BusTransfer; EDGE_TRANSFERS],
    transfer_count: usize,
    observe_reads: bool,
}

enum Words {
    Native(Box<[u16]>),
    Stamped(MemBlock),
}

impl Words {
    fn new(count: usize, id: Option<MemId>) -> Self {
        match id {
            Some(id) => Self::Stamped(MemBlock::new(id, MemClass::Volatile, count * 2)),
            None => Self::Native(vec![0; count].into_boxed_slice()),
        }
    }

    fn len(&self) -> usize {
        match self {
            Self::Native(words) => words.len(),
            Self::Stamped(block) => block.len() / 2,
        }
    }

    fn get(&self, index: usize) -> Option<u16> {
        match self {
            Self::Native(words) => words.get(index).copied(),
            Self::Stamped(block) => {
                let offset = index.checked_mul(2)?;
                let [hi, lo] = *block.bytes().get(offset..)?.first_chunk::<2>()?;
                Some(u16::from_be_bytes([hi, lo]))
            }
        }
    }

    fn set(&mut self, index: usize, value: u16) -> bool {
        match self {
            Self::Native(words) => {
                if let Some(word) = words.get_mut(index) {
                    *word = value;
                    true
                } else {
                    false
                }
            }
            Self::Stamped(block) => block.set16w(index, value),
        }
    }
}

impl Scalar {
    fn new(geometry: u8) -> Self {
        let mut regs = [0; 32];
        regs[HDR] = 0x1f;
        regs[VDW] = 239;
        Self {
            geometry,
            regs,
            selected: 0,
            status: 0,
            vrr: 0,
            vram_bus: 0,
            transfer: Transfers::default(),
            raster: Raster::default(),
            render: Render::default(),
        }
    }
}

impl Vdc {
    /// V1 scalar size in bytes, excluding the two word blocks.
    pub const SCALAR_BYTES: usize = Scalar::SIZE;
    /// ADR-0033 chip chunk identifier.
    pub const CHUNK_ID: [u8; 4] = *b"6270";
    /// ADR-0033 chip chunk version.
    pub const CHUNK_VERSION: u16 = 1;
    /// VRAM block key.
    pub const VRAM_BLOCK: u16 = 1;
    /// SATB block key.
    pub const SATB_BLOCK: u16 = 2;

    /// Construct a VDC and zero-initialize its populated memories.
    #[must_use]
    pub fn new(geometry: VramGeometry) -> Self {
        Self::with_storage(geometry, None)
    }

    /// Construct a VDC whose memories are the board's stamped state blocks.
    #[must_use]
    pub fn new_stamped(geometry: VramGeometry, path: [u8; 4]) -> Self {
        Self::with_storage(geometry, Some(path))
    }

    fn with_storage(geometry: VramGeometry, path: Option<[u8; 4]>) -> Self {
        let id = |key| path.map(|path| MemId { path, key });
        Self {
            s: Scalar::new(geometry as u8),
            vram: Words::new(geometry.words(), id(1)),
            satb: Words::new(SATB_WORDS, id(2)),
            transfers: [BusTransfer::default(); EDGE_TRANSFERS],
            transfer_count: 0,
            observe_reads: false,
        }
    }

    /// Reset the scalar state. The board owns memory initialization policy.
    pub fn reset(&mut self) {
        self.s = Scalar::new(self.s.geometry);
        self.transfer_count = 0;
    }

    /// Poll the chip's level IRQ independently of the current enable bits.
    #[must_use]
    pub const fn irq(&self) -> bool {
        self.s.status != 0
    }

    /// Inspect a raw chip port without waiting, acknowledging or prefetching.
    #[must_use]
    pub const fn peek_port(&self, port: Port) -> u16 {
        match port {
            Port::ControlLow | Port::ControlWord => {
                (self.s.status | if self.s.transfer.busy() { 0x40 } else { 0 }) as u16
            }
            Port::ControlHigh => 0,
            Port::DataLow => self.s.vrr & 0xff,
            Port::DataHigh => self.s.vrr >> 8,
            Port::DataWord => self.s.vrr,
        }
    }

    /// Inspect a write-only register or a reserved index.
    #[must_use]
    pub fn peek_register(&self, index: u8) -> Option<u16> {
        self.s.regs.get(usize::from(index)).copied()
    }

    /// Currently selected write index.
    #[must_use]
    pub const fn selected_register(&self) -> u8 {
        self.s.selected
    }

    /// Inspect the video position without moving any latch.
    #[must_use]
    pub fn beam(&self) -> Beam {
        self.s.raster.beam()
    }

    /// Whether burst mode, sampled at the top of the frame with both display
    /// layers off, is in effect. For debugger snapshots.
    #[must_use]
    pub const fn burst(&self) -> bool {
        self.s.raster.burst
    }

    /// Check readiness for a strobe without applying it.
    #[must_use]
    pub fn ready(&self, port: Port, access: Access) -> bool {
        if !port.data() {
            return true;
        }
        match access {
            Access::Read => !self.s.transfer.cpu_read,
            Access::Write => usize::from(self.s.selected) > VWR || !self.s.transfer.busy(),
        }
    }

    /// Apply a CPU read once after the device edge at the same timestamp.
    ///
    /// # Errors
    /// Returns [`Wait`] if the preceding CPU read has not filled VRR.
    pub fn read(&mut self, port: Port) -> Result<u16, Wait> {
        if !self.ready(port, Access::Read) {
            return Err(Wait);
        }
        let value = self.peek_port(port);
        match port {
            Port::ControlLow | Port::ControlWord => self.s.status = 0,
            Port::DataHigh | Port::DataWord if usize::from(self.s.selected) == VWR => {
                self.queue_read();
            }
            _ => {}
        }
        Ok(value)
    }

    /// Apply a CPU write once after the device edge at the same timestamp.
    ///
    /// # Errors
    /// Returns [`Wait`] while a previous CPU transfer blocks this write.
    pub fn write(&mut self, port: Port, value: u16) -> Result<(), Wait> {
        if !self.ready(port, Access::Write) {
            return Err(Wait);
        }
        let (mask, data, high) = match port {
            Port::ControlLow | Port::ControlWord => {
                self.s.selected = (value & 31).to_le_bytes()[0];
                return Ok(());
            }
            Port::ControlHigh => return Ok(()),
            Port::DataLow => (0x00ff, value & 0xff, false),
            Port::DataHigh => (0xff00, value << 8, true),
            Port::DataWord => (0xffff, value, true),
        };
        let index = usize::from(self.s.selected);
        let reg = &mut self.s.regs[index];
        *reg = ((*reg & !mask) | data) & REGISTER_MASKS[index];
        match index {
            MARR if high => self.queue_read(),
            VWR if high => self.queue_write(self.s.regs[VWR]),
            LENR if high => {
                self.s.transfer.vram_running = true;
                self.s.transfer.vram_writing = false;
                self.s.transfer.vram_credit = 0;
            }
            DVSSR if high => self.s.transfer.sat_armed = true,
            CR | BXR | BYR => self.scroll_write(index),
            _ => {}
        }
        Ok(())
    }

    fn words(&self, key: u16) -> Option<&Words> {
        match key {
            Self::VRAM_BLOCK => Some(&self.vram),
            Self::SATB_BLOCK => Some(&self.satb),
            _ => None,
        }
    }

    /// Borrow the words of a VDC constructed with native memory storage.
    #[must_use]
    pub fn block(&self, key: u16) -> Option<&[u16]> {
        match self.words(key)? {
            Words::Native(words) => Some(words),
            Words::Stamped(_) => None,
        }
    }

    /// Populated words of a memory with either storage format, zero if absent.
    #[must_use]
    pub fn word_count(&self, key: u16) -> usize {
        self.words(key).map_or(0, Words::len)
    }

    /// Inspect a physically populated word with either storage format.
    #[must_use]
    pub fn peek_word(&self, key: u16, index: usize) -> Option<u16> {
        self.words(key)?.get(index)
    }

    /// Visit the stamped memories in block key order, if fitted.
    pub fn stamped_blocks(&self, mut f: impl FnMut(&MemBlock)) {
        for words in [&self.vram, &self.satb] {
            if let Words::Stamped(block) = words {
                f(block);
            }
        }
    }

    /// Visit the stamped memories mutably for a staged restore.
    pub fn stamped_blocks_mut(&mut self, mut f: impl FnMut(&mut MemBlock)) {
        for words in [&mut self.vram, &mut self.satb] {
            if let Words::Stamped(block) = words {
                f(block);
            }
        }
    }

    /// Check a supplied word block before a staged restore.
    ///
    /// # Errors
    /// Returns an error for an unknown key or wrong word count.
    pub fn validate_block(&self, key: u16, words: &[u16]) -> Result<(), StateError> {
        if self.words(key).ok_or(StateError::Block)?.len() != words.len() {
            return Err(StateError::Length);
        }
        Ok(())
    }

    /// Load a debugger, initialization, or restored word block without bus effects.
    ///
    /// # Errors
    /// Returns an error for an unknown key or wrong word count. The chip is
    /// unchanged if validation fails.
    pub fn restore_block(&mut self, key: u16, words: &[u16]) -> Result<(), StateError> {
        self.validate_block(key, words)?;
        let memory = if key == Self::VRAM_BLOCK {
            &mut self.vram
        } else {
            &mut self.satb
        };
        match memory {
            Words::Native(native) => native.copy_from_slice(words),
            Words::Stamped(_) => {
                for (index, &word) in words.iter().enumerate() {
                    let _ = memory.set(index, word);
                }
            }
        }
        Ok(())
    }

    /// Encode the fixed little-endian scalar image.
    ///
    /// # Errors
    /// Returns an error if `output` is not exactly [`Self::SCALAR_BYTES`] bytes.
    pub fn encode_scalar(&self, output: &mut [u8]) -> Result<(), StateError> {
        self.s.encode(output)
    }

    /// Validate a scalar image against this chip's wiring without changing any state.
    ///
    /// # Errors
    /// Returns an error for malformed state or a different VRAM population.
    pub fn validate_scalar(&self, input: &[u8]) -> Result<(), StateError> {
        Self::decode_scalar(self.s.geometry, input).map(drop)
    }

    /// Restore the scalar image, including pending transfers and raster work.
    ///
    /// # Errors
    /// Returns an error for malformed state or a different VRAM population.
    pub fn restore_scalar(&mut self, input: &[u8]) -> Result<(), StateError> {
        self.s = Self::decode_scalar(self.s.geometry, input)?;
        self.transfer_count = 0;
        Ok(())
    }

    /// Validate a saved chip and inspect its completed edge and IRQ level.
    ///
    /// # Errors
    /// Rejects incompatible geometry or malformed scalar state.
    pub fn inspect_scalar(
        geometry: VramGeometry,
        input: &[u8],
    ) -> Result<(Beam, bool), StateError> {
        let scalar = Self::decode_scalar(geometry as u8, input)?;
        Ok((scalar.raster.beam(), scalar.status != 0))
    }

    /// Restore a VRAM or SATB block encoded as little-endian words.
    ///
    /// # Errors
    /// Rejects an unknown block or incorrect byte count.
    pub fn restore_le_block(&mut self, key: u16, bytes: &[u8]) -> Result<(), StateError> {
        let words = match key {
            Self::VRAM_BLOCK => &mut self.vram,
            Self::SATB_BLOCK => &mut self.satb,
            _ => return Err(StateError::Block),
        };
        if bytes.len() != 2 * words.len() {
            return Err(StateError::Length);
        }
        for (index, pair) in bytes.chunks_exact(2).enumerate() {
            let _ = words.set(index, u16::from_le_bytes([pair[0], pair[1]]));
        }
        Ok(())
    }

    /// First edge after the last clocked one at which the chip does more than
    /// follow the raster position, not counting dots and line starts, which
    /// the encoder times. A register access can bring it closer.
    #[must_use]
    pub fn next_work(&self) -> u64 {
        let raster = &self.s.raster;
        if !raster.synced() {
            return 0;
        }
        let now = raster.now();
        let service = if self.s.transfer.dma() || self.s.transfer.busy() {
            now - now % 3 + 3
        } else {
            u64::MAX
        };
        raster
            .next_event()
            .min(self.s.render.next_event())
            .min(service)
    }

    /// Follow `edges` master edges, all before [`Self::next_work`], that
    /// start neither a dot nor a line. `divider` is the encoder's.
    pub fn skip(&mut self, edges: u16, divider: u8) {
        debug_assert!(self.s.raster.now() + u64::from(edges) < self.next_work());
        self.transfer_count = 0;
        self.s.raster.follow(edges, divider);
    }

    /// First edge after the last clocked one that can assert the interrupt
    /// with no register access in between, not counting line starts.
    #[must_use]
    pub fn next_interrupt(&self) -> u64 {
        let raster = &self.s.raster;
        let enabled = self.s.regs[CR] & 15;
        if self.irq() {
            u64::MAX
        } else if !raster.synced() || enabled & 1 != 0 {
            // A sprite collision can appear on any dot.
            0
        } else if self.s.transfer.dma() && self.s.regs[DCR] & 3 != 0 {
            self.next_work()
        } else {
            raster.next_interrupt()
        }
    }

    /// Edge before which dots from `first` need nothing but display fetches,
    /// sprite search and mixing. Zero if a transfer is pending.
    #[must_use]
    pub fn dots_until(&self, first: RasterTick) -> u64 {
        if !self.s.raster.synced() || self.s.transfer.busy() || self.s.transfer.dma() {
            return 0;
        }
        self.s
            .raster
            .next_event()
            .min(self.s.render.off_grid(first))
    }

    /// Clock one dot into each pixel, starting at `first`, all before
    /// [`Self::dots_until`] and in one line.
    pub fn clock_dots(&mut self, first: RasterTick, pixels: &mut [Pixel]) {
        self.transfer_count = 0;
        self.observe_reads = false;
        let mut tick = first;
        let picture = self.s.raster.picture_started();
        if !picture && self.s.render.next_event() == u64::MAX {
            pixels.fill(Pixel::BORDER);
        } else {
            for pixel in &mut *pixels {
                self.finish_render_work(tick);
                *pixel = if picture { self.dot() } else { Pixel::BORDER };
                tick.master += u64::from(tick.divider);
            }
        }
        let count = u16::try_from(pixels.len()).unwrap_or(u16::MAX);
        let offset = count.saturating_sub(1) * u16::from(first.divider);
        self.s.raster.follow_to(first, offset);
    }

    /// Observe transfers completed by the most recent clock call.
    #[must_use]
    pub fn bus_transfers(&self) -> &[BusTransfer] {
        &self.transfers[..self.transfer_count]
    }

    fn record_bus(&mut self, transfer: BusTransfer) {
        self.transfers[self.transfer_count] = transfer;
        self.transfer_count += 1;
    }

    /// Validate an image for a known geometry and return its last clock and IRQ level.
    ///
    /// # Errors
    /// Returns an error for malformed state or a different VRAM population.
    pub fn scalar_status(
        input: &[u8],
        geometry: VramGeometry,
    ) -> Result<(Option<u64>, bool), StateError> {
        let (beam, level) = Self::inspect_scalar(geometry, input)?;
        Ok((beam.master, level))
    }

    fn decode_scalar(geometry: u8, input: &[u8]) -> Result<Scalar, StateError> {
        let scalar = Scalar::decode(input)?;
        if scalar.geometry != geometry {
            return Err(StateError::Geometry);
        }
        if scalar.selected >= 32
            || scalar.status > 0x3f
            || !scalar
                .regs
                .iter()
                .zip(REGISTER_MASKS)
                .all(|(&reg, mask)| reg & !mask == 0)
            || !scalar.transfer.valid()
            || !scalar.raster.valid()
            || !scalar.render.valid(&scalar.raster)
        {
            return Err(StateError::Value);
        }
        Ok(scalar)
    }

    const fn cpu_step(&self) -> u16 {
        [1, 32, 64, 128][((self.s.regs[CR] >> 11) & 3) as usize]
    }

    fn queue_read(&mut self) {
        self.s.transfer.cpu_read = true;
        self.s.transfer.cpu_read_delay = match self.s.raster.divider {
            2 => 5,
            _ => 8,
        };
    }

    fn queue_write(&mut self, word: u16) {
        self.s.transfer.cpu_write = true;
        self.s.transfer.cpu_word = word;
        self.s.transfer.cpu_write_delay = match self.s.raster.divider {
            2 => 4,
            3 => 6,
            _ => 7,
        };
    }

    fn fetch_vram(&mut self, address: u16, owner: BusOwner) -> u16 {
        let memory = self.vram.get(usize::from(address));
        if let Some(word) = memory {
            self.s.vram_bus = word;
        }
        if self.observe_reads {
            self.record_bus(BusTransfer {
                owner,
                address,
                word: self.s.vram_bus,
                write: false,
                satb: false,
                populated: memory.is_some(),
            });
        }
        self.s.vram_bus
    }

    fn store_vram(&mut self, address: u16, value: u16, owner: BusOwner) {
        let populated = self.vram.set(usize::from(address), value);
        if populated || self.observe_reads {
            self.record_bus(BusTransfer {
                owner,
                address,
                word: value,
                write: true,
                satb: false,
                populated,
            });
        }
    }

    fn service_cpu(&mut self, slot: bool) {
        let transfer = &mut self.s.transfer;
        transfer.cpu_read_delay = transfer.cpu_read_delay.saturating_sub(1);
        transfer.cpu_write_delay = transfer.cpu_write_delay.saturating_sub(1);
        if !slot {
            return;
        }
        let step = self.cpu_step();
        if self.s.transfer.cpu_read {
            self.s.vrr = self.fetch_vram(self.s.regs[MARR], BusOwner::Cpu);
            self.s.regs[MARR] = self.s.regs[MARR].wrapping_add(step);
            self.s.transfer.cpu_read = false;
        } else {
            self.store_vram(self.s.regs[MAWR], self.s.transfer.cpu_word, BusOwner::Cpu);
            self.s.regs[MAWR] = self.s.regs[MAWR].wrapping_add(step);
            self.s.transfer.cpu_write = false;
        }
    }

    fn service_dma(&mut self, tick: RasterTick, clocks: u8) {
        if !(self.s.raster.dma_window || self.s.raster.burst)
            || self.s.raster.dma_hsw_blocked(tick.master, tick.divider)
        {
            return;
        }
        let d = tick.divider;
        if self.s.transfer.sat_running {
            self.s.transfer.sat_credit += clocks;
            while self.s.transfer.sat_running && self.s.transfer.sat_credit >= 4 * d {
                self.s.transfer.sat_credit -= 4 * d;
                let offset = self.s.transfer.sat_offset;
                let word =
                    self.fetch_vram(self.s.regs[DVSSR].wrapping_add(offset), BusOwner::SatbDma);
                let _ = self.satb.set(usize::from(offset), word);
                self.record_bus(BusTransfer {
                    owner: BusOwner::SatbDma,
                    address: offset,
                    word,
                    write: true,
                    satb: true,
                    populated: true,
                });
                self.s.transfer.sat_offset += 1;
                if usize::from(self.s.transfer.sat_offset) == SATB_WORDS {
                    self.s.transfer.sat_running = false;
                    self.s.transfer.sat_credit = 0;
                    self.raise(3, self.s.regs[DCR] & 1 != 0);
                }
            }
        } else if self.s.transfer.vram_running {
            self.s.transfer.vram_credit += clocks;
            // A shorter divider can make two half-words due on this quantum.
            while self.s.transfer.vram_running && self.s.transfer.vram_credit >= 2 * d {
                self.s.transfer.vram_credit -= 2 * d;
                if self.s.transfer.vram_writing {
                    self.dma_write_half();
                } else {
                    self.s.transfer.vram_word =
                        self.fetch_vram(self.s.regs[SOUR], BusOwner::VramDma);
                    self.s.transfer.vram_writing = true;
                }
            }
        }
    }

    fn dma_write_half(&mut self) {
        self.store_vram(
            self.s.regs[DESR],
            self.s.transfer.vram_word,
            BusOwner::VramDma,
        );
        let control = self.s.regs[DCR];
        self.s.regs[SOUR] =
            self.s.regs[SOUR].wrapping_add_signed(if control & 4 == 0 { 1 } else { -1 });
        self.s.regs[DESR] =
            self.s.regs[DESR].wrapping_add_signed(if control & 8 == 0 { 1 } else { -1 });
        self.s.regs[LENR] = self.s.regs[LENR].wrapping_sub(1);
        self.s.transfer.vram_writing = false;
        if self.s.regs[LENR] == u16::MAX {
            self.s.transfer.vram_running = false;
            self.s.transfer.vram_credit = 0;
            self.raise(4, control & 2 != 0);
        }
    }

    fn raise(&mut self, bit: u8, enabled: bool) {
        if enabled {
            self.s.status |= 1 << bit;
        }
    }
}
