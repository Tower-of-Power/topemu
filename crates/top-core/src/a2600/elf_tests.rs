// SPDX-License-Identifier: MPL-2.0
//! Full-`System` runs of the ELF cartridge (issue #425): the board OR of the drive byte, a kernel
//! written with the bus-stuffing functions, and the savestate forms. The program is
//! `testroms/a2600/elf/kernel.s`, assembled with LLVM into a relocatable object that is
//! committed with its checksum.
use alloc::{vec, vec::Vec};

use super::tests::{boot, check_splits, play};
use super::*;

const KERNEL: &[u8] = include_bytes!("../../../../testroms/a2600/elf/kernel.eo");
const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

fn config() -> Config {
    Config {
        scheme: Scheme::Elf,
        ..Config::default()
    }
}

#[test]
fn the_board_ors_the_drive_into_every_cycle_the_cartridge_does_not_answer() {
    #[derive(Default)]
    struct Driver {
        drive: u8,
        transfers: Vec<(Proposal, u8)>,
    }
    impl Cartridge for Driver {
        fn read(&mut self, _: u16, residue: u8) -> u8 {
            residue ^ 0xff
        }
        fn peek(&self, _: u16, residue: u8) -> u8 {
            residue ^ 0xff
        }
        fn data(&mut self, cycle: Proposal, data: u8) {
            self.transfers.push((cycle, data));
        }
        fn drive(&self) -> Option<u8> {
            Some(self.drive)
        }
    }
    let mut machine = boot(Config::default(), &super::tests::program(&[0x02]));
    let m = &mut machine.machine.sys;
    let mut cart = Driver::default();
    // (drive, address, direction, byte the CPU or the bus ends with)
    let steps = [
        // A write to RIOT RAM: the RAM stores the OR of the CPU's byte and the drive.
        (0x0f, 0x0080, Direction::Write(0xa0), 0xaf),
        // A read of that RAM: the stored byte OR the drive.
        (0x50, 0x0080, Direction::Read, 0xff),
        // A read with A12 high is answered by the cartridge alone: the drive is not ORed.
        (0x0f, 0xf123, Direction::Read, 0x00),
        // A write with A12 high: the cartridge sees the OR.
        (0x0f, 0xf123, Direction::Write(0x30), 0x3f),
    ];
    for (id, (drive, logical_address, direction, expected)) in steps.into_iter().enumerate() {
        cart.drive = drive;
        let proposal = Proposal {
            id: id as u64,
            logical_address,
            pin_address: logical_address & 0x1fff,
            direction,
            kind: if matches!(direction, Direction::Read) {
                AccessKind::DataRead
            } else {
                AccessKind::DataWrite
            },
            logical_sync: false,
            pin_sync: None,
            hold_eligible: direction == Direction::Read,
        };
        let byte = transfer(
            &mut cart,
            &mut m.riot,
            &mut m.board,
            InputBus {
                tia: &m.tia,
                ports: &mut m.ports,
                config: m.parameters.config,
            },
            proposal,
            0,
        );
        assert_eq!(byte, expected, "step {id}");
        assert_eq!(cart.transfers.last(), Some(&(proposal, expected)));
    }
    assert_eq!(m.riot.ram.bytes()[0], 0xaf);
}

#[test]
fn a_kernel_of_stuffed_instructions_writes_and_reads_the_console() {
    let mut machine = boot(config(), KERNEL);
    // The console-side start-up (about 100 lines), then the program.
    play(&mut machine, 3_000_000);
    let ram = machine.machine.sys.riot.ram.bytes();
    assert_eq!(ram[0], 0x5a, "vcsWrite5 to $80");
    assert_eq!(
        ram[1], 0x5a,
        "the byte vcsRead6 read from $80, written to $81"
    );
    let cart = machine.a2600_cartridge();
    // The program stored the byte it read into its own memory.
    assert_eq!(cart.elf_memory(0x0020_0000), Some(0x5a));
    let debug = cart.elf_debug().unwrap();
    assert_eq!(debug.fault, None);
    assert!(debug.arm_cycles > 100);
}

#[test]
fn a_kernel_run_is_the_same_straight_split_and_restored() {
    // Edges: the first cycle, the cycle the Arm starts (the queue drains below ten after about
    // 250 cycles), and a stretch inside the overblank routine.
    let edges = [CPU_TICKS, 250 * CPU_TICKS, 2000 * CPU_TICKS];
    check_splits(config(), KERNEL, &edges, 3000 * CPU_TICKS);
}

#[test]
fn an_image_the_loader_refuses_never_powers_on() {
    let refused = |image: &[u8]| {
        matches!(
            System::<A2600>::a2600_power_on(config(), image.into(), INSTANCE),
            Err(PowerOnError::Mapper(MapperError::InvalidImage {
                scheme: Scheme::Elf,
                ..
            }))
        )
    };
    // Not an ELF header at all, and a header with nothing behind it.
    assert!(refused(&vec![0; 4096]));
    assert!(refused(&KERNEL[..100]));
    assert!(!refused(KERNEL));
}
