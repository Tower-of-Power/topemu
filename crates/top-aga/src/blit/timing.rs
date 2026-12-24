// SPDX-License-Identifier: MPL-2.0
//! One colour clock of the sequencer described in [`super`].

use super::{A, B, Blitter, C, ChipRam, EFE, IFE, LINE, SING, USEA, USEB, USEC, USED};
use crate::slot::BlitterRequest;

const GROUP_START: u8 = 2;
const DRAIN_WAIT: u8 = 6;
const DRAIN_WRITE: u8 = 7;
const DRAIN_READY: u8 = 8;

const FILL_MODE: u8 = 0x10;
const LINE_MODE: u8 = 0x20;

#[derive(Clone, Copy)]
enum Cycle {
    Idle,
    ReadA,
    ReadB,
    ReadC,
    WriteD,
}

pub(super) const fn finishing(phase: u8) -> bool {
    matches!(phase, DRAIN_WAIT | DRAIN_WRITE)
}

impl Blitter {
    pub(super) fn start_slots(&mut self) {
        let [high, _] = self.control0.to_be_bytes();
        self.slot_control = high & 0x0F;
        if self.control1 & LINE != 0 {
            self.slot_control |= LINE_MODE;
        } else if self.control1 & (IFE | EFE) != 0 {
            self.slot_control |= FILL_MODE;
        }
        self.slot_phase = 0;
    }

    fn channels(&self) -> u16 {
        u16::from(self.slot_control & 0x0F) << 8
    }

    fn line_mode(&self) -> bool {
        self.slot_control & LINE_MODE != 0
    }

    fn group_cycle(&self) -> (Cycle, bool) {
        let phase = self.slot_phase - GROUP_START;
        let channels = self.channels();
        if self.line_mode() {
            let read = channels & USEC != 0;
            let write = read && (self.control1 & SING == 0 || !self.dot);
            return match phase {
                1 if read => (Cycle::ReadC, false),
                3 if write => (Cycle::WriteD, true),
                3 => (Cycle::Idle, true),
                _ => (Cycle::Idle, false),
            };
        }

        let b = channels & USEB != 0;
        let c = channels & USEC != 0;
        let d = channels & USED != 0;
        let extra = d && (c || self.slot_control & FILL_MODE != 0);
        let source_c = 1 + u8::from(b);
        let last = source_c + u8::from(extra);
        let write = source_c + u8::from(c);
        let cycle = match phase {
            0 if channels & USEA != 0 => Cycle::ReadA,
            1 if b => Cycle::ReadB,
            p if p == source_c && c => Cycle::ReadC,
            p if p == write && self.pending.valid => Cycle::WriteD,
            _ => Cycle::Idle,
        };
        (cycle, phase == last)
    }

    /// What to submit as [`crate::slot::Requests::blitter`] for this clock.
    #[must_use]
    pub fn request(&self) -> BlitterRequest {
        if !self.active() || self.slot_phase == DRAIN_WAIT {
            return BlitterRequest::None;
        }
        if self.slot_phase >= DRAIN_WRITE {
            return if self.pending.valid {
                BlitterRequest::Final
            } else {
                BlitterRequest::None
            };
        }
        if self.slot_phase < GROUP_START || matches!(self.group_cycle().0, Cycle::Idle) {
            BlitterRequest::Idle
        } else {
            BlitterRequest::Access
        }
    }

    /// Advances one colour clock after arbitration. Pass the second value
    /// from [`crate::slot::Allocator::grant_with_blitter`] as `advance`.
    /// Call once per clock, even when the Blitter cannot advance its DMA.
    /// Returns true on the clock that raises the Blitter interrupt request.
    pub fn clock(&mut self, advance: bool, ram: &mut impl ChipRam) -> bool {
        if !self.active() {
            return false;
        }
        match self.slot_phase {
            DRAIN_WAIT => {
                self.slot_phase = DRAIN_WRITE;
                false
            }
            DRAIN_WRITE | DRAIN_READY => {
                let completed = self.slot_phase == DRAIN_WRITE;
                self.slot_phase = DRAIN_READY;
                if advance {
                    self.flush(ram);
                }
                completed
            }
            _ if advance => self.advance_slot(ram),
            _ => false,
        }
    }

    fn advance_slot(&mut self, ram: &mut impl ChipRam) -> bool {
        if self.slot_phase < GROUP_START {
            if self.slot_phase == 0 {
                self.zero = true;
            }
            self.slot_phase += 1;
            return false;
        }

        let (cycle, last) = self.group_cycle();
        let line = self.line_mode();
        match cycle {
            Cycle::ReadA => self.data_a = self.fetch(A, ram),
            Cycle::ReadB => {
                let word = self.fetch(B, ram);
                self.write_data_b(word);
            }
            Cycle::ReadC if line => {
                self.data_c = ram.read(self.pointer[C] & super::ADDRESS_MASK);
            }
            Cycle::ReadC => self.data_c = self.fetch(C, ram),
            Cycle::WriteD if !line => self.flush(ram),
            Cycle::Idle | Cycle::WriteD => {}
        }
        if !last {
            self.slot_phase += 1;
            return false;
        }

        let destination = self.channels() & USED != 0;
        if line {
            self.finish_line_pixel(matches!(cycle, Cycle::WriteD), ram);
        } else {
            self.finish_area_word(destination);
        }
        self.slot_phase = GROUP_START;
        if self.rows == 0 && !line && destination {
            self.slot_phase = DRAIN_WAIT;
            return false;
        }
        self.rows == 0
    }
}
