// SPDX-License-Identifier: MPL-2.0

use alloc::vec::Vec;

use top_n64::map::RDRAM_BYTES;

use super::*;
use crate::testing::Program;
use crate::{FlashModel, Launch};

fn launch() -> Launch {
    let mut program = Program::default();
    program.idle();
    program.launch()
}

fn machine() -> Machine {
    Machine::new(launch()).unwrap()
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
    Machine::visit(&mut machine().scalars(), &mut seen).unwrap();
    assert!(seen.0.windows(2).all(|pair| pair[0].0 < pair[1].0));
    assert_eq!(seen.0.len(), 26);
    assert!(seen.0.iter().all(|(_, tag)| tag.starts_with(b"N6")));
    let rows: Vec<_> = seen
        .1
        .iter()
        .map(|&(tag, version, digest)| {
            alloc::format!("{:08x} {version} {digest:016x}", u32::from_be_bytes(tag))
        })
        .collect();
    let lock = include_str!("../../../schemas/n64.lock");
    for row in &rows {
        assert!(lock.lines().any(|line| line == row), "{rows:#?}");
    }
}

#[test]
fn the_launch_is_part_of_the_identity() {
    let fingerprint = |change: fn(&mut Launch)| {
        let mut launch = launch();
        change(&mut launch);
        Machine::new(launch).unwrap().identity().fingerprint
    };
    let stock = fingerprint(|_| {});
    assert_eq!(stock, fingerprint(|_| {}));
    let others = [
        fingerprint(|launch| launch.standard = Standard::Pal),
        fingerprint(|launch| launch.expansion_pak = true),
        fingerprint(|launch| launch.boot = crate::Boot::Rom([0; 1984].into())),
        fingerprint(|launch| launch.cartridge[0x2000] ^= 1),
        fingerprint(|launch| launch.chip = Some(Cic::Nus6103)),
        fingerprint(|launch| launch.save = SaveKind::Flash(FlashModel::Mx29L1100)),
        fingerprint(|launch| launch.save = SaveKind::Flash(FlashModel::Mx29L1101B)),
        fingerprint(|launch| launch.clock = true),
    ];
    for (index, other) in others.iter().enumerate() {
        assert_ne!(stock, *other);
        assert!(!others[..index].contains(other));
    }
    // ADR-0069 S6: start date and seconds away never enter the identity.
    let with_clock = fingerprint(|launch| launch.clock = true);
    assert_eq!(
        with_clock,
        fingerprint(|launch| {
            launch.clock = true;
            launch.clock_start = top_time::civil::CivilTime::new(1_709_296_496).unwrap();
            launch.clock_away = Some(12_345);
        })
    );
    assert!(Machine::resource_table().closed(1));
}

#[test]
fn what_does_not_start() {
    use crate::LaunchError::{Boot, CartridgeSize};
    use top_n64::boot::Refusal;

    let refusal = |change: fn(&mut Launch)| {
        let mut launch = launch();
        change(&mut launch);
        Machine::new(launch).err()
    };
    assert_eq!(refusal(|_| {}), None);
    assert_eq!(
        refusal(|launch| launch.chip = None),
        Some(Boot(Refusal::UnknownBootCode))
    );
    assert_eq!(
        refusal(|launch| launch.chip = Some(Cic::Nus6105)),
        Some(Boot(Refusal::NeedsBootRom))
    );
    assert_eq!(
        refusal(|launch| launch.cartridge = [0; 0xfff].into()),
        Some(CartridgeSize(0xfff))
    );
}

/// Crate note 11. The large block takes the fill by page, the ninth bits of a
/// console without the expansion take the other one.
#[test]
fn memory_starts_with_the_fill_of_the_kernel() {
    let machine = machine();
    let power = PowerOn::default();
    let [bytes, ninth] = machine.board().ram.blocks();
    assert_eq!(bytes.len(), RDRAM_BYTES);
    for at in [0, 63, 64, 4096, 0x12_3456, RDRAM_BYTES - 1] {
        assert_eq!(
            bytes.get(at),
            Some(power.page_byte([0; 4], 1, 1, at as u64))
        );
    }
    for at in [0, 4097, ninth.len() - 1] {
        assert_eq!(ninth.get(at), Some(power.byte([0; 4], 1, 2, at as u64)));
    }
}

#[test]
fn an_impossible_state_is_refused() {
    let machine = machine();
    let check = |cut, change: fn(&mut Scalars)| {
        let mut scalars = machine.scalars();
        change(&mut scalars);
        Machine::validate_cut(&scalars, &machine.params, Time::n64(cut))
    };
    assert_eq!(check(0, |_| {}), Ok(()));
    let refused: [fn(&mut Scalars); 7] = [
        |s| s.board.schedule.set(Unit::Video, NEVER),
        |s| s.board.peripheral.limit = 129,
        |s| s.display.time = 1,
        // A command of one word is complete with it.
        |s| s.display.commands.count = 1,
        |s| s.display.commands.count = 200,
        |s| s.clock.time = 1,
        |s| s.clock.cycles = u32::try_from(top_n64::clock::RCP_HZ).unwrap(),
    ];
    for change in refused {
        assert!(check(0, change).is_err());
    }
    // The parts and the sound belong to the cut.
    assert!(check(1, |_| {}).is_err());
    let other = Time::md(0);
    assert!(Machine::validate_cut(&machine.scalars(), &machine.params, other).is_err());
}
