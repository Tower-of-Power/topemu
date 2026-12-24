// SPDX-License-Identifier: MPL-2.0
//! The picture that the player sees.
//!
//! The machine gives every line of a field with all its dots. The player's
//! picture is the part that a television shows, chosen by the video standard
//! and never by a register (ADR-0063 §5):
//!
//! ```text
//!            Dots          Lines of a field
//! NTSC, MPAL 108 to 747    17 to 256 (240)
//! PAL        128 to 767    22 to 309 (288)
//! ```
//!
//! 1. **Dots.** The active area that the development kit programs, 640 dots
//!    wide (`top_n64::vi`). It lasts 52.6 us on NTSC and 51.6 us on PAL, which
//!    is the visible part of a line.
//! 2. **Lines.** As many as a television shows, with the active area of the
//!    development kit, 237 lines, in the middle (`choice`).
//! 3. **MPAL** takes the window of NTSC: the values of the development kit for
//!    it were not read (`top_n64::vi`).
//! 4. **Interlace.** A field is a picture. The host puts two together
//!    (ADR-0063 §4).

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_core::{av, n64::Standard};
use top_host_api::{FieldInfo, FrameLayout, FrameRef, PixelFormat, Ratio, Time};

use crate::video::rgb888::Window;

/// The window fills a television.
pub(super) const ASPECT: Ratio = Ratio {
    numerator: 4,
    denominator: NonZeroU64::new(3).unwrap(),
};

pub(super) const fn window(standard: Standard) -> Window {
    let (x, y, height) = match standard {
        Standard::Ntsc | Standard::Mpal => (108, 17, 240),
        Standard::Pal => (128, 22, 288),
    };
    Window {
        x,
        y,
        width: 640,
        height,
    }
}

/// The last field as pixels.
pub(super) struct Picture {
    window: Window,
    /// The length of a dot in ticks.
    dot: u64,
    layout: FrameLayout,
    pixels: Vec<u8>,
    /// Whether the pixels are a field of the present timeline.
    shown: bool,
}

impl Picture {
    pub(super) fn new(standard: Standard, dot: u64) -> Self {
        let window = window(standard);
        let pitch = window.pitch();
        Self {
            window,
            dot,
            layout: FrameLayout {
                width: window.width,
                height: window.height,
                pitch,
                format: PixelFormat::Xrgb8888,
                aspect: ASPECT,
                field: None,
            },
            pixels: vec![0; (pitch * window.height) as usize],
            shown: false,
        }
    }

    pub(super) fn render(&mut self, field: &av::Field<'_>) {
        self.window.paint(field, self.dot, &mut self.pixels);
        let info = field.info;
        self.layout.field = Some(FieldInfo {
            index: info.index,
            start: Time::n64(info.start),
            end: Time::n64(info.end),
            parity: info.parity,
            aligned: info.aligned,
            start_cut: info.start_cut,
            complete: info.complete,
            standard: info.standard,
            aperture: info.aperture,
        });
        self.shown = true;
    }

    pub(super) const fn forget(&mut self) {
        self.shown = false;
    }

    pub(super) fn frame(&self) -> Option<FrameRef<'_>> {
        self.shown.then(|| self.layout.view(&self.pixels))
    }
}
