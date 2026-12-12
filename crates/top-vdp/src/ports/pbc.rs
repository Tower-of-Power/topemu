// SPDX-License-Identifier: MPL-2.0
//! Byte strobes on the MD VDP with /M3 asserted (ADR-0015).
use super::{DotSink, MemBlock, MemClass, MemId, Ports, RenderError, StateError, VideoHacks};
use crate::mode4::{self, Mode4Access, Mode4Run};
use crate::sms::render::{self, MdMode4Picture};
use crate::{Raster, Region};
use top_bus::{HackId, observe::PbcTransfer};
use top_state::{Pod, Put};

const STATE: MemId = MemId {
    path: *b"VDPB",
    key: 1,
};
const VERSION: u8 = 3;
const ADDRESS: usize = 1;
const CODE: usize = 3;
const PHASE: usize = 4;
const BUFFER: usize = 6;
const H_LATCH: usize = 7;
const QUEUE_HEAD: usize = 8;
const QUEUE_COUNT: usize = QUEUE_HEAD + 2;
const QUEUE: usize = QUEUE_COUNT + 2;
// The fastest consecutive guest port instructions take 11 T-states each.
// Even 193 restricted lines can build up fewer than 400 entries at 19
// services per line; the remaining lines drain faster than the guest issues.
const QUEUE_CAPACITY: usize = 512;
const FLAGS: usize = QUEUE + QUEUE_CAPACITY * 4;
const PICTURE: usize = FLAGS + 1;
const LEN: usize = PICTURE + MdMode4Picture::WIRE_LEN;
const READ: u8 = 1;
const VRAM: u8 = 2;
const CRAM: u8 = 3;
const LINE: u8 = 2;
const FRAME: u8 = 4;
const OVERFLOW: u8 = 0x40;
const COLLISION: u8 = 0x20;
pub(crate) const HEIGHT: u16 = 192;
pub(crate) const DOT_TICKS: u16 = 30;
pub(crate) const LINE_TICKS: u16 = 342 * DOT_TICKS;

// MD H32 field origin and V-counter step. The slot phase uses source X.
pub(crate) const LINE_ORIGIN: u16 = 0x1e9;
pub(crate) const V_STEP: u16 = 0x10a;

pub(crate) const fn next_h(h: u16) -> u16 {
    match h {
        0x127..=0x1d1 => 0x1d2,
        _ => (h + 1) & 511,
    }
}

pub(crate) const fn rows(region: Region) -> (u16, u16) {
    match region {
        Region::Ntsc => (0xda, 0x1d5),
        Region::Pal => (0xf2, 0x1ba),
    }
}

struct PictureWire<'a>(&'a mut [u8]);

impl Put for PictureWire<'_> {
    fn put(&mut self, bytes: &[u8]) {
        let (head, rest) = core::mem::take(&mut self.0).split_at_mut(bytes.len());
        head.copy_from_slice(bytes);
        self.0 = rest;
    }
}

pub(crate) const fn physical_row(region: Region, v: u16) -> u16 {
    let (last, first) = rows(region);
    if v >= first { last + 1 + v - first } else { v }
}

fn next_v(region: Region, v: u16) -> u16 {
    let (last, first) = rows(region);
    if v == last { first } else { (v + 1) & 511 }
}

fn previous_v(region: Region, v: u16) -> u16 {
    let (last, first) = rows(region);
    if v == first {
        last
    } else {
        v.wrapping_sub(1) & 511
    }
}

pub(crate) fn advance_beam(raster: &mut Raster) {
    let s = &mut raster.state;
    s.h = next_h(s.h);
    if s.h == V_STEP {
        s.v = next_v(raster.config.region, s.v);
        s.vblank = (HEIGHT..511).contains(&s.v);
    }
}

pub(super) struct BytePorts(MemBlock);

impl BytePorts {
    fn new() -> Self {
        let mut block = MemBlock::new(STATE, MemClass::Volatile, LEN);
        assert!(block.set(0, VERSION));
        Self(block)
    }

    fn set(&mut self, offset: usize, value: u8) {
        assert!(self.0.set(offset, value));
    }

    fn take_low(&mut self) -> Option<u8> {
        let phase = self.0.bytes()[PHASE];
        let low = self.0.bytes()[PHASE + 1];
        self.clear_phase();
        (phase != 0).then_some(low)
    }

    fn clear_phase(&mut self) {
        assert!(self.0.write(PHASE, &[0; 2]));
    }

    fn issue(&mut self, kind: u8, value: u8) -> Result<(), RenderError> {
        let bytes = self.0.bytes();
        let count = word(bytes, QUEUE_COUNT);
        if count == QUEUE_CAPACITY {
            return Err(RenderError::PbcTransferBusy);
        }
        let address = u16::from_le_bytes([bytes[ADDRESS], bytes[ADDRESS + 1]]);
        let [lo, hi] = address.to_le_bytes();
        let tail = queue_offset(word(bytes, QUEUE_HEAD) + count);
        self.write(tail, &[kind, lo, hi, value]);
        self.write_count(count + 1);
        self.write(ADDRESS, &((address + 1) & 0x3fff).to_le_bytes());
        Ok(())
    }

    fn dequeue(&mut self) -> Option<[u8; 4]> {
        let bytes = self.0.bytes();
        let count = word(bytes, QUEUE_COUNT);
        if count == 0 {
            return None;
        }
        let head = word(bytes, QUEUE_HEAD);
        let offset = queue_offset(head);
        let transfer = bytes[offset..offset + 4].try_into().unwrap();
        let next_head = if count == 1 {
            0
        } else {
            (head + 1) % QUEUE_CAPACITY
        };
        self.write(offset, &[0; 4]);
        self.write(QUEUE_HEAD, &u16::try_from(next_head).unwrap().to_le_bytes());
        self.write_count(count - 1);
        Some(transfer)
    }

    fn write_count(&mut self, count: usize) {
        self.write(QUEUE_COUNT, &u16::try_from(count).unwrap().to_le_bytes());
    }

    fn picture(&self) -> MdMode4Picture {
        picture(self.0.bytes()).expect("validated PBC picture")
    }

    fn write_picture(&mut self, picture: &MdMode4Picture) {
        let mut wire = [0; MdMode4Picture::WIRE_LEN];
        picture.put(&mut PictureWire(&mut wire));
        self.write(PICTURE, &wire);
    }

    fn write(&mut self, offset: usize, bytes: &[u8]) {
        assert!(self.0.write(offset, bytes));
    }

    pub(super) const fn block(&self) -> &MemBlock {
        &self.0
    }

    pub(super) const fn block_mut(&mut self) -> &mut MemBlock {
        &mut self.0
    }
}

impl Ports {
    /// Separately versioned byte-port, transfer and raster continuation block.
    pub const PBC_STATE: MemId = STATE;

    /// Enable the dedicated compatibility-byte interface at cold load.
    pub fn enable_pbc(&mut self) {
        self.pbc = Some(alloc::boxed::Box::new(BytePorts::new()));
    }

    pub(super) fn pbc(&self) -> &BytePorts {
        self.pbc.as_deref().expect("PBC VDP profile")
    }

    fn pbc_mut(&mut self) -> &mut BytePorts {
        self.pbc.as_deref_mut().expect("PBC VDP profile")
    }

    /// Append the PBC-only byte state to the composition description.
    pub fn describe_pbc(w: &mut impl Put) {
        w.put(&STATE.path);
        w.put(&[VERSION]);
        w.put(b"address:u14;code:u2;phase:option-byte;buffer:byte;h:byte;");
        w.put(
            b"transfer:head-u16,count-u16,512(kind-byte,address-u14,value-byte);sprite-flags:byte;",
        );
        MdMode4Picture::describe(w);
    }

    /// # Errors
    /// Rejects invalid PBC command, transfer queue or fetch state before apply.
    pub fn validate_pbc_block(id: MemId, wire: &[u8]) -> Result<(), StateError> {
        if id != STATE {
            return Ok(());
        }
        if wire.len() != LEN
            || wire[0] != VERSION
            || wire[ADDRESS + 1] > 0x3f
            || wire[CODE] > 3
            || wire[PHASE] > 1
            || (wire[PHASE] == 0 && wire[PHASE + 1] != 0)
            || wire[FLAGS] & !(OVERFLOW | COLLISION) != 0
            || !valid_queue(wire)
            || !picture(wire)?.valid()
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// The fixed H32/192-line PBC raster also clocks legacy black output.
    #[must_use]
    pub const fn pbc_fixed_raster(&self) -> bool {
        self.pbc.is_some() && self.raster.state.reg[1] & 4 == 0
    }

    /// Capture the current H byte after the dot at the pin strobe.
    pub fn pbc_latch_h(&mut self) {
        let h = (self.raster.state.h >> 1).to_le_bytes()[0];
        self.pbc_mut().set(H_LATCH, h);
    }

    #[must_use]
    pub fn pbc_h_counter(&self) -> u8 {
        self.pbc().0.bytes()[H_LATCH]
    }

    #[must_use]
    pub fn pbc_v_counter(&self) -> u8 {
        self.raster.state.v.to_le_bytes()[0]
    }

    #[must_use]
    pub fn pbc_peek_data(&self) -> u8 {
        self.pbc().0.bytes()[BUFFER]
    }

    #[must_use]
    pub fn pbc_peek_status(&self) -> u8 {
        let frame = u8::from(self.raster.state.pending & FRAME != 0) << 7;
        frame | self.pbc().0.bytes()[FLAGS]
    }

    #[must_use]
    pub fn pbc_irq(&self) -> bool {
        let s = &self.raster.state;
        (s.pending & FRAME != 0 && s.reg[1] & 0x20 != 0)
            || (s.pending & LINE != 0 && s.reg[0] & 0x10 != 0)
    }

    /// Commit the side effects after the sampled status byte is captured.
    pub fn pbc_acknowledge_status(&mut self) {
        self.raster.state.pending &= !(LINE | FRAME);
        let pbc = self.pbc_mut();
        pbc.clear_phase();
        pbc.set(FLAGS, 0);
    }

    /// Commit a buffered read after sampling the old value.
    ///
    /// # Errors
    /// The PBC transfer queue must have room.
    pub fn pbc_refill_data(&mut self) -> Result<(), RenderError> {
        let pbc = self.pbc_mut();
        pbc.issue(READ, 0)?;
        pbc.clear_phase();
        Ok(())
    }

    /// # Errors
    /// The PBC transfer queue must have room.
    pub fn pbc_write_data(&mut self, value: u8) -> Result<(), RenderError> {
        let pbc = self.pbc_mut();
        let kind = if pbc.0.bytes()[CODE] & 2 == 0 {
            VRAM
        } else {
            CRAM
        };
        pbc.issue(kind, value)?;
        pbc.clear_phase();
        Ok(())
    }

    /// Latch the next byte of a compatibility-port command.
    ///
    /// # Errors
    /// A read command requires room in the PBC transfer queue.
    pub fn pbc_write_control(&mut self, high: u8) -> Result<(), RenderError> {
        let pbc = self.pbc_mut();
        let code = high >> 6;
        if pbc.0.bytes()[PHASE] != 0
            && code == 0
            && word(pbc.0.bytes(), QUEUE_COUNT) == QUEUE_CAPACITY
        {
            return Err(RenderError::PbcTransferBusy);
        }
        let Some(low) = pbc.take_low() else {
            pbc.write(PHASE, &[1, high]);
            return Ok(());
        };
        pbc.write(ADDRESS, &[low, high & 0x3f, code]);
        match code {
            0 => pbc.issue(READ, 0)?,
            2 => {
                let index = usize::from(high & 0x0f);
                let was_mode4 = self.raster.mode4();
                if index <= 10 || self.raster.state.reg[1] & 4 != 0 {
                    self.raster.state.reg[index] = low;
                    if was_mode4 != self.raster.mode4() {
                        self.pbc_mut().write_picture(&MdMode4Picture::default());
                    }
                    if !self.pbc_fixed_raster() {
                        self.refresh_line();
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Clock the MD dot and service before a coincident CPU strobe. The slot
    /// sees only transfers queued before this dot.
    ///
    /// # Errors
    /// Stops before advancing a Mode 4 dot when its timing hypothesis is disabled.
    /// Propagates native renderer errors when the guest selects Mode 5.
    pub fn pbc_clock_dot(
        &mut self,
        at: u64,
        hacks: VideoHacks,
        sink: &mut impl DotSink,
    ) -> Result<(), RenderError> {
        if !self.pbc_fixed_raster() {
            if at != 0 {
                self.tick_pixel();
            }
            if self.raster.state.h & 1 == 0 {
                self.pbc_service_byte();
            }
            return self.pbc_render_mode5(at, hacks, sink);
        }
        let mode4 = self.raster.mode4();
        let required = VideoHacks::STRICT.with(HackId::PbcMode4SlotPhase, mode4);
        if mode4 && !hacks.used(HackId::PbcMode4SlotPhase) {
            return Err(RenderError::DisabledHacks(required));
        }
        if at != 0 {
            advance_beam(&mut self.raster);
        }
        let h = self.raster.state.h;
        if mode4 {
            self.pbc_mode4_slot(at, sink);
        } else if h & 1 == 0 {
            self.pbc_service_byte();
        }
        match h {
            0x1ec if self.raster.state.v == HEIGHT => self.raster.state.pending |= FRAME,
            0x1ed => {
                let s = &mut self.raster.state;
                if s.v > HEIGHT {
                    s.reload_counter = s.reg[10];
                } else if s.reload_counter == 0 {
                    s.pending |= LINE;
                    s.reload_counter = s.reg[10];
                } else {
                    s.reload_counter -= 1;
                }
                if mode4 {
                    self.mode4_latch_scroll();
                }
            }
            _ => {}
        }
        self.emit_mode4_dot(at, required, sink);
        Ok(())
    }

    pub(super) fn mode4_output_line(&self) -> u16 {
        let s = &self.raster.state;
        if (V_STEP..LINE_ORIGIN).contains(&s.h) {
            previous_v(self.raster.config.region, s.v)
        } else {
            s.v
        }
    }

    fn pbc_mode4_slot(&mut self, at: u64, sink: &mut impl DotSink) {
        if let Some((line, dot, slot, true)) = self.mode4_slot() {
            let transfer = self.pbc_service_byte();
            sink.pbc_slot(at, line, dot, slot, transfer);
        }
    }

    /// The two bus profiles share the fetches and differ at an external slot.
    fn mode4_slot(&mut self) -> Option<(u16, u16, u16, bool)> {
        let s = &self.raster.state;
        let dot = mode4::pbc_dot(s.h);
        let v = s.v;
        let display = s.reg[1] & 0x40 != 0;
        let region = self.raster.config.region;
        if dot == 0 {
            let mut picture = self.fetch_picture();
            picture.start_line();
            self.store_fetch_picture(&picture);
        }
        let slot = mode4::pbc_slot(dot)?;
        // V increments before the final visible pixels. The borrowed service
        // schedule wraps at d=0, so its tail still belongs to the previous row.
        let line = if dot >= mode4::pbc_dot(V_STEP) {
            previous_v(region, v)
        } else {
            v
        };
        let scheduled = (line < HEIGHT || line == 511) && display;
        self.mode4_fetch_slot(v, slot);
        Some((line, dot, slot, !scheduled || mode4::pbc_external(slot)))
    }

    pub(super) fn native_mode4_slot(&mut self, read: impl FnOnce(u32) -> Option<u16>) {
        if self.raster.state.h == 0x1ed {
            self.mode4_latch_scroll();
        }
        if let Some((_, _, _, external)) = self.mode4_slot() {
            if external {
                self.service_bus_slot(crate::Access::External, read);
            } else {
                // A fetch ages the FIFO, but cannot commit a native word.
                self.destination_slot(crate::Access::PatternA);
            }
        }
    }

    fn mode4_latch_scroll(&mut self) {
        let mut picture = self.fetch_picture();
        picture.latch_scroll(&self.mode4_registers(), self.raster.state.v);
        if self.raster.state.v < HEIGHT && picture.overflow() {
            self.mode4_flag(OVERFLOW);
        }
        self.store_fetch_picture(&picture);
    }

    fn fetch_picture(&self) -> MdMode4Picture {
        self.pbc
            .as_ref()
            .map_or_else(|| self.mode4_picture, |pbc| pbc.picture())
    }

    fn store_fetch_picture(&mut self, picture: &MdMode4Picture) {
        if let Some(pbc) = &mut self.pbc {
            pbc.write_picture(picture);
        } else {
            self.mode4_picture = *picture;
        }
    }

    fn mode4_fetch_slot(&mut self, v: u16, slot: u16) {
        let regs = self.mode4_registers();
        let mut picture;
        match slot {
            0..=11 | 17..=28 if v < HEIGHT => {
                let (run, offset) = if slot < 12 {
                    (Mode4Run::Sprites0To3, slot)
                } else {
                    (Mode4Run::Sprites4To7, slot - 17)
                };
                picture = self.fetch_picture();
                if slot == 0 {
                    picture.start_sprite_fetch();
                }
                let (index, phase) = match run.access(offset).unwrap() {
                    Mode4Access::SpriteAttributes(index) => (index, 0),
                    Mode4Access::SpritePattern(index) => (index, 1 + offset % 2),
                    _ => unreachable!("sprite slot"),
                };
                picture.sprite(self, &regs, usize::from(index), phase);
            }
            31..=166 => {
                let first_y = mode4::pbc_y_pair(slot);
                let background = v < HEIGHT && slot >= 39 && (slot - 39) % 4 != 1;
                if first_y.is_none() && !background {
                    return;
                }
                picture = self.fetch_picture();
                if slot == 31 {
                    let target = next_v(self.raster.config.region, v);
                    picture.start_scan((target < HEIGHT).then_some(target));
                }
                if let Some(first) = first_y {
                    picture.sprite_y(self, &regs, first);
                }
                if background {
                    picture.background(self, &regs, v, slot);
                }
            }
            _ => return,
        }
        self.store_fetch_picture(&picture);
    }

    /// Sample the winner at the output dot and latch collision at that edge.
    pub(super) fn mode4_pixel(&mut self, x: u16) -> u8 {
        let (pixel, collision) = self.fetch_picture().pixel(x);
        if collision {
            self.mode4_flag(COLLISION);
        }
        pixel
    }

    fn mode4_registers(&self) -> [u8; 11] {
        let mut registers: [u8; 11] = self.raster.state.reg[..11].try_into().unwrap();
        // PBC spec: R1.D0 leaves both sprite dimensions unchanged.
        registers[1] &= !1;
        registers
    }

    fn mode4_flag(&mut self, flag: u8) {
        if let Some(pbc) = &mut self.pbc {
            pbc.set(FLAGS, pbc.0.bytes()[FLAGS] | flag);
        } else {
            self.picture.flags |= flag;
        }
    }

    fn pbc_service_byte(&mut self) -> Option<PbcTransfer> {
        let [kind, lo, hi, value] = self.pbc_mut().dequeue()?;
        let address = u16::from_le_bytes([lo, hi]);
        Some(match kind {
            READ => {
                let value = self.vram.bytes()[usize::from(address ^ 1)];
                self.pbc_mut().set(BUFFER, value);
                PbcTransfer::Read { address, value }
            }
            VRAM => {
                self.store_byte(u32::from(address ^ 1), value);
                PbcTransfer::Vram { address, value }
            }
            CRAM => {
                let index = usize::from(address & 31);
                let colour = u16::from(value);
                let colour = (colour & 3) << 1 | (colour & 0x0c) << 3 | (colour & 0x30) << 5;
                assert!(self.cram.set16(index * 2, colour));
                self.palette[index] = colour;
                PbcTransfer::Cram { address, value }
            }
            _ => unreachable!("validated PBC transfer"),
        })
    }
}

fn word(wire: &[u8], offset: usize) -> usize {
    usize::from(u16::from_le_bytes([wire[offset], wire[offset + 1]]))
}

const fn queue_offset(index: usize) -> usize {
    QUEUE + index % QUEUE_CAPACITY * 4
}

fn valid_queue(wire: &[u8]) -> bool {
    let head = word(wire, QUEUE_HEAD);
    let count = word(wire, QUEUE_COUNT);
    if head >= QUEUE_CAPACITY || count > QUEUE_CAPACITY || (count == 0 && head != 0) {
        return false;
    }
    wire[QUEUE..FLAGS]
        .chunks_exact(4)
        .enumerate()
        .all(|(index, entry)| {
            let queued = (index + QUEUE_CAPACITY - head) % QUEUE_CAPACITY < count;
            if queued {
                (READ..=CRAM).contains(&entry[0])
                    && entry[2] <= 0x3f
                    && (entry[0] != READ || entry[3] == 0)
            } else {
                entry == [0; 4]
            }
        })
}

fn picture(wire: &[u8]) -> Result<MdMode4Picture, StateError> {
    let mut picture = MdMode4Picture::default();
    picture.get(&mut &wire[PICTURE..])?;
    Ok(picture)
}

impl render::Mode4Fetch for Ports {
    fn pair(&self, address: usize) -> [u8; 2] {
        let (word, _) = self.mode4_fetch(u16::try_from(address).expect("Mode 4 logical address"));
        word.to_be_bytes()
    }
}

#[cfg(test)]
mod tests;
