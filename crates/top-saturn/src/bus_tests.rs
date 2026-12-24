// SPDX-License-Identifier: MPL-2.0
//! Decode at the edges, access costs, backup RAM and interrupt wiring. The
//! costs pin the table that [`crate::bus`] states.

use alloc::boxed::Box;

use top_scu::{Scu, Source, reg};
use top_smpc::Effect;

use crate::backup::{self, BackupRam};
use crate::bus::{Access, BusTiming, Width, cost, dma_cost, halves, pulses, undriven};
use crate::map::{Region, decode};
use crate::wiring::{self, Line};

const WIDTHS: [Width; 3] = [Width::Byte, Width::Word, Width::Long];

const fn bytes(width: Width) -> u32 {
    match width {
        Width::Byte => 1,
        Width::Word => 2,
        Width::Long => 4,
    }
}

/// First and last address of each window, with the regions there.
const WINDOWS: [(u32, u32, Region, Region); 21] = [
    (
        0x000_0000,
        0x00F_FFFF,
        Region::BootRom(0),
        Region::BootRom(0x7_FFFF),
    ),
    (0x010_0000, 0x017_FFFF, Region::Smpc(0), Region::Smpc(0x7F)),
    (
        0x018_0000,
        0x01F_FFFF,
        Region::BackupRam(0),
        Region::BackupRam(0xFFFF),
    ),
    (
        0x020_0000,
        0x02F_FFFF,
        Region::WorkRamLow(0),
        Region::WorkRamLow(0xF_FFFF),
    ),
    (
        0x030_0000,
        0x03F_FFFF,
        Region::WorkRamLowGap,
        Region::WorkRamLowGap,
    ),
    (0x040_0000, 0x0FF_FFFF, Region::Unmapped, Region::Unmapped),
    (0x100_0000, 0x17F_FFFF, Region::Minit, Region::Minit),
    (0x180_0000, 0x1FF_FFFF, Region::Sinit, Region::Sinit),
    (
        0x200_0000,
        0x3FF_FFFF,
        Region::AbusCs0(0),
        Region::AbusCs0(0x1FF_FFFF),
    ),
    (
        0x400_0000,
        0x4FF_FFFF,
        Region::AbusCs1(0),
        Region::AbusCs1(0xFF_FFFF),
    ),
    (
        0x500_0000,
        0x57F_FFFF,
        Region::AbusDummy(0),
        Region::AbusDummy(0x7F_FFFF),
    ),
    (
        0x580_0000,
        0x58F_FFFF,
        Region::CdBlock(0),
        Region::CdBlock(0xF_FFFF),
    ),
    (0x590_0000, 0x59F_FFFF, Region::Gap, Region::Gap),
    (
        0x5C0_0000,
        0x5C7_FFFF,
        Region::Vdp1Vram(0),
        Region::Vdp1Vram(0x7_FFFF),
    ),
    (0x5D8_0000, 0x5DF_FFFF, Region::Gap, Region::Gap),
    (
        0x5E0_0000,
        0x5EF_FFFF,
        Region::Vdp2Vram(0),
        Region::Vdp2Vram(0x7_FFFF),
    ),
    (
        0x5F0_0000,
        0x5F7_FFFF,
        Region::Vdp2ColourRam(0),
        Region::Vdp2ColourRam(0xFFF),
    ),
    (0x5FC_0000, 0x5FD_FFFF, Region::Gap, Region::Gap),
    (
        0x5FE_0000,
        0x5FE_FFFF,
        Region::ScuRegisters(0),
        Region::ScuRegisters(0xFF),
    ),
    (0x5FF_0000, 0x5FF_FFFF, Region::Gap, Region::Gap),
    (
        0x600_0000,
        0x7FF_FFFF,
        Region::WorkRamHigh(0),
        Region::WorkRamHigh(0xF_FFFF),
    ),
];

#[test]
fn every_window_and_gap_decodes_at_both_ends_for_each_width() {
    for (first, last, at_first, at_last) in WINDOWS {
        assert_eq!(decode(first), at_first, "{first:07X}");
        assert_eq!(decode(last), at_last, "{last:07X}");
        for width in WIDTHS {
            // The last access of each width stays in the window, and so do
            // its halves.
            let address = (last + 1).wrapping_sub(bytes(width));
            let region = decode(address);
            assert_eq!(
                core::mem::discriminant(&region),
                core::mem::discriminant(&at_last)
            );
            for access in [Access::read(address, width), Access::write(address, width)] {
                let (one, two) = halves(region, access);
                assert!((first..=last).contains(&one));
                assert!(two.is_none_or(|half| (first..=last).contains(&half)));
            }
        }
    }
    // The windows and the ones that the tables of the chips cover leave no
    // address out.
    for (address, region) in [
        (0x5AF_FFFF, Region::SoundRam(0x7_FFFF)),
        (0x5BF_FFFF, Region::ScspRegisters(0xFFF)),
        (0x5CF_FFFF, Region::Vdp1FrameBuffer(0x3_FFFF)),
        (0x5D7_FFFF, Region::Vdp1Registers(0x1F)),
        (0x5FB_FFFF, Region::Vdp2Registers(0x1FF)),
    ] {
        assert_eq!(decode(address), region);
    }
}

#[test]
fn a_read_without_a_device_has_one_rule() {
    let last = 0x1234_5678;
    for (address, expected) in [
        (0x030_0000, 0xFFFF_FFFF),
        (0x03F_FFFC, 0xFFFF_FFFF),
        (0x040_0000, last),
        (0x0FF_FFFC, last),
        (0x100_0000, last),
        (0x5D8_0000, 0),
        (0x5FC_0000, last),
        (0x5FF_FFFC, last),
    ] {
        let value = undriven(decode(address), address, last);
        assert_eq!(value, expected, "{address:07X}");
    }
}

#[test]
fn the_signal_areas_need_sixteen_bits() {
    for address in [0x100_0000, 0x17F_FFFC, 0x180_0000, 0x1FF_FFFC] {
        let region = decode(address);
        assert!(!pulses(region, Access::write(address, Width::Byte)));
        assert!(pulses(region, Access::write(address, Width::Word)));
        assert!(pulses(region, Access::write(address, Width::Long)));
        assert!(!pulses(region, Access::read(address, Width::Word)));
    }
    let ram = Access::write(0x600_0000, Width::Word);
    assert!(!pulses(decode(ram.address), ram));
}

#[test]
fn a_long_access_to_a_narrow_device_takes_the_upper_half_first() {
    for (address, write, expected) in [
        (0x000_0004, false, (0x000_0004, Some(0x000_0006))),
        (0x020_0004, true, (0x020_0004, Some(0x020_0006))),
        (0x5E0_0004, false, (0x5E0_0004, Some(0x5E0_0006))),
        (0x5E0_0004, true, (0x5E0_0004, Some(0x5E0_0006))),
        (0x600_0004, true, (0x600_0004, None)),
        (0x5FE_0004, true, (0x5FE_0004, None)),
    ] {
        let access = Access {
            address,
            width: Width::Long,
            write,
        };
        assert_eq!(halves(decode(address), access), expected);
    }
    // Behind the SCU a small read takes both halves, a small write one.
    let read = Access::read(0x5C0_0007, Width::Byte);
    let both = (0x5C0_0004, Some(0x5C0_0006));
    assert_eq!(halves(decode(read.address), read), both);
    let write = Access::write(0x5C0_0007, Width::Byte);
    assert_eq!(halves(decode(write.address), write), (0x5C0_0006, None));
    // On the CPU bus it takes one.
    let read = Access::read(0x000_0007, Width::Byte);
    assert_eq!(halves(decode(read.address), read), (0x000_0006, None));
}

/// The cost of one access on an idle bus.
fn alone(address: u32, width: Width, write: bool, set: u32) -> u32 {
    let access = Access {
        address,
        width,
        write,
    };
    BusTiming::default().charge(decode(address), access, set)
}

#[test]
fn each_device_has_its_cost() {
    // Address, then byte read, long read, word write, long write.
    for (address, expected) in [
        (0x000_0000, [8, 16, 8, 16]),
        (0x010_0000, [0, 0, 0, 0]),
        (0x018_0000, [8, 16, 8, 16]),
        (0x020_0000, [7, 14, 7, 14]),
        (0x030_0000, [7, 14, 7, 14]),
        (0x040_0000, [4, 8, 4, 8]),
        (0x100_0000, [8, 16, 8, 16]),
        (0x200_0000, [10, 10, 5, 10]),
        (0x400_0000, [10, 10, 5, 10]),
        (0x500_0000, [0, 0, 0, 0]),
        (0x589_0000, [16, 16, 8, 16]),
        (0x590_0000, [7, 7, 4, 4]),
        (0x5A0_0000, [48, 48, 2, 2]),
        (0x5B0_0000, [48, 48, 2, 2]),
        (0x5C0_0000, [28, 28, 2, 2]),
        (0x5D0_0000, [28, 28, 2, 2]),
        (0x5E0_0000, [40, 40, 2, 2]),
        (0x5F8_0000, [40, 40, 2, 2]),
        (0x5FE_0000, [8, 8, 4, 4]),
        (0x600_0000, [7, 7, 2, 2]),
    ] {
        let costs = [
            alone(address, Width::Byte, false, 0),
            alone(address, Width::Long, false, 0),
            alone(address, Width::Word, true, 0),
            alone(address, Width::Long, true, 0),
        ];
        assert_eq!(costs, expected, "{address:07X}");
    }
}

#[test]
fn a_b_bus_write_delays_the_next_access() {
    let mut timing = BusTiming::default();
    let mut run = |address, width, write| {
        let access = Access {
            address,
            width,
            write,
        };
        timing.charge(decode(address), access, 0)
    };
    assert_eq!(run(0x5C0_0000, Width::Word, true), 2);
    // VDP1 is busy for 9 cycles, whichever device comes next.
    assert_eq!(run(0x5E0_0000, Width::Long, true), 9 + 2);
    assert_eq!(run(0x5A0_0000, Width::Word, false), 3 + 1 + 48);
    assert_eq!(run(0x5A0_0000, Width::Long, true), 2);
    // Other accesses use the time.
    assert_eq!(run(0x000_0000, Width::Long, false), 16);
    assert_eq!(run(0x5D0_0000, Width::Word, true), 17 + 13 - 16 + 2);
    timing.elapse(5);
    assert_eq!(timing.b_bus_busy, 4);
    timing.elapse(5);
    assert_eq!(timing, BusTiming::default());
}

#[test]
fn a_write_to_the_fast_ram_delays_its_next_access() {
    let mut timing = BusTiming::default();
    let region = decode(0x600_0000);
    let write = Access::write(0x600_0000, Width::Long);
    let read = Access::read(0x600_0000, Width::Long);
    assert_eq!(timing.charge(region, write, 0), cost::WORK_RAM_HIGH_WRITE);
    assert_eq!(timing.charge(region, write, 0), 4);
    assert_eq!(timing.charge(region, read, 0), 9);
    assert_eq!(timing.charge(region, read, 0), 7);
}

#[test]
fn the_a_bus_set_register_gives_the_waits() {
    // Normal wait 3, burst wait 1, burst length set, one more for writes.
    let set = 0x4134;
    for (address, shift) in [(0x200_0000, 16), (0x400_0000, 0)] {
        let other = 0xFFF0_FFF0 & !(0xFFFF << shift);
        let set = set << shift | other;
        assert_eq!(alone(address, Width::Long, false, set), 5 + 3 + 2 + 1);
        assert_eq!(alone(address, Width::Word, true, set), 5 + 3 + 1);
        // Without a burst both halves take the normal wait.
        let plain = set & !(0xC << shift);
        assert_eq!(alone(address, Width::Long, false, plain), 2 * (5 + 3));
        // With prefetch a read does not wait.
        let ahead = set | 0x8000 << shift;
        assert_eq!(alone(address, Width::Long, false, ahead), 4);
    }
}

#[test]
fn the_backup_ram_is_on_the_odd_bytes_and_mirrors() {
    // On the heap: the array is too large for the lint on stack arrays.
    let zeros = alloc::vec![0; backup::BYTES].into_boxed_slice();
    let mut bytes: Box<[u8; backup::BYTES]> = zeros.try_into().expect("one size");
    let mut ram = BackupRam::new(&mut bytes);
    assert!(ram.write_byte(0x018_0001, 0x5A));
    assert!(!ram.write_byte(0x018_0001, 0x5A));
    assert!(!ram.write_byte(0x018_0000, 0x11));
    assert!(ram.write_word(0x018_FFFE, 0x1234));
    assert_eq!(ram.read_byte(0x018_0000), 0xFF);
    assert_eq!(ram.read_word(0x018_0000), 0xFF5A);
    assert_eq!(ram.read_word(0x019_FFFE), 0xFF34);
    assert_eq!((bytes[0], bytes[0x7FFF]), (0x5A, 0x34));
    // The file is the memory itself.
    assert_eq!(backup::load(&bytes[..]), Some(&*bytes));
    assert_eq!(backup::load(&bytes[1..]), None);
}

#[test]
fn the_master_gets_level_and_vector_from_the_scu() {
    let mut scu = Scu::new(top_scu::Config { version: 4 });
    assert_eq!(wiring::master(&scu), None);
    for (source, level, vector) in [
        (Source::SpriteDrawEnd, 2, 0x4D),
        (Source::SystemManager, 8, 0x47),
        (Source::VBlankIn, 15, 0x40),
    ] {
        scu.write(reg::IMS, 0);
        scu.raise(source);
        assert_eq!(wiring::master(&scu), Some(Line { level, vector }));
        assert!(scu.acknowledge().is_some());
        assert_eq!(wiring::master(&scu), None);
    }
}

#[test]
fn the_slave_follows_the_blanking_signals() {
    let line = |h, v| wiring::slave(h, v).map(|line| (line.level, line.vector));
    assert_eq!(line(false, false), None);
    assert_eq!(line(true, false), Some((2, 0x41)));
    assert_eq!(line(false, true), Some((6, 0x43)));
    assert_eq!(line(true, true), Some((6, 0x43)));
    // The acknowledge cycle may come after the end of the H-blank.
    assert_eq!([false, true].map(wiring::slave_vector), [0x41, 0x43]);
}

#[test]
fn the_smpc_gives_the_master_its_nmi() {
    assert!(wiring::master_nmi(Effect::Nmi));
    assert!(wiring::master_nmi(Effect::ClockChange(true)));
    for effect in [Effect::None, Effect::Master(true), Effect::SystemReset] {
        assert!(!wiring::master_nmi(effect));
    }
}

#[test]
fn a_transfer_waits_for_the_halves_of_the_outer_buses() {
    let price = |address, write, set| {
        let access = Access {
            address,
            width: Width::Long,
            write,
        };
        dma_cost(decode(address), access, set)
    };
    for write in [false, true] {
        assert_eq!(price(0x0600_0000, write, 0), 0);
        assert_eq!(price(0x05C0_0000, write, 0), 2 * cost::DMA_B_BUS);
        assert_eq!(price(0x05E0_0000, write, 0), 2 * cost::DMA_B_BUS);
        assert_eq!(price(0x05A0_0000, write, 0), 2 * cost::DMA_SCSP);
        assert_eq!(price(0x0580_0000, write, 0), 2 * cost::CD_BLOCK);
        assert_eq!(price(0x0500_0000, write, 0), 2 * cost::DMA_DUMMY);
        assert_eq!(price(0x0200_0000, write, 0), 2 * cost::A_BUS);
    }
    // The prefetch of a chip select makes no difference here, its waits do.
    assert_eq!(price(0x0200_0000, false, 0x8000_0000), 2 * cost::A_BUS);
    assert_eq!(price(0x0400_0000, false, 0x0030), 2 * (cost::A_BUS + 3));
    assert_eq!(price(0x0400_0000, false, 0x0030 << 16), 2 * cost::A_BUS);
    // A word to the B-bus is one half.
    let word = Access::write(0x05C0_0002, Width::Word);
    assert_eq!(dma_cost(decode(word.address), word, 0), cost::DMA_B_BUS);
}
