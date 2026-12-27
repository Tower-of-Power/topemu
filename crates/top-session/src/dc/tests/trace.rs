// SPDX-License-Identifier: MPL-2.0
//! Synthetic programs exercise both instruction streams at the same cuts.

use top_host_api::{
    AddressSpace, DC_ARM, DC_ARM_BUS, DC_MAIN_RAM, DC_MAX_LOG_ENTRIES, DC_SH4, DC_SH4_BUS,
    DC_TEXTURE_RAM, DC_WAVE_RAM, DcCommand, DcLog, DebugError, FamilyCommand, SourceId, TraceEntry,
    WorkspaceCommand,
};

use super::*;

const START: u32 = 0xA000_0000;
const WAVE: u32 = 0xA080_0000;
const RESET: u32 = 0xA070_2C00;
const SAMPLE: u64 = DcTimebase::SOUND_SAMPLE;
const CORE: u64 = DcTimebase::CORE_CLOCK;

// Overwrite the already prefetched third instruction, then spin.
const ARM: [u32; 4] = [
    0xE3A0_0000, // mov r0,#0
    0xE580_0008, // str r0,[r0,#8]
    0xE3A0_1042, // mov r1,#0x42
    0xEAFF_FFFE, // b .
];

fn dual() -> DcSession {
    let mut stores: Vec<_> = OFFSETS
        .map(|offset| REGS + offset)
        .into_iter()
        .zip(VGA)
        .collect();
    stores.extend((WAVE..).step_by(4).zip(ARM));
    stores.push((RESET, 0));
    let rom = program_with_access(&stores, &[], |code, address, _| {
        code.push(0x2102);
        if address == RESET {
            code.extend([0xA000, 0x0009]); // bra to sleep, nop in the delay slot
        }
    });
    let profile = ConsoleProfile {
        cable: Cable::Vga,
        ..ConsoleProfile::default()
    };
    DcSession::boot(setup(profile, rom), NonZeroU64::MIN, &Serial).unwrap()
}

fn send(session: &mut DcSession, command: DcCommand) -> Result<(), DebugError> {
    let command = WorkspaceCommand::Family(FamilyCommand::Dc(command));
    assert!(!command.requires_pause());
    command.apply(session.probe().unwrap())
}

fn start(session: &mut DcSession, source: SourceId, capacity: usize) -> Result<(), DebugError> {
    send(
        session,
        DcCommand::TraceLog {
            source,
            capacity: Some(capacity),
        },
    )
}

fn log(session: &DcSession, source: SourceId) -> DcLog<TraceEntry> {
    session
        .dc_ext()
        .unwrap()
        .dc_trace_log(source)
        .unwrap()
        .unwrap()
}

fn peek(session: &DcSession, space: AddressSpace, at: u64) -> u32 {
    let mut bytes = [0; 4];
    session.peek(space, at, &mut bytes).unwrap();
    u32::from_le_bytes(bytes)
}

/// Stop inside the first SH-4 step or between two samples.
fn advance(session: &mut DcSession, edge: u64) {
    let sinks = RunSinks {
        frame: &mut (),
        aux: None::<&mut ()>,
        traffic: Some(&mut session.traffic),
    };
    let target = Time::dc(Machine::normalize(edge));
    let outcome = session
        .system
        .run_dc_with_sinks(&mut Play, target, &mut session.recovery, sinks);
    assert_eq!(outcome, top_core::RunOutcome::Reached(target));
}

#[test]
fn trace_distinguishes_sh4_parts_and_slots_and_keeps_prefetched_arm_words() {
    let mut session = dual();
    start(&mut session, DC_SH4, 64).unwrap();
    start(&mut session, DC_ARM, 512).unwrap();
    let first = session.location(DC_SH4).unwrap();
    assert_eq!(first.pc, START);
    let listing = session.listing(DC_SH4, START + 1, 2).unwrap();
    assert_eq!(listing[0].bytes, first.bytes);
    assert_eq!(listing[1].pc, START + 2);
    advance(&mut session, CORE);
    assert!(session.system.machine().processor().cpu.mid_step());
    assert_eq!(session.location(DC_SH4).unwrap(), first);
    assert_eq!(log(&session, DC_SH4).entries.len(), 1);
    assert!(log(&session, DC_ARM).entries.is_empty());
    advance(&mut session, SAMPLE + CORE);

    let main = log(&session, DC_SH4);
    // Each store takes two literal loads and one write. Then branch, slot, sleep.
    assert_eq!(main.entries.len(), 3 * (VGA.len() + ARM.len() + 1) + 3);
    assert_eq!(main.dropped, 0);
    for (n, entry) in main.entries.iter().enumerate() {
        assert_eq!(entry.source, DC_SH4);
        assert_eq!(entry.seq, n as u64);
        assert_eq!(entry.pc, START + 2 * u32::try_from(n).unwrap());
        assert_eq!(entry.len, 2);
        assert_eq!(
            entry.instruction_bytes(),
            session.listing(DC_SH4, entry.pc, 1).unwrap()[0].bytes
        );
    }
    assert_eq!(main.entries[0].cut, Time::dc(0));
    let tail = &main.entries[main.entries.len() - 3..];
    assert_eq!(tail[0].instruction_bytes(), [0, 0xA0]);
    assert_eq!(tail[1].instruction_bytes(), [9, 0]);
    assert_eq!(tail[2].instruction_bytes(), [0x1B, 0]);
    assert_eq!(session.disassemble_trace(&tail[1]).as_deref(), Some("nop"));

    let arm = log(&session, DC_ARM);
    assert_eq!(arm.dropped, 0);
    assert!(arm.entries.len() > ARM.len());
    for (n, entry) in arm.entries.iter().enumerate() {
        let index = n.min(3);
        assert_eq!(entry.source, DC_ARM);
        assert_eq!(entry.seq, n as u64);
        assert_eq!(entry.cut, Time::dc(SAMPLE));
        assert_eq!(entry.pc, u32::try_from(index).unwrap() * 4);
        assert_eq!(entry.instruction_bytes(), ARM[index].to_le_bytes());
    }
    assert_eq!(peek(&session, DC_ARM_BUS, 8), 0);
    assert_eq!(session.dc_ext().unwrap().dc_arm().r[1], 0x42);
}

#[test]
fn independent_trace_limits_count_evictions_across_cuts_and_reject_bad_commands() {
    let mut session = dual();
    let bad = SourceId(0);
    assert_eq!(start(&mut session, bad, 1), Err(DebugError::InvalidTarget));
    assert_eq!(
        session.dc_ext().unwrap().dc_trace_log(bad),
        Err(DebugError::InvalidTarget)
    );
    for source in [DC_SH4, DC_ARM] {
        assert_eq!(
            send(&mut session, DcCommand::ClearTraceLog(source)),
            Err(DebugError::Unavailable)
        );
        start(&mut session, source, DC_MAX_LOG_ENTRIES).unwrap();
    }
    advance(&mut session, SAMPLE * 2 + CORE);
    let full = [DC_SH4, DC_ARM].map(|cpu| log(&session, cpu));
    session.reset(ResetKind::PowerOn).unwrap();
    start(&mut session, DC_SH4, 2).unwrap();
    start(&mut session, DC_ARM, 3).unwrap();
    advance(&mut session, CORE);
    advance(&mut session, SAMPLE + CORE);
    advance(&mut session, SAMPLE * 2 + CORE);
    for ((source, keep), all) in [(DC_SH4, 2), (DC_ARM, 3)].into_iter().zip(full) {
        assert_eq!(all.dropped, 0);
        let dropped = all.entries.len() - keep;
        let ring = log(&session, source);
        assert_eq!((ring.capacity, ring.dropped), (keep, dropped as u64));
        assert_eq!(ring.entries, all.entries[dropped..]);
        for limit in [0, DC_MAX_LOG_ENTRIES + 1, usize::MAX] {
            assert_eq!(
                start(&mut session, source, limit),
                Err(DebugError::InvalidTarget)
            );
        }
        assert_eq!(log(&session, source), ring);
        send(&mut session, DcCommand::ClearTraceLog(source)).unwrap();
        let cleared = log(&session, source);
        assert_eq!(
            (cleared.capacity, cleared.dropped, cleared.entries.len()),
            (keep, 0, 0)
        );
        send(
            &mut session,
            DcCommand::TraceLog {
                source,
                capacity: None,
            },
        )
        .unwrap();
        assert_eq!(session.dc_ext().unwrap().dc_trace_log(source), Ok(None));
    }
}

#[test]
fn both_bus_views_respect_mirrors_lanes_inhibits_and_atomic_bounds() {
    let rom = program(&[
        (0xAC00_0000, 0x1122_3344),
        (0xACFF_FFFC, 0x5566_7788),
        (0xA540_0000, 0x99AA_BBCC),
        (WAVE, 0xDEAD_BEEF),
        (0xA070_0004, 0x1234),
        (0xA070_2880, 8), // inhibit SH-4 wave RAM reads
    ]);
    let mut session = DcSession::boot(
        setup(ConsoleProfile::default(), rom),
        NonZeroU64::MIN,
        &Serial,
    )
    .unwrap();
    start(&mut session, DC_ARM, 1).unwrap();
    advance(&mut session, SAMPLE + CORE);
    assert!(log(&session, DC_ARM).entries.is_empty());
    let hash = session.state_hash().unwrap();
    let cut = session.cut();
    assert_eq!(session.memory_len(DC_SH4_BUS), Some(1 << 32));
    assert_eq!(session.memory_len(DC_MAIN_RAM), Some(1 << 24));
    assert_eq!(session.memory_len(DC_TEXTURE_RAM), Some(1 << 23));
    assert_eq!(peek(&session, DC_SH4_BUS, 0x8D00_0000), 0x1122_3344);
    assert_eq!(peek(&session, DC_SH4_BUS, 0x0CFF_FFFE), 0x3344_5566);
    assert_eq!(peek(&session, DC_MAIN_RAM, 0), 0x1122_3344);
    assert_eq!(peek(&session, DC_SH4_BUS, 0xA400_0004), 0x99AA_BBCC);
    assert_eq!(peek(&session, DC_SH4_BUS, 0x0740_0000), 0x99AA_BBCC);
    assert_eq!(peek(&session, DC_TEXTURE_RAM, 4), 0x99AA_BBCC);
    assert_eq!(peek(&session, DC_SH4_BUS, u64::from(WAVE)), 0);
    assert_eq!(peek(&session, DC_ARM_BUS, 0x20_0000), 0xDEAD_BEEF);
    assert_eq!(peek(&session, DC_WAVE_RAM, 0), 0xDEAD_BEEF);
    assert_eq!(peek(&session, DC_SH4_BUS, 0xA070_0004), 0x1234);
    assert_eq!(peek(&session, DC_ARM_BUS, 0x80_0004), 0x1234);
    assert_eq!(peek(&session, DC_SH4_BUS, 0xFF00_0030), 0x0402_0500);
    assert_eq!(peek(&session, DC_SH4_BUS, 0x0060_0000), u32::MAX);
    assert_eq!(peek(&session, DC_SH4_BUS, 0x0040_0000), 0);
    for (space, _) in session.address_spaces() {
        let end = session.memory_len(*space).unwrap();
        for at in [end - 3, u64::MAX] {
            let mut out = [0xAA; 4];
            assert_eq!(
                session.peek(*space, at, &mut out),
                Err(DebugError::InvalidTarget)
            );
            assert_eq!(out, [0xAA; 4]);
        }
    }
    assert_eq!(session.cut(), cut);
    assert_eq!(session.state_hash().unwrap(), hash);
}

#[test]
fn retained_traces_replay_after_load_without_changing_output_hash_or_state_file() {
    let mut session = dual();
    let context = StateContext::SameInstance;
    let initial = session.save_bytes(context).unwrap();
    after(&mut session, 3);
    let expected = session.save_bytes(context).unwrap();
    let hash = session.state_hash().unwrap();
    let digests = session.digests().unwrap();
    let cut = session.cut();
    session.load_bytes(context, &initial).unwrap();
    let sources = [DC_SH4, DC_ARM];
    for cpu in sources {
        start(&mut session, cpu, 8).unwrap();
    }
    let empty = sources.map(|cpu| log(&session, cpu));
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Heard(0, 0),
        effects: &mut NoEffects,
    };
    let speculative = RunControl {
        phase: ExecutionPhase::Speculative,
        ..RETAIN
    };
    assert_eq!(
        session.run_frame(speculative, &mut out),
        RunOutcome::FrameDone
    );
    assert_eq!(sources.map(|cpu| log(&session, cpu)), empty);
    let mut previous = None;
    for _ in 0..2 {
        session.load_bytes(context, &initial).unwrap();
        assert_eq!(sources.map(|cpu| log(&session, cpu)), empty);
        after(&mut session, 3);
        let histories = sources.map(|cpu| log(&session, cpu));
        assert!(histories.iter().all(|history| history.dropped > 0));
        if let Some(last) = previous {
            assert_eq!(histories, last);
        }
        assert!(session.load_bytes(context, &initial[..4]).is_err());
        assert_eq!(sources.map(|cpu| log(&session, cpu)), histories);
        previous = Some(histories);
        assert_eq!(peek(&session, DC_ARM_BUS, 8), 0);
        assert_eq!(peek(&session, DC_SH4_BUS, u64::from(WAVE)), ARM[0]);
        assert_eq!(session.cut(), cut);
        assert_eq!(session.digests(), Some(digests));
        assert_eq!(session.state_hash().unwrap(), hash);
        let actual = session.save_bytes(context).unwrap();
        assert_eq!(actual.len(), expected.len());
        let difference = actual.iter().zip(&expected).position(|(a, b)| a != b);
        assert_eq!(difference, None, "first differing state file offset");
    }
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(sources.map(|cpu| log(&session, cpu)), empty);
}
