// SPDX-License-Identifier: MPL-2.0
//! Indexed LC89515 / LC89513 endpoint (S-NGCD-CD §2).
use super::Board;
use crate::cdrom::{correct, edc};
use top_state::{MemBlock, pod_struct};

pub(super) const DECODER_LEN: usize = 0x1_0000;

#[derive(Clone, Copy)]
pub(super) struct DecoderTransfer {
    pub(super) dac: u16,
    pub(super) dbc: u16,
    pub(super) armed: bool,
    pub(super) end: bool,
}

pod_struct!(DecoderTransfer {
    1 => dac: u16, 2 => dbc: u16 => 0..0x1000, 3 => armed: bool, 4 => end: bool,
});

impl DecoderTransfer {
    pub(super) const fn new() -> Self {
        Self {
            dac: 0,
            dbc: 0,
            armed: false,
            end: false,
        }
    }

    pub(super) fn end(&mut self, mask: u16) {
        self.dac = self.dac.wrapping_add(self.dbc).wrapping_add(1) & mask;
        self.dbc = 0;
        self.armed = false;
        self.end = true;
    }
}

const LC89515_MASK: u16 = 0xffff;
const LC89513_MASK: u16 = 0xffff; // Provisional logical SRAM extent (U-0718).
const DECI: u8 = 0x20;
const DTEI: u8 = 0x40;
const DOUTEN: u8 = 0x02;
const DECEN: u8 = 0x80;
const ECOR: u8 = 0x20;
const WRRQ: u8 = 0x04;
const SYIEN: u8 = 0x80;
const DSCREN: u8 = 0x20;

#[derive(Clone, Copy)]
pub(super) struct Decoder {
    pub(super) transfer: DecoderTransfer,
    is_89513: bool,
    ar: u8,
    ifctrl: u8,
    ctrl0: u8,
    ctrl1: u8,
    deci: bool,
    head: [u8; 4],
    pt: u16,
    wa: u16,
    stat0: u8,
    stat2: u8,
    stat3: u8,
    pub(super) boot_overlay_consumed: bool,
}

pod_struct!(Decoder {
    1 => transfer: DecoderTransfer, 2 => is_89513: bool, 3 => ar: u8 => 0..16,
    4 => ifctrl: u8, 5 => ctrl0: u8, 6 => ctrl1: u8, 7 => deci: bool,
    8 => head: [u8; 4], 9 => pt: u16, 10 => wa: u16, 11 => stat0: u8,
    12 => stat2: u8, 13 => stat3: u8, 14 => boot_overlay_consumed: bool,
});

/// Previous (v2 File) Decoder layout without `boot_overlay_consumed`.
#[derive(Clone, Copy)]
pub(super) struct V2Decoder {
    transfer: DecoderTransfer,
    is_89513: bool,
    ar: u8,
    ifctrl: u8,
    ctrl0: u8,
    ctrl1: u8,
    deci: bool,
    head: [u8; 4],
    pt: u16,
    wa: u16,
    stat0: u8,
    stat2: u8,
    stat3: u8,
}

pod_struct!(V2Decoder {
    1 => transfer: DecoderTransfer, 2 => is_89513: bool, 3 => ar: u8 => 0..16,
    4 => ifctrl: u8, 5 => ctrl0: u8, 6 => ctrl1: u8, 7 => deci: bool,
    8 => head: [u8; 4], 9 => pt: u16, 10 => wa: u16, 11 => stat0: u8,
    12 => stat2: u8, 13 => stat3: u8,
});

impl V2Decoder {
    pub(super) const fn seed(current: &Decoder) -> Self {
        Self {
            transfer: current.transfer,
            is_89513: current.is_89513,
            ar: current.ar,
            ifctrl: current.ifctrl,
            ctrl0: current.ctrl0,
            ctrl1: current.ctrl1,
            deci: current.deci,
            head: current.head,
            pt: current.pt,
            wa: current.wa,
            stat0: current.stat0,
            stat2: current.stat2,
            stat3: current.stat3,
        }
    }

    pub(super) const fn upgrade(self) -> Decoder {
        Decoder {
            transfer: self.transfer,
            is_89513: self.is_89513,
            ar: self.ar,
            ifctrl: self.ifctrl,
            ctrl0: self.ctrl0,
            ctrl1: self.ctrl1,
            deci: self.deci,
            head: self.head,
            pt: self.pt,
            wa: self.wa,
            stat0: self.stat0,
            stat2: self.stat2,
            stat3: self.stat3,
            boot_overlay_consumed: false,
        }
    }
}

impl Decoder {
    pub(super) const fn new(board: Board) -> Self {
        Self::power_on(matches!(board, Board::Cdz))
    }

    const fn power_on(is_89513: bool) -> Self {
        Self {
            transfer: DecoderTransfer::new(),
            is_89513,
            ar: 0,
            ifctrl: 0,
            ctrl0: 0,
            ctrl1: 0,
            deci: false,
            head: [0; 4],
            pt: 0,
            wa: 0x0930,
            stat0: 0,
            stat2: 0,
            stat3: 0,
            boot_overlay_consumed: false,
        }
    }

    pub(super) fn restore_legacy(&mut self, transfer: DecoderTransfer, ar: u8) {
        *self = Self::power_on(self.is_89513);
        self.transfer = transfer;
        self.ar = ar;
        if transfer.armed {
            self.ifctrl = DOUTEN;
        }
    }

    pub(super) const fn matches(self, board: Board) -> bool {
        self.is_89513 == matches!(board, Board::Cdz)
    }

    const fn mask(self) -> u16 {
        if self.is_89513 {
            LC89513_MASK
        } else {
            LC89515_MASK
        }
    }

    pub(super) fn reset(&mut self, ram: &mut MemBlock) {
        *self = Self::power_on(self.is_89513);
        assert!(ram.fill(0, DECODER_LEN, 0));
    }

    pub(super) const fn enabled(&self) -> bool {
        self.ctrl0 & DECEN != 0
    }

    pub(super) const fn ready_for_sector(&self) -> bool {
        !self.deci && !self.transfer.armed
    }

    pub(super) const fn irq_enabled(&self) -> bool {
        self.ifctrl & DECI != 0
    }

    pub(super) const fn ctrl0(&self) -> u8 {
        self.ctrl0
    }

    pub(super) const fn writes_buffer(&self) -> bool {
        self.ctrl0 & WRRQ != 0
    }

    pub(super) const fn correction_bypassed(&self) -> bool {
        self.ctrl0 & ECOR == 0 || self.ctrl0.trailing_zeros() >= 2 || self.ctrl1 & 0x10 == 0
    }

    pub(super) fn select(&mut self, value: u8) {
        self.ar = value & 15;
    }

    fn advance(&mut self) -> u8 {
        let index = self.ar;
        if index != 0 {
            self.ar = index % 15 + 1;
        }
        index
    }

    pub(super) fn read(&mut self) -> u8 {
        match self.advance() {
            0 | 13 => 0, // No command FIFO or C2 erasure input.
            1 => self.ifstat(),
            2 => self.transfer.dbc.to_le_bytes()[0],
            3 => {
                let high = if !self.is_89513 && !self.transfer.end {
                    0xf0
                } else {
                    0
                };
                high | self.transfer.dbc.to_le_bytes()[1]
            }
            index @ 4..=7 => {
                if self.ctrl1 & 1 == 0 {
                    self.head[usize::from(index - 4)]
                } else {
                    0 // Mode 1 has no XA subheader.
                }
            }
            8 => self.pt.to_le_bytes()[0],
            9 => self.pt.to_le_bytes()[1],
            10 => self.wa.to_le_bytes()[0],
            11 => self.wa.to_le_bytes()[1],
            12 => self.stat0,
            14 => self.stat2,
            15 => {
                self.deci = false;
                self.stat3
            }
            _ => unreachable!("decoder selector is four bits"),
        }
    }

    fn ifstat(&self) -> u8 {
        let pending = (u8::from(self.deci) * DECI) | (u8::from(self.transfer.end) * DTEI);
        !(pending | (u8::from(self.transfer.armed) << 3) | (self.ifctrl & 3))
    }

    pub(super) fn write(&mut self, value: u8, ram: &mut MemBlock) {
        match self.advance() {
            0 | 14 => {}
            1 => {
                self.ifctrl = value;
                if value & DOUTEN == 0 {
                    self.transfer.armed = false;
                }
            }
            2 => set_byte(&mut self.transfer.dbc, 0, value),
            3 => set_byte(&mut self.transfer.dbc, 1, value & 15),
            4 => set_byte(&mut self.transfer.dac, 0, value),
            5 => set_byte(&mut self.transfer.dac, 1, value),
            6 => self.transfer.armed = self.ifctrl & DOUTEN != 0,
            7 => self.transfer.end = false,
            8 => set_byte(&mut self.wa, 0, value),
            9 => set_byte(&mut self.wa, 1, value),
            10 => self.ctrl0 = value,
            11 => self.ctrl1 = value,
            12 => set_byte(&mut self.pt, 0, value),
            13 => set_byte(&mut self.pt, 1, value),
            15 => self.reset(ram),
            _ => unreachable!("decoder selector is four bits"),
        }
    }

    pub(super) const fn inserts_sync_for_capture(&self) -> bool {
        self.enabled() && self.writes_buffer() && self.ctrl1 & SYIEN != 0
    }

    /// S-NGCD-CD §2.3. Insert a boundary, not a sync pattern. Unlike
    /// normalized Mode 1 input, PCM has not passed through a descrambler.
    pub(super) fn publish_audio(&mut self, pcm: &[u8; 2352], ram: &mut MemBlock) -> bool {
        let mut block = *pcm;
        if self.ctrl1 & DSCREN != 0 {
            // ECMA-130 Annex B, x^15 + x + 1, least significant bit first.
            let mut shift = 1u16;
            for byte in &mut block[12..] {
                *byte ^= shift.to_le_bytes()[0];
                for _ in 0..8 {
                    let feedback = (shift ^ (shift >> 1)) & 1;
                    shift = (shift >> 1) | (feedback << 14);
                }
            }
        }
        self.publish_with_overlay(&block, ram, None).0
    }

    /// Returns `(irq_requested, overlay_applied)`.
    pub(super) fn publish_with_overlay(
        &mut self,
        incoming: &[u8; 2352],
        ram: &mut MemBlock,
        overlay: Option<(u16, u8, u8)>,
    ) -> (bool, bool) {
        if !self.enabled() {
            return (false, false);
        }
        let mut delivered = *incoming;
        let mut passed = valid_edc(incoming);
        let mut corrected = false;
        let correction_requested = self.ctrl0 & 3 != 0;
        if !passed && self.ctrl0 & ECOR != 0 && correction_requested {
            corrected = correct(&mut delivered, self.ctrl0 & 1 != 0, self.ctrl0 & 2 != 0)
                && valid_edc(&delivered);
            if corrected {
                passed = true;
            }
        }
        let mut block = if corrected && self.ctrl1 & 0x10 != 0 {
            delivered
        } else {
            *incoming
        };
        let mut overlay_applied = false;
        if let Some((offset, expected, replacement)) = overlay
            && !self.boot_overlay_consumed
            && self.ctrl0 & WRRQ != 0
        {
            let pos = 16 + usize::from(offset);
            if pos < 2064 && block[pos] == expected {
                block[pos] = replacement;
                passed = true;
                self.boot_overlay_consumed = true;
                overlay_applied = true;
            }
        }
        let sync = block[..12]
            == [
                0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0,
            ];
        self.head.copy_from_slice(&block[12..16]);
        self.stat0 = if passed && sync {
            0x80
        } else {
            u8::from(!passed && correction_requested) | (u8::from(!sync) << 5)
        };
        self.stat2 =
            (self.head[3] << 4) | (self.ctrl1 & 8) | (u8::from(self.ctrl0 & ECOR == 0) << 2);
        // The validity latch persists until the next publication/reset.
        self.stat3 = u8::from(corrected) << 5;
        if self.ctrl0 & WRRQ != 0 {
            let at = usize::from(self.wa.wrapping_sub(12) & self.mask());
            let first = (usize::from(self.mask()) + 1 - at).min(block.len());
            assert!(ram.write(at, &block[..first]));
            assert!(ram.write(0, &block[first..]));
            self.pt = self.wa;
            self.wa = self.wa.wrapping_add(2352) & self.mask();
        }
        self.deci = true;
        (self.irq_enabled(), overlay_applied)
    }

    #[cfg(test)]
    pub(super) fn publish(&mut self, incoming: &[u8; 2352], ram: &mut MemBlock) -> bool {
        self.publish_with_overlay(incoming, ram, None).0
    }

    pub(super) fn diagnostic_error(&self) -> Option<bool> {
        (self.stat0 & 0x21 != 0).then_some(self.stat0 & 0x20 != 0)
    }

    pub(super) fn word(&self, ram: &MemBlock, address: u16) -> [u8; 2] {
        [address, address.wrapping_add(1)].map(|byte| ram.bytes()[usize::from(byte & self.mask())])
    }

    pub(super) fn end_transfer(&mut self) {
        self.transfer.end(self.mask());
    }
}

fn set_byte(word: &mut u16, i: usize, value: u8) {
    let mut bytes = word.to_le_bytes();
    bytes[i] = value;
    *word = u16::from_le_bytes(bytes);
}

fn valid_edc(block: &[u8; 2352]) -> bool {
    edc(&block[..2064]) == u32::from_le_bytes(block[2064..2068].try_into().unwrap())
}
