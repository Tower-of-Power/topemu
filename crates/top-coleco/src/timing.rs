// SPDX-License-Identifier: MPL-2.0
//! `ColecoVision` clock tree on the project tick grid.
//!
//! # Overview
//!
//! One tick is 1/161,079,525 s, the grid the SG-1000 board already uses
//! (`crates/top-sms/src/board.rs:25`, `DomainId::Md`): fifteen ticks per
//! period of the rounded 10,738,635 Hz video input. The TMS9928A and TMS9929A
//! divide that input by two for the dot clock. The Z80A and the SN76489AN run
//! at a third of the video input, which is 45 ticks. \[1]\[2]
//!
//! On the 60 Hz logic board a single crystal Y1 = 7.15909 MHz (2 × the NTSC
//! colour subcarrier, exact 315/44 MHz; the manual's prose once writes
//! "7.19 MHz", which disagrees with its own parts list) generates every clock
//! (`official` \[1]):
//!
//! | Signal | Derivation | Exact crystal rate | Rounded grid | Ticks |
//! |---|---|---|---|---:|
//! | Crystal Y1 | oscillator | 315/44 MHz (7,159,090.91 Hz) | — | — |
//! | Video input | 3rd harmonic of Z80A | 945/88 MHz (10,738,636.36 Hz) | 10,738,635 Hz | 15 |
//! | Dot clock | video input ÷ 2 | 945/176 MHz (5,369,318.18 Hz) | 5,369,317.5 Hz | 30 |
//! | Z80A, SN76489AN | Y1 ÷ 2 (D flip-flop) | 315/88 MHz (3,579,545.45 Hz) | 3,579,545 Hz | 45 |
//! | SGM AY-3-8910 | Z80A ÷ 2 (U-4002) | 315/176 MHz (1,789,772.73 Hz) | 1,789,772.5 Hz | 90 |
//!
//! Because the video input is the third harmonic of the processor clock, the
//! CPU and video chips are phase-locked at exactly 1:3. A line is 342 dots,
//! 684 video input periods, 10,260 ticks or exactly 228 Z80A clock periods.
//! Fields are never interlaced. \[2]
//!
//! | Standard | Video part | Lines (active + blank) | CPU clocks / field | Field ticks | Grid rate (exact rational) | Crystal rate (exact rational) |
//! |---|---|---:|---:|---:|---|---|
//! | 60 Hz (`Ntsc`) | TMS9928A | 262 (192 + 70) | 59,736 | 2,688,120 | 3,579,545 / 59,736 (≈ 59.922743 Hz) | 1,640,625 / 27,379 (≈ 59.922751 Hz) |
//! | 50 Hz (`Pal`) | TMS9929A | 313 (192 + 121) | 71,364 | 3,211,380 | 3,579,545 / 71,364 (≈ 50.158974 Hz) | 3,281,250 / 65,417 (≈ 50.158980 Hz) |
//!
//! The rounded `DomainId::Md` grid differs from the exact 315/44 MHz crystal
//! by about −0.13 ppm on both standards.
//!
//! # Behaviour and quirks
//!
//! 1. **Single-crystal lock (60 Hz).** All clocks on the 60 Hz board derive
//!    from Y1, so every ratio above is exact (`official` \[1]).
//! 2. **50 Hz clock source.** The TMS9929A accepts the same 10.738635 MHz
//!    input and differs only in its 313-line count (`official` for the chip
//!    \[2], `crates/top-vdp/src/ti.rs:253-257`). Per the community schematic
//!    redraw Rev D, the 50 Hz board keeps Y1 and adds a 4.433618 MHz crystal
//!    that feeds only the colour encoder (`single-source` \[3], U-4000).
//!    Both field rates therefore share the `DomainId::Md` tick grid.
//! 3. **Frame interrupt position.** Both the TMS9928A and the TMS9929A latch
//!    frame flag `F` (driving the Z80A `/NMI`) at line 192, dot 0:
//!    `1,969,920` ticks or `43,776` Z80A clocks from field start (`official`
//!    \[2] §§2.3, 3.6; `crates/top-vdp/src/ti/picture.rs:128-131`). That
//!    leaves 70 blanking lines (`718,200` ticks, `15,960` CPU clocks) on 60 Hz
//!    and 121 blanking lines (`1,241,460` ticks, `27,588` CPU clocks) on
//!    50 Hz. The status-read race window around `F` is assumed equal on both
//!    parts (`crates/top-vdp/src/ti.rs:562-565`, `single-source` for position).
//!
//! # Known unknowns
//!
//! - U-4000 — clock source of the Z80A on the 50 Hz console.
//! - U-4002 — clock input of the Super Game Module sound chip.
//!
//! # References
//!
//! 1. Coleco Industries, *`ColecoVision` Technical Manual*, §§III-3 and III-5
//!    ("Clock Generation") and the main logic board schematic.
//! 2. Texas Instruments, *TMS9918A/TMS9928A/TMS9929A Video Display
//!    Processors Data Manual* (1982), §§2.3, 3.2 and 3.6.
//! 3. "Colecovision Logic Blocks", community `KiCad` redraw of the logic board
//!    schematic, Rev D (`docs/research/coleco/README.md` §1.2).
//! 4. Shared discrete TI video chip: `crates/top-vdp/src/ti.rs:253-257`,
//!    `crates/top-vdp/src/ti.rs:562-565`, `crates/top-vdp/src/ti/picture.rs:128-131`.
//! 5. Shared SG-1000 tick grid: `crates/top-sms/src/board.rs:25`,
//!    `crates/top-coleco/src/timing.rs:77-140`.

use crate::profile::VideoStandard;

/// Project ticks in one second: fifteen per period of the video input.
pub const TICKS_PER_SECOND: u64 = 161_079_525;
/// One period of the 10.738635 MHz input of the video chip.
pub const VIDEO_INPUT_TICKS: u32 = 15;
/// One dot: the video chip divides its input by two.
pub const DOT_TICKS: u32 = 2 * VIDEO_INPUT_TICKS;
/// One Z80A clock period: the video input divided by three.
pub const CPU_TICKS: u32 = 3 * VIDEO_INPUT_TICKS;
/// One input period of the SN76489AN, which shares the Z80A clock.
pub const PSG_INPUT_TICKS: u32 = CPU_TICKS;
/// One input period of the Super Game Module AY-3-8910 (U-4002).
pub const AY_INPUT_TICKS: u32 = 2 * CPU_TICKS;
/// Dots in one line, for both video chips.
pub const DOTS_PER_LINE: u16 = 342;
/// Lines that carry picture, for both video chips.
pub const ACTIVE_LINES: u16 = 192;
/// One line in ticks.
pub const LINE_TICKS: u32 = DOTS_PER_LINE as u32 * DOT_TICKS;
/// Z80A clock periods in one line.
pub const CPU_CYCLES_PER_LINE: u32 = LINE_TICKS / CPU_TICKS;
/// Offset from field start at which the video chip latches the frame flag
/// (line 192, dot 0) on both the TMS9928A and the TMS9929A.
pub const FRAME_INTERRUPT_TICK: u64 = ACTIVE_LINES as u64 * LINE_TICKS as u64;

const _: () = assert!(TICKS_PER_SECOND == 10_738_635 * VIDEO_INPUT_TICKS as u64);
const _: () = assert!(LINE_TICKS == 10_260 && LINE_TICKS % CPU_TICKS == 0);
const _: () = assert!(CPU_CYCLES_PER_LINE == 228);
const _: () = assert!(FRAME_INTERRUPT_TICK == 1_969_920);
const _: () = assert!(FRAME_INTERRUPT_TICK / CPU_TICKS as u64 == 43_776);

impl VideoStandard {
    /// Lines in one field.
    #[must_use]
    pub const fn lines_per_field(self) -> u16 {
        match self {
            Self::Ntsc => 262,
            Self::Pal => 313,
        }
    }

    /// Lines after the 192 active picture lines, starting at the frame
    /// interrupt edge (line 192, dot 0).
    #[must_use]
    pub const fn blanking_lines(self) -> u16 {
        self.lines_per_field() - ACTIVE_LINES
    }

    /// One field in ticks.
    #[must_use]
    pub const fn field_ticks(self) -> u64 {
        LINE_TICKS as u64 * self.lines_per_field() as u64
    }

    /// Field rate as an exact fraction, fields over seconds.
    #[must_use]
    pub const fn field_rate(self) -> (u64, u64) {
        (TICKS_PER_SECOND, self.field_ticks())
    }
}

const _: () = assert!(VideoStandard::Ntsc.field_ticks() == 2_688_120);
const _: () = assert!(VideoStandard::Pal.field_ticks() == 3_211_380);
const _: () = assert!(VideoStandard::Ntsc.blanking_lines() == 70);
const _: () = assert!(VideoStandard::Pal.blanking_lines() == 121);

#[cfg(test)]
mod tests {
    use super::*;

    const fn gcd(mut a: u64, mut b: u64) -> u64 {
        while b != 0 {
            let rem = a % b;
            a = b;
            b = rem;
        }
        a
    }

    const fn reduced(pair: (u64, u64)) -> (u64, u64) {
        let divisor = gcd(pair.0, pair.1);
        (pair.0 / divisor, pair.1 / divisor)
    }

    #[test]
    fn field_rates_and_crystal_relations() {
        for (standard, lines, blanking, cpu_clocks, grid_num, grid_den, xtal_num, xtal_den) in [
            (
                VideoStandard::Ntsc,
                262_u16,
                70_u16,
                59_736_u64,
                3_579_545_u64,
                59_736_u64,
                1_640_625_u64,
                27_379_u64,
            ),
            (
                VideoStandard::Pal,
                313,
                121,
                71_364,
                3_579_545,
                71_364,
                3_281_250,
                65_417,
            ),
        ] {
            assert_eq!(standard.lines_per_field(), lines);
            assert_eq!(standard.blanking_lines(), blanking);
            assert_eq!(standard.field_ticks() / u64::from(CPU_TICKS), cpu_clocks);
            assert_eq!(reduced(standard.field_rate()), (grid_num, grid_den));

            // Exact crystal relation: 315/44 MHz ÷ 2 × 3 ÷ 2 ÷ (342 × lines).
            let crystal = (
                945_000_000_u64,
                176 * u64::from(DOTS_PER_LINE) * u64::from(lines),
            );
            assert_eq!(reduced(crystal), (xtal_num, xtal_den));

            // The rounded integer grid tracks the crystal within 0.2 ppm.
            let grid_scaled = u128::from(grid_num) * u128::from(xtal_den);
            let xtal_scaled = u128::from(xtal_num) * u128::from(grid_den);
            let diff = grid_scaled.abs_diff(xtal_scaled);
            assert!(diff * 5_000_000 < xtal_scaled, "{standard:?}");
        }
    }

    #[test]
    fn frame_interrupt_position_and_blanking_clocks() {
        let interrupt_clocks = FRAME_INTERRUPT_TICK / u64::from(CPU_TICKS);
        assert_eq!(interrupt_clocks, 43_776);
        assert_eq!(
            (VideoStandard::Ntsc.field_ticks() - FRAME_INTERRUPT_TICK) / u64::from(CPU_TICKS),
            15_960
        );
        assert_eq!(
            (VideoStandard::Pal.field_ticks() - FRAME_INTERRUPT_TICK) / u64::from(CPU_TICKS),
            27_588
        );
    }
}
