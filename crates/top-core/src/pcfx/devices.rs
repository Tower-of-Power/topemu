// SPDX-License-Identifier: MPL-2.0
//! Board-facing slots for independently owned PC-FX devices (ADR-0037 §§4, 12).

use top_v810::{Space, Width, WordBus};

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

    fn service(&mut self, _at: u64) {}

    fn reset(&mut self, _at: u64) {}

    /// Optional per-pixel lower-plane palette indices for the encoder.
    fn lower_vdc_dot(&self, _at: u64) -> Option<super::huc6261::VdcPixel> {
        None
    }

    fn irq(&self) -> bool {
        false
    }
}

/// An expansion board can claim memory (including inside the BIOS mirror)
/// or I/O before the console decoder. A native word reaches it intact.
pub(super) trait BoardPart {
    fn claim(&self, _space: Space, _address: u32, _write: bool) -> Option<WordBus> {
        None
    }

    fn wait(&self, _space: Space, _address: u32, _width: Width, _write: bool) -> u8 {
        0
    }

    fn peek_access(&self, _space: Space, _address: u32, _width: Width) -> u32 {
        0
    }

    fn read_access(&mut self, space: Space, address: u32, width: Width, _at: u64) -> u32 {
        self.peek_access(space, address, width)
    }

    fn write_access(&mut self, _space: Space, _address: u32, _width: Width, _data: u32, _at: u64) {}
}

pub(super) struct ConsolePart;
impl Device for ConsolePart {}
impl BoardPart for ConsolePart {}
