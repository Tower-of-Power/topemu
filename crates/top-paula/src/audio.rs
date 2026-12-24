// SPDX-License-Identifier: MPL-2.0
//! One audio channel: the state machine, the two counters and the output.
//!
//! ```text
//! code  state          left when
//! 000   Idle           DMA goes on, or the processor writes AUDxDAT while
//!                      the interrupt request of the channel is clear
//! 001   FirstRequest   the first word arrives; it is thrown away
//! 101   FirstWord      the second word arrives; it is the first one heard
//! 010   HighByte       the period ends
//! 011   LowByte        the period ends
//! ```
//!
//! (Official \[1], chapter 5, "The Audio State Machine".)
//!
//! # Behaviour and quirks
//!
//! 1. With DMA on, the channel asks for the next word when it starts to play
//!    one. The length counter goes down with each word that arrives. A
//!    request made while the counter is 1 is for the last word of the block
//!    and carries a restart: Alice sets the pointer back to the start after
//!    it. The very first request carries one too, because the word it brings
//!    comes from the old pointer. (Official \[1]; consensus \[4]\[5] for the
//!    counts.)
//! 2. When the last word arrives, the length register is copied to the
//!    counter and an interrupt is owed. It is raised when that word starts to
//!    play. The start of a channel raises one as well, when the first word
//!    arrives. The word that arrives in `FirstWord` is not counted, so the
//!    first pass of a block of one word has no interrupt of its own. An owed
//!    interrupt survives the return to idle and is raised at the next start.
//!    (Official \[1]; consensus \[4]\[5] for the last two sentences.)
//! 3. DMA that goes off while a word plays does not stop the channel at once.
//!    At the end of the low byte it raises an interrupt and plays the data
//!    register again, unless the interrupt request is still set: then it
//!    goes idle. This is also how the processor plays without DMA.
//!    (Official \[1].)
//! 4. A write to the period takes effect at the next reload of the counter,
//!    and one to the volume when the next word starts. (Official \[1] for the
//!    reload from a latch; single source \[5] for the volume, `U-4990`.)
//! 5. Attached to the volume of the next channel, a channel writes its word
//!    there when it would start to play it. Attached to the period, it does
//!    so between the two bytes, and asks for a word there. With both, it asks
//!    at both points and the words alternate, volume first. With the period
//!    alone the usual request at the start of a word is left out. (Official
//!    \[1], table 5-4.)
//! 6. An idle channel keeps its last sample on the output. (Consensus
//!    \[4]\[5].)
//! 7. When the period is shorter than the time to the next word, the data
//!    register is played again. (Official \[1].) A second request made
//!    before the last word of a block has come carries a second restart, as
//!    in \[4]; in \[5] this cannot happen (`U-4990`).
//!
//! References are numbered in the crate header.

use top_state::pod_struct;

/// The states of the diagram, with its codes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioPhase {
    /// `000`: idle.
    Idle,
    /// `001`: DMA was enabled; the first word has been requested.
    FirstRequest,
    /// `101`: the word that is heard first has been requested.
    FirstWord,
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
            Self::FirstRequest => 0b001,
            Self::FirstWord => 0b101,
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
            0b001 => Some(Self::FirstRequest),
            0b101 => Some(Self::FirstWord),
            0b010 => Some(Self::HighByte),
            0b011 => Some(Self::LowByte),
            _ => None,
        }
    }
}

/// What the rest of the chip tells a channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Control {
    /// DMA is on for the channel, master enable included.
    pub dma: bool,
    /// The interrupt request bit of the channel is set.
    pub pending: bool,
    /// What the channel modulates.
    pub attach: Attach,
}

/// The attach bits of a channel in `ADKCON`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Attach {
    /// The volume of the next channel.
    pub volume: bool,
    /// The period of the next channel.
    pub period: bool,
}

/// What a channel does to the rest of the chip.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Outcome {
    /// Raise the interrupt of the channel.
    pub interrupt: bool,
    /// Write this to the volume of the next channel.
    pub volume: Option<u16>,
    /// Write this to the period of the next channel.
    pub period: Option<u16>,
}

/// Registers and counters of one channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioChannel {
    /// `AUDxLEN`: block length in words.
    pub length: u16,
    /// `AUDxPER`: period in colour clocks; 0 is 65536.
    pub period: u16,
    /// `AUDxVOL`: the seven bits written.
    pub volume: u8,
    /// `AUDxDAT`: the last word written.
    pub data: u16,
    /// The word being played.
    pub playing: u16,
    /// Words left in the block.
    pub length_counter: u16,
    /// Colour clocks left of the current sample; 0 is 65536.
    pub period_counter: u16,
    /// [`AudioPhase::code`] of the channel.
    phase: u8,
    /// The sample byte on the output.
    pub output: u8,
    /// The volume of the word being played, 0 to 64.
    pub level: u8,
    /// A word is requested from Alice.
    pub request: bool,
    /// The request carries a restart of the pointer (quirk 1).
    pub restart: bool,
    /// An interrupt is owed (quirk 2).
    pub owed: bool,
}

pod_struct!(AudioChannel {
    1 => length: u16,
    2 => period: u16,
    3 => volume: u8 => 0..0x80,
    4 => data: u16,
    5 => playing: u16,
    6 => length_counter: u16,
    7 => period_counter: u16,
    8 => phase: u8 => 0..6,
    9 => output: u8,
    10 => level: u8 => 0..65,
    11 => request: bool,
    12 => restart: bool,
    13 => owed: bool,
});

impl AudioChannel {
    /// An idle channel with cleared registers.
    pub const IDLE: Self = Self {
        length: 0,
        period: 0,
        volume: 0,
        data: 0,
        playing: 0,
        length_counter: 0,
        period_counter: 0,
        phase: 0,
        output: 0,
        level: 0,
        request: false,
        restart: false,
        owed: false,
    };

    /// The state of the channel.
    #[must_use]
    pub const fn phase(&self) -> AudioPhase {
        match AudioPhase::from_code(self.phase) {
            Some(phase) => phase,
            // Code 100 is not used and leads to idle (official [1]).
            None => AudioPhase::Idle,
        }
    }

    /// A write to `AUDxVOL`.
    pub const fn write_volume(&mut self, value: u16) {
        self.volume = (value & 0x7F) as u8;
    }

    /// The effective volume register, 0 to 64 (crate header, quirk 5).
    #[must_use]
    pub const fn effective_volume(&self) -> u8 {
        if self.volume & 0x40 == 0 {
            self.volume & 0x3F
        } else {
            64
        }
    }

    /// The sample on the output times its volume, -8192 to 8128.
    #[must_use]
    pub fn sample(&self) -> i16 {
        i16::from(i8::from_ne_bytes([self.output])) * i16::from(self.level)
    }

    /// Colour clocks to the end of the current sample, or `None` when the
    /// channel plays nothing.
    #[must_use]
    pub fn clocks_left(&self) -> Option<u32> {
        match self.phase() {
            AudioPhase::HighByte | AudioPhase::LowByte => Some(clocks(self.period_counter)),
            _ => None,
        }
    }

    /// Lets `clocks` pass, at most [`Self::clocks_left`]. True when the
    /// sample ends: call [`Self::period_end`].
    pub fn pass(&mut self, clocks: u32) -> bool {
        let Some(left) = self.clocks_left() else {
            return false;
        };
        debug_assert!(clocks <= left);
        // At the end this is zero and a reload follows.
        self.period_counter = (left.wrapping_sub(clocks) & 0xFFFF) as u16;
        clocks == left
    }

    /// DMA of the channel went on or off.
    pub fn dma_changed(&mut self, control: Control) -> Outcome {
        match self.phase() {
            AudioPhase::Idle if control.dma => self.start(),
            AudioPhase::FirstRequest | AudioPhase::FirstWord if !control.dma => {
                self.enter(AudioPhase::Idle);
                Outcome::default()
            }
            _ => Outcome::default(),
        }
    }

    /// A write to `AUDxDAT`, by Alice or by the processor.
    pub fn write_data(&mut self, value: u16, control: Control) -> Outcome {
        self.data = value;
        match (self.phase(), control.dma) {
            (AudioPhase::Idle, true) => self.start(),
            (AudioPhase::Idle, false) if !control.pending => {
                let mut outcome = self.begin_word(control);
                outcome.interrupt = true;
                outcome
            }
            (AudioPhase::FirstRequest, true) => {
                self.ask();
                if self.length_counter != 1 {
                    self.length_counter = self.length_counter.wrapping_sub(1);
                }
                self.enter(AudioPhase::FirstWord);
                Outcome {
                    interrupt: true,
                    ..Outcome::default()
                }
            }
            (AudioPhase::FirstWord, true) => {
                let outcome = self.begin_word(control);
                if asks_per_word(control) {
                    self.ask();
                }
                outcome
            }
            (AudioPhase::HighByte | AudioPhase::LowByte, true) => {
                if self.length_counter == 1 {
                    self.length_counter = self.length;
                    self.owed = true;
                } else {
                    self.length_counter = self.length_counter.wrapping_sub(1);
                }
                Outcome::default()
            }
            _ => Outcome::default(),
        }
    }

    /// The period counter has run out.
    pub fn period_end(&mut self, control: Control) -> Outcome {
        if self.phase() == AudioPhase::HighByte {
            self.enter(AudioPhase::LowByte);
            self.period_counter = self.period;
            self.output = self.playing.to_be_bytes()[1];
            let mut outcome = Outcome::default();
            if control.attach.period {
                outcome.period = Some(self.data);
                outcome.interrupt = self.next_word(control);
            }
            return outcome;
        }
        if !control.dma && control.pending {
            self.enter(AudioPhase::Idle);
            return Outcome::default();
        }
        let mut outcome = self.begin_word(control);
        if asks_per_word(control) {
            outcome.interrupt = self.next_word(control);
        }
        outcome
    }

    const fn enter(&mut self, phase: AudioPhase) {
        self.phase = phase.code();
    }

    /// Leaves the idle state because DMA is on.
    const fn start(&mut self) -> Outcome {
        self.length_counter = self.length;
        self.request = true;
        self.restart = true;
        self.enter(AudioPhase::FirstRequest);
        let interrupt = self.owed;
        self.owed = false;
        Outcome {
            interrupt,
            volume: None,
            period: None,
        }
    }

    /// Requests a word (quirk 1).
    const fn ask(&mut self) {
        self.request = true;
        self.restart = self.restart || self.length_counter == 1;
    }

    /// The point where a word is used up: a request with DMA, an interrupt
    /// without. Returns whether to raise the interrupt.
    const fn next_word(&mut self, control: Control) -> bool {
        if !control.dma {
            return true;
        }
        self.ask();
        let owed = self.owed;
        self.owed = false;
        owed
    }

    /// Starts to play the data register, or gives it to the next channel.
    fn begin_word(&mut self, control: Control) -> Outcome {
        let mut outcome = Outcome::default();
        if control.attach.volume {
            outcome.volume = Some(self.data);
        } else {
            self.playing = self.data;
        }
        self.enter(AudioPhase::HighByte);
        self.period_counter = self.period;
        self.level = self.effective_volume();
        self.output = self.playing.to_be_bytes()[0];
        outcome
    }
}

/// Whether the start of a word asks for the next (quirk 5).
const fn asks_per_word(control: Control) -> bool {
    control.attach.volume || !control.attach.period
}

/// A 16-bit count of clocks in which 0 is 65536.
fn clocks(count: u16) -> u32 {
    if count == 0 {
        0x1_0000
    } else {
        u32::from(count)
    }
}
