// SPDX-License-Identifier: MPL-2.0
//! Clock tree. Every rate is an exact integer division of the crystal
//! (crate header \[2]\[13], `single-source (WSdev)`; the serial and sweep
//! dividers are the quotients of the documented rates, `inferred`).

/// Crystal frequency in hertz.
pub const MASTER_HZ: u32 = 12_288_000;
/// Master clocks per processor clock (one access slot each for processor,
/// display, sound and palette).
pub const CPU_DIVIDER: u32 = 4;
/// Processor clock in hertz.
pub const CPU_HZ: u32 = MASTER_HZ / CPU_DIVIDER;

/// Processor clocks per line.
pub const CLOCKS_PER_LINE: u32 = 256;
/// Clock of a line at which the horizontal blank starts and the horizontal
/// timer counts. `single-source (Mesen2)` (U-4363).
pub const HBLANK_CLOCK: u32 = 224;
/// Visible dots per line. The dot clock equals the processor clock.
pub const VISIBLE_DOTS: u32 = 224;
/// Lines per frame with the default value of the last-line port (158).
pub const LINES_PER_FRAME: u32 = 159;
/// Visible lines.
pub const VISIBLE_LINES: u32 = 144;
/// Line whose start raises the vertical blank interrupt and steps the
/// vertical timer.
pub const VBLANK_LINE: u32 = 144;
/// Processor clocks per frame with the default frame length.
pub const CLOCKS_PER_FRAME: u32 = CLOCKS_PER_LINE * LINES_PER_FRAME;

/// Frame rate as an exact rational: `CPU_HZ / CLOCKS_PER_FRAME` reduced.
pub const FRAME_RATE: (u32, u32) = (4000, 53);

/// Processor clocks per sound output sample (24 000 Hz).
pub const SAMPLE_DIVIDER: u32 = 128;
/// Sound output rate in hertz.
pub const SAMPLE_HZ: u32 = CPU_HZ / SAMPLE_DIVIDER;
/// Processor clocks per channel 3 sweep tick (375 Hz).
pub const SWEEP_DIVIDER: u32 = 8192;
/// Processor clocks per cartridge clock (384 000 Hz).
pub const CARTRIDGE_CLOCK_DIVIDER: u32 = 8;
/// Processor clocks per serial bit at 9 600 baud.
pub const SERIAL_DIVIDER_9600: u32 = 320;
/// Processor clocks per serial bit at 38 400 baud.
pub const SERIAL_DIVIDER_38400: u32 = 80;
/// Processor clocks per serial bit in the test mode of port `0xA3`
/// (192 000 baud).
pub const SERIAL_DIVIDER_TEST: u32 = 16;

const _: () = {
    assert!(CPU_HZ == 3_072_000);
    assert!(CLOCKS_PER_FRAME == 40_704);
    assert!(SAMPLE_HZ == 24_000);
    assert!(CPU_HZ / SWEEP_DIVIDER == 375);
    assert!(CPU_HZ / CARTRIDGE_CLOCK_DIVIDER == 384_000);
    assert!(CPU_HZ / SERIAL_DIVIDER_9600 == 9_600);
    assert!(CPU_HZ / SERIAL_DIVIDER_38400 == 38_400);
    assert!(CPU_HZ / SERIAL_DIVIDER_TEST == 192_000);
    // 3 072 000 / 40 704 = 4000 / 53.
    assert!(CPU_HZ as u64 * FRAME_RATE.1 as u64 == CLOCKS_PER_FRAME as u64 * FRAME_RATE.0 as u64);
};
