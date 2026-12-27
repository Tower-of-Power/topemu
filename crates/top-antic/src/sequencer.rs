// SPDX-License-Identifier: MPL-2.0

use super::{
    Antic, AnticState, Beam, DL, DLI, HEIGHTS, PLAYERS, PM, PmDelivery, PmTarget, RNMI, Special,
    VBI,
    dma::{self, BITMAP, FAST_MODE8, GLYPH, NAME, REPLAY},
    video,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum LineEdge {
    None,
    Start,
    Opcode,
    EarlyRow,
    Status,
    NmiFirst,
    NmiSecond,
    Refresh,
    Wsync,
    RefreshEnd,
    LateRow,
}

const WSYNC_RELEASE: u8 = 105;

// These strobes depend only on the cycle, independently of DMA ownership.
static LINE_EDGES: [LineEdge; crate::SLOTS_PER_LINE as usize] = {
    let mut edges = [LineEdge::None; crate::SLOTS_PER_LINE as usize];
    edges[0] = LineEdge::Start;
    edges[1] = LineEdge::Opcode;
    edges[6] = LineEdge::EarlyRow;
    edges[7] = LineEdge::Status;
    edges[8] = LineEdge::NmiFirst;
    edges[9] = LineEdge::NmiSecond;
    let mut refresh = 25;
    while refresh <= 57 {
        edges[refresh] = LineEdge::Refresh;
        refresh += 4;
    }
    edges[WSYNC_RELEASE as usize] = LineEdge::Wsync;
    edges[107] = LineEdge::RefreshEnd;
    edges[109] = LineEdge::LateRow;
    edges
};

impl Antic {
    /// Open an ordinary slot and emit even AN in one phase transition.
    /// Returns `None` with no change when the split opening is required.
    #[inline]
    pub fn open_plain_slot(&mut self, bus: u8) -> Option<(crate::SlotStart, crate::PreCpu)> {
        let (rdy, even_an) = self.try_open_plain_slot(bus, false)?;
        let start = crate::SlotStart {
            halt: false,
            rdy,
            nmi: false,
            refresh: false,
            special_address: None,
        };
        Some((start, crate::PreCpu { even_an, pm: None }))
    }

    /// Open a plain slot only when RDY is high, returning its even AN code.
    /// A rejected opening leaves the slot untouched.
    #[inline]
    pub fn open_ready_slot(&mut self, bus: u8) -> Option<u8> {
        self.try_open_plain_slot(bus, true).map(|(_, an)| an)
    }

    #[inline]
    fn try_open_plain_slot(&mut self, bus: u8, require_ready: bool) -> Option<(bool, u8)> {
        let s = &mut self.s;
        let cycle = usize::from(s.cycle);
        // C0–C7 can deliver phantom P/M or update opening-only latches.
        if self.dirty
            || cycle < 8
            || self.slots[cycle] != 0
            || LINE_EDGES[cycle] != LineEdge::None
            || s.cycle >= self.next_capture
            || s.font_writes != [None; 2]
            || s.active.phase != crate::Phase::Closed
        {
            return None;
        }
        let rdy = s.wsync_line.is_none() || s.wsync_grace;
        if require_ready && !rdy {
            return None;
        }
        s.wsync_grace = false;
        s.active = crate::Active {
            phase: crate::Phase::Transfer,
            previous_bus: bus,
            special_byte: bus,
            ..crate::Active::CLOSED
        };
        Some((rdy, self.an(false)))
    }

    #[inline]
    pub(super) fn enter_slot(&mut self) {
        let s = &mut self.s;
        if let Some(base) = s.font_writes[0] {
            s.chbase = base;
        }
        if s.font_writes != [None; 2] {
            s.font_writes = [s.font_writes[1], None];
        }
        let cycle = s.cycle;
        let edge = LINE_EDGES[usize::from(cycle)];
        if edge != LineEdge::None {
            self.enter_edge(edge);
        }
        self.capture_edges(cycle);
    }

    #[inline]
    pub(super) fn enter_memory_slot(&mut self) {
        // No font writes or early strobes. Keep the frequent refresh request
        // inline and use the split opening for the three late strobes.
        let cycle = self.s.cycle;
        match LINE_EDGES[usize::from(cycle)] {
            LineEdge::None => (),
            LineEdge::Refresh => self.s.refresh_pending = true,
            edge => self.enter_edge(edge),
        }
        self.capture_edges(cycle);
    }

    #[inline]
    fn capture_edges(&mut self, cycle: u8) {
        // Only the two comparator deadlines can change the capture latches.
        if cycle >= self.next_capture {
            self.s.clock.capture(cycle);
            self.next_capture = self.s.clock.next_capture();
        }
    }

    fn enter_edge(&mut self, edge: LineEdge) {
        let beam = self.beam();
        let s = &mut self.s;
        match edge {
            LineEdge::Start => {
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
                self.next_capture = s.clock.next_capture();
                self.dirty = true;
                self.update_video();
            }
            LineEdge::Opcode if beam.line == 8 => s.waiting = false,
            LineEdge::EarlyRow => s.early_row_end = s.row == s.last_row(),
            LineEdge::Status => {
                s.status_edge(beam);
                if beam.line == 248 {
                    self.update_video();
                }
            }
            LineEdge::NmiFirst => {
                s.active.nmi = s.nmi_qualified;
                s.nmi_qualified = !s.nmi_qualified && s.nmien & s.nmi_source != 0;
            }
            LineEdge::NmiSecond => {
                s.active.nmi = s.nmi_qualified;
                s.nmi_qualified = false;
                s.nmi_source = 0;
            }
            LineEdge::Wsync if s.releases_wsync() => s.wsync_line = None,
            LineEdge::LateRow => s.late_row_end = s.row == s.last_row(),
            LineEdge::Refresh => s.refresh_pending = true,
            LineEdge::RefreshEnd => s.refresh_pending = false,
            _ => (),
        }
    }

    pub(super) fn configure_line(&mut self) {
        let s = &mut self.s;
        let old_mode = s.clock.previous_mode;
        if s.first {
            let scroll = s.mode() >= 2 && s.ir & 0x20 != 0;
            s.row = if scroll && !s.scrolling { s.vscroll } else { 0 };
            s.scroll_exit = s.scrolling && !scroll;
            s.scrolling = scroll;
            s.operand = !s.waiting && (s.mode() == 1 || (s.mode() >= 2 && s.ir & 0x40 != 0));
        } else {
            s.row = (s.row + 1) & 15;
            s.operand = !s.waiting && s.mode() == 1;
        }
        s.clock.change_mode(old_mode, s.mode());
        s.clock.reset_edges(s.window());
        self.next_capture = s.clock.next_capture();
        self.dirty = true;
        self.update_video();
    }

    pub(super) fn retime(&mut self) {
        self.s.clock.retime(self.s.cycle, self.s.window());
        self.next_capture = self.s.clock.next_capture();
        self.dirty = true;
    }
}

impl AnticState {
    pub(super) fn releases_wsync(&self) -> bool {
        self.cycle == WSYNC_RELEASE && self.wsync_line == Some(self.line)
    }

    pub(super) fn refresh(&mut self) {
        self.refresh_pending = false;
        self.refresh_row = self.refresh_row.wrapping_add(1);
    }

    pub(super) const fn mode(&self) -> u8 {
        self.ir & 15
    }

    const fn last_row(&self) -> u8 {
        if self.scroll_exit {
            self.vscroll
        } else if self.mode() == 0 {
            (self.ir >> 4) & 7
        } else {
            HEIGHTS[self.mode() as usize] - 1
        }
    }

    fn status_edge(&mut self, beam: Beam) {
        let source = if beam.line == 248 {
            VBI
        } else if beam.visible() && self.early_row_end {
            self.ir & DLI
        } else {
            0
        };
        self.nmi_source = source;
        self.nmi_qualified = self.nmien & source != 0 || (source == VBI && self.rnmi);
        if source != 0 {
            self.nmist = 0x1f | (self.nmist & RNMI) | source;
        }
        if beam.line == 248 {
            self.nmist |= u8::from(self.rnmi) * RNMI;
            self.ir = 0;
            self.waiting = true;
            self.scroll_exit = false;
            self.late_row_end = true;
        }
    }

    pub(super) fn special(&self) -> Special {
        if self.cycle >= 8 || !(8..248).contains(&self.line) {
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

    pub(super) fn pm_address(&self, section: u8, lines: u16) -> u16 {
        let delayed = self.cycle == 113;
        let y = if delayed {
            (self.line + 1) % lines
        } else {
            self.line
        };
        let (base, stride) = self.pm_geometry();
        let row = if stride == 0x100 { y } else { y / 2 };
        base | (u16::from(section) * stride + row)
    }

    pub(super) fn pm_geometry(&self) -> (u16, u16) {
        let (mask, stride) = if self.dmactl & 0x10 != 0 {
            (0xf8, 0x100)
        } else {
            (0xfc, 0x80)
        };
        (u16::from(self.pmbase & mask) << 8, stride)
    }

    pub(super) fn special_address(&self, special: Special, lines: u16) -> Option<u16> {
        match special {
            Special::None => None,
            Special::Opcode => Some(self.opcode_address),
            Special::OperandLow | Special::OperandHigh => Some(self.dlist),
            Special::Missile => Some(
                self.missile_carry
                    .unwrap_or_else(|| self.pm_address(3, lines)),
            ),
            _ => Some(self.pm_address(special as u8 - Special::Player0 as u8 + 4, lines)),
        }
    }

    pub(super) fn pm_delivery(&mut self, special: Special, byte: u8) -> Option<PmDelivery> {
        let (target, byte) = if let Some(target) = special.pm_target() {
            if special == Special::Missile && self.dmactl & PLAYERS == 0 {
                self.phantom_first = 3;
            }
            (target, byte)
        } else if special == Special::Opcode && self.phantom_entry {
            self.phantom_first = 4;
            (PmTarget::Missiles, byte)
        } else {
            let first = self.phantom_first;
            if first == 0 || !(first..first + 4).contains(&self.cycle) {
                return None;
            }
            (
                PmTarget::Player(self.cycle - first),
                self.active.previous_bus,
            )
        };
        Some(PmDelivery {
            target,
            byte,
            odd_line: self.line & 1 != 0,
        })
    }

    pub(super) fn complete_special(&mut self, special: Special, byte: u8) {
        if self.cycle == 0 {
            self.missile_carry = None;
        }
        match special {
            Special::Opcode => {
                self.dlist = increment_low(self.dlist, 0x03ff);
                self.ir = byte;
            }
            Special::OperandLow => {
                self.dlist = increment_low(self.dlist, 0x03ff);
                self.operand_low = byte;
            }
            Special::OperandHigh => {
                self.dlist = increment_low(self.dlist, 0x03ff);
                let address = u16::from_le_bytes([self.operand_low, byte]);
                if self.mode() == 1 {
                    self.dlist = address;
                    self.waiting = self.ir & 0x40 != 0;
                } else {
                    self.scan = address;
                }
            }
            _ => (),
        }
    }

    fn buffer_byte(&self, cursor: u8) -> u8 {
        self.buffer
            .get(usize::from(cursor))
            .copied()
            .unwrap_or(0xff)
    }

    fn glyph_address(&self, name: u8) -> u16 {
        let mode = self.mode();
        let (base, size) = self.charset_geometry(mode >= 6);
        let name_mask = size / 8 - 1;
        let row = if matches!(mode, 5 | 7) {
            self.row / 2
        } else {
            self.row & 7
        };
        let row = if self.chactl & 4 != 0 { row ^ 7 } else { row };
        base + (u16::from(name) & name_mask) * 8 + u16::from(row)
    }

    pub(super) fn charset_geometry(&self, small: bool) -> (u16, u16) {
        let (mask, size) = if small { (0xfe, 0x200) } else { (0xfc, 0x400) };
        (u16::from(self.chbase & mask) << 8, size)
    }

    #[inline]
    pub(super) fn fetch_address(&self, plan: u8) -> u16 {
        // A bitmap or name-only transfer drives the scan counter directly.
        if plan & GLYPH == 0 {
            self.scan
        } else {
            self.playfield_mask(plan, self.cycle < 7)
        }
    }

    pub(super) fn playfield_mask(&self, plan: u8, early_read: bool) -> u16 {
        let mut address = u16::MAX;
        if plan & (NAME | BITMAP) != 0 {
            address &= self.scan;
        }
        if plan & GLYPH != 0 {
            let cursor = if early_read { 0 } else { self.glyph_cursor };
            address &= self.glyph_address(self.buffer_byte(cursor));
        }
        address
    }

    pub(super) fn consume_playfield(&mut self, plan: u8, next: u8, byte: u8) {
        let store = self.cycle == 0
            || self.cycle >= 7
            || (self.active.special == Special::None && !dma::is_real(plan));
        // A combined name/glyph transfer must sample the old buffered name.
        let name = if store && plan & GLYPH != 0 {
            self.buffer_byte(self.glyph_cursor)
        } else {
            0
        };
        if plan & (NAME | BITMAP) != 0 {
            self.scan = increment_low(self.scan, 0x0fff);
            if store {
                if let Some(entry) = self.buffer.get_mut(usize::from(self.write_cursor)) {
                    *entry = byte;
                }
            }
            advance_cursor(&mut self.write_cursor);
        }
        if plan & GLYPH != 0 {
            advance_cursor(&mut self.glyph_cursor);
            if store {
                self.queue_glyph(byte, name);
            }
        }
        if store && plan & (BITMAP | REPLAY) != 0 {
            let mut cursor = self.bitmap_cursor;
            if next & (BITMAP | REPLAY) != 0 {
                advance_cursor(&mut cursor);
            }
            self.pixels
                .queue_bitmap(self.cycle, cursor, plan & FAST_MODE8 != 0);
            advance_cursor(&mut self.bitmap_cursor);
        }
    }
}

const fn increment_low(value: u16, mask: u16) -> u16 {
    (value & !mask) | (value.wrapping_add(1) & mask)
}

fn advance_cursor(cursor: &mut u8) {
    *cursor = if *cursor == 62 { 0 } else { *cursor + 1 };
}

#[cfg(test)]
#[path = "sequencer_reference.rs"]
mod reference;
