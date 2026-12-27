// SPDX-License-Identifier: MPL-2.0

use alloc::vec::Vec;

use top_cd32::CHIP_RAM_BYTES;
use top_m68020::ea::Size;

use super::*;
use crate::LaunchError;
use crate::testing::{console, launch, open_read, open_write, steps};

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

    let machine = Machine::new(launch(Standard::Pal)).unwrap();
    let mut seen = Witness(Vec::new(), Vec::new());
    Machine::visit(&mut machine.scalars(), &mut seen).unwrap();
    assert!(seen.0.windows(2).all(|pair| pair[0].0 < pair[1].0));
    assert_eq!(seen.0.len(), 11);
    let missing: Vec<_> = seen
        .1
        .iter()
        .filter_map(|&(tag, version, digest)| {
            let row = alloc::format!("{:08x} {version} {digest:016x}", u32::from_be_bytes(tag));
            let lock = if tag.starts_with(b"C3") {
                include_str!("../../../schemas/cd32.lock")
            } else {
                include_str!("../../../schemas/shared.lock")
            };
            (!lock.lines().any(|line| line == row)).then_some(row)
        })
        .collect();
    assert!(missing.is_empty(), "{missing:#?}");
}

#[test]
fn the_launch_is_part_of_the_identity() {
    let fingerprint = |change: fn(&mut crate::Launch)| {
        let mut launch = launch(Standard::Pal);
        change(&mut launch);
        Machine::new(launch).unwrap().identity().fingerprint
    };
    let stock = fingerprint(|_| {});
    assert_eq!(stock, fingerprint(|_| {}));
    let others = [
        fingerprint(|launch| launch.standard = Standard::Ntsc),
        fingerprint(|launch| launch.kickstart[0x5000] ^= 1),
        fingerprint(|launch| launch.extended[0x5000] ^= 1),
    ];
    for (index, other) in others.iter().enumerate() {
        assert_ne!(stock, *other);
        assert!(!others[..index].contains(other));
    }
    assert!(Machine::resource_table().closed(1));
}

#[test]
fn a_rom_of_another_size_does_not_start() {
    let mut launch = launch(Standard::Pal);
    launch.extended = alloc::vec![0; 0x4_0000].into();
    assert_eq!(
        Machine::new(launch).err(),
        Some(LaunchError::RomSize(0x4_0000))
    );
}

#[test]
fn memory_starts_with_the_fill_of_the_kernel() {
    let machine = Machine::new(launch(Standard::Pal)).unwrap();
    let power = PowerOn::default();
    assert_eq!(machine.chip_ram().len(), CHIP_RAM_BYTES);
    for at in [0, 63, 64, 4096, 0x12_3456, CHIP_RAM_BYTES - 1] {
        assert_eq!(
            machine.chip_ram()[at],
            power.page_byte([0; 4], 1, 1, at as u64)
        );
    }
    assert!(machine.save_bytes().iter().all(|&byte| byte == 0xFF));
}

#[test]
fn an_impossible_state_is_refused() {
    let mut machine = console(Standard::Pal);
    let clock = machine.time().colour_clock();
    let check = |machine: &Machine, cut, change: fn(&mut Scalars)| {
        let mut scalars = machine.scalars();
        change(&mut scalars);
        Machine::validate_cut(&scalars, &machine.params, Time::cd32(cut)).is_ok()
    };
    let next = machine.board.next;
    // A cut belongs to the step that comes at it or after it.
    for (cut, valid) in [
        (next, true),
        (next + 1, false),
        (next - clock + 1, true),
        (next - clock, false),
    ] {
        assert_eq!(check(&machine, cut, |_| {}), valid);
    }
    let refused: [fn(&mut Scalars); 10] = [
        |s| s.board.next += 1,
        |s| s.board.e_phase = (s.board.e_phase + 1) % 5,
        |s| s.board.fire = 1,
        |s| s.board.adapter.left = 1,
        |s| s.alice.access.open = true,
        |s| s.alice.ntsc = true,
        |s| s.save_chip.left = 1,
        |s| {
            s.lisa.pipeline.entries[0] = top_aga::lisa::pipeline::PipelineEntry {
                kind: top_aga::lisa::pipeline::WriteKind::Color,
                index: 0,
                elapsed: top_aga::lisa::pipeline::DELAY_COLOR + 1,
                data: 0,
            };
            s.lisa.pipeline.len = 1;
        },
        |s| {
            s.lisa.pipeline.entries[0] = top_aga::lisa::pipeline::PipelineEntry {
                kind: top_aga::lisa::pipeline::WriteKind::Color,
                index: 0,
                elapsed: 2,
                data: 0,
            };
            s.lisa.pipeline.entries[1] = top_aga::lisa::pipeline::PipelineEntry {
                kind: top_aga::lisa::pipeline::WriteKind::Color,
                index: 0,
                elapsed: 5,
                data: 0,
            };
            s.lisa.pipeline.len = 2;
        },
        |s| {
            s.lisa.pipeline.entries[1] = top_aga::lisa::pipeline::PipelineEntry::word(
                top_aga::lisa::pipeline::WriteKind::BplCon1,
                0,
                1,
            );
        },
    ];
    for change in refused {
        assert!(!check(&machine, next, change));
    }
    assert!(Machine::validate_cut(&machine.scalars(), &machine.params, Time::md(next)).is_err());

    // The transfer and what it waits for belong together.
    open_write(&mut machine, 0x0010_0000, Size::Long, 1);
    assert!(check(&machine, next, |_| {}));
    let refused: [fn(&mut Scalars); 4] = [
        |s| s.alice.access.open = false,
        |s| s.cpu.bus.transfer = None,
        |s| s.cpu.bus.transfer.as_mut().unwrap().size = 3,
        |s| s.cpu.bus.transfer.as_mut().unwrap().size = 2,
    ];
    for change in refused {
        assert!(!check(&machine, next, change));
    }
    steps(&mut machine, 5);
    open_read(&mut machine, 0x00BF_E001, Size::Byte);
    let next = machine.board.next;
    assert!(check(&machine, next, |_| {}));
    assert!(!check(&machine, next, |s| s.board.adapter.left -= 1));
}
