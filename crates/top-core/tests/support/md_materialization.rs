// SPDX-License-Identifier: MPL-2.0
extern crate std;
use super::*;
use crate::md::MdPass;

#[test]
fn quiet_receivers_preserve_every_canonical_latch_across_chatter_and_cuts() {
    // The optimization uses no new clock arithmetic: the materializer calls
    // the original Timebase-based advance. Exercise its full boundary range.
    for phase in [0, 1, 13] {
        let mut receiver = RESETS[0];
        receiver.clock.phase = phase;
        let mut eager = Receiving::<1>::new(0, Time::md(0), receiver.filter);
        let mut lazy = eager;
        for at in 0..300 {
            for (drive, level) in [(19, 1), (21, 0), (42, 1), (43, 0), (61, 1), (126, 0)] {
                if at == drive {
                    eager.drive(&TIMEBASE, &receiver, level, Time::md(drive));
                    lazy.drive(&TIMEBASE, &receiver, level, Time::md(drive));
                }
            }
            eager.advance(&TIMEBASE, &receiver, Time::md(at));
            if !quiet_reset(&lazy, &receiver) {
                lazy.advance(&TIMEBASE, &receiver, Time::md(at));
            }
            let mut canonical = lazy;
            canonical.advance(&TIMEBASE, &receiver, Time::md(at));
            assert_eq!(eager, canonical, "phase {phase}, cut {}", at + 1);
            assert!(canonical.captures_valid(1));
        }
        for cut in [301, 302, 307, 999, 1003, u64::MAX - 21, u64::MAX] {
            eager.advance(&TIMEBASE, &receiver, Time::md(cut - 1));
            lazy.advance(&TIMEBASE, &receiver, Time::md(cut - 1));
            assert_eq!(eager, lazy, "phase {phase}, quiet cut {cut}");
        }
    }
}

#[test]
fn a_quiet_visible_level_does_not_hide_the_coincident_previous_source() {
    let receiver = RESETS[0];
    let mut line = Receiving::<1>::new(0, Time::md(0), receiver.filter);
    // A retained/legacy record can still carry an unconsumed previous
    // source at equality. A visible-level-only guard must not admit it.
    line.prev = 1;
    line.changed_at = Time::md(21);
    assert_eq!(line.level, line.seen);
    assert!(!quiet_reset(&line, &receiver));
    line.advance(&TIMEBASE, &receiver, Time::md(21));
    assert_eq!(line.seen, 1);
    assert_eq!(line.edge_id, 1);
}

#[test]
fn same_edge_deferred_producers_settle_at_source_rank_before_the_consumer() {
    // Main and sound receiver grids coincide at 315. Both have a retained
    // quiet prefix, then a newly driven source due on that same edge.
    let initial = core::array::from_fn(|i| Receiving::<1>::new(0, Time::md(0), RESETS[i].filter));
    let mut sources = initial;
    for (line, receiver) in sources.iter_mut().zip(RESETS) {
        assert!(quiet_reset(line, &receiver));
        line.drive(&TIMEBASE, &receiver, 1, Time::md(314));
        assert_eq!(line.next_transition(&TIMEBASE, &receiver), Some(315));
    }
    let replay = || {
        let mut lines = sources;
        let mut effects = std::vec::Vec::new();
        let mut sampled = None;
        let updated = settle_reset_sources(&mut lines, &RESETS, 3, 315, |i, old, lines| {
            if old != lines[i].seen {
                effects.push(i);
            }
            // Same callback position as the sound-reset consumer in change().
            if i == usize::from(SOUND) {
                sampled = Some([lines[0].seen, lines[1].seen]);
            }
        });
        (updated, effects, sampled, lines)
    };
    let reference = replay();
    assert_eq!(reference.0, 3);
    assert_eq!(reference.1, [0, 1]);
    assert_eq!(reference.2, Some([1, 1]));
    // This calls the production ordering path. A source-level mutant that
    // reverses the helper's iteration must fail the ordering and sampled-state expectations above.
}

#[test]
fn flushing_through_the_cut_is_rejected_even_on_an_unchanged_pin() {
    let receiver = RESETS[0];
    let mut eager = Receiving::<1>::new(0, Time::md(0), receiver.filter);
    eager.advance(&TIMEBASE, &receiver, Time::md(20));
    let mut mutant = eager;
    mutant.advance(&TIMEBASE, &receiver, Time::md(21));
    assert_eq!(eager.seen, mutant.seen);
    assert_ne!(eager, mutant, "the canonical tap cursor is part of the cut");
}

#[derive(Default)]
struct Quiet;
impl MdExt for Quiet {}
impl Devices<2> for Quiet {
    const RECEIVERS: [Receiver; 2] = RESETS;
    const DEFER_TAIL: bool = true;
    fn now(&self, _: usize) -> u64 {
        unreachable!()
    }
    fn skip(&mut self, _: usize, _: u64) {
        unreachable!()
    }
    fn run<B: Bus>(&mut self, _: usize, _: &mut B, _: top_bus::AsyncIn, _: Limit) -> Stop {
        unreachable!()
    }
}

#[test]
fn internal_windows_retain_quiet_clocks_until_the_public_materializer() {
    let mut lazy = retained_tests::island();
    let mut eager = retained_tests::island();
    lazy.board.state.mode = [Mode::Dormant; 2];
    eager.board.state.mode = [Mode::Dormant; 2];
    let mut play = crate::Play;
    let mut exact = crate::Inspect::trace(crate::Silent, crate::TableKind::Exact);
    let mut from = 0;
    for cut in [1, 17, 45, 46, 99, 1003] {
        {
            let mut exec = Execution::new(&mut play, cut, &super::super::FAST);
            Runtime::new(&mut lazy, &mut Quiet, &mut exec, from).run_window::<false>();
        }
        {
            let mut exec = Execution::new(&mut exact, cut, &super::super::EXACT);
            Runtime::new(&mut eager, &mut Quiet, &mut exec, from).run_window::<false>();
        }
        from = cut;
    }
    if !cfg!(feature = "md-eager-tail") {
        assert_eq!(lazy.scheduling.deferred_resets, 3);
        assert_ne!(lazy.sound.now(), eager.sound.now());
    }
    lazy.materialize(&mut Quiet, ());
    assert_eq!(lazy.scheduling.deferred_until, 0);
    assert_eq!(lazy.scheduling.deferred_cpus, 0);
    assert_eq!(lazy.scheduling.deferred_resets, 0);
    assert_eq!(lazy.board.state.reset, eager.board.state.reset);
    assert_eq!(lazy.main.now(), eager.main.now());
    assert_eq!(lazy.sound.now(), eager.sound.now());
    assert_eq!(lazy.sound.state().regs.r, eager.sound.state().regs.r);
}
