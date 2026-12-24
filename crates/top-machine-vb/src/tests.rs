// SPDX-License-Identifier: MPL-2.0
//! The assembly, with a program written here.

use alloc::vec;

use top_cart::vb::Pak;
use top_v810::Event;
use top_vip::Column;

use crate::machine::{Machine, Output};

/// A pak whose reset vector stores `0x1234` in work RAM and halts.
fn pak() -> Pak {
    let program: [u16; 7] = [
        0xbc20, 0x0500, // MOVHI 0x0500, r0, r1
        0xa040, 0x1234, // MOVEA 0x1234, r0, r2
        0xd441, 0x0010, // ST.H r2, 0x10[r1]
        0x6800, // HALT
    ];
    let mut rom = vec![0_u8; 0x400].into_boxed_slice();
    for (bytes, word) in rom[0x3f0..].chunks_exact_mut(2).zip(program) {
        bytes.copy_from_slice(&word.to_le_bytes());
    }
    Pak::new(rom, Some(0)).expect("the sizes are powers of two")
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
    parts.write_half(0x0700_03f0, 0);
    assert_eq!(parts.read_half(0x0700_03f0), 0xbc20);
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
