// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};

use crate::{Cartridge, tests::media};

use super::*;

fn machine(model: Model, images: Media) -> Machine {
    Machine::new(model, images).unwrap()
}

#[test]
fn every_instance_is_registered_in_path_order() {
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

    let machine = machine(Model::Original, media(&[], &[]));
    assert_eq!(machine.identity().behaviour_epoch, 4);
    machine
        .params
        .with_file_identity(|id| assert_eq!(id.release, 4));
    let mut seen = Witness(Vec::new());
    Machine::visit(&mut machine.scalars(), &mut seen).unwrap();
    assert_eq!(
        seen.0,
        [
            ([0, 0, 0, 0], *b"GCBD", 1),
            ([1, 0, 0, 0], *b"SM85", 1),
            ([2, 0, 0, 0], *b"GCMC", 2),
            ([4, 0, 0, 0], *b"GCIN", 1),
            ([6, 0, 0, 0], *b"GCAV", 1),
        ]
    );
    let mut blocks = Vec::new();
    machine.blocks(|block| {
        assert_eq!(block.id().path, [0; 4]);
        blocks.push((block.id().key, block.class(), block.len()));
    });
    assert_eq!(
        blocks,
        [
            (1, top_state::MemClass::Volatile, 0x400),
            (2, top_state::MemClass::Volatile, 0x4000),
            (3, top_state::MemClass::Durable, 0x2000),
        ]
    );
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
    let refused: [fn(&mut Scalars); 9] = [
        |s| s.board.model = Model::PocketPro,
        |s| s.board.now = 1,
        |s| s.board.now = LONGEST_STEP,
        |s| s.path.level = crate::MAX_LEVEL + 1,
        |s| s.registers.sub_phase = HALF_TICKS_PER_SUB_PERIOD,
        |s| s.registers.timers[0].count = 9,
        |s| s.registers.clock.warm_up += 1,
        |s| s.registers.mmu.boot_prefetch = true,
        |s| s.registers.mmu.registers[0] = 1,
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

#[test]
fn gamecom_restore_reserves_the_same_step_margin_as_execution() {
    let machine = machine(Model::Original, media(&[], &[]));
    let mut scalars = machine.scalars();
    // The last legal cut is odd. The board may already be one tick ahead.
    scalars.board.now = GamecomTimebase::HORIZON;
    let validate = |edge| Machine::validate_cut(&scalars, &machine.params, Time::gamecom(edge));
    assert_eq!(validate(u64::MAX - 0x10_0000), Ok(()));
    assert_eq!(
        validate(GamecomTimebase::HORIZON),
        Err(StateError::InvalidScalar)
    );
}

/// Note 13. The external page can be zero both during and after the
/// one-byte overlap. The other four windows never switch the boot mapping.
#[test]
fn restore_accepts_every_mmu_page_before_and_after_the_prefetch() {
    let machine = machine(Model::Original, media(&[], &[]));
    for page in 0..=u8::MAX {
        let mut state = machine.scalars();
        for address in 0x25..=0x28 {
            state.registers.write(address, page);
        }
        assert!(!state.registers.mmu.external_boot);
        Machine::validate(&state, &machine.params).unwrap();
        state.registers.write(0x24, page);
        assert!(state.registers.mmu.external_boot);
        Machine::validate(&state, &machine.params).unwrap();
        assert!(state.registers.mmu.take_boot_prefetch());
        Machine::validate(&state, &machine.params).unwrap();
    }
}
