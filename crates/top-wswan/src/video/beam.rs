// SPDX-License-Identifier: MPL-2.0
//! The picture schedule of one frame: when registers and RAM are sampled, and
//! when a dot reaches the panel.
//!
//! `single-source (Mesen2)`, for a line of 256 clocks (U-4363):
//!
//! 1. **Registers** of the screens and of both windows are latched when the
//!    line starts. The sprite enable bit is read at clock 224.
//! 2. **Layers** of a visible line are composed at clock 224 from the RAM as
//!    it stands then.
//! 3. **Colours.** The dots of a line are shown during clocks 0 to 223 of the
//!    next line, one per clock. Palettes, shade table, back colour and palette
//!    RAM count as they stand at that clock.
//! 4. **Video mode.** The mode of port `0x60` is taken when line 0 starts.
//! 5. **Sprite table.** During line 144 one word per clock is copied, starting
//!    at the first sprite and wrapping inside the 512 bytes. Table base and
//!    first sprite are read for each word; the count is latched when the line
//!    starts.
//! 6. **End of the picture**, when line 145 starts or a shorter frame ends:
//!    the panel is white when it is off or asleep, or when the last line is
//!    255. With a last line below 144 it is white from that line down.
//!
//! `ref: Mesen2@b9fa69dd:Core/WS/WsPpu.cpp:59-127`,
//! `ref: Mesen2@b9fa69dd:Core/WS/WsPpu.cpp:299-310`,
//! `ref: Mesen2@b9fa69dd:Core/WS/WsPpu.cpp:478-487`,
//! `ref: Mesen2@b9fa69dd:Core/WS/WsPpu.h:88-118`.
//!
//! The owner calls [`Beam::show`] and [`Beam::copy_sprites`] before a write
//! that they depend on, with the clock of the write, so nothing runs per dot
//! in between.

use top_state::{MemBlock, Pod};

use super::{
    IconLatch, LcdControl, Registers, VideoMode, compose_layers, dot_colour,
    line::{LINE_DOTS, LayerDot, RAM_BYTES},
};
use crate::timing::{VBLANK_LINE, VISIBLE_LINES};

/// Dots of the picture.
pub const PICTURE_DOTS: usize = LINE_DOTS * VISIBLE_LINES as usize;
/// Bytes of its memory: a big-endian colour word for each dot, top line first.
pub const PICTURE_BYTES: usize = PICTURE_DOTS * 2;
/// A dot of a panel that shows nothing.
pub const WHITE: u16 = 0x0FFF;

/// Words of the sprite table.
const SPRITE_WORDS: usize = 256;

/// The state between the registers and the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Beam {
    /// Registers as the current line started.
    latched: Registers,
    mode: VideoMode,
    /// The last composed line.
    dots: [LayerDot; LINE_DOTS],
    /// Dots of it already shown.
    shown: usize,
    /// Copy of the sprite table, first drawn entry first.
    sprites: [u8; SPRITE_WORDS * 2],
    /// Words copied during the current line 144.
    copied: usize,
    sprite_count: u8,
}

/// A composed dot in a state: 0 for none, else 1 and the palette and index as
/// two hexadecimal digits.
const fn dot_code(dot: LayerDot) -> u16 {
    match dot {
        Some((palette, index)) => 1 + ((palette as u16) << 4 | index as u16),
        None => 0,
    }
}

const fn dot_from_code(code: u16) -> LayerDot {
    match code.checked_sub(1) {
        Some(dot) => Some((dot as u8 >> 4, dot as u8 & 0x0F)),
        None => None,
    }
}

/// A [`Beam`] in a state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct State {
    #[id(1)]
    latched: Registers,
    #[id(2)]
    mode: VideoMode,
    #[id(3)]
    dots: [u16; LINE_DOTS],
    #[id(4)]
    shown: u16,
    #[id(5)]
    sprites: [u8; SPRITE_WORDS * 2],
    #[id(6)]
    copied: u16,
    #[id(7)]
    sprite_count: u8,
}

impl State {
    /// Whether a beam can be in this state.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.dots.iter().all(|&code| code <= 0x100)
            && usize::from(self.shown) <= LINE_DOTS
            && usize::from(self.copied) <= SPRITE_WORDS
    }
}

impl Default for Beam {
    fn default() -> Self {
        Self {
            latched: Registers::default(),
            mode: VideoMode::Mono,
            dots: [None; LINE_DOTS],
            shown: 0,
            sprites: [0; SPRITE_WORDS * 2],
            copied: 0,
            sprite_count: 0,
        }
    }
}

impl Beam {
    #[must_use]
    pub fn state(&self) -> State {
        State {
            latched: self.latched,
            mode: self.mode,
            dots: self.dots.map(dot_code),
            shown: self.shown as u16,
            sprites: self.sprites,
            copied: self.copied as u16,
            sprite_count: self.sprite_count,
        }
    }

    /// Continues from a [valid](State::valid) state.
    pub fn restore(&mut self, state: &State) {
        *self = Self {
            latched: state.latched,
            mode: state.mode,
            dots: state.dots.map(dot_from_code),
            shown: state.shown.into(),
            sprites: state.sprites,
            copied: state.copied.into(),
            sprite_count: state.sprite_count,
        };
    }

    /// The copy of the sprite table.
    #[must_use]
    pub const fn sprites(&self) -> &[u8; 512] {
        &self.sprites
    }

    /// Registers latched at the start of the current line.
    #[must_use]
    pub const fn latched(&self) -> &Registers {
        &self.latched
    }

    /// Video mode latched at the start of line 0.
    #[must_use]
    pub const fn mode(&self) -> VideoMode {
        self.mode
    }

    /// Dots of the composed line already shown on the panel.
    #[must_use]
    pub const fn shown(&self) -> usize {
        self.shown
    }

    /// Words of the sprite table copied so far during line 144.
    #[must_use]
    pub const fn copied_sprite_words(&self) -> usize {
        self.copied
    }

    /// Sprite count latched at the start of line 144.
    #[must_use]
    pub const fn sprite_count(&self) -> u8 {
        self.sprite_count
    }

    /// Shows the dots due before clock `until` of line `regs.line`.
    pub fn show(
        &mut self,
        regs: &Registers,
        ram: &[u8; RAM_BYTES],
        until: u32,
        picture: &mut MemBlock,
    ) {
        let until = (until as usize).min(LINE_DOTS);
        let line = u32::from(regs.line);
        if self.shown >= until || line == 0 || line > VISIBLE_LINES {
            return;
        }
        let start = (line as usize - 1) * LINE_DOTS;
        let dots = &self.dots[self.shown..until];
        let stored = picture.update(2 * (start + self.shown), 2 * dots.len(), |row| {
            for (word, &dot) in row.chunks_exact_mut(2).zip(dots) {
                word.copy_from_slice(&dot_colour(regs, self.mode, ram, dot).to_be_bytes());
            }
        });
        debug_assert!(stored);
        self.shown = until;
    }

    /// Copies the words of the sprite table due before clock `until`, on line
    /// 144.
    pub fn copy_sprites(
        &mut self,
        regs: &Registers,
        colour_mode: bool,
        ram: &[u8; RAM_BYTES],
        until: u32,
    ) {
        let until = (until as usize).min(SPRITE_WORDS);
        if u32::from(regs.line) != VBLANK_LINE || self.copied >= until {
            return;
        }
        let base = usize::from(regs.sprite_table(colour_mode));
        let first = usize::from(regs.sprite_first & 0x7F) * 4;
        for at in self.copied * 2..until * 2 {
            self.sprites[at] = ram[base + ((first + at) & 0x1FF)];
        }
        self.copied = until;
    }

    /// Clock 224: composes the line if it is visible. The line before must
    /// have been shown.
    pub fn compose(&mut self, regs: &Registers, ram: &[u8; RAM_BYTES]) {
        if u32::from(regs.line) >= VISIBLE_LINES {
            return;
        }
        let sprites = regs.control & 0x04;
        let latched = Registers {
            control: (self.latched.control & !0x04) | sprites,
            sprite_count: self.sprite_count,
            ..self.latched
        };
        compose_layers(
            &latched,
            self.mode,
            ram,
            &self.sprites,
            regs.line,
            &mut self.dots,
        );
    }

    /// Starts line `regs.line`, with `mode` as port `0x60` selects it.
    pub fn begin_line(&mut self, regs: &Registers, mode: VideoMode) {
        self.latched = *regs;
        self.shown = 0;
        if regs.line == 0 {
            self.mode = mode;
        } else if u32::from(regs.line) == VBLANK_LINE {
            self.sprite_count = regs.sprite_count;
            self.copied = 0;
        }
    }
}

/// Ends the picture of a frame (point 6 of the module header).
pub fn finish(regs: &Registers, picture: &mut MemBlock) {
    let visible = if !LcdControl(regs.lcd_control).panel_on()
        || IconLatch(regs.icon_latch).panel_block_disabled()
        || regs.last_line == 0xFF
    {
        0
    } else {
        usize::from(regs.last_line) * LINE_DOTS
    };
    whiten(picture, visible);
}

/// Makes every dot from `first` on white.
pub fn whiten(picture: &mut MemBlock, first: usize) {
    if let Some(bytes) = picture.len().checked_sub(2 * first) {
        let stored = picture.update(2 * first, bytes, |dots| {
            for word in dots.chunks_exact_mut(2) {
                word.copy_from_slice(&WHITE.to_be_bytes());
            }
        });
        debug_assert!(stored);
    }
}
