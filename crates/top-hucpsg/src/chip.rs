// SPDX-License-Identifier: MPL-2.0
//! The chip itself. The crate header is the specification; "note N" below
//! refers to its numbered notes.

use top_state::{MemBlock, MemClass, MemId, Pod, StateError, Stateful, pod_struct};

use crate::{
    ATTENUATION, CHANNELS, FIRST_NOISE_CHANNEL, FREQUENCY_MASK, HUC6280_DAC_OFFSET,
    HUC6280A_DAC_OFFSET, LFO_CENTRE, LFO_SHIFT, LFSR_BITS, LFSR_SEED, LFSR_TAPS, NOISE_STEP,
    NOISE_ZERO_PERIOD, REGISTER_MASK, SAMPLE_MASK, SOUND_BOX_MIN_LFO_PERIOD, WAVE_LENGTH,
    ZERO_FREQUENCY_PERIOD, ZERO_LFO_FREQUENCY,
};

/// `$4` bit 7: channel on.
const ON: u8 = 0x80;
/// `$4` bit 6: direct DAC mode.
const DDA: u8 = 0x40;
/// `$7` bit 7: noise enable.
const NE: u8 = 0x80;
/// `$9` bit 7: LFO trigger.
const TRG: u8 = 0x80;
const CONTROL_MASK: u8 = 0xDF;
const NOISE_CONTROL_MASK: u8 = 0x9F;
const LFO_CONTROL_MASK: u8 = 0x83;
const NOISE_CHANNELS: usize = CHANNELS - FIRST_NOISE_CHANNEL;
const MAX_COUNTER: u32 = ZERO_FREQUENCY_PERIOD * ZERO_LFO_FREQUENCY;
/// Longest noise period, `64 × 31` ticks.
const MAX_NOISE_COUNTER: u16 = 1984;
const WAVE_BYTES: usize = CHANNELS * WAVE_LENGTH;
const ADDRESS_MASK: u8 = 31;
const _: () = assert!(ADDRESS_MASK as usize == WAVE_LENGTH - 1);
/// Every channel at full gain.
const FULL_GAIN: i32 = 6 * 255;
const _: () = assert!(FULL_GAIN as usize == CHANNELS * ATTENUATION[0] as usize);
/// The waveform block's key.
const WAVE_KEY: u8 = 1;

/// The fitted DAC revision (note 18). A construction parameter of the board.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum Revision {
    /// Unipolar DAC.
    HuC6280 = 0,
    /// Centred DAC, also the `HuC6230` profile.
    HuC6280A = 1,
}

impl Revision {
    /// The value subtracted from a 5-bit sample before attenuation.
    #[must_use]
    pub const fn dac_offset(self) -> u8 {
        match self {
            Self::HuC6280 => HUC6280_DAC_OFFSET,
            Self::HuC6280A => HUC6280A_DAC_OFFSET,
        }
    }

    /// Lowest and highest [`Psg::level`] of one side.
    #[must_use]
    pub const fn level_range(self) -> (i32, i32) {
        let offset = self.dac_offset() as i32;
        (
            -offset * FULL_GAIN,
            (SAMPLE_MASK as i32 - offset) * FULL_GAIN,
        )
    }
}

/// Saved state of one channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChannelState {
    frequency: u16,
    control: u8,
    balance: u8,
    address: u8,
    dda: u8,
    counter: u32,
}

pod_struct!(ChannelState {
    1 => frequency: u16, 2 => control: u8, 3 => balance: u8, 4 => address: u8,
    5 => dda: u8, 6 => counter: u32,
});

impl ChannelState {
    /// The "State" table of the crate header. What silicon holds at power-on
    /// is open (U-1623).
    const POWER_ON: Self = Self {
        // The channel is off, with zero volume on both sides.
        frequency: 0,
        control: 0,
        balance: 0,
        // The wave index and the DDA latch start at entry and level 0.
        address: 0,
        dda: 0,
        // Enabling the channel loads the counter (note 6).
        counter: 0,
    };
}

/// Saved state of one noise generator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NoiseState {
    control: u8,
    lfsr: u32,
    counter: u16,
    output: bool,
}

pod_struct!(NoiseState {
    1 => control: u8, 2 => lfsr: u32, 3 => counter: u16, 4 => output: bool,
});

impl NoiseState {
    const POWER_ON: Self = Self {
        control: 0,
        lfsr: LFSR_SEED,
        counter: 1,
        output: false,
    };

    /// Ticks per LFSR step (note 9).
    fn period(self, scale: u32) -> u16 {
        let steps = SAMPLE_MASK - (self.control & SAMPLE_MASK);
        let ticks = if steps == 0 {
            NOISE_ZERO_PERIOD
        } else {
            NOISE_STEP * u32::from(steps)
        };
        u16::try_from(ticks * scale).unwrap_or(MAX_NOISE_COUNTER)
    }

    /// One tick of the generator (notes 2 and 11).
    fn tick(&mut self, scale: u32) {
        if self.counter > 1 {
            self.counter -= 1;
            return;
        }
        self.counter = self.period(scale);
        self.output = self.lfsr & 1 != 0;
        let feedback = (self.lfsr & LFSR_TAPS).count_ones() & 1;
        self.lfsr = (self.lfsr >> 1) | (feedback << (LFSR_BITS - 1));
    }
}

/// Which part the chip is wired as (note 20). A construction property: it is
/// not part of the saved layout, so the board's identity has to carry it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Profile {
    /// Inside the `HuC6280` / `HuC6280A` package.
    Package,
    /// The PSG of the PC-FX `HuC6230`, clocked at master/3.
    SoundBox,
}

impl Profile {
    /// Ticks per unit of tone and noise period.
    const fn scale(self) -> u32 {
        match self {
            Self::Package => 1,
            Self::SoundBox => 2,
        }
    }
}

/// Construction parameters of one chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PsgConfig {
    pub revision: Revision,
    pub profile: Profile,
}

impl From<Revision> for PsgConfig {
    fn from(revision: Revision) -> Self {
        Self {
            revision,
            profile: Profile::Package,
        }
    }
}

/// The whole saved scalar state of the chip. Wave RAM is a separate block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PsgScalars {
    revision: Revision,
    select: u8,
    global: u8,
    lfo_frequency: u8,
    lfo_control: u8,
    channels: [ChannelState; CHANNELS],
    noise: [NoiseState; NOISE_CHANNELS],
}

pod_struct!(PsgScalars {
    1 => revision: Revision, 2 => select: u8, 3 => global: u8, 4 => lfo_frequency: u8,
    5 => lfo_control: u8, 6 => channels: [ChannelState; 6], 7 => noise: [NoiseState; 2],
});

impl PsgScalars {
    fn power_on(revision: Revision) -> Self {
        Self {
            revision,
            select: 0,
            global: 0,
            lfo_frequency: 0,
            lfo_control: 0,
            channels: [ChannelState::POWER_ON; CHANNELS],
            noise: [NoiseState::POWER_ON; NOISE_CHANNELS],
        }
    }

    fn valid(&self, scale: u32) -> bool {
        let channels = self.channels.iter().all(|c| {
            c.frequency <= FREQUENCY_MASK
                && c.control & !CONTROL_MASK == 0
                && usize::from(c.address) < WAVE_LENGTH
                && c.dda <= SAMPLE_MASK
                && c.counter <= MAX_COUNTER * scale
                // Enabling a channel loads its counter (note 6).
                && (c.control & ON == 0 || c.counter != 0)
                // The address stays 0 while DDA is set (note 6).
                && (c.control & DDA == 0 || c.address == 0)
        });
        let noise = self.noise.iter().all(|n| {
            n.control & !NOISE_CONTROL_MASK == 0
                && n.lfsr != 0
                && n.lfsr < 1 << LFSR_BITS
                && n.counter != 0
                && u32::from(n.counter) <= u32::from(MAX_NOISE_COUNTER) * scale
        });
        self.select < 8 && self.lfo_control & !LFO_CONTROL_MASK == 0 && channels && noise
    }
}

/// Side-effect-free view of one channel's registers and cursors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChannelView {
    pub frequency: u16,
    pub enabled: bool,
    pub dda_mode: bool,
    pub volume: u8,
    /// Left in the high nibble.
    pub balance: u8,
    pub wave_address: u8,
    pub dda_latch: u8,
    pub counter: u32,
    /// The 5-bit value the channel presents to its DAC (note 16).
    pub sample: u8,
    /// Ticks per wave entry as it would be loaded now (notes 4, 12, 13).
    pub period: u32,
    pub noise: Option<NoiseView>,
}

/// Side-effect-free view of one noise generator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NoiseView {
    pub enabled: bool,
    pub data: u8,
    pub lfsr: u32,
    pub counter: u16,
    pub output: bool,
}

/// The six-channel PSG.
///
/// Time is counted in PSG ticks. The board owns the tick phase (note 19):
/// it advances the chip through every tick at or before a write, then
/// writes. [`Psg::level`] is a pure function of the current state, so it
/// changes only at a tick or at a register write.
pub struct Psg {
    config: PsgConfig,
    s: PsgScalars,
    wave: MemBlock,
}

impl Psg {
    /// Default instance path of the chip.
    pub const PATH: [u8; 4] = *b"PSG0";

    /// The power-on state (U-1623) under instance path `path`.
    #[must_use]
    pub fn new(revision: Revision, path: [u8; 4]) -> Self {
        Self::with_config(revision.into(), path)
    }

    /// [`Psg::new`] for a chip wired as something other than the CPU package.
    #[must_use]
    pub fn with_config(config: PsgConfig, path: [u8; 4]) -> Self {
        Self {
            config,
            s: PsgScalars::power_on(config.revision),
            wave: MemBlock::new(
                MemId {
                    path,
                    key: WAVE_KEY,
                },
                MemClass::Volatile,
                WAVE_BYTES,
            ),
        }
    }

    /// Return to the power-on state (the reset path of U-1623).
    pub fn reset(&mut self) {
        self.s = PsgScalars::power_on(self.s.revision);
        let cleared = self.wave.fill(0, WAVE_BYTES, 0);
        debug_assert!(cleared);
    }

    #[must_use]
    pub const fn revision(&self) -> Revision {
        self.s.revision
    }

    /// Apply one register write. Only the low four offset bits are decoded.
    /// Returns the waveform block offset when the write stored a wave entry.
    pub fn write(&mut self, offset: u8, data: u8) -> Option<u16> {
        let mut stored = None;
        match offset & REGISTER_MASK {
            0 => self.s.select = data & 7,
            1 => self.s.global = data,
            8 => self.s.lfo_frequency = data,
            9 => self.write_lfo_control(data),
            register @ 2..=7 => {
                let channel = usize::from(self.s.select);
                if channel >= CHANNELS {
                    return None;
                }
                match register {
                    2 => {
                        let c = &mut self.s.channels[channel];
                        c.frequency = (c.frequency & 0x0F00) | u16::from(data);
                    }
                    3 => {
                        let c = &mut self.s.channels[channel];
                        c.frequency = (c.frequency & 0x00FF) | (u16::from(data & 0x0F) << 8);
                    }
                    4 => self.write_control(channel, data),
                    5 => self.s.channels[channel].balance = data,
                    6 => stored = self.write_data(channel, data & SAMPLE_MASK),
                    _ => {
                        if let Some(n) = channel.checked_sub(FIRST_NOISE_CHANNEL) {
                            self.s.noise[n].control = data & NOISE_CONTROL_MASK;
                        }
                    }
                }
            }
            _ => {}
        }
        stored
    }

    /// Note 6.
    fn write_control(&mut self, channel: usize, data: u8) {
        let c = &mut self.s.channels[channel];
        let was_on = c.control & ON != 0;
        c.control = data & CONTROL_MASK;
        if data & DDA != 0 {
            c.address = 0;
        }
        if !was_on && data & ON != 0 {
            let period = self.period(channel);
            self.s.channels[channel].counter = period;
        }
    }

    /// Note 7.
    fn write_data(&mut self, channel: usize, value: u8) -> Option<u16> {
        let c = &mut self.s.channels[channel];
        if c.control & DDA != 0 {
            c.dda = value;
            return None;
        }
        let at = channel * WAVE_LENGTH + usize::from(c.address);
        if c.control & ON == 0 {
            c.address = (c.address + 1) & ADDRESS_MASK;
        }
        let stored = self.wave.set(at, value);
        debug_assert!(stored);
        u16::try_from(at).ok()
    }

    /// Note 14.
    fn write_lfo_control(&mut self, data: u8) {
        let was_held = self.lfo_held();
        self.s.lfo_control = data & LFO_CONTROL_MASK;
        let held = self.lfo_held();
        if held {
            self.s.channels[1].address = 0;
        }
        if held || was_held {
            let period = self.period(1);
            self.s.channels[1].counter = period;
        }
    }

    const fn lfo_depth(&self) -> u8 {
        self.s.lfo_control & 3
    }

    /// Notes 14 and 20.
    fn lfo_held(&self) -> bool {
        self.s.lfo_control & TRG != 0
            && (self.lfo_depth() != 0 || self.config.profile == Profile::SoundBox)
    }

    fn noise_mode(&self, channel: usize) -> bool {
        channel
            .checked_sub(FIRST_NOISE_CHANNEL)
            .is_some_and(|n| self.s.noise[n].control & NE != 0)
    }

    /// Note 3: whether the channel's waveform counter runs.
    fn counting(&self, channel: usize) -> bool {
        self.s.channels[channel].control & (ON | DDA) == ON
            && (self.config.profile == Profile::SoundBox || !self.noise_mode(channel))
            && !(channel == 1 && self.lfo_held())
    }

    /// Notes 4, 12, 13 and 20.
    fn period(&self, channel: usize) -> u32 {
        let scale = self.config.profile.scale();
        let sound_box = self.config.profile == Profile::SoundBox;
        let zero_is_full = |f: u32| if f == 0 { ZERO_FREQUENCY_PERIOD } else { f };
        let frequency = u32::from(self.s.channels[channel].frequency);
        let depth = self.lfo_depth();
        let source_on = self.s.channels[1].control & ON != 0;
        match channel {
            0 if depth != 0 && (source_on || sound_box) => {
                let m = i32::from(self.sample(1)) - i32::from(LFO_CENTRE);
                let shifted = m * (1 << LFO_SHIFT[usize::from(depth)]);
                let wrapped = (i32::from(self.s.channels[0].frequency) + shifted)
                    .rem_euclid(i32::from(FREQUENCY_MASK) + 1);
                let period = zero_is_full(wrapped.unsigned_abs()) * scale;
                if sound_box && source_on && !self.lfo_held() {
                    period.max(SOUND_BOX_MIN_LFO_PERIOD)
                } else {
                    period
                }
            }
            1 if depth != 0 => {
                let multiplier = match self.s.lfo_frequency {
                    0 => ZERO_LFO_FREQUENCY,
                    l => u32::from(l),
                };
                zero_is_full(frequency) * multiplier * scale
            }
            _ => zero_is_full(frequency) * scale,
        }
    }

    fn wave_value(&self, channel: usize, address: u8) -> u8 {
        self.wave.bytes()[channel * WAVE_LENGTH + usize::from(address)] & SAMPLE_MASK
    }

    /// Note 16.
    fn sample(&self, channel: usize) -> u8 {
        let c = &self.s.channels[channel];
        if c.control & DDA != 0 {
            c.dda
        } else if self.noise_mode(channel) {
            u8::from(self.s.noise[channel - FIRST_NOISE_CHANNEL].output) * SAMPLE_MASK
        } else {
            self.wave_value(channel, c.address)
        }
    }

    /// Run one PSG tick: channels 0 to 5 in ascending order (note 1).
    pub fn tick(&mut self) {
        let scale = self.config.profile.scale();
        for channel in 0..CHANNELS {
            if let Some(n) = channel.checked_sub(FIRST_NOISE_CHANNEL) {
                self.s.noise[n].tick(scale);
            }
            if !self.counting(channel) {
                continue;
            }
            if self.s.channels[channel].counter > 1 {
                self.s.channels[channel].counter -= 1;
            } else {
                let period = self.period(channel);
                let c = &mut self.s.channels[channel];
                c.counter = period;
                c.address = (c.address + 1) & ADDRESS_MASK;
            }
        }
    }

    /// Ticks until the next tick that reloads any counter, at least 1. No
    /// earlier tick can change [`Psg::level`].
    #[must_use]
    pub fn ticks_to_event(&self) -> u32 {
        let noise = self.s.noise.iter().map(|n| u32::from(n.counter));
        let waves = (0..CHANNELS)
            .filter(|&c| self.counting(c))
            .map(|c| self.s.channels[c].counter);
        noise.chain(waves).min().unwrap_or(u32::MAX).max(1)
    }

    /// Exactly `ticks` calls of [`Psg::tick`], skipping the quiet ones.
    /// `changed` runs after each tick that reloaded a counter, with the
    /// number of ticks consumed so far (including that one).
    pub fn advance(&mut self, ticks: u64, mut changed: impl FnMut(u64, &Self)) {
        let mut done = 0;
        while done < ticks {
            let event = u64::from(self.ticks_to_event());
            let left = ticks - done;
            let quiet = (event - 1).min(left);
            self.skip(u32::try_from(quiet).unwrap_or(u32::MAX));
            done += quiet;
            if event <= left {
                self.tick();
                done += 1;
                changed(done, self);
            }
        }
    }

    /// Count down every running counter by `ticks`, less than any of them.
    fn skip(&mut self, ticks: u32) {
        if ticks == 0 {
            return;
        }
        for n in &mut self.s.noise {
            n.counter -= u16::try_from(ticks).unwrap_or(0);
        }
        for channel in 0..CHANNELS {
            if self.counting(channel) {
                self.s.channels[channel].counter -= ticks;
            }
        }
    }

    /// Note 15: the gain of one side of one channel.
    fn gain(&self, channel: usize, shift: u8) -> u8 {
        let c = &self.s.channels[channel];
        let units = (SAMPLE_MASK - (c.control & SAMPLE_MASK))
            + 2 * (15 - ((c.balance >> shift) & 15))
            + 2 * (15 - ((self.s.global >> shift) & 15));
        ATTENUATION[usize::from(units).min(ATTENUATION.len() - 1)]
    }

    /// One channel's `[left, right]` contribution in the chip's native units
    /// (notes 17 and 20; half units for [`Profile::SoundBox`]), for scopes and per-channel mixing. A channel that is off
    /// contributes 0.
    #[must_use]
    pub fn channel_output(&self, channel: usize) -> [i32; 2] {
        if channel >= CHANNELS || self.s.channels[channel].control & ON == 0 {
            return [0; 2];
        }
        let sample = i32::from(self.sample(channel));
        let value = match self.config.profile {
            Profile::Package => sample - i32::from(self.s.revision.dac_offset()),
            Profile::SoundBox => 2 * sample - i32::from(SAMPLE_MASK),
        };
        [4, 0].map(|shift| value * i32::from(self.gain(channel, shift)))
    }

    /// The `[left, right]` sum of the channels selected by `mask` (bit n is
    /// channel n). A mask other than all six is for presentation only.
    #[must_use]
    pub fn level_masked(&self, mask: u8) -> [i32; 2] {
        (0..CHANNELS)
            .filter(|c| mask & (1 << c) != 0)
            .map(|c| self.channel_output(c))
            .fold([0; 2], |a, b| [a[0] + b[0], a[1] + b[1]])
    }

    /// The `[left, right]` output level (note 17).
    #[must_use]
    pub fn level(&self) -> [i32; 2] {
        self.level_masked((1 << CHANNELS) - 1)
    }

    /// The selected channel, 0..=7.
    #[must_use]
    pub const fn selected(&self) -> u8 {
        self.s.select
    }

    /// The global volume register, left in the high nibble.
    #[must_use]
    pub const fn global_volume(&self) -> u8 {
        self.s.global
    }

    /// The LFO frequency register.
    #[must_use]
    pub const fn lfo_frequency(&self) -> u8 {
        self.s.lfo_frequency
    }

    /// The stored LFO control bits.
    #[must_use]
    pub const fn lfo_control(&self) -> u8 {
        self.s.lfo_control
    }

    /// Registers and cursors of `channel`, or `None` past the last one.
    #[must_use]
    pub fn channel(&self, channel: usize) -> Option<ChannelView> {
        let c = self.s.channels.as_slice().get(channel)?;
        let noise = channel.checked_sub(FIRST_NOISE_CHANNEL).map(|n| {
            let n = &self.s.noise[n];
            NoiseView {
                enabled: n.control & NE != 0,
                data: n.control & SAMPLE_MASK,
                lfsr: n.lfsr,
                counter: n.counter,
                output: n.output,
            }
        });
        Some(ChannelView {
            frequency: c.frequency,
            enabled: c.control & ON != 0,
            dda_mode: c.control & DDA != 0,
            volume: c.control & SAMPLE_MASK,
            balance: c.balance,
            wave_address: c.address,
            dda_latch: c.dda,
            counter: c.counter,
            sample: self.sample(channel),
            period: self.period(channel),
            noise,
        })
    }

    /// [`Psg::channel`] as it reads after `quiet` further ticks, which must be
    /// fewer than [`Psg::ticks_to_event`]. A board that skips quiet ticks
    /// uses this to show current counters.
    #[must_use]
    pub fn channel_after(&self, channel: usize, quiet: u64) -> Option<ChannelView> {
        let mut view = self.channel(channel)?;
        let quiet = u32::try_from(quiet).unwrap_or(u32::MAX);
        if self.counting(channel) {
            view.counter = view.counter.saturating_sub(quiet);
        }
        if let Some(noise) = &mut view.noise {
            let quiet = u16::try_from(quiet).unwrap_or(u16::MAX);
            noise.counter = noise.counter.saturating_sub(quiet);
        }
        Some(view)
    }

    /// The saved scalar state.
    #[must_use]
    pub const fn scalars(&self) -> PsgScalars {
        self.s
    }

    /// The 32-entry waveform of `channel`, or `None` past the last one.
    #[must_use]
    pub fn wave(&self, channel: usize) -> Option<&[u8]> {
        let start = channel.checked_mul(WAVE_LENGTH)?;
        self.wave
            .bytes()
            .get(start..start.checked_add(WAVE_LENGTH)?)
    }
}

impl Stateful for Psg {
    type Scalars = PsgScalars;
    type Config = PsgConfig;
    const CHUNK: [u8; 4] = *b"PCPS";
    const VERSION: u16 = 1;

    fn config(&self) -> &PsgConfig {
        &self.config
    }

    fn save_scalars(&self, out: &mut PsgScalars) {
        *out = self.s;
    }

    fn load_scalars(&mut self, src: &PsgScalars) {
        self.s = *src;
    }

    fn validate(scalars: &PsgScalars, config: &PsgConfig) -> Result<(), StateError> {
        if scalars.revision == config.revision && scalars.valid(config.profile.scale()) {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.wave);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.wave);
    }

    fn validate_block_wire(
        &self,
        id: MemId,
        wire: &[u8],
        _scalars: &PsgScalars,
        _cut: top_time::Time,
    ) -> Result<(), StateError> {
        if id == self.wave.id() && wire.iter().any(|&v| v > SAMPLE_MASK) {
            Err(StateError::InvalidScalar)
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
