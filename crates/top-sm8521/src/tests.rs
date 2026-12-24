// SPDX-License-Identifier: MPL-2.0
//! Unit tests. Numbers in brackets are references of the crate header:
//! \[1] is the Sharp data book for the sibling parts, \[4] the reference.

extern crate std;

use std::{boxed::Box, vec, vec::Vec};

use crate::{
    clock::{
        ClockControl, HALF_TICKS_PER_SUB_PERIOD, MAIN_CLOCK_HZ, SystemClock, system_clock,
        warm_up_periods,
    },
    dma::{Dma, DmaBus, OVERWRITE, SOURCE_PIXELS_LEFT, SOURCE_ROWS_UP, START, Space},
    file::{MAX_ADVANCE, REGISTERS, RegisterFile, TIMER_REGISTERS},
    interrupt::{InterruptControl, Source, recognised_levels},
    lcd::{COLUMN_LEN, DISPLAY_ON, LcdControl, SECOND_PAGE, VIDEO_RAM_LEN},
    mmu::Mmu,
    timer::{CLOCK_MINUTES, CLOCK_RUN, ClockTimer, TIMER_RUN, Timer, prescale},
};

/// \[1] pp. 83, 86: the register is zero after reset: main/32.
#[test]
fn reset_selects_the_slowest_main_clock() {
    let clock = ClockControl::default();
    assert_eq!(clock.register, 0);
    assert_eq!(clock.ticks_per_cycle(), Some(32));
}

/// \[1] p. 86: the selector codes in bits 5..3; two are not allowed.
#[test]
fn selector_codes() {
    let main = |divider| Some(SystemClock::Main { divider });
    let expected = [
        main(32),
        main(16),
        main(8),
        main(4),
        main(2),
        None,
        None,
        Some(SystemClock::Sub),
    ];
    for (code, clock) in (0u8..).zip(expected) {
        assert_eq!(system_clock(code << 3), clock, "code {code}");
        // The bits outside the selector do not change the choice.
        assert_eq!(system_clock((code << 3) | 0xc7), clock, "code {code}");
        let clock = ClockControl {
            register: code << 3,
        };
        assert_eq!(clock.ticks_per_cycle().is_some(), code < 5);
    }
}

/// \[1] p. 87: the warm-up after STOP, longest for code 0.
#[test]
fn warm_up_codes() {
    let periods = [0x00, 0x01, 0x02, 0xff].map(warm_up_periods);
    assert_eq!(periods, [262_144, 131_072, 65_536, 32_768]);
}

/// \[1] for codes 1 to 5; \[4] agrees with them and gives the rest.
#[test]
fn mask_table() {
    let levels = [0, 1, 2, 3, 4, 5, 6, 7].map(recognised_levels);
    assert_eq!(levels, [14, 14, 12, 10, 8, 6, 4, 2]);
}

/// \[4]: the vector address and the request bit of each source.
#[test]
fn sources() {
    let expected = [
        (Source::Dma, 0x1000, 0, 0x80),
        (Source::Timer0, 0x1002, 0, 0x40),
        (Source::External, 0x1006, 0, 0x10),
        (Source::Uart, 0x1008, 0, 0x08),
        (Source::Lcd, 0x100e, 0, 0x01),
        (Source::Timer1, 0x1012, 1, 0x40),
        (Source::Clock, 0x1016, 1, 0x10),
        (Source::Port, 0x101a, 1, 0x04),
    ];
    for (source, address, register, mask) in expected {
        assert_eq!(0x1000 + 2 * u16::from(source.vector()), address);
        assert_eq!(source.request_bit(), Some((register, mask)));
    }
    assert_eq!(Source::Watchdog.request_bit(), None);
    assert_eq!(Source::IllegalInstruction.vector(), 15);
}

/// Acceptance needs the request, its enable bit, the level and PS1 I.
#[test]
fn acceptance() {
    let mut control = InterruptControl::default();
    control.raise(Source::Timer1);
    control.raise(Source::Lcd);
    assert_eq!(control.accepted(0, 1), None);
    assert!(!control.pending());
    control.enable = [0xff, 0xff];
    assert!(control.pending());
    assert_eq!(control.accepted(0, 0), None);
    assert_eq!(control.accepted(0, 1), Some(Source::Lcd));
    control.acknowledge(Source::Lcd);
    assert_eq!(control.accepted(3, 1), Some(Source::Timer1));
    // Mask 4 lets eight levels through; timer 1 is the tenth.
    assert_eq!(control.accepted(4, 1), None);
}

/// \[4]: one cycle, then 512 to 32,768 cycles for each count.
#[test]
fn prescaler_table() {
    let table = [0, 1, 2, 3, 4, 5, 6, 7].map(prescale);
    assert_eq!(table, [1, 512, 1024, 2048, 4096, 8192, 16_384, 32_768]);
}

/// The timer gives the same result however the time is divided.
#[test]
fn timer_is_exact() {
    let mut whole = Timer::default();
    whole.write_limit(5);
    whole.write_control(TIMER_RUN | 1);
    let mut pieces = whole;
    assert_eq!(whole.until_match(), Some(5 * 512));
    assert_eq!(whole.advance(5 * 512 - 1), 0);
    assert_eq!((whole.count, whole.until_match()), (4, Some(1)));
    assert_eq!(whole.advance(1), 1);
    assert_eq!(whole.count, 0);
    assert_eq!(whole.advance(10_000), 3);
    let total: u32 = (0..12_560).map(|_| pieces.advance(1)).sum();
    assert_eq!(total, 4);
    assert_eq!(pieces, whole);
}

#[test]
fn stopped_timer_does_nothing() {
    let mut timer = Timer::default();
    timer.write_limit(1);
    assert_eq!((timer.advance(100_000), timer.until_match()), (0, None));
}

/// Quirk 6: seconds or minutes in six bits, zero while stopped.
#[test]
fn clock_timer() {
    let mut clock = ClockTimer::default();
    clock.write(CLOCK_RUN | 0x3f);
    assert_eq!(clock.advance(32_767), 0);
    assert_eq!(clock.advance(1), 1);
    assert_eq!(clock.register, CLOCK_RUN);
    clock.write(CLOCK_RUN | CLOCK_MINUTES);
    assert_eq!(clock.advance(60 * 32_768), 1);
    assert_eq!(clock.register, CLOCK_RUN | CLOCK_MINUTES | 1);
    clock.write(0x25);
    assert_eq!((clock.register, clock.advance(1_000_000)), (0, 0));
}

fn video_ram() -> Box<[u8; VIDEO_RAM_LEN]> {
    vec![0; VIDEO_RAM_LEN]
        .into_boxed_slice()
        .try_into()
        .unwrap()
}

/// Quirks 7 and 8: columns of 40 bytes, top pixel in the high bits.
#[test]
fn lcd_column() {
    let mut ram = video_ram();
    ram[COLUMN_LEN] = 0b00_01_10_11;
    ram[0x2000 + COLUMN_LEN + 39] = 0b11_00_00_01;
    let mut lcd = LcdControl {
        control: DISPLAY_ON | 0x30,
        ..LcdControl::default()
    };
    assert_eq!(lcd.column(&ram, 0), [0; 160]);
    assert_eq!(lcd.column(&ram, 1)[..5], [0, 2, 3, 4, 0]);
    lcd.control = DISPLAY_ON | SECOND_PAGE;
    assert_eq!(lcd.column(&ram, 1)[156..], [4, 0, 0, 1]);
    lcd.control = SECOND_PAGE;
    assert_eq!(lcd.column(&ram, 1), [4; 160]);
}

/// Quirk 9: 8 KiB pages in four windows.
#[test]
fn mmu_windows() {
    let mmu = Mmu {
        registers: [9, 0x00, 0x20, 0x21, 0xff],
    };
    assert_eq!(mmu.external_address(0x1fff), None);
    assert_eq!(mmu.external_address(0x2000), Some(0));
    assert_eq!(mmu.external_address(0x4001), Some(0x4_0001));
    assert_eq!(mmu.external_address(0x7fff), Some(0x4_3fff));
    assert_eq!(mmu.external_address(0x9fff), Some(0x1f_ffff));
    assert_eq!(mmu.external_address(0xa000), None);
}

struct Memory {
    video: Vec<u8>,
    external: Vec<u8>,
    extended: Vec<u8>,
}

impl Memory {
    fn new() -> Self {
        Self {
            video: vec![0; VIDEO_RAM_LEN],
            external: vec![0; 0x8000],
            extended: vec![0; 0x2000],
        }
    }

    fn space(&mut self, space: Space) -> &mut Vec<u8> {
        match space {
            Space::VideoRam => &mut self.video,
            Space::External => &mut self.external,
            Space::ExtendedRam => &mut self.extended,
        }
    }
}

impl DmaBus for Memory {
    fn read(&mut self, space: Space, offset: u32) -> u8 {
        self.space(space)[usize::try_from(offset).unwrap()]
    }
    fn write(&mut self, space: Space, offset: u32, value: u8) {
        assert_ne!(space, Space::External);
        self.space(space)[usize::try_from(offset).unwrap()] = value;
    }
}

/// The identity palette.
const PLAIN: u8 = 0b11_10_01_00;

/// Quirk 10: ROM to the second page of video RAM at an odd pixel.
#[test]
fn dma_from_rom() {
    let mut memory = Memory::new();
    memory.external[0x4000 + 64] = 0b11_10_01_00;
    memory.video[0x2000..0x2003].fill(0xff);
    let mut dma = Dma {
        control: START | 0x02,
        source: [0, 1],
        size: [3, 0],
        destination: [3, 0],
        palette: PLAIN,
        bank: 1,
        pages: 2,
    };
    assert_eq!(dma.run(&mut memory, 40), Some(4));
    assert_eq!(dma.control, 0x02);
    // Value 0 is transparent, so the last pixel keeps its 3.
    assert_eq!(memory.video[0x2000..0x2002], [0b11_11_11_11, 0b10_01_11_11]);
    assert_eq!(dma.run(&mut memory, 40), None);
    dma.control = START | 0x02 | OVERWRITE;
    dma.run(&mut memory, 40);
    assert_eq!(memory.video[0x2001], 0b10_01_00_11);
}

/// Quirk 10: both source directions and the palette.
#[test]
fn dma_directions_and_palette() {
    let mut memory = Memory::new();
    memory.video[0] = 0b01_10_00_00;
    memory.video[40] = 0b11_01_00_00;
    let mut dma = Dma {
        control: START | OVERWRITE | SOURCE_ROWS_UP | SOURCE_PIXELS_LEFT,
        source: [1, 1],
        size: [1, 1],
        destination: [0, 2],
        // Swap values 1 and 2.
        palette: 0b11_01_10_00,
        ..Dma::default()
    };
    assert_eq!(dma.run(&mut memory, 40), Some(4));
    assert_eq!(memory.video[80], 0b10_11_00_00);
    assert_eq!(memory.video[120], 0b01_10_00_00);
}

/// Quirk 10: a source that runs past the first pixel wraps in its page.
#[test]
fn dma_wraps_inside_the_page() {
    let mut memory = Memory::new();
    memory.video[0x3fff] = 0b00_00_00_10;
    let mut dma = Dma {
        control: START | SOURCE_PIXELS_LEFT,
        source: [0, 0],
        size: [1, 0],
        destination: [0, 1],
        palette: PLAIN,
        pages: 1,
        ..Dma::default()
    };
    dma.run(&mut memory, 40);
    assert_eq!(memory.video[40], 0b00_10_00_00);
}

/// Quirk 10: extended RAM has 64-byte lines in both directions.
#[test]
fn dma_extended_ram() {
    let mut memory = Memory::new();
    memory.extended[128] = 0b10_00_00_00;
    let mut dma = Dma {
        control: START | 0x04,
        source: [0, 2],
        destination: [4, 1],
        palette: PLAIN,
        ..Dma::default()
    };
    dma.run(&mut memory, 40);
    assert_eq!(memory.video[41], 0b10_00_00_00);
    dma.control = START | 0x06;
    dma.source = [4, 1];
    dma.destination = [2, 3];
    dma.run(&mut memory, 40);
    assert_eq!(memory.extended[192], 0b00_00_10_00);
}

/// Register map: every register has its reset value, and a plain one
/// keeps what is written.
#[test]
fn register_file() {
    let mut file = RegisterFile::default();
    for register in REGISTERS.iter().chain(&TIMER_REGISTERS) {
        let address = u16::from(register.address);
        assert_eq!(file.read(address), register.reset, "{}", register.name);
    }
    for register in REGISTERS {
        let address = u16::from(register.address);
        file.write(address, 0xa5);
        let kept = if register.plain { 0xa5 } else { 0x25 };
        assert_eq!(file.read(address), kept, "{}", register.name);
    }
    // A write to one register reached no other.
    for register in REGISTERS {
        let kept = if register.plain { 0xa5 } else { 0x25 };
        assert_eq!(file.read(u16::from(register.address)), kept);
    }
    // The waves and the reserved addresses are memory.
    for address in [0x18, 0x3e, 0x60, 0x7f] {
        file.write(address, 0x5a);
        assert_eq!(file.read(address), 0x5a);
    }
}

/// Quirk 13: the sub oscillator loses no time when the divider changes.
#[test]
fn time_base_is_exact() {
    let mut file = RegisterFile::default();
    file.write(0x54, CLOCK_RUN);
    let mut total = 0;
    // main/2, /4, /8, /16, /32 and sub/2, in turn, with odd lengths.
    let codes = [0x20, 0x18, 0x10, 0x08, 0x00, 0x38];
    for (step, code) in codes.into_iter().cycle().take(6000).enumerate() {
        file.write(0x1a, code);
        total += file.advance(u32::try_from(step % 13).unwrap());
        let half_ticks = file.clock_timer.phase * HALF_TICKS_PER_SUB_PERIOD + file.sub_phase;
        assert_eq!(half_ticks, 2 * total);
    }
    assert!(total < MAIN_CLOCK_HZ);
    file.write(0x1a, 0x20);
    let cycles = file.until_request().unwrap();
    assert_eq!(cycles, (MAIN_CLOCK_HZ - total).div_ceil(2));
    let (whole, rest) = (cycles / MAX_ADVANCE, cycles % MAX_ADVANCE);
    for _ in 0..whole {
        file.advance(MAX_ADVANCE);
    }
    file.advance(rest - 1);
    assert_eq!(file.read(0x13), 0);
    file.advance(1);
    assert_eq!(file.read(0x13), 0x10);
}
