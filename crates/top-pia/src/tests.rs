// SPDX-License-Identifier: MPL-2.0
//! The header's test vectors and the ADR-0039 §3 PIA tie rows.

extern crate std;

use super::*;
use top_state::Pod;
use top_state::file::FillProfile;

const SIDES: [Side; 2] = [Side::A, Side::B];

const fn config(float: Option<Float>) -> Config {
    Config {
        path: [1, 0, 0, 0],
        power: PowerOn {
            seed: 0,
            profile: FillProfile::Zeros,
        },
        float,
    }
}

fn pia() -> Pia {
    Pia::new(config(None))
}

fn floating(mask: u8, min: u32, max: u32, unit: u32) -> Config {
    config(Some(Float {
        mask,
        min,
        max,
        unit,
    }))
}

/// RS of the data/DDR register of a side; the control register is one above.
fn data(side: Side) -> u8 {
    (side as u8) << 1
}

fn control(side: Side) -> u8 {
    data(side) + 1
}

fn both(value: u8) -> Samples {
    Samples {
        pa: value,
        pb: value,
    }
}

fn set_cr(p: &mut Pia, side: Side, value: u8) {
    p.write(control(side), 0, value);
}

fn cr(p: &Pia, side: Side) -> u8 {
    p.peek(control(side), 0, both(0xff))
}

fn access(p: &mut Pia, side: Side) -> u8 {
    p.read(data(side), 0, both(0xff))
}

#[test]
fn ddr_and_data() {
    let mut p = pia();
    for side in SIDES {
        p.write(data(side), 0, 0xf0);
        set_cr(&mut p, side, 0x04);
        p.write(data(side), 0, 0xa5);
    }
    assert_eq!(p.read(0, 0, both(0x5c)), 0x0c);
    assert_eq!(p.read(2, 0, both(0x5c)), 0xac);
    for side in SIDES {
        set_cr(&mut p, side, 0);
        assert_eq!(access(&mut p, side), 0xf0);
        p.write(data(side), 0, 0xff);
        set_cr(&mut p, side, 0x04);
        assert_eq!(access(&mut p, side), 0xa5);
    }
    p.reset(0);
    for side in SIDES {
        assert_eq!(cr(&p, side), 0);
        assert_eq!(access(&mut p, side), 0);
        assert_eq!(p.c2(side), C2Drive::Release);
        assert!(!p.irq(side));
        p.write(data(side), 0, 0xff);
        set_cr(&mut p, side, 0x04);
        assert_eq!(access(&mut p, side), 0);
    }
}

#[test]
fn c2_input_modes() {
    for side in SIDES {
        for (write, rising, expected, irq) in [
            (0x04, false, 0x44, false),
            (0x0c, false, 0x4c, true),
            (0x14, true, 0x54, false),
            (0x1c, true, 0x5c, true),
        ] {
            let mut p = pia();
            // Start at the active level, then clear any flag from getting there.
            p.set_controls(side, true, rising);
            set_cr(&mut p, side, 0x04);
            access(&mut p, side);
            set_cr(&mut p, side, write);
            p.set_controls(side, true, !rising);
            assert_eq!(cr(&p, side), write);
            p.set_controls(side, true, rising);
            assert_eq!(cr(&p, side), expected);
            assert_eq!(p.irq(side), irq);
            p.set_controls(side, true, rising);
            assert_eq!(cr(&p, side), expected);
            access(&mut p, side);
            assert_eq!(cr(&p, side), write);
            assert!(!p.irq(side));
        }
    }
}

#[test]
fn c1_masking_and_acknowledgement() {
    for (side, other) in [(Side::A, Side::B), (Side::B, Side::A)] {
        let mut p = pia();
        set_cr(&mut p, other, 0x04);
        // C2 starts low for its later rising edge.
        set_cr(&mut p, side, 0x14);
        p.set_controls(side, true, false);
        set_cr(&mut p, side, 0x1c);
        p.set_controls(side, false, false);
        assert_eq!(cr(&p, side), 0x9c);
        assert!(!p.irq(side));
        p.set_controls(side, false, true);
        assert_eq!(cr(&p, side), 0xdc);
        assert!(p.irq(side));
        set_cr(&mut p, side, 0xd1);
        assert_eq!(cr(&p, side), 0xd1);
        access(&mut p, side);
        access(&mut p, other);
        assert_eq!(cr(&p, side), 0xd1);
        set_cr(&mut p, side, 0x05);
        assert_eq!(cr(&p, side), 0xc5);
        assert!(p.irq(side));
        p.write(data(side), 0, 0);
        let _ = p.peek(data(side), 0, both(0xff));
        assert_eq!(cr(&p, side), 0xc5);
        access(&mut p, side);
        assert_eq!(cr(&p, side), 0x05);
        assert!(!p.irq(side));
        p.set_controls(side, false, true);
        assert_eq!(cr(&p, side), 0x05);
        set_cr(&mut p, side, 0x07);
        p.set_controls(side, true, true);
        assert_eq!(cr(&p, side), 0x87);
        assert!(p.irq(side));
    }
}

#[test]
fn selecting_an_output_mode_clears_only_the_c2_flag() {
    for side in SIDES {
        let mut p = pia();
        set_cr(&mut p, side, 0x1c);
        p.set_controls(side, false, false);
        p.set_controls(side, false, true);
        assert_eq!(cr(&p, side), 0xdc);
        set_cr(&mut p, side, 0x35);
        assert_eq!(cr(&p, side), 0xb5);
    }
}

#[test]
fn strobe_modes_hold_c2_high() {
    for side in SIDES {
        for write in [0x24, 0x2c] {
            let mut p = pia();
            set_cr(&mut p, side, write);
            assert_eq!(p.c2(side), C2Drive::High);
            access(&mut p, side);
            assert_eq!(p.c2(side), C2Drive::High);
            p.write(data(side), 0, 0);
            assert_eq!(p.c2(side), C2Drive::High);
            p.set_controls(side, false, true);
            assert_eq!(p.c2(side), C2Drive::High);
            assert_eq!(cr(&p, side), write | 0x80);
            assert!(!p.irq(side));
            set_cr(&mut p, side, write & !0x04);
            access(&mut p, side);
            p.write(data(side), 0, 0);
            assert_eq!(p.c2(side), C2Drive::High);
        }
    }
}

#[test]
fn c2_manual_drive() {
    for side in SIDES {
        for (write, drive) in [(0x34, C2Drive::Low), (0x3c, C2Drive::High)] {
            let mut p = pia();
            set_cr(&mut p, side, write);
            access(&mut p, side);
            p.set_controls(side, false, false);
            p.set_controls(side, true, true);
            assert_eq!(p.c2(side), drive);
            assert_eq!(cr(&p, side) & 0x40, 0);
            assert!(!p.irq(side));
        }
    }
}

/// Write the control values in order and return the chip.
fn modes(side: Side, writes: &[u8]) -> Pia {
    let mut p = pia();
    for &value in writes {
        set_cr(&mut p, side, value);
    }
    p
}

#[test]
fn cb2_mode_change_irq() {
    for (write, expected, irq) in [
        (0x04, 0x44, false),
        (0x0c, 0x4c, true),
        (0x14, 0x54, false),
        (0x1c, 0x5c, true),
    ] {
        let mut p = modes(Side::B, &[0x34]);
        assert_eq!((p.c2(Side::B), cr(&p, Side::B)), (C2Drive::Low, 0x34));
        set_cr(&mut p, Side::B, 0x3c);
        assert_eq!((p.c2(Side::B), cr(&p, Side::B)), (C2Drive::High, 0x3c));
        set_cr(&mut p, Side::B, write);
        assert_eq!(cr(&p, Side::B), expected);
        assert_eq!(p.irq(Side::B), irq);
        access(&mut p, Side::B);
        set_cr(&mut p, Side::B, write);
        assert_eq!(cr(&p, Side::B), write);
    }
    for writes in [
        &[0x3c, 0x0c][..],
        &[0x34, 0x0c],
        &[0x34, 0x3c, 0x24, 0x0c],
        &[0x34, 0x3c, 0x2c, 0x0c],
        &[0x34, 0x3c, 0x34, 0x0c],
    ] {
        let p = modes(Side::B, writes);
        assert_eq!(cr(&p, Side::B), 0x0c, "{writes:x?}");
        assert!(!p.irq(Side::B));
    }
    let p = modes(Side::B, &[0x34, 0x3c, 0x3c, 0x0c]);
    assert_eq!(cr(&p, Side::B), 0x4c);

    let mut p = modes(Side::B, &[0x34, 0x3c, 0x08]);
    assert_eq!(cr(&p, Side::B), 0x48);
    assert!(p.irq(Side::B));
    access(&mut p, Side::B);
    assert!(p.irq(Side::B));
    set_cr(&mut p, Side::B, 0x0c);
    access(&mut p, Side::B);
    assert!(!p.irq(Side::B));

    let mut p = modes(Side::B, &[0x34, 0x3c]);
    p.reset(0);
    set_cr(&mut p, Side::B, 0x0c);
    assert_eq!(cr(&p, Side::B), 0x0c);
}

#[test]
fn ca2_mode_change_history() {
    let p = modes(Side::A, &[0x34, 0x1c]);
    assert_eq!(cr(&p, Side::A), 0x5c);
    assert!(p.irq(Side::A));
    for writes in [&[0x34, 0x0c][..], &[0x34, 0x04, 0x1c], &[0x34, 0x2c, 0x1c]] {
        let p = modes(Side::A, writes);
        assert_eq!(cr(&p, Side::A) & 0x40, 0, "{writes:x?}");
        assert!(!p.irq(Side::A));
    }
    for writes in [&[0x34, 0x3c, 0x1c][..], &[0x34, 0x24, 0x1c]] {
        assert_eq!(cr(&modes(Side::A, writes), Side::A), 0x5c, "{writes:x?}");
    }
    let mut p = modes(Side::A, &[0x34]);
    p.reset(0);
    set_cr(&mut p, Side::A, 0x1c);
    assert_eq!(cr(&p, Side::A), 0x1c);
}

/// DDRB = `03`, ORB = `01`, released at tick 100 with data selected.
fn released(config: Config) -> Pia {
    let mut p = Pia::new(config);
    p.write(2, 0, 0x03);
    p.write(3, 0, 0x04);
    p.write(2, 0, 0x01);
    p.write(3, 0, 0);
    p.write(2, 100, 0);
    p.write(3, 100, 0x04);
    p
}

fn pb(p: &Pia, tick: u64) -> u8 {
    p.peek(2, tick, both(0xff))
}

#[test]
fn pb_decay() {
    let mut p = released(floating(0x03, 16, 16, 1));
    for (tick, value) in [(100, 0xfd), (115, 0xfd), (116, 0xfc), (117, 0xfc)] {
        assert_eq!(p.read(2, tick, both(0xff)), value, "tick {tick}");
    }
    // The drive offered to attached devices is independent of the readback.
    assert_eq!(p.port(Side::B), PortDrive { mask: 0, value: 1 });
    p.write(3, 120, 0);
    p.write(2, 120, 0x01);
    p.write(3, 120, 0x04);
    assert_eq!(pb(&p, 130), 0xfd);
    p.write(3, 200, 0);
    p.write(2, 200, 0);
    p.write(3, 200, 0x04);
    // An ORB write and a read on an input pin keep the deadline.
    p.write(2, 210, 0);
    let _ = p.read(2, 210, both(0xff));
    assert_eq!(pb(&p, 215), 0xfd);
    assert_eq!(pb(&p, 216), 0xfc);
    // A pin outside the float mask follows the external sample.
    assert_eq!(p.peek(2, 1_000, both(0x80)), 0x80);
}

#[test]
fn decay_interval_is_a_seeded_draw_in_range() {
    let mut config = floating(0x01, 10, 13, 228);
    config.power = PowerOn {
        seed: 0x546f_7765_724f_6650,
        profile: FillProfile::Seeded,
    };
    let mut p = Pia::new(config);
    for count in 0..16_u32 {
        let at = u64::from(count) * 10_000;
        p.write(3, at, 0);
        p.write(2, at, 0x01);
        p.write(3, at, 0x04);
        p.write(2, at, 0x01);
        p.write(3, at, 0);
        p.write(2, at, 0);
        let interval = p.state.deadline[0] - at;
        assert!((10 * 228..=13 * 228).contains(&interval));
        assert_eq!(interval % 228, 0);
        assert_eq!(p.state.releases[0], count + 1);
    }
    assert_eq!(released(config).state, released(config).state);
}

#[test]
fn reset_releases_driven_pins_and_keeps_counts() {
    let mut p = released(floating(0x03, 16, 16, 1));
    p.write(3, 200, 0);
    p.write(2, 200, 0x03);
    p.reset(300);
    set_cr(&mut p, Side::B, 0x04);
    assert_eq!(pb(&p, 315), 0xfd);
    assert_eq!(pb(&p, 316), 0xfc);
    assert_eq!(p.state.releases[0], 2);
}

#[test]
fn tie_data_read_against_control_edge() {
    for side in SIDES {
        // C1 and input C2 alike: an edge at or before the read is
        // acknowledged by it, a later one survives.
        for c2 in [false, true] {
            let (c1, level) = if c2 { (true, false) } else { (false, true) };
            let mut p = modes(side, &[0x0d]);
            p.set_controls(side, c1, level);
            assert!(p.irq(side));
            access(&mut p, side);
            assert!(!p.irq(side));

            let mut p = modes(side, &[0x0d]);
            access(&mut p, side);
            p.set_controls(side, c1, level);
            assert!(p.irq(side));
        }
    }
}

#[test]
fn tie_control_read_against_control_edge() {
    for side in SIDES {
        let mut p = modes(side, &[0x04]);
        p.set_controls(side, false, true);
        assert_eq!(p.read(control(side), 0, both(0xff)), 0x84);
        assert_eq!(p.read(control(side), 0, both(0xff)), 0x84);

        let mut p = modes(side, &[0x04]);
        assert_eq!(p.read(control(side), 0, both(0xff)), 0x04);
        p.set_controls(side, false, true);
        assert_eq!(cr(&p, side), 0x84);
    }
}

#[test]
fn tie_control_write_against_control_edge() {
    // An edge before the write is judged by the old control value.
    let mut p = modes(Side::B, &[0x04]);
    p.set_controls(Side::B, false, true);
    set_cr(&mut p, Side::B, 0x06);
    assert_eq!(cr(&p, Side::B), 0x86);
    // An edge after it is judged by the new one.
    let mut p = modes(Side::B, &[0x04]);
    set_cr(&mut p, Side::B, 0x06);
    p.set_controls(Side::B, false, true);
    assert_eq!(cr(&p, Side::B), 0x06);
    // The mode-change flag is applied with the write, after an edge that the
    // old output mode ignored.
    let mut p = modes(Side::B, &[0x34, 0x3c]);
    p.set_controls(Side::B, true, false);
    assert_eq!(cr(&p, Side::B), 0x3c);
    set_cr(&mut p, Side::B, 0x0c);
    assert_eq!(cr(&p, Side::B), 0x4c);
}

#[test]
fn tie_pb_read_against_decay_deadline() {
    // Deadline one tick before, at, and after the read.
    let p = released(floating(0x01, 16, 16, 1));
    assert_eq!(pb(&p, 117) & 1, 0);
    assert_eq!(pb(&p, 116) & 1, 0);
    assert_eq!(pb(&p, 115) & 1, 1);
}

#[test]
fn tie_portb_change_publishes_after_the_write() {
    let mut p = modes(Side::B, &[]);
    p.write(2, 0, 0xff);
    set_cr(&mut p, Side::B, 0x04);
    let before = p.port(Side::B);
    p.write(2, 0, 0x5a);
    assert_eq!(before.value, 0);
    assert_eq!(p.port(Side::B).value, 0x5a);
}

#[test]
fn tie_irq_sample_follows_the_access() {
    let mut p = modes(Side::A, &[0x04]);
    p.set_controls(Side::A, false, true);
    let prior = p.irq(Side::A);
    set_cr(&mut p, Side::A, 0x05);
    assert!(!prior && p.irq(Side::A));
    access(&mut p, Side::A);
    assert!(!p.irq(Side::A));
}

struct Sink<'a>(&'a mut std::vec::Vec<u8>);

impl top_state::Put for Sink<'_> {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

/// Restore into a fresh chip through the positional codec.
fn restored(p: &Pia) -> Pia {
    let mut bytes = std::vec::Vec::new();
    let mut saved = Pia::new(*p.config()).state;
    p.save_scalars(&mut saved);
    saved.put(&mut Sink(&mut bytes));
    let mut out = Pia::new(*p.config());
    let mut loaded = out.state;
    loaded.get(&mut bytes.as_slice()).unwrap();
    Pia::validate(&loaded, out.config()).unwrap();
    out.load_scalars(&loaded);
    out
}

#[test]
fn restore_in_every_phase() {
    let script: [fn(&mut Pia); 14] = [
        |p| p.write(2, 0, 0x03),
        |p| p.write(3, 1, 0x04),
        |p| p.write(2, 2, 0x01),
        |p| p.write(3, 3, 0x34),
        |p| p.write(3, 4, 0x3c),
        |p| p.write(3, 5, 0x30),
        |p| p.write(2, 100, 0),
        |p| p.write(3, 101, 0x34),
        |p| p.write(3, 102, 0x3c),
        |p| p.write(1, 103, 0x34),
        |p| p.set_controls(Side::A, false, false),
        |p| p.write(1, 104, 0x1d),
        |p| p.write(3, 105, 0x0d),
        |p| p.reset(106),
    ];
    let config = floating(0x03, 16, 16, 1);
    for cut in 0..=script.len() {
        let mut straight = Pia::new(config);
        for step in &script[..cut] {
            step(&mut straight);
        }
        let mut resumed = restored(&straight);
        for step in &script[cut..] {
            step(&mut straight);
            step(&mut resumed);
            assert_eq!(resumed.state, straight.state, "cut {cut}");
        }
    }
}

#[test]
fn an_output_mode_c2_flag_is_rejected() {
    let mut state = pia().state;
    state.control[0] = 0x70;
    assert!(Pia::validate(&state, pia().config()).is_err());
}

#[test]
fn state_layout_is_locked() {
    top_state::file::assert_locked_layout(*b"PIA ", 1, top_state::file::layout::<PiaState>());
}
