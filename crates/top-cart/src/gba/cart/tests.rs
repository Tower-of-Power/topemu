// SPDX-License-Identifier: MPL-2.0
//! The test vectors of the cartridge headers, driven through the bus seam.

use alloc::{vec, vec::Vec};

use top_bus::Size;
use top_state::{MemId, Stateful};
use top_time::GbaTimebase;

use super::*;
use crate::gba::ports::{DmaFraming, PakSequence, PakWindow, RumbleTransition, SensorSample, U12};

const BACKUP: MemId = MemId {
    path: [7, 0, 0, 0],
    key: 1,
};
const SECOND: u64 = GbaTimebase::TICKS_PER_SECOND;
const CYCLE: u64 = GbaTimebase::MASTER_CYCLE;
const T0: GbaCut = GbaCut::new(0);

const PLAIN: CartWiring = CartWiring {
    save: SaveHardware::None,
    mirroring: false,
    gpio: None,
    video_pak: false,
    tilt: false,
    ereader: None,
};
const RTC_BOARD: CartWiring = CartWiring {
    save: SaveHardware::None,
    mirroring: false,
    gpio: Some(GpioWiring {
        rtc: true,
        solar: false,
        gyro: false,
        rumble: false,
        readback: GpioReadback::Device,
    }),
    video_pak: false,
    tilt: false,
    ereader: None,
};

fn board(save: SaveHardware) -> CartWiring {
    CartWiring { save, ..PLAIN }
}

fn mount(rom: Vec<u8>, wiring: CartWiring) -> Cartridge {
    mount_with(rom, wiring, None, RtcSeed::default())
}

fn mount_with(rom: Vec<u8>, wiring: CartWiring, save: Option<&[u8]>, rtc: RtcSeed) -> Cartridge {
    Cartridge::new(
        rom.into_boxed_slice(),
        wiring,
        CartCold { save, rtc },
        BACKUP,
    )
    .unwrap()
}

fn beat(address: u32) -> PakBeat {
    PakBeat {
        raw_addr: address,
        window: match address >> 25 {
            4 => PakWindow::Ws0,
            5 => PakWindow::Ws1,
            _ => PakWindow::Ws2,
        },
        halfword_addr: (address & WINDOW_MASK) >> 1,
        sequence: PakSequence::NonSequential,
        initiator: PakInitiator::Arm,
        logical_addr: address,
        logical_size: Size::Word,
        logical_write: None,
        beat_index: 0,
        beat_count: 1,
        dma: None,
    }
}

fn read_at(cart: &mut Cartridge, at: GbaCut, address: u32) -> u16 {
    cart.rom_beat(at, beat(address), RomOp::Read).data
}

fn read(cart: &mut Cartridge, address: u32) -> u16 {
    read_at(cart, T0, address)
}

fn write(cart: &mut Cartridge, address: u32, value: u16) -> CartSignals {
    cart.rom_beat(T0, beat(address), RomOp::Write(value))
        .signals
}

fn load(cart: &mut Cartridge, address: u32) -> u8 {
    cart.backup_byte(T0, address, ByteOp::Read).data
}

fn store(cart: &mut Cartridge, address: u32, value: u8) {
    cart.backup_byte(T0, address, ByteOp::Write(value));
}

fn put(rom: &mut [u8], at: usize, value: u16) {
    rom[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

// ROM window.

#[test]
fn every_wait_state_window_reads_the_same_image() {
    let mut rom = vec![0; 0x100];
    rom[0x40..0x44].copy_from_slice(&[0x34, 0x12, 0x78, 0x56]);
    let mut cart = mount(rom, PLAIN);
    for base in [0x0800_0000, 0x0a00_0000, 0x0c00_0000] {
        assert_eq!(read(&mut cart, base + 0x40), 0x1234);
        assert_eq!(read(&mut cart, base + 0x42), 0x5678);
    }
}

#[test]
fn mirroring_is_a_board_choice() {
    let mut rom = vec![0; 0x10_0000];
    put(&mut rom, 4, 0xbeef);
    let mut open = mount(rom.clone(), PLAIN);
    assert_eq!(read(&mut open, 0x0810_0004), 0x0002);
    assert_eq!(read(&mut open, 0x0810_0006), 0x0003);
    let mirrored = CartWiring {
        mirroring: true,
        ..PLAIN
    };
    assert_eq!(read(&mut mount(rom, mirrored), 0x0810_0004), 0xbeef);
}

#[test]
fn odd_length_image_drives_only_the_lanes_it_holds() {
    let mut cart = mount(vec![0x11, 0x22, 0x33], PLAIN);
    assert_eq!(read(&mut cart, 0x0800_0000), 0x2211);
    assert_eq!(read(&mut cart, 0x0800_0002), 0x0033);
    assert_eq!(read(&mut cart, 0x09ff_fffe), 0xffff);
}

#[test]
fn halfwords_follow_the_latch_across_a_128k_boundary() {
    let mut rom = vec![0; 0x2_0002];
    put(&mut rom, 0x1_fffe, 0x1234);
    put(&mut rom, 0x2_0000, 0xabcd);
    let mut cart = mount(rom, PLAIN);
    assert_eq!(read(&mut cart, 0x0801_fffe), 0x1234);
    assert_eq!(read(&mut cart, 0x0802_0000), 0xabcd);
}

#[test]
fn construction_rejects_what_the_board_cannot_hold() {
    let build = |rom: Vec<u8>, wiring, save: Option<&[u8]>, rtc| {
        Cartridge::new(
            rom.into_boxed_slice(),
            wiring,
            CartCold { save, rtc },
            BACKUP,
        )
        .err()
    };
    let rtc = RtcSeed::default();
    assert_eq!(build(vec![], PLAIN, None, rtc), Some(CartError::EmptyRom));
    assert_eq!(
        build(vec![0; 4], PLAIN, Some(&[0]), rtc),
        Some(CartError::SaveNotWritable)
    );
    assert_eq!(
        build(
            vec![0; 4],
            board(SaveHardware::EepromUnresolved),
            Some(&[0; 0x200]),
            rtc
        ),
        Some(CartError::SaveNotWritable)
    );
    assert_eq!(
        build(
            vec![0; 4],
            board(SaveHardware::Eeprom512B),
            Some(&[0; 0x2000]),
            rtc
        ),
        Some(CartError::SaveLength {
            expected: 0x200,
            found: 0x2000
        })
    );
    assert_eq!(
        build(
            vec![0; 4],
            board(SaveHardware::Flash64K(FlashId::ATMEL_512K)),
            None,
            rtc
        ),
        Some(CartError::UnsupportedFlashChip(FlashId::ATMEL_512K))
    );
    let bad = RtcSeed {
        day: 30,
        month: 2,
        ..rtc
    };
    assert_eq!(
        build(vec![0; 4], RTC_BOARD, None, bad),
        Some(CartError::InvalidRtcSeed)
    );
}

// SRAM.

#[test]
fn sram_is_byte_wide_and_mirrored() {
    let mut cart = mount(vec![0; 4], board(SaveHardware::Sram32K));
    store(&mut cart, 0x0e00_8002, 0x33);
    assert_eq!(load(&mut cart, 0x0e00_0001), 0xff);
    assert_eq!(load(&mut cart, 0x0e00_0002), 0x33);
    assert_eq!(load(&mut cart, 0x0e00_0003), 0xff);
    assert_eq!(load(&mut cart, 0x0f00_0002), 0x33);
    assert_eq!(cart.backup_bytes().len(), 0x8000);
}

#[test]
fn a_board_without_backup_reads_ff() {
    let mut cart = mount(vec![0; 4], PLAIN);
    store(&mut cart, 0x0e00_0000, 0);
    assert_eq!(load(&mut cart, 0x0e00_0000), 0xff);
    assert!(cart.backup_bytes().is_empty());
}

// Flash.

fn unlock(cart: &mut Cartridge) {
    store(cart, 0x0e00_5555, 0xaa);
    store(cart, 0x0e00_2aaa, 0x55);
}

fn command(cart: &mut Cartridge, opcode: u8) {
    unlock(cart);
    store(cart, 0x0e00_5555, opcode);
}

fn select_bank(cart: &mut Cartridge, bank: u8) {
    command(cart, 0xb0);
    store(cart, 0x0e00_0000, bank);
}

fn program(cart: &mut Cartridge, address: u32, value: u8) {
    command(cart, 0xa0);
    store(cart, address, value);
}

#[test]
fn flash_identifies_itself() {
    for (save, len, id) in [
        (
            SaveHardware::Flash64K(FlashId::SST_512K),
            0x1_0000,
            [0xbf, 0xd4],
        ),
        (
            SaveHardware::Flash128K(FlashId::MACRONIX_1M),
            0x2_0000,
            [0xc2, 0x09],
        ),
    ] {
        let mut image = vec![0xff; len];
        image[0] = 0x55;
        image[1] = 0x66;
        image[4] = 0x77;
        let mut cart = mount_with(vec![0; 4], board(save), Some(&image), RtcSeed::default());
        command(&mut cart, 0x90);
        assert_eq!(load(&mut cart, 0x0e00_0000), id[0]);
        assert_eq!(load(&mut cart, 0x0e00_0001), id[1]);
        assert_eq!(load(&mut cart, 0x0e00_0004), 0x77);
        command(&mut cart, 0xf0);
        assert_eq!(load(&mut cart, 0x0e00_0000), 0x55);
        assert_eq!(load(&mut cart, 0x0e00_0001), 0x66);
    }
}

#[test]
fn flash_banks_and_replacement_programming() {
    let mut image = vec![0xff; 0x2_0000];
    image[0x1234] = 0xf0;
    let save = SaveHardware::Flash128K(FlashId::MACRONIX_1M);
    let mut cart = mount_with(vec![0; 4], board(save), Some(&image), RtcSeed::default());
    select_bank(&mut cart, 1);
    program(&mut cart, 0x0e00_1234, 0x5a);
    assert_eq!(load(&mut cart, 0x0e00_1234), 0x5a);
    assert_eq!(cart.backup_bytes()[0x1_1234], 0x5a);
    select_bank(&mut cart, 0);
    assert_eq!(load(&mut cart, 0x0e00_1234), 0xf0);
    program(&mut cart, 0x0e00_1234, 0x0f);
    assert_eq!(load(&mut cart, 0x0e00_1234), 0x0f);
}

#[test]
fn flash_sector_and_chip_erase() {
    let offsets = [0x1_0fff, 0x1_1000, 0x1_1fff, 0x1_2000, 0x1000];
    let mut image = vec![0xff; 0x2_0000];
    for offset in offsets {
        image[offset] = 0;
    }
    let save = SaveHardware::Flash128K(FlashId::MACRONIX_1M);
    let mut cart = mount_with(vec![0; 4], board(save), Some(&image), RtcSeed::default());
    let values = |cart: &Cartridge| offsets.map(|offset| cart.backup_bytes()[offset]);
    select_bank(&mut cart, 1);
    command(&mut cart, 0x80);
    unlock(&mut cart);
    store(&mut cart, 0x0e00_1000, 0x30);
    assert_eq!(values(&cart), [0, 0xff, 0xff, 0, 0]);
    command(&mut cart, 0x80);
    command(&mut cart, 0x10);
    assert_eq!(values(&cart), [0xff; 5]);
}

#[test]
fn flash_parser_ignores_broken_sequences() {
    let save = SaveHardware::Flash64K(FlashId::SST_512K);
    let mut image = vec![0; 0x1_0000];
    image[0x100] = 0xff;
    let mut cart = mount_with(vec![0; 4], board(save), Some(&image), RtcSeed::default());
    store(&mut cart, 0x0e00_1000, 0x30);
    command(&mut cart, 0x10);
    assert_eq!(load(&mut cart, 0x0e00_1000), 0);
    store(&mut cart, 0x0e00_5555, 0xaa);
    store(&mut cart, 0x0e00_2aaa, 0x00);
    store(&mut cart, 0x0e00_2aaa, 0x55);
    store(&mut cart, 0x0e00_5555, 0xa0);
    store(&mut cart, 0x0e00_0100, 0x69);
    assert_eq!(load(&mut cart, 0x0e00_0100), 0x69);
    // No second bank on a 64 KiB part: the next write is ordinary traffic.
    select_bank(&mut cart, 1);
    assert_eq!(load(&mut cart, 0x0e00_0100), 0x69);
}

// EEPROM.

const EEPROM_PORT: u32 = 0x0dff_ff00;

fn send(cart: &mut Cartridge, at: GbaCut, bits: &str) {
    for bit in bits.chars().filter(|bit| !bit.is_whitespace()) {
        let value = u16::from(bit == '1');
        cart.rom_beat(at, beat(EEPROM_PORT), RomOp::Write(value));
    }
}

fn receive(cart: &mut Cartridge, at: GbaCut, count: usize) -> Vec<u16> {
    (0..count).map(|_| read_at(cart, at, EEPROM_PORT)).collect()
}

fn bits(bytes: &[u8]) -> Vec<u16> {
    bytes
        .iter()
        .flat_map(|byte| (0..8).rev().map(move |bit| u16::from(byte >> bit & 1)))
        .collect()
}

#[test]
fn eeprom_aperture_depends_on_the_image_size() {
    const SMALL: usize = 16 << 20;
    let save = board(SaveHardware::Eeprom512B);
    let mut small = mount(vec![0; SMALL], save);
    // Idle EEPROM reads as one. The zero-filled ROM would read zero.
    assert_eq!(read(&mut small, 0x0d00_0000), 1);
    let mut large = mount(vec![0; SMALL + 2], save);
    assert_eq!(read(&mut large, 0x0d00_0000), 0x0000);
    for address in [0x0dff_ff00, 0x09ff_ff00, 0x0bff_ff00] {
        assert_eq!(read(&mut large, address), 1);
    }
}

#[test]
fn eeprom_write_busy_window_and_read_reply() {
    let payload = [0x80, 0x01, 0xa5, 0x5a, 0x12, 0x34, 0x00, 0xff];
    let mut cart = mount(vec![0; 4], board(SaveHardware::Eeprom512B));
    send(&mut cart, T0, "10 101011");
    for bit in bits(&payload) {
        send(&mut cart, T0, if bit == 1 { "1" } else { "0" });
    }
    send(&mut cart, T0, "0");
    assert_eq!(cart.backup_bytes()[0x158..0x160], payload);
    let ready = GbaCut::new(101_400 * CYCLE);
    assert_eq!(cart.next_deadline(), Some(ready));
    let early = GbaCut::new(101_399 * CYCLE);
    assert_eq!(receive(&mut cart, early, 1), [0]);
    // A command sent while busy is ignored.
    send(&mut cart, early, "11 101011 0");
    assert_eq!(receive(&mut cart, ready, 1), [1]);
    assert_eq!(cart.next_deadline(), None);
    send(&mut cart, ready, "01");
    send(&mut cart, ready, "11 101011 0");
    assert_eq!(receive(&mut cart, ready, 4), [0; 4]);
    assert_eq!(receive(&mut cart, ready, 64), bits(&payload));
    assert_eq!(receive(&mut cart, ready, 1), [1]);
}

#[test]
fn state_restores_a_busy_write_window() {
    let mut cart = mount(vec![0; 4], board(SaveHardware::Eeprom512B));
    send(&mut cart, T0, "10 101011");
    send(&mut cart, T0, &"0".repeat(65));
    let ready = GbaCut::new(101_400 * CYCLE);
    let mut saved = CartScalars::empty_slot();
    cart.save_scalars(&mut saved);
    assert_eq!(saved.deadline(), Some(ready));
    assert_eq!(receive(&mut cart, ready, 1), [1]);
    assert_eq!(cart.next_deadline(), None);
    cart.load_scalars(&saved);
    assert_eq!(cart.next_deadline(), Some(ready));
    assert_eq!(receive(&mut cart, GbaCut::new(101_399 * CYCLE), 1), [0]);
}

#[test]
fn large_eeprom_uses_the_low_ten_address_bits() {
    let mut image = vec![0xff; 0x2000];
    image[0x808] = 0x96;
    let save = board(SaveHardware::Eeprom8K);
    let mut cart = mount_with(vec![0; 4], save, Some(&image), RtcSeed::default());
    for address in ["00000100000001", "11110100000001"] {
        send(&mut cart, T0, "11");
        send(&mut cart, T0, address);
        send(&mut cart, T0, "0");
        let reply = receive(&mut cart, T0, 68);
        assert_eq!(reply[4..12], [1, 0, 0, 1, 0, 1, 1, 0]);
    }
}

#[test]
fn unresolved_eeprom_is_not_writable_and_reports_the_frame() {
    let mut cart = mount(vec![0; 4], board(SaveHardware::EepromUnresolved));
    let mut command = beat(EEPROM_PORT);
    command.initiator = PakInitiator::Dma(DmaChannel::Dma3);
    command.dma = Some(DmaFraming {
        burst_count: 73,
        first_unit: true,
        last_unit: false,
    });
    cart.rom_beat(T0, command, RomOp::Write(1));
    send(&mut cart, T0, "0 000000");
    assert_eq!(receive(&mut cart, T0, 8), [1; 8]);
    assert_eq!(cart.eeprom_hint(), Some(SaveHardware::Eeprom512B));
    assert!(cart.backup_bytes().is_empty());
}

#[test]
fn peeking_consumes_no_serial_bit() {
    let mut cart = mount(vec![0; 4], board(SaveHardware::Eeprom512B));
    send(&mut cart, T0, "11 000000 0");
    let port = (EEPROM_PORT & WINDOW_MASK) >> 1;
    for _ in 0..8 {
        assert_eq!(cart.peek_rom(T0, port), 0);
    }
    assert_eq!(receive(&mut cart, T0, 4), [0; 4]);
    assert_eq!(cart.peek_rom(T0, port), 1);
    assert_eq!(receive(&mut cart, T0, 1), [1]);
}

// GPIO.

const GPIO_DATA: u32 = 0x0800_00c4;
const GPIO_DIRECTION: u32 = 0x0800_00c6;
const GPIO_CONTROL: u32 = 0x0800_00c8;

#[test]
fn gpio_overlay_reads_rom_until_enabled() {
    let mut rom = vec![0; 0x100];
    put(&mut rom, 0xc6, 0x4321);
    let mut cart = mount(rom.clone(), RTC_BOARD);
    assert_eq!(read(&mut cart, GPIO_DIRECTION), 0x4321);
    write(&mut cart, GPIO_DIRECTION, 0x5);
    write(&mut cart, GPIO_CONTROL, 1);
    assert_eq!(read(&mut cart, GPIO_DIRECTION), 0xa);
    cart.reset();
    assert_eq!(read(&mut cart, GPIO_DIRECTION), 0x4321);

    let mut absent = mount(rom, PLAIN);
    write(&mut absent, GPIO_CONTROL, 1);
    assert_eq!(read(&mut absent, GPIO_DIRECTION), 0x4321);
}

#[test]
fn merged_readback_keeps_the_motor_output() {
    let merged = CartWiring {
        gpio: Some(GpioWiring {
            rtc: false,
            solar: false,
            gyro: false,
            rumble: false,
            readback: GpioReadback::Merged,
        }),
        ..PLAIN
    };
    let mut cart = mount(vec![0; 0x100], merged);
    write(&mut cart, GPIO_DIRECTION, 0xb);
    write(&mut cart, GPIO_CONTROL, 1);
    write(&mut cart, GPIO_DATA, 0x8);
    let value = read(&mut cart, GPIO_DATA);
    assert_eq!(value & 8, 8);
    write(&mut cart, GPIO_DATA, value & !3 | 1);
    assert_eq!(read(&mut cart, GPIO_DATA), 0x9);
    assert_eq!(read(&mut cart, GPIO_DIRECTION), 0xb);
}

#[test]
fn a_word_write_latches_data_before_direction() {
    let merged = CartWiring {
        gpio: Some(GpioWiring {
            rtc: false,
            solar: false,
            gyro: false,
            rumble: false,
            readback: GpioReadback::Merged,
        }),
        ..PLAIN
    };
    let mut cart = mount(vec![0; 0x100], merged);
    write(&mut cart, GPIO_CONTROL, 1);
    write(&mut cart, GPIO_DATA, 0x0007);
    write(&mut cart, GPIO_DIRECTION, 0x0005);
    assert_eq!(read(&mut cart, GPIO_DATA), 0);
    write(&mut cart, GPIO_DATA, 0x0005);
    assert_eq!(read(&mut cart, GPIO_DATA), 0x5);
}

// RTC.

const SCK: u16 = 1;
const SIO: u16 = 2;
const CS: u16 = 4;

/// 2024-02-29, a Thursday, at 13:05:09 in 24-hour mode.
fn leap_day() -> RtcSeed {
    RtcSeed {
        year: 24,
        month: 2,
        day: 29,
        weekday: 4,
        hour: 13,
        minute: 5,
        second: 9,
        control: 0x40,
        subsecond: 0,
    }
}

fn rtc_cart(seed: RtcSeed) -> Cartridge {
    let mut cart = mount_with(vec![0; 0x100], RTC_BOARD, None, seed);
    write(&mut cart, GPIO_CONTROL, 1);
    cart
}

fn pins(cart: &mut Cartridge, at: GbaCut, value: u16) -> bool {
    cart.rom_beat(at, beat(GPIO_DATA), RomOp::Write(value))
        .signals
        .game_pak_irq
}

fn select(cart: &mut Cartridge, at: GbaCut) {
    write(cart, GPIO_DIRECTION, 7);
    pins(cart, at, SCK);
    pins(cart, at, SCK | CS);
}

fn clock_out(cart: &mut Cartridge, at: GbaCut, bit: bool) -> u32 {
    let level = if bit { SIO } else { 0 };
    pins(cart, at, CS | level);
    u32::from(pins(cart, at, CS | level | SCK))
}

/// Send the eight command bits in the order written. Returns the IRQ count.
fn command_bits(cart: &mut Cartridge, at: GbaCut, order: &str) -> u32 {
    order
        .chars()
        .map(|bit| clock_out(cart, at, bit == '1'))
        .sum()
}

fn send_byte(cart: &mut Cartridge, at: GbaCut, byte: u8) {
    for bit in 0..8 {
        clock_out(cart, at, byte >> bit & 1 != 0);
    }
}

fn receive_bytes(cart: &mut Cartridge, at: GbaCut, count: usize) -> Vec<u8> {
    cart.rom_beat(at, beat(GPIO_DIRECTION), RomOp::Write(5));
    (0..count)
        .map(|_| {
            let mut byte = 0;
            for bit in 0..8 {
                pins(cart, at, CS);
                pins(cart, at, CS | SCK);
                let level = read_at(cart, at, GPIO_DATA);
                byte |= u8::from(level & SIO != 0) << bit;
            }
            byte
        })
        .collect()
}

fn transfer_read(cart: &mut Cartridge, at: GbaCut, order: &str, count: usize) -> Vec<u8> {
    select(cart, at);
    command_bits(cart, at, order);
    let reply = receive_bytes(cart, at, count);
    pins(cart, at, SCK);
    reply
}

#[test]
fn rtc_date_time_reply_is_a_snapshot() {
    let mut cart = rtc_cart(leap_day());
    select(&mut cart, T0);
    command_bits(&mut cart, T0, "01100101");
    let first = receive_bytes(&mut cart, T0, 1);
    assert_eq!(first, [0x24]);
    let later = GbaCut::new(SECOND);
    assert_eq!(
        receive_bytes(&mut cart, later, 6),
        [0x02, 0x29, 0x04, 0x13, 0x05, 0x09]
    );
    pins(&mut cart, later, SCK);
    assert_eq!(read_at(&mut cart, later, GPIO_DATA), 0);
    assert_eq!(
        transfer_read(&mut cart, later, "01101101", 3),
        [0x13, 0x05, 0x10]
    );
    // The same command sent in reverse bit order.
    assert_eq!(
        transfer_read(&mut cart, later, "10110110", 3),
        [0x13, 0x05, 0x10]
    );
}

#[test]
fn rtc_control_hour_mode_and_reset() {
    let mut cart = rtc_cart(leap_day());
    select(&mut cart, T0);
    command_bits(&mut cart, T0, "01101000");
    send_byte(&mut cart, T0, 0x2a);
    pins(&mut cart, T0, SCK);
    assert_eq!(transfer_read(&mut cart, T0, "01101001", 1), [0x2a]);
    assert_eq!(transfer_read(&mut cart, T0, "01101101", 1), [0x65]);
    select(&mut cart, T0);
    command_bits(&mut cart, T0, "01100000");
    pins(&mut cart, T0, SCK);
    assert_eq!(transfer_read(&mut cart, T0, "01101001", 1), [0]);
}

#[test]
fn rtc_irq_strobe_needs_a_complete_command() {
    let mut cart = rtc_cart(leap_day());
    select(&mut cart, T0);
    let mut irqs = command_bits(&mut cart, T0, "0110011");
    pins(&mut cart, T0, SCK);
    select(&mut cart, T0);
    irqs += command_bits(&mut cart, T0, "01100110");
    pins(&mut cart, T0, SCK);
    assert_eq!(irqs, 1);
    assert_eq!(read(&mut cart, GPIO_DATA), 0);
}

#[test]
fn rtc_rolls_over_with_emulated_time_only() {
    let seed = RtcSeed {
        hour: 23,
        minute: 59,
        second: 59,
        ..leap_day()
    };
    let mut cart = rtc_cart(seed);
    let next = GbaCut::new(SECOND);
    assert_eq!(
        transfer_read(&mut cart, next, "01100101", 7),
        [0x24, 0x03, 0x01, 0x05, 0x00, 0x00, 0x00]
    );
    cart.reset();
    assert_eq!(cart.rtc_at(next).unwrap().day, 1);
    assert_eq!(cart.rtc_at(GbaCut::new(SECOND - 1)).unwrap().day, 29);
}

#[test]
fn rtc_calendar_arithmetic() {
    // 2000-01-01 was a Saturday, 2024-02-29 a Thursday.
    let thursday = RtcSeed::from_unix(1_709_211_909);
    assert_eq!(
        thursday,
        RtcSeed {
            hour: 13,
            minute: 5,
            second: 9,
            ..leap_day()
        }
    );
    let next = thursday.advanced_by(365 * 86_400);
    assert_eq!(
        (next.year, next.month, next.day, next.weekday),
        (25, 2, 28, 5)
    );
    let mut last = RtcSeed {
        year: 99,
        month: 12,
        day: 31,
        weekday: 4,
        hour: 23,
        minute: 59,
        second: 59,
        ..RtcSeed::default()
    };
    last = last.advanced_by(1);
    assert_eq!(
        (last.year, last.month, last.day, last.weekday),
        (0, 1, 1, 5)
    );
}

#[test]
fn saved_calendar_bytes_decode_in_both_hour_modes() {
    let seed = leap_day();
    assert_eq!(
        RtcSeed::from_calendar_bytes(seed.calendar_bytes(), 0x40),
        Some(seed)
    );
    let twelve = RtcSeed { control: 0, ..seed };
    assert_eq!(twelve.calendar_bytes()[4], 0x65);
    for hour in [0x65, 0x81] {
        let mut bytes = twelve.calendar_bytes();
        bytes[4] = hour;
        assert_eq!(RtcSeed::from_calendar_bytes(bytes, 0), Some(twelve));
    }
    let mut bytes = seed.calendar_bytes();
    bytes[2] = 0x30;
    assert_eq!(RtcSeed::from_calendar_bytes(bytes, 0x40), None);
}

// State.

#[test]
fn state_restores_a_transaction_in_flight() {
    let image = vec![0x96; 0x200];
    let save = board(SaveHardware::Eeprom512B);
    let mut cart = mount_with(vec![0; 4], save, Some(&image), RtcSeed::default());
    send(&mut cart, T0, "11 000000 0");
    receive(&mut cart, T0, 7);
    let mut saved = CartScalars {
        gpio: Gpio::COLD,
        flash: Flash::COLD,
        eeprom: Eeprom::COLD,
        rtc: Rtc::COLD,
    };
    cart.save_scalars(&mut saved);
    let rest = receive(&mut cart, T0, 61);
    assert_eq!(Cartridge::validate(&saved, &save), Ok(()));
    cart.load_scalars(&saved);
    assert_eq!(receive(&mut cart, T0, 61), rest);
    let mut blocks = Vec::new();
    cart.blocks(|block| blocks.push(block.id()));
    assert_eq!(blocks, [BACKUP]);
}

// Video Pak mapper.

const VIDEO_PAK: CartWiring = CartWiring {
    video_pak: true,
    ..PLAIN
};

/// First byte of the physical page behind each probe.
fn paged_image() -> Vec<u8> {
    let mut rom = vec![0; 0x2000];
    for (at, byte) in [(0, 0xa0), (0x200, 0xa1), (0x1000, 0xa8), (0x1200, 0xa9)] {
        rom[at] = byte;
    }
    rom
}

fn first_byte(cart: &mut Cartridge, address: u32) -> u8 {
    read(cart, address).to_le_bytes()[0]
}

/// The two beats of a word write, as the board splits it.
fn write_word(cart: &mut Cartridge, address: u32, value: u32) {
    for index in 0..2_u8 {
        let at = address + u32::from(index) * 2;
        let half = (value >> (16 * index)).to_le_bytes();
        cart.rom_beat(
            T0,
            PakBeat {
                logical_addr: address,
                logical_size: Size::Long,
                logical_write: Some(value),
                beat_index: index,
                beat_count: 2,
                ..beat(at)
            },
            RomOp::Write(u16::from_le_bytes([half[0], half[1]])),
        );
    }
}

fn write_half(cart: &mut Cartridge, address: u32, value: u16) {
    cart.rom_beat(
        T0,
        PakBeat {
            logical_size: Size::Word,
            logical_write: Some(u32::from(value)),
            ..beat(address)
        },
        RomOp::Write(value),
    );
}

fn remap(cart: &mut Cartridge, source: u32, destination: u32, pages: u32) {
    write_word(cart, 0x0880_0104, source);
    write_word(cart, 0x0880_0108, destination);
    write_word(cart, 0x0880_010c, pages);
    write_word(cart, 0x0880_0100, 0x11);
}

#[test]
fn video_pak_resets_to_the_startup_aperture_in_every_window() {
    let mut cart = mount(paged_image(), VIDEO_PAK);
    for base in [0x0800_0000, 0x0a00_0000, 0x0c00_0000] {
        assert_eq!(first_byte(&mut cart, base), 0xa0);
        assert_eq!(first_byte(&mut cart, base + 0x1000), 0xa1);
        assert_eq!(first_byte(&mut cart, base + 0x1e00), 0xa8);
    }
    // Past the window the backing is zero, then undriven at 16 MiB.
    assert_eq!(read(&mut cart, 0x0800_2000), 0);
    assert_eq!(read(&mut cart, 0x08ff_fffe), 0);
    assert_eq!(read(&mut cart, 0x0900_0004), 0x0002);
}

#[test]
fn video_pak_switches_banks_only_on_command_and_restores_at_reset() {
    let mut rom = vec![0; 0x0234_5600];
    for (at, value) in [
        (0x0c00, 0x1111),
        (0x0234_5000, 0x2222),
        (0x0234_5200, 0x3333),
        (0x0234_5400, 0x4444),
        (0x4000, 0x5555),
    ] {
        put(&mut rom, at, value);
    }
    let mut cart = mount(rom, VIDEO_PAK);
    // Page 13 starts on physical C00h.
    assert_eq!(read(&mut cart, 0x0800_1a00), 0x1111);
    write_word(&mut cart, 0x0880_0104, 0x0234_5000);
    write_word(&mut cart, 0x0880_0108, 0x1a00);
    write_word(&mut cart, 0x0880_010c, 3);
    assert_eq!(read(&mut cart, 0x0800_1a00), 0x1111);
    write_word(&mut cart, 0x0880_0100, 0x11);
    assert_eq!(read(&mut cart, 0x0800_1a00), 0x2222);
    assert_eq!(read(&mut cart, 0x0800_1c00), 0x3333);
    assert_eq!(read(&mut cart, 0x0800_1e00), 0x4444);
    // Page 12 keeps physical A00h.
    assert_eq!(read(&mut cart, 0x0800_1800), 0);

    write_word(&mut cart, 0x0880_0104, 0x4000);
    write_word(&mut cart, 0x0880_0100, 0x01);
    assert_eq!(read(&mut cart, 0x0800_1a00), 0x5555);

    cart.reset();
    assert_eq!(read(&mut cart, 0x0800_1a00), 0x1111);
}

#[test]
fn video_pak_decodes_aliases_and_keeps_pages_on_bad_commands() {
    let mut rom = paged_image();
    rom.resize(0x4000, 0);
    put(&mut rom, 0x2000, 0x6666);
    let mut cart = mount(rom, VIDEO_PAK);
    write_word(&mut cart, 0x0880_0144, 0x2000);
    write_word(&mut cart, 0x0a80_0148, 0x1a00);
    write_word(&mut cart, 0x0c80_014c, 1);
    write_half(&mut cart, 0x0880_0140, 1);
    assert_eq!(read(&mut cart, 0x0800_1a00), 0x6666);

    // Zero keeps the one-page length. Out-of-range requests change nothing.
    write_word(&mut cart, 0x0880_010c, 0);
    write_word(&mut cart, 0x0880_0104, 0x1000);
    for (destination, pages) in [(0x1f00, 1), (0x1e00, 2), (0x2000, 1), (0, 16)] {
        remap(&mut cart, 0x1000, destination, pages);
        assert_eq!(read(&mut cart, 0x0800_1a00), 0x6666);
        assert_eq!(first_byte(&mut cart, 0x0800_1e00), 0xa8);
        assert_eq!(first_byte(&mut cart, 0x0800_0000), 0xa0);
    }
    // A source range past the image is refused whole.
    remap(&mut cart, 0x3e00, 0x1a00, 2);
    assert_eq!(read(&mut cart, 0x0800_1a00), 0x6666);
}

#[test]
fn video_pak_ignores_bytes_and_halfwords_outside_the_first_window() {
    let mut cart = mount(paged_image(), VIDEO_PAK);
    write_word(&mut cart, 0x0880_0104, 0x1200);
    write_word(&mut cart, 0x0880_0108, 0);
    write_word(&mut cart, 0x0880_010c, 1);
    write_half(&mut cart, 0x0a80_0100, 0x11);
    cart.rom_beat(
        T0,
        PakBeat {
            logical_size: Size::Byte,
            logical_write: Some(0x11),
            ..beat(0x0880_0100)
        },
        RomOp::Write(0x1111),
    );
    assert_eq!(first_byte(&mut cart, 0x0800_0000), 0xa0);
    write_half(&mut cart, 0x0880_0102, 0x11);
    assert_eq!(first_byte(&mut cart, 0x0800_0000), 0xa9);
}

#[test]
fn ordinary_boards_keep_the_linear_window() {
    let mut rom = vec![0; 0x2000];
    put(&mut rom, 0x1000, 0x1234);
    let mut cart = mount(rom, PLAIN);
    remap(&mut cart, 0, 0x1000, 1);
    assert_eq!(read(&mut cart, 0x0800_1000), 0x1234);
    assert_eq!(cart.video_pak_state(), None);
}

#[test]
fn only_the_mapper_accepts_images_past_32_mib() {
    let mount = |len: usize, wiring| {
        Cartridge::new(
            vec![0; len].into_boxed_slice(),
            wiring,
            CartCold {
                save: None,
                rtc: RtcSeed::default(),
            },
            BACKUP,
        )
        .err()
    };
    let past = ROM_MAX + 2;
    assert_eq!(mount(past, PLAIN), Some(CartError::RomTooLarge(past)));
    assert_eq!(mount(past, VIDEO_PAK), None);
    let over = video_pak::IMAGE_MAX + 2;
    assert_eq!(mount(over, VIDEO_PAK), Some(CartError::RomTooLarge(over)));
}

// Sensors and motor (vectors of the `sensors` header).

const DATA: u32 = 0x0800_00c4;
const DIRECTION: u32 = 0x0800_00c6;
const CONTROL: u32 = 0x0800_00c8;

fn gpio_board(solar: bool, gyro: bool, rumble: bool) -> Cartridge {
    let readback = if gyro || rumble {
        GpioReadback::Merged
    } else {
        GpioReadback::Device
    };
    let gpio = Some(GpioWiring {
        rtc: false,
        solar,
        gyro,
        rumble,
        readback,
    });
    let mut cart = mount(vec![0; 0x100], CartWiring { gpio, ..PLAIN });
    write(&mut cart, CONTROL, 1);
    cart
}

fn feed(cart: &mut Cartridge, solar: u8, gyro_z: u16, tilt_x: u16, tilt_y: u16) {
    let sample = SensorSample {
        solar,
        gyro_z: U12::new(gyro_z).unwrap(),
        tilt_x: U12::new(tilt_x).unwrap(),
        tilt_y: U12::new(tilt_y).unwrap(),
    };
    cart.apply_input(T0, &CartInput::Sensors(sample));
}

#[test]
fn solar_comparator_rises_above_the_threshold_and_reset_clears_it() {
    let mut cart = gpio_board(true, false, false);
    feed(&mut cart, 0xfd, 0, 0, 0);
    write(&mut cart, DIRECTION, 7);
    write(&mut cart, DATA, 2);
    write(&mut cart, DATA, 0);
    for pulse in 1..=3 {
        write(&mut cart, DATA, 1);
        write(&mut cart, DATA, 0);
        assert_eq!(read(&mut cart, DATA) & 8 != 0, pulse >= 3, "pulse {pulse}");
    }
    write(&mut cart, DATA, 2);
    write(&mut cart, DATA, 0);
    assert_eq!(read(&mut cart, DATA) & 8, 0);

    // Darkness never compares high, through the counter wrap.
    feed(&mut cart, 0, 0, 0, 0);
    for _ in 0..257 {
        write(&mut cart, DATA, 1);
        write(&mut cart, DATA, 0);
        assert_eq!(read(&mut cart, DATA) & 8, 0);
    }
}

#[test]
fn gyro_shifts_the_latched_sample_out_high_bit_first() {
    let mut cart = gpio_board(false, true, true);
    feed(&mut cart, 0, 0xa53, 0, 0);
    write(&mut cart, DIRECTION, 0xb);
    write(&mut cart, DATA, 3);
    write(&mut cart, DATA, 2);
    let mut stream = 0u32;
    for falls in 0..16 {
        if falls > 0 {
            write(&mut cart, DATA, 2);
            write(&mut cart, DATA, 0);
        }
        stream = stream << 1 | u32::from(read(&mut cart, DATA) >> 2 & 1);
        if falls == 7 {
            feed(&mut cart, 0, 0xfff, 0, 0);
        }
    }
    assert_eq!(stream, 0x0a53);
    for _ in 0..4 {
        write(&mut cart, DATA, 2);
        write(&mut cart, DATA, 0);
        assert_eq!(read(&mut cart, DATA) & 4, 0);
    }
}

#[test]
fn motor_transitions_follow_the_driven_pin_only() {
    let mut cart = gpio_board(false, false, true);
    let at = |cycles: u64| GbaCut::new(cycles * CYCLE);
    let mut drive = |cycles, address, value| {
        cart.rom_beat(at(cycles), beat(address), RomOp::Write(value))
            .signals
            .rumble
    };
    assert_eq!(drive(1, DIRECTION, 8), None);
    let on = |cycles, active| {
        Some(RumbleTransition {
            at: at(cycles),
            active,
        })
    };
    assert_eq!(drive(2, DATA, 0x8), on(2, true));
    assert_eq!(drive(3, DATA, 0xb), None);
    assert_eq!(drive(4, DATA, 0x9), None);
    assert_eq!(drive(5, DATA, 0x1), on(5, false));
    assert_eq!(drive(7, DATA, 0x8), on(7, true));
    // An input pin is pulled down.
    assert_eq!(drive(9, DIRECTION, 0), on(9, false));
    assert_eq!(
        cart.sensor_state().unwrap().motor_on_edges(at(20)),
        (3 + 2) * CYCLE
    );
}

#[test]
fn tilt_latches_both_axes_on_a_valid_pair() {
    let mut cart = mount(
        vec![0; 0x100],
        CartWiring {
            tilt: true,
            ..PLAIN
        },
    );
    let commit = |cart: &mut Cartridge| {
        store(cart, 0x0e00_8000, 0x55);
        store(cart, 0x0e00_8100, 0xaa);
    };
    let results = |cart: &mut Cartridge| {
        [0x8200, 0x8300, 0x8400, 0x8500].map(|offset| load(cart, 0x0e00_0000 + offset))
    };
    feed(&mut cart, 0, 0, 0x392, 0x3a0);
    commit(&mut cart);
    assert_eq!(results(&mut cart), [0x92, 0x83, 0xa0, 0x03]);
    feed(&mut cart, 0, 0, 0x477, 0x2c3);
    store(&mut cart, 0x0e00_8100, 0xaa);
    assert_eq!(results(&mut cart), [0x92, 0x83, 0xa0, 0x03]);
    commit(&mut cart);
    assert_eq!(results(&mut cart), [0x77, 0x84, 0xc3, 0x02]);
}

#[test]
fn boards_without_devices_ignore_samples_and_the_motor_pin() {
    let mut cart = mount(vec![0; 0x100], RTC_BOARD);
    assert_eq!(cart.sensor_state(), None);
    feed(&mut cart, 0xff, 0xfff, 0xfff, 0xfff);
    write(&mut cart, DIRECTION, 0xf);
    assert_eq!(write(&mut cart, DATA, 8).rumble, None);
}

/// Plain reads past the image are the address pattern of a bus read, also
/// where an odd image ends inside a halfword.
#[test]
fn plain_reads_past_the_image_are_bus_reads() {
    for len in [0x1ff, 0x200] {
        let mut cart = mount(vec![0x5a; len], PLAIN);
        for address in (0x0800_01f0..0x0800_0210)
            .chain(0x0801_e000..0x0801_e010)
            .step_by(2)
        {
            let mut at = beat(address);
            at.logical_size = Size::Word;
            let read = cart.rom_beat(T0, at, RomOp::Read).data;
            assert_eq!(
                cart.plain_read(at.halfword_addr),
                Some(read),
                "{address:#x}"
            );
        }
    }
}

/// A run is the plain reads of its halfwords, and is refused where one of
/// them is.
#[test]
fn plain_runs_are_plain_reads() {
    let rom: Vec<u8> = (0..0x200_u32)
        .map(|at| (at * 7 / 2).to_le_bytes()[0])
        .collect();
    let mirrored = CartWiring {
        mirroring: true,
        ..PLAIN
    };
    for wiring in [PLAIN, RTC_BOARD, mirrored, board(SaveHardware::Eeprom512B)] {
        let cart = mount(rom.clone(), wiring);
        for base in [0, 0x1f0, 0x200, 0x00ff_fff0, 0x0100_0000, 0x01ff_fff0] {
            for (first, count) in (0..0x100).flat_map(|at| (1..=8).map(move |n| (at, n))) {
                let offset = base + 2 * first;
                if offset >= 0x0200_0000 {
                    continue;
                }
                let reads: Option<Vec<u8>> = (0..count)
                    .map(|nth| cart.plain_read((offset >> 1) + nth))
                    .collect::<Option<Vec<u16>>>()
                    .map(|halves| halves.iter().flat_map(|half| half.to_le_bytes()).collect());
                let run = cart.plain_run(offset, 2 * count);
                let wraps = wiring.mirroring && (offset & 0x1ff) + 2 * count > 0x200;
                let past = !wiring.mirroring && offset + 2 * count > 0x200;
                if wraps || past || offset + 2 * count > 0x0200_0000 {
                    assert_eq!(run, None, "{offset:#x} {count}");
                } else {
                    assert_eq!(run, reads.as_deref(), "{offset:#x} {count}");
                }
            }
        }
    }
    // Boards and states where something besides the ROM chip may answer.
    let reader = CartWiring {
        save: EReader::Japan.save(),
        ereader: Some(EReader::Japan),
        ..PLAIN
    };
    let mut busy = mount(rom.clone(), board(SaveHardware::Eeprom512B));
    assert!(busy.plain_run(0, 4).is_some());
    send(&mut busy, T0, "10 101011");
    send(&mut busy, T0, &"0".repeat(65));
    assert!(busy.next_deadline().is_some());
    let shared = [
        mount(rom.clone(), reader),
        mount(rom.clone(), VIDEO_PAK),
        busy,
    ];
    for (nth, cart) in shared.iter().enumerate() {
        assert_eq!(cart.plain_read(0), None, "{nth}");
        assert_eq!(cart.plain_run(0, 4), None, "{nth}");
    }
    let mut cart = mount(rom, PLAIN);
    assert!(cart.plain_run(0, 4).is_some());
    cart.install_overlay(
        [RawPatch {
            kind: top_cheats::gba::Target::Rom,
            address: 0x0800_0100,
            width: top_cheats::gba::Width::Byte,
            value: 1,
        }]
        .into_iter(),
    );
    assert_eq!(cart.plain_run(0, 4), None);
}
