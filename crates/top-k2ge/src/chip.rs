// SPDX-License-Identifier: MPL-2.0
//! Register decode, line timing and latches. See the crate header for the
//! quirk numbers cited below.
use top_state::Pod;

/// LCD columns.
pub const WIDTH: usize = 160;
/// Visible LCD lines.
pub const HEIGHT: usize = 152;
/// Bytes of the `$8000..=$BFFF` aperture.
pub const APERTURE: usize = 0x4000;
/// One master/video clock is two scheduler ticks.
pub const CLOCK_TICKS: u64 = 2;
/// Clocks per raster line (quirk 8).
pub const LINE_CLOCKS: u64 = 515;
/// Clocks from line start to the end of drawing (quirk 9).
pub const DRAW_CLOCKS: u64 = 480;
/// Ticks per raster line.
pub const LINE_TICKS: u64 = LINE_CLOCKS * CLOCK_TICKS;
/// Ticks from line start to the end of drawing.
pub const DRAW_TICKS: u64 = DRAW_CLOCKS * CLOCK_TICKS;

/// Which graphics chip the board carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Monochrome Neo Geo Pocket.
    K1ge,
    /// Neo Geo Pocket Color.
    K2ge,
}

// Aperture offsets, relative to $8000.
pub(crate) const CONTROL: usize = 0x000;
pub(crate) const WINDOW_ORIGIN: usize = 0x002;
pub(crate) const WINDOW_SIZE: usize = 0x004;
pub(crate) const REF: usize = 0x006;
pub(crate) const RASTER_H: usize = 0x008;
pub(crate) const RASTER_V: usize = 0x009;
pub(crate) const STATUS: usize = 0x010;
pub(crate) const OUTSIDE: usize = 0x012;
pub(crate) const SPRITE_OFFSET: usize = 0x020;
pub(crate) const PRIORITY: usize = 0x030;
pub(crate) const SCROLL: usize = 0x032;
pub(crate) const LUT: usize = 0x100;
pub(crate) const LUT_END: usize = 0x118;
pub(crate) const BACKGROUND: usize = 0x118;
pub(crate) const PALETTE: usize = 0x200;
pub(crate) const PALETTE_END: usize = 0x400;
pub(crate) const LED: usize = 0x400;
pub(crate) const LED_CYCLE: usize = 0x402;
pub(crate) const RESET: usize = 0x7e0;
pub(crate) const MODE: usize = 0x7e2;
pub(crate) const GATE: usize = 0x7f0;
pub(crate) const PORT: usize = 0x7fe;
pub(crate) const SPRITES: usize = 0x800;
pub(crate) const SELECTORS: usize = 0xc00;
pub(crate) const SELECTOR_ALIAS: usize = 0xc40;
pub(crate) const MAPS: usize = 0x1000;
pub(crate) const PATTERNS: usize = 0x2000;

const RESET_KEY: u8 = 0x52;
const PORT_VALUE: u8 = 0x3f;
const MIN_TERMINAL: u8 = 152;
const DEFAULT_TERMINAL: u8 = 0xc6;

/// What the board does with one byte write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Write {
    /// The address is read-only, reserved or absent on this chip.
    Ignore,
    /// Store the byte at an aperture offset.
    Store(usize, u8),
    /// A scalar register changed. Refresh the interrupt and timer pins.
    Control,
    /// Restore [`register_defaults`] into the aperture and refresh the pins.
    Reset,
}

/// A register or memory region of the aperture.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Region {
    Control,
    Terminal,
    Raster,
    Status,
    Port,
    /// Next-line latch, or a plain register, stored raw.
    Latched,
    /// Shade LUT byte or reserved pixel-zero slot.
    Lut,
    Palette,
    Led,
    ResetKey,
    Mode,
    Plain,
    Selector,
    Alias,
    Unmapped,
}

fn region(kind: Kind, off: usize) -> Region {
    let color = kind == Kind::K2ge;
    match off {
        CONTROL => Region::Control,
        REF => Region::Terminal,
        RASTER_H | RASTER_V => Region::Raster,
        STATUS => Region::Status,
        // Window origin and size, outside index, sprite offset, plane order,
        // scroll and background control are latched at the next line.
        o if (WINDOW_ORIGIN..WINDOW_ORIGIN + 4).contains(&o) => Region::Latched,
        OUTSIDE | PRIORITY | BACKGROUND => Region::Latched,
        o if (SPRITE_OFFSET..SPRITE_OFFSET + 2).contains(&o) => Region::Latched,
        o if (SCROLL..SCROLL + 4).contains(&o) => Region::Latched,
        o if (LUT..LUT_END).contains(&o) => Region::Lut,
        o if (PALETTE..PALETTE_END).contains(&o) && color => Region::Palette,
        LED | LED_CYCLE => Region::Led,
        RESET => Region::ResetKey,
        MODE if color => Region::Mode,
        GATE => Region::Plain,
        PORT => Region::Port,
        o if (SPRITES..SPRITES + 0x100).contains(&o) => Region::Plain,
        o if (SELECTORS..SELECTORS + 0x40).contains(&o) && color => Region::Selector,
        o if (SELECTOR_ALIAS..SELECTOR_ALIAS + 0xc0).contains(&o) && color => Region::Alias,
        o if (MAPS..APERTURE).contains(&o) => Region::Plain,
        _ => Region::Unmapped,
    }
}

/// How the chip treats a byte write to one aperture offset when no bus beat issues it,
/// as the debugger's mutation facet asks (`docs/debug-mutation.md` §4.3.2). It follows the
/// access classes of the crate header: quirk 1 (reserved and read-only addresses), quirk 5
/// (shade slots and palette bytes), quirk 7 (the mode write privilege) and the register map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// The chip stores the byte, after its own normalisation, at the same offset or at the
    /// selector a K2GE repeat address aliases.
    Storage,
    /// A scalar register (control, terminal line, graphics reset). Writing it refreshes the
    /// interrupt and timer pins or restores the register defaults, which no stored byte
    /// reproduces.
    Scalar,
    /// A read-only register: raster position, status, reserved input port. Writes are lost.
    ReadOnly,
    /// A reserved pixel-zero shade slot. Writes are lost and reads return zero.
    Reserved,
    /// The K2GE mode register and the reported mode write gate (`$87F0`, stored by both
    /// chips). Their authorisation is U-1340 and a debugger edit has no bus beat.
    Privileged,
    /// No register or memory at that offset on this chip: unmapped, or a K2GE-only
    /// aperture on a K1GE.
    Absent,
}

/// The access class of aperture offset `off` on `kind` for a byte write.
#[must_use]
pub fn access(kind: Kind, off: usize) -> Access {
    if off == GATE {
        return Access::Privileged;
    }
    match region(kind, off) {
        Region::Control | Region::Terminal | Region::ResetKey => Access::Scalar,
        Region::Raster | Region::Status | Region::Port => Access::ReadOnly,
        Region::Lut if off % 4 == 0 => Access::Reserved,
        Region::Mode => Access::Privileged,
        Region::Unmapped => Access::Absent,
        _ => Access::Storage,
    }
}

/// Reset-time register bytes written into the aperture. Pixel-zero shade
/// slots are reserved and keep reading zero (quirk 1).
pub fn register_defaults() -> impl Iterator<Item = (usize, u8)> {
    let fixed = [
        (WINDOW_ORIGIN, 0),
        (WINDOW_ORIGIN + 1, 0),
        (WINDOW_SIZE, 0xff),
        (WINDOW_SIZE + 1, 0xff),
        (OUTSIDE, 0),
        (SPRITE_OFFSET, 0),
        (SPRITE_OFFSET + 1, 0),
        (PRIORITY, 0),
        (SCROLL, 0),
        (SCROLL + 1, 0),
        (SCROLL + 2, 0),
        (SCROLL + 3, 0),
        (BACKGROUND, 7),
        (LED, 0xff),
        (LED_CYCLE, 0x80),
    ];
    let luts = (LUT..LUT_END).map(|o| (o, if o % 4 == 0 { 0 } else { 7 }));
    fixed.into_iter().chain(luts)
}

/// Registers sampled once per line (quirk 10).
#[derive(Clone, Copy, Pod)]
pub(crate) struct Latch {
    #[id(1)]
    pub window_origin: [u8; 2],
    #[id(2)]
    pub window_size: [u8; 2],
    #[id(3)]
    pub scroll: [u8; 4],
    #[id(4)]
    pub sprite_offset: [u8; 2],
    #[id(5)]
    pub priority: u8,
    #[id(6)]
    pub background: u8,
    #[id(7)]
    pub outside: u8,
}

impl Latch {
    const RESET: Self = Self {
        window_origin: [0; 2],
        window_size: [0xff; 2],
        scroll: [0; 4],
        sprite_offset: [0; 2],
        priority: 0,
        background: 7,
        outside: 0,
    };

    fn sample(vram: &[u8]) -> Self {
        let byte = |o: usize| vram[o];
        Self {
            window_origin: [byte(WINDOW_ORIGIN), byte(WINDOW_ORIGIN + 1)],
            window_size: [byte(WINDOW_SIZE), byte(WINDOW_SIZE + 1)],
            scroll: [
                byte(SCROLL),
                byte(SCROLL + 1),
                byte(SCROLL + 2),
                byte(SCROLL + 3),
            ],
            sprite_offset: [byte(SPRITE_OFFSET), byte(SPRITE_OFFSET + 1)],
            priority: byte(PRIORITY) & 0x80,
            background: byte(BACKGROUND),
            outside: byte(OUTSIDE),
        }
    }
}

/// A sprite record resolved at the start of a visible line.
#[derive(Clone, Copy, Default, Pod)]
pub(crate) struct Sprite {
    /// Tile, depth, LUT select and flips, as stored.
    #[id(1)]
    pub attr: u16,
    #[id(2)]
    pub x: u8,
    #[id(3)]
    pub y: u8,
    #[id(4)]
    pub palette: u8,
}

/// What the raster holds at a cut, as [`Kge::raster_view`] copies it. The latched fields
/// are the values the line in progress samples at its start (quirk 10), which can differ
/// from the register bytes in the aperture until the next line begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RasterView {
    /// The raster line counter, 0..=terminal.
    pub line: u8,
    /// The inclusive terminal line (`REF`), at least 152.
    pub terminal: u8,
    /// `$8000`: bit 7 enables VINT, bit 6 enables HINT.
    pub control: u8,
    /// The horizontal-blank pin is asserted.
    pub horizontal: bool,
    /// The line is in its drawing phase (visible lines only).
    pub drawing: bool,
    /// Columns of the line buffer already produced for the current line.
    pub rendered: u8,
    /// Latched window origin X, Y.
    pub window_origin: [u8; 2],
    /// Latched window size X, Y.
    pub window_size: [u8; 2],
    /// Latched scroll: plane 1 X, Y then plane 2 X, Y.
    pub scroll: [u8; 4],
    /// Latched global sprite offset X, Y.
    pub sprite_offset: [u8; 2],
    /// Latched plane order, bit 7 (`$8030`).
    pub priority: u8,
    /// Latched background control (`$8118`).
    pub background: u8,
    /// Latched outside-window control (`$8012`).
    pub outside: u8,
}

/// Raster timing, the effective registers of the line being drawn and its
/// partial pixel buffer. Everything else lives in the board's aperture.
#[derive(Clone, Copy, Pod)]
pub struct Kge {
    /// Tick of the next timing event.
    #[id(1)]
    pub next: u64,
    #[id(2)]
    pub(crate) line: u8,
    #[id(3)]
    pub(crate) terminal: u8,
    #[id(4)]
    pub(crate) control: u8,
    /// The horizontal-blank pin is asserted (quirk 9).
    #[id(5)]
    pub(crate) horizontal: bool,
    /// The next event is the end of drawing on a visible line.
    #[id(6)]
    pub(crate) drawing_end: bool,
    #[id(7)]
    pub(crate) latch: Latch,
    #[id(8)]
    pub(crate) sprites: [Sprite; 64],
    #[id(9)]
    pub(crate) pixels: [u16; WIDTH],
    /// Columns of `pixels` already produced for the current line.
    #[id(10)]
    pub(crate) rendered: u8,
}

impl Default for Kge {
    fn default() -> Self {
        Self::new()
    }
}

impl Kge {
    /// Power-on state: the end of a pretend line 151 falls on tick zero, so
    /// the first event enters vertical blank.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            next: 0,
            line: 151,
            terminal: DEFAULT_TERMINAL,
            control: 0,
            horizontal: false,
            drawing_end: false,
            latch: Latch::RESET,
            sprites: [Sprite {
                attr: 0,
                x: 0,
                y: 0,
                palette: 0,
            }; 64],
            pixels: [0; WIDTH],
            rendered: 160,
        }
    }

    /// The raster line counter.
    #[must_use]
    pub const fn line(&self) -> u8 {
        self.line
    }

    /// Vertical interrupt output level, high when idle (quirk 9).
    #[must_use]
    pub const fn vint_idle(&self) -> bool {
        self.line < MIN_TERMINAL || self.control & 0x80 == 0
    }

    /// Horizontal-blank pin level, high when idle.
    #[must_use]
    pub const fn hint_idle(&self) -> bool {
        !self.horizontal || self.control & 0x40 == 0
    }

    /// A read-only copy of the raster scalars and the registers the line in progress
    /// latched, for the debugger's viewers. It reads nothing through the bus.
    #[must_use]
    pub const fn raster_view(&self) -> RasterView {
        RasterView {
            line: self.line,
            terminal: self.terminal,
            control: self.control,
            horizontal: self.horizontal,
            drawing: self.drawing_end,
            rendered: self.rendered,
            window_origin: self.latch.window_origin,
            window_size: self.latch.window_size,
            scroll: self.latch.scroll,
            sprite_offset: self.latch.sprite_offset,
            priority: self.latch.priority,
            background: self.latch.background,
            outside: self.latch.outside,
        }
    }

    /// Whether this scalar state can occur at an exclusive cut. `next` is
    /// the earliest event not yet applied.
    #[must_use]
    pub fn valid_at(&self, cut: u64, kind: Kind) -> bool {
        if self.control & 0x3f != 0 || self.terminal < MIN_TERMINAL || self.rendered > 160 {
            return false;
        }
        let top = if kind == Kind::K2ge { 0x0fff } else { 7 };
        if self.pixels.iter().any(|&p| p > top) {
            return false;
        }
        // A snapshot stores a four-bit selector, and none on K1GE.
        let palette_top = if kind == Kind::K2ge { 15 } else { 0 };
        if self.sprites.iter().any(|s| s.palette > palette_top) {
            return false;
        }
        let limit = match (self.line, self.drawing_end, self.horizontal) {
            (0..=151, true, false) => DRAW_TICKS,
            (0..=150, false, true) | (151, false, false) => LINE_TICKS - DRAW_TICKS,
            (152.., false, _) => LINE_TICKS,
            _ => return false,
        };
        // A visible line that has finished drawing has a complete buffer.
        if self.line < 152 && !self.drawing_end && self.rendered != 160 {
            return false;
        }
        self.next >= cut && self.next - cut < limit
    }

    /// Apply the timing event at `self.next`. `vram` is the aperture.
    /// `emit` receives a finished visible line.
    pub fn advance(&mut self, kind: Kind, vram: &[u8], at: u64, emit: &mut impl FnMut(u8, &[u16])) {
        if self.drawing_end {
            self.render_to(kind, vram, WIDTH);
            emit(self.line, &self.pixels);
            self.horizontal = self.line <= 150;
            self.drawing_end = false;
            self.next = at.saturating_add(LINE_TICKS - DRAW_TICKS);
            return;
        }
        self.line = if self.line >= self.terminal {
            0
        } else {
            self.line + 1
        };
        self.horizontal = self.line == self.terminal;
        self.drawing_end = usize::from(self.line) < HEIGHT;
        self.next = at.saturating_add(if self.drawing_end {
            DRAW_TICKS
        } else {
            LINE_TICKS
        });
        self.latch = Latch::sample(vram);
        if self.drawing_end {
            self.snapshot_sprites(kind, vram);
            self.rendered = 0;
        }
    }

    /// Ticks into the current raster line.
    fn elapsed(&self, at: u64) -> u64 {
        let length = if self.drawing_end {
            DRAW_TICKS
        } else {
            LINE_TICKS
        };
        // `next` is `length` after the line start in either phase.
        (at.saturating_add(length)).saturating_sub(self.next)
    }

    /// Bring the line buffer up to the column displayed at tick `at`.
    pub fn catch_up(&mut self, kind: Kind, vram: &[u8], at: u64) {
        if self.drawing_end {
            let clocks = self.elapsed(at) / CLOCK_TICKS;
            // Fewer than 480 clocks elapse in this phase.
            let column = usize::try_from(clocks / 3).unwrap_or(WIDTH);
            self.render_to(kind, vram, column.min(WIDTH));
        }
    }

    fn readback(&self, off: usize, at: u64) -> u8 {
        match off {
            RASTER_H => {
                let clocks = (self.elapsed(at) / CLOCK_TICKS).min(LINE_CLOCKS - 1);
                u8::try_from((LINE_CLOCKS - clocks) >> 2).unwrap_or(u8::MAX)
            }
            _ => self.line,
        }
    }

    /// Byte read at aperture offset `off` at tick `at`.
    #[must_use]
    pub fn read(&self, kind: Kind, vram: &[u8], off: usize, at: u64) -> u8 {
        match region(kind, off) {
            Region::Control => self.control,
            Region::Terminal => self.terminal,
            Region::Raster => self.readback(off, at),
            Region::Status => u8::from(self.line >= MIN_TERMINAL) << 6,
            Region::Port => PORT_VALUE,
            Region::Lut if off % 4 == 0 => 0,
            Region::Alias | Region::Unmapped => 0,
            _ => vram[off],
        }
    }

    /// The byte the chip would store for a write of `value` at aperture offset `off`, and
    /// where, for an offset whose [`access`] is [`Access::Storage`]. Anything else is `None`
    /// and changes nothing. The chip catches the line up exactly as for a bus write, so the
    /// columns already drawn keep the old contents. The caller stores the byte.
    pub fn debug_store(
        &mut self,
        kind: Kind,
        vram: &[u8],
        off: usize,
        value: u8,
        at: u64,
    ) -> Option<(usize, u8)> {
        if access(kind, off) != Access::Storage {
            return None;
        }
        match self.write(kind, vram, off, value, at) {
            Write::Store(stored, byte) => Some((stored, byte)),
            _ => None,
        }
    }

    /// Decode one byte write. Catches the line up first when the byte lands
    /// in state the renderer reads live. Scalar registers change here. Any
    /// other store is returned for the board to apply.
    pub fn write(&mut self, kind: Kind, vram: &[u8], off: usize, value: u8, at: u64) -> Write {
        match region(kind, off) {
            Region::Control => {
                self.control = value & 0xc0;
                Write::Control
            }
            Region::Terminal => {
                self.terminal = value.max(MIN_TERMINAL);
                Write::Ignore
            }
            Region::Raster | Region::Status | Region::Port | Region::Unmapped => Write::Ignore,
            Region::Latched | Region::Led | Region::Selector => {
                let value = if off == LED { value | 7 } else { value };
                Write::Store(off, value)
            }
            Region::Plain => {
                // Maps and patterns are read live while a line is drawn.
                if off >= MAPS {
                    self.catch_up(kind, vram, at);
                }
                Write::Store(off, value)
            }
            Region::Alias => Write::Store(SELECTORS + (off & 0x3f), value),
            Region::Lut if off % 4 == 0 => Write::Ignore,
            Region::ResetKey => {
                if value != RESET_KEY {
                    return Write::Ignore;
                }
                self.catch_up(kind, vram, at);
                self.control = 0;
                self.terminal = DEFAULT_TERMINAL;
                Write::Reset
            }
            Region::Lut | Region::Palette | Region::Mode => {
                self.catch_up(kind, vram, at);
                // The high palette byte keeps only its low nibble (quirk 5).
                let value = if off & 1 == 1 && matches!(region(kind, off), Region::Palette) {
                    value & 0x0f
                } else if off == MODE {
                    value & 0x80
                } else {
                    value
                };
                Write::Store(off, value)
            }
        }
    }
}

/// Convert a [`Kge`] output pixel to 8-bit RGB. K1GE shades 0..=7 map to
/// equal intensities from white down to black (quirk 5). K2GE words expand
/// each nibble by 17.
#[must_use]
pub fn rgb8(kind: Kind, pixel: u16) -> [u8; 3] {
    match kind {
        Kind::K1ge => {
            let level = 7 - (pixel & 7);
            let v = u8::try_from((level * 255 + 3) / 7).unwrap_or(u8::MAX);
            [v; 3]
        }
        Kind::K2ge => {
            let nibble = |shift: u16| u8::try_from((pixel >> shift) & 15).unwrap_or(0) * 17;
            [nibble(0), nibble(4), nibble(8)]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_sprite_palettes_no_snapshot_can_hold() {
        for kind in [Kind::K1ge, Kind::K2ge] {
            let mut kge = Kge::new();
            assert!(kge.valid_at(0, kind));
            kge.sprites[9].palette = 15;
            assert_eq!(kge.valid_at(0, kind), kind == Kind::K2ge);
            kge.sprites[9].palette = 16;
            assert!(!kge.valid_at(0, kind));
        }
    }
}
