// SPDX-License-Identifier: MPL-2.0
//! Texas Instruments TMS5220C speech synthesizer (also TSP5220C).
//!
//! **Used in**: Atari System 2 (*Paperboy*, *720 Degrees*, *APB*), and many
//! other arcade boards and computers of the 1980s.
//!
//! # Overview
//!
//! A model of the human voice in a 28-pin chip. A pulse train (voiced
//! sounds) or noise (unvoiced sounds) passes through a lattice filter with
//! ten stages, and the filter coefficients change 40 times a second. Speech
//! is a stream of *frames* of 4 to 50 bits, each with a loudness, a pitch and
//! the coefficients, all as indexes in a ROM inside the chip. The stream
//! comes from a speech ROM with its own bus or from the processor, through a
//! FIFO of 16 bytes. \[1] \[2] \[3]
//!
//! # Connection
//!
//! | Pins | Function |
//! | --- | --- |
//! | D0..D7 | data; D0 is the **most** significant bit, [`Tms5220::set_data`] takes an ordinary byte |
//! | /WS | write strobe, [`Tms5220::set_write_strobe`] |
//! | /READY | low when the chip can end the bus cycle, [`Tms5220::is_ready`] |
//! | OSC | clock; 640 kHz gives the nominal 8,000 samples a second |
//! | SPK | audio, a current from an 8-bit converter, [`Tms5220::output`] |
//! | /RS, /INT | not modelled: no board here reads the chip |
//! | M0, M1, ROMCLK, ADD1..8 | speech ROM; not modelled: no board here has one |
//!
//! # Time
//!
//! One sample is 80 clocks. 25 samples are an interpolation *period* and 8
//! periods a frame, 200 samples. Inside a period, every other sample moves
//! one of the twelve parameters towards its target: loudness, pitch, K1 to
//! K10. \[1] 1060-1095, \[3] (consensus)
//!
//! # Commands
//!
//! Outside Speak External, a byte written is a command. Bits 6-4 choose:
//!
//! | Bits | Command |
//! | --- | --- |
//! | 0, 2 | set the frame rate (TMS5220C only): bits 1-0 drop 0, 2, 4 or 6 periods of each frame; bit 2 puts two such bits at the start of each frame instead |
//! | 1, 3, 4 | read a byte, branch, load an address: speech ROM only |
//! | 5 | speak from the speech ROM |
//! | 6 | Speak External: the bytes that follow are speech |
//! | 7 | reset |
//!
//! # Frames
//!
//! Bytes are used from bit 0 up, and fields from their top bit down.
//!
//! | Field | Bits | |
//! | --- | --- | --- |
//! | energy | 4 | 0: a silent frame ends here; 15: stop |
//! | repeat | 1 | keep the coefficients; the frame ends after the pitch |
//! | pitch | 6 | 0: unvoiced; the frame ends after K4 |
//! | K1..K10 | 5, 5, 4, 4, 4, 4, 4, 3, 3, 3 | |
//!
//! # Behaviour and quirks
//!
//! 1. A write makes READY inactive at once. The byte is taken 16 clocks
//!    later, if /WS is still low, and READY returns. With a full FIFO the
//!    chip tries again every 16 clocks. \[1] 1812-1866, 1918-1968
//!    (single-source; a command may take longer, see the unknowns).
//! 2. Speak External clears the FIFO. Speech starts when the FIFO goes from
//!    eight bytes to nine. \[1] 672-725, \[4] (official). The edge is enough,
//!    also during the fade of quirk 4: the speech then goes on, and the chip
//!    stays in Speak External. \[1] 688-701 (single-source, from the circuit)
//! 3. An empty FIFO during Speak External ends the speech like a stop
//!    frame. \[1] 775-792, \[4] (official). A field that runs past the end of
//!    the FIFO is read to its last bit: the missing bits are zeros, and they
//!    still move the bit counter. \[1] 836-855, 1574-1584 (single-source)
//! 4. After the last frame the parameters still fade for the rest of that
//!    frame. Only then does the chip leave Speak External and take commands
//!    again. \[1] 792-822 (single-source)
//! 5. Between a voiced and an unvoiced frame, and from silence to sound, the
//!    parameters do not glide: they keep their value until the last period
//!    and then jump. The pulse also starts over. K5 to K10 do not keep their
//!    value when quirk 6 clears them. \[1] 1004-1017, 1165-1176
//!    (single-source, by measurement there)
//! 6. An unvoiced frame sets K5 to K10 to zero. \[1] 1561-1650 (consensus).
//!    Each goes to zero at its first turn in the frame, also while quirk 5
//!    holds the other parameters. \[1] 1083 (single-source)
//! 7. Products keep 15 bits of the running sum, and the sum wraps. \[1]
//!    1276-1300 (single-source)
//! 8. The converter has 8 bits and clips: the filter gives 14, the two below
//!    the sign are overflow and the lowest four are lost. \[1] 1237-1271, \[3]
//! 9. A ROM command during speech waits for its end and blocks the next
//!    write. \[1] 1393-1480 (single-source)
//! 10. Without a speech ROM the input floats high, so Speak reads the stop
//!     code. \[1] 865-870 (inferred there)
//!
//! # Known unknowns
//!
//! - How long each command keeps READY inactive, and when the first frame
//!   starts after the ninth byte:
//!   [U-6550](../../../docs/unknowns/U-6550-tms5220-handshake.md). Here it is
//!   16 clocks for all, and the next multiple of 200 samples.
//!
//! # References
//!
//! - \[1] MAME 0.284, commit `7b4d4c14e943847628522d5b9ea053600ac4faf1`,
//!   `src/devices/sound/tms5220.cpp`. Read for behaviour; no code copied.
//! - \[2] Same commit, `src/devices/sound/tms5110r.hxx` 104-330 and 605-631:
//!   the ROM contents, which its authors checked against photographs of the
//!   die of a TMS5220C.
//! - \[3] US patents 4,209,844 (lattice filter) and 4,331,836 (synthesizer),
//!   as cited by \[1].
//! - \[4] TMS5220 data manual, as quoted by \[1] 735-752.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

#[cfg(test)]
extern crate std;

mod tables;
#[cfg(test)]
mod tests;
mod voice;

use top_state::{Pod, StateError};

/// Clocks in one sample.
const SAMPLE: u8 = 80;
/// Clocks from a strobe to the moment the chip looks at it.
const HANDSHAKE: u8 = 16;
const FIFO: u8 = 16;
/// The last sample of a period.
const LAST_SLOT: u8 = 24;
/// What the converter gives while the chip is silent.
const SILENCE: i16 = -1;

/// The chip.
#[allow(
    clippy::struct_excessive_bools,
    reason = "each one is a latch of the chip"
)]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct Tms5220 {
    #[id(1)]
    fifo: [u8; 16],
    #[id(2)]
    fifo_head: u8,
    #[id(3)]
    fifo_count: u8,
    /// Bits used of the byte at the head.
    #[id(4)]
    fifo_bit: u8,
    /// The data pins.
    #[id(5)]
    data: u8,
    #[id(6)]
    write_low: bool,
    #[id(7)]
    ready: bool,
    /// Clocks until the chip looks at the strobe, or 0.
    #[id(8)]
    handshake: u8,
    /// A byte waits behind a command that waits.
    #[id(9)]
    byte_waits: bool,
    #[id(10)]
    command_waits: bool,
    /// Bytes are speech, not commands.
    #[id(11)]
    external: bool,
    /// Speech was asked for and has not met its end.
    #[id(12)]
    speak: bool,
    /// The next frame has speech.
    #[id(13)]
    talk: bool,
    /// This frame has speech.
    #[id(14)]
    talking: bool,
    /// Clocks gone of the sample in progress.
    #[id(15)]
    clock: u8,
    /// Sample in the period, 0 to 24.
    #[id(16)]
    slot: u8,
    #[id(17)]
    period: u8,
    #[id(18)]
    rate: u8,
    /// The frame that is the target.
    #[id(19)]
    energy_index: u8,
    #[id(20)]
    pitch_index: u8,
    #[id(21)]
    k_index: [u8; 10],
    /// The frame before it.
    #[id(22)]
    was_silent: bool,
    #[id(23)]
    was_unvoiced: bool,
    /// Parameters wait for the last period.
    #[id(24)]
    hold: bool,
    /// Loudness, pitch and K1 to K4 are forced to zero.
    #[id(25)]
    zero_low: bool,
    /// K5 to K10 are forced to zero.
    #[id(26)]
    zero_high: bool,
    #[id(27)]
    pulse_reset: bool,
    #[id(28)]
    energy: i16,
    /// The filter uses the loudness of the sample before.
    #[id(29)]
    filter_energy: i16,
    #[id(30)]
    pitch: i16,
    #[id(31)]
    k: [i16; 10],
    /// Samples since the last pulse.
    #[id(32)]
    pulse: u8,
    #[id(33)]
    noise: u16,
    /// Delay elements of the filter.
    #[id(34)]
    delay: [i16; 10],
    #[id(35)]
    output: i16,
}

impl Default for Tms5220 {
    fn default() -> Self {
        Self::new()
    }
}

impl Tms5220 {
    /// Tag of the chip's state in every machine that has one. The layout is
    /// registered in `schemas/top-tms5220.lock`.
    pub const CHUNK: [u8; 4] = *b"T522";
    pub const VERSION: u16 = 1;

    /// The chip after power-up, with /WS high.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            fifo: [0; 16],
            fifo_head: 0,
            fifo_count: 0,
            fifo_bit: 0,
            data: 0,
            write_low: false,
            ready: true,
            handshake: 0,
            byte_waits: false,
            command_waits: false,
            external: false,
            speak: false,
            talk: false,
            talking: false,
            clock: 0,
            slot: 0,
            period: 0,
            rate: 0,
            energy_index: 0,
            pitch_index: 0,
            k_index: [0; 10],
            was_silent: true,
            was_unvoiced: true,
            hold: true,
            zero_low: false,
            zero_high: false,
            pulse_reset: false,
            energy: 0,
            filter_energy: 0,
            pitch: 0,
            k: [0; 10],
            pulse: 0,
            noise: voice::NOISE_SEED,
            delay: [0; 10],
            output: SILENCE,
        }
    }

    /// The READY output: whether the chip has finished with the bus.
    #[inline]
    #[must_use]
    pub const fn is_ready(&self) -> bool {
        self.ready
    }

    /// The level of the audio output, over the whole range of the type. It
    /// changes every 80 clocks.
    #[inline]
    #[must_use]
    pub const fn output(&self) -> i16 {
        self.output
    }

    /// The status byte: bit 7 talking, bit 6 FIFO with eight bytes or fewer,
    /// bit 5 FIFO empty. For a debugger, because /RS is not modelled.
    #[must_use]
    pub fn status(&self) -> u8 {
        u8::from(self.speak || self.talking) << 7
            | u8::from(self.fifo_count <= FIFO / 2) << 6
            | u8::from(self.fifo_count == 0) << 5
    }

    /// Drives the data pins.
    #[inline]
    pub fn set_data(&mut self, data: u8) {
        self.data = data;
    }

    /// Drives /WS.
    #[inline]
    pub fn set_write_strobe(&mut self, low: bool) {
        if low && !self.write_low {
            self.ready = false;
            self.handshake = HANDSHAKE;
        }
        self.write_low = low;
    }

    /// Lets time pass.
    #[inline]
    pub fn advance(&mut self, mut clocks: u32) {
        while clocks != 0 {
            let mut step = SAMPLE - self.clock;
            if self.handshake != 0 {
                step = step.min(self.handshake);
            }
            if u32::from(step) > clocks {
                step = clocks.to_le_bytes()[0];
            }
            clocks -= u32::from(step);
            self.clock += step;
            if self.handshake != 0 {
                self.handshake -= step;
                if self.handshake == 0 {
                    self.end_handshake();
                }
            }
            if self.clock == SAMPLE {
                self.clock = 0;
                self.sample();
            }
        }
    }

    fn end_handshake(&mut self) {
        if !self.write_low {
            self.ready = true;
        } else if self.external && self.fifo_count == FIFO {
            self.handshake = HANDSHAKE;
        } else if self.command_waits {
            self.byte_waits = true;
        } else {
            self.ready = true;
            if self.external {
                self.push(self.data);
            } else {
                self.execute(self.data);
            }
        }
    }

    fn push(&mut self, data: u8) {
        self.fifo[usize::from((self.fifo_head + self.fifo_count) % FIFO)] = data;
        self.fifo_count += 1;
        if self.fifo_count == FIFO / 2 + 1 && !self.speak {
            self.start();
        }
    }

    fn execute(&mut self, command: u8) {
        match command >> 4 & 7 {
            0 | 2 => self.rate = command & 0x0f,
            1 | 3 | 4 => self.command_waits = self.speak || self.talking,
            5 => {
                self.external = false;
                self.start();
            }
            6 => {
                self.fifo_head = 0;
                self.fifo_count = 0;
                self.fifo_bit = 0;
                self.external = true;
                self.silence();
                self.check_end();
            }
            _ => {
                *self = Self {
                    data: self.data,
                    write_low: self.write_low,
                    clock: self.clock,
                    output: self.output,
                    ..Self::new()
                };
            }
        }
    }

    fn start(&mut self) {
        self.speak = true;
        self.talk = true;
        self.silence();
    }

    /// Makes the frame in progress a silent one.
    fn silence(&mut self) {
        self.zero_low = true;
        self.zero_high = true;
        self.was_silent = true;
        self.was_unvoiced = true;
        self.energy_index = 0;
        self.pitch_index = 0;
        self.k_index = [0, 0, 0, 0, 15, 15, 15, 7, 7, 7];
    }

    /// Whether Speak External has no more bits.
    fn starved(&self) -> bool {
        self.external && self.fifo_count == 0
    }

    /// Ends the speech when the FIFO is empty.
    fn check_end(&mut self) {
        if self.starved() {
            self.speak = false;
            self.talk = false;
        }
    }

    /// Takes one field of a frame.
    fn take(&mut self, bits: u32) -> u8 {
        if !self.external {
            return (1 << bits) - 1;
        }
        let mut value = 0;
        for _ in 0..bits {
            let byte = self.fifo[usize::from(self.fifo_head)];
            value = value << 1 | (byte >> self.fifo_bit & 1);
            self.fifo_bit += 1;
            if self.fifo_bit == 8 {
                self.fifo[usize::from(self.fifo_head)] = 0;
                self.fifo_bit = 0;
                self.fifo_head = (self.fifo_head + 1) % FIFO;
                self.fifo_count = self.fifo_count.saturating_sub(1);
            }
        }
        self.check_end();
        value
    }

    /// At the end of a frame: starts or ends the speech.
    fn next_frame(&mut self) {
        let was_talking = self.talking;
        self.talking = self.talk;
        self.talk |= self.speak;
        if was_talking && !self.talking && !self.speak {
            self.external = false;
            self.command_waits = false;
            if self.byte_waits {
                self.byte_waits = false;
                self.handshake = HANDSHAKE;
            }
        }
    }

    /// Checks the invariants a restored state must satisfy.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] when a counter or an index is
    /// outside its range.
    pub fn validate(&self) -> Result<(), StateError> {
        let indexes = self
            .k_index
            .iter()
            .zip(tables::REFLECTION)
            .all(|(&index, table)| usize::from(index) < table.len());
        let counters = self.fifo_head < FIFO
            && self.fifo_count <= FIFO
            && self.fifo_bit < 8
            && self.handshake <= HANDSHAKE
            && self.clock < SAMPLE
            && self.slot <= LAST_SLOT
            && self.period < 8
            && self.rate < 16
            && self.energy_index < 16
            && self.pitch_index < 64;
        if indexes && counters && self.voice_is_valid() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}
