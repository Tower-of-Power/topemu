// SPDX-License-Identifier: MPL-2.0
//! Mixer of the board \[1, section 8]: the gates at `04D5h` and `04ECh`, the two
//! electronic volumes at `04E0h` to `04E3h`, the level of each source, the
//! low-pass filter behind the PCM chip, the converter that records the mix at
//! `04E7h` and `04E8h`, and the 48 kHz output of the machine.
//!
//! Output pair n covers the time from n to n + 1 times [`PAIR`]. Each source
//! holds its level until the next one. The mixer adds level times duration over
//! the pair and divides once, so no cut of the time changes the output. The PCM
//! part then passes its filter, the sum passes the AC coupling of the output,
//! and the result is rounded and saturated to 16 bits. The filters work on
//! integers and keep 16 bits of fraction.

use top_mb87078::{Channel, Mb87078, Register, State as VolumeState, UNITY};
use top_state::{Pod, StateError, Stateful};

use crate::clock::{CONVERTER_SAMPLE, GRID_HZ};

/// Output rate.
pub const OUTPUT_HZ: u64 = 48_000;
/// Ticks in one output pair.
pub const PAIR: u64 = GRID_HZ / OUTPUT_HZ;
const _: () = assert!(PAIR * OUTPUT_HZ == GRID_HZ);
/// The same as a divisor of signed sums.
const PAIR_TICKS: i64 = signed(PAIR);

/// Gates of the two chips. A one lets the source pass.
const GATES: u16 = 0x04d5;
const GATE_PCM: u8 = 0x01;
const GATE_FM: u8 = 0x02;
/// Gate of the whole output, in bit 6. Bit 7 turns the level lamps off.
const OUTPUT: u16 = 0x04ec;
const OUTPUT_OPEN: u8 = 0x40;

/// A level as a fraction of the 16-bit output scale.
#[derive(Clone, Copy)]
struct Level {
    numerator: i64,
    divisor: i64,
}

// The levels of the sources against each other, U-4707. They are all
// `single-source (Geartowns)` \[3].

/// FM: its samples add the 24 slots of the chip, which hold each channel three
/// times. The reference has 16 for one step of one channel.
const FM_LEVEL: Level = Level {
    numerator: 16,
    divisor: 3,
};
/// PCM, after its filter.
const PCM_LEVEL: Level = Level {
    numerator: 5,
    divisor: 8,
};
/// CD audio, after its volume: 12 dB down.
const CD_LEVEL: Level = Level {
    numerator: 1,
    divisor: 4,
};
/// The buzzer, for each side of zero: 4096, and 12 dB down.
const BUZZER_LEVEL: Level = Level {
    numerator: 1024,
    divisor: 1,
};

/// The weighted sum counts in this fraction of an output step, which makes
/// every weight a whole number.
const UNIT: i64 = 3 * 4 * UNITY as i64;
const FM_WEIGHT: i64 = FM_LEVEL.numerator * (UNIT / FM_LEVEL.divisor);
/// To be multiplied by the gain of the volume.
const CD_WEIGHT: i64 = CD_LEVEL.numerator * (UNIT / (CD_LEVEL.divisor * UNITY as i64));
const BUZZER_WEIGHT: i64 = BUZZER_LEVEL.numerator * (UNIT / BUZZER_LEVEL.divisor);
const _: () = assert!(
    UNIT % FM_LEVEL.divisor == 0
        && UNIT % (CD_LEVEL.divisor * UNITY as i64) == 0
        && UNIT % BUZZER_LEVEL.divisor == 0
);

// The converter gets CD audio and the buzzer whole, without the 12 dB, and PCM
// at half its scale: `single-source (Geartowns)` \[3], U-4707.
const CONVERTER_CD_WEIGHT: i64 = CD_WEIGHT * CD_LEVEL.divisor;
const CONVERTER_BUZZER_WEIGHT: i64 = 4 * BUZZER_WEIGHT;
/// For a filtered PCM level with its bits of fraction.
const CONVERTER_PCM_WEIGHT: i64 = (UNIT >> FRACTION) / 2;

/// Data of the converter, the oldest sample of the queue.
const CONVERTER_DATA: u16 = 0x04e7;
/// Bit 0 is one while the queue has a sample. A write empties it.
const CONVERTER_STATUS: u16 = 0x04e8;
/// Samples that the queue holds, `official` \[1].
const STAGES: usize = 8;
/// The converter's value for silence.
const SILENCE: u8 = 0x80;

/// Queue of the converter. A full one loses its oldest sample, and an empty one
/// gives the last sample again; both are a `choice`, U-4741.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
struct Queue {
    /// The oldest sample first.
    #[id(1)]
    samples: [u8; STAGES],
    #[id(2)]
    count: u8,
}

impl Queue {
    /// At power-on and after a reset.
    const EMPTY: Self = Self {
        samples: [SILENCE; STAGES],
        count: 0,
    };

    fn push(&mut self, sample: u8) {
        if usize::from(self.count) == STAGES {
            self.take();
        }
        self.samples[usize::from(self.count)] = sample;
        self.count += 1;
    }

    fn take(&mut self) {
        // The last sample stays in its place for later reads.
        if self.count > 1 {
            self.samples.copy_within(1.., 0);
        }
        self.count = self.count.saturating_sub(1);
    }
}

/// Bits of fraction in the filters.
const FRACTION: u32 = 16;
/// Largest sum of one FM side: six channels of nine bits, three times.
const FM_PEAK: i16 = 6 * 256 * 3;
/// Largest weighted sum without PCM.
const SUM_PEAK: i64 =
    FM_PEAK as i64 * FM_WEIGHT + 0x8000 * CD_WEIGHT * UNITY as i64 + BUZZER_WEIGHT;
/// Bound of every value that a filter keeps. The low-pass filter overshoots,
/// but stays below twice its input.
const FILTER_PEAK: i64 = 0x1_0000 << FRACTION;

/// Hold a filter value in its bound. Only a state file that no program wrote
/// can bring one there.
const fn bounded(value: i64) -> i64 {
    if value > FILTER_PEAK {
        FILTER_PEAK
    } else if value < -FILTER_PEAK {
        -FILTER_PEAK
    } else {
        value
    }
}

/// Low-pass filter behind the PCM converter, two poles: 12 dB per octave from
/// about 4 kHz, `official` \[1]. That it is flat up to there (Butterworth) is a
/// `choice`; \[3]\[4] use one pole.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
struct LowPass {
    /// The last two inputs, the newest first.
    #[id(1)]
    input: [i64; 2],
    /// The last two outputs, the newest first.
    #[id(2)]
    output: [i64; 2],
}

impl LowPass {
    /// Silence for a long time.
    const AT_REST: Self = Self {
        input: [0; 2],
        output: [0; 2],
    };

    /// Bits of fraction of the coefficients.
    const SCALE: u32 = 28;
    /// The coefficients for 4 kHz at 48 kHz by the bilinear transform. With
    /// k = tan(π / 12) and n = 1 / (1 + √2 k + k²) they are k² n, twice that
    /// and k² n for the inputs, and 2 (k² − 1) n and (1 − √2 k + k²) n for the
    /// outputs. The last digit of the first output is set so that a constant
    /// passes unchanged.
    const INPUT: i64 = 13_284_859;
    const OUTPUT: [i64; 2] = [-343_498_713, 128_202_693];

    fn step(&mut self, input: i64) -> i64 {
        let sum = Self::INPUT * (input + 2 * self.input[0] + self.input[1])
            - Self::OUTPUT[0] * self.output[0]
            - Self::OUTPUT[1] * self.output[1];
        let output = bounded((sum + (1 << (Self::SCALE - 1))) >> Self::SCALE);
        self.input = [input, self.input[0]];
        self.output = [output, self.output[0]];
        output
    }

    fn valid(&self) -> bool {
        let fits = |value: &i64| (-FILTER_PEAK..=FILTER_PEAK).contains(value);
        self.input.iter().chain(&self.output).all(fits)
    }
}
const _: () =
    assert!((1 << LowPass::SCALE) + LowPass::OUTPUT[0] + LowPass::OUTPUT[1] == 4 * LowPass::INPUT);

/// Pairs in the time constant of the AC coupling, about 23 ms or 6.9 Hz:
/// `single-source (Geartowns)`.
const COUPLING: i64 = 1115;

/// Registers, levels and filters, without the volume chips.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct MixerState {
    /// Port `04D5h`, bits 0 and 1.
    #[id(1)]
    gates: u8,
    /// Port `04ECh`.
    #[id(2)]
    output: u8,
    /// Time up to which the levels are added, in grid ticks since power-on.
    #[id(3)]
    now: u64,
    /// Last level of each source, left and right.
    #[id(4)]
    fm: [i16; 2],
    #[id(5)]
    pcm: [i16; 2],
    #[id(6)]
    cd: [i16; 2],
    /// The buzzer: 1 high, −1 low, 0 off.
    #[id(7)]
    buzzer: i8,
    /// PCM level times ticks in the pair in progress.
    #[id(8)]
    pcm_area: [i64; 2],
    /// Weighted sum of the other sources times ticks in the pair in progress.
    #[id(9)]
    area: [i64; 2],
    #[id(10)]
    low_pass: [LowPass; 2],
    /// The constant part that the AC coupling removes.
    #[id(11)]
    coupling: [i64; 2],
    /// Ticks of the pair in progress in which the gates let PCM pass.
    #[id(12)]
    pcm_open: i64,
    #[id(13)]
    queue: Queue,
}

impl MixerState {
    /// At power-on.
    pub const POWER_ON: Self = Self {
        gates: 0,
        output: 0,
        now: 0,
        fm: [0; 2],
        pcm: [0; 2],
        cd: [0; 2],
        buzzer: 0,
        pcm_area: [0; 2],
        area: [0; 2],
        low_pass: [LowPass::AT_REST; 2],
        coupling: [0; 2],
        pcm_open: 0,
        queue: Queue::EMPTY,
    };
}

/// Where the sources of the board put their levels while
/// [`Mixer::advance`] runs them. A level holds from its time on. The times of
/// one source must not go back; two sources need no common order.
pub struct Sources<'a> {
    state: &'a mut MixerState,
    /// Time up to which FM, PCM, CD audio and buzzer are added.
    added: [u64; 4],
    /// Weights of CD audio, left and right, with its volume and the gate.
    cd: [i64; 2],
    fm: i64,
    buzzer: i64,
}

impl Sources<'_> {
    /// Sample of the FM chip, the sum of its slots.
    pub fn fm(&mut self, time: u64, sample: [i16; 2]) {
        let held = ticks(&mut self.added[0], time);
        for (area, level) in self.state.area.iter_mut().zip(self.state.fm) {
            *area += i64::from(level) * self.fm * held;
        }
        self.state.fm = sample.map(|level| level.clamp(-FM_PEAK, FM_PEAK));
    }

    /// Sample of the PCM chip.
    pub fn pcm(&mut self, time: u64, sample: [i16; 2]) {
        let held = ticks(&mut self.added[1], time);
        for (area, level) in self.state.pcm_area.iter_mut().zip(self.state.pcm) {
            *area += i64::from(level) * held;
        }
        self.state.pcm = sample;
    }

    /// Sample of CD audio, before its volume.
    pub fn cd(&mut self, time: u64, sample: [i16; 2]) {
        let held = ticks(&mut self.added[2], time);
        for side in 0..2 {
            self.state.area[side] += i64::from(self.state.cd[side]) * self.cd[side] * held;
        }
        self.state.cd = sample;
    }

    /// Level of the buzzer output, or `None` while its own gate is closed.
    pub fn buzzer(&mut self, time: u64, level: Option<bool>) {
        self.set_buzzer(time, level.map_or(0, |high| if high { 1 } else { -1 }));
    }

    fn set_buzzer(&mut self, time: u64, level: i8) {
        let held = ticks(&mut self.added[3], time);
        for area in &mut self.state.area {
            *area += i64::from(self.state.buzzer) * self.buzzer * held;
        }
        self.state.buzzer = level;
    }

    /// Add the held levels up to `time`.
    fn hold(mut self, time: u64) {
        let state = *self.state;
        self.fm(time, state.fm);
        self.pcm(time, state.pcm);
        self.cd(time, state.cd);
        self.set_buzzer(time, state.buzzer);
        if self.state.gates & GATE_PCM != 0 && self.state.output & OUTPUT_OPEN != 0 {
            self.state.pcm_open += signed(time - state.now);
        }
        self.state.now = time;
    }
}

/// Ticks as a factor of a level. They are never more than one pair.
#[allow(
    clippy::cast_possible_wrap,
    reason = "a pair has fewer than 2^20 ticks"
)]
const fn signed(ticks: u64) -> i64 {
    ticks as i64
}

/// Ticks from `added` to `time`, at most one pair.
fn ticks(added: &mut u64, time: u64) -> i64 {
    debug_assert!(*added <= time, "a source went back in time");
    let held = time.saturating_sub(*added);
    *added += held;
    signed(held)
}

/// The mixer with its ports and the two volume chips.
///
/// Times are grid ticks since power-on. The owner calls [`Self::advance`]
/// before every access and before it saves the state.
#[derive(Clone)]
pub struct Mixer {
    state: MixerState,
    /// Volume 1 has the line input, which the console does not connect.
    /// Volume 2 has CD audio left and right, the microphone and the modem.
    volumes: [Mb87078; 2],
}

impl Default for Mixer {
    fn default() -> Self {
        Self::new()
    }
}

impl Mixer {
    /// The mixer at power-on: every gate closed, every volume at 0 dB,
    /// `consensus` \[3]\[4].
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: MixerState::POWER_ON,
            volumes: [Mb87078::default(), Mb87078::default()],
        }
    }

    /// Reset input. The levels and the filters go on.
    pub fn reset(&mut self) {
        self.state.queue = Queue::EMPTY;
        self.state.gates = 0;
        self.state.output = 0;
        for volume in &mut self.volumes {
            volume.reset();
        }
    }

    /// Let time pass until `now`.
    ///
    /// `play` runs the sources up to the time that it gets, and gives each new
    /// level to [`Sources`]. The time to `now` is cut where a pair ends and where
    /// the converter takes a sample. `output` gets each pair, left and right,
    /// with the time of its end.
    pub fn advance(
        &mut self,
        now: u64,
        mut play: impl FnMut(u64, &mut Sources),
        mut output: impl FnMut(u64, [i16; 2]),
    ) {
        while self.state.now < now {
            let end = (self.state.now / PAIR + 1) * PAIR;
            let sample = (self.state.now / CONVERTER_SAMPLE + 1) * CONVERTER_SAMPLE;
            let until = end.min(sample).min(now);
            let mut sources = self.sources();
            play(until, &mut sources);
            sources.hold(until);
            if until == end {
                output(end, self.end_pair());
            }
            if until == sample {
                let level = self.converter_level();
                self.state.queue.push(level);
            }
        }
    }

    fn sources(&mut self) -> Sources<'_> {
        let open = i64::from(self.state.output & OUTPUT_OPEN != 0);
        let fm = i64::from(self.state.gates & GATE_FM != 0);
        let gain = |channel| i64::from(self.volumes[1].gain(channel));
        Sources {
            added: [self.state.now; 4],
            cd: [Channel::Ch0, Channel::Ch1].map(|channel| gain(channel) * CD_WEIGHT * open),
            fm: FM_WEIGHT * fm * open,
            buzzer: BUZZER_WEIGHT * open,
            state: &mut self.state,
        }
    }

    /// The mix that the converter sees: both sides together, ahead of the gate of
    /// the output, in the top eight bits. It never reaches the two ends of its
    /// range. `single-source (Geartowns)`.
    fn converter_level(&self) -> u8 {
        let state = &self.state;
        let both = |sides: [i16; 2]| i64::from(sides[0]) + i64::from(sides[1]);
        let mut sum = 2 * i64::from(state.buzzer) * CONVERTER_BUZZER_WEIGHT;
        if state.gates & GATE_FM != 0 {
            sum += both(state.fm) * FM_WEIGHT;
        }
        for (side, channel) in [Channel::Ch0, Channel::Ch1].into_iter().enumerate() {
            let gain = i64::from(self.volumes[1].gain(channel));
            sum += i64::from(state.cd[side]) * gain * CONVERTER_CD_WEIGHT;
            if state.gates & GATE_PCM != 0 {
                sum += state.low_pass[side].output[0] * CONVERTER_PCM_WEIGHT;
            }
        }
        let level = sum.div_euclid(UNIT << 8).clamp(-127, 126);
        SILENCE.wrapping_add_signed(level as i8)
    }

    /// Close the pair in progress. The PCM gate acts behind the filter
    /// (\[3]\[4]), so the filtered level counts for the time it was open.
    fn end_pair(&mut self) -> [i16; 2] {
        const ONE: i64 = 1 << FRACTION;
        let state = &mut self.state;
        let pair = core::array::from_fn(|side| {
            let pcm = state.low_pass[side].step(state.pcm_area[side] * ONE / PAIR_TICKS);
            let mut sum = state.area[side] / (PAIR_TICKS * (UNIT / ONE));
            sum += pcm * PCM_LEVEL.numerator * state.pcm_open / (PCM_LEVEL.divisor * PAIR_TICKS);
            let constant = &mut state.coupling[side];
            *constant = bounded(*constant + (sum - *constant) / COUPLING);
            let level = (sum - *constant + ONE / 2) >> FRACTION;
            level.clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16
        });
        state.pcm_area = [0; 2];
        state.area = [0; 2];
        state.pcm_open = 0;
        pair
    }

    /// Read a port. A read of the converter's data takes a sample from its queue.
    pub fn read(&mut self, port: u16) -> u8 {
        let value = self.peek(port);
        if port == CONVERTER_DATA {
            self.state.queue.take();
        }
        value
    }

    /// Value of a port without the effect of the read. The gates give their two
    /// bits and zeros, `consensus` \[3]\[4]; `04ECh` gives what was written,
    /// `single-source (Geartowns)`; the bits that a volume does not have are
    /// one, `single-source (FMT)`.
    #[must_use]
    pub fn peek(&self, port: u16) -> u8 {
        match port {
            GATES => self.state.gates,
            OUTPUT => self.state.output,
            CONVERTER_DATA => self.state.queue.samples[0],
            CONVERTER_STATUS => u8::from(self.state.queue.count != 0),
            _ => volume_port(port).map_or(0xff, |(chip, register)| {
                let unused = match register {
                    Register::Data => 0xc0,
                    Register::Control => 0xe0,
                };
                self.volumes[chip].read(register) | unused
            }),
        }
    }

    /// Write a port.
    pub fn write(&mut self, port: u16, value: u8) {
        match port {
            GATES => self.state.gates = value & (GATE_FM | GATE_PCM),
            OUTPUT => self.state.output = value,
            CONVERTER_STATUS => self.state.queue = Queue::EMPTY,
            _ => {
                if let Some((chip, register)) = volume_port(port) {
                    self.volumes[chip].write(register, value);
                }
            }
        }
    }

    /// The two volume chips, which have their own chunks in a state file.
    #[must_use]
    pub const fn volumes(&self) -> &[Mb87078; 2] {
        &self.volumes
    }

    /// The rest of the state.
    #[must_use]
    pub const fn state(&self) -> &MixerState {
        &self.state
    }

    /// Check a state that the owner saved at the time `now`.
    ///
    /// # Errors
    /// No sequence of accesses leads to the state.
    pub fn validate(
        volumes: &[VolumeState; 2],
        state: &MixerState,
        now: u64,
    ) -> Result<(), StateError> {
        for volume in volumes {
            Mb87078::validate(volume, &())?;
        }
        let elapsed = signed(now % PAIR);
        let fits = |areas: &[i64; 2], peak: i64| {
            let bound = peak * elapsed;
            areas.iter().all(|area| (-bound..=bound).contains(area))
        };
        if state.now != now
            || usize::from(state.queue.count) > STAGES
            || state.gates & !(GATE_FM | GATE_PCM) != 0
            || !(-1..=1).contains(&state.buzzer)
            || !(0..=elapsed).contains(&state.pcm_open)
            || state
                .fm
                .iter()
                .any(|level| !(-FM_PEAK..=FM_PEAK).contains(level))
            || !fits(&state.pcm_area, 0x8000)
            || !fits(&state.area, SUM_PEAK)
            || !state.low_pass.iter().all(LowPass::valid)
            || !state
                .coupling
                .iter()
                .all(|value| (-FILTER_PEAK..=FILTER_PEAK).contains(value))
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Take a saved state that the owner saved at the time `now`. Nothing
    /// changes on an error.
    ///
    /// # Errors
    /// Those of [`Self::validate`].
    pub fn restore(
        &mut self,
        volumes: &[VolumeState; 2],
        state: &MixerState,
        now: u64,
    ) -> Result<(), StateError> {
        Self::validate(volumes, state, now)?;
        for (chip, volume) in self.volumes.iter_mut().zip(volumes) {
            chip.load_scalars(volume);
        }
        self.state = *state;
        Ok(())
    }
}

/// Volume chip and register behind a port: data on the even ports, control on
/// the odd ones.
const fn volume_port(port: u16) -> Option<(usize, Register)> {
    match port {
        0x04e0..=0x04e3 => Some(((port >> 1 & 1) as usize, Register::from_dsel(port & 1 != 0))),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
