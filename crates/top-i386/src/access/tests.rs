// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::bus::Reply;
use crate::regs::{CR0_PE, VM, gpr};

/// One recorded cycle: address, data, word, write, clock.
type Entry = (u32, u16, bool, bool, u32);

/// Memory whose bytes equal the low byte of their address.
#[derive(Default)]
struct Board {
    log: [Entry; 4],
    count: usize,
    wait: u32,
    holds: [(bool, u32); 4],
    changes: usize,
}

impl Board {
    fn record(&mut self, entry: Entry) {
        self.log[self.count] = entry;
        self.count += 1;
    }
}

impl Bus for Board {
    fn read(&mut self, address: u32, word: bool, _: Purpose, clock: u32) -> Reply {
        let low = address as u8;
        // A byte cycle leaves noise in the high half.
        let high = if word { low.wrapping_add(1) } else { 0xee };
        let value = u16::from_le_bytes([low, high]);
        self.record((address, value, word, false, clock));
        Reply {
            value,
            wait: self.wait,
        }
    }

    fn write(&mut self, address: u32, value: u16, word: bool, _: Purpose, clock: u32) -> u32 {
        self.record((address, value, word, true, clock));
        self.wait
    }

    fn hold_allowed(&mut self, allowed: bool, clock: u32) {
        self.holds[self.changes] = (allowed, clock);
        self.changes += 1;
    }

    fn port_in(&mut self, port: u32, word: bool, clock: u32) -> Reply {
        self.read(port, word, Purpose::Data, clock)
    }

    fn port_out(&mut self, port: u32, value: u16, word: bool, clock: u32) -> u32 {
        self.write(port, value, word, Purpose::Data, clock)
    }

    fn interrupt_acknowledge(&mut self, _: bool, _: u32) -> Reply {
        unreachable!()
    }
}

fn protected(access: u8) -> Registers {
    let mut r = Registers::reset();
    r.cr0 |= CR0_PE;
    for segment in &mut r.seg {
        segment.access = access;
    }
    r
}

const STACK: Fault = Fault::new(Exception::Stack);
const GENERAL: Fault = Fault::new(Exception::GeneralProtection);

#[test]
fn the_first_far_jump_ends_the_reset_state() {
    let mut board = Board::default();
    let mut r = Registers::reset();
    let first = r.linear(Seg::Cs, r.eip, 1, Intent::Execute).unwrap();
    assert_eq!(first, 0xffff_fff0);
    let _ = Port::new(&mut board).read(first, Width::Byte, Purpose::Fetch);
    assert_eq!(board.log[0].0, 0x00ff_fff0);

    // The same selector as after reset now gives the usual base.
    r.load_real(Seg::Cs, 0xf000);
    assert_eq!(r.linear(Seg::Cs, 0xfff0, 1, Intent::Execute), Ok(0xf_fff0));
    assert_eq!(r.seg[Seg::Cs as usize].limit, 0xffff);
}

#[test]
fn real_mode_reaches_past_one_megabyte() {
    let mut r = Registers::reset();
    r.load_real(Seg::Ds, 0xffff);
    assert_eq!(r.linear(Seg::Ds, 0xffff, 1, Intent::Read), Ok(0x10_ffef));
}

#[test]
fn real_mode_checks_the_limit() {
    let r = Registers::reset();
    assert_eq!(r.linear(Seg::Ds, 0xffff, 2, Intent::Read), Err(GENERAL));
    assert_eq!(r.linear(Seg::Ss, 0xffff, 2, Intent::Write), Err(STACK));
    assert_eq!(r.linear(Seg::Ds, 0x1_0000, 1, Intent::Read), Err(GENERAL));
}

#[test]
fn real_mode_keeps_the_access_rights_of_protected_mode() {
    let mut r = Registers::reset();
    r.seg[Seg::Ds as usize].access = 0x91;
    r.load_real(Seg::Ds, 0x1000);
    assert_eq!(r.linear(Seg::Ds, 0, 1, Intent::Read), Ok(0x1_0000));
    assert_eq!(r.linear(Seg::Ds, 0, 1, Intent::Write), Err(GENERAL));
}

#[test]
fn an_operand_does_not_wrap_at_64_kib_under_a_larger_limit() {
    let mut r = Registers::reset();
    r.seg[Seg::Ds as usize].limit = 0x1_0000;
    assert_eq!(r.linear(Seg::Ds, 0xffff, 2, Intent::Read), Ok(0xffff));
    assert_eq!(r.linear(Seg::Ds, 0xffff, 4, Intent::Read), Err(GENERAL));
}

#[test]
fn a_linear_address_wraps_at_4_gib() {
    let mut r = protected(0x93);
    let segment = &mut r.seg[Seg::Ds as usize];
    (segment.base, segment.limit) = (0xffff_fff0, u32::MAX);
    assert_eq!(r.linear(Seg::Ds, 0x20, 4, Intent::Read), Ok(0x10));
}

#[test]
fn a_real_mode_load_keeps_a_larger_limit() {
    let mut r = Registers::reset();
    r.seg[Seg::Ds as usize].limit = u32::MAX;
    r.load_real(Seg::Ds, 0x1234);
    let address = r.linear(Seg::Ds, 0x20_0000, 4, Intent::Read);
    assert_eq!(address, Ok(0x21_2340));
}

#[test]
fn a_real_mode_load_resets_the_access_rights_of_code_only() {
    let mut r = Registers::reset();
    for seg in [Seg::Cs, Seg::Ds] {
        r.seg[seg as usize].access = 0x9b;
        r.load_real(seg, 0);
    }
    assert_eq!(r.seg[Seg::Cs as usize].access, REAL_ACCESS);
    assert_eq!(r.seg[Seg::Ds as usize].access, 0x9b);
}

#[test]
fn protected_mode_checks_the_type() {
    // Access byte, then whether a read and a write are allowed.
    for (access, read, write) in [
        (0x91, true, false),
        (0x93, true, true),
        (0x99, false, false),
        (0x9b, true, false),
        (0x00, false, false),
    ] {
        let r = protected(access);
        let allowed = |intent| r.linear(Seg::Es, 0, 1, intent).is_ok();
        assert_eq!(allowed(Intent::Read), read, "read {access:02x}");
        assert_eq!(allowed(Intent::Write), write, "write {access:02x}");
        let fetch = r.linear(Seg::Cs, 0, 1, Intent::Execute).is_ok();
        assert_eq!(fetch, access != 0, "fetch {access:02x}");
    }
    assert_eq!(
        protected(0x91).linear(Seg::Ss, 0, 1, Intent::Write),
        Err(STACK)
    );
}

#[test]
fn virtual_8086_mode_checks_the_type_of_its_own_segments() {
    let mut r = protected(0xf3);
    r.eflags |= VM;
    assert!(r.linear(Seg::Cs, 0, 1, Intent::Write).is_ok());
}

#[test]
fn operands_split_into_cycles_with_clock_offsets() {
    let mut board = Board {
        wait: 3,
        ..Board::default()
    };
    let mut port = Port::new(&mut board);
    port.idle(4);
    assert_eq!(port.read(0x1001, Width::Dword, Purpose::Data), 0x0403_0201);
    assert_eq!((port.clock(), port.waits()), (4 + 3 * 5, 9));
    assert_eq!(
        board.log[..3],
        [
            (0x1004, 0xee04, false, false, 4),
            (0x1001, 0xee01, false, false, 9),
            (0x1002, 0x0302, true, false, 14),
        ]
    );
}

#[test]
fn the_bus_is_kept_for_one_operand() {
    let mut board = Board::default();
    let mut port = Port::new(&mut board);
    let _ = port.read(0x1000, Width::Word, Purpose::Data);
    let _ = port.read(0x1001, Width::Word, Purpose::Data);
    assert_eq!(board.changes, 2);
    assert_eq!(board.holds[..2], [(false, 2), (true, 6)]);
}

#[test]
fn a_locked_sequence_keeps_the_bus_across_operands() {
    let mut board = Board::default();
    let mut port = Port::new(&mut board);
    port.lock(true);
    let _ = port.read(0x1001, Width::Word, Purpose::Data);
    port.write(0x1001, 0, Width::Word, Purpose::Data);
    port.lock(false);
    assert_eq!(board.changes, 2);
    assert_eq!(board.holds[..2], [(false, 0), (true, 8)]);
}

#[test]
fn writes_put_a_byte_in_the_low_half() {
    let mut board = Board::default();
    let mut port = Port::new(&mut board);
    port.write(0x2001, 0x4433_2211, Width::Dword, Purpose::Data);
    assert_eq!(
        board.log[..3],
        [
            (0x2004, 0x44, false, true, 0),
            (0x2001, 0x11, false, true, 2),
            (0x2002, 0x3322, true, true, 4),
        ]
    );
}

#[test]
fn physical_addresses_have_24_bits() {
    let mut board = Board::default();
    let mut port = Port::new(&mut board);
    let _ = port.read(0x81ff_ffff, Width::Word, Purpose::Data);
    assert_eq!((board.log[0].0, board.log[1].0), (0, 0x00ff_ffff));
}

#[test]
fn registers_by_width() {
    let mut r = Registers::reset();
    r.gpr[gpr::ESP] = 0x1122_3344;
    r.gpr[gpr::EAX] = 0x5566_7788;
    assert_eq!(r.general(4, Width::Byte), 0x77);
    assert_eq!(r.general(4, Width::Word), 0x3344);
    assert_eq!(r.general(4, Width::Dword), 0x1122_3344);
    r.set_general(4, Width::Byte, 0xaabb);
    r.set_general(4, Width::Word, 0xcccc_dddd);
    assert_eq!(r.gpr[gpr::EAX], 0x5566_bb88);
    assert_eq!(r.gpr[gpr::ESP], 0x1122_dddd);
    r.set_general(0, Width::Dword, 1);
    assert_eq!(r.gpr[gpr::EAX], 1);
}

#[test]
fn port_operands_are_cut_into_cycles() {
    let mut board = Board {
        wait: 1,
        ..Board::default()
    };
    let mut port = Port::new(&mut board);
    assert_eq!(port.input(0x21, Width::Word), 0x2221);
    assert_eq!((port.clock(), port.waits()), (6, 2));
    port.output(0x40, 0x4433_2211, Width::Dword);
    assert_eq!((port.clock(), port.waits()), (12, 4));
    let expected = [
        (0x21, 0xee21, false, false, 0),
        (0x22, 0xee22, false, false, 3),
        (0x40, 0x2211, true, true, 6),
        (0x42, 0x4433, true, true, 9),
    ];
    assert_eq!(board.log, expected);
    let holds = [(false, 0), (true, 6), (false, 6), (true, 12)];
    assert_eq!(board.holds, holds);
}

#[test]
fn a_port_operand_runs_past_the_last_port() {
    let mut board = Board::default();
    let mut port = Port::new(&mut board);
    assert_eq!(port.input(0xffff, Width::Word), 0x00ff);
    port.output(0xfffe, 0x4433_2211, Width::Dword);
    let ports = board.log.map(|entry| (entry.0, entry.2));
    let expected = [
        (0x1_0000, false),
        (0xffff, false),
        (0x1_0000, true),
        (0xfffe, true),
    ];
    assert_eq!(ports, expected);
}

#[test]
fn a_count_covers_the_bus_cycles_but_not_the_waits() {
    let mut board = Board {
        wait: 3,
        ..Board::default()
    };
    let mut port = Port::new(&mut board);
    port.idle(1);
    let mark = port.mark();
    let _ = port.read(0x1001, Width::Word, Purpose::Data);
    // Tables have no share in the extra cycles.
    let _ = port.read(0x1000, Width::Word, Purpose::System);
    assert_eq!((port.splits().largest, port.splits().total), (1, 1));
    // Three cycles; nothing passes for a count that they have used up.
    let used = 1 + 3 * (2 + 3);
    port.settle(mark, 6);
    assert_eq!(port.clock(), used);
    port.settle(mark, 10);
    assert_eq!(port.clock(), used + 4);
    // Work on the side leaves the count as it is, waits included.
    port.aside(|port| {
        let _ = port.read(0x1000, Width::Word, Purpose::System);
        port.idle(7);
    });
    port.settle(mark, 11);
    assert_eq!(port.clock(), used + 4 + 12 + 1);
}
