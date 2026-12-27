// SPDX-License-Identifier: MPL-2.0
//! P-8. Synthetic handlers and interrupt edges observed through the family probe.

use super::*;
use top_host_api::{
    FamilyCommand, PippinCommand, PippinDataFault, PippinTrace, PippinTraceKind as Kind,
};

const SC: u32 = 0x4400_0002;
const CLOCK: u64 = PippinTimebase::CORE_CLOCK;

fn history(session: &PippinSession) -> PippinTrace {
    session.pippin_ext().unwrap().pippin_trace()
}

fn handler(rom: &mut [u8], vector: usize, words: &[u32]) {
    for (bytes, word) in rom[0x30_0000 + vector..].chunks_exact_mut(4).zip(words) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
}

fn from_image(rom: Box<[u8]>) -> PippinSession {
    start(Launch::new(Model::Atmark, rom, CivilTime::MIN))
}

#[test]
fn pippin_trace_keeps_each_entry_image_and_only_reports_fresh_data_faults() {
    // li r3,5 / eciwx r4,0,r3 with EAR disabled, then an unaligned lwarx.
    let mut rom = program(vec![0x3860_0005, 0x7c80_1a6c]);
    handler(&mut rom, 0x300, &[0x7ca0_1828]);
    handler(&mut rom, 0x600, &[SC]);
    // Enable single-step and let the next nop complete.
    handler(&mut rom, 0xc00, &[0x3860_0440, 0x7c60_0124, 0x6000_0000]);
    let mut session = from_image(rom);
    session.set_rule(at(0xfff0_0d00)).unwrap();
    let cut = stop(&mut session).cut;
    let trace = history(&session);
    assert_eq!(trace.cut, cut);
    assert_eq!(trace.dropped, 0);
    assert_eq!(trace.entries.len(), 4);
    let expected = [
        (0x300, RESET + 4, msr::IP, Some(0x0010_0000)),
        (0x600, 0xfff0_0300, msr::IP, Some(0xa0)),
        (0xc00, 0xfff0_0604, msr::IP, None),
        (0xd00, 0xfff0_0c0c, msr::IP | msr::SE, None),
    ];
    for (event, (vector, srr0, srr1, status)) in trace.entries.iter().zip(expected) {
        assert_eq!(
            event.kind,
            Kind::Exception {
                vector,
                handler: 0xfff0_0000 | vector,
                srr0,
                srr1,
                data: status.map(|dsisr| PippinDataFault { dar: 5, dsisr }),
            }
        );
    }
    assert_eq!(trace.entries[0].at, Time::pippin(CLOCK));
    // The second part of lwarx takes the alignment exception.
    assert_eq!(trace.entries[1].at, Time::pippin(5 * CLOCK));
    assert_eq!(trace.entries[2].at, Time::pippin(8 * CLOCK));
    assert!(trace.entries[3].at.edge < cut.edge);
}

#[test]
fn pippin_trace_wraps_across_cuts_and_clear_preserves_the_machine() {
    // Loop through the system call vector for most of a small field.
    let mut rom = raster(vec![]);
    handler(&mut rom, 0x100 + 12 * 5 * 4, &[SC]);
    handler(&mut rom, 0xc00, &[SC]);
    let mut session = from_image(rom);
    let id = session.set_rule(at(0xfff0_0c00)).unwrap();
    stop(&mut session);
    let first = history(&session);
    assert_eq!(first.entries.len(), 1);
    let start = first.entries[0].at.edge;
    session.clear_rule(id).unwrap();
    run(&mut session, RETAIN);
    let trace = history(&session);
    assert_eq!(trace.entries.len(), trace.capacity);
    assert!(trace.dropped > 0);
    for (i, event) in trace.entries.iter().enumerate() {
        let n = trace.dropped + i as u64;
        assert_eq!(event.at, Time::pippin(start + n * 3 * CLOCK));
        assert!(matches!(
            event.kind,
            Kind::Exception {
                vector: 0xc00,
                srr0: 0xfff0_0c04,
                ..
            }
        ));
    }
    let last = trace.entries.last().unwrap().at.edge;
    assert!(last < trace.cut.edge && last + 3 * CLOCK >= trace.cut.edge);
    let hash = session.state_hash().unwrap();
    let saved = session.save_bytes(StateContext::File).unwrap();
    let command = FamilyCommand::Pippin(PippinCommand::ClearTrace);
    assert!(!command.requires_pause());
    command.apply(session.probe().unwrap()).unwrap();
    let empty = history(&session);
    assert_eq!((empty.cut, empty.dropped), (trace.cut, 0));
    assert!(empty.entries.is_empty());
    assert_eq!(session.state_hash().unwrap(), hash);
    assert_eq!(session.save_bytes(StateContext::File).unwrap(), saved);
    session.step(STEP).unwrap();
    stop(&mut session);
    assert_eq!(history(&session).entries.len(), 1);
}

#[test]
fn pippin_trace_resets_on_both_resets_and_only_on_successful_restore() {
    let mut session = boot(vec![SC]);
    let initial = session.save_bytes(StateContext::File).unwrap();
    for kind in [ResetKind::Soft, ResetKind::PowerOn] {
        session.step(STEP).unwrap();
        stop(&mut session);
        let trace = history(&session);
        assert_eq!(trace.entries.len(), 1);
        assert!(
            session
                .load_bytes(StateContext::File, &initial[..16])
                .is_err()
        );
        assert_eq!(history(&session), trace);
        session.reset(kind).unwrap();
        assert!(history(&session).entries.is_empty());
    }
    session.step(STEP).unwrap();
    stop(&mut session);
    let saved = session.save_bytes(StateContext::File).unwrap();
    let hash = session.state_hash().unwrap();
    assert_eq!(history(&session).entries.len(), 1);
    session.load_bytes(StateContext::File, &saved).unwrap();
    assert!(history(&session).entries.is_empty());
    assert_eq!(session.state_hash().unwrap(), hash);
}

#[test]
fn pippin_trace_retains_the_recovered_prefix_once_across_a_refusal() {
    let mut rom = program(vec![SC]);
    handler(&mut rom, 0xc00, &[0x3860_0005, 0x7ca0_1828]);
    // Unmodelled PCI I/O in the alignment handler.
    handler(&mut rom, 0x600, &[0x3c20_f200, 0x8061_0004]);
    let mut session = from_image(rom);
    session.step(STEP).unwrap();
    stop(&mut session);
    let first = history(&session);
    assert_eq!(first.entries.len(), 1);
    for _ in 0..2 {
        let reason = stop(&mut session);
        assert!(!reason.device_errors.is_empty());
        let trace = history(&session);
        assert_eq!(trace.cut, reason.cut);
        assert_eq!(trace.entries.len(), 2);
        assert_eq!(trace.entries[0], first.entries[0]);
        assert!(matches!(
            trace.entries[1].kind,
            Kind::Exception { vector: 0x600, .. }
        ));
        assert!(trace.entries[1].at.edge < trace.cut.edge);
    }
}

fn pulse() -> PippinSession {
    let mut words = Vec::new();
    // Enable vertical blank, assert it twice while masked, then lower it.
    // The raster raises it again at the start of line five.
    for offset in [0x7c, 0x90, 0x90, 0x80] {
        store(&mut words, 0xf080_0000 + offset, 1 << 21);
    }
    from_image(raster(words))
}

#[test]
fn pippin_trace_inspection_preserves_masked_pulses_state_pixels_and_pcm() {
    let mut plain = pulse();
    let mut inspected = pulse();
    let expected = run(&mut plain, RETAIN);
    let id = inspected.set_rule(at(RESET + 4 * 5 * 4)).unwrap();
    let cut = stop(&mut inspected).cut;
    let hash = inspected.state_hash().unwrap();
    let saved = inspected.save_bytes(StateContext::File).unwrap();
    let trace = history(&inspected);
    assert_eq!(trace.cut, cut);
    assert_eq!(trace.entries.len(), 2);
    for (event, active) in trace.entries.iter().zip([true, false]) {
        assert_eq!(event.kind, Kind::Level { source: 28, active });
    }
    assert_eq!(history(&inspected), trace);
    let irq = inspected.pippin_ext().unwrap().pippin_devices().interrupts;
    assert_eq!((irq.latched, irq.levels, irq.events), (1 << 28, 0, 0));
    assert_eq!(inspected.state_hash().unwrap(), hash);
    assert_eq!(inspected.save_bytes(StateContext::File).unwrap(), saved);
    inspected.clear_rule(id).unwrap();
    let actual = run(&mut inspected, RETAIN);
    let trace = history(&inspected);
    assert_eq!(trace, history(&plain));
    assert_eq!(trace.entries.len(), 3);
    let blank = trace.entries[2];
    let ticks = 1_000 * PippinTimebase::TICKS_PER_SECOND / 31_334_400;
    // The control store is the last part of the twelfth five-word sequence.
    assert_eq!(blank.at, Time::pippin(cut.edge + 71 * CLOCK + ticks));
    assert_eq!(blank.kind, trace.entries[0].kind);
    assert_eq!(
        (actual.first, actual.count),
        (expected.first, expected.count)
    );
    assert!(!inspected.pcm.frames.is_empty());
    assert_eq!(inspected.pcm.frames, plain.pcm.frames);
    assert!(inspected.digests().is_some());
    assert_eq!(inspected.digests(), plain.digests());
    assert_eq!(
        inspected.retained_picture().unwrap().pixels,
        plain.retained_picture().unwrap().pixels
    );
    assert_eq!(inspected.state_hash().unwrap(), plain.state_hash().unwrap());
}

#[test]
fn pippin_trace_discards_speculative_and_replay_events() {
    for phase in [ExecutionPhase::Speculative, ExecutionPhase::Replay] {
        let mut session = pulse();
        run(&mut session, RunControl { phase, ..RETAIN });
        assert!(history(&session).entries.is_empty());
        run(&mut session, RETAIN);
        // The masked source is still high. No earlier edge should leak out.
        assert!(history(&session).entries.is_empty());
    }
}
