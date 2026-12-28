// SPDX-License-Identifier: MPL-2.0
//! Clocks as exact rationals.
//!
//! | Clock                         | Value                         | Source                     |
//! |-------------------------------|-------------------------------|----------------------------|
//! | application processor         | 528 000 000 Hz (nominal)      | developer guide §2.1       |
//! | system bus                    | 133 MHz (nominal)             | developer guide §3.1       |
//! | field rate                    | 60 000 / 1001 Hz              | System M television        |
//! | line rate                     | 4 500 000 / 286 Hz            | System M television        |
//! | lines per frame               | 525                           | System M television        |
//! | NTSC colour subcarrier        | 315 000 000 / 88 Hz           | ITU-R BT.470               |
//! | PAL-M colour subcarrier       | 511 312 500 / 143 Hz          | 227.25 × line rate         |
//!
//! The processor clock is the unit of the instruction-cost model (plan D5), not a claim of
//! cycle accuracy: the chip's PLL chain and bus ratio are U-5402. A game observes time in
//! whole milliseconds ([`CPU_HZ`] / 1000 cost units each) and in posted frames.

use crate::Region;
use top_time::{Time, ZeeboTimebase};

/// A frequency as an exact fraction of hertz.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hz {
    pub num: u64,
    pub den: u64,
}

/// Nominal application processor clock, the unit of the cost model.
pub const CPU_HZ: u64 = ZeeboTimebase::TICKS_PER_SECOND;
/// Cost units in one millisecond of the clocks a game reads.
pub const CPU_UNITS_PER_MS: u64 = ZeeboTimebase::MILLISECOND;

/// Field rate of the composite output in both regions.
pub const FIELD_RATE: Hz = Hz {
    num: 60_000,
    den: 1001,
};
/// Line rate of the composite output in both regions.
pub const LINE_RATE: Hz = Hz {
    num: 4_500_000,
    den: 286,
};
/// Lines per frame (two fields).
pub const LINES_PER_FRAME: u32 = 525;

/// NTSC colour subcarrier.
pub const NTSC_SUBCARRIER: Hz = Hz {
    num: 315_000_000,
    den: 88,
};
/// PAL-M colour subcarrier: 227.25 times the line rate.
pub const PAL_M_SUBCARRIER: Hz = Hz {
    num: 511_312_500,
    den: 143,
};

/// Colour subcarrier of a region's composite output. Presentation only.
#[must_use]
pub const fn subcarrier(region: Region) -> Hz {
    match region {
        Region::Brazil => PAL_M_SUBCARRIER,
        Region::Mexico => NTSC_SUBCARRIER,
    }
}

/// Cost units in one field: `CPU_HZ * 1001 / 60000` = 8 808 800 exactly.
pub const CPU_UNITS_PER_FIELD: u64 = ZeeboTimebase::FIELD;

/// The field edge that shows a frame posted at `units` cost units since session start: the
/// first one after it. A post on the tick of an edge comes after that edge (ADR-0062 §5.3), so
/// it is shown one field later. When the console takes a frame is U-5430.
/// Returns the terminal sentinel `u64::MAX` if no later field is live.
#[must_use]
pub const fn field_edge_after(units: u64) -> u64 {
    let delta = CPU_UNITS_PER_FIELD - units % CPU_UNITS_PER_FIELD;
    match ZeeboTimebase.checked_deadline(Time::zeebo(units), delta) {
        Some(at) => at.edge,
        None => u64::MAX,
    }
}
