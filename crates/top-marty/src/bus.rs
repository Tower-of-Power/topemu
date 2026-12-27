// SPDX-License-Identifier: MPL-2.0
//! The bus of the board: how long a cycle of the processor lasts, and when the
//! DMA controller has the bus.
//!
//! A bus cycle of the processor lasts two clocks and the waits of the board.
//! The waits here are fitted to loops that were timed on a console, quirks 92
//! to 96 and U-4761. They are in 1/256 clock, and the bus carries the part of a
//! clock that is left over to the next cycle.

use top_state::{Pod, StateError};

use crate::clock::{CPU, MICROSECOND};
use crate::map::{Location, RamSize, Region};

/// Clocks of a bus cycle without waits.
const CYCLE: u64 = 2;
/// Bytes of a row of main memory, as a power of two.
const ROW_BITS: u32 = 10;
/// No row is open, or no address follows the last cycle.
const NONE: u32 = u32::MAX;

/// Time between two refreshes of main memory.
const REFRESH_PERIOD: u64 = 250 * CPU;
/// Time that a refresh takes.
const REFRESH: u64 = 10 * CPU;

/// Time from one DMA unit to the next, 1917 ns.
pub const DMA_UNIT: u64 = 66_252;
/// Time in which a DMA unit keeps the processor off the bus.
pub const DMA_CYCLE: u64 = 25 * CPU;
/// The most units by which the controller can be late and still catch up.
const DMA_LATE: u64 = 16;

/// Clocks that the board adds to each of the two acknowledge cycles.
const ACKNOWLEDGE_WAIT: u32 = 12 << 8;

/// What a cycle of the processor reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Memory or a window: the place, and the address on the bus.
    Memory(Location, u32),
    /// An I/O port.
    Port(u16),
    /// The interrupt controllers, for a vector.
    Acknowledge,
}

/// The bus. Times are grid ticks since power-on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Bus {
    /// End of the last cycle of the processor.
    #[id(1)]
    end: u64,
    /// The first tick at which the DMA controller does not have the bus.
    #[id(2)]
    free: u64,
    /// The next DMA unit is due at this tick.
    #[id(3)]
    ready: u64,
    /// Refreshes of main memory until its last cycle.
    #[id(4)]
    refreshes: u64,
    /// Open row of main memory.
    #[id(5)]
    row: u32,
    /// Address that follows the last cycle, if that was a read.
    #[id(6)]
    next: u32,
    /// What is left of a wait, in 1/256 clock.
    #[id(7)]
    rest: u8,
    /// The last cycle was a write to main memory.
    #[id(8)]
    wrote: bool,
    /// The processor gives the bus away.
    #[id(9)]
    hold: bool,
    /// The DMA controller asks for the bus.
    #[id(10)]
    request: bool,
    /// The DMA controller did not give the bus back after its last unit.
    #[id(11)]
    kept: bool,
    /// Tick at which the processor last allowed a hold.
    #[id(12)]
    allowed: u64,
}

impl Bus {
    /// At power-on.
    pub const POWER_ON: Self = Self {
        end: 0,
        free: 0,
        ready: 0,
        refreshes: 0,
        row: NONE,
        next: NONE,
        rest: 0,
        wrote: false,
        hold: true,
        request: false,
        kept: false,
        allowed: 0,
    };

    /// A cycle of the processor starts at a tick. Returns the clocks that the
    /// board adds.
    pub fn cycle(&mut self, place: Place, word: bool, write: bool, now: u64) -> u32 {
        self.cycle_with_clock(place, word, write, now, CPU)
    }

    /// Like [`Self::cycle`], using `cpu_clock` grid ticks per processor clock
    /// cycle. The 1 µs wait port (`006Ch`) and DRAM refresh stay on real board
    /// time.
    pub fn cycle_with_clock(
        &mut self,
        place: Place,
        word: bool,
        write: bool,
        now: u64,
        cpu_clock: u64,
    ) -> u32 {
        // An idle bus, and the DMA controller, end a run of cycles.
        let behind = now == self.end;
        let mut refresh = 0;
        let (mut next, mut stored) = (NONE, false);
        let wait = match place {
            Place::Memory(Location { region, offset }, address) => {
                let follows = behind && self.next == address;
                if !write {
                    next = address + 1 + u32::from(word);
                }
                if region == Region::MainRam {
                    refresh = self.refresh(now, cpu_clock);
                    stored = write;
                    self.main_memory(offset >> ROW_BITS, write, behind)
                } else {
                    memory_wait(region, word, write, follows)
                }
            }
            Place::Port(port) => port_wait_for(port, write, cpu_clock),
            Place::Acknowledge => ACKNOWLEDGE_WAIT,
        };
        (self.next, self.wrote) = (next, stored);
        let wait = wait + u32::from(self.rest);
        self.rest = wait as u8;
        let wait = refresh + (wait >> 8);
        self.end = now + (CYCLE + u64::from(wait)) * cpu_clock;
        wait
    }

    /// Clocks until the end of a refresh that has the bus at `now`. A refresh
    /// closes the row.
    fn refresh(&mut self, now: u64, cpu_clock: u64) -> u32 {
        let refreshes = now / REFRESH_PERIOD;
        if refreshes == self.refreshes {
            return 0;
        }
        self.refreshes = refreshes;
        self.row = NONE;
        let end = refreshes * REFRESH_PERIOD + REFRESH;
        end.saturating_sub(now).div_ceil(cpu_clock) as u32
    }

    /// Wait of a cycle in a row of main memory.
    fn main_memory(&mut self, row: u32, write: bool, behind: bool) -> u32 {
        let open = self.row == row;
        self.row = row;
        match (behind, open, write) {
            (false, _, false) => 512,
            (false, _, true) | (true, true, _) => 0,
            (true, false, true) => 832,
            (true, false, false) if self.wrote => 192,
            (true, false, false) => 448,
        }
    }

    /// Latest tick at which the processor released the bus hold.
    #[must_use]
    pub const fn allowed(&self) -> u64 {
        self.allowed
    }

    /// The processor allows a hold of the bus, or stops to.
    pub const fn set_hold(&mut self, allowed: bool, now: u64) {
        self.hold = allowed;
        if allowed {
            self.allowed = now;
        }
    }

    /// The DMA controller asks for the bus or not, from `now` on.
    pub const fn set_request(&mut self, request: bool, now: u64) {
        if request && !self.request && self.ready < now {
            self.ready = now;
        }
        self.request = request;
    }

    /// When the DMA controller makes its next unit, if nothing changes before.
    #[must_use]
    pub fn next_unit(&self) -> Option<u64> {
        let granted = self.request && (self.hold || self.kept);
        granted.then(|| {
            let bus = self.end.max(self.free).max(self.allowed);
            self.ready.max(bus)
        })
    }

    /// The controller made a unit at a tick, that of [`Self::next_unit`].
    /// `kept` tells whether it keeps the bus for another one.
    pub fn unit(&mut self, now: u64, kept: bool) {
        if now > self.ready + DMA_LATE * DMA_UNIT {
            self.ready = now;
        }
        self.ready += DMA_UNIT;
        self.free = now + if kept { DMA_UNIT } else { DMA_CYCLE };
        self.kept = kept;
        self.row = NONE;
        self.next = NONE;
        self.wrote = false;
    }

    /// The first clock at or after `now`, on the clocks of the processor that
    /// `now` is one of, at which the DMA controller does not have the bus. None
    /// if it keeps the bus.
    #[must_use]
    pub fn free_from(&self, now: u64) -> Option<u64> {
        self.free_from_clock(now, CPU)
    }

    /// Like [`Self::free_from`], aligned to `cpu_clock` grid ticks per clock.
    #[must_use]
    pub fn free_from_clock(&self, now: u64, cpu_clock: u64) -> Option<u64> {
        let clocks = self.free.saturating_sub(now).div_ceil(cpu_clock);
        (!self.kept).then(|| now + clocks * cpu_clock)
    }

    /// Check a loaded state against the time and fitted RAM of its machine.
    ///
    /// # Errors
    /// No sequence of cycles leads to the state.
    pub fn validate(&self, now: u64, ram: RamSize) -> Result<(), StateError> {
        let valid = self.refreshes <= now / REFRESH_PERIOD
            && self.free <= now.saturating_add(DMA_UNIT)
            && self.ready <= now.saturating_add(DMA_UNIT)
            && self.allowed <= now
            // An earlier unit was made.
            && self.next_unit().is_none_or(|unit| unit >= now)
            && (self.request || !self.kept)
            && (self.row == NONE || self.row < ram.bytes() >> ROW_BITS)
            && (self.next == NONE || self.next <= 0x100_0000);
        valid.then_some(()).ok_or(StateError::InvalidScalar)
    }
}

/// Wait of a cycle outside main memory. `follows` tells that it is the later
/// part of a read, directly behind the first and at the next address.
const fn memory_wait(region: Region, word: bool, write: bool, follows: bool) -> u32 {
    match (region, write) {
        (Region::VramTwoLayers | Region::VramOneLayer | Region::SpriteRam, true) => 868,
        (Region::VramTwoLayers | Region::VramOneLayer | Region::SpriteRam, false) => {
            1152 - if follows { 458 } else { 0 }
        }
        (Region::VramPlanes | Region::Text, true) => {
            if word {
                2470
            } else {
                1427
            }
        }
        (Region::VramPlanes | Region::Text, false) => {
            if word {
                2872
            } else {
                1845
            }
        }
        (Region::TextRegisters, true) => 1024,
        (Region::TextRegisters, false) => 1536,
        (Region::SettingsRam | Region::BackupRam, true) => 1024,
        (Region::SettingsRam | Region::BackupRam, false) => 1578,
        (Region::WaveRam, true) => 14_016,
        (Region::WaveRam, false) => 14_298,
        // The ROMs, the card, and places without an owner.
        _ => 1456 - if follows { 447 } else { 0 },
    }
}

/// Wait of a cycle at a port.
const fn port_wait_for(port: u16, write: bool, cpu_clock: u64) -> u32 {
    let (read, written) = match port {
        // A write lasts 1 µs, with the two clocks of the cycle.
        0x006c => (
            1649,
            ((MICROSECOND / cpu_clock).saturating_sub(CYCLE) as u32) << 8,
        ),
        0x0060 => (1649 + 748, 1308 + 748),
        0x0200..=0x020f | 0x04d0..=0x04d7 | 0x0600..=0x0605 => (1649, 1308 - 212),
        0x0448..=0x044b => (1649, 1308 + 1029),
        0x04c0..=0x04cd => (1649 + 2282, 1308 + 2282),
        0x04d8..=0x04df => (1649 + 748, 1308 + 811),
        0x3000..=0x3fff => (1649 - 503, 1308 - 444),
        0xfd90..=0xfda5 => (1649 + 926, 1308 + 994),
        _ => match crate::port::decode(port) {
            crate::port::Device::Open => (1649, 1068),
            _ => (1649, 1308),
        },
    };
    if write { written } else { read }
}

#[cfg(test)]
mod tests;
