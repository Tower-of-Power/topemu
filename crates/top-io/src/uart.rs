// SPDX-License-Identifier: MPL-2.0
//! Mega Drive built-in UART (per-port serial block of the YM6046-class I/O chip).
//!
//! # Used in
//!
//! Mega Drive / Genesis parallel ports 1–3; register block owned by `crate` (the I/O lib header).
//!
//! # Overview
//!
//! The UART is independent of the peripheral nibble handshakes; S-Ctrl bits SIN/SOUT reroute TR/TL to it.
//!
//! # Register / port map
//!
//!
//!```text
//! Bit | Field | Behavior
//! 7–6 | BPS1:0 | Rate select below
//! 5 | SIN | 1 forces TR input to the UART, 0 selects parallel TR
//! 4 | SOUT | 1 forces TL output from the UART, 0 selects parallel TL
//! 3 | RINT | Enables receive-ready contribution to `/HL`
//! 2 | RERR | Read only, indicates receive error
//! 1 | RRDY | Read only, a receive byte has been deposited
//! 0 | TFUL | Read only, the transmit holding register is full
//!```
//!
//!```text
//! Bits | Nominal bit/s | Nominal µs per bit | FC1004 VCLK periods per bit, NTSC / PAL | FC1004 MD ticks per bit, NTSC / PAL
//! 00 | 4800 | 208⅓ | 1600 / 1584 | 33600 / 33264
//! 01 | 2400 | 416⅔ | 3200 / 3168 | 67200 / 66528
//! 10 | 1200 | 833⅓ | 6400 / 6336 | 134400 / 133056
//! 11 | 300 | 3333⅓ | 25600 / 25344 | 537600 / 532224
//!```
//!
//! # Behaviour and quirks
//!
//! 1. **Register contract, framing interim and model probes.**
//!
//! The UART is independent of the peripheral nibble handshakes. S-Ctrl bits:
//!
//!
//!```text
//! Bit | Field | Behavior
//! 7–6 | BPS1:0 | Rate select below
//! 5 | SIN | 1 forces TR input to the UART, 0 selects parallel TR
//! 4 | SOUT | 1 forces TL output from the UART, 0 selects parallel TL
//! 3 | RINT | Enables receive-ready contribution to `/HL`
//! 2 | RERR | Read only, indicates receive error
//! 1 | RRDY | Read only, a receive byte has been deposited
//! 0 | TFUL | Read only, the transmit holding register is full
//!```
//!
//! \[1\] p. 75 (`official`), \[2\] 34–50, 160–168, 309–352, 370–384, 442–445 (`single-source` for override and ready logic). The `RxData` read returns the receive latch and clears both RRDY and RERR on FC1004. Reading S-Ctrl observes them. Ready drives the enabled IRQ contribution as a level until `RxData` is read, independent of whether the VDP has acknowledged the interrupt. Writing `RxData` has no effect. `TxData` reads the last written value. \[2\] 52–54, 103–108, 160–168, 309–352, 370–384 (`single-source`). A `TxData` write sets TFUL and the transmitter consumes it after the normal delay whether or not SOUT is set; with SOUT clear only the TL pin keeps its parallel function. Do not leave TFUL stuck when serial out is disabled: ares keeps TFUL clear on write because The Animals! writes `TxData` without serial output and must not hang. \[2\] 75–108 harness run (`single-source`), \[6\] 41–45 (`single-source`, compatibility lead). The \[5\] project is a functional hardware cross-check of ordinary operation: the console linked at 4800 bit/s to a PC USB-TTL UART, transmitting an ASCII stream and receiving on interrupt (its polled receive is reported unreliable above 1200 bit/s). It exercises only bytes below `$80`.
//!
//!
//!```text
//!```
//!
//!```text
//! Bits | Nominal bit/s | Nominal µs per bit | FC1004 VCLK periods per bit, NTSC / PAL | FC1004 MD ticks per bit, NTSC / PAL
//! 00 | 4800 | 208⅓ | 1600 / 1584 | 33600 / 33264
//! 01 | 2400 | 416⅔ | 3200 / 3168 | 67200 / 66528
//! 10 | 1200 | 833⅓ | 6400 / 6336 | 134400 / 133056
//! 11 | 300 | 3333⅓ | 25600 / 25344 | 537600 / 532224
//!```
//!
//! Nominal values are \[1\] p. 75 (`official`). Exact periods in the right columns are derived from the FC1004 model: the free-running prescaler reloads to 156 (NTSC) or 157 (PAL) and runs through 255, giving 100 or 99 VCLK periods per oversample period at 4800. The other oversample periods multiply by 2, 4, 16. A UART bit occupies 16 oversample periods. \[2\] 55–73, 187–208 (`single-source`, die-derived).
//!
//! For a normal transfer, an enabled TX idles high. Drive start low, eight data bits least-significant first and stop high, for 10 bit periods total, with the first edge on the next transmit bit clock after the write (FC: 589–591 VCLK after a write at 4800 NTSC in the harness). Framing evidence: \[3\] 1229–1235 (`single-source`), \[4\] Serial (`single-source`) and the \[5\] PC link, which interoperates with a standard PC UART for bytes below `$80` (`single-source`, hardware). The FC1004 model confirms the bit period and the order of d0–d6 but always transmits d7 as 1, so it is not evidence for the eighth bit (see the probe paragraph). TFUL clears one bit period after the start edge in FC. `BlastEm` double-buffers (TFUL clears when the frame starts and a second byte waits for the next frame); FC does not (a second write while TFUL is set replaces the staged byte, and a write after TFUL clears produced no second frame). Model the `BlastEm` double buffer as the `single-source` interim and keep the FC divergence on record. The receiver is `unknown` beyond its register contract: the start qualification, sample point, framing-error rule and the deposit instant of `RxData` have no working reference, because the FC receive path does not complete a frame. Schedule real pin changes on the UART clocks. Framing, holding-register behaviour, the receiver and the abnormal cases (full-buffer writes, malformed starts, disabled directions, mid-frame rate changes) are [U-0171]. \[2\] 52–168, \[3\] 1208–1257, 1504–1516, 1849–1878, \[4\] Serial.
//!
//! Two standalone probes of the pinned \[2\] model (two independent) drove VCLK and bus strobes and logged TL, TFUL, RRDY and `RxData`. Both agree on these results. All eight rate/region combinations match the table above. TFUL clears one bit period after the start edge. The transmitter always sends data bit 7 as 1: `$00` and `$80`, and likewise `$7F` and `$FF`, give identical frames, because the shift path keeps only six bits after the first shift. `$96` cannot show this. With TL fed back to TR (S-Ctrl `$38`, `$30`, `$18` or `$10`) RRDY never sets; the receive state machine does not finish a frame, and its shifter assembles bits most-significant first. Queued writes behave as described above. These are model limitations. They are not hardware behaviour, and the receive path and bit 7 must not be implemented from them. \[2\] 52–168, 187–208, 454–464 (`single-source` for the model). \[5\] establishes ordinary transmission of bytes below `$80`, and interrupt-driven reception, on hardware.
//!
//!
//! # Known unknowns
//!
//! - [U-0171] — framing (bit 7), holding-register behaviour, receiver sample timing, false-start detection, overrun, TFUL with serial out disabled, idle drive during mode changes, and simultaneous status clear/completion.
//! - [U-0014] — TH/HL overlap with the UART and VDP latch timing.
//!
//! # References
//!
//! 1. Sega, [Genesis Technical Overview 1.00](https://www.backoldgaming.com/data/medias/files/documents/Genesis_Technical_Overview.pdf), printed pp. 17 (external-interrupt timing diagram), 35, 72–75. Also archived project notes reference text `segaretro-mega-drive-official/genesistechnicaloverview.txt`.
//!
//! 2. `Nuked-MD@594ca2a494104df559a907db7c8f5602a93b2078:iochip.c` and `vdp.c`, respectively, [FC1004 I/O die-derived model](https://github.com/nukeykt/Nuked-MD/blob/594ca2a494104df559a907db7c8f5602a93b2078/iochip.c) and [YM7101 VDP model](https://github.com/nukeykt/Nuked-MD/blob/594ca2a494104df559a907db7c8f5602a93b2078/vdp.c). Also examined [YM6046 deroute](https://github.com/emu-russia/SEGAChips/blob/1b378b45c8f0a88501ba593cc480dc5159149a8d/IOChip/IO.v), lines 1436–1450, 1513–1534, 1590–1591, 1627–1629 for the /HL combiner. Several nets remain incomplete there.
//!
//! 3. `blastem@1935a96634f89ff43ee43bcdbeb1d7257c70afdb:io.c`.
//!
//! 4. [315-5309 register and pin notes](https://md.railgun.works/index.php?title=315-5309) and [Plutiedev EXT pinout](https://plutiedev.com/io-pinout#mega-drive-ext-port-pinout).
//!
//! 5. Richard Hargreaves, [Mega Drive Serial Port](https://github.com/rhargreaves/mega-drive-serial-port), diagnostic ROM and wiring for a 4800 bit/s link to a PC USB-TTL UART (ASCII transmit stream, interrupt-driven receive). Not a loopback test.
//!
//! 6. `archived ares reference@f14ca4059b788e1f8e57ccafa98d70b0bdfcb558:ares/md/cpu/io.cpp`, `ares/md/controller/port.cpp`, `ares/md/controller/port.hpp` and `ares/md/controller/fighting-pad/fighting-pad.cpp`, respectively. CPU version initialization is at `ares/md/cpu/cpu.cpp:115`.
//!
//! [U-0014]: archived source
//! [U-0171]: archived source
use top_state::pod_struct;

use crate::{NEVER, deadline};

pub(crate) const SIN: u8 = 0x20;
pub(crate) const SOUT: u8 = 0x10;
pub(crate) const RINT: u8 = 0x08;

#[derive(Clone, Copy)]
pub(crate) struct Uart {
    pub(crate) config: u8,
    pub(crate) tx: u8,
    pub(crate) rx: u8,
    ready: bool,
    error: bool,
    full: bool,
    // Bit 0 is start, 1..=8 are data, 9 is stop, 10 is idle.
    bit: u8,
    shift: u8,
    period: u32,
    pub(crate) next: u64,
}

pod_struct!(Uart {
    1 => config: u8, 2 => tx: u8, 3 => rx: u8,
    4 => ready: bool, 5 => error: bool, 6 => full: bool,
    7 => bit: u8 => 0..11, 8 => shift: u8, 9 => period: u32, 10 => next: u64,
});

impl Uart {
    pub(crate) const fn power() -> Self {
        Self {
            config: 0,
            tx: 0xff,
            rx: 0,
            ready: false,
            error: false,
            full: false,
            bit: 10,
            shift: 0,
            period: 0,
            next: NEVER,
        }
    }

    pub(crate) const fn status(self) -> u8 {
        self.config | (self.error as u8) << 2 | (self.ready as u8) << 1 | self.full as u8
    }

    pub(crate) const fn interrupt(self) -> bool {
        self.ready && self.config & RINT != 0
    }

    pub(crate) fn configure(&mut self, data: u8, at: u64, pal: bool, phase: u64) {
        let rate_changed = (self.config ^ data) & 0xc0 != 0;
        self.config = data & 0xf8;
        if rate_changed && self.bit == 10 && self.full {
            self.schedule_start(at, pal, phase);
        }
    }

    fn schedule_start(&mut self, at: u64, pal: bool, phase: u64) {
        let period = u64::from(self.bit_period(pal));
        let offset = (at % period + period - phase % period) % period;
        self.next = at.checked_add(period - offset).unwrap_or(NEVER);
    }

    pub(crate) fn write(&mut self, byte: u8, at: u64, pal: bool, phase: u64) {
        self.tx = byte;
        self.full = true;
        if self.bit == 10 && self.next == NEVER {
            self.schedule_start(at, pal, phase);
        }
    }

    fn bit_period(self, pal: bool) -> u32 {
        let base = if pal { 33_264 } else { 33_600 };
        base * [1, 2, 4, 16][usize::from(self.config >> 6)]
    }

    pub(crate) fn tick(&mut self, at: u64, pal: bool) {
        self.bit = self.bit.saturating_add(1).min(10);
        if self.bit == 10 && self.full {
            self.bit = 0;
            self.shift = self.tx;
            self.full = false;
            self.period = self.bit_period(pal);
        }
        self.next = if self.bit == 10 {
            NEVER
        } else {
            deadline(at, self.period)
        };
    }

    pub(crate) const fn tl(self) -> bool {
        match self.bit {
            0 => false,
            1..=8 => self.shift & (1 << (self.bit - 1)) != 0,
            _ => true,
        }
    }

    pub(crate) fn receive(&mut self, data: u8, error: bool) {
        if self.config & SIN != 0 {
            self.rx = data;
            self.ready = true;
            self.error = error;
        }
    }

    pub(crate) fn read_effect(&mut self) {
        self.ready = false;
        self.error = false;
    }

    pub(crate) fn valid(self) -> bool {
        self.config.trailing_zeros() >= 3 && (self.bit == 10 || self.period != 0)
    }
}
