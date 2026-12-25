// SPDX-License-Identifier: MPL-2.0
//! Register values follow Intel 231468-003, figures 6–10 and pp. 7–19.

use super::{
    Acknowledge, I8259, Inta, NO_LINE, Poll, Role, first_cascade_pulse, second_cascade_pulse,
};
use top_state::{Pod, Put};

/// Master input wired to the slave in these tests.
const CASCADE: u8 = 2;

impl I8259 {
    /// Both pulses with nothing between them.
    fn acknowledge(&mut self) -> Acknowledge {
        self.first_pulse();
        self.second_pulse()
    }

    fn acknowledge_slave(&mut self, id: u8) -> Option<Acknowledge> {
        self.selected_by(id).then(|| self.acknowledge())
    }
}

fn acknowledge_cascade(master: &mut I8259, slave: &mut I8259, input: u8) -> Acknowledge {
    first_cascade_pulse(master, slave, input);
    second_cascade_pulse(master, slave, input)
}

struct Writer<'a>(&'a mut [u8]);

impl Put for Writer<'_> {
    fn put(&mut self, bytes: &[u8]) {
        let (head, tail) = core::mem::take(&mut self.0).split_at_mut(bytes.len());
        head.copy_from_slice(bytes);
        self.0 = tail;
    }
}

/// The chip after a save and a load into another one.
fn reloaded(pic: &I8259) -> I8259 {
    let mut bytes = [0; I8259::WIRE_LEN];
    pic.put(&mut Writer(&mut bytes));
    let mut restored = I8259::new(Role::Slave);
    let mut source = bytes.as_slice();
    restored.get(&mut source).unwrap();
    assert!(source.is_empty());
    assert!(restored.valid());
    assert_eq!(restored, *pic);
    restored
}

fn single(level: bool, aeoi: bool) -> I8259 {
    let mut pic = I8259::new(Role::Master);
    pic.write(false, if level { 0x1b } else { 0x13 });
    pic.write(true, 0x27);
    pic.write(true, if aeoi { 0x03 } else { 0x01 });
    pic
}

fn pair(sfnm: bool) -> (I8259, I8259) {
    let mut master = I8259::new(Role::Master);
    let mut slave = I8259::new(Role::Slave);
    for (pic, base, icw3, icw4) in [
        (&mut master, 0x20, 0x04, if sfnm { 0x11 } else { 0x01 }),
        (&mut slave, 0x28, 0x02, 0x01),
    ] {
        pic.write(false, 0x11);
        pic.write(true, base);
        pic.write(true, icw3);
        pic.write(true, icw4);
    }
    (master, slave)
}

fn isr(pic: &mut I8259) -> u8 {
    pic.write(false, 0x0b);
    pic.read(false)
}

fn deliver(pic: &mut I8259, line: u8) {
    pic.set_line(line, true);
    assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x20 | line));
    pic.set_line(line, false);
}

fn nested() -> I8259 {
    let mut pic = single(false, false);
    deliver(&mut pic, 5);
    deliver(&mut pic, 2);
    pic
}

#[test]
fn initialization_sequences_follow_sngl_and_ic4() {
    for (icw1, has_icw3, has_icw4) in [
        (0x10, true, false),
        (0x11, true, true),
        (0x12, false, false),
        (0x13, false, true),
    ] {
        let mut pic = I8259::new(Role::Master);
        pic.write(true, 0xff);
        assert_eq!(pic.read(true), 0);
        pic.write(false, icw1);
        assert_eq!(pic.acknowledge(), Acknowledge::Initializing);
        pic.write(true, 0x47);
        if has_icw3 {
            assert_eq!(pic.acknowledge(), Acknowledge::Initializing);
            pic.write(true, 0x04);
        }
        if has_icw4 {
            assert_eq!(pic.acknowledge(), Acknowledge::Initializing);
            pic.write(true, 0x01);
        }
        pic.write(true, 0x80);
        assert_eq!(pic.read(true), 0x80);
        pic.set_line(3, true);
        let expected = if has_icw4 {
            Acknowledge::Vector(0x43)
        } else {
            Acknowledge::Mcs80Mode
        };
        assert_eq!(pic.acknowledge(), expected);
    }
}

#[test]
fn icw1_restarts_initialization_and_resets_operational_state() {
    let mut pic = single(false, true);
    pic.write(false, 0x80);
    deliver(&mut pic, 3);
    pic.set_line(2, true);
    pic.write(true, 0x44);
    pic.write(false, 0x6b);
    pic.write(false, 0x0c);
    pic.write(false, 0x11);
    pic.write(true, 0x28);
    pic.write(false, 0x17); // Restart during ICW3, with ADI set.
    assert!(!pic.int_output());
    assert_eq!(pic.read(true), 0);
    pic.write(true, 0x27);
    pic.write(true, 0x03);
    assert_eq!(pic.read(false), 0); // Default IRR, edge detector reset.
    pic.set_line(2, true);
    assert!(!pic.int_output());
    pic.set_line(2, false);
    deliver(&mut pic, 2);
    pic.set_line(1, true);
    pic.set_line(4, true);
    assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x21));
    assert_eq!(isr(&mut pic), 0);
}

#[test]
fn icw1_clears_isr_and_special_mask() {
    let mut pic = nested();
    pic.write(false, 0x68);
    pic.write(false, 0x13);
    pic.write(true, 0x20);
    pic.write(true, 0x01);
    assert_eq!(isr(&mut pic), 0);
    deliver(&mut pic, 1);
    pic.write(true, 0x02);
    pic.set_line(4, true);
    assert!(!pic.int_output());
}

#[test]
fn omitting_icw4_on_reinitialization_clears_8086_mode() {
    let mut pic = single(false, true);
    pic.write(false, 0x12);
    pic.write(true, 0x30);
    pic.set_line(0, true);
    assert!(pic.int_output());
    assert_eq!(pic.acknowledge(), Acknowledge::Mcs80Mode);
    assert_eq!(pic.read(false), 0x01);
    assert_eq!(isr(&mut pic), 0);
}

#[test]
fn ocw1_mask_and_ocw3_read_selection() {
    let mut pic = single(false, false);
    pic.set_line(3, true);
    pic.set_line(7, true);
    pic.write(true, 0x08);
    assert_eq!(pic.read(true), 0x08);
    assert_eq!(pic.read(false), 0x88);
    assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x27));
    assert_eq!(pic.read(false), 0x08);
    assert_eq!(isr(&mut pic), 0x80);
    pic.write(false, 0x08); // RR=0 preserves ISR despite RIS=0.
    assert_eq!(pic.peek(false), 0x80);
    assert_eq!(pic.peek(true), 0x08);
    pic.write(false, 0x0a);
    assert_eq!(pic.read(false), 0x08);
    assert!(!pic.int_output());
    pic.write(true, 0);
    assert!(pic.int_output());
    assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x23));
}

#[test]
fn ocw2_000_disables_aeoi_rotation() {
    let mut pic = single(false, true);
    pic.write(false, 0x80);
    deliver(&mut pic, 3);
    pic.write(false, 0x00);
    deliver(&mut pic, 5);
    pic.set_line(1, true);
    pic.set_line(4, true);
    assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x24));
    assert_eq!(isr(&mut pic), 0);
}

#[test]
fn ocw2_001_nonspecific_eoi_clears_highest_isr() {
    let mut pic = nested();
    pic.write(false, 0x27);
    assert_eq!(isr(&mut pic), 0x20);
    pic.set_line(7, true);
    assert!(!pic.int_output());
    pic.write(false, 0x20);
    assert!(pic.int_output());
}

#[test]
fn ocw2_010_is_a_no_op() {
    let mut pic = nested();
    pic.write(false, 0x42);
    assert_eq!(isr(&mut pic), 0x24);
    pic.set_line(1, true);
    pic.set_line(3, true);
    assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x21));
}

#[test]
fn ocw2_011_specific_eoi_clears_named_isr() {
    let mut pic = nested();
    pic.write(false, 0x65);
    assert_eq!(isr(&mut pic), 0x04);
    pic.write(false, 0x65);
    assert_eq!(pic.read(false), 0x04);
}

#[test]
fn ocw2_100_enables_rotation_only_with_aeoi() {
    let mut pic = single(false, true);
    pic.write(false, 0x80);
    deliver(&mut pic, 3);
    pic.set_line(0, true);
    pic.set_line(4, true);
    assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x24));
    assert_eq!(isr(&mut pic), 0);

    let mut pic = single(false, false);
    pic.write(false, 0x80);
    deliver(&mut pic, 3);
    pic.write(false, 0x20);
    pic.set_line(0, true);
    pic.set_line(4, true);
    assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x20));
}

#[test]
fn ocw2_101_rotates_after_nonspecific_eoi() {
    let mut pic = single(false, false);
    deliver(&mut pic, 3);
    pic.write(false, 0xa0);
    assert_eq!(isr(&mut pic), 0);
    pic.write(false, 0xa0); // No ISR bit, no rotation.
    pic.set_line(0, true);
    pic.set_line(4, true);
    assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x24));
}

#[test]
fn ocw2_110_sets_bottom_priority_without_eoi() {
    let mut pic = single(false, false);
    deliver(&mut pic, 5);
    pic.write(false, 0xc5);
    assert_eq!(isr(&mut pic), 0x20);
    pic.set_line(0, true);
    pic.set_line(6, true);
    assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x26));
    pic.write(false, 0x20); // Nonspecific EOI uses rotated priority.
    assert_eq!(pic.read(false), 0x20);
}

#[test]
fn ocw2_111_rotates_after_specific_eoi() {
    let mut pic = nested();
    pic.write(false, 0xe5);
    assert_eq!(isr(&mut pic), 0x04);
    pic.set_line(0, true);
    pic.set_line(6, true);
    assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x26));
}

#[test]
fn special_mask_ignores_only_masked_service_bits() {
    let mut pic = nested();
    pic.write(true, 0x04);
    pic.set_line(3, true);
    pic.write(false, 0x28); // SMM with ESMM clear does not enter the mode.
    assert!(!pic.int_output());
    pic.write(false, 0x68);
    pic.write(false, 0x08); // Does not leave the mode.
    assert!(pic.int_output());
    pic.set_line(6, true);
    pic.set_line(3, false);
    assert!(!pic.int_output()); // The unmasked IR5 ISR still blocks IR6.
    pic.write(false, 0x20);
    assert_eq!(isr(&mut pic), 0x04);
    assert!(pic.int_output());
    pic.write(false, 0x48);
    assert!(!pic.int_output());
    pic.write(false, 0x62);
    assert!(pic.int_output());
}

#[test]
fn poll_consumes_request_and_peek_does_not() {
    let mut pic = single(false, true);
    pic.write(false, 0x0b);
    pic.set_line(4, true);
    pic.write(false, 0x0c);
    assert!(pic.int_output());
    assert_eq!(pic.peek(false), 0xbc);
    assert_eq!(pic.peek(true), 0xbc);
    pic.set_line(1, true); // Arrived after the priority decision froze.
    assert_eq!(pic.read(true), 0xbc);
    assert_eq!(pic.read(false), 0x10); // Poll sets ISR even with AEOI.
    pic.write(false, 0x0a);
    assert_eq!(pic.read(false), 0x02);
    assert!(pic.int_output());
}

#[test]
fn poll_word_has_the_measured_open_bits() {
    let mut pic = single(false, false);
    pic.write(false, 0x0c);
    assert_eq!(pic.read(false), 0x3f);
    pic.set_line(6, true);
    pic.write(false, 0x0c);
    assert_eq!(pic.read(false), 0xbe);
}

#[test]
fn empty_poll_does_not_acknowledge_default_ir7_or_a_later_request() {
    let mut pic = single(false, false);
    pic.write(false, 0x0f); // Poll has precedence over ISR read.
    pic.set_line(7, true);
    assert_eq!(pic.read(false) & 0x80, 0);
    assert_eq!(pic.read(false), 0);
    assert!(pic.int_output());
    pic.write(false, 0x0c);
    assert_eq!(pic.read(false), 0xbf);
    assert_eq!(pic.read(false), 0x80);
}

#[test]
fn poll_preserves_a_new_edge_on_its_selected_line() {
    let mut pic = single(false, false);
    pic.set_line(3, true);
    pic.write(false, 0x0c);
    pic.set_line(3, false);
    pic.set_line(3, true);
    assert_eq!(pic.read(false), 0xbb);
    assert!(!pic.int_output());
    pic.write(false, 0x20);
    assert!(pic.int_output());
}

#[test]
fn edge_requires_a_new_rise_but_level_reasserts_after_eoi() {
    for level in [false, true] {
        let mut pic = single(level, false);
        pic.set_line(4, true);
        assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x24));
        assert_eq!(pic.read(false), if level { 0x10 } else { 0 });
        assert!(!pic.int_output());
        pic.write(false, 0x20);
        pic.set_line(4, true);
        assert_eq!(pic.int_output(), level);
        pic.set_line(4, false);
        assert!(!pic.int_output());
        pic.set_line(4, true);
        assert!(pic.int_output());
    }
}

#[test]
fn aeoi_releases_the_level_request_at_the_end_of_inta() {
    let mut pic = single(true, true);
    pic.set_line(4, true);
    assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x24));
    assert_eq!(isr(&mut pic), 0);
    assert!(pic.int_output());
    assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x24));
}

#[test]
fn withdrawal_defaults_to_ir7_without_changing_isr() {
    for level in [false, true] {
        let mut pic = single(level, false);
        pic.set_line(2, true);
        assert!(pic.int_output());
        pic.set_line(2, false);
        assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x27));
        assert_eq!(isr(&mut pic), 0);
        deliver(&mut pic, 7);
        assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x27));
        assert_eq!(pic.read(false), 0x80);
    }
}

#[test]
fn cascade_fully_nested_and_special_fully_nested() {
    for sfnm in [false, true] {
        let (mut master, mut slave) = pair(sfnm);
        slave.set_line(5, true);
        master.set_line(2, slave.int_output());
        assert_eq!(
            acknowledge_cascade(&mut master, &mut slave, CASCADE),
            Acknowledge::Vector(0x2d)
        );
        master.set_line(2, slave.int_output());
        assert_eq!(isr(&mut master), 0x04);
        assert_eq!(isr(&mut slave), 0x20);

        slave.set_line(1, true);
        master.set_line(2, slave.int_output());
        assert_eq!(master.int_output(), sfnm);
        if sfnm {
            // A higher-priority master ISR bit still blocks the cascade line.
            deliver(&mut master, 0);
            assert!(!master.int_output());
            master.write(false, 0x60);
            assert!(master.int_output());
            assert_eq!(
                acknowledge_cascade(&mut master, &mut slave, CASCADE),
                Acknowledge::Vector(0x29)
            );
            assert_eq!(slave.read(false), 0x22);
            slave.write(false, 0x20);
            assert_eq!(slave.read(false), 0x20);
            assert_eq!(master.read(false), 0x04);
        }
        slave.write(false, 0x20);
        assert_eq!(slave.read(false), 0);
        master.set_line(2, slave.int_output());
        master.write(false, 0x20);
        assert_eq!(master.read(false), 0);
        assert_eq!(master.int_output(), !sfnm);
    }
}

#[test]
fn cascade_distinguishes_default_slave_ir7_from_real_master_service() {
    let (mut master, mut slave) = pair(false);
    slave.set_line(5, true);
    master.set_line(2, slave.int_output());
    slave.set_line(5, false); // Master has accepted INT, slave has lost its source.
    assert_eq!(
        acknowledge_cascade(&mut master, &mut slave, CASCADE),
        Acknowledge::Vector(0x2f)
    );
    assert_eq!(isr(&mut slave), 0);
    assert_eq!(isr(&mut master), 0x04);
    master.write(false, 0x20);
    assert_eq!(master.read(false), 0);
}

#[test]
fn cascade_selection_checks_slave_id_and_buffered_role() {
    let (mut master, mut slave) = pair(false);
    slave.write(false, 0x11);
    slave.write(true, 0x28);
    slave.write(true, 0x03);
    slave.write(true, 0x0b); // Buffered slave, with AEOI.
    slave.set_line(0, true);
    master.set_line(2, true);
    assert_eq!(
        acknowledge_cascade(&mut master, &mut slave, CASCADE),
        Acknowledge::Slave(2)
    );
    assert!(slave.int_output());
    assert_eq!(slave.acknowledge_slave(3), Some(Acknowledge::Vector(0x28)));
    assert_eq!(isr(&mut slave), 0);

    let mut master = I8259::new(Role::Slave);
    master.write(false, 0x11);
    master.write(true, 0x20);
    master.write(true, 0x80);
    master.write(true, 0x0d); // Buffered master, overrides SP.
    assert_eq!(master.acknowledge(), Acknowledge::Slave(7));
    assert_eq!(isr(&mut master), 0);
}

#[test]
fn nonbuffered_role_uses_sp_even_if_icw4_master_is_set() {
    let mut slave = I8259::new(Role::Slave);
    slave.write(false, 0x11);
    slave.write(true, 0x28);
    slave.write(true, 0x02);
    slave.write(true, 0x05);
    slave.set_line(1, true);
    assert_eq!(slave.acknowledge_slave(2), Some(Acknowledge::Vector(0x29)));
}

#[test]
fn cascade_propagates_slave_int_drop_with_two_pending_edge_requests() {
    for aeoi in [false, true] {
        let (mut master, mut slave) = pair(false);
        if aeoi {
            slave.write(false, 0x11);
            slave.write(true, 0x28);
            slave.write(true, 0x02);
            slave.write(true, 0x03);
        }

        slave.set_line(0, true);
        slave.set_line(1, true);
        master.set_line(2, slave.int_output());
        assert_eq!(
            acknowledge_cascade(&mut master, &mut slave, CASCADE),
            Acknowledge::Vector(0x28)
        );
        assert_eq!(slave.int_output(), aeoi);
        assert_eq!(master.peek(false), if aeoi { 0x04 } else { 0 });
        if !aeoi {
            slave.write(false, 0x20);
            master.set_line(2, slave.int_output());
        }
        master.write(false, 0x20);
        assert!(master.int_output());
        assert_eq!(
            acknowledge_cascade(&mut master, &mut slave, CASCADE),
            Acknowledge::Vector(0x29)
        );
    }
}

#[test]
fn inta_during_poll_does_not_restore_a_served_new_edge() {
    let mut pic = single(false, true);
    pic.set_line(5, true);
    pic.write(false, 0x0c);
    pic.set_line(1, true);
    assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x21));
    assert_eq!(pic.read(false), 0xbd);
    assert_eq!(pic.read(false), 0);
    assert_eq!(isr(&mut pic), 0x20);
    assert!(!pic.int_output());
}

#[test]
fn inta_of_frozen_request_makes_poll_resolve_again_at_read() {
    for later_request in [false, true] {
        let mut pic = single(false, true);
        pic.set_line(2, true);
        pic.write(false, 0x0c);
        assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x22));
        assert_eq!(pic.peek(false), 0x3f);
        pic.set_line(3, later_request);
        let expected = if later_request { 0xbb } else { 0x3f };
        assert_eq!(pic.peek(false), expected);
        assert_eq!(pic.read(false), expected);
        assert_eq!(isr(&mut pic), if later_request { 0x08 } else { 0 });
    }
}

#[test]
fn ocw3_with_p_clear_preserves_the_pending_poll() {
    let mut pic = single(false, false);
    pic.set_line(3, true);
    pic.write(false, 0x0c);
    pic.write(false, 0x0b);
    assert_eq!(pic.read(false), 0xbb);
    assert_eq!(pic.read(false), 0x08);
}

#[test]
fn out_of_range_inputs_leave_state_intact() {
    let mut pic = single(false, false);
    pic.set_line(0, true);
    let before = pic;
    for line in [8, 9, 255] {
        pic.set_line(line, false);
        pic.set_line(line, true);
        assert_eq!(pic, before);
    }
}

#[test]
fn rotate_on_nonspecific_eoi_uses_special_mask() {
    let mut pic = nested();
    pic.write(false, 0xc4);
    pic.write(true, 0x20);
    pic.write(false, 0x68);
    pic.write(false, 0xa0);
    assert_eq!(isr(&mut pic), 0x20);
    pic.set_line(6, true);
    pic.set_line(3, true);
    assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x23));
}

#[test]
fn special_fully_nested_mode_respects_rotated_master_priority() {
    let (mut master, mut slave) = pair(true);
    slave.set_line(5, true);
    master.set_line(2, slave.int_output());
    assert_eq!(
        acknowledge_cascade(&mut master, &mut slave, CASCADE),
        Acknowledge::Vector(0x2d)
    );

    master.write(false, 0xc3);
    deliver(&mut master, 4);
    slave.set_line(1, true);
    master.set_line(2, slave.int_output());
    assert!(!master.int_output());
    master.write(false, 0x64);
    assert!(master.int_output());
    assert_eq!(
        acknowledge_cascade(&mut master, &mut slave, CASCADE),
        Acknowledge::Vector(0x29)
    );
}

#[test]
fn state_validation_refuses_impossible_scalars_and_latches() {
    let pic = single(false, false);
    let cold = I8259::new(Role::Master);
    for invalid in [
        I8259 {
            vector_base: 0x27,
            ..pic
        },
        I8259 { lowest: 8, ..pic },
        I8259 {
            poll_line: 9,
            ..pic
        },
        I8259 {
            poll_line: 0,
            ..pic
        },
        I8259 { edges: 1, ..pic },
        I8259 {
            poll: Poll::Frozen,
            poll_new_edges: 1,
            ..pic
        },
        I8259 {
            poll: Poll::Reselect,
            poll_line: 0,
            ..pic
        },
        I8259 { imr: 1, ..cold },
        I8259 {
            poll: Poll::Frozen,
            ..cold
        },
        I8259 { icw4: 1, ..cold },
        I8259 { icw3: 0x04, ..pic },
        I8259 {
            inta_line: 3,
            ..pic
        },
        I8259 {
            inta: Inta::Served,
            inta_line: NO_LINE,
            ..pic
        },
        I8259 {
            inta: Inta::Default,
            inta_line: 3,
            ..pic
        },
        I8259 {
            inta: Inta::Served,
            inta_line: 3,
            icw4: 0,
            ..pic
        },
        I8259 {
            inta: Inta::Default,
            inta_line: 7,
            ..cold
        },
    ] {
        assert!(!invalid.valid(), "{invalid:?}");
    }
}

#[test]
fn state_round_trip_preserves_pending_poll_and_edge_latches() {
    let mut pic = single(false, true);
    pic.set_line(3, true);
    pic.write(false, 0x0c);
    pic.set_line(3, false);
    pic.set_line(3, true);
    for reselect in [false, true] {
        if reselect {
            assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x23));
            pic.set_line(1, true);
        }
        let mut restored = reloaded(&pic);
        let mut live = pic;
        assert_eq!(restored.read(false), live.read(false));
        assert_eq!(restored, live);
    }
}

#[test]
fn a_request_between_the_pulses_waits_and_leaves_the_vector() {
    for level in [false, true] {
        let mut pic = single(level, false);
        pic.set_line(5, true);
        assert_eq!(pic.first_pulse(), None);
        assert!(!pic.int_output());
        assert_eq!(isr(&mut pic), 0x20);
        // One line that outranks the frozen one and one that does not.
        pic.set_line(1, true);
        pic.set_line(6, true);
        assert!(pic.int_output());
        assert_eq!(pic.second_pulse(), Acknowledge::Vector(0x25));
        assert_eq!(isr(&mut pic), 0x20);
        assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x21));
        assert_eq!(isr(&mut pic), 0x22);
    }
}

#[test]
fn a_line_that_falls_between_the_pulses_keeps_its_vector() {
    for level in [false, true] {
        let mut pic = single(level, false);
        pic.set_line(3, true);
        pic.first_pulse();
        pic.set_line(3, false);
        assert_eq!(pic.second_pulse(), Acknowledge::Vector(0x23));
        assert_eq!(isr(&mut pic), 0x08);
    }
}

#[test]
fn aeoi_ends_service_and_rotates_at_the_second_pulse() {
    let mut pic = single(false, true);
    pic.write(false, 0x80);
    pic.set_line(2, true);
    pic.first_pulse();
    pic.set_line(3, true);
    assert_eq!(isr(&mut pic), 0x04);
    assert!(!pic.int_output(), "line 2 is still in service");
    assert_eq!(pic.second_pulse(), Acknowledge::Vector(0x22));
    assert_eq!(isr(&mut pic), 0);
    assert!(pic.int_output());
    // Line 2 is last now.
    pic.set_line(2, false);
    pic.set_line(2, true);
    assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x23));
}

#[test]
fn the_default_answer_is_frozen_too() {
    let mut pic = single(false, true);
    pic.write(false, 0x80);
    pic.first_pulse();
    pic.set_line(7, true);
    pic.set_line(4, true);
    assert_eq!(pic.second_pulse(), Acknowledge::Vector(0x27));
    // Neither request was taken, and nothing rotated.
    assert_eq!(pic.peek(false), 0x90);
    assert_eq!(isr(&mut pic), 0);
    assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x24));

    // The automatic end does not touch a real line 7 in service.
    let mut pic = single(false, true);
    pic.set_line(7, true);
    pic.write(false, 0x0c);
    assert_eq!(pic.read(false), 0xbf);
    assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x27));
    assert_eq!(isr(&mut pic), 0x80);
}

#[test]
fn a_second_pulse_needs_a_first_one() {
    let mut pic = single(false, false);
    pic.set_line(2, true);
    let before = pic;
    assert_eq!(pic.second_pulse(), Acknowledge::NotStarted);
    assert_eq!(pic, before);
    assert_eq!(pic.acknowledge(), Acknowledge::Vector(0x22));
    assert_eq!(pic.second_pulse(), Acknowledge::NotStarted);

    pic.first_pulse();
    pic.write(false, 0x13);
    assert!(pic.valid());
    assert_eq!(pic.second_pulse(), Acknowledge::Initializing);
    pic.write(true, 0x27);
    pic.write(true, 0x01);
    assert_eq!(pic.second_pulse(), Acknowledge::NotStarted);
}

#[test]
fn a_save_between_the_pulses_continues_with_the_same_answer() {
    for request in [false, true] {
        let mut pic = single(false, true);
        pic.set_line(4, request);
        pic.first_pulse();
        let mut restored = reloaded(&pic);
        for chip in [&mut pic, &mut restored] {
            chip.set_line(0, true);
            let vector = if request { 0x24 } else { 0x27 };
            assert_eq!(chip.second_pulse(), Acknowledge::Vector(vector));
        }
        assert_eq!(pic, restored);
    }
}

#[test]
fn the_slave_freezes_at_the_first_pulse_and_its_output_falls() {
    let (mut master, mut slave) = pair(false);
    slave.set_line(5, true);
    master.set_line(CASCADE, slave.int_output());
    first_cascade_pulse(&mut master, &mut slave, CASCADE);
    assert_eq!((isr(&mut master), isr(&mut slave)), (0x04, 0x20));
    assert!(!slave.int_output());
    // A better slave line before the second pulse is a new rise at the master.
    slave.set_line(1, true);
    master.set_line(CASCADE, slave.int_output());
    assert_eq!(
        second_cascade_pulse(&mut master, &mut slave, CASCADE),
        Acknowledge::Vector(0x2d)
    );
    assert!(!master.int_output());
    master.write(false, 0x20);
    assert_eq!(
        acknowledge_cascade(&mut master, &mut slave, CASCADE),
        Acknowledge::Vector(0x29)
    );
}

#[test]
fn a_reset_of_the_master_between_the_pulses_does_not_hold_the_slave() {
    let (mut master, mut slave) = pair(false);
    for (a0, value) in [(false, 0x11), (true, 0x28), (true, 0x02), (true, 0x03)] {
        slave.write(a0, value);
    }
    slave.set_line(1, true);
    slave.set_line(3, true);
    master.set_line(CASCADE, slave.int_output());
    first_cascade_pulse(&mut master, &mut slave, CASCADE);
    master.write(false, 0x11);
    assert_eq!(
        second_cascade_pulse(&mut master, &mut slave, CASCADE),
        Acknowledge::Initializing
    );
    assert_eq!(isr(&mut slave), 0);
    for value in [0x20, 0x04, 0x01] {
        master.write(true, value);
    }
    assert_eq!(
        acknowledge_cascade(&mut master, &mut slave, CASCADE),
        Acknowledge::Vector(0x2b)
    );
}

#[test]
fn a_poll_read_between_the_pulses_takes_another_request() {
    let mut pic = single(false, false);
    pic.set_line(3, true);
    pic.write(false, 0x0c);
    pic.first_pulse();
    pic.set_line(1, true);
    assert_eq!(pic.read(false), 0xb9);
    assert_eq!(pic.second_pulse(), Acknowledge::Vector(0x23));
    assert_eq!(isr(&mut pic), 0x0a);
    assert!(!pic.int_output());
}

#[test]
fn mixed_register_and_pin_activity_preserves_state_invariants() {
    let mut pic = I8259::new(Role::Master);
    let mut sequence = 0x1988_8259_u32;
    assert!(pic.valid());
    for iteration in 0..20_000 {
        sequence = sequence.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let [_, value, pins, selector] = sequence.to_le_bytes();
        match selector & 7 {
            0 => pic.write(false, value),
            1 => pic.write(true, value),
            2 => pic.set_line(pins & 7, value & 1 != 0),
            3 => {
                if value & 1 != 0 {
                    pic.first_pulse();
                }
                if value & 2 != 0 {
                    pic.second_pulse();
                }
            }
            4 => {
                pic.read(value & 1 != 0);
            }
            5 => pic.write(false, 0x0c | (value & 3)),
            6 => pic.write(false, value & 0xe7),
            7 => pic.write(false, 0x08 | (value & 0x63)),
            _ => unreachable!(),
        }
        assert!(pic.valid(), "step {iteration}: {pic:?}");
    }
}
