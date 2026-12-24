// SPDX-License-Identifier: MPL-2.0
//! SH7750 serial port with FIFOs (SCIF).
//!
//! # Overview
//!
//! **Official · \[2] chapter 16; high unless stated.** An asynchronous serial
//! port with 16 bytes of FIFO in each direction. This model works in whole
//! frames: the transmitter hands each byte to its peer when the stop bit
//! begins, and the peer hands bytes to [`Scif::receive`] at the pace of its
//! own clock ([`Scif::frame_clocks`] gives the pace of this side).
//!
//! The owner advances the port in peripheral clocks ([`Scif::advance`]) and may
//! go as far as [`Scif::clocks_to_event`] says without missing a flag.
//!
//! # Register map
//!
//! | Register | Bits | Meaning |
//! |---|---|---|
//! | SCSMR2 (`FFE80000`) | 6, 5, 4, 3 | 7-bit data, parity, odd parity, two stop bits |
//! | | 1:0 | clock / 1, 4, 16, 64 |
//! | SCBRR2 (`FFE80004`) | 7:0 | divider N |
//! | SCSCR2 (`FFE80008`) | 7, 6, 3 | TIE, RIE, REIE: interrupt enables |
//! | | 5, 4 | TE, RE: transmitter and receiver enable |
//! | | 1 | CKE1: external clock, 16 times the bit rate |
//! | SCFTDR2 (`FFE8000C`) | 7:0 | transmit FIFO, write only |
//! | SCFSR2 (`FFE80010`) | 15:12, 11:8 | bytes in the FIFO with a parity, framing error |
//! | | 7, 4 | ER, BRK: error, break received |
//! | | 6, 5 | TEND, TDFE: transmitter done, transmit FIFO at its trigger |
//! | | 3, 2 | FER, PER: errors of the byte that is read next |
//! | | 1, 0 | RDF, DR: receive FIFO at its trigger, line quiet below it |
//! | SCFRDR2 (`FFE80014`) | 7:0 | receive FIFO, read only |
//! | SCFCR2 (`FFE80018`) | 7:6 | receive trigger 1, 4, 8, 14 |
//! | | 5:4 | transmit trigger 7, 3, 1, 0 |
//! | | 3, 2, 1, 0 | MCE modem lines, reset transmit, receive FIFO, LOOP |
//! | SCFDR2 (`FFE8001C`) | 12:8, 4:0 | bytes in the transmit, receive FIFO |
//! | SCSPTR2 (`FFE80020`) | 7:6, 5:4, 1:0 | RTS2, CTS2, TxD2 as port: drive, level |
//! | SCLSR2 (`FFE80024`) | 0 | ORER: overrun |
//!
//! # Behaviour and quirks
//!
//! 1. **Bit time** is 32 · 4^n · (N + 1) peripheral clocks, or 16 external
//!    clocks. One start bit, 7 or 8 data bits, the parity bit and one or two
//!    stop bits make a frame.
//! 2. **Flags** ER, TEND, TDFE, BRK, RDF, DR and ORER clear only when zero is
//!    written after the program has read them as one. [`Scif::read`] is the
//!    program's read; [`Scif::peek`] has no effect.
//! 3. **Conditions win.** TDFE, RDF, DR and TEND stay set while their condition
//!    holds, whatever the program writes.
//! 4. **The transmitter** takes the next byte when the stop bit begins. With no
//!    byte there it sets TEND at that point. Clearing TE drops the byte on the
//!    line and keeps the FIFO.
//! 5. **DR** needs a receive FIFO that is not empty and below its trigger, and
//!    15 bit times without data.
//! 6. **Overrun.** A byte that meets a full FIFO is lost and sets ORER. While
//!    ORER or BRK is set nothing more is stored.
//! 7. **Break.** The first frame of a break is stored as a zero with a framing
//!    error. A program sends one through SCSPTR2 with TE clear ([`Scif::txd`]).
//! 8. **Modem lines** (MCE set). CTS2 high stops the transmitter after the
//!    current frame. RTS2 is high with RE clear or 15 bytes in the FIFO.
//! 9. **DMA.** TDFE requests a transmit transfer and RDF or DR a receive one,
//!    without the interrupt enables. The accesses of the DMAC clear TDFE,
//!    TEND, RDF and DR by themselves ([`Scif::dma_write`], [`Scif::dma_read`]).
//! 10. **Later parts.** The SH7750S has other transmit triggers (8, 4, 2, 1)
//!     and a programmable RTS2 trigger. That the console part follows the
//!     SH7750 is **medium** (U-5203).
//!
//! # Known unknowns
//!
//! - The byte that a read of an empty FIFO returns is undefined; zero here.
//! - Whether the pins move during a loopback test; here the peer sees nothing.
//!
//! # References
//!
//! See the crate root header: \[2] chapter 16.
use top_state::pod_struct;

use crate::dmac::{Dmac, Module};
use crate::exception::Interrupt;
use crate::intc::Intc;
use crate::peripherals::scif::{
    FIFO_DEPTH, SCBRR2, SCFCR2, SCFDR2, SCFRDR2, SCFSR2, SCFTDR2, SCLSR2, SCSCR2, SCSMR2, SCSPTR2,
};

const SMR_CHR: u32 = 1 << 6;
const SMR_PE: u32 = 1 << 5;
const SMR_STOP: u32 = 1 << 3;
const SMR_WRITABLE: u32 = 0x7B;

const SCR_TIE: u32 = 1 << 7;
const SCR_RIE: u32 = 1 << 6;
const SCR_TE: u32 = 1 << 5;
const SCR_RE: u32 = 1 << 4;
const SCR_REIE: u32 = 1 << 3;
const SCR_CKE1: u32 = 1 << 1;
const SCR_WRITABLE: u32 = 0xFA;

const ER: u32 = 1 << 7;
const TEND: u32 = 1 << 6;
const TDFE: u32 = 1 << 5;
const BRK: u32 = 1 << 4;
const FER: u32 = 1 << 3;
const PER: u32 = 1 << 2;
const RDF: u32 = 1 << 1;
const DR: u32 = 1 << 0;
/// The flags of SCFSR2 that a program can clear.
const FLAGS: u32 = ER | TEND | TDFE | BRK | RDF | DR;
/// SCLSR2.ORER, kept above the flags of SCFSR2.
const ORER: u32 = 1 << 8;

const FCR_MCE: u32 = 1 << 3;
const FCR_TFRST: u32 = 1 << 2;
const FCR_RFRST: u32 = 1 << 1;
const FCR_LOOP: u32 = 1 << 0;

const SPTR_WRITABLE: u32 = 0xF3;

/// Receive FIFO entry: the byte, then its errors.
const FRAMING: u16 = 1 << 8;
const PARITY: u16 = 1 << 9;

/// Base clocks in a bit.
const BIT: u32 = 16;
/// Quiet base clocks before DR.
const QUIET: u32 = 15 * BIT;
/// Bytes in the receive FIFO that raise RTS2.
const RTS_LEVEL: u32 = 15;

/// Phases of the transmitter.
const IDLE: u32 = 0;
/// Start bit to parity bit.
const BODY: u32 = 1;
/// Stop bits with no byte to follow.
const STOP: u32 = 2;
/// Stop bits with the next byte already taken.
const STOP_LOADED: u32 = 3;

/// Errors that a received byte arrived with.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LineErrors {
    /// The stop bit was zero.
    pub framing: bool,
    /// The parity bit was wrong.
    pub parity: bool,
}

/// The serial port.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Scif {
    /// Receive FIFO, oldest first.
    rx: [u16; FIFO_DEPTH],
    /// Transmit FIFO, oldest first.
    tx: [u8; FIFO_DEPTH],
    rx_count: u32,
    tx_count: u32,
    smr: u32,
    brr: u32,
    scr: u32,
    fcr: u32,
    sptr: u32,
    /// The clearable flags of SCFSR2 and ORER.
    flags: u32,
    /// Flags the program has read as one.
    seen: u32,
    /// Phase of the transmitter.
    phase: u32,
    /// Byte on the line.
    shift: u32,
    /// Base clocks left in the phase.
    left: u32,
    /// Quiet base clocks left before DR may come; 0 when they are over.
    quiet: u32,
    /// Peripheral clocks into the current base clock.
    clock: u32,
    /// Levels of the CTS2 and RxD2 pins.
    cts: u32,
    rxd: u32,
}
pod_struct!(Scif {
    1 => rx: [u16; FIFO_DEPTH],
    2 => tx: [u8; FIFO_DEPTH],
    3 => rx_count: u32 => 0..17,
    4 => tx_count: u32 => 0..17,
    5 => smr: u32,
    6 => brr: u32 => 0..0x100,
    7 => scr: u32,
    8 => fcr: u32,
    9 => sptr: u32,
    10 => flags: u32,
    11 => seen: u32,
    12 => phase: u32 => 0..4,
    13 => shift: u32,
    14 => left: u32 => 0..0x1000,
    15 => quiet: u32 => 0..0x1000,
    16 => clock: u32,
    17 => cts: u32,
    18 => rxd: u32,
});

impl Scif {
    /// Whether the clocks fit the settings. A saved state is checked with it.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.clock < self.divider() && (self.phase == IDLE || self.left != 0)
    }

    /// State after a power-on reset, with an idle line and a ready peer.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            rx: [0; FIFO_DEPTH],
            tx: [0; FIFO_DEPTH],
            rx_count: 0,
            tx_count: 0,
            smr: 0,
            brr: 0xFF,
            scr: 0,
            fcr: 0,
            sptr: 0,
            flags: TEND | TDFE,
            seen: 0,
            phase: IDLE,
            shift: 0,
            left: 0,
            quiet: 0,
            clock: 0,
            cts: 0,
            rxd: 1,
        }
    }

    /// Either kind of reset. The input pins keep their level.
    pub const fn reset(&mut self) {
        let (cts, rxd) = (self.cts, self.rxd);
        *self = Self::new();
        self.cts = cts;
        self.rxd = rxd;
    }

    /// The value at a P4 address, without the effect of a read; `None` when
    /// there is no register.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)] // Registers hold 16 bits.
    pub fn peek(&self, address: u32) -> Option<u16> {
        Some(match address {
            SCSMR2 => self.smr,
            SCBRR2 => self.brr,
            SCSCR2 => self.scr,
            SCFTDR2 => 0,
            SCFSR2 => self.status(),
            SCFRDR2 if self.rx_count == 0 => 0,
            SCFRDR2 => u32::from(self.rx[0]) & 0xFF,
            SCFCR2 => self.fcr,
            SCFDR2 => self.tx_count << 8 | self.rx_count,
            SCSPTR2 => {
                self.sptr & 0xA2
                    | u32::from(self.rts()) << 6
                    | u32::from(self.cts_level()) << 4
                    | self.rxd
            }
            SCLSR2 => self.flags >> 8,
            _ => return None,
        } as u16)
    }

    /// The program's read of a register: it takes a byte from the receive FIFO
    /// and lets a flag read as one be cleared.
    pub fn read(&mut self, address: u32) -> Option<u16> {
        let value = self.peek(address)?;
        match address {
            SCFRDR2 => {
                self.pop();
            }
            SCFSR2 => self.seen |= self.flags & FLAGS,
            SCLSR2 => self.seen |= self.flags & ORER,
            _ => {}
        }
        Some(value)
    }

    /// Writes a register at its P4 address. False when there is none.
    pub fn write(&mut self, address: u32, value: u16) -> bool {
        let value = u32::from(value);
        match address {
            SCSMR2 => self.smr = value & SMR_WRITABLE,
            SCBRR2 => self.brr = value & 0xFF,
            SCSCR2 => {
                self.scr = value & SCR_WRITABLE;
                if value & SCR_TE == 0 {
                    self.phase = IDLE;
                }
            }
            SCFTDR2 => self.push(value),
            SCFSR2 => self.clear(FLAGS & !value),
            SCFCR2 => {
                self.fcr = value & 0xFF;
                if value & FCR_TFRST != 0 {
                    self.tx_count = 0;
                }
                if value & FCR_RFRST != 0 {
                    self.rx_count = 0;
                }
            }
            SCSPTR2 => self.sptr = value & SPTR_WRITABLE,
            SCLSR2 => self.clear(if value & 1 == 0 { ORER } else { 0 }),
            SCFRDR2 | SCFDR2 => {}
            _ => return false,
        }
        self.clock %= self.divider();
        self.settle();
        true
    }

    /// A byte that the DMAC writes to SCFTDR2.
    pub fn dma_write(&mut self, byte: u8) {
        self.push(u32::from(byte));
        self.drop_flags(TDFE | TEND);
        self.settle();
    }

    /// A byte that the DMAC reads from SCFRDR2.
    pub fn dma_read(&mut self) -> u8 {
        let byte = self.pop();
        self.drop_flags(RDF | DR);
        self.settle();
        byte
    }

    fn status(&self) -> u32 {
        let held = &self.rx[..self.rx_count as usize];
        let count = |error| {
            held.iter()
                .filter(|&&e| e & error != 0)
                .fold(0, |n, _| n + 1)
        };
        let next = held.first().copied().unwrap_or(0);
        // Sixteen errors read as zero.
        let counts = (count(PARITY) & 0xF) << 12 | (count(FRAMING) & 0xF) << 8;
        let framing = if next & FRAMING == 0 { 0 } else { FER };
        let parity = if next & PARITY == 0 { 0 } else { PER };
        counts | self.flags & FLAGS | framing | parity
    }

    const fn clear(&mut self, flags: u32) {
        self.drop_flags(flags & self.seen);
    }

    const fn drop_flags(&mut self, flags: u32) {
        self.flags &= !flags;
        self.seen &= !flags;
    }

    /// Adds a byte to the transmit FIFO; a full one ignores it.
    #[allow(clippy::cast_possible_truncation)] // The register has eight bits.
    const fn push(&mut self, byte: u32) {
        if self.tx_count < FIFO_DEPTH as u32 && self.fcr & FCR_TFRST == 0 {
            self.tx[self.tx_count as usize] = byte as u8;
            self.tx_count += 1;
        }
    }

    /// Takes the oldest byte of the receive FIFO.
    #[allow(clippy::cast_possible_truncation)] // The errors are cut off.
    fn pop(&mut self) -> u8 {
        if self.rx_count == 0 {
            return 0;
        }
        let entry = self.rx[0];
        self.rx.rotate_left(1);
        self.rx_count -= 1;
        self.settle();
        entry as u8
    }

    const fn receive_trigger(&self) -> u32 {
        [1, 4, 8, 14][(self.fcr >> 6) as usize & 3]
    }

    const fn transmit_trigger(&self) -> u32 {
        [7, 3, 1, 0][(self.fcr >> 4) as usize & 3]
    }

    /// Starts a waiting byte and sets the flags whose condition holds.
    fn settle(&mut self) {
        if self.phase == IDLE && self.take() {
            self.enter_body();
        }
        if self.tx_count <= self.transmit_trigger() {
            self.flags |= TDFE;
        }
        let done = matches!(self.phase, IDLE | STOP) && self.tx_count == 0;
        if done || self.scr & SCR_TE == 0 {
            self.flags |= TEND;
        }
        if self.rx_count >= self.receive_trigger() {
            self.flags |= RDF;
        } else if self.rx_count != 0 && self.quiet == 0 {
            self.flags |= DR;
        }
    }

    /// Moves the next byte to the shift register. False when the transmitter
    /// has to stop.
    fn take(&mut self) -> bool {
        let held = self.fcr & FCR_MCE != 0 && self.cts_level();
        if self.scr & SCR_TE == 0 || self.tx_count == 0 || held {
            return false;
        }
        self.shift = u32::from(self.tx[0]);
        self.tx.rotate_left(1);
        self.tx_count -= 1;
        true
    }

    const fn enter_body(&mut self) {
        self.phase = BODY;
        self.left = self.body_bits() * BIT;
    }

    /// Start, data and parity bits.
    const fn body_bits(&self) -> u32 {
        let data = if self.smr & SMR_CHR == 0 { 8 } else { 7 };
        1 + data + if self.smr & SMR_PE == 0 { 0 } else { 1 }
    }

    const fn stop_bits(&self) -> u32 {
        if self.smr & SMR_STOP == 0 { 1 } else { 2 }
    }

    /// Peripheral clocks in a base clock, a sixteenth of a bit.
    const fn divider(&self) -> u32 {
        (2 << (2 * (self.smr & 3))) * (self.brr + 1)
    }

    /// Peripheral clocks in a frame, or `None` with the external clock.
    #[must_use]
    pub const fn frame_clocks(&self) -> Option<u32> {
        if self.scr & SCR_CKE1 != 0 {
            return None;
        }
        Some((self.body_bits() + self.stop_bits()) * BIT * self.divider())
    }

    /// Advances by `clocks` peripheral clocks and hands each byte sent to
    /// `sent`. Does nothing while the external clock is selected.
    pub fn advance(&mut self, clocks: u32, sent: impl FnMut(u8)) {
        if self.scr & SCR_CKE1 != 0 {
            return;
        }
        let divider = self.divider();
        let rest = clocks % divider + self.clock;
        self.clock = rest % divider;
        self.run(clocks / divider + rest / divider, sent);
    }

    /// Advances by `clocks` pulses of the SCK2 pin, 16 to a bit. Does nothing
    /// while the internal clock is selected.
    pub fn external_clock(&mut self, clocks: u32, sent: impl FnMut(u8)) {
        if self.scr & SCR_CKE1 != 0 {
            self.run(clocks, sent);
        }
    }

    /// Base clocks until the transmitter or the quiet counter changes a flag.
    fn next_event(&self) -> Option<u32> {
        let transmitter = (self.phase != IDLE).then_some(self.left);
        let quiet = (self.quiet != 0).then_some(self.quiet);
        [transmitter, quiet].into_iter().flatten().min()
    }

    /// Peripheral clocks until the port can change a flag or send a byte by
    /// itself, or `None` when nothing is under way on the internal clock.
    #[must_use]
    pub fn clocks_to_event(&self) -> Option<u32> {
        if self.scr & SCR_CKE1 != 0 {
            return None;
        }
        self.next_event()
            .map(|clocks| clocks * self.divider() - self.clock)
    }

    fn run(&mut self, mut clocks: u32, mut sent: impl FnMut(u8)) {
        while let Some(event) = self.next_event() {
            let passed = event.min(clocks);
            clocks -= passed;
            self.quiet = self.quiet.saturating_sub(passed);
            if self.phase != IDLE {
                self.left -= passed;
                if self.left == 0 {
                    self.end_phase(&mut sent);
                }
            }
            self.settle();
            if clocks == 0 {
                break;
            }
        }
    }

    /// The body or the stop bits of a frame are over.
    #[allow(clippy::cast_possible_truncation)] // The register has eight bits.
    fn end_phase(&mut self, sent: &mut impl FnMut(u8)) {
        match self.phase {
            BODY => {
                let mask = if self.smr & SMR_CHR == 0 { 0xFF } else { 0x7F };
                let byte = (self.shift & mask) as u8;
                self.phase = if self.take() { STOP_LOADED } else { STOP };
                self.left = self.stop_bits() * BIT;
                if self.fcr & FCR_LOOP == 0 {
                    sent(byte);
                } else {
                    self.store(byte, LineErrors::default());
                }
            }
            STOP_LOADED => self.enter_body(),
            _ => self.phase = IDLE,
        }
    }

    /// A byte from the peer, at the time of its stop bit. False when the port
    /// does not store it.
    pub fn receive(&mut self, byte: u8, errors: LineErrors) -> bool {
        self.fcr & FCR_LOOP == 0 && self.store(byte, errors)
    }

    fn store(&mut self, byte: u8, errors: LineErrors) -> bool {
        if self.scr & SCR_RE == 0 || self.fcr & FCR_RFRST != 0 {
            return false;
        }
        self.quiet = QUIET;
        if errors.framing || errors.parity {
            self.flags |= ER;
        }
        if self.flags & (ORER | BRK) != 0 {
            return false;
        }
        if self.rx_count as usize == FIFO_DEPTH {
            self.flags |= ORER;
            return false;
        }
        let mask = if self.smr & SMR_CHR == 0 { 0xFF } else { 0x7F };
        self.rx[self.rx_count as usize] = u16::from(byte) & mask
            | if errors.framing { FRAMING } else { 0 }
            | if errors.parity { PARITY } else { 0 };
        self.rx_count += 1;
        self.settle();
        true
    }

    /// The peer held the line low for more than a frame.
    pub fn receive_break(&mut self) {
        let framing = LineErrors {
            framing: true,
            parity: false,
        };
        self.receive(0, framing);
        if self.fcr & FCR_LOOP == 0 && self.scr & SCR_RE != 0 {
            self.flags |= BRK;
        }
    }

    /// Sets the level of the CTS2 pin; low lets the port send.
    pub fn set_cts(&mut self, high: bool) {
        self.cts = u32::from(high);
        self.settle();
    }

    /// Sets the level of the RxD2 pin that SCSPTR2 shows.
    pub const fn set_rxd(&mut self, high: bool) {
        self.rxd = high as u32;
    }

    /// Level on the CTS2 pin. The loopback test connects it to RTS2, and the
    /// port can drive it.
    const fn cts_level(&self) -> bool {
        if self.fcr & FCR_LOOP != 0 {
            self.rts()
        } else if self.fcr & FCR_MCE == 0 && self.sptr & 0x20 != 0 {
            self.sptr & 0x10 != 0
        } else {
            self.cts != 0
        }
    }

    /// Level of the RTS2 pin; low lets the peer send.
    #[must_use]
    pub const fn rts(&self) -> bool {
        if self.fcr & FCR_MCE != 0 {
            self.scr & SCR_RE == 0 || self.rx_count >= RTS_LEVEL
        } else {
            self.sptr & 0xC0 == 0xC0
        }
    }

    /// Level of the TxD2 pin between frames. Low is a break.
    #[must_use]
    pub const fn txd(&self) -> bool {
        self.scr & SCR_TE != 0 || self.sptr & 3 != 2
    }

    /// Drives the four request lines of the interrupt controller.
    pub fn drive(&self, intc: &mut Intc) {
        let transmit = self.scr & SCR_TIE != 0;
        let receive = self.scr & SCR_RIE != 0;
        let errors = self.scr & (SCR_RIE | SCR_REIE) != 0;
        for (source, enabled, flags) in [
            (Interrupt::ScifEri, errors, ER),
            (Interrupt::ScifRxi, receive, RDF | DR),
            (Interrupt::ScifBri, errors, BRK | ORER),
            (Interrupt::ScifTxi, transmit, TDFE),
        ] {
            intc.set_source(source, enabled && self.flags & flags != 0);
        }
    }

    /// Drives the two request lines of the DMA controller.
    pub const fn drive_dma(&self, dmac: &mut Dmac) {
        dmac.set_request(Module::ScifTransmit, self.flags & TDFE != 0);
        dmac.set_request(Module::ScifReceive, self.flags & (RDF | DR) != 0);
    }
}

impl Default for Scif {
    fn default() -> Self {
        Self::new()
    }
}
