// SPDX-License-Identifier: MPL-2.0
extern crate std;

use std::string::ToString;
use std::vec::Vec;

use top_x86::Width;

use super::{Census, Feature, flags, parity};
use crate::decode::{Source, decode};
use crate::execute::bench::{Bench, GLOBAL, at};
use crate::regs::{AF, CF, CR0_EM, OF, PF, Registers, SF, Seg, VM, ZF, gpr};
use crate::{Cpu, Event, Port};

fn cpu(b: &Bench) -> Cpu {
    let mut cpu = Cpu::reset();
    cpu.registers = b.r;
    cpu
}

#[test]
fn trapped_escapes_count() {
    let mut b = Bench::new(&[0xd9, 0xe3]);
    b.r.cr0 |= CR0_EM;
    b.r.idtr.limit = 0x3ff;
    let mut cpu = cpu(&b);
    let mut census = Census::new();
    let mut port = Port::counted(&mut b.ram, &mut census);
    assert_eq!(cpu.step(&mut port, false), Event::Interrupt(7));
    let report = census.report("-").to_string();
    assert_eq!(rows(&report, "escape."), ["escape.d9\t1"]);
    assert_eq!(rows(&report, "exception."), ["exception.07\t1"]);
    assert!(rows(&report, "mode.").is_empty());
}

type Masks = (u32, u32, u32);

/// Read, defined and undefined flags of one 16-bit instruction, with `ECX`.
fn effects(code: &[u8], ecx: u32) -> Masks {
    let mut bytes = code.to_vec();
    bytes.resize(16, 0);
    let i = decode(&mut Bytes(&bytes), false).unwrap();
    let mut r = Registers::reset();
    r.gpr[gpr::ECX] = ecx;
    let flags = flags::effects(&i, &r, i.modrm.map_or(0, |m| m.field));
    (flags.read, flags.defined, flags.undefined)
}

struct Bytes<'a>(&'a [u8]);

impl Source for Bytes<'_> {
    type Fault = ();

    fn next(&mut self) -> Result<u8, ()> {
        let (first, rest) = self.0.split_first().ok_or(())?;
        self.0 = rest;
        Ok(*first)
    }
}

#[test]
fn flag_effects() {
    const SZP: u32 = SF | ZF | PF;
    const ALL: u32 = SZP | CF | AF | OF;
    let none = (0, 0, 0);
    let cases: &[(&str, &[u8], u32, Masks)] = &[
        ("ADC", &[0x10, 0xc0], 0, (CF, ALL, 0)),
        ("XOR", &[0x30, 0xc0], 0, (0, ALL & !AF, AF)),
        ("SHL by 0", &[0xc0, 0xe0, 0], 0, none),
        ("SHL by 32", &[0xc0, 0xe0, 32], 0, none),
        ("SHL by 1", &[0xd0, 0xe0], 0, (0, OF | SZP | CF, AF)),
        ("SHL by CL = 2", &[0xd2, 0xe0], 2, (0, SZP | CF, OF | AF)),
        ("ROL by 1", &[0xd0, 0xc0], 0, (0, OF | CF, 0)),
        ("RCR by CL = 3", &[0xd2, 0xd8], 3, (CF, CF, OF)),
        ("RCR by CL = 0", &[0xd2, 0xd8], 0, none),
        (
            "SHLD by 1",
            &[0x0f, 0xa4, 0xc0, 1],
            0,
            (0, SZP | CF, OF | AF),
        ),
        ("SHLD by CL = 0", &[0x0f, 0xa5, 0xc0], 0, none),
        ("BT", &[0x0f, 0xa3, 0xc0], 0, (0, CF, ALL & !CF)),
        ("BSF", &[0x0f, 0xbc, 0xc0], 0, (0, ZF, ALL & !ZF)),
        ("NOT", &[0xf6, 0xd0], 0, none),
        ("DIV", &[0xf6, 0xf0], 0, (0, 0, ALL)),
        ("IMUL", &[0x69, 0xc0, 1, 0], 0, (0, CF | OF, SZP | AF)),
        ("AAA", &[0x37], 0, (AF, AF | CF, SZP | OF)),
        ("AAM", &[0xd4, 10], 0, (0, SZP, OF | AF | CF)),
        ("CMPSB", &[0xa6], 0, (0, ALL, 0)),
        ("REPE CMPSB, CX = 0", &[0xf3, 0xa6], 0x1_0000, none),
        ("REPE CMPSB, CX = 1", &[0xf3, 0xa6], 1, (0, ALL, 0)),
        (
            "REPE CMPSB, ECX",
            &[0x67, 0xf3, 0xa6],
            0x1_0000,
            (0, ALL, 0),
        ),
        ("SETBE", &[0x0f, 0x96, 0xc0], 0, (CF | ZF, 0, 0)),
        ("JG", &[0x7f, 0], 0, (ZF | SF | OF, 0, 0)),
        ("LOOPE", &[0xe1, 0], 1, (ZF, 0, 0)),
        ("LOOP", &[0xe2, 0], 1, none),
        ("INTO", &[0xce], 0, (OF, 0, 0)),
        ("INC", &[0x40], 0, (0, ALL & !CF, 0)),
        ("LAHF", &[0x9f], 0, (ALL & !OF, 0, 0)),
        ("CMC", &[0xf5], 0, (CF, CF, 0)),
        ("MOV", &[0x88, 0xc0], 0, none),
    ];
    for &(name, code, ecx, expected) in cases {
        assert_eq!(effects(code, ecx), expected, "{name}");
    }
}

fn rows<'a>(report: &'a str, group: &str) -> Vec<&'a str> {
    report
        .lines()
        .filter(|line| line.starts_with(group))
        .collect()
}

#[test]
fn first_stop_and_small_report() {
    let mut b = Bench::new(&[0x90, 0x0f, 0x21, 0xc0]);
    let mut cpu = cpu(&b);
    let mut census = Census::new();
    let mut port = Port::counted(&mut b.ram, &mut census);
    assert_eq!(cpu.step(&mut port, false), Event::Instruction);
    for _ in 0..2 {
        assert_eq!(
            cpu.step(&mut port, false),
            Event::Missing(Feature::DebugRegisters)
        );
    }
    assert_eq!(
        census.report("test-hash").to_string(),
        concat!(
            "media\ttest-hash\n",
            "stop\tdebug registers\t0100:00000201\t00001201\treal\t0\n",
            "mode.real.0\t1\n",
            "register.21\t2\n",
            "missing.debug registers\t2\n",
        ),
    );
}

#[test]
fn escape_opcodes_and_register_move_attempts() {
    let mut b = Bench::new(&[
        0xd8, 0xe3, 0xd9, 0xe3, 0xda, 0xe3, 0xdb, 0xe3, 0xdc, 0xe3, 0xdd, 0xe3, 0xde, 0xe3, 0xdf,
        0xe3, 0x0f, 0x23, 0xc0, 0x0f, 0x24, 0xf0, 0x0f, 0x26, 0xf0,
    ]);
    let mut cpu = cpu(&b);
    let mut census = Census::new();
    let mut port = Port::counted(&mut b.ram, &mut census);
    for _ in 0..8 {
        assert_eq!(cpu.step(&mut port, false), Event::Instruction);
    }
    for feature in [
        Feature::DebugRegisters,
        Feature::TestRegisters,
        Feature::TestRegisters,
    ] {
        assert_eq!(cpu.step(&mut port, false), Event::Missing(feature));
        cpu.registers.eip += 3;
    }
    let report = census.report("-").to_string();
    assert_eq!(
        rows(&report, "escape."),
        [
            "escape.d8\t1",
            "escape.d9\t1",
            "escape.da\t1",
            "escape.db\t1",
            "escape.dc\t1",
            "escape.dd\t1",
            "escape.de\t1",
            "escape.df\t1",
        ]
    );
    assert_eq!(
        rows(&report, "register."),
        ["register.23\t1", "register.24\t1", "register.26\t1"]
    );
    assert_eq!(
        rows(&report, "missing."),
        ["missing.debug registers\t1", "missing.test registers\t2"]
    );
}

#[test]
fn undefined_reads_defined_writes_and_pushf() {
    let mut b = Bench::new(&[
        0xf6, 0xe0, // MUL AL
        0x74, 0,    // JZ
        0x9c, // PUSHF
        0x24, 0xff, // AND AL, FFh
        0x27, // DAA
        0xc0, 0xe0, 2, // SHL AL, 2
        0x70, 0, // JO
        0x04, 0, // ADD AL, 0
        0x70, 0,    // JO
        0x9c, // PUSHF
    ]);
    let mut cpu = cpu(&b);
    let mut census = Census::new();
    let mut port = Port::counted(&mut b.ram, &mut census);
    for _ in 0..10 {
        assert_eq!(cpu.step(&mut port, false), Event::Instruction);
    }
    let report = census.report("-").to_string();
    assert_eq!(
        rows(&report, "undefined_read."),
        [
            "undefined_read.af\t1",
            "undefined_read.zf\t1",
            "undefined_read.of\t1",
        ]
    );
    assert_eq!(
        rows(&report, "undefined_pushf."),
        [
            "undefined_pushf.pf\t1",
            "undefined_pushf.af\t1",
            "undefined_pushf.zf\t1",
            "undefined_pushf.sf\t1",
        ]
    );
}

#[test]
fn descriptors_loaded_but_not_looked_up() {
    let mut b = Bench::protected(
        &[
            0xb8, 8, 0, 0x8e, 0xd8, // MOV DS, AX with large data segment
            0x0f, 0x00, 0xe0, // VERR AX
            0x0f, 0x02, 0xc0, // LAR AX, AX
            0xb8, 0x10, 0, 0x8e, 0xc0, // MOV ES, AX with expand-down segment
            0xb8, 0x18, 0, 0x8e, 0xe0, // MOV FS, AX with conforming code
            0xb8, 0x20, 0, 0x0f, 0x00, 0xd0, // LLDT AX
            0xb8, 0x28, 0, 0x0f, 0x00, 0xd8, // LTR AX
        ],
        0,
    );
    b.segment(8, 0x00ff_ff00, 0x100, 0x92);
    b.poke(0, GLOBAL + 12, 0x00c0_92ff, Width::Dword);
    b.segment(0x10, 0x20000, 0x100, 0x96);
    b.segment(0x18, 0x30000, 0xffff, 0x9e);
    b.segment(0x20, 0x5000, 0x7f, 0x82);
    b.segment(0x28, 0x6000, 0x67, 0x89);
    b.poke(0, GLOBAL + 0x2c, 0x0100_8900, Width::Dword);
    let mut cpu = cpu(&b);
    let mut census = Census::new();
    let mut port = Port::counted(&mut b.ram, &mut census);
    for _ in 0..12 {
        assert_eq!(cpu.step(&mut port, false), Event::Instruction);
    }
    let report = census.report("-").to_string();
    assert_eq!(
        rows(&report, "segment."),
        [
            "segment.conforming_code\t1",
            "segment.data\t1",
            "segment.expand_down\t1",
            "segment.ldt\t1",
            "segment.tss\t1",
            "segment.limit_above_1mib\t1",
            "segment.big\t1",
        ]
    );
    assert_eq!(
        rows(&report, "segment_base."),
        [
            "segment_base.00\t1",
            "segment_base.02\t1",
            "segment_base.03\t1",
            "segment_base.ff\t1",
            "segment_base.above\t1",
        ]
    );
    assert_eq!(
        rows(&report, "system."),
        ["system.lldt\t1", "system.ltr\t1"]
    );
}

#[test]
fn far_transfers_and_privilege_changes() {
    let mut b = Bench::protected(
        &[
            0x9a, 0, 3, 0x13, 0, // direct CALL 0013:0300h
            0x9a, 0, 0, 0x1b, 0, // CALL gate
            0xcd, 0x30, // trap gate
        ],
        3,
    );
    b.r.seg[Seg::Cs as usize].selector = 0x13;
    b.r.seg[Seg::Ss as usize].selector = 0x2b;
    b.r.seg[Seg::Ss as usize].access = at(3, 0x93);
    b.segment(8, 0x1000, 0x0fff, 0x9a);
    b.segment(0x10, 0x1000, 0x0fff, at(3, 0x9a));
    b.segment(0x28, 0x1_0000, 0xffff, at(3, 0x92));
    b.gate(GLOBAL + 0x18, 8, 0x300, at(3, 0x84), 0);
    b.gate(0x6000 + 0x30 * 8, 8, 0x310, at(3, 0x87), 0);
    b.r.idtr.base = 0x6000;
    b.task_stack(false, 0, 0x20);
    b.ram.bytes[0x1300] = 0xcb;
    b.ram.bytes[0x1310] = 0xcf;
    let mut cpu = cpu(&b);
    let mut census = Census::new();
    let mut port = Port::counted(&mut b.ram, &mut census);
    for expected in [Event::Instruction; 4]
        .into_iter()
        .chain([Event::Interrupt(0x30), Event::Instruction])
    {
        assert_eq!(cpu.step(&mut port, false), expected);
    }
    let report = census.report("-").to_string();
    assert_eq!(
        rows(&report, "far."),
        [
            "far.call.same\t1",
            "far.call_gate.changed\t1",
            "far.trap_gate.changed\t1",
            "far.ret.same\t1",
            "far.ret.changed\t1",
            "far.iret.changed\t1",
        ]
    );
    assert_eq!(
        rows(&report, "mode."),
        ["mode.protected16.0\t2", "mode.protected16.3\t4"]
    );
}

#[test]
fn faults_in_delivery_and_stop_in_virtual_8086_mode() {
    let mut b = Bench::protected(&[0xcd, 0x22], 0);
    b.r.idtr.base = 0x6000;
    b.r.idtr.limit = 14 * 8 - 1;
    b.segment(8, 0x1000, 0xffff, 0x9a);
    b.gate(0x6000 + 13 * 8, 8, 0x300, 0x86, 0);
    b.ram.bytes[0x1300..0x1303].copy_from_slice(&[0x0f, 0x21, 0xc0]);
    let mut cpu = cpu(&b);
    let mut census = Census::new();
    let mut port = Port::counted(&mut b.ram, &mut census);
    assert_eq!(cpu.step(&mut port, false), Event::Interrupt(13));
    cpu.registers.eflags |= VM;
    assert_eq!(
        cpu.step(&mut port, false),
        Event::Missing(Feature::DebugRegisters)
    );
    let report = census.report("-").to_string();
    assert_eq!(
        rows(&report, "stop"),
        ["stop\tdebug registers\t0008:00000300\t00001300\tvirtual8086\t3",]
    );
    assert!(rows(&report, "mode.").is_empty());
    assert_eq!(rows(&report, "exception."), ["exception.0d\t1"]);
    assert_eq!(rows(&report, "delivery_fault."), ["delivery_fault.0d\t1"]);
    assert_eq!(rows(&report, "handler."), ["handler.0d\t1"]);
}

#[test]
fn counted_paging_run_has_identical_state_bus_cycles_and_clocks() {
    let (mut plain, mut plain_bus) = parity::program();
    let (mut counted, mut counted_bus) = parity::program();
    let mut census = Census::new();
    parity::run(|| {
        let mut plain_port = Port::new(&mut plain_bus);
        let mut counted_port = Port::counted(&mut counted_bus, &mut census);
        let event = plain.step(&mut plain_port, false);
        assert_eq!(counted.step(&mut counted_port, false), event);
        assert_eq!(plain, counted);
        assert_eq!(plain_port.clock(), counted_port.clock());
        assert_eq!(plain_port.waits(), counted_port.waits());
        event
    });
    assert_eq!(plain_bus.log, counted_bus.log);
    assert_eq!(plain_bus.ram.bytes, counted_bus.ram.bytes);
    let report = census.report("-").to_string();
    let expected = [
        "media -",
        "mode.real.0 11",
        "mode.protected16.0 1",
        "mode.protected32.0 15",
        "mode.protected32.3 5",
        "cr0.pe 1",
        "cr0.mp 1",
        "cr0.em 1",
        "cr0.ts 1",
        "cr0.et 1",
        "cr0.pg 1",
        "system.cr3 2",
        "system.lgdt 1",
        "system.lidt 1",
        "system.ltr 1",
        "prefix.lock 1",
        "segment.code 9",
        "segment.data 10",
        "segment.tss 1",
        "segment.big 9",
        "segment_base.00 10",
        "segment_base.01 10",
        "far.jump.same 1",
        "far.call_gate.changed 1",
        "far.interrupt_gate.changed 2",
        "far.trap_gate.changed 1",
        "far.ret.changed 2",
        "far.iret.changed 2",
        "page.supervisor 3",
        "page.user 2",
        "page.absent 1",
        "page.accessed 5",
        "page.dirty 2",
        "page.fault 1",
        "exception.0d 1",
        "exception.0e 1",
        "delivery_fault.0d 1",
        "handler.0d 1",
        "handler.0e 1",
        "handler.10 1",
        "handler.20 1",
        "undefined_read.zf 1",
    ];
    let report: Vec<_> = report.lines().map(|line| line.replace('\t', " ")).collect();
    assert_eq!(report, expected);
}
