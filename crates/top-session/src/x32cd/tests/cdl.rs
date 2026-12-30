// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{M68K, SH_MASTER, SH_SLAVE, SUB_68K, WORD_RAM_SPACE, X32CD_PROFILE_KEY, Z80};
use top_host_api::{
    CdlConfig, CdlFlags as F, MdProbeExt, MdWordView, Rule, RuleSelector, SourceId, StepUnit,
    StopReason,
    evidence::{EvidenceBacking, EvidenceKind, EvidenceView, ProducerId, StoreId},
};

#[path = "../../../tests/support/x32cd_cdl.rs"]
pub(super) mod fixture;

type Session = NativeSession<S32xCd>;

fn tower() -> Session {
    let mut settings = MdSettings::default();
    settings.add_x32cd_options();
    settings.select(X32CD_PROFILE_KEY, "exact").unwrap();
    settings
        .load_x32cd_disc(fixture::firmware(), Vec::new(), None, NonZeroU64::MIN)
        .unwrap()
}

fn start(session: &mut Session) {
    session
        .set_cdl_logging(Some(CdlConfig {
            cpus: session.trace_cpus(),
        }))
        .unwrap();
}

fn view(session: &Session) -> EvidenceView<'_> {
    session.physical_evidence().unwrap().read().unwrap()
}

fn flags(session: &Session, cpu: u16, store: u16, offset: u64) -> F {
    let mut out = [F::NONE];
    session
        .md_cartridge_cdl(StoreId(store), Some(ProducerId(cpu)), offset, &mut out)
        .unwrap();
    out[0]
}

fn stop(session: &mut Session, source: SourceId, pc: u32) -> StopReason {
    let id = session
        .set_rule(Rule {
            source,
            selector: RuleSelector::Instruction { pc },
        })
        .unwrap();
    let HostOutcome::Stopped(reason) = debug_frame(session) else {
        panic!("missed {source:?} at {pc:x}")
    };
    assert_eq!(reason.stops[0].rule_id, id);
    session.clear_rule(id).unwrap();
    reason
}

#[test]
fn five_cpus_share_one_physical_dictionary() {
    let mut s = tower();
    start(&mut s);
    stop(&mut s, M68K, 0xff_0002);
    let cut = s.physical_evidence().unwrap().freeze().unwrap();
    let stores: Vec<_> = cut.view.stores().iter().map(|store| store.id.0).collect();
    assert_eq!(
        stores,
        [3, 4, 9, 10, 11, 12, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23]
    );
    assert_eq!(cut.images.len(), stores.len());
    assert_eq!(cut.view.producers().len(), 7);
    for (id, source, store) in [
        (1, M68K, 9),
        (2, Z80, 4),
        (3, SUB_68K, 10),
        (6, SH_MASTER, 20),
        (7, SH_SLAVE, 21),
    ] {
        assert_eq!(cut.view.producers()[id - 1].source, Some(source));
        assert!(cut.view.records().iter().any(|r| usize::from(r.part.event.producer.0) == id
            && matches!(r.kind, EvidenceKind::Instruction { fetch: Some(_) })
            && matches!(r.backing, EvidenceBacking::Physical(span) if span.store == StoreId(store))), "missing {source:?} execution");
    }
    for (id, store, offset) in [
        (2, 4, 0x1000),
        (6, 15, 0x100),
        (7, 15, 0x200),
        (6, 22, 0x40),
        (7, 23, 0x40),
    ] {
        let f = flags(&s, id, store, offset);
        assert!(
            f.contains(F::DATA_READ | F::DATA_WRITE),
            "{id} {store} {offset:x} {f:?}"
        );
    }
    assert!(flags(&s, 1, 3, 0).contains(F::CODE | F::DATA_WRITE));
    assert!(flags(&s, 1, 14, 0x1000).contains(F::DATA_WRITE));
    assert!(flags(&s, 1, 14, 0x200).contains(F::CODE | F::DATA_WRITE));
    assert!(flags(&s, 3, 14, 0x200).contains(F::DATA_READ));
    assert!(flags(&s, 1, 14, 0x202).contains(F::DATA_READ));
    let [Some(hi), Some(lo)] = s.md_word_writers(WORD_RAM_SPACE, 0x202).unwrap() else {
        panic!("missing dot")
    };
    assert_eq!(
        (hi.view, lo.view, lo.mask, lo.bank),
        (MdWordView::Packed, MdWordView::Dot, 15, Some(1))
    );
    assert_eq!(lo.write.source, SUB_68K);
    let cell = s.md_word_writers(WORD_RAM_SPACE, 0x200).unwrap()[0].unwrap();
    assert_eq!(
        (cell.write.source, cell.view, cell.bank),
        (M68K, MdWordView::Cell, Some(0))
    );
    let (_, origin) = cut
        .view
        .records()
        .iter()
        .zip(cut.origins)
        .find(|(r, _)| r.logical == 0x22_0004 && matches!(r.kind, EvidenceKind::Instruction { .. }))
        .unwrap();
    assert!(origin.generation.is_some());
    assert_eq!(origin.mapping_revision, None);
}

#[test]
fn overlays_share_physical_word_ram_and_keep_both_sh_arrays_separate() {
    let mut s = tower();
    start(&mut s);
    stop(&mut s, M68K, 0xff_0002);
    let history = s.md_overlays().unwrap();
    for store in [3, 4, 10, 14, 15, 22, 23] {
        assert!(
            history
                .images
                .iter()
                .any(|i| i.span.store == StoreId(store)),
            "missing store {store}"
        );
    }
    let packed: Vec<_> = history
        .images
        .iter()
        .filter(|i| i.span.store == StoreId(14) && i.span.start == 0x202)
        .collect();
    assert_eq!(packed[0].bytes, [0xa0, 0]);
    assert_eq!(packed[1].bytes, [0xab]);
    assert_ne!(packed[0].generation, packed[1].generation);
    assert_eq!(packed[0].active[0].start, 0x203);
}

fn check_prefix(reference: &Session, split: &Session, reason: &StopReason) {
    let rows = view(reference).records();
    let end = rows.partition_point(|r| split.system.debug_cmp(r.part.event.at, reason.cut).is_lt());
    let actual = view(split).records();
    let mismatch = actual.iter().zip(rows).position(|(a, b)| a != b);
    if let Some(i) = mismatch {
        assert_eq!(actual[i], rows[i], "row {i} at {:?}", reason.cut);
    }
    assert_eq!(actual.len(), end, "prefix at {:?}", reason.cut);
    let hit = &reason.stops[0];
    if matches!(
        hit.detail,
        top_host_api::StopDetail::Instruction { .. } | top_host_api::StopDetail::Access { .. }
    ) {
        let expected = if hit.pending {
            hit.at
        } else {
            let mut successor = split.system.debug_md_time(hit.at);
            if split.system.debug_same_instant(hit.at, successor) {
                successor.edge += 1;
            }
            successor
        };
        assert_eq!(reason.cut, expected);
    }
}

fn check_cell_write(reference: &Session, split: &mut Session) {
    use top_host_api::{AccessKind, AccessPhase, AccessSpace, RuleAction};

    let id = split
        .set_rule(Rule {
            source: M68K,
            selector: RuleSelector::Access {
                space: AccessSpace::Architectural(split.cpus()[0].space),
                addresses: 0x22_0004..=0x22_0005,
                kind: AccessKind::Write,
                lanes: 3,
                phase: AccessPhase::Post,
                value: None,
                status: None,
                action: RuleAction::Stop,
            },
        })
        .unwrap();
    let HostOutcome::Stopped(reason) = debug_frame(split) else {
        panic!("missed cell write")
    };
    split.clear_rule(id).unwrap();
    assert_eq!(reason.stops[0].rule_id, id);
    assert!(!reason.stops[0].pending);
    check_prefix(reference, split, &reason);
    assert_eq!(flags(split, 1, 14, 0x200), F::DATA_WRITE);
    assert_eq!(flags(split, 1, 14, 0x204), F::NONE);
    let cell = split.md_word_writers(WORD_RAM_SPACE, 0x200).unwrap()[0].unwrap();
    assert_eq!(cell.write.at, reason.stops[0].at);
}

#[test]
fn discovery_steps_and_rewind_match_the_joint_prefix() {
    let mut reference = tower();
    let mut split = tower();
    let mut plain = tower();
    assert!(split.configure_rewind(64 << 20, 10));
    split.capture_rewind().unwrap().unwrap();
    start(&mut reference);
    start(&mut split);
    stop(&mut reference, M68K, 0xff_0002);
    stop(&mut plain, M68K, 0xff_0002);
    assert_eq!(
        plain.x32cd_state_hash().unwrap(),
        reference.x32cd_state_hash().unwrap()
    );
    assert_eq!(plain.cdl_config(), None);
    assert!(plain.physical_evidence().unwrap().read().is_err());
    for (master, pc) in [
        (M68K, 0x200),
        (Z80, 2),
        (SUB_68K, 8),
        (SH_MASTER, 0xe),
        (SH_SLAVE, 0xe),
    ] {
        let hit = stop(&mut split, master, pc);
        check_prefix(&reference, &split, &hit);
        split.step(StepUnit::Instruction { master }).unwrap();
        let HostOutcome::Stopped(step) = debug_frame(&mut split) else {
            panic!("missed step {master:?}")
        };
        check_prefix(&reference, &split, &step);
        if master == SUB_68K {
            check_cell_write(&reference, &mut split);
        }
    }
    let end = stop(&mut split, M68K, 0xff_0002);
    check_prefix(&reference, &split, &end);
    let history = reference.md_overlays().unwrap();
    assert_eq!(history, split.md_overlays().unwrap());
    assert_eq!(
        split.x32cd_state_hash().unwrap(),
        reference.x32cd_state_hash().unwrap()
    );
    assert_eq!(
        split.md_word_writers(WORD_RAM_SPACE, 0x202),
        reference.md_word_writers(WORD_RAM_SPACE, 0x202)
    );
    split.rewind(1).unwrap();
    assert!(view(&split).records().is_empty());
    assert_eq!(
        split.md_word_writers(WORD_RAM_SPACE, 0x202).unwrap(),
        [None; 2]
    );
    let replay = stop(&mut split, M68K, 0xff_0002);
    check_prefix(&reference, &split, &replay);
    assert_ne!(history.segment, split.md_overlays().unwrap().segment);
    split.clear_cdl().unwrap();
    assert!(view(&split).records().is_empty());
    split.set_cdl_logging(None).unwrap();
    assert!(!split.staging.debugger.as_ref().unwrap().active());
}

#[test]
fn device_writes_survive_a_cpu_filter_and_preserve_the_other_pixel() {
    let mut sub = vec![
        7, 0xfff0, 0, 8, 0x33fc, 0xabcd, 8, 0x1000, 0x33fc, 0x0800, 0xff, 0x805a, 0x33fc, 0x0400,
        0xff, 0x805e, 0x33fc, 1, 0xff, 0x8062, 0x33fc, 1, 0xff, 0x8064, 0x33fc, 0x0c00, 0xff,
        0x8066, // stamp one pixel
        0x33fc, 0x0701, 0xff, 0x8004, 0x33fc, 0x0220, 0xff, 0x800a, // DMA to $1100
    ];
    for byte in [0x42, 1, 0, 0, 0, 1] {
        sub.extend([0x33fc, byte, 0xff, 0x8006]);
    }
    sub.extend([0x4e72, 0x2700]);
    let mut main = vec![0x13fc, 2, 0xa1, 0x2001];
    for (offset, word) in (0u16..).step_by(2).zip(sub) {
        main.extend([0x33fc, word, 2, offset]);
    }
    main.extend([
        0x13fc, 1, 0xa1, 0x2001, 0x13fc, 2, 0xa1, 0x2003, 0x4e72, 0x2700,
    ]);
    let mut s = exact(
        &main
            .into_iter()
            .flat_map(u16::to_be_bytes)
            .collect::<Vec<_>>(),
    );
    s.set_cdl_logging(Some(CdlConfig {
        cpus: top_host_api::TraceCpuMask::M68K,
    }))
    .unwrap();
    assert_eq!(debug_frame(&mut s), HostOutcome::FrameDone);
    assert_eq!(flags(&s, 5, 14, 0x1000), F::DATA_WRITE);
    assert_eq!(flags(&s, 4, 14, 0x1101), F::DATA_WRITE);
    assert_eq!(flags(&s, 3, 14, 0x1000), F::NONE);
    let [Some(hi), Some(lo)] = s.md_word_writers(WORD_RAM_SPACE, 0x1000).unwrap() else {
        panic!("stamp")
    };
    assert_eq!(
        (hi.view, hi.mask, lo.write.source),
        (MdWordView::Stamp, 0xf0, SUB_68K)
    );
    let dma = s.md_word_writers(WORD_RAM_SPACE, 0x1100).unwrap()[0].unwrap();
    assert_eq!((dma.view, dma.write.source), (MdWordView::Dma, SourceId(9)));
}

#[test]
fn mode_one_keeps_native_cart_and_cd_stores_separate() {
    let mut cart = vec![0; 0x400];
    cart[..8].copy_from_slice(&0xff_ff00_0000_0200_u64.to_be_bytes());
    cart[0x1b0..0x1bc].copy_from_slice(b"RA\xf8\x20\x00\x20\x00\x01\x00\x20\x00\x03");
    let program = [
        0x13fc_u16, 1, 0xa1, 0x30f1, // enable SRAM
        0x13fc, 0xa5, 0x20, 1, // first low lane
        0x3039, 0x40, 0x200, // expansion BIOS
        0x60fe,
    ];
    for (pair, word) in cart[0x200..].chunks_exact_mut(2).zip(program) {
        pair.copy_from_slice(&word.to_be_bytes());
    }
    let system = System::<S32xCd>::power_on_32xcd_mode1(
        top_core::S32xCdMode1Config::new(
            Board::EARLY_NTSC,
            top_core::MdOptions::default(),
            S32xCdProfile::Exact,
            fixture::firmware(),
            Vec::new(),
            None,
        ),
        crate::Image::from_raw(cart.into()),
        Box::default(),
        &[],
        Some(&[0, 0]),
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut s = NativeSession::new_x32cd(system);
    start(&mut s);
    stop(&mut s, M68K, 0x216);
    assert_eq!(flags(&s, 1, 2, 0x200), F::CODE);
    assert_eq!(flags(&s, 1, 8, 0), F::DATA_WRITE);
    assert_eq!(flags(&s, 1, 9, 0x200), F::DATA_READ);
    assert_eq!(flags(&s, 1, 14, 1), F::NONE);
    assert_eq!(s.system.export_save(), [0xa5, 0]);
}

#[test]
fn sub_only_capture_uses_the_combined_mask_and_refuses_invalid_targets() {
    use top_host_api::{DebugError, TraceCpuMask};

    let mut s = tower();
    let config = CdlConfig {
        cpus: s.trace_cpu_choices()[4].0,
    };
    s.set_cdl_logging(Some(config)).unwrap();
    assert_eq!(
        s.set_cdl_logging(Some(CdlConfig {
            cpus: TraceCpuMask::NONE
        })),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(s.cdl_config(), Some(config));
    stop(&mut s, M68K, 0xff_0002);
    assert!(flags(&s, 3, 10, 8).contains(F::CODE));
    assert!(
        view(&s)
            .records()
            .iter()
            .all(|r| r.part.event.producer == ProducerId(3))
    );
    assert_eq!(flags(&s, 6, 15, 0x100), F::NONE);
    let access = s.physical_evidence().unwrap().freeze().unwrap().access;
    s.set_integrity_mode(true).unwrap();
    assert!(access.upgrade().is_none());
    assert!(s.physical_evidence().is_none());
    assert_eq!(s.md_start_edges(config), Err(DebugError::Refused));
    assert!(matches!(s.md_edge_cut(), Err(DebugError::Refused)));
    assert_eq!(s.set_cdl_logging(Some(config)), Err(DebugError::Refused));
    assert_eq!(
        session().set_cdl_logging(Some(config)),
        Err(DebugError::Refused)
    );
}

#[test]
fn provisional_passes_leave_a_gap_and_restart_at_the_next_retained_cut() {
    use top_host_api::DebugError;
    let mut s = tower();
    start(&mut s);
    for (phase, pc) in [
        (ExecutionPhase::Speculative, 0x208),
        (ExecutionPhase::Replay, 0x210),
    ] {
        let id = s
            .set_rule(Rule {
                source: M68K,
                selector: RuleSelector::Instruction { pc },
            })
            .unwrap();
        let outcome = s.run_frame(
            RunControl {
                video: false,
                audio: false,
                audio_never_needed: false,
                phase,
            },
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut Sink::default(),
                effects: &mut Sink::default(),
            },
        );
        assert!(matches!(outcome, HostOutcome::Stopped(_)));
        s.clear_rule(id).unwrap();
        assert!(view(&s).records().is_empty());
        assert!(matches!(
            s.physical_evidence().unwrap().freeze(),
            Err(DebugError::Unavailable)
        ));
        assert_eq!(
            s.md_word_writers(WORD_RAM_SPACE, 0x1000).unwrap(),
            [None; 2]
        );
    }
    let from = s.cut();
    stop(&mut s, M68K, 0x218);
    let cut = s.physical_evidence().unwrap().freeze().unwrap();
    assert!(!cut.view.records().is_empty());
    assert!(
        cut.view
            .records()
            .iter()
            .all(|r| !s.system.debug_cmp(r.part.event.at, from).is_lt())
    );
    assert_eq!(flags(&s, 1, 14, 0x1000), F::NONE);
}
