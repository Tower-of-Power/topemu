// SPDX-License-Identifier: MPL-2.0
//! Unconnected MIDI port (rule 17). Nothing can observe the transmitted
//! data. Count the bits still to send, including all queued frames. The
//! quotient by ten is FIFO occupancy and the remainder belongs to the
//! frame already in the shifter. These counts fit in the low byte of
//! the write-only output word. The high byte holds the divider phase.

use top_state::{Stateful, file};

use crate::{Scsp, ScspState, dma, interrupt, reg};

const FRAME: u8 = 10;
const FULL: u8 = 4 * FRAME;
const STEP: u8 = 32;
const PERIOD: u8 = 45;

impl ScspState {
    pub(super) const fn midi_status(&self) -> u16 {
        let [_, bits] = self.common_at(reg::MIDI_OUT).to_be_bytes();
        let input_empty = 1 << 8;
        input_empty
            | if bits < FRAME {
                1 << 11
            } else if bits >= FULL {
                1 << 12
            } else {
                0
            }
    }

    pub(super) fn write_midi(&mut self) {
        let word = self.common_mut(reg::MIDI_OUT);
        let [phase, bits] = word.to_be_bytes();
        if bits < FULL {
            *word = u16::from_be_bytes([phase, bits + FRAME]);
            *self.common_mut(reg::SCIPD) &= !interrupt::MIDI_OUT;
            *self.common_mut(reg::MCIPD) &= !interrupt::MIDI_OUT;
        }
    }

    pub(super) fn run_midi(&mut self) {
        let word = self.common_mut(reg::MIDI_OUT);
        let [phase, bits] = word.to_be_bytes();
        let next = phase + STEP;
        if next < PERIOD {
            *word = u16::from_be_bytes([next, bits]);
            return;
        }
        *word = u16::from_be_bytes([next - PERIOD, bits.saturating_sub(1)]);
        // The last queued byte has just entered the shifter.
        if bits == FRAME {
            self.raise(interrupt::MIDI_OUT);
        }
    }

    pub(super) const fn valid_midi(&self) -> bool {
        let [phase, bits] = self.common_at(reg::MIDI_OUT).to_be_bytes();
        let pending = self.common_at(reg::SCIPD) | self.common_at(reg::MCIPD);
        self.common_at(reg::MIDI_IN) == 0
            && phase < PERIOD
            && bits < FULL + FRAME
            && pending & interrupt::MIDI_IN == 0
            && (bits < FRAME || pending & interrupt::MIDI_OUT == 0)
    }
}

/// Earlier chips stored writes to both ports without transmitting.
/// Start empty at the phase given by the saved sample counter.
pub(super) fn migrate_v6(prior: file::Prior<'_>, out: &mut ScspState) -> Result<(), file::Error> {
    prior.decode(
        &file::Schema {
            tag: Scsp::CHUNK,
            version: 6,
            previous: Some(dma::migrate_v5),
        },
        out,
    )?;
    let phase = (out.time % u32::from(PERIOD)) * u32::from(STEP) % u32::from(PERIOD);
    *out.common_mut(reg::MIDI_IN) = 0;
    *out.common_mut(reg::MIDI_OUT) = u16::from_be_bytes([phase.to_be_bytes()[3], 0]);
    Ok(())
}
