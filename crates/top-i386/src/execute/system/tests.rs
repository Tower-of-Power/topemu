// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::execute::bench::{Bench, CODE, DATA};
use crate::regs::{CF, DR7_GD, FLAGS_ONES, SF, Seg, VM, gpr};

const GENERAL: Exception = Exception::GeneralProtection;
/// Register form of `ModRM` with `AX` as the operand.
const AX: u8 = 0xc0;

/// `0F 00 /field` on `AX`.
fn group(field: u8, selector: u16, level: u8) -> Bench {
    let mut b = Bench::protected(&[0x0f, 0x00, AX | field << 3], level);
    b.r.gpr[gpr::EAX] = 0xabcd_0000 | u32::from(selector);
    b
}

#[test]
fn only_protected_mode_has_the_selector_instructions() {
    let memory = |b: &mut Bench| {
        b.faults(Exception::InvalidOpcode);
        assert_eq!(b.ram.accesses, 0);
    };
    for code in [
        // ARPL, LAR and LSL with the operand at offset FFFFh.
        [0x63, 0x06, 0xff, 0xff, 0x90],
        [0x0f, 0x02, 0x06, 0xff, 0xff],
        [0x0f, 0x03, 0x06, 0xff, 0xff],
        // SLDT, STR, LLDT, LTR, VERR, VERW.
        [0x0f, 0x00, 0x06, 0xff, 0xff],
        [0x0f, 0x00, 0x0e, 0xff, 0xff],
        [0x0f, 0x00, 0x16, 0xff, 0xff],
        [0x0f, 0x00, 0x1e, 0xff, 0xff],
        [0x0f, 0x00, 0x26, 0xff, 0xff],
        [0x0f, 0x00, 0x2e, 0xff, 0xff],
    ] {
        memory(&mut Bench::new(&code));
        let mut b = Bench::protected(&code, 3);
        b.r.eflags |= VM;
        memory(&mut b);
        // Protected mode gets as far as the operand.
        Bench::protected(&code, 0).faults(GENERAL);
    }
}

#[test]
fn privileged_instructions_need_level_0() {
    for code in [
        // Through SS and past the limit: exception 12 if it came first.
        &[0x36, 0x0f, 0x01, 0x16, 0xff, 0xff][..],
        &[0x36, 0x0f, 0x01, 0x1e, 0xff, 0xff][..],
        &[0x36, 0x0f, 0x01, 0x36, 0xff, 0xff][..],
        &[0x36, 0x0f, 0x00, 0x16, 0xff, 0xff][..],
        &[0x36, 0x0f, 0x00, 0x1e, 0xff, 0xff][..],
        &[0x0f, 0x01, 0xf0][..],
        &[0x0f, 0x00, 0xd0][..],
        &[0x0f, 0x00, 0xd8][..],
        &[0x0f, 0x06][..],
        &[0x0f, 0x20, 0xc0][..],
        &[0x0f, 0x22, 0xd8][..],
    ] {
        for level in 1..4 {
            let mut b = Bench::protected(code, level);
            b.r.gpr[gpr::EAX] = 0x20;
            b.faults(GENERAL);
            assert_eq!(b.ram.accesses, 0);
        }
    }
    // SGDT, SMSW, SLDT and STR work at every level.
    for code in [
        &[0x0f, 0x01, 0x06, 0, 0][..],
        &[0x0f, 0x01, 0xe0][..],
        &[0x0f, 0x00, 0xc0][..],
        &[0x0f, 0x00, 0xc8][..],
    ] {
        Bench::protected(code, 3).done();
    }
}

#[test]
fn table_registers_load_24_or_32_bits_and_store_32() {
    for (field, other) in [(0x16, 0x06), (0x1e, 0x0e)] {
        for (prefix, base) in [(0x90, 0x0034_5678), (0x66, 0x1234_5678)] {
            let mut b = Bench::new(&[prefix, 0x0f, 0x01, field, 0x10, 0]);
            if prefix == 0x90 {
                b.done();
            }
            b.poke(DATA, 0x10, 0x03ff, Width::Word);
            b.poke(DATA, 0x12, 0x1234_5678, Width::Dword);
            let (gdtr, idtr) = (b.r.gdtr, b.r.idtr);
            b.done();
            let table = TableRegister {
                base,
                limit: 0x03ff,
            };
            let expected = if field == 0x16 {
                (table, idtr)
            } else {
                (gdtr, table)
            };
            assert_eq!((b.r.gdtr, b.r.idtr), expected);
        }
        let mut b = Bench::new(&[0x0f, 0x01, other, 0x20, 0]);
        let table = TableRegister {
            base: 0x89ab_cdef,
            limit: 0x4321,
        };
        if other == 0x06 {
            b.r.gdtr = table;
        } else {
            b.r.idtr = table;
        }
        b.done();
        assert_eq!(b.peek(DATA, 0x20, Width::Word), 0x4321);
        assert_eq!(b.peek(DATA, 0x22, Width::Dword), 0x89ab_cdef);
    }
}

#[test]
fn table_register_operands_are_checked() {
    // The base crosses the limit of the segment.
    let mut b = Bench::new(&[0x0f, 0x01, 0x06, 0xfb, 0xff]);
    b.faults(GENERAL);
    assert_eq!(b.ram.accesses, 0);
    Bench::new(&[0x0f, 0x01, 0x16, 0xfb, 0xff]).faults(GENERAL);
    Bench::new(&[0x36, 0x0f, 0x01, 0x16, 0xfb, 0xff]).faults(Exception::Stack);
    // SGDT needs a writable segment, LGDT does not.
    for (field, writes) in [(0x06, true), (0x16, false)] {
        let mut b = Bench::protected(&[0x0f, 0x01, field, 0, 0], 0);
        b.r.seg[Seg::Ds as usize].access &= !2;
        if writes {
            b.faults(GENERAL);
        } else {
            b.done();
        }
    }
}

#[test]
fn load_local_table() {
    let mut b = group(2, 0x20, 0);
    b.describe(0x20, 0x82);
    b.done();
    let table = b.r.ldtr;
    assert_eq!((table.base, table.limit), (0x0012_3456, 0x6789));
    assert_eq!((table.selector, table.access), (0x20, 0x82));
    assert_eq!(b.access(0x20), 0x82);

    // SLDT writes the low word only.
    b.code(&[0x0f, 0x00, AX]);
    b.done();
    assert_eq!(b.r.gpr[gpr::EAX], 0xabcd_0020);

    for (selector, access, exception) in [
        (0x24, 0x82, GENERAL),
        (0x80, 0x82, GENERAL),
        (0x20, 0x92, GENERAL),
        (0x20, 0x89, GENERAL),
        (0x20, 0x02, Exception::NotPresent),
        (0x20, 0x12, GENERAL),
    ] {
        let mut b = group(2, selector, 0);
        b.describe(selector, access);
        b.faults_with(exception, selector);
    }
}

#[test]
fn a_null_local_table_has_no_entries() {
    let mut b = group(2, 3, 0);
    b.done();
    assert_eq!((b.r.ldtr.selector, b.ram.accesses), (3, 0));
    // MOV DS, AX
    b.code(&[0x8e, 0xd8]);
    b.describe(0x0c, 0x92);
    b.r.gpr[gpr::EAX] = 0x0c;
    b.faults_with(GENERAL, 0x0c);
}

#[test]
fn load_task_register() {
    for access in [0x81, 0x89] {
        let mut b = group(3, 0x20, 0);
        b.describe(0x20, access);
        b.done();
        let task = b.r.tr;
        assert_eq!((task.base, task.limit), (0x0012_3456, 0x6789));
        assert_eq!((task.selector, task.access), (0x20, access | 2));
        assert_eq!(b.access(0x20), access | 2);
        assert_eq!((b.ram.accesses, b.ram.kept_accesses), (5, 5));
        // STR to memory writes one word.
        b.code(&[0x66, 0x0f, 0x00, 0x0e, 0x40, 0]);
        b.poke(DATA, 0x40, u32::MAX, Width::Dword);
        b.done();
        assert_eq!(b.peek(DATA, 0x40, Width::Dword), 0xffff_0020);
    }
    group(3, 0, 0).faults(GENERAL);
    for (selector, access, exception) in [
        (0x24, 0x89, GENERAL),
        (0x80, 0x89, GENERAL),
        // Busy, a local table, data.
        (0x20, 0x8b, GENERAL),
        (0x20, 0x83, GENERAL),
        (0x20, 0x82, GENERAL),
        (0x20, 0x92, GENERAL),
        (0x20, 0x09, Exception::NotPresent),
        (0x20, 0x0b, GENERAL),
    ] {
        let mut b = group(3, selector, 0);
        b.describe(selector, access);
        b.faults_with(exception, selector);
        assert_eq!(b.access(selector), access);
    }
}

/// Run a verification that must complete, and return `ZF`. It starts with
/// `ZF` as given, so that an instruction that leaves it alone shows.
fn verified(b: &mut Bench, zero: bool) -> bool {
    b.r.eflags = FLAGS_ONES | CF | SF | if zero { ZF } else { 0 };
    b.done();
    assert_eq!(b.r.eflags & !ZF, FLAGS_ONES | CF | SF);
    assert!(!b.ram.kept);
    b.r.flag(ZF)
}

#[test]
fn verify_read_and_write() {
    for (selector, level, access, read, write) in [
        (0x20, 0, 0x92, true, true),
        (0x24, 0, 0x92, true, true),
        (0x20, 0, 0x90, true, false),
        (0x20, 0, 0x9a, true, false),
        (0x20, 0, 0x98, false, false),
        (0x20, 0, 0x82, false, false),
        (0x20, 0, 0x89, false, false),
        // Levels; conforming code is open.
        (0x23, 0, 0xd2, false, false),
        (0x20, 3, 0xd2, false, false),
        (0x22, 2, 0xd2, true, true),
        (0x23, 3, 0x9e, true, false),
        // Null, and outside the table.
        (0x03, 0, 0x92, false, false),
        (0x80, 0, 0x92, false, false),
        // An absent segment passes.
        (0x20, 0, 0x12, true, true),
    ] {
        for (field, expected) in [(4, read), (5, write)] {
            for zero in [false, true] {
                let mut b = group(field, selector, level);
                b.describe(selector, access);
                let found = verified(&mut b, zero);
                assert_eq!(found, expected, "{selector:x} {access:x}");
                // Success sets the accessed bit, in the same locked sequence.
                assert_eq!(b.access(selector), access | u8::from(expected));
                assert_eq!(b.ram.kept_accesses, b.ram.accesses);
            }
        }
    }
}

/// `LAR` or `LSL` of `ECX` from `AX`.
fn inspected(opcode: u8, wide: bool, access: u8) -> Option<u32> {
    let mut b = Bench::protected(&[0x66, 0x0f, opcode, AX | 1 << 3], 0);
    if !wide {
        b.code(&[0x0f, opcode, AX | 1 << 3]);
    }
    b.describe(0x20, access);
    // Page granular, big, available bit, upper limit bits A.
    let high = 0x12da_0012 | u32::from(access) << 8;
    b.poke(0, crate::execute::bench::GLOBAL + 0x24, high, Width::Dword);
    b.r.gpr[gpr::EAX] = 0x20;
    b.r.gpr[gpr::ECX] = 0x7777_7777;
    // Start from the opposite of what the instruction must leave.
    let mut other = Bench::protected(&[0x66, 0x0f, opcode, AX | 1 << 3], 0);
    other.r.gpr[gpr::EAX] = 0x20;
    other.describe(0x20, access);
    let found = verified(&mut b, false);
    assert_eq!(verified(&mut other, true), found);
    let segment = found && access & 0x10 != 0;
    assert_eq!(b.access(0x20), access | u8::from(segment));
    let value = b.r.gpr[gpr::ECX];
    if !found {
        assert_eq!(value, 0x7777_7777);
    }
    found.then_some(value)
}

#[test]
fn load_access_rights_and_limit() {
    assert_eq!(inspected(0x02, true, 0x92), Some(0x00d0_9200));
    assert_eq!(inspected(0x02, false, 0x92), Some(0x7777_9200));
    assert_eq!(inspected(0x03, true, 0x92), Some(0xa678_9fff));
    assert_eq!(inspected(0x03, false, 0x92), Some(0x7777_9fff));
    for kind in 0..16u8 {
        let rights = inspected(0x02, true, 0x80 | kind).is_some();
        assert_eq!(rights, !matches!(kind, 0 | 8 | 10 | 13), "{kind}");
        let limit = inspected(0x03, true, 0x80 | kind).is_some();
        assert_eq!(limit, matches!(kind, 1 | 2 | 3 | 9 | 11), "{kind}");
        assert!(inspected(0x02, true, 0x90 | kind).is_some());
        assert!(inspected(0x03, true, 0x90 | kind).is_some());
    }
}

#[test]
fn adjust_requested_level() {
    for (old, level, expected, raised) in [
        (0x20, 0xfff3, 0x23, true),
        (0x21, 2, 0x22, true),
        (0x22, 2, 0x22, false),
        (0x23, 0, 0x23, false),
    ] {
        // ARPL [30h], CX
        let mut b = Bench::protected(&[0x63, 0x0e, 0x30, 0], 3);
        b.poke(DATA, 0x30, old, Width::Word);
        b.r.gpr[gpr::ECX] = level;
        assert_eq!(verified(&mut b, !raised), raised);
        assert_eq!(b.peek(DATA, 0x30, Width::Word), expected);
        assert_eq!(b.ram.accesses, 1 + usize::from(raised));
    }
    let mut b = Bench::protected(&[0x63, 0x0e, 0x30, 0], 3);
    b.r.gpr[gpr::ECX] = 3;
    b.r.seg[Seg::Ds as usize].access &= !2;
    b.faults(GENERAL);
    // Without a change there is no write to refuse.
    b.r.gpr[gpr::ECX] = 0;
    assert!(!verified(&mut b, true));
}

#[test]
fn machine_status_word() {
    // LMSW AX: sets the low four bits, never clears PE.
    let mut b = Bench::new(&[0x0f, 0x01, AX | 6 << 3]);
    b.r.gpr[gpr::EAX] = 0xffff;
    b.done();
    assert_eq!(b.r.cr0, CR0_ET | 0x0f);
    b.code(&[0x0f, 0x01, AX | 6 << 3]);
    b.r.gpr[gpr::EAX] = 0;
    b.done();
    assert_eq!(b.r.cr0, CR0_ET | CR0_PE);
    // SMSW AX
    b.code(&[0x0f, 0x01, AX | 4 << 3]);
    b.r.gpr[gpr::EAX] = u32::MAX;
    b.done();
    assert_eq!(b.r.gpr[gpr::EAX], 0xffff_0011);
    // SMSW EAX. The bit in the upper half has no meaning to the processor.
    b.code(&[0x66, 0x0f, 0x01, AX | 4 << 3]);
    b.r.cr0 |= 0x0010_0000;
    b.r.gpr[gpr::EAX] = u32::MAX;
    b.done();
    assert_eq!(b.r.gpr[gpr::EAX], 0x0010_0011);
    // SMSW [0040h] with 32-bit operands writes a word.
    b.code(&[0x66, 0x0f, 0x01, 4 << 3 | 6, 0x40, 0x00]);
    b.poke(DATA, 0x40, u32::MAX, Width::Dword);
    b.done();
    assert_eq!(b.peek(DATA, 0x40, Width::Dword), 0xffff_0011);
    b.r.cr0 &= !0x0010_0000;
    // CLTS
    b.code(&[0x0f, 0x06]);
    b.r.cr0 |= CR0_TS | CR0_MP;
    b.done();
    assert_eq!(b.r.cr0, CR0_ET | CR0_PE | CR0_MP);
}

#[test]
fn control_registers() {
    let write = |field: u8, value| {
        let mut b = Bench::new(&[0x0f, 0x22, AX | field << 3]);
        b.r.gpr[gpr::EAX] = value;
        b
    };
    let mut b = write(0, !CR0_PG);
    b.done();
    assert_eq!(b.r.cr0, 0x1f);
    assert!(b.r.valid());
    write(0, CR0_PG).faults(GENERAL);
    let mut b = write(0, CR0_PG | CR0_PE);
    b.done();
    assert_eq!(b.r.cr0, CR0_PG | CR0_PE);

    for (field, value) in [(2, 0x1234_5678), (3, 0x1234_5000)] {
        let mut b = write(field, 0x1234_5678);
        b.done();
        assert_eq!(if field == 2 { b.r.cr2 } else { b.r.cr3 }, value);
        // MOV EBX, CRn
        b.code(&[0x0f, 0x20, AX | field << 3 | 3]);
        b.done();
        assert_eq!(b.r.gpr[gpr::EBX], value);
    }
}

#[test]
fn code_goes_on_after_protection_is_switched_on_and_off() {
    // MOV CR0, EAX; MOV DS, CX; MOV AL, [0]; MOV CR0, EDX; MOV BL, [0]
    let mut b = Bench::new(&[
        0x0f, 0x22, 0xc0, 0x8e, 0xd9, 0xa0, 0, 0, 0x0f, 0x22, 0xc2, 0x8a, 0x1e, 0, 0,
    ]);
    let tables = Bench::protected(&[], 0).r;
    b.r.gdtr = tables.gdtr;
    b.r.gpr[gpr::EAX] = CR0_PE;
    b.r.gpr[gpr::ECX] = 0x20;
    // Base 1_2345h.
    b.poke(
        0,
        crate::execute::bench::GLOBAL + 0x20,
        0x2345_ffff,
        Width::Dword,
    );
    b.poke(
        0,
        crate::execute::bench::GLOBAL + 0x24,
        0x9201,
        Width::Dword,
    );
    b.poke(0, 0x1_2345, 0x5a, Width::Byte);
    let code = b.r.seg[Seg::Cs as usize];
    for _ in 0..5 {
        b.done();
    }
    assert_eq!(b.r.seg[Seg::Cs as usize], code);
    assert_eq!((code.selector, b.r.level), (CODE, 0));
    assert_eq!(b.r.mode(), Mode::Real);
    // DS keeps its hidden part back in real mode.
    assert_eq!(b.r.gpr[gpr::EBX], 0x5a);
}

/// `0F opcode` with a special register and `EAX`.
fn special(opcode: u8, field: u8) -> [u8; 3] {
    [0x0f, opcode, AX | field << 3]
}

#[test]
fn debug_and_test_registers_need_level_0() {
    for (opcode, field) in [(0x21, 0), (0x23, 7), (0x24, 6), (0x26, 7)] {
        let code = special(opcode, field);
        Bench::new(&code).done();
        Bench::protected(&code, 0).done();
        for level in 1..4 {
            let mut b = Bench::protected(&code, level);
            // The level counts before general detect.
            b.r.dr7 = DR7_GD;
            b.faults(GENERAL);
        }
        let mut b = Bench::protected(&code, 3);
        b.r.eflags |= VM;
        b.faults(GENERAL);
    }
}

#[test]
fn debug_registers_keep_their_defined_bits() {
    for (field, defined) in [
        (0, u32::MAX),
        (1, u32::MAX),
        (2, u32::MAX),
        (3, u32::MAX),
        (4, 0xe00f),
        (5, 0xffff_23ff),
        (6, 0xe00f),
        (7, 0xffff_23ff),
    ] {
        let mut b = Bench::new(&special(0x23, field));
        b.r.gpr[gpr::EAX] = u32::MAX;
        b.done();
        let r = b.r;
        let place = match field {
            0..=3 => r.breakpoint[usize::from(field)],
            4 | 6 => r.dr6,
            _ => r.dr7,
        };
        assert_eq!(place, defined, "DR{field}");
        let sum = r.breakpoint.iter().fold(0, |all, one| all ^ one) ^ r.dr6 ^ r.dr7;
        assert_eq!(sum, defined, "nothing but DR{field} changes");

        let mut b = Bench::new(&special(0x21, field));
        (b.r.breakpoint, b.r.dr6, b.r.dr7) = (r.breakpoint, r.dr6, r.dr7 & !DR7_GD);
        let expected = if place == r.dr7 {
            place & !DR7_GD
        } else {
            place
        };
        b.done();
        assert_eq!(b.r.gpr[gpr::EAX], expected, "DR{field}");
    }
}
