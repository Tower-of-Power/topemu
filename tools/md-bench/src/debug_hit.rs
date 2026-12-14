// SPDX-License-Identifier: MPL-2.0
//! ADR-0013 hit protocol. Pair each command with Play at its returned cut.
use super::{Board, Inspect, NullSink, Play, RunOutcome, TableKind, Time, emit, header, machine};
use std::time::Instant;
use top_core::{Apply, Event, Flow, Observer, ProbeEvent, Rewind, RuleMatch};

struct Threshold(u64);
impl Observer for Threshold {
    type Reason = Vec<RuleMatch<()>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;
    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}
    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        if matches!(event,ProbeEvent::Insn{master:0,at,..} if *at >= self.0) {
            Flow::Stop(vec![RuleMatch {
                rule_id: 1,
                reason: (),
            }])
        } else {
            Flow::Continue
        }
    }
}
impl Rewind for Threshold {
    type Mark = ();
    fn mark(&mut self) {}
    fn rewind(&mut self, (): &()) {}
}
pub(super) fn measure() {
    let mut rom = header();
    emit(&mut rom, &[0x7001, 0x60fc]);
    for cold in [false, true] {
        let mut md = machine(Board::EARLY_NTSC, &rom, 1);
        let mut play = machine(Board::EARLY_NTSC, &rom, 2);
        let mut slots = (md.slot(), md.slot());
        let mut baseline = play.slot();
        let mut exec = Inspect::trace(Threshold(0), TableKind::Fast);
        exec.stopping = true;
        let mut times = Vec::new();
        let mut paired = Vec::new();
        let mut successor_hits = 0;
        for n in 0..1100 {
            let from = md.cut().edge;
            exec.obs.0 = from + 42_500;
            let start = Instant::now();
            if cold {
                slots = (md.slot(), md.slot());
            }
            let RunOutcome::Stopped { cut, stops } = md.run_stoppable(
                &mut exec,
                Time::md(from + 85_000),
                &mut slots.0,
                &mut slots.1,
                &mut NullSink,
                &mut NullSink,
            ) else {
                panic!("missing loop stop");
            };
            let elapsed = start.elapsed();
            exec.resume.replace(&stops);
            let start = Instant::now();
            assert_eq!(
                play.run_with_sinks(&mut Play, cut, &mut baseline, &mut NullSink, &mut NullSink),
                RunOutcome::Reached(cut)
            );
            if n >= 100 {
                successor_hits += usize::from(stops.iter().any(|hit| hit.activity.is_some()));
                times.push(elapsed);
                paired.push(start.elapsed());
            }
        }
        let (mut scratch, mut cache) = md.hash_tools();
        let hash = md.state_hash(&mut scratch, &mut cache).unwrap();
        let (mut scratch, mut cache) = play.hash_tools();
        assert_eq!(hash, play.state_hash(&mut scratch, &mut cache).unwrap());
        println!("cold={cold} activity reports={successor_hits}/1000");
        for (mode, mut t) in [("hit", times), ("matched Play", paired)] {
            t.sort_unstable();
            println!(
                "cold={cold} {mode} n={} p50={:?} p99={:?} max={:?}",
                t.len(),
                t[499],
                t[989],
                t[999]
            );
        }
    }
}
