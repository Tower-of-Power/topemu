// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::debug::trace::MappedTrace;
use core::num::NonZeroU8;
use top_host_api::{
    AddressSpace, MAX_TRACE_BYTES, SourceId, TraceConfig,
    evidence::{
        ContinuitySegment, EvidencePlane, EvidenceView, MAX_INSTRUCTION_CONTEXTS, OccurrenceId,
        PhysicalSpan, ProducerDescriptor, ProducerId, ProducerKind, StoreDescriptor, StoreId,
    },
};

fn window(first: u64, base: u64, slot: u64) -> InstructionMapping {
    let producer = ProducerId(3);
    let store = StoreId(5);
    let producers = [ProducerDescriptor {
        id: producer,
        name: "test",
        kind: ProducerKind::Cpu { isa: "test16" },
        source: Some(SourceId(1)),
        space: AddressSpace(7),
        unit: NonZeroU8::MIN,
    }];
    let stores = [StoreDescriptor {
        id: store,
        name: "code",
        byte_len: u64::MAX,
    }];
    let planes = [EvidencePlane { producer, store }];
    let view = EvidenceView::new(&producers, &stores, &planes, &[], 0).unwrap();
    let scope = view
        .location_scope(
            producer,
            first,
            PhysicalSpan {
                store,
                start: base,
                end: base + 0x1000,
            },
            OccurrenceId {
                segment: ContinuitySegment(2),
                ordinal: 17,
            },
        )
        .unwrap();
    InstructionMapping {
        scope,
        slot: Some(slot),
        bank: Some(7),
    }
}

fn sample(at: u64, pc: u32, mapping: InstructionMapping) -> MappedStart {
    MappedStart {
        start: InstructionStart {
            at: Time::md(at),
            pc,
            bank: None,
        },
        mapping: Some(mapping),
    }
}

fn level(depth: u32) -> StackLevel {
    StackLevel {
        sp: 0x1000 - 4 * depth,
        supervisor: false,
    }
}

fn edge(at: u64, pc: u32, depth: u32, flow: StackFlow) -> StackBoundary {
    StackBoundary {
        at,
        pc,
        level: level(depth),
        flow,
        interrupt_frame: None,
    }
}

fn call(at: u64, depth: u32, return_pc: u32) -> StackBoundary {
    edge(
        at,
        0x200,
        depth,
        StackFlow::Call {
            return_pc,
            caller: level(depth - 1),
        },
    )
}

fn pop(at: u64, pc: u32, depth: u32) -> StackBoundary {
    edge(
        at,
        pc,
        depth,
        StackFlow::Return {
            popped: level(depth),
        },
    )
}

fn cost(executions: u64, ticks: u64) -> ProfileCost {
    ProfileCost { executions, ticks }
}

fn finish(log: &mut Log, pass: Pass, cut: u64) -> ProfileCpu {
    let symbols = Symbols::default();
    log.finish_at(pass, Some(Time::md(cut)), &symbols);
    log.view(&symbols).m68k
}

fn trace_row(trace: &mut MappedTrace, start: MappedStart) {
    trace.record(SourceId(1), start, [0; MAX_TRACE_BYTES], 2, None);
}

#[test]
fn mapping_keys_separate_wide_bases_slots_and_logical_aliases() {
    let base = 1_u64 << 55;
    let a = window(0, base, 1);
    let b = window(0, base + 0x1_0000, 1);
    let c = window(0, base, 0x1_0001);
    let alias = window(0x1000, base, 1);
    let wide = InstructionMapping {
        bank: Some(0x1_0007),
        ..a
    };
    assert_eq!(
        a.scope.at(0x100).unwrap().physical_offset(),
        alias.scope.at(0x1100).unwrap().physical_offset()
    );
    let mut trace = MappedTrace::new(TraceConfig::default(), 5);
    let mut log = Log::with_banking(5, Banking::Reported);
    let mut pass = log.begin();
    for (index, mapping) in [a, b, c, alias, wide, a].into_iter().enumerate() {
        let pc = if mapping == alias { 0x1100 } else { 0x100 };
        let at = index as u64 * 10;
        let start = sample(at, pc, mapping);
        trace_row(&mut trace, start);
        pass.start(0, start);
        pass.boundary(0, edge(at + 4, pc + 2, 0, StackFlow::Ordinary), None);
    }
    let view = finish(&mut log, pass, 60);
    let rows = trace.view();
    assert_eq!(rows.contexts, view.contexts);
    assert_eq!(rows.contexts.rows(), &[a, b, c, alias, wide]);
    assert_eq!(rows.entries[0].context, rows.entries[5].context);
    assert_eq!(rows.entries[4].bank, None);
    assert_eq!(rows.entries[3].bank, Some(7));
    assert_eq!(
        (view.pcs.len(), view.functions.len(), view.calls.nodes.len()),
        (5, 5, 5)
    );
    assert_eq!(view.pcs[0].cost, cost(2, 8));
    for (i, row) in rows.entries[..5].iter().enumerate() {
        let address = view.calls.nodes[i].entry;
        assert_eq!(
            (address.pc, address.bank, address.context),
            (row.pc, row.bank, row.context)
        );
        assert_eq!(
            view.calls.nodes[i].self_cost,
            cost(if i == 0 { 2 } else { 1 }, if i == 0 { 8 } else { 4 })
        );
    }
    assert_eq!(view.calls.folded(6).lines().count(), 5);
    assert_ne!(view.calls.frame(0, 6), view.calls.frame(1, 6));
    assert_eq!(view.total, cost(6, 24));
    assert_eq!(view.loss, ProfileLoss::default());
}

#[test]
fn mapped_recursion_and_irq_credit_the_observed_destination_and_saved_return() {
    let a = window(0, 0, 0);
    let b = window(0, 0x1_0000, 0);
    let irq = window(0, 0x2_0000, 0);
    let mut log = Log::with_banking(1, Banking::Reported);
    let mut pass = log.begin();
    pass.start(0, sample(0, 0x100, a));
    pass.boundary(0, call(3, 1, 0x102), Some(a));
    let before = finish(&mut log, pass, 3);
    assert_eq!(before.calls.nodes.len(), 1);
    assert_eq!(before.functions[0].entries, 0);
    let mut pass = log.begin();
    pass.start(0, sample(3, 0x200, b));
    pass.boundary(0, call(8, 2, 0x202), Some(b));
    pass.start(0, sample(8, 0x200, b));
    pass.boundary(0, edge(10, 0x202, 2, StackFlow::Ordinary), None);
    let mut interrupt = edge(11, 0x200, 3, StackFlow::Interrupt);
    interrupt.interrupt_frame = Some((0x202, level(2)));
    pass.boundary(0, interrupt, Some(b));
    pass.start(0, sample(11, 0x200, irq));
    pass.boundary(0, pop(18, 0x202, 2), None);
    pass.start(0, sample(18, 0x202, b));
    pass.boundary(0, pop(22, 0x202, 1), None);
    pass.start(0, sample(22, 0x202, b));
    pass.boundary(0, pop(28, 0x102, 0), None);
    pass.start(0, sample(28, 0x102, a));
    pass.boundary(0, edge(29, 0x104, 0, StackFlow::Ordinary), None);
    let cpu = finish(&mut log, pass, 30);
    assert_eq!(cpu.loss, ProfileLoss::default());
    assert_eq!(cpu.total, cost(7, 28));
    assert_eq!(cpu.contexts.rows(), &[a, b, irq]);
    let paths = &cpu.calls;
    assert_eq!(paths.depths(), [0, 1, 2, 3]);
    assert_eq!(
        paths.inclusive(),
        [cost(7, 28), cost(5, 24), cost(3, 13), cost(1, 7)]
    );
    assert_eq!(paths.nodes[1].entry, paths.nodes[2].entry);
    assert_ne!(paths.nodes[2].entry, paths.nodes[3].entry);
    let recursive = &cpu.functions[0];
    assert_eq!(recursive.entries, 2);
    assert_eq!(recursive.self_cost, cost(4, 17));
    assert_eq!(recursive.inclusive_cost, cost(8, 37));
    assert_eq!(cpu.contexts.get(recursive.entry.context.unwrap()), Some(b));
    assert_eq!(cpu.functions.len(), 3);
}

#[test]
fn mapped_remap_inside_call_and_unresolved_destination_break_the_chain() {
    let a = window(0, 0, 0);
    let b = window(0, 0x1_0000, 0);
    let mut log = Log::with_banking(1, Banking::Reported);
    let mut pass = log.begin();
    pass.start(0, sample(0, 0x100, a));
    pass.boundary(0, call(3, 1, 0x102), Some(a));
    pass.start(0, sample(3, 0x200, b));
    pass.boundary(0, edge(4, 0x200, 1, StackFlow::Ordinary), None);
    pass.start(0, sample(4, 0x200, a));
    pass.boundary(0, call(8, 2, 0x202), Some(a));
    pass.start(0, sample(8, 0x400, b));
    pass.boundary(0, edge(10, 0x402, 2, StackFlow::Ordinary), None);
    let cpu = finish(&mut log, pass, 11);
    assert_eq!(cpu.loss.stack_discontinuities, 2);
    assert_eq!(cpu.loss.omitted_function_entries, 1);
    assert_eq!(cpu.calls.nodes[1].self_cost, cost(1, 1));
    assert_eq!(cpu.calls.nodes[2].parent, None);
    assert_eq!(cpu.calls.nodes[2].self_cost, cost(1, 4));
    assert_eq!(cpu.total, cost(4, 10));
}

#[test]
fn saturated_mapping_dictionaries_omit_cost_without_reusing_live_ids() {
    let mut trace = MappedTrace::new(
        TraceConfig {
            capacity: 2,
            ..TraceConfig::default()
        },
        1,
    );
    let mut log = Log::with_banking(1, Banking::Reported);
    let mut pass = log.begin();
    let first = window(0, 0, 0);
    for index in 0..=MAX_INSTRUCTION_CONTEXTS + 1 {
        let slot = if index > MAX_INSTRUCTION_CONTEXTS {
            0
        } else {
            index as u64
        };
        let at = index as u64 * 2;
        let start = sample(at, 0x100, window(0, 0, slot));
        trace_row(&mut trace, start);
        pass.start(0, start);
        pass.boundary(0, edge(at + 2, 0x102, 0, StackFlow::Ordinary), None);
    }
    let cpu = finish(&mut log, pass, 10_000);
    let rows = trace.view();
    assert_eq!(cpu.contexts, rows.contexts);
    assert_eq!(cpu.contexts.dropped(), 1);
    assert_eq!(rows.entries[0].context, Some(ContextId::LOST));
    assert_eq!(rows.entries[0].bank, None);
    assert_eq!(rows.entries[1].bank, Some(7));
    assert_eq!(
        rows.contexts.get(rows.entries[1].context.unwrap()),
        Some(first)
    );
    assert_eq!(cpu.pcs.len(), MAX_INSTRUCTION_CONTEXTS);
    assert_eq!(cpu.pcs[0].cost, cost(2, 4));
    assert_eq!(cpu.loss.omitted_pcs, cost(1, 2));
    assert_eq!(cpu.loss.omitted_function_self, cost(1, 2));
    assert_eq!(cpu.loss.omitted_function_inclusive, cost(1, 2));
    assert_eq!(cpu.calls.omitted, cost(1, 2));
    let kept: u64 = cpu.calls.nodes.iter().map(|n| n.self_cost.ticks).sum();
    assert_eq!(kept + cpu.calls.omitted.ticks, cpu.total.ticks);
    trace.clear(2);
    assert_eq!(trace.view().contexts, ContextDictionary::default());
    assert_eq!(rows.contexts.rows()[0], first);
}

#[test]
fn rejected_mapping_cannot_supply_a_compatibility_bank() {
    let mut trace = MappedTrace::new(TraceConfig::default(), 1);
    let mapping = window(0, 0, 0);
    let mut outside = sample(0, 0x1000, mapping);
    outside.start.bank = Some(3);
    trace_row(&mut trace, outside);
    let rows = trace.view();
    assert!(rows.contexts.rows().is_empty());
    assert_eq!(rows.contexts.dropped(), 1);
    assert_eq!(rows.entries[0].context, Some(ContextId::LOST));
    assert_eq!(rows.entries[0].bank, None);
}

#[test]
fn mapped_replay_withdraws_discovery_equality_and_failed_passes() {
    let a = window(0, 0, 0);
    let b = window(0, 0, 1);
    let withdrawn = window(0, 0, 2);
    let run = |replay| {
        let mut log = Log::with_banking(1, Banking::Reported);
        log.sync(Time::md(0), 1);
        let mut pass = log.begin();
        let mark = pass.mark();
        if replay {
            pass.start(0, sample(0, 0x100, withdrawn));
            pass.boundary(0, call(2, 1, 0x102), Some(withdrawn));
            pass.rewind(&mark);
        }
        pass.start(0, sample(0, 0x100, a));
        pass.boundary(0, call(2, 1, 0x102), Some(a));
        if replay {
            let at_cut = pass.mark();
            pass.start(0, sample(2, 0x200, withdrawn));
            pass.rewind(&at_cut);
            pass.start(0, sample(2, 0x200, withdrawn));
            let prefix = finish(&mut log, pass, 2);
            assert_eq!(prefix.contexts.rows(), &[a]);
            pass = log.begin();
            pass.start(0, sample(2, 0x200, withdrawn));
            log.finish_at(pass, None, &Symbols::default());
            pass = log.begin();
        }
        pass.start(0, sample(2, 0x200, b));
        pass.boundary(0, pop(5, 0x102, 0), None);
        let view = finish(&mut log, pass, 6);
        log.sync(Time::md(7), 2);
        let mut pass = log.begin();
        pass.start(0, sample(7, 0x102, a));
        pass.boundary(0, edge(9, 0x104, 0, StackFlow::Ordinary), None);
        let after = finish(&mut log, pass, 10);
        assert_eq!(log.view(&Symbols::default()).gaps, 1);
        assert_eq!(after.calls.nodes.len(), 3);
        (view, after)
    };
    let direct = run(false);
    assert_eq!(direct.0.contexts.rows(), &[a, b]);
    assert_eq!(direct.0.total, cost(2, 5));
    assert_eq!(run(true), direct);
}

#[test]
fn saved_return_mapping_is_independent_of_call_site_and_destination() {
    let caller = window(0, 0, 0);
    let destination = window(0, 0, 1);
    let saved = window(0, 0, 2);
    let run = |resumed| {
        let mut log = Log::with_banking(1, Banking::Reported);
        let mut pass = log.begin();
        pass.start(0, sample(0, 0x100, caller));
        pass.boundary(0, call(3, 1, 0x102), Some(saved));
        pass.start(0, sample(3, 0x200, destination));
        pass.boundary(0, pop(4, 0x102, 0), None);
        pass.start(0, sample(4, 0x102, resumed));
        pass.boundary(0, edge(8, 0x104, 0, StackFlow::Ordinary), None);
        finish(&mut log, pass, 9)
    };
    let matched = run(saved);
    assert_eq!(matched.loss, ProfileLoss::default());
    assert_eq!(matched.calls.nodes[2].self_cost, cost(1, 4));
    assert_eq!(run(caller).loss.stack_discontinuities, 1);
    assert_eq!(run(destination).loss.stack_discontinuities, 1);
}
