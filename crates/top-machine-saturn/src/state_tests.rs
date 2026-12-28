// SPDX-License-Identifier: MPL-2.0

use alloc::boxed::Box;
use alloc::format;
use alloc::vec;
use alloc::vec::Vec;

use top_saturn::map::BOOT_ROM_BYTES;
use top_smpc::Area;

use super::*;
use crate::machine_tests::{machine, machine_in, rom, transfer, until};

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

    file::assert_locked_layout(BOARD_CHUNK, 5, file::layout::<BoardV5>());
    file::assert_locked_layout(BOARD_CHUNK, 6, file::layout::<BoardV6>());
    file::assert_locked_layout(BOARD_CHUNK, 7, file::layout::<BoardV7>());
    let machine = machine(&vec![0; BOOT_ROM_BYTES as usize]);
    let mut seen = Witness::default();
    Machine::visit(&mut machine.scalars(), &mut seen).unwrap();
    assert_eq!(
        seen.0,
        [
            ([0, 0, 0, 0], *b"SABD"),
            ([1, 1, 0, 0], *b"SH2 "),
            ([1, 2, 0, 0], *b"SH2 "),
            ([2, 0, 0, 0], *b"SACU"),
            ([3, 0, 0, 0], *b"SASM"),
            ([4, 0, 0, 0], *b"SAV1"),
            ([5, 0, 0, 0], *b"SAV2"),
            ([6, 0, 0, 0], *b"SASP"),
            ([6, 1, 0, 0], *b"M68K"),
            ([7, 0, 0, 0], *b"SACD"),
        ]
    );
    let row = |&(tag, version, digest): &([u8; 4], u16, u64)| {
        format!("{:08x} {version} {digest:016x}", u32::from_be_bytes(tag))
    };
    let rows: Vec<_> = seen.1.iter().map(row).collect();
    let locks = [
        include_str!("../../../schemas/saturn.lock"),
        include_str!("../../../schemas/shared.lock"),
    ];
    for row in &rows {
        let registered = |lock: &&str| lock.lines().any(|line| line == row);
        assert!(locks.iter().any(registered), "{rows:#?}");
    }
}

#[test]
fn the_launch_is_part_of_the_identity() {
    let fingerprint = |area, first| {
        let mut rom = vec![0; BOOT_ROM_BYTES as usize];
        rom[0] = first;
        machine_in(area, &rom).params.identity().fingerprint
    };
    let stock = fingerprint(Area::Japan, 0);
    assert_eq!(stock, fingerprint(Area::Japan, 0));
    assert_ne!(stock, fingerprint(Area::Korea, 0));
    assert_ne!(stock, fingerprint(Area::Japan, 1));
    assert!(Machine::resource_table().closed(3));
}

/// The values are those of `top_state::file::PowerOn`, whose own tests pin
/// them.
#[test]
fn memory_starts_with_the_fill_of_its_size() {
    let mut machine = machine(&vec![0; BOOT_ROM_BYTES as usize]);
    machine.blocks_mut(power_on);
    let mut seen = Vec::new();
    machine.blocks(|block| {
        let id = block.id();
        let key = u16::from(id.key);
        for offset in [0, 63, 64, 0xFFF, block.len() / 2 + 65, block.len() - 1] {
            let at = offset as u64;
            let expected = if block.len() == 1 << 20 {
                POWER.page_byte(id.path, 1, key, at)
            } else {
                POWER.byte(id.path, 1, key, at)
            };
            assert_eq!(block.bytes()[offset], expected, "{id:?} {offset:#x}");
        }
        seen.push((id.path, id.key, block.len()));
    });
    assert!(seen.is_sorted_by(|left, right| left < right));
    let bytes: usize = seen.iter().map(|block| block.2).sum();
    let caches = 2 * 0x1000;
    let chips = 0x8_0000 + 2 * 0x4_0000 + 0x8_0000 + 0x1000 + 0x8_0000;
    assert_eq!(bytes, 2 * 0x10_0000 + caches + chips + 0x8000);
}

#[test]
fn a_transfer_that_should_have_run_is_refused() {
    // Between the outer buses, so the processors run on.
    let rom = rom(false, |code| {
        transfer(code, 0x0200_0000, 0x05E0_0000, 0x1000);
    });
    let mut machine = machine(&rom);
    until(&mut machine, |machine| {
        machine.devices.hw.board.dma_at.is_some()
    });
    for _ in 0..200 {
        machine.step().unwrap();
    }
    let now = machine.now();
    let mut scalars = Box::new(machine.scalars());
    let check = |s: &Scalars| Machine::validate_cut(s, &machine.params, now).is_ok();
    assert!(check(&scalars));
    let board = &mut scalars.board;
    let late = LocalTime::from_clocks(board.scu_free.clocks() - 100);
    (board.scu_free, board.dma_at) = (late, Some(late));
    assert!(Machine::validate(&scalars, &machine.params).is_ok());
    assert!(!check(&scalars));
}

/// The parts of the check that `validate` leaves to the cut.
#[test]
fn a_state_too_far_from_its_cut_is_refused() {
    let mut machine = machine(&rom(true, |_| {}));
    for _ in 0..5_000 {
        machine.step().unwrap();
    }
    let line = machine.devices.time.line();
    let now = machine.now();
    let scalars = Box::new(machine.scalars());
    let check = |cut| Machine::validate_cut(&scalars, &machine.params, cut).is_ok();
    assert!(check(now));
    assert!(check(Time::saturn(now.edge - line)));
    assert!(!check(Time::saturn(now.edge - 3 * line)));
    assert!(!check(Time::saturn(now.edge + line)));
    assert!(!check(Time::pippin(now.edge)));
    assert!(!check(Time::saturn(u64::MAX)));
}
