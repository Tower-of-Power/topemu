// SPDX-License-Identifier: MPL-2.0

use super::super::Step;
use super::super::bench::{Bench, STACK};
use super::*;
use crate::access::Fault;
use crate::regs::{CF, CR0_PE, FLAGS_ONES, IF, IOPL};

fn bench(code: &[u8], width: Width, big_stack: bool) -> Bench {
    let mut b = Bench::new(&[]);
    let mut prefixed = [0; 8];
    let start = usize::from(width == Width::Dword);
    prefixed[0] = 0x66;
    prefixed[start..start + code.len()].copy_from_slice(code);
    b.code(&prefixed[..start + code.len()]);
    b.r.seg[Seg::Ss as usize].big = big_stack;
    b
}

#[test]
fn push_pop_register_and_immediates() {
    for width in [Width::Word, Width::Dword] {
        let bytes = width.bytes();
        for big in [false, true] {
            for (code, value) in [
                (&[0x54][..], 0x1000),
                (&[0xff, 0xf0][..], 0x89ab_cdef),
                (&[0x68, 0x34, 0x12, 0x78, 0x56][..], 0x5678_1234),
                (&[0x6a, 0x80][..], 0xffff_ff80),
            ] {
                let mut b = bench(code, width, big);
                b.r.gpr[gpr::EAX] = 0x89ab_cdef;
                b.done();
                assert_eq!(b.r.gpr[gpr::ESP], 0x1000 - bytes);
                assert_eq!(b.peek(STACK, 0x1000 - bytes, width), value & width.mask());
            }
            for code in [
                &[0x58][..],
                &[0x8f, 0xc0][..],
                &[0x5c][..],
                &[0x8f, 0xc4][..],
            ] {
                let mut b = bench(code, width, big);
                b.r.gpr[gpr::EAX] = 0xabcd_0000;
                b.poke(STACK, 0x1000, 0x9876_5432, width);
                b.done();
                if matches!(code, [0x5c] | [0x8f, 0xc4]) {
                    assert_eq!(b.r.gpr[gpr::ESP], 0x9876_5432 & width.mask());
                } else {
                    assert_eq!(
                        b.r.gpr[gpr::EAX],
                        (0xabcd_0000 & !width.mask()) | (0x9876_5432 & width.mask())
                    );
                    assert_eq!(b.r.gpr[gpr::ESP], 0x1000 + bytes);
                }
            }
        }
    }
}

#[test]
fn memory_push_and_pop_use_different_esp_values() {
    for width in [Width::Word, Width::Dword] {
        for big in [false, true] {
            let bytes = width.bytes();
            let mut b = bench(&[0x67, 0xff, 0x34, 0x24], width, big);
            b.poke(STACK, 0x1000, 0x1234_5678, width);
            b.done();
            assert_eq!(
                b.peek(STACK, 0x1000 - bytes, width),
                0x1234_5678 & width.mask()
            );

            // POP [ESP+8], evaluated after incrementing ESP.
            let mut b = bench(&[0x67, 0x8f, 0x44, 0x24, 8], width, big);
            b.poke(STACK, 0x1000, 0x1234_5678, width);
            b.done();
            assert_eq!(
                b.peek(STACK, 0x1008 + bytes, width),
                0x1234_5678 & width.mask()
            );
            assert_eq!(b.peek(STACK, 0x1008, width), 0);
        }
    }
}

#[test]
fn pushes_and_pops_all_segment_opcode_forms() {
    for width in [Width::Word, Width::Dword] {
        let cases: [(Seg, &[u8], &[u8]); 6] = [
            (Seg::Es, &[0x06], &[0x07]),
            (Seg::Cs, &[0x0e], &[]),
            (Seg::Ss, &[0x16], &[0x17]),
            (Seg::Ds, &[0x1e], &[0x1f]),
            (Seg::Fs, &[0x0f, 0xa0], &[0x0f, 0xa1]),
            (Seg::Gs, &[0x0f, 0xa8], &[0x0f, 0xa9]),
        ];
        for (seg, push, pop) in cases {
            let mut b = bench(push, width, false);
            b.r.seg[seg as usize].selector = 0x3456;
            let at = 0x1000 - width.bytes();
            b.poke(STACK, at, u32::MAX, width);
            b.done();
            // Only a word is written, whatever the slot.
            assert_eq!(b.peek(STACK, at, width), 0xffff_3456 & width.mask());

            if !pop.is_empty() {
                let mut b = bench(pop, width, false);
                b.poke(STACK, 0x1000, 0xaaaa_4567, width);
                b.done();
                assert_eq!(b.r.seg[seg as usize].selector, 0x4567);
                assert_eq!(b.r.seg[seg as usize].base, 0x45670);
                assert_eq!(b.r.gpr[gpr::ESP], 0x1000 + width.bytes());
            }
        }
    }
}

#[test]
fn push_wraps_with_a_small_stack_and_uses_full_big_stack_offsets() {
    let mut b = bench(&[0x54], Width::Word, false);
    b.r.gpr[gpr::ESP] = 0xabcd_0000;
    b.done();
    assert_eq!(b.r.gpr[gpr::ESP], 0xabcd_fffe);
    assert_eq!(b.peek(STACK, 0xfffe, Width::Word), 0);

    let mut b = bench(&[0x54], Width::Word, true);
    b.r.seg[Seg::Ss as usize].base = 0;
    b.r.seg[Seg::Ss as usize].limit = 0x1_ffff;
    b.r.gpr[gpr::ESP] = 0x1_0004;
    b.done();
    assert_eq!(b.r.gpr[gpr::ESP], 0x1_0002);
    assert_eq!(b.peek(0, 0x1_0002, Width::Word), 4);
}

#[test]
fn single_push_and_pop_faults_leave_all_registers_untouched() {
    for (code, pointer, exception, accesses) in [
        (&[0x54][..], 1, Exception::Stack, 0),
        (&[0x68, 0x12, 0x34][..], 1, Exception::Stack, 0),
        (&[0x6a, 0xff][..], 1, Exception::Stack, 0),
        (&[0xff, 0x36, 0, 0][..], 1, Exception::Stack, 1),
        (&[0x06][..], 1, Exception::Stack, 0),
        (&[0x58][..], 0xffff, Exception::Stack, 0),
        (&[0x07][..], 0xffff, Exception::Stack, 0),
        (
            &[0x8f, 0x06, 0xff, 0xff][..],
            0x1000,
            Exception::GeneralProtection,
            1,
        ),
        (
            &[0xff, 0x36, 0xff, 0xff][..],
            1,
            Exception::GeneralProtection,
            0,
        ),
        (&[0x8f, 0x06, 0xff, 0xff][..], 0xffff, Exception::Stack, 0),
        (&[0x9c][..], 1, Exception::Stack, 0),
        (&[0x9d][..], 0xffff, Exception::Stack, 0),
    ] {
        for big in [false, true] {
            let mut b = Bench::new(code);
            b.r.seg[Seg::Ss as usize].big = big;
            b.r.gpr[gpr::ESP] = pointer;
            b.faults(exception);
            assert_eq!(b.ram.accesses, accesses);
        }
    }
}

#[test]
fn push_all_pushes_original_pointer_and_pop_all_skips_its_slot() {
    for width in [Width::Word, Width::Dword] {
        let mut b = bench(&[0x60], width, false);
        let saved = [
            0x1234_0001,
            0x1234_0002,
            0x1234_0003,
            0x1234_0004,
            0x1234_1000,
            0x1234_0006,
            0x1234_0007,
            0x1234_0008,
        ];
        b.r.gpr = saved;
        b.done();
        let top = 0x1000 - 8 * width.bytes();
        assert_eq!(b.r.gpr[gpr::ESP], 0x1234_0000 | top);
        for (index, value) in saved.into_iter().rev().enumerate() {
            assert_eq!(
                b.peek(STACK, top + index as u32 * width.bytes(), width),
                value & width.mask()
            );
        }
        b.poke(STACK, top + 3 * width.bytes(), 0xdead_beef, width);
        for (index, value) in b.r.gpr.iter_mut().enumerate() {
            if index != gpr::ESP {
                *value = 0x6789_0000;
            }
        }
        b.code(if width == Width::Word {
            &[0x61]
        } else {
            &[0x66, 0x61]
        });
        b.done();
        let mut expected =
            saved.map(|value| (value & width.mask()) | (0x6789_0000 & !width.mask()));
        // POPAD takes the upper half from the slot, even on a 16-bit stack.
        expected[gpr::ESP] = if width == Width::Word {
            saved[gpr::ESP]
        } else {
            0xdead_1000
        };
        assert_eq!(b.r.gpr, expected);
    }
}

#[test]
fn multiple_stack_slots_can_fault_after_prior_accesses() {
    let mut b = Bench::new(&[0x60]);
    b.r.gpr[gpr::ESP] = 7;
    b.r.gpr[gpr::EDI] = 0x7777;
    b.r.gpr[gpr::ESI] = 0x6666;
    b.faults(Exception::Stack);
    assert_eq!(b.peek(STACK, 0xfff7, Width::Dword), 0x6666_7777);
    assert_eq!(b.ram.accesses, 8); // DI, SI, BP and SP; BX faults.

    let mut b = Bench::new(&[0x61]);
    b.r.gpr[gpr::ESP] = 0xfff1;
    b.poke(STACK, 0xfff1, 0x1111, Width::Word);
    let mut after = b.r;
    after.gpr[gpr::EDI] = 0x1111;
    assert_eq!(b.step(), Step::Fault(Fault::new(Exception::Stack)));
    assert_eq!(b.r, after);
    assert_eq!(b.ram.accesses, 14);
}

#[test]
fn pop_all_checks_the_slot_it_discards() {
    for (width, pointer) in [(Width::Word, 0xfff9), (Width::Dword, 0xfff1)] {
        let mut b = bench(&[0x61], width, false);
        b.r.gpr[gpr::ESP] = pointer;
        b.faults(Exception::Stack);
    }
}

#[test]
fn flags_images_and_privilege() {
    for width in [Width::Word, Width::Dword] {
        let mut b = bench(&[0x9c], width, false);
        b.r.eflags = CF | FLAGS_ONES | RF | VM;
        b.done();
        assert_eq!(
            b.peek(STACK, 0x1000 - width.bytes(), width),
            CF | FLAGS_ONES
        );

        let mut b = bench(&[0x9d], width, false);
        b.r.eflags = RF | VM | FLAGS_ONES;
        b.poke(STACK, 0x1000, CF | IF | IOPL, width);
        b.done();
        assert_eq!(b.r.eflags, CF | IF | IOPL | RF | VM | FLAGS_ONES);

        let mut b = bench(&[0x9d], width, false);
        b.r.cr0 |= CR0_PE;
        b.r.level = 3;
        b.poke(STACK, 0x1000, CF | IF | IOPL, width);
        b.done();
        assert_eq!(b.r.eflags, CF | FLAGS_ONES);

        for opcode in [0x9c, 0x9d] {
            let mut b = bench(&[opcode], width, false);
            b.r.cr0 |= CR0_PE;
            b.r.eflags |= VM;
            b.faults(Exception::GeneralProtection);
            assert_eq!(b.ram.accesses, 0);
        }
    }
}

#[test]
fn enter_copies_frames_and_leave_restores_the_caller() {
    for width in [Width::Word, Width::Dword] {
        for big in [false, true] {
            let mut b = bench(&[0xc8, 8, 0, 0x22], width, big);
            let bytes = width.bytes();
            let frame = 0x1000 - bytes;
            let high = if big { 0 } else { 0xabcd_0000 };
            b.r.gpr[gpr::ESP] |= high;
            b.r.gpr[gpr::EBP] = high | 0x1200;
            b.poke(STACK, 0x1200 - bytes, 0x7654_3210, width);
            b.done();
            assert_eq!(b.peek(STACK, frame, width), (high | 0x1200) & width.mask());
            assert_eq!(
                b.peek(STACK, frame - bytes, width),
                0x7654_3210 & width.mask()
            );
            assert_eq!(
                b.peek(STACK, frame - 2 * bytes, width),
                (high | frame) & width.mask()
            );
            assert_eq!(b.r.gpr[gpr::EBP], high | frame);
            assert_eq!(b.r.gpr[gpr::ESP], high | (frame - 2 * bytes - 8));
            b.code(if width == Width::Word {
                &[0xc9]
            } else {
                &[0x66, 0xc9]
            });
            b.done();
            assert_eq!(b.r.gpr[gpr::EBP], high | 0x1200);
            assert_eq!(b.r.gpr[gpr::ESP], high | 0x1000);
        }
    }
}

#[test]
fn enter_faults_on_old_frame_or_final_allocation_and_leave_checks_frame() {
    let mut b = Bench::new(&[0xc8, 0, 0, 2]);
    b.r.gpr[gpr::EBP] = 1;
    b.faults(Exception::Stack);
    assert_eq!(b.peek(STACK, 0xffe, Width::Word), 1);

    let mut b = Bench::new(&[0xc8, 0, 0x10, 0x20]);
    b.r.seg[Seg::Ss as usize].limit = 0x1fff;
    b.r.gpr[gpr::EBP] = 0x5555;
    b.faults(Exception::Stack);
    assert_eq!(b.peek(STACK, 0xffe, Width::Word), 0x5555);

    let mut b = Bench::new(&[0xc9]);
    b.r.gpr[gpr::EBP] = 0xabcd_ffff;
    b.faults(Exception::Stack);
}

#[test]
fn all_registers_on_a_big_stack_above_64_kib() {
    let big = |opcode: u8, pointer: u32, limit: u32| {
        let mut b = bench(&[opcode], Width::Word, true);
        let stack = &mut b.r.seg[Seg::Ss as usize];
        (stack.base, stack.limit) = (0, limit);
        b.r.gpr = [1, 2, 3, 4, pointer, 6, 7, 8];
        b
    };
    let mut b = big(0x60, 0x1_0010, 0x1_ffff);
    b.done();
    assert_eq!(b.r.gpr[gpr::ESP], 0x1_0000);
    let slots = [8, 7, 6, 0x10, 4, 3, 2, 1];
    for (at, value) in (0x1_0000..).step_by(2).zip(slots) {
        assert_eq!(b.peek(0, at, Width::Word), value);
    }
    b.r.gpr = [0, 0, 0, 0, 0x1_0000, 0, 0, 0];
    b.code(&[0x61]);
    b.done();
    assert_eq!(b.r.gpr, [1, 2, 3, 4, 0x1_0010, 6, 7, 8]);

    // The limit cuts off the fifth slot.
    let mut b = big(0x60, 0x1_0010, 0x1_0007);
    b.faults(Exception::Stack);
    assert_eq!(b.peek(0, 0x1_0000, Width::Dword), 0x0007_0008);
    assert_eq!(b.ram.accesses, 4);
    let mut b = big(0x61, 0x1_0000, 0x1_0007);
    assert_eq!(b.step(), Step::Fault(Fault::new(Exception::Stack)));
    assert_eq!(b.r.gpr, [1, 2, 3, 4, 0x1_0000, 0, 0, 0]);
    assert_eq!(b.ram.accesses, 4);
}
