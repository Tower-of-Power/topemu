// SPDX-License-Identifier: MPL-2.0
//! Commodore 8364 "Paula": audio, interrupt control, serial port, pot
//! counters and disk controller.
//!
//! # Used in
//!
//! Commodore Amiga CD32. The part is the one the original chipset
//! machines use; AGA did not change it. (Consensus \[2].)
//!
//! # Overview
//!
//! Paula sits on the custom-chip register bus and decodes its own
//! registers. It holds four 8-bit audio channels fed by DMA or by the
//! processor, the interrupt enable and request registers with the
//! priority encoder that drives the processor's `IPL2..0`, a UART, four
//! pot counters whose pins can also be driven as outputs, and the disk
//! controller. The CD32 has no floppy drive: the disk registers answer as
//! on a board with nothing connected. Audio periods count colour clocks
//! (master crystal / 8). (Official \[1] chapters 5, 7 and 8.)
//!
//! # Register map
//!
//! Offsets from `$DFF000`; the chipset crate holds the full bus map.
//!
//! ```text
//! $002 DMACONR  (audio and disk enable bits are also latched here)
//! $010 ADKCONR  $012 POT0DAT  $014 POT1DAT  $016 POTGOR
//! $018 SERDATR  $01A DSKBYTR  $01C INTENAR  $01E INTREQR
//! $024 DSKLEN   $026 DSKDAT   $030 SERDAT   $032 SERPER   $034 POTGO
//! $07E DSKSYNC  $096 DMACON   $09A INTENA   $09C INTREQ   $09E ADKCON
//! $0A0+$10*n    AUDnLCH AUDnLCL AUDnLEN AUDnPER AUDnVOL AUDnDAT
//!
//! INTENA / INTREQ
//!   15 SET/CLR  14 INTEN (master enable; no request bit)
//!   13 EXTER  level 6     12 DSKSYN 11 RBF      level 5
//!   10-7 AUD3-AUD0 level 4
//!   6 BLIT  5 VERTB  4 COPER level 3            3 PORTS  level 2
//!   2 SOFT  1 DSKBLK 0 TBE   level 1
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. `INTENA`, `INTREQ` and `ADKCON` are set / clear registers: bit 15
//!    of the written value selects whether the other bits written as
//!    ones are set or cleared. (Official \[1].)
//! 2. A request is presented to the processor only while its enable bit
//!    and the master enable are set. The highest pending level wins.
//!    Level 7 is not generated. (Official \[1] chapter 7.) The level
//!    changes half a colour clock after a write to `INTENA` or `INTREQ`.
//!    (`WinUAE` \[4]; the machine applies the delay.)
//! 3. The two interrupt pins are levels. Clearing `PORTS` or `EXTER` while
//!    the pin is still asserted sets the request again, so software must
//!    clear the source first. (`WinUAE` \[4], which repeats the request at
//!    every write to `INTREQ`.)
//! 4. Each audio channel follows the state diagram of the manual: idle,
//!    two DMA start-up states, and the two output states for the high
//!    and the low byte of the data word. With DMA on, the channel asks
//!    Alice for one word per pair of samples, in the channel's fixed slot
//!    of the line. (Official \[1] chapter 5.)
//! 5. Volume is 0 to 64; a value with bit 6 set plays at 64. A period of
//!    0 counts as 65536. Periods below about 124 colour clocks outrun
//!    the one DMA slot per line. (Official \[1] chapter 5.)
//! 6. Channels 0 and 3 feed the left output, 1 and 2 the right. With an
//!    attach bit set in `ADKCON`, a channel modulates the volume or the
//!    period of the next channel instead of being heard. (Official
//!    \[1].)
//! 7. `POTGO` can drive each of the four pot pins as an output. A driven
//!    pin still reads the level on the wire: a button that shorts a high
//!    output to ground reads 0. The CD32 pad's shift / load line is driven
//!    this way. (Official \[1] chapter 8; the pad use is consensus \[3].)
//! 8. A pot pin carries a large capacitor and a level takes up to 300
//!    microseconds to change. (Official \[1] chapter 8.) A pin that nothing
//!    drives keeps its last level. Here a driven pin changes at once
//!    (`U-4966`).
//! 9. Writing the start bit clears the four pot counters and discharges the
//!    capacitors for 7 lines on NTSC and 8 on PAL. Each counter then counts
//!    lines until its pin reads high and holds the count. It wraps past
//!    255. (Official \[1] chapter 8 and appendix E.)
//!
//! # Known unknowns
//!
//! - `U-4903`: which request bit the Akiko interrupt uses (file comes
//!   with the Akiko crate).
//! - `U-4906`: output filter and CD audio mixing on the console board
//!   (file comes with the board crate).
//! - `U-4966`: charge times of the pot pins and the counter of a pin that
//!   is an output.
//!
//! # References
//!
//! - \[1] Commodore-Amiga, *Amiga Hardware Reference Manual*, 3rd
//!   edition: chapters 5, 7 and 8, appendices A and B.
//! - \[2] Wikipedia, "Amiga Advanced Graphics Architecture".
//! - \[3] Commodore, `lowlevel.library` documentation on the Amiga
//!   Developer CD 2.1.
//! - \[4] `WinUAE`, `custom.cpp:3363-3480` and `cia.cpp:300-333` (interrupt
//!   delay and pins), `inputdevice.cpp:3880-3950` and
//!   `inputdevice.cpp:4496-4540` (pot pins), at the revision pinned in
//!   `docs/research/cd32/references.md`.
//!
//! Research provenance: documentation; `WinUAE` was read for quirks 2, 3 and
//! 8 only.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::pod_struct;

pub mod pot;

#[cfg(test)]
mod tests;

/// Bit 15 of a set / clear register write (quirk 1).
pub const SET_CLR: u16 = 0x8000;

/// Serial transmit buffer empty.
pub const INT_TBE: u16 = 0x0001;
/// Disk block finished.
pub const INT_DSKBLK: u16 = 0x0002;
/// Software interrupt.
pub const INT_SOFT: u16 = 0x0004;
/// CIA-A and expansion (`INT2`).
pub const INT_PORTS: u16 = 0x0008;
/// Copper.
pub const INT_COPER: u16 = 0x0010;
/// Start of vertical blank.
pub const INT_VERTB: u16 = 0x0020;
/// Blitter finished.
pub const INT_BLIT: u16 = 0x0040;
/// Audio channel 0 block finished; channels 1 to 3 follow at bits 8 to
/// 10.
pub const INT_AUD0: u16 = 0x0080;
/// Serial receive buffer full.
pub const INT_RBF: u16 = 0x0800;
/// Disk sync word matched.
pub const INT_DSKSYN: u16 = 0x1000;
/// CIA-B and expansion (`INT6`).
pub const INT_EXTER: u16 = 0x2000;
/// Master interrupt enable (`INTENA` only).
pub const INT_INTEN: u16 = 0x4000;

/// Applies a set / clear write to a 15-bit register (quirk 1).
#[must_use]
pub const fn set_clear(current: u16, value: u16) -> u16 {
    let bits = value & !SET_CLR;
    if value & SET_CLR == 0 {
        current & !bits
    } else {
        current | bits
    }
}

/// The interrupt level Paula presents for the given enable and request
/// registers: 0 for none, otherwise 1 to 6 (quirk 2).
#[must_use]
pub const fn interrupt_level(intena: u16, intreq: u16) -> u8 {
    if intena & INT_INTEN == 0 {
        return 0;
    }
    let active = intena & intreq & 0x3FFF;
    if active & INT_EXTER != 0 {
        6
    } else if active & (INT_DSKSYN | INT_RBF) != 0 {
        5
    } else if active & 0x0780 != 0 {
        4
    } else if active & (INT_BLIT | INT_VERTB | INT_COPER) != 0 {
        3
    } else if active & INT_PORTS != 0 {
        2
    } else if active != 0 {
        1
    } else {
        0
    }
}

/// State of one audio channel, with the state codes of the manual's
/// audio state diagram (quirk 4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioPhase {
    /// `000`: idle.
    Idle,
    /// `001`: DMA was enabled; the first word has been requested.
    DmaFirstRequest,
    /// `101`: waiting for the first word to arrive.
    DmaFirstWord,
    /// `010`: the high byte of the data word is being output.
    HighByte,
    /// `011`: the low byte of the data word is being output.
    LowByte,
}

impl AudioPhase {
    /// The three-bit state code.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Idle => 0b000,
            Self::DmaFirstRequest => 0b001,
            Self::DmaFirstWord => 0b101,
            Self::HighByte => 0b010,
            Self::LowByte => 0b011,
        }
    }

    /// The state for a code, or `None` for a code the diagram does not
    /// use.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0b000 => Some(Self::Idle),
            0b001 => Some(Self::DmaFirstRequest),
            0b101 => Some(Self::DmaFirstWord),
            0b010 => Some(Self::HighByte),
            0b011 => Some(Self::LowByte),
            _ => None,
        }
    }
}

/// Registers and counters of one audio channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioChannel {
    /// `AUDxLEN`: block length in words.
    pub length: u16,
    /// `AUDxPER`: period in colour clocks.
    pub period: u16,
    /// `AUDxVOL`: the seven bits written.
    pub volume: u8,
    /// `AUDxDAT`: the data word being played.
    pub data: u16,
    /// Words left in the block.
    pub length_counter: u16,
    /// Colour clocks left of the current sample.
    pub period_counter: u16,
    /// [`AudioPhase::code`] of the channel.
    pub phase: u8,
    /// The sample byte on the output.
    pub output: u8,
    /// A DMA word request is pending for Alice.
    pub request: bool,
}

pod_struct!(AudioChannel {
    1 => length: u16,
    2 => period: u16,
    3 => volume: u8 => 0..0x80,
    4 => data: u16,
    5 => length_counter: u16,
    6 => period_counter: u16,
    7 => phase: u8 => 0..6,
    8 => output: u8,
    9 => request: bool,
});

impl AudioChannel {
    /// An idle channel with cleared registers.
    #[must_use]
    pub const fn idle() -> Self {
        Self {
            length: 0,
            period: 0,
            volume: 0,
            data: 0,
            length_counter: 0,
            period_counter: 0,
            phase: 0,
            output: 0,
            request: false,
        }
    }

    /// The effective volume, 0 to 64 (quirk 5).
    #[must_use]
    pub const fn effective_volume(&self) -> u8 {
        if self.volume & 0x40 == 0 {
            self.volume & 0x3F
        } else {
            64
        }
    }
}

/// Registers of the chip outside the audio channels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PaulaState {
    /// `INTENA`, 15 bits.
    pub intena: u16,
    /// `INTREQ`, 14 request bits.
    pub intreq: u16,
    /// `ADKCON`, 15 bits.
    pub adkcon: u16,
    /// The pot pins and counters.
    pub pot: pot::Pots,
    /// `SERPER`.
    pub serper: u16,
    /// `SERDAT`: the transmit holding register.
    pub serdat: u16,
    /// The receive buffer and status bits of `SERDATR`.
    pub serdatr: u16,
    /// `DSKLEN`.
    pub dsklen: u16,
    /// `DSKSYNC`.
    pub dsksync: u16,
    /// The four audio channels.
    pub audio: [AudioChannel; 4],
}

pod_struct!(PaulaState {
    1 => intena: u16 => 0..0x8000,
    2 => intreq: u16 => 0..0x4000,
    3 => adkcon: u16 => 0..0x8000,
    4 => pot: pot::Pots,
    5 => serper: u16,
    6 => serdat: u16,
    7 => serdatr: u16,
    8 => dsklen: u16,
    9 => dsksync: u16,
    10 => audio: [AudioChannel; 4],
});

impl PaulaState {
    /// State after reset: every register cleared, channels idle.
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            intena: 0,
            intreq: 0,
            adkcon: 0,
            pot: pot::Pots::reset(),
            serper: 0,
            serdat: 0,
            serdatr: 0,
            dsklen: 0,
            dsksync: 0,
            audio: [AudioChannel::idle(); 4],
        }
    }

    /// A write to `INTENA`.
    pub const fn write_intena(&mut self, value: u16) {
        self.intena = set_clear(self.intena, value);
    }

    /// A write to `INTREQ`. Bit 14 has no request and is not stored.
    pub const fn write_intreq(&mut self, value: u16) {
        self.intreq = set_clear(self.intreq, value) & 0x3FFF;
    }

    /// Requests raised by hardware: the bits of `sources` are set.
    pub const fn request(&mut self, sources: u16) {
        self.intreq |= sources & 0x3FFF;
    }

    /// Applies the interrupt pins, `ports` for `INT2` and `exter` for
    /// `INT6`, true when asserted. Call it when a pin becomes asserted and
    /// after every write to `INTREQ` (quirk 3).
    pub const fn sample_pins(&mut self, ports: bool, exter: bool) {
        if ports {
            self.request(INT_PORTS);
        }
        if exter {
            self.request(INT_EXTER);
        }
    }

    /// A write to `ADKCON`.
    pub const fn write_adkcon(&mut self, value: u16) {
        self.adkcon = set_clear(self.adkcon, value);
    }

    /// The level presented on `IPL2..0`, 0 to 6.
    #[must_use]
    pub const fn interrupt_level(&self) -> u8 {
        interrupt_level(self.intena, self.intreq)
    }
}
