// SPDX-License-Identifier: MPL-2.0
//! SH7750 serial port without FIFO (SCI).
//!
//! # Overview
//!
//! **Official · \[2] chapter 15; high unless stated.** An asynchronous or
//! clocked serial port with one byte of buffer in each direction. As in
//! [`crate::scif`], this model works in whole frames: the transmitter hands
//! each byte to its peer when the end of the frame begins, and the peer hands
//! bytes to [`Sci::receive`] at the end of theirs.
//!
//! The owner advances the port in peripheral clocks ([`Sci::advance`]) and may
//! go as far as [`Sci::clocks_to_event`] says without missing a flag.
//!
//! # Register map
//!
//! | Register | Bits | Meaning |
//! |---|---|---|
//! | SCSMR1 (`FFE00000`) | 7 | C/A: clocked mode |
//! | | 6, 5, 4, 3, 2 | 7-bit data, parity, odd parity, two stop bits, multiprocessor bit |
//! | | 1:0 | clock / 1, 4, 16, 64 |
//! | SCBRR1 (`FFE00004`) | 7:0 | divider N |
//! | SCSCR1 (`FFE00008`) | 7, 6, 2 | TIE, RIE, TEIE: interrupt enables |
//! | | 5, 4 | TE, RE: transmitter and receiver enable |
//! | | 3 | MPIE: skip data until an address comes |
//! | | 1, 0 | CKE1 external clock, CKE0 clock output |
//! | SCTDR1 (`FFE0000C`) | 7:0 | byte to send |
//! | SCSSR1 (`FFE00010`) | 7, 6 | TDRE byte taken, RDRF byte received |
//! | | 5, 4, 3 | ORER, FER, PER: overrun, framing, parity error |
//! | | 2, 1, 0 | TEND line done, MPB, MPBT multiprocessor bit to send |
//! | SCRDR1 (`FFE00014`) | 7:0 | byte received, read only |
//! | SCSCMR1 (`FFE00018`) | 3, 2, 0 | smart card: bit order, inversion, enable |
//! | SCSPTR1 (`FFE0001C`) | 7 | EIO: no receive interrupt, errors only |
//! | | 3:2, 1:0 | SCK, TxD as port: drive, level; reads give SCK, RxD |
//!
//! # Behaviour and quirks
//!
//! 1. **Bit time** is 32 · 4^n · (N + 1) peripheral clocks, or 4 · 4^n · (N + 1)
//!    in clocked mode. An external clock runs 16 times or once per bit.
//! 2. **Sending** starts when the program clears TDRE, not when it writes
//!    SCTDR1. The byte goes to the shift register at once if that is free, and
//!    TDRE comes back.
//! 3. **The next byte** is taken when the stop bit begins, or bit 7 in clocked
//!    mode. With none there TEND is set at that point.
//! 4. **Flags** TDRE, RDRF, ORER, FER and PER clear only when zero is written
//!    after the program has read them as one. [`Sci::read`] is the program's
//!    read; [`Sci::peek`] has no effect.
//! 5. **TE clear** drops the byte on the line and holds TDRE and TEND at one.
//!    RE clear leaves the flags alone.
//! 6. **Errors.** An overrun loses the new byte. A byte with a framing or
//!    parity error is stored, without RDRF. While an error flag is set nothing
//!    is received, and in clocked mode nothing new is sent.
//! 7. **MPIE** keeps the errors from being flagged until a frame with the
//!    multiprocessor bit clears it. RDRF is set for the skipped frames all the
//!    same (\[2] §15.3.3), so the program must look at MPIE.
//! 8. **MPB** does not work in this part (\[2] §15.2.7). It reads zero here.
//! 9. **DMA.** TDRE and RDRF request transfers without the interrupt enables.
//!    The accesses of the DMAC clear them ([`Sci::dma_write`],
//!    [`Sci::dma_read`]).
//! 10. **Standby** and a stopped module clock reset all registers but SCSPTR1
//!     ([`Sci::standby`]).
//!
//! # Known unknowns
//!
//! - The smart card mode (\[2] chapter 17) is not modelled: SCSCMR1 is only
//!   stored.
//! - Whether a receiver that skips data also loses a byte without a flag when
//!   RDRF is still set; it does here.
//!
//! # References
//!
//! See the crate root header: \[2] chapter 15.
use top_state::pod_struct;

use crate::dmac::{Dmac, Module};
use crate::exception::Interrupt;
use crate::intc::Intc;
use crate::peripherals::sci::{SCBRR1, SCRDR1, SCSCMR1, SCSCR1, SCSMR1, SCSPTR1, SCSSR1, SCTDR1};
use crate::scif::LineErrors;

const SMR_CA: u32 = 1 << 7;
const SMR_CHR: u32 = 1 << 6;
const SMR_PE: u32 = 1 << 5;
const SMR_STOP: u32 = 1 << 3;
const SMR_MP: u32 = 1 << 2;

const SCR_TIE: u32 = 1 << 7;
const SCR_RIE: u32 = 1 << 6;
const SCR_TE: u32 = 1 << 5;
const SCR_RE: u32 = 1 << 4;
const SCR_MPIE: u32 = 1 << 3;
const SCR_TEIE: u32 = 1 << 2;
const SCR_CKE1: u32 = 1 << 1;
const SCR_CKE: u32 = 0x3;

const TDRE: u32 = 1 << 7;
const RDRF: u32 = 1 << 6;
const ORER: u32 = 1 << 5;
const FER: u32 = 1 << 4;
const PER: u32 = 1 << 3;
const TEND: u32 = 1 << 2;
const MPBT: u32 = 1 << 0;
const ERRORS: u32 = ORER | FER | PER;
/// The flags that a program can clear.
const FLAGS: u32 = TDRE | RDRF | ERRORS;

const SCMR_WRITABLE: u32 = 0x0D;

const SPTR_EIO: u32 = 1 << 7;
const SPTR_WRITABLE: u32 = 0x8F;

/// Phases of the transmitter.
const IDLE: u32 = 0;
/// Up to the last bit before the end.
const BODY: u32 = 1;
/// Stop bits, or bit 7 in clocked mode, with no byte to follow.
const END: u32 = 2;
/// The same with the next byte already taken.
const END_LOADED: u32 = 3;

/// The serial port.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sci {
    smr: u32,
    brr: u32,
    scr: u32,
    tdr: u32,
    ssr: u32,
    rdr: u32,
    scmr: u32,
    sptr: u32,
    /// Flags the program has read as one.
    seen: u32,
    /// Phase of the transmitter.
    phase: u32,
    /// Byte on the line.
    shift: u32,
    /// Base clocks left in the phase.
    left: u32,
    /// Peripheral clocks into the current base clock.
    clock: u32,
    /// Levels of the SCK and RxD pins.
    sck: u32,
    rxd: u32,
}
pod_struct!(Sci {
    1 => smr: u32,
    2 => brr: u32 => 0..0x100,
    3 => scr: u32,
    4 => tdr: u32,
    5 => ssr: u32,
    6 => rdr: u32,
    7 => scmr: u32,
    8 => sptr: u32,
    9 => seen: u32,
    10 => phase: u32 => 0..4,
    11 => shift: u32,
    12 => left: u32 => 0..0x1000,
    13 => clock: u32,
    14 => sck: u32,
    15 => rxd: u32,
});

impl Sci {
    /// Whether the clocks fit the settings. A saved state is checked with it.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.clock < self.divider() && (self.phase == IDLE || self.left != 0)
    }

    /// State after a power-on reset, with idle lines.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            smr: 0,
            brr: 0xFF,
            scr: 0,
            tdr: 0xFF,
            ssr: TDRE | TEND,
            rdr: 0,
            scmr: 0,
            sptr: 0,
            seen: 0,
            phase: IDLE,
            shift: 0,
            left: 0,
            clock: 0,
            sck: 1,
            rxd: 1,
        }
    }

    /// Either kind of reset. The input pins keep their level.
    pub const fn reset(&mut self) {
        self.standby();
        self.sptr = 0;
    }

    /// The chip enters standby, or STBCR stops the clock of the port.
    pub const fn standby(&mut self) {
        let (sptr, sck, rxd) = (self.sptr, self.sck, self.rxd);
        *self = Self::new();
        self.sptr = sptr;
        self.sck = sck;
        self.rxd = rxd;
    }

    /// The value at a P4 address, without the effect of a read; `None` when
    /// there is no register.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)] // Registers hold eight bits.
    pub const fn peek(&self, address: u32) -> Option<u8> {
        Some(match address {
            SCSMR1 => self.smr,
            SCBRR1 => self.brr,
            SCSCR1 => self.scr,
            SCTDR1 => self.tdr,
            SCSSR1 => self.ssr,
            SCRDR1 => self.rdr,
            SCSCMR1 => self.scmr,
            SCSPTR1 => self.sptr & 0x8A | (self.sck_level() as u32) << 2 | self.rxd,
            _ => return None,
        } as u8)
    }

    /// The program's read of a register: a flag read as one can be cleared.
    pub const fn read(&mut self, address: u32) -> Option<u8> {
        if address == SCSSR1 {
            self.seen |= self.ssr & FLAGS;
        }
        self.peek(address)
    }

    /// Writes a register at its P4 address. False when there is none.
    pub const fn write(&mut self, address: u32, value: u8) -> bool {
        let value = value as u32;
        match address {
            SCSMR1 => self.smr = value,
            SCBRR1 => self.brr = value,
            SCSCR1 => {
                self.scr = value;
                if value & SCR_TE == 0 {
                    self.phase = IDLE;
                    self.ssr |= TDRE | TEND;
                }
            }
            SCTDR1 => self.tdr = value,
            SCSSR1 => {
                self.ssr = self.ssr & !MPBT | value & MPBT;
                self.clear(FLAGS & !value & self.seen);
            }
            SCSCMR1 => self.scmr = value & SCMR_WRITABLE,
            SCSPTR1 => self.sptr = value & SPTR_WRITABLE,
            SCRDR1 => {}
            _ => return false,
        }
        self.clock %= self.divider();
        self.start();
        true
    }

    /// A byte that the DMAC writes to SCTDR1.
    pub const fn dma_write(&mut self, byte: u8) {
        self.tdr = byte as u32;
        self.clear(TDRE);
        self.start();
    }

    /// A byte that the DMAC reads from SCRDR1.
    #[allow(clippy::cast_possible_truncation)] // The register has eight bits.
    pub const fn dma_read(&mut self) -> u8 {
        self.clear(RDRF);
        self.rdr as u8
    }

    const fn clear(&mut self, flags: u32) {
        self.ssr &= !flags;
        self.seen &= !flags;
        if flags & TDRE != 0 {
            self.ssr &= !TEND;
        }
        // The transmitter is held empty while it is off.
        if self.scr & SCR_TE == 0 {
            self.ssr |= TDRE | TEND;
        }
    }

    /// Starts a waiting byte on a free line.
    const fn start(&mut self) {
        if self.phase == IDLE && self.take() {
            self.enter_body();
        }
    }

    /// Moves the waiting byte to the shift register. False without one.
    const fn take(&mut self) -> bool {
        let blocked = self.clocked() && self.ssr & ERRORS != 0;
        if self.scr & SCR_TE == 0 || self.ssr & TDRE != 0 || blocked {
            return false;
        }
        self.shift = self.tdr;
        self.ssr |= TDRE;
        true
    }

    const fn enter_body(&mut self) {
        self.phase = BODY;
        self.left = self.body_bits() * self.base();
    }

    /// True in clocked mode.
    const fn clocked(&self) -> bool {
        self.smr & SMR_CA != 0
    }

    const fn multiprocessor(&self) -> bool {
        !self.clocked() && self.smr & SMR_MP != 0
    }

    /// True when frames carry a parity bit.
    const fn parity(&self) -> bool {
        !self.clocked() && self.smr & (SMR_MP | SMR_PE) == SMR_PE
    }

    const fn data_mask(&self) -> u32 {
        if !self.clocked() && self.smr & SMR_CHR != 0 {
            0x7F
        } else {
            0xFF
        }
    }

    /// Bits before the port looks for the next byte.
    const fn body_bits(&self) -> u32 {
        if self.clocked() {
            return 7;
        }
        let extra = self.parity() || self.multiprocessor();
        1 + self.data_mask().count_ones() + extra as u32
    }

    /// The bits after that.
    const fn end_bits(&self) -> u32 {
        if self.clocked() || self.smr & SMR_STOP == 0 {
            1
        } else {
            2
        }
    }

    /// Base clocks in a bit; an external clock is the base clock.
    const fn base(&self) -> u32 {
        if self.clocked() { 1 } else { 16 }
    }

    /// Peripheral clocks in a base clock.
    const fn divider(&self) -> u32 {
        let first = if self.clocked() { 4 } else { 2 };
        (first << (2 * (self.smr & 3))) * (self.brr + 1)
    }

    /// Peripheral clocks in a frame, or `None` with the external clock.
    #[must_use]
    pub const fn frame_clocks(&self) -> Option<u32> {
        if self.scr & SCR_CKE1 != 0 {
            return None;
        }
        Some((self.body_bits() + self.end_bits()) * self.base() * self.divider())
    }

    /// Advances by `clocks` peripheral clocks and hands each byte sent, with
    /// its multiprocessor bit, to `sent`. Does nothing while the external clock
    /// is selected.
    pub fn advance(&mut self, clocks: u32, sent: impl FnMut(u8, bool)) {
        if self.scr & SCR_CKE1 != 0 {
            return;
        }
        let divider = self.divider();
        let rest = clocks % divider + self.clock;
        self.clock = rest % divider;
        self.run(clocks / divider + rest / divider, sent);
    }

    /// Advances by `clocks` pulses of the SCK pin: 16 to a bit, or one in
    /// clocked mode. Does nothing while the internal clock is selected.
    pub fn external_clock(&mut self, clocks: u32, sent: impl FnMut(u8, bool)) {
        if self.scr & SCR_CKE1 != 0 {
            self.run(clocks, sent);
        }
    }

    /// Peripheral clocks until the transmitter changes a flag or sends a byte,
    /// or `None` when it is idle or on the external clock.
    #[must_use]
    pub const fn clocks_to_event(&self) -> Option<u32> {
        if self.scr & SCR_CKE1 != 0 || self.phase == IDLE {
            return None;
        }
        Some(self.left * self.divider() - self.clock)
    }

    fn run(&mut self, mut clocks: u32, mut sent: impl FnMut(u8, bool)) {
        while self.phase != IDLE && clocks != 0 {
            let passed = self.left.min(clocks);
            clocks -= passed;
            self.left -= passed;
            if self.left == 0 {
                self.end_phase(&mut sent);
            }
        }
    }

    /// The body or the end of a frame is over.
    #[allow(clippy::cast_possible_truncation)] // The register has eight bits.
    fn end_phase(&mut self, sent: &mut impl FnMut(u8, bool)) {
        match self.phase {
            BODY => {
                let mark = self.multiprocessor() && self.ssr & MPBT != 0;
                sent((self.shift & self.data_mask()) as u8, mark);
                self.left = self.end_bits() * self.base();
                if self.take() {
                    self.phase = END_LOADED;
                } else {
                    self.phase = END;
                    self.ssr |= TEND;
                }
            }
            END_LOADED => self.enter_body(),
            _ => {
                self.phase = IDLE;
                self.start();
            }
        }
    }

    /// A byte from the peer, at the end of its frame, with its multiprocessor
    /// bit. Errors that the selected format cannot have are ignored. False when
    /// the byte is lost.
    pub fn receive(&mut self, byte: u8, errors: LineErrors, mark: bool) -> bool {
        if self.scr & SCR_RE == 0 || self.ssr & ERRORS != 0 {
            return false;
        }
        if mark && self.multiprocessor() {
            self.scr &= !SCR_MPIE;
        }
        let mut flags = 0;
        if errors.framing && !self.clocked() {
            flags |= FER;
        }
        if errors.parity && self.parity() {
            flags |= PER;
        }
        let overrun = self.ssr & RDRF != 0;
        if overrun {
            flags |= ORER;
        } else {
            self.rdr = u32::from(byte) & self.data_mask();
        }
        if flags == 0 {
            self.ssr |= RDRF;
        } else if !(self.multiprocessor() && self.scr & SCR_MPIE != 0) {
            self.ssr |= flags;
        }
        !overrun
    }

    /// Sets the level of the SCK pin as the board drives it.
    pub const fn set_sck(&mut self, high: bool) {
        self.sck = high as u32;
    }

    /// Sets the level of the RxD pin that SCSPTR1 shows.
    pub const fn set_rxd(&mut self, high: bool) {
        self.rxd = high as u32;
    }

    /// Level of the SCK pin while no clock is on it.
    const fn sck_level(&self) -> bool {
        let port = !self.clocked() && self.scr & SCR_CKE == 0;
        if port && self.sptr & 0x08 != 0 {
            self.sptr & 0x04 != 0
        } else {
            self.sck != 0
        }
    }

    /// Level of the TxD pin between frames. Low is a break.
    #[must_use]
    pub const fn txd(&self) -> bool {
        self.scr & SCR_TE != 0 || self.sptr & 3 != 2
    }

    /// Drives the four request lines of the interrupt controller.
    pub fn drive(&self, intc: &mut Intc) {
        let receive = self.scr & SCR_RIE != 0;
        for (source, enabled, flags) in [
            (Interrupt::SciEri, receive, ERRORS),
            (
                Interrupt::SciRxi,
                receive && self.sptr & SPTR_EIO == 0,
                RDRF,
            ),
            (Interrupt::SciTxi, self.scr & SCR_TIE != 0, TDRE),
            (Interrupt::SciTei, self.scr & SCR_TEIE != 0, TEND),
        ] {
            intc.set_source(source, enabled && self.ssr & flags != 0);
        }
    }

    /// Drives the two request lines of the DMA controller.
    pub const fn drive_dma(&self, dmac: &mut Dmac) {
        dmac.set_request(Module::SciTransmit, self.ssr & TDRE != 0);
        dmac.set_request(Module::SciReceive, self.ssr & RDRF != 0);
    }
}

impl Default for Sci {
    fn default() -> Self {
        Self::new()
    }
}
