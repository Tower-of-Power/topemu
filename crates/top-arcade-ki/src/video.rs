// SPDX-License-Identifier: MPL-2.0
//! Dot fetches from CPU-visible SRAM (crate note 1, single-source).
//! Keep the completed picture stable while the next field is drawn.
use alloc::{boxed::Box, vec};

pub const WIDTH: usize = 320;
pub const HEIGHT: usize = 240;
pub(crate) const DOT: u64 = 48;
pub const LINE_TICKS: u64 = 406 * DOT;
pub const VBLANK: u64 = HEIGHT as u64 * LINE_TICKS;
pub const FRAME_TICKS: u64 = 261 * LINE_TICKS;

#[derive(Clone)]
pub(crate) struct Video {
    pub page: u32,
    pub blank: bool,
    pub frame: Box<[u8]>,
    drawing: Box<[u8]>,
}

impl Video {
    pub fn new() -> Self {
        let mut frame = vec![0; WIDTH * HEIGHT * 4].into_boxed_slice();
        for pixel in frame.chunks_exact_mut(4) {
            pixel[3] = 0xff;
        }
        Self {
            page: 0,
            blank: false,
            drawing: frame.clone(),
            frame,
        }
    }

    pub fn start_dot(&mut self, phase: u64) {
        if phase == VBLANK {
            core::mem::swap(&mut self.frame, &mut self.drawing);
        }
        self.blank = phase >= VBLANK;
    }

    pub fn fetch(&mut self, phase: u64, sram: &[u8]) {
        let x = usize::try_from(phase % LINE_TICKS / DOT).unwrap();
        if self.blank || x >= WIDTH {
            return;
        }
        let pixel = usize::try_from(phase / LINE_TICKS).unwrap() * WIDTH + x;
        let base = if self.page & 0x04 == 0 {
            0x30000
        } else {
            0x58000
        };
        let addr = base + 2 * pixel;
        let word = u16::from_le_bytes([sram[addr], sram[addr + 1]]);
        let [red, green, blue] = [word, word >> 5, word >> 10].map(|bits| {
            let channel = bits.to_le_bytes()[0] & 0x1f;
            (channel << 3) | (channel >> 2)
        });
        self.drawing[4 * pixel..4 * pixel + 4].copy_from_slice(&[red, green, blue, 0xff]);
    }
}
