// SPDX-License-Identifier: MPL-2.0
//! Mode 4 picture and sprites, colour RAM, DAC levels and the Game Gear LCD. Citations refer to the numbered references in `crates/top-vdp/src/sms/mod.rs`.
//!
//! ### Mode 4 picture and sprites
//!
//! A 192-line picture shows 32 × 24 tiles from a 32 × 28 name table. The taller pictures use a 32 × 32 table. Entries are little-endian words in row-major order. Bits 8–0 select one of 512 patterns, D9 reverses X, D10 reverses Y, D11 selects the palette and D12 gives an opaque tile pixel priority over sprites. D15–13 are stored in VRAM and ignored by the renderer. Each pattern is 32 bytes. Row r starts at byte 4r, with planes from least to most significant. Bit 7 is the left pixel. Tables and patterns share the same 16 KiB, so a table placed over patterns consumes those bytes. \[1] pp. 6–11, \[2] pp. 26–29 (`official` for base layout), \[6] §§8–9, \[40], \[39] (`consensus` for extended dimensions and fields).
//!
//! Increasing R8 moves the picture **right**. The first complete column is number −floor(R8/8) modulo 32, starting at output X = R8 modulo 8. Increasing R9 moves the picture **up**. The source row for line y is (y + sampled R9) modulo 224 in 192-line mode or modulo 256 in extended modes. The horizontal lock applies to screen lines 0–15. The vertical lock forces Y displacement to zero for the last eight rendered tile columns. **Demo implementation choice.** Count columns from the first complete, fine-displaced column. \[6] §9 and \[39] use the rendered column index. \[40] compares the horizontally scrolled coordinate. The models differ with R8 nonzero. The exact lock boundary remains [U-0407] (`single-source` for each model). On SMS, R0.D5 replaces the final background and sprite pixels at X = 0–7 with the R7 backdrop. Sega illustrates a sprite at X = 0 disappearing into the blanked column. \[1] pp. 7–8, 15 (`official`). With the mask off and fine X nonzero, the exposed 1–7 pixels do not wrap the previous tile into view. Their colour source is [U-0407]. \[1] pp. 7–8, 15–17 (`official` for locks, mask and direction), \[6] §9, \[39], \[22] (`single-source` for fine-scroll edges).
//!
//! R8 is sampled once per line, so a raster split depends on which side of that line's latch a port write reaches. \[2] pp. 24–25 gives H = $F4 (`official` for GG). \[18] places the SMS sampling boundary between dot clocks −18 and −17 (H = $F3), and on MD between −15 and −14 ($F5/$F6) in its own clock convention (`single-source`). R9 is frame-latched. Sega identifies the pre-active line (internal line 511 on GG). A write during the active period, even with display switched off, does not scroll the lower part of that frame. \[1] p. 17, \[2] p. 24 (`official`), \[6] §9 (`single-source` for forced blank). Write/read coincidences within a dot remain [U-0401].
//!
//! The SAT describes 64 sprites. Bytes $00–3F hold Y in SAT order, $40–7F are unused by the normal layout, and $80 + 2n / $81 + 2n hold sprite n's X and pattern. A stored Y of zero starts on line 1, $FF starts on line 0. Only the 192-line mode interprets $D0 as a terminator. At extended heights it is an ordinary Y. Sprites clip at the left/right boundaries with no horizontal wrap. In tall mode the upper tile number is made even and the lower tile is the next one. Sprite colour comes from the second palette, and pixel code 0 is transparent. \[1] pp. 7–9, \[2] pp. 30–33 (`official` for ordinary layout), \[6] §10, \[42], \[43] (`consensus` for terminator and tall pattern pair).
//!
//! For each upcoming line, take the first eight Y matches in SAT order. A ninth match causes overflow regardless of its X or pattern opacity. The lowest SAT number wins sprite-to-sprite priority. Two nonzero sprite pixels at the same dot cause collision even when hidden behind a priority tile. The ninth excluded sprite cannot collide. A zero background pattern code lets a sprite show through even on a priority tile. If no sprite covers it, the background still displays entry zero of its selected palette. \[1] pp. 7–9, \[2] pp. 16, 29–33 (`official` for display priority and flags), \[6] §10, \[18] sprite cases (`single-source` for edge cases).
//!
//! | R1.D0 set | Effect on selected scanline slots | Example with 8 × 16 source |
//! |---|---|---|
//! | SMS1 | All selected sprites double vertically. Horizontal width for fewer than eight matches is disputed. | 8 × 32 or 16 × 32 according to the disputed selection rule |
//! | SMS2 and GG | All selected sprites double both ways, up to eight | 16 × 32 throughout |
//! | MD in PBC | Zoom bit has no effect | 8 × 16 throughout |
//!
//! \[6] §10, \[9] R1.D0 and \[16] describe the SMS2/GG and MD rows (`single-source`). **SMS1 divergence.** For N matches in SAT order (1–8), `MacDonald` describes the first four as double-width. The later forum reply applies that rule even at low occupancy. The register wiki instead widens the first max(0, N−4). They agree at N=8. After detecting vertical zoom, sverx places two solid sprites on the same line at X=0 and 15. A collision requires sprite 0 to reach X=15. The detector classifies no collision as partial zoom (SMS1) and collision as full (SMS2/GG). This discriminates the rules at N=2, but the code supplies neither a hardware run nor the widths at N=1…8. \[6] §10, \[16], \[9], \[46] (`single-source` for each account and test expectation), [U-0410] (`unknown` for the SMS1 width rule).
//! ### Colour and the handheld display
//!
//! **SMS colour RAM.** There are 32 write-only byte entries. Address bits 4–0 select the entry. D5–4 encode blue, D3–2 green, D1–0 red. D7–6 do not affect colour. A background tile can select either group of 16 colours, while sprites always select the upper group. These are 64 RGB choices, not 64 independently programmable entries. \[1] pp. 6–13 (`official`).
//!
//! | Board measured by `TmEE` | Reported millivolts for component codes 0, 1, 2, 3 | Author's 8-bit equivalents |
//! |---|---|---|
//! | SMS1, divider output | 0, 324, 620, 916 | 0, 90, 173, 255 |
//! | SMS2, VDP output (divider had high DC offset) | 0, 364, 720, 1052 | 0, 89, 174, 255 |
//! | MD1 / MD2 in SMS mode, divider output | 0, 368, 604, 952 | 0, 99, 162, 255 |
//!
//! \[31] (`hw-measured` for the boards and probe points). Preserve the published codes separately from the millivolts. For example, 364/1052 differs slightly from the SMS2 ratio of 0.350 printed by the author. The 315-5124 also has an elevated first nonzero **blue** tap relative to red and green, found in console measurements and a die inspection. The 315-5246 measurements do not show the same blue excess. The table therefore cannot establish a single channel-independent SMS1 transfer curve. Analogue board load and encoder matter to a comparison. \[32], \[31] (`hw-measured`), `crates/top-vdp/src/lib.rs` and [U-0106] for MD revision/load scope.
//!
//! **GG native.** The programmer sees 32 colours of 4096. Address bits 5–1 select a word. An even address stores green (D7–4) and red (D3–0) in a latch. The display does not change until an odd address writes blue (D3–0, D7–4 ignored) and commits the combined 12-bit word to the entry selected by that **odd** address. The even address need not belong to the same entry. For example, write $A3 to colour byte $02 and $07 to byte $09, with a new control command between them. The first entry stays unchanged and entry 4 becomes $7A3 (B,G,R). An ordinary data read still fetches VRAM. \[2] pp. 19–21, 28–29 (`official`), \[6] §§3, 5 (`single-source` for nonconsecutive example). Intervening VRAM traffic or successive odd writes are [U-0409].
//!
//! In the normal 256 × 192 raster the LCD displays X = **48…207** and Y = **24…167**, inclusive. This is a centred 20 × 18 tile window. The VDP still fetches the surrounding area. A sprite outside the LCD but on the same scanline can exhaust a sprite slot. The right scroll lock overlaps the final two visible tile columns. `VBlank`, H timing and access restrictions follow the source raster. \[2] pp. 14–16, 21, 32–34 (`official` for the aperture, scan and sprite limit), \[12] (`single-source` for the two-column overlap).
//!
//! **GG with an SMS-mode cartridge.** The hardware mode input selects byte-per-entry SMS CRAM packing and scales the central 240 source pixels (eight removed on each side). For successive pixels A, B, C, \[33] gives two LCD outputs that read as (A.r, A.g, B.b) and (B.r, C.g, C.b). A lone white A gives yellow, a lone white B gives blue then red, and a lone white C gives cyan. `MacDonald` instead reports cyan, magenta or yellow according to position. Splitting B across two pixels differs from a magenta output pixel. The channel assignment remains unmeasured in [U-0405]. \[33], \[34], \[6] §§5, 14 (`single-source` for the conflicting accounts), \[12] (`single-source` for mode selection).
//!
//! For 192-line content, observers report **128 picture rows** with eight rows of border above and below in the visible 144. The LCD wiki describes a 146-row panel drive from 218 input rows (192 plus 13 at each end), or from a 224-line picture clipped by three at each end. These use different vertical apertures. Published accounts disagree about line duplication/blending and its phase. No board-resolved scaler impulse response or native 224-line crop origin was found. \[34], \[33], \[35], [U-0405] (`single-source` for the reported geometries, `unknown` for exact row mix). For SMS RGB component codes 0–3, ares models GG drive nibbles 0,5,10,15 and MAME models 0,4,8,12. Neither source supplies a matched electrical capture. The choice, mode-switch palette retention and revision scope are [U-0404] (`unknown`). \[44], \[45], \[6] §5.
//!
//! [U-0106]: archived source
//! [U-0401]: archived source
//! [U-0404]: archived source
//! [U-0405]: archived source
//! [U-0407]: archived source
//! [U-0409]: archived source
//! [U-0410]: archived source
extern crate alloc;

use alloc::{boxed::Box, vec};
use top_bus::av::PixelCode;
use top_state::pod_struct;

use super::legacy::Mode;
use super::raster::{STATUS_DOT, V_ADVANCE_DOT, encoded_v, source_x};
use super::{Config, DOT_TICKS, DOTS_PER_LINE, FrameIrq, Revision, Vdp};
use crate::mode4_planes;

pub const SOURCE_WIDTH: u16 = 256;
pub(super) const FIRST_X_DOT: u16 = 16;
const SMS2_COLLISION_LEAD: u16 = 4;
const SPRITE_LIMIT: usize = 8;
const FIRST_BG_SLOT: u16 = 39;

/// Fetch logical Mode 4 bytes, in increasing address order. The MD drives
/// a word from its own VRAM map, whereas SMS/GG fetch directly from byte VRAM.
pub(crate) trait Mode4Fetch {
    fn pair(&self, address: usize) -> [u8; 2];

    fn byte(&self, address: usize) -> u8 {
        self.pair(address & !1)[address & 1]
    }
}

impl Mode4Fetch for [u8] {
    fn pair(&self, address: usize) -> [u8; 2] {
        read_pair(self, address)
    }

    fn byte(&self, address: usize) -> u8 {
        self[address]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VideoSignal {
    /// CRAM code with blue in bits 5–4, green in 3–2 and red in 1–0.
    Active(u8),
    /// RGB222 colour in the top or bottom overscan.
    Border(u8),
    /// Native GG colour with blue in bits 11–8, green in 7–4 and red in 3–0.
    ActiveRgb444(u16),
    /// RGB444 colour in the top or bottom overscan.
    BorderRgb444(u16),
    /// Resolved active palette index from a discrete TI VDP.
    ActiveTi(crate::ti::TiOutput, u8),
    /// Backdrop or border palette index from a discrete TI VDP.
    BorderTi(crate::ti::TiOutput, u8),
    Blank,
    Sync,
}

/// Native source code of one sample, for every board that carries one of
/// these chips: use this one, do not write another table for a new machine.
///
/// It models the picture output of the chip, before any television encoder:
///
/// - TI parts: the resolved 4-bit palette index, with the pins it leaves by.
///   [`TiOutput::Composite`](crate::ti::TiOutput::Composite) is the `COMVID`
///   pin of the TMS9918A; [`TiOutput::Component`](crate::ti::TiOutput::Component)
///   is the `Y`, `R-Y` and `B-Y` pins of the TMS9928A and TMS9929A.
/// - Sega parts: the digital colour of the pixel, RGB222 or RGB444.
/// - Bit 19 marks a dot outside the active window. Blank and sync positions
///   carry no colour, only bits 18 and 20.
#[must_use]
pub fn pixel_code(signal: VideoSignal) -> PixelCode {
    use crate::ti::TiOutput;
    let ti = |output, index| {
        let part = match output {
            TiOutput::Composite => PixelCode::TI_COMPOSITE,
            TiOutput::Component => PixelCode::TI_COMPONENT,
        };
        part | u32::from(index)
    };
    PixelCode(match signal {
        VideoSignal::Active(colour) => u32::from(colour),
        VideoSignal::Border(colour) => (1 << 19) | u32::from(colour),
        VideoSignal::ActiveRgb444(colour) => u32::from(colour),
        VideoSignal::BorderRgb444(colour) => (1 << 19) | u32::from(colour),
        VideoSignal::ActiveTi(output, index) => ti(output, index),
        VideoSignal::BorderTi(output, index) => (1 << 19) | ti(output, index),
        VideoSignal::Blank => 1 << 18,
        VideoSignal::Sync => (1 << 18) | (1 << 20),
    })
}

/// One sample in the chip's native raster order. Sega supplies its 256-dot
/// source window and vertical overscan. TI supplies the active rows with
/// horizontal borders, starting at the first left-border dot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VideoSample {
    pub tick: u64,
    pub line: u16,
    pub x: u16,
    pub signal: VideoSignal,
}

/// Rectangle in source pixels for presentation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VideoAperture {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

/// Caller-owned native-colour software frame in physical raster order.
///
/// The ordinary active picture is rows 0–191. The remaining rows carry
/// vertical overscan and blanking. Uncaptured pixels stay empty, including
/// the prefix after loading a state partway through a field.
pub struct VideoFrame {
    field: u64,
    lines: u16,
    pixels: Box<[Option<VideoSignal>]>,
}

impl VideoFrame {
    /// Allocate capture storage for a zero-based field on the SMS tick grid.
    #[must_use]
    pub fn new(field: u64) -> Self {
        Self::with_config(field, Config::new(Revision::Sms2, false))
    }

    #[must_use]
    pub fn with_config(field: u64, config: Config) -> Self {
        let lines = config.lines_per_field();
        Self {
            field,
            lines,
            pixels: vec![None; usize::from(lines) * usize::from(SOURCE_WIDTH)].into_boxed_slice(),
        }
    }

    /// Capture one sample belonging to this field.
    pub fn record(&mut self, sample: VideoSample) {
        let field_ticks = u64::from(self.lines) * u64::from(DOTS_PER_LINE) * DOT_TICKS;
        if sample.tick / field_ticks == self.field
            && sample.line < self.lines
            && sample.x < SOURCE_WIDTH
        {
            let index =
                usize::from(sample.line) * usize::from(SOURCE_WIDTH) + usize::from(sample.x);
            self.pixels[index] = Some(sample.signal);
        }
    }

    /// One physical source line of 256 sample positions, including any gaps.
    #[must_use]
    pub fn row(&self, line: u16) -> Option<&[Option<VideoSignal>]> {
        let width = usize::from(SOURCE_WIDTH);
        let start = usize::from(line) * width;
        self.pixels.get(start..start + width)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Tile {
    pixels: [u8; 8],
    palette: u8,
    priority: bool,
    flip_x: bool,
}

pod_struct!(Tile {
    1 => pixels: [u8; 8], 2 => palette: u8, 3 => priority: bool, 4 => flip_x: bool,
});

impl Tile {
    /// No tile fetched yet: colour 0 of the first palette, behind sprites.
    /// Every line starts with an empty tile buffer.
    const EMPTY: Self = Self {
        pixels: [0; 8],
        palette: 0,
        priority: false,
        flip_x: false,
    };
}

impl Default for Tile {
    #[inline]
    fn default() -> Self {
        Self::EMPTY
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PatternFetch {
    address: u16,
    low: [u8; 2],
}

pod_struct!(PatternFetch {
    1 => address: u16 => 0..0x4000, 2 => low: [u8; 2],
});

impl PatternFetch {
    /// No fetch in progress. `start` writes both fields before a fetch reads
    /// them.
    const IDLE: Self = Self {
        address: 0,
        low: [0; 2],
    };

    fn start(&mut self, pattern: u16, row: u8) {
        self.address = pattern * 32 + u16::from(row) * 4;
        self.low = [0; 2];
    }

    fn finish(self, vram: &(impl Mode4Fetch + ?Sized), address: u16) -> [u8; 8] {
        let [p2, p3] = vram.pair(usize::from(address) + 2);
        mode4_planes::unpack([self.low[0], self.low[1], p2, p3])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SatEntry {
    index: u8,
    row: u8,
    tall: bool,
    zoom: bool,
}

pod_struct!(SatEntry {
    1 => index: u8 => 0..64, 2 => row: u8 => 0..16, 3 => tall: bool, 4 => zoom: bool,
});

impl SatEntry {
    /// An unused slot. `SatScan::valid` requires this value past `count`.
    const EMPTY: Self = Self {
        index: 0,
        row: 0,
        tall: false,
        zoom: false,
    };
}

impl Default for SatEntry {
    #[inline]
    fn default() -> Self {
        Self::EMPTY
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SatScan {
    target: Option<u16>,
    entries: [SatEntry; SPRITE_LIMIT],
    count: u8,
    stopped: bool,
    ninth: Option<u8>,
}

pod_struct!(SatScan {
    1 => target: Option<u16>, 2 => entries: [SatEntry; SPRITE_LIMIT], 3 => count: u8 => 0..9,
    4 => stopped: bool, 5 => ninth: Option<u8>,
});

impl Default for SatScan {
    #[inline]
    fn default() -> Self {
        Self::IDLE
    }
}

impl SatScan {
    /// No line is being evaluated, so nothing is selected or overflowed.
    const IDLE: Self = Self {
        target: None,
        entries: [SatEntry::EMPTY; SPRITE_LIMIT],
        count: 0,
        stopped: false,
        ninth: None,
    };

    fn valid(&self, lines: u16) -> bool {
        let Some((entries, unused)) = self.entries.split_at_checked(usize::from(self.count)) else {
            return false;
        };
        let last = entries.last();
        self.target
            .map_or(entries.is_empty() && !self.stopped, |line| line < lines)
            && self.ninth.is_none_or(|index| {
                self.stopped
                    && entries.len() == SPRITE_LIMIT
                    && index < 64
                    && last.is_some_and(|entry| entry.index < index)
            })
            && entries.windows(2).all(|pair| pair[0].index < pair[1].index)
            && entries
                .iter()
                .all(|entry| entry.row < if entry.tall { 16 } else { 8 })
            && unused.iter().all(|&entry| entry == SatEntry::default())
    }

    fn sample_pair(
        &mut self,
        vram: &(impl Mode4Fetch + ?Sized),
        registers: &[u8; 11],
        height: u16,
        first: u8,
        pal: bool,
    ) {
        let Some(line) = self.target else { return };
        let y = encoded_v(line, height, pal);
        let tall = registers[1] & 2 != 0;
        let zoom = registers[1] & 1 != 0;
        let rows = if tall { 16 } else { 8 };
        let base = sat_base(registers[5]);
        for index in first..first + 2 {
            if self.stopped {
                break;
            }
            let raw = vram.byte(base + usize::from(index));
            if raw == 0xd0 && height == 192 {
                self.stopped = true;
                break;
            }
            let row = y.wrapping_sub(raw.wrapping_add(1)) >> u8::from(zoom);
            if row >= rows {
                continue;
            }
            let count = usize::from(self.count);
            if count == SPRITE_LIMIT {
                self.ninth = Some(index);
                self.stopped = true;
                break;
            }
            self.entries[count] = SatEntry {
                index,
                row,
                tall,
                zoom,
            };
            self.count += 1;
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Sprite {
    x: i16,
    zoom: bool,
    pixels: [u8; 8],
}

pod_struct!(Sprite { 1 => x: i16, 2 => zoom: bool, 3 => pixels: [u8; 8] });

impl Default for Sprite {
    #[inline]
    fn default() -> Self {
        Self::EMPTY
    }
}

impl Sprite {
    /// An unfilled slot: all pixels transparent.
    const EMPTY: Self = Self {
        x: 0,
        zoom: false,
        pixels: [0; 8],
    };

    fn pixel(self, x: u16) -> u8 {
        // A dot left of the sprite wraps to an offset past its last pixel.
        let offset = x.wrapping_sub(u16::from_ne_bytes(self.x.to_ne_bytes()));
        self.pixels
            .get(usize::from(offset >> u8::from(self.zoom)))
            .copied()
            .unwrap_or(0)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct SpriteLine {
    rows: [Sprite; SPRITE_LIMIT],
    count: u8,
}

pod_struct!(SpriteLine { 1 => rows: [Sprite; SPRITE_LIMIT], 2 => count: u8 => 0..9 });

impl Default for SpriteLine {
    #[inline]
    fn default() -> Self {
        Self::EMPTY
    }
}

impl SpriteLine {
    /// A line with no sprite.
    const EMPTY: Self = Self {
        rows: [Sprite::EMPTY; SPRITE_LIMIT],
        count: 0,
    };

    fn valid(&self) -> bool {
        self.rows.iter().all(|sprite| {
            (-8..256).contains(&sprite.x) && sprite.pixels.iter().all(|&pixel| pixel < 16)
        })
    }

    pub(crate) fn valid_unzoomed(&self) -> bool {
        self.valid() && self.rows.iter().all(|sprite| !sprite.zoom)
    }

    fn collides(&self, x: u16) -> bool {
        self.count > 1 && self.opaque_pixels(x).nth(1).is_some()
    }

    fn opaque_pixels(&self, x: u16) -> impl Iterator<Item = u8> + '_ {
        self.rows[..usize::from(self.count)]
            .iter()
            .map(move |sprite| sprite.pixel(x))
            .filter(|&colour| colour != 0)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Picture {
    h_scroll: u8,
    v_scroll: u8,
    seam_palette: u8,
    // At most three tiles can be in flight, including the partially fetched
    // tile, with up to seven dots of horizontal fine scroll.
    tiles: [Tile; 4],
    scan: SatScan,
    current_sprites: SpriteLine,
    next_sprites: SpriteLine,
    overflow: Option<u8>,
    pattern: PatternFetch,
}

pod_struct!(Picture {
    1 => h_scroll: u8, 2 => v_scroll: u8, 3 => seam_palette: u8, 4 => tiles: [Tile; 4],
    5 => scan: SatScan, 6 => current_sprites: SpriteLine, 7 => next_sprites: SpriteLine,
    8 => overflow: Option<u8>, 9 => pattern: PatternFetch,
});

impl Default for Picture {
    #[inline]
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl Picture {
    /// Cold state. The internal latches have no measured cold value
    /// (U-0403), so these are the deterministic seeds of that entry.
    pub(super) const POWER_ON: Self = Self {
        // The scroll latches are sampled from R8 at a line event and from R9
        // at the end of the field. The first line, and R9 for the whole first
        // field, use these seeds.
        h_scroll: 0,
        v_scroll: 0,
        // No left-edge seam tile chosen (U-0407), as at every line start.
        seam_palette: 0,
        // Nothing has been fetched, evaluated or selected.
        tiles: [Tile::EMPTY; 4],
        scan: SatScan::IDLE,
        current_sprites: SpriteLine::EMPTY,
        next_sprites: SpriteLine::EMPTY,
        overflow: None,
        pattern: PatternFetch::IDLE,
    };

    pub(super) fn debug_scan(&self) -> (Option<u16>, [Option<u8>; 8]) {
        let scan = &self.scan;
        let entries = core::array::from_fn(|i| {
            (i < usize::from(scan.count)).then_some(scan.entries[i].index)
        });
        (scan.target, entries)
    }

    pub(super) fn valid(&self, lines: u16) -> bool {
        matches!(self.seam_palette, 0 | 16)
            && self.tiles.iter().all(|tile| {
                matches!(tile.palette, 0 | 16) && tile.pixels.iter().all(|&pixel| pixel < 16)
            })
            && self.scan.valid(lines)
            && self.overflow.is_none_or(|index| index < 64)
            && self.pattern.address.trailing_zeros() >= 2
            && [self.current_sprites, self.next_sprites]
                .iter()
                .all(SpriteLine::valid)
    }

    fn fetch_background(
        &mut self,
        vram: &(impl Mode4Fetch + ?Sized),
        registers: &[u8; 11],
        line: u16,
        height: u16,
        cell: (u16, u16),
        revision: Revision,
    ) {
        let sms1 = revision == Revision::Sms1;
        let (column, phase) = cell;
        let tile = &mut self.tiles[usize::from(column % 4)];
        match phase {
            0 => {
                let scroll_y = if registers[0] & 0x80 != 0 && column >= 24 {
                    0
                } else {
                    u16::from(self.v_scroll)
                };
                let (base, rows) = if height == 192 {
                    (usize::from(registers[2] & 0x0e) << 10, 224)
                } else {
                    ((usize::from(registers[2] & 0x0c) << 10) | 0x0700, 256)
                };
                let y = (line + scroll_y) % rows;
                let x = column.wrapping_sub(u16::from(self.h_scroll >> 3)) & 31;
                let mut name = base + usize::from((y / 8 * 32 + x) * 2);
                if sms1 && registers[2] & 1 == 0 {
                    name &= !0x400;
                }
                let entry = u16::from_le_bytes(vram.pair(name));
                let row = (y % 8).to_le_bytes()[0] ^ if entry & 0x400 != 0 { 7 } else { 0 };
                self.pattern.start(entry & 0x1ff, row);
                *tile = Tile {
                    palette: if entry & 0x800 != 0 { 16 } else { 0 },
                    priority: entry & 0x1000 != 0,
                    flip_x: entry & 0x200 != 0,
                    ..Tile::default()
                };

                // U-0407: select a palette-zero entry from tile $100.
                if column == 0 && self.h_scroll & 7 != 0 {
                    let previous_row = usize::from(y.wrapping_sub(1) & 7);
                    self.seam_palette = (vram.byte(0x2001 + 4 * previous_row) & 8) << 1;
                }
            }
            2 => {
                let address = if sms1 {
                    self.pattern.address & (0x003f | u16::from(registers[3]) << 6)
                } else {
                    self.pattern.address
                };
                self.pattern.low = vram.pair(usize::from(address));
            }
            3 => {
                let address = if sms1 {
                    self.pattern.address & (0x07ff | u16::from(registers[4] & 7) << 11)
                } else {
                    self.pattern.address
                };
                tile.pixels = self.pattern.finish(vram, address);
            }
            _ => {}
        }
    }

    fn background_pixel(&self, x: u16) -> (u8, bool) {
        let Some(offset) = x.checked_sub(u16::from(self.h_scroll & 7)) else {
            return (self.seam_palette, false);
        };
        let tile = &self.tiles[usize::from((offset / 8) % 4)];
        let column = usize::from(offset % 8) ^ if tile.flip_x { 7 } else { 0 };
        let colour = tile.pixels[column];
        (tile.palette + colour, tile.priority && colour != 0)
    }

    fn pixel(&self, x: u16) -> u8 {
        let (background, priority) = self.background_pixel(x);
        if priority {
            background
        } else {
            self.current_sprites
                .opaque_pixels(x)
                .next()
                .map_or(background, |sprite| 16 + sprite)
        }
    }

    fn fetch_sprite(
        &mut self,
        vram: &(impl Mode4Fetch + ?Sized),
        registers: &[u8; 11],
        index: usize,
        phase: u16,
        revision: Revision,
    ) {
        if index >= usize::from(self.next_sprites.count) {
            return;
        }
        let sprite = &mut self.next_sprites.rows[index];
        // U-0400: position/name first, followed by two plane-pair slots.
        match phase {
            0 => {
                let sat = self.scan.entries[index];
                let sms1 = revision == Revision::Sms1;
                let half = if sms1 && registers[5] & 1 == 0 {
                    0
                } else {
                    0x80
                };
                let address = sat_base(registers[5]) + half + usize::from(sat.index) * 2;
                let [x, tile] = vram.pair(address);
                sprite.x = i16::from(x) - if registers[0] & 8 != 0 { 8 } else { 0 };
                // U-0410: use the occupancy rule pending a hardware sweep.
                sprite.zoom = sat.zoom
                    && (revision != Revision::Sms1
                        || index < usize::from(self.next_sprites.count.saturating_sub(4)));
                let tile = if sat.tall {
                    (tile & !1) + sat.row / 8
                } else {
                    tile
                };
                let bank = u16::from(registers[6] & 4) << 6;
                let mask = if sms1 {
                    0x3f | (registers[6] & 3) << 6
                } else {
                    0xff
                };
                self.pattern
                    .start(bank | u16::from(tile & mask), sat.row & 7);
            }
            1 => self.pattern.low = vram.pair(usize::from(self.pattern.address)),
            _ => sprite.pixels = self.pattern.finish(vram, self.pattern.address),
        }
    }
}

/// MD fetches pairs of sprite attributes before their respective pattern
/// words. Keep the two partial fetches while sharing the Mode 4 evaluator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct MdMode4Picture {
    picture: Picture,
    sprite_patterns: [PatternFetch; 2],
}

pod_struct!(MdMode4Picture { 1 => picture: Picture, 2 => sprite_patterns: [PatternFetch; 2] });

impl Default for MdMode4Picture {
    #[inline]
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl MdMode4Picture {
    /// Cold state, also used when software switches Mode 4 on or off. These
    /// are zero seeds, as on the 8-bit chips: no cited source gives the cold
    /// or mode-switch latches of the Mega Drive VDP.
    const POWER_ON: Self = Self {
        picture: Picture::POWER_ON,
        // No sprite pattern fetch is in progress.
        sprite_patterns: [PatternFetch::IDLE; 2],
    };

    pub(crate) fn valid(&self) -> bool {
        self.picture.valid(192)
            && self.picture.current_sprites.valid_unzoomed()
            && self.picture.next_sprites.valid_unzoomed()
            && self.picture.scan.entries.iter().all(|entry| !entry.zoom)
            && self
                .sprite_patterns
                .iter()
                .all(|pattern| pattern.address.trailing_zeros() >= 2)
    }

    pub(crate) fn start_line(&mut self) {
        self.picture.current_sprites = core::mem::take(&mut self.picture.next_sprites);
    }

    pub(crate) fn latch_scroll(&mut self, registers: &[u8; 11], line: u16) {
        self.picture.h_scroll = horizontal_scroll(registers, line);
        if line == 0 {
            self.picture.v_scroll = registers[9];
        }
    }

    pub(crate) fn start_scan(&mut self, target: Option<u16>) {
        self.picture.scan = SatScan {
            target,
            ..SatScan::default()
        };
    }

    pub(crate) fn sprite_y(&mut self, vram: &impl Mode4Fetch, registers: &[u8; 11], first: u8) {
        self.picture
            .scan
            .sample_pair(vram, registers, 192, first, false);
    }

    pub(crate) fn start_sprite_fetch(&mut self) {
        self.picture.next_sprites.count = self.picture.scan.count;
        self.picture.overflow = self.picture.scan.ninth;
    }

    pub(crate) fn sprite(
        &mut self,
        vram: &impl Mode4Fetch,
        registers: &[u8; 11],
        index: usize,
        phase: u16,
    ) {
        let pattern = &mut self.sprite_patterns[index % 2];
        core::mem::swap(&mut self.picture.pattern, pattern);
        self.picture
            .fetch_sprite(vram, registers, index, phase, Revision::Sms2);
        core::mem::swap(&mut self.picture.pattern, pattern);
    }

    pub(crate) fn background(
        &mut self,
        vram: &impl Mode4Fetch,
        registers: &[u8; 11],
        line: u16,
        slot: u16,
    ) {
        let offset = slot - FIRST_BG_SLOT;
        self.picture.fetch_background(
            vram,
            registers,
            line,
            192,
            (offset / 4, offset % 4),
            Revision::Sms2,
        );
    }

    pub(crate) fn overflow(&self) -> bool {
        self.picture.overflow.is_some()
    }

    pub(crate) fn pixel(&self, x: u16) -> (u8, bool) {
        (
            self.picture.pixel(x),
            self.picture.current_sprites.collides(x),
        )
    }
}

pub(crate) fn horizontal_scroll(registers: &[u8], line: u16) -> u8 {
    if line < 16 && registers[0] & 0x40 != 0 {
        0
    } else {
        registers[8]
    }
}

pub(crate) const fn backdrop_index(registers: &[u8]) -> u8 {
    16 + (registers[7] & 15)
}

pub(crate) fn display_at(registers: &[u8], x: u16) -> bool {
    registers[1] & 0x40 != 0 && (x >= 8 || registers[0] & 0x20 == 0)
}

impl Vdp {
    /// Game Gear LCD crop for the current source height. NTSC 240 has no
    /// stable new LCD picture (U-0402). Native 224 uses the U-0405 demo crop.
    #[must_use]
    pub fn lcd_aperture(&self) -> Option<VideoAperture> {
        if self.config.revision != Revision::GameGear3155377 || self.height() == 240 {
            return None;
        }
        Some(VideoAperture {
            x: 48,
            y: (self.height() - 144) / 2,
            width: 160,
            height: 144,
        })
    }

    pub(super) fn stable_mode4(&self, height: u16) -> bool {
        self.state.legacy.mode == Mode::Mode4
            && stable_mode4(self.mode4_bits(), height, self.config)
    }

    pub(super) fn step_picture(&mut self, line: u16, dot: u16, slot: Option<u16>, height: u16) {
        let lines = self.config.lines_per_field();
        let next_line = if line + 1 == lines { 0 } else { line + 1 };
        let mode4 = self.stable_mode4(height);
        let registers = &self.state.registers;
        let picture = &mut self.state.picture;

        if dot == 0 {
            picture.current_sprites = core::mem::take(&mut picture.next_sprites);
            picture.tiles = [Tile::default(); 4];
            picture.seam_palette = 0;
            picture.overflow = None;
        }
        if dot == self.config.revision.line_event_dot() {
            picture.h_scroll = horizontal_scroll(registers, next_line);
        }
        if dot == V_ADVANCE_DOT && next_line == 0 {
            picture.v_scroll = registers[9];
        }

        if !mode4 {
            // U-0408: discard in-flight Mode 4 evaluation through an
            // unsupported mode. Already latched status is acknowledged by the port.
            picture.scan = SatScan::default();
            picture.overflow = None;
            return;
        }
        self.step_mode4(line, dot, slot, height);
    }

    pub(super) fn step_mode4(&mut self, line: u16, dot: u16, slot: Option<u16>, height: u16) {
        let lines = self.config.lines_per_field();
        let pal = self.config.pal;
        let next_line = if line + 1 == lines { 0 } else { line + 1 };
        let registers = &self.state.registers;
        let picture = &mut self.state.picture;
        if let Some(slot) = slot {
            let vram = self.vram.bytes();
            match slot {
                0..=11 | 17..=28 => {
                    if slot == 0 {
                        // The Y scan is complete. These rows go live next line.
                        picture.next_sprites.count = picture.scan.count;
                        picture.overflow = picture.scan.ninth;
                    }
                    let (index, phase) = sprite_fetch_phase(slot);
                    picture.fetch_sprite(vram, registers, index, phase, self.config.revision);
                }
                31 => {
                    // The first pairs precede the H wrap; pairs 16–63 straddle
                    // the next line's background fetches.
                    let target = (next_line + 1) % lines;
                    picture.scan = SatScan {
                        target: in_picture_or_border(target, height, pal).then_some(target),
                        ..SatScan::default()
                    };
                    picture.scan.sample_pair(vram, registers, height, 0, pal);
                }
                32..=38 => picture.scan.sample_pair(
                    vram,
                    registers,
                    height,
                    ((slot - 31) * 2).to_le_bytes()[0],
                    pal,
                ),
                39..=166 => {
                    if line < height {
                        picture.fetch_background(
                            vram,
                            registers,
                            line,
                            height,
                            // U-0400: name and planes in phases 0, 2 and 3.
                            ((slot - FIRST_BG_SLOT) / 4, (slot - FIRST_BG_SLOT) % 4),
                            self.config.revision,
                        );
                    }
                    if let Some(first) = interleaved_y_pair(slot) {
                        picture
                            .scan
                            .sample_pair(vram, registers, height, first, pal);
                    }
                }
                _ => {}
            }
        }

        let gg = self.config.revision == Revision::GameGear3155377;
        // GG overflow is qualified by D7 as well as the target source line.
        if dot == STATUS_DOT
            && self.state.legacy.next_mode == Mode::Mode4
            && next_line < height
            && (!gg || !matches!(self.state.frame_irq, FrameIrq::Visible))
        {
            if let Some(index) = self.state.picture.overflow {
                self.flag_overflow(index);
            }
        }
        let lead = if gg { 0 } else { SMS2_COLLISION_LEAD };
        if let Some(x) = source_x(dot + lead) {
            let collision_enabled = if gg {
                line < height && self.state.registers[1] & 0x40 != 0
            } else {
                in_picture_or_border(line, height, pal) && self.display_at(x)
            };
            if collision_enabled && self.state.picture.current_sprites.collides(x) {
                self.flag_collision();
            }
        }
    }

    pub(super) fn video_signal(&self, line: u16, x: u16, height: u16) -> VideoSignal {
        if !self.stable_mode4(height) {
            return VideoSignal::Blank;
        }
        self.mode4_signal(line, x, height)
    }

    pub(super) fn mode4_signal(&self, line: u16, x: u16, height: u16) -> VideoSignal {
        let backdrop = backdrop_index(&self.state.registers);
        let blank = vertical_blank(height, self.config.pal);
        if line < height {
            if !self.display_at(x) {
                return self.palette_signal(backdrop, false);
            }
            self.palette_signal(self.state.picture.pixel(x), false)
        } else if (blank.start + 3..blank.start + 6).contains(&line) {
            VideoSignal::Sync
        } else if blank.contains(&line) {
            VideoSignal::Blank
        } else {
            self.palette_signal(backdrop, true)
        }
    }

    pub(super) fn palette_signal(&self, index: u8, border: bool) -> VideoSignal {
        let bytes = self.cram.bytes();
        let index = usize::from(index);
        match (self.config.revision, border) {
            (Revision::Sms1 | Revision::Sms2, false) => VideoSignal::Active(bytes[index]),
            (Revision::Sms1 | Revision::Sms2, true) => VideoSignal::Border(bytes[index]),
            (Revision::GameGear3155377, border) => {
                let [rg, b] = read_pair(bytes, index * 2);
                let colour = u16::from_le_bytes([rg, b & 0x0f]);
                if border {
                    VideoSignal::BorderRgb444(colour)
                } else {
                    VideoSignal::ActiveRgb444(colour)
                }
            }
        }
    }

    fn display_at(&self, x: u16) -> bool {
        display_at(&self.state.registers, x)
    }
}

// SMS VDP spec, vertical regions for each stable height.
#[must_use]
pub const fn vertical_blank(height: u16, pal: bool) -> core::ops::Range<u16> {
    let first = match (pal, height) {
        (true, 192) => 240,
        (true, 224) => 256,
        (true, _) => 264,
        (false, 224) => 232,
        (false, _) => 216,
    };
    first..first + 19
}

fn in_picture_or_border(line: u16, height: u16, pal: bool) -> bool {
    !vertical_blank(height, pal).contains(&line)
}

fn stable_mode4(bits: u8, height: u16, config: Config) -> bool {
    (height != 240 || config.pal)
        && (bits & 1 == 0 || config.revision != Revision::Sms1 && bits & 2 != 0)
}

fn sat_base(r5: u8) -> usize {
    usize::from(r5 & 0x7e) << 7
}

fn read_pair(vram: &[u8], address: usize) -> [u8; 2] {
    [vram[address], vram[address + 1]]
}

// U-0400: position/name first, then the two plane pairs.
fn sprite_fetch_phase(slot: u16) -> (usize, u16) {
    let (index, phase) = if slot < 12 {
        (slot / 3, slot % 3)
    } else {
        (4 + (slot - 17) / 3, (slot - 17) % 3)
    };
    (usize::from(index), phase)
}

fn interleaved_y_pair(slot: u16) -> Option<u8> {
    let offset = slot.checked_sub(44)?;
    let group = offset / 16;
    match offset % 16 {
        0 | 4 | 8 => Some((16 + group * 6 + (offset % 16) / 2).to_le_bytes()[0]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picture_rejects_impossible_sat_scan_states() {
        let scan = SatScan {
            target: Some(0),
            entries: core::array::from_fn(|index| SatEntry {
                index: u8::try_from(index).unwrap(),
                ..SatEntry::default()
            }),
            count: 8,
            stopped: true,
            ninth: Some(8),
        };
        assert!(
            Picture {
                scan,
                ..Picture::default()
            }
            .valid(crate::sms::LINES_PER_FIELD)
        );
        for invalid in [
            SatScan {
                stopped: false,
                ..scan
            },
            SatScan { count: 7, ..scan },
            SatScan {
                count: 7,
                ninth: None,
                ..scan
            },
            SatScan {
                target: None,
                ..scan
            },
        ] {
            assert!(
                !Picture {
                    scan: invalid,
                    ..Picture::default()
                }
                .valid(crate::sms::LINES_PER_FIELD)
            );
        }
    }
}
