// SPDX-License-Identifier: MPL-2.0
//! The assembly, with a program written here.

use alloc::vec;

use top_cart::vb::Pak;
use top_v810::Event;
use top_vb::map::{Region, WaitControl};
use top_vip::Column;

use crate::{
    bus::{PAK_RAM, wait_clocks},
    machine::{Machine, Output},
};

/// A pak whose program stores `0x1234` in work RAM and halts.
fn pak() -> Pak {
    pak_with(&[
        0xbc20, 0x0500, // MOVHI 0x0500, r0, r1
        0xa040, 0x1234, // MOVEA 0x1234, r0, r2
        0xd441, 0x0010, // ST.H r2, 0x10[r1]
        0x6800, // HALT
    ])
}

/// A pak with a program at its start and a jump to it at the reset vector.
/// Only 16 bytes follow the vector.
fn pak_with(program: &[u16]) -> Pak {
    let vector = [
        0xbfe0, 0x0700, // MOVHI 0x0700, r0, r31
        0x181f, // JMP [r31]
    ];
    let mut rom = vec![0_u8; 0x400].into_boxed_slice();
    for (at, code) in [(0, program), (0x3f0, &vector[..])] {
        for (bytes, word) in rom[at..].chunks_exact_mut(2).zip(code) {
            bytes.copy_from_slice(&word.to_le_bytes());
        }
    }
    Pak::new(rom, Some(0), PAK_RAM).expect("the sizes are powers of two")
}

#[derive(Default)]
struct Count {
    columns: [u32; 2],
    samples: u32,
}

impl Output for Count {
    fn column(&mut self, column: &Column) {
        self.columns[usize::from(column.right)] += 1;
    }

    fn sample(&mut self, _sides: [u16; 2]) {
        self.samples += 1;
    }
}

#[test]
fn the_processor_runs_from_the_pak_and_time_passes_while_halted() {
    let mut machine = Machine::new(pak());
    let mut output = Count::default();
    let halted = (0..10_000).any(|_| matches!(machine.step(&mut output), Event::Halted(_)));
    assert!(halted);
    assert_eq!(machine.parts().read_half(0x0500_0010), 0x1234);

    // Display on from the next frame, which shows both eyes once.
    machine.parts_mut().write_half(0x0005_f822, 0x0202);
    while machine.clock() < 400_000 {
        machine.step(&mut output);
    }
    assert_eq!(output.columns, [0, 0]);
    output.samples = 0;
    while machine.clock() < 800_000 {
        machine.step(&mut output);
    }
    assert_eq!(output.columns, [384, 384]);
    // 480 processor clocks a sample.
    assert!((833..=834).contains(&output.samples));
}

#[test]
fn a_byte_store_gives_the_video_chip_the_whole_halfword() {
    let mut machine = Machine::new(pak_with(&[
        0xbc20, 0x0006, // MOVHI 0x0006, r0, r1
        0xa040, 0x0120, // MOVEA 0x0120, r0, r2
        0xf840, 0x2000, // XB r2, only in the console's processor
        0xd041, 0xf802, // ST.B r2, -0x7fe[r1], which is INTENB
        0x6800, // HALT
    ]));
    let halted = (0..10_000).any(|_| matches!(machine.step(&mut ()), Event::Halted(_)));
    assert!(halted);
    assert_eq!(machine.parts().read_half(0x0005_f802), 0x2001);
}

#[test]
fn revision_1_charges_no_waits() {
    let regions = [
        Region::Vip,
        Region::Vsu,
        Region::Hardware,
        Region::Unmapped,
        Region::Expansion,
        Region::WorkRam,
        Region::PakRam,
        Region::PakRom,
    ];
    for bits in 0..4 {
        for region in regions {
            assert_eq!(wait_clocks(region, WaitControl { bits }), 0);
        }
    }
    // The same program takes the same time with either ROM setting.
    let clocks = [0, 3].map(|setting| {
        let mut machine = Machine::new(pak());
        machine.parts_mut().write_byte(0x0200_0024, setting);
        while !matches!(machine.step(&mut ()), Event::Halted(_)) {}
        machine.clock()
    });
    assert_eq!(clocks[0], clocks[1]);
}

#[test]
fn every_region_is_routed() {
    let mut machine = Machine::new(pak());
    let parts = machine.parts_mut();
    parts.write_half(0x0002_0000, 0x5678);
    assert_eq!(parts.read_byte(0x0002_0001), 0x56);
    // Address bits above 26 are ignored.
    assert_eq!(parts.read_half(0xf802_0000), 0x5678);
    parts.write_byte(0x0100_0004, 0x7f);
    assert_eq!(parts.vsu.state().waves[0][1], 0x3f);
    parts.write_byte(0x0200_0024, 1);
    assert_eq!(parts.read_byte(0x0200_0024), 0xfd);
    assert_eq!(parts.read_byte(0x0200_0025), 0);
    parts.write_byte(0x0500_0000, 9);
    assert_eq!(parts.read_byte(0x0501_0000), 9);
    parts.write_half(0x0700_0000, 0);
    assert_eq!(parts.read_half(0x0700_0000), 0xbc20);
    assert_eq!(parts.read_half(0x0300_0000), 0);
}

#[test]
fn a_chip_interrupt_reaches_the_request_lines() {
    let mut machine = Machine::new(pak());
    // GAMESTART comes with every frame.
    machine.parts_mut().write_half(0x0005_f802, 0x0008);
    while machine.clock() < 400_000 {
        assert_eq!(machine.requests().highest(), None);
        machine.step(&mut ());
    }
    assert_eq!(
        machine.requests().highest(),
        Some(top_vb::map::Interrupt::Vip)
    );
}
