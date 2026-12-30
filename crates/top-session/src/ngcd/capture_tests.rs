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
    session
        .load_state(StateContext::SameBinary, StateSource::Bytes(&initial))
        .unwrap();
    assert_ne!(provenance(&session).segment(), segment);
    assert!(provenance(&session).records().is_empty());
    assert!(evidence(&session).records().is_empty());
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
    // Put the tie across the recorder's 128-row pass boundary.
    write(&mut capture, 40_000, 0);
    write(&mut capture, 40_000, 1);
    for edge in 40_001..40_128 {
        write(&mut capture, edge, 0);
    }
    capture.finish(Time::ngcd(40_128), true);
    assert!(capture.read().unwrap().dropped > 0);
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
