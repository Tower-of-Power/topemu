// SPDX-License-Identifier: MPL-2.0
//! Original scalar implementation used for differential testing.

use super::*;

impl Antic {
    pub(crate) fn reference_enter_slot(&mut self) {
        let beam = self.beam();
        let s = &mut self.s;
        if let Some(base) = s.font_writes[0] {
            s.chbase = base;
        }
        s.font_writes = [s.font_writes[1], None];
        match beam.cycle {
            0 => {
                s.first = s.late_row_end || beam.line == 8;
                s.phantom_entry = s.dmactl & (DL | PM) == DL;
                s.phantom_first = 0;
                s.opcode_address = s.dlist;
                s.opcode_enabled = s.dmactl & DL != 0;
                s.pixels.clear_line();
                s.write_cursor = 0;
                s.glyph_cursor = 0;
                s.bitmap_cursor = 0;
                s.refresh_pending = false;
                if beam.frame_cut() {
                    s.operand = false;
                    s.pixels.hires_blank = video::hires(s.mode());
                    s.clock = dma::Clock::IDLE;
                } else if beam.line == 8 {
                    s.pixels.hires_blank = false;
                }
                s.clock.reset_edges(s.window());
                self.dirty = true;
            }
            1 if beam.line == 8 => s.waiting = false,
            6 => s.early_row_end = s.row == s.last_row(),
            7 => s.status_edge(beam),
            8 => {
                s.active.nmi = s.nmi_qualified;
                s.nmi_qualified = !s.nmi_qualified && s.nmien & s.nmi_source != 0;
            }
            9 => {
                s.active.nmi = s.nmi_qualified;
                s.nmi_qualified = false;
                s.nmi_source = 0;
            }
            105 if s.wsync_line == Some(s.line) => s.wsync_line = None,
            109 => s.late_row_end = s.row == s.last_row(),
            _ => (),
        }
        let c = beam.cycle;
        if (25..=57).contains(&c) && c % 4 == 1 {
            s.refresh_pending = true;
        } else if c == 107 {
            s.refresh_pending = false;
        }
        s.clock.reference_capture(c);
    }
}

impl AnticState {
    pub(crate) fn reference_consume_playfield(&mut self, plan: u8, next: u8, byte: u8) {
        let store = self.cycle == 0
            || self.cycle >= 7
            || (self.active.special == Special::None && !dma::is_real(plan));
        let name = self.buffer_byte(self.glyph_cursor);
        if plan & (NAME | BITMAP) != 0 {
            self.scan = increment_low(self.scan, 0x0fff);
            if store {
                if let Some(entry) = self.buffer.get_mut(usize::from(self.write_cursor)) {
                    *entry = byte;
                }
            }
            reference_advance_cursor(&mut self.write_cursor);
        }
        if plan & GLYPH != 0 {
            reference_advance_cursor(&mut self.glyph_cursor);
            if store {
                self.queue_glyph(byte, name);
            }
        }
        if store && plan & (BITMAP | REPLAY) != 0 {
            let mut cursor = self.bitmap_cursor;
            if next & (BITMAP | REPLAY) != 0 {
                reference_advance_cursor(&mut cursor);
            }
            self.pixels
                .queue_bitmap(self.cycle, cursor, plan & FAST_MODE8 != 0);
            reference_advance_cursor(&mut self.bitmap_cursor);
        }
    }

    pub(crate) fn reference_special(&self) -> Special {
        if !(8..248).contains(&self.line) {
            return Special::None;
        }
        match self.cycle {
            0 if self.dmactl & PM != 0 || self.missile_carry.is_some() => Special::Missile,
            1 if !self.waiting && self.first && self.opcode_enabled => Special::Opcode,
            2..=5 if self.dmactl & PLAYERS != 0 => Special::player(self.cycle),
            6 if self.operand && self.dmactl & DL != 0 => Special::OperandLow,
            7 if self.operand && self.dmactl & DL != 0 => Special::OperandHigh,
            _ => Special::None,
        }
    }
}

fn reference_advance_cursor(cursor: &mut u8) {
    *cursor = (*cursor + 1) % 63;
}
