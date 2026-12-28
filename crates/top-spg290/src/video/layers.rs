// SPDX-License-Identifier: MPL-2.0
//! Sunplus SPG290A picture producer.
//!
//! # Used in
//!
//! Mattel `HyperScan` K4386, U7. Board and open questions in \[1].
//!
//! # Overview
//!
//! Three scrolling text planes and up to 512 sprites feed a line buffer.
//! Return aligned SDRAM reads and paired RGB565 writes to the parent for
//! arbitration. The service raster starts work on its 27 MHz reference.
//! The last accepted store publishes a picture independently of TV sync.
//! Register definitions are official \[2] pp. 61–62, 93–106 unless noted.
//!
//! # Register / port map
//!
//! Physical word offsets in hex, RW. Internal RAM has one entry per word
//! except for the two-word sprite records. Text group stride is 1C.
//!
//! ```text
//! 08010000  04 origin bit 1 (set for top left), enable bit 0
//!           08 final sprite 8:0    0C subtract 0    10 key enable 16, RGB565 15:0
//! 20/3C/58 +00 X 9:0  +04 Y 8:0  +08 attributes 14:0  +0C control
//!          +10 number/line table  +18 blend 5:0
//!   attr   depth 14:13, bank 12:8, height 7:6, width 5:4, V/H 3:2, colour 1:0
//!   ctrl   RGB565 12, blend 8, RGB555 7, V/H scale 6:5, move 4, enable 3,
//!          wallpaper 2, register attributes 1, bitmap 0
//! 74/78/7C vertical scale 9:0, start line 13:0, signed step 7:0
//! A0/AC/B8 three bases per plane    D0 sprite patterns
//! 1000/1800 text/sprite palettes    2000/3000 line shift/horizontal scale
//! 4000+8n  X 25:16, number 15:0    +4 level 31:26, Y 25:16, blend 15, attr 14:0
//! 08090000 0C/10/14 bitmap buffer selectors 1:0
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Wrap the visible window on 512x256 (QVGA) or 1024x512 (VGA).
//!    Character dimensions are independent powers of two from 8 to 64.
//!    Mirror within the cell. Wallpaper repeats cell or line zero. Bitmaps
//!    ignore flips. \[2] pp. 66–68, 72–78, 89–92, \[3] pp. 56–57.
//!    Take consecutive halfword character numbers and word line offsets
//!    in units of two bytes (single-source \[4]). The first base supplies
//!    tiles, the selected base supplies bitmaps. Use the high nibble
//!    first and four storage bits even for four colours per \[2] pp. 68,
//!    73. Use bank strides 16, 16, 64 and 256, within each palette.
//! 2. Visit increasing depths. Within each, later text planes cover
//!    earlier ones, followed by sprites in address order through the
//!    inclusive limit (single-source \[4] for inclusivity). Number zero
//!    suppresses a sprite. In top-left mode coordinates wrap at 1024,
//!    allowing both negative clipping and the right edge of VGA. \[2]
//!    pp. 69–71, 78, 87, 93, 101, 106.
//! 3. Reject bit 15 in RGB555 palettes and direct samples, or an exact
//!    enabled key in RGB565, before blending. Weight the incoming sample
//!    by level/63, adding or subtracting the complementary background
//!    contribution independently per component. \[2] pp. 69, 90, 93–96,
//!    99–100, \[4] (single-source for denominator).
//! 4. Add the enabled horizontal offset to scroll. Scale only plane 1
//!    characters horizontally about the centre, with 128 at unity.
//!    Vertical scale is shared with 32 at unity. Start at the programmed
//!    output line. Use the field widths on p. 97 over the smaller
//!    diagrams on pp. 81–82. \[2] pp. 79–86, 97, 100, \[3] pp. 59–61.
//!
//! # Known unknowns
//!
//! No ledger range allocated. Q6 \[1] needs hardware traces. Model choices
//! below are unverified. Snapshot controls and descriptors per output
//! line. Retain one table word and the two pattern words needed across
//! a packed pixel boundary per source. Look up palettes on consumption.
//! Pack six-bit indices MSB first across bytes. Expand green by repeating
//! its high bit. Start on black, truncate once and clamp negative mixes.
//! Use the wide map for HVGA. Centre-origin sprites use signed displacements
//! of the sprite centre, positive Y up. Interpret the step as 1/1024 pixel
//! per line squared from the ramps on p. 83. Clip scaled windows.
//!
//! The guide describes array attributes but reserves 34/50/6C and gives
//! no packing or base rule. Leave those character planes unresolved, with
//! no speculative reads. Bitmap attributes follow p. 92. \[5] reports
//! register mode only. No VGA-to-CIF filter, hardware texture switching,
//! burst timing or measured fault recovery. Require natural alignment for
//! table entries, direct pixels and output pairs. Drop a failed frame and retry
//! at the next service boundary. Leave the external producer available
//! when there are no enabled sources.
//!
//! # References
//!
//! 1. `docs/research/hyperscan/README.md:209–244,460` and
//!    `docs/research/hyperscan/plan.md:108–126,280–281`.
//! 2. Sunplus [SPG290 Register Guide v1.0](https://github.com/ppcasm/score-sdk/blob/c382097edc0888a44f22c3116db9c153142a31cd/documentation/score7/SPG290A_REGISTER_GUIDE_V1.0.pdf).
//! 3. Sunplus [SPG290 Programming Guide v0.5](https://github.com/ppcasm/score-sdk/blob/c382097edc0888a44f22c3116db9c153142a31cd/documentation/score7/SPG290_PROGRAMMING_GUIDE_V0.5.pdf).
//! 4. [MAME](https://github.com/mamedev/mame/tree/72764c31cd48f12e82bc86fbd8f92a33972a5dbd),
//!    `src/devices/machine/spg290_ppu.cpp:330–345,388–391,427–448,474–480,546–555`.
//! 5. [Flick](https://github.com/vs-sr-dev/flick/tree/6e357336fb2c4ab1ab62abad62b3114466bf0393),
//!    `RECON.md:205–215`.

use super::{Buffer, Spg290, width};

const BITMAP: u32 = 1;
const REGISTER: u32 = 2;
const WALLPAPER: u32 = 4;
const VISIBLE: u32 = 8;
const MOVE: u32 = 16;
const H_SCALE: u32 = 32;
const V_SCALE: u32 = 64;
const RGB555: u32 = 128;
const BLEND: u32 = 256;
const RGB565: u32 = 4096;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Layers {
    pub(crate) ports: [u32; 53],
    pub(crate) descriptors: [[u32; 2]; 512],
    pub(crate) palette: [u32; 1024],
    pub(crate) movement: [u32; 512],
    pub(crate) scale: [u32; 512],
}

impl Default for Layers {
    fn default() -> Self {
        let mut ports = [0; 53];
        ports[1] = 2;
        Self {
            ports,
            descriptors: [[0; 2]; 512],
            palette: [0; 1024],
            movement: [0; 512],
            scale: [0; 512],
        }
    }
}

fn mask(offset: u32) -> Option<u32> {
    Some(match offset {
        4 => 3,
        8 | 0x24 | 0x40 | 0x5c | 0x3000..=0x37fc => 0x1ff,
        0x0c => 1,
        0x10 => 0x1_ffff,
        0x20 | 0x3c | 0x58 | 0x74 | 0x2000..=0x27fc => 0x3ff,
        0x28 | 0x44 | 0x60 => 0x7fff,
        0x2c => 0x11ff,
        0x48 | 0x64 => 0x11df,
        0x38 | 0x54 | 0x70 => 63,
        0x78 => 0x3fff,
        0x7c => 255,
        0x1000..=0x1ffc => 0xffff,
        0x4000..=0x4ffc if offset & 4 == 0 => 0x03ff_ffff,
        0x30 | 0x4c | 0x68 | 0xa0..=0xc0 | 0xd0 | 0x4000..=0x4ffc => u32::MAX,
        _ => return None,
    })
}

impl Layers {
    pub(crate) fn ports_valid(ports: &[u32; 53]) -> bool {
        ports.iter().enumerate().all(|(i, &val)| {
            let offset = u32::try_from(i).unwrap_or(u32::MAX).saturating_mul(4);
            let bits = mask(offset).unwrap_or(0);
            val & !bits == 0
        })
    }

    pub(super) fn read(&self, offset: u32) -> Option<u32> {
        mask(offset)?;
        let index = offset as usize / 4;
        Some(match offset {
            0x1000..=0x1ffc => self.palette[index & 1023],
            0x2000..=0x27fc => self.movement[index & 511],
            0x3000..=0x37fc => self.scale[index & 511],
            0x4000..=0x4ffc => self.descriptors[(index / 2) & 511][index & 1],
            _ => self.ports[index],
        })
    }

    pub(super) fn write(&mut self, offset: u32, data: u32) -> bool {
        let Some(bits) = mask(offset) else {
            return false;
        };
        let index = offset as usize / 4;
        let dest = match offset {
            0x1000..=0x1ffc => &mut self.palette[index & 1023],
            0x2000..=0x27fc => &mut self.movement[index & 511],
            0x3000..=0x37fc => &mut self.scale[index & 511],
            0x4000..=0x4ffc => &mut self.descriptors[(index / 2) & 511][index & 1],
            _ => &mut self.ports[index],
        };
        *dest = data & bits;
        true
    }

    fn enabled(&self) -> bool {
        self.ports[1] & 1 != 0
            || [0x2c_usize, 0x48, 0x64].into_iter().any(|offset| {
                let control = self.ports[offset / 4];
                control & VISIBLE != 0 && control & (REGISTER | BITMAP) != 0
            })
    }

    fn vertical(&self, line: u32, height: u32) -> Option<u32> {
        let n = line.checked_sub(self.ports[0x78 / 4])?;
        let step = i8::from_le_bytes([self.ports[0x7c / 4].to_le_bytes()[0]]);
        let ramp = n * n.saturating_sub(1) / 2;
        let distance = i64::from(n * self.ports[0x74 / 4] * 32) + i64::from(step) * i64::from(ramp);
        u32::try_from(distance.div_euclid(1024))
            .ok()
            .filter(|&y| y < height)
    }

    fn text(&self, plane: usize, slot: u32, screen: Screen) -> Option<Span> {
        let start = 0x20 / 4 + plane * 7;
        let regs = &self.ports[start..start + 7];
        let control = regs[3];
        let bitmap = control & BITMAP != 0;
        if control & VISIBLE == 0 || (!bitmap && control & REGISTER == 0) {
            return None;
        }
        let line = screen.line as usize;
        let row = if control & V_SCALE == 0 {
            screen.line
        } else {
            self.vertical(screen.line, screen.height)?
        };
        let scroll = regs[0]
            + if control & MOVE != 0 {
                self.movement[line]
            } else {
                0
            };
        let gain = if !bitmap && control & H_SCALE != 0 {
            self.scale[line]
        } else {
            128
        };
        let extent = screen.width * gain / 128;
        if extent == 0 {
            return None;
        }
        let size = if screen.width == 320 { 512 } else { 1024 };
        let base = 0xa0 / 4 + 3 * plane;
        let buffers = &self.ports[base..base + 3];
        let attr = Attribute(regs[2]);
        let format = if bitmap && control & RGB565 != 0 {
            Format::Rgb565
        } else if bitmap && control & RGB555 != 0 {
            Format::Rgb555
        } else {
            Format::Indexed(attr.bits())
        };
        let x = screen.width.saturating_sub(extent) / 2;
        Some(Span {
            x,
            end: x + extent.min(screen.width),
            skip: extent.saturating_sub(screen.width) / 2,
            gain,
            scroll,
            wrap: size - 1,
            y: (regs[1] + row) % (size / 2),
            attr,
            format,
            blend: (control & BLEND != 0).then_some(regs[6]),
            base: if bitmap {
                *buffers.get(slot as usize)?
            } else {
                buffers[0]
            },
            source: Source::Text {
                table: regs[4],
                bitmap,
                wallpaper: control & WALLPAPER != 0,
            },
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Screen {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) line: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Attribute(pub(crate) u32);

impl Attribute {
    fn width(self) -> u32 {
        8 << ((self.0 >> 4) & 3)
    }

    fn height(self) -> u32 {
        8 << ((self.0 >> 6) & 3)
    }

    fn bits(self) -> u32 {
        2 + 2 * (self.0 & 3)
    }

    fn depth(self) -> u32 {
        (self.0 >> 13) & 3
    }

    fn pixel(self, number: u32, x: u32, y: u32) -> u32 {
        let w = self.width();
        let h = self.height();
        let col = if self.0 & 4 == 0 {
            x % w
        } else {
            w - 1 - x % w
        };
        let row = if self.0 & 8 == 0 {
            y % h
        } else {
            h - 1 - y % h
        };
        (number * h + row) * w + col
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Source {
    Text {
        table: u32,
        bitmap: bool,
        wallpaper: bool,
    },
    Sprite(u32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Format {
    Indexed(u32),
    Rgb555,
    Rgb565,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Span {
    pub(crate) x: u32,
    pub(crate) end: u32,
    pub(crate) skip: u32,
    pub(crate) gain: u32,
    pub(crate) scroll: u32,
    pub(crate) wrap: u32,
    pub(crate) y: u32,
    pub(crate) attr: Attribute,
    pub(crate) format: Format,
    pub(crate) blend: Option<u32>,
    pub(crate) base: u32,
    pub(crate) source: Source,
}

impl Span {
    fn sprite(record: [u32; 2], screen: Screen, base: u32, centred: bool) -> Option<Self> {
        let [first, second] = record;
        let number = first & 0xffff;
        if number == 0 {
            return None;
        }
        let attr = Attribute(second);
        let mut left = first >> 16;
        let mut top = (second >> 16) & 1023;
        if centred {
            left = (left + (screen.width - attr.width()) / 2) & 1023;
            top = (1024 + (screen.height - attr.height()) / 2 - top) & 1023;
        }
        let y = (screen.line + 1024 - top) & 1023;
        let skip = if left >= screen.width { 1024 - left } else { 0 };
        if y >= attr.height() || skip >= attr.width() {
            return None;
        }
        let x = if skip == 0 { left } else { 0 };
        Some(Self {
            x,
            end: (x + attr.width() - skip).min(screen.width),
            skip,
            gain: 128,
            scroll: 0,
            wrap: 1023,
            y,
            attr,
            format: Format::Indexed(attr.bits()),
            blend: (second & 0x8000 != 0).then_some(second >> 26),
            base,
            source: Source::Sprite(number),
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Transfer {
    Table(u32),
    Pattern(u32),
    Store(u32, u32),
    Invalid,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Latches {
    pub(crate) table: Option<(u32, u32)>,
    pub(crate) pattern: [Option<(u32, u32)>; 2],
}

impl Latches {
    fn number(&self, address: u32) -> Result<u32, Transfer> {
        let aligned = address & !3;
        self.table
            .filter(|&(a, _)| a == aligned)
            .map(|(_, value)| value)
            .ok_or(Transfer::Table(aligned))
    }

    fn word(&self, address: u32) -> Result<u32, Transfer> {
        let aligned = address & !3;
        self.pattern
            .iter()
            .flatten()
            .find(|&&(a, _)| a == aligned)
            .map(|&(_, value)| value)
            .ok_or(Transfer::Pattern(aligned))
    }

    fn index(&self, base: u32, pixel: u32, bits: u32) -> Result<u32, Transfer> {
        let bit = pixel * bits.max(4);
        let address = base.checked_add(bit / 8).ok_or(Transfer::Invalid)?;
        let first = self.word(address)?.to_le_bytes()[address as usize & 3];
        let mut pair = u32::from(first) << 8;
        if bit % 8 + bits > 8 {
            let next = address.checked_add(1).ok_or(Transfer::Invalid)?;
            pair |= u32::from(self.word(next)?.to_le_bytes()[next as usize & 3]);
        }
        Ok((pair >> (16 - bit % 8 - bits.max(4))) & ((1 << bits) - 1))
    }
}

fn physical(base: u32) -> u32 {
    if (0x8000_0000..0xc000_0000).contains(&base) {
        base & 0x1fff_ffff
    } else {
        base
    }
}

impl Span {
    fn location(&self, latches: &Latches) -> Result<(u32, u32), Transfer> {
        let col = (self.scroll + self.skip * 128 / self.gain) & self.wrap;
        let base = physical(self.base);
        let (table, bitmap, wallpaper) = match self.source {
            Source::Sprite(id) => return Ok((base, self.attr.pixel(id, col, self.y))),
            Source::Text {
                table,
                bitmap,
                wallpaper,
            } => (physical(table), bitmap, wallpaper),
        };
        if bitmap {
            let offset = if wallpaper { 0 } else { self.y * 4 };
            let entry = table.checked_add(offset).ok_or(Transfer::Invalid)?;
            if entry & 3 != 0 {
                return Err(Transfer::Invalid);
            }
            let address = latches
                .number(entry)?
                .checked_mul(2)
                .and_then(|bytes| base.checked_add(bytes))
                .ok_or(Transfer::Invalid)?;
            return Ok((address, col));
        }
        let cell = if wallpaper {
            0
        } else {
            (self.y / self.attr.height() * (self.wrap + 1) + col) / self.attr.width()
        };
        let entry = table.checked_add(cell * 2).ok_or(Transfer::Invalid)?;
        if entry & 1 != 0 {
            return Err(Transfer::Invalid);
        }
        let number = (latches.number(entry)? >> ((entry & 2) * 8)) & 0xffff;
        Ok((base, self.attr.pixel(number, col, self.y)))
    }

    fn sample(
        &self,
        latches: &Latches,
        palette: &[u32; 1024],
        key: u32,
    ) -> Result<Option<u32>, Transfer> {
        let (base, pixel) = self.location(latches)?;
        let rgb = match self.format {
            Format::Indexed(bits) => {
                let pen = latches.index(base, pixel, bits)?;
                let bank = (self.attr.0 >> 8) & 31;
                let entry = ((bank << bits.max(4)) + pen) & 511;
                let page = if matches!(self.source, Source::Sprite(_)) {
                    512
                } else {
                    0
                };
                palette[page + entry as usize]
            }
            Format::Rgb555 | Format::Rgb565 => {
                let address = base.checked_add(pixel * 2).ok_or(Transfer::Invalid)?;
                if address & 1 != 0 {
                    return Err(Transfer::Invalid);
                }
                let sample = (latches.word(address)? >> ((address & 2) * 8)) & 0xffff;
                if self.format == Format::Rgb565 {
                    return Ok((key != 0x1_0000 + sample).then_some(sample));
                }
                sample
            }
        };
        let expanded = ((rgb & 0x7fe0) << 1) | ((rgb & 0x200) >> 4) | (rgb & 31);
        Ok((rgb & 0x8000 == 0).then_some(expanded))
    }
}

fn mix(front: u32, back: u32, level: u32, subtract: bool) -> u32 {
    let channel = |shift: u32, mask: u32| {
        let a = ((front >> shift) & mask) * level;
        let b = ((back >> shift) & mask) * (63 - level);
        let sum = if subtract { a.saturating_sub(b) } else { a + b };
        (sum / 63) << shift
    };
    channel(11, 31) | channel(5, 63) | channel(0, 31)
}

/// A source is visited once, even if its control changes while fetching.
/// Slot 0..2 selects a text plane, 3..514 selects a sprite.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Order {
    pub(crate) planes: [Option<Span>; 3],
    pub(crate) sprites: [[u32; 2]; 512],
    pub(crate) sprite_base: u32,
    pub(crate) centred: bool,
    pub(crate) slots: usize,
    pub(crate) cursor: usize,
    pub(crate) key: u32,
    pub(crate) subtract: bool,
}

impl Order {
    fn latch(layers: &Layers, screen: Screen, selectors: [u32; 3]) -> Self {
        let ports = &layers.ports;
        let count = if ports[1] & 1 == 0 {
            0
        } else {
            ports[2] as usize + 1
        };
        Self {
            planes: core::array::from_fn(|i| layers.text(i, selectors[i], screen)),
            sprites: layers.descriptors,
            sprite_base: ports[0xd0 / 4],
            centred: ports[1] & 2 == 0,
            slots: 3 + count,
            cursor: 0,
            key: ports[4],
            subtract: ports[3] != 0,
        }
    }

    fn next(&mut self, screen: Screen) -> Option<Span> {
        while self.cursor < self.slots * 4 {
            let slot = self.cursor % self.slots;
            let depth = self.cursor / self.slots;
            self.cursor += 1;
            if slot < 3 {
                if let Some(span) = self.planes[slot].filter(|s| s.attr.depth() as usize == depth) {
                    return Some(span);
                }
            } else {
                let record = self.sprites[slot - 3];
                if Attribute(record[1]).depth() as usize == depth {
                    if let Some(span) = Span::sprite(record, screen, self.sprite_base, self.centred)
                    {
                        return Some(span);
                    }
                }
            }
        }
        None
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Frame {
    pub(crate) target: Buffer,
    pub(crate) screen: Screen,
    pub(crate) order: Order,
    pub(crate) span: Option<Span>,
    pub(crate) latches: Latches,
    pub(crate) line: [u32; 640],
    pub(crate) output: u32,
    pub(crate) pending: Transfer,
}

impl Frame {
    fn start(target: Buffer, mode: u32, layers: &Layers, selectors: [u32; 3]) -> Self {
        let screen = Screen {
            width: width(mode),
            height: if mode & 3 == 1 { 480 } else { 240 },
            line: 0,
        };
        let mut frame = Self {
            target,
            screen,
            order: Order::latch(layers, screen, selectors),
            span: None,
            latches: Latches::default(),
            line: [0; 640],
            output: 0,
            pending: Transfer::Invalid,
        };
        frame.pending = frame.compose(layers);
        frame
    }

    /// Stop at the next missing word. No pixel or cursor changes until
    /// all the bytes of its sample have arrived.
    fn compose(&mut self, layers: &Layers) -> Transfer {
        loop {
            let Some(span) = &mut self.span else {
                self.span = self.order.next(self.screen);
                if self.span.is_none() {
                    return self.store();
                }
                self.latches = Latches::default();
                continue;
            };
            while span.x < span.end {
                let colour = match span.sample(&self.latches, &layers.palette, self.order.key) {
                    Ok(value) => value,
                    Err(transfer) => return transfer,
                };
                if let Some(front) = colour {
                    let back = &mut self.line[span.x as usize];
                    *back = span
                        .blend
                        .map_or(front, |level| mix(front, *back, level, self.order.subtract));
                }
                span.x += 1;
                span.skip += 1;
            }
            self.span = None;
        }
    }

    fn store(&self) -> Transfer {
        let index = self.output as usize;
        let (Some(&lo), Some(&hi)) = (self.line.get(index), self.line.get(index + 1)) else {
            return Transfer::Invalid;
        };
        let pair = lo | (hi << 16);
        let offset = (self.screen.line * self.screen.width + self.output) * 2;
        physical(self.target.base)
            .checked_add(offset)
            .filter(|address| address.trailing_zeros() >= 2)
            .map_or(Transfer::Invalid, |address| Transfer::Store(address, pair))
    }

    /// Only a successfully retired final pair completes the frame.
    fn accept(&mut self, value: u32, layers: &Layers, selectors: [u32; 3]) -> bool {
        match self.pending {
            Transfer::Table(address) => self.latches.table = Some((address, value)),
            Transfer::Pattern(address) => {
                self.latches.pattern = [Some((address, value)), self.latches.pattern[0]];
            }
            Transfer::Store(..) => {
                self.output += 2;
                if self.output < self.screen.width {
                    self.pending = self.store();
                    return false;
                }
                self.screen.line += 1;
                if self.screen.line == self.screen.height {
                    return true;
                }
                self.output = 0;
                self.line.fill(0);
                self.order = Order::latch(layers, self.screen, selectors);
            }
            Transfer::Invalid => return false,
        }
        self.pending = self.compose(layers);
        false
    }
}

/// One physical aligned SDRAM transfer. A present data word means store.
/// Keep the entire value with the grant so a cancelled beat cannot retire
/// against a later frame that happens to use the same address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PpuRequest {
    pub address: u32,
    pub data: Option<u32>,
    pub(crate) sequence: u64,
}

impl super::Video {
    pub(super) fn cancel(&mut self) {
        if self.ppu.frame.take().is_some() {
            self.sequence = self.sequence.wrapping_add(1);
        }
    }

    fn pending_transfer(&self) -> Option<PpuRequest> {
        let (address, data) = match self.ppu.frame.as_ref()?.pending {
            Transfer::Table(address) | Transfer::Pattern(address) => (address, None),
            Transfer::Store(address, value) => (address, Some(value)),
            Transfer::Invalid => return None,
        };
        Some(PpuRequest {
            address,
            data,
            sequence: self.sequence,
        })
    }
}

impl Spg290 {
    pub(super) fn start_picture(&mut self) {
        let Some(target) = self.ppu_target() else {
            return;
        };
        let ppu = &mut self.video.ppu;
        if ppu.frame.is_none() && ppu.layers.enabled() {
            let frame = Frame::start(target, ppu.mode, &ppu.layers, self.video.buffers.text);
            if frame.pending != Transfer::Invalid {
                ppu.frame = Some(frame);
            }
        }
    }

    /// A gated clock hides a request but preserves its grant and latches.
    #[must_use]
    pub fn ppu_request(&self) -> Option<PpuRequest> {
        if self.clocks[0x20 / 4] == 3 && self.memory_enabled() {
            self.video.pending_transfer()
        } else {
            None
        }
    }

    /// Validate a held transfer before touching RAM, including across reset.
    #[must_use]
    pub fn ppu_owns(&self, request: PpuRequest) -> bool {
        self.video.pending_transfer() == Some(request)
    }

    /// Return the read value, zero for a committed write, or None for a
    /// bus fault. Stale replies never advance the renderer.
    pub fn ppu_reply(&mut self, request: PpuRequest, value: Option<u32>) {
        if self.ppu_request() != Some(request) {
            return;
        }
        let Some(word) = value else {
            self.video.cancel();
            return;
        };
        let ppu = &mut self.video.ppu;
        let Some(frame) = &mut ppu.frame else {
            return;
        };
        self.video.sequence = self.video.sequence.wrapping_add(1);
        if frame.accept(word, &ppu.layers, self.video.buffers.text) {
            let target = frame.target;
            ppu.frame = None;
            self.complete_ppu_frame(target);
        } else if frame.pending == Transfer::Invalid {
            ppu.frame = None;
        }
    }
}
