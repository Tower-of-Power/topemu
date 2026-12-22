// SPDX-License-Identifier: MPL-2.0
//! Board-facing slots for independently owned PC-FX devices (ADR-0037 §§4, 12).

use top_v810::Width;

pub(super) trait Device {
    fn peek(&self, _port: u32, _width: Width, _at: u64) -> Option<u16> {
        None
    }

    fn read(&mut self, port: u32, width: Width, at: u64) -> Option<u16> {
        self.peek(port, width, at)
    }

    fn write(&mut self, _port: u32, _width: Width, _data: u16, _at: u64) {}

    fn next_edge(&self) -> u64 {
        u64::MAX
    }

    fn reset(&mut self, _at: u64) {}
}
