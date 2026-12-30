// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{FrameDigests, SUB_68K};
use alloc::vec;
use core::num::NonZeroU64;
use top_core::{CdBios, CdBiosStatus, CdModel, CdRegion, Mode2Config, WordRamProfile};
use top_host_api::{
    CoreSession, ExecutionPhase, FrameOutputs, RunControl, RunOutcome as HostOutcome, VideoOut,
};

mod cdc_disc;

struct Discard;
impl top_host_api::AudioSink for Discard {
    fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
}
impl top_host_api::EffectSink for Discard {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

/// The main 68000 counts in work RAM. The sub 68000 loops at `$100`:
/// `NOP; MOVE.B #$5A,$2000.L; BRA.S $100`.
const SUB_LOOP: [u16; 6] = [0x4e71, 0x13fc, 0x005a, 0x0000, 0x2000, 0x60f4];
const SUB_START: u32 = 0x100;

fn session() -> NativeSession<MdCd> {
    // ADDQ.W #1,D0; MOVE.W D0,$FF1000.L; BRA back.
    with_programs(&SUB_LOOP, &[0x5240, 0x33c0, 0x00ff, 0x1000, 0x60f6])
}

fn with_programs(sub: &[u16], main: &[u16]) -> NativeSession<MdCd> {
    let mut code: Vec<u16> = Vec::new();
    let sub_vectors = [0x0007, 0xfff0, 0x0000, 0x0100];
    let upload = (0u16..)
        .step_by(2)
        .zip(sub_vectors)
        .chain((0x100u16..).step_by(2).zip(sub.iter().copied()));
    for (address, word) in upload {
        code.extend([0x33fc, word, 0x0002, address]); // MOVE.W #word,$02xxxx
    }
    code.extend([0x13fc, 0x0001, 0x00a1, 0x2001]); // Release the sub 68000.
    code.extend_from_slice(main);
    let mut bios = vec![0; top_core::CD_BIOS_LEN];
    bios[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    bios[0x70..0x72].copy_from_slice(&[0xff, 0xff]);
    for (i, word) in code.into_iter().enumerate() {
        bios[0x200 + i * 2..][..2].copy_from_slice(&word.to_be_bytes());
    }
    let system = System::power_on_mode2(
        Mode2Config {
            board: top_core::Board::EARLY_NTSC,
            options: top_core::MdOptions::default(),
            bios: CdBios::new(
                bios.into_boxed_slice(),
                CdRegion::Usa,
                CdModel::Model1,
                CdBiosStatus::Candidate,
            )
            .unwrap(),
            phase: 0,
            drive_phase: 0,
            strict: false,
            word: WordRamProfile::default(),
        },
        Box::default(),
        NonZeroU64::MIN,
    )
    .unwrap();
    NativeSession::new_no_disc(system).unwrap()
}

fn run(session: &mut NativeSession<MdCd>) -> Option<StopReason> {
    run_phase(session, ExecutionPhase::Retained)
}

fn run_phase(session: &mut NativeSession<MdCd>, phase: ExecutionPhase) -> Option<StopReason> {
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Discard,
        effects: &mut Discard,
    };
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase,
    };
    match session.run_frame(control, &mut out) {
        HostOutcome::FrameDone => None,
        HostOutcome::Stopped(reason) => Some(reason),
    }
}

fn digests(session: &mut NativeSession<MdCd>) -> FrameDigests {
    session.digests().expect("a complete field")
}

fn breakpoint(source: SourceId, pc: u32) -> Rule {
    Rule {
        source,
        selector: RuleSelector::Instruction { pc },
    }
}

fn write_watch(source: SourceId, space: AddressSpace, address: u64) -> Rule {
    Rule {
        source,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(space),
            addresses: address..=address,
            kind: AccessKind::Write,
            lanes: 3,
            phase: AccessPhase::Post,
            value: None,
            status: None,
            action: RuleAction::Stop,
        },
    }
}

#[test]
fn a_sub_breakpoint_keeps_the_field_whole() {
    let mut plain = session();
    let mut debugged = session();
    assert!(debugged.caps().probe);
    for session in [&mut plain, &mut debugged] {
        assert!(run(session).is_none());
    }
    let probe = debugged.probe().expect("Mega CD probe");
    let id = probe.set_rule(breakpoint(SUB_68K, SUB_START)).unwrap();
    assert!(probe.armed());
    let reason = run(&mut debugged).expect("a stop inside the field");
    assert!(!reason.field_finalized);
    let [stop] = reason.stops.as_slice() else {
        panic!("one stop, got {:?}", reason.stops);
    };
    assert_eq!((stop.source, stop.rule_id), (SUB_68K, id));
    assert_eq!(stop.detail, StopDetail::Instruction { pc: SUB_START });
    let location = Probe::location(&debugged, SUB_68K).unwrap();
    assert_eq!(location.pc, SUB_START);
    assert_eq!(location.bytes, [0x4e, 0x71]);
    // Continue to a second stop, then to the end of the field.
    assert!(run(&mut debugged).is_some());
    debugged.probe().unwrap().clear_rule(id).unwrap();
    assert!(run(&mut debugged).is_none());
    assert!(run(&mut plain).is_none());
    assert_eq!(debugged.cut(), plain.cut());
    assert_eq!(digests(&mut debugged), digests(&mut plain));
}

#[test]
fn write_watches_report_both_processors() {
    let mut session = session();
    run(&mut session);
    for (source, space, address) in [
        (M68K, M68K_SPACE, 0xff_1000),
        (SUB_68K, crate::SUB_68K_SPACE, 0x2000),
    ] {
        let id = session
            .probe()
            .unwrap()
            .set_rule(write_watch(source, space, address))
            .unwrap();
        let reason = run(&mut session).expect("a watched write");
        assert_eq!(reason.stops[0].source, source);
        let StopDetail::Access {
            address: hit,
            kind: AccessKind::Write,
            value: Some(value),
            ..
        } = reason.stops[0].detail
        else {
            panic!("an access stop, got {:?}", reason.stops[0].detail);
        };
        assert_eq!(hit, address);
        assert!(source == M68K || value & 0xff == 0x5a);
        session.probe().unwrap().clear_rule(id).unwrap();
    }
}

#[test]
fn rules_outside_a_processor_are_refused() {
    let mut session = session();
    let probe = session.probe().unwrap();
    for (rule, error) in [
        (breakpoint(Z80, 0x1_0000), DebugError::InvalidTarget),
        (breakpoint(SourceId(3), 0), DebugError::Unsupported),
        (write_watch(M68K, Z80_SPACE, 0), DebugError::Unsupported),
        // The Z80 has one byte lane.
        (write_watch(Z80, Z80_SPACE, 0), DebugError::InvalidTarget),
    ] {
        assert_eq!(probe.set_rule(rule), Err(error));
    }
    assert!(!probe.armed());
}

#[test]
fn the_sub_steps_and_its_trace_holds_the_bytes_that_ran() {
    let mut session = session();
    run(&mut session);
    let probe = session.probe().unwrap();
    let config = TraceConfig {
        capture_registers: true,
        ..TraceConfig::for_cpus(SUB_TRACE)
    };
    probe.set_trace_logging(Some(config)).unwrap();
    let id = probe.set_rule(breakpoint(SUB_68K, SUB_START)).unwrap();
    run(&mut session).expect("the breakpoint");
    let probe = session.probe().unwrap();
    probe.clear_rule(id).unwrap();
    probe.clear_trace_log().unwrap();
    for expected in [SUB_START + 2, SUB_START + 10] {
        session
            .probe()
            .unwrap()
            .step(StepUnit::Instruction { master: SUB_68K })
            .unwrap();
        run(&mut session).expect("one step");
        assert_eq!(Probe::location(&session, SUB_68K).unwrap().pc, expected);
    }
    // Each instruction here ends with a bus cycle, so the next one starts before
    // the stop and is already listed. The NOP started before the log was cleared.
    let log = session.trace_log().unwrap();
    let entries: Vec<_> = log
        .entries
        .iter()
        .map(|entry| (entry.source, entry.pc, entry.instruction_bytes().to_vec()))
        .collect();
    assert_eq!(
        entries,
        [
            (
                SUB_68K,
                SUB_START + 2,
                vec![0x13, 0xfc, 0, 0x5a, 0, 0, 0x20, 0]
            ),
            (SUB_68K, SUB_START + 10, vec![0x60, 0xf4]),
        ]
    );
    assert!(log.entries.iter().all(|entry| entry.registers.is_some()));
    for entry in &log.entries {
        let decoded = session.disassemble_trace(entry).unwrap();
        assert_eq!(
            Some(decoded),
            disassemble(entry.source, entry.pc, entry.instruction_bytes())
        );
    }
}

#[test]
fn a_field_step_ends_with_the_field() {
    let mut session = session();
    let probe = session.probe().unwrap();
    let id = probe.step(StepUnit::Field).unwrap();
    let reason = run(&mut session).expect("the field stop");
    assert!(reason.field_finalized && !reason.step_pending);
    assert_eq!(reason.stops[0].rule_id, id);
    assert_eq!(reason.stops[0].detail, StopDetail::FieldEnd);
    assert!(run(&mut session).is_none());
}

pub(crate) fn check_prg_edits(probe: &mut dyn Probe, cut: Time) {
    let space = PRG_RAM_SPACE;
    assert!(probe.editable_spaces().contains(&space));
    assert_eq!(probe.memory_len(space), Some(0x8_0000));
    let mut before = [0; 2];
    probe.peek(space, 0x1a668, &mut before).unwrap();
    let bytes = [0x2b, 0xc0];
    probe.edit_memory(space, 0x1a668, &bytes).unwrap();
    let mut back = [0; 2];
    for view in [space, crate::SUB_68K_SPACE] {
        probe.peek(view, 0x1a668, &mut back).unwrap();
        assert_eq!(back, bytes);
    }
    probe.write_bytes(space, 0x1a668, &bytes, cut).unwrap();
    probe.write_bytes(space, 0x7_ffff, &[0x35], cut).unwrap();
    for offset in [0x7_ffff, 0x8_0000, u64::MAX] {
        assert_eq!(
            probe.edit_memory(space, offset, &[1, 2]),
            Err(DebugError::InvalidTarget)
        );
    }
    assert_eq!(
        probe.write_bytes(space, 0x7_ffff, &[1], Time::md(1)),
        Err(DebugError::InvalidTarget)
    );
    probe.peek(space, 0x7_ffff, &mut back[..1]).unwrap();
    assert_eq!(back[0], 0x35);
    let log = probe.mutation_transcript().unwrap();
    assert_eq!(log.entries.len(), 2);
    let first = &log.entries[0];
    assert_eq!(first.cut, cut);
    assert_eq!(first.origin, MutationOrigin::UserEdit);
    assert_eq!(
        first.changes,
        [MutationChange::Memory {
            space,
            address: 0x1a668,
            before: before.to_vec(),
            after: bytes.to_vec(),
        }]
    );
    assert_eq!(log.entries[1].origin, MutationOrigin::GdbWrite);
    assert_eq!(log.entries[1].epoch, first.epoch + 1);
    assert!(!log.can_undo && !log.can_redo);
}

#[test]
fn physical_prg_edits_are_atomic_and_gated() {
    let mut live = session();
    let cut = live.cut();
    check_prg_edits(&mut live, cut);
    assert_eq!(live.cut(), cut);
    assert_eq!(live.outside_writes(), 2);
    let mut claimed = session();
    claimed
        .enter_integrity_claim(crate::IntegrityClaim::Hardcore)
        .unwrap();
    assert_eq!(
        claimed.edit_memory(PRG_RAM_SPACE, 0x1a668, &[1]),
        Err(DebugError::Refused)
    );
    assert_eq!(claimed.outside_writes(), 0);
}

#[test]
fn writes_count_as_outside_and_integrity_closes_the_debugger() {
    let mut session = session();
    run(&mut session);
    let probe = session.probe().unwrap();
    probe
        .edit_memory(crate::SUB_68K_SPACE, 0x3000, &[1, 2, 3])
        .unwrap();
    let mut read = [0; 3];
    probe.peek(crate::SUB_68K_SPACE, 0x3000, &mut read).unwrap();
    assert_eq!(read, [1, 2, 3]);
    // The BIOS is not RAM.
    assert!(matches!(
        probe.edit_memory(M68K_SPACE, 0x200, &[0]),
        Err(DebugError::RefusedBecause(_))
    ));
    assert_eq!(session.outside_writes(), 1);
    session
        .probe()
        .unwrap()
        .set_rule(breakpoint(SUB_68K, SUB_START))
        .unwrap();
    session.set_integrity_mode(true).unwrap();
    assert!(session.probe().is_none());
    assert!(run(&mut session).is_none());
    session.set_integrity_mode(false).unwrap();
    assert!(!session.probe().unwrap().armed());
}

#[test]
fn a_state_load_keeps_the_rules_and_drops_the_step() {
    let mut session = session();
    assert!(run(&mut session).is_none());
    let state = session.save_slot("debugger").unwrap();
    let probe = session.probe().unwrap();
    let old = probe.set_rule(breakpoint(SUB_68K, SUB_START)).unwrap();
    let rule = breakpoint(SUB_68K, SUB_START + 2);
    let id = probe.replace_rule(old, rule.clone()).unwrap();
    assert_eq!(probe.clear_rule(old), Err(DebugError::UnknownRule));
    let step = StepUnit::Instruction { master: M68K };
    let cancelled = probe.step(step).unwrap();
    probe.clear_rule(cancelled).unwrap();
    probe.step(step).unwrap();
    session.load_slot(&state).unwrap();
    assert_eq!(session.probe().unwrap().rules(), [(id, rule)]);
    let reason = run(&mut session).expect("the kept breakpoint");
    assert!(!reason.step_pending);
    assert_eq!(reason.stops.len(), 1);
    assert_eq!(
        reason.stops[0].detail,
        StopDetail::Instruction { pc: SUB_START + 2 }
    );
}

#[test]
fn memory_search_finds_a_stored_byte_and_ends_with_the_timeline() {
    use top_host_api::{
        MemorySearchEndian, MemorySearchFormat, MemorySearchInitial, MemorySearchSignedness,
        MemorySearchWidth, ResetKind,
    };

    fn check_cleared(
        s: &mut NativeSession<MdCd>,
        request: MemorySearchRequest,
        action: impl FnOnce(&mut NativeSession<MdCd>),
    ) {
        s.probe().unwrap().memory_search_start(request).unwrap();
        action(s);
        assert_eq!(
            s.probe().unwrap().memory_search_page(0, 1),
            Err(DebugError::Unavailable)
        );
    }

    let mut session = session();
    let probe = session.probe().unwrap();
    assert_eq!(
        probe.searchable_spaces(),
        [
            WORD_RAM_SPACE,
            WORK_RAM_SPACE,
            Z80_RAM_SPACE,
            PRG_RAM_SPACE,
            CD_BRAM_SPACE,
        ]
    );
    assert_eq!(probe.editable_spaces(), [WORD_RAM_SPACE, PRG_RAM_SPACE]);
    for space in probe.searchable_spaces() {
        let mut byte = [0];
        probe.peek(space, 0, &mut byte).unwrap();
    }
    assert_eq!(probe.memory_search_page(0, 1), Err(DebugError::Unavailable));
    let request = MemorySearchRequest {
        space: PRG_RAM_SPACE,
        address: 0x2000,
        len: 0x10,
        format: MemorySearchFormat {
            width: MemorySearchWidth::Byte,
            endian: MemorySearchEndian::Big,
            signedness: MemorySearchSignedness::Unsigned,
        },
        initial: MemorySearchInitial::Unknown,
    };
    let bad = MemorySearchRequest {
        space: M68K_SPACE,
        ..request
    };
    assert_eq!(
        probe.memory_search_start(bad),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(probe.memory_search_start(request).unwrap().total, 16);
    assert!(!probe.armed());

    assert!(run(&mut session).is_none());
    let probe = session.probe().unwrap();
    let refined = probe
        .memory_search_refine(MemorySearchRefinement::Changed)
        .unwrap();
    assert_eq!(refined.total, 1);
    let page = probe.memory_search_page(0, 8).unwrap();
    assert_eq!((page.rows[0].address, page.rows[0].value), (0x2000, 0x5a));
    let mut byte = [0];
    probe.peek(PRG_RAM_SPACE, 0x2000, &mut byte).unwrap();
    assert_eq!(byte, [0x5a]);
    assert_eq!(
        probe.freeze_memory_search_result(&refined.revision, 0x2000),
        Err(DebugError::Unsupported)
    );
    probe.memory_search_clear().unwrap();
    assert_eq!(probe.memory_search_page(0, 1), Err(DebugError::Unavailable));

    let slot = session.save_slot("search").unwrap();
    check_cleared(&mut session, request, |s| {
        s.load_slot(&slot).unwrap();
    });
    assert!(session.configure_rewind(64 << 20, 10));
    assert!(run(&mut session).is_none());
    session.capture_rewind().unwrap().unwrap();
    assert!(run(&mut session).is_none());
    check_cleared(&mut session, request, |s| s.rewind(1).unwrap());
    check_cleared(&mut session, request, |s| {
        s.set_integrity_mode(true).unwrap();
        assert!(s.probe().is_none());
        assert_eq!(Probe::memory_search_page(s, 0, 1), Err(DebugError::Refused));
        s.set_integrity_mode(false).unwrap();
    });
    check_cleared(&mut session, request, |s| s.reset(ResetKind::Soft).unwrap());
}

#[test]
fn mega_cd_extensions_share_one_sound_ram_and_respect_integrity() {
    let mut session = session();
    let cut = session.cut();
    let probe = session.probe().unwrap();
    let (at, ram) = probe.md_ext().unwrap().md_sound_ram().unwrap();
    assert_eq!((at, ram.len()), (cut, 8192));
    let image = ram.to_vec();
    let (at, ram) = probe.md_ext_mut().unwrap().md_sound_ram().unwrap();
    assert_eq!((at, ram), (cut, image.as_slice()));
    assert_eq!(session.cut(), cut);
    session.set_integrity_mode(true).unwrap();
    assert!(session.md_ext().is_none());
    assert!(session.md_ext_mut().is_none());
    assert_eq!(session.md_sound_ram(), Err(DebugError::Refused));
}

mod coverage {
    mod word;
    use super::*;
    use crate::debug::md_evidence::{
        BACKUP, BIOS, BRAM, MAIN, PCM, PRG, PROGRAM, SOUND, SUB, WORK, ZRAM,
    };
    use top_host_api::evidence::{
        EvidenceBacking, EvidenceKind, EvidenceView, ProducerId, StoreId,
    };

    const SUB_PC: u32 = 0x4_0100;

    fn image(words: &[u16]) -> Box<[u8]> {
        let mut bytes = vec![0; top_core::CD_BIOS_LEN];
        bytes[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
        bytes[0x70..0x72].fill(0xff);
        for (pair, word) in bytes[0x200..].chunks_exact_mut(2).zip(words) {
            pair.copy_from_slice(&word.to_be_bytes());
        }
        bytes.into_boxed_slice()
    }

    fn firmware(words: &[u16]) -> CdBios {
        CdBios::new(
            image(words),
            CdRegion::Usa,
            CdModel::Model1,
            CdBiosStatus::Candidate,
        )
        .unwrap()
    }

    fn three_cpus() -> NativeSession<MdCd> {
        // Sub reads and writes PRG, then exercises low lanes and aliases.
        let sub = [
            0x33fc, 0xabcd, 0x0004, 0x2000, 0x3039, 0x0004, 0x2000, 0x13fc, 0x0077, 0x0000,
            0x0101, // protected
            0x13fc, 0x0003, 0x00ff, 0x000f, // PCM bank 3
            0x33fc, 0xfe55, 0x00ff, 0x2020, 0x1039, 0x00ff, 0x6021, 0x13fc, 0x0099, 0x00fe,
            0x0024, // high lane
            0x33fc, 0xaa5a, 0x00fe, 0x0020, 0x1039, 0x00fe, 0x4021, 0x4e72, 0x2700,
        ];
        let mut main = vec![
            0x23fc, 0x0007, 0xfff0, 0x0002, 0x0000, 0x23fc, 0x0004, 0x0100, 0x0002, 0x0004, 0x33fc,
            0x0180, 0x00a1, 0x2002, // bank 2, protect first 512 bytes
        ];
        for (offset, word) in (0x100u16..).step_by(2).zip(sub) {
            main.extend([0x33fc, word, 0x0002, offset]);
        }
        main.extend([
            0x3039, 0x0006, 0x0100, // mirrored PRG window
            0x13fc, 1, 0x00a1, 0x2001, // release Sub
            0x3039, 0x0004, 0x0120, // BIOS mirror
            0x23fc, 0x7042, 0x4e75, 0x00ff, 0x0100, // MOVEQ, RTS
            0x4eb9, 0x00ff, 0x0100, 0x3039, 0x00e0, 0x0100, 0x13fc, 0x00aa, 0x0060,
            0x0005, // backup write disabled
            0x13fc, 1, 0x0070, 0x0001, 0x33fc, 0x1234, 0x0060, 0x0000, 0x1039, 0x0064, 0x0001,
            0x33fc, 0x0100, 0x00a1, 0x1100, 0x33fc, 0x0100, 0x00a1, 0x1200, 0x3039, 0x00a1, 0x1100,
            0x0800, 8, 0x66f4, // wait for bus
        ]);
        // LD A,$52 / LD ($1000),A / LD A,($3000) / LD A,($8120) / HALT.
        let z80 = [
            0x3e, 0x52, 0x32, 0, 0x10, 0x3a, 0, 0x30, 0x3a, 0x20, 0x81, 0x76,
        ];
        for (offset, byte) in (0u16..).zip(z80) {
            main.extend([0x13fc, byte, 0x00a0, offset]);
        }
        main.extend([0x33fc, 0, 0x00a1, 0x1100, 0x4e72, 0x2700]);
        let system = System::power_on_mode2_with_slot(
            Mode2Config {
                board: top_core::Board::EARLY_NTSC,
                options: top_core::MdOptions::default(),
                bios: firmware(&main),
                phase: 0,
                drive_phase: 0,
                strict: false,
                word: WordRamProfile::default(),
            },
            Box::default(),
            NonZeroU64::MIN,
            Vec::new(),
            None,
            Some((
                top_core::cartridge::CdBackupSize::from_kib(128).unwrap(),
                None,
            )),
        )
        .unwrap();
        NativeSession::new_no_disc(system).unwrap()
    }

    fn start(session: &mut NativeSession<MdCd>) {
        let cpus = session.trace_cpus();
        session.set_cdl_logging(Some(CdlConfig { cpus })).unwrap();
    }

    fn view(session: &NativeSession<MdCd>) -> EvidenceView<'_> {
        session.physical_evidence().unwrap().read().unwrap()
    }

    fn flags(
        session: &NativeSession<MdCd>,
        producer: ProducerId,
        store: StoreId,
        offset: u64,
    ) -> CdlFlags {
        let mut out = [CdlFlags::NONE];
        session
            .md_cartridge_cdl(store, Some(producer), offset, &mut out)
            .unwrap();
        out[0]
    }

    #[test]
    fn three_producers_share_physical_bytes_without_sharing_execution() {
        let mut machine = three_cpus();
        start(&mut machine);
        assert!(run(&mut machine).is_none());
        let code = CdlFlags::CODE;
        let read = CdlFlags::DATA_READ;
        let write = CdlFlags::DATA_WRITE;
        for (producer, store, offset, expected) in [
            (MAIN, BIOS, 0x200, code),
            (MAIN, BIOS, 0x120, read),
            (MAIN, WORK, 0x100, code | read | write),
            (MAIN, PRG, 0x4_0100, read | write),
            (MAIN, PRG, 0x100, CdlFlags::NONE),
            (SUB, PRG, 0x4_0100, code),
            (SUB, PRG, 0x4_0101, CdlFlags::OPERAND),
            (SUB, PRG, 0x4_2000, read | write),
            (SUB, PRG, 0x101, CdlFlags::NONE),
            (SUB, PCM, 0x3010, read | write),
            (SUB, PCM, 0x10, CdlFlags::NONE),
            (SUB, BRAM, 0x10, read | write),
            (SUB, BRAM, 0x12, CdlFlags::NONE),
            (MAIN, BACKUP, 0, read | write),
            (MAIN, BACKUP, 2, CdlFlags::NONE),
            (MAIN, ZRAM, 0, write),
            (SOUND, ZRAM, 0, code),
            (SOUND, ZRAM, 1, CdlFlags::OPERAND),
            (SOUND, ZRAM, 0x1000, read | write),
            (SOUND, BIOS, 0x120, read),
        ] {
            assert_eq!(
                flags(&machine, producer, store, offset),
                expected,
                "{producer:?} {store:?} {offset:x}"
            );
        }
        assert_eq!(
            machine.cdl_read(Z80_RAM_SPACE, 0, 1).unwrap(),
            [code | write | CdlFlags::Z80 | CdlFlags::M68K]
        );
        assert_eq!(
            machine.md_cartridge_cdl(BIOS, Some(SUB), 0, &mut [CdlFlags::NONE]),
            Err(DebugError::InvalidTarget)
        );
        let capture = view(&machine);
        assert_eq!(capture.producers().len(), 5);
        assert_eq!(capture.stores().len(), 8);
        assert!(!capture.stores().iter().any(|store| store.id == PROGRAM));
        for row in capture.records() {
            if let EvidenceKind::Instruction { fetch: Some(fetch) } = row.kind {
                assert_eq!(fetch.event.producer, row.part.event.producer);
                let sample = capture.records().iter().find(|r| r.part == fetch).unwrap();
                assert_eq!((sample.data, sample.backing), (row.data, row.backing));
            }
        }
    }

    #[test]
    fn discovery_and_equality_checks_leave_only_the_retained_prefix() {
        let mut plain = three_cpus();
        let mut direct = three_cpus();
        let mut split = three_cpus();
        start(&mut direct);
        start(&mut split);
        assert!(run(&mut direct).is_none());
        let id = split.set_rule(breakpoint(SUB_68K, SUB_PC)).unwrap();
        let reason = run(&mut split).expect("Sub stop");
        let records = view(&direct).records();
        let end = records.partition_point(|row| {
            split
                .system
                .compare_cd_cuts(row.part.event.at, reason.cut)
                .unwrap()
                .is_lt()
        });
        assert_eq!(view(&split).records(), &records[..end]);

        // The last reset fetch commits on the first instruction edge. ADR-0013
        // §3 retains that edge, including the opcode and first extension word.
        let [stop] = reason.stops.as_slice() else {
            panic!("expected one Sub breakpoint");
        };
        assert!(!stop.pending);
        let pc = u64::from(SUB_PC);
        assert!(view(&split).records().iter().any(|row| {
            row.part.event.producer == SUB
                && row.part.event.at == stop.at
                && row.logical == pc
                && row.part.byte == 0
                && matches!(row.kind, EvidenceKind::Instruction { fetch: Some(_) })
        }));
        assert_eq!(flags(&split, SUB, PRG, pc), CdlFlags::CODE);
        assert_eq!(flags(&split, SUB, PRG, pc + 2), CdlFlags::OPERAND);
        assert_eq!(flags(&split, SUB, PRG, pc + 4), CdlFlags::NONE);
        split.clear_rule(id).unwrap();
        for machine in [&mut plain, &mut split] {
            assert!(run(machine).is_none());
        }
        let expected = digests(&mut plain);
        assert_eq!(digests(&mut direct), expected);
        assert_eq!(digests(&mut split), expected);
        assert_eq!(view(&direct).records(), view(&split).records());
        assert_eq!(view(&direct).dropped, view(&split).dropped);
        assert_eq!(direct.cdl_summary().unwrap(), split.cdl_summary().unwrap());
        assert_eq!(direct.md_overlays().unwrap(), split.md_overlays().unwrap());
    }

    #[test]
    fn pending_sub_breakpoint_keeps_the_fetch_without_marking_code() {
        // MULU ends on internal clocks, so the prefetched NOP starts at the cut.
        let mut machine = with_programs(&[0xc0c0, 0x4e71, 0x4e72, 0x2700], &[0x4e72, 0x2700]);
        start(&mut machine);
        let pc = SUB_START + 2;
        let id = machine.set_rule(breakpoint(SUB_68K, pc)).unwrap();
        let reason = run(&mut machine).expect("Sub stop before NOP");
        assert!(reason.stops[0].pending);
        assert_eq!(reason.stops[0].at, reason.cut);
        assert!(view(&machine).records().iter().any(|row| {
            row.part.event.producer == SUB
                && row.logical == u64::from(pc)
                && matches!(
                    row.kind,
                    EvidenceKind::Cycle {
                        kind: CycleKind::Fetch,
                        ..
                    }
                )
        }));
        assert_eq!(flags(&machine, SUB, PRG, u64::from(pc)), CdlFlags::NONE);
        machine.clear_rule(id).unwrap();
        assert!(run(&mut machine).is_none());
        assert_eq!(flags(&machine, SUB, PRG, u64::from(pc)), CdlFlags::CODE);
    }

    #[test]
    fn frozen_images_survive_stop_and_edits_until_a_new_capture() {
        let mut machine = three_cpus();
        start(&mut machine);
        run(&mut machine);
        let cut = machine.physical_evidence().unwrap().freeze().unwrap();
        assert_eq!(cut.cut, machine.cut());
        assert_eq!(cut.origins.len(), cut.view.records().len());
        let history = machine.md_overlays().unwrap();
        for (producer, store) in [(MAIN, BIOS), (SUB, PRG), (SOUND, ZRAM)] {
            let image = cut.images.iter().find(|im| im.store == store).unwrap();
            let mut rows = cut.view.records().iter().zip(cut.origins);
            let executed = rows.any(|(row, origin)| {
                let selected = if store == BIOS {
                    origin.generation == Some(image.generation)
                } else {
                    history.images.iter().any(|i| {
                        i.span.store == store
                            && origin.generation == Some(i.generation.occurrence.ordinal)
                            && i.bytes[0] == row.data.to_le_bytes()[0]
                    })
                };
                selected
                    && origin.mapping_revision.is_some()
                    && row.part.event.producer == producer
                    && matches!(row.kind, EvidenceKind::Instruction { .. })
                    && matches!(row.backing, EvidenceBacking::Physical(span) if span.store == store)
            });
            assert!(executed, "missing frozen instruction in {store:?}");
        }
        let prg = cut
            .images
            .iter()
            .find(|im| im.store == PRG)
            .unwrap()
            .bytes
            .clone();
        let access = cut.access;
        machine.set_cdl_logging(None).unwrap();
        machine
            .edit_memory(PRG_RAM_SPACE, u64::from(SUB_PC), &[0, 0])
            .unwrap();
        assert_eq!(prg[SUB_PC as usize], 0x33);
        assert_eq!(access.strong_count(), 1);
        start(&mut machine);
        assert_eq!(access.strong_count(), 0);
        assert!(view(&machine).records().is_empty());
    }

    #[test]
    fn unpublished_fields_cannot_supply_a_fetch_or_an_export_image() {
        let mut machine = three_cpus();
        start(&mut machine);
        for phase in [ExecutionPhase::Speculative, ExecutionPhase::Replay] {
            assert!(run_phase(&mut machine, phase).is_none());
            assert!(view(&machine).records().is_empty());
            assert!(matches!(
                machine.physical_evidence().unwrap().freeze(),
                Err(DebugError::Unavailable)
            ));
        }
        assert!(run(&mut machine).is_none());
        assert_eq!(flags(&machine, MAIN, BIOS, 0x200), CdlFlags::NONE);
        assert_eq!(machine.cdl_summary().unwrap().epoch, 1);
    }

    #[test]
    fn clear_pins_the_current_cut_until_a_provisional_field_advances_it() {
        let mut machine = three_cpus();
        start(&mut machine);
        assert!(run(&mut machine).is_none());
        machine.clear_cdl().unwrap();
        let cleared = machine.physical_evidence().unwrap().freeze().unwrap();
        assert_eq!(cleared.cut, machine.cut());
        assert!(cleared.view.records().is_empty());
        assert!(run_phase(&mut machine, ExecutionPhase::Speculative).is_none());
        assert!(matches!(
            machine.physical_evidence().unwrap().freeze(),
            Err(DebugError::Unavailable)
        ));
    }

    #[test]
    fn overlays_preserve_sub_execution_across_filtered_reload_and_restore() {
        let mut machine = with_programs(
            &[0x4e71, 0x11fc, 1, 0x800f, 0x60fe], // NOP, signal Main, loop
            &[
                0x4a39, 0x00a1, 0x200f, 0x67f8, // wait for Sub
                0x13fc, 3, 0x00a1, 0x2001, // request the PRG bus
                0x0839, 1, 0x00a1, 0x2001, 0x67f6, // wait for grant
                0x33fc, 0x7000, 0x0002, 0x0100, // replace the NOP
                0x33fc, 0x4e71, 0x0002, 0x0100, // restore identical bytes
                0x4e72, 0x2700,
            ],
        );
        machine
            .set_cdl_logging(Some(CdlConfig { cpus: SUB_TRACE }))
            .unwrap();
        let id = machine
            .set_rule(breakpoint(SUB_68K, SUB_START + 2))
            .unwrap();
        assert!(run(&mut machine).is_some());
        let generation = |machine: &NativeSession<MdCd>, offset: u64| {
            let cut = machine.physical_evidence().unwrap().freeze().unwrap();
            let index = cut.view.records().iter().position(|row| {
                matches!(row.kind, EvidenceKind::Instruction { .. })
                    && matches!(row.backing, EvidenceBacking::Physical(span) if span.store == PRG && span.start == offset)
            }).unwrap();
            cut.origins[index].generation
        };
        let first = generation(&machine, 0x100).unwrap();
        machine.clear_rule(id).unwrap();
        assert!(run(&mut machine).is_none());
        assert_eq!(&machine.system.cd_prg_ram()[0x100..0x102], &[0x4e, 0x71]);
        assert_eq!(generation(&machine, 0x100), Some(first));
        let history = machine.md_overlays().unwrap();
        let versions: Vec<_> = history
            .images
            .iter()
            .filter(|i| i.span.store == PRG && i.span.start == 0x100)
            .collect();
        assert_eq!(versions.len(), 3);
        assert_eq!(versions[0].generation.occurrence.ordinal, first);
        assert_eq!(versions[0].bytes, [0x4e, 0x71]);
        assert_eq!(versions[1].bytes, [0x70, 0]);
        assert_eq!(versions[0].generation.digest, versions[2].generation.digest);
        assert_ne!(
            versions[0].generation.occurrence,
            versions[2].generation.occurrence
        );
        assert!(generation(&machine, 0x102).is_some());
        assert_eq!(flags(&machine, SUB, PRG, 0x100), CdlFlags::CODE);
        assert_eq!(flags(&machine, MAIN, PRG, 0x100), CdlFlags::NONE);
        assert!(
            view(&machine)
                .records()
                .iter()
                .all(|row| row.part.event.producer == SUB)
        );
    }

    #[test]
    fn sub_only_filter_and_timeline_changes() {
        let mut machine = session();
        assert!(run(&mut machine).is_none());
        let state = machine.save_slot("before").unwrap();
        machine
            .set_cdl_logging(Some(CdlConfig { cpus: SUB_TRACE }))
            .unwrap();
        run(&mut machine);
        assert!(!view(&machine).records().is_empty());
        assert!(
            view(&machine)
                .records()
                .iter()
                .all(|row| row.part.event.producer == SUB)
        );
        machine.clear_cdl().unwrap();
        assert!(view(&machine).records().is_empty());
        run(&mut machine);
        machine.load_slot(&state).unwrap();
        assert!(view(&machine).records().is_empty());
        machine.set_integrity_mode(true).unwrap();
        assert!(matches!(
            machine.physical_evidence().unwrap().read(),
            Err(DebugError::Refused)
        ));
    }

    #[test]
    fn cartridge_boot_keeps_program_and_expansion_bios_separate() {
        let system = System::power_on_mode1(
            top_core::Mode1Config {
                board: top_core::Board::EARLY_NTSC,
                options: top_core::MdOptions::default(),
                bios: firmware(&[0x4e72, 0x2700]),
                toc: top_core::CdToc::default().with_fingerprint([7; 32]),
                phase: 0,
                drive_phase: 0,
                strict: false,
                word: WordRamProfile::default(),
            },
            top_core::cartridge::Image::from_raw(image(&[0x4ef9, 0x0044, 0x0200])),
            Box::default(),
            &[],
            None,
            NonZeroU64::MIN,
        )
        .unwrap();
        let mut machine = NativeSession::new_cd(system).unwrap();
        start(&mut machine);
        assert!(run(&mut machine).is_none());
        for store in [PROGRAM, BIOS] {
            assert_eq!(flags(&machine, MAIN, store, 0x200), CdlFlags::CODE);
        }
    }
}

#[test]
fn sub_jump_requires_the_displacement_word_in_prg_ram() {
    for (offset, expected) in [(0x10b, true), (0x109, false)] {
        let sub = [
            0x41fa, 4,      // LEA $106(PC),A0
            0x4ed0, // JMP (A0)
            0x4ee8, 8, // JMP 8(A0)
            0, 0, // padding
            0x13fc, 0, 0, offset, // Clear padding or the displacement low byte.
            0x4e72, 0x2700, // STOP
        ];
        let mut machine = with_programs(&sub, &[0x4e72, 0x2700]);
        machine
            .md_start_edges(CdlConfig { cpus: SUB_TRACE })
            .unwrap();
        assert!(run(&mut machine).is_none());
        let cut = machine.md_edge_cut().unwrap();
        let observed = |from, to| {
            cut.edges.iter().any(|edge| {
                edge.key.origin.logical() == from && edge.key.destination.logical() == to
            })
        };
        // Both runs consume the same destination opcode at $106.
        assert!(observed(0x104, 0x106));
        assert_eq!(observed(0x106, 0x10e), expected);
        assert_eq!(cut.unavailable, u64::from(!expected));
    }
}

#[test]
fn edge_ring_reports_evictions_and_capture_loss_and_respects_integrity() {
    // Each LEA loads the address immediately after its own JMP (A0).
    let mut code = [0x41fa, 4, 0x4ed0].repeat(260);
    code.push(0x60fe); // exhaust the byte journal after the unique jumps
    let mut machine = with_programs(&[0x4e72, 0x2700], &code);
    let config = CdlConfig { cpus: TRACE[0] };
    machine.md_start_edges(config).unwrap();
    assert!(run(&mut machine).is_none());
    let cut = machine.md_edge_cut().unwrap();
    assert_eq!((cut.edges.len(), cut.evicted), (256, 4));
    assert!(cut.view.dropped > 0 && cut.lost > 0);
    assert!(
        cut.edges.iter().all(|edge| edge.count == 1
            && edge.key.origin.logical() + 2 == edge.key.destination.logical())
    );
    let lease = cut.access;
    machine.set_integrity_mode(true).unwrap();
    assert!(lease.upgrade().is_none());
    assert_eq!(machine.md_start_edges(config), Err(DebugError::Refused));
    assert!(matches!(machine.md_edge_cut(), Err(DebugError::Refused)));
}
