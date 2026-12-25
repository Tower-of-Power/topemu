// SPDX-License-Identifier: MPL-2.0
//! GBA cartridge clock tests over the composed `Cartridge` + `top-s3511a` seam.
//!
//! Protocol tests moved from `crates/top-cart/src/gba/cart/tests.rs` when the
//! clock moved onto `top-s3511a` (#4359). Command bit strings follow the
//! verified wire arrival order `0, 1, 1, 0, C2, C1, C0, RW` (Seiko datasheet,
//! NanoBoyAdvance, mGBA and Mesen2) rather than the old reversed labels.

use alloc::{vec, vec::Vec};

use top_bus::Size;
use top_time::{
    GbaCut, GbaTimebase,
    civil::{CivilTime, ClockAct},
};

use crate::gba::{
    cart::{CartCold, CartWiring, Cartridge, GpioReadback, GpioWiring, RtcSeed, SaveHardware},
    devices::Slot,
    ports::{PakBeat, PakInitiator, PakSequence, PakWindow, RomOp},
    rtc::GbaRtc,
};
use top_state::MemId;

const SECOND: u64 = GbaTimebase::TICKS_PER_SECOND;
const T0: GbaCut = GbaCut::new(0);
const GPIO_DATA: u32 = 0x0800_00c4;
const GPIO_DIRECTION: u32 = 0x0800_00c6;
const GPIO_CONTROL: u32 = 0x0800_00c8;
const SCK: u16 = 1;
const SIO: u16 = 2;
const CS: u16 = 4;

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

fn beat(address: u32) -> PakBeat {
    PakBeat {
        raw_addr: address,
        window: PakWindow::Ws0,
        halfword_addr: (address >> 1) & 0x00ff_ffff,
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

fn rtc_slot(seed: RtcSeed) -> Slot {
    let cart = Cartridge::new(
        vec![0; 0x100].into_boxed_slice(),
        RTC_BOARD,
        CartCold {
            save: None,
            rtc: seed,
        },
        MemId {
            path: *b"GBAC",
            key: 1,
        },
    )
    .unwrap();
    let rtc = GbaRtc::new(seed).unwrap();
    let mut slot = Slot(Some(cart), Some(rtc));
    write(&mut slot, T0, GPIO_CONTROL, 1);
    slot
}

fn write(slot: &mut Slot, at: GbaCut, address: u32, value: u16) -> bool {
    slot.rom_beat(at, beat(address), RomOp::Write(value))
        .signals
        .game_pak_irq
}

fn read_at(slot: &mut Slot, at: GbaCut, address: u32) -> u16 {
    slot.rom_beat(at, beat(address), RomOp::Read).data
}

fn pins(slot: &mut Slot, at: GbaCut, value: u16) -> bool {
    write(slot, at, GPIO_DATA, value)
}

fn select(slot: &mut Slot, at: GbaCut) {
    write(slot, at, GPIO_DIRECTION, 7);
    pins(slot, at, SCK);
    pins(slot, at, SCK | CS);
}

fn clock_out(slot: &mut Slot, at: GbaCut, bit: bool) -> u32 {
    let level = if bit { SIO } else { 0 };
    u32::from(pins(slot, at, CS | level)) + u32::from(pins(slot, at, CS | level | SCK))
}

/// Send the eight command bits in wire arrival order. Returns the IRQ count.
fn command_bits(slot: &mut Slot, at: GbaCut, order: &str) -> u32 {
    order
        .chars()
        .map(|bit| clock_out(slot, at, bit == '1'))
        .sum()
}

fn send_byte(slot: &mut Slot, at: GbaCut, byte: u8) -> u32 {
    (0..8)
        .map(|bit| clock_out(slot, at, byte >> bit & 1 != 0))
        .sum()
}

fn receive_bytes(slot: &mut Slot, at: GbaCut, count: usize) -> Vec<u8> {
    write(slot, at, GPIO_DIRECTION, 5);
    (0..count)
        .map(|_| {
            let mut byte = 0;
            for bit in 0..8 {
                pins(slot, at, CS);
                pins(slot, at, CS | SCK);
                let level = read_at(slot, at, GPIO_DATA);
                byte |= u8::from(level & SIO != 0) << bit;
            }
            byte
        })
        .collect()
}

fn transfer_read(slot: &mut Slot, at: GbaCut, order: &str, count: usize) -> Vec<u8> {
    select(slot, at);
    command_bits(slot, at, order);
    let reply = receive_bytes(slot, at, count);
    pins(slot, at, SCK);
    reply
}

#[test]
fn rtc_date_time_reply_is_a_snapshot() {
    let mut slot = rtc_slot(leap_day());
    select(&mut slot, T0);
    // 0x65: date/time read in Seiko wire order.
    command_bits(&mut slot, T0, "01100101");
    let first = receive_bytes(&mut slot, T0, 1);
    assert_eq!(first, [0x24]);
    let later = GbaCut::new(SECOND);
    // Datasheet sets hour bit 7 (PM) in both 12-hour and 24-hour modes: 13:xx -> 0x93.
    assert_eq!(
        receive_bytes(&mut slot, later, 6),
        [0x02, 0x29, 0x04, 0x93, 0x05, 0x09]
    );
    pins(&mut slot, later, SCK);
    // CS low still reports SIO = 0 on the GBA GPIO wrapper.
    assert_eq!(read_at(&mut slot, later, GPIO_DATA), 0);
    // 0x67: time read in Seiko wire order.
    assert_eq!(
        transfer_read(&mut slot, later, "01100111", 3),
        [0x93, 0x05, 0x10]
    );
}

#[test]
fn rtc_control_hour_mode_and_reset() {
    let mut slot = rtc_slot(leap_day());
    // 0x62: status write (0x2a = 12-hour, alarm, minute, frequency).
    select(&mut slot, T0);
    command_bits(&mut slot, T0, "01100010");
    send_byte(&mut slot, T0, 0x2a);
    pins(&mut slot, T0, SCK);
    // 0x63: status read; 0x67: time read (13:xx in 12-hour mode is 0x81 per datasheet).
    assert_eq!(transfer_read(&mut slot, T0, "01100011", 1), [0x2a]);
    assert_eq!(transfer_read(&mut slot, T0, "01100111", 1), [0x81]);
    // 0x60: reset clears status, INT and calendar per datasheet.
    select(&mut slot, T0);
    command_bits(&mut slot, T0, "01100000");
    pins(&mut slot, T0, SCK);
    assert_eq!(transfer_read(&mut slot, T0, "01100011", 1), [0]);
    assert_eq!(
        transfer_read(&mut slot, T0, "01100101", 7),
        [0x00, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00]
    );
}

#[test]
fn rtc_irq_strobe_needs_a_complete_command() {
    let mut slot = rtc_slot(leap_day());
    select(&mut slot, T0);
    let mut irqs = command_bits(&mut slot, T0, "0110110");
    pins(&mut slot, T0, SCK);
    select(&mut slot, T0);
    // 0x6C: datasheet factory TEST start, GBA force-IRQ strobe (single-source; U-2660).
    irqs += command_bits(&mut slot, T0, "01101100");
    pins(&mut slot, T0, SCK);
    assert_eq!(irqs, 1);
    assert_eq!(read_at(&mut slot, T0, GPIO_DATA), 0);
}

#[test]
fn rtc_rolls_over_with_emulated_time_only() {
    let seed = RtcSeed {
        hour: 23,
        minute: 59,
        second: 59,
        ..leap_day()
    };
    let mut slot = rtc_slot(seed);
    let next = GbaCut::new(SECOND);
    assert_eq!(
        transfer_read(&mut slot, next, "01100101", 7),
        [0x24, 0x03, 0x01, 0x05, 0x00, 0x00, 0x00]
    );
    slot.reset(next);
    assert_eq!(slot.rtc_at(next).unwrap().day, 1);
    assert_eq!(slot.rtc_at(GbaCut::new(SECOND - 1)).unwrap().day, 1);
    // Without advancing past SECOND, a fresh slot is still on day 29.
    let unadvanced = rtc_slot(seed);
    assert_eq!(unadvanced.rtc_at(GbaCut::new(SECOND - 1)).unwrap().day, 29);
}

#[test]
fn rtc_fresh_cartridge_has_power_clear_and_reset_follows_datasheet() {
    let mut slot = rtc_slot(RtcSeed::default());
    assert_eq!(slot.next_deadline(), None);
    // Fresh GBA cartridge is battery-backed: POWER clear, 24-hour mode, weekday 6.
    assert_eq!(transfer_read(&mut slot, T0, "01100011", 1), [0x40]);
    assert_eq!(
        transfer_read(&mut slot, T0, "01100101", 7),
        [0x00, 0x01, 0x01, 0x06, 0x00, 0x00, 0x00]
    );
    // Reset afterwards behaves per the datasheet (status 0, weekday 0).
    select(&mut slot, T0);
    command_bits(&mut slot, T0, "01100000");
    pins(&mut slot, T0, SCK);
    assert_eq!(transfer_read(&mut slot, T0, "01100011", 1), [0x00]);
    assert_eq!(
        transfer_read(&mut slot, T0, "01100101", 7),
        [0x00, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00]
    );
}

#[test]
fn rtc_int_modes_schedule_deadline_and_raise_falling_edge_irq() {
    let mut slot = rtc_slot(leap_day());
    assert_eq!(slot.next_deadline(), None);

    // 0x68: write INT register = 0x8000 (1 Hz).
    select(&mut slot, T0);
    command_bits(&mut slot, T0, "01101000");
    send_byte(&mut slot, T0, 0x00);
    send_byte(&mut slot, T0, 0x80);
    pins(&mut slot, T0, SCK);
    assert_eq!(slot.next_deadline(), None);

    // 0x62: enable frequency mode (0x42 = 24-hour + frequency).
    select(&mut slot, T0);
    command_bits(&mut slot, T0, "01100010");
    let enable_irqs = send_byte(&mut slot, T0, 0x42);
    assert_eq!(enable_irqs, 1);
    assert!(!pins(&mut slot, T0, SCK));
    // INT went low immediately when 1 Hz turned on, so the next edge is rising at +0.5 s.
    let rise = slot.next_deadline().unwrap();
    assert_eq!(rise, GbaCut::new(SECOND / 2));
    assert!(!slot.advance(rise).game_pak_irq);
    // Next edge is falling at +1.0 s, raising Game Pak IRQ.
    let fall = slot.next_deadline().unwrap();
    assert_eq!(fall, GbaCut::new(SECOND));
    assert!(slot.advance(fall).game_pak_irq);

    // Disabling INT clears the scheduled deadline.
    select(&mut slot, fall);
    command_bits(&mut slot, fall, "01100010");
    send_byte(&mut slot, fall, 0x40);
    pins(&mut slot, fall, SCK);
    assert_eq!(slot.next_deadline(), None);
}

#[test]
fn the_player_changes_the_calendar_of_a_running_machine() {
    let mut slot = rtc_slot(leap_day());
    // Seven master cycles into the sixth second. The first date is younger
    // than the machine.
    let late = GbaCut::new(5 * SECOND + 7 * 375);
    for seconds in [946_684_800, 1_709_211_909, 4_139_078_401] {
        let date = CivilTime::new(seconds).unwrap();
        assert!(slot.change_clock(late, ClockAct::Set(date)));
        let set = RtcSeed {
            control: leap_day().control,
            ..RtcSeed::from_civil(date)
        };
        assert_eq!(slot.rtc_at(late), Some(set));
        let last = slot
            .rtc_at(GbaCut::new(late.edge() + SECOND - 375))
            .unwrap();
        assert_eq!(last.second, set.second);
        assert_eq!(
            slot.rtc_at(GbaCut::new(late.edge() + SECOND)),
            Some(set.advanced_by(1))
        );
        // More than a century, and a power-off longer than any calendar.
        for away in [90_061, 4_000_000_000] {
            let before = slot.rtc_at(late).unwrap();
            assert!(slot.change_clock(late, ClockAct::Advance(away)));
            assert_eq!(slot.rtc_at(late), Some(before.advanced_by(away)));
        }
        slot.change_clock(late, ClockAct::Advance(u64::MAX));
        assert!(slot.rtc_at(late).unwrap().is_valid());
    }
}
