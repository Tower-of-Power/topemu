// SPDX-License-Identifier: MPL-2.0
//! `crates/top-content/src/disc/stream.rs` S6/S9; generated sectors and authored BIOS only.
use super::*;
use crate::{Inspect, Play, RunOutcome, Silent};
use alloc::vec;

fn discs() -> Vec<CdToc> {
    [1, 2]
        .into_iter()
        .map(|n| {
            CdToc::new(
                vec![CdTrack {
                    start: 0,
                    index_one: 150,
                    data: false,
                }]
                .into_boxed_slice(),
                150 + u32::from(n),
            )
            .unwrap()
            .with_sectors(
                vec![
                    CdSector {
                        raw: [n; 2352],
                        subcode: [0; 96]
                    };
                    150 + usize::from(n)
                ]
                .into_boxed_slice(),
            )
            .unwrap()
            .with_fingerprint([n; 32])
        })
        .collect()
}

fn machine(discs: Vec<CdToc>, inserted: Option<u32>, id: u64) -> System<MdCd> {
    let board = Board::EARLY_NTSC;
    let mut bytes = vec![0; CD_BIOS_LEN];
    bytes[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    bytes[0x200..0x202].copy_from_slice(&[0x60, 0xfe]);
    let bios = CdBios::new(
        bytes.into_boxed_slice(),
        CdRegion::Usa,
        CdModel::Model1,
        CdBiosStatus::Candidate,
    )
    .unwrap();
    System::power_on_mode2_with_discs(
        Mode2Config {
            board,
            options: MdOptions::default(),
            bios,
            phase: 0,
            drive_phase: 0,
            strict: false,
            word: WordRamProfile::default(),
        },
        Box::default(),
        NonZeroU64::new(id).unwrap(),
        discs,
        inserted,
    )
    .unwrap()
}

#[test]
fn set_identity_is_ordered_and_selection_is_state_in_every_snapshot_form() {
    let mut source = machine(discs(), Some(0), 1);
    assert!(source.select_cd_disc(source.cut(), Some(1)).is_err());
    source.set_cd_tray(source.cut(), true).unwrap();
    source.select_cd_disc(source.cut(), Some(1)).unwrap();
    let mut same = machine(discs(), None, 2);
    assert_eq!(
        source.configuration_fingerprint(),
        same.configuration_fingerprint()
    );
    for index in [Some(1), None] {
        source.select_cd_disc(source.cut(), index).unwrap();
        let mut slot = source.slot();
        source.save(&mut slot).unwrap();
        same.load(&mut slot).unwrap();
        assert_eq!((same.cd_disc_index(), same.cd_tray_open()), (index, true));
        let mut scratch = source.state_scratch();
        let mut positional = vec![0; source.cd_positional_len()];
        source.encode_cd(&mut positional, &mut scratch).unwrap();
        same.decode_cd(&positional, &mut scratch).unwrap();
        let mut tools = source.cd_file_tools().unwrap();
        let mut file = vec![0; tools.size_bound()];
        let size = source.save_cd_file(&mut file, &mut tools).unwrap();
        same.load_cd_file(&file[..size], &mut tools).unwrap();
        assert_eq!(tests::digest(&mut source), tests::digest(&mut same));
        for other in [vec![discs().remove(0)], discs().into_iter().rev().collect()] {
            let mut foreign = machine(other, Some(0), 3);
            let before = tests::digest(&mut foreign);
            assert!(matches!(
                foreign.load_cd_file(&file[..size], &mut tools),
                Err(top_state::file::Error::Identity("Mega CD ordered disc set"))
            ));
            assert_eq!(before, tests::digest(&mut foreign));
        }
    }
}

#[test]
fn swap_cuts_and_idle_toc_match_global_exact() {
    let mut play = machine(discs(), Some(0), 1);
    let mut exact = machine(discs(), Some(0), 2);
    let mut inspect = Inspect::trace(Silent, TableKind::Exact);
    inspect.steps = NonZeroU32::MIN;
    for (edge, open, select) in [
        (0, true, Some(1)),
        (73, false, None),
        (730_001, true, Some(0)),
        (731_000, false, None),
    ] {
        let cut = Time::md(edge);
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(&mut inspect, cut, &mut exact.slot()),
            RunOutcome::Reached(cut)
        );
        for s in [&mut play, &mut exact] {
            s.set_cd_tray(cut, open).unwrap();
            if let Some(index) = select {
                s.select_cd_disc(cut, Some(index)).unwrap();
            }
            assert_eq!(
                s.machine.sys.expansion.island.c.cdd.state,
                if open { 5 } else { 9 }
            );
            assert_eq!(s.machine.sys.expansion.island.c.cdd.deadline(), None);
        }
        assert_eq!(
            play.machine.sys.expansion.island.c.inserted,
            exact.machine.sys.expansion.island.c.inserted
        );
        assert_eq!(
            play.machine.sys.expansion.island.c.stream.held,
            exact.machine.sys.expansion.island.c.stream.held
        );
    }
    for cut in [
        Time::md(731_001),
        Time::drive(DriveClock::SECTOR_EDGES),
        Time::drive(DriveClock::SECTOR_EDGES + 1),
    ] {
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(&mut inspect, cut, &mut exact.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            play.machine.sys.expansion.island.c.cdd.state,
            exact.machine.sys.expansion.island.c.cdd.state
        );
        assert_eq!(
            play.machine.sys.expansion.island.c.cdd.deadline(),
            exact.machine.sys.expansion.island.c.cdd.deadline()
        );
        assert_eq!(
            play.machine.sys.expansion.island.c.inserted,
            exact.machine.sys.expansion.island.c.inserted
        );
    }
    assert_eq!(play.machine.sys.expansion.island.c.cdd.state, 9);
    play.set_cd_tray(play.cut(), true).unwrap();
    play.select_cd_disc(play.cut(), None).unwrap();
    play.set_cd_tray(play.cut(), false).unwrap();
    assert_eq!(play.machine.sys.expansion.island.c.cdd.state, 11);
    assert!(
        play.set_cd_tray(Time::drive(DriveClock::SECTOR_EDGES + 2), true)
            .is_err()
    );
}

#[test]
fn restoring_disc_two_refetches_its_frame_after_disc_one_populated_the_cache() {
    let mut source = machine(discs(), Some(1), 1);
    let mut restored = machine(discs(), Some(0), 2);
    for s in [&mut source, &mut restored] {
        s.machine.sys.expansion.island.c.cdd.acquiring(150, 80);
        let cut = Time::drive(81);
        assert_eq!(
            s.run_until(&mut Play, cut, &mut s.slot()),
            RunOutcome::Reached(cut)
        );
    }
    assert_eq!(source.machine.sys.expansion.island.c.stream.held, [514; 2]);
    assert_eq!(
        restored.machine.sys.expansion.island.c.stream.held,
        [257; 2]
    );
    let mut tools = source.cd_file_tools().unwrap();
    let mut file = vec![0; tools.size_bound()];
    let used = source.save_cd_file(&mut file, &mut tools).unwrap();
    restored.load_cd_file(&file[..used], &mut tools).unwrap();
    assert_eq!(restored.cd_disc_index(), Some(1));
    let cut = Time::drive(80 + DriveClock::SAMPLE_EDGES + 1);
    assert_eq!(
        restored.run_until(&mut Play, cut, &mut restored.slot()),
        RunOutcome::Reached(cut)
    );
    assert_eq!(
        restored.machine.sys.expansion.island.c.stream.held,
        [514; 2]
    );
}

#[test]
fn disc_selection_and_drive_activity_must_agree_on_load() {
    use top_state::Stateful;
    let s = machine(discs(), None, 1);
    let seed = MdCd::scalar_seed(&s.machine.sys);
    assert!(CdMachine::validate(&seed, &s.machine.sys.config).is_ok());
    for state in [1, 2, 3, 4, 8, 9, 12] {
        let mut image = seed;
        image.board.cdd.state = state;
        assert!(CdMachine::validate(&image, &s.machine.sys.config).is_err());
    }
}

#[test]
fn host_tray_mute_publishes_zero_cdda_stem_at_the_exact_cut() {
    use core::convert::Infallible;
    use top_bus::{Apply, AudioStem, Event, Flow, Observer, ProbeEvent};
    #[derive(Default)]
    struct Stems(Vec<(Time, [i16; 2])>);
    impl Observer for Stems {
        type Reason = Infallible;
        const ENABLED: bool = true;
        fn event(&mut self, _: u8, _: &Event) {}
        fn apply(&mut self, _: u16, _: &Apply) {}
        fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Infallible> {
            Flow::Continue
        }
        fn audio_stem(&mut self, stem: AudioStem, at: Time, held: [i16; 2]) {
            if stem == AudioStem::McdCdda {
                self.0.push((at, held));
            }
        }
    }
    impl crate::Rewind for Stems {
        type Mark = usize;
        fn mark(&mut self) -> usize {
            self.0.len()
        }
        fn rewind(&mut self, mark: &usize) {
            self.0.truncate(*mark);
        }
    }
    let mut s = machine(discs(), Some(0), 1);
    s.machine.sys.expansion.island.c.cdd.acquiring(150, 80);
    let cut = Time::drive(81);
    assert_eq!(
        s.run_until(&mut Play, cut, &mut s.slot()),
        RunOutcome::Reached(cut)
    );
    assert_ne!(s.machine.sys.expansion.island.c.stream.held, [0; 2]);
    s.set_cd_tray(cut, true).unwrap();
    let mut inspect = Inspect::trace(Stems::default(), TableKind::Exact);
    let end = Time::drive(82);
    assert_eq!(
        s.run_until(&mut inspect, end, &mut s.slot()),
        RunOutcome::Reached(end)
    );
    assert_eq!(inspect.obs.0, [(cut, [0; 2])]);
}
