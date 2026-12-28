// SPDX-License-Identifier: MPL-2.0

use alloc::{format, vec::Vec};

use top_pippin::video::Timing;
use top_ppc::Size;
use top_state::MemId;

use top_time::civil::CivilTime;

use super::*;
use crate::{Launch, tests::Program};

fn machine(module_mib: usize, first: u8) -> Machine {
    let mut rom = Program::new().image();
    rom[0] = first;
    Machine::new(Launch {
        module_mib,
        ..Launch::new(Model::Atmark, rom, CivilTime::Y2000)
    })
    .unwrap()
}

#[test]
fn every_instance_is_registered_in_path_order() {
    #[derive(Default)]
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

    let mut seen = Witness::default();
    Machine::visit(&mut machine(0, 0).scalars(), &mut seen).unwrap();
    assert_eq!(
        seen.0,
        [
            ([0, 0, 0, 0], *b"PNBD"),
            ([1, 0, 0, 0], *b"P603"),
            ([2, 0, 0, 0], *b"PNVD"),
            ([2, 1, 0, 0], *b"PNCK"),
            ([3, 0, 0, 0], *b"PNIO"),
            ([4, 2, 0, 0], *b"PNMS"),
            ([4, 2, 1, 3], *b"PNCD"),
            ([5, 0, 0, 0], *b"PNVI"),
            ([5, 1, 0, 0], *b"PNCU"),
            ([6, 1, 0, 0], *b"PNPT"),
            ([6, 2, 0, 0], *b"PNPT"),
            ([7, 0, 0, 0], *b"PNAC"),
            ([8, 0, 0, 0], *b"PNSC"),
            ([9, 0, 0, 0], *b"PNFL"),
            ([11, 0, 0, 0], *b"PNAP"),
        ]
    );
    for &index in &[9, 10] {
        assert_eq!(seen.1[index], (*b"PNPT", 2, 0xc878_8094_a070_f9fc));
    }
    let row = |&(tag, version, digest): &([u8; 4], u16, u64)| {
        format!("{:08x} {version} {digest:016x}", u32::from_be_bytes(tag))
    };
    let rows: Vec<_> = seen.1.iter().map(row).collect();
    let locks = [
        include_str!("../../../schemas/pippin.lock"),
        include_str!("../../../schemas/shared.lock"),
    ];
    for row in &rows {
        let registered = |lock: &&str| lock.lines().any(|line| line == row);
        assert!(locks.iter().any(registered), "{rows:#?}");
    }
}

#[test]
fn the_launch_is_part_of_the_identity() {
    let fingerprint = |module, first| machine(module, first).identity().fingerprint;
    let stock = fingerprint(0, 0);
    assert_eq!(stock, fingerprint(0, 0));
    assert_ne!(stock, fingerprint(4, 0));
    assert_ne!(stock, fingerprint(0, 1));
    assert!(Machine::resource_table().closed(1));
}

#[test]
fn models_have_distinct_identities_and_refuse_cross_model_states() {
    let build = |model, module_mib| {
        Machine::new(Launch {
            module_mib,
            ..Launch::new(model, Program::new().image(), CivilTime::Y2000)
        })
        .unwrap()
    };
    let atmark = build(Model::Atmark, 0);
    let atworld = build(Model::AtWorld, 0);
    let kmp_bare = build(Model::Kmp2000, 0);
    let kmp_stock = Machine::new(Launch::new(
        Model::Kmp2000,
        Program::new().image(),
        CivilTime::Y2000,
    ))
    .unwrap();
    let fingerprints = [
        atmark.identity().fingerprint,
        atworld.identity().fingerprint,
        kmp_bare.identity().fingerprint,
        kmp_stock.identity().fingerprint,
    ];
    for (i, left) in fingerprints.iter().enumerate() {
        for right in &fingerprints[i + 1..] {
            assert_ne!(left, right);
        }
    }
    let consoles = [&atmark, &atworld, &kmp_bare];
    for (i, source) in consoles.iter().enumerate() {
        let scalars = source.scalars();
        for (j, target) in consoles.iter().enumerate() {
            let result = Machine::validate_cut(&scalars, &target.params, Time::pippin(0));
            assert_eq!(result.is_ok(), i == j);
        }
    }
}

#[test]
fn an_impossible_state_is_refused() {
    const CORE: u64 = PippinTimebase::CORE_CLOCK;
    let machine = machine(0, 0);
    let check = |cut, change: fn(&mut Scalars)| {
        let mut scalars = machine.scalars();
        change(&mut scalars);
        Machine::validate_cut(&scalars, &machine.params, Time::pippin(cut))
    };
    assert_eq!(check(0, |_| {}), Ok(()));
    let refused: [fn(&mut Scalars); 12] = [
        // A flash operation that ended before the cut.
        |s| {
            let array = MemId {
                path: [0; 4],
                key: 1,
            };
            let mut chip = top_am29f010::Flash::new(array, 0);
            for (address, value) in [(0x555, 0xAA), (0x2AA, 0x55), (0x555, 0xA0), (0, 0)] {
                chip.write(0, address, value);
            }
            s.flash = chip.state();
        },
        |s| s.board.model = 1,
        |s| s.board.banks[2] = 0x40_0000,
        |s| s.board.clock = LONGEST_PART,
        |s| s.board.clock = u64::MAX,
        // Clocks of an open instruction without one, and the reverse.
        |s| s.board.spent = 1,
        |s| (s.cpu.transfer.active, s.cpu.transfer.word) = (true, 0x8000_0000),
        |s| {
            (s.cpu.transfer.active, s.cpu.transfer.word) = (true, 0x8000_0000);
            (s.board.spent, s.board.halted) = (1, true);
        },
        |s| s.cpu.reg.pc = 2,
        |s| s.cpu.revision = 7,
        // An output that is on without a raster, and the reverse.
        |s| {
            let writes = [
                (0x3C, 640),
                (0x40, 800),
                (0x58, 480),
                (0x64, 525),
                (0x20, 0x10),
            ];
            for (offset, value) in writes {
                let video = &mut s.video.controller;
                video.write(offset, Size::Word, value << 20).unwrap();
            }
        },
        |s| {
            let timing = Timing {
                pixels: 40,
                lines: 6,
                left: 10,
                right: 18,
                top: 2,
                bottom: 5,
            };
            let clock = s.generator.clock();
            s.video.beam.program(0, Some(timing), clock);
        },
    ];
    for (index, change) in refused.into_iter().enumerate() {
        assert!(check(0, change).is_err(), "{index}");
    }
    let open = |s: &mut Scalars| {
        (s.cpu.transfer.active, s.cpu.transfer.word) = (true, 0x8000_0000);
        s.board.spent = 1;
    };
    assert_eq!(check(0, open), Ok(()));
    // A slot is checked without a cut. No clock can overflow the time.
    for (clock, fits) in [(LAST_CLOCK, true), (LAST_CLOCK + 1, false)] {
        let mut scalars = machine.scalars();
        scalars.board.clock = clock;
        let checked = Machine::validate(&scalars, &machine.params);
        assert_eq!(checked.is_ok(), fits);
    }
    // The machine is never behind its cut, and a cut is a core clock.
    assert!(check(CORE, |_| {}).is_err());
    let ahead = |s: &mut Scalars| {
        (s.board.clock, s.cuda.at, s.scsi.at) = (1, CORE, CORE);
        s.serial.at = CORE;
        s.sound.frame = 1;
    };
    assert_eq!(check(CORE, ahead), Ok(()));
    // The VIA with the Cuda, the disc, the serial controller and the sound have
    // run to the cut.
    let behind: [fn(&mut Scalars); 4] = [
        |s| s.cuda.at = 0,
        |s| s.scsi.at = 0,
        |s| s.serial.at = 0,
        |s| s.sound.frame = 0,
    ];
    for change in behind {
        let mut scalars = machine.scalars();
        ahead(&mut scalars);
        change(&mut scalars);
        let checked = Machine::validate_cut(&scalars, &machine.params, Time::pippin(CORE));
        assert!(checked.is_err());
    }
    assert!(check(0, |s| s.scsi.at = 1).is_err());
    assert!(check(1, ahead).is_err());
    assert!(Machine::validate_cut(&machine.scalars(), &machine.params, Time::md(0)).is_err());
}

/// The values are those of `top_state::file::PowerOn`, whose own tests pin
/// them.
#[test]
fn memory_starts_with_the_fill_of_its_page() {
    let machine = machine(0, 0);
    let memory = machine.board.memory();
    for block in [memory.ram(), memory.frame_buffer()] {
        let id = block.id();
        for offset in [0, 63, 64, 0x1001, block.len() - 1] {
            let expected = POWER.page_byte(id.path, 1, 1, offset as u64);
            assert_eq!(block.bytes()[offset], expected, "{offset:#x}");
        }
        assert_ne!(block.bytes()[..64], block.bytes()[PAGE..PAGE + 64]);
    }
}
