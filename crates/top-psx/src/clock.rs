// SPDX-License-Identifier: MPL-2.0
//! PlayStation clock tree, video line and frame lengths, console profiles.
//!
//! # Used in
//!
//! - Every console model. The video oscillator and the ports present depend
//!   on the board and on the region.
//!
//! # Overview
//!
//! Most boards carry two oscillators \[1] (`doc (psx-spx)`, pinouts): one
//! for the CPU, the timers, DMA, the serial ports, sound and the CD drive,
//! and one for video. The European PSone board derives its video clock from
//! the CPU oscillator instead.
//!
//! | Clock | Value |
//! |---|---|
//! | CPU oscillator | 67,737,600 Hz |
//! | system clock | 33,868,800 Hz = oscillator ÷ 2 = 44,100 × 768 |
//! | sound sample clock | 44,100 Hz = system clock ÷ 768 |
//! | reverb | 22,050 Hz |
//! | video oscillator, NTSC boards | 15 × colour subcarrier; nominal 53,693,175 Hz |
//! | video oscillator, PAL boards | 53,203,425 Hz = 12 × 4,433,618.75 Hz |
//! | video clock, European PSone | system clock × 11 ÷ 7 = 53,222,400 Hz |
//! | dot clock | video clock ÷ 10, 8, 7, 5 or 4 for 256, 320, 368, 512 or 640 dots |
//!
//! # Register / port map
//!
//! None: this module holds constants and the profile type.
//!
//! # Behaviour and quirks
//!
//! 1. **One tick grid.** A deterministic machine cannot run two free
//!    oscillators. The video clock is modelled as an exact ratio of the
//!    system clock (plan decision D4): 15625/9856 on NTSC boards, which is
//!    15 × the colour standard's subcarrier of 315/88 MHz (53,693,181.8 Hz,
//!    0.13 parts per million above the nominal crystal); 2804/1785 on PAL
//!    boards (53,203,425.88 Hz, 0.017 parts per million above it); 11/7 on
//!    the European PSone. The PAL ratio is a `choice` of ADR-0053: the exact
//!    one, 709379/451584, needs a tick too fine for a 64-bit time.
//!    `inferred` by arithmetic from the values in \[1].
//! 2. **Line length.** 3412.5 video clocks on NTSC and 3405 on PAL, kept
//!    here in half clocks. The older figures in \[1] are 3413 and 3406; the
//!    refresh rates the same document gives (59.940 / 59.826 Hz and
//!    50.000 / 49.761 Hz) agree with the values used here. Plan decision
//!    D13; U-4520 stays open and belongs to the graphics crate.
//! 3. **Frame length.** 263 lines progressive and 262.5 interlaced on NTSC;
//!    314 and 312.5 on PAL \[1].
//! 4. **CD sector period.** 75 sectors per second at single speed \[1], so
//!    one sector lasts 451,584 system clocks (`inferred`).
//! 5. The video clock of the NTSC PSone board is not described in \[1]; the
//!    profile gives it the NTSC ratio (U-4570).
//! 6. Region of the models whose number ends in 3: NTSC with the Japanese
//!    video standard, as recorded in the research note; `inferred`.
//! 7. **Models.** The board of a model number follows the research note
//!    (`docs/research/psx/README.md`, section 1.13). SCPH-1001 and 1002 were
//!    also made with the late PU-8 board, and SCPH-3000 to 5003 are given
//!    that board here (`choice`); [`ConsoleProfile::new`] can name another.
//!
//! # Known unknowns
//!
//! - U-4570: phase and drift between the two oscillators, and the clock
//!   source of the NTSC PSone.
//!
//! # References
//!
//! 1. `psx-spx`, "Pinouts" (clock pinouts), "Graphics Processing Unit"
//!    (video timings) and "Timers",
//!    <https://psx-spx.consoledev.net/pinouts/>,
//!    <https://psx-spx.consoledev.net/graphicsprocessingunitgpu/>,
//!    <https://psx-spx.consoledev.net/timers/>. Community specification.

/// The CPU oscillator in hertz \[1].
pub const CPU_OSCILLATOR_HZ: u32 = 67_737_600;
/// The system clock in hertz: the tick grid of the machine (quirk 1).
pub const SYSTEM_CLOCK_HZ: u32 = CPU_OSCILLATOR_HZ / 2;
/// System clocks per sound sample \[1].
pub const SAMPLE_DIVIDER: u32 = 768;
/// The sound sample rate in hertz \[1].
pub const SAMPLE_RATE_HZ: u32 = SYSTEM_CLOCK_HZ / SAMPLE_DIVIDER;
/// The rate at which the reverb unit runs, in hertz \[1].
pub const REVERB_RATE_HZ: u32 = SAMPLE_RATE_HZ / 2;
/// Sectors per second at single speed \[1].
pub const CD_SECTORS_PER_SECOND: u32 = 75;
/// System clocks per sector at single speed (quirk 4).
pub const CD_SECTOR_CLOCKS: u32 = SYSTEM_CLOCK_HZ / CD_SECTORS_PER_SECOND;
/// System clocks per sector at double speed (quirk 4).
pub const CD_SECTOR_CLOCKS_DOUBLE: u32 = CD_SECTOR_CLOCKS / 2;

const _: () = assert!(SYSTEM_CLOCK_HZ == 33_868_800);
const _: () = assert!(SAMPLE_RATE_HZ == 44_100);
const _: () = assert!(CD_SECTOR_CLOCKS == 451_584);

/// An exact ratio of two clocks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ratio {
    pub num: u32,
    pub den: u32,
}

impl Ratio {
    /// Whole clocks of the derived clock in `system_clocks` system clocks,
    /// rounded down. The caller keeps the remainder if it needs one.
    #[must_use]
    pub const fn scale(self, system_clocks: u64) -> u64 {
        system_clocks * self.num as u64 / self.den as u64
    }
}

/// Video clocks per system clock on NTSC boards (quirk 1).
pub const VIDEO_NTSC: Ratio = Ratio {
    num: 15_625,
    den: 9_856,
};
/// Video clocks per system clock on PAL boards (quirk 1).
pub const VIDEO_PAL: Ratio = Ratio {
    num: 2_804,
    den: 1_785,
};
/// Video clocks per system clock on the European PSone (quirk 1).
pub const VIDEO_PSONE_PAL: Ratio = Ratio { num: 11, den: 7 };

const _: () = assert!(VIDEO_PAL.scale(SYSTEM_CLOCK_HZ as u64) == 53_203_425);
const _: () = assert!(VIDEO_PSONE_PAL.scale(SYSTEM_CLOCK_HZ as u64) == 53_222_400);
const _: () = assert!(VIDEO_NTSC.scale(SYSTEM_CLOCK_HZ as u64) == 53_693_181);

/// Half video clocks per line on NTSC: 3412.5 clocks (quirk 2).
pub const LINE_HALF_CLOCKS_NTSC: u32 = 6_825;
/// Half video clocks per line on PAL: 3405 clocks (quirk 2).
pub const LINE_HALF_CLOCKS_PAL: u32 = 6_810;
/// Lines per progressive frame on NTSC (quirk 3).
pub const LINES_PROGRESSIVE_NTSC: u16 = 263;
/// Lines per progressive frame on PAL (quirk 3).
pub const LINES_PROGRESSIVE_PAL: u16 = 314;
/// Lines in two interlaced fields on NTSC: 262.5 per field (quirk 3).
pub const LINES_TWO_FIELDS_NTSC: u16 = 525;
/// Lines in two interlaced fields on PAL: 312.5 per field (quirk 3).
pub const LINES_TWO_FIELDS_PAL: u16 = 625;

/// Display width in dots and the video clock divider that produces its dot
/// clock \[1].
pub const DOT_DIVIDERS: [(u16, u8); 5] = [(256, 10), (320, 8), (368, 7), (512, 5), (640, 4)];

/// The video standard a console is built for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VideoStandard {
    Ntsc,
    Pal,
}

impl VideoStandard {
    /// Half video clocks per line (quirk 2).
    #[must_use]
    pub const fn line_half_clocks(self) -> u32 {
        match self {
            Self::Ntsc => LINE_HALF_CLOCKS_NTSC,
            Self::Pal => LINE_HALF_CLOCKS_PAL,
        }
    }

    /// Lines per progressive frame (quirk 3).
    #[must_use]
    pub const fn lines_progressive(self) -> u16 {
        match self {
            Self::Ntsc => LINES_PROGRESSIVE_NTSC,
            Self::Pal => LINES_PROGRESSIVE_PAL,
        }
    }

    /// Lines in two interlaced fields (quirk 3).
    #[must_use]
    pub const fn lines_two_fields(self) -> u16 {
        match self {
            Self::Ntsc => LINES_TWO_FIELDS_NTSC,
            Self::Pal => LINES_TWO_FIELDS_PAL,
        }
    }
}

/// The main board generations \[1].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Board {
    /// SCPH-1000.
    Pu7,
    /// Early PU-8 boards, with the early chipset.
    Pu8Early,
    /// Late PU-8 boards, with the later chipset.
    Pu8Late,
    /// SCPH-5500 series.
    Pu18,
    /// SCPH-7000 series.
    Pu20,
    /// SCPH-7500 series.
    Pu22,
    /// SCPH-9000 series.
    Pu23,
    /// SCPH-100 series (PSone).
    Pm41,
}

/// The sales region of a console (quirk 6).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConsoleRegion {
    Japan,
    NorthAmerica,
    Europe,
    Asia,
}

/// The two generations of the graphics chip \[1].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GpuGeneration {
    /// The 160-pin chip with dual-port video RAM.
    Early,
    /// The 208-pin chip.
    Later,
}

/// What distinguishes one console model from another for the machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConsoleProfile {
    pub board: Board,
    pub region: ConsoleRegion,
    pub video: VideoStandard,
    pub gpu: GpuGeneration,
    /// Whether the parallel port (expansion region 1 connector) exists.
    pub parallel_port: bool,
    /// Whether the serial port connector exists.
    pub serial_port: bool,
    /// Video clocks per system clock (quirk 1).
    pub video_ratio: Ratio,
}

impl ConsoleProfile {
    /// The profile of a model number, `1000` for SCPH-1000 (quirk 7).
    /// `None` for a number that is not a retail console in scope.
    #[must_use]
    pub const fn for_model(number: u16) -> Option<Self> {
        let board = match number {
            1000 => Board::Pu7,
            1001 | 1002 => Board::Pu8Early,
            3000 | 3500 | 5000 | 5001 | 5003 => Board::Pu8Late,
            5500..=5503 | 5552 => Board::Pu18,
            7000..=7003 => Board::Pu20,
            7500..=7503 => Board::Pu22,
            9000..=9003 => Board::Pu23,
            100..=103 => Board::Pm41,
            _ => return None,
        };
        let region = match number % 10 {
            0 => ConsoleRegion::Japan,
            1 => ConsoleRegion::NorthAmerica,
            2 => ConsoleRegion::Europe,
            _ => ConsoleRegion::Asia,
        };
        Some(Self::new(board, region))
    }

    /// The profile of a board sold in a region.
    #[must_use]
    pub const fn new(board: Board, region: ConsoleRegion) -> Self {
        let video = match region {
            ConsoleRegion::Europe => VideoStandard::Pal,
            ConsoleRegion::Japan | ConsoleRegion::NorthAmerica | ConsoleRegion::Asia => {
                VideoStandard::Ntsc
            }
        };
        let gpu = match board {
            Board::Pu7 | Board::Pu8Early => GpuGeneration::Early,
            Board::Pu8Late
            | Board::Pu18
            | Board::Pu20
            | Board::Pu22
            | Board::Pu23
            | Board::Pm41 => GpuGeneration::Later,
        };
        let video_ratio = match (board, video) {
            (Board::Pm41, VideoStandard::Pal) => VIDEO_PSONE_PAL,
            (_, VideoStandard::Pal) => VIDEO_PAL,
            (_, VideoStandard::Ntsc) => VIDEO_NTSC,
        };
        Self {
            board,
            region,
            video,
            gpu,
            parallel_port: !matches!(board, Board::Pu23 | Board::Pm41),
            serial_port: !matches!(board, Board::Pm41),
            video_ratio,
        }
    }
}
