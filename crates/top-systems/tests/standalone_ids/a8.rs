// SPDX-License-Identifier: MPL-2.0

#[test]
fn atari_8_bit_machine_tag() {
    assert_eq!(top_systems::A8_MACHINE_TAG, *b"A8PC");
}

use top_state::{
    Pod, Stateful,
    file::{self, FileMachine, Schema, Visitor},
};
use top_systems::a8::{Config, Machine, RomImages};

#[test]
fn a8_xl_xe_resource_and_cold_identity() {
    let rom = RomImages {
        os: Some(vec![0xaa; 0x4000].into()),
        basic: Some(vec![0xbb; 0x2000].into()),
        game: None,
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
        0x2a27_be81_8807_6f61_2abf_37a3_1daa_e472_u128.to_be_bytes()
    );

    let mut changed = config;
    changed.power.seed ^= 1;
    let new_seed = Machine::new(changed, rom.clone()).unwrap();
    assert_ne!(identity.fingerprint, new_seed.identity().fingerprint);
    let new_basic = Machine::new(
        config,
        RomImages {
            basic: Some(vec![0xbc; 0x2000].into()),
            ..rom
        },
    )
    .unwrap();
    assert_ne!(identity.fingerprint, new_basic.identity().fingerprint);
}

#[test]
fn a8_xl_xe_file_instances_are_registered() {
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
    assert_eq!(layouts.0[0], ([0; 4], *b"A8BD"));
    assert_eq!(layouts.0[5], ([5, 0, 0, 0], *b"PIA "));
    assert_eq!(layouts.0[6], ([6, 0, 0, 0], *b"A8IO"));
    assert_eq!(layouts.0[7], ([7, 0, 0, 0], *b"A8AV"));
    assert_eq!(layouts.0.len(), 8);
    assert!(layouts.0.windows(2).all(|pair| pair[0].0 < pair[1].0));
}
