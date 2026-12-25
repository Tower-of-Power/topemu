// SPDX-License-Identifier: MPL-2.0
//! Nintendo VSU (Virtual Sound Unit, marked `VUE-VSU`), the Virtual Boy
//! sound chip.
//!
//! The crate is the chip alone: registers, the six channels and the native
//! output samples. The bus, the output filter and the resampler belong to
//! the machine.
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
//! (`doc-verified`). The documentation gives the output rate as 41,700 Hz
//! \[1]; this file takes it as one sample every 120 base clocks,
//! 125,000/3 Hz, which rounds to that figure and is the period \[2] uses.
//!
//! `doc-verified` marks an item read in \[1]. Everything below is
//! `doc-verified` unless it says otherwise.
//!
//! # Register / port map
//!
//! Offsets are relative to `0x0100_0000`. Every register is one byte, four
//! bytes apart, and write-only: a read returns no chip data (the value on
//! the bus is board behaviour). The window of `0x800` bytes repeats.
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
//!    while every channel is disabled, and the modulation table only while
//!    channel 5 is disabled; otherwise the write is dropped.
//! 2. **Frequency.** A wave channel advances one step every `2048 - F`
//!    periods of 5 MHz; the noise channel shifts every `2048 - F` periods
//!    of 500 kHz, ten base clocks. Each channel holds the frequency last
//!    written and a current frequency; a register write changes both, the
//!    functions of channel 5 change the current one only.
//! 3. **Interval.** With auto stop set, a channel disables itself after
//!    `interval + 1` units of 3.84 ms (260.4 Hz), 19,200 base clocks.
//! 4. **Envelope.** A write to `SxEV0` loads the level at once. Every
//!    `step + 1` units of 15.36 ms (65.1 Hz), 76,800 base clocks, an
//!    enabled envelope moves the level by one. A level already at its limit
//!    (15 growing, 0 decaying) for one whole step reloads the initial value
//!    when repeat is set and stays otherwise.
//! 5. **Frequency functions** of channel 5 work in frames of
//!    `S5SWP.interval` units of 0.96 ms (4,800 base clocks) or 7.68 ms
//!    (38,400). The new frequency is computed when a frame starts and
//!    applied when it ends, if the function is enabled and the interval is
//!    not zero.
//!    - *Sweep*: the current frequency plus or minus itself shifted right.
//!      A result above 2,047 stops the channel when the frame starts, even
//!      if the function is disabled or the interval is zero.
//!    - *Modulation*: the frequency last written plus the next signed table
//!      entry, low 11 bits. After entry 31 the table starts again when
//!      `S5EV1` bit 5 is set; otherwise the frequency stays.
//!    - A new interval written during a frame takes effect at once unless
//!      the frame is already longer than it; then the frame keeps the old
//!      length.
//! 6. **A write to `SxINT`** restarts the channel: the frequency delay, the
//!    wave position, the envelope step, the frequency frame, the
//!    modulation position and the noise register. The current frequency is
//!    not changed.
//! 7. **`SSTOP`** bit 0 disables all six channels. It does not hold them.
//! 8. **Mixing.** For each side, the 4-bit level times the 4-bit envelope
//!    gives 8 bits, of which the highest 5 are the amplitude; 1 is added
//!    when neither factor is zero. The 6-bit sample times the amplitude is
//!    the channel output, 11 bits. The six outputs are summed to 14 bits
//!    and the highest 10 are the side's output; the largest value is 685. A
//!    disabled channel, or one whose `SxRAM` selects no table, supplies
//!    sample 0.
//! 9. **Noise.** The register is 15 bits. The new bit is bit 7 exclusive-or
//!    the tap bit, inverted; it is shifted in at bit 0 and gives the sample,
//!    0 or 63. A write to `S6INT` or `S6EV1` clears the register. Tap bits
//!    for the eight settings: 14, 10, 13, 4, 8, 6, 9, 11, with sequence
//!    lengths 32,767, 1,953, 254, 217, 73, 63, 42 and 28.
//! 10. **Analogue output.** A 100 ohm resistor and a 220 microfarad
//!     capacitor form a high-pass filter at about 7.2 Hz after the
//!     converter. The samples of this crate are the converter input, before
//!     that filter.
//!
//! Project choices where \[1] is silent (U-4131): the interval of behaviour
//! 3 counts from the `SxINT` write; a frequency written during a wave step
//! counts from the next step; a level step shortened during a step ends it
//! at the next clock; an output sample is the state of the channels at the
//! end of its 120 clocks.
//!
//! # Known unknowns
//!
//! - U-4131: the project choices above, and the 5 to 10 ms of silence \[1] reports when a channel starts with
//!   its envelope enabled, which is not modelled.
//! - U-4132: the output level of the analogue stage.
//!
//! # References
//!
//! 1. Guy Perfect, *Virtual Boy Sacred Tech Scroll*, section "VSU",
//!    <https://www.virtual-boy.com/documents/virtual-boy-sacred-tech-scroll/>.
//!    The whole section was read on 2026-12-24.
//! 2. Mednafen 1.32.1 (the release pinned in `docs/process/CLEAN-ROOM.md`),
//!    read for behaviour: `src/vb/vsu.cpp:225-440`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::pod_struct;

/// Chip clock in hertz: the 20 MHz processor clock divided by four \[1].
pub const CLOCK_HZ: u32 = 5_000_000;
/// Processor clocks per chip clock.
pub const CPU_CLOCKS_PER_CLOCK: u32 = 4;
/// Chip clocks per output sample, giving 125,000/3 Hz \[2].
pub const CLOCKS_PER_SAMPLE: u32 = 120;
/// Chip clocks per noise base period, giving 500 kHz (behaviour 2).
pub const CLOCKS_PER_NOISE_BASE: u32 = 10;
/// Chip clocks per unit of the automatic stop (behaviour 3).
pub const INTERVAL_UNIT: u32 = 19_200;
/// Chip clocks per unit of the envelope step (behaviour 4).
pub const ENVELOPE_UNIT: u32 = 76_800;
/// Chip clocks per unit of the frequency frame, by `S5SWP` bit 7
/// (behaviour 5).
pub const FRAME_UNITS: [u32; 2] = [4_800, 38_400];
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
/// (behaviour 9).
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
    /// `SxFQH:SxFQL` as last written, 11 bits.
    pub written_frequency: u16,
    /// The current frequency, 11 bits.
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
    /// Chip clocks since the automatic stop started to count.
    pub interval_clocks: u32,
    /// Chip clocks into the current envelope step.
    pub envelope_clocks: u32,
}

pod_struct!(Channel {
    1 => control: u8,
    2 => level: u8,
    3 => written_frequency: u16 => 0..2048,
    4 => frequency: u16 => 0..2048,
    5 => envelope0: u8,
    6 => envelope1: u8 => 0..0x80,
    7 => wave: u8 => 0..8,
    8 => envelope: u8 => 0..16,
    9 => step: u8 => 0..32,
    10 => divider: u32 => 1..20_481,
    11 => interval_clocks: u32 => 0..614_400,
    12 => envelope_clocks: u32 => 0..614_400,
});

impl Channel {
    /// Implemented bits of `SxINT`.
    pub const CONTROL_MASK: u8 = 0xbf;
    /// Implemented bits of `SxEV1`.
    pub const ENVELOPE1_MASK: u8 = 0x73;

    /// A stopped channel with every register clear. \[1] reports that the
    /// chip appears to start this way, without proof (U-4123).
    pub const COLD: Self = Self {
        control: 0,
        level: 0,
        written_frequency: 0,
        frequency: 0,
        envelope0: 0,
        envelope1: 0,
        wave: 0,
        envelope: 0,
        step: 0,
        divider: 2048,
        interval_clocks: 0,
        envelope_clocks: 0,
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

    /// Base periods between two samples for the current frequency: chip
    /// clocks on a wave channel, tens of them on the noise channel.
    #[must_use]
    pub fn period(&self) -> u32 {
        2048 - u32::from(self.frequency)
    }

    /// Length of one envelope step in chip clocks.
    #[must_use]
    pub fn envelope_length(&self) -> u32 {
        (u32::from(self.envelope_step()) + 1) * ENVELOPE_UNIT
    }

    /// Time to the automatic stop in chip clocks from the restart.
    #[must_use]
    pub fn interval_length(&self) -> u32 {
        (u32::from(self.interval()) + 1) * INTERVAL_UNIT
    }

    /// One envelope step ends (behaviour 4).
    const fn step_envelope(&mut self) {
        if !self.envelope_enabled() {
            return;
        }
        let limit = if self.envelope_grows() { 15 } else { 0 };
        if self.envelope != limit {
            if self.envelope_grows() {
                self.envelope += 1;
            } else {
                self.envelope -= 1;
            }
        } else if self.envelope_repeats() {
            self.envelope = self.envelope_initial();
        }
    }
}

/// Sweep and modulation registers of channel 5 (`S5SWP` and its counters).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sweep {
    /// `S5SWP` bit 7: the slow unit when set.
    pub slow_clock: bool,
    /// `S5SWP` bits 6..4. Zero disables the function.
    pub interval: u8,
    /// `S5SWP` bit 3: the frequency rises when set.
    pub rise: bool,
    /// `S5SWP` bits 2..0.
    pub shift: u8,
    /// Next entry of the modulation table; 32 when the table has ended.
    pub position: u8,
    /// Length of the current frame in chip clocks, 0 when none runs.
    pub frame: u32,
    /// Chip clocks into the current frame.
    pub clocks: u32,
    /// The frequency the end of the frame applies.
    pub next: u16,
}

pod_struct!(Sweep {
    1 => slow_clock: bool,
    2 => interval: u8 => 0..8,
    3 => rise: bool,
    4 => shift: u8 => 0..8,
    5 => position: u8 => 0..33,
    6 => frame: u32 => 0..268_801,
    7 => clocks: u32 => 0..268_800,
    8 => next: u16 => 0..2048,
});

impl Sweep {
    pub const COLD: Self = Self {
        slow_clock: false,
        interval: 0,
        rise: false,
        shift: 0,
        position: 0,
        frame: 0,
        clocks: 0,
        next: 0,
    };

    /// Frame length the registers ask for, in chip clocks.
    #[must_use]
    pub fn length(&self) -> u32 {
        u32::from(self.interval) * FRAME_UNITS[usize::from(self.slow_clock)]
    }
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
                channel.step = 0;
                channel.interval_clocks = 0;
                channel.envelope_clocks = 0;
                channel.divider = channel.period();
                if index == NOISE_CHANNEL {
                    channel.divider *= CLOCKS_PER_NOISE_BASE;
                    self.state.noise = 0;
                }
                if index == SWEEP_CHANNEL {
                    self.state.sweep.position = 0;
                    self.start_frame();
                }
            }
            ChannelRegister::Level => channel.level = value,
            ChannelRegister::FrequencyLow => {
                let low = u16::from(value);
                channel.written_frequency = (channel.written_frequency & 0x700) | low;
                channel.frequency = (channel.frequency & 0x700) | low;
            }
            ChannelRegister::FrequencyHigh => {
                let high = u16::from(value & 7) << 8;
                channel.written_frequency = (channel.written_frequency & 0xff) | high;
                channel.frequency = (channel.frequency & 0xff) | high;
            }
            ChannelRegister::Envelope0 => {
                channel.envelope0 = value;
                channel.envelope = channel.envelope_initial();
            }
            ChannelRegister::Envelope1 => {
                channel.envelope1 = value & Channel::ENVELOPE1_MASK;
                if index == NOISE_CHANNEL {
                    self.state.noise = 0;
                }
            }
            ChannelRegister::Wave => channel.wave = value & 7,
            ChannelRegister::Sweep => {
                let sweep = &mut self.state.sweep;
                sweep.slow_clock = value & 0x80 != 0;
                sweep.interval = (value >> 4) & 7;
                sweep.rise = value & 8 != 0;
                sweep.shift = value & 7;
                let length = sweep.length();
                if length > sweep.clocks {
                    sweep.frame = length;
                }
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

    /// A frequency frame of channel 5 starts: compute the frequency its end
    /// applies, and stop the channel when a sweep overflows (behaviour 5).
    fn start_frame(&mut self) {
        let state = &mut self.state;
        let channel = &mut state.channels[SWEEP_CHANNEL];
        let sweep = &mut state.sweep;
        sweep.clocks = 0;
        sweep.frame = sweep.length();
        sweep.next = channel.frequency;
        if channel.function() & 1 != 0 {
            if sweep.position == 32 && channel.function() & 2 != 0 {
                sweep.position = 0;
            }
            if let Some(&delta) = state.modulation.get(usize::from(sweep.position)) {
                sweep.next = channel
                    .written_frequency
                    .wrapping_add_signed(i16::from(delta))
                    & 0x7ff;
            }
        } else {
            let change = channel.frequency >> sweep.shift;
            if sweep.rise {
                let raised = channel.frequency + change;
                if raised > 0x7ff {
                    channel.control &= 0x7f;
                } else {
                    sweep.next = raised;
                }
            } else {
                sweep.next = channel.frequency - change;
            }
        }
    }

    /// A frequency frame of channel 5 ends.
    fn end_frame(&mut self) {
        let state = &mut self.state;
        let channel = &mut state.channels[SWEEP_CHANNEL];
        let sweep = &mut state.sweep;
        if channel.function() & 4 != 0 && sweep.interval != 0 {
            channel.frequency = sweep.next;
            if channel.function() & 1 != 0 && sweep.position < 32 {
                sweep.position += 1;
            }
        }
        self.start_frame();
    }

    /// The input sample channel `index` gives the mixer, 0..63.
    #[must_use]
    pub fn channel_sample(&self, index: usize) -> u8 {
        if !self.state.channels[index].enabled() {
            0
        } else if index == NOISE_CHANNEL {
            if self.state.noise & 1 != 0 { 63 } else { 0 }
        } else {
            self.wave_sample(index).unwrap_or(0)
        }
    }

    /// The converter input now, left and right, 0..685 each (behaviour 8).
    #[must_use]
    pub fn output(&self) -> [u16; 2] {
        let mut sides = [[0; CHANNELS]; 2];
        for (index, channel) in self.state.channels.iter().enumerate() {
            let sample = u16::from(self.channel_sample(index));
            for (side, level) in sides.iter_mut().zip(channel.levels()) {
                side[index] = sample * u16::from(amplitude(level, channel.envelope));
            }
        }
        sides.map(mix)
    }

    /// Run the chip for `clocks` chip clocks and hand every native sample
    /// that completes to `emit`, left and right. The result does not depend
    /// on how a run is split.
    pub fn run(&mut self, mut clocks: u32, mut emit: impl FnMut([u16; 2])) {
        while clocks != 0 {
            let phase = u32::from(self.state.sample_phase);
            let slice = clocks.min(CLOCKS_PER_SAMPLE - phase);
            for index in 0..CHANNELS {
                self.run_channel(index, slice);
            }
            clocks -= slice;
            if phase + slice == CLOCKS_PER_SAMPLE {
                self.state.sample_phase = 0;
                emit(self.output());
            } else {
                self.state.sample_phase = (phase + slice).to_le_bytes()[0];
            }
        }
    }

    /// Run one channel, splitting at its own events.
    fn run_channel(&mut self, index: usize, mut clocks: u32) {
        while clocks != 0 && self.state.channels[index].enabled() {
            let sweep = &self.state.sweep;
            let channel = &self.state.channels[index];
            let frame_runs = index == SWEEP_CHANNEL && sweep.frame != 0;
            // A step shortened by a register write ends at the next clock.
            let envelope = channel
                .envelope_length()
                .saturating_sub(channel.envelope_clocks)
                .max(1);
            let mut slice = clocks.min(envelope);
            if channel.auto_stop() {
                slice = slice.min(channel.interval_length() - channel.interval_clocks);
            }
            if frame_runs {
                slice = slice.min(sweep.frame - sweep.clocks);
            }

            self.run_generator(index, slice);
            clocks -= slice;

            let channel = &mut self.state.channels[index];
            channel.envelope_clocks += slice;
            if channel.envelope_clocks >= channel.envelope_length() {
                channel.envelope_clocks = 0;
                channel.step_envelope();
            }
            if channel.auto_stop() {
                channel.interval_clocks += slice;
                if channel.interval_clocks == channel.interval_length() {
                    channel.interval_clocks = 0;
                    channel.control &= 0x7f;
                }
            }
            if frame_runs {
                self.state.sweep.clocks += slice;
                if self.state.sweep.clocks == self.state.sweep.frame {
                    self.end_frame();
                }
            }
        }
    }

    /// Advance the wave position or the noise register by `clocks` chip
    /// clocks with a constant frequency (behaviours 2 and 9).
    fn run_generator(&mut self, index: usize, mut clocks: u32) {
        let noise = index == NOISE_CHANNEL;
        let channel = &mut self.state.channels[index];
        let base = if noise { CLOCKS_PER_NOISE_BASE } else { 1 };
        let period = channel.period() * base;
        while clocks >= channel.divider {
            clocks -= channel.divider;
            channel.divider = period;
            if noise {
                let tap = NOISE_TAPS[usize::from(channel.function())];
                let register = self.state.noise;
                let bit = !((register >> 7) ^ (register >> tap)) & 1;
                self.state.noise = ((register << 1) & 0x7fff) | bit;
            } else {
                channel.step = (channel.step + 1) & 31;
            }
        }
        channel.divider -= clocks;
    }
}

#[cfg(test)]
mod tests;
