// SPDX-License-Identifier: MPL-2.0
//! Tests of the on-chip devices against the numbered rules in their module
//! headers.

extern crate std;

use std::vec::Vec;

use crate::Peripherals;
use crate::dma::{self, BusSide, Device};
use crate::i2c::{self, EmptyBus, I2cBus};
use crate::interrupts::{Origin, Pin, Source};
use crate::mmu::{self, Access, Fault, Mmu};
use crate::serial::{self, Character};
use crate::timer;

const LIR: u32 = 0x8000_1001;
const IDR: u32 = 0x8000_2001;
const ISR: u32 = 0x8000_2005;
const ICR: u32 = 0x8000_2007;
const ICCR: u32 = 0x8000_2009;
const UMR: u32 = 0x8000_2011;
const USR: u32 = 0x8000_2013;
const UCSR: u32 = 0x8000_2015;
const UCR: u32 = 0x8000_2017;
const UTHR: u32 = 0x8000_2019;
const URHR: u32 = 0x8000_201b;
const TSR: u32 = 0x8000_2020;
const TCR: u32 = 0x8000_2021;
const PICR1: u32 = 0x8000_2045;
const PICR2: u32 = 0x8000_2047;
const DMA1: u32 = 0x8000_4000;
const DMA2: u32 = 0x8000_4040;

fn chip(writes: &[(u32, u8)]) -> Peripherals {
    let mut chip = Peripherals::reset();
    for &(address, value) in writes {
        assert!(chip.write(address, value), "{address:X}");
    }
    chip
}

fn status(chip: &Peripherals, address: u32) -> u8 {
    chip.peek(address).expect("a register")
}

// ---- UART

/// Lets time pass and returns the bytes that left the UART.
fn run_uart(chip: &mut Peripherals, clocks: u32, external: u32) -> Vec<u8> {
    let mut sent = Vec::new();
    chip.advance_serial(clocks, external, &mut EmptyBus, |c| sent.push(c.data));
    sent
}

const ENABLE_BOTH: u8 = 0x05;

#[test]
fn uart_status_is_clear_after_reset_until_enabled() {
    let mut chip = Peripherals::reset();
    assert_eq!(status(&chip, USR), serial::USR_ONES);
    chip.write(UCR, ENABLE_BOTH);
    let ready = serial::USR_TX_READY | serial::USR_TX_EMPTY;
    assert_eq!(status(&chip, USR), serial::USR_ONES | ready);
}

#[test]
fn uart_character_takes_its_bits_at_the_selected_rate() {
    // 8 bits, even parity, two stop bits: 12 bits at 256 * 2 clocks.
    let time = 12 * 512;
    let mut chip = chip(&[(UMR, 0x0f), (UCSR, 0x07), (UCR, ENABLE_BOTH), (UTHR, 0xa7)]);
    assert!(run_uart(&mut chip, time - 1, 0).is_empty());
    // The byte is in the shift register: ready, not empty.
    let flags = serial::USR_TX_READY | serial::USR_TX_EMPTY;
    assert_eq!(status(&chip, USR) & flags, serial::USR_TX_READY);
    assert_eq!(run_uart(&mut chip, 1, 0), [0xa7]);
    assert_eq!(status(&chip, USR) & flags, flags);
}

#[test]
fn uart_external_clock_counts_pin_edges_only() {
    let mut chip = chip(&[(UCSR, 0x87), (UMR, 0x01), (UCR, ENABLE_BOTH), (UTHR, 0x31)]);
    assert!(run_uart(&mut chip, 1_000_000, 10 * 256 - 1).is_empty());
    assert_eq!(run_uart(&mut chip, 0, 1), [0x31]);
}

#[test]
fn uart_sends_the_held_byte_right_after_the_shifted_one() {
    let mut chip = chip(&[(UCSR, 0x07), (UCR, ENABLE_BOTH), (UTHR, 0xc1)]);
    assert!(run_uart(&mut chip, 0, 0).is_empty());
    chip.write(UTHR, 0x42);
    // Seven data bits, no parity, one stop bit: 9 bits each.
    assert_eq!(run_uart(&mut chip, 2 * 9 * 512, 0), [0x41, 0x42]);
}

#[test]
fn uart_waits_for_enable_cts_and_break() {
    let long = 1 << 24;
    let mut chip = chip(&[(UTHR, 0x11)]);
    assert!(run_uart(&mut chip, long, 0).is_empty());
    chip.write(UMR, serial::UMR_CTS);
    chip.write(UCR, 0x65);
    assert!(chip.uart.sending_break());
    chip.uart.set_clear_to_send(true);
    assert!(run_uart(&mut chip, long, 0).is_empty());
    chip.uart.set_clear_to_send(false);
    chip.write(UCR, 0x75);
    assert!(run_uart(&mut chip, long, 0).is_empty());
    chip.uart.set_clear_to_send(true);
    assert_eq!(run_uart(&mut chip, long, 0), [0x11]);
}

#[test]
fn uart_receive_errors_and_their_reset() {
    let mut chip = chip(&[(UMR, 0x09), (UCR, ENABLE_BOTH)]);
    let good = chip.uart.frame(0x4d);
    // 4D has four ones: odd parity adds a fifth.
    assert!(good.parity);
    let cases = [
        (good, 0),
        (
            Character {
                parity: false,
                ..good
            },
            serial::USR_PARITY,
        ),
        (
            Character {
                stop: false,
                ..good
            },
            serial::USR_FRAMING,
        ),
        (
            Character {
                data: 0,
                parity: false,
                stop: false,
            },
            serial::USR_BREAK,
        ),
    ];
    for (character, errors) in cases {
        assert_eq!(chip.receive_character(character), None);
        let flags = serial::USR_ERRORS | serial::USR_RX_READY;
        assert_eq!(status(&chip, USR) & flags, errors | serial::USR_RX_READY);
        assert_eq!(chip.read(URHR), Some(character.data));
        assert_eq!(status(&chip, USR) & flags, errors);
        chip.write(UCR, 0x40 | ENABLE_BOTH);
        assert_eq!(status(&chip, USR) & flags, 0);
    }
}

#[test]
fn uart_overrun_keeps_the_first_character() {
    let mut chip = chip(&[(UCR, ENABLE_BOTH), (PICR2, 0x50)]);
    for value in [0x4d, 0x4a] {
        let character = chip.uart.frame(value);
        chip.receive_character(character);
    }
    assert_ne!(status(&chip, USR) & serial::USR_OVERRUN, 0);
    assert_eq!(chip.pending_interrupt(), Some((5, Source::UartReceive)));
    assert_eq!(chip.read(URHR), Some(0x4d));
    assert_eq!(chip.pending_interrupt(), None);
}

#[test]
fn uart_modes_route_characters() {
    let c = Character {
        data: 0x35,
        parity: false,
        stop: true,
    };
    let echo = |mode| {
        let mut chip = chip(&[(UMR, mode), (UCR, ENABLE_BOTH)]);
        let echo = chip.receive_character(c);
        (echo, chip.uart.receiver_ready())
    };
    assert_eq!(echo(0), (None, true));
    assert_eq!(echo(serial::UMR_AUTO_ECHO), (Some(c), true));
    assert_eq!(echo(serial::UMR_REMOTE_LOOPBACK), (Some(c), false));
    let mut chip = chip(&[
        (UMR, serial::UMR_LOCAL_LOOPBACK),
        (UCR, ENABLE_BOTH),
        (UTHR, 0x35),
    ]);
    assert!(run_uart(&mut chip, 1 << 24, 0).is_empty());
    assert_eq!(chip.read(URHR), Some(0x35));
}

#[test]
fn transmitter_request_latches_once_per_event() {
    let mut chip = chip(&[(PICR2, 0x03), (UCR, ENABLE_BOTH)]);
    assert_eq!(chip.pending_interrupt(), Some((3, Source::UartTransmit)));
    chip.acknowledge(Source::UartTransmit);
    // Still ready, but nothing new happened.
    chip.read(USR);
    assert_eq!(chip.pending_interrupt(), None);
    chip.write(UTHR, 0);
    run_uart(&mut chip, 1, 0);
    assert_eq!(chip.pending_interrupt(), Some((3, Source::UartTransmit)));
}

// ---- I²C

#[derive(Debug, Eq, PartialEq)]
enum Seen {
    Start,
    Write(u8),
    Read,
    Acknowledge(bool),
    Stop,
}

/// A slave at address 0x50 that returns 1, 2, 3 and so on.
#[derive(Default)]
struct Slave {
    seen: Vec<Seen>,
    next: u8,
}

impl I2cBus for Slave {
    fn start(&mut self) {
        self.seen.push(Seen::Start);
    }
    fn write(&mut self, value: u8) -> bool {
        let first = self.seen.last() == Some(&Seen::Start);
        self.seen.push(Seen::Write(value));
        !first || value >> 1 == 0x50
    }
    fn read(&mut self) -> u8 {
        self.seen.push(Seen::Read);
        self.next += 1;
        self.next
    }
    fn acknowledge(&mut self, positive: bool) {
        self.seen.push(Seen::Acknowledge(positive));
    }
    fn stop(&mut self) {
        self.seen.push(Seen::Stop);
    }
}

/// Runs whole bits at divisor code 5 (150 clocks) and returns the status.
fn run_i2c(chip: &mut Peripherals, bus: &mut Slave, bits: u32) -> u8 {
    chip.advance_serial(bits * 150, 0, bus, |_| {});
    status(chip, ISR)
}

const START: u8 = 0xf0;
const STOP: u8 = 0xd0;

#[test]
fn i2c_divisors_give_the_published_frequencies() {
    // Table 54, in hertz, at 19.6608 and 30 MHz.
    for (code, first, second) in [(1, 126_025, 192_308), (5, 65_533, 100_000), (31, 799, 1220)] {
        let divisor = u32::from(i2c::I2C_DIVISORS[code]);
        assert!((9_830_400 / divisor).abs_diff(first) <= 5, "{code}");
        assert!((15_000_000 / divisor).abs_diff(second) <= 1, "{code}");
    }
}

#[test]
fn i2c_master_sends_bytes_and_stops() {
    let mut chip = chip(&[
        (ICCR, 5),
        (ICR, i2c::ICR_ENABLE),
        (PICR1, 0x20),
        (IDR, 0xa0),
    ]);
    let mut bus = Slave::default();
    chip.write(ISR, START);
    assert_eq!(run_i2c(&mut chip, &mut bus, 9), START);
    assert_eq!(run_i2c(&mut chip, &mut bus, 1), 0xe0);
    assert_eq!(chip.pending_interrupt(), Some((2, Source::I2c)));
    chip.write(IDR, 0x77);
    assert_eq!(chip.pending_interrupt(), None);
    assert_eq!(run_i2c(&mut chip, &mut bus, 9), 0xe0);
    chip.write(ISR, STOP);
    assert_eq!(status(&chip, ISR), START);
    // Bus free, transfer reported.
    assert_eq!(run_i2c(&mut chip, &mut bus, 1), 0xc0);
    let expected = [
        Seen::Start,
        Seen::Write(0xa0),
        Seen::Write(0x77),
        Seen::Stop,
    ];
    assert_eq!(bus.seen, expected);
}

#[test]
fn i2c_missing_slave_leaves_the_last_bit_high() {
    let mut chip = chip(&[(ICCR, 5), (ICR, i2c::ICR_ENABLE), (IDR, 0x40), (ISR, START)]);
    let seen = run_i2c(&mut chip, &mut Slave::default(), 10);
    assert_eq!(seen, 0xe0 | i2c::ISR_LAST_BIT);
}

#[test]
fn i2c_master_receives_with_the_chosen_acknowledge() {
    let acknowledge = i2c::ICR_ENABLE | i2c::ICR_ACKNOWLEDGE;
    let mut chip = chip(&[(ICCR, 5), (ICR, acknowledge), (IDR, 0xa1), (ISR, START)]);
    let mut bus = Slave::default();
    // The transmitter bit drops after the read address.
    assert_eq!(run_i2c(&mut chip, &mut bus, 10), 0xa0);
    chip.write(ISR, 0xb0);
    assert_eq!(run_i2c(&mut chip, &mut bus, 8), 0xa0);
    assert_eq!(chip.read(IDR), Some(1));
    assert_eq!(run_i2c(&mut chip, &mut bus, 9), 0xa0);
    chip.write(ICR, i2c::ICR_ENABLE);
    assert_eq!(chip.read(IDR), Some(2));
    assert_eq!(run_i2c(&mut chip, &mut bus, 1), 0xa0);
    chip.write(ISR, STOP);
    run_i2c(&mut chip, &mut bus, 1);
    let expected = [
        Seen::Start,
        Seen::Write(0xa1),
        Seen::Read,
        Seen::Acknowledge(true),
        Seen::Read,
        Seen::Acknowledge(false),
        Seen::Stop,
    ];
    assert_eq!(bus.seen, expected);
}

#[test]
fn i2c_stops_on_disable_and_illegal_divisor() {
    let mut bus = Slave::default();
    let mut illegal = chip(&[(ICR, i2c::ICR_ENABLE), (IDR, 0xa0), (ISR, START)]);
    run_i2c(&mut illegal, &mut bus, 1000);
    let mut disabled = chip(&[(ICCR, 5), (ICR, i2c::ICR_ENABLE), (IDR, 0xa0), (ISR, START)]);
    disabled.write(ICR, 0);
    run_i2c(&mut disabled, &mut bus, 1000);
    assert!(bus.seen.is_empty());
}

#[test]
fn i2c_start_on_a_busy_bus_loses_arbitration() {
    let mut chip = chip(&[
        (ISR, i2c::ISR_BUS_BUSY | i2c::ISR_PENDING_N),
        (ICR, i2c::ICR_ENABLE),
        (ISR, START),
    ]);
    let expected = i2c::ISR_BUS_BUSY | i2c::ISR_ARBITRATION_LOST;
    assert_eq!(status(&chip, ISR), expected);
    chip.read(IDR);
    assert_eq!(status(&chip, ISR), i2c::ISR_BUS_BUSY | i2c::ISR_PENDING_N);
}

// ---- Timers

#[test]
fn timer_match_drives_its_pin() {
    // T1 matches at 2, T2 off; T0 starts at FFFF and reloads 0.
    let mut chip = chip(&[
        (TCR, 0x10),
        (0x8000_2027, 2),
        (0x8000_2024, 0xff),
        (0x8000_2025, 0xff),
        (PICR1, 0x01),
    ]);
    chip.tick_timer();
    assert_eq!(chip.timer.output(1), Some(true));
    assert_eq!(chip.timer.output(2), None);
    chip.write(TSR, 0xff);
    chip.write(PICR1, 0x09);
    chip.tick_timer();
    assert_eq!((status(&chip, TSR), chip.pending_interrupt()), (0, None));
    chip.tick_timer();
    assert_eq!(status(&chip, TSR), timer::TSR_T1_MATCH);
    assert_eq!(chip.timer.output(1), Some(false));
    assert_eq!(chip.pending_interrupt(), Some((1, Source::Timer)));
}

#[test]
fn timer_capture_and_count_follow_the_selected_edges() {
    // T1 captures on a falling edge, T2 counts both edges.
    let mut chip = chip(&[
        (TCR, 0xaf),
        (0x8000_2024, 0x12),
        (0x8000_2025, 0x34),
        (0x8000_2028, 0xff),
        (0x8000_2029, 0xfe),
    ]);
    chip.timer_input(1, true);
    assert_eq!(chip.timer.counter(1), 0);
    chip.timer_input(1, false);
    assert_eq!(chip.timer.counter(1), 0x1234);
    assert_eq!(status(&chip, TSR), timer::TSR_T1_CAPTURE);
    chip.timer_input(2, true);
    chip.timer_input(2, true);
    assert_eq!(chip.timer.counter(2), 0xffff);
    chip.timer_input(2, false);
    assert_eq!(chip.timer.counter(2), 0);
    assert_eq!(
        status(&chip, TSR),
        timer::TSR_T1_CAPTURE | timer::TSR_T2_OVERFLOW
    );
}

// ---- DMA

const START_DMA: u8 = dma::CCR_START | dma::CCR_INTERRUPT_ENABLE | 0x03;

/// Channel 2 in the given mode, `count` operands, memory at 001000 and
/// device at 002000.
fn channel_2(device: u8, operation: u8, sequence: u8, count: u8) -> Peripherals {
    chip(&[
        (DMA2 + 4, device),
        (DMA2 + 5, operation),
        (DMA2 + 6, sequence),
        (DMA2 + 0x0b, count),
        (DMA2 + 0x0e, 0x10),
        (DMA2 + 0x16, 0x20),
        (DMA2 + 7, START_DMA),
    ])
}

#[test]
fn dma_channel_1_counts_words_to_the_end() {
    let mut chip = chip(&[
        (DMA1 + 4, 0xb0),
        (DMA1 + 5, 0x90),
        (DMA1 + 0x0b, 2),
        (DMA1 + 0x0e, 0x10),
        (DMA1 + 7, START_DMA),
    ]);
    assert_eq!(status(&chip, DMA1), dma::CSR_ACTIVE);
    // The start bit reads 0 again.
    assert_eq!(status(&chip, DMA1 + 7), START_DMA & 0x7f);
    assert!(chip.dma[0].cycle_steal());
    let operand = chip.dma[0].operand(0).expect("active");
    assert!(operand.to_memory && operand.word);
    assert_eq!(operand.memory_address, 0x1000);
    assert_eq!(operand.device, Device::Acknowledged);
    assert!(!chip.dma_complete(0, false));
    assert_eq!(chip.pending_interrupt(), None);
    assert!(chip.dma_complete(0, false));
    assert_eq!(chip.dma[0].memory_address(), 0x1004);
    assert_eq!(status(&chip, DMA1), dma::CSR_COMPLETE);
    assert_eq!(chip.dma[0].operand(0), None);
    // The request lasts until the flag is cleared.
    chip.acknowledge(Source::Dma1);
    assert_eq!(chip.pending_interrupt(), Some((3, Source::Dma1)));
    chip.write(DMA1, dma::CSR_COMPLETE);
    assert_eq!(chip.pending_interrupt(), None);
}

#[test]
fn dma_channel_2_steps_both_addresses() {
    // (device control, operation, sequence) -> steps of memory and device.
    let cases = [
        ((0x08, 0x10, 0x05), (2, 2)),
        ((0x08, 0x00, 0x05), (1, 1)),
        ((0x08, 0x10, 0x04), (2, 0)),
        ((0x08, 0x10, 0x01), (0, 2)),
        // A word on a byte port: two device cycles of 2.
        ((0x00, 0x10, 0x05), (2, 4)),
        ((0x00, 0x00, 0x05), (1, 1)),
        // An acknowledged device has no address to step.
        ((0x30, 0x10, 0x05), (2, 0)),
    ];
    for ((device, operation, sequence), (memory, step)) in cases {
        let mut chip = channel_2(device, operation, sequence, 9);
        assert!(chip.dma[1].operand(1).is_some());
        chip.dma_complete(1, false);
        let addresses = (chip.dma[1].memory_address(), chip.dma[1].device_address());
        assert_eq!(addresses, (0x1000 + memory, 0x2000 + step), "{device:X}");
        assert_eq!(chip.dma[1].transfer_count(), 8);
    }
}

#[test]
fn dma_channel_2_names_its_device() {
    let chip = channel_2(0x08, 0x10, 0x04, 1);
    let device = Device::Addressed {
        address: 0x2000,
        counts: false,
        word_port: true,
    };
    assert_eq!(chip.dma[1].operand(1).map(|o| o.device), Some(device));
}

#[test]
fn dma_ends_early() {
    let failed = dma::CSR_COMPLETE | dma::CSR_ERROR;
    let mut done = channel_2(0x30, 0x10, 0x04, 9);
    assert!(!done.dma_complete(1, true));
    let expected = dma::CSR_COMPLETE | dma::CSR_DEVICE_TERMINATION;
    assert_eq!(status(&done, DMA2), expected);

    for (side, code) in [
        (BusSide::Memory, dma::CER_MEMORY_BUS),
        (BusSide::Device, dma::CER_DEVICE_BUS),
    ] {
        let mut chip = channel_2(0x08, 0x10, 0x05, 9);
        chip.dma_bus_error(1, side);
        assert_eq!(
            (status(&chip, DMA2), status(&chip, DMA2 + 1)),
            (failed, code)
        );
        chip.write(DMA2, dma::CSR_ERROR);
        assert_eq!(status(&chip, DMA2 + 1), 0);
    }

    let mut aborted = channel_2(0x08, 0x10, 0x05, 9);
    aborted.write(DMA2 + 7, dma::CCR_ABORT);
    let state = (status(&aborted, DMA2), status(&aborted, DMA2 + 1));
    assert_eq!(state, (failed, dma::CER_SOFTWARE_ABORT));
    assert_eq!(status(&aborted, DMA2 + 7), 0);
}

#[test]
fn dma_start_with_status_left_is_a_timing_error() {
    let mut chip = channel_2(0x08, 0x10, 0x05, 1);
    chip.dma_complete(1, false);
    chip.write(DMA2 + 7, START_DMA);
    assert_eq!(chip.dma[1].operand(1), None);
    assert_eq!(status(&chip, DMA2 + 1), dma::CER_TIMING);
    chip.write(DMA2, dma::CSR_CLEARABLE);
    chip.write(DMA2 + 7, START_DMA);
    assert!(chip.dma[1].active());
}

#[test]
fn dma_unused_bits_read_their_defaults() {
    let mut chip = Peripherals::reset();
    let read = |chip: &Peripherals, base| [4, 5, 6].map(|o| status(chip, base + o));
    assert_eq!(read(&chip, DMA1), [0x00, 0x02, 0x04]);
    assert_eq!(read(&chip, DMA2), [0x00, 0x02, 0x00]);
    for base in [DMA1, DMA2] {
        for offset in [4, 5, 6] {
            chip.write(base + offset, 0xff);
        }
    }
    assert_eq!(read(&chip, DMA1), [0xb8, 0xb2, 0x04]);
    assert_eq!(read(&chip, DMA2), [0xb8, 0xb2, 0x0f]);
}

// ---- Interrupt inputs

#[test]
fn latched_inputs_need_a_new_edge() {
    let mut chip = chip(&[(LIR, 0x30)]);
    chip.interrupts.latched_input(Source::Int1, true);
    chip.interrupts.latched_input(Source::Int1, false);
    // The latch outlives the input.
    assert_eq!(chip.pending_interrupt(), Some((3, Source::Int1)));
    chip.interrupts.latched_input(Source::Int1, true);
    chip.write(LIR, 0xb0);
    chip.interrupts.latched_input(Source::Int1, true);
    assert_eq!(chip.pending_interrupt(), None);
    chip.interrupts.latched_input(Source::Int1, false);
    chip.interrupts.latched_input(Source::Int1, true);
    assert_eq!(chip.pending_interrupt(), Some((3, Source::Int1)));
}

#[test]
fn pins_request_while_held_and_win_their_level() {
    let mut chip = Peripherals::reset();
    assert_eq!(chip.interrupt_request(), None);
    chip.interrupts.latched_input(Source::Int2, true);
    for (level, expected) in [
        (3, (4, Origin::Pin(Pin::In4))),
        (4, (4, Origin::Pin(Pin::In4))),
        (5, (5, Origin::OnChip(Source::Int2))),
    ] {
        chip.write(LIR, level);
        chip.interrupts.set_pin(Pin::In2, true);
        chip.interrupts.set_pin(Pin::In4, true);
        assert_eq!(chip.interrupt_request(), Some(expected));
    }
    chip.interrupts.set_pin(Pin::Nmi, true);
    assert_eq!(chip.interrupt_request(), Some((7, Origin::Pin(Pin::Nmi))));
    for pin in Pin::ALL {
        chip.interrupts.set_pin(pin, false);
    }
    let on_chip = Origin::OnChip(Source::Int2);
    assert_eq!(chip.interrupt_request(), Some((5, on_chip)));
}

// ---- MMU

const ALL: u16 = mmu::ATTRIBUTE_EXECUTE | mmu::ATTRIBUTE_READ | mmu::ATTRIBUTE_WRITE;

/// An MMU with one descriptor, number 3.
fn mmu_with(control: u8, attributes: u16, length: u16, number: u8, base: u16) -> Mmu {
    let mut mmu = Mmu::RESET;
    mmu.write_control(mmu::MCR_ENABLE | control);
    let words = [attributes, length, u16::from(number), base];
    let bytes = words.into_iter().flat_map(u16::to_be_bytes);
    for (offset, value) in (0..).zip(bytes) {
        mmu.write_descriptor(3, offset, value);
    }
    mmu
}

#[test]
fn mmu_off_passes_addresses() {
    let mut mmu = Mmu::RESET;
    let translated = mmu.translate(0x0012_3456, Access::Write, false);
    assert_eq!(translated, Ok(0x0012_3456));
}

#[test]
fn mmu_translates_both_segment_sizes() {
    // Segment 5 of 8: number 5 in bits 6-4.
    let mut few = mmu_with(0, ALL, 0x7ff, 0xd0, 0x0100);
    let read = |mmu: &mut Mmu, address| mmu.translate(address, Access::Read, false);
    assert_eq!(read(&mut few, 0x00a0_0c21), Ok(0x0004_0c21));
    // The sum wraps at 16 MB.
    let mut high = mmu_with(0, ALL, 0x7ff, 0xd0, 0x3fff);
    assert_eq!(read(&mut high, 0x00a0_0400), Ok(0));
    // Segment 5 of 128, length 2 in the top seven bits.
    let mut many = mmu_with(mmu::MCR_SEGMENTS_128, ALL, 0x020, 0x85, 0x0100);
    assert_eq!(read(&mut many, 0x000a_0bff), Ok(0x0004_0bff));
    assert_eq!(read(&mut many, 0x000a_0c00), Err(Fault));
    assert_eq!(many.status(), mmu::MSR_LENGTH);
}

#[test]
fn mmu_reports_missing_and_flushed_descriptors() {
    for (number, address) in [(0xd0, 0), (0x50, 0x00a0_0000)] {
        let mut mmu = mmu_with(0, ALL, 0x7ff, number, 0);
        assert_eq!(mmu.translate(address, Access::Read, true), Err(Fault));
        assert_eq!(mmu.status(), mmu::MSR_NOT_PRESENT);
    }
}

#[test]
fn mmu_stack_segments_count_from_the_top() {
    let mut mmu = mmu_with(0, ALL | mmu::ATTRIBUTE_STACK, 1, 0x80, 0);
    let top_block = 0x7ff << 10;
    let mut write = |address| mmu.translate(address, Access::Write, false);
    assert_eq!(write(top_block), Ok(top_block));
    assert_eq!(write(0x7fe << 10), Ok(0x7fe << 10));
    assert_eq!(write(0x7fd << 10), Err(Fault));
    assert_eq!(mmu.status(), mmu::MSR_LENGTH | mmu::MSR_STACK);
}

#[test]
fn mmu_checks_permissions() {
    let all = [Access::Execute, Access::Read, Access::Write];
    for (attribute, granted) in [
        (mmu::ATTRIBUTE_EXECUTE, Access::Execute),
        (mmu::ATTRIBUTE_READ, Access::Read),
        (mmu::ATTRIBUTE_WRITE, Access::Write),
    ] {
        for access in all {
            let mut mmu = mmu_with(0, attribute, 0, 0x80, 0);
            let allowed = mmu.translate(0, access, false).is_ok();
            assert_eq!(allowed, access == granted, "{access:?}");
        }
    }
    let mut mmu = mmu_with(0, mmu::ATTRIBUTE_SUPERVISOR | ALL, 0, 0x80, 0);
    assert_eq!(mmu.translate(0, Access::Read, true), Ok(0));
    assert_eq!(mmu.translate(0, Access::Read, false), Err(Fault));
    // Access error with S, E, R and W of the segment.
    assert_eq!(mmu.status(), mmu::MSR_ACCESS | 0x0f);
}

#[test]
fn the_acknowledge_finds_who_asked_at_its_level() {
    let mut chip = Peripherals::reset();
    chip.write(0x8000_1001, 0x40);
    chip.interrupts.latched_input(Source::Int1, true);
    chip.interrupts.set_pin(Pin::In2, true);
    assert_eq!(
        chip.interrupt_request(),
        Some((4, Origin::OnChip(Source::Int1)))
    );
    // A lower request is still there for a processor that saw it first.
    assert_eq!(chip.acknowledge_origin(2), Some(Origin::Pin(Pin::In2)));
    assert_eq!(
        chip.acknowledge_origin(4),
        Some(Origin::OnChip(Source::Int1))
    );
    chip.interrupts.set_pin(Pin::In4, true);
    assert_eq!(chip.acknowledge_origin(4), Some(Origin::Pin(Pin::In4)));
    assert_eq!(chip.acknowledge_origin(3), None);
    assert_eq!(chip.acknowledge_origin(0), None);
}

#[test]
fn the_serial_ports_tell_when_they_finish() {
    let mut chip = Peripherals::reset();
    assert_eq!(chip.uart.clocks_to_event(), None);
    assert_eq!(chip.i2c.clocks_to_event(), None);
    chip.uart.set_clear_to_send(true);
    // Enable the transmitter and send a character.
    chip.write(0x8000_2017, 0x04);
    chip.write(0x8000_2019, 0x55);
    let mut sent = 0;
    chip.advance_serial(0, 0, &mut EmptyBus, |_| sent += 1);
    let clocks = chip
        .uart
        .clocks_to_event()
        .expect("a character on the line");
    chip.advance_serial(clocks - 1, 0, &mut EmptyBus, |_| sent += 1);
    assert_eq!(sent, 0);
    assert_eq!(chip.uart.clocks_to_event(), Some(1));
    chip.advance_serial(1, 0, &mut EmptyBus, |_| sent += 1);
    assert_eq!(sent, 1);
    assert_eq!(chip.uart.clocks_to_event(), None);
}
