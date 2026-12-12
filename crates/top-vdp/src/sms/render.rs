// SPDX-License-Identifier: MPL-2.0
extern crate alloc;

use alloc::{boxed::Box, vec};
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

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
struct Tile {
    pixels: [u8; 8],
    palette: u8,
    priority: bool,
    flip_x: bool,
}

pod_struct!(Tile {
    1 => pixels: [u8; 8], 2 => palette: u8, 3 => priority: bool, 4 => flip_x: bool,
});

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
struct PatternFetch {
    address: u16,
    low: [u8; 2],
}

pod_struct!(PatternFetch {
    1 => address: u16 => 0..0x4000, 2 => low: [u8; 2],
});

impl PatternFetch {
    fn start(&mut self, pattern: u16, row: u8) {
        self.address = pattern * 32 + u16::from(row) * 4;
        self.low = [0; 2];
    }

    fn finish(self, vram: &(impl Mode4Fetch + ?Sized), address: u16) -> [u8; 8] {
        let [p2, p3] = vram.pair(usize::from(address) + 2);
        mode4_planes::unpack([self.low[0], self.low[1], p2, p3])
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct SatEntry {
    index: u8,
    row: u8,
    tall: bool,
    zoom: bool,
}

pod_struct!(SatEntry {
    1 => index: u8 => 0..64, 2 => row: u8 => 0..16, 3 => tall: bool, 4 => zoom: bool,
});

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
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

impl SatScan {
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

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
struct Sprite {
    x: i16,
    zoom: bool,
    pixels: [u8; 8],
}

pod_struct!(Sprite { 1 => x: i16, 2 => zoom: bool, 3 => pixels: [u8; 8] });

impl Sprite {
    fn pixel(self, x: u16) -> u8 {
        let offset = i32::from(x) - i32::from(self.x);
        usize::try_from(offset)
            .ok()
            .and_then(|offset| self.pixels.get(offset >> usize::from(self.zoom)))
            .copied()
            .unwrap_or(0)
    }
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub(crate) struct SpriteLine {
    rows: [Sprite; SPRITE_LIMIT],
    count: u8,
}

pod_struct!(SpriteLine { 1 => rows: [Sprite; SPRITE_LIMIT], 2 => count: u8 => 0..9 });

impl SpriteLine {
    fn valid(&self) -> bool {
        self.rows.iter().all(|sprite| {
            (-8..256).contains(&sprite.x) && sprite.pixels.iter().all(|&pixel| pixel < 16)
        })
    }

    pub(crate) fn valid_unzoomed(&self) -> bool {
        self.valid() && self.rows.iter().all(|sprite| !sprite.zoom)
    }

    fn collides(&self, x: u16) -> bool {
        self.opaque_pixels(x).nth(1).is_some()
    }

    fn opaque_pixels(&self, x: u16) -> impl Iterator<Item = u8> + '_ {
        self.rows[..usize::from(self.count)]
            .iter()
            .map(move |sprite| sprite.pixel(x))
            .filter(|&colour| colour != 0)
    }
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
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

impl Picture {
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
#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub(crate) struct MdMode4Picture {
    picture: Picture,
    sprite_patterns: [PatternFetch; 2],
}

pod_struct!(MdMode4Picture { 1 => picture: Picture, 2 => sprite_patterns: [PatternFetch; 2] });

impl MdMode4Picture {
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

    pub(super) fn step_picture(&mut self, line: u16, dot: u16, slot: Option<u16>, height: u16) {
        let lines = self.config.lines_per_field();
        let pal = self.config.pal;
        let next_line = (line + 1) % lines;
        let mode4 = self.state.legacy.mode == Mode::Mode4
            && stable_mode4(self.mode4_bits(), height, self.config);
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
        let registers = &self.state.registers;
        if !stable_mode4(self.mode4_bits(), height, self.config) {
            return VideoSignal::Blank;
        }
        let backdrop = backdrop_index(registers);
        let blank = vertical_blank(height, self.config.pal);
        match line {
            y if y < height => {
                if !self.display_at(x) {
                    return self.palette_signal(backdrop, false);
                }
                self.palette_signal(self.state.picture.pixel(x), false)
            }
            y if (blank.start + 3..blank.start + 6).contains(&y) => VideoSignal::Sync,
            y if blank.contains(&y) => VideoSignal::Blank,
            _ => self.palette_signal(backdrop, true),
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
