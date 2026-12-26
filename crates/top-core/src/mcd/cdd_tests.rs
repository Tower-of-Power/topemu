// SPDX-License-Identifier: MPL-2.0
//! CDD tests that drive the assembled Mega CD `System`. The device, its
//! hardware spec and its unit tests are in `crates/top-mcd/src/cdd.rs`.
use top_bus::{CycleKind, CycleReq, Size};
use top_disc::{CdMedia, CdToc, CdTrack};
use top_mcd::cdd::{FIRST, PERIOD, STEP, checksum};
use top_mcd::gate::Unknown;

#[path = "cdd_media_tests.rs"]
mod media_tests;
#[path = "cdd_player_tests.rs"]
mod player_tests;
pub(super) use player_tests::constant_cdda;

#[test]
fn unknown_report_replays_to_the_drive_edge() {
    use crate::{Inspect, Play, RunOutcome, Silent, TableKind, Time};
    use core::num::NonZeroU32;
    // A restored exchange can contain a reserved report selector.
    let build = |id| {
        let mut s = transport(&fixture_toc(), id);
        let drive = &mut s.machine.sys.expansion.island.c.cdd;
        let mut report = [2, 0, 0, 7, 0, 0, 0, 0, 0, 0];
        report[9] = checksum(&report);
        drive.seed_command(&fixture_toc(), report, None).unwrap();
        drive.state = 0;
        drive.seed_exchange(80, Some([0, 0, 0, 0, 0, 0, 0, 0, 0, 15]));
        s
    };
    let mut play = build(1);
    let mut exact = build(2);
    let mut inspect = Inspect::trace(Silent, TableKind::Exact);
    inspect.steps = NonZeroU32::MIN;
    let expected = RunOutcome::UnknownHardware {
        cut: Time::drive(80),
        evidence: Unknown::Cdd.evidence(),
    };
    let end = Time::md(1000);
    assert_eq!(play.run_until(&mut Play, end, &mut play.slot()), expected);
    assert_eq!(
        exact.run_until(&mut inspect, end, &mut exact.slot()),
        expected
    );
    assert_eq!(
        super::tests::digest(&mut play),
        super::tests::digest(&mut exact)
    );
    let mut tools = play.cd_file_tools().unwrap();
    let mut bytes = alloc::vec![0; tools.size_bound()];
    let n = play.save_cd_file(&mut bytes, &mut tools).unwrap();
    let mut copy = build(3);
    copy.load_cd_file(&bytes[..n], &mut tools).unwrap();
    assert_eq!(copy.cut(), Time::drive(80));
    assert_eq!(copy.run_until(&mut Play, end, &mut copy.slot()), expected);
}

fn fixture_toc() -> CdToc {
    let t = |start, index_one, data| CdTrack {
        start,
        index_one,
        data,
    };
    let tracks = alloc::vec![t(0, 150, true), t(158, 160, true), t(166, 169, false)];
    CdToc::new(tracks.into_boxed_slice(), 177).unwrap()
}

fn transport(toc: &CdToc, id: u64) -> crate::System<crate::MdCd> {
    transport_with(toc, id, super::tests::loop_rom())
}

fn transport_with(toc: &CdToc, id: u64, rom: alloc::vec::Vec<u8>) -> crate::System<crate::MdCd> {
    crate::System::<crate::MdCd>::power_on_cd_transport(
        crate::Board::EARLY_NTSC,
        rom.into_boxed_slice(),
        0,
        false,
        core::num::NonZeroU64::new(id).unwrap(),
        super::WordRamProfile::default(),
        0,
        toc.clone(),
    )
    .unwrap()
}

/// RS7 requests level 4 only through IEN4 (`$FF8033` bit 4), and one
/// RS7 is one request: an acknowledge leaves nothing pending until the
/// next exchange.
#[test]
fn drive_interrupt_needs_ien4_and_is_one_request() {
    use crate::{Play, RunOutcome, Time};
    let toc = fixture_toc();
    for ien4 in [false, true] {
        let mut s = transport(&toc, 1);
        let board = &mut s.machine.sys;
        board.expansion.island.c.cdd.seed_exchange(FIRST, None);
        let mask = CycleReq {
            kind: CycleKind::Write,
            size: Size::Word,
            data: u32::from(ien4) * 16,
            ..CycleReq::default()
        };
        let port = super::gate::Port::Sub;
        board
            .expansion
            .island
            .c
            .gate
            .register(port, 0x32, &mask, 0)
            .unwrap();
        let drive = board.config.drive;
        let after_rs7 = Time::md(drive.md_ceiling(FIRST + 7 * STEP) + 64);
        assert_eq!(
            s.run_until(&mut Play, after_rs7, &mut s.slot()),
            RunOutcome::Reached(after_rs7)
        );
        assert_eq!(
            s.machine.sys.expansion.island.c.gate.level(),
            if ien4 { 4 } else { 0 }
        );
        // A request while masked is not latched for a later enable.
        let enable = CycleReq { data: 16, ..mask };
        s.machine
            .sys
            .expansion
            .island
            .c
            .gate
            .register(port, 0x32, &enable, 0)
            .unwrap();
        assert_eq!(
            s.machine.sys.expansion.island.c.gate.level(),
            if ien4 { 4 } else { 0 }
        );
        s.machine.sys.expansion.island.c.gate.iack(4);
        let before_next = Time::md(drive.md_ceiling(FIRST + PERIOD) - 1);
        assert_eq!(
            s.run_until(&mut Play, before_next, &mut s.slot()),
            RunOutcome::Reached(before_next)
        );
        assert_eq!(s.machine.sys.expansion.island.c.gate.level(), 0);
    }
}

/// A run ends with every drive edge before its cut applied, so a File
/// taken there is valid. An image whose drive deadline lies behind its
/// cut is rejected.
#[test]
fn drive_edges_before_a_cut_are_applied_and_checked_on_load() {
    use crate::{Composition, MdCd, Play, RunOutcome, Time};
    use top_state::file::FileMachine;
    let toc = fixture_toc();
    let mut s = transport(&toc, 1);
    s.machine.sys.expansion.island.c.cdd.seed_exchange(80, None);
    let cut = Time::md(s.machine.sys.config.drive.md_ceiling(80));
    assert_eq!(
        s.run_until(&mut Play, cut, &mut s.slot()),
        RunOutcome::Reached(cut)
    );
    let drive = &s.machine.sys.expansion.island.c.cdd;
    assert_eq!(
        (drive.reply_nibble(), drive.deadline()),
        (1, Some(80 + STEP))
    );
    let mut tools = s.cd_file_tools().unwrap();
    let mut bytes = alloc::vec![0; tools.size_bound()];
    let n = s.save_cd_file(&mut bytes, &mut tools).unwrap();
    let mut copy = transport(&toc, 2);
    copy.load_cd_file(&bytes[..n], &mut tools).unwrap();
    let config = &s.machine.sys.config;
    let mut image = MdCd::scalar_seed(&s.machine.sys);
    assert!(super::CdMachine::validate_image(&image, config, cut).is_ok());
    image.board.cdd.seed_exchange(80, None);
    assert!(super::CdMachine::validate_image(&image, config, cut).is_err());
    // An image the device itself rejects is rejected by the machine. The
    // rules are pinned in `top_mcd::cdd`.
    let mut image = MdCd::scalar_seed(&s.machine.sys);
    image.board.cdd.gain_target = 1025;
    assert!(<super::CdMachine as top_state::Stateful>::validate(&image, config).is_err());
}

/// A Sub stopped at mask 0 wakes on every RS7 and counts it. Play cut on
/// both sides of every drive edge of two exchanges matches one-step
/// Exact cut at the same instants, a File reload and an uncut run.
#[test]
fn stopped_sub_wakes_on_rs7_across_drive_edge_cuts() {
    use crate::{Inspect, Play, RunOutcome, Silent, TableKind, Time};
    use core::num::NonZeroU32;
    let toc = fixture_toc();
    let build = |id| {
        // Main: MOVE.B #1,$A12001 releases the Sub; BRA.S *.
        let mut rom = super::tests::loop_rom();
        rom[0x100..0x10a].copy_from_slice(&[0x13, 0xfc, 0, 1, 0, 0xa1, 0x20, 1, 0x60, 0xfe]);
        let mut s = transport_with(&toc, id, rom);
        let sub: [(usize, &[u16]); 4] = [
            (0, &[0x0007, 0xfff0, 0, 0x0200]),
            (0x70, &[0, 0x0300]),
            // MOVE.W #$10,$FF8032 (IEN4); MOVE.W #4,$FF8036 (HOCK);
            // STOP #$2000; BRA.S to the STOP.
            (
                0x200,
                &[
                    0x33fc, 0x0010, 0x00ff, 0x8032, 0x33fc, 0x0004, 0x00ff, 0x8036, 0x4e72, 0x2000,
                    0x60fa,
                ],
            ),
            // ADDQ.W #1,$0400.W; RTE.
            (0x300, &[0x5278, 0x0400, 0x4e73]),
        ];
        for (at, words) in sub {
            for (i, word) in words.iter().enumerate() {
                assert!(
                    s.machine
                        .sys
                        .expansion
                        .island
                        .c
                        .ram
                        .set16(at + 2 * i, *word)
                );
            }
        }
        s
    };
    let mut play = build(1);
    let mut exact = build(2);
    let mut uncut = build(3);
    let mut inspect = Inspect::trace(Silent, TableKind::Exact);
    inspect.steps = NonZeroU32::MIN;
    let drive = play.machine.sys.config.drive;
    let mut cuts: alloc::vec::Vec<u64> = (0..2)
        .flat_map(|k| (0..10).map(move |i| FIRST + k * PERIOD + i * STEP))
        .flat_map(|edge| {
            let c = drive.md_ceiling(edge);
            [c - 1, c, c + 1]
        })
        .collect();
    let end = drive.md_ceiling(FIRST + 2 * PERIOD) - 1;
    cuts.push(end);
    for (i, md) in cuts.into_iter().enumerate() {
        let cut = Time::md(md);
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(&mut inspect, cut, &mut exact.slot()),
            RunOutcome::Reached(cut)
        );
        let tests = super::tests::digest;
        assert_eq!(tests(&mut play), tests(&mut exact), "cut {md}");
        if i % 5 == 4 {
            let mut tools = play.cd_file_tools().unwrap();
            let mut bytes = alloc::vec![0; tools.size_bound()];
            let n = play.save_cd_file(&mut bytes, &mut tools).unwrap();
            play = build(10 + md);
            play.load_cd_file(&bytes[..n], &mut tools).unwrap();
        }
    }
    let cut = Time::md(end);
    assert_eq!(
        uncut.run_until(&mut Play, cut, &mut uncut.slot()),
        RunOutcome::Reached(cut)
    );
    let digest = super::tests::digest;
    assert_eq!(digest(&mut play), digest(&mut uncut));
    assert_eq!(
        play.machine.sys.expansion.island.c.ram.bytes()[0x400..0x402],
        [0, 2]
    );
}

#[test]
fn ngcd_admission_rejects_a_noncanonical_program_origin() {
    use crate::ngcd::{Disc, DiscAdmissionError};
    use crate::{CdIndex, CdLayout, CdRawStatus, CdSession, CdTrackExtent};
    use alloc::{boxed::Box, sync::Arc};
    let track = CdTrack {
        start: 0,
        index_one: 151,
        data: false,
    };
    // The shared layout constructor admits this origin; NGCD must not.
    let layout = CdLayout::new(
        Box::new([CdSession {
            first_track: 1,
            last_track: 1,
            start: 0,
            lead_out: 152,
        }]),
        Box::new([CdTrackExtent {
            start: 0,
            stored_start: 0,
            index_one: 151,
            program_end: 152,
            raw_program_end: 152,
            end: 152,
            indices: Box::new([CdIndex {
                number: 1,
                absolute: 151,
            }]),
            stored_pregap: CdRawStatus::Stored,
            virtual_pregap: CdRawStatus::Synthesized,
        }]),
    )
    .unwrap();
    let media = CdMedia::with_layout(Box::new([track]), Arc::new(layout)).unwrap();
    assert!(matches!(
        Disc::new(media),
        Err(DiscAdmissionError::ProgramOrigin { absolute: 151 })
    ));
}
