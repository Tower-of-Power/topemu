// SPDX-License-Identifier: MPL-2.0

use alloc::{collections::BTreeMap, vec::Vec};

use crate::{
    Access, Bus, Cpu, Cycle, Halt, Registers,
    cpu::{B, C, H, I, N, P, V, Z},
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Ram(BTreeMap<u16, u8>);

impl Bus for Ram {
    fn read(&mut self, address: u16) -> u8 {
        self.0.get(&address).copied().unwrap_or_default()
    }

    fn write(&mut self, address: u16, value: u8) {
        self.0.insert(address, value);
    }

    fn idle(&mut self) {}
}

fn instruction(cpu: &mut Cpu, ram: &mut Ram) -> Vec<Cycle> {
    let mut trace = Vec::new();
    loop {
        trace.push(cpu.step_cycle(ram).expect("pending CPU cycle"));
        assert!(trace.len() <= 12, "one instruction exceeded DIV timing");
        if cpu.instruction_boundary() {
            return trace;
        }
    }
}

fn one(opcode: u8, registers: Registers) -> (Registers, usize) {
    let mut cpu = Cpu::new(registers);
    let mut ram = Ram(BTreeMap::from([(registers.pc, opcode)]));
    let trace = instruction(&mut cpu, &mut ram);
    (cpu.registers(), trace.len())
}

#[test]
fn every_opcode_retires() {
    for opcode in 0..=u8::MAX {
        let (_, cycles) = one(opcode, Registers::default());
        assert!((2..=12).contains(&cycles), "{opcode:02x}: {cycles}");
    }
}

#[test]
fn multiply_and_divide_flags_and_widths() {
    let (mul, cycles) = one(
        0xcf,
        Registers {
            a: 12,
            y: 3,
            psw: C | H | V | N,
            ..Registers::default()
        },
    );
    assert_eq!((mul.a, mul.y, mul.psw, cycles), (36, 0, C | H | V | Z, 9));
    let (mul, _) = one(
        0xcf,
        Registers {
            a: 255,
            y: 255,
            ..Registers::default()
        },
    );
    assert_eq!((mul.a, mul.y, mul.psw), (1, 254, N));

    let (div, cycles) = one(
        0x9e,
        Registers {
            a: 0x31,
            x: 0x10,
            y: 1,
            psw: C,
            ..Registers::default()
        },
    );
    assert_eq!((div.a, div.y, div.psw, cycles), (0x13, 1, C | H, 12));
    let (div, _) = one(
        0x9e,
        Registers {
            x: 0x10,
            y: 0x20,
            ..Registers::default()
        },
    );
    assert_eq!((div.a, div.y, div.psw), (0xff, 0x10, N | V | H));
    let (div, _) = one(0x9e, Registers::default());
    assert_eq!((div.a, div.y, div.psw), (0xff, 0, N | V | H));
}

#[test]
fn decimal_adjust_preserves_half_carry_and_overflow() {
    let (daa, cycles) = one(
        0xdf,
        Registers {
            a: 0x9a,
            psw: V,
            ..Registers::default()
        },
    );
    assert_eq!((daa.a, daa.psw, cycles), (0, V | C | Z, 3));
    let (das, cycles) = one(
        0xbe,
        Registers {
            a: 0,
            psw: V,
            ..Registers::default()
        },
    );
    assert_eq!((das.a, das.psw, cycles), (0x9a, V | N, 3));
    let (das, _) = one(
        0xbe,
        Registers {
            a: 9,
            psw: V | H | C,
            ..Registers::default()
        },
    );
    assert_eq!((das.a, das.psw), (9, V | H | C));
}

#[test]
fn test_set_and_clear_read_twice_with_subtraction_flags() {
    for (opcode, expected) in [(0x0e, 0xff), (0x4e, 0xf0)] {
        let mut cpu = Cpu::new(Registers {
            a: 0x0f,
            psw: C | V,
            ..Registers::default()
        });
        let mut ram = Ram(BTreeMap::from([
            (0, opcode),
            (1, 0x34),
            (2, 0x12),
            (0x1234, 0xf0),
        ]));
        assert_eq!(
            instruction(&mut cpu, &mut ram),
            [
                Cycle::Read(0, opcode),
                Cycle::Read(1, 0x34),
                Cycle::Read(2, 0x12),
                Cycle::Read(0x1234, 0xf0),
                Cycle::Read(0x1234, 0xf0),
                Cycle::Write(0x1234, expected),
            ],
        );
        assert_eq!(cpu.registers().psw, C | V);
    }
}

#[test]
fn page_call_table_call_and_return_wrap_stack() {
    let mut cpu = Cpu::new(Registers {
        pc: 0x23ff,
        ..Registers::default()
    });
    let mut ram = Ram(BTreeMap::from([
        (0x23ff, 0x4f),
        (0x2400, 0x30),
        (0xff30, 0xf1),
        (0xff31, 0x6f),
        (0xffc0, 0x00),
        (0xffc1, 0x04),
        (0x0400, 0x6f),
    ]));
    assert_eq!(
        instruction(&mut cpu, &mut ram),
        [
            Cycle::Read(0x23ff, 0x4f),
            Cycle::Read(0x2400, 0x30),
            Cycle::Internal,
            Cycle::Write(0x0100, 0x24),
            Cycle::Write(0x01ff, 0x01),
            Cycle::Internal,
        ],
    );
    assert_eq!((cpu.registers().pc, cpu.registers().sp), (0xff30, 0xfe));
    assert_eq!(
        instruction(&mut cpu, &mut ram),
        [
            Cycle::Read(0xff30, 0xf1),
            Cycle::Read(0xff31, 0x6f),
            Cycle::Internal,
            Cycle::Write(0x01fe, 0xff),
            Cycle::Write(0x01fd, 0x31),
            Cycle::Internal,
            Cycle::Read(0xffc0, 0x00),
            Cycle::Read(0xffc1, 0x04),
        ],
    );
    assert_eq!(cpu.registers().pc, 0x0400);
    assert_eq!(instruction(&mut cpu, &mut ram).len(), 5);
    assert_eq!(cpu.registers().pc, 0xff31);
    assert_eq!(instruction(&mut cpu, &mut ram).len(), 5);
    assert_eq!((cpu.registers().pc, cpu.registers().sp), (0x2401, 0));
}

#[test]
fn break_pushes_old_flags_and_reti_restores_them() {
    let initial = Registers {
        pc: 0x20ff,
        sp: 2,
        psw: I | P | C,
        ..Registers::default()
    };
    let mut cpu = Cpu::new(initial);
    let mut ram = Ram(BTreeMap::from([
        (0x20ff, 0x0f),
        (0x2100, 0x55),
        (0xffde, 0x00),
        (0xffdf, 0x40),
        (0x4000, 0x7f),
    ]));
    assert_eq!(
        instruction(&mut cpu, &mut ram),
        [
            Cycle::Read(0x20ff, 0x0f),
            Cycle::Read(0x2100, 0x55),
            Cycle::Write(0x0102, 0x21),
            Cycle::Write(0x0101, 0x00),
            Cycle::Write(0x0100, initial.psw),
            Cycle::Internal,
            Cycle::Read(0xffde, 0),
            Cycle::Read(0xffdf, 0x40),
        ],
    );
    assert_eq!(cpu.registers().psw, B | P | C);
    assert_eq!(
        instruction(&mut cpu, &mut ram),
        [
            Cycle::Read(0x4000, 0x7f),
            Cycle::Read(0x4001, 0),
            Cycle::Internal,
            Cycle::Read(0x0100, initial.psw),
            Cycle::Read(0x0101, 0),
            Cycle::Read(0x0102, 0x21),
        ],
    );
    assert_eq!(
        cpu.registers(),
        Registers {
            pc: 0x2100,
            ..initial
        }
    );
}

#[test]
fn direct_pointer_wrap_and_snapshot_resume() {
    let mut cpu = Cpu::new(Registers {
        x: 1,
        psw: P,
        ..Registers::default()
    });
    let mut ram = Ram(BTreeMap::from([
        (0, 0xe7),
        (1, 0xfe),
        (0x01ff, 0x23),
        (0x0100, 0x81),
        (0x8123, 0x9a),
    ]));
    for _ in 0..4 {
        assert!(cpu.step_cycle(&mut ram).is_some());
    }
    let mut restored = cpu.clone();
    assert_eq!(cpu.request(), Some(Access::Read(0x0100)));
    assert_eq!(
        instruction(&mut cpu, &mut ram),
        [Cycle::Read(0x0100, 0x81), Cycle::Read(0x8123, 0x9a)],
    );
    instruction(&mut restored, &mut ram);
    assert_eq!(restored, cpu);
    assert_eq!((cpu.registers().a, cpu.registers().psw), (0x9a, P | N));
}

#[test]
fn sleep_and_stop_end_fetches() {
    for (opcode, halt) in [(0xef, Halt::Sleep), (0xff, Halt::Stop)] {
        let mut cpu = Cpu::new(Registers::default());
        let mut ram = Ram(BTreeMap::from([(0, opcode)]));
        assert_eq!(
            instruction(&mut cpu, &mut ram),
            [Cycle::Read(0, opcode), Cycle::Read(1, 0), Cycle::Internal,],
        );
        assert_eq!(cpu.halted(), Some(halt));
        assert_eq!(cpu.registers().pc, 1);
        assert_eq!(cpu.step_cycle(&mut ram), None);
    }
}
