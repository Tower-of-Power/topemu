// SPDX-License-Identifier: MPL-2.0

extern crate std;

use std::{vec, vec::Vec};

use super::*;
use crate::SaveType;

fn machine(model: Model, mapper: Mapper) -> Machine {
    let rom = vec![0; 0x1_0000].into_boxed_slice();
    let cartridge = Cartridge::new(rom, mapper, SaveType::Ram { bytes: 0x8000 });
    Machine::new(model, cartridge, None)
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

    let machine = machine(Model::Sphinx, Mapper::Bandai2003);
    let mut seen = Witness(Vec::new(), Vec::new());
    Machine::visit(&mut machine.scalars(), &mut seen).unwrap();
    assert_eq!(
        seen.0,
        [
            ([0, 0, 0, 0], *b"WSBD"),
            ([1, 0, 0, 0], *b"V30M"),
            ([2, 0, 0, 0], *b"WSVI"),
            ([3, 0, 0, 0], *b"WSSU"),
            ([4, 0, 0, 0], *b"WSIC"),
            ([5, 0, 0, 0], *b"WSKY"),
            ([6, 0, 0, 0], *b"WSSR"),
            ([7, 0, 0, 0], *b"WSEE"),
            ([8, 0, 0, 0], *b"WSMP"),
            ([8, 1, 0, 0], *b"WSEE"),
            ([8, 2, 0, 0], *b"WSRT"),
            ([8, 3, 0, 0], *b"WSFL"),
        ]
    );
    for (tag, version, digest) in seen.1 {
        file::assert_locked_layout(tag, version, digest);
    }
    assert!(Machine::resource_table().closed(1));
}

#[test]
fn an_impossible_state_is_refused() {
    let machine = machine(Model::Sphinx, Mapper::Bandai2003);
    let check = |cut, change: fn(&mut Scalars)| {
        let mut scalars = machine.scalars();
        change(&mut scalars);
        Machine::validate_cut(&scalars, &machine.params, Time::ngp(cut))
    };
    assert_eq!(check(0, |_| {}), Ok(()));
    let refused: [fn(&mut Scalars); 18] = [
        |s| s.board.model = Model::Aswan,
        |s| s.board.line_clock = timing::CLOCKS_PER_LINE,
        |s| s.board.field_start = 1,
        |s| s.board.field_before = 1,
        |s| s.board.wait = LONGEST_STEP,
        |s| s.board.moving = true,
        // A transfer without a word, then one in mono mode.
        |s| s.board.ports[0x48] = 0x80,
        |s| {
            s.board.ports[0x48] = 0x80;
            s.board.ports[0x46] = 2;
        },
        |s| s.board.ports[0x42] = 0x10,
        |s| s.board.clock = u64::MAX,
        |s| s.board.clock = u64::from(LONGEST_STEP),
        |s| s.cpu.regs.flags = 0,
        |s| s.cpu.chip = top_v30mz::Chip::Aswan,
        |s| s.sound.dma.source = 0x10_0000,
        |s| s.keys.select = 1,
        |s| s.clock.clock = None,
        |s| s.flash.protected = 1,
        // Non-KARNAK board must keep KARNAK state at power-on.
        |s| s.mapper.karnak.write_control(0x80),
    ];
    for (index, change) in refused.into_iter().enumerate() {
        assert!(check(0, change).is_err(), "change {index}");
    }
    // The machine is never behind its cut, and time has one domain.
    assert!(check(1, |_| {}).is_err());
    assert_eq!(check(1, |s| s.board.clock = 1), Ok(()));
    let foreign = Time::md(0);
    assert!(Machine::validate_cut(&machine.scalars(), &machine.params, foreign).is_err());
}

/// Port values no program can leave behind do not stop the machine.
#[test]
fn a_strange_state_runs() {
    for model in [Model::Aswan, Model::Sphinx, Model::Sphinx2] {
        for value in [0xFF, 0x7F, 0x80, 0x55] {
            let mut machine = machine(model, Mapper::Bandai2001);
            let mut scalars = machine.scalars();
            for index in (0..SOC_PORTS).filter(|index| !(0x40..=0x48).contains(index)) {
                scalars.board.ports[index] = value;
            }
            scalars.board.system = [value; 2];
            assert_eq!(Machine::validate(&scalars, &machine.params), Ok(()));
            machine.load_scalars(&scalars);
            for _ in 0..40_000 {
                machine.step();
            }
        }
    }
}

#[test]
fn karnak_board_accepts_active_karnak_state_and_refuses_rtc_clock() {
    let mut machine = machine(Model::Aswan, Mapper::Karnak);
    machine.board.cartridge.write_port(0xD6, 0x85, 0);
    machine.board.cartridge.write_port(0xD8, 0x72, 0);
    let mut scalars = machine.scalars();
    assert_eq!(Machine::validate(&scalars, &machine.params), Ok(()));
    // KARNAK never carries an S-3511A clock.
    scalars.clock.clock = Some(top_wswan::rtc::new_clock());
    assert!(Machine::validate(&scalars, &machine.params).is_err());
}
