// SPDX-License-Identifier: MPL-2.0
use super::*;
use top_host_api::{
    evidence::{
        CycleKind, EvidenceBacking, EvidenceKind, EvidenceView, PhysicalSpan, ProducerId, StoreId,
    },
    provenance::{ProvenanceConfig, ProvenanceView, TransferKind},
};

fn fixture() -> NgcdSession {
    let mut rom = vec![0; SYSTEM_ROM_LEN];
    rom[..8].copy_from_slice(&[0, 0x10, 0xd0, 0, 0, 0, 0, 0x40]);
    // Start in the ROM overlay. Jump to the mirrored system ROM.
    rom[0x40..0x46].copy_from_slice(&[0x4e, 0xf9, 0, 0xc8, 1, 0]);
    // MOVE.B / MOVE.W immediate to an absolute long address.
    let writes: &[[u16; 4]] = &[
        [0x33fc, 0x60fe, 0, 0x0040], // BRA.S self beneath the ROM
        [0x33fc, 0x1234, 0x0010, 0x0000],
        [0x33fc, 0xaaaa, 0x00d0, 0x0010], // locked backup
        [0x13fc, 0, 0x003a, 0x001d],
        [0x33fc, 0x5678, 0x00df, 0x0010],
        [0x33fc, 0xaaaa, 0x00e0, 0x0000], // unrequested sprite
        [0x13fc, 0, 0x00ff, 0x0121],
        [0x13fc, 3, 0x00ff, 0x01a1],
        [0x33fc, 0xabcd, 0x00e0, 0x0004],
        [0x13fc, 1, 0x00ff, 0x01a1],
        [0x13fc, 0x5a, 0x00e0, 0x0005],
        [0x13fc, 1, 0x00ff, 0x0105],
        [0x13fc, 0, 0x00ff, 0x0123],
        [0x13fc, 1, 0x00ff, 0x01a3],
        [0x13fc, 0x33, 0x00e0, 0x0000],   // ignored high lane
        [0x33fc, 0x9876, 0x00ef, 0xfffe], // last PCM byte
        [0x13fc, 5, 0x00ff, 0x0105],
        [0x13fc, 0, 0x00ff, 0x0129],
        [0x13fc, 0x22, 0x00ec, 0x0007], // mirrored fix offset 3
        [0x13fc, 4, 0x00ff, 0x0105],
        [0x13fc, 0, 0x00ff, 0x0127],
        [0x13fc, 0x55, 0x00ee, 0x0021], // mirrored sound offset 0x10
        [0x13fc, 0, 0x00ff, 0x0147],
        [0x13fc, 0x66, 0x00e0, 0x0021], // released
        [0x13fc, 2, 0x00ff, 0x0105],
        [0x13fc, 0x77, 0x00e0, 0x0021], // no target
        [0x13fc, 0, 0x003a, 0x000f],    // select palette bank 1
        [0x13fc, 0x9a, 0x0040, 0x2003], // duplicated byte
        [0x13fc, 1, 0x00ff, 0x0183],    // release Z80
        [0x13fc, 0, 0x003a, 0x0013],    // program vectors
    ];
    let code = writes.iter().flatten().copied().chain([0x4ef9, 0, 0x0040]);
    for (bytes, word) in rom[0x100..].chunks_exact_mut(2).zip(code) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    let firmware = Firmware::from_normalized(rom.into(), vec![0; ZOOM_ROM_LEN].into()).unwrap();
    // LD A,$55 / LD ($0010),A / HALT. Same value as the upload.
    session_with(firmware, &[0x3e, 0x55, 0x32, 0x10, 0, 0x76])
}

fn arm(session: &mut NgcdSession) {
    session
        .transfer_provenance_mut()
        .unwrap()
        .set_config(Some(ProvenanceConfig::default()))
        .unwrap();
    assert!(session.armed());
}

fn evidence(session: &NgcdSession) -> EvidenceView<'_> {
    session.physical_evidence().unwrap().read().unwrap()
}

fn provenance(session: &NgcdSession) -> ProvenanceView<'_> {
    session.transfer_provenance().unwrap().view().unwrap()
}

fn overlays(session: &NgcdSession) -> top_host_api::NgcdOverlays {
    session.ngcd_ext().unwrap().ngcd_overlays().unwrap()
}

fn span(id: u16, start: u64, len: u64) -> PhysicalSpan {
    PhysicalSpan {
        store: StoreId(id),
        start,
        end: start + len,
    }
}

#[test]
fn fetched_instructions_keep_their_original_vector_and_sound_backing() {
    let mut session = fixture();
    arm(&mut session);
    let mut pcm = Audio::default();
    assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);
    let view = evidence(&session);
    for (cpu, pc, expected, data) in [
        (0, 0x40, span(3, 0x40, 2), 0xf94e),
        (0, 0xc8_0100, span(3, 0x100, 2), 0xfc33),
        (0, 0x40, span(2, 0x40, 2), 0xfe60),
        (1, 0, span(8, 0, 1), 0x3e),
    ] {
        let instruction = view
            .records()
            .iter()
            .find(|r| {
                r.part.event.producer == ProducerId(cpu)
                    && r.logical == pc
                    && r.part.byte == 0
                    && matches!(r.kind, EvidenceKind::Instruction { .. })
                    && r.backing == EvidenceBacking::Physical(expected)
            })
            .unwrap();
        let EvidenceKind::Instruction {
            fetch: Some(origin),
        } = instruction.kind
        else {
            panic!("missing fetch receipt");
        };
        let fetch = view.records().iter().find(|r| r.part == origin).unwrap();
        assert!(matches!(
            fetch.kind,
            EvidenceKind::Cycle {
                kind: CycleKind::Fetch,
                ..
            }
        ));
        assert_eq!(fetch.backing, instruction.backing);
        assert_eq!(fetch.data, data);
    }
    assert!(view.records().iter().any(|r| {
        r.part.event.producer == ProducerId(1)
            && r.logical == 0
            && r.part.byte == 1
            && matches!(r.kind, EvidenceKind::Instruction { fetch: Some(_) })
            && r.backing == EvidenceBacking::Physical(span(8, 1, 1))
    }));
    assert_observation_left_the_run_alone(session, &pcm, fixture(), 1);
}

#[test]
fn only_accepted_cpu_writes_reach_the_ordered_physical_stores() {
    let mut session = fixture();
    arm(&mut session);
    assert_eq!(
        debug_field(&mut session, &mut Audio::default()),
        RunOutcome::FrameDone
    );
    let history = provenance(&session);
    let view = evidence(&session);
    assert_eq!(history.cut(), session.cut());
    let expected = [
        (0, span(2, 0x40, 2), 0xfe60),
        (0, span(2, 0x10_0000, 2), 0x3412),
        (0, span(10, 0x10, 2), 0x7856),
        (0, span(5, 0x30_0004, 2), 0xcdab),
        (0, span(5, 0x10_0005, 1), 0x5a),
        (0, span(6, 0xf_ffff, 1), 0x76),
        (0, span(7, 3, 1), 0x22),
        (0, span(8, 0x10, 1), 0x55),
        (0, span(4, 0x2002, 2), 0x9a9a),
        (1, span(8, 0x10, 1), 0x55),
    ];
    assert_eq!(history.records().len(), expected.len());
    for (i, (write, (cpu, target, data))) in history.records().iter().zip(expected).enumerate() {
        assert_eq!(write.seq, i as u64);
        assert_eq!(write.kind, TransferKind::CpuWrite);
        assert_eq!(write.producer, ProducerId(cpu));
        assert_eq!(write.destination.span, target);
        assert_eq!(write.at, Time::ngcd(write.at.edge));
        assert!(write.at.edge < session.cut().edge);
        let key = write.context.event.unwrap();
        assert_eq!((key.at, key.producer), (write.at, write.producer));
        let part = view
            .records()
            .iter()
            .find(|r| r.part.event == key && r.backing == EvidenceBacking::Physical(target))
            .unwrap();
        assert_eq!(part.data, data);
        assert_eq!(Some(part.logical), write.destination.logical);
        if target.store == StoreId(6) {
            assert_eq!(part.part.byte, 1);
            assert!(view.records().iter().any(|r| r.part.event == key
                && r.part.byte == 0
                && r.backing == EvidenceBacking::IgnoredWrite));
        }
    }
    let alias = span(8, 0x10, 1);
    let latest = history.latest_writer(alias, None, None).unwrap().unwrap();
    assert_eq!(latest.producer, ProducerId(1));
    let upload = history
        .latest_writer(alias, None, Some(latest.seq))
        .unwrap()
        .unwrap();
    assert_eq!(upload.destination.logical, Some(0xee_0021));
    assert_eq!(peek(&mut session, AddressSpace(6), 0xf_ffff, 1), [0x76]);
}

#[test]
fn retained_upload_stop_and_resume_match_uninterrupted_capture() {
    let mut direct = fixture();
    let mut split = fixture();
    arm(&mut direct);
    arm(&mut split);
    let mut pcm = Audio::default();
    let mut resumed = Audio::default();
    assert_eq!(debug_field(&mut direct, &mut pcm), RunOutcome::FrameDone);
    let rule = split
        .set_rule(access(
            NEO_M68K,
            NEO_M68K_SPACE,
            0xef_fffe..=0xef_ffff,
            AccessKind::Write,
            3,
            None,
        ))
        .unwrap();
    let stop = stop_of(debug_field(&mut split, &mut resumed));
    assert_eq!(provenance(&split).records().len(), 6);
    assert_eq!(provenance(&split).records()[5].at, stop.at);
    assert!(
        evidence(&split)
            .records()
            .iter()
            .all(|r| r.part.event.at.edge < split.cut().edge)
    );
    split.clear_rule(rule).unwrap();
    assert_eq!(debug_field(&mut split, &mut resumed), RunOutcome::FrameDone);
    assert_eq!(evidence(&split).records(), evidence(&direct).records());
    assert_eq!(overlays(&split), overlays(&direct));
    assert_eq!(evidence(&split).dropped, evidence(&direct).dropped);
    assert_eq!(provenance(&split).records(), provenance(&direct).records());
    assert_eq!(
        provenance(&split).counters(),
        provenance(&direct).counters()
    );
    assert_eq!(resumed, pcm);
    assert_eq!(
        save(&mut split, StateContext::SameBinary),
        save(&mut direct, StateContext::SameBinary)
    );
}

#[test]
fn sound_release_keeps_only_the_stopped_analysis_snapshot() {
    let mut session = fixture();
    session.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    session.set_ym2610_provenance(true).unwrap();
    let mut pcm = Audio::default();
    assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);
    let snapshot = overlays(&session);
    assert!(!snapshot.images.is_empty());
    session.set_cdl_logging(None).unwrap();
    assert!(session.armed());
    assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);
    session.set_ym2610_provenance(false).unwrap();
    assert!(!session.armed());
    assert_eq!(overlays(&session), snapshot);

    let mut sound_only = fixture();
    sound_only.set_ym2610_provenance(true).unwrap();
    sound_only.set_ym2610_provenance(false).unwrap();
    assert_eq!(
        sound_only.ngcd_ext().unwrap().ngcd_overlays(),
        Err(DebugError::Unavailable)
    );
}

#[test]
fn load_edit_clear_and_disable_break_capture_continuity() {
    let mut session = fixture();
    assert!(!session.armed());
    assert!(matches!(
        session.physical_evidence().unwrap().read(),
        Err(DebugError::Unavailable)
    ));
    let initial = save(&mut session, StateContext::SameBinary);
    arm(&mut session);
    assert_eq!(
        debug_field(&mut session, &mut Audio::default()),
        RunOutcome::FrameDone
    );
    let segment = provenance(&session).segment();
    let previous = overlays(&session);
    assert_eq!(previous.segment, segment);
    assert!(!previous.images.is_empty());
    session
        .load_state(StateContext::SameBinary, StateSource::Bytes(&initial))
        .unwrap();
    assert_ne!(provenance(&session).segment(), segment);
    assert!(provenance(&session).records().is_empty());
    assert!(evidence(&session).records().is_empty());
    assert!(overlays(&session).images.is_empty());
    let segment = provenance(&session).segment();
    session.edit_memory(Z80_RAM, 0x20, &[0x34]).unwrap();
    assert_ne!(provenance(&session).segment(), segment);
    session.transfer_provenance_mut().unwrap().clear().unwrap();
    session
        .transfer_provenance_mut()
        .unwrap()
        .set_config(None)
        .unwrap();
    assert!(!session.armed());
    session.integrity_claim = Some(IntegrityClaim::Verify);
    assert!(session.transfer_provenance_mut().is_none());
    assert!(session.physical_evidence().is_none());
}

#[test]
fn writer_ring_keeps_rolling_after_fetch_overflow_and_withdraws_ties() {
    use super::super::capture::Capture;
    use top_host_api::{
        evidence::{
            CycleRole, CycleStatus, EvidenceKey, EvidencePart, EvidenceRecord, PhysicalEvidence,
            Size,
        },
        provenance::{MAX_PROVENANCE_RECORDS, TransferProvenance},
    };

    let mut capture = Capture::new(Time::ngcd(0));
    capture
        .set_config(Some(ProvenanceConfig::default()))
        .unwrap();
    let write = |capture: &mut Capture, edge, producer| {
        let event = EvidenceKey {
            producer: ProducerId(producer),
            at: Time::ngcd(edge),
            ordinal: 0,
        };
        capture.cycle(
            0,
            &[EvidenceRecord {
                part: EvidencePart { event, byte: 0 },
                logical: if producer == 0 { 0xe0_0021 } else { 0x10 },
                kind: EvidenceKind::Cycle {
                    kind: CycleKind::Write,
                    status: CycleStatus::Ok,
                    role: CycleRole::Data,
                },
                backing: EvidenceBacking::Physical(span(8, 0x10, 1)),
                size: Size::Byte,
                data: 0x55,
            }],
        );
    };
    for edge in 0..40_000 {
        write(&mut capture, edge, 0);
    }
    let mark = capture.mark().unwrap();
    write(&mut capture, 40_000, 1);
    capture.rewind(&mark);
    // The tie straddles the ordinary 128-row pass limit.
    write(&mut capture, 40_000, 0);
    write(&mut capture, 40_000, 1);
    for edge in 40_001..40_128 {
        write(&mut capture, edge, 0);
    }
    capture.finish(Time::ngcd(40_128), true);
    assert!(capture.read().unwrap().dropped > 0);
    let images = capture.overlays().unwrap();
    assert!(images.evicted > 0);
    assert!(images.lost_continuity);
    assert!(images.images.iter().all(|i| i.active.is_empty()));
    assert!(images.images.windows(2).all(|pair| {
        pair[0].generation.digest == pair[1].generation.digest
            && pair[0].generation.occurrence.ordinal < pair[1].generation.occurrence.ordinal
    }));
    let history = capture.view().unwrap();
    assert_eq!(history.counters().total_recorded, 40_129);
    assert_eq!(
        history.counters().evicted,
        40_129 - MAX_PROVENANCE_RECORDS as u64
    );
    assert_eq!(history.counters().dropped, 0);
    let rows = history.records();
    assert_eq!(rows.len(), MAX_PROVENANCE_RECORDS);
    assert_eq!(rows[127].at, rows[128].at);
    assert_eq!(rows[127].producer, ProducerId(0));
    assert_eq!(rows[128].producer, ProducerId(1));
    assert_eq!(rows[128].seq, 40_001);
}

#[derive(Default)]
struct DmaCode(Vec<u16>);

impl DmaCode {
    fn byte(&mut self, slot: u16, value: u16) {
        self.0.extend([0x13fc, value, 0xff, slot]);
    }

    fn word(&mut self, addr: u32, value: u16) {
        let [a, b, c, d] = addr.to_be_bytes();
        self.0.extend([
            0x33fc,
            value,
            u16::from_be_bytes([a, b]),
            u16::from_be_bytes([c, d]),
        ]);
    }

    fn start(&mut self, mode: u16, a1: u32, a2: u32, count: u16) {
        for (addr, value) in [(0xff_0064, a1), (0xff_0068, a2)] {
            let [a, b, c, d] = value.to_be_bytes();
            self.word(addr, u16::from_be_bytes([a, b]));
            self.word(addr + 2, u16::from_be_bytes([c, d]));
        }
        self.word(0xff_0072, count);
        self.word(0xff_007e, mode);
        self.byte(0x61, 0x40);
    }

    fn decoder(&mut self, dac: u16, dbc: u16) {
        self.byte(0x101, 1);
        let [dl, dh] = dac.to_le_bytes();
        let [cl, ch] = dbc.to_le_bytes();
        for value in [2, cl, ch, dl, dh, 0] {
            self.byte(0x103, u16::from(value));
        }
    }

    fn boot(mut self) -> NgcdSession {
        let mut rom = vec![0; SYSTEM_ROM_LEN];
        rom[..8].copy_from_slice(&[0, 0x10, 0xd0, 0, 0, 0xc0, 1, 0]);
        self.0.push(0x60fe);
        for (dst, word) in rom[0x100..].chunks_exact_mut(2).zip(self.0) {
            dst.copy_from_slice(&word.to_be_bytes());
        }
        session_with(
            Firmware::from_normalized(rom.into(), vec![0; ZOOM_ROM_LEN].into()).unwrap(),
            &[],
        )
    }
}

// Single-source list ABI in capture/loader.rs. Enter the ROM through a
// real JSR from program RAM. Both slots trampoline to synthetic handlers.
fn load_fixture(vector: u32, pointer: u32, nested: bool) -> NgcdSession {
    let mut rom = vec![0; SYSTEM_ROM_LEN];
    rom[..8].copy_from_slice(&[0, 0x10, 0xd0, 0, 0, 0xc0, 1, 0]);
    let mut emit = |at: usize, code: &[u16]| {
        for (dst, word) in rom[at..].chunks_exact_mut(2).zip(code) {
            dst.copy_from_slice(&word.to_be_bytes());
        }
    };
    emit(0x100, &[0x4ef9, 0, 0x400]);
    emit(0x552, &[0x4ef9, 0xc0, 0x800]);
    emit(0x564, &[0x4ef9, 0xc0, 0x900]);
    let mut body = DmaCode::default();
    body.word(0x800, 0x5858); // overwrite the requested name before DMA
    body.word(0xff_006c, 0x1234);
    body.start(0xffcd, 0x600, 0, 1);
    body.byte(0x121, 0); // request sprite bus
    body.word(0xe0_0004, 0xabcd);
    if nested {
        body.0.extend([0x207c, 0, 0x820, 0x4eb9, 0xc0, 0x564]);
        body.byte(0x61, 0x40); // inner RTS must not restore the outer name
    }
    body.0.push(0x4e75);
    emit(0x800, &body.0);
    // A nested call needs a separate body without another JSR.
    emit(
        0x900,
        if nested {
            &[0x13fc, 0x40, 0xff, 0x61, 0x4e75]
        } else {
            &body.0
        },
    );
    let mut session = session_with(
        Firmware::from_normalized(rom.into(), vec![0; ZOOM_ROM_LEN].into()).unwrap(),
        &[],
    );
    let mut caller = vec![0x20, 0x7c]; // MOVEA.L #list,A0
    caller.extend(pointer.to_be_bytes());
    caller.extend([0x4e, 0xb9]);
    caller.extend(vector.to_be_bytes());
    let mut direct = DmaCode::default();
    direct.byte(0x61, 0x40);
    direct.word(0xe0_0004, 0x5678);
    direct.0.push(0x60fe);
    caller.extend(direct.0.into_iter().flat_map(u16::to_be_bytes));
    let probe = session.probe().unwrap();
    probe.edit_memory(PROGRAM_RAM, 0x400, &caller).unwrap();
    probe
        .edit_memory(PROGRAM_RAM, 0x800, b"One.PRG\0\0\0\0\0\x06\0\0")
        .unwrap();
    probe
        .edit_memory(PROGRAM_RAM, 0x820, b"TWO.PRG\0\0\0\0\0\x06\0\0")
        .unwrap();
    probe
        .edit_memory(PROGRAM_RAM, 0x840, b"UNTERMINATED.PRG")
        .unwrap();
    session
}

fn load_labels(history: &top_host_api::NgcdOverlays, store: u16) -> Vec<Option<&str>> {
    history
        .images
        .iter()
        .filter(|image| image.span == span(store, if store == 2 { 0x600 } else { 4 }, 2))
        .map(|image| image.label.as_deref())
        .collect()
}

#[test]
fn single_source_bios_loads_freeze_a0_and_leave_direct_writes_unlabeled() {
    for vector in [0xc0_0552, 0xc0_0564] {
        let mut session = load_fixture(vector, 0x800, false);
        arm(&mut session);
        let mut pcm = Audio::default();
        assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);
        let history = overlays(&session);
        for store in [2, 5] {
            assert_eq!(load_labels(&history, store), [Some("One.PRG"), None]);
        }
        assert_eq!(
            history.images.iter().filter(|i| i.label.is_some()).count(),
            2
        );
        assert_eq!(peek(&mut session, PROGRAM_RAM, 0x800, 2), *b"XX");
        assert_observation_left_the_run_alone(session, &pcm, load_fixture(vector, 0x800, false), 1);
    }
}

#[test]
fn invalid_requests_and_mirrored_slots_do_not_name_dma_or_uploads() {
    for (vector, pointer) in [
        (0xc0_0552, 0x840),
        (0xc0_0564, 0x30_0000),
        (0xc0_0552, 0xffff_ffff),
        (0xc8_0552, 0x800),
    ] {
        let mut session = load_fixture(vector, pointer, false);
        arm(&mut session);
        assert_eq!(
            debug_field(&mut session, &mut Audio::default()),
            RunOutcome::FrameDone
        );
        let history = overlays(&session);
        assert_eq!(load_labels(&history, 2), [None, None]);
        assert_eq!(load_labels(&history, 5), [None, None]);
    }
}

#[test]
fn nested_load_supersedes_and_replays_across_entry_dma_and_both_returns() {
    let guest = || load_fixture(0xc0_0552, 0x800, true);
    let mut direct = guest();
    let mut split = guest();
    arm(&mut direct);
    arm(&mut split);
    let mut pcm = Audio::default();
    let mut resumed = Audio::default();
    assert_eq!(debug_field(&mut direct, &mut pcm), RunOutcome::FrameDone);
    let history = overlays(&direct);
    assert_eq!(
        load_labels(&history, 2),
        [Some("One.PRG"), Some("TWO.PRG"), None, None]
    );
    let dma = || {
        access(
            NEO_M68K,
            NEO_M68K_SPACE,
            0xff_0061..=0xff_0061,
            AccessKind::Write,
            1,
            None,
        )
    };
    for (rule, count) in [
        (instruction(NEO_M68K, 0x406), 0),
        (instruction(NEO_M68K, 0xc0_0552), 0),
        (instruction(NEO_M68K, 0xc0_0808), 0),
        (dma(), 1),
        (instruction(NEO_M68K, 0xc0_0564), 1),
        (dma(), 2),
        (dma(), 3),
        (instruction(NEO_M68K, 0x40c), 3),
    ] {
        let id = split.set_rule(rule).unwrap();
        stop_of(debug_field(&mut split, &mut resumed));
        split.clear_rule(id).unwrap();
        assert_eq!(
            load_labels(&overlays(&split), 2),
            load_labels(&history, 2)[..count]
        );
    }
    assert_eq!(debug_field(&mut split, &mut resumed), RunOutcome::FrameDone);
    assert_eq!(overlays(&split), history);
    assert_eq!(split.digests(), direct.digests());
    assert_eq!(pcm, resumed);
}

fn dma_fixture() -> NgcdSession {
    let mut code = DmaCode::default();
    code.word(0x40, 0x1234); // underlying RAM, with ROM vectors still selected
    code.word(0xff_006c, 0xabcd);
    code.start(0xffcd, 0x400, 0, 2);
    // No CPU bus grants. A wrap stays inside the selected bank.
    code.byte(0x1a1, 3);
    code.start(0xfe3d, 0x400, 0xef_fffe, 2);
    code.byte(0x1a1, 0);
    code.byte(0x105, 5);
    code.start(0xe2dd, 0x40, 0xec_0006, 1);
    code.byte(0x105, 1);
    code.byte(0x1a3, 1);
    code.start(0xfe6d, 0x40, 0xef_fffe, 1);
    code.byte(0x1a3, 0);
    code.byte(0x105, 4);
    code.start(0xffdd, 0xee_0020, 0, 2);
    code.0.extend([0x13fc, 0, 0x3a, 0xf]);
    code.start(0xfef5, 0x40_1ffe, 0, 1);
    code.0.extend([0x13fc, 0, 0x3a, 0x1f]);
    code.word(0x400, 0xabcd); // same-value CPU replacement
    code.boot()
}

#[test]
fn dma_matches_the_bus_start_and_committed_banks_and_lanes() {
    let mut session = dma_fixture();
    arm(&mut session);
    session.set_neo_bus(true).unwrap();
    let mut pcm = Audio::default();
    assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);
    let bus = session.neo_bus_view().unwrap();
    assert_eq!(bus.dma.len(), 6);
    let history = provenance(&session);
    let view = evidence(&session);
    let expected = [
        (0, span(2, 0x400, 4), None, 0xcdab),
        (1, span(5, 0x3f_fffe, 2), Some(span(2, 0x400, 2)), 0xcdab),
        (1, span(5, 0x30_0000, 2), Some(span(2, 0x402, 2)), 0xcdab),
        (2, span(7, 3, 2), Some(span(2, 0x40, 2)), 0x12),
        (3, span(6, 0xf_ffff, 1), Some(span(2, 0x41, 1)), 0x34),
        (4, span(8, 0x10, 2), None, 0xcd),
        (5, span(4, 0x3ffe, 2), None, 0x4000),
        (5, span(4, 0x2000, 2), None, 0xfe1f),
    ];
    let rows = history.records();
    assert_eq!(rows.len(), expected.len() + 2);
    for (record, (index, dst, src, data)) in rows[1..].iter().zip(expected) {
        assert_eq!(record.at, bus.dma[index].at);
        assert_eq!(record.producer, ProducerId(2));
        assert_eq!(
            record.kind,
            if src.is_some() {
                TransferKind::DmaCopy
            } else {
                TransferKind::DmaFill
            }
        );
        assert_eq!(record.destination.span, dst);
        assert_eq!(record.source.map(|r| r.span), src);
        let key = record.context.event.unwrap();
        let sample = view.records().iter().find(|r| {
            r.part.event == key && matches!(r.backing, EvidenceBacking::Physical(s) if s.store == dst.store && s.start == dst.start)
        }).unwrap();
        assert_eq!(sample.data, data);
        assert_eq!(Some(sample.logical), record.destination.logical);
        assert_eq!(key.at, record.at);
        assert_eq!(key.producer, record.producer);
    }
    let chain = history.trace_chain(span(5, 0x3f_ffff, 1), None, 4).unwrap();
    assert_eq!(chain.hops.len(), 2);
    assert_eq!(chain.hops[1].record, rows[1]);
    assert_eq!(chain.hops[1].queried, span(2, 0x401, 1));
    assert_eq!(
        history
            .latest_writer(span(2, 0x400, 2), None, None)
            .unwrap(),
        rows.last()
    );
    assert_eq!(
        peek(&mut session, PROGRAM_RAM, 0x400, 4),
        [0xab, 0xcd, 0xab, 0xcd]
    );
    assert_eq!(
        peek(&mut session, AddressSpace(5), 0x30_0000, 2),
        [0xab, 0xcd]
    );
    assert_eq!(peek(&mut session, AddressSpace(7), 3, 2), [0x12, 0x34]);
    assert_eq!(peek(&mut session, AddressSpace(6), 0xf_ffff, 1), [0x34]);
    assert_eq!(peek(&mut session, Z80_RAM, 0x10, 2), [0xcd, 0xcd]);
    assert_eq!(peek(&mut session, PALETTE_RAM, 0x2000, 2), [0x1f, 0xfe]);
    assert_observation_left_the_run_alone(session, &pcm, dma_fixture(), 1);
}

#[test]
fn dma_stop_retains_only_the_committed_start_then_replays_once() {
    let mut direct = dma_fixture();
    let mut split = dma_fixture();
    arm(&mut direct);
    arm(&mut split);
    let mut pcm = Audio::default();
    let mut resumed = Audio::default();
    assert_eq!(debug_field(&mut direct, &mut pcm), RunOutcome::FrameDone);
    let rule = split
        .set_rule(access(
            NEO_M68K,
            NEO_M68K_SPACE,
            0xff_0061..=0xff_0061,
            AccessKind::Write,
            1,
            None,
        ))
        .unwrap();
    let stop = stop_of(debug_field(&mut split, &mut resumed));
    let prefix = provenance(&split);
    let images = overlays(&split);
    let dma = images
        .images
        .iter()
        .find(|i| i.event.producer == ProducerId(2))
        .unwrap();
    assert_eq!(dma.span, span(2, 0x400, 4));
    assert_eq!(dma.bytes, [0xab, 0xcd, 0xab, 0xcd]);
    assert_eq!(dma.writer, Some(TransferKind::DmaFill));
    assert_eq!(
        prefix.records()[1].destination.generation,
        Some(dma.generation.occurrence)
    );
    assert!(
        images
            .images
            .iter()
            .all(|i| i.event.at.edge < split.cut().edge)
    );
    assert_eq!(prefix.records(), &provenance(&direct).records()[..2]);
    assert_eq!(prefix.records()[1].at, stop.at);
    assert!(stop.at.edge < prefix.cut().edge);
    assert!(
        evidence(&split)
            .records()
            .iter()
            .all(|r| r.part.event.at.edge < prefix.cut().edge)
    );
    split.clear_rule(rule).unwrap();
    assert_eq!(debug_field(&mut split, &mut resumed), RunOutcome::FrameDone);
    assert_eq!(split.cut(), direct.cut());
    assert_eq!(split.digests(), direct.digests());
    assert_eq!(resumed, pcm);
    assert_eq!(provenance(&split).records(), provenance(&direct).records());
    assert_eq!(
        provenance(&split).counters(),
        provenance(&direct).counters()
    );
    assert_eq!(evidence(&split).records(), evidence(&direct).records());
    assert_eq!(overlays(&split), overlays(&direct));
    assert_eq!(evidence(&split).dropped, evidence(&direct).dropped);
    let history = overlays(&split);
    for store in [2, 4, 5, 6, 7, 8] {
        assert!(history.images.iter().any(|i| i.span.store == StoreId(store)
            && i.event.producer == ProducerId(2)
            && i.generation.digest.is_some()));
    }
    assert_observation_left_the_run_alone(split, &resumed, dma_fixture(), 1);
}

#[test]
fn decoder_uses_pre_completion_dac_and_clamped_count_and_rejects_empty_starts() {
    let mut code = DmaCode::default();
    code.start(0xffc5, 0x400, 0, 1); // unarmed
    code.start(0xffdd, 0x400, 0, 0);
    code.start(0xdead, 0x400, 0, 1);
    code.byte(0x105, 2);
    code.start(0xffdd, 0xe0_0000, 0, 1); // no upload target
    code.decoder(0xffff, 3);
    code.start(0xffc5, 0x400, 0, 9);
    code.byte(0x105, 5);
    code.decoder(0x1234, 1);
    code.start(0xfc2d, 0xe0_0000, 0, 9);
    code.byte(0x101, 15);
    code.byte(0x103, 0); // decoder reset
    let mut session = code.boot();
    arm(&mut session);
    assert_eq!(
        debug_field(&mut session, &mut Audio::default()),
        RunOutcome::FrameDone
    );
    let history = provenance(&session);
    let rows = history.records();
    assert_eq!(rows.len(), 4);
    for (record, (source, target)) in rows.iter().zip([
        (span(11, 0xffff, 1), span(2, 0x400, 1)),
        (span(11, 0, 3), span(2, 0x401, 3)),
        (span(11, 0x1234, 2), span(7, 0, 2)),
    ]) {
        assert_eq!(record.kind, TransferKind::DmaCopy);
        assert_eq!(record.source.unwrap().span, source);
        assert_eq!(record.destination.span, target);
    }
    assert_eq!(rows[3].kind, TransferKind::DeviceTransfer);
    assert_eq!(rows[3].destination.span, span(11, 0, 0x1_0000));
    assert_eq!(rows[3].destination.logical, None);
}

#[test]
fn one_strided_dma_can_fill_the_entire_writer_ring_at_one_edge() {
    let mut code = DmaCode::default();
    code.byte(0x105, 1);
    code.start(0xfe3d, 0x400, 0xe0_0000, 300);
    let mut session = code.boot();
    arm(&mut session);
    assert_eq!(
        debug_field(&mut session, &mut Audio::default()),
        RunOutcome::FrameDone
    );
    let history = provenance(&session);
    assert_eq!(history.counters().total_recorded, 300);
    assert_eq!(history.counters().evicted, 44);
    assert_eq!(history.counters().dropped, 0);
    assert_eq!(history.records().len(), 256);
    for (seq, row) in (44..300).zip(history.records()) {
        assert_eq!(row.seq, seq);
        assert_eq!(row.at, history.records()[0].at);
        assert_eq!(row.destination.span, span(6, seq, 1));
        assert_eq!(row.source.unwrap().span, span(2, 0x401 + seq * 2, 1));
    }
}

#[test]
fn forward_overlap_preserves_the_intermediate_writer_chain() {
    let mut code = DmaCode::default();
    code.word(0x400, 0x1234);
    code.start(0xfe3d, 0x400, 0x402, 3);
    code.start(0xe2dd, 0x400, 0x500, 1);
    code.word(0x600, 0xabcd);
    code.start(0xf2dd, 0x600, 0x600, 1);
    code.byte(0x105, 4);
    code.start(0xcffd, 0xe0_0020, 0, 1);
    let mut session = code.boot();
    arm(&mut session);
    assert_eq!(
        debug_field(&mut session, &mut Audio::default()),
        RunOutcome::FrameDone
    );
    let history = provenance(&session);
    let chain = history.trace_chain(span(2, 0x407, 1), None, 6).unwrap();
    assert_eq!(chain.hops.len(), 4);
    assert_eq!(chain.hops[3].queried, span(2, 0x401, 1));
    for (offset, origin) in [(0, 1), (1, 0), (2, 0), (3, 1)] {
        let chain = history
            .trace_chain(span(2, 0x500 + offset, 1), None, 3)
            .unwrap();
        assert_eq!(chain.hops[1].queried, span(2, 0x400 + origin, 1));
    }
    for (offset, origin) in [(0, 1), (1, 0), (2, 0), (3, 1)] {
        let chain = history
            .trace_chain(span(2, 0x600 + offset, 1), None, 3)
            .unwrap();
        assert_eq!(chain.hops.len(), 2);
        assert_eq!(chain.hops[1].record.kind, TransferKind::CpuWrite);
        assert_eq!(chain.hops[1].queried, span(2, 0x600 + origin, 1));
    }
    let bytes = history.records().last().unwrap();
    assert_eq!(bytes.kind, TransferKind::DmaFill);
    assert_eq!(bytes.destination.span, span(8, 0x10, 4));
    assert_eq!(peek(&mut session, Z80_RAM, 0x10, 4), [0, 0xe0, 0, 0x20]);
    assert_eq!(
        peek(&mut session, PROGRAM_RAM, 0x500, 4),
        [0x34, 0x12, 0x12, 0x34]
    );
}

#[test]
fn wrapped_sector_and_dma_are_withdrawn_together_at_the_cut() {
    use super::super::capture::Capture;
    use top_host_api::{
        evidence::{
            CycleRole, CycleStatus, EvidenceKey, EvidencePart, EvidenceRecord, PhysicalEvidence,
            Size,
        },
        provenance::TransferProvenance,
    };
    let mut capture = Capture::new(Time::ngcd(0));
    capture
        .set_config(Some(ProvenanceConfig::default()))
        .unwrap();
    let publish = |capture: &mut Capture, lba| {
        capture.buffer(Time::ngcd(10), Some((0, Some(lba))));
        let event = EvidenceKey {
            producer: ProducerId(2),
            at: Time::ngcd(11),
            ordinal: 0,
        };
        capture.sample(
            0,
            &[EvidenceRecord {
                part: EvidencePart { event, byte: 0 },
                logical: 0x400,
                kind: EvidenceKind::Cycle {
                    kind: CycleKind::Write,
                    status: CycleStatus::Ok,
                    role: CycleRole::Data,
                },
                backing: EvidenceBacking::Physical(span(2, 0x400, 2)),
                size: Size::Word,
                data: 0x3412,
            }],
            &[Some((span(11, 4, 2), 4))],
            0,
            false,
        );
    };
    let mark = capture.mark().unwrap();
    publish(&mut capture, 99);
    capture.rewind(&mark);
    capture.finish(Time::ngcd(10), true);
    assert!(capture.view().unwrap().records().is_empty());
    assert!(capture.read().unwrap().records().is_empty());
    publish(&mut capture, 7);
    capture.finish(Time::ngcd(12), true);
    let view = capture.view().unwrap();
    assert_eq!(view.records().len(), 3);
    assert_eq!(view.records()[0].destination.span, span(11, 0xfff4, 12));
    let chain = view.trace_chain(span(2, 0x401, 1), None, 3).unwrap();
    assert_eq!(chain.hops.len(), 2);
    let sector = chain.hops[1];
    assert_eq!(sector.record.kind, TransferKind::DeviceTransfer);
    assert_eq!(sector.queried, span(11, 5, 1));
    assert_eq!(sector.record.destination.logical, Some(7 * 2352 + 12));
    assert_eq!(capture.read().unwrap().records()[0].part.event.ordinal, 0);
}

#[test]
fn palette_lap_keeps_the_final_bank_and_reports_the_overwritten_prefix() {
    let mut code = DmaCode::default();
    code.word(0xff_006c, 0x5678);
    code.start(0xffcd, 0x40_0000, 0, 4097);
    let mut session = code.boot();
    arm(&mut session);
    assert_eq!(
        debug_field(&mut session, &mut Audio::default()),
        RunOutcome::FrameDone
    );
    let history = provenance(&session);
    assert_eq!(history.counters().dropped, 1);
    assert_eq!(history.records().len(), 2);
    assert_eq!(history.records()[0].destination.span, span(4, 2, 8190));
    assert_eq!(history.records()[1].destination.span, span(4, 0, 2));
}

#[test]
fn skipped_program_write_blocks_only_the_overwritten_source() {
    use top_host_api::provenance::ChainStopReason;

    let mut code = DmaCode::default();
    code.word(0x400, 0x1234);
    code.word(0x402, 0x5678);
    code.word(0x8_0000, 0xabcd);
    // One word beyond a full Program lap. The skipped first iteration
    // replaced $80000 before a later iteration read it into $FFC00.
    code.word(0xff_0070, 0x10);
    code.start(0xfe3d, 0x400, 0x8_0000, 1);
    let mut session = code.boot();
    arm(&mut session);
    assert_eq!(
        debug_field(&mut session, &mut Audio::default()),
        RunOutcome::FrameDone
    );
    assert_eq!(
        peek(&mut session, PROGRAM_RAM, 0xf_fc00, 4),
        [0x12, 0x34, 0x56, 0x78]
    );

    let images = overlays(&session);
    assert!(images.lost_continuity);
    assert!(
        images
            .images
            .iter()
            .all(|i| i.event.producer != ProducerId(2))
    );
    let history = provenance(&session);
    assert_eq!(history.counters().dropped, 1);
    assert_eq!(history.counters().evicted, 0);
    let lost = history.trace_chain(span(2, 0xf_fc00, 2), None, 4).unwrap();
    assert_eq!(lost.stop, ChainStopReason::TruncatedByLoss);
    assert_eq!(lost.hops.len(), 1);
    assert_eq!(
        lost.hops[0].record.source.unwrap().span,
        span(2, 0x8_0000, 2)
    );

    // The following word came from a surviving iteration. Follow that
    // writer back to its CPU source even though the same start lost data.
    let known = history.trace_chain(span(2, 0xf_fc02, 2), None, 4).unwrap();
    assert_eq!(known.hops.len(), 3);
    assert_eq!(known.hops[1].queried, span(2, 0x8_0002, 2));
    assert_eq!(known.hops[2].queried, span(2, 0x402, 2));
    assert_eq!(known.hops[2].record.kind, TransferKind::CpuWrite);
}

#[test]
fn queued_opcode_selects_the_sampled_generation_after_replacement_and_replay() {
    use super::super::capture::Capture;
    use top_core::observe::DecodeEvent;
    use top_host_api::{
        evidence::{CycleRole, CycleStatus, EvidenceKey, EvidencePart, EvidenceRecord, Size},
        provenance::TransferProvenance,
    };
    let mut capture = Capture::new(Time::ngcd(0));
    capture
        .set_config(Some(ProvenanceConfig::default()))
        .unwrap();
    let cycle = |edge, kind, address, data| EvidenceRecord {
        part: EvidencePart {
            event: EvidenceKey {
                producer: ProducerId(0),
                at: Time::ngcd(edge),
                ordinal: 0,
            },
            byte: 0,
        },
        logical: address,
        kind: EvidenceKind::Cycle {
            kind,
            status: CycleStatus::Ok,
            role: if kind == CycleKind::Fetch {
                CycleRole::Opcode
            } else {
                CycleRole::Data
            },
        },
        backing: EvidenceBacking::Physical(span(2, address, 2)),
        size: Size::Word,
        data,
    };
    capture.cycle(0, &[cycle(1, CycleKind::Fetch, 0x400, 0x0170)]);
    capture.cycle(1, &[cycle(2, CycleKind::Fetch, 0x402, 0x754e)]);
    capture.finish(Time::ngcd(3), true);
    let initial = capture.overlays().unwrap();
    let first = initial.images[0].generation;
    let mark = capture.mark().unwrap();
    let replace = |capture: &mut Capture, value| {
        capture.cycle(2, &[cycle(3, CycleKind::Write, 0x400, value)]);
        capture.probe(&top_core::ProbeEvent::Insn {
            master: 0,
            pc: 0x400,
            at: 4,
        });
        capture.decode(
            Time::ngcd(4),
            DecodeEvent::M68kWord {
                address: 0x400,
                word: 0x7001,
            },
        );
    };
    replace(&mut capture, 0x0370);
    capture.rewind(&mark);
    assert_eq!(capture.overlays().unwrap(), initial);
    replace(&mut capture, 0x0270);
    capture.finish(Time::ngcd(5), true);
    let images = capture.overlays().unwrap();
    assert_eq!(images.images.len(), 3);
    assert!(images.images[0].active.is_empty());
    assert_eq!(images.images[2].bytes, [0x70, 2]);
    assert_eq!(images.images[2].generation.occurrence.ordinal, 3);
    assert_ne!(images.images[2].generation.digest, first.digest);
    let frozen = capture.freeze(CdlConfig::default(), &[], 0).unwrap();
    assert_eq!(
        frozen.origins.last().unwrap().generation,
        Some(first.occurrence.ordinal)
    );
    assert_eq!(frozen.origins.last().unwrap().mapping_revision, Some(1));
    let access = frozen.access;
    capture.clear().unwrap();
    assert_eq!(access.strong_count(), 0);
    capture.cycle(3, &[cycle(5, CycleKind::Write, 0x400, 0x0170)]);
    capture.finish(Time::ngcd(6), true);
    let after = capture.overlays().unwrap();
    assert_ne!(after.segment, initial.segment);
    assert!(after.images[0].generation.occurrence.ordinal > 3);
    assert_eq!(after.images[0].generation.digest, first.digest);
}

fn video_guest() -> NgcdSession {
    let mut code = DmaCode::default();
    code.word(0x3c_0004, 0xfffe); // -2, within the high zone
    code.word(0x3c_0000, 0x8502);
    code.word(0x3c_0002, 0xabcd);
    code.word(0x3c_0002, 0x1234);
    code.word(0x400, 0x4567);
    code.0.extend([0x13fc, 0, 0x3a, 0xf]);
    code.start(0xe2dd, 0x400, 0x40_1ffe, 1); // swapped then straight, across the wrap
    code.0.extend([0x13fc, 0, 0x3a, 0x1f]);
    code.0.extend([0x13fc, 0x90, 0x40, 1]); // bank zero, replicated
    code.boot()
}

fn video_history(session: &NgcdSession) -> top_host_api::NeoGeoVideoPage {
    session
        .neogeo_ext()
        .unwrap()
        .lspc_writes(&top_host_api::NeoGeoVideoQuery {
            region: None,
            bank: None,
            indices: 0..0x8800,
            offset: 0,
            limit: 32,
        })
        .unwrap()
}

#[test]
fn video_writers_survive_only_retained_vram_and_dma_effects() {
    let mut direct = video_guest();
    let mut split = video_guest();
    let initial = save(&mut split, StateContext::SameBinary);
    for session in [&mut direct, &mut split] {
        session.set_last_writer_tracking(true).unwrap();
    }
    let mut pcm = Audio::default();
    let mut resumed = Audio::default();
    assert_eq!(debug_field(&mut direct, &mut pcm), RunOutcome::FrameDone);
    let history = video_history(&direct);
    assert_eq!((history.matched, history.dropped), (5, 0));
    let rows = &history.writes;
    assert_eq!((rows[0].index, rows[1].index), (0x8502, 0x8500));
    assert_eq!(rows[1].producer.unwrap().pc, 0xc0_0118);
    assert_eq!((rows[2].index, rows[2].value), (4095, 0x6745));
    assert_eq!((rows[3].index, rows[3].value), (0, 0x4567));
    assert_eq!((rows[2].bank, rows[3].bank), (Some(1), Some(1)));
    assert_eq!((rows[2].dma_beat, rows[3].dma_beat), (Some(0), Some(1)));
    assert_eq!(rows[2].at, rows[3].at);
    assert_eq!((rows[4].bank, rows[4].value), (Some(0), 0x9090));
    assert!(
        rows.iter()
            .all(|row| row.producer.unwrap().mapping.is_some())
    );

    arm(&mut split); // concurrent provenance must not double-publish the DMA
    for (address, lanes, count) in [(0x3c_0002, 3, 1), (0xff_0061, 1, 4)] {
        let rule = split
            .set_rule(access(
                NEO_M68K,
                NEO_M68K_SPACE,
                address..=address,
                AccessKind::Write,
                lanes,
                None,
            ))
            .unwrap();
        let stop = stop_of(debug_field(&mut split, &mut resumed));
        let prefix = video_history(&split);
        assert_eq!(prefix.writes, rows[..count]);
        assert_eq!(prefix.writes[count - 1].at, stop.at);
        assert!(stop.at.edge < prefix.cut.edge);
        split.clear_rule(rule).unwrap();
    }
    assert_eq!(debug_field(&mut split, &mut resumed), RunOutcome::FrameDone);
    assert_eq!(video_history(&split), history);
    assert_eq!(split.digests(), direct.digests());
    assert_eq!(resumed, pcm);
    let LastWriter::Covered { write, .. } = split.last_writer(PALETTE_RAM, 0x2001).unwrap() else {
        panic!("wrapped palette word");
    };
    assert_eq!(write.origin, WriterOrigin::Dma { beat: 1 });
    assert_eq!(write.value, 0x67);
    assert_eq!(
        split.neogeo_ext().unwrap().neogeo_writer_pc(write).unwrap(),
        rows[3].producer
    );
    assert_observation_left_the_run_alone(direct, &pcm, video_guest(), 1);
    split
        .load_state(StateContext::SameBinary, StateSource::Bytes(&initial))
        .unwrap();
    assert_eq!(
        split.last_writer(PALETTE_RAM, 0x2001),
        Err(DebugError::Unavailable)
    );
}

#[test]
fn palette_dma_reports_the_overwritten_prefix_and_keeps_final_beat_numbers() {
    let mut code = DmaCode::default();
    code.word(0xff_006c, 0xcafe);
    code.start(0xffcd, 0x40_0000, 0, 4097);
    let mut session = code.boot();
    session.set_last_writer_tracking(true).unwrap();
    assert_eq!(
        debug_field(&mut session, &mut Audio::default()),
        RunOutcome::FrameDone
    );
    let page = video_history(&session);
    assert_eq!((page.matched, page.dropped), (4096, 1));
    assert_eq!(
        (page.writes[0].index, page.writes[0].dma_beat),
        (1, Some(1))
    );
    let LastWriter::Covered { write, .. } = session.last_writer(PALETTE_RAM, 0).unwrap() else {
        panic!("final lap missing");
    };
    assert_eq!(write.origin, WriterOrigin::Dma { beat: 4096 });
    assert_eq!(write.value, 0xca);
}

fn indirect_dma_guest() -> NgcdSession {
    let mut code = DmaCode::default();
    code.0.extend([0x41f9, 0, 0x420]); // LEA $420,A0
    code.word(0x420, 0x4e75); // RTS
    code.word(0x400, 0x4ed0); // JMP (A0)
    code.0.extend([0x4eb9, 0, 0x400]);
    code.word(0xff_006c, 0x4ed0); // reinstall identical code via DMA
    code.start(0xffcd, 0x400, 0, 1);
    code.0.extend([0x4eb9, 0, 0x400, 0x4e72, 0x2700]);
    code.boot()
}

#[test]
fn dma_reload_splits_edges_even_when_both_opcodes_are_identical() {
    use top_host_api::{NeoGeoProbeExt, evidence::EdgeKind};
    let mut direct = indirect_dma_guest();
    let mut split = indirect_dma_guest();
    for session in [&mut direct, &mut split] {
        arm(session);
        session.neogeo_start_edges(CdlConfig::default()).unwrap();
    }
    let mut pcm = Audio::default();
    let mut resumed = Audio::default();
    assert_eq!(debug_field(&mut direct, &mut pcm), RunOutcome::FrameDone);
    let edges = direct.neogeo_edges().unwrap().unwrap().edges;
    let jumps: Vec<_> = edges
        .iter()
        .filter(|e| e.key.kind == EdgeKind::Jump)
        .collect();
    assert_eq!(jumps.len(), 2);
    let history = overlays(&direct);
    let installs: Vec<_> = history
        .images
        .iter()
        .filter(|i| i.span == span(2, 0x400, 2))
        .collect();
    assert_eq!(installs.len(), 2);
    assert_eq!(installs[1].writer, Some(TransferKind::DmaFill));
    for (edge, image) in jumps.iter().zip(installs) {
        assert_eq!(edge.count, 1);
        assert_eq!(
            edge.key.origin.scope().occurrence(),
            image.generation.occurrence
        );
        assert_eq!(edge.key.origin.physical_offset(), 0x400);
        assert_eq!(edge.key.destination.physical_offset(), 0x420);
    }
    assert_eq!(jumps[0].key.destination, jumps[1].key.destination);
    for pc in [0x400, 0x420, 0x400, 0x420] {
        split
            .step(StepUnit::RunTo {
                master: NEO_M68K,
                pc,
            })
            .unwrap();
        let hit = stop_of(debug_field(&mut split, &mut resumed));
        let cut = split.cut().edge;
        assert_eq!(cut, hit.at.edge + u64::from(!hit.pending));
        let expected: Vec<_> = edges
            .iter()
            .copied()
            .filter(|e| e.last.edge < cut)
            .collect();
        assert_eq!(split.neogeo_edges().unwrap().unwrap().edges, expected);
    }
    assert_eq!(debug_field(&mut split, &mut resumed), RunOutcome::FrameDone);
    assert_eq!(split.neogeo_edges().unwrap().unwrap().edges, edges);
    assert_eq!(overlays(&split), history);
    assert_eq!(resumed, pcm);
    assert_eq!(split.digests(), direct.digests());
    split.clear_cdl().unwrap();
    assert!(split.neogeo_edges().unwrap().unwrap().edges.is_empty());
}

#[test]
fn starting_provenance_during_edge_capture_qualifies_new_ram_targets() {
    use top_host_api::{NeoGeoProbeExt, evidence::EdgeKind};
    let mut session = indirect_dma_guest();
    session.neogeo_start_edges(CdlConfig::default()).unwrap();
    arm(&mut session);
    assert_eq!(
        debug_field(&mut session, &mut Audio::default()),
        RunOutcome::FrameDone
    );
    let history = overlays(&session);
    let edges = session.neogeo_edges().unwrap().unwrap().edges;
    let jump = edges.iter().find(|e| e.key.kind == EdgeKind::Jump).unwrap();
    let id = jump.key.origin.scope().occurrence();
    assert_eq!(id.segment, history.segment);
    assert!(history.images.iter().any(|i| i.generation.occurrence == id));
    session.transfer_provenance_mut().unwrap().clear().unwrap();
    assert_eq!(session.neogeo_edges().unwrap().unwrap().edges, edges);
    let after = overlays(&session);
    assert!(after.segment > history.segment);
    assert_eq!(after.images, history.images);
}

#[test]
fn cdl_and_provenance_have_independent_lifetimes() {
    let mut session = video_guest();
    session.set_last_writer_tracking(true).unwrap();
    arm(&mut session);
    let mut audio = Audio::default();
    assert_eq!(debug_field(&mut session, &mut audio), RunOutcome::FrameDone);
    let rows = provenance(&session).records().to_vec();
    let video = video_history(&session);
    assert!(!rows.is_empty());
    session.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    assert_eq!(provenance(&session).records(), rows);
    session.clear_cdl().unwrap();
    assert_eq!(provenance(&session).records(), rows);
    assert_eq!(video_history(&session), video);
    assert_eq!(debug_field(&mut session, &mut audio), RunOutcome::FrameDone);
    let freeze = |session: &NgcdSession| {
        session
            .physical_evidence()
            .unwrap()
            .freeze()
            .unwrap()
            .view
            .records()
            .to_vec()
    };
    let before = freeze(&session);
    assert!(!before.is_empty());
    session.transfer_provenance_mut().unwrap().clear().unwrap();
    assert!(provenance(&session).records().is_empty());
    assert_eq!(freeze(&session), before);
    session
        .transfer_provenance_mut()
        .unwrap()
        .set_config(None)
        .unwrap();
    assert_eq!(freeze(&session), before);
    assert_eq!(video_history(&session).writes, video.writes);
}

fn pixel_guest() -> NgcdSession {
    let mut code = DmaCode::default();
    code.byte(0x119, 1);
    // Write SCB1 through a program RAM subroutine. Its opcode has a
    // different installation from the immediate and the return.
    for (addr, word) in [
        (0x400, 0x33fc),
        (0x402, 0),
        (0x404, 0x3c),
        (0x406, 2),
        (0x408, 0x4e75),
    ] {
        code.word(addr, word);
    }
    code.word(0x3c_0000, 0x40);
    code.0.extend([0x4eb9, 0, 0x400]);
    for (address, value) in [
        (0x41, 0x0100),
        (0x8001, 0x0fff),
        (0x8201, 0xf801),
        (0x8401, 0),
        (0x7042, 0x2001),
    ] {
        code.word(0x3c_0000, address);
        code.word(0x3c_0002, value);
    }
    // Pen 15 at X=0, pen 2 at X=16. The low lane of the narrow
    // FIX aperture at $E00060 supplies tile 1 byte 16.
    code.word(0xff_006c, 0xffff);
    code.start(0xffcd, 0xe0_0040, 0, 2);
    code.byte(0x105, 5);
    code.word(0xff_006c, 2);
    code.start(0xffcd, 0xe0_0060, 0, 1);
    code.word(0xff_006c, 0x1234);
    code.start(0xffcd, 0x40_003e, 0, 1);
    code.word(0x40_0044, 0xabcd);
    // MULU.W #$FFFF,D0 burns enough clocks for line zero to publish,
    // leaving ample space in the evidence prefix for the replacements.
    for _ in 0..600 {
        code.0.extend([0xc0fc, 0xffff]);
    }
    code.byte(0x105, 0);
    code.word(0xff_006c, 0xffff);
    code.start(0xffcd, 0xe0_0040, 0, 2);
    code.word(0x40_003e, 0x5678);
    code.word(0x3c_0000, 0x40);
    code.word(0x3c_0002, 0);
    code.boot()
}

fn historical(session: &NgcdSession, x: usize) -> top_host_api::LspcHistory {
    session.lspc_ext().unwrap().lspc_history(x, 0).unwrap()
}

#[test]
fn clearing_cdl_preserves_preloaded_program_ram_for_later_pixel_writers() {
    let mut session = pixel_guest();
    arm(&mut session);
    session.set_last_writer_tracking(true).unwrap();
    session.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    // Stop after installing the subroutine, before the JSR fetches it.
    let rule = session
        .set_rule(access(
            NEO_M68K,
            NEO_M68K_SPACE,
            0x3c_0000..=0x3c_0000,
            AccessKind::Write,
            3,
            Some(0x40),
        ))
        .unwrap();
    let mut audio = Audio::default();
    let _ = stop_of(debug_field(&mut session, &mut audio));
    let installed = provenance(&session).records()[0].destination;
    assert_eq!(installed.span, span(2, 0x400, 2));
    session.clear_cdl().unwrap();
    session.transfer_provenance_mut().unwrap().clear().unwrap();
    session.clear_rule(rule).unwrap();
    assert_eq!(debug_field(&mut session, &mut audio), RunOutcome::FrameDone);
    let pixel = historical(&session, 0).pixel.unwrap();
    let writer = &pixel.vram[0].writers[0];
    assert_eq!(writer.write.producer.unwrap().pc, 0x400);
    let scope = writer.opcode.unwrap().scope;
    assert_eq!(scope.logical(), 0x400..0x402);
    assert_eq!(scope.occurrence(), installed.generation.unwrap());
}

#[test]
fn published_pixels_keep_their_program_sprite_fix_and_palette_installations() {
    use top_host_api::LspcLayer;
    let mut direct = pixel_guest();
    let mut split = pixel_guest();
    for session in [&mut direct, &mut split] {
        arm(session);
        session.set_last_writer_tracking(true).unwrap();
    }
    let mut audio = Audio::default();
    assert_eq!(debug_field(&mut direct, &mut audio), RunOutcome::FrameDone);
    let first = historical(&direct, 0);
    let pixel = first.pixel.as_ref().unwrap();
    assert!(matches!(pixel.layer, LspcLayer::Sprite(_)));
    assert!(pixel.preparation.unwrap().edge < pixel.published.edge);
    assert_eq!((pixel.palette.index, pixel.palette.word), (31, 0x1234));
    let scb = &pixel.vram[0].writers[0];
    assert_eq!(scb.write.producer.unwrap().pc, 0x400);
    let opcode = scb.opcode.unwrap().scope;
    assert_eq!(opcode.plane().store, StoreId(2));
    assert_eq!(
        opcode.occurrence(),
        provenance(&direct).records()[0]
            .destination
            .generation
            .unwrap()
    );
    let receipt = first.cd.as_ref().unwrap();
    assert_eq!(receipt.graphics.len(), 4);
    let original = receipt.graphics[0].generation.unwrap();
    for plane in &receipt.graphics {
        assert_eq!(plane.store, StoreId(5));
        assert_eq!(plane.generation, Some(original));
        assert_eq!(plane.transfer.unwrap().kind, TransferKind::DmaFill);
    }
    let dma = receipt.palette[0].transfer.unwrap();
    assert_eq!(dma.producer, ProducerId(2));
    assert_eq!(dma.at, pixel.palette.writers[0].write.at);
    assert_eq!(pixel.palette.writers[0].write.dma_beat, Some(0));
    assert!(receipt.palette[0].generation.is_some());
    let fix = historical(&direct, 16);
    let map = fix.pixel.as_ref().unwrap();
    assert!(matches!(map.layer, LspcLayer::Fix(..)));
    assert_eq!(map.vram[0].index, 0x7042);
    assert_eq!(map.palette.word, 0xabcd);
    let byte = &fix.cd.as_ref().unwrap().graphics[0];
    assert_eq!((byte.store, byte.offset), (StoreId(7), 48));
    assert_eq!(byte.transfer.unwrap().kind, TransferKind::DmaFill);
    assert!(byte.generation.is_some());

    let rule = split
        .set_rule(access(
            NEO_M68K,
            NEO_M68K_SPACE,
            0x40_003e..=0x40_003e,
            AccessKind::Write,
            3,
            Some(0x5678),
        ))
        .unwrap();
    let mut resumed = Audio::default();
    let _ = stop_of(debug_field(&mut split, &mut resumed));
    assert_eq!(historical(&split, 0).pixel, first.pixel);
    split.clear_rule(rule).unwrap();
    assert_eq!(debug_field(&mut split, &mut resumed), RunOutcome::FrameDone);
    assert_eq!(historical(&split, 0), first);
    assert_eq!(historical(&split, 16), fix);
    assert_eq!(audio, resumed);
    assert_eq!(direct.digests(), split.digests());

    assert_eq!(debug_field(&mut direct, &mut audio), RunOutcome::FrameDone);
    let next = historical(&direct, 0);
    assert_eq!(next.pixel.unwrap().palette.word, 0x5678);
    assert!(next.cd.unwrap().graphics[0].generation.unwrap().ordinal > original.ordinal);
}

#[test]
fn evicted_transfers_cannot_be_substituted_with_later_uploads() {
    let mut session = pixel_guest();
    session.set_last_writer_tracking(true).unwrap();
    session
        .transfer_provenance_mut()
        .unwrap()
        .set_config(Some(ProvenanceConfig { capacity: 2 }))
        .unwrap();
    assert_eq!(
        debug_field(&mut session, &mut Audio::default()),
        RunOutcome::FrameDone
    );
    let cd = historical(&session, 0).cd.unwrap();
    assert!(cd.provenance.unwrap().evicted > 0);
    let images = overlays(&session);
    for lane in cd.graphics.iter().chain(&cd.palette) {
        assert!(lane.transfer.is_none());
        let first = images
            .images
            .iter()
            .find(|image| {
                image.span.store == lane.store
                    && (image.span.start..image.span.end).contains(&lane.offset)
            })
            .unwrap();
        assert!(first.active.is_empty());
        assert_eq!(lane.generation, Some(first.generation.occurrence));
    }
}
