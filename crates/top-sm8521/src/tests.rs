// SPDX-License-Identifier: MPL-2.0
//! Unit tests. Numbers in brackets are references of the crate header:
//! \[1] is the Sharp data book for the sibling parts, \[2] the data sheet,
//! \[4] the reference.

extern crate std;

use std::{boxed::Box, vec, vec::Vec};

use crate::{
    clock::{
        ClockControl, HALF_TICKS_PER_SUB_PERIOD, MAIN_CLOCK_HZ, SystemClock, system_clock,
        warm_up_periods,
    },
    dma::{Dma, DmaBus, OVERWRITE, SOURCE_PIXELS_LEFT, SOURCE_ROWS_UP, START, Space},
    file::{REGISTERS, Register, RegisterFile, TIMER_REGISTERS},
    interrupt::{InterruptControl, Source, recognised_levels},
    lcd::{COLUMN_LEN, DISPLAY_ON, LcdControl, NORMALLY_BLACK, SECOND_PAGE, VIDEO_RAM_LEN},
    mmu::Mmu,
    port,
    sound::MAX_LEVEL,
    timer::{CLOCK_MINUTES, CLOCK_RUN, ClockTimer, TIMER_RUN, Timer, prescale},
    uart::{
        FRAMING, MATCHES_PER_BIT, NO_PARITY, ODD, OVERRUN, PARITY, RECEIVE, RECEIVE_FULL, TRANSMIT,
        TRANSMIT_EMPTY, TWO_STOPS, Uart,
    },
    watchdog::{Expiry, WATCHDOG_CLEAR, WATCHDOG_INTERRUPT, WATCHDOG_RUN, Watchdog},
};

/// \[2] pp. 19, 23: main/32 after reset, and a warm-up of 2^18 periods.
#[test]
fn reset_selects_the_slowest_main_clock() {
    let clock = ClockControl::reset();
    assert_eq!((clock.register, clock.ticks()), (0, 32));
    assert_eq!(clock.warm_up, 1 << 18);
}

/// \[2] p. 19: the selection counts at STOP, with bit 7 set.
#[test]
fn clock_changes_at_stop() {
    let mut clock = ClockControl::reset();
    clock.warm_up = 0;
    clock.register = 0x20;
    assert!(!clock.stop());
    assert_eq!(clock.ticks(), 32);
    clock.register = 0xa0;
    assert_eq!(clock.ticks(), 32);
    assert!(clock.stop());
    assert_eq!((clock.ticks(), clock.main_runs()), (2, true));
    clock.register = 0xf8;
    assert!(clock.stop());
    assert_eq!((clock.ticks(), clock.main_runs()), (675, false));
}

/// \[2] p. 19: the selector codes in bits 5..3; two are reserved.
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
    }
}

/// \[2] p. 19: the warm-up after STOP, longest for code 0.
#[test]
fn warm_up_codes() {
    let periods = [0x00, 0x01, 0x02, 0xff].map(warm_up_periods);
    assert_eq!(periods, [262_144, 131_072, 65_536, 32_768]);
}

/// \[1] and \[4]; \[2] p. 24 gives the same sources for each code.
#[test]
fn mask_table() {
    let levels = [0, 1, 2, 3, 4, 5, 6, 7].map(recognised_levels);
    assert_eq!(levels, [14, 14, 12, 10, 8, 6, 4, 2]);
}

/// \[2] pp. 24 to 26: the vector address and the request bit of each source.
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
    let mut control = InterruptControl::RESET;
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

/// \[2] p. 31: main/2, then main/1024 to main/65,536.
#[test]
fn prescaler_table() {
    let table = [0, 1, 2, 3, 4, 5, 6, 7].map(prescale);
    assert_eq!(table, [2, 1024, 2048, 4096, 8192, 16_384, 32_768, 65_536]);
}

/// The timer gives the same result however the time is divided.
#[test]
fn timer_is_exact() {
    let mut whole = Timer::RESET;
    whole.write_limit(5);
    whole.write_control(TIMER_RUN | 1);
    let mut pieces = whole;
    assert_eq!(whole.until_match(), Some(5 * 1024));
    assert_eq!(whole.advance(5 * 1024 - 1), 0);
    assert_eq!((whole.count, whole.until_match()), (4, Some(1)));
    assert_eq!(whole.advance(1), 1);
    assert_eq!(whole.count, 0);
    assert_eq!(whole.advance(20_000), 3);
    let total: u32 = (0..25_120).map(|_| pieces.advance(1)).sum();
    assert_eq!(total, 4);
    assert_eq!(pieces, whole);
}

#[test]
fn stopped_timer_does_nothing() {
    let mut timer = Timer::RESET;
    timer.write_limit(1);
    assert_eq!((timer.advance(100_000), timer.until_match()), (0, None));
}

/// Quirk 6: a counter of sixty seconds, and a request for each second or
/// for each time round.
#[test]
fn clock_timer() {
    let mut clock = ClockTimer::RESET;
    // The count is read only.
    clock.write(CLOCK_RUN | 0x3f);
    assert_eq!(clock.read(), CLOCK_RUN);
    assert_eq!(clock.advance(32_767), 0);
    assert_eq!(clock.advance(1), 1);
    assert_eq!(clock.read(), CLOCK_RUN | 1);
    clock.write(CLOCK_RUN | CLOCK_MINUTES);
    assert_eq!(clock.until_request(), Some(59 * 32_768));
    assert_eq!(clock.advance(58 * 32_768), 0);
    assert_eq!(clock.read(), CLOCK_RUN | CLOCK_MINUTES | 0x3b);
    assert_eq!(clock.advance(32_768 + 200), 1);
    assert_eq!(clock.read(), CLOCK_RUN | CLOCK_MINUTES);
    // Stopping keeps the low seven bits of the prescaler.
    clock.write(0x25);
    assert_eq!((clock.read(), clock.phase()), (0, 72));
    assert_eq!((clock.advance(1_000_000), clock.until_request()), (0, None));
}

/// Quirk 17: 256 counts, an overflow of either kind, and the clear bit.
#[test]
fn watchdog() {
    let mut dog = Watchdog::RESET;
    assert_eq!(dog.control(), 0x38);
    dog.write_control(WATCHDOG_RUN);
    dog.advance(100 * 8192 + 5, 0);
    assert_eq!(dog.count(), 100);
    dog.write_control(WATCHDOG_RUN | WATCHDOG_CLEAR);
    assert_eq!((dog.count(), dog.control()), (0, 0xb8));
    let left = dog.until_main().unwrap();
    assert_eq!(left, 256 * 8192 - 5);
    dog.advance(left - 1, 0);
    assert_eq!(dog.take_expiry(), None);
    dog.advance(1, 0);
    assert_eq!(dog.take_expiry(), Some(Expiry::Reset));
    assert_eq!((dog.take_expiry(), dog.count()), (None, 0));
    // Code 7 counts 256 periods of the sub oscillator.
    dog.write_control(WATCHDOG_RUN | WATCHDOG_INTERRUPT | 7);
    assert_eq!((dog.until_main(), dog.until_sub()), (None, Some(65_536)));
    dog.advance(1_000_000, 65_536);
    assert_eq!(dog.take_expiry(), Some(Expiry::Interrupt));
    dog.write_control(7);
    dog.advance(0, 65_536);
    assert_eq!((dog.take_expiry(), dog.count()), (None, 0));
}

/// Quirk 18: each pair of pins in its four modes.
#[test]
fn port_directions() {
    let control = 0b11_10_01_00;
    assert_eq!(port::outputs(control), 0xf0);
    assert_eq!(port::level(0b0101_0101, control), 0b0101_1111);
    assert_eq!(port::read(0b0101_0101, control, 0b0011_0110), 0b0101_0110);
    let mut file = RegisterFile::reset();
    file.write(0x16, 0x0f);
    assert_eq!((file.read(0x16), file.read_port(2, 0x12)), (0xff, 0x12));
    file.write(0x22, 0xaa);
    assert_eq!((file.read(0x16), file.port_level(2)), (0x0f, 0x0f));
}

/// Send through a loop back to the same port, for `matches` of timer 0,
/// and give the matches at which a frame ended.
fn loop_back(uart: &mut Uart, matches: u32) -> Vec<u32> {
    (1..=matches)
        .filter(|_| {
            uart.receive_pin = uart.transmit_pin();
            uart.advance(1)
        })
        .collect()
}

/// Quirk 20: every format, the frame length and both ends of a frame.
#[test]
fn uart_loop_back() {
    let bit = u32::from(MATCHES_PER_BIT);
    for format in 0..8 {
        let mut uart = Uart::RESET;
        uart.write_control(TRANSMIT | RECEIVE | format);
        for value in [0x00, 0x5a, 0x80, 0xff] {
            uart.write_data(value);
            assert_eq!(uart.status() & TRANSMIT_EMPTY, 0);
            let parity = u32::from(format & NO_PARITY == 0);
            let stops = 1 + u32::from(format & TWO_STOPS);
            let ends = loop_back(&mut uart, 20 * bit);
            // The receiver ends in the middle of the first stop bit.
            assert_eq!(
                ends,
                [(9 + parity) * bit + bit / 2, (9 + parity + stops) * bit],
                "{format}"
            );
            assert_eq!(uart.read_status(), TRANSMIT_EMPTY | RECEIVE_FULL);
            assert_eq!(uart.read_data(), value);
            assert_eq!(uart.status(), TRANSMIT_EMPTY);
        }
    }
}

/// Quirk 20: the three errors, and the read that clears them.
#[test]
fn uart_errors() {
    let bits = |uart: &mut Uart, bits: &[bool]| {
        for &bit in bits {
            uart.receive_pin = bit;
            uart.advance(MATCHES_PER_BIT.into());
        }
    };
    // Start, the byte 01h, and a parity bit that is right for odd parity.
    let mut frame = [false; 11];
    frame[1] = true;
    frame[10] = true;
    let mut uart = Uart::RESET;
    uart.write_control(RECEIVE | ODD);
    bits(&mut uart, &frame);
    assert_eq!(uart.status(), TRANSMIT_EMPTY | RECEIVE_FULL);
    // The byte was not read, and the next frame has the wrong parity.
    frame[2] = true;
    bits(&mut uart, &frame);
    let errors = TRANSMIT_EMPTY | RECEIVE_FULL | OVERRUN | PARITY;
    assert_eq!(uart.read_status(), errors);
    assert_eq!(uart.read_status(), TRANSMIT_EMPTY | RECEIVE_FULL);
    assert_eq!(uart.read_data(), 1);
    frame[2] = false;
    frame[10] = false;
    bits(&mut uart, &frame[..10]);
    uart.receive_pin = false;
    uart.advance(u32::from(MATCHES_PER_BIT / 2));
    assert_eq!(
        uart.status() & (FRAMING | RECEIVE_FULL),
        FRAMING | RECEIVE_FULL
    );
}

/// Quirk 20: the bit rate comes from timer 0, and the end requests the
/// interrupt.
#[test]
fn uart_through_the_registers() {
    let mut file = RegisterFile::reset();
    for (address, value) in [(0x51, 3), (0x50, 0x80), (0x2e, 0x14), (0x2b, 0x55)] {
        file.write(address, value);
    }
    // Ten bits of 32 matches of three counts of two periods.
    let frame = 10 * 32 * 3 * 2;
    file.run(frame - 1, true);
    assert_eq!(file.peek(0x12) & 0x08, 0);
    file.run(1, true);
    assert_eq!(file.peek(0x12) & 0x08, 0x08);
    assert_eq!(file.read(0x2d), 0x02);
}

/// Quirk 20: keep the current timer phase and report transitions only.
#[test]
fn serial_edges_follow_timer_matches_across_a_split_bit() {
    let mut file = RegisterFile::reset();
    file.write(0x51, 3);
    file.write(0x50, TIMER_RUN);
    file.run(5, true); // One period left until the first match.
    file.write(0x2e, TRANSMIT | NO_PARITY);
    file.write(0x2b, 0x03);
    let mut whole = file;
    let mut edges = Vec::new();
    whole.run_with_serial(2_000, true, |at, high| edges.push((at, high)));
    // At 192 periods per bit, 03h changes level at data bits 0 and 2
    // and at the stop bit. Five periods of timer 0 had already elapsed.
    assert_eq!(edges, [(187, true), (571, false), (1_723, true)]);

    let mut split = Vec::new();
    for (from, to) in [(0, 186), (186, 187), (187, 403), (403, 2_000)] {
        file.run_with_serial(to - from, true, |at, high| split.push((from + at, high)));
    }
    assert_eq!(split, edges);
    assert_eq!(file, whole);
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
    let mut lcd = LcdControl::RESET;
    lcd.control = DISPLAY_ON | 0x30;
    assert_eq!(lcd.column(ram.as_slice(), 0), [0; 160]);
    assert_eq!(lcd.column(ram.as_slice(), 1)[..5], [0, 2, 3, 4, 0]);
    lcd.control |= NORMALLY_BLACK;
    assert_eq!(lcd.column(ram.as_slice(), 1)[..5], [4, 2, 1, 0, 4]);
    lcd.control = DISPLAY_ON | SECOND_PAGE;
    assert_eq!(lcd.column(ram.as_slice(), 1)[156..], [4, 0, 0, 1]);
    lcd.control = SECOND_PAGE;
    assert_eq!(lcd.column(ram.as_slice(), 1), [4; 160]);
}

/// Quirk 19: the formula of \[2] pp. 37, 38 at the values that software is
/// known to write \[4], and at the other end of the range.
#[test]
fn lcd_timing() {
    let mut lcd = LcdControl::RESET;
    lcd.horizontal = 0x07;
    lcd.vertical = 0x27;
    assert_eq!(
        (lcd.line_ticks(), lcd.lines(), lcd.blank_lines()),
        (640, 200, 7)
    );
    let mut pieces = lcd;
    assert_eq!(lcd.until_blank(), Some(200 * 640));
    assert_eq!(lcd.advance(200 * 640 - 1), 0);
    assert_eq!((lcd.line(), lcd.read_vertical()), (199, 0x27));
    assert_eq!(lcd.advance(1), 1);
    assert_eq!((lcd.line(), lcd.read_vertical()), (200, 0xa7));
    assert_eq!(lcd.until_blank(), Some(207 * 640));
    assert_eq!(lcd.advance(7 * 640), 0);
    assert_eq!((lcd.line(), lcd.read_vertical()), (0, 0x27));
    assert_eq!(lcd.advance(3 * 207 * 640), 3);
    let blanks: u32 = (0..207 * 640 * 4 / 9).map(|_| pieces.advance(9)).sum();
    assert_eq!(blanks, 4);
    assert_eq!(pieces, lcd);
    lcd.control = 0x0e;
    lcd.horizontal = 0x3f;
    lcd.vertical = 0x10;
    assert_eq!((lcd.line_ticks(), lcd.lines()), (50 * 16 * 32, 160));
    assert_eq!((lcd.until_blank(), lcd.advance(10_000_000)), (None, 0));
}

/// The lines that began come out the same for one call and for many.
#[test]
fn lcd_lines_begun() {
    let mut lcd = LcdControl::RESET;
    lcd.horizontal = 0x07;
    lcd.vertical = 0x27;
    let mut pieces = lcd;
    let ticks = 640 * 207 * 2 + 300;
    lcd.advance(ticks);
    let whole: Vec<_> = lcd.begun(ticks).collect();
    let expected: Vec<_> = (1..=414).map(|line| (640 * line, line % 207)).collect();
    assert_eq!(whole, expected);
    let mut parts = Vec::new();
    for start in (0..ticks).step_by(20) {
        pieces.advance(20);
        parts.extend(pieces.begun(20).map(|(at, line)| (start + at, line)));
    }
    assert_eq!(parts, expected);
    assert_eq!(pieces.begun(0).count(), 0);
}

/// Quirk 9: 8 KiB pages in four windows.
#[test]
fn mmu_windows() {
    let mut mmu = Mmu {
        registers: [0, 0x00, 0x20, 0x21, 0xff],
        external_boot: false,
        boot_prefetch: false,
    };
    assert_eq!(mmu.external_address(0x1fff), None);
    assert_eq!(mmu.external_address(0x2000), Some(0));
    assert_eq!(mmu.external_address(0x4001), Some(0x4_0001));
    assert_eq!(mmu.external_address(0x7fff), Some(0x4_3fff));
    assert_eq!(mmu.external_address(0x9fff), Some(0x1f_ffff));
    assert_eq!(mmu.external_address(0xa000), None);
    // MMU0 counts once it is written, and arms the one-byte prefetch once.
    mmu.write(0, 9);
    assert!(mmu.external_boot);
    assert!(mmu.boot_prefetch);
    assert!(mmu.take_boot_prefetch());
    assert!(!mmu.boot_prefetch);
    assert!(!mmu.take_boot_prefetch());
    assert_eq!(mmu.external_address(0x0fff), None);
    assert_eq!(mmu.external_address(0x1000), Some(0x1_3000));
    // A second write to MMU0 does not re-arm the internal-ROM prefetch.
    mmu.write(0, 10);
    assert!(!mmu.boot_prefetch);
    assert_eq!(mmu.external_address(0x1000), Some(0x1_5000));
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
        ..Dma::RESET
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
        ..Dma::RESET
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
        ..Dma::RESET
    };
    dma.run(&mut memory, 40);
    assert_eq!(memory.video[41], 0b10_00_00_00);
    dma.control = START | 0x06;
    dma.source = [4, 1];
    dma.destination = [2, 3];
    dma.run(&mut memory, 40);
    assert_eq!(memory.extended[192], 0b00_00_10_00);
}

/// Register map: every register has its reset value and keeps the bits
/// that it can.
#[test]
fn register_file() {
    let mut file = RegisterFile::reset();
    for register in REGISTERS.iter().chain(&TIMER_REGISTERS) {
        let address = u16::from(register.address);
        assert_eq!(file.read(address), register.reset, "{}", register.name);
    }
    // SM8521 pp. 21, 37 name register 0030h "LCC".
    assert_eq!(
        REGISTERS.iter().find(|r| r.address == 0x30).unwrap().name,
        "LCC"
    );
    let kept = |register: &Register| (0xa5 & register.kept) | (register.reset & !register.kept);
    for register in &REGISTERS {
        let address = u16::from(register.address);
        file.write(address, 0xa5);
        assert_eq!(file.read(address), kept(register), "{}", register.name);
    }
    // A write to one register reached no other. The ports read their
    // latches where the control registers made them outputs.
    for register in &REGISTERS {
        let expected = match register.address {
            0x14..=0x17 => 0xaf,
            _ => kept(register),
        };
        assert_eq!(
            file.read(register.address.into()),
            expected,
            "{}",
            register.name
        );
    }
    // A wave is locked while its channel is on.
    file.write(0x60, 0x5a);
    assert_eq!(file.read(0x60), 0);
    file.write(0x40, 0);
    // The waves and the reserved addresses are memory.
    for address in [0x18, 0x3e, 0x60, 0x7f] {
        file.write(address, 0x5a);
        assert_eq!(file.read(address), 0x5a);
    }
}

/// Quirk 13: the sub oscillator loses no time when the divider changes.
#[test]
fn time_base_is_exact() {
    let mut file = RegisterFile::reset();
    file.write(0x54, CLOCK_RUN);
    file.write(0x11, 0x10);
    let mut total = 0;
    // main/2, /4, /8, /16, /32 and sub/2, in turn, with odd lengths.
    let codes = [0xa0, 0x98, 0x90, 0x88, 0x80, 0xb8];
    for (step, code) in codes.into_iter().cycle().take(6000).enumerate() {
        file.write(0x1a, code);
        assert!(file.clock.stop());
        total += file.advance(u32::try_from(step % 13).unwrap());
        let halves = file.clock_timer.phase() * HALF_TICKS_PER_SUB_PERIOD + file.sub_phase;
        assert_eq!(halves, 2 * total);
    }
    assert!(total < MAIN_CLOCK_HZ);
    let left = file.until_request(true).unwrap();
    assert_eq!(left, MAIN_CLOCK_HZ - total);
    file.run(left - 1, true);
    assert_eq!(file.read(0x13), 0);
    file.run(1, true);
    assert_eq!(file.read(0x13), 0x10);
}

/// With the main oscillator stopped, only the clock timer goes on.
#[test]
fn sub_oscillator_alone() {
    let mut file = RegisterFile::reset();
    for (address, value) in [
        (0x10, 0xff),
        (0x11, 0xff),
        (0x50, 0x81),
        (0x54, 0x80),
        (0x32, 1),
    ] {
        file.write(address, value);
    }
    assert_eq!(file.until_request(true), Some(1024));
    assert_eq!(file.until_request(false), Some(MAIN_CLOCK_HZ));
    let (timer, lcd) = (file.timers[0], file.lcd);
    file.run(MAIN_CLOCK_HZ, false);
    assert_eq!((file.timers[0], file.lcd), (timer, lcd));
    assert_eq!([file.read(0x12), file.read(0x13)], [0, 0x10]);
}

/// Quirk 10: a copy one pixel to the right over itself repeats the first
/// pixel, because it reads what it has just written.
#[test]
fn dma_overlap() {
    let mut memory = Memory::new();
    memory.video[0] = 0b01_10_11_00;
    let mut dma = Dma {
        control: START | OVERWRITE,
        size: [2, 0],
        destination: [1, 0],
        palette: PLAIN,
        ..Dma::RESET
    };
    dma.run(&mut memory, 40);
    assert_eq!(memory.video[0], 0b01_01_01_01);
}

/// Quirk 10: in each mode, a block that leaves its page goes on at the
/// start of the same page. In video RAM, line 204 is the last that
/// starts inside it.
#[test]
fn dma_page_crossing() {
    // (mode, source, destination, cell read by the second row, cell it writes)
    let cases = [
        (
            0x00,
            [0, 204],
            [0, 0],
            (Space::VideoRam, 8),
            (Space::VideoRam, 40),
        ),
        (
            0x00,
            [0, 0],
            [0, 204],
            (Space::VideoRam, 40),
            (Space::VideoRam, 8),
        ),
        (
            0x02,
            [0, 255],
            [0, 0],
            (Space::External, 0x4000),
            (Space::VideoRam, 40),
        ),
        (
            0x04,
            [0, 127],
            [0, 0],
            (Space::ExtendedRam, 0),
            (Space::VideoRam, 40),
        ),
        (
            0x06,
            [0, 0],
            [0, 127],
            (Space::VideoRam, 40),
            (Space::ExtendedRam, 0),
        ),
    ];
    for (mode, source, destination, from, to) in cases {
        let mut memory = Memory::new();
        memory.space(from.0)[from.1] = 0b10_00_00_00;
        let mut dma = Dma {
            control: START | mode,
            source,
            size: [0, 1],
            destination,
            palette: PLAIN,
            bank: 1,
            ..Dma::RESET
        };
        dma.run(&mut memory, 40);
        assert_eq!(memory.space(to.0)[to.1], 0b10_00_00_00, "{mode:02x}");
    }
}

/// Collect the changes of the output over `ticks`, played in pieces.
fn changes(file: &mut RegisterFile, ticks: u32, piece: u32) -> Vec<(u32, u16)> {
    let mut heard = Vec::new();
    let mut start = 0;
    while start < ticks {
        let length = piece.min(ticks - start);
        file.play(length, |offset, level| heard.push((start + offset, level)));
        start += length;
    }
    heard
}

/// Quirks 14 and 15: exact sample times, however the time is divided,
/// signed samples, and silence when the channel is switched off.
#[test]
fn wave_channels() {
    let mut file = RegisterFile::reset();
    // Samples 1, 2 .. 15, 0 and again; the second channel holds -1.
    for index in 0..16u16 {
        let low = u8::try_from(2 * index + 1).unwrap() & 15;
        let high = u8::try_from(2 * index + 2).unwrap() & 15;
        file.write(0x60 + index, high << 4 | low);
        file.write(0x70 + index, 0xff);
    }
    // Level bits 7..5 and constant bits 15..12 do not count.
    for (address, value) in [(0x42, 0xe2), (0x44, 31), (0x46, 0xf1), (0x47, 4), (0x49, 9)] {
        file.write(address, value);
    }
    file.write(0x40, 0x83);
    // The registers count from the end of the instruction.
    assert_eq!(changes(&mut file, 1, 1), [(1, 256 + 2 - 31)]);
    let mut pieces = file;
    let pace = 0x103;
    let heard = changes(&mut file, 40 * pace, u32::MAX);
    assert_eq!(heard, changes(&mut pieces, 40 * pace, 7));
    assert_eq!(file, pieces);
    let expected: Vec<_> = (1..40u32)
        .map(|step| {
            let sample = i32::try_from((step + 1) % 16).unwrap();
            let signed = if sample < 8 { sample } else { sample - 16 };
            (step * pace, u16::try_from(256 + 2 * signed - 31).unwrap())
        })
        .collect();
    assert_eq!(heard, expected);
    file.write(0x40, 0x80);
    // A step is due now; the register counts one tick later.
    assert_eq!(
        changes(&mut file, 100 * pace, 1),
        [(0, 256 - 14 - 31), (1, 256)]
    );
}

/// Quirks 14 and 16. A write ending just before, on or after the
/// third reload changes the duration of the first sample starting at
/// or after the write. It never stretches a sample already in progress.
#[test]
fn wave_constant_is_sampled_at_reload_on_both_channels() {
    for (bank, timer, level, enable) in [(0x60, 0x46, 0x42, 0x81), (0x70, 0x48, 0x44, 0x82)] {
        let mut start = RegisterFile::reset();
        start.write(bank, 0x21);
        start.write(bank + 1, 0x43);
        start.write(bank + 2, 0x65);
        start.write(timer + 1, 5); // Four periods per sample.
        start.write(level, 1);
        start.write(0x40, enable);
        start.play(0, |tick, value| assert_eq!((tick, value), (0, 257)));
        for end in [11, 12, 13] {
            let mut file = start;
            let before = file.wave_data();
            file.write(timer, 1);
            file.write(timer + 1, 3); // Now 258 periods.
            let mut heard = Vec::new();
            file.play_from(&before, end, |at, value| heard.push((at, value)));
            file.play(280 - end, |at, value| heard.push((end + at, value)));
            let mut expected = vec![(4, 258), (8, 259), (12, 260)];
            if end > 12 {
                expected.extend([(16, 261), (274, 262)]);
            } else {
                expected.push((270, 261));
            }
            assert_eq!(heard, expected, "bank {bank:x}, write ends at {end}");
        }
    }
}

/// U-4440. A forbidden constant holds the current sample and position.
/// A valid constant resumes at the next nibble once the write ends.
#[test]
fn held_wave_keeps_its_sample_until_the_write_ends() {
    for constant in [0, 1] {
        let mut file = RegisterFile::reset();
        file.write(0x60, 0x21);
        file.write(0x61, 0x43);
        file.write(0x42, 1);
        file.write(0x47, constant);
        file.write(0x40, 0x81);
        assert_eq!(changes(&mut file, 20, 1), [(1, 257)]);
        let before = file.wave_data();
        file.write(0x47, 5);
        file.play_from(&before, 10, |_, _| {
            panic!("sample advanced during the write")
        });
        assert_eq!(changes(&mut file, 8, 1), [(0, 258), (4, 259)]);
    }
}

/// Quirk 15: a sum beyond the converter stops at its ends.
#[test]
fn mixer_limits() {
    for (wave, level) in [(0x77, MAX_LEVEL), (0x88, 0)] {
        let mut file = RegisterFile::reset();
        for (address, value) in [(0x60, wave), (0x70, wave), (0x42, 31), (0x44, 31)] {
            file.write(address, value);
        }
        file.write(0x40, 0x83);
        file.play(1, |_, _| {});
        assert_eq!(file.sound.output(), level.min(256 + 2 * 7 * 31));
    }
}

/// Quirk 16: D/A writes appear at the ticks where their instructions end,
/// and only while the register is heard.
#[test]
fn dac_writes() {
    let mut file = RegisterFile::reset();
    let mut heard = Vec::new();
    let mut now = 0;
    for (control, value, ticks) in [
        (0x88, 10, 100),
        (0x88, 20, 33),
        (0x88, 20, 50),
        (0x8c, 30, 64),
        (0x08, 40, 64),
        (0x88, 255, 7),
    ] {
        file.write(0x40, control);
        file.write(0x4e, value);
        file.play(ticks, |offset, level| heard.push((now + offset, level)));
        now += ticks;
    }
    // With the noise channel on, only its silence is heard.
    assert_eq!(
        heard,
        [(100, 20), (133, 40), (247, 256), (311, 0), (318, MAX_LEVEL)]
    );
}
