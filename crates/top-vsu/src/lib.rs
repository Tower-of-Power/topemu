// SPDX-License-Identifier: MPL-2.0
//! Nintendo VSU (Virtual Sound Unit, marked `VUE-VSU`), the Virtual Boy
//! sound chip.
//!
//! **Skeleton.** This file holds the register map, the state layout, the
//! register writes, the wave position advance and the mixing arithmetic.
//! Interval, envelope, sweep, modulation and noise stepping are not
//! written: their sections were not read verbatim during research
//! (U-4131, ticket VB-VSU1). Nothing here has been compiled or run.
//!
//! # Used in
//!
//! - Nintendo Virtual Boy (VUE-001), all units.
//!
//! # Overview
//!
//! Six channels mixed to a left and a right output of 10 bits each. Channels
//! 1 to 4 play one of five 32-step wave tables. Channel 5 does the same and
//! adds a frequency sweep or a modulation driven by a 32-entry table.
//! Channel 6 is noise from a shift register with eight selectable feedback
//! taps. The base clock is 5 MHz, the processor's 20 MHz divided by four
//! (`doc-verified` for the 5 MHz). The documentation gives the output
//! rate as 41,700 Hz \[1]; this file takes it as one sample every 120
//! base clocks, 125,000/3 Hz, which rounds to that figure (`doc-recalled`).
//!
//! Evidence labels: `doc-verified` means the item was read in \[1] during the
//! research session of 2026-12-23; `doc-recalled` means it was written from
//! knowledge of \[1] and must be re-read before code depends on it.
//!
//! # Register / port map
//!
//! Offsets are relative to `0x0100_0000`. Every register is one byte, four
//! bytes apart, and write-only: a read returns no chip data (the value on
//! the bus is board behaviour). Channel blocks `doc-verified`; bit layouts
//! `doc-recalled`.
//!
//! | Offset | Name | Bits |
//! |---|---|---|
//! | `0x000 + 0x80·t + 4·s` | wave table `t` (0..4), step `s` (0..31) | 5..0 sample |
//! | `0x280 + 4·s` | modulation table, step `s` (0..31) | 7..0 signed delta |
//! | `0x400 + 0x40·c` | `SxINT` | 7 enable, 5 auto stop, 4..0 interval |
//! | `0x404 + 0x40·c` | `SxLRV` | 7..4 left level, 3..0 right level |
//! | `0x408 + 0x40·c` | `SxFQL` | frequency bits 7..0 |
//! | `0x40C + 0x40·c` | `SxFQH` | 2..0 frequency bits 10..8 |
//! | `0x410 + 0x40·c` | `SxEV0` | 7..4 initial envelope, 3 grow, 2..0 step interval |
//! | `0x414 + 0x40·c` | `SxEV1` | 1 repeat, 0 envelope enable; channel 5 adds 6 sweep/modulation enable, 5 modulation repeat, 4 function (0 sweep, 1 modulation); channel 6 adds 6..4 tap select |
//! | `0x418 + 0x40·c` | `SxRAM` | 2..0 wave table (channels 1 to 5) |
//! | `0x51C` | `S5SWP` | 7 clock select, 6..4 interval, 3 direction, 2..0 shift |
//! | `0x580` | `SSTOP` | 0 stop every channel |
//!
//! # Behaviour and quirks
//!
//! 1. **Table writes are gated.** A wave table accepts a write only
//!    while every channel is disabled; otherwise the write is dropped
//!    (`doc-verified` \[1]). The modulation table accepts a write only
//!    while channel 5 is disabled (from a summary of \[1], not verbatim).
//! 2. **Frequency.** A wave channel advances one step every `2048 − F`
//!    periods of 5 MHz; the noise channel shifts every `2048 − F` periods
//!    of 500 kHz, ten base clocks (`doc-verified`).
//! 3. **Interval.** With auto stop set, a channel disables itself after
//!    `interval + 1` units of about 3.84 ms (`doc-verified` for the unit).
//! 4. **Envelope.** The level moves by one every `step + 1` units of about
//!    15.36 ms, clamps at 0 and 15, and reloads when repeat is set
//!    (`doc-recalled`).
//! 5. **Sweep and modulation** on channel 5 run on a unit of about 0.96 ms
//!    or 7.68 ms selected by `S5SWP` bit 7 (`doc-recalled`).
//! 6. **A write to `SxINT`** restarts the channel: the frequency delay
//!    counter, the wave position, the envelope step timer, the
//!    frequency-modification timer, the modulation position and the noise
//!    shift register, which becomes all zeroes (`doc-verified`).
//! 7. **`SSTOP`** bit 0 clears the enable bit of all six channels
//!    (`doc-recalled`).
//! 8. **Mixing** (`doc-verified`). For each side, the 4-bit level times
//!    the 4-bit envelope gives 8 bits, of which the highest 5 are the
//!    amplitude; 1 is added when neither factor is zero. The 6-bit sample
//!    times the amplitude is the channel output, 11 bits. The six outputs
//!    are summed to 14 bits and the highest 10 are the side's output; the
//!    largest value is 685.
//! 9. **Noise** (from a summary of \[1], not verbatim; it agrees with the
//!    author's recollection). The register is 15 bits. The feedback is
//!    bit 7 exclusive-or the tap bit, inverted, shifted in at bit 0; the
//!    sample is 0 or 63. Tap bits for the eight settings: 14, 10, 13, 4,
//!    8, 6, 9, 11.
//!
//! # Known unknowns
//!
//! - U-4131: the interval, envelope, sweep and modulation rules read
//!   verbatim, the noise tap table read verbatim, and the derivation of
//!   the output rate.
//! - U-4132: the analogue output stage.
//!
//! # References
//!
//! 1. Guy Perfect, *Virtual Boy Sacred Tech Scroll*, section "VSU",
//!    <https://www.virtual-boy.com/documents/virtual-boy-sacred-tech-scroll/>.
//!    Read on 2026-12-23: channel blocks, wave tables, base clocks,
//!    `SxINT`, the restart rule and the mixing arithmetic verbatim; the
//!    envelope, sweep, modulation and noise sections through a summary.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::pod_struct;

/// Chip clock in hertz: the 20 MHz processor clock divided by four \[1].
pub const CLOCK_HZ: u32 = 5_000_000;
/// Processor clocks per chip clock.
pub const CPU_CLOCKS_PER_CLOCK: u32 = 4;
/// Chip clocks per output sample, giving 125,000/3 Hz (`doc-recalled`).
pub const CLOCKS_PER_SAMPLE: u32 = 120;
/// Chip clocks per noise base period, giving 500 kHz (`doc-recalled`).
pub const CLOCKS_PER_NOISE_BASE: u32 = 10;
/// Channels, numbered 0 to 5 here and 1 to 6 in the documentation.
pub const CHANNELS: usize = 6;
/// Index of the channel with sweep and modulation.
pub const SWEEP_CHANNEL: usize = 4;
/// Index of the noise channel.
pub const NOISE_CHANNEL: usize = 5;
/// Wave tables.
pub const WAVE_TABLES: usize = 5;
/// Steps in a wave table and in the modulation table.
pub const TABLE_STEPS: usize = 32;
/// Size of the decoded register window; the region repeats above it
/// (`doc-verified`).
pub const WINDOW: u16 = 0x800;

/// Tap bit of the noise shift register for each `S6EV1` tap setting
/// (behaviour 9; not verbatim, U-4131).
pub const NOISE_TAPS: [u8; 8] = [14, 10, 13, 4, 8, 6, 9, 11];

/// The amplitude of one side of a channel, 0..29 (behaviour 8).
#[must_use]
pub const fn amplitude(level: u8, envelope: u8) -> u8 {
    let level = level & 15;
    let envelope = envelope & 15;
    let scaled = (level * envelope) >> 3;
    if level != 0 && envelope != 0 {
        scaled + 1
    } else {
        scaled
    }
}

/// The 10-bit output of one side from the six channel outputs, each a
/// 6-bit sample times an amplitude (behaviour 8).
#[must_use]
pub fn mix(outputs: [u16; CHANNELS]) -> u16 {
    outputs.iter().sum::<u16>() >> 4
}

const WAVE_END: u16 = 0x280;
const MODULATION_END: u16 = 0x300;
const CHANNEL_BASE: u16 = 0x400;
const STOP: u16 = 0x580;

/// One register of a channel block, by its position in the block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum ChannelRegister {
    Interval = 0,
    Level = 1,
    FrequencyLow = 2,
    FrequencyHigh = 3,
    Envelope0 = 4,
    Envelope1 = 5,
    Wave = 6,
    Sweep = 7,
}

/// What an offset inside the register window selects.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Register {
    /// One step of a wave table.
    Wave { table: u8, step: u8 },
    /// One step of the modulation table.
    Modulation { step: u8 },
    /// One register of a channel block.
    Channel {
        channel: u8,
        register: ChannelRegister,
    },
    /// `SSTOP`.
    Stop,
    /// No register. Writes are dropped.
    Unmapped,
}

const fn low_byte(value: u16) -> u8 {
    value.to_le_bytes()[0]
}

/// Decode an offset from the start of the sound region. The low two
/// address bits are ignored inside a register; the window repeats.
#[must_use]
pub const fn decode(offset: u16) -> Register {
    let offset = (offset % WINDOW) & !3;
    let step = low_byte((offset >> 2) & 31);
    if offset < WAVE_END {
        Register::Wave {
            table: low_byte(offset >> 7),
            step,
        }
    } else if offset < MODULATION_END {
        Register::Modulation { step }
    } else if offset >= CHANNEL_BASE && offset < STOP {
        let block = (offset - CHANNEL_BASE) >> 6;
        let register = match (offset >> 2) & 15 {
            0 => ChannelRegister::Interval,
            1 => ChannelRegister::Level,
            2 => ChannelRegister::FrequencyLow,
            3 => ChannelRegister::FrequencyHigh,
            4 => ChannelRegister::Envelope0,
            5 => ChannelRegister::Envelope1,
            6 => ChannelRegister::Wave,
            // `S5SWP` exists on the sweep channel only.
            7 if block == 4 => ChannelRegister::Sweep,
            _ => return Register::Unmapped,
        };
        Register::Channel {
            channel: low_byte(block),
            register,
        }
    } else if offset == STOP {
        Register::Stop
    } else {
        Register::Unmapped
    }
}

/// Registers and counters of one channel. Registers are kept as written,
/// masked to their implemented bits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Channel {
    /// `SxINT`: 7 enable, 5 auto stop, 4..0 interval.
    pub control: u8,
    /// `SxLRV`: 7..4 left level, 3..0 right level.
    pub level: u8,
    /// `SxFQH:SxFQL`, 11 bits.
    pub frequency: u16,
    /// `SxEV0`: 7..4 initial envelope, 3 grow, 2..0 step interval.
    pub envelope0: u8,
    /// `SxEV1`: 0 envelope enable, 1 repeat, 6..4 sweep and modulation
    /// control on the sweep channel or tap select on the noise channel.
    pub envelope1: u8,
    /// `SxRAM` bits 2..0. Values 5 to 7 select no table.
    pub wave: u8,
    /// Current envelope level, 0..15.
    pub envelope: u8,
    /// Current wave step, 0..31.
    pub step: u8,
    /// Chip clocks until the next wave step or noise shift.
    pub divider: u32,
    /// Interval units left before an automatic stop.
    pub interval_left: u8,
    /// Envelope units left before the next level change.
    pub envelope_left: u8,
}

pod_struct!(Channel {
    1 => control: u8,
    2 => level: u8,
    3 => frequency: u16 => 0..2048,
    4 => envelope0: u8,
    5 => envelope1: u8 => 0..0x80,
    6 => wave: u8 => 0..8,
    7 => envelope: u8 => 0..16,
    8 => step: u8 => 0..32,
    9 => divider: u32,
    10 => interval_left: u8,
    11 => envelope_left: u8,
});

impl Channel {
    /// Implemented bits of `SxINT`.
    pub const CONTROL_MASK: u8 = 0xbf;
    /// Implemented bits of `SxEV1`.
    pub const ENVELOPE1_MASK: u8 = 0x73;

    /// A stopped channel with every register clear. The power-on values of
    /// the registers are not documented (U-4123); zero is the project choice.
    pub const COLD: Self = Self {
        control: 0,
        level: 0,
        frequency: 0,
        envelope0: 0,
        envelope1: 0,
        wave: 0,
        envelope: 0,
        step: 0,
        divider: 0,
        interval_left: 0,
        envelope_left: 0,
    };

    /// `SxINT` bit 7.
    #[must_use]
    pub const fn enabled(&self) -> bool {
        self.control & 0x80 != 0
    }

    /// `SxINT` bit 5: stop when the interval runs out.
    #[must_use]
    pub const fn auto_stop(&self) -> bool {
        self.control & 0x20 != 0
    }

    /// `SxINT` bits 4..0.
    #[must_use]
    pub const fn interval(&self) -> u8 {
        self.control & 0x1f
    }

    /// Left and right level, 0..15 each.
    #[must_use]
    pub const fn levels(&self) -> [u8; 2] {
        [self.level >> 4, self.level & 15]
    }

    /// `SxEV0` bits 7..4: the level an enable or a repeat loads.
    #[must_use]
    pub const fn envelope_initial(&self) -> u8 {
        self.envelope0 >> 4
    }

    /// `SxEV0` bit 3: the envelope grows when set and decays when clear.
    #[must_use]
    pub const fn envelope_grows(&self) -> bool {
        self.envelope0 & 8 != 0
    }

    /// `SxEV0` bits 2..0.
    #[must_use]
    pub const fn envelope_step(&self) -> u8 {
        self.envelope0 & 7
    }

    /// `SxEV1` bit 0.
    #[must_use]
    pub const fn envelope_enabled(&self) -> bool {
        self.envelope1 & 1 != 0
    }

    /// `SxEV1` bit 1.
    #[must_use]
    pub const fn envelope_repeats(&self) -> bool {
        self.envelope1 & 2 != 0
    }

    /// `SxEV1` bits 6..4.
    #[must_use]
    pub const fn function(&self) -> u8 {
        (self.envelope1 >> 4) & 7
    }

    /// Chip clocks between two wave steps for the current frequency.
    #[must_use]
    pub fn period(&self) -> u32 {
        2048 - u32::from(self.frequency)
    }
}

/// Sweep and modulation registers of channel 5 (`S5SWP` and its counters).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sweep {
    /// `S5SWP` bit 7: the slow unit when set.
    pub slow_clock: bool,
    /// `S5SWP` bits 6..4. Zero disables the function (`doc-recalled`).
    pub interval: u8,
    /// `S5SWP` bit 3: the frequency rises when set.
    pub rise: bool,
    /// `S5SWP` bits 2..0.
    pub shift: u8,
    /// Units left before the next frequency change.
    pub left: u8,
    /// Position in the modulation table, 0..31.
    pub position: u8,
    /// The frequency the modulation deltas are added to.
    pub base: u16,
}

pod_struct!(Sweep {
    1 => slow_clock: bool,
    2 => interval: u8 => 0..8,
    3 => rise: bool,
    4 => shift: u8 => 0..8,
    5 => left: u8,
    6 => position: u8 => 0..32,
    7 => base: u16 => 0..2048,
});

impl Sweep {
    pub const COLD: Self = Self {
        slow_clock: false,
        interval: 0,
        rise: false,
        shift: 0,
        left: 0,
        position: 0,
        base: 0,
    };
}

/// Complete scalar state of the chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VsuState {
    /// The five wave tables, six significant bits per step.
    pub waves: [[u8; TABLE_STEPS]; WAVE_TABLES],
    /// The modulation table, two's complement deltas.
    pub modulation: [i8; TABLE_STEPS],
    pub channels: [Channel; CHANNELS],
    pub sweep: Sweep,
    /// The noise shift register, 15 bits.
    pub noise: u16,
    /// Chip clocks into the current output sample, 0..120.
    pub sample_phase: u8,
}

pod_struct!(VsuState {
    1 => waves: [[u8; TABLE_STEPS]; WAVE_TABLES],
    2 => modulation: [i8; TABLE_STEPS],
    3 => channels: [Channel; CHANNELS],
    4 => sweep: Sweep,
    5 => noise: u16 => 0..0x8000,
    6 => sample_phase: u8 => 0..120,
});

impl VsuState {
    /// Cold power with every table and register clear (U-4123).
    pub const COLD: Self = Self {
        waves: [[0; TABLE_STEPS]; WAVE_TABLES],
        modulation: [0; TABLE_STEPS],
        channels: [Channel::COLD; CHANNELS],
        sweep: Sweep::COLD,
        noise: 0,
        sample_phase: 0,
    };
}

/// One VSU.
#[derive(Clone, Debug)]
pub struct Vsu {
    state: VsuState,
}

impl Default for Vsu {
    fn default() -> Self {
        Self::new()
    }
}

impl Vsu {
    /// Cold power.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: VsuState::COLD,
        }
    }

    /// The scalar state, for snapshots and the debugger.
    #[must_use]
    pub const fn state(&self) -> &VsuState {
        &self.state
    }

    /// Replace the scalar state with a decoded one.
    pub fn restore(&mut self, state: VsuState) {
        self.state = state;
    }

    /// Whether any channel is enabled. Wave tables are writable only when
    /// this is false (behaviour 1).
    #[must_use]
    pub fn any_enabled(&self) -> bool {
        self.state.channels.iter().any(Channel::enabled)
    }

    /// A bus write of one byte to an offset inside the sound region.
    pub fn write(&mut self, offset: u16, value: u8) {
        match decode(offset) {
            Register::Wave { table, step } => {
                if !self.any_enabled() {
                    self.state.waves[usize::from(table)][usize::from(step)] = value & 0x3f;
                }
            }
            Register::Modulation { step } => {
                if !self.state.channels[SWEEP_CHANNEL].enabled() {
                    self.state.modulation[usize::from(step)] = i8::from_le_bytes([value]);
                }
            }
            Register::Channel { channel, register } => {
                self.write_channel(usize::from(channel), register, value);
            }
            Register::Stop => {
                if value & 1 != 0 {
                    for channel in &mut self.state.channels {
                        channel.control &= 0x7f;
                    }
                }
            }
            Register::Unmapped => {}
        }
    }

    fn write_channel(&mut self, index: usize, register: ChannelRegister, value: u8) {
        let channel = &mut self.state.channels[index];
        match register {
            ChannelRegister::Interval => {
                channel.control = value & Channel::CONTROL_MASK;
                // Behaviour 6: every write restarts the channel. Loading
                // the interval counter here is the project choice; the
                // documented list does not name it.
                channel.interval_left = channel.interval();
                channel.envelope_left = channel.envelope_step();
                channel.step = 0;
                channel.divider = channel.period();
                if index == SWEEP_CHANNEL {
                    self.state.sweep.left = self.state.sweep.interval;
                    self.state.sweep.position = 0;
                }
                if index == NOISE_CHANNEL {
                    self.state.noise = 0;
                }
            }
            ChannelRegister::Level => channel.level = value,
            ChannelRegister::FrequencyLow => {
                channel.frequency = (channel.frequency & 0x700) | u16::from(value);
                if index == SWEEP_CHANNEL {
                    self.state.sweep.base = channel.frequency;
                }
            }
            ChannelRegister::FrequencyHigh => {
                channel.frequency = (channel.frequency & 0xff) | (u16::from(value & 7) << 8);
                if index == SWEEP_CHANNEL {
                    self.state.sweep.base = channel.frequency;
                }
            }
            ChannelRegister::Envelope0 => {
                channel.envelope0 = value;
                channel.envelope = channel.envelope_initial();
            }
            ChannelRegister::Envelope1 => channel.envelope1 = value & Channel::ENVELOPE1_MASK,
            ChannelRegister::Wave => channel.wave = value & 7,
            ChannelRegister::Sweep => {
                let sweep = &mut self.state.sweep;
                sweep.slow_clock = value & 0x80 != 0;
                sweep.interval = (value >> 4) & 7;
                sweep.rise = value & 8 != 0;
                sweep.shift = value & 7;
            }
        }
    }

    /// The wave sample channel `index` (0..4) presents now, 0..63, or
    /// `None` when its `SxRAM` value selects no table.
    #[must_use]
    pub fn wave_sample(&self, index: usize) -> Option<u8> {
        let channel = &self.state.channels[index];
        self.state
            .waves
            .get(usize::from(channel.wave))
            .map(|table| table[usize::from(channel.step)])
    }

    /// Advance the wave position of the five wave channels by `clocks`
    /// chip clocks (behaviour 2).
    ///
    /// Interval, envelope, sweep, modulation and noise stepping are
    /// written by ticket VB-VSU1 after the specification re-read
    /// (U-4131); until then the chip produces no samples. The mixing
    /// arithmetic is [`amplitude`] and [`mix`].
    pub fn advance_waves(&mut self, clocks: u32) {
        for channel in &mut self.state.channels[..NOISE_CHANNEL] {
            if !channel.enabled() {
                continue;
            }
            let mut left = clocks;
            while left >= channel.divider {
                left -= channel.divider;
                channel.divider = channel.period();
                channel.step = (channel.step + 1) & 31;
            }
            channel.divider -= left;
        }
    }
}
