// SPDX-License-Identifier: MPL-2.0
//! Clocks and video timing as exact integers.
//!
//! ## Clocks
//!
//! | Clock | Rate | Evidence |
//! |---|---|---|
//! | Processor core | 200 MHz nominal | Official \[5], consensus \[3]; the crystal is U-5280 |
//! | Processor bus | core / 2 | Official \[5] (frequency mode), recalled |
//! | Processor module clock | core / 4 | Official \[5], recalled |
//! | Video | 27 MHz; pixel clock 13.5 MHz for 15 kHz modes | Official \[1], recalled |
//! | Audio | 33.8688 MHz = 768 x 44 100 Hz | Consensus \[3] |
//!
//! The three sources are treated as independent (plan decision D5) until
//! U-5280 says otherwise.
//!
//! ## Video modes
//!
//! The totals below are what the boot ROM programs into the sync generator
//! for each cable and broadcast standard; a program may write other
//! values. Official \[1], recalled. References are those of the crate
//! header.
//!
//! | Mode | Pixel clock | Clocks per line | Lines per frame |
//! |---|---|---|---|
//! | NTSC interlaced | 13.5 MHz | 858 | 525 |
//! | PAL interlaced | 13.5 MHz | 864 | 625 |
//! | VGA | 27 MHz | 858 | 525 |

/// Nominal processor core clock in hertz (U-5280).
pub const CPU_CORE_HZ: u64 = 200_000_000;
/// Processor bus clock in hertz.
pub const CPU_BUS_HZ: u64 = CPU_CORE_HZ / 2;
/// Processor module clock in hertz (timers, serial).
pub const CPU_MODULE_HZ: u64 = CPU_CORE_HZ / 4;
/// Video clock in hertz.
pub const VIDEO_HZ: u64 = 27_000_000;
/// Audio master clock in hertz.
pub const AUDIO_HZ: u64 = 33_868_800;
/// Audio sample rate in hertz.
pub const SAMPLE_HZ: u64 = 44_100;
/// Audio master clocks per output sample.
pub const AUDIO_CLOCKS_PER_SAMPLE: u64 = AUDIO_HZ / SAMPLE_HZ;

/// A video mode in video-clock units.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VideoMode {
    /// Video clocks per pixel: 2 for 15 kHz modes, 1 for VGA.
    pub clocks_per_pixel: u32,
    /// Pixel clocks per line.
    pub pixels_per_line: u32,
    /// Lines per frame (both fields of an interlaced frame).
    pub lines_per_frame: u32,
    /// Whether a frame is two interlaced fields.
    pub interlaced: bool,
}

impl VideoMode {
    /// NTSC, interlaced.
    pub const NTSC: Self = Self {
        clocks_per_pixel: 2,
        pixels_per_line: 858,
        lines_per_frame: 525,
        interlaced: true,
    };
    /// PAL, interlaced.
    pub const PAL: Self = Self {
        clocks_per_pixel: 2,
        pixels_per_line: 864,
        lines_per_frame: 625,
        interlaced: true,
    };
    /// VGA, progressive.
    pub const VGA: Self = Self {
        clocks_per_pixel: 1,
        pixels_per_line: 858,
        lines_per_frame: 525,
        interlaced: false,
    };

    /// Video clocks per line.
    #[must_use]
    pub fn clocks_per_line(self) -> u64 {
        u64::from(self.clocks_per_pixel) * u64::from(self.pixels_per_line)
    }

    /// Video clocks per frame. The frame rate is [`VIDEO_HZ`] divided by
    /// this number: 27 000 000 / 900 900 for NTSC (two fields of
    /// 59.94 Hz), 27 000 000 / 1 080 000 = 25 Hz for PAL, and
    /// 27 000 000 / 450 450 (59.94 Hz) for VGA.
    #[must_use]
    pub fn clocks_per_frame(self) -> u64 {
        self.clocks_per_line() * u64::from(self.lines_per_frame)
    }
}
