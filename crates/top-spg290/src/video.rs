// SPDX-License-Identifier: MPL-2.0
//! Sunplus SPG290A TV encoder, buffer controller and PPU timing.
//!
//! # Used in
//!
//! Mattel `HyperScan` K4386, composite video output \[2].
//!
//! # Overview
//!
//! The encoder reads external DRAM independently of the picture producer
//! described in [`layers`].
//! On the 27 MHz reference, emit one native sample per visible pixel and
//! one completion per field. Samples precede fade, filtering and the DAC.
//! The parent arbitrates word reads. A missed word leaves two missing
//! samples without delaying sync. Official register descriptions \[1]
//! unless qualified. Timing choices below are provisional (Q6).
//!
//! # Register / port map
//!
//! Physical words, hex offsets. \[1] pp. 38, 40, 55, 59–64, 93, 98–99,
//! 104, 108–110, 169–170. TV interrupt registers from \[3] (single-source).
//!
//! ```text
//! 08010000  00 RW enable 12, size 1:0   80 RW IRQ enables   84 W1C flags
//!           88/8C RW match Y/X   90 RW extra blank lines   94 R service line
//!           C4/C8/CC RW PPU output bases
//! 08030000  00 RW enable 12, YCbCr/RGB formats 11/10, big endian 9,
//!                 RGB 8, NTSC type 7:6, size 3:2, PAL 1, interlace 0
//!           0C RW fade   18/1C RW match Y/X   20 R line   40 RW IRQ enables
//! 08070000  00/04/08 RW TV bases 23:8
//! 08090000  04 RW TV/PPU routing 7:6/5:4   0C/10/14 RW text selectors
//!           18/20 RW PPU/TV selectors
//!           2C/34 R producer/TV counts, write resets   30 W producer count +1
//!           3C RW producer/consumer selection 2:1, PPU-to-TV enable 0
//! 08210000  20/30 RW PPU/TV reset 1 (low resets), clock 0 (high runs)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Lines 0–239 carry picture. Line 240 starts blank. Use 1716 clocks
//!    per NTSC line, 1728 for PAL, ending with a half line at 262 or 312.
//!    This gives 60000/1001 or 50 fields/s, including in interlace. VGA
//!    takes alternate rows starting at row zero. QVGA and HVGA use all 240
//!    rows each field. \[1] pp. 66, 107–110, \[2] (single-source totals).
//! 2. Sample mode, fade, selector and address together on the first enabled
//!    clock and at field wrap. Disable aborts a partial field. In software
//!    mode, reads show programmed values. In double-buffer mode (routing
//!    90 hex, P2T=1), exchange selectors only after explicit producer
//!    completion. A counter write alone does not publish an image. Program
//!    corresponding PPU and TV slots to point at the same storage. \[1]
//!    pp. 55, 59–64, 104. Use the register guide's MIU map over the
//!    conflicting 44/48/64 offsets in \[2]\[3]. Selector 3 has no base.
//! 3. IRQ bits 0/1/2 mean blank start, blank end and coordinate match.
//!    Route TV/PPU starts to sources 8/10, ends to shared debug source 36
//!    and matches to 16/17. PPU status latches even when masked. Write
//!    ones to acknowledge selected flags (single-source \[4]). The PPU
//!    service raster has its own enable and blank extension. A timing
//!    event never asserts that rendering finished. \[1] pp. 98–99, 167–170.
//!
//! # Known unknowns
//!
//! No ledger range allocated. Q6 \[2] needs sync and IRQ traces against
//! coloured buffer swaps. Assume a leading horizontal porch, 1280 active
//! clocks, visible pixel coordinates, one word of lookahead, and byte
//! order within each 16-bit sample. On entry to automatic mode with equal
//! selectors, assign slot 1 to the producer if displaying slot 0, otherwise
//! slot 0. Only software and PPU-to-TV routing are modelled. In automatic
//! mode a selector write raises a bus error. Check whether hardware
//! silently ignores it. Count TV fields, start interlace even and
//! alternate parity across interlaced mode changes. Until independent
//! render timing is known, the PPU service clock follows nominal TV
//! timing plus programmed blank lines. Its 10-bit line read wraps.
//! TV +40 conflicts with a second SDK map. Use the interrupt definition,
//! latch enabled events and release each level when its enable clears.
//! Verify acknowledgement, field latch order, HVGA origin, underflow,
//! fade transfer and packed colour decoding. No analogue processing here.
//!
//! # References
//!
//! 1. Sunplus [SPG290 Register Guide v1.0](https://github.com/ppcasm/score-sdk/blob/c382097edc0888a44f22c3116db9c153142a31cd/documentation/score7/SPG290A_REGISTER_GUIDE_V1.0.pdf),
//!    PDF pages cited above.
//! 2. `docs/research/hyperscan/README.md:218–244,460` and
//!    `docs/research/hyperscan/plan.md:85–100,280`.
//! 3. [S+core SDK](https://github.com/ppcasm/score-sdk/tree/c382097edc0888a44f22c3116db9c153142a31cd),
//!    `include/score7_registers.h:389–409,752–765,803–811` and
//!    `include/score7_constants.h:920–955`.
//! 4. Same SDK, `examples/hyperscan/all/testing2/main.c:55,66–85`.

use super::Spg290;

pub mod layers;
pub use layers::PpuRequest;

pub const PPU: u32 = 0x0801_0000;
pub const TV: u32 = 0x0803_0000;
pub const MIU: u32 = 0x0807_0000;
pub const BUFCTL: u32 = 0x0809_0000;

const ENABLE: u32 = 1 << 12;
const PAL: u32 = 2;
const INTERLACE: u32 = 1;
const BLANK_START: u32 = 1;
const BLANK_END: u32 = 2;
const HIT: u32 = 4;
const ACTIVE_CLOCKS: u32 = 1280;
const HEIGHT: u32 = 240;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Parity {
    Progressive,
    Even,
    Odd,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Buffer {
    pub slot: u32,
    pub base: u32,
}

/// The settings actually used for a field, independent of subsequent writes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Field {
    pub mode: u32,
    pub fade: u32,
    pub parity: Parity,
    pub buffer: Option<Buffer>,
}

impl Field {
    #[must_use]
    pub fn width(self) -> u32 {
        width(self.mode >> 2)
    }

    fn row(self, line: u32) -> u32 {
        if self.mode & 0x0c == 0x04 {
            2 * line + u32::from(self.parity == Parity::Odd)
        } else {
            line
        }
    }
}

/// A missing sample is a visible underflow, distinct from horizontal or
/// vertical blank (no pixels). Coordinates are local to the current field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VideoEvent {
    Pixel { x: u32, y: u32, sample: Option<u16> },
    BlankStart,
    FieldEnd(Field),
}

fn width(size: u32) -> u32 {
    match size & 3 {
        1 | 2 => 640,
        _ => 320,
    }
}

/// Current TV raster timing snapshot for canonical field publication.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TvRasterInfo {
    /// Latched field configuration.
    pub field: Field,
    /// Current 27 MHz reference clock within the current scanline (`0..clocks_per_line`).
    pub clock: u32,
    /// Current scanline (`0..=last_line`).
    pub line: u32,
    /// Total 27 MHz reference clocks per scanline (`1716` NTSC or `1728` PAL).
    pub clocks_per_line: u32,
    /// Last scanline index (half-line ending at `clocks_per_line / 2`).
    pub last_line: u32,
    /// 27 MHz clocks per visible pixel (`4` for 320px, `2` for 640px).
    pub divider: u32,
}

impl TvRasterInfo {
    /// Remaining 27 MHz reference clocks until `VideoEvent::FieldEnd`.
    #[must_use]
    pub const fn remaining_clocks(self) -> u32 {
        let total = self.last_line * self.clocks_per_line + self.clocks_per_line / 2;
        let elapsed = self.line * self.clocks_per_line + self.clock;
        total.saturating_sub(elapsed)
    }

    /// Leading horizontal porch in 27 MHz reference clocks before pixel `x = 0`.
    #[must_use]
    pub const fn active_start_clock(self) -> u32 {
        self.clocks_per_line - ACTIVE_CLOCKS
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Buffers {
    pub(crate) bases: [u32; 3],
    pub(crate) text: [u32; 3],
    pub(crate) routing: u32,
    pub(crate) p2t: u32,
    pub(crate) producer: u32,
    pub(crate) display: u32,
    pub(crate) ready: bool,
    pub(crate) frames: u32,
    pub(crate) fields: u32,
}

impl Buffers {
    fn automatic(&self) -> bool {
        self.routing == 0x90 && self.p2t == 1
    }

    fn latch(&mut self) -> Option<Buffer> {
        if core::mem::take(&mut self.ready) {
            core::mem::swap(&mut self.producer, &mut self.display);
        }
        let slot = self.display;
        Some(Buffer {
            slot,
            base: *self.bases.get(slot as usize)?,
        })
    }

    fn write(&mut self, offset: u32, value: u32) -> bool {
        let automatic = self.automatic();
        match offset {
            4 => self.routing = value & 0xf0,
            0x0c..=0x14 => self.text[(offset as usize - 12) / 4] = value & 3,
            0x18 if !automatic => self.producer = value & 3,
            0x20 if !automatic => self.display = value & 3,
            0x2c => self.frames = 0,
            0x30 => self.frames = (self.frames + 1) & 15,
            0x34 => self.fields = 0,
            0x3c => self.p2t = value & 7,
            _ => return false,
        }
        if !self.automatic() {
            self.ready = false;
        } else if !automatic && self.producer == self.display && self.display < 3 {
            self.producer = u32::from(self.display == 0);
        }
        true
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Interrupts {
    pub(crate) enable: u32,
    pub(crate) flags: u32,
    pub(crate) x: u32,
    pub(crate) y: u32,
}

impl Interrupts {
    fn levels(&self, start: u32, hit: u32) -> u64 {
        let active = self.enable & self.flags;
        (u64::from(active & BLANK_START != 0) << start)
            | (u64::from(active & BLANK_END != 0) << 36)
            | (u64::from(active & HIT != 0) << hit)
    }
}

/// Coordinates in reference clocks. The last line has half the normal length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Raster {
    pub(crate) clock: u32,
    pub(crate) line: u32,
    pub(crate) clocks: u32,
    pub(crate) last: u32,
    pub(crate) divider: u32,
}

impl Raster {
    fn new(pal: bool, size: u32, extra: u32) -> Self {
        Self {
            clock: 0,
            line: 0,
            clocks: if pal { 1728 } else { 1716 },
            last: if pal { 312 } else { 262 } + extra,
            divider: ACTIVE_CLOCKS / width(size),
        }
    }

    fn step(&mut self, irq: &mut Interrupts) -> Option<VideoEvent> {
        self.clock += 1;
        if self.clock == self.clocks {
            self.clock = 0;
            self.line += 1;
            if self.line == HEIGHT {
                irq.flags |= BLANK_START;
                return Some(VideoEvent::BlankStart);
            }
        }
        if self.line >= HEIGHT {
            return None;
        }
        let phase = self.clock.checked_sub(self.clocks - ACTIVE_CLOCKS)?;
        if phase % self.divider != 0 {
            return None;
        }
        let x = phase / self.divider;
        if x == irq.x && self.line == irq.y {
            irq.flags |= HIT;
        }
        Some(VideoEvent::Pixel {
            x,
            y: self.line,
            sample: None,
        })
    }

    fn ended(self) -> bool {
        self.line == self.last && self.clock == self.clocks / 2
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ppu {
    pub(crate) layers: layers::Layers,
    pub(crate) frame: Option<layers::Frame>,
    pub(crate) mode: u32,
    pub(crate) bases: [u32; 3],
    pub(crate) extra: u32,
    pub(crate) irq: Interrupts,
    pub(crate) raster: Option<Raster>,
}

impl Ppu {
    fn step(&mut self, pal: bool) -> bool {
        let first = self.raster.is_none();
        let raster = self
            .raster
            .get_or_insert_with(|| Raster::new(pal, self.mode, self.extra));
        let _ = raster.step(&mut self.irq);
        if raster.ended() {
            self.irq.flags |= BLANK_END;
            *raster = Raster::new(pal, self.mode, self.extra);
            return true;
        }
        first
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Reader {
    pub(crate) request: Option<u32>,
    pub(crate) next: Option<u32>,
    pub(crate) pair: Option<u32>,
}

impl Reader {
    fn fetch(&mut self, field: Field, x: u32, y: u32) {
        self.request = field.buffer.and_then(|buffer| {
            let offset = field
                .row(y)
                .checked_mul(field.width())?
                .checked_add(x)?
                .checked_mul(2)?;
            buffer.base.checked_add(offset)
        });
        self.next = None;
    }

    fn sample(&mut self, field: Field, x: u32, y: u32) -> Option<u16> {
        if x & 1 == 0 {
            self.pair = self.next.take();
            self.request = None;
            if x + 2 < field.width() {
                self.fetch(field, x + 2, y);
            }
        }
        let bytes = self.pair?.to_le_bytes();
        let start = (x as usize & 1) * 2;
        let sample = [bytes[start], bytes[start + 1]];
        Some(if field.mode & (1 << 9) == 0 {
            u16::from_le_bytes(sample)
        } else {
            u16::from_be_bytes(sample)
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tv {
    pub(crate) mode: u32,
    pub(crate) fade: u32,
    pub(crate) irq: Interrupts,
    pub(crate) active: Option<(Field, Raster)>,
    pub(crate) reader: Reader,
}

impl Tv {
    fn start(&mut self, buffers: &mut Buffers, previous: Option<Parity>) {
        let parity = if self.mode & INTERLACE == 0 {
            Parity::Progressive
        } else if previous == Some(Parity::Even) {
            Parity::Odd
        } else {
            Parity::Even
        };
        let field = Field {
            mode: self.mode,
            fade: self.fade,
            parity,
            buffer: buffers.latch(),
        };
        let raster = Raster::new(self.mode & PAL != 0, self.mode >> 2, 0);
        self.active = Some((field, raster));
    }

    fn step(&mut self, buffers: &mut Buffers) -> Option<VideoEvent> {
        if self.active.is_none() {
            self.start(buffers, None);
        }
        let (field, raster) = self.active.as_mut()?;
        let mut event = raster.step(&mut self.irq);
        if raster.ended() {
            self.irq.flags |= BLANK_END;
            buffers.fields = (buffers.fields + 1) & 255;
            let finished = *field;
            self.start(buffers, Some(finished.parity));
            event = Some(VideoEvent::FieldEnd(finished));
        } else if raster.line < HEIGHT
            && raster.clock + 2 * raster.divider == raster.clocks - ACTIVE_CLOCKS
        {
            self.reader.fetch(*field, 0, raster.line);
        } else if let Some(VideoEvent::Pixel { x, y, sample }) = &mut event {
            *sample = self.reader.sample(*field, *x, *y);
        }
        self.irq.flags &= self.irq.enable;
        event
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Video {
    pub(crate) ppu: Ppu,
    pub(crate) sequence: u64,
    pub(crate) tv: Tv,
    pub(crate) buffers: Buffers,
}

impl Video {
    fn target(&self) -> Option<Buffer> {
        let buffers = &self.buffers;
        let slot = buffers.producer;
        let visible = self.tv.active.and_then(|(field, _)| field.buffer);
        if self.ppu.mode & ENABLE == 0
            || buffers.ready
            || (buffers.automatic()
                && (buffers.display == 3 || visible.is_some_and(|buffer| buffer.slot == slot)))
        {
            return None;
        }
        Some(Buffer {
            slot,
            base: *self.ppu.bases.get(slot as usize)?,
        })
    }

    pub(super) fn pending(&self) -> u64 {
        self.tv.irq.levels(8, 16) | self.ppu.irq.levels(10, 17)
    }

    pub(super) fn reset(&mut self, offset: u32) {
        if offset == 0x20 {
            self.cancel();
            self.ppu = Ppu::default();
            self.buffers.ready = false;
        } else {
            self.tv = Tv::default();
        }
    }

    pub(super) fn read(&self, page: u32, offset: u32) -> Option<u32> {
        let buffers = &self.buffers;
        Some(match (page, offset) {
            (PPU, 0) => self.ppu.mode,
            (PPU, 0x80) => self.ppu.irq.enable,
            (PPU, 0x84) => self.ppu.irq.flags,
            (PPU, 0x88) => self.ppu.irq.y,
            (PPU, 0x8c) => self.ppu.irq.x,
            (PPU, 0x90) => self.ppu.extra,
            (PPU, 0x94) => self.ppu.raster.map_or(0, |r| r.line & 1023),
            (PPU, 0xc4..=0xcc) => self.ppu.bases[(offset as usize - 0xc4) / 4],
            (PPU, _) => return self.ppu.layers.read(offset),
            (TV, 0) => self.tv.mode,
            (TV, 0x0c) => self.tv.fade,
            (TV, 0x18) => self.tv.irq.y,
            (TV, 0x1c) => self.tv.irq.x,
            (TV, 0x20) => self.tv.active.map_or(0, |(_, r)| r.line),
            (TV, 0x40) => self.tv.irq.enable,
            (MIU, 0..=8) => buffers.bases[offset as usize / 4],
            (BUFCTL, 4) => buffers.routing,
            (BUFCTL, 0x0c..=0x14) => buffers.text[(offset as usize - 12) / 4],
            (BUFCTL, 0x18) => buffers.producer,
            (BUFCTL, 0x20) => buffers.display,
            (BUFCTL, 0x2c) => buffers.frames,
            (BUFCTL, 0x30) => 0,
            (BUFCTL, 0x34) => buffers.fields,
            (BUFCTL, 0x3c) => buffers.p2t,
            _ => return None,
        })
    }

    pub(super) fn write(&mut self, page: u32, offset: u32, value: u32, driven: u32) -> bool {
        match (page, offset) {
            (PPU, 0) => {
                let mode = value & (ENABLE | 3);
                if self.ppu.mode != mode {
                    self.cancel();
                }
                self.ppu.mode = mode;
                if self.ppu.mode & ENABLE == 0 {
                    self.ppu.raster = None;
                }
            }
            (PPU, 0x80) => self.ppu.irq.enable = value & 7,
            (PPU, 0x84) => self.ppu.irq.flags &= !driven,
            (PPU, 0x88) => self.ppu.irq.y = value & 1023,
            (PPU, 0x8c) => self.ppu.irq.x = value & 1023,
            (PPU, 0x90) => self.ppu.extra = value & 1023,
            (PPU, 0xc4..=0xcc) => self.ppu.bases[(offset as usize - 0xc4) / 4] = value,
            (PPU, _) => return self.ppu.layers.write(offset, value),
            (TV, 0) => {
                self.tv.mode = value & 0x1fcf;
                if self.tv.mode & ENABLE == 0 {
                    self.tv.active = None;
                    self.tv.reader = Reader::default();
                    self.tv.irq.flags = 0;
                }
            }
            (TV, 0x0c) => self.tv.fade = value & 255,
            (TV, 0x18) => self.tv.irq.y = value & 1023,
            (TV, 0x1c) => self.tv.irq.x = value & 1023,
            (TV, 0x40) => {
                self.tv.irq.enable = value & 7;
                self.tv.irq.flags &= self.tv.irq.enable;
            }
            (MIU, 0..=8) => self.buffers.bases[offset as usize / 4] = value & 0x00ff_ff00,
            (BUFCTL, _) => {
                if !self.buffers.write(offset, value) {
                    return false;
                }
            }
            _ => return false,
        }
        if self
            .ppu
            .frame
            .as_ref()
            .is_some_and(|frame| self.target() != Some(frame.target))
        {
            self.cancel();
        }
        true
    }
}

impl Spg290 {
    pub(super) fn video_clock(&mut self) -> Option<VideoEvent> {
        let video = &mut self.video;
        let start = self.clocks[0x20 / 4] == 3
            && video.ppu.mode & ENABLE != 0
            && video.ppu.step(video.tv.mode & PAL != 0);
        let event = if self.clocks[0x30 / 4] == 3 && video.tv.mode & ENABLE != 0 {
            video.tv.step(&mut video.buffers)
        } else {
            None
        };
        if start {
            self.start_picture();
        }
        event
    }

    /// The current display latch, including during vertical blank.
    #[must_use]
    pub fn tv_field(&self) -> Option<Field> {
        self.video.tv.active.map(|(field, _)| field)
    }

    /// Current TV raster timing snapshot, when a TV field is active.
    #[must_use]
    pub fn tv_raster(&self) -> Option<TvRasterInfo> {
        let (field, raster) = self.video.tv.active?;
        Some(TvRasterInfo {
            field,
            clock: raster.clock,
            line: raster.line,
            clocks_per_line: raster.clocks,
            last_line: raster.last,
            divider: raster.divider,
        })
    }

    /// Whether the TV encoder clock is ungated and the TV enable bit is set.
    #[must_use]
    pub const fn tv_enabled(&self) -> bool {
        self.clocks[0x30 / 4] == 3 && self.video.tv.mode & ENABLE != 0
    }

    /// Whether the programmed TV mode selects PAL timing (`TV + 0x00` bit 1).
    #[must_use]
    pub const fn tv_pal(&self) -> bool {
        self.video.tv.mode & PAL != 0
    }

    /// Programmed `TV + 0x00` control register value.
    #[must_use]
    pub const fn tv_mode(&self) -> u32 {
        self.video.tv.mode
    }

    /// Currently latched 32-bit SDRAM sample pair feeding the TV pixel stream.
    #[must_use]
    pub const fn tv_pair(&self) -> Option<u32> {
        self.video.tv.reader.pair
    }

    /// Physical aligned SDRAM word wanted for the next pair of samples.
    #[must_use]
    pub fn tv_request(&self) -> Option<u32> {
        if self.clocks[0x30 / 4] == 3 && self.memory_enabled() {
            self.video.tv.reader.request
        } else {
            None
        }
    }

    /// Ignore replies that missed their fetch window. A failed transfer
    /// leaves the pair unavailable at the sample deadline.
    pub fn tv_reply(&mut self, address: u32, word: Option<u32>) {
        let reader = &mut self.video.tv.reader;
        if reader.request == Some(address) {
            reader.request = None;
            reader.next = word;
        }
    }

    /// Writable PPU target. Hold the producer while a completed buffer
    /// waits for the encoder, or while its slot is still on display.
    #[must_use]
    pub fn ppu_target(&self) -> Option<Buffer> {
        if self.clocks[0x20 / 4] == 3 {
            self.video.target()
        } else {
            None
        }
    }

    /// Signal the producer's final committed write. Reject obsolete targets.
    pub fn complete_ppu_frame(&mut self, target: Buffer) -> bool {
        if self.video.ppu.frame.is_some() || self.ppu_target() != Some(target) {
            return false;
        }
        let buffers = &mut self.video.buffers;
        buffers.frames = (buffers.frames + 1) & 15;
        buffers.ready = buffers.automatic();
        true
    }
}
