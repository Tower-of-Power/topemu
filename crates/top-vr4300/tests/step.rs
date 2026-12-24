// SPDX-License-Identifier: MPL-2.0
//! Whole instructions through [`Cpu::step`]. Expected results are those of
//! n64-systemtest (reference 3 of the crate header) where a comment names one
//! of its files, relative to `src/tests/`; the others follow NEC's user's
//! manual U10504E.

use top_vr4300::cp0::{cause, status};
use top_vr4300::{Access, Bus, Cp0, Cpu, Delay, Exception, RESET_VECTOR, Register, Step};

/// Uncached window on the start of memory.
const BASE: u64 = 0xffff_ffff_a000_0000;
const GENERAL: u64 = 0xffff_ffff_8000_0180;

struct Ram {
    bytes: Vec<u8>,
    /// Kind, address and size of each request; `L` and `S` are whole lines.
    seen: Vec<(char, u32, u32)>,
    /// 1 when requests take time.
    wait: u32,
}

impl Bus for Ram {
    fn read(&mut self, physical: u32, bytes: u32) -> u64 {
        self.seen.push(('r', physical, bytes));
        let at = physical as usize;
        self.bytes[at..at + bytes as usize]
            .iter()
            .fold(0, |value, byte| value << 8 | u64::from(*byte))
    }

    fn write(&mut self, physical: u32, bytes: u32, value: u64) {
        self.seen.push(('w', physical, bytes));
        let at = physical as usize;
        let count = bytes as usize;
        self.bytes[at..at + count].copy_from_slice(&value.to_be_bytes()[8 - count..]);
    }

    fn read_line(&mut self, physical: u32, line: &mut [u64]) {
        let bytes = 8 * u32::try_from(line.len()).unwrap();
        assert_eq!(physical % bytes, 0);
        for (index, value) in (0..).zip(line) {
            *value = self.read(physical + 8 * index, 8);
            self.seen.pop();
        }
        self.seen.push(('L', physical, bytes));
    }

    fn write_line(&mut self, physical: u32, line: &[u64]) {
        let bytes = 8 * u32::try_from(line.len()).unwrap();
        assert_eq!(physical % bytes, 0);
        for (index, value) in (0..).zip(line) {
            self.write(physical + 8 * index, 8, *value);
            self.seen.pop();
        }
        self.seen.push(('S', physical, bytes));
    }

    /// Ten clocks for each request and one for each beat.
    fn clocks(&mut self, access: Access, _physical: u32) -> u32 {
        self.wait * (10 + access.beats())
    }
}

fn machine(program: &[u32]) -> (Cpu, Ram) {
    let mut cpu = Cpu::new(0x0b22);
    cpu.cp0.status = 0;
    cpu.registers.pc = BASE;
    let mut ram = Ram {
        bytes: vec![0; 0x1_0000],
        seen: Vec::new(),
        wait: 0,
    };
    for (index, word) in program.iter().enumerate() {
        ram.bytes[4 * index..4 * index + 4].copy_from_slice(&word.to_be_bytes());
    }
    (cpu, ram)
}

fn run(cpu: &mut Cpu, ram: &mut Ram, steps: usize) {
    for _ in 0..steps {
        assert!(
            matches!(cpu.step(ram), Step::Done(_)),
            "{:x}",
            cpu.registers.pc
        );
    }
}

const fn imm(row: u32, s: u32, t: u32, value: u16) -> u32 {
    row << 26 | s << 21 | t << 16 | value as u32
}

/// `ORI r3, r3, bit`.
const fn mark(bit: u16) -> u32 {
    imm(13, 3, 3, bit)
}

const NOP: u32 = 0;
const SYSCALL: u32 = 12;
const ERET: u32 = 16 << 26 | 1 << 25 | 0x18;

#[test]
fn power_on() {
    let cpu = Cpu::new(0x0b22);
    assert_eq!(cpu.registers.pc, RESET_VECTOR);
    assert_eq!(cpu.cp0.prid, 0x0b22);
}

#[test]
fn delay_slots() {
    // `BEQ r0, r0, +2`: the slot runs, the next instruction does not.
    let (mut cpu, mut ram) = machine(&[imm(4, 0, 0, 2), mark(1), mark(2), mark(4)]);
    run(&mut cpu, &mut ram, 3);
    assert_eq!(cpu.registers.get(3), 5);
    // `BNEL r0, r0, +2`: not taken, so the slot is cancelled.
    let (mut cpu, mut ram) = machine(&[imm(21, 0, 0, 2), mark(1), mark(2)]);
    run(&mut cpu, &mut ram, 2);
    assert_eq!(cpu.registers.get(3), 2);
}

#[test]
fn branch_in_a_delay_slot() {
    // jumps/conditionals.rs, "BGEZAL: Within delay slot of J". The jump is
    // at 0, its target at 0x1C, the inner branch counts from that target.
    for (condition, expected) in [(0, 769), (0xffff_ffff_ffff_0000, 1023)] {
        let mut program = vec![2 << 26 | 7, imm(1, 4, 17, 8), NOP, NOP, NOP, NOP, NOP];
        program.extend((0..10).map(|bit| mark(1 << bit)));
        let (mut cpu, mut ram) = machine(&program);
        cpu.registers.set(4, condition);
        while cpu.registers.pc != BASE + 4 * 17 {
            run(&mut cpu, &mut ram, 1);
        }
        assert_eq!(cpu.registers.get(3), expected);
        assert_eq!(cpu.registers.get(31), BASE + 0x1c + 4);
    }
}

#[test]
fn unaligned_load_raises() {
    // address_error_exception/mod.rs, plain and in a delay slot.
    let load = imm(35, 2, 0, 0);
    for (program, steps, faulting, bits) in [
        (vec![load], 0, 0, 0x10),
        (vec![imm(5, 1, 1, 2), load], 1, 0, 0x8000_0010),
    ] {
        let (mut cpu, mut ram) = machine(&program);
        let address = 0xffff_ffff_8012_3456;
        cpu.registers.set(2, address);
        run(&mut cpu, &mut ram, steps);
        assert_eq!(cpu.step(&mut ram), Step::Exception(Exception::AddressLoad));
        assert_eq!(cpu.registers.pc, GENERAL);
        assert_eq!(cpu.registers.delay, Delay::None);
        assert_eq!(cpu.cp0.epc, BASE + faulting);
        assert_eq!(cpu.cp0.cause, bits);
        assert_eq!(cpu.cp0.status, status::EXL);
        assert_eq!(cpu.cp0.bad_vaddr, address);
        let page = (address >> 13) << 4;
        assert_eq!(cpu.cp0.context, page & 0x7f_fff0);
        assert_eq!(cpu.cp0.x_context, page & 0x7fff_fff0 | 3 << 31);
        assert_eq!(cpu.cp0.entry_hi, 0, "address errors leave EntryHi");
    }
}

#[test]
fn unaligned_fetch_and_store_raise() {
    let (mut cpu, mut ram) = machine(&[imm(43, 2, 0, 0)]);
    cpu.registers.set(2, BASE + 2);
    assert_eq!(cpu.step(&mut ram), Step::Exception(Exception::AddressStore));
    cpu.cp0.status = 0;
    cpu.registers.pc = BASE + 2;
    assert_eq!(cpu.step(&mut ram), Step::Exception(Exception::AddressLoad));
    assert_eq!((cpu.cp0.epc, cpu.cp0.bad_vaddr), (BASE + 2, BASE + 2));
}

#[test]
fn system_call_and_return() {
    let (mut cpu, mut ram) = machine(&[SYSCALL, mark(1)]);
    ram.bytes[0x180..0x184].copy_from_slice(&ERET.to_be_bytes());
    assert_eq!(cpu.step(&mut ram), Step::Exception(Exception::Syscall));
    cpu.cp0.epc += 4;
    cpu.registers.ll_bit = true;
    run(&mut cpu, &mut ram, 2);
    assert_eq!(cpu.registers.get(3), 1);
    assert!(!cpu.registers.ll_bit);
    assert_eq!(cpu.cp0.status, 0);
}

#[test]
fn overflow_keeps_the_destination() {
    let add = 1 << 21 | 1 << 16 | 2 << 11 | 32;
    let (mut cpu, mut ram) = machine(&[add]);
    cpu.registers.set(1, 0x7fff_ffff);
    cpu.registers.set(2, 5);
    assert_eq!(cpu.step(&mut ram), Step::Exception(Exception::Overflow));
    assert_eq!(cpu.registers.get(2), 5);
}

#[test]
fn interrupts_wait_for_the_enable() {
    let (mut cpu, mut ram) = machine(&[NOP, imm(4, 0, 0, 2), NOP]);
    cpu.cp0.set_line(0, true);
    run(&mut cpu, &mut ram, 2);
    cpu.cp0.status = status::IE | 1 << (status::IM_SHIFT + 2);
    // Taken before the delay slot: `EPC` names the branch.
    assert_eq!(cpu.step(&mut ram), Step::Exception(Exception::Interrupt));
    assert_eq!(cpu.cp0.epc, BASE + 4);
    assert_ne!(cpu.cp0.cause & cause::BD, 0);
}

#[test]
fn unaligned_word_pair() {
    // LWL and LWR at an odd address, then SWL and SWR to another one.
    let program = [
        imm(34, 2, 5, 0),
        imm(38, 2, 5, 3),
        imm(42, 2, 5, 0x10),
        imm(46, 2, 5, 0x13),
    ];
    let (mut cpu, mut ram) = machine(&program);
    ram.bytes[0x1001..0x1005].copy_from_slice(&[0x92, 0x34, 0x56, 0x78]);
    cpu.registers.set(2, BASE + 0x1001);
    run(&mut cpu, &mut ram, 4);
    assert_eq!(cpu.registers.get(5), 0xffff_ffff_9234_5678);
    assert_eq!(ram.bytes[0x1010..0x1016], [0, 0x92, 0x34, 0x56, 0x78, 0]);
    let stores: Vec<_> = ram.seen.iter().filter(|access| access.0 == 'w').collect();
    assert_eq!(stores, [&('w', 0x1011, 3), &('w', 0x1014, 1)]);
}

#[test]
fn unaligned_double_pair() {
    let program = [
        imm(26, 2, 5, 0),
        imm(27, 2, 5, 7),
        imm(44, 2, 5, 0x10),
        imm(45, 2, 5, 0x17),
    ];
    let (mut cpu, mut ram) = machine(&program);
    let data = [0x91, 0x82, 0x73, 0x64, 0x55, 0x46, 0x37, 0x28];
    ram.bytes[0x1003..0x100b].copy_from_slice(&data);
    cpu.registers.set(2, BASE + 0x1003);
    run(&mut cpu, &mut ram, 4);
    assert_eq!(cpu.registers.get(5), u64::from_be_bytes(data));
    assert_eq!(ram.bytes[0x1013..0x101b], data);
    assert_eq!((ram.bytes[0x1012], ram.bytes[0x101b]), (0, 0));
}

#[test]
fn linked_pair() {
    let program = [imm(48, 2, 5, 0), imm(56, 2, 6, 0), imm(56, 2, 7, 0)];
    let (mut cpu, mut ram) = machine(&program);
    cpu.registers.set(2, BASE + 0x1230);
    cpu.registers.set(6, 0x1111);
    cpu.registers.set(7, 0x2222);
    run(&mut cpu, &mut ram, 2);
    assert_eq!(cpu.cp0.ll_addr, 0x123, "physical address bits 31..4");
    assert_eq!(cpu.registers.get(6), 1);
    // Without the link the store is skipped and reports 0.
    cpu.registers.ll_bit = false;
    run(&mut cpu, &mut ram, 1);
    assert_eq!(cpu.registers.get(7), 0);
    assert_eq!(ram.bytes[0x1232..0x1234], [0x11, 0x11]);
}

#[test]
fn moves_to_system_registers() {
    // MTC0 extends its word; DMFC0 shows all 64 bits.
    let epc = 14 << 11;
    let program = [
        16 << 26 | 4 << 21 | 5 << 16 | epc,
        16 << 26 | 1 << 21 | 6 << 16 | epc,
        16 << 26 | 7 << 16 | epc,
        16 << 26 | 5 << 21 | 8 << 16 | epc,
        16 << 26 | 7 << 16 | epc,
    ];
    let (mut cpu, mut ram) = machine(&program);
    cpu.registers.set(5, 0x1234_5678_8765_4321);
    cpu.registers.set(8, 0x1234_5678_0765_4321);
    run(&mut cpu, &mut ram, 3);
    assert_eq!(cpu.registers.get(6), 0xffff_ffff_8765_4321);
    assert_eq!(cpu.registers.get(7), 0xffff_ffff_8765_4321);
    run(&mut cpu, &mut ram, 2);
    assert_eq!(cpu.cp0.epc, 0x1234_5678_0765_4321);
    assert_eq!(cpu.registers.get(7), 0x0765_4321);
}

/// Maps the page pair at `0x0DEA_0000`: even page to physical 0x4000, valid
/// and writable; odd page invalid.
fn map_pair(cpu: &mut Cpu) {
    let mut entry = Cp0::default();
    entry.write(Register::EntryHi, 0x0dea_0000);
    entry.write(Register::EntryLo0, 4 << 6 | 3 << 3 | 0b111);
    entry.write(Register::EntryLo1, 1);
    cpu.tlb.write_entry(10, &entry);
}

#[test]
fn mapped_accesses() {
    // tlb/exceptions.rs: an invalid page uses the general vector, a missing
    // entry the refill vector (manual, table 6-3).
    let load = imm(35, 2, 5, 0);
    let (mut cpu, mut ram) = machine(&[load, load, load]);
    map_pair(&mut cpu);
    ram.bytes[0x4010..0x4014].copy_from_slice(&[1, 2, 3, 4]);
    cpu.cp0.entry_hi = 0x55;
    cpu.registers.set(2, 0x0dea_0010);
    run(&mut cpu, &mut ram, 1);
    assert_eq!(cpu.registers.get(5), 0x0102_0304);
    assert_eq!(ram.seen.last(), Some(&('L', 0x4010, 16)));

    for (address, vector) in [(0x0dea_1008, GENERAL), (0x0dec_1008, GENERAL - 0x180)] {
        cpu.cp0.status = 0;
        cpu.registers.pc = BASE + 4;
        cpu.registers.set(2, address);
        assert_eq!(cpu.step(&mut ram), Step::Exception(Exception::TlbLoad));
        assert_eq!(cpu.registers.pc, vector);
        assert_eq!(cpu.cp0.bad_vaddr, address);
        assert_eq!(cpu.cp0.context, (address >> 13) << 4);
        assert_eq!(cpu.cp0.x_context, (address >> 13) << 4);
        assert_eq!(cpu.cp0.entry_hi, address & !0x1fff | 0x55);
    }
}

#[test]
fn jump_links_before_its_slot_faults() {
    // tlb/exceptions.rs, "Execute mapped branch with has a non-mapped delay
    // slot": the last word of the mapped page is a JALR.
    let (mut cpu, mut ram) = machine(&[]);
    map_pair(&mut cpu);
    let jalr: u32 = 3 << 21 | 2 << 11 | 9;
    ram.bytes[0x4ffc..0x5000].copy_from_slice(&jalr.to_be_bytes());
    let fault = 0x0dea_1000;
    cpu.registers.pc = fault - 4;
    run(&mut cpu, &mut ram, 1);
    assert_eq!(cpu.step(&mut ram), Step::Exception(Exception::TlbLoad));
    assert_eq!(cpu.registers.get(2), fault + 4);
    assert_eq!((cpu.cp0.epc, cpu.cp0.bad_vaddr), (fault - 4, fault));
    assert_eq!(cpu.cp0.cause, 0x8000_0008);
}

#[test]
fn user_mode_limits() {
    // privilege/mod.rs. The program runs through a mapped page.
    let user = 2 << status::KSU_SHIFT;
    let dadd = 44;
    let addu = 33;
    let mfc0 = 16 << 26 | 12 << 11;
    let kernel_load = imm(35, 2, 5, 0);
    for (word, bits, expected) in [
        (dadd, user, Some(Exception::ReservedInstruction)),
        (dadd, user | status::UX, None),
        (addu, user, None),
        (mfc0, user, Some(Exception::CoprocessorUnusable)),
        (mfc0, user | status::CU0, None),
        (kernel_load, user, Some(Exception::AddressLoad)),
        (31 << 26, user, Some(Exception::ReservedInstruction)),
    ] {
        let (mut cpu, mut ram) = machine(&[]);
        map_pair(&mut cpu);
        ram.bytes[0x4000..0x4004].copy_from_slice(&u32::to_be_bytes(word));
        cpu.registers.pc = 0x0dea_0000;
        cpu.registers.set(2, BASE);
        cpu.cp0.status = bits;
        let step = cpu.step(&mut ram);
        match expected {
            Some(exception) => assert_eq!(step, Step::Exception(exception)),
            None => assert_eq!(step, Step::Done(1)),
        }
    }
}

#[test]
fn coprocessor_unusable_names_the_unit() {
    // cop_unusable/mod.rs: the unit number in `Cause.CE`.
    for (word, unit) in [(17 << 26, 1), (imm(49, 0, 0, 0), 1), (18 << 26, 2)] {
        let (mut cpu, mut ram) = machine(&[word]);
        assert_eq!(
            cpu.step(&mut ram),
            Step::Exception(Exception::CoprocessorUnusable)
        );
        assert_eq!(cpu.cp0.cause >> cause::CE_SHIFT & 3, unit);
        assert_eq!(cpu.cp0.cause >> 2 & 31, 11);
    }
    // An enabled unit that this crate does not have yet changes nothing.
    let (mut cpu, mut ram) = machine(&[18 << 26]);
    cpu.cp0.status = status::CU2;
    let before = cpu;
    assert_eq!(cpu.step(&mut ram), Step::Unsupported(18 << 26));
    assert_eq!(cpu, before);
}

#[test]
fn steps_report_clocks_and_drive_the_timer() {
    let mult = 1 << 21 | 1 << 16 | 0x18;
    let (mut cpu, mut ram) = machine(&[mult, NOP]);
    cpu.cp0.compare = 3;
    let random = cpu.cp0.random;
    assert_eq!(cpu.step(&mut ram), Step::Done(5));
    assert_eq!((cpu.cp0.count, cpu.cp0.random), (2, random - 1));
    assert_eq!(cpu.step(&mut ram), Step::Done(1));
    assert_ne!(cpu.cp0.cause & cause::IP7, 0);
}

/// A coprocessor 1 word: format, `ft`, `fs`, `fd` and function.
const fn float(kind: u32, target: u32, source: u32, dest: u32, funct: u32) -> u32 {
    17 << 26 | kind << 21 | target << 16 | source << 11 | dest << 6 | funct
}

#[test]
fn floating_point_memory_and_branch() {
    // full_vs_half_mode.rs, `LWC1InHalfMode` and `SWC1InHalfMode`: an odd
    // number is the upper half of the even register below it.
    let (mut cpu, mut ram) = machine(&[
        imm(49, 2, 0, 4),         // lwc1 f0, 4(r2)
        imm(49, 2, 1, 0),         // lwc1 f1, 0(r2)
        imm(61, 2, 1, 8),         // sdc1 f1, 8(r2)
        imm(57, 2, 1, 16),        // swc1 f1, 16(r2)
        imm(53, 2, 3, 8),         // ldc1 f3, 8(r2)
        float(16, 0, 0, 4, 0),    // add.s f4, f0, f0
        float(16, 0, 0, 0, 0x32), // c.eq.s f0, f0
        imm(17, 8, 1, 2),         // bc1t +2
        mark(1),
        mark(2),
        mark(4),
    ]);
    cpu.cp0.status = status::CU1;
    cpu.registers.set(2, BASE + 0x100);
    let value = 0x3f80_0000_4000_0000_u64;
    ram.bytes[0x100..0x108].copy_from_slice(&value.to_be_bytes());
    run(&mut cpu, &mut ram, 5);
    assert_eq!((cpu.registers.fpr[0], cpu.registers.fpr[2]), (value, value));
    assert_eq!(ram.bytes[0x108..0x110], value.to_be_bytes());
    assert_eq!(ram.bytes[0x110..0x114], value.to_be_bytes()[..4]);
    // Table 7-14 of the manual: three clocks.
    assert_eq!(cpu.step(&mut ram), Step::Done(3));
    assert_eq!(cpu.registers.fpr[4], 0x4080_0000);
    run(&mut cpu, &mut ram, 4);
    assert_eq!(cpu.registers.get(3), 5);
}

#[test]
fn floating_point_exception_and_alignment() {
    let subnormal = float(16, 0, 0, 4, 5); // abs.s f4, f0
    let (mut cpu, mut ram) = machine(&[subnormal, imm(61, 2, 0, 4)]);
    cpu.cp0.status = status::CU1;
    cpu.registers.fpr[0] = 1;
    cpu.registers.set(2, BASE);
    assert_eq!(
        cpu.step(&mut ram),
        Step::Exception(Exception::FloatingPoint)
    );
    assert_eq!((cpu.registers.pc, cpu.cp0.epc), (GENERAL, BASE));
    assert_eq!(cpu.cp0.cause >> cause::CE_SHIFT & 3, 0);
    assert_eq!(cpu.registers.fcr31, 1 << 17);
    cpu.cp0.status = status::CU1;
    cpu.registers.pc = BASE + 4;
    assert_eq!(cpu.step(&mut ram), Step::Exception(Exception::AddressStore));
}

#[test]
fn every_width() {
    // (load, store, bytes, value of the bytes fe dc ba 98 76 54 32 10)
    for (load, store, bytes, expected) in [
        (32, 40, 1, 0xffff_ffff_ffff_fffe),
        (36, 40, 1, 0xfe),
        (33, 41, 2, 0xffff_ffff_ffff_fedc),
        (37, 41, 2, 0xfedc),
        (35, 43, 4, 0xffff_ffff_fedc_ba98),
        (39, 43, 4, 0xfedc_ba98),
        (55, 63, 8, 0xfedc_ba98_7654_3210),
    ] {
        let (mut cpu, mut ram) = machine(&[imm(load, 2, 5, 0), imm(store, 2, 5, 0x10)]);
        let data = 0xfedc_ba98_7654_3210_u64.to_be_bytes();
        ram.bytes[0x100..0x108].copy_from_slice(&data);
        cpu.registers.set(2, BASE + 0x100);
        run(&mut cpu, &mut ram, 2);
        assert_eq!(cpu.registers.get(5), expected, "{load}");
        assert_eq!(ram.bytes[0x110..0x110 + bytes], data[..bytes], "{store}");
        assert!(
            ram.bytes[0x110 + bytes..0x120]
                .iter()
                .all(|byte| *byte == 0)
        );
        if bytes == 1 {
            continue;
        }
        for (row, exception) in [
            (load, Exception::AddressLoad),
            (store, Exception::AddressStore),
        ] {
            let (mut cpu, mut ram) = machine(&[imm(row, 2, 5, 0)]);
            cpu.registers.set(2, BASE + 0x101);
            assert_eq!(cpu.step(&mut ram), Step::Exception(exception), "{row}");
        }
    }
}

#[test]
fn traps_and_calls_in_and_out_of_a_delay_slot() {
    // r1 = -1 and r2 = 1; the register forms compare r1 with r2, the
    // immediate forms compare r1 with -1 or 1.
    let register = |funct: u32| 1 << 21 | 2 << 16 | funct;
    let immediate = |form, value| imm(1, 1, form, value);
    let trap = Exception::Trap;
    for (word, exception) in [
        (register(0x32), trap),           // tlt
        (register(0x31), trap),           // tgeu
        (register(0x36), trap),           // tne
        (2 << 21 | 1 << 16 | 0x30, trap), // tge
        (2 << 21 | 1 << 16 | 0x33, trap), // tltu
        (1 << 21 | 1 << 16 | 0x34, trap), // teq
        (immediate(8, u16::MAX), trap),   // tgei
        (immediate(9, 1), trap),          // tgeiu
        (immediate(10, 1), trap),         // tlti
        (imm(1, 2, 11, u16::MAX), trap),  // tltiu
        (immediate(12, u16::MAX), trap),  // teqi
        (immediate(14, 1), trap),         // tnei
        (SYSCALL, Exception::Syscall),
        (0x0d, Exception::Breakpoint),
    ] {
        for in_slot in [false, true] {
            let program = if in_slot {
                vec![imm(4, 0, 0, 2), word]
            } else {
                vec![word]
            };
            let (mut cpu, mut ram) = machine(&program);
            cpu.registers.set(1, u64::MAX);
            cpu.registers.set(2, 1);
            run(&mut cpu, &mut ram, usize::from(in_slot));
            let step = cpu.step(&mut ram);
            assert_eq!(step, Step::Exception(exception), "{word:x}");
            assert_eq!((cpu.registers.pc, cpu.cp0.epc), (GENERAL, BASE));
            assert_eq!(cpu.cp0.cause & cause::BD != 0, in_slot);
            assert_eq!(cpu.cp0.cause >> 2 & 31, exception.code());
        }
    }
}

#[test]
fn every_interrupt_mask() {
    let ready = status::IE | 0xff << status::IM_SHIFT;
    for line in 0..8 {
        let mask = 1 << (status::IM_SHIFT + line);
        for (bits, taken) in [
            (ready, true),
            (status::IE | mask, true),
            (ready & !mask, false),
            (ready & !status::IE, false),
            (ready | status::EXL, false),
            (ready | status::ERL, false),
        ] {
            let (mut cpu, mut ram) = machine(&[mark(1)]);
            // The two lowest are bits that software sets itself.
            cpu.cp0.cause = 1 << (8 + line);
            cpu.cp0.status = bits;
            let step = cpu.step(&mut ram);
            let interrupt = Step::Exception(Exception::Interrupt);
            assert_eq!(step == interrupt, taken, "{line} {bits:x}");
            assert_eq!(cpu.registers.get(3), u64::from(!taken));
        }
    }
}

#[test]
fn soft_reset_and_non_maskable_interrupt() {
    for enter in [Cpu::soft_reset, Cpu::non_maskable_interrupt] {
        for steps in [0, 1] {
            let (mut cpu, mut ram) = machine(&[imm(4, 0, 0, 2), NOP]);
            cpu.registers.set(7, 7);
            run(&mut cpu, &mut ram, steps);
            enter(&mut cpu);
            assert_eq!(cpu.registers.pc, RESET_VECTOR);
            // The branch, also when its delay slot is next.
            assert_eq!(cpu.cp0.error_epc, BASE);
            assert_eq!(cpu.registers.delay, Delay::None);
            assert_eq!(cpu.registers.get(7), 7, "registers are kept");
            let bits = status::ERL | status::BEV | status::SR;
            assert_eq!(cpu.cp0.status, bits);
        }
    }
}

#[test]
fn wide_addresses() {
    // tlb64/exceptions.rs: a miss uses the second refill vector, and the
    // region reaches `XContext` and `EntryHi`. A hole is an address error.
    let refill = GENERAL - 0x100;
    for (address, expected) in [
        (0x0000_00ff_8000_0004, Some(refill)),
        (0x4000_0080_0020_fff4, Some(refill)),
        (0xc000_00ff_7fff_fffc, Some(refill)),
        (0xc000_00ff_8000_0000, None),
        (0x4000_0100_0020_fff4, None),
    ] {
        let (mut cpu, mut ram) = machine(&[imm(35, 2, 5, 0)]);
        cpu.cp0.status = status::KX;
        cpu.registers.set(2, address);
        let step = cpu.step(&mut ram);
        let page = (address >> 13) << 4;
        assert_eq!(cpu.cp0.bad_vaddr, address);
        assert_eq!(cpu.cp0.x_context, address >> 62 << 31 | page & 0x7fff_fff0);
        if let Some(vector) = expected {
            assert_eq!(step, Step::Exception(Exception::TlbLoad));
            assert_eq!(cpu.registers.pc, vector);
            assert_eq!(cpu.cp0.entry_hi, address & 0xc000_00ff_ffff_e000);
        } else {
            assert_eq!(step, Step::Exception(Exception::AddressLoad));
            assert_eq!(cpu.registers.pc, GENERAL);
            assert_eq!(cpu.cp0.entry_hi, 0);
        }
    }
    // A window that is not cached, whatever `Config.K0` says.
    for (address, request) in [
        (0x9000_0000_0000_0100, ('r', 0x100, 4)),
        (0x9800_0000_0000_0100, ('L', 0x100, 16)),
    ] {
        let (mut cpu, mut ram) = machine(&[imm(35, 2, 5, 0)]);
        cpu.cp0.status = status::KX;
        cpu.cp0.config = 2;
        cpu.registers.set(2, address);
        run(&mut cpu, &mut ram, 1);
        assert_eq!(ram.seen.last(), Some(&request));
    }
}

/// Cached window on the start of memory.
const CACHED: u64 = 0xffff_ffff_8000_0000;

/// `CACHE` with register 2 as the base: the cache (0 instructions, 1 data)
/// and the operation.
const fn cache(which: u32, code: u32) -> u32 {
    imm(47, 2, code << 2 | which, 0)
}

/// Runs one instruction from the uncached window.
fn one(cpu: &mut Cpu, ram: &mut Ram, word: u32) {
    ram.bytes[..4].copy_from_slice(&word.to_be_bytes());
    cpu.registers.pc = BASE;
    run(cpu, ram, 1);
}

fn word(ram: &Ram, at: usize) -> u32 {
    u32::from_be_bytes(ram.bytes[at..at + 4].try_into().unwrap())
}

const LOAD: u32 = imm(35, 2, 5, 0);
const STORE: u32 = imm(43, 2, 6, 0);

#[test]
fn data_cache_holds_loads_and_stores() {
    // cop0/dcache_cache.rs.
    let (mut cpu, mut ram) = machine(&[]);
    cpu.registers.set(2, CACHED + 0x1230);
    ram.bytes[0x1230..0x1234].copy_from_slice(&[1, 2, 3, 4]);
    one(&mut cpu, &mut ram, LOAD);
    assert_eq!(cpu.registers.get(5), 0x0102_0304);
    // Memory changes; the line does not, until it is made invalid.
    ram.bytes[0x1230..0x1234].copy_from_slice(&[5, 6, 7, 8]);
    one(&mut cpu, &mut ram, LOAD);
    assert_eq!(cpu.registers.get(5), 0x0102_0304);
    one(&mut cpu, &mut ram, cache(1, 4));
    one(&mut cpu, &mut ram, LOAD);
    assert_eq!(cpu.registers.get(5), 0x0506_0708);

    // A store reaches memory with each of the operations that write back.
    for (code, valid) in [(6, true), (5, false), (0, false)] {
        cpu.registers.set(6, 0xaa00 + u64::from(code));
        let before = word(&ram, 0x1230);
        one(&mut cpu, &mut ram, STORE);
        assert_eq!(word(&ram, 0x1230), before);
        one(&mut cpu, &mut ram, cache(1, code));
        assert_eq!(ram.seen.last(), Some(&('S', 0x1230, 16)));
        assert_eq!(word(&ram, 0x1230), 0xaa00 + code);
        // The page number stays; a clean line reads as dirty.
        one(&mut cpu, &mut ram, cache(1, 1));
        let state = if valid { 3 << 6 } else { 0 };
        assert_eq!(cpu.cp0.tag_lo, 1 << 8 | state);
        // Nothing is left to write.
        ram.seen.clear();
        one(&mut cpu, &mut ram, cache(1, 0));
        assert_eq!(ram.seen, [('r', 0, 4)]);
    }

    // Hit_Invalidate loses the store.
    one(&mut cpu, &mut ram, STORE);
    one(&mut cpu, &mut ram, cache(1, 4));
    one(&mut cpu, &mut ram, LOAD);
    assert_eq!(cpu.registers.get(5), 0xaa00);
}

#[test]
fn data_lines_replace_each_other() {
    // Manual, section 11.3.2. The addresses are 8 KiB apart.
    let (mut cpu, mut ram) = machine(&[]);
    cpu.registers.set(6, 0x1111_2222);
    cpu.registers.set(2, CACHED + 0x3454);
    one(&mut cpu, &mut ram, STORE);
    assert_eq!(ram.seen.last(), Some(&('L', 0x3450, 16)));
    cpu.registers.set(2, CACHED + 0x5458);
    ram.seen.clear();
    one(&mut cpu, &mut ram, LOAD);
    let expected = [('r', 0, 4), ('S', 0x3450, 16), ('L', 0x5450, 16)];
    assert_eq!(ram.seen, expected);
    assert_eq!(word(&ram, 0x3454), 0x1111_2222);
    assert_eq!(word(&ram, 0x3450), 0);

    // Create_Dirty_Exclusive writes the old line back and loads nothing.
    one(&mut cpu, &mut ram, STORE);
    cpu.registers.set(2, CACHED + 0x7450);
    ram.seen.clear();
    one(&mut cpu, &mut ram, cache(1, 3));
    assert_eq!(ram.seen, [('r', 0, 4), ('S', 0x5450, 16)]);
    one(&mut cpu, &mut ram, cache(1, 1));
    assert_eq!(cpu.cp0.tag_lo, 7 << 8 | 3 << 6);
    one(&mut cpu, &mut ram, STORE);
    one(&mut cpu, &mut ram, cache(1, 6));
    assert_eq!(word(&ram, 0x7450), 0x1111_2222);
}

#[test]
fn cached_stores_of_every_size() {
    // The same stores in both windows give the same memory.
    let forms: [(u32, &[u32]); 8] = [
        (40, &[0, 1, 2, 3, 4, 5, 6, 7]),
        (41, &[0, 2, 4, 6]),
        (43, &[0, 4]),
        (63, &[0]),
        (42, &[0, 1, 2, 3, 4, 5, 6, 7]),
        (46, &[0, 1, 2, 3, 4, 5, 6, 7]),
        (44, &[0, 1, 2, 3, 4, 5, 6, 7]),
        (45, &[0, 1, 2, 3, 4, 5, 6, 7]),
    ];
    for (row, offsets) in forms {
        for offset in offsets {
            for half in [0, 8] {
                let result = [BASE, CACHED].map(|window| {
                    let (mut cpu, mut ram) = machine(&[]);
                    ram.bytes[0x2000..0x2010].fill(0x5a);
                    cpu.registers.set(6, 0x0123_4567_89ab_cdef);
                    cpu.registers
                        .set(2, window + 0x2000 + u64::from(half + offset));
                    one(&mut cpu, &mut ram, imm(row, 2, 6, 0));
                    cpu.registers.set(2, CACHED + 0x2000);
                    one(&mut cpu, &mut ram, cache(1, 0));
                    ram.bytes[0x2000..0x2010].to_vec()
                });
                assert_eq!(result[0], result[1], "row {row}, offset {offset}");
            }
        }
    }
}

#[test]
fn instruction_cache_keeps_its_line() {
    // cop0/icache_functional.rs.
    let (mut cpu, mut ram) = machine(&[]);
    let at = 0x2340;
    let execute = |cpu: &mut Cpu, ram: &mut Ram| {
        cpu.registers.set(3, 0);
        cpu.registers.pc = CACHED + 0x2344;
        run(cpu, ram, 1);
        cpu.registers.get(3)
    };
    let patch = |ram: &mut Ram, value: u16| {
        ram.bytes[at + 4..at + 8].copy_from_slice(&mark(value).to_be_bytes());
    };
    cpu.registers.set(2, CACHED + 0x2344);
    patch(&mut ram, 0x1111);
    assert_eq!(execute(&mut cpu, &mut ram), 0x1111);
    assert_eq!(ram.seen, [('L', 0x2340, 32)]);
    patch(&mut ram, 0x2222);
    assert_eq!(execute(&mut cpu, &mut ram), 0x1111);
    // Hit_Write_Back pushes the old line out and keeps it.
    one(&mut cpu, &mut ram, cache(0, 6));
    assert_eq!(word(&ram, at + 4), mark(0x1111));
    assert_eq!(execute(&mut cpu, &mut ram), 0x1111);
    // Hit_Invalidate, Index_Invalidate and Fill make a change visible.
    for (code, value) in [(4, 0x3333), (0, 0x4444), (5, 0x5555)] {
        patch(&mut ram, value);
        one(&mut cpu, &mut ram, cache(0, code));
        assert_eq!(execute(&mut cpu, &mut ram), u64::from(value));
    }
}

#[test]
fn cache_tags_are_stored_and_loaded() {
    // cop0/icache_cache.rs and cop0/dcache_cache.rs.
    let (mut cpu, mut ram) = machine(&[]);
    cpu.registers.set(2, CACHED + 0x1000);
    for (which, state) in [(0, 2 << 6), (1, 3 << 6)] {
        let tag = 1 << 8 | state;
        for invalidate in [0, 4] {
            cpu.cp0.tag_lo = tag;
            one(&mut cpu, &mut ram, cache(which, 2));
            cpu.cp0.tag_lo = 0;
            one(&mut cpu, &mut ram, cache(which, 1));
            assert_eq!(cpu.cp0.tag_lo, tag);
            one(&mut cpu, &mut ram, cache(which, invalidate));
            one(&mut cpu, &mut ram, cache(which, 1));
            assert_eq!(cpu.cp0.tag_lo, 1 << 8);
        }
    }
    // An operation on another page misses.
    cpu.cp0.tag_lo = 9 << 8 | 3 << 6;
    one(&mut cpu, &mut ram, cache(1, 2));
    one(&mut cpu, &mut ram, cache(1, 4));
    one(&mut cpu, &mut ram, cache(1, 1));
    assert_eq!(cpu.cp0.tag_lo, 9 << 8 | 3 << 6);
}

#[test]
fn requests_and_their_clocks() {
    assert_eq!(Access::Fetch.beats(), 1);
    assert_eq!(Access::Read(8).beats(), 2);
    assert_eq!((Access::Write(1).beats(), Access::Write(7).beats()), (1, 2));
    assert_eq!(Access::InstructionFill.beats(), 8);
    assert_eq!(Access::DataWriteBack.beats(), 4);
    let (mut cpu, mut ram) = machine(&[LOAD, LOAD]);
    ram.wait = 1;
    cpu.registers.set(2, CACHED + 0x1000);
    // The fetch is one beat; the line of the first load is four.
    assert_eq!(cpu.step(&mut ram), Step::Done(1 + 11 + 14));
    assert_eq!(cpu.step(&mut ram), Step::Done(1 + 11));
}

#[test]
fn neighbours_wait_for_each_other() {
    // Manual, sections 4.6.5 and 4.6.7. Clocks of the second instruction.
    let add = |s: u32, t: u32| s << 21 | t << 16 | 7 << 11 | 0x21;
    let single = |ft: u32, fs: u32| 17 << 26 | 16 << 21 | ft << 16 | fs << 11 | 5;
    let mtc1 = |rt: u32, fs: u32| 17 << 26 | 4 << 21 | rt << 16 | fs << 11;
    let load = imm(35, 2, 5, 0);
    let float_load = imm(49, 2, 5, 0);
    let store = imm(43, 2, 6, 0);
    let float_store = |ft: u32| imm(57, 2, ft, 0);
    for (first, second, window, clocks) in [
        // A general register as either source, as store data, as a base.
        (load, add(5, 0), BASE, 2),
        (load, add(0, 5), BASE, 2),
        (load, add(6, 6), BASE, 1),
        (load, imm(43, 2, 5, 0), BASE, 2),
        (load, mtc1(5, 0), BASE, 2),
        // Loaded immediates and register 0 are not waited for.
        (load, imm(15, 0, 5, 1), BASE, 1),
        (imm(35, 2, 0, 0), add(0, 0), BASE, 1),
        // The unaligned load merges into its register.
        (load, imm(34, 2, 5, 0), BASE, 2),
        // Floating-point registers; ABS.S has one source.
        (float_load, single(0, 5), BASE, 2),
        (float_load, single(5, 1), BASE, 1),
        (float_load, float_store(5), BASE, 2),
        (mtc1(6, 5), single(0, 5), BASE, 2),
        (mtc1(6, 4), single(0, 5), BASE, 1),
        // The data cache is busy after a store.
        (store, load, CACHED, 2),
        (store, store, CACHED, 2),
        (store, cache(1, 1), CACHED, 2),
        (store, add(5, 5), CACHED, 1),
        (store, load, BASE, 1),
        (load, load, CACHED, 1),
    ] {
        let (mut cpu, mut ram) = machine(&[first, second]);
        cpu.cp0.status = status::CU1 | status::FR;
        cpu.registers.set(2, window + 0x1000);
        run(&mut cpu, &mut ram, 1);
        let step = cpu.step(&mut ram);
        assert_eq!(step, Step::Done(clocks), "{first:x} {second:x}");
    }
    // With half of the registers, 4 and 5 are one.
    let (mut cpu, mut ram) = machine(&[mtc1(6, 5), single(0, 4)]);
    cpu.cp0.status = status::CU1;
    run(&mut cpu, &mut ram, 1);
    assert_eq!(cpu.step(&mut ram), Step::Done(2));
    // Only the next instruction waits.
    let (mut cpu, mut ram) = machine(&[load, NOP, add(5, 5)]);
    cpu.registers.set(2, BASE + 0x1000);
    run(&mut cpu, &mut ram, 2);
    assert_eq!(cpu.step(&mut ram), Step::Done(1));
}

#[test]
fn a_write_to_wired_resets_random_one_instruction_late() {
    // cop0/mod.rs of n64-systemtest: `RandomDecrement`, `RandomMasking` and
    // `RandomReadEarly`.
    let write = |source: u32| 16 << 26 | 4 << 21 | source << 16 | 6 << 11; // mtc0 rN, Wired
    let read = |dest: u32| 16 << 26 | dest << 16 | 1 << 11; // mfc0 rN, Random
    let reads = |bound: u64, program: &[u32]| {
        let (mut cpu, mut ram) = machine(program);
        cpu.registers.set(1, bound);
        cpu.registers.set(2, 5);
        run(&mut cpu, &mut ram, program.len());
        (cpu.registers.get(5), cpu.registers.get(6))
    };
    for (bound, wait, expected) in [(0, 2, 30), (0, 5, 27), (30, 3, 31)] {
        let mut program = vec![write(1)];
        program.resize(1 + wait, NOP);
        program.push(read(5));
        assert_eq!(reads(bound, &program).0, expected);
    }
    for (wait, expected) in [(0, 29), (1, 31)] {
        let mut program = vec![write(1)];
        program.resize(12, NOP);
        program.extend([read(5), NOP, NOP, write(2)]);
        program.resize(16 + wait, NOP);
        program.push(read(6));
        assert_eq!(reads(20, &program), (21, expected));
    }
}
