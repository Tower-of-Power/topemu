// SPDX-License-Identifier: MPL-2.0
//! The ticks of the parts, and how long their work takes.
//!
//! The values marked `choice` stand for durations that no document gives. They
//! have the right order of magnitude, no more.

use top_gdrom::{GdRom, Wait, timing};
use top_holly::bus_dma::Channel;
use top_holly::maple::{DELAY_UNIT_NS, Pattern, TIMEOUT_UNIT_NS};
use top_state::Pod;
use top_time::DcTimebase;

use crate::maple::Exchange;

pub const CORE: u64 = DcTimebase::CORE_CLOCK;
pub const BUS: u64 = DcTimebase::BUS_CLOCK;
pub const MODULE: u64 = DcTimebase::MODULE_CLOCK;
pub const SAMPLE: u64 = DcTimebase::SOUND_SAMPLE;
const SECOND: u64 = DcTimebase::TICKS_PER_SECOND;
const MILLISECOND: u64 = SECOND / 1_000;
const MICROSECOND: u64 = MILLISECOND / 1_000;
/// Crystal of the sound chip's clock, in hertz.
const CRYSTAL_HZ: u64 = 32_768;

/// Channels of Holly's bus DMA.
const CHANNELS: usize = Channel::ALL.len();

/// Bus clocks for the pixels of one tile: one pixel per clock (`choice`,
/// U-5228).
pub const TILE_CLOCKS: u32 = 32 * 32;
/// 32 bytes over the bus of the processor, 64 bits wide (\[1] §2.6).
pub const ROOT_UNIT: u64 = 4 * BUS;
/// 32 bytes over the G2 bus, 16 bits wide at 25 MHz (\[1] §4.2), without the
/// time for the address.
const G2_UNIT: u64 = 16 * 4 * BUS;

/// More than any piece of work takes. The longest are 65,535 seconds until
/// the drive goes to standby.
const LONGEST_WORK: u64 = 0x1_0000 * SECOND;

/// How far each part has got, and when it goes on. A `None` waits for
/// nothing.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Schedule {
    /// The tick of the last pixel clock.
    #[id(1)]
    pub raster: u64,
    /// Bus clocks that the renderer has had.
    #[id(2)]
    pub render: u64,
    /// Core, bus and module clocks that the modules of the processor have had.
    #[id(3)]
    pub on_chip: [u64; 3],
    /// Cycles of the crystal that the clock of the sound chip has had.
    #[id(4)]
    pub crystal: u64,
    /// End of the present sound sample.
    #[id(5)]
    pub sample: u64,
    #[id(6)]
    pub drive_wait: Option<u64>,
    #[id(7)]
    pub drive_motion: Option<u64>,
    /// The channels of Holly's bus DMA.
    #[id(8)]
    pub channels: [Option<u64>; CHANNELS],
    #[id(9)]
    pub sort: Option<u64>,
    /// The DMA controller of the processor.
    #[id(10)]
    pub dmac: Option<u64>,
    #[id(11)]
    pub maple: Option<u64>,
    #[id(12)]
    pub exchange: Exchange,
    /// Holly has a request for channel 2 of the processor under way.
    #[id(13)]
    pub demanded: bool,
}

impl Schedule {
    pub const fn power_on() -> Self {
        Self {
            raster: 0,
            render: 0,
            on_chip: [0; 3],
            crystal: 0,
            sample: SAMPLE,
            drive_wait: None,
            drive_motion: None,
            channels: [None; CHANNELS],
            sort: None,
            dmac: None,
            maple: None,
            exchange: Exchange::None,
            demanded: false,
        }
    }

    /// Whether a machine that has done everything before the tick `cut` can
    /// have this schedule.
    pub fn is_valid(&self, cut: u64) -> bool {
        let [core, bus, module] = self.on_chip;
        let counted = [
            Some(self.raster),
            self.render.checked_mul(BUS),
            core.checked_mul(CORE),
            bus.checked_mul(BUS),
            module.checked_mul(MODULE),
        ];
        let waiting = [
            Some(self.sample),
            self.drive_wait,
            self.drive_motion,
            self.sort,
            self.dmac,
            self.maple,
        ];
        let soon = cut..cut.saturating_add(LONGEST_WORK);
        counted
            .into_iter()
            .all(|tick| tick.is_some_and(|tick| tick <= cut))
            && self.crystal <= crystal_cycles(cut)
            && self.sample % SAMPLE == 0
            && self.sample <= cut.saturating_add(SAMPLE)
            && self.maple.is_some() == (self.exchange != Exchange::None)
            && waiting
                .into_iter()
                .chain(self.channels)
                .flatten()
                .all(|tick| soon.contains(&tick))
    }

    /// Forgets the work of the board and keeps the clocks.
    pub fn reset(&mut self) {
        *self = Self {
            raster: self.raster,
            render: self.render,
            on_chip: self.on_chip,
            crystal: self.crystal,
            sample: self.sample,
            ..Self::power_on()
        };
    }

    /// The earliest tick in the list.
    pub fn due(&self) -> u64 {
        [
            self.drive_wait,
            self.drive_motion,
            self.sort,
            self.dmac,
            self.maple,
        ]
        .into_iter()
        .chain(self.channels)
        .flatten()
        .fold(self.sample, u64::min)
    }

    /// Moves the DMA units that are due at `at` one core clock on.
    pub fn hold_dma(&mut self, at: u64) {
        let units = self.channels.iter_mut();
        for unit in units.chain([&mut self.sort, &mut self.dmac]) {
            if *unit == Some(at) {
                *unit = Some(at + CORE);
            }
        }
    }
}

/// Starts or drops the wait for a piece of work. One that already waits keeps
/// its tick.
pub fn arm(slot: &mut Option<u64>, active: bool, at: u64) {
    if !active {
        *slot = None;
    } else if slot.is_none() {
        *slot = Some(at);
    }
}

/// True when `slot` is due at `at`; it is empty then.
pub fn take(slot: &mut Option<u64>, at: u64) -> bool {
    let due = *slot == Some(at);
    if due {
        *slot = None;
    }
    due
}

/// Whole nanoseconds at `tick`.
pub const fn nanoseconds(tick: u64) -> u64 {
    tick / MICROSECOND * 1_000 + tick % MICROSECOND * 1_000 / MICROSECOND
}

/// Converts nanoseconds to board ticks without overflowing.
pub const fn ticks_from_ns(ns: u64) -> u64 {
    let seconds = ns / 1_000_000_000;
    let rem = ns % 1_000_000_000;
    seconds * SECOND + rem / 1_000 * MICROSECOND + rem % 1_000 * MICROSECOND / 1_000
}

/// Whole cycles of the crystal at `tick`.
pub const fn crystal_cycles(tick: u64) -> u64 {
    tick / SECOND * CRYSTAL_HZ + tick % SECOND * CRYSTAL_HZ / SECOND
}

/// 32 bytes on a channel of Holly's bus DMA.
pub const fn channel_unit(channel: Channel, drive: &GdRom) -> u64 {
    match channel {
        Channel::Drive => ticks_from_ns(drive.dma_burst_ns()),
        Channel::Sound | Channel::External1 | Channel::External2 | Channel::Debug => G2_UNIT,
        Channel::Graphics => ROOT_UNIT,
    }
}

/// A unit of the processor's DMA controller: 64 bits a clock, twice when both
/// ends are memory.
pub fn dmac_unit(bytes: u32, both: bool) -> u64 {
    u64::from(bytes.div_ceil(8)) * if both { 2 * BUS } else { BUS }
}

/// Work of the drive's electronics (`top_gdrom::timing`, U-5261).
pub const fn drive_wait(drive: &GdRom) -> Option<u64> {
    let Some(wait) = drive.wait() else {
        return None;
    };
    let Some(ns) = drive.wait_duration_ns() else {
        return None;
    };
    let ticks = match wait {
        Wait::Sector { to, .. } => {
            let period_ns = timing::sector_period_ns(drive.disc_format(), to, drive.read_speed());
            if ns >= period_ns {
                let sps = timing::sectors_per_second(drive.disc_format(), to, drive.read_speed());
                ticks_from_ns(ns - period_ns) + SECOND / (sps as u64)
            } else {
                ticks_from_ns(ns)
            }
        }
        Wait::Reset | Wait::Command | Wait::Packet | Wait::Block | Wait::Status => {
            ticks_from_ns(ns)
        }
    };
    Some(ticks)
}

/// Work of the drive's mechanism (`top_gdrom::timing`, U-5261).
pub const fn drive_motion(drive: &GdRom) -> Option<u64> {
    let Some(ns) = drive.motion_duration_ns() else {
        return None;
    };
    Some(ticks_from_ns(ns))
}

/// A Maple frame of `words` words with its parity byte.
pub fn maple_frame(words: u32, bits_per_second: u32) -> u64 {
    let bit = if bits_per_second == 1_000_000 {
        2 * DcTimebase::MAPLE_BIT
    } else {
        DcTimebase::MAPLE_BIT
    };
    u64::from(words * 32 + 8) * bit
}

/// The time-out of the Maple host, from the start of a frame.
pub fn maple_timeout(units: u32) -> u64 {
    u64::from(units) * u64::from(TIMEOUT_UNIT_NS) * MICROSECOND / 1_000
}

/// The delay between vertical blanking and a Maple transfer.
pub fn maple_delay(units: u32) -> u64 {
    u64::from(units) * u64::from(DELAY_UNIT_NS) * MICROSECOND / 1_000
}

/// A line pattern. \[1] §5.1.1 gives 160 microseconds for the one that does
/// nothing; the others are a `choice`.
pub const fn maple_pattern(pattern: Pattern) -> u64 {
    match pattern {
        Pattern::Nop => 160 * MICROSECOND,
        Pattern::LightGun | Pattern::Reset | Pattern::LightGunReturn => 10 * MICROSECOND,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversions_do_not_lose_a_unit() {
        assert_eq!(nanoseconds(SECOND), 1_000_000_000);
        assert_eq!(ticks_from_ns(1_000_000_000), SECOND);
        assert_eq!(ticks_from_ns(1_000_000), MILLISECOND);
        assert_eq!(ticks_from_ns(10_000), 10 * MICROSECOND);
        assert_eq!(ticks_from_ns(65_535_000_000_000), 65_535 * SECOND);
        assert_eq!(nanoseconds(CORE * 1_995), 10_000);
        assert_eq!(nanoseconds(DcTimebase::HORIZON) / 1_000_000_000, 45_865_516);
        assert_eq!(crystal_cycles(SECOND - 1), CRYSTAL_HZ - 1);
        assert_eq!(crystal_cycles(3 * SECOND), 3 * CRYSTAL_HZ);
        assert_eq!(maple_timeout(15_000), 300 * MICROSECOND);
        assert_eq!(maple_delay(10), 13 * MILLISECOND);
        assert_eq!(maple_frame(1, 2_000_000), 20 * MICROSECOND);
        assert_eq!(maple_frame(1, 1_000_000), 40 * MICROSECOND);
    }
}
