// SPDX-License-Identifier: MPL-2.0

use super::super::bench::{Bench, DATA, EXTRA, STACK, START, TSS};
use super::super::{Step, step};
use super::*;
use crate::access::Port;
use crate::bus::{Purpose, Reply};
use crate::cpu::Cpu;
use crate::exception::Exception;
use crate::regs::{CR0_PE, IF, IOPL, VM};
use top_x86::{AF, CF, OF, PF, SF};

const STRINGS: [u8; 7] = [0xa4, 0xa6, 0xaa, 0xac, 0xae, 0x6c, 0x6e];
const WIDTHS: [Width; 3] = [Width::Byte, Width::Word, Width::Dword];
const PORT: usize = 0x1234;
const PORT_BYTES: [u8; 4] = [0x78, 0x56, 0x34, 0x12];
const ACC: u32 = 0x7654_3201;

#[test]
fn string_elements_at_each_size_and_direction() {
    for opcode in STRINGS {
        for width in WIDTHS {
            for address32 in [false, true] {
                for backwards in [false, true] {
                    check_element(opcode, width, address32, backwards);
                }
            }
        }
    }
}

fn check_element(opcode: u8, width: Width, address32: bool, backwards: bool) {
    let mut code = [0; 3];
    let mut length = 0;
    for (enabled, prefix) in [(address32, 0x67), (width == Width::Dword, 0x66)] {
        if enabled {
            code[length] = prefix;
            length += 1;
        }
    }
    code[length] = opcode | u8::from(width != Width::Byte);
    let mut b = Bench::new(&code[..=length]);

    let (si, di, source_upper, dest_upper) = if address32 {
        b.r.seg[Seg::Ds as usize].limit = 0x1_ffff;
        b.r.seg[Seg::Es as usize].limit = 0x1_ffff;
        (0x1_0010, 0x1_0020, 0, 0)
    } else {
        (0x0010, 0x0020, 0x1234_0000, 0x5678_0000)
    };
    let initial_flags = b.r.eflags | IF | OF | ZF | if backwards { DF } else { 0 };
    b.r.eflags = initial_flags;
    b.r.gpr[gpr::ESI] = source_upper | si;
    b.r.gpr[gpr::EDI] = dest_upper | di;
    b.r.gpr[gpr::ECX] = 0x9876_0003;
    b.r.gpr[gpr::EAX] = ACC;
    b.r.gpr[gpr::EDX] = 0x4321_1234;

    let source = if opcode == 0xa6 { ACC } else { 0x1234_5678 };
    let destination = (ACC + 1) & width.mask();
    b.poke(DATA, si, source, width);
    b.poke(EXTRA, di, destination, width);
    b.ram.ports[PORT..PORT + 4].copy_from_slice(&PORT_BYTES);

    b.done();

    let delta = if backwards {
        width.bytes().wrapping_neg()
    } else {
        width.bytes()
    };
    let source_after = match opcode {
        0xa4 | 0xa6 | 0xac | 0x6e => si.wrapping_add(delta),
        _ => si,
    };
    let dest_after = match opcode {
        0xa4 | 0xa6 | 0xaa | 0xae | 0x6c => di.wrapping_add(delta),
        _ => di,
    };
    assert_eq!(b.r.gpr[gpr::ESI], source_upper | source_after);
    assert_eq!(b.r.gpr[gpr::EDI], dest_upper | dest_after);
    assert_eq!(b.r.gpr[gpr::ECX], 0x9876_0003);
    assert_eq!(b.r.gpr[gpr::EDX], 0x4321_1234);
    assert_eq!(b.r.eip, START + length as u32 + 1);

    let expected_destination = match opcode {
        0xa4 | 0x6c => 0x1234_5678 & width.mask(),
        0xaa => ACC & width.mask(),
        _ => destination,
    };
    assert_eq!(b.peek(EXTRA, di, width), expected_destination);
    assert_eq!(b.peek(DATA, si, width), source & width.mask());
    let expected_acc = if opcode == 0xac {
        (ACC & !width.mask()) | (source & width.mask())
    } else {
        ACC
    };
    assert_eq!(b.r.gpr[gpr::EAX], expected_acc);

    let expected_flags = if matches!(opcode, 0xa6 | 0xae) {
        (initial_flags & !(OF | ZF)) | CF | AF | PF | SF
    } else {
        initial_flags
    };
    assert_eq!(b.r.eflags, expected_flags);
    assert_eq!(&b.ram.ports[PORT..PORT + 4], &PORT_BYTES);
    let cycles = if width == Width::Dword { 2 } else { 1 };
    let operands = if matches!(opcode, 0xaa | 0xac | 0xae) {
        1
    } else {
        2
    };
    assert_eq!(b.ram.accesses, cycles * operands);
}

#[test]
fn outs_writes_only_the_port_operand() {
    for width in WIDTHS {
        let code: &[u8] = match width {
            Width::Byte => &[0x6e],
            Width::Word => &[0x6f],
            Width::Dword => &[0x66, 0x6f],
        };
        let mut b = Bench::new(code);
        b.r.gpr[gpr::EDX] = PORT as u32;
        b.poke(DATA, 0, 0x1234_5678, width);
        b.ram.ports[PORT - 1..PORT + 5].fill(0xcc);

        b.done();

        let count = width.bytes() as usize;
        assert_eq!(&b.ram.ports[PORT..PORT + count], &PORT_BYTES[..count]);
        assert_eq!(b.ram.ports[PORT - 1], 0xcc);
        assert!(
            b.ram.ports[PORT + count..PORT + 5]
                .iter()
                .all(|&byte| byte == 0xcc)
        );
    }
}

#[test]
fn scalar_io_at_each_width_with_immediate_and_dx() {
    for (input_code, output_code, port) in [(0xe4, 0xe6, 0x00fe), (0xec, 0xee, PORT)] {
        for width in WIDTHS {
            for (opcode, input) in [(input_code, true), (output_code, false)] {
                let mut code = [0xf3, 0x66, 0, 0];
                let op_at = if width == Width::Dword { 2 } else { 1 };
                code[op_at] = opcode | u8::from(width != Width::Byte);
                let length = if port == 0x00fe {
                    code[op_at + 1] = 0xfe;
                    op_at + 2
                } else {
                    op_at + 1
                };
                let mut b = Bench::new(&code[..length]);
                b.r.gpr[gpr::EDX] = 0xabcd_1234;
                b.r.gpr[gpr::EAX] = if input { ACC } else { 0x1234_5678 };
                b.r.eflags |= DF | IF | CF;
                let before = b.r;
                if input {
                    b.ram.ports[port..port + 4].copy_from_slice(&PORT_BYTES);
                } else {
                    b.ram.ports[port..port + 4].fill(0xcc);
                }

                b.done();

                let mut expected = before;
                expected.eip += length as u32;
                if input {
                    expected.gpr[gpr::EAX] = match width {
                        Width::Byte => 0x7654_3278,
                        Width::Word => 0x7654_5678,
                        Width::Dword => 0x1234_5678,
                    };
                }
                assert_eq!(b.r, expected);
                let count = width.bytes() as usize;
                assert_eq!(&b.ram.ports[port..port + count], &PORT_BYTES[..count]);
                if !input {
                    assert!(
                        b.ram.ports[port + count..port + 4]
                            .iter()
                            .all(|&byte| byte == 0xcc)
                    );
                }
                assert_eq!(b.ram.accesses, if width == Width::Dword { 2 } else { 1 });
            }
        }
    }
}

#[test]
fn addresses_wrap_in_both_directions() {
    for (start, backwards, expected) in [(0xfffe, false, 0), (0, true, 0xfffe)] {
        let mut b = Bench::new(&[0xa5]);
        b.r.gpr[gpr::ESI] = 0x1234_0000 | start;
        b.r.gpr[gpr::EDI] = 0x5678_0000 | start;
        if backwards {
            b.r.eflags |= DF;
        }
        b.poke(DATA, start, 0x4321, Width::Word);
        b.done();
        assert_eq!(b.r.gpr[gpr::ESI], 0x1234_0000 | expected);
        assert_eq!(b.r.gpr[gpr::EDI], 0x5678_0000 | expected);
        assert_eq!(b.peek(EXTRA, start, Width::Word), 0x4321);
    }
}

#[test]
fn segment_override_only_redirects_string_sources() {
    let mut b = Bench::new(&[0x36, 0xa5, 0x36, 0xaa, 0x36, 0x6f]);
    b.r.gpr[gpr::EDX] = PORT as u32;
    b.r.gpr[gpr::EAX] = 0x11;
    b.poke(DATA, 0, 0x9876, Width::Word);
    b.poke(STACK, 0, 0x4321, Width::Word);
    b.poke(STACK, 2, 0xabcd, Width::Word);

    b.done();
    assert_eq!(b.peek(EXTRA, 0, Width::Word), 0x4321);
    b.done();
    assert_eq!(b.peek(EXTRA, 2, Width::Byte), 0x11);
    assert_eq!(b.peek(STACK, 2, Width::Word), 0xabcd);
    b.done();
    assert_eq!(&b.ram.ports[PORT..PORT + 2], &[0xcd, 0xab]);
}

#[test]
fn segment_override_leaves_string_destinations_in_es() {
    // SS: SCASB, SS: INSB and SS: CMPSB.
    for opcode in [0xae, 0x6c, 0xa6] {
        let mut b = Bench::new(&[0x36, opcode]);
        b.r.gpr[gpr::EDX] = PORT as u32;
        b.r.gpr[gpr::EAX] = 0x55;
        b.ram.ports[PORT] = 0x77;
        b.poke(EXTRA, 0, 0x55, Width::Byte);
        // The source of CMPS; for the others a value that must not count.
        let other = if opcode == 0xa6 { 0x55 } else { 0x11 };
        b.poke(STACK, 0, other, Width::Byte);
        b.done();
        assert_eq!(b.peek(STACK, 0, Width::Byte), other);
        if opcode == 0x6c {
            assert_eq!(b.peek(EXTRA, 0, Width::Byte), 0x77);
        } else {
            assert!(b.r.flag(ZF));
        }
    }
}

#[test]
fn movs_and_cmps_read_before_their_other_operand_faults() {
    for (opcode, source_fault) in [
        (0xa5, false),
        (0xa7, false),
        (0xa7, true),
        (0xab, false),
        (0xad, true),
        (0xaf, false),
        (0x6d, false),
        (0x6f, true),
    ] {
        let mut b = Bench::new(&[0xf3, opcode]);
        b.r.gpr[gpr::ECX] = 3;
        let index = if source_fault { gpr::ESI } else { gpr::EDI };
        b.r.gpr[index] = 0xffff;
        b.faults(Exception::GeneralProtection);
        let reads = opcode == 0xa5 || (opcode == 0xa7 && source_fault);
        assert_eq!(b.ram.accesses, usize::from(reads));
    }
}

#[test]
fn movs_checks_its_source_first_and_cmps_its_destination() {
    let general = Exception::GeneralProtection;
    for (opcode, exception) in [(0xa5, Exception::Stack), (0xa7, general)] {
        let mut b = Bench::new(&[0x36, opcode]);
        b.r.gpr[gpr::ESI] = 0xffff;
        b.r.gpr[gpr::EDI] = 0xffff;
        b.faults(exception);
        assert_eq!(b.ram.accesses, 0);
    }
}

#[test]
fn destination_writes_require_writable_es() {
    for opcode in [0xa4, 0xaa, 0x6c] {
        let mut b = Bench::new(&[opcode]);
        b.r.seg[Seg::Es as usize].access &= !2;
        b.faults(Exception::GeneralProtection);
        assert_eq!(b.ram.accesses, usize::from(opcode == 0xa4));
    }
}

#[test]
fn reads_need_no_writable_segment() {
    for opcode in STRINGS {
        let mut b = Bench::new(&[opcode]);
        b.r.seg[Seg::Ds as usize].access &= !2;
        if matches!(opcode, 0xa6 | 0xae) {
            b.r.seg[Seg::Es as usize].access &= !2;
        }
        b.done();
    }
}

#[test]
fn cmps_reads_its_destination_first() {
    /// Addresses of the data reads, in order.
    struct Order([u32; 2], usize);
    impl Bus for Order {
        fn read(&mut self, address: u32, _: bool, purpose: Purpose, _: u32) -> Reply {
            if purpose == Purpose::Data {
                self.0[self.1] = address;
                self.1 += 1;
            }
            // CMPSB, twice in a word.
            Reply {
                value: 0xa6a6,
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
        fn hold_allowed(&mut self, _: bool, _: u32) {}
        fn interrupt_acknowledge(&mut self, _: bool, _: u32) -> Reply {
            unreachable!()
        }
    }
    let mut r = Bench::new(&[]).r;
    r.gpr[gpr::ESI] = 0x10;
    r.gpr[gpr::EDI] = 0x20;
    let mut order = Order([0; 2], 0);
    assert_eq!(
        step(
            &mut r,
            &mut crate::translate::Tlb::new(),
            &mut Port::new(&mut order)
        )
        .0,
        Step::Done
    );
    let address = |segment: u16, offset| (u32::from(segment) << 4) + offset;
    assert_eq!(order.0, [address(EXTRA, 0x20), address(DATA, 0x10)]);
}

#[test]
fn repeated_port_strings_do_one_element_per_step() {
    for (opcode, input) in [(0x6c, true), (0x6e, false)] {
        let mut b = Bench::new(&[0xf3, opcode]);
        b.r.gpr[gpr::ECX] = 0x9876_0003;
        b.r.gpr[gpr::EDX] = PORT as u32;
        b.poke(DATA, 0, 0x0033_2211, Width::Dword);
        for (step, value) in [(1, 0x11), (2, 0x22), (3, 0x33)] {
            if input {
                b.ram.ports[PORT] = value;
            }
            b.done();
            assert_eq!(b.r.eip, if step < 3 { START } else { START + 2 });
            assert_eq!(b.r.gpr[gpr::ECX], 0x9876_0003 - step);
            let index = if input { gpr::EDI } else { gpr::ESI };
            assert_eq!(b.r.gpr[index], step);
            assert_eq!(b.ram.accesses, step as usize * 2);
            if input {
                let stored = b.peek(EXTRA, step - 1, Width::Byte);
                assert_eq!(stored, u32::from(value));
            } else {
                assert_eq!(b.ram.ports[PORT], value);
            }
        }
    }
}

#[test]
fn repeat_movs_commits_one_element_per_step() {
    for (prefix, count) in [(0xf3, 0), (0xf3, 1), (0xf3, 3), (0xf2, 3)] {
        let mut b = Bench::new(&[prefix, 0xa4]);
        let flags = b.r.eflags | IF | ZF;
        b.r.eflags = flags;
        b.r.gpr[gpr::ESI] = 0x1234_0010;
        b.r.gpr[gpr::EDI] = 0x5678_0020;
        b.r.gpr[gpr::ECX] = 0x9876_0000 | count;
        b.poke(DATA, 0x10, 0x0033_2211, Width::Dword);

        for step in 1..=count.max(1) {
            b.done();
            let moved = step.min(count);
            assert_eq!(b.r.eip, if step < count { START } else { START + 2 });
            assert_eq!(b.r.gpr[gpr::ESI], 0x1234_0010 + moved);
            assert_eq!(b.r.gpr[gpr::EDI], 0x5678_0020 + moved);
            assert_eq!(b.r.gpr[gpr::ECX], 0x9876_0000 + count - moved);
            assert_eq!(b.r.eflags, flags);
            assert_eq!(b.ram.accesses, moved as usize * 2);
            let expected = [0, 0x11, 0x2211, 0x33_2211][moved as usize];
            assert_eq!(b.peek(EXTRA, 0x20, Width::Dword), expected);
        }
    }
}

#[test]
fn address_override_uses_full_repeat_count() {
    let mut b = Bench::new(&[0xf3, 0x67, 0xaa]);
    b.r.gpr[gpr::ECX] = 0x1_0000;
    b.r.gpr[gpr::EAX] = 0x54;
    b.done();
    assert_eq!(b.r.eip, START);
    assert_eq!(b.r.gpr[gpr::ECX], 0xffff);
    assert_eq!(b.r.gpr[gpr::EDI], 1);
    assert_eq!(b.peek(EXTRA, 0, Width::Byte), 0x54);
}

#[test]
fn comparison_repeats_stop_on_count_or_zero_flag() {
    for opcode in [0xa6, 0xae] {
        for (prefix, continuing_value, stopping_value) in [(0xf3, 1, 2), (0xf2, 2, 1)] {
            for ends_by_count in [false, true] {
                let count = if ends_by_count { 2 } else { 3 };
                let mut b = Bench::new(&[0x26, prefix, opcode]);
                b.r.gpr[gpr::ECX] = 0xabcd_0000 | count;
                b.r.gpr[gpr::ESI] = 0x1234_0010;
                b.r.gpr[gpr::EDI] = 0x5678_0020;
                b.r.gpr[gpr::EAX] = 1;
                // Start with the opposite ZF to verify each test uses the new flags.
                if prefix == 0xf2 {
                    b.r.eflags |= ZF;
                }
                b.poke(EXTRA, 0x10, 0x0101, Width::Word);
                b.poke(EXTRA, 0x20, continuing_value, Width::Byte);
                let second_value = if ends_by_count {
                    continuing_value
                } else {
                    stopping_value
                };
                b.poke(EXTRA, 0x21, second_value, Width::Byte);

                for (step, value) in [(1, continuing_value), (2, second_value)] {
                    b.done();
                    assert_eq!(b.r.eip, if step == 1 { START } else { START + 3 });
                    assert_eq!(b.r.gpr[gpr::ECX], 0xabcd_0000 + count - step);
                    assert_eq!(b.r.gpr[gpr::EDI], 0x5678_0020 + step);
                    let source_steps = if opcode == 0xa6 { step } else { 0 };
                    assert_eq!(b.r.gpr[gpr::ESI], 0x1234_0010 + source_steps);
                    let flags = if value == 1 {
                        ZF | PF
                    } else {
                        CF | AF | SF | PF
                    };
                    assert_eq!(b.r.eflags, 2 | flags);
                }
            }
        }
    }
}

#[test]
fn repeat_movs_restarts_at_the_faulting_element() {
    let mut b = Bench::new(&[0x3e, 0xf3, 0xa5]);
    b.r.gpr[gpr::ECX] = 0x9876_0003;
    b.r.gpr[gpr::EDI] = 0x5678_fffb;
    for (offset, value) in [(0, 0x1234), (2, 0x5678), (4, 0x9abc)] {
        b.poke(DATA, offset, value, Width::Word);
    }

    for (step, value) in [(1, 0x1234), (2, 0x5678)] {
        b.done();
        assert_eq!(b.r.eip, START);
        assert_eq!(b.r.gpr[gpr::ESI], step * 2);
        assert_eq!(b.r.gpr[gpr::EDI], 0x5678_fffb + step * 2);
        assert_eq!(b.r.gpr[gpr::ECX], 0x9876_0003 - step);
        assert_eq!(b.peek(EXTRA, 0xfff9 + step * 2, Width::Word), value);
    }
    let accesses = b.ram.accesses;
    b.faults(Exception::GeneralProtection);
    assert_eq!(b.ram.accesses, accesses + 1); // The source.
    assert_eq!(b.peek(EXTRA, 0xfffb, Width::Dword), 0x5678_1234);

    b.r.gpr[gpr::EDI] = 0x5678_0020;
    b.done();
    assert_eq!(b.r.eip, START + 3);
    assert_eq!(b.r.gpr[gpr::ECX], 0x9876_0000);
    assert_eq!(b.r.gpr[gpr::ESI], 6);
    assert_eq!(b.r.gpr[gpr::EDI], 0x5678_0022);
    assert_eq!(b.peek(EXTRA, 0x20, Width::Word), 0x9abc);
    assert_eq!(b.peek(EXTRA, 0xfffb, Width::Dword), 0x5678_1234);
}

#[test]
fn repeat_compare_fault_keeps_the_last_elements_flags() {
    let mut b = Bench::new(&[0xf2, 0xaf]);
    b.r.gpr[gpr::ECX] = 2;
    b.r.gpr[gpr::EDI] = 0xfffd;
    b.r.eflags |= OF | ZF;
    b.poke(EXTRA, 0xfffd, 1, Width::Word);
    b.done();
    assert_eq!(b.r.eflags, 2 | CF | AF | SF | PF);
    assert_eq!(b.r.eip, START);
    assert_eq!(b.r.gpr[gpr::ECX], 1);
    b.faults(Exception::GeneralProtection);
}

#[test]
fn overlapping_upward_movs_rereads_written_bytes() {
    let mut b = Bench::new(&[0xf3, 0xa4]);
    b.r.load_real(Seg::Es, DATA);
    b.r.gpr[gpr::EDI] = 1;
    b.r.gpr[gpr::ECX] = 3;
    b.poke(DATA, 0, 0x4433_2211, Width::Dword);
    for expected in [0x4433_1111, 0x4411_1111, 0x1111_1111] {
        b.done();
        assert_eq!(b.peek(DATA, 0, Width::Dword), expected);
    }
    assert_eq!(b.r.eip, START + 2);
}

#[test]
fn port_permission_applies_to_scalar_and_string_io() {
    for code in [
        [0xe4, 0x34],
        [0xe6, 0x34],
        [0xec, 0],
        [0xee, 0],
        [0xf3, 0x6c],
        [0xf3, 0x6e],
    ] {
        let mut b = Bench::new(&code);
        b.r.cr0 |= CR0_PE;
        b.r.level = 3;
        b.r.gpr[gpr::ECX] = 1;
        b.r.gpr[gpr::EDX] = PORT as u32;
        // Without a task state segment no port is open.
        b.faults(Exception::GeneralProtection);
        b.r.eflags |= IOPL | VM;
        b.faults(Exception::GeneralProtection);
        assert_eq!(b.ram.accesses, 0);

        b.r.eflags &= !VM;
        b.done();
        let string = code[0] == 0xf3;
        assert_eq!(b.ram.accesses, if string { 2 } else { 1 });
        assert_eq!(b.r.gpr[gpr::ECX], u32::from(!string));
    }
}

#[test]
fn zero_count_skips_port_permission_and_invalid_memory() {
    for opcode in [0x6d, 0x6f] {
        let mut b = Bench::new(&[0xf3, opcode]);
        b.r.cr0 |= CR0_PE;
        b.r.level = 3;
        b.r.gpr[gpr::ECX] = 0x1234_0000;
        b.r.gpr[gpr::ESI] = 0xffff;
        b.r.gpr[gpr::EDI] = 0xffff;
        let mut expected = b.r;
        expected.eip += 2;
        b.done();
        assert_eq!(b.r, expected);
        assert_eq!(b.ram.accesses, 0);
    }
}

/// Code at level 3 with `IOPL` 0 and a port bitmap of `bytes` bytes at 68h, all
/// clear, at the end of a 386 task state segment.
fn mapped(code: &[u8], port: u16, bytes: u32) -> Bench {
    let mut b = Bench::protected(code, 3);
    b.task_stack(true, 0, 0x30);
    b.poke(0, TSS + 0x66, 0x68, Width::Word);
    b.r.tr.limit = 0x67 + bytes;
    b.r.gpr[gpr::EDX] = port.into();
    b.ram.accesses = 0;
    b
}

const IN_BYTE: &[u8] = &[0xec];
const IN_WORD: &[u8] = &[0xed];
const IN_DWORD: &[u8] = &[0x66, 0xed];

#[test]
fn every_bit_of_the_operand_counts() {
    for mode in [0, VM, VM | IOPL] {
        for (code, count) in [(IN_BYTE, 1), (IN_WORD, 2), (IN_DWORD, 4)] {
            for port in 0x40..0x48 {
                for bit in 0x3f..0x4d_u32 {
                    let mut b = mapped(code, port, 0x20);
                    b.r.eflags |= mode;
                    b.poke(0, TSS + 0x68 + bit / 8, 1 << (bit % 8), Width::Byte);
                    let port = u32::from(port);
                    if (port..port + count).contains(&bit) {
                        b.faults(Exception::GeneralProtection);
                        // The offset of the map and one word of it.
                        assert_eq!(b.ram.accesses, 2);
                    } else {
                        b.done();
                    }
                }
            }
        }
    }
}

#[test]
fn the_port_bitmap_ends_with_the_task_state_segment() {
    // Ten bytes: the map of ports 0 to 47h and the byte of ones.
    for port in [0x00, 0x40, 0x47, 0x48] {
        let mut b = mapped(IN_BYTE, port, 10);
        b.poke(0, TSS + 0x68 + 9, 0xff, Width::Byte);
        if port < 0x48 {
            b.done();
        } else {
            b.faults(Exception::GeneralProtection);
        }
    }
    // Without the ones the last byte is refused all the same (U-4734).
    for (port, open) in [
        (0x00, true),
        (0x47, true),
        (0x48, false),
        (0x4f, false),
        (0x50, false),
        (0xffff, false),
    ] {
        let mut b = mapped(IN_BYTE, port, 10);
        if open {
            b.done();
        } else {
            b.faults(Exception::GeneralProtection);
        }
    }
    // The byte of ones refuses an operand that begins on the last port.
    let mut b = mapped(IN_WORD, 0x47, 10);
    b.poke(0, TSS + 0x68 + 9, 0xff, Width::Byte);
    b.faults(Exception::GeneralProtection);
    // The whole port space, and an operand that leaves it.
    let mut b = mapped(IN_BYTE, 0xffff, 0x2001);
    b.done();
    let mut b = mapped(IN_WORD, 0xffff, 0x2001);
    b.poke(0, TSS + 0x68 + 0x2000, 0xff, Width::Byte);
    b.faults(Exception::GeneralProtection);
}

#[test]
fn a_task_without_a_port_bitmap_opens_no_port() {
    // The map begins at the limit or behind it.
    for base in [0x67, 0x68, 0xffff] {
        let mut b = mapped(IN_BYTE, 0, 0);
        b.poke(0, TSS + 0x66, base, Width::Word);
        b.faults(Exception::GeneralProtection);
    }
    // The segment ends before the offset of the map.
    let mut b = mapped(IN_BYTE, 0, 0);
    b.r.tr.limit = 0x66;
    b.faults(Exception::GeneralProtection);
    assert_eq!(b.ram.accesses, 0);
    // The 286 format.
    let mut b = mapped(IN_BYTE, 0, 0x20);
    b.r.tr.access = 0x83;
    b.faults(Exception::GeneralProtection);
    assert_eq!(b.ram.accesses, 0);
}

#[test]
fn clocks_of_a_port_that_the_bitmap_opens() {
    for (code, open, mapped_clocks) in [
        (&[0xe4, 0x40][..], 6, 26),
        (&[0xec], 7, 27),
        (&[0xe6, 0x40], 4, 24),
        (&[0xee], 5, 25),
        // INSB and OUTSB, alone and for one element.
        (&[0x6c], 9, 29),
        (&[0x6e], 8, 28),
        (&[0xf3, 0x6c], 13, 33),
        (&[0xf3, 0x6e], 11, 31),
    ] {
        for (flags, clocks) in [(0, mapped_clocks), (IOPL, open), (VM | IOPL, mapped_clocks)] {
            let mut b = mapped(code, 0x40, 0x20);
            b.r.eflags |= flags;
            b.r.gpr[gpr::ECX] = 1;
            assert_eq!(b.clocks(), clocks, "{code:x?} {flags:x}");
        }
    }
}

#[test]
fn a_repeated_port_string_pays_for_the_bitmap_once() {
    // REP INSB: 27+6n clocks, of which the first element takes its 8 of bus
    // cycles.
    let mut b = mapped(&[0xf3, 0x6c], 0x40, 0x20);
    b.r.gpr[gpr::ECX] = 3;
    let mut cpu = Cpu::reset();
    cpu.registers = b.r;
    cpu.warm(&mut b.ram);
    let clocks = [(); 3].map(|()| {
        let mut port = Port::new(&mut b.ram);
        cpu.step(&mut port, false);
        port.clock()
    });
    assert_eq!((clocks[0], clocks.iter().sum::<u32>()), (8, 27 + 3 * 6));
}

#[test]
fn an_odd_word_input_has_one_star() {
    // INSW from port 41h to ES:[101h], then with the bitmap.
    for (flags, clocks) in [(IOPL, 9 + 2), (0, 29 + 4)] {
        let mut b = mapped(&[0x6d], 0x41, 0x20);
        b.r.eflags |= flags;
        b.r.gpr[gpr::EDI] = 0x101;
        assert_eq!(b.clocks(), clocks);
    }
}
