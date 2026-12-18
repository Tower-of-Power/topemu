// SPDX-License-Identifier: MPL-2.0
//! Neo Geo Pocket hardware viewers (M-NGP F-NGP-DBG3): the K1GE/K2GE graphics chip, the
//! TMP95C061 peripherals, the T6W28 sound chip with its DACs, the cartridge flash and the
//! calendar, and the BIOS system-call table the call log decodes with.
//!
//! A view copies state at one cut and reads nothing through a bus, so it never changes what
//! the machine does. Registers keep the encoding the program wrote, and the methods here
//! decode them into names and fields. The register maps they follow are the `//!` headers of
//! `top-k2ge` (graphics), `top-core::ngp::mcu` (peripherals), `top-psg::t6w28` and
//! `top-audio::ngp` (sound), `top-cart::ngp` (flash) and `top-core::ngp` (system calls, quirk
//! 8). Mute and solo are a host-side mixing choice, [`NgpMixControl`], never a core input.

use alloc::vec::Vec;

/// Visible LCD width in pixels.
pub const NGP_WIDTH: usize = 160;
/// Visible LCD height in pixels.
pub const NGP_HEIGHT: usize = 152;
/// Bytes of the graphics aperture at `$8000`.
pub const NGP_APERTURE_LEN: usize = 0x4000;

// Aperture offsets, relative to `$8000`.
const WINDOW_ORIGIN: usize = 0x002;
const WINDOW_SIZE: usize = 0x004;
const OUTSIDE: usize = 0x012;
const SPRITE_OFFSET: usize = 0x020;
const PRIORITY: usize = 0x030;
const SCROLL: usize = 0x032;
const LUT: usize = 0x100;
const BACKGROUND: usize = 0x118;
const PALETTE: usize = 0x200;
const LED: usize = 0x400;
const LED_CYCLE: usize = 0x402;
const MODE: usize = 0x7e2;
const SPRITES: usize = 0x800;
const SELECTORS: usize = 0xc00;
const MAPS: usize = 0x1000;
const PATTERNS: usize = 0x2000;

/// Tiles in pattern RAM, shared by both planes and the sprites.
pub const NGP_TILES: usize = 512;
/// Sprite records.
pub const NGP_SPRITES: usize = 64;
/// Tile map entries of one plane (32 by 32).
pub const NGP_MAP_ENTRIES: usize = 1024;

/// Which graphics chip the console carries.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgpChip {
    /// Monochrome Neo Geo Pocket.
    K1ge,
    /// Neo Geo Pocket Color.
    K2ge,
}

/// The raster state at a cut: the counters, the interrupt enables, and the values the line in
/// progress sampled at its start (those can differ from the registers until the next line).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpRaster {
    /// The raster line counter.
    pub line: u8,
    /// The inclusive terminal line (`REF`, `$8006`).
    pub terminal: u8,
    /// `$8000`: bit 7 enables VINT, bit 6 enables HINT.
    pub control: u8,
    /// `$8008`: bits 9:2 of the horizontal counter.
    pub h_counter: u8,
    /// `$8010`: bit 7 character over, bit 6 vertical blank.
    pub status: u8,
    /// The horizontal-blank pin is asserted.
    pub hblank_pin: bool,
    /// The line is in its drawing phase.
    pub drawing: bool,
    /// Pixel columns of the line buffer produced so far.
    pub rendered: u8,
    /// What the line in progress is using.
    pub latched: NgpLatched,
}

impl NgpRaster {
    /// VINT is enabled (`$8000` bit 7).
    #[must_use]
    pub const fn vint_enabled(&self) -> bool {
        self.control & 0x80 != 0
    }

    /// HINT is enabled (`$8000` bit 6).
    #[must_use]
    pub const fn hint_enabled(&self) -> bool {
        self.control & 0x40 != 0
    }

    /// The line is in vertical blank (lines 152 and up).
    #[must_use]
    pub const fn vblank(&self) -> bool {
        self.line >= 152
    }

    /// The line is one of the 152 visible lines.
    #[must_use]
    pub const fn visible(&self) -> bool {
        self.line < 152
    }
}

/// The registers the line in progress sampled when it started.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpLatched {
    pub window_origin: [u8; 2],
    pub window_size: [u8; 2],
    /// Plane 1 X, Y then plane 2 X, Y.
    pub scroll: [u8; 4],
    pub sprite_offset: [u8; 2],
    /// `$8030` bit 7: plane 2 is in front.
    pub plane2_front: bool,
    /// `$8118`.
    pub background: u8,
    /// `$8012`.
    pub outside: u8,
}

/// A rectangle on the LCD, right and bottom exclusive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpRect {
    pub left: u8,
    pub top: u8,
    pub right: u8,
    pub bottom: u8,
}

/// The window register pair. The window clips the planes and sprites to a rectangle and fills
/// the rest with the outside colour.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpWindow {
    pub origin: [u8; 2],
    pub size: [u8; 2],
}

impl NgpWindow {
    /// The visible rectangle, clipped to the LCD, or `None` when nothing is inside (a zero
    /// size, or an origin at or beyond the panel edge).
    #[must_use]
    pub fn rect(&self) -> Option<NgpRect> {
        let span = |origin: u8, size: u8, limit: usize| {
            let end = (usize::from(origin) + usize::from(size)).min(limit);
            let end = u8::try_from(end).ok()?;
            (origin < end).then_some((origin, end))
        };
        let (left, right) = span(self.origin[0], self.size[0], NGP_WIDTH)?;
        let (top, bottom) = span(self.origin[1], self.size[1], NGP_HEIGHT)?;
        Some(NgpRect {
            left,
            top,
            right,
            bottom,
        })
    }
}

/// The outside-window fill and the negative display bit (`$8012`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpOutside {
    /// Shade on K1GE, window-palette index on K2GE (bits 2:0).
    pub index: u8,
    /// NEG, bit 7: the final output is complemented.
    pub negative: bool,
}

/// The background colour control (`$8118`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpBackground {
    /// Bits 7:6 as written.
    pub control: u8,
    /// Bits 2:0: shade on K1GE, background-palette index on K2GE.
    pub index: u8,
    /// The background colour shows beneath transparent layers: control `10` as documented,
    /// and `00` as the reference model treats it.
    pub enabled: bool,
}

/// One entry of a plane's 32 by 32 tile map.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct NgpMapEntry {
    /// Tile number, 0..=511.
    pub tile: u16,
    /// Native colour palette 0..=15 (K2GE only, zero on K1GE).
    pub palette: u8,
    /// Which of the layer's two shade LUTs applies (bit 13).
    pub shade_select: bool,
    pub v_flip: bool,
    pub h_flip: bool,
}

/// A scrolling plane.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NgpPlane {
    /// The scroll registers X, Y. A pixel `(x, y)` shows map cell `((x + X) / 8, (y + Y) / 8)`
    /// modulo 32.
    pub scroll: [u8; 2],
    /// 1024 entries in row-major order.
    pub map: Vec<NgpMapEntry>,
}

/// One sprite record with its chain resolved.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct NgpSprite {
    pub index: u8,
    pub tile: u16,
    /// The Y coordinate is relative to the previous sprite's resolved Y.
    pub v_chain: bool,
    /// The X coordinate is relative to the previous sprite's resolved X.
    pub h_chain: bool,
    /// 0 hides the sprite, 1..=3 place it behind, between or in front of the planes.
    pub depth: u8,
    pub shade_select: bool,
    pub v_flip: bool,
    pub h_flip: bool,
    /// The X and Y bytes of the record.
    pub raw: [u8; 2],
    /// The position after resolving the chain and adding the global offset, modulo 256.
    pub position: [u8; 2],
    /// Native palette selector, 0..=15 (K2GE only, zero on K1GE).
    pub palette: u8,
}

impl NgpSprite {
    /// The sprite is shown at all: a nonzero depth.
    #[must_use]
    pub const fn shown(&self) -> bool {
        self.depth != 0
    }

    /// Some of its 8 by 8 pixels fall on the LCD. Coordinates wrap modulo 256, so a sprite
    /// at 252 exposes its last four columns on the left edge.
    #[must_use]
    pub fn on_screen(&self) -> bool {
        let axis = |position: u8, limit: usize| {
            usize::from(position) < limit || usize::from(position) + 8 > 256
        };
        self.shown() && axis(self.position[0], NGP_WIDTH) && axis(self.position[1], NGP_HEIGHT)
    }
}

/// The three layers that carry a shade LUT and a palette bank.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgpLayer {
    Sprite,
    Plane1,
    Plane2,
}

impl NgpLayer {
    /// The layers in register order.
    pub const ALL: [Self; 3] = [Self::Sprite, Self::Plane1, Self::Plane2];

    const fn index(self) -> usize {
        match self {
            Self::Sprite => 0,
            Self::Plane1 => 1,
            Self::Plane2 => 2,
        }
    }
}

/// The shade LUTs: for each layer and each of its two selects, the shades of pixel codes 1..=3
/// (three bits each). Pixel code 0 is transparent and has no entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpShades {
    pub luts: [[[u8; 3]; 2]; 3],
}

impl NgpShades {
    /// The shade LUT entry of `layer` for `select` (0 or 1) and pixel code 1..=3.
    #[must_use]
    pub fn shade(&self, layer: NgpLayer, select: bool, pixel: u8) -> Option<u8> {
        let slot = usize::from(pixel.checked_sub(1)?);
        self.luts[layer.index()][usize::from(select)]
            .get(slot)
            .copied()
    }
}

/// The K2GE RGB palette RAM, as 12-bit words (R in 3:0, G in 7:4, B in 11:8). All zero on K1GE.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NgpPalettes {
    /// Native mode: per layer, 16 palettes of four words (pixel codes 0..=3).
    pub native: [[[u16; 4]; 16]; 3],
    /// Compatibility mode: per layer, two banks of eight words, indexed by shade.
    pub compatible: [[[u16; 8]; 2]; 3],
    /// Background colours by index.
    pub background: [u16; 8],
    /// Outside-window colours by index.
    pub window: [u16; 8],
}

/// The LED control registers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpLed {
    /// `$8400`.
    pub control: u8,
    /// `$8402`: the flash cycle in units of about 10.6 ms.
    pub cycle: u8,
}

/// Everything the graphics viewer shows.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NgpVideoView {
    pub chip: NgpChip,
    /// K2GE only: `$87E2` bit 7 selects the K1GE-compatible palettes.
    pub compatibility: bool,
    pub raster: NgpRaster,
    pub window: NgpWindow,
    pub outside: NgpOutside,
    pub background: NgpBackground,
    /// Global sprite offset X, Y (`$8020`).
    pub sprite_offset: [u8; 2],
    /// `$8030` bit 7: plane 2 is in front of plane 1.
    pub plane2_front: bool,
    pub planes: [NgpPlane; 2],
    /// The 64 sprite records in order.
    pub sprites: Vec<NgpSprite>,
    pub shades: NgpShades,
    pub palettes: NgpPalettes,
    pub led: NgpLed,
    /// Pattern RAM as stored: 512 tiles of 16 bytes. See [`NgpVideoView::tile`].
    pub patterns: Vec<u8>,
}

/// An 8 by 8 tile as two-bit pixel codes in row-major order (0 is transparent).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpTile(pub [u8; 64]);

fn byte(aperture: &[u8], at: usize) -> u8 {
    aperture.get(at).copied().unwrap_or(0)
}

fn word(aperture: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([byte(aperture, at), byte(aperture, at + 1)])
}

impl NgpVideoView {
    /// Decode the aperture at a cut. `None` when the aperture is not the full 16 KiB.
    #[must_use]
    pub fn decode(chip: NgpChip, aperture: &[u8], raster: NgpRaster) -> Option<Self> {
        if aperture.len() != NGP_APERTURE_LEN {
            return None;
        }
        let color = chip == NgpChip::K2ge;
        let outside = byte(aperture, OUTSIDE);
        let background = byte(aperture, BACKGROUND);
        Some(Self {
            chip,
            compatibility: color && byte(aperture, MODE) & 0x80 != 0,
            raster,
            window: NgpWindow {
                origin: [
                    byte(aperture, WINDOW_ORIGIN),
                    byte(aperture, WINDOW_ORIGIN + 1),
                ],
                size: [byte(aperture, WINDOW_SIZE), byte(aperture, WINDOW_SIZE + 1)],
            },
            outside: NgpOutside {
                index: outside & 7,
                negative: outside & 0x80 != 0,
            },
            background: NgpBackground {
                control: background >> 6,
                index: background & 7,
                enabled: matches!(background >> 6, 0 | 2),
            },
            sprite_offset: [
                byte(aperture, SPRITE_OFFSET),
                byte(aperture, SPRITE_OFFSET + 1),
            ],
            plane2_front: byte(aperture, PRIORITY) & 0x80 != 0,
            planes: [0, 1].map(|plane| Self::plane(aperture, color, plane)),
            sprites: Self::sprites(aperture, color),
            shades: Self::shades(aperture),
            palettes: Self::palettes(aperture, color),
            led: NgpLed {
                control: byte(aperture, LED),
                cycle: byte(aperture, LED_CYCLE),
            },
            patterns: aperture[PATTERNS..PATTERNS + 16 * NGP_TILES].to_vec(),
        })
    }

    fn plane(aperture: &[u8], color: bool, plane: usize) -> NgpPlane {
        let map = (0..NGP_MAP_ENTRIES)
            .map(|cell| {
                let entry = word(aperture, MAPS + 0x800 * plane + 2 * cell);
                NgpMapEntry {
                    tile: entry & 0x1ff,
                    palette: if color {
                        u8::try_from((entry >> 9) & 15).unwrap_or(0)
                    } else {
                        0
                    },
                    shade_select: entry & 0x2000 != 0,
                    v_flip: entry & 0x4000 != 0,
                    h_flip: entry & 0x8000 != 0,
                }
            })
            .collect();
        NgpPlane {
            scroll: [
                byte(aperture, SCROLL + 2 * plane),
                byte(aperture, SCROLL + 2 * plane + 1),
            ],
            map,
        }
    }

    /// Resolve the 64 records in ascending order: a chain bit makes that coordinate relative
    /// to the previous sprite's chained coordinate (hidden sprites included, starting from
    /// zero), and the global offset is added once. Everything wraps modulo 256.
    fn sprites(aperture: &[u8], color: bool) -> Vec<NgpSprite> {
        let offset = [
            byte(aperture, SPRITE_OFFSET),
            byte(aperture, SPRITE_OFFSET + 1),
        ];
        let mut chain = [0_u8; 2];
        (0..NGP_SPRITES)
            .map(|i| {
                let at = SPRITES + 4 * i;
                let attr = word(aperture, at);
                let raw = [byte(aperture, at + 2), byte(aperture, at + 3)];
                let (h_chain, v_chain) = (attr & 0x400 != 0, attr & 0x200 != 0);
                chain[0] = if h_chain {
                    chain[0].wrapping_add(raw[0])
                } else {
                    raw[0]
                };
                chain[1] = if v_chain {
                    chain[1].wrapping_add(raw[1])
                } else {
                    raw[1]
                };
                NgpSprite {
                    index: u8::try_from(i).unwrap_or(0),
                    tile: attr & 0x1ff,
                    v_chain,
                    h_chain,
                    depth: u8::try_from((attr >> 11) & 3).unwrap_or(0),
                    shade_select: attr & 0x2000 != 0,
                    v_flip: attr & 0x4000 != 0,
                    h_flip: attr & 0x8000 != 0,
                    raw,
                    position: [
                        chain[0].wrapping_add(offset[0]),
                        chain[1].wrapping_add(offset[1]),
                    ],
                    palette: if color {
                        byte(aperture, SELECTORS + i) & 15
                    } else {
                        0
                    },
                }
            })
            .collect()
    }

    fn shades(aperture: &[u8]) -> NgpShades {
        let mut luts = [[[0; 3]; 2]; 3];
        for (layer, lut) in luts.iter_mut().enumerate() {
            for (select, entries) in lut.iter_mut().enumerate() {
                for (slot, shade) in entries.iter_mut().enumerate() {
                    // Pixel code 1..=3 sits at `base + 4 * select + code`.
                    *shade = byte(aperture, LUT + 8 * layer + 4 * select + slot + 1) & 7;
                }
            }
        }
        NgpShades { luts }
    }

    fn palettes(aperture: &[u8], color: bool) -> NgpPalettes {
        let mut palettes = NgpPalettes {
            native: [[[0; 4]; 16]; 3],
            compatible: [[[0; 8]; 2]; 3],
            background: [0; 8],
            window: [0; 8],
        };
        if !color {
            return palettes;
        }
        let entry_at = |at: usize| word(aperture, PALETTE + at) & 0x0fff;
        for layer in 0..3 {
            for (number, bank) in palettes.native[layer].iter_mut().enumerate() {
                for (code, entry) in bank.iter_mut().enumerate() {
                    *entry = entry_at(0x80 * layer + 2 * (4 * number + code));
                }
            }
            for (select, bank) in palettes.compatible[layer].iter_mut().enumerate() {
                for (shade, entry) in bank.iter_mut().enumerate() {
                    *entry = entry_at(0x180 + 0x20 * layer + 2 * (8 * select + shade));
                }
            }
        }
        for index in 0..8 {
            palettes.background[index] = entry_at(0x1e0 + 2 * index);
            palettes.window[index] = entry_at(0x1f0 + 2 * index);
        }
        palettes
    }

    /// Tile `number` (0..=511) from the captured pattern RAM. Each row is a little-endian word
    /// with the leftmost pixel in bits 15:14.
    #[must_use]
    pub fn tile(&self, number: usize) -> Option<NgpTile> {
        let rows = self.patterns.get(16 * number..16 * number + 16)?;
        let mut pixels = [0_u8; 64];
        for (y, row) in rows.chunks_exact(2).enumerate() {
            let bits = u16::from_le_bytes([row[0], row[1]]);
            for x in 0..8 {
                pixels[8 * y + x] = u8::try_from((bits >> (14 - 2 * x)) & 3).unwrap_or(0);
            }
        }
        Some(NgpTile(pixels))
    }
}

/// A K2GE colour word as 8-bit RGB: each four-bit channel times 17.
#[must_use]
pub fn ngp_rgb(word: u16) -> [u8; 3] {
    let channel = |shift: u16| u8::try_from((word >> shift) & 15).unwrap_or(0) * 17;
    [channel(0), channel(4), channel(8)]
}

/// A K1GE shade (0 white to 7 black) as a grey level.
#[must_use]
pub fn ngp_grey(shade: u8) -> u8 {
    let level = u16::from(7 - (shade & 7));
    u8::try_from((level * 255 + 3) / 7).unwrap_or(u8::MAX)
}

// ---- the TMP95C061 ----

/// An interrupt source's static facts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpIrqInfo {
    pub name: &'static str,
    /// The handler slot's offset from `$FFFF00`. Divided by four it is the micro-DMA selector.
    pub vector: u8,
    /// A micro-DMA channel can be started by this source.
    pub dma: bool,
}

const fn irq(name: &'static str, vector: u8, dma: bool) -> NgpIrqInfo {
    NgpIrqInfo { name, vector, dma }
}

/// The 24 sources in the controller's own order: the 22 programmable ones, then NMI and the
/// watchdog, whose level is fixed at 7.
pub const NGP_IRQ_SOURCES: [NgpIrqInfo; 24] = [
    irq("INT0", 0x28, true),
    irq("INTAD", 0x70, true),
    irq("INT4", 0x2c, true),
    irq("INT5", 0x30, true),
    irq("INT6", 0x34, true),
    irq("INT7", 0x38, true),
    irq("INTT0", 0x40, true),
    irq("INTT1", 0x44, true),
    irq("INTT2", 0x48, true),
    irq("INTT3", 0x4c, true),
    irq("INTTR4", 0x50, true),
    irq("INTTR5", 0x54, true),
    irq("INTTR6", 0x58, true),
    irq("INTTR7", 0x5c, true),
    irq("INTRX0", 0x60, true),
    irq("INTTX0", 0x64, true),
    irq("INTRX1", 0x68, true),
    irq("INTTX1", 0x6c, true),
    irq("INTTC0", 0x74, false),
    irq("INTTC1", 0x78, false),
    irq("INTTC2", 0x7c, false),
    irq("INTTC3", 0x80, false),
    irq("NMI", 0x20, false),
    irq("INTWD", 0x24, false),
];

/// One source of the interrupt controller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpIrqRow {
    pub index: u8,
    pub info: NgpIrqInfo,
    /// The request latch is set.
    pub pending: bool,
    /// The programmed level, 0..=7. Levels 0 and 7 mask an ordinary source.
    pub level: u8,
    /// The input pin level, where the source has one.
    pub pin: bool,
    /// The lowest micro-DMA channel whose start selector names this source.
    pub dma_channel: Option<u8>,
}

/// Which source the controller offers next, and how.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpIrqNext {
    pub index: u8,
    /// Served by a micro-DMA transfer instead of an exception.
    pub via_dma: bool,
}

/// The interrupt controller as copied from the machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpIrq {
    /// One bit per source, in [`NGP_IRQ_SOURCES`] order.
    pub pending: u32,
    pub levels: [u8; 24],
    /// `IIMC` (`$7B`).
    pub iimc: u8,
    /// `DMA0V..DMA3V`: a nonzero selector arms the channel.
    pub dma_vectors: [u8; 4],
    pub pins: u32,
}

impl NgpIrq {
    /// INT0 is enabled (`IIMC` bit 2). Its request only wakes or vectors when enabled.
    #[must_use]
    pub const fn int0_enabled(&self) -> bool {
        self.iimc & 4 != 0
    }

    /// INT0 is level sensitive, high (`IIMC` bit 1) instead of rising edge.
    #[must_use]
    pub const fn int0_level(&self) -> bool {
        self.iimc & 2 != 0
    }

    /// NMI accepts both edges (`IIMC` bit 0) instead of the falling one.
    #[must_use]
    pub const fn nmi_both_edges(&self) -> bool {
        self.iimc & 1 != 0
    }

    fn pending_at(&self, index: usize) -> bool {
        self.pending >> index & 1 != 0
    }

    /// The channel armed on source `index`, lowest first. Only the 18 sources that can start a
    /// transfer count, and a zero selector disarms its channel.
    fn channel_of(&self, index: usize) -> Option<u8> {
        let info = NGP_IRQ_SOURCES.get(index)?;
        if !info.dma {
            return None;
        }
        (0..4_u8).find(|&channel| {
            let selector = self.dma_vectors[usize::from(channel)];
            selector != 0 && selector == info.vector / 4
        })
    }

    /// All sources with their state.
    #[must_use]
    pub fn rows(&self) -> Vec<NgpIrqRow> {
        NGP_IRQ_SOURCES
            .iter()
            .enumerate()
            .map(|(i, &info)| NgpIrqRow {
                index: u8::try_from(i).unwrap_or(0),
                info,
                pending: self.pending_at(i),
                level: self.levels[i],
                pin: self.pins >> i & 1 != 0,
                dma_channel: self.channel_of(i),
            })
            .collect()
    }

    /// What the controller would offer at the next instruction boundary, ignoring the CPU's own
    /// interrupt mask: NMI, then the watchdog, then a pending source a micro-DMA channel is
    /// armed on (lowest channel first), then the highest programmed level from 1 to 6 with the
    /// lowest vector breaking a tie. INT0 only counts while enabled.
    #[must_use]
    pub fn next(&self) -> Option<NgpIrqNext> {
        let eligible = |i: usize| self.pending_at(i) && (i != 0 || self.int0_enabled());
        for index in [22_u8, 23] {
            if self.pending_at(usize::from(index)) {
                return Some(NgpIrqNext {
                    index,
                    via_dma: false,
                });
            }
        }
        for selector in self.dma_vectors.iter().filter(|&&s| s != 0) {
            let hit = NGP_IRQ_SOURCES
                .iter()
                .position(|info| info.dma && info.vector / 4 == *selector);
            if let Some(i) = hit.filter(|&i| eligible(i)) {
                return Some(NgpIrqNext {
                    index: u8::try_from(i).unwrap_or(0),
                    via_dma: true,
                });
            }
        }
        (0..22)
            .filter(|&i| eligible(i) && (1..=6).contains(&self.levels[i]))
            .max_by_key(|&i| (self.levels[i], u8::MAX - NGP_IRQ_SOURCES[i].vector))
            .map(|i| NgpIrqNext {
                index: u8::try_from(i).unwrap_or(0),
                via_dma: false,
            })
    }
}

/// How a timer pair runs, from the top two bits of its mode register.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgpTimerMode {
    /// Two independent 8-bit timers.
    EightBit,
    /// One 16-bit timer: the lower timer's overflow clocks the upper.
    SixteenBit,
    /// Programmable pulse generation.
    Ppg,
    /// Pulse-width modulation.
    Pwm,
}

/// An 8-bit timer pair: T0/T1 or T2/T3.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpTimerPair {
    /// `T01MOD` or `T23MOD`.
    pub mode: u8,
    pub count: [u8; 2],
    pub compare: [u8; 2],
    pub buffer: u8,
    pub suspended: bool,
    /// The flip-flop output (TO1 or TO3).
    pub output: bool,
}

impl NgpTimerPair {
    #[must_use]
    pub const fn operating_mode(&self) -> NgpTimerMode {
        match self.mode >> 6 {
            0 => NgpTimerMode::EightBit,
            1 => NgpTimerMode::SixteenBit,
            2 => NgpTimerMode::Ppg,
            _ => NgpTimerMode::Pwm,
        }
    }

    /// The PWM period in counts, when the pair is a PWM timer with a valid period field.
    #[must_use]
    pub const fn pwm_period(&self) -> Option<u8> {
        match (self.operating_mode(), (self.mode >> 4) & 3) {
            (NgpTimerMode::Pwm, 1) => Some(63),
            (NgpTimerMode::Pwm, 2) => Some(127),
            (NgpTimerMode::Pwm, 3) => Some(255),
            _ => None,
        }
    }

    /// The clock the lower (`false`) or upper (`true`) timer selects, as its two-bit field.
    #[must_use]
    pub const fn clock_field(&self, upper: bool) -> u8 {
        if upper {
            (self.mode >> 2) & 3
        } else {
            self.mode & 3
        }
    }
}

/// A 16-bit timer: T4 or T5.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpTimerWide {
    pub mode: u8,
    pub control: u8,
    pub count: u16,
    pub compare: [u16; 2],
    pub buffer: u16,
    pub capture: [u16; 2],
    pub output: bool,
    pub ff5: bool,
}

impl NgpTimerWide {
    /// The count clears on the second compare match (mode bit 2).
    #[must_use]
    pub const fn clears_on_match(&self) -> bool {
        self.mode & 4 != 0
    }

    /// Capture mode, bits 4:3.
    #[must_use]
    pub const fn capture_mode(&self) -> u8 {
        (self.mode >> 3) & 3
    }

    /// The clock field, bits 1:0: rising external edge, then the three prescaler taps.
    #[must_use]
    pub const fn clock_field(&self) -> u8 {
        self.mode & 3
    }
}

/// The timer block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpTimers {
    /// `TRUN` (`$20`): bit 7 runs the prescaler, bits 5:0 enable timers T0..T5.
    pub run: u8,
    pub phase: u16,
    pub pairs: [NgpTimerPair; 2],
    /// T4 and T5.
    pub wide: [NgpTimerWide; 2],
    pub flip_flops: u8,
    pub buffers: u8,
    pub t45_control: u8,
    pub inputs: u8,
    /// The T3 flip-flop's request to the sound CPU is raised.
    pub z80_irq: bool,
}

impl NgpTimers {
    /// The shared prescaler is running.
    #[must_use]
    pub const fn prescaler_running(&self) -> bool {
        self.run & 0x80 != 0
    }

    /// Timer `n` (0..=5, T0..T5) is enabled in `TRUN`.
    #[must_use]
    pub const fn enabled(&self, n: u8) -> bool {
        n < 6 && self.run >> n & 1 != 0
    }
}

/// The analogue-to-digital converter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpAdc {
    /// `ADMOD` without the live bits.
    pub mode: u8,
    pub channel: u8,
    pub remaining: u16,
    pub end: bool,
    /// The 10-bit results of channels 0..=3.
    pub results: [u16; 4],
}

impl NgpAdc {
    /// A conversion is in progress.
    #[must_use]
    pub const fn busy(&self) -> bool {
        self.remaining != 0
    }

    /// Repeat mode (`ADMOD` bit 5).
    #[must_use]
    pub const fn repeat(&self) -> bool {
        self.mode & 0x20 != 0
    }

    /// Scan mode (`ADMOD` bit 4) converts channels 0 up to the selected one.
    #[must_use]
    pub const fn scan(&self) -> bool {
        self.mode & 0x10 != 0
    }

    /// Slow conversion (`ADMOD` bit 3).
    #[must_use]
    pub const fn slow(&self) -> bool {
        self.mode & 8 != 0
    }

    /// The last channel of a conversion run, bits 1:0.
    #[must_use]
    pub const fn last_channel(&self) -> u8 {
        self.mode & 3
    }
}

/// A serial channel's frame format, `SCnMOD` bits 3:2.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgpSerialFormat {
    /// Synchronous (I/O interface).
    Synchronous,
    /// UART with 7-bit data.
    Uart7,
    /// UART with 8-bit data.
    Uart8,
    /// UART with 9-bit data.
    Uart9,
}

/// A serial channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpSerial {
    /// `SCnCR`.
    pub control: u8,
    /// `SCnMOD`.
    pub mode: u8,
    /// `BRnCR`.
    pub baud: u8,
    /// A byte waits for the transmitter.
    pub queued: bool,
    /// Ticks until the next transmit request, or the end of the stop bit.
    pub remaining: u32,
    pub stop: Option<u32>,
}

impl NgpSerial {
    #[must_use]
    pub const fn format(&self) -> NgpSerialFormat {
        match (self.mode >> 2) & 3 {
            0 => NgpSerialFormat::Synchronous,
            1 => NgpSerialFormat::Uart7,
            2 => NgpSerialFormat::Uart8,
            _ => NgpSerialFormat::Uart9,
        }
    }

    /// Reception is enabled (`SCnMOD` bit 5).
    #[must_use]
    pub const fn receive_enabled(&self) -> bool {
        self.mode & 0x20 != 0
    }

    /// A frame is being sent.
    #[must_use]
    pub const fn sending(&self) -> bool {
        self.remaining != 0
    }

    /// The baud generator's divider field (`BRnCR` bits 3:0).
    #[must_use]
    pub const fn divisor_field(&self) -> u8 {
        self.baud & 15
    }
}

/// How a micro-DMA channel moves its pointers after a unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgpDmaStep {
    DestinationIncrement,
    DestinationDecrement,
    SourceIncrement,
    SourceDecrement,
    BothFixed,
    /// Mode `$14`: count the event by stepping the source pointer, without a bus transfer.
    CountOnly,
}

/// A micro-DMA channel: its registers and the source that starts it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpDmaChannel {
    pub channel: u8,
    pub source: u32,
    pub destination: u32,
    pub count: u16,
    pub mode: u8,
    /// `DMAnV`: the vector offset divided by four of the starting source, zero when disarmed.
    pub selector: u8,
}

impl NgpDmaChannel {
    /// The channel is armed.
    #[must_use]
    pub const fn armed(&self) -> bool {
        self.selector != 0
    }

    /// The bytes per unit: 1, 2 or 4. `None` for the count-only mode and for reserved modes.
    #[must_use]
    pub const fn width(&self) -> Option<u8> {
        match self.mode {
            0..=0x12 if self.mode & 3 != 3 => Some(1 << (self.mode & 3)),
            _ => None,
        }
    }

    /// The pointer stepping, or `None` for a reserved mode.
    #[must_use]
    pub const fn step(&self) -> Option<NgpDmaStep> {
        match self.mode {
            0x14 => Some(NgpDmaStep::CountOnly),
            0..=0x12 if self.mode & 3 != 3 => match (self.mode >> 2) & 7 {
                0 => Some(NgpDmaStep::DestinationIncrement),
                1 => Some(NgpDmaStep::DestinationDecrement),
                2 => Some(NgpDmaStep::SourceIncrement),
                3 => Some(NgpDmaStep::SourceDecrement),
                4 => Some(NgpDmaStep::BothFixed),
                _ => None,
            },
            _ => None,
        }
    }

    /// The interrupt source the selector names, when the selector matches one of the 18 that can
    /// start a transfer.
    #[must_use]
    pub fn trigger(&self) -> Option<NgpIrqInfo> {
        NGP_IRQ_SOURCES
            .iter()
            .find(|info| info.dma && self.selector != 0 && info.vector / 4 == self.selector)
            .copied()
    }
}

/// The calendar, as `$90..=$9B` hold it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpRtcView {
    /// `$90`: bit 0 runs the clock, bit 1 arms the alarm.
    pub control: u8,
    /// `$91..=$97`: BCD year, month, day, hour, minute, second, then the leap phase (bits 7:4)
    /// and weekday (bits 3:0).
    pub calendar: [u8; 7],
    /// The alarm bytes the guest wrote: day, hour, minute, weekday. `$FF` is a wildcard.
    pub alarm: [u8; 4],
    /// Bit `i` is set once alarm byte `i` was written since the last disarm.
    pub alarm_selected: u8,
    /// A match latched INT0 high.
    pub alarm_line: bool,
}

/// The calendar fields as numbers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpCalendar {
    /// Two-digit year.
    pub year: u8,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    /// 0..=6 as the clock counts it.
    pub weekday: u8,
    pub leap_phase: u8,
}

/// A two-digit BCD byte as a number, or `None` when a digit exceeds 9.
#[must_use]
pub const fn ngp_bcd(value: u8) -> Option<u8> {
    let (tens, ones) = (value >> 4, value & 15);
    if tens > 9 || ones > 9 {
        None
    } else {
        Some(tens * 10 + ones)
    }
}

impl NgpRtcView {
    /// The clock is running (`$90` bit 0).
    #[must_use]
    pub const fn running(&self) -> bool {
        self.control & 1 != 0
    }

    /// The alarm compares on minute carries (`$90` bit 1).
    #[must_use]
    pub const fn alarm_armed(&self) -> bool {
        self.control & 2 != 0
    }

    /// The calendar as numbers, or `None` when a BCD field is malformed (a guest can write
    /// anything to the registers).
    #[must_use]
    pub fn fields(&self) -> Option<NgpCalendar> {
        let c = self.calendar;
        Some(NgpCalendar {
            year: ngp_bcd(c[0])?,
            month: ngp_bcd(c[1])?,
            day: ngp_bcd(c[2])?,
            hour: ngp_bcd(c[3])?,
            minute: ngp_bcd(c[4])?,
            second: ngp_bcd(c[5])?,
            weekday: c[6] & 15,
            leap_phase: c[6] >> 4,
        })
    }
}

/// The whole peripheral panel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpMcuView {
    pub irq: NgpIrq,
    pub timers: NgpTimers,
    pub dma: [NgpDmaChannel; 4],
    pub adc: NgpAdc,
    pub serial: [NgpSerial; 2],
    /// The console's clock gear register (`$80`).
    pub gear: u8,
    /// `WDMOD` (`$6E`).
    pub wdmod: u8,
    /// The watchdog is counting.
    pub watchdog_running: bool,
    pub watchdog_elapsed: u32,
    pub watchdog_period: u32,
    /// `ODE` (`$58`).
    pub open_drain: u8,
    /// A standby mode has gated the clocks.
    pub gated: bool,
    pub rtc: NgpRtcView,
}

/// The standby state `WDMOD` bits 3:2 select.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgpHaltMode {
    Run,
    Stop,
    Idle,
    /// Code 3 is unspecified.
    Unspecified,
}

impl NgpMcuView {
    /// The CPU clock divisor of the gear, 1 to 16, or `None` for a reserved gear value.
    #[must_use]
    pub const fn gear_divisor(&self) -> Option<u8> {
        match self.gear & 7 {
            g @ 0..=4 => Some(1 << g),
            _ => None,
        }
    }

    /// The standby mode the `HALT` instruction enters.
    #[must_use]
    pub const fn halt_mode(&self) -> NgpHaltMode {
        match (self.wdmod >> 2) & 3 {
            0 => NgpHaltMode::Run,
            1 => NgpHaltMode::Stop,
            2 => NgpHaltMode::Idle,
            _ => NgpHaltMode::Unspecified,
        }
    }

    /// The watchdog is enabled (`WDMOD` bit 7).
    #[must_use]
    pub const fn watchdog_enabled(&self) -> bool {
        self.wdmod & 0x80 != 0
    }
}

// ---- sound ----

/// The four voices of the T6W28.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgpVoice {
    Tone0,
    Tone1,
    Tone2,
    Noise,
}

impl NgpVoice {
    pub const ALL: [Self; 4] = [Self::Tone0, Self::Tone1, Self::Tone2, Self::Noise];

    const fn bit(self) -> u8 {
        match self {
            Self::Tone0 => 1,
            Self::Tone1 => 2,
            Self::Tone2 => 4,
            Self::Noise => 8,
        }
    }
}

/// One voice of the T6W28.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpVoiceState {
    pub voice: NgpVoice,
    /// The programmed period, zero for noise unless it uses the dedicated period.
    pub period: u16,
    pub countdown: u16,
    /// The output gate.
    pub gate: bool,
    /// The attenuation codes, left then right (0 loudest, 15 off).
    pub attenuation: [u8; 2],
    /// What the voice contributes to each side now: zero while the gate is low, otherwise the
    /// attenuated amplitude in Q24 (a fully open voice is `1 << 24`).
    pub level_q24: [u32; 2],
}

/// The sound chip and the two DAC holds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpSoundView {
    /// The register selection shared by both ports, 0..=7.
    pub selection: u8,
    pub voices: [NgpVoiceState; 4],
    /// Noise control: bit 2 selects white noise, bits 1:0 the rate.
    pub noise_control: u8,
    pub lfsr: u16,
    /// The held DAC codes, left then right.
    pub dac: [u8; 2],
    /// The DAC codes as Q24 amplitudes.
    pub dac_q24: [u32; 2],
    /// The mixer routes the PSG. Otherwise it routes the DACs.
    pub psg_selected: bool,
}

impl NgpSoundView {
    /// Noise runs as white noise (control bit 2) rather than periodic.
    #[must_use]
    pub const fn noise_white(&self) -> bool {
        self.noise_control & 4 != 0
    }

    /// The noise rate field, bits 1:0 (3 selects the dedicated period).
    #[must_use]
    pub const fn noise_rate(&self) -> u8 {
        self.noise_control & 3
    }

    /// What the mixer would output for each side (left, right) under `control`, in Q24 where
    /// full scale is `1 << 24`. The PSG's four voices are summed and divided by four, as the
    /// board does. The DAC path is one source for both sides. Muting changes nothing in the
    /// machine, only this preview.
    #[must_use]
    pub fn mixed_q24(&self, control: NgpMixControl) -> [u32; 2] {
        if !self.psg_selected {
            return if control.audible(NgpMixSource::Dac) {
                self.dac_q24
            } else {
                [0; 2]
            };
        }
        let sum = |side: usize| {
            self.voices
                .iter()
                .filter(|v| control.audible(NgpMixSource::Voice(v.voice)))
                .map(|v| u64::from(v.level_q24[side]))
                .sum::<u64>()
                / 4
        };
        [sum(0), sum(1)].map(|v| u32::try_from(v).unwrap_or(u32::MAX))
    }
}

/// A source the host can mute or solo.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgpMixSource {
    Voice(NgpVoice),
    /// Both DACs.
    Dac,
}

impl NgpMixSource {
    const fn bit(self) -> u8 {
        match self {
            Self::Voice(voice) => voice.bit(),
            Self::Dac => 16,
        }
    }
}

/// Which sources a host listens to. This is the host's own mixing choice, kept outside the
/// machine, so it changes no state and no recorded output.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NgpMixControl {
    muted: u8,
    solo: u8,
}

impl NgpMixControl {
    /// Mute or unmute a source.
    #[must_use]
    pub const fn with_muted(mut self, source: NgpMixSource, muted: bool) -> Self {
        if muted {
            self.muted |= source.bit();
        } else {
            self.muted &= !source.bit();
        }
        self
    }

    /// Solo or unsolo a source. While any source is soloed only soloed sources are heard.
    #[must_use]
    pub const fn with_solo(mut self, source: NgpMixSource, solo: bool) -> Self {
        if solo {
            self.solo |= source.bit();
        } else {
            self.solo &= !source.bit();
        }
        self
    }

    /// Whether `source` is heard.
    #[must_use]
    pub const fn audible(self, source: NgpMixSource) -> bool {
        if self.solo != 0 {
            self.solo & source.bit() != 0
        } else {
            self.muted & source.bit() == 0
        }
    }
}

// ---- flash ----

/// Where a chip stands in its command sequence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgpFlashPhase {
    Array,
    Unlocked1,
    Unlocked2,
    Program,
    EraseSetup,
    EraseUnlocked1,
    EraseConfirm,
}

/// The timed operation a chip is busy with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgpFlashBusy {
    Idle,
    Program { offset: u32, data: u8 },
    Erase { block: u8 },
}

/// One erase block of a chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpFlashBlock {
    pub index: u8,
    /// Chip-relative start and length in bytes.
    pub start: u32,
    pub len: u32,
    /// The block resists programming and erasing.
    pub protected: bool,
    /// The block's bytes differ from the cartridge image as loaded.
    pub dirty: bool,
}

/// One flash chip.
#[derive(Clone, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct NgpFlashChip {
    /// 0 for chip select 0 at `$200000`, 1 for chip select 1 at `$800000`.
    pub select: u8,
    pub base: u32,
    pub megabits: u8,
    pub manufacturer: u8,
    pub device: u8,
    /// Program and erase take effect.
    pub writable: bool,
    pub phase: NgpFlashPhase,
    /// Reads at the autoselect addresses return the chip IDs.
    pub autoselect: bool,
    /// An erase finished and the next read returns `$FF`.
    pub acknowledge: bool,
    pub busy: NgpFlashBusy,
    /// The tick the busy operation completes, `None` when idle or stalled.
    pub deadline: Option<u64>,
    /// A program that needs an erase first never completes.
    pub stalled: bool,
    pub blocks: Vec<NgpFlashBlock>,
}

impl NgpFlashChip {
    #[must_use]
    pub fn dirty_blocks(&self) -> usize {
        self.blocks.iter().filter(|b| b.dirty).count()
    }

    #[must_use]
    pub fn protected_blocks(&self) -> usize {
        self.blocks.iter().filter(|b| b.protected).count()
    }
}

/// The cartridge's flash chips. A missing chip is `None`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NgpFlashView {
    pub chips: [Option<NgpFlashChip>; 2],
}

// ---- the panel snapshot ----

/// Every hardware viewer at one cut.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NgpHardwareView {
    pub video: NgpVideoView,
    pub mcu: NgpMcuView,
    pub sound: NgpSoundView,
    pub flash: NgpFlashView,
}

// ---- the BIOS system-call table ----

/// A register of bank 3, where a system call's arguments and results live.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgpBankReg {
    /// `RA3`, the low byte of `XWA3`.
    A,
    /// `RW3`, the second byte of `XWA3`. It holds the call number.
    W,
    /// `RWA3`, the low word of `XWA3`.
    Wa,
    /// `RC3`, the low byte of `XBC3`.
    C,
    /// `RB3`, the second byte of `XBC3`.
    B,
    /// `QC3`, the third byte of `XBC3`.
    Qc,
    /// `RBC3`, the low word of `XBC3`.
    Bc,
    /// `RD3`, the second byte of `XDE3`.
    D,
    /// `XDE3`.
    Xde,
    /// `XHL3`.
    Xhl,
}

impl NgpBankReg {
    /// The register's assembler name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::A => "RA3",
            Self::W => "RW3",
            Self::Wa => "RWA3",
            Self::C => "RC3",
            Self::B => "RB3",
            Self::Qc => "QC3",
            Self::Bc => "RBC3",
            Self::D => "RD3",
            Self::Xde => "XDE3",
            Self::Xhl => "XHL3",
        }
    }

    /// The register's width in bytes.
    #[must_use]
    pub const fn bytes(self) -> u8 {
        match self {
            Self::A | Self::W | Self::C | Self::B | Self::Qc | Self::D => 1,
            Self::Wa | Self::Bc => 2,
            Self::Xde | Self::Xhl => 4,
        }
    }

    /// Read the register from bank 3's `XWA`, `XBC`, `XDE` and `XHL`.
    #[must_use]
    pub const fn read(self, bank: [u32; 4]) -> u32 {
        let [wa, bc, de, hl] = bank;
        match self {
            Self::A => wa & 0xff,
            Self::W => (wa >> 8) & 0xff,
            Self::Wa => wa & 0xffff,
            Self::C => bc & 0xff,
            Self::B => (bc >> 8) & 0xff,
            Self::Qc => (bc >> 16) & 0xff,
            Self::Bc => bc & 0xffff,
            Self::D => (de >> 8) & 0xff,
            Self::Xde => de,
            Self::Xhl => hl,
        }
    }
}

/// A named argument or result of a system call.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpBiosField {
    pub name: &'static str,
    pub register: NgpBankReg,
}

const fn field(name: &'static str, register: NgpBankReg) -> NgpBiosField {
    NgpBiosField { name, register }
}

/// What the system-call table says about one call number.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpBiosSignature {
    pub id: u8,
    /// The documented name, or `None` for a slot with no known name.
    pub name: Option<&'static str>,
    pub inputs: &'static [NgpBiosField],
    pub outputs: &'static [NgpBiosField],
}

use NgpBankReg::{A, B, Bc, C, D, Qc, Wa, Xde, Xhl};

const STATUS: &[NgpBiosField] = &[field("status", A)];
const ALARM_IN: &[NgpBiosField] = &[field("day", Qc), field("hour", B), field("minute", C)];
const ALARM_OUT: &[NgpBiosField] = &[field("result", A)];

const fn call(
    id: u8,
    name: &'static str,
    inputs: &'static [NgpBiosField],
    outputs: &'static [NgpBiosField],
) -> NgpBiosSignature {
    NgpBiosSignature {
        id,
        name: Some(name),
        inputs,
        outputs,
    }
}

const fn unnamed(id: u8) -> NgpBiosSignature {
    NgpBiosSignature {
        id,
        name: None,
        inputs: &[],
        outputs: &[],
    }
}

/// The system calls numbered `$00..=$1A`. Each entry is four bytes at `$FFFE00 + 4 * id` in
/// the BIOS. Slots without a documented name are reported by number, with no assumed
/// argument or result ABI.
pub const NGP_BIOS_CALLS: [NgpBiosSignature; 27] = [
    call(0x00, "VECT_SHUTDOWN", &[], &[]),
    call(
        0x01,
        "VECT_CLOCKGEARSET",
        &[field("gear", B), field("auto_restore", C)],
        &[],
    ),
    call(0x02, "VECT_RTCGET", &[field("destination", Xhl)], &[]),
    unnamed(0x03),
    call(
        0x04,
        "VECT_INTLVSET",
        &[field("level", B), field("source", C)],
        &[],
    ),
    call(0x05, "VECT_SYSFONTSET", &[field("colours", A)], &[]),
    call(
        0x06,
        "VECT_FLASHWRITE",
        &[
            field("chip", A),
            field("units", Bc),
            field("source", Xhl),
            field("destination", Xde),
        ],
        STATUS,
    ),
    call(0x07, "VECT_FLASHALLERS", &[field("chip", A)], STATUS),
    call(
        0x08,
        "VECT_FLASHERS",
        &[field("chip", A), field("block", B)],
        STATUS,
    ),
    call(0x09, "VECT_ALARMSET", ALARM_IN, ALARM_OUT),
    unnamed(0x0a),
    call(0x0b, "VECT_ALARMDOWNSET", ALARM_IN, ALARM_OUT),
    unnamed(0x0c),
    call(
        0x0d,
        "VECT_FLASHPROTECT",
        &[
            field("enable", A),
            field("first_block", B),
            field("chip_type", C),
            field("blocks", D),
        ],
        STATUS,
    ),
    call(0x0e, "VECT_GEMODESET", &[field("mode", A)], &[]),
    unnamed(0x0f),
    call(0x10, "VECT_COMINIT", &[], &[]),
    call(0x11, "VECT_COMSENDSTART", &[], &[]),
    call(0x12, "VECT_COMRECIVESTART", &[], &[]),
    call(0x13, "VECT_COMCREATEDATA", &[field("byte", B)], STATUS),
    call(
        0x14,
        "VECT_COMGETDATA",
        &[],
        &[field("status", A), field("byte", B)],
    ),
    call(0x15, "VECT_COMONRTS", &[], &[]),
    call(0x16, "VECT_COMOFFRTS", &[], &[]),
    call(0x17, "VECT_COMSENDSTATUS", &[], &[field("status", Wa)]),
    call(0x18, "VECT_COMRECIVESTATUS", &[], &[field("status", Wa)]),
    call(
        0x19,
        "VECT_COMCREATEBUFDATA",
        &[field("source", Xhl), field("count", B)],
        &[field("next_source", Xhl), field("remaining", B)],
    ),
    call(
        0x1a,
        "VECT_COMGETBUFDATA",
        &[field("destination", Xhl), field("count", B)],
        &[field("next_destination", Xhl), field("remaining", B)],
    ),
];

/// The table entry for call `id`. A number past the table is a slot nothing is known about,
/// which is reported with no name and no fields.
#[must_use]
pub fn ngp_bios_signature(id: u8) -> NgpBiosSignature {
    NGP_BIOS_CALLS
        .get(usize::from(id))
        .copied()
        .unwrap_or_else(|| unnamed(id))
}

/// Where a call entered the BIOS.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgpBiosForm {
    /// `SWI 1` with the call number in `RW3`.
    Swi,
    /// A subroutine call straight to the BIOS routine the call table names.
    Call,
}

/// One decoded argument or result.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpBiosValue {
    pub name: &'static str,
    pub register: NgpBankReg,
    pub value: u32,
}

/// Decode `fields` against bank 3.
#[must_use]
pub fn ngp_bios_values(fields: &[NgpBiosField], bank: [u32; 4]) -> Vec<NgpBiosValue> {
    fields
        .iter()
        .map(|f| NgpBiosValue {
            name: f.name,
            register: f.register,
            value: f.register.read(bank),
        })
        .collect()
}

/// A call's results, read where it returned.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NgpBiosReturn {
    /// The tick at which the returning instruction started.
    pub at: u64,
    pub bank: [u32; 4],
    pub outputs: Vec<NgpBiosValue>,
}

/// One logged system call.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NgpBiosCall {
    pub sequence: u64,
    /// The tick at which the calling instruction started.
    pub at: u64,
    /// The address of the calling instruction.
    pub pc: u32,
    pub form: NgpBiosForm,
    pub id: u8,
    /// The documented name, `None` for an unnamed or unknown slot.
    pub name: Option<&'static str>,
    /// Bank 3 (`XWA3`, `XBC3`, `XDE3`, `XHL3`) when the call was made.
    pub bank: [u32; 4],
    pub arguments: Vec<NgpBiosValue>,
    /// `None` while the call has not returned, or when it never does.
    pub returned: Option<NgpBiosReturn>,
}

/// The retained BIOS-call log.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NgpBiosLogView {
    /// Changes on enable and clear.
    pub epoch: u64,
    /// The calls, oldest first.
    pub calls: Vec<NgpBiosCall>,
    /// Calls evicted because the log is bounded.
    pub dropped: u64,
}

#[cfg(test)]
mod tests;
