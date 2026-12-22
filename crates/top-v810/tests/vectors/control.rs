// SPDX-License-Identifier: MPL-2.0

use super::{Asm, Machine, START, compare_cuts, load};
use top_v810::{
    BusResult, BusState, Event, ExceptionKind, Halt, InterruptLines, Phase, Space, Width, WordBus,
    psw::*,
};

#[test]
fn branch_and_setf_share_all_predicates() {
    // At S=1, OV=1, CY=0, Z=0, signed less-than is false.
    let taken = [
        true, false, false, false, true, true, false, false, false, true, true, true, false, false,
        true, true,
    ];
    for (code, yes) in (0u8..).zip(taken) {
        let mut branch = Machine::one(0x20 | (code >> 1), 7, (code & 1) << 4, None, 0, 0, S | OV);
        let row = branch.retire();
        assert_eq!(row.next_pc, START + if yes { 8 } else { 4 });
        assert_eq!(branch.clocks, if yes { 3 } else { 1 });
        assert_eq!(branch.status(), S | OV);
        let mut setf = Machine::one(0x12, code | 16, 2, None, 7, 0, S | OV);
        setf.retire();
        assert_eq!((setf.reg(2), setf.status()), (u32::from(yes), S | OV));
    }
}

#[test]
fn redirects_and_reserved_registers() {
    let mut m = Machine::one(6, 1, 31, None, 0, 0x2003, S);
    assert_eq!(m.retire().next_pc, 0x2002);
    assert_eq!((m.clocks, m.status()), (3, S));
    for (link, opcode) in [(false, 0x2a), (true, 0x2b)] {
        let mut m = Machine::one(opcode, 0, 0, Some(9), 0, 0, 0);
        assert_eq!(m.retire().next_pc, START + 10);
        assert_eq!((m.clocks, m.reg(31)), (5, if link { START + 6 } else { 0 }));
    }
    for (id, value) in [
        (4, 0xfff0),
        (6, 0x8100),
        (7, 0xe0),
        (8, 0),
        (30, 6),
        (31, 0),
    ] {
        let mut m = Machine::one(0x1d, id, 2, None, 0xabcd, 0, CY);
        m.retire();
        assert_eq!((m.reg(2), m.status()), (value, CY));
    }
    let mut m = Machine::one(0x1c, 1, 2, None, u32::MAX, 0, 0);
    m.retire();
    assert_eq!(m.cpu.system_register(1), MASK);
}

#[test]
fn illegal_short_long_trap_and_duplex() {
    for (op, x, tail, saved_pc, handler, code, ticks) in [
        (0x16, 0, None, START + 2, 0xffff_ff90, 0xff90, 1),
        (0x1b, 0, None, START + 2, 0xffff_ff90, 0xff90, 1),
        (0x1e, 0, None, START + 2, 0xffff_ff90, 0xff90, 1),
        (0x1f, 4, None, START + 2, 0xffff_ff90, 0xff90, 1),
        (0x32, 0, None, START + 2, 0xffff_ff90, 0xff90, 1),
        (0x36, 0, None, START + 2, 0xffff_ff90, 0xff90, 1),
        (0x3e, 0, Some(0x2001), START + 2, 0xffff_ff90, 0xff90, 3),
        (0x18, 19, None, START + 4, 0xffff_ffb0, 0xffb3, 15),
    ] {
        let mut m = Machine::one(op, x, 31, tail, 0, 0, CY);
        let retired = m.retire();
        assert_eq!(
            (
                retired.next_pc,
                m.cpu.system_register(0),
                m.cpu.system_register(4),
                m.clocks
            ),
            (handler, saved_pc, code, ticks)
        );
        assert_eq!(m.board.effects.len(), if tail.is_some() { 2 } else { 1 });
        assert_eq!(m.cpu.system_register(1), CY);
    }
    let mut m = Machine::one(0x18, 2, 0, None, 0, 0, EP | CY);
    m.retire();
    assert_eq!(m.exceptions.last().unwrap().kind, ExceptionKind::Duplex);
    assert_eq!(
        (
            m.cpu.system_register(2),
            m.cpu.system_register(3),
            m.cpu.system_register(4)
        ),
        (START + 4, EP | CY, 0xffa2_fff0)
    );
    let mut reti = Asm::new();
    reti.op16(0x19, 31, 31);
    m.board.program(0xffff_ffd0, reti);
    m.retire();
    assert_eq!((m.cpu.pc(), m.status()), (START + 4, EP | CY));
}

#[test]
fn fatal_vector_is_three_ordered_writes_then_reset_only() {
    let mut m = Machine::one(0x18, 19, 0, None, 0, 0, EP | NP | CY);
    m.board.write = WordBus::Split16;
    let mut m = compare_cuts(m);
    let writes: Vec<_> = m
        .board
        .effects
        .iter()
        .filter_map(|&(_, beat, _)| beat.write.map(|v| (beat.address, v)))
        .collect();
    assert_eq!(
        writes,
        [
            (0, 0xffb3),
            (2, 0xffff),
            (4, EP | NP | CY),
            (6, 0),
            (8, START + 4),
            (10, 0)
        ]
    );
    m.cpu.set_interrupts(InterruptLines {
        nmi: true,
        irq: Some(15),
    });
    assert_eq!(m.next(), Event::Halted(Halt::Fatal));
    m.cpu.request_reset();
    assert!(matches!(m.next(), Event::Exception(e) if e.kind == ExceptionKind::Reset));
    assert_eq!(
        (m.cpu.pc(), m.cpu.halt(), m.status()),
        (0xffff_fff0, Halt::Running, NP)
    );
}

#[test]
fn halt_irq_level_threshold_nmi_and_reti() {
    let mut m = Machine::one(0x1a, 31, 31, None, 0, 0, 15 << 16);
    m.retire();
    m.cpu.set_interrupts(InterruptLines {
        irq: Some(14),
        nmi: false,
    });
    assert_eq!(m.next(), Event::Halted(Halt::Normal));
    assert_eq!(m.board.effects.len(), 1);
    m.cpu.set_interrupts(InterruptLines {
        irq: Some(15),
        nmi: false,
    });
    assert!(
        matches!(m.next(), Event::Exception(e) if e.kind == ExceptionKind::Interrupt
        && e.code == 0xfef0 && e.return_pc == START + 4)
    );
    assert_eq!(m.status(), (15 << 16) | EP | ID);
    m.cpu.set_interrupts(InterruptLines {
        irq: None,
        nmi: true,
    });
    assert!(
        matches!(m.next(), Event::Exception(e) if e.kind == ExceptionKind::Nmi
        && e.return_pc == 0xffff_fef0)
    );
    assert_eq!(m.cpu.system_register(4), 0xffd0_fef0);
    assert_eq!(m.status(), (15 << 16) | NP | EP | ID);
    let mut reti = Asm::new();
    reti.op16(0x19, 0, 0);
    m.board.program(0xffff_ffd0, reti);
    m.retire();
    assert_eq!(
        (m.cpu.pc(), m.status()),
        (0xffff_fef0, (15 << 16) | EP | ID)
    );

    let mut m = Machine::one(0x1a, 0, 0, None, 0, 0, ID);
    m.retire();
    m.cpu.set_interrupts(InterruptLines {
        irq: Some(15),
        nmi: false,
    });
    assert_eq!(m.next(), Event::Halted(Halt::Normal));
}

#[test]
fn address_trap_compares_issue_pc_only() {
    for trap in [true, false] {
        let mut asm = Asm::new();
        asm.op16(0x1c, 25, 1);
        asm.op16(0x1c, 5, 2);
        asm.op32(0x28, 0, 4, 55);
        let mut m = Machine::new(
            asm,
            &[(1, if trap { START + 4 } else { START + 6 }), (2, AE)],
        );
        m.retire();
        m.retire();
        if trap {
            let count = m.board.effects.len();
            assert!(
                matches!(m.next(), Event::Exception(e) if e.code == 0xffc0 && e.return_pc == START+4)
            );
            assert_eq!(m.status(), EP | ID);
            assert_eq!(m.cpu.system_register(1), AE);
            assert_eq!(m.board.effects.len(), count);
        } else {
            assert_eq!(m.retire().next_pc, START + 8);
            assert_eq!(m.reg(4), 55);
        }
    }
}

#[test]
fn abortable_instructions_preserve_operands_and_flags_then_restart() {
    for (op, tail) in [(9, None), (11, None), (0x3e, Some(4 << 10))] {
        let mut m = Machine::one(op, 1, 2, tail, 0x3f80_0000, 0x3f80_0000, OV);
        assert!(m.cpu.set_register(30, 0x55ca));
        let fa = m.reg(2);
        while m.cpu.continuation().phase != Phase::Execute {
            m.next();
        }
        m.cpu.set_interrupts(InterruptLines {
            irq: Some(5),
            nmi: false,
        });
        assert!(
            matches!(m.next(), Event::Exception(e) if e.kind == ExceptionKind::Interrupt && e.return_pc == START+2)
        );
        assert_eq!(
            (m.reg(2), m.reg(30), m.cpu.system_register(1)),
            (fa, 0x55ca, OV)
        );
        m.cpu.set_interrupts(InterruptLines::default());
        let mut reti = Asm::new();
        reti.op16(0x19, 0, 0);
        m.board.program(0xffff_fe50, reti);
        assert_eq!(m.retire().next_pc, START + 2);
        m.retire();
        assert_eq!(m.reg(2), if op == 0x3e { 0x4000_0000 } else { 1 });
    }
}

#[test]
fn cache_demands_each_subblock_and_keeps_stale_code_without_snoop() {
    for width in [WordBus::Native32, WordBus::Split16] {
        let mut asm = Asm::new();
        asm.op16(0x1c, 24, 1);
        asm.op32(0x28, 0, 2, 7); // PC+2 crosses the two words in one entry.
        asm.op32(0x28, 0, 3, 8); // PC+6 crosses two entries.
        let mut m = Machine::new(asm, &[(1, 2)]);
        m.board.fetch = width;
        m.board.wait = 4;
        m.retire();
        m.board.effects.clear();
        let m = compare_cuts(m);
        let mut m = compare_cuts(m);
        assert_eq!((m.reg(2), m.reg(3)), (7, 8));
        let fills: Vec<_> = m
            .board
            .effects
            .iter()
            .map(|&(_, beat, _)| beat.address)
            .collect();
        if width == WordBus::Native32 {
            assert_eq!(fills, [START, START + 4, START + 8]);
            assert_eq!(m.clocks, 9);
        } else {
            assert_eq!(
                fills,
                [
                    START,
                    START + 2,
                    START + 4,
                    START + 6,
                    START + 8,
                    START + 10
                ]
            );
            assert_eq!(m.clocks, 12);
        }
        let mut patch = Asm::new();
        patch.op16(0x10, 15, 2);
        m.board.program(START + 2, patch);
        assert!(m.cpu.set_pc(START + 2));
        m.board.effects.clear();
        m.retire();
        assert_eq!(m.reg(2), 7);
        assert!(m.board.effects.is_empty());
        m.board.cache_enable = false;
        assert!(m.cpu.set_pc(START + 2));
        m.retire();
        assert_eq!(m.reg(2), 15);
        m.board.cache_enable = true;
        assert!(m.cpu.set_pc(START + 2));
        m.retire();
        assert_eq!(m.reg(2), 7);
        assert_eq!(m.board.effects.len(), 1);
    }
}

#[test]
fn cache_dump_restore_clear_wrap_and_valid_tags() {
    const IMAGE: u32 = 0x4000;
    let mut asm = Asm::new();
    asm.op16(0x1c, 24, 1);
    asm.op16(0x10, 7, 2);
    let mut m = Machine::new(asm, &[(1, 2)]);
    m.retire();
    m.retire();
    // Entry zero now contains just one valid word, tag 4.
    let mut dump = Asm::new();
    dump.op16(0x1c, 24, 3);
    m.board.program(START + 4, dump);
    assert!(m.cpu.set_register(3, IMAGE | 0x10));
    let before = m.clocks;
    let mut m = compare_cuts(m);
    assert_eq!(m.clocks - before, 771); // miss + LDSR + 384x2
    assert_eq!(m.board.inspect(IMAGE + 1024), 0x00c0_0004);
    let mut clear = Asm::new();
    clear.op16(0x1c, 24, 4);
    m.board.program(START + 6, clear);
    assert!(m.cpu.set_register(4, (126 << 20) | (4 << 8) | 3));
    m.retire(); // ICE was off during this fetch; clears entries 126,127,0,1.
    let mut patch = Asm::new();
    patch.op16(0x10, 8, 2);
    m.board.program(START + 2, patch);
    assert!(m.cpu.set_pc(START + 2));
    m.retire();
    assert_eq!(m.reg(2), 8);

    // Restore data and valid flags verbatim, masking the high tag byte.
    let mut restore = Asm::new();
    restore.op16(0x1c, 24, 5);
    m.board.program(START + 8, restore);
    m.board.word(IMAGE + 1024, 0xff40_0004); // valid sub-block zero only
    assert!(m.cpu.set_register(5, IMAGE | 0x22));
    m.board.read = WordBus::Split16;
    assert!(m.cpu.set_pc(START + 8));
    let before = m.clocks;
    let mut m = compare_cuts(m);
    assert_eq!(m.clocks - before, 1539); // native fetch miss + LDSR + 768x2
    assert!(m.cpu.set_pc(START + 2));
    m.board.effects.clear();
    m.retire();
    assert_eq!(m.reg(2), 7);
    assert!(m.board.effects.is_empty());
    assert!(m.cpu.set_pc(START + 6));
    m.retire();
    assert_eq!(m.board.effects[0].1.address, START + 4);
}

#[test]
fn held_irq_during_maintenance_and_branch_alignment() {
    let mut m = Machine::one(0x1c, 24, 2, None, 0x4000_0012, 0, 0);
    while m.cpu.continuation().phase != Phase::Maintenance {
        m.next();
    }
    m.cpu.set_interrupts(InterruptLines {
        irq: Some(3),
        nmi: false,
    });
    m.cpu.set_interrupts(InterruptLines::default());
    m.retire();
    assert!(matches!(m.next(), Event::Exception(e) if e.code == 0xfe30 && e.return_pc == START+4));

    let mut asm = Asm::new();
    asm.op16(0x1c, 24, 1);
    asm.branch(5, 4);
    asm.op16(0x10, 8, 1);
    asm.op16(0x10, 7, 2);
    let mut m = Machine::new(asm, &[(1, 2)]);
    m.retire();
    let before = m.clocks;
    assert_eq!(m.retire().next_pc, START + 6);
    assert_eq!(m.clocks - before, 6); // two for fill, three taken, one alignment charge
    m.retire();
    assert_eq!(m.reg(2), 7);
}

#[test]
fn conflicting_grants_and_unapplied_restores_are_rejected() {
    let mut m = Machine::one(0x34, 1, 2, Some(0), 0x25, 0x2000, 0);
    let beat = loop {
        if let Event::Request(beat) = m.cpu_event() {
            if beat.space == Space::Memory {
                break beat;
            }
            let grant = m.grant(beat);
            m.apply(grant);
        }
    };
    assert_eq!(m.cpu_event(), Event::Request(beat));
    let grant = m.grant(beat);
    assert!(m.cpu.complete_bus(grant, BusResult::Read(0)).is_err());
    let saved = m.cpu.snapshot();
    assert!(m.cpu.restore(saved, Some(BusState::Request(beat))).is_err());
    assert_eq!(m.cpu.snapshot(), saved);
    m.apply(grant);
    assert!(m.cpu.restore(saved, m.receipt).is_err());
    m.round_trip();
    m.retire();
    assert_eq!(m.board.inspect(0x2000), 0x25);
    assert_eq!(
        m.board
            .effects
            .iter()
            .filter(|(_, b, _)| b.width == Width::Byte)
            .count(),
        1
    );
}

#[test]
fn cache_tag_change_invalidates_the_sibling() {
    let mut m = Machine::one(0x1c, 24, 2, None, 2, 0, 0);
    for addr in [START + 4, START + 0x400, START] {
        assert!(m.cpu.set_pc(addr));
        let mut op = Asm::new();
        op.op16(0, 0, 0);
        load(&mut m.board.memory, addr, &op.finish());
        m.retire();
    }
    assert!(m.cpu.set_pc(START + 4));
    m.board.effects.clear();
    m.retire();
    assert_eq!(m.board.effects[0].1.address, START + 4);
}

#[test]
fn irq_at_final_div_clock_can_abort_until_results_commit() {
    let line = InterruptLines {
        irq: Some(2),
        nmi: false,
    };
    let mut m = Machine::one(9, 1, 2, None, 7, 3, OV);
    while m.clocks < 38 {
        m.next();
    }
    assert_eq!((m.cpu.continuation().clocks, m.reg(2)), (0, 7));
    let mut committed = m.clone();
    m.cpu.set_interrupts(line);
    assert!(matches!(m.next(), Event::Exception(e) if e.code == 0xfe20 && e.return_pc == START+2));
    assert_eq!((m.reg(2), m.cpu.system_register(1)), (7, OV));

    assert!(matches!(committed.next(), Event::Retired(_)));
    committed.cpu.set_interrupts(line);
    assert!(
        matches!(committed.next(), Event::Exception(e) if e.code == 0xfe20 && e.return_pc == START+4)
    );
    assert_eq!(
        (
            committed.reg(2),
            committed.reg(30),
            committed.cpu.system_register(1)
        ),
        (2, 1, 0)
    );
}

#[test]
fn reset_preserves_an_applied_grant_without_reissuing_it() {
    let mut m = Machine::one(0x37, 1, 2, Some(0), 0x1122_3344, 0x2000, 0);
    m.board.write = WordBus::Split16;
    let grant = loop {
        if let Event::Request(beat) = m.cpu_event() {
            let grant = m.grant(beat);
            if beat.space == Space::Memory {
                break grant;
            }
            m.apply(grant);
        }
    };
    m.cpu.request_reset();
    m.round_trip();
    assert_eq!(m.next(), Event::Waiting(grant));
    m.apply(grant);
    m.round_trip();
    assert!(matches!(m.next(), Event::Exception(e) if e.kind == ExceptionKind::Reset));
    assert_eq!(m.board.inspect(0x2000), 0x3344);
    assert_eq!(
        m.board
            .effects
            .iter()
            .filter(|(_, b, _)| b.space == Space::Memory)
            .count(),
        1
    );
}

/// Runs to the instruction event and one event further, as a debugger cut does.
fn cut_after_instruction(m: &mut Machine) -> Event {
    while !matches!(m.next(), Event::Instruction(_)) {}
    m.cpu_event()
}

#[test]
fn edits_reach_the_instruction_that_has_not_executed() {
    let mut program = Asm::new();
    program.op16(0, 1, 2); // MOV r1, r2
    let code = program.finish();
    let mut m = Machine::one(0x1c, 24, 2, None, 2, 0, 0);
    m.retire(); // LDSR sets CHCW.ICE.
    load(&mut m.board.memory, START + 0x20, &code);
    // An uncached fetch on the bus, a refill, then a hit with latched operands.
    for (cached, value) in [(false, 0x55), (true, 0xaa), (true, 0x33)] {
        m.board.cache_enable = cached;
        assert!(m.cpu.set_pc(START + 0x20));
        let event = cut_after_instruction(&mut m);
        assert_eq!(matches!(event, Event::Request(_)), !cached);
        assert!(m.cpu.set_register(1, value));
        assert!(m.cpu.set_system_register(0, value));
        if let Event::Request(beat) = event {
            let grant = m.grant(beat);
            m.apply(grant);
        }
        m.round_trip();
        assert_eq!(m.retire().pc, START + 0x20);
        assert_eq!((m.reg(2), m.cpu.system_register(0)), (value, value & !1));
    }

    // A PC edit abandons the fetch in flight.
    m.board.cache_enable = false;
    assert!(m.cpu.set_pc(START + 0x80));
    let Event::Request(beat) = cut_after_instruction(&mut m) else {
        panic!("expected a fetch request")
    };
    m.grant(beat);
    assert!(m.cpu.set_pc(START + 0x20));
    m.receipt = None;
    assert_eq!(m.cpu.bus_state(), None);
    assert_eq!(m.retire().pc, START + 0x20);
}
