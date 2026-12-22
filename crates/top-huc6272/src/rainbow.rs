// SPDX-License-Identifier: MPL-2.0
//! KING R40–R43 KRAM transport to Rainbow (KING note 6).
//! A run latches origin, page and block count. Strip windows complete in
//! 16 ordinary rasters. The reference sends bytes on demand, so the stream's
//! guard words remain available to the decoder's next header search
//! (prefetch depth and mid-run writes are U-1731).

use top_state::pod_struct;

use crate::{King, KramAddress, KramClient, KramOperation};

pub(crate) const WINDOW: u8 = 16;

/// Decoder interface for a raster and byte stream. Returns true on acceptance.
pub trait RainbowPort {
    fn advance_raster(&mut self);
    fn begin_transfer(&mut self) -> bool;
    fn begin_strip(&mut self) -> bool;
    fn wants_byte(&self) -> bool;
    fn push_byte(&mut self, byte: u8) -> bool;
}

#[derive(Clone, Copy)]
pub(crate) struct Rainbow {
    address: u32,
    start_pending: bool,
    remaining: u8,
    window: u8,
    requested: bool,
    word: Option<u16>,
    high: bool,
}

impl Rainbow {
    pub(crate) const IDLE: Self = Self {
        address: 0,
        start_pending: false,
        remaining: 0,
        window: 0,
        requested: false,
        word: None,
        high: false,
    };

    pub(crate) const fn requested(self) -> bool {
        self.requested
    }

    pub(crate) const fn valid(self) -> bool {
        (!self.high || self.word.is_some()) && !(self.requested && self.word.is_some())
    }
}

pod_struct!(Rainbow {
    1 => address: u32 => 0..0x8_0000,
    2 => start_pending: bool,
    3 => remaining: u8 => 0..32,
    4 => window: u8 => 0..17,
    5 => requested: bool,
    6 => word: Option<u16>,
    7 => high: bool,
});

impl King {
    /// Applies line-start raster timing before the board takes a decoder line.
    /// Call once per raster, including raster 262 of a long field.
    pub fn rainbow_raster(&mut self, raster: u16, port: &mut impl RainbowPort) {
        if self.state.regs[0x40] & 1 != 0 && u32::from(raster) == self.state.regs[0x42] {
            self.state.rainbow.start_pending = true;
        }
        if raster == 262 {
            return;
        }

        port.advance_raster();
        self.state.rainbow.window = self.state.rainbow.window.saturating_sub(1);
        let start = core::mem::take(&mut self.state.rainbow.start_pending);
        if self.state.rainbow.window != 0 {
            return;
        }
        if self.state.rainbow.remaining == 0 {
            self.clear_rainbow_word();
        }
        if self.state.rainbow.remaining == 0 && start {
            let count = self.state.regs[0x43].to_le_bytes()[0];
            if count != 0 && port.begin_transfer() {
                self.state.rainbow.address = KramAddress::from_pointer(
                    self.kram_page(KramClient::Rainbow),
                    self.state.regs[0x41],
                )
                .0;
                self.state.rainbow.remaining = count;
            }
        }
        if self.state.rainbow.remaining != 0 && port.begin_strip() {
            self.state.rainbow.remaining -= 1;
            self.state.rainbow.window = WINDOW;
            self.service_rainbow(port);
        }
    }

    /// Runs a console raster and the on-demand block fetch at line latch.
    pub fn board_rainbow(&mut self, raster: u16, port: &mut impl RainbowPort) {
        self.rainbow_raster(raster, port);
        while self.state.rainbow.requested {
            self.grant_line_reader(KramClient::Rainbow);
            self.service_rainbow(port);
        }
    }

    /// Consumes a granted word as low then high bytes and submits the next
    /// read when the decoder requests it. Call after due KRAM grants.
    pub fn service_rainbow(&mut self, port: &mut impl RainbowPort) {
        if self.state.rainbow.window == 0 {
            return;
        }
        if self.state.rainbow.requested {
            let Some(word) = self.take_kram_result(KramClient::Rainbow) else {
                return;
            };
            self.state.rainbow.word = Some(word);
            self.state.rainbow.requested = false;
        }

        let rainbow = &mut self.state.rainbow;
        if let Some(word) = rainbow.word {
            let [low, high] = word.to_le_bytes();
            if !rainbow.high && port.wants_byte() && port.push_byte(low) {
                rainbow.high = true;
            }
            if rainbow.high && port.wants_byte() && port.push_byte(high) {
                rainbow.word = None;
                rainbow.high = false;
                rainbow.address = KramAddress(rainbow.address).advance(1).0;
            }
        }
        if self.state.rainbow.word.is_none() && port.wants_byte() {
            let address = KramAddress(self.state.rainbow.address);
            self.state.rainbow.requested =
                self.request_kram(KramClient::Rainbow, address, KramOperation::Read);
        }
    }

    pub(crate) fn rainbow_control_written(&mut self) {
        if self.state.regs[0x40] & 1 == 0 {
            self.state.rainbow.remaining = 0;
            self.state.rainbow.start_pending = false;
        }
    }

    fn clear_rainbow_word(&mut self) {
        if self.state.rainbow.requested {
            self.cancel_kram(KramClient::Rainbow);
        }
        self.state.rainbow.requested = false;
        self.state.rainbow.word = None;
        self.state.rainbow.high = false;
    }
}
