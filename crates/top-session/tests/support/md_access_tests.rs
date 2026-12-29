// SPDX-License-Identifier: MPL-2.0
use super::*;
use top_core::CycleStatus;
use top_host_api::{
    AccessKind,
    AccessKind::{Execute, Read, Write},
    AccessPhase, DebugStop,
    RuleAction::{Mark, Stop},
    RuleHitCategory, RuleId, StopDetail,
};

fn session(rom: &[u8], id: u64) -> DebugSession {
    DebugSession::new(fixture::machine(Board::EARLY_NTSC, rom, id))
}

fn sink() -> Sink {
    Sink {
        first: 0,
        frames: Vec::new(),
    }
}

fn watch(
    debug: &mut DebugSession,
    kind: AccessKind,
    mut rule: Rule,
    lane_filter: Option<u8>,
    status_filter: Option<CycleStatus>,
) -> RuleId {
    let RuleSelector::Access {
        kind: access,
        lanes,
        status,
        ..
    } = &mut rule.selector
    else {
        unreachable!();
    };
    *access = kind;
    if let Some(filter) = lane_filter {
        *lanes = filter;
    }
    *status = status_filter.map(|status| status as u32);
    debug.set_rule(rule).unwrap()
}

fn direct_at(debug: &mut DebugSession, rom: &[u8], cut: Time) {
    let mut direct = fixture::machine(Board::EARLY_NTSC, rom, 3);
    let mut slot = direct.slot();
    assert_eq!(
        direct.run_until(&mut Play, cut, &mut slot),
        top_core::RunOutcome::Reached(cut)
    );
    assert_eq!(hash(&mut debug.system), hash(&mut direct));
}

fn finish(debug: &mut DebugSession, rom: &[u8], audio: &mut Sink) {
    let mut uninterrupted = session(rom, 2);
    let mut expected = sink();
    assert_eq!(frame(debug, audio), RunOutcome::FrameDone);
    assert_eq!(
        frame(&mut uninterrupted, &mut expected),
        RunOutcome::FrameDone
    );
    assert_eq!(hash(&mut debug.system), hash(&mut uninterrupted.system));
    assert_eq!(audio.frames, expected.frames);
    assert_eq!(debug.digests(), uninterrupted.digests());
}

fn assert_access(
    hit: &DebugStop,
    rule_id: RuleId,
    expected: (AccessKind, u64, u8, Option<u64>, Option<CycleStatus>),
) {
    assert_eq!(hit.rule_id, rule_id);
    let StopDetail::Access {
        address,
        kind,
        lanes,
        value,
        status,
        phase,
        ..
    } = hit.detail
    else {
        panic!("expected access, got {:?}", hit.detail);
    };
    let (k, addr, mask, data, result) = expected;
    assert_eq!(phase, AccessPhase::Post);
    assert_eq!(
        (kind, address, lanes, status),
        (k, addr, mask, result.map(|s| s as u32))
    );
    if let Some(data) = data {
        assert_eq!(value, Some(data));
    } else {
        assert_eq!(value.is_none(), kind == Execute);
    }
}

#[test]
fn cartridge_reads_report_the_instruction_and_skip_prefetch() {
    let mut rom = fixture::header();
    // MOVE.W $00923A,D0 / MOVE.B $009245,D0 / BRA.S *
    fixture::emit(&mut rom, &[0x3039, 0, 0x923a, 0x1039, 0, 0x9245, 0x60fe]);
    rom.resize(0x9246, 0);
    rom[0x923a..0x923c].copy_from_slice(&0x1234_u16.to_be_bytes());
    rom[0x9245] = 0x56;

    for table in [top_core::TableKind::Exact, top_core::TableKind::Fast] {
        let mut debug = session(&rom, 1);
        debug.staging.debug.set_debug_table(table);
        let data = watch(
            &mut debug,
            Read,
            ram_watch(M68K, 0x923a..=0x9245, None, Stop),
            None,
            None,
        );
        let code = watch(
            &mut debug,
            Read,
            ram_watch(M68K, 0x100..=0x10f, None, Stop),
            None,
            None,
        );
        let mut audio = sink();
        for (pc, address, lanes, value) in [(0x100, 0x923a, 3, 0x1234), (0x106, 0x9245, 1, 0x56)] {
            let stop = next_stop(&mut debug, &mut audio);
            assert_eq!(stop.stops.len(), 1);
            let hit = &stop.stops[0];
            assert_access(
                hit,
                data,
                (Read, address, lanes, Some(value), Some(CycleStatus::Ok)),
            );
            assert_eq!(hit.location.as_ref().unwrap().pc, pc);
        }
        finish(&mut debug, &rom, &mut audio);
        assert_eq!(debug.rule_status(code).unwrap().matches, 0);
    }
}

#[test]
fn native_bus_reads_keep_address_and_status_limits() {
    let mut debug = session(&fixture::header(), 1);
    let read = |addresses, filter| {
        let mut rule = ram_watch(M68K, addresses, None, Stop);
        if let RuleSelector::Access { kind, status, .. } = &mut rule.selector {
            *kind = Read;
            *status = filter;
        }
        rule
    };
    debug.set_rule(read(0..=0xff_ffff, None)).unwrap();
    assert_eq!(
        debug.set_rule(read(0..=0x0100_0000, None)),
        Err(DebugError::InvalidTarget)
    );
    let filtered = read(0x923a..=0x9245, Some(CycleStatus::Ok as u32));
    assert_eq!(debug.set_rule(filtered), Err(DebugError::Unsupported));
    assert_eq!(
        pbc_battery().set_rule(read(0x923a..=0x9245, None)),
        Err(DebugError::Unsupported)
    );
    let z80_read = |addresses, filter| {
        let mut rule = ram_watch(Z80, addresses, None, Stop);
        if let RuleSelector::Access { kind, status, .. } = &mut rule.selector {
            *kind = Read;
            *status = filter;
        }
        rule
    };
    debug.set_rule(z80_read(0..=0xffff, None)).unwrap();
    assert_eq!(
        debug.set_rule(z80_read(0..=0x1_0000, None)),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        debug.set_rule(z80_read(0x8300..=0x8310, Some(CycleStatus::Ok as u32))),
        Err(DebugError::Unsupported)
    );
    assert_eq!(
        pbc_battery().set_rule(z80_read(0x8300..=0x8310, None)),
        Err(DebugError::Unsupported)
    );
}

#[test]
fn ram_reads_match_values_and_lanes_and_replay_once() {
    let mut rom = fixture::header();
    fixture::write(&mut rom, 0xff_0040, 0x1234, true);
    // MOVE.W $FF0040,D0 / MOVE.B $FF0041,D0
    fixture::emit(&mut rom, &[0x3039, 0x00ff, 0x0040, 0x1039, 0x00ff, 0x0041]);
    // LD A,$5A / LD ($1020),A / LD A,($3020) / JR $
    fixture::sound_boot(
        &mut rom,
        &[0x3e, 0x5a, 0x32, 0x20, 0x10, 0x3a, 0x20, 0x30, 0x18, 0xfe],
    );
    fixture::emit(&mut rom, &[0x60fe]);

    for writers in [false, true] {
        let mut debug = session(&rom, 1);
        debug.set_last_writer_tracking(writers).unwrap();
        let main = watch(
            &mut debug,
            Read,
            ram_watch(M68K, 0xff_0041..=0xff_0041, None, Stop),
            Some(1),
            None,
        );
        let mark = watch(
            &mut debug,
            Read,
            ram_watch(M68K, 0xff_0040..=0xff_0041, Some(0x1234), Mark),
            None,
            None,
        );
        let wrong_lane = watch(
            &mut debug,
            Read,
            ram_watch(M68K, 0xff_0041..=0xff_0041, None, Stop),
            Some(2),
            None,
        );
        let wrong_value = watch(
            &mut debug,
            Read,
            ram_watch(Z80, 0x3020..=0x3020, Some(0), Stop),
            None,
            None,
        );
        let sound = watch(
            &mut debug,
            Read,
            ram_watch(Z80, 0x3020..=0x3020, Some(0x5a), Stop),
            None,
            None,
        );

        let mut audio = sink();
        for (id, pc, address, lanes, value) in [
            (main, 0x108, 0xff_0040, 3, 0x1234),
            (main, 0x10e, 0xff_0041, 1, 0x34),
            (sound, 5, 0x3020, 1, 0x5a),
        ] {
            let stop = next_stop(&mut debug, &mut audio);
            assert_eq!(stop.stops.len(), 1);
            let hit = &stop.stops[0];
            assert_access(
                hit,
                id,
                (Read, address, lanes, Some(value), Some(CycleStatus::Ok)),
            );
            assert_eq!(hit.location.as_ref().unwrap().pc, pc);
            assert_eq!(stop.cut, Time::md(hit.at.edge + 1));
            assert!(!hit.pending);
            direct_at(&mut debug, &rom, stop.cut);
        }
        finish(&mut debug, &rom, &mut audio);
        assert_eq!(debug.rule_status(wrong_lane).unwrap().matches, 0);
        assert_eq!(debug.rule_status(wrong_value).unwrap().matches, 0);
        let hits = debug.rule_hits();
        assert_eq!(
            hits.iter().map(|h| h.rule_id).collect::<Vec<_>>(),
            [main, mark, main, sound]
        );
        assert_eq!(hits[1].category, RuleHitCategory::Mark);
    }
}

#[test]
fn tas_watches_stop_on_both_halves_and_retain_one_ram_write() {
    use top_host_api::{LastWriter, WriterOrigin};

    let mut rom = fixture::header();
    // TAS $FF0040.L / BRA.S $
    fixture::emit(&mut rom, &[0x4af9, 0x00ff, 0x0040, 0x60fe]);
    let board = Board {
        tas_work_ram_write: true,
        ..Board::EARLY_NTSC
    };
    let address = 0xff_0040;
    for (watch_read, track_writer) in [(false, false), (false, true), (true, true)] {
        let mut debug = DebugSession::new(fixture::machine(board, &rom, 1));
        debug.set_last_writer_tracking(track_writer).unwrap();
        let write = debug
            .set_rule(ram_watch(M68K, address..=address, Some(0x80), Stop))
            .unwrap();
        let mut audio = sink();
        let mut byte = [0xff];
        let read_at = if watch_read {
            let read = watch(
                &mut debug,
                Read,
                ram_watch(M68K, address..=address, Some(0), Stop),
                Some(2),
                None,
            );
            let stop = next_stop(&mut debug, &mut audio);
            let [hit] = stop.stops.as_slice() else {
                panic!("expected one TAS read");
            };
            assert_access(
                hit,
                read,
                (Read, address, 2, Some(0), Some(CycleStatus::Ok)),
            );
            assert_eq!(stop.cut, Time::md(hit.at.edge + 1));
            debug.peek(M68K_SPACE, address, &mut byte).unwrap();
            assert_eq!(byte, [0]);
            assert_eq!(debug.staging.debug.writer_counts().1, 0);
            Some(hit.at)
        } else {
            None
        };

        let stop = next_stop(&mut debug, &mut audio);
        let [hit] = stop.stops.as_slice() else {
            panic!("expected one TAS write");
        };
        assert_access(
            hit,
            write,
            (Write, address, 2, Some(0x80), Some(CycleStatus::Ok)),
        );
        assert_eq!(stop.cut, Time::md(hit.at.edge + 1));
        assert!(read_at.is_none_or(|at| at.edge < hit.at.edge));
        debug.peek(M68K_SPACE, address, &mut byte).unwrap();
        assert_eq!(byte, [0x80]);
        assert_eq!(frame(&mut debug, &mut audio), RunOutcome::FrameDone);
        assert_eq!(debug.rule_status(write).unwrap().matches, 1);
        if track_writer {
            let (space, offset) = debug.last_writer_storage(M68K_SPACE, address).unwrap();
            let LastWriter::Covered { write, .. } = debug.last_writer(space, offset).unwrap()
            else {
                panic!("expected the retained TAS write");
            };
            assert_eq!(write.origin, WriterOrigin::Instruction { pc: 0x100 });
            assert_eq!((write.source, write.lanes, write.value), (M68K, 2, 0x80));
            assert_eq!(write.at, hit.at);
            assert_eq!(debug.staging.debug.writer_counts().1, 1);
        }
    }
}

#[test]
fn execute_uses_cpu_instruction_starts_and_preserves_resume() {
    let mut rom = fixture::header();
    // BRA.S $106; the two skipped NOPs may be fetched but never start.
    fixture::emit(&mut rom, &[0x6004, 0x4e71, 0x4e71, 0x4e71]);
    // LD A,$5A / INC A / JR $
    fixture::sound_boot(&mut rom, &[0x3e, 0x5a, 0x3c, 0x18, 0xfe]);
    fixture::emit(&mut rom, &[0x60fe]);
    let mut debug = session(&rom, 1);
    let mut invalid = ram_watch(M68K, 0x106..=0x106, None, Stop);
    if let RuleSelector::Access { kind, .. } = &mut invalid.selector {
        *kind = Execute;
    }
    assert_eq!(debug.set_rule(invalid), Err(DebugError::InvalidTarget));
    let main = watch(
        &mut debug,
        Execute,
        ram_watch(M68K, 0x102..=0x107, None, Stop),
        Some(0),
        None,
    );
    let mark = watch(
        &mut debug,
        Execute,
        ram_watch(M68K, 0x106..=0x106, None, Mark),
        Some(0),
        None,
    );
    let sound = watch(
        &mut debug,
        Execute,
        ram_watch(Z80, 0..=1, None, Stop),
        Some(0),
        None,
    );
    let sound_mark = watch(
        &mut debug,
        Execute,
        ram_watch(Z80, 2..=2, None, Mark),
        Some(0),
        None,
    );
    let mut audio = sink();
    for (id, pc) in [(main, 0x106), (sound, 0)] {
        let stop = next_stop(&mut debug, &mut audio);
        assert_eq!(stop.stops.len(), 1);
        let hit = &stop.stops[0];
        assert_access(hit, id, (Execute, u64::from(pc), 0, None, None));
        assert_eq!(hit.location.as_ref().unwrap().pc, pc);
        assert_eq!(stop.cut.edge, hit.at.edge + u64::from(!hit.pending));
        if id == sound {
            assert!(hit.pending);
        }
        direct_at(&mut debug, &rom, stop.cut);
    }
    finish(&mut debug, &rom, &mut audio);
    let hits = debug.rule_hits();
    assert_eq!(
        hits.iter().map(|h| h.rule_id).collect::<Vec<_>>(),
        [main, mark, sound, sound_mark]
    );
    assert_eq!(hits[1].category, RuleHitCategory::Mark);
    assert_eq!(hits[3].category, RuleHitCategory::Mark);
}

#[test]
#[allow(clippy::too_many_lines)] // Keep the program and expected bus trace together.
fn port_watches_report_issued_mirrors_and_real_bus_status() {
    let mut rom = fixture::header();
    // Set VDP auto increment via a mirror, then read status via the same mirror.
    fixture::write(&mut rom, 0xc8_0004, 0x8f02, true);
    fixture::emit(&mut rom, &[0x3039, 0x00c8, 0x0004]);
    // MOVE.B $A10001,D0 / MOVE.W $A11200,D0
    fixture::emit(&mut rom, &[0x1039, 0x00a1, 0x0001, 0x3039, 0x00a1, 0x1200]);
    fixture::sound_boot(
        &mut rom,
        &[
            0x3e, 0x22, // LD A,$22
            0x32, 0x00, 0x40, // LD ($4000),A
            0x3a, 0x00, 0x40, // LD A,($4000)
            0x3e, 0x9f, // LD A,$9F
            0x32, 0x11, 0x7f, // LD ($7F11),A
            0x3a, 0x11, 0x7f, // LD A,($7F11)
            0x32, 0x00, 0x60, // LD ($6000),A
            0x3a, 0x00, 0x60, // LD A,($6000)
            0x18, 0xfe, // JR $
        ],
    );
    fixture::emit(&mut rom, &[0x60fe]);
    let mut debug = session(&rom, 1);
    debug.attach_observation(1).unwrap();
    let ok = CycleStatus::Ok;
    let open = CycleStatus::OpenBus;
    let miss = watch(
        &mut debug,
        Write,
        ram_watch(M68K, 0xc0_0004..=0xc0_0004, None, Stop),
        None,
        None,
    );
    let wrong_status = watch(
        &mut debug,
        Read,
        ram_watch(Z80, 0x7f11..=0x7f11, None, Stop),
        None,
        Some(ok),
    );
    let expectations = [
        (M68K, Write, 0xc8_0004, 3, Some(0x8f02), ok),
        (M68K, Read, 0xc8_0004, 3, None, ok),
        (M68K, Read, 0xa1_0001, 1, Some(0xa0), ok),
        (M68K, Read, 0xa1_1200, 3, None, open),
        (M68K, Write, 0xa1_1100, 3, Some(0x0100), ok),
        (M68K, Write, 0xa1_1200, 3, Some(0x0100), ok),
        (Z80, Write, 0x4000, 1, Some(0x22), ok),
        (Z80, Read, 0x4000, 1, None, ok),
        (Z80, Write, 0x7f11, 1, Some(0x9f), ok),
        (Z80, Read, 0x7f11, 1, Some(0xff), open),
        (Z80, Write, 0x6000, 1, Some(0xff), ok),
        (Z80, Read, 0x6000, 1, Some(0xff), open),
    ];
    let ids = expectations.map(|(cpu, kind, addr, _, value, status)| {
        watch(
            &mut debug,
            kind,
            ram_watch(cpu, addr..=addr, value, Stop),
            None,
            Some(status),
        )
    });
    let mark = watch(
        &mut debug,
        Read,
        ram_watch(Z80, 0x6000..=0x6000, None, Mark),
        None,
        Some(open),
    );
    let mut audio = sink();
    for (id, (_, kind, addr, lanes, value, status)) in ids.into_iter().zip(expectations) {
        let stop = next_stop(&mut debug, &mut audio);
        assert_eq!(stop.stops.len(), 1);
        let hit = &stop.stops[0];
        assert_access(hit, id, (kind, addr, lanes, value, Some(status)));
        assert_eq!(stop.cut, Time::md(hit.at.edge + 1));
        assert!(!hit.pending);
        direct_at(&mut debug, &rom, stop.cut);
    }
    finish(&mut debug, &rom, &mut audio);
    assert_eq!(debug.rule_status(miss).unwrap().matches, 0);
    assert_eq!(debug.rule_status(wrong_status).unwrap().matches, 0);
    let hits = debug.rule_hits();
    assert_eq!(
        hits.iter().map(|h| h.rule_id).collect::<Vec<_>>(),
        ids.into_iter().chain([mark]).collect::<Vec<_>>()
    );
    assert_eq!(hits.last().unwrap().category, RuleHitCategory::Mark);
}

#[test]
fn shared_access_observer_keeps_console_and_conditional_ties() {
    use top_host_api::{
        RuleOptions, RuleTrigger,
        observe::{CLAIM_VDP_CONTROL, KIND_VDP_CONTROL},
    };

    let rom = kdebug_fixture();
    let mut debug = session(&rom, 1);
    debug.set_kdebug_console(true).unwrap();
    debug.set_last_writer_tracking(true).unwrap();
    debug.attach_observation(1).unwrap();
    let conditional = debug
        .set_rule(Rule {
            source: M68K,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Event {
                    kind: KIND_VDP_CONTROL,
                    claim: Some(CLAIM_VDP_CONTROL),
                },
                options: RuleOptions {
                    condition: Some("value == $9d00".into()),
                    ..RuleOptions::default()
                },
            },
        })
        .unwrap();
    let write = debug
        .set_rule(ram_watch(M68K, 0xc0_0004..=0xc0_0004, Some(0x9d00), Stop))
        .unwrap();

    let mut audio = sink();
    let stop = next_stop(&mut debug, &mut audio);
    assert_eq!(stop.stops.len(), 3);
    assert!(
        stop.stops
            .iter()
            .any(|hit| hit.detail == StopDetail::KDebugHalt)
    );
    assert!(stop.stops.iter().any(|hit| hit.rule_id == conditional));
    let hit = stop.stops.iter().find(|hit| hit.rule_id == write).unwrap();
    assert_access(
        hit,
        write,
        (Write, 0xc0_0004, 3, Some(0x9d00), Some(CycleStatus::Ok)),
    );
    assert!(stop.stops.iter().all(|other| other.at == hit.at));
    assert_eq!(stop.cut, Time::md(hit.at.edge + 1));
    direct_at(&mut debug, &rom, stop.cut);
    finish(&mut debug, &rom, &mut audio);
    let console = debug.kdebug_console().unwrap();
    assert_eq!(console.lines.len(), 4);
    assert_eq!(console.lines[3].text.as_ref(), "after");
}
