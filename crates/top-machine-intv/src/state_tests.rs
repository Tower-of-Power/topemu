// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};

use top_intv::cartridge::{MapDescription, RomSegment};

use super::*;

const PROFILE: BoardProfile = BoardProfile {
    model: Model::MasterComponent,
    video: VideoStandard::Ntsc,
    voice: false,
    ecs: false,
};

fn launch(profile: BoardProfile, cartridge: Option<Cartridge>, fill: u8) -> Machine {
    let firmware = Firmware {
        executive: vec![0; 4096].into_boxed_slice(),
        grom: vec![fill; 2048].into_boxed_slice(),
        extension: Some(vec![0; 256].into_boxed_slice()),
    };
    Machine::power_on(profile, firmware, cartridge).unwrap()
}

fn cartridge(page: Option<u8>) -> Cartridge {
    let standard = MapDescription::standard(0x1000);
    let rom = standard
        .rom
        .iter()
        .map(|segment| RomSegment { page, ..*segment })
        .collect();
    Cartridge::new(
        MapDescription { rom, ..standard },
        vec![0; 0x1000].into_boxed_slice(),
    )
    .unwrap()
}

#[test]
fn every_instance_is_registered_in_path_order() {
    struct Witness(Vec<([u8; 4], [u8; 4])>);

    impl Visitor for Witness {
        fn instance<T: Pod>(
            &mut self,
            path: [u8; 4],
            schema: &Schema<T>,
            _: &mut T,
        ) -> Result<(), file::Error> {
            file::assert_locked_layout(schema.tag, schema.version, file::layout::<T>());
            self.0.push((path, schema.tag));
            Ok(())
        }

        fn reading(&self) -> bool {
            false
        }

        fn migrated(&mut self) {
            panic!("writing the registered layout should not migrate")
        }
    }

    let machine = launch(PROFILE, None, 0);
    let mut seen = Witness(Vec::new());
    Machine::visit(&mut machine.scalars(), &mut seen).unwrap();
    assert_eq!(
        seen.0,
        [
            ([0, 0, 0, 0], *b"IVBD"),
            ([1, 0, 0, 0], *b"IVCP"),
            ([2, 0, 0, 0], *b"IVST"),
            ([3, 0, 0, 0], *b"AY38"),
            ([4, 0, 0, 0], *b"IVSL"),
            ([7, 1, 0, 0], *b"IVHC"),
            ([7, 2, 0, 0], *b"IVHC"),
            ([8, 0, 0, 0], *b"IVAU"),
        ]
    );
}

#[test]
fn the_launch_is_part_of_the_identity() {
    let fingerprint = |machine: Machine| machine.identity().fingerprint;
    let stock = fingerprint(launch(PROFILE, None, 0));
    assert_eq!(stock, fingerprint(launch(PROFILE, None, 0)));
    let sears = BoardProfile {
        model: Model::Sears,
        ..PROFILE
    };
    let others = [
        launch(sears, None, 0),
        launch(PROFILE, None, 1),
        launch(PROFILE, Some(cartridge(None)), 0),
        // The same words on another map.
        launch(PROFILE, Some(cartridge(Some(0))), 0),
    ]
    .map(fingerprint);
    for (index, other) in others.iter().enumerate() {
        assert_ne!(*other, stock);
        assert!(!others[..index].contains(other));
    }
    assert!(Machine::resource_table().closed(1));
}

fn refused(machine: &Machine, change: impl FnOnce(&mut Scalars)) {
    let cut = Time::md(machine.now());
    let mut scalars = machine.scalars();
    assert_eq!(
        Machine::validate_cut(&scalars, machine.params(), cut),
        Ok(())
    );
    change(&mut scalars);
    assert!(Machine::validate_cut(&scalars, machine.params(), cut).is_err());
}

#[test]
fn an_impossible_state_is_refused() {
    let mut machine = launch(PROFILE, Some(cartridge(None)), 0);
    refused(&machine, |s| s.board.reset_vector = false);
    machine.step();
    refused(&machine, |s| s.board.reset_vector = true);
    refused(&machine, |s| s.board.cycles += 1);
    refused(&machine, |s| s.video.frame.cycle += 1);
    refused(&machine, |s| s.video.frame.table_row = 2);
    // No picture and no bus request before the register window ends.
    refused(&machine, |s| s.video.frame.enabled = true);
    refused(&machine, |s| s.video.frame.request_left = 1);
    refused(&machine, |s| s.video.frame.granted = true);
    refused(&machine, |s| s.video.registers.raw[0x2c] = 0x10);
    refused(&machine, |s| s.cpu.registers.flags = 1);
    refused(&machine, |s| s.cpu.micro.step = 1);
    refused(&machine, |s| s.sound.prescaler ^= 1);
    refused(&machine, |s| s.sound.variant = 0);
    refused(&machine, |s| s.audio = PsgMixer::SILENT);
    refused(&machine, |s| s.left.disc = 17);
    refused(&machine, |s| s.right.keys = 0x1000);
    // Pages belong to a mapped cartridge and banks to an Intellicart.
    refused(&machine, |s| s.slot = latches([1; 16], [0; 32]));
    refused(&machine, |s| {
        s.slot = latches([16; 16], top_intv::cartridge::rom::HOME_BANKS);
    });
    let bare = launch(PROFILE, None, 0);
    let paged = latches([1; 16], top_intv::cartridge::rom::HOME_BANKS);
    refused(&bare, |s| s.slot = paged);
    let mut scalars = machine.scalars();
    scalars.slot = paged;
    assert_eq!(Machine::validate(&scalars, machine.params()), Ok(()));
}

/// Latches with any contents, through their wire form.
fn latches(pages: [u8; 16], banks: [u8; 32]) -> Latches {
    let mut value = Latches::COLD;
    let bytes = [pages.as_slice(), &banks].concat();
    value.get(&mut bytes.as_slice()).unwrap();
    value
}

#[test]
fn a_cut_off_the_machine_cycle_is_refused() {
    let machine = launch(PROFILE, None, 0);
    let scalars = machine.scalars();
    for cut in [Time::md(45), Time::md(180), Time::odyssey2(0)] {
        assert!(Machine::validate_cut(&scalars, machine.params(), cut).is_err());
    }
}
