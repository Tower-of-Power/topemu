// SPDX-License-Identifier: MPL-2.0

use super::color::pack;
use super::{
    C12M, CLEAR_COLOR, CLEAR_MASK, COLOR, COPY_BANK, COPY_X, COPY_Y, DisplayControl, FLAG_VALID,
    FRAME, HEIGHT_NARROW, HEIGHT_WIDE, IC_MASK, LATCHED_PIXEL, OLEN, PIXEL_CONTROL, PixelEngine,
    SWP, SWV, SwapTrigger, TextureMemory, WDM, WIDTH_WIDE, WORDS, Work, display_address, masked,
    memory_word,
};

const AUTO_SWAP: u16 = 1 << 8;
const HIDDEN_CLEAR: u16 = 1 << 7;
const VIDEO_OFF: u16 = 1 << 12;
const DISPLAY_TO_TEXTURE: u16 = 1 << 11;
const CLEAR_CYCLES: u32 = 134_000;

impl DisplayControl {
    /// Whether automatic swap was enabled in the latched display control.
    #[must_use]
    pub const fn auto_swap(self) -> bool {
        self.0 & AUTO_SWAP != 0
    }

    /// Number of Vblank starts between automatic frame-sync events.
    #[must_use]
    pub const fn frame_divisor(self) -> u16 {
        let divisor = self.0 & 63;
        if divisor == 0 { 64 } else { divisor }
    }
}

impl PixelEngine {
    /// Currently latched display control.
    #[must_use]
    pub const fn active_display(&self) -> DisplayControl {
        DisplayControl(self.state.active_display)
    }

    /// Current output size. The caller handles the chip's blanking and sync.
    #[must_use]
    pub const fn active_size(&self) -> (u16, u16) {
        if self.is_wide() {
            (WIDTH_WIDE, HEIGHT_WIDE)
        } else {
            (256, HEIGHT_NARROW)
        }
    }

    pub(super) const fn is_wide(&self) -> bool {
        self.state.active_pixel & WDM != 0
    }

    pub(super) const fn hidden_clear(&self) -> bool {
        !self.is_wide() && self.state.active_display & HIDDEN_CLEAR != 0
    }

    /// Services the matching software swap edge or a frame-sync swap.
    /// Returns true if buffer selection and latches changed or were reapplied.
    /// The caller fences access and then invokes the clear phase.
    pub fn swap(&mut self, control: DisplayControl, trigger: SwapTrigger) -> bool {
        let frame = self.state.regs[FRAME];
        let pending = frame & SWP != 0;
        let vertical = frame & SWV != 0;
        let service = match trigger {
            SwapTrigger::Hblank => pending && !vertical,
            SwapTrigger::Vsync => pending && vertical,
            SwapTrigger::FrameSync => self.active_display().auto_swap(),
        };
        if !service {
            return false;
        }
        if trigger != SwapTrigger::FrameSync {
            self.state.regs[FRAME] &= !SWP;
        }
        self.state.front = match (frame >> 1) & 3 {
            0 => 0,
            1 => 1,
            2 => self.state.front ^ 1,
            _ => self.state.front,
        };
        self.state.active_display = control.0 & !0x0040;
        self.state.active_pixel = self.state.regs[PIXEL_CONTROL] & LATCHED_PIXEL;
        self.state.active_ic_mask = self.state.regs[IC_MASK];
        true
    }

    /// Executes the clear operation of a serviced swap. The clear registers
    /// are sampled here so a write between swap request and clear is visible.
    pub fn clear_back(&mut self, texture: &mut TextureMemory) -> Work {
        let display = self.state.active_display;
        let mode = (display >> 9) & 3;
        if !matches!(mode, 1 | 2) {
            return Work::default();
        }

        let color = self.state.regs[CLEAR_COLOR];
        let mask = self.state.regs[CLEAR_MASK];
        let depth = self.clear_z();
        let geometry = CopyGeometry::from_engine(self);
        let mut depth_row = [0; 512];
        for word in depth_row.chunks_exact_mut(2) {
            word.copy_from_slice(&depth.to_be_bytes());
        }
        for at in (0..WORDS * 2).step_by(depth_row.len()) {
            let _ = self.z.write(at, &depth_row);
        }

        if mode == 1 {
            if display & DISPLAY_TO_TEXTURE != 0 {
                self.copy_display_to_texture(texture, geometry);
            }
            self.clear_constant(color, mask);
        } else {
            // In wide mode some physical words cannot be reached by
            // the logical copy rectangle. Clear those with the constant.
            for word in 0..WORDS {
                let stored = memory_word(self.back(), word);
                let replacement = geometry
                    .coords(word)
                    .and_then(|(x, y)| geometry.texel(x, y));
                let replacement = replacement.map_or(color, |texel| {
                    (color & !COLOR)
                        | shift_color(self.texture_color(texture.read(texel)), geometry.shift)
                });
                let _ = self
                    .back_mut()
                    .set16w(word, masked(stored, replacement, mask));
            }
        }
        Work {
            cycles: CLEAR_CYCLES,
        }
    }

    fn clear_constant(&mut self, color: u16, mask: u16) {
        if mask == 0 {
            return;
        }
        for word in 0..WORDS {
            let stored = memory_word(self.back(), word);
            let _ = self.back_mut().set16w(word, masked(stored, color, mask));
        }
    }

    fn copy_display_to_texture(&self, texture: &mut TextureMemory, geometry: CopyGeometry) {
        for y in 0..geometry.height {
            for x in 0..geometry.width {
                if let (Some(at), Some(texel)) = (display_address(x, y), geometry.texel(x, y)) {
                    let color = shift_color(memory_word(self.back(), at), geometry.shift);
                    texture.write(texel, self.display_to_texture(color));
                }
            }
        }
    }

    /// Emits the Aurora value on the video bus for one active raster
    /// coordinate. Scanning the front buffer performs hidden clear in place.
    #[must_use]
    pub fn scan_out(&mut self, line: u16, x: u16) -> u16 {
        let (width, height) = self.active_size();
        if x >= width || line >= height {
            return 0;
        }
        let Some(at) = display_address(x, line) else {
            return 0;
        };
        let front = &mut self.front_back[usize::from(self.state.front)];
        let value = memory_word(front, at);
        let flags = self.state.active_display;
        if flags & HIDDEN_CLEAR != 0 && self.state.active_pixel & WDM == 0 {
            let clear_mask = self.state.regs[CLEAR_MASK] & (FLAG_VALID | 0xc000);
            let cleared = masked(value, self.state.regs[CLEAR_COLOR], clear_mask);
            if cleared != value {
                let _ = front.set16w(at, cleared);
            }
        }
        if flags & VIDEO_OFF != 0 {
            return 0;
        }
        self.display_bus_value(value)
    }

    pub(crate) const fn debug_front(&self) -> u8 {
        self.state.front
    }

    pub(crate) fn debug_display(&self, buffer: u8, x: u16, y: u16) -> Option<(u16, u16)> {
        let memory = self.front_back.get(usize::from(buffer))?;
        let word = memory_word(memory, display_address(x, y)?);
        Some((word, self.display_bus_value(word)))
    }

    pub(crate) fn debug_depth(&self, x: u16, y: u16) -> Option<u16> {
        Some(memory_word(&self.z, display_address(x, y)?))
    }

    fn display_bus_value(&self, value: u16) -> u16 {
        if self.state.active_pixel & OLEN != 0 && value >> 14 != 0 {
            return self.state.overlay[usize::from((value >> 14) - 1)] & 0x01ff;
        }
        let color = if self.state.active_pixel & C12M == 0 {
            pack(value, self.state.active_ic_mask) & 0x01ff
        } else {
            value & 0x07ff
        };
        let select = self.state.active_display >> 13;
        let pin = if select & 1 == 0 {
            11
        } else {
            11 + select.div_ceil(2)
        };
        color | (((value >> pin) & 1) << 11)
    }
}

#[derive(Clone, Copy)]
struct CopyGeometry {
    width: u16,
    height: u16,
    cols: u16,
    rows: u16,
    offset: [u16; 2],
    wrap: [bool; 2],
    bank: u16,
    shift: u16,
}

impl CopyGeometry {
    fn from_engine(pixel: &PixelEngine) -> Self {
        let regs = &pixel.state.regs;
        let (width, height) = if pixel.is_wide() {
            (WIDTH_WIDE, HEIGHT_WIDE)
        } else {
            (256, 256)
        };
        Self {
            width,
            height,
            cols: match (regs[COPY_X] >> 13) & 3 {
                1 => 1,
                2 => 2,
                _ => 4,
            },
            rows: if regs[COPY_Y] & 0x2000 != 0 { 1 } else { 2 },
            offset: [regs[COPY_X] & 0x01ff, regs[COPY_Y] & 0x00ff],
            wrap: [regs[COPY_X] & 0x8000 != 0, regs[COPY_Y] & 0x8000 != 0],
            bank: regs[COPY_BANK] & 31,
            shift: (regs[COPY_BANK] >> 8) & 3,
        }
    }

    fn texel(self, x: u16, y: u16) -> Option<u32> {
        let x = copy_axis(x + self.offset[0], self.width * self.cols, self.wrap[0])?;
        let y = copy_axis(y + self.offset[1], self.height * self.rows, self.wrap[1])?;
        let bank = self.bank + x / self.width + 4 * (y / self.height);
        let at = display_address(x % self.width, y % self.height)?;
        Some((u32::from(bank) << 16) | u32::try_from(at).unwrap_or_default())
    }

    fn coords(self, word: usize) -> Option<(u16, u16)> {
        let x = u16::try_from(word & 255).ok()?;
        let y = u16::try_from(word >> 8).ok()?;
        if self.width == WIDTH_WIDE && y >= HEIGHT_WIDE {
            let wide_y = (y - HEIGHT_WIDE) * 4 + x / 64;
            (wide_y < HEIGHT_WIDE).then_some((256 + (x & 63), wide_y))
        } else {
            Some((x, y))
        }
    }
}

fn copy_axis(pos: u16, limit: u16, wrap: bool) -> Option<u16> {
    if wrap {
        Some(pos % limit)
    } else {
        (pos < limit).then_some(pos)
    }
}

fn shift_color(color: u16, shift: u16) -> u16 {
    let i = (color >> 6) & 63;
    let i = if shift == 3 {
        (i << 1).min(63)
    } else {
        i >> shift
    };
    (color & 0x3f) | (i << 6)
}
