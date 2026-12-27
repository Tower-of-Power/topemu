// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};

use crate::{Cartridge, tests::media};

use super::*;

fn machine(model: Model, images: Media) -> Machine {
    Machine::new(model, images).unwrap()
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

    let machine = machine(Model::Original, media(&[], &[]));
    assert_eq!(machine.identity().behaviour_epoch, 4);
    machine
        .params
        .with_file_identity(|id| assert_eq!(id.release, 4));
    let mut seen = Witness(Vec::new(), Vec::new());
    Machine::visit(&mut machine.scalars(), &mut seen).unwrap();
    assert_eq!(
        seen.0,
        [
            ([0, 0, 0, 0], *b"GCBD"),
            ([1, 0, 0, 0], *b"SM85"),
            ([2, 0, 0, 0], *b"GCMC"),
            ([4, 0, 0, 0], *b"GCIN"),
            ([6, 0, 0, 0], *b"GCAV"),
        ]
    );
    for (tag, version, digest) in seen.1 {
        file::assert_locked_layout(tag, version, digest);
    }
}

#[test]
fn the_launch_is_part_of_the_identity() {
    let fingerprint = |model, images| machine(model, images).identity().fingerprint;
    let stock = fingerprint(Model::Original, media(&[], &[]));
    assert_eq!(stock, fingerprint(Model::Original, media(&[], &[])));
    let rom = || Some(Cartridge::new(vec![0; 0x8000].into()).unwrap());
    let mut first = media(&[], &[]);
    first.cartridges[0] = rom();
    let mut second = media(&[], &[]);
    second.cartridges[1] = rom();
    let others = [
        fingerprint(Model::PocketPro, media(&[], &[])),
        fingerprint(Model::Original, media(&[0xf1], &[])),
        fingerprint(Model::Original, first),
        fingerprint(Model::Original, second),
    ];
    for (index, other) in others.iter().enumerate() {
        assert_ne!(stock, *other);
        assert!(!others[..index].contains(other));
    }
    assert!(Machine::resource_table().closed(1));
}

#[test]
fn an_impossible_state_is_refused() {
    let machine = machine(Model::Original, media(&[], &[]));
    let check = |cut, change: fn(&mut Scalars)| {
        let mut scalars = machine.scalars();
        change(&mut scalars);
        Machine::validate_cut(&scalars, &machine.params, Time::gamecom(cut))
    };
    assert_eq!(check(0, |_| {}), Ok(()));
    let refused: [fn(&mut Scalars); 7] = [
        |s| s.board.model = Model::PocketPro,
        |s| s.board.now = 1,
        |s| s.board.now = LONGEST_STEP,
        |s| s.path.level = crate::MAX_LEVEL + 1,
        |s| s.registers.sub_phase = HALF_TICKS_PER_SUB_PERIOD,
        |s| s.registers.timers[0].count = 9,
        |s| s.registers.clock.warm_up += 1,
    ];
    for change in refused {
        assert!(check(0, change).is_err());
    }
    // The machine is never behind its cut.
    assert!(check(2, |_| {}).is_err());
    assert_eq!(check(1, |s| s.board.now = 2), Ok(()));
    let other = Time::md(0);
    assert!(Machine::validate_cut(&machine.scalars(), &machine.params, other).is_err());
}
