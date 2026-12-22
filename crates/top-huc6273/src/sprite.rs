// SPDX-License-Identifier: MPL-2.0

//! Aurora sprite engine. The chip register map and SCT layout are in the
//! crate specification, quirks 2 and 22–23. SCT words use the shared packed
//! texture aperture (quirk 5). The front end schedules each step and raises
//! SPDONE at list completion (quirk 25).
//!
//! Pending U-1757 measurements, clip intervals are half-open, screen origins
//! are sign-extended, source samples wrap within a texture bank, and a depth
//! rejection suppresses both color and collision. The parameter offset uses
//! the packed-word unit and wraps inside its bank.

use top_state::{StateError, pod_struct};

use crate::pixel::{PixelEngine, TextureMemory, Work};

const IDLE: u8 = 0;
const START: u8 = 1;
const SCAN: u8 = 2;
const LOAD: u8 = 3;
const START_DRAWING: u8 = 4;
const DRAWING: u8 = 5;
const DONE: u8 = 6;
const TEXTURE_ADDRESS: u32 = 0x1f_ffff;
const SCT_STRIDE: u32 = 32;
const MAX_COUNT: u16 = 2048;
const CLIP_MASKS: [u16; 4] = [0x01ff, 0x00ff, 0x01ff, 0x00ff];
const ENTRY_WORDS: [usize; 5] = [1, 6, 7, 12, 14];

/// Live chip-wide overrides for sprite visibility.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpriteFlags {
    /// GSTD forces visible output, overriding both ghost controls.
    pub force_visible: bool,
    /// FGST suppresses color even for sprites without PDD.
    pub force_ghost: bool,
}

/// Scalar sprite continuation, including an SCT entry and its current row.
#[derive(Clone, Copy)]
pub struct SpriteState {
    cursor: u32,
    remaining: u16,
    phase: u8,
    entry: [u16; 14],
    clip: [u16; 4],
    collision: [u16; 2],
    x: u16,
    y: u16,
    row: [u16; 4],
}

pod_struct!(SpriteState {
    1 => cursor: u32 => 0..0x0020_0000,
    2 => remaining: u16 => 0..2049,
    3 => phase: u8 => 0..7,
    4 => entry: [u16; 14],
    5 => clip: [u16; 4],
    6 => collision: [u16; 2],
    7 => x: u16 => 0..256,
    8 => y: u16 => 0..256,
    9 => row: [u16; 4],
});

impl Default for SpriteState {
    fn default() -> Self {
        Self {
            cursor: 0,
            remaining: 0,
            phase: IDLE,
            entry: [0; 14],
            clip: [0, 255, 0, 255],
            collision: [0; 2],
            x: 0,
            y: 0,
            row: [0; 4],
        }
    }
}

impl SpriteState {
    /// # Errors
    /// Rejects inconsistent list, register or pixel state.
    pub fn validate(&self) -> Result<(), StateError> {
        if self.cursor > TEXTURE_ADDRESS
            || self.cursor & (SCT_STRIDE - 1) != 0
            || self.remaining > MAX_COUNT
            || self.phase > DONE
            || (self.remaining == 0) != matches!(self.phase, IDLE | DONE)
            || self.x > 255
            || self.y > 255
            || self
                .clip
                .iter()
                .zip(CLIP_MASKS)
                .any(|(&reg, mask)| reg & !mask != 0)
            || matches!(self.phase, LOAD | START_DRAWING | DRAWING)
                && !(1..=4).contains(&self.level())
            || self.phase == DRAWING && (self.x >= self.width() || self.y >= self.height())
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    const fn level(&self) -> usize {
        (self.entry[0] >> 13) as usize
    }

    const fn width(&self) -> u16 {
        (self.entry[4] & 255) + 1
    }

    const fn height(&self) -> u16 {
        (self.entry[4] >> 8) + 1
    }
}

/// Sprite list cursor, SCT latch, live sprite registers, and collision results.
#[derive(Default)]
pub struct SpriteEngine {
    state: SpriteState,
}

impl SpriteEngine {
    /// Creates an idle sprite engine with the reset clip window.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Stops processing and restores sprite register defaults.
    pub fn reset(&mut self) {
        self.state = SpriteState::default();
    }

    /// Stops processing while preserving clip registers and collision results.
    pub fn restart(&mut self) {
        self.state.remaining = 0;
        self.state.phase = IDLE;
    }

    /// Current scalar continuation.
    #[must_use]
    pub const fn state(&self) -> &SpriteState {
        &self.state
    }

    /// Restores a sprite list and its exact drawing cursor.
    ///
    /// # Errors
    /// Rejects an invalid scalar continuation.
    pub fn load_state(&mut self, state: SpriteState) -> Result<(), StateError> {
        state.validate()?;
        self.state = state;
        Ok(())
    }

    /// Sprite phase for the host diagnostic register, in the range 0–6.
    #[must_use]
    pub const fn phase(&self) -> u8 {
        self.state.phase
    }

    /// Whether an enabled entry completed its load and has pixels pending.
    #[must_use]
    pub const fn active_drawing(&self) -> bool {
        matches!(self.state.phase, START_DRAWING | DRAWING)
    }

    /// Whether the list is active, including the final done cycle.
    #[must_use]
    pub const fn is_busy(&self) -> bool {
        self.state.phase != IDLE
    }

    /// Writes left, top, right or bottom (selectors 0 through 3).
    pub fn clip_write(&mut self, edge: u8, value: u16) {
        let index = usize::from(edge);
        if let Some(reg) = self.state.clip.get_mut(index) {
            *reg = value & CLIP_MASKS[index];
        }
    }

    /// Reads one live clip register.
    #[must_use]
    pub fn clip_read(&self, edge: u8) -> u16 {
        self.state.clip.get(usize::from(edge)).copied().unwrap_or(0)
    }

    /// Writes four collision result nibbles (groups 0–3 or 4–7).
    pub fn collision_write(&mut self, word: u8, value: u16) {
        if let Some(reg) = self.state.collision.get_mut(usize::from(word)) {
            *reg = value;
        }
    }

    /// Reads four collision result nibbles (groups 0–3 or 4–7).
    #[must_use]
    pub fn collision_read(&self, word: u8) -> u16 {
        self.state
            .collision
            .get(usize::from(word))
            .copied()
            .unwrap_or(0)
    }

    /// Latches the list start and count. The table address is in absolute
    /// texels (packed bytes), and a zero 11-bit count means 2048 entries.
    pub fn start(&mut self, table: u32, count: u16) {
        self.state.cursor = table & TEXTURE_ADDRESS & !(SCT_STRIDE - 1);
        let count = count & (MAX_COUNT - 1);
        self.state.remaining = if count == 0 { MAX_COUNT } else { count };
        self.state.phase = START;
        self.state.x = 0;
        self.state.y = 0;
    }

    /// Advances one sprite phase or draws one destination pixel.
    pub fn step(
        &mut self,
        pixel: &mut PixelEngine,
        texture: &TextureMemory,
        flags: SpriteFlags,
    ) -> Work {
        let cycles = match self.state.phase {
            START => {
                self.state.phase = SCAN;
                1
            }
            SCAN => {
                self.state.entry[0] = texture.read_packed(self.state.cursor);
                if (1..=4).contains(&self.state.level()) {
                    self.state.phase = LOAD;
                } else {
                    self.finish_entry();
                }
                1
            }
            LOAD => {
                let words = ENTRY_WORDS[self.state.level()];
                let mut address = self.state.cursor + 2;
                for word in &mut self.state.entry[1..words] {
                    *word = texture.read_packed(address);
                    address += 2;
                }
                self.state.phase = START_DRAWING;
                u32::try_from(words - 1).unwrap_or_default()
            }
            START_DRAWING => {
                self.state.x = 0;
                self.state.y = 0;
                self.state.phase = DRAWING;
                1
            }
            DRAWING => self.draw(pixel, texture, flags),
            DONE => {
                self.state.phase = IDLE;
                1
            }
            _ => 0,
        };
        Work { cycles }
    }

    fn finish_entry(&mut self) {
        self.state.remaining -= 1;
        self.state.cursor = (self.state.cursor + SCT_STRIDE) & TEXTURE_ADDRESS;
        self.state.phase = if self.state.remaining == 0 {
            DONE
        } else {
            SCAN
        };
    }

    fn draw(
        &mut self,
        pixel: &mut PixelEngine,
        texture: &TextureMemory,
        flags: SpriteFlags,
    ) -> u32 {
        let state = &mut self.state;
        let level = state.level();
        let entry = state.entry;
        let local_x = flipped(state.x, state.width(), entry[0] & 0x100 != 0);
        let local_y = flipped(state.y, state.height(), entry[0] & 0x200 != 0);
        let mut cycles = 4;
        if level == 4 && state.x == 0 {
            let bank = u32::from(entry[12] & 31) << 16;
            let mut offset = (entry[13] & !7).wrapping_mul(2).wrapping_add(local_y * 8);
            for word in &mut state.row {
                *word = texture.read_packed(bank | u32::from(offset));
                offset = offset.wrapping_add(2);
            }
            cycles += 4;
        }

        let x = sign_extend(entry[2], 10) + i32::from(state.x);
        let y = sign_extend(entry[3], 9) + i32::from(state.y);
        let [left, top, right, bottom] = state.clip.map(i32::from);
        if (left..right).contains(&x) && (top..bottom).contains(&y) {
            let texel = state.sample(texture, local_x, local_y);
            if texel != 0 {
                let attributes = entry[1];
                let depth = if level == 1 {
                    pixel.clear_z()
                } else {
                    entry[6]
                };
                let visible =
                    flags.force_visible || (!flags.force_ghost && attributes & 0x4000 == 0);
                let coord = [
                    u16::try_from(x).unwrap_or_default(),
                    u16::try_from(y).unwrap_or_default(),
                ];
                let collision = pixel.sprite_pixel(coord, texel, depth, attributes, visible);
                let group = (attributes >> 8) & 7;
                state.collision[usize::from(group / 4)] |= collision << ((group & 3) * 4);
            }
        }

        state.x += 1;
        if state.x == state.width() {
            state.x = 0;
            state.y += 1;
            if state.y == state.height() {
                state.y = 0;
                self.finish_entry();
            }
        }
        cycles
    }
}

impl SpriteState {
    fn sample(&self, texture: &TextureMemory, x: u16, y: u16) -> u16 {
        let level = self.level();
        let entry = self.entry;
        let (sx, sy) = if level <= 2 {
            (i32::from(x), i32::from(y))
        } else {
            let parameters = if level == 4 {
                self.row
            } else {
                [entry[8], entry[9], entry[10], entry[11]]
            };
            let [off_x, off_y, step_x, step_y] =
                parameters.map(|v| i32::from(i16::from_ne_bytes(v.to_ne_bytes())));
            let row = if level == 4 { 0 } else { i32::from(y) };
            let col = i32::from(x);
            (
                ((off_x << 8) + 128 + col * step_x - row * step_y) >> 8,
                ((off_y << 8) + 128 + col * step_y + row * step_x) >> 8,
            )
        };
        if level >= 3 {
            let width = i32::from(entry[7] & 255) + 1;
            let height = i32::from(entry[7] >> 8) + 1;
            if !(0..width).contains(&sx) || !(0..height).contains(&sy) {
                return 0;
            }
        }

        let bank = u32::from(entry[0] & 31) << 16;
        let tx = u32::try_from((i32::from(entry[5] & 255) + sx) & 255).unwrap_or_default();
        let ty = u32::try_from((i32::from(entry[5] >> 8) + sy) & 255).unwrap_or_default();
        texture.read(bank | (ty << 8) | tx)
    }
}

fn sign_extend(word: u16, bits: u32) -> i32 {
    let sign = 1 << (bits - 1);
    let value = i32::from(word) & ((1 << bits) - 1);
    (value ^ sign) - sign
}

fn flipped(coord: u16, len: u16, flip: bool) -> u16 {
    if flip { len - 1 - coord } else { coord }
}
