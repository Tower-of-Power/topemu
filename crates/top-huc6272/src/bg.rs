// SPDX-License-Identifier: MPL-2.0
use crate::{
    ACTIVE_START, BG_PROGRAM_SLOTS, King, KramAddress, KramBank, KramPage, LINE_PIXELS,
    king::{CLOCKS_PER_DOT, FIRST_ACTIVE_RASTER, half},
    state::{Bat, FIRST_LATCHED, Fetch},
};

const DOTS_PER_GROUP: i16 = 8;
const WIDTH: i16 = 256;
// An initial BAT lead plus one group permits per-dot consumption from active
// start, including the final fetch group for positive fine scroll (U-1726).
const FETCH_START: u16 = ACTIVE_START - 12 * CLOCKS_PER_DOT;
const FIRST_FETCH_DOT: i16 = -2;
const LAST_FETCH_DOT: i16 = WIDTH + DOTS_PER_GROUP + 1;

/// KING supplies pen indices and direct colors to the `HuC6261` mixer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BgPixel {
    Transparent,
    Indexed(u8),
    Yuv { y: u8, u: u8, v: u8 },
}

impl BgPixel {
    const fn decode(word: u32) -> Self {
        let [v, u, y, kind] = word.to_le_bytes();
        match kind {
            1 => Self::Indexed(v),
            2 => Self::Yuv { y, u, v },
            _ => Self::Transparent,
        }
    }
}

/// Latched BG0 matrix and center. Coefficients are signed 8.8 values.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Affine {
    pub matrix: [i16; 4],
    pub center: [i16; 2],
}

impl Affine {
    fn transform(self, scrolled_x: i16, scrolled_y: i16) -> (i16, i16) {
        let [a, b, c, d] = self.matrix.map(i32::from);
        let [cx, cy] = self.center.map(i32::from);
        let dx = i32::from(scrolled_x) - cx;
        let dy = i32::from(scrolled_y) - cy;
        let coordinate =
            |raw: i32| signed(half(u32::from_ne_bytes((raw >> 8).to_ne_bytes()), false));
        (
            coordinate((a * dx).wrapping_add(b * dy).wrapping_add(cx << 8)),
            coordinate((c * dx).wrapping_add(d * dy).wrapping_add(cy << 8)),
        )
    }
}

/// A programmed KRAM fetch evaluated by the background sequencer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BgFetch {
    pub dot: i16,
    pub slot: u8,
    pub instruction: u16,
    pub address: Option<KramAddress>,
    pub bank_matches: bool,
}

/// Line-latched and immediate BG parameters plus the current fetched pixels.
pub struct LayerView<'a> {
    pub mode: u8,
    pub priority: u8,
    pub scroll: [i16; 2],
    pub main_size: [u16; 2],
    pub sub_size: [u16; 2],
    /// BAT, then CG, as bank:offset register bytes.
    pub main_bases: [u8; 2],
    pub sub_bases: [u8; 2],
    pub wraps: bool,
    pub affine: Option<Affine>,
    pixels: &'a [u32; LINE_PIXELS],
}

/// Register view of the four layers, without pixels.
pub(crate) type LineLayers = [LayerView<'static>; 4];
static NO_PIXELS: [u32; LINE_PIXELS] = [0; LINE_PIXELS];

impl LayerView<'_> {
    /// Returns fetched output at X. Unfetched and out-of-range pixels are transparent.
    #[must_use]
    pub fn pixel(&self, x: usize) -> BgPixel {
        self.pixels
            .get(x)
            .copied()
            .map_or(BgPixel::Transparent, BgPixel::decode)
    }
}

#[derive(Clone, Copy)]
enum Format {
    Indexed { bits: u8 },
    Yuv844,
    Yuv888,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Layout {
    Bitmap,
    Block,
    Dot,
    Pair,
}

#[derive(Clone, Copy)]
struct Mode {
    format: Format,
    layout: Layout,
}

impl Mode {
    const fn decode(raw: u8) -> Option<Self> {
        let format = match raw & 7 {
            1..=3 => Format::Indexed {
                bits: 1 << (raw & 7),
            },
            4 | 6 => Format::Yuv844,
            5 | 7 => Format::Yuv888,
            _ => return None,
        };
        let layout = match raw {
            1..=5 => Layout::Bitmap,
            9..=13 => Layout::Block,
            14 => Layout::Dot,
            15 => Layout::Pair,
            _ => return None,
        };
        Some(Self { format, layout })
    }

    const fn group_words(self) -> u32 {
        match self.format {
            Format::Indexed { bits } => u32::from_le_bytes([bits / 2, 0, 0, 0]),
            Format::Yuv844 | Format::Yuv888 => 8,
        }
    }
}

#[derive(Clone, Copy)]
struct Position {
    x: u32,
    y: u32,
    width: u32,
    bases: [u8; 2],
}

impl LayerView<'_> {
    fn map(&self, dot: i16, line: i16) -> Option<Position> {
        let x = dot + self.scroll[0];
        let y = line + self.scroll[1];
        let (x, y) = self.affine.map_or((x, y), |affine| affine.transform(x, y));
        let [w, h] = self.main_size.map(signed);
        if (0..w).contains(&x) && (0..h).contains(&y) {
            Some(position(x, y, self.main_size[0], self.main_bases))
        } else if self.wraps {
            let [w, h] = self.sub_size.map(signed);
            Some(position(
                x.rem_euclid(w),
                y.rem_euclid(h),
                self.sub_size[0],
                self.sub_bases,
            ))
        } else {
            None
        }
    }
}

fn position(x: i16, y: i16, width: u16, bases: [u8; 2]) -> Position {
    Position {
        x: u32::from(u16::from_ne_bytes(x.to_ne_bytes())),
        y: u32::from(u16::from_ne_bytes(y.to_ne_bytes())),
        width: u32::from(width),
        bases,
    }
}

#[derive(Clone, Copy)]
struct Slot {
    layer: usize,
    rotated: bool,
    bat: bool,
    indirect: bool,
    offset: u8,
}

impl Slot {
    const fn decode(word: u16) -> Option<Self> {
        if word & 0x100 != 0 {
            return None;
        }
        let [word, _] = word.to_le_bytes();
        Some(Self {
            layer: ((word >> 6) & 3) as usize,
            rotated: word & 0x20 != 0,
            bat: word & 0x10 != 0,
            indirect: word & 8 != 0,
            offset: word & 7,
        })
    }
}

/// Destination of a KRAM slot in the fetch pipeline.
#[derive(Clone, Copy)]
enum Destination {
    Bat { tag: i16, ready: i16 },
    Group { palette: u8 },
    Pixel { x: i16, word_pixel: u8, palette: u8 },
    Pair { x: i16, chroma: bool },
}

impl King {
    /// Returns the current layer view, including fetched pens and latched affine settings.
    #[must_use]
    pub fn bg_layer(&self, layer: usize) -> Option<LayerView<'_>> {
        (layer < 4).then(|| self.layer(layer))
    }

    pub(crate) fn layer(&self, layer: usize) -> LayerView<'_> {
        LayerView {
            pixels: &self.state.pixels[layer],
            ..self.layer_registers(layer)
        }
    }

    fn layer_registers(&self, layer: usize) -> LayerView<'static> {
        let scroll_bits = if layer == 0 { 11 } else { 10 };
        let scroll = |axis| {
            signed(self.latched(0x30 + layer * 2 + axis) << (16 - scroll_bits))
                >> (16 - scroll_bits)
        };
        let base = [0x20, 0x24, 0x28, 0x2a][layer];
        let read_bases = |base| {
            [
                self.latched(base).to_le_bytes()[0],
                self.latched(base + 1).to_le_bytes()[0],
            ]
        };
        let [main, sub, ..] = self.state.regs[0x2c + layer].to_le_bytes();
        let dimensions =
            |nibbles, max| [dimension(nibbles >> 4, max), dimension(nibbles & 15, max)];
        let main_size = dimensions(main, if layer == 0 { 10 } else { 9 });
        let affine = (layer == 0 && self.state.priority & 0x1000 != 0).then(|| Affine {
            matrix: core::array::from_fn(|i| signed(self.latched(0x38 + i))),
            center: core::array::from_fn(|i| signed(self.latched(0x3c + i))),
        });
        LayerView {
            mode: ((self.state.regs[0x10] >> (layer * 4)) & 15).to_le_bytes()[0],
            priority: ((self.state.priority >> (layer * 3)) & 7).to_le_bytes()[0],
            scroll: [scroll(0), scroll(1)],
            main_size,
            sub_size: if layer == 0 {
                dimensions(sub, 10)
            } else {
                main_size
            },
            main_bases: read_bases(base),
            sub_bases: read_bases(if layer == 0 { 0x22 } else { base }),
            wraps: self.state.regs[0x16] & (1 << layer) != 0,
            affine,
            pixels: &NO_PIXELS,
        }
    }

    /// The layers' registers alone, for a line of fetches.
    pub(crate) fn line_layers(&self) -> LineLayers {
        core::array::from_fn(|layer| self.layer_registers(layer))
    }

    /// Calls `emit` with the position, layer and value of each pixel that
    /// [`King::front_pixel`] finds, from the left.
    pub fn front_line(&self, mut emit: impl FnMut(usize, usize, BgPixel)) {
        let mut order: [_; 4] = core::array::from_fn(|layer| {
            let priority = (self.state.priority >> (layer * 3)) & 7;
            (priority, layer)
        });
        order.sort_unstable_by(|a, b| b.cmp(a));
        let shown = order.iter().take_while(|(priority, _)| *priority != 0);
        let shown = &order[..shown.count()];
        for x in 0..LINE_PIXELS {
            for &(_, layer) in shown {
                let pixel = BgPixel::decode(self.state.pixels[layer][x]);
                if pixel != BgPixel::Transparent {
                    emit(x, layer, pixel);
                    break;
                }
            }
        }
    }

    /// Returns the frontmost nontransparent KING plane and its mixer priority.
    /// Equal priorities favor the higher BG number.
    #[must_use]
    pub fn front_pixel(&self, x: usize) -> Option<(usize, u8, BgPixel)> {
        (0..4)
            .filter_map(|layer| {
                let priority = ((self.state.priority >> (layer * 3)) & 7).to_le_bytes()[0];
                let pixel = self.state.pixels[layer]
                    .get(x)
                    .copied()
                    .map(BgPixel::decode)?;
                (priority != 0 && pixel != BgPixel::Transparent).then_some((layer, priority, pixel))
            })
            .max_by_key(|&(layer, priority, _)| (priority, layer))
    }

    fn latched(&self, register: usize) -> u16 {
        self.state.latched[register - FIRST_LATCHED]
    }

    pub(crate) fn clear_line(&mut self) {
        self.state.pixels.fill([0; LINE_PIXELS]);
        self.state.fetch.fill(Fetch::EMPTY);
    }

    pub(crate) fn fetch_dot(
        &mut self,
        clock: u16,
        layers: &LineLayers,
        observe: &mut Option<&mut impl FnMut(BgFetch)>,
    ) -> u8 {
        if clock < FETCH_START || !self.visible_raster() || self.state.regs[0x15] == 0 {
            return 0;
        }
        let dot = signed((clock - FETCH_START) / CLOCKS_PER_DOT) + FIRST_FETCH_DOT;
        if dot > LAST_FETCH_DOT {
            return 0;
        }
        let phase = usize::from(u16::from_ne_bytes(dot.to_ne_bytes()) & 7);
        let mut occupied = 0;
        for index in [phase, phase + BG_PROGRAM_SLOTS / 2] {
            let Some(slot) = Slot::decode(self.state.program[index]) else {
                continue;
            };
            let bank = if index < 8 { KramBank::A } else { KramBank::B };
            let fetch = self.describe_fetch(&layers[slot.layer], slot, dot);
            let bank_matches = fetch.is_some_and(|(address, ..)| bank == address.bank());
            if let Some(emit) = observe.as_mut() {
                emit(BgFetch {
                    dot,
                    slot: index.to_le_bytes()[0],
                    instruction: self.state.program[index],
                    address: fetch.map(|(address, ..)| address),
                    bank_matches,
                });
            }
            let Some((address, destination, mode)) = fetch else {
                continue;
            };
            occupied |= address.bank_bit();
            if bank_matches {
                let word = self.peek_kram(address);
                self.accept_fetch(slot.layer, mode, destination, word);
            }
        }
        if phase == 7 && dot >= 0 {
            self.finish_group(layers, dot / DOTS_PER_GROUP);
        }
        occupied
    }

    fn describe_fetch(
        &self,
        view: &LayerView<'_>,
        slot: Slot,
        dot: i16,
    ) -> Option<(KramAddress, Destination, Mode)> {
        let mode = Mode::decode(view.mode)?;
        let rotated = view.affine.is_some();
        if rotated != slot.rotated || (rotated && matches!(mode.format, Format::Yuv888)) {
            return None;
        }
        let line = signed(self.state.raster - FIRST_ACTIVE_RASTER);
        let (x, tag) = fetch_coordinates(view, mode, slot, dot)?;
        let pos = view.map(x, line)?;
        let page = self.page(4);
        if slot.bat {
            let displacement = match mode.layout {
                Layout::Bitmap => return None,
                Layout::Block => (pos.y / 8) * (pos.width / 8) + pos.x / 8,
                Layout::Dot => pos.y * pos.width + pos.x,
                Layout::Pair => pos.y * (pos.width / 2) + pos.x / 2,
            };
            return Some((
                address(page, pos.bases[0], displacement),
                Destination::Bat {
                    tag,
                    ready: dot + 2,
                },
                mode,
            ));
        }

        let fetch = &self.state.fetch[slot.layer];
        let bat = if slot.indirect {
            find_bat(fetch, tag, dot, mode.layout == Layout::Block && !rotated)
        } else {
            0
        };
        let palette = (bat >> 12).to_le_bytes()[0];
        let (displacement, destination) = cg_fetch(mode, slot, rotated, pos, x, bat, palette);
        Some((address(page, pos.bases[1], displacement), destination, mode))
    }

    fn accept_fetch(&mut self, layer: usize, mode: Mode, destination: Destination, word: u16) {
        let fetch = &mut self.state.fetch[layer];
        match destination {
            Destination::Bat { tag, ready } => fetch.bat[bat_index(tag)] = Bat { tag, ready, word },
            Destination::Group { palette } => {
                let index = usize::from(fetch.count);
                if index < 8 {
                    fetch.words[index] = word;
                    fetch.palettes[index] = palette;
                    fetch.count += 1;
                }
            }
            Destination::Pixel {
                x,
                word_pixel,
                palette,
            } => {
                let pixel = match mode.format {
                    Format::Indexed { bits } => indexed(word, word_pixel, bits, palette),
                    _ => yuv844(word),
                };
                put_pixel(&mut self.state.pixels[layer], x, pixel);
            }
            Destination::Pair { x, chroma: false } => {
                fetch.pair_tag = x;
                fetch.pair_luma = word;
            }
            Destination::Pair { x, chroma: true } => {
                if fetch.pair_tag == x {
                    let [left, right] = fetch.pair_luma.to_be_bytes();
                    let [u, v] = word.to_be_bytes();
                    put_pixel(&mut self.state.pixels[layer], x, yuv(left, u, v));
                    put_pixel(&mut self.state.pixels[layer], x + 1, yuv(right, u, v));
                }
            }
        }
    }

    fn finish_group(&mut self, layers: &LineLayers, group: i16) {
        for (layer, view) in layers.iter().enumerate() {
            let start = group * DOTS_PER_GROUP - view.scroll[0].rem_euclid(DOTS_PER_GROUP);
            let mode = Mode::decode(view.mode);
            let rotated = view.affine.is_some();
            let fetch = &mut self.state.fetch[layer];
            if let Some(mode) = mode {
                if !rotated && matches!(mode.layout, Layout::Bitmap | Layout::Block) {
                    for pixel in 0..8 {
                        put_pixel(
                            &mut self.state.pixels[layer],
                            start + i16::from(pixel),
                            group_pixel(mode.format, fetch, pixel),
                        );
                    }
                }
            }
            fetch.count = 0;
        }
    }
}

fn fetch_coordinates(view: &LayerView<'_>, mode: Mode, slot: Slot, dot: i16) -> Option<(i16, i16)> {
    if mode.layout == Layout::Pair {
        let tag = if slot.bat {
            dot
        } else {
            dot - 2 - i16::from(slot.offset)
        };
        let x = tag - view.scroll[0].rem_euclid(2);
        return (slot.offset <= 1 && tag & 1 == 0 && (-1..WIDTH).contains(&x)).then_some((x, tag));
    }
    if view.affine.is_some() || mode.layout == Layout::Dot {
        let tag = if slot.bat || !slot.indirect {
            dot
        } else {
            dot - 2
        };
        return (0..WIDTH).contains(&tag).then_some((tag, tag));
    }
    let dot_for_group = if slot.bat { dot + 2 } else { dot };
    let tag = dot_for_group.div_euclid(DOTS_PER_GROUP);
    let x = tag * DOTS_PER_GROUP - view.scroll[0].rem_euclid(DOTS_PER_GROUP);
    (-7..WIDTH).contains(&x).then_some((x, tag))
}

fn cg_fetch(
    mode: Mode,
    slot: Slot,
    rotated: bool,
    pos: Position,
    x: i16,
    bat: u16,
    palette: u8,
) -> (u32, Destination) {
    if mode.layout == Layout::Dot {
        return (
            u32::from(bat),
            Destination::Pixel {
                x,
                word_pixel: 0,
                palette,
            },
        );
    }
    if mode.layout == Layout::Pair {
        return (
            u32::from(bat) * 2 + u32::from(slot.offset),
            Destination::Pair {
                x,
                chroma: slot.offset == 1,
            },
        );
    }
    let stride = mode.group_words();
    let word_offset = if rotated {
        (pos.x & 7) * stride / 8
    } else {
        u32::from(slot.offset)
    };
    let base = if slot.indirect {
        u32::from(bat & 0xfff) * 8 + pos.y % 8
    } else {
        pos.y * (pos.width / 8) + pos.x / 8
    };
    let destination = if rotated {
        Destination::Pixel {
            x,
            word_pixel: (pos.x & 7).to_le_bytes()[0],
            palette,
        }
    } else {
        Destination::Group { palette }
    };
    (base * stride + word_offset, destination)
}

fn find_bat(fetch: &Fetch, tag: i16, dot: i16, allow_previous: bool) -> u16 {
    let candidate = fetch.bat[bat_index(tag)];
    if candidate.tag == tag && candidate.ready <= dot {
        candidate.word
    } else if allow_previous {
        let previous = fetch.bat[bat_index(tag - 1)];
        if previous.tag == tag - 1 && previous.ready <= dot {
            previous.word
        } else {
            0
        }
    } else {
        0
    }
}

const fn bat_index(tag: i16) -> usize {
    (u16::from_ne_bytes(tag.to_ne_bytes()) & 3) as usize
}

const fn address(page: KramPage, base: u8, displacement: u32) -> KramAddress {
    KramAddress::from_pointer(page, (base as u32) << 10)
        .advance(i32::from_ne_bytes(displacement.to_ne_bytes()))
}

const fn signed(value: u16) -> i16 {
    i16::from_ne_bytes(value.to_ne_bytes())
}

const fn dimension(exponent: u8, max: u8) -> u16 {
    if exponent >= 3 && exponent <= max {
        1 << exponent
    } else {
        8
    }
}

fn put_pixel(pixels: &mut [u32; LINE_PIXELS], x: i16, pixel: u32) {
    if let Some(dst) = pixels.get_mut(usize::from(u16::from_ne_bytes(x.to_ne_bytes()))) {
        *dst = pixel;
    }
}

const fn indexed(word: u16, pixel: u8, bits: u8, palette: u8) -> u32 {
    let per_word = 16 / bits;
    let mask = (1 << bits) - 1;
    let pen = (word >> ((per_word - 1 - pixel % per_word) * bits)) & mask;
    if pen == 0 {
        0
    } else {
        let bank = if bits < 8 {
            (palette as u16) << bits
        } else {
            0
        };
        0x0100_0000 | ((bank + pen) as u32)
    }
}

const fn yuv844(word: u16) -> u32 {
    let [y, uv] = word.to_be_bytes();
    yuv(y, uv & 0xf0, (uv & 15) << 4)
}

const fn yuv(y: u8, u: u8, v: u8) -> u32 {
    if y == 0 {
        0
    } else {
        u32::from_be_bytes([2, y, u, v])
    }
}

fn group_pixel(format: Format, fetch: &Fetch, pixel: u8) -> u32 {
    let get = |index: u8| {
        if index < fetch.count {
            fetch.words[usize::from(index)]
        } else {
            0
        }
    };
    match format {
        Format::Indexed { bits } => {
            let index = pixel / (16 / bits);
            indexed(get(index), pixel, bits, fetch.palettes[usize::from(index)])
        }
        Format::Yuv844 => yuv844(get(pixel)),
        Format::Yuv888 => {
            let [left, right] = get(pixel & !1).to_be_bytes();
            let [u, v] = get(pixel | 1).to_be_bytes();
            yuv(if pixel & 1 == 0 { left } else { right }, u, v)
        }
    }
}
