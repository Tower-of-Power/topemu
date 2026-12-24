// SPDX-License-Identifier: MPL-2.0

use alloc::vec;
use alloc::vec::Vec;

use top_aga::regs::Reg;
use top_aga::slot::{BLTEN, COPEN, DMAEN};
use top_core::{Play, RunOutcome};
use top_m68020::ea::Size;
use top_state::Stateful;
use top_time::Cd32Timebase;

use super::*;
use crate::slot;
use crate::testing::{console, launch, open_read, open_write, store, write_register};
use crate::{Buttons, Standard};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

fn system(standard: Standard) -> System<Cd32> {
    Cd32::power_on(launch(standard), INSTANCE).unwrap()
}

fn run(system: &mut System<Cd32>, target: Time) {
    let mut recovery = system.slot();
    assert_eq!(
        system.run_until(&mut Play, target, &mut recovery),
        RunOutcome::Reached(target)
    );
}

fn hashes(machine: &Machine) -> Vec<u64> {
    let mut hashes = Vec::new();
    Machine::scalar_instances(&machine.scalars(), |_, _, hash| hashes.push(hash));
    hashes.push(xxh64(0, machine.chip_ram()));
    hashes.push(xxh64(0, machine.save_bytes()));
    hashes
}

/// Copies the saved form into a new console.
fn restored(machine: &Machine, standard: Standard) -> Machine {
    let scalars = machine.scalars();
    assert_eq!(Machine::validate(&scalars, &machine.params), Ok(()));
    let mut other = Machine::new(launch(standard)).unwrap();
    other.load_scalars(&scalars);
    let mut blocks = Vec::new();
    machine.blocks(|block| blocks.push(block.bytes().to_vec()));
    let mut blocks = blocks.into_iter();
    other.blocks_mut(|block| assert!(block.write(0, &blocks.next().unwrap())));
    other
}

/// Transfers of the processor to every kind of unit, over a Copper list that
/// waits and a blit. The next one opens in the step after the end of the last.
fn drive(machine: &mut Machine, index: &mut usize) {
    if machine.cpu.bus.transfer.is_none() {
        match *index % 8 {
            0 => open_write(machine, 0x0010_0003, Size::Long, 0x1234_5678),
            1 => open_read(machine, 0x00BF_ED01, Size::Byte),
            2 => open_read(machine, 0x0010_0001, Size::Long),
            3 => open_write(machine, 0x00DF_F180, Size::Long, 0x0123_0456),
            4 => open_read(machine, 0x00F8_0101, Size::Long),
            5 => open_write(machine, 0x00BF_D400, Size::Word, 0x5500),
            6 => open_read(machine, 0x00B8_0030, Size::Long),
            _ => open_write(machine, 0x00DF_F058, Size::Word, 0x0044),
        }
        *index += 1;
    }
    slot::step(machine);
}

/// ADR-0057, acceptance tests: a cut inside a transfer, between its parts,
/// while it waits for a slot or for the E clock, inside a blit and at a wait of
/// the Copper.
#[test]
fn a_run_goes_on_from_any_cut() {
    const STEPS: usize = 400;
    for standard in [Standard::Pal, Standard::Ntsc] {
        let mut machine = console(standard);
        store(
            &mut machine,
            0x1000,
            &[0x0180, 0x0ABC, 0x0201, 0xFFFE, 0x0182, 7],
        );
        for (reg, value) in [
            (Reg::COP1LCL, 0x1000),
            (Reg::BLTCON0, 0x09F0),
            (Reg::BLTAPTL, 0x4000),
            (Reg::BLTDPTL, 0x5000),
            (Reg::DMACON, 0x8000 | DMAEN | COPEN | BLTEN),
            (Reg::COPJMP1, 0),
        ] {
            write_register(&mut machine, reg, value);
        }
        let start = restored(&machine, standard);
        let mut expected = Vec::new();
        let mut opened = 0;
        for _ in 0..STEPS {
            drive(&mut machine, &mut opened);
            expected.push(hashes(&machine));
        }
        assert!(opened > 16);
        // Every step starts from a saved copy of the step before it.
        let mut machine = start;
        let mut opened = 0;
        for hash in &expected {
            machine = restored(&machine, standard);
            drive(&mut machine, &mut opened);
            assert_eq!(hashes(&machine), *hash);
        }
    }
}

#[test]
fn a_state_file_restores_the_run() {
    let mut first = system(Standard::Pal);
    let port = DevicePath::port(0);
    first.cd32_plug(port, Some(Device::Pad)).unwrap();
    let held = Held {
        directions: crate::direction::UP,
        buttons: Buttons(Buttons::RED),
    };
    first.cd32_set_held(port, held).unwrap();
    first.cd32_set_save(&[0x5A; 1024]).unwrap();
    // Between two steps, and inside the first transfer.
    run(&mut first, Time::cd32(113_144 + 17));
    let mut scratch = first.state_scratch();
    let (bytes, entries) = first.cd32_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = first.cd32_save_file(&mut file, &mut scratch).unwrap();

    let mut second = system(Standard::Pal);
    let mut directory = Directory::new(entries);
    second
        .cd32_load_file(&file[..length], &mut scratch, &mut directory)
        .unwrap();
    assert_eq!(second.cut(), first.cut());
    let end = Time::cd32(113_144 * 500);
    run(&mut first, end);
    run(&mut second, end);
    assert_eq!(hashes(first.machine()), hashes(second.machine()));
    assert_eq!(second.machine().save_bytes(), [0x5A; 1024]);
    assert_eq!(second.machine().device(port), Some(Device::Pad));

    // The other standard is another console.
    let mut other = system(Standard::Ntsc);
    assert!(
        other
            .cd32_load_file(&file[..length], &mut scratch, &mut directory)
            .is_err()
    );
}

#[test]
fn the_host_gets_an_error_for_what_is_not_there() {
    let mut system = system(Standard::Pal);
    let port = DevicePath::port(0);
    assert_eq!(
        system.cd32_set_held(port, Held::NOTHING),
        Err(HostError::Path)
    );
    system.cd32_plug(port, Some(Device::Mouse)).unwrap();
    assert_eq!(system.cd32_move_mouse(port, [3, -3]), Ok(()));
    system.cd32_plug(port, Some(Device::Pad)).unwrap();
    assert_eq!(system.cd32_move_mouse(port, [3, -3]), Err(HostError::Path));
    assert_eq!(
        system.cd32_plug(DevicePath::port(2), None),
        Err(HostError::Path)
    );
    assert_eq!(system.cd32_set_save(&[0; 100]), Err(HostError::Size));
    run(&mut system, Time::cd32(1_000_000));
    assert_eq!(system.cd32_reset(), Ok(()));
    run(&mut system, Time::cd32(3_000_000));
}

#[test]
fn a_run_does_not_cross_the_horizon() {
    let mut system = system(Standard::Pal);
    let mut recovery = system.slot();
    for target in [
        Time::cd32(Cd32Timebase::HORIZON),
        Time::cd32(u64::MAX),
        Time::md(5),
    ] {
        assert_eq!(
            system.run_until(&mut Play, target, &mut recovery),
            RunOutcome::InvalidTarget
        );
    }
    assert_eq!(system.cut(), Time::cd32(0));
}
