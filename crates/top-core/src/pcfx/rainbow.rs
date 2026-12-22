// SPDX-License-Identifier: MPL-2.0
//! `HuC6271` at write-only ports 200–2FF, with no board IRQ.
//! KING provides one raster step and any requested KRAM bytes at line latch.

use top_bus::Size;
use top_huc6272::RainbowPort;
use top_v810::Width;

use super::devices::Device;

#[derive(Default)]
pub(super) struct Rainbow(pub top_huc6271::Rainbow);

impl Device for Rainbow {
    fn peek(&self, port: u32, _: Width, _: u64) -> Option<u16> {
        Some(self.0.peek_port(port))
    }

    fn read(&mut self, port: u32, _: Width, _: u64) -> Option<u16> {
        Some(self.0.read_port(port))
    }

    fn write(&mut self, port: u32, width: Width, data: u16, _: u64) {
        let size = if width == Width::Byte {
            Size::Byte
        } else {
            Size::Word
        };
        self.0.write_port(port, u32::from(data), size);
    }

    fn reset(&mut self, _: u64) {
        self.0.reset();
    }
}

impl RainbowPort for Rainbow {
    fn advance_raster(&mut self) {
        self.0.advance_raster();
    }

    fn begin_transfer(&mut self) -> bool {
        self.0.begin_transfer()
    }

    fn begin_strip(&mut self) -> bool {
        self.0.begin_strip()
    }

    fn wants_byte(&self) -> bool {
        self.0.wants_byte()
    }

    fn push_byte(&mut self, byte: u8) -> bool {
        self.0.push_byte(byte)
    }
}
