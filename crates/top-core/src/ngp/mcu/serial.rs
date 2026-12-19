// SPDX-License-Identifier: MPL-2.0
//! TMP95C061 SIO0 / SIO1 standalone timing and wired link-cable specification.
//!
//! # Standalone vs linked operation
//!
//! When no peer is attached (`System<Ngp>` standalone), both serial channels
//! run local TX timing only with no peer edges, received bytes or loopback,
//! and `CTS0` is provisionally held high (`$B1.2 = 1`, U-1320).
//!
//! When a peer is attached — either a second Pocket console over the wired
//! NEOP-10021 5-pin link cable (`System<NgpPair>`, #310) or a future
//! black-box serial peer on the same pins (#1194) — `SIO0` (`$50..=$53`),
//! `RTS` (`$B2.0`), `CTS0` and link sense (`$B1.2`) are driven by
//! [`top_ngp::link::UartEndpoint`] and [`top_ngp::link::LinkCable`] /
//! [`top_ngp::link::SerialPeer`]. See the full cable protocol, register map,
//! link-capable games table, confidence levels and references in
//! [`top_ngp::link`].
//!
//! # Cable protocol summary
//!
//! - **Connector & wiring:** 5-pin `Ext.` port carrying `TXD0 ↔ RXD0`,
//!   `RXD0 ↔ TXD0`, `RTS ($B2.0) ↔ CTS0 (SC0MOD.6)`, `CTS0 ↔ RTS`, and `GND`,
//!   with link sense `$B1.2` reading `0` when a peer is connected and `1`
//!   when disconnected (`official` for UART/RTS/CTS via SNK 1998 Serial
//!   Communication Reference Manual and Toshiba TMP95C061 pp. 124–145;
//!   `single-source` for `$B1.2` polarity, U-1357).
//! - **BIOS serial contract:** 19,200 bit/s, 8 data bits, no parity, 1 stop
//!   bit (`SC0MOD = $49`, `SC0CR = $00`, `BR0CR = $05`, `RXE` set on
//!   `VECT_COMRECIVESTART`), 64-byte software ring, `VECT_COMONRTS` drives
//!   `$B2.0 = 0`, `VECT_COMOFFRTS` drives `$B2.0 = 1` (`official`).
//! - **Deterministic propagation:** revision 1 delivers outgoing `TXD0`/`RTS`
//!   changes after `LINK_DELAY_TICKS = 1` tick on the 12,288,000 Hz grid so
//!   simultaneous ticks on seats A and B are order-independent (U-1358).
//! - **Link-capable games:** SNK's 1999–2000 indices, product pages and retail
//!   manuals (`docs/research/ngp-dreamcast-link.md`,
//!   `docs/research/ngp-wireless-adapter.md`) establish wired two-console play
//!   (`official`) for *King of Fighters R-2*, *Fatal Fury: First Contact*,
//!   *Samurai Shodown! 2*, *Neo Pocket Pro Baseball*, *Dive Alert* (Barn and
//!   Rebecca), *SNK vs. Capcom: The Match of the Millennium* (VS mode and
//!   *Card Fighters' Clash* album link), *SNK vs. Capcom: Card Fighters'
//!   Clash*, and *SNK vs. Capcom: Card Fighters 2 Expand Edition* (U-1359).
//!
//! # Known unknowns
//!
//! - U-1320 — Power gating, spare ADC inputs, link sense, Dreamcast cable,
//!   wireless unit and serial clock gear coupling.
//! - U-1357 — NEOP-10021 wiring, `$B1.2` vs `CTS0`/`P8.2` relation, `ODE`
//!   and powered-off/STOP peer behavior.
//! - U-1358 — SIO0 propagation, `INTTX0`/`INTRX0`/`FERR` tick boundaries,
//!   overrun/read ties, synchronous mode and gear-coupled baud rates.
//! - U-1359 — Retail link-game protocols, direct-SIO0 vs BIOS-call titles,
//!   latency tolerances and NGP monochrome ↔ NGPC cross-model linking.
use super::{Interrupts, Pod, Source};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub(super) struct Serial {
    #[id(1)]
    control: u8,
    #[id(2)]
    mode: u8,
    #[id(3)]
    baud: u8,
    #[id(4)]
    queued: bool,
    // Time to the next TX request, then the end of the UART stop bit.
    // Units are scheduler ticks or T2 matches. No payload leaves the board.
    #[id(5)]
    remaining: u32,
    #[id(6)]
    stop: Option<u32>,
    #[id(7)]
    timer: bool,
    #[id(8)]
    generator: bool,
}

impl Serial {
    pub fn valid(self) -> bool {
        self.baud <= 63
            && self.remaining <= 10 * 131_072
            && self.stop.is_none_or(|t| t <= 131_072)
            && !(self.timer && self.generator)
            && (self.remaining != 0 || self.stop.is_none())
    }
    pub fn read(self, addr: u8) -> u8 {
        match addr & 3 {
            0 => 0,
            1 => self.control,
            2 => self.mode,
            _ => self.baud,
        }
    }
    pub fn commit_read(&mut self, irq: &mut Interrupts, addr: u8) {
        match addr & 3 {
            0 => irq.clear(if addr == 0x50 {
                Source::Rx0
            } else {
                Source::Rx1
            }),
            1 => self.control &= !0x1c,
            _ => {}
        }
    }
    pub fn write(&mut self, addr: u8, value: u8) {
        match addr & 3 {
            0 => self.queued = true,
            1 => self.control = (self.control & 0x9c) | (value & 0x63),
            2 => self.mode = if addr == 0x52 { value } else { value & !0x40 },
            _ => self.baud = value & 63,
        }
        self.start();
    }
    fn start(&mut self) {
        if !self.queued || self.remaining != 0 || self.mode & 0x40 != 0 {
            return;
        }
        let format = (self.mode >> 2) & 3;
        let sync = format == 0;
        if sync && self.control & 1 != 0 {
            return;
        }
        let source = if sync { 1 } else { self.mode & 3 };
        let period = match source {
            0 => 16, // T2 matches
            1 => {
                let divisor = match self.baud & 15 {
                    0 => 16,
                    1 => return, // reserved
                    n => u32::from(n),
                };
                let divider = 4 << (2 * (self.baud >> 4));
                2 * divider * divisor * if sync { 2 } else { 16 }
            }
            2 => 64,
            _ => return,
        };
        self.queued = false;
        self.timer = source == 0;
        self.generator = source == 1;
        if sync {
            self.remaining = 8 * period;
            self.stop = Some(0);
        } else {
            let parity = u32::from(format != 3 && self.control & 32 != 0);
            self.remaining = (1 + 6 + u32::from(format) + parity) * period;
            self.stop = Some(period);
        }
    }
    pub fn next(self, prescaler: bool) -> u64 {
        if self.remaining == 0 || self.timer || self.generator && !prescaler {
            u64::MAX
        } else {
            u64::from(self.remaining)
        }
    }
    pub fn elapse(
        &mut self,
        irq: &mut Interrupts,
        tx: Source,
        delta: u64,
        prescaler: bool,
        t2: bool,
    ) {
        if self.remaining == 0 || self.generator && !prescaler {
            return;
        }
        self.remaining -= if self.timer {
            u32::from(t2)
        } else {
            u32::try_from(delta).expect("serial deadline")
        };
        if self.remaining != 0 {
            return;
        }
        // Synchronous completion has no stop bit. A UART requests TX at
        // the start of its stop bit and can then buffer the next frame.
        if let Some(tail) = self.stop.take() {
            irq.request(tx);
            self.remaining = tail;
        }
        self.start();
    }
}

impl Serial {
    /// A read-only copy for the debugger's viewers.
    pub(super) fn view(self) -> super::view::SerialView {
        super::view::SerialView {
            control: self.control,
            mode: self.mode,
            baud: self.baud,
            queued: self.queued,
            remaining: self.remaining,
            stop: self.stop,
        }
    }
}
