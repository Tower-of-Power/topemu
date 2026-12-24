// SPDX-License-Identifier: MPL-2.0

use super::super::bench::{Bench, CODE, DATA, STACK, START};
use super::super::{Port, Step, step};
use super::*;
use crate::bus::{Purpose, Reply};
use crate::exception::Exception;
use crate::regs::{CR0_PE, Registers};
use top_x86::CF;

#[test]
fn conditional_jumps_cover_short_and_near_displacements() {
    for code in [
        &[0x76, 8][..],
        &[0x66, 0x76, 8],
        &[0x0f, 0x86, 8, 0],
        &[0x66, 0x0f, 0x86, 8, 0, 0, 0],
    ] {
        for flags in [0, CF, ZF] {
            let mut b = Bench::new(code);
            b.r.eflags |= flags;
            let following = START + code.len() as u32;
            if flags == 0 {
                b.r.seg[Seg::Cs as usize].limit = following - 1;
            }
            b.done();
            assert_eq!(b.r.eip, following + if flags == 0 { 0 } else { 8 });
        }
    }
}

#[test]
fn relative_jumps_wrap_at_sixteen_bits_and_check_wide_targets() {
    let mut b = Bench::new(&[]);
    b.r.eip = 0;
    b.code(&[0xeb, 0xfc]);
    b.done();
    assert_eq!(b.r.eip, 0xfffe);

    let mut b = Bench::new(&[0xe9, 0xff, 0xff]);
    b.done();
    assert_eq!(b.r.eip, START + 2);

    let mut b = Bench::new(&[0x66, 0xe9, 0, 0, 1, 0]);
    b.faults(Exception::GeneralProtection);
}

#[test]
fn loop_forms_use_address_width_and_leave_flags_alone() {
    for opcode in 0xe0..=0xe3 {
        for wide in [false, true] {
            for zero in [false, true] {
                let code = [0x67, opcode, 5];
                let mut b = Bench::new(if wide { &code } else { &code[1..] });
                let following = START + if wide { 3 } else { 2 };
                b.r.gpr[gpr::ECX] = 0x1234_0000;
                b.r.eflags |= CF | if zero { ZF } else { 0 };
                let flags = b.r.eflags;
                b.done();
                let taken = match opcode {
                    0xe0 => !zero,
                    0xe1 => zero,
                    0xe2 => true,
                    _ => !wide,
                };
                assert_eq!(b.r.eip, following + if taken { 5 } else { 0 });
                let count = match (opcode, wide) {
                    (0xe3, _) => 0x1234_0000,
                    (_, true) => 0x1233_ffff,
                    _ => 0x1234_ffff,
                };
                assert_eq!(b.r.gpr[gpr::ECX], count);
                assert_eq!(b.r.eflags, flags);
            }
        }
    }
}

#[test]
fn taken_loop_checks_before_decrement_and_zero_count_does_not_jump() {
    for code in [&[0xe2, 0x7f][..], &[0x66, 0x67, 0xe2, 0x7f][..]] {
        let mut b = Bench::new(code);
        b.r.gpr[gpr::ECX] = 2;
        b.r.seg[Seg::Cs as usize].limit = START + 4;
        b.faults(Exception::GeneralProtection);
        b.r.gpr[gpr::ECX] = 1;
        b.done();
        assert_eq!(b.r.gpr[gpr::ECX], 0);
        assert_eq!(b.r.eip, START + code.len() as u32);
    }
}

#[test]
fn near_indirect_register_and_memory_targets() {
    for width in [Width::Word, Width::Dword] {
        for (modrm, call, memory) in [
            (0xe0, false, false),
            (0x26, false, true),
            (0xd0, true, false),
            (0x16, true, true),
        ] {
            let mut code = [0x66, 0xff, modrm, 0x10, 0];
            let start = usize::from(width == Width::Word);
            let end = if memory { 5 } else { 3 };
            let mut b = Bench::new(&code[start..end]);
            b.r.gpr[gpr::EAX] = if width == Width::Word {
                0xabcd_0300
            } else {
                0x0300
            };
            b.poke(DATA, 0x10, 0x0300, width);
            b.done();
            assert_eq!(b.r.eip, 0x0300);
            let pointer = if call { 0x1000 - width.bytes() } else { 0x1000 };
            assert_eq!(b.r.gpr[gpr::ESP], pointer);
            if call {
                assert_eq!(b.peek(STACK, pointer, width), START + (end - start) as u32);
                code[1] = 0xc3;
                b.code(&code[start..2]);
                b.done();
                assert_eq!(b.r.eip, START + (end - start) as u32);
                assert_eq!(b.r.gpr[gpr::ESP], 0x1000);
            }
        }
    }
}

#[test]
fn relative_calls_and_near_returns_use_stack_width_for_adjustment() {
    for (width, call, ret) in [
        (Width::Word, &[0xe8, 0x10, 0][..], &[0xc2, 5, 0][..]),
        (
            Width::Dword,
            &[0x66, 0xe8, 0x10, 0, 0, 0][..],
            &[0x66, 0xc2, 5, 0][..],
        ),
    ] {
        for big in [false, true] {
            let mut b = Bench::new(call);
            b.r.seg[Seg::Ss as usize].big = big;
            b.r.gpr[gpr::ESP] = if big { 0x1000 } else { 0xabcd_0000 };
            let following = START + call.len() as u32;
            b.done();
            assert_eq!(b.r.eip, following + 0x10);
            let offset = if big { 0x1000 } else { 0x1_0000 } - width.bytes();
            assert_eq!(b.peek(STACK, offset, width), following);
            b.code(ret);
            b.done();
            assert_eq!(b.r.eip, following);
            assert_eq!(b.r.gpr[gpr::ESP], if big { 0x1005 } else { 0xabcd_0005 });
        }
    }
}

#[test]
fn far_call_and_return_round_trip_with_immediate_and_memory_pointers() {
    for (width, immediate, indirect, ret) in [
        (
            Width::Word,
            &[0x9a, 0, 3, 0, 4][..],
            &[0xff, 0x1e, 0x20, 0][..],
            &[0xcb][..],
        ),
        (
            Width::Dword,
            &[0x66, 0x9a, 0, 3, 0, 0, 0, 4][..],
            &[0x66, 0xff, 0x1e, 0x20, 0][..],
            &[0x66, 0xcb][..],
        ),
    ] {
        for code in [immediate, indirect] {
            for big in [false, true] {
                let mut b = Bench::new(code);
                b.r.seg[Seg::Ss as usize].big = big;
                b.poke(DATA, 0x20, 0x300, width);
                b.poke(DATA, 0x20 + width.bytes(), 0x400, Width::Word);
                let cs_slot = 0x1000 - width.bytes();
                let ip_slot = cs_slot - width.bytes();
                b.poke(STACK, cs_slot, u32::MAX, width);
                b.done();
                assert_eq!(b.r.seg[Seg::Cs as usize].selector, 0x400);
                assert_eq!(b.r.eip, 0x300);
                assert_eq!(b.r.gpr[gpr::ESP], ip_slot);
                assert_eq!(b.peek(STACK, cs_slot, width), u32::from(CODE));
                let following = START + code.len() as u32;
                assert_eq!(b.peek(STACK, ip_slot, width), following);
                b.code(ret);
                b.done();
                assert_eq!(b.r.seg[Seg::Cs as usize].selector, CODE);
                assert_eq!(b.r.eip, following);
                assert_eq!(b.r.gpr[gpr::ESP], 0x1000);
            }
        }
    }
}

#[test]
fn immediate_far_jump_checks_the_retained_real_mode_limit() {
    let code = [0x66, 0xea, 0x34, 0x12, 1, 0, 0, 4];
    let mut b = Bench::new(&code);
    b.faults(Exception::GeneralProtection);
    b.r.seg[Seg::Cs as usize].limit = 0x1_1234;
    b.done();
    assert_eq!(b.r.eip, 0x1_1234);
    assert_eq!(b.r.seg[Seg::Cs as usize].base, 0x4000);
    assert_eq!(b.r.seg[Seg::Cs as usize].limit, 0x1_1234);
}

#[test]
fn indirect_far_jump_and_far_return_with_byte_count() {
    for (width, jump, ret) in [
        (Width::Word, &[0xff, 0x2e, 0x20, 0][..], &[0xca, 3, 0][..]),
        (
            Width::Dword,
            &[0x66, 0xff, 0x2e, 0x20, 0][..],
            &[0x66, 0xca, 3, 0][..],
        ),
    ] {
        let mut b = Bench::new(jump);
        b.poke(DATA, 0x20, 0x400, width);
        b.poke(DATA, 0x20 + width.bytes(), 0x500, Width::Word);
        b.done();
        assert_eq!(b.r.seg[Seg::Cs as usize].selector, 0x500);
        assert_eq!(b.r.eip, 0x400);
        assert_eq!(b.r.gpr[gpr::ESP], 0x1000);
        b.code(ret);
        b.poke(STACK, 0x1000, 0x300, width);
        b.poke(STACK, 0x1000 + width.bytes(), 0xbeef_0100, width);
        b.done();
        assert_eq!(b.r.seg[Seg::Cs as usize].selector, CODE);
        assert_eq!(b.r.eip, 0x300);
        assert_eq!(b.r.gpr[gpr::ESP], 0x1003 + 2 * width.bytes());
    }
}

#[test]
fn control_transfer_faults_leave_registers_and_unwritten_slots_alone() {
    for (code, pointer, exception, accesses) in [
        (
            &[0xff, 0x26, 0xff, 0xff][..],
            0x1000,
            Exception::GeneralProtection,
            0,
        ),
        (
            &[0xff, 0x2e, 0xfd, 0xff][..],
            0x1000,
            Exception::GeneralProtection,
            2, // The offset, at an odd address.
        ),
        (
            &[0xff, 0x1e, 0xfd, 0xff][..],
            0x1000,
            Exception::GeneralProtection,
            2, // The offset, at an odd address.
        ),
        (&[0xff, 0x16, 0, 0][..], 1, Exception::Stack, 1),
        (&[0xe8, 0, 0][..], 1, Exception::Stack, 0),
        (
            &[0x66, 0xe8, 0, 0, 1, 0][..],
            0x1000,
            Exception::GeneralProtection,
            0,
        ),
        (&[0x9a, 0, 0, 0, 4][..], 3, Exception::Stack, 0),
        (
            &[0x66, 0x9a, 0, 0, 1, 0, 0, 4][..],
            0x1000,
            Exception::GeneralProtection,
            0,
        ),
        (&[0xc3][..], 0xffff, Exception::Stack, 0),
        (&[0xc2, 1, 0][..], 0xffff, Exception::Stack, 0),
        (&[0xcb][..], 0xfffd, Exception::Stack, 2),
        (&[0xca, 1, 0][..], 0xfffd, Exception::Stack, 2),
    ] {
        let mut b = Bench::new(code);
        b.r.gpr[gpr::ESP] = pointer;
        b.faults(exception);
        assert_eq!(b.ram.accesses, accesses);
    }
    for opcode in [0xc3, 0xcb] {
        let mut b = Bench::new(&[0x66, opcode]);
        b.poke(STACK, 0x1000, 0x1_0000, Width::Dword);
        b.faults(Exception::GeneralProtection);
    }
}

#[test]
fn protected_far_transfers_report_missing_before_any_write() {
    for code in [
        &[0x9a, 0, 3, 0, 4][..],
        &[0xea, 0, 3, 0, 4][..],
        &[0xcb][..],
    ] {
        let mut b = Bench::new(code);
        b.r.cr0 |= CR0_PE;
        let before = b.r;
        assert_eq!(b.step(), Step::Missing);
        assert_eq!(b.r, before);
        assert_eq!(b.peek(STACK, 0xffc, Width::Dword), 0);
    }
}

struct ResetBus;

impl Bus for ResetBus {
    fn read(&mut self, address: u32, word: bool, purpose: Purpose, _: u32) -> Reply {
        assert!(word);
        assert_eq!(purpose, Purpose::Fetch);
        Reply {
            value: match address {
                0xff_fff0 => 0x34ea,
                0xff_fff2 => 0x0012,
                0xff_fff4 => 0xfff0,
                _ => panic!("unexpected fetch at {address:x}"),
            },
            wait: 0,
        }
    }

    fn write(&mut self, _: u32, _: u16, _: bool, _: Purpose, _: u32) -> u32 {
        unreachable!()
    }

    fn port_in(&mut self, _: u32, _: bool, _: u32) -> Reply {
        unreachable!()
    }

    fn port_out(&mut self, _: u32, _: u16, _: bool, _: u32) -> u32 {
        unreachable!()
    }

    fn hold_allowed(&mut self, _: bool, _: u32) {
        unreachable!()
    }

    fn interrupt_acknowledge(&mut self, _: bool, _: u32) -> Reply {
        unreachable!()
    }
}

#[test]
fn far_jump_from_reset_replaces_the_reset_base() {
    let mut registers = Registers::reset();
    assert_eq!(
        step(&mut registers, &mut Port::new(&mut ResetBus)).0,
        Step::Done
    );
    assert_eq!(registers.seg[Seg::Cs as usize].selector, 0xf000);
    assert_eq!(registers.seg[Seg::Cs as usize].base, 0xf0000);
    assert_eq!(registers.eip, 0x1234);
}
