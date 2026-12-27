// SPDX-License-Identifier: MPL-2.0
//! Host-side Butch registers and latches. The board supplies mechanism
//! replies and serial words in time order. See the crate header, notes 1–8.

use top_state::Pod;

const FIFO_LEN: u8 = 16;
const REPLY_LEN: u16 = 512;
const ENABLES: u32 = 0x7f;
const CONTROLS: u32 = 0x1e_0000;
const FRAME: u32 = 1 << 10;
const MATCH: u32 = 1 << 11;
const TX: u32 = 1 << 12;
const RX: u32 = 1 << 13;
const ERROR: u32 = 1 << 14;
const DSA_ENABLE: u32 = 1 << 16;
const ROM_SELECT: u32 = 1 << 18;
const SEEK_REPLY: u16 = 0xffff;
const LONG_TOC_END: u16 = 0xfffe;

/// Butch's guest-visible state and DSA/FIFO continuation.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Butch {
    #[id(1)]
    control: u32,
    #[id(2)]
    dsa: u32,
    #[id(3)]
    serial: u8,
    #[id(4)]
    sub_control: u32,
    #[id(5)]
    sub_time: u32,
    #[id(6)]
    sub_data: u16,
    #[id(7)]
    status: u32,
    #[id(8)]
    fifo: [u32; 16],
    #[id(9)]
    fifo_read: u8,
    #[id(10)]
    fifo_count: u8,
    #[id(11)]
    fifo_low: Option<u16>,
    #[id(12)]
    tx_word: u16,
    #[id(13)]
    tx_at: Option<u64>,
    #[id(14)]
    rx_word: u16,
    #[id(15)]
    rx_full: bool,
    #[id(16)]
    rx_at: Option<u64>,
    #[id(17)]
    replies: [u16; 512],
    #[id(18)]
    reply_read: u16,
    #[id(19)]
    reply_count: u16,
    #[id(20)]
    dsa_irq: u32,
    #[id(21)]
    irq: bool,
}

/// FIFO contents in consumption order. Peeking leaves the halfword latch intact.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FifoView {
    pub words: [u32; 16],
    pub len: u8,
    pub latched_low: Option<u16>,
    pub status: u32,
}

impl Default for Butch {
    fn default() -> Self {
        Self {
            control: ROM_SELECT,
            dsa: 0,
            serial: 0,
            sub_control: 0,
            sub_time: 0,
            sub_data: 0,
            status: 0,
            fifo: [0; 16],
            fifo_read: 0,
            fifo_count: 0,
            fifo_low: None,
            tx_word: 0,
            tx_at: None,
            rx_word: 0,
            rx_full: false,
            rx_at: None,
            replies: [0; 512],
            reply_read: 0,
            reply_count: 0,
            dsa_irq: 0,
            irq: false,
        }
    }
}

impl Butch {
    #[must_use]
    pub const fn rom_selected(&self) -> bool {
        self.control & ROM_SELECT != 0
    }

    #[must_use]
    pub const fn mechanism_reset(&self) -> bool {
        self.control & (1 << 17) != 0
    }

    #[must_use]
    pub const fn lid_reset(&self) -> bool {
        self.control & (1 << 19) != 0
    }

    #[must_use]
    pub const fn route_serial(&self) -> bool {
        self.serial & 3 == 3
    }

    /// Raw SBCNTRL and the low word of SUBDATA, without a bus access.
    #[must_use]
    pub const fn subcode_view(&self) -> (u32, u16) {
        (self.sub_control, self.sub_data)
    }

    #[must_use]
    pub fn deadline(&self) -> Option<u64> {
        self.tx_at.into_iter().chain(self.rx_at).min()
    }

    #[must_use]
    pub const fn reply_space(&self) -> u16 {
        REPLY_LEN - self.reply_count
    }

    fn dsa_active(&self) -> bool {
        self.dsa & DSA_ENABLE != 0 && !self.mechanism_reset()
    }

    fn live(&self) -> u32 {
        let half = u32::from(self.fifo_count >= FIFO_LEN / 2) << 9;
        let tx = u32::from(self.tx_at.is_none()) * TX;
        let rx = u32::from(self.rx_full) * RX;
        half | tx | rx | self.status
    }

    fn causes(&self) -> u32 {
        if self.control & 1 == 0 {
            return 0;
        }
        let status = self.live() & !(TX | RX) | self.dsa_irq;
        status & ((self.control & (ENABLES & !1)) << 8)
    }

    fn raise(&mut self, before: u32) {
        self.irq |= self.causes() & !before != 0;
    }

    /// An occurrence waiting for the board's effects phase.
    #[must_use]
    pub const fn irq_pending(&self) -> bool {
        self.irq
    }

    pub fn take_irq(&mut self) -> bool {
        core::mem::take(&mut self.irq)
    }

    /// Consume the transmitted word at the mechanism turnaround.
    pub fn take_command(&mut self, at: u64) -> Option<u16> {
        if self.tx_at != Some(at) {
            return None;
        }
        let before = self.causes();
        self.tx_at = None;
        self.dsa_irq |= TX;
        self.raise(before);
        Some(self.tx_word)
    }

    fn reply_slot(&self, index: u16) -> usize {
        usize::from((self.reply_read + index) % REPLY_LEN)
    }

    fn arm_receive(&mut self, at: u64, turn: u64) {
        if self.dsa_active()
            && !self.rx_full
            && self.rx_at.is_none()
            && self.reply_count != 0
            && self.replies[usize::from(self.reply_read)] != SEEK_REPLY
        {
            self.rx_at = Some(at.saturating_add(turn));
        }
    }

    pub fn queue_reply(&mut self, word: u16, at: u64, turn: u64) {
        if self.reply_space() != 0 {
            let slot = self.reply_slot(self.reply_count);
            self.replies[slot] = word;
            self.reply_count += 1;
            self.arm_receive(at, turn);
        }
    }

    pub fn queue_seek(&mut self, at: u64, turn: u64) {
        self.queue_reply(SEEK_REPLY, at, turn);
    }

    pub fn complete_seek(&mut self, word: u16, at: u64, turn: u64) {
        if let Some(slot) = (0..self.reply_count)
            .map(|index| self.reply_slot(index))
            .find(|&slot| self.replies[slot] == SEEK_REPLY)
        {
            self.replies[slot] = word;
            self.arm_receive(at, turn);
        }
    }

    pub fn end_long_toc(&mut self, at: u64, turn: u64) {
        self.queue_reply(LONG_TOC_END, at, turn);
    }

    /// Deliver a scheduled reply and return the word made visible to the guest.
    pub fn receive(&mut self, at: u64, turn: u64) -> Option<u16> {
        if self.rx_at != Some(at) {
            return None;
        }
        let before = self.causes();
        self.rx_at = None;
        let word = core::mem::take(&mut self.replies[usize::from(self.reply_read)]);
        self.reply_read = (self.reply_read + 1) % REPLY_LEN;
        self.reply_count -= 1;
        if word == LONG_TOC_END {
            self.rx_word = 0x0400;
            self.arm_receive(at, turn);
        } else {
            self.rx_word = word;
            self.rx_full = true;
            self.dsa_irq |= RX;
        }
        self.raise(before);
        Some(self.rx_word)
    }

    /// The current data FIFO, including a low word latched by a split read.
    #[must_use]
    pub fn fifo_view(&self) -> FifoView {
        let mut words = [0; 16];
        for (index, word) in words
            .iter_mut()
            .take(usize::from(self.fifo_count))
            .enumerate()
        {
            *word = self.fifo[(usize::from(self.fifo_read) + index) % self.fifo.len()];
        }
        FifoView {
            words,
            len: self.fifo_count,
            latched_low: self.fifo_low,
            status: self.live(),
        }
    }

    /// Fence off pending transactions and buffered data on a mechanism reset
    /// or media change, preserving board selection and register enables.
    pub fn clear_transport(&mut self) {
        self.status = 0;
        self.sub_data = 0;
        self.flush_fifo();
        self.tx_word = 0;
        self.tx_at = None;
        self.rx_word = 0;
        self.rx_full = false;
        self.rx_at = None;
        self.replies.fill(0);
        self.reply_read = 0;
        self.reply_count = 0;
        self.dsa_irq = 0;
        self.irq = false;
    }

    pub fn flush_fifo(&mut self) {
        self.fifo.fill(0);
        self.fifo_read = 0;
        self.fifo_count = 0;
        self.fifo_low = None;
    }

    pub fn publish_pair(&mut self, words: [u16; 2]) {
        if self.serial & 5 != 5 || self.fifo_count == FIFO_LEN {
            return;
        }
        let before = self.causes();
        let write = (self.fifo_read + self.fifo_count) % FIFO_LEN;
        self.fifo[usize::from(write)] = u32::from(words[0]) << 16 | u32::from(words[1]);
        self.fifo_count += 1;
        self.raise(before);
    }

    fn pop_fifo(&mut self) -> u32 {
        if self.fifo_count == 0 {
            return 0;
        }
        let word = core::mem::take(&mut self.fifo[usize::from(self.fifo_read)]);
        self.fifo_read = (self.fifo_read + 1) % FIFO_LEN;
        self.fifo_count -= 1;
        word
    }

    fn pop_serial_word(&mut self) -> u16 {
        if let Some(word) = self.fifo_low.take() {
            return word;
        }
        self.read_fifo_high()
    }

    fn read_fifo_high(&mut self) -> u16 {
        self.fifo_low = None;
        if self.fifo_count == 0 {
            return 0;
        }
        let [a, b, c, d] = self.pop_fifo().to_be_bytes();
        self.fifo_low = Some(u16::from_be_bytes([c, d]));
        u16::from_be_bytes([a, b])
    }

    fn read_fifo(&mut self, low: bool, long: bool) -> u32 {
        if self.serial & 8 != 0 {
            let word = u32::from(self.pop_serial_word());
            return if long {
                word << 16 | u32::from(self.pop_serial_word())
            } else {
                word
            };
        }
        if long {
            self.fifo_low = None;
            self.pop_fifo()
        } else if low {
            self.fifo_low
                .take()
                .map_or_else(|| self.pop_fifo() & 0xffff, u32::from)
        } else {
            u32::from(self.read_fifo_high())
        }
    }

    pub fn frame(&mut self, bcd_position: u32) {
        let before = self.causes();
        self.status |= FRAME;
        if self.sub_time & 0x1ff_ffff == ((1 << 24) | bcd_position) {
            self.status |= MATCH;
        }
        self.raise(before);
    }

    pub fn publish_q(&mut self, byte: u8, index: u8, valid: bool) {
        if self.sub_control & 0xff == 0xf2 {
            self.sub_data = u16::from_be_bytes([byte, (u8::from(valid) << 4) | index]);
        }
    }

    pub fn media_error(&mut self) {
        let before = self.causes();
        self.status |= ERROR;
        self.raise(before);
    }

    /// Read a longword-aligned register with the caller's active byte mask.
    pub fn read(&mut self, offset: u8, mask: u32, at: u64, turn: u64) -> Option<u32> {
        Some(match offset {
            0x00 => self.control | self.live(),
            0x04 => {
                self.dsa_irq = 0;
                self.dsa
            }
            0x08 => {
                if mask & 0xffff != 0 && self.rx_full {
                    self.rx_full = false;
                    self.dsa_irq &= !RX;
                    self.arm_receive(at, turn);
                }
                0xffff_0000 | u32::from(self.rx_word)
            }
            0x10 => {
                u32::from(self.serial)
                    | (u32::from(self.fifo_count != 0 || self.fifo_low.is_some()) << 4)
            }
            0x14 => self.sub_control,
            0x18 => u32::from(self.sub_data),
            0x1c => 0,
            0x20 => self.sub_time,
            0x24 | 0x28 => {
                if mask == u32::MAX {
                    self.read_fifo(false, true)
                } else if mask & 0xffff_0000 != 0 {
                    self.read_fifo(false, false) << 16
                } else {
                    self.read_fifo(true, false)
                }
            }
            _ => return None,
        })
    }

    /// Write active lanes. The board observes a new mechanism reset after
    /// this write before the next drive event.
    pub fn write(&mut self, offset: u8, value: u32, mask: u32, at: u64, turn: u64) {
        let before = self.causes();
        match offset {
            0x00 => {
                let lanes = mask & (ENABLES | CONTROLS);
                self.control = (self.control & !lanes) | (value & lanes);
                if mask & 0xffff != 0 {
                    self.dsa_irq = if self.dsa_active() {
                        self.live() & (TX | RX)
                    } else {
                        0
                    };
                    self.raise(0);
                }
            }
            0x04 => {
                let active = self.dsa_active();
                self.dsa = (self.dsa & !mask) | (value & mask);
                if self.dsa_active() {
                    if !active {
                        self.dsa_irq = self.live() & (TX | RX);
                    }
                    self.arm_receive(at, turn);
                } else {
                    self.tx_at = None;
                    self.rx_at = None;
                    self.dsa_irq = 0;
                }
            }
            0x08 if mask & 0xffff != 0 && self.dsa_active() && self.tx_at.is_none() => {
                let [_, _, m_hi, m_lo] = mask.to_be_bytes();
                let [_, _, v_hi, v_lo] = value.to_be_bytes();
                let lanes = u16::from_be_bytes([m_hi, m_lo]);
                self.tx_word = (self.tx_word & !lanes) | (u16::from_be_bytes([v_hi, v_lo]) & lanes);
                // The low byte strobes the complete command.
                if m_lo != 0 {
                    self.tx_at = Some(at.saturating_add(turn));
                    self.dsa_irq &= !TX;
                }
            }
            0x10 => {
                let lanes = mask.to_le_bytes()[0] & 15;
                self.serial = (self.serial & !lanes) | (value.to_le_bytes()[0] & lanes);
            }
            0x14 => {
                self.sub_control = (self.sub_control & !mask) | (value & mask);
                self.status &= !(FRAME | MATCH | ERROR);
            }
            0x20 => self.sub_time = (self.sub_time & !mask) | (value & mask),
            _ => {}
        }
        self.raise(before);
    }

    #[must_use]
    pub fn valid_at(&self, cut: u64, turn: u64, seek_pending: bool) -> bool {
        self.fifo_read < FIFO_LEN
            && self.fifo_count <= FIFO_LEN
            && self.reply_read < REPLY_LEN
            && self.reply_count <= REPLY_LEN
            && self.serial <= 15
            && self.control & !(ENABLES | CONTROLS) == 0
            && self.dsa_irq & !(TX | RX) == 0
            && self.dsa_irq & !self.live() == 0
            && self.status & !(FRAME | MATCH | ERROR) == 0
            && !self.irq
            && (self.dsa_active() || self.deadline().is_none())
            && self.rx_at.is_some()
                == (self.dsa_active()
                    && !self.rx_full
                    && self.reply_count != 0
                    && self.replies[usize::from(self.reply_read)] != SEEK_REPLY)
            && (0..self.reply_count)
                .filter(|&index| self.replies[self.reply_slot(index)] == SEEK_REPLY)
                .count()
                == usize::from(seek_pending)
            && self
                .tx_at
                .into_iter()
                .chain(self.rx_at)
                .all(|at| at >= cut && at - cut <= turn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // FIFO depth follows the single-source MiSTer baseline in Butch note 5.
    #[test]
    fn fifo_view_does_not_consume_words_or_the_split_read_latch() {
        let mut chip = Butch::default();
        chip.write(0x10, 5, u32::MAX, 0, 1);
        chip.publish_pair([0x1111, 0x2222]);
        chip.publish_pair([0x3333, 0x4444]);
        assert_eq!(chip.read(0x24, 0xffff_0000, 0, 1), Some(0x1111_0000));
        let before = chip;
        let view = chip.fifo_view();
        assert_eq!(view.latched_low, Some(0x2222));
        assert_eq!(&view.words[..usize::from(view.len)], &[0x3333_4444]);
        assert_eq!(chip, before);
        assert_eq!(chip.read(0x28, 0x0000_ffff, 0, 1), Some(0x2222));
    }

    #[test]
    fn fifo_alias_wrap_and_partial_access() {
        let mut chip = Butch::default();
        chip.write(0x10, 5, u32::MAX, 0, 1);
        for n in 0..=16 {
            chip.publish_pair([n, 0x1000 + n]);
        }
        assert_eq!(chip.read(0x24, 0xffff_0000, 0, 1), Some(0));
        assert_eq!(chip.read(0x28, 0x0000_ffff, 0, 1), Some(0x1000));
        chip.publish_pair([17, 0x1011]);
        for n in (1..16).chain(core::iter::once(17)) {
            assert_eq!(
                chip.read(0x28, u32::MAX, 0, 1),
                Some(n << 16 | (0x1000 + n))
            );
        }
        assert_eq!(chip.read(0x10, u32::MAX, 0, 1), Some(5));
        assert_eq!(chip.read(0x24, 0xffff_0000, 0, 1), Some(0));
        assert_eq!(chip.read(0x10, u32::MAX, 0, 1), Some(5));

        chip.write(0x10, 13, u32::MAX, 0, 1);
        chip.publish_pair([0x1111, 0x2222]);
        chip.publish_pair([0x3333, 0x4444]);
        assert_eq!(chip.read(0x28, 0x0000_ffff, 0, 1), Some(0x1111));
        assert_eq!(chip.read(0x24, u32::MAX, 0, 1), Some(0x2222_3333));
        assert_eq!(chip.read(0x28, 0xffff_0000, 0, 1), Some(0x4444_0000));
    }
}
