// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};

use super::*;

const WITH_RAM: CartridgeBoard = CartridgeBoard::RomRam {
    ram_base: 0x2800,
    ram_len: 0x0800,
    light: false,
};

fn image(board: CartridgeBoard) -> Image {
    Image {
        board,
        rom: vec![0x2b; 0x600],
    }
}

fn launch(cartridge: Option<Image>) -> Machine {
    Machine::power_on(Model::FirstNtsc, Firmware::authored(&[]), cartridge).unwrap()
}

/// Records the instances and checks their layouts against the lock file.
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

#[test]
fn a_state_file_holds_the_chips_the_cartridge_has() {
    let before = [
        ([0, 0, 0, 0], *b"CHBD"),
        ([1, 0, 0, 0], *b"CHCP"),
        ([2, 1, 0, 0], *b"CHPS"),
        ([2, 2, 0, 0], *b"CHPS"),
        ([3, 0, 0, 0], *b"CHVD"),
        ([4, 0, 0, 0], *b"CHTN"),
        ([4, 0, 0, 0], *b"CHAU"),
        ([5, 0, 0, 0], *b"CHSL"),
    ];
    let after = [
        ([6, 0, 0, 0], *b"CHSW"),
        ([6, 1, 0, 0], *b"CHSW"),
        ([6, 2, 0, 0], *b"CHSW"),
    ];
    let set = [([5, 1, 0, 0], *b"CHPS"), ([5, 2, 0, 0], *b"CHPS")];
    let smi = [([5, 1, 0, 0], *b"CHSM")];
    for (cartridge, chips) in [
        (None, &[][..]),
        (Some(CartridgeBoard::Standard), &set),
        (Some(CartridgeBoard::RamAt20), &set),
        (Some(WITH_RAM), &smi),
    ] {
        let machine = launch(cartridge.map(image));
        let mut seen = Witness(Vec::new());
        machine
            .visit_configured(&mut machine.scalars(), &mut seen)
            .unwrap();
        assert_eq!(seen.0, [&before, chips, &after].concat());
    }
    let mut seen = Witness(Vec::new());
    Machine::visit(&mut launch(None).scalars(), &mut seen).unwrap();
    assert_eq!(seen.0.len(), before.len() + MAX_CHIPS + 1 + after.len());
    assert!(seen.0.is_sorted_by_key(|&(path, _)| path));
}

#[test]
fn the_launch_is_part_of_the_identity() {
    let fingerprint = |machine: Machine| machine.identity().fingerprint;
    let stock = fingerprint(launch(None));
    assert_eq!(stock, fingerprint(launch(None)));
    let other_firmware =
        Machine::power_on(Model::FirstNtsc, Firmware::authored(&[0x70]), None).unwrap();
    // The same ROM on every board, and one RAM range that differs.
    let boards = [
        CartridgeBoard::Standard,
        CartridgeBoard::RamAt20,
        CartridgeBoard::RamAt24,
        WITH_RAM,
        CartridgeBoard::RomRam {
            ram_base: 0x2800,
            ram_len: 0x0400,
            light: false,
        },
        CartridgeBoard::RomRam {
            ram_base: 0x2800,
            ram_len: 0x0800,
            light: true,
        },
        CartridgeBoard::Multi,
    ];
    let mut seen = vec![stock, fingerprint(other_firmware)];
    for board in boards {
        seen.push(fingerprint(launch(Some(image(board)))));
    }
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), 2 + boards.len());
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
    let mut machine = launch(Some(image(CartridgeBoard::Standard)));
    refused(&machine, |s| s.board.cycle_phi = 1);
    machine.run_until(1_001 * TICKS_PER_PHI, &mut ());
    refused(&machine, |s| s.board.phi += 1);
    refused(&machine, |s| s.board.cycle_phi = 0);
    refused(&machine, |s| s.board.cycle_phi = 7);
    refused(&machine, |s| s.video.line += 1);
    refused(&machine, |s| s.video.strobe = true);
    refused(&machine, |s| s.sound.select = 0x40);
    refused(&machine, |s| s.sound.charge = 1);
    refused(&machine, |s| s.first.address.has_dc1 = true);
    refused(&machine, |s| s.second.address.dc1 = 1);
    refused(&machine, |s| s.chips[1].interrupt.divider = 31);
    refused(&machine, |s| s.chips[1].interrupt.control = 4);
    // Units this cartridge does not have.
    refused(&machine, |s| s.chips[2].bus_latch = 1);
    refused(&machine, |s| s.smi.vector = 1);
    refused(&machine, |s| s.slot.light = true);
    refused(&machine, |s| s.slot.bank = 1);
    refused(&machine, |s| s.buttons.closed = 0x10);
    refused(&machine, |s| s.audio = PsgMixer::SILENT);

    let lit = launch(Some(image(WITH_RAM)));
    refused(&lit, |s| s.slot.bank = 1);
    refused(&lit, |s| s.smi.address.has_dc1 = false);
    refused(&lit, |s| s.chips[0].bus_latch = 1);
    let mut scalars = lit.scalars();
    scalars.slot.light = true;
    assert_eq!(Machine::validate(&scalars, lit.params()), Ok(()));

    let banked = launch(Some(image(CartridgeBoard::Multi)));
    refused(&banked, |s| s.slot.light = true);
}

#[test]
fn a_cut_off_the_processor_clock_is_refused() {
    let machine = launch(None);
    let scalars = machine.scalars();
    for cut in [Time::md(45), Time::md(90), Time::odyssey2(0)] {
        assert!(Machine::validate_cut(&scalars, machine.params(), cut).is_err());
    }
}
