// SPDX-License-Identifier: MPL-2.0
//! Single-source board fixtures from the MK and KI studies, §4.4 and §5.
use super::*;
use alloc::vec;
use core::num::NonZeroU64;
use top_state::{MachineIdentity, Slot, Synced, file, load, save};

const ID: MemId = MemId {
    path: *b"DCS0",
    key: 1,
};
fn board(v: Variant) -> DcsBoard {
    let mut image = vec![0xff; 16384];
    image[0] = 0x42;
    image[8192] = 0x13;
    image[16382] = 0x7e;
    DcsBoard::new(v, ID, image.into())
}

#[test]
fn mirrored_triples() {
    let mut b = board(Variant::Dcs2K);
    for a in 0..2048 {
        b.write_pm(0x800 + a, u32::from(a) << 8 | 0xad);
        for page in 0..4 {
            assert_eq!(b.read_dm(page * 2048 + a), a);
        }
        b.write_dm(0x1000 + a, !a);
    }
    for a in 0x800..0x2000 {
        assert_eq!(b.read_pm(a), u32::from(!(a & 2047)) << 8 | 0xad);
    }
}
#[test]
fn wolf_private_pairs_and_linear_triples() {
    let mut b = board(Variant::Dcs8K);
    for a in 0..2048 {
        b.write_dm(a, !a);
    }
    for a in 2048..8192 {
        b.write_pm(a, (u32::from(a) << 8) | 0x5a);
    }
    for a in 2048..8192 {
        assert_eq!(b.read_dm(a), a);
        b.write_dm(a, a + 1);
    }
    for a in 0..2048 {
        assert_eq!(b.read_dm(a), !a);
        assert_eq!(b.read_pm(a), 0xff_ffff);
    }
    for a in 2048..8192 {
        assert_eq!(b.read_pm(a), (u32::from(a + 1) << 8) | 0x5a);
    }
}
#[test]
fn bank_decode_and_reset() {
    for v in [Variant::Dcs2K, Variant::Dcs8K] {
        let mut b = board(v);
        assert_eq!(b.boot_rom_read(0), 0x42);
        b.write_dm(0x33ff, 1);
        assert_eq!(b.bank(), u16::from(v == Variant::Dcs2K));
        b.write_dm(0x3000, 0xf801);
        assert_eq!(b.boot_rom_read(0), 0x13);
        assert_eq!(b.read_dm(0x2fff), 0xff7e);
        b.post_command(7);
        b.write_dm(0x3400, 12);
        b.push_dac_sample(-1);
        b.reset_line(true);
        b.reset_line(false);
        assert_eq!(b.bank(), 0);
        assert_eq!(b.status(), INPUT_EMPTY | OUTPUT_EMPTY);
        assert_eq!(b.pop_sample(), None);
    }
}
#[test]
fn handshake_and_narrow_decode() {
    let mut b = board(Variant::Dcs8K);
    b.post_command(0x1234);
    b.post_command(0x2345);
    assert_eq!(b.peek_dm(0x3403), 0x2345);
    assert_eq!(b.read_dm(0x3404), 0xffff);
    assert!(b.irq2());
    assert_eq!(b.read_dm(0x3400), 0x2345);
    assert!(!b.irq2());
    b.write_dm(0x3403, 0xbeef);
    assert_eq!(b.status(), INPUT_EMPTY);
    assert_eq!(b.take_reply(), Some(0xbeef));
    b.post_command(0x5555);
    assert_eq!(b.read_pm(0x3003), 0x55_5500);
    assert!(!b.irq2());
    b.write_pm(0x3000, 0x12_3456);
    assert_eq!(b.take_reply(), Some(0x1234));
}
#[test]
fn snapshot_after_fifo_wrap() {
    let mut m = Synced::new(
        board(Variant::Dcs2K),
        NonZeroU64::MIN,
        &MachineIdentity {
            fingerprint: [0; 16],
            behaviour_epoch: 1,
            tables: 0,
            continuations: &[],
            host_event_capacity: 0,
        },
    )
    .unwrap();
    for x in -2..1024 {
        m.sys.push_dac_sample(x);
    }
    m.sys.write_pm(0x1fff, 0x12_3456);
    m.sys.post_command(0x5555);
    for bit in (9..16).rev() {
        m.sys.clock_dac_bit(0x8123 & (1 << bit) != 0, false);
    }
    let mut slot = Slot::new(&m, State::power_on());
    save(&mut m, &mut slot).unwrap();
    m.sys.reset_line(true);
    m.sys.reset_line(false);
    m.sys.write_dm(0x7ff, 0);
    m.sys.push_dac_sample(-7);
    load(&mut m, &mut slot).unwrap();
    assert_eq!(m.sys.read_dm(0x37ff), 0x5555);
    assert_eq!(m.sys.read_pm(0xfff), 0x12_3456);
    assert!(m.sys.overrun());
    for x in 0..1024 {
        assert_eq!(m.sys.pop_sample(), Some(x));
    }
    assert_eq!(m.sys.pop_sample(), None);
    for bit in (0..9).rev() {
        m.sys.clock_dac_bit(0x8123 & (1 << bit) != 0, bit == 0);
    }
    assert_eq!(m.sys.pop_sample(), Some(-32477));
}
#[test]
fn schema() {
    file::assert_locked_layout(DcsBoard::CHUNK, DcsBoard::VERSION, file::layout::<State>());
}

#[test]
fn stereo_ack_remap_and_independent_reset() {
    let mut sound = board(Variant::Dcs2Rom);
    sound.post_command(42);
    assert_eq!(sound.read_dm(0x400), 42);
    assert_eq!(sound.read_dm(0x403), 0xc8);
    sound.write_dm(0x401, 21);
    sound.write_dm(0x400, 0);
    assert!(!sound.irq2());
    assert_eq!(sound.peek_reply(), Some(21));
    assert_eq!(sound.take_reply(), Some(21));
    sound.write_dm(0x480, 0x821);
    sound.write_dm(0x482, 0xffff);
    assert_eq!(sound.bank(), 0x1fff);
    assert_eq!(sound.boot_rom_read(0), 0xff);
    sound.write_dm(0x482, 1);
    assert_eq!(sound.read_dm(0x3000), 0xff13);
    assert_eq!(sound.boot_rom_read(0), 0x13);
    sound.write_pm(0x3fff, 0x12_3456);
    sound.write_dm(0x1800, 7);
    sound.write_dm(0x2800, 8);
    sound.write_dm(0x480, 0x1800);
    sound.write_dm(0x1800, 9);
    assert_eq!(sound.read_dm(0x800), 0xffff);
    assert_eq!(sound.read_dm(0x2800), 8);
    sound.write_dm(0x480, 0x800);
    assert_eq!(sound.read_dm(0x1800), 7);
    assert_eq!(sound.read_pm(0x3fff), 0x12_3456);
    sound.reset_line(true);
    assert_eq!(sound.boot_rom_read(0), 0x42);
    assert_eq!(sound.read_pm(0x3fff), 0xff_ffff);
}
