// SPDX-License-Identifier: MPL-2.0
extern crate alloc;

use alloc::vec::Vec;
use top_state::{Pod, Put};

use crate::{Jerry, SerialInput};

const SYSTEM: u64 = 10;

#[derive(Default)]
struct Wire(Vec<u8>);

impl Put for Wire {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn read(chip: &Jerry, at: u64, addr: u16) -> u16 {
    chip.read(addr, at, SYSTEM).unwrap()
}

fn write(chip: &mut Jerry, at: u64, addr: u16, value: u16) {
    chip.write(addr, value, u16::MAX, at, SYSTEM);
}

#[test]
fn timer_countdown_restart_and_tied_enable_clear() {
    let mut chip = Jerry::default();
    assert_eq!(chip.deadline(), None);
    assert_eq!(read(&chip, 0, 0x36), u16::MAX);
    chip.write(0, 1, 0xff, 0, SYSTEM);
    assert_eq!(chip.deadline(), None);
    write(&mut chip, 0, 0, 1);
    write(&mut chip, 0, 2, 2);
    assert_eq!(chip.deadline(), Some(60));
    assert_eq!([read(&chip, 30, 0x36), read(&chip, 30, 0x38)], [0, 1]);

    let events = chip.sample(60, SYSTEM, None);
    assert!(chip.settle(events.sources, Some((4, 0x00ff))).contains(2));
    assert_eq!(read(&chip, 60, 0x20), 0);
    assert!(!chip.dint());

    let events = chip.sample(120, SYSTEM, None);
    write(&mut chip, 120, 0, 2);
    assert_eq!(chip.deadline(), Some(210));
    assert_eq!([read(&chip, 120, 0x36), read(&chip, 120, 0x38)], [2, 2]);
    assert!(
        chip.settle(events.sources, Some((0x0400, 0xff00)))
            .contains(2)
    );
    assert_eq!(read(&chip, 120, 0x20), 0);

    let events = chip.sample(210, SYSTEM, None);
    assert!(chip.settle(events.sources | 1, None).contains(4));
    assert_eq!(read(&chip, 210, 0x20), 5);
    assert!(chip.dint());
    let _ = chip.settle(0, Some((0x0401, 0xffff)));
    assert_eq!(read(&chip, 210, 0x20), 1);
    assert!(chip.dint());
}

#[test]
fn sclk_restart_word_select_and_tied_tx() {
    let mut chip = Jerry::default();
    let _ = chip.settle(0, Some((0x20, 0xff)));
    write(&mut chip, 0, 0xa14a, 0xfe00);
    write(&mut chip, 0, 0xa14e, 0x0300);
    write(&mut chip, 0, 0xa152, 0);
    write(&mut chip, 0, 0xa156, 0x1d);
    assert_eq!(chip.deadline(), Some(640));
    assert_eq!(chip.sample(639, SYSTEM, None).sources, 0);

    let frame = chip.sample(640, SYSTEM, None);
    assert_eq!(frame.pair, Some([768, -512]));
    assert_eq!(frame.sources, 0x20);
    assert_eq!(chip.serial_output().word_select, Some(true));
    write(&mut chip, 640, 0xa14a, 0x5500);
    assert!(
        chip.settle(frame.sources, Some((0x2000, 0xff00)))
            .contains(1)
    );
    assert!(!chip.dint());

    for at in (650..960).step_by(10) {
        assert_eq!(chip.sample(at, SYSTEM, None).sources, 0);
    }
    assert_eq!(chip.sample(960, SYSTEM, None).sources, 0x20);
    assert_eq!(read(&chip, 960, 0xa152), 0);
    write(&mut chip, 960, 0xa152, 1);
    let restart = 960 + 64 * 2 * SYSTEM;
    assert_eq!(chip.deadline(), Some(restart));
    assert_eq!(chip.sample(restart - 1, SYSTEM, None).sources, 0);
    assert_eq!(chip.sample(restart, SYSTEM, None).pair, Some([768, 0x5500]));
}

#[test]
fn external_i2s_preserves_mid_word_continuation_and_keeps_rx_off_the_dac() {
    let mut chip = Jerry::default();
    write(&mut chip, 0, 0xa156, 0x3c);
    assert_eq!(chip.deadline(), None);
    let pins = |clock, word_select, data| {
        Some(SerialInput {
            clock,
            word_select,
            data,
        })
    };
    let edge = chip.sample(0, SYSTEM, pins(false, true, false));
    assert_eq!(edge.sources, 0x20);
    assert_eq!(edge.pair, Some([0, 0]));
    assert_eq!(chip.sample(1, SYSTEM, pins(true, true, false)).sources, 0);

    let word = 0xb571u16;
    let mut at = 2;
    for bit in (0..16).rev() {
        let data = word & (1 << bit) != 0;
        let select = bit != 0;
        let sample = chip.sample(at, SYSTEM, pins(false, select, data));
        assert_eq!(sample.sources, if bit == 0 { 0x20 } else { 0 });
        let sample = chip.sample(at + 1, SYSTEM, pins(true, select, data));
        assert_eq!(sample.sources, if bit == 15 { 0x20 } else { 0 });
        at += 2;
        if bit == 7 {
            let mut image = Wire::default();
            chip.put(&mut image);
            let mut restored = Jerry::default();
            restored.get(&mut image.0.as_slice()).unwrap();
            assert!(restored.valid_at(at, SYSTEM));
            chip = restored;
        }
    }
    // The strobe is high for the first, left word.
    assert_eq!(read(&chip, at, 0xa14a), word);
    assert_eq!(read(&chip, at, 0xa14e), 0);
    assert_eq!(chip.sample(at, SYSTEM, None).pair, None);
}

#[test]
fn unplugged_uart_tbe_interrupt_is_an_edge_and_rx_stays_idle() {
    let mut chip = Jerry::default();
    assert_eq!(read(&chip, 0, 0x32), 0x2100);
    write(&mut chip, 0, 0x32, 0x4010);
    let _ = chip.settle(0, Some((0x10, 0xff)));
    assert_eq!(chip.sample(0, SYSTEM, None).sources, 0);

    write(&mut chip, 0, 0x34, 1);
    write(&mut chip, 0, 0x30, 0x41);
    assert_eq!(read(&chip, 0, 0x32), 0x6010);
    let bit = 32 * SYSTEM;
    assert_eq!(chip.deadline(), Some(bit));
    let events = chip.sample(bit, SYSTEM, None);
    let _ = chip.settle(events.sources, None);
    assert_eq!(read(&chip, bit, 0x32), 0x6110);
    assert_eq!(read(&chip, bit, 0x20), 0x10);
    assert_eq!(read(&chip, bit, 0x30), 0);
    assert_eq!(chip.deadline(), Some(12 * bit));
    assert_eq!(chip.sample(12 * bit, SYSTEM, None).sources, 0);
    assert_eq!(chip.deadline(), None);
}
