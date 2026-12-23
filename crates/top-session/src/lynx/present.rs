// SPDX-License-Identifier: MPL-2.0
use alloc::{boxed::Box, sync::Arc, vec};
use top_core::{
    av,
    cartridge::lynx::Rotation,
    lynx::{LYNX_HEIGHT, LYNX_PIXEL_BLANK, LYNX_WIDTH},
};
use top_host_api::{FieldInfo, FrameRef, PixelFormat, StateError};

use super::ratio;
use crate::{HostedRewindPicture, hosted_rewind};

/// Provisional linear 4-to-8-bit DAC profile (ADR-0027 §11.1, U-2268).
pub const LYNX_DAC_REVISION: u8 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LynxPresentation {
    pub rotation: Rotation,
    pub ghosting: bool,
    pub follow_flip: bool,
    pub backlight: bool,
}

impl Default for LynxPresentation {
    fn default() -> Self {
        Self {
            rotation: Rotation::None,
            ghosting: false,
            follow_flip: false,
            backlight: true,
        }
    }
}

impl LynxPresentation {
    pub(super) const fn size(self) -> (u32, u32) {
        match self.rotation {
            Rotation::None => (160, 102),
            Rotation::Cw90 | Rotation::Ccw90 => (102, 160),
        }
    }

    /// Map libretro pad bits to physical Lynx contacts. Core Suzy applies
    /// LEFTHAND at the stamped pad edge.
    pub(super) fn pad(self, buttons: u16, flipped: bool, left_hand: bool) -> (u8, bool) {
        let map = match self.rotation {
            Rotation::None => [0x80, 0x40, 0x20, 0x10],
            Rotation::Cw90 => [0x20, 0x10, 0x40, 0x80],
            Rotation::Ccw90 => [0x10, 0x20, 0x80, 0x40],
        };
        let mut contact = 0;
        for (index, physical) in map.into_iter().enumerate() {
            if buttons & (1 << (index + 4)) != 0 {
                contact |= physical;
            }
        }
        if self.follow_flip && flipped && !left_hand {
            contact = ((contact & 0xa0) >> 1) | ((contact & 0x50) << 1);
        }
        // A, B, L, R and Start map to A, B, Option 1, Option 2 and Pause.
        for (host, physical) in [(8, 1), (0, 2), (10, 8), (11, 4)] {
            if buttons & (1 << host) != 0 {
                contact |= physical;
            }
        }
        (contact, buttons & (1 << 3) != 0)
    }
}

const PIXELS: usize = LYNX_WIDTH * LYNX_HEIGHT;

/// The shown picture of a rewind cut, with its field and the options it was
/// drawn with. The ghosting history is left out, because it starts over.
pub(super) type StoredPicture = hosted_rewind::StoredPicture<(FieldInfo, LynxPresentation)>;

#[derive(Clone)]
pub(super) struct Picture {
    pixels: Box<[u8]>,
    history: Box<[[u16; 3]]>,
    history_valid: bool,
    size: (u32, u32),
    info: Option<FieldInfo>,
    options: LynxPresentation,
}

impl Picture {
    pub(super) fn new() -> Self {
        Self {
            pixels: vec![0; PIXELS * 4].into_boxed_slice(),
            history: vec![[0; 3]; PIXELS].into_boxed_slice(),
            history_valid: false,
            size: (160, 102),
            info: None,
            options: LynxPresentation::default(),
        }
    }

    /// The picture for the rewind history. `None` before the first field.
    pub(super) fn store(&self) -> Option<StoredPicture> {
        let frame = self.frame()?;
        let pixels = HostedRewindPicture {
            width: frame.width,
            height: frame.height,
            pitch: frame.pitch,
            format: frame.format,
            aspect: frame.aspect,
            pixels: self.pixels.clone(),
        };
        Some(StoredPicture::new(
            Arc::new(pixels),
            (*frame.field?, self.options),
        ))
    }

    /// Show a stored picture again. The ghosting history starts over.
    ///
    /// # Errors
    /// Refuses malformed packed pixels, without changing the picture.
    pub(super) fn restore(&mut self, stored: &StoredPicture) -> Result<(), StateError> {
        let stored_pixels = stored.pixels()?;
        let (info, options) = stored.about;
        self.pixels.clone_from(&stored_pixels.pixels);
        self.size = (stored_pixels.width, stored_pixels.height);
        self.info = Some(info);
        self.options = options;
        self.invalidate_history();
        Ok(())
    }

    pub(super) fn invalidate(&mut self) {
        self.invalidate_history();
        self.info = None;
    }

    pub(super) fn invalidate_history(&mut self) {
        self.history_valid = false;
    }

    pub(super) fn frame(&self) -> Option<FrameRef<'_>> {
        let (width, height) = self.size;
        Some(FrameRef {
            pixels: &self.pixels,
            width,
            height,
            pitch: width * 4,
            format: PixelFormat::Xrgb8888,
            aspect: ratio(u64::from(width) / 2, u64::from(height) / 2),
            field: Some(self.info.as_ref()?),
        })
    }

    pub(super) fn render(
        &mut self,
        field: &av::Field<'_>,
        info: FieldInfo,
        opening_pixel: u8,
        options: LynxPresentation,
        (flipped, lynx_ii): (bool, bool),
    ) {
        self.pixels.fill(0);
        self.size = options.size();
        self.info = Some(info);
        self.options = options;
        let blend = options.ghosting && self.history_valid && info.aligned && info.complete;
        let follow = options.follow_flip && flipped;
        let dark = lynx_ii && !options.backlight;
        for (index, line) in field.lines.iter().enumerate() {
            let y = usize::from(line.raster);
            if y >= LYNX_HEIGHT {
                continue;
            }
            let mut x = if index == 0 && info.start_cut.is_some_and(|cut| cut.raster == line.raster)
            {
                usize::from(opening_pixel)
            } else {
                0
            };
            let first = line.first_span as usize;
            for span in &field.spans[first..first + line.span_count as usize] {
                let first = span.first as usize;
                for &code in &field.codes[first..first + usize::from(span.count)] {
                    if x < LYNX_WIDTH {
                        let cell = &mut self.history[y * LYNX_WIDTH + x];
                        let rgb = dac(code);
                        for (held, fresh) in cell.iter_mut().zip(rgb) {
                            // Q8.8, 3/4 current drive + 1/4 previous response.
                            let next = fresh << 8;
                            *held = if blend {
                                u16::try_from((3 * u32::from(next) + u32::from(*held) + 2) / 4)
                                    .unwrap()
                            } else {
                                next
                            };
                        }
                        if !dark {
                            let dst = location(options.rotation, follow, x, y) * 4;
                            let word = (u32::from(cell[0] >> 8) << 16)
                                | (u32::from(cell[1] >> 8) << 8)
                                | u32::from(cell[2] >> 8);
                            self.pixels[dst..dst + 4].copy_from_slice(&word.to_ne_bytes());
                        }
                    }
                    x += 1;
                }
            }
        }
        self.history_valid = options.ghosting && info.aligned && info.complete;
    }
}

fn dac(code: av::PixelCode) -> [u16; 3] {
    if code == LYNX_PIXEL_BLANK {
        return [0; 3];
    }
    [0, 8, 4].map(|shift| u16::try_from((code.0 >> shift) & 15).unwrap() * 17)
}

const fn location(rotation: Rotation, flip: bool, x: usize, y: usize) -> usize {
    let (x, y) = if flip {
        (LYNX_WIDTH - 1 - x, LYNX_HEIGHT - 1 - y)
    } else {
        (x, y)
    };
    match rotation {
        Rotation::None => y * LYNX_WIDTH + x,
        Rotation::Cw90 => x * LYNX_HEIGHT + (LYNX_HEIGHT - 1 - y),
        Rotation::Ccw90 => (LYNX_WIDTH - 1 - x) * LYNX_HEIGHT + y,
    }
}
