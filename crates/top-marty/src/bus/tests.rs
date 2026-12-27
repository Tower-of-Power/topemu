// SPDX-License-Identifier: MPL-2.0
use super::*;

const FAR: u64 = 1000 * CPU;

const fn at(region: Region, address: u32) -> Place {
    Place::Memory(
        Location {
            region,
            offset: address,
        },
        address,
    )
}

/// Start word cycles right behind each other. Returns their waits.
fn cycles<const N: usize>(bus: &mut Bus, list: [(Place, bool); N]) -> [u32; N] {
    list.map(|(place, write)| {
        let now = bus.end;
        bus.cycle(place, true, write, now)
    })
}

/// Many cycles of one kind take their exact time.
fn total(place: impl Fn(u32) -> Place, write: bool) -> u64 {
    let mut bus = Bus::POWER_ON;
    bus.cycle(Place::Port(0x0ffe), false, true, FAR);
    bus.rest = 0;
    let start = bus.end;
    for index in 0..256 {
        cycles(&mut bus, [(place(index), write)]);
    }
    (bus.end - start) / CPU - 512
}

#[test]
fn main_memory_waits_for_another_row() {
    let mut bus = Bus::POWER_ON;
    let ram = |address| at(Region::MainRam, address);
    // Not in the time of a refresh.
    assert_eq!(bus.cycle(ram(0), true, false, FAR + 20 * CPU), 2);
    let waits = cycles(
        &mut bus,
        [
            (ram(0x3fe), false),
            (ram(0x400), true),
            (ram(0x402), true),
            (ram(0x7fe), false),
        ],
    );
    assert_eq!(waits, [0, 3, 0, 0]);
    assert_eq!(bus.rest, 64);
    // A read of another row: 1.75 clocks, and 0.75 behind a write.
    assert_eq!(cycles(&mut bus, [(ram(0), false)]), [2]);
    let waits = cycles(&mut bus, [(ram(2), true), (ram(0x400), false)]);
    assert_eq!((waits, bus.rest), ([0, 0], 192));
    // Another place leaves the row open.
    let waits = cycles(&mut bus, [(Place::Port(0x0ffe), true), (ram(0x500), false)]);
    assert_eq!((waits, bus.rest), ([4, 0], 236));
    // An idle clock.
    let now = bus.end + CPU;
    assert_eq!(bus.cycle(ram(0x500), true, false, now), 2);
    let now = bus.end + CPU;
    assert_eq!(bus.cycle(ram(0x900), true, true, now), 0);
}

#[test]
fn a_refresh_takes_the_bus_and_closes_the_row() {
    let ram = at(Region::MainRam, 0);
    let start = 8 * REFRESH_PERIOD;
    for (clocks, wait) in [(0, 10), (3, 7), (9, 1), (10, 0), (200, 0)] {
        let mut bus = Bus::POWER_ON;
        bus.cycle(ram, true, false, start - 4 * CPU);
        let now = start + clocks * CPU;
        // The read has 1.75 clocks for the closed row, or two after an idle one.
        let row = if clocks == 0 { 1 } else { 2 };
        assert_eq!(bus.cycle(ram, true, false, now), wait + row, "{clocks}");
        assert_eq!(cycles(&mut bus, [(ram, false)])[0], 0);
    }
    // A cycle elsewhere goes on.
    let mut bus = Bus::POWER_ON;
    assert_eq!(bus.cycle(Place::Port(0x0ffe), false, true, start), 4);
}

#[test]
fn a_long_run_of_cycles_carries_the_fractions() {
    let same = |region| move |_| at(region, 0);
    for (region, read, write) in [
        (Region::VramTwoLayers, 1152, 868),
        (Region::SpriteRam, 1152, 868),
        (Region::VramPlanes, 2872, 2470),
        (Region::TextRegisters, 1536, 1024),
        (Region::SettingsRam, 1578, 1024),
        (Region::WaveRam, 14_298, 14_016),
        (Region::SystemRom, 1456, 1456),
    ] {
        assert_eq!(total(same(region), false), read, "{region:?}");
        assert_eq!(total(same(region), true), write, "{region:?}");
    }
    for (port, read, write) in [
        (0x0030, 1649, 1308),
        (0x0ffe, 1649, 1068),
        (0x006c, 1649, 14 * 256),
        (0x04c0, 3931, 3590),
        (0xfd90, 2575, 2302),
    ] {
        assert_eq!(total(|_| Place::Port(port), false), read, "{port:04x}");
        assert_eq!(total(|_| Place::Port(port), true), write, "{port:04x}");
    }
    // Reads of one word after the other, the first at its full length.
    let next = |region| move |index| at(region, 2 * index);
    let following = |full: u64, less: u64| (256 * full - 255 * less) / 256;
    let video = total(next(Region::VramOneLayer), false);
    assert_eq!(video, following(1152, 458));
    let rom = total(next(Region::SystemRom), false);
    assert_eq!(rom, following(1456, 447));
    assert_eq!(total(next(Region::VramOneLayer), true), 868);
}

#[test]
fn a_byte_can_follow_a_byte() {
    for (region, alone, behind) in [
        (Region::VramOneLayer, 1152, 1152 - 458),
        (Region::SystemRom, 1456, 1456 - 447),
    ] {
        let mut bus = Bus::POWER_ON;
        let start = 1000 * CPU;
        let first = bus.cycle(at(region, 0), false, false, start);
        assert_eq!(first, alone >> 8);
        let end = start + (2 + u64::from(first)) * CPU;
        let left = alone % 256;
        for (offset, wait) in [(1, behind), (2, alone)] {
            let mut bus = bus;
            let second = bus.cycle(at(region, offset), false, false, end);
            assert_eq!(second, (left + wait) >> 8, "{region:?} {offset}");
        }
    }
}

#[test]
fn the_controller_waits_for_the_bus_and_keeps_its_pace() {
    let mut bus = Bus::POWER_ON;
    assert_eq!(bus.next_unit(), None);
    bus.set_request(true, FAR);
    assert_eq!(bus.next_unit(), Some(FAR));
    // A cycle is in progress.
    bus.cycle(at(Region::WaveRam, 0), false, false, FAR - CPU);
    let late = bus.end;
    assert!(late > FAR + DMA_CYCLE);
    assert_eq!(bus.next_unit(), Some(late));
    bus.unit(late, false);
    assert_eq!(bus.free_from(late), Some(late + DMA_CYCLE));
    assert_eq!(bus.free_from(late + CPU - 1), Some(late + 26 * CPU - 1));
    assert_eq!(bus.free_from(late + FAR), Some(late + FAR));
    // The next one is a unit after the time that this one was due.
    let next = (FAR + DMA_UNIT).max(late + DMA_CYCLE);
    assert_eq!(bus.next_unit(), Some(next));
    // Too late to catch up.
    let much_later = 100 * FAR;
    bus.unit(much_later, false);
    assert_eq!(bus.next_unit(), Some(much_later + DMA_UNIT));
    // It keeps the bus.
    bus.unit(much_later + DMA_UNIT, true);
    assert_eq!(bus.free_from(much_later + DMA_UNIT), None);
    assert_eq!(bus.next_unit(), Some(much_later + 2 * DMA_UNIT));
    bus.set_hold(false, much_later + DMA_UNIT);
    assert_eq!(bus.next_unit(), Some(much_later + 2 * DMA_UNIT));
}

#[test]
fn a_locked_bus_holds_the_controller_back() {
    let mut bus = Bus::POWER_ON;
    bus.set_hold(false, FAR);
    bus.set_request(true, FAR);
    assert_eq!(bus.next_unit(), None);
    bus.set_hold(true, FAR + 9);
    assert_eq!(bus.next_unit(), Some(FAR + 9));
    bus.unit(FAR + 9, false);
    assert_eq!(bus.next_unit(), Some(FAR + DMA_UNIT));
}

#[test]
fn impossible_states_are_refused() {
    let mut good = Bus::POWER_ON;
    good.set_request(true, FAR);
    good.unit(FAR, true);
    good.cycle(at(Region::MainRam, 0x1f_fffe), true, false, FAR + DMA_UNIT);
    assert_eq!(good.validate(FAR + DMA_UNIT, RamSize::Standard), Ok(()));
    let card = Bus {
        row: 0x3f_ffff >> ROW_BITS,
        ..good
    };
    assert_eq!(card.validate(FAR + DMA_UNIT, RamSize::Expanded), Ok(()));
    for bad in [
        Bus {
            refreshes: 6,
            ..good
        },
        Bus {
            free: 5 * FAR,
            ..good
        },
        Bus {
            ready: 5 * FAR,
            ..good
        },
        Bus {
            allowed: 5 * FAR,
            ..good
        },
        Bus {
            request: false,
            ..good
        },
        // This unit was due long ago.
        Bus {
            request: true,
            ..Bus::POWER_ON
        },
        card,
        Bus {
            next: 0x100_0002,
            ..good
        },
    ] {
        let refused = Err(StateError::InvalidScalar);
        assert_eq!(
            bad.validate(FAR + DMA_UNIT, RamSize::Standard),
            refused,
            "{bad:?}"
        );
    }
}

#[test]
fn higher_cpu_clock_scales_cycles_and_preserves_one_microsecond_wait_port() {
    use crate::enhance::CpuClock;

    for clock in CpuClock::ALL {
        let period = clock.period();
        let mut bus = Bus::POWER_ON;
        // Normal ROM read scales proportionally to the CPU clock period.
        let rom_wait = bus.cycle_with_clock(at(Region::SystemRom, 0), true, false, FAR, period);
        assert_eq!(bus.end - FAR, (CYCLE + u64::from(rom_wait)) * period);
        if clock == CpuClock::X1 {
            let mut stock = Bus::POWER_ON;
            assert_eq!(
                stock.cycle(at(Region::SystemRom, 0), true, false, FAR),
                rom_wait
            );
            assert_eq!(stock.end, bus.end);
        }

        // Port 006Ch write stays at exact 1 µs (MICROSECOND) regardless of CPU multiplier.
        let mut wait_bus = Bus::POWER_ON;
        let port_wait = wait_bus.cycle_with_clock(Place::Port(0x006c), false, true, FAR, period);
        assert_eq!(
            wait_bus.end - FAR,
            MICROSECOND,
            "{clock:?} wait_clocks={port_wait}"
        );

        // DMA free_from_clock aligns to exact multiples of the CPU clock period.
        let mut dma_bus = Bus::POWER_ON;
        dma_bus.set_request(true, FAR);
        dma_bus.unit(FAR, false);
        let granted = dma_bus.free_from_clock(FAR + period, period).unwrap();
        assert_eq!((granted - (FAR + period)) % period, 0);
        assert!(granted >= FAR + DMA_CYCLE);
        assert!(granted - (FAR + DMA_CYCLE) < period);
    }
}
