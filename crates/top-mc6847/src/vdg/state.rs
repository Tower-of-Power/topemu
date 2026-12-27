// SPDX-License-Identifier: MPL-2.0
//! In-flight fetches and shifter. The next raster coordinate determines
//! sync and blanking on the preceding dot, except at cold start. RP can
//! depend on a mode pin that has changed since that dot.

use super::{
    ADDRESS_MASK, DOTS_PER_LINE_U16, FetchSample, LINES_PER_FIELD_U16, Mc6847, ModePins, Signals,
    is_active_dot, is_active_line, is_fs_low_line, is_hblank_dot, is_hs_low_dot, is_vblank_line,
};
use top_state::{Pod, StateError};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Sample {
    #[id(1)]
    data: u8,
    #[id(2)]
    pins: u8,
}

impl From<FetchSample> for Sample {
    fn from(value: FetchSample) -> Self {
        Self {
            data: value.data,
            pins: value.pins.raw(),
        }
    }
}

impl From<Sample> for FetchSample {
    fn from(value: Sample) -> Self {
        Self::new(value.data, ModePins::from_raw(value.pins))
    }
}

/// Portable state between dots. No display RAM or character mask.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Snapshot {
    #[id(1)]
    line: u16,
    #[id(2)]
    dot: u16,
    #[id(3)]
    pins: u8,
    #[id(4)]
    ms_low: bool,
    #[id(5)]
    row_base: u16,
    #[id(6)]
    address_counter: u16,
    #[id(7)]
    row_line: u8,
    #[id(8)]
    prefetched_first: bool,
    #[id(9)]
    next_sample: Sample,
    #[id(10)]
    active_sample: Sample,
    #[id(11)]
    element_dot: u8,
    #[id(12)]
    rp_pending: bool,
    /// None before the first dot. RP depends on the pins at the preceding dot.
    #[id(13)]
    previous_rp: Option<bool>,
}

impl Mc6847 {
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            line: self.line,
            dot: self.dot,
            pins: self.pins.raw(),
            ms_low: self.ms_low,
            row_base: self.row_base,
            address_counter: self.address_counter,
            row_line: self.row_line,
            prefetched_first: self.prefetched_first,
            next_sample: self.next_sample.into(),
            active_sample: self.active_sample.into(),
            element_dot: self.element_dot,
            rp_pending: self.rp_pending,
            previous_rp: (self.line != 0 || self.dot != 0 || self.last_signals.hs_low)
                .then_some(self.last_signals.rp_low),
        }
    }

    /// Reconstruct the chip at the next dot without consulting display RAM.
    ///
    /// # Errors
    /// Rejects invalid raster, address, fetch and shifter positions.
    pub fn from_snapshot(s: &Snapshot) -> Result<Self, StateError> {
        let active_sample = FetchSample::from(s.active_sample);
        let width = active_sample.pins.mode().dots_per_byte();
        if s.line >= LINES_PER_FIELD_U16
            || s.dot >= DOTS_PER_LINE_U16
            || s.row_base > ADDRESS_MASK
            || s.address_counter > ADDRESS_MASK
            || s.row_line >= crate::CELL_HEIGHT_LINES
            || s.element_dot >= width
            || (s.dot == 0 && (s.element_dot != 0 || s.rp_pending))
            || (s.previous_rp.is_none() && (s.line != 0 || s.dot != 0))
        {
            return Err(StateError::InvalidScalar);
        }
        let active = is_active_line(s.line);
        let earliest = crate::ACTIVE_START_DOT - 16;
        let latest = crate::ACTIVE_START_DOT - 8;
        let shifted = s
            .dot
            .min(crate::ACTIVE_END_DOT)
            .saturating_sub(crate::ACTIVE_START_DOT);
        if ((!active || shifted == 0) && s.element_dot != 0)
            || (active && u16::from(s.element_dot) % 8 != shifted % 8)
            || (s.prefetched_first && (!active || s.dot <= earliest))
            || (!s.prefetched_first && active && s.dot > latest)
            || (s.rp_pending && (!active || s.dot < crate::ACTIVE_END_DOT))
        {
            return Err(StateError::InvalidScalar);
        }
        let (line, dot) = if s.dot == 0 {
            (
                (s.line + LINES_PER_FIELD_U16 - 1) % LINES_PER_FIELD_U16,
                DOTS_PER_LINE_U16 - 1,
            )
        } else {
            (s.line, s.dot - 1)
        };
        let mut last_signals = if let Some(rp_low) = s.previous_rp {
            // Only a completed active row can assert RP. The line wrap
            // clears the request after sampling the final sync dot.
            if rp_low
                && (!is_active_line(line) || !is_hs_low_dot(dot) || (s.dot != 0 && !s.rp_pending))
            {
                return Err(StateError::InvalidScalar);
            }
            Signals {
                hs_low: is_hs_low_dot(dot),
                fs_low: is_fs_low_line(line),
                rp_low,
                hblank: is_hblank_dot(dot),
                vblank: is_vblank_line(line),
                active_display: is_active_line(line) && is_active_dot(dot),
                address_driven: !s.ms_low,
            }
        } else {
            Self::power_on().signals()
        };
        last_signals.address_driven = !s.ms_low;
        Ok(Self {
            line: s.line,
            dot: s.dot,
            pins: ModePins::from_raw(s.pins),
            ms_low: s.ms_low,
            row_base: s.row_base,
            address_counter: s.address_counter,
            row_line: s.row_line,
            prefetched_first: s.prefetched_first,
            next_sample: s.next_sample.into(),
            active_sample,
            element_dot: s.element_dot,
            element_width: width,
            rp_pending: s.rp_pending,
            last_signals,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BlankCharacterRom, DOTS_PER_FIELD, SliceBus};

    #[test]
    fn every_dot_restores_across_pin_changes_and_field_wrap() {
        let mut chip = Mc6847::new();
        let mut ram = SliceBus::new(&[0x41, 0x5a, 0xa5]);
        for tick in 0..=DOTS_PER_FIELD {
            let mode = (tick / 23).to_le_bytes()[0];
            chip.set_pins(ModePins::from_raw(mode));
            chip.set_ms_low(tick % 13 == 0);
            let restored = Mc6847::from_snapshot(&chip.snapshot()).unwrap();
            assert_eq!(restored, chip, "dot {tick}");
            chip.step_dot(&mut ram, &BlankCharacterRom);
        }
    }

    #[test]
    fn impossible_beam_fetch_and_shift_are_rejected() {
        let cold = Mc6847::new().snapshot();
        for bad in [
            Snapshot {
                dot: DOTS_PER_LINE_U16,
                ..cold
            },
            Snapshot {
                line: LINES_PER_FIELD_U16,
                ..cold
            },
            Snapshot {
                prefetched_first: true,
                ..cold
            },
            Snapshot {
                element_dot: 1,
                ..cold
            },
            Snapshot {
                previous_rp: Some(true),
                dot: 8,
                ..cold
            },
            Snapshot {
                previous_rp: Some(true),
                dot: crate::HSYNC_START_DOT + 1,
                ..cold
            },
            Snapshot {
                line: crate::ACTIVE_START_LINE,
                dot: crate::HSYNC_START_DOT + 1,
                prefetched_first: true,
                previous_rp: Some(true),
                ..cold
            },
        ] {
            assert_eq!(Mc6847::from_snapshot(&bad), Err(StateError::InvalidScalar));
        }
    }
}
