// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};

use top_disc::{DiscSet, LeadIn};
use top_psx::{
    Board, ConsoleRegion,
    map::FIRMWARE_LEN,
    state::{LONGEST_STOP, LONGEST_WINDOW},
};
use top_time::PsxTimingProfile;

use super::*;
use crate::tests::data_disc;

fn machine(board: Board, region: ConsoleRegion, first: u8) -> Machine {
    let mut firmware = vec![0; FIRMWARE_LEN as usize];
    firmware[0] = first;
    let profile = ConsoleProfile::new(board, region);
    Machine::new(profile, firmware.into(), DiscSet::default()).unwrap()
}

fn stock() -> Machine {
    machine(Board::Pu18, ConsoleRegion::Japan, 0)
}

#[test]
fn every_instance_is_registered_in_path_order() {
    struct Witness(Vec<([u8; 4], [u8; 4])>, Vec<([u8; 4], u16, u64)>);

    impl Visitor for Witness {
        fn instance<T: Pod>(
            &mut self,
            path: [u8; 4],
            schema: &Schema<T>,
            _: &mut T,
        ) -> Result<(), file::Error> {
            self.0.push((path, schema.tag));
            self.1
                .push((schema.tag, schema.version, file::layout::<T>()));
            Ok(())
        }

        fn reading(&self) -> bool {
            false
        }

        fn migrated(&mut self) {
            panic!("writing the registered layout should not migrate")
        }
    }

    let mut seen = Witness(Vec::new(), Vec::new());
    Machine::visit(&mut stock().scalars(), &mut seen).unwrap();
    assert_eq!(
        seen.0,
        [
            ([0, 0, 0, 0], *b"PXBD"),
            ([1, 0, 0, 0], *b"PXCP"),
            ([1, 1, 0, 0], *b"PXGT"),
            ([1, 2, 0, 0], *b"PXMD"),
            ([2, 0, 0, 0], *b"PXGP"),
            ([3, 0, 0, 0], *b"PXSP"),
            ([4, 0, 0, 0], *b"PXCD"),
            ([4, 1, 0, 0], *b"PXDR"),
            ([5, 0, 0, 0], *b"PXFP"),
            ([5, 1, 1, 0], *b"PXPD"),
            ([5, 1, 2, 0], *b"PXMC"),
            ([5, 2, 1, 0], *b"PXPD"),
            ([5, 2, 2, 0], *b"PXMC"),
            ([6, 0, 0, 0], *b"PXSR"),
            ([8, 0, 0, 0], *b"PXAU"),
        ]
    );
    let row = |&(tag, version, digest): &([u8; 4], u16, u64)| {
        alloc::format!("{:08x} {version} {digest:016x}", u32::from_be_bytes(tag))
    };
    let rows: Vec<_> = seen.1.iter().map(row).collect();
    let lock = include_str!("../../../schemas/psx.lock");
    for row in &rows {
        assert!(lock.lines().any(|line| line == row), "{rows:#?}");
    }
}

#[test]
fn the_launch_is_part_of_the_identity() {
    let fingerprint = |board, region, first| machine(board, region, first).identity().fingerprint;
    let stock = fingerprint(Board::Pu18, ConsoleRegion::Japan, 0);
    assert_eq!(stock, fingerprint(Board::Pu18, ConsoleRegion::Japan, 0));
    let others = [
        fingerprint(Board::Pu20, ConsoleRegion::Japan, 0),
        fingerprint(Board::Pu18, ConsoleRegion::Asia, 0),
        fingerprint(Board::Pu18, ConsoleRegion::Japan, 1),
    ];
    for (index, other) in others.iter().enumerate() {
        assert_ne!(stock, *other);
        assert!(!others[..index].contains(other));
    }
    assert!(Machine::resource_table().closed(1));
}

#[test]
fn the_gpu_revision_is_bound_even_when_board_and_region_match() {
    use crate::GpuGeneration;

    let build = |gpu| {
        let profile = ConsoleProfile {
            gpu,
            ..ConsoleProfile::new(Board::Pu8Early, ConsoleRegion::Japan)
        };
        Machine::new(
            profile,
            vec![0; FIRMWARE_LEN as usize].into(),
            DiscSet::default(),
        )
        .unwrap()
    };
    let mut early = build(GpuGeneration::Early);
    let mut later = build(GpuGeneration::Later);
    assert_ne!(early.identity().fingerprint, later.identity().fingerprint);
    assert!(Machine::validate(&early.scalars(), &later.params).is_err());
    assert!(Machine::validate(&later.scalars(), &early.params).is_err());
    for (machine, revision) in [(&mut early, 0), (&mut later, 2)] {
        machine.params.with_file_identity(|id| {
            let field = id.fields.iter().find(|f| f.name == "GPU revision").unwrap();
            assert_eq!(field.bytes, &[revision]);
        });
        machine.reset();
        assert_eq!(machine.board().gpu().generation() as u8, revision);
        let cold = machine.switched_on();
        assert_eq!(cold.board().gpu().generation() as u8, revision);
        assert_eq!(machine.identity().fingerprint, cold.identity().fingerprint);
    }
}

#[test]
fn the_discs_are_part_of_the_identity() {
    let fingerprint = |discs: Vec<CdMedia>| {
        let profile = ConsoleProfile::new(Board::Pu18, ConsoleRegion::Japan);
        let discs = DiscSet::new(discs.into()).unwrap_or_default();
        let firmware = vec![0; FIRMWARE_LEN as usize];
        let machine = Machine::new(profile, firmware.into(), discs).unwrap();
        machine.identity().fingerprint
    };
    let one = fingerprint(vec![data_disc()]);
    assert_eq!(one, fingerprint(vec![data_disc()]));
    let unknown = data_disc().with_lead_in(LeadIn::default());
    let others = [
        fingerprint(vec![]),
        fingerprint(vec![data_disc(), data_disc()]),
        fingerprint(vec![unknown]),
        fingerprint(vec![data_disc().with_controls([6].into()).unwrap()]),
    ];
    assert!(!others.contains(&one));
}

/// Changes the first field of the processor's saved form, its behaviour
/// revision, which the processor itself checks.
fn another_processor_revision(scalars: &mut Scalars) {
    struct Bytes(Vec<u8>);

    impl Put for Bytes {
        fn put(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
    }

    let mut saved = Bytes(Vec::new());
    scalars.cpu.put(&mut saved);
    saved.0[0] ^= 1;
    scalars.cpu.get(&mut saved.0.as_slice()).unwrap();
}

#[test]
fn an_impossible_state_is_refused() {
    let machine = stock();
    let tick = machine.params.time().system_clock();
    let check = |cut, change: fn(&mut Scalars)| {
        let mut scalars = machine.scalars();
        change(&mut scalars);
        Machine::validate_cut(&scalars, &machine.params, Time::psx(cut))
    };
    assert_eq!(check(0, |_| {}), Ok(()));
    let refused: [fn(&mut Scalars); 12] = [
        |s| s.board.model[0] += 1,
        |s| s.board.model[1] += 1,
        |s| s.board.clock = LONGEST_PART,
        |s| s.board.clock = u64::MAX,
        |s| s.board.open = 0x80,
        |s| s.board.window = LONGEST_WINDOW + 1,
        |s| s.board.next_window = LONGEST_WINDOW + 1,
        |s| s.board.stopped = LONGEST_STOP,
        |s| (s.board.stopped, s.board.window) = (1, 1),
        |s| s.sound = Sound::starting_at(1, PsxTimebase::new(PsxTimingProfile::Ntsc)),
        another_processor_revision,
        |s| s.drive.disc = Some(0),
    ];
    for change in refused {
        assert!(check(0, change).is_err());
    }
    // The machine is never behind its cut, and can be a step ahead.
    assert!(check(1, |_| {}).is_err());
    let one_clock = |s: &mut Scalars| {
        s.board.clock = 1;
        s.sound = Sound::starting_at(1, PsxTimebase::new(PsxTimingProfile::Ntsc));
    };
    assert_eq!(check(1, one_clock), Ok(()));
    assert!(check(1, |s| s.board.clock = 1).is_err());
    assert!(check(tick + 1, one_clock).is_err());
    let other = Time::md(0);
    assert!(Machine::validate_cut(&machine.scalars(), &machine.params, other).is_err());
}
