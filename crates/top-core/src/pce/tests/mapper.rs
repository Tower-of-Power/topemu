// SPDX-License-Identifier: MPL-2.0
//! `HuCard` boards on the running machine. The units live in `top_cart::pce::card`.

mod arcade;
mod populous;
mod sf2;
mod tennokoe;

/// Bus-level harness shared by the per-mapper tests: a `System<Pce>` whose
/// program runs from the card and leaves what it saw in work RAM.
mod harness {
    use alloc::{vec, vec::Vec};
    use core::num::NonZeroU64;

    use top_huc6280::Read;
    use top_time::{PceTimebase as Grid, Time};

    use crate::{
        Play, RunOutcome, System,
        pce::{Pce, PceMapper, PceProfile, mapper::PAGE},
    };

    pub use crate::pce::prelude::*;

    pub const END: Time = Time::pce(8192 * Grid::MASTER);

    /// Map work RAM at `$2000`.
    pub const MAP_RAM: [u8; 4] = [0xa9, 0xf8, 0x53, 0x02];

    /// `LDA #page`, `TAM` into the window at `$4000`.
    pub const fn map_window(page: u8) -> [u8; 4] {
        [0xa9, page, 0x53, 0x04]
    }

    /// `LDA from`, `STA to`, both absolute.
    pub const fn copy(from: u16, to: u16) -> [u8; 6] {
        let ([a, b], [c, d]) = (from.to_le_bytes(), to.to_le_bytes());
        [0xad, a, b, 0x8d, c, d]
    }

    /// `LDA #value`, `STA to`.
    pub const fn store(value: u8, to: u16) -> [u8; 5] {
        let [a, b] = to.to_le_bytes();
        [0xa9, value, 0x8d, a, b]
    }

    /// An image of `pages` pages filled by `fill`, with `program` at the reset
    /// vector `$E000` and a self-loop after it.
    pub fn image(pages: usize, fill: impl Fn(usize) -> u8, program: &[u8]) -> Vec<u8> {
        let mut rom = vec![0; pages * PAGE];
        for (page, bytes) in rom.chunks_exact_mut(PAGE).enumerate() {
            bytes.fill(fill(page));
        }
        rom[..program.len()].copy_from_slice(program);
        rom[program.len()..program.len() + 2].copy_from_slice(&[0x80, 0xfe]);
        rom[PAGE - 2..PAGE].copy_from_slice(&0xe000u16.to_le_bytes());
        rom
    }

    pub fn machine(mapper: PceMapper, rom: &[u8]) -> System<Pce> {
        let profile = PceProfile {
            mapper,
            ..PceProfile::default()
        };
        System::new_pce(profile, rom, NonZeroU64::MIN).unwrap()
    }

    pub fn run(sys: &mut System<Pce>) {
        assert_eq!(
            sys.run_pce(&mut Play, END, &mut ()),
            RunOutcome::Reached(END)
        );
    }

    pub fn byte(sys: &System<Pce>, physical: u32) -> u8 {
        match sys.pce_peek_physical(physical).value {
            Read::Driven(value) => value,
            Read::OpenBus(value) => panic!("{physical:#x} is open, {value:#x}"),
        }
    }
}

use core::num::NonZeroU64;

use crate::{
    System,
    pce::{PceError, PceMapper, PceProfile, mapper::PAGE},
};
use harness::*;

#[test]
fn linear_bus_reads_follow_the_plan_and_ignore_writes() {
    // 384 KiB: page 40 reaches source page 32, page 7F source page 47.
    let mut program = MAP_RAM.to_vec();
    program.extend(map_window(0x40));
    program.extend(store(0x77, 0x4000));
    program.extend(copy(0x4000, 0x2000));
    program.extend(map_window(0x7f));
    program.extend(copy(0x4000, 0x2001));
    program.extend(map_window(0x20));
    program.extend(copy(0x4000, 0x2002));
    let rom = image(48, |page| 0x80 | u8::try_from(page).unwrap(), &program);
    let mut sys = machine(PceMapper::Linear, &rom);
    run(&mut sys);
    assert_eq!(byte(&sys, 0x1f_0000), 0x80 | 32);
    assert_eq!(byte(&sys, 0x1f_0001), 0x80 | 0x2f);
    assert_eq!(byte(&sys, 0x1f_0002), rom[0]);
    assert_eq!(byte(&sys, 0x08_0000), 0x80 | 32);
}

#[test]
fn flat_512_bus_mirrors_the_whole_rom() {
    let rom = image(64, |page| u8::try_from(page).unwrap(), &[]);
    let flat = machine(PceMapper::LinearFlat512, &rom);
    let split = machine(PceMapper::Linear, &rom);
    // Physical page 42: flat reaches source page 2, split source page 34.
    assert_eq!(byte(&flat, 0x08_4000), 2);
    assert_eq!(byte(&split, 0x08_4000), 34);
}

#[test]
fn misfit_cards_are_refused() {
    let rom = [0; PAGE];
    for mapper in [PceMapper::Sf2, PceMapper::LinearFlat512] {
        let profile = PceProfile {
            mapper,
            ..PceProfile::default()
        };
        assert_eq!(
            System::new_pce(profile, &rom, NonZeroU64::MIN).err(),
            Some(PceError::RomSize),
            "{mapper:?}"
        );
    }
}
