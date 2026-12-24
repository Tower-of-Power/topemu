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
//! 4. Each audio channel follows the state diagram of the manual, see
//!    [`audio`]. The requests go to Alice once in every line, and each
//!    channel has a fixed slot of the line for its word. (Official \[1]
//!    chapter 5.)
//! 5. Volume is 0 to 64; a value with bit 6 set plays at 64. A period of
//!    0 counts as 65536. Periods below about 124 colour clocks outrun
//!    the one DMA slot per line. (Official \[1] chapter 5.)
//! 6. Channels 0 and 3 feed the left output, 1 and 2 the right. With an
//!    attach bit set in `ADKCON`, a channel modulates the volume or the
//!    period of the next channel instead of being heard. Channel 3 has no
//!    next one and is only silent. (Official \[1].)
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
//! 10. The volume is a pulse width: the sample is on for as many of 64
//!     colour clocks as the volume says. The output here is the mean of
//!     such a period, sample times volume. The carrier at 55 kHz is not
//!     modelled. The table of the manual in decibels is the same line.
//!     (Official \[1] table 5-9; single source \[4] `audio.cpp:2354-2380` for
//!     the pulse.)
//! 11. The switchable low-pass filter of the computers has no source for this
//!     console and is not applied (`U-4906`).
//! 12. An interrupt of an audio channel or of the serial port shows in
//!     `INTREQ` one colour clock after its cause. (Consensus \[4]\[5] for
//!     audio. For the serial port this is a choice, `U-4991`.)
//! 13. [`serial`] and [`disk`] have the quirks of the two ports. The console
//!     has no drive; the serial lines are on the auxiliary connector.
//!
//! # Known unknowns
//!
//! - `U-4903`: which request bit the Akiko interrupt uses (file comes
//!   with the Akiko crate).
//! - `U-4906`: output filter and CD audio mixing on the console board.
//! - `U-4966`: charge times of the pot pins and the counter of a pin that
//!   is an output.
//! - `U-4990`: small points of the audio timing.
//! - `U-4991`: the time of the serial interrupts, and serial words without a
//!   proper stop bit.
//! - `U-4992`: the read line of a disk controller without a drive.
//!
//! # References
//!
//! - \[1] Commodore-Amiga, *Amiga Hardware Reference Manual*, 3rd
//!   edition: chapters 5, 7 and 8, appendices A and B.
//! - \[2] Wikipedia, "Amiga Advanced Graphics Architecture".
//! - \[3] Commodore, `lowlevel.library` documentation on the Amiga
//!   Developer CD 2.1.
//! - \[4] `WinUAE`: `custom.cpp:3363-3480` and `cia.cpp:300-333` (interrupt
//!   delay and pins), `inputdevice.cpp:3880-3950` and
//!   `inputdevice.cpp:4496-4540` (pot pins), `audio.cpp:1429-2060` and
//!   `audio.cpp:2354-2670` (audio), `serial.cpp:554-930`,
//!   `disk.cpp:4320-4440`, `disk.cpp:4599-4630` and `disk.cpp:4850-4880`.
//! - \[5] vAmiga, `Core/Components/Paula`: `StateMachine*.cpp`, `UART*.cpp`
//!   and `DiskController*.cpp`.
//! - \[6] Keith, "From flux to filenames: 335 ms inside Paula",
//!   techtravels.org, 2026-08-17: capture of the pins of Paula in a PAL A500.
//!
//! The revisions of \[4] and \[5] are pinned in
//! `docs/research/cd32/references.md`. They were read for the behaviour
//! above, which is described and implemented in our own words.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::pod_struct;

use audio::{Attach, AudioChannel, Control, Outcome};
use disk::{Disk, DiskWord};
use serial::Serial;

pub mod audio;
pub mod disk;
pub mod pot;
pub mod serial;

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

/// `ADKCON`: attach channel 0 to the volume of the next; channels 1 to 3
/// follow.
pub const ADK_ATTACH_VOLUME: u16 = 0x0001;
/// `ADKCON`: attach channel 0 to the period of the next; channels 1 to 3
/// follow.
pub const ADK_ATTACH_PERIOD: u16 = 0x0010;
/// `ADKCON`: 2 microseconds for a bit of the disk.
pub const ADK_FAST: u16 = 0x0100;
/// `ADKCON`: a disk read waits for the sync word.
pub const ADK_WORDSYNC: u16 = 0x0400;
/// `ADKCON`: hold the serial output low.
pub const ADK_UARTBRK: u16 = 0x0800;

/// `DMACON`: disk DMA. Bits 0 to 3 are the audio channels.
pub const DMA_DISK: u16 = 0x0010;

/// Audio words requested from Alice, one bit per channel.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AudioRequests {
    /// The channel wants a word.
    pub words: u8,
    /// After this word the pointer of the channel goes back to the start of
    /// the block. Always with a bit in `words`.
    pub restarts: u8,
}

/// The state of the chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PaulaState {
    /// `INTENA`, 15 bits.
    pub intena: u16,
    /// `INTREQ`, 14 request bits.
    pub intreq: u16,
    /// Requests that show in `INTREQ` after the next colour clock.
    raised: u16,
    /// `ADKCON`, 15 bits.
    pub adkcon: u16,
    /// The low five bits of `DMACON`, zero while the master enable is off.
    dmacon: u16,
    /// The pot pins and counters.
    pub pot: pot::Pots,
    /// The serial port.
    pub serial: Serial,
    /// The disk controller.
    pub disk: Disk,
    /// The four audio channels.
    pub audio: [AudioChannel; 4],
}

pod_struct!(PaulaState {
    1 => intena: u16 => 0..0x8000,
    2 => intreq: u16 => 0..0x4000,
    3 => raised: u16 => 0..0x4000,
    4 => adkcon: u16 => 0..0x8000,
    5 => dmacon: u16 => 0..0x20,
    6 => pot: pot::Pots,
    7 => serial: Serial,
    8 => disk: Disk,
    9 => audio: [AudioChannel; 4],
});

impl PaulaState {
    /// State after reset: every register cleared, channels idle.
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            intena: 0,
            intreq: 0,
            raised: 0,
            adkcon: 0,
            dmacon: 0,
            pot: pot::Pots::reset(),
            serial: Serial::reset(),
            disk: Disk::reset(),
            audio: [AudioChannel::IDLE; 4],
        }
    }

    /// A write to `INTENA`.
    pub const fn write_intena(&mut self, value: u16) {
        self.intena = set_clear(self.intena, value);
    }

    /// A write to `INTREQ`. Bit 14 has no request and is not stored.
    pub const fn write_intreq(&mut self, value: u16) {
        self.intreq = set_clear(self.intreq, value) & 0x3FFF;
        if self.intreq & INT_RBF == 0 {
            self.serial.overrun = false;
        }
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

    /// The effective DMA enables: the low five bits of `DMACON`, or zero
    /// while the master enable is off. Call it at each change.
    pub fn set_dma(&mut self, enables: u16) {
        self.dmacon = enables & 0x1F;
        for index in 0..4 {
            let control = self.control(index);
            let outcome = self.audio[index].dma_changed(control);
            self.apply(index, outcome);
        }
    }

    /// A write to `AUDxDAT` of channel `index`, by Alice or the processor.
    pub fn write_audio_data(&mut self, index: usize, value: u16) {
        let index = index & 3;
        let control = self.control(index);
        let outcome = self.audio[index].write_data(value, control);
        self.apply(index, outcome);
    }

    /// Takes the requests of the audio channels. Alice asks for them once in
    /// every line (quirk 4).
    pub fn take_audio_requests(&mut self) -> AudioRequests {
        let mut requests = AudioRequests::default();
        for (index, channel) in self.audio.iter_mut().enumerate() {
            requests.words |= u8::from(channel.request) << index;
            requests.restarts |= u8::from(channel.restart) << index;
            channel.request = false;
            channel.restart = false;
        }
        requests
    }

    /// Left and right output, -16384 to 16256 (quirks 6, 10 and 11).
    #[must_use]
    pub fn output(&self) -> [i16; 2] {
        let sample = |index: usize| {
            if self.adkcon & ((ADK_ATTACH_VOLUME | ADK_ATTACH_PERIOD) << index) == 0 {
                self.audio[index].sample()
            } else {
                0
            }
        };
        [sample(0) + sample(3), sample(1) + sample(2)]
    }

    /// A write to `SERDAT`.
    pub const fn write_serdat(&mut self, value: u16) {
        if self.serial.write_data(value) {
            self.raised |= INT_TBE;
        }
    }

    /// `SERDATR`.
    #[must_use]
    pub const fn serdatr(&self) -> u16 {
        self.serial.read(self.intreq & INT_RBF != 0)
    }

    /// The level on the serial output.
    #[must_use]
    pub const fn serial_output(&self) -> bool {
        self.serial.transmit_pin() && self.adkcon & ADK_UARTBRK == 0
    }

    /// A write to `DSKLEN`.
    pub const fn write_dsklen(&mut self, value: u16) {
        if self
            .disk
            .write_length(value, self.adkcon & ADK_WORDSYNC != 0)
        {
            self.request(INT_DSKBLK);
        }
    }

    /// A write to `DSKSYNC`.
    pub const fn write_dsksync(&mut self, value: u16) {
        if self.disk.write_sync(value) {
            self.request(INT_DSKSYN);
        }
    }

    /// Reads `DSKBYTR`.
    pub const fn read_dskbytr(&mut self) -> u16 {
        self.disk.read_byte(self.dmacon & DMA_DISK != 0)
    }

    /// The disk slots that Paula wants in this line, bit 0 for the first of
    /// the three. Alice samples it with the audio requests and calls
    /// [`Self::take_disk_word`] in each slot it grants. It changes nothing.
    #[must_use]
    pub const fn disk_slots_wanted(&self) -> u8 {
        if self.dmacon & DMA_DISK == 0 {
            return 0;
        }
        self.disk.slots_wanted()
    }

    /// The word Alice moves for the disk in one of its three slots of a
    /// line, if there is one.
    pub fn take_disk_word(&mut self) -> Option<DiskWord> {
        if self.dmacon & DMA_DISK == 0 {
            return None;
        }
        let (word, last) = self.disk.take_word()?;
        if last {
            self.request(INT_DSKBLK);
        }
        Some(word)
    }

    /// Runs the audio channels and the serial port for at most `clocks`
    /// colour clocks, and returns how many ran. It stops after each clock in
    /// which an audio output, an audio or serial request or the serial pin
    /// can have changed. The bytes of the disk do not stop it.
    pub fn run(&mut self, clocks: u32) -> u32 {
        let step = clocks.min(self.clocks_to_event());
        if step == 0 {
            return 0;
        }
        self.intreq |= self.raised;
        self.raised = 0;
        for index in 0..4 {
            if self.audio[index].pass(step) {
                let control = self.control(index);
                let outcome = self.audio[index].period_end(control);
                self.apply(index, outcome);
            }
        }
        let events = self.serial.pass(step, self.intreq & INT_RBF != 0);
        if events.transmit_empty {
            self.raised |= INT_TBE;
        }
        if events.received {
            self.raised |= INT_RBF;
        }
        self.disk.pass(step, self.adkcon & ADK_FAST != 0);
        step
    }

    /// Colour clocks to the next event of [`Self::run`]; `u32::MAX` when none
    /// is due.
    #[must_use]
    pub fn clocks_to_event(&self) -> u32 {
        if self.raised != 0 {
            return 1;
        }
        self.audio
            .iter()
            .filter_map(AudioChannel::clocks_left)
            .chain(self.serial.clocks_left())
            .min()
            .unwrap_or(u32::MAX)
    }

    const fn control(&self, index: usize) -> Control {
        Control {
            dma: self.dmacon & (1 << index) != 0,
            pending: self.intreq & (INT_AUD0 << index) != 0,
            attach: Attach {
                volume: self.adkcon & (ADK_ATTACH_VOLUME << index) != 0,
                period: self.adkcon & (ADK_ATTACH_PERIOD << index) != 0,
            },
        }
    }

    fn apply(&mut self, index: usize, outcome: Outcome) {
        if outcome.interrupt {
            self.raised |= INT_AUD0 << index;
        }
        if let Some(next) = self.audio.get_mut(index + 1) {
            if let Some(volume) = outcome.volume {
                next.write_volume(volume);
            }
            if let Some(period) = outcome.period {
                next.period = period;
            }
        }
    }
}
