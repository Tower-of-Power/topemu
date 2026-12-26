// SPDX-License-Identifier: MPL-2.0
//! Scripted pin events. All DL-1425 wiring expectations are single-source.

extern crate std;

use super::*;
use top_state::{Pod, Put, file};

#[derive(Default)]
struct Bytes(std::vec::Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

fn restore(chip: QSound) -> QSound {
    let mut bytes = Bytes::default();
    chip.put_file(&mut bytes);
    let mut loaded = QSound::new();
    loaded.get_file(&mut bytes.0.as_slice()).unwrap();
    QSound::validate(&loaded, &()).unwrap();
    assert_eq!(chip, loaded);
    loaded
}

#[test]
fn ready_waits_for_address_and_sync_and_staging_is_independent() {
    let mut chip = QSound::new();
    assert_eq!(chip.status(), 0x80);
    chip.write(Port::High, 0xab);
    chip.write(Port::Low, 0xcd);
    chip.write(Port::Address, 0x74);
    chip.write(Port::High, 0x11);
    let mut chip = restore(chip);
    chip.synchronize();
    assert!(chip.interrupt());
    assert_eq!(chip.status(), 0);
    assert_eq!(chip.parallel_read(), 0x74);
    assert!(!chip.interrupt());
    assert_eq!(chip.status(), 0);
    let mut chip = restore(chip);
    chip.synchronize();
    assert_eq!(chip.status(), 0x80);
    chip.write(Port::Address, 0x19);
    assert_eq!(chip.parallel_read(), 0xabcd);
    assert!(chip.interrupt());
    assert_eq!(chip.parallel_read(), 0x19);
    assert_eq!(chip.parallel_read(), 0x11cd);
    assert_eq!(chip.parallel_read(), 0x11cd);
}

#[test]
fn busy_overwrite_and_reset_cancel_pending_edges() {
    let mut chip = QSound::new();
    chip.write(Port::Address, 7);
    chip.write(Port::Address, 8);
    assert_eq!(chip.parallel_read(), 8);
    chip.write(Port::Address, 9);
    chip.synchronize();
    assert_eq!(chip.status(), 0);
    chip.parallel_write(true, 123);
    chip.serial_rising(false, None, true);
    chip.serial_rising(false, Some(true), true);
    chip.reset();
    assert_eq!(chip, QSound::new());
}

#[test]
fn bank_changes_one_read_late_and_psel_changes_immediately() {
    let mut chip = QSound::new();
    chip.parallel_write(false, 0xfffe);
    assert_eq!(
        chip.sample_read(0x8123, |address| {
            assert_eq!(address, 0xfffe);
            0x81
        }),
        0x8100
    );
    let mut chip = restore(chip);
    chip.parallel_write(true, 0x7654);
    assert_eq!(
        chip.sample_read(0x7fff, |address| {
            assert_eq!(address, 0x8123_7654);
            0x7f
        }),
        0x7f00
    );
    assert_eq!(chip.sample_address(), 0xffff_7654);
    chip.parallel_write(false, 0xffff);
    assert_eq!(chip.sample_address(), 0x7fff_ffff);
}

#[test]
fn stereo_uses_first_bit_select_and_skips_empty_frames_across_restore() {
    let mut chip = QSound::new();
    assert_eq!(chip.serial_rising(false, None, false), None);
    for edge in 0..48 {
        let data = match edge / 16 {
            0 => Some(0x8001_u16),
            1 => None,
            _ => Some(0x1234),
        };
        let bit = data.map(|w| w & (0x8000 >> (edge % 16)) != 0);
        let select = if edge % 16 == 0 {
            edge == 32
        } else {
            edge < 32
        };
        let pair = chip.serial_rising((edge + 1) % 16 >= 8, bit, select);
        assert_eq!(pair, (edge == 47).then_some([-32767, 0x1234]));
        chip = restore(chip);
    }
    assert_eq!(chip.samples(), [-32767, 0x1234]);
}

#[test]
fn qsnd_layout_and_invalid_frames() {
    file::assert_locked_layout(QSound::CHUNK, QSound::VERSION, file::layout::<QSound>());
    let mut bad = QSound::new();
    bad.bits = 16;
    assert_eq!(QSound::validate(&bad, &()), Err(StateError::InvalidScalar));
    bad.bits = 1;
    bad.shift = 2;
    assert!(QSound::validate(&bad, &()).is_err());
}
