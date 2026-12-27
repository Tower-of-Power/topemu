// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::cpu::{Cpu, Event};
use crate::execute::Step;
use crate::execute::bench::{
    Bench, CODE, DATA, EXTRA, GLOBAL, NEW_SP, NEW_STACK, STACK, START, TSS, at,
};
use crate::regs::{IOPL, Mode, Seg, Segment, VIRTUAL_ACCESS, VM, gpr};

/// The page tables of the bench: they map its memory to itself.
const DIRECTORY: u32 = 0x1_e000;
const TABLE: u32 = 0x1_f000;
const ALL: u32 = 7;

const PAGE_FAULT: Exception = Exception::PageFault;

/// Data offsets of the last byte pair of a page and the linear addresses of
/// that page and the next.
const EDGE: u32 = 0x1ffe;
const FIRST: u32 = 0x9000;
const SECOND: u32 = 0xa000;

impl Bench {
    fn paging(mut self) -> Self {
        self.poke(0, DIRECTORY, TABLE | ALL, Width::Dword);
        for page in 0..32 {
            self.map(page * PAGE, (page * PAGE) | ALL);
        }
        self.r.cr3 = DIRECTORY;
        self.r.cr0 |= CR0_PG;
        self
    }

    fn map(&mut self, linear: u32, entry: u32) {
        self.poke(0, table_entry(TABLE, linear), entry, Width::Dword);
    }

    fn mapping(&self, linear: u32) -> u32 {
        self.peek(0, table_entry(TABLE, linear), Width::Dword)
    }

    /// Run one instruction that must raise a page fault, and check that only
    /// `CR2` changed.
    fn page_fault(&mut self, address: u32, code: u16) {
        let mut before = self.r;
        let exception = PAGE_FAULT;
        assert_eq!(self.step(), Step::Fault(Fault { exception, code }));
        before.cr2 = address;
        assert_eq!(self.r, before);
    }

    fn translate(&mut self, linear: u32, bytes: u32, access: Access) -> Result<Span, Fault> {
        let mut port = Port::new(&mut self.ram);
        translate(&mut self.r, &mut self.tlb, &mut port, linear, bytes, access)
    }
}

fn paged(code: &[u8], level: u8) -> Bench {
    let mut b = Bench::protected(code, level).paging();
    b.r.seg[Seg::Cs as usize].access = at(level, 0x9b);
    b
}

fn fault(code: u16) -> Result<Span, Fault> {
    let exception = PAGE_FAULT;
    Err(Fault { exception, code })
}

const READ: Access = Access {
    write: false,
    user: false,
};
const WRITE: Access = Access {
    write: true,
    user: false,
};

#[test]
fn a_miss_walks_the_tables_and_a_hit_does_not() {
    let mut b = paged(&[], 0);
    assert_eq!(b.translate(FIRST + 5, 1, READ), Ok((FIRST + 5).into()));
    assert_eq!(b.mapping(FIRST), FIRST | ALL | ACCESSED);
    assert_eq!(b.peek(0, DIRECTORY, Width::Dword), TABLE | ALL | ACCESSED);
    // Two doublewords and two bytes, all with the bus locked.
    assert_eq!((b.ram.accesses, b.ram.kept_accesses), (6, 6));
    assert!(!b.ram.kept);
    assert_eq!(b.translate(FIRST + 9, 1, READ), Ok((FIRST + 9).into()));
    assert_eq!(b.ram.accesses, 6);
    // Another page of the same table: its accessed bit is the only write.
    b.translate(SECOND, 1, READ).unwrap();
    assert_eq!(b.ram.accesses, 6 + 5);
}

#[test]
fn the_first_write_sets_the_dirty_bit() {
    let mut b = paged(&[], 0);
    b.translate(FIRST, 1, READ).unwrap();
    let before = b.ram.accesses;
    b.translate(FIRST, 1, WRITE).unwrap();
    assert_eq!(b.mapping(FIRST), FIRST | ALL | ACCESSED | DIRTY);
    assert_eq!(b.ram.accesses, before + 5);
    b.translate(FIRST, 1, WRITE).unwrap();
    assert_eq!(b.ram.accesses, before + 5);
    // The walk replaced the entry of the page, it did not add one.
    assert_eq!(b.tlb.next[Tlb::set(FIRST)], 1);
    // A page that is dirty in memory needs no second walk.
    b.tlb.flush();
    b.translate(FIRST, 1, READ).unwrap();
    let before = b.ram.accesses;
    b.translate(FIRST, 1, WRITE).unwrap();
    assert_eq!(b.ram.accesses, before);
}

#[test]
fn rights_of_both_levels() {
    for bits in 0..16_u32 {
        let (directory, table) = (bits & 3, bits >> 2);
        let both = directory & table;
        for access in 0..4 {
            let access = Access {
                write: access & 1 != 0,
                user: access & 2 != 0,
            };
            let allowed = !access.user || both & 2 != 0 && (!access.write || both & 1 != 0);
            let mut b = paged(&[], 0);
            b.poke(0, DIRECTORY, TABLE | directory << 1 | 1, Width::Dword);
            let entry = FIRST | table << 1 | 1;
            b.map(FIRST, entry);
            let code = 1 | u16::from(access.write) << 1 | u16::from(access.user) << 2;
            let expected = if allowed {
                Ok(FIRST.into())
            } else {
                Err(Fault {
                    exception: PAGE_FAULT,
                    code,
                })
            };
            assert_eq!(b.translate(FIRST, 1, access), expected, "{bits:04b}");
            assert_eq!(b.mapping(FIRST) != entry, allowed);
            // The same from the cache, for a page that level 0 has used.
            b.translate(FIRST, 1, WRITE).unwrap();
            assert_eq!(b.translate(FIRST, 1, access), expected, "{bits:04b}");
        }
    }
}

#[test]
fn absent_entries() {
    let mut b = paged(&[], 0);
    b.map(FIRST, !1);
    assert_eq!(b.translate(FIRST + 7, 1, WRITE), fault(2));
    assert_eq!(b.r.cr2, FIRST + 7);
    assert_eq!(b.mapping(FIRST), !1);
    let user = Access {
        write: false,
        user: true,
    };
    // The next entry of the directory is empty.
    assert_eq!(b.translate(0x0040_0123, 1, user), fault(4));
    assert_eq!(b.r.cr2, 0x0040_0123);
    // A fault stores nothing: the page works once it is there.
    b.map(FIRST, FIRST | ALL);
    assert_eq!(b.translate(FIRST, 1, WRITE), Ok(FIRST.into()));
}

#[test]
fn a_set_has_four_ways() {
    let mut b = paged(&[], 0);
    let page = |n: u32| 0x2_0000 + n * 0x8000;
    for n in 0..5 {
        b.map(page(n), (n * PAGE) | ALL);
    }
    for n in 0..4 {
        b.translate(page(n), 1, READ).unwrap();
    }
    let before = b.ram.accesses;
    for n in 0..4 {
        assert_eq!(b.translate(page(n), 1, READ), Ok((n * PAGE).into()));
    }
    // Another set does not disturb this one.
    b.translate(FIRST, 1, READ).unwrap();
    let after = b.ram.accesses;
    b.translate(page(3), 1, READ).unwrap();
    assert_eq!(b.ram.accesses, after);
    assert!(after > before);
    // The fifth page takes the place of the first.
    b.translate(page(4), 1, READ).unwrap();
    let before = b.ram.accesses;
    b.translate(page(1), 1, READ).unwrap();
    assert_eq!(b.ram.accesses, before);
    b.translate(page(0), 1, READ).unwrap();
    assert!(b.ram.accesses > before);
}

#[test]
fn an_operand_in_two_pages() {
    // MOV [EDGE],EAX and MOV EBX,[EDGE]
    let mut b = paged(&[0x66, 0xa3, 0xfe, 0x1f, 0x66, 0x8b, 0x1e, 0xfe, 0x1f], 0);
    b.map(FIRST, 0x1_8000 | ALL);
    b.map(SECOND, 0x1_5000 | ALL);
    b.r.gpr[gpr::EAX] = 0x4433_2211;
    b.done();
    assert_eq!(b.peek(0, 0x1_8ffe, Width::Word), 0x2211);
    assert_eq!(b.peek(0, 0x1_5000, Width::Word), 0x4433);
    assert_eq!(b.peek(DATA, EDGE, Width::Dword), 0);
    b.done();
    assert_eq!(b.r.gpr[gpr::EBX], 0x4433_2211);
}

#[test]
fn both_pages_are_checked_before_the_write() {
    let mut b = paged(&[0x66, 0xa3, 0xfe, 0x1f], 3);
    b.r.gpr[gpr::EAX] = u32::MAX;
    b.map(SECOND, 0);
    b.page_fault(SECOND, 6);
    b.map(SECOND, SECOND | PRESENT_USER);
    b.page_fault(SECOND, 7);
    assert_eq!(b.peek(DATA, EDGE, Width::Dword), 0);
    // The first page counts first.
    b.map(FIRST, 0);
    b.tlb.flush();
    b.page_fault(FIRST + 0xffe, 6);
    // The segment check comes before both.
    b.r.seg[Seg::Ds as usize].limit = EDGE + 2;
    b.faults(Exception::GeneralProtection);
}

const PRESENT_USER: u32 = 5;

#[test]
fn stale_entries_stay_until_a_flush() {
    // MOV AL,[1000h]
    let read = [0xa0, 0x00, 0x10];
    let mut b = paged(&read, 0);
    b.poke(DATA, 0x1000, 0x11, Width::Byte);
    b.poke(DATA, 0x2000, 0x22, Width::Byte);
    b.done();
    let again = |b: &mut Bench| {
        b.r.eip = START;
        b.code(&read);
        b.done();
        b.r.gpr[gpr::EAX] & 0xff
    };
    b.map(FIRST, SECOND | ALL);
    assert_eq!(again(&mut b), 0x11);
    b.map(FIRST, 0);
    assert_eq!(again(&mut b), 0x11);
    // Paging off and on again.
    b.r.cr0 &= !CR0_PG;
    assert_eq!(again(&mut b), 0x11);
    // MOV CR0,EDX
    b.r.gpr[gpr::EDX] = b.r.cr0 | CR0_PG;
    b.code(&[0x0f, 0x22, 0xc2]);
    b.done();
    assert_eq!(again(&mut b), 0x11);
    // MOV CR3,EDX with the same value
    b.map(FIRST, SECOND | ALL);
    b.r.gpr[gpr::EDX] = b.r.cr3;
    b.code(&[0x0f, 0x22, 0xda]);
    b.done();
    assert_eq!(again(&mut b), 0x22);
}

#[test]
fn a_repeated_instruction_restarts_at_the_failing_element() {
    // REP MOVSW from DS:1FFCh to ES:0
    let mut b = paged(&[0xf3, 0xa5], 0);
    b.map(SECOND, 0);
    b.r.gpr[gpr::ESI] = 0x1ffc;
    b.r.gpr[gpr::ECX] = 3;
    b.poke(DATA, 0x1ffc, 0x2222_1111, Width::Dword);
    b.poke(DATA, 0x2000, 0x3333, Width::Word);
    b.done();
    b.done();
    b.page_fault(SECOND, 0);
    assert_eq!(b.r.gpr[gpr::ECX], 1);
    assert_eq!((b.r.gpr[gpr::ESI], b.r.gpr[gpr::EDI]), (0x2000, 4));
    b.map(SECOND, SECOND | ALL);
    b.done();
    assert_eq!(b.peek(EXTRA, 0, Width::Dword), 0x2222_1111);
    assert_eq!(b.peek(EXTRA, 4, Width::Word), 0x3333);
    assert_eq!(b.r.eip, START + 2);
}

#[test]
fn code_pages() {
    // The last byte of a page, then MOV AX,1234h across the edge.
    let edge = 0x2000 - (u32::from(CODE) << 4);
    let mut b = paged(&[], 3);
    b.r.eip = edge - 2;
    b.code(&[0x90, 0xb8, 0x34, 0x12]);
    b.map(0x2000, 0);
    b.done();
    b.page_fault(0x2000, 4);
    b.map(0x2000, 0x2000 | 3);
    b.page_fault(0x2000, 5);
    // The code goes on in another frame.
    b.map(0x2000, 0x1_5000 | ALL);
    b.poke(0, 0x1_5000, 0x7856, Width::Word);
    b.done();
    assert_eq!(b.r.gpr[gpr::EAX], 0x7856);
}

#[test]
fn table_accesses_have_the_rights_of_level_0() {
    // MOV DS,AX at level 3 with the tables on a page of level 0.
    let code = [0x8e, 0xd8];
    let mut b = paged(&code, 3);
    b.map(GLOBAL, GLOBAL | 1);
    b.describe(0x18, 0xf2);
    b.r.gpr[gpr::EAX] = 0x1b;
    b.done();
    assert_eq!(b.access(0x18), 0xf3);
    assert_eq!(b.mapping(GLOBAL), GLOBAL | 1 | ACCESSED | DIRTY);

    // LAR of an entry on an absent page faults, it does not clear ZF.
    let mut b = paged(&[0x0f, 0x02, 0xc8], 3);
    b.map(GLOBAL, 0);
    b.r.gpr[gpr::EAX] = 0x1b;
    b.page_fault(GLOBAL + 0x18, 0);
}

const IDT: u32 = 0x3000;
const TARGET: u16 = 0x20;
const HANDLER: u32 = 0x0400;
const INNER: u16 = 0x28;

/// A processor at level 3 whose gates lead to level 0.
fn with_gates(code: &[u8]) -> (Bench, Cpu) {
    let mut b = paged(code, 3);
    b.r.idtr.base = IDT;
    b.r.idtr.limit = 0x07ff;
    b.segment(TARGET, 0x1000, 0x0fff, 0x9b);
    b.task_stack(true, 0, INNER);
    for vector in [8_u32, 13, 14] {
        b.gate(IDT + 8 * vector, TARGET, HANDLER, 0x8e, 0);
    }
    (b, Cpu::reset())
}

fn run(b: &mut Bench, cpu: &mut Cpu) -> Event {
    cpu.registers = b.r;
    let event = cpu.step(&mut Port::new(&mut b.ram), false);
    assert!(cpu.valid());
    b.r = cpu.registers;
    event
}

#[test]
fn the_handler_of_a_page_fault() {
    // MOV [1000h],AL
    let (mut b, mut cpu) = with_gates(&[0xa2, 0x00, 0x10]);
    b.map(FIRST, 0);
    for page in [IDT, GLOBAL, 0x6000, NEW_STACK] {
        b.map(page, page | 1);
    }
    assert_eq!(run(&mut b, &mut cpu), Event::Interrupt(14));
    assert_eq!(b.r.cr2, FIRST);
    assert_eq!(b.r.gpr[gpr::ESP], NEW_SP - 24);
    let slot = |n: u32| b.peek(0, NEW_STACK + NEW_SP - 24 + 4 * n, Width::Dword);
    assert_eq!((slot(0), slot(1)), (6, START));
    assert_eq!(slot(5), STACK.into());
}

#[test]
fn page_faults_during_a_delivery() {
    // HLT at level 3 raises exception 13.
    // Its gate is on an absent page: exception 14 follows, but its gate is on
    // the same page, and so is that of exception 8.
    let (mut b, mut cpu) = with_gates(&[0xf4]);
    b.map(IDT, 0);
    assert_eq!(run(&mut b, &mut cpu), Event::Shutdown);
    assert_eq!(b.r.cr2, IDT + 8 * 8);

    // The inner stack is absent: the frames of both fail. Level 0 writes.
    let (mut b, mut cpu) = with_gates(&[0xf4]);
    b.map(NEW_STACK, 0);
    assert_eq!(run(&mut b, &mut cpu), Event::Shutdown);
    assert_eq!(b.r.cr2, NEW_STACK + NEW_SP - 4);

    // Only the target of exception 13 is out of reach: its table entry is on
    // an absent page, which is no invalid selector.
    let (mut b, mut cpu) = with_gates(&[0xf4]);
    b.r.gdtr.limit = 0x1fff;
    b.gate(IDT + 8 * 13, 0x1008, HANDLER, 0x8e, 0);
    b.map(0x5000, 0);
    assert_eq!(run(&mut b, &mut cpu), Event::Interrupt(14));
    assert_eq!(b.r.cr2, 0x5008);
    // No external bit in the code: a read by level 0.
    assert_eq!(b.peek(0, NEW_STACK + b.r.gpr[gpr::ESP], Width::Dword), 0);
}

#[test]
fn a_far_call_checks_the_pages_of_its_frame() {
    // CALL FAR 0020:0400 with SP at the start of a page.
    let mut b = paged(&[0x9a, 0x00, 0x04, 0x20, 0x00], 0);
    b.segment(TARGET, 0x1000, 0x0fff, 0x9a);
    b.r.gpr[gpr::ESP] = 0x1002;
    b.map(0x1_0000, 0);
    b.poke(STACK, 0x1000, 0xaaaa, Width::Word);
    b.page_fault(0x1_0ffe, 2);
    assert_eq!(b.peek(STACK, 0x1000, Width::Word), 0xaaaa);
    assert_eq!(b.access(TARGET), 0x9a);
    // The limit of the new segment comes first.
    b.segment(TARGET, 0x1000, 0x03ff, 0x9a);
    b.faults(Exception::GeneralProtection);
}

#[test]
fn a_bad_inner_stack_keeps_its_page_fault() {
    // INT 13 finds its stack selector on an absent page of the table.
    let (mut b, mut cpu) = with_gates(&[0xf4]);
    b.r.gdtr.limit = 0x1fff;
    b.poke(0, 0x6000 + 8, 0x1010, Width::Word);
    b.map(0x5000, 0);
    assert_eq!(run(&mut b, &mut cpu), Event::Shutdown);
    assert_eq!(b.r.cr2, 0x5010);
}

#[test]
fn enter_checks_the_page_of_the_new_stack_pointer() {
    // ENTER 1000h,0
    let mut b = paged(&[0xc8, 0x00, 0x10, 0x00], 0);
    b.r.gpr[gpr::ESP] = 0x1800;
    b.r.gpr[gpr::EBP] = 0x1234;
    b.poke(STACK, 0x17fe, 0xaaaa, Width::Word);
    b.map(0x1_0000, 0);
    b.page_fault(0x1_07fe, 2);
    assert_eq!(b.peek(STACK, 0x17fe, Width::Word), 0xaaaa);
    b.map(0x1_0000, 0x1_0000 | ALL);
    b.done();
    assert_eq!(b.r.gpr[gpr::ESP], 0x07fe);
    // ENTER 1001h,0 ends at the last byte of the segment, where a word would
    // cross the limit.
    let mut b = paged(&[0xc8, 0x01, 0x10, 0x00], 0);
    b.r.gpr[gpr::ESP] = 0x1002;
    b.map(0x1_f000, 0);
    b.page_fault(0x1_ffff, 2);
}

#[test]
fn an_operand_around_the_end_of_the_address_space() {
    let mut b = paged(&[], 0);
    let top = 0xffff_f000;
    b.poke(0, DIRECTORY + 0xffc, TABLE | ALL, Width::Dword);
    // The bits above the 24 address pins are lost.
    b.map(top, 0x0101_5000 | ALL);
    b.map(0, 0xab01_8000 | ALL);
    let span = b.translate(top + 0xffe, 4, WRITE).unwrap();
    let mut port = Port::new(&mut b.ram);
    port.write(span, 0x4433_2211, Width::Dword, Purpose::Data);
    assert_eq!(b.peek(0, 0x1_5ffe, Width::Word), 0x2211);
    assert_eq!(b.peek(0, 0x1_8000, Width::Word), 0x4433);
    b.map(0, 0);
    b.tlb.flush();
    b.r.cr2 = 1;
    assert_eq!(b.translate(top + 0xffe, 4, WRITE), fault(2));
    assert_eq!(b.r.cr2, 0);
}

#[test]
fn a_refused_first_write_keeps_the_entry_for_reads() {
    let mut b = paged(&[], 0);
    b.translate(FIRST, 1, READ).unwrap();
    b.map(FIRST, 0);
    assert_eq!(b.translate(FIRST, 1, WRITE), fault(2));
    assert_eq!(b.translate(FIRST, 1, READ), Ok(FIRST.into()));
}

#[test]
fn a_page_fault_ends_the_bus_lock() {
    // LOCK INC BYTE [1000h]
    let mut b = paged(&[0xf0, 0xfe, 0x06, 0x00, 0x10], 0);
    b.map(FIRST, 0);
    b.page_fault(FIRST, 2);
    assert!(!b.ram.kept);
}

/// Page of the stack below the one of offset 1000h.
const LOWER: u32 = 0x1_0000;
const UPPER: u32 = 0x1_1000;

#[test]
fn enter_changes_nothing_before_a_page_fault() {
    // ENTER 0,4 with 32-bit slots. The first copy overwrites the source of
    // the second, and the last push is on the lower page.
    let mut b = paged(&[0x66, 0xc8, 0x00, 0x00, 0x04], 0);
    b.r.gpr[gpr::ESP] = 0x1010;
    b.r.gpr[gpr::EBP] = 0x1010;
    for (n, value) in [0xaaaa, 0xbbbb, 0xcccc, 0xdddd].into_iter().enumerate() {
        b.poke(STACK, 0x1000 + 4 * n as u32, value, Width::Dword);
    }
    b.map(LOWER, 0);
    b.page_fault(LOWER + 0xffc, 2);
    for (n, value) in [0xaaaa, 0xbbbb, 0xcccc, 0xdddd].into_iter().enumerate() {
        assert_eq!(b.peek(STACK, 0x1000 + 4 * n as u32, Width::Dword), value);
    }
    b.map(LOWER, LOWER | ALL);
    b.done();
    // The old frame pointer goes into the source of the first copy.
    for (n, value) in [0x100c, 0x1010, 0x1010, 0x1010, 0x1010]
        .into_iter()
        .enumerate()
    {
        assert_eq!(b.peek(STACK, 0x0ffc + 4 * n as u32, Width::Dword), value);
    }
}

#[test]
fn pusha_and_popa_change_nothing_before_a_page_fault() {
    // PUSHAD, the last slot on the upper page.
    let mut b = paged(&[0x66, 0x60], 0);
    b.r.gpr = [7; 8];
    b.r.gpr[gpr::ESP] = 0x1004;
    b.map(UPPER, 0);
    b.page_fault(UPPER, 2);
    assert_eq!(b.peek(STACK, 0x0fe4, Width::Dword), 0);
    // Without the first page there is no write either.
    b.map(UPPER, UPPER | ALL);
    b.map(LOWER, 0);
    b.tlb.flush();
    b.page_fault(LOWER + 0xfe4, 2);
    b.map(LOWER, LOWER | ALL);
    b.done();
    assert_eq!(b.peek(STACK, 0x1000, Width::Dword), 7);

    // POPAD, all but the first slot on the upper page.
    let mut b = paged(&[0x66, 0x61], 0);
    b.r.gpr[gpr::ESP] = 0x0ffc;
    b.poke(STACK, 0x0ffc, 5, Width::Dword);
    b.map(UPPER, 0);
    b.page_fault(UPPER, 0);
    b.map(UPPER, UPPER | ALL);
    b.done();
    assert_eq!(b.r.gpr[gpr::EDI], 5);
}

/// `INT 21h` in virtual 8086 mode. The nine slots of its frame cross from the
/// page at `9000h` to that at `8000h`.
fn virtual_with_gates() -> (Bench, Cpu) {
    let (mut b, cpu) = with_gates(&[0xcd, 0x21]);
    b.r.eflags |= VM | IOPL;
    for (seg, selector) in [(Seg::Cs, CODE), (Seg::Ss, STACK)] {
        b.r.seg[seg as usize] = Segment::real(selector, VIRTUAL_ACCESS);
    }
    b.gate(IDT + 8 * 0x21, TARGET, HANDLER, 0xee, 0);
    b.segment(0x30, 0x8000, 0x1fff, 0x92);
    b.poke(0, TSS + 4, 0x1010, Width::Dword);
    b.poke(0, TSS + 8, 0x30, Width::Word);
    (b, cpu)
}

#[test]
fn page_rights_out_of_virtual_8086_mode() {
    // The program may not touch the pages of the inner stack.
    let (mut b, mut cpu) = virtual_with_gates();
    b.map(0x8000, 0x8000 | 3);
    b.map(0x9000, 0x9000 | 3);
    assert_eq!(run(&mut b, &mut cpu), Event::Interrupt(0x21));
    assert_eq!(b.r.gpr[gpr::ESP], 0x1010 - 36);
    // The second page is absent: nothing is written to the first one.
    let (mut b, mut cpu) = virtual_with_gates();
    b.map(0x8000, 0);
    b.poke(0, 0x9000, 0xaaaa_aaaa, Width::Dword);
    assert_eq!(run(&mut b, &mut cpu), Event::Shutdown);
    assert_eq!(b.r.cr2, 0x8ffc);
    assert_eq!(b.peek(0, 0x9000, Width::Dword), 0xaaaa_aaaa);
    assert_eq!(b.r.mode(), Mode::Virtual8086);
}

#[test]
fn a_page_fault_on_the_way_to_virtual_8086_mode() {
    // IRETD; only the slot of GS is on the absent page.
    let mut b = paged(&[0x66, 0xcf], 0);
    b.r.gpr[gpr::ESP] = 0x1000 - 32;
    b.poke(STACK, 0x1000 - 24, VM, Width::Dword);
    b.map(0x1_1000, 0);
    b.page_fault(0x1_1000, 0);
    // Afterwards the program has the rights of a user.
    b.map(0x1_1000, 0x1_1000 | ALL);
    b.map(0, 3);
    b.done();
    assert_eq!(b.r.mode(), Mode::Virtual8086);
    b.page_fault(0, 5);
}

/// `TR6` for the page at 5000h: valid, dirty, not user, writable.
const COMMAND: u32 = 0x1234_5000 | VALID | TAG_DIRTY | TAG_USER >> 1 | TAG_WRITABLE;
const PLACE: u32 = 0x0067_8000;
const HIT: u32 = 1 << 4;

/// Write `TR7`, then `TR6`, as a program does. Returns what both then hold.
fn command(b: &mut Bench, tr6: u32, tr7: u32) -> (u32, u32) {
    // MOV TR7, EBX; MOV TR6, EAX; MOV ECX, TR6; MOV EDX, TR7
    b.r.eip = START;
    b.code(&[
        0x0f, 0x26, 0xfb, 0x0f, 0x26, 0xf0, 0x0f, 0x24, 0xf1, 0x0f, 0x24, 0xfa,
    ]);
    (b.r.gpr[gpr::EAX], b.r.gpr[gpr::EBX]) = (tr6, tr7);
    for _ in 0..4 {
        b.done();
    }
    (b.r.gpr[gpr::ECX], b.r.gpr[gpr::EDX])
}

#[test]
fn a_test_write_is_found_by_a_test_lookup() {
    for way in 0..4 {
        let mut b = Bench::new(&[]);
        let data = PLACE | HIT | way << 2;
        assert_eq!(command(&mut b, COMMAND, data), (COMMAND, data));
        // Another value in TR7, to see it replaced.
        assert_eq!(
            command(&mut b, COMMAND | 1, 0xffff_ffff),
            (COMMAND | 1, data)
        );
        // Another page of the same set, and an entry that is not valid.
        for miss in [COMMAND ^ 0x8000, COMMAND ^ VALID] {
            let data = 0xabcd_e000 | HIT | 8;
            assert_eq!(command(&mut b, miss | 1, data), (miss | 1, data & !HIT));
        }
        // A load of CR3 empties the cache.
        b.r.eip = START;
        b.code(&[0x0f, 0x22, 0xd8]);
        b.done();
        assert_eq!(command(&mut b, COMMAND | 1, 0).1, 0);
    }
}

#[test]
fn attribute_pairs_select_entries() {
    for shift in [5, 7, 9] {
        for value in 0..2 {
            let others = COMMAND & !(3 << shift);
            let stored = others | (1 << value) << shift;
            for pair in 0..4 {
                let mut b = Bench::new(&[]);
                command(&mut b, stored, PLACE | HIT);
                let (tr6, tr7) = command(&mut b, others | pair << shift | 1, 0);
                // 01b takes a clear attribute, 10b a set one, 11b both.
                if pair & 1 << value == 0 {
                    assert_eq!((tr6, tr7), (others | pair << shift | 1, 0));
                } else {
                    assert_eq!((tr6, tr7), (stored | 1, PLACE | HIT));
                }
            }
        }
    }
}

#[test]
fn two_matches_are_a_miss_and_the_pointer_can_choose_the_way() {
    let mut b = Bench::new(&[]);
    // Without PL the ways fill in turn, whatever REP says.
    for way in 0..4 {
        command(&mut b, COMMAND + way * 0x8000, PLACE | 8);
    }
    for way in 0..4 {
        let found = command(&mut b, (COMMAND + way * 0x8000) | 1, 0).1;
        assert_eq!(found, PLACE | HIT | way << 2);
    }
    command(&mut b, COMMAND, PLACE | HIT | 3 << 2);
    assert_eq!(command(&mut b, COMMAND | 1, 0).1, 0);
}

#[test]
fn paging_uses_an_entry_that_a_test_wrote() {
    // MOV AL, [0]: the page of DS goes to that of ES.
    let mut b = Bench::new(&[]).paging();
    let (data, extra) = (u32::from(DATA) << 4, u32::from(EXTRA) << 4);
    assert_eq!((data | extra) % PAGE, 0);
    b.poke(EXTRA, 0, 0x5a, Width::Byte);
    let attributes = VALID | TAG_USER | TAG_WRITABLE;
    // With paging off, as both manuals want it.
    b.r.cr0 &= !CR0_PG;
    command(&mut b, data | attributes, extra | HIT);
    b.r.cr0 |= CR0_PG;
    b.r.eip = START;
    b.code(&[0xa0, 0, 0]);
    b.done();
    assert_eq!(b.r.gpr[gpr::EAX] & 0xff, 0x5a);
}

#[test]
fn data_breakpoints_are_linear_addresses() {
    // MOV [0], AL with its page elsewhere.
    let mut b = Bench::new(&[0xa2, 0, 0]).paging();
    let linear = u32::from(DATA) << 4;
    b.map(linear, SECOND | ALL);
    for (address, hit) in [(linear, 1), (SECOND, 0)] {
        b.r.eip = START;
        b.r.breakpoint[0] = address;
        b.r.dr7 = 0x0001_0001;
        let port = &mut Port::new(&mut b.ram);
        let (step, _, hits) = crate::execute::step(&mut b.r, &mut b.tlb, port);
        assert_eq!((step, hits), (Step::Done, hit));
    }
}

#[test]
fn page_walks_come_on_top_of_the_count() {
    // MOV AL, [0]: first with two walks, then with none.
    let mut b = Bench::new(&[0xa0, 0, 0]).paging();
    let first = b.clocks();
    let accesses = b.ram.accesses as u32;
    b.r.eip = START;
    assert_eq!(b.clocks(), 4);
    assert!(accesses > 8);
    // Every access but the one of the operand belongs to the walks. The last of
    // the first walk is a write that the decoder does not wait for.
    assert_eq!(first, 4 + 2 * (accesses - 1) - 1);
}

#[test]
fn an_impossible_cache_is_refused() {
    let mut good = Tlb::new();
    good.test(0x0003_5000 | VALID | ATTRIBUTES, 0x0009_9000);
    assert!(good.valid());
    good.flush();
    assert!(good.valid());
    let changes: [fn(&mut Tlb); 4] = [
        |tlb| tlb.next[2] = 4,
        |tlb| tlb.entries[5][0].tag |= 1,
        |tlb| tlb.entries[5][0].frame |= 0x800,
        // An entry in the set of another address.
        |tlb| tlb.entries[4][0] = tlb.entries[5][0],
    ];
    for (index, change) in changes.into_iter().enumerate() {
        let mut tlb = good;
        change(&mut tlb);
        assert!(!tlb.valid(), "{index}");
    }
}

#[test]
fn peek_translate_is_side_effect_free_for_paging_tlb_and_unmapped_pages() {
    let mut b = paged(&[], 0);
    let cr2_before = b.r.cr2;

    // Paging disabled: identity mapping.
    b.r.cr0 &= !CR0_PG;
    let off = peek_translate(&b.r, &b.tlb, 0x0012_3456, |_| panic!("must not read"));
    assert_eq!(
        off,
        PeekTranslation {
            physical: Some(0x0012_3456),
            paging_enabled: false,
            from_tlb: false,
            user_allowed: true,
            writable: true,
            dirty: false,
        }
    );

    // Paging enabled, unmapped entry: returns None and leaves TLB and CR2 untouched.
    b.r.cr0 |= CR0_PG;
    let before_tlb = b.tlb;
    let missing_linear = 0x0003_4567;
    b.map(missing_linear & FRAME, 0);
    let miss = peek_translate(&b.r, &b.tlb, missing_linear, |at| {
        b.peek(0, at, Width::Dword)
    });
    assert_eq!(miss.physical, None);
    assert!(miss.paging_enabled && !miss.from_tlb);
    assert_eq!(b.tlb, before_tlb);
    assert_eq!(b.r.cr2, cr2_before);

    // Mapped page not yet in TLB: walks tables without setting A or D bits.
    let directory_addr = directory_entry(b.r.cr3, missing_linear);
    let table_addr = table_entry(b.peek(0, directory_addr, Width::Dword), missing_linear);
    b.poke(
        0,
        directory_addr,
        TABLE | crate::paging::PRESENT | USER | WRITABLE,
        Width::Dword,
    );
    b.poke(
        0,
        table_addr,
        0x0008_8000 | crate::paging::PRESENT | USER,
        Width::Dword,
    );
    let walked = peek_translate(&b.r, &b.tlb, missing_linear, |at| {
        b.peek(0, at, Width::Dword)
    });
    assert_eq!(
        walked,
        PeekTranslation {
            physical: Some(0x0008_8567),
            paging_enabled: true,
            from_tlb: false,
            user_allowed: true,
            writable: false,
            dirty: false,
        }
    );
    // Accessed and dirty bits remain clear in memory.
    assert_eq!(b.peek(0, directory_addr, Width::Dword) & ACCESSED, 0);
    assert_eq!(b.peek(0, table_addr, Width::Dword) & (ACCESSED | DIRTY), 0);
    assert_eq!(b.tlb, before_tlb);

    // Cached TLB hit takes precedence without reading memory.
    let mut tlb = Tlb::new();
    tlb.test(
        (missing_linear & FRAME) | VALID | TAG_DIRTY | TAG_USER | TAG_WRITABLE,
        0x0009_9000,
    );
    let cached = peek_translate(&b.r, &tlb, missing_linear, |_| panic!("must hit TLB"));
    assert_eq!(
        cached,
        PeekTranslation {
            physical: Some(0x0009_9567),
            paging_enabled: true,
            from_tlb: true,
            user_allowed: true,
            writable: true,
            dirty: true,
        }
    );
}
