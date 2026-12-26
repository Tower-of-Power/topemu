// SPDX-License-Identifier: MPL-2.0

extern crate alloc;

use alloc::{vec, vec::Vec};

use top_coleco::memory::FIRMWARE_LEN;

use super::*;

const BANK: usize = 0x4000;

fn machine(expansion: Expansion, cartridge: Cartridge, seed: u64) -> Machine {
    let mut config = Config {
        expansion,
        ..Config::default()
    };
    config.power.seed ^= seed;
    Machine::new(config, Some(vec![0; FIRMWARE_LEN].into()), cartridge).unwrap()
}

fn mega() -> Cartridge {
    Cartridge::MegaCart(MegaCart::new(vec![0; 8 * BANK].into()).unwrap())
}

fn refused(machine: &Machine, change: impl FnOnce(&mut Scalars)) {
    let cut = Time::md(0);
    let mut scalars = machine.scalars();
    assert_eq!(
        Machine::validate_cut(&scalars, &machine.params, cut),
        Ok(())
    );
    change(&mut scalars);
    assert!(Machine::validate_cut(&scalars, &machine.params, cut).is_err());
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

    let machine = machine(Expansion::None, Cartridge::Empty, 0);
    let mut seen = Witness(Vec::new());
    Machine::visit(&mut machine.scalars(), &mut seen).unwrap();
    assert_eq!(
        seen.0,
        [
            ([0, 0, 0, 0], *b"CLBD"),
            ([1, 0, 0, 0], *b"Z80 "),
            ([2, 0, 0, 0], *b"TIVD"),
            ([3, 0, 0, 0], *b"PSG "),
            ([4, 0, 0, 0], *b"CLCT"),
            ([4, 1, 0, 0], *b"CLEE"),
            ([5, 1, 0, 0], *b"CLSG"),
            ([5, 1, 1, 0], *b"CLAY"),
            ([6, 0, 0, 0], *b"CLCN"),
            ([7, 0, 0, 0], *b"CLAU"),
            ([8, 0, 0, 0], *b"CLIN"),
            ([9, 0, 0, 0], *b"CLRS"),
        ]
    );
}

#[test]
fn the_launch_is_part_of_the_identity() {
    let fingerprint = |machine: Machine| machine.identity().fingerprint;
    let stock = fingerprint(machine(Expansion::None, Cartridge::Empty, 0));
    assert_eq!(
        stock,
        fingerprint(machine(Expansion::None, Cartridge::Empty, 0))
    );
    for other in [
        machine(Expansion::SuperGameModule, Cartridge::Empty, 0),
        machine(Expansion::None, mega(), 0),
        machine(Expansion::None, Cartridge::Empty, 1),
    ] {
        assert_ne!(stock, fingerprint(other));
    }
    assert!(Machine::resource_table().closed(1));
}

#[test]
fn a_state_of_another_machine_is_refused() {
    let bare = machine(Expansion::None, Cartridge::Empty, 0);
    let latches = || Some(SgmState::POWER_ON);
    refused(&bare, |s| s.module.latches = latches());
    refused(&bare, |s| s.module_sound.selector = 1);
    refused(&bare, |s| s.cartridge.mega = Some(MegaCartState::POWER_ON));
    let banked = machine(Expansion::SuperGameModule, mega(), 0);
    refused(&banked, |s| s.module.latches = None);
    refused(&banked, |s| s.cartridge.mega = None);
    // Bank 8 of an eight-bank image.
    refused(&banked, |s| {
        let mut sixteen = MegaCart::new(vec![0; 16 * BANK].into()).unwrap();
        let _ = sixteen.access(0xffc8, top_coleco::cart::Access::Read);
        s.cartridge.mega = Some(sixteen.state());
    });
}

#[test]
fn activision_identity_includes_the_part_and_requires_matching_pins() {
    let fitted = |part| {
        let board = top_coleco::cart::Activision::new(vec![0; 4 * BANK].into(), part).unwrap();
        machine(Expansion::None, Cartridge::Activision(board), 0)
    };
    let mut cart = fitted(Some(EepromPart::C24c08));
    for other in [None, Some(EepromPart::C24c02), Some(EepromPart::C24c256)] {
        assert_ne!(
            cart.identity().fingerprint,
            fitted(other).identity().fingerprint
        );
    }
    cart.board
        .write_memory(top_coleco::cart::Activision::SDA_LOW, 0);
    refused(&cart, |s| s.eeprom = EepromState::cold());
    let active = cart.scalars().eeprom;
    refused(&fitted(None), |s| s.eeprom = active);
}

#[test]
fn an_impossible_board_is_refused() {
    let machine = machine(Expansion::None, Cartridge::Empty, 0);
    // Two units on one connector, and a roller beside a hand controller.
    refused(&machine, |s| {
        s.controllers.ports[0].driving = Some(DrivingModule::RELEASED);
    });
    refused(&machine, |s| s.controllers.roller = Some(Roller::RELEASED));
    // A firing edge without its interrupt level, and one in the future.
    refused(&machine, |s| s.board.fired[0] = Some(0));
    refused(&machine, |s| s.board.fired[1] = Some(1));
}
