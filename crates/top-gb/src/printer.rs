// SPDX-License-Identifier: MPL-2.0
//! Game Boy Printer packet receiver and print image pipeline.
//!
//! The packet/status map, protocol timing and open hardware questions are
//! documented in the R-LINK specification in `top-core::gb::pair` (§§9–10,
//! U-2068–U-2070).

use alloc::{vec, vec::Vec};
use top_state::{MemBlock, Pod};
use top_time::Time;

use crate::link::GbSeat;

const PANEL_WIDTH: usize = 160;
pub const PRINTER_RAM: usize = 8192;
const PRINTER_IMAGE: usize = 8000;
const PRINTER_BAND: usize = 640;

/// Core print payload emitted at the last trailing byte, with a seat-scoped source.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PrintedPage {
    pub at: Time,
    pub seat: GbSeat,
    pub height: u16,
    pub pixels: Vec<u8>,
    pub sheets: u8,
    pub margins: u8,
    pub palette: u8,
    pub exposure: u8,
}

#[derive(Clone, Copy, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum Packet {
    Magic = 0,
    Sync = 1,
    Command = 2,
    Compression = 3,
    LengthLow = 4,
    LengthHigh = 5,
    Payload = 6,
    CheckLow = 7,
    CheckHigh = 8,
    Ack = 9,
    Status = 10,
}

#[derive(Clone, Copy, Pod)]
pub struct Printer {
    #[id(1)]
    pub packet: Packet,
    #[id(2)]
    command: u8,
    #[id(3)]
    compression: u8,
    #[id(4)]
    left: u16,
    #[id(5)]
    sum: u16,
    #[id(6)]
    expected: u16,
    #[id(7)]
    status: u8,
    #[id(8)]
    rx: u8,
    #[id(9)]
    bits: u8,
    #[id(10)]
    band: [u8; PRINTER_BAND],
    #[id(11)]
    decoded: u16,
    #[id(12)]
    saved: u16,
    #[id(13)]
    run: u8,
    #[id(14)]
    repeat: bool,
    #[id(15)]
    printing_until: Option<u64>,
    #[id(16)]
    idle_until: Option<u64>,
    #[id(17)]
    tx: u8,
}

impl Printer {
    #[must_use]
    pub fn deadline(&self) -> u64 {
        self.idle_until
            .unwrap_or(u64::MAX)
            .min(self.printing_until.unwrap_or(u64::MAX))
    }

    pub fn advance(&mut self, at: u64) {
        if self.printing_until == Some(at) {
            self.printing_until = None;
            self.status &= !2;
        }
        if self.idle_until == Some(at) {
            self.idle_until = None;
            self.packet = Packet::Magic;
            self.bits = 0;
            self.rx = 0;
        }
    }

    const fn reply_byte(&self) -> u8 {
        match self.packet {
            Packet::Ack => 0x81,
            Packet::Status => self.status,
            _ => 0,
        }
    }

    #[must_use]
    pub fn reply(&self) -> bool {
        let byte = if self.bits == 0 {
            self.reply_byte()
        } else {
            self.tx
        };
        byte & (0x80 >> self.bits) != 0
    }

    pub fn shift(
        &mut self,
        bit: bool,
        at: u64,
        seat: GbSeat,
        image: &mut MemBlock,
    ) -> Option<PrintedPage> {
        self.idle_until = Some(at.saturating_add(1 << 32));
        if self.bits == 0 {
            self.tx = self.reply_byte();
        }
        self.rx = (self.rx << 1) | u8::from(bit);
        self.bits += 1;
        if self.bits < 8 {
            return None;
        }
        self.bits = 0;
        let byte = core::mem::take(&mut self.rx);
        self.packet = match self.packet {
            Packet::Magic | Packet::Sync if byte == 0x88 => {
                // Clear checksum and packet errors on resync so a malformed packet cannot suppress later PRINTs.
                self.status &= !0x11;
                Packet::Sync
            }
            Packet::Sync if byte == 0x33 => Packet::Command,
            Packet::Magic | Packet::Sync => Packet::Magic,
            Packet::Command => {
                self.command = byte;
                self.sum = u16::from(byte);
                self.decoded = 0;
                self.run = 0;
                self.repeat = false;
                Packet::Compression
            }
            Packet::Compression => {
                self.compression = byte;
                self.add(byte);
                Packet::LengthLow
            }
            Packet::LengthLow => {
                self.left = u16::from(byte);
                self.add(byte);
                Packet::LengthHigh
            }
            Packet::LengthHigh => {
                self.left |= u16::from(byte) << 8;
                self.add(byte);
                if self.left == 0 {
                    Packet::CheckLow
                } else {
                    Packet::Payload
                }
            }
            Packet::Payload => {
                self.add(byte);
                self.decode(byte);
                self.left -= 1;
                if self.left == 0 {
                    Packet::CheckLow
                } else {
                    Packet::Payload
                }
            }
            Packet::CheckLow => {
                self.expected = u16::from(byte);
                Packet::CheckHigh
            }
            Packet::CheckHigh => {
                self.expected |= u16::from(byte) << 8;
                self.accept(image);
                Packet::Ack
            }
            Packet::Ack => Packet::Status,
            Packet::Status => {
                self.packet = Packet::Magic;
                if self.command == 2 && self.status & 0x11 == 0 {
                    return Some(self.print(at, seat, image.bytes()));
                }
                return None;
            }
        };
        None
    }

    fn add(&mut self, byte: u8) {
        self.sum = self.sum.wrapping_add(u16::from(byte));
    }

    fn decode(&mut self, byte: u8) {
        if self.compression & 1 == 0 {
            self.append(byte, 1);
        } else if self.run == 0 {
            self.repeat = byte & 0x80 != 0;
            self.run = (byte & 0x7f) + if self.repeat { 2 } else { 1 };
        } else if self.repeat {
            self.append(byte, self.run);
            self.run = 0;
        } else {
            self.append(byte, 1);
            self.run -= 1;
        }
    }

    fn append(&mut self, byte: u8, count: u8) {
        let start = usize::from(self.decoded);
        let end = (start + usize::from(count)).min(PRINTER_BAND);
        self.band[start..end].fill(byte);
        self.decoded = u16::try_from(end).unwrap_or_default();
    }

    fn accept(&mut self, image: &mut MemBlock) {
        if self.sum != self.expected {
            self.status |= 1;
            return;
        }
        if self.run != 0 {
            self.status |= 0x10;
            return;
        }
        match (self.command, self.decoded) {
            (1, 0) => {
                self.saved = 0;
                self.status = 0;
                self.printing_until = None;
            }
            (2, 4) | (4 | 15, 0) => {}
            (4, len) => {
                let start = usize::from(self.saved);
                let count = usize::from(len).min(PRINTER_IMAGE - start);
                let written = image.write(start, &self.band[..count]);
                debug_assert!(written);
                self.saved += u16::try_from(count).unwrap_or_default();
                if self.saved != 0 {
                    self.status |= 8;
                }
            }
            _ => self.status |= 0x10,
        }
    }

    fn print(&mut self, at: u64, seat: GbSeat, image: &[u8]) -> PrintedPage {
        let sheets = self.band[0];
        let height = if sheets == 0 { 0 } else { self.saved / 320 * 8 };
        let palette = self.band[2];
        let mut pixels = vec![0; PANEL_WIDTH * usize::from(height)];
        for (y, row) in pixels.chunks_exact_mut(PANEL_WIDTH).enumerate() {
            for (x, pixel) in row.iter_mut().enumerate() {
                let index = (y / 8 * 20 + x / 8) * 16 + (y % 8) * 2;
                let shift = 7 - x % 8;
                let colour = (image[index] >> shift & 1) | ((image[index + 1] >> shift & 1) << 1);
                *pixel = palette >> (colour * 2) & 3;
            }
        }
        self.saved = 0;
        self.status = 6;
        self.printing_until = Some(at.saturating_add((u64::from(height) * 2_097_152).max(1024)));
        PrintedPage {
            at: Time::gb(at),
            seat,
            height,
            pixels,
            sheets,
            margins: self.band[1],
            palette,
            exposure: self.band[3] & 0x7f,
        }
    }

    #[must_use]
    pub fn valid(&self, at: u64) -> bool {
        self.bits < 8
            && self.status & !0x1f == 0
            && (self.status & 2 != 0) == self.printing_until.is_some()
            && usize::from(self.decoded) <= PRINTER_BAND
            && usize::from(self.saved) <= PRINTER_IMAGE
            && self.run <= 129
            && (self.packet != Packet::Payload || self.left != 0)
            && self
                .printing_until
                .is_none_or(|t| t >= at && t - at <= 419_430_400)
            && self.idle_until.is_none_or(|t| t >= at && t - at <= 1 << 32)
    }
}

impl Printer {
    pub const COLD: Self = Self {
        packet: Packet::Magic,
        command: 0,
        compression: 0,
        left: 0,
        sum: 0,
        expected: 0,
        status: 0,
        rx: 0,
        bits: 0,
        band: [0; PRINTER_BAND],
        decoded: 0,
        saved: 0,
        run: 0,
        repeat: false,
        printing_until: None,
        idle_until: None,
        tx: 0,
    };
}

#[cfg(test)]
mod tests {
    use top_state::{MemClass, MemId};

    use super::*;

    fn exchange(
        printer: &mut Printer,
        image: &mut MemBlock,
        at: &mut u64,
        byte: u8,
    ) -> (u8, Option<PrintedPage>) {
        let mut reply = 0;
        let mut page = None;
        for shift in (0..8).rev() {
            reply = (reply << 1) | u8::from(printer.reply());
            *at += 2048;
            let finished = printer.shift(byte >> shift & 1 != 0, *at, GbSeat::A, image);
            page = page.or(finished);
        }
        (reply, page)
    }

    fn packet(
        printer: &mut Printer,
        image: &mut MemBlock,
        at: &mut u64,
        payload: &[u8],
        corrupt: bool,
    ) -> (u8, Option<PrintedPage>) {
        for byte in [0x88, 0x88, 0x33] {
            assert_eq!(exchange(printer, image, at, byte).0, 0);
        }
        let sum = payload.iter().map(|&b| u16::from(b)).sum::<u16>() ^ u16::from(corrupt);
        for &byte in payload.iter().chain(&sum.to_le_bytes()) {
            assert_eq!(exchange(printer, image, at, byte).0, 0);
        }
        assert_eq!(exchange(printer, image, at, 0).0, 0x81);
        exchange(printer, image, at, 0)
    }

    #[test]
    fn printer_rejects_bad_checksum_and_maps_rle_tiles_at_the_status_byte() {
        let mut printer = Printer::COLD;
        let mut image = MemBlock::new(
            MemId {
                path: *b"PT\0\0",
                key: 1,
            },
            MemClass::Volatile,
            PRINTER_RAM,
        );
        let mut at = 0;
        let data = [4, 1, 6, 0, 0xff, 0xff, 0xff, 0xff, 0xbc, 0xff];
        assert_eq!(
            packet(&mut printer, &mut image, &mut at, &data, true),
            (1, None)
        );
        assert_eq!(printer.saved, 0);
        assert_eq!(
            packet(&mut printer, &mut image, &mut at, &data, false),
            (8, None)
        );
        let print = [2, 0, 4, 0, 1, 0x12, 0xe4, 0x40];
        let (reply, page) = packet(&mut printer, &mut image, &mut at, &print, false);
        assert_eq!(reply, 8);
        let page = page.unwrap();
        assert_eq!(
            (page.at, page.height, page.margins),
            (Time::gb(at), 8, 0x12)
        );
        assert_eq!(page.pixels, vec![3; 160 * 8]);
        assert_eq!(printer.status, 6);
        printer.advance(at + 16_777_216);
        assert_eq!(printer.status, 4);
    }
}
