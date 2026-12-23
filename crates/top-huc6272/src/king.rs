// SPDX-License-Identifier: MPL-2.0
use top_state::{MemBlock, MemClass, StateError};

use crate::{
    DmaEffect, DmaEvent, DmaLane, KRAM_BANKS, KRAM_PAGES, KRAM_WORDS_PER_BANK_PAGE,
    bg::LayerView,
    state::{FIRST_LATCHED, KRAM_ID, KingState, Request},
};

/// Normal console V810 clock, also the unit of [`King::step`].
pub const CLOCK_HZ: u32 = 21_477_273;
pub const CLOCKS_PER_LINE: u16 = 1365;
pub const LINE_PIXELS: usize = 256;
pub const ACTIVE_START: u16 = 293;
pub const FIRST_ACTIVE_RASTER: u16 = 22;
pub const LAST_ACTIVE_RASTER: u16 = 261;

pub(crate) const CLOCKS_PER_DOT: u16 = 4;
const ACTIVE_END: u16 = ACTIVE_START + 1024;
const KRAM_BYTES: usize = KRAM_BANKS * KRAM_PAGES * KRAM_WORDS_PER_BANK_PAGE * 2;
const OFFSET_MASK: u32 = 0x1_ffff;
const CPU: usize = 3;

const SCSI_IRQ: u16 = 1 << 14;
const DMA_IRQ: u16 = 1 << 13;
const SUBCODE_IRQ: u16 = 1 << 12;
const RASTER_IRQ: u16 = 1 << 11;
const SOUND_IRQ: u16 = 1 << 10;
const BUSY: u16 = 1 << 9;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KramBank {
    A,
    B,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KramPage {
    Zero,
    One,
}

/// Word address with independent page, bank and 17-bit offset.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KramAddress(pub(crate) u32);

impl KramAddress {
    #[must_use]
    pub const fn new(page: KramPage, bank: KramBank, offset: u32) -> Self {
        Self((page as u32) << 18 | (bank as u32) << 17 | (offset & OFFSET_MASK))
    }

    /// Builds an address from a page and an 18-bit engine pointer (bank:offset).
    #[must_use]
    pub const fn from_pointer(page: KramPage, pointer: u32) -> Self {
        Self((page as u32) << 18 | (pointer & 0x3_ffff))
    }

    #[must_use]
    pub const fn offset(self) -> u32 {
        self.0 & OFFSET_MASK
    }

    #[must_use]
    pub const fn bank(self) -> KramBank {
        if self.0 & 0x2_0000 == 0 {
            KramBank::A
        } else {
            KramBank::B
        }
    }

    #[must_use]
    pub const fn page(self) -> KramPage {
        if self.0 & 0x4_0000 == 0 {
            KramPage::Zero
        } else {
            KramPage::One
        }
    }

    #[must_use]
    pub const fn advance(self, step: i32) -> Self {
        Self((self.0 & !OFFSET_MASK) | (self.0.wrapping_add_signed(step) & OFFSET_MASK))
    }

    pub(crate) const fn bank_bit(self) -> u8 {
        1 << self.bank() as u8
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KramClient {
    SoundBox,
    Rainbow,
    Scsi,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KramOperation {
    Read,
    Write(u16),
}

/// Side-effect-free snapshot of the beam, BG settings and KRAM backing.
pub struct KingDebugView<'a> {
    pub raster: u16,
    pub line_clock: u16,
    pub status: u16,
    pub program: &'a [u16; crate::BG_PROGRAM_SLOTS],
    pub layers: [LayerView<'a>; 4],
    /// Page-major, then bank-major, with big-endian bytes per word.
    pub kram: &'a [u8],
}

/// Chip-local host ports, KRAM and background sequencer.
pub struct King {
    pub(crate) state: KingState,
    kram: MemBlock,
}

impl King {
    #[must_use]
    pub fn power_on() -> Self {
        let mut king = Self {
            state: KingState::COLD,
            kram: MemBlock::new(KRAM_ID, MemClass::Volatile, KRAM_BYTES),
        };
        king.reset();
        king
    }

    /// Restores the deterministic power-on register and KRAM contents.
    pub fn reset(&mut self) {
        self.state = KingState::COLD;
        let _ = self.kram.fill(0, KRAM_BYTES, 0xff);
    }

    #[must_use]
    pub const fn state(&self) -> &KingState {
        &self.state
    }

    /// Restores the scalar chunk. The snapshot visitor restores the separate KRAM block.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if the continuation is out of range.
    pub fn load_state(&mut self, state: KingState) -> Result<(), StateError> {
        state.validate()?;
        self.state = state;
        Ok(())
    }

    #[must_use]
    pub const fn kram(&self) -> &MemBlock {
        &self.kram
    }

    /// Mutable KRAM block for the snapshot visitor. Its identity and size are fixed.
    pub const fn kram_mut(&mut self) -> &mut MemBlock {
        &mut self.kram
    }

    fn physical_address(&self, address: KramAddress) -> KramAddress {
        if self.state.regs[0x61] & 1 == 0 {
            KramAddress::new(KramPage::Zero, address.bank(), address.offset() & 0xffff)
        } else {
            address
        }
    }

    fn physical_word(&self, address: KramAddress) -> u16 {
        let byte = address.0 as usize * 2;
        let bytes = self.kram.bytes();
        u16::from_be_bytes([bytes[byte], bytes[byte + 1]])
    }

    /// Reads a logical KRAM word with the current DRAM geometry and no bus effects.
    #[must_use]
    pub fn peek_kram(&self, address: KramAddress) -> u16 {
        self.physical_word(self.physical_address(address))
    }

    /// Submits one engine request for a future KRAM slot. Retry after collecting
    /// its completion if the client already has a request or result.
    #[must_use]
    pub fn request_kram(
        &mut self,
        client: KramClient,
        address: KramAddress,
        operation: KramOperation,
    ) -> bool {
        let data = match operation {
            KramOperation::Read => None,
            KramOperation::Write(word) => Some(word),
        };
        self.request(client as usize, address, data)
    }

    /// Collects a completed read word or the value of a retired write.
    pub fn take_kram_result(&mut self, client: KramClient) -> Option<u16> {
        self.state.results[client as usize].take()
    }

    #[must_use]
    pub const fn kram_page(&self, client: KramClient) -> KramPage {
        self.page(match client {
            KramClient::SoundBox => 8,
            KramClient::Rainbow => 12,
            KramClient::Scsi => 0,
        })
    }

    pub(crate) const fn page(&self, bit: u8) -> KramPage {
        if self.state.regs[0x0f] & (1 << bit) == 0 {
            KramPage::Zero
        } else {
            KramPage::One
        }
    }

    fn request(&mut self, client: usize, address: KramAddress, data: Option<u16>) -> bool {
        if self.state.requests[client].is_some() || self.state.results[client].is_some() {
            return false;
        }
        self.state.requests[client] = Some(Request {
            word: self.physical_address(address).0,
            data,
        });
        true
    }

    pub(crate) fn cancel_kram(&mut self, client: KramClient) {
        self.state.requests[client as usize] = None;
        self.state.results[client as usize] = None;
    }

    fn grant(&mut self, mut occupied: u8, observe: &mut dyn FnMut(DmaEvent)) {
        for client in 0..=CPU {
            if client == KramClient::SoundBox as usize && self.active_display() {
                continue;
            }
            let Some(request) = self.state.requests[client] else {
                continue;
            };
            let address = KramAddress(request.word);
            if occupied & address.bank_bit() != 0 {
                continue;
            }
            occupied |= address.bank_bit();
            self.grant_client(client, request, observe);
        }
    }

    fn grant_client(
        &mut self,
        client: usize,
        request: Request,
        observe: &mut (impl FnMut(DmaEvent) + ?Sized),
    ) {
        let address = KramAddress(request.word);
        self.state.requests[client] = None;
        if let Some(word) = request.data {
            let _ = self.kram.set16w(address.0 as usize, word);
            if client != CPU {
                self.state.results[client] = Some(word);
            }
            if client == KramClient::Scsi as usize && self.state.dma.waiting() {
                observe(DmaEvent::scsi(
                    DmaLane::Word,
                    DmaEffect::KramWrite,
                    address,
                    word,
                ));
            }
        } else {
            self.state.results[client] = Some(self.physical_word(address));
        }
    }

    /// The console evaluates line readers before timed bus writers. Grant
    /// just the synchronous reader, leaving CPU and SCSI requests queued.
    pub(crate) fn grant_line_reader(&mut self, client: KramClient) {
        let index = client as usize;
        if let Some(request) = self.state.requests[index] {
            self.grant_client(index, request, &mut |_| {});
        }
    }

    /// Supplies the encoder raster edge, which precedes the line latch.
    pub fn board_raster(&mut self, raster: u16, long_field: bool) {
        self.state.raster = raster;
        self.state.long_field = long_field;
        self.compare_raster();
    }

    /// Latches and evaluates this line as a single console video stage.
    pub fn board_latch_line(&mut self) {
        self.board_latch_line_observed(None::<&mut fn(crate::BgFetch)>);
    }

    /// The line-latch batch can report its individual programmed fetches.
    pub fn board_latch_line_observed(
        &mut self,
        mut observe: Option<&mut impl FnMut(crate::BgFetch)>,
    ) {
        self.latch_line();
        self.fetch_line(&mut observe);
    }

    fn fetch_line(&mut self, observe: &mut Option<&mut impl FnMut(crate::BgFetch)>) {
        if !self.visible_raster() || self.state.regs[0x15] == 0 {
            return;
        }
        let layers = self.line_layers();
        for clock in
            (ACTIVE_START % CLOCKS_PER_DOT..CLOCKS_PER_LINE).step_by(usize::from(CLOCKS_PER_DOT))
        {
            self.fetch_dot(clock, &layers, observe);
        }
    }

    /// Services the console's queued CPU and SCSI KRAM ports on a dot edge.
    /// The board supplies its encoder position and calls this after timed
    /// target work and before the CPU effect.
    pub fn board_clock(&mut self, position: u16, observe: &mut impl FnMut(DmaEvent)) {
        self.state.clock = position;
        if position % CLOCKS_PER_DOT == 0 {
            self.grant(0, observe);
        }
    }

    #[must_use]
    pub const fn raster(&self) -> u16 {
        self.state.raster
    }

    /// V810 clocks since the most recent HSYNC.
    #[must_use]
    pub const fn line_clock(&self) -> u16 {
        self.state.clock
    }

    #[must_use]
    pub(crate) const fn visible_raster(&self) -> bool {
        self.state.raster >= FIRST_ACTIVE_RASTER && self.state.raster <= LAST_ACTIVE_RASTER
    }

    #[must_use]
    pub const fn active_display(&self) -> bool {
        self.visible_raster() && self.state.clock >= ACTIVE_START && self.state.clock < ACTIVE_END
    }

    /// Selects whether the current field includes raster 262.
    pub const fn set_long_field(&mut self, long: bool) {
        self.state.long_field = long;
    }

    /// Advances the normal-dot-clock console timing by V810 clocks.
    pub fn step(&mut self, clocks: u64) {
        self.step_with_dma(clocks, &mut |_, _| {});
    }

    /// Advances the chip as in [`King::step`], reporting any observed DMA
    /// write on the grant edge that makes it visible in KRAM. The callback
    /// receives the zero-based clock offset within this step.
    pub fn step_with_dma(&mut self, clocks: u64, observe: &mut dyn FnMut(u64, DmaEvent)) {
        for elapsed in 0..clocks {
            let clock = self.state.clock;
            // Phase the dot grid from active start. Its phase restarts at HSYNC.
            if clock % CLOCKS_PER_DOT == ACTIVE_START % CLOCKS_PER_DOT {
                let occupied = if (ACTIVE_END..ACTIVE_END + 5 * CLOCKS_PER_DOT).contains(&clock) {
                    0b11
                } else {
                    let layers = self.line_layers();
                    self.fetch_dot(clock, &layers, &mut None::<&mut fn(crate::BgFetch)>)
                };
                self.grant(occupied, &mut |event| observe(elapsed, event));
            }
            self.state.clock += 1;
            if self.state.clock == CLOCKS_PER_LINE {
                self.hsync();
            }
        }
    }

    fn hsync(&mut self) {
        self.state.clock = 0;
        let field_lines = 262 + u16::from(self.state.long_field);
        self.state.raster = if self.state.raster + 1 < field_lines {
            self.state.raster + 1
        } else {
            0
        };
        self.latch_line();
        self.compare_raster();
    }

    fn latch_line(&mut self) {
        self.state.priority = half(self.state.regs[0x12], false);
        for (index, latch) in self.state.latched.iter_mut().enumerate() {
            *latch = half(self.state.regs[FIRST_LATCHED + index], false);
        }
        self.clear_line();
    }

    fn compare_raster(&mut self) {
        if self.state.regs[0x40] & 2 != 0 && u32::from(self.state.raster) == self.state.regs[0x44] {
            self.state.pending |= RASTER_IRQ;
        }
    }

    #[must_use]
    pub const fn irq_level(&self) -> bool {
        self.state.irq_level()
    }

    /// Updates the external SCSI DB and R04 bus pins. RST holds the IRQ line.
    pub const fn set_scsi_bus(&mut self, data: u8, lines: u8) {
        self.state.scsi_data = data;
        self.state.scsi_lines = lines & 0xfe;
        if lines & 0x80 != 0 {
            self.state.pending |= SCSI_IRQ;
        }
    }

    /// Latches a SCSI block request, such as a phase mismatch.
    pub const fn signal_scsi_irq(&mut self) {
        self.state.pending |= SCSI_IRQ;
    }

    /// Latches DMA END and raises the DMA request if enabled in R0B.
    pub const fn complete_scsi_dma(&mut self) {
        self.state.regs[0x0b] &= !1;
        self.state.dma_end = true;
        if self.state.regs[0x0b] & 2 != 0 {
            self.state.pending |= DMA_IRQ;
        }
    }

    /// Accepts the next subcode sample from the drive when enabled by R08.
    pub const fn capture_subcode(&mut self, sample: u8) {
        if self.state.regs[8] & 1 != 0 {
            self.state.subcode = sample;
            if self.state.regs[8] & 2 != 0 {
                self.state.pending |= SUBCODE_IRQ;
            }
        }
    }

    /// Latches R53 half/end flags from the outbound SoundBox engine.
    pub const fn signal_sound(&mut self, flags: u8) {
        let enabled = ((self.state.regs[0x51] & 6) >> 1) | ((self.state.regs[0x52] & 6) << 1);
        self.state.sound_flags |= flags & 15;
        if flags as u32 & enabled != 0 {
            self.state.pending |= SOUND_IRQ;
        }
    }

    /// Raw programmed value, including write-only transfer and BG registers.
    #[must_use]
    pub fn register_latch(&self, index: u8) -> u32 {
        self.state
            .regs
            .get(usize::from(index & 0x7f))
            .copied()
            .unwrap_or(0)
    }

    fn status(&self) -> u16 {
        let mut pending = self.state.pending;
        if self.state.scsi_lines & 0x80 != 0 {
            pending |= SCSI_IRQ;
        }
        if pending & DMA_IRQ != 0 {
            pending &= !SCSI_IRQ;
        }
        pending
            | u16::from(self.state.index)
            | if self.state.requests[CPU].is_some() {
                BUSY
            } else {
                0
            }
    }

    /// Peeks a mirrored halfword port by its local byte offset, without requests or ACKs.
    #[must_use]
    pub fn peek_port(&self, offset: u32) -> u16 {
        let high = offset & 2 != 0;
        if offset & 4 == 0 {
            return if high {
                u16::from_be_bytes([self.state.subcode, self.state.scsi_lines])
            } else {
                self.status()
            };
        }
        match (self.state.index, high) {
            (0, false) => u16::from(self.state.scsi_data),
            (4, false) => u16::from(self.state.scsi_lines),
            (5, false) => self.scsi_status(),
            (5, true) | (6, false) => u16::from(self.state.pio.latch()),
            (7, false) => 0xff,
            (8, false) => u16::from(self.state.subcode),
            (0x0b, false) => u16::from(self.state.dma_end),
            (0x0e, _) => self.state.results[CPU]
                .unwrap_or_else(|| self.peek_kram(cpu_address(self.state.regs[0x0c]))),
            (0x10..=0x15, _) => half(self.state.regs[0x10], false),
            (0x53, false) => u16::from(self.state.sound_flags),
            (0x01..=0x03 | 0x09..=0x0a | 0x0c..=0x0d | 0x0f | 0x61, _) => {
                half(self.register_latch(self.state.index), high)
            }
            _ => 0,
        }
    }

    fn scsi_status(&self) -> u16 {
        let control = self.state.regs[1];
        let phase = (self.state.scsi_lines >> 2) & 7;
        let phase_match = u32::from(phase) == self.state.regs[3];
        let scsi_irq = (self.state.pending & SCSI_IRQ != 0 || self.state.scsi_lines & 0x80 != 0)
            && !self.state.dma_end;
        (u16::from(self.state.pio.drq()) << 6)
            | (u16::from(scsi_irq) << 4)
            | (u16::from(phase_match) << 3)
            | (half(control, false) & 2)
            | u16::from(self.scsi_ack())
    }

    /// Reads a mirrored halfword. For a stalled access, advance time and retry
    /// the same access until it returns a value.
    pub fn read_port(&mut self, offset: u32) -> Option<u16> {
        if offset & 4 != 0 {
            match self.state.index {
                0..=7 if self.state.dma.waiting() => return None,
                0x0d if self.state.requests[CPU].is_some_and(|request| request.data.is_some()) => {
                    return None;
                }
                0x0e => {
                    if let Some(word) = self.state.results[CPU].take() {
                        self.step_pointer(0x0c);
                        return Some(word);
                    }
                    let _ = self.request(CPU, cpu_address(self.state.regs[0x0c]), None);
                    return None;
                }
                _ => {}
            }
        }
        let value = self.peek_port(offset);
        match (offset & 6, self.state.index) {
            (0, _) => self.state.pending &= !(RASTER_IRQ | SUBCODE_IRQ),
            (6, 5) => self.read_scsi_pseudo(),
            (4, 7) if self.state.scsi_lines & 0x80 == 0 => self.state.pending &= !SCSI_IRQ,
            (4, 8) => self.state.subcode = 0,
            (4, 0x0b) => self.clear_dma_end(),
            (4, 0x53) => {
                self.state.sound_flags = 0;
                self.state.pending &= !SOUND_IRQ;
            }
            _ => {}
        }
        Some(value)
    }

    /// Writes a mirrored halfword. A false result means WAIT and the same
    /// access must be retried. A true KRAM write is posted until a grant.
    #[must_use]
    pub fn write_port(&mut self, offset: u32, value: u16) -> bool {
        match offset & 6 {
            0 => self.state.index = value.to_le_bytes()[0] & 0x7f,
            2 => {}
            _ if self.state.requests[CPU].is_some() || self.state.results[CPU].is_some() => {
                return false;
            }
            _ if self.state.index == 0x0e => {
                let _ = self.request(CPU, cpu_address(self.state.regs[0x0d]), Some(value));
                self.step_pointer(0x0d);
            }
            port => self.write_data(port == 6, value),
        }
        true
    }

    #[must_use]
    pub fn peek_port8(&self, offset: u32) -> u8 {
        self.peek_port(offset).to_le_bytes()[usize::from(offset & 1 != 0)]
    }

    pub fn read_port8(&mut self, offset: u32) -> Option<u8> {
        self.read_port(offset)
            .map(|word| word.to_le_bytes()[usize::from(offset & 1 != 0)])
    }

    #[must_use]
    pub fn write_port8(&mut self, offset: u32, value: u8) -> bool {
        self.write_port(offset, u16::from(value) << (8 * (offset & 1)))
    }

    fn write_data(&mut self, high: bool, value: u16) {
        let reg = usize::from(self.state.index);
        // Permit reset and DMA-mode changes so the host can abort.
        let dma_abort = !high && (reg == 2 || reg == 1 && value & 0x80 != 0);
        if self.scsi_dma_active() && reg <= 7 && !dma_abort {
            return;
        }
        match (reg, high) {
            (5, false) => self.arm_scsi_send(),
            (5, true) => self.write_scsi_pseudo(value.to_le_bytes()[0]),
            (7, false) => self.arm_scsi_receive(),
            _ => {}
        }
        let shift = if high { 16 } else { 0 };
        let mask = register_mask(reg) & (0xffff << shift);
        if mask == 0 {
            return;
        }
        let latched = &mut self.state.regs[reg];
        let old = *latched;
        *latched = (*latched & !mask) | ((u32::from(value) << shift) & mask);
        if high && reg != 0x0a {
            return;
        }
        match reg {
            1 => self.scsi_control_written(old),
            2 if value & 2 == 0 => {
                self.state.pending &= !SCSI_IRQ;
                if old & 2 != 0 {
                    self.scsi_mode_cleared();
                }
            }
            8 => self.state.pending &= !SUBCODE_IRQ,
            0x0a => *latched &= !1,
            0x0b => {
                self.clear_dma_end();
                self.disarm_scsi_dma();
            }
            0x14 => {
                if self.state.regs[0x15] == 0 {
                    let slot = self.state.regs[0x13] as usize;
                    self.state.program[slot] = value & 0x1ff;
                    self.state.regs[0x13] = (self.state.regs[0x13] + 1) & 15;
                }
            }
            0x40 => {
                self.state.pending &= !RASTER_IRQ;
                self.rainbow_control_written();
            }
            0x50 => self.sound_control_written(old),
            _ => {}
        }
    }

    const fn clear_dma_end(&mut self) {
        self.state.dma_end = false;
        self.state.pending &= !DMA_IRQ;
    }

    fn step_pointer(&mut self, index: usize) {
        let pointer = self.state.regs[index];
        // Move the step's sign bit (bit 27) to bit 31 before sign extension.
        let step = i32::from_ne_bytes((pointer << 4).to_ne_bytes()) >> 22;
        self.state.regs[index] =
            (pointer & !OFFSET_MASK) | cpu_address(pointer).advance(step).offset();
    }

    /// Re-evaluate the active picture with this cut's KRAM, program and line latches.
    /// Each row uses fresh fetch latches, leaving the live sequencer untouched.
    pub fn debug_layer_preview(&self, layer: usize, mut emit: impl FnMut(crate::BgPixel)) {
        if layer >= 4 {
            return;
        }
        let mut preview = Self::power_on();
        preview.state = self.state;
        let _ = preview.kram.write(0, self.kram.bytes());
        for raster in FIRST_ACTIVE_RASTER..=LAST_ACTIVE_RASTER {
            preview.state.raster = raster;
            preview.clear_line();
            preview.fetch_line(&mut None::<&mut fn(crate::BgFetch)>);
            let view = preview.layer(layer);
            for x in 0..LINE_PIXELS {
                emit(view.pixel(x));
            }
        }
    }

    #[must_use]
    pub fn debug_view(&self) -> KingDebugView<'_> {
        KingDebugView {
            raster: self.raster(),
            line_clock: self.line_clock(),
            status: self.status(),
            program: &self.state.program,
            layers: core::array::from_fn(|layer| self.layer(layer)),
            kram: self.kram.bytes(),
        }
    }
}

pub(crate) const fn half(value: u32, high: bool) -> u16 {
    let [a, b, c, d] = value.to_le_bytes();
    if high {
        u16::from_le_bytes([c, d])
    } else {
        u16::from_le_bytes([a, b])
    }
}

const fn cpu_address(pointer: u32) -> KramAddress {
    KramAddress::from_pointer(
        if pointer & (1 << 31) != 0 {
            KramPage::One
        } else {
            KramPage::Zero
        },
        pointer,
    )
}

pub(crate) const fn register_mask(index: usize) -> u32 {
    match index {
        0 | 0x20..=0x25 | 0x28..=0x2b | 0x2d..=0x2f => 0xff,
        0x0b => 0x83,
        1 => 0x97,
        2 | 8 | 0x40 => 3,
        3 | 0x51 | 0x52 => 7,
        9 | 0x41 | 0x59 | 0x5d => 0x3_ffff,
        0x0a => 0x3_fffe,
        0x0c | 0x0d => 0x8fff_ffff,
        0x0f => 0x1111,
        0x10 | 0x2c | 0x38..=0x3d => 0xffff,
        0x12 => 0x1fff,
        0x13 | 0x16 | 0x50 => 15,
        0x14 | 0x42 | 0x44 => 0x1ff,
        0x15 | 0x61 => 1,
        0x30 | 0x31 => 0x7ff,
        0x32..=0x37 | 0x58 | 0x5c => 0x3ff,
        0x43 => 31,
        0x5a | 0x5e => 0xfff,
        _ => 0,
    }
}
