// SPDX-License-Identifier: MPL-2.0
//! When each unit runs next (crate note 1).

use top_state::Pod;

/// The tick of a unit without work.
pub(crate) const NEVER: u64 = u64::MAX;

/// The units, in the order that decides a tie (ADR-0059 §4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Unit {
    Video,
    Audio,
    /// The part of the PIF that only waits: the boot phase and the reset.
    Pif,
    Serial,
    /// A processor write on the cartridge bus ends.
    CartridgeWrite,
    /// A block of a transfer on the cartridge bus ends.
    Cartridge,
    /// A chip on the cartridge finishes its work.
    Save,
    Display,
    SignalTransfer,
    Signal,
    Processor,
}

const UNITS: [Unit; 11] = [
    Unit::Video,
    Unit::Audio,
    Unit::Pif,
    Unit::Serial,
    Unit::CartridgeWrite,
    Unit::Cartridge,
    Unit::Save,
    Unit::Display,
    Unit::SignalTransfer,
    Unit::Signal,
    Unit::Processor,
];

/// The tick of the next part of each unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Schedule {
    #[id(1)]
    due: [u64; UNITS.len()],
}

impl Schedule {
    /// Only the processor and the video interface have work.
    pub(crate) const fn new() -> Self {
        let mut due = [NEVER; UNITS.len()];
        due[Unit::Video as usize] = 0;
        due[Unit::Processor as usize] = 0;
        Self { due }
    }

    pub(crate) const fn get(&self, unit: Unit) -> u64 {
        self.due[unit as usize]
    }

    pub(crate) const fn set(&mut self, unit: Unit, tick: u64) {
        self.due[unit as usize] = tick;
    }

    pub(crate) const fn waits(&self, unit: Unit) -> bool {
        self.get(unit) == NEVER
    }

    /// The earliest part.
    pub(crate) fn first(&self) -> (u64, Unit) {
        let mut first = (self.due[0], UNITS[0]);
        for (&tick, unit) in self.due.iter().zip(UNITS).skip(1) {
            if tick < first.0 {
                first = (tick, unit);
            }
        }
        first
    }

    /// The tick of the earliest part of a unit that is not a processor. All of
    /// them go before the processors on a tie.
    pub(crate) fn first_device(&self) -> u64 {
        self.due[..Unit::Signal as usize]
            .iter()
            .copied()
            .min()
            .unwrap_or(NEVER)
    }

    /// Whether every part is at or after a cut. The video interface always has
    /// one.
    pub(crate) fn is_valid(&self, cut: u64) -> bool {
        self.due.iter().all(|&tick| tick >= cut) && !self.waits(Unit::Video)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ADR-0059 §4. Another order is another revision.
    #[test]
    fn a_tie_goes_by_the_order_of_revision_1() {
        assert_eq!(crate::TIE_REVISION, 1);
        let mut schedule = Schedule {
            due: [7; UNITS.len()],
        };
        let order = [
            Unit::Video,
            Unit::Audio,
            Unit::Pif,
            Unit::Serial,
            Unit::CartridgeWrite,
            Unit::Cartridge,
            Unit::Save,
            Unit::Display,
            Unit::SignalTransfer,
            Unit::Signal,
            Unit::Processor,
        ];
        for unit in order {
            assert_eq!(schedule.first(), (7, unit));
            schedule.set(unit, NEVER);
        }
        // Time comes before the order.
        schedule.set(Unit::Video, 9);
        schedule.set(Unit::Processor, 8);
        assert_eq!(schedule.first(), (8, Unit::Processor));
    }
}
