// SPDX-License-Identifier: MPL-2.0
//! Unit tests. Citation numbers are those of the crate header.

extern crate std;

#[path = "model_tests.rs"]
mod model;

use std::{vec, vec::Vec};

use crate::{
    Bus, Chip, Cpu, Event, FORMS, Fetched, Form, INTERRUPT_ENTRY_CLOCKS, Registers, SALC_CLOCKS,
    Seg, Step,
    regs::{AF, CF, DF, IF, MD, OF, PF, SF, TF, ZF, gpr},
    table::{modrm_bytes, trailing_bytes},
};

/// What an interrupt entry adds to the counts \[4] lists for `INT`, `INTO`
/// and `BOUND`, which leave the interrupt processing out. `test-measured`
/// \[7] (U-4360).
const INTERRUPT_SEQUENCE_CLOCKS: u32 = 32;

std::thread_local! {
    static CODE_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The processor took a byte from its queue.
pub(crate) fn count_code_byte() {
    CODE_BYTES.set(CODE_BYTES.get() + 1);
}

const CODE_SEGMENT: u16 = 0x1000;
const CODE_OFFSET: u16 = 0x0100;
const CODE_BASE: u32 = 0x1_0100;
const DATA_SEGMENT: u16 = 0x2000;
const STACK_SEGMENT: u16 = 0x3000;
const EXTRA_SEGMENT: u16 = 0x4000;
const STACK_TOP: u16 = 0x0800;

/// A megabyte of memory, 64 KiB of ports and a log of what happened.
struct TestBus {
    memory: Vec<u8>,
    ports: Vec<u8>,
    reads: Vec<u32>,
    writes: Vec<(u32, u8)>,
    port_writes: Vec<(u16, u8)>,
    vector: u8,
    acknowledged: u32,
    wait: u32,
    fetch_wait: u32,
}

impl TestBus {
    fn new() -> Self {
        Self {
            memory: vec![0; 0x10_0000],
            ports: vec![0; 0x1_0000],
            reads: Vec::new(),
            writes: Vec::new(),
            port_writes: Vec::new(),
            vector: 0x40,
            acknowledged: 0,
            wait: 0,
            fetch_wait: 0,
        }
    }

    fn load(&mut self, address: u32, bytes: &[u8]) {
        let at = address as usize;
        self.memory[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn word(&self, address: u32) -> u16 {
        let at = address as usize;
        u16::from_le_bytes([self.memory[at], self.memory[at + 1]])
    }

    fn set_word(&mut self, address: u32, value: u16) {
        self.load(address, &value.to_le_bytes());
    }

    /// Point an interrupt vector at `segment:offset`.
    fn set_vector(&mut self, vector: u8, segment: u16, offset: u16) {
        let at = u32::from(vector) * 4;
        self.set_word(at, offset);
        self.set_word(at + 2, segment);
    }
}

impl Bus for TestBus {
    fn fetch(&mut self, address: u32) -> Fetched {
        let byte = |address: u32| self.memory[(address & 0xf_ffff) as usize];
        Fetched {
            low: byte(address),
            high: (address & 1 == 0).then(|| byte(address + 1)),
            wait: self.fetch_wait,
        }
    }

    fn read(&mut self, address: u32, _clock: u32) -> u8 {
        self.reads.push(address);
        self.memory[address as usize]
    }

    fn write(&mut self, address: u32, value: u8, _clock: u32) {
        self.writes.push((address, value));
        self.memory[address as usize] = value;
    }

    fn port_in(&mut self, port: u16, _clock: u32) -> u8 {
        self.ports[usize::from(port)]
    }

    fn port_out(&mut self, port: u16, value: u8, _clock: u32) {
        self.port_writes.push((port, value));
        self.ports[usize::from(port)] = value;
    }

    fn interrupt_acknowledge(&mut self) -> u8 {
        self.acknowledged += 1;
        self.vector
    }

    fn take_wait(&mut self) -> u32 {
        core::mem::take(&mut self.wait)
    }
}

/// A processor about to run `code`, with the four segments apart from each
/// other and from the vector table.
fn machine_on(chip: Chip, code: &[u8]) -> (Cpu, TestBus) {
    let mut cpu = Cpu::new(chip);
    cpu.regs.set_seg(Seg::Cs, CODE_SEGMENT);
    cpu.regs.set_seg(Seg::Ds, DATA_SEGMENT);
    cpu.regs.set_seg(Seg::Ss, STACK_SEGMENT);
    cpu.regs.set_seg(Seg::Es, EXTRA_SEGMENT);
    cpu.regs.ip = CODE_OFFSET;
    cpu.regs.gpr[gpr::SP] = STACK_TOP;
    let mut bus = TestBus::new();
    bus.load(CODE_BASE, code);
    (cpu, bus)
}

fn machine(code: &[u8]) -> (Cpu, TestBus) {
    machine_on(Chip::Sphinx, code)
}

fn data(offset: u16) -> u32 {
    Registers::physical(DATA_SEGMENT, offset)
}

fn stack(offset: u16) -> u32 {
    Registers::physical(STACK_SEGMENT, offset)
}

fn extra(offset: u16) -> u32 {
    Registers::physical(EXTRA_SEGMENT, offset)
}

/// Run `code` for one step with `setup` applied first.
fn run_with(code: &[u8], setup: impl FnOnce(&mut Cpu, &mut TestBus)) -> (Cpu, TestBus, Step) {
    let (mut cpu, mut bus) = machine(code);
    setup(&mut cpu, &mut bus);
    let step = cpu.step(&mut bus, false);
    (cpu, bus, step)
}

fn run(code: &[u8]) -> (Cpu, TestBus, Step) {
    run_with(code, |_, _| {})
}

const ARITHMETIC: u16 = CF | PF | AF | ZF | SF | OF;

fn arithmetic(cpu: &Cpu) -> u16 {
    cpu.regs.flags & ARITHMETIC
}

// --- Register file -------------------------------------------------------

/// Reset state of \[5]: `CS = 0xFFFF`, `IP = 0`, the other segments zero,
/// flags `0xF002`. The first instruction is therefore fetched at `0xFFFF0`.
#[test]
fn reset_state() {
    let cpu = Cpu::new(Chip::Aswan);
    assert_eq!(cpu.regs.seg(Seg::Cs), 0xffff);
    assert_eq!(cpu.regs.ip, 0);
    assert_eq!(cpu.regs.seg(Seg::Es), 0);
    assert_eq!(cpu.regs.seg(Seg::Ss), 0);
    assert_eq!(cpu.regs.seg(Seg::Ds), 0);
    assert_eq!(cpu.regs.flags, 0xf002);
    let mut cpu = cpu;
    let mut bus = TestBus::new();
    // INC AX.
    bus.load(0xf_fff0, &[0x40]);
    cpu.step(&mut bus, false);
    assert_eq!(cpu.regs.gpr[gpr::AX], 1);
}

/// A physical address is `segment * 16 + offset` cut to 20 bits \[1].
#[test]
fn physical_address_wraps_at_one_megabyte() {
    assert_eq!(Registers::physical(0x1234, 0x0005), 0x1_2345);
    assert_eq!(Registers::physical(0xffff, 0x0010), 0x0_0000);
    assert_eq!(Registers::physical(0xffff, 0xffff), 0x0_ffef);
}

/// Flag bits 14..12 and 1 read as one and bits 5 and 3 as zero, whatever is
/// popped into the flag word \[3].
#[test]
fn fixed_flag_bits() {
    // POPF.
    let (cpu, _, _) = run_with(&[0x9d], |cpu, bus| {
        cpu.regs.gpr[gpr::SP] = STACK_TOP - 2;
        bus.set_word(stack(STACK_TOP - 2), 0x0000);
    });
    assert_eq!(cpu.regs.flags, 0x7002);
    let (cpu, _, _) = run_with(&[0x9d], |cpu, bus| {
        cpu.regs.gpr[gpr::SP] = STACK_TOP - 2;
        bus.set_word(stack(STACK_TOP - 2), 0xffff);
    });
    assert_eq!(cpu.regs.flags, 0xffd7);
    // LAHF shows the fixed bits of the low byte: bit 1 set, bits 5 and 3 clear.
    let (cpu, _, _) = run_with(&[0x9f], |cpu, _| cpu.regs.set_flags(0x00ff));
    assert_eq!(cpu.regs.reg8(4), 0xd7);
}

/// Byte registers in encoding order: `AL CL DL BL AH CH DH BH`.
#[test]
fn byte_register_encoding() {
    // MOV r8, imm8 for each of the eight encodings.
    let (mut cpu, mut bus) = machine(&[
        0xb0, 0x01, 0xb1, 0x02, 0xb2, 0x03, 0xb3, 0x04, 0xb4, 0x05, 0xb5, 0x06, 0xb6, 0x07, 0xb7,
        0x08,
    ]);
    for _ in 0..8 {
        cpu.step(&mut bus, false);
    }
    assert_eq!(cpu.regs.gpr[gpr::AX], 0x0501);
    assert_eq!(cpu.regs.gpr[gpr::CX], 0x0602);
    assert_eq!(cpu.regs.gpr[gpr::DX], 0x0703);
    assert_eq!(cpu.regs.gpr[gpr::BX], 0x0804);
}

// --- Flag arithmetic -----------------------------------------------------

/// `ADD AL, imm8` and `SUB AL, imm8` against hand-computed results.
#[test]
fn byte_add_and_subtract_flags() {
    let add = |al: u8, operand: u8| {
        let (cpu, _, _) = run_with(&[0x04, operand], |cpu, _| cpu.regs.set_reg8(0, al));
        (cpu.regs.reg8(0), arithmetic(&cpu))
    };
    assert_eq!(add(0x7f, 0x01), (0x80, OF | SF | AF));
    assert_eq!(add(0xff, 0x01), (0x00, CF | ZF | AF | PF));
    assert_eq!(add(0x80, 0x80), (0x00, CF | OF | ZF | PF));
    assert_eq!(add(0x01, 0x02), (0x03, PF));
    let sub = |al: u8, operand: u8| {
        let (cpu, _, _) = run_with(&[0x2c, operand], |cpu, _| cpu.regs.set_reg8(0, al));
        (cpu.regs.reg8(0), arithmetic(&cpu))
    };
    assert_eq!(sub(0x00, 0x01), (0xff, CF | SF | AF | PF));
    assert_eq!(sub(0x80, 0x01), (0x7f, OF | AF));
    assert_eq!(sub(0x05, 0x05), (0x00, ZF | PF));
}

/// Word forms carry out of bit 15; parity looks at the low byte only.
#[test]
fn word_add_flags() {
    // ADD AX, imm16.
    let (cpu, _, _) = run_with(&[0x05, 0x01, 0x00], |cpu, _| {
        cpu.regs.gpr[gpr::AX] = 0xffff;
    });
    assert_eq!(cpu.regs.gpr[gpr::AX], 0);
    assert_eq!(arithmetic(&cpu), CF | ZF | AF | PF);
    let (cpu, _, _) = run_with(&[0x05, 0x00, 0x01], |cpu, _| {
        cpu.regs.gpr[gpr::AX] = 0x7f03;
    });
    assert_eq!(cpu.regs.gpr[gpr::AX], 0x8003);
    assert_eq!(arithmetic(&cpu), OF | SF | PF);
}

/// `ADC` and `SBB` take the carry in; `CMP` leaves its operand alone.
#[test]
fn carry_in_and_compare() {
    // STC; ADC AL, 0.
    let (mut cpu, mut bus) = machine(&[0xf9, 0x14, 0x00]);
    cpu.regs.set_reg8(0, 0x0f);
    cpu.step(&mut bus, false);
    cpu.step(&mut bus, false);
    assert_eq!(cpu.regs.reg8(0), 0x10);
    assert_eq!(arithmetic(&cpu), AF);
    // STC; SBB AL, 0.
    let (mut cpu, mut bus) = machine(&[0xf9, 0x1c, 0x00]);
    cpu.step(&mut bus, false);
    cpu.step(&mut bus, false);
    assert_eq!(cpu.regs.reg8(0), 0xff);
    assert_eq!(arithmetic(&cpu), CF | SF | AF | PF);
    // CMP AL, 1.
    let (cpu, _, _) = run_with(&[0x3c, 0x01], |cpu, _| cpu.regs.set_reg8(0, 0x01));
    assert_eq!(cpu.regs.reg8(0), 0x01);
    assert_eq!(arithmetic(&cpu), ZF | PF);
}

/// `INC` and `DEC` keep the carry flag.
#[test]
fn increment_keeps_carry() {
    // STC; INC AX; DEC AX.
    let (mut cpu, mut bus) = machine(&[0xf9, 0x40, 0x48]);
    cpu.regs.gpr[gpr::AX] = 0xffff;
    cpu.step(&mut bus, false);
    cpu.step(&mut bus, false);
    assert_eq!(cpu.regs.gpr[gpr::AX], 0);
    assert_eq!(arithmetic(&cpu), CF | ZF | AF | PF);
    cpu.step(&mut bus, false);
    assert_eq!(cpu.regs.gpr[gpr::AX], 0xffff);
    assert_eq!(arithmetic(&cpu), CF | SF | AF | PF);
}

/// The logic operations clear carry and overflow.
#[test]
fn logic_clears_carry_and_overflow() {
    // AND AL, 0x0F with carry and overflow set beforehand.
    let (cpu, _, _) = run_with(&[0x24, 0x0f], |cpu, _| {
        cpu.regs.set_reg8(0, 0xf0);
        cpu.regs.set_flag(CF | OF, true);
    });
    assert_eq!(cpu.regs.reg8(0), 0);
    assert_eq!(arithmetic(&cpu) & (CF | OF | ZF | SF), ZF);
}

/// Shifts and rotates of one place.
#[test]
fn single_shifts() {
    let shift = |modrm: u8, al: u8, carry: bool| {
        let (cpu, _, _) = run_with(&[0xd0, modrm], |cpu, _| {
            cpu.regs.set_reg8(0, al);
            cpu.regs.set_flag(CF, carry);
        });
        (cpu.regs.reg8(0), cpu.regs.flag(CF), cpu.regs.flag(OF))
    };
    // ROL, ROR, RCL, RCR, SHL, SHR, SAR on AL.
    assert_eq!(shift(0xc0, 0x81, false), (0x03, true, true));
    assert_eq!(shift(0xc8, 0x01, false), (0x80, true, true));
    assert_eq!(shift(0xd0, 0x80, true), (0x01, true, true));
    assert_eq!(shift(0xd8, 0x01, true), (0x80, true, true));
    assert_eq!(shift(0xe0, 0x40, false), (0x80, false, true));
    assert_eq!(shift(0xe8, 0x81, false), (0x40, true, true));
    assert_eq!(shift(0xf8, 0x81, false), (0xc0, true, false));
}

/// A shift count is taken modulo 32 (quirk 9): 33 shifts once, 32 not at all.
#[test]
fn shift_count_is_masked_to_five_bits() {
    // SHL AX, CL.
    let shl = |count: u8| {
        let (cpu, _, _) = run_with(&[0xd3, 0xe0], |cpu, _| {
            cpu.regs.gpr[gpr::AX] = 0x0001;
            cpu.regs.set_reg8(1, count);
        });
        cpu.regs.gpr[gpr::AX]
    };
    assert_eq!(shl(33), 0x0002);
    assert_eq!(shl(32), 0x0001);
    assert_eq!(shl(17), 0x0000);
    // SHL AX, imm8.
    let (cpu, _, _) = run_with(&[0xc1, 0xe0, 0x24], |cpu, _| cpu.regs.gpr[gpr::AX] = 1);
    assert_eq!(cpu.regs.gpr[gpr::AX], 0x0010);
}

/// After an unsigned multiply the zero flag is clear on ASWAN and set on
/// SPHINX, whatever the product (quirk 8, \[6]).
#[test]
fn multiply_zero_flag_depends_on_the_chip() {
    for (chip, expected) in [(Chip::Aswan, false), (Chip::Sphinx, true)] {
        for (al, bl) in [(0u8, 0u8), (3, 5), (0xff, 0xff)] {
            // MUL BL.
            let (mut cpu, mut bus) = machine_on(chip, &[0xf6, 0xe3]);
            cpu.regs.set_reg8(0, al);
            cpu.regs.set_reg8(3, bl);
            cpu.regs.set_flag(ZF, !expected);
            cpu.step(&mut bus, false);
            assert_eq!(cpu.regs.gpr[gpr::AX], u16::from(al) * u16::from(bl));
            assert_eq!(cpu.regs.flag(ZF), expected);
            assert_eq!(cpu.regs.flag(CF), u16::from(al) * u16::from(bl) > 0xff);
            assert_eq!(cpu.regs.flag(OF), cpu.regs.flag(CF));
        }
    }
}

#[test]
fn multiply_and_divide_results() {
    // MUL BX: DX:AX = AX * BX.
    let (cpu, _, _) = run_with(&[0xf7, 0xe3], |cpu, _| {
        cpu.regs.gpr[gpr::AX] = 0x1234;
        cpu.regs.gpr[gpr::BX] = 0x0100;
    });
    assert_eq!(
        (cpu.regs.gpr[gpr::DX], cpu.regs.gpr[gpr::AX]),
        (0x0012, 0x3400)
    );
    assert!(cpu.regs.flag(CF) && cpu.regs.flag(OF));
    // IMUL BL: AX = AL * BL, signed.
    let (cpu, _, _) = run_with(&[0xf6, 0xeb], |cpu, _| {
        cpu.regs.set_reg8(0, 0xfe);
        cpu.regs.set_reg8(3, 0x03);
    });
    assert_eq!(cpu.regs.gpr[gpr::AX], 0xfffa);
    assert!(!cpu.regs.flag(CF) && !cpu.regs.flag(OF));
    // DIV BL: AL = AX / BL, AH = remainder.
    let (cpu, _, _) = run_with(&[0xf6, 0xf3], |cpu, _| {
        cpu.regs.gpr[gpr::AX] = 0x0107;
        cpu.regs.set_reg8(3, 0x10);
    });
    assert_eq!(cpu.regs.gpr[gpr::AX], 0x0710);
    // IDIV BX: -7 / 2 = -3 remainder -1.
    let (cpu, _, _) = run_with(&[0xf7, 0xfb], |cpu, _| {
        cpu.regs.gpr[gpr::DX] = 0xffff;
        cpu.regs.gpr[gpr::AX] = 0xfff9;
        cpu.regs.gpr[gpr::BX] = 0x0002;
    });
    assert_eq!(
        (cpu.regs.gpr[gpr::AX], cpu.regs.gpr[gpr::DX]),
        (0xfffd, 0xffff)
    );
    // IMUL CX, BX, imm8 with a negative immediate.
    let (cpu, _, _) = run_with(&[0x6b, 0xcb, 0xfe], |cpu, _| {
        cpu.regs.gpr[gpr::BX] = 0x0005;
    });
    assert_eq!(cpu.regs.gpr[gpr::CX], 0xfff6);
}

/// A divide error enters vector 0 with the address of the next instruction
/// on the stack (quirk 9).
#[test]
fn divide_error_saves_the_next_instruction() {
    // DIV BL with BL = 0.
    let (cpu, bus, step) = run_with(&[0xf6, 0xf3], |cpu, bus| {
        cpu.regs.gpr[gpr::AX] = 0x1234;
        bus.set_vector(0, 0x5000, 0x0020);
    });
    assert_eq!(step.event, Event::Interrupt(0));
    assert_eq!(cpu.regs.seg(Seg::Cs), 0x5000);
    assert_eq!(cpu.regs.ip, 0x0020);
    assert_eq!(bus.word(stack(STACK_TOP - 6)), CODE_OFFSET + 2);
    assert_eq!(bus.word(stack(STACK_TOP - 4)), CODE_SEGMENT);
    assert_eq!(cpu.regs.gpr[gpr::AX], 0x1234);
    // A quotient that does not fit is the same error.
    let (_, _, step) = run_with(&[0xf6, 0xf3], |cpu, _| {
        cpu.regs.gpr[gpr::AX] = 0x1000;
        cpu.regs.set_reg8(3, 0x01);
    });
    assert_eq!(step.event, Event::Interrupt(0));
}

/// `AAM` and `AAD` use their operand byte (quirk 9); `AAM 0` is a divide
/// error.
#[test]
fn decimal_adjust_with_any_base() {
    let (cpu, _, _) = run_with(&[0xd4, 0x10], |cpu, _| cpu.regs.set_reg8(0, 0x5a));
    assert_eq!(cpu.regs.gpr[gpr::AX], 0x050a);
    let (cpu, _, _) = run_with(&[0xd5, 0x10], |cpu, _| cpu.regs.gpr[gpr::AX] = 0x050a);
    assert_eq!(cpu.regs.gpr[gpr::AX], 0x005a);
    let (_, _, step) = run_with(&[0xd4, 0x00], |cpu, _| cpu.regs.set_reg8(0, 0x5a));
    assert_eq!(step.event, Event::Interrupt(0));
    // DAA after 0x19 + 0x28 = 0x41 with a half carry: 0x47.
    let (cpu, _, _) = run_with(&[0x27], |cpu, _| {
        cpu.regs.set_reg8(0, 0x41);
        cpu.regs.set_flag(AF, true);
    });
    assert_eq!(cpu.regs.reg8(0), 0x47);
    assert!(!cpu.regs.flag(CF));
    // DAS after 0x41 - 0x28 = 0x19 with a half borrow: 0x13.
    let (cpu, _, _) = run_with(&[0x2f], |cpu, _| {
        cpu.regs.set_reg8(0, 0x19);
        cpu.regs.set_flag(AF, true);
    });
    assert_eq!(cpu.regs.reg8(0), 0x13);
}

/// `SALC` (quirk 2): `AL` becomes `0xFF` with the carry set and zero without.
#[test]
fn salc() {
    let (cpu, _, _) = run_with(&[0xd6], |cpu, _| {
        cpu.regs.set_reg8(0, 0x55);
        cpu.regs.set_flag(CF, true);
    });
    assert_eq!(cpu.regs.reg8(0), 0xff);
    let (cpu, _, _) = run_with(&[0xd6], |cpu, _| cpu.regs.set_reg8(0, 0x55));
    assert_eq!(cpu.regs.reg8(0), 0x00);
}

// --- Addressing ----------------------------------------------------------

/// The eight 16-bit effective address forms and their default segments.
#[test]
fn effective_addresses() {
    let setup = |cpu: &mut Cpu| {
        cpu.regs.gpr[gpr::BX] = 0x1000;
        cpu.regs.gpr[gpr::BP] = 0x2000;
        cpu.regs.gpr[gpr::SI] = 0x0030;
        cpu.regs.gpr[gpr::DI] = 0x0004;
    };
    // MOV AL, [rm] with no displacement; rm = 6 is the direct address.
    let cases: [(u8, u32); 8] = [
        (0x00, data(0x1030)),
        (0x01, data(0x1004)),
        (0x02, stack(0x2030)),
        (0x03, stack(0x2004)),
        (0x04, data(0x0030)),
        (0x05, data(0x0004)),
        (0x06, data(0x5678)),
        (0x07, data(0x1000)),
    ];
    for (modrm, address) in cases {
        let (cpu, _, _) = run_with(&[0x8a, modrm, 0x78, 0x56], |cpu, bus| {
            setup(cpu);
            bus.memory[address as usize] = 0xa5;
        });
        assert_eq!(cpu.regs.reg8(0), 0xa5, "modrm {modrm:#04x}");
    }
    // An 8-bit displacement is sign-extended; [BP + disp] uses the stack.
    let (cpu, _, _) = run_with(&[0x8a, 0x46, 0xfe], |cpu, bus| {
        setup(cpu);
        bus.memory[stack(0x1ffe) as usize] = 0x5a;
    });
    assert_eq!(cpu.regs.reg8(0), 0x5a);
    // A 16-bit displacement wraps inside the segment.
    let (cpu, _, _) = run_with(&[0x8a, 0x87, 0x00, 0xf8], |cpu, bus| {
        setup(cpu);
        bus.memory[data(0x0800) as usize] = 0x3c;
    });
    assert_eq!(cpu.regs.reg8(0), 0x3c);
}

/// A segment prefix replaces the default segment, also the stack default of
/// the `BP` forms.
#[test]
fn segment_override() {
    // ES: MOV AL, [BP + SI].
    let (cpu, _, _) = run_with(&[0x26, 0x8a, 0x02], |cpu, bus| {
        cpu.regs.gpr[gpr::BP] = 0x0100;
        cpu.regs.gpr[gpr::SI] = 0x0002;
        bus.memory[extra(0x0102) as usize] = 0x77;
    });
    assert_eq!(cpu.regs.reg8(0), 0x77);
    assert_eq!(cpu.regs.ip, CODE_OFFSET + 3);
    // SS: MOV [0x0010], AL through the direct-address form.
    let (_, bus, _) = run_with(&[0x36, 0xa2, 0x10, 0x00], |cpu, _| {
        cpu.regs.set_reg8(0, 0x99);
    });
    assert_eq!(bus.memory[stack(0x0010) as usize], 0x99);
}

/// `LEA` loads the offset and reads nothing.
#[test]
fn load_effective_address() {
    // LEA AX, [BX + DI + 0x10].
    let (cpu, bus, _) = run_with(&[0x8d, 0x41, 0x10], |cpu, _| {
        cpu.regs.gpr[gpr::BX] = 0x1000;
        cpu.regs.gpr[gpr::DI] = 0x0200;
    });
    assert_eq!(cpu.regs.gpr[gpr::AX], 0x1210);
    assert!(bus.reads.is_empty());
}

// --- Stack ---------------------------------------------------------------

/// `PUSH SP` stores the value after the decrement (quirk 9).
#[test]
fn push_sp_stores_the_new_value() {
    let (cpu, bus, _) = run(&[0x54]);
    assert_eq!(cpu.regs.gpr[gpr::SP], STACK_TOP - 2);
    assert_eq!(bus.word(stack(STACK_TOP - 2)), STACK_TOP - 2);
}

/// `PUSHA` stores `AX CX DX BX`, the original `SP`, `BP SI DI`; `POPA` brings
/// all back except `SP`.
#[test]
fn push_all_and_pop_all() {
    let (mut cpu, mut bus) = machine(&[0x60, 0x61]);
    let before = [
        0x1111, 0x2222, 0x3333, 0x4444, STACK_TOP, 0x6666, 0x7777, 0x8888,
    ];
    cpu.regs.gpr = before;
    cpu.step(&mut bus, false);
    assert_eq!(cpu.regs.gpr[gpr::SP], STACK_TOP - 16);
    for (index, value) in (1u16..).zip(before) {
        assert_eq!(bus.word(stack(STACK_TOP - 2 * index)), value);
    }
    cpu.regs.gpr = [0, 0, 0, 0, STACK_TOP - 16, 0, 0, 0];
    cpu.step(&mut bus, false);
    assert_eq!(cpu.regs.gpr, before);
}

#[test]
fn enter_and_leave() {
    // ENTER 0x10, 0; LEAVE.
    let (mut cpu, mut bus) = machine(&[0xc8, 0x10, 0x00, 0x00, 0xc9]);
    cpu.regs.gpr[gpr::BP] = 0xbbbb;
    cpu.step(&mut bus, false);
    assert_eq!(bus.word(stack(STACK_TOP - 2)), 0xbbbb);
    assert_eq!(cpu.regs.gpr[gpr::BP], STACK_TOP - 2);
    assert_eq!(cpu.regs.gpr[gpr::SP], STACK_TOP - 2 - 0x10);
    cpu.step(&mut bus, false);
    assert_eq!(cpu.regs.gpr[gpr::BP], 0xbbbb);
    assert_eq!(cpu.regs.gpr[gpr::SP], STACK_TOP);
    // ENTER 0, 1 pushes the new frame pointer once more.
    let (cpu, bus, _) = run(&[0xc8, 0x00, 0x00, 0x01]);
    assert_eq!(cpu.regs.gpr[gpr::BP], STACK_TOP - 2);
    assert_eq!(bus.word(stack(STACK_TOP - 4)), STACK_TOP - 2);
    assert_eq!(cpu.regs.gpr[gpr::SP], STACK_TOP - 4);
}

// --- Control transfer ----------------------------------------------------

#[test]
fn calls_and_returns() {
    // CALL rel16 forward by 0x10, then RET at the target.
    let (mut cpu, mut bus) = machine(&[0xe8, 0x10, 0x00]);
    bus.load(CODE_BASE + 0x13, &[0xc3]);
    cpu.step(&mut bus, false);
    assert_eq!(cpu.regs.ip, CODE_OFFSET + 0x13);
    assert_eq!(bus.word(stack(STACK_TOP - 2)), CODE_OFFSET + 3);
    cpu.step(&mut bus, false);
    assert_eq!(cpu.regs.ip, CODE_OFFSET + 3);
    assert_eq!(cpu.regs.gpr[gpr::SP], STACK_TOP);
    // CALL far pushes CS then IP; RETF imm16 drops the extra words.
    let (mut cpu, mut bus) = machine(&[0x9a, 0x40, 0x00, 0x00, 0x60]);
    bus.load(0x6_0040, &[0xca, 0x04, 0x00]);
    cpu.step(&mut bus, false);
    assert_eq!((cpu.regs.seg(Seg::Cs), cpu.regs.ip), (0x6000, 0x0040));
    assert_eq!(bus.word(stack(STACK_TOP - 2)), CODE_SEGMENT);
    assert_eq!(bus.word(stack(STACK_TOP - 4)), CODE_OFFSET + 5);
    cpu.step(&mut bus, false);
    assert_eq!(
        (cpu.regs.seg(Seg::Cs), cpu.regs.ip),
        (CODE_SEGMENT, CODE_OFFSET + 5)
    );
    assert_eq!(cpu.regs.gpr[gpr::SP], STACK_TOP + 4);
}

/// The sixteen conditions of `Jcc`, each against a flag word that makes it
/// true and one that makes it false.
#[test]
fn conditional_jumps() {
    let cases: [(u8, u16, u16); 16] = [
        (0x70, OF, 0),
        (0x71, 0, OF),
        (0x72, CF, 0),
        (0x73, 0, CF),
        (0x74, ZF, 0),
        (0x75, 0, ZF),
        (0x76, ZF, 0),
        (0x77, 0, CF),
        (0x78, SF, 0),
        (0x79, 0, SF),
        (0x7a, PF, 0),
        (0x7b, 0, PF),
        (0x7c, SF, SF | OF),
        (0x7d, SF | OF, OF),
        (0x7e, OF, 0),
        (0x7f, 0, ZF),
    ];
    for (opcode, taken, not_taken) in cases {
        let (cpu, _, _) = run_with(&[opcode, 0x10], |cpu, _| cpu.regs.set_flags(taken));
        assert_eq!(cpu.regs.ip, CODE_OFFSET + 0x12, "{opcode:#04x} taken");
        let (cpu, _, _) = run_with(&[opcode, 0x10], |cpu, _| cpu.regs.set_flags(not_taken));
        assert_eq!(cpu.regs.ip, CODE_OFFSET + 2, "{opcode:#04x} not taken");
    }
    // A backward displacement.
    let (cpu, _, _) = run(&[0xeb, 0xfe]);
    assert_eq!(cpu.regs.ip, CODE_OFFSET);
}

#[test]
fn loops() {
    // LOOP decrements CX and jumps while it is not zero.
    let (cpu, _, _) = run_with(&[0xe2, 0x10], |cpu, _| cpu.regs.gpr[gpr::CX] = 2);
    assert_eq!(
        (cpu.regs.gpr[gpr::CX], cpu.regs.ip),
        (1, CODE_OFFSET + 0x12)
    );
    let (cpu, _, _) = run_with(&[0xe2, 0x10], |cpu, _| cpu.regs.gpr[gpr::CX] = 1);
    assert_eq!((cpu.regs.gpr[gpr::CX], cpu.regs.ip), (0, CODE_OFFSET + 2));
    // LOOPE needs the zero flag, LOOPNE needs it clear.
    let (cpu, _, _) = run_with(&[0xe1, 0x10], |cpu, _| cpu.regs.gpr[gpr::CX] = 2);
    assert_eq!(cpu.regs.ip, CODE_OFFSET + 2);
    let (cpu, _, _) = run_with(&[0xe0, 0x10], |cpu, _| cpu.regs.gpr[gpr::CX] = 2);
    assert_eq!(cpu.regs.ip, CODE_OFFSET + 0x12);
    // JCXZ.
    let (cpu, _, _) = run(&[0xe3, 0x10]);
    assert_eq!(cpu.regs.ip, CODE_OFFSET + 0x12);
}

// --- Interrupts ----------------------------------------------------------

/// Entry pushes flags, `CS` and `IP`, clears `IF` and `TF` and takes the
/// vector number from the bus \[3].
#[test]
fn external_interrupt_entry() {
    let (mut cpu, mut bus) = machine(&[0x90]);
    cpu.regs.set_flag(IF | TF | CF, true);
    let flags = cpu.regs.flags;
    bus.vector = 0x46;
    bus.set_vector(0x46, 0x7000, 0x0122);
    let step = cpu.step(&mut bus, true);
    assert_eq!(step.event, Event::Interrupt(0x46));
    assert_eq!(step.clocks, INTERRUPT_ENTRY_CLOCKS);
    assert_eq!(bus.acknowledged, 1);
    assert_eq!((cpu.regs.seg(Seg::Cs), cpu.regs.ip), (0x7000, 0x0122));
    assert_eq!(bus.word(stack(STACK_TOP - 2)), flags);
    assert_eq!(bus.word(stack(STACK_TOP - 4)), CODE_SEGMENT);
    assert_eq!(bus.word(stack(STACK_TOP - 6)), CODE_OFFSET);
    assert!(!cpu.regs.flag(IF) && !cpu.regs.flag(TF) && cpu.regs.flag(CF));
}

/// With `IF` clear the request waits and is not acknowledged.
#[test]
fn masked_interrupt_waits() {
    let (mut cpu, mut bus) = machine(&[0x90]);
    let step = cpu.step(&mut bus, true);
    assert_eq!(step.event, Event::Executed);
    assert_eq!(bus.acknowledged, 0);
}

/// `STI` that turns interrupts on, and a load of `SS`, put the interrupt off
/// by one instruction (quirk 3).
#[test]
fn interrupt_recognition_is_delayed() {
    // STI; NOP.
    let (mut cpu, mut bus) = machine(&[0xfb, 0x90, 0x90]);
    assert_eq!(cpu.step(&mut bus, true).event, Event::Executed);
    assert_eq!(cpu.step(&mut bus, true).event, Event::Executed);
    assert_eq!(cpu.regs.ip, CODE_OFFSET + 2);
    assert_eq!(cpu.step(&mut bus, true).event, Event::Interrupt(0x40));
    // STI with interrupts already on does not delay.
    let (mut cpu, mut bus) = machine(&[0xfb, 0x90]);
    cpu.regs.set_flag(IF, true);
    cpu.step(&mut bus, false);
    assert_eq!(cpu.step(&mut bus, true).event, Event::Interrupt(0x40));
    // IRET that turns interrupts on, to a NOP.
    let (mut cpu, mut bus) = machine(&[0xcf, 0x90]);
    cpu.regs.gpr[gpr::SP] = STACK_TOP - 6;
    bus.set_word(stack(STACK_TOP - 6), CODE_OFFSET + 1);
    bus.set_word(stack(STACK_TOP - 4), CODE_SEGMENT);
    bus.set_word(stack(STACK_TOP - 2), IF);
    cpu.step(&mut bus, false);
    assert_eq!(cpu.step(&mut bus, true).event, Event::Executed);
    assert_eq!(cpu.step(&mut bus, true).event, Event::Interrupt(0x40));
    // MOV SS, AX; NOP.
    let (mut cpu, mut bus) = machine(&[0x8e, 0xd0, 0x90]);
    cpu.regs.set_flag(IF, true);
    cpu.regs.gpr[gpr::AX] = STACK_SEGMENT;
    cpu.step(&mut bus, false);
    assert_eq!(cpu.step(&mut bus, true).event, Event::Executed);
    assert_eq!(cpu.step(&mut bus, true).event, Event::Interrupt(0x40));
    // POP SS; NOP.
    let (mut cpu, mut bus) = machine(&[0x17, 0x90]);
    cpu.regs.set_flag(IF, true);
    cpu.regs.gpr[gpr::SP] = STACK_TOP - 2;
    bus.set_word(stack(STACK_TOP - 2), STACK_SEGMENT);
    cpu.step(&mut bus, false);
    assert_eq!(cpu.step(&mut bus, true).event, Event::Executed);
    assert_eq!(cpu.step(&mut bus, true).event, Event::Interrupt(0x40));
}

/// The non-maskable interrupt is a latch, ignores `IF` and uses vector 2.
#[test]
fn non_maskable_interrupt() {
    let (mut cpu, mut bus) = machine(&[0x90, 0x90]);
    bus.set_vector(2, 0x7000, 0x0040);
    cpu.request_nmi();
    assert_eq!(cpu.step(&mut bus, false).event, Event::Interrupt(2));
    assert_eq!((cpu.regs.seg(Seg::Cs), cpu.regs.ip), (0x7000, 0x0040));
    assert_eq!(bus.acknowledged, 0);
    assert!(!cpu.nmi);
}

/// The non-maskable interrupt goes before the maskable one, and both before
/// the next instruction and its single step.
#[test]
fn interrupt_priority() {
    let (mut cpu, mut bus) = machine(&[0x40]);
    for vector in [1, 2, 0x40] {
        bus.set_vector(vector, CODE_SEGMENT, CODE_OFFSET);
    }
    cpu.regs.set_flag(IF | TF, true);
    cpu.request_nmi();
    assert_eq!(cpu.step(&mut bus, true).event, Event::Interrupt(2));
    // The entry cleared IF and TF; the handler turns them on again.
    cpu.regs.set_flag(IF | TF, true);
    assert_eq!(cpu.step(&mut bus, true).event, Event::Interrupt(0x40));
    cpu.regs.set_flag(IF | TF, true);
    assert_eq!(cpu.regs.gpr[gpr::AX], 0);
    assert_eq!(cpu.step(&mut bus, false).event, Event::Interrupt(1));
    assert_eq!(cpu.regs.gpr[gpr::AX], 1);
}

/// A prefix and its instruction are one step, so no interrupt separates
/// them, and an interrupt saves the address of the prefix.
#[test]
fn no_interrupt_after_a_prefix() {
    let (mut cpu, mut bus) = machine(&[0x26, 0x40, 0x26, 0x40]);
    cpu.regs.set_flag(IF, true);
    cpu.step(&mut bus, false);
    assert_eq!(cpu.regs.ip, CODE_OFFSET + 2);
    assert_eq!(cpu.step(&mut bus, true).event, Event::Interrupt(0x40));
    assert_eq!(bus.word(stack(STACK_TOP - 6)), CODE_OFFSET + 2);
}

/// `INT n`, `INT3` and `INTO`, and `IRET` back.
#[test]
fn software_interrupts() {
    let (mut cpu, mut bus) = machine(&[0xcd, 0x21]);
    bus.set_vector(0x21, 0x7000, 0x0000);
    bus.load(0x7_0000, &[0xcf]);
    cpu.regs.set_flag(IF, true);
    let flags = cpu.regs.flags;
    assert_eq!(cpu.step(&mut bus, false).event, Event::Executed);
    assert_eq!((cpu.regs.seg(Seg::Cs), cpu.regs.ip), (0x7000, 0x0000));
    assert!(!cpu.regs.flag(IF));
    cpu.step(&mut bus, false);
    assert_eq!(
        (cpu.regs.seg(Seg::Cs), cpu.regs.ip),
        (CODE_SEGMENT, CODE_OFFSET + 2)
    );
    assert_eq!(cpu.regs.flags, flags);
    assert_eq!(cpu.regs.gpr[gpr::SP], STACK_TOP);
    // INT3 uses vector 3.
    let (cpu, _, _) = run_with(&[0xcc], |_, bus| bus.set_vector(3, 0x7000, 0x0030));
    assert_eq!(cpu.regs.ip, 0x0030);
    // INTO enters vector 4 only with the overflow flag set.
    let (cpu, _, _) = run_with(&[0xce], |_, bus| bus.set_vector(4, 0x7000, 0x0040));
    assert_eq!(cpu.regs.ip, CODE_OFFSET + 1);
    let (cpu, _, _) = run_with(&[0xce], |cpu, bus| {
        cpu.regs.set_flag(OF, true);
        bus.set_vector(4, 0x7000, 0x0040);
    });
    assert_eq!(cpu.regs.ip, 0x0040);
}

/// `BOUND` enters vector 5 when the register is outside the signed pair.
#[test]
fn bound() {
    let run_bound = |value: u16| {
        // BOUND AX, [0x0010].
        run_with(&[0x62, 0x06, 0x10, 0x00], |cpu, bus| {
            cpu.regs.gpr[gpr::AX] = value;
            bus.set_word(data(0x0010), 0xfff0);
            bus.set_word(data(0x0012), 0x0010);
            bus.set_vector(5, 0x7000, 0x0050);
        })
    };
    assert_eq!(run_bound(0x0010).2.event, Event::Executed);
    assert_eq!(run_bound(0xfff0).2.event, Event::Executed);
    assert_eq!(run_bound(0x0011).2.event, Event::Interrupt(5));
    let (_, _, step) = run_bound(0xffef);
    assert_eq!(step.event, Event::Interrupt(5));
    assert_eq!(step.clocks, 21 + INTERRUPT_SEQUENCE_CLOCKS);

    // The register encoding reads the pair at an address: BOUND DX, [BX + DI].
    let (_, _, step) = run_with(&[0x62, 0xd7], |cpu, bus| {
        cpu.regs.gpr[gpr::DX] = 0x0008;
        cpu.regs.gpr[gpr::BX] = 0x0010;
        cpu.regs.gpr[gpr::DI] = 0x0100;
        bus.set_word(data(0x0110), 0xfff0);
        bus.set_word(data(0x0112), 0x0010);
    });
    assert_eq!((step.event, step.clocks), (Event::Executed, 14));
}

/// An address of two registers costs two clocks, one for `LEA`, `LES`, `LDS`
/// and `POP` \[7].
#[test]
fn two_register_address_clocks() {
    // `ModRM` 0x07 is [BX] and 0x00 is [BX + SI], with SI zero.
    for (opcode, extra) in [
        (0x8a, 2),
        (0x01, 2),
        (0x8d, 1),
        (0x8f, 1),
        (0xc4, 1),
        (0xc5, 1),
    ] {
        let one = base_clocks(&[opcode, 0x07], 0);
        assert_eq!(
            base_clocks(&[opcode, 0x00], 0),
            one + extra,
            "{opcode:#04x}"
        );
    }
}

/// With the trap flag set an instruction is followed by vector 1.
#[test]
fn single_step() {
    let (mut cpu, mut bus) = machine(&[0x40]);
    cpu.regs.set_flag(TF, true);
    bus.set_vector(1, 0x7000, 0x0010);
    let step = cpu.step(&mut bus, false);
    assert_eq!(step.event, Event::Interrupt(1));
    assert_eq!(cpu.regs.gpr[gpr::AX], 1);
    assert_eq!(bus.word(stack(STACK_TOP - 6)), CODE_OFFSET + 1);
    assert!(!cpu.regs.flag(TF));
}

/// The single-step interrupt looks at `TF` after the instruction, and waits
/// one instruction when that instruction turned it on or loaded `SS` (quirk
/// 3).
#[test]
fn single_step_starts_and_stops_with_the_flag() {
    // POPF with the flag on the stack, then INC AX.
    let popf = |cpu: &mut Cpu, bus: &mut TestBus, flags: u16| {
        cpu.regs.gpr[gpr::SP] = STACK_TOP - 2;
        bus.set_word(stack(STACK_TOP - 2), flags);
    };
    let (mut cpu, mut bus) = machine(&[0x9d, 0x40]);
    popf(&mut cpu, &mut bus, TF);
    assert_eq!(cpu.step(&mut bus, false).event, Event::Executed);
    assert_eq!(cpu.step(&mut bus, false).event, Event::Interrupt(1));
    // POPF that clears it is not followed by the interrupt.
    let (mut cpu, mut bus) = machine(&[0x9d]);
    cpu.regs.set_flag(TF, true);
    popf(&mut cpu, &mut bus, 0);
    assert_eq!(cpu.step(&mut bus, false).event, Event::Executed);
    // MOV SS, AX; INC AX.
    let (mut cpu, mut bus) = machine(&[0x8e, 0xd0, 0x40]);
    cpu.regs.set_flag(TF, true);
    cpu.regs.gpr[gpr::AX] = STACK_SEGMENT;
    assert_eq!(cpu.step(&mut bus, false).event, Event::Executed);
    assert_eq!(cpu.step(&mut bus, false).event, Event::Interrupt(1));
    // INT 0x21 clears the flag for its handler.
    let (_, _, step) = run_with(&[0xcd, 0x21], |cpu, _| cpu.regs.set_flag(TF, true));
    assert_eq!(step.event, Event::Executed);
}

/// With `IF` clear a pending request ends the halt and the program goes on
/// (quirk 11).
#[test]
fn halt_ends_with_interrupts_off() {
    let (mut cpu, mut bus) = machine(&[0xf4, 0x40]);
    cpu.step(&mut bus, false);
    assert_eq!(cpu.step(&mut bus, false).event, Event::Halted);
    assert_eq!(cpu.step(&mut bus, true).event, Event::Executed);
    assert!(!cpu.halted);
    assert_eq!(cpu.regs.gpr[gpr::AX], 1);
    assert_eq!(bus.acknowledged, 0);
}

/// An interrupt entry sets the mode flag after saving the flag word \[9].
#[test]
fn interrupt_entry_sets_the_mode_flag() {
    let (cpu, bus, _) = run_with(&[0xcd, 0x21], |cpu, _| cpu.regs.set_flag(MD, false));
    assert!(cpu.regs.flag(MD));
    assert_eq!(bus.word(stack(STACK_TOP - 2)) & MD, 0);
}

/// `HLT` stops until an interrupt is accepted.
#[test]
fn halt_and_wake() {
    let (mut cpu, mut bus) = machine(&[0xf4, 0x90]);
    cpu.regs.set_flag(IF, true);
    cpu.step(&mut bus, false);
    assert!(cpu.halted);
    assert_eq!(cpu.step(&mut bus, false).event, Event::Halted);
    assert_eq!(cpu.step(&mut bus, true).event, Event::Interrupt(0x40));
    assert!(!cpu.halted);
    assert_eq!(bus.word(stack(STACK_TOP - 6)), CODE_OFFSET + 1);
}

/// Undefined opcodes and the coprocessor escapes run as no-operations and
/// raise nothing (quirk 1).
#[test]
fn undefined_opcodes_do_not_trap() {
    for opcode in [0x0f, 0x63, 0x64, 0x65, 0x66, 0x67, 0xf1] {
        let (cpu, bus, step) = run(&[opcode, 0x90]);
        assert_eq!(step.event, Event::Executed, "{opcode:#04x}");
        assert_eq!(cpu.regs.ip, CODE_OFFSET + 1, "{opcode:#04x}");
        assert!(bus.writes.is_empty());
    }
    for opcode in 0xd8..=0xdf {
        // Two bytes, also when the second looks like a memory operand with a
        // displacement.
        for second in [0xc1, 0x86, 0x06] {
            let (cpu, bus, step) = run(&[opcode, second, 0x34, 0x12]);
            assert_eq!(step.event, Event::Executed);
            assert_eq!(cpu.regs.ip, CODE_OFFSET + 2);
            assert!(bus.writes.is_empty());
        }
    }
}

/// Undefined encodings of the groups (U-4361).
#[test]
fn undefined_group_encodings() {
    // 0xF6 and 0xF7 with register field 1: nothing, and no immediate.
    for opcode in [0xf6, 0xf7] {
        let (cpu, _, _) = run_with(&[opcode, 0xcb], |cpu, _| cpu.regs.gpr[gpr::BX] = 0x1234);
        assert_eq!(cpu.regs.ip, CODE_OFFSET + 2);
        assert_eq!(cpu.regs.gpr[gpr::BX], 0x1234);
        assert_eq!(arithmetic(&cpu), 0);
    }
    // 0xFE with register field 6 pushes a word, as 0xFF does.
    let (cpu, bus, _) = run_with(&[0xfe, 0xf3], |cpu, _| cpu.regs.gpr[gpr::BX] = 0x1234);
    assert_eq!(cpu.regs.gpr[gpr::SP], STACK_TOP - 2);
    assert_eq!(bus.word(stack(STACK_TOP - 2)), 0x1234);
    // Register field 7: nothing.
    for opcode in [0xfe, 0xff] {
        let (cpu, bus, step) = run(&[opcode, 0xfb]);
        assert_eq!(cpu.regs.ip, CODE_OFFSET + 2);
        assert_eq!(step.clocks, 1);
        assert!(bus.writes.is_empty());
    }
    // Shift operation 6 answers zero and keeps the flags.
    let (cpu, _, _) = run_with(&[0xd1, 0xf3], |cpu, _| {
        cpu.regs.gpr[gpr::BX] = 0x8001;
        cpu.regs.set_flag(OF | SF, true);
    });
    assert_eq!(cpu.regs.gpr[gpr::BX], 0);
    assert_eq!(arithmetic(&cpu), OF | SF);
}

/// Instructions that need an address form one from another set of register
/// pairs when the operand is a register (U-4361).
#[test]
fn address_operand_in_a_register() {
    let values = [
        0x0100, 0x0200, 0x0300, 0x0400, STACK_TOP, 0x0050, 0x0006, 0x0007,
    ];
    let [ax, cx, dx, bx, sp, bp, si, di] = values;
    let sums = [
        bx + ax,
        bx + cx,
        bp + dx,
        bp + bx,
        sp + si,
        bp + di,
        bp + si,
        bx + di,
    ];
    for (rm, sum) in (0u8..).zip(sums) {
        // LEA CX, register.
        let (cpu, _, _) = run_with(&[0x8d, 0xc8 | rm], |cpu, _| cpu.regs.gpr = values);
        assert_eq!(cpu.regs.gpr[gpr::CX], sum, "rm {rm}");
        // LES CX, register: BP takes the stack segment, except with DI.
        let address = if matches!(rm, 2 | 3 | 6) {
            stack(sum)
        } else {
            data(sum)
        };
        let (cpu, _, _) = run_with(&[0xc4, 0xc8 | rm], |cpu, bus| {
            cpu.regs.gpr = values;
            bus.set_word(address, 0x1234);
            bus.set_word(address + 2, 0x5678);
        });
        assert_eq!(cpu.regs.gpr[gpr::CX], 0x1234, "rm {rm}");
        assert_eq!(cpu.regs.seg(Seg::Es), 0x5678, "rm {rm}");
    }
}

// --- Undefined flags -----------------------------------------------------

/// Multiply leaves only carry, overflow and zero to look at (U-4372).
#[test]
fn multiply_flags() {
    let dirty = |cpu: &mut Cpu| cpu.regs.set_flag(ARITHMETIC, true);
    // MUL BL, IMUL BL, IMUL BX, 3.
    for (code, product_fits) in [
        (&[0xf6, 0xe3][..], 2),
        (&[0xf6, 0xeb], 2),
        (&[0x6b, 0xdb, 3], 2),
    ] {
        let (cpu, _, _) = run_with(code, |cpu, _| {
            dirty(cpu);
            cpu.regs.set_reg8(0, 3);
            cpu.regs.gpr[gpr::BX] = product_fits;
        });
        assert_eq!(arithmetic(&cpu), ZF, "{code:02x?}");
    }
    // IMUL sets the zero flag on ASWAN too.
    let (mut cpu, mut bus) = machine_on(Chip::Aswan, &[0xf6, 0xeb]);
    cpu.regs.gpr[gpr::AX] = 0x40;
    cpu.regs.gpr[gpr::BX] = 0x40;
    cpu.step(&mut bus, false);
    assert_eq!(arithmetic(&cpu), ZF | CF | OF);
}

/// Flags of `DIV` and `IDIV` (U-4372).
#[test]
fn divide_flags() {
    // MUL CL (spilling or not), then the division of `ax` by BL.
    let divide = |code: u8, spill: bool, ax: u16, bl: u8| {
        let (mut cpu, mut bus) = machine(&[0xf6, 0xe1, 0xf6, code]);
        cpu.regs.set_reg8(0, 0x40);
        cpu.regs.set_reg8(1, if spill { 0x40 } else { 1 });
        cpu.step(&mut bus, false);
        cpu.regs.gpr[gpr::AX] = ax;
        cpu.regs.set_reg8(3, bl);
        let step = cpu.step(&mut bus, false);
        (arithmetic(&cpu), cpu.regs.gpr[gpr::AX], step.event)
    };
    let (div, idiv) = (0xf3, 0xfb);
    let latch = CF | OF;
    // DIV: zero tells an exact division with an odd quotient.
    assert_eq!(divide(div, false, 15, 5), (ZF, 3, Event::Executed));
    assert_eq!(divide(div, false, 20, 5), (0, 4, Event::Executed));
    assert_eq!(divide(div, true, 16, 5), (latch, 0x0103, Event::Executed));
    // An error keeps the zero flag, which the multiply had set.
    assert_eq!(
        divide(div, true, 1, 0),
        (latch | ZF, 1, Event::Interrupt(0))
    );
    // IDIV describes its quotient.
    assert_eq!(divide(idiv, true, 0xfffa, 2).0, SF);
    assert_eq!(divide(idiv, true, 1, 2), (ZF | PF, 0x0100, Event::Executed));
    // -128 is refused, -127 is not.
    assert_eq!(divide(idiv, false, 0xff80, 1).2, Event::Interrupt(0));
    assert_eq!(divide(idiv, false, 0xff81, 1).2, Event::Executed);
    // The most negative dividend over zero raises nothing.
    assert_eq!(
        divide(idiv, true, 0x8000, 0),
        (SF | PF, 0x0081, Event::Executed)
    );
    let word = |ax: u16, dx: u16, bx: u16| {
        let (cpu, _, step) = run_with(&[0xf7, 0xfb], |cpu, _| {
            cpu.regs.set_flag(ARITHMETIC, true);
            cpu.regs.gpr[gpr::AX] = ax;
            cpu.regs.gpr[gpr::DX] = dx;
            cpu.regs.gpr[gpr::BX] = bx;
        });
        (
            arithmetic(&cpu),
            cpu.regs.gpr[gpr::AX],
            cpu.regs.gpr[gpr::DX],
            step.event,
        )
    };
    assert_eq!(word(0, 0x8000, 0), (ZF, 0x8001, 0, Event::Executed));
    assert_eq!(word(0, 0x8000, 0xffff).3, Event::Interrupt(0));
    assert_eq!(word(9, 0, 3), (ZF, 3, 0, Event::Executed));
    assert_eq!(
        word(0xfff7, 0xffff, 2),
        (0, 0xfffc, 0xffff, Event::Executed)
    );
}

/// Flags of the adjustments (U-4372).
#[test]
fn adjustment_flags() {
    let adjust = |code: &[u8], al: u8, flags: u16| {
        let (cpu, _, _) = run_with(code, |cpu, _| {
            cpu.regs.set_reg8(0, al);
            cpu.regs.set_flag(flags, true);
        });
        (cpu.regs.reg8(0), arithmetic(&cpu))
    };
    for opcode in [0x37, 0x3f] {
        assert_eq!(adjust(&[opcode], 0x05, OF), (0x05, PF | SF));
        assert_eq!(adjust(&[opcode], 0x0a, OF).1, PF | ZF | AF | CF);
    }
    // DAA: 0x7F + 6 overflows; DAS: 0x80 - 6 does.
    assert_eq!(adjust(&[0x27], 0x7f, 0), (0x85, OF | SF | AF));
    assert_eq!(adjust(&[0x2f], 0x80, AF), (0x7a, OF | AF));
    assert_eq!(adjust(&[0x27], 0x12, OF), (0x12, PF));
    // AAM clears what it does not compute; AAM 0 compares AL with 0x40.
    assert_eq!(adjust(&[0xd4, 10], 25, CF | OF | AF), (5, PF));
    assert_eq!(adjust(&[0xd4, 0], 0x3f, SF | PF).1, ZF);
    assert_eq!(adjust(&[0xd4, 0], 0x40, SF | PF | ZF).1, 0);
}

/// Shifts clear the auxiliary carry, and a count of zero still computes some
/// flags (U-4372).
#[test]
fn shift_flags() {
    let shift = |field: u8, count: u8, value: u16, flags: u16| {
        let (cpu, _, _) = run_with(&[0xd3, 0xc3 | field << 3], |cpu, _| {
            cpu.regs.set_reg8(1, count);
            cpu.regs.gpr[gpr::BX] = value;
            cpu.regs.set_flag(flags, true);
        });
        (cpu.regs.gpr[gpr::BX], arithmetic(&cpu))
    };
    assert_eq!(shift(4, 1, 0x0101, AF), (0x0202, 0));
    assert_eq!(shift(0, 1, 0x0101, AF), (0x0202, AF));
    // Count zero. ROL: overflow is the top bit against the carry.
    assert_eq!(shift(0, 0, 0x8000, 0), (0x8000, OF));
    assert_eq!(shift(0, 0, 0x8000, CF), (0x8000, CF));
    // ROR: the two top bits.
    assert_eq!(shift(1, 0, 0x4000, 0), (0x4000, OF));
    assert_eq!(shift(1, 0, 0xc000, OF), (0xc000, 0));
    // SHL, SHR and SAR describe the value and keep the carry.
    for field in [4, 5, 7] {
        assert_eq!(shift(field, 0, 0x8000, CF | AF).1 & !OF, CF | SF | PF);
        assert_eq!(shift(field, 32, 0, 0), (0, ZF | PF));
    }
}

// --- String instructions -------------------------------------------------

/// A repeated string instruction runs one element per step, so an interrupt
/// between elements finds `IP` on the prefix (quirk 7).
#[test]
fn repeat_runs_one_element_per_step() {
    // REP MOVSB.
    let (mut cpu, mut bus) = machine(&[0xf3, 0xa4, 0x90]);
    cpu.regs.gpr[gpr::CX] = 3;
    cpu.regs.gpr[gpr::SI] = 0x0010;
    cpu.regs.gpr[gpr::DI] = 0x0020;
    bus.load(data(0x0010), &[0xaa, 0xbb, 0xcc]);
    cpu.step(&mut bus, false);
    assert_eq!((cpu.regs.gpr[gpr::CX], cpu.regs.ip), (2, CODE_OFFSET));
    assert_eq!(bus.memory[extra(0x0020) as usize], 0xaa);
    cpu.regs.set_flag(IF, true);
    assert_eq!(cpu.step(&mut bus, true).event, Event::Interrupt(0x40));
    assert_eq!(bus.word(stack(STACK_TOP - 6)), CODE_OFFSET);
    // Back from the handler: the two remaining elements.
    cpu.regs.set_seg(Seg::Cs, CODE_SEGMENT);
    cpu.regs.ip = CODE_OFFSET;
    cpu.step(&mut bus, false);
    cpu.step(&mut bus, false);
    assert_eq!((cpu.regs.gpr[gpr::CX], cpu.regs.ip), (0, CODE_OFFSET + 2));
    assert_eq!(
        bus.memory[extra(0x0020) as usize..][..3],
        [0xaa, 0xbb, 0xcc]
    );
    assert_eq!(
        (cpu.regs.gpr[gpr::SI], cpu.regs.gpr[gpr::DI]),
        (0x0013, 0x0023)
    );
}

/// Clocks under a repeat prefix: five before the first element, more per
/// element than the instruction alone, and the five again after an interrupt
/// (quirk 7).
#[test]
fn repeat_clocks() {
    for (opcode, element) in [
        (0x6c, 6),
        (0x6e, 6),
        (0xa4, 7),
        (0xa6, 10),
        (0xaa, 6),
        (0xac, 6),
        (0xae, 9),
    ] {
        let (mut cpu, mut bus) = machine(&[0xf3, opcode]);
        cpu.regs.gpr[gpr::CX] = 4;
        assert_eq!(
            cpu.step(&mut bus, false).clocks,
            5 + element,
            "{opcode:#04x}"
        );
        assert_eq!(cpu.step(&mut bus, false).clocks, element, "{opcode:#04x}");
        cpu.regs.set_flag(IF, true);
        cpu.step(&mut bus, true);
        cpu.regs.set_seg(Seg::Cs, CODE_SEGMENT);
        cpu.regs.ip = CODE_OFFSET;
        assert_eq!(
            cpu.step(&mut bus, false).clocks,
            5 + element,
            "{opcode:#04x}"
        );
        // A count of zero.
        let (_, _, step) = run(&[0xf3, opcode]);
        assert_eq!(step.clocks, 5, "{opcode:#04x}");
    }
}

/// A repeat count of zero does nothing.
#[test]
fn repeat_with_zero_count() {
    let (cpu, bus, _) = run_with(&[0xf3, 0xaa], |cpu, _| cpu.regs.set_reg8(0, 0x55));
    assert_eq!(cpu.regs.ip, CODE_OFFSET + 2);
    assert!(bus.writes.is_empty());
}

/// `REPE` stops on the first difference, `REPNE` on the first match.
#[test]
fn repeat_with_compare() {
    // REPE CMPSB over "abc" / "abd".
    let (mut cpu, mut bus) = machine(&[0xf3, 0xa6]);
    cpu.regs.gpr[gpr::CX] = 5;
    bus.load(data(0), b"abc");
    bus.load(extra(0), b"abd");
    let mut steps = 0;
    while cpu.regs.ip == CODE_OFFSET {
        cpu.step(&mut bus, false);
        steps += 1;
    }
    assert_eq!(steps, 3);
    assert_eq!(cpu.regs.gpr[gpr::CX], 2);
    assert!(!cpu.regs.flag(ZF) && cpu.regs.flag(CF));
    // REPNE SCASB looking for 0x00.
    let (mut cpu, mut bus) = machine(&[0xf2, 0xae]);
    cpu.regs.gpr[gpr::CX] = 0xffff;
    bus.load(extra(0), b"hello\0");
    while cpu.regs.ip == CODE_OFFSET {
        cpu.step(&mut bus, false);
    }
    assert_eq!(cpu.regs.gpr[gpr::DI], 6);
    assert!(cpu.regs.flag(ZF));
}

/// The direction flag makes the index registers count down, by the operand
/// size.
#[test]
fn string_direction() {
    // STD; STOSW; LODSW.
    let (mut cpu, mut bus) = machine(&[0xfd, 0xab, 0xad]);
    cpu.regs.gpr[gpr::AX] = 0x1234;
    cpu.regs.gpr[gpr::DI] = 0x0010;
    cpu.regs.gpr[gpr::SI] = 0x0020;
    bus.set_word(data(0x0020), 0xbeef);
    for _ in 0..3 {
        cpu.step(&mut bus, false);
    }
    assert!(cpu.regs.flag(DF));
    assert_eq!(bus.word(extra(0x0010)), 0x1234);
    assert_eq!(cpu.regs.gpr[gpr::DI], 0x000e);
    assert_eq!(cpu.regs.gpr[gpr::AX], 0xbeef);
    assert_eq!(cpu.regs.gpr[gpr::SI], 0x001e);
}

#[test]
fn port_instructions() {
    // OUT 0x12, AX writes two ports, low byte first.
    let (_, bus, _) = run_with(&[0xe7, 0x12], |cpu, _| cpu.regs.gpr[gpr::AX] = 0xbeef);
    assert_eq!(bus.port_writes, [(0x12, 0xef), (0x13, 0xbe)]);
    // IN AL, DX.
    let (cpu, _, _) = run_with(&[0xec], |cpu, bus| {
        cpu.regs.gpr[gpr::DX] = 0x00b5;
        bus.ports[0xb5] = 0x0f;
    });
    assert_eq!(cpu.regs.reg8(0), 0x0f);
    // OUTSB sends the byte at DS:SI to port DX.
    let (cpu, bus, _) = run_with(&[0x6e], |cpu, bus| {
        cpu.regs.gpr[gpr::DX] = 0x0080;
        cpu.regs.gpr[gpr::SI] = 0x0004;
        bus.memory[data(0x0004) as usize] = 0x42;
    });
    assert_eq!(bus.port_writes, [(0x80, 0x42)]);
    assert_eq!(cpu.regs.gpr[gpr::SI], 0x0005);
}

// --- Encoding table ------------------------------------------------------

/// The executor reads exactly the bytes the encoding table announces, for
/// every first opcode byte and every `ModRM` byte.
#[test]
fn executor_and_table_agree_on_instruction_length() {
    for opcode in 0..=0xffu8 {
        let form = FORMS[usize::from(opcode)];
        if form == Form::Prefix {
            continue;
        }
        let modrm_values = if form.has_modrm() {
            0..=0xffu8
        } else {
            0..=0u8
        };
        for modrm in modrm_values {
            let code = [opcode, modrm, 0x02, 0x00, 0x02, 0x00, 0x02, 0x00];
            CODE_BYTES.set(0);
            run_with(&code, |cpu, _| {
                cpu.regs.gpr[gpr::BX] = 0x4000;
                cpu.regs.gpr[gpr::BP] = 0x5000;
                cpu.regs.gpr[gpr::SI] = 0x0100;
                cpu.regs.gpr[gpr::DI] = 0x0200;
            });
            let mut expected = 1;
            if form.has_modrm() {
                expected += usize::from(modrm_bytes(modrm));
            }
            expected += usize::from(trailing_bytes(opcode, (modrm >> 3) & 7));
            assert_eq!(
                CODE_BYTES.get(),
                expected,
                "opcode {opcode:#04x} modrm {modrm:#04x}"
            );
        }
    }
}

/// The prefix bytes of the table are the ones the executor treats as
/// prefixes: four segment overrides, `LOCK` and the two repeats.
#[test]
fn prefix_bytes() {
    let prefixes: Vec<usize> = (0..256)
        .filter(|&byte| FORMS[byte] == Form::Prefix)
        .collect();
    assert_eq!(prefixes, [0x26, 0x2e, 0x36, 0x3e, 0xf0, 0xf2, 0xf3]);
    for prefix in prefixes {
        // Prefix, then NOP: one step, two bytes.
        let (cpu, _, step) = run(&[prefix as u8, 0x90]);
        assert_eq!(cpu.regs.ip, CODE_OFFSET + 2);
        assert_eq!(step.event, Event::Executed);
    }
}

// --- Clock counts --------------------------------------------------------

/// The penalties measured by \[7] (quirk 5): one clock for a word access at
/// an odd address, two for an address made of two registers, plus the bus
/// wait states.
#[test]
fn timing_penalties() {
    // MOV AX, [direct].
    let even = run(&[0x8b, 0x06, 0x10, 0x00]).2.clocks;
    let odd = run(&[0x8b, 0x06, 0x11, 0x00]).2.clocks;
    assert_eq!(odd, even + 1);
    // The byte form does not care.
    let even = run(&[0x8a, 0x06, 0x10, 0x00]).2.clocks;
    let odd = run(&[0x8a, 0x06, 0x11, 0x00]).2.clocks;
    assert_eq!(odd, even);
    // MOV AL, [BX] against MOV AL, [BX + SI].
    let single = run(&[0x8a, 0x07]).2.clocks;
    let pair = run(&[0x8a, 0x00]).2.clocks;
    assert_eq!(pair, single + 2);
    // Wait states reported by the bus are added to the step.
    let plain = run(&[0x90]).2.clocks;
    let waited = run_with(&[0x90], |_, bus| bus.wait = 3).2.clocks;
    assert_eq!(waited, plain + 3);
}

/// Clocks of one step with every penalty kept out: even addresses, single
/// register effective addresses, even transfer targets.
fn base_clocks(code: &[u8], flags: u16) -> u32 {
    run_with(code, |cpu, bus| {
        cpu.regs.gpr = [0x0010, 1, 0, 0x0010, STACK_TOP, STACK_TOP, 0, 0];
        cpu.regs.set_flags(flags);
        bus.set_word(data(0x0010), 0x0010);
        bus.set_word(data(0x0012), 0x0020);
    })
    .2
    .clocks
}

/// Every row of the clock table of \[4], register and memory forms, with the
/// counts of \[7] where the measurement differs: `HLT`, `POPA`, `LEAVE`,
/// `BOUND` and the near `JMP` through memory (U-4360). The calls take one clock
/// less, which they lose at their target.
#[test]
fn published_clock_table() {
    let check = |code: &[u8], clocks: u32| {
        assert_eq!(base_clocks(code, 0), clocks, "{code:02x?}");
    };
    // `modrm(reg)` for a register operand (BX) and for the operand at [BX].
    let register = |field: u8| 0xc3 | (field << 3);
    let memory = |field: u8| 0x07 | (field << 3);

    // ADD OR ADC SBB AND SUB XOR CMP; the last does not store.
    for op in 0..8u8 {
        let stored = if op == 7 { 2 } else { 3 };
        for wide in 0..2u8 {
            check(&[op * 8 + wide, register(0)], 1);
            check(&[op * 8 + wide, memory(0)], stored);
            check(&[op * 8 + 2 + wide, register(0)], 1);
            check(&[op * 8 + 2 + wide, memory(0)], 2);
            check(&[op * 8 + 4 + wide, 1, 0], 1);
        }
        for opcode in [0x80, 0x81, 0x83] {
            check(&[opcode, register(op), 1, 0], 1);
            check(&[opcode, memory(op), 1, 0], stored);
        }
    }
    for wide in 0..2u8 {
        // Shifts and rotates: by one, by CL, by an immediate.
        for op in [0, 1, 2, 3, 4, 5, 7] {
            check(&[0xd0 + wide, register(op)], 1);
            check(&[0xd0 + wide, memory(op)], 3);
            check(&[0xd2 + wide, register(op)], 3);
            check(&[0xd2 + wide, memory(op)], 5);
            check(&[0xc0 + wide, register(op), 1], 3);
            check(&[0xc0 + wide, memory(op), 1], 5);
        }
        // TEST, NOT, NEG, MUL, IMUL, INC, DEC, XCHG, MOV.
        for (code, in_register, in_memory) in [
            ([0xf6 + wide, 0], 1, 2),
            ([0x84 + wide, 0], 1, 2),
            ([0xf6 + wide, 2], 1, 3),
            ([0xf6 + wide, 3], 1, 3),
            ([0xf6 + wide, 4], 3, 4),
            ([0xf6 + wide, 5], 3, 4),
            ([0xfe + wide, 0], 1, 3),
            ([0xfe + wide, 1], 1, 3),
            ([0x86 + wide, 0], 3, 5),
            ([0x88 + wide, 0], 1, 1),
            ([0x8a + wide, 0], 1, 1),
            ([0xc6 + wide, 0], 1, 1),
        ] {
            let [opcode, field] = code;
            check(&[opcode, register(field), 1, 0], in_register);
            check(&[opcode, memory(field), 1, 0], in_memory);
        }
        for opcode in [0xa0, 0xa2, 0xa8] {
            check(&[opcode + wide, 0x10, 0], 1);
        }
        // IN and OUT.
        for (opcode, clocks) in [(0xe4, 7), (0xe6, 7), (0xec, 5), (0xee, 5)] {
            check(&[opcode + wide, 0x10], clocks);
        }
        // INS OUTS MOVS CMPS STOS LODS SCAS.
        for (opcode, clocks) in [
            (0x6c, 5),
            (0x6e, 5),
            (0xa4, 5),
            (0xa6, 6),
            (0xaa, 3),
            (0xac, 3),
            (0xae, 4),
        ] {
            check(&[opcode + wide], clocks);
        }
    }
    for (code, clocks) in [
        // DIV and IDIV, byte and word, register and memory.
        (&[0xf6, 0xf3][..], 15),
        (&[0xf7, 0xf3], 23),
        (&[0xf6, 0x37], 16),
        (&[0xf7, 0x37], 24),
        (&[0xf6, 0xfb], 17),
        (&[0xf7, 0xfb], 24),
        (&[0xf6, 0x3f], 18),
        (&[0xf7, 0x3f], 25),
        // IMUL with an immediate.
        (&[0x69, 0xc3, 1, 0], 3),
        (&[0x69, 0x07, 1, 0], 4),
        (&[0x6b, 0xc3, 1], 3),
        (&[0x6b, 0x07, 1], 4),
        // MOV with a segment register, LEA, LES, LDS, MOV immediate.
        (&[0x8c, 0xc3], 1),
        (&[0x8c, 0x07], 3),
        (&[0x8e, 0xc3], 2),
        (&[0x8e, 0x07], 3),
        (&[0x8d, 0x07], 1),
        (&[0xc4, 0x07], 6),
        (&[0xc5, 0x07], 6),
        (&[0xb0, 1], 1),
        (&[0xb8, 1, 0], 1),
        // Stack.
        (&[0x06], 2),
        (&[0x07], 3),
        (&[0x50], 1),
        (&[0x58], 1),
        (&[0x60], 9),
        (&[0x61], 9),
        (&[0x68, 1, 0], 1),
        (&[0x6a, 1], 1),
        (&[0x8f, 0xc3], 1),
        (&[0x8f, 0x07], 3),
        (&[0x9c], 2),
        (&[0x9d], 3),
        (&[0xff, 0xf3], 1),
        (&[0xff, 0x37], 2),
        (&[0xc8, 0, 0, 0], 8),
        (&[0xc8, 0, 0, 1], 14),
        (&[0xc8, 0, 0, 2], 23),
        (&[0xc8, 0, 0, 5], 35),
        (&[0xc9], 3),
        // Transfers, all to even addresses.
        (&[0xe8, 1, 0], 4),
        (&[0xe9, 1, 0], 4),
        (&[0xeb, 0], 4),
        (&[0x9a, 0, 0, 0, 0], 9),
        (&[0xea, 0, 0, 0, 0], 7),
        (&[0xff, 0xd3], 4),
        (&[0xff, 0x17], 5),
        (&[0xff, 0x1f], 11),
        (&[0xff, 0xe3], 4),
        (&[0xff, 0x27], 6),
        (&[0xff, 0x2f], 10),
        (&[0xc3], 6),
        (&[0xc2, 2, 0], 6),
        (&[0xcb], 8),
        (&[0xca, 2, 0], 9),
        (&[0xcf], 10),
        (&[0xcc], 9 + INTERRUPT_SEQUENCE_CLOCKS),
        (&[0xcd, 0x20], 10 + INTERRUPT_SEQUENCE_CLOCKS),
        (&[0xce], 6),
        (&[0x62, 0x07], 14),
        // One-byte instructions.
        (&[0x27], 10),
        (&[0x2f], 11),
        (&[0x37], 9),
        (&[0x3f], 9),
        (&[0x40], 1),
        (&[0x48], 1),
        (&[0x90], 1),
        (&[0x91], 3),
        (&[0x98], 1),
        (&[0x99], 1),
        (&[0x9b], 10),
        (&[0x9e], 4),
        (&[0x9f], 2),
        (&[0xd4, 10], 16),
        (&[0xd5, 10], 6),
        (&[0xd7], 5),
        (&[0xf4], 12),
        (&[0xf5], 4),
        (&[0xf8], 4),
        (&[0xf9], 4),
        (&[0xfa], 4),
        (&[0xfb], 4),
        (&[0xfc], 4),
        (&[0xfd], 4),
        // LOOPNE, LOOPE and LOOP not taken: CX counts down to zero.
        (&[0xe0, 0], 3),
        (&[0xe1, 0], 3),
        (&[0xe2, 0], 2),
        (&[0xe3, 0], 1),
    ] {
        check(code, clocks);
    }
    // Conditional jumps: one clock, four when taken.
    for opcode in 0x70..=0x7f {
        let counts = [0, OF | CF | ZF | SF | PF, ZF, SF, OF, CF, PF]
            .map(|flags| base_clocks(&[opcode, 0], flags));
        assert!(counts.contains(&1) && counts.contains(&4), "{opcode:#04x}");
        assert!(counts.iter().all(|count| matches!(count, 1 | 4)));
    }
    // INTO with the overflow flag, and the taken forms of the loops.
    assert_eq!(base_clocks(&[0xce], OF), 13 + INTERRUPT_SEQUENCE_CLOCKS);
    for (opcode, flags, clocks) in [(0xe0, 0, 6), (0xe1, ZF, 6), (0xe2, 0, 5)] {
        let step = run_with(&[opcode, 0], |cpu, _| {
            cpu.regs.gpr[gpr::CX] = 2;
            cpu.regs.set_flags(flags);
        })
        .2;
        assert_eq!(step.clocks, clocks, "{opcode:#04x}");
    }
    assert_eq!(run(&[0xe3, 0]).2.clocks, 4);
}

/// Counts \[4] leaves out, from \[9] (U-4360).
#[test]
fn unpublished_clocks() {
    assert_eq!(run(&[0xd6]).2.clocks, SALC_CLOCKS);
    // A divisor of zero ends the division early: DIV BL, DIV BX, IDIV BL,
    // IDIV BX, AAM 0.
    for (code, clocks) in [
        ([0xf6, 0xf3], 12),
        ([0xf7, 0xf3], 12),
        ([0xf6, 0xfb], 15),
        ([0xf7, 0xfb], 15),
        ([0xd4, 0x00], 12),
    ] {
        let step = run(&code).2;
        assert_eq!(step.event, Event::Interrupt(0), "{code:02x?}");
        assert_eq!(step.clocks, clocks + INTERRUPT_ENTRY_CLOCKS, "{code:02x?}");
    }
}

// --- Prefetch queue ------------------------------------------------------

/// Clocks of the next `count` steps.
fn clocks_of(cpu: &mut Cpu, bus: &mut TestBus, count: usize) -> u32 {
    (0..count).map(|_| cpu.step(bus, false).clocks).sum()
}

/// `MOV AX, imm16` takes one clock for its three bytes. Once the bytes fetched
/// ahead are gone it runs at the speed of the bus: a word in each clock, or in
/// two with a wait state.
#[test]
fn long_instructions_wait_for_the_bus() {
    let rate = |wait: u32| {
        let (mut cpu, mut bus) = machine(&[0xb8, 0x34, 0x12].repeat(200));
        bus.fetch_wait = wait;
        assert_eq!(clocks_of(&mut cpu, &mut bus, 1), 1);
        clocks_of(&mut cpu, &mut bus, 49);
        clocks_of(&mut cpu, &mut bus, 100)
    };
    assert_eq!(rate(0), 150);
    assert_eq!(rate(1), 300);
}

/// `PUSH AX` uses the bus in its only clock, so nothing is fetched. `NOP`
/// leaves it free.
#[test]
fn the_queue_fills_in_free_clocks() {
    let (mut cpu, mut bus) = machine(&[0x50, 0x50, 0x50, 0x90, 0x90, 0x90]);
    let mut lengths = [0; 6];
    for length in &mut lengths {
        cpu.step(&mut bus, false);
        *length = cpu.queue.len();
    }
    assert_eq!(lengths, [15, 14, 13, 14, 15, 16]);
}

/// A transfer drops the queue. The first fetch at an even address brings two
/// bytes and at an odd one a single byte, and then nothing comes for two
/// clocks: the third of three `NOP` waits one clock behind an even target, and
/// the second waits two behind an odd one. The transfer itself takes the same.
#[test]
fn a_transfer_starts_the_queue_again() {
    let after = |target: u8| {
        let (mut cpu, mut bus) = machine(&[0xeb, target]);
        bus.memory[CODE_BASE as usize + 2..][..0x40].fill(0x90);
        let jump = clocks_of(&mut cpu, &mut bus, 1);
        let length = cpu.queue.len();
        (jump, length, clocks_of(&mut cpu, &mut bus, 3))
    };
    assert_eq!(after(0x10), (4, 2, 4));
    assert_eq!(after(0x11), (4, 1, 5));
}

/// The short loops of \[7], whose rounds its author counted on the console as
/// lines of 256 clocks for 1000 rounds: 19, 31, 54 and 109 (quirk 13).
#[test]
fn short_loops_as_on_the_console() {
    // DEC CX, then two NOP, then the whole fill sequence of the program:
    // NOP, NOP, NOP, IN AL, DX. CLI in the last one.
    let loops: [(&[u8], u32); 4] = [
        (&[0x49], 19),
        (&[0x49, 0x90, 0x90], 31),
        (&[0x90, 0x90, 0x90, 0xec, 0x49], 54),
        (
            &[0x90, 0x90, 0x90, 0xec, 0xfa, 0xfa, 0xfa, 0x90, 0x90, 0x49],
            109,
        ),
    ];
    for (body, lines) in loops {
        let back = -(body.len() as i8) - 2;
        let (mut cpu, mut bus) = machine(&[body, &[0x75, back as u8]].concat());
        cpu.regs.gpr[gpr::CX] = 1000;
        let mut clocks = 0;
        while cpu.regs.gpr[gpr::CX] != 0 {
            clocks += cpu.step(&mut bus, false).clocks;
        }
        assert!((clocks / 256).abs_diff(lines) <= 1, "{clocks} {lines}");
    }
}

/// The queue holds the bytes themselves: `NOP` written over the `INC AX` that
/// follows comes too late, unless a transfer drops the queue.
#[test]
fn changed_code_runs_after_a_transfer() {
    // MOV byte CS:[target], 0x90 behind which INC AX stands.
    let (mut cpu, mut bus) = machine(&[0x2e, 0xc6, 0x06, 0x06, 0x01, 0x90, 0x40]);
    clocks_of(&mut cpu, &mut bus, 2);
    assert_eq!(bus.memory[CODE_BASE as usize + 6], 0x90);
    assert_eq!(cpu.regs.gpr[gpr::AX], 1);
    // The same with JMP short +0 between.
    let (mut cpu, mut bus) = machine(&[0x2e, 0xc6, 0x06, 0x08, 0x01, 0x90, 0xeb, 0x00, 0x40]);
    clocks_of(&mut cpu, &mut bus, 3);
    assert_eq!(cpu.regs.gpr[gpr::AX], 0);
}

/// An address pays one clock when the instruction before named one of its
/// registers as its result \[7]. `MOV AL, [SI]` behind other instructions. An
/// address of two registers and `LEA` do not.
#[test]
fn an_address_waits_for_its_register() {
    let load = |before: &[u8]| {
        let (mut cpu, mut bus) = machine(&[before, &[0x8a, 0x04]].concat());
        clocks_of(&mut cpu, &mut bus, 1);
        clocks_of(&mut cpu, &mut bus, 1)
    };
    let plain = load(&[0x90]);
    // ADD SI, 2 and INC SI.
    assert_eq!(load(&[0x83, 0xc6, 0x02]), plain + 1);
    assert_eq!(load(&[0x46]), plain + 1);
    // INC DI.
    assert_eq!(load(&[0x47]), plain);
    // LODSB moves SI on without naming it.
    assert_eq!(load(&[0xac]), plain);
    // INC SI, then MOV AL, [BX + SI] or LEA AX, [SI], against NOP.
    for address in [[0x8a, 0x00], [0x8d, 0x04]] {
        let behind = |before: u8| {
            let (mut cpu, mut bus) = machine(&[before, address[0], address[1]]);
            clocks_of(&mut cpu, &mut bus, 2)
        };
        assert_eq!(behind(0x46), behind(0x90), "{address:x?}");
    }
}

/// A segment full of prefixes never gets to an instruction, and no interrupt
/// comes through. Each step is one round of it.
#[test]
fn a_stream_of_prefixes_alone() {
    let (mut cpu, mut bus) = machine(&[]);
    bus.memory.fill(0x26);
    cpu.regs.set_flag(IF, true);
    // The request comes after the first prefix.
    for request in [false, true, true] {
        let step = cpu.step(&mut bus, request);
        assert_eq!(step.event, Event::Executed);
        // Two bytes a clock from this bus, less what the queue held. The
        // prefixes themselves are free here (U-4374).
        assert!((0x7F00..=0x8100).contains(&step.clocks), "{}", step.clocks);
        assert_eq!(cpu.regs.ip, CODE_OFFSET);
        assert_eq!(bus.acknowledged, 0);
    }
}
