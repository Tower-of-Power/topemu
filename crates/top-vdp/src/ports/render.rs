// SPDX-License-Identifier: MPL-2.0
//! Stable-width Mode 5 fetch pipeline. Slot numbers start at the H fetch.
use super::Ports;
use crate::{Access, Line, Raster, Width};
use crate::{Control, Region};
use top_bus::av::{Fetch, FieldCut, Layer, LayerSink, PixelCode, Position};
use top_state::pod_struct;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Cell {
    attr: u16,
    x: i16,
    row: u8,
    window: bool,
}
pod_struct!(Cell {1 => attr:u16, 2 => x:i16, 3 => row:u8, 4 => window:bool});
const EMPTY: Cell = Cell {
    attr: 0,
    x: 0,
    row: 0,
    window: false,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Sprite {
    attr: u16,
    x: u16,
    row: u8,
    width: u8,
    height: u8,
    index: u8,
}
pod_struct!(Sprite {1=>attr:u16,2=>x:u16 => 0..512,3=>row:u8 => 0..64,4=>width:u8 => 1..5,5=>height:u8 => 1..5,6=>index:u8 => 0..80});
const UNUSED: Sprite = Sprite {
    attr: 0,
    x: 0,
    row: 0,
    width: 1,
    height: 1,
    index: 0,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent saved latches.
pub(super) struct Pipeline {
    pub(super) line: u16,
    debug: u16,
    pub(super) running: bool,
    pub(super) transition: bool,
    pub(super) uncertain_sat: bool,
    pub(super) window: [u8; 2],
    /// Screen X of the first plane-A group following a left-side window.
    sliver_x: u16,
    scroll: [u16; 2],
    cells: [[Cell; 2]; 2],
    planes: [[u8; 64]; 2],
    pub(super) sat: [[u8; 4]; 80],
    pub(super) selected: [u8; 20],
    pub(super) count: u8,
    link: u8,
    scanned: u8,
    pub(super) target: u16,
    sprites: [Sprite; 20],
    attr_count: u8,
    sprite: u8,
    column: u8,
    pub(super) masked: bool,
    last_x: bool,
    pixels: [u8; 320],
    /// The final display groups of the line on screen, moved aside when
    /// phase 3 of the next line starts (see `HELD`).
    held: [u8; HELD],
    holding: bool,
    shift: [u8; 8],
    pub(super) flags: u8,
    pub(super) previous_colour: u16,
    pub(super) pending_address: u8,
    pub(super) pending_dot: u16,
    pub(super) pending_pixels: u8,
    pub(super) dot_delay: u8,
    pub(super) dot: u16,
    pub(super) dot_pixels: u8,
}
pod_struct!(Pipeline {
    1=>line:u16 => 0..512,2=>scroll:[u16;2],3=>cells:[[Cell;2];2],4=>planes:[[u8;64];2],
    5=>sat:[[u8;4];80],6=>selected:[u8;20],7=>count:u8 => 0..21,8=>link:u8,9=>scanned:u8,
    10=>target:u16 => 0..512,11=>sprites:[Sprite;20],12=>attr_count:u8 => 0..21,13=>sprite:u8 => 0..21,
    14=>column:u8 => 0..4,15=>masked:bool,16=>last_x:bool,17=>pixels:[u8;320],18=>shift:[u8;8],
    19=>flags:u8,20=>dot:u16,21=>dot_pixels:u8 => 0..3,22=>running:bool,23=>transition:bool,24=>uncertain_sat:bool,25=>debug:u16,
    26=>held:[u8;24],27=>holding:bool,28=>window:[u8;2],29=>sliver_x:u16,
    30=>pending_dot:u16,31=>pending_pixels:u8 => 0..3,32=>dot_delay:u8 => 0..3,
    33=>previous_colour:u16,34=>pending_address:u8 => 0..128
});
/// Pixels of the current line still undisplayed when phase 3 of the next
/// line begins. The first `s` slot of the tail burst (H40 slot 175, H32 slot
/// 143) starts at display X = 301 / 237, so the groups at
/// 296–319 / 232–255 have not all been cleared yet. vdp.md § Sprites says
/// phase 3 composites into a buffer that phase 4 of the previous line has
/// already cleared, so those three groups are set aside for the display.
const HELD: usize = 24;
pub(super) const PICTURE_START: u16 = 0x01a;
impl Pipeline {
    pub(super) fn new(mut seed: u32) -> Self {
        let mut byte = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed.to_be_bytes()[0]
        };
        Self {
            line: 0,
            debug: 0,
            running: false,
            transition: false,
            uncertain_sat: false,
            window: [0; 2],
            sliver_x: u16::MAX,
            scroll: core::array::from_fn(|_| u16::from_le_bytes([byte(), byte()]) & 1023),
            cells: [[EMPTY; 2]; 2],
            planes: [[0; 64]; 2],
            sat: core::array::from_fn(|_| core::array::from_fn(|_| byte())),
            selected: [0; 20],
            count: 0,
            link: 0,
            scanned: 80,
            target: 0,
            sprites: [UNUSED; 20],
            attr_count: 0,
            sprite: 0,
            column: 0,
            masked: false,
            last_x: false,
            pixels: [0; 320],
            held: [0; HELD],
            holding: false,
            shift: [0; 8],
            flags: 0,
            dot: 0,
            dot_pixels: 0,
            previous_colour: 0,
            pending_address: 0,
            pending_dot: 0,
            pending_pixels: 0,
            dot_delay: 0,
        }
    }
}

pub use top_bus::HackId;

/// Independently selectable hypotheses, also used to report observed firings.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct VideoHacks(u32);

impl core::fmt::Debug for VideoHacks {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut ids = f.debug_set();
        let mut bits = self.0;
        while bits != 0 {
            ids.entry(&format_args!("HACK-{:04}", bits.trailing_zeros() + 1));
            bits &= bits - 1;
        }
        ids.finish()
    }
}

impl Default for VideoHacks {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl VideoHacks {
    pub const STRICT: Self = Self(0);
    /// Registry defaults for the discrete TI VDP.
    pub const TI_DEFAULT: Self = Self::STRICT.with(HackId::TiVdpAccessPhase, true);
    /// Registry defaults for video hypotheses.
    pub const DEFAULT: Self = Self::STRICT
        .with(HackId::DisplayTransition, true)
        .with(HackId::OddSatWrite, true)
        .with(HackId::DebugForcing, true)
        .with(HackId::DebugUnresolved, true)
        .with(HackId::NativeMode4Timing, true);
    /// Registry defaults for the PBC video profile.
    pub const PBC_DEFAULT: Self = Self::DEFAULT
        .with(HackId::NativeMode4Timing, false)
        .with(HackId::PbcMode4SlotPhase, true);

    #[must_use]
    pub const fn with(self, id: HackId, enabled: bool) -> Self {
        let bit = 1 << (id as u32 - 1);
        Self((self.0 & !bit) | ((enabled as u32) * bit))
    }
    #[must_use]
    pub const fn used(self, id: HackId) -> bool {
        self.0 & (1 << (id as u32 - 1)) != 0
    }
    pub(crate) const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// The original MD state and configuration fields use a 16-bit mask.
    ///
    /// # Panics
    /// Panics if a hypothesis requires a bit outside that format.
    #[must_use]
    pub const fn legacy_bits(self) -> u16 {
        assert!(
            self.0 <= u16::MAX as u32,
            "hack mask does not fit the MD state format"
        );
        let [lo, hi, ..] = self.0.to_le_bytes();
        u16::from_le_bytes([lo, hi])
    }

    fn require(self, enabled: Self) -> Result<(), RenderError> {
        let missing = Self(self.0 & !enabled.0);
        if missing == Self::STRICT {
            Ok(())
        } else {
            Err(RenderError::DisabledHacks(missing))
        }
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum RenderError {
    UnknownClock,
    DisabledHacks(VideoHacks),
    DmaCopyCd4Clear,
    Slot,
    LegacySchedule,
    UnsupportedPlaneSize,
    DebugMode,
    DebugWrite {
        selector: u8,
        word: u16,
        master: u8,
        pc: Option<u32>,
        required: VideoHacks,
    },
    PsgOverride(u16),
    PbcTransferBusy,
}

impl Ports {
    #[inline]
    fn tick_for(&mut self, sink: &mut impl DotSink, at: u64) {
        let before = sink.raster_before(&self.raster);
        self.tick_pixel();
        sink.ticked_from(&self.raster, at, before);
    }

    pub(super) fn sat_base(&self) -> u32 {
        let mask = if self.raster.width() == Width::H40 {
            0xfe
        } else {
            0xff
        };
        u32::from(self.raster.state.reg[5] & mask) << 9
    }
    pub(super) fn store_byte(&mut self, address: u32, data: u8) {
        let _ = self.vram.set(address as usize & 0xffff, data);
        self.cache_byte(address, data);
    }
    pub(super) fn cache_byte(&mut self, address: u32, data: u8) {
        let delta = address.wrapping_sub(self.sat_base());
        let limit = if self.raster.width() == Width::H32 {
            64
        } else {
            80
        };
        if delta / 8 < limit && delta & 7 < 4 {
            self.picture.sat[(delta / 8) as usize][(delta & 3) as usize] = data;
        }
    }
    fn word(&self, address: u32) -> u16 {
        let bytes = self.vram.bytes();
        if self.wide() {
            let byte = bytes[Self::remap(address)];
            return u16::from_le_bytes([byte, byte]);
        }
        let address = address as usize;
        u16::from_le_bytes([bytes[address & 0xffff], bytes[(address + 1) & 0xffff]])
    }
    fn height(&self) -> u16 {
        if self.raster.interlace() == 3 { 16 } else { 8 }
    }
    /// Sprite Y is 9 bits, and 10 in interlace mode 2 (vdp.md § Sprites).
    fn y_mask(&self) -> u16 {
        if self.height() == 16 { 1023 } else { 511 }
    }
    fn field_y(&self, line: u16) -> u16 {
        if self.height() == 16 {
            line * 2 + u16::from(self.raster.state.odd)
        } else {
            line
        }
    }
    pub(super) fn refresh_plane_size(&mut self) {
        let reg = self.raster.state.reg[16];
        let hsz = reg & 3;
        let stride = [32, 64, 32, 128][usize::from(hsz)];
        let vsz = u16::from((reg >> 4) & 3);
        let rows = if hsz == 2 {
            0
        } else {
            (vsz * 32 + 31) & (4096 / stride - 1)
        };
        let legal = matches!(reg, 0 | 1 | 3 | 0x10 | 0x11 | 0x30);
        let mode5_64k = self.raster.state.reg[1] & 0x84 == 4;
        self.plane_size = (legal || (mode5_64k && reg & !0x33 == 0)).then_some((stride, rows));
    }
    fn names(&mut self, plane: usize, group: u16, dimensions: (u16, u16)) {
        let r = &self.raster.state.reg;
        let (w, row_mask) = dimensions;

        let height = self.height();
        let start = (i16::from_ne_bytes(group.to_ne_bytes()) - 1) * 16;
        let [horizontal, vertical] = self.picture.window;
        let by_column =
            group != 0 && ((group > u16::from(horizontal & 31)) == (horizontal & 128 != 0));
        let by_row =
            (((self.picture.line >> 3) & 31) < u16::from(vertical & 31)) != (vertical & 128 != 0);
        let window = plane == 0 && (by_column || by_row);
        if plane == 0
            && !window
            && horizontal & 128 == 0
            && group > 1
            && group == u16::from(horizontal & 31) + 1
        {
            self.picture.sliver_x = (group - 1) * 16;
        }
        let scroll = if window {
            0
        } else {
            self.picture.scroll[plane]
        };
        let col = if r[11] & 4 != 0 {
            group.saturating_sub(1)
        } else {
            0
        };
        let vi = usize::from(col) * 4 + plane * 2;
        let vs = if window || (group == 0 && r[11] & 4 != 0 && self.raster.width() == Width::H32) {
            0
        } else {
            u16::from_be_bytes([self.vsram.bytes()[vi], self.vsram.bytes()[vi + 1]]) & 1023
        };
        let y = self.field_y(self.picture.line) + vs;
        let base = if window {
            let mask = if self.raster.width() == Width::H40 {
                0x3c
            } else {
                0x3e
            };
            u32::from(r[3] & (mask | 0x40)) << 10
        } else if plane == 0 {
            u32::from(r[2] & 0x78) << 10
        } else {
            u32::from(r[4] & 15) << 13
        };
        let stride = if window {
            if self.raster.width() == Width::H40 {
                64
            } else {
                32
            }
        } else {
            w
        };
        for tile in 0..2 {
            let source =
                start.wrapping_sub(i16::from_ne_bytes((scroll & 0x3f0).to_ne_bytes())) + tile * 8;
            let col = (u16::from_ne_bytes(source.to_ne_bytes()) / 8) & (stride - 1);
            let row = (y / height) & (if window { 31 } else { row_mask });
            let attr = self.word(base | (2 * u32::from(row * stride + col)));
            self.picture.cells[plane][usize::from(u16::from_ne_bytes(tile.to_ne_bytes()))] = Cell {
                attr,
                row: (y % height).to_le_bytes()[0],
                x: start + tile * 8 + i16::from_ne_bytes((scroll & 15).to_ne_bytes()),
                window,
            };
        }
    }
    fn pattern<T: LayerSink>(
        &self,
        tile: u16,
        upper_bank: bool,
        attr: u16,
        row: u8,
        tap: &mut T,
        record: impl FnOnce(u32) -> Fetch,
    ) -> [u8; 8] {
        let height = self.height();
        let size = height * 4;
        let base =
            u32::from(tile.wrapping_mul(size)) | (u32::from(self.wide() && upper_bank) << 16);
        let row = if attr & 0x1000 != 0 {
            height - 1 - u16::from(row) % height
        } else {
            u16::from(row) % height
        };
        if T::ENABLED {
            if self.wide() {
                let mut bytes = [0; 64];
                let tile = &mut bytes[..usize::from(size)];
                for (pair, offset) in tile
                    .chunks_exact_mut(2)
                    .zip((0..u32::from(size)).step_by(2))
                {
                    pair.copy_from_slice(&self.word(base + offset).to_le_bytes());
                }
                tap.fetch(record(base), tile);
            } else {
                tap.fetch(
                    record(base),
                    &self.vram.bytes()[base as usize..base as usize + usize::from(size)],
                );
            }
        }
        let address = base + u32::from(row) * 4;
        let bits = u32::from(self.word(address)) << 16 | u32::from(self.word(address + 2));
        let palette = (attr >> 9).to_le_bytes()[0] & 0x70;
        // Spread the eight packed nibbles into eight byte lanes, then
        // apply the row's palette/priority to every lane in one operation.
        let mut lanes = u64::from(bits);
        lanes = (lanes | lanes << 16) & 0x0000_ffff_0000_ffff;
        lanes = (lanes | lanes << 8) & 0x00ff_00ff_00ff_00ff;
        lanes = (lanes | lanes << 4) & 0x0f0f_0f0f_0f0f_0f0f;
        lanes |= u64::from_ne_bytes([palette; 8]);
        if attr & 0x800 == 0 {
            lanes.to_be_bytes()
        } else {
            lanes.to_le_bytes()
        }
    }
    fn plane_row<T: LayerSink>(&mut self, plane: usize, slot: u16, tap: &mut T) {
        let cell = self.picture.cells[plane][usize::from((slot + 1) % 2)];
        let layer = if cell.window {
            Layer::Window
        } else if plane == 0 {
            Layer::PlaneA
        } else {
            Layer::PlaneB
        };
        let bank_mask = if plane == 0 { 1 } else { 0x11 };
        let upper_bank = self.raster.state.reg[14] & bank_mask == bank_mask;
        let pixels = self.pattern(
            cell.attr & 2047,
            upper_bank,
            cell.attr,
            cell.row,
            tap,
            |pattern| Fetch {
                layer,
                line: self.picture.line,
                slot,
                x: cell.x,
                pattern,
                row: cell.row,
                attributes: cell.attr,
                masked: false,
            },
        );
        let boundary = usize::from(self.picture.sliver_x);
        let fine = usize::from(self.picture.scroll[0] & 15);
        let start = usize::from(u16::from_ne_bytes(cell.x.to_ne_bytes()));
        let offset = start & 63;
        if offset <= 56
            && (plane != 0 || start + 8 <= boundary + 16 || start >= boundary + 16 + fine)
        {
            self.picture.planes[plane][offset..offset + 8].copy_from_slice(&pixels);
            return;
        }
        // Repeat the end of this group into the gap left by the window.
        for (i, pixel) in pixels.into_iter().enumerate() {
            let x = start + i;
            self.picture.planes[plane][x & 63] = pixel;
            if plane == 0 && (boundary + 16..boundary + 16 + fine).contains(&x) {
                self.picture.planes[plane][(x - 16) & 63] = pixel;
            }
        }
    }
    fn sprite_y_row(&self, line: u16, y: u16) -> u16 {
        let bias = if self.height() == 16 { 256 } else { 128 };
        (self.field_y(line) + bias).wrapping_sub(y) & self.y_mask()
    }
    fn scan(&mut self, cap: u8) {
        for _ in 0..2 {
            let index = usize::from(self.picture.link);
            if self.picture.scanned >= cap * 4 || index >= 80 {
                break;
            }
            let [yl, yh, link, size] = self.picture.sat[index];
            let y = u16::from_le_bytes([yl, yh]) & self.y_mask();
            let row = self.sprite_y_row(self.picture.target, y);
            if row < self.height() * u16::from(1 + (size & 3)) {
                if self.picture.count == cap {
                    self.picture.flags |= 0x40;
                } else if self.picture.count < cap {
                    self.picture.selected[usize::from(self.picture.count)] = self.picture.link;
                    self.picture.count += 1;
                }
            }
            self.picture.scanned += 1;
            self.picture.link = if link.trailing_zeros() >= 7 {
                255
            } else {
                link & 127
            };
        }
    }
    fn sprite_attr(&mut self, slot: u16) {
        let i = ((slot - 18) / 8).to_le_bytes()[0];
        if i != self.picture.attr_count || i >= self.picture.count {
            return;
        }
        let index = self.picture.selected[usize::from(i)];
        let Some(&[yl, yh, _, size]) = self.picture.sat.get(usize::from(index)) else {
            return;
        };
        let alias = if self.raster.width() == Width::H32 {
            index & 63
        } else {
            index
        };
        let addr = self.sat_base() + u32::from(alias) * 8;
        let y = u16::from_le_bytes([yl, yh]) & self.y_mask();
        let row = self.sprite_y_row((self.picture.line + 1) & 511, y);
        self.picture.sprites[usize::from(i)] = Sprite {
            attr: self.word(addr + 4),
            x: self.word(addr + 6) & 511,
            row: (row % (self.height() * 4)).to_le_bytes()[0],
            index,
            width: 1 + ((size >> 2) & 3),
            height: 1 + (size & 3),
        };
        self.picture.attr_count += 1;
    }
    #[inline]
    fn sprite_row<T: LayerSink>(&mut self, slot: u16, tap: &mut T) {
        let s = if self.picture.sprite < self.picture.attr_count {
            self.picture.sprites[usize::from(self.picture.sprite)]
        } else {
            UNUSED
        };
        self.picture.masked |= self.picture.last_x && s.x == 0;
        self.picture.last_x = s.x != 0;
        if self.picture.sprite >= self.picture.attr_count {
            return;
        }
        let height = self.height().to_le_bytes()[0];
        let column = self.picture.column;
        let tile_x = if s.attr & 0x800 != 0 {
            s.width.wrapping_sub(1 + column)
        } else {
            column
        };
        let tile_y = s.row / height;
        let tile_y = if s.attr & 0x1000 != 0 {
            match s.height {
                2 => tile_y ^ 1,
                3 => [2, 1, 0, 3][usize::from(tile_y & 3)],
                4 => tile_y ^ 3,
                _ => tile_y,
            }
        } else {
            tile_y
        };
        let tile = (s.attr & 2047) + u16::from(tile_x) * u16::from(s.height) + u16::from(tile_y);
        let x = i16::from_ne_bytes(s.x.to_ne_bytes()) - 128 + i16::from(column) * 8;
        let pixels = self.pattern(
            tile & 2047,
            self.raster.state.reg[6] & 32 != 0,
            s.attr,
            s.row % height,
            tap,
            |pattern| Fetch {
                layer: Layer::Sprite(s.index),
                slot,
                line: if slot >= 143 {
                    (self.picture.line + 1) & 511
                } else {
                    self.picture.line
                },
                x,
                pattern,
                row: s.row % height,
                attributes: s.attr,
                masked: self.picture.masked,
            },
        );
        if !self.picture.masked && self.picture.debug & 0x2000 == 0 {
            for (i, color) in pixels.into_iter().enumerate() {
                if let Some(old) = usize::try_from(i32::from(x) + i32::from(i.to_le_bytes()[0]))
                    .ok()
                    .and_then(|n| self.picture.pixels.get_mut(n))
                {
                    if color & 15 != 0 {
                        if old.trailing_zeros() >= 4 {
                            *old = color;
                        } else {
                            self.picture.flags |= 0x20;
                        }
                    }
                }
            }
        }
        self.picture.column += 1;
        if self.picture.column >= s.width {
            self.picture.column = 0;
            self.picture.sprite += 1;
        }
    }
    /// Service a composition-supplied slot, including DMA and FIFO.
    /// # Errors
    /// Returns before consuming an unsupported schedule or address mode.
    pub fn render_slot<T: LayerSink>(
        &mut self,
        slot: u16,
        tap: &mut T,
        read: impl FnOnce(u32) -> Option<u16>,
    ) -> Result<(), RenderError> {
        if self.raster.mode4() {
            self.native_mode4_hypothesis(VideoHacks::STRICT)?;
        }
        let line = if slot == 0 {
            self.raster.state.v
        } else {
            self.picture.line
        };
        self.fixed_hypothesis()
            .union(self.dynamic_hypothesis(Some(slot), self.vblank_range().contains(&line)))
            .require(VideoHacks::STRICT)?;
        self.service_render_slot(slot, tap, read)
    }
    #[inline]
    fn service_render_slot<T: LayerSink>(
        &mut self,
        slot: u16,
        tap: &mut T,
        read: impl FnOnce(u32) -> Option<u16>,
    ) -> Result<(), RenderError> {
        let w = self.raster.width();
        let line = if slot == 0 {
            self.raster.line_at(self.raster.state.v)
        } else {
            self.line_schedule
        };
        if self.raster.state.reg[1] & 4 == 0 && self.raster.state.reg[1] & 64 != 0 {
            return Err(RenderError::LegacySchedule);
        }
        let line = w.schedule_column(slot, line);
        let access = w.access(slot, line).ok_or(RenderError::Slot)?;
        self.fetch_slot::<true, _>(slot, w, line, access, tap)?;
        self.service_bus_slot(access, read);
        Ok(())
    }

    #[inline]
    fn fetch_slot<const EVENTS: bool, T: LayerSink>(
        &mut self,
        slot: u16,
        w: Width,
        line: Line,
        access: Access,
        tap: &mut T,
    ) -> Result<(), RenderError> {
        if matches!(access, Access::NameA | Access::NameB) {
            // SPEC-QUESTION: U-0105. Reject an unmodelled extended size before any scan
            // or bus side effects, so the slot can be retried.
            let size = self.plane_size.ok_or(RenderError::UnsupportedPlaneSize)?;
            if access == Access::NameA {
                self.names(0, (slot - 5) / 8, size);
            } else {
                self.names(1, (slot - 9) / 8, size);
            }
        }
        if EVENTS {
            let (tail, cap, hole) = if w == Width::H40 {
                (175, 20, 198)
            } else {
                (143, 16, 157)
            };
            if slot <= 13 || slot >= tail {
                self.line_events(slot, w, tail, line);
                if self.picture.debug & 0x4000 == 0
                    && line == Line::Active
                    && slot != hole
                    && (slot >= tail + 6 || slot < if w == Width::H40 { 12 } else { 11 })
                {
                    self.scan(cap);
                }
            }
        }
        match access {
            Access::HScroll => {
                let r = &self.raster.state.reg;
                let line = self.picture.line & [0, 7, 248, 255][usize::from(r[11] & 3)];
                let addr = (u32::from(r[13] & 127) << 10) + u32::from(line) * 4;
                self.picture.scroll = [self.word(addr) & 1023, self.word(addr + 2) & 1023];
            }
            Access::PatternA => self.plane_row(0, slot, tap),
            Access::PatternB => self.plane_row(1, slot, tap),
            Access::SpriteAttributes if self.picture.debug & 0x1000 == 0 => self.sprite_attr(slot),
            Access::SpritePattern => self.sprite_row(slot, tap),
            _ => (),
        }
        Ok(())
    }
    /// Line-boundary latches: the H slot starts the line, slot 13 the
    /// attribute fetch, the tail burst phase 3, and tail + 6 phase 1.
    #[inline]
    fn line_events(&mut self, slot: u16, w: Width, tail: u16, line: Line) {
        if slot == 0 {
            self.picture.transition = false;
            self.picture.line = self.raster.state.v;
            self.refresh_line();
            self.picture.holding = false;
            self.picture.sliver_x = u16::MAX;
        }
        if slot == 13 && line == Line::Active && self.picture.debug & 0x1000 == 0 {
            self.picture.attr_count = 0;
        }
        if slot == tail {
            self.picture.sprite = 0;
            self.picture.column = 0;
            self.picture.masked = false;
            self.hold_tail(w);
        }
        if slot == tail + 6 && self.picture.debug & 0x4000 == 0 {
            self.picture.link = 0;
            self.picture.count = 0;
            self.picture.scanned = 0;
            self.picture.target = (self.picture.line + 2) & 511;
        }
    }
    pub(super) fn refresh_line(&mut self) {
        let line = self.picture.line;
        self.line_schedule = self.raster.line_at(line);
        self.line_program = self.raster.width().program(self.line_schedule);
        self.line_active = self.raster.state.reg[1] & 64 != 0 && self.raster.picture_active(line);
    }
    fn vblank_range(&self) -> core::ops::Range<u16> {
        match (self.raster.config.region, self.raster.active_lines()) {
            (Region::Ntsc, 224) => 232..501,
            (Region::Pal, 224) => 256..474,
            (Region::Pal, _) => 264..482,
            // NTSC V30 never vertically blanks the DAC.
            _ => 0..0,
        }
    }
    fn fixed_hypothesis(&self) -> VideoHacks {
        VideoHacks::STRICT
            .with(HackId::DebugForcing, self.picture.debug & 0x1c0 != 0)
            .with(HackId::DebugUnresolved, self.picture.debug & 0x803f != 0)
    }
    #[inline]
    fn dynamic_hypothesis(&self, slot: Option<u16>, blank: bool) -> VideoHacks {
        VideoHacks::STRICT
            .with(
                HackId::DisplayTransition,
                self.picture.transition && slot != Some(0) && !blank,
            )
            .with(HackId::OddSatWrite, self.picture.uncertain_sat)
    }
    #[must_use]
    pub fn debug_subset_supported(&self) -> bool {
        self.raster.state.reg[1] & 0x84 == 4
    }

    #[must_use]
    pub const fn debug_word(&self) -> u16 {
        self.picture.debug
    }

    /// MD1 debug word at $C0001C. Bits 6–8 force layers and bits 12–14
    /// freeze sprite storage. Bit 6 alone does not change slot ownership.
    /// # Errors
    /// Reports unresolved effects outside the Mode 5 / 64 KiB profile.
    pub fn write_debug(&mut self, word: u16) -> Result<(), RenderError> {
        if word & 0x803f != 0 && !self.debug_subset_supported() {
            return Err(RenderError::DebugMode);
        }
        if (self.picture.debug ^ word) & 0x71c0 != 0 {
            self.picture.transition |= self.picture.running;
        }
        self.picture.debug = word;
        self.refresh_sample_plan();
        Ok(())
    }
    /// Use this control-port entry when recording mid-line composition changes.
    pub fn write_control_observed<T: LayerSink>(&mut self, word: u16, tap: &mut T) -> Control {
        let event = self.write_control(word);
        if T::ENABLED && event == Control::Register {
            tap.state(self.position(), &self.raster.state.reg, self.cram.bytes());
        }
        event
    }
    fn position(&self) -> Position {
        Position {
            line: self.picture.line,
            h: self.raster.state.h,
        }
    }
    /// Emit one raster dot, servicing its memory slot before palette selection.
    /// The composition timestamps this sample at its start. A returned hack ID
    /// is an observation for the machine's runtime hack log.
    /// # Errors
    /// Unknown clocks, slot phases or memory maps require a model decision.
    pub fn step_video<T: LayerSink>(
        &mut self,
        hack: VideoHacks,
        tap: &mut T,
        read: impl FnOnce(u32) -> Option<u16>,
    ) -> Result<VideoDot, RenderError> {
        if self.raster.mode4() {
            let required = self.native_mode4_hypothesis(hack)?;
            let dot = self.native_mode4_dot(required, tap, read);
            self.tick_pixel();
            return Ok(dot);
        }
        let plan = self.dot_plan()?;
        let dot = self.dot(&plan, hack, tap, read)?;
        self.tick_pixel();
        Ok(dot)
    }

    /// Clock and sample every dot that starts before `until`: for each, the
    /// counters advance to it, its memory slot is serviced and its DAC code
    /// is taken, without advancing to the next edge. `next` is the start of
    /// the first dot. The dot at instant zero is sampled without a tick, as
    /// power-on leaves the counters on it. During disabled legacy-mode boot
    /// only the inactive schedule is needed.
    ///
    /// The register plan is rebuilt at the writes that change it and on
    /// restore. Each run uses one plan; the composition performs CPU
    /// port accesses between calls. The sink sees every dot at its own start,
    /// in order.
    /// # Errors
    /// Returns the first unsupported rendering mode or disabled hypothesis.
    /// The failing dot has been ticked and is not delivered.
    // Keep the dot loop together when plain and profiled sinks are both
    // instantiated. Inlining it into the caller outlines its pixel helpers.
    #[inline(never)]
    pub fn sample_dots<S: DotSink>(
        &mut self,
        hack: VideoHacks,
        next: u64,
        until: u64,
        sink: &mut S,
    ) -> Result<(), RenderError> {
        if self.raster.mode4() {
            return self.sample_native_mode4(hack, next, until, sink);
        }
        if sink.wants_palette() {
            return self.sample_palette_dots(hack, next, until, sink);
        }
        if sink.wants_md_transparency() {
            self.sample_spans::<true, S>(hack, next, until, sink)
        } else {
            self.sample_spans::<false, S>(hack, next, until, sink)
        }
    }

    fn sample_spans<const MUX: bool, S: DotSink>(
        &mut self,
        hack: VideoHacks,
        mut next: u64,
        until: u64,
        sink: &mut S,
    ) -> Result<(), RenderError> {
        let plan = self.sample_plan.clone();
        while next < until {
            if next != 0 {
                self.tick_for(sink, next);
            }
            let plan = plan.as_ref().map_err(|e| *e)?;
            let h = self.raster.state.h;
            let x = h.wrapping_sub(PICTURE_START);
            let period = u64::from(plan.timing.picture_period);
            // Inside this interval H advances linearly, with no window latch,
            // V increment, sprite scan, tail hold or phase-3 sprite writes.
            let group = x % 8 == 0 && x < plan.timing.width - 32 && until - next > 7 * period;
            if S::SPANS
                && hack == VideoHacks::DEFAULT
                && (until - next > period || sink.wants_codes())
                && (4..PICTURE_START + plan.timing.width - 32).contains(&h)
                && let Some(size) = self.plane_size
            {
                let mut left = PICTURE_START + plan.timing.width - 32 - h;
                if sink.wants_codes()
                    && self.line_active
                    && self.picture.debug == 0
                    && self.group_palette_stable()
                {
                    if x < plan.timing.width - 32 {
                        let clocks = until - next - 1;
                        let budget = 1 + if period == 24 {
                            clocks / 24
                        } else {
                            clocks / 30
                        };
                        let count = if group {
                            let groups = (left / 8)
                                .min(4)
                                .min(u16::try_from(budget / 8).unwrap_or(4));
                            self.sample_groups::<MUX, _>(plan, next, groups, size, sink)?;
                            groups * 8
                        } else {
                            let count = (8 - x % 8).min(u16::try_from(budget).unwrap_or(8));
                            self.sample_edge::<MUX, _>(plan, next, count, size, sink)?;
                            count
                        };
                        next = next.saturating_add(u64::from(count) * period);
                        continue;
                    }
                    left = left.min(PICTURE_START - h);
                }
                if until - next > period {
                    let budget = (until - next - 1).min(31 * period);
                    let count = if period == 24 {
                        budget / 24
                    } else {
                        budget / 30
                    } + 1;
                    let count = usize::from(left).min(usize::try_from(count).unwrap_or(32));
                    self.sample_interior::<MUX, _>(plan, next, count, sink)?;
                    next = next.saturating_add(count as u64 * period);
                    continue;
                }
            }
            if S::SPANS && hack == VideoHacks::DEFAULT && self.plane_size.is_some() {
                let (limit, clocks) = plan.timing.tail_runs[usize::from(h)];
                if limit > 1 && until - next > u64::from(clocks) {
                    let count = limit.min(
                        u8::try_from(1 + (until - next - 1) / u64::from(clocks)).unwrap_or(u8::MAX),
                    );
                    self.sample_tail::<MUX, _>(plan, next, usize::from(count), clocks, sink)?;
                    next = next.saturating_add(u64::from(count) * u64::from(clocks));
                    continue;
                }
            }
            if group
                && self.count == 0
                && !self.prefetch
                && self.dma.phase == super::DmaPhase::Idle
                && self.dma.startup == 0
                && self.picture.dot_delay == 0
                && self.picture.dot_pixels == 0
                && self.picture.debug == 0
                && let Some(size) = self.plane_size
            {
                self.sample_tile::<MUX, _>(plan, hack, next, x, size, sink)?;
                next = next.saturating_add(8 * period);
            } else {
                #[cfg(feature = "span-coverage")]
                crate::span_coverage::record(|hits| hits.scalar += 1);
                let dot = self.dot_with_mux::<MUX, _>(plan, hack, &mut (), |address| {
                    sink.source(address, next)
                })?;
                if S::BACKDROP {
                    sink.backdrop(self.ld_backdrop(dot.code));
                }
                self.observe_backdrop(sink, core::slice::from_ref(&dot.code));
                sink.dot(next, &dot);
                next = next.saturating_add(u64::from(dot.period));
            }
        }
        Ok(())
    }

    #[cold]
    fn sample_native_mode4(
        &mut self,
        hacks: VideoHacks,
        mut next: u64,
        until: u64,
        sink: &mut impl DotSink,
    ) -> Result<(), RenderError> {
        if next >= until {
            return Ok(());
        }
        if next != 0 {
            self.tick_for(sink, next);
        }
        let required = self.native_mode4_hypothesis(hacks)?;
        loop {
            self.native_mode4_slot(|address| sink.source(address, next));
            self.emit_mode4_dot(next, required, sink);
            next = next.saturating_add(u64::from(super::pbc::DOT_TICKS));
            if next >= until {
                return Ok(());
            }
            self.tick_for(sink, next);
        }
    }

    pub(crate) fn native_mode4_hypothesis(
        &self,
        hacks: VideoHacks,
    ) -> Result<VideoHacks, RenderError> {
        if self.picture.debug != 0 {
            return Err(RenderError::DebugMode);
        }
        let required = VideoHacks::STRICT.with(HackId::NativeMode4Timing, true);
        required.require(hacks)?;
        Ok(required)
    }

    pub(crate) fn native_mode4_dot<T: LayerSink>(
        &mut self,
        required: VideoHacks,
        tap: &mut T,
        read: impl FnOnce(u32) -> Option<u16>,
    ) -> VideoDot {
        self.native_mode4_slot(read);
        let (dot, _, _) = self.mode4_output(required);
        if T::ENABLED {
            tap.native(
                Position {
                    line: dot.line,
                    h: self.raster.state.h,
                },
                dot.code,
            );
        }
        dot
    }

    // Full palette attribution also reports gain and the winning layer.
    fn sample_palette_dots<S: DotSink>(
        &mut self,
        hack: VideoHacks,
        mut next: u64,
        until: u64,
        sink: &mut S,
    ) -> Result<(), RenderError> {
        let plan = self.sample_plan.clone();
        while next < until {
            if next != 0 {
                self.tick_for(sink, next);
            }
            let plan = plan.as_ref().map_err(|e| *e)?;
            let dot = self.dot(plan, hack, &mut (), |address| sink.source(address, next))?;
            if S::BACKDROP {
                sink.backdrop(self.ld_backdrop(dot.code));
            }
            sink.palette(self.palette_attribution(dot.code));
            self.observe_backdrop(sink, core::slice::from_ref(&dot.code));
            sink.dot(next, &dot);
            next = next.saturating_add(u64::from(dot.period));
        }
        Ok(())
    }

    pub(super) fn pbc_render_mode5(
        &mut self,
        at: u64,
        hacks: VideoHacks,
        sink: &mut impl DotSink,
    ) -> Result<(), RenderError> {
        let plan = self.dot_plan()?;
        let dot = self.dot(&plan, hacks, &mut (), |_| None)?;
        sink.palette(self.palette_attribution(dot.code));
        self.observe_backdrop(sink, core::slice::from_ref(&dot.code));
        sink.dot(at, &dot);
        Ok(())
    }

    pub(super) fn emit_mode4_dot<S: DotSink>(&mut self, at: u64, hack: VideoHacks, sink: &mut S) {
        let (mut dot, palette, different) = self.mode4_output(hack);
        if S::BACKDROP {
            sink.backdrop(palette.0 & 256 != 0);
        }
        sink.palette(palette);
        if sink.wants_md_transparency() && palette.0 & 0x20f == 0x200 {
            dot.code.0 |= PixelCode::MD_TRANSPARENT;
        }
        if different && sink.wants_backdrop() {
            sink.non_backdrop();
        }
        sink.dot(at, &dot);
    }

    fn mode4_output(&mut self, hack: VideoHacks) -> (VideoDot, PixelCode, bool) {
        use super::pbc::{self, HEIGHT};
        let s = &self.raster.state;
        let region = self.raster.config.region;
        let line = self.mode4_output_line();
        let h = s.h;
        let x = h.wrapping_sub(PICTURE_START);
        let mode4 = self.raster.mode4();
        let physical = pbc::physical_row(region, line);
        let blank = !mode4
            || crate::sms::vertical_blank(HEIGHT, region == crate::Region::Pal).contains(&physical)
            || h < H32_TIMING.border_start
            || h >= PICTURE_START + 256 + 14;
        let backdrop = crate::sms::render::backdrop_index(&s.reg);
        let active =
            line < HEIGHT && x < 256 && s.reg[1] & 0x40 != 0 && (x >= 8 || s.reg[0] & 0x20 == 0);
        let (code, palette, different) = if blank {
            (PixelCode(1 << 18), PixelCode(0), false)
        } else {
            let index = active.then(|| self.mode4_pixel(x));
            let winner = index.unwrap_or(backdrop);
            let colour = self.mode4_colour(winner);
            (
                PixelCode(PixelCode::MD_MODE4 | u32::from(colour)),
                attributed_palette(winner, 0, index.is_none()),
                colour != self.mode4_colour(backdrop),
            )
        };
        (
            VideoDot {
                code,
                line,
                period: pbc::DOT_TICKS,
                hack,
            },
            palette,
            different,
        )
    }

    fn mode4_colour(&self, index: u8) -> u16 {
        let word = self.palette[usize::from(index)];
        if self.pbc.is_some() {
            // Compatibility byte writes already expand RGB222 into the DAC lanes.
            word
        } else {
            // Native CRAM word layout bbg-grr- (MD VDP spec, Mode 4).
            (word & 6) | ((word & 8) << 2) | ((word & 0x20) << 1) | ((word & 0xc0) << 3)
        }
    }

    // crates/top-core/src/mld/video.rs note 5: CRAM dots and generated fill key as backdrop.
    // No DAC signal has no marker.
    fn ld_backdrop(&self, code: PixelCode) -> bool {
        code.0 & (1 << 18) == 0
            && (self.picture.dot_pixels != 0 || self.palette_attribution(code).0 & 256 != 0)
    }

    /// Low six bits: CRAM index; 6–7: gain; 8: backdrop; 9: valid.
    /// Blanking and bus-driven CRAM dots have no palette winner.
    fn palette_attribution(&self, code: PixelCode) -> PixelCode {
        if code.0 & (1 << 18) != 0 || self.picture.dot_pixels != 0 {
            return PixelCode(0);
        }
        let x = self.raster.state.h.wrapping_sub(PICTURE_START);
        let active = x < self.raster.width().pixels() && self.line_active;
        let (index, gain) = self.colour_index(x, active);
        let backdrop = if active && !(x < 8 && self.raster.state.reg[0] & 32 != 0) {
            let lane = usize::from(x);
            let plane_a = self.picture.planes[0][lane & 63];
            let plane_b = self.picture.planes[1][lane & 63];
            let sprite = self.picture.shift[lane & 7];
            backdrop_wins(plane_a, plane_b, sprite, self.raster.state.reg[12] & 8 != 0)
        } else {
            true
        };
        attributed_palette(index, gain, backdrop)
    }

    #[inline]
    fn group_palette_stable(&self) -> bool {
        self.dma.phase == super::DmaPhase::Idle
            && self.picture.dot_delay == 0
            && self.picture.dot_pixels == 0
            && self.fifo[..usize::from(self.count)]
                .iter()
                .all(|entry| entry.code & 15 != 3)
    }

    fn sample_tail<const MUX: bool, S: DotSink>(
        &mut self,
        plan: &DotPlan,
        at: u64,
        count: usize,
        period: u16,
        sink: &mut S,
    ) -> Result<(), RenderError> {
        #[cfg(feature = "span-coverage")]
        crate::span_coverage::record(|hits| hits.tail += 1);
        let program = self.line_program;
        let width = self.raster.width();
        let (tail, cap) = if width == Width::H40 {
            (175, 20)
        } else {
            (143, 16)
        };
        let line = self.picture.line;
        let blank = plan.vblank.contains(&line);
        let output = sink.wants_codes();
        let mut codes = [PixelCode(1 << 18); 32];
        let mut observed = plan.hypothesis.union(self.dynamic_hypothesis(None, blank));
        for (i, code) in codes[..count].iter_mut().enumerate() {
            if i != 0 {
                self.raster.state.h += 1;
                self.tick_dac();
            }
            if i + 1 == count {
                observed = observed.union(self.dynamic_hypothesis(None, blank));
            }
            let h = self.raster.state.h;
            let slot = plan.timing.dots[usize::from(h)].0;
            if slot != NO_SLOT {
                let op = program[usize::from(slot)];
                if op.latch {
                    #[cfg(feature = "span-coverage")]
                    crate::span_coverage::record(|hits| hits.tail_latch += 1);
                    self.line_events(slot, width, tail, op.column);
                }
                if op.scan && self.picture.debug & 0x4000 == 0 {
                    #[cfg(feature = "span-coverage")]
                    crate::span_coverage::record(|hits| hits.tail_scan += 1);
                    self.scan(cap);
                }
                self.fetch_slot::<false, _>(slot, width, op.column, op.access, &mut ())?;
                self.service_bus_slot(op.access, |addr| {
                    sink.source(addr, at.saturating_add(i as u64 * u64::from(period)))
                });
            }
            // Tail sprite pattern fetches and shifts share the same buffer.
            if h < PICTURE_START + plan.timing.width + 14
                && (output || h < PICTURE_START + plan.timing.width)
            {
                *code = self.pixel::<MUX>(plan);
                self.observe_backdrop(sink, core::slice::from_ref(code));
            }
            if S::BACKDROP && output {
                sink.backdrop(self.ld_backdrop(*code));
            }
        }
        self.picture.running = true;
        sink.span(
            at,
            line,
            period,
            observed,
            count,
            &codes[..if output { count } else { 0 }],
        );
        Ok(())
    }

    /// Before the tail the line schedule stays in one column, and no
    /// interrupt or hold release can precede the next possible source beat.
    /// A full FIFO needs an external destination slot first. With space,
    /// even a plane fetch can take the source beat.
    pub(super) fn bus_dma_distance(&self) -> Option<(u64, u64)> {
        let plan = self.sample_plan.as_ref().ok()?;
        let h = self.raster.state.h;
        if !(3..PICTURE_START + plan.timing.width - 32).contains(&h) {
            return None;
        }
        let distance =
            if self.count == 4 && matches!(self.line_schedule, Line::Active | Line::LastActive) {
                plan.timing.next_external[usize::from(h)]
            } else {
                1 + (h & 1) as u8
            };
        #[cfg(feature = "span-coverage")]
        if distance > 1 {
            crate::span_coverage::record(|hits| {
                if self.count == 4 && distance > 2 {
                    hits.dma_full += 1;
                } else if self.count < 4 {
                    hits.dma_space += 1;
                }
            });
        }
        Some((
            u64::from(distance),
            u64::from(plan.timing.picture_period / 3),
        ))
    }

    /// One constant-period run before the window latch, HINT and sprite tail.
    /// Slots remain interleaved with pixels: CRAM writes can change both the
    /// palette and the delayed DAC dot, and a pattern fetch can change a plane.
    #[allow(clippy::too_many_lines)] // Keep the VDP slot, pixel and optional winner in the same loop.
    fn sample_interior<const MUX: bool, S: DotSink>(
        &mut self,
        plan: &DotPlan,
        at: u64,
        count: usize,
        sink: &mut S,
    ) -> Result<(), RenderError> {
        let line = self.picture.line;
        let blank = plan.vblank.contains(&line);
        let period = plan.timing.picture_period;
        let output = sink.wants_codes();
        let first = self.raster.state.h;
        let last = first + u16::try_from(count - 1).expect("span fits in H");
        let blank_run = blank || last < plan.timing.border_start;
        let border_run = !blank_run
            && first >= plan.timing.border_start
            && (!self.line_active || last < PICTURE_START)
            && self.picture.debug == 0
            && self.picture.dot_pixels == 0
            && self.picture.dot_delay == 0
            && self.count == 0
            && !self.bus_request();
        #[cfg(feature = "span-coverage")]
        crate::span_coverage::record(|hits| {
            hits.with_output += u64::from(output);
            hits.without_output += u64::from(!output);
            hits.short += u64::from(count < 8);
            hits.blank += u64::from(blank_run && output);
            hits.border += u64::from(border_run && output);
            hits.queued += u64::from(self.count != 0);
        });
        let fill = if output && border_run {
            self.palette_code::<MUX>(self.raster.state.reg[7] & 63, 0)
        } else {
            PixelCode(1 << 18)
        };
        let mut codes = [fill; 32];
        let mut observed = plan.hypothesis.union(self.dynamic_hypothesis(None, blank));
        let pixels = output && !blank_run && !border_run;
        if S::BACKDROP && output && !pixels {
            for _ in 0..count {
                sink.backdrop(border_run);
            }
        }
        // An interior slot can fetch sprite attributes, but cannot write the
        // sprite pixel buffer. When the mixer is idle, visit only load/clear
        // positions, independently of plane fetches.
        if !pixels && (self.line_active || (line == 511 && self.raster.state.reg[1] & 64 != 0)) {
            let start = first.max(PICTURE_START) - PICTURE_START;
            let end = last.saturating_sub(PICTURE_START);
            if last >= PICTURE_START {
                for group in (start & !7..=end).step_by(8) {
                    if group >= start {
                        self.shift_sprites(usize::from(group), usize::from(plan.timing.width));
                    }
                    if (start..=end).contains(&(group + 6)) {
                        self.shift_sprites(usize::from(group + 6), usize::from(plan.timing.width));
                    }
                }
            }
        }
        let quiet_bus = self.count == 0
            && !self.prefetch
            && self.dma.phase == super::DmaPhase::Idle
            && self.dma.startup == 0;
        let width = self.raster.width();
        let program = self.line_program;
        #[cfg(feature = "span-coverage")]
        crate::span_coverage::record(|hits| hits.program += 1);
        if !pixels && quiet_bus && self.picture.dot_delay == 0 && self.picture.dot_pixels == 0 {
            #[cfg(feature = "span-coverage")]
            crate::span_coverage::record(|hits| hits.quiet_slots += 1);
            // Neither DAC delays nor FIFO/DMA state need intermediate ticks.
            // Every odd H owns a slot throughout this horizontal interval.
            for h in (first | 1..=last).step_by(2) {
                let slot = plan.timing.dots[usize::from(h)].0;
                let access = program[usize::from(slot)].access;
                self.fetch_slot::<false, _>(slot, width, self.line_schedule, access, &mut ())?;
                self.dma.after_refresh = access == Access::Refresh;
            }
            self.raster.state.h = last;
        } else {
            let mut time = at;
            for (i, code) in codes[..count].iter_mut().enumerate() {
                if i != 0 {
                    self.raster.state.h += 1;
                    self.tick_dac();
                }
                // OddSatWrite can first become visible on the dot after a drain.
                if i + 1 == count {
                    observed = observed.union(self.dynamic_hypothesis(None, blank));
                }
                let h = self.raster.state.h;
                let slot = plan.timing.dots[usize::from(h)].0;
                if slot != NO_SLOT {
                    let access = program[usize::from(slot)].access;
                    self.fetch_slot::<false, _>(slot, width, self.line_schedule, access, &mut ())?;
                    self.service_bus_slot(access, |addr| sink.source(addr, time));
                }
                if pixels {
                    *code = self.pixel::<MUX>(plan);
                    if S::BACKDROP {
                        sink.backdrop(self.ld_backdrop(*code));
                    }
                    self.observe_backdrop(sink, core::slice::from_ref(code));
                }
                time = time.saturating_add(u64::from(period));
            }
        }
        self.picture.running = true;
        sink.span(
            at,
            line,
            period,
            observed,
            count,
            &codes[..if output { count } else { 0 }],
        );
        Ok(())
    }

    /// Sample a complete shift-register group in the interior of the line.
    /// There are four fetch slots. Capture the plane ring at the corresponding
    /// dots, including when a window sliver overwrites part of the current row.
    fn sample_tile<const MUX: bool, S: DotSink>(
        &mut self,
        plan: &DotPlan,
        hack: VideoHacks,
        at: u64,
        x: u16,
        size: (u16, u16),
        sink: &mut S,
    ) -> Result<(), RenderError> {
        let line = self.picture.line;
        let blank = plan.vblank.contains(&line);
        let mut observed = self.dynamic_hypothesis(None, blank);
        observed.require(hack)?;
        let mut codes = [PixelCode(0); 8];
        let mask = self.tile_codes::<false, MUX, S>(plan, x, size, &mut observed, &mut codes)?;
        if S::BACKDROP {
            for i in 0..8 {
                sink.backdrop(mask & (1 << i) != 0);
            }
        }
        let period = plan.timing.picture_period;
        let mut time = at;
        self.observe_backdrop(sink, &codes);
        for code in codes {
            if time != at {
                self.raster.state.h += 1;
                sink.ticked(&self.raster, time);
            }
            sink.dot(
                time,
                &VideoDot {
                    code,
                    line,
                    period,
                    hack: observed,
                },
            );
            time = time.saturating_add(u64::from(period));
        }
        Ok(())
    }

    /// Compose only the lanes before the cut. The next call samples the
    /// registers, palette and plane ring again after any intervening port write.
    fn sample_edge<const MUX: bool, S: DotSink>(
        &mut self,
        plan: &DotPlan,
        at: u64,
        count: u16,
        size: (u16, u16),
        sink: &mut S,
    ) -> Result<(), RenderError> {
        let line = self.picture.line;
        let blank = plan.vblank.contains(&line);
        let mut observed = plan.hypothesis.union(self.dynamic_hypothesis(None, blank));
        let x = self.raster.state.h - PICTURE_START;
        let start = usize::from(x & 7);
        let lanes = start..start + usize::from(count);
        let width = usize::from(plan.timing.width);
        if start == 0 {
            self.shift_sprites(usize::from(x), width);
        }
        let planes = self.tile_planes::<true>(plan, x, size, &mut observed, lanes.clone())?;
        if lanes.contains(&6) {
            self.shift_sprites(usize::from(x & !7) + 6, width);
        }
        let back = self.raster.state.reg[7] & 63;
        let sh = self.raster.state.reg[12] & 8 != 0;
        let mut codes = [PixelCode(0); 8];
        if S::BACKDROP {
            for i in lanes.clone() {
                sink.backdrop(
                    !blank
                        && (x < 8 && self.raster.state.reg[0] & 32 != 0
                            || backdrop_wins(
                                planes[0][i],
                                planes[1][i],
                                self.picture.shift[i],
                                sh,
                            )),
                );
            }
        }
        let dest = &mut codes[..usize::from(count)];
        if blank {
            dest.fill(PixelCode(1 << 18));
        } else if x < 8 && self.raster.state.reg[0] & 32 != 0 {
            dest.fill(self.palette_code::<MUX>(back, 0));
        } else if sh {
            for (code, i) in dest.iter_mut().zip(lanes) {
                let (index, gain) = mix(
                    planes[0][i],
                    planes[1][i],
                    self.picture.shift[i],
                    back,
                    true,
                );
                *code = self.palette_code::<MUX>(index, gain);
            }
        } else {
            let indices = mix_group(planes, self.picture.shift, back);
            for (code, &index) in dest.iter_mut().zip(&indices[lanes]) {
                *code = self.palette_code::<MUX>(index, 0);
            }
        }
        #[cfg(feature = "span-coverage")]
        crate::span_coverage::record(|hits| hits.edge_dots += u64::from(count));
        self.picture.running = true;
        self.raster.state.h += count - 1;
        self.observe_backdrop(sink, dest);
        sink.span(
            at,
            line,
            plan.timing.picture_period,
            observed,
            usize::from(count),
            dest,
        );
        Ok(())
    }

    fn sample_groups<const MUX: bool, S: DotSink>(
        &mut self,
        plan: &DotPlan,
        at: u64,
        groups: u16,
        size: (u16, u16),
        sink: &mut S,
    ) -> Result<(), RenderError> {
        let line = self.picture.line;
        let blank = plan.vblank.contains(&line);
        let mut observed = self.dynamic_hypothesis(None, blank);
        let first = self.raster.state.h;
        let count = usize::from(groups) * 8;
        let mut local = [PixelCode(0); 32];
        let mut flags = 0u32;
        let direct = sink.group_buffer(count);
        let buffered = direct.is_some();
        let dest = direct.unwrap_or(&mut local[..count]);
        #[cfg(feature = "span-coverage")]
        crate::span_coverage::record(|hits| {
            hits.multi_group += u64::from(groups > 1);
            hits.direct_groups += u64::from(buffered);
        });
        for (i, row) in (0..groups).zip(dest.chunks_exact_mut(8)) {
            self.raster.state.h = first + 8 * i;
            observed = observed.union(self.dynamic_hypothesis(None, blank));
            let mask = self.tile_codes::<true, MUX, S>(
                plan,
                self.raster.state.h - PICTURE_START,
                size,
                &mut observed,
                row.try_into().expect("chunk of eight codes"),
            )?;
            if S::BACKDROP {
                flags |= u32::from(mask) << (i * 8);
            }
        }
        if S::BACKDROP {
            for i in 0..count {
                sink.backdrop(flags & (1 << i) != 0);
            }
        }
        self.raster.state.h += 7;
        if !buffered {
            self.observe_backdrop(sink, &local[..count]);
        }
        sink.span(
            at,
            line,
            plan.timing.picture_period,
            observed,
            count,
            if buffered { &[] } else { &local[..count] },
        );
        Ok(())
    }

    fn tile_codes<const GROUP: bool, const MUX: bool, S: DotSink>(
        &mut self,
        plan: &DotPlan,
        x: u16,
        size: (u16, u16),
        observed: &mut VideoHacks,
        codes: &mut [PixelCode; 8],
    ) -> Result<u8, RenderError> {
        let line = self.picture.line;
        let blank = plan.vblank.contains(&line);
        let display = self.raster.state.reg[1] & 64 != 0;
        let active = self.line_active;
        let shift = active || (display && line == 511);
        if shift {
            self.shift_sprites(usize::from(x), usize::from(plan.timing.width));
        }
        let planes = self.tile_planes::<GROUP>(plan, x, size, observed, 0..8)?;
        if shift {
            self.shift_sprites(usize::from(x) + 6, usize::from(plan.timing.width));
        }
        self.picture.running = true;
        let back = self.raster.state.reg[7] & 63;
        let sh = self.raster.state.reg[12] & 8 != 0;
        let mut mask = 0;
        if S::BACKDROP && !blank {
            for (i, &sprite) in self.picture.shift[..8].iter().enumerate() {
                let back = !active
                    || x == 0 && self.raster.state.reg[0] & 32 != 0
                    || backdrop_wins(planes[0][i], planes[1][i], sprite, sh);
                mask |= u8::from(back) << i;
            }
        }
        let compose = |i: usize| {
            if blank {
                return PixelCode(1 << 18);
            }
            let (index, gain) = if active && !(x == 0 && self.raster.state.reg[0] & 32 != 0) {
                mix(planes[0][i], planes[1][i], self.picture.shift[i], back, sh)
            } else {
                (back, 0)
            };
            if GROUP {
                return self.palette_code::<MUX>(index, gain);
            }
            let address = usize::from(index) * 2;
            let cram = self.cram.bytes();
            PixelCode(
                u32::from(u16::from_be_bytes([cram[address], cram[address + 1]]) & 0xeee)
                    | gain << 16
                    | md_transparency::<MUX>(index),
            )
        };
        if GROUP {
            #[cfg(feature = "span-coverage")]
            crate::span_coverage::record(|hits| hits.group += 1);
            if sh || blank || x == 0 && self.raster.state.reg[0] & 32 != 0 {
                #[cfg(feature = "span-coverage")]
                crate::span_coverage::record(|hits| hits.gain_or_blank += 1);
                *codes = core::array::from_fn(compose);
            } else {
                #[cfg(feature = "span-coverage")]
                crate::span_coverage::record(|hits| hits.packed += 1);
                let indices = mix_group(planes, self.picture.shift, back);
                *codes = core::array::from_fn(|i| self.palette_code::<MUX>(indices[i], 0));
            }
            return Ok(mask);
        }
        *codes = core::array::from_fn(compose);
        Ok(mask)
    }

    fn tile_planes<const GROUP: bool>(
        &mut self,
        plan: &DotPlan,
        x: u16,
        size: (u16, u16),
        observed: &mut VideoHacks,
        lanes: core::ops::Range<usize>,
    ) -> Result<[[u8; 8]; 2], RenderError> {
        let group_h = usize::from(self.raster.state.h) - lanes.start;
        let width = self.raster.width();
        let program = self.line_program;
        let mut planes = [[0; 8]; 2];
        let offset = usize::from(x & 0x38);
        for (plane, row) in planes.iter_mut().enumerate() {
            row.copy_from_slice(&self.picture.planes[plane][offset..offset + 8]);
        }
        let bus = GROUP && (self.count != 0 || self.prefetch || self.dma.startup != 0);
        #[cfg(feature = "span-coverage")]
        if bus {
            crate::span_coverage::record(|hits| hits.group_bus += 1);
        }
        for i in (lanes.start | 1..lanes.end).step_by(2) {
            let slot = plan.timing.dots[group_h + i].0;
            let access = if GROUP {
                program[usize::from(slot)].access
            } else {
                width
                    .access(slot, self.line_schedule)
                    .ok_or(RenderError::Slot)?
            };
            match access {
                Access::NameA => self.names(0, (slot - 5) / 8, size),
                Access::NameB => self.names(1, (slot - 9) / 8, size),
                a @ (Access::PatternA | Access::PatternB) => {
                    let plane = usize::from(a == Access::PatternB);
                    self.plane_row(plane, slot, &mut ());
                    planes[plane][i..]
                        .copy_from_slice(&self.picture.planes[plane][offset + i..offset + 8]);
                }
                Access::SpriteAttributes => self.sprite_attr(slot),
                _ => (),
            }
            if bus {
                if i + 1 == lanes.end {
                    *observed = observed.union(
                        self.dynamic_hypothesis(None, plan.vblank.contains(&self.picture.line)),
                    );
                }
                self.service_bus_slot(access, |_| None);
                if i + 2 == lanes.end {
                    // The last lane is slotless. It observes the preceding drain.
                    *observed = observed.union(
                        self.dynamic_hypothesis(None, plan.vblank.contains(&self.picture.line)),
                    );
                }
            } else {
                self.dma.after_refresh = access == Access::Refresh;
            }
        }
        Ok(planes)
    }
    /// Nominal active area at the current mode, in reference ticks from the
    /// captured scanline origin (slot zero) and raster counters from row zero.
    #[must_use]
    pub fn active_area(&self) -> (core::ops::Range<u16>, u16) {
        if self.pbc_fixed_raster() || self.raster.mode4() {
            let start = H32_TIMING.active_offset;
            return (
                start..start + 256 * H32_TIMING.picture_period,
                super::pbc::HEIGHT,
            );
        }
        let timing = self.raster.horizontal_timing();
        let start = timing.active_offset;
        let end = start + timing.width * timing.picture_period;
        (start..end, self.raster.active_lines())
    }

    /// Relative phase of the current progressive dot, in reference ticks.
    #[must_use]
    pub fn progressive_phase(&self) -> Option<(u64, u64, bool)> {
        self.raster.progressive_phase()
    }

    /// Gun coordinates use the next active DAC dot on the current line.
    #[must_use]
    pub fn beam_position(&self) -> Option<(u16, u16)> {
        let w = self.raster.width();
        let x = self.raster.state.h.checked_sub(PICTURE_START)?;
        if self.raster.mode4() {
            let y = self.mode4_output_line();
            return (x < 256 && y < super::pbc::HEIGHT && self.raster.state.reg[1] & 64 != 0)
                .then_some((x, y));
        }
        let y = self.picture.line;
        (x < w.pixels() && self.raster.state.reg[1] & 64 != 0 && self.raster.picture_active(y))
            .then_some((x, y))
    }
    /// The checks and tables that depend only on registers 0–18 and the debug
    /// word. None of these change inside a
    /// `render_until` call: only CPU port writes reach them, between calls.
    pub(crate) fn dot_plan(&self) -> Result<DotPlan, RenderError> {
        self.make_dot_plan(false)
    }

    pub(super) fn refresh_sample_plan(&mut self) {
        self.sample_plan = self.make_dot_plan(self.raster.state.reg[1] & 64 == 0);
    }

    fn make_dot_plan(&self, blank_boot: bool) -> Result<DotPlan, RenderError> {
        if self.picture.debug & 0x803f != 0 && self.raster.state.reg[1] & 0x84 != 4 {
            return Err(RenderError::DebugMode);
        }
        if self.raster.state.reg[1] & 4 == 0 && !blank_boot {
            return Err(RenderError::LegacySchedule);
        }
        let timing = match self.raster.state.reg[12] & 0x81 {
            0 => &H32_TIMING,
            1 => &H40_FAST_TIMING,
            0x81 => &H40_TIMING,
            _ => return Err(RenderError::UnknownClock),
        };
        Ok(DotPlan {
            timing,
            vblank: self.vblank_range(),
            hypothesis: self.fixed_hypothesis(),
        })
    }
    /// One dot under a plan from `dot_plan` taken since the last port write.
    #[inline]
    pub(crate) fn dot<T: LayerSink>(
        &mut self,
        plan: &DotPlan,
        hack: VideoHacks,
        tap: &mut T,
        read: impl FnOnce(u32) -> Option<u16>,
    ) -> Result<VideoDot, RenderError> {
        self.dot_with_mux::<false, T>(plan, hack, tap, read)
    }

    #[inline]
    fn dot_with_mux<const MUX: bool, T: LayerSink>(
        &mut self,
        plan: &DotPlan,
        hack: VideoHacks,
        tap: &mut T,
        read: impl FnOnce(u32) -> Option<u16>,
    ) -> Result<VideoDot, RenderError> {
        let h = usize::from(self.raster.state.h & 511);
        let (raw_slot, period) = plan.timing.dots[h];
        let slot = Some(raw_slot).filter(|&s| s != NO_SLOT);
        let raster_line = if slot == Some(0) {
            self.raster.state.v
        } else {
            self.picture.line
        };
        let observed = plan
            .hypothesis
            .union(self.dynamic_hypothesis(slot, plan.vblank.contains(&raster_line)));
        observed.require(hack)?;
        if let Some(s) = slot {
            self.service_render_slot(s, tap, read)?;
        }
        self.picture.running = true;
        let line = self.picture.line;
        let code = if T::ENABLED {
            let pos = self.position();
            let dot = self.picture.dot_pixels != 0;
            if slot == Some(0) || dot {
                tap.state(pos, &self.raster.state.reg, self.cram.bytes());
            }
            let x = self.raster.state.h.wrapping_sub(PICTURE_START);
            let sliver = x < plan.timing.width
                && x >= self.picture.sliver_x
                && x - self.picture.sliver_x < (self.picture.scroll[0] & 15);
            let native = sliver
                || dot
                || self.picture.dot_delay != 0
                || self.raster.state.reg[1] & 64 == 0
                || self.picture.debug & 0x1c0 != 0;
            let sample = self.pixel::<MUX>(plan);
            if native {
                tap.native(pos, sample);
            }
            sample
        } else {
            self.pixel::<MUX>(plan)
        };
        Ok(VideoDot {
            code,
            line,
            period,
            hack: observed,
        })
    }

    fn hold_tail(&mut self, w: Width) {
        if self.picture.debug & 0x2000 == 0 {
            let end = usize::from(w.pixels());
            let rest = &mut self.picture.pixels[end - HELD..end];
            self.picture.held.copy_from_slice(rest);
            rest.fill(0);
            self.picture.holding = true;
        }
    }
    /// Phase 4: load a group of eight into the shift register on its first
    /// pixel and clear it on its seventh.
    #[inline]
    fn shift_sprites(&mut self, x: usize, width: usize) {
        let group = x & !7;
        let cells = if self.picture.holding && group >= width - HELD {
            let g = group + HELD - width;
            &mut self.picture.held[g..g + 8]
        } else {
            &mut self.picture.pixels[group..group + 8]
        };
        if x % 8 == 0 {
            self.picture.shift.copy_from_slice(cells);
        }
        if x % 8 == 6 && self.picture.debug & 0x2000 == 0 {
            cells.fill(0);
        }
    }
    /// Drive the current DAC sample and advance exactly one pixel edge.
    #[cfg(test)]
    fn render_pixel(&mut self) -> PixelCode {
        let plan = self.dot_plan();
        let code = self.pixel::<false>(&plan.expect("test planes use a renderable mode"));
        self.tick_pixel();
        code
    }
    #[inline]
    fn pixel<const MUX: bool>(&mut self, plan: &DotPlan) -> PixelCode {
        let h = self.raster.state.h;
        let (left, width) = (PICTURE_START, plan.timing.width);
        let x = h.wrapping_sub(left);
        let line = self.picture.line;
        let display = self.raster.state.reg[1] & 64 != 0;
        let active = x < width && self.line_active;
        // Phase 4 (shift out and clear) runs on every line outside vertical
        // blank. V blank clears on 0x1FE→0x1FF, so line 511 clears what
        // phase 3 left for the first blank line before line 0 composites;
        // the border hides it (vdp.md § Sprites, phase 4; § Vertical counter).
        // Only the first and seventh pixel of a group touch the buffer.
        if matches!(x & 7, 0 | 6) && (active || (display && x < width && line == 511)) {
            self.shift_sprites(usize::from(x), usize::from(width));
        }
        // Blanking wins over everything after it, CRAM dots included.
        let out = if plan.vblank.contains(&line)
            || h < plan.timing.border_start
            || h >= left + width + 14
        {
            1 << 18
        } else if self.picture.dot_pixels != 0 {
            u32::from(self.picture.dot)
        } else {
            let (index, gain) = self.colour_index(x, active);
            let address = 2 * usize::from(index & 63);
            let colour = if self.picture.dot_delay != 0
                && address == usize::from(self.picture.pending_address)
            {
                self.picture.previous_colour
            } else {
                let cram = &self.cram.bytes()[address..address + 2];
                u16::from_be_bytes([cram[0], cram[1]])
            };
            u32::from(colour & 0xeee) | gain << 16 | md_transparency::<MUX>(index)
        };
        PixelCode(out)
    }

    #[inline]
    fn palette_code<const MUX: bool>(&self, index: u8, gain: u32) -> PixelCode {
        PixelCode(
            u32::from(self.palette[usize::from(index)])
                | gain << 16
                | md_transparency::<MUX>(index),
        )
    }
    #[inline]
    fn backdrop_code(&self) -> PixelCode {
        let index = usize::from(self.raster.state.reg[7] & 63);
        let colour = if self.picture.dot_delay != 0
            && index * 2 == usize::from(self.picture.pending_address)
        {
            self.picture.previous_colour & 0xeee
        } else {
            self.palette[index]
        };
        PixelCode(u32::from(colour))
    }

    #[inline]
    fn observe_backdrop(&self, sink: &mut impl DotSink, codes: &[PixelCode]) {
        if sink.wants_backdrop()
            && contains_non_backdrop(
                codes,
                self.backdrop_code(),
                self.raster.state.reg[12] & 8 != 0,
            )
        {
            sink.non_backdrop();
        }
    }

    /// The CRAM index and gain of an unblanked dot.
    #[inline]
    fn colour_index(&self, x: u16, active: bool) -> (u8, u32) {
        let r = &self.raster.state.reg;
        let backdrop = r[7] & 63;
        let i = usize::from(x);
        let (index, gain) = if active && !(x < 8 && r[0] & 32 != 0) {
            mix(
                self.picture.planes[0][i & 63],
                self.picture.planes[1][i & 63],
                self.picture.shift[i & 7],
                backdrop,
                r[12] & 8 != 0,
            )
        } else {
            (backdrop, 0)
        };
        if self.picture.debug & 0x1c0 != 0 && r[1] & 64 != 0 {
            let selected = match (self.picture.debug >> 7) & 3 {
                1 => self.picture.shift[i & 7] & 63,
                2 => self.picture.planes[0][i & 63] & 63,
                3 => self.picture.planes[1][i & 63] & 63,
                _ => backdrop,
            };
            if self.picture.debug & 64 != 0 {
                (selected, gain)
            } else {
                (index & selected, gain)
            }
        } else {
            (index, gain)
        }
    }
}

/// Select the normal-mode winner in eight independent byte lanes. Adding 15
/// to the low nibble sets bit 4 exactly when a pattern pixel is opaque.
fn mix_group(planes: [[u8; 8]; 2], sprites: [u8; 8], back: u8) -> [u8; 8] {
    const ONE: u64 = u64::from_le_bytes([1; 8]);
    let opaque = |v: u64| (((v & (15 * ONE)) + 15 * ONE) >> 4) & ONE;
    let high = |v: u64| (v >> 6) & ONE;
    let select = |bits: u64, yes: u64, no: u64| {
        let mask = bits * 255;
        (yes & mask) | (no & !mask)
    };
    let [a, b] = planes.map(u64::from_le_bytes);
    let s = u64::from_le_bytes(sprites);
    let b_high = opaque(b) & high(b);
    let plane = select(opaque(b), b, u64::from(back) * ONE);
    let plane = select(opaque(a) & (high(a) | !b_high), a, plane);
    let winner = select(
        opaque(s) & (high(s) | !(b_high | (opaque(a) & high(a)))),
        s,
        plane,
    );
    (winner & (63 * ONE)).to_le_bytes()
}

/// Winning layer per opacity/priority combination: bits 0–1 are the winner
/// (0 backdrop, 1 plane A or window, 2 plane B, 3 sprite) by the list
/// S1, A1, B1, S0, A0, B0, backdrop; bits 2–3 are the best plane layer,
/// which is what a shadow/highlight operator sprite leaves visible.
/// Index bits: 0 B priority, 1 B opaque, 2 A priority, 3 A opaque,
/// 4 sprite priority, 5 sprite opaque.
static MIX: [u8; 64] = {
    let mut table = [0; 64];
    let mut k = 0;
    while k < 64 {
        let (b1, b, a1, a, s1, s) = (
            k & 1 != 0,
            k & 2 != 0,
            k & 4 != 0,
            k & 8 != 0,
            k & 16 != 0,
            k & 32 != 0,
        );
        let plane = if a && a1 {
            1
        } else if b && b1 {
            2
        } else if a {
            1
        } else if b {
            2
        } else {
            0
        };
        let winner = if s && s1 {
            3
        } else if (a && a1) || (b && b1) || !s {
            plane
        } else {
            3
        };
        table[k] = winner | plane << 2;
        k += 1;
    }
    table
};

/// Each input contributes two bits to the priority-table index.
static MIX_BITS: [u8; 256] = {
    let mut bits = [0; 256];
    let mut i = 0;
    while i < 256 {
        bits[i] = ((i & 64) != 0) as u8 | (((i & 15) != 0) as u8) << 1;
        i += 1;
    }
    bits
};

// A shadow/highlight operator changes the intensity of the layer behind it.
// The backdrop can share both the palette index and the colour of that layer.
#[inline]
fn backdrop_wins(a: u8, b: u8, s: u8, sh: bool) -> bool {
    let key =
        MIX_BITS[usize::from(b)] | MIX_BITS[usize::from(a)] << 2 | MIX_BITS[usize::from(s)] << 4;
    let entry = MIX[usize::from(key)];
    let operator = sh && entry & 3 == 3 && matches!(s & 63, 62 | 63);
    (if operator { entry >> 2 } else { entry & 3 }) == 0
}

/// Priority is independent of colour zero. Transparent cells still set plane gain.
#[inline]
fn mix(a: u8, b: u8, s: u8, back: u8, sh: bool) -> (u8, u32) {
    let key =
        MIX_BITS[usize::from(b)] | MIX_BITS[usize::from(a)] << 2 | MIX_BITS[usize::from(s)] << 4;
    let entry = MIX[usize::from(key)];
    let layers = [back, a & 63, b & 63, s & 63];
    let winner = layers[usize::from(entry & 3)];
    if !sh {
        return (winner, 0);
    }
    let shadow = u32::from((a | b) & 64 == 0);
    if entry & 3 == 3 {
        let behind = layers[usize::from(entry >> 2)];
        match winner {
            63 => (behind, 1),
            62 => (behind, if shadow == 0 { 2 } else { 0 }),
            14 | 30 | 46 => (winner, 0),
            _ if s & 64 != 0 => (winner, 0),
            _ => (winner, shadow),
        }
    } else {
        (winner, shadow)
    }
}

const NO_SLOT: u16 = u16::MAX;
/// Slot serviced at each internal H. Both widths place slot 22 at
/// internal H 0x015 (display X = −3), two pixels per slot across the hole. Same arithmetic as `Raster::h40_slot`, tabulated.
const fn slot_table(h40: bool) -> [u16; 512] {
    let mut table = [NO_SLOT; 512];
    let mut h: u16 = 0;
    while h < 512 {
        let (pixel, length) = if h40 {
            match h {
                0..=0x16c => (h, 420),
                0x1c9..=0x1ff => (h - 92, 420),
                _ => (NO_SLOT, 420),
            }
        } else if h >= 0x1d2 {
            (h - 170, 342)
        } else {
            (h, 342)
        };
        if pixel != NO_SLOT {
            let offset = (pixel + 23) % length;
            if offset % 2 == 0 {
                table[h as usize] = offset / 2;
            }
        }
        h += 1;
    }
    table
}
/// Register-selected horizontal orbit. Pair slot ownership and dot duration
/// so even a one-dot CPU cut only needs one table lookup.
struct HorizontalTiming {
    dots: [(u16, u16); 512],
    phase: [u16; 512],
    next_external: [u8; 512],
    tail_runs: [(u8, u16); 512],
    width: u16,
    border_start: u16,
    picture_period: u16,
    active_offset: u16,
    cut_offset: u16,
    line_ticks: u16,
}
impl HorizontalTiming {
    #[allow(clippy::too_many_lines)] // Derive the raster tables from the same horizontal orbit.
    const fn new(h40: bool, edclk: bool) -> Self {
        let slots = slot_table(h40);
        let mut dots = [(NO_SLOT, 0); 512];
        let mut h = 0u16;
        while h < 512 {
            let clocks = if edclk {
                crate::h40_clocks(h)
            } else if h40 {
                8
            } else {
                10
            };
            dots[h as usize] = (slots[h as usize], clocks as u16 * 3);
            h += 1;
        }
        let cut = if h40 { 0x14a } else { 0x10a };
        let (jump_from, jump_to) = if h40 { (0x16c, 0x1c9) } else { (0x127, 0x1d2) };
        let mut phase = [0; 512];
        let mut ticks = 0;
        h = 0;
        while h < 512 {
            phase[h as usize] = ticks;
            if h <= jump_from || h >= jump_to {
                ticks += dots[h as usize].1;
            }
            h += 1;
        }
        // The captured scanline starts at slot zero, after the H-counter
        // jump. Measure both the active start and the cut in that coordinate
        // system, including H40's stretched dots in sync and the back porch.
        let mut line_ticks = 0;
        let mut slot_zero_ticks = 0;
        let mut picture_ticks = 0;
        h = cut;
        loop {
            if slots[h as usize] == 0 {
                slot_zero_ticks = line_ticks;
            }
            if h == PICTURE_START {
                picture_ticks = line_ticks;
            }
            line_ticks += dots[h as usize].1;
            h = if h == jump_from {
                jump_to
            } else {
                (h + 1) & 511
            };
            if h == cut {
                break;
            }
        }
        let mut next_external = [1; 512];
        let mut h = if h40 { 320 } else { 256 };
        while h > 0 {
            h -= 1;
            let slot = slots[h + 1];
            if slot == NO_SLOT
                || !matches!(
                    crate::slots::schedule(if h40 { Width::H40 } else { Width::H32 }, slot, false),
                    Access::External
                )
            {
                next_external[h] = 1 + next_external[h + 1];
            }
        }
        let mut tail_runs = [(1u8, 0); 512];
        let mut i = 512;
        while i > 0 {
            i -= 1;
            let clocks = dots[i].1;
            let latch = if h40 { 0x148 } else { 0x108 };
            let jump = if h40 { 0x16c } else { 0x127 };
            let tail_start = PICTURE_START as usize + if h40 { 320 } else { 256 } - 32;
            let next = i + 1;
            // Each run starts after the caller has ticked its first dot.
            // End before a raster event, a new line's slot 0 or a clock change.
            let count = if i >= tail_start
                && next < 512
                && i != jump
                && next != latch
                && next != latch + 2
                && slots[i] != 0
                && slots[next] != 0
                && dots[next].1 == clocks
            {
                if tail_runs[next].0 == 32 {
                    32
                } else {
                    tail_runs[next].0 + 1
                }
            } else {
                1
            };
            tail_runs[i] = (count, clocks);
        }
        Self {
            active_offset: picture_ticks - slot_zero_ticks,
            cut_offset: line_ticks - slot_zero_ticks,
            line_ticks,
            dots,
            phase,
            tail_runs,
            next_external,
            width: if h40 { 320 } else { 256 },
            border_start: if h40 { 13 } else { 12 },
            picture_period: if h40 { 24 } else { 30 },
        }
    }
}
static H32_TIMING: HorizontalTiming = HorizontalTiming::new(false, false);
static H40_TIMING: HorizontalTiming = HorizontalTiming::new(true, true);
static H40_FAST_TIMING: HorizontalTiming = HorizontalTiming::new(true, false);

impl Raster {
    /// Relative phase of the current dot in a progressive field, measured
    /// from the start of picture on row zero. An adapter resamples this
    /// after a timing-register write. The returned units are reference ticks.
    #[must_use]
    pub fn progressive_phase(&self) -> Option<(u64, u64, bool)> {
        let r = self;
        if r.interlace() != 0 {
            return None;
        }
        let (timing, jump, resume, vstep, line) = match r.clock_select() {
            0 => (&H32_TIMING, 0x127, 0x1d2, 0x10a, 3420 * 3),
            0x81 => (&H40_TIMING, 0x16c, 0x1c9, 0x14a, 3420 * 3),
            _ => return None,
        };
        let h = r.state.h;
        if h > jump && h < resume {
            return None;
        }
        let horizontal = u64::from(timing.phase[usize::from(h)]);
        let (last, first) = r.field_rows(top_bus::av::Parity::Progressive);
        let rows = u64::from(last + 1 + 512 - first);
        let v = r.state.v;
        let row = if v <= last {
            v
        } else if v >= first {
            last + 1 + (v - first)
        } else {
            return None;
        };
        let row = (u64::from(row) + rows - u64::from(h >= vstep)) % rows;
        let period = line * rows;
        // The beam phase above is counted from H = 0, not capture slot zero.
        let origin = u64::from(PICTURE_START * timing.picture_period);
        Some((
            (row * line + horizontal + period - origin) % period,
            period,
            r.width() == Width::H40,
        ))
    }

    pub(crate) const fn pbc_field_cut() -> FieldCut {
        FieldCut {
            raster: super::pbc::HEIGHT - 1,
            offset: H32_TIMING.cut_offset as u32,
            line_ticks: H32_TIMING.line_ticks as u32,
        }
    }
}

impl Raster {
    fn horizontal_timing(&self) -> &'static HorizontalTiming {
        match self.clock_select() {
            1 => &H40_FAST_TIMING,
            0x81 => &H40_TIMING,
            _ => &H32_TIMING,
        }
    }

    pub(crate) fn field_cut(&self) -> FieldCut {
        let timing = self.horizontal_timing();
        FieldCut {
            raster: self.active_lines() - 1,
            offset: u32::from(timing.cut_offset),
            line_ticks: u32::from(timing.line_ticks),
        }
    }
}

#[derive(Clone)]
pub(crate) struct DotPlan {
    timing: &'static HorizontalTiming,
    vblank: core::ops::Range<u16>,
    hypothesis: VideoHacks,
}

fn attributed_palette(index: u8, gain: u32, backdrop: bool) -> PixelCode {
    PixelCode(u32::from(index) | gain << 6 | u32::from(backdrop) << 8 | 1 << 9)
}

// Only resolved palette colours reach this helper. Blanking and bus-driven
// CRAM dots leave the flag clear, matching the mux's palette attribution rule.
#[inline]
#[allow(clippy::verbose_bit_mask)] // The low nibble is the colour within the palette.
fn md_transparency<const MUX: bool>(index: u8) -> u32 {
    if MUX && index & 15 == 0 {
        PixelCode::MD_TRANSPARENT
    } else {
        0
    }
}

/// Blanked dots and the backdrop's normal and shadow gains are background.
#[must_use]
fn contains_non_backdrop(codes: &[PixelCode], backdrop: PixelCode, shadow: bool) -> bool {
    codes.iter().any(|code| {
        let code = PixelCode(code.0 & !PixelCode::MD_TRANSPARENT);
        code != PixelCode(1 << 18)
            && code != backdrop
            && !(shadow && code == PixelCode(backdrop.0 | 1 << 16))
    })
}

/// What the composition does at each dot of `Ports::sample_dots`.
pub trait DotSink {
    fn pbc_slot(
        &mut self,
        _at: u64,
        _line: u16,
        _dot: u16,
        _slot: u16,
        _transfer: Option<top_bus::observe::PbcTransfer>,
    ) {
    }

    fn raster_before(
        &self,
        _raster: &crate::Raster,
    ) -> Option<(top_bus::observe::RasterPosition, top_bus::observe::Irq)> {
        None
    }
    fn ticked_from(
        &mut self,
        raster: &crate::Raster,
        at: u64,
        _before: Option<(top_bus::observe::RasterPosition, top_bus::observe::Irq)>,
    ) {
        self.ticked(raster, at);
    }
    fn wants_palette(&self) -> bool {
        false
    }
    fn palette(&mut self, _code: PixelCode) {}
    /// Include the 32X mux's MD transparency bit in native pixel codes.
    /// A sink requesting full attribution uses its separate palette stream.
    fn wants_md_transparency(&self) -> bool {
        false
    }
    /// Opt in only when interior raster ticks have no independent observers.
    const SPANS: bool = false;
    /// PAC-only winner track, emitted in code order even for direct groups.
    const BACKDROP: bool = false;
    fn backdrop(&mut self, _backdrop: bool) {}
    fn wants_codes(&self) -> bool {
        true
    }
    /// Whether this consumer still needs to test codes against the live backdrop.
    fn wants_backdrop(&self) -> bool {
        false
    }
    fn non_backdrop(&mut self) {}
    /// Optionally reserve exactly `count` codes for aligned groups. When
    /// provided, the following span supplies timing with an empty codes slice.
    /// A consumer observing backdrop codes returns None while that check is armed.
    fn group_buffer(&mut self, _count: usize) -> Option<&mut [PixelCode]> {
        None
    }
    /// Constant-period interior run. Codes are absent when the sink discards pixels.
    fn span(
        &mut self,
        _at: u64,
        _line: u16,
        _period: u16,
        _hack: VideoHacks,
        _count: usize,
        _codes: &[PixelCode],
    ) {
        unreachable!("only span-capable sinks receive interior runs")
    }

    /// The counters have just reached the dot that starts at `at`.
    fn ticked(&mut self, raster: &crate::Raster, at: u64);
    /// One aligned DMA source word, as the callback of `service_bus_slot`.
    fn source(&mut self, address: u32, at: u64) -> Option<u16>;
    /// The dot that starts at `at` has been serviced and sampled.
    fn dot(&mut self, at: u64, dot: &VideoDot);
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct VideoDot {
    pub code: PixelCode,
    pub line: u16,
    pub period: u16,
    pub hack: VideoHacks,
}

#[cfg(test)]
mod tests;
