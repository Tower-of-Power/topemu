// SPDX-License-Identifier: MPL-2.0
//! Transfers of the audio, peripheral and serial interfaces.

#![allow(
    clippy::cast_possible_truncation,
    reason = "test data is built from the low bits of addresses"
)]

use top_n64::ai::{Ai, status as audio};
use top_n64::mi::{Interrupt, Mi, Source};
use top_n64::pi::{CartridgeBus, Pi, RETAIL_DOMAIN1, open_bus, status};
use top_n64::ram::{Ram, bus_word};
use top_n64::si::{Activity, Si, status as serial};

/// Memory from address `base` on; accesses outside it are dropped.
struct Memory {
    base: u32,
    bytes: [u8; 512],
}

impl Memory {
    fn slot(&mut self, address: u32) -> Option<&mut u8> {
        let index = address.checked_sub(self.base)?;
        self.bytes.get_mut(index as usize)
    }
}

impl Ram for Memory {
    fn read(&mut self, address: u32, bytes: &mut [u8]) {
        for (address, byte) in (address..).zip(bytes) {
            *byte = self.slot(address).map_or(0, |slot| *slot);
        }
    }

    fn write(&mut self, address: u32, bytes: &[u8]) {
        for (address, byte) in (address..).zip(bytes) {
            if let Some(slot) = self.slot(address) {
                *slot = *byte;
            }
        }
    }
}

/// A cartridge whose bytes count up, and the last writes it took.
#[derive(Default)]
struct Counter {
    writes: Vec<(u32, u16)>,
}

impl CartridgeBus for Counter {
    fn read(&mut self, address: u32) -> u16 {
        u16::from_be_bytes([address as u8, address as u8 | 1])
    }

    fn write(&mut self, address: u32, value: u16) {
        self.writes.push((address, value));
    }
}

fn run(pi: &mut Pi, bus: &mut Counter, memory: &mut Memory) -> u32 {
    let mut cycles = 0;
    while pi.remaining != 0 {
        cycles += pi.block(bus, memory);
    }
    cycles
}

#[test]
fn recorded_transfers() {
    // All recordings of n64_pi_dma_test, folded into one FNV-1a hash: for
    // every start address and length the memory, both address registers and
    // the length register, and the memory after eight more bytes.
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut fold = |bytes: &[u8]| {
        for byte in bytes {
            hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    for start in (0x780..0x800).step_by(2) {
        for length in 1..384 {
            let (mut pi, mut bus) = (Pi::default(), Counter::default());
            let mut memory = Memory {
                base: 0x780,
                bytes: [0xaa; 512],
            };
            pi.write(0, start);
            pi.write(1, 0x1000_0000);
            pi.write(3, length - 1);
            run(&mut pi, &mut bus, &mut memory);
            fold(&memory.bytes);
            fold(&(pi.dram_address - 0x780).to_be_bytes());
            fold(&(pi.cart_address - 0x1000_0000).to_be_bytes());
            fold(&pi.read(3, false).to_be_bytes());
            pi.write(3, 7);
            run(&mut pi, &mut bus, &mut memory);
            fold(&memory.bytes);
        }
    }
    assert_eq!(hash, 0xbada_8ea2_58e8_95da);
}

#[test]
fn peripheral_registers() {
    // n64-systemtest, cart_memory/dma.rs.
    let mut pi = Pi::default();
    for value in [0, 0xffff_ffff, 0xfedc_ba97] {
        pi.write(0, value);
        pi.write(1, value);
        assert_eq!(pi.read(0, false), value & 0x00ff_fffe);
        assert_eq!(pi.read(1, false), value & 0xffff_fffe);
    }
    for index in 5..13 {
        pi.write(index, 0x1234_56ff);
    }
    let read = |index| pi.read(index, false);
    assert_eq!([5, 6, 7, 8].map(read), [0xff, 0xff, 0xf, 3]);
    assert_eq!([9, 10, 11, 12].map(read), [0xff, 0xff, 0xf, 3]);
}

#[test]
fn peripheral_status() {
    let mut pi = Pi::default();
    let mut memory = Memory {
        base: 0,
        bytes: [0; 512],
    };
    pi.write(3, 0x1ff);
    assert_eq!(pi.read(4, false), status::DMA_BUSY);
    pi.write(0, 0x100);
    assert_eq!(pi.read(4, false), status::DMA_BUSY | status::DMA_ERROR);
    assert_eq!(pi.read(0, false), 0);
    run(&mut pi, &mut Counter::default(), &mut memory);
    assert_eq!(pi.read(4, true), status::DMA_ERROR | status::INTERRUPT);
    assert_eq!(pi.write(4, status::RESET), Interrupt::Unchanged);
    assert_eq!(pi.write(4, status::CLEAR_INTERRUPT), Interrupt::Clear);
    assert_eq!(pi.read(4, false), 0);
}

#[test]
fn transfer_to_the_cartridge() {
    let (mut pi, mut bus) = (Pi::default(), Counter::default());
    let mut memory = Memory {
        base: 0,
        bytes: std::array::from_fn(|index| index as u8),
    };
    pi.write(0, 8);
    pi.write(1, 0x0800_0010);
    pi.write(2, 3);
    run(&mut pi, &mut bus, &mut memory);
    assert_eq!(bus.writes, [(0x0800_0010, 0x0809), (0x0800_0012, 0x0a0b)]);
    assert_eq!((pi.dram_address, pi.cart_address), (16, 0x0800_0014));
}

#[test]
fn bus_time() {
    // 64 + 1 cycles for the address, 18 + 1 + 3 + 1 for a word.
    let retail = RETAIL_DOMAIN1;
    assert_eq!(retail.cycles(0x1000_0000, 2, false), 65 + 2 * 23);
    assert_eq!(retail.cycles(0x1000_01fc, 8, false), 2 * 65 + 8 * 23);
    assert_eq!(retail.cycles(0x1000_0080, 64, true), 64 * 23);
    assert_eq!(retail.cycles(0x1000_0200, 64, true), 65 + 64 * 23);
    let pi = Pi {
        domain2: retail,
        ..Pi::default()
    };
    for (address, domain) in [(5, 2), (6, 1), (8, 2), (0xf, 2), (0x10, 1), (0x1f, 1)] {
        assert_eq!(pi.domain(address << 24) == retail, domain == 2);
    }
    assert_eq!(open_bus(0x1234_5678), 0x5678);
}

#[test]
fn processor_writes_hold_the_cartridge_bus() {
    // n64-systemtest, cart_memory/write.rs.
    let (mut pi, mut bus) = (Pi::default(), Counter::default());
    assert!(pi.write_bus(&mut bus, 0x1000_0000, 0xbadc_0ffe).is_some());
    assert_eq!(pi.read(4, false), status::IO_BUSY);
    assert!(pi.write_bus(&mut bus, 0x1000_0040, 0x000d_ecaf).is_none());
    assert_eq!(pi.read_bus(&mut bus, 0x1000_0040).0, 0xbadc_0ffe);
    assert_eq!(pi.read(4, false), 0);
    assert_eq!(pi.read_bus(&mut bus, 0x1000_0040).0, 0x4041_4243);
    assert_eq!(pi.cart_address, 0x1000_0044);
    assert_eq!(bus.writes, [(0x1000_0000, 0xbadc), (0x1000_0002, 0x0ffe)]);
    // A register write meanwhile is refused and sets the error bit.
    assert!(pi.write_bus(&mut bus, 0x1000_0000, 1).is_some());
    pi.write(0, 0x100);
    assert_eq!(pi.read(0, false), 0);
    assert_eq!(pi.read(4, false), status::IO_BUSY | status::DMA_ERROR);
    pi.write(4, status::RESET);
    assert_eq!(pi.read(4, false), 0);
    // Without a read the word goes away when the write ends.
    assert!(pi.write_bus(&mut bus, 0x1000_0000, 1).is_some());
    pi.finish_write();
    assert_eq!(pi.read_bus(&mut bus, 0x1000_0000).0, 0x0001_0203);
}

#[test]
fn narrow_writes_drive_the_whole_word() {
    // n64-systemtest, pif_memory/mod.rs and cart_memory/write.rs.
    for (address, register, bytes, word) in [
        (0, 0x0163_4567, 4, 0x0163_4567),
        (0, 0x4241_31e2, 2, 0x31e2_0000),
        (2, 0x4241_31a2, 2, 0x4241_31a2),
        (0, 0x1234_5678, 1, 0x7800_0000),
        (1, 0x1234_5678, 1, 0x5678_0000),
        (2, 0x1234_5678, 1, 0x3456_7800),
        (3, 0x1234_5678, 1, 0x1234_5678),
        (1, 0x1234_56ba, 1, 0x56ba_0000),
    ] {
        assert_eq!(bus_word(address, register, bytes), word);
    }
}

#[test]
fn audio_queue() {
    let mut memory = Memory {
        base: 0x1ff0,
        bytes: std::array::from_fn(|index| index as u8),
    };
    let mut ai = Ai::default();
    ai.write(2, 1);
    assert_eq!(ai.fetch(&mut memory), None);
    ai.write(0, 0xff00_1ff7);
    assert_eq!(ai.write(1, 0xfffc_0017), Interrupt::Raise);
    assert_eq!(ai.read(3), audio::BUSY | audio::ENABLED);
    // The second buffer waits, a third one finds no room.
    ai.write(0, 0x2010);
    assert_eq!(ai.write(1, 8), Interrupt::Unchanged);
    assert_eq!(ai.read(3), 0xc200_0001);
    ai.write(0, 0x4000);
    ai.write(1, 0x100);
    assert_eq!(ai.write(3, 0), Interrupt::Clear);

    assert_eq!(ai.read(1), 0x10);
    let first = ai.fetch(&mut memory);
    assert_eq!(
        first,
        Some(([0x0001_0203, 0x0405_0607], Interrupt::Unchanged))
    );
    // Every register but the status reads as the length.
    assert_eq!([0, 1, 2, 4, 5].map(|index| ai.read(index)), [8; 5]);
    // The end of the first buffer starts the second.
    let second = ai.fetch(&mut memory);
    assert_eq!(second, Some(([0x0809_0a0b, 0x0c0d_0e0f], Interrupt::Raise)));
    assert_eq!(ai.read(3), audio::BUSY | audio::ENABLED);
}

#[test]
fn audio_late_carry() {
    let mut memory = Memory {
        base: 0,
        bytes: [0; 512],
    };
    let play = |first: u32, memory: &mut Memory| {
        let mut ai = Ai::default();
        ai.write(2, 1);
        ai.write(0, first);
        ai.write(1, 8);
        ai.write(0, 0x5000);
        ai.write(1, 16);
        ai.fetch(memory);
        ai.address[0]
    };
    assert_eq!(play(0x1ff0, &mut memory), 0x5000);
    assert_eq!(play(0x1ff8, &mut memory), 0x7000);
    assert_eq!(play(0x2000, &mut memory), 0x5000);
}

#[test]
fn serial_transfers() {
    let mut memory = Memory {
        base: 0x100,
        bytes: [0x55; 512],
    };
    let mut pif_ram = [0; 64];
    let mut si = Si::default();
    si.write_pif(&mut pif_ram, 0x1fc0_07fc, 0x0102_0308);
    assert_eq!(si.activity(), Activity::Write);
    assert_eq!(si.read(6, false), serial::DMA_BUSY | serial::IO_BUSY);
    assert_eq!(si.finish(&mut pif_ram, &mut memory), Interrupt::Raise);
    assert_eq!(si.finish(&mut pif_ram, &mut memory), Interrupt::Unchanged);

    si.write(0, 0x107);
    si.write(1, 0);
    assert_eq!(si.read(6, false), serial::DMA_BUSY);
    si.finish(&mut pif_ram, &mut memory);
    assert_eq!(memory.bytes[60..65], [1, 2, 3, 8, 0x55]);

    si.write(0, 0x140);
    si.write(4, 0);
    // A second transfer is lost and leaves an error that stays.
    si.write(1, 0);
    si.finish(&mut pif_ram, &mut memory);
    assert_eq!(pif_ram, [0x55; 64]);
    assert_eq!(si.write(6, 0), Interrupt::Clear);
    assert_eq!(si.read(6, true), serial::DMA_ERROR | serial::INTERRUPT);
}

#[test]
fn interfaces_signal_their_source() {
    let mut mi = Mi::default();
    mi.signal(Source::Pi, Interrupt::Raise);
    mi.signal(Source::Pi, Interrupt::Unchanged);
    assert!(mi.pending(Source::Pi));
    assert!(!mi.pending(Source::Si));
    mi.signal(Source::Pi, Interrupt::Clear);
    assert_eq!(mi.interrupt, 0);
}
