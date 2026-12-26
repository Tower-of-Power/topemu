// SPDX-License-Identifier: MPL-2.0

#[test]
fn atari_8_bit_machine_tag() {
    assert_eq!(top_systems::A8_MACHINE_TAG, *b"A8PC");
}

use top_state::{
    Pod, Stateful,
    file::{self, FileMachine, Schema, Visitor},
};
use top_systems::a8::{BoardProfile, Boot, Config, Machine, Model, RomImages, VideoStandard};

#[test]
fn a8_xegs_resource_and_cold_identity() {
    let rom = RomImages {
        os: Some(vec![0xaa; 0x4000].into()),
        basic: Some(vec![0xbb; 0x2000].into()),
        game: Some(vec![0xcc; 0x2000].into()),
    };
    let config = Config::default();
    let machine = Machine::new(config, rom.clone()).unwrap();
    assert!(Machine::resource_table().closed(1));
    assert_eq!(
        Machine::resource_table().fingerprint(),
        0x0d48_7824_eea1_38b4
    );
    let identity = machine.identity();
    assert_eq!(identity.behaviour_epoch, 1);
    assert_eq!(
        identity.fingerprint,
        0xe91b_e3af_1d3f_644a_a7b2_6479_6756_9ef7_u128.to_be_bytes()
    );

    let mut changed = config;
    changed.power.seed ^= 1;
    let new_seed = Machine::new(changed, rom.clone()).unwrap();
    assert_ne!(identity.fingerprint, new_seed.identity().fingerprint);
    let new_basic = Machine::new(
        config,
        RomImages {
            basic: Some(vec![0xbc; 0x2000].into()),
            ..rom.clone()
        },
    )
    .unwrap();
    assert_ne!(identity.fingerprint, new_basic.identity().fingerprint);
    let new_game = Machine::new(
        config,
        RomImages {
            game: Some(vec![0xcd; 0x2000].into()),
            ..rom.clone()
        },
    )
    .unwrap();
    assert_ne!(identity.fingerprint, new_game.identity().fingerprint);

    let pal = Config {
        profile: BoardProfile::new(Model::Xegs, VideoStandard::Pal, None).unwrap(),
        ..config
    };
    let new_region = Machine::new(pal, rom.clone()).unwrap();
    assert_ne!(identity.fingerprint, new_region.identity().fingerprint);
    let basic = Config {
        boot: Boot::Basic,
        ..config
    };
    let new_boot = Machine::new(basic, rom).unwrap();
    assert_ne!(identity.fingerprint, new_boot.identity().fingerprint);
}

#[test]
fn a8_xegs_file_instances_are_registered() {
    struct Witness(Vec<([u8; 4], [u8; 4], u16)>);

    impl Visitor for Witness {
        fn instance<T: Pod>(
            &mut self,
            path: [u8; 4],
            schema: &Schema<T>,
            _: &mut T,
        ) -> Result<(), file::Error> {
            file::assert_locked_layout(schema.tag, schema.version, file::layout::<T>());
            self.0.push((path, schema.tag, schema.version));
            Ok(())
        }

        fn reading(&self) -> bool {
            false
        }

        fn migrated(&mut self) {
            panic!("writing the registered layout should not migrate")
        }
    }

    let machine = Machine::new(
        Config::default(),
        RomImages {
            os: Some(vec![0; 0x4000].into()),
            ..RomImages::default()
        },
    )
    .unwrap();
    assert_eq!(Machine::CHUNK, *b"A8BD");
    assert_eq!(Machine::VERSION, 1);

    let mut layouts = Witness(Vec::new());
    Machine::visit(&mut machine.scalars(), &mut layouts).unwrap();
    assert_eq!(
        layouts.0,
        [
            ([0; 4], *b"A8BD", 1),
            ([1, 0, 0, 0], *b"6502", 1),
            ([2, 0, 0, 0], *b"ANTC", 1),
            ([3, 0, 0, 0], *b"POKY", 1),
            ([4, 0, 0, 0], *b"GTIA", 1),
            ([5, 0, 0, 0], *b"PIA ", 1),
            ([6, 0, 0, 0], *b"A8IO", 2),
            ([7, 0, 0, 0], *b"A8AV", 1),
            ([8, 0, 0, 0], *b"A8KB", 1),
            ([9, 0, 0, 0], *b"A8MP", 1),
            ([10, 0, 0, 0], *b"A8CT", 2),
        ]
    );
}
