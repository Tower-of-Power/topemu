// SPDX-License-Identifier: MPL-2.0
// Supply the original suite's imports across the F4a crate boundary.
mod top_core {
    pub use ::top_core::*;
    pub use top_probe::{MdDebugReason, Mux as MdDebug};
}
use top_probe::MdRules;

include!("../stoppable.rs");

// F4a's rule removal (frontend plan 1.2). These live beside the suite so that
// `stoppable.rs` stays byte-identical to its top-core original.

#[test]
fn replacing_or_removing_a_rule_drops_its_resume_key() {
    let mut rom = header();
    emit(&mut rom, &[0x0800, 8, 0x7001, 0x60f8]);
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    let mut work = Workspace::new(&md);
    let mut exec = Inspect::trace(MdDebug::default(), TableKind::Fast);
    exec.stopping = true;
    assert!(exec.break_on_pc(101, MasterSlot::M68000, 0x104));
    let (cut, stops) = stopped(work.run(&mut md, &mut exec, 12_000));
    assert_eq!(cut, 1050);
    exec.resume.replace(&stops);

    // A replaced rule is new at the pending occurrence, as a new ID would be.
    assert!(exec.break_on_pc(101, MasterSlot::M68000, 0x104));
    let (cut, stops) = stopped(work.run(&mut md, &mut exec, 12_000));
    assert_eq!(cut, 1050);
    assert_eq!(stops.iter().map(|s| s.rule_id).collect::<Vec<_>>(), [101]);
    exec.resume.replace(&stops);

    // So is a rule removed and added again under the same ID.
    exec.clear_rule(101);
    assert!(exec.break_on_pc(101, MasterSlot::M68000, 0x104));
    let (cut, stops) = stopped(work.run(&mut md, &mut exec, 12_000));
    assert_eq!(cut, 1050);
    assert_eq!(stops.iter().map(|s| s.rule_id).collect::<Vec<_>>(), [101]);
    exec.resume.replace(&stops);

    // A removed breakpoint stops nowhere, and a step takes over its ID.
    exec.clear_rule(101);
    assert_eq!(
        work.run(&mut md, &mut exec, 12_000),
        RunOutcome::Reached(Time::md(12_000))
    );
    assert!(exec.break_on_pc(9, MasterSlot::M68000, 0x104));
    assert!(exec.step_instruction(9, MasterSlot::M68000));
    let (_, stops) = stopped(work.run(&mut md, &mut exec, 24_000));
    assert_eq!(
        stops
            .iter()
            .map(|s| (s.rule_id, s.reason))
            .collect::<Vec<_>>(),
        [(9, MdDebugReason::InstructionStep)]
    );
}

#[test]
fn invalidating_a_rule_drops_only_its_deferred_match() {
    let rom = dual_loop();
    let decision = ProbeEvent::Accept {
        master: 1,
        kind: InputKind::Reset,
        at: 4905,
    };
    for (rules, kept) in [(&[106, 107][..], Some(107)), (&[106][..], None)] {
        let mut md = machine(Board::EARLY_NTSC, &rom, 1);
        let mut play = machine(Board::EARLY_NTSC, &rom, 2);
        let mut work = Workspace::new(&md);
        let mut baseline = Workspace::new(&play);
        for system in [&mut md, &mut play] {
            system.submit_reset(Time::md(4816), true).unwrap();
        }
        let mut exec = Inspect::trace(Recorder::default(), TableKind::Fast);
        exec.stopping = true;
        exec.obs
            .rules
            .extend(rules.iter().map(|&id| (decision, id)));
        // The decision has matched; its cut, the free edge at 4996, is deferred.
        assert_eq!(
            work.run(&mut md, &mut exec, 4906),
            RunOutcome::Reached(Time::md(4906))
        );
        exec.obs.rules.retain(|&(_, id)| id != 106);
        exec.invalidate_rule(106);
        let end = if let Some(kept) = kept {
            let (cut, stops) = stopped(work.run(&mut md, &mut exec, 6000));
            assert_eq!(cut, 4996);
            assert_eq!(
                stops
                    .iter()
                    .map(|s| (s.rule_id, s.site))
                    .collect::<Vec<_>>(),
                [(kept, StopSite::Probe(decision))]
            );
            cut
        } else {
            assert_eq!(
                work.run(&mut md, &mut exec, 6000),
                RunOutcome::Reached(Time::md(6000))
            );
            6000
        };
        baseline.play(&mut play, end);
        assert_eq!(hash(&mut md), hash(&mut play));
    }
}

mod history;

#[test]
fn write_at_the_horizon_survives_the_disposable_pass_once() {
    use top_probe::writes::{WriteObserver, WriteRule};

    let mut rom = header();
    write(&mut rom, 0xff_0000, 0x5a, false);
    emit(&mut rom, &[0x60fe]); // BRA.S $
    let mut reference = machine(Board::EARLY_NTSC, &rom, 1);
    let mut baseline = Workspace::new(&reference);
    let mut trace = Inspect::trace(Recorder::default(), TableKind::Fast);
    trace.stopping = true;
    let end = 12_000;
    assert_eq!(
        baseline.run(&mut reference, &mut trace, end),
        RunOutcome::Reached(Time::md(end))
    );
    let effect = trace
        .obs
        .events
        .iter()
        .find_map(|(_, event)| match *event {
            Event::Cycle {
                kind: top_bus::CycleKind::Write,
                addr: 0xff_0000,
                effect,
                ..
            } => Some(effect),
            _ => None,
        })
        .unwrap();

    let mut md = machine(Board::EARLY_NTSC, &rom, 2);
    let mut work = Workspace::new(&md);
    let mut exec = Inspect::trace(MdDebug::default(), TableKind::Fast);
    exec.stopping = true;
    let rules = [1, 2, 3].map(|lanes| WriteRule {
        id: u64::from(lanes),
        master: MasterSlot::M68000,
        addresses: 0xff_0000..=0xff_0000,
        lanes,
        value: Some(0x5a),
    });
    exec.with_observer(
        |base| WriteObserver {
            base,
            rules: &rules,
        },
        |exec| {
            // The equality scan may see the write, but its effect is still due.
            assert_eq!(
                work.run(&mut md, exec, effect),
                RunOutcome::Reached(Time::md(effect))
            );
            assert_eq!(md.work_ram()[0], 0);
            let (cut, hits) = stopped(work.run(&mut md, exec, effect + 1));
            assert_eq!(cut, effect + 1);
            assert_eq!(md.work_ram()[0], 0x5a);
            assert_eq!(hits.iter().map(|h| h.rule_id).collect::<Vec<_>>(), [2, 3]);
            assert!(hits.iter().all(|h| !h.pending && h.at == Time::md(effect)));
            exec.resume.replace(&hits);
            assert_eq!(
                work.run(&mut md, exec, end),
                RunOutcome::Reached(Time::md(end))
            );
        },
    );
    assert_eq!(hash(&mut md), hash(&mut reference));
}
