//! Display fetch windows, SATB search, tile decode and dot composition.

use super::raster::{NEVER, Raster, first_from};
use super::{BusOwner, CR, Layer, Pixel, RasterTick, Vdc};
use crate::state::wire_fields;
use crate::{SATB_ENTRIES, SPRITE_CELLS_PER_LINE};

const MAX_WIDTH: usize = 1024;
const BG_PIXELS: usize = MAX_WIDTH + 16;
const FOREGROUND: u16 = 0x100;
const ENTRY_ZERO: u16 = 0x200;
const COLLISION: u16 = 0x400;

#[derive(Clone, Copy, Default)]
struct Cell {
    x: i16,
    address: u16,
    // Low nibble: palette. Bits 4–7: X flip, entry zero, plane pair, priority.
    attributes: u8,
}

wire_fields!(Cell {
    x: i16,
    address: u16,
    attributes: u8
});

impl Cell {
    fn valid(self) -> bool {
        (-32..=1007).contains(&self.x) && self.address & 0x30 == 0
    }
}

#[derive(Default)]
pub(super) struct Cells {
    pub(super) len: u8,
    cells: [Cell; SPRITE_CELLS_PER_LINE],
}

wire_fields!(Cells {
    len: u8,
    cells: [Cell; SPRITE_CELLS_PER_LINE]
});

impl Cells {
    fn valid(&self) -> bool {
        usize::from(self.len) <= SPRITE_CELLS_PER_LINE && self.cells.iter().all(|cell| cell.valid())
    }

    fn push(&mut self, cell: Cell) -> bool {
        if let Some(slot) = self.cells.get_mut(usize::from(self.len)) {
            *slot = cell;
            self.len += 1;
            true
        } else {
            false
        }
    }
}

pub(super) struct Background {
    next: u64,
    end: u64,
    slot: u8,
    groups: u16,
    bat_row: u16,
    column: u16,
    column_mask: u16,
    fine: u8,
    pattern_row: u8,
    word: u16,
    pair: u16,
    pixels: [u8; BG_PIXELS],
}

wire_fields!(Background {
    next: u64,
    end: u64,
    slot: u8,
    groups: u16,
    bat_row: u16,
    column: u16,
    column_mask: u16,
    fine: u8,
    pattern_row: u8,
    word: u16,
    pair: u16,
    pixels: [u8; BG_PIXELS],
});

impl Default for Background {
    fn default() -> Self {
        Self {
            next: NEVER,
            end: 0,
            slot: 0,
            groups: 0,
            bat_row: 0,
            column: 0,
            column_mask: 31,
            fine: 0,
            pattern_row: 0,
            word: 0,
            pair: 0,
            pixels: [0; BG_PIXELS],
        }
    }
}

pub(super) fn bat_columns(mwr: u8) -> u16 {
    [32, 64, 128, 128][usize::from((mwr >> 4) & 3)]
}

pub(super) fn bg_pen(first: u16, second: u16, shift: usize) -> u8 {
    let [p0, p1] = first.to_le_bytes();
    let [p2, p3] = second.to_le_bytes();
    ((p0 >> shift) & 1)
        | (((p1 >> shift) & 1) << 1)
        | (((p2 >> shift) & 1) << 2)
        | (((p3 >> shift) & 1) << 3)
}

pub(super) struct SpritePattern {
    base_cell: u16,
    pub(super) height: u16,
    pub(super) columns: u16,
    pub(super) hflip: bool,
    vflip: bool,
}

impl SpritePattern {
    pub(super) fn new(pattern: u16, attributes: u16) -> Self {
        let height = [16, 32, 64, 64][usize::from((attributes >> 12) & 3)];
        let wide = attributes & 0x100 != 0;
        let height_mask = match height {
            16 => 0,
            32 => 2,
            _ => 6,
        };
        Self {
            base_cell: ((pattern & 0x07ff) >> 1) & !(u16::from(wide) | height_mask),
            height,
            columns: 1 + u16::from(wide),
            hflip: attributes & 0x800 != 0,
            vflip: attributes & 0x8000 != 0,
        }
    }

    pub(super) fn address(&self, row: u16, column: u16) -> u16 {
        let row = if self.vflip {
            self.height - 1 - row
        } else {
            row
        };
        let column = if self.hflip {
            self.columns - 1 - column
        } else {
            column
        };
        (self.base_cell + 2 * (row >> 4) + column) * 64 + (row & 15)
    }
}

pub(super) fn sprite_planes(
    address: u16,
    mode: u16,
    upper_pair: bool,
    mut read: impl FnMut(u16) -> u16,
) -> [u16; 4] {
    if mode == 1 {
        let pair = if upper_pair { 32 } else { 0 };
        [read(address + pair), read(address + pair + 16), 0, 0]
    } else {
        [
            read(address),
            read(address + 16),
            read(address + 32),
            read(address + 48),
        ]
    }
}

pub(super) fn sprite_pen(planes: [u16; 4], shift: usize) -> u16 {
    let [p0, p1, p2, p3] = planes.map(|plane| (plane >> shift) & 1);
    p0 | (p1 << 1) | (p2 << 2) | (p3 << 3)
}

impl Background {
    fn valid(&self, now: u64) -> bool {
        self.slot < 8
            && usize::from(self.groups) <= BG_PIXELS / 8
            && matches!(self.column_mask, 31 | 63 | 127)
            && self.column <= self.column_mask
            && self.bat_row <= 8064
            && self.bat_row & self.column_mask == 0
            && self.fine < 8
            && self.pattern_row < 8
            && (self.next == NEVER || (self.next > now && self.end > now))
    }

    pub(super) const fn live(&self) -> bool {
        self.next != NEVER
    }

    pub(super) fn cpu_slot(&self, mwr: u8) -> bool {
        match mwr & 3 {
            0 => self.slot & 1 == 0,
            1 | 2 => matches!(self.slot, 2 | 3),
            _ => false,
        }
    }

    fn start(&mut self, tick: RasterTick, end: u64, bx: u16, by: u16, mwr: u8) {
        let columns = bat_columns(mwr);
        let row_mask = if mwr & 0x40 == 0 { 31 } else { 63 };
        self.next = tick.master + u64::from(tick.divider);
        self.end = end;
        self.slot = 0;
        self.groups = 0;
        self.bat_row = ((by >> 3) & row_mask) * columns;
        self.column_mask = columns - 1;
        self.column = (bx >> 3) & self.column_mask;
        self.fine = bx.to_le_bytes()[0] & 7;
        self.pattern_row = by.to_le_bytes()[0] & 7;
    }

    fn pixel(&self, x: u16) -> u8 {
        let i = usize::from(x) + usize::from(self.fine);
        if i < usize::from(self.groups) * 8 {
            self.pixels[i]
        } else {
            0
        }
    }
}

pub(super) struct Render {
    pub(super) bg: Background,
    pub(super) next_cells: Cells,
    fetch_cells: Cells,
    search_at: u64,
    search_end: u64,
    search_entry: u8,
    search_row: i16,
    sprite_start: u64,
    sprite_reserved_until: u64,
    sprite_budget: u64,
    overflow: bool,
    sprite_pixels: [u16; MAX_WIDTH],
}

wire_fields!(Render {
    bg: Background,
    next_cells: Cells,
    fetch_cells: Cells,
    search_at: u64,
    search_end: u64,
    search_entry: u8,
    search_row: i16,
    sprite_start: u64,
    sprite_reserved_until: u64,
    sprite_budget: u64,
    overflow: bool,
    sprite_pixels: [u16; MAX_WIDTH],
});

impl Default for Render {
    fn default() -> Self {
        Self {
            bg: Background::default(),
            next_cells: Cells::default(),
            fetch_cells: Cells::default(),
            search_at: NEVER,
            search_end: 0,
            search_entry: 0,
            search_row: 0,
            sprite_start: NEVER,
            sprite_reserved_until: 0,
            sprite_budget: 0,
            overflow: false,
            sprite_pixels: [0; MAX_WIDTH],
        }
    }
}

impl Render {
    pub(super) fn valid(&self, raster: &Raster) -> bool {
        self.bg.valid(raster.now())
            && self.next_cells.valid()
            && self.fetch_cells.valid()
            && usize::from(self.search_entry) <= SATB_ENTRIES
            && (0..=1024).contains(&self.search_row)
            && (self.search_at == NEVER
                || (self.search_at > raster.now()
                    && self.search_at <= self.search_end
                    && usize::from(self.search_entry) < SATB_ENTRIES))
            && self.sprite_pixels.iter().all(|&pixel| {
                pixel <= 0x7ff
                    && (pixel == 0 || pixel & 15 != 0)
                    && (pixel & COLLISION == 0 || pixel & ENTRY_ZERO != 0)
            })
    }

    /// Earliest pending background slot, background end or sprite search.
    pub(super) fn next_event(&self) -> u64 {
        let background = if self.bg.live() {
            self.bg.next.min(self.bg.end)
        } else {
            NEVER
        };
        background.min(self.search_at)
    }

    /// First pending edge that does not fall on a dot of the grid at `first`.
    pub(super) fn off_grid(&self, first: RasterTick) -> u64 {
        let off = |edge: u64| {
            let on = edge
                .checked_sub(first.master)
                .is_some_and(|gap| gap % u64::from(first.divider) == 0);
            if on { NEVER } else { edge }
        };
        let background = if self.bg.live() {
            off(self.bg.next).min(off(self.bg.end))
        } else {
            NEVER
        };
        let search = if self.search_at == NEVER {
            NEVER
        } else {
            off(self.search_at)
        };
        background.min(search)
    }

    pub(super) fn end_line(&mut self) {
        self.bg.next = NEVER;
        self.search_at = NEVER;
    }

    pub(super) fn take_overflow(&mut self) -> bool {
        core::mem::take(&mut self.overflow)
    }

    pub(super) fn start_sprite_fetch(&mut self, master: u64, divider: u8, mwr: u8) {
        self.sprite_start = master;
        self.sprite_reserved_until =
            master + u64::from(divider) * sprite_cost(mwr) * u64::from(self.next_cells.len);
    }

    /// First search strobe, background slot or window end at or after `now`.
    pub(super) fn next_event_from(&self, now: u64) -> u64 {
        let bg = if self.bg.live() {
            [self.bg.next, self.bg.end]
        } else {
            [NEVER; 2]
        };
        first_from(now, [self.search_at, bg[0], bg[1]])
    }

    /// First sprite search strobe or background-window close at or after `now`.
    pub(super) fn next_non_slot_from(&self, now: u64) -> u64 {
        let bg_end = if self.bg.live() { self.bg.end } else { NEVER };
        first_from(now, [self.search_at, bg_end])
    }

    /// The next background slot, if it comes in `now..stop` and before the
    /// clock that closes the window.
    pub(super) fn next_bg_slot(&self, now: u64, stop: u64) -> Option<u64> {
        let at = self.bg.next;
        (self.bg.live() && now <= at && at < stop.min(self.bg.end)).then_some(at)
    }

    pub(super) const fn sprite_slot_reserved(&self, now: u64) -> bool {
        self.sprite_start <= now && now < self.sprite_reserved_until
    }

    fn start_search(&mut self, tick: RasterTick, end: u64) {
        // The budget stops at the window start, before the first search strobe.
        self.sprite_budget = tick.master.saturating_sub(self.sprite_start);
        self.sprite_start = NEVER;
        self.sprite_reserved_until = 0;
        self.fetch_cells = core::mem::take(&mut self.next_cells);
        self.sprite_pixels.fill(0);
        self.search_entry = 0;
        self.search_end = end;
        self.search_at = tick.master + 4 * u64::from(tick.divider);
        if self.search_at > end {
            self.search_at = NEVER;
        }
    }
}

const fn sprite_cost(mwr: u8) -> u64 {
    [4, 4, 8, 16][((mwr >> 2) & 3) as usize]
}

impl Vdc {
    pub(super) fn start_render_work(&mut self, tick: RasterTick, end: u64, relative: u16) {
        let r = &self.s.raster;
        let render = &mut self.s.render;
        let line_end = tick.master + u64::from(tick.line_clocks - tick.h);
        if r.vdisplay() && !r.burst {
            render.bg.start(tick, end.min(line_end), r.bx, r.by, r.mwr);
        }
        if !r.burst && (r.vdisplay() || relative == tick.frame_lines - 1) {
            let end = (end - 8 * u64::from(tick.divider)).min(line_end);
            render.start_search(tick, end);
        }
    }

    pub(super) fn finish_render_work(&mut self, tick: RasterTick) {
        if tick.master == self.s.render.search_at {
            self.search_sprite(tick);
        }
        let bg = &self.s.render.bg;
        if bg.live() && tick.master == bg.next && tick.master <= bg.end {
            self.bg_slot(tick);
        }
        let bg = &mut self.s.render.bg;
        if bg.live() && tick.master >= bg.end {
            bg.next = NEVER;
        }
    }

    pub(super) fn bg_slot(&mut self, tick: RasterTick) {
        let bg = &self.s.render.bg;
        let mode = self.s.raster.mwr & 3;
        let pattern = (bg.word << 4) | u16::from(bg.pattern_row);
        match bg.slot {
            1 if mode != 3 => {
                self.s.render.bg.word = self.fetch_vram(bg.bat_row + bg.column, BusOwner::Display);
            }
            3 if mode == 3 => {
                self.s.render.bg.word = self.fetch_vram(bg.bat_row + bg.column, BusOwner::Display);
            }
            5 if mode != 3 => self.s.render.bg.pair = self.fetch_vram(pattern, BusOwner::Display),
            7 => {
                let (first, second) = if mode == 3 {
                    (self.fetch_vram(pattern, BusOwner::Display), 0)
                } else {
                    (bg.pair, self.fetch_vram(pattern + 8, BusOwner::Display))
                };
                self.decode_bg(first, second);
            }
            _ => {}
        }
        let bg = &mut self.s.render.bg;
        bg.slot = (bg.slot + 1) & 7;
        bg.next = tick.master + u64::from(tick.divider);
    }

    fn decode_bg(&mut self, first: u16, second: u16) {
        let bg = &mut self.s.render.bg;
        let base = usize::from(bg.groups) * 8;
        let palette = (bg.word >> 8).to_le_bytes()[0] & 0xf0;
        if let Some(pixels) = bg.pixels.get_mut(base..base + 8) {
            for (shift, pixel) in pixels.iter_mut().rev().enumerate() {
                *pixel = palette | bg_pen(first, second, shift);
            }
            bg.groups += 1;
        }
        bg.column = (bg.column + 1) & bg.column_mask;
    }

    fn search_sprite(&mut self, tick: RasterTick) {
        let entry = self.s.render.search_entry;
        if entry == 0 {
            self.fetch_sprites(tick.divider);
            let relative = self.s.raster.relative();
            // External frame length and the ten-bit SATB coordinates bound this row.
            let row = ((u32::from(relative) + 1) % u32::from(tick.frame_lines)).min(1024);
            self.s.render.search_row = i16::try_from(row).unwrap_or(1024);
        }
        self.test_sprite(entry);
        let render = &mut self.s.render;
        render.search_entry += 1;
        let next = tick.master + 4 * u64::from(tick.divider);
        render.search_at =
            if next <= render.search_end && usize::from(render.search_entry) < SATB_ENTRIES {
                next
            } else {
                NEVER
            };
    }

    fn test_sprite(&mut self, entry: u8) {
        let start = usize::from(entry) * 4;
        let y = i16::from_le_bytes((self.satb.get(start).unwrap_or_default() & 1023).to_le_bytes())
            - 64;
        let x =
            i16::from_le_bytes((self.satb.get(start + 1).unwrap_or_default() & 1023).to_le_bytes())
                - 32;
        let pattern = self.satb.get(start + 2).unwrap_or_default() & 0x07ff;
        let attribute = self.satb.get(start + 3).unwrap_or_default();
        let sprite = SpritePattern::new(pattern, attribute);
        let row = self.s.render.search_row - y;
        let Ok(row) = u16::try_from(row) else { return };
        if row >= sprite.height {
            return;
        }
        let attributes = (attribute.to_le_bytes()[0] & 0x8f)
            | (u8::from(sprite.hflip) << 4)
            | (u8::from(entry == 0) << 5)
            | (((pattern & 1).to_le_bytes()[0]) << 6);
        for column in 0..sprite.columns {
            let cell = Cell {
                x: x + 16 * i16::from_le_bytes(column.to_le_bytes()),
                address: sprite.address(row, column),
                attributes,
            };
            if !self.s.render.next_cells.push(cell) {
                self.s.render.overflow = true;
                break;
            }
        }
    }

    fn fetch_sprites(&mut self, divider: u8) {
        let mwr = self.s.raster.mwr;
        let available = self.s.render.sprite_budget / (u64::from(divider) * sprite_cost(mwr));
        for i in 0..self.s.render.fetch_cells.len {
            if u64::from(i) >= available {
                break;
            }
            let cell = self.s.render.fetch_cells.cells[usize::from(i)];
            let planes = sprite_planes(
                cell.address,
                u16::from((mwr >> 2) & 3),
                cell.attributes & 0x40 != 0,
                |address| self.fetch_vram(address, BusOwner::Display),
            );
            self.decode_sprite(cell, planes);
        }
    }

    fn decode_sprite(&mut self, cell: Cell, planes: [u16; 4]) {
        let contributes = (u16::from(cell.attributes & 15) << 4)
            | if cell.attributes & 0x80 == 0 {
                0
            } else {
                FOREGROUND
            }
            | if cell.attributes & 0x20 == 0 {
                0
            } else {
                ENTRY_ZERO
            };
        for screen in 0..16_u8 {
            let shift = if cell.attributes & 0x10 == 0 {
                15 - screen
            } else {
                screen
            };
            let color = sprite_pen(planes, usize::from(shift));
            if color == 0 {
                continue;
            }
            let Ok(x) = usize::try_from(cell.x + i16::from(screen)) else {
                continue;
            };
            if let Some(pixel) = self.s.render.sprite_pixels.get_mut(x) {
                if *pixel == 0 {
                    *pixel = contributes | color;
                } else if *pixel & ENTRY_ZERO != 0 && contributes & ENTRY_ZERO == 0 {
                    *pixel |= COLLISION;
                }
            }
        }
    }

    pub(super) fn mix_dot(&mut self, x: u16) -> Pixel {
        let layers = self.s.raster.layers;
        if layers == 0 {
            return Pixel::DISABLED;
        }
        let bg = if layers & 0x80 == 0 {
            0
        } else {
            self.s.render.bg.pixel(x)
        };
        let sprite = if layers & 0x40 == 0 {
            0
        } else {
            self.s
                .render
                .sprite_pixels
                .get(usize::from(x))
                .copied()
                .unwrap_or(0)
        };
        if sprite & COLLISION != 0 {
            self.raise(0, self.s.regs[CR] & 1 != 0);
        }
        let bg_color = bg & 15;
        if sprite & 15 != 0 && (bg_color == 0 || sprite & FOREGROUND != 0) {
            Pixel {
                index: 0x100 | (sprite & 0xff),
                layer: Layer::Sprite {
                    foreground: sprite & FOREGROUND != 0,
                },
            }
        } else if bg_color != 0 {
            Pixel {
                index: u16::from(bg),
                layer: Layer::Background,
            }
        } else {
            Pixel::BACKDROP
        }
    }
}
